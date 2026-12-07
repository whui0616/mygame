// 발사와 잡기 (웹판 e_main.js의 발사 부분을 옮기고 탄 자세를 더한 것).
// - 누른 물체 / 영역 통째로 고르기, 끌어서 쏘기, 탄 속도, 탄 등록과 연사, 잡아서 던지기
// - 쏘기 직전에 탄을 무게 중심 축으로 돌려 머리(긴 축의 발사 쪽 끝)가 발사 방향을 보게 놓는다
// - 날아가는 동안 겉면 공기 힘(aero.wgsl)으로 자세가 바뀐다: 무게 중심이 앞이면 안정, 뒤면 뒤집힘
// - 발사 기록: 닿은 재질, 튕겨 나감, 받음각, 뒤집힘, 최고 온도, 날아간 거리
// 관통 계산(충돌 에너지 → 열, 손상, 결합 끊김, 반응 장갑, 성형 작약)은 물리 셰이더(phys.wgsl)에 있다.
use crate::engine::{Engine, Launch, SpawnOpt, F_BROKEN, F_PIN};
use crate::mats::{K_POWDER, K_SOLID};
use bytemuck::{Pod, Zeroable};
use eframe::{egui, wgpu};
use std::collections::HashMap;

// ───────────────────────── GPU 패스 ─────────────────────────
fn e(b: u32, r: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: b, resource: r } }
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct OU { kind: i32, count: u32, group: f32, newg: f32, rect: [f32; 4], c: [f32; 2], cs: [f32; 2], gl: [f32; 8], off: [f32; 2], pad: [f32; 2] }
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct AU { count: u32, subs: f32, kd: f32, kl: f32, kf: f32, vmin: f32, p0: f32, p1: f32 }

/// 발사 직전 자세 맞추기 요청
#[derive(Clone, Copy)]
pub struct Orient { pub kind: i32, pub group: f32, pub new_group: f32, pub rect: [f32; 4], pub c: [f32; 2], pub ang: f32,
    /// kind 3: 함께 묶을 덩어리 번호들 (최대 8개, 0은 빈칸)
    pub groups: [f32; 8],
    /// 돌린 뒤 옮길 만큼 (다른 물체에 파묻히지 않게)
    pub off: [f32; 2] }

/// 시험 AERO_PHYS=1: 실제 크기 공기 힘 (aero.wgsl p0 1). AERO_CN = 면 수직 힘 계수 배수(1)
pub fn aero_phys() -> bool { static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("AERO_PHYS").map(|v| v != "0").unwrap_or(false)) }
fn aero_lin() -> f32 { std::env::var("AERO_LIN").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0) }
fn aero_cn() -> f32 { std::env::var("AERO_CN").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0) }
/// 공기 힘 계수 (세부 단계 하나 기준, 속도 단위는 칸/세부 단계)
pub const KD: f32 = 0.004;
pub const KL: f32 = 0.06;
pub const KF: f32 = 0.0004;

pub struct ShootGpu {
    p_orient: wgpu::ComputePipeline, g_orient: wgpu::BindGroup, ou: wgpu::Buffer, g_unpin: wgpu::BindGroup, ou2: wgpu::Buffer, g_pin: wgpu::BindGroup, ou3: wgpu::Buffer,
    p_aero: wgpu::ComputePipeline, g_aero: wgpu::BindGroup, au: wgpu::Buffer,
    pub orient: Option<Orient>,
    /// 붓 획이 끝나 고정을 풀어야 할 덩어리들 (그리는 동안 걸어 둔 고정). 일시정지 중에도 쌓아 두고, 다음 단계 시작에 한꺼번에 푼다.
    /// 발사 도구는 이 덩어리들을 고정된 것으로 보지 않는다.
    pub released: Vec<f32>,
    /// 핀 도구 Ctrl+Shift+클릭: 덩어리 통째로 고정(true)·고정 풀기(false). 일시정지 중에도 도구처럼 바로 먹는다
    pub pin_ops: Vec<(f32, bool)>,
    /// 공기 힘 배율 (0이면 끔)
    pub aero: f32,
}

impl ShootGpu {
    pub fn new(d: &wgpu::Device, consts: &str, mat: &wgpu::Buffer, st: &wgpu::Buffer, grid: &wgpu::Buffer, air: &wgpu::TextureView, lin: &wgpu::Sampler) -> Self {
        let module = |name: &str, src: &str| d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(name), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{src}").into()) });
        let cp = |m: &wgpu::ShaderModule, label: &str| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(label), layout: None, module: m, entry_point: Some("main"), compilation_options: Default::default(), cache: None });
        let m_or = module("orient", include_str!("shaders/orient.wgsl"));
        let m_ae = module("aero", include_str!("shaders/aero.wgsl"));
        let p_orient = cp(&m_or, "orient");
        let p_aero = cp(&m_ae, "aero");
        let uu = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
        let ou = d.create_buffer(&wgpu::BufferDescriptor { label: Some("orient_u"), size: std::mem::size_of::<OU>() as u64, usage: uu, mapped_at_creation: false });
        let ou2 = d.create_buffer(&wgpu::BufferDescriptor { label: Some("unpin_u"), size: std::mem::size_of::<OU>() as u64, usage: uu, mapped_at_creation: false });
        let ou3 = d.create_buffer(&wgpu::BufferDescriptor { label: Some("pin_u"), size: std::mem::size_of::<OU>() as u64, usage: uu, mapped_at_creation: false });
        let au = d.create_buffer(&wgpu::BufferDescriptor { label: Some("aero_u"), size: std::mem::size_of::<AU>() as u64, usage: uu, mapped_at_creation: false });
        let g_orient = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("orient"), layout: &p_orient.get_bind_group_layout(0), entries: &[
            e(0, mat.as_entire_binding()), e(1, st.as_entire_binding()), e(2, ou.as_entire_binding()),
        ] });
        let g_unpin = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("unpin"), layout: &p_orient.get_bind_group_layout(0), entries: &[
            e(0, mat.as_entire_binding()), e(1, st.as_entire_binding()), e(2, ou2.as_entire_binding()),
        ] });
        let g_pin = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("pin_group"), layout: &p_orient.get_bind_group_layout(0), entries: &[
            e(0, mat.as_entire_binding()), e(1, st.as_entire_binding()), e(2, ou3.as_entire_binding()),
        ] });
        let g_aero = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("aero"), layout: &p_aero.get_bind_group_layout(0), entries: &[
            e(0, mat.as_entire_binding()), e(1, st.as_entire_binding()), e(2, grid.as_entire_binding()),
            e(3, wgpu::BindingResource::TextureView(air)), e(4, wgpu::BindingResource::Sampler(lin)), e(5, au.as_entire_binding()),
        ] });
        Self { p_orient, g_orient, ou, g_unpin, ou2, g_pin, ou3, p_aero, g_aero, au, orient: None, released: Vec::new(), pin_ops: Vec::new(), aero: 1.0 }
    }

    /// 프레임 시작(세부 단계 전)에 A 버퍼에 직접 쓴다. run이 아니면 공기 힘은 건너뛴다.
    /// dt는 세부 단계 하나의 시간 간격 (1 = 보통, 슬로모션이면 작다). 공기 힘 충격량은 이번 프레임에 흐른 시간(subs*dt)에 비례한다.
    pub fn encode(&mut self, q: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, nv: u32, subs: u32, run: bool, dt: f32) {
        let wg = nv.div_ceil(128);
        if !self.released.is_empty() {
            // 한 프레임에 8개씩 (남으면 다음 프레임)
            let n = self.released.len().min(8);
            let mut gl = [0.0f32; 8]; for (k, g) in self.released.drain(..n).enumerate() { gl[k] = g; }
            let u = OU { kind: 4, count: nv, gl, ..Default::default() };
            q.write_buffer(&self.ou2, 0, bytemuck::bytes_of(&u));
            let mut cp = enc.begin_compute_pass(&Default::default());
            cp.set_pipeline(&self.p_orient); cp.set_bind_group(0, &self.g_unpin, &[]); cp.dispatch_workgroups(wg, 1, 1);
        }
        if !self.pin_ops.is_empty() {
            // 같은 종류(고정/풀기)끼리 한 프레임에 8개씩 (남으면 다음 프레임)
            let pin = self.pin_ops[0].1;
            let n = self.pin_ops.iter().take(8).take_while(|o| o.1 == pin).count();
            let mut gl = [0.0f32; 8]; for (k, (g, _)) in self.pin_ops.drain(..n).enumerate() { gl[k] = g; }
            let u = OU { kind: if pin { 5 } else { 6 }, count: nv, gl, ..Default::default() };
            q.write_buffer(&self.ou3, 0, bytemuck::bytes_of(&u));
            let mut cp = enc.begin_compute_pass(&Default::default());
            cp.set_pipeline(&self.p_orient); cp.set_bind_group(0, &self.g_pin, &[]); cp.dispatch_workgroups(wg, 1, 1);
        }
        if let Some(o) = self.orient.take() {
            let u = OU { kind: o.kind, count: nv, group: o.group, newg: o.new_group, rect: o.rect, c: o.c, cs: [o.ang.cos(), o.ang.sin()], gl: o.groups, off: o.off, pad: [0.0; 2] };
            q.write_buffer(&self.ou, 0, bytemuck::bytes_of(&u));
            let mut cp = enc.begin_compute_pass(&Default::default());
            cp.set_pipeline(&self.p_orient); cp.set_bind_group(0, &self.g_orient, &[]); cp.dispatch_workgroups(wg, 1, 1);
        }
        if run && self.aero > 0.0 {
            let k = self.aero;
            let dt = if dt > 0.0 && dt < 1.0 { dt } else { 1.0 };
            // AERO_PHYS=1: 실제 크기 공기 힘. 예전 계수는 실제(½ρ_air·v²·면, 칸 단위 6e-4·v²/밀도)의 항력 6.7배·양력 100배라 고른 막대까지 0.15초 만에 정렬했다.
            // 항력은 phys.wgsl(AIR_DIR, 바람 쪽 면 투영)이 맡고, 여기선 뉴턴 충돌 흐름의 면 수직 힘 중 진행에 수직인 몫(양력)만: −k·cn²·(n − cn·û), k = 6e-4 × AERO_CN(1)
            let u = if aero_phys() { AU { count: nv, subs: subs as f32 * dt, kd: 0.0, kl: 6e-4 * aero_cn() * k, kf: 0.0, vmin: 0.02, p0: 1.0, p1: aero_lin(), ..Default::default() } }
                else { AU { count: nv, subs: subs as f32 * dt, kd: KD * k, kl: KL * k, kf: KF * k, vmin: 0.02, ..Default::default() } };
            q.write_buffer(&self.au, 0, bytemuck::bytes_of(&u));
            let mut cp = enc.begin_compute_pass(&Default::default());
            cp.set_pipeline(&self.p_aero); cp.set_bind_group(0, &self.g_aero, &[]); cp.dispatch_workgroups(wg, 1, 1);
        }
    }
}

// ───────────────────────── 읽어 온 상태 도우미 ─────────────────────────
pub(crate) fn rmat(e: &Engine, s: usize) -> usize { e.rb.data[s * 8 + 1][0].round() as usize }
pub(crate) fn rpos(e: &Engine, s: usize) -> [f32; 2] { let p = e.rb.data[s * 8]; [p[0], p[1]] }
pub(crate) fn rvel(e: &Engine, s: usize) -> [f32; 2] { let p = e.rb.data[s * 8]; [p[2], p[3]] }
pub(crate) fn rgroup(e: &Engine, s: usize) -> f32 { e.rb.data[s * 8 + 2][0] }
pub(crate) fn rflags(e: &Engine, s: usize) -> i32 { e.rb.data[s * 8 + 2][1] as i32 }
pub(crate) fn dens(e: &Engine, t: usize) -> f32 { e.db.table[(t * e.db.mtw) * 4 + 1] }
pub(crate) fn fixed_mat(e: &Engine, t: usize) -> bool { e.db.mats[t].pin || e.db.table[(t * e.db.mtw + 7) * 4 + 1] > 0.5 }
pub(crate) fn infinite(e: &Engine, t: usize) -> bool { e.db.table[(t * e.db.mtw) * 4 + 2] > 1e5 }

/// 덩어리 모양: 무게 중심, 긴 축 각도, 길쭉한 정도(긴 축/짧은 축 길이 비)
struct Shape { c: [f32; 2], axis: f32, ratio: f32 }
fn shape_of(e: &Engine, slots: &[usize]) -> Shape {
    let (mut m, mut cx, mut cy) = (0.0f32, 0.0f32, 0.0f32);
    for &s in slots { let w = dens(e, rmat(e, s)).max(0.05); let p = rpos(e, s); m += w; cx += w * p[0]; cy += w * p[1]; }
    cx /= m.max(1e-6); cy /= m.max(1e-6);
    let (mut xx, mut yy, mut xy) = (0.0f32, 0.0f32, 0.0f32);
    // 모양(긴 축)은 질량이 아니라 겉모양으로 본다
    let n = slots.len().max(1) as f32;
    let (gx, gy) = slots.iter().fold((0.0, 0.0), |a, &s| { let p = rpos(e, s); (a.0 + p[0] / n, a.1 + p[1] / n) });
    for &s in slots { let p = rpos(e, s); let (dx, dy) = (p[0] - gx, p[1] - gy); xx += dx * dx; yy += dy * dy; xy += dx * dy; }
    let axis = 0.5 * (2.0 * xy).atan2(xx - yy);
    let tr = (xx + yy) * 0.5; let df = (((xx - yy) * 0.5).powi(2) + xy * xy).sqrt();
    let ratio = ((tr + df) / (tr - df).max(1e-3 * n)).sqrt();
    Shape { c: [cx, cy], axis, ratio }
}
fn wrap(a: f32) -> f32 { let t = std::f32::consts::TAU; let mut a = a % t; if a > std::f32::consts::PI { a -= t; } if a < -std::f32::consts::PI { a += t; } a }

// ───────────────────────── 탄 ─────────────────────────
/// 등록한 탄: 머리가 +x를 보도록 돌려 놓은 모양 (무게 중심 기준 칸 좌표)
#[derive(Clone)]
pub struct Ammo { cells: HashMap<(i32, i32), usize>, rad: i32, pub name: String, pub mass: f32, pub n: usize, round: bool, orig: f32 }

