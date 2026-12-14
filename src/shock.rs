// 판 속 충격 전파 (shaders/shock.wgsl): 붙인 고폭약 충격파가 고체 속으로 장약 두께만큼 나아가 판을 끊는다.
// phys 안에 두면 고폭약이 없는 장면에서도 phys가 무거워져(실제 GPU에서 phys +0.8 ms) 따로 뺐다.
// 세부 단계마다 phys·shape 다음에 돈다. 고폭약 가스·폭굉 대기 장약이 있으면 모든 세부 단계에,
// 놓여만 있는 고폭약만 있으면 프레임 첫 세부 단계에만(장약 크기 풀기), 없으면 안 돈다.
use eframe::wgpu;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SU { count: u32, full: u32, a: u32, b: u32 }

pub struct Shock {
    p: wgpu::ComputePipeline, pa: wgpu::ComputePipeline, ga: wgpu::BindGroup, args: wgpu::Buffer, u: [wgpu::Buffer; 2],
    gs: [wgpu::BindGroup; 2],
}

impl Shock {
    pub fn new(d: &wgpu::Device, consts: &str, st: &wgpu::Buffer, grid: &wgpu::Buffer, mats: &wgpu::Buffer, slp: &wgpu::Buffer, pg: &wgpu::Buffer) -> Self {
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("shock"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{}", include_str!("shaders/shock.wgsl")).into()) });
        let cp = |ep: &str| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(ep), layout: None, module: &m, entry_point: Some(ep), compilation_options: Default::default(), cache: None });
        let (p, pa) = (cp("main"), cp("mkargs"));
        let args = d.create_buffer(&wgpu::BufferDescriptor { label: Some("shock_args"), size: 16, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT, mapped_at_creation: false });
        let mk = |l: &str| d.create_buffer(&wgpu::BufferDescriptor { label: Some(l), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let u = [mk("shock_u_relax"), mk("shock_u_full")];
        fn en(i: u32, b: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: i, resource: b.as_entire_binding() } }
        let bg = |ub: &wgpu::Buffer| d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("shock"), layout: &p.get_bind_group_layout(0), entries: &[en(0, st), en(1, grid), en(2, mats), en(3, slp), en(4, pg), en(5, ub)] });
        let gs = [bg(&u[0]), bg(&u[1])];
        let ga = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("shock_args"), layout: &pa.get_bind_group_layout(0), entries: &[en(4, pg), en(5, &u[1]), en(6, &args)] });
        Shock { p, pa, ga, args, u, gs }
    }
    /// 묶음마다 한 번: 입자 수
    pub fn prepare(&self, q: &wgpu::Queue, count: u32) {
        q.write_buffer(&self.u[0], 0, bytemuck::bytes_of(&SU { count, full: 0, a: 0, b: 0 }));
        q.write_buffer(&self.u[1], 0, bytemuck::bytes_of(&SU { count, full: 1, a: 0, b: 0 }));
    }
    /// 세부 단계마다 (장면에 고폭약이나 그 생성 가스가 있을 때만). relax: 놓인 장약 크기 풀기(프레임 첫 세부 단계)
    /// 충격 전파는 phys가 폭굉·생성 가스를 본 뒤 64 세부 단계 동안만 간접 디스패치로 돈다
    pub fn dispatch(&self, cp: &mut wgpu::ComputePass<'_>, wg: u32, relax: bool, full: bool) {
        if relax { cp.set_pipeline(&self.p); cp.set_bind_group(0, &self.gs[0], &[]); cp.dispatch_workgroups(wg, 1, 1); }
        if !full { return; }
        cp.set_pipeline(&self.pa); cp.set_bind_group(0, &self.ga, &[]); cp.dispatch_workgroups(1, 1, 1);
        cp.set_pipeline(&self.p); cp.set_bind_group(0, &self.gs[1], &[]); cp.dispatch_workgroups_indirect(&self.args, 0);
    }
}
