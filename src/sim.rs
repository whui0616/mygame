// GPU 입자 시뮬레이션 (뼈대): 저장 버퍼에 입자를 두고 계산 셰이더로 움직이고,
use eframe::wgpu;
// 화면 밖 텍스처에 점으로 그려서 egui 이미지로 보여 준다.

use bytemuck::{Pod, Zeroable};

pub const SIM_W: u32 = 800;
pub const SIM_H: u32 = 500;
pub const MAX_PARTICLES: u32 = 1 << 20;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Particle {
    pub pos: [f32; 2],
    pub vel: [f32; 2],
    pub color: u32,
    pub mat: u32,
    pub _pad: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    size: [f32; 2],
    gravity: f32,
    dt: f32,
    count: u32,
    _pad: [u32; 3],
}

pub struct Sim {
    particles: wgpu::Buffer,
    params: wgpu::Buffer,
    step_pipe: wgpu::ComputePipeline,
    step_bg: wgpu::BindGroup,
    draw_pipe: wgpu::RenderPipeline,
    draw_bg: wgpu::BindGroup,
    pub target: wgpu::Texture,
    pub target_view: wgpu::TextureView,
    pub count: u32,
    pub gravity: f32,
}

const SHADER: &str = include_str!("sim.wgsl");

impl Sim {
    pub fn new(device: &wgpu::Device) -> Self {
        let particles = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("particles"),
            size: MAX_PARTICLES as u64 * std::mem::size_of::<Particle>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("params"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sim.wgsl"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });

        let step_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("step"),
            layout: None,
            module: &module,
            entry_point: Some("step"),
            compilation_options: Default::default(),
            cache: None,
        });
        let step_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("step_bg"),
            layout: &step_pipe.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: particles.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: params.as_entire_binding() },
            ],
        });

        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sim_target"),
            size: wgpu::Extent3d { width: SIM_W, height: SIM_H, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let target_view = target.create_view(&Default::default());

        let draw_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("draw"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_draw"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_draw"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::PointList, ..Default::default() },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let draw_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("draw_bg"),
            layout: &draw_pipe.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: particles.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: params.as_entire_binding() },
            ],
        });

        Self { particles, params, step_pipe, step_bg, draw_pipe, draw_bg, target, target_view, count: 0, gravity: 0.05 }
    }

    pub fn add(&mut self, queue: &wgpu::Queue, ps: &[Particle]) {
        let room = (MAX_PARTICLES - self.count) as usize;
        let ps = &ps[..ps.len().min(room)];
        if ps.is_empty() { return; }
        let off = self.count as u64 * std::mem::size_of::<Particle>() as u64;
        queue.write_buffer(&self.particles, off, bytemuck::cast_slice(ps));
        self.count += ps.len() as u32;
    }

    pub fn clear(&mut self) { self.count = 0; }

    pub fn frame(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, substeps: u32, running: bool) {
        let p = Params { size: [SIM_W as f32, SIM_H as f32], gravity: self.gravity / substeps as f32, dt: 1.0 / substeps as f32, count: self.count, _pad: [0; 3] };
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&p));
        let mut enc = device.create_command_encoder(&Default::default());
        if running && self.count > 0 {
            let mut cp = enc.begin_compute_pass(&Default::default());
            cp.set_pipeline(&self.step_pipe);
            cp.set_bind_group(0, &self.step_bg, &[]);
            for _ in 0..substeps {
                cp.dispatch_workgroups(self.count.div_ceil(256), 1, 1);
            }
        }
        {
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("draw"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.03, g: 0.035, b: 0.045, a: 1.0 }), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if self.count > 0 {
                rp.set_pipeline(&self.draw_pipe);
                rp.set_bind_group(0, &self.draw_bg, &[]);
                rp.draw(0..self.count, 0..1);
            }
        }
        queue.submit([enc.finish()]);
    }
}
