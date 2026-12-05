//! 판 휨: 입자 단위 겹침 영역 모양 맞추기 (shaders/lsm.wgsl). 고정된 납작한 연성 금속판의 입자를 '판 입자'(F_LSM)로 표시하고 (덩어리 번호는 그대로),
//! 세부 단계마다 shape 다음에 영역 맞추기를 돌린다. 판 입자가 하나도 없으면 아무것도 하지 않는다.
use eframe::wgpu;
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct LU { count: u32, gw: u32, gh: u32, w: i32, dt: f32, sub: f32, alpha: f32, beta: f32, heat: f32, conv: u32, tear: f32, yld: f32, ss: i32, lv: u32, p0: f32, p1: f32, amax: f32, q1: f32, q2: f32, q3: f32 }
/// 쉼 자세 격자 크기 (판마다 겹치지 않는 자리를 나눠 준다)
pub const GW: u32 = 2048;
pub const GH: u32 = 1024;

pub struct Lsm {
    p_conv: wgpu::ComputePipeline, p_region: wgpu::ComputePipeline, p_apply: wgpu::ComputePipeline, p_hsum: wgpu::ComputePipeline, p_heat: wgpu::ComputePipeline, p_eclr: wgpu::ComputePipeline,
    eacc: wgpu::Buffer, edbg: wgpu::Buffer,
    g: Vec<wgpu::BindGroup>, ub: Vec<wgpu::Buffer>, pub conv: wgpu::Buffer,
    /// 단계마다 (반지름, 표본 간격), 큰 것부터 (LSM_LEVELS="24:6,6:2,2:1")
    pub levels: Vec<(i32, i32)>,
    pub iters: u32, pub w: i32, pub alpha: f32, pub beta: f32, pub heat: f32, pub tear: f32, pub yld: f32, pub velk: f32, pub amax: f32, pub amax_w: i32, pub frac: f32, pub plug: f32,
    /// 이번 프레임 conv 버퍼에 요청을 적었나
    pub conv_on: std::sync::atomic::AtomicBool,
    /// 판 입자로 바꾼 적이 있나 (없으면 패스를 건너뜀)
    pub live: bool,
    /// 격자 자리 나누기: 다음 판을 놓을 x, 지금 줄의 y, 줄 높이
    cur: [u32; 3],
}

