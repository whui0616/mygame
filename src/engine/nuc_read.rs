// 방사선·중성자·자기 마당(nuc)을 CPU로 읽어 온다. 커서 정보(방사선·중성자 세기)와 시험에 쓴다.
// 마당은 화면의 1/4 크기 Rgba16Float. x = 감마, y = 고속 중성자, z = 자기, w = 열중성자.
use super::*;

pub type NucPending = (wgpu::Buffer, u32, Arc<Mutex<Option<bool>>>);

fn f16(b: u16) -> f32 {
    let s = if b & 0x8000 != 0 { -1.0 } else { 1.0 };
    let e = ((b >> 10) & 0x1f) as i32; let m = (b & 0x3ff) as f32;
    match e { 0 => s * m * 2f32.powi(-24), 31 => if m == 0.0 { s * f32::INFINITY } else { f32::NAN }, _ => s * (1.0 + m / 1024.0) * 2f32.powi(e - 15) }
}

impl Engine {
    /// 지금 마당을 스테이징 버퍼로 복사하고 읽기를 건다 (read_start가 부른다)
    pub(super) fn nuc_read_start(&mut self) {
        if self.pending_nuc.is_some() { return; }
        let row = (self.aw * 8).div_ceil(256) * 256;
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("nuc_rb"), size: (row * self.ah) as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &self.nuc[0].tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &staging, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(self.ah) } },
            wgpu::Extent3d { width: self.aw, height: self.ah, depth_or_array_layers: 1 },
        );
        self.queue.submit([enc.finish()]);
        let flag = Arc::new(Mutex::new(None));
        let f2 = flag.clone();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |r| { *f2.lock().unwrap() = Some(r.is_ok()); });
        self.pending_nuc = Some((staging, row, flag));
    }
    /// 읽기가 끝났으면 rb.nuc에 옮긴다 (read_poll이 부른다)
    pub(super) fn nuc_read_poll(&mut self) {
        let done = match &self.pending_nuc { Some((_, _, f)) => f.lock().unwrap().is_some(), None => return };
        if !done { return; }
        let (buf, row, flag) = self.pending_nuc.take().unwrap();
        if !flag.lock().unwrap().unwrap() { return; }
        {
            let v = buf.slice(..).get_mapped_range().expect("map");
            let (aw, ah) = (self.aw as usize, self.ah as usize);
            self.rb.nuc.resize(aw * ah, [0.0; 4]);
            for y in 0..ah {
                for x in 0..aw {
                    let o = y * row as usize + x * 8;
                    let h = |k: usize| f16(u16::from_le_bytes([v[o + k * 2], v[o + k * 2 + 1]]));
                    self.rb.nuc[y * aw + x] = [h(0), h(1), h(2), h(3)];
                }
            }
        }
        buf.unmap();
    }
    /// 화면 좌표의 마당 값 [감마, 고속 중성자, 자기, 열중성자] (마지막으로 읽어 온 것)
    pub fn nuc_at(&self, x: f32, y: f32) -> [f32; 4] {
        let (cx, cy) = ((x / 4.0) as i64, (y / 4.0) as i64);
        if cx < 0 || cy < 0 || cx >= self.aw as i64 || cy >= self.ah as i64 { return [0.0; 4]; }
        self.rb.nuc.get(cy as usize * self.aw as usize + cx as usize).copied().unwrap_or([0.0; 4])
    }
}
