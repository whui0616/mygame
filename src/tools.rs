// 그리기 도구와 조작: 붓 모양·크기, 자유 그리기·선·사각형·채우기, 포스 도구, 속성 지정,
// 고정 그리기, 영역 도장(복사·잘라내기·붙여넣기·회전·뒤집기), 화면 확대·이동, 돋보기.
// main.rs는 패널과 그림판 영역에서 이 모듈을 부르기만 한다.
use crate::engine::{self, Boom, Engine, Launch, Op, SpawnOpt};
use crate::mats::{self, MatDb};
use crate::prop::{self, PropPass, PropU};
use eframe::egui;

#[derive(Clone, PartialEq)]
pub enum Sel { Mat(usize), Tool(String) }

/// 이 모듈이 더하는 도구 (재질 표에 없는 것)
pub const T_PROP: &str = "prop";

pub const SHAPES: [&str; 7] = ["원", "네모", "세모", "마름모", "가로줄", "세로줄", "흩뿌리기"];

/// 붓 모양 안인지: 가운데 칸에서 (dx, dy), 가로·세로 반지름 rx, ry. 셰이더 phys.wgsl의 brushIn과 같은 식이어야 한다
pub fn brush_in(shape: usize, dx: i32, dy: i32, rx: i32, ry: i32) -> bool {
    if dx.abs() > rx || dy.abs() > ry { return false; }
    match shape {
        1 => true,
        2 => ry == 0 || (dy >= -ry && dx.abs() * 2 * ry <= (dy + ry + 1) * rx),
        3 => rx == 0 || ry == 0 || dx.abs() * ry + dy.abs() * rx <= rx * ry,
        4 => dy.abs() <= ry / 6,
        5 => dx.abs() <= rx / 6,
        _ => {
            let (ex, ey) = (rx as f32 * rx as f32 + 0.8 * rx as f32, ry as f32 * ry as f32 + 0.8 * ry as f32);
            (dx * dx) as f32 * ey + (dy * dy) as f32 * ex <= ex * ey
        }
    }
}

