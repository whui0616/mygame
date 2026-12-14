// 전기 부품과 구역 벽.
// 물리 셰이더(phys.wgsl)는 건드리지 않고, 강체 단계 다음에 계산 단계 두 개를 더 돈다:
//   1) circuit.wgsl: 입자마다 — 벽에 막히면 위치 되돌리기, 흡수, 정지, 컨베이어, 부품 논리(반도체·스위치·지연·무선·감지기·피스톤)
//   2) circuit_cells.wgsl: 벽 칸마다 — 전도·감지·문·정지 벽의 전기 상태
// 부품 재질은 add_mats가 재질 표 끝에 붙인다(번호는 그때 정해지고, 이름 M_* 으로만 찾는다).
use crate::mats::{Cat, CatItem, Mat, MatDb, Tool};
use bytemuck::{Pod, Zeroable};
use eframe::{egui, wgpu};
use std::sync::{Arc, Mutex};

/// 벽 칸 크기 (공기 격자와 같다)
pub const WC: u32 = 4;
const SIG_GROUPS: u32 = 65536; // 덩어리 번호별 신호 (피스톤)
const SIG_CH: u32 = SIG_GROUPS; // 무선 채널 256개
const SIG_CONV: u32 = SIG_CH + 256; // 컨베이어가 있는지
const SIG_N: u32 = SIG_CONV + 16;

// 벽 종류 (0 = 없음)
pub const W_BLOCK: u8 = 1;
pub const W_LIQ: u8 = 2;
pub const W_POW: u8 = 3;
pub const W_GAS: u8 = 4;
pub const W_ABSORB: u8 = 5;
pub const W_DETECT: u8 = 6;
pub const W_COND: u8 = 7;
pub const W_DOOR: u8 = 8;
pub const W_STASIS: u8 = 9;

/// (도구 이름, 벽 종류, 이름, 색, 설명)
const WALLS: &[(&str, u8, &str, [u8; 3], &str)] = &[
    ("wall_block", W_BLOCK, "막는 벽", [120, 125, 140], "모든 입자를 막아요. 칸 단위로 그려요."),
    ("wall_liquid", W_LIQ, "액체만 통과", [60, 120, 220], "액체만 지나가고 나머지는 막아요."),
    ("wall_powder", W_POW, "가루만 통과", [200, 170, 90], "가루만 지나가고 나머지는 막아요."),
    ("wall_gas", W_GAS, "기체만 통과", [150, 200, 210], "기체와 불만 지나가고 나머지는 막아요."),
    ("wall_absorb", W_ABSORB, "흡수 벽", [90, 60, 110], "들어온 입자를 없애요. 공기는 그대로 통해요."),
    ("wall_detect", W_DETECT, "감지 벽", [230, 130, 60], "입자가 들어오면 전기를 내요. 닿은 전도체와 전기 벽으로 흘러요."),
    ("wall_cond", W_COND, "전도 벽", [210, 190, 80], "전기를 칸끼리, 닿은 전도체와 주고받아요."),
    ("wall_door", W_DOOR, "전기 문", [110, 160, 120], "평소엔 막고, 전기가 오는 동안 열려요."),
    ("wall_stasis", W_STASIS, "정지 벽", [130, 110, 200], "안의 입자를 멈춰 둬요. 전기가 오는 동안 풀려요."),
    ("wall_erase", 0, "벽 지우기", [70, 70, 70], "그린 벽을 지워요."),
];

/// 부품 재질: (키, 이름, 색, 전도체인지, 설명)
const DEVS: &[(&str, &str, [u8; 3], bool, &str)] = &[
    ("SEMI_P", "양반도체", [205, 95, 85], true, "전기를 받으면 다음으로 넘겨요. 음반도체에서 오는 전기는 받지 않아요(양→음 한 방향). 스위치를 켜요."),
    ("SEMI_N", "음반도체", [85, 115, 210], true, "전기를 받으면 다음으로 넘겨요. 양반도체 → 음반도체 방향으로만 흘러요. 스위치를 꺼요."),
    ("SWITCH", "스위치", [150, 150, 150], true, "켜져 있을 때만 전기를 통해요. 전기 도구로 누르면 켜짐/꺼짐이 바뀌고, 양반도체 전기에 켜지고 음반도체 전기에 꺼져요."),
    ("DELAY", "지연기", [180, 140, 220], true, "전기를 받고 정한 시간이 지난 뒤에 내보내요. 시간은 오른쪽 '부품 설정'에서 그리기 전에 정해요."),
    ("RADIO", "무선기", [110, 210, 205], true, "같은 채널의 무선기끼리 선 없이 전기를 주고받아요. 채널은 '부품 설정'에서 정해요."),
    ("DETECT", "접촉 감지기", [235, 145, 45], true, "고정되지 않은 입자가 닿으면 전기를 내요."),
    ("TSENSE", "온도 감지기", [235, 85, 45], true, "자신이나 닿은 입자가 정한 온도보다 뜨거우면 전기를 내요."),
    ("PSENSE", "압력 감지기", [110, 175, 240], true, "그 자리 기압이 정한 값보다 높으면 전기를 내요."),
    ("PISTON", "피스톤", [150, 145, 120], false, "전기가 오는 동안 정한 방향으로 늘어나 밀고, 끊기면 돌아와요. 한 번에 그린 덩어리가 같이 움직여요."),
    ("CONVEYOR", "컨베이어", [75, 80, 95], false, "위에 놓인 입자를 정한 방향으로 실어 날라요."),
];
const WIRE: (&str, &str, [u8; 3], &str) = ("C_WIRE", "회로선", [215, 175, 80], "고정된 전선이에요. 부서지지 않고 떨어지지 않아 회로를 짜기 좋아요.");

