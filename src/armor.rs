// 장갑 관통 계산: 맞았을 때 일어나는 일.
// 기본 충돌(충돌 에너지 → 열, 손상, 결합 끊김, 반응 장갑 기폭, 성형 작약 분류)은 phys.wgsl 접촉 루프에 있고,
// 여기서는 그 위에 실제 관통 시험에서 보이는 현상을 더한다 (armor.wgsl):
//   - 경사 도탄: 입사각이 임계각보다 크면 탄의 법선 속도를 꺾어 튕겨 보낸다 (임계각은 탄 밀도·속도·표적 강도로 정함)
//   - 후면 파편(스폴): 뚫리며 떨어져 나간 장갑 뒷면 입자가 탄 진행 방향으로 원뿔 모양으로 튄다
//   - 충돌 기록: 첫 충돌 지점, 입사각, 도탄, 파편 수를 덩어리(탄)별로 모아 발사 기록에 붙인다
use crate::engine::{Engine, SpawnOpt, F_PIN, MAX_SUB};
use crate::mats::{MatDb, K_SOLID};
use bytemuck::{Pod, Zeroable};
use eframe::wgpu;
use std::cell::RefCell;
use std::collections::HashMap;

/// 속도 단위: 실제 VREAL_KMS km/s = 세부 단계(dt=1)마다 V_REF칸. 엔진의 실제 척도(engine::CELL_M, 세부 단계 = 1/(60·48)초)와 같다.
/// (전에는 칸 1.8 cm·세부 단계 5 µs로 따로 잡아 중력과 시간 척도가 약 70배 어긋났다)
pub const VREAL_KMS: f32 = V_REF * crate::engine::CELL_M * 60.0 * 48.0 / 1000.0;
pub const V_REF: f32 = 0.5;
/// 발사 초속 입력의 끝 (m/s). 게임 제한이 아니라 f32 에너지 계산(속도 제곱)이 넘치지 않는 끝이다
pub const MAX_MS: f32 = 1.0e12;
pub fn ms_to_cells(ms: f32) -> f32 { ms / 1000.0 / VREAL_KMS * V_REF }
pub fn cells_to_ms(c: f32) -> f32 { c / V_REF * VREAL_KMS * 1000.0 }

/// 테이트 꼬리 감속 dv = kdec·Y/ρ·dt (칸/세부단계). Y GPa, ρ g/cm³: Y/ρ (MJ/kg = 1e6 m²/s²)를 칸²/세부단계²로 바꾼 값.
/// 세부단계 dt=1 = 1/(60·48)초 (엔진 중력과 같은 척도)
pub const KDEC: f32 = 1.0e6 * (crate::engine::FRAME_S / 48.0) * (crate::engine::FRAME_S / 48.0) / (crate::engine::CELL_M * crate::engine::CELL_M);
pub const F_SPALL: i32 = 512;
pub const F_JET: i32 = 1024;

// ───────────────────────── 재질 강도 ─────────────────────────
/// (Y 탄으로서의 동적 강도, R 표적으로서의 침투 저항 (GPa), 깨질 때 열·튀는 속도 몫 h).
/// h가 작은 무른 재질(조직·젤)은 밀려난 에너지가 거의 열이 아니라 조직의 움직임이 되고, 조각도 멀리 튀지 않고 탄 길에 좁은 통로만 남긴다. 표에 없으면 내구에서 어림한다.
const STRENGTH: &[(&str, f32, f32, f32)] = &[
    ("STEEL", 1.8, 4.5, 1.0), ("TUNG", 2.0, 6.5, 1.0), ("TITAN", 1.0, 4.0, 1.2), ("CERAMIC", 4.0, 9.0, 0.6),
    ("ADAMANT", 150.0, 300.0, 1.0),   // 지어낸 금속: 다이아몬드(8, 18)보다 한참 위. 텅스텐 탄(밀도 19.3, Y 2)은 ½ρV² + Y > R인 약 5.6 km/s부터 파고든다
    ("CONCRETE", 0.04, 0.35, 0.3), ("STONE", 0.08, 0.6, 0.3), ("LEAD", 0.03, 0.15, 1.0), ("ALUM", 0.3, 1.3, 1.0),
    ("ARAMID", 0.6, 1.0, 0.4), ("COPPER", 0.3, 1.5, 1.0), ("ERA", 0.2, 0.8, 0.5), ("WOOD", 0.05, 0.12, 0.5),
    ("GLASS", 0.4, 1.8, 0.4), ("PLASTIC", 0.05, 0.15, 0.5), ("RUBBER", 0.02, 0.06, 0.3), ("ICE", 0.01, 0.05, 0.2),
    ("METAL", 0.5, 2.0, 1.0), ("HEATC", 0.03, 0.1, 0.3), ("TNT", 0.03, 0.1, 0.3), ("MAGNET", 0.6, 3.0, 1.0),
    ("BONE", 0.1, 0.3, 0.3), ("GEL", 0.002, 0.004, 0.15),
    // 무른 생체 조직: 강도가 MPa 수준이라 권총탄 정도에서는 밀어내는 관성(½ρV²)이 거의 전부다
    ("SKIN", 0.01, 0.02, 0.15), ("FAT", 0.001, 0.002, 0.15), ("MUSCLE", 0.002, 0.005, 0.15), ("CART", 0.01, 0.03, 0.3),
    ("TENDON", 0.03, 0.06, 0.3), ("ORGAN", 0.001, 0.002, 0.15), ("BRAIN", 0.0005, 0.001, 0.15),
    // 인체 조직 2: 눈·혈관·신경은 피부·힘줄 사이, 척수·골수·폐는 뇌·장기 수준. 머리카락은 가닥 사이 공기 때문에 덩어리로는 무르다. 치아는 경도(법랑질 약 3.5 GPa, 상아질 약 0.7 GPa)에서 어림
    ("SCLERA", 0.01, 0.02, 0.15), ("CORNEA", 0.005, 0.01, 0.15), ("LENS", 0.001, 0.002, 0.15), ("VESSEL", 0.005, 0.01, 0.15),
    ("NERVE", 0.005, 0.01, 0.15), ("CORD", 0.0007, 0.0015, 0.15), ("MARROW", 0.0005, 0.001, 0.15), ("TONGUE", 0.002, 0.005, 0.15),
    ("MUCOSA", 0.001, 0.003, 0.15), ("LUNG", 0.0002, 0.0005, 0.15), ("HAIR", 0.001, 0.002, 0.3),
    ("ENAMEL", 0.3, 1.4, 0.3), ("DENTIN", 0.15, 0.5, 0.3),
];
pub fn strength_table(db: &MatDb) -> Vec<[f32; 4]> {
    let mut t: Vec<[f32; 4]> = (0..db.mats.len()).map(|m| {
        let hp = db.table[(m * db.mtw) * 4 + 2].min(1000.0).max(1.0);
        let r = hp * 0.02; [r * 0.25, r, 1.0, 0.0]
    }).collect();
    for (k, y, r, h) in STRENGTH { if let Some(&id) = db.ids.get(*k) { t[id] = [*y, *r, *h, 0.0]; } }
    // 표에 없는 재질은 열·튀는 몫 1 (금속처럼)
    for row in t.iter_mut() { if row[2] <= 0.0 { row[2] = 1.0; } }
    // 넷째 칸: 비열 kJ/kg·K (충격열 ΔT = 1000·e[MJ/kg] / c). 고체 대부분은 부피 열용량 ≈ 2.5 J/cm³·K, 물기 많은 조직·젤은 3.5
    for m in 0..db.mats.len() {
        let rho = db.table[(m * db.mtw) * 4 + 1].max(0.05);
        t[m][3] = (2.5 / rho).clamp(0.13, 4.2);
    }
    for (k, c) in [("STEEL", 0.49), ("METAL", 0.49), ("TUNG", 0.134), ("LEAD", 0.129), ("COPPER", 0.385), ("ALUM", 0.9), ("TITAN", 0.52),
                   ("SKIN", 3.5), ("FAT", 2.3), ("MUSCLE", 3.5), ("ORGAN", 3.6), ("BRAIN", 3.6), ("CART", 3.5), ("TENDON", 3.5), ("BONE", 1.3), ("GEL", 3.8),
                   // IT'IS 조직 물성 v4.1 (법랑질·상아질·머리카락은 문헌 값)
                   ("SCLERA", 4.2), ("CORNEA", 3.6), ("LENS", 3.1), ("VITREOUS", 4.05), ("ENAMEL", 0.75), ("DENTIN", 1.17), ("VESSEL", 3.3),
                   ("NERVE", 3.6), ("CORD", 3.6), ("CSF", 4.1), ("MARROW", 2.7), ("TONGUE", 3.4), ("MUCOSA", 3.15), ("LUNG", 3.9), ("HAIR", 1.5)] {
        if let Some(&id) = db.ids.get(k) { t[id][3] = c; }
    }
    // 열이 되는 몫: 무른 조직은 밀려나는 움직임(h)으로, 잘 깨지는 재질은 균열·조각 운동으로 에너지가 가서 거의 데워지지 않는다.
    // 셰이더는 ΔT = η·e·1000 / st.w 로 쓰니 st.w = 비열 ÷ 몫
    for m in 0..db.mats.len() { if t[m][2] < 0.5 { t[m][3] /= t[m][2].max(0.05); } }
    for k in ["GLASS", "CERAMIC", "STONE", "CONCRETE", "ICE", "BONE", "ENAMEL", "DENTIN"] { if let Some(&id) = db.ids.get(k) { t[id][3] /= 0.1; } }
    if let Some(&d) = db.el.get("DIAMOND") { t[d] = [8.0, 18.0, 0.5, 0.5 / 0.1]; }
    // 열화 우라늄 합금(U-0.75Ti): 동적 강도는 텅스텐 합금과 같게, 표적으로서는 조금 무르게. 비열 0.116 kJ/kg·K (du.rs)
    if let Some(&d) = db.ids.get("DU") { t[d] = [2.0, 5.5, 1.0, 0.116]; }
    t
}

// ───────────────────────── GPU 패스 ─────────────────────────
fn e(b: u32, r: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: b, resource: r } }
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct AU { count: u32, step: i32, seed: f32, vmax: f32, vreal: f32, kric: f32, kdec: f32, jet: f32, vmin: f32, jetlen: f32, vanish: f32, krig: f32, dt: f32, p0: f32, p1: f32, p2: f32, shg: f32, shk: f32, sh0: f32, sh1: f32 }
const AU_STRIDE: u64 = 256;

/// 계수. vreal은 vmax(칸/세부단계)를 실제 km/s로 본 값
pub struct ArmorK { pub on: bool, /// 화면 표시(처음 맞은 자리 노란 원, 후면 파편 빨간 원). 기본은 끔
    pub marks: bool, pub vreal: f32, pub kric: f32, pub kdec: f32, pub jet: f32, pub vmin_kms: f32, pub jetlen: f32, pub vanish: f32, pub krig: f32,
    /// 표적이 물러날 확률 U/V에 곱하는 보정 (격자 만남이 탄 머리를 실제보다 자주 깎는 만큼)
    pub kbal: f32, }
impl Default for ArmorK { fn default() -> Self { ArmorK { on: true, marks: false, vreal: VREAL_KMS, kric: 10.5, kdec: KDEC, jet: 4.0, vmin_kms: 0.3, jetlen: 2.0, vanish: 0.0, krig: 6.0, kbal: 1.0 } } }

pub struct ArmorGpu { p: wgpu::ComputePipeline, g: Vec<wgpu::BindGroup>, pa: wgpu::ComputePipeline, ga: wgpu::BindGroup, _aflag: wgpu::Buffer, ub: wgpu::Buffer, pub k: ArmorK, step: i32, notes: RefCell<Notes>, pub snap: wgpu::Buffer }
impl ArmorGpu {
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, consts: &str, db: &MatDb, mat: &wgpu::Buffer, st: &wgpu::Buffer, grid: &wgpu::Buffer, xfer: &wgpu::Buffer, lst: &wgpu::Buffer) -> Self {
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("armor"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{}", include_str!("shaders/armor.wgsl")).into()) });
        let p = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("armor"), layout: None, module: &m, entry_point: Some("main"), compilation_options: Default::default(), cache: None });
        let tab = strength_table(db);
        let sb = d.create_buffer(&wgpu::BufferDescriptor { label: Some("armor_str"), size: (tab.len() * 16) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        q.write_buffer(&sb, 0, bytemuck::cast_slice(&tab));
        let ub = d.create_buffer(&wgpu::BufferDescriptor { label: Some("armor_u"), size: AU_STRIDE * MAX_SUB as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        // 이웃 읽기용 사본: armor는 자기 입자를 제자리에서 고치므로 이웃을 cur에서 읽으면 이미 고쳐진 값인지가 실행마다 달랐다
        let snap = d.create_buffer(&wgpu::BufferDescriptor { label: Some("armor_snap"), size: st.size(), usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        // ARM_OUT: 고친 칸 표시 (입자마다 u32, 0으로 시작하고 aapply가 다시 0으로)
        let aflag = d.create_buffer(&wgpu::BufferDescriptor { label: Some("armor_aflag"), size: st.size() / 32, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let g = (0..MAX_SUB).map(|s| d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("armor"), layout: &p.get_bind_group_layout(0), entries: &[
            e(0, mat.as_entire_binding()), e(1, st.as_entire_binding()), e(2, grid.as_entire_binding()), e(3, sb.as_entire_binding()),
            e(4, wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &ub, offset: s as u64 * AU_STRIDE, size: wgpu::BufferSize::new(std::mem::size_of::<AU>() as u64) })),
            e(5, xfer.as_entire_binding()), e(6, snap.as_entire_binding()), e(7, aflag.as_entire_binding()), e(8, lst.as_entire_binding()),
        ] })).collect();
        let pa = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("armor_apply"), layout: None, module: &m, entry_point: Some("aapply"), compilation_options: Default::default(), cache: None });
        let mut ents = vec![
            e(1, st.as_entire_binding()), e(4, wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &ub, offset: 0, size: wgpu::BufferSize::new(std::mem::size_of::<AU>() as u64) })),
            e(6, snap.as_entire_binding()), e(7, aflag.as_entire_binding()),
        ];
        // aapply는 EDIAG 진단으로 재질 표·lst를 읽는다 (EDIAG가 false 상수여도 셰이더 자동 배치에 남는다)
        ents.push(e(0, mat.as_entire_binding())); ents.push(e(8, lst.as_entire_binding()));
        let ga = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("armor_apply"), layout: &pa.get_bind_group_layout(0), entries: &ents });
        Self { p, g, pa, ga, _aflag: aflag, ub, k: ArmorK::default(), step: 0, notes: Default::default(), snap }
    }
    /// 프레임마다 한 번: 세부 단계별 상수를 올린다
    /// dt: 물리 세부 단계 시간 간격 (0이거나 1 이상이면 1). 감속과 만남 판정을 dt에 맞춘다
    pub fn prepare(&mut self, q: &wgpu::Queue, subs: usize, nv: u32, seed: f32, dt: f32) {
        let vmax = V_REF;
        let dt = if dt <= 0.0 || dt >= 1.0 { 1.0 } else { dt };
        let k = &self.k;
        let mut bytes = vec![0u8; AU_STRIDE as usize * subs];
        for s in 0..subs {
            self.step = self.step.wrapping_add(1);
            let u = AU { count: nv, step: self.step, seed: seed + s as f32 * 0.137, vmax, vreal: k.vreal, kric: k.kric, kdec: k.kdec, jet: k.jet, vmin: k.vmin_kms / k.vreal * vmax, jetlen: k.jetlen, vanish: k.vanish, krig: k.krig, dt, p0: k.kbal, p1: std::env::var("ARM_DBG").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0), p2: std::env::var("ARM_LAT").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0), shg: 0.0, shk: 0.0, sh0: 0.0, sh1: 0.0 };
            let o = s * AU_STRIDE as usize; bytes[o..o + std::mem::size_of::<AU>()].copy_from_slice(bytemuck::bytes_of(&u));
        }
        q.write_buffer(&self.ub, 0, &bytes);
    }
    /// 세부 단계마다: 격자 다음, 물리 앞 (같은 계산 패스 안)
    pub fn dispatch(&self, cp: &mut wgpu::ComputePass<'_>, s: usize, wg: u32) {
        if !self.k.on { return; }
        cp.set_pipeline(&self.p); cp.set_bind_group(0, &self.g[s], &[]); cp.dispatch_workgroups(wg, 1, 1);
        if crate::engine::arm_out() { cp.set_pipeline(&self.pa); cp.set_bind_group(0, &self.ga, &[]); cp.dispatch_workgroups(wg, 1, 1); }
    }
}

// ───────────────────────── 시험 장면 ─────────────────────────
// 장면은 칸 지도에 먼저 그리고(뒤에 그린 것이 덮어씀) 마지막에 한꺼번에 만든다. 겹쳐 만들면 서로 밀어내며 터진다.
#[derive(Default)]
pub struct Canvas { cells: std::collections::BTreeMap<(i32, i32), (usize, f32, bool)> }
impl Canvas {
    pub fn put(&mut self, x: i32, y: i32, t: usize, g: f32, pin: bool) { self.cells.insert((x, y), (t, g, pin)); }
    /// 사각형. g가 없으면 고체는 새 덩어리
    pub fn rect(&mut self, e: &mut Engine, x0: i32, y0: i32, x1: i32, y1: i32, k: &str, pin: bool, g: Option<f32>) -> f32 {
        let t = e.db.id(k); let solid = e.db.mats[t].kind == K_SOLID && !e.db.mats[t].pin;
        let g = g.unwrap_or_else(|| if solid { e.new_group() } else { 0.0 });
        for y in y0.max(0)..=y1.min(e.h as i32 - 1) { for x in x0.max(0)..=x1.min(e.w as i32 - 1) { self.put(x, y, t, g, pin); } }
        g
    }
    /// 기울어진 판: 앞면 가운데 (cx, cy), 앞면 법선이 왼쪽(-x)에서 위로 ang도 돌아간 방향, 두께 t, 높이 len
    pub fn plate(&mut self, e: &mut Engine, cx: f32, cy: f32, ang_deg: f32, t: f32, len: f32, k: &str, pin: bool, g: Option<f32>) -> f32 {
        let m = e.db.id(k); let solid = e.db.mats[m].kind == K_SOLID && !e.db.mats[m].pin;
        let g = g.unwrap_or_else(|| if solid { e.new_group() } else { 0.0 });
        let a = ang_deg.to_radians();
        // 판 안쪽 방향 (법선의 반대) 과 판을 따라가는 방향
        let inn = [a.cos(), a.sin()];
        let along = [-a.sin(), a.cos()];
        let r = (t + len) as i32 + 2;
        for y in (cy as i32 - r)..=(cy as i32 + r) { for x in (cx as i32 - r)..=(cx as i32 + r) {
            let (px, py) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let d = px * inn[0] + py * inn[1]; let s = px * along[0] + py * along[1];
            // PROBE_PIN=edge: 판 양 끝 3칸만 고정 (가운데는 휘고 밀릴 수 있게)
            // PROBE_PIN=dot: 판 양 끝 가운데 한 칸씩만 고정 (핀 몇 개로 단 물체)
            let pp = std::env::var("PROBE_PIN").unwrap_or_default();
            let pin_here = pin && match pp.as_str() { "edge" => s.abs() > len * 0.5 - 3.0, "dot" => s.abs() > len * 0.5 - 1.5 && (d - t * 0.5).abs() < 0.6, _ => true };
            if d >= 0.0 && d < t && s.abs() <= len * 0.5 && x >= 0 && y >= 0 && x < e.w as i32 && y < e.h as i32 { self.put(x, y, m, g, pin_here); }
        } }
        g
    }
    pub fn finish(self, e: &mut Engine) {
        // PROBE_ORDER=n: 입자 번호 순서를 섞는다 (n은 씨앗, 번호 순서에 결과가 얼마나 흔들리는지 보기)
        let mut cells: Vec<_> = self.cells.into_iter().collect();
        if let Some(sd) = std::env::var("PROBE_ORDER").ok().and_then(|v| v.parse::<u64>().ok()) { let mut r = sd.wrapping_mul(0x9E3779B97F4A7C15) | 1; for i in (1..cells.len()).rev() { r ^= r << 13; r ^= r >> 7; r ^= r << 17; cells.swap(i, (r % (i as u64 + 1)) as usize); } }
        for ((x, y), (t, g, pin)) in cells { e.spawn(x as f32 + 0.5, y as f32 + 0.5, t, SpawnOpt { group: g, flags: if pin { F_PIN } else { 0 }, ..Default::default() }); }
    }
}

