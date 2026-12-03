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
use std::collections::HashMap;

pub const F_SPALL: i32 = 512;
pub const F_JET: i32 = 1024;

// ───────────────────────── 재질 강도 ─────────────────────────
/// (Y 탄으로서의 동적 강도, R 표적으로서의 침투 저항, 깨질 때 열 배율), GPa. 표에 없으면 내구에서 어림한다.
const STRENGTH: &[(&str, f32, f32, f32)] = &[
    ("STEEL", 1.5, 4.5, 1.0), ("TUNG", 2.0, 6.5, 1.0), ("TITAN", 1.0, 4.0, 1.2), ("CERAMIC", 4.0, 9.0, 0.6),
    ("CONCRETE", 0.04, 0.35, 0.3), ("STONE", 0.08, 0.6, 0.3), ("LEAD", 0.03, 0.15, 1.0), ("ALUM", 0.3, 1.3, 1.0),
    ("ARAMID", 0.6, 1.0, 0.4), ("COPPER", 0.3, 1.5, 1.0), ("ERA", 0.2, 0.8, 0.5), ("WOOD", 0.05, 0.12, 0.5),
    ("GLASS", 0.4, 1.8, 0.4), ("PLASTIC", 0.05, 0.15, 0.5), ("RUBBER", 0.02, 0.06, 0.3), ("ICE", 0.01, 0.05, 0.2),
    ("METAL", 0.5, 2.0, 1.0), ("HEATC", 0.03, 0.1, 0.3), ("TNT", 0.03, 0.1, 0.3), ("MAGNET", 0.6, 3.0, 1.0),
    ("BONE", 0.1, 0.3, 0.3), ("GEL", 0.01, 0.02, 0.2),
];
fn strength_table(db: &MatDb) -> Vec<[f32; 4]> {
    let mut t: Vec<[f32; 4]> = (0..db.mats.len()).map(|m| {
        let hp = db.table[(m * db.mtw) * 4 + 2].min(1000.0).max(1.0);
        let r = hp * 0.02; [r * 0.25, r, 1.0, 0.0]
    }).collect();
    for (k, y, r, h) in STRENGTH { if let Some(&id) = db.ids.get(*k) { t[id] = [*y, *r, *h, 0.0]; } }
    if let Some(&d) = db.el.get("DIAMOND") { t[d] = [8.0, 18.0, 0.5, 0.0]; }
    t
}

// ───────────────────────── GPU 패스 ─────────────────────────
fn e(b: u32, r: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: b, resource: r } }
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct AU { count: u32, step: i32, seed: f32, vmax: f32, vreal: f32, kric: f32, kdec: f32, jet: f32, vmin: f32, jetlen: f32, vanish: f32, krig: f32 }
const AU_STRIDE: u64 = 256;

/// 계수. vreal은 vmax(칸/세부단계)를 실제 km/s로 본 값
pub struct ArmorK { pub on: bool, pub vreal: f32, pub kric: f32, pub kdec: f32, pub jet: f32, pub vmin_kms: f32, pub jetlen: f32, pub vanish: f32, pub krig: f32 }
impl Default for ArmorK { fn default() -> Self { ArmorK { on: true, vreal: 1.8, kric: 10.5, kdec: 0.077, jet: 4.0, vmin_kms: 0.3, jetlen: 0.15, vanish: 0.85, krig: 6.0 } } }

