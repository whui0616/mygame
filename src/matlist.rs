// 재질 고르기 목록: 고체·가루·액체·기체 칸에 그 상태의 재질을 빠짐없이 채우고, 특성값으로 오름차순·내림차순 정렬한다.
// 녹는점·끓는점·강도·단단함·무게는 게임이 실제로 쓰는 값, 경도는 게임 계산에 없어서 아래 모스 굳기 표를 쓴다.
use crate::mats::{CatItem, MatDb, K_GAS, K_LIQUID, K_POWDER, K_SOLID};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key { Melt, Boil, Strength, Hardness, Tough, Weight }
pub const KEYS: [Key; 6] = [Key::Melt, Key::Boil, Key::Strength, Key::Hardness, Key::Tough, Key::Weight];
impl Key {
    pub fn label(self) -> &'static str { match self { Key::Melt => "녹는점", Key::Boil => "끓는점", Key::Strength => "강도", Key::Hardness => "경도", Key::Tough => "단단함", Key::Weight => "무게" } }
    pub fn tip(self) -> &'static str {
        match self {
            Key::Melt => "녹는 온도. 녹지 않고 바로 기체가 되는 재질은 승화하는 온도예요.",
            Key::Boil => "끓는 온도.",
            Key::Strength => "탄이 뚫고 들어가기 어려운 정도 (관통 저항, GPa).",
            Key::Hardness => "긁히지 않는 정도 (모스 굳기, 다이아몬드가 10).",
            Key::Tough => "부딪혀도 부서지지 않는 정도 (게임 안 내구).",
            Key::Weight => "같은 크기일 때 무게 (밀도 g/cm³, 기체는 22°C에서 g/L).",
        }
    }
}

/// 모스 굳기. 원소는 위키백과 "Hardnesses of the elements (data page)", 나머지는 흔히 쓰는 광물·재료 값. 자료가 없는 재질은 뺐다
const MOHS_EL: &[(&str, f32)] = &[
    ("LI", 0.6), ("BE", 5.5), ("B", 9.4), ("C", 0.5), ("DIAMOND", 10.0), ("NA", 0.5), ("MG", 2.5), ("AL", 2.75), ("SI", 6.5), ("S", 2.0), ("K", 0.4), ("CA", 1.75),
    ("TI", 6.0), ("V", 7.0), ("CR", 8.5), ("MN", 6.0), ("FE", 4.0), ("CO", 5.0), ("CO60", 5.0), ("NI", 4.0), ("CU", 3.0), ("ZN", 2.5), ("GA", 1.5), ("GE", 6.0), ("AS", 3.5), ("SE", 2.0),
    ("RB", 0.3), ("SR", 1.5), ("ZR", 5.0), ("NB", 6.0), ("MO", 5.5), ("RU", 6.5), ("RH", 6.0), ("PD", 4.75), ("AG", 2.5), ("CD", 2.0), ("IN", 1.2), ("SN", 1.5), ("SB", 3.0), ("TE", 2.25),
    ("CS", 0.2), ("BA", 1.25), ("LA", 2.5), ("CE", 2.5), ("PR", 1.6), ("ER", 2.0), ("HF", 5.5), ("TA", 6.5), ("W", 7.5), ("RE", 7.0), ("OS", 7.0), ("IR", 6.5), ("PT", 3.5), ("AU", 2.5),
    ("TL", 1.2), ("PB", 1.5), ("BI", 2.25), ("TH", 3.0), ("U", 6.0), ("U235", 6.0),
];
const MOHS: &[(&str, f32)] = &[
    ("STEEL", 4.5), ("STONE", 6.0), ("GLASS", 5.5), ("ICE", 1.5), ("CERAMIC", 9.0), ("COAL", 2.0), ("ENAMEL", 5.0), ("DENTIN", 3.0), ("DU", 6.0),
    ("SAND", 7.0), ("GRAVEL", 6.0), ("SHARD", 5.5), ("METAL", 4.0), ("SALT", 2.5),
    ("ADAMANT", 15.0),   // 지어낸 금속: 다이아몬드(10)보다 위
];
/// 22°C, 1기압 기체 밀도 (g/L = 몰질량 ÷ 24.2). 게임 안 기체 입자는 무게가 다 같아서(0.05) 순서를 못 매긴다
const GAS: &[(&str, f32)] = &[
    ("H", 0.083), ("HE", 0.165), ("N", 1.16), ("O", 1.32), ("F", 1.57), ("NE", 0.834), ("CL", 2.93), ("AR", 1.65), ("KR", 3.46), ("XE", 5.43), ("RN", 9.17),
    ("STEAM", 0.744), ("FGAS", 0.663), ("SMOKE", 1.2),   // 증기 = 물 18 g/mol, 가연 가스 = 메탄, 연기 = 거의 공기
];
/// 재질 표에 없는 녹는점·끓는점 (phys.wgsl이 따로 처리하는 것: 물 계열은 0·100°C, 모래는 1600°C에 녹음)
const PHASE: &[(&str, Option<f32>, Option<f32>)] = &[
    ("WATER", Some(0.0), Some(100.0)), ("ICE", Some(0.0), Some(100.0)), ("SNOW", Some(0.0), Some(100.0)), ("STEAM", Some(0.0), Some(100.0)),
    ("SAND", Some(1600.0), None), ("CRYO", None, Some(-196.0)),
];
/// 혼자서는 그릴 수 없는 안쪽 상태 (원래 재질을 따로 기억해야 하는 것, 총·대포가 만드는 것)
const INNER: &[&str] = &["FROZEN", "VAPOR", "PGAS"];

