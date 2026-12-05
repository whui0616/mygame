// 상변화·열전달 시험: 장면을 넣고 돌리며 증기 생성 온도, 용암 높이, 총 열에너지를 본다.
// 실행: PROBE=1 PROBE_SCENE=scene:lava ./shardlab  (PROBE_N=프레임 수, 기본 300)
//       cargo test --release phase -- --nocapture  (소프트웨어 GPU면 mesa-vulkan-drivers)
use crate::engine::Engine;
use crate::mats::MatDb;

const L_VAP: f32 = 2257.0;
const L_FUS: f32 = 306.0;

/// phys.wgsl heatC0/heatC와 같은 값 (입자 하나의 열용량, J/K)
pub fn heat_c(db: &MatDb, m: usize, aux: f32) -> f32 {
    let id = |k: &str| db.ids.get(k).copied().unwrap_or(usize::MAX);
    let mut m = m;
    if m == id("MOLTEN") { let o = aux.round() as i64; m = if o > 0 && (o as usize) < db.mats.len() { o as usize } else { id("STONE") }; }
    let tbl = [("WATER", 4.18), ("BRINE", 4.0), ("BLOOD", 3.8), ("ICE", 1.93), ("SNOW", 0.6), ("STEAM", 2.0), ("STONE", 2.4), ("STEEL", 3.9), ("METAL", 3.9),
        ("COPPER", 3.45), ("LEAD", 1.45), ("ALUM", 2.4), ("GLASS", 2.1), ("SAND", 1.3), ("WOOD", 1.0), ("OIL", 1.7)];
    for (k, c) in tbl { if m == id(k) { return c; } }
    let bio = |k: &str| id(k) == m;
    let lo = id("BIO2_LO"); let hi = id("BIO2_HI");
    if (m >= id("SKIN") && m <= id("BRAIN")) || (m >= lo && m <= hi) || bio("BONEFRAG") || bio("GEL") {
        // 인체 조직: 밀도 × 비열 (common.wgsl bioHC와 같은 값)
        let cp = if bio("FAT") { 2.4 } else if bio("BONE") || bio("BONEFRAG") || bio("DENTIN") { 1.3 } else if bio("ENAMEL") { 0.75 } else if bio("GEL") { 3.7 } else { 3.5 };
        return db.table_mass(m) * cp;
    }
    if db.mats[m].kind >= 4 { return 1.0; }
    (db.table_mass(m) * 0.8).clamp(0.5, 3.8)
}

#[derive(Debug, Default, Clone)]
pub struct Stat {
    pub frame: usize,
    pub water: usize, pub steam: usize, pub ice: usize,
    /// 유리 수조용: 성한 유리, 깨진 유리(파편·금 간 유리)
    pub glass: usize, pub shard: usize,
    /// 물: 평균 y, 평균 아래쪽 속도, 위쪽 절반(y < H/2)·떠 있는(아래 2칸에 아무것도 없는 건 못 재니 평균 속도로 본다) 수
    pub water_ymean: f32, pub water_vy: f32, pub water_up: usize,
    /// 지난 표본 이후 새로 생긴 증기의 최고·평균 온도
    pub new_steam_tmax: f32, pub new_steam_tmean: f32, pub new_steam: usize,
    pub steam_tmax: f32, pub steam_tmean: f32,
    /// 처음 용암이던 입자들(굳어도 따라간다): 평균 y, 가장 높은 y(작을수록 위), 위쪽 30칸 안에 있는 수
    pub lava_ymean: f32, pub lava_ymin: f32, pub lava_high: usize,
    /// 온도가 고정되지 않은 입자들의 열에너지 합 (J, 0°C 물 기준, 잠열 포함)
    pub energy: f64,
    /// 증기 평균 y, 물 최고 속력(칸/세부 단계), 처음 물·얼음이 있던 x 범위 밖(±3칸)으로 나간 물 수, 공기 최고 온도·최대 위쪽 바람
    pub steam_ymean: f32, pub water_vmax: f32, pub water_out: usize, pub air_tmax: f32, pub air_upmax: f32,
}

