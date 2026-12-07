// 포신과 화약으로 포탄 쏘기 시험 (헤드리스)
//
// PROBE=1 PROBE_SCENE=cannon ./shardlab
//   한쪽(왼쪽)이 막힌 강철 포신(고정), 그 안 뒤쪽에 화약, 그 앞에 포신 안지름에 맞는 강철 포탄(덩어리 하나).
//   뒤 끝 화약에 불을 붙이고 프레임마다 포탄 속도(m/s)·위치, 남은 화약, 포탄 앞으로 샌 가스, 포신 손상을 찍는다.
//   CANNON_BORE 안지름 칸(6), CANNON_WALL 벽 두께 칸(4), CANNON_LEN 포신 길이 칸(140), CANNON_POW 화약 길이 칸(12),
//   CANNON_SHOT 포탄 길이 칸(8), CANNON_GAP 포탄과 벽 사이 틈 칸(0), CANNON_EX 화약 재질(GUNPOW), CANNON_BALL 포탄 재질(STEEL),
//   CANNON_PIN=0 포신 고정 안 함, PROBE_NF 프레임 수(40), PROBE_DT 슬로모션(1 = 실시간)
use crate::engine::{cells_to_ms, SpawnOpt, F_BROKEN, F_PIN, CELL_M, FRAME_S};

fn env(k: &str, d: f32) -> f32 { std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d) }

pub struct Cannon { pub x0: i32, pub yc: i32, pub bore: i32, pub len: i32, pub pow: i32, pub shot: i32, pub barrel: f32, pub ball: f32 }

/// 포신·화약·포탄을 그린다. 포신 왼쪽 끝(막힌 쪽) 안쪽이 x0, 축 높이 yc
#[allow(clippy::too_many_arguments)]
pub fn build(e: &mut crate::engine::Engine, x0: i32, yc: i32, bore: i32, wall: i32, len: i32, pow: i32, shot: i32, gap: i32, ex: &str, ball: &str, pin: bool) -> Cannon {
    let st = e.db.id(&std::env::var("CANNON_BAR").unwrap_or("STEEL".into())); let exm = e.db.id(ex); let bm = e.db.id(ball);
    let (y0, y1) = (yc - bore / 2, yc - bore / 2 + bore); // 구멍 [y0, y1)
    let gb = e.new_group();
    let fl = if pin { F_PIN } else { 0 };
    // 포신: 위·아래 벽과 뒤 막음(약실 뒤 두께 = 벽 두께)
    for x in x0 - wall..x0 + len { for y in y0 - wall..y1 + wall {
        let inside = x >= x0 && y >= y0 && y < y1; if inside { continue; }
        // 안쪽 면 틈 CANNON_CLR칸: 포탄이 벽 입자 줄에 닿아 긁히지 않게 벽 줄만 바깥으로 조금 민다 (같은 화소에 남아 가스는 못 샌다)
        let clr = env("CANNON_CLR", 0.0); let dy = if x >= x0 { if y < y0 { -clr } else if y >= y1 { clr } else { 0.0 } } else { 0.0 };
        e.spawn(x as f32 + 0.5, y as f32 + 0.5 + dy, st, SpawnOpt { group: gb, flags: fl, ..Default::default() });
        // 매끈한 안쪽 면 (CANNON_SMOOTH=1): 안쪽 줄에 반 칸 사이 입자를 더 넣어 면의 울퉁불퉁함을 줄인다 (구슬 줄 위를 미끄러질 때 걸리는 턱이 1/4로)
        if env("CANNON_SMOOTH", 0.0) > 0.5 && x >= x0 && x + 1 < x0 + len && (y == y0 - 1 || y == y1) {
            e.spawn(x as f32 + 1.0, y as f32 + 0.5 + dy, st, SpawnOpt { group: gb, flags: fl, ..Default::default() });
        }
    } }
    // 화약 (뒤 끝 한 줄은 점화용으로 비워 둔다)
    for x in x0 + 1..x0 + 1 + pow { for y in y0..y1 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, exm, SpawnOpt::default()); } }
    // 포탄
    let gs = e.new_group();
    let v0 = crate::engine::ms_to_cells(env("CANNON_V0", 0.0), e.db.sub);
    for x in x0 + 1 + pow..x0 + 1 + pow + shot { for y in y0 + gap..y1 - gap { e.spawn(x as f32 + 0.5, y as f32 + 0.5, bm, SpawnOpt { group: gs, vx: v0, ..Default::default() }); } }
    Cannon { x0, yc, bore, len, pow, shot, barrel: gb, ball: gs }
}

