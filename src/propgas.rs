// 화약 연소 가스의 압력 (shaders/propgas.wgsl). 포신 속 화약이 타면 갇힌 가스가 이상 기체 압력으로 포탄을 민다.
//
// 흑색 화약 입자는 불이 붙으면 '화약 가스'(M_PGAS: 타는 알갱이 + 연소 가스, 질량은 화약 그대로)가 된다 (phys.wgsl).
// 이 모듈은 세부 단계마다 (phys 바로 앞) 가스가 실제로 차지한 부피를 칸 단위 보로노이로 세고,
// 그 부피로 p = nRT/V를 정해 고체 면을 p·A로 민다. 가스끼리는 압력 차이로 서로 민다. 작용·반작용이 같아 운동량이 보존된다.
// phys는 그 힘으로 가속하고, 단열 팽창으로 식고(가스가 한 일만큼), 압력에 따라 빨리 타고(r ∝ p^0.5).
// 화약·가스가 없는 장면은 CPU가 패스를 아예 건너뛴다 (간접 디스패치는 인자가 0이어도 실제 GPU에서 비쌌다). PG_OFF=1이면 예전처럼 화약이 잠깐 뒤 불꽃으로 터진다.
use eframe::wgpu;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PGU { count: u32, active: u32, dt: f32, sub: f32 }

pub struct PropGas {
    p_args: wgpu::ComputePipeline, p_unmask: wgpu::ComputePipeline, ps: [wgpu::ComputePipeline; 7], g: wgpu::BindGroup, ga: wgpu::BindGroup,
    u: wgpu::Buffer, args: wgpu::Buffer, _pown: wgpu::Buffer,
    pub pix: wgpu::Buffer, pub pg: wgpu::Buffer,
    /// gaswall이 막아 세운 화약 가스 운동량을 막은 화소에 쌓는다 (화소마다 x, y: g·칸/세부단계 × PGW_S). 다음 단계 face가 그 화소의 고체 힘으로 넘긴다
    pub wall: wgpu::Buffer,
    pub off: bool,
    np: u32,
}

impl PropGas {
    pub fn new(d: &wgpu::Device, consts: &str, mats: &wgpu::Buffer, cur: &wgpu::Buffer, w: u32, h: u32, np: u32) -> Self {
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("propgas"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{}", include_str!("shaders/propgas.wgsl")).into()) });
        use wgpu::{BindGroupLayoutEntry as E, BindingType as BT, BufferBindingType as BB, ShaderStages as SS};
        let sb = |i: u32, ro: bool| E { binding: i, visibility: SS::COMPUTE, ty: BT::Buffer { ty: BB::Storage { read_only: ro }, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("propgas"), entries: &[
            sb(0, true), sb(1, true), E { binding: 2, visibility: SS::COMPUTE, ty: BT::Buffer { ty: BB::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
            sb(3, false), sb(4, false), sb(5, false), sb(7, false), sb(8, false), sb(9, false)] });
        // 인자 버퍼는 간접 디스패치에 쓰이니 다른 패스의 바인드 그룹에 넣지 않는다 (한 디스패치 안에서 저장소·간접 동시 사용 금지)
        let bgla = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("propgas_a"), entries: &[
            E { binding: 2, visibility: SS::COMPUTE, ty: BT::Buffer { ty: BB::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None }, sb(4, false), sb(6, false)] });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("propgas"), bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
        let pla = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("propgas_a"), bind_group_layouts: &[Some(&bgla)], immediate_size: 0 });
        let cp = |ep: &str, pl: &wgpu::PipelineLayout| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(ep), layout: Some(pl), module: &m, entry_point: Some(ep), compilation_options: Default::default(), cache: None });
        let ps = ["clear", "mask", "relax", "seed", "vol", "press", "face"].map(|e| cp(e, &pl));
        let p_args = cp("mkargs", &pla);
        let p_unmask = cp("unmask", &pl);
        let st = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let buf = |l: &str, n: u64, us: wgpu::BufferUsages| d.create_buffer(&wgpu::BufferDescriptor { label: Some(l), size: n, usage: us, mapped_at_creation: false });
        let pix = buf("pg_pix", w as u64 * h as u64 * 16, st);
        let pg = buf("pg", (np as u64 * 4 + 8) * 4, st | wgpu::BufferUsages::COPY_SRC);
        let pgp = buf("pg_p", np as u64 * 4, st);
        let pown = buf("pg_own", w as u64 * h as u64 * 4, st);
        let wall = buf("pg_wall", w as u64 * h as u64 * 8, st);
        let pvs = buf("pg_pvs", w as u64 * h as u64 * 8, st);
        let u = buf("pg_u", 16, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        let args = buf("pg_args", 21 * 4, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT);
        fn en(i: u32, b: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: i, resource: b.as_entire_binding() } }
        let g = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("propgas"), layout: &bgl, entries: &[en(0, mats), en(1, cur), en(2, &u), en(3, &pix), en(4, &pg), en(5, &pgp), en(7, &pown), en(8, &wall), en(9, &pvs)] });
        let ga = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("propgas_a"), layout: &bgla, entries: &[en(2, &u), en(4, &pg), en(6, &args)] });
        PropGas { p_args, p_unmask, ps, g, ga, u, args, _pown: pown, pix, pg, wall, np, off: std::env::var("PG_OFF").is_ok() }
    }
    /// 시험용 장부: 지난 읽기 뒤로 [풀린 고체, 가스, 고정된 것]이 받은 x 충격량 N·s (읽으면 0으로)
    pub fn ledger(&self, d: &wgpu::Device, q: &wgpu::Queue) -> [f64; 4] {
        let off = (self.np as u64 * 4 + 2) * 4;
        let rb = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: 16, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut enc = d.create_command_encoder(&Default::default()); enc.copy_buffer_to_buffer(&self.pg, off, &rb, 0, 16); enc.clear_buffer(&self.pg, off, Some(16)); q.submit([enc.finish()]);
        let sl = rb.slice(..); sl.map_async(wgpu::MapMode::Read, |_| {}); let _ = d.poll(wgpu::PollType::wait_indefinitely());
        let v: [i32; 4] = { let mr = sl.get_mapped_range().unwrap(); let x: &[i32] = bytemuck::cast_slice(&mr); [x[0], x[1], x[2], x[3]] };
        rb.unmap();
        [v[0] as f64 * 1e-4, v[1] as f64 * 1e-4, v[2] as f64 * 1e-4, v[3] as f64 * 1e-4]
    }
    /// 묶음마다: 입자 수, 이 묶음의 세부 단계 시간 간격, 세부 단계 수
    pub fn prepare(&self, q: &wgpu::Queue, count: u32, dt: f32, sub: u32) {
        q.write_buffer(&self.u, 0, bytemuck::bytes_of(&PGU { count, active: if self.off { 0 } else { 1 }, dt, sub: sub as f32 }));
    }
    /// 세부 단계마다 sleep 다음, phys 앞
    pub fn dispatch(&self, cp: &mut wgpu::ComputePass<'_>) {
        cp.set_pipeline(&self.p_args); cp.set_bind_group(0, &self.ga, &[]); cp.dispatch_workgroups(1, 1, 1);
        for (k, p) in self.ps.iter().enumerate() {
            cp.set_pipeline(p); cp.set_bind_group(0, &self.g, &[]); cp.dispatch_workgroups_indirect(&self.args, k as u64 * 12);
        }
    }
    /// 화약·가스가 없는 프레임: 인자만 다시 써서 '켜짐'을 끈다 (phys가 지난 칸 지도를 읽지 않게). 간접 디스패치는 안 낸다
    pub fn idle(&self, cp: &mut wgpu::ComputePass<'_>) {
        cp.set_pipeline(&self.p_args); cp.set_bind_group(0, &self.ga, &[]); cp.dispatch_workgroups(1, 1, 1);
    }
    /// 세부 단계 끝(강체 맞춤 뒤), gaswall 막기 앞: 막힘 칸을 끝 자리로 다시 그린다 (가스가 없으면 인자 0)
    pub fn remask(&self, cp: &mut wgpu::ComputePass<'_>) {
        cp.set_bind_group(0, &self.g, &[]);
        cp.set_pipeline(&self.p_unmask); cp.dispatch_workgroups_indirect(&self.args, 0);
        cp.set_pipeline(&self.ps[1]); cp.dispatch_workgroups_indirect(&self.args, 12);
    }
}

