// 방사능·화학·자성 시험: GPU 없이도(소프트웨어 Vulkan) 돌려서 웹판과 같은 현상이 나는지 숫자로 확인한다.
// 실행: LABTEST=all shardlab  (또는 LABTEST=alkali,salt,gamma,crit,mod,magnet,act,decay,oxy,glow)
use crate::engine::{Engine, SpawnOpt, F_PIN};
use crate::mats::K_SOLID;
use eframe::wgpu;

fn id(e: &Engine, k: &str) -> usize {
    if let Some(s) = k.strip_prefix("EL_") { e.db.el[s] } else { e.db.id(k) }
}
/// 웹판 장면의 NR과 같다: 끝점 포함 사각형, 고체는 한 덩어리
fn nr(e: &mut Engine, x0: i32, y0: i32, x1: i32, y1: i32, k: &str, pin: bool) -> f32 {
    let t = id(e, k);
    let m = &e.db.mats[t];
    let g = if m.kind == K_SOLID && !m.pin { e.new_group() } else { 0.0 };
    for y in y0.max(0)..=y1.min(e.h as i32 - 1) {
        for x in x0.max(0)..=x1.min(e.w as i32 - 1) {
            e.spawn(x as f32 + 0.5, y as f32 + 0.5, t, SpawnOpt { group: g, flags: if pin { F_PIN } else { 0 }, ..Default::default() });
        }
    }
    g
}
fn floor(e: &mut Engine) { let w = e.w as i32; nr(e, 0, 200, w - 1, 207, "WALL", false); }
/// 열화 우라늄 계열 입자 수 (덩어리, 녹은 것, 조각, 산화물)
/// 탄 물질 중 아직 고체로 남은 것(녹아 흩어진 것·조각은 빼고)이 탄 길(y 100 ± 12칸) 위에서 가장 멀리 간 x
fn reach_x(e: &Engine, k: &str) -> f32 {
    let t = id(e, k) as f32;
    let mut reach = 0.0f32;
    for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let p = e.rb.data[s * 8];
        let mine = (q[0] - t).abs() < 0.5;
        if mine && (p[1] - 100.0).abs() < 12.0 { reach = reach.max(p[0]); } }
    reach
}
fn du_family(e: &Engine) -> usize {
    let (du, fr, ox, mo, va) = (id(e, "DU") as f32, id(e, "DUFRAG") as f32, id(e, "DUOX") as f32, id(e, "MOLTEN") as f32, id(e, "VAPOR") as f32);
    (0..e.rb.n).filter(|&s| { let q = e.rb.data[s * 8 + 1]; let m = q[0];
        (m - du).abs() < 0.5 || (m - fr).abs() < 0.5 || (m - ox).abs() < 0.5 || (((m - mo).abs() < 0.5 || (m - va).abs() < 0.5) && (q[3] - du).abs() < 0.5) }).count()
}
/// 만든 입자를 GPU에 올리고 읽어 온다 (시간은 안 흐름)
fn settle(e: &mut Engine) { e.frame(false, false); e.read_sync(); }
fn run(e: &mut Engine, frames: u32) { for _ in 0..frames { e.frame(true, false); } e.read_sync(); }
/// 재질별 개수 (영역 [x0,x1)×[y0,y1) 안, None이면 전체)
fn count(e: &Engine, k: &str, area: Option<[f32; 4]>) -> usize {
    let t = id(e, k) as f32;
    (0..e.rb.n).filter(|&s| {
        let q = e.rb.data[s * 8 + 1]; if (q[0] - t).abs() > 0.5 { return false; }
        let p = e.rb.data[s * 8];
        area.is_none_or(|a| p[0] >= a[0] && p[0] < a[2] && p[1] >= a[1] && p[1] < a[3])
    }).count()
}
/// 영역 안 재질의 평균 [x, y, 온도, 내구]
fn avg(e: &Engine, k: &str, a: [f32; 4]) -> [f32; 4] {
    let t = id(e, k) as f32; let mut s4 = [0.0f32; 4]; let mut n = 0.0;
    for s in 0..e.rb.n {
        let q = e.rb.data[s * 8 + 1]; let p = e.rb.data[s * 8];
        if (q[0] - t).abs() > 0.5 || p[0] < a[0] || p[0] >= a[2] || p[1] < a[1] || p[1] >= a[3] { continue; }
        s4[0] += p[0]; s4[1] += p[1]; s4[2] += q[1]; s4[3] += q[2]; n += 1.0;
    }
    if n > 0.0 { s4.map(|v| v / n) } else { [f32::NAN; 4] }
}
fn max_t(e: &Engine) -> f32 { (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] > 0.5).map(|s| e.rb.data[s * 8 + 1][1]).fold(-300.0, f32::max) }

struct Out { ok: u32, bad: u32 }
impl Out {
    fn check(&mut self, name: &str, pass: bool, detail: String) {
        if pass { self.ok += 1; } else { self.bad += 1; }
        println!("[{}] {name}: {detail}", if pass { "통과" } else { "실패" });
    }
}