/// 칸 묶음의 바깥 테두리만 칸 경계를 따라 그린다 (브러쉬 미리보기: 실제 칠해지는 칸 모양 그대로). cs는 칸 한 변(격자 단위)
fn draw_cells(p: &egui::Painter, cells: &[(i32, i32)], cs: f32, to_scr: &dyn Fn([f32; 2]) -> egui::Pos2, st: egui::Stroke) {
    if cells.is_empty() { return; }
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for &(x, y) in cells { x0 = x0.min(x); y0 = y0.min(y); x1 = x1.max(x); y1 = y1.max(y); }
    let (bw, bh) = ((x1 - x0 + 3) as usize, (y1 - y0 + 3) as usize);
    let mut m = vec![false; bw * bh];
    let id = |x: i32, y: i32| (y - y0 + 1) as usize * bw + (x - x0 + 1) as usize;
    for &(x, y) in cells { m[id(x, y)] = true; }
    let pt = |x: i32, y: i32| to_scr([x as f32 * cs, y as f32 * cs]);
    // 가로 경계: 위·아래 칸이 다르면 경계. 같은 줄에서 이어지는 것은 한 선으로
    for y in y0..=y1 + 1 {
        let mut run: Option<i32> = None;
        for x in x0..=x1 + 1 {
            let e = x <= x1 && m[id(x, y)] != m[id(x, y - 1)];
            match (e, run) { (true, None) => run = Some(x), (false, Some(s)) => { p.line_segment([pt(s, y), pt(x, y)], st); run = None; } _ => {} }
        }
    }
    for x in x0..=x1 + 1 {
        let mut run: Option<i32> = None;
        for y in y0..=y1 + 1 {
            let e = y <= y1 && m[id(x, y)] != m[id(x - 1, y)];
            match (e, run) { (true, None) => run = Some(y), (false, Some(s)) => { p.line_segment([pt(x, s), pt(x, y)], st); run = None; } _ => {} }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mode { Free, Line, Rect, Fill }

#[derive(Clone, Copy, PartialEq)]
enum StampMode { Select, Cut, Place }

#[derive(Clone, Copy)]
struct Cell { x: i32, y: i32, t: usize, f: i32, g: f32, temp: f32, hp: f32, aux: f32, elec: f32, deco: f32 }

pub struct Stamp { pub name: String, w: i32, h: i32, cells: Vec<Cell>, tex: Option<egui::TextureHandle> }

/// 속성 도구가 바꿀 수 있는 값: (이름, vec4 칸, 성분, 기본값, 최소, 최대)
const PROPS: [(&str, u32, u32, f32, f32, f32); 6] = [
    ("온도 (°C)", 1, 1, 1000.0, -273.0, 6000.0),
    ("내구", 1, 2, 100.0, 0.0, 100000.0),
    ("보조 값 (수명 등)", 1, 3, 0.0, -100000.0, 100000.0),
    ("전기", 2, 2, 20.0, 0.0, 100.0),
    ("속도 가로 (칸/초)", 0, 2, 0.0, -1500.0, 1500.0),
    ("속도 세로 (칸/초)", 0, 3, 0.0, -1500.0, 1500.0),
];

#[derive(Clone, Copy)]
pub struct CanvasInfo { pub rect: egui::Rect, pub origin: egui::Pos2, pub ppc: f32, pub held: bool, pub at: Option<(f32, f32)> }
impl Default for CanvasInfo { fn default() -> Self { Self { rect: egui::Rect::NOTHING, origin: egui::Pos2::ZERO, ppc: 1.0, held: false, at: None } } }

#[derive(Clone, Copy)]
struct Press { right: bool, mode: Mode, s: [f32; 2], last: [f32; 2] }

pub struct Tools {
    pub sel: Sel,
    pub sel_r: Sel,
    /// 붓 가로 크기 (칸 수 = 2×크기−1)
    pub brush: f32,
    /// 붓 세로 크기 (가로와 따로: Alt+휠)
    pub brush_h: f32,
    pub shape: usize,
    pub mode: Mode,
    pub force: f32,
    pub set_t: f32,
    pub color: [u8; 3],
    pub boom: f32,
    pub replace: bool,
    pub pin_mode: bool,
    pub erase_only: bool,
    pub fan_dir: usize,
    prop_k: usize, prop_v: [f32; 6], prop_add: bool, prop_done: bool,
    /// 지금 긋는 획: (덩어리 번호, 오른쪽 버튼인지). 획 하나가 덩어리 하나가 되고, 긋는 동안은 고정했다가 떼면 놓아 준다
    stroke: Option<(f32, bool)>,
    release: f32,
    press: Option<Press>,
    /// 마지막 그림판 영역 (발사 도구 등 다른 모듈이 덧그리기·입력에 씀): 화면 영역, 칸 (0,0)의 화면 위치, 칸당 화면 크기, 누르는 중, 커서 칸 좌표
    pub cv: CanvasInfo,
    pan: Option<(egui::Pos2, [f32; 2], bool)>,
    erase_mat: i32,
    dv: [f32; 2],
    /// 칸마다 재질 번호 (0 = 빈 칸): 읽어 온 상태 + 이번에 칠한 칸
    occ: Vec<u16>,
    /// 마지막 읽기 이후 칠한 칸 (칸, 재질, 프레임): 읽기 결과가 늦게 와도 같은 칸에 겹쳐 만들지 않게
    spawn_log: Vec<(usize, u16, u64)>,
    stamp_mode: Option<StampMode>,
    clip: Option<Stamp>,
    /// Ctrl+C / Ctrl+X로 고른 영역: 복사만 하고 붙이기는 Ctrl+V를 누를 때 (S·X 단독은 바로 붙이기 모드)
    clip_hold: bool,
    pub stamps: Vec<Stamp>,
    stamp_seq: u32,
    /// 화면 확대 배율과 가운데 (칸 좌표)
    pub zoom: f32,
    center: [f32; 2],
    /// 돋보기: 꺼짐 / 커서 따라가기 / 한 자리에 고정 (칸 좌표)
    mag: Mag,
    /// 돋보기 배율 (그림판에 보이는 크기 대비)
    mag_k: f32,
    /// 돋보기를 고정한 왼쪽 클릭이 아직 눌려 있음 (그리기·발사로 넘기지 않음)
    mag_eat: bool,
    /// 이번 프레임에 그린 돋보기 창 자리 (커서 정보를 그 아래에 띄운다)
    pub mag_rect: Option<egui::Rect>,
    mag_tex: egui::TextureId,
    prop: PropPass,
    /// 붙이기 붓이 이번 프레임에 지나간 칸 (프레임마다 한 번 덩어리 합치기)
    weld_cells: std::collections::HashSet<usize>,
    /// 붙이기로 지금 누르는 동안 합친 덩어리 수 (알림용)
    weld_n: usize,
    msg: Option<(String, std::time::Instant)>,
    /// 놓는 중인 벡터 그림 (SVG 윤곽선), 마지막으로 놓은 것 (다시 꺼내기), 확정 요청 (main.rs가 되돌리기 기록을 먼저 남김)
    vimg: Option<crate::vecimg::Place>,
    vlast: Option<crate::vecimg::Place>,
    vcommit: bool,
    /// 벡터 그림을 놓을 때 고체를 고정해서 놓기
    pub vpin: bool,
    /// 벡터 그림 끌어 옮기기: 누른 자리와 그림 가운데의 차이
    vdrag: Option<[f32; 2]>,
    /// 미리보기 칸 그림 (같은 자리·재질이면 다시 안 만듦)
    vtex: Option<(egui::TextureHandle, u64)>,
    /// 밑그림: 화면에만 반투명으로 깔리는 그림 파일 (물리 영향 없음). 그 위에서 붓으로 따라 그린다
    ul: Option<Underlay>,
    w: usize, h: usize,
    full: bool,
}

/// 밑그림: 그림 가운데 자리(칸), 칸/그림 화소, 불투명도(0~1), 보이기, 위치·크기 맞추는 중
pub struct Underlay { name: String, tex: egui::TextureHandle, tex_lines: egui::TextureHandle, lines: bool, px: [f32; 2], pos: [f32; 2], scale: f32, alpha: f32, show: bool, adjust: bool, drag: Option<[f32; 2]> }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mag { Off, Follow, Lock([f32; 2], f32) }

/// 돋보기 창의 화면 영역과, 그 안에 보이는 칸 범위 (왼쪽 위 sx·sy, 칸 수 zw·zh, 칸당 화면 크기 k)
#[derive(Clone, Copy)]
struct MagGeo { r: egui::Rect, sx: f32, sy: f32, zw: f32, zh: f32, k: f32 }
impl MagGeo {
    fn to_sim(&self, p: egui::Pos2) -> [f32; 2] { [self.sx + (p.x - self.r.min.x) / self.k, self.sy + (p.y - self.r.min.y) / self.k] }
    fn to_scr(&self, s: [f32; 2]) -> egui::Pos2 { egui::pos2(self.r.min.x + (s[0] - self.sx) * self.k, self.r.min.y + (s[1] - self.sy) * self.k) }
}

fn rnd() -> f32 {
    use std::cell::Cell as C;
    thread_local!(static S: C<u64> = const { C::new(0x2545F4914F6CDD1D) });
    S.with(|s| { let mut x = s.get(); x ^= x << 13; x ^= x >> 7; x ^= x << 17; s.set(x); (x >> 40) as f32 / (1u64 << 24) as f32 })
}

impl Tools {
    pub fn new(eng: &Engine, mag_tex: egui::TextureId) -> Self {
        let (w, h) = (eng.w as usize, eng.h as usize);
        Tools {
            sel: Sel::Mat(eng.db.id("SAND")), sel_r: Sel::Mat(0), brush: 4.0, brush_h: 4.0, shape: 0, mode: Mode::Free,
            force: 5.0, set_t: 1000.0, color: [240, 140, 60], boom: 10.0, replace: false, pin_mode: false, erase_only: false, fan_dir: 0,
            prop_k: 0, prop_v: PROPS.map(|p| p.3), prop_add: false, prop_done: false,
            stroke: None, release: 0.0, press: None, cv: CanvasInfo::default(), pan: None, erase_mat: -1, dv: [0.0; 2],
            occ: vec![0; w * h], spawn_log: Vec::new(),
            stamp_mode: None, clip: None, clip_hold: false, stamps: Vec::new(), stamp_seq: 0,
            zoom: 1.0, center: [w as f32 / 2.0, h as f32 / 2.0], mag: Mag::Off, mag_k: 4.0, mag_eat: false, mag_rect: None, mag_tex,
            prop: PropPass::new(eng), weld_cells: Default::default(), weld_n: 0, msg: None,
            vimg: None, vlast: None, vcommit: false, vpin: true, vdrag: None, vtex: None, ul: None, w, h, full: false,
        }
    }

    fn flash(&mut self, s: impl Into<String>) { self.msg = Some((s.into(), std::time::Instant::now())); }

    pub fn sel_name(s: &Sel, db: &MatDb) -> String {
        match s {
            Sel::Mat(0) => "지우개".into(),
            Sel::Mat(m) => db.mats[*m].name.clone(),
            Sel::Tool(t) if t == T_PROP => "속성 지정".into(),
            Sel::Tool(t) => db.tools.get(t).map(|x| x.name.clone()).unwrap_or(t.clone()),
        }
    }

    // ───────────── 빈 칸 관리
    pub fn clear_occ(&mut self) { self.occ.fill(0); self.spawn_log.clear(); }
    pub fn rebuild_occ(&mut self, eng: &Engine) {
        self.occ.fill(0);
        for s in 0..eng.rb.n {
            let q = eng.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
            let p = eng.rb.data[s * 8];
            let (x, y) = (p[0] as usize, p[1] as usize);
            if p[0] >= 0.0 && p[1] >= 0.0 && x < self.w && y < self.h { self.occ[y * self.w + x] = q[0] as u16; }
        }
        // 읽기 시작 뒤에 칠한 칸은 아직 결과에 없으니 다시 표시
        let f = eng.rb.frame;
        self.spawn_log.retain(|&(_, _, at)| at > f);
        for &(i, t, _) in &self.spawn_log { self.occ[i] = t; }
    }
    fn occ_at(&self, x: i32, y: i32) -> u16 { if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h { u16::MAX } else { self.occ[y as usize * self.w + x as usize] } }
    fn mark(&mut self, eng: &Engine, x: i32, y: i32, t: usize) {
        let i = y as usize * self.w + x as usize;
        self.occ[i] = t as u16; self.spawn_log.push((i, t as u16, eng.frame_no + 1));
    }

    // ───────────── 붓
    /// 붓의 가로·세로 반지름 (칸)
    fn rxy(&self) -> (i32, i32) { ((self.brush.round() as i32 - 1).max(0), (self.brush_h.round() as i32 - 1).max(0)) }
    fn r(&self) -> i32 { let (a, b) = self.rxy(); a.max(b) }
    /// 붓 모양 안인지 (가운데 칸에서 dx, dy). 물리 셰이더 도구(phys.wgsl brushIn)와 같은 식이라 칠해지는 칸과 셰이더 도구 칸이 같다
    fn in_brush(&self, dx: i32, dy: i32, rx: i32, ry: i32) -> bool { brush_in(self.shape, dx, dy, rx, ry) }
    fn brush_cells(&self, cx: i32, cy: i32, mut f: impl FnMut(i32, i32)) {
        let (rx, ry) = self.rxy();
        for dy in -ry..=ry { for dx in -rx..=rx {
            if !self.in_brush(dx, dy, rx, ry) { continue; }
            let (x, y) = (cx + dx, cy + dy);
            if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h { continue; }
            f(x, y);
        } }
    }
    /// 선 긋기(paint_line)가 붓을 찍는 자리들
    fn line_points(&self, a: [f32; 2], b: [f32; 2]) -> Vec<[f32; 2]> {
        let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        let (rx, ry) = self.rxy();
        let step = (rx.min(ry) as f32 * 0.5).max(1.0);
        let n = (len / step).ceil().max(1.0) as i32;
        (0..=n).map(|k| { let f = k as f32 / n as f32; [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f] }).collect()
    }
    /// 미리보기에 쓸 붓: 누르는 중이면 그 버튼의 것. 안 누를 때 왼쪽이 붓 없는 도구(발사·잡기·번개 등)면 오른쪽 버튼 붓을 흐리게 (dim)
    fn preview_sel(&self, ctx: &egui::Context, eng: &Engine) -> (&Sel, bool) {
        if let Some(p) = self.press { return (if p.right { &self.sel_r } else { &self.sel }, false); }
        let (pd, sd) = ctx.input(|i| (i.pointer.primary_down(), i.pointer.secondary_down()));
        if sd && !pd { return (&self.sel_r, false); }
        if pd || self.has_brush(eng, &self.sel) { (&self.sel, false) } else { (&self.sel_r, true) }
    }
    fn has_brush(&self, eng: &Engine, sel: &Sel) -> bool {
        match sel {
            Sel::Mat(_) => true,
            Sel::Tool(n) => n == "boom" || ["attract", "repel", "vortex", "mix", "wind", "push", "vac"].contains(&n.as_str())
                || (eng.db.tools.get(n).map(|t| t.brush).unwrap_or(n == T_PROP) && ![crate::world::T_BLACK, crate::world::T_WHITE, crate::world::T_PORTAL].contains(&n.as_str())),
        }
    }
    /// 붓 미리보기 칸: (칸 목록, 칸 한 변). 칠하기·지우기·붓 도구가 실제로 건드릴 칸과 같다. 선 긋기 중이면 선 전체
    fn preview_cells(&self, eng: &Engine, sel: &Sel, c: [f32; 2]) -> Option<(Vec<(i32, i32)>, f32)> {
        if let Sel::Tool(n) = sel {
            if crate::circuit::Circuit::is_wall_tool(n) {
                let r = self.r() as f32 + 0.5;
                let mut v: Vec<(i32, i32)> = match self.press.filter(|p| p.mode == Mode::Line) {
                    Some(p) => self.line_points(p.s, c).into_iter().flat_map(|q| crate::circuit::Circuit::tool_cells(q, r)).collect(),
                    None => crate::circuit::Circuit::tool_cells(c, r),
                };
                v.sort_unstable(); v.dedup();
                return Some((v, crate::circuit::WC as f32));
            }
            let brush_tool = eng.db.tools.get(n).map(|t| t.brush).unwrap_or(n == T_PROP);
            if !brush_tool || [crate::world::T_BLACK, crate::world::T_WHITE, crate::world::T_PORTAL].contains(&n.as_str()) { return None; }
        }
        let mut v = Vec::new();
        match self.press.map(|p| p.mode) {
            Some(Mode::Rect) | Some(Mode::Fill) => return None,
            Some(Mode::Line) => {
                let p = self.press.unwrap();
                for q in self.line_points(p.s, c) { self.brush_cells(q[0].floor() as i32, q[1].floor() as i32, |x, y| v.push((x, y))); }
                v.sort_unstable(); v.dedup();
            }
            _ => self.brush_cells(c[0].floor() as i32, c[1].floor() as i32, |x, y| v.push((x, y))),
        }
        Some((v, 1.0))
    }
    /// 붓 크기 한 단계 (가로 w, 세로 h 중 고른 쪽만)
    fn brush_step(&mut self, d: f32, w: bool, h: bool) {
        if w { self.brush = (self.brush + d).clamp(1.0, 40.0); }
        if h { self.brush_h = (self.brush_h + d).clamp(1.0, 40.0); }
    }
    fn area_r(&self) -> f32 { self.brush.max(self.brush_h) + 4.0 }

    fn spawn_mat(&mut self, eng: &mut Engine, x: i32, y: i32, t: usize, jitter: bool, one_shot: bool) {
        let (kind, mpin) = (eng.db.mats[t].kind, eng.db.mats[t].pin);
        let mut o = SpawnOpt::default();
        if kind == mats::K_SOLID && !mpin {
            o.group = self.stroke.map(|s| s.0).unwrap_or_else(|| eng.new_group());
            if self.pin_mode { o.flags = engine::F_PIN; }
            else if !one_shot { o.flags = engine::F_PIN; self.release = o.group; }
        }
        if eng.db.ids.get("FAN") == Some(&t) { o.aux = Some(self.fan_dir as f32 + 10.0 * self.force); }
        if eng.db.ids.get("PUMP") == Some(&t) || eng.db.ids.get("SUCK") == Some(&t) { o.aux = Some(self.force); }
        let (mut fx, mut fy) = (x as f32 + 0.5, y as f32 + 0.5);
        if jitter && kind != mats::K_SOLID { fx += (rnd() - 0.5) * 0.3; fy += (rnd() - 0.5) * 0.3; }
        if eng.spawn(fx, fy, t, o).is_none() {
            if !self.full { self.full = true; self.flash("입자 칸이 가득 찼어요. 일부를 지우면 다시 그릴 수 있어요."); }
            return;
        }
        self.mark(eng, x, y, t);
    }
    /// 붓 자리 하나에 재질 칠하기
    fn paint_mat(&mut self, eng: &mut Engine, cx: i32, cy: i32, t: usize, free: bool) {
        let kind = eng.db.mats[t].kind;
        let is_fire = eng.db.ids.get("FIRE") == Some(&t);
        let spray = self.shape == 6;
        let mut cells = Vec::new();
        self.brush_cells(cx, cy, |x, y| cells.push((x, y)));
        for (x, y) in cells {
            let o = self.occ_at(x, y);
            if o != 0 && !(self.replace && o as usize != t) { continue; }
            if spray && rnd() > 0.12 { continue; }
            if is_fire && rnd() > 0.3 { continue; }
            if free && !spray {
                let skip = match kind { mats::K_POWDER => 0.55, mats::K_LIQUID => 0.3, mats::K_GAS => 0.6, _ => 0.0 };
                if rnd() < skip { continue; }
            }
            if o != 0 { self.prop.mark(x, y); }
            self.spawn_mat(eng, x, y, t, true, !free);
        }
    }
    /// 붓 자리 하나에 지우개 (칸 표시 → 프레임 전에 없애기)
    fn erase_at(&mut self, cx: i32, cy: i32) {
        let mut cells = Vec::new();
        self.brush_cells(cx, cy, |x, y| cells.push((x, y)));
        for (x, y) in cells {
            let o = self.occ_at(x, y);
            if self.erase_mat >= 0 && o as i32 != self.erase_mat { continue; }
            self.prop.mark(x, y);
            if o != u16::MAX { self.occ[y as usize * self.w + x as usize] = 0; }
        }
    }
    /// 물리 셰이더 도구 동작 하나 (원 또는 사각형)
    fn tool_op(&self, eng: &Engine, name: &str, at: [f32; 2], rect: Option<[f32; 4]>, t_for_replace: usize) -> Option<Op> {
        let code = match name {
            "heat" => 1, "cool" => 2, "settemp" => 3, "pin" => 4, "unpin" => 5, "paint" => 6, "unpaint" => 7, "zap" => 8, "fire" => 9,
            "attract" => 11, "repel" => 12, "vortex" => 13, "mix" => 14, "weld" => 15, "replace" => 16, _ => return None,
        };
        let area = matches!(name, "attract" | "repel" | "vortex" | "mix");
        let r = if area { self.area_r() } else { self.r() as f32 + 0.5 };
        // 붓 도구는 칠하기 붓과 같은 칸 모양으로 (셰이더가 brushIn으로 같은 칸을 고른다): rect = [가로 반지름, 세로 반지름, 가운데 칸 x, y]
        let (rx, ry) = self.rxy();
        let (rect, brush_shape) = match rect {
            Some(rc) => (Some(rc), 0),
            None if !area => (Some([rx as f32, ry as f32, at[0].floor(), at[1].floor()]), 2 + self.shape as i32),
            None => (None, 0),
        };
        let c = self.color;
        let _ = eng;
        Some(Op { tool: code, tp: at, tr: r, tf: self.force, tset: self.set_t, tcol: (c[0] as f32 + c[1] as f32 * 256.0 + c[2] as f32 * 65536.0).max(1.0), tmat: t_for_replace as i32, rect, brush_shape, grab_idx: -1, ..Default::default() })
    }

    /// 자유 그리기 중 한 점 (선분의 끝점마다 부름)
    fn paint_at(&mut self, eng: &mut Engine, at: [f32; 2], sel: &Sel, free: bool, running: bool) {
        let (cx, cy) = (at[0].floor() as i32, at[1].floor() as i32);
        match sel {
            Sel::Mat(0) => self.erase_at(cx, cy),
            Sel::Mat(t) => self.paint_mat(eng, cx, cy, *t, free),
            Sel::Tool(name) if eng.world.paint_tool(name, at) => {}
            Sel::Tool(name) if eng.circuit.paint_tool(name, at, self.r() as f32 + 0.5) => {}
            Sel::Tool(name) => match name.as_str() {
                "wind" => {
                    let l = (self.dv[0] * self.dv[0] + self.dv[1] * self.dv[1]).sqrt();
                    if running && l > 0.05 { eng.air_point(Boom { x: at[0], y: at[1], r: self.area_r(), pow: [self.dv[0] / l * 0.01 * self.force, self.dv[1] / l * 0.01 * self.force, 0.0, 0.0] }); }
                }
                "push" | "vac" => {
                    if running { eng.air_point(Boom { x: at[0], y: at[1], r: self.area_r(), pow: [0.0, 0.0, if name == "push" { 0.35 } else { -0.35 } * self.force / 5.0, 0.0] }); }
                }
                "fire" => {
                    let fire = eng.db.id("FIRE");
                    let mut cells = Vec::new();
                    self.brush_cells(cx, cy, |x, y| cells.push((x, y)));
                    for (x, y) in cells { if self.occ_at(x, y) == 0 && rnd() < 0.12 { self.spawn_mat(eng, x, y, fire, true, true); } }
                }
                T_PROP => {
                    let mut cells = Vec::new();
                    self.brush_cells(cx, cy, |x, y| cells.push((x, y)));
                    for (x, y) in cells { self.prop.mark(x, y); }
                }
                "weld" => {
                    let mut cells = Vec::new();
                    self.brush_cells(cx, cy, |x, y| cells.push((x, y)));
                    for (x, y) in cells { self.weld_cells.insert(y as usize * self.w + x as usize); }
                }
                "unweld" => {
                    let mut cells = Vec::new();
                    self.brush_cells(cx, cy, |x, y| cells.push((x, y)));
                    for (x, y) in cells { self.prop.mark(x, y); }
                }
                _ => {}
            },
        }
    }
    fn paint_line(&mut self, eng: &mut Engine, a: [f32; 2], b: [f32; 2], sel: &Sel, free: bool, running: bool, queue_tools: bool) {
        let tstep = (self.brush.min(self.brush_h) as i32 / 2).max(1);
        for (k, p) in self.line_points(a, b).into_iter().enumerate() {
            let k = k as i32;
            self.paint_at(eng, p, sel, free, running);
            if queue_tools && k % tstep == 0 { if let Some(o) = self.sel_op(eng, sel, p, None) { eng.tool_q.push_back(o); } }
        }
    }
    fn sel_op(&self, eng: &Engine, sel: &Sel, at: [f32; 2], rect: Option<[f32; 4]>) -> Option<Op> {
        match sel {
            Sel::Tool(n) => self.tool_op(eng, n, at, rect, 0),
            _ => None,
        }
    }
    fn rect_cells(&self, a: [f32; 2], b: [f32; 2]) -> (i32, i32, i32, i32) {
        let ax = (a[0].min(b[0]).floor() as i32).max(0); let bx = (a[0].max(b[0]).floor() as i32).min(self.w as i32 - 1);
        let ay = (a[1].min(b[1]).floor() as i32).max(0); let by = (a[1].max(b[1]).floor() as i32).min(self.h as i32 - 1);
        (ax, ay, bx, by)
    }
    fn paint_rect(&mut self, eng: &mut Engine, a: [f32; 2], b: [f32; 2], sel: &Sel) {
        let (ax, ay, bx, by) = self.rect_cells(a, b);
        match sel {
            Sel::Mat(0) => { for y in ay..=by { for x in ax..=bx {
                if self.erase_mat >= 0 && self.occ_at(x, y) as i32 != self.erase_mat { continue; }
                self.prop.mark(x, y); self.occ[y as usize * self.w + x as usize] = 0;
            } } }
            Sel::Mat(t) => {
                let t = *t;
                for y in ay..=by { for x in ax..=bx {
                    let o = self.occ_at(x, y);
                    if o != 0 && !(self.replace && o as usize != t) { continue; }
                    if o != 0 { self.prop.mark(x, y); }
                    self.spawn_mat(eng, x, y, t, true, true);
                } }
            }
            Sel::Tool(n) if n == T_PROP || n == "unweld" => { for y in ay..=by { for x in ax..=bx { self.prop.mark(x, y); } } }
            Sel::Tool(n) if n == "weld" => {
                for y in ay..=by { for x in ax..=bx { self.weld_cells.insert(y as usize * self.w + x as usize); } }
                if let Some(o) = self.sel_op(eng, sel, [0.0, 0.0], Some([ax as f32, ay as f32, bx as f32 + 1.0, by as f32 + 1.0])) { eng.tool_q.push_back(o); }
            }
            Sel::Tool(_) => {
                if let Some(o) = self.sel_op(eng, sel, [0.0, 0.0], Some([ax as f32, ay as f32, bx as f32 + 1.0, by as f32 + 1.0])) { eng.tool_q.push_back(o); }
            }
        }
    }
    /// 채우기: 빈 곳을 누르면 막힌 빈 공간을, 재질을 누르면 이어진 같은 재질을 통째로 바꾼다
    fn flood_fill(&mut self, eng: &mut Engine, at: [f32; 2], sel: &Sel) {
        let (x0, y0) = (at[0].floor() as i32, at[1].floor() as i32);
        let start = self.occ_at(x0, y0); if start == u16::MAX { return; }
        let t = match sel { Sel::Mat(t) => *t, Sel::Tool(n) if n == T_PROP => usize::MAX, _ => { self.flash("채우기는 재질, 지우개, 속성 지정에서만 돼요."); return; } };
        if t != usize::MAX && t != 0 && start as usize == t { return; }
        if t == 0 && start == 0 { return; }
        let (w, h) = (self.w as i32, self.h as i32);
        let mut seen = vec![false; self.w * self.h];
        let mut st = vec![(x0, y0)]; seen[y0 as usize * self.w + x0 as usize] = true;
        let mut cells = Vec::new();
        while let Some((x, y)) = st.pop() {
            cells.push((x, y));
            for (nx, ny) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                if nx < 0 || ny < 0 || nx >= w || ny >= h { continue; }
                let i = ny as usize * self.w + nx as usize;
                if !seen[i] && self.occ[i] == start { seen[i] = true; st.push((nx, ny)); }
            }
        }
        if start != 0 { for &(x, y) in &cells { self.prop.mark(x, y); } }
        if t == usize::MAX || t == 0 { if t == 0 { for &(x, y) in &cells { self.occ[y as usize * self.w + x as usize] = 0; } } return; }
        // 고체로 채우면 한 덩어리
        self.stroke = Some((eng.new_group(), false));
        for (x, y) in cells { self.spawn_mat(eng, x, y, t, false, true); }
        self.stroke = None;
    }

    /// 핀 박기·뽑기 + Ctrl+Shift+클릭: 누른 자리의 고체 덩어리(이어 붙은 한 물체)를 통째로 고정하거나 고정을 푼다
    fn pin_group(&mut self, eng: &mut Engine, at: [f32; 2], pin: bool) {
        eng.read_sync();
        let (x, y) = (at[0].floor() + 0.5, at[1].floor() + 0.5);
        let d = &eng.rb.data;
        // 누른 칸의 고체 (없으면 가장 가까운 입자)
        let s = (0..eng.rb.n).filter(|&s| {
            let q = d[s * 8 + 1]; let p = d[s * 8];
            q[0] > 0.5 && (p[0] - x).abs() < 1.0 && (p[1] - y).abs() < 1.0 && eng.db.mats.get(q[0] as usize).is_some_and(|m| m.kind == mats::K_SOLID)
        }).min_by(|&a, &b| { let da = (d[a * 8][0] - x).powi(2) + (d[a * 8][1] - y).powi(2); let db = (d[b * 8][0] - x).powi(2) + (d[b * 8][1] - y).powi(2); da.total_cmp(&db) });
        let Some(s) = s else { self.flash("누른 자리에 고체가 없어요."); return; };
        let g = d[s * 8 + 2][0];
        let name = eng.db.mats[d[s * 8 + 1][0] as usize].name.clone();
        if g < 0.5 { self.flash(format!("{}은(는) 덩어리에서 떨어진 조각이라 통째로 고를 수 없어요. 붓으로 칠해 주세요.", name)); return; }
        let (mut n, mut np) = (0usize, 0usize);
        for k in 0..eng.rb.n {
            let q = d[k * 8 + 1]; let r = d[k * 8 + 2];
            if q[0] < 0.5 || (r[0] - g).abs() >= 0.5 { continue; }
            if !eng.db.mats.get(q[0] as usize).is_some_and(|m| m.kind == mats::K_SOLID) { continue; }
            n += 1; if (r[1] as i32) & engine::F_PIN != 0 { np += 1; }
        }
        eng.shoot.released.retain(|r| (r - g).abs() >= 0.5);
        eng.shoot.pin_ops.push((g, pin));
        if pin { self.flash(format!("{} 덩어리 전체(입자 {}개)를 고정했어요.", name, n)); }
        else { self.flash(format!("{} 덩어리 전체(입자 {}개, 고정돼 있던 것 {}개)의 고정을 풀었어요.", name, n, np)); }
    }

    /// 획을 마치면 긋는 동안 고정해 둔 덩어리를 놓아 준다
    fn end_stroke(&mut self, eng: &mut Engine) {
        self.stroke = None;
        if self.release > 0.0 { eng.shoot.released.push(self.release); self.release = 0.0; } // 다음 단계 시작에 고정 풀기 (일시정지 중 여러 획도 모두)
    }

    // ───────────── 도장
    fn copy_stamp(&mut self, eng: &mut Engine, a: [f32; 2], b: [f32; 2], cut: bool) {
        let (ax, ay, bx, by) = self.rect_cells(a, b);
        let (w, h) = (bx - ax + 1, by - ay + 1);
        if w < 2 || h < 2 { return; }
        eng.read_sync();
        self.rebuild_occ(eng);
        let mut seen = std::collections::HashSet::new();
        let mut cells = Vec::new();
        for s in 0..eng.rb.n {
            let q = eng.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
            let p = eng.rb.data[s * 8]; let r = eng.rb.data[s * 8 + 2];
            let (x, y) = (p[0].floor() as i32, p[1].floor() as i32);
            if x < ax || x > bx || y < ay || y > by || !seen.insert((x, y)) { continue; }
            // 깨짐 표시는 덩어리에서 떨어져 나온 조각(덩어리 번호 0)만 옮긴다: 덩어리 번호가 남은 깨진 입자를 붙이면 결합 없이 어둡게 남았다
            cells.push(Cell { x: x - ax, y: y - ay, t: q[0] as usize, f: (r[1] as i32) & (engine::F_PIN | if r[0] > 0.5 { 0 } else { engine::F_BROKEN }), g: r[0], temp: q[1], hp: q[2], aux: q[3], elec: r[2], deco: r[3] });
        }
        if cells.is_empty() { self.flash("고른 영역에 입자가 없어요."); return; }
        self.stamp_seq += 1;
        let n = cells.len();
        let st = Stamp { name: format!("도장 {} ({}×{})", self.stamp_seq, w, h), w, h, cells, tex: None };
        if cut { for y in ay..=by { for x in ax..=bx { self.prop.mark(x, y); self.occ[y as usize * self.w + x as usize] = 0; } } }
        let what = if cut { "잘라냈어요" } else { "복사했어요" };
        if self.clip_hold { self.flash(format!("{}×{} 영역(입자 {}개)을 {}. Ctrl+V로 붙이기 (온도·결합·고정 상태도 같이 가요)", w, h, n, what)); }
        else { self.flash(format!("{}×{} 영역(입자 {}개)을 {}. 붙이기 모드예요: 클릭해서 놓기 · R 회전 · H/V 뒤집기 · Esc 끝내기", w, h, n, what)); }
        self.stamps.push(Stamp { name: st.name.clone(), w, h, cells: st.cells.clone(), tex: None });
        if self.stamps.len() > 16 { self.stamps.remove(0); }
        self.clip = Some(st);
        self.stamp_mode = if self.clip_hold { None } else { Some(StampMode::Place) };
        self.clip_hold = false;
    }
    fn transform_clip(&mut self, k: u8) {
        let Some(c) = self.clip.as_mut() else { return };
        let (w, h) = (c.w, c.h);
        for cl in &mut c.cells {
            let (x, y) = (cl.x, cl.y);
            (cl.x, cl.y) = match k { 0 => (h - 1 - y, x), 1 => (w - 1 - x, y), _ => (x, h - 1 - y) };
        }
        if k == 0 { c.w = h; c.h = w; }
        c.tex = None;
    }
    fn paste(&mut self, eng: &mut Engine, at: [f32; 2]) {
        let Some(c) = self.clip.take() else { return };
        let (ox, oy) = ((at[0] - c.w as f32 / 2.0).round() as i32, (at[1] - c.h as f32 / 2.0).round() as i32);
        let mut map: std::collections::HashMap<u32, f32> = Default::default();
        let mut skipped = 0;
        for cl in &c.cells {
            let (x, y) = (ox + cl.x, oy + cl.y);
            if self.occ_at(x, y) != 0 { if self.occ_at(x, y) != u16::MAX { skipped += 1; } continue; }
            let g = if cl.g > 0.5 { *map.entry(cl.g.to_bits()).or_insert_with(|| eng.new_group()) } else { 0.0 };
            if eng.spawn(x as f32 + 0.5, y as f32 + 0.5, cl.t, SpawnOpt { group: g, flags: cl.f, temp: Some(cl.temp), hp: Some(cl.hp), aux: Some(cl.aux), elec: cl.elec, deco: cl.deco, ..Default::default() }).is_some() {
                self.mark(eng, x, y, cl.t);
            }
        }
        if skipped > 0 { self.flash(format!("이미 입자가 있는 칸 {}개는 건너뛰었어요.", skipped)); }
        self.clip = Some(c);
    }
    fn clip_tex(&mut self, ctx: &egui::Context, db: &MatDb) -> Option<(egui::TextureId, [i32; 2])> {
        let c = self.clip.as_mut()?;
        if c.tex.is_none() {
            let mut img = egui::ColorImage::filled([c.w as usize, c.h as usize], egui::Color32::TRANSPARENT);
            for cl in &c.cells {
                let m = &db.mats[cl.t].c;
                img[(cl.x as usize, cl.y as usize)] = egui::Color32::from_rgba_unmultiplied(m[0], m[1], m[2], 170);
            }
            c.tex = Some(ctx.load_texture("stamp", img, egui::TextureOptions::NEAREST));
        }
        Some((c.tex.as_ref().unwrap().id(), [c.w, c.h]))
    }

    // ───────────── 화면 확대
    fn view(&self) -> ([f32; 2], [f32; 2]) {
        let (w, h) = (self.w as f32, self.h as f32);
        let (vw, vh) = (w / self.zoom, h / self.zoom);
        let cx = self.center[0].clamp(vw / 2.0, w - vw / 2.0); let cy = self.center[1].clamp(vh / 2.0, h - vh / 2.0);
        ([cx - vw / 2.0, cy - vh / 2.0], [vw, vh])
    }
    fn zoom_at(&mut self, sim: [f32; 2], nz: f32) {
        let (min, size) = self.view();
        let f = [(sim[0] - min[0]) / size[0], (sim[1] - min[1]) / size[1]];
        self.zoom = nz.clamp(1.0, 16.0);
        let (w, h) = (self.w as f32 / self.zoom, self.h as f32 / self.zoom);
        self.center = [sim[0] - f[0] * w + w / 2.0, sim[1] - f[1] * h + h / 2.0];
        let (min, size) = self.view();
        self.center = [min[0] + size[0] / 2.0, min[1] + size[1] / 2.0];
    }

    // ───────────── 키보드
    pub fn keys(&mut self, ctx: &egui::Context, eng: &mut Engine) {
        if ctx.egui_wants_keyboard_input() { return; }
        use egui::Key;
        // Ctrl+C / Ctrl+X: 영역을 끌어서 복사·잘라내기, Ctrl+V: 붙이기 모드 (클릭해서 놓기). 단독 X·V 키보다 먼저 가져간다
        let (cc, cx, cv) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::COMMAND, Key::C), i.consume_key(egui::Modifiers::COMMAND, Key::X), i.consume_key(egui::Modifiers::COMMAND, Key::V)));
        if cc { self.stamp_mode = Some(StampMode::Select); self.clip_hold = true; self.flash("복사할 영역을 끌어서 고르세요 (Esc 취소)"); }
        if cx { self.stamp_mode = Some(StampMode::Cut); self.clip_hold = true; self.flash("잘라낼 영역을 끌어서 고르세요 (Esc 취소)"); }
        if self.vimg.is_some() {
            let enter = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
            if enter { self.vcommit = true; }
        } else if self.ul.as_ref().is_some_and(|u| u.adjust) {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter) || i.consume_key(egui::Modifiers::NONE, Key::Escape)) { if let Some(u) = self.ul.as_mut() { u.adjust = false; u.drag = None; } }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::U)) {
            match self.ul.as_mut() { Some(u) => { u.show = !u.show; let m = if u.show { "밑그림 보이기" } else { "밑그림 숨김 (U로 다시 보이기)" }; self.flash(m); } None => self.flash("밑그림이 없어요. Ctrl+O나 끌어다 놓기로 PNG·JPG 그림을 여세요."), }
        }
        if cv { if self.clip.is_some() { self.stamp_mode = Some(StampMode::Place); self.flash("클릭해서 놓기 · R 회전 · H/V 뒤집기 · Esc 끝내기"); } else { self.flash("먼저 Ctrl+C를 누르고 영역을 끌어서 복사하세요."); } }
        let (pressed, z) = ctx.input(|i| {
            let ks = [Key::Tab, Key::OpenBracket, Key::CloseBracket, Key::Q, Key::S, Key::X, Key::L, Key::R, Key::H, Key::V, Key::Escape, Key::Num0, Key::Home];
            // Z 단독 (누르고 있을 때의 반복 입력과 Ctrl+Z 되돌리기·Ctrl+Shift+Z 다시 하기는 빼고)
            let z = i.events.iter().any(|e| matches!(e, egui::Event::Key { key: Key::Z, pressed: true, repeat: false, modifiers, .. } if !(modifiers.ctrl || modifiers.command || modifiers.alt || modifiers.mac_cmd)));
            (ks.iter().filter(|k| i.key_pressed(**k)).copied().collect::<Vec<_>>(), z)
        });
        if z {
            if self.mag == Mag::Off { self.mag = Mag::Follow; self.flash("돋보기: 왼쪽 클릭으로 그 자리에 고정 · 휠로 배율 · Z로 끄기"); }
            else { self.mag = Mag::Off; self.mag_eat = false; }
        }
        for k in pressed {
            match k {
                Key::Tab => self.shape = (self.shape + 1) % SHAPES.len(),
                Key::OpenBracket => self.brush_step(-1.0, true, true),
                Key::CloseBracket => self.brush_step(1.0, true, true),
                Key::Q => { self.pin_mode = !self.pin_mode; self.flash(if self.pin_mode { "고정 그리기 켬: 새로 그린 고체가 그 자리에 고정돼요." } else { "고정 그리기 끔" }); }
                Key::S => { self.stamp_mode = Some(StampMode::Select); self.clip_hold = false; self.flash("복사할 영역을 끌어서 고르세요 (Esc 취소)"); }
                Key::X => { self.stamp_mode = Some(StampMode::Cut); self.clip_hold = false; self.flash("잘라낼 영역을 끌어서 고르세요 (Esc 취소)"); }
                Key::L => if self.clip.is_some() { self.stamp_mode = Some(StampMode::Place); } else { self.flash("먼저 S를 누르고 영역을 끌어서 복사하세요."); },
                Key::R if self.vimg.is_some() => if let Some(v) = self.vimg.as_mut() { v.rot = (v.rot + 90.0 + 180.0).rem_euclid(360.0) - 180.0; },
                Key::H if self.vimg.is_some() => if let Some(v) = self.vimg.as_mut() { v.flip_h = !v.flip_h; },
                Key::V if self.vimg.is_some() => if let Some(v) = self.vimg.as_mut() { v.flip_v = !v.flip_v; },
                Key::R => if self.stamp_mode == Some(StampMode::Place) { self.transform_clip(0); },
                Key::H => if self.stamp_mode == Some(StampMode::Place) { self.transform_clip(1); },
                Key::V => if self.stamp_mode == Some(StampMode::Place) { self.transform_clip(2); },
                Key::Escape if self.vimg.is_some() => { self.vimg = None; self.vdrag = None; self.flash("벡터 그림 놓기를 취소했어요."); }
                Key::Escape => { self.clip_hold = false; self.mag = Mag::Off; self.mag_eat = false; self.stamp_mode = None; self.press = None; self.end_stroke(eng); }
                Key::Num0 | Key::Home => { self.zoom = 1.0; }
                _ => {}
            }
        }
    }

    /// 돋보기 창 자리: m = 확대할 곳 (칸), m_x = 그곳의 화면 x, k = 칸당 화면 크기 (고정 때 정한 값, 없으면 지금 배율로)
    fn mag_geo(&self, rect: egui::Rect, m: [f32; 2], m_x: f32, k: f32) -> MagGeo {
        let (w, h) = (self.w as f32, self.h as f32);
        let size = egui::vec2(480.0f32.min(rect.width() * 0.45), 288.0f32.min(rect.height() * 0.45));
        // 판 전체를 넘지 않고, 적어도 3칸은 보이게
        let k = k.max(size.x / w).max(size.y / h).min(size.x / 3.0);
        let (zw, zh) = (size.x / k, size.y / k);
        let sx = (m[0] - zw / 2.0).clamp(0.0, w - zw); let sy = (m[1] - zh / 2.0).clamp(0.0, h - zh);
        let pos = if m_x < rect.center().x { egui::pos2(rect.max.x - size.x - 16.0, rect.min.y + 16.0) } else { egui::pos2(rect.min.x + 16.0, rect.min.y + 16.0) };
        MagGeo { r: egui::Rect::from_min_size(pos, size), sx, sy, zw, zh, k }
    }

    /// 지금 왼쪽 클릭이 돋보기 고정에 쓰이는지 (main.rs가 되돌리기 기록을 남기지 않게)
    pub fn mag_takes_click(&self, ctx: &egui::Context) -> bool {
        self.mag == Mag::Follow && ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary) && !i.pointer.secondary_down())
    }

    // ───────────── 오른쪽 패널의 도구 설정
    pub fn panel(&mut self, ui: &mut egui::Ui, eng: &mut Engine) {
        let db = &eng.db;
        ui.label(format!("왼쪽 버튼: {}   ·   오른쪽 버튼: {}", Self::sel_name(&self.sel, db), Self::sel_name(&self.sel_r, db)));
        ui.horizontal_wrapped(|ui| {
            ui.label("그리기");
            for (m, n, tip) in [(Mode::Free, "자유", "끌어서 그리기"), (Mode::Line, "선", "Shift + 끌기로도 돼요"), (Mode::Rect, "사각형", "Ctrl + 끌기로도 돼요"), (Mode::Fill, "채우기", "Ctrl + Shift + 클릭으로도 돼요. 빈 곳은 막힌 공간, 재질은 이어진 같은 재질 전체")] {
                ui.selectable_value(&mut self.mode, m, n).on_hover_text(tip);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("붓 모양");
            for (k, n) in SHAPES.iter().enumerate() { ui.selectable_value(&mut self.shape, k, *n).on_hover_text("Tab으로 바꾸기"); }
        });
        ui.add(egui::Slider::new(&mut self.brush, 1.0..=40.0).step_by(1.0).text("붓 가로")).on_hover_text("휠: 가로·세로 같이 · Shift+휠: 가로만 · [ ]: 같이");
        ui.add(egui::Slider::new(&mut self.brush_h, 1.0..=40.0).step_by(1.0).text("붓 세로")).on_hover_text("휠: 가로·세로 같이 · Alt+휠: 세로만 · [ ]: 같이");
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.pin_mode, "고정 그리기 (Q)").on_hover_text("새로 그린 고체가 움직이지 않고 그 자리에 고정돼요. 이미 있는 것은 도구 칸의 핀 박기·핀 뽑기로 바꿔요.");
            ui.checkbox(&mut self.replace, "덮어 그리기").on_hover_text("다른 재질 위에 그리면 그 자리를 이 재질로 바꿔요.");
            ui.checkbox(&mut self.erase_only, "누른 재질만 지우기").on_hover_text("지우개가 처음 누른 칸의 재질만 지워요.");
        });
        // 고른 항목에 맞는 설정
        let sels = [self.sel.clone(), self.sel_r.clone()];
        let has = |n: &str| sels.iter().any(|s| matches!(s, Sel::Tool(t) if t == n));
        let has_mat = |k: &str| sels.iter().any(|s| matches!(s, Sel::Mat(m) if db.ids.get(k) == Some(m)));
        if ["heat", "cool", "attract", "repel", "vortex", "mix", "wind", "push", "vac"].iter().any(|n| has(n)) || has_mat("FAN") || has_mat("PUMP") || has_mat("SUCK") {
            ui.add(egui::Slider::new(&mut self.force, 1.0..=10.0).step_by(1.0).text("세기"));
        }
        if has_mat("FAN") { ui.horizontal_wrapped(|ui| { ui.label("바람 방향"); for (k, a) in ["→", "↓", "←", "↑"].iter().enumerate() { ui.selectable_value(&mut self.fan_dir, k, *a); } }); }
        if has("settemp") { ui.add(egui::Slider::new(&mut self.set_t, -273.0..=4000.0).text("맞출 온도 °C")); }
        if has("paint") { ui.horizontal_wrapped(|ui| { ui.label("색"); ui.color_edit_button_srgb(&mut self.color); }); }
        if has("boom") { ui.add(egui::Slider::new(&mut self.boom, 3.0..=40.0).text("폭발 크기")); }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let b = egui::Button::new("속성 지정").selected(self.sel == Sel::Tool(T_PROP.into()));
            let r = ui.add(b).on_hover_text("붓 아래 입자의 값을 직접 바꿔요. 왼쪽 클릭: 왼쪽 버튼에 지정 · 오른쪽 클릭: 오른쪽 버튼에 지정");
            if r.clicked() { self.sel = Sel::Tool(T_PROP.into()); }
            if r.secondary_clicked() { self.sel_r = Sel::Tool(T_PROP.into()); }
            egui::ComboBox::from_id_salt("propk").selected_text(PROPS[self.prop_k].0).show_ui(ui, |ui| {
                for (k, p) in PROPS.iter().enumerate() { ui.selectable_value(&mut self.prop_k, k, p.0); }
            });
        });
        ui.horizontal_wrapped(|ui| {
            let p = PROPS[self.prop_k];
            ui.add(egui::DragValue::new(&mut self.prop_v[self.prop_k]).range(p.4..=p.5).speed(1.0));
            ui.checkbox(&mut self.prop_add, "더하기").on_hover_text("켜면 값을 정하는 대신 누를 때마다 더해요 (빼려면 음수)");
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label("도장");
            if ui.button("복사 (S · Ctrl+C)").clicked() { self.stamp_mode = Some(StampMode::Select); self.flash("복사할 영역을 끌어서 고르세요 (Esc 취소)"); }
            if ui.button("잘라내기 (X · Ctrl+X)").clicked() { self.stamp_mode = Some(StampMode::Cut); self.flash("잘라낼 영역을 끌어서 고르세요 (Esc 취소)"); }
            if ui.add_enabled(self.clip.is_some(), egui::Button::new("붙이기 (L · Ctrl+V)")).clicked() { self.stamp_mode = Some(StampMode::Place); }
            if ui.add_enabled(self.clip.is_some(), egui::Button::new("회전 (R)")).clicked() { self.transform_clip(0); }
            if ui.add_enabled(self.clip.is_some(), egui::Button::new("↔ (H)")).clicked() { self.transform_clip(1); }
            if ui.add_enabled(self.clip.is_some(), egui::Button::new("↕ (V)")).clicked() { self.transform_clip(2); }
        });
        if !self.stamps.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label("도장 모음");
                let mut pick = None;
                for (k, s) in self.stamps.iter().enumerate().rev() { if ui.small_button(&s.name).on_hover_text("눌러서 붙이기").clicked() { pick = Some(k); } }
                if let Some(k) = pick { let s = &self.stamps[k]; self.clip = Some(Stamp { name: s.name.clone(), w: s.w, h: s.h, cells: s.cells.clone(), tex: None }); self.stamp_mode = Some(StampMode::Place); }
            });
        }
        ui.separator();
        self.vec_panel(ui, eng);
        self.ul_panel(ui);
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("확대 ×{:.1}", self.zoom));
            if ui.small_button("원래대로 (0)").clicked() { self.zoom = 1.0; }
            let mut on = self.mag != Mag::Off;
            if ui.checkbox(&mut on, "돋보기 (Z)").on_hover_text("켜면 커서를 따라다니는 확대 창이 떠요. 왼쪽 클릭: 그 자리에 고정 · 휠: 배율 · Z: 끄기").changed() {
                self.mag = if on { Mag::Follow } else { Mag::Off };
            }
            match self.mag { Mag::Follow => { ui.label(format!("×{:.1}", self.mag_k)); } Mag::Lock(..) => { ui.label("고정"); } Mag::Off => {} }
        });
        ui.label(egui::RichText::new("휠: 붓 크기 (돋보기 켜면 배율) · Shift+휠: 붓 가로만 · Alt+휠: 붓 세로만 · Ctrl+휠: 확대 · 가운데 끌기: 화면 이동 · 가운데 클릭·Alt+클릭: 재질 집기 · Z: 돋보기 (클릭으로 고정)").small().weak());
    }

    // ───────────── 그림판 영역 (입력 + 겹쳐 그리기). 커서의 칸 좌표를 돌려준다
    pub fn canvas(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, eng: &mut Engine, tex: egui::TextureId, running: bool) -> Option<(f32, f32)> {
        let avail = ui.available_size();
        let (w, h) = (self.w as f32, self.h as f32);
        let scale = (avail.x / w).min(avail.y / h).max(0.1);
        let (vmin, vsize) = self.view();
        let uv = egui::Rect::from_min_max(egui::pos2(vmin[0] / w, vmin[1] / h), egui::pos2((vmin[0] + vsize[0]) / w, (vmin[1] + vsize[1]) / h));
        let resp = ui.add(egui::Image::new(egui::load::SizedTexture::new(tex, egui::vec2(w * scale, h * scale))).uv(uv).sense(egui::Sense::click_and_drag()));
        let rect = resp.rect;
        let ppc = rect.width() / vsize[0];
        let to_scr = |s: [f32; 2]| egui::pos2(rect.min.x + (s[0] - vmin[0]) * ppc, rect.min.y + (s[1] - vmin[1]) * ppc);
        // 고정된 돋보기 창 안을 누르면 창 안의 칸에 그린다 (한 칸씩 정밀하게 놓기)
        let lock_geo = if let Mag::Lock(m, k) = self.mag { Some(self.mag_geo(rect, m, to_scr(m).x, k)) } else { None };
        let to_sim = |p: egui::Pos2| match lock_geo.filter(|g| g.r.contains(p)) {
            Some(g) => g.to_sim(p),
            None => [vmin[0] + (p.x - rect.min.x) / ppc, vmin[1] + (p.y - rect.min.y) / ppc],
        };
        // 고정에 쓴 클릭을 뗐으면 다시 평소대로 (같은 프레임에 누르고 뗀 클릭도 이번 프레임엔 먹도록 고정보다 먼저 본다)
        if self.mag_eat && !ctx.input(|i| i.pointer.primary_down()) { self.mag_eat = false; }
        // 따라다니는 돋보기: 왼쪽 클릭은 그리기 대신 그 자리에 고정. 뗄 때까지 이 누름은 그리기·발사로 넘기지 않는다
        if self.mag_takes_click(ctx) && resp.hovered() {
            if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
                let c = to_sim(p);
                let c = [c[0].clamp(0.0, w), c[1].clamp(0.0, h)];
                // 배율도 지금 보이는 그대로 고정 (그 뒤 휠·화면 확대로 바뀌지 않게)
                let k = self.mag_geo(rect, c, p.x, self.mag_k * ppc).k;
                self.mag = Mag::Lock(c, k);
                self.mag_eat = true;
                self.flash("돋보기를 고정했어요. 창 안에서도 그릴 수 있어요 · 휠: 붓 크기 · Z: 끄기");
            }
        }
        {
            let held = !self.mag_eat && resp.is_pointer_button_down_on() && ctx.input(|i| i.pointer.primary_down() || i.pointer.secondary_down());
            let at = resp.interact_pointer_pos().or(resp.hover_pos()).map(|p| { let c = to_sim(p); (c[0], c[1]) });
            self.cv = CanvasInfo { rect, origin: to_scr([0.0, 0.0]), ppc, held, at };
        }
        // 구역 벽 덧그리기 (확대·이동 반영)
        eng.circuit.overlay(&ui.painter().with_clip_rect(rect), egui::Rect::from_min_size(to_scr([0.0, 0.0]), egui::vec2(w * ppc, h * ppc)), ppc);

        let (ptr, pressed_l, pressed_r, pressed_m, down_l, down_r, down_m, mods, wheel) = ctx.input(|i| {
            use egui::PointerButton as B;
            (i.pointer.latest_pos(), i.pointer.button_pressed(B::Primary), i.pointer.button_pressed(B::Secondary), i.pointer.button_pressed(B::Middle),
             i.pointer.primary_down(), i.pointer.secondary_down(), i.pointer.middle_down(), i.modifiers,
             i.events.iter().filter_map(|e| if let egui::Event::MouseWheel { delta, modifiers, .. } = e { Some((delta.y + if modifiers.shift { delta.x } else { 0.0 }, *modifiers)) } else { None }).collect::<Vec<_>>())
        });
        let hovered = resp.hovered();
        let cur = ptr.map(to_sim);
        if let (Some(c), Some(p)) = (cur, self.press) { self.dv = [self.dv[0] * 0.6 + (c[0] - p.last[0]) * 0.4, self.dv[1] * 0.6 + (c[1] - p.last[1]) * 0.4]; }

        // 휠: 붓 크기 가로·세로 같이 (따라다니는 돋보기가 켜져 있으면 돋보기 배율, 고정하면 다시 붓 크기), Shift+휠: 가로만, Alt+휠: 세로만, Ctrl+휠: 화면 확대
        if hovered {
            for (d, m) in wheel {
                if d == 0.0 { continue; }
                if m.ctrl || m.command { if let Some(c) = cur { self.zoom_at(c, self.zoom * if d > 0.0 { 1.25 } else { 0.8 }); } }
                else if let Some(u) = self.ul.as_mut().filter(|u| u.adjust && self.vimg.is_none()) {
                    // 밑그림 맞추는 중: 휠 크기 (커서 자리를 붙잡고)
                    let k = if d > 0.0 { 1.1 } else { 1.0 / 1.1 };
                    if let Some(c) = cur { u.pos = [c[0] + (u.pos[0] - c[0]) * k, c[1] + (u.pos[1] - c[1]) * k]; }
                    u.scale *= k;
                }
                else if let Some(v) = self.vimg.as_mut() {
                    // 벡터 그림 놓는 중: 휠 크기, Shift+휠 선 굵기, Alt+휠 회전 5°
                    if m.shift { v.thick = (v.thick + d.signum()).clamp(1.0, 20.0); }
                    else if m.alt { v.rot = (v.rot + 5.0 * d.signum() + 180.0).rem_euclid(360.0) - 180.0; }
                    else { v.scale *= if d > 0.0 { 1.1 } else { 1.0 / 1.1 }; }
                }
                else if m.shift { self.brush_step(d.signum(), true, false); }
                else if m.alt { self.brush_step(d.signum(), false, true); }
                else if self.mag == Mag::Follow { self.mag_k = (self.mag_k * if d > 0.0 { 1.25 } else { 0.8 }).clamp(1.0, 64.0); }
                else { self.brush_step(d.signum(), true, true); }
            }
        }
        // 가운데 버튼: 끌면 화면 이동, 그냥 누르면 재질 집기
        if pressed_m && hovered { if let Some(p) = ptr { self.pan = Some((p, self.center, false)); } }
        if let Some((p0, c0, moved)) = self.pan {
            if down_m {
                if let Some(p) = ptr {
                    let d = p - p0;
                    if moved || d.length() > 4.0 {
                        self.center = [c0[0] - d.x / ppc, c0[1] - d.y / ppc];
                        let (min, size) = self.view();
                        self.center = [min[0] + size[0] / 2.0, min[1] + size[1] / 2.0];
                        self.pan = Some((p0, c0, true));
                    }
                }
            } else {
                if !moved { if let Some(c) = cur { self.pick(eng, c); } }
                self.pan = None;
            }
        }

        // 벡터 그림 놓는 중: 왼쪽 끌기로 옮기기, 오른쪽 클릭 취소. 그리기는 하지 않는다
        if self.vimg.is_some() {
            if hovered && pressed_r && !pressed_l { self.vimg = None; self.vdrag = None; self.flash("벡터 그림 놓기를 취소했어요."); }
            else if let (Some(v), Some(c)) = (self.vimg.as_mut(), cur) {
                if hovered && pressed_l && !self.mag_eat { self.vdrag = Some([v.pos[0] - c[0], v.pos[1] - c[1]]); }
                if let Some(o) = self.vdrag { if down_l { v.pos = [c[0] + o[0], c[1] + o[1]]; } else { self.vdrag = None; } }
            }
            if self.vcommit { self.vcommit = false; self.vec_commit(eng); }
            return self.finish_canvas(ui, ctx, eng, rect, &to_scr, cur, hovered);
        }
        // 밑그림 맞추는 중: 왼쪽 끌기로 옮기기, 오른쪽 클릭으로 맞추기 끝. 그리기는 하지 않는다
        if self.ul.as_ref().is_some_and(|u| u.adjust) {
            let u = self.ul.as_mut().unwrap();
            if hovered && pressed_r && !pressed_l { u.adjust = false; u.drag = None; }
            else if let Some(c) = cur {
                if hovered && pressed_l && !self.mag_eat { u.drag = Some([u.pos[0] - c[0], u.pos[1] - c[1]]); }
                if let Some(o) = u.drag { if down_l { u.pos = [c[0] + o[0], c[1] + o[1]]; } else { u.drag = None; } }
            }
            return self.finish_canvas(ui, ctx, eng, rect, &to_scr, cur, hovered);
        }
        // 누르기 시작
        if hovered && (pressed_l || pressed_r) && self.press.is_none() && !self.mag_eat {
            if let Some(c) = cur {
                let right = pressed_r && !pressed_l;
                self.full = false;
                if let Some(sm) = self.stamp_mode {
                    if sm == StampMode::Place { if right { self.stamp_mode = None; } else { self.paste(eng, c); } }
                    else if right { self.stamp_mode = None; }
                    else { self.press = Some(Press { right, mode: Mode::Rect, s: c, last: c }); }
                } else if mods.alt && !right {
                    self.pick(eng, c);
                } else {
                    let sel = if right { self.sel_r.clone() } else { self.sel.clone() };
                    let mode = if mods.ctrl && mods.shift { Mode::Fill } else if mods.shift { Mode::Line } else if mods.ctrl || mods.command { Mode::Rect } else { self.mode };
                    self.erase_mat = -1;
                    if sel == Sel::Mat(0) && self.erase_only { let o = self.occ_at(c[0].floor() as i32, c[1].floor() as i32); if o != 0 && o != u16::MAX { self.erase_mat = o as i32; } }
                    self.prop_done = false;
                    if let Sel::Tool(n) = &sel {
                        let brush_tool = eng.db.tools.get(n).map(|t| t.brush).unwrap_or(n == T_PROP);
                        if !brush_tool {
                            if n == "boom" {
                                eng.booms.push(Boom { x: c[0], y: c[1], r: self.boom, pow: [self.boom * 3.0, self.boom * 2.0, 0.0, 0.0] });
                                if running { eng.air_point(Boom { x: c[0], y: c[1], r: self.boom * 1.4, pow: [0.0, 0.0, self.boom * 0.5, 0.0] }); }
                            } else if n == "bolt" { crate::fx::bolt(eng, c[0], c[1]);
                            } else if n != "grab" && n != "launch" { self.flash(format!("{}은(는) 아직 설치형에 없어요.", Self::sel_name(&sel, &eng.db))); }
                            return self.finish_canvas(ui, ctx, eng, rect, &to_scr, cur, hovered);
                        }
                    }
                    if mode == Mode::Fill && matches!(&sel, Sel::Tool(n) if n == "pin" || n == "unpin") { self.pin_group(eng, c, matches!(&sel, Sel::Tool(n) if n == "pin")); }
                    else if mode == Mode::Fill { self.flood_fill(eng, c, &sel); self.apply_prop(eng, &sel); }
                    else {
                        self.press = Some(Press { right, mode, s: c, last: c });
                        if mode == Mode::Free { self.stroke = Some((eng.new_group(), right)); self.paint_at(eng, c, &sel, true, running); }
                    }
                }
            }
        }
        // 누르는 중 / 뗌
        if let Some(mut p) = self.press {
            let still = if p.right { down_r } else { down_l };
            let sel = if p.right { self.sel_r.clone() } else { self.sel.clone() };
            let c = cur.unwrap_or(p.last);
            if let Some(sm) = self.stamp_mode.filter(|m| *m != StampMode::Place) {
                if !still { self.press = None; self.copy_stamp(eng, p.s, c, sm == StampMode::Cut); }
            } else if still {
                if p.mode == Mode::Free {
                    if c != p.last { self.paint_line(eng, p.last, c, &sel, true, running, true); }
                    else { self.paint_at(eng, c, &sel, true, running); }
                    if let Some(o) = self.sel_op(eng, &sel, c, None) { eng.op = o; }
                    self.apply_prop(eng, &sel);
                }
                p.last = c; self.press = Some(p);
            } else {
                match p.mode {
                    Mode::Line => { self.stroke = Some((eng.new_group(), p.right)); self.paint_line(eng, p.s, c, &sel, false, running, true); self.stroke = None; }
                    Mode::Rect => { self.stroke = Some((eng.new_group(), p.right)); self.paint_rect(eng, p.s, c, &sel); self.stroke = None; }
                    _ => {}
                }
                self.prop_done = false;
                self.apply_prop(eng, &sel);
                self.press = None;
                self.end_stroke(eng);
            }
        } else if !(down_l || down_r) && self.stroke.is_some() { self.end_stroke(eng); }
        self.weld_merge(eng);

        self.finish_canvas(ui, ctx, eng, rect, &to_scr, cur, hovered)
    }

    // ───────────── 밑그림 (그림 파일을 화면에만 반투명으로 깔기)
    /// 파일 종류에 따라: SVG는 벡터 그림 놓기, 그림 파일은 밑그림
    pub fn open_path(&mut self, ctx: &egui::Context, p: &std::path::Path) {
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ext == "svg" || ext == "svgz" { self.load_vec(p); } else { self.load_underlay(ctx, p); }
    }
    pub fn load_underlay(&mut self, ctx: &egui::Context, p: &std::path::Path) {
        let img = match image::open(p) { Ok(i) => i.to_rgba8(), Err(e) => { self.flash(format!("그림을 열지 못했어요: {e}")); return; } };
        let (iw, ih) = img.dimensions();
        // 너무 큰 그림은 화면 텍스처 한도에 맞게 줄인다
        let img = if iw.max(ih) > 4096 { let k = 4096.0 / iw.max(ih) as f32; image::imageops::resize(&img, (iw as f32 * k) as u32, (ih as f32 * k) as u32, image::imageops::FilterType::Triangle) } else { img };
        let (iw, ih) = img.dimensions();
        let ci = egui::ColorImage::from_rgba_unmultiplied([iw as usize, ih as usize], img.as_raw());
        let tex = ctx.load_texture("underlay", ci, egui::TextureOptions::LINEAR);
        // 선만 보기: 밝은 바탕은 투명하게, 어두운 선은 밝게 (어두운 게임 화면 위에서 잘 보이게)
        let mut lines = img.clone();
        for p in lines.pixels_mut() {
            let l = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) / 255.0;
            let a = ((1.0 - l) * 1.6).clamp(0.0, 1.0) * p[3] as f32 / 255.0;
            *p = image::Rgba([235, 245, 255, (a * 255.0) as u8]);
        }
        let tex_lines = ctx.load_texture("underlay_lines", egui::ColorImage::from_rgba_unmultiplied([iw as usize, ih as usize], lines.as_raw()), egui::TextureOptions::LINEAR);
        let (vmin, vsize) = self.view();
        let scale = (vsize[0] / iw as f32).min(vsize[1] / ih as f32);
        let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let alpha = self.ul.as_ref().map(|u| u.alpha).unwrap_or(0.6);
        let lines_on = self.ul.as_ref().map(|u| u.lines).unwrap_or(true);
        self.ul = Some(Underlay { name: name.clone(), tex, tex_lines, lines: lines_on, px: [iw as f32, ih as f32], pos: [vmin[0] + vsize[0] / 2.0, vmin[1] + vsize[1] / 2.0], scale, alpha, show: true, adjust: true, drag: None });
        self.flash(format!("{name}을(를) 밑그림으로 깔았어요. 끌어서 옮기고 휠로 크기를 맞춘 뒤 Enter, 그다음 그 위에 붓으로 그리세요."));
    }
    fn ul_open_dialog(&mut self, ctx: &egui::Context) {
        if let Some(p) = rfd::FileDialog::new().add_filter("그림 (PNG·JPG·BMP·WEBP)", &["png", "jpg", "jpeg", "bmp", "webp"]).pick_file() { self.load_underlay(ctx, &p); }
    }
    fn ul_panel(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut open = false; let mut clear = false;
        match self.ul.as_mut() {
            None => { ui.horizontal_wrapped(|ui| {
                ui.label("밑그림");
                if ui.button("그림 깔기… (PNG·JPG)").on_hover_text("그림 파일을 화면에 반투명으로 깔고 그 위에서 붓으로 따라 그려요. 물리에는 영향 없어요. Ctrl+O나 끌어다 놓기로도 돼요.").clicked() { open = true; }
            }); }
            Some(u) => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(format!("밑그림: {}", u.name)).strong());
                });
                ui.add(egui::Slider::new(&mut u.alpha, 0.0..=1.0).text("불투명도"));
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut u.show, "보이기 (U)");
                    ui.checkbox(&mut u.lines, "선만 (바탕 빼기)").on_hover_text("밝은 바탕은 투명하게, 어두운 선은 밝게 보여요. 끄면 원래 그림 그대로");
                    if ui.add(egui::Button::new("위치·크기 맞추기").selected(u.adjust)).on_hover_text("켜면 끌어서 옮기고 휠로 크기를 바꿔요. Enter·Esc·오른쪽 클릭으로 끝").clicked() { u.adjust = !u.adjust; u.drag = None; if u.adjust { u.show = true; } }
                    if ui.button("다른 그림…").clicked() { open = true; }
                    if ui.button("지우기").clicked() { clear = true; }
                });
            }
        }
        if open { self.ul_open_dialog(&ctx); }
        if clear { self.ul = None; }
    }

    // ───────────── 벡터 그림 (SVG 윤곽선을 재질로)
    /// 벡터 그림 놓는 중인지 (main.rs: 그림판 누름으로 되돌리기 기록을 남기지 않게)
    pub fn vec_active(&self) -> bool { self.vimg.is_some() }
    /// 이번 프레임에 벡터 그림을 놓는지 (main.rs가 먼저 되돌리기 기록을 남긴다)
    pub fn vec_commit_pending(&self) -> bool { self.vimg.is_some() && self.vcommit }
    /// SVG 파일을 읽어 놓기 모드로: 지금 보이는 화면의 60%에 맞춘 크기로 가운데에
    pub fn load_vec(&mut self, path: &std::path::Path) {
        match crate::vecimg::load(path) {
            Ok(img) => {
                let (vmin, vsize) = self.view();
                let scale = (vsize[0] * 0.6 / img.size[0]).min(vsize[1] * 0.6 / img.size[1]);
                let n = img.polys.len();
                let name = img.name.clone();
                self.stamp_mode = None; self.press = None;
                self.vimg = Some(crate::vecimg::Place { img, pos: [vmin[0] + vsize[0] / 2.0, vmin[1] + vsize[1] / 2.0], scale, rot: 0.0, flip_h: false, flip_v: false, thick: 1.0 });
                self.flash(format!("{name}: 선 {n}개를 읽었어요. 끌어서 옮기고 휠로 크기를 맞춘 뒤 Enter로 놓으세요 (왼쪽 버튼 재질로)."));
            }
            Err(e) => self.flash(e),
        }
    }
    fn vec_open_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new().add_filter("벡터 그림 (SVG)", &["svg", "svgz"]).pick_file() { self.load_vec(&p); }
    }
    fn vec_panel(&mut self, ui: &mut egui::Ui, eng: &Engine) {
        let mat = match self.sel { Sel::Mat(t) if t > 0 => Some(t), _ => None };
        match self.vimg.as_mut() {
            None => {
                ui.horizontal_wrapped(|ui| {
                    ui.label("벡터 그림");
                    if ui.button("불러오기… (SVG)").on_hover_text("SVG 그림의 윤곽선만 왼쪽 버튼 재질로 그려 넣어요 (속은 안 채움). Ctrl+O나 창에 끌어다 놓기로도 돼요.").clicked() { self.vec_open_dialog(); }
                    if self.vlast.is_some() && ui.button("다시 꺼내기").on_hover_text("마지막으로 놓은 벡터 그림을 같은 크기로 다시 놓기 모드로").clicked() { self.vimg = self.vlast.clone(); }
                });
            }
            Some(v) => {
                ui.label(egui::RichText::new(format!("벡터 그림: {}", v.img.name)).strong());
                let (w0, h0) = (v.img.size[0] * v.scale, v.img.size[1] * v.scale);
                let mut wc = w0;
                if ui.add(egui::Slider::new(&mut wc, 4.0..=self.w as f32 * 2.0).logarithmic(true).text("너비 (칸)")).on_hover_text("휠로도 바꿔요").changed() { v.scale *= wc / w0.max(1e-3); }
                ui.label(egui::RichText::new(format!("높이 {:.0}칸", h0)).small().weak());
                ui.add(egui::Slider::new(&mut v.thick, 1.0..=20.0).step_by(1.0).text("선 굵기 (칸)")).on_hover_text("Shift+휠로도 바꿔요");
                ui.add(egui::Slider::new(&mut v.rot, -180.0..=180.0).step_by(1.0).text("회전 (°)")).on_hover_text("Alt+휠: 5°씩 · R: 90°");
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut v.flip_h, "↔ (H)"); ui.checkbox(&mut v.flip_v, "↕ (V)");
                    ui.checkbox(&mut self.vpin, "고정해서 놓기").on_hover_text("고체 선을 그 자리에 고정해서 놓아요 (끄면 놓자마자 떨어져요).");
                });
                ui.label(format!("재질: {}", mat.map(|t| eng.db.mats[t].name.clone()).unwrap_or("왼쪽 버튼에 재질을 고르세요".into())));
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(mat.is_some(), egui::Button::new("놓기 (Enter)")).clicked() { self.vcommit = true; }
                    if ui.button("취소 (Esc)").clicked() { self.vimg = None; self.vdrag = None; }
                    if ui.button("다른 그림…").clicked() { self.vec_open_dialog(); }
                });
            }
        }
    }
    /// 실제로 칠해질 칸을 왼쪽 버튼 재질 색으로 비춰 보이고, 그림 테두리를 파란 선으로
    fn vec_preview(&mut self, ctx: &egui::Context, eng: &Engine, painter: &egui::Painter, to_scr: &dyn Fn([f32; 2]) -> egui::Pos2) {
        let Some(v) = self.vimg.as_ref() else { return };
        let mat = match self.sel { Sel::Mat(t) if t > 0 => Some(t), _ => None };
        let key = {
            use std::hash::{Hash, Hasher};
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            for f in [v.pos[0], v.pos[1], v.scale, v.rot, v.thick] { f.to_bits().hash(&mut hs); }
            (v.flip_h, v.flip_v, mat, v.img.polys.len(), v.img.name.as_str()).hash(&mut hs);
            hs.finish()
        };
        if self.vtex.as_ref().is_none_or(|t| t.1 != key) {
            let col = mat.map(|t| eng.db.mats[t].c).unwrap_or([255, 255, 255]);
            // 어두운 재질도 보이게 밝기 바닥을 둔다
            let lift = |c: u8| c.max(90);
            let mut img = egui::ColorImage::filled([self.w, self.h], egui::Color32::TRANSPARENT);
            for (x, y) in v.cells(self.w, self.h) { img[(x as usize, y as usize)] = egui::Color32::from_rgba_unmultiplied(lift(col[0]), lift(col[1]), lift(col[2]), 210); }
            self.vtex = Some((ctx.load_texture("vecimg", img, egui::TextureOptions::NEAREST), key));
        }
        let tid = self.vtex.as_ref().unwrap().0.id();
        painter.image(tid, egui::Rect::from_min_max(to_scr([0.0, 0.0]), to_scr([self.w as f32, self.h as f32])), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        let c = v.corners().map(|q| to_scr(q));
        let blue = egui::Stroke::new(1.5, egui::Color32::from_rgb(111, 179, 224));
        for k in 0..4 { painter.line_segment([c[k], c[(k + 1) % 4]], blue); }
    }
    /// 미리보기 칸에 왼쪽 버튼 재질 입자를 놓는다. 고체는 이어진 선 하나가 한 덩어리
    fn vec_commit(&mut self, eng: &mut Engine) {
        let t = match self.sel { Sel::Mat(t) if t > 0 => t, _ => { self.flash("왼쪽 버튼에 재질을 골라 주세요 (지우개·도구로는 못 놓아요)."); return; } };
        let Some(v) = self.vimg.take() else { return };
        eng.read_sync();
        self.rebuild_occ(eng);
        let cells = v.cells(self.w, self.h);
        let comp = crate::vecimg::components(&cells, self.w, self.h);
        let (kind, mpin) = (eng.db.mats[t].kind, eng.db.mats[t].pin);
        let solid = kind == mats::K_SOLID && !mpin;
        let mut groups: std::collections::HashMap<u32, f32> = Default::default();
        let (mut n, mut skipped) = (0usize, 0usize);
        self.full = false;
        for (k, &(x, y)) in cells.iter().enumerate() {
            let o = self.occ_at(x, y);
            if o != 0 && !(self.replace && o as usize != t) { if o != u16::MAX { skipped += 1; } continue; }
            if o != 0 { self.prop.mark(x, y); }
            let mut so = SpawnOpt::default();
            if solid {
                so.group = *groups.entry(comp[k]).or_insert_with(|| eng.new_group());
                if self.vpin { so.flags = engine::F_PIN; }
            }
            if eng.spawn(x as f32 + 0.5, y as f32 + 0.5, t, so).is_none() { self.full = true; break; }
            self.mark(eng, x, y, t);
            n += 1;
        }
        self.apply_prop(eng, &Sel::Mat(t));
        let name = eng.db.mats[t].name.clone();
        let mut m = format!("{}(으)로 선 {}칸을 놓았어요{}.", name, n, if solid { format!(" (덩어리 {}개{})", groups.len(), if self.vpin { ", 고정" } else { "" }) } else { String::new() });
        if skipped > 0 { m += &format!(" 이미 입자가 있는 칸 {skipped}개는 건너뛰었어요 (덮어 그리기를 켜면 바꿔요)."); }
        if self.full { m += " 입자 칸이 가득 차서 일부만 놓았어요."; }
        self.flash(m);
        self.vlast = Some(v);
        self.vtex = None;
    }

    /// 붙이기 붓이 지나간 칸에 걸친 덩어리들을 한 덩어리로 합친다 (프레임마다 한 번). 재질 사이 결합은 같은 붓의 용접 표시가 맺는다
    fn weld_merge(&mut self, eng: &mut Engine) {
        if self.press.is_none() && self.weld_cells.is_empty() { self.weld_n = 0; return; }
        if self.weld_cells.is_empty() { return; }
        let n = eng.merge_groups(&self.weld_cells);
        self.weld_cells.clear();
        if n >= 2 { self.weld_n += n - 1; self.flash(format!("맞닿은 덩어리 {}개를 하나로 붙였어요.", self.weld_n + 1)); }
    }

    /// 칸 표시가 쌓였으면 프레임 전에 없애기/값 바꾸기를 한 번 돌린다
    fn apply_prop(&mut self, eng: &Engine, sel: &Sel) {
        if !self.prop.has_mask() { return; }
        let is_prop = matches!(sel, Sel::Tool(n) if n == T_PROP);
        let u = if matches!(sel, Sel::Tool(n) if n == "unweld") {
            PropU { area: prop::AREA_MASK, mode: prop::MODE_UNBOND, only: -1, ..Default::default() }
        } else if is_prop {
            // 더하기는 누를 때 한 번만 (그 뒤 표시는 0을 더해 비우기만 한다)
            if self.prop_add && self.prop_done { self.prop.apply(eng, PropU { area: prop::AREA_MASK, mode: prop::MODE_ADD, value: 0.0, only: -1, ..Default::default() }); return; }
            let p = PROPS[self.prop_k];
            let mut v = self.prop_v[self.prop_k];
            if p.1 == 0 { v /= eng.db.sub as f32 * 60.0; }
            self.prop_done = true;
            PropU { area: prop::AREA_MASK, slot: p.1, comp: p.2, mode: if self.prop_add { prop::MODE_ADD } else { prop::MODE_SET }, only: -1, value: v, ..Default::default() }
        } else {
            PropU { area: prop::AREA_MASK, mode: prop::MODE_KILL, only: -1, ..Default::default() }
        };
        self.prop.apply(eng, u);
    }

    fn pick(&mut self, eng: &Engine, c: [f32; 2]) {
        let o = self.occ_at(c[0].floor() as i32, c[1].floor() as i32);
        if o != 0 && o != u16::MAX { self.sel = Sel::Mat(o as usize); self.flash(format!("{}을(를) 집었어요.", eng.db.mats[o as usize].name)); }
    }

    fn finish_canvas(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, eng: &Engine, rect: egui::Rect, to_scr: &dyn Fn([f32; 2]) -> egui::Pos2, cur: Option<[f32; 2]>, hovered: bool) -> Option<(f32, f32)> {
        let painter = ui.painter_at(rect);
        let ppc = (to_scr([1.0, 0.0]).x - to_scr([0.0, 0.0]).x).max(0.01);
        let white = egui::Color32::from_white_alpha(200);
        let st = egui::Stroke::new(1.5, white);
        if let Some(u) = self.ul.as_ref().filter(|u| u.show || u.adjust) {
            let (hw, hh) = (u.px[0] * u.scale / 2.0, u.px[1] * u.scale / 2.0);
            let r = egui::Rect::from_min_max(to_scr([u.pos[0] - hw, u.pos[1] - hh]), to_scr([u.pos[0] + hw, u.pos[1] + hh]));
            painter.image(if u.lines { u.tex_lines.id() } else { u.tex.id() }, r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::from_white_alpha((u.alpha.clamp(0.0, 1.0) * 255.0) as u8));
            if u.adjust { painter.rect_stroke(r, 0.0, egui::Stroke::new(1.5, egui::Color32::from_rgb(240, 172, 46)), egui::StrokeKind::Outside); }
        }
        if let Some(c) = cur.filter(|_| hovered || self.press.is_some()) {
            let pm = self.stamp_mode;
            if pm == Some(StampMode::Place) {
                if let Some((tid, [sw, sh])) = self.clip_tex(ctx, &eng.db) {
                    let o = [(c[0] - sw as f32 / 2.0).round(), (c[1] - sh as f32 / 2.0).round()];
                    let r = egui::Rect::from_min_max(to_scr(o), to_scr([o[0] + sw as f32, o[1] + sh as f32]));
                    painter.image(tid, r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                    painter.rect_stroke(r, 0.0, egui::Stroke::new(1.5, egui::Color32::from_rgb(111, 179, 224)), egui::StrokeKind::Outside);
                }
            } else if let Some(p) = self.press.filter(|p| p.mode == Mode::Rect || pm.is_some()) {
                let (ax, ay, bx, by) = self.rect_cells(p.s, c);
                let col = if pm.is_some() { egui::Color32::from_rgb(111, 179, 224) } else { white };
                painter.rect_stroke(egui::Rect::from_min_max(to_scr([ax as f32, ay as f32]), to_scr([bx as f32 + 1.0, by as f32 + 1.0])), 0.0, egui::Stroke::new(1.5, col), egui::StrokeKind::Inside);
            }
            if pm.is_none() && self.vimg.is_none() && !self.ul.as_ref().is_some_and(|u| u.adjust) {
                let (sel, dim) = self.preview_sel(ctx, eng);
                let st = if dim { egui::Stroke::new(1.0, egui::Color32::from_white_alpha(130)) } else { st };
                let area = matches!(sel, Sel::Tool(n) if ["attract", "repel", "vortex", "mix", "wind", "push", "vac"].contains(&n.as_str()));
                let boom = matches!(sel, Sel::Tool(n) if n == "boom");
                if area || boom {
                    painter.circle_stroke(to_scr(c), if boom { self.boom } else { self.area_r() } * ppc, st);
                } else if let Some((cells, cs)) = self.preview_cells(eng, sel, c) {
                    // 실제로 칠해지는 칸 모양 그대로 (흩뿌리기는 그 칸 중 일부만 칠해져서 흐리게)
                    let st = if self.shape == 6 { egui::Stroke::new(1.0, egui::Color32::from_white_alpha(120)) } else { st };
                    draw_cells(&painter, &cells, cs, to_scr, st);
                }
            }
        }
        if self.vimg.is_some() { self.vec_preview(ctx, eng, &painter, to_scr); }
        // 돋보기 (따라가기는 커서가 그림판 위에 있을 때만, 고정은 늘)
        let geo = match self.mag {
            Mag::Follow => cur.filter(|_| hovered).map(|m| self.mag_geo(rect, m, to_scr(m).x, self.mag_k * ppc)),
            Mag::Lock(m, k) => Some(self.mag_geo(rect, m, to_scr(m).x, k)),
            Mag::Off => None,
        };
        self.mag_rect = geo.map(|g| g.r);
        if let Some(g) = geo {
            let (w, h) = (self.w as f32, self.h as f32);
            let MagGeo { r, sx, sy, zw, zh, k } = g;
            let pos = r.min;
            let orange = egui::Color32::from_rgb(240, 172, 46);
            let fg = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("mag")));
            let fg = fg.with_clip_rect(r.expand(4.0));
            fg.rect_filled(r.expand(3.0), 0.0, egui::Color32::BLACK);
            fg.image(self.mag_tex, r, egui::Rect::from_min_max(egui::pos2(sx / w, sy / h), egui::pos2((sx + zw) / w, (sy + zh) / h)), egui::Color32::WHITE);
            // 밑그림도 돋보기 안에 같은 자리·배율로 (따라 그리기용)
            if let Some(u) = self.ul.as_ref().filter(|u| u.show || u.adjust) {
                let (hw, hh) = (u.px[0] * u.scale / 2.0, u.px[1] * u.scale / 2.0);
                let ur = egui::Rect::from_min_max(g.to_scr([u.pos[0] - hw, u.pos[1] - hh]), g.to_scr([u.pos[0] + hw, u.pos[1] + hh]));
                fg.with_clip_rect(r).image(if u.lines { u.tex_lines.id() } else { u.tex.id() }, ur, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::from_white_alpha((u.alpha.clamp(0.0, 1.0) * 255.0) as u8));
            }
            // 돋보기 안의 커서 칸
            if let Some(c) = cur.filter(|_| hovered) {
                let (cx, cy) = (c[0].floor(), c[1].floor());
                if cx + 1.0 > sx && cx < sx + zw && cy + 1.0 > sy && cy < sy + zh {
                    fg.rect_stroke(egui::Rect::from_min_size(pos + egui::vec2((cx - sx) * k, (cy - sy) * k), egui::vec2(k, k)), 0.0, egui::Stroke::new(1.0, white), egui::StrokeKind::Outside);
                    // 붓 크기: 범위 도구는 둥근 테, 나머지는 평소 화면과 같이 실제 칠해지는 칸 모양 그대로
                    if self.stamp_mode.is_none() {
                        let (sel, dim) = self.preview_sel(ctx, eng);
                        let fgc = fg.with_clip_rect(r);
                        let round = match sel { Sel::Tool(n) if n == "boom" => Some(self.boom), Sel::Tool(n) if ["attract", "repel", "vortex", "mix", "wind", "push", "vac"].contains(&n.as_str()) => Some(self.area_r()), _ => None };
                        if let Some(rr) = round { fgc.circle_stroke(g.to_scr([cx + 0.5, cy + 0.5]), rr * k, egui::Stroke::new(1.0, egui::Color32::from_white_alpha(140))); }
                        else if let Some((cells, cs)) = self.preview_cells(eng, sel, c) {
                            draw_cells(&fgc, &cells, cs, &|q| g.to_scr(q), egui::Stroke::new(1.5, egui::Color32::from_white_alpha(if self.shape == 6 || dim { 120 } else { 200 })));
                        }
                    }
                }
            }
            // Ctrl+끌기 사각형·Shift+끌기 선·복사 영역 미리보기도 돋보기 안에 (평소 화면과 같게)
            if let (Some(c), Some(p)) = (cur, self.press) {
                let fgc = fg.with_clip_rect(r);
                let pm = self.stamp_mode;
                if p.mode == Mode::Rect || pm.is_some_and(|m| m != StampMode::Place) {
                    let (ax, ay, bx, by) = self.rect_cells(p.s, c);
                    let col = if pm.is_some() { egui::Color32::from_rgb(111, 179, 224) } else { white };
                    fgc.rect_stroke(egui::Rect::from_min_max(g.to_scr([ax as f32, ay as f32]), g.to_scr([bx as f32 + 1.0, by as f32 + 1.0])), 0.0, egui::Stroke::new(1.5, col), egui::StrokeKind::Inside);
                }
            }
            fg.rect_stroke(r.expand(2.0), 0.0, egui::Stroke::new(2.0, orange), egui::StrokeKind::Outside);
            let tag = format!("×{:.1}{}", k / ppc, if matches!(self.mag, Mag::Lock(..)) { "  고정 · 창 안에서 그리기 · Z 끄기" } else { "  클릭: 고정" });
            let g = fg.layout_no_wrap(tag, egui::FontId::proportional(13.0), orange);
            let tp = r.left_bottom() + egui::vec2(6.0, -6.0 - g.size().y);
            fg.rect_filled(egui::Rect::from_min_size(tp, g.size()).expand(3.0), 3.0, egui::Color32::from_black_alpha(190));
            fg.galley(tp, g, orange);
            painter.rect_stroke(egui::Rect::from_min_max(to_scr([sx, sy]), to_scr([sx + zw, sy + zh])), 0.0, egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(240, 172, 46, 130)), egui::StrokeKind::Outside);
        }
        // 상태 글자
        let mode_tag = match self.stamp_mode {
            Some(StampMode::Select) => Some("영역 복사: 끌어서 고르세요 (Esc 취소)".to_string()),
            Some(StampMode::Cut) => Some("잘라내기: 끌어서 고르세요 (Esc 취소)".to_string()),
            Some(StampMode::Place) => Some("붙이기: 클릭해서 놓기 · R 회전 · H/V 뒤집기 · 오른쪽 클릭/Esc 끝".to_string()),
            None => None,
        };
        let mode_tag = match &self.vimg {
            Some(v) => Some(format!("벡터 그림 ({}): 끌어서 옮기기 · 휠 크기 · Shift+휠 선 굵기({:.0}칸) · Alt+휠 회전 · R 90° · H/V 뒤집기 · Enter 놓기 · Esc 취소", v.img.name, v.thick)),
            None if self.ul.as_ref().is_some_and(|u| u.adjust) => Some("밑그림 맞추기: 끌어서 옮기기 · 휠 크기 · Enter/Esc/오른쪽 클릭 끝".to_string()),
            None => mode_tag,
        };
        let mut y = rect.max.y - 8.0;
        if let Some((m, t)) = &self.msg { if t.elapsed().as_secs_f32() < 3.5 { painter.text(egui::pos2(rect.min.x + 10.0, y), egui::Align2::LEFT_BOTTOM, m, egui::FontId::proportional(15.0), egui::Color32::from_rgb(255, 230, 170)); y -= 22.0; } }
        if let Some(m) = mode_tag { painter.text(egui::pos2(rect.min.x + 10.0, y), egui::Align2::LEFT_BOTTOM, m, egui::FontId::proportional(15.0), egui::Color32::from_rgb(140, 200, 240)); y -= 22.0; }
        let mut tags = Vec::new();
        if self.pin_mode { tags.push("고정 그리기"); }
        if self.replace { tags.push("덮어 그리기"); }
        if self.zoom > 1.01 { tags.push("확대 중 (0: 원래대로)"); }
        if !tags.is_empty() { painter.text(egui::pos2(rect.min.x + 10.0, y), egui::Align2::LEFT_BOTTOM, tags.join(" · "), egui::FontId::proportional(14.0), egui::Color32::from_white_alpha(170)); }
        cur.filter(|_| hovered).map(|c| (c[0], c[1]))
    }
}