// ───────────────────────── 자동 시험 (창 없이) ─────────────────────────
// ARMOR_PROBE=1 ./shardlab  (PROBE_CASE=rod|shot|heat|lead, PROBE_ANG=0, PROBE_T=6, PROBE_MS=1800 (초속 m/s), PROBE_WALL=틈 PROBE_WALLMAT=STEEL|WALL, PROBE_DROP=높이 (발사 없이 떨어뜨리기), PROBE_PLATE=STEEL)
thread_local! { static HP_T0: std::cell::RefCell<Vec<f32>> = std::cell::RefCell::new(Vec::new()); static HP_KE0: std::cell::RefCell<f32> = std::cell::RefCell::new(0.0); }
thread_local! { static PGRP: std::cell::RefCell<Vec<usize>> = std::cell::RefCell::new(Vec::new()); }
pub fn probe(e: &mut Engine) {
    let env = |k: &str, d: f32| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let case = std::env::var("PROBE_CASE").unwrap_or("rod".into());
    if std::env::var("PROBE_MATS").is_ok() { let w = e.db.mtw * 4; for m in &e.db.mats { let r = &e.db.table[m.id * w..]; if r[4] > 0.0 || ["MUSCLE","BONE","SKIN","LEAD","FAT","ORGAN"].iter().any(|k| e.db.ids.get(*k) == Some(&m.id)) { println!("{} kind={} rho={} hp={} strain={} yield={} soft={}", m.name, m.kind, r[1], r[2], r[3], r[4], r[23]); } } return; }
    let ang = env("PROBE_ANG", 0.0); let th = env("PROBE_T", 6.0); let vk = env("PROBE_V", 1.0);
    let plate_mat = std::env::var("PROBE_PLATE").unwrap_or("STEEL".into());
    if std::env::var("ARMOR_OFF").is_ok() { e.armor.k.on = false; }
    e.armor.k.vanish = env("PROBE_VANISH", e.armor.k.vanish);
    e.armor.k.krig = env("PROBE_KRIG", e.armor.k.krig);
    e.armor.k.kdec = env("PROBE_KDEC", e.armor.k.kdec);
    e.armor.k.jetlen = env("PROBE_JETLEN", e.armor.k.jetlen);
    e.armor.k.kbal = env("PROBE_KBAL", e.armor.k.kbal);
    e.armor.k.kric = env("PROBE_KRIC", e.armor.k.kric);
    e.armor.k.vmin_kms = env("PROBE_VMIN", e.armor.k.vmin_kms);
    let (w, h) = (e.w as i32, e.h as i32);
    let mut cv = Canvas::default();
    cv.rect(e, 0, h - 4, w - 1, h - 1, "WALL", false, None);
    let (px, py) = (env("PROBE_PX", 200.0), env("PROBE_PY", (h / 2) as f32));
    // PROBE_HEAD=R: 판 대신 바닥에 놓인 둥근 머리 (피부 3칸, 뼈 5칸, 안은 뇌; 각각 따로 덩어리). 공 높이 PROBE_BALLY(바닥 위)
    let head_r = env("PROBE_HEAD", 0.0);
    // PROBE_HULL=all|bottom|none: 판 대신 전차 차체 단면 같은 속 빈 상자(두께 PROBE_T, 앞 위는 비스듬한 장갑)를 한 덩어리로. 값은 핀 박는 곳
    let hull = std::env::var("PROBE_HULL").ok();
    let plate = if head_r > 0.0 {
        let (cx, cy) = (px + head_r, (h - 5) as f32 - head_r - env("PROBE_LIFT", 0.0));
        let (sk, bo, br) = match std::env::var("PROBE_HEADMAT") { Ok(m) => { let i = e.db.id(&m); (i, i, i) } Err(_) => (e.db.id("SKIN"), e.db.id("BONE"), e.db.id("BRAIN")) };
        let (gs, gb, gr) = if std::env::var("PROBE_HEAD1").is_ok() { let g = e.new_group(); (g, g, g) } else { (e.new_group(), e.new_group(), e.new_group()) };
        let r = head_r as i32;
        for y in -r..=r { for x in -r..=r { let d = ((x * x + y * y) as f32).sqrt(); if d > head_r { continue; }
            let (m, g) = if d > head_r - 3.0 { (sk, gs) } else if d > head_r - 8.0 { (bo, gb) } else { (br, gr) };
            cv.put(cx as i32 + x, cy as i32 + y, m, g, std::env::var("PROBE_HEADPIN").is_ok()); } }
        gr
    } else if hull.as_deref() == Some("tank") {
        // PROBE_HULL=tank: 손으로 그린 것 같은 얇은 선 전차 (차체·경사판·포탑·포신·바퀴 다섯, 두께 PROBE_T, 모두 한 덩어리). 바퀴 아래만 고정
        let m = e.db.id(&plate_mat); let gh = e.new_group(); let t = th as i32; let (x0, x1, y0h, y1h) = (px as i32, px as i32 + 130, py as i32 - 15, py as i32 + 20);
        // 시험(질량 비교): PROBE_TANKPIN=1이면 차체 전부 고정(무한 질량), PROBE_BALLAST=재질 이름이면 차체 안 아래쪽 PROBE_BALLAST_ROWS칸(기본 8)을 그 재질로 채워 같은 덩어리로 (엔진·탄약 같은 속 무게)
        let tpin = std::env::var("PROBE_TANKPIN").is_ok();
        let bal = std::env::var("PROBE_BALLAST").ok().map(|n| e.db.id(&n)); let brows = std::env::var("PROBE_BALLAST_ROWS").ok().and_then(|v| v.parse::<i32>().ok()).unwrap_or(8);
        let mut putm = |x: i32, y: i32, mm: usize, pin: bool| cv.put(x, y, mm, gh, pin || tpin);
        for y in y0h..=y1h { for x in x0..=x1 {
            let slope = y < py as i32 - 5; let xs = if slope { x0 + (py as i32 - 5 - y) } else { x0 };
            let wall = (x >= xs && x < xs + t) || x > x1 - t || y < y0h + t || y > y1h - t;
            if wall && x >= xs { putm(x, y, m, false); }
            else if let Some(bm) = bal { if x >= xs + t + 2 && x <= x1 - t - 2 && y > y1h - t - brows && y <= y1h - t { putm(x, y, bm, false); } }
        } }
        let mut put = |x: i32, y: i32, pin: bool| putm(x, y, m, pin);
        // 포탑: 차체 위 상자, 포신: 포탑 앞에서 쏘는 쪽으로 (탄 길보다 위)
        let (tx0, tx1, ty0, ty1) = (x0 + 35, x0 + 90, y0h - 18, y0h);
        for y in ty0..=ty1 { for x in tx0..=tx1 { if x < tx0 + t || x > tx1 - t || y < ty0 + t { put(x, y, false); } } }
        for y in (ty0 + 5)..(ty0 + 5 + t) { for x in (tx0 - 55)..tx0 { put(x, y, false); } }
        // 바퀴: 차체 아래 원 다섯 (테두리 두께 t), 맨 아래 칸 고정
        for k in 0..5 { let (cx, cy, r) = (x0 + 13 + k * 26, y1h + 8, 8.0f32);
            for y in (cy - 9)..=(cy + 9) { for x in (cx - 9)..=(cx + 9) { let dd = (((x - cx) * (x - cx) + (y - cy) * (y - cy)) as f32).sqrt(); if dd <= r && dd > r - t as f32 { put(x, y, y >= cy + 7); } } }
            for y in y1h..(cy - 7) { for x in (cx - 1)..=(cx + 1) { put(x, y, false); } } }
        gh
    } else if hull.as_deref() == Some("drawn") {
        // PROBE_HULL=drawn: 붓으로 그린 듯 두께가 들쭉날쭉한 선(반지름 th/2 ± 1칸)으로 차체 테두리·칸막이·대각 버팀대·포탑. 한 덩어리, 바닥 두 점 고정
        let m = e.db.id(&plate_mat); let gh = e.new_group(); let (ox, oy) = (px, py);
        let mut seed = 12345u32; let mut rnd = move || { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; (seed as f32 / u32::MAX as f32) };
        let mut cells = std::collections::HashSet::new();
        let pts: [(f32, f32, f32, f32); 9] = [
            (0.0, 5.0, 22.0, -15.0), (22.0, -15.0, 125.0, -12.0), (125.0, -12.0, 130.0, 22.0), (130.0, 22.0, 3.0, 20.0), (3.0, 20.0, 0.0, 5.0),
            (70.0, -13.0, 68.0, 21.0), (70.0, 20.0, 125.0, -11.0), (40.0, -14.0, 45.0, -32.0), (45.0, -32.0, 95.0, -30.0) ];
        let mut segs: Vec<(f32, f32, f32, f32)> = pts.to_vec(); segs.push((95.0, -30.0, 98.0, -13.0));
        for (ax, ay, bx, by) in segs { let len = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt(); let n = (len * 2.0) as i32 + 1;
            let mut r = th * 0.5; for k in 0..=n { let f = k as f32 / n as f32; r = (r + (rnd() - 0.5) * 0.6).clamp(th * 0.5 - 1.0, th * 0.5 + 1.0).max(0.8);
                let (cx, cy) = (ox + ax + (bx - ax) * f, oy + ay + (by - ay) * f); let ri = r.ceil() as i32;
                for dy in -ri..=ri { for dx in -ri..=ri { if ((dx * dx + dy * dy) as f32) <= r * r { cells.insert(((cx + 0.5) as i32 + dx, (cy + 0.5) as i32 + dy)); } } } } }
        let ymax = cells.iter().map(|c| c.1).max().unwrap_or(0);
        let mut np = 0; for &(x, y) in cells.iter() { let pin = y >= ymax - th.ceil() as i32 && ((x - ox as i32) < 14 || (x - ox as i32) > 116); np += pin as i32; cv.put(x, y, m, gh, pin); }
        eprintln!("그린 차체: {}칸, 고정 {np}칸", cells.len());
        gh
    } else if let Some(hp) = hull.as_deref() {
        // PROBE_HULL=big: 탄보다 훨씬 큰 차체(기본 폭 170 × 높이 100, PROBE_HULLW·PROBE_HULLH), 앞벽은 곧게(PROBE_HULLSLOPE=1이면 경사), 바닥 양 끝 고정
        let big = hp == "big";
        let (hw, hh) = if big { (env("PROBE_HULLW", 170.0) as i32, env("PROBE_HULLH", 100.0) as i32 / 2) } else { (130, 25) };
        let sloped = !big || std::env::var("PROBE_HULLSLOPE").is_ok();
        let m = e.db.id(&plate_mat); let gh = e.new_group(); let t = th as i32; let (x0, x1, y0h, y1h) = (px as i32, px as i32 + hw, py as i32 - hh, py as i32 + hh);
        for y in y0h..=y1h { for x in x0..=x1 {
            let slope = sloped && y < py as i32 - 5;   // 앞 위 경사판: 위로 갈수록 뒤로
            let xs = if slope { x0 + (py as i32 - 5 - y) } else { x0 };
            let wall = (x >= xs && x < xs + t) || x > x1 - t || y < y0h + t || y > y1h - t;
            if !wall || x < xs { continue; }
            let pin = match hp { "all" => true, "bottom" | "big" => y > y1h - t && (x < x0 + 6 || x > x1 - 6), _ => false };
            cv.put(x, y, m, gh, pin);
        } }
        gh
    } else { cv.plate(e, px, py, ang, th, 70.0, &plate_mat, std::env::var("PROBE_PIN").map(|v| v != "none").unwrap_or(true), None) };
    let py = if head_r > 0.0 { (h - 5) as f32 - env("PROBE_BALLY", head_r) - env("PROBE_LIFT", 0.0) } else { py };
    // PROBE_SKULL=n: 판 앞에 뼈 n칸 (머리 단면처럼 두개골 뒤 뇌). PROBE_SKULLMAT로 재질 바꿈
    let skull = env("PROBE_SKULL", 0.0); if skull > 0.0 { cv.plate(e, px - skull, py, ang, skull, 70.0, &std::env::var("PROBE_SKULLMAT").unwrap_or("BONE".into()), std::env::var("PROBE_PIN").map(|v| v != "none").unwrap_or(true), None); }
    // PROBE_SKIN=n: 맨 앞에 피부 n칸
    let skin = env("PROBE_SKIN", 0.0); if skin > 0.0 { cv.plate(e, px - skull - skin, py, ang, skin, 70.0, "SKIN", std::env::var("PROBE_PIN").map(|v| v != "none").unwrap_or(true), None); }
    let y0 = py as i32;
    let g = match case.as_str() {
        "shot" => { let g = cv.rect(e, 150, y0 - 3, 165, y0 + 2, "STEEL", true, None); cv.rect(e, 166, y0 - 2, 167, y0 + 1, "STEEL", true, Some(g)); g }
        "lead" => cv.rect(e, 150, y0 - 3, 165, y0 + 2, "LEAD", true, None),
        // 구리 탄 (납과 같은 크기): 뭉개짐·버섯 모양 비교용
        "copper" => cv.rect(e, 150, y0 - 3, 165, y0 + 2, "COPPER", true, None),
        "cupistol" => cv.rect(e, 158, y0 - 1, 160, y0, "COPPER", true, None),
        // 큰 강철 공 (반지름 PROBE_BALLR칸, 오른쪽 끝 166칸): 느리고 무거운 둔기가 머리를 짓누르고 미는지 본다
        "ball" => { let r = env("PROBE_BALLR", 20.0) as i32; let m = e.db.id("STEEL"); let gb = e.new_group(); for dy in -r..=r { for dx in -r..=r { if dx * dx + dy * dy <= r * r { cv.put(env("PROBE_BALLX", 166.0) as i32 - r + dx, y0 + dy, m, gb, false); } } } gb }
        // 큰 포탄: 굵은 강철 몸통 + 뾰족한 머리 (느리고 무거운 탄이 판을 휘고 찢는지 본다)
        "shell" => { let g = cv.rect(e, 130, y0 - 6, 160, y0 + 5, "STEEL", true, None); for k in 0..6 { cv.rect(e, 161 + k, y0 - 5 + k, 161 + k, y0 + 4 - k, "STEEL", true, Some(g)); } g }
        // 큰 포탄(시험 PROBE_CASE=bigshell): 지름 24칸(약 26 cm), 몸 56칸 + 뾰족한 머리 12칸. 기준 영상의 함포탄급처럼 판을 판째로 휘고 찢는지 보기
        "bigshell" => { let g = cv.rect(e, 100, y0 - 12, 155, y0 + 11, "STEEL", true, None); for k in 0..12 { cv.rect(e, 156 + k, y0 - 11 + k, 156 + k, y0 + 10 - k, "STEEL", true, Some(g)); } g }
        // 복합 탄: 따로 그린 강철 피갑과 텅스텐 심 (덩어리가 둘). 발사 도구로 누른 물체를 쏘면 하나로 묶여야 한다
        "combo" => { cv.rect(e, 150, y0 - 3, 165, y0 + 2, "STEEL", false, None); cv.rect(e, 152, y0 - 1, 167, y0, "TUNG", false, None) }
        "heat" => { let g = cv.rect(e, 150, y0 - 2, 163, y0 + 2, "STEEL", true, None); cv.rect(e, 164, y0 - 2, 166, y0 + 2, "HEATC", true, Some(g)); g }
        "du" => cv.rect(e, 134, y0 - 1, 167, y0 + 1, "DU", true, None),
        // 권총탄 크기에 가까운 작은 납 탄 (3×2칸, 약 70 g: 입자 하나가 1 cm³라 실제 9 mm 탄보다 크다)
        "pistol" => cv.rect(e, 158, y0 - 1, 160, y0, "LEAD", true, None),
        "steelrod" => cv.rect(e, 134, y0 - 1, 167, y0 + 1, "STEEL", true, None),
        // 대포 포탄 (scenes.rs 화약 대포와 같은 8×6칸 강철, 374 g)
        "cball" => cv.rect(e, 160, y0 - 3, 167, y0 + 2, "STEEL", true, None),
        _ => cv.rect(e, 134, y0 - 1, 167, y0 + 1, "TUNG", true, None),
    };
    // PROBE_WALL=틈: 판 뒤에 고정된 강철 벽(두께 PROBE_WALLT)을 세워 파편이 벽을 넘어가는지 센다
    let wall_gap = env("PROBE_WALL", -1.0); let wall_t = env("PROBE_WALLT", 10.0);
    let wall_x0 = (px + th + wall_gap).round() as i32; let wall_x1 = wall_x0 + wall_t as i32 - 1;
    let wall_mat = std::env::var("PROBE_WALLMAT").unwrap_or("STEEL".into());
    let wall_pin = env("PROBE_WALLPIN", 1.0) > 0.5; let wall_diag = env("PROBE_WALLDIAG", 0.0);
    if wall_gap >= 0.0 {
        if wall_diag == 0.0 { cv.rect(e, wall_x0, 0, wall_x1, h - 5, &wall_mat, wall_pin, None); }
        else {
            // 비스듬한 벽: 한 줄 내려갈 때마다 wall_diag칸 옆으로 (한 칸 두께도 대각선으로 이어지게 칸을 채운다)
            let m = e.db.id(&wall_mat); let gw = if e.db.mats[m].kind == K_SOLID && !e.db.mats[m].pin { e.new_group() } else { 0.0 };
            for y in 0..(h - 4) { let xs = wall_x0 as f32 + (y - y0) as f32 * wall_diag; for k in 0..(wall_t as i32 + 1) { let x = xs.floor() as i32 + k; if x >= 0 && x < w { cv.put(x, y, m, gw, wall_pin); } } }
        }
    }
    // PROBE_CATCH=1: 오른쪽 끝에 고정된 두꺼운 젤 받이 (지나간 탄이 세상 끝 벽에 튕겨 되돌아와 장면을 다시 치지 않게)
    // PROBE_STOP=1: 오른쪽 끝 탄 높이에 고정된 강철 받이 (30칸, 위아래 ±40칸): 지나간 탄이 세상 끝 벽에서 튕겨 돌아와 차체를 다시 치는 것 막기
    if std::env::var("PROBE_STOP").is_ok() { cv.rect(e, w - 50, py as i32 - 40, w - 20, py as i32 + 40, "STEEL", true, None); }
    if std::env::var("PROBE_CATCH").is_ok() { cv.rect(e, w - 90, 0, w - 2, h - 5, "MUSCLE", true, None); }
    cv.finish(e);
    let mut wall_cross_max = 0usize; let mut wall_holed = false;
    // 본드가 다 생긴 뒤에 읽어야 덩어리가 쪼개진 것으로 오해하지 않는다
    // 탄은 잠깐 고정해 두고 (본드가 생기도록) 한 프레임 돌린다
    e.frame(true, false); e.read_sync(); e.frame(true, false); e.read_sync();
    // 벽 입자와 처음부터 벽 너머에 있던 입자(바닥) 자리는 세지 않는다
    let wall_slots: std::collections::HashSet<usize> = if wall_gap >= 0.0 { (0..e.rb.n).filter(|&s| { let p = e.rb.data[s * 8]; e.rb.data[s * 8 + 1][0] > 0.5 && p[0] >= wall_x0 as f32 + (p[1] - y0 as f32) * wall_diag - 0.5 }).collect() } else { Default::default() };
    // 덩어리 번호는 첫 단계에서 다시 매겨질 수 있으니 자리로 다시 찾는다
    let g = e.particle_at(160.5, y0 as f32 + 0.5).map(|s| e.rb.data[s * 8 + 2][0]).unwrap_or(g);
    let plate = if head_r > 0.0 { plate } else { e.particle_at(px + inn0(ang) * 2.0, py).map(|s| e.rb.data[s * 8 + 2][0]).unwrap_or(plate) };
    // PROBE_CLUSTER=n: 판을 n칸 조각 덩어리로 나눠 (결합으로만 이어져) 판째로 휘게 하는 실험
    // PROBE_CLUSTER=0: 판을 덩어리 없이 결합으로만 잇는다 (bondfix가 결합 전체를 맞춤)
    if std::env::var("PROBE_CLUSTER").as_deref() == Ok("0") { e.ungroup(plate); println!("판 덩어리 풀기"); e.frame(true, false); e.read_sync(); } else
    if let Some(n) = std::env::var("PROBE_CLUSTER").ok().and_then(|v| v.parse::<f32>().ok()) { let k = e.cluster_group(plate, n); println!("판 조각 {k}개"); e.frame(true, false); e.read_sync(); }
    // 판 휨 자동 조각내기(JOINT_AUTO)는 고정된 판이 가만히 있어야 나눈다: 쏘기 전에 기다린다 (게임에서 판을 그려 두고 쏘는 것과 같게)
    // 끔도 같이 기다린다: 켬만 기다리면 켬·끔이 다른 상태(바닥에 앉은 전차 대 떨어지는 전차)에서 맞아 비교가 안 된다 (PROBE_WAIT_OLD=1이면 켬만)
    if e.joint_auto || std::env::var("PROBE_WAIT_OLD").is_err() { for _ in 0..30 { e.frame(true, false); e.read_sync(); } }
    // PROBE_SETTLE=n: 쏘기 전에 n프레임 그대로 둔다 (게임에서 물체를 놓아 두고 나중에 쏘는 것과 같게: 발사 렉 재기)
    for _ in 0..env("PROBE_SETTLE", 0.0) as i32 { e.frame(true, false); e.read_sync(); }
    if std::env::var("PROBE_DBG").is_ok() {
        let tg = e.db.id("TUNG"); let mut gs: HashMap<i64, usize> = HashMap::new();
        for s in 0..e.rb.n { if e.rb.data[s * 8 + 1][0] as usize == tg { *gs.entry(e.rb.data[s * 8 + 2][0] as i64).or_default() += 1; } }
        println!("tung groups {gs:?} g={g}");
    }
    let v = ms_to_cells(env("PROBE_MS", 1800.0)); let _ = vk;
    let mut g = g;
    if case == "combo" {
        // 발사 도구를 그대로 쓴다: 피갑을 눌러 오른쪽으로 끌었다 놓기
        let mut sh = crate::shoot::Shooter::default(); sh.speed_ms = cells_to_ms(v);
        sh.after_read(e);
        { let mut gs: HashMap<i64, (usize, String)> = HashMap::new(); for s in 0..e.rb.n { if e.rb.data[s * 8 + 1][0] > 0.5 { let p = e.rb.data[s * 8]; if p[0] > 140.0 && p[0] < 185.0 && (p[1] - y0 as f32).abs() < 6.0 { let en = gs.entry(e.rb.data[s * 8 + 2][0] as i64).or_default(); en.0 += 1; en.1 = e.db.mats[e.rb.data[s * 8 + 1][0] as usize].name.clone(); } } } println!("쏘기 전 덩어리 {gs:?}"); }
        sh.pointer(e, Some((157.5, y0 as f32 - 2.5)), true, "launch");
        sh.pointer(e, Some((187.5, y0 as f32 - 2.5)), false, "launch");
        e.frame(true, false); e.read_sync();
        let gs: std::collections::BTreeSet<i64> = (0..e.rb.n).filter(|&s| { let p = e.rb.data[s * 8]; e.rb.data[s * 8 + 1][0] > 0.5 && p[0] > 140.0 && p[0] < 185.0 && (p[1] - y0 as f32).abs() < 6.0 }).map(|s| e.rb.data[s * 8 + 2][0] as i64).collect();
        if let Some(&k) = gs.iter().next() { g = k as f32; }
        println!("복합 탄: 덩어리 번호 {gs:?}, 쏜 덩어리 {g}, 마지막 발사 {:?}", sh.last);
    } else {
    // 탄 입자에 속도를 준다: 다시 만들어 넣지 않고, 발사 요청(덩어리 통째로)을 쓴다
    e.launch = Some(crate::engine::Launch { kind: 1, rect: [0.0; 4], group: g, new_group: 0.0, vel: [v, 0.0] });
    }
    // 판은 조각으로 나뉠 수 있어 덩어리 번호가 아니라 재질로 센다 (탄 덩어리 빼고)
    let pm = e.db.id(&plate_mat);
    let plate_n0 = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] as usize == pm && (e.rb.data[s * 8 + 2][0] - g).abs() > 0.5).count();
    let _ = plate;
    let shot_n0 = count(e, g);
    // 연성 금속 탄은 세게 부딪치면 강체에서 풀려(덩어리 번호 0) 덩어리로는 못 센다. 발사 때 탄 자리를 기억해 같이 센다
    let ss: Vec<bool> = (0..e.rb.n).map(|s| e.rb.data[s * 8 + 1][0] > 0.5 && (e.rb.data[s * 8 + 2][0] - g).abs() < 0.5).collect();
    let ins = |s: usize, rg: f32| (rg - g).abs() < 0.5 || ss.get(s).copied().unwrap_or(false);
    // 차체(쏘기 전 가장 큰 핀 없는 고체 덩어리) 입자 자리: hlog가 조각 빼고 차체만의 운동량·각운동량을 잰다
    let hs: Vec<bool> = { let mut gm: HashMap<i64, usize> = HashMap::new(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; if q[0] < 0.5 || ss[s] || r[0] < 0.5 || e.db.table_kind(q[0] as usize) != 1 || (r[1] as i32) & crate::engine::F_PIN != 0 { continue; } *gm.entry(r[0] as i64).or_default() += 1; }
        let big = gm.iter().max_by_key(|a| *a.1).map(|(k, _)| *k).unwrap_or(-1); (0..e.rb.n).map(|s| e.rb.data[s * 8 + 1][0] > 0.5 && e.rb.data[s * 8 + 2][0] as i64 == big && !ss[s]).collect() };
    if std::env::var("PROBE_HLOG").is_ok() {
        // 탄·차체 질량과 기대 되튐: 탄이 차체에 완전히 박히면 v' = m탄·v/(m탄+M), 맞는 높이 b(차체 무게중심에서 위아래 거리)면 ω = m탄·v·b/I
        let (mut mb, mut by) = (0.0f64, 0.0f64); let (mut mh, mut hx, mut hy) = (0.0f64, 0.0f64, 0.0f64);
        for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let m = e.db.table_mass(q[0] as usize) as f64; let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2];
            let _ = r; if ss[s] { mb += m; by += m * p[1] as f64; } else if hs[s] { mh += m; hx += m * p[0] as f64; hy += m * p[1] as f64; } }
        let (cx, cy) = (hx / mh.max(1e-9), hy / mh.max(1e-9)); let mut ii = 0.0f64;
        for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 || ss[s] { continue; } if !hs[s] { continue; } let m = e.db.table_mass(q[0] as usize) as f64; let p = e.rb.data[s * 8]; ii += m * ((p[0] as f64 - cx).powi(2) + (p[1] as f64 - cy).powi(2)); }
        let p0 = mb * v as f64; let b = by / mb.max(1e-9) - cy;
        let mut gm: HashMap<i64, f64> = HashMap::new(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; if q[0] < 0.5 || ss[s] || r[0] < 0.5 || e.db.table_kind(q[0] as usize) != 1 || (r[1] as i32) & crate::engine::F_PIN != 0 { continue; } *gm.entry(r[0] as i64).or_default() += e.db.table_mass(q[0] as usize) as f64; }
        let big = gm.iter().max_by(|a, b| a.1.partial_cmp(b.1).unwrap()).map(|(k, m)| (*k, *m)).unwrap_or((0, 0.0)); println!("  hlog 가장 큰 덩어리 {} 질량 {:.0} (덩어리 {}개)", big.0, big.1, gm.len());
        println!("  hlog 질량: 탄 {mb:.0} (운동량 {p0:.0}), 핀 없는 고체 {mh:.0} (무게중심 {cx:.1},{cy:.1}, I {ii:.3e}), 탄 높이-무게중심 {b:.1}칸 | 다 박히면 v' {:.3}칸/프레임({:.0} m/s) ω {:.4} rad/프레임",
            p0 / (mb + mh), cells_to_ms((p0 / (mb + mh)) as f32), p0 * b / ii.max(1e-9));
    }
    // PROBE_UNDO=n: 쏘기 직전 상태를 되돌리기 기록처럼 찍어 두고, n프레임째에 그 상태로 되돌린 뒤 같은 탄을 다시 쏜다 (되돌리기 뒤 판 휨 장부가 남는지)
    // PROBE_UNDO_AT=k: 찍기를 k프레임째(판 입자가 생긴 뒤)에 하고 n프레임째에 그리로 되돌린다 (다시 쏘지 않음)
    let undo_at = std::env::var("PROBE_UNDO_AT").ok().and_then(|x| x.parse::<i32>().ok());
    let shot2_at = std::env::var("PROBE_SHOT2").ok().and_then(|x| x.parse::<i32>().ok()); let save_at = std::env::var("PROBE_SAVEAT").ok().and_then(|x| x.parse::<i32>().ok());
    let mut shot2: Option<f32> = None;
    let mut undo = std::env::var("PROBE_UNDO").ok().and_then(|x| x.parse::<i32>().ok()).filter(|_| undo_at.is_none()).map(|n| (n, e.snap_gpu(), e.launch.clone()));
    shot_start(e, g, [v, 0.0]);
    println!("world {}x{}", e.w, e.h);
    if std::env::var("PROBE_NOG").is_ok() { e.world.env.grav_k = 0.0; }
    println!("case={case} plate={plate_mat} t={th} ang={ang} v={v:.3} plate particles={plate_n0}");
    let a = ang.to_radians();
    let inn = [a.cos(), a.sin()];
    let mut first_hit: Option<u64> = None;
    let mut tot0: Option<crate::engine::Totals> = None; let mut wq0 = 0.0f64; let mut ch0 = 0.0f64; let mut ed0 = [0.0f64; 84];
    // 1.5 km/s 탄은 한 화면 프레임(1/60초)에 화면을 몇 번 건너간다. 기록을 보려면 슬로모션으로 본다 (실제 척도는 그대로, 프레임당 게임 시간만 줄인다)
    e.dt = env("PROBE_DT", (0.4 / v.max(1e-3)).min(1.0));
    println!("슬로모션 dt={:.4} (프레임당 {:.2} ms)", e.dt, e.dt * 1000.0 / 60.0);
    let nf = env("PROBE_NF", 120.0) as i32;
    let sub1 = std::env::var("PROBE_SUB1").is_ok();
    if sub1 { e.sub_steps = 1; }
    if std::env::var("PROBE_HPLOG").is_ok() {
        // 발사 직전 온도와 발사 운동 에너지 (빠른 탄은 첫 프레임 안에 맞으니 첫 읽기를 기준으로 삼으면 안 된다)
        HP_T0.with(|t0| *t0.borrow_mut() = (0..e.rb.n).map(|s| e.rb.data[s * 8 + 1][1]).collect());
        let cs = (crate::engine::CELL_M * 60.0 * e.db.sub as f32) as f64;
        let ke0: f64 = (0..e.rb.n).filter(|&s| ss.get(s).copied().unwrap_or(false)).map(|s| 0.5 * e.db.table_mass(e.rb.data[s * 8 + 1][0] as usize) as f64 * 1e-3 * (v as f64 * cs).powi(2)).sum();
        HP_KE0.with(|k| *k.borrow_mut() = ke0 as f32);
    }
    for f in 0..nf {
        if f == 1 && std::env::var("PROBE_SUB1_AFTER").is_ok() { e.sub_steps = 1; }
        // PROBE_FT=1: 프레임마다 CPU 시간(명령 만들기·읽기 처리)과 GPU 끝날 때까지 전체 시간, 세부단계 쪼갬 수. PROBE_PROF면 GPU 단계별 시간도
        let ft = std::env::var("PROBE_FT").is_ok() || e.prof.is_some();
        if ft { e.gpu_wait(); }
        let t0 = std::time::Instant::now(); e.t_enc = 0.0; e.t_submit = 0.0;
        if std::env::var("LED_DBG").is_ok() { e.clear_xfer_dbg(); }
        // BS_TRACE=번호 PROBE_TF=첫,끝: 그 시험 프레임들 동안 입자 하나를 세부 단계·패스마다 찍기 (bounce 장면과 같은 엔진 trace)
        if let Ok(tf) = std::env::var("PROBE_TF") { let v: Vec<i32> = tf.split(',').filter_map(|x| x.parse().ok()).collect(); e.trace_on = e.trace.is_some() && f as i32 >= v[0] && f as i32 <= *v.get(1).unwrap_or(&v[0]); }
        if undo_at == Some(f) { e.read_sync(); let n = std::env::var("PROBE_UNDO").ok().and_then(|x| x.parse::<i32>().ok()).unwrap_or(f + 5); undo = Some((n, e.snap_gpu(), None)); println!("되돌리기 찍기: f{f}"); }
        if let Some((n, sn, l)) = undo.as_ref() { if f == *n && undo_at.is_some() { e.restore_gpu(sn); e.read_sync(); println!("되돌리기: f{f}에 f{} 상태로", undo_at.unwrap()); } else if f == *n { e.restore_gpu(sn); e.read_sync(); e.launch = l.clone(); shot_start(e, g, [v, 0.0]); first_hit = None; println!("되돌리기: f{f}에 쏘기 전으로 돌리고 다시 쏨"); } }
        // PROBE_SHOT2=k: k프레임째에 같은 탄을 PROBE_SHOT2_DY칸 위아래로 옮겨 한 번 더 그려 쏜다 (되돌린 판·맞은 판에 둘째 탄: 연사)
        // PROBE_SAVEAT=k: k프레임째에 저장 파일로 쓰고 바로 다시 불러온다 (판 입자·판 휨 장부가 불러오기 뒤 괜찮은지)
        if shot2_at == Some(f) {
            e.read_sync();
            { let mut gm: std::collections::BTreeMap<i64, (usize, usize)> = Default::default(); for s in 0..e.rb.n { let r = e.rb.data[s * 8 + 2]; if e.rb.data[s * 8 + 1][0] > 0.5 && r[0] > 0.5 { let en = gm.entry(r[0].round() as i64).or_default(); en.0 += 1; if (r[1] as i32) & F_PIN != 0 { en.1 += 1; } } }
              println!("둘째 탄 전 덩어리(입자, 핀): {:?}", gm.iter().filter(|x| x.1 .0 >= 10).collect::<Vec<_>>()); }
            let pin0: Vec<usize> = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] > 0.5 && (e.rb.data[s * 8 + 2][1] as i32) & F_PIN != 0 && e.rb.data[s * 8 + 2][0] > 0.5).collect();
            let dy = env("PROBE_SHOT2_DY", 0.0) as i32; let y2 = y0 + dy; let mut cv = Canvas::default();
            let g2 = match case.as_str() {
                "shell" => { let g = cv.rect(e, 130, y2 - 6, 160, y2 + 5, "STEEL", true, None); for k in 0..6 { cv.rect(e, 161 + k, y2 - 5 + k, 161 + k, y2 + 4 - k, "STEEL", true, Some(g)); } g }
                "steelrod" => cv.rect(e, 134, y2 - 1, 167, y2 + 1, "STEEL", true, None),
                "lead" => cv.rect(e, 150, y2 - 3, 165, y2 + 2, "LEAD", true, None),
                _ => cv.rect(e, 134, y2 - 1, 167, y2 + 1, "TUNG", true, None),
            };
            // 게임에서 멈춘 채 그리기처럼 frame(false): 시간은 안 흐른다 (dt=0으로 frame(true)를 부르면 0으로 나눠 고정 덩어리가 풀렸다, 시험 도구 함정). PROBE_SHOT2_RUN=1이면 두 프레임 흐르게
            cv.finish(e); let run = std::env::var("PROBE_SHOT2_RUN").is_ok(); e.frame(run, false); e.read_sync(); e.frame(run, false); e.read_sync();
            { let mut gm: std::collections::BTreeMap<i64, (usize, usize)> = Default::default(); for s in 0..e.rb.n { let r = e.rb.data[s * 8 + 2]; if e.rb.data[s * 8 + 1][0] > 0.5 && r[0] > 0.5 { let en = gm.entry(r[0].round() as i64).or_default(); en.0 += 1; if (r[1] as i32) & F_PIN != 0 { en.1 += 1; } } }
              let sm: Vec<_> = gm.iter().filter(|x| x.1 .0 < 10).collect(); let (sn, sp) = sm.iter().fold((0, 0), |a, x| (a.0 + x.1 .0, a.1 + x.1 .1));
              println!("둘째 탄 그린 뒤 덩어리(입자, 핀): {:?} · 작은 덩어리 {}개 {sn}입자(핀 {sp})", gm.iter().filter(|x| x.1 .0 >= 10).collect::<Vec<_>>(), sm.len()); }
            { let mut h: std::collections::BTreeMap<(i64, i64, i32), usize> = Default::default(); for &s in &pin0 { let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; *h.entry((q[0].round() as i64, r[0].round() as i64, (r[1] as i32) & F_PIN)).or_default() += 1; }
              println!("둘째 탄 그린 뒤 예전 핀 입자 (재질, 덩어리, 핀): {:?}", h); }
            let g2 = e.particle_at(160.5, y2 as f32 + 0.5).map(|s| e.rb.data[s * 8 + 2][0]).unwrap_or(g2);
            e.launch = Some(crate::engine::Launch { kind: 1, rect: [0.0; 4], group: g2, new_group: 0.0, vel: [v, 0.0] });
            shot_start(e, g2, [v, 0.0]); shot2 = Some(g2); println!("둘째 탄: f{f} 덩어리 {g2} 높이 {y2}");
        }
        if save_at == Some(f) { e.read_sync(); let b = crate::snapshot::encode(e, 1.0); match crate::snapshot::decode(e, &b) { Ok(_) => println!("저장·불러오기: f{f} {} 바이트", b.len()), Err(er) => println!("저장·불러오기 실패: {er}") } }
        let ft0 = std::time::Instant::now(); e.frame(true, false); if std::env::var("PROBE_FT").is_ok() { e.read_sync(); println!("프레임시간 f{f} {:.0}", ft0.elapsed().as_secs_f64() * 1e3); }
            {
            // PROBE_BOX=x0,y0,x1,y1: 그 자리 표적 재질 입자를 처음에 골라 덩어리별(판=휘는 입자) 수·평균 자리·속도를 찍는다
            if let Ok(v) = std::env::var("PROBE_BOX") { let b: Vec<f32> = v.split(',').filter_map(|x| x.parse().ok()).collect(); static SEL: std::sync::OnceLock<Vec<usize>> = std::sync::OnceLock::new();
                let sel = SEL.get_or_init(|| (0..e.rb.n).filter(|&s| { let p = e.rb.data[s * 8]; e.rb.data[s * 8 + 1][0] > 0.5 && p[0] >= b[0] && p[1] >= b[1] && p[0] < b[2] && p[1] < b[3] }).collect());
                let mut by: std::collections::BTreeMap<(i64, i32), (usize, [f32; 4])> = Default::default();
                for &s in sel { let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2]; let k = by.entry((r[0].round() as i64, (r[1] as i32) & (crate::engine::F_LSM | 32))).or_default(); k.0 += 1; for a in 0..4 { k.1[a] += p[a]; } }
                println!("  상자 {}", by.iter().map(|(k, v)| { let n = v.0 as f32; format!("{}{}:{}@({:.1},{:.2}) v({:.3},{:.3})", k.0, if k.1 & 32 != 0 { "깨짐" } else if k.1 != 0 { "판" } else { "" }, v.0, v.1[0] / n, v.1[1] / n, v.1[2] / n, v.1[3] / n) }).collect::<Vec<_>>().join(" ")); } }
        if !e.trace_out.is_empty() { e.read_sync(); println!("  trace f{f}:"); for l in e.trace_out.drain(..) { println!("{l}"); } }
        if let Ok(dp) = std::env::var("DET_DUMP") { e.read_sync(); let mut out: Vec<u8> = vec![]; for k in 0..3 { let a = e.read_dbg(k); out.extend_from_slice(bytemuck::cast_slice(&a[..(e.rb.n * 8).min(a.len())])); } out.extend_from_slice(bytemuck::cast_slice(&e.rb.data[..e.rb.n * 8])); let _ = std::fs::write(format!("{dp}_{f}.bin"), out); }
        if std::env::var("PROBE_FTIME").is_ok() { let enc = t0.elapsed().as_secs_f64() * 1e3; let _ = e.device.poll(wgpu::PollType::wait_indefinitely()); println!("  ftime f{f} 쪼갬 {} 세부 {} · 기록·제출 {enc:.1} ms (기록 {:.1} · 제출 {:.1}) · GPU 끝까지 {:.1} ms", e.split, e.split * e.sub_steps, e.t_enc * 1e3, e.t_submit * 1e3, t0.elapsed().as_secs_f64() * 1e3); e.t_enc = 0.0; e.t_submit = 0.0;
            if std::env::var("PROBE_WHY").is_ok() { let w = e.mpm_wake_why(); println!("  깨움 f{f} 누적: 새 입자 {} 큰 충격 {} 영구 변형 {} 푼 단계 {} (빠른 길 {} 느린 길 {}) 입자 {}", w[0], w[1], w[2], w[3], w[4], w[5], w[6]); } }
        if ft {
            let tc = t0.elapsed().as_secs_f64() * 1e3; e.gpu_wait(); let tt = t0.elapsed().as_secs_f64() * 1e3;
            let g = e.prof.as_mut().map(|p| { p.frames = 1; p.report() }).unwrap_or_default();
            println!("  시간 f{f}: 쪼갬 {} 세부 {} · CPU {tc:.1} ms · 전체 {tt:.1} ms {g}", e.split, (e.split as usize * e.sub_steps.max(1) as usize).min((e.sub_budget as usize).max(e.sub_steps.max(1) as usize)));
        }
        crate::cookoff::late(e, f as usize);
        if !sub1 && std::env::var("PROBE_SUB1_AFTER").is_err() && std::env::var("PROBE_MID").is_err() && f > 12 && f % 4 != 3 { continue; }
        e.read_sync();
        if let Some(g2) = shot2 { let (mut n2, mut vx, mut fx) = (0, 0.0f32, f32::MIN); for s in 0..e.rb.n { if e.rb.data[s * 8 + 1][0] > 0.5 && (e.rb.data[s * 8 + 2][0] - g2).abs() < 0.5 { n2 += 1; vx += e.rb.data[s * 8][2]; fx = fx.max(e.rb.data[s * 8][0]); } }
            let nl = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] > 0.5 && (e.rb.data[s * 8 + 2][1] as i32) & 32768 != 0).count();
            println!("  둘째 탄 f{f}: {n2}입자 평균 {:.0} m/s 앞 x {fx:.0} · 판 입자 {nl}", cells_to_ms(vx / n2.max(1) as f32)); }
        if tot0.is_none() { tot0 = Some(e.totals()); wq0 = e.wall_out_j(); ch0 = e.chem_j(); if std::env::var("EDIAG").is_ok() && std::env::var("PROBE_ED0").is_err() { ed0 = e.ediag(); } }
        if std::env::var("PROBE_TDIFF").is_ok() {
            static PREV: std::sync::Mutex<Vec<f32>> = std::sync::Mutex::new(Vec::new());
            let mut pv = PREV.lock().unwrap();
            if pv.len() == e.rb.n {
                let mut v: Vec<(f32, usize)> = (0..e.rb.n).map(|s| ((e.rb.data[s * 8 + 1][1] - pv[s]) * e.heat_c(e.rb.data[s * 8 + 1][0] as usize, e.rb.data[s * 8 + 1][3] as usize), s)).collect();
                let tot: f32 = v.iter().map(|x| x.0).sum(); let pos: f32 = v.iter().filter(|x| x.0 > 0.0).map(|x| x.0).sum();
                let rod: f32 = v.iter().filter(|x| ins(x.1, e.rb.data[x.1 * 8 + 2][0])).map(|x| x.0).sum();
                v.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
                println!("  tdiff f{f} 합 {tot:.0} J 양수 {pos:.0} 탄 {rod:.0} 상위:");
                for &(dq, s) in v.iter().take(6) { let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2]; println!("    {dq:.0} J T {:.0} pos ({:.1},{:.1}) v ({:.3},{:.3}) g {} fl {} hp {:.0}", e.rb.data[s * 8 + 1][1], p[0], p[1], p[2], p[3], r[0], r[1] as i32, e.rb.data[s * 8 + 1][2]); }
                let hot = v.iter().filter(|x| x.0 > 50.0).count(); println!("    50 J 넘게 받은 입자 {hot}");
            }
            *pv = (0..e.rb.n).map(|s| e.rb.data[s * 8 + 1][1]).collect();
        }
        if std::env::var("PROBE_HPLOG").is_ok() {
            // 재질별: 입자 수 · 체력 깎인 수 · 깨짐 표시 수 · 최저 체력 비율
            let w = e.db.mtw * 4; let mut m: std::collections::BTreeMap<String, (usize, usize, usize, f32)> = Default::default();
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let id = q[0] as usize; let hp0 = e.db.table[id * w + 2]; if hp0 <= 0.0 || hp0 > 1e5 { continue; }
                let x = m.entry(e.db.mats[id].name.clone()).or_insert((0, 0, 0, 1.0)); x.0 += 1; let fr = q[2] / hp0; if fr < 0.99 { x.1 += 1; } if (e.rb.data[s * 8 + 2][1] as i32) & 32 != 0 { x.2 += 1; } x.3 = x.3.min(fr); }
            let st = e.db.id("STEEL"); let pts: Vec<(f32, f32, bool)> = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] > 0.5).map(|s| (e.rb.data[s * 8][0], e.rb.data[s * 8][1], e.rb.data[s * 8 + 1][0] as usize == st)).collect();
            let a: Vec<_> = pts.iter().filter(|p| p.2).collect(); let b: Vec<_> = pts.iter().filter(|p| !p.2 && p.1 < (e.h - 5) as f32).collect();
            let mut md = 9e9f32; let mut nclose = 0; for p in &b { let mut m = 9e9f32; for q in &a { m = m.min((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)); } md = md.min(m); if m < 1.0 { nclose += 1; } }
            println!("  dist f{f} 강철과 가장 가까운 다른 입자 {:.2}칸 · 1칸 안 {nclose}", md.sqrt());
            if std::env::var("PROBE_OVK").is_ok() {
                let mut k: std::collections::BTreeMap<String, (usize, f32)> = Default::default();
                for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 || q[0] as usize == st { continue; } let p = e.rb.data[s * 8]; if p[1] >= (e.h - 5) as f32 { continue; }
                    if a.iter().any(|b| (b.0 - p[0]).powi(2) + (b.1 - p[1]).powi(2) < 0.64) { let r = e.rb.data[s * 8 + 2]; let x = k.entry(format!("{} g{} fl{}", e.db.mats[q[0] as usize].name, r[0] as i32, r[1] as i32)).or_default(); x.0 += 1; x.1 += p[2]; } }
                println!("  ovk f{f} {}", k.iter().map(|(n, v)| format!("{n}: {} vx {:.3}", v.0, v.1 / v.0 as f32)).collect::<Vec<_>>().join(" · "));
            }
            let mut hj: std::collections::BTreeMap<String, f32> = Default::default();
            HP_T0.with(|t0| { let t0 = t0.borrow();
                for s in 0..e.rb.n.min(t0.len()) { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let m = q[0] as usize; *hj.entry(e.db.mats[m].name.clone()).or_default() += (q[1] - t0[s]) * e.heat_c(m, q[3] as usize); } });
            { let mut tm: std::collections::BTreeMap<String, (f32, f32)> = Default::default(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let x = tm.entry(e.db.mats[q[0] as usize].name.clone()).or_insert((1e9, -1e9)); x.0 = x.0.min(q[1]); x.1 = x.1.max(q[1]); }
              println!("  temp f{f} {}", tm.iter().map(|(k, v)| format!("{k} {:.0}~{:.0}", v.0, v.1)).collect::<Vec<_>>().join(" · ")); }
            let ke0 = HP_KE0.with(|k| *k.borrow()); let hsum: f32 = hj.values().sum(); let ke = e.totals().ke_j as f32;
            println!("  heat f{f} 합 {hsum:.0} J · {} | 발사 KE {ke0:.0} J · 지금 KE {ke:.0} J · 잃은 KE 대비 열 {:.2}", hj.iter().map(|(k, v)| format!("{k} {v:.0}")).collect::<Vec<_>>().join(" "), hsum / (ke0 - ke).max(1e-3));
            println!("  hp f{f} {}", m.iter().map(|(k, v)| format!("{k} {}/{}/{} 최저 {:.2}", v.0, v.1, v.2, v.3)).collect::<Vec<_>>().join(" · "));
        }
        // PROBE_TRACK=y,dy: 탄 축(y)에서 dy칸 넘게 떨어져 0.15칸/단계 넘게 움직이는 입자 번호·자리·속도 (빠른 조각이 조직을 줄줄이 찢는지 따라가기)
        if let Ok(tv) = std::env::var("PROBE_TRACK") { let c: Vec<f32> = tv.split(',').filter_map(|x| x.parse().ok()).collect(); let mut k = 0;
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; let sp = (p[2] * p[2] + p[3] * p[3]).sqrt(); if (p[1] - c[0]).abs() < c[1] || sp < c.get(2).copied().unwrap_or(0.15) { continue; }
                let r = e.rb.data[s * 8 + 2]; if (r[1] as i32) & 32 == 0 { continue; } k += 1; if k <= 12 { println!("    trk f{f} #{s} {} ({:.1},{:.1}) v({:.2},{:.2}) g{} fl{}", e.db.mats[q[0] as usize].name, p[0], p[1], p[2], p[3], r[0], r[1] as i32); } }
            println!("  trk f{f} 합 {k}"); }
        if std::env::var("PROBE_KTOP").is_ok() {
            let mut v: Vec<(f32, usize)> = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] > 0.5).map(|s| { let p = e.rb.data[s * 8]; (p[2] * p[2] + p[3] * p[3], s) }).collect();
            v.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
            let fast = v.iter().filter(|x| x.0 > 0.01).count();
            println!("  ktop f{f} 0.1칸 넘게 움직이는 입자 {fast}");
            for &(_, s) in v.iter().take(5) { let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2]; let b0 = e.rb.data[s * 8 + 3]; let b1 = e.rb.data[s * 8 + 4]; let nb = b0.iter().chain(b1.iter()).filter(|x| **x > 0.5).count(); println!("    {} pos ({:.1},{:.1}) v ({:.3},{:.3}) g {} fl {} 결합 {nb}", e.db.mats[e.rb.data[s * 8 + 1][0] as usize].name, p[0], p[1], p[2], p[3], r[0], r[1] as i32); }
        }
        if std::env::var("PROBE_MID").is_ok() { let (mut sx, mut n, mut sv) = (0.0f64, 0.0f64, 0.0f64); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 || (e.rb.data[s * 8 + 2][1] as i32) & 32768 == 0 { continue; } let p = e.rb.data[s * 8]; if (p[1] - py).abs() < 2.0 { sx += p[0] as f64; sv += p[2] as f64; n += 1.0; } } if n > 0.0 { println!("  mid f{f} x {:.4} v {:.5} n {n}", sx / n, sv / n); } }
        if std::env::var("PROBE_HLOG").is_ok() { let t = e.totals(); let (mut lm, mut lx, mut ly) = (0.0f64, 0.0f64, 0.0f64); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 || !hs.get(s).copied().unwrap_or(false) { continue; } let m = e.db.table_mass(q[0] as usize) as f64; lm += m; lx += m * e.rb.data[s * 8][0] as f64; ly += m * e.rb.data[s * 8][1] as f64; } let (lcx, lcy) = (lx / lm.max(1e-9), ly / lm.max(1e-9)); let (mut ang, mut hpx, mut hpy) = (0.0f64, 0.0f64, 0.0f64); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 || !hs.get(s).copied().unwrap_or(false) { continue; } let m = e.db.table_mass(q[0] as usize) as f64; let p = e.rb.data[s * 8]; ang += m * ((p[0] as f64 - lcx) * p[3] as f64 - (p[1] as f64 - lcy) * p[2] as f64); hpx += m * p[2] as f64; hpy += m * p[3] as f64; } let (mut pl, mut pr, mut nf) = (0.0f64, 0.0f64, 0usize); let (mut hx, mut hy, mut hk) = (0.0f64, 0.0f64, 0.0f64); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let m = e.db.table_mass(q[0] as usize) as f64; let vx = e.rb.data[s * 8][2] as f64 * m; if !ins(s, e.rb.data[s * 8 + 2][0]) && e.db.table_kind(q[0] as usize) == 1 { let (a, b) = (e.rb.data[s * 8][2] as f64, e.rb.data[s * 8][3] as f64); hx += a * m; hy += b * m; hk += 0.5 * m * (a * a + b * b); } if (e.rb.data[s * 8 + 2][1] as i32) & 32768 != 0 { pl += vx; } else { pr += vx; if e.rb.data[s * 8 + 2][0] < 0.5 && ss.get(s).copied().unwrap_or(false) { nf += 1; } } } println!("  hlog f{f} 열 {:.0} J (공기 {:.0}) 운동 {:.0} J 운동량x {:.1} (판입자 {pl:.1} 나머지 {pr:.1}, 풀린 탄 {nf}) | 탄 아닌 고체 운동량 ({hx:.0}, {hy:.0}) 운동 {hk:.0}(칸 단위) | 차체 질량 {lm:.0} 운동량 ({hpx:.0}, {hpy:.0}) 각운동량 {ang:.0} 무게중심 ({lcx:.1},{lcy:.1})", t.heat_j, e.rb.air_heat_j, t.ke_j, t.px); }
        if std::env::var("PROBE_HMAT").is_ok() { let mut hm: std::collections::BTreeMap<String, (f64, f64, f64)> = Default::default(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let m = q[0] as usize; let r = e.rb.data[s * 8 + 2]; let tag = if ss.get(s).copied().unwrap_or(false) { "탄" } else if (r[1] as i32) & 32 != 0 { "깨짐" } else if r[0] > 0.5 { "덩어리" } else { "낱개" }; let en = hm.entry(format!("{}/{}", e.db.mats[m].name, tag)).or_default(); en.0 += e.heat_c(m, m) as f64 * (q[1] as f64 - e.db.amb as f64); en.1 += 1.0; en.2 += q[1] as f64; } let v: Vec<String> = hm.iter().filter(|(_, h)| h.0.abs() > 200.0).map(|(k, h)| format!("{k} {:.0}J n{} {:.0}C", h.0, h.1, h.2 / h.1)).collect(); println!("  hmat f{f} {}", v.join(" · ")); }
        if std::env::var("PROBE_DBG").is_ok() && f < 3 {
            let tg = e.db.id("TUNG"); let mut gs: HashMap<i64, (usize, f32, i32)> = HashMap::new();
            for s in 0..e.rb.n { if e.rb.data[s * 8 + 1][0] as usize == tg { let en = gs.entry(e.rb.data[s * 8 + 2][0] as i64).or_default(); en.0 += 1; en.1 = e.rb.data[s * 8][0]; en.2 |= e.rb.data[s*8+2][1] as i32; } }
            println!("  tung groups {gs:?}");
        }
        if std::env::var("PROBE_MAP").is_ok() && (f % 6 == 0 || f < 8) {
            let mut grid = vec![vec![' '; 40]; 14];
            for s in 0..e.rb.n {
                let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
                let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2]; let fl = r[1] as i32;
                let (x, y) = ((p[0] - 180.0) as i32, (p[1] - (py - 7.0)) as i32);
                if !(0..40).contains(&x) || !(0..14).contains(&y) { continue; }
                let c = if fl & 1024 != 0 { (b'J') as char } else if ins(s, r[0]) { if fl & 2048 != 0 { 'P' } else if fl & 32 != 0 { '*' } else { 'o' } } else if fl & 32 != 0 { 'x' } else { '#' };
                let cell = &mut grid[y as usize][x as usize]; if *cell == ' ' || c == 'P' { *cell = c; }
            }
            for row in grid { println!("    |{}|", row.into_iter().collect::<String>()); }
        }
        if let Ok(dir) = std::env::var("PROBE_PNG") { let _ = std::fs::create_dir_all(&dir); crate::capture::save_png(e, &std::path::Path::new(&dir).join(format!("f{f:04}.png")), f as f32 / 60.0); }
        if std::env::var("PROBE_SEEP").is_ok() {
            // 판 재질이 아닌 입자 중 판 입자에 둘러싸인 것(1.1칸 안 판 입자 5개 이상) = 장갑 속에 스며든 것, 가장 가까운 판 입자 0.6칸 안 = 겹침
            let pm = e.db.id(&plate_mat); let mut cell: HashMap<(i32, i32), Vec<[f32; 2]>> = HashMap::new();
            for s in 0..e.rb.n { if e.rb.data[s * 8 + 1][0] as usize != pm || ss.get(s).copied().unwrap_or(false) { continue; } let p = e.rb.data[s * 8]; cell.entry((p[0].floor() as i32, p[1].floor() as i32)).or_default().push([p[0], p[1]]); }
            let (mut emb, mut ovl, mut n, mut th) = (0, 0, 0, 0.0f64);
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 || q[0] as usize == pm || q[0] as usize == e.db.id("WALL") { continue; } let p = e.rb.data[s * 8]; let (cx, cy) = (p[0].floor() as i32, p[1].floor() as i32);
                let (mut k, mut dmin) = (0, 9.0f32); for dy in -2..=2 { for dx in -2..=2 { if let Some(v) = cell.get(&(cx + dx, cy + dy)) { for w in v { let d = ((w[0] - p[0]).powi(2) + (w[1] - p[1]).powi(2)).sqrt(); dmin = dmin.min(d); if d < 1.1 { k += 1; } } } } }
                if dmin < 3.0 { n += 1; } if k >= 5 { emb += 1; th += e.heat_c(q[0] as usize, q[0] as usize) as f64 * (q[1] as f64 - 22.0); } if dmin < 0.6 { ovl += 1; } }
            println!("  seep f{f}: 판 3칸 안 다른 입자 {n} · 판에 둘러싸임 {emb} (열 {th:.0} J) · 판 입자와 0.6칸 안 겹침 {ovl}");
        }
        if std::env::var("PROBE_LDUMP").is_ok() { let a = ang.to_radians(); let inn = [a.cos(), a.sin()]; let pm = e.db.id(&plate_mat); let wm = e.db.id("WALL"); let mut k = [0; 3]; let mut dh = [0; 14]; let mut unp = 0; let mut g0 = 0; let mut mk: std::collections::BTreeMap<String, i32> = Default::default(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let m = q[0] as usize; if m == 0 || m == wm { continue; } let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2]; let d = (p[0] - px) * inn[0] + (p[1] - py) * inn[1]; let along = -(p[0] - px) * inn[1] + (p[1] - py) * inn[0]; if along.abs() > 34.0 { continue; } if m == pm { if (r[1] as i32) & 1 == 0 { unp += 1; } if r[0] < 0.5 { g0 += 1; } continue; } let z = if d < 0.0 { 0 } else if d < th { 1 } else { 2 }; k[z] += 1; if z == 1 { dh[(d as usize).min(13)] += 1; *mk.entry(format!("{}/fl{}/g{}", e.db.mats[m].name, r[1] as i32, (r[0] > 0.5) as i32)).or_insert(0) += 1; } } println!("  f{f} 앞 {} 판속 {} 뒤 {} 깊이별 {:?} | 판 고정풀림 {unp} 덩어리빠짐 {g0} | 판속 종류 {:?}", k[0], k[1], k[2], &dh[..(th as usize).min(14)], mk); }
        if std::env::var("PROBE_SHOTPOS").ok().and_then(|v| v.parse::<i32>().ok()) == Some(f) {
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2]; if !ins(s, r[0]) { continue; }
                println!("  탄자리 #{s} {} g={:.0} p=({:.2},{:.2}) v=({:.3},{:.3}) T={:.0}", e.db.mats[q[0] as usize].name, r[0], p[0], p[1], p[2], p[3], q[1]); }
        }
        // PROBE_TANOUT=f: 그 프레임에 판 줄(px+두께+1) 뒤로 넘어간 탄 입자 번호·자리·속도 (멀쩡한 판을 탄이 새어 지나가는지 보기)
        if std::env::var("PROBE_TANOUT").ok().and_then(|v| v.parse::<i32>().ok()) == Some(f) {
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2];
                if ins(s, r[0]) && p[0] > 201.0 { println!("  out#{s} m{} g={:.0} p=({:.2},{:.2}) v=({:.3},{:.3}) fl={} T={:.0}", q[0], r[0], p[0], p[1], p[2], p[3], r[1] as i32, q[1]); } }
            // 칸(1×1)마다 입자 수: GCAP(7) 넘는 칸은 번호 큰 입자가 이웃 찾기에서 빠진다
            let mut cnt: HashMap<(i32, i32), (u32, u32)> = HashMap::new();
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; let en = cnt.entry((p[0].floor() as i32, p[1].floor() as i32)).or_default(); en.0 += 1; if !ins(s, e.rb.data[s * 8 + 2][0]) { en.1 += 1; } }
            let mut over: Vec<_> = cnt.iter().filter(|(_, v)| v.0 > 7).collect(); over.sort();
            println!("  칸 넘침(>7) {}곳: {:?}", over.len(), over.iter().take(30).map(|(k, v)| format!("{},{}:{}(남{})", k.0, k.1, v.0, v.1)).collect::<Vec<_>>());
        }
        // PROBE_GRP=f: 표적 재질 입자의 덩어리 번호별 수·깨짐 수 (유리 금 확인)
        if std::env::var("PROBE_GRP").ok().and_then(|v| v.parse::<i32>().ok()) == Some(f) { let pm = e.db.id(&plate_mat); let mut h: std::collections::BTreeMap<i64, (usize, usize)> = Default::default();
            for s in 0..e.rb.n { if e.rb.data[s * 8 + 1][0] as usize != pm { continue; } let r = e.rb.data[s * 8 + 2]; let en = h.entry((r[0] * 4.0) as i64).or_default(); en.0 += 1; if (r[1] as i32) & 32 != 0 { en.1 += 1; } }
            println!("  grp f{f}: {:?}", h); }
        // PROBE_PPROF=f: 맞은 자리 둘레 판 입자 자리(판이 뒤로 밀렸는지·구멍이 났는지 보기)
        if std::env::var("PROBE_PPROF").ok().and_then(|v| v.parse::<i32>().ok()) == Some(f) { let pm = e.db.id(&plate_mat);
            let mut v: Vec<(f32, f32, i32, f32)> = vec![]; for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize != pm { continue; } let p = e.rb.data[s * 8]; if (p[1] - py).abs() < 7.0 && p[0] > 190.0 && p[0] < 215.0 { v.push((p[1], p[0], e.rb.data[s * 8 + 2][1] as i32, q[1])); } }
            v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap()); for (y, x, fl, t) in v { println!("  판 y={y:.2} x={x:.2} fl={fl} T={t:.0}"); } }
        if std::env::var("PROBE_DUMP").ok().and_then(|v| v.parse::<i32>().ok()) == Some(f) {
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2];
                if p[0] > 194.0 && p[0] < 212.0 && (p[1] - py).abs() < 3.0 { let b: Vec<i32> = (3..5).flat_map(|k| e.rb.data[s * 8 + k]).map(|x| x as i32).filter(|&x| x > 0).collect();
                    println!("  #{s} {} g={:.0} p=({:.2},{:.2}) v=({:.3},{:.3}) fl={} T={:.0} bonds={}", if ins(s, r[0]) { "탄" } else { "판" }, r[0], p[0], p[1], p[2], p[3], r[1] as i32, q[1], b.len()); } }
        }
        if std::env::var("PROBE_ANC").is_ok() {
            // 닻 하중: 고정 입자 S.zw(덩어리 하중 새는 합)를 전단 한계와 견준 비율 (phys.wgsl ancCap·ANC_SHEAR·ANC_TAU와 같은 식)
            let sub = e.db.sub as f32; let ts = e.sub_dt / (60.0 * sub); let ka = (-ts * 2880.0).exp();
            let (mut np, mut mx, mut sum) = (0, 0.0f32, 0.0f32);
            for s in 0..e.rb.n {
                let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let r = e.rb.data[s * 8 + 2]; if (r[1] as i32) & 1 == 0 { continue; }
                let m = q[0] as usize; let rr = e.db.table[(m * e.db.mtw + 5) * 4];
                if rr <= 0.0 || m != e.db.id(&plate_mat) { continue; }
                let cap = rr * 1e9 * crate::engine::CELL_M * crate::engine::CELL_M * ts / 1e-3 / (crate::engine::CELL_M * 60.0 * sub);
                let sv = e.rb.data[s * 8 + 7]; let js = (sv[2] * sv[2] + sv[3] * sv[3]).sqrt(); let _ = ka;
                np += 1; let rt = js / (cap * 0.125); mx = mx.max(rt); sum += js * 1e-3 * crate::engine::CELL_M * 60.0 * sub / ts;
            }
            let (mut pp, mut pr, mut nfree, mut vmax) = (0.0f32, 0.0f32, 0, 0.0f32);
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let r = e.rb.data[s * 8 + 2]; let pv = e.rb.data[s * 8]; let m = e.db.table_mass(q[0] as usize);
                if (r[0] - g).abs() < 0.5 { pr += m * pv[2]; } else if q[0] as usize == e.db.id(&plate_mat) { pp += m * pv[2]; if (r[1] as i32) & 1 == 0 { nfree += 1; vmax = vmax.max(pv[2].abs()); } } }
            let ng = { let mut gs: std::collections::BTreeMap<i64, (u32, u32)> = Default::default(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; if q[0] as usize == e.db.id(&plate_mat) && r[0] > 0.5 { let en = gs.entry(r[0] as i64).or_default(); en.0 += 1; if (r[1] as i32) & 1 != 0 { en.1 += 1; } } } format!("{gs:?}") };
            println!("  닻 f{f}: 판 덩어리 {ng} · 고정 {np} · 최대 하중/한계 {mx:.3} · 닻 힘 합 {:.1} kN · 운동량 탄 {pr:.0} 판 {pp:.0} · 판 최고 vx {:.1} m/s", sum / 1000.0, cells_to_ms(vmax));
        }
        let (n, cx, cy, vx, vy, front, maxt) = body(e, g, &ss);
        if std::env::var("PROBE_FLY").is_ok() { println!("  fly f{f} n={n} c=({cx:.1},{cy:.2}) v=({:.0},{:.1}) m/s", cells_to_ms(vx), cells_to_ms(vy)); }
        {
            let slots: Vec<usize> = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] > 0.5 && ins(s, e.rb.data[s * 8 + 2][0])).collect();
            let fs = slots.iter().copied().max_by(|&a, &b| e.rb.data[a * 8][0].partial_cmp(&e.rb.data[b * 8][0]).unwrap());
            shot_observe(e, g, &slots, [vx, vy], fs.unwrap_or(usize::MAX));
        }
        // 판 앞면에서 판 안쪽 방향으로 잰 탄 머리 깊이
        let depth = (front[0] - px) * inn[0] + (front[1] - py) * inn[1];
        // PROBE_MOM: 운동량 x 장부 (탄 / 나머지 / 고정 입자 빼고) 와 운동 에너지
        if std::env::var("PROBE_CAV").is_ok() { let xf = e.read_xfer(); let np = xf.len() / 9; let mut k = 0;
            for s in 0..np.min(e.rb.n) { let b = xf[5 * np + s]; if b[3] > -700.0 { continue; } k += 1; if k > 8 { continue; } let j = b[1] as usize; let p = e.rb.data[s * 8]; let pj = e.rb.data[j * 8]; let rj = e.rb.data[j * 8 + 2];
                println!("    찢김 f{f} #{s} ({:.1},{:.1}) v({:.2},{:.2}) ← #{j} {} ({:.1},{:.1}) v({:.2},{:.2}) g{} fl{} 맞닿는 {:.0} m/s", p[0], p[1], p[2], p[3], e.db.mats[e.rb.data[j * 8 + 1][0] as usize].name, pj[0], pj[1], pj[2], pj[3], rj[0], rj[1] as i32, b[0]); }
            println!("  찢김 f{f} {k}개"); }
        if std::env::var("LED_DBG").is_ok() {
            // 장부 맞추기: armor가 적은 것(쓴 입자가 얻은 dp, 받는 쪽이 낼 것)과 phys가 실제로 받은 것 (x 성분, 운동량 단위 kg·m/s)
            let xf = e.read_xfer(); let np = xf.len() / 9; let k = cells_to_ms(1.0) as f64 * 1e-3;
            let cls = |s: usize| -> usize { if ss.get(s).copied().unwrap_or(false) { 0 } else { let r = e.rb.data[s * 8 + 2]; if (r[1] as i32) & 32 != 0 { 2 } else if r[0] > 0.5 { 1 } else { 3 } } };
            let mut w = [[0.0f64; 4]; 4]; let mut fb = [0.0f64; 4]; let mut fl_ = [0.0f64; 4]; let mut dv = [0.0f64; 4]; let mut got = [0.0f64; 4]; let mut got2 = [0.0f64; 4]; let mut nw = 0;
            let mut lost = [0.0f64; 4]; let mut lcat = [0.0f64; 5]; for s in 0..np.min(e.rb.n) { let a = xf[4 * np + s]; if a[0] < -0.5 { lost[cls(s)] += a[1] as f64 * k; lcat[(a[3].round() as usize).min(4)] += a[1] as f64 * k; } if a[0] > 0.5 { let t = a[0].round() as usize - 1; if t < e.rb.n { w[cls(s)][cls(t)] += a[1] as f64 * k; nw += 1; } }
                let b = xf[5 * np + s]; got[cls(s)] += b[0] as f64 * k; got2[cls(s)] += b[2] as f64 * k; fb[cls(s)] += b[1] as f64 * k; fl_[cls(s)] += b[2] as f64 * k; dv[cls(s)] += b[3] as f64 * k; }
            let mut dpe = [0.0f64; 4]; for s in 0..np.min(e.rb.n) { if (e.rb.data[s * 8 + 2][1] as i32) & 131072 != 0 { dpe[cls(s)] += xf[3 * np + s][0] as f64 * k; } }
            { let gsh = e.rb.data.chunks(8).take(e.rb.n).enumerate().find(|(s, d)| ss.get(*s).copied().unwrap_or(false) && d[2][0] > 0.5).map(|(_, d)| d[2][0]).unwrap_or(0.0);
              let (g0, g1, g2, g5, g6) = (e.read_gs(0, gsh), e.read_gs(1, gsh), e.read_gs(2, gsh), e.read_gs(5, gsh), e.read_gs(6, gsh));
              let mut pv = 0.0f64; let mut mm = 0.0f64; for s in 0..e.rb.n { let r = e.rb.data[s * 8 + 2]; if (r[0] - gsh).abs() < 0.5 && (r[1] as i32) & 32 == 0 { let m = e.db.mats[e.rb.data[s * 8 + 1][0] as usize].clone(); let mass = e.db.table_mass(e.rb.data[s * 8 + 1][0] as usize) as f64; pv += mass * e.rb.data[s * 8][2] as f64; mm += mass; let _ = m; } }
              // 판(가장 큰 다른 덩어리)과 덩어리 밖 입자
              let mut cnt: HashMap<i64, usize> = HashMap::new(); for s in 0..e.rb.n { let r = e.rb.data[s * 8 + 2]; if r[0] > 0.5 && (r[1] as i32) & 32 == 0 && (r[0] - gsh).abs() > 0.5 && e.rb.data[s * 8 + 1][0] > 0.5 { *cnt.entry(r[0].round() as i64).or_default() += 1; } }
              let gp = cnt.iter().max_by_key(|x| *x.1).map(|x| *x.0 as f32).unwrap_or(0.0);
              let (p0, p1) = (e.read_gs(0, gp), e.read_gs(1, gp)); let mut ppv = 0.0f64; let mut lpv = 0.0f64;
              for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let r = e.rb.data[s * 8 + 2]; let mass = e.db.table_mass(q[0] as usize) as f64; let v = e.rb.data[s * 8][2] as f64;
                if (r[0] - gp).abs() < 0.5 && (r[1] as i32) & 32 == 0 { ppv += mass * v; } else if !((r[0] - gsh).abs() < 0.5 && (r[1] as i32) & 32 == 0) && !ss.get(s).copied().unwrap_or(false) { lpv += mass * v; } else if ss.get(s).copied().unwrap_or(false) && !((r[0] - gsh).abs() < 0.5 && (r[1] as i32) & 32 == 0) { lpv += mass * v; } }
              println!("  gsP f{f}: 판 덩어리 {gp} M {:.1} · 물리 뒤 Σmv {:.2} · 맞춤 뒤 {ppv:.2} · 덩어리 밖(풀린 탄 포함) {lpv:.2}", p0[0], p1[3]);
              println!("  gs f{f}: 탄 덩어리 {gsh} M {:.1} (지금 {mm:.1}) · 물리 뒤 Σmv {:.2} · 평균통로 {:.3}/{:.0} · 실제 {:.3} · 벽 {:.3}/{:.0} · 맞춤 뒤 Σmv {pv:.2}", g0[0], g1[3], g2[1], g2[3], g5[0], g6[0], g6[3]); }
            { let (a0, a1, a2) = (e.read_dbg(0), e.read_dbg(1), e.read_dbg(2)); let n = e.rb.n.min(a2.len() / 8);
              let tot = |a: &Vec<[f32; 4]>, k: usize| -> [f64; 4] { let mut t = [0.0f64; 4]; for s in 0..n { let q = a[s * 8 + 1]; if q[0] < 0.5 { continue; } let r = a[s * 8 + 2]; if (r[1] as i32) & 1 != 0 { continue; } let m0 = e.db.table_mass(q[0] as usize) as f64; t[cls(s)] += m0 * a[s * 8][k] as f64; } t };
              let (t0, t1, t2) = (tot(&a0, 2), tot(&a1, 2), tot(&a2, 2)); let mut t3 = [0.0f64; 4]; for s in 0..n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let r = e.rb.data[s * 8 + 2]; if (r[1] as i32) & 1 != 0 { continue; } t3[cls(s)] += e.db.table_mass(q[0] as usize) as f64 * e.rb.data[s * 8][2] as f64; }
              let sm = |t: [f64; 4]| t.iter().sum::<f64>();
              { let en = |a: &Vec<[f32; 4]>| { let t = e.totals_of(a, n); (t.ke_j, t.heat_j) }; let (k0, h0) = en(&a0); let (k1, h1) = en(&a1); let (k2, h2) = en(&a2); let tt = e.totals_of(&e.rb.data, n); let (k3, h3) = (tt.ke_j, tt.heat_j); let a3 = e.read_dbg(3); let (k25, h25) = en(&a3);
                println!("  passS f{f}: 형상 맞춤만 {:+.3} (운동 {:+.3} 열 {:+.3}) · 그 뒤 나머지 {:+.3}", k25 + h25 - k2 - h2, k25 - k2, h25 - h2, k3 + h3 - k25 - h25);
                println!("  passE f{f}: 운동+열 J 장갑 앞 {:.1} · 장갑 {:+.3} (운동 {:+.3} 열 {:+.3}) · 물리 {:+.3} (운동 {:+.3} 열 {:+.3}) · 맞춤·나머지 {:+.3} (운동 {:+.3} 열 {:+.3})", k0 + h0, k1 + h1 - k0 - h0, k1 - k0, h1 - h0, k2 + h2 - k1 - h1, k2 - k1, h2 - h1, k3 + h3 - k2 - h2, k3 - k2, h3 - h2); }
              println!("  pass f{f}: Σmvx(고정 빼고) 장갑 앞 {:.1} · 장갑 {:+.2} · 물리 {:+.2} · 맞춤·나머지 {:+.2} | 물리 몫 탄 {:+.2} 덩어리 {:+.2} 깨짐 {:+.2} 낱개 {:+.2} | 맞춤 몫 탄 {:+.2} 덩어리 {:+.2} 깨짐 {:+.2} 낱개 {:+.2}", sm(t0), sm(t1) - sm(t0), sm(t2) - sm(t1), sm(t3) - sm(t2), t2[0]-t1[0], t2[1]-t1[1], t2[2]-t1[2], t2[3]-t1[3], t3[0]-t2[0], t3[1]-t2[1], t3[2]-t2[2], t3[3]-t2[3]); }
            { let (a0, a1) = (e.read_dbg(0), e.read_dbg(1)); let n = e.rb.n.min(a0.len() / 8).min(a1.len() / 8);
              // 장갑 패스가 바꾼 Σm·vx (탄 덩어리 입자 / 그 밖), 받는 쪽 장부 몫(armor가 적은 dp 합)
              let mut cs = [0.0f64; 4]; let mut ca = [0.0f64; 4]; let mut nch = [0usize; 4]; let mut big: Vec<(f64, usize, i32, f32)> = vec![];
              for s in 0..n { let q = a0[s * 8 + 1]; if q[0] < 0.5 { continue; } let mass = e.db.table_mass(q[0] as usize) as f64; let dvx = (a1[s * 8][2] - a0[s * 8][2]) as f64 * mass;
                let c = cls(s); cs[c] += dvx; if dvx.abs() > 1e-9 { nch[c] += 1; } if c == 0 { big.push((dvx, s, a1[s * 8 + 2][1] as i32, a1[s * 8 + 2][0])); }
                let x = xf[s]; let _ = x; }
              for s in 0..np.min(e.rb.n) { let a = xf[4 * np + s]; if a[0] > 0.5 { ca[cls(s)] += a[1] as f64; } }
              big.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
              println!("  armorΔ f{f}: Σm·Δvx 탄 {:+.2} 덩어리 {:+.2} 깨짐 {:+.2} 낱개 {:+.2} (바뀐 입자 {:?}) · 장부 적힌 dp 탄 {:+.2} 덩어리 {:+.2} 깨짐 {:+.2} 낱개 {:+.2} · 탄 가장 큰 감속 {:?}", cs[0], cs[1], cs[2], cs[3], nch, ca[0], ca[1], ca[2], ca[3], &big[..big.len().min(4)]); }
            if std::env::var("LSM_PDBG").is_ok() { let mut t = [0.0f64; 4]; for s in 0..np.min(e.rb.n) { let x = xf[5 * np + s]; for k in 0..4 { t[k] += x[k] as f64; } } println!("  lsmP f{f}: 판 장부 {:+.2} · 판 phys 속도 변화 {:+.2} · phys 시작 판 운동량 {:+.2} · 판 S.zw {:+.2}", t[0], t[1], t[2], t[3]); }
            println!("  dpE f{f}: 탄 {:+.2} 덩어리 {:+.2} 깨짐 {:+.2} 낱개 {:+.2}", dpe[0], dpe[1], dpe[2], dpe[3]);
            let nm = ["탄", "덩어리", "깨짐", "낱개"];
            let mut line = format!("  led f{f}: 적힘 {nw}개 ·");
            line += &format!(" 장부 없이 바뀜 탄 {:+.2} 덩어리 {:+.2} 깨짐 {:+.2} 낱개 {:+.2} (까닭: 표적없음 {:+.2} 낱개 {:+.2} 멈춘깨짐 {:+.2} 무른덩어리 {:+.2}) ·", lost[0], lost[1], lost[2], lost[3], lcat[1], lcat[2], lcat[3], lcat[4]);
            for a in 0..4 { for b in 0..4 { if w[a][b].abs() > 0.05 { line += &format!(" {}→{} {:+.1}", nm[a], nm[b], w[a][b]); } } }
            let pay: Vec<f64> = (0..4).map(|b| (0..4).map(|a| w[a][b]).sum()).collect();
            line += &format!(" | 낼 몫(받는 쪽별) 탄 {:+.1} 덩어리 {:+.1} 깨짐 {:+.1} 낱개 {:+.1} · 받은 장부 탄 {:+.1} 덩어리 {:+.1} 깨짐 {:+.1} 낱개 {:+.1} · 빠른충돌장부 {:+.1}/{:+.1}/{:+.1}/{:+.1}", -pay[0], -pay[1], -pay[2], -pay[3], got[0], got[1], got[2], got[3], got2[0], got2[1], got2[2], got2[3]);
            // 빠른 충돌 장부(XFER2): 이번 단계에 쓴 것(x.w가 가장 큰 단계) — 다음 단계에 받는 쪽이 읽어야 한다
            let mut stmax = -1.0f32; for s in 0..np.min(e.rb.n) { for h in 1..3 { stmax = stmax.max(xf[h * np + s][3]); } }
            let mut w2 = [0.0f64; 4]; let mut n2 = 0; for s in 0..np.min(e.rb.n) { for h in 1..3 { let a = xf[h * np + s]; if a[3] == stmax && a[0] > 0.5 { let t = a[0].round() as usize - 1; if t < e.rb.n { w2[cls(t)] += a[1] as f64 * k; n2 += 1; } } } }
            line += &format!(" · 빠른충돌 이번에 씀({n2}개, 받을 쪽별 낼 몫) 탄 {:+.1} 덩어리 {:+.1} 깨짐 {:+.1} 낱개 {:+.1}", -w2[0], -w2[1], -w2[2], -w2[3]);
            println!("{line}");
            println!("  phys f{f}: 접촉힘(덩어리 상대) 탄 {:+.2} 덩어리 {:+.2} 깨짐 {:+.2} 낱개 {:+.2} · 접촉힘(낱개 상대) 탄 {:+.2} 덩어리 {:+.2} 깨짐 {:+.2} 낱개 {:+.2} · 물리 속도 변화 합(마지막 vel 위치 전) 탄 {:+.2} 덩어리 {:+.2} 깨짐 {:+.2} 낱개 {:+.2}", fb[0], fb[1], fb[2], fb[3], fl_[0], fl_[1], fl_[2], fl_[3], dv[0], dv[1], dv[2], dv[3]);
        }
        if std::env::var("PROBE_MOM").is_ok() { let (mut pb, mut pt, mut kb, mut kt) = (0.0f64, 0.0f64, 0.0f64, 0.0f64); let mut cat = [0.0f64; 3]; let mut msum = 0.0f64; let mut mb = 0.0f64; let mut mcat = [0.0f64; 3]; let mut py_ = 0.0f64; let mut pyc = [0.0f64; 4]; for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let m = q[0] as usize; if m == 0 { continue; } let p = e.rb.data[s * 8]; let mo = e.db.id("MOLTEN") as usize; let ms = (if m == mo && q[3] > 0.5 && q[3] < 999.0 { e.db.table_mass(q[3] as usize) * 0.92 } else { e.db.table_mass(m) }) as f64 * 1e-3; let vx = cells_to_ms(p[2]) as f64; let vy = cells_to_ms(p[3]) as f64; msum += ms; py_ += ms * vy; if ss.get(s).copied().unwrap_or(false) { pyc[3] += ms * vy; } else { let r2 = e.rb.data[s * 8 + 2]; let c2 = if (r2[1] as i32) & 32 != 0 { 1 } else if r2[0] > 0.5 { 0 } else { 2 }; pyc[c2] += ms * vy; } let k = 0.5 * ms * (vx * vx + vy * vy); if ss.get(s).copied().unwrap_or(false) { pb += ms * vx; kb += k; mb += ms; } else { pt += ms * vx; kt += k; let r = e.rb.data[s * 8 + 2]; let fl = r[1] as i32; let c = if fl & 32 != 0 { 1 } else if r[0] > 0.5 { 0 } else { 2 }; cat[c] += ms * vx; if q[0] as usize != e.db.id("WALL") as usize { mcat[c] += ms; } } } let h = e.totals().heat_j; println!("  mom f{f}: 탄 {pb:.1} 나머지 {pt:.1} (덩어리 {:.1} 깨짐 {:.1} 낱개 {:.1}) 합 {:.1} kg·m/s · y {py_:.1} (탄 {:.1} 덩어리 {:.1} 깨짐 {:.1} 낱개 {:.1}) · 질량 {msum:.3} kg (탄 {mb:.2} 덩어리 {:.2} 깨짐 {:.2} 낱개 {:.2})", cat[0], cat[1], cat[2], pb + pt, pyc[3], pyc[0], pyc[1], pyc[2], mcat[0], mcat[1], mcat[2]); println!("      · 운동 탄 {kb:.0} 나머지 {kt:.0} 열 {h:.0} 합 {:.0} J", kb + kt + h as f64); }
        // PROBE_THIST: 표적 재질 입자 온도 분포 (열이 몇 입자에 몰렸는지)
        if std::env::var("PROBE_THIST").is_ok() { let pm = e.db.id(&plate_mat); let mut b = [0; 7]; let mut ex = 0.0f64; let mut top = 0.0f64; let mut ts: Vec<f32> = Vec::new(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize != pm || ss.get(s).copied().unwrap_or(false) { continue; } let t = q[1]; ts.push(t); let k = if t < 60.0 { 0 } else if t < 100.0 { 1 } else if t < 200.0 { 2 } else if t < 300.0 { 3 } else if t < 400.0 { 4 } else if t < 600.0 { 5 } else { 6 }; b[k] += 1; let hc = e.heat_c(pm, q[3] as usize) as f64; ex += (t as f64 - 22.0).max(0.0) * hc; } ts.sort_by(|a, b| b.partial_cmp(a).unwrap()); for t in ts.iter().take(10) { let hc = e.heat_c(pm, 0) as f64; top += (*t as f64 - 22.0).max(0.0) * hc; } println!("  thist f{f}: <60 {} | 60~100 {} | 100~200 {} | 200~300 {} | 300~400 {} | 400~600 {} | 600+ {} · 판(탄 빼고) 열 {:.0} J 중 상위 10입자 {:.0} J · 판 최고 {:.0}°C", b[0], b[1], b[2], b[3], b[4], b[5], b[6], ex, top, ts.first().copied().unwrap_or(0.0)); }
        // PROBE_SPIKE: 탄 축에서 6칸 넘게 벗어나 빠르게 움직이는 입자 종류 (가시 자국을 긋는 것)
        if std::env::var("PROBE_SPIKE").is_ok() { let mut k: std::collections::BTreeMap<String, (i32, f32)> = Default::default(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let m = q[0] as usize; if m == 0 { continue; } let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2]; let sp = (p[2] * p[2] + p[3] * p[3]).sqrt(); if (p[1] - py).abs() < 6.0 || sp < 1.5 || p[0] < px - 6.0 { continue; } let en = k.entry(format!("{}/fl{}/g{}", e.db.mats[m].name, r[1] as i32, (r[0] > 0.5) as i32)).or_insert((0, 0.0)); en.0 += 1; en.1 = en.1.max(cells_to_ms(sp)); if cells_to_ms(sp) > 200.0 && en.0 <= 3 { println!("    가시 {} ({:.1},{:.1}) v ({:.2},{:.2}) g {} fl {}", e.db.mats[m].name, p[0], p[1], p[2], p[3], r[0], r[1] as i32); } } println!("  가시 f{f}: {:?}", k); }
        // PROBE_FRAG: 탄이 아닌 입자(표적 조각)와 탄에서 떨어진 조각이 탄보다 빠르거나 탄 머리보다 앞서 나가는지, 운동 에너지 합
        if std::env::var("PROBE_FRAG").is_ok() {
            let vb = (vx * vx + vy * vy).sqrt(); let ke = |m: usize, vv: f32| 0.5 * e.db.table_mass(m) as f64 * 1e-3 * (cells_to_ms(vv) as f64).powi(2);
            let (mut faster, mut ahead, mut ahead_t, mut vmax, mut ke_t, mut ke_b, mut ke_bf, mut nf) = (0, 0, 0, 0.0f32, 0.0f64, 0.0f64, 0.0f64, 0);
            let mut amax = -1e9f32; let mut akind: std::collections::BTreeMap<String, i32> = Default::default(); let (mut ymn, mut ymx, mut rel, mut rvm) = (1e9f32, -1e9f32, 0, 0.0f32);
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let m = q[0] as usize; if m == 0 { continue; } let p = e.rb.data[s * 8]; let sp = (p[2] * p[2] + p[3] * p[3]).sqrt();
                let r = e.rb.data[s * 8 + 2];
                if ss.get(s).copied().unwrap_or(false) { ymn = ymn.min(p[1]); ymx = ymx.max(p[1]); if (r[0] - g).abs() > 0.5 { rel += 1; rvm = rvm.max(sp); } ke_b += ke(m, sp); if (r[0] - g).abs() > 0.5 { ke_bf += ke(m, sp); nf += 1; } if (r[0] - g).abs() > 0.5 && p[0] > front[0] + 1.5 { ahead_t += 1; amax = amax.max(p[0] - front[0]); } continue; }
                if sp < 0.02 { continue; } ke_t += ke(m, sp); vmax = vmax.max(sp);
                if sp > vb * 1.05 && sp > 0.1 { faster += 1; } if p[0] > front[0] + 1.5 && sp > 0.1 { ahead += 1; amax = amax.max(p[0] - front[0]); *akind.entry(format!("{}/fl{}/g{}/{}", e.db.mats[m].name, r[1] as i32, (r[0] > 0.5) as i32, if sp > vb * 1.05 { "빠름" } else { "-" })).or_insert(0) += 1; } }
            println!("  파편 f{f}: 탄 높이 {:.1}칸 풀린 {rel}(최고 {:.0} m/s) · 탄 {:.0} m/s · 탄보다 빠른 표적 입자 {faster} (최고 {:.0} m/s) · 탄 머리보다 앞선 빠른 표적 입자 {ahead} · 앞선 탄 조각 {ahead_t} (최대 {:.1}칸) · 운동 에너지 탄 {:.0} J(떨어진 조각 {nf}개 {:.0} J) 표적 {:.0} J {:?}", ymx - ymn + 1.0, cells_to_ms(rvm), cells_to_ms(vb), cells_to_ms(vmax), amax.max(0.0), ke_b, ke_bf, ke_t, akind);
        }
        if std::env::var("PROBE_BAD").is_ok() {
            // 판 뒤 파편(behind-armor debris): 판 뒷면 뒤에 있는 판 재질·떨어진 탄 조각의 수, 속도, 탄 축에서 벌어진 각, 그리고 판에 남은 입자 중 빛나는 것(525°C 넘음)
            let pm = e.db.id(&plate_mat); let (mut nb, mut nbt, mut vsum, mut vmax) = (0, 0, 0.0f32, 0.0f32); let mut angs: Vec<f32> = Vec::new(); let (mut g525, mut g800, mut gmax) = (0, 0, 0.0f32);
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2];
                let dd = (p[0] - px) * inn[0] + (p[1] - py) * inn[1]; let mine = ss.get(s).copied().unwrap_or(false); let inbody = mine && ins(s, r[0]);
                if !mine && q[0] as usize == pm && dd <= th + 1.5 && dd >= -1.0 && ((r[1] as i32) & 1 != 0 || r[0] > 0.5) && (r[1] as i32) & 32 == 0 { if q[1] > 525.0 { g525 += 1; } if q[1] > 800.0 { g800 += 1; } gmax = gmax.max(q[1]); }
                let platey = q[0] as usize == pm || (q[3] as usize == pm && e.db.mats[q[0] as usize].kind >= 3);
                if dd > th + 1.5 && p[0] < px + 200.0 && ((!mine && platey) || (mine && !inbody)) { let sp = (p[2] * p[2] + p[3] * p[3]).sqrt(); if sp < 0.05 { continue; }
                    if mine { nbt += 1; } else { nb += 1; } if std::env::var("PROBE_BADLIST").is_ok() { println!("    badp#{s} {} fl{} g{:.0} T{:.0} p({:.1},{:.1}) v({:.0},{:.0}) m/s", e.db.mats[q[0] as usize].name, r[1] as i32, r[0], q[1], p[0], p[1], cells_to_ms(p[2]), cells_to_ms(p[3])); } vsum += sp; vmax = vmax.max(sp); let a = (p[2] * inn[1] - p[3] * inn[0]).atan2(p[2] * inn[0] + p[3] * inn[1]).to_degrees().abs(); angs.push(a); } }
            if std::env::var("PROBE_SPLIST").is_ok() { for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; if q[0] < 0.5 || (r[1] as i32 & F_SPALL) == 0 { continue; } let p = e.rb.data[s * 8]; println!("    sp#{s} {} T{:.0} p({:.1},{:.1}) v({:.0},{:.0}) m/s fl{}", e.db.mats[q[0] as usize].name, q[1], p[0], p[1], cells_to_ms(p[2]), cells_to_ms(p[3]), r[1] as i32); } }
            if std::env::var("PROBE_HOTLIST").is_ok() { for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 || q[1] < 700.0 { continue; } let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2]; println!("    hot#{s} {} T{:.0} p({:.1},{:.1}) v({:.2},{:.2}) fl{} g{:.0} mine{}", e.db.mats[q[0] as usize].name, q[1], p[0], p[1], p[2], p[3], r[1] as i32, r[0], ss.get(s).copied().unwrap_or(false)); } }
            angs.sort_by(|a, b| a.partial_cmp(b).unwrap()); let n = angs.len();
            let pc = |k: f32| if n > 0 { angs[((n - 1) as f32 * k) as usize] } else { 0.0 };
            println!("  bad f{f} 판 뒤 파편(녹은 것 포함): 판 {nb} 탄 조각 {nbt} · 평균 {:.0} 최고 {:.0} m/s · 각 중앙 {:.0}° 90% {:.0}° · 판에 붙은 채 빛나는 입자 525°C {g525} 800°C {g800} 최고 {gmax:.0}°C", cells_to_ms(vsum / n.max(1) as f32), cells_to_ms(vmax), pc(0.5), pc(0.9));
        }
        // PROBE_FLASH(입구 섬광 에너지 수지, 물리는 안 바꿈): 판 앞(입구 쪽)과 판 뒤로 나온 풀린 금속을 상태별 질량으로 세고,
        // 미세 가루 몫(FLASH_FINE, 기본 1.5%)과 증기 전부가 공기 중에서 탄다면 낼 수 있는 연소 열(MJ/kg: 텅스텐 4.6·철 7.4·구리 2.5·납 1.1·알루미늄 31)을 잰다
        if std::env::var("PROBE_FLASH").is_ok() {
            let fine: f64 = std::env::var("FLASH_FINE").ok().and_then(|v| v.parse().ok()).unwrap_or(0.015);
            let hc = |name: &str| -> f64 { match name { "TUNG" => 4.6, "STEEL" | "IRON" | "FE" => 7.4, "COPPER" => 2.5, "LEAD" => 1.1, "ALUM" => 31.0, "TITAN" => 19.7, "DU" | "U" => 4.6, _ => 0.0 } };
            let key_of = |m: usize| -> String { e.db.ids.iter().find(|(_, v)| **v == m).map(|(k, _)| k.clone()).unwrap_or_default() };
            let mut side = [[0.0f64; 4]; 3]; // [앞, 뒤, 판 줄 안(구멍 속)][고체 질량, 녹은 질량, 증기 질량, 탈 수 있는 열 J]
            let mut nside = [0usize; 3];
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2];
                let m = q[0] as usize; let kd = e.db.mats[m].kind; let base = if kd >= 3 && q[3] > 0.5 { q[3] as usize } else { m };
                let h = hc(&key_of(base)); if h <= 0.0 { continue; }
                let mine = ss.get(s).copied().unwrap_or(false); if mine && ins(s, r[0]) { continue; } let loose = r[0] < 0.5 || (r[1] as i32) & 32 != 0; if !loose { continue; }
                let dd = (p[0] - px) * inn[0] + (p[1] - py) * inn[1]; let k = if dd < -1.0 { 0 } else if dd > th + 1.5 { 1 } else { 2 };
                let kg = e.db.table_mass(m) as f64 * 1e-3; let st = if kd >= 4 { 2 } else if kd == 3 { 1 } else { 0 };
                side[k][st] += kg; nside[k] += 1; side[k][3] += kg * h * 1e6 * if st == 2 { 1.0 } else { fine };
            }
            for (k, nm) in ["입구 앞", "판 뒤", "구멍 속"].iter().enumerate() { println!("  flash f{f} {nm}: 풀린 금속 {}개 · 고체 {:.1} g 녹은 것 {:.1} g 증기 {:.2} g · 탈 수 있는 열(가루 {:.1}%·증기 전부) {:.0} J", nside[k], side[k][0] * 1e3, side[k][1] * 1e3, side[k][2] * 1e3, fine * 100.0, side[k][3]); }
        }
        if std::env::var("SPLASH_DBG").is_ok() { let mut v = Vec::new(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; if q[0] < 0.5 || (r[1] as i32) & 4194304 == 0 { continue; } let p = e.rb.data[s * 8]; v.push(format!("({:.0},{:.0} v{:.0},{:.0} T{:.0})", p[0], p[1], cells_to_ms(p[2]), cells_to_ms(p[3]), q[1])); } println!("  splash f{f}: {}개 {}", v.len(), v.iter().take(60).cloned().collect::<Vec<_>>().join(" ")); }
        // PROBE_TANH: 탄 입자를 (덩어리 여부, 깨짐, 재질)별로 세고 평균 속도 (SHATTER 부서짐 확인)
        if std::env::var("PROBE_TANH").is_ok() { let mut h: std::collections::BTreeMap<(bool, bool, String), (u32, f32, f32)> = Default::default(); for s in 0..e.rb.n { if !ss.get(s).copied().unwrap_or(false) { continue; } let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; let p = e.rb.data[s * 8]; let c = h.entry((r[0] > 0.5, (r[1] as i32) & 32 != 0, e.db.mats[q[0] as usize].name.clone())).or_default(); c.0 += 1; c.1 += cells_to_ms(p[2]); c.2 += cells_to_ms(p[3]).abs(); } let v: Vec<String> = h.iter().map(|((g, b, m), c)| format!("{}{}{m} {}개 vx {:.0} |vy| {:.0}", if *g { "덩어리 " } else { "" }, if *b { "깨진 " } else { "" }, c.0, c.1 / c.0 as f32, c.2 / c.0 as f32)).collect(); println!("  tanh f{f}: {}", v.join(" · ")); }
        if std::env::var("PROBE_EMB").is_ok() { let (mut n, mut xs, mut vx, mut xmx, mut xmn, mut nb) = (0, 0.0f32, 0.0f32, -1e9f32, 1e9f32, 0); for s in 0..e.rb.n { if !ss.get(s).copied().unwrap_or(false) { continue; } let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2]; n += 1; xs += p[0]; vx += p[2]; xmx = xmx.max(p[0]); xmn = xmn.min(p[0]); if (r[1] as i32) & 32 != 0 { nb += 1; } }
            let (mut n2, mut v2) = (0, 0.0f32); for s in 0..e.rb.n { if !ss.get(s).copied().unwrap_or(false) { continue; } let p = e.rb.data[s * 8]; if p[0] > xmx - 40.0 { n2 += 1; v2 += p[2]; } } { let mine: Vec<[f32; 4]> = (0..e.rb.n).filter(|&s| ss.get(s).copied().unwrap_or(false) && (e.rb.data[s * 8 + 2][1] as i32) & 32 == 0).map(|s| e.rb.data[s * 8]).collect(); let mut tl: Vec<String> = Vec::new();
              for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let r = e.rb.data[s * 8 + 2]; let mineb = ss.get(s).copied().unwrap_or(false) && (r[1] as i32) & 32 == 0; if mineb { continue; } let p = e.rb.data[s * 8]; if p[0] < xmn - 2.0 || p[0] > xmx + 2.0 { continue; }
                if mine.iter().any(|m| (m[0] - p[0]).powi(2) + (m[1] - p[1]).powi(2) < 1.44) && tl.len() < 6 { tl.push(format!("{}#{} fl{} g{:.0} v({:.1},{:.1})", e.db.mats[q[0] as usize].name, s, r[1] as i32, r[0], cells_to_ms(p[2]), cells_to_ms(p[3]))); } }
              println!("    emb 닿은 것 {:?}", tl); }
            println!("    emb 앞쪽 40칸 {n2}개 vx {:.1} m/s", cells_to_ms(v2 / n2.max(1) as f32)); let nf = n.max(1) as f32; println!("  emb f{f}: 탄 {n}개 x 평균 {:.1} [{xmn:.1}..{xmx:.1}] 화면 폭 {} vx {:.1} m/s 깨짐 {nb}", xs / nf, e.w, cells_to_ms(vx / nf)); }
        // 판 뒤쪽으로 나간 판 입자 (후면 파편)
        let mut spall = 0; let mut spall_fast = 0; let mut broken = 0; let mut thru = 0; let mut flagged = 0; let mut pen = 0; let mut jets = 0; let mut jx = 0.0f32; let mut cu = 0; let mut pmaxt = -300.0f32; let mut hot = 0;
        for s in 0..e.rb.n {
            let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
            let r = e.rb.data[s * 8 + 2]; if (r[0] - plate).abs() > 0.5 && r[0] > 0.5 { /* 다른 덩어리 */ }
            let p = e.rb.data[s * 8];
            let dd = (p[0] - px) * inn[0] + (p[1] - py) * inn[1];
            let is_plate_mat = q[0] as usize == e.db.id(&plate_mat) || (r[1] as i32 & 32) != 0;
            if (r[1] as i32 & 32) != 0 && !ins(s, r[0]) { broken += 1; }
            if (r[1] as i32 & F_SPALL) != 0 { flagged += 1; }
            if (r[1] as i32 & 2048) != 0 && ins(s, r[0]) { pen += 1; }
            if (r[1] as i32 & F_JET) != 0 { jets += 1; jx = jx.max(p[0]); }
            if q[0] as usize == e.db.id("COPPER") { cu += 1; }
            if q[0] as usize == e.db.id(&plate_mat) && !ss.get(s).copied().unwrap_or(false) { pmaxt = pmaxt.max(q[1]); if q[1] > 60.0 { hot += 1; } }
            if ins(s, r[0]) && dd > th + 1.0 && (r[1] as i32 & 32) == 0 { thru += 1; }
            if dd > th + 1.5 && !ins(s, r[0]) && is_plate_mat && p[0] < px + 120.0 { spall += 1; if (p[2] * p[2] + p[3] * p[3]).sqrt() > 0.05 { spall_fast += 1; } }
        }
        // 구멍 깊이: 탄 축 위(±1칸)에서 판 앞면부터 처음 남아 있는 판 입자까지 (0도 판 기준)
        let pm = e.db.id(&plate_mat);
        let mut hole = th;
        for s in 0..e.rb.n {
            let q = e.rb.data[s * 8 + 1]; if q[0] as usize != pm { continue; }
            let r = e.rb.data[s * 8 + 2]; if (r[1] as i32 & 32) != 0 { continue; }
            let p = e.rb.data[s * 8];
            let d = (p[0] - px) * inn[0] + (p[1] - py) * inn[1]; let lat = -(p[0] - px) * inn[1] + (p[1] - py) * inn[0];
            if lat.abs() <= 1.0 && d >= 0.0 && d < hole { hole = d; }
        }
        let depth = hole;
        if std::env::var("PROBE_PM").is_ok() {
            let (mut mx, mut np, mut nn, mut mxp) = (0.0f32, 0, 0, 0.0f32); let mut gsm: HashMap<i64, (usize, usize)> = HashMap::new();
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize != pm { continue; } let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2];
                let m = e.db.table[(pm * e.db.mtw) * 4 + 1]; mx += m * p[2]; nn += 1; if r[1] as i32 & 1 != 0 { np += 1; } mxp = mxp.max(p[2]);
                let en = gsm.entry(r[0] as i64).or_default(); en.0 += 1; if r[1] as i32 & 1 != 0 { en.1 += 1; } }
            println!("  판 운동량 x {mx:.1} · 입자 {nn} · 고정 {np} · 최고 vx {mxp:.2} · 덩어리 {gsm:?}");
        }
        if std::env::var("PROBE_KE").is_ok() {
            // 탄·판 운동 에너지와 열 (J): 에너지가 어디서 생기는지 보려고
            let (mut kr, mut kp, mut ko) = (0.0f64, 0.0f64, 0.0f64);
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2];
                let ms = e.db.table_mass(q[0] as usize) as f64; let vr = crate::engine::cells_to_ms((p[2] * p[2] + p[3] * p[3]).sqrt(), e.db.sub) as f64; let k = 0.5 * ms * 1e-3 * vr * vr;
                if (r[0] - g).abs() < 0.5 { kr += k; } else if q[0] as usize == pm { kp += k; } else { ko += k; } }
            let t = e.totals(); if std::env::var("JOINT_DBG").is_ok() { println!("    탄 덩어리 {g}"); e.joint_dump(); }
            if std::env::var("PROBE_KE").as_deref() == Ok("2") {
                let mut hot: Vec<(f32, usize)> = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] > 0.5).map(|s| (e.rb.data[s * 8 + 1][1], s)).collect();
                hot.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
                for &(t, s) in hot.iter().take(5) { let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2]; println!("    뜨거움 {t:.0}°C ({:.1},{:.1}) 덩어리 {} 깃발 {} 재질 {}", p[0], p[1], r[0], r[1] as i32, e.db.mats[e.rb.data[s * 8 + 1][0] as usize].name); }
            }
            println!("  KE 탄 {kr:.0} · 판 {kp:.0} · 기타 {ko:.0} · 합 {:.0} · 열 {:.0} · 합+열 {:.0}", kr + kp + ko, t.heat_j, kr + kp + ko + t.heat_j);
        }
        if depth > -1.0 && first_hit.is_none() { first_hit = Some(e.frame_no); }
        if std::env::var("MPM_DBG").is_ok() { e.mpm_dump(&[0, 30, 60, 100, 105, 150, 209]); }
        // PROBE_GRP=덩어리: 그 덩어리였던 입자들(쏘기 직전 번호 기준)이 지금 어디·어떤 상태인지 (판 휨 켬에서 앞판이 사라지던 것 찾기)
        if let Some(g0) = std::env::var("PROBE_GRP").ok().and_then(|v| v.parse::<f32>().ok()) { PGRP.with(|m| { let mut m = m.borrow_mut(); if m.is_empty() { *m = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] > 0.5 && (e.rb.data[s * 8 + 2][0] - g0).abs() < 0.5).collect(); }
            let mut by: std::collections::BTreeMap<(i64, i32), (u32, f32, f32, f32, f32, f32)> = Default::default(); let mut dead = 0;
            for &s in m.iter() { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { dead += 1; continue; } let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2]; let c = by.entry((r[0] as i64, r[1] as i32 & !1)).or_insert((0, 1e9, -1e9, 0.0, 0.0, 0.0)); c.0 += 1; c.1 = c.1.min(p[0]); c.2 = c.2.max(p[0]); c.3 += p[1]; c.4 += p[2]; c.5 += q[1]; }
            println!("    덩어리 {g0} 입자 {}개 (없어짐 {dead})", m.len()); { let mut ix: Vec<usize> = m.clone(); ix.sort(); if !ix.is_empty() { let mut runs = String::new(); let mut st = ix[0]; let mut pv = ix[0]; for &k in ix.iter().skip(1) { if k != pv + 1 { runs += &format!(" {st}-{pv}"); st = k; } pv = k; } runs += &format!(" {st}-{pv}"); println!("      번호 구간:{}", runs.chars().take(400).collect::<String>()); } } if std::env::var("PROBE_GRPALL").is_ok() { let mut gs: std::collections::BTreeMap<i64, (u32, f32, f32, f32, f32)> = Default::default(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let r = e.rb.data[s * 8 + 2]; let p = e.rb.data[s * 8]; let c = gs.entry(r[0] as i64).or_insert((0, 1e9, -1e9, 0.0, 0.0)); c.0 += 1; c.1 = c.1.min(p[0]); c.2 = c.2.max(p[0]); c.3 += p[1]; c.4 += p[2]; } for (g, c) in &gs { println!("      덩어리 {g}: {}개 x {:.0}~{:.0} 평균 y {:.0} vx {:.2}", c.0, c.1, c.2, c.3 / c.0 as f32, c.4 / c.0 as f32); } } for ((g, f), c) in &by { let n = c.0 as f32; println!("      → 덩어리 {g} 깃발 {f:x}: {}개 x {:.0}~{:.0} 평균 y {:.0} vx {:.2} 온도 {:.0}", c.0, c.1, c.2, c.3 / n, c.4 / n, c.5 / n); } }); }
        if let Ok(tg) = std::env::var("PROBE_TOUCH") { let tg: f32 = tg.parse().unwrap_or(12.0); let mut cnt: std::collections::BTreeMap<(i64, i32, String), (u32, f32)> = Default::default();
            let rod: Vec<usize> = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] > 0.5 && (e.rb.data[s * 8 + 2][0] - tg).abs() < 0.5).collect();
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let r = e.rb.data[s * 8 + 2]; if (r[0] - tg).abs() < 0.5 { continue; } let p = e.rb.data[s * 8];
                let mut best = 9.0f32; for &k in &rod { let o = e.rb.data[k * 8]; let d = ((p[0] - o[0]).powi(2) + (p[1] - o[1]).powi(2)).sqrt(); best = best.min(d); }
                if best < 1.1 && std::env::var("PROBE_TOUCHP").is_ok() { println!("      닿은 s{s} ({:.2},{:.2}) v=({:.3},{:.3}) 덩어리 {} 깃발 {:x}", p[0], p[1], p[2], p[3], r[0], r[1] as i32); }
                if best < 1.1 { let c = cnt.entry((r[0] as i64, r[1] as i32, e.db.mats[q[0] as usize].name.clone())).or_insert((0, 0.0)); c.0 += 1; c.1 += p[2]; } }
            { let (mut x0, mut x1, mut y0, mut y1) = (1e9f32, -1e9f32, 1e9f32, -1e9f32); for &k in &rod { let o = e.rb.data[k * 8]; x0 = x0.min(o[0]); x1 = x1.max(o[0]); y0 = y0.min(o[1]); y1 = y1.max(o[1]); } println!("    탄 상자 x {x0:.1}~{x1:.1} y {y0:.1}~{y1:.1}"); }
            for ((g, f, m), (n, vx)) in &cnt { println!("    탄 닿음: 덩어리 {g} 깃발 {f:x} 재질 {m} {n}개 평균 vx {:.3}", vx / *n as f32); } }
        if let Ok(nv) = std::env::var("PROBE_NEAR") { let c: Vec<f32> = nv.split(',').filter_map(|x| x.parse().ok()).collect(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; if (p[0] - c[0]).abs() < 2.5 && (p[1] - c[1]).abs() < 2.5 { let r = e.rb.data[s * 8 + 2]; println!("   근처 s{s} p=({:.2},{:.2}) v=({:.3},{:.3}) 덩어리 {} 깃발 {:x} 재질 {} T {:.0}", p[0], p[1], p[2], p[3], r[0], r[1] as i32, e.db.mats[q[0] as usize].name, q[1]); } } }
        if std::env::var("MPM_PATH").is_ok() { let p = e.mpm_paths(); println!("    MPM 길: 빠른 {} · 전역 {} · 작은 단계 합 {} · 공유 마디 {}", p[0], p[1], p[2], p[3]); }
        if std::env::var("LSM_E").is_ok() { let (a, b) = e.lsm_energy(); let (mut hl, mut hp, mut ho) = (0.0f64, 0.0f64, 0.0f64); let (mut kl, mut kp, mut ko) = (0.0f64, 0.0f64, 0.0f64); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let h = (q[1] as f64 - 22.0).max(0.0) * 3.9; let p = e.rb.data[s * 8]; let k = 0.5 * 7.85e-3 * ((p[2] * p[2] + p[3] * p[3]) as f64) * (cells_to_ms(1.0) as f64).powi(2); let r = e.rb.data[s * 8 + 2]; if (r[1] as i32) & 32768 != 0 { hl += h; kl += k; } else if (r[0] - g).abs() < 0.5 { hp += h; kp += k; } else { ho += h; ko += k; } }
            println!("    판 입자 맞추기: 섞기로 줄임 {a:.1} J · 보정 속도로 늘림 {b:.1} J | 열 판 {hl:.0} 탄 {hp:.0} 나머지 {ho:.0} | 운동 판 {kl:.0} 탄 {kp:.0} 나머지 {ko:.0}"); }
        println!("f{f:3} tan n={n:3} c=({cx:5.1},{cy:5.1}) v=({vx:+.3},{vy:+.3}) |v|={:.3} 깊이={depth:+5.1} 최고{maxt:.0}°C | 판 부서짐 {broken} 뒤로 나감 {spall} (빠름 {spall_fast}) 파편표시 {flagged} | 판 뒤 탄 {thru} 파고듦 {pen} 분류 {jets}(앞끝 x {jx:.0}) 구리 {cu} | 표적 최고 {pmaxt:.0}°C 60°C 넘음 {hot}", (vx * vx + vy * vy).sqrt());
        if wall_gap >= 0.0 {
            // 벽 뒷면을 넘어간 입자: 벽 조각과 탄 몸통은 빼고 센다 (넘어가면 안 된다)
            let mut cross = 0; let mut cross_tan = 0;
            for s in 0..e.rb.n {
                let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 || wall_slots.contains(&s) { continue; }
                let p = e.rb.data[s * 8]; let xr = wall_x1 as f32 + (p[1] - y0 as f32) * wall_diag; if p[0] <= xr + 1.5 { continue; }
                let r = e.rb.data[s * 8 + 2];
                if ins(s, r[0]) { cross_tan += 1; } else { cross += 1; }
                if std::env::var("PROBE_WDBG").is_ok() && cross + cross_tan <= 4 { println!("        넘음 {} ({:.1},{:.1}) v=({:.2},{:.2}) fl={} T={:.0}", e.db.mats[q[0] as usize].name, p[0], p[1], p[2], p[3], r[1] as i32, q[1]); }
            }
            let wall_brk = wall_slots.iter().filter(|&&s| (e.rb.data[s * 8 + 2][1] as i32 & crate::engine::F_BROKEN) != 0 || e.rb.data[s * 8 + 1][0] < 0.5).count();
            // 벽에 구멍이 났으면(벽 입자가 부서짐) 그 구멍으로 나간 것은 지나간 게 아니다
            if wall_brk == 0 { wall_cross_max = wall_cross_max.max(cross); } else { wall_holed = true; }
            if std::env::var("PROBE_WDBG").is_ok() { println!("      벽 부서짐 {wall_brk}"); }
            println!("      벽 너머: 파편 {cross} · 탄 {cross_tan}");
        }
        if n == 0 { break; }
    }
    if wall_gap >= 0.0 { println!("벽 시험: 벽이 멀쩡할 때 벽을 넘어간 파편 최대 {wall_cross_max} (0이어야 함){}", if wall_holed { " · 벽이 뚫림" } else { "" }); }
    { let pm = e.db.id(&plate_mat); let left = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] as usize == pm && !ss.get(s).copied().unwrap_or(false)).count(); println!("남은 표적 재질 입자 {left} / {plate_n0}"); }
    println!("기록: {}", shot_notes(e, g).join(" · "));
    // 보존 검사: 발사 직후와 끝의 입자 수·질량·운동량·운동 에너지 (운동 에너지는 열·변형으로 줄어드는 게 맞고, 입자 수·질량은 같아야 한다)
    if let Some(a) = tot0 {
        let b = e.totals();
        // FLASH_BURN: 금속 가루 연소 열은 운동 에너지에서 온 게 아니니 비율에서 뺀다 (따로 줄에 적음)
        let chem = e.chem_j() - ch0; let chem_all = e.chem_j();
        if crate::engine::flash_burn() { println!("화학: 금속 가루 연소 열 {:.1} J (발사부터 {:.1} J) · 아래 '늘어난 열'·'끝 열'은 이 몫을 뺀 값", chem, chem_all); }
        let b = crate::engine::Totals { heat_j: b.heat_j - chem_all, ..b }; let a = crate::engine::Totals { heat_j: a.heat_j - (chem_all - chem), ..a };
        println!("보존: 입자 {}→{} · 질량 {:.2}→{:.2} ({:+.2}%) · 운동량 x {:.3}→{:.3} · 운동 에너지 {:.4}→{:.4} · 질량×온도 {:.0}→{:.0}",
            a.n, b.n, a.mass, b.mass, (b.mass / a.mass.max(1e-9) - 1.0) * 100.0, a.px, b.px, a.ke, b.ke, a.heat, b.heat);
        // 에너지: 잃은 운동 에너지를 같은 단위(질량×°C, 비열 0.5 kJ/kg·K)로 바꿔 늘어난 열과 견준다. 열이 더 많으면 에너지가 생긴 것
        // 실제 단위 장부 (엔진 Totals: ke_j 운동 에너지 J, heat_j 열용량 × (T − 주변) J). 열이 잃은 운동 에너지보다 많으면 에너지가 생긴 것
        if std::env::var("LSM_E").is_ok() { let (mut hl, mut ho) = (0.0f64, 0.0f64); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let h = (q[1] as f64 - 22.0).max(0.0) * 3.9; if (e.rb.data[s * 8 + 2][1] as i32) & 32768 != 0 { hl += h; } else { ho += h; } } println!("    열 나눔(강철 3.9 J/K 가정): 판 입자 {hl:.0} J · 나머지 {ho:.0} J");  let mut rows: std::collections::BTreeMap<i32, (f32, f32, f32)> = Default::default(); for s in 0..e.rb.n { if e.rb.data[s * 8 + 1][0] < 0.5 || (e.rb.data[s * 8 + 2][1] as i32) & 32768 == 0 { continue; } let p = e.rb.data[s * 8]; let r = rows.entry((p[1] / 5.0).floor() as i32).or_insert((0.0, 0.0, 0.0)); r.0 += p[0]; r.1 += 1.0; r.2 += e.rb.data[s * 8 + 7][0]; } println!("    판 모양(5칸 줄마다 평균 x / 쉼 x): {}", rows.iter().map(|(y, r)| format!("{}:{:.1}/{:.1}", y * 5, r.0 / r.1, r.2 / r.1)).collect::<Vec<_>>().join(" ")); }
        if std::env::var("PROBE_HEATCAT").is_ok() {
            // 재질 상태별 열(J): 고체·녹음·증기·플라스마 × 재질 이름, 공기 몫
            let mut m: std::collections::BTreeMap<String, (f64, usize, f32)> = Default::default();
            let (mo, va) = (e.db.id("MOLTEN"), e.db.id("VAPOR")); let pl = e.db.ids.get("PLASMA").copied().unwrap_or(usize::MAX);
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let q0 = q[0].round() as usize; if q0 == 0 { continue; }
                let base = if (q0 == mo || q0 == va || q0 == pl) && q[3] > 0.5 && (q[3] as usize) < e.db.mats.len() { q[3] as usize } else { q0 };
                let st = if q0 == mo { "녹음" } else if q0 == va { "증기" } else if q0 == pl { "플라스마" } else { "고체" };
                let h = e.heat_c(q0, base) as f64 * (q[1] as f64 - e.db.amb as f64);
                let k = format!("{}·{}", e.db.mats[base].name, st); let ent = m.entry(k).or_insert((0.0, 0, 0.0)); ent.0 += h; ent.1 += 1; ent.2 = ent.2.max(q[1]); }
            let v: Vec<String> = m.iter().filter(|(_, v)| v.0.abs() > 100.0).map(|(k, v)| format!("{k} {:.0} J({}개, 최고 {:.0}°C)", v.0, v.1, v.2)).collect();
            println!("열 나눔: {} · 공기 {:.0} J", v.join(" · "), e.rb.air_heat_j);
        }
        println!("절대: 처음 운동 에너지(발사 직후 추정) {:.1} J · 끝 열 {:.1} J (주변 기준)", 0.5 * e.db.table_mass(e.db.id(match case.as_str() { "rod" => "TUNG", "lead" | "pistol" => "LEAD", "copper" | "cupistol" => "COPPER", "du" => "DU", _ => "STEEL" })) as f64 * 1e-3 * (env("PROBE_MS", 1800.0) as f64).powi(2) * shot_n0 as f64, b.heat_j);
        println!("에너지: 잃은 운동 에너지 {:.1} J · 늘어난 열 {:.1} J · 비율 {:.2}", a.ke_j - b.ke_j, b.heat_j - a.heat_j, (b.heat_j - a.heat_j) / (a.ke_j - b.ke_j).max(1e-9));
        // 벽·화면 끝 쪽으로 빠져나간 열(벽 입자는 고정이라 데우지 않고 장부에만 적음): 장부 합 = 늘어난 열 + 빠져나간 열
        if std::env::var("EDIAG").is_ok() { let d = e.ediag(); let x: Vec<f64> = (0..84).map(|k| d[k] - ed0[k]).collect(); if std::env::var("ED_SHP").is_ok() || std::env::var("ED_K3").is_ok() { println!("  phys 열 더(J, ED_SHP): 결합 항복·끊김·소성 {:.0} · 빠른 마찰·벽 법선 {:.0} · 짓눌림·충돌 Eu·화면 끝 {:.0}", x[81], x[82], x[83]); } println!("진단(J): 물리 잃음 {:.0} 얻음 {:.0} (알짜 {:+.0}) · 맞춤 잃음 {:.0} 얻음 {:.0} (알짜 {:+.0}) · 맞춤이 지운 KE {:.0} 중 열 {:.0} · 물리 속도 상한 {:.0} · 화면 끝 {:.0}", x[0], x[1], x[1] - x[0], x[2], x[3], x[3] - x[2], x[4], x[5], x[6], x[7]); println!("  맞춤 나눔(알짜 J): 벽·고정 충격량 {:+.0} · 짓눌림·장부 충격량(s5) {:+.0} · 덩어리 속도로 섞기 {:+.0} · 자세 보정 속도 {:+.0} · (덩어리끼리 쌍 = 맞춤 알짜 − 나머지)", x[9] - x[8], x[11] - x[10], x[13] - x[12], x[15] - x[14]); println!("  물리 열(J): 짓누르는 일 {:.0} · 덩어리 쌍 ebH {:.0} · 장부 ledH {:.0} · 기타 dT·dTe {:.0}", x[16], x[17], x[18], x[19]); println!("  덩어리 입자가 받은 충격량·속도(J, −는 감속): 장부 {:+.0} (감속 {:.0} 가속 {:.0}) · 짓눌림 {:+.0} · 고정 입자가 지운 KE {:.0}", x[21] - x[20], x[20], x[21], x[23] - x[22], x[24]); println!("  덩어리 입자가 받은 장부 감속(J) 보낸 쪽별: 연성 충돌 열: 덩어리 낀 쌍(DAMP_HEAT면 감쇠 열과 섞임) {:.0} · 낱개끼리 {:.0} · 낱개 정확(COLL_EX) {:.0} · 낱개→벽 {:.0} · armor 장부 열 {:.0} | phys 넘김: 낱개 충돌 {:.0} · 나머지 {:.0} · 깨져 나감 {:.0}", x[25], 0.0, x[27], x[28], x[30], x[29], x[31], x[26]); println!("  armor 패스(J): 운동 잃음 {:.0} 얻음 {:.0} · 열 얻음 {:.0} 잃음 {:.0}", x[32], x[33], x[34], x[35]); println!("  물리 패스 운동+열(J): 금속 잃음 {:.0} 얻음 {:.0} · 금속 아님 잃음 {:.0} 얻음 {:.0}", x[36], x[37], x[38], x[39]); println!("  풀린 금속 운동 잃음 단계별(J): 접촉 전 {:.0} · 빠른 충돌·용수철 맞춤(dvc) {:.0} · 나머지 힘 {:.0} · 접촉 뒤~장부 전 {:.0} · 장부~끝 {:.0} · 결합 감쇠 열(BOND_DHEAT) {:.0}", x[40], x[41], x[42], x[43], x[44], x[45]); println!("  맞춤: 비연성 덩어리 입자 운동 잃음 {:.0} 얻음 {:.0}", x[46], x[47]); println!("  풀린 금속 아님(고체·가루) 운동 잃음 단계별(J): 접촉 전 {:.0} · 빠른 충돌·용수철 맞춤 {:.0} · 나머지 힘 {:.0} · 접촉 뒤~장부 전 {:.0} · 장부~끝 {:.0} | 비연성 쌍 충돌 열 {:.0} · 풀린 금속 아님 열 늘어남 {:.0} · 같은 것 운동 얻음 {:.0}", x[48], x[49], x[50], x[51], x[52], x[53], x[54], x[55]); println!("  풀린 금속 아님 열 출처(J): dTe {:.0} · dT(전도 빼고) {:.0} · 전도 {:.0} · ledH {:.0} · 찢기 {:.0} · 조각 따라잡기 {:.0}", x[56], x[57], x[58], x[59], x[60], x[61]); println!("  풀린 금속 나머지 힘 나눔(J, 잃음/얻음): 결합 {:.0}/{:.0} · 마찰 {:.0}/{:.0} · 액체 압력 {:.0}/{:.0} | 금속 액체(kind 3) 운동 잃음 {:.0}", x[62], x[63], x[64], x[65], x[66], x[67], x[68]); println!("  armor 장부 열 lj(J): 적음 {:.0} (음수 {:.0}) · 못 적음 {:.0} | phys가 받은 ledH 전체 {:.0}", x[69], x[71], x[70], x[18]); println!("  풀린 금속 dvc 잃음 나눔(J): COLL_EX 쌍 있음 {:.0} (그 열 {:.0}) · 빠른 충돌 있지만 COLL_EX 아님 {:.0} · 용수철만 {:.0}", x[73], x[72], x[74], x[75]); println!("  COLL_EX 아닌 빠른 충돌 상대별(대략 J): 치는 쪽 아님·연성 아님(뼈 등) {:.0} · 치는 쪽 아님·연성 금속 {:.0} · 그 밖 덩어리 {:.0} · 낱개·고정 {:.0}", x[76], x[77], x[78], x[79]); }
        { let wo = e.wall_out_j() - wq0; println!("장부: 잃은 운동 에너지 {:.1} J = 늘어난 열 {:.1} J + 빠져나간 열(벽) {:.1} J + 안 맞은 몫 {:.1} J · 합 비율 {:.2}", a.ke_j - b.ke_j, b.heat_j - a.heat_j, wo, (a.ke_j - b.ke_j) - (b.heat_j - a.heat_j) - wo, (b.heat_j - a.heat_j + wo) / (a.ke_j - b.ke_j).max(1e-9)); }
    }
    // 끝에 탄(발사 때 탄이던 입자) 온도: 최고·평균·녹는점 넘은 수. 벽·화면 끝에 부딪힌 탄이 통째로 녹는 것 같은 열 몰림을 잡는다 (84dd70c와 견줄 것)
    {
        let (mut tmax, mut tsum, mut n, mut hot) = (f32::MIN, 0.0f64, 0usize, 0usize);
        let mut smax = 0usize; let mut phase: std::collections::BTreeMap<String, usize> = Default::default();
        for s in 0..e.rb.n { if !ss.get(s).copied().unwrap_or(false) { continue; } let q = e.rb.data[s * 8 + 1]; let t = q[1]; if t > tmax { tmax = t; smax = s; } tsum += t as f64; n += 1; if t > 1000.0 { hot += 1; } *phase.entry(e.db.mats[(q[0] as usize).min(e.db.mats.len() - 1)].name.clone()).or_insert(0) += 1; }
        if n > 0 { let q = e.rb.data[smax * 8 + 1]; let r = e.rb.data[smax * 8 + 2]; let p = e.rb.data[smax * 8]; let mn = |m: usize| e.db.mats[m.min(e.db.mats.len() - 1)].name.clone(); let base = q[3] as usize;
            println!("탄 온도: 최고 {:.0}°C · 평균 {:.0}°C · 1000°C 넘음 {}/{}", tmax, tsum / n as f64, hot, n);
            println!("  가장 뜨거운 탄 입자 #{smax}: {}{} ({:.1},{:.1}) {:.0} m/s 덩어리 {:.0} 깃발 {} · 탄 입자 재질별 {:?}", mn(q[0] as usize), if (1..e.db.mats.len()).contains(&base) && (mn(q[0] as usize) == "MOLTEN" || mn(q[0] as usize) == "VAPOR") { format!("({})", mn(base)) } else { String::new() }, p[0], p[1], (p[2] * p[2] + p[3] * p[3]).sqrt() * crate::engine::CELL_M * 60.0 * e.db.sub as f32, r[0], r[1] as i32, phase); }
    }
}
fn inn0(ang: f32) -> f32 { ang.to_radians().cos() }
fn count(e: &Engine, g: f32) -> usize { (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] > 0.5 && (e.rb.data[s * 8 + 2][0] - g).abs() < 0.5).count() }
fn body(e: &Engine, g: f32, ss: &[bool]) -> (usize, f32, f32, f32, f32, [f32; 2], f32) {
    let (mut n, mut cx, mut cy, mut vx, mut vy, mut fx, mut fy, mut mt) = (0, 0.0, 0.0, 0.0, 0.0, -1e9f32, 0.0, -300.0f32);
    for s in 0..e.rb.n {
        let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
        if (e.rb.data[s * 8 + 2][0] - g).abs() > 0.5 && !ss.get(s).copied().unwrap_or(false) { continue; }
        let p = e.rb.data[s * 8];
        n += 1; cx += p[0]; cy += p[1]; vx += p[2]; vy += p[3]; mt = mt.max(q[1]);
        if p[0] > fx { fx = p[0]; fy = p[1]; }
    }
    let k = (n as f32).max(1.0);
    (n, cx / k, cy / k, vx / k, vy / k, [fx, fy], mt)
}

