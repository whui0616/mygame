//! 거꾸로 튀는 탄 찾기: 사용자가 쓰는 장면(전차 mbt, 인체 body)에서 발사 도구처럼 탄을 쏘고,
//! 발사 방향 반대로 빠르게 나가는 탄·조각을 매 프레임 찾는다.
//! PROBE_SCENE=bounce:mbt BS_SRC=x,y(선반 탄을 고를 자리) BS_AT=x,y(그 탄 모양을 새로 만들 자리, 없으면 선반 탄을 그대로 발사)
//! BS_V=m/s BS_ANG=도(0=오른쪽, +는 아래) BS_TIME=재생 속도 %(100, 10, 1, 0.1, 0.01) BS_BLOCK=none|wall:x|block:x|steel:x
//! BS_SUB=전체 세부 단계 상한 BS_PNG=폴더(프레임 그림)
//! BS_REV=1: 프레임 사이 발사 방향 속도가 +100 m/s 넘다가 −50 m/s 아래로 뒤집힌 고체 입자를 이웃(앞/지금)과 함께 찍는다 (BS_JUMP와 같은 줄 모양)
use crate::armor::{cells_to_ms, ms_to_cells};
use crate::engine::{Engine, SpawnOpt};
use crate::mats::K_SOLID;

fn envf(k: &str) -> Option<Vec<f32>> { std::env::var(k).ok().map(|v| v.split(',').filter_map(|x| x.trim().parse().ok()).collect()) }

