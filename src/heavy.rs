//! 깊이 무게 (shaders/heavy.wgsl): 모든 덩어리는 자기 모양의 짧은 쪽 폭만큼 화면 앞뒤로 이어져 있다고 보고, 부딪힌 충격을 겹친 깊이만큼만
//! 몸 전체 운동으로 받는다 (gsum 다음, shape 앞). 쏠 때 표적을 고르지 않는다. DEPTH_MASS=0이면 끔(비교용)
use eframe::wgpu;
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct HU { ngroups: u32, on: u32, k: f32, gdt: f32, jon: u32, count: u32, dv0: f32, tis: f32, keep: f32, dv1: f32, z: [f32; 2] }

pub struct Heavy { p: wgpu::ComputePipeline, pm: wgpu::ComputePipeline, gm: wgpu::BindGroup, g: wgpu::BindGroup, ub: wgpu::Buffer, hv: wgpu::Buffer, ld: wgpu::Buffer, n: usize, k: f32, on: bool }
impl Heavy {
    /// gs: 덩어리 합 0~6, st: shape가 읽는 입자 버퍼
    pub fn new(d: &wgpu::Device, consts: &str, gs: [&wgpu::TextureView; 7], jd: &wgpu::Buffer, st: &wgpu::Buffer, grid: &wgpu::Buffer, mats: &wgpu::Buffer, gsw: u32) -> Self {
        let n = (gsw * gsw) as usize;
        let k = std::env::var("HEAVY_TK").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(25.0).max(1.0);
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("heavy"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{}", include_str!("shaders/heavy.wgsl")).into()) });
        let cp = |e: &str| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("heavy"), layout: None, module: &m, entry_point: Some(e), compilation_options: Default::default(), cache: None });
        let (p, pm) = (cp("main"), cp("mark"));
        let sb = |l: &str, sz: usize| d.create_buffer(&wgpu::BufferDescriptor { label: Some(l), size: sz as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let (hf, hv) = (sb("heavy_hf", n * 16), sb("heavy_hv", n * 16)); let ld = sb("heavy_ld", (n * 5 + crate::engine::NP as usize) * 4);
        let ub = d.create_buffer(&wgpu::BufferDescriptor { label: Some("heavy_u"), size: std::mem::size_of::<HU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let tv = |i: usize| wgpu::BindingResource::TextureView(gs[i]);
        let g = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("heavy"), layout: &p.get_bind_group_layout(0), entries: &[
            be(0, tv(0)), be(1, tv(1)), be(2, tv(2)), be(3, tv(4)), be(4, tv(5)), be(5, tv(6)), be(12, tv(3)),
            be(6, jd.as_entire_binding()), be(7, hv.as_entire_binding()), be(8, ub.as_entire_binding()), be(11, hf.as_entire_binding()), be(13, ld.as_entire_binding()) ] });
        let gm = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("heavy_mark"), layout: &pm.get_bind_group_layout(0), entries: &[
            be(7, hv.as_entire_binding()), be(8, ub.as_entire_binding()), be(9, st.as_entire_binding()), be(10, grid.as_entire_binding()), be(11, hf.as_entire_binding()), be(13, ld.as_entire_binding()), be(14, mats.as_entire_binding()) ] });
        Self { p, pm, gm, g, ub, hv, ld, n, k, on: std::env::var("DEPTH_MASS").map(|v| v != "0").unwrap_or(true) }
    }
    /// 접촉 충격량 없이도 맞은 것으로 볼 입자 속도 차이 (칸/세부 단계): dv0는 공중에 뜬 몸, dv1은 바닥·고정 입자에 닿은 몸
    pub fn prepare(&self, q: &wgpu::Queue, count: u32, ngroups: u32, jon: bool, gdt: f32, dv0: f32, dv1: f32) {
        q.write_buffer(&self.ub, 0, bytemuck::bytes_of(&HU { ngroups, on: self.on as u32, k: self.k, gdt, jon: jon as u32, count, dv0, dv1, tis: if tissue_on() { 1.0 } else { 0.0 }, keep: if std::env::var("DEPTH_KEEP").is_ok_and(|v| v == "0") { 0.0 } else { 1.0 }, z: [0.0; 2] }));
    }
    pub fn dispatch(&self, cp: &mut wgpu::ComputePass<'_>, wg: u32, wgg: u32) {
        cp.set_pipeline(&self.pm); cp.set_bind_group(0, &self.gm, &[]); cp.dispatch_workgroups(wg.max(1), 1, 1);
        cp.set_pipeline(&self.p); cp.set_bind_group(0, &self.g, &[]); cp.dispatch_workgroups(wgg.max(1), 1, 1);
    }
    /// 확인용: 덩어리 g의 (속도 xy, 각속도, 깊이, 마지막으로 부딪힌 깊이, 지난 질량, 판 뒤쪽 질량)
    pub fn peek(&self, d: &wgpu::Device, q: &wgpu::Queue, g: f32) -> [f32; 7] {
        let rb = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: 28, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false }); let i = g.round() as u64 % self.n as u64;
        let mut enc = d.create_command_encoder(&Default::default()); enc.copy_buffer_to_buffer(&self.hv, i * 16, &rb, 0, 16); enc.copy_buffer_to_buffer(&self.ld, i * 4, &rb, 16, 4);
        enc.copy_buffer_to_buffer(&self.ld, (self.n as u64 * 2 + crate::engine::NP as u64 + i * 2) * 4, &rb, 20, 8); q.submit([enc.finish()]);
        let sl = rb.slice(..); sl.map_async(wgpu::MapMode::Read, |_| {}); let _ = d.poll(wgpu::PollType::wait_indefinitely());
        let r = { let m = sl.get_mapped_range().unwrap(); let v: &[f32] = bytemuck::cast_slice(&m); [v[0], v[1], v[2], v[3], v[4], v[5], v[6]] }; rb.unmap(); r
    }
    /// 휘는 판 덩어리 ng의 원래 몸은 g (판 뒤쪽 깊이의 무게는 g에 남는다). HEAVY_BACK=0이면 끔(비교용)
    pub fn plate_of(&self, q: &wgpu::Queue, ng: f32, g: f32) { if std::env::var("HEAVY_BACK").is_ok_and(|v| v == "0") { return; }
        q.write_buffer(&self.ld, ((self.n + crate::engine::NP as usize) as u64 + ng.round().max(0.0) as u64 % self.n as u64) * 4, bytemuck::bytes_of(&g)); }
    /// 장면을 지우거나 되돌릴 때: 지난 속도를 잊는다
    pub fn reset(&self, q: &wgpu::Queue) { q.write_buffer(&self.hv, 0, &vec![0u8; self.n * 16]); q.write_buffer(&self.ld, 0, &vec![0u8; (self.n * 5 + crate::engine::NP as usize) * 4]); }
    /// 덩어리 g의 속도를 밖에서 바꿀 때(발사): 지난 속도를 잊는다
    pub fn forget(&self, q: &wgpu::Queue, g: f32) { q.write_buffer(&self.hv, (g.round().max(0.0) as u64 % self.n as u64) * 16, &[0u8; 16]); }
}

pub fn tissue_on() -> bool { std::env::var("HEAVY_TISSUE").map(|v| v != "0").unwrap_or(true) }

fn be(b: u32, r: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: b, resource: r } }
