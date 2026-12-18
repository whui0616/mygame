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
        // CANNON_DRY=m/s(시험): 포신·화약·받침을 지우고 포탄만 남겨 그 속도로 바로 쏜다 (화약 가스 없이 과녁 맞기)
        if std::env::var("CANNON_DRY").is_ok() { sk.clear_box(0, 0, x0 + 12, 199); sk.clear_box(x0 + 21, 0, 299, 199); sk.clear_box(x0 + 13, 0, x0 + 20, yc - 4); sk.clear_box(x0 + 13, yc + 3, x0 + 20, 199); }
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
    } else if scene && std::env::var("CANNON_DRY").is_ok() {
        e.launch = Some(crate::engine::Launch { kind: 1, rect: [0.0; 4], group: c.ball, new_group: 0.0, vel: [crate::engine::ms_to_cells(env("CANNON_DRY", 677.0), e.db.sub), 0.0] });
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
    let acc = std::env::var("PHYS_SPLIT_ACC").is_ok();
    let mut prev: Vec<[f32; 4]> = vec![];
    for f in 0..nf {
        if acc { e.clear_xfer_dbg(); prev = e.rb.data.clone(); }
        e.frame(true, false);
        e.read_sync();
        if acc { frame_split(e, c.ball, &prev, &format!("f{f:02}")); }
        // YIELD_DBG=1: 이번 프레임에 항복 판정(덩어리 풀림)한 포탄 입자와 그 상대·맞닿는 속도 (xfer [6NP,7NP))
        if std::env::var("YIELD_DBG").is_ok() { let xf = e.read_xfer(); let np = xf.len() / 9; for s in 0..np.min(e.rb.n) { let v = xf[6 * np + s]; if v[0] > 0.5 { let j = v[0] as usize - 1; let pj = e.rb.data[j * 8]; println!("   yield f{f} #{s} p({:.2},{:.2}) <- #{j} p({:.2},{:.2}) vn {:.0} vt {:.0} m/s mj {}", e.rb.data[s * 8][0], e.rb.data[s * 8][1], pj[0], pj[1], v[1], v[2], v[3]); } } }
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
            // CANNON_BOREDUMP=f: 그 프레임에 포탄 앞뒤 10칸 안 포신 안쪽 줄(y 176~184) 입자 (포탄이 포신 안에서 무엇에 세게 맞는지)
            if std::env::var("CANNON_BOREDUMP").ok().and_then(|v| v.parse::<i32>().ok()) == Some(f as i32) && last_x > 0.0 && p[0] > last_x - 6.0 && p[0] < last_x + 60.0 && p[1] > 176.9 && p[1] < 183.1 && (r[0] - c.ball).abs() >= 0.5 && m != pgm { println!("   bore#{s} m{m} p({:.2},{:.2}) v({:.1},{:.1}) m/s g{:.0} fl{} T{:.0}", p[0], p[1], cells_to_ms(p[2], sub), cells_to_ms(p[3], sub), r[0], fl, q[1]); }
            if m == pgm && std::env::var("CANNON_GASNEAR").is_ok() && p[0] > 290.0 { println!("   gas#{s} p({:.1},{:.1}) v({:.0},{:.0}) m/s T{:.0} P{:.0}bar", p[0], p[1], cells_to_ms(p[2], sub), cells_to_ms(p[3], sub), q[1], e.rb.data[s * 8 + 5][3]); }
            if m == pgm { let l0 = e.rb.data[s * 8 + 5]; npg += 1; pmax = pmax.max(l0[3]); if p[0] < bx_prev { nrt += l0[0] as f64 * 8.314 * (q[1] as f64 + 273.15); vgas += l0[1] as f64; if l0[3] > 3000.0 { nhot += 1; } } tg_sum += q[1]; unb += l0[2]; vsum += l0[1]; }
            // 포탄: 덩어리 입자, 그리고 맞닿아 소성으로 덩어리에서 풀렸어도 포탄 재질로 같이 날아가는 입자 (지난 프레임 포탄 속도의 절반 넘게, 포탄 근처)
            let rides = m == bm && (r[0] - c.barrel).abs() >= 0.5 && fl & F_PIN == 0 && last_vx > 1.0 && p[2] > 0.5 * last_vx && p[0] > last_x - shot as f32;
            if (r[0] - c.ball).abs() < 0.5 || (m == bm && m != st) || rides {
                n_b += 1; bx += p[0]; bvx += p[2]; bvy += p[3]; bfront = bfront.max(p[0]); bback = bback.min(p[0]);
                if std::env::var("CANNON_SHELLDUMP").ok().and_then(|v| v.parse::<i32>().ok()) == Some(f as i32) { println!("   shell#{s} p({:.2},{:.2}) v({:.1},{:.1}) m/s g{:.0} fl{} T{:.0}", p[0], p[1], cells_to_ms(p[2], sub), cells_to_ms(p[3], sub), r[0], fl, q[1]); }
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
        if std::env::var("CANNON_OMEGA").is_ok() {
            // 포탄 덩어리 회전: ω = Σ m (r×v) / Σ m r² (rad/s), 기울기는 아랫줄·윗줄 y 평균 차
            let (mut cx, mut cy, mut n) = (0.0f64, 0.0f64, 0.0f64);
            for s in 0..e.rb.n { let r = e.rb.data[s * 8 + 2]; if (r[0] - c.ball).abs() > 0.5 { continue; } let p = e.rb.data[s * 8]; cx += p[0] as f64; cy += p[1] as f64; n += 1.0; }
            if n > 0.0 { cx /= n; cy /= n; let (mut l, mut i2, mut ymin, mut ymax) = (0.0f64, 0.0f64, 1e9f64, -1e9f64);
                for s in 0..e.rb.n { let r = e.rb.data[s * 8 + 2]; if (r[0] - c.ball).abs() > 0.5 { continue; } let p = e.rb.data[s * 8]; let dx = p[0] as f64 - cx; let dy = p[1] as f64 - cy;
                    l += dx * cells_to_ms(p[3], sub) as f64 - dy * cells_to_ms(p[2], sub) as f64; i2 += (dx * dx + dy * dy) * CELL_M as f64; ymin = ymin.min(p[1] as f64); ymax = ymax.max(p[1] as f64); }
                println!("     포탄 회전 ω {:.1} rad/s 중심 y {:.3} 위 {:.2} 아래 {:.2}", l / i2.max(1e-9), cy, ymin, ymax); }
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
        if std::env::var("CANNON_SPLIT").is_ok() { pass_split(e, c.ball, &format!("f{f:02}")); }
        let lg = e.pg_ledger();
        println!("   가스 힘 충격량 x (N·s): 고체 {:.2} 가스 {:.2} 고정 {:.2} | 고체 y {:.3}", lg[0], lg[1], lg[2], lg[3]);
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

/// 덩어리 g의 마지막 세부 단계 패스별 Σm·Δv (kg·m/s): 장갑, 물리(PHYS_SPLIT이면 결합/고정·덩어리/낱개/자리바꾸기/나머지), 형상 맞춤, 그 뒤. LED_DBG=1 필요
pub fn pass_split(e: &crate::engine::Engine, g: f32, tag: &str) {
    let a: Vec<Vec<[f32; 4]>> = (0..4).map(|k| e.read_dbg(k)).collect();
    if a[0].is_empty() { return; }
    let nn = e.rb.n.min(a[0].len() / 8);
    let kk = cells_to_ms(1.0, e.db.sub) as f64 * 1e-3;
    let mut d = [[0.0f64; 2]; 4]; let mut mg = 0.0f64; let mut c = [0.0f64; 8];
    let xf = if std::env::var("PHYS_SPLIT").is_ok() { e.read_xfer() } else { vec![] }; let np = xf.len() / 9;
    for s2 in 0..nn { if (a[1][s2 * 8 + 2][0] - g).abs() > 0.5 { continue; } let q = a[1][s2 * 8 + 1]; if q[0] < 0.5 { continue; } let mm = e.db.table_mass(q[0] as usize) as f64; mg += mm;
        let st = [&a[0], &a[1], &a[2], &a[3]]; let end = &e.rb.data;
        for k in 0..4 { let (x0, x1) = if k < 3 { (st[k][s2 * 8], st[k + 1][s2 * 8]) } else { (st[3][s2 * 8], end[s2 * 8]) }; d[k][0] += mm * (x1[2] - x0[2]) as f64; d[k][1] += mm * (x1[3] - x0[3]) as f64; }
        if s2 < np { let b5 = xf[5 * np + s2]; let b4 = xf[4 * np + s2]; for k in 0..4 { c[k] += b5[k] as f64; c[4 + k] += b4[k] as f64; } } }
    let gy = mg * 1e-3 * 9.8 / (60.0 * e.db.sub as f64);
    // 둘레 3칸 안 모든 입자(고정 빼고) 패스별 Σm·Δv와 재질별 물리 Δp: 안쪽 힘이 주고받기로 맞으면 공중에선 물리 Δp 합 = 0, 형상·그 뒤 합 = 중력
    {
        let mut cells: std::collections::HashSet<(i32, i32)> = Default::default();
        for s2 in 0..nn { if (a[1][s2 * 8 + 2][0] - g).abs() > 0.5 { continue; } let p = a[1][s2 * 8]; for dx in -3..=3 { for dy in -3..=3 { cells.insert((p[0].floor() as i32 + dx, p[1].floor() as i32 + dy)); } } }
        let mut dd = [[0.0f64; 2]; 4]; let mut mc = 0.0f64; let mut nc = 0; let mut by: std::collections::BTreeMap<String, (f64, f64, u32)> = Default::default(); let mut npin = 0;
        for s2 in 0..nn { let q = a[1][s2 * 8 + 1]; if q[0] < 0.5 { continue; } let p = a[1][s2 * 8]; if !cells.contains(&(p[0].floor() as i32, p[1].floor() as i32)) { continue; } let r = a[1][s2 * 8 + 2];
            if (r[1] as i32) & F_PIN != 0 { npin += 1; continue; }
            let mm = e.db.table_mass(q[0] as usize) as f64; mc += mm; nc += 1;
            let st = [&a[0], &a[1], &a[2], &a[3]]; let end = &e.rb.data;
            for k in 0..4 { let (x0, x1) = if k < 3 { (st[k][s2 * 8], st[k + 1][s2 * 8]) } else { (st[3][s2 * 8], end[s2 * 8]) }; dd[k][0] += mm * (x1[2] - x0[2]) as f64; dd[k][1] += mm * (x1[3] - x0[3]) as f64; }
            let key = format!("{}{}", e.db.mats[q[0] as usize].name, if (r[0] - g).abs() < 0.5 { "(탄)" } else if (r[1] as i32) & F_BROKEN != 0 { "(깨짐)" } else if r[0] > 0.5 { "(덩어리)" } else { "" });
            let en = by.entry(key).or_default(); en.0 += mm * (a[2][s2 * 8][2] - a[1][s2 * 8][2]) as f64; en.1 += mm * (a[2][s2 * 8][3] - a[1][s2 * 8][3]) as f64; en.2 += 1; }
        let gc = mc * 1e-3 * 9.8 / (60.0 * e.db.sub as f64);
        let xf = if std::env::var("PHYS_SPLIT").is_ok() { e.read_xfer() } else { vec![] }; let np = xf.len() / 9;
        if np > 0 { let mut cc = [0.0f64; 8]; let mut ccb = [0.0f64; 8]; let mut rem: std::collections::BTreeMap<String, (f64, f64, u32)> = Default::default();
            for s2 in 0..nn.min(np) { let q = a[1][s2 * 8 + 1]; if q[0] < 0.5 { continue; } let p = a[1][s2 * 8]; if !cells.contains(&(p[0].floor() as i32, p[1].floor() as i32)) { continue; } let r = a[1][s2 * 8 + 2]; if (r[1] as i32) & F_PIN != 0 { continue; }
                let b5 = xf[5 * np + s2]; let b4 = xf[4 * np + s2]; let isb = r[0] > 0.5 && (r[1] as i32) & F_BROKEN == 0; let mm = e.db.table_mass(q[0] as usize) as f64;
                let rx = mm * (a[2][s2 * 8][2] - a[1][s2 * 8][2]) as f64 - (b5[0] + b5[2] + b4[0] + b4[2]) as f64; let ry = mm * (a[2][s2 * 8][3] - a[1][s2 * 8][3]) as f64 - (b5[1] + b5[3] + b4[1] + b4[3]) as f64;
                let gq = mm * 9.8 / (60.0 * e.db.sub as f64) / (cells_to_ms(1.0, e.db.sub) as f64);   // 중력 몫 (g·칸/세부단계)
                let key = format!("{}{}", e.db.mats[q[0] as usize].name, if isb { "(덩어리)" } else if (r[1] as i32) & F_BROKEN != 0 { "(깨짐)" } else if r[0] > 0.5 { "(덩어리 번호)" } else { "(낱개)" }); let en = rem.entry(key).or_default(); en.0 += rx; en.1 += ry - gq; en.2 += 1;
                let tgt = if isb { &mut ccb } else { &mut cc }; for k in 0..4 { tgt[k] += b5[k] as f64; tgt[4 + k] += b4[k] as f64; } }
            println!("  {tag} 둘레 나머지(중력 뺌): {}", rem.iter().map(|(k, v)| format!("{k}×{} ({:+.4},{:+.4})", v.2, v.0 * kk, v.1 * kk)).collect::<Vec<_>>().join(" "));
            let f2 = |c: &[f64; 8]| format!("결합 ({:+.4},{:+.4}) 고정·덩어리 ({:+.4},{:+.4}) 낱개 ({:+.4},{:+.4}) 줄임 ({:+.4},{:+.4})", c[0] * kk, c[1] * kk, c[2] * kk, c[3] * kk, c[4] * kk, c[5] * kk, c[6] * kk, c[7] * kk);
            println!("  {tag} 둘레 나눔 덩어리 입자: {} | 낱개: {}", f2(&ccb), f2(&cc)); }
        println!("  {tag} 둘레 {nc}개(고정 {npin}) 중력 몫 +{gc:.4}: 장갑 ({:+.4},{:+.4}) 물리 ({:+.4},{:+.4}) 형상 ({:+.4},{:+.4}) 그 뒤 ({:+.4},{:+.4}) | 물리 재질별 {}", dd[0][0] * kk, dd[0][1] * kk, dd[1][0] * kk, dd[1][1] * kk, dd[2][0] * kk, dd[2][1] * kk, dd[3][0] * kk, dd[3][1] * kk,
            by.iter().map(|(k, v)| format!("{k}×{} ({:+.4},{:+.4})", v.2, v.0 * kk, v.1 * kk)).collect::<Vec<_>>().join(" "));
    }
    let f = |v: [f64; 2]| format!("({:+.4},{:+.4})", v[0] * kk, v[1] * kk);
    let (mut cx, mut cy, mut cn) = (0.0f32, 0.0f32, 0.0f32); for s2 in 0..nn { if (a[1][s2 * 8 + 2][0] - g).abs() > 0.5 { continue; } cx += a[1][s2 * 8][0]; cy += a[1][s2 * 8][1]; cn += 1.0; }
    if cn > 0.0 { let (cx, cy) = (cx / cn, cy / cn); let mut b = (0.0f32, 0.0f32, 0.0f32); for ax in -3..=3 { for ay in -3..=3 { let q = e.air_at(cx + ax as f32 * 2.0, cy + ay as f32 * 2.0); if q.vx * q.vx + q.vy * q.vy > b.0 * b.0 + b.1 * b.1 { b = (q.vx, q.vy, q.p); } } }
        println!("  {tag} 포탄 둘레 최대 바람 ({:.2},{:.2}) m/s 압력 {:.3}", cells_to_ms(b.0, e.db.sub), cells_to_ms(b.1, e.db.sub), b.2); }
    let mut line = format!("  {tag} 덩어리 패스 Δp kg·m/s (중력 몫 +{gy:.4}): 장갑 {} 물리 {} 형상 {} 그 뒤 {}", f(d[0]), f(d[1]), f(d[2]), f(d[3]));
    if np > 0 { line += &format!(" | 물리 나눔: 결합 {} 고정·덩어리 {} 낱개 {} 자리바꾸기 {} 나머지 {}", f([c[0], c[1]]), f([c[2], c[3]]), f([c[4], c[5]]), f([c[6], c[7]]), f([d[1][0] - c[0] - c[2] - c[4] - c[6], d[1][1] - c[1] - c[3] - c[5] - c[7]])); }
    println!("{line}");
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

/// 뇌 속에서 멈춘 탄이 저절로 춤추는지 (PROBE=1 PROBE_SCENE=dance): 고정 뼈 상자 속 뇌(DANCE_TGT, 기본 BRAIN)에
/// 버섯 모양 탄(DANCE_MAT 기본 COPPER, 22×6칸)을 DANCE_V m/s(기본 400)로 쏘고, 멈춘 뒤 탄 재질 입자 전체(덩어리+풀린 것)의
/// 질량 중심·운동량, 덩어리에 남은 수, 풀린(grp0) 수를 찍는다. DANCE_NF 프레임(기본 240). DANCE_TIME=재생 %(기본 100)
pub fn dance(e: &mut crate::engine::Engine) {
    e.reset();
    let (h, w) = (e.h as i32, e.w as i32);
    let bone = e.db.id(&std::env::var("DANCE_BOX").unwrap_or("BONE".into())); let tgt = { let t = std::env::var("DANCE_TGT").unwrap_or("BRAIN".into()); if t == "none" { 0 } else { e.db.id(&t) } };
    let bm = e.db.id(&std::env::var("DANCE_MAT").unwrap_or("COPPER".into()));
    // DANCE_IN=1: 상자를 작게(DANCE_BW×DANCE_BH, 기본 60×40) 하고 탄을 상자 한가운데 뇌 속에 가만히(DANCE_V 기본 0) 만든다
    let inside = std::env::var("DANCE_IN").is_ok();
    let (bw, bh) = (env("DANCE_BW", 60.0) as i32, env("DANCE_BH", 40.0) as i32);
    let small = inside || std::env::var("DANCE_BW").is_ok();
    let (x0, x1, y0, y1) = if small { (w / 2 - bw / 2, w / 2 + bw / 2, h / 2 - bh / 2, h / 2 + bh / 2) } else { (120, w - 40, h / 2 - 50, h / 2 + 50) };
    let xs = if inside { (w / 2 - 11) as f32 } else { (x0 - 3 - 26) as f32 };
    let cy = (h / 2) as f32;
    let in_b = |x: i32, y: i32| inside && x >= xs as i32 && x < xs as i32 + 22 && y >= cy as i32 - 3 && y < cy as i32 + 3;
    let gb = e.new_group();
    for x in x0 - 3..x1 + 3 { for y in y0 - 3..y1 + 3 { if x >= x0 && x < x1 && y >= y0 && y < y1 { continue; } e.spawn(x as f32 + 0.5, y as f32 + 0.5, bone, SpawnOpt { group: gb, flags: F_PIN, ..Default::default() }); } }
    let gt = e.new_group();
    if std::env::var("DANCE_TGT").map(|v| v == "none").unwrap_or(false) {
        // 뇌 없이 고정 뼈 상자만: 탄이 앞 벽을 뚫고 상자 안에서 뒷벽에 부딪혀 뭉개진다
    } else { for x in x0..x1 { for y in y0..y1 { if in_b(x, y) { continue; } e.spawn(x as f32 + 0.5, y as f32 + 0.5, tgt, SpawnOpt { group: gt, ..Default::default() }); } } }
    // 앞 뼈 줄에 구멍(탄 지름)
    e.frame(false, false); e.read_sync();
    println!("화면 {w}×{h}, 뼈 상자 x {x0}~{x1} y {y0}~{y1}");
    let g = e.new_group(); let v0 = crate::engine::ms_to_cells(env("DANCE_V", if inside { 0.0 } else { 400.0 }), e.db.sub);
    for i in 0..22 { for j in -3..3 { let x = xs + i as f32; let y = cy + j as f32; e.spawn(x + 0.5, y + 0.5, bm, SpawnOpt { group: g, vx: v0, ..Default::default() }); } }
    e.shoot.aero = env("DANCE_AERO", 1.0);
    let mut tc = crate::snapshot::TimeCtl::default(); tc.set(env("DANCE_TIME", 100.0));
    let base = e.sub_steps.max(1);
    let nf = env("DANCE_NF", 240.0) as i32;
    let mut f = 0;
    while f < nf {
        let (n, dt) = tc.steps(base, true); if n == 0 { continue; }
        tc.run(e, n, dt); f += 1; e.read_sync();
        // DANCE_SAVE=파일 DANCE_SAVE_F=프레임(기본 150): 그 프레임 상태를 저장 파일로 (기어가는 판을 클라우드에서 PROBE_SCENE=crawl CRAWL_LOAD=파일로 다시 돌린다)
        if let Ok(path) = std::env::var("DANCE_SAVE") { if f == env("DANCE_SAVE_F", 150.0) as i32 { let b = crate::snapshot::encode_cpu(e, 1.0); let _ = std::fs::write(&path, &b); println!("저장 f{f} → {path} ({} 바이트, 탄 덩어리 번호 {g})", b.len()); } }
        if let Ok(dir) = std::env::var("PROBE_PNG") { if f % env("DANCE_PNGK", 10.0) as i32 == 0 { let _ = std::fs::create_dir_all(&dir); crate::capture::save_png(e, &std::path::Path::new(&dir).join(format!("f{f:03}.png")), f as f32 / 60.0); } }
        let (mut m, mut px, mut py, mut sx, mut sy, mut ng, mut nl, mut nt) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64, 0, 0, 0);
        let mut tmax = -300.0f32;
        for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize != bm { continue; } let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2]; let mm = e.db.table_mass(bm) as f64;
            m += mm; px += mm * p[2] as f64; py += mm * p[3] as f64; sx += mm * p[0] as f64; sy += mm * p[1] as f64; nt += 1; tmax = tmax.max(q[1]);
            if (r[0] - g).abs() < 0.5 { ng += 1; } else if r[0] < 0.5 { nl += 1; } }
        if std::env::var("DANCE_SPLIT").is_ok() && f % 5 == 0 { pass_split(e, g, &format!("f{f:03}")); }
        if std::env::var("LED_DBG").is_ok() && std::env::var("DANCE_SPLIT").is_err() {
            // 마지막 세부 단계 패스별 Σm·v: 장갑 앞(0)→장갑 뒤(1)→물리 뒤(2)→형상 맞춤 뒤(3)→끝. 탄 재질 / 나머지(고정 빼고)
            let a: Vec<Vec<[f32; 4]>> = (0..4).map(|k| e.read_dbg(k)).collect();
            let nn = e.rb.n.min(a[0].len() / 8);
            let sum = |d: &[[f32; 4]]| { let mut t = [[0.0f64; 2]; 2]; for s2 in 0..nn { let q = d[s2 * 8 + 1]; if q[0] < 0.5 { continue; } let r = d[s2 * 8 + 2]; if (r[1] as i32) & F_PIN != 0 { continue; } let mm = e.db.table_mass(q[0] as usize) as f64; let c = if q[0] as usize == bm { 0 } else { 1 }; t[c][0] += mm * d[s2 * 8][2] as f64; t[c][1] += mm * d[s2 * 8][3] as f64; } t };
            let t: Vec<[[f64; 2]; 2]> = vec![sum(&a[0]), sum(&a[1]), sum(&a[2]), sum(&a[3]), sum(&e.rb.data)];
            // 탄 둘레 3칸 안 입자(고정 빼고)의 물리 패스 Δ(m·v)와 그들의 중력 몫: 접촉 힘이 주고받기로 맞으면 Δ = 중력
            {
                let bp: Vec<[f32; 2]> = (0..nn).filter(|&s2| a[1][s2 * 8 + 1][0] as usize == bm).map(|s2| [a[1][s2 * 8][0], a[1][s2 * 8][1]]).collect();
                let mut cells: std::collections::HashSet<(i32, i32)> = Default::default(); for p in &bp { for dx in -3..=3 { for dy in -3..=3 { cells.insert((p[0].floor() as i32 + dx, p[1].floor() as i32 + dy)); } } }
                let (mut dpx, mut dpy, mut mg, mut nc) = (0.0f64, 0.0f64, 0.0f64, 0); let mut by: std::collections::BTreeMap<String, (f64, f64)> = Default::default();
                for s2 in 0..nn { let q = a[1][s2 * 8 + 1]; if q[0] < 0.5 { continue; } let r = a[1][s2 * 8 + 2]; if (r[1] as i32) & F_PIN != 0 { continue; } let p = a[1][s2 * 8]; if !cells.contains(&(p[0].floor() as i32, p[1].floor() as i32)) { continue; }
                    let mm = e.db.table_mass(q[0] as usize) as f64; let dx = mm * (a[2][s2 * 8][2] - p[2]) as f64; let dy = mm * (a[2][s2 * 8][3] - p[3]) as f64; dpx += dx; dpy += dy; mg += mm; nc += 1;
                    let key = format!("{}{}", e.db.mats[q[0] as usize].name, if (r[1] as i32) & F_BROKEN != 0 { "(깨짐)" } else if r[0] > 0.5 { "(덩어리)" } else { "" }); let en = by.entry(key).or_default(); en.0 += dx; en.1 += dy; }
                let kk = cells_to_ms(1.0, e.db.sub) as f64 * 1e-3; let gy = mg * 1e-3 * 9.8 / (60.0 * e.db.sub as f64);
                let t2: Vec<String> = by.iter().map(|(k, v)| format!("{k} ({:+.4},{:+.4})", v.0 * kk, v.1 * kk)).collect();
                if std::env::var("PHYS_SPLIT").is_ok() { let xf = e.read_xfer(); let np = xf.len() / 9; let mut c = [0.0f64; 10];
                    for s2 in 0..nn.min(np) { if (a[1][s2 * 8 + 2][0] - g).abs() > 0.5 { continue; } let b5 = xf[5 * np + s2]; let b4 = xf[4 * np + s2]; let mm = e.db.table_mass(a[1][s2 * 8 + 1][0] as usize) as f64;
                        c[0] += b5[0] as f64; c[1] += b5[1] as f64; c[2] += b5[2] as f64; c[3] += b5[3] as f64; c[4] += b4[0] as f64; c[5] += b4[1] as f64; c[6] += b4[2] as f64; c[7] += b4[3] as f64;
                        c[8] += mm * (a[2][s2 * 8][2] - a[1][s2 * 8][2]) as f64; c[9] += mm * (a[2][s2 * 8][3] - a[1][s2 * 8][3]) as f64; }
                    let r = [c[8] - c[0] - c[2] - c[4] - c[6], c[9] - c[1] - c[3] - c[5] - c[7]];
                    println!("  탄 물리 나눔 f{f} kg·m/s: 결합 ({:+.4},{:+.4}) 고정·덩어리 접촉 ({:+.4},{:+.4}) 낱개 접촉 ({:+.4},{:+.4}) 자리바꾸기 ({:+.4},{:+.4}) 나머지 ({:+.4},{:+.4}) 합 ({:+.4},{:+.4})", c[0] * kk, c[1] * kk, c[2] * kk, c[3] * kk, c[4] * kk, c[5] * kk, c[6] * kk, c[7] * kk, r[0] * kk, r[1] * kk, c[8] * kk, c[9] * kk); }
                println!("  둘레 f{f}: 입자 {nc} 물리 Δp ({:+.4},{:+.4}) 중력 몫 (0,{:+.4}) kg·m/s | {}", dpx * kk, dpy * kk, gy, t2.join(" · "));
            }
            let kk = cells_to_ms(1.0, e.db.sub) as f64 * 1e-3;
            let d = |i: usize, c: usize| format!("({:+.4},{:+.4})", (t[i + 1][c][0] - t[i][c][0]) * kk, (t[i + 1][c][1] - t[i][c][1]) * kk);
            println!("  pass f{f} kg·m/s 탄: 장갑 {} 물리 {} 맞춤 {} 나머지 {} | 그 밖: 장갑 {} 물리 {} 맞춤 {} 나머지 {}", d(0, 0), d(1, 0), d(2, 0), d(3, 0), d(0, 1), d(1, 1), d(2, 1), d(3, 1));
        }
        if std::env::var("DANCE_NB").is_ok() && f % 5 == 0 {
            // 탄 입자 1.5칸 안 다른 입자: 재질별 수, 탄보다 위(y 작음)/아래
            let mut cells: std::collections::HashMap<(i32, i32), Vec<usize>> = Default::default();
            for s2 in 0..e.rb.n { if e.rb.data[s2 * 8 + 1][0] < 0.5 { continue; } let p = e.rb.data[s2 * 8]; cells.entry((p[0].floor() as i32, p[1].floor() as i32)).or_default().push(s2); }
            let mut hist: std::collections::BTreeMap<String, [usize; 2]> = Default::default(); let mut seen = std::collections::HashSet::new();
            for s2 in 0..e.rb.n { let q = e.rb.data[s2 * 8 + 1]; if q[0] as usize != bm { continue; } let p = e.rb.data[s2 * 8];
                for dx in -2..=2 { for dy in -2..=2 { if let Some(v) = cells.get(&(p[0].floor() as i32 + dx, p[1].floor() as i32 + dy)) { for &j in v { let qj = e.rb.data[j * 8 + 1]; if qj[0] as usize == bm { continue; } let pj = e.rb.data[j * 8]; let d = ((pj[0] - p[0]).powi(2) + (pj[1] - p[1]).powi(2)).sqrt(); if d > 1.5 || !seen.insert(j) { continue; }
                    let rj = e.rb.data[j * 8 + 2]; let key = format!("{}{}", e.db.mats[qj[0] as usize].name, if (rj[1] as i32) & F_PIN != 0 { "(고정)".to_string() } else if rj[0] > 0.5 { format!("(g{:.0}{})", rj[0], if (rj[0] - gt).abs() < 0.5 { "=원래 뇌" } else { "" }) } else { String::new() }); hist.entry(key).or_default()[if pj[1] < p[1] { 0 } else { 1 }] += 1; } } } } }
            let t: Vec<String> = hist.iter().map(|(k, v)| format!("{k} 위{} 아래{}", v[0], v[1])).collect();
            println!("  이웃 f{f}: {}", t.join(" · "));
            // 탄 옆 원래 뇌 조각이 상자 안 뇌와 이어지는 '병목' 결합 길이 (결합을 짧은 것부터 이어 갈 때 둘이 처음 만나는 길이) 와 그때 결합 수
            let lim = e.rb.n; let d = &e.rb.data;
            let near: Vec<usize> = seen.iter().copied().filter(|&j| (d[j * 8 + 2][0] - gt).abs() < 0.5).collect();
            if !near.is_empty() {
                let mut ed: Vec<(f32, usize, usize)> = Vec::new();
                for s2 in 0..lim { if (d[s2 * 8 + 2][0] - gt).abs() > 0.5 || d[s2 * 8 + 1][0] < 0.5 { continue; } for k in 0..8 { let jf = if k < 4 { d[s2 * 8 + 3][k] } else { d[s2 * 8 + 4][k - 4] }; if jf < 0.5 { continue; } let j = jf.round() as usize - 1; if j >= lim || j <= s2 || (d[j * 8 + 2][0] - gt).abs() > 0.5 { continue; } let (a, b) = (d[s2 * 8], d[j * 8]); ed.push((((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt(), s2, j)); } }
                ed.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
                let mut par: Vec<usize> = (0..lim).collect();
                fn fd(p: &mut [usize], mut x: usize) -> usize { while p[x] != x { p[x] = p[p[x]]; x = p[x]; } x }
                let inside: Vec<usize> = (0..lim).filter(|&j| (d[j * 8 + 2][0] - gt).abs() < 0.5 && d[j * 8][0] > (x0 + 20) as f32 && d[j * 8][0] < (x1 - 20) as f32 && d[j * 8][1] > (y0 + 10) as f32 && d[j * 8][1] < (y1 - 10) as f32).take(1).collect();
                let mut hit = None;
                if let Some(&c) = inside.first() { for (k, &(l, a, b)) in ed.iter().enumerate() { let (ra, rb) = (fd(&mut par, a), fd(&mut par, b)); if ra != rb { par[ra] = rb; } if k % 64 == 0 || l > 1.3 { let rc = fd(&mut par, c); if near.iter().any(|&n| fd(&mut par, n) == rc) { hit = Some(l); break; } } } }
                let n2 = ed.iter().filter(|x| x.0 > 2.0).count(); let n3 = ed.iter().filter(|x| x.0 > 3.0).count();
                let mut fc: std::collections::BTreeMap<i32, usize> = Default::default(); for &j in &near { *fc.entry((d[j * 8 + 2][1] as i32) & (F_BROKEN | 4 | 8 | 32768 | 2097152)).or_default() += 1; }
                let nb: Vec<usize> = near.iter().map(|&j| (0..8).filter(|&k| (if k < 4 { d[j * 8 + 3][k] } else { d[j * 8 + 4][k - 4] }) > 0.5).count()).collect();
                println!("  조각 깃발 f{f}: {:?} 결합 수 {:?}", fc, &nb[..nb.len().min(20)]);
                println!("  병목 f{f}: {:?} 칸 (원래 뇌 결합 {}개, 2칸 넘는 것 {n2}, 3칸 넘는 것 {n3})", hit, ed.len());
            }
        }
        if std::env::var("DANCE_BOND").is_ok() && f % 5 == 0 {
            // 탄 입자의 결합 상대: 재질·덩어리·고정·지금 거리
            let d = &e.rb.data; let mut hist: std::collections::BTreeMap<String, (usize, f32)> = Default::default();
            for s2 in 0..e.rb.n { if d[s2 * 8 + 1][0] as usize != bm { continue; } for k in 0..8 { let jf = if k < 4 { d[s2 * 8 + 3][k] } else { d[s2 * 8 + 4][k - 4] }; if jf < 0.5 { continue; } let j = jf.round() as usize - 1; if j >= e.rb.n { continue; } let mj = d[j * 8 + 1][0] as usize; if mj == bm { continue; }
                let rj = d[j * 8 + 2]; let r = ((d[j * 8][0] - d[s2 * 8][0]).powi(2) + (d[j * 8][1] - d[s2 * 8][1]).powi(2)).sqrt();
                let key = format!("{}{}{}", e.db.mats[mj].name, if (rj[1] as i32) & F_PIN != 0 { "(고정)" } else { "" }, if (rj[1] as i32) & F_BROKEN != 0 { "(깨짐)" } else { "" });
                let en = hist.entry(key).or_insert((0, 0.0)); en.0 += 1; en.1 = en.1.max(r); } }
            let t: Vec<String> = hist.iter().map(|(k, v)| format!("{k} {}개 최대 {:.1}칸", v.0, v.1)).collect();
            println!("  탄 결합 f{f}: {}", if t.is_empty() { "다른 재질 없음".into() } else { t.join(" · ") });
        }
        if std::env::var("DANCE_DV").is_ok() && (f % 5 == 0 || std::env::var("DANCE_DV").map(|v| v == "all").unwrap_or(false)) {
            // 마지막 세부 단계: 탄 입자와 그 둘레 2칸 입자의 패스별 Δv (장갑→물리→맞춤→끝), m/s
            let a: Vec<Vec<[f32; 4]>> = (0..4).map(|k| e.read_dbg(k)).collect();
            let nn = e.rb.n.min(a[0].len() / 8); let cv = |x: f32| cells_to_ms(x, e.db.sub);
            let shot: Vec<usize> = (0..nn).filter(|&s2| (e.rb.data[s2 * 8 + 2][0] - g).abs() < 0.5).collect();
            let (mut bx, mut by) = (0.0f32, 0.0f32); for &s2 in &shot { bx += e.rb.data[s2 * 8][0]; by += e.rb.data[s2 * 8][1]; } bx /= shot.len().max(1) as f32; by /= shot.len().max(1) as f32;
            // 탄 입자별 물리 Δv 합과 가장 큰 것
            let mut sp = [0.0f32; 2]; let mut big: Vec<(f32, usize)> = Vec::new();
            for &s2 in &shot { let dv = [a[2][s2 * 8][2] - a[1][s2 * 8][2], a[2][s2 * 8][3] - a[1][s2 * 8][3]]; sp[0] += dv[0]; sp[1] += dv[1]; big.push((dv[1], s2)); }
            big.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap());
            println!("  dv f{f}: 탄 중심 ({bx:.1},{by:.1}) 물리 Δv 평균 ({:.2},{:.2}) m/s, 맞춤 뒤 탄 v ({:.2},{:.2})", cv(sp[0] / shot.len() as f32), cv(sp[1] / shot.len() as f32), cv(a[3][shot[0] * 8][2]), cv(a[3][shot[0] * 8][3]));
            for &(dvy, s2) in big.iter().take(if std::env::var("DANCE_DV").map(|v| v == "all").unwrap_or(false) { 1 } else { 4 }) { let p = a[1][s2 * 8]; println!("    탄 #{s2} ({:.1},{:.1}) 물리 Δvy {:.1} m/s", p[0], p[1], cv(dvy));
                for j in 0..nn { if j == s2 || a[1][j * 8 + 1][0] < 0.5 { continue; } let pj = a[1][j * 8]; let r = ((pj[0] - p[0]).powi(2) + (pj[1] - p[1]).powi(2)).sqrt(); if r > 1.6 { continue; } let rj = a[1][j * 8 + 2]; if (rj[0] - g).abs() < 0.5 { continue; }
                    println!("      ← #{j} {} ({:.2},{:.2}) v({:.1},{:.1}) g{:.0} fl{} 물리 Δv ({:.1},{:.1}) r {r:.2}", e.db.mats[a[1][j * 8 + 1][0] as usize].name, pj[0] - p[0], pj[1] - p[1], cv(pj[2]), cv(pj[3]), rj[0], rj[1] as i32, cv(a[2][j * 8][2] - pj[2]), cv(a[2][j * 8][3] - pj[3])); } }
        }
        if std::env::var("DANCE_W").is_ok() { let k = m.max(1e-9); let (cx, cy, vx, vy) = (sx / k, sy / k, px / k, py / k); let (mut lz, mut ii) = (0.0f64, 0.0f64);
            for s2 in 0..e.rb.n { if (e.rb.data[s2 * 8 + 2][0] - g).abs() > 0.5 { continue; } let p = e.rb.data[s2 * 8]; let (rx, ry) = (p[0] as f64 - cx, p[1] as f64 - cy); lz += rx * (p[3] as f64 - vy) - ry * (p[2] as f64 - vx); ii += rx * rx + ry * ry; }
            let w = lz / ii.max(1e-9); println!("  회전 f{f}: ω {:.1} rad/s (가장자리 속도 {:.1} m/s), 덩어리 입자 {ng}", w as f32 * 60.0 * e.db.sub as f32, cells_to_ms((w * (ii / ng.max(1) as f64).sqrt()) as f32, e.db.sub)); }
        if f % 5 == 0 || f < 5 || std::env::var("DANCE_DV").map(|v| v == "all").unwrap_or(false) { let k = m.max(1e-9); println!("f{f:03} t {:.0} ms | 탄 재질 {nt}개(덩어리 {ng}, 풀림 {nl}) 중심 ({:.1},{:.1}) 평균 v ({:.1},{:.1}) m/s 최고 {tmax:.0}°C 둘레 최대 바람 ({:.1},{:.1}) m/s", e.sim_t * 1000.0, sx / k, sy / k, cells_to_ms((px / k) as f32, e.db.sub), cells_to_ms((py / k) as f32, e.db.sub), { let mut b = (0.0f32, 0.0f32); for ax in -4..=4 { for ay in -4..=4 { let a = e.air_at((sx / k) as f32 + ax as f32 * 4.0, (sy / k) as f32 + ay as f32 * 4.0); if a.vx * a.vx + a.vy * a.vy > b.0 * b.0 + b.1 * b.1 { b = (a.vx, a.vy); } } } cells_to_ms(b.0, e.db.sub) }, { let mut b = (0.0f32, 0.0f32); for ax in -4..=4 { for ay in -4..=4 { let a = e.air_at((sx / k) as f32 + ax as f32 * 4.0, (sy / k) as f32 + ay as f32 * 4.0); if a.vx * a.vx + a.vy * a.vy > b.0 * b.0 + b.1 * b.1 { b = (a.vx, a.vy); } } } cells_to_ms(b.1, e.db.sub) }); }
    }
}

/// PHYS_SPLIT_ACC=1 (+LED_DBG PHYS_SPLIT): 프레임 전체(모든 세부 단계) 물리 패스 힘 나눔 합과 실제 Δp(앞 프레임 끝 → 이 프레임 끝, 같은 자리 번호)를
/// 포탄 덩어리 / 둘레 3칸 결합 남은 낱개 강철 / 둘레 나머지(고정 빼고)로 나눠 찍는다. 실제 − 물리 나눔 = 장부·충격량·마찰·형상·그 밖 패스 몫
pub fn frame_split(e: &crate::engine::Engine, g: f32, prev: &[[f32; 4]], tag: &str) {
    let xf = e.read_xfer(); let np = xf.len() / 9; if np == 0 { return; }
    let d = &e.rb.data; let nn = e.rb.n.min(np).min(prev.len() / 8);
    let kk = cells_to_ms(1.0, e.db.sub) as f64 * 1e-3;
    let mut cells: std::collections::HashSet<(i32, i32)> = Default::default();
    for s in 0..nn { if (d[s * 8 + 2][0] - g).abs() > 0.5 { continue; } let p = d[s * 8]; for dx in -3..=3 { for dy in -3..=3 { cells.insert((p[0].floor() as i32 + dx, p[1].floor() as i32 + dy)); } } }
    // [실제 x,y, 결합 x,y, 고정·덩어리 x,y, 낱개 x,y, 줄임 x,y], 개수, 질량
    let mut t = [[0.0f64; 12]; 3]; let mut cnt = [0u32; 3]; let mut bad = 0;
    for s in 0..nn { let q = d[s * 8 + 1]; if q[0] < 0.5 { continue; } let r = d[s * 8 + 2]; let p = d[s * 8];
        let k = if (r[0] - g).abs() < 0.5 { 0 } else if !cells.contains(&(p[0].floor() as i32, p[1].floor() as i32)) || (r[1] as i32) & F_PIN != 0 { continue } else if r[0] < 0.5 && (r[1] as i32) & F_BROKEN == 0 && q[0] as usize == e.db.id("STEEL") { 1 } else { 2 };
        if prev[s * 8 + 1][0] != q[0] { bad += 1; continue; }
        let mm = e.db.table_mass(q[0] as usize) as f64; let v0 = prev[s * 8]; let v1 = p;
        t[k][0] += mm * (v1[2] - v0[2]) as f64; t[k][1] += mm * (v1[3] - v0[3]) as f64;
        let b5 = xf[5 * np + s]; let b4 = xf[4 * np + s];
        for j in 0..4 { t[k][2 + j] += b5[j] as f64; t[k][6 + j] += b4[j] as f64; } cnt[k] += 1; }
    let nm = ["탄 덩어리", "결합 낱개 강철", "둘레 그 밖"];
    let s: Vec<String> = (0..3).map(|k| { let v = &t[k]; let rest = |a: usize| v[a] - v[2 + a] - v[4 + a] - v[6 + a] - v[8 + a];
        format!("{}×{} 실제 ({:+.4},{:+.4}) 결합 ({:+.4},{:+.4}) 고정 ({:+.4},{:+.4}) 낱개 ({:+.4},{:+.4}) 덩어리 접촉+줄임 ({:+.4},{:+.4}) 나머지 ({:+.4},{:+.4})", nm[k], cnt[k], v[0] * kk, v[1] * kk, v[2] * kk, v[3] * kk, v[4] * kk, v[5] * kk, v[6] * kk, v[7] * kk, v[8] * kk, v[9] * kk, rest(0) * kk, rest(1) * kk) }).collect();
    println!("  {tag} 프레임 합 kg·m/s{}: {}", if bad > 0 { format!(" (번호 바뀜 {bad})") } else { String::new() }, s.join(" | "));
}

/// 바닥에 놓인 탄이 혼자 기어가는지 (PROBE=1 PROBE_SCENE=crawl): dance 노트북 켬 1번째처럼 구리 탄(덩어리 22×6, CRAWL_MAT)이 화면 아래 끝에
/// 놓이고 그 밑에 풀린(덩어리 0) 같은 재질 조각 CRAWL_N개(기본 1)가 깔린 상태를 처음부터 만든다. 조각 자리: 탄 왼끝에서 CRAWL_X칸(기본 5), CRAWL_DY(기본 0)
/// CRAWL_BR=1이면 조각에 깨짐 표시(F_BROKEN). CRAWL_FLOOR=재질이면 화면 끝 대신 고정 바닥 3줄. 15프레임마다 덩어리 중심·속도, 풀린 조각 자리
pub fn crawl(e: &mut crate::engine::Engine) {
    e.reset();
    // CRAWL_LOAD=파일(dance DANCE_SAVE로 저장한 것): 그 상태에서 이어 돌리며 탄 재질 덩어리(CRAWL_G, 없으면 가장 큰 탄 재질 덩어리)를 본다
    if let Ok(path) = std::env::var("CRAWL_LOAD") { return crawl_load(e, &path); }
    let (h, w) = (e.h as i32, e.w as i32);
    let bm = e.db.id(&std::env::var("CRAWL_MAT").unwrap_or("COPPER".into()));
    let mut ybot = h as f32;
    if let Ok(fm) = std::env::var("CRAWL_FLOOR") { let f = e.db.id(&fm); let gf = e.new_group(); for x in 0..w { for y in h - 3..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, f, SpawnOpt { group: gf, flags: F_PIN, ..Default::default() }); } } ybot = (h - 3) as f32; }
    let n = env("CRAWL_N", 1.0) as i32; let lx = env("CRAWL_X", 5.0); let dy = env("CRAWL_DY", 0.0);
    let x0 = (w / 2 - 11) as f32;
    // 풀린 조각: 바닥 바로 위. 탄은 그 위에 한 칸 떠서(조각 높이만큼) 놓인다
    let fl = if std::env::var("CRAWL_BR").is_ok() { F_BROKEN } else { 0 };
    for k in 0..n { e.spawn(x0 + lx + k as f32 + 0.5, ybot - 0.5 + dy, bm, SpawnOpt { group: 0.0, flags: fl, ..Default::default() }); }
    let lift = if n > 0 { 1.0 } else { 0.0 };
    let g = e.new_group();
    for i in 0..22 { for j in 0..6 { e.spawn(x0 + i as f32 + 0.5, ybot - lift - 6.0 + j as f32 + 0.5, bm, SpawnOpt { group: g, ..Default::default() }); } }
    let nf = env("CRAWL_NF", 240.0) as i32;
    let kk = cells_to_ms(1.0, e.db.sub);
    for f in 1..=nf {
        e.frame(true, false); e.read_sync();
        if f % 15 != 0 && f != 1 && f != 5 { continue; }
        let (mut m, mut sx, mut sy, mut vx, mut vy, mut ng) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64, 0);
        let mut loose: Vec<String> = Vec::new();
        for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize != bm { continue; } let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2];
            if (r[0] - g).abs() < 0.5 { m += 1.0; sx += p[0] as f64; sy += p[1] as f64; vx += p[2] as f64; vy += p[3] as f64; ng += 1; }
            else { loose.push(format!("({:.1},{:.1}) v({:+.2},{:+.2}) fl{}", p[0], p[1], p[2] * kk, p[3] * kk, r[1] as i32)); } }
        let m = m.max(1.0);
        println!("f{f:03} 덩어리 {ng} 중심 ({:.2},{:.2}) v ({:+.3},{:+.3}) m/s | 풀림 {}: {}", sx / m, sy / m, vx / m * kk as f64, vy / m * kk as f64, loose.len(), loose.join(" "));
    }
}