fn make_ammo(e: &Engine, slots: &[usize], c: [f32; 2], nose: f32, round: bool) -> Ammo {
    // 머리 각도만큼 거꾸로 돌린 위치 → 칸에 다시 찍기 (빈칸 없이: 칸마다 가장 가까운 입자)
    let (cs, sn) = ((-nose).cos(), (-nose).sin());
    // 중심을 입자 칸 가운데에 맞춘다 (무게 중심이 칸 모서리 쪽이면 모든 입자가 칸 중심에서 0.7칸 떨어져 하나도 안 찍힌다)
    let c = [c[0].floor() + 0.5, c[1].floor() + 0.5];
    let pts: Vec<([f32; 2], usize)> = slots.iter().map(|&s| { let p = rpos(e, s); let (dx, dy) = (p[0] - c[0], p[1] - c[1]); ([cs * dx - sn * dy, sn * dx + cs * dy], rmat(e, s)) }).collect();
    let mut bucket: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (k, (q, _)) in pts.iter().enumerate() { bucket.entry((q[0].round() as i32, q[1].round() as i32)).or_default().push(k); }
    let mut cells = HashMap::new(); let mut rad = 0;
    let keys: Vec<(i32, i32)> = bucket.keys().copied().collect();
    let mut cand: std::collections::HashSet<(i32, i32)> = Default::default();
    for (x, y) in keys { for dy in -1..=1 { for dx in -1..=1 { cand.insert((x + dx, y + dy)); } } }
    for (x, y) in cand {
        let mut best = (0.62f32, usize::MAX);
        for dy in -1..=1 { for dx in -1..=1 { if let Some(v) = bucket.get(&(x + dx, y + dy)) { for &k in v {
            let d = ((pts[k].0[0] - x as f32).powi(2) + (pts[k].0[1] - y as f32).powi(2)).sqrt(); if d < best.0 { best = (d, k); }
        } } } }
        if best.1 != usize::MAX { cells.insert((x, y), pts[best.1].1); rad = rad.max(x.abs().max(y.abs())); }
    }
    let mut counts: HashMap<usize, usize> = HashMap::new(); let mut mass = 0.0;
    for &t in cells.values() { *counts.entry(t).or_default() += 1; mass += dens(e, t).min(40.0); }
    let mut kinds: Vec<(usize, usize)> = counts.into_iter().collect(); kinds.sort_by(|a, b| b.1.cmp(&a.1));
    let name = if kinds.is_empty() { "빈 탄".to_string() } else if kinds.len() > 1 { format!("복합 탄({})", kinds.iter().take(3).map(|k| e.db.mats[k.0].name.clone()).collect::<Vec<_>>().join("+")) } else { format!("{} 탄", e.db.mats[kinds[0].0].name) };
    Ammo { n: cells.len(), cells, rad: rad + 1, name, mass, round, orig: nose }
}

// ───────────────────────── 발사 기록 ─────────────────────────
#[derive(Clone)]
struct Shot {
    group: f32, name: String, v0: [f32; 2], t0: u64, n0: usize, x0: f32, y0: f32, max_t: f32, ric: Option<i32>, touched: Vec<usize>,
    sp: f32, cx: f32, cy: f32, n: usize, lost: usize, nose: [f32; 2], elong: bool, max_aoa: f32, flipped: bool,
}

// ───────────────────────── UI 상태 ─────────────────────────
#[derive(Clone, Copy, PartialEq)]
#[derive(Debug)]
enum Press { None, Object { slot: usize, group: f32 }, Area, Ammo, Select, Grab { slot: usize, group: f32 }, Seek }

pub struct Shooter {
    /// 탄 속도 1~40
    pub power: f32,
    /// 발사 초속 (m/s). 칸 속도로 바꾸는 건 armor::ms_to_cells
    pub speed_ms: f32,
    /// 예전 '영역 통째로' 모드 (이제 Shift+끌기로 영역을 그린다. 시험 장면용으로 남김)
    pub area_mode: bool,
    /// 누를 때 Shift: 영역 상자 그리기 (main.rs가 매 프레임 넣는다)
    pub shift: bool,
    /// 탄이 나갔음 (main.rs가 손을 뗀 뒤 보고 일시정지로 바꾼다)
    pub fired: bool,
    /// 누른 물체에 맞닿은 다른 덩어리(다른 재질)도 한 탄으로 묶기
    pub with_touching: bool,
    pub fixed_speed: bool,
    pub auto: bool,
    /// 연사 속도 (발/분, 게임 시간 기준: 슬로모션이면 그만큼 느리게 나간다)
    pub rpm: f32,
    next_t: f64,
    /// 쏠 때 머리를 발사 방향으로 돌려 놓기
    pub align: bool,
    pub ammo: Option<Ammo>,
    press: Press,
    down: bool,
    start: [f32; 2], at: [f32; 2],
    lgroup: Option<[f32; 4]>,
    auto_t: u32,
    cell_idx: Vec<i32>,
    shots: Vec<Shot>,
    pub last: Option<String>,
    pub msg: Option<(String, std::time::Instant)>,
    /// 보낸 자세 돌리기(orient) 중 아직 읽어 온 상태에 안 보이는 것 (빠른 GPU는 읽기가 몇 프레임 늦게 도착한다)
    posed: Vec<Posed>,
}

/// 탄을 돌려 놓으라고 보낸 요청: 그 뒤에 시작한 읽기가 오기 전까지는 읽어 온 상태에 같은 변환을 덮어 둔다.
/// 안 그러면 일시정지 중 다시 끌 때 돌리기 전 자세로 각도를 재서, 탄이 날아가는 방향과 90°쯤 어긋나 누운 채 날아갔다.
struct Posed { slots: Vec<usize>, frame: u64, c: [f32; 2], cs: [f32; 2], off: [f32; 2], newg: Option<f32> }
impl Posed {
    /// orient.wgsl과 같은 변환을 읽어 온 상태에 (위치를 돌리고 속도는 0)
    fn apply(&self, e: &mut Engine) {
        let (w, h) = (e.w as f32, e.h as f32);
        for &s in &self.slots {
            if s >= e.rb.n { continue; }
            let q = e.rb.data[s * 8]; let d = [q[0] - self.c[0], q[1] - self.c[1]];
            let np = [(self.c[0] + self.off[0] + self.cs[0] * d[0] - self.cs[1] * d[1]).clamp(0.5, w - 0.5), (self.c[1] + self.off[1] + self.cs[1] * d[0] + self.cs[0] * d[1]).clamp(0.5, h - 0.5)];
            e.rb.data[s * 8] = [np[0], np[1], 0.0, 0.0];
            if let Some(g) = self.newg { e.rb.data[s * 8 + 2][0] = g; }
        }
    }
}

pub fn handles(tool: &str) -> bool { tool == "launch" }

impl Default for Shooter {
    fn default() -> Self {
        Self { power: 40.0, speed_ms: 1500.0, area_mode: false, shift: false, fired: false, with_touching: true, fixed_speed: true, auto: false, rpm: 600.0, next_t: 0.0, align: true, ammo: None, press: Press::None, down: false, start: [0.0; 2], at: [0.0; 2],
            lgroup: None, auto_t: 0, cell_idx: Vec::new(), shots: Vec::new(), last: None, msg: None, posed: Vec::new() }
    }
}

impl Shooter {
    fn flash(&mut self, s: &str) { self.msg = Some((s.to_string(), std::time::Instant::now())); }
    pub fn is_down(&self) -> bool { self.down }
    fn spd_of(&self, _e: &Engine) -> f32 { crate::armor::ms_to_cells(self.speed_ms) }
    pub fn per_sec(e: &Engine, v: f32) -> f32 { v * e.sub_steps as f32 * 60.0 }
    fn speed(&self, e: &Engine, dx: f32, dy: f32) -> f32 {
        let s = self.spd_of(e); if self.fixed_speed { s } else { s.min(s * (dx * dx + dy * dy).sqrt() / 45.0) }
    }

