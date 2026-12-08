// 장면: 웹판(web/e_main.js SCENES)과 같은 배치를 칸 스케치에 그린 다음 입자로 바꾼다.
// 스케치는 엔진을 건드리지 않으므로, 시작할 때 한 번 미리 그려 보고 없는 재질이 든 장면은 목록에서 꺼 둔다.
use crate::engine::{self, Engine, SpawnOpt};
use crate::mats::{MatDb, K_SOLID};

/// 장면이 왼쪽·오른쪽 버튼에 골라 두는 것
#[derive(Clone, Debug, PartialEq)]
pub enum Pick { Mat(usize), Tool(&'static str) }

pub struct Scene { pub key: &'static str, pub name: &'static str }

pub const LIST: [Scene; 15] = [
    Scene { key: "range", name: "관통 시험장" },
    Scene { key: "bridge", name: "무너지는 다리" },
    Scene { key: "tank", name: "유리 수조" },
    Scene { key: "tower", name: "탑 폭파" },
    Scene { key: "lava", name: "용암과 얼음" },
    Scene { key: "circuit", name: "전기와 화학" },
    Scene { key: "mbt", name: "전차 장갑 시험" },
    Scene { key: "body", name: "인체 시험" },
    Scene { key: "nuke", name: "원자로와 방사선" },
    Scene { key: "chem", name: "원소 반응" },
    Scene { key: "armor", name: "장갑 시험" },
    Scene { key: "bombs", name: "폭약 시험장" },
    Scene { key: "cannon", name: "화약 대포" },
    Scene { key: "cannon2", name: "무연화약 대포" },
    Scene { key: "empty", name: "빈 실험대" },
];

/// 다 그린 장면
pub struct Sketch {
    pub title: &'static str,
    pub msg: &'static str,
    pub left: Option<Pick>,
    pub right: Option<Pick>,
    pub view: Option<i32>,
    /// 아직 설치형에 없는 재질 이름 (비어 있지 않으면 장면을 켜지 않는다)
    pub missing: Vec<String>,
    w: i32, h: i32,
    t: Vec<usize>, pin: Vec<bool>, oid: Vec<u32>, aux: Vec<f32>,
    /// 칸 안 세로 비낌 (칸 단위, 대개 0): 대포 안쪽 벽 줄을 바깥으로 조금 밀어 포탄이 벽 입자 턱에 걸리지 않게
    off: Vec<f32>,
}

impl Sketch {
    pub fn cells(&self) -> usize { self.t.iter().filter(|&&t| t > 0).count() }
    /// 시험용: x0 칸부터 오른쪽을 비운다 (대포 시험에서 과녁을 빼 포구 속도를 과녁에 맞기 전에 잰다)
    pub fn clear_right(&mut self, x0: i32) { for i in 0..self.t.len() { if i as i32 % self.w >= x0 { self.t[i] = 0; } } }
    /// 시험용: 네모 안 칸을 비운다 (끝 포함)
    pub fn clear_box(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) { for y in y0.max(0)..=y1.min(self.h - 1) { for x in x0.max(0)..=x1.min(self.w - 1) { let i = (y * self.w + x) as usize; self.t[i] = 0; self.pin[i] = false; } } }
}

struct B<'a> {
    db: &'a MatDb,
    s: Sketch,
    gseq: u32,
    kx: f32, dy: i32,
    molten: usize, stone: usize,
}

fn rnd(x: f32) -> i32 { (x + 0.5).floor() as i32 }

impl<'a> B<'a> {
    fn new(db: &'a MatDb) -> Self {
        let (w, h) = (db.w as i32, db.h as i32);
        let n = (w * h) as usize;
        let molten = db.ids.get("MOLTEN").copied().unwrap_or(0);
        let stone = db.ids.get("STONE").copied().unwrap_or(0);
        B {
            db, gseq: 0, kx: w as f32 / 320.0, dy: h - 180, molten, stone,
            s: Sketch { title: "", msg: "", left: None, right: None, view: None, missing: vec![], w, h, t: vec![0; n], pin: vec![false; n], oid: vec![0; n], aux: vec![0.0; n], off: vec![0.0; n] },
        }
    }
    /// 재질 이름 (웹판 상수 이름, 원소는 EL 이름). 없으면 기록하고 0(빈 칸)
    fn m(&mut self, k: &str) -> usize {
        if let Some(v) = self.db.ids.get(k).or_else(|| self.db.el.get(k)) { return *v; }
        if !self.s.missing.iter().any(|x| x == k) { self.s.missing.push(k.to_string()); }
        0
    }
    fn free_solid(&self, t: usize) -> bool { t > 0 && self.db.mats[t].kind == K_SOLID && !self.db.mats[t].pin }
    fn grp(&mut self) -> u32 { self.gseq += 1; self.gseq }
    fn idx(&self, x: i32, y: i32) -> Option<usize> { (x >= 0 && y >= 0 && x < self.s.w && y < self.s.h).then(|| (y * self.s.w + x) as usize) }
    fn put(&mut self, x: i32, y: i32, t: usize, id: u32) {
        let Some(i) = self.idx(x, y) else { return };
        self.s.t[i] = t; self.s.pin[i] = t > 0 && self.db.mats[t].pin; self.s.oid[i] = id;
        self.s.aux[i] = if t == self.molten && t > 0 { self.stone as f32 } else { 0.0 };
    }
    fn set_pin(&mut self, x: i32, y: i32) { if let Some(i) = self.idx(x, y) { self.s.pin[i] = true; } }
    fn auto_id(&mut self, t: usize, id: Option<u32>) -> u32 { id.unwrap_or_else(|| if self.free_solid(t) { self.grp() } else { 0 }) }
    fn sx0(&self, x: i32) -> i32 { rnd(x as f32 * self.kx).max(0) }
    fn sx1(&self, x: i32) -> i32 { (rnd((x + 1) as f32 * self.kx) - 1).min(self.s.w - 1) }
    fn sy(&self, y: i32) -> i32 { (y + self.dy).clamp(0, self.s.h - 1) }