/// 뒤 끝에 불씨(뜨거운 화약 한 줄)
pub fn ignite(e: &mut crate::engine::Engine, c: &Cannon, ex: &str) {
    let exm = e.db.id(ex);
    let y0 = c.yc - c.bore / 2;
    for y in y0..y0 + c.bore { e.spawn(c.x0 as f32 + 0.5, y as f32 + 0.5, exm, SpawnOpt { temp: Some(3000.0), ..Default::default() }); }
}

pub fn probe(e: &mut crate::engine::Engine) {
    e.reset();
    let bore = env("CANNON_BORE", 6.0) as i32; let wall = env("CANNON_WALL", 4.0) as i32; let len = env("CANNON_LEN", 140.0) as i32;
    let pow = env("CANNON_POW", 12.0) as i32; let shot = env("CANNON_SHOT", 8.0) as i32; let gap = env("CANNON_GAP", 0.0) as i32;
    let ex = std::env::var("CANNON_EX").unwrap_or("GUNPOW".into()); let ball = std::env::var("CANNON_BALL").unwrap_or("STEEL".into());
    let pin = env("CANNON_PIN", 1.0) > 0.5;
    if std::env::var("ARMOR_OFF").is_ok() { e.armor.k.on = false; }
    e.armor.k.vmin_kms = env("CANNON_VMIN", e.armor.k.vmin_kms);   // 관통 모델이 켜지는 속도 km/s (시험용)
    let scene = std::env::var("CANNON_SCENE").is_ok();   // 기본 장면 '화약 대포'를 그대로 불러 점화 구멍에 불을 붙인다
    let (x0, yc) = if scene { (40, 180) } else { (40, e.h as i32 / 2) };
    let c = if scene {
        let skey = std::env::var("CANNON_SCENE").ok().filter(|v| v == "cannon2").unwrap_or("cannon".into()); let mut sk = crate::scenes::build(&e.db, &skey).expect("장면");
        // 과녁(나무 330칸~, 콘크리트 420칸~)은 빼고 잰다: 실시간에는 포탄이 첫 프레임 안에 과녁까지 가서, 프레임 끝에 재는 포구 속도가 과녁을 맞은 뒤 속도였다. CANNON_TGT=1이면 과녁 그대로
        if std::env::var("CANNON_TGT").is_err() { sk.clear_right(300); }
        crate::scenes::commit(e, &sk);
        e.frame(false, false); e.read_sync();
        let gat = |e: &crate::engine::Engine, x: f32, y: f32| { (0..e.rb.n).find(|&s| { let p = e.rb.data[s * 8]; (p[0] - x).abs() < 0.3 && (p[1] - y).abs() < 0.3 && e.rb.data[s * 8 + 1][0] as usize == e.db.id("STEEL") }).map(|s| e.rb.data[s * 8 + 2][0]).unwrap_or(-1.0) };
        let barrel = gat(e, x0 as f32 + 50.5, (yc - 3 - 2) as f32 + 0.5); let ball = gat(e, x0 as f32 + 16.5, yc as f32 + 0.5);
        println!("장면 화약 대포: 포신 덩어리 {barrel}, 포탄 덩어리 {ball}");
        Cannon { x0, yc, bore: 6, len: 140, pow: 12, shot: 8, barrel, ball }
    } else { build(e, x0, yc, bore, wall, len, pow, shot, gap, &ex, &ball, pin) };
    let (exm, bm, st) = (e.db.id(&ex), e.db.id(&ball), e.db.id("STEEL"));
    let m_ex = e.db.table_mass(exm); let m_b = e.db.table_mass(bm);
    let nex0 = (pow * bore) as f32; let nb0 = (shot * (bore - 2 * gap)) as f32;
    println!("포신: 안지름 {:.1} cm, 벽 {:.1} cm, 길이 {:.2} m | 화약 {} {:.0} g ({} 입자) | 포탄 {} {:.0} g | 화약/포탄 질량비 {:.2}",
        bore as f32 * CELL_M * 100.0, wall as f32 * CELL_M * 100.0, len as f32 * CELL_M, ex, nex0 * m_ex, nex0, ball, nb0 * m_b, nex0 * m_ex / (nb0 * m_b));
    e.frame(false, false);
    e.dt = env("PROBE_DT", 1.0);
    for _ in 0..env("PROBE_SETTLE", 2.0) as i32 { e.frame(true, false); }
    if std::env::var("CANNON_CELL").is_ok() {
        // 전기로: 포신 뒤 바깥 벽에 전지를 붙인다 (강철 포신이 전기를 화약까지 전한다)
        let cell = e.db.id("CELL"); e.spawn((x0 - wall) as f32 - 0.5, yc as f32 + 0.5, cell, SpawnOpt { flags: F_PIN, ..Default::default() });
    } else if scene {
        // 점화 도구처럼: 점화 구멍 맨 위 화약 바로 위에 뜨거운 화약 한 알
        let exm = e.db.id(&ex); e.spawn(x0 as f32 + 3.5, (yc - 3 - wall) as f32 - 0.5, exm, SpawnOpt { temp: Some(3000.0), ..Default::default() });
    } else { ignite(e, &c, &ex); }
    let nf = env("PROBE_NF", 40.0) as i32;
    let t0 = std::time::Instant::now();
    let muzzle = (x0 + len) as f32;
    let mut vmax = 0.0f32; let mut out_at = None; let mut v_out = 0.0f32; let (mut last_vx, mut last_x) = (0.0f32, 0.0f32);
    let (sub, rb_pos) = (e.db.sub, 0);
    let _ = rb_pos;
    for f in 0..nf {
        e.frame(true, false);
        e.read_sync();
        // PROBE_PNG=폴더: 프레임마다 실제 그린 화면 (포구 불꽃·연기·반동 눈으로 보기)
        if let Ok(dir) = std::env::var("PROBE_PNG") { let _ = std::fs::create_dir_all(&dir); crate::capture::save_png(e, &std::path::Path::new(&dir).join(format!("f{f:03}.png")), f as f32 / 60.0); }
        let (mut n_ex, mut n_b, mut bx, mut bvx, mut bvy, mut bfront, mut bback) = (0, 0, 0.0f32, 0.0f32, 0.0f32, -1e9f32, 1e9f32);
        let (mut n_brk, mut n_moved, mut n_bar, mut leak, mut gas_in, mut b_brk, mut b_grp) = (0, 0, 0, 0, 0, 0, 0);
        let mut bar_vx = 0.0f32; let mut bar_px = 0.0f64;   // 포신 덩어리 평균 속도·운동량 (고정 안 한 포신의 반동)
        let mut tmax_bar = -300.0f32; let (mut tb_max, mut tb_sum) = (-300.0f32, 0.0f32); let mut tbar_sum = 0.0f32; let mut gas_v = 0.0f32; let pgm = e.db.ids.get("PGAS").copied().unwrap_or(usize::MAX); let (mut npg, mut pmax, mut tg_sum, mut unb, mut vsum) = (0, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let mut px_gas = 0.0f64; let mut px_b = 0.0f64; let (mut nrt, mut vgas, mut nhot) = (0.0f64, 0.0f64, 0); let bx_prev = if last_x > 0.0 { last_x } else { 1e9 };
        for s in 0..e.rb.n {
            let p = e.rb.data[s * 8]; let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2];
            let m = q[0] as usize; if m == 0 { continue; }
            let fl = r[1] as i32;
            if m == exm { n_ex += 1; }
            if m == pgm { let l0 = e.rb.data[s * 8 + 5]; npg += 1; pmax = pmax.max(l0[3]); if p[0] < bx_prev { nrt += l0[0] as f64 * 8.314 * (q[1] as f64 + 273.15); vgas += l0[1] as f64; if l0[3] > 3000.0 { nhot += 1; } } tg_sum += q[1]; unb += l0[2]; vsum += l0[1]; }
            // 포탄: 덩어리 입자, 그리고 맞닿아 소성으로 덩어리에서 풀렸어도 포탄 재질로 같이 날아가는 입자 (지난 프레임 포탄 속도의 절반 넘게, 포탄 근처)
            let rides = m == bm && (r[0] - c.barrel).abs() >= 0.5 && fl & F_PIN == 0 && last_vx > 1.0 && p[2] > 0.5 * last_vx && p[0] > last_x - shot as f32;
            if (r[0] - c.ball).abs() < 0.5 || (m == bm && m != st) || rides {
                n_b += 1; bx += p[0]; bvx += p[2]; bvy += p[3]; bfront = bfront.max(p[0]); bback = bback.min(p[0]);
                if fl & F_BROKEN != 0 { b_brk += 1; }
                tb_max = tb_max.max(q[1]); tb_sum += q[1];
                px_b += (e.db.table_mass(m) * p[2]) as f64;
                continue;
            }
            if (r[0] - c.barrel).abs() < 0.5 { n_bar += 1; bar_vx += p[2]; bar_px += (e.db.table_mass(m) * p[2]) as f64; if fl & F_BROKEN != 0 { n_brk += 1; } if fl & F_PIN == 0 && pin { n_moved += 1; } tmax_bar = tmax_bar.max(q[1]); tbar_sum += q[1]; continue; }
            if m == st && fl & F_BROKEN != 0 { n_brk += 1; continue; }
            if m == st && fl & F_PIN == 0 && pin { n_moved += 1; continue; }   // 덩어리에서 떨어진 강철 (뜯긴 포신 벽, 처진 포탄 조각)
            let kind = e.db.mats[m].kind;
            if kind >= 4 || m != exm && kind != 1 {
                // 기체(불·연기·생성 가스)
                if p[0] > x0 as f32 && p[0] < muzzle && (p[1] - yc as f32).abs() < bore as f32 * 0.5 + 1.0 { gas_in += 1; gas_v = gas_v.max(p[2]); }
                px_gas += (e.db.table_mass(m) * p[2]) as f64;
                if bfront > -1e8 && p[0] > bfront + 0.5 && p[0] < muzzle { leak += 1; }
            }
            if m != exm && kind == 1 { b_grp += 1; }
        }
        let nb = n_b.max(1) as f32;
        if std::env::var("CANNON_LOST").is_ok() {
            // 포신·포탄 덩어리에서 떨어져 나온 입자: 자리, 속도, 덩어리, 깃발
            for s in 0..e.rb.n { let p = e.rb.data[s * 8]; let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; let m = q[0] as usize;
                if m == 0 || e.db.mats[m].kind != 1 || (r[0] - c.ball).abs() < 0.5 || (r[0] - c.barrel).abs() < 0.5 { continue; }
                println!("     떨어짐 {} ({:.1},{:.1}) v ({:.0},{:.0}) m/s grp {:.0} fl {}", e.db.mats[m].name, p[0], p[1], cells_to_ms(p[2], sub), cells_to_ms(p[3], sub), r[0], r[1] as i32); }
        }
        if std::env::var("CANNON_SMOKE").is_ok() {
            // 화약 연기(F_PSMOKE 262144): 수, 최고 온도, 최고 '빛 노출' 값(Q.z)
            let sm = e.db.ids.get("SMOKE").copied().unwrap_or(usize::MAX); let (mut n, mut tm, mut zm, mut tg) = (0, -300.0f32, -300.0f32, -300.0f32);
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2];
                if q[0] as usize == pgm { tg = tg.max(q[1]); }
                if q[0] as usize == sm && (r[1] as i32) & 262144 != 0 { n += 1; tm = tm.max(q[1]); zm = zm.max(q[2]); } }
            println!("     화약 연기 {n}개 최고 {tm:.0}°C 노출 {zm:.0} | 가스 최고 {tg:.0}°C");
        }
        if std::env::var("CANNON_GRP").is_ok() {
            // 강철 덩어리별 (입자 수, x·y 범위, 고정 수) — 포신 수가 줄면 금 간 건지 덩어리 번호만 나뉜 건지 본다
            let mut g: std::collections::BTreeMap<i64, (u32, f32, f32, f32, f32, u32)> = Default::default();
            for s in 0..e.rb.n { let p = e.rb.data[s * 8]; let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; if q[0] as usize != st { continue; }
                let en = g.entry(r[0] as i64).or_insert((0, 1e9, -1e9, 1e9, -1e9, 0)); en.0 += 1; en.1 = en.1.min(p[0]); en.2 = en.2.max(p[0]); en.3 = en.3.min(p[1]); en.4 = en.4.max(p[1]); if (r[1] as i32) & F_PIN != 0 { en.5 += 1; } }
            for (k, v) in g.iter().filter(|v| v.1.0 > 3) { println!("     강철 덩어리 {k}: {}개 x {:.0}~{:.0} y {:.0}~{:.0} 고정 {}", v.0, v.1, v.2, v.3, v.4, v.5); }
        }
        if std::env::var("CANNON_SHELLDUMP").is_ok() {
            // 포탄 덩어리 입자: 자리 범위, 평균 온도, 깃발 합, 재질, 고정 수, 둘레(1.5칸) 다른 입자 재질
            let (mut x0_, mut x1_, mut y0_, mut y1_, mut ts, mut n, mut fo, mut npin) = (1e9f32, -1e9f32, 1e9f32, -1e9f32, 0.0f32, 0, 0i32, 0);
            let mut ms: std::collections::BTreeMap<String, u32> = Default::default();
            let mut pts = vec![];
            for s in 0..e.rb.n { let r = e.rb.data[s * 8 + 2]; if (r[0] - c.ball).abs() >= 0.5 { continue; } let p = e.rb.data[s * 8]; let q = e.rb.data[s * 8 + 1];
                x0_ = x0_.min(p[0]); x1_ = x1_.max(p[0]); y0_ = y0_.min(p[1]); y1_ = y1_.max(p[1]); ts += q[1]; n += 1; fo |= r[1] as i32; if (r[1] as i32) & F_PIN != 0 { npin += 1; } *ms.entry(e.db.mats[q[0] as usize].name.clone()).or_default() += 1; pts.push((p[0], p[1])); }
            let mut nb: std::collections::BTreeMap<String, u32> = Default::default();
            for s in 0..e.rb.n { let r = e.rb.data[s * 8 + 2]; if (r[0] - c.ball).abs() < 0.5 { continue; } let p = e.rb.data[s * 8]; let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
                if pts.iter().any(|t| (t.0 - p[0]).abs() < 1.5 && (t.1 - p[1]).abs() < 1.5) { *nb.entry(format!("{}{}", e.db.mats[q[0] as usize].name, if (r[1] as i32) & F_PIN != 0 { "(고정)" } else { "" })).or_default() += 1; } }
            println!("     포탄 덩어리 {n}개 x {x0_:.1}~{x1_:.1} y {y0_:.1}~{y1_:.1} 평균 {:.0}°C 깃발합 {fo} 고정 {npin} 재질 {ms:?} | 둘레 {nb:?}", ts / n.max(1) as f32);
        }
        let lg = e.pg_ledger();
        println!("   가스 힘 충격량 x (N·s): 고체 {:.2} 가스 {:.2} 고정 {:.2}", lg[0], lg[1], lg[2]);
        if std::env::var("CANNON_DBG").is_ok() {
            // 가스 분포: x 8칸 구간마다 (입자 수, 평균 압력 bar, 평균 부피, 평균 vx m/s)
            let mut bins = vec![(0, 0.0f32, 0.0f32, 0.0f32); 50]; let mut nmol = 0.0f64;
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize != pgm { continue; } let p = e.rb.data[s * 8]; let l0 = e.rb.data[s * 8 + 5]; let b = ((p[0] - x0 as f32) / 8.0).clamp(0.0, 49.0) as usize; bins[b].0 += 1; bins[b].1 += l0[3]; bins[b].2 += l0[1]; bins[b].3 += cells_to_ms(p[2], sub); nmol += l0[0] as f64; }
            println!("   가스 {nmol:.3} mol, 포탄 뒤 {bback:.0}, x분포(8칸): {}", bins.iter().enumerate().filter(|b| b.1.0 > 0).map(|(k, b)| format!("{}:{}개 {:.0}bar V{:.1} {:.0}m/s", x0 + k as i32 * 8, b.0, b.1 / b.0 as f32, b.2 / b.0 as f32, b.3 / b.0 as f32)).collect::<Vec<_>>().join(" | "));
        }
        let vx = cells_to_ms(bvx / nb, sub); let vy = cells_to_ms(bvy / nb, sub);
        vmax = vmax.max(vx);
        let bxm = bx / nb; last_vx = bvx / nb; last_x = bxm;
        if out_at.is_none() && bback > muzzle { out_at = Some(f); v_out = vx; }
        let tg = e.sim_t;
        println!("f{f:02} t {:6.2} ms | 포탄 {n_b}/{nb0:.0} x {:.1} (앞 {:.0}, 포구 {muzzle:.0}) vx {vx:7.1} vy {vy:6.1} m/s 깨짐 {b_brk} | 화약 {n_ex}/{nex0:.0} 가스 {npg} 안탄 {unb:.1} 부피 {vsum:.0} 최고 {pmax:.0} bar 평균 {:.0} bar(3000 넘는 {nhot}) {:.0}°C 쪼갬 {} vfast {:.1} | 안 {gas_in} 앞으로 샘 {leak} 가스 최고 vx {:.0} | 포신 {n_bar} 깨짐 {n_brk} 풀림 {n_moved} 최고 {tmax_bar:.0}°C 평균 {:.1}°C 포탄 최고 {tb_max:.0} 평균 {:.1}°C | 포신 vx {:.2} m/s | 운동량 포탄 {:.1} 가스 {:.1} 포신 {:.1} g·m/s (속도 한계 {:.0}%) ({:.0}s)",
            tg * 1000.0, bxm, bfront, nrt / (vgas.max(1.0) * 1e-6) / 1e5, tg_sum / npg.max(1) as f32, e.split, e.vfast, cells_to_ms(gas_v, sub), tbar_sum / n_bar.max(1) as f32, tb_sum / n_b.max(1) as f32, cells_to_ms(bar_vx / n_bar.max(1) as f32, sub), cells_to_ms(px_b as f32, sub), cells_to_ms(px_gas as f32, sub), cells_to_ms(bar_px as f32, sub), e.time_scale * 100.0, t0.elapsed().as_secs_f32());
        let _ = b_grp;
        if out_at.is_some() && f > out_at.unwrap() + std::env::var("CANNON_AFTER").ok().and_then(|s| s.parse().ok()).unwrap_or(4) { break; }
    }
    let ke = 0.5 * nb0 * m_b * 1e-3 * v_out * v_out;
    // 흑색 화약 약 3 MJ/kg (폭발열 2.7~3.1 MJ/kg)
    // 무연화약 약 3.9 MJ/kg (src/explosives.rs SP_HEAT)
    let e_pow = nex0 * m_ex * 1e-3 * if ex == "SPOW" { crate::explosives::SP_HEAT as f32 } else { 3.0e6 };
    println!("결과: 포구 통과 {out_at:?} 프레임, 포구 속도 {v_out:.0} m/s, 최고 {vmax:.0} m/s, 포탄 운동 에너지 {ke:.0} J = 화약 에너지의 {:.1}% (실제 포 20~35%)", ke / e_pow * 100.0);
    let _ = FRAME_S;
}

