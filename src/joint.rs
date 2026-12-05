//! 연성 금속 조각 강체 사이 소성 용접 관절 (shaders/joint.wgsl): 세부 단계마다 gsum 다음, shape 앞에서 덩어리 속도를 고치고
//! shape 다음에 항복(쉼 길이)·열을 적는다. 꺼져 있으면(JOINT_ITERS=0) 아무것도 하지 않는다.
use eframe::wgpu;
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct JU { count: u32, ngroups: u32, iter: u32, flags: u32, dt: f32, sub: f32, omega: f32, beta: f32, ycap: f32, heat: f32, csz: f32, p1: f32 }
const PSLOTS: u32 = 8192;

pub struct Joint { p_clr: wgpu::ComputePipeline, p_pair1: wgpu::ComputePipeline, p_pair2: wgpu::ComputePipeline, p_pinit: wgpu::ComputePipeline,
    p_solve: Vec<wgpu::ComputePipeline>, p_apply: wgpu::ComputePipeline, p_fin: wgpu::ComputePipeline, p_work: wgpu::ComputePipeline, p_flow: wgpu::ComputePipeline, p_gke: wgpu::ComputePipeline,
    g: wgpu::BindGroup, ub: wgpu::Buffer, pst: wgpu::Buffer, dbg: wgpu::Buffer, pub iters: u32, pub dirty: std::sync::atomic::AtomicBool, pub omega: f32, pub beta: f32, pub ycap: f32, pub heat: f32, pub csz: f32, pub hard: f32 }