// ───────────────────────── 발사 기록: 입사각, 시선 두께, 잔여 속도, 후면 파편 ─────────────────────────
#[derive(Clone, Copy)]
struct Impact { at: [f32; 2], ang: f32, los: f32, mat: usize, dir: [f32; 2], nrm: [f32; 2] }
/// 판 뒤로 빠져나왔나: 탄 길 방향으로 시선 두께를 넘고, 겉면 법선 안쪽으로도 수직 두께를 넘어야 한다
/// (예전엔 탄 길 방향만 봐서, 얕은 각에서 판 겉면을 따라 미끄러져 튕겨 나간 탄도 '관통'으로 셌다)
fn behind(h: &Impact, p: [f32; 4], m: f32) -> bool { let (rx, ry) = (p[0] - h.at[0], p[1] - h.at[1]); rx * h.dir[0] + ry * h.dir[1] > h.los + m && (std::env::var("PASS_OLD").is_ok() || -(rx * h.nrm[0] + ry * h.nrm[1]) > (h.los * h.ang.to_radians().cos()).max(1.0) + m && (rx * h.nrm[1] - ry * h.nrm[0]).abs() < h.los + 40.0) }   // 판 겉면을 따라 멀리 미끄러진 뒤 판 끝을 돌아 넘은 것도 관통이 아님
#[derive(Default)]
struct ShotNote { v0: f32, aim: Option<Impact>, hit: Option<Impact>, exit: Option<f32>, spall0: usize, spall: usize, stuck: bool, carried: bool, settled: bool, ahead_n: u8, seep: usize, rico: f32, cracked: bool, plate: std::collections::HashSet<usize> }
#[derive(Default)]
struct Notes { shots: HashMap<u32, ShotNote>, marks: Vec<([f32; 2], u8, std::time::Instant)>, cracks: Vec<Crack> }
/// 취성 재질(유리)에 처음 맞은 자리: 엔진이 다음 읽기에 금(덩어리 나누기)을 낸다
#[derive(Clone, Copy)]
pub struct Crack { pub at: [f32; 2], pub dir: [f32; 2], pub nrm: [f32; 2], pub los: f32, pub mat: usize, pub v: f32 }
/// 쌓인 금 요청을 꺼낸다 (engine.glass_crack이 처리)
pub fn take_cracks(e: &Engine) -> Vec<Crack> { std::mem::take(&mut e.armor.notes.borrow_mut().cracks) }
/// 금이 가는 취성 재질 (BRITTLE_MATS=이름,이름 으로 바꿈, 기본 유리만. 세라믹 장갑은 테이트 저항·원뿔 마개를 따로 맡으니 뺌)
pub fn brittle_mat(e: &Engine, m: usize) -> bool { let v = std::env::var("BRITTLE_MATS").unwrap_or_else(|_| "GLASS".into()); m > 0 && m < e.db.mats.len() && v.split(',').any(|k| e.db.ids.get(k.trim()).copied() == Some(m)) }

