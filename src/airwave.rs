// 공기 압력파 (shaders/airwave.wgsl): 실제 소리 속도로, 게임 시간에 맞춰 세부 단계마다 돈다.
//
// 예전(2026-12-04)엔 공기 1을 게임 한 프레임에 16번(한 번 0.67칸) 돌려 소리가 약 29 m/s였고(실제 343 m/s의 1/12),
// 게임 시간 한 프레임이 찰 때만 돌아서 슬로모션 1%에선 화면 100프레임 동안 압력이 전혀 안 생기다가 한꺼번에 뛰었다.
// 이제 한 번에 공기 칸 AIR_CI칸(1칸) 가는 계산을 세부 단계마다 (dt × 2.7)번 돌린다: 100%면 게임 한 프레임에 약 131번.
// 압력 → 속도(KG)와 속도 → 압력(KB)의 비(임피던스)는 그대로라, 같은 압력이 만드는 바람 세기는 예전과 같다.
use eframe::wgpu;

/// 실제 공기 속 소리 속도 m/s (20 °C). AIR_C 환경 변수로 바꿔 시험할 수 있다 (예전 값 29)
pub const C_SOUND: f32 = 343.0;
/// 한 번 돌 때 소리가 가는 공기 칸 수 (안정 한계 √2 아래로 여유 있게)
const AIR_CI: f32 = 1.0;

pub struct AirWave {
    p_src: wgpu::ComputePipeline, p: wgpu::ComputePipeline, g: [wgpu::BindGroup; 2],
    aw: u32, ah: u32,
    /// 세부 단계(dt=1) 하나에 도는 횟수
    pub it_per_sub: f32,
    acc: f32,
}

impl AirWave {
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, consts: &str, air: [&wgpu::TextureView; 2], src: &wgpu::TextureView, faces: &wgpu::Buffer, tc: &wgpu::Buffer, aw: u32, ah: u32, sub: u32) -> Self {
        let c = std::env::var("AIR_C").ok().and_then(|v| v.parse().ok()).unwrap_or(C_SOUND);
        let cell = 4.0 * crate::engine::CELL_M;
        let it_per_sub = c * crate::engine::sub_s(sub) / cell / AIR_CI;
        let nf = it_per_sub * sub as f32;
        // 같은 임피던스(KB/KG = 10, 2026-12-04 값)에서 한 번에 AIR_CI칸: 소리 = √(2·KG·KB) 칸/번
        let kg = AIR_CI / 20f32.sqrt();
        let kb = 10.0 * kg;
        // 게임 한 프레임당 감쇠·번짐·찬 칸 새기는 예전(16번)과 같게 나눈다
        let k = format!("const AIR_NF: f32 = {nf:.4}; const AIR_KG: f32 = {kg:.6}; const AIR_KB: f32 = {kb:.6};\nconst AIR_DV: f32 = {:.9}; const AIR_DP: f32 = {:.9}; const AIR_LK: f32 = {:.9}; const AIR_DF: f32 = {:.7};\n",
            0.995f32.powf(1.0 / nf), 0.993f32.powf(1.0 / nf), 0.7f32.powf(16.0 / nf), 0.02 * 16.0 / nf);
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("airwave"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{k}{}", include_str!("shaders/airwave.wgsl")).into()) });
        use wgpu::{BindGroupLayoutEntry as E, ShaderStages as S, BindingType as B};
        let tex = |i| E { binding: i, visibility: S::COMPUTE, ty: B::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None };
        let sto = |i| E { binding: i, visibility: S::COMPUTE, ty: B::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("airwave"), entries: &[
            tex(0), tex(1),
            E { binding: 2, visibility: S::COMPUTE, ty: B::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: wgpu::TextureFormat::Rgba16Float, view_dimension: wgpu::TextureViewDimension::D2 }, count: None },
            sto(3), sto(4),
        ] });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("airwave"), bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
        let mk = |ep: &str| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(ep), layout: Some(&pl), module: &m, entry_point: Some(ep), compilation_options: Default::default(), cache: None });
        let (p_src, p) = (mk("step_src"), mk("step"));
        use wgpu::BindingResource as R;
        let en = |i, r| wgpu::BindGroupEntry { binding: i, resource: r };
        let g = [0usize, 1].map(|k| d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("airwave"), layout: &bgl, entries: &[
            en(0, R::TextureView(air[k])), en(1, R::TextureView(src)), en(2, R::TextureView(air[1 - k])), en(3, faces.as_entire_binding()), en(4, tc.as_entire_binding()),
        ] }));
        AirWave { p_src, p, g, aw, ah, it_per_sub, acc: 0.0 }
    }
    pub fn reset(&mut self) { self.acc = 0.0; }
    pub fn acc(&self) -> f32 { self.acc }
    pub fn set_acc(&mut self, a: f32) { self.acc = a; }
    /// 세부 단계 하나(시간 간격 dt)만큼: 두 번씩 묶어(air[0] → air[1] → air[0]) 필요한 만큼 돈다. 돌았으면 true (원천을 비워야 함)
    pub fn substep(&mut self, enc: &mut wgpu::CommandEncoder, dt: f32) -> bool { let n = self.take_n(dt); self.encode_n(enc, n) }
    /// 이 세부 단계(dt)에 돌 횟수를 정한다 (기록과 나눠, 여러 스레드가 기록할 수 있게)
    pub fn take_n(&mut self, dt: f32) -> u32 {
        self.acc += dt * self.it_per_sub * 0.5;
        let n = self.acc.floor() as u32;
        self.acc -= n as f32;
        n
    }
    pub fn encode_n(&self, enc: &mut wgpu::CommandEncoder, n: u32) -> bool {
        if n == 0 { return false; }
        let mut cp = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("airwave"), timestamp_writes: None });
        let (gx, gy) = (self.aw.div_ceil(8), self.ah.div_ceil(8));
        for k in 0..2 * n {
            cp.set_pipeline(if k == 0 { &self.p_src } else { &self.p });
            cp.set_bind_group(0, &self.g[(k % 2) as usize], &[]);
            cp.dispatch_workgroups(gx, gy, 1);
        }
        true
    }
}

