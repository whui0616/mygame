// 장갑 관통 계산: 맞았을 때 일어나는 일.
// 기본 충돌(충돌 에너지 → 열, 손상, 결합 끊김, 반응 장갑 기폭, 성형 작약 분류)은 phys.wgsl 접촉 루프에 있고,
// 여기서는 그 위에 실제 관통 시험에서 보이는 현상을 더한다 (armor.wgsl):
//   - 경사 도탄: 입사각이 임계각보다 크면 탄의 법선 속도를 꺾어 튕겨 보낸다 (임계각은 탄 밀도·속도·표적 강도로 정함)
//   - 후면 파편(스폴): 뚫리며 떨어져 나간 장갑 뒷면 입자가 탄 진행 방향으로 원뿔 모양으로 튄다
//   - 충돌 기록: 첫 충돌 지점, 입사각, 도탄, 파편 수를 덩어리(탄)별로 모아 발사 기록에 붙인다
use crate::engine::{Engine, SpawnOpt, F_PIN};
use crate::mats::K_SOLID;
use std::collections::HashMap;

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
    let (w, h) = (e.w as i32, e.h as i32);
    let mut cv = Canvas::default();
    cv.rect(e, 0, h - 4, w - 1, h - 1, "WALL", false, None);
    let (px, py) = (200.0f32, (h / 2) as f32);
    let plate = cv.plate(e, px, py, ang, th, 70.0, &plate_mat, true, None);
    let y0 = py as i32;
    let g = match case.as_str() {
        "shot" => { let g = cv.rect(e, 150, y0 - 3, 165, y0 + 2, "STEEL", false, None); cv.rect(e, 166, y0 - 2, 167, y0 + 1, "STEEL", false, Some(g)); g }
        "lead" => cv.rect(e, 150, y0 - 3, 165, y0 + 2, "LEAD", false, None),
        "heat" => { let g = cv.rect(e, 150, y0 - 2, 163, y0 + 2, "STEEL", false, None); cv.rect(e, 164, y0 - 2, 166, y0 + 2, "HEATC", false, Some(g)); g }
        _ => cv.rect(e, 134, y0 - 1, 167, y0 + 1, "TUNG", false, None),
    };
    cv.finish(e);
    e.frame(false, true); e.read_sync();
    let v = e.phys.vmax * vk;
    // 탄 입자에 속도를 준다: 다시 만들어 넣지 않고, 발사 요청(덩어리 통째로)을 쓴다
    e.launch = Some(crate::engine::Launch { kind: 1, rect: [0.0; 4], group: g, new_group: 0.0, vel: [v, 0.0] });
    let plate_n0 = count(e, plate);
    println!("case={case} plate={plate_mat} t={th} ang={ang} v={v:.3} plate particles={plate_n0}");
    let a = ang.to_radians();
    let inn = [a.cos(), a.sin()];
    let mut first_hit: Option<u64> = None;
    for f in 0..240 {
        e.frame(true, false);
        if f % 4 != 3 { continue; }
        e.read_sync();
        let (n, cx, cy, vx, vy, front, maxt) = body(e, g);
        // 판 앞면에서 판 안쪽 방향으로 잰 탄 머리 깊이
        let depth = (front[0] - px) * inn[0] + (front[1] - py) * inn[1];
        // 판 뒤쪽으로 나간 판 입자 (후면 파편)
        let mut spall = 0; let mut spall_fast = 0; let mut broken = 0;
        for s in 0..e.rb.n {
            let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
            let r = e.rb.data[s * 8 + 2]; if (r[0] - plate).abs() > 0.5 && r[0] > 0.5 { /* 다른 덩어리 */ }
            let p = e.rb.data[s * 8];
            let dd = (p[0] - px) * inn[0] + (p[1] - py) * inn[1];
            let is_plate_mat = q[0] as usize == e.db.id(&plate_mat) || (r[1] as i32 & 32) != 0;
            if (r[1] as i32 & 32) != 0 && (r[0] - g).abs() > 0.5 { broken += 1; }
            if dd > th + 1.5 && (r[0] - g).abs() > 0.5 && is_plate_mat && p[0] < px + 120.0 { spall += 1; if (p[2] * p[2] + p[3] * p[3]).sqrt() > 0.05 { spall_fast += 1; } }
        }
        if depth > -1.0 && first_hit.is_none() { first_hit = Some(e.frame_no); }
        println!("f{f:3} tan n={n:3} c=({cx:5.1},{cy:5.1}) v=({vx:+.3},{vy:+.3}) |v|={:.3} 깊이={depth:+5.1} 최고{maxt:.0}°C | 판 부서짐 {broken} 뒤로 나감 {spall} (빠름 {spall_fast})", (vx * vx + vy * vy).sqrt());
        if n == 0 { break; }
    }
}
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