pub fn probe(e: &mut Engine, key: &str) {
    if key == "edge" { return edge(e); }
    if key == "vblob" { return vblob(e); }
    let s = crate::scenes::build(&e.db, key).expect("장면");
    crate::scenes::commit(e, &s);
    // 막는 것: 그린 고정 벽(WALL), 고정 강철, 고정 안 한 두꺼운 강철 블록(바닥 위)
    let blk = std::env::var("BS_BLOCK").unwrap_or("none".into());
    if let Some((k, x)) = blk.split_once(':') {
        let x0: i32 = x.parse().unwrap_or(460);
        let (t, pin, w, y0) = match k { "wall" => (e.db.id("WALL"), true, 6, 0), "steel" => (e.db.id("STEEL"), true, 6, 0), _ => (e.db.id("STEEL"), false, 12, 40) };
        let gb = e.new_group();
        e.read_sync();
        let mut occ = std::collections::HashSet::new(); for i in 0..e.rb.n { if e.rb.data[i * 8 + 1][0] > 0.5 { let p = e.rb.data[i * 8]; occ.insert((p[0].floor() as i32, p[1].floor() as i32)); } }
        for y in y0..200 { for xx in x0..(x0 + w).min(e.w as i32) { if occ.contains(&(xx, y)) { continue; } e.spawn(xx as f32 + 0.5, y as f32 + 0.5, t, SpawnOpt { group: gb, flags: if pin { crate::engine::F_PIN } else { 0 }, ..Default::default() }); } }
    }
    for _ in 0..2 { e.frame(true, false); }
    e.read_sync();
    let src = envf("BS_SRC").unwrap_or(vec![12.0, 115.0]);
    let near = (0..e.rb.n).filter(|&i| { let q = e.rb.data[i * 8 + 1]; q[0] > 0.5 && e.db.mats[q[0] as usize].kind == K_SOLID && e.rb.data[i * 8 + 2][0] > 0.5 })
        .min_by(|&a, &b| { let d = |i: usize| { let p = e.rb.data[i * 8]; (p[0] - src[0]).powi(2) + (p[1] - src[1]).powi(2) }; d(a).partial_cmp(&d(b)).unwrap() }).expect("탄");
    let g0 = e.rb.data[near * 8 + 2][0];
    let cells: Vec<(f32, f32, usize)> = (0..e.rb.n).filter(|&i| e.rb.data[i * 8 + 1][0] > 0.5 && (e.rb.data[i * 8 + 2][0] - g0).abs() < 0.5).map(|i| { let p = e.rb.data[i * 8]; (p[0], p[1], e.rb.data[i * 8 + 1][0] as usize) }).collect();
    // BS_SHELL=TNT|C4|PETN..: 선반 탄 대신 강철 껍질(1칸, 머리 2칸) 안에 폭약을 채운 16×8칸 복합탄 (한 덩어리 = 붙인 탄). BS_AT과 함께
    let cells: Vec<(f32, f32, usize)> = if let Ok(fill) = std::env::var("BS_SHELL") { let st = e.db.id("STEEL"); let fs: Vec<usize> = fill.split('+').map(|k| e.db.id(k)).collect(); let fm = fs[0]; let fb = *fs.last().unwrap(); let mut v = Vec::new(); for x in 0..16 { for y in 0..8 { let wall = y == 0 || y == 7 || x == 0 || x >= 14; v.push((x as f32 + 0.5, y as f32 + 0.5, if wall { st } else if x >= 7 { fm } else { fb })); } } v } else { cells };
    let ms = envf("BS_V").map(|v| v[0]).unwrap_or(400.0);
    let ang = envf("BS_ANG").map(|v| v[0]).unwrap_or(0.0).to_radians();
    let dir = [ang.cos(), ang.sin()];
    let v = [ms_to_cells(ms) * dir[0], ms_to_cells(ms) * dir[1]];
    let mut name = std::collections::BTreeMap::<String, usize>::new(); for c in &cells { *name.entry(e.db.mats[c.2].name.clone()).or_default() += 1; }
    let (cx, cy) = (cells.iter().map(|c| c.0).sum::<f32>() / cells.len() as f32, cells.iter().map(|c| c.1).sum::<f32>() / cells.len() as f32);
    let mut shot: Vec<bool>;
    let g;
    if let Some(at) = envf("BS_AT") {
        // 발사 도구의 '등록한 탄 새로 만들기'처럼: 머리가 발사 방향을 보게 돌려서 그 자리에 만든다 (긴 쪽이 x라 가정)
        g = e.new_group();
        let (cs, sn) = (ang.cos(), ang.sin());
        let mut used = std::collections::HashSet::new();
        let mut made = Vec::new();
        // 새 탄 자리에 이미 있는 입자가 있으면(겹쳐 만들면 첫 세부 단계에 탄이 장갑 속에서 녹고 사방으로 튄다) 발사 반대쪽으로 2칸씩 물려 빈 자리를 찾는다 (BS_KEEP=1이면 그대로)
        let mut at = at.clone();
        { let mut occ: std::collections::HashMap<(i32, i32), usize> = Default::default(); for i in 0..e.rb.n { let q = e.rb.data[i * 8 + 1]; if q[0] > 0.5 { let p = e.rb.data[i * 8]; occ.insert((p[0].floor() as i32, p[1].floor() as i32), q[0] as usize); } }
          let count = |at: &Vec<f32>| { let mut hit = std::collections::BTreeMap::<String, usize>::new(); for c in &cells { let (fx, fy) = (c.0 - cx, c.1 - cy); let (X, Y) = ((at[0] + cs * fx - sn * fy).floor() as i32, (at[1] + sn * fx + cs * fy).floor() as i32); for dy in -1..=1 { for dx in -1..=1 { if let Some(&m) = occ.get(&(X + dx, Y + dy)) { *hit.entry(e.db.mats[m].name.clone()).or_default() += 1; } } } } hit };
          let h0 = count(&at); println!("새 탄 자리 ({:.0},{:.0}) 겹침(1칸 안, 칸 수): {:?}", at[0], at[1], h0);
          if std::env::var("BS_KEEP").is_err() { let mut k = 0; while !count(&at).is_empty() && k < 200 { at[0] -= 2.0 * cs; at[1] -= 2.0 * sn; k += 1; } if k > 0 { println!("  빈 자리로 옮김: ({:.0},{:.0}) 겹침 {:?}", at[0], at[1], count(&at)); } } }
        for c in &cells { let (fx, fy) = (c.0 - cx, c.1 - cy); let (X, Y) = ((at[0] + cs * fx - sn * fy).floor() as i32, (at[1] + sn * fx + cs * fy).floor() as i32);
            if !used.insert((X, Y)) { continue; }
            if let Some(k) = e.spawn(X as f32 + 0.5, Y as f32 + 0.5, c.2, SpawnOpt { group: g, vx: v[0], vy: v[1], ..Default::default() }) { made.push(k as usize); } }
        // 선반의 원래 탄은 지운다 대신 그대로 둔다(장면 그대로)
        e.frame(false, false); e.read_sync();
        shot = vec![false; e.rb.n.max(1)]; for k in made { if k < shot.len() { shot[k] = true; } }
        crate::armor::shot_start(e, g, v);
    } else {
        g = g0;
        e.launch = Some(crate::engine::Launch { kind: 1, rect: [0.0; 4], group: g, new_group: 0.0, vel: v });
        crate::armor::shot_start(e, g, v);
        shot = (0..e.rb.n).map(|i| e.rb.data[i * 8 + 1][0] > 0.5 && (e.rb.data[i * 8 + 2][0] - g).abs() < 0.5).collect();
    }
    println!("탄 {:?} 입자 {} 중심 ({cx:.0},{cy:.0}) → {:?} {ms} m/s {:.0}° 시간 {}% 막이 {blk}", name, shot.iter().filter(|&&b| b).count(), envf("BS_AT"), ang.to_degrees(), std::env::var("BS_TIME").unwrap_or("100".into()));
    let mut smat: Vec<usize> = cells.iter().map(|c| c.2).collect(); smat.sort(); smat.dedup();
    let mut tc = crate::snapshot::TimeCtl::default();
    tc.set(envf("BS_TIME").map(|v| v[0]).unwrap_or(100.0));
    let base = e.sub_steps.max(1);
    let sub_cap: u64 = std::env::var("BS_SUB").ok().and_then(|v| v.parse().ok()).unwrap_or(4000);
    let fr_cap: usize = std::env::var("BS_FR").ok().and_then(|v| v.parse().ok()).unwrap_or(400);
    let png = std::env::var("BS_PNG").ok();
    let th = ms_to_cells(50.0);
    let (mut best_s, mut best_o) = (0.0f32, 0.0f32);
    // 폭발물(성형 작약·폭약·반응 장갑·화약)이 터진 뒤 튄 입자는 '거꾸로 탄' 버그와 따로 센다: 선반의 성형작약탄이 떠돌던 뜨거운 조각에 터지면
    // 5 km/s 구리 분류와 폭풍이 장면 전체를 휘저어 거꾸로 빠른 조각이 생겼다 (실제 폭발)
    let exm: Vec<usize> = ["HEATC", "TNT", "ERA", "GUNPOW"].iter().map(|n| e.db.id(n) as usize).filter(|&m| m != 0).collect();
    let exc = |e: &crate::engine::Engine| (0..e.rb.n).filter(|&i| exm.contains(&(e.rb.data[i * 8 + 1][0] as usize))).count();
    let ex0 = exc(e); let mut ex_at: Option<usize> = None; let (mut pre_s, mut pre_o) = (0.0f32, 0.0f32);
    let mut best_s_at = String::new(); let mut best_o_at = String::new();
    let mut subs = 0u64; let mut f = 0usize; let mut first_rev = None;
    let wall = e.db.id("WALL");
    // BS_JUMP=1: 한 프레임 사이 느리던(20 m/s 아래) 고체가 갑자기 빨라진(100 m/s 넘게) 입자를 찾아, 앞 프레임 이웃(2.5칸 안)과 지금 이웃을 찍는다
    let rev = std::env::var("BS_REV").is_ok();
    let jump = std::env::var("BS_JUMP").is_ok() || rev;
    let mut prev: Vec<[f32; 8]> = Vec::new();
    while (subs as u64) < sub_cap && f < fr_cap {
        let (n, dt) = tc.steps(base, true);
        if n == 0 { continue; }
        // BS_TRACE=번호 BS_TF=첫,끝 프레임: 그 프레임들 동안 입자 하나를 세부 단계·패스마다 찍는다 (engine trace)
        if let Some(tf) = envf("BS_TF") { e.trace_on = e.trace.is_some() && (f + 1) as f32 >= tf[0] && (f + 1) as f32 <= *tf.get(1).unwrap_or(&tf[0]); }
        tc.run(e, n, dt); subs += n as u64; f += 1;
        if !e.trace_out.is_empty() { let nsub = e.trace_out.iter().filter(|l| l.contains(" 세부") && !l.contains("개 (")).count(); println!("  trace 시험 프레임 f{f} (세부 단계 {nsub}개, 이 시험 프레임에 엔진 프레임 {}개):", e.trace_out.iter().filter(|l| l.contains("개 (")).count()); let mut sk = 0; for l in e.trace_out.drain(..) { if l.contains("개 (") || ["장갑뒤", "물리뒤", "맞춤뒤", "끝"].iter().any(|k| l.contains(k)) { println!("{l}"); } else { sk += 1; } } println!("    (바뀐 것 없는 세부 단계 {sk}개 생략)"); }
        e.read_sync();
        // BS_BOX=x0,y0,x1,y1: 10프레임마다 그 상자 안 입자의 재질·덩어리 여부·온도 범위 (이상한 빛·가루 정체 찾기)
        if let Some(bx) = envf("BS_BOX") { if f % 10 == 0 && bx.len() == 4 {
            let mut h: std::collections::BTreeMap<String, (usize, f32, f32, f32)> = Default::default();
            for i in 0..e.rb.n { let q = e.rb.data[i * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[i * 8]; if p[0] < bx[0] || p[0] > bx[2] || p[1] < bx[1] || p[1] > bx[3] { continue; }
                let r = e.rb.data[i * 8 + 2]; let k = format!("{}/{}{}/fl{}", e.db.mats[q[0] as usize].name, if r[0] > 0.5 { "g" } else { "낱" }, if q[3] > 0.5 { format!("(aux {})", e.db.mats.get(q[3] as usize).map(|m| m.name.clone()).unwrap_or_default()) } else { String::new() }, (r[1] as i32) & !(524288 | 4));
                let sp = cells_to_ms((p[2] * p[2] + p[3] * p[3]).sqrt()); let t = h.entry(k).or_insert((0, 1e9, -1e9, 0.0)); t.0 += 1; t.1 = t.1.min(q[1]); t.2 = t.2.max(q[1]); t.3 = t.3.max(sp); }
            let mut v: Vec<_> = h.into_iter().collect(); v.sort_by(|a, b| b.1 .0.cmp(&a.1 .0));
            let tt = e.totals(); println!("  전체 f{f}: 운동 에너지 {:.0} J · 열 {:.0} J", tt.ke_j, tt.heat_j);
            let mut tot: std::collections::BTreeMap<String, usize> = Default::default(); for (k, t) in &v { *tot.entry(k.split('/').next().unwrap_or("").to_string()).or_insert(0) += t.0; }
            println!("  상자 재질 합 f{f}: {:?}", tot);
            println!("  상자 f{f}: {}", v.iter().take(10).map(|(k, t)| format!("{k} {}개 {:.0}~{:.0}°C 최고 {:.0} m/s", t.0, t.1, t.2, t.3)).collect::<Vec<_>>().join(" · "));
        } }
        // BS_BODY=1: 10프레임마다 인체 조직 입자가 10개 넘는 덩어리(개수·평균 높이·위아래 끝)를 찍는다 (잘린 인형이 나뉘는지)
        if std::env::var("BS_BODY").is_ok() && f % 10 == 0 {
            let mut gm: std::collections::BTreeMap<i64, (usize, f32, f32, f32)> = Default::default();
            for i in 0..e.rb.n { let q = e.rb.data[i * 8 + 1]; if q[0] < 0.5 || !e.is_bio(q[0] as usize) { continue; } let g = e.rb.data[i * 8 + 2][0]; if g < 0.5 { continue; } let y = e.rb.data[i * 8][1]; let t = gm.entry(g.round() as i64).or_insert((0, 0.0, 1e9, -1e9)); t.0 += 1; t.1 += y; t.2 = t.2.min(y); t.3 = t.3.max(y); }
            let v: Vec<String> = gm.iter().filter(|(_, t)| t.0 >= 10).map(|(g, t)| format!("g{g} {}개 y{:.0}({:.0}~{:.0})", t.0, t.1 / t.0 as f32, t.2, t.3)).collect();
            println!("  인체 f{f}: {}", v.join(" · "));
        }
        // 탄 = 쏜 덩어리이거나, 탄 재질이면서 선반(x<60) 밖에 있는 입자 (덩어리에서 풀려도 탄으로 센다)
        shot = (0..e.rb.n).map(|i| { let q = e.rb.data[i * 8 + 1]; q[0] > 0.5 && ((e.rb.data[i * 8 + 2][0] - g).abs() < 0.5 || (smat.contains(&(q[0] as usize)) && e.rb.data[i * 8][0] > 60.0)) }).collect();
        // 탄 덩어리 평균 속도(발사 방향 성분)와 거꾸로 빠른 입자
        let (mut sm, mut sv, mut sx) = (0.0f64, 0.0f64, 0.0f64);
        let (mut ns, mut no) = (0, 0);
        let (mut ms_, mut mo) = (0.0f32, 0.0f32); let (mut ats, mut ato) = (String::new(), String::new());
        for i in 0..e.rb.n {
            let q = e.rb.data[i * 8 + 1]; let m = q[0] as usize; if m == 0 || m == wall { continue; }
            if e.db.mats[m].kind != K_SOLID && e.db.mats[m].kind != 2 { continue; }
            let p = e.rb.data[i * 8]; let a = p[2] * dir[0] + p[3] * dir[1];
            if shot[i] { let mm = e.db.table_mass(m) as f64; sm += mm; sv += mm * a as f64; sx += mm * (p[0] * dir[0] + p[1] * dir[1]) as f64; }
            if a < -th {
                let r = e.rb.data[i * 8 + 2];
                let d = format!("#{i} {} ({:.0},{:.0}) v({:.0},{:.0}) m/s g{:.0} fl{}", e.db.mats[m].name, p[0], p[1], cells_to_ms(p[2]), cells_to_ms(p[3]), r[0], r[1] as i32);
                if shot[i] { ns += 1; if -a > ms_ { ms_ = -a; ats = d; } } else { no += 1; if -a > mo { mo = -a; ato = d; } }
            }
        }
        if jump {
            let cur: Vec<[f32; 8]> = (0..e.rb.n).map(|i| { let p = e.rb.data[i * 8]; let q = e.rb.data[i * 8 + 1]; let r = e.rb.data[i * 8 + 2]; [p[0], p[1], p[2], p[3], q[0], q[1], r[0], r[1]] }).collect();
            if prev.len() == cur.len() {
                let sp = |a: &[f32; 8]| cells_to_ms((a[2] * a[2] + a[3] * a[3]).sqrt());
                let mut ev: Vec<(f32, usize)> = (0..cur.len()).filter(|&i| cur[i][4] > 0.5 && e.db.mats[cur[i][4] as usize].kind == K_SOLID && if rev { let a0 = cells_to_ms(prev[i][2] * dir[0] + prev[i][3] * dir[1]); let a1 = cells_to_ms(cur[i][2] * dir[0] + cur[i][3] * dir[1]); a0 > 100.0 && a1 < -50.0 } else { sp(&prev[i]) < 20.0 && sp(&cur[i]) > 100.0 }).map(|i| (sp(&cur[i]), i)).collect();
                ev.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
                if !ev.is_empty() { println!("    튐 f{f}: {}개", ev.len()); }
                let fmt = |a: &[f32; 8], i: usize| format!("#{i} {} ({:.1},{:.1}) v({:.0},{:.0}) T{:.0} g{:.0} fl{}", e.db.mats[a[4] as usize].name, a[0], a[1], cells_to_ms(a[2]), cells_to_ms(a[3]), a[5], a[6], a[7] as i32);
                for &(_, i) in ev.iter().take(3) {
                    println!("      {} ← 앞 {}", fmt(&cur[i], i), fmt(&prev[i], i));
                    for (lab, arr, c) in [("앞 이웃", &prev, prev[i]), ("지금 이웃", &cur, cur[i])] {
                        let mut nb: Vec<(f32, usize)> = (0..arr.len()).filter(|&j| j != i && arr[j][4] > 0.5).map(|j| (((arr[j][0] - c[0]).powi(2) + (arr[j][1] - c[1]).powi(2)).sqrt(), j)).filter(|x| x.0 < 2.5).collect();
                        nb.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
                        let t: Vec<String> = nb.iter().take(8).map(|&(d, j)| format!("{} d{:.1}", fmt(&arr[j], j), d)).collect();
                        println!("        {lab}: {}", t.join(" · "));
                    }
                    // 이 입자 덩어리와 이웃 덩어리의 평균 속도 앞/지금
                    let mut gs: Vec<f32> = vec![prev[i][6], cur[i][6]]; gs.retain(|&g| g > 0.5); gs.dedup();
                    for g in gs { let avg = |arr: &Vec<[f32; 8]>| { let (mut n, mut vx, mut vy) = (0, 0.0f32, 0.0f32); for a in arr.iter() { if (a[6] - g).abs() < 0.5 && a[4] > 0.5 { n += 1; vx += a[2]; vy += a[3]; } } (n, cells_to_ms(vx / n.max(1) as f32), cells_to_ms(vy / n.max(1) as f32)) }; let (a, b) = (avg(&prev), avg(&cur)); println!("        덩어리 {g}: 앞 {}개 v({:.0},{:.0}) → 지금 {}개 v({:.0},{:.0})", a.0, a.1, a.2, b.0, b.1, b.2); }
                }
            }
            prev = cur;
        }
        if std::env::var("BS_TAIL").is_ok() {
            // 탄 꼬리(발사 방향으로 가장 뒤) 세 입자: 속도·덩어리·깃발
            let mut v: Vec<usize> = (0..e.rb.n).filter(|&i| shot[i]).collect();
            v.sort_by(|&a, &b| { let (pa, pb) = (e.rb.data[a * 8], e.rb.data[b * 8]); (pa[0] * dir[0] + pa[1] * dir[1]).partial_cmp(&(pb[0] * dir[0] + pb[1] * dir[1])).unwrap() });
            let t: Vec<String> = v.iter().take(4).map(|&i| { let p = e.rb.data[i * 8]; let r = e.rb.data[i * 8 + 2]; format!("#{i} ({:.1},{:.1}) v({:.0},{:.0}) g{:.0} fl{}", p[0], p[1], cells_to_ms(p[2]), cells_to_ms(p[3]), r[0], r[1] as i32) }).collect();
            println!("    꼬리 f{f}: {}", t.join(" · "));
            if let Some(ids) = envf("BS_IDS") { let t: Vec<String> = ids.iter().map(|&k| { let i = k as usize; let p = e.rb.data[i * 8]; let q = e.rb.data[i * 8 + 1]; let r = e.rb.data[i * 8 + 2]; format!("#{i} {} ({:.2},{:.2}) v({:.0},{:.0}) T{:.0} g{:.0} fl{}", e.db.mats[q[0] as usize].name, p[0], p[1], cells_to_ms(p[2]), cells_to_ms(p[3]), q[1], r[0], r[1] as i32) }).collect(); println!("    추적 f{f}: {}", t.join(" · ")); }
        }
        if let Some(gg) = envf("BS_GRP") { for &gq in &gg { let mut n = 0; let (mut vx, mut vy, mut mn, mut mx) = (0.0f32, 0.0f32, 1e9f32, -1e9f32); let mut lst = String::new();
            for i in 0..e.rb.n { if e.rb.data[i * 8 + 1][0] < 0.5 || (e.rb.data[i * 8 + 2][0] - gq).abs() > 0.5 { continue; } let p = e.rb.data[i * 8]; n += 1; vx += p[2]; vy += p[3]; mn = mn.min(p[2]); mx = mx.max(p[2]); if n <= 40 { lst += &format!(" {:.0}", cells_to_ms(p[2])); } }
            let k = n.max(1) as f32; println!("    덩어리 {gq} f{f}: {n}개 평균 v({:.0},{:.0}) vx {:.0}~{:.0} |{lst}", cells_to_ms(vx / k), cells_to_ms(vy / k), cells_to_ms(mn), cells_to_ms(mx)); } }
        let sva = if sm > 0.0 { cells_to_ms((sv / sm) as f32) } else { 0.0 };
        if ns + no > 0 && first_rev.is_none() { first_rev = Some(f); }
        if ex_at.is_none() { let n = exc(e); if n < ex0 { ex_at = Some(f); println!("  폭발 f{f}: 폭발물 입자 {ex0}→{n} (이 프레임부터 튄 것은 '폭발 뒤'로 따로 셈)"); } }
        if ex_at.is_none() { pre_s = pre_s.max(ms_); pre_o = pre_o.max(mo); }
        if ms_ > best_s { best_s = ms_; best_s_at = format!("f{f} {ats}"); }
        if mo > best_o { best_o = mo; best_o_at = format!("f{f} {ato}"); }
        if f <= 3 || f % 10 == 0 || ns > 0 || (no > 0 && f % 5 == 0) {
            // BS_HOT=1: 300°C 넘는 고체(종류 1) 입자를 재질·덩어리·깃발·x 구간별로 (금속 위 빛점 정체 찾기)
            if std::env::var("BS_HOT").is_ok() { let mut hm: std::collections::BTreeMap<String, (usize, f32)> = Default::default(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 || q[1] < 300.0 { continue; } let m = q[0] as usize; if e.db.mats[m].kind != 1 { continue; } let r = e.rb.data[s * 8 + 2]; let p = e.rb.data[s * 8]; let k = format!("{} g{:.0} fl{} x{}", e.db.mats[m].name, r[0], r[1] as i32 & 0xFFFF, (p[0] / 40.0).floor() * 40.0); let en = hm.entry(k).or_default(); en.0 += 1; en.1 = en.1.max(q[1]); } println!("  뜨거운 고체 f{f}: {:?}", hm); }
            // BS_ELEC=1: 전류 흐르는 입자 수(재질별), 플라스마(원래 재질·온도), 테슬라 불꽃 누계 (성형 작약이 전기처럼 보이던 신고 시험)
            if std::env::var("BS_ELEC").is_ok() { let mut ne = 0; let mut nm: std::collections::BTreeMap<String, usize> = Default::default(); let mut pz: std::collections::BTreeMap<String, usize> = Default::default(); let mut pl = 0; let pm = e.db.id("PLASMA"); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } if q[0] as usize == pm { pl += 1; let a = q[3].round() as usize; let n = if a > 0 && a < e.db.mats.len() { e.db.mats[a].name.clone() } else { "공기".into() }; *pz.entry(format!("{n} {:.0}°C", (q[1] / 1000.0).round() * 1000.0)).or_default() += 1; } if e.rb.data[s * 8 + 2][2] > 0.5 { ne += 1; *nm.entry(e.db.mats[q[0] as usize].name.clone()).or_default() += 1; } } println!("  전기 f{f}: 전류 입자 {ne} {:?} · 플라스마 {pl} {:?} · 테슬라 불꽃 누계 {}", nm, pz, e.fx.arcs); }
            println!("  f{f} 세부 {subs} 탄 평균 {sva:.0} m/s 위치 {:.0} · 거꾸로 50+ 탄 {ns}개(최고 {:.0}) 나머지 {no}개(최고 {:.0}) {}", if sm > 0.0 { sx / sm } else { 0.0 }, cells_to_ms(ms_), cells_to_ms(mo), if ns > 0 { ats.clone() } else { ato.clone() });
        }
        if let Some(d) = &png { if f % 2 == 0 { let _ = std::fs::create_dir_all(d); crate::capture::save_png(e, &std::path::Path::new(d).join(format!("f{f:04}.png")), f as f32 / 60.0); } }
    }
    println!("폭발 전: 탄 거꾸로 최고 {:.0} m/s · 나머지 최고 {:.0} m/s · 폭발 {}", cells_to_ms(pre_s), cells_to_ms(pre_o), ex_at.map(|f| format!("f{f}")).unwrap_or("없음".into()));
    println!("결과: 탄 거꾸로 최고 {:.0} m/s {} | 나머지 최고 {:.0} m/s {} | 처음 f{:?} · 프레임 {f} 세부 {subs}", cells_to_ms(best_s), best_s_at, cells_to_ms(best_o), best_o_at, first_rev);
}

