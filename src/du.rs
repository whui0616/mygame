// 열화 우라늄(DU): 우라늄-235를 뽑아내고 남은 우라늄(대부분 우라늄-238)에 티타늄을 조금 섞은 합금.
// 텅스텐 합금만큼 무거워(밀도 19.1) 관통자로 쓰고, 방사능은 약하며 임계에 이르지 않는다(핵분열성 0).
// 맞아서 떨어져 나간 뜨거운 잘린 조각은 공기 중에서 불붙어(자연 발화성) 산화 우라늄 가루가 된다.
// 웹판 재질 표 뒤에 붙이는 네이티브 전용 재질 세 가지. 입자를 지우지 않는다: 덩어리 → 조각 → 산화물로 같은 입자가 바뀐다.
use crate::mats::{CatItem, Mat, MatDb, K_POWDER, K_SOLID};

/// 표 한 줄 (vec4 MTW개)의 k번째 vec4 c번째 칸
fn set(r: &mut [f32], k: usize, c: usize, v: f32) { r[k * 4 + c] = v; }

pub fn add_mats(db: &mut MatDb) {
    if db.ids.contains_key("DU") { return; }
    let mtw = db.mtw * 4;
    let row = |db: &MatDb, i: usize| -> Vec<f32> { db.table[i * mtw..(i + 1) * mtw].to_vec() };
    let tung = row(db, db.id("TUNG"));
    let sand = row(db, db.id("SAND"));
    let (id_du, id_frag, id_ox) = (db.mats.len(), db.mats.len() + 1, db.mats.len() + 2);
    // 핵 성질: 우라늄-238은 반감기 45억 년이라 게임 시간에는 붕괴하지 않는다. 약한 감마(농축 우라늄의 1/4),
    // 아주 약한 자발 핵분열 중성자, 무거운 원소라 감마를 잘 막고 중성자도 조금 흡수한다. 핵분열성 0 → 아무리 모아도 임계가 안 된다.
    let nuc = |r: &mut [f32]| {
        set(r, 8, 0, 0.0); set(r, 8, 1, 0.0); set(r, 8, 2, 0.0); set(r, 8, 3, 0.015);
        set(r, 9, 0, 0.002); set(r, 9, 1, 0.573); set(r, 9, 2, 0.05); set(r, 9, 3, 0.0);
        set(r, 11, 0, 0.3); // 중금속 독성
    };
    // 덩어리: 기계적 성질은 텅스텐 합금 줄에서 시작 (연성 금속, 같은 변형 한계와 반발)
    let mut du = tung.clone();
    set(&mut du, 0, 1, 19.1);            // 밀도 g/cm³
    set(&mut du, 0, 2, 550.0);           // 내구: 우라늄-티타늄 합금 (텅스텐 합금 600보다 조금 무름)
    set(&mut du, 1, 1, 0.027 * 0.45);    // 열전도: 우라늄 27 W/m·K (텅스텐 173의 약 1/6)
    set(&mut du, 2, 0, 1132.0);          // 녹는점
    set(&mut du, 2, 1, 0.0); set(&mut du, 2, 2, 0.0); set(&mut du, 2, 3, 0.0); // 덩어리 금속은 그 자체로는 불붙지 않는다
    set(&mut du, 4, 0, 0.1667);          // 전기 발열은 우라늄 원소 값
    set(&mut du, 5, 2, id_frag as f32);  // 부서지면 잘린 조각이 된다
    set(&mut du, 6, 0, 88.0); set(&mut du, 6, 1, 92.0); set(&mut du, 6, 2, 84.0); set(&mut du, 6, 3, 6.0);
    set(&mut du, 10, 0, 4131.0);         // 끓는점
    set(&mut du, 10, 2, 0.0);
    nuc(&mut du);
    // 잘린 조각: 무거운 금속 알갱이. 500°C 넘게 달궈진 채 공기에 닿으면 불붙어 약 2000°C로 타며 산화 우라늄이 된다
    let mut frag = sand.clone();
    set(&mut frag, 0, 1, 19.1); set(&mut frag, 0, 2, 40.0);
    set(&mut frag, 1, 1, 0.027 * 0.45);
    set(&mut frag, 2, 0, 0.0); set(&mut frag, 2, 1, 0.0); // 작은 조각은 녹음을 따로 셈하지 않는다 (타는 불티로 본다)
    set(&mut frag, 2, 2, 500.0);         // 발화점
    set(&mut frag, 2, 3, 0.6);           // 타는 시간 (초 단위 어림)
    set(&mut frag, 3, 3, 1.0);           // 금속이라 전기가 통한다
    set(&mut frag, 6, 0, 104.0); set(&mut frag, 6, 1, 106.0); set(&mut frag, 6, 2, 96.0); set(&mut frag, 6, 3, 10.0);
    set(&mut frag, 10, 0, 4131.0);
    set(&mut frag, 10, 2, 2000.0);       // 타는 온도
    nuc(&mut frag);
    // 산화 우라늄(U3O8) 가루: 우라늄에 공기 중 산소가 붙은 것. 입자 하나의 질량 = 우라늄 19.1 + 붙은 산소 (U3O8 무게의 15%)
    let mut ox = sand.clone();
    set(&mut ox, 0, 1, 19.1 / 0.848); set(&mut ox, 0, 2, 20.0);
    set(&mut ox, 1, 1, 0.01);
    set(&mut ox, 2, 0, 0.0); set(&mut ox, 2, 1, 0.0); set(&mut ox, 2, 2, 0.0); set(&mut ox, 2, 3, 0.0);
    set(&mut ox, 6, 0, 52.0); set(&mut ox, 6, 1, 56.0); set(&mut ox, 6, 2, 40.0); set(&mut ox, 6, 3, 8.0);
    set(&mut ox, 10, 0, 0.0); set(&mut ox, 10, 2, 0.0);
    nuc(&mut ox);
    let t0 = db.amb;
    let mut push = |db: &mut MatDb, key: &str, name: &str, desc: &str, kind: u32, c: [u8; 3], hp: f32, r: Vec<f32>| {
        assert_eq!(db.table.len(), db.mats.len() * mtw);
        let id = db.mats.len();
        db.table.extend_from_slice(&r);
        db.mats.push(Mat { id, name: name.into(), desc: desc.into(), kind, c, sym: None, z: None, iso: true, pin: false, hp, t0 });
        db.ids.insert(key.into(), id);
    };
    push(db, "DU", "열화 우라늄", "우라늄-235를 뽑고 남은 우라늄(대부분 우라늄-238)에 티타늄을 조금 섞은 합금. 밀도 19.1로 텅스텐만큼 무거워 관통자로 써요. 방사능은 약하고(농축 우라늄의 몇 분의 1) 아무리 모아도 임계가 되지 않아요. 맞아서 떨어져 나간 뜨거운 조각은 공기 중에서 불붙어 산화 우라늄 가루가 돼요. 녹는점 1132°C.",
        K_SOLID, [88, 92, 84], 550.0, du);
    push(db, "DUFRAG", "열화 우라늄 조각", "열화 우라늄에서 떨어져 나간 작은 조각. 500°C 넘게 달궈진 채 공기에 닿으면 저절로 불붙어 2000°C 가까이 타며 산화 우라늄 가루가 돼요.",
        K_POWDER, [104, 106, 96], 40.0, frag);
    push(db, "DUOX", "산화 우라늄", "열화 우라늄이 타고 남은 검은 가루(U3O8). 약한 방사능과 중금속 독성이 그대로 남아요.",
        K_POWDER, [52, 56, 40], 20.0, ox);
    debug_assert_eq!((db.id("DU"), db.id("DUFRAG"), db.id("DUOX")), (id_du, id_frag, id_ox));
    // 재질 목록: 방사능 칸과 고체 칸 (텅스텐 옆)
    for (cat, after) in [("방사능", "U235"), ("고체", "TUNG")] {
        if let Some(c) = db.cats.iter_mut().find(|c| c.name.contains(cat)) {
            let anchor = db.el.get(after).or(db.ids.get(after)).copied();
            let at = c.items.iter().position(|it| it.m.is_some() && it.m == anchor).map(|p| p + 1).unwrap_or(c.items.len());
            c.items.insert(at, CatItem { m: Some(id_du), t: None });
        }
    }
}