#[cfg(test)]
mod brush_tests {
    use super::brush_in;
    /// 가로·세로가 같을 때는 예전 둥근·세모·마름모 붓과 같은 칸 (예전 식 그대로 비교)
    #[test]
    fn same_as_old_when_round() {
        for r in 0..40i32 {
            let rf = r as f32;
            for dy in -r..=r { for dx in -r..=r {
                let old = [
                    (dx * dx + dy * dy) as f32 <= rf * rf + rf * 0.8,
                    true,
                    dy >= -r && dx.abs() * 2 <= dy + r + 1,
                    dx.abs() + dy.abs() <= r,
                    dy.abs() <= r / 6,
                    dx.abs() <= r / 6,
                ];
                for (s, o) in old.iter().enumerate() { assert_eq!(brush_in(s, dx, dy, r, r), *o, "shape {s} r {r} ({dx},{dy})"); }
            } }
        }
    }
    /// 타원: 가로 반지름 끝 칸은 들어가고 그 바깥은 안 들어감, 좌우·상하 대칭
    #[test]
    fn ellipse_extent() {
        for rx in 0..20 { for ry in 0..20 {
            assert!(brush_in(0, rx, 0, rx, ry) && brush_in(0, 0, ry, rx, ry));
            assert!(!brush_in(0, rx + 1, 0, rx, ry) && !brush_in(0, 0, ry + 1, rx, ry));
            for dy in -ry..=ry { for dx in -rx..=rx { assert_eq!(brush_in(0, dx, dy, rx, ry), brush_in(0, -dx, -dy, rx, ry)); } }
        } }
    }
}