fn solid_grid(e: &Engine, skip: f32) -> Vec<u16> {
    // 칸마다 깨지지 않은 고체 재질 (탄 덩어리는 뺌). 0이면 빈칸
    let (w, h) = (e.w as usize, e.h as usize);
    let mut g = vec![0u16; w * h];
    for s in 0..e.rb.n {
        let q = e.rb.data[s * 8 + 1]; let t = q[0].round() as usize; if t == 0 || e.db.mats[t].kind != K_SOLID { continue; }
        let r = e.rb.data[s * 8 + 2]; if (r[1] as i32 & crate::engine::F_BROKEN) != 0 || (r[0] - skip).abs() < 0.5 { continue; }
        let p = e.rb.data[s * 8]; let (x, y) = (p[0] as i32, p[1] as i32);
        if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h { g[y as usize * w + x as usize] = t as u16; }
    }
    g
}
fn count_spall(e: &Engine) -> usize { (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] > 0.5 && (e.rb.data[s * 8 + 2][1] as i32 & F_SPALL) != 0).count() }

/// 탄이 가는 길을 앞질러 보고 처음 맞을 겉면에서 입사각과 시선 두께를 잰다
fn aim(e: &Engine, g: &[u16], from: [f32; 2], dir: [f32; 2]) -> Option<Impact> {
    let (w, h) = (e.w as i32, e.h as i32);
    let at = |x: f32, y: f32| -> u16 { let (X, Y) = (x.floor() as i32, y.floor() as i32); if X < 0 || Y < 0 || X >= w || Y >= h { 0 } else { g[(Y * w + X) as usize] } };
    let mut t = 0.0;
    while t < 400.0 {
        let (x, y) = (from[0] + dir[0] * t, from[1] + dir[1] * t);
        if x < 0.0 || y < 0.0 || x >= w as f32 || y >= h as f32 { return None; }
        let m = at(x, y);
        if m != 0 {
            // 겉면 법선: 둘레 빈칸 쪽 평균
            let (mut nx, mut ny) = (0.0f32, 0.0f32);
            for dy in -3i32..=3 { for dx in -3i32..=3 { if dx * dx + dy * dy > 10 { continue; } if at(x + dx as f32, y + dy as f32) == 0 { nx += dx as f32; ny += dy as f32; } } }
            let nl = (nx * nx + ny * ny).sqrt();
            let ang = if nl > 0.1 { ((-(dir[0] * nx + dir[1] * ny)) / nl).clamp(-1.0, 1.0).acos().to_degrees() } else { 0.0 };
            // 시선 두께: 빈칸이 2칸 넘게 이어질 때까지
            let (mut l, mut gap, mut s) = (0.0f32, 0, t);
            while s < t + 300.0 { let v = at(from[0] + dir[0] * s, from[1] + dir[1] * s); if v != 0 { l = s - t + 0.5; gap = 0; } else { gap += 1; if gap > 4 { break; } } s += 0.5; }
            let nrm = if nl > 0.1 { [nx / nl, ny / nl] } else { [-dir[0], -dir[1]] };
            return Some(Impact { at: [x, y], ang, los: l, mat: m as usize, dir, nrm });
        }
        t += 0.5;
    }
    None
}