/// 재질 표 끝에 부품 재질을 붙이고, '전기' 칸과 '벽' 칸을 채운다.
pub fn add_mats(db: &mut MatDb) {
    let mtw = db.mtw * 4;
    let row = |db: &MatDb, k: &str| -> Vec<f32> { let i = db.id(k); db.table[i * mtw..(i + 1) * mtw].to_vec() };
    let wall = row(db, "WALL");
    let copper = row(db, "COPPER");
    let t0 = db.amb;
    let push = |db: &mut MatDb, key: &str, name: &str, c: [u8; 3], desc: &str, mut r: Vec<f32>| -> usize {
        let id = db.mats.len();
        r[24] = c[0] as f32; r[25] = c[1] as f32; r[26] = c[2] as f32; r[27] = 6.0;
        db.table.extend_from_slice(&r);
        db.mats.push(Mat { id, name: name.into(), desc: desc.into(), kind: crate::mats::K_SOLID, c, sym: None, z: None, iso: false, pin: false, hp: 1e6, t0 });
        db.ids.insert(key.into(), id);
        id
    };
    // 회로선: 구리 성질 + 고정, 부서지지 않음, 전열 없음
    let mut w = copper.clone();
    w[2] = 1e6; w[3] = 99.0; w[8] = 0.0; w[16] = 0.0; w[29] = 1.0; w[15] = 1.0;
    let wire = push(db, WIRE.0, WIRE.1, WIRE.2, WIRE.3, w);
    let mut ids = vec![wire];
    for (k, name, c, cond, desc) in DEVS {
        let mut r = wall.clone();
        r[15] = if *cond { 1.0 } else { 0.0 }; r[16] = 0.0; r[29] = 1.0;
        ids.push(push(db, k, name, *c, desc, r));
    }
    if let Some(cat) = db.cats.iter_mut().find(|c| c.name == "전기") {
        let at = cat.items.iter().position(|it| it.t.is_some()).unwrap_or(cat.items.len());
        for (k, id) in ids.iter().enumerate() { cat.items.insert(at + k, CatItem { m: Some(*id), t: None }); }
    } else {
        db.cats.push(Cat { name: "전기".into(), items: ids.iter().map(|&m| CatItem { m: Some(m), t: None }).collect() });
    }
    for (key, _, name, c, desc) in WALLS { db.tools.insert((*key).into(), Tool { name: (*name).into(), c: *c, desc: (*desc).into(), brush: true }); }
    let wcat = Cat { name: "벽".into(), items: WALLS.iter().map(|w| CatItem { m: None, t: Some(w.0.into()) }).collect() };
    let at = db.cats.iter().position(|c| c.name == "전기").map(|p| p + 1).unwrap_or(db.cats.len());
    db.cats.insert(at, wcat);
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct CU {
    count: u32, step: i32, walls: i32, hold: f32,
    tool: i32, tr: f32, tp: [f32; 2],
    chan: f32, delay: f32, temp: f32, press: f32,
    plen: f32, dir: f32, cspd: f32, pspd: f32,
    dt: f32, q0: f32, q1: f32, q2: f32,
}

/// 새로 그리는 부품에 들어갈 설정
pub struct Params { pub chan: u32, pub delay_frames: f32, pub temp: f32, pub press: f32, pub plen: f32, pub dir: u32, pub cspd: f32 }
impl Default for Params { fn default() -> Self { Params { chan: 1, delay_frames: 15.0, temp: 100.0, press: 1.0, plen: 8.0, dir: 0, cspd: 0.03 } } }

pub struct Circuit {
    device: wgpu::Device, queue: wgpu::Queue,
    pub ww: u32, pub wh: u32, nc: u32,
    pub walls: Vec<u8>, walls_dirty: bool, any_walls: bool,
    wall_buf: wgpu::Buffer, atom: wgpu::Buffer, dev: wgpu::Buffer,
    u_buf: wgpu::Buffer, u_stride: u64,
    p_parts: wgpu::ComputePipeline, p_cells: wgpu::ComputePipeline,
    g_parts: Vec<wgpu::BindGroup>, g_cells: Vec<wgpu::BindGroup>,
    step_no: i32, subs: usize, nv: u32, active: bool,
    pub params: Params,
    /// 벽 칸별 (전기, 열림) 읽어 온 값
    pub wall_live: Vec<[f32; 2]>,
    pending: Option<(wgpu::Buffer, Arc<Mutex<Option<bool>>>)>,
    rb_tick: u32,
}

pub struct Bufs<'a> { pub mats: &'a wgpu::Buffer, pub st_a: &'a wgpu::Buffer, pub st_b: &'a wgpu::Buffer, pub grid: &'a wgpu::Buffer, pub air: &'a wgpu::TextureView }

