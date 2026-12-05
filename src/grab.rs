// 잡기 도구 (G): 덩어리(강체)를 마우스로 통째로 잡아 옮긴다.
// - 실행 중: 손이 덩어리 속도를 정한다. 매 프레임 잡은 점이 커서를 따라가도록 덩어리 전체 속도를 정해 주고(발사 패스, phys.wgsl u.launch 1),
//   놓으면 그 속도 그대로 날아간다(던지기). 손 속도는 MAX_MS로 막는다(사람 손으로 던지는 정도). 부딪힘·중력·마찰은 물리 계산이 그대로 푼다.
//   손이 넣고 빼는 운동량은 바깥 힘이라 덩어리 안의 입자를 지우거나 늘리지 않는다.
// - 일시정지 중: 시간이 안 흐르니 덩어리를 제자리에서 옮기기만 한다(orient.wgsl 이동, 속도 0). 다른 고체·가루·액체나 화면 끝에 막히면
//   그 앞에서 멈추고 벽을 따라 미끄러진다(겹쳐 놓으면 재생할 때 서로 튕겨 터지므로).
// 읽어 온 상태(rb)는 몇 프레임 늦으니, 그 뒤로 내가 준 이동을 더해 지금 위치를 어림한다.
use crate::engine::{sub_s, Engine, Launch, F_PIN};
use eframe::egui;
use crate::mats::{K_LIQUID, K_SOLID};
use crate::shoot::{fixed_mat, infinite, rflags, rgroup, rmat, rpos, Orient};

/// 손으로 줄 수 있는 가장 빠른 속도 (m/s): 사람이 던지는 공 정도
pub const MAX_MS: f32 = 30.0;

struct Held {
    slot: usize, group: f32,
    /// 커서 - 잡은 입자 위치 (누른 순간)
    off: [f32; 2],
    /// (준 프레임 번호, 그때 준 이동 칸)
    hist: Vec<(u64, [f32; 2])>,
    /// 마지막으로 준 속도 (칸/세부 단계)
    v: [f32; 2],
    blocked: bool,
}

#[derive(Default)]
pub struct Grabber {
    held: Option<Held>,
    down: bool,
    at: [f32; 2],
    last_t: f64,
    dts: f64,
    /// 일시정지 중 막힘 판정용 칸 지도 (rb.frame마다 다시)
    occ: Vec<u32>, occ_frame: u64, occ_group: f32,
    pub msg: Option<(String, std::time::Instant)>,
}

impl Grabber {
    fn flash(&mut self, s: &str) { self.msg = Some((s.to_string(), std::time::Instant::now())); }
    pub fn is_down(&self) -> bool { self.down }
    pub fn holding(&self) -> bool { self.held.is_some() }
    pub fn reset(&mut self) { self.held = None; self.down = false; }

    fn n(e: &Engine) -> usize { e.rb.n.min(e.rb.data.len() / 8) }

    /// 누른 자리 근처에서 잡을 수 있는 고체 입자, 못 잡으면 그 이유
    fn find(e: &Engine, x: f32, y: f32) -> Result<usize, String> {
        let mut best: Option<(f32, usize)> = None; let mut other: Option<(f32, usize)> = None;
        for s in 0..Self::n(e) {
            let t = rmat(e, s); if t == 0 { continue; }
            let p = rpos(e, s); let d = (p[0] - x).powi(2) + (p[1] - y).powi(2);
            if d > 9.0 { continue; }
            let ok = e.db.mats[t].kind == K_SOLID && !fixed_mat(e, t) && !infinite(e, t) && rgroup(e, s) > 0.5;
            let b = if ok { &mut best } else { &mut other };
            if b.is_none_or(|(bd, _)| d < bd) { *b = Some((d, s)); }
        }
        if let Some((_, s)) = best { return Ok(s); }
        let Some((_, s)) = other else { return Err("여기엔 잡을 물체가 없어요. 고체 덩어리 위를 누른 채로 끌어 보세요.".into()) };
        let t = rmat(e, s); let m = &e.db.mats[t];
        Err(if fixed_mat(e, t) || infinite(e, t) { format!("{}은(는) 움직이지 않는 재질이라 잡을 수 없어요.", m.name) }
            else if m.kind != K_SOLID { format!("{}은(는) 고체 덩어리가 아니라 잡을 수 없어요.", m.name) }
            else { format!("{}이(가) 아직 덩어리로 묶이지 않았어요. 잠깐 뒤에 다시 눌러 보세요.", m.name) })
    }

