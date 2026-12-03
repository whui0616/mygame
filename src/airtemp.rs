// 공기 온도 (shaders/airtemp.wgsl). 공기 칸마다 주변보다 더 가진 열 E(J)와, 그로부터 구한 (온도, 열용량) tc를 둔다.
// phys.wgsl이 대류 열을 acc에 주고받고, field.wgsl air1이 tc로 더운 공기를 띄우며, 그리기 온도 보기가 tc를 칠한다.
use eframe::wgpu;

/// 공기 칸 하나(4×4 입자 칸 × 깊이 1칸)가 비어 있을 때 열용량 J/K: 부피 × 1.204 kg/m³ × 1005 J/(kg·K)
pub fn cell_cap() -> f32 { let l = crate::engine::CELL_M; 16.0 * l * l * l * 1.204 * 1005.0 }

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct TU { aw: i32, ah: i32, kd: f32, sky: f32, c0: f32, p0: f32, p1: f32, p2: f32 }

pub struct AirTemp {
    pub e: wgpu::Buffer, e2: wgpu::Buffer, pub acc: wgpu::Buffer, pub tc: wgpu::Buffer,
    p: wgpu::ComputePipeline, g: wgpu::BindGroup, u_buf: wgpu::Buffer, aw: u32, ah: u32, amb: f32,
    /// 섞임(난류 확산) 계수, 하늘로 빠지는 비율 (프레임마다)
    pub kd: f32, pub sky: f32,
    /// 판 앞뒤로 빠지는 비율 (프레임마다, 0.004 ≈ 4초)
    pub loss: f32,
}

impl AirTemp {
    /// 버퍼만 먼저 (phys·그리기 묶음에 쓰인다)
    pub fn bufs(d: &wgpu::Device, aw: u32, ah: u32) -> (wgpu::Buffer, wgpu::Buffer, wgpu::Buffer, wgpu::Buffer) {
        let su = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC;
        let n = (aw * ah) as u64;
        let mk = |l: &str, s: u64| d.create_buffer(&wgpu::BufferDescriptor { label: Some(l), size: s, usage: su, mapped_at_creation: false });
        (mk("air_e", n * 4), mk("air_e2", n * 4), mk("air_acc", n * 4), mk("air_tc", n * 8))
    }
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, consts: &str, b: (wgpu::Buffer, wgpu::Buffer, wgpu::Buffer, wgpu::Buffer), mask: &wgpu::Buffer, faces: &wgpu::Buffer, air: &wgpu::TextureView, aw: u32, ah: u32, amb: f32) -> Self {
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("airtemp"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{}", include_str!("shaders/airtemp.wgsl")).into()) });
        let p = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("airtemp"), layout: None, module: &m, entry_point: Some("step"), compilation_options: Default::default(), cache: None });
        let u_buf = d.create_buffer(&wgpu::BufferDescriptor { label: Some("airtemp_u"), size: std::mem::size_of::<TU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let (e, e2, acc, tc) = b;
        fn en(i: u32, r: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: i, resource: r } }
        let g = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("airtemp"), layout: &p.get_bind_group_layout(0), entries: &[
            en(0, e.as_entire_binding()), en(1, e2.as_entire_binding()), en(2, acc.as_entire_binding()), en(3, tc.as_entire_binding()),
            en(4, mask.as_entire_binding()), en(5, faces.as_entire_binding()), en(6, wgpu::BindingResource::TextureView(air)), en(7, u_buf.as_entire_binding()),
        ] });
        AirTemp { e, e2, acc, tc, p, g, u_buf, aw, ah, amb, kd: 0.06, sky: 0.01, loss: 0.004 }
    }
    pub fn reset(&self, q: &wgpu::Queue) {
        let n = (self.aw * self.ah) as usize;
        q.write_buffer(&self.e, 0, bytemuck::cast_slice(&vec![0.0f32; n]));
        q.write_buffer(&self.acc, 0, bytemuck::cast_slice(&vec![0i32; n]));
        let c = cell_cap();
        q.write_buffer(&self.tc, 0, bytemuck::cast_slice(&vec![[self.amb, c]; n]));
    }
    /// 공기 단계 안에서 (면 열림을 구한 뒤, air1 앞)
    pub fn step(&self, q: &wgpu::Queue, enc: &mut wgpu::CommandEncoder) {
        q.write_buffer(&self.u_buf, 0, bytemuck::bytes_of(&TU { aw: self.aw as i32, ah: self.ah as i32, kd: self.kd, sky: self.sky, c0: cell_cap(), p0: self.loss, p1: 0.0, p2: 0.0 }));
        {
            let mut cp = enc.begin_compute_pass(&Default::default());
            cp.set_pipeline(&self.p); cp.set_bind_group(0, &self.g, &[]); cp.dispatch_workgroups(self.aw.div_ceil(8), self.ah.div_ceil(8), 1);
        }
        enc.copy_buffer_to_buffer(&self.e2, 0, &self.e, 0, (self.aw * self.ah) as u64 * 4);
    }
}