    /// 320x180 기준 좌표로 사각형 (옛 장면들)
    fn rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, t: usize, pin: bool, id: Option<u32>) -> u32 {
        let id = self.auto_id(t, id);
        let (x0, x1, y0, y1) = (self.sx0(x0), self.sx1(x1), self.sy(y0), self.sy(y1));
        for y in y0..=y1 { for x in x0..=x1 { self.put(x, y, t, id); if pin { self.set_pin(x, y); } } }
        id
    }
    fn r(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, t: usize) -> u32 { self.rect(x0, y0, x1, y1, t, false, None) }
    fn rp(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, t: usize) -> u32 { self.rect(x0, y0, x1, y1, t, true, None) }
    fn disc(&mut self, cx: i32, cy: i32, r: i32, t: usize) -> u32 {
        let id = self.grp();
        let (cx, cy) = (rnd(cx as f32 * self.kx), self.sy(cy));
        for y in -r..=r { for x in -r..=r { if (x * x + y * y) as f32 <= (r * r) as f32 + r as f32 * 0.5 { self.put(cx + x, cy + y, t, id); } } }
        id
    }
    fn pin_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        let (x0, x1, y0, y1) = (self.sx0(x0), self.sx1(x1), self.sy(y0), self.sy(y1));
        for y in y0..=y1 { for x in x0..=x1 { if let Some(i) = self.idx(x, y) { if self.db.mats[self.s.t[i]].kind == K_SOLID && self.s.t[i] > 0 { self.s.pin[i] = true; } } } }
    }
    /// 화면 칸(480x208) 좌표로 사각형 (새 장면들)
    fn nr(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, t: usize, pin: bool, id: Option<u32>) -> u32 {
        let id = self.auto_id(t, id);
        for y in y0.max(0)..=y1.min(self.s.h - 1) { for x in x0.max(0)..=x1.min(self.s.w - 1) { self.put(x, y, t, id); if pin { self.set_pin(x, y); } } }
        id
    }
    fn n(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, t: usize) -> u32 { self.nr(x0, y0, x1, y1, t, false, None) }
    fn np(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, t: usize) -> u32 { self.nr(x0, y0, x1, y1, t, true, None) }
    fn ng(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, t: usize, g: u32) -> u32 { self.nr(x0, y0, x1, y1, t, false, Some(g)) }
    fn tools(&mut self, l: Option<Pick>, r: Option<Pick>) { self.s.left = l; self.s.right = r; }
    fn text(&mut self, title: &'static str, msg: &'static str) { self.s.title = title; self.s.msg = msg; }
}

