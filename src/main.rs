#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod mats;

use eframe::{egui, wgpu};
use engine::{Engine, SpawnOpt};
use std::sync::Arc;

struct App {
    eng: Engine,
    tex_id: egui::TextureId,
    cat: usize,
    sel: Sel,
    brush: f32,
    running: bool,
    step_once: bool,
    start: std::time::Instant,
    last_frame: std::time::Instant,
    fps: f32,
    hover: Option<(f32, f32)>,
    read_every: u32,
    occ: Vec<bool>,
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
        Self { eng, tex_id, cat: 0, sel: Sel::Mat(sand), brush: 4.0, running: true, step_once: false, start: now, last_frame: now, fps: 0.0, hover: None, read_every: 0, occ: vec![false; (eng_w * eng_h) as usize] }
    }

    fn paint(&mut self, at: egui::Pos2) {
        let r = self.brush;
        let ri = r.ceil() as i32;
        match self.sel.clone() {
            Sel::Mat(t) => {
                if t == 0 { self.eng.op.tool = 10; self.eng.op.tp = [at.x, at.y]; self.eng.op.tr = r; return; }
                let group = if self.eng.db.mats[t].kind == mats::K_SOLID { self.eng.new_group() } else { 0.0 };
                for dy in -ri..=ri {
                    for dx in -ri..=ri {
                        if (dx * dx + dy * dy) as f32 > r * r { continue; }
                        let (x, y) = (at.x.floor() + dx as f32 + 0.5, at.y.floor() + dy as f32 + 0.5);
                        if x < 0.0 || y < 0.0 || x >= self.eng.w as f32 || y >= self.eng.h as f32 { continue; }
                        if self.occupied(x, y) { continue; }
                        self.eng.spawn(x, y, t, SpawnOpt { group, ..Default::default() });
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
    // 같은 칸을 겹쳐 채우지 않도록 (읽어 온 상태 + 이번에 칠한 칸)
    fn occupied(&self, x: f32, y: f32) -> bool {
        let (cx, cy) = (x as usize, y as usize);
        self.occ.get(cy * self.eng.w as usize + cx).copied().unwrap_or(false)
    }
    fn mark(&mut self, x: f32, y: f32) { let i = y as usize * self.eng.w as usize + x as usize; if i < self.occ.len() { self.occ[i] = true; } }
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
            if i.key_pressed(egui::Key::F) { self.step_once = true; self.running = false; }
            for (k, v) in [(egui::Key::Num1, 1), (egui::Key::Num2, 2), (egui::Key::Num3, 3), (egui::Key::Num4, 4), (egui::Key::Num5, 5), (egui::Key::Num6, 6)] { if i.key_pressed(k) { self.eng.view = v; } }
        });

        egui::Panel::top("top").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("파편 실험실");
                ui.separator();
                if ui.button(if self.running { "일시정지 (Space)" } else { "계속 (Space)" }).clicked() { self.running = !self.running; }
                if ui.button("한 칸 (F)").clicked() { self.step_once = true; self.running = false; }
                if ui.button("전부 지우기").clicked() { self.eng.reset(); self.occ.fill(false); }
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
                        if ui.add(b).on_hover_text(tip).clicked() { self.sel = sel; }
                    }
                });
            });
            ui.separator();
            ui.add(egui::Slider::new(&mut self.brush, 0.5..=30.0).text("붓 크기"));
            ui.add(egui::Slider::new(&mut self.eng.sub_steps, 4..=64).text("세부 단계"));
            ui.checkbox(&mut self.eng.show_grid, "격자 보이기");
            ui.checkbox(&mut self.eng.rigid, "강체 덩어리");
        });

        egui::CentralPanel::default().show(ui, |ui| {
            let avail = ui.available_size();
            let (w, h) = (self.eng.w as f32, self.eng.h as f32);
            let scale = (avail.x / w).min(avail.y / h).max(0.1);
            let size = egui::vec2(w * scale, h * scale);
            let resp = ui.add(egui::Image::new(egui::load::SizedTexture::new(self.tex_id, size)).sense(egui::Sense::click_and_drag()));
            self.hover = resp.hover_pos().map(|p| { let l = (p - resp.rect.min) / scale; (l.x, l.y) });
            if resp.is_pointer_button_down_on() {
                if let Some(p) = resp.interact_pointer_pos() {
                    let l = (p - resp.rect.min) / scale;
                    self.paint(egui::pos2(l.x, l.y));
                }
            }
            if let Some((x, y)) = self.hover {
                if let Some(s) = self.eng.particle_at(x, y) {
                    let q = self.eng.rb.data[s * 8 + 1];
                    let m = &self.eng.db.mats[q[0] as usize];
                    egui::Area::new(egui::Id::new("hover")).fixed_pos(resp.rect.left_top() + egui::vec2(8.0, 8.0)).show(&ctx, |ui| {
                        ui.label(egui::RichText::new(format!("{} · {:.0}°C · 내구 {:.0}", m.name, q[1], q[2])).background_color(egui::Color32::from_black_alpha(180)));
                    });
                }
            }
        });

        let run = self.running;
        let once = std::mem::take(&mut self.step_once);
        self.eng.frame(run, once);
        self.eng.draw(self.start.elapsed().as_secs_f32());
        self.read_every += 1;
        if self.eng.read_poll() { self.rebuild_occ(); }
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
    }
}

fn main() -> eframe::Result {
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