/// 맞을 판의 입자 번호들: 겉면에서 수직 두께 안, 옆으로 60칸 안 (한 몸인 차체의 뒤 벽·바닥은 빠진다)
fn plate_of_hit(e: &Engine, a: &Impact, group: f32) -> std::collections::HashSet<usize> {
    let th = (a.los * a.ang.to_radians().cos()).max(1.0);
    (0..e.rb.n).filter(|&s| { if e.rb.data[s * 8 + 1][0] as usize != a.mat || (e.rb.data[s * 8 + 2][0] - group).abs() < 0.5 { return false; } let p = e.rb.data[s * 8]; let (rx, ry) = (p[0] - a.at[0], p[1] - a.at[1]);
        let d = -(rx * a.nrm[0] + ry * a.nrm[1]); d > -12.0 && d < th + 2.0 && (rx * a.nrm[1] - ry * a.nrm[0]).abs() < 60.0 }).collect()
}

pub fn shot_start(e: &Engine, group: f32, v0: [f32; 2]) {
    let mut n = e.armor.notes.borrow_mut();
    if n.shots.len() > 16 { n.shots.clear(); }
    let sp = (v0[0] * v0[0] + v0[1] * v0[1]).sqrt();
    let mut note = ShotNote { v0: sp, spall0: count_spall(e), ..Default::default() };
    // 쏘는 순간 앞을 내다본다: 아주 빠른 탄은 첫 읽기 전에 이미 판을 지나 있을 수 있다
    if sp > 1e-4 {
        let dir = [v0[0] / sp, v0[1] / sp];
        let front = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] > 0.5 && (e.rb.data[s * 8 + 2][0] - group).abs() < 0.5)
            .max_by(|&a, &b| { let (pa, pb) = (e.rb.data[a * 8], e.rb.data[b * 8]); (pa[0] * dir[0] + pa[1] * dir[1]).partial_cmp(&(pb[0] * dir[0] + pb[1] * dir[1])).unwrap() });
        if let Some(f) = front { let p = e.rb.data[f * 8]; let g = solid_grid(e, group); note.aim = aim(e, &g, [p[0], p[1]], dir); if let Some(a) = note.aim { note.plate = plate_of_hit(e, &a, group); } }
    }
    n.shots.insert(group.to_bits(), note);
}