/// 미끄럼 마찰 시험 (PROBE=1 PROBE_SCENE=slide): 고정된 바닥(SLIDE_FLOOR, 기본 STEEL 고정 입자 3줄) 위에 놓인 덩어리(SLIDE_BOX, 기본 STONE 12×6)를
/// SLIDE_V m/s(3)로 밀어 두고 프레임마다 속도·자리를 찍는다. 마찰 계수 μ면 감속 μg, 멈출 때까지 v²/(2μg)
pub fn slide(e: &mut crate::engine::Engine) {
    e.reset();
    let fl = e.db.id(&std::env::var("SLIDE_FLOOR").unwrap_or("STEEL".into())); let bx = e.db.id(&std::env::var("SLIDE_BOX").unwrap_or("STONE".into()));
    let (h, w) = (e.h as i32, e.w as i32);
    let gf = e.new_group();
    for x in 0..w { for y in h - 8..h - 5 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, fl, SpawnOpt { group: gf, flags: F_PIN, ..Default::default() }); } }
    // SLIDE_STACK=1: 고정 안 한 큰 판(덩어리) 위에서 미끄러지기 (덩어리끼리 마찰)
    let stack = env("SLIDE_STACK", 0.0) > 0.5; let sy = if stack { 3 } else { 0 };
    if stack { let gs = e.new_group(); for x in 10..200 { for y in h - 11..h - 8 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, fl, SpawnOpt { group: gs, ..Default::default() }); } } }
    let gb = e.new_group();
    let v0 = crate::engine::ms_to_cells(env("SLIDE_V", 3.0), e.db.sub);
    for x in 40..52 { for y in h - 14 - sy..h - 8 - sy { e.spawn(x as f32 + 0.5, y as f32 + 0.5, bx, SpawnOpt { group: gb, vx: v0, ..Default::default() }); } }
    e.frame(false, false); e.read_sync();
    let ids: Vec<usize> = (0..e.rb.n).filter(|&s| (e.rb.data[s * 8 + 2][0] - gb).abs() < 0.5).collect();
    let mut x0 = None;
    for f in 0..env("PROBE_NF", 60.0) as i32 {
        e.frame(true, false); e.read_sync();
        let (mut sx, mut svx, mut n) = (0.0f32, 0.0f32, 0.0f32);
        for &s in &ids { let p = e.rb.data[s * 8]; if (e.rb.data[s * 8 + 2][0] - gb).abs() < 0.5 { sx += p[0]; svx += p[2]; n += 1.0; } }
        let x = sx / n.max(1.0); let x0v = *x0.get_or_insert(x);
        if f % 5 == 0 { println!("f{f:02} t {:.0} ms | 덩어리 x {:.1} (밀린 {:.1} cm) vx {:.2} m/s", e.sim_t * 1000.0, x, (x - x0v) * CELL_M * 100.0, cells_to_ms(svx / n.max(1.0), e.db.sub)); }
    }
}

