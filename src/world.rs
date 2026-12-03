// 중력장과 환경 설정 (물리 코어와 따로 도는 모듈)
// - 환경: 중력 방식(아래·방향·중심·없음)과 세기, 가장자리(벽·사라짐·이어짐), 공기 방식, 주변 온도와 열 전달
// - 뉴턴 중력: 물질끼리 끌어당김, 중력 보기
// - 블랙홀(빨아들이고 삼킴)·화이트홀(밀어내고 삼킨 것을 내뱉음), 포털(입구→출구)
// - 자라는 재질: 식물(물을 빨아들여 자람), 씨앗(물에 닿으면 싹틈)
// Engine은 sync → prepare → (세부단계마다 shape 다음) step → (공기 계산 뒤) after_air → after_submit 순서로 부른다.
use crate::mats::{Cat, CatItem, Mat, MatDb, Tool, K_POWDER, K_SOLID};
use bytemuck::{Pod, Zeroable};
use eframe::{egui, wgpu};
use std::sync::{Arc, Mutex};

/// 뉴턴 중력 칸 크기(입자 칸 단위)
pub const CELL: u32 = 8;
const MAXH: usize = 8;
const MAXP: usize = 4;
/// 뉴턴 중력 기본 세기: 입자 2000개쯤 덩어리가 20칸 떨어진 곳에 보통 중력만큼 당기는 정도
const G_NEWTON: f32 = 2.5e-6;
/// 블랙홀 세기 1당 끌림
const G_HOLE: f32 = 0.004;

pub const T_BLACK: &str = "blackhole";
pub const T_WHITE: &str = "whitehole";
pub const T_PORTAL: &str = "portal";