    // 읽어 온 상태로 칸 → 입자 색인 (고체 우선)
    pub fn after_read(&mut self, e: &mut Engine) {
        self.apply_posed(e);
        self.index(e);
        self.track(e);
    }
    /// 아직 안 보이는 자세 돌리기를 읽어 온 상태에 덮는다 (orient.wgsl과 같은 변환). 그 뒤에 시작한 읽기가 왔으면 버린다.
    fn apply_posed(&mut self, e: &mut Engine) {
        let fr = e.rb.frame;
        self.posed.retain(|p| fr <= p.frame);
        for p in &self.posed { p.apply(e); }
    }
    /// 자세 돌리기를 보내면서 읽어 온 상태에도 바로 반영한다
    fn pose(&mut self, e: &mut Engine, slots: &[usize], o: &Orient) {
        let p = Posed { slots: slots.to_vec(), frame: e.frame_no, c: o.c, cs: [o.ang.cos(), o.ang.sin()], off: o.off, newg: if o.kind >= 2 { Some(o.new_group) } else { None } };
        p.apply(e);
        self.posed.push(p);
        self.index(e);
    }
    fn index(&mut self, e: &Engine) {
        let (w, h) = (e.w as usize, e.h as usize);
        self.cell_idx.clear(); self.cell_idx.resize(w * h, -1);
        for s in 0..e.rb.n {
            let t = rmat(e, s); if t == 0 { continue; }
            let p = rpos(e, s); let (x, y) = (p[0] as usize, p[1] as usize); if x >= w || y >= h { continue; }
            let i = y * w + x; let o = self.cell_idx[i];
            if o < 0 || (e.db.mats[t].kind == K_SOLID && e.db.mats[rmat(e, o as usize)].kind != K_SOLID) { self.cell_idx[i] = s as i32; }
        }
    }
    fn at_cell(&self, e: &Engine, x: i32, y: i32) -> Option<usize> {
        if x < 0 || y < 0 || x >= e.w as i32 || y >= e.h as i32 { return None; }
        let v = *self.cell_idx.get((y * e.w as i32 + x) as usize)?; if v < 0 { None } else { Some(v as usize) }
    }
    fn find_solid(&self, e: &Engine, x: f32, y: f32, rad: i32) -> Option<usize> {
        let (cx, cy) = (x as i32, y as i32);
        for r in 0..=rad { for dy in -r..=r { for dx in -r..=r {
            if let Some(s) = self.at_cell(e, cx + dx, cy + dy) { let t = rmat(e, s); if e.db.mats[t].kind == K_SOLID && !fixed_mat(e, t) && rgroup(e, s) > 0.5 { return Some(s); } }
        } } }
        None
    }
    /// 누른 자리 근처의 아무 입자 (고체가 아닌 것 포함)
    fn anything_near(&self, e: &Engine, x: f32, y: f32) -> Option<usize> {
        let (cx, cy) = (x as i32, y as i32);
        for r in 0..=2 { for dy in -r..=r { for dx in -r..=r { if let Some(s) = self.at_cell(e, cx + dx, cy + dy) { return Some(s); } } } }
        None
    }
    /// 눌렀는데 탄으로 못 잡은 이유
    fn why_not(&self, e: &Engine, x: f32, y: f32) -> String {
        let Some(s) = self.anything_near(e, x, y) else {
            return "여기엔 쏠 물체가 없어요. 그린 고체 위를 눌러서 날릴 방향으로 끌었다 놓으세요. 한 번 쏜 모양은 탄으로 등록돼서 빈 곳에서도 쏠 수 있어요.".into();
        };
        let t = rmat(e, s); let m = &e.db.mats[t];
        if fixed_mat(e, t) || infinite(e, t) { return format!("{}은(는) 움직이지 않는 재질이라 쏠 수 없어요.", m.name); }
        if m.kind == K_POWDER { return format!("{}은(는) 가루라 한 덩어리가 아니에요. 발사 설정에서 '영역 통째로'로 상자를 그려 묶어 쏘세요.", m.name); }
        if m.kind != K_SOLID { return format!("{}은(는) 고체가 아니라 탄으로 쏠 수 없어요.", m.name); }
        format!("{}이(가) 아직 덩어리로 묶이지 않았어요. 잠깐 뒤에 다시 눌러 보세요.", m.name)
    }
    /// 덩어리가 고정돼 있는지 (붓 획 동안 걸어 둔 고정이 아직 안 풀린 것은 고정으로 보지 않는다)
    fn pinned(e: &Engine, g: f32, slots: &[usize]) -> bool {
        !e.shoot.released.iter().any(|r| (r - g).abs() < 0.5) && slots.iter().any(|&s| rflags(e, s) & F_PIN != 0)
    }
    fn group_slots(e: &Engine, g: f32) -> Vec<usize> { (0..e.rb.n).filter(|&s| rmat(e, s) != 0 && (rgroup(e, s) - g).abs() < 0.5).collect() }
    fn rect_slots(e: &Engine, r: [f32; 4]) -> Vec<usize> {
        (0..e.rb.n).filter(|&s| { let t = rmat(e, s); if t == 0 { return false; } let p = rpos(e, s); let k = e.db.mats[t].kind;
            p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3] && (k == K_SOLID || k == K_POWDER) && !fixed_mat(e, t) && !infinite(e, t) }).collect()
    }

    /// 마우스: at은 시뮬레이션 좌표, down은 이 도구로 누르고 있는지
    pub fn pointer(&mut self, e: &mut Engine, at: Option<(f32, f32)>, down: bool, tool: &str) {
        if let Some((x, y)) = at { self.at = [x, y]; }
        let [x, y] = self.at;
        if down && !self.down { self.down = true; self.start = [x, y]; self.auto_t = 0; self.press(e, tool, x, y); }
        else if down { self.hold(e); }
        else if self.down { self.down = false; self.release(e); }
    }

    fn press(&mut self, e: &mut Engine, tool: &str, x: f32, y: f32) {
        self.press = Press::None;
        if tool == "grab" {
            if let Some(s) = self.find_solid(e, x, y, 3) {
                let g = rgroup(e, s);
                if Self::pinned(e, g, &Self::group_slots(e, g)) { self.flash("고정된 덩어리는 잡을 수 없어요. 핀 뽑기로 먼저 풀어 주세요."); }
                else { self.press = Press::Grab { slot: s, group: g }; e.op.grab_idx = s as i32; e.op.grab_group = g; e.op.grab_t = [x, y]; }
            }
            return;
        }
        // 지정한 영역 상자는 새로 그리거나 지울 때까지 남는다. 상자 근처(3칸)를 누르면 그 영역 쏘기 (Shift 상관없이)
        if let Some(r) = self.lgroup && x >= r[0] - 3.0 && x <= r[2] + 3.0 && y >= r[1] - 3.0 && y <= r[3] + 3.0 { self.press = Press::Area; return; }
        // Shift+끌기: 새 영역 상자 (그냥 좌클릭은 누른 물체 하나)
        if self.shift || self.area_mode { self.press = Press::Select; return; }
        if let Some(s) = self.find_solid(e, x, y, 2) { self.press = Press::Object { slot: s, group: rgroup(e, s) }; }
        else if self.ammo.is_some() && self.anything_near(e, x, y).is_none() { self.press = Press::Ammo; }
        // 방금 그린 물체는 화면 정보에 아직 안 들어왔을 수 있다: 누르고 있는 동안 계속 찾는다
        else { self.press = Press::Seek; }
    }

    fn hold(&mut self, e: &mut Engine) {
        let [x, y] = self.at;
        if self.press == Press::Seek { if let Some(s) = self.find_solid(e, self.start[0], self.start[1], 2) { self.press = Press::Object { slot: s, group: rgroup(e, s) }; } }
        match self.press {
            // 잡기는 프레임마다 다시 넣어 준다 (UI가 프레임 시작에 op를 비운다)
            Press::Grab { slot, group } => { e.op.grab_idx = slot as i32; e.op.grab_t = [x, y]; e.op.grab_group = group; }
            Press::Ammo if self.auto => {
                let (dx, dy) = (x - self.start[0], y - self.start[1]);
                if (dx * dx + dy * dy).sqrt() > 3.0 {
                    // 게임 시간으로 간격을 잰다. 한 화면 프레임에 여러 발이 몰리면 먼저 나갔어야 할 탄을 그만큼 앞에 놓는다
                    let period = 60.0 / self.rpm.max(1.0) as f64;
                    if self.auto_t == 0 { self.fire_ammo(e, self.start, dx, dy); self.next_t = e.sim_t + period; self.auto_t = 1; }
                    else {
                        let l = (dx * dx + dy * dy).sqrt().max(1e-6);
                        let cells_per_s = self.speed(e, dx, dy) as f64 / (crate::engine::FRAME_S as f64 / e.db.sub.max(1) as f64);
                        let mut k = 0;
                        while e.sim_t >= self.next_t && k < 6 {
                            let lead = ((e.sim_t - self.next_t) * cells_per_s) as f32;
                            if lead < (e.w + e.h) as f32 { self.fire_ammo(e, [self.start[0] + dx / l * lead, self.start[1] + dy / l * lead], dx, dy); }
                            self.next_t += period; k += 1;
                        }
                        if e.sim_t >= self.next_t { self.next_t = e.sim_t + period; }
                    }
                }
            }
            _ => {}
        }
    }

    fn release(&mut self, e: &mut Engine) {
        let [x, y] = self.at; let [sx, sy] = self.start; let (dx, dy) = (x - sx, y - sy);
        let far = (dx * dx + dy * dy).sqrt() >= 2.0;
        match self.press {
            // 상자 밖을 그냥 누르기만 했으면 지정해 둔 상자를 지우지 않는다
            // Shift+클릭(끌지 않음): 상자 지우기
            Press::Select if !far => { if self.lgroup.take().is_some() { self.flash("영역 상자를 지웠어요."); } else { self.flash("Shift를 누른 채 끌어서 상자를 그리면 안의 고체를 한 탄으로 묶어요."); } }
            Press::Select => {
                let r = [sx.min(x).max(0.0), sy.min(y).max(0.0), sx.max(x).min(e.w as f32), sy.max(y).min(e.h as f32)];
                let n = Self::rect_slots(e, r).len();
                // 방금 그린 것은 화면 정보에 아직 없을 수 있으니 비어 보여도 상자는 남긴다 (쏠 때 다시 센다)
                self.lgroup = Some(r);
                if n == 0 { self.flash("상자 안에 아직 날릴 고체나 가루가 안 보여요(벽, 장치는 빠져요). 방금 그렸으면 상자 안을 눌러 끌어 보세요."); }
                else { self.flash(&format!("입자 {n}개를 묶었어요. 상자 안을 눌러 날릴 방향으로 끌었다 놓으세요. 상자는 새로 그리거나 Shift+클릭으로 지울 때까지 남아요.")); }
            }
            Press::Area if far => {
                if let Some(r) = self.lgroup {
                    if !Self::rect_slots(e, r).is_empty() { self.launch_area(e, r, dx, dy); }
                    // 상자 안을 이미 쐈으면 같은 모양(등록한 탄)을 그 자리에서 새로 만들어 쏜다: 다시 지정할 필요 없이 이어서 쏘기
                    else if self.ammo.is_some() { self.fire_ammo(e, self.start, dx, dy); }
                    else { self.flash("상자 안에 날릴 고체가 없어요."); }
                }
            }
            Press::Object { slot, group } if far => { self.launch_object(e, slot, group, dx, dy); }
            Press::Ammo if far && !self.auto => { self.fire_ammo(e, self.start, dx, dy); }
            Press::Area | Press::Object { .. } | Press::Ammo if !far && !self.auto => { self.flash("누른 채로 날릴 방향으로 끌었다가 놓으세요."); }
            Press::Seek => {
                if let Some(s) = self.find_solid(e, sx, sy, 2) { if far { self.launch_object(e, s, rgroup(e, s), dx, dy); } else { self.flash("누른 채로 날릴 방향으로 끌었다가 놓으세요."); } }
                else { let m = self.why_not(e, sx, sy); self.flash(&m); }
            }
            _ => {}
        }
        self.press = Press::None;
    }

    /// 발사 직전 자세: 길쭉하면 긴 축의 발사 쪽 끝을 머리로 삼아 발사 방향으로 돌린다
    fn plan(&self, sh: &Shape, dir: f32) -> (f32, f32, bool) {
        let round = sh.ratio < 1.25;
        let mut nose = sh.axis; if wrap(nose - dir).abs() > std::f32::consts::FRAC_PI_2 { nose = wrap(nose + std::f32::consts::PI); }
        if round { return (0.0, 0.0, true); }
        let turn = if self.align { wrap(dir - nose) } else { 0.0 };
        (nose, turn, false)
    }

    /// 돌린 모양이 바닥·벽·다른 물체에 파묻히면 발사 쪽이나 위로 조금씩 옮겨 빈자리를 찾는다
    /// 빈자리를 못 찾으면 None: 그때는 돌리지 않고 지금 자세 그대로 쏜다 (긴 전선처럼 돌리면 바닥·벽에 파묻히는 경우)
    fn clear_offset(&self, e: &Engine, slots: &[usize], c: [f32; 2], turn: f32, dir: f32) -> Option<[f32; 2]> {
        if turn.abs() < 0.01 { return Some([0.0; 2]); }
        let own: std::collections::HashSet<usize> = slots.iter().copied().collect();
        let (cs, sn) = (turn.cos(), turn.sin());
        let pts: Vec<[f32; 2]> = slots.iter().map(|&s| { let p = rpos(e, s); let (dx, dy) = (p[0] - c[0], p[1] - c[1]); [c[0] + cs * dx - sn * dy, c[1] + sn * dx + cs * dy] }).collect();
        let hit = |o: [f32; 2]| pts.iter().any(|p| {
            let (x, y) = (p[0] + o[0], p[1] + o[1]);
            if x < 0.5 || y < 0.5 || x > e.w as f32 - 0.5 || y > e.h as f32 - 0.5 { return true; }
            self.at_cell(e, x as i32, y as i32).is_some_and(|s2| !own.contains(&s2) && e.db.mats[rmat(e, s2)].kind <= crate::mats::K_LIQUID)
        });
        let (ux, uy) = (dir.cos(), dir.sin());
        let up = { let (a, b) = (ux * 0.5, uy * 0.5 - 0.87); let l = (a * a + b * b).sqrt().max(1e-6); (a / l, b / l) };
        for k in 0..=60 {
            let r = k as f32 * 0.5;
            for (a, b) in [(0.0, -1.0), up, (ux, uy)] { let o = [a * r, b * r]; if !hit(o) { return Some(o); } }
        }
        None
    }

    /// 덩어리에 맞닿은(1.5칸 안) 다른 고정 덩어리들. 움직이지 않는 재질은 뺀다
    fn pinned_neighbors(&self, e: &Engine, slots: &[usize], g: f32) -> Vec<f32> {
        let mut out: Vec<f32> = Vec::new();
        for &s in slots {
            let p = rpos(e, s); let (cx, cy) = (p[0] as i32, p[1] as i32);
            for dy in -1..=1 { for dx in -1..=1 {
                let Some(o) = self.at_cell(e, cx + dx, cy + dy) else { continue };
                let og = rgroup(e, o); if og < 0.5 || (og - g).abs() < 0.5 || out.iter().any(|x| (x - og).abs() < 0.5) { continue; }
                let t = rmat(e, o); if rflags(e, o) & F_PIN == 0 || fixed_mat(e, t) || infinite(e, t) || e.db.mats[t].kind != K_SOLID { continue; }
                let q = rpos(e, o); if (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2) > 2.3 { continue; }
                out.push(og);
            } }
        }
        out
    }

    /// 누른 덩어리와 맞닿아 이어진 덩어리들 (재질이 달라 따로 묶인 피갑·심·작약 등). 고정된 것, 벽, 무한 재질은 뺀다.
    fn touching_groups(&self, e: &Engine, g: f32) -> Vec<f32> {
        const MAXG: usize = 8; const MAXN: usize = 8000;
        let mut by: HashMap<i64, Vec<usize>> = HashMap::new();
        for s in 0..e.rb.n { let t = rmat(e, s); if t == 0 { continue; } let gg = rgroup(e, s); if gg > 0.5 { by.entry(gg.round() as i64).or_default().push(s); } }
        let rel = &e.shoot.released;
        let ok = |gk: i64, by: &HashMap<i64, Vec<usize>>| by.get(&gk).is_some_and(|v| v.iter().all(|&s| { let t = rmat(e, s); (rflags(e, s) & F_PIN == 0 || rel.iter().any(|r| (r - gk as f32).abs() < 0.5)) && e.db.mats[t].kind == K_SOLID && !fixed_mat(e, t) && !infinite(e, t) }));
        let mut out = vec![g.round() as i64]; let mut total = by.get(&out[0]).map_or(0, |v| v.len()); let mut k = 0;
        while k < out.len() && out.len() < MAXG {
            let cur = out[k]; k += 1;
            let Some(sl) = by.get(&cur) else { continue };
            let mut found: Vec<i64> = Vec::new();
            for &s in sl {
                let p = rpos(e, s); let (cx, cy) = (p[0] as i32, p[1] as i32);
                for dy in -1..=1 { for dx in -1..=1 {
                    let Some(o) = self.at_cell(e, cx + dx, cy + dy) else { continue };
                    let og = rgroup(e, o); if og < 0.5 { continue; }
                    let ok_ = og.round() as i64; if out.contains(&ok_) || found.contains(&ok_) { continue; }
                    let q = rpos(e, o); if (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2) > 2.3 { continue; }
                    found.push(ok_);
                } }
            }
            for f in found { if out.len() >= MAXG || !ok(f, &by) { continue; } let n = by[&f].len(); if total + n > MAXN { continue; } total += n; out.push(f); }
        }
        out.into_iter().map(|x| x as f32).collect()
    }

    fn launch_object(&mut self, e: &mut Engine, slot: usize, g: f32, dx: f32, dy: f32) {
        if self.with_touching {
            let gs = self.touching_groups(e, g);
            if gs.len() > 1 { return self.launch_groups(e, &gs, dx, dy); }
        }
        let slots = Self::group_slots(e, g);
        if slots.is_empty() { return; }
        let _ = slot;
        // 고정된 물체(장면의 과녁, 고정 그리기, 핀)도 발사 도구로 눌러 끌었으면 쏘겠다는 뜻: 고정을 풀고 쏜다 (발사 패스가 고정 표시를 지운다)
        let was_pinned = Self::pinned(e, g, &slots);
        if was_pinned {
            e.shoot.released.push(g);
            // 구조물에 박혀 있던 물체: 맞닿아 고정된 이웃(다리 상판, 전극 등)이 그대로면 그 자리에서 막혀 1~2칸밖에 못 간다.
            // 뽑아내는 것이니 맞닿은 고정 이웃의 고정도 함께 푼다 (같이 날리지는 않고 밀려나게). 벽 같은 움직이지 않는 재질은 그대로.
            for ng in self.pinned_neighbors(e, &slots, g) { if !e.shoot.released.iter().any(|r| (r - ng).abs() < 0.5) { e.shoot.released.push(ng); } }
        }
        let sp = self.speed(e, dx, dy); if sp < 0.005 { return; }
        let l = (dx * dx + dy * dy).sqrt().max(1e-6); let v = [dx / l * sp, dy / l * sp]; let dir = dy.atan2(dx);
        let sh = shape_of(e, &slots);
        let (nose, turn, round) = self.plan(&sh, dir);
        self.ammo = Some(make_ammo(e, &slots, sh.c, nose, round));
        if turn.abs() > 0.01 && let Some(off) = self.clear_offset(e, &slots, sh.c, turn, dir) { let o = Orient { kind: 1, group: g, new_group: 0.0, rect: [0.0; 4], c: sh.c, ang: turn, groups: [0.0; 8], off }; self.pose(e, &slots, &o); e.shoot.orient = Some(o); }
        e.launch = Some(Launch { kind: 1, rect: [0.0; 4], group: g, new_group: 0.0, vel: v });
        let name = format!("{} (입자 {}개)", self.ammo.as_ref().unwrap().name, slots.len());
        self.start_shot(e, g, name, v, !round);
        if was_pinned { self.flash("고정돼 있던 물체라 고정을 풀고 쐈어요."); }
    }

    fn launch_area(&mut self, e: &mut Engine, r: [f32; 4], dx: f32, dy: f32) {
        let slots = Self::rect_slots(e, r);
        if slots.is_empty() { self.flash("상자 안에 날릴 고체가 없어요."); return; }
        let sp = self.speed(e, dx, dy); if sp < 0.005 { return; }
        let l = (dx * dx + dy * dy).sqrt().max(1e-6); let v = [dx / l * sp, dy / l * sp]; let dir = dy.atan2(dx);
        let sh = shape_of(e, &slots);
        let (nose, turn, round) = self.plan(&sh, dir);
        self.ammo = Some(make_ammo(e, &slots, sh.c, nose, round));
        let ng = e.new_group();
        // 상자 안을 새 덩어리로 묶고(용접) 돌린 뒤, 그 덩어리 번호로 쏜다
        let (off, turn) = match self.clear_offset(e, &slots, sh.c, turn, dir) { Some(o) => (o, turn), None => ([0.0; 2], 0.0) };
        let o = Orient { kind: 2, group: 0.0, new_group: ng, rect: r, c: sh.c, ang: turn, groups: [0.0; 8], off }; self.pose(e, &slots, &o); e.shoot.orient = Some(o);
        // 상자를 돌려 놓은 탄에 맞춘다: 일시정지 중 상자 안을 다시 끌면 같은 탄을 새 각도로 다시 겨눈다
        let (mut b0, mut b1) = ([f32::MAX; 2], [f32::MIN; 2]);
        for &s in &slots { let p = rpos(e, s); b0 = [b0[0].min(p[0]), b0[1].min(p[1])]; b1 = [b1[0].max(p[0]), b1[1].max(p[1])]; }
        self.lgroup = Some([(b0[0] - 1.0).max(0.0), (b0[1] - 1.0).max(0.0), (b1[0] + 1.0).min(e.w as f32), (b1[1] + 1.0).min(e.h as f32)]);
        e.launch = Some(Launch { kind: 1, rect: [0.0; 4], group: ng, new_group: 0.0, vel: v });
        let name = format!("{} (입자 {}개)", self.ammo.as_ref().unwrap().name, slots.len());
        self.start_shot(e, ng, name, v, !round);
    }

    /// 맞닿은 여러 덩어리를 새 덩어리 하나로 묶어(용접) 한 탄으로 쏜다. 재질은 입자마다 그대로라 관통 계산도 재질별로 따로 된다.
    fn launch_groups(&mut self, e: &mut Engine, gs: &[f32], dx: f32, dy: f32) {
        let slots: Vec<usize> = (0..e.rb.n).filter(|&s| rmat(e, s) != 0 && gs.iter().any(|&g| (rgroup(e, s) - g).abs() < 0.5)).collect();
        if slots.is_empty() { return; }
        let sp = self.speed(e, dx, dy); if sp < 0.005 { return; }
        let l = (dx * dx + dy * dy).sqrt().max(1e-6); let v = [dx / l * sp, dy / l * sp]; let dir = dy.atan2(dx);
        let sh = shape_of(e, &slots);
        let (nose, turn, round) = self.plan(&sh, dir);
        self.ammo = Some(make_ammo(e, &slots, sh.c, nose, round));
        let ng = e.new_group();
        let mut gl = [0.0f32; 8]; for (k, g) in gs.iter().take(8).enumerate() { gl[k] = *g; }
        let (off, turn) = match self.clear_offset(e, &slots, sh.c, turn, dir) { Some(o) => (o, turn), None => ([0.0; 2], 0.0) };
        let o = Orient { kind: 3, group: 0.0, new_group: ng, rect: [0.0; 4], c: sh.c, ang: turn, groups: gl, off }; self.pose(e, &slots, &o); e.shoot.orient = Some(o);
        e.launch = Some(Launch { kind: 1, rect: [0.0; 4], group: ng, new_group: 0.0, vel: v });
        let name = format!("{} (입자 {}개)", self.ammo.as_ref().unwrap().name, slots.len());
        self.start_shot(e, ng, name, v, !round);
    }

    /// 등록한 탄을 누른 자리에 새로 만들어 쏜다 (머리가 발사 방향)
    fn fire_ammo(&mut self, e: &mut Engine, at: [f32; 2], dx: f32, dy: f32) {
        let Some(a) = self.ammo.clone() else { return };
        let sp = self.speed(e, dx, dy); if sp < 0.005 { return; }
        let l = (dx * dx + dy * dy).sqrt().max(1e-6); let v = [dx / l * sp, dy / l * sp];
        let th = if a.round { 0.0 } else if self.align { dy.atan2(dx) } else { a.orig };
        let (cs, sn) = (th.cos(), th.sin());
        let g = e.new_group(); let mut n = 0;
        let (cx, cy) = (at[0].floor(), at[1].floor());
        for oy in -a.rad..=a.rad { for ox in -a.rad..=a.rad {
            // 화면 칸 → 탄 모양 칸 (거꾸로 돌리기)
            let (fx, fy) = (ox as f32, oy as f32);
            let (qx, qy) = (cs * fx + sn * fy, -sn * fx + cs * fy);
            let Some(&t) = a.cells.get(&(qx.round() as i32, qy.round() as i32)) else { continue };
            let (X, Y) = (cx as i32 + ox, cy as i32 + oy);
            if X < 0 || Y < 0 || X >= e.w as i32 || Y >= e.h as i32 { continue; }
            let i = (Y * e.w as i32 + X) as usize;
            if self.cell_idx.get(i).is_some_and(|&v| v != -1) { continue; }
            if e.spawn(X as f32 + 0.5, Y as f32 + 0.5, t, SpawnOpt { group: g, vx: v[0], vy: v[1], ..Default::default() }).is_some() { n += 1; if let Some(c) = self.cell_idx.get_mut(i) { *c = -2; } }
        } }
        if n > 0 { self.start_shot(e, g, format!("{} (입자 {n}개)", a.name), v, !a.round); }
    }

    // ───────── 기록
    fn start_shot(&mut self, e: &Engine, group: f32, name: String, v0: [f32; 2], elong: bool) {
        self.fired = true;
        let sp = (v0[0] * v0[0] + v0[1] * v0[1]).sqrt();
        self.shots.insert(0, Shot { group, name, v0, t0: e.frame_no, n0: 0, x0: 0.0, y0: 0.0, max_t: 0.0, ric: None, touched: Vec::new(), sp, cx: 0.0, cy: 0.0, n: 0, lost: 0,
            nose: [v0[0] / sp.max(1e-6), v0[1] / sp.max(1e-6)], elong, max_aoa: 0.0, flipped: false });
        self.shots.truncate(4);
        crate::armor::shot_start(e, group, v0);
    }
    fn track(&mut self, e: &Engine) {
        let vmax = e.phys.vmax;
        let mut k = self.shots.len();
        while k > 0 {
            k -= 1;
            let sh = &mut self.shots[k];
            if e.rb.frame < sh.t0 + 2 { continue; }
            let sp0 = (sh.v0[0].powi(2) + sh.v0[1].powi(2)).sqrt().max(1e-6);
            let (ux, uy) = (sh.v0[0] / sp0, sh.v0[1] / sp0);
            let slots: Vec<usize> = (0..e.rb.n).filter(|&s| rmat(e, s) != 0 && (rgroup(e, s) - sh.group).abs() < 0.5).collect();
            let n = slots.len();
            if sh.n0 == 0 { if n == 0 { if e.rb.frame > sh.t0 + 30 { self.shots.remove(k); } continue; } sh.n0 = n; let c = slots.iter().fold((0.0, 0.0), |a, &s| { let p = rpos(e, s); (a.0 + p[0], a.1 + p[1]) }); sh.x0 = c.0 / n as f32; sh.y0 = c.1 / n as f32; }
            if n > 0 {
                let (mut cx, mut cy, mut vx, mut vy, mut broken, mut front, mut fbest) = (0.0, 0.0, 0.0, 0.0, 0, usize::MAX, -1e9f32);
                for &s in &slots {
                    let p = rpos(e, s); let v = rvel(e, s); cx += p[0]; cy += p[1]; vx += v[0]; vy += v[1];
                    sh.max_t = sh.max_t.max(e.rb.data[s * 8 + 1][1]);
                    if rflags(e, s) & F_BROKEN != 0 { broken += 1; }
                    let pr = p[0] * ux + p[1] * uy; if pr > fbest { fbest = pr; front = s; }
                }
                let nf = n as f32; cx /= nf; cy /= nf; vx /= nf; vy /= nf;
                let sp = (vx * vx + vy * vy).sqrt();
                sh.sp = sp; sh.cx = cx; sh.cy = cy; sh.n = n; sh.lost = broken;
                let ang = ((vx * ux + vy * uy) / sp.max(1e-6)).clamp(-1.0, 1.0).acos().to_degrees();
                if ang > 55.0 && sp > 0.25 * sp0 && sh.ric.is_none() { sh.ric = Some(ang.round() as i32); }
                crate::armor::shot_observe(e, sh.group, &slots, [vx, vy], front);
                // 자세: 긴 축을 지난번 머리 방향과 같은 쪽으로 이어 간다
                if sh.elong && n > 3 && sp > 0.01 {
                    let sp_shape = shape_of(e, &slots);
                    let mut a = [sp_shape.axis.cos(), sp_shape.axis.sin()];
                    if a[0] * sh.nose[0] + a[1] * sh.nose[1] < 0.0 { a = [-a[0], -a[1]]; }
                    sh.nose = a;
                    let aoa = ((a[0] * vx + a[1] * vy) / sp).clamp(-1.0, 1.0).acos().to_degrees();
                    let touching = sh.touched.len();
                    if touching == 0 { sh.max_aoa = sh.max_aoa.max(aoa); if aoa > 120.0 { sh.flipped = true; } }
                }
                if front != usize::MAX {
                    let f = rpos(e, front);
                    for d in 1..=3 {
                        let (X, Y) = ((f[0] + ux * d as f32) as i32, (f[1] + uy * d as f32) as i32);
                        if X < 0 || Y < 0 || X >= e.w as i32 || Y >= e.h as i32 { break; }
                        let Some(s2) = self.cell_idx.get((Y * e.w as i32 + X) as usize).copied().filter(|v| *v >= 0).map(|v| v as usize) else { continue };
                        if (rgroup(e, s2) - sh.group).abs() < 0.5 { continue; }
                        let t = rmat(e, s2);
                        if e.db.mats[t].kind == K_SOLID && sh.touched.last() != Some(&t) && sh.touched.len() < 8 { sh.touched.push(t); }
                        break;
                    }
                }
            }
            let age = e.rb.frame.saturating_sub(sh.t0);
            if n == 0 || (age > 20 && sh.sp < vmax * 0.015) || age > 1200 {
                let mut stop = if n == 0 { "화면 밖으로 나갔거나 다 부서짐".to_string() } else { "멈춤".to_string() };
                if n > 0 && !sh.touched.is_empty() { stop = format!("{}에 막혀 멈춤", e.db.mats[*sh.touched.last().unwrap()].name); }
                if n > 0 && age > 1200 { stop = "계속 움직이는 중이라 기록 마감".into(); }
                let mut bits = vec![format!("발사 초속 {:.0} m/s", crate::armor::cells_to_ms(sp0))];
                if !sh.touched.is_empty() { bits.push(format!("닿은 재질 {}", sh.touched.iter().map(|t| e.db.mats[*t].name.clone()).collect::<Vec<_>>().join(" → "))); }
                bits.extend(crate::armor::shot_notes(e, sh.group));
                if let Some(r) = sh.ric { bits.push(format!("튕겨 나감(꺾인 각 {r}°)")); }
                if sh.elong { bits.push(if sh.flipped { "날다가 뒤집힘".to_string() } else { format!("비행 중 최대 받음각 {:.0}°", sh.max_aoa) }); }
                if n > 0 { bits.push(format!("날아간 거리 {:.0}칸", ((sh.cx - sh.x0).powi(2) + (sh.cy - sh.y0).powi(2)).sqrt())); }
                if sh.n0 > 0 { bits.push(format!("부서진 탄 입자 {:.0}%", sh.lost as f32 / sh.n0 as f32 * 100.0)); }
                if sh.max_t > 60.0 { bits.push(format!("최고 {:.0}°C", sh.max_t)); }
                self.last = Some(format!("{} · {} · {}", sh.name, bits.join(" · "), stop));
                self.shots.remove(k);
            }
        }
    }

    // ───────── 화면
    pub fn options_ui(&mut self, ui: &mut egui::Ui, e: &mut Engine) {
        ui.label(egui::RichText::new("발사 설정").strong());
        ui.horizontal(|ui| {
            ui.label("탄 속도 (초속)");
            ui.add(egui::DragValue::new(&mut self.speed_ms).range(10.0..=crate::armor::MAX_MS).speed(10.0).suffix(" m/s"));
        });
        ui.add(egui::Slider::new(&mut self.speed_ms, 10.0..=crate::armor::MAX_MS).logarithmic(true).show_value(false));
        ui.horizontal_wrapped(|ui| {
            for (name, v) in [("권총탄", 350.0), ("소총탄", 850.0), ("전차 철갑탄", 1000.0), ("날개안정 관통자", 1700.0), ("레일건", 3000.0)] {
                if ui.small_button(name).on_hover_text(format!("{v:.0} m/s")).clicked() { self.speed_ms = v; }
            }
        });
        let _ = e;
        ui.horizontal(|ui| {
            ui.label("고르는 법");
            ui.weak("좌클릭: 누른 물체 · Shift+끌기: 영역");
            if self.lgroup.is_some() && ui.small_button("상자 지우기").clicked() { self.lgroup = None; }
        });
        ui.horizontal(|ui| {
            ui.label("속도 정하는 법");
            ui.selectable_value(&mut self.fixed_speed, true, "항상 이 속도");
            ui.selectable_value(&mut self.fixed_speed, false, "끈 길이만큼");
        });
        { ui.checkbox(&mut self.with_touching, "맞닿은 다른 재질도 한 탄으로").on_hover_text("누른 물체에 붙어 있는 다른 덩어리(피갑, 심, 작약처럼 다른 재질로 그린 부분)까지 묶어서 한 탄으로 쏴요. 고정된 것과 벽은 빠져요."); }
        ui.checkbox(&mut e.armor.k.marks, "관통 표시").on_hover_text("처음 맞은 자리를 노란 원으로, 판 뒤로 튀는 후면 파편을 빨간 원으로 표시해요.");
        ui.checkbox(&mut self.align, "머리를 발사 방향으로 돌려 놓기").on_hover_text("길쭉한 탄은 긴 축의 발사 쪽 끝을 머리로 삼아 무게 중심을 축으로 돌린 뒤 쏴요.");
        ui.add(egui::Slider::new(&mut e.shoot.aero, 0.0..=4.0).text("공기 힘")).on_hover_text("날아가는 탄의 겉면에 걸리는 항력과 양력의 세기. 무게 중심이 앞이면 진행 방향으로 머리를 돌리고, 뒤면 뒤집혀요. 0이면 꺼요.");
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.auto, "등록한 탄 연사");
            if ui.small_button("탄 비우기").clicked() { self.ammo = None; }
        });
        if self.auto {
            ui.add(egui::Slider::new(&mut self.rpm, 10.0..=6000.0).logarithmic(true).suffix(" 발/분").text("연사 속도"))
                .on_hover_text("게임 시간 기준이에요. 슬로모션이면 화면에서는 그만큼 느리게 나가요. 소총 600~900, 기관총 1,000~1,200, 기관포 6,000 정도.");
            ui.weak(format!("한 발 간격 {}", fmt_time(60.0 / self.rpm.max(1.0) as f64)));
        }
        match &self.ammo {
            Some(a) => { ui.label(format!("등록한 탄: {} · 입자 {}개 · 질량 {:.0}", a.name, a.n, a.mass)); self.ammo_preview(ui, e); }
            None => { ui.weak("등록된 탄 없음. 그린 물체를 한 번 쏘면 그 모양이 탄이 돼요."); }
        }
        ui.weak("물체 위를 누르면 그 물체를, 빈 곳을 누르면 등록한 탄을 같은 모양으로 새로 만들어 쏴요. 끄는 방향이 발사 방향이에요. Shift를 누른 채 끌어 상자를 그리면 안의 고체가 재질이 섞여 있어도 한 덩어리로 묶이고, 상자 안을 끌면 쏴요. 상자는 남아서 다시 끌면 같은 탄이 또 나가요.");
        ui.horizontal(|ui| {
            if ui.button("전차 장갑 시험").clicked() { e.reset(); scene_tank(e); self.reset(); }
            if ui.button("탄 자세 시험").clicked() { e.reset(); scene_attitude(e); self.reset(); }
        });
    }
    pub fn reset(&mut self) { self.posed.clear(); self.shots.clear(); self.lgroup = None; self.press = Press::None; self.last = None; self.cell_idx.clear(); }

    fn ammo_preview(&self, ui: &mut egui::Ui, e: &Engine) {
        let Some(a) = &self.ammo else { return };
        let (rect, _) = ui.allocate_exact_size(egui::vec2(120.0, 54.0), egui::Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 3.0, egui::Color32::from_rgb(12, 15, 20));
        let sc = (110.0 / (a.rad * 2 + 1) as f32).min(48.0 / (a.rad * 2 + 1) as f32 * 2.0).clamp(1.0, 6.0);
        for (&(x, y), &t) in &a.cells {
            let c = e.db.mats[t].c; let o = rect.center() + egui::vec2(x as f32 * sc, y as f32 * sc);
            p.rect_filled(egui::Rect::from_min_size(o - egui::vec2(sc, sc) * 0.5, egui::vec2(sc, sc)), 0.0, egui::Color32::from_rgb(c[0], c[1], c[2]));
        }
        p.text(rect.right_bottom() - egui::vec2(4.0, 2.0), egui::Align2::RIGHT_BOTTOM, "머리 →", egui::FontId::proportional(11.0), egui::Color32::from_gray(160));
    }

    /// 조준 중 판 휨 미리보기: 휘게 바꿀 입자(하늘색), 붙잡는 닻 고리(옅은 하늘색), 안 바꾸면 그 까닭
    fn plate_preview(&self, p: &egui::Painter, to: &dyn Fn(f32, f32) -> egui::Pos2, e: &Engine, ux: f32, uy: f32, sp: f32, scale: f32) {
        let dir = [ux, uy];
        let side = |q: [f32; 2]| -q[0] * dir[1] + q[1] * dir[0];
        let rect = self.lgroup;
        let (org, lo, hi, ke, grp) = match self.press {
            Press::Object { .. } | Press::Area => {
                let (sl, group) = match (self.press, rect) { (Press::Object { group, .. }, _) => (Self::group_slots(e, group), Some(group)), (_, Some(r)) => (Self::rect_slots(e, r), None), _ => return };
                if sl.is_empty() { return; }
                let (mut fr, mut org, mut lo, mut hi) = (f32::MIN, [0.0f32; 2], f32::MAX, f32::MIN);
                for &s in &sl { let q = rpos(e, s); let a = q[0] * dir[0] + q[1] * dir[1]; if a > fr { fr = a; org = q; } lo = lo.min(side(q)); hi = hi.max(side(q)); }
                let v = crate::engine::cells_to_ms(sp, e.db.sub) as f64;
                let ke: f64 = sl.iter().map(|&s| 0.5 * e.db.table_mass(rmat(e, s)) as f64 * 1e-3).sum::<f64>() * v * v;
                let ob = side(org); (org, lo - ob, hi - ob, ke, group)
            }
            Press::Ammo => { let Some(a) = &self.ammo else { return }; let r = a.rad as f32;
                ([self.start[0].floor() + 0.5 + ux * r, self.start[1].floor() + 0.5 + uy * r], -r, r, 0.0, None) }
            _ => return,
        };
        let shot = |s: usize| match (grp, rect) { (Some(g), _) => (rgroup(e, s) - g).abs() < 0.5, (None, Some(r)) if matches!(self.press, Press::Area) => { let q = rpos(e, s); q[0] >= r[0] && q[0] <= r[2] && q[1] >= r[1] && q[1] <= r[3] }, _ => false };
        let sky = egui::Color32::from_rgba_unmultiplied(90, 200, 255, 150);
        let faint = egui::Color32::from_rgba_unmultiplied(90, 200, 255, 60);
        let cell = |q: [f32; 2], c: egui::Color32| p.rect_filled(egui::Rect::from_center_size(to(q[0], q[1]), egui::vec2(scale, scale)), 0.0, c);
        match e.plate_plan(org, dir, lo, hi, ke, &shot) {
            Ok(pl) => {
                let d = |s: usize| { let q = rpos(e, s); ((q[0] - pl.hit[0]).powi(2) + (q[1] - pl.hit[1]).powi(2)).sqrt() };
                if pl.whole { for &s in &pl.mem { cell(rpos(e, s), sky); } }
                else { for &s in &pl.reg { cell(rpos(e, s as usize), sky); }
                    for &s in &pl.mem { let r = d(s); if r > pl.rad && r <= pl.rad + 3.0 { cell(rpos(e, s), faint); } } }
                let t = if pl.whole { format!("판 휨: 이 판 통째로 ({}입자)", pl.mem.len()) } else { format!("판 휨: 맞을 자리 둘레 {:.0}칸 ({}입자)", pl.rad, pl.reg.len().min(900)) };
                p.text(to(pl.hit[0], pl.hit[1]) + egui::vec2(0.0, -(pl.rad + 4.0) * scale), egui::Align2::CENTER_BOTTOM, t, egui::FontId::proportional(14.0), egui::Color32::from_rgb(140, 215, 255));
            }
            Err(why) => { if why.starts_with("탄 길에 고체 없음") { return; }
                let short = if why.contains("연성 금속 아님") { "맞을 곳이 금속판이 아님".to_string() } else if why.contains("12 미만") { "맞을 금속이 너무 작음".to_string() } else if why.contains("구멍 모델") { "탄이 너무 세서 구멍만 냄".to_string() } else { why };
                p.text(to(org[0], org[1]) + egui::vec2(0.0, 18.0), egui::Align2::CENTER_TOP, format!("판 휨 안 함: {short}"), egui::FontId::proportional(13.0), egui::Color32::from_rgba_unmultiplied(140, 215, 255, 200)); }
        }
    }

    /// 캔버스 위 겹쳐 그리기: 고른 덩어리, 탄 미리보기(돌린 모양), 탄도 예상선, 속도, 잡기 줄
    pub fn overlay(&self, p: &egui::Painter, origin: egui::Pos2, scale: f32, e: &Engine, tool: Option<&str>) {
        let gold = egui::Color32::from_rgba_unmultiplied(240, 172, 46, 230);
        crate::armor::overlay(p, origin, scale, e);
        let to = |x: f32, y: f32| origin + egui::vec2(x, y) * scale;
        let cellr = |x: f32, y: f32, c: egui::Color32| p.rect_filled(egui::Rect::from_center_size(to(x, y), egui::vec2(scale, scale)), 0.0, c);
        if let Some(r) = self.lgroup.or(if self.down && self.press == Press::Select { Some([self.start[0].min(self.at[0]), self.start[1].min(self.at[1]), self.start[0].max(self.at[0]), self.start[1].max(self.at[1])]) } else { None }) {
            p.rect_stroke(egui::Rect::from_two_pos(to(r[0], r[1]), to(r[2], r[3])), 0.0, egui::Stroke::new(1.5, gold), egui::StrokeKind::Middle);
        }
        if let Press::Grab { slot, .. } = self.press {
            let g = rpos(e, slot);
            p.line_segment([to(g[0], g[1]), to(self.at[0], self.at[1])], egui::Stroke::new(1.5, gold));
        }
        if tool != Some("launch") { return; }
        let [x, y] = self.at;
        if !self.down {
            for (a, b) in [((-14.0, 0.0), (-5.0, 0.0)), ((5.0, 0.0), (14.0, 0.0)), ((0.0, -14.0), (0.0, -5.0)), ((0.0, 5.0), (0.0, 14.0))] {
                let c = to(x, y); p.line_segment([c + egui::vec2(a.0, a.1), c + egui::vec2(b.0, b.1)], egui::Stroke::new(1.5, gold));
            }
            return;
        }
        let (dx, dy) = (x - self.start[0], y - self.start[1]); let l = (dx * dx + dy * dy).sqrt();
        let fill = egui::Color32::from_rgba_unmultiplied(240, 172, 46, 90);
        match self.press {
            Press::Object { group, .. } => { for s in Self::group_slots(e, group) { let q = rpos(e, s); cellr(q[0], q[1], fill); } }
            Press::Ammo => if let Some(a) = &self.ammo {
                let th = if a.round { 0.0 } else if self.align && l > 2.0 { dy.atan2(dx) } else { a.orig };
                let (cs, sn) = (th.cos(), th.sin()); let (cx, cy) = (self.start[0].floor() + 0.5, self.start[1].floor() + 0.5);
                for oy in -a.rad..=a.rad { for ox in -a.rad..=a.rad {
                    let (fx, fy) = (ox as f32, oy as f32);
                    if a.cells.contains_key(&((cs * fx + sn * fy).round() as i32, (-sn * fx + cs * fy).round() as i32)) { cellr(cx + fx, cy + fy, fill); }
                } }
            },
            _ => {}
        }
        if l > 2.0 && !matches!(self.press, Press::None | Press::Select) {
            let sp = self.speed(e, dx, dy);
            let (mut px, mut py, qx, mut qy) = (self.start[0], self.start[1], dx / l * sp, dy / l * sp);
            let g = e.phys.g0 * e.grav_dir; let sub = e.sub_steps.max(1) as usize;
            for k in 0..40 * sub { qy += g; px += qx; py += qy; if px < 0.0 || py < 0.0 || px > e.w as f32 || py > e.h as f32 { break; } if k % sub == 0 { p.circle_filled(to(px, py), 2.0, gold); } }
            p.line_segment([to(self.start[0], self.start[1]), to(x, y)], egui::Stroke::new(1.5, gold));
            // 글씨는 끄는 쪽 바깥에 (왼쪽으로 끌면 왼쪽에) 놓아 조준선과 겹치지 않게
            let side = if dx >= 0.0 { 1.0 } else { -1.0 };
            let (al_b, al_t) = if side > 0.0 { (egui::Align2::LEFT_BOTTOM, egui::Align2::LEFT_TOP) } else { (egui::Align2::RIGHT_BOTTOM, egui::Align2::RIGHT_TOP) };
            p.text(to(x, y) + egui::vec2(side * 14.0, -6.0), al_b, format!("초속 {:.0} m/s", crate::armor::cells_to_ms(sp)), egui::FontId::monospace(16.0), gold);
            // 발사 각도: 쏘는 쪽 수평선에서 위(+)·아래(−)로 잰 앙각. 수평 기준선과 호를 같이 그린다
            let elev = (-dy).atan2(dx.abs());
            let deg = elev.to_degrees();
            let s0 = to(self.start[0], self.start[1]);
            let rl = (l * scale).min(70.0).max(24.0);
            let faint = egui::Color32::from_rgba_unmultiplied(240, 172, 46, 120);
            p.line_segment([s0, s0 + egui::vec2(side * rl * 1.15, 0.0)], egui::Stroke::new(1.0, faint));
            let ra = rl * 0.6; let n = 16;
            let pts: Vec<egui::Pos2> = (0..=n).map(|k| { let a = elev * k as f32 / n as f32; s0 + egui::vec2(side * ra * a.cos(), -ra * a.sin()) }).collect();
            p.add(egui::Shape::line(pts, egui::Stroke::new(1.2, gold)));
            let dir = if deg.abs() < 0.5 { "수평".to_string() } else if deg > 0.0 { format!("+{:.1}° 위로", deg) } else { format!("{:.1}° 아래로", deg) };
            p.text(to(x, y) + egui::vec2(side * 14.0, 6.0), al_t, format!("각도 {dir} · {}쪽", if side > 0.0 { "오른" } else { "왼" }), egui::FontId::monospace(16.0), gold);
            // 판 휨이 켜져 있으면 이 탄이 맞을 판 중 휘게 바꿀 자리를 하늘색으로 미리 보여 준다 (쏠 때 plate_aim과 같은 규칙)
            if e.plate_bend_live() { self.plate_preview(p, &to, e, dx / l, dy / l, sp, scale); }
        }
    }
}