/// 재질 하나의 특성값 (KEYS 순서). 없으면 None
pub struct Props { v: Vec<[Option<f32>; 6]>, gas: Vec<bool>, sublimes: Vec<bool> }
impl Props {
    pub fn new(db: &MatDb) -> Self {
        let st = crate::armor::strength_table(db); let w = db.mtw * 4; let n = db.mats.len();
        let mut v = vec![[None; 6]; n]; let mut sublimes = vec![false; n];
        for m in 0..n {
            let k = db.mats[m].kind; let t = &db.table[m * w..(m + 1) * w]; let some = |x: f32| (x != 0.0).then_some(x);
            let (melt, boil) = (some(t[8]), some(t[40]));
            sublimes[m] = melt.is_none() && boil.is_some() && (k == K_SOLID || k == K_POWDER);
            v[m][0] = if sublimes[m] { boil } else { melt }; v[m][1] = if sublimes[m] { None } else { boil };
            if k == K_SOLID { let wall = t[2] >= 1e5; v[m][2] = Some(if wall { f32::INFINITY } else { st[m][1] }); v[m][4] = Some(if wall { f32::INFINITY } else { t[2] }); }
            if (k == K_SOLID || k == K_POWDER || k == K_LIQUID) && t[2] < 1e5 { v[m][5] = some(t[1]); }
        }
        let mut put = |id: Option<&usize>, k: usize, x: Option<f32>| if let Some(&id) = id { v[id][k] = x; };
        for (k, x) in MOHS_EL { put(db.el.get(*k), 3, Some(*x)); }
        for (k, x) in MOHS { put(db.ids.get(*k), 3, Some(*x)); }
        for (k, x) in GAS { put(db.el.get(*k).or(db.ids.get(*k)), 5, Some(*x)); }
        for (k, a, b) in PHASE { put(db.ids.get(*k), 0, *a); put(db.ids.get(*k), 1, *b); }
        Props { v, gas: db.mats.iter().map(|m| m.kind == K_GAS).collect(), sublimes }
    }
    pub fn get(&self, m: usize, k: Key) -> Option<f32> { self.v.get(m).and_then(|r| r[k as usize]) }
    /// 버튼 오른쪽에 붙일 값
    pub fn text(&self, m: usize, k: Key) -> String {
        let Some(x) = self.get(m, k) else { return "—".into() };
        if x.is_infinite() { return if k == Key::Strength { "못 뚫음".into() } else { "안 부서짐".into() }; }
        let num = |x: f32| { let s = if x < 0.01 { format!("{x:.4}") } else if x < 1.0 { format!("{x:.3}") } else { format!("{x:.2}") }; if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s } };
        match k {
            Key::Melt if self.sublimes[m] => format!("승화 {}°C", x.round() as i32),
            Key::Melt | Key::Boil => format!("{}°C", x.round() as i32),
            Key::Strength => format!("{} GPa", num(x)),
            Key::Hardness => num(x),
            Key::Tough => format!("{x:.0}"),
            Key::Weight => format!("{} {}", num(x), if self.gas[m] { "g/L" } else { "g/cm³" }),
        }
    }
    /// 이 목록에서 고를 만한 정렬 기준 (값이 있는 재질이 둘 이상)
    pub fn keys(&self, items: &[CatItem]) -> Vec<Key> {
        KEYS.into_iter().filter(|&k| items.iter().filter(|i| i.m.is_some_and(|m| self.get(m, k).is_some())).count() >= 2).collect()
    }
    /// 정렬한 목록: 도구는 맨 앞, 값이 없는 재질은 방향과 상관없이 맨 뒤. 같은 값은 원래 순서
    pub fn sorted(&self, items: &[CatItem], key: Key, desc: bool) -> Vec<CatItem> {
        let mut v = items.to_vec();
        v.sort_by(|a, b| {
            let f = |i: &CatItem| match i.m { None => (0, 0.0), Some(m) => match self.get(m, key) { Some(x) => (1, x), None => (2, 0.0) } };
            let (a, b) = (f(a), f(b)); let o = a.1.total_cmp(&b.1);
            a.0.cmp(&b.0).then(if desc { o.reverse() } else { o })
        });
        v
    }
}