/// 읽어 올 때마다: 맞기 전엔 앞을 내다보고, 맞은 뒤엔 판을 빠져나온 속도를 잰다
pub fn shot_observe(e: &Engine, group: f32, slots: &[usize], v: [f32; 2], front: usize) {
    let mut nb = e.armor.notes.borrow_mut();
    let Some(sh) = nb.shots.get_mut(&group.to_bits()) else { return };
    let sp = (v[0] * v[0] + v[1] * v[1]).sqrt();
    if slots.is_empty() || front == usize::MAX { return; }
    let f = e.rb.data[front * 8];
    let dir = if sp > 1e-4 { [v[0] / sp, v[1] / sp] } else { return };
    sh.spall = count_spall(e).saturating_sub(sh.spall0);
    let slowed = sp < sh.v0 * 0.93;
    let mut crk: Option<Crack> = None;
    if sh.hit.is_none() {
        let passed = sh.aim.is_some_and(|a| (f[0] - a.at[0]) * a.dir[0] + (f[1] - a.at[1]) * a.dir[1] > -0.5);
        if slowed || passed { sh.hit = sh.aim;
            if let Some(h) = sh.hit { if !sh.cracked && std::env::var("GLASS_CRACK").map(|v| v != "0").unwrap_or(true) && brittle_mat(e, h.mat) { sh.cracked = true; crk = Some(Crack { at: h.at, dir: h.dir, nrm: h.nrm, los: h.los, mat: h.mat, v: sh.v0 }); } } }
        else {
            // 이미 바짝 다가갔으면(겉면이 3칸 안) 앞서 잰 값을 그대로 둔다: 닿는 순간엔 구멍 속을 재게 된다
            let g = solid_grid(e, group);
            if let Some(a) = aim(e, &g, [f[0], f[1]], dir) {
                let d = ((a.at[0] - f[0]).powi(2) + (a.at[1] - f[1]).powi(2)).sqrt();
                if d > 3.0 || sh.aim.is_none() { sh.aim = Some(a);
                    // 맞을 판의 입자를 기억한다: 차체처럼 앞판과 뒤 벽이 한 몸이면, 앞판을 뚫고 뒤 벽 앞에 선 탄을 '판을 밀고 가는 중'으로 잘못 봐 '관통 못 함'으로 적었다
                    sh.plate = plate_of_hit(e, &a, group); }
                // 유리 금: 탄이 곧(다음 두 읽기 안에) 닿을 만큼 다가오면 미리 낸다. 맞은 뒤에 내면 탄이 이미 지나가 원뿔 파편을 밀지 못한다
                if !sh.cracked && d < 2.0 + 2.5 * sp && std::env::var("GLASS_CRACK").map(|v| v != "0").unwrap_or(true) && brittle_mat(e, a.mat) { sh.cracked = true; crk = Some(Crack { at: a.at, dir: a.dir, nrm: a.nrm, los: a.los, mat: a.mat, v: sp }); }
            } else { sh.aim = None; }
        }
        if let Some(h) = sh.hit {
            let mut mk = h.at; mk[0] -= h.dir[0]; mk[1] -= h.dir[1];
            nb.marks.push((mk, 0, std::time::Instant::now()));
        }
    }
    if let Some(c) = crk { nb.cracks.push(c); }
    let Some(sh) = nb.shots.get_mut(&group.to_bits()) else { return };
    // 판이 휘며 탄과 같이 밀려가면(판 휨) 탄 꼬리가 판 뒤 선을 넘은 뒤에도 한동안 더 느려진다:
    // 처음 넘은 순간에 재면 화면 프레임이 짧은 슬로모션일수록 덜 느려진 값을 재서 슬로와 실시간 잔여 속도가 달랐다.
    // 그래서 넘은 뒤에도 앞으로 날아가는 동안은 가장 느린 값으로 고쳐 잰다 (벽에 튕겨 돌아오면 앞으로 가는 입자가 줄어 멈춘다)
    // 판(표적 재질)과 2칸 안에 닿아 있는 동안만 고치고, 떨어진 첫 프레임에 한 번 더 잰 뒤 굳힌다 (뒤의 벽이나 다른 것에 맞아 느려진 건 안 셈)
    if let (Some(h), Some(v0)) = (sh.hit, sh.exit) {
        if v0 > 0.0 && !sh.carried && !sh.settled {
            let mut cells: std::collections::HashSet<(i32, i32)> = Default::default();
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize != h.mat || (e.rb.data[s * 8 + 2][0] - group).abs() < 0.5 { continue; } let p = e.rb.data[s * 8]; cells.insert((p[0].floor() as i32, p[1].floor() as i32)); }
            // 판 뒤로 빠져나온 탄 입자만 본다: 판에 박혀 남은 탄 입자 하나가 계속 '닿음'·'꼬리'로 잡혀, 빠져나간 탄이 화면 끝 벽에 막혀 멈춘 속도를 잔여 속도로 재서
            // 같은 조건에서 잔여 속도가 70%와 2%로 갈렸다
            let past = |s: usize| behind(&h, e.rb.data[s * 8], 1.0);
            // 빠져나온 입자 절반 넘게 판에 닿아 있을 때만 '닿음', 꼬리 대신 빠져나온 입자 평균 거리로 굳힌다 (판 바로 뒤에 떨어져 남은 탄 조각 몇 개가 재기를 붙잡지 않게)
            let (mut np, mut nt, mut dsum) = (0usize, 0usize, 0.0f32);
            for &s in slots.iter() { if !past(s) { continue; } let p = e.rb.data[s * 8]; np += 1; dsum += (p[0] - h.at[0]) * h.dir[0] + (p[1] - h.at[1]) * h.dir[1];
              let (x, y) = (p[0].floor() as i32, p[1].floor() as i32); if (-2..=2).any(|a| (-2..=2).any(|b| cells.contains(&(x + a, y + b)))) { nt += 1; } }
            let touch = nt * 2 > np;
            let tail = if np > 0 { dsum / np as f32 } else { f32::MAX };
            if !touch || tail > h.los + 40.0 { sh.settled = true; }
            let (mut k, mut kf, mut vs) = (0usize, 0usize, 0.0f32);
            for &s in slots {
                let p = e.rb.data[s * 8];
                let d = (p[0] - h.at[0]) * h.dir[0] + (p[1] - h.at[1]) * h.dir[1];
                let vf = p[2] * h.dir[0] + p[3] * h.dir[1];
                if d > h.los + 1.0 && behind(&h, p, 1.0) { k += 1; if vf > 0.01 { kf += 1; vs += (p[2] * p[2] + p[3] * p[3]).sqrt(); } }
            }
            if tail <= h.los + 40.0 && k >= 3 && kf * 2 >= k && kf * 5 >= slots.len() { sh.exit = Some(v0.min(vs / kf as f32)); }
            if std::env::var("PROBE_XDBG").is_ok() { println!("    exit upd v0={v0:.3} now={:.3} k={k} kf={kf} tail={tail:.1} touch={touch}", vs / kf.max(1) as f32); }
        }
    }
    // 도탄: 맞은 뒤 관통 못 한 탄 무리가 판 안쪽으로 가지 않고 움직이며 맞은 자리 40칸 안에 있으면 그 속도를 적는다 (먼 벽에 튕긴 건 안 셈)
    if let (Some(h), None) = (sh.hit, sh.exit) {
        let vo = v[0] * h.nrm[0] + v[1] * h.nrm[1]; let dist = ((f[0] - h.at[0]).powi(2) + (f[1] - h.at[1]).powi(2)).sqrt();
        let dep = -((f[0] - h.at[0]) * h.nrm[0] + (f[1] - h.at[1]) * h.nrm[1]);
        // 겉면을 따라 미끄러지는 것도 도탄(실제 도탄 이탈각은 입사 스침각보다 작다): 판 안쪽으로 가지 않고(법선 성분 > −0.15) 앞쪽 절반 안에 있으면
        if vo > -0.15 * sp && sp > 0.1 * sh.v0 && dist < 40.0 + h.los && dep < 0.5 * (h.los * h.ang.to_radians().cos()).max(1.0) { sh.rico = sh.rico.max(sp); }
        if std::env::var("PROBE_XDBG").is_ok() { println!("    rico? vo={vo:.3} sp={sp:.3} v0={:.3} dist={dist:.1} nrm={:?} f=({:.1},{:.1})", sh.v0, h.nrm, f[0], f[1]); }
    }
    if sh.hit.is_some() && sh.exit.is_none() {
        let h = sh.hit.unwrap();
        // 판 뒤로 빠져나와 앞으로 날아가는 탄 입자: 일부가 판에 박혀 남아도(덩어리가 둘로 갈라짐) 빠져나온 쪽의 속도를 잔여 속도로 본다
        // 빠른 탄은 한 화면 프레임 안에 판을 지나 뒤의 벽에 튕겨 돌아올 수 있다: 판 뒤를 지난 적이 있으면(되돌아오는 중이어도) 관통으로 확정하고,
        // 그때 앞으로 날아가는 중일 때만 잔여 속도를 잰다 (0이면 "못 잼")
        let (mut k, mut kf, mut vs) = (0usize, 0usize, 0.0f32);
        // 판 휨: 판이 안쪽으로 오목하게 패이면 박혀 멈춘 탄도 처음 판 뒤 선을 넘는다. 표적 재질에 아직 맞닿은(2칸 안) 탄 입자는 빠져나온 것으로 세지 않는다
        let mut tgt: std::collections::HashSet<(i32, i32)> = Default::default();
        // 마개·꽃잎 같은 작은 조각(입자 30개 이하 덩어리)은 탄과 같이 날아가므로 빼고, 표적 몸통에 붙은 것만 본다
        let mut tg: HashMap<i64, usize> = HashMap::new();
        for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; if q[0] as usize == h.mat && r[0] > 0.5 && (r[0] - group).abs() >= 0.5 { *tg.entry(r[0] as i64).or_default() += 1; } }
        for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; if q[0] as usize != h.mat || r[0] < 0.5 || (r[0] - group).abs() < 0.5 || tg.get(&(r[0] as i64)).copied().unwrap_or(0) <= 30 || !sh.plate.contains(&s) { continue; } let p = e.rb.data[s * 8]; tgt.insert((p[0].floor() as i32, p[1].floor() as i32)); }
        let touch = |p: [f32; 4]| { let (x, y) = (p[0].floor() as i32, p[1].floor() as i32); (-2..=2).any(|a| (-2..=2).any(|b| tgt.contains(&(x + a, y + b)))) };
        for &s in slots {
            let p = e.rb.data[s * 8];
            if std::env::var("EXIT_OLD").is_err() && touch(p) { continue; }
            let d = (p[0] - h.at[0]) * h.dir[0] + (p[1] - h.at[1]) * h.dir[1];
            let vf = p[2] * h.dir[0] + p[3] * h.dir[1];
            if d > h.los + 1.0 && behind(&h, p, 1.0) { k += 1; if vf > 0.01 { kf += 1; vs += (p[2] * p[2] + p[3] * p[3]).sqrt(); } }
        }

        // 탄 머리 바로 앞(3칸 안, 탄 길 옆 3칸 안)에 아직 표적 재질이 붙어 있으면 뚫고 나온 게 아니라 표적을 통째로 밀고 가는 중이다
        // (핀이 뽑혀 판이 탄을 박은 채 날아가면 판 뒤 선을 넘어도 관통이 아니다)
        let mut ahead = 0;
        if k >= 3 {
            let fd = slots.iter().map(|&s| { let p = e.rb.data[s * 8]; (p[0] - h.at[0]) * h.dir[0] + (p[1] - h.at[1]) * h.dir[1] }).fold(f32::MIN, f32::max);
            // 표적 몸통(입자 30개 넘는 덩어리)만 본다: 뚫고 나가며 앞으로 밀어낸 마개·파편은 탄 앞에 있어도 관통이다
            let mut gn: HashMap<i64, usize> = HashMap::new();
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; if q[0] as usize == h.mat && r[0] > 0.5 && (r[1] as i32) & 32 == 0 { *gn.entry(r[0] as i64).or_default() += 1; } }
            // 판 휨에서는 판이 꽃잎처럼 찢겨 조각(덩어리)이 탄과 같이 날아간다: 표적 재질 절반 넘는 덩어리가 탄 앞에 있어야 통째로 밀고 가는 것
            let big = 30usize.max(gn.values().sum::<usize>() / 2);
            for s in 0..e.rb.n {
                let q = e.rb.data[s * 8 + 1]; if q[0] as usize != h.mat || (e.rb.data[s * 8 + 2][0] - group).abs() < 0.5 { continue; }
                let r = e.rb.data[s * 8 + 2]; if r[0] < 0.5 || (r[1] as i32) & 32 != 0 || gn.get(&(r[0] as i64)).copied().unwrap_or(0) <= big || !sh.plate.contains(&s) { continue; }
                let p = e.rb.data[s * 8]; let (rx, ry) = (p[0] - h.at[0], p[1] - h.at[1]);
                let d = rx * h.dir[0] + ry * h.dir[1]; let lat = (rx * h.dir[1] - ry * h.dir[0]).abs();
                if d > fd && d < fd + 3.0 && lat < 3.0 { ahead += 1; }
            }
        }
        if std::env::var("PROBE_XDBG").is_ok() { println!("    exit? 판 {} k={k} kf={kf} n={} at={:?} los={} ahead={ahead}", sh.plate.len(), slots.len(), h.at, h.los); }
        // 한 번 통째로 밀고 간 탄은 나중에 표적이 벽에 부딪혀 떨어져도 관통으로 치지 않는다
        // 뚫고 나가는 순간에는 아직 안 떨어진 마개·꽃잎이 한 프레임쯤 탄 앞에 붙어 있다: 3프레임 내리 앞에 있어야 통째로 밀고 가는 것
        if ahead >= 3 { sh.ahead_n = sh.ahead_n.saturating_add(1); if sh.ahead_n >= 3 { sh.carried = true; } } else { sh.ahead_n = 0; }
        if ahead >= 3 {}
        else if !sh.carried && k >= 3 && k * 5 >= slots.len() {
            // 실시간은 한 프레임에 판을 지나 뒤 벽까지 갈 수 있다: 처음 잡힐 때 표적 아닌 다른 물체(벽·바닥)에 닿아 있으면 그 뒤 속도라 못 잼으로 둔다
            let mut other: std::collections::HashSet<(i32, i32)> = Default::default();
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; if q[0] < 0.5 || (q[0] as usize == h.mat && (r[0] < 0.5 || sh.plate.contains(&s))) || (r[0] - group).abs() < 0.5 || e.db.table_kind(q[0] as usize) != 1 { continue; } let p = e.rb.data[s * 8]; other.insert((p[0].floor() as i32, p[1].floor() as i32)); }
            let hit_other = slots.iter().any(|&s| { let p = e.rb.data[s * 8]; let (x, y) = (p[0].floor() as i32, p[1].floor() as i32); (-2..=2).any(|a| (-2..=2).any(|b| other.contains(&(x + a, y + b)))) });
            // 탄 길의 표적이 그대로(구멍 없음)인데 탄 입자가 판 뒤에 있으면 뚫은 게 아니라 스며 지난 것(물리 버그): 관통으로 치지 않고 따로 적는다.
            // 탄 길 가운데 옆 ±2칸 × 판 속 깊이를 훑어 표적 몸통 칸이 80% 넘게 남았으면 구멍 없음 (PROBE_SEEP_OFF=1이면 예전)
            let (mut fill, mut tot) = (0, 0);
            let mut dd = 0.5f32; while dd < h.los - 0.4 { for b in -2..=2 { let (x, y) = (h.at[0] + h.dir[0] * dd - h.dir[1] * b as f32, h.at[1] + h.dir[1] * dd + h.dir[0] * b as f32); tot += 1; if tgt.contains(&(x.floor() as i32, y.floor() as i32)) { fill += 1; } } dd += 1.0; }
            if std::env::var("PROBE_SEEP_OFF").is_err() && tot > 0 && fill * 5 >= tot * 4 { sh.seep = sh.seep.max(k); }
            else { sh.exit = Some(if kf * 2 >= k && !hit_other { vs / kf as f32 } else { 0.0 }); }
        }
        if sp < 0.01 { sh.stuck = true; }
    }
}