// ───────────────────────── 시험 장면 ─────────────────────────
// 장면은 칸 지도에 먼저 그리고(뒤에 그린 것이 덮어씀) 마지막에 한꺼번에 만든다. 겹쳐 만들면 서로 밀어내며 터진다.
thread_local! { static SCN: std::cell::RefCell<HashMap<(i32, i32), (usize, f32, bool)>> = Default::default(); }
fn put(x: i32, y: i32, t: usize, g: f32, pin: bool) { SCN.with(|m| { m.borrow_mut().insert((x, y), (t, g, pin)); }); }
fn nr(e: &mut Engine, x0: i32, y0: i32, x1: i32, y1: i32, k: &str, pin: bool, g: Option<f32>) -> f32 {
    let t = e.db.id(k); let solid = e.db.mats[t].kind == K_SOLID && !e.db.mats[t].pin;
    let g = g.unwrap_or_else(|| if solid { e.new_group() } else { 0.0 });
    for y in y0.max(0)..=y1.min(e.h as i32 - 1) { for x in x0.max(0)..=x1.min(e.w as i32 - 1) { put(x, y, t, g, pin); } }
    g
}
fn scene_end(e: &mut Engine) {
    let cells: Vec<((i32, i32), (usize, f32, bool))> = SCN.with(|m| m.borrow_mut().drain().collect());
    for ((x, y), (t, g, pin)) in cells { e.spawn(x as f32 + 0.5, y as f32 + 0.5, t, SpawnOpt { group: g, flags: if pin { F_PIN } else { 0 }, ..Default::default() }); }
}

