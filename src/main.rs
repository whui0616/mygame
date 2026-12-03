#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod armor;
mod engine;
mod mats;
mod ptable;
mod shader_check;
mod shoot;

use eframe::{egui, wgpu};
use engine::{Engine, SpawnOpt};
use std::sync::Arc;

struct App {
    eng: Engine,
    tex_id: egui::TextureId,
    cat: usize,
    sel: Sel,
    /// 오른쪽 클릭에 쓸 항목
    sel_r: Sel,
    /// 지금 긋는 획: (덩어리 번호, 오른쪽 버튼인지). 획 하나가 덩어리 하나가 되고, 긋는 동안은 고정했다가 떼면 놓아 준다
    stroke: Option<(f32, bool)>,
    release: f32,
    brush: f32,
    running: bool,
    step_once: bool,
    start: std::time::Instant,
    last_frame: std::time::Instant,
    fps: f32,
    hover: Option<(f32, f32)>,
    read_every: u32,
    occ: Vec<bool>,
    /// 마지막 읽기 이후 칠한 칸 (칸, 프레임): 읽기 결과가 늦게 와도 같은 칸에 겹쳐 만들지 않게
    spawn_log: Vec<(usize, u64)>,
    ptable: ptable::PTable,
    /// 발사·잡기 도구
    shooter: shoot::Shooter,
}

#[derive(Clone, PartialEq)]
enum Sel { Mat(usize), Tool(String) }

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_fonts(&cc.egui_ctx);
        let rs = cc.wgpu_render_state.as_ref().expect("wgpu 렌더러가 필요해요");
        let eng = Engine::new(&rs.device, &rs.queue);
        let tex_id = rs.renderer.write().register_native_texture(&rs.device, eng.target_view(), wgpu::FilterMode::Linear);
        let sand = eng.db.id("SAND");
        let (eng_w, eng_h) = (eng.w, eng.h);
        let now = std::time::Instant::now();
        let mut eng = eng;
        demo(&mut eng);
        Self { eng, tex_id, cat: 0, sel: Sel::Mat(sand), sel_r: Sel::Mat(0), stroke: None, release: 0.0, brush: 4.0, running: true, step_once: false, start: now, last_frame: now, fps: 0.0, hover: None, read_every: 0, occ: vec![false; (eng_w * eng_h) as usize], spawn_log: Vec::new(), ptable: Default::default(), shooter: shoot::Shooter::default() }
    }

    fn paint(&mut self, at: egui::Pos2, sel: Sel) {
        let r = self.brush;
        let ri = r.ceil() as i32;
        match sel {
            Sel::Mat(t) => {
                if t == 0 { self.eng.op.tool = 10; self.eng.op.tp = [at.x, at.y]; self.eng.op.tr = r; return; }
                let m = &self.eng.db.mats[t];
                let solid = m.kind == mats::K_SOLID && !m.pin;
                let group = if solid { self.stroke.map(|s| s.0).unwrap_or_else(|| self.eng.new_group()) } else { 0.0 };
                let flags = if solid { self.release = group; engine::F_PIN } else { 0 };
                for dy in -ri..=ri {
                    for dx in -ri..=ri {
                        if (dx * dx + dy * dy) as f32 > r * r { continue; }
                        let (x, y) = (at.x.floor() + dx as f32 + 0.5, at.y.floor() + dy as f32 + 0.5);
                        if x < 0.0 || y < 0.0 || x >= self.eng.w as f32 || y >= self.eng.h as f32 { continue; }
                        if self.occupied(x, y) { continue; }
                        self.eng.spawn(x, y, t, SpawnOpt { group, flags, ..Default::default() });
                        self.mark(x, y);
                    }
                }
            }
            Sel::Tool(name) => {
                let code = match name.as_str() { "heat" => 1, "cool" => 2, "pin" => 4, "unpin" => 5, "zap" => 8, "fire" => 9, "attract" => 11, "repel" => 12, "vortex" => 13, "mix" => 14, "weld" => 15, _ => 0 };
                self.eng.op.tool = code; self.eng.op.tp = [at.x, at.y]; self.eng.op.tr = r; self.eng.op.tf = 5.0;
                if name == "boom" { self.eng.booms.push(engine::Boom { x: at.x, y: at.y, r: 10.0, pow: [30.0, 20.0, 0.0, 0.0] }); }
            }
        }
    }
    /// 획을 마치면 긋는 동안 고정해 둔 덩어리를 놓아 준다
    fn end_stroke(&mut self) {
        self.stroke = None;
        if self.release > 0.0 { self.eng.launch = Some(engine::Launch { kind: 1, rect: [0.0; 4], group: self.release, new_group: 0.0, vel: [0.0, 0.0] }); self.release = 0.0; }
    }
    // 같은 칸을 겹쳐 채우지 않도록 (읽어 온 상태 + 이번에 칠한 칸)
    fn occupied(&self, x: f32, y: f32) -> bool {
        let (cx, cy) = (x as usize, y as usize);
        self.occ.get(cy * self.eng.w as usize + cx).copied().unwrap_or(false)
    }
    fn mark(&mut self, x: f32, y: f32) { let i = y as usize * self.eng.w as usize + x as usize; if i < self.occ.len() { self.occ[i] = true; self.spawn_log.push((i, self.eng.frame_no + 1)); } }
}