pub fn shot_notes(e: &Engine, group: f32) -> Vec<String> {
    let mut nb = e.armor.notes.borrow_mut();
    let Some(sh) = nb.shots.remove(&group.to_bits()) else { return vec![] };
    let mut out = vec![];
    if let Some(h) = sh.hit {
        let normal = h.los * h.ang.to_radians().cos();
        out.push(format!("입사각 {:.0}°", h.ang));
        out.push(format!("{} 시선 두께 {:.0}칸(수직 {:.0}칸)", e.db.mats[h.mat].name, h.los, normal.max(1.0)));
        match sh.exit {
            Some(v) if v > 0.0 => out.push(format!("관통, 잔여 속도 {:.0} m/s ({:.0}%)", cells_to_ms(v), v / sh.v0.max(1e-6) * 100.0)),
            Some(_) => out.push("관통 (한 화면 프레임 안에 지나가 잔여 속도는 못 잼, 슬로모션에서 쏘면 잰다)".into()),
            None if sh.carried => out.push("관통 못 함 (표적이 탄을 감싼 채 같이 움직임: 휜 판에 박혔거나, 고정이 뽑혔거나, 고정되지 않은 표적)".into()),
            None if sh.rico > 0.0 => out.push(format!("도탄, 튕긴 속도 {:.0} m/s ({:.0}%)", cells_to_ms(sh.rico), sh.rico / sh.v0.max(1e-6) * 100.0)),
            None if sh.seep > 0 => out.push(format!("관통 못 함 (판에 구멍 없이 탄 입자 {}개가 판 뒤로 스며 지남: 물리 버그)", sh.seep)),
            None => out.push("관통 못 함".into()),
        }
    }
    if sh.spall > 0 { out.push(format!("후면 파편 {}개", sh.spall)); }
    out
}