/// 낱개 입자 하나를 화면 끝(또는 BS_EW=x에 그린 고정 WALL)으로 쏘아 되튀는 속도를 잰다: PROBE_SCENE=bounce:edge BS_MATS=STEEL,TUNG,SKIN BS_VS=100,300,1000
fn edge(e: &mut Engine) {
    let mats: Vec<String> = std::env::var("BS_MATS").unwrap_or("STEEL,TUNG,SKIN,BONE,LEAD".into()).split(',').map(|x| x.to_string()).collect();
    let vs = envf("BS_VS").unwrap_or(vec![100.0, 300.0, 1000.0]);
    let ew = envf("BS_EW").map(|v| v[0] as i32);
    let mut tc = crate::snapshot::TimeCtl::default(); tc.set(envf("BS_TIME").map(|v| v[0]).unwrap_or(100.0));
    let base = e.sub_steps.max(1);
    let wall = e.db.id(&std::env::var("BS_EWM").unwrap_or("WALL".into()));
    if let Some(x0) = ew { for y in 0..e.h as i32 { for x in x0..x0 + 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt { flags: crate::engine::F_PIN, ..Default::default() }); } } }
    let xr = ew.map(|x| x as f32).unwrap_or(e.w as f32);
    let mut rows = Vec::new();
    for (k, m) in mats.iter().enumerate() { for (j, v) in vs.iter().enumerate() {
        // 'VAPOR:TUNG:6000' = 텅스텐 금속 증기를 6000°C로 (증기·용융은 aux에 원래 재질)
        let y = 10.0 + (k * vs.len() + j) as f32 * 8.0; let parts: Vec<&str> = m.split(':').collect(); let t = e.db.id(parts[0]);
        let aux = parts.get(1).map(|b| e.db.id(b) as f32); let temp = parts.get(2).and_then(|x| x.parse::<f32>().ok());
        e.spawn(xr - 30.5, y + 0.5, t, SpawnOpt { vx: ms_to_cells(*v), aux, temp, ..Default::default() }); rows.push((m.clone(), *v, y));
    } }
    e.frame(false, false); e.read_sync();
    // 쏜 입자 번호 (첫 프레임 뒤 자리로 찾음): 줄 띠로 고르면 중력에 떨어진 다른 줄 입자가 섞였다
    let ids: Vec<usize> = rows.iter().map(|row| { let mut b = (usize::MAX, f32::MAX); for i in 0..e.rb.n { let q = e.rb.data[i * 8 + 1]; if q[0] < 0.5 || q[0] as usize == wall { continue; } let p = e.rb.data[i * 8]; let d = (p[1] - row.2 - 0.5).abs() + (p[0] - (xr - 30.0)).abs() * 0.01; if d < b.1 { b = (i, d); } } b.0 }).collect();
    println!("  쏜 입자 번호 {:?} (재질 수 {}, 186={:?})", ids, e.db.mats.len(), e.db.mats.get(186).map(|m| (m.name.clone(), m.kind)));
    let mut worst: Vec<f32> = vec![0.0; rows.len()]; let mut fin: Vec<String> = vec![String::new(); rows.len()];
    for fr in 0..60 { let (n, dt) = tc.steps(base, true); if n == 0 { continue; }
        if let Some(tf) = envf("BS_TF") { e.trace_on = e.trace.is_some() && (fr + 1) as f32 >= tf[0] && (fr + 1) as f32 <= *tf.get(1).unwrap_or(&tf[0]); }
        tc.run(e, n, dt); e.read_sync();
        if !e.trace_out.is_empty() { println!("  trace 시험 프레임 f{}:", fr + 1); for l in e.trace_out.drain(..) { if l.contains("개 (") || ["장갑뒤", "물리뒤", "맞춤뒤", "끝"].iter().any(|k| l.contains(k)) { println!("{l}"); } } }
        for (r, &i) in ids.iter().enumerate() { if i >= e.rb.n { continue; } let q = e.rb.data[i * 8 + 1]; let p = e.rb.data[i * 8];
            { { worst[r] = worst[r].max(-cells_to_ms(p[2])); fin[r] = format!("{} T{:.0} x{:.1} vx{:.0}", e.db.mats[(q[0] as usize).min(e.db.mats.len() - 1)].name, q[1], p[0], cells_to_ms(p[2])); } } } }
    for (r, row) in rows.iter().enumerate() { println!("  {} {} m/s → 되튐 최고 {:.0} m/s (e={:.2}) · 끝 {}", row.0, row.1, worst[r], worst[r] / row.1, fin[r]); }
}

