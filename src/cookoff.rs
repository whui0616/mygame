//! 전차 유폭 누출 시험 (PROBE=1 PROBE_SCENE=cook): 고정 안 된 밀폐 강철 차체(두께 COOK_T 기본 3칸) 안에 승무원 둘과 고폭약(COOK_N×COOK_N칸, COOK_EX 기본 TNT)을 넣고 터뜨린다.
//! 바깥에서 채워 들어가(강철 입자 1칸 안은 막힘) 닿는 칸에 있는 조직을 '밖'으로 세고, 차체 안쪽까지 닿으면 '구멍 남'으로 따로 표시한다: 닫혀 있는데 밖이 0이 아니면 장갑을 통과한 것.
use crate::engine::{cells_to_ms, Engine, SpawnOpt};
const TISSUE: [&str; 6] = ["SKIN", "FAT", "MUSCLE", "BONE", "BONEFRAG", "BLOOD"];
fn env(k: &str, d: f32) -> f32 { std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d) }
fn mx0(w: i32) -> f32 { w as f32 / 2.0 }
/// 저장한 장면에서 늦게 뜯기는 것 보기 (PROBE=1 PROBE_SCENE=late): LT_FILE=파일을 불러와 LT_SETTLE(10)프레임 두고,
/// LT_SHOT=x,y,m/s[,재질,길이,굵기]로 오른쪽(음수면 왼쪽)으로 쏘고 LT_TNT=x,y,n으로 n×n칸 폭약을 터뜨린 뒤 PROBE_NF 프레임을 LATE로 센다
pub fn late_scene(e: &mut Engine) {
    e.reset();
    let f = std::env::var("LT_FILE").expect("LT_FILE"); let b = std::fs::read(&f).expect("읽기");
    match crate::snapshot::decode(e, &b) { Ok((_, m)) => println!("{m} 판 {}x{}", e.w, e.h), Err(er) => { println!("불러오기 실패: {er}"); return; } }
    for _ in 0..env("LT_SETTLE", 10.0) as usize { e.frame(true, false); } e.read_sync();
    let nums = |k: &str| std::env::var(k).ok().map(|v| v.split(',').map(|x| x.to_string()).collect::<Vec<_>>());
    if let Some(v) = nums("LT_TNT") { let p: Vec<i32> = v.iter().map(|x| x.parse().unwrap()).collect(); let ex = e.db.id("TNT"); let mut c = 0;
        for y in 0..p[2] { for x in 0..p[2] { let (fx, fy) = ((p[0] + x) as f32 + 0.5, (p[1] + y) as f32 + 0.5); if (0..e.rb.n).any(|s| e.rb.data[s * 8 + 1][0] > 0.5 && (e.rb.data[s * 8][0] - fx).hypot(e.rb.data[s * 8][1] - fy) < 0.8) { continue; } c += 1; e.spawn(fx, fy, ex, SpawnOpt { temp: if (30..40).contains(&c) { Some(3000.0) } else { None }, ..Default::default() }); } } println!("폭약 {c}칸"); }
    let shoot = |e: &mut Engine| { if let Some(v) = nums("LT_SHOT") { let p = |i: usize, d: f32| v.get(i).and_then(|x| x.parse::<f32>().ok()).unwrap_or(d); let (x0, y0, ms) = (p(0, 0.0) as i32, p(1, 0.0) as i32, p(2, 300.0));
        let m = e.db.id(v.get(3).map(|s| s.as_str()).unwrap_or("STEEL")); let (l, t) = (p(4, 30.0) as i32, p(5, 9.0) as i32); let g = e.new_group();
        for y in 0..t { for x in 0..l { e.spawn((x0 + x) as f32 + 0.5, (y0 + y) as f32 + 0.5, m, SpawnOpt { group: g, ..Default::default() }); } }
        e.frame(false, false); e.read_sync(); e.frame(false, false); e.read_sync();
        let g = e.particle_at(x0 as f32 + 0.5, y0 as f32 + 0.5).map(|s| e.rb.data[s * 8 + 2][0]).unwrap_or(g as f32);
        let vel = [ms / cells_to_ms(1.0, e.db.sub), 0.0]; e.launch = Some(crate::engine::Launch { kind: 1, rect: [0.0; 4], group: g, new_group: 0.0, vel }); crate::armor::shot_start(e, g, vel); } };
    shoot(e); let again = env("LT_AGAIN", 0.0) as usize; let every = env("LT_EVERY", 1.0).max(1.0) as usize;   // LT_AGAIN=k: k프레임마다 한 발 더. LT_EVERY=k: 게임처럼 읽기를 기다리지 않고 k프레임마다만 센다
    let mut acc = 0.0;
    for k in 0..env("PROBE_NF", 300.0) as usize { crate::capture::tick(e, k); let t = std::time::Instant::now(); if again > 0 && k > 0 && k % again == 0 { e.read_sync(); shoot(e); println!("다시 쏨 f{k}"); } e.frame(true, false); if every == 1 { e.read_sync(); } else { let _ = e.device.poll(eframe::wgpu::PollType::Poll); } if k % 30 == 29 { e.read_sync(); } acc += t.elapsed().as_secs_f64() * 1e3;
        if let Some(p) = e.prof.as_mut() { p.frames = 1; let r = p.report(); let mut n = [0; 8]; for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] > 0.5 { n[e.db.mats[q[0] as usize].kind.clamp(0, 7) as usize] += 1; if e.rb.data[s * 8 + 2][0] < 0.5 { n[7] += 1; } } } println!("패스 f{k} 종류별 {n:?}: {r}"); }
        if std::env::var("LT_MS").is_ok() { let ms = t.elapsed().as_secs_f64() * 1e3; let w = e.mpm_wake_why(); println!("시간 f{k} {ms:.0} ms · 누적: 새 입자 {} 큰 충격 {} 영구 변형 {} 푼 단계 {} (빠른 길 {} 느린 길 {}) 입자 {} · 쪼갬 {}", w[0], w[1], w[2], w[3], w[4], w[5], w[6], e.split); }
        if k % 30 == 29 { let (mut n, mut fast, mut br) = (0, 0.0f32, 0); let mut hot = [0usize; 3]; let sn = strain(e); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } n += 1; let p = e.rb.data[s * 8]; fast = fast.max(cells_to_ms(p[2].hypot(p[3]), e.db.sub)); if e.rb.data[s * 8 + 2][1] as i32 & crate::engine::F_BROKEN != 0 { br += 1; } for (i, t) in [200.0, 600.0, 1400.0].iter().enumerate() { if q[1] > *t { hot[i] += 1; } } }
            println!("상태 f{k} ({:.1}초): 프레임 {:.0} ms · 쪼갬 {} · 입자 {n} 깨짐 {br} · 최고 {fast:.0} m/s · 200/600/1400도 넘는 것 {hot:?} · 어긋남 {}개 최대 {:.2}칸(덩어리 {}입자, {:.2}°) 결합 없음 {}", k as f32 / 60.0, acc / 30.0, e.split, sn.0, sn.1, sn.2, sn.3, sn.4); acc = 0.0; }
        if k % every == every - 1 { late(e, k); } }
}
/// 덩어리마다 쉼 자세(S.xy)를 지금 자리에 가장 잘 맞게 돌리고 옮긴 뒤 남는 어긋남: (1칸 넘게 어긋난 강체 입자, 최대 어긋남, 가장 심한 덩어리 크기·돌림각°, 결합이 하나도 없는 멀쩡한 연성 금속 수)
fn strain(e: &Engine) -> (usize, f32, usize, f32, usize) {
    let d = &e.rb.data; let mut g: std::collections::HashMap<i64, Vec<usize>> = Default::default(); let mut lone = 0;
    for s in 0..e.rb.n { let (q, r) = (d[s * 8 + 1], d[s * 8 + 2]); if q[0] < 0.5 || e.db.mats[q[0] as usize].kind != 1 || r[0] < 0.5 || r[1] as i32 & (crate::engine::F_BROKEN | crate::engine::F_LSM | crate::engine::F_PIN) != 0 { continue; }
        g.entry(r[0].round() as i64).or_default().push(s); if (0..4).all(|k| d[s * 8 + 3][k] < 0.5 && d[s * 8 + 4][k] < 0.5) { lone += 1; } }
    let (mut n, mut mx, mut sz, mut an) = (0, 0.0f32, 0, 0.0f32);
    for v in g.values().filter(|v| v.len() >= 20) { let k = v.len() as f64; let (mut a, mut b) = ([0f64; 2], [0f64; 2]); for &s in v { for i in 0..2 { a[i] += d[s * 8 + 7][i] as f64 / k; b[i] += d[s * 8][i] as f64 / k; } }
        let (mut c, mut z) = (0f64, 0f64); for &s in v { let (qx, qy) = (d[s * 8 + 7][0] as f64 - a[0], d[s * 8 + 7][1] as f64 - a[1]); let (px, py) = (d[s * 8][0] as f64 - b[0], d[s * 8][1] as f64 - b[1]); c += qx * px + qy * py; z += qx * py - qy * px; }
        let th = z.atan2(c); let (sn, cs) = th.sin_cos();
        for &s in v { let (qx, qy) = (d[s * 8 + 7][0] as f64 - a[0], d[s * 8 + 7][1] as f64 - a[1]); let r = (cs * qx - sn * qy + b[0] - d[s * 8][0] as f64).hypot(sn * qx + cs * qy + b[1] - d[s * 8][1] as f64) as f32; if r > 1.0 { n += 1; } if r > mx { mx = r; sz = v.len(); an = th.to_degrees() as f32; } } }
    (n, mx, sz, an, lone)
}
/// LATE=1: 매 프레임 고체 입자가 큰 덩어리(40입자 이상)에서 떨어지거나 새로 깨진 수를 찍는다 (맞거나 터진 몇 초 뒤 크게 뜯기는 것 찾기). LATE=n이면 n개 이상일 때만
pub fn late(e: &mut Engine, k: usize) {
    let Some(min) = std::env::var("LATE").ok().and_then(|v| v.parse::<usize>().ok()) else { return; };
    type Row = (f32, f32, i32, [f32; 4]);
    static PREV: std::sync::Mutex<(Vec<Row>, usize)> = std::sync::Mutex::new((Vec::new(), 0));
    e.read_sync(); let mut pv = PREV.lock().unwrap(); let sub = e.db.sub;
    let now: Vec<Row> = (0..e.rb.n).map(|s| { let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; (q[0], r[0], r[1] as i32, e.rb.data[s * 8]) }).collect();
    let solid = |m: f32| m > 0.5 && e.db.mats[m as usize].kind < 3;
    let cnt = |v: &[Row]| { let mut c: std::collections::HashMap<i64, usize> = Default::default(); for r in v { if solid(r.0) && r.1 > 0.5 { *c.entry(r.1.round() as i64).or_default() += 1; } } c };
    let (c0, c1) = (cnt(&pv.0), cnt(&now)); let big = |c: &std::collections::HashMap<i64, usize>, g: f32| g > 0.5 && c.get(&(g.round() as i64)).copied().unwrap_or(0) >= 40;
    let (mut brk, mut off, mut kick, mut lsm) = (0, 0, 0, 0); let mut bx = [f32::MAX, f32::MAX, f32::MIN, f32::MIN]; let mut mats: std::collections::BTreeMap<String, usize> = Default::default(); let mut vmax = 0.0f32;
    for (s, r) in now.iter().enumerate() { if !solid(r.0) { continue; } if r.2 & crate::engine::F_LSM != 0 { lsm += 1; }
        let Some(o) = pv.0.get(s) else { continue; }; if o.0 != r.0 { continue; }
        let b = r.2 & crate::engine::F_BROKEN != 0 && o.2 & crate::engine::F_BROKEN == 0; let f = big(&c0, o.1) && !big(&c1, r.1);
        let dv = cells_to_ms((r.3[2] - o.3[2]).hypot(r.3[3] - o.3[3]), sub); if dv > 5.0 { kick += 1; }
        if b { brk += 1; } if f { off += 1; }
        if b || f { let p = r.3; bx = [bx[0].min(p[0]), bx[1].min(p[1]), bx[2].max(p[0]), bx[3].max(p[1])]; vmax = vmax.max(cells_to_ms(p[2].hypot(p[3]), sub)); *mats.entry(e.db.mats[r.0 as usize].name.clone()).or_default() += 1; } }
    if !pv.0.is_empty() && (brk + off >= min || (lsm == 0) != (pv.1 == 0)) { let mut g: Vec<usize> = c1.values().copied().filter(|&n| n >= 10).collect(); g.sort_unstable_by(|a, b| b.cmp(a)); g.truncate(8);
        println!("늦게 f{k} ({:.2}초): 새로 깨짐 {brk} · 덩어리에서 떨어짐 {off} · 5 m/s 넘게 튄 것 {kick} · 휨 입자 {}→{lsm} · 자리 {:.0?} · 최고 {vmax:.0} m/s · {mats:?} · 덩어리 {g:?}", k as f32 / 60.0, pv.1, bx); }
    *pv = (now, lsm);
}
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
        late(e, k);
        if std::env::var("LATE").is_ok() || !(k < 12 || k % 4 == 3) { continue; }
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
                if o && (ids.contains(&(q[0] as usize)) || (std::env::var("COOK_GAS").is_ok() && e.db.mats[q[0] as usize].kind >= 4)) && prev.get(s).is_some_and(|v| !v.1) && shown < 14 { shown += 1; let v = prev[s].0; let db = bad.iter().map(|b| (b[0] - p[0]).hypot(b[1] - p[1])).fold(999.0f32, f32::min);
                    println!("   샘 f{k} #{s} {} 앞 ({:.1},{:.1}) v {:.0} → ({:.1},{:.1}) v {:.0} m/s T{:.0} 깃발 {:x} 덩어리 {} · 깨진 강철까지 {db:.1}칸", e.db.mats[q[0] as usize].name, v[0], v[1], cells_to_ms(v[2].hypot(v[3]), e.db.sub), p[0], p[1], cells_to_ms(p[2].hypot(p[3]), e.db.sub), q[1], r[1] as i32, r[0]); } }
            prev = now; }
        if !open && opened.is_none() { worst = worst.max(nout); }
        // COOK_GAS=1: 닫힌 차체 밖에 있는 기체를 재질별로 (밖/전체)
        // COOK_HIST=번호들: 프레임마다 그 입자의 재질, 가까운 강철까지 거리 셋, 그 강철들 속도
        if let Ok(v) = std::env::var("COOK_HIST") { for s in v.split(',').filter_map(|x| x.parse::<usize>().ok()) { if s >= e.rb.n { continue; } let p = e.rb.data[s * 8]; let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
            let mut l: Vec<(f32, usize)> = (0..e.rb.n).filter(|&j| e.rb.data[j * 8 + 1][0] as usize == st).map(|j| ((e.rb.data[j * 8][0] - p[0]).hypot(e.rb.data[j * 8][1] - p[1]), j)).collect(); l.sort_by(|a, b| a.0.total_cmp(&b.0));
            println!("자취 f{k} #{s} {} ({:.2},{:.2}) v({:.0},{:.0}) 밖 {} | {}", e.db.mats[q[0] as usize].name, p[0], p[1], cells_to_ms(p[2], e.db.sub), cells_to_ms(p[3], e.db.sub), out[((p[1] as i32).clamp(0, h - 1) * w + (p[0] as i32).clamp(0, w - 1)) as usize],
                l.iter().take(4).map(|&(d, j)| { let b = e.rb.data[j * 8]; format!("{d:.2}@({:+.2},{:+.2}) v({:.0},{:.0}) {:x}", b[0] - p[0], b[1] - p[1], cells_to_ms(b[2], e.db.sub), cells_to_ms(b[3], e.db.sub), e.rb.data[j * 8 + 2][1] as i32) }).collect::<Vec<_>>().join(" · ")); } }
        if std::env::var("COOK_GAS").is_ok() { let mut g: std::collections::BTreeMap<String, [usize; 2]> = Default::default();
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let m = q[0] as usize; if e.db.mats[m].kind < 4 { continue; } let p = e.rb.data[s * 8]; let o = out[((p[1] as i32).clamp(0, h - 1) * w + (p[0] as i32).clamp(0, w - 1)) as usize];
                let base = if q[3] > 1000.0 { "/폭약" } else { "" }; let v = g.entry(format!("{}{base}", e.db.mats[m].name)).or_default(); v[1] += 1; if o { v[0] += 1; } }
            println!("기체 f{k} {}: {g:?}", if open { "구멍" } else { "닫힘" }); }
        println!("cook f{k}: {} · 조직 밖 {nout}/{ntis} {leak:?} · 조직 최고 {fast:.0} m/s · 폭약 {exl} · 강철 {sm:.0}(차체 {nh}) 중심 ({mx:.1},{my:.1}) 속도 ({:.2},{:.2}) m/s", if open { "구멍 남" } else { "닫힘" }, cells_to_ms((sv[0] / sm.max(1.0)) as f32, e.db.sub), cells_to_ms((sv[1] / sm.max(1.0)) as f32, e.db.sub));
    }
    println!("기록: 두께 {t}칸 폭약 {n}x{n} · 닫힌 동안 밖으로 샌 조직 최대 {worst} · 구멍 {opened:?}");
}
