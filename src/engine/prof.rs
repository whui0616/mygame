// GPU 단계별 시간 재기 (PROBE_PROF). 장치가 TIMESTAMP_QUERY_INSIDE_ENCODERS를 지원할 때만 켜진다.
// 프레임 안의 단계 경계마다 시각을 찍고, 라벨별로 걸린 시간을 모은다.
use super::*;

/// 쿼리 세트 하나는 4096개까지라 여러 개로 나눈다
pub const SET: u32 = 4096;
pub const CAP: u32 = SET * 8;

pub struct Prof { qs: Vec<wgpu::QuerySet>, res: wgpu::Buffer, rd: wgpu::Buffer, labels: Vec<&'static str>, pub acc: std::collections::BTreeMap<&'static str, f64>, pub frames: u32 }

impl Prof {
    pub fn new(d: &wgpu::Device) -> Option<Prof> {
        if !d.features().contains(wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS) { return None; }
        let qs = (0..CAP / SET).map(|_| d.create_query_set(&wgpu::QuerySetDescriptor { label: Some("prof"), ty: wgpu::QueryType::Timestamp, count: SET })).collect();
        let res = d.create_buffer(&wgpu::BufferDescriptor { label: Some("prof_res"), size: CAP as u64 * 8, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let rd = d.create_buffer(&wgpu::BufferDescriptor { label: Some("prof_rd"), size: CAP as u64 * 8, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        Some(Prof { qs, res, rd, labels: Vec::new(), acc: Default::default(), frames: 0 })
    }
    pub fn mark(&mut self, enc: &mut wgpu::CommandEncoder, label: &'static str) {
        if self.labels.len() as u32 >= CAP { return; }
        let k = self.labels.len() as u32; enc.write_timestamp(&self.qs[(k / SET) as usize], k % SET);
        self.labels.push(label);
    }
    /// 찍은 시각을 읽어 라벨별로 더한다 (기다려서 읽는다: 시험용)
    pub fn collect(&mut self, d: &wgpu::Device, q: &wgpu::Queue) {
        let n = self.labels.len() as u32;
        if n < 2 { self.labels.clear(); return; }
        let mut enc = d.create_command_encoder(&Default::default());
        for (i, q) in self.qs.iter().enumerate() { let a = i as u32 * SET; if a >= n { break; } let b = (a + SET).min(n); enc.resolve_query_set(q, 0..b - a, &self.res, a as u64 * 8); }
        enc.copy_buffer_to_buffer(&self.res, 0, &self.rd, 0, n as u64 * 8);
        q.submit([enc.finish()]);
        self.rd.slice(..n as u64 * 8).map_async(wgpu::MapMode::Read, |_| {});
        let _ = d.poll(wgpu::PollType::wait_indefinitely());
        {
            let v = self.rd.slice(..n as u64 * 8).get_mapped_range().expect("map");
            let t: &[u64] = bytemuck::cast_slice(&v);
            let per = q.get_timestamp_period() as f64 * 1e-6;
            for k in 1..n as usize { if self.labels[k] == "-" { continue; } let dt = t[k].saturating_sub(t[k - 1]) as f64 * per; *self.acc.entry(self.labels[k]).or_insert(0.0) += dt; }
        }
        self.rd.unmap();
        self.labels.clear();
    }
    pub fn report(&mut self) -> String {
        let f = self.frames.max(1) as f64;
        let tot: f64 = self.acc.values().sum::<f64>() / f;
        let mut v: Vec<_> = self.acc.iter().map(|(k, t)| (*k, t / f)).collect();
        v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        let s = format!("GPU {tot:.2} ms/프레임: {}", v.iter().map(|(k, t)| format!("{k} {t:.2}")).collect::<Vec<_>>().join(", "));
        self.acc.clear(); self.frames = 0; s
    }
}

impl Engine {
    /// 마지막 세부단계에 깨어 있던(계산한) 입자 수 (시험용, 기다려서 읽는다)
    pub fn awake_count(&mut self) -> u32 {
        let off = 0;
        let st = self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 4, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.lst, off, &st, 0, 4);
        self.queue.submit([enc.finish()]);
        st.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let v = { let m = st.slice(..).get_mapped_range().expect("map"); u32::from_le_bytes([m[0], m[1], m[2], m[3]]) };
        v
    }
}

impl Engine {
    /// 마지막 세부단계에 깨어 있던 입자 번호들 (시험용)
    pub fn awake_list(&mut self) -> Vec<u32> {
        let n = self.awake_count() as u64;
        if n == 0 { return vec![]; }
        let st = self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: n * 4, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.lst, 4, &st, 0, n * 4);
        self.queue.submit([enc.finish()]);
        st.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let m = st.slice(..).get_mapped_range().expect("map");
        bytemuck::cast_slice::<u8, u32>(&m).to_vec()
    }
    /// 잠자기 장부의 조용한 단계 수 (디버그)
    pub fn quiet_counts(&mut self) -> Vec<u32> {
        let n = NP as u64; let off = (self.nb as u64 + 1) * 4;
        let st = self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: n * 4, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.slp, off, &st, 0, n * 4);
        self.queue.submit([enc.finish()]);
        st.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let m = st.slice(..).get_mapped_range().expect("map");
        bytemuck::cast_slice::<u8, u32>(&m).to_vec()
    }
}