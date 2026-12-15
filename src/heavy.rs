//! 무거운 덩어리 시험 (shaders/heavy.wgsl): HEAVY_G=덩어리 번호, HEAVY_K=배수. 그 덩어리 뒤에 질량 (K−1)배의 숨은 무게가 붙어
//! 같이 움직인다고 보고 세부 단계마다 덩어리 속도 변화를 1/K로 줄인다 (gsum 다음, shape 앞). 없으면 아무것도 안 한다.
use eframe::wgpu;
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct HU { ngroups: u32, jon: u32, k: f32, gdt: f32, hg: f32, count: u32, p1: f32, p2: f32, kt: f32, q1: f32, q2: f32, q3: f32 }

pub struct Heavy { p: wgpu::ComputePipeline, pm: wgpu::ComputePipeline, gm: wgpu::BindGroup, g: wgpu::BindGroup, ub: wgpu::Buffer, hv: wgpu::Buffer, pub k: f32, pub kt: f32, pub hg: f32, pub active: bool }
impl Heavy {
    pub fn new(d: &wgpu::Device, consts: &str, gs: [&wgpu::TextureView; 6], jd: &wgpu::Buffer, st: [&wgpu::Buffer; 2], gsw: u32) -> Option<Self> {
        // HEAVY_G가 없으면 꺼진 채(active false, 돌지 않음)로 만들어 두고, 게임 안 "무거운 표적"이 덩어리를 고르면 켠다
        let env_g = std::env::var("HEAVY_G").ok().and_then(|v| v.parse::<f32>().ok());
        // HEAVY_TISSUE=1: 인체 조직 입자를 늘 무겁게(배수 HEAVY_TK, 기본 25 = 몸 깊이 약 25 cm / 2D 한 장 1 cm)
        let tissue = tissue_on();
        let hg = env_g.unwrap_or(0.0);
        let k = std::env::var("HEAVY_K").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(if tissue && env_g.is_none() { std::env::var("HEAVY_TK").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(25.0) } else { 100.0 }).max(1.0);
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("heavy"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{}", include_str!("shaders/heavy.wgsl")).into()) });
        let p = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("heavy"), layout: None, module: &m, entry_point: Some("main"), compilation_options: Default::default(), cache: None });
        let pm = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("heavy_mark"), layout: None, module: &m, entry_point: Some("mark"), compilation_options: Default::default(), cache: None });
        let hflag = d.create_buffer(&wgpu::BufferDescriptor { label: Some("heavy_flag"), size: (gsw * gsw) as u64 * 4, usage: wgpu::BufferUsages::STORAGE, mapped_at_creation: false });
        let hv = d.create_buffer(&wgpu::BufferDescriptor { label: Some("heavy_hv"), size: (gsw * gsw) as u64 * 16, usage: wgpu::BufferUsages::STORAGE, mapped_at_creation: false });
        let ub = d.create_buffer(&wgpu::BufferDescriptor { label: Some("heavy_u"), size: std::mem::size_of::<HU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let g = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("heavy"), layout: &p.get_bind_group_layout(0), entries: &[
            be(0, wgpu::BindingResource::TextureView(gs[0])), be(1, wgpu::BindingResource::TextureView(gs[1])), be(2, wgpu::BindingResource::TextureView(gs[2])),
            be(3, wgpu::BindingResource::TextureView(gs[3])), be(4, wgpu::BindingResource::TextureView(gs[4])), be(5, wgpu::BindingResource::TextureView(gs[5])),
            be(6, jd.as_entire_binding()), be(7, hv.as_entire_binding()), be(8, ub.as_entire_binding()), be(11, hflag.as_entire_binding()) ] });
        let gm = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("heavy_mark"), layout: &pm.get_bind_group_layout(0), entries: &[
            be(8, ub.as_entire_binding()), be(9, st[1].as_entire_binding()), be(10, st[0].as_entire_binding()), be(11, hflag.as_entire_binding()) ] });
        if env_g.is_some() { eprintln!("무거운 덩어리 시험: 덩어리 {hg} ×{k}"); }
        // 표적 배수(kt): HEAVY_G·HEAVY_K로 고른 덩어리와 게임 안 "무거운 표적". 몸 조직 배수(k, HEAVY_TK 25)와 따로 (예전엔 하나를 같이 써서 무거운 표적이 25배였다)
        let kt = std::env::var("HEAVY_K").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(100.0).max(1.0);
        Some(Self { p, pm, gm, g, ub, hv, k, kt, hg, active: env_g.is_some() || tissue })
    }
    pub fn prepare(&self, q: &wgpu::Queue, count: u32, ngroups: u32, jon: bool, gdt: f32) {
        q.write_buffer(&self.ub, 0, bytemuck::bytes_of(&HU { ngroups, jon: jon as u32, k: self.k, gdt, hg: self.hg, count, p1: if std::env::var("HEAVY_FALL").is_ok() { 1.0 } else { 0.0 }, p2: if tissue_on() { 1.0 } else { 0.0 }, kt: self.kt, ..Default::default() }));
    }
    pub fn dispatch(&self, cp: &mut wgpu::ComputePass<'_>, wg: u32, wgg: u32) {
        cp.set_pipeline(&self.pm); cp.set_bind_group(0, &self.gm, &[]); cp.dispatch_workgroups(wg.max(1), 1, 1);
        cp.set_pipeline(&self.p); cp.set_bind_group(0, &self.g, &[]); cp.dispatch_workgroups(wgg.max(1), 1, 1);
    }
    #[allow(dead_code)] pub fn hv(&self) -> &wgpu::Buffer { &self.hv }
}

pub fn tissue_on() -> bool { std::env::var("HEAVY_TISSUE").map(|v| v != "0").unwrap_or(true) }

fn be(b: u32, r: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: b, resource: r } }