    fn pinned(e: &Engine, g: f32) -> bool {
        if e.shoot.released.iter().any(|r| (r - g).abs() < 0.5) { return false; }
        (0..Self::n(e)).any(|s| rmat(e, s) != 0 && (rgroup(e, s) - g).abs() < 0.5 && rflags(e, s) & F_PIN != 0)
    }

    /// 읽은 뒤에 준 이동 (아직 rb에 안 담긴 것)
    fn pending(h: &Held, rbf: u64) -> [f32; 2] {
        h.hist.iter().filter(|(f, _)| *f >= rbf).fold([0.0; 2], |a, (_, d)| [a[0] + d[0], a[1] + d[1]])
    }

    /// 잡은 점의 지금 위치 어림 (rb + 그 뒤 이동)
    pub fn grab_point(&self, e: &Engine) -> Option<[f32; 2]> {
        let h = self.held.as_ref()?; let p = rpos(e, h.slot); let d = Self::pending(h, e.rb.frame);
        Some([p[0] + d[0], p[1] + d[1]])
    }

    /// 매 프레임 (시뮬레이션 계산 전). at은 커서 칸 좌표, down은 이 도구로 누르고 있는지, running은 시간이 흐르는지
    pub fn pointer(&mut self, e: &mut Engine, at: Option<(f32, f32)>, down: bool, running: bool) {
        if let Some((x, y)) = at { self.at = [x, y]; }
        // 지난 프레임에 흐른 게임 시간
        self.dts = (e.sim_t - self.last_t).max(0.0); self.last_t = e.sim_t;
        if down && !self.down {
            self.down = true;
            let [x, y] = self.at;
            match Self::find(e, x, y) {
                Ok(s) => {
                    let g = rgroup(e, s);
                    if Self::pinned(e, g) { self.flash("고정된 덩어리는 잡을 수 없어요. 핀 뽑기로 먼저 풀어 주세요."); }
                    else { let p = rpos(e, s); self.held = Some(Held { slot: s, group: g, off: [x - p[0], y - p[1]], hist: Vec::new(), v: [0.0; 2], blocked: false }); }
                }
                Err(m) => self.flash(&m),
            }
        } else if !down && self.down {
            self.down = false;
            if let Some(h) = self.held.take() && running {
                let ms = (h.v[0].hypot(h.v[1])) * crate::engine::CELL_M / sub_s(e.db.sub);
                if ms > 1.0 { self.flash(&format!("초속 {ms:.1} m/s로 던졌어요.")); }
            }
            return;
        }
        if !self.down { return; }
        let Some(h) = self.held.as_mut() else { return };
        // 잡은 입자가 사라졌거나 덩어리에서 떨어졌으면 같은 덩어리의 가장 가까운 입자로 옮겨 잡는다
        if rmat(e, h.slot) == 0 || (rgroup(e, h.slot) - h.group).abs() > 0.5 {
            let p = rpos(e, h.slot);
            let alt = (0..Self::n(e)).filter(|&s| rmat(e, s) != 0 && (rgroup(e, s) - h.group).abs() < 0.5)
                .min_by(|&a, &b| { let (pa, pb) = (rpos(e, a), rpos(e, b)); ((pa[0] - p[0]).powi(2) + (pa[1] - p[1]).powi(2)).total_cmp(&((pb[0] - p[0]).powi(2) + (pb[1] - p[1]).powi(2))) });
            match alt { Some(s) => { let q = rpos(e, s); h.off = [h.off[0] + p[0] - q[0], h.off[1] + p[1] - q[1]]; h.slot = s; } None => { self.held = None; self.flash("잡은 덩어리가 없어졌어요."); return; } }
        }
        let rbf = e.rb.frame;
        h.hist.retain(|(f, _)| *f >= rbf);
        let pend = Self::pending(h, rbf);
        let p = rpos(e, h.slot);
        let cur = [p[0] + pend[0], p[1] + pend[1]];
        let tgt = [self.at[0] - h.off[0], self.at[1] - h.off[1]];
        let err = [tgt[0] - cur[0], tgt[1] - cur[1]];
        if running {
            if self.dts <= 0.0 { return; }
            // 세부 단계 하나(dt=1)의 실제 시간. 다음 프레임도 지난 프레임만큼 흐른다고 보고, 그 사이에 어긋남의 70%를 메운다
            let ss = sub_s(e.db.sub) as f64; let steps = (self.dts / ss) as f32;
            let mut v = [err[0] * 0.7 / steps, err[1] * 0.7 / steps];
            // 중력이 이번 프레임 동안 떨어뜨릴 만큼은 미리 받쳐 준다 (손이 무게를 버팀)
            v[1] -= e.phys.g0 * e.grav_dir * steps * 0.5;
            let cap = crate::engine::ms_to_cells(MAX_MS, e.db.sub); let l = v[0].hypot(v[1]);
            if l > cap { v = [v[0] / l * cap, v[1] / l * cap]; }
            e.launch = Some(Launch { kind: 1, rect: [0.0; 4], group: h.group, new_group: 0.0, vel: v });
            h.v = v;
            h.hist.push((e.frame_no, [v[0] * steps, v[1] * steps + 0.5 * e.phys.g0 * e.grav_dir * steps * steps]));
            h.blocked = false;
            return;
        }
        // 일시정지: 막히지 않는 데까지 옮긴다
        h.v = [0.0; 2];
        if err[0].abs() < 0.05 && err[1].abs() < 0.05 { return; }
        let (w, hh) = (e.w as i32, e.h as i32);
        if self.occ_frame != rbf || (self.occ_group - h.group).abs() > 0.5 || self.occ.len() != (w * hh) as usize {
            self.occ.clear(); self.occ.resize((w * hh) as usize, 0);
            for s in 0..Self::n(e) {
                let t = rmat(e, s); if t == 0 || (rgroup(e, s) - h.group).abs() < 0.5 { continue; }
                if e.db.mats[t].kind > K_LIQUID { continue; }
                let q = rpos(e, s); let (cx, cy) = (q[0].floor() as i32, q[1].floor() as i32);
                if cx >= 0 && cy >= 0 && cx < w && cy < hh { self.occ[(cy * w + cx) as usize] = 1; }
            }
            self.occ_frame = rbf; self.occ_group = h.group;
        }
        let pts: Vec<[f32; 2]> = (0..Self::n(e)).filter(|&s| rmat(e, s) != 0 && (rgroup(e, s) - h.group).abs() < 0.5).map(|s| { let q = rpos(e, s); [q[0] + pend[0], q[1] + pend[1]] }).collect();
        let occ = &self.occ;
        let free = |d: [f32; 2]| pts.iter().all(|q| {
            let (x, y) = (q[0] + d[0], q[1] + d[1]);
            if x < 0.5 || y < 0.5 || x > w as f32 - 0.5 || y > hh as f32 - 0.5 { return false; }
            occ[(y.floor() as i32 * w + x.floor() as i32) as usize] == 0
        });
        let mut d = [0.0f32; 2]; let mut blocked = false;
        for _ in 0..400 {
            let r = [tgt[0] - cur[0] - d[0], tgt[1] - cur[1] - d[1]]; let l = r[0].hypot(r[1]);
            if l < 0.05 { break; }
            let k = (0.5 / l).min(1.0); let st = [r[0] * k, r[1] * k];
            if free([d[0] + st[0], d[1] + st[1]]) { d = [d[0] + st[0], d[1] + st[1]]; continue; }
            blocked = true;
            // 벽을 따라 미끄러지기
            if st[0].abs() > 0.01 && free([d[0] + st[0], d[1]]) { d[0] += st[0]; continue; }
            if st[1].abs() > 0.01 && free([d[0], d[1] + st[1]]) { d[1] += st[1]; continue; }
            break;
        }
        h.blocked = blocked;
        if d[0].abs() + d[1].abs() > 1e-3 {
            e.shoot.orient = Some(Orient { kind: 1, group: h.group, new_group: 0.0, rect: [0.0; 4], c: [0.0; 2], ang: 0.0, groups: [0.0; 8], off: d });
            h.hist.push((e.frame_no, d));
        }
    }

