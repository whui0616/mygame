// 공기 습기 (shaders/airvap.wgsl). 공기 칸마다 수증기 양을 정수 µg으로 두고, 바람에 나르고 섞는다.
// phys.wgsl은 pool에 넣고(식은 증기 입자가 공기에 섞임) 가져간다(이슬점보다 차가운 면에 맺힘). hum = (수증기 g, 이슬점 °C).
// 칸 번호는 공기 칸 배치(cy * aw + cx)로 airTC와 같다.
use eframe::wgpu;

/// 화면을 이만한 깊이(m) 방의 단면으로 보고, 그 방 공기 전체가 수증기를 담는다
pub const VAP_DEPTH_M: f32 = 1.0;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct VU { aw: i32, ah: i32, kd: f32, vd: f32, c0: f32, p0: f32, p1: f32, p2: f32 }

pub struct AirVap {
    /// phys가 atomicAdd로 넣고 가져가는 수증기 (i32 µg)
    pub pool: wgpu::Buffer,
    /// (수증기 g, 이슬점 °C), 읽기 전용
    pub hum: wgpu::Buffer,
    cur: wgpu::Buffer,
    p_collect: wgpu::ComputePipeline, p_step: wgpu::ComputePipeline,
    g_collect: wgpu::BindGroup, g_step: wgpu::BindGroup, u_buf: wgpu::Buffer, aw: u32, ah: u32,
    /// 섞임 계수 (airtemp와 같음)
    pub kd: f32,
}

impl AirVap {
    pub fn bufs(d: &wgpu::Device, aw: u32, ah: u32) -> (wgpu::Buffer, wgpu::Buffer) {
        let su = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC;
        let n = (aw * ah) as u64;
        let mk = |l: &str, s: u64| d.create_buffer(&wgpu::BufferDescriptor { label: Some(l), size: s, usage: su, mapped_at_creation: false });
        (mk("air_vpool", n * 4), mk("air_hum", n * 8))
    }
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, consts: &str, b: (wgpu::Buffer, wgpu::Buffer), mask: &wgpu::Buffer, faces: &wgpu::Buffer, air: &wgpu::TextureView, tc: &wgpu::Buffer, aw: u32, ah: u32) -> Self {
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("airvap"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{}", include_str!("shaders/airvap.wgsl")).into()) });
        let cp = |e: &str| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(e), layout: None, module: &m, entry_point: Some(e), compilation_options: Default::default(), cache: None });
        let (p_collect, p_step) = (cp("collect"), cp("step"));
        let u_buf = d.create_buffer(&wgpu::BufferDescriptor { label: Some("airvap_u"), size: std::mem::size_of::<VU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let (pool, hum) = b;
        let cur = d.create_buffer(&wgpu::BufferDescriptor { label: Some("air_vcur"), size: (aw * ah) as u64 * 4, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        fn en(i: u32, r: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: i, resource: r } }
        let g_collect = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("airvap_c"), layout: &p_collect.get_bind_group_layout(0), entries: &[
            en(0, cur.as_entire_binding()), en(2, pool.as_entire_binding()), en(8, u_buf.as_entire_binding()),
        ] });
        let g_step = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("airvap_s"), layout: &p_step.get_bind_group_layout(0), entries: &[
            en(0, cur.as_entire_binding()), en(2, pool.as_entire_binding()), en(3, hum.as_entire_binding()),
            en(4, mask.as_entire_binding()), en(5, faces.as_entire_binding()), en(6, wgpu::BindingResource::TextureView(air)), en(7, tc.as_entire_binding()), en(8, u_buf.as_entire_binding()),
        ] });
        AirVap { pool, hum, cur, p_collect, p_step, g_collect, g_step, u_buf, aw, ah, kd: 0.06 }
    }
    pub fn reset(&self, q: &wgpu::Queue) {
        let n = (self.aw * self.ah) as usize;
        q.write_buffer(&self.pool, 0, bytemuck::cast_slice(&vec![0i32; n]));
        q.write_buffer(&self.hum, 0, bytemuck::cast_slice(&vec![[0.0f32, -100.0]; n]));
    }
    /// 공기 칸 (cx, cy)에 수증기 µg을 넣는다 (시험·도구용. 그 칸 값을 덮어쓴다)
    pub fn set_cell(&self, q: &wgpu::Queue, cx: u32, cy: u32, ug: i32) {
        q.write_buffer(&self.pool, ((cy * self.aw + cx) * 4) as u64, bytemuck::bytes_of(&ug));
    }
    /// 공기 단계 안에서 (airtemp 다음: 새 공기 온도로 이슬점을 구한다)
    pub fn step(&self, q: &wgpu::Queue, enc: &mut wgpu::CommandEncoder) {
        let l = crate::engine::CELL_M;
        q.write_buffer(&self.u_buf, 0, bytemuck::bytes_of(&VU { aw: self.aw as i32, ah: self.ah as i32, kd: self.kd, vd: VAP_DEPTH_M / l, c0: 16.0 * l * l * l, p0: 0.0, p1: 0.0, p2: 0.0 }));
        let mut cp = enc.begin_compute_pass(&Default::default());
        let (gx, gy) = (self.aw.div_ceil(8), self.ah.div_ceil(8));
        cp.set_pipeline(&self.p_collect); cp.set_bind_group(0, &self.g_collect, &[]); cp.dispatch_workgroups(gx, gy, 1);
        cp.set_pipeline(&self.p_step); cp.set_bind_group(0, &self.g_step, &[]); cp.dispatch_workgroups(gx, gy, 1);
    }
}