/// 압력 p(bar)인 가스 입자가 한 세부 단계에 0.3칸 넘게 밀리지 않게 세부 단계를 쪼갤 '가상 속도' (칸/세부 단계). sleep.wgsl과 같은 식
pub fn vsig(p_bar: f32, mass_g: f32, sub: u32) -> f32 {
    if p_bar <= 0.0 { return 0.0; }
    let s = crate::engine::sub_s(sub);
    let a1 = 3.0 * 1e-4 * p_bar * 1e5 / (mass_g.max(0.01) * 1e-3) * s * s / crate::engine::CELL_M;
    0.5 * (a1 / 0.3).sqrt()
}
/// 한도를 넘는 가스 알이 드문지 (PG_FEW, 기본 3%). 많으면 한도를 안 쓴다: 약실에서는 대부분이 고압이라 한도까지만 쪼개면 포구 속도가 476 → 290 m/s로 떨어졌다
pub fn few_over(over: u32, total: u32) -> bool { static V: std::sync::OnceLock<f32> = std::sync::OnceLock::new(); over as f32 <= total as f32 * *V.get_or_init(|| std::env::var("PG_FEW").ok().and_then(|v| v.parse().ok()).unwrap_or(0.03)) }
/// PG_VCAP(기본 16칸/세부 단계 = 32배 쪼갬): 가스 압력이 부르는 쪼갬의 한도. 넘으면 게임 시간이 느려지는데, 갓 탄 가스 한두 알이 1만 기압이라
/// 유폭 내내 게임 시간이 0.3배였다. 넘는 알은 propgas의 압력 상한(한 단계 0.3칸)이 안정시킨다. 0이면 한도 없음(예전)
pub fn vsig_cap() -> f32 { static V: std::sync::OnceLock<f32> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("PG_VCAP").ok().and_then(|v| v.parse::<f32>().ok()).map(|v| if v > 0.0 { v } else { 1e9 }).unwrap_or(16.0)) }

/// PGAS_V=1: 화약 가스 알갱이 속도도 세부 단계 쪼개기에 넣는다 (예전 동작, 비교용)
pub fn count_vel() -> bool { static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("PGAS_V").is_ok()) }

/// PG_BURST_OFF=1: 가스 압력으로 고정 벽(포신)이 터지는 판정을 끈다 (비교용, phys pad3 8)
pub fn burst_off() -> bool { static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("PG_BURST_OFF").is_ok()) }
/// PSMOKE_OFF=1: 다 탄 화약 가스가 예전처럼 짧게 사는 검은 연기가 된다 (흰 화약 연기 구름 끔)
pub fn psmoke_off() -> bool { static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("PSMOKE_OFF").is_ok()) }
