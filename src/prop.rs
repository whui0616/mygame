// 속성 도구 패스 (shaders/prop.wgsl): 입자 값 하나를 GPU에서 직접 바꾸거나, 칸 표시로 고른 입자를 없앤다.
use crate::engine::Engine;
use bytemuck::{Pod, Zeroable};
use eframe::wgpu;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub struct PropU {
    pub tp: [f32; 2], pub tr: f32, pub area: i32,
    pub rect: [f32; 4],
    pub slot: u32, pub comp: u32, pub mode: i32, pub only: i32,
    pub value: f32, pub count: u32, pub w: u32, pub h: u32,
}
#[allow(dead_code)]
pub const AREA_CIRCLE: i32 = 0;
#[allow(dead_code)]
pub const AREA_RECT: i32 = 1;
pub const AREA_MASK: i32 = 2;
pub const MODE_SET: i32 = 0;
pub const MODE_ADD: i32 = 1;
pub const MODE_KILL: i32 = 2;
/// 다른 재질과의 결합 끊기 (떼기 도구)
pub const MODE_UNBOND: i32 = 3;

pub struct PropPass {
    pipe: wgpu::ComputePipeline, bg: wgpu::BindGroup, ubuf: wgpu::Buffer, mbuf: wgpu::Buffer,
    /// CPU 쪽 칸 표시와 지난번에 올린 줄 범위
    pub mask: Vec<u32>, rows: Option<(usize, usize)>, cur: Option<(usize, usize)>,
    w: usize, h: usize,
}

impl PropPass {
    pub fn new(eng: &Engine) -> Self {
        let (d, _, st) = eng.gpu();
        let (w, h) = (eng.w as usize, eng.h as usize);
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("prop"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/prop.wgsl").into()) });
        let pipe = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("prop"), layout: None, module: &m, entry_point: Some("main"), compilation_options: Default::default(), cache: None });
        let ubuf = d.create_buffer(&wgpu::BufferDescriptor { label: Some("prop_u"), size: std::mem::size_of::<PropU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mbuf = d.create_buffer(&wgpu::BufferDescriptor { label: Some("prop_mask"), size: (w * h * 4) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let bg = d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &pipe.get_bind_group_layout(0), entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: st.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: ubuf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: mbuf.as_entire_binding() },
        ] });
        PropPass { pipe, bg, ubuf, mbuf, mask: vec![0; w * h], rows: None, cur: None, w, h }
    }
    /// 칸 하나를 표시한다 (다음 apply의 AREA_MASK에 쓰임)
    pub fn mark(&mut self, x: i32, y: i32) {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h { return; }
        let (x, y) = (x as usize, y as usize);
        self.mask[y * self.w + x] = 1;
        self.cur = Some(match self.cur { Some((a, b)) => (a.min(y), b.max(y)), None => (y, y) });
    }
    pub fn has_mask(&self) -> bool { self.cur.is_some() }
    /// 한 번 적용 (프레임 계산 전에 따로 제출). AREA_MASK면 표시한 칸을 올리고 비운다
    pub fn apply(&mut self, eng: &Engine, mut u: PropU) {
        let n = eng.high_water;
        let (d, q, _) = eng.gpu();
        if u.area == AREA_MASK {
            let cur = self.cur.take();
            let up = match (cur, self.rows) { (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))), (a, b) => a.or(b) };
            if let Some((y0, y1)) = up {
                let (s, e) = (y0 * self.w, (y1 + 1) * self.w);
                q.write_buffer(&self.mbuf, (s * 4) as u64, bytemuck::cast_slice(&self.mask[s..e]));
            }
            if let Some((y0, y1)) = cur { self.mask[y0 * self.w..(y1 + 1) * self.w].fill(0); }
            self.rows = cur;
            if cur.is_none() { return; }
        }
        if n == 0 { return; }
        u.count = n; u.w = self.w as u32; u.h = self.h as u32;
        q.write_buffer(&self.ubuf, 0, bytemuck::bytes_of(&u));
        let mut enc = d.create_command_encoder(&Default::default());
        {
            let mut cp = enc.begin_compute_pass(&Default::default());
            cp.set_pipeline(&self.pipe); cp.set_bind_group(0, &self.bg, &[]); cp.dispatch_workgroups(n.div_ceil(128), 1, 1);
        }
        q.submit([enc.finish()]);
    }
}