/// 화면 표시: 처음 맞은 자리(노란 원), 날아가는 후면 파편(빨간 원)
pub fn overlay(p: &eframe::egui::Painter, origin: eframe::egui::Pos2, scale: f32, e: &Engine) {
    use eframe::egui;
    let to = |x: f32, y: f32| origin + egui::vec2(x, y) * scale;
    if !e.armor.k.marks { return; }
    let mut nb = e.armor.notes.borrow_mut();
    nb.marks.retain(|m| m.2.elapsed().as_secs_f32() < 4.0);
    for (at, _, t0) in &nb.marks {
        let a = (1.0 - t0.elapsed().as_secs_f32() / 4.0).clamp(0.0, 1.0);
        p.circle_stroke(to(at[0], at[1]), 5.0 * scale.max(1.0), egui::Stroke::new(2.0, egui::Color32::from_rgba_unmultiplied(250, 210, 60, (230.0 * a) as u8)));
    }
    drop(nb);
    let red = egui::Color32::from_rgba_unmultiplied(240, 70, 60, 200);
    let mut k = 0;
    for s in 0..e.rb.n {
        let r = e.rb.data[s * 8 + 2]; if (r[1] as i32 & F_SPALL) == 0 || e.rb.data[s * 8 + 1][0] < 0.5 { continue; }
        let pp = e.rb.data[s * 8]; if pp[2] * pp[2] + pp[3] * pp[3] < 0.0004 { continue; }
        p.circle_stroke(to(pp[0], pp[1]), 1.6 * scale.max(1.5), egui::Stroke::new(1.2, red));
        k += 1; if k > 300 { break; }
    }
}

/// 장면을 그대로 돌리며 재질별 최고 온도를 본다: PROBE=1 PROBE_SCENE=hot:range PROBE_N=60
thread_local! { static SHOT_G: std::cell::Cell<(f32, usize, u32)> = const { std::cell::Cell::new((0.0, 0, 0)) }; }
pub fn hot_probe(e: &mut Engine, key: &str) {
    if std::env::var("ARMOR_OFF").is_ok() { e.armor.k.on = false; }
    let s = crate::scenes::build(&e.db, key).expect("장면");
    crate::scenes::commit(e, &s);
    if let Some(d) = std::env::var("PROBE_DT").ok().and_then(|v| v.parse().ok()) { e.dt = d; }
    let n: usize = std::env::var("PROBE_N").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
    // PROBE_FIRE=x,y,m/s: 발사 도구로 (x,y)의 물체를 오른쪽으로 쏜다
    let fire: Option<Vec<f32>> = std::env::var("PROBE_FIRE").ok().map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect());
    for f in 0..n {
        if f == 2 { if let Some(fv) = &fire { if fv.len() == 3 {
            struct Sh { last: Option<f32> }
            // PROBE_FIRE=x,y,m/s (x,y는 지금은 쓰지 않고 맨 왼쪽 유리 덩어리를 쏜다)
            // 맨 왼쪽 유리 덩어리(선반 위 유리 탄)
            let gl = e.db.id("GLASS");
            let g = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] as usize == gl).min_by(|&a, &b| e.rb.data[a * 8][0].partial_cmp(&e.rb.data[b * 8][0]).unwrap()).map(|s| e.rb.data[s * 8 + 2][0]).unwrap_or(0.0);
            let _ = (fv[0], fv[1]);
            { let mut m: HashMap<String, (usize, f32, f32)> = HashMap::new(); for s in 0..e.rb.n { if (e.rb.data[s * 8 + 2][0] - g).abs() < 0.5 && e.rb.data[s * 8 + 1][0] > 0.5 { let p = e.rb.data[s * 8]; let en = m.entry(e.db.mats[e.rb.data[s * 8 + 1][0] as usize].name.clone()).or_default(); en.0 += 1; en.1 = p[0]; en.2 = p[1]; } } println!("덩어리 {g}: {m:?}"); }
            e.launch = Some(crate::engine::Launch { kind: 1, rect: [0.0; 4], group: g, new_group: 0.0, vel: [ms_to_cells(fv[2]), 0.0] });
            let sh = Sh { last: Some(g) };
            e.frame(true, false); e.read_sync();
            let gl = e.db.id("GLASS"); let mut vmax = 0.0f32; for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize == gl { let p = e.rb.data[s * 8]; if p[0] < 90.0 { vmax = vmax.max((p[2] * p[2] + p[3] * p[3]).sqrt()); } } }
            println!("발사 {:?}, 선반 유리 최고 속도 {:.0} m/s", sh.last, cells_to_ms(vmax));
        } } }
        // PROBE_SHOOT=재질,m/s: 그 재질의 맨 왼쪽 입자가 든 덩어리를 오른쪽으로 쏘고, 그 덩어리의 입자 수·위치·속도를 찍는다
        if f == 2 { if let Ok(v) = std::env::var("PROBE_SHOOT") { let mut it = v.split(','); let k = it.next().unwrap().to_string(); let ms: f32 = it.next().and_then(|x| x.parse().ok()).unwrap_or(350.0);
            let t = e.db.id(&k);
            let g = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] as usize == t).min_by(|&a, &b| e.rb.data[a * 8][0].partial_cmp(&e.rb.data[b * 8][0]).unwrap()).map(|s| e.rb.data[s * 8 + 2][0]).unwrap_or(0.0);
            SHOT_G.with(|c| c.set((g, t, 0)));
            e.launch = Some(crate::engine::Launch { kind: 1, rect: [0.0; 4], group: g, new_group: 0.0, vel: [ms_to_cells(ms), 0.0] });
            shot_start(e, g, [ms_to_cells(ms), 0.0]);
            println!("발사 {k} 덩어리 {g} {ms} m/s");
        } }
        if f > 0 { e.frame(true, false); }
        e.read_sync();
        let (sg, st, _) = SHOT_G.with(|c| c.get());
        if sg > 0.0 && f >= 2 {
            let (mut n, mut cx, mut cy, mut vx, mut vy) = (0usize, 0.0f32, 0.0f32, 0.0f32, 0.0f32); let mut mx = 0.0f32; let mut nm = 0usize; let mut fast = 0usize;
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize != st { continue; } nm += 1; let p = e.rb.data[s * 8]; mx = mx.max(p[0]); if (p[2] * p[2] + p[3] * p[3]).sqrt() > ms_to_cells(100.0) { fast += 1; }
                if (e.rb.data[s * 8 + 2][0] - sg).abs() < 0.5 { n += 1; cx += p[0]; cy += p[1]; vx += p[2]; vy += p[3]; } }
            let k = n.max(1) as f32;
            println!("  탄 f{f}: 덩어리 입자 {n} 중심 ({:.0},{:.0}) 속도 {:.0} m/s · 그 재질 전체 {nm}개, 가장 오른쪽 x {mx:.0}, 100 m/s 넘는 것 {fast}", cx / k, cy / k, cells_to_ms(((vx / k).powi(2) + (vy / k).powi(2)).sqrt()));
        }
        if f < 4 || f % 10 == 0 || std::env::var("PROBE_HOTALL").is_ok() {
            let mut hot: HashMap<String, (f32, usize, [f32; 2])> = HashMap::new();
            for s in 0..e.rb.n {
                let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
                let name = e.db.mats[q[0] as usize].name.clone();
                let en = hot.entry(name).or_insert((-999.0, 0, [0.0; 2]));
                if q[1] > 100.0 { en.1 += 1; }
                if q[1] > en.0 { en.0 = q[1]; let p = e.rb.data[s * 8]; en.2 = [p[0], p[1]]; }
            }
            let mut v: Vec<_> = hot.into_iter().filter(|x| x.1 .0 > 60.0).collect(); v.sort_by(|a, b| b.1 .0.partial_cmp(&a.1 .0).unwrap());
            println!("f{f}: {}", v.iter().map(|(k, (t, c, p))| format!("{k} {t:.0}°C (100°C 넘음 {c}, ({:.0},{:.0}))", p[0], p[1])).collect::<Vec<_>>().join(" · "));
            { let mut np = 0; let mut npSlow = 0; for s in 0..e.rb.n { if e.rb.data[s * 8 + 1][0] < 0.5 { continue; } let fl = e.rb.data[s * 8 + 2][1] as i32; if fl & 2048 != 0 { np += 1; let p = e.rb.data[s * 8]; if (p[2] * p[2] + p[3] * p[3]).sqrt() < 0.3 { npSlow += 1; } } } if np > 0 { println!("   파고듦 표시 {np}개 (느린 것 {npSlow})"); if std::env::var("PROBE_PENDBG").is_ok() { for s in 0..e.rb.n { let fl = e.rb.data[s * 8 + 2][1] as i32; if e.rb.data[s * 8 + 1][0] > 0.5 && fl & 2048 != 0 { let p = e.rb.data[s * 8]; println!("     {} p=({:.1},{:.1}) v=({:.2},{:.2}) fl={fl} g={}", e.db.mats[e.rb.data[s * 8 + 1][0] as usize].name, p[0], p[1], p[2], p[3], e.rb.data[s * 8 + 2][0]); } } } } }
            if let Ok(k) = std::env::var("PROBE_VMAT") { let t = e.db.id(&k); let mut vm = 0.0f32; let mut cy = 0.0; let mut n = 0; let mut g0 = 0; for s in 0..e.rb.n { if e.rb.data[s * 8 + 1][0] as usize != t { continue; } let p = e.rb.data[s * 8]; vm = vm.max((p[2] * p[2] + p[3] * p[3]).sqrt()); cy += p[1]; n += 1; if e.rb.data[s * 8 + 2][0] < 0.5 { g0 += 1; } }
                println!("   {k}: 최고 속도 {:.1} m/s, 평균 y {:.1}, 덩어리 없는 입자 {g0}/{n}", cells_to_ms(vm), cy / n.max(1) as f32); }
        }
    }
}