    /// 캔버스 위: 잡은 점과 커서를 잇는 줄, 던질 속도
    pub fn overlay(&self, p: &egui::Painter, origin: egui::Pos2, scale: f32, e: &Engine, selected: bool) {
        let to = |x: f32, y: f32| origin + egui::vec2(x, y) * scale;
        let col = egui::Color32::from_rgba_unmultiplied(150, 220, 255, 230);
        let c = to(self.at[0], self.at[1]);
        if let (Some(g), Some(h)) = (self.grab_point(e), self.held.as_ref()) {
            let gp = to(g[0] + h.off[0], g[1] + h.off[1]);
            let red = egui::Color32::from_rgb(255, 120, 90);
            p.line_segment([gp, c], egui::Stroke::new(1.5, if h.blocked { red } else { col }));
            p.circle_stroke(gp, 5.0, egui::Stroke::new(2.0, col));
            p.circle_filled(c, 2.5, col);
            let ms = h.v[0].hypot(h.v[1]) * crate::engine::CELL_M / sub_s(e.db.sub);
            if ms > 0.5 { p.text(c + egui::vec2(12.0, -10.0), egui::Align2::LEFT_BOTTOM, format!("{ms:.1} m/s"), egui::FontId::monospace(14.0), col); }
            if h.blocked { p.text(c + egui::vec2(12.0, -10.0), egui::Align2::LEFT_BOTTOM, "막힘", egui::FontId::proportional(14.0), red); }
        } else if selected && !self.down {
            p.circle_stroke(c, 7.0, egui::Stroke::new(1.5, col));
        }
    }
}