/// 벽 타고 오르기 시험 (PROBE=1 PROBE_SCENE=climb): 바닥 위 강철 덩어리(CLIMB_W×CLIMB_H, 기본 7×6)를 오른쪽으로 CLIMB_V m/s(30)로
/// 고정 강철 벽(CLIMB_EDGE=1이면 화면 오른쪽 끝)에 부딪히게 하고 CLIMB_T °C(150)로 데운 뒤, 무게중심 y·vy를 찍는다. 중력이면 벽 옆에서 떨어지거나 서 있어야 한다
pub fn climb(e: &mut crate::engine::Engine) {
    e.reset();
    let st = e.db.id("STEEL"); let (h, w) = (e.h as i32, e.w as i32);
    let edge = env("CLIMB_EDGE", 0.0) > 0.5;
    let gf = e.new_group();
    for x in 0..w { for y in h - 8..h - 5 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, st, SpawnOpt { group: gf, flags: F_PIN, ..Default::default() }); } }
    let wx = if edge { w } else { 300 };
    if !edge { let gw = e.new_group(); for x in wx..wx + 2 { for y in h - 70..h - 8 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, st, SpawnOpt { group: gw, flags: F_PIN, ..Default::default() }); } } }
    let (bw, bh) = (env("CLIMB_W", 7.0) as i32, env("CLIMB_H", 6.0) as i32);
    let gb = e.new_group(); let v0 = crate::engine::ms_to_cells(env("CLIMB_V", 30.0), e.db.sub); let t = env("CLIMB_T", 150.0);
    for x in wx - bw - 6..wx - 6 { for y in h - 8 - bh..h - 8 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, st, SpawnOpt { group: gb, vx: v0, temp: Some(t), ..Default::default() }); } }
    e.frame(false, false); e.read_sync();
    for f in 0..env("PROBE_NF", 90.0) as i32 {
        e.frame(true, false); e.read_sync();
        let (mut sx, mut sy, mut svx, mut svy, mut n) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for s in 0..e.rb.n { if (e.rb.data[s * 8 + 2][0] - gb).abs() < 0.5 { let p = e.rb.data[s * 8]; sx += p[0]; sy += p[1]; svx += p[2]; svy += p[3]; n += 1.0; } }
        if f % 5 == 0 { println!("f{f:02} t {:.0} ms | 덩어리 {n}개 x {:.1} y {:.1} (바닥 위 {:.1}칸) vx {:.2} vy {:.2} m/s", e.sim_t * 1000.0, sx / n.max(1.0), sy / n.max(1.0), (h - 8) as f32 - sy / n.max(1.0) - bh as f32 / 2.0, cells_to_ms(svx / n.max(1.0), e.db.sub), cells_to_ms(svy / n.max(1.0), e.db.sub)); }
    }
}

