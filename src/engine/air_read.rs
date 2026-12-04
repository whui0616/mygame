// 공기 마당(속도·기압)과 공기 온도·열을 CPU로 읽어 온다. 커서 정보(그 자리 기압·공기 온도)와 열 합계(totals)에 쓴다.
// read_start / read_poll이 입자·방사선 마당과 함께 부른다.
use super::*;

pub type AirPending = (wgpu::Buffer, wgpu::Buffer, u32, Arc<Mutex<Option<bool>>>);

/// 한 공기 칸의 값. p: 공기 격자 기압(0 = 주변, 보기 2와 같은 단위), temp_c: 공기 온도 °C, vx·vy: 바람(칸/세부 단계)
#[derive(Clone, Copy, Debug, Default)]
pub struct AirAt { pub p: f32, pub temp_c: f32, pub vx: f32, pub vy: f32, pub vapor_g: f32, pub dew_c: f32 }

fn f16(b: u16) -> f32 {
    let s = if b & 0x8000 != 0 { -1.0 } else { 1.0 };
    let e = ((b >> 10) & 0x1f) as i32; let m = (b & 0x3ff) as f32;
    match e { 0 => s * m * 2f32.powi(-24), 31 => if m == 0.0 { s * f32::INFINITY } else { f32::NAN }, _ => s * (1.0 + m / 1024.0) * 2f32.powi(e - 15) }
}

impl Engine {
    pub(super) fn air_read_start(&mut self) {
        if self.pending_air.is_some() { return; }
        let (aw, ah) = (self.aw, self.ah);
        let row = (aw * 8).div_ceil(256) * 256;
        let mk = |l: &str, s: u64| self.device.create_buffer(&wgpu::BufferDescriptor { label: Some(l), size: s, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let st_air = mk("air_rb", (row * ah) as u64);
        let n = (aw * ah) as u64;
        // 공기 열 E(f32) 다음에 (온도, 열용량)(vec2), 그다음 습기 (수증기 g, 이슬점)(vec2)
        let st_t = mk("airtemp_rb", n * 20);
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &self.air[0].tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &st_air, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(ah) } },
            wgpu::Extent3d { width: aw, height: ah, depth_or_array_layers: 1 },
        );
        enc.copy_buffer_to_buffer(&self.airtemp.e, 0, &st_t, 0, n * 4);
        enc.copy_buffer_to_buffer(&self.airtemp.tc, 0, &st_t, n * 4, n * 8);
        enc.copy_buffer_to_buffer(&self.airvap.hum, 0, &st_t, n * 12, n * 8);
        self.queue.submit([enc.finish()]);
        let flag = Arc::new(Mutex::new(None));
        let (f1, f2) = (flag.clone(), flag.clone());
        // 두 버퍼가 다 읽혀야 끝 (먼저 끝난 쪽은 Some(false)가 아니라 그대로 둔다)
        let cnt = Arc::new(Mutex::new(0u8));
        let (c1, c2) = (cnt.clone(), cnt.clone());
        st_air.slice(..).map_async(wgpu::MapMode::Read, move |r| { let mut c = c1.lock().unwrap(); *c += 1; if r.is_err() { *f1.lock().unwrap() = Some(false); } else if *c == 2 { f1.lock().unwrap().get_or_insert(true); } });
        st_t.slice(..).map_async(wgpu::MapMode::Read, move |r| { let mut c = c2.lock().unwrap(); *c += 1; if r.is_err() { *f2.lock().unwrap() = Some(false); } else if *c == 2 { f2.lock().unwrap().get_or_insert(true); } });
        self.pending_air = Some((st_air, st_t, row, flag));
    }
    pub(super) fn air_read_poll(&mut self) {
        let done = match &self.pending_air { Some((_, _, _, f)) => f.lock().unwrap().is_some(), None => return };
        if !done { return; }
        let (ba, bt, row, flag) = self.pending_air.take().unwrap();
        if !flag.lock().unwrap().unwrap() { return; }
        let (aw, ah) = (self.aw as usize, self.ah as usize);
        let n = aw * ah;
        {
            let va = ba.slice(..).get_mapped_range().expect("map");
            let vt = bt.slice(..).get_mapped_range().expect("map");
            let e: &[f32] = bytemuck::cast_slice(&vt[..n * 4]);
            let tc: &[[f32; 2]] = bytemuck::cast_slice(&vt[n * 4..n * 12]);
            self.rb.air.resize(n, [0.0; 4]);
            for y in 0..ah {
                for x in 0..aw {
                    let o = y * row as usize + x * 8;
                    let h = |k: usize| f16(u16::from_le_bytes([va[o + k * 2], va[o + k * 2 + 1]]));
                    self.rb.air[y * aw + x] = [h(0), h(1), h(2), tc[y * aw + x][0]];
                }
            }
            self.rb.air_heat_j = e.iter().map(|&v| v as f64).sum();
            let hm: &[[f32; 2]] = bytemuck::cast_slice(&vt[n * 12..n * 20]);
            self.rb.hum.clear(); self.rb.hum.extend_from_slice(hm);
            self.rb.air_vapor_g = hm.iter().map(|v| v[0] as f64).sum();
        }
        ba.unmap(); bt.unmap();
    }
    /// 공기 칸 (cx, cy)의 수증기를 µg으로 정한다 (시험·도구용)
    #[allow(dead_code)]
    pub fn vapor_set_cell(&self, cx: u32, cy: u32, ug: i32) { self.airvap.set_cell(&self.queue, cx, cy, ug); }
    /// 화면 좌표(입자 칸)의 공기: 기압, 공기 온도, 바람 (마지막으로 읽어 온 것. 아직 못 읽었으면 주변 값)
    pub fn air_at(&self, x: f32, y: f32) -> AirAt {
        let amb = AirAt { temp_c: self.db.amb, dew_c: -100.0, ..Default::default() };
        let (cx, cy) = ((x / 4.0).floor() as i64, (y / 4.0).floor() as i64);
        if cx < 0 || cy < 0 || cx >= self.aw as i64 || cy >= self.ah as i64 { return amb; }
        let i = cy as usize * self.aw as usize + cx as usize;
        let hm = self.rb.hum.get(i).copied().unwrap_or([0.0, -100.0]);
        match self.rb.air.get(i) { Some(v) => AirAt { vx: v[0], vy: v[1], p: v[2], temp_c: v[3], vapor_g: hm[0], dew_c: hm[1] }, None => amb }
    }
}