/// 전차 장갑 시험 (웹판 장면을 옮김): 경사 장갑, 복합 장갑, 반응 장갑, 승무원 인형과 탄약고
pub fn scene_tank(e: &mut Engine) {
    let (w, h) = (e.w as i32, e.h as i32);
    nr(e, 0, 200, w - 1, h - 1, "WALL", false, None);
    nr(e, 0, 119, 44, 120, "WALL", false, None); { let g = nr(e, 10, 113, 25, 118, "STEEL", false, None); nr(e, 26, 114, 27, 117, "STEEL", false, Some(g)); }
    nr(e, 0, 137, 44, 138, "WALL", false, None); nr(e, 4, 134, 37, 136, "TUNG", false, None);
    nr(e, 0, 147, 44, 148, "WALL", false, None); { let g = nr(e, 8, 142, 21, 146, "STEEL", false, None); nr(e, 22, 142, 24, 146, "HEATC", false, Some(g)); }
    nr(e, 0, 172, 44, 173, "WALL", false, None); { let g = nr(e, 8, 165, 23, 171, "STEEL", false, None); nr(e, 10, 167, 21, 169, "TNT", false, Some(g)); }
    let rub = e.db.id("RUBBER");
    let mut x = 268; while x <= 436 { let g = e.new_group(); for yy in -6..=6 { for dx in -6..=6 { if dx * dx + yy * yy <= 39 { put(x + dx, 193 + yy, rub, g, true); } } } x += 28; }
    nr(e, 262, 180, 446, 184, "STEEL", true, None);
    nr(e, 442, 128, 446, 179, "STEEL", true, None);
    nr(e, 300, 128, 441, 131, "STEEL", true, None);
    let gl = e.new_group();
    for y in 128..=152 { let xl = 300 - 2 * (y - 128); nr(e, xl, y, xl + 8, y, "STEEL", true, Some(gl)); }
    nr(e, 246, 153, 248, 183, "STEEL", true, None); nr(e, 249, 153, 253, 183, "CERAMIC", true, None); nr(e, 254, 153, 256, 183, "ARAMID", true, None); nr(e, 257, 153, 259, 183, "STEEL", true, None);
    nr(e, 260, 181, 262, 183, "STEEL", true, None);
    nr(e, 300, 171, 302, 179, "PLASTIC", false, None); nr(e, 318, 171, 320, 179, "PLASTIC", false, None); nr(e, 360, 116, 362, 127, "PLASTIC", false, None);
    nr(e, 400, 172, 420, 179, "STEEL", true, None); nr(e, 403, 174, 417, 178, "TNT", false, None);
    nr(e, 330, 104, 337, 127, "STEEL", true, None); nr(e, 338, 104, 420, 106, "STEEL", true, None); nr(e, 416, 107, 420, 127, "STEEL", true, None);
    nr(e, 262, 112, 329, 114, "STEEL", true, None);
    nr(e, 322, 104, 327, 109, "ERA", true, None); nr(e, 322, 118, 327, 123, "ERA", true, None);
    scene_end(e);
}