/// 전기 점화 시험 (PROBE=1 PROBE_SCENE=primer): 전지 → PRIMER_WIRE(기본 C_WIRE) 줄 → 끝에 화약 더미. 화약이 몇 프레임에 타는지
pub fn primer(e: &mut crate::engine::Engine) {
    e.reset();
    let (h, w) = (e.h as i32, e.w as i32);
    let wall = e.db.id("WALL");
    for x in 0..w { for y in h - 4..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    let wire = std::env::var("PRIMER_WIRE").unwrap_or("C_WIRE".into());
    let (wm, cell, gp) = (e.db.id(&wire), e.db.id("CELL"), e.db.id("GUNPOW"));
    let y = h - 5;
    e.spawn(40.5, y as f32 + 0.5, cell, SpawnOpt { flags: F_PIN, ..Default::default() });
    for x in 41..61 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wm, SpawnOpt { flags: F_PIN, ..Default::default() }); }
    if let Ok(t) = std::env::var("PRIMER_TIP") { let tm = e.db.id(&t); e.spawn(61.5, y as f32 + 0.5, tm, SpawnOpt { flags: F_PIN, ..Default::default() }); }
    for x in 61..67 { for yy in y - 3..=y { e.spawn(x as f32 + 0.5, yy as f32 + 0.5, gp, SpawnOpt::default()); } }
    e.frame(false, false);
    let n0 = 24;
    for f in 0..env("PROBE_NF", 30.0) as i32 {
        e.frame(true, false); e.read_sync();
        let (mut left, mut tmax) = (0, -300.0f32);
        for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize == gp { left += 1; } if q[0] as usize == wm { tmax = tmax.max(q[1]); } }
        if f % 3 == 0 || left < n0 { println!("f{f:02} 남은 화약 {left}/{n0} | 전선 최고 {tmax:.0}°C"); }
        if left == 0 { println!("다 탐: f{f}"); return; }
    }
    println!("안 탐");
}