#[cfg(test)]
mod tests {
    // 소프트웨어 GPU(lavapipe 등): cargo test --release airvap -- --nocapture
    use crate::engine::{Engine, SpawnOpt, F_PIN};
    use eframe::wgpu;
    fn engine() -> Option<Engine> {
        let inst = wgpu::Instance::default();
        let ad = pollster::block_on(inst.request_adapter(&Default::default())).ok()?;
        let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
        let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).ok()?;
        Some(Engine::new(&dev, &q))
    }
    fn vap_in(e: &Engine, x0: u32, x1: u32, y0: u32, y1: u32) -> f64 {
        let aw = (e.w / 4) as usize; let mut s = 0.0;
        for y in y0..y1 { for x in x0..x1 { s += e.rb.hum[y as usize * aw + x as usize][0] as f64; } }
        s
    }
    #[test]
    fn airvap_all() {
        let Some(mut e) = engine() else { eprintln!("GPU 없음: 건너뜀"); return; };
        let (w, h) = (e.w as i32, e.h as i32);
        // 바닥 위 뜨거운 강철(위로 바람) 옆에 수증기 2 g, 그리고 닫힌 벽 상자 안에 1 g
        let wall = e.db.id("WALL"); let steel = e.db.id("STEEL");
        let pin = SpawnOpt { flags: F_PIN, ..Default::default() };
        for x in 0..w { for y in h - 4..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, pin); } }
        for x in 220..240 { for y in h - 14..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, steel, SpawnOpt { temp: Some(700.0), flags: F_PIN, ..Default::default() }); } }
        let (b0, b1) = (100, 140);
        for x in b0..=b1 { for y in [40, 80] { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, pin); } }
        for y in 40..=80 { for x in [b0, b1] { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, pin); } }
        e.frame(false, false);
        let cy = ((h - 20) / 4) as u32;
        e.vapor_set_cell(57, cy, 2_000_000);
        e.vapor_set_cell(30, 15, 1_000_000);
        e.frame(true, false); e.read_sync();
        let g0 = e.rb.air_vapor_g;
        let peak0 = e.air_at(57.0 * 4.0 + 2.0, cy as f32 * 4.0 + 2.0);
        for _ in 0..240 { e.frame(true, false); }
        e.read_sync();
        let g1 = e.rb.air_vapor_g;
        let in_box = vap_in(&e, 25, 36, 10, 21);
        let out_box = g1 - in_box;
        let peak1 = e.air_at(57.0 * 4.0 + 2.0, cy as f32 * 4.0 + 2.0);
        // 위로 올라간 몫: 처음 칸보다 위쪽 줄에 있는 수증기
        let up = vap_in(&e, 40, 75, 0, cy - 3);
        println!("수증기 합 {g0:.6} g → {g1:.6} g, 상자 안 {in_box:.6} g, 밖 {out_box:.6} g, 위로 간 몫 {up:.4} g");
        println!("처음 칸 {peak0:?} → {peak1:?}");
        assert!((g0 - 3.0).abs() < 1e-4, "넣은 3 g이 보여야 함: {g0}");
        assert!((g1 - g0).abs() < 1e-5, "수증기 합이 보존돼야 함: {g0} → {g1}");
        assert!((in_box - 1.0).abs() < 1e-5, "벽 상자 안 1 g은 밖으로 새지 않아야 함: {in_box}");
        assert!(peak1.vapor_g < 0.5 * peak0.vapor_g, "수증기가 퍼져야 함");
        assert!(up > 0.05, "더운 공기 기둥을 따라 위로 올라가야 함: {up}");
        assert!(peak0.dew_c > 0.0 && peak0.dew_c <= 100.0, "2 g이 한 칸(깊이 1 m)에 있으면 이슬점이 영상이어야 함: {}", peak0.dew_c);
    }
}