/// 헤드리스 시험 (GRAB_PROBE=1): 바닥에 놓인(잠든) 돌 덩어리를 실행 중에 잡아 들어 올렸다가 오른쪽으로 던지고,
/// 일시정지 중에 벽 쪽으로 끌어 막히는지 본다. 입자 수가 그대로인지도 센다.
pub fn probe(e: &mut Engine) {
    use crate::engine::SpawnOpt;
    let (w, h) = (e.w as i32, e.h as i32);
    let wall = e.db.id("WALL"); let mat = e.db.id(&std::env::var("PROBE_MAT").unwrap_or("STONE".into()));
    for x in 0..w { for y in h - 6..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    for y in 60..h - 6 { for x in 300..306 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    let g = e.new_group();
    let (x0, y0) = (100, h - 6 - 10);
    for y in y0..y0 + 10 { for x in x0..x0 + 10 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, mat, SpawnOpt { group: g, ..Default::default() }); } }
    let mut gr = Grabber::default();
    let stat = |e: &Engine| { let mut n = 0; let (mut cx, mut cy, mut vx, mut vy) = (0.0, 0.0, 0.0, 0.0);
        for s in 0..e.rb.n { if rmat(e, s) != 0 && (rgroup(e, s) - g).abs() < 0.5 { let d = e.rb.data[s * 8]; n += 1; cx += d[0]; cy += d[1]; vx += d[2]; vy += d[3]; } }
        let k = n.max(1) as f32; (n, cx / k, cy / k, crate::engine::cells_to_ms(vx / k, e.db.sub), crate::engine::cells_to_ms(vy / k, e.db.sub)) };
    let mut k = 0u32;
    let mut step = |e: &mut Engine, gr: &mut Grabber, at: [f32; 2], down: bool, run: bool| {
        gr.pointer(e, Some((at[0], at[1])), down, run);
        e.frame(run, false);
        e.read_poll(); k += 1; if k % 4 == 0 { e.read_start(); }
    };
    for _ in 0..240 { step(e, &mut gr, [0.0, 0.0], false, true); }
    e.read_sync();
    let n0 = e.rb.alive;
    let s0 = stat(e); println!("놓인 상태: 입자 {} 중심 ({:.1},{:.1}) 잠든 장면 idle={}", s0.0, s0.1, s0.2, e.idle);
    let c = [s0.1, s0.2];
    // 실행 중: 잡고 1초 동안 40칸 위로
    for f in 0..60 { let t = f as f32 / 60.0; step(e, &mut gr, [c[0], c[1] - 40.0 * t], true, true); }
    for _ in 0..30 { step(e, &mut gr, [c[0], c[1] - 40.0], true, true); }
    e.read_sync(); let s1 = stat(e); println!("들어 올림: 중심 ({:.1},{:.1}) 목표 ({:.1},{:.1}) 속도 ({:.2},{:.2}) m/s", s1.1, s1.2, c[0], c[1] - 40.0, s1.3, s1.4);
    // 오른쪽으로 0.25초 동안 휘두르고 놓기
    for f in 0..15 { step(e, &mut gr, [c[0] + 3.0 * f as f32, c[1] - 40.0], true, true); }
    step(e, &mut gr, [c[0] + 45.0, c[1] - 40.0], false, true);
    e.read_sync(); let s2 = stat(e); println!("놓은 직후: 중심 ({:.1},{:.1}) 속도 ({:.2},{:.2}) m/s  [{}]", s2.1, s2.2, s2.3, s2.4, gr.msg.as_ref().map(|m| m.0.clone()).unwrap_or_default());
    for _ in 0..30 { step(e, &mut gr, [0.0, 0.0], false, true); }
    e.read_sync(); let s3 = stat(e); println!("0.5초 뒤: 중심 ({:.1},{:.1}) 속도 ({:.2},{:.2}) m/s", s3.1, s3.2, s3.3, s3.4);
    for _ in 0..240 { step(e, &mut gr, [0.0, 0.0], false, true); }
    e.read_sync(); let s4 = stat(e); println!("4초 뒤: 중심 ({:.1},{:.1}) 입자 {}", s4.1, s4.2, s4.0);
    // 일시정지 중: 잡고 위로 30칸, 그다음 오른쪽 벽(x=300) 너머로
    let c = [s4.1, s4.2];
    for f in 0..30 { step(e, &mut gr, [c[0], c[1] - f as f32], true, false); }
    e.read_sync(); let s5 = stat(e); println!("일시정지 들기: 중심 ({:.1},{:.1}) 목표 ({:.1},{:.1})", s5.1, s5.2, c[0], c[1] - 29.0);
    for f in 0..40 { step(e, &mut gr, [c[0] + 8.0 * f as f32, c[1] - 29.0], true, false); }
    e.read_sync(); let s6 = stat(e); println!("일시정지 벽 쪽: 중심 ({:.1},{:.1}) 커서 x {:.0}, 벽 x 300 (막힘 {})", s6.1, s6.2, c[0] + 312.0, gr.held.as_ref().is_some_and(|h| h.blocked));
    step(e, &mut gr, [0.0, 0.0], false, false);
    for _ in 0..120 { step(e, &mut gr, [0.0, 0.0], false, true); }
    e.read_sync(); let s7 = stat(e); println!("재생 2초 뒤: 중심 ({:.1},{:.1}) 속도 ({:.2},{:.2})", s7.1, s7.2, s7.3, s7.4);
    println!("입자 수 처음 {} → 끝 {} (돌 {} → {})", n0, e.rb.alive, s0.0, s7.0);
}