/// 뇌관 시험 (PROBE=1 PROBE_SCENE=percussion): 화약 더미 옆에 고정 뇌관 한 칸, 위에서 강철 공이(2×6칸)를 PERC_V m/s(기본 15)로 내려친다
pub fn percussion(e: &mut crate::engine::Engine) {
    e.reset();
    let (h, w) = (e.h as i32, e.w as i32);
    let wall = e.db.id("WALL");
    for x in 0..w { for y in h - 4..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    let (pr, gp, st) = (e.db.id("PRIMER"), e.db.id("GUNPOW"), e.db.id("STEEL"));
    let y = h - 5;
    e.spawn(60.5, y as f32 + 0.5, pr, SpawnOpt { flags: F_PIN, ..Default::default() });
    for x in 61..67 { for yy in y - 3..=y { e.spawn(x as f32 + 0.5, yy as f32 + 0.5, gp, SpawnOpt::default()); } }
    let v = crate::engine::ms_to_cells(env("PERC_V", 15.0), e.db.sub);
    let g = e.new_group();
    for x in 60..62 { for yy in y - 10..y - 4 { e.spawn(x as f32 - 0.5 + 0.5, yy as f32 + 0.5, st, SpawnOpt { group: g, vy: v, ..Default::default() }); } }
    e.frame(false, false);
    for f in 0..env("PROBE_NF", 20.0) as i32 {
        e.frame(true, false); e.read_sync();
        let (mut left, mut prl) = (0, 0);
        for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize == gp { left += 1; } if q[0] as usize == pr { prl += 1; } }
        println!("f{f:02} 뇌관 {prl} 남은 화약 {left}/24");
        if left == 0 { println!("다 탐: f{f}"); return; }
    }
    println!("안 탐");
}