/// 첫 화면: 열복사·불·물·모래를 한눈에 볼 수 있는 시험 장면
fn demo(e: &mut Engine) {
    let id = |e: &Engine, k: &str| e.db.id(k);
    let (w, h) = (e.w as i32, e.h as i32);
    let wall = id(e, "WALL");
    for x in 0..w { for y in h - 6..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    // 온도별 강철 막대: 400, 600, 800, 1000, 1200, 1400°C
    let steel = id(e, "STEEL");
    for (k, t) in [400.0, 600.0, 800.0, 1000.0, 1200.0, 1400.0].iter().enumerate() {
        let g = e.new_group();
        let x0 = 30 + k as i32 * 26;
        for x in x0..x0 + 18 { for y in h - 40..h - 6 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, steel, SpawnOpt { temp: Some(*t), group: g, flags: 1, ..Default::default() }); } }
    }
    // 같은 온도(1000°C)의 돌: 금속보다 방사율이 높아 더 밝다
    let stone = id(e, "STONE");
    let g = e.new_group();
    for x in 196..214 { for y in h - 40..h - 6 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, stone, SpawnOpt { temp: Some(1000.0), group: g, flags: 1, ..Default::default() }); } }
    // 장작과 불
    let wood = id(e, "WOOD");
    let g = e.new_group();
    for x in 240..300 { for y in h - 14..h - 6 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wood, SpawnOpt { group: g, ..Default::default() }); } }
    let fire = id(e, "FIRE");
    for x in 250..290 { for y in h - 17..h - 14 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, fire, SpawnOpt { temp: Some(900.0), ..Default::default() }); } }
    // 모래 더미와 물
    let sand = id(e, "SAND"); let water = id(e, "WATER");
    for x in 330..380 { for y in 60..110 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, sand, SpawnOpt::default()); } }
    for x in 400..470 { for y in 40..100 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, water, SpawnOpt::default()); } }
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("plex_kr".into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/IBMPlexSansKR-Regular.ttf"))));
    for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] { fonts.families.entry(fam).or_default().insert(0, "plex_kr".into()); }
    ctx.set_fonts(fonts);
    ctx.set_visuals(egui::Visuals::dark());
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = std::time::Instant::now();
        let dt = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;
        if dt > 0.0 { self.fps = self.fps * 0.9 + 0.1 / dt; }
        self.eng.op = engine::Op { grab_idx: -1, ..Default::default() };

        ctx.input(|i| {
            if i.key_pressed(egui::Key::Space) { self.running = !self.running; }
            if i.key_pressed(egui::Key::P) { self.ptable.toggle(); }
            if i.key_pressed(egui::Key::F) { self.step_once = true; self.running = false; }
            for (k, v) in [(egui::Key::Num1, 1), (egui::Key::Num2, 2), (egui::Key::Num3, 3), (egui::Key::Num4, 4), (egui::Key::Num5, 5), (egui::Key::Num6, 6)] { if i.key_pressed(k) { self.eng.view = v; } }
        });

        egui::Panel::top("top").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("파편 실험실");
                ui.separator();
                if ui.button(if self.running { "일시정지 (Space)" } else { "계속 (Space)" }).clicked() { self.running = !self.running; }
                if ui.button("한 칸 (F)").clicked() { self.step_once = true; self.running = false; }
                if ui.button("전부 지우기").clicked() { self.eng.reset(); self.occ.fill(false); self.spawn_log.clear(); self.shooter.reset(); }
                ui.separator();
                for (v, n) in [(1, "평소"), (2, "기압"), (3, "온도"), (4, "충격 강도"), (5, "공기 흐름"), (6, "방사선")] { ui.selectable_value(&mut self.eng.view, v, n); }
                ui.separator();
                ui.label(format!("입자 {} · 움직임 {} · {:.0} fps", self.eng.rb.alive, self.eng.rb.moving, self.fps));
            });
        });

        egui::Panel::right("side").min_size(260.0).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (k, c) in self.eng.db.cats.iter().enumerate() { ui.selectable_value(&mut self.cat, k, &c.name); }
            });
            ui.separator();
            egui::ScrollArea::vertical().max_height(ui.available_height() - 140.0).show(ui, |ui| {
                let cat = self.eng.db.cats[self.cat].clone();
                ui.horizontal_wrapped(|ui| {
                    for it in &cat.items {
                        let (label, col, sel, tip) = if let Some(m) = it.m {
                            let mm = &self.eng.db.mats[m];
                            (mm.sym.clone().map(|s| format!("{} {}", s, mm.name)).unwrap_or(mm.name.clone()), mm.c, Sel::Mat(m), mm.desc.clone())
                        } else {
                            let t = it.t.clone().unwrap_or_default();
                            let tl = self.eng.db.tools.get(&t).cloned();
                            (tl.as_ref().map(|x| x.name.clone()).unwrap_or(t.clone()), tl.as_ref().map(|x| x.c).unwrap_or([200, 200, 200]), Sel::Tool(t), tl.map(|x| x.desc).unwrap_or_default())
                        };
                        let c = egui::Color32::from_rgb(col[0], col[1], col[2]);
                        let b = egui::Button::new(egui::RichText::new(label).color(egui::Color32::WHITE)).fill(c.gamma_multiply(0.45)).selected(self.sel == sel);
                        let b = if self.sel_r == sel { b.stroke(egui::Stroke::new(2.0, egui::Color32::from_rgb(120, 180, 255))) } else { b };
                        let r = ui.add(b).on_hover_text(format!("{tip}\n왼쪽 클릭: 왼쪽 버튼에 지정 · 오른쪽 클릭: 오른쪽 버튼에 지정"));
                        if sel == Sel::Tool("ptable".into()) { if r.clicked() || r.secondary_clicked() { self.ptable.toggle(); } continue; }
                        if r.clicked() { self.sel = sel.clone(); }
                        if r.secondary_clicked() { self.sel_r = sel; }
                    }
                });
            });
            ui.separator();
            let nm = |s: &Sel, db: &mats::MatDb| match s { Sel::Mat(0) => "지우개".to_string(), Sel::Mat(m) => db.mats[*m].name.clone(), Sel::Tool(t) => db.tools.get(t).map(|x| x.name.clone()).unwrap_or(t.clone()) };
            ui.label(format!("왼쪽 버튼: {}   ·   오른쪽 버튼: {}", nm(&self.sel, &self.eng.db), nm(&self.sel_r, &self.eng.db)));
            ui.add(egui::Slider::new(&mut self.brush, 0.5..=30.0).text("붓 크기"));
            ui.add(egui::Slider::new(&mut self.eng.sub_steps, 4..=64).text("세부 단계"));
            ui.checkbox(&mut self.eng.show_grid, "격자 보이기");
            ui.checkbox(&mut self.eng.rigid, "강체 덩어리");
            if matches!(&self.sel, Sel::Tool(t) if t == "launch") || matches!(&self.sel_r, Sel::Tool(t) if t == "launch") {
                ui.separator();
                self.shooter.options_ui(ui, &mut self.eng);
            }
            if let Some(l) = &self.shooter.last { ui.separator(); ui.label(egui::RichText::new("마지막 발사").strong()); ui.label(l); }
        });

        let cur = |s: &Sel| if let Sel::Mat(m) = s { Some(*m) } else { None };
        match self.ptable.show(&ctx, &self.eng.db, cur(&self.sel), cur(&self.sel_r)) {
            Some(ptable::Pick::Left(t)) => self.sel = Sel::Mat(t),
            Some(ptable::Pick::Right(t)) => self.sel_r = Sel::Mat(t),
            None => {}
        }

        egui::CentralPanel::default().show(ui, |ui| {
            let avail = ui.available_size();
            let (w, h) = (self.eng.w as f32, self.eng.h as f32);
            let scale = (avail.x / w).min(avail.y / h).max(0.1);
            let size = egui::vec2(w * scale, h * scale);
            let resp = ui.add(egui::Image::new(egui::load::SizedTexture::new(self.tex_id, size)).sense(egui::Sense::click_and_drag()));
            self.hover = resp.hover_pos().map(|p| { let l = (p - resp.rect.min) / scale; (l.x, l.y) });
            let (pd, sd) = ctx.input(|i| (i.pointer.primary_down(), i.pointer.secondary_down()));
            // 발사·잡기 도구는 누름·끌기·뗌을 따로 다룬다
            let held = resp.is_pointer_button_down_on() && (pd || sd);
            let cur_sel = if sd && !pd { self.sel_r.clone() } else { self.sel.clone() };
            let shoot_tool = match &cur_sel { Sel::Tool(t) if shoot::handles(t) => Some(t.clone()), _ => None };
            let at = resp.interact_pointer_pos().or(resp.hover_pos()).map(|p| { let l = (p - resp.rect.min) / scale; (l.x, l.y) });
            if self.shooter.is_down() || (held && shoot_tool.is_some()) {
                self.shooter.pointer(&mut self.eng, at, held, shoot_tool.as_deref().unwrap_or(""));
            } else if let Some(p) = at { if !held { self.shooter.pointer(&mut self.eng, Some(p), false, ""); } }
            let ov_tool = if self.shooter.is_down() { shoot_tool.clone() } else { match &self.sel { Sel::Tool(t) => Some(t.clone()), _ => None } };
            self.shooter.overlay(&ui.painter_at(resp.rect), resp.rect.min, scale, &self.eng, ov_tool.as_deref());
            if let Some((m, t0)) = &self.shooter.msg { if t0.elapsed().as_secs_f32() < 4.0 {
                egui::Area::new(egui::Id::new("shootmsg")).fixed_pos(resp.rect.left_bottom() + egui::vec2(8.0, -30.0)).show(&ctx, |ui| { ui.label(egui::RichText::new(m).background_color(egui::Color32::from_black_alpha(200))); });
            } }
            if shoot_tool.is_some() && held || self.shooter.is_down() {
            } else if resp.is_pointer_button_down_on() && (pd || sd) {
                let right = sd && !pd;
                if self.stroke.is_none_or(|s| s.1 != right) { self.end_stroke(); self.stroke = Some((self.eng.new_group(), right)); }
                if let Some(p) = resp.interact_pointer_pos() {
                    let l = (p - resp.rect.min) / scale;
                    let sel = if right { self.sel_r.clone() } else { self.sel.clone() };
                    self.paint(egui::pos2(l.x, l.y), sel);
                }
            } else if !(pd || sd) { self.end_stroke(); }
            if let Some((x, y)) = self.hover {
                if let Some(s) = self.eng.particle_at(x, y) {
                    let q = self.eng.rb.data[s * 8 + 1];
                    let m = &self.eng.db.mats[q[0] as usize];
                    egui::Area::new(egui::Id::new("hover")).fixed_pos(resp.rect.left_top() + egui::vec2(8.0, 8.0)).show(&ctx, |ui| {
                        // 웹판처럼 내구는 처음 대비 %로 (고체만, 부술 수 없는 재질은 빼고)
                        let dur = if m.kind == mats::K_SOLID && m.hp < 1e5 { format!(" · 내구 {:.0}%", (q[2] / m.hp.max(1e-3) * 100.0).max(0.0)) } else { String::new() };
                        ui.label(egui::RichText::new(format!("{} · {:.0}°C{}", self.eng.db.state_name(q[0] as usize, q[3]), q[1], dur)).background_color(egui::Color32::from_black_alpha(180)));
                    });
                }
            }
        });

        let run = self.running;
        let once = std::mem::take(&mut self.step_once);
        self.eng.frame(run, once);
        self.eng.draw(self.start.elapsed().as_secs_f32());
        self.read_every += 1;
        if self.eng.read_poll() { self.rebuild_occ(); self.shooter.after_read(&self.eng); }
        if self.read_every % 4 == 0 { self.eng.read_start(); }
        ctx.request_repaint();
    }
}