/// every 프레임마다, dense 구간에서는 매 프레임 잰다 (새 증기 온도는 생긴 직후일수록 정확)
pub fn run(e: &mut Engine, key: &str, n: usize, every: usize, dense: std::ops::Range<usize>, mut each: impl FnMut(&Stat)) -> Vec<Stat> {
    let s = crate::scenes::build(&e.db, key).expect("장면");
    e.reset();
    crate::scenes::commit(e, &s);
    let ids = e.db.ids.clone();
    let id = |k: &str| ids[k];
    let (water, steam, ice, molten) = (id("WATER"), id("STEAM"), id("ICE"), id("MOLTEN"));
    let (brine, blood, glass, shard) = (id("BRINE"), id("BLOOD"), id("GLASS"), id("SHARD"));
    e.frame(true, false); e.read_sync(); e.read_sync();
    let n0 = e.rb.n;
    let lava: Vec<usize> = (0..n0).filter(|&s| e.rb.data[s * 8 + 1][0] as usize == molten).collect();
    let (mut wx0, mut wx1) = (f32::MAX, f32::MIN);
    for s in 0..n0 { let m = e.rb.data[s * 8 + 1][0] as usize; if m == water || m == ice { let x = e.rb.data[s * 8][0]; wx0 = wx0.min(x); wx1 = wx1.max(x); } }
    let mut was_steam: Vec<bool> = (0..n0).map(|s| e.rb.data[s * 8 + 1][0] as usize == steam).collect();
    let mut out = vec![];
    for k in 1..=n {
        e.frame(true, false);
        if std::env::var("PROBE_PNG").is_ok() { crate::capture::tick(e, k); }
        if k % every != 0 && k != n && !dense.contains(&k) { continue; }
        e.read_sync(); e.read_sync();
        let mut st = Stat { frame: k, lava_ymin: 1e9, ..Default::default() };
        let (mut nst, mut ts, mut tn) = (0usize, 0.0f64, 0.0f64);
        if was_steam.len() < e.rb.n { was_steam.resize(e.rb.n, false); }
        for s in 0..e.rb.n {
            let q = e.rb.data[s * 8 + 1]; let m = q[0].round() as usize; if m == 0 { was_steam[s] = false; continue; }
            let (t, aux) = (q[1], q[3]);
            if m == water { st.water += 1; let p = e.rb.data[s * 8]; st.water_ymean += p[1]; st.water_vmax = st.water_vmax.max((p[2] * p[2] + p[3] * p[3]).sqrt()); if p[0] < wx0 - 3.0 || p[0] > wx1 + 3.0 { st.water_out += 1; } st.water_vy += p[3]; if p[1] < e.h as f32 * 0.5 { st.water_up += 1; } }
            if m == ice { st.ice += 1; }
            if m == glass && (e.rb.data[s * 8 + 2][1] as i32 & crate::engine::F_BROKEN) == 0 { st.glass += 1; } else if m == glass || m == shard { st.shard += 1; }
            if m == steam {
                st.steam += 1; ts += t as f64; st.steam_ymean += e.rb.data[s * 8][1]; st.steam_tmax = st.steam_tmax.max(t);
                if !was_steam[s] { nst += 1; tn += t as f64; st.new_steam_tmax = st.new_steam_tmax.max(t); }
            }
            was_steam[s] = m == steam;
            // 고정 온도(가열기 등)·무한 벽은 에너지 저장소가 아니라 빼고 센다
            let mt = &e.db.mats[m];
            let fixed_t = e.db.table[(m * e.db.mtw + 5) * 4 + 1] > -9000.0 || mt.hp >= 1e5 || mt.kind == 5;
            if fixed_t { continue; }
            let c = heat_c(&e.db, m, aux) as f64; let (t, aux) = (t as f64, aux as f64);
            st.energy += if m == water || m == brine || m == blood { c * t + aux }
                else if m == steam { 418.0 + L_VAP as f64 + c * (t - 100.0) - aux }
                else if m == ice { -(L_FUS as f64) + c * t + aux }
                else { c * t };
        }
        if st.water > 0 { st.water_ymean /= st.water as f32; st.water_vy /= st.water as f32; }
        if st.steam > 0 { st.steam_ymean /= st.steam as f32; }
        for v in &e.rb.air { st.air_tmax = st.air_tmax.max(v[3]); st.air_upmax = st.air_upmax.max(-v[1]); }
        if std::env::var("PROBE_AIRDBG").is_ok() && !e.rb.air.is_empty() {
            let aw = (e.w / 4) as usize;
            let (mut kv, mut kt) = (0usize, 0usize);
            for (k, v) in e.rb.air.iter().enumerate() { if v[0].abs() + v[1].abs() > e.rb.air[kv][0].abs() + e.rb.air[kv][1].abs() { kv = k; } if v[3] > e.rb.air[kt][3] { kt = k; } }
            let show = |k: usize| { let v = e.rb.air[k]; format!("({},{}) v=({:.3},{:.3}) p={:.3} T={:.0}", (k % aw) * 4, (k / aw) * 4, v[0], v[1], v[2], v[3]) };
            println!("   바람 최대 {}  온도 최대 {}", show(kv), show(kt));
        }
        st.steam_tmean = if st.steam > 0 { (ts / st.steam as f64) as f32 } else { 0.0 };
        st.new_steam = nst; st.new_steam_tmean = if nst > 0 { (tn / nst as f64) as f32 } else { 0.0 };
        let mut ys = 0.0f64;
        for &s in &lava { let y = e.rb.data[s * 8][1]; ys += y as f64; st.lava_ymin = st.lava_ymin.min(y); if y < 30.0 { st.lava_high += 1; } }
        st.lava_ymean = (ys / lava.len().max(1) as f64) as f32;
        each(&st);
        out.push(st);
    }
    out
}