/// 고체·가루·액체·기체 칸에 빠진 재질을 채운다. 원래 있던 것은 그 순서 그대로 앞에, 나머지는 원소(원자 번호순) → 그 밖 순서로 뒤에.
/// 기계 장치(전지·송풍기·회로 부품 등)와 안쪽 상태(INNER)는 재질이 아니라서 뺀다. 상온에서 가루인 원소(황·셀레늄·아이오딘)도 고체라 고체 칸에도 넣는다
pub fn fill(db: &mut MatDb) {
    let inner: Vec<usize> = INNER.iter().filter_map(|k| db.ids.get(*k).copied()).collect();
    let keep: Vec<usize> = ["PLANT"].iter().filter_map(|k| db.ids.get(*k).copied()).collect();   // 고정된 채 자라지만 장치는 아님
    let w = db.mtw * 4;
    let device = |m: usize| (db.mats[m].pin && !keep.contains(&m)) || db.table[m * w + 29] > 0.5;
    let mut order: Vec<usize> = (1..db.mats.len()).filter(|&m| !inner.contains(&m) && !device(m)).collect();
    order.sort_by_key(|&m| (db.mats[m].z.unwrap_or(999), db.mats[m].iso, m));
    for (name, kind) in [("고체", K_SOLID), ("가루", K_POWDER), ("액체", K_LIQUID), ("기체", K_GAS)] {
        let add: Vec<usize> = order.iter().copied().filter(|&m| { let x = &db.mats[m]; x.kind == kind || (kind == K_SOLID && x.kind == K_POWDER && x.z.is_some()) }).collect();
        let Some(c) = db.cats.iter_mut().find(|c| c.name.starts_with(name)) else { continue };
        for m in add { if !c.items.iter().any(|i| i.m == Some(m)) { c.items.push(CatItem { m: Some(m), t: None }); } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn db() -> MatDb {
        let mut db = MatDb::load();
        crate::world::add_mats(&mut db); crate::fx::extend_mats(&mut db); crate::circuit::add_mats(&mut db); crate::du::add_mats(&mut db); crate::explosives::apply(&mut db);
        fill(&mut db); db
    }
    fn cat<'a>(db: &'a MatDb, n: &str) -> &'a [CatItem] { &db.cats.iter().find(|c| c.name.starts_with(n)).unwrap().items }

    /// 원소는 모두 제 상태 칸에 있고, 같은 재질이 한 칸에 두 번 나오지 않고, 장치·안쪽 상태는 안 들어간다
    #[test]
    fn every_material_listed() {
        let db = db();
        for (n, k) in [("고체", K_SOLID), ("가루", K_POWDER), ("액체", K_LIQUID), ("기체", K_GAS)] {
            let c = cat(&db, n); let mut ids: Vec<usize> = c.iter().filter_map(|i| i.m).collect(); let len = ids.len(); ids.sort(); ids.dedup(); assert_eq!(len, ids.len(), "{n} 칸 중복");
            for m in &db.mats { if m.z.is_some() && m.kind == k { assert!(ids.contains(&m.id), "{n} 칸에 {} 없음", m.name); } }
            println!("{n} {len}: {}", c.iter().filter_map(|i| i.m).map(|m| db.mats[m].name.clone()).collect::<Vec<_>>().join(" "));
            let missing: Vec<_> = db.mats.iter().filter(|m| m.kind == k && m.id > 0 && !ids.contains(&m.id)).map(|m| m.name.as_str()).collect(); println!("  안 넣음: {missing:?}");
        }
        for k in ["FAN", "CELL", "LASER", "WIRE", "FROZEN"] { if let Some(&id) = db.ids.get(k) { assert!(!cat(&db, "고체").iter().any(|i| i.m == Some(id)), "{k}"); } }
        assert!(cat(&db, "고체").iter().any(|i| i.m == Some(db.el["S"])));
    }
    /// 모든 칸·모든 기준에서 오름차순(내림차순은 반대)이고, 값 없는 것은 늘 뒤, 개수는 그대로
    #[test]
    fn sorted_order() {
        let db = db(); let p = Props::new(&db);
        for c in &db.cats { for k in p.keys(&c.items) { for desc in [false, true] {
            let s = p.sorted(&c.items, k, desc); assert_eq!(s.len(), c.items.len());
            let v: Vec<Option<f32>> = s.iter().filter_map(|i| i.m).map(|m| p.get(m, k)).collect();
            for w in v.windows(2) { match (w[0], w[1]) { (Some(a), Some(b)) => assert!(if desc { a >= b } else { a <= b }), (None, Some(_)) => panic!("값 없는 것이 앞에"), _ => {} } }
            if !desc && ["고체", "액체", "기체·불"].contains(&c.name.as_str()) { let t: Vec<String> = s.iter().filter_map(|i| i.m).map(|m| format!("{} {}", db.mats[m].name, p.text(m, k))).collect();
                println!("[{} {}] {}", c.name, k.label(), if t.len() > 16 { format!("{} … {}", t[..8].join(", "), t[t.len() - 8..].join(", ")) } else { t.join(", ") });
                println!("    값 없음 {}개", v.iter().filter(|x| x.is_none()).count()); }
        } } }
        // 이름으로 찾는 표(경도·기체 무게·녹는점)에 오타가 없어야 한다
        for (k, _) in MOHS_EL { assert!(db.el.contains_key(*k), "{k}"); }
        for k in MOHS.iter().map(|x| x.0).chain(PHASE.iter().map(|x| x.0)) { assert!(db.ids.contains_key(k), "{k}"); }
        for (k, _) in GAS { assert!(db.el.contains_key(*k) || db.ids.contains_key(*k), "{k}"); }
    }
}