const ERASE: Option<Pick> = Some(Pick::Mat(0));
fn tl(k: &'static str) -> Option<Pick> { Some(Pick::Tool(k)) }

/// 장면을 스케치에 그린다 (엔진은 건드리지 않음)
pub fn build(db: &MatDb, key: &str) -> Option<Sketch> {
    let mut b = B::new(db);
    let (w, h) = (b.s.w, b.s.h);
    macro_rules! m { ($($k:ident),*) => { ($(b.m(stringify!($k))),*) } }
    match key {
        "mbt" => {
            let (wall, steel, tung, heatc, tnt, rubber, ceramic, aramid, plastic, era) = m!(WALL, STEEL, TUNG, HEATC, TNT, RUBBER, CERAMIC, ARAMID, PLASTIC, ERA);
            b.n(0, 200, w - 1, h - 1, wall);
            // 왼쪽 탄 선반: 위에서부터 포탑, 경사 장갑, 경사 장갑, 아래 복합 장갑에 맞는 높이
            b.n(0, 119, 44, 120, wall); { let g = b.n(10, 113, 25, 118, steel); b.ng(26, 114, 27, 117, steel, g); }
            b.n(0, 137, 44, 138, wall); b.n(4, 134, 37, 136, tung);
            b.n(0, 147, 44, 148, wall); { let g = b.n(8, 142, 21, 146, steel); b.ng(22, 142, 24, 146, heatc, g); }
            b.n(0, 172, 44, 173, wall); { let g = b.n(8, 165, 23, 171, steel); b.ng(10, 167, 21, 169, tnt, g); }
            // 차체 바퀴
            let mut x = 268;
            while x <= 436 {
                let id = b.grp();
                for y in -6..=6 { for dx in -6..=6 { if dx * dx + y * y <= 39 { b.put(x + dx, 193 + y, rubber, id); b.set_pin(x + dx, 193 + y); } } }
                x += 28;
            }
            b.np(262, 180, 446, 184, steel); b.np(442, 128, 446, 179, steel); b.np(300, 128, 441, 131, steel);
            let gl = b.grp();
            for y in 128..=152 { let xl = 300 - 2 * (y - 128); b.nr(xl, y, xl + 8, y, steel, true, Some(gl)); }
            b.np(246, 153, 248, 183, steel); b.np(249, 153, 253, 183, ceramic); b.np(254, 153, 256, 183, aramid); b.np(257, 153, 259, 183, steel);
            b.np(260, 181, 262, 183, steel);
            b.n(300, 171, 302, 179, plastic); b.n(318, 171, 320, 179, plastic); b.n(360, 116, 362, 127, plastic);
            b.np(400, 172, 420, 179, steel); b.n(403, 174, 417, 178, tnt);
            b.np(330, 104, 337, 127, steel); b.np(338, 104, 420, 106, steel); b.np(416, 107, 420, 127, steel);
            b.np(262, 112, 329, 114, steel);
            b.np(322, 104, 327, 109, era); b.np(322, 118, 327, 123, era);
            b.tools(tl("launch"), ERASE);
            b.text("전차 장갑 시험", "왼쪽 선반 위부터 강철 철갑탄, 텅스텐 관통자(긴 막대), 성형작약탄(머리가 성형 작약), 고폭탄이에요. 발사 도구로 탄을 눌러 오른쪽으로 끌었다 놓으세요. 탄도 중력으로 떨어지니 노릴 곳보다 조금 위로 끌어야 해요. 윗부분 경사 장갑은 약 63°라 느린 탄이나 무른 탄은 튕겨 나가요. 아래는 강철+세라믹+아라미드 복합 장갑, 포탑 앞엔 반응 장갑(하늘색)이 있어요. 뚫으면 안쪽에 후면 파편이 튀어 승무원 인형과 탄약고를 맞혀요. 4번 키 보기로 충돌 강도를 확인하세요.");
        }
        "body" => {
            let (wall, steel, lead, tung, concrete, gel, skin, fat, bone, brain, muscle, cart, organ, tendon) = m!(WALL, STEEL, LEAD, TUNG, CONCRETE, GEL, SKIN, FAT, BONE, BRAIN, MUSCLE, CART, ORGAN, TENDON);
            let (sclera, cornea, lens, vitreous, enamel, dentin, vessel, cord, csf, marrow, tongue, mucosa, lung, hair, blood) = m!(SCLERA, CORNEA, LENS, VITREOUS, ENAMEL, DENTIN, VESSEL, CORD, CSF, MARROW, TONGUE, MUCOSA, LUNG, HAIR, BLOOD);
            b.n(0, 200, w - 1, h - 1, wall);
            b.n(0, 112, 40, 113, wall); { let g = b.n(6, 108, 17, 111, steel); b.ng(18, 109, 19, 110, steel, g); }
            b.n(0, 150, 40, 151, wall); { let g = b.n(6, 146, 17, 149, lead); b.ng(18, 147, 19, 148, lead, g); }
            b.n(0, 176, 40, 177, wall); b.n(4, 172, 31, 174, tung);
            // 받침대 위 탄도 젤라틴
            b.np(150, 186, 186, 199, concrete); b.n(152, 140, 184, 185, gel); for x in 152..=184 { b.set_pin(x, 185); }
            // 인형 단면 (얼굴은 왼쪽): 층마다 같은 덩어리, 발은 바닥에 고정
            let g = b.grp();
            let c = |b: &mut B, cx: i32, cy: i32, r: i32, t: usize| { for y in -r..=r { for x in -r..=r { if (x * x + y * y) as f32 <= (r * r) as f32 + r as f32 * 0.5 { b.put(cx + x, cy + y, t, g); } } } };
            let xx = 330; let (hx, hy) = (xx + 15, 107);
            // 머리: 정수리 머리카락, 피부, 지방, 머리뼈, 뇌척수액, 뇌
            for y in -12..=-5 { for x in -12..=12 { let d = (x * x + y * y) as f32; if d <= 156.0 && d > 132.0 && x > -8 { b.put(hx + x, hy + y, hair, g); } } }
            c(&mut b, hx, hy, 11, skin); c(&mut b, hx, hy, 10, fat); c(&mut b, hx, hy, 9, bone); c(&mut b, hx, hy, 7, csf); c(&mut b, hx, hy, 6, brain);
            // 눈 (앞=왼쪽): 공막 안에 유리체, 앞쪽에 수정체와 각막
            let (ex, ey) = (hx - 9, hy - 1);
            c(&mut b, ex, ey, 2, sclera); c(&mut b, ex, ey, 1, vitreous); b.put(ex - 1, ey, lens, g);
            for dy in -1..=1 { b.put(ex - 2, ey + dy, cornea, g); }
            // 입: 이(법랑질 겉, 상아질 속), 혀, 점막
            for y in hy + 5..=hy + 7 { b.put(hx - 10, y, enamel, g); b.put(hx - 9, y, dentin, g); }
            b.ng(hx - 8, hy + 5, hx - 4, hy + 5, mucosa, g); b.ng(hx - 8, hy + 6, hx - 4, hy + 7, tongue, g); b.ng(hx - 8, hy + 8, hx - 4, hy + 8, mucosa, g);
            // 목: 근육, 목뼈 속 척수, 연골, 목동맥(혈관 벽 안에 피)
            b.ng(xx + 9, 117, xx + 21, 127, skin, g); b.ng(xx + 10, 118, xx + 20, 127, muscle, g); b.ng(xx + 17, 117, xx + 19, 127, bone, g); b.ng(xx + 18, 117, xx + 18, 127, cord, g); b.ng(xx + 16, 117, xx + 16, 127, cart, g);
            b.ng(xx + 11, 118, xx + 13, 127, vessel, g); b.ng(xx + 12, 118, xx + 12, 127, blood, g);
            // 몸통: 위쪽은 폐, 아래쪽은 장기, 갈비뼈, 척추(속에 척수, 앞쪽에 연골 원반)
            b.ng(xx, 128, xx + 30, 186, skin, g); b.ng(xx + 1, 129, xx + 29, 185, fat, g); b.ng(xx + 3, 131, xx + 27, 183, muscle, g);
            b.ng(xx + 6, 134, xx + 23, 170, organ, g); b.ng(xx + 6, 134, xx + 23, 152, lung, g);
            let mut y = 134; while y <= 168 { let t = if y < 152 { lung } else { organ }; b.ng(xx + 4, y, xx + 26, y + 1, bone, g); b.ng(xx + 6, y, xx + 23, y + 1, t, g); y += 5; }
            b.ng(xx + 24, 132, xx + 26, 182, bone, g); b.ng(xx + 25, 132, xx + 25, 182, cord, g); let mut y = 136; while y <= 180 { b.ng(xx + 24, y, xx + 24, y, cart, g); y += 6; }
            b.ng(xx + 6, 175, xx + 24, 181, bone, g); b.ng(xx + 6, 171, xx + 23, 174, organ, g);
            // 다리: 넙다리뼈 속 골수
            for lx in [xx + 2, xx + 17] {
                b.ng(lx, 187, lx + 11, 199, skin, g); b.ng(lx + 1, 187, lx + 10, 199, muscle, g); b.ng(lx + 4, 187, lx + 7, 199, bone, g); b.ng(lx + 5, 187, lx + 6, 198, marrow, g);
                b.ng(lx + 3, 186, lx + 8, 186, tendon, g);
            }
            for x in xx..=xx + 30 { for y in [198, 199] { if b.idx(x, y).is_some_and(|i| b.s.t[i] > 0) { b.set_pin(x, y); } } }
            b.tools(tl("launch"), ERASE);
            b.text("인체 시험", "오른쪽 인형은 얼굴이 왼쪽인 단면이에요. 머리는 머리카락, 피부, 지방, 머리뼈, 뇌척수액, 뇌 순서로 겹쳐 있고, 앞쪽에 눈(공막·유리체·수정체·각막)과 이(법랑질·상아질), 혀가 있어요. 목에는 목뼈 속 척수와 피가 든 목동맥, 몸통에는 폐와 장기, 갈비뼈와 척추, 다리뼈 속에는 골수가 있어요. 가운데는 탄도 젤라틴 덩어리예요. 왼쪽 선반의 강철탄(위), 납탄(가운데), 텅스텐 막대(아래)를 발사 도구로 오른쪽으로 끌어 쏘세요. 뼈는 부러지며 뼛조각이 튀고, 근육과 장기는 찢어지면 피가 흘러요. 재질 목록 인체 칸에서 조직을 골라 직접 인형을 만들 수도 있어요.");
        }
        "nuke" => {
            let (wall, co60, concrete, muscle, skin, lead, water, u235, cd, steel, glass, ra) = m!(WALL, CO60, CONCRETE, MUSCLE, SKIN, LEAD, WATER, U235, CD, STEEL, GLASS, RA);
            b.n(0, 200, w - 1, h - 1, wall);
            // 감마선: 코발트-60, 납 벽, 양쪽 근육
            b.np(40, 186, 45, 191, co60); b.np(36, 192, 49, 199, concrete);
            b.np(22, 175, 32, 199, muscle); b.np(21, 174, 33, 174, skin);
            b.np(54, 150, 57, 199, lead); b.np(60, 175, 70, 199, muscle); b.np(59, 174, 71, 174, skin);
            // 원자로: 물 수조, 농축 우라늄 연료봉, 그 사이 카드뮴 제어봉
            b.np(130, 110, 133, 199, concrete); b.np(287, 110, 290, 199, concrete); b.np(134, 196, 286, 199, concrete);
            b.n(134, 118, 286, 195, water);
            for k in 0..6 { let x = 150 + k * 22; b.np(x, 140, x + 2, 195, u235); }
            for k in 0..5 { let x = 160 + k * 22; b.np(x, 96, x + 2, 186, cd); }
            // 임계: 떨어져 있는 우라늄 두 덩이
            b.np(338, 184, 349, 199, u235); b.n(392, 184, 403, 199, u235);
            b.n(404, 182, 412, 199, steel);
            // 유리병 속 라듐
            b.np(440, 180, 441, 199, glass); b.np(462, 180, 463, 199, glass); b.np(442, 198, 461, 199, glass);
            b.n(448, 193, 455, 197, ra);
            b.tools(tl("unpin"), ERASE); b.s.view = Some(6);
            b.text("원자로와 방사선", "방사선 보기로 열었어요. 왼쪽 코발트-60은 감마선을 뿜어요. 왼쪽 근육은 그대로 맞아 서서히 상하고, 납 벽 뒤 근육은 멀쩡해요. 가운데 물속 연료봉(농축 우라늄) 사이에 카드뮴 제어봉이 꽂혀 있어요. 핀 뽑기로 제어봉 윗부분을 눌러 풀면 떨어지고, 잡기로 끌어 올리면 물이 중성자를 늦춰 연쇄 반응이 커지고 물이 끓어요. 오른쪽 우라늄 두 덩이는 하나로는 임계 질량이 안 돼요. 오른쪽 덩이를 왼쪽에 붙이면 폭주해요. 맨 오른쪽 유리병 속 라듐은 빛나며 라돈 기체를 내요. 1번 키로 기본 보기.");
        }
        "chem" => {
            let (wall, glass, water, li, na, k, rb, cs, cl, hg, fe, magnet, metal, ni, copper, cell, heater, ga, p) = m!(WALL, GLASS, WATER, LI, NA, K, RB, CS, CL, HG, FE, MAGNET, METAL, NI, COPPER, CELL, HEATER, GA, P);
            let gases = [b.m("HE"), b.m("NE"), b.m("AR"), b.m("KR"), b.m("XE"), b.m("H")];
            b.n(0, 200, w - 1, h - 1, wall);
            // 물통 위 알칼리 금속
            b.np(10, 150, 11, 199, glass); b.np(150, 150, 151, 199, glass); b.np(12, 198, 149, 199, glass); b.n(12, 165, 149, 197, water);
            for (i, t) in [li, na, k, rb, cs].into_iter().enumerate() { let i = i as i32; b.np(20 + i * 26, 140, 25 + i * 26, 144, t); }
            // 닫힌 유리 상자 속 나트륨과 염소
            b.np(165, 160, 166, 199, glass); b.np(205, 160, 206, 199, glass); b.np(167, 160, 204, 161, glass); b.np(167, 198, 204, 199, glass);
            b.n(170, 190, 180, 197, na); b.n(181, 166, 203, 197, cl);
            // 수은 위에 뜬 쇠
            b.np(215, 180, 216, 199, glass); b.np(255, 180, 256, 199, glass); b.np(217, 198, 254, 199, glass); b.n(217, 186, 254, 197, hg);
            b.n(228, 172, 238, 177, fe);
            // 자석, 쇳가루, 니켈, 구리
            b.np(270, 186, 279, 199, magnet);
            b.n(292, 194, 305, 199, metal); b.n(312, 192, 317, 199, ni); b.n(326, 192, 331, 199, copper);
            // 기체 방전관
            for (i, t) in gases.into_iter().enumerate() {
                let x = 350 + i as i32 * 21;
                b.np(x, 120, x, 170, glass); b.np(x + 8, 120, x + 8, 170, glass);
                b.n(x + 1, 123, x + 7, 167, t); b.np(x + 1, 120, x + 7, 122, copper); b.np(x + 1, 168, x + 7, 170, copper);
                b.np(x + 3, 112, x + 5, 119, copper); b.n(x + 2, 108, x + 6, 111, cell);
            }
            // 가열판 위 갈륨, 물속 인
            b.np(350, 196, 370, 199, heater); b.n(356, 190, 364, 195, ga);
            b.np(385, 182, 386, 199, glass); b.np(405, 182, 406, 199, glass); b.np(387, 198, 404, 199, glass); b.n(387, 186, 404, 197, water); b.n(392, 192, 398, 196, p);
            b.tools(tl("unpin"), ERASE);
            b.text("원소 반응", "왼쪽 물통 위에 리튬, 나트륨, 칼륨, 루비듐, 세슘이 고정돼 있어요. 핀 뽑기로 하나씩 눌러 떨어뜨려 보세요. 아래로 갈수록 격렬해요. 유리 상자 안에서는 나트륨이 염소 기체와 만나 소금이 돼요. 수은 위에는 쇠가 떠 있고, 빨간 자석은 쇳가루와 니켈은 당기지만 구리는 못 당겨요. 오른쪽 유리관에는 헬륨, 네온, 아르곤, 크립톤, 제논, 수소가 들어 있어 전지의 전기로 저마다 다른 색으로 빛나요. 가열판 위 갈륨은 금방 녹고, 물속 백린은 물을 빼면 저절로 불이 붙어요.");
        }
        "range" => {
            let (wall, steel, tung, wood, glass, tnt, stone, water) = m!(WALL, STEEL, TUNG, WOOD, GLASS, TNT, STONE, WATER);
            b.r(0, 172, w - 1, h - 1, wall);
            b.r(0, 120, 70, 123, wall);
            b.r(6, 113, 21, 116, steel); b.r(4, 108, 23, 109, tung); b.r(28, 115, 47, 116, wood); b.disc(56, 115, 2, glass);
            // 폭약 탄은 위쪽 작은 선반에 따로 둔다: 아래 줄 탄을 오른쪽으로 쏠 때 들이받지 않게
            b.r(58, 104, 70, 105, wall); b.r(63, 100, 67, 103, tnt);
            b.rp(104, 92, 105, 171, glass); b.rp(130, 92, 135, 171, wood); b.rp(160, 92, 163, 171, stone); b.rp(190, 92, 192, 171, steel);
            b.r(212, 158, 225, 171, wood); b.r(227, 158, 240, 171, wood); b.r(219, 144, 232, 157, wood); b.r(222, 134, 229, 143, stone);
            b.rp(250, 14, 318, 17, steel);
            let rope = b.r(283, 18, 283, 58, steel); b.pin_rect(283, 18, 283, 18);
            b.rect(278, 59, 288, 68, wood, false, Some(rope));
            b.rp(258, 118, 259, 171, glass); b.rp(312, 118, 313, 171, glass);
            b.r(260, 132, 311, 171, water);
            b.tools(tl("launch"), ERASE);
            b.text("관통 시험장", "왼쪽 선반에 강철, 나무, 유리, 폭약으로 만든 탄이 있어요. 발사 도구로 탄을 누르고 오른쪽으로 끌었다 놓으세요. 쏜 모양은 탄으로 등록돼서 빈 곳에서 끌면 같은 탄이 또 나가요. 직접 그린 모양도 똑같이 쏠 수 있어요.");
        }
        "bridge" => {
            let (wall, stone, water, wood, steel, tnt, sand) = m!(WALL, STONE, WATER, WOOD, STEEL, TNT, SAND);
            b.r(0, 172, w - 1, h - 1, wall);
            b.rp(0, 100, 46, 171, stone); b.rp(274, 100, 319, 171, stone);
            b.r(47, 140, 273, 171, water);
            b.r(30, 95, 290, 99, wood); b.pin_rect(30, 95, 46, 99); b.pin_rect(274, 95, 290, 99);
            for x in [96, 156, 216] { b.r(x, 100, x + 3, 171, stone); }
            b.r(110, 85, 125, 94, steel); b.r(160, 80, 174, 94, stone); b.r(205, 88, 212, 94, tnt);
            b.r(10, 40, 80, 60, sand); b.rp(0, 61, 90, 63, wood);
            b.r(150, 20, 160, 24, steel);
            b.tools(tl("launch"), None);
            b.text("무너지는 다리", "나무 다리는 양쪽 절벽에 고정돼 있고, 물속 돌기둥 세 개가 가운데를 받쳐요. 발사 도구로 강철 덩어리를 기둥에 쏘거나 다리 위 폭약을 맞혀 보세요. 받침을 잃은 다리는 제 무게로 휘다가 끊어져요.");
        }
        "tank" => {
            let (wall, glass, water, oil, wood, stone, steel, sand) = m!(WALL, GLASS, WATER, OIL, WOOD, STONE, STEEL, SAND);
            b.r(0, 172, w - 1, h - 1, wall);
            b.rp(60, 60, 62, 171, glass); b.rp(258, 60, 260, 171, glass); b.rp(63, 169, 257, 171, glass);
            b.r(63, 84, 257, 168, water); b.r(63, 76, 257, 83, oil);
            b.r(90, 60, 140, 66, wood); b.r(180, 30, 196, 44, stone); b.r(220, 20, 232, 30, steel);
            b.r(280, 140, 310, 171, sand);
            b.r(10, 150, 25, 153, steel);
            b.tools(tl("launch"), None);
            b.text("유리 수조", "왼쪽 아래 강철 막대를 수조 쪽으로 쏘면 유리가 깨져 물이 새어 나와요. 기름층에 불을 붙이거나 가열 도구로 물을 끓여 보세요.");
        }
        "tower" => {
            let (wall, stone, tnt, glass, gunpow, steel) = m!(WALL, STONE, TNT, GLASS, GUNPOW, STEEL);
            b.r(0, 172, w - 1, h - 1, wall);
            let mut y = 171;
            for lv in 0..4 {
                b.r(112, y - 23, 118, y - 6, stone); b.r(202, y - 23, 208, y - 6, stone);
                if lv == 0 { b.r(110, y - 8, 120, y, tnt); b.r(202, y - 5, 208, y, stone); }
                else { b.r(112, y - 5, 118, y, stone); b.r(202, y - 5, 208, y, stone); }
                b.r(104, y - 27, 216, y - 24, stone);
                y -= 28;
            }
            b.r(150, y - 10, 170, y, glass);
            b.r(20, 150, 60, 171, gunpow);
            b.r(270, 160, 285, 163, steel);
            b.tools(tl("launch"), None);
            b.text("탑 폭파", "왼쪽 기둥 밑에 폭약이 있어요. 오른쪽 강철 막대를 폭약 쪽으로 쏘거나 불을 붙이면 받침을 잃은 층이 미끄러지며 무너져요.");
        }
        "lava" => {
            let (wall, stone, water, ice, molten, sand) = m!(WALL, STONE, WATER, ICE, MOLTEN, SAND);
            b.r(0, 172, w - 1, h - 1, wall);
            b.rp(80, 120, 83, 171, stone); b.rp(236, 120, 239, 171, stone);
            b.r(84, 150, 235, 171, water);
            b.r(120, 120, 150, 140, ice); b.r(180, 110, 200, 125, ice);
            b.r(140, 20, 180, 45, molten);
            b.r(30, 150, 60, 171, sand);
            b.tools(tl("heat"), tl("cool"));
            b.text("용암과 얼음", "용암이 얼음과 물 위로 떨어져요. 3번 키로 온도 보기를 켜 보세요. 왼쪽 클릭은 가열, 오른쪽 클릭은 냉각이에요. 모래를 1600°C 넘게 달구면 녹아서 유리가 돼요.");
        }
        "circuit" => {
            let (wall, cell, copper, tung, glass, brine, acid, stone, water, vine, rubber) = m!(WALL, CELL, COPPER, TUNG, GLASS, BRINE, ACID, STONE, WATER, VINE, RUBBER);
            b.r(0, 172, w - 1, h - 1, wall);
            b.r(28, 98, 33, 106, cell);
            b.rp(34, 102, 199, 102, copper);
            b.rp(200, 100, 206, 104, tung);
            b.rp(206, 105, 206, 152, copper);
            b.rp(188, 135, 189, 171, glass); b.rp(238, 135, 239, 171, glass);
            b.r(190, 150, 237, 171, brine);
            b.rp(255, 125, 256, 171, glass); b.rp(300, 125, 301, 171, glass);
            b.r(257, 145, 299, 171, acid);
            b.r(268, 100, 285, 112, stone);
            b.rp(50, 150, 51, 171, glass); b.rp(130, 150, 131, 171, glass);
            b.r(52, 156, 129, 171, water);
            b.rp(88, 146, 90, 155, vine);
            b.rp(120, 60, 150, 62, rubber);
            b.disc(135, 30, 3, rubber);
            b.tools(tl("zap"), ERASE);
            b.text("전기와 화학", "전지가 구리선으로 전기를 보내요. 텅스텐은 달아오르고, 소금물에서는 가연 가스가 올라와 뜨거운 텅스텐에 닿으면 터져요. 오른쪽 부식액은 돌을 녹이고, 왼쪽 덩굴은 물을 먹고 자라요. 고무공은 튀어요.");
        }
        "armor" => {
            let (wall, tung, steel, lead, titan, alum, ceramic, aramid, concrete) = m!(WALL, TUNG, STEEL, LEAD, TITAN, ALUM, CERAMIC, ARAMID, CONCRETE);
            b.r(0, 172, w - 1, h - 1, wall);
            b.r(0, 88, 26, 89, wall); b.r(2, 84, 23, 87, tung);
            b.r(0, 104, 26, 105, wall); b.r(4, 98, 19, 103, steel);
            b.r(0, 120, 26, 121, wall); b.r(4, 114, 17, 119, lead);
            b.r(0, 136, 26, 137, wall); b.r(4, 130, 19, 135, titan);
            b.r(0, 152, 26, 153, wall); b.r(4, 146, 19, 151, alum);
            b.rp(110, 70, 112, 171, ceramic); b.rp(113, 70, 116, 171, aramid);
            b.rp(150, 70, 153, 171, titan);
            b.rp(185, 70, 196, 171, concrete);
            b.rp(225, 70, 227, 171, steel);
            b.rp(260, 70, 262, 171, lead);
            b.rp(290, 70, 297, 171, alum);
            b.tools(tl("launch"), ERASE);
            b.text("장갑 시험", "왼쪽 선반에 텅스텐, 강철, 납, 티타늄, 알루미늄 탄이 있어요. 오른쪽으로 세라믹+아라미드 복합판, 티타늄, 콘크리트, 강철, 납, 알루미늄 판이 서 있어요. 탄 속도를 바꿔 가며 쏘고 몇 칸을 뚫었는지 비교해 보세요.");
        }
        "bombs" => {
            let (wall, concrete, tnt, hex, frag, cryob, empb, water, copper, steel, thermite, wood) = m!(WALL, CONCRETE, TNT, HEX, FRAG, CRYOB, EMPB, WATER, COPPER, STEEL, THERMITE, WOOD);
            b.r(0, 172, w - 1, h - 1, wall);
            for (x0, t) in [(10, tnt), (60, hex), (110, frag), (160, cryob), (210, empb)] {
                b.rp(x0, 150, x0 + 1, 171, concrete); b.rp(x0 + 28, 150, x0 + 29, 171, concrete); b.r(x0 + 10, 160, x0 + 19, 171, t);
            }
            b.r(170, 140, 189, 149, water);
            b.rp(222, 120, 300, 121, copper); b.rp(298, 122, 300, 150, copper); b.r(296, 151, 302, 156, tnt);
            b.rp(222, 122, 223, 159, copper);
            b.rp(258, 100, 290, 103, steel); b.r(262, 92, 286, 99, thermite);
            let mut x = 0; while x < 320 { b.rp(x + 20, 40, x + 22, 80, wood); x += 50; }
            b.tools(tl("fire"), ERASE);
            b.text("폭약 시험장", "왼쪽부터 폭약, 고성능 폭약, 파편 폭약, 냉기 폭탄, 전자기 폭탄이에요. 점화 도구로 하나씩 눌러 보세요. 고성능 폭약은 불로는 안 터지니 옆 폭약을 먼저 터뜨리거나 전기를 흘려야 해요. 오른쪽 강철판 위 테르밋도 점화해 보세요. 속도를 10%쯤으로 낮추면 슬로모션으로 볼 수 있어요.");
        }
        "cannon" | "cannon2" => {
            // cannon2 '무연화약 대포': 같은 포신·포탄에 약실만 무연화약(점화 구멍은 실제 포처럼 흑색 화약 점화약), 과녁에 강철판을 더함
            let sp = key == "cannon2";
            // 화약 대포 (src/cannon.rs 시험과 같은 꼴): 안지름 6칸(6.5 cm) 강철 포신 140칸(1.5 m), 벽 4칸, 뒤는 막힘.
            // 약실에 흑색 화약 12×6칸(86 g), 그 앞에 포신에 꼭 맞는 강철 포탄 8×6칸(374 g). 약실 위 점화 구멍에 화약을 채워 두었다
            let (wall, steel, gp, wood, concrete) = m!(WALL, STEEL, GUNPOW, WOOD, CONCRETE);
            b.n(0, 200, w - 1, h - 1, wall);
            let (x0, yc, bore, thick, len) = (40, 180, 6, 4, 140);
            let (y0, y1) = (yc - bore / 2, yc - bore / 2 + bore);
            let gb = b.grp();
            for x in x0 - thick..x0 + len { for y in y0 - thick..y1 + thick {
                if x >= x0 && y >= y0 && y < y1 { continue; }
                b.nr(x, y, x, y, steel, true, Some(gb));
                // 안쪽 면 줄을 0.1칸 바깥으로 (같은 화소라 가스는 못 샌다): 포탄이 벽 입자 줄 턱에 걸려 멈추지 않게
                if x >= x0 { if let Some(i) = b.idx(x, y) { b.s.off[i] = if y == y0 - 1 { -0.1 } else if y == y1 { 0.1 } else { 0.0 }; } }
            } }
            // 받침
            b.np(x0 + 10, y1 + thick, x0 + 14, 199, steel); b.np(x0 + len - 30, y1 + thick, x0 + len - 26, 199, steel);
            // 점화 구멍 (약실 위, 화약으로 채움)
            let vx = x0 + 3;
            for y in y0 - thick..y0 { b.nr(vx, y, vx, y, gp, false, Some(0)); }
            let charge = if sp { b.m("SPOW") } else { gp };
            b.n(x0 + 1, y0, x0 + 12, y1 - 1, charge);
            b.nr(x0, y0, x0, y1 - 1, charge, false, Some(0));
            b.n(x0 + 13, y0, x0 + 20, y1 - 1, steel);
            // 과녁: 나무 판과 콘크리트 벽
            b.np(330, 150, 335, 199, wood);
            b.np(420, 120, 431, 199, concrete);
            if sp {
                // 강철판 2칸(2.2 cm, 바닥에 고정) — 나무와 콘크리트 사이
                b.np(375, 140, 376, 199, steel);
                b.tools(tl("fire"), ERASE);
                b.text("무연화약 대포", "약실에 무연화약을 넣은 대포예요. 같은 무게의 흑색 화약보다 가스를 3배 넘게 내서 포탄이 1.5배쯤 빨리(약 700~800 m/s) 나가고, 흰 연기가 거의 없어요. 점화 구멍은 실제 포처럼 흑색 화약이 불씨 역할을 해요. 점화 도구로 포신 뒤쪽 위 점화 구멍을 눌러 보세요. 과녁은 나무판, 강철판(2.2 cm), 콘크리트 벽이에요.");
                return Some(b.s);
            }
            b.tools(tl("fire"), ERASE);
            b.text("화약 대포", "점화 도구로 포신 뒤쪽 위의 점화 구멍(화약)을 누르면 약실 화약이 타면서 가스 압력으로 포탄이 날아가요. 슬로모션(1~10%)으로 보면 포신 안에서 빨라지는 게 보여요. 직접 만들 때는 고정한 강철로 한쪽이 막힌 포신을 그리고, 안에 화약, 그 앞에 구멍을 꽉 채우는 포탄을 넣고, 화약까지 이어지는 점화 구멍을 남겨 두세요.");
        }
        "empty" => {
            let (wall, stone) = m!(WALL, STONE);
            b.r(0, 172, w - 1, h - 1, wall);
            b.tools(Some(Pick::Mat(stone)), None);
            b.text("빈 실험대", "재질을 골라 그려 보세요. 그린 고체는 덩어리째 떨어져요.");
        }
        _ => return None,
    }
    Some(b.s)
}

/// 스케치를 엔진 입자로 바꾼다. 호출 전에 엔진을 비워 둘 것.
pub fn commit(e: &mut Engine, s: &Sketch) -> usize {
    let mut gmap = std::collections::HashMap::new();
    let mut n = 0;
    for i in 0..s.t.len() {
        let t = s.t[i]; if t == 0 { continue; }
        let solid = e.db.mats[t].kind == K_SOLID;
        let g = if solid && s.oid[i] > 0 { *gmap.entry(s.oid[i]).or_insert_with(|| e.new_group()) } else { 0.0 };
        let (x, y) = ((i as i32 % s.w) as f32 + 0.5, (i as i32 / s.w) as f32 + 0.5 + s.off[i]);
        let o = SpawnOpt { group: g, flags: if s.pin[i] { engine::F_PIN } else { 0 }, aux: (s.aux[i] != 0.0).then_some(s.aux[i]), ..Default::default() };
        if e.spawn(x, y, t, o).is_some() { n += 1; }
    }
    n
}

/// 장면마다 아직 없는 재질 (시작할 때 한 번 계산)
pub fn availability(db: &MatDb) -> Vec<Vec<String>> {
    LIST.iter().map(|sc| build(db, sc.key).map(|s| s.missing).unwrap_or_else(|| vec!["?".into()])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_scenes_build() {
        let db = MatDb::load();
        for sc in LIST.iter() {
            let s = build(&db, sc.key).expect(sc.key);
            assert!(s.missing.is_empty(), "{}: {:?}", sc.key, s.missing);
            let n = s.t.iter().filter(|&&t| t > 0).count();
            assert!(n > 1000, "{} has {}", sc.key, n);
            println!("{} {} cells", sc.key, n);
        }
    }
}