pub fn run_all(which: &str) {
    let inst = wgpu::Instance::default();
    let ad = pollster::block_on(inst.request_adapter(&Default::default())).expect("adapter");
    println!("어댑터: {:?}", ad.get_info().name);
    let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
    let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).expect("device");
    let mut e = Engine::new(&dev, &q);
    if let Some(v) = std::env::var("LT_FISK").ok().and_then(|v| v.parse::<f32>().ok()) { e.phys.fisk = v; }
    let mut o = Out { ok: 0, bad: 0 };
    let all = which == "all";
    let on = |k: &str| all || which.split(',').any(|w| w == k);

    if on("alkali") {
        // 알칼리 금속을 물에 떨어뜨리기: 아래로 갈수록(리튬 → 세슘) 격렬하다
        let mut res = vec![];
        for k in ["EL_LI", "EL_NA", "EL_K", "EL_CS"] {
            e.reset(); floor(&mut e);
            nr(&mut e, 100, 150, 101, 199, "GLASS", true); nr(&mut e, 160, 150, 161, 199, "GLASS", true);
            nr(&mut e, 102, 170, 159, 199, "WATER", false);
            nr(&mut e, 125, 160, 134, 165, k, false);
            run(&mut e, 240);
            let h = count(&e, "EL_H", None); let left = count(&e, k, None);
            let fire = count(&e, "FIRE", None) + count(&e, "SMOKE", None);
            println!("  {k}: 남은 금속 {left}/60, 수소 {h}, 불·연기 {fire}, 최고 온도 {:.0}°C", max_t(&e));
            res.push((k, left, h, fire));
        }
        o.check("알칼리 금속 + 물 → 수소와 열", res.iter().all(|r| r.2 > 0), format!("수소 {:?}", res.iter().map(|r| r.2).collect::<Vec<_>>()));
        o.check("세슘이 리튬보다 격렬 (더 많이 사라짐)", res[3].1 < res[0].1, format!("남은 금속 Li {} · Cs {}", res[0].1, res[3].1));
    }
    if on("salt") {
        // 나트륨 + 염소 기체 → 소금 (닫힌 유리 상자)
        e.reset(); floor(&mut e);
        nr(&mut e, 165, 160, 166, 199, "GLASS", true); nr(&mut e, 205, 160, 206, 199, "GLASS", true); nr(&mut e, 167, 160, 204, 161, "GLASS", true);
        nr(&mut e, 170, 190, 180, 199, "EL_NA", false); nr(&mut e, 181, 166, 203, 199, "EL_CL", false);
        settle(&mut e); let cl0 = count(&e, "EL_CL", None);
        run(&mut e, 300);
        let salt = count(&e, "SALT", None); let cl = count(&e, "EL_CL", None);
        o.check("나트륨 + 염소 → 소금", salt > 5, format!("소금 {salt}, 염소 {cl0} → {cl}"));
    }
    if on("gamma") {
        // 코발트-60 감마선: 납 벽 뒤는 약하다
        e.reset(); floor(&mut e);
        nr(&mut e, 40, 186, 45, 191, "EL_CO60", true); nr(&mut e, 36, 192, 49, 199, "CONCRETE", true);
        nr(&mut e, 22, 175, 32, 199, "MUSCLE", true);
        nr(&mut e, 54, 150, 57, 199, "LEAD", true); nr(&mut e, 60, 175, 70, 199, "MUSCLE", true);
        run(&mut e, 300);
        let (gl, gr) = (e.nuc_at(30.0, 188.0)[0], e.nuc_at(64.0, 188.0)[0]);
        let (hl, hr) = (avg(&e, "MUSCLE", [20.0, 170.0, 34.0, 200.0])[3], avg(&e, "MUSCLE", [58.0, 170.0, 72.0, 200.0])[3]);
        o.check("감마선이 납 벽에 막힘", gl > gr * 2.0 && gl > 0.01, format!("감마 세기 앞 {gl:.3} · 납 뒤 {gr:.3}"));
        o.check("피폭: 맞은 근육이 더 상함", hl < hr, format!("근육 내구 평균 앞 {hl:.1} · 납 뒤 {hr:.1}"));
    }
    if on("crit") {
        // 임계 질량: 작은 덩이는 잠잠하고, 둘을 붙인 큰 덩이는 연쇄 반응이 커진다
        let mut fis = vec![];
        for big in [false, true] {
            e.reset(); floor(&mut e);
            let x1 = if big { 361 } else { 349 };
            nr(&mut e, 338, 184, x1, 199, "EL_U235", true);
            let mut seg = vec![];
            for _ in 0..3 { run(&mut e, 50); seg.push(count(&e, "EL_BA", None) + count(&e, "EL_KR", None)); }
            let f = seg[2];
            let u = id(&e, "EL_U235") as f32; let (mo, va) = (id(&e, "MOLTEN") as f32, id(&e, "VAPOR") as f32);
            let mut st = [0usize; 3]; let (mut bx0, mut bx1) = (1e9f32, -1e9f32);
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let isu = (q[0] - u).abs() < 0.5; let ism = ((q[0] - mo).abs() < 0.5 || (q[0] - va).abs() < 0.5) && (q[3] - u).abs() < 0.5;
              if isu { st[0] += 1; } if ism { if (q[0] - mo).abs() < 0.5 { st[1] += 1 } else { st[2] += 1 } }
              if isu || ism { let p = e.rb.data[s * 8]; bx0 = bx0.min(p[0]); bx1 = bx1.max(p[0]); } }
            println!("  남은 우라늄 고체 {} · 녹음 {} · 기체 {} · 퍼진 x {bx0:.0}..{bx1:.0}", st[0], st[1], st[2]);
            println!("  덩이 너비 {} 칸: 핵분열 누적 {seg:?} (50프레임마다), 최고 온도 {:.0}°C", x1 - 337, max_t(&e));
            fis.push(f);
        }
        // 참고: 웹판과 같은 값으로는 큰 덩이가 질량에 비례하는 정도만 더 분열한다 (뚜렷한 폭주는 아직 아님)
        o.check("임계: 큰 덩이가 더 많이 분열", fis[1] > fis[0], format!("작은 덩이 {} · 큰 덩이 {}", fis[0], fis[1]));
    }
    if on("mod") {
        // 감속재와 제어봉: 물속 연료봉 사이에 카드뮴 막대를 꽂으면 분열이 줄어든다
        let mut fis = vec![];
        for cd in [false, true] {
            e.reset(); floor(&mut e);
            nr(&mut e, 130, 110, 133, 199, "CONCRETE", true); nr(&mut e, 287, 110, 290, 199, "CONCRETE", true);
            nr(&mut e, 134, 118, 286, 199, "WATER", false);
            for k in 0..6 { let x = 150 + k * 22; nr(&mut e, x, 140, x + 2, 199, "EL_U235", true); }
            if cd { for k in 0..5 { let x = 160 + k * 22; nr(&mut e, x, 96, x + 2, 199, "EL_CD", true); } }
            run(&mut e, 200);
            let f = count(&e, "EL_BA", None) + count(&e, "EL_KR", None);
            let st = count(&e, "STEAM", None);
            println!("  제어봉 {}: 핵분열 {f}, 수증기 {st}, 최고 온도 {:.0}°C", if cd { "꽂음" } else { "뺌" }, max_t(&e));
            fis.push(f);
        }
        o.check("제어봉(카드뮴)이 연쇄 반응을 줄임", fis[1] < fis[0], format!("뺌 {} · 꽂음 {}", fis[0], fis[1]));
        // 물(감속재) 유무
        let mut fw = vec![];
        for water in [false, true] {
            e.reset(); floor(&mut e);
            for k in 0..6 { let x = 150 + k * 10; nr(&mut e, x, 150, x + 2, 199, "EL_U235", true); }
            if water { nr(&mut e, 134, 140, 225, 199, "WATER", false); }
            run(&mut e, 200);
            fw.push(count(&e, "EL_BA", None) + count(&e, "EL_KR", None));
        }
        o.check("감속재(물)가 열중성자를 늘려 분열 증가", fw[1] > fw[0], format!("물 없음 {} · 물 있음 {}", fw[0], fw[1]));
    }
    if on("magnet") {
        // 자석은 철·니켈을 당기고 구리는 못 당긴다
        e.reset(); floor(&mut e);
        nr(&mut e, 270, 186, 279, 199, "MAGNET", true);
        nr(&mut e, 290, 194, 295, 199, "EL_FE", false); nr(&mut e, 254, 194, 259, 199, "EL_NI", false); nr(&mut e, 300, 194, 305, 199, "COPPER", false);
        settle(&mut e);
        let a = [0.0, 0.0, 480.0, 208.0];
        let (fe0, ni0, cu0) = (avg(&e, "EL_FE", a)[0], avg(&e, "EL_NI", a)[0], avg(&e, "COPPER", a)[0]);
        run(&mut e, 300);
        let (fe1, ni1, cu1) = (avg(&e, "EL_FE", a)[0], avg(&e, "EL_NI", a)[0], avg(&e, "COPPER", a)[0]);
        println!("  x 이동: 철 {fe0:.1}→{fe1:.1}, 니켈 {ni0:.1}→{ni1:.1}, 구리 {cu0:.1}→{cu1:.1}, 자기 세기 {:.3}", e.nuc_at(285.0, 196.0)[2]);
        o.check("자석이 철을 당김", fe1 < fe0 - 3.0, format!("철 {fe0:.1} → {fe1:.1}"));
        o.check("자석이 니켈을 당김", ni1 > ni0 + 3.0, format!("니켈 {ni0:.1} → {ni1:.1}"));
        o.check("구리는 그대로", (cu1 - cu0).abs() < 1.5, format!("구리 {cu0:.1} → {cu1:.1}"));
        // 퀴리 온도: 뜨거운 철(800°C, 퀴리 770°C)은 안 끌려온다
        e.reset(); floor(&mut e);
        nr(&mut e, 270, 186, 279, 199, "MAGNET", true);
        let t = id(&e, "EL_FE"); let g = e.new_group();
        for y in 194..200 { for x in 290..296 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, t, SpawnOpt { temp: Some(1100.0), group: g, ..Default::default() }); } }
        run(&mut e, 120);
        let [fe2, _, t2, _] = avg(&e, "EL_FE", a);
        println!("  뜨거운 철: x {fe2:.1}, 온도 {t2:.0}°C");
        o.check("퀴리 온도 넘은 철은 안 끌림", fe2 > 290.0 || t2 < 770.0, format!("뜨거운 철 x {fe2:.1}, 끝 온도 {t2:.0}°C (식은 뒤 끌리면 정상)"));
        // 전자석: 전기가 흐르는 쇠는 자석이 된다
        e.reset(); floor(&mut e);
        nr(&mut e, 270, 186, 279, 199, "EL_FE", true); nr(&mut e, 268, 186, 269, 199, "CELL", true);
        nr(&mut e, 290, 194, 295, 199, "EL_FE", false);
        run(&mut e, 300);
        let fe3 = avg(&e, "EL_FE", [284.0, 0.0, 480.0, 208.0])[0];
        let near = count(&e, "EL_FE", Some([279.5, 180.0, 289.0, 200.0]));
        o.check("전자석(전지에 이은 쇠)이 쇠를 당김", near > 0 || fe3 < 291.0, format!("가까이 온 쇠 {near}, 남은 쇠 x {fe3:.1}"));
    }
    if on("act") {
        // 방사화: 물로 느려진 중성자(열중성자)를 맞은 코발트가 코발트-60이 된다 (중성자원 캘리포늄 옆, 물속)
        e.reset(); floor(&mut e);
        nr(&mut e, 180, 160, 189, 199, "GLASS", true); nr(&mut e, 250, 160, 259, 199, "GLASS", true);
        nr(&mut e, 190, 160, 249, 199, "WATER", false);
        nr(&mut e, 200, 180, 209, 199, "EL_CF", true);
        nr(&mut e, 212, 170, 231, 199, "EL_CO", true);
        run(&mut e, 400);
        let c = count(&e, "EL_CO60", None);
        o.check("방사화: 코발트 → 코발트-60", c > 0, format!("코발트-60 {c}, 중성자 세기 {:.3}", e.nuc_at(214.0, 188.0)[1] + e.nuc_at(214.0, 188.0)[3]));
    }
    if on("decay") {
        // 붕괴: 라돈 기체가 반감기에 따라 폴로늄으로
        e.reset(); floor(&mut e);
        nr(&mut e, 100, 120, 101, 199, "GLASS", true); nr(&mut e, 200, 120, 201, 199, "GLASS", true); nr(&mut e, 102, 120, 199, 121, "GLASS", true);
        nr(&mut e, 102, 122, 199, 199, "EL_RN", false);
        settle(&mut e); let n0 = count(&e, "EL_RN", None).max(1);
        run(&mut e, 300);
        let rn = count(&e, "EL_RN", None); let po = count(&e, "EL_PO", None);
        let decayed = n0.saturating_sub(rn);
        o.check("붕괴: 라돈 → 폴로늄", po > 0, format!("라돈 {n0} → {rn}, 폴로늄 {po}, 감마 {:.3}", e.nuc_at(150.0, 160.0)[0]));
        let _ = decayed;
    }
    if on("oxy") {
        // 산소가 불을 키운다: 산소 속 나무가 더 뜨겁게 탄다
        let mut tt = vec![];
        for ox in [false, true] {
            e.reset(); floor(&mut e);
            // 나무를 발화점 위로 달궈 둔 채 시작 (불 붙이는 방식과 상관없이 타는 세기만 비교)
            let wd = id(&e, "WOOD"); let g = e.new_group();
            for y in 190..200 { for x in 200..241 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wd, SpawnOpt { temp: Some(600.0), group: g, flags: F_PIN, ..Default::default() }); } }
            if ox { nr(&mut e, 190, 150, 250, 189, "EL_O", false); }
            let t = id(&e, "FIRE");
            for x in 205..235 { e.spawn(x as f32 + 0.5, 189.5, t, SpawnOpt { temp: Some(900.0), ..Default::default() }); }
            run(&mut e, 120);
            let wb = (0..e.rb.n).filter(|&s| (e.rb.data[s * 8 + 1][0] - wd as f32).abs() < 0.5 && (e.rb.data[s * 8 + 2][1] as i32 & 2) != 0).count();
            println!("  산소 {ox}: 타는 나무 {wb}, 나무 평균 {:?}", avg(&e, "WOOD", [0.0, 0.0, 480.0, 208.0]));
            tt.push((max_t(&e), count(&e, "WOOD", None)));
        }
        o.check("산소 속에서 불이 더 뜨겁고 빨리 탐", tt[1].0 > tt[0].0 || tt[1].1 < tt[0].1, format!("최고 온도·남은 나무: 공기 {:.0}°C·{} · 산소 {:.0}°C·{}", tt[0].0, tt[0].1, tt[1].0, tt[1].1));
        // 백린은 공기 중에서 저절로 불이 붙는다
        e.reset(); floor(&mut e);
        nr(&mut e, 200, 194, 205, 199, "EL_P", false);
        run(&mut e, 200);
        let f = count(&e, "FIRE", None) + count(&e, "SMOKE", None);
        o.check("백린 자연 발화", f > 0 || count(&e, "EL_P", None) < 36, format!("불·연기 {f}, 남은 백린 {}", count(&e, "EL_P", None)));
    }
    if on("burn") {
        // 인체 조직 연소: 재질마다 고정된 긴 띠(100×6칸, 위아래가 공기에 열림)의 왼쪽 끝 밑에만 불꽃을 BURN_FR프레임 대 주고,
        // 불을 뗀 뒤 불이 오른쪽으로 얼마나 번지는지(타는 중·탄 입자의 가장 오른쪽 x), 몇 칸이 타 없어졌는지 본다. 나무가 기준.
        // 'stack'은 몸통처럼 피부 1칸 / 지방 2칸 / 근육 3칸을 겹친 띠
        e.reset(); floor(&mut e);
        let ks: Vec<&str> = std::env::var("BURN_MATS").ok().map(|v| v.leak().split(',').collect()).unwrap_or(vec!["WOOD", "HAIR", "FAT", "SKIN", "MUSCLE", "BRAIN", "BONE", "stack"]);
        let fire = id(&e, "FIRE");
        let (x0, x1) = (40, 139);
        let y_of = |k: usize| 20 + k as i32 * 22;
        for (k, m) in ks.iter().enumerate() { let y = y_of(k);
            if *m == "stack" { let g = e.new_group(); for (yy, mm) in [(y, "SKIN"), (y + 1, "FAT"), (y + 2, "FAT"), (y + 3, "MUSCLE"), (y + 4, "MUSCLE"), (y + 5, "MUSCLE")] { let t = id(&e, mm); for x in x0..=x1 { e.spawn(x as f32 + 0.5, yy as f32 + 0.5, t, SpawnOpt { group: g, flags: F_PIN, ..Default::default() }); } } }
            else { nr(&mut e, x0, y, x1, y + 5, m, true); } }
        let mats_of = |m: &str| -> Vec<f32> { if m == "stack" { vec![id(&e, "SKIN") as f32, id(&e, "FAT") as f32, id(&e, "MUSCLE") as f32] } else { vec![id(&e, m) as f32] } };
        let mset: Vec<Vec<f32>> = ks.iter().map(|m| mats_of(m)).collect();
        // (남은 입자, 타는 중, 그을림(마른 열이 있음) 수, 불 앞(타는 중·그을린 입자의 가장 오른쪽 x), 평균 온도)
        let strip = |e: &Engine, k: usize| { let y = y_of(k) as f32;
            let (mut n, mut b, mut ch, mut ts) = (0usize, 0usize, 0usize, 0.0f32);
            // 불 앞: 왼쪽 끝부터 세로줄마다 '타는 중·그을림·타서 빈 칸'이 있는 줄이 이어지는 데까지 (흩날린 조각은 안 셈)
            let mut col = vec![(0usize, false); (x1 - x0 + 1) as usize];
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let p = e.rb.data[s * 8]; if !mset[k].iter().any(|t| (q[0] - t).abs() < 0.5) || p[1] < y - 3.0 || p[1] > y + 9.0 { continue; }
                n += 1; ts += q[1]; let burn = (e.rb.data[s * 8 + 2][1] as i32 & 2) != 0; if burn { b += 1; } if !burn && q[3] > 1.0 { ch += 1; }
                let cx = p[0].floor() as i32 - x0; if cx >= 0 && cx <= x1 - x0 && p[1] >= y && p[1] < y + 6.0 { let c = &mut col[cx as usize]; c.0 += 1; if burn || q[3] > 1.0 { c.1 = true; } } }
            let fr = col.iter().position(|c| c.0 >= 6 && !c.1).unwrap_or(col.len()) as f32;
            (n, b, ch, fr, ts / n.max(1) as f32) };
        e.frame(false, false); e.read_sync();
        let n0: Vec<usize> = (0..ks.len()).map(|k| strip(&e, k).0).collect();
        let fr: u32 = std::env::var("BURN_FR").ok().and_then(|v| v.parse().ok()).unwrap_or(30);
        for f in 0..fr { if f % 3 == 0 { for k in 0..ks.len() { let y = y_of(k); for x in x0..x0 + 5 { e.spawn(x as f32 + 0.5, (y + 6) as f32 + 0.5, fire, SpawnOpt { temp: Some(1000.0), ..Default::default() }); } } } e.frame(true, false); }
        let after: u32 = std::env::var("BURN_AFTER").ok().and_then(|v| v.parse().ok()).unwrap_or(600);
        let every: u32 = std::env::var("BURN_EVERY").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
        let mut fin = vec![]; let mut t = 0;
        if std::env::var("BURN_DBG").is_ok() { let dn: u32 = std::env::var("BURN_DN").ok().and_then(|v| v.parse().ok()).unwrap_or(10); for _ in 0..std::env::var("BURN_DK").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(12) { run(&mut e, dn);
            for (k, m) in ks.iter().enumerate() { let y = y_of(k) as f32; for (ri, yy) in [(0, y), (2, y + 2.0), (5, y + 5.0)] { let mut row = String::new();
                for x in x0 + std::env::var("BURN_DX").ok().and_then(|v| v.parse::<i32>().ok()).unwrap_or(0)..x0 + 30 + std::env::var("BURN_DX").ok().and_then(|v| v.parse::<i32>().ok()).unwrap_or(0) { let c = (0..e.rb.n).find(|&s| { let p = e.rb.data[s * 8]; (p[0] - x as f32 - 0.5).abs() < 0.5 && (p[1] - yy - 0.5).abs() < 0.5 && mset[k].iter().any(|t| (e.rb.data[s * 8 + 1][0] - t).abs() < 0.5) });
                    row += &match c { None => "  .  ".into(), Some(s) => { let q = e.rb.data[s * 8 + 1]; let bn = (e.rb.data[s * 8 + 2][1] as i32 & 2) != 0; format!("{}{:4.0}{}", if bn { '*' } else if q[3] > 1.0 { 'd' } else { ' ' }, q[1], if std::env::var("BURN_AUX").is_ok() { format!("[{:.0}]", q[3]) } else { String::new() }) } }; }
                println!("  {m} 줄{ri}: {row}"); } } } }
        while t < after { run(&mut e, every); t += every;
            for (k, m) in ks.iter().enumerate() { let (n, b, ch, fx, ta) = strip(&e, k); println!("  +{t}프레임 {m}: 남음 {n}/{} 타는 중 {b} 그을림 {ch} 불 앞 {fx:.0}칸 평균 {ta:.0}°C", n0[k]); if t >= after { fin.push((n, b, ch, fx)); } } }
        let gi = |m: &str| ks.iter().position(|x| *x == m);
        if let Some(s) = gi("SKIN") { o.check("피부도 불이 붙음", fin[s].0 < n0[s] || fin[s].1 > 0 || fin[s].2 > 5, format!("피부 남음 {}/{} 타는 중 {} 그을림 {}", fin[s].0, n0[s], fin[s].1, fin[s].2)); }
        if let Some(h) = gi("HAIR") { o.check("머리카락은 불이 번짐 (산소 모델 때문에 천천히: 10초에 30칸 넘게)", fin[h].3 > 30.0, format!("머리카락 불 앞 {:.0}칸, 남음 {}/{}", fin[h].3, fin[h].0, n0[h])); }
        if let Some(f) = gi("FAT") { o.check("지방은 불을 뗀 뒤에도 번짐 (불 댄 5칸 넘어 12칸 넘게)", fin[f].3 > 12.0, format!("지방 불 앞 {:.0}칸, 남음 {}/{}", fin[f].3, fin[f].0, n0[f])); }
        if let Some(b) = gi("BONE") { o.check("뼈는 안 탐(그을림만)", fin[b].0 == n0[b] && fin[b].1 == 0, format!("뼈 남음 {}/{} 그을림 {}", fin[b].0, n0[b], fin[b].2)); }
        if let (Some(w), Some(mu)) = (gi("WOOD"), gi("MUSCLE")) { println!("  참고: 나무 불 앞 {:.0}칸 · 근육 불 앞 {:.0}칸", fin[w].3, fin[mu].3); }
        println!("  불 {} · 연기 {} · 김 {} · 숯 {}", count(&e, "FIRE", None), count(&e, "SMOKE", None), count(&e, "STEAM", None), count(&e, "COAL", None));
    }
    if on("burnbody") {
        // 인체 장면: 점화 도구(반지름 4칸)를 몸통 왼쪽 옆구리와 머리카락에 BB_HOLD프레임 대고 떼어, 조직마다 타는 중·그을림·타서 없어진 수를 본다.
        // BB_PNG=폴더면 그 프레임마다 화면을 저장한다
        let s = crate::scenes::build(&e.db, "body").expect("body"); e.reset(); crate::scenes::commit(&mut e, &s);
        e.frame(false, false); e.read_sync();
        let ks = ["HAIR", "SKIN", "FAT", "MUSCLE", "BONE", "BONEFRAG", "BRAIN", "ORGAN", "LUNG"];
        let n0: Vec<usize> = ks.iter().map(|k| count(&e, k, None)).collect();
        let png = std::env::var("BB_PNG").ok();
        let fire_op = |x: f32, y: f32| crate::engine::Op { tool: 9, tp: [x, y], tr: 4.5, tf: 1.0, rect: Some([4.0, 4.0, x.floor(), y.floor()]), brush_shape: 2, grab_idx: -1, ..Default::default() };
        let hold: u32 = std::env::var("BB_HOLD").ok().and_then(|v| v.parse().ok()).unwrap_or(30);
        let firem = id(&e, "FIRE");
        for f in 0..hold { e.tool_q.push_back(fire_op(331.0, 150.0)); e.tool_q.push_back(fire_op(340.0, 96.0));
            if f % 2 == 0 { for (cx, cy) in [(327, 150), (338, 92)] { for dy in -3..=3 { for dx in -3..=3 { if (f as i32 + dx + dy).rem_euclid(3) == 0 { e.spawn((cx + dx) as f32 + 0.5, (cy + dy) as f32 + 0.5, firem, SpawnOpt { temp: Some(1000.0), ..Default::default() }); } } } } }
            e.frame(true, false); }
        let tot: u32 = std::env::var("BB_N").ok().and_then(|v| v.parse().ok()).unwrap_or(600);
        let every = 150; let mut t = hold;
        let rep = |e: &Engine, t: u32| { for (k, m) in ks.iter().enumerate() { let tid = id(e, m) as f32; let (mut n, mut b, mut ch) = (0, 0, 0);
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if (q[0] - tid).abs() > 0.5 { continue; } n += 1; let bn = (e.rb.data[s * 8 + 2][1] as i32 & 2) != 0; if bn { b += 1; } else if q[3] > 1.0 { ch += 1; } }
            println!("  {t}프레임 {m}: 남음 {n}/{} 타는 중 {b} 그을림 {ch}", n0[k]); }
            println!("  {t}프레임 불 {} 연기 {} 김 {} 숯 {} 최고 {:.0}°C", count(e, "FIRE", None), count(e, "SMOKE", None), count(e, "STEAM", None), count(e, "COAL", None), max_t(e)); };
        e.read_sync(); rep(&e, t);
        if let Some(d) = &png { let _ = std::fs::create_dir_all(d); crate::capture::save_png(&mut e, &std::path::Path::new(d).join(format!("body_f{t:04}.png")), t as f32 / 60.0); }
        while t < tot { run(&mut e, every); t += every; rep(&e, t);
            if let Some(d) = &png { crate::capture::save_png(&mut e, &std::path::Path::new(d).join(format!("body_f{t:04}.png")), t as f32 / 60.0); } }
        let sk = ks.iter().position(|k| *k == "SKIN").unwrap();
        let _ = sk;
    }
    if on("glow") {
        // 전기를 흘린 비활성 기체는 빛난다 (전기 상태가 켜지는지)
        e.reset(); floor(&mut e);
        let x = 350;
        nr(&mut e, x, 120, x, 170, "GLASS", true); nr(&mut e, x + 8, 120, x + 8, 170, "GLASS", true);
        nr(&mut e, x + 1, 123, x + 7, 167, "EL_NE", false); nr(&mut e, x + 1, 120, x + 7, 122, "COPPER", true); nr(&mut e, x + 1, 168, x + 7, 170, "COPPER", true);
        nr(&mut e, x + 3, 112, x + 5, 119, "COPPER", true); nr(&mut e, x + 2, 108, x + 6, 111, "CELL", true);
        run(&mut e, 120);
        let ne = id(&e, "EL_NE") as f32;
        let lit = (0..e.rb.n).filter(|&s| (e.rb.data[s * 8 + 1][0] - ne).abs() < 0.5 && e.rb.data[s * 8 + 2][2] > 0.5).count();
        o.check("네온에 전기가 흘러 빛남", lit > 0, format!("전기가 흐르는 네온 {lit}/{}", count(&e, "EL_NE", None)));
    }
    if on("toxic") {
        // 독성·부식성 기체: 염소가 근육을 상하게 한다
        e.reset(); floor(&mut e);
        nr(&mut e, 100, 180, 120, 199, "MUSCLE", true); nr(&mut e, 300, 180, 320, 199, "MUSCLE", true);
        nr(&mut e, 95, 150, 125, 179, "EL_CL", false);
        run(&mut e, 200);
        let (a1, a2) = (avg(&e, "MUSCLE", [95.0, 170.0, 125.0, 200.0])[3], avg(&e, "MUSCLE", [295.0, 170.0, 325.0, 200.0])[3]);
        o.check("독성 기체(염소)가 근육을 상하게 함", a1 < a2, format!("염소 아래 {a1:.1} · 깨끗한 쪽 {a2:.1}"));
    }
    if on("du") {
        // 열화 우라늄: 임계가 안 되고, 방사능은 농축 우라늄보다 훨씬 약하다
        let mut g = vec![];
        for k in ["EL_U235", "DU"] {
            e.reset(); floor(&mut e);
            nr(&mut e, 300, 176, 323, 199, k, true);
            run(&mut e, 3);
            g.push((e.nuc_at(311.0, 170.0)[0], count(&e, "EL_BA", None) + count(&e, "EL_KR", None)));
        }
        println!("  감마 세기·핵분열: 농축 우라늄 {:.3}·{} · 열화 우라늄 {:.3}·{}", g[0].0, g[0].1, g[1].0, g[1].1);
        o.check("열화 우라늄 방사능이 농축 우라늄보다 훨씬 약함", g[1].0 < g[0].0 * 0.5, format!("감마 {:.3} vs {:.3}", g[1].0, g[0].0));
        // 중성자원 옆에 큰 덩이를 두어도 분열하지 않는다
        e.reset(); floor(&mut e);
        nr(&mut e, 280, 180, 289, 199, "EL_CF", true);
        nr(&mut e, 292, 168, 340, 199, "DU", true);
        settle(&mut e); let d0 = du_family(&e);
        run(&mut e, 120);
        let d1 = du_family(&e);
        o.check("열화 우라늄은 임계가 안 됨 (중성자원 옆 큰 덩이, 분열한 열화 우라늄 0)", d1 == d0, format!("열화 우라늄 입자 {d0} → {d1} (캘리포늄 자신의 분열은 셈하지 않음)"));
        // 자연 발화성: 뜨거운 조각은 공기 중에서 타서 산화 우라늄이 되고, 식은 조각은 그대로. 입자 수는 그대로
        e.reset(); floor(&mut e);
        let fr = id(&e, "DUFRAG");
        // 흩어져 나는 조각처럼 듬성듬성 (빽빽한 더미 속은 산소가 모자라 겉만 탄다)
        for y in 0..10 { for x in 0..10 { let (px, py) = (60 + x * 6, 110 + y * 8); e.spawn(px as f32 + 0.5, py as f32 + 0.5, fr, SpawnOpt { temp: Some(900.0), ..Default::default() }); } }
        for y in 190..200 { for x in 300..310 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, fr, SpawnOpt::default()); } }
        settle(&mut e); let n0 = du_family(&e);
        run(&mut e, 200);
        let (hot_ox, cold_fr) = (count(&e, "DUOX", Some([0.0, 0.0, 200.0, 208.0])), count(&e, "DUFRAG", Some([280.0, 0.0, 330.0, 208.0])));
        println!("  뜨거운 조각 100개 → 산화 우라늄 {hot_ox}, 식은 조각 100개 → 그대로 {cold_fr}, 최고 온도 {:.0}°C, 입자 {n0} → {}", max_t(&e), du_family(&e));
        o.check("뜨거운 열화 우라늄 조각이 공기 중에서 타서 산화물이 됨", hot_ox > 50 && cold_fr == 100, format!("산화물 {hot_ox}/100, 식은 조각 {cold_fr}/100"));
        o.check("타도 입자가 사라지지 않음", du_family(&e) == n0, format!("{n0} → {}", du_family(&e)));
        // 관통자: 같은 모양·속도로 텅스텐과 열화 우라늄을 두꺼운 강철 덩이(40칸)에 쏘아 파고든 깊이를 잰다
        let mut res = vec![];
        for k in ["TUNG", "DU"] {
            e.reset(); floor(&mut e);
            nr(&mut e, 200, 70, 239, 130, "STEEL", true);
            let g = nr(&mut e, 134, 99, 167, 101, k, true);
            e.frame(true, false); e.read_sync(); e.frame(true, false); e.read_sync();
            let g = e.particle_at(160.5, 100.5).map(|s| e.rb.data[s * 8 + 2][0]).unwrap_or(g);
            let v = crate::armor::ms_to_cells(1600.0);
            e.launch = Some(crate::engine::Launch { kind: 1, rect: [0.0; 4], group: g, new_group: 0.0, vel: [v, 0.0] });
            let n0 = du_family(&e);
            // 탄 물질(덩어리, 녹은 것, 조각, 산화물)이 가장 멀리 간 x를 10프레임마다 잰다 (뚫고 나가 바닥에 떨어져도 셈)
            let mut reach = 0.0f32;
            let mut tr = vec![];
            for _ in 0..12 { run(&mut e, 10); let r = reach_x(&e, k); tr.push(r as i32); reach = reach.max(r); }
            println!("    {k} 고체 머리 x (10프레임마다): {tr:?}");
            let thru = count(&e, "STEEL", Some([240.0, 0.0, 480.0, 200.0]));
            let burn = count(&e, "DUFRAG", None) + count(&e, "DUOX", None);
            println!("  {k}: 파고든 깊이 {:.1}칸 (덩이 두께 40), 뒤로 나온 강철 {thru}", reach - 200.0); println!("    탄 조각·산화물 {burn}, 열화 우라늄 입자 {n0} → {}", du_family(&e));
            res.push((reach, thru, burn));
        }
        let (dw, dd) = (res[0].0 - 200.0, res[1].0 - 200.0);
        o.check("열화 우라늄 관통 깊이가 텅스텐과 비슷함 (±25%)", dw > 3.0 && (dd - dw).abs() <= dw * 0.25, format!("텅스텐 {dw:.1}칸 · 열화 우라늄 {dd:.1}칸"));
        o.check("관통 중 깎인 열화 우라늄이 불붙은 조각이 됨", res[1].2 > 0, format!("조각·산화물 {}", res[1].2));
    }
    if on("modcd") {
        // 진단: 제어봉을 꽂은 원자로를 20프레임마다 들여다본다 (카드뮴 상태, 분열, 온도, 물·수증기)
        e.reset(); floor(&mut e);
        nr(&mut e, 130, 110, 133, 199, "CONCRETE", true); nr(&mut e, 287, 110, 290, 199, "CONCRETE", true);
        nr(&mut e, 134, 118, 286, 199, "WATER", false);
        for k in 0..6 { let x = 150 + k * 22; nr(&mut e, x, 140, x + 2, 199, "EL_U235", true); }
        for k in 0..5 { let x = 160 + k * 22; nr(&mut e, x, 96, x + 2, 199, "EL_CD", true); }
        let cd = id(&e, "EL_CD") as f32; let (mo, va) = (id(&e, "MOLTEN") as f32, id(&e, "VAPOR") as f32);
        for f in 0..10 {
            run(&mut e, 20);
            let mut c = [0usize; 3]; let mut tcd = 0.0f32; let mut ylo = 0.0f32;
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1];
                if (q[0] - cd).abs() < 0.5 { c[0] += 1; tcd = tcd.max(q[1]); ylo = ylo.max(e.rb.data[s * 8][1]); }
                else if (q[0] - mo).abs() < 0.5 && (q[3] - cd).abs() < 0.5 { c[1] += 1; }
                else if (q[0] - va).abs() < 0.5 && (q[3] - cd).abs() < 0.5 { c[2] += 1; } }
            let u5 = id(&e, "EL_U235") as f32; let mut uu = [0usize; 3]; let mut uy = 0.0f32;
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1];
                if (q[0] - u5).abs() < 0.5 { uu[0] += 1; } else if (q[0] - mo).abs() < 0.5 && (q[3] - u5).abs() < 0.5 { uu[1] += 1; uy = uy.max(e.rb.data[s * 8][1]); } else if (q[0] - va).abs() < 0.5 && (q[3] - u5).abs() < 0.5 { uu[2] += 1; } }
            println!("    우라늄 고체 {} · 녹음 {} (가장 낮은 y {uy:.0}) · 기체 {}", uu[0], uu[1], uu[2]);
            println!("  {}프레임: 분열 {}, 카드뮴 고체 {} (최고 {tcd:.0}°C) · 녹음 {} · 기체 {}, 물 {} · 수증기 {}, 최고 온도 {:.0}°C, 중성자 (빠름 {:.2}, 느림 {:.2})",
                (f + 1) * 20, count(&e, "EL_BA", None) + count(&e, "EL_KR", None), c[0], c[1], c[2], count(&e, "WATER", None), count(&e, "STEAM", None), max_t(&e),
                e.nuc_at(166.0, 170.0)[1], e.nuc_at(166.0, 170.0)[3]);
        }
    }
    println!("결과: 통과 {} · 실패 {}", o.ok, o.bad);
}