pub struct ArmorGpu { p: wgpu::ComputePipeline, g: Vec<wgpu::BindGroup>, ub: wgpu::Buffer, pub k: ArmorK, step: i32 }
impl ArmorGpu {
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, consts: &str, db: &MatDb, mat: &wgpu::Buffer, st: &wgpu::Buffer, grid: &wgpu::Buffer) -> Self {
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("armor"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{}", include_str!("shaders/armor.wgsl")).into()) });
        let p = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("armor"), layout: None, module: &m, entry_point: Some("main"), compilation_options: Default::default(), cache: None });
        let tab = strength_table(db);
        let sb = d.create_buffer(&wgpu::BufferDescriptor { label: Some("armor_str"), size: (tab.len() * 16) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        q.write_buffer(&sb, 0, bytemuck::cast_slice(&tab));
        let ub = d.create_buffer(&wgpu::BufferDescriptor { label: Some("armor_u"), size: AU_STRIDE * MAX_SUB as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let g = (0..MAX_SUB).map(|s| d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("armor"), layout: &p.get_bind_group_layout(0), entries: &[
            e(0, mat.as_entire_binding()), e(1, st.as_entire_binding()), e(2, grid.as_entire_binding()), e(3, sb.as_entire_binding()),
            e(4, wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &ub, offset: s as u64 * AU_STRIDE, size: wgpu::BufferSize::new(std::mem::size_of::<AU>() as u64) })),
        ] })).collect();
        Self { p, g, ub, k: ArmorK::default(), step: 0 }
    }
    /// 프레임마다 한 번: 세부 단계별 상수를 올린다
    pub fn prepare(&mut self, q: &wgpu::Queue, subs: usize, nv: u32, vmax: f32, seed: f32) {
        let k = &self.k;
        let mut bytes = vec![0u8; AU_STRIDE as usize * subs];
        for s in 0..subs {
            self.step = self.step.wrapping_add(1);
            let u = AU { count: nv, step: self.step, seed: seed + s as f32 * 0.137, vmax, vreal: k.vreal, kric: k.kric, kdec: k.kdec, jet: k.jet, vmin: k.vmin_kms / k.vreal * vmax, jetlen: k.jetlen, vanish: k.vanish, krig: k.krig, ..Default::default() };
            let o = s * AU_STRIDE as usize; bytes[o..o + std::mem::size_of::<AU>()].copy_from_slice(bytemuck::bytes_of(&u));
        }
        q.write_buffer(&self.ub, 0, &bytes);
    }
    /// 세부 단계마다: 격자 다음, 물리 앞 (같은 계산 패스 안)
    pub fn dispatch(&self, cp: &mut wgpu::ComputePass<'_>, s: usize, wg: u32) {
        if !self.k.on { return; }
        cp.set_pipeline(&self.p); cp.set_bind_group(0, &self.g[s], &[]); cp.dispatch_workgroups(wg, 1, 1);
    }
}

// ───────────────────────── 시험 장면 ─────────────────────────
// 장면은 칸 지도에 먼저 그리고(뒤에 그린 것이 덮어씀) 마지막에 한꺼번에 만든다. 겹쳐 만들면 서로 밀어내며 터진다.
#[derive(Default)]
pub struct Canvas { cells: HashMap<(i32, i32), (usize, f32, bool)> }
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
            if d >= 0.0 && d < t && s.abs() <= len * 0.5 && x >= 0 && y >= 0 && x < e.w as i32 && y < e.h as i32 { self.put(x, y, m, g, pin); }
        } }
        g
    }
    pub fn finish(self, e: &mut Engine) {
        for ((x, y), (t, g, pin)) in self.cells { e.spawn(x as f32 + 0.5, y as f32 + 0.5, t, SpawnOpt { group: g, flags: if pin { F_PIN } else { 0 }, ..Default::default() }); }
    }
}