// 압력파 측정: 탁 트인 바닥 위 TNT가 터진 뒤 공기 압력 앞면이 몇 m/s로 퍼지는지, 장약이 얼마나 빨리 다 터지는지.
// PROBE=1 PROBE_SCENE=airwave  (PROBE_SPEED 재생 속도 %, 기본 100 / PROBE_NF 화면 프레임 / PROBE_TNT 장약 한 변 칸)
use crate::engine::{Engine, SpawnOpt, F_PIN, CELL_M};

pub fn probe(e: &mut Engine) {
    e.reset();
    let (w, h) = (e.w as i32, e.h as i32);
    let speed: f32 = std::env::var("PROBE_SPEED").ok().and_then(|v| v.parse().ok()).unwrap_or(100.0);
    let nf: usize = std::env::var("PROBE_NF").ok().and_then(|v| v.parse().ok()).unwrap_or(if speed >= 100.0 { 12 } else { 40 });
    let tn: i32 = std::env::var("PROBE_TNT").ok().and_then(|v| v.parse().ok()).unwrap_or(6);
    let ex = e.db.id(&std::env::var("PROBE_EXM").unwrap_or("TNT".into()));
    let wall = e.db.id("WALL");
    for x in 0..w { for y in h - 4..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt { flags: F_PIN, ..Default::default() }); } }
    let cx = w / 4;
    // PROBE_LINE=길이: 바닥에 길이×3 줄 장약을 왼쪽 끝에서 기폭 (폭굉이 장약을 지나가는 속도)
    let line: i32 = std::env::var("PROBE_LINE").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let (x0, x1, th) = if line > 0 { (cx, cx + line, 3) } else { (cx - tn / 2, cx + tn / 2, tn) };
    for x in x0..x1 { for y in h - 4 - th..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, ex, SpawnOpt::default()); } }
    e.frame(false, false);
    let ig = if line > 0 { x0 - 1 } else { cx };
    e.spawn(ig as f32 + 0.5, (h - 5) as f32 + 0.5, ex, SpawnOpt { temp: Some(3000.0), ..Default::default() });
    // PROBE_SUB1=n: 세부 단계를 하나씩 n번 (dt=1) 돌리며 남은 장약을 센다 (폭굉이 세부 단계마다 몇 칸 번지는지)
    if let Some(n) = std::env::var("PROBE_SUB1").ok().and_then(|v| v.parse::<usize>().ok()) {
        let base = e.sub_steps; let t0 = e.sim_t;
        for k in 0..n {
            e.sub_steps = 1; e.dt = 1.0; e.frame(true, false); e.read_sync();
            let mut xs: Vec<f32> = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] as usize == ex).map(|s| e.rb.data[s * 8][0]).collect();
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
            println!("세부 {k:3} (게임 {:.3} ms, 쪼갬 {}): 장약 남음 {} 왼쪽 끝 x {:?}", (e.sim_t - t0) * 1000.0, e.split, xs.len(), xs.first());
            if xs.is_empty() { break; }
        }
        e.sub_steps = base;
        return;
    }
    let mut tc = crate::snapshot::TimeCtl::default();
    tc.set(speed);
    let base = e.sub_steps.max(1);
    let t0 = e.sim_t;
    let (mut pmax_all, mut last): (f32, Option<(f64, f32)>) = (0.0, None);
    let mut speeds = Vec::new();
    println!("격자 {}×{} 칸, 공기 칸 {}×{} (공기 칸 {:.2} cm), 속도 {speed}%", w, h, w / 4, h / 4, 4.0 * CELL_M * 100.0);
    for f in 1..=nf {
        let tf = std::time::Instant::now();
        let (n, dt) = tc.steps(base, true);
        tc.run(e, n, dt);
        e.read_sync();
        let ms_frame = tf.elapsed().as_secs_f32() * 1000.0;
        let left = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] as usize == ex).count();
        let lx = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] as usize == ex).map(|s| e.rb.data[s * 8][0]).fold(f32::MAX, f32::min);
        if line > 0 { println!("   장약 남음 {left}, 남은 장약 왼쪽 끝 x {lx:.1} (기폭점 x {ig})"); }
        let (aw, _ah, air) = e.read_air();
        // 바닥 바로 위 줄(공기 칸)에서 오른쪽으로: 압력 최고 칸과 앞면(최고 압력의 2%를 넘는 가장 먼 칸)
        let row = ((h - 6) / 4) as u32; let c0 = (cx / 4) as u32;
        let mut pk = (0.0f32, c0); let mut pm = 0.0f32;
        for x in c0..aw { let p = air[(row * aw + x) as usize][2]; pm = pm.max(p.abs()); if p > pk.0 { pk = (p, x); } }
        pmax_all = pmax_all.max(pm);
        let thr = 0.02 * pmax_all.max(1e-3);
        let mut front = c0;
        for x in c0..aw { if air[(row * aw + x) as usize][2].abs() > thr { front = x; } }
        let t_ms = (e.sim_t - t0) * 1000.0;
        let d_m = (front - c0) as f32 * 4.0 * CELL_M;
        let pk_m = (pk.1 - c0) as f32 * 4.0 * CELL_M;
        let v = if let Some((lt, ld)) = last { if t_ms > lt && d_m > ld { ((d_m - ld) as f64 / ((t_ms - lt) / 1000.0)) as f32 } else { 0.0 } } else { 0.0 };
        if v > 0.0 && front + 2 < aw { speeds.push(v); }
        last = Some((t_ms, d_m));
        let sa: f32 = air.iter().map(|v| v[2].abs()).sum(); let po = air[(row * aw + c0) as usize][2];
        println!("f{f:3}: 게임 {t_ms:8.3} ms | 장약 남음 {left:3} | 앞면 {d_m:6.3} m  최고압 위치 {pk_m:6.3} m (p {:.2}) | 앞면 속도 {v:7.1} m/s | 기폭점 p {po:6.2} Σ|p| {sa:8.1} | 화면 프레임 {ms_frame:.0} ms", pk.0);
        if front + 2 >= aw && std::env::var("PROBE_LONG").is_err() { break; }
    }
    if !speeds.is_empty() { println!("앞면 평균 속도 {:.1} m/s ({}개 구간)", speeds.iter().sum::<f32>() / speeds.len() as f32, speeds.len()); }
}
