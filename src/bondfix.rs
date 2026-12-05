//! 연성 금속 결합 길이 맞추기 패스 (shaders/bondfix.wgsl): 세부 단계마다 형상 맞춤 다음에 몇 번 반복한다.
use eframe::wgpu;
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct BU { count: u32, iter: u32, omega: f32, velk: f32, dt: f32, sub: f32, off: f32, ycap: f32, heat: f32, p1: f32, p2: f32, p3: f32 }

pub struct BondFix { p_corr: wgpu::ComputePipeline, p_apply: wgpu::ComputePipeline, g: wgpu::BindGroup, ub: wgpu::Buffer, pub iters: u32, pub omega: f32, pub velk: f32, pub ycap: f32, pub heat: f32, pub pos: f32 }

impl BondFix {
    pub fn new(d: &wgpu::Device, consts: &str, mat: &wgpu::Buffer, st: &wgpu::Buffer, np: u32) -> Self {
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("bondfix"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{}", include_str!("shaders/bondfix.wgsl")).into()) });
        let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("bondfix"), entries: &[
            ent(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }),
            ent(1, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: false }, has_dynamic_offset: false, min_binding_size: None }),
            ent(2, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: false }, has_dynamic_offset: false, min_binding_size: None }),
            ent(3, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
        ] });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("bondfix"), bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
        let mk = |e: &str| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("bondfix"), layout: Some(&pl), module: &m, entry_point: Some(e), compilation_options: Default::default(), cache: None });
        let p_corr = mk("corr"); let p_apply = mk("apply");
        let dxb = d.create_buffer(&wgpu::BufferDescriptor { label: Some("bondfix_dx"), size: np as u64 * 16, usage: wgpu::BufferUsages::STORAGE, mapped_at_creation: false });
        let ub = d.create_buffer(&wgpu::BufferDescriptor { label: Some("bondfix_u"), size: std::mem::size_of::<BU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let g = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("bondfix"), layout: &bgl, entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: mat.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: st.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: dxb.as_entire_binding() }, wgpu::BindGroupEntry { binding: 3, resource: ub.as_entire_binding() },
        ] });
        let env = |k: &str, v: f32| std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(v);
        Self { p_corr, p_apply, g, ub, iters: env("BOND_ITERS", 0.0) as u32, omega: env("BOND_OMEGA", 1.0), velk: env("BOND_VELK", 0.0), ycap: env("BOND_YCAP", 1.0), heat: env("BOND_HEAT", 1.0), pos: env("BOND_POS", 1.0) }
    }
    /// 프레임마다: 입자 수와 반복 상수
    pub fn prepare(&self, q: &wgpu::Queue, nv: u32, sub_dt: f32, sub: f32, off: f32) {
        let dt = if sub_dt <= 0.0 || sub_dt >= 1.0 { 1.0 } else { sub_dt };
        q.write_buffer(&self.ub, 0, bytemuck::bytes_of(&BU { count: nv, iter: self.iters, omega: self.omega, velk: self.velk / dt, dt, sub, off, ycap: self.ycap, heat: self.heat, p1: self.pos, ..Default::default() }));
    }
    pub fn dispatch(&self, cp: &mut wgpu::ComputePass<'_>, wg: u32) {
        if self.iters == 0 { return; }
        cp.set_bind_group(0, &self.g, &[]);
        for _ in 0..self.iters {
            cp.set_pipeline(&self.p_corr); cp.dispatch_workgroups(wg, 1, 1);
            cp.set_pipeline(&self.p_apply); cp.dispatch_workgroups(wg, 1, 1);
        }
    }
}
fn ent(b: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry { wgpu::BindGroupLayoutEntry { binding: b, visibility: wgpu::ShaderStages::COMPUTE, ty, count: None } }