/// 식물·씨앗 재질과 중력 도구를 재질 표에 붙인다 (Engine::new에서 셰이더 상수를 만들기 전에)
pub fn add_mats(db: &mut MatDb) {
    let mtw = db.mtw * 4;
    let row = |db: &MatDb, k: &str| -> Vec<f32> { let i = db.id(k); db.table[i * mtw..(i + 1) * mtw].to_vec() };
    let wood = row(db, "WOOD");
    let sand = row(db, "SAND");
    let t0 = db.amb;
    let push = |db: &mut MatDb, key: &str, name: &str, kind: u32, c: [u8; 3], desc: &str, pin: bool, hp: f32, mut r: Vec<f32>| -> usize {
        let id = db.mats.len();
        r[24] = c[0] as f32; r[25] = c[1] as f32; r[26] = c[2] as f32;
        db.table.extend_from_slice(&r);
        db.mats.push(Mat { id, name: name.into(), desc: desc.into(), kind, c, sym: None, z: None, iso: false, pin, hp, t0 });
        db.ids.insert(key.into(), id);
        id
    };
    // 식물: 나무처럼 타고, 제자리에 붙어 있다. 곁의 물을 빨아들여 식물로 바꾼다.
    let mut p = wood.clone();
    p[1] = 0.5; p[27] = 22.0;
    let plant = push(db, "PLANT", "식물", K_SOLID, [64, 150, 58], "물을 빨아들이며 자라요. 제자리에 붙어 있고 불에 잘 타요. 0~60°C에서만 자라요.", true, 12.0, p);
    // 씨앗: 모래처럼 쌓이는 가루. 물에 닿으면 싹이 터서 식물이 된다.
    let mut s = sand.clone();
    s[1] = 0.9; s[10] = wood[10]; s[11] = wood[11]; s[27] = 14.0;
    let seed = push(db, "SEED", "씨앗", K_POWDER, [168, 132, 70], "물에 닿으면 싹이 터서 식물이 돼요. 흙이나 모래 위에 뿌리고 물을 주세요.", false, 1.0, s);
    for (k, name, c, desc) in [
        (T_BLACK, "블랙홀", [40, 20, 60], "둘레를 끌어당기고, 너무 가까이 온 물질은 삼켜요. 삼킬수록 무거워져요. 같은 자리를 다시 누르면 없어져요."),
        (T_WHITE, "화이트홀", [235, 235, 250], "둘레를 밀어내요. 블랙홀이 삼킨 물질이 여기서 튀어나와요. 같은 자리를 다시 누르면 없어져요."),
        (T_PORTAL, "포털", [70, 150, 255], "처음 누른 곳이 입구, 다음 누른 곳이 출구예요. 입구로 들어간 가루·액체·기체·조각이 출구로 나와요."),
    ] {
        db.tools.insert(k.into(), Tool { name: name.into(), c, desc: desc.into(), brush: false });
    }
    let cat = Cat { name: "중력·자연".into(), items: vec![
        CatItem { m: Some(plant), t: None }, CatItem { m: Some(seed), t: None },
        CatItem { m: None, t: Some(T_BLACK.into()) }, CatItem { m: None, t: Some(T_WHITE.into()) }, CatItem { m: None, t: Some(T_PORTAL.into()) },
    ] };
    let at = db.cats.iter().position(|c| c.name == "포스").map(|p| p + 1).unwrap_or(db.cats.len());
    db.cats.insert(at, cat);
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct WU {
    count: u32, step: i32, freeze: i32, flags: i32,
    g0: f32, gx: f32, radial: f32, newton_k: f32,
    amb_t: f32, amb_k: f32, seed: f32, nholes: i32,
    nport: i32, fw: i32, fh: i32, cell: f32,
    plant_hp: f32, grow_k: f32, dt: f32, p1: f32,
    holes: [[f32; 4]; MAXH],
    port: [[f32; 4]; MAXP],
    port_r: [f32; 4],
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum GravMode { Down, Angle, Center, Off }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum AirMode { On, NoPressure, NoFlow, Off }

/// 환경 설정
pub struct Env {
    pub grav: GravMode,
    /// 중력 세기 배수 (1 = 보통)
    pub grav_k: f32,
    /// 방향 모드의 각도 (도, 0 = 오른쪽, 90 = 아래)
    pub grav_ang: f32,
    pub newton: bool,
    pub newton_k: f32,
    pub show_field: bool,
    /// 0 벽, 1 사라짐, 2 이어짐
    pub edge: i32,
    pub air: AirMode,
    pub amb_on: bool,
    pub amb_t: f32,
    /// 주변 열 전달 (0~1)
    pub amb_k: f32,
    pub plants: bool,
    pub grow: f32,
}
impl Default for Env {
    fn default() -> Self {
        Env { grav: GravMode::Down, grav_k: 1.0, grav_ang: 90.0, newton: false, newton_k: 1.0, show_field: false, edge: 0, air: AirMode::On,
            amb_on: false, amb_t: 22.0, amb_k: 0.3, plants: true, grow: 1.0 }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum HoleKind { Black, White }
pub struct Hole { pub x: f32, pub y: f32, pub kind: HoleKind, pub mass: f32, pub eaten: u32 }
pub struct Portal { pub a: [f32; 2], pub b: Option<[f32; 2]>, pub r: f32 }

pub struct World {
    pub env: Env,
    pub holes: Vec<Hole>,
    pub portals: Vec<Portal>,
    device: wgpu::Device, queue: wgpu::Queue,
    fw: u32, fh: u32, w: u32, h: u32,
    u_buf: wgpu::Buffer, u_stride: u64,
    mg: wgpu::Buffer, fld: wgpu::Buffer, eaten_buf: wgpu::Buffer,
    p_mass: wgpu::ComputePipeline, p_field: wgpu::ComputePipeline, p_step: wgpu::ComputePipeline,
    g_mass: wgpu::BindGroup, g_field: wgpu::BindGroup, g_step: Vec<wgpu::BindGroup>,
    p_air: wgpu::RenderPipeline, air_view: wgpu::TextureView,
    plant_hp: f32,
    frame: u64, step_no: i32, rng: u64,
    tool_frame: u64,
    field_live: bool,
    /// 읽어 온 중력장 (보기용)과 삼킨 수
    pub field_cpu: Vec<[f32; 2]>,
    eaten_seen: [u32; MAXH],
    pending: Option<(wgpu::Buffer, Arc<Mutex<Option<bool>>>)>,
}

pub struct Bufs<'a> { pub mats: &'a wgpu::Buffer, pub st_a: &'a wgpu::Buffer, pub grid: &'a wgpu::Buffer, pub air: &'a wgpu::TextureView }

const AIR_MASK: &str = r#"
@vertex fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
  let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u)); return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
@fragment fn fs() -> @location(0) vec4<f32> { return vec4<f32>(0.0); }
"#;

impl World {
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, consts: &str, db: &MatDb, max_sub: usize, b: Bufs) -> Self {
        let (w, h) = (db.w, db.h);
        let (fw, fh) = (w.div_ceil(CELL), h.div_ceil(CELL));
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("world"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{}", include_str!("shaders/world.wgsl")).into()) });
        let cp = |e: &str| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(e), layout: None, module: &m, entry_point: Some(e), compilation_options: Default::default(), cache: None });
        let p_mass = cp("wmass"); let p_field = cp("wfield"); let p_step = cp("wstep");
        let buf = |label: &str, size: u64, usage: wgpu::BufferUsages| d.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false });
        let su = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC;
        let align = d.limits().min_uniform_buffer_offset_alignment as u64;
        let u_stride = (std::mem::size_of::<WU>() as u64).div_ceil(align) * align;
        let u_buf = buf("world_u", u_stride * max_sub as u64, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        let nf = (fw * fh) as u64;
        let mg = buf("world_mass", nf * 4, su);
        let fld = buf("world_field", nf * 8, su);
        let eaten_buf = buf("world_eaten", MAXH as u64 * 4, su);
        fn e(k: u32, r: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: k, resource: r } }
        let ub = |off: u64| wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &u_buf, offset: off, size: std::num::NonZeroU64::new(std::mem::size_of::<WU>() as u64) });
        let bg = |p: &wgpu::ComputePipeline, es: &[wgpu::BindGroupEntry]| d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &p.get_bind_group_layout(0), entries: es });
        let g_mass = bg(&p_mass, &[e(0, b.mats.as_entire_binding()), e(1, b.st_a.as_entire_binding()), e(4, ub(0)), e(5, mg.as_entire_binding())]);
        let g_field = bg(&p_field, &[e(3, fld.as_entire_binding()), e(4, ub(0)), e(5, mg.as_entire_binding())]);
        let g_step = (0..max_sub).map(|s| bg(&p_step, &[
            e(0, b.mats.as_entire_binding()), e(1, b.st_a.as_entire_binding()), e(2, b.grid.as_entire_binding()), e(3, fld.as_entire_binding()),
            e(4, ub(s as u64 * u_stride)), e(6, eaten_buf.as_entire_binding()),
        ])).collect();
        // 공기 방식: 공기 칸(속도 xy, 압력 z)에 채널별 상수를 곱한다 (결과 = 이전 값 × 혼합 상수)
        let am = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("air_mask"), source: wgpu::ShaderSource::Wgsl(AIR_MASK.into()) });
        let mul = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::Constant, operation: wgpu::BlendOperation::Add };
        let p_air = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("air_mask"), layout: None,
            vertex: wgpu::VertexState { module: &am, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState { module: &am, entry_point: Some("fs"), compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba16Float, blend: Some(wgpu::BlendState { color: mul, alpha: mul }), write_mask: wgpu::ColorWrites::ALL })] }),
            primitive: Default::default(), depth_stencil: None, multisample: Default::default(), multiview_mask: None, cache: None,
        });
        let plant_hp = db.mats[db.id("PLANT")].hp;
        World {
            env: Env::default(), holes: Vec::new(), portals: Vec::new(), device: d.clone(), queue: q.clone(), fw, fh, w, h,
            u_buf, u_stride, mg, fld, eaten_buf, p_mass, p_field, p_step, g_mass, g_field, g_step, p_air, air_view: b.air.clone(),
            plant_hp, frame: 0, step_no: 0, rng: 0x2545F4914F6CDD1D, tool_frame: 0, field_live: false,
            field_cpu: vec![[0.0; 2]; nf as usize], eaten_seen: [0; MAXH], pending: None,
        }
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13; self.rng ^= self.rng >> 7; self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn reset(&mut self) {
        self.holes.clear(); self.portals.clear();
        self.clear_eaten();
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.clear_buffer(&self.fld, 0, None); enc.clear_buffer(&self.mg, 0, None);
        self.queue.submit([enc.finish()]);
        self.field_cpu.iter_mut().for_each(|v| *v = [0.0; 2]);
        self.field_live = false;
    }
    fn clear_eaten(&mut self) {
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.clear_buffer(&self.eaten_buf, 0, None);
        self.queue.submit([enc.finish()]);
        self.eaten_seen = [0; MAXH];
        self.pending = None;
    }

    /// 프레임 시작: 엔진의 세로 중력 배수와 가장자리 방식을 정한다
    pub fn sync(&mut self, grav_dir: &mut f32, edge: &mut i32) {
        self.frame += 1;
        let e = &self.env;
        *grav_dir = match e.grav { GravMode::Down => e.grav_k, GravMode::Angle => e.grav_k * e.grav_ang.to_radians().sin(), GravMode::Center | GravMode::Off => 0.0 };
        *edge = e.edge;
    }

    fn hole_strength(h: &Hole) -> f32 { G_HOLE * h.mass * if h.kind == HoleKind::Black { 1.0 } else { -1.0 } }
    fn horizon(h: &Hole) -> f32 { if h.kind == HoleKind::Black { 2.0 + h.mass.sqrt() * 1.2 } else { 2.5 } }

    /// 세부단계 수만큼 설정을 쓰고, 뉴턴 중력이면 질량 모으기와 중력장 계산을 넣는다
    pub fn prepare(&mut self, enc: &mut wgpu::CommandEncoder, nv: u32, subs: usize, freeze: bool, g0: f32, sub_dt: f32) {
        let e = &self.env;
        let mut flags = 0;
        if e.newton { flags |= 1; }
        if e.plants { flags |= 2; }
        if e.amb_on && e.amb_k > 0.0 { flags |= 4; }
        let gx = if e.grav == GravMode::Angle { e.grav_k * e.grav_ang.to_radians().cos() } else { 0.0 };
        let radial = if e.grav == GravMode::Center { e.grav_k } else { 0.0 };
        let mut u = WU {
            count: nv, freeze: freeze as i32, flags, g0, gx, radial, newton_k: G_NEWTON * e.newton_k,
            amb_t: e.amb_t, amb_k: e.amb_k * e.amb_k * 0.004, nholes: self.holes.len().min(MAXH) as i32,
            fw: self.fw as i32, fh: self.fh as i32, cell: CELL as f32, plant_hp: self.plant_hp, grow_k: 0.0015 * e.grow, dt: if sub_dt > 0.0 { sub_dt } else { 1.0 }, ..Default::default()
        };
        for (k, h) in self.holes.iter().take(MAXH).enumerate() { u.holes[k] = [h.x, h.y, Self::hole_strength(h), Self::horizon(h)]; }
        let mut np = 0;
        for p in &self.portals { if let Some(b) = p.b { if np < MAXP { u.port[np] = [p.a[0], p.a[1], b[0], b[1]]; u.port_r[np] = p.r; np += 1; } } }
        u.nport = np as i32;
        let mut bytes = vec![0u8; self.u_stride as usize * subs.max(1)];
        for s in 0..subs.max(1) {
            self.step_no += 1;
            u.step = self.step_no;
            u.seed = self.rand() * 100.0;
            let off = s * self.u_stride as usize;
            bytes[off..off + std::mem::size_of::<WU>()].copy_from_slice(bytemuck::bytes_of(&u));
        }
        self.queue.write_buffer(&self.u_buf, 0, &bytes);
        if self.env.newton && !freeze {
            enc.clear_buffer(&self.mg, 0, None);
            let mut cp = enc.begin_compute_pass(&Default::default());
            cp.set_pipeline(&self.p_mass); cp.set_bind_group(0, &self.g_mass, &[]); cp.dispatch_workgroups(nv.div_ceil(128), 1, 1);
            cp.set_pipeline(&self.p_field); cp.set_bind_group(0, &self.g_field, &[]); cp.dispatch_workgroups((self.fw * self.fh).div_ceil(64), 1, 1);
            self.field_live = true;
        } else if !self.env.newton && self.field_live {
            enc.clear_buffer(&self.fld, 0, None);
            self.field_cpu.iter_mut().for_each(|v| *v = [0.0; 2]);
            self.field_live = false;
        }
    }

    /// 세부단계마다 shape(B→A) 다음에
    pub fn step(&self, enc: &mut wgpu::CommandEncoder, s: usize, nv: u32) {
        let mut cp = enc.begin_compute_pass(&Default::default());
        cp.set_pipeline(&self.p_step); cp.set_bind_group(0, &self.g_step[s], &[]); cp.dispatch_workgroups(nv.div_ceil(128), 1, 1);
    }

    /// 공기 계산 뒤: 공기 방식에 따라 압력이나 흐름을 지운다
    pub fn after_air(&self, enc: &mut wgpu::CommandEncoder) {
        let k = match self.env.air { AirMode::On => return, AirMode::NoPressure => [1.0, 1.0, 0.0, 1.0], AirMode::NoFlow => [0.0, 0.0, 1.0, 1.0], AirMode::Off => [0.0, 0.0, 0.0, 1.0] };
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("air_mask"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &self.air_view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None, multiview_mask: None,
        });
        rp.set_pipeline(&self.p_air);
        rp.set_blend_constant(wgpu::Color { r: k[0], g: k[1], b: k[2], a: k[3] });
        rp.draw(0..3, 0..1);
    }

    /// 프레임을 제출한 뒤: 가끔 중력장과 삼킨 수를 읽어 온다 (보기와 블랙홀 무게)
    pub fn after_submit(&mut self) {
        if let Some((buf, flag)) = &self.pending {
            let r = *flag.lock().unwrap();
            match r {
                None => return,
                Some(ok) => {
                    if ok {
                        let nf = (self.fw * self.fh) as usize;
                        {
                            let v = buf.slice(..).get_mapped_range().expect("map");
                            let f: &[[f32; 2]] = bytemuck::cast_slice(&v[..nf * 8]);
                            self.field_cpu.copy_from_slice(f);
                            let c: &[u32] = bytemuck::cast_slice(&v[nf * 8..]);
                            for (k, h) in self.holes.iter_mut().take(MAXH).enumerate() {
                                let d = c[k].saturating_sub(self.eaten_seen[k]);
                                self.eaten_seen[k] = c[k];
                                if h.kind == HoleKind::Black && d > 0 { h.eaten += d; h.mass += d as f32 * 0.02; }
                            }
                        }
                        buf.unmap();
                    }
                    self.pending = None;
                }
            }
        }
        let want = (self.env.show_field && self.field_live) || self.holes.iter().any(|h| h.kind == HoleKind::Black);
        if !want || self.frame % 6 != 0 { return; }
        let nf = (self.fw * self.fh) as u64;
        let size = nf * 8 + MAXH as u64 * 4;
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("world_rb"), size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.fld, 0, &staging, 0, nf * 8);
        enc.copy_buffer_to_buffer(&self.eaten_buf, 0, &staging, nf * 8, MAXH as u64 * 4);
        self.queue.submit([enc.finish()]);
        let flag = Arc::new(Mutex::new(None));
        let f2 = flag.clone();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |r| { *f2.lock().unwrap() = Some(r.is_ok()); });
        self.pending = Some((staging, flag));
    }

    /// 중력·자연 도구 (블랙홀·화이트홀·포털). 눌린 첫 프레임에만 놓는다. 이 모듈의 도구면 true.
    pub fn paint_tool(&mut self, name: &str, at: [f32; 2]) -> bool {
        if name != T_BLACK && name != T_WHITE && name != T_PORTAL { return false; }
        let held = self.tool_frame + 1 >= self.frame && self.tool_frame > 0;
        self.tool_frame = self.frame;
        if held { return true; }
        let near = |p: [f32; 2], r: f32| (p[0] - at[0]).powi(2) + (p[1] - at[1]).powi(2) < r * r;
        // 이미 있는 것을 누르면 없앤다
        if let Some(k) = self.holes.iter().position(|h| near([h.x, h.y], Self::horizon(h).max(4.0))) {
            self.holes.remove(k); self.clear_eaten(); return true;
        }
        if let Some(k) = self.portals.iter().position(|p| near(p.a, p.r) || p.b.is_some_and(|b| near(b, p.r))) {
            self.portals.remove(k); return true;
        }
        match name {
            T_BLACK | T_WHITE => {
                if self.holes.len() >= MAXH { self.holes.remove(0); }
                let kind = if name == T_BLACK { HoleKind::Black } else { HoleKind::White };
                self.holes.push(Hole { x: at[0], y: at[1], kind, mass: 30.0, eaten: 0 });
                self.clear_eaten();
            }
            _ => {
                if let Some(p) = self.portals.iter_mut().find(|p| p.b.is_none()) { p.b = Some(at); }
                else {
                    if self.portals.len() >= MAXP { self.portals.remove(0); }
                    self.portals.push(Portal { a: at, b: None, r: 6.0 });
                }
            }
        }
        true
    }

    /// 오른쪽 패널의 "환경" 묶음
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("환경 (중력·공기·온도)").default_open(false).show(ui, |ui| {
            let e = &mut self.env;
            ui.horizontal_wrapped(|ui| {
                ui.label("중력");
                for (v, n) in [(GravMode::Down, "아래"), (GravMode::Angle, "방향"), (GravMode::Center, "가운데로"), (GravMode::Off, "없음")] { ui.selectable_value(&mut e.grav, v, n); }
            });
            if e.grav != GravMode::Off { ui.add(egui::Slider::new(&mut e.grav_k, -3.0..=5.0).text("중력 세기")); }
            if e.grav == GravMode::Angle { ui.add(egui::Slider::new(&mut e.grav_ang, 0.0..=360.0).text("방향 (90° = 아래)").suffix("°")); }
            ui.checkbox(&mut e.newton, "물질끼리 끌어당김 (뉴턴 중력)").on_hover_text("모든 물질이 질량만큼 서로 끌어당겨요. 큰 덩어리 둘레로 가루가 모여요.");
            if e.newton { ui.add(egui::Slider::new(&mut e.newton_k, 0.1..=50.0).logarithmic(true).text("끌어당김 세기")); }
            ui.checkbox(&mut e.show_field, "중력 보기 (화살표)");
            ui.horizontal_wrapped(|ui| {
                ui.label("가장자리");
                for (v, n) in [(0, "벽"), (1, "사라짐"), (2, "이어짐")] { ui.selectable_value(&mut e.edge, v, n); }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("공기");
                for (v, n) in [(AirMode::On, "켬"), (AirMode::NoPressure, "압력 끔"), (AirMode::NoFlow, "흐름 끔"), (AirMode::Off, "끔")] { ui.selectable_value(&mut e.air, v, n); }
            });
            ui.checkbox(&mut e.amb_on, "주변 열 주고받기").on_hover_text("물질이 주변 온도 쪽으로 천천히 식거나 데워져요. 열전도가 큰 금속일수록 빨라요.");
            if e.amb_on {
                ui.add(egui::Slider::new(&mut e.amb_t, -200.0..=1500.0).text("주변 온도").suffix("°C"));
                ui.add(egui::Slider::new(&mut e.amb_k, 0.0..=1.0).text("열 전달"));
            }
            ui.checkbox(&mut e.plants, "식물 자라기");
            if e.plants { ui.add(egui::Slider::new(&mut e.grow, 0.1..=10.0).logarithmic(true).text("자라는 빠르기")); }
            if !self.holes.is_empty() || !self.portals.is_empty() {
                ui.separator();
                for h in &self.holes {
                    if h.kind == HoleKind::Black { ui.label(format!("블랙홀 ({:.0}, {:.0}) · 무게 {:.0} · 삼킨 입자 {}", h.x, h.y, h.mass, h.eaten)); }
                    else { ui.label(format!("화이트홀 ({:.0}, {:.0})", h.x, h.y)); }
                }
                for p in &self.portals { ui.label(match p.b { Some(b) => format!("포털 ({:.0}, {:.0}) → ({:.0}, {:.0})", p.a[0], p.a[1], b[0], b[1]), None => "포털: 출구 자리를 누르세요".into() }); }
                if ui.button("블랙홀·화이트홀·포털 모두 없애기").clicked() { self.holes.clear(); self.portals.clear(); self.clear_eaten(); }
            }
        });
    }

    /// 화면 위에 그리기: 블랙홀·화이트홀·포털 표시와 중력 화살표
    pub fn overlay(&self, painter: &egui::Painter, origin: egui::Pos2, scale: f32) {
        let to = |x: f32, y: f32| origin + egui::vec2(x * scale, y * scale);
        if self.env.show_field {
            let gref = 0.25 / (48.0f32 * 48.0);
            for cy in 0..self.fh {
                for cx in 0..self.fw {
                    let (x, y) = ((cx as f32 + 0.5) * CELL as f32, (cy as f32 + 0.5) * CELL as f32);
                    let f = self.field_cpu[(cy * self.fw + cx) as usize];
                    let mut a = [f[0] * G_NEWTON * self.env.newton_k, f[1] * G_NEWTON * self.env.newton_k];
                    if !self.env.newton { a = [0.0, 0.0]; }
                    for h in &self.holes {
                        let (dx, dy) = (h.x - x, h.y - y); let r2 = dx * dx + dy * dy + 4.0; let k = Self::hole_strength(h) / (r2 * r2.sqrt());
                        a[0] += dx * k; a[1] += dy * k;
                    }
                    let m = (a[0] * a[0] + a[1] * a[1]).sqrt();
                    if m < gref * 0.02 { continue; }
                    // 보통 중력 대비 세기를 로그로 길이와 색에
                    let rel = (m / gref).log10().clamp(-1.7, 2.0);
                    let t = (rel + 1.7) / 3.7;
                    let len = CELL as f32 * 0.45 * (0.35 + 0.65 * t);
                    let dir = egui::vec2(a[0] / m, a[1] / m) * len * scale;
                    let col = egui::Color32::from_rgba_unmultiplied((80.0 + 175.0 * t) as u8, (200.0 - 120.0 * t) as u8, (255.0 - 200.0 * t) as u8, 170);
                    painter.arrow(to(x, y) - dir * 0.5, dir, egui::Stroke::new(1.2, col));
                }
            }
        }
        for h in &self.holes {
            let c = to(h.x, h.y); let r = Self::horizon(h) * scale;
            if h.kind == HoleKind::Black {
                painter.circle_filled(c, r, egui::Color32::BLACK);
                painter.circle_stroke(c, r + 1.5, egui::Stroke::new(2.0, egui::Color32::from_rgb(255, 150, 60)));
                painter.circle_stroke(c, r * 2.2, egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(255, 150, 60, 60)));
            } else {
                painter.circle_filled(c, r, egui::Color32::from_rgb(240, 240, 255));
                painter.circle_stroke(c, r * 2.2, egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(220, 230, 255, 90)));
            }
        }
        for p in &self.portals {
            let a = to(p.a[0], p.a[1]); let r = p.r * scale;
            painter.circle_stroke(a, r, egui::Stroke::new(2.0, egui::Color32::from_rgb(70, 150, 255)));
            if let Some(b) = p.b {
                let b = to(b[0], b[1]);
                painter.circle_stroke(b, r, egui::Stroke::new(2.0, egui::Color32::from_rgb(255, 150, 40)));
                painter.line_segment([a, b], egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(160, 160, 200, 50)));
            }
        }
        let _ = (self.w, self.h);
    }
}