impl Circuit {
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, db: &MatDb, gsw: u32, np: u32, max_sub: usize, b: Bufs) -> Self {
        let (ww, wh) = (db.w / WC, db.h / WC);
        let nc = ww * wh;
        let dev_first = db.id("SEMI_P"); let dev_last = db.id("CONVEYOR");
        let mut consts = db.wgsl_consts(gsw) + include_str!("shaders/common.wgsl");
        consts += &format!("\nconst WC: i32 = {WC}; const WW: i32 = {ww}; const WH: i32 = {wh}; const NC: i32 = {nc};\nconst SIG_N: i32 = {SIG_N}; const SIG_CH: i32 = {SIG_CH}; const SIG_CONV: i32 = {SIG_CONV}; const WIN0: i32 = {};\nconst DEV_FIRST: i32 = {dev_first}; const DEV_LAST: i32 = {dev_last};\n", SIG_N * 2);
        for (n, v) in [("BLOCK", W_BLOCK), ("LIQ", W_LIQ), ("POW", W_POW), ("GAS", W_GAS), ("ABSORB", W_ABSORB), ("DETECT", W_DETECT), ("COND", W_COND), ("DOOR", W_DOOR), ("STASIS", W_STASIS)] { consts += &format!("const W_{n}: i32 = {v};\n"); }
        let module = |name: &str, src: &str| d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(name), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{src}").into()) });
        let m_parts = module("circuit", include_str!("shaders/circuit.wgsl"));
        let m_cells = module("circuit_cells", include_str!("shaders/circuit_cells.wgsl"));
        let cp = |m: &wgpu::ShaderModule, label: &str| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(label), layout: None, module: m, entry_point: Some("main"), compilation_options: Default::default(), cache: None });
        let p_parts = cp(&m_parts, "circuit");
        let p_cells = cp(&m_cells, "circuit_cells");
        let su = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC;
        let buf = |label: &str, size: u64, usage: wgpu::BufferUsages| d.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false });
        let wall_buf = buf("walls", nc as u64 * 3 * 16, su);
        let atom = buf("circuit_atom", (SIG_N as u64 * 2 + nc as u64) * 4, su);
        let dev = buf("circuit_dev", np as u64 * 3 * 16, su);
        let align = d.limits().min_uniform_buffer_offset_alignment as u64;
        let u_stride = (std::mem::size_of::<CU>() as u64).div_ceil(align) * align;
        let u_buf = buf("circuit_u", u_stride * max_sub as u64, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        let ub = |s: usize| wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &u_buf, offset: s as u64 * u_stride, size: std::num::NonZeroU64::new(std::mem::size_of::<CU>() as u64) });
        fn e(n: u32, r: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: n, resource: r } }
        let g_parts = (0..max_sub).map(|s| d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &p_parts.get_bind_group_layout(0), entries: &[
            e(0, b.mats.as_entire_binding()), e(1, b.st_a.as_entire_binding()), e(2, b.st_b.as_entire_binding()), e(3, b.grid.as_entire_binding()),
            e(4, wall_buf.as_entire_binding()), e(5, atom.as_entire_binding()), e(6, dev.as_entire_binding()), e(7, ub(s)), e(8, wgpu::BindingResource::TextureView(b.air)),
        ] })).collect();
        let g_cells = (0..max_sub).map(|s| d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &p_cells.get_bind_group_layout(0), entries: &[
            e(4, wall_buf.as_entire_binding()), e(5, atom.as_entire_binding()), e(7, ub(s)),
        ] })).collect();
        let mut c = Circuit {
            device: d.clone(), queue: q.clone(), ww, wh, nc, walls: vec![0; nc as usize], walls_dirty: false, any_walls: false,
            wall_buf, atom, dev, u_buf, u_stride, p_parts, p_cells, g_parts, g_cells,
            step_no: 0, subs: 0, nv: 0, active: false, params: Params::default(), wall_live: vec![[0.0; 2]; nc as usize], pending: None, rb_tick: 0,
        };
        c.reset();
        c
    }

    /// 공기 막힘(airwall.rs)이 구역 벽을 읽는다
    pub fn wall_buf(&self) -> &wgpu::Buffer { &self.wall_buf }
    pub fn any_walls(&self) -> bool { self.any_walls }

    pub fn reset(&mut self) {
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.clear_buffer(&self.wall_buf, 0, None); enc.clear_buffer(&self.atom, 0, None); enc.clear_buffer(&self.dev, 0, None);
        self.queue.submit([enc.finish()]);
        self.walls.fill(0); self.walls_dirty = false; self.any_walls = false;
        self.wall_live.iter_mut().for_each(|v| *v = [0.0; 2]);
    }

    /// 프레임 시작: 세부 단계별 설정을 올린다
    pub fn prepare(&mut self, subs: usize, nv: u32, op: &crate::engine::Op, sub_steps: u32, freeze: bool, sub_dt: f32) {
        let dt = if sub_dt > 0.0 { sub_dt } else { 1.0 };
        self.active = !freeze && nv > 0;
        self.subs = subs; self.nv = nv;
        if !self.active { return; }
        if self.walls_dirty {
            let v: Vec<[f32; 4]> = self.walls.iter().map(|&t| [t as f32, 0.0, 0.0, 0.0]).collect();
            self.queue.write_buffer(&self.wall_buf, 0, bytemuck::cast_slice(&v));
            self.walls_dirty = false;
            self.any_walls = self.walls.iter().any(|&t| t != 0);
        }
        let p = &self.params;
        let mut data = vec![0u8; self.u_stride as usize * subs];
        for s in 0..subs {
            self.step_no += 1;
            let u = CU {
                count: nv, step: self.step_no, walls: self.any_walls as i32, hold: 40.0 + 2.0 * sub_steps as f32,
                tool: op.tool, tr: op.tr, tp: op.tp,
                chan: p.chan as f32, delay: (p.delay_frames * sub_steps as f32).max(1.0), temp: p.temp, press: p.press,
                plen: p.plen, dir: p.dir as f32, cspd: p.cspd, pspd: 0.04 * dt, dt, ..Default::default()
            };
            let o = s * self.u_stride as usize;
            data[o..o + std::mem::size_of::<CU>()].copy_from_slice(bytemuck::bytes_of(&u));
        }
        self.queue.write_buffer(&self.u_buf, 0, &data);
    }

    /// 세부 단계 하나 (강체 단계 다음)
    pub fn step(&self, enc: &mut wgpu::CommandEncoder, s: usize) {
        if !self.active || s >= self.subs { return; }
        let step = self.step_no - self.subs as i32 + 1 + s as i32;
        {
            let mut cp = enc.begin_compute_pass(&Default::default());
            cp.set_pipeline(&self.p_parts); cp.set_bind_group(0, &self.g_parts[s], &[]); cp.dispatch_workgroups(self.nv.div_ceil(128), 1, 1);
            if self.any_walls { cp.set_pipeline(&self.p_cells); cp.set_bind_group(0, &self.g_cells[s], &[]); cp.dispatch_workgroups(self.nc.div_ceil(64), 1, 1); }
        }
        // 이번에 읽은 신호 칸을 비운다 (다음 단계가 여기에 쓴다)
        let par = (step & 1) as u64;
        enc.clear_buffer(&self.atom, par * SIG_N as u64 * 4, Some(SIG_N as u64 * 4));
    }

    /// 벽 칸 전기 상태를 가끔 읽어 온다 (화면 표시용)
    fn poll_walls(&mut self) {
        if let Some((buf, flag)) = &self.pending {
            let _ = self.device.poll(wgpu::PollType::Poll);
            let done = *flag.lock().unwrap();
            if let Some(ok) = done {
                if ok {
                    let view = buf.slice(..).get_mapped_range().expect("map");
                    let v: &[[f32; 4]] = bytemuck::cast_slice(&view);
                    let n = self.nc as usize;
                    for c in 0..n { self.wall_live[c] = [v[c][0].max(v[n + c][0]), v[c][1].max(v[n + c][1])]; }
                }
                let (buf, _) = self.pending.take().unwrap();
                if ok { buf.unmap(); }
            }
            return;
        }
        self.rb_tick += 1;
        if !self.any_walls || self.rb_tick % 6 != 0 { return; }
        let size = self.nc as u64 * 2 * 16;
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("walls_rb"), size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.wall_buf, self.nc as u64 * 16, &staging, 0, size);
        self.queue.submit([enc.finish()]);
        let flag = Arc::new(Mutex::new(None)); let f2 = flag.clone();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |r| { *f2.lock().unwrap() = Some(r.is_ok()); });
        self.pending = Some((staging, flag));
    }

    /// 벽 칸 하나를 정한다 (장면 만들기용)
    pub fn set_wall(&mut self, cx: u32, cy: u32, t: u8) {
        if cx >= self.ww || cy >= self.wh { return; }
        let i = (cy * self.ww + cx) as usize;
        if self.walls[i] != t { self.walls[i] = t; self.walls_dirty = true; if t != 0 { self.any_walls = true; } }
    }

    /// 벽 도구면 칠하고 true
    pub fn paint_tool(&mut self, name: &str, at: [f32; 2], r: f32) -> bool {
        let Some(w) = WALLS.iter().find(|w| w.0 == name) else { return false };
        for (cx, cy) in Self::tool_cells(at, r) { self.set_wall(cx as u32, cy as u32, w.1); }
        true
    }
    /// 벽 붓이 칠할 벽 칸들 (벽 칸 단위, 한 칸 = WC 격자칸). 그리기 미리보기도 이것을 그린다
    pub fn is_wall_tool(name: &str) -> bool { WALLS.iter().any(|w| w.0 == name) }
    pub fn tool_cells(at: [f32; 2], r: f32) -> Vec<(i32, i32)> {
        let wc = WC as f32;
        let rr = r.max(wc * 0.5);
        let (x0, x1) = (((at[0] - rr) / wc).floor().max(0.0) as u32, ((at[0] + rr) / wc).floor() as u32);
        let (y0, y1) = (((at[1] - rr) / wc).floor().max(0.0) as u32, ((at[1] + rr) / wc).floor() as u32);
        let mut out = Vec::new();
        for cy in y0..=y1 {
            for cx in x0..=x1 {
                let (mx, my) = ((cx as f32 + 0.5) * wc, (cy as f32 + 0.5) * wc);
                let (nx, ny) = (at[0].clamp(mx - wc * 0.5, mx + wc * 0.5), at[1].clamp(my - wc * 0.5, my + wc * 0.5));
                if (nx - at[0]).powi(2) + (ny - at[1]).powi(2) > r * r && r >= wc * 0.5 { continue; }
                out.push((cx as i32, cy as i32));
            }
        }
        out
    }

    /// 오른쪽 패널: 새로 그릴 부품의 설정
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("부품 설정 (새로 그리는 부품에 적용)").show(ui, |ui| {
            let p = &mut self.params;
            ui.add(egui::Slider::new(&mut p.chan, 0..=255).text("무선 채널"));
            ui.add(egui::Slider::new(&mut p.delay_frames, 1.0..=240.0).text("지연 (프레임)"));
            ui.add(egui::Slider::new(&mut p.temp, -200.0..=3000.0).text("온도 감지 (°C)"));
            ui.add(egui::Slider::new(&mut p.press, -5.0..=10.0).text("압력 감지"));
            ui.add(egui::Slider::new(&mut p.plen, 1.0..=60.0).text("피스톤 길이"));
            ui.horizontal_wrapped(|ui| {
                ui.label("방향");
                for (d, n) in [(0, "→"), (1, "↓"), (2, "←"), (3, "↑")] { ui.selectable_value(&mut p.dir, d, n); }
            });
            ui.add(egui::Slider::new(&mut p.cspd, 0.005..=0.15).text("컨베이어 속도"));
        });
    }

    /// 그림 위에 벽을 그린다
    pub fn overlay(&mut self, painter: &egui::Painter, rect: egui::Rect, scale: f32) {
        self.poll_walls();
        if !self.any_walls { return; }
        let s = WC as f32 * scale;
        for cy in 0..self.wh {
            for cx in 0..self.ww {
                let i = (cy * self.ww + cx) as usize;
                let t = self.walls[i]; if t == 0 { continue; }
                let Some(w) = WALLS.iter().find(|w| w.1 == t) else { continue };
                let live = self.wall_live[i];
                let spark = live[0] >= 16.5; let open = live[1] > 0.0;
                let mut a = 0.42;
                if (t == W_DOOR || t == W_STASIS) && open { a = 0.12; }
                let mut c = egui::Color32::from_rgb(w.3[0], w.3[1], w.3[2]);
                if spark { c = egui::Color32::from_rgb(200, 230, 255); a = 0.7; }
                let r = egui::Rect::from_min_size(rect.min + egui::vec2(cx as f32 * s, cy as f32 * s), egui::vec2(s, s));
                painter.rect_filled(r, 0.0, c.gamma_multiply(a));
                if t == W_DOOR || t == W_STASIS || t == W_DETECT || t == W_COND {
                    painter.rect_stroke(r.shrink(0.5), 0.0, egui::Stroke::new(1.0, c.gamma_multiply(0.8)), egui::StrokeKind::Inside);
                }
            }
        }
    }

    /// 마우스 아래 벽 이름 (마우스 정보 표시에 쓸 수 있게)
    #[allow(dead_code)]
    pub fn wall_name(&self, x: f32, y: f32) -> Option<&'static str> {
        if x < 0.0 || y < 0.0 { return None; }
        let (cx, cy) = ((x / WC as f32) as u32, (y / WC as f32) as u32);
        if cx >= self.ww || cy >= self.wh { return None; }
        let t = self.walls[(cy * self.ww + cx) as usize];
        WALLS.iter().find(|w| w.1 == t && t != 0).map(|w| w.2)
    }
}