/// 탄 자세 시험: 같은 길이의 막대 세 개 (머리 무거움, 고름, 꼬리 무거움)와 나무판 과녁
pub fn scene_attitude(e: &mut Engine) {
    let (w, h) = (e.w as i32, e.h as i32);
    nr(e, 0, h - 6, w - 1, h - 1, "WALL", false, None);
    // 선반
    for (k, y) in [60, 100, 140].iter().enumerate() {
        nr(e, 0, *y + 1, 50, *y + 2, "WALL", false, None);
        match k {
            // 오른쪽으로 쏘면: 위 = 머리(오른쪽 끝)가 강철이라 안정, 가운데 = 고른 알루미늄, 아래 = 꼬리가 강철이라 뒤집힘
            0 => { let g = nr(e, 6, y - 2, 33, *y, "WOOD", false, None); nr(e, 34, y - 2, 39, *y, "STEEL", false, Some(g)); }
            1 => { nr(e, 6, y - 2, 39, *y, "ALUM", false, None); }
            _ => { let g = nr(e, 6, y - 2, 11, *y, "STEEL", false, None); nr(e, 12, y - 2, 39, *y, "WOOD", false, Some(g)); }
        }
    }
    // 멀리 있는 나무판 과녁
    nr(e, 430, 30, 433, h - 7, "WOOD", true, None);
    scene_end(e);
}

/// 자동 시험 (창 없이): SHOOT_PROBE=1 ./shardlab
pub fn probe(e: &mut Engine) {
    let (w, h) = (e.w as i32, e.h as i32);
    let _ = h;
    nr(e, 0, e.h as i32 - 6, w - 1, e.h as i32 - 1, "WALL", false, None);
    // 공중에 고정해 둔 세 막대: 앞이 무거움(강철 머리), 고름(알루미늄), 꼬리 무거움(강철 꼬리). 모두 오른쪽 위로 30° 쏜다.
    let k = std::env::var("PROBE_AERO").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0f32);
    e.shoot.aero = k;
    let mut gs = vec![];
    for (i, y) in [100, 140, 180].iter().enumerate() {
        let g = match i {
            0 => { let hm = std::env::var("PROBE_HEAD").unwrap_or("STEEL".into()); let g = nr(e, 34, *y - 1, 39, *y + 1, &hm, true, None); nr(e, 10, *y - 1, 33, *y + 1, "WOOD", true, Some(g)); g }
            1 => nr(e, 10, *y - 1, 39, *y + 1, "ALUM", true, None),
            _ => { let g = nr(e, 16, *y - 1, 39, *y + 1, "WOOD", true, None); nr(e, 10, *y - 1, 15, *y + 1, "STEEL", true, Some(g)); g }
        };
        gs.push(g);
    }
    scene_end(e);
    for _ in 0..3 { e.frame(true, false); }
    e.read_sync();
    let mut sh = Shooter { power: std::env::var("PROBE_POWER").ok().and_then(|v| v.parse().ok()).unwrap_or(20.0), ..Default::default() };
    sh.speed_ms = sh.power / 40.0 * 1764.0;
    sh.after_read(e);
    let deg: f32 = std::env::var("PROBE_DEG").ok().and_then(|v| v.parse().ok()).unwrap_or(-30.0);
    let (dx, dy) = (deg.to_radians().cos() * 40.0, deg.to_radians().sin() * 40.0);
    let only: Option<usize> = std::env::var("PROBE_ONLY").ok().and_then(|v| v.parse().ok());
    for (i, &g) in gs.iter().enumerate() {
        if only.is_some_and(|o| o != i) { continue; }
        // 한 프레임에 발사 하나 (발사 요청 칸이 하나뿐)
        let slots = Shooter::group_slots(e, g);
        // 고정을 풀고
        let _ = slots;
        e.launch = Some(Launch { kind: 1, rect: [0.0; 4], group: g, new_group: 0.0, vel: [0.0, 0.0] });
        e.frame(true, false); e.read_sync(); sh.after_read(e);
        let slot = Shooter::group_slots(e, g)[0];
        sh.launch_object(e, slot, g, dx, dy);
        e.frame(true, false);
        println!("shot {i} launched");
    }
    if let Ok(deg2) = std::env::var("PROBE_AMMO") {
        // 등록한 탄을 다른 각도로 새로 만들어 쏘고, 놓인 모양을 글자로 찍어 본다
        let d2: f32 = deg2.parse().unwrap_or(-45.0);
        e.read_sync(); sh.after_read(e);
        sh.power = 2.0; sh.speed_ms = 88.0;
        sh.fire_ammo(e, [240.0, 60.0], d2.to_radians().cos() * 40.0, d2.to_radians().sin() * 40.0);
        e.frame(false, true); e.read_sync();
        let g = e.group_seq;
        let mut grid = vec![vec!['.'; 50]; 50];
        for s in Shooter::group_slots(e, g) { let p = rpos(e, s); let (x, y) = ((p[0] - 215.0) as i32, (p[1] - 35.0) as i32); if (0..50).contains(&x) && (0..50).contains(&y) { grid[y as usize][x as usize] = if rmat(e, s) == e.db.id("STEEL") { '#' } else { 'o' }; } }
        for r in grid { println!("{}", r.into_iter().collect::<String>()); }
        return;
    }
    let names = ["앞 무거움", "고름", "꼬리 무거움"];
    for f in 0..90 {
        e.frame(true, false);
        if f % 6 == 0 {
            e.read_sync();
            let mut line = format!("f{f:3}");
            for (i, &g) in gs.iter().enumerate() {
                let slots = Shooter::group_slots(e, g);
                if slots.is_empty() { line += &format!(" | {} 없음", names[i]); continue; }
                let s = shape_of(e, &slots);
                let (vx, vy) = slots.iter().fold((0.0, 0.0), |a, &q| { let v = rvel(e, q); (a.0 + v[0], a.1 + v[1]) });
                let vdir = vy.atan2(vx).to_degrees();
                // 머리: 처음 발사 방향 쪽 끝을 따라간다 → 강철 쪽 위치로 판별
                let steel = e.db.id("STEEL");
                let (mut sx, mut sy, mut sn2) = (0.0, 0.0, 0.0);
                for &q in &slots { if rmat(e, q) == steel || i == 1 { let p = rpos(e, q); sx += p[0]; sy += p[1]; sn2 += 1.0; } }
                let hv = [sx / sn2 - s.c[0], sy / sn2 - s.c[1]];
                let heavy = hv[1].atan2(hv[0]).to_degrees();
                line += &format!(" | {} c=({:.0},{:.0}) 축{:+.0}° 무거운쪽{:+.0}° 속도{:+.0}° v={:.3}", names[i], s.c[0], s.c[1], s.axis.to_degrees(), heavy, vdir, (vx * vx + vy * vy).sqrt() / slots.len() as f32);
            }
            println!("{line}");
        }
    }
    if let Some(l) = &sh.last { println!("기록: {l}"); }
}

/// 그린 강철 블록에 그린 강철 탄을 발사 도구로 쏘는 시험 (창 없이): SHOOT_BLOCK=1 SB_MS=2000 SB_PIN=1 SB_PNG=폴더 ./shardlab
/// 탄이 블록 입자와 겹친 채 박히는지(겹친 블록 입자 수)를 찍는다
pub fn probe_block(e: &mut Engine) {
    let ms: f32 = std::env::var("SB_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(2000.0);
    let pin = std::env::var("SB_PIN").map(|v| v != "0").unwrap_or(true);
    let bm = std::env::var("SB_BLOCK").unwrap_or("STEEL".into()); let am = std::env::var("SB_AMMO").unwrap_or("STEEL".into());
    let png = std::env::var("SB_PNG").ok();
    let paused = std::env::var("SB_PAUSE").is_ok();
    let bfl: i32 = std::env::var("SB_FL").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let al: i32 = std::env::var("SB_AL").ok().and_then(|v| v.parse().ok()).unwrap_or(9); let ah: i32 = std::env::var("SB_AH").ok().and_then(|v| v.parse().ok()).unwrap_or(5);
    let (w, h) = (e.w as i32, e.h as i32);
    let wall = e.db.id("WALL");
    for x in 0..w { for y in h - 6..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    let mut sh = Shooter::default(); sh.speed_ms = ms; sh.align = true; sh.with_touching = true;
    let mut n = 0u32;
    let mut tick = |e: &mut Engine, sh: &mut Shooter, run: bool| { e.frame(run, false); n += 1; if e.read_poll() { sh.after_read(e); } if n % 4 == 0 { e.read_start(); } };
    for _ in 0..3 { tick(e, &mut sh, true); }
    let yb = h - 40;
    // 블록: 붓으로 그린 것처럼 한 덩어리 (SB_PIN이면 고정한 채로 둔다)
    let tb = e.db.id(&bm); let gb = e.new_group();
    for x in 150..170 { for y in yb..h - 6 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, tb, SpawnOpt { group: if bfl & 32 != 0 { 0.0 } else { gb }, flags: if pin { F_PIN } else { 0 } | bfl, ..Default::default() }); } }
    tick(e, &mut sh, true);
    if !pin { e.shoot.released.push(gb); }
    // 탄: 공중에 고정해 그린 강철 막대 (7×3)
    let ta = e.db.id(&am); let ga = e.new_group(); let ya = yb + 10;
    for x in 100..100 + al { for y in ya..ya + ah { e.spawn(x as f32 + 0.5, y as f32 + 0.5, ta, SpawnOpt { group: ga, flags: F_PIN, ..Default::default() }); } }
    tick(e, &mut sh, !paused);
    e.read_sync();
    let bslots: Vec<usize> = (0..e.rb.n).filter(|&s| (rgroup(e, s) - ga).abs() < 0.5).collect();
    e.shoot.released.push(ga);
    for _ in 0..4 { tick(e, &mut sh, !paused); }
    e.read_sync(); sh.after_read(e);
    let at = (100.0 + al as f32 * 0.5, ya as f32 + ah as f32 * 0.5);
    sh.pointer(e, Some(at), true, "launch"); tick(e, &mut sh, !paused);
    for k in 1..=4 { sh.pointer(e, Some((at.0 + 10.0 * k as f32, at.1)), true, "launch"); tick(e, &mut sh, !paused); }
    sh.pointer(e, None, false, "launch");
    if paused { for _ in 0..3 { tick(e, &mut sh, false); } }
    if let Some(m) = &sh.msg { println!("안내: {}", m.0); }
    for f in 0..40 {
        tick(e, &mut sh, true);
        if f % 4 == 3 {
            e.read_sync();
            // 탄 입자: 쏘기 전에 탄 덩어리였던 칸 (같은 재질이라 덩어리 번호가 풀려도 칸으로 따라간다)
            let ab: Vec<usize> = bslots.iter().copied().filter(|&s| rmat(e, s) != 0).collect();
            let blk: Vec<usize> = (0..e.rb.n).filter(|&s| !bslots.contains(&s) && rmat(e, s) != 0 && rmat(e, s) != wall).collect();
            let mut ov = 0; let mut tmax = 0.0f32;
            for &s in &blk { let p = rpos(e, s); if ab.iter().any(|&q| { let b = rpos(e, q); (b[0]-p[0]).powi(2) + (b[1]-p[1]).powi(2) < 0.36 }) { ov += 1; } tmax = tmax.max(e.rb.data[s * 8 + 1][1]); }
            let inside = ab.iter().filter(|&&q| { let p = rpos(e, q); p[0] > 150.5 && p[0] < 169.5 && p[1] > yb as f32 && p[1] < (h - 6) as f32 }).count();
            let xmax = ab.iter().map(|&q| rpos(e, q)[0]).fold(0.0f32, f32::max);
            let moved = blk.iter().filter(|&&s| { let p = rpos(e, s); p[0] < 149.5 || p[0] > 170.5 || p[1] < yb as f32 - 0.5 }).count();
            println!("f{f:2} 탄 {} 블록 안 {inside} 가장 깊은 x {xmax:.1} (블록 150~170) | 겹친 블록 입자 {ov} 블록 밖으로 나간 입자 {moved} 최고 {tmax:.0}°C", ab.len());
            if let Some(d) = &png { let _ = std::fs::create_dir_all(d); crate::capture::save_png(e, &std::path::Path::new(d).join(format!("f{f:02}.png")), f as f32 / 60.0); }
        }
    }
}