/// PROBE_SCENE=bounce:vblob: 공중에 금속 증기 덩이(VB_N×VB_N칸, VB_MAT 기본 STEEL, VB_T °C 기본 4000)를 두고 퍼짐(평균 반지름)·속도·온도·재질을 찍는다.
/// BS_TIME=재생 속도 %(기본 1), VB_FR 프레임(기본 40). 금속 증기가 실제처럼 부풀어 퍼지는지 (1 cm³ 강철 증기는 1기압 4000 K에서 ~46 L)
fn vblob(e: &mut Engine) {
    let n = std::env::var("VB_N").ok().and_then(|v| v.parse::<i32>().ok()).unwrap_or(7);
    let m = e.db.id(&std::env::var("VB_MAT").unwrap_or("STEEL".into())); let vap = e.db.id("VAPOR");
    let t = std::env::var("VB_T").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(4000.0);
    let (cx, cy) = (e.w as f32 * 0.5, e.h as f32 * 0.5);
    for y in 0..n { for x in 0..n { e.spawn(cx + (x - n / 2) as f32 + 0.5, cy + (y - n / 2) as f32 + 0.5, vap, SpawnOpt { aux: Some(m as f32), temp: Some(t), ..Default::default() }); } }
    let mut tc = crate::snapshot::TimeCtl::default(); tc.set(envf("BS_TIME").map(|v| v[0]).unwrap_or(1.0));
    let base = e.sub_steps.max(1); let fr = std::env::var("VB_FR").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(40);
    let png = std::env::var("BS_PNG").ok(); let mut f = 0; let mut simt = 0.0f64;
    while f < fr { let (k, dt) = tc.steps(base, true); if k == 0 { continue; } tc.run(e, k, dt); f += 1; simt += (k as f64) * dt as f64 * crate::engine::sub_s(e.db.sub) as f64; e.read_sync();
        if let Some(d) = &png { let _ = std::fs::create_dir_all(d); crate::capture::save_png(e, std::path::Path::new(&format!("{d}/f{f:04}.png")), simt as f32); }
        if f % 5 != 0 && f != 1 { continue; }
        let (mut c, mut sx, mut sy, mut tsum, mut vmax) = (0usize, 0.0f32, 0.0f32, 0.0f32, 0.0f32); let mut mats: std::collections::BTreeMap<String, usize> = Default::default(); let mut pts = Vec::new();
        for i in 0..e.rb.n { let q = e.rb.data[i * 8 + 1]; if q[0] < 0.5 { continue; } let qm = q[0] as usize; let base_m = if qm == vap || qm == e.db.id("MOLTEN") || qm == e.db.id("PLASMA") { q[3] as usize } else { qm }; if base_m != m && qm != m { continue; }
            let p = e.rb.data[i * 8]; c += 1; sx += p[0]; sy += p[1]; tsum += q[1]; vmax = vmax.max(cells_to_ms((p[2] * p[2] + p[3] * p[3]).sqrt())); pts.push((p[0], p[1])); *mats.entry(e.db.mats[qm].name.clone()).or_insert(0) += 1; }
        let (mx, my) = (sx / c.max(1) as f32, sy / c.max(1) as f32); let r = (pts.iter().map(|(x, y)| (x - mx).powi(2) + (y - my).powi(2)).sum::<f32>() / c.max(1) as f32).sqrt();
        println!("  vblob f{f} t={:.2} ms: {c}개 평균 반지름 {r:.1}칸 · 평균 {:.0}°C · 최고 {vmax:.0} m/s · {:?}", simt * 1e3, tsum / c.max(1) as f32, mats);
    }
}