impl App {
    fn rebuild_occ(&mut self) {
        self.occ.fill(false);
        let w = self.eng.w as usize;
        for s in 0..self.eng.rb.n {
            let q = self.eng.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
            let p = self.eng.rb.data[s * 8];
            let (x, y) = (p[0] as usize, p[1] as usize);
            if x < w && y < self.eng.h as usize { self.occ[y * w + x] = true; }
        }
        // 읽기 시작 뒤에 칠한 칸은 아직 결과에 없으니 다시 표시
        let f = self.eng.rb.frame;
        self.spawn_log.retain(|&(_, at)| at > f);
        for &(i, _) in &self.spawn_log { self.occ[i] = true; }
    }
}

fn probe_drift(e: &mut Engine) {
    demo(e);
    // 덩어리 두 개를 가운데 바닥에 둔다
    let stone = e.db.id("STONE"); let g = e.new_group();
    for x in 150..170 { for y in (e.h as i32 - 16)..(e.h as i32 - 6) { e.spawn(x as f32 + 0.5, y as f32 + 0.5, stone, SpawnOpt { group: g, ..Default::default() }); } }
    for k in 0..400 {
        e.frame(true, false);
        if k % 50 == 49 {
            e.read_sync();
            let mut acc: std::collections::BTreeMap<String, (f32, f32, f32, i32)> = Default::default();
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; let nm = e.db.mats[q[0] as usize].name.clone(); let a = acc.entry(nm).or_insert((0.0, 0.0, 0.0, 0)); a.0 += p[0]; a.1 += p[1]; a.2 += p[2]; a.3 += 1; }
            let line: Vec<String> = acc.iter().filter(|(_, a)| a.3 > 20).map(|(n, a)| format!("{n} x{:.1} y{:.1} vx{:.4}", a.0 / a.3 as f32, a.1 / a.3 as f32, a.2 / a.3 as f32)).collect();
            println!("{k}: {}", line.join(" | "));
        }
    }
}
fn ascii(e: &Engine, x0: usize, x1: usize, y0: usize, y1: usize, sx: usize, sy: usize) {
    let w = (x1 - x0) / sx; let h = (y1 - y0) / sy;
    let mut g = vec![(0usize, 0usize); w * h];
    for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; let (x, y) = (p[0] as usize, p[1] as usize);
        if x < x0 || x >= x1 || y < y0 || y >= y1 { continue; } let c = ((y - y0) / sy).min(h - 1) * w + ((x - x0) / sx).min(w - 1); g[c].0 += 1; if g[c].1 == 0 { g[c].1 = q[0] as usize; } }
    for y in 0..h { let line: String = (0..w).map(|x| { let (n, m) = g[y * w + x]; if n == 0 { ' ' } else { let nm = &e.db.mats[m].name; nm.chars().next().unwrap_or('?') } }).collect(); println!("|{line}|"); }
}
fn probe_scene(e: &mut Engine, sc: &str) {
    let (w, h) = (e.w as i32, e.h as i32);
    let wall = e.db.id("WALL"); let water = e.db.id("WATER"); let oil = e.db.id("OIL");
    for x in 0..w { for y in h - 4..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    for y in h - 80..h - 4 { for x in [100, 101, 220, 221] { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    if sc == "dam" {
        for x in 102..130 { for y in h - 64..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, water, SpawnOpt::default()); } }
        for x in 130..150 { for y in h - 30..h - 20 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, oil, SpawnOpt::default()); } }
    } else if sc == "edge" {
        for x in 440..480 { for y in h - 60..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, water, SpawnOpt::default()); } }
    } else if sc == "sink" {
        for x in 102..220 { for y in h - 40..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, water, SpawnOpt::default()); } }
        let sand = e.db.id("SAND"); let stone = e.db.id("STONE");
        for x in 120..140 { for y in h - 50..h - 42 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, sand, SpawnOpt::default()); } }
        let g = e.new_group();
        for x in 170..180 { for y in h - 50..h - 42 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, stone, SpawnOpt { group: g, ..Default::default() }); } }
        for x in 195..215 { for y in h - 46..h - 42 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, oil, SpawnOpt::default()); } }
    } else {
        let lava = e.db.id("STEEL");
        for x in 102..220 { for y in h - 6..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, lava, SpawnOpt { temp: Some(900.0), flags: engine::F_PIN, ..Default::default() }); } }
        for x in 120..200 { for y in h - 26..h - 6 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, water, SpawnOpt { temp: Some(95.0), ..Default::default() }); } }
    }
    let n: usize = std::env::var("PROBE_N").ok().and_then(|v| v.parse().ok()).unwrap_or(300);
    let t0 = std::time::Instant::now();
    for k in 0..n {
        e.frame(true, false);
        if k % 25 == 24 && std::env::var("PROBE_MEAN").is_ok() { e.read_sync(); let mut acc: std::collections::BTreeMap<String, (f32, f32, i32)> = Default::default();
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; let a = acc.entry(e.db.mats[q[0] as usize].name.clone()).or_insert((0.0, -1e9, 0)); a.0 += p[1]; a.1 = a.1.max(q[1]); a.2 += 1; }
            println!("{k}: {}", acc.iter().map(|(n, a)| format!("{n} y{:.1} Tmax{:.0}", a.0 / a.2 as f32, a.1)).collect::<Vec<_>>().join(" | ")); }
        if k % 100 == 99 || k == n - 1 { e.read_sync(); println!("== frame {k} ({:.0}s)", t0.elapsed().as_secs_f32()); ascii(e, 96, 232, 0, e.h as usize, 2, 4); }
    }
}
fn probe() {
    let inst = wgpu::Instance::default();
    let ad = pollster::block_on(inst.request_adapter(&Default::default())).expect("adapter");
    let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
    let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).expect("device");
    let mut e = Engine::new(&dev, &q);
    if std::env::var("PROBE_DRIFT").is_ok() { probe_drift(&mut e); return; }
    if let Ok(sc) = std::env::var("PROBE_SCENE") { probe_scene(&mut e, &sc); return; }
    let wall = e.db.id("WALL"); let mat = e.db.id(&std::env::var("PROBE_MAT").unwrap_or("STONE".into()));
    let (w, h) = (e.w as i32, e.h as i32);
    for x in 0..w { for y in h - 6..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    // 칠하기처럼 몇 프레임에 걸쳐 원을 그린다
    let mut n = 0;
    let mut used = std::collections::HashSet::new();
    if std::env::var("PROBE_RIGID").is_ok() { e.rigid = false; }
    for kv in std::env::var("PROBE_SET").unwrap_or_default().split(',').filter(|s| !s.is_empty()) {
        let (k, v) = kv.split_once('=').unwrap(); let v: f32 = v.parse().unwrap();
        match k { "blast" => e.phys.blast = v, "sleep" => e.phys.sleep = v, "velk" => e.phys.velk = v, "cdb" => e.phys.cdb = v, "dmg" => e.phys.dmg = v, "kc" => e.phys.kc = v, "restv" => e.phys.restv = v, _ => panic!("{k}") }
    }
    let nf = std::env::var("PROBE_NF").ok().and_then(|v| v.parse().ok()).unwrap_or(6);
    let g0 = e.new_group(); let stroke = std::env::var("PROBE_STROKE").is_ok();
    for f in 0..nf {
        let g = if stroke { g0 } else if std::env::var("PROBE_TWO").is_ok() { if f < nf / 2 { g0 } else { g0 + 1000.0 } } else { e.new_group() };
        let (cx, cy) = (200.0 + f as f32 * 2.0, 100.0);
        for dy in -5..=5 { for dx in -5..=5 { if dx * dx + dy * dy > 25 { continue; } if !used.insert(((cx as i32) + dx, (cy as i32) + dy)) { continue; } e.spawn(cx + dx as f32 + 0.5, cy + dy as f32 + 0.5, mat, SpawnOpt { group: g, flags: if stroke && std::env::var("PROBE_NOPIN").is_err() { engine::F_PIN } else { 0 }, ..Default::default() }); n += 1; } }
        e.frame(true, false);
    }
    if stroke { e.launch = Some(engine::Launch { kind: 1, rect: [0.0; 4], group: g0, new_group: 0.0, vel: [0.0, 0.0] }); }
    for k in 0..60 {
        e.frame(true, false);
        if k % 10 == 9 || k < 4 {
            e.read_sync();
            let (mut mnx, mut mxx, mut mny, mut mxy, mut c) = (1e9f32, -1e9f32, 1e9f32, -1e9f32, 0);
            for s in 0..e.rb.n { let qq = e.rb.data[s * 8 + 1]; if qq[0] as usize != mat { continue; } let p = e.rb.data[s * 8]; c += 1; mnx = mnx.min(p[0]); mxx = mxx.max(p[0]); mny = mny.min(p[1]); mxy = mxy.max(p[1]); }
            for s in 0..e.rb.n.min(400) { let qq = e.rb.data[s * 8 + 1]; if qq[0] as usize != mat { continue; } if k < 4 && s % 20 == 0 { println!("  s{s} P{:?} R{:?} S{:?}", e.rb.data[s*8], e.rb.data[s*8+2], e.rb.data[s*8+7]); } }
            println!("frame {k}: {c}/{n} alive  x {mnx:.1}..{mxx:.1}  y {mny:.1}..{mxy:.1}");
        }
    }
}