/// 그린 물체 발사 자동 시험 (창 없이): SHOOT_DRAWN=1 ./shardlab
/// 앱처럼 프레임마다 비동기로 읽어 오며, 붓으로 그린 것처럼(획 동안 고정, 끝나면 풀기) 만든 물체를 발사 도구로 누르고 끌어 쏜다.
pub fn probe_drawn(e: &mut Engine) -> bool {
    struct App<'a> { e: &'a mut Engine, sh: Shooter, n: u32 }
    impl App<'_> {
        fn tick(&mut self, run: bool) {
            self.e.frame(run, false);
            self.n += 1;
            if self.e.read_poll() { self.sh.after_read(self.e); }
            let every = std::env::var("READ_EVERY").ok().and_then(|v| v.parse().ok()).unwrap_or(4u32);
            if self.n % every == 0 { self.e.read_start(); }
        }
        // 붓 획 하나: 프레임마다 몇 칸씩, 고정해 두었다가 끝에 풀기 (tools.rs와 같은 방식)
        fn stroke(&mut self, mat: &str, x0: i32, x1: i32, y0: i32, y1: i32, run: bool) -> f32 {
            let t = self.e.db.id(mat); let g = self.e.new_group();
            let mut x = x0;
            while x <= x1 {
                for xx in x..(x + 4).min(x1 + 1) { for y in y0..=y1 { self.e.spawn(xx as f32 + 0.5, y as f32 + 0.5, t, SpawnOpt { group: g, flags: F_PIN, ..Default::default() }); } }
                x += 4; self.tick(run);
            }
            self.e.shoot.released.push(g);
            g
        }
        fn shoot(&mut self, at: (f32, f32), d: (f32, f32), run: bool) -> Option<String> {
            self.sh.msg = None;
            self.sh.pointer(self.e, Some(at), true, "launch"); self.tick(run);
            for k in 1..=4 { self.sh.pointer(self.e, Some((at.0 + d.0 * k as f32 / 4.0, at.1 + d.1 * k as f32 / 4.0)), true, "launch"); self.tick(run); }
            self.sh.pointer(self.e, None, false, "launch");
            self.sh.msg.as_ref().map(|m| m.0.clone())
        }
        fn center_g(&mut self, g: f32) -> (f32, f32) {
            self.e.read_sync(); self.sh.after_read(self.e);
            let v: Vec<[f32; 2]> = Shooter::group_slots(self.e, g).iter().map(|&s| rpos(self.e, s)).collect();
            let n = v.len().max(1) as f32; (v.iter().map(|p| p[0]).sum::<f32>() / n, v.iter().map(|p| p[1]).sum::<f32>() / n)
        }
        fn center(&mut self, mat: &str) -> Option<(f32, f32, usize)> {
            self.e.read_sync(); self.sh.after_read(self.e);
            let t = self.e.db.id(mat);
            let v: Vec<[f32; 2]> = (0..self.e.rb.n).filter(|&s| rmat(self.e, s) == t).map(|s| rpos(self.e, s)).collect();
            if v.is_empty() { return None; }
            let n = v.len() as f32; Some((v.iter().map(|p| p[0]).sum::<f32>() / n, v.iter().map(|p| p[1]).sum::<f32>() / n, v.len()))
        }
    }
    if std::env::var("SHOOT_AREA").is_ok() {
        // 영역 발사: Shift+끌기로 상자를 한 번 그리면, 상자 안을 끌 때마다 쏘고(다시 지정 안 함), 그냥 좌클릭은 단일 물체
        let paused = std::env::var("PAUSED").is_ok();
        e.reset();
        let (w, h) = (e.w as i32, e.h as i32);
        let mut a = App { e, sh: Shooter::default(), n: 0 };
        a.sh.speed_ms = 1500.0;
        for _ in 0..3 { a.tick(true); }
        a.e.dt = 0.0001;
        let (cx, cy) = (w / 2, h / 2);
        let g1 = a.stroke("STEEL", cx - 10, cx + 10, cy - 1, cy, true);
        let g2 = a.stroke("WOOD", cx - 10, cx + 10, cy + 1, cy + 2, true);
        let g3 = a.stroke("STEEL", cx - 10, cx + 10, cy + 40, cy + 41, true);
        for _ in 0..4 { a.tick(!paused); }
        let mut ok = true;
        let mut chk = |name: &str, pass: bool, ok: &mut bool| { println!("{} {name}", if pass { "통과" } else { "실패" }); *ok &= pass; };
        // 1) Shift+끌기 → 상자
        a.sh.shift = true;
        a.shoot(((cx - 14) as f32, (cy - 5) as f32), (28.0, 12.0), !paused);
        a.sh.shift = false;
        chk("Shift+끌기로 상자 지정", a.sh.lgroup.is_some(), &mut ok);
        // 2) 상자 안을 그냥 끌기 → 영역 발사 (강철+나무 한 덩어리)
        let c = a.center_g(g1);
        a.shoot(c, (20.0, -20.0), !paused);
        let shot1 = a.sh.shots.first().map(|s| s.group);
        let n1 = shot1.map(|g| { a.e.read_sync(); a.sh.after_read(a.e); Shooter::group_slots(a.e, g).len() }).unwrap_or(0);
        chk(&format!("상자 안을 끌면 영역 쏘기 (입자 {n1}개, 강철+나무 {})", Shooter::group_slots(a.e, g1).len() + Shooter::group_slots(a.e, g2).len()), shot1.is_some() && shot1 != Some(g1) && n1 > 60, &mut ok);
        chk("쏜 뒤에도 상자가 남음", a.sh.lgroup.is_some(), &mut ok);
        if paused {
            // 일시정지 중 상자 안을 다시 끌면 같은 탄을 새 각도로 다시 겨눔 (새 탄을 더 만들지 않음)
            let gseq = a.e.group_seq;
            let r = a.sh.lgroup.unwrap(); let c = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
            a.shoot(c, (-20.0, -20.0), false);
            let shot2 = a.sh.shots.first().map(|s| s.group).unwrap();
            a.e.read_sync(); a.sh.after_read(a.e);
            let left = Shooter::group_slots(a.e, shot1.unwrap()).len();
            let _ = gseq;
            chk(&format!("일시정지 중 다시 끌면 같은 탄 다시 겨눔 (입자 {}, 옛 번호에 남은 것 {left})", Shooter::group_slots(a.e, shot2).len()), Shooter::group_slots(a.e, shot2).len() == n1 && left == 0, &mut ok);
            for _ in 0..3 { a.tick(true); }
            a.e.read_sync(); a.sh.after_read(a.e);
            let sl = Shooter::group_slots(a.e, shot2); let n = sl.len().max(1) as f32;
            let v = sl.iter().fold((0.0, 0.0), |q, &s| { let v = rvel(a.e, s); (q.0 + v[0] / n, q.1 + v[1] / n) });
            let ang = v.1.atan2(v.0).to_degrees();
            chk(&format!("다시 겨눈 방향으로 날아감 ({ang:.0}°, 기대 -135°)"), wrap((ang + 135.0).to_radians()).abs().to_degrees() < 10.0, &mut ok);
        } else {
            a.e.dt = 1.0;
            for _ in 0..30 { a.tick(true); }
            a.e.dt = 0.0001;
            // 3) 비워진 상자 안을 다시 끌기 → 같은 모양 탄이 또 나감 (다시 지정 안 함)
            let r = a.sh.lgroup.unwrap(); let c = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
            let before = a.e.group_seq;
            a.shoot(c, (20.0, -20.0), true);
            a.tick(true);
            a.e.read_sync(); a.sh.after_read(a.e);
            let g = a.e.group_seq;
            chk(&format!("빈 상자 안을 다시 끌면 같은 탄이 또 나감 (입자 {}, 등록한 탄 {})", Shooter::group_slots(a.e, g).len(), a.sh.ammo.as_ref().map(|x| x.n).unwrap_or(0)), g > before && Shooter::group_slots(a.e, g).len() > 40, &mut ok);
        }
        // 4) 상자 밖 물체를 그냥 좌클릭+끌기 → 그 물체 하나
        let c3 = a.center_g(g3);
        a.shoot(c3, (30.0, 0.0), true);
        chk("상자 밖 물체는 그냥 끌면 그 물체 하나", a.sh.shots.first().map(|s| s.group) == Some(g3), &mut ok);
        // 5) Shift+클릭 → 상자 지우기
        a.sh.shift = true; a.sh.msg = None;
        a.sh.pointer(a.e, Some((5.0, 5.0)), true, "launch"); a.tick(true); a.sh.pointer(a.e, None, false, "launch");
        a.sh.shift = false;
        chk("Shift+클릭으로 상자 지움", a.sh.lgroup.is_none(), &mut ok);
        a.e.dt = 1.0;
        return ok;
    }
    if std::env::var("SHOOT_ANGLES").is_ok() {
        // 발사 각도: 그린 막대를 여러 각도로 쏘고 슬로모션으로 날아가는 방향과 머리 방향을 프레임마다 잰다
        let ms: f32 = std::env::var("MS").ok().and_then(|v| v.parse().ok()).unwrap_or(1500.0);
        let dts: f32 = std::env::var("SDT").ok().and_then(|v| v.parse().ok()).unwrap_or(0.002);
        let mut ok = true;
        for deg in [-20.0f32, -60.0, 30.0, -150.0, 160.0] {
            e.reset();
            if let Ok(k) = std::env::var("AERO") { e.shoot.aero = k.parse().unwrap(); }
            let (w, h) = (e.w as i32, e.h as i32);
            let mut a = App { e, sh: Shooter::default(), n: 0 };
            a.sh.speed_ms = ms; a.sh.align = std::env::var("NOALIGN").is_err();
            for _ in 0..3 { a.tick(true); }
            let (cx, cy) = (w / 2, h / 2);
            a.e.dt = 0.0001;
            let g = a.stroke("STEEL", cx - 10, cx + 10, cy - 1, cy, true);
            for _ in 0..4 { a.tick(true); }
            let c = a.center_g(g);
            let d = (deg.to_radians().cos() * 30.0, deg.to_radians().sin() * 30.0);
            let paused = std::env::var("PAUSED").is_ok();
            // STALE=1: 두 번째로 끌 때 읽어 온 상태가 첫 번째 돌리기 전 것인 경우 (빠른 GPU에서 읽기가 늦게 오는 것 흉내)
            let stale = std::env::var("STALE").is_ok().then(|| (a.e.rb.data.clone(), a.e.rb.frame));
            if let Ok(first) = std::env::var("FIRST") {
                // 일시정지 중 다른 각도로 먼저 한 번 끌어 두고, 다시 끌어 각도를 바꾼다
                let f: f32 = first.parse().unwrap();
                a.shoot(c, (f.to_radians().cos() * 30.0, f.to_radians().sin() * 30.0), !paused);
                for _ in 0..3 { a.tick(!paused); }
            }
            let g1 = a.sh.shots.first().map(|s| s.group).unwrap_or(g);
            let c = if let Some((data, fr)) = &stale {
                // 늦게 온 옛 읽기를 받은 것처럼: 새로 읽지 않고 그 상태로 잰다
                a.e.rb.data.clone_from(data); a.e.rb.frame = *fr; a.sh.after_read(a.e);
                let v: Vec<[f32; 2]> = Shooter::group_slots(a.e, g1).iter().map(|&s| rpos(a.e, s)).collect();
                let n = v.len().max(1) as f32; (v.iter().map(|p| p[0]).sum::<f32>() / n, v.iter().map(|p| p[1]).sum::<f32>() / n)
            } else { a.center_g(g1) };
            a.shoot(c, d, !paused);
            for _ in 0..3 { if paused { a.tick(false); } }
            let sg = a.sh.shots.first().map(|s| s.group).unwrap_or(g);
            a.e.dt = dts;
            let mut line = format!("{deg:+.0}°:");
            let mut prev = a.center_g(sg); let mut last = 0.0; let mut spd = 0.0f32; let mut axl = 0.0f32;
            for f in 0..6 {
                a.tick(true);
                let c1 = a.center_g(sg);
                let (mx, my) = (c1.0 - prev.0, c1.1 - prev.1);
                let sl = Shooter::group_slots(a.e, sg);
                if sl.len() < 4 { break; }
                let ax = shape_of(a.e, &sl).axis.to_degrees(); axl = ax;
                if (mx * mx + my * my).sqrt() > 0.05 { last = my.atan2(mx).to_degrees(); }
                spd = (mx * mx + my * my).sqrt() / (a.e.sub_steps.max(1) as f32 * dts);
                if f % 2 == 1 { line += &format!(" [진행 {last:+.0}° 축 {ax:+.0}° 위치 ({:.0},{:.0})]", c1.0, c1.1); }
                prev = c1;
            }
            // 속도: 프레임당 이동 ÷ (세부단계 수 × dt) = 칸/세부단계. 중력·공기 힘 빼고 쏜 속도와 거의 같아야 한다
            let want = crate::armor::ms_to_cells(ms);
            // 자세: 긴 축(앞뒤 구분 없이)이 날아가는 방향을 따라야 한다 (탄은 발사 방향을 향한다)
            let axe = { let d = wrap((axl - deg).to_radians()).abs().to_degrees(); d.min(180.0 - d) };
            let pass = wrap((last - deg).to_radians()).abs().to_degrees() < 5.0 && spd > want * 0.7 && axe < 10.0;
            println!("{} {line} 속도 {:.0}% 축 어긋남 {axe:.0}°", if pass { "통과" } else { "실패" }, spd / want * 100.0); ok &= pass;
            a.e.dt = 1.0;
        }
        return ok;
    }
    let mut ok = true;
    for (case, paused, quick, two) in [("그리고 바로 쏘기(실행 중)", false, true, false), ("그리고 조금 뒤 쏘기(실행 중)", false, false, false), ("일시정지 중 그리고 쏘기", true, false, false), ("일시정지 중 두 재질 붙여 그리고 쏘기", true, false, true), ("실행 중 두 재질 붙여 그리고 바로 쏘기", false, true, true), ("화면 정보가 오기 전에 바로 누르기", false, true, false)] {
        e.reset();
        let (w, h) = (e.w as i32, e.h as i32);
        let wall = e.db.id("WALL");
        for x in 0..w { for y in h - 6..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
        let mut a = App { e, sh: Shooter::default(), n: 0 };
        a.sh.speed_ms = 1500.0; a.sh.align = std::env::var("NOALIGN").is_err(); a.sh.with_touching = std::env::var("NOTOUCH").is_err();
        for _ in 0..3 { a.tick(true); }
        // 공중에 그려도 실행 중이면 떨어지니 바닥 위에 그린다
        a.stroke("STEEL", 60, 90, h - 10, h - 7, !paused);
        if two { a.stroke("WOOD", 91, 110, h - 10, h - 7, !paused); }
        if !quick { for _ in 0..8 { a.tick(!paused); } }
        let fresh = case.starts_with("화면 정보");
        let (before, wb) = if fresh { ((75.5, h as f32 - 8.0, 0), None) } else { (a.center("STEEL").unwrap(), a.center("WOOD")) };
        let m = a.shoot((75.0, h as f32 - 8.5), (40.0, -20.0), !paused);
        for _ in 0..12 { a.tick(true); }
        let after = a.center("STEEL").unwrap();
        let moved = ((after.0 - before.0).powi(2) + (after.1 - before.1).powi(2)).sqrt();
        let mut pass = moved > 20.0;
        let mut extra = String::new();
        if two { let wa = a.center("WOOD").unwrap(); let wm = ((wa.0 - wb.unwrap().0).powi(2) + (wa.1 - wb.unwrap().1).powi(2)).sqrt(); extra = format!(", 나무 {wm:.0}칸"); pass &= wm > 20.0; }
        println!("{} {case}: 강철 {moved:.0}칸 이동{extra}{}", if pass { "통과" } else { "실패" }, m.map(|m| format!(" · 안내: {m}")).unwrap_or_default());
        ok &= pass;
    }
    // 연사: 정한 발/분대로 게임 시간에 맞춰 나가는지 (보통 속도와 슬로모션 둘 다)
    for (rpm, dt) in [(600.0f32, 1.0f32), (3000.0, 1.0), (600.0, 0.1)] {
        e.reset();
        let (w, h) = (e.w as i32, e.h as i32);
        let wall = e.db.id("WALL");
        for x in 0..w { for y in h - 6..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
        let mut a = App { e, sh: Shooter::default(), n: 0 };
        a.sh.speed_ms = 300.0; a.sh.auto = true; a.sh.rpm = rpm;
        for _ in 0..3 { a.tick(true); }
        a.stroke("STEEL", 60, 66, h - 9, h - 8, true);
        for _ in 0..4 { a.tick(true); }
        let c = a.center("STEEL").unwrap();
        a.shoot((c.0, c.1), (30.0, -20.0), true);
        if a.sh.ammo.is_none() { println!("실패 연사 {rpm}: 탄 등록 안 됨"); ok = false; continue; }
        let (sx, sy) = (40.0, 60.0);
        a.sh.pointer(a.e, Some((sx, sy)), true, "launch"); a.tick(true);
        let g0 = a.e.group_seq; let t0 = a.e.sim_t;
        a.e.dt = dt;
        for k in 0..60 { a.sh.pointer(a.e, Some((sx + 30.0, sy - 10.0 - (k % 2) as f32 * 0.1)), true, "launch"); a.tick(true); }
        a.sh.pointer(a.e, None, false, "launch");
        let shots = (a.e.group_seq - g0).round() as i32; let el = a.e.sim_t - t0;
        a.e.dt = 1.0;
        let want = el * rpm as f64 / 60.0;
        let pass = (shots as f64 - want).abs() <= 1.5 + want * 0.1;
        println!("{} 연사 {rpm} 발/분, 속도 {:.0}%: 게임 {} 동안 {shots}발 (기대 {want:.1})", if pass { "통과" } else { "실패" }, dt * 100.0, fmt_time(el));
        ok &= pass;
    }
    // 오래 두어 잠든 물체, 저장했다가 불러온 물체
    for (case, load, wait) in [("오래 두어 잠든 물체 쏘기", false, 400), ("저장 후 불러온 물체 바로 쏘기", true, 0), ("저장 후 불러와 잠든 뒤 쏘기", true, 400)] {
        e.reset();
        let (w, h) = (e.w as i32, e.h as i32);
        let wall = e.db.id("WALL");
        for x in 0..w { for y in h - 6..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
        let mut a = App { e, sh: Shooter::default(), n: 0 };
        a.sh.speed_ms = 1500.0; a.sh.align = true; a.sh.with_touching = true;
        for _ in 0..3 { a.tick(true); }
        a.stroke("STEEL", 60, 90, h - 10, h - 7, true);
        for _ in 0..20 { a.tick(true); }
        if load {
            let bytes = crate::snapshot::encode(a.e, 100.0);
            a.e.reset(); for _ in 0..3 { a.tick(true); }
            crate::snapshot::decode(a.e, &bytes).unwrap();
            a.sh.reset();
        }
        for _ in 0..wait { a.tick(true); }
        if load && wait == 0 { for _ in 0..2 { a.tick(true); } }
        let before = a.center("STEEL").unwrap();
        let m = a.shoot((before.0, before.1), (40.0, -20.0), true);
        for _ in 0..12 { a.tick(true); }
        let after = a.center("STEEL").unwrap();
        let moved = ((after.0 - before.0).powi(2) + (after.1 - before.1).powi(2)).sqrt();
        let pass = moved > 20.0;
        println!("{} {case}: 강철 {moved:.0}칸 이동{}", if pass { "통과" } else { "실패" }, m.map(|m| format!(" · 안내: {m}")).unwrap_or_default());
        ok &= pass;
    }
    ok
}

/// 헤드리스 시험 (SHOOT_SCENES=1): 모든 장면을 저장했다가 불러온 뒤 움직일 수 있는 덩어리를 눌러 쏜다
pub fn probe_scenes(e: &mut Engine) -> bool {
    let mut ok = true;
    let only = std::env::var("SHOOT_SCENES").unwrap_or_default();
    for sc in crate::scenes::LIST.iter() {
        if !only.is_empty() && only != "1" && only != sc.key { continue; }
        let Some(s) = crate::scenes::build(&e.db, sc.key) else { continue };
        for load in [false, true] {
            if std::env::var("NOLOAD").is_ok() && load { continue; }
            e.reset(); crate::scenes::commit(e, &s);
            let mut sh = Shooter::default(); sh.speed_ms = 300.0; sh.align = std::env::var("NOALIGN").is_err(); sh.with_touching = std::env::var("TOUCH").is_ok();
            let mut n = 0u32;
            let mut tick = |e: &mut Engine, sh: &mut Shooter, run: bool| { e.frame(run, false); n += 1; if e.read_poll() { sh.after_read(e); } if n % 4 == 0 { e.read_start(); } };
            for _ in 0..30 { tick(e, &mut sh, true); }
            if load { let b = crate::snapshot::encode(e, 100.0); e.reset(); crate::snapshot::decode(e, &b).unwrap(); sh.reset(); }
            for _ in 0..40 { tick(e, &mut sh, true); }
            e.read_sync(); sh.after_read(e);
            // 움직일 수 있는 고체 덩어리들 (크기 순)
            let mut groups: std::collections::BTreeMap<i64, Vec<usize>> = Default::default();
            for s in 0..e.rb.n { let t = rmat(e, s); if t == 0 || e.db.mats[t].kind != K_SOLID || fixed_mat(e, t) || infinite(e, t) { continue; } let g = rgroup(e, s); if g < 0.5 { continue; } groups.entry(g as i64).or_default().push(s); }
            let mut gl: Vec<(i64, Vec<usize>)> = groups.into_iter().filter(|(_, v)| v.len() >= 6).collect();
            gl.sort_by_key(|(_, v)| std::cmp::Reverse(v.len()));
            let (mut good, mut bad) = (0, Vec::new());
            for (g, slots) in gl.iter().take(4) {
                e.read_sync(); sh.after_read(e);
                let now: Vec<usize> = (0..e.rb.n).filter(|&s| rmat(e, s) != 0 && (rgroup(e, s) - *g as f32).abs() < 0.5).collect();
                if now.len() < 6 { continue; }
                let c0 = now.iter().fold([0.0f32; 2], |a, &s| { let p = rpos(e, s); [a[0] + p[0], a[1] + p[1]] }); let c0 = [c0[0] / now.len() as f32, c0[1] / now.len() as f32];
                // 덩어리 중심에 가장 가까운 입자를 누른다
                let &pick = now.iter().min_by(|&&a, &&b| { let (pa, pb) = (rpos(e, a), rpos(e, b)); ((pa[0]-c0[0]).powi(2)+(pa[1]-c0[1]).powi(2)).partial_cmp(&((pb[0]-c0[0]).powi(2)+(pb[1]-c0[1]).powi(2))).unwrap() }).unwrap();
                let at = rpos(e, pick);
                sh.msg = None;
                sh.pointer(e, Some((at[0], at[1])), true, "launch"); tick(e, &mut sh, true);
                let pressed = format!("{:?}", sh.press);
                for k in 1..=4 { let (ddx, ddy) = std::env::var("DIR").ok().and_then(|v| v.split_once(',').map(|(a, b)| (a.parse::<f32>().unwrap(), b.parse::<f32>().unwrap()))).unwrap_or((10.0, -10.0)); sh.pointer(e, Some((at[0] + ddx * k as f32, at[1] + ddy * k as f32)), true, "launch"); tick(e, &mut sh, true); }
                sh.pointer(e, None, false, "launch");
                for _ in 0..10 { tick(e, &mut sh, true); }
                e.read_sync(); sh.after_read(e);
                let after: Vec<usize> = (0..e.rb.n).filter(|&s| rmat(e, s) != 0 && (rgroup(e, s) - *g as f32).abs() < 0.5).collect();
                let c1 = after.iter().fold([0.0f32; 2], |a, &s| { let p = rpos(e, s); [a[0] + p[0], a[1] + p[1]] }); let c1 = [c1[0] / after.len().max(1) as f32, c1[1] / after.len().max(1) as f32];
                let moved = ((c1[0] - c0[0]).powi(2) + (c1[1] - c0[1]).powi(2)).sqrt();
                let name = &e.db.mats[rmat(e, pick)].name;
                if moved > 3.0 && sh.msg.as_ref().is_none_or(|m| m.0.starts_with("고정돼 있던")) { good += 1; } else {
                    // 진단: 시작 자리, 고정 입자 수, 맞닿은 이웃(재질·고정 여부)
                    let pins = now.iter().filter(|&&s| rflags(e, s) & F_PIN != 0).count();
                    let mut nb: Vec<String> = Vec::new();
                    for &s in &now { let p = rpos(e, s); for dy in -1..=1 { for dx in -1..=1 {
                        let Some(o) = sh.at_cell(e, p[0] as i32 + dx, p[1] as i32 + dy) else { continue }; let og = rgroup(e, o); if (og - *g as f32).abs() < 0.5 { continue; }
                        let t = rmat(e, o); let d = format!("{}{}#{}", e.db.mats[t].name, if rflags(e, o) & F_PIN != 0 { "(고정)" } else { "" }, og as i64);
                        if !nb.contains(&d) && nb.len() < 8 { nb.push(d); }
                    } } }
                    bad.push(format!("{name}(덩어리 {g}, {}개, 고정 {pins}, 중심 ({:.0},{:.0}), 누름 {pressed}, 이동 {moved:.1}{}, 이웃 [{}])", now.len(), c0[0], c0[1], sh.msg.as_ref().map(|m| format!(", 안내: {}", m.0)).unwrap_or_default(), nb.join(", ")));
                }
            }
            let pass = bad.is_empty();
            ok &= pass;
            println!("{} {}{}: {}개 쏨{}", if pass { "통과" } else { "실패" }, sc.name, if load { " (저장→불러오기)" } else { "" }, good, if bad.is_empty() { String::new() } else { format!(" · 못 쏜 것: {}", bad.join("; ")) });
        }
    }
    ok
}

/// 시간을 읽기 좋은 단위로: 1초 이상은 초, 그 아래는 ms, 1 ms 아래는 µs
pub fn fmt_time(t: f64) -> String {
    if t >= 1.0 { format!("{t:.3} s") } else if t >= 1e-3 { format!("{:.3} ms", t * 1e3) } else { format!("{:.1} µs", t * 1e6) }
}
