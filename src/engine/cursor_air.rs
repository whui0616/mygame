// 커서 정보의 기압: 공기 격자(속도 xy, 압력 z)를 CPU로 읽어 온다. 임시 읽기로, 공기 격자 스레드의
// `Engine::air_at`(기압·공기 온도)이 main에 들어오면 이 파일을 지우고 그것으로 바꾼다. 방사선 마당 읽기(nuc_read)와 같은 방식으로,
// 화면 1/4 크기 Rgba16Float를 몇 프레임마다 기다리지 않고 읽는다.
use super::*;

/// 기압 눈금: 공기 격자 압력 1 = 5 kPa (게이지압, 대기압 위아래).
/// 공기 격자는 실제 단위가 아니라서 재질 표의 '압력 파손' 문턱(공기 압력이 이보다 크면 고체가 상함)에 맞췄다:
/// 유리 1.17 → 5.8 kPa(창유리 3~7 kPa), 나무 3 → 15 kPa, 돌 5 → 25 kPa, 콘크리트 6.7 → 33 kPa(벽돌·콘크리트 벽 15~50 kPa).
pub const AIR_P_KPA: f32 = 5.0;
pub const ATM_KPA: f32 = 101.325;

fn f16(b: u16) -> f32 {
    let s = if b & 0x8000 != 0 { -1.0 } else { 1.0 };
    let e = ((b >> 10) & 0x1f) as i32; let m = (b & 0x3ff) as f32;
    match e { 0 => s * m * 2f32.powi(-24), 31 => if m == 0.0 { s * f32::INFINITY } else { f32::NAN }, _ => s * (1.0 + m / 1024.0) * 2f32.powi(e - 15) }
}

#[derive(Default)]
pub struct CursorAir { pending: Option<(wgpu::Buffer, u32, Arc<Mutex<Option<bool>>>)>, pub data: Vec<[f32; 4]> }

impl Engine {
    pub(super) fn cursor_air_start(&mut self) {
        if self.cur_air.pending.is_some() { return; }
        let row = (self.aw * 8).div_ceil(256) * 256;
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("air_rb2"), size: (row * self.ah) as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(self.air[0].tex.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &staging, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(self.ah) } },
            wgpu::Extent3d { width: self.aw, height: self.ah, depth_or_array_layers: 1 });
        self.queue.submit([enc.finish()]);
        let flag = Arc::new(Mutex::new(None));
        let f2 = flag.clone();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |r| { *f2.lock().unwrap() = Some(r.is_ok()); });
        self.cur_air.pending = Some((staging, row, flag));
    }
    pub(super) fn cursor_air_poll(&mut self) {
        let done = match &self.cur_air.pending { Some((_, _, f)) => f.lock().unwrap().is_some(), None => return };
        if !done { return; }
        let (buf, row, flag) = self.cur_air.pending.take().unwrap();
        if !flag.lock().unwrap().unwrap() { return; }
        {
            let v = buf.slice(..).get_mapped_range().expect("map");
            let (aw, ah) = (self.aw as usize, self.ah as usize);
            self.cur_air.data.resize(aw * ah, [0.0; 4]);
            for y in 0..ah { for x in 0..aw {
                let o = y * row as usize + x * 8;
                let h = |k: usize| f16(u16::from_le_bytes([v[o + k * 2], v[o + k * 2 + 1]]));
                self.cur_air.data[y * aw + x] = [h(0), h(1), h(2), h(3)];
            } }
        }
        buf.unmap();
    }
    pub(super) fn cursor_air_reset(&mut self) { self.cur_air.pending = None; self.cur_air.data.iter_mut().for_each(|v| *v = [0.0; 4]); }
    /// 칸 좌표의 공기 격자 기압 값 (0 = 주변 기압, 보기 2와 같은 단위. 마지막으로 읽어 온 것)
    pub fn cursor_air_p(&self, x: f32, y: f32) -> f32 {
        let (cx, cy) = ((x / 4.0) as i64, (y / 4.0) as i64);
        if cx < 0 || cy < 0 || cx >= self.aw as i64 || cy >= self.ah as i64 { return 0.0; }
        self.cur_air.data.get(cy as usize * self.aw as usize + cx as usize).map(|v| v[2]).unwrap_or(0.0)
    }
}

/// 공기 격자 기압 값 → 절대압 kPa
pub fn p_to_kpa(p: f32) -> f32 { (ATM_KPA + p * AIR_P_KPA).max(0.0) }

#[cfg(test)]
mod tests {
    use crate::engine::{Boom, Engine};
    use eframe::wgpu;
    fn engine() -> Option<Engine> {
        let inst = wgpu::Instance::default();
        let ad = pollster::block_on(inst.request_adapter(&Default::default())).ok()?;
        let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
        let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).ok()?;
        Some(Engine::new(&dev, &q))
    }
    /// 커서 기압 읽기가 공기 격자와 같은 값을 돌려주는지 (폭발 한가운데는 대기압보다 높게)
    #[test]
    fn cursor_air_matches_grid() {
        let Some(mut e) = engine() else { eprintln!("GPU 없음: 건너뜀"); return; };
        e.reset();
        // 입자가 하나도 없으면 프레임이 공기를 돌리지 않으니 멀리 벽 한 알을 둔다
        let wall = e.db.id("WALL"); e.spawn(10.5, 10.5, wall, crate::engine::SpawnOpt::default());
        for _ in 0..3 { e.air_point(Boom { x: 200.0, y: 100.0, r: 10.0, pow: [0.0, 0.0, 2.0, 0.0] }); e.frame(true, false); }
        e.read_start();
        for _ in 0..200 { if e.cur_air.pending.is_none() { break; } let _ = e.device.poll(wgpu::PollType::wait_indefinitely()); e.read_poll(); }
        let (aw, _, air) = e.read_air();
        let grid = air[(100 / 4) as usize * aw as usize + 200 / 4][2];
        let got = e.cursor_air_p(200.0, 100.0);
        println!("격자 {grid} · 커서 {got} · {} kPa", super::p_to_kpa(got));
        assert!(grid > 0.1, "폭발 자리 기압이 올라야 함");
        assert!((grid - got).abs() < 1e-3);
        assert!(super::p_to_kpa(got) > super::ATM_KPA);
    }
}
