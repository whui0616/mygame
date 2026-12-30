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
/// 처음 표적 입자 전부의 운동량과 운동 에너지. 깊이는 게임이 쓰는 것과 같게 센다: 가장 큰 강체 덩어리(원래 몸)는 표적 깊이 d2, 휘는 판과 낱개는 때린 탄의 깊이 d1,
/// 떨어져 나온 덩어리는 자기 모양 깊이(d1보다 얇으면 d1: 탄 깊이만큼 뜯긴 것의 한 조각). (원래 몸 몫, 나머지 몫, 에너지) kg칸·m/s
fn mom(e: &Engine, sl: &[usize], d1: f64, d2: f64) -> (f64, f64, f64) {
    let mut by: std::collections::HashMap<(i64, bool), (usize, f64, f64)> = Default::default();
    for &s in sl { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let r = e.rb.data[s * 8 + 2]; let fl = r[1] as i32; let g = if fl & crate::engine::F_BROKEN != 0 { 0 } else { r[0].round() as i64 };
        let (w, p) = (e.db.table_mass(q[0] as usize) as f64, e.rb.data[s * 8]); let v = by.entry((g, fl & crate::engine::F_LSM != 0)).or_default();
        v.0 += 1; v.1 += w * cells_to_ms(p[2], e.db.sub) as f64; v.2 += w * (cells_to_ms(p[2], e.db.sub).powi(2) + cells_to_ms(p[3], e.db.sub).powi(2)) as f64; }
    let big = by.iter().filter(|(k, _)| k.0 > 0 && !k.1).max_by_key(|(_, v)| v.0).map(|(k, _)| k.0).unwrap_or(-1);
    let lo = d1.min(d2);
    // 휘는 판 뒤쪽 깊이(d2 - d1)는 원래 몸에 붙은 채 같이 움직인다
    let vm = by.get(&(big, false)).map(|v| v.1 / v.0 as f64).unwrap_or(0.0); let back: f64 = by.iter().filter(|(k, _)| k.1 && big >= 0).map(|(_, v)| v.0 as f64 * vm * (d2 - lo)).sum();
    by.iter().fold((back, 0.0, 0.0), |a, (k, v)| { let main = k.0 == big && !k.1;
        let d = if main { d2 } else if k.0 == 0 || k.1 { lo } else { stat(e, k.0 as f32).3.clamp(lo, d2) };
        if main { (a.0 + v.1 * d, a.1, a.2 + v.2 * d) } else { (a.0, a.1 + v.1 * d, a.2 + v.2 * d) } })
}
/// GT_V=속도들: 닫힌 빈 차체(강철 3칸)를 던져 안의 연기가 새는지, 앞에 놓인 연기 속을 지나며 연기가 차체 안으로 들어오는지 센다 (둘 다 0이어야 맞다)
fn gas_probe(e: &mut Engine) {
    let (st, sm) = (e.db.id("STEEL"), e.db.id(&std::env::var("GT_M").unwrap_or("SMOKE".into())));
    let vs: Vec<f32> = std::env::var("GT_V").unwrap_or_default().split(',').filter_map(|x| x.parse().ok()).collect(); let t = env("GT_T", 3.0) as i32;
    for case in ["안에 담음", "앞에 둠"] { for &v in &vs {
        e.reset(); let (x0, y0, w, h) = (60, 80, 60, 40); let g = rect(e, x0, y0, w, h, t, st); let mut sl = vec![];
        let (xa, xb) = if case == "앞에 둠" { (x0 + w + 6, x0 + w + 46) } else { (x0 + t + 2, x0 + w - t - 2) };
        for y in (y0 + t + 2..y0 + h - t - 2).step_by(2) { for x in (xa..xb).step_by(2) { e.spawn(x as f32 + 0.5, y as f32 + 0.5, sm, SpawnOpt::default()); } }
        e.dt = 0.1; e.frame(true, false); e.read_sync();
        for s in 0..e.rb.n { if e.rb.data[s * 8 + 1][0].round() as usize == sm { sl.push(s); } }
        // 차체 네 모서리 입자: 구르는 차체를 따라가는 자
        let at = |e: &Engine, x: i32, y: i32| (0..e.rb.n).find(|&s| e.rb.data[s * 8 + 1][0].round() as usize == st && (e.rb.data[s * 8][0] - x as f32 - 0.5).abs() < 0.4 && (e.rb.data[s * 8][1] - y as f32 - 0.5).abs() < 0.4).unwrap_or(0);
        let cr = [at(e, x0, y0), at(e, x0 + w - 1, y0), at(e, x0, y0 + h - 1)];
        e.launch = Some(Launch { kind: 1, rect: [0.0; 4], group: g, new_group: 0.0, vel: [ms_to_cells(v, e.db.sub), 0.0] });
        // 차체가 200칸 갈 때까지
        e.dt = env("GT_DT", 1.0); let per = ms_to_cells(v, e.db.sub) * e.sub_steps as f32 * e.dt; let nf = (200.0 / per).ceil().clamp(1.0, 200.0) as usize; if per > 200.0 { e.dt *= 200.0 / per; }
        let mut worst = 0; let mut last = String::new();
        for _ in 0..nf { e.frame(true, false); e.read_sync();
            let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN]; let mut n = 0; let mut vx = 0.0;
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0].round() as usize != st { continue; } let p = e.rb.data[s * 8]; n += 1; vx += p[2]; b[0] = b[0].min(p[0]); b[1] = b[1].min(p[1]); b[2] = b[2].max(p[0]); b[3] = b[3].max(p[1]); }
            let (mut i, mut o, mut wl) = (0, 0, 0); let th = t as f32;
            let (c0, c1, c2) = (e.rb.data[cr[0] * 8], e.rb.data[cr[1] * 8], e.rb.data[cr[2] * 8]); let (wf, hf) = (w as f32 - 1.0, h as f32 - 1.0);
            let (ux, uy) = ([(c1[0] - c0[0]) / wf, (c1[1] - c0[1]) / wf], [(c2[0] - c0[0]) / hf, (c2[1] - c0[1]) / hf]);
            for &s in &sl { if e.rb.data[s * 8 + 1][0].round() as usize != sm { continue; } let p = e.rb.data[s * 8]; let (dx, dy) = (p[0] - c0[0], p[1] - c0[1]); let (a, b) = (dx * ux[0] + dy * ux[1], dx * uy[0] + dy * uy[1]);
                if a < -0.4 || a > wf + 0.4 || b < -0.4 || b > hf + 0.4 { o += 1; } else if a > th - 0.6 && a < wf - th + 0.6 && b > th - 0.6 && b < hf - th + 0.6 { i += 1; } else { wl += 1;
                    if std::env::var("GT_DBG").is_ok() && wl <= 6 { let mut n: Vec<f32> = (0..e.rb.n).filter(|&k| e.rb.data[k * 8 + 1][0].round() as usize == st).map(|k| ((e.rb.data[k * 8][0] - p[0]).powi(2) + (e.rb.data[k * 8][1] - p[1]).powi(2)).sqrt()).collect(); n.sort_by(|a, b| a.total_cmp(b));
                        println!("  벽 속 #{s} 차체 자리 ({a:.2},{b:.2}) 가까운 강철 {:.2} {:.2} {:.2} {:.2} 속도 ({:.0},{:.0}) 온도 {:.0} 깃발 {} 덩어리 {}", n[0], n[1], n[2], n[3], cells_to_ms(p[2], e.db.sub), cells_to_ms(p[3], e.db.sub), e.rb.data[s * 8 + 1][1], e.rb.data[s * 8 + 2][1], e.rb.data[s * 8 + 2][0]); } } }
            if std::env::var("GT_DBG").is_ok() { println!("  안 {i} 벽 속 {wl} 밖 {o}"); }
            let bad = if case == "앞에 둠" { i } else { o }; worst = worst.max(bad);
            last = format!("안 {i} 벽 속 {wl} 밖 {o} · 차체 {n}입자 x {:.0}~{:.0} {:.0} m/s", b[0], b[2], cells_to_ms(vx / n.max(1) as f32, e.db.sub)); }
        println!("연기 {case} {v} m/s: 잘못 지나간 것 최대 {worst}/{} · 끝 {last}", sl.len());
    } }
}
pub fn probe(e: &mut Engine) {
    if std::env::var("GT_V").is_ok() { return gas_probe(e); }
    let (st, wd, wall) = (e.db.id("STEEL"), e.db.id("WOOD"), e.db.id("WALL"));
    let shoot = |e: &mut Engine, g: f32, v: f32| { let v = ms_to_cells(v, e.db.sub); e.launch = Some(Launch { kind: 1, rect: [0.0; 4], group: g, new_group: 0.0, vel: [v, 0.0] }); };
    // 1. 충돌: (이름, 재질, 탄 가로·세로, 표적 가로·세로·속 빔 두께)
    let vs: Vec<f32> = std::env::var("DT_V").map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or(vec![15.0, 100.0]);
    for (name, m, a, b) in [("나무 12×12 → 나무 40×40", wd, [12, 12], [40, 40, 0]), ("강철 12×12 → 강철 40×40", st, [12, 12], [40, 40, 0]), ("강철 막대 30×3 → 강철 40×40", st, [30, 3], [40, 40, 0]), ("강철 40×40 → 강철 12×12", st, [40, 40], [12, 12, 0]), ("강철 12×12 → 빈 차체 120×50", st, [12, 12], [120, 50, 3])] {
        if std::env::var("DT_ONLY").is_ok_and(|v| !name.contains(&v)) { continue; }
        for &v in &vs {
            e.reset(); let g1 = rect(e, 150 - a[0], 80 - a[1] / 2, a[0], a[1], 0, m); let g2 = rect(e, 156, 80 - b[1] / 2, b[0], b[1], b[2], m);
            e.dt = 0.1; e.frame(true, false); e.read_sync();
            // DT_PRE=m/s: 표적을 먼저 이 속도로 던져 둔다 (한 번 날아간 물체도 맞으면 휘는지, 날아가는 물체도 휘는지)
            let pre = env("DT_PRE", 0.0); if pre != 0.0 { shoot(e, g2, pre); e.dt = 0.02; e.frame(true, false); e.read_sync(); }
            shoot(e, g1, v); e.dt = env("DT_DT", 0.1) as f32;
            let (m1, _, _, d1) = stat(e, g1); let (m2, _, _, d2) = stat(e, g2);
            let sb: Vec<usize> = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] > 0.5 && (e.rb.data[s * 8 + 2][0] - g1).abs() < 0.5).collect();
            let sl: Vec<usize> = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] > 0.5 && (e.rb.data[s * 8 + 2][0] - g2).abs() < 0.5).collect();
            let n = ((12.0 / ms_to_cells(v, e.db.sub)) / (e.sub_steps as f32 * env("DT_DT", 0.1) as f32)).ceil().clamp(6.0, 400.0) as usize * env("DT_K", 1.0) as usize;
            for f in 0..n { if let Ok(v) = std::env::var("DT_TF") { let b: Vec<usize> = v.split(',').filter_map(|x| x.parse().ok()).collect(); e.trace_on = b.len() == 2 && f >= b[0] && f <= b[1]; } e.frame(true, false); for l in e.trace_out.drain(..) { println!("{l}"); }
                // DT_DUMP=프레임,x0,x1,y0,y1: 그 자리 판 입자의 안쪽 상태 (J = 부피 비, 100 넘는 소성 = 방금 뺀 입자)
                if let Ok(v) = std::env::var("DT_DUMP") { let b: Vec<f32> = v.split(',').filter_map(|x| x.parse().ok()).collect(); if b.len() == 5 && f == b[0] as usize { let mut l = e.mpm_all(); l.retain(|q| q.4[0] > b[1] && q.4[0] < b[2] && q.4[1] > b[3] && q.4[1] < b[4]); l.sort_by(|a, b| a.4[0].total_cmp(&b.4[0]));
                    for q in l { let (fm, x) = (q.3, q.4); println!("  판 #{} {} ({:.2},{:.2}) v({:.0},{:.0}) F[{:.3} {:.3} {:.3} {:.3}] J {:.3} 소성 {:.3}", q.1, if q.2 { "닻" } else { "휨" }, x[0], x[1], x[2] * crate::engine::CELL_M, x[3] * crate::engine::CELL_M, fm[0], fm[1], fm[2], fm[3], fm[0] * fm[3] - fm[1] * fm[2], q.5); } } }   // BS_TRACE=번호 DT_TF=첫,끝: 입자 하나 추적
                // DT_TR=1: 프레임마다 운동량이 어디 있는지 (덩어리별 입자 수@평균 속도, 판 = 휘는 입자)
                if std::env::var("DT_TR").is_ok() { e.read_sync(); if std::env::var("MPM_DBGB").is_ok() { e.mpm_ledger(); let q = |sl: &[usize]| sl.iter().map(|&s| e.db.table_mass(e.rb.data[s * 8 + 1][0] as usize) * e.rb.data[s * 8][2]).sum::<f32>(); eprintln!("    조각 운동량(g·칸/단계): 탄 {:.1} 표적 {:.1} 몸: {:?} 판: {:?}", q(&sb), q(&sl), e.heavy_peek(g2), e.heavy_peek(g2 + 1.0)); } let (pb, pf, ek) = mom(e, &sl, d1, d2); let q0 = m1 * d1 * v as f64;
                    let mut by: std::collections::BTreeMap<(i64, bool), (usize, f64)> = Default::default();
                    for &s in &sl { let r = e.rb.data[s * 8 + 2]; let k = by.entry((r[0].round() as i64, (r[1] as i32) & crate::engine::F_LSM != 0)).or_default(); k.0 += 1; k.1 += cells_to_ms(e.rb.data[s * 8][2], e.db.sub) as f64; }
                    let l: Vec<String> = by.iter().filter(|(_, v)| v.0 > 15).map(|(k, v)| format!("{}{}:{}@{:.2}", k.0, if k.1 { "판" } else { "" }, v.0, v.1 / v.0 as f64)).collect();
                    let bt = mom(e, &sb, d1, d1); let pt = bt.0 + bt.1; println!("  f{f} 합 {:.3} 표적 에너지 {:.3} | 탄 {:.3} 몸 {:.3} 조각 {:.3} | {}", (pt + pb + pf) / q0, ek / (q0 * v as f64), pt / q0, pb / q0, pf / q0, l.join(" ")); } }
            e.read_sync();

            let (n1, _, v1, _) = stat(e, g1); let (n2, _, v2, _) = stat(e, g2);
            let (pb, pf, ek) = mom(e, &sl, d1, d2); let (p0, p1, p2) = (m1 * d1 * v as f64, { let t = mom(e, &sb, d1, d1); t.0 + t.1 }, pb + pf);
            if std::env::var("DT_SHORT").is_ok() { println!("충돌 {name} {v} m/s: 탄 {:.3} + 표적 {:.3} + 조각 {:.3} · 표적 에너지 {:.3} = {:.3}", p1 / p0, pb / p0, pf / p0, ek / (p0 * v as f64), (p1 + p2) / p0); continue; }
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