impl Lsm {
    pub fn new(d: &wgpu::Device, consts: &str, mat: &wgpu::Buffer, st: &wgpu::Buffer, np: u32) -> Self {
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("lsm"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{}", include_str!("shaders/lsm.wgsl")).into()) });
        let sto = |ro: bool| wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: ro }, has_dynamic_offset: false, min_binding_size: None };
        let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("lsm"), entries: &[
            ent(0, sto(true)), ent(1, sto(false)), ent(2, sto(false)), ent(3, sto(false)), ent(4, sto(false)), ent(5, sto(false)),
            ent(6, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
            ent(7, sto(false)), ent(8, sto(false)),
        ] });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("lsm"), bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
        let mk = |e: &str| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("lsm"), layout: Some(&pl), module: &m, entry_point: Some(e), compilation_options: Default::default(), cache: None });
        let sb = |l: &str, n: u64, extra: wgpu::BufferUsages| d.create_buffer(&wgpu::BufferDescriptor { label: Some(l), size: n, usage: wgpu::BufferUsages::STORAGE | extra, mapped_at_creation: false });
        let grid = sb("lsm_grid", GW as u64 * GH as u64 * 4, wgpu::BufferUsages::empty());
        let orig = sb("lsm_orig", np as u64 * 8, wgpu::BufferUsages::empty());
        let reg = sb("lsm_reg", np as u64 * 64, wgpu::BufferUsages::empty());
        let dke = sb("lsm_dke", np as u64 * 4, wgpu::BufferUsages::empty());
        let eacc = sb("lsm_eacc", 16, wgpu::BufferUsages::COPY_SRC);
        let edbg = d.create_buffer(&wgpu::BufferDescriptor { label: Some("lsm_edbg"), size: 16, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let conv = sb("lsm_conv", np as u64 * 16, wgpu::BufferUsages::COPY_DST);
        let levels: Vec<(i32, i32)> = std::env::var("LSM_LEVELS").unwrap_or("24:6,6:2,2:1".into()).split(',')
            .filter_map(|t| { let mut it = t.split(':'); Some((it.next()?.trim().parse().ok()?, it.next()?.trim().parse().ok()?)) }).filter(|l: &(i32, i32)| l.1 >= 1 && l.0 >= l.1).collect();
        let levels = if levels.is_empty() { vec![(2, 1)] } else { levels };
        let ub: Vec<wgpu::Buffer> = levels.iter().map(|_| d.create_buffer(&wgpu::BufferDescriptor { label: Some("lsm_u"), size: std::mem::size_of::<LU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })).collect();
        let g: Vec<wgpu::BindGroup> = ub.iter().map(|ub| d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("lsm"), layout: &bgl, entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: mat.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: st.as_entire_binding() }, wgpu::BindGroupEntry { binding: 2, resource: grid.as_entire_binding() }, wgpu::BindGroupEntry { binding: 3, resource: orig.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 4, resource: reg.as_entire_binding() }, wgpu::BindGroupEntry { binding: 5, resource: conv.as_entire_binding() }, wgpu::BindGroupEntry { binding: 6, resource: ub.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 7, resource: dke.as_entire_binding() }, wgpu::BindGroupEntry { binding: 8, resource: eacc.as_entire_binding() },
        ] })).collect();
        let env = |k: &str, v: f32| std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(v);
        Self { p_conv: mk("convert"), p_region: mk("region"), p_apply: mk("apply"), p_hsum: mk("hsum"), p_heat: mk("heat"), p_eclr: mk("eclr"), g, ub, conv, levels, eacc, edbg,
            iters: env("LSM_ITERS", 1.0) as u32, w: env("LSM_W", 2.0) as i32, alpha: env("LSM_ALPHA", 0.9), beta: env("LSM_BETA", 0.3), heat: env("LSM_HEAT", 1.0), tear: env("LSM_TEAR", 1.6), yld: env("LSM_YIELD", 0.01), velk: env("LSM_VEL", 20.0), amax: env("LSM_AMAX", 3e4), amax_w: env("LSM_AMAX_W", 0.0) as i32, frac: env("LSM_FRAC", 0.0), plug: env("LSM_PLUG", 100.0),
            conv_on: Default::default(), live: false, cur: [0; 3] }
    }
    /// 판 하나(바운딩 박스 크기 bw×bh)를 놓을 격자 자리. 자리가 없으면 None
    pub fn alloc(&mut self, bw: u32, bh: u32) -> Option<[u32; 2]> {
        let m = self.levels.iter().map(|l| l.0).max().unwrap_or(2).max(1) as u32 + 2; let (w, h) = (bw + 2 * m, bh + 2 * m);
        if self.cur[0] + w > GW { self.cur[0] = 0; self.cur[1] += self.cur[2]; self.cur[2] = 0; }
        if self.cur[1] + h > GH || w > GW { return None; }
        let at = [self.cur[0] + m, self.cur[1] + m];
        self.cur[0] += w; self.cur[2] = self.cur[2].max(h);
        Some(at)
    }
    /// 시험용: 지금까지 판 입자 맞추기가 (속도 섞기로 줄인 운동 에너지, 자리 보정 속도로 늘린 운동 에너지) J
    pub fn energy(&self, d: &wgpu::Device, q: &wgpu::Queue) -> (f32, f32) {
        let mut enc = d.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.eacc, 0, &self.edbg, 0, 16); q.submit([enc.finish()]);
        let sl = self.edbg.slice(..); sl.map_async(wgpu::MapMode::Read, |_| {}); let _ = d.poll(wgpu::PollType::wait_indefinitely());
        let r = { let mr = sl.get_mapped_range().unwrap(); let v: &[i32] = bytemuck::cast_slice(&mr); (v[2] as f32 / 100.0, v[3] as f32 / 100.0) };
        self.edbg.unmap(); r
    }
    /// 장면을 지울 때
    pub fn reset(&mut self) { self.cur = [0; 3]; self.live = false; self.conv_on.store(false, std::sync::atomic::Ordering::Relaxed); }
    pub fn prepare(&self, q: &wgpu::Queue, nv: u32, sub_dt: f32, sub: f32) {
        let dt = if sub_dt <= 0.0 || sub_dt >= 1.0 { 1.0 } else { sub_dt };
        for (k, (ub, l)) in self.ub.iter().zip(&self.levels).enumerate() {
            q.write_buffer(ub, 0, bytemuck::bytes_of(&LU { count: nv, gw: GW, gh: GH, w: l.0, dt, sub, alpha: self.alpha, beta: self.beta, heat: self.heat, conv: 1, tear: self.tear, yld: self.yld, ss: l.1, lv: k as u32, p0: self.velk, p1: if k + 1 == self.levels.len() { 1.0 } else { 0.0 }, amax: self.amax, q1: if l.0 <= self.amax_w { 1.0 } else { 0.0 }, q2: self.frac, q3: self.plug }));
        }
    }
    /// shape 다음. first: 이 프레임 첫 세부 단계 (바꾸기 요청은 그때만)
    pub fn dispatch(&self, cp: &mut wgpu::ComputePass<'_>, wg: u32, first: bool) {
        if !self.live && !self.conv_on.load(std::sync::atomic::Ordering::Relaxed) { return; }
        cp.set_bind_group(0, &self.g[self.g.len() - 1], &[]);
        if first && self.conv_on.load(std::sync::atomic::Ordering::Relaxed) { cp.set_pipeline(&self.p_conv); cp.dispatch_workgroups(wg, 1, 1); self.conv_on.store(false, std::sync::atomic::Ordering::Relaxed); }
        if !self.live { return; }
        for _ in 0..self.iters.max(1) { for g in &self.g {
            cp.set_bind_group(0, g, &[]);
            cp.set_pipeline(&self.p_region); cp.dispatch_workgroups(wg, 1, 1);
            cp.set_pipeline(&self.p_apply); cp.dispatch_workgroups(wg, 1, 1);
        } }
        cp.set_pipeline(&self.p_hsum); cp.dispatch_workgroups(wg, 1, 1);
        cp.set_pipeline(&self.p_heat); cp.dispatch_workgroups(wg, 1, 1);
        cp.set_pipeline(&self.p_eclr); cp.dispatch_workgroups(1, 1, 1);
    }
}
fn ent(b: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry { wgpu::BindGroupLayoutEntry { binding: b, visibility: wgpu::ShaderStages::COMPUTE, ty, count: None } }