#[cfg(test)]
mod tests {
    // 소프트웨어 GPU(lavapipe 등): cargo test --release airtemp -- --nocapture
    use crate::engine::{Engine, SpawnOpt, F_PIN};
    use eframe::wgpu;
    fn engine() -> Option<Engine> {
        let inst = wgpu::Instance::default();
        let ad = pollster::block_on(inst.request_adapter(&Default::default())).ok()?;
        let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
        let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).ok()?;
        Some(Engine::new(&dev, &q))
    }
    fn wall_box(e: &mut Engine, x0: i32, x1: i32, y0: i32, y1: i32) {
        let wall = e.db.id("WALL"); let o = SpawnOpt { flags: F_PIN, ..Default::default() };
        for x in x0..=x1 { e.spawn(x as f32 + 0.5, y0 as f32 + 0.5, wall, o); e.spawn(x as f32 + 0.5, y1 as f32 + 0.5, wall, o); }
        for y in y0..=y1 { e.spawn(x0 as f32 + 0.5, y as f32 + 0.5, wall, o); e.spawn(x1 as f32 + 0.5, y as f32 + 0.5, wall, o); }
    }
    fn mean_t(e: &Engine, x0: f32, x1: f32, y0: f32, y1: f32) -> f32 {
        let (mut s, mut n) = (0.0, 0.0);
        let mut y = y0; while y < y1 { let mut x = x0; while x < x1 { s += e.air_at(x, y).temp_c; n += 1.0; x += 4.0; } y += 4.0; }
        s / n
    }
    #[test]
    fn airtemp_all() {
        let Some(mut e) = engine() else { eprintln!("GPU 없음: 건너뜀"); return; };
        let amb = e.db.amb;
        // 1) 열 보존: 닫힌 벽 상자 안에 고정한 뜨거운 질소(복사 없음). 입자 열 + 공기 열이 그대로여야 한다
        let n2 = e.db.el["N"];
        wall_box(&mut e, 100, 160, 60, 100);
        for x in 120..140 { for y in 80..90 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, n2, SpawnOpt { temp: Some(500.0), flags: F_PIN, ..Default::default() }); } }
        e.frame(false, false); e.read_sync();
        let h0 = e.totals().heat_j;
        for _ in 0..60 { e.frame(true, false); }
        e.read_sync();
        let t = e.totals(); let h1 = t.heat_j;
        let inside = mean_t(&e, 104.0, 156.0, 64.0, 96.0); let outside = mean_t(&e, 20.0, 80.0, 64.0, 96.0);
        println!("보존: 열 {h0:.3} J → {h1:.3} J (공기 몫 {:.3} J), 상자 안 공기 {inside:.1}°C, 밖 {outside:.2}°C", e.rb.air_heat_j);
        assert!(h0 > 1.0, "처음 열이 있어야 함");
        assert!(e.rb.air_heat_j > 1.0, "공기가 열을 받아야 함");
        assert!((h1 - h0).abs() < 0.03 * h0, "열 합이 보존돼야 함: {h0} → {h1}");
        assert!(inside > amb + 5.0, "상자 안 공기가 데워져야 함");
        assert!((outside - amb).abs() < 0.5, "벽 밖 공기는 그대로여야 함: {outside}");
        // 2) 대류: 바닥 위 뜨거운 강철 덩어리. 위쪽 공기가 옆보다 덥고, 바람이 위로
        e.reset();
        let steel = e.db.id("STEEL"); let wall = e.db.id("WALL");
        let (w, h) = (e.w as i32, e.h as i32);
        for x in 0..w { for y in h - 4..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt { flags: F_PIN, ..Default::default() }); } }
        for x in 220..240 { for y in h - 14..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, steel, SpawnOpt { temp: Some(700.0), flags: F_PIN, ..Default::default() }); } }
        for _ in 0..120 { e.frame(true, false); }
        e.read_sync();
        let hy = (h - 40) as f32;
        let above = mean_t(&e, 220.0, 240.0, hy, hy + 16.0); let side = mean_t(&e, 120.0, 140.0, hy, hy + 16.0);
        let mut vy = 0.0; let mut k = 0.0; let mut y = hy; while y < (h - 16) as f32 { let mut x = 222.0; while x < 240.0 { vy += e.air_at(x, y).vy; k += 1.0; x += 4.0; } y += 4.0; }
        vy /= k;
        let a = e.air_at(230.0, (h - 18) as f32);
        println!("대류: 덩어리 위 공기 {above:.1}°C, 옆 {side:.1}°C, 위쪽 평균 바람 vy {vy:.4}, 바로 위 칸 {a:?}");
        assert!(above > side + 3.0, "더운 공기가 덩어리 위로 올라가야 함");
        assert!(vy < 0.0, "덩어리 위 바람은 위로(음수) 불어야 함");
    }
}