impl Joint {
    /// jd: 덩어리마다 관절 속도 몫 (shape.wgsl이 읽는다, 엔진이 만든다)
    pub fn jd_buffer(d: &wgpu::Device, gsw: u32) -> wgpu::Buffer {
        d.create_buffer(&wgpu::BufferDescriptor { label: Some("joint_jd"), size: (gsw * gsw) as u64 * 16, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
    }
    pub fn new(d: &wgpu::Device, consts: &str, mat: &wgpu::Buffer, st: &wgpu::Buffer, gs: [&wgpu::TextureView; 4], jd: &wgpu::Buffer, gsw: u32) -> Self {
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("joint"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{}", include_str!("shaders/joint.wgsl")).into()) });
        let sto = |ro: bool| wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: ro }, has_dynamic_offset: false, min_binding_size: None };
        let tex = wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false };
        let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("joint"), entries: &[
            ent(0, sto(true)), ent(1, sto(false)), ent(2, tex), ent(3, tex), ent(4, tex), ent(5, tex), ent(6, sto(false)), ent(7, sto(false)), ent(8, sto(false)), ent(9, sto(false)),
            ent(10, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }), ent(11, sto(false)),
        ] });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("joint"), bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
        let mkc = |e: &str, c: f64| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("joint"), layout: Some(&pl), module: &m, entry_point: Some(e),
            compilation_options: wgpu::PipelineCompilationOptions { constants: &[("COLOR", c)], ..Default::default() }, cache: None });
        let mk = |e: &str| mkc(e, 0.0);
        let sb = |l: &str, n: u64| d.create_buffer(&wgpu::BufferDescriptor { label: Some(l), size: n, usage: wgpu::BufferUsages::STORAGE, mapped_at_creation: false });
        let jacc = sb("joint_acc", (gsw * gsw) as u64 * 16); let jcnt = sb("joint_cnt", (gsw * gsw) as u64 * 32);
        let ptab = sb("joint_ptab", PSLOTS as u64 * 16 * 4);
        let pst = d.create_buffer(&wgpu::BufferDescriptor { label: Some("joint_pst"), size: PSLOTS as u64 * 64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let dbg = d.create_buffer(&wgpu::BufferDescriptor { label: Some("joint_dbg"), size: PSLOTS as u64 * 64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let ub = d.create_buffer(&wgpu::BufferDescriptor { label: Some("joint_u"), size: std::mem::size_of::<JU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let g = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("joint"), layout: &bgl, entries: &[
            be(0, mat.as_entire_binding()), be(1, st.as_entire_binding()),
            be(2, wgpu::BindingResource::TextureView(gs[0])), be(3, wgpu::BindingResource::TextureView(gs[1])), be(4, wgpu::BindingResource::TextureView(gs[2])), be(5, wgpu::BindingResource::TextureView(gs[3])),
            be(6, jacc.as_entire_binding()), be(7, jd.as_entire_binding()), be(8, ptab.as_entire_binding()), be(9, pst.as_entire_binding()), be(10, ub.as_entire_binding()), be(11, jcnt.as_entire_binding()),
        ] });
        let env = |k: &str, v: f32| std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(v);
        Self { p_clr: mk("clrG"), p_pair1: mk("pair1"), p_pair2: mk("pair2"), p_pinit: mk("pinit"), p_solve: (0..8).map(|c| mkc("psolve", c as f64)).collect(), p_apply: mk("applyG"), p_fin: mk("fin"), p_work: mk("pwork"), p_flow: mk("flow"), p_gke: mk("gke"),
            g, ub, pst, dbg, iters: env("JOINT_ITERS", 0.0) as u32, dirty: Default::default(), omega: env("JOINT_OMEGA", 1.0), beta: env("JOINT_BETA", 0.2), ycap: env("JOINT_YCAP", 1.0), heat: env("JOINT_HEAT", 1.0), csz: env("JOINT_CSZ", 4.0), hard: env("JOINT_HARD", 0.0) }
    }
    pub fn on(&self) -> bool { self.iters > 0 }
    /// 시험용: 지난 세부 단계의 관절 쌍 상태를 읽어 요약을 찍는다 (JOINT_DBG)
    pub fn dump(&self, d: &wgpu::Device, q: &wgpu::Queue) {
        let mut enc = d.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.pst, 0, &self.dbg, 0, PSLOTS as u64 * 64); q.submit([enc.finish()]);
        let sl = self.dbg.slice(..); sl.map_async(wgpu::MapMode::Read, |_| {}); let _ = d.poll(wgpu::PollType::wait_indefinitely());
        { let mr = sl.get_mapped_range().unwrap(); let v: &[f32] = bytemuck::cast_slice(&mr);
          let (mut n, mut ny) = (0, 0); let mut rows = Vec::new();
          for s in 0..PSLOTS as usize { let b = s * 16; if v[b + 12] < 0.0 { continue; } n += 1; if v[b + 15] > 0.5 { ny += 1; }
              if std::env::var("JOINT_DBG").as_deref() == Ok("2") && rows.len() < 40 { rows.push(format!("{}-{}:{}c{}", v[b + 12], v[b + 13], v[b + 14], v[b + 3])); continue; }
              if rows.len() < 6 && v[b + 15] > 0.5 { rows.push(format!("[{}-{} nb {} 목표 ({:.3},{:.3},{:.4}) 누적 ({:.2},{:.2},{:.2}) 힘한계 {:.1} 모멘트한계 {:.1} 색 {}]", v[b + 12], v[b + 13], v[b + 14], v[b], v[b + 1], v[b + 2], v[b + 4], v[b + 5], v[b + 6], v[b + 10], v[b + 11], v[b + 3])); } }
          println!("    관절 쌍 {n} 항복 {ny} {}", rows.join(" ")); drop(mr); }
        self.dbg.unmap();
    }
    pub fn prepare(&self, q: &wgpu::Queue, nv: u32, ngroups: u32, sub_dt: f32, sub: f32, off: f32) {
        let dt = if sub_dt <= 0.0 || sub_dt >= 1.0 { 1.0 } else { sub_dt };
        q.write_buffer(&self.ub, 0, bytemuck::bytes_of(&JU { count: nv, ngroups, iter: self.iters, flags: if off > 0.5 { 1 } else { 0 }, dt, sub, omega: self.omega, beta: self.beta, ycap: self.ycap, heat: self.heat, csz: self.csz, p1: self.hard }));
    }
    /// gsum 다음, shape 앞
    pub fn solve(&self, cp: &mut wgpu::ComputePass<'_>, wg: u32, wgg: u32) {
        if self.iters == 0 { return; }
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        let wgp = PSLOTS.div_ceil(128);
        cp.set_bind_group(0, &self.g, &[]);
        cp.set_pipeline(&self.p_clr); cp.dispatch_workgroups(wgg.max(wgp), 1, 1);
        cp.set_pipeline(&self.p_pair1); cp.dispatch_workgroups(wg, 1, 1);
        cp.set_pipeline(&self.p_pair2); cp.dispatch_workgroups(wg, 1, 1);
        cp.set_pipeline(&self.p_pinit); cp.dispatch_workgroups(wgp, 1, 1);
        for _ in 0..self.iters {
            for c in 0..8 {
                cp.set_pipeline(&self.p_solve[c]); cp.dispatch_workgroups(wgp, 1, 1);
                cp.set_pipeline(&self.p_apply); cp.dispatch_workgroups(wgg, 1, 1);
            }
        }
        cp.set_pipeline(&self.p_work); cp.dispatch_workgroups(wgp, 1, 1);
        cp.set_pipeline(&self.p_gke); cp.dispatch_workgroups(wgg, 1, 1);
        cp.set_pipeline(&self.p_flow); cp.dispatch_workgroups(wg, 1, 1);
    }
    /// 관절을 안 푸는 단계(멈춤 등): shape가 지난 몫을 다시 더하지 않게 지운다
    /// 지난 단계에 관절을 풀었을 때만 (관절을 끄거나 조각낸 판이 없어져도 shape가 지난 몫을 계속 더하지 않게)
    pub fn clear(&self, cp: &mut wgpu::ComputePass<'_>, wgg: u32) {
        if !self.dirty.swap(false, std::sync::atomic::Ordering::Relaxed) { return; }
        cp.set_bind_group(0, &self.g, &[]); cp.set_pipeline(&self.p_clr); cp.dispatch_workgroups(wgg.max(PSLOTS.div_ceil(128)), 1, 1);
    }
    /// shape 다음
    pub fn finish(&self, cp: &mut wgpu::ComputePass<'_>, wg: u32) {
        if self.iters == 0 { return; }
        cp.set_bind_group(0, &self.g, &[]);
        cp.set_pipeline(&self.p_fin); cp.dispatch_workgroups(wg, 1, 1);
    }
}
fn be(b: u32, r: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: b, resource: r } }
fn ent(b: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry { wgpu::BindGroupLayoutEntry { binding: b, visibility: wgpu::ShaderStages::COMPUTE, ty, count: None } }