fn shoot_probe() {
    let inst = wgpu::Instance::default();
    let ad = pollster::block_on(inst.request_adapter(&Default::default())).expect("adapter");
    let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
    let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).expect("device");
    let mut e = Engine::new(&dev, &q);
    shoot::probe(&mut e);
}

fn armor_probe() {
    let inst = wgpu::Instance::default();
    let ad = pollster::block_on(inst.request_adapter(&Default::default())).expect("adapter");
    let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
    let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).expect("device");
    let mut e = Engine::new(&dev, &q);
    armor::probe(&mut e);
}

fn main() -> eframe::Result {
    if std::env::var("PROBE").is_ok() { probe(); return Ok(()); }
    if std::env::var("SHOOT_PROBE").is_ok() { shoot_probe(); return Ok(()); }
    if std::env::var("ARMOR_PROBE").is_ok() { armor_probe(); return Ok(()); }
    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration::default();
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(ref mut c) = wgpu_options.wgpu_setup {
        c.device_descriptor = Arc::new(|adapter| {
            let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
            wgpu::DeviceDescriptor {
                label: Some("shardlab"),
                required_features: adapter.features() & want,
                required_limits: adapter.limits(),
                ..Default::default()
            }
        });
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("파편 실험실").with_inner_size([1500.0, 860.0]),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options,
        ..Default::default()
    };
    eframe::run_native("파편 실험실", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
