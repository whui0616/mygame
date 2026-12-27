//! 깊이 무게 시험 (PROBE=1 PROBE_SCENE=depth): 자유로운 두 덩어리를 부딪혀 양쪽의 진짜 운동량(조각 질량 × 깊이 D × 속도)이 서로 같은 크기로 바뀌는지 재고,
//! 쌓은 상자와 서 있는 차체가 가만히 있는지 본다. DT_V=부딪히는 속도 m/s, DEPTH_MASS=0이면 예전 규칙과 비교
use crate::engine::{cells_to_ms, ms_to_cells, Engine, Launch, SpawnOpt};
fn env(k: &str, d: f32) -> f32 { std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d) }
fn rect(e: &mut Engine, x: i32, y: i32, w: i32, h: i32, hollow: i32, m: usize) -> f32 {
    let g = e.new_group();
    for j in 0..h { for i in 0..w { if hollow > 0 && i >= hollow && i < w - hollow && j >= hollow && j < h - hollow { continue; }
        e.spawn((x + i) as f32 + 0.5, (y + j) as f32 + 0.5, m, SpawnOpt { group: g, ..Default::default() }); } }
    g
}
/// (조각 질량, 중심, 속도 m/s, 깊이)
fn stat(e: &Engine, g: f32) -> (f64, [f64; 2], [f64; 2], f64) {
    let (mut m, mut c, mut v, mut q) = (0f64, [0f64; 2], [0f64; 2], [0f64; 3]);
    for s in 0..e.rb.n { let r = e.rb.data[s * 8 + 1]; if r[0] < 0.5 || (e.rb.data[s * 8 + 2][0] - g).abs() > 0.5 { continue; } let w = e.db.table_mass(r[0] as usize) as f64; let p = e.rb.data[s * 8];
        let (x, y) = (p[0] as f64, p[1] as f64); m += w; c[0] += w * x; c[1] += w * y; v[0] += w * p[2] as f64; v[1] += w * p[3] as f64; q[0] += w * x * x; q[1] += w * y * y; q[2] += w * x * y; }
    if m <= 0.0 { return (0.0, c, v, 0.0); }
    for k in 0..2 { c[k] /= m; v[k] = cells_to_ms((v[k] / m) as f32, e.db.sub) as f64; }
    let (a, b, x) = (q[0] / m - c[0] * c[0], q[1] / m - c[1] * c[1], q[2] / m - c[0] * c[1]);
    (m, c, v, (12.0 * (0.5 * (a + b) - (0.25 * (a - b) * (a - b) + x * x).sqrt()).max(0.0) + 1.0).sqrt())
}
/// 처음 표적 입자 전부의 운동량: 큰 덩어리(40칸 이상, 휘는 판 포함)는 표적 깊이 d2, 갈라져 나온 나머지는 뜯어낸 탄의 깊이 d1로 센다. (큰 덩어리 몫, 나머지 몫) kg칸·m/s
fn mom(e: &Engine, sl: &[usize], d1: f64, d2: f64) -> (f64, f64) {
    let mut by: std::collections::HashMap<i64, (usize, f64)> = Default::default();
    for &s in sl { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let r = e.rb.data[s * 8 + 2]; let g = if (r[1] as i32) & crate::engine::F_BROKEN != 0 { 0 } else { r[0].round() as i64 };
        let v = by.entry(g).or_default(); v.0 += 1; v.1 += e.db.table_mass(q[0] as usize) as f64 * cells_to_ms(e.rb.data[s * 8][2], e.db.sub) as f64; }
    let big = by.iter().filter(|(g, _)| **g > 0).max_by_key(|(_, v)| v.0).map(|(g, _)| *g).unwrap_or(-1);
    by.iter().fold((0.0, 0.0), |a, (g, v)| if *g == big || (*g > 0 && v.0 >= 40) { (a.0 + v.1 * d2, a.1) } else { (a.0, a.1 + v.1 * d1) })
}
pub fn probe(e: &mut Engine) {
    let (st, wd, wall) = (e.db.id("STEEL"), e.db.id("WOOD"), e.db.id("WALL"));
    let shoot = |e: &mut Engine, g: f32, v: f32| { let v = ms_to_cells(v, e.db.sub); e.launch = Some(Launch { kind: 1, rect: [0.0; 4], group: g, new_group: 0.0, vel: [v, 0.0] }); };
    // 1. 충돌: (이름, 재질, 탄 가로·세로, 표적 가로·세로·속 빔 두께)
    let vs: Vec<f32> = std::env::var("DT_V").map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or(vec![15.0, 100.0]);
    for (name, m, a, b) in [("나무 12×12 → 나무 40×40", wd, [12, 12], [40, 40, 0]), ("강철 12×12 → 강철 40×40", st, [12, 12], [40, 40, 0]), ("강철 막대 30×3 → 강철 40×40", st, [30, 3], [40, 40, 0]), ("강철 40×40 → 강철 12×12", st, [40, 40], [12, 12, 0]), ("강철 12×12 → 빈 차체 120×50", st, [12, 12], [120, 50, 3])] {
        if std::env::var("DT_ONLY").is_ok_and(|v| !name.contains(&v)) { continue; }
        for &v in &vs {
            e.reset(); let g1 = rect(e, 150 - a[0], 80 - a[1] / 2, a[0], a[1], 0, m); let g2 = rect(e, 156, 80 - b[1] / 2, b[0], b[1], b[2], m);
            e.dt = 0.1; e.frame(true, false); e.read_sync(); shoot(e, g1, v);
            let (m1, _, _, d1) = stat(e, g1); let (m2, _, _, d2) = stat(e, g2);
            let sl: Vec<usize> = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] > 0.5 && (e.rb.data[s * 8 + 2][0] - g2).abs() < 0.5).collect();
            let n = ((12.0 / ms_to_cells(v, e.db.sub)) / (e.sub_steps as f32 * 0.1)).ceil().clamp(6.0, 60.0) as usize * env("DT_K", 1.0) as usize;
            for f in 0..n { e.frame(true, false);
                // DT_TR=1: 프레임마다 운동량이 어디 있는지 (덩어리별 입자 수@평균 속도, 판 = 휘는 입자)
                if std::env::var("DT_TR").is_ok() { e.read_sync(); let (pb, pf) = mom(e, &sl, d1, d2); let q0 = m1 * d1 * v as f64;
                    let mut by: std::collections::BTreeMap<(i64, bool), (usize, f64)> = Default::default();
                    for &s in &sl { let r = e.rb.data[s * 8 + 2]; let k = by.entry((r[0].round() as i64, (r[1] as i32) & crate::engine::F_LSM != 0)).or_default(); k.0 += 1; k.1 += cells_to_ms(e.rb.data[s * 8][2], e.db.sub) as f64; }
                    let l: Vec<String> = by.iter().filter(|(_, v)| v.0 > 15).map(|(k, v)| format!("{}{}:{}@{:.2}", k.0, if k.1 { "판" } else { "" }, v.0, v.1 / v.0 as f64)).collect();
                    println!("  f{f} 탄 {:.3} 몸 {:.3} 조각 {:.3} | {}", m1 * d1 * stat(e, g1).2[0] / q0, pb / q0, pf / q0, l.join(" ")); } }
            e.read_sync();

            let (n1, _, v1, _) = stat(e, g1); let (n2, _, v2, _) = stat(e, g2);
            let (pb, pf) = mom(e, &sl, d1, d2); let (p0, p1, p2) = (m1 * d1 * v as f64, m1 * d1 * v1[0], pb + pf);
            if std::env::var("DT_SHORT").is_ok() { println!("충돌 {name} {v} m/s: 탄 {:.3} + 표적 {:.3} + 조각 {:.3} = {:.3}", p1 / p0, pb / p0, pf / p0, (p1 + p2) / p0); continue; }
            println!("충돌 {name} {v} m/s: 깊이 {d1:.1}/{d2:.1} · 속도 {:.2} / {:.2} m/s · 진짜 운동량 합 ÷ 처음 {:.3} (조각만 {:.3}) · 덩어리 질량 남음 {:.2}/{:.2}", v1[0], v2[0], (p1 + p2) / p0, (m1 * v1[0] + m2 * v2[0]) / (m1 * v as f64), n1 / m1, n2 / m2);
        }
    }
    // 2. 가만히 있기: 바닥 위 큰 상자 위 작은 상자, 옆에 빈 차체와 막대
    let (w, h) = (e.w as i32, e.h as i32); e.reset(); e.dt = 1.0;
    for x in 0..w { for y in h - 4..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    let y = h - 4; let gs = [("큰 상자", rect(e, 60, y - 40, 40, 40, 0, st)), ("위 작은 상자", rect(e, 74, y - 52, 12, 12, 0, st)), ("맨 위 나무", rect(e, 76, y - 60, 8, 8, 0, wd)), ("빈 차체", rect(e, 160, y - 50, 120, 50, 3, st)), ("차체 위 막대", rect(e, 200, y - 53, 30, 3, 0, st))];
    e.frame(true, false); e.read_sync(); let c0: Vec<_> = gs.iter().map(|g| stat(e, g.1)).collect();
    for k in 1..=env("DT_NF", 180.0) as usize { e.frame(true, false); if k % 60 == 0 { e.read_sync(); let l: Vec<String> = gs.iter().zip(&c0).map(|(g, c)| { let s = stat(e, g.1); format!("{} 옮김 ({:+.2},{:+.2}) {:.2} m/s", g.0, s.1[0] - c.1[0], s.1[1] - c.1[1], s.2[0].hypot(s.2[1])) }).collect(); println!("서 있기 f{k}: {}", l.join(" · ")); } }
}