pub fn print(s: &Stat) {
    println!("{:4}: 유리 {:4}/깨짐 {:4} 물 {:5}(y{:5.1} vy{:+.4} 위{:4}) 증기 {:5} 얼음 {:4} | 새 증기 {:4}개 T평균 {:6.0} 최고 {:6.0} | 증기 T평균 {:6.0} 최고 {:6.0} | 용암 y평균 {:5.1} 최고 y{:5.1} 위쪽 {:4} | 열 {:.3e} J | 증기 y{:5.1} 물 최고속 {:.3} 밖 {} 공기 최고 {:.0}°C 위바람 {:.4}",
        s.frame, s.glass, s.shard, s.water, s.water_ymean, s.water_vy, s.water_up, s.steam, s.ice, s.new_steam, s.new_steam_tmean, s.new_steam_tmax, s.steam_tmean, s.steam_tmax, s.lava_ymean, s.lava_ymin, s.lava_high, s.energy, s.steam_ymean, s.water_vmax, s.water_out, s.air_tmax, s.air_upmax);
}

pub fn probe(e: &mut Engine, key: &str) {
    let n = std::env::var("PROBE_N").ok().and_then(|v| v.parse().ok()).unwrap_or(300);
    let t0 = std::time::Instant::now();
    let every = std::env::var("PROBE_EVERY").ok().and_then(|v| v.parse().ok()).unwrap_or(10);
    run(e, key, n, every, 0..0, print);
    // 마지막 모습 (첫 글자 = 재질 이름 첫 글자)
    if std::env::var("PROBE_ASCII").is_ok() { let (w, h) = (e.w as usize, e.h as usize); crate::ascii(e, 0, w, 0, h, 4, 4); }
    println!("({:.0}s)", t0.elapsed().as_secs_f32());
}

#[cfg(test)]
mod tests {
    // 소프트웨어 GPU(lavapipe 등): cargo test --release phase -- --nocapture
    use crate::engine::Engine;
    use eframe::wgpu;
    fn engine() -> Option<Engine> {
        let inst = wgpu::Instance::default();
        let ad = pollster::block_on(inst.request_adapter(&Default::default())).ok()?;
        let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
        let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).ok()?;
        Some(Engine::new(&dev, &q))
    }
    /// 용암과 얼음: 증기는 끓는점 근처에서 생기고, 용암은 천장까지 튀지 않고, 열에너지는 늘지 않는다
    #[test]
    fn phase_lava_water() {
        let Some(mut e) = engine() else { eprintln!("GPU 없음: 건너뜀"); return; };
        let st = super::run(&mut e, "lava", 200, 10, 15..95, super::print);   // 촘촘히 보는 구간: 용암이 물에 닿는 때부터 (실제 항력으로 용암이 25프레임 즈음 닿는다)
        let e0 = st[0].energy;
        for s in &st {
            // 한 프레임(세부 단계 48번) 안에 생긴 증기의 평균: 그사이 용암에 닿아 조금 더 데워질 수 있다. 고치기 전에는 760~1500°C
            assert!(s.new_steam < 5 || s.new_steam_tmean < 500.0, "새 증기가 너무 뜨거움: {s:?}");
            // 증기는 공기와 섞여 식는다. 고치기 전에는 600프레임 뒤에도 평균 800°C 넘게 남았다
            if s.frame >= 120 { assert!(s.steam == 0 || s.steam_tmean < 150.0, "증기가 안 식음: {s:?}"); }
            if s.frame >= 120 { assert!(s.lava_ymean > 100.0 && s.lava_high < 20, "용암이 위로 튐: {s:?}"); }
            assert!(s.energy < e0 * 1.02 + 1e4, "열에너지가 늘어남: {} → {}", e0, s.energy);
        }
    }
}