#[cfg(test)]
mod tests {
    // 소프트웨어 GPU(lavapipe 등)로 돌리는 회로·벽 시험: cargo test --release circuit -- --nocapture
    use crate::engine::{Engine, SpawnOpt};
    use eframe::wgpu;

    fn engine() -> Option<Engine> {
        let inst = wgpu::Instance::default();
        let ad = pollster::block_on(inst.request_adapter(&Default::default())).ok()?;
        let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
        let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).ok()?;
        Some(Engine::new(&dev, &q))
    }
    fn line(e: &mut Engine, k: &str, x0: i32, x1: i32, y: i32) { let t = e.db.id(k); for x in x0..=x1 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, t, SpawnOpt::default()); } }
    fn put(e: &mut Engine, k: &str, x: i32, y: i32) { line(e, k, x, x, y); }
    fn floor(e: &mut Engine) { let (w, h) = (e.w as i32, e.h as i32); let t = e.db.id("WALL"); for x in 0..w { for y in h - 4..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, t, SpawnOpt::default()); } } }
    /// 프레임마다 (x,y)에 있는 입자의 전기 최댓값
    fn run_watch(e: &mut Engine, frames: usize, at: &[(f32, f32)]) -> Vec<Vec<f32>> {
        let mut out = vec![vec![]; at.len()];
        for _ in 0..frames {
            e.frame(true, false); e.read_sync();
            for (k, (x, y)) in at.iter().enumerate() {
                let v = e.particle_at(*x, *y).map(|s| e.rb.data[s * 8 + 2][2]).unwrap_or(-1.0);
                out[k].push(v);
            }
        }
        out
    }
    fn first_spark(v: &[f32]) -> Option<usize> { v.iter().position(|&x| x > 0.5) }

    #[test]
    fn circuit_all() {
        let Some(mut e) = engine() else { eprintln!("GPU 없음: 건너뜀"); return; };
        e.sub_steps = 13;
        // 1) 회로선 전도, 반도체 방향 — 줄마다 전지 하나
        // y=20: 전지 → 선 → P N → 선 (통해야 함)
        put(&mut e, "CELL", 10, 20); line(&mut e, "C_WIRE", 11, 20, 20); put(&mut e, "SEMI_P", 21, 20); put(&mut e, "SEMI_N", 22, 20); line(&mut e, "C_WIRE", 23, 30, 20);
        // y=30: 전지 → 선 → N P → 선 (막혀야 함)
        put(&mut e, "CELL", 10, 30); line(&mut e, "C_WIRE", 11, 20, 30); put(&mut e, "SEMI_N", 21, 30); put(&mut e, "SEMI_P", 22, 30); line(&mut e, "C_WIRE", 23, 30, 30);
        // y=40: 스위치(꺼짐)
        put(&mut e, "CELL", 10, 40); line(&mut e, "C_WIRE", 11, 20, 40); put(&mut e, "SWITCH", 21, 40); line(&mut e, "C_WIRE", 22, 30, 40);
        // y=50: 지연기 (15프레임)
        e.circuit.params.delay_frames = 15.0;
        put(&mut e, "CELL", 10, 50); line(&mut e, "C_WIRE", 11, 20, 50); put(&mut e, "DELAY", 21, 50); line(&mut e, "C_WIRE", 22, 30, 50);
        // y=60: 무선 채널 1 → 멀리 채널 1(받아야 함), 채널 2(못 받아야 함)
        put(&mut e, "CELL", 10, 60); line(&mut e, "C_WIRE", 11, 20, 60); put(&mut e, "RADIO", 21, 60);
        put(&mut e, "RADIO", 100, 60); line(&mut e, "C_WIRE", 101, 110, 60);
        e.frame(true, false);
        e.circuit.params.chan = 2;
        put(&mut e, "RADIO", 100, 70); line(&mut e, "C_WIRE", 101, 110, 70);
        // y=90: 접촉 감지기에 모래를 떨어뜨림 / y=100: 온도 감지기 옆 뜨거운 강철
        put(&mut e, "DETECT", 200, 90); line(&mut e, "C_WIRE", 201, 210, 90);
        let sand = e.db.id("SAND"); for x in 198..203 { e.spawn(x as f32 + 0.5, 87.5, sand, SpawnOpt::default()); }
        e.circuit.params.temp = 100.0;
        put(&mut e, "TSENSE", 200, 100); line(&mut e, "C_WIRE", 201, 210, 100);
        let steel = e.db.id("STEEL"); e.spawn(199.5, 100.5, steel, SpawnOpt { temp: Some(600.0), flags: crate::engine::F_PIN, ..Default::default() });
        put(&mut e, "TSENSE", 200, 110); line(&mut e, "C_WIRE", 201, 210, 110);
        // 감지 벽 → 전도 벽 → 회로선
        for cx in 60..63 { e.circuit.set_wall(cx, 22, super::W_DETECT); }
        for cx in 63..67 { e.circuit.set_wall(cx, 22, super::W_COND); }
        line(&mut e, "C_WIRE", 266, 280, 89);
        for x in 241..250 { e.spawn(x as f32 + 0.5, 84.5, sand, SpawnOpt::default()); }
        let probes = [(30.5, 20.5), (30.5, 30.5), (30.5, 40.5), (30.5, 50.5), (110.5, 60.5), (110.5, 70.5), (20.5, 50.5), (210.5, 90.5), (210.5, 100.5), (210.5, 110.5), (280.5, 89.5)];
        let r = run_watch(&mut e, 40, &probes);
        for (k, v) in r.iter().enumerate() { println!("probe {k}: first spark {:?}", first_spark(v)); }
        assert!(first_spark(&r[0]).is_some(), "P→N 방향은 통해야 함");
        assert!(first_spark(&r[1]).is_none(), "N→P 방향은 막혀야 함");
        assert!(first_spark(&r[2]).is_none(), "꺼진 스위치는 막아야 함");
        let d_in = first_spark(&r[6]).unwrap(); let d_out = first_spark(&r[3]).expect("지연기 출력");
        assert!(d_out >= d_in + 10, "지연 {d_in} → {d_out}");
        assert!(first_spark(&r[4]).is_some(), "같은 채널 무선");
        assert!(first_spark(&r[5]).is_none(), "다른 채널 무선은 안 받아야 함");
        assert!(first_spark(&r[7]).is_some(), "접촉 감지기");
        assert!(first_spark(&r[8]).is_some(), "온도 감지기(뜨거움)");
        assert!(first_spark(&r[9]).is_none(), "온도 감지기(차가움)");
        assert!(first_spark(&r[10]).is_some(), "감지 벽 → 전도 벽 → 회로선");
        // 스위치를 전기 도구로 켠다
        e.op = crate::engine::Op { tool: 8, tp: [21.5, 40.5], tr: 1.0, grab_idx: -1, ..Default::default() };
        e.frame(true, false);
        e.op = crate::engine::Op { grab_idx: -1, ..Default::default() };
        let r = run_watch(&mut e, 10, &[(30.5, 40.5)]);
        assert!(first_spark(&r[0]).is_some(), "켠 스위치는 통해야 함");
        println!("회로 OK");
    }

    #[test]
    fn circuit_mech() {
        let Some(mut e) = engine() else { eprintln!("GPU 없음: 건너뜀"); return; };
        e.sub_steps = 13;
        floor(&mut e);
        let h = e.h as i32;
        // 피스톤: 전지-선-피스톤(→ 8칸)
        e.circuit.params.plen = 8.0; e.circuit.params.dir = 0;
        put(&mut e, "CELL", 10, 20); line(&mut e, "C_WIRE", 11, 14, 20);
        let g = e.new_group();
        let t = e.db.id("PISTON");
        for y in 19..=21 { for x in 15..=17 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, t, SpawnOpt { group: g, ..Default::default() }); } }
        // 컨베이어 위 모래 (→)
        line(&mut e, "CONVEYOR", 150, 250, h - 10);
        let sand = e.db.id("SAND");
        for x in 160..170 { for y in h - 16..h - 11 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, sand, SpawnOpt::default()); } }
        // 액체만 통과 벽 띠: 물과 모래를 위에서 떨어뜨림
        for cx in 75..100 { e.circuit.set_wall(cx, 20, super::W_LIQ); }
        let water = e.db.id("WATER");
        for x in 310..330 { for y in 50..60 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, water, SpawnOpt::default()); e.spawn(x as f32 + 40.5, y as f32 + 0.5, sand, SpawnOpt::default()); } }
        // 흡수 벽 웅덩이
        for cx in 30..40 { e.circuit.set_wall(cx, 40, super::W_ABSORB); }
        for x in 125..150 { for y in 120..130 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, sand, SpawnOpt::default()); } }
        // 정지 벽 안의 모래
        for cx in 100..110 { for cy in 10..14 { e.circuit.set_wall(cx, cy, super::W_STASIS); } }
        for x in 405..435 { for y in 42..54 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, sand, SpawnOpt::default()); } }
        // 전기 문 두 개: 왼쪽은 전지가 붙어 열리고, 오른쪽은 닫혀 있다
        for cx in 5..15 { e.circuit.set_wall(cx, 30, super::W_DOOR); e.circuit.set_wall(cx + 20, 30, super::W_DOOR); }
        for cy in 26..31 { e.circuit.set_wall(4, cy, super::W_BLOCK); e.circuit.set_wall(15, cy, super::W_BLOCK); e.circuit.set_wall(24, cy, super::W_BLOCK); e.circuit.set_wall(35, cy, super::W_BLOCK); }
        put(&mut e, "CELL", 20, 122);
        for x in 22..58 { for y in 106..118 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, water, SpawnOpt::default()); e.spawn(x as f32 + 80.5, y as f32 + 0.5, water, SpawnOpt::default()); } }
        for _ in 0..150 { e.frame(true, false); }
        e.read_sync();
        let d = &e.rb.data;
        let (mut px, mut sx, mut sn) = (0.0f32, 0.0f32, 0);
        let (mut wb, mut wt, mut sb, mut st, mut ab, mut stz, mut dl, mut dr) = (0, 0, 0, 0, 0, 0, 0, 0);
        for s in 0..e.rb.n {
            let m = d[s * 8 + 1][0] as usize; if m == 0 { continue; }
            let p = d[s * 8];
            if m == t { px = px.max(p[0]); }
            if m == sand && p[0] > 150.0 && p[0] < 260.0 && p[1] > (h - 20) as f32 { sx += p[0]; sn += 1; }
            if p[0] >= 300.0 && p[0] < 400.0 {
                let below = p[1] > 84.0;
                if m == water { if below { wb += 1 } else { wt += 1 } }
                if m == sand { if below { sb += 1 } else { st += 1 } }
            }
            if m == sand && p[0] >= 120.0 && p[0] < 160.0 && p[1] < 200.0 { ab += 1; }
            if m == sand && p[0] >= 400.0 && p[1] < 56.0 { stz += 1; }
            if m == water && p[1] > 125.0 && p[0] < 64.0 { dl += 1; }
            // 닫힌 문 바로 아래 띠만 센다 (열린 문으로 내려간 물이 바닥을 따라 퍼져 오는 것은 빼고)
            if m == water && p[1] > 125.0 && p[1] < 170.0 && p[0] >= 96.0 && p[0] < 144.0 { dr += 1; }
        }
        println!("피스톤 오른쪽 끝 x {px:.1} (처음 17.5)");
        println!("컨베이어 모래 평균 x {:.1} (처음 ~165)", sx / sn.max(1) as f32);
        println!("액체벽: 물 아래 {wb} 위 {wt} · 모래 아래 {sb} 위 {st}");
        println!("흡수 지역 모래 남은 수 {ab} (처음 250)");
        println!("정지 벽 안 모래 {stz} (처음 360)");
        println!("전기 문 아래로 지나간 물: 열린 문 {dl}, 닫힌 문 {dr}");
        assert!(dl > 100 && dr == 0, "전기 문");
        assert!(ab < 50, "흡수 벽");
        assert!(px > 22.0, "피스톤이 늘어나야 함");
        assert!(sx / sn.max(1) as f32 > 175.0, "컨베이어가 모래를 옮겨야 함");
        assert!(wb > wt && st > sb * 5, "액체만 통과 벽");
        assert!(stz > 300, "정지 벽");
    }

    /// 전원이 없으면 전류는 0이어야 한다: 강철판에 5,000 m/s 탄을 쏜 뒤 (플라스마가 생겨도) 전기가 흐르는 입자가 없어야 함
    #[test]
    fn no_current_without_source() {
        let Some(mut e) = engine() else { eprintln!("GPU 없음: 건너뜀"); return; };
        e.sub_steps = 6;
        floor(&mut e);
        let steel = e.db.id("STEEL");
        for x in 200..206 { for y in 60..180 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, steel, SpawnOpt { flags: crate::engine::F_PIN, ..Default::default() }); } }
        let g = e.new_group();
        for x in 100..106 { for y in 116..122 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, steel, SpawnOpt { group: g, ..Default::default() }); } }
        // 충돌·번개로 생기는 플라스마를 강철판에 붙여 둔다
        if let Some(pl) = e.db.ids.get("PLASMA").copied() {
            for x in 206..212 { for y in 110..130 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, pl, SpawnOpt { temp: Some(9000.0), ..Default::default() }); } }
            // 공중에 떠 있는 플라스마 덩어리 (금속과 떨어져 있음)
            for x in 300..330 { for y in 40..60 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, pl, SpawnOpt { temp: Some(9000.0), ..Default::default() }); } }
        }
        e.frame(true, false);
        let count = |e: &Engine| -> usize { (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] > 0.5 && e.rb.data[s * 8 + 2][2] > 0.5).count() };
        e.read_sync();
        let first = count(&e);
        println!("  플라스마를 놓은 직후 전기 흐르는 입자 {first}개");
        let v = crate::armor::ms_to_cells(5000.0);
        e.launch = Some(crate::engine::Launch { kind: 1, rect: [0.0; 4], group: g, new_group: 0.0, vel: [v, 0.0] });
        let plasma = e.db.ids.get("PLASMA").copied();
        let (mut worst, mut pl) = (first, 0);
        for f in 0..120 {
            e.frame(true, false);
            if f > 20 && f % 10 != 9 { continue; }
            e.read_sync();
            let (mut n, mut np) = (0, 0);
            for s in 0..e.rb.n {
                let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
                if Some(q[0] as usize) == plasma { np += 1; }
                if e.rb.data[s * 8 + 2][2] > 0.5 { n += 1; }
            }
            worst = worst.max(n); pl = pl.max(np);
        }
        println!("5,000 m/s 충돌: 플라스마 최대 {pl}개, 전기 흐르는 입자 최대 {worst}개");
        assert_eq!(worst, 0, "전원 없이 전류가 생김");
    }
}