#[cfg(test)]
mod tests {
    use eframe::wgpu::naga;
    #[test]
    fn world_shader_validates() {
        let mut db = crate::mats::MatDb::load();
        super::add_mats(&mut db);
        let full = db.wgsl_consts(crate::engine::GSW) + include_str!("shaders/common.wgsl") + include_str!("shaders/world.wgsl");
        let m = naga::front::wgsl::parse_str(&full).unwrap_or_else(|e| panic!("world: {}", e.emit_to_string(&full)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&m).unwrap_or_else(|e| panic!("world: {e:?}"));
    }

    use crate::engine::{Engine, SpawnOpt};
    use super::*;
    fn engine() -> Option<Engine> {
        let inst = wgpu::Instance::default();
        let ad = pollster::block_on(inst.request_adapter(&Default::default())).ok()?;
        let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
        let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).ok()?;
        Some(Engine::new(&dev, &q))
    }
    fn blob(e: &mut Engine, k: &str, cx: i32, cy: i32, r: i32, o: SpawnOpt) {
        let t = e.db.id(k);
        for dy in -r..=r { for dx in -r..=r { if dx * dx + dy * dy <= r * r { e.spawn((cx + dx) as f32 + 0.5, (cy + dy) as f32 + 0.5, t, o); } } }
    }
    /// (개수, 평균 x, 평균 y, 평균 온도, 퍼짐)
    fn stat(e: &mut Engine, k: &str) -> (usize, f32, f32, f32, f32) {
        e.frame(false, false);
        e.read_sync();
        let t = e.db.id(k) as f32;
        let mut v = Vec::new();
        for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] != t { continue; } let p = e.rb.data[s * 8]; v.push((p[0], p[1], q[1])); }
        let n = v.len().max(1) as f32;
        let (mx, my, mt) = v.iter().fold((0.0, 0.0, 0.0), |a, b| (a.0 + b.0 / n, a.1 + b.1 / n, a.2 + b.2 / n));
        let sp = v.iter().map(|p| ((p.0 - mx).powi(2) + (p.1 - my).powi(2)).sqrt()).sum::<f32>() / n;
        (v.len(), mx, my, mt, sp)
    }
    fn run(e: &mut Engine, n: usize) { for _ in 0..n { e.frame(true, false); } }

    #[test]
    fn world_gpu() {
        let Some(mut e) = engine() else { eprintln!("GPU 없음: 건너뜀"); return; };
        e.sub_steps = 16;
        // 1) 중력 방향: 오른쪽으로
        e.world.env.grav = GravMode::Angle; e.world.env.grav_ang = 0.0;
        blob(&mut e, "SAND", 200, 100, 4, SpawnOpt::default());
        let a = stat(&mut e, "SAND"); run(&mut e, 40); let b = stat(&mut e, "SAND");
        println!("방향 중력: x {:.1} → {:.1}, y {:.1} → {:.1}", a.1, b.1, a.2, b.2);
        assert!(b.1 > a.1 + 3.0 && (b.2 - a.2).abs() < 3.0);
        // 2) 뉴턴 중력 (보통 중력 끔): 모래 구름이 뭉친다
        e.reset(); e.world.env = Env { grav: GravMode::Off, newton: true, newton_k: 40.0, air: AirMode::Off, ..Default::default() };
        let t = e.db.id("SAND");
        for k in 0..600 { let a = k as f32 * 2.399; let r = (k as f32).sqrt() * 1.6; e.spawn(240.0 + a.cos() * r, 104.0 + a.sin() * r, t, SpawnOpt::default()); }
        let a = stat(&mut e, "SAND"); run(&mut e, 60); let b = stat(&mut e, "SAND");
        println!("뉴턴 중력: 퍼짐 {:.2} → {:.2}", a.4, b.4);
        assert!(b.4 < a.4 * 0.9);
        // 3) 블랙홀이 삼킨다
        e.reset(); e.world.env = Env { grav: GravMode::Off, ..Default::default() };
        blob(&mut e, "WATER", 200, 100, 5, SpawnOpt::default());
        e.world.holes.push(Hole { x: 230.0, y: 100.0, kind: HoleKind::Black, mass: 30.0, eaten: 0 });
        let a = stat(&mut e, "WATER"); run(&mut e, 80); let b = stat(&mut e, "WATER");
        for _ in 0..20 { e.frame(true, false); let _ = e.read_poll(); }
        println!("블랙홀: 물 {} → {}, 삼킴 {} 무게 {:.1}", a.0, b.0, e.world.holes[0].eaten, e.world.holes[0].mass);
        assert!(b.0 < a.0 / 2);
        // 4) 화이트홀이 있으면 삼킨 물질이 거기서 나온다
        e.reset(); e.world.env = Env { grav: GravMode::Off, ..Default::default() };
        blob(&mut e, "WATER", 200, 100, 5, SpawnOpt::default());
        e.world.holes.push(Hole { x: 230.0, y: 100.0, kind: HoleKind::Black, mass: 30.0, eaten: 0 });
        e.world.holes.push(Hole { x: 400.0, y: 100.0, kind: HoleKind::White, mass: 30.0, eaten: 0 });
        let a = stat(&mut e, "WATER"); run(&mut e, 80); let b = stat(&mut e, "WATER");
        println!("블랙홀→화이트홀: 물 {} → {}, 평균 x {:.0} → {:.0}", a.0, b.0, a.1, b.1);
        assert!(b.0 == a.0 && b.1 > 300.0);
        // 5) 포털: 떨어지는 물이 출구로
        e.reset(); e.world.env = Env::default();
        blob(&mut e, "WATER", 100, 95, 4, SpawnOpt::default());
        e.world.portals.push(Portal { a: [100.0, 120.0], b: Some([380.0, 40.0]), r: 8.0 });
        let a = stat(&mut e, "WATER"); run(&mut e, 60); let b = stat(&mut e, "WATER");
        println!("포털: 물 평균 x {:.0} → {:.0}", a.1, b.1);
        assert!(b.1 > 250.0);
        // 6) 가장자리 이어짐: 오른쪽으로 날아간 모래가 왼쪽에서 나온다
        e.reset(); e.world.env = Env { grav: GravMode::Off, edge: 2, ..Default::default() };
        blob(&mut e, "SAND", 470, 100, 3, SpawnOpt { vx: 0.2, ..Default::default() });
        run(&mut e, 20); let b = stat(&mut e, "SAND");
        println!("이어짐: 모래 {}개 평균 x {:.0}", b.0, b.1);
        assert!(b.0 > 20 && b.1 < 240.0);
        // 7) 주변 열: 뜨거운 강철이 식는다
        e.reset(); e.world.env = Env { amb_on: true, amb_t: 22.0, amb_k: 1.0, ..Default::default() };
        blob(&mut e, "STEEL", 200, 100, 4, SpawnOpt { temp: Some(900.0), flags: crate::engine::F_PIN, ..Default::default() });
        let a = stat(&mut e, "STEEL"); run(&mut e, 30); let b = stat(&mut e, "STEEL");
        println!("주변 열: 강철 {:.0}°C → {:.0}°C", a.3, b.3);
        assert!(b.3 < a.3 - 100.0);
        // 8) 식물: 씨앗이 물에 닿아 싹트고 물을 빨아들인다
        e.reset(); e.world.env = Env { grow: 10.0, ..Default::default() };
        let h = e.h as i32;
        for x in 150..260 { for y in h - 6..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, e.db.id("WALL"), SpawnOpt::default()); } }
        for x in 190..220 { for y in h - 12..h - 6 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, e.db.id("WATER"), SpawnOpt::default()); } }
        blob(&mut e, "SEED", 205, h - 20, 2, SpawnOpt::default());
        let w0 = stat(&mut e, "WATER").0; run(&mut e, 80);
        let (p1, w1) = (stat(&mut e, "PLANT").0, stat(&mut e, "WATER").0);
        println!("식물: 물 {w0} → {w1}, 식물 {p1}");
        assert!(p1 > 5 && w1 < w0);
        // 9) 공기 끔에서도 돈다
        e.world.env.air = AirMode::Off; run(&mut e, 3);
    }
}