// ───────────────────────── 자동 시험 (창 없이) ─────────────────────────
// ARMOR_PROBE=1 ./shardlab  (PROBE_CASE=rod|shot|heat|lead, PROBE_ANG=0, PROBE_T=6, PROBE_V=1.0 (vmax 배), PROBE_PLATE=STEEL)
pub fn probe(e: &mut Engine) {
    let env = |k: &str, d: f32| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let case = std::env::var("PROBE_CASE").unwrap_or("rod".into());
    let ang = env("PROBE_ANG", 0.0); let th = env("PROBE_T", 6.0); let vk = env("PROBE_V", 1.0);
    let plate_mat = std::env::var("PROBE_PLATE").unwrap_or("STEEL".into());
    if std::env::var("ARMOR_OFF").is_ok() { e.armor.k.on = false; }
    e.armor.k.vanish = env("PROBE_VANISH", e.armor.k.vanish);
    e.armor.k.krig = env("PROBE_KRIG", e.armor.k.krig);
    e.armor.k.kdec = env("PROBE_KDEC", e.armor.k.kdec);
    let (w, h) = (e.w as i32, e.h as i32);
    let mut cv = Canvas::default();
    cv.rect(e, 0, h - 4, w - 1, h - 1, "WALL", false, None);
    let (px, py) = (200.0f32, (h / 2) as f32);
    let plate = cv.plate(e, px, py, ang, th, 70.0, &plate_mat, true, None);
    let y0 = py as i32;
    let g = match case.as_str() {
        "shot" => { let g = cv.rect(e, 150, y0 - 3, 165, y0 + 2, "STEEL", true, None); cv.rect(e, 166, y0 - 2, 167, y0 + 1, "STEEL", true, Some(g)); g }
        "lead" => cv.rect(e, 150, y0 - 3, 165, y0 + 2, "LEAD", true, None),
        "heat" => { let g = cv.rect(e, 150, y0 - 2, 163, y0 + 2, "STEEL", true, None); cv.rect(e, 164, y0 - 2, 166, y0 + 2, "HEATC", true, Some(g)); g }
        _ => cv.rect(e, 134, y0 - 1, 167, y0 + 1, "TUNG", true, None),
    };
    cv.finish(e);
    // 본드가 다 생긴 뒤에 읽어야 덩어리가 쪼개진 것으로 오해하지 않는다
    // 탄은 잠깐 고정해 두고 (본드가 생기도록) 한 프레임 돌린다
    e.frame(true, false); e.read_sync(); e.frame(true, false); e.read_sync();
    // 덩어리 번호는 첫 단계에서 다시 매겨질 수 있으니 자리로 다시 찾는다
    let g = e.particle_at(160.5, y0 as f32 + 0.5).map(|s| e.rb.data[s * 8 + 2][0]).unwrap_or(g);
    let plate = e.particle_at(px + inn0(ang) * 2.0, py).map(|s| e.rb.data[s * 8 + 2][0]).unwrap_or(plate);
    if std::env::var("PROBE_DBG").is_ok() {
        let tg = e.db.id("TUNG"); let mut gs: HashMap<i64, usize> = HashMap::new();
        for s in 0..e.rb.n { if e.rb.data[s * 8 + 1][0] as usize == tg { *gs.entry(e.rb.data[s * 8 + 2][0] as i64).or_default() += 1; } }
        println!("tung groups {gs:?} g={g}");
    }
    let v = e.phys.vmax * vk;
    // 탄 입자에 속도를 준다: 다시 만들어 넣지 않고, 발사 요청(덩어리 통째로)을 쓴다
    e.launch = Some(crate::engine::Launch { kind: 1, rect: [0.0; 4], group: g, new_group: 0.0, vel: [v, 0.0] });
    let plate_n0 = count(e, plate);
    println!("case={case} plate={plate_mat} t={th} ang={ang} v={v:.3} plate particles={plate_n0}");
    let a = ang.to_radians();
    let inn = [a.cos(), a.sin()];
    let mut first_hit: Option<u64> = None;
    let nf = env("PROBE_NF", 120.0) as i32;
    let sub1 = std::env::var("PROBE_SUB1").is_ok();
    if sub1 { e.sub_steps = 1; }
    for f in 0..nf {
        e.frame(true, false);
        if !sub1 && f > 12 && f % 4 != 3 { continue; }
        e.read_sync();
        if std::env::var("PROBE_DBG").is_ok() && f < 3 {
            let tg = e.db.id("TUNG"); let mut gs: HashMap<i64, (usize, f32, i32)> = HashMap::new();
            for s in 0..e.rb.n { if e.rb.data[s * 8 + 1][0] as usize == tg { let en = gs.entry(e.rb.data[s * 8 + 2][0] as i64).or_default(); en.0 += 1; en.1 = e.rb.data[s * 8][0]; en.2 |= e.rb.data[s*8+2][1] as i32; } }
            println!("  tung groups {gs:?}");
        }
        if std::env::var("PROBE_MAP").is_ok() && f % 6 == 0 {
            let mut grid = vec![vec![' '; 40]; 14];
            for s in 0..e.rb.n {
                let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
                let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2]; let fl = r[1] as i32;
                let (x, y) = ((p[0] - 180.0) as i32, (p[1] - (py - 7.0)) as i32);
                if !(0..40).contains(&x) || !(0..14).contains(&y) { continue; }
                let c = if (r[0] - g).abs() < 0.5 { if fl & 2048 != 0 { 'P' } else if fl & 32 != 0 { '*' } else { 'o' } } else if fl & 32 != 0 { 'x' } else { '#' };
                let cell = &mut grid[y as usize][x as usize]; if *cell == ' ' || c == 'P' { *cell = c; }
            }
            for row in grid { println!("    |{}|", row.into_iter().collect::<String>()); }
        }
        let (n, cx, cy, vx, vy, front, maxt) = body(e, g);
        // 판 앞면에서 판 안쪽 방향으로 잰 탄 머리 깊이
        let depth = (front[0] - px) * inn[0] + (front[1] - py) * inn[1];
        // 판 뒤쪽으로 나간 판 입자 (후면 파편)
        let mut spall = 0; let mut spall_fast = 0; let mut broken = 0; let mut thru = 0; let mut flagged = 0; let mut pen = 0;
        for s in 0..e.rb.n {
            let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
            let r = e.rb.data[s * 8 + 2]; if (r[0] - plate).abs() > 0.5 && r[0] > 0.5 { /* 다른 덩어리 */ }
            let p = e.rb.data[s * 8];
            let dd = (p[0] - px) * inn[0] + (p[1] - py) * inn[1];
            let is_plate_mat = q[0] as usize == e.db.id(&plate_mat) || (r[1] as i32 & 32) != 0;
            if (r[1] as i32 & 32) != 0 && (r[0] - g).abs() > 0.5 { broken += 1; }
            if (r[1] as i32 & F_SPALL) != 0 { flagged += 1; }
            if (r[1] as i32 & 2048) != 0 && (r[0] - g).abs() < 0.5 { pen += 1; }
            if (r[0] - g).abs() < 0.5 && dd > th + 1.0 && (r[1] as i32 & 32) == 0 { thru += 1; }
            if dd > th + 1.5 && (r[0] - g).abs() > 0.5 && is_plate_mat && p[0] < px + 120.0 { spall += 1; if (p[2] * p[2] + p[3] * p[3]).sqrt() > 0.05 { spall_fast += 1; } }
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
        if depth > -1.0 && first_hit.is_none() { first_hit = Some(e.frame_no); }
        println!("f{f:3} tan n={n:3} c=({cx:5.1},{cy:5.1}) v=({vx:+.3},{vy:+.3}) |v|={:.3} 깊이={depth:+5.1} 최고{maxt:.0}°C | 판 부서짐 {broken} 뒤로 나감 {spall} (빠름 {spall_fast}) 파편표시 {flagged} | 판 뒤 탄 {thru} 파고듦 {pen}", (vx * vx + vy * vy).sqrt());
        if n == 0 { break; }
    }
}
fn inn0(ang: f32) -> f32 { ang.to_radians().cos() }
fn count(e: &Engine, g: f32) -> usize { (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] > 0.5 && (e.rb.data[s * 8 + 2][0] - g).abs() < 0.5).count() }
fn body(e: &Engine, g: f32) -> (usize, f32, f32, f32, f32, [f32; 2], f32) {
    let (mut n, mut cx, mut cy, mut vx, mut vy, mut fx, mut fy, mut mt) = (0, 0.0, 0.0, 0.0, 0.0, -1e9f32, 0.0, -300.0f32);
    for s in 0..e.rb.n {
        let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
        if (e.rb.data[s * 8 + 2][0] - g).abs() > 0.5 { continue; }
        let p = e.rb.data[s * 8];
        n += 1; cx += p[0]; cy += p[1]; vx += p[2]; vy += p[3]; mt = mt.max(q[1]);
        if p[0] > fx { fx = p[0]; fy = p[1]; }
    }
    let k = (n as f32).max(1.0);
    (n, cx / k, cy / k, vx / k, vy / k, [fx, fy], mt)
}