fn crawl_load(e: &mut crate::engine::Engine, path: &str) {
    let b = std::fs::read(path).expect("CRAWL_LOAD 파일"); if let Err(m) = crate::snapshot::decode(e, &b) { panic!("불러오기 실패 {m}"); }
    for _ in 0..2 { e.frame(false, false); } e.read_sync();
    // CRAWL_ERASE=x,y,r: 불러온 뒤 멈춘 채 지우개로 그 둘레 입자를 지운다 (풀린 조각·깔린 부스러기가 기어감에 필요한지 보기)
    if let Some(v) = std::env::var("CRAWL_ERASE").ok() { let a: Vec<f32> = v.split(',').filter_map(|t| t.parse().ok()).collect(); if a.len() == 3 { e.op.tool = 10; e.op.tp = [a[0], a[1]]; e.op.tr = a[2]; e.frame(false, false); e.op.tool = 0; e.frame(false, false); e.read_sync(); } }
    // CRAWL_ZERO=1: 불러온 뒤 모든 입자 속도를 0으로 (멈춘 더미가 혼자 다시 움직이기 시작하는지 = 공짜 힘인지, 그냥 미끄러짐이 안 멈추는지 가르기)
    if std::env::var("CRAWL_ZERO").is_ok() { let n = e.rb.n.min(e.high_water as usize); let mut d = e.rb.data[..n * 8].to_vec(); for s in 0..n { d[s * 8][2] = 0.0; d[s * 8][3] = 0.0; }
        // CRAWL_DROP=재질,재질: 그 재질 입자를 뺀다 (CRAWL_DROP_BR=1이면 깨진 것만)
        if let Ok(v) = std::env::var("CRAWL_DROP") { let ids: Vec<usize> = v.split(',').map(|t| e.db.id(t)).collect(); let br = std::env::var("CRAWL_DROP_BR").is_ok(); let mut k = 0;
            for s in 0..n { let q = d[s * 8 + 1]; if ids.contains(&(q[0] as usize)) && (!br || (d[s * 8 + 2][1] as i32) & F_BROKEN != 0) { for j in 0..8 { d[s * 8 + j] = [0.0; 4]; } k += 1; } } println!("뺀 입자 {k}"); }
        let gs = e.group_seq; e.load_state(&d, gs); e.frame(false, false); e.read_sync(); }
    let bm = e.db.id(&std::env::var("CRAWL_MAT").unwrap_or("COPPER".into()));
    let mut cnt: std::collections::BTreeMap<i64, usize> = Default::default();
    for s in 0..e.rb.n { if e.rb.data[s * 8 + 1][0] as usize == bm { *cnt.entry(e.rb.data[s * 8 + 2][0].round() as i64).or_default() += 1; } }
    let g = std::env::var("CRAWL_G").ok().and_then(|v| v.parse::<i64>().ok()).unwrap_or_else(|| cnt.iter().filter(|(k, _)| **k > 0).max_by_key(|(_, v)| **v).map(|(k, _)| *k).unwrap_or(0)) as f32;
    println!("불러옴 {path}: 탄 재질 덩어리별 수 {cnt:?}, 볼 덩어리 {g}");
    let nf = env("CRAWL_NF", 120.0) as i32; let kk = cells_to_ms(1.0, e.db.sub);
    for f in 1..=nf {
        let acc = std::env::var("PHYS_SPLIT_ACC").is_ok(); let prev = if acc { e.clear_xfer_dbg(); e.rb.data.clone() } else { vec![] };
        e.frame(true, false); e.read_sync();
        if acc { frame_split(e, g, &prev, &format!("f{f:03}")); }
        // XO_DBG에 64: 덩어리↔낱개 쌍 운동량 장부 (덩어리 쪽 용수철 / 낱개 쪽 용수철 / 낱개 마찰 / 낱개 상한 줄임 / 덩어리로 보낸 장부 / 덩어리가 받은 장부 / 깨진 덩어리 입자가 받은 장부)
        if std::env::var("XO_DBG").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0) & 64 != 0 { let a = e.aud_take(); let kk2 = cells_to_ms(1.0, e.db.sub) as f64;
            let nm = ["덩어리 용수철", "낱개 용수철", "낱개 마찰", "구역 낱개 phys Δp", "보낸 장부", "받은 장부", "구역 SPH 액체압", "구리 덩어리 phys Δp", "맞닿은 낱개 phys Δp", "구리 SPH(0이어야)", "구역 접촉 고리 합", "구리 dpE", "구역 낱개끼리 힘", "구역 낱개 충격량", "구역 부력(아르키메데스)", "구리 부력"];
            println!("  f{f:03} 쌍 장부 g·m/s: {}", (0..16).filter(|&k| !nm[k].is_empty()).map(|k| format!("{} ({:+.3},{:+.3})", nm[k], a[k] * kk2, a[16 + k] * kk2)).collect::<Vec<_>>().join(" "));
            println!("  f{f:03}   용수철 합 x {:+.3} · 마찰 {:+.3} · 보냄−받음 x {:+.3}", (a[0] + a[1]) * kk2, a[2] * kk2, (a[4] - a[5] - a[6]) * kk2); }
        if f % 15 != 0 && f != 1 && f != 5 && std::env::var("CRAWL_P").is_err() { continue; }
        let (mut m, mut sx, mut sy, mut vx, mut vy) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64); let mut loose: Vec<String> = Vec::new();
        for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize != bm { continue; } let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2];
            if (r[0] - g).abs() < 0.5 { m += 1.0; sx += p[0] as f64; sy += p[1] as f64; vx += p[2] as f64; vy += p[3] as f64; }
            else if r[0] < 0.5 { loose.push(format!("({:.1},{:.1}) v({:+.2},{:+.2}) fl{}", p[0], p[1], p[2] * kk, p[3] * kk, r[1] as i32)); } }
        if std::env::var("CRAWL_SPLIT").is_ok() { pass_split(e, g, &format!("f{f:03}")); }
        // CRAWL_NEAR=1: 덩어리 입자에서 1.2칸 안 다른 입자(재질·깃발별 수, 평균 속도, 평균 y)와 덩어리 밑줄 아래 2칸
        if std::env::var("CRAWL_NEAR").is_ok() { let bp: Vec<[f32; 2]> = (0..e.rb.n).filter(|&s| (e.rb.data[s * 8 + 2][0] - g).abs() < 0.5 && e.rb.data[s * 8 + 1][0] > 0.5).map(|s| [e.rb.data[s * 8][0], e.rb.data[s * 8][1]]).collect();
            let mut by: std::collections::BTreeMap<String, (usize, f64, f64, f64)> = Default::default();
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let r = e.rb.data[s * 8 + 2]; if (r[0] - g).abs() < 0.5 { continue; } let p = e.rb.data[s * 8];
                if !bp.iter().any(|b| (b[0] - p[0]).powi(2) + (b[1] - p[1]).powi(2) < 1.44) { continue; }
                let k = format!("{}{}{}", e.db.mats[q[0] as usize].name, if (r[1] as i32) & F_BROKEN != 0 { "(깨짐)" } else { "" }, if (r[1] as i32) & F_PIN != 0 { "(고정)" } else if r[0] > 0.5 { "(덩어리)" } else { "" });
                let en = by.entry(k).or_default(); en.0 += 1; en.1 += (p[2] * kk) as f64; en.2 += (p[3] * kk) as f64; en.3 += p[1] as f64; }
            println!("  닿은 것: {}", by.iter().map(|(k, v)| format!("{k}×{} v({:+.2},{:+.2}) y{:.1}", v.0, v.1 / v.0 as f64, v.2 / v.0 as f64, v.3 / v.0 as f64)).collect::<Vec<_>>().join(" · ")); }   // +LED_DBG=1 PHYS_SPLIT=1: 패스별·힘 종류별 Δp (dance DANCE_SPLIT과 같음)
        // CRAWL_P=1: 탄 둘레(x ±15칸, y 190 아래) 고정 아닌 입자 전체 Σm·v.x와 탄·나머지 몫, 바닥 끝(y > H−1)에 닿은 수: 전체가 바깥 힘 없이 빨라지는지
        if std::env::var("CRAWL_P").is_ok() { let cx = std::env::var("CRAWL_CX").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or((sx / m.max(1.0)) as f32); let hh = e.h as f32; let (mut pb, mut po, mut mo, mut nb) = (0.0f64, 0.0f64, 0.0f64, 0usize); let mut byk: std::collections::BTreeMap<String, (usize, f64)> = Default::default();
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2]; if (r[1] as i32) & F_PIN != 0 { continue; } if (p[0] - cx).abs() > 15.0 || p[1] < 190.0 { continue; }
                let mm = e.db.table_mass(q[0] as usize) as f64; let px = mm * (p[2] * kk) as f64; if (r[0] - g).abs() < 0.5 { pb += px; } else { po += px; mo += mm; let en = byk.entry(e.db.mats[q[0] as usize].name.clone()).or_default(); en.0 += 1; en.1 += px; } if p[1] > hh - 1.0 { nb += 1; let en = byk.entry(format!("바닥{}{}", e.db.mats[q[0] as usize].name, if (r[1] as i32) & F_BROKEN != 0 { "(깨짐)" } else { "" })).or_default(); en.0 += 1; en.1 += px; } }
            let mut cc: std::collections::HashMap<(i32, i32), u32> = Default::default(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; if (p[0] - cx).abs() > 15.0 || p[1] < 190.0 { continue; } *cc.entry((p[0].floor() as i32, p[1].floor() as i32)).or_default() += 1; }
            let (ovc, ovn) = cc.values().fold((0, 0), |a, &v| if v > 7 { (a.0 + 1, a.1 + v - 7) } else { a }); let mx = cc.values().max().copied().unwrap_or(0);
            { let (mut gx, mut gpx, mut npin) = (0.0f64, 0.0f64, 0usize); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2]; if (r[1] as i32) & F_PIN != 0 { if (p[0] - cx).abs() < 20.0 && p[1] > 185.0 { npin += 1; } continue; } let mm = e.db.table_mass(q[0] as usize) as f64; gx += mm * (p[2] * kk) as f64; if r[0] > 0.5 && (r[1] as i32) & F_BROKEN == 0 { gpx += mm * (p[2] * kk) as f64; } }
              print!("  전체 Σmv.x {gx:+.2} (그중 덩어리 {gpx:+.2}), 둘레 고정 {npin} |"); }
            print!("  넘친 칸 {ovc}(빠진 입자 {ovn}, 칸 최대 {mx}) ");
            println!("  Σmv.x 탄 {pb:+.2} 나머지 {po:+.2} (질량 {mo:.0}) 합 {:+.2} | 바닥 닿음 {nb} (H {hh}) | {}", pb + po, byk.iter().map(|(k, v)| format!("{k}×{} {:+.2}", v.0, v.1)).collect::<Vec<_>>().join(" ")); }
        let m = m.max(1.0);
        println!("f{f:03} 덩어리 {m} 중심 ({:.2},{:.2}) v ({:+.3},{:+.3}) m/s | 풀림 {}: {}", sx / m, sy / m, vx / m * kk as f64, vy / m * kk as f64, loose.len(), loose.join(" "));
    }
}
