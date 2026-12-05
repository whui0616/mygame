// 폭굉 번짐 (shaders/detspread.wgsl): 고폭약의 반응 면을 실제 폭속(TNT 6,900 m/s)으로 번지게 한다.
// 예전엔 phys가 터진 이웃(1.5칸 안)을 보고 다음 세부 단계에 터뜨려서 세부 단계마다 1~2칸(약 50 m/s)씩만 번졌다
// (120칸 줄 장약이 다 터지는 데 약 1 ms, 실제 0.19 ms). 세부 단계마다 phys·shape 다음에 돈다.
// phys가 폭발 입자를 쓴 세부 단계에만 간접 디스패치로 돌아서, 폭발이 없을 때는 거의 비용이 없다.
use eframe::wgpu;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct DU { count: u32, nray: u32, dt: f32, sub: f32 }

pub struct DetSpread {
    p: wgpu::ComputePipeline, g: wgpu::BindGroup, pa: wgpu::ComputePipeline, ga: wgpu::BindGroup,
    u: wgpu::Buffer, args: wgpu::Buffer,
    /// 터진 입자 하나가 쏘는 광선 수 (0이면 끔: DET_RAYS=0 은 예전 동작)
    pub nray: u32,
}

impl DetSpread {
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, consts: &str, st: &wgpu::Buffer, grid: &wgpu::Buffer, mats: &wgpu::Buffer, slp: &wgpu::Buffer, lst: &wgpu::Buffer) -> Self {
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("detspread"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{}", include_str!("shaders/detspread.wgsl")).into()) });
        let ma = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("detargs"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{}", include_str!("shaders/detargs.wgsl")).into()) });
        let cp = |m: &wgpu::ShaderModule, ep: &str| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(ep), layout: None, module: m, entry_point: Some(ep), compilation_options: Default::default(), cache: None });
        let (p, pa) = (cp(&m, "main"), cp(&ma, "mkargs"));
        let u = d.create_buffer(&wgpu::BufferDescriptor { label: Some("detspread_u"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let args = d.create_buffer(&wgpu::BufferDescriptor { label: Some("detspread_args"), size: 16, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT, mapped_at_creation: false });
        fn en(i: u32, b: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: i, resource: b.as_entire_binding() } }
        let g = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("detspread"), layout: &p.get_bind_group_layout(0), entries: &[en(0, st), en(1, grid), en(2, mats), en(3, slp), en(4, &u)] });
        let ga = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("detargs"), layout: &pa.get_bind_group_layout(0), entries: &[en(0, lst), en(1, &args), en(2, &u)] });
        let nray = std::env::var("DET_RAYS").ok().and_then(|v| v.parse().ok()).unwrap_or(32);
        DetSpread { p, g, pa, ga, u, args, nray }
    }
    /// 묶음마다 한 번: 입자 수와 세부 단계 시간 간격
    pub fn prepare(&self, q: &wgpu::Queue, count: u32, dt: f32, sub: u32) {
        q.write_buffer(&self.u, 0, bytemuck::bytes_of(&DU { count, nray: self.nray, dt, sub: sub as f32 }));
    }
    /// 세부 단계마다 phys·shape 다음에
    pub fn dispatch(&self, cp: &mut wgpu::ComputePass<'_>) {
        cp.set_pipeline(&self.pa); cp.set_bind_group(0, &self.ga, &[]); cp.dispatch_workgroups(1, 1, 1);
        cp.set_pipeline(&self.p); cp.set_bind_group(0, &self.g, &[]); cp.dispatch_workgroups_indirect(&self.args, 0);
    }
}

/// PROBE=1 PROBE_SCENE=det: 바닥에 PROBE_LINE(기본 120)×3칸 줄 장약(PROBE_EXM, 기본 TNT)을 왼쪽 끝에서 기폭하고
/// 세부 단계 하나씩(dt = PROBE_DT, 기본 1) 돌리며 남은 장약을 센다. 다 터지는 데 걸린 게임 시간으로 번지는 속도를 낸다.
pub fn probe(e: &mut crate::engine::Engine) {
    use crate::engine::{SpawnOpt, F_PIN, CELL_M};
    e.reset();
    let (w, h) = (e.w as i32, e.h as i32);
    let len: i32 = std::env::var("PROBE_LINE").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
    let dt: f32 = std::env::var("PROBE_DT").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
    let key = std::env::var("PROBE_EXM").unwrap_or("TNT".into());
    let ex = if key == "H" { e.db.el["H"] } else { e.db.id(&key) };
    let wall = e.db.id("WALL");
    for x in 0..w { for y in h - 4..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt { flags: F_PIN, ..Default::default() }); } }
    let x0 = 60;
    for x in x0..x0 + len { for y in h - 7..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, ex, SpawnOpt::default()); } }
    e.frame(false, false);
    // 몇 프레임 두어 자리 잡고 잠들게 (잠든 장약도 번져야 한다)
    let settle: usize = std::env::var("PROBE_SETTLE").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    for _ in 0..settle { e.frame(true, false); }
    // 기폭: 왼쪽 끝에 3000 °C 장약 한 줄(3칸). 남은 수에는 이 기폭 장약도 들어간다
    for y in h - 7..h - 4 { e.spawn(x0 as f32 - 0.5, y as f32 + 0.5, ex, SpawnOpt { temp: Some(3000.0), ..Default::default() }); }
    let base = e.sub_steps; let t0 = e.sim_t; let n0 = len * 3 + 3;
    let nsub: usize = std::env::var("PROBE_NSUB").ok().and_then(|v| v.parse().ok()).unwrap_or(400);
    let mut done = None;
    // PROBE_FR: 한 번 부를 때 도는 세부 단계 수 (게임처럼 48이면 프레임 단위)
    let fr: u32 = std::env::var("PROBE_FR").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    for k in 0..nsub {
        e.sub_steps = fr; e.dt = dt; e.frame(true, false); e.read_sync();
        let xs: Vec<f32> = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] as usize == ex).map(|s| e.rb.data[s * 8][0]).collect();
        let t = (e.sim_t - t0) * 1000.0;
        // PROBE_BURN: 불 붙은(F_BURN) 장약 입자의 온도·남은 타는 시간
        if std::env::var("PROBE_BURN").is_ok() { let aw = e.awake_list(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; if q[0] as usize == ex && (r[1] as i32 & 2) != 0 { println!("   타는 입자 #{s} T {:.0} aux {:.2} fl {} 깸 {}", q[1], q[3], r[1], aw.contains(&(s as u32))); } } }
        let lx = xs.iter().cloned().fold(f32::MAX, f32::min);
        if k < 12 || k % 10 == 0 || xs.is_empty() { println!("세부 {k:3} 게임 {t:7.4} ms 쪼갬 {:3}: 장약 남음 {:4}/{n0} 남은 왼쪽 끝 x {}", e.split, xs.len(), if xs.is_empty() { "-".into() } else { format!("{:.0}", lx - x0 as f32) }); }
        if xs.is_empty() { done = Some(t); break; }
    }
    e.sub_steps = base; e.dt = 1.0;
    match done {
        Some(t) => println!("{key} {len}칸({:.2} m) 다 터짐: {t:.3} ms → 번지는 속도 약 {:.0} m/s (표 폭속 {})", len as f32 * CELL_M, len as f32 * CELL_M / (t as f32 / 1000.0), crate::explosives::TABLE.iter().find(|x| x.key == key).map(|x| x.vod).unwrap_or(0.0)),
        None => println!("{key}: {nsub} 세부 단계 안에 다 안 터짐"),
    }
}
