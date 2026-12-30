//! 전차 유폭 누출 시험 (PROBE=1 PROBE_SCENE=cook): 고정 안 된 밀폐 강철 차체(두께 COOK_T 기본 3칸) 안에 승무원 둘과 고폭약(COOK_N×COOK_N칸, COOK_EX 기본 TNT)을 넣고 터뜨린다.
//! 바깥에서 채워 들어가(강철 입자 1칸 안은 막힘) 닿는 칸에 있는 조직을 '밖'으로 세고, 차체 안쪽까지 닿으면 '구멍 남'으로 따로 표시한다: 닫혀 있는데 밖이 0이 아니면 장갑을 통과한 것.
use crate::engine::{cells_to_ms, Engine, SpawnOpt};
const TISSUE: [&str; 6] = ["SKIN", "FAT", "MUSCLE", "BONE", "BONEFRAG", "BLOOD"];
fn env(k: &str, d: f32) -> f32 { std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d) }
fn mx0(w: i32) -> f32 { w as f32 / 2.0 }
pub fn probe(e: &mut Engine) {
    e.reset();
    let (w, h) = (e.w as i32, e.h as i32);
    let (t, n, nf) = (env("COOK_T", 3.0) as i32, env("COOK_N", 6.0) as i32, env("PROBE_NF", 60.0) as usize);
    let wall = e.db.id("WALL"); let st = e.db.id("STEEL"); let ex = e.db.id(&std::env::var("COOK_EX").unwrap_or("TNT".into()));
    for x in 0..w { for y in h - 4..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    let (x0, x1, y1) = (w / 2 - 60, w / 2 + 60, h - 5); let y0 = y1 - 60;
    let hull = e.new_group();
    for y in y0..=y1 { for x in x0..=x1 { if x < x0 + t || x > x1 - t || y < y0 + t || y > y1 - t { e.spawn(x as f32 + 0.5, y as f32 + 0.5, st, SpawnOpt { group: hull, ..Default::default() }); } } }
    let mut ids: Vec<usize> = TISSUE.iter().map(|k| e.db.id(k)).collect();
    let frag = std::env::var("COOK_SHOT").ok().map(|k| e.db.id(&k)); if let Some(m) = frag { if m != st { ids.push(m); } }
    for cx in [w / 2 - 30, w / 2 + 30] { let g = e.new_group();
        for y in y1 - t - 40..=y1 - t { for dx in -7i32..=7 { let a = dx.abs().max(7 - (y - (y1 - t - 40)).min(7)); // 겉부터 피부 지방 근육, 속에 피와 뼈
            let m = match a { 7 => ids[0], 6 => ids[1], 1 | 2 => ids[5], 0 => ids[3], _ => ids[2] };
            e.spawn((cx + dx) as f32 + 0.5, y as f32 + 0.5, m, SpawnOpt { group: g, ..Default::default() }); } } }
    let ey = y1 - t - n;
    // COOK_WAIT(기본 8): 폭약을 놓고 이만큼 프레임이 지나 불씨 한 알을 넣는다 (게임처럼 놓인 폭약이 나중에 터진다). 0이면 예전처럼 첫 프레임에
    let wait = env("COOK_WAIT", 8.0) as usize;
    for x in 0..n { for y in 0..n { let hot = x == 0 && y == 0; if hot && wait > 0 { continue; } e.spawn((w / 2 - n / 2 + x) as f32 + 0.5, (ey + 1 + y) as f32 + 0.5, ex, SpawnOpt { temp: if hot { Some(3000.0) } else { None }, ..Default::default() }); } }
    if let Some(m) = frag { for x in -2..n + 2 { for y in -2..n { if x < 0 || x >= n || y < 0 { e.spawn((w / 2 - n / 2 + x) as f32 + 0.5, (ey + 1 + y) as f32 + 0.5, m, SpawnOpt { flags: crate::engine::F_BROKEN, ..Default::default() }); } } } }
    let rr = env("COOK_R", 0.9);   // 강철 중심에서 이 안은 막힘. 1.0이면 한 줄이 빠진 틈(중심 사이 2칸)도 막혔다고 세고, 0.8이면 기울어진 멀쩡한 차체를 구멍 났다고 센다
    let mut worst = 0usize; let mut opened = None;
    let speed = env("COOK_DT", 0.0);
    let who = std::env::var("COOK_WHO").is_ok(); let mut prev: Vec<([f32; 4], bool)> = Vec::new();
    for _ in 0..wait { e.frame(true, false); e.read_sync(); }
    if wait > 0 { e.spawn((w / 2 - n / 2) as f32 + 0.5, (ey + 1) as f32 + 0.5, ex, SpawnOpt { temp: Some(3000.0), ..Default::default() }); }
    for k in 0..nf {
        crate::capture::tick(e, k);
        if speed > 0.0 { e.dt = speed; }
        // BS_TRACE=번호 COOK_TF=첫,끝: 그 프레임들 동안 입자 하나를 세부 단계·패스마다 찍는다 (engine trace)
        if let Ok(v) = std::env::var("COOK_TF") { let b: Vec<usize> = v.split(',').filter_map(|x| x.parse().ok()).collect(); e.trace_on = b.len() == 2 && k >= b[0] && k <= b[1]; }
        e.frame(true, false);
        for l in e.trace_out.drain(..) { println!("{l}"); }
        if !(k < 12 || k % 4 == 3) { continue; }
        e.read_sync();
        let (wu, hu) = (w as usize, h as usize);
        let mut solid = vec![false; wu * hu];
        let (mut sm, mut sx, mut sy, mut sv, mut nh) = (0f64, 0f64, 0f64, [0f64; 2], 0);
        for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let m = q[0] as usize; if m != st && m != wall { continue; } let p = e.rb.data[s * 8];
            if m == st { let r = e.rb.data[s * 8 + 2]; sm += 1.0; sx += p[0] as f64; sy += p[1] as f64; sv[0] += p[2] as f64; sv[1] += p[3] as f64; if (r[0] - hull).abs() < 0.5 { nh += 1; } }
            for dy in -1..=1 { for dx in -1..=1 { let (cx, cy) = (p[0] as i32 + dx, p[1] as i32 + dy); if cx < 0 || cy < 0 || cx >= w || cy >= h { continue; }
                if (cx as f32 + 0.5 - p[0]).hypot(cy as f32 + 0.5 - p[1]) < rr { solid[cy as usize * wu + cx as usize] = true; } } } }
        // COOK_COL=x: 그 세로줄(±1.5칸)에서 처음 바닥판에 있던 강철과, 가운데 40칸 바닥판의 겹침(1칸 안에 0.6칸보다 가까운 강철 쌍)을 찍는다
        if let Ok(v) = std::env::var("COOK_COL") { let cx: f32 = v.parse().unwrap_or(w as f32 / 2.0); let mut all: Vec<(usize, [f32; 4], [f32; 4])> = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] as usize == st).map(|s| (s, e.rb.data[s * 8], e.rb.data[s * 8 + 2])).collect();
            let mid: Vec<_> = all.iter().filter(|a| (a.1[0] - mx0(w)).abs() < 25.0 && a.1[1] > (sy / sm.max(1.0)) as f32).cloned().collect(); let mut ov = 0; let mut kinds = [0; 3]; let mut md = 9.0f32;
            for i in 0..mid.len() { for j in i + 1..mid.len() { let d = (mid[i].1[0] - mid[j].1[0]).hypot(mid[i].1[1] - mid[j].1[1]); if d < 0.6 { ov += 1; let b = |q: usize| (mid[q].2[1] as i32 & crate::engine::F_BROKEN != 0 || mid[q].2[0] < 0.5) as usize; kinds[b(i) + b(j)] += 1; } md = md.min(d); } }
            let br = mid.iter().filter(|a| a.2[1] as i32 & crate::engine::F_BROKEN != 0).count(); let ls = mid.iter().filter(|a| a.2[1] as i32 & crate::engine::F_LSM != 0).count();
            println!("줄 f{k}: 바닥판 가운데 {}입자, 겹친 쌍 {ov} [몸끼리, 몸-조각, 조각끼리] {kinds:?}, 가장 가까운 {md:.2}칸, 깨짐 {br}, 휨 {ls}", mid.len());
            all.retain(|a| (a.1[0] - cx).abs() < 1.5 && a.1[1] > (sy / sm.max(1.0)) as f32); all.sort_by(|a, b| a.1[1].total_cmp(&b.1[1]));
            for a in all { println!("   #{} ({:.2},{:.2}) v({:.1},{:.1}) 깃발 {:x} 덩어리 {}", a.0, a.1[0], a.1[1], cells_to_ms(a.1[2], e.db.sub), cells_to_ms(a.1[3], e.db.sub), a.2[1] as i32, a.2[0]); } }
        let mut out = vec![false; wu * hu]; let mut q = vec![0usize]; out[0] = true;
        while let Some(c) = q.pop() { let (x, y) = (c % wu, c / wu);
            for (nx, ny) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] { if nx < wu && ny < hu { let d = ny * wu + nx; if !out[d] && !solid[d] { out[d] = true; q.push(d); } } } }
        let (mx, my) = ((sx / sm.max(1.0)) as f32, (sy / sm.max(1.0)) as f32);
        let open = (-3..=3).any(|d| out[((my as i32 + d).clamp(0, h - 1) * w + (mx as i32).clamp(0, w - 1)) as usize]);
        if open && opened.is_none() { opened = Some(k); }
        // COOK_MAP=x0,y0,x1,y1: 그 칸 범위를 글자로 찍는다 (#=멀쩡한 강철, %=깨진 강철, l=휨 계산 강철, W=바닥, o=조직, *=밖으로 센 조직, .=빈 칸이고 밖)
        if let Ok(v) = std::env::var("COOK_MAP") { let b: Vec<i32> = v.split(',').filter_map(|x| x.parse().ok()).collect(); if b.len() == 4 && k >= 1 {
            let mut g = vec![vec![' '; (b[2] - b[0]) as usize]; (b[3] - b[1]) as usize];
            for (j, r) in g.iter_mut().enumerate() { for (i, c) in r.iter_mut().enumerate() { if out[((b[1] + j as i32) * w + b[0] + i as i32) as usize] { *c = '.'; } } }
            for s in 0..e.rb.n { let p = e.rb.data[s * 8]; let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; if q[0] < 0.5 { continue; } let (x, y) = (p[0] as i32, p[1] as i32); if x < b[0] || y < b[1] || x >= b[2] || y >= b[3] { continue; }
                let m = q[0] as usize; let f = r[1] as i32; let c = &mut g[(y - b[1]) as usize][(x - b[0]) as usize];
                if m == st { *c = if f & crate::engine::F_BROKEN != 0 { '%' } else if f & crate::engine::F_LSM != 0 { 'l' } else { '#' }; } else if m == wall { *c = 'W'; } else if ids.contains(&m) && !"#%lW".contains(*c) { *c = if out[(y * w + x) as usize] { '*' } else { 'o' }; } }
            println!("지도 f{k}"); for r in g { println!("{}", r.into_iter().collect::<String>()); } } }
        let mut leak: std::collections::BTreeMap<String, usize> = Default::default(); let (mut nout, mut ntis, mut exl) = (0, 0, 0); let mut fast = 0f32;
        for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let m = q[0] as usize; if m == ex { exl += 1; }
            let base = if e.db.mats[m].kind >= 3 && q[3] > 0.5 { q[3] as usize } else { m }; if !ids.contains(&base) && !ids.contains(&m) { continue; } ntis += 1;
            let p = e.rb.data[s * 8]; fast = fast.max(cells_to_ms(p[2].hypot(p[3]), e.db.sub));
            let (cx, cy) = ((p[0] as i32).clamp(0, w - 1), (p[1] as i32).clamp(0, h - 1));
            if out[(cy * w + cx) as usize] { nout += 1; *leak.entry(e.db.mats[m].name.clone()).or_default() += 1; } }
        if who { let bad: Vec<[f32; 2]> = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] as usize == st && (e.rb.data[s * 8 + 2][1] as i32 & crate::engine::F_BROKEN) != 0).map(|s| [e.rb.data[s * 8][0], e.rb.data[s * 8][1]]).collect();
            let mut now = Vec::new(); let mut shown = 0;
            for s in 0..e.rb.n { let p = e.rb.data[s * 8]; let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; let (cx, cy) = ((p[0] as i32).clamp(0, w - 1), (p[1] as i32).clamp(0, h - 1)); let o = q[0] > 0.5 && out[(cy * w + cx) as usize]; now.push((p, o));
                if o && ids.contains(&(q[0] as usize)) && prev.get(s).is_some_and(|v| !v.1) && shown < 14 { shown += 1; let v = prev[s].0; let db = bad.iter().map(|b| (b[0] - p[0]).hypot(b[1] - p[1])).fold(999.0f32, f32::min);
                    println!("   샘 f{k} #{s} {} 앞 ({:.1},{:.1}) v {:.0} → ({:.1},{:.1}) v {:.0} m/s T{:.0} 깃발 {:x} 덩어리 {} · 깨진 강철까지 {db:.1}칸", e.db.mats[q[0] as usize].name, v[0], v[1], cells_to_ms(v[2].hypot(v[3]), e.db.sub), p[0], p[1], cells_to_ms(p[2].hypot(p[3]), e.db.sub), q[1], r[1] as i32, r[0]); } }
            prev = now; }
        if !open && opened.is_none() { worst = worst.max(nout); }
        // COOK_GAS=1: 닫힌 차체 밖에 있는 기체를 재질별로 (밖/전체)
        if std::env::var("COOK_GAS").is_ok() { let mut g: std::collections::BTreeMap<String, [usize; 2]> = Default::default();
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let m = q[0] as usize; if e.db.mats[m].kind < 4 { continue; } let p = e.rb.data[s * 8]; let o = out[((p[1] as i32).clamp(0, h - 1) * w + (p[0] as i32).clamp(0, w - 1)) as usize];
                let base = if q[3] > 1000.0 { "/폭약" } else { "" }; let v = g.entry(format!("{}{base}", e.db.mats[m].name)).or_default(); v[1] += 1; if o { v[0] += 1; } }
            println!("기체 f{k} {}: {g:?}", if open { "구멍" } else { "닫힘" }); }
        println!("cook f{k}: {} · 조직 밖 {nout}/{ntis} {leak:?} · 조직 최고 {fast:.0} m/s · 폭약 {exl} · 강철 {sm:.0}(차체 {nh}) 중심 ({mx:.1},{my:.1}) 속도 ({:.2},{:.2}) m/s", if open { "구멍 남" } else { "닫힘" }, cells_to_ms((sv[0] / sm.max(1.0)) as f32, e.db.sub), cells_to_ms((sv[1] / sm.max(1.0)) as f32, e.db.sub));
    }
    println!("기록: 두께 {t}칸 폭약 {n}x{n} · 닫힌 동안 밖으로 샌 조직 최대 {worst} · 구멍 {opened:?}");
}
