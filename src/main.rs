#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod sim;

use eframe::egui;
use sim::{Particle, Sim, SIM_H, SIM_W};

struct Mat {
    name: &'static str,
    color: [u8; 3],
    fixed: bool,
}

const MATS: &[Mat] = &[
    Mat { name: "모래", color: [214, 186, 120], fixed: false },
    Mat { name: "물", color: [70, 130, 220], fixed: false },
    Mat { name: "강철", color: [150, 158, 170], fixed: true },
    Mat { name: "나무", color: [140, 96, 52], fixed: false },
];

struct App {
    sim: Sim,
    tex_id: egui::TextureId,
    mat: usize,
    brush: f32,
    running: bool,
    substeps: u32,
    rng: u32,
    last_frame: std::time::Instant,
    fps: f32,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_fonts(&cc.egui_ctx);
        let rs = cc.wgpu_render_state.as_ref().expect("wgpu 렌더러가 필요해요");
        let sim = Sim::new(&rs.device);
        let tex_id = rs.renderer.write().register_native_texture(&rs.device, &sim.target_view, wgpu_filter());
        Self { sim, tex_id, mat: 0, brush: 6.0, running: true, substeps: 8, rng: 12345, last_frame: std::time::Instant::now(), fps: 0.0 }
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng as f32) / (u32::MAX as f32)
    }

    fn paint(&mut self, queue: &eframe::wgpu::Queue, at: egui::Pos2) {
        let m = &MATS[self.mat];
        let r = self.brush;
        let mut v = Vec::new();
        let ri = r.ceil() as i32;
        for dy in -ri..=ri {
            for dx in -ri..=ri {
                if (dx * dx + dy * dy) as f32 > r * r { continue; }
                let (x, y) = (at.x + dx as f32, at.y + dy as f32);
                if x < 0.0 || y < 0.0 || x >= SIM_W as f32 || y >= SIM_H as f32 { continue; }
                let j = 0.85 + 0.15 * self.rand();
                let c = [(m.color[0] as f32 * j) as u32, (m.color[1] as f32 * j) as u32, (m.color[2] as f32 * j) as u32];
                v.push(Particle {
                    pos: [x, y],
                    vel: [(self.rand() - 0.5) * 0.05, 0.0],
                    color: c[0] | c[1] << 8 | c[2] << 16 | 255 << 24,
                    mat: if m.fixed { 0 } else { self.mat as u32 + 1 },
                    _pad: [0; 2],
                });
            }
        }
        self.sim.add(queue, &v);
    }
}

fn wgpu_filter() -> eframe::wgpu::FilterMode { eframe::wgpu::FilterMode::Nearest }

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("plex_kr".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../assets/IBMPlexSansKR-Regular.ttf"))));
    for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts.families.entry(fam).or_default().insert(0, "plex_kr".into());
    }
    ctx.set_fonts(fonts);
    ctx.set_visuals(egui::Visuals::dark());
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let rs = frame.wgpu_render_state().expect("wgpu").clone();

        let now = std::time::Instant::now();
        let dt = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;
        if dt > 0.0 { self.fps = self.fps * 0.9 + 0.1 / dt; }

        if ctx.input(|i| i.key_pressed(egui::Key::Space)) { self.running = !self.running; }

        egui::Panel::top("top").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("파편 실험실");
                ui.label("네이티브 뼈대");
                ui.separator();
                if ui.button(if self.running { "일시정지 (Space)" } else { "계속 (Space)" }).clicked() { self.running = !self.running; }
                if ui.button("전부 지우기").clicked() { self.sim.clear(); }
                ui.separator();
                ui.label(format!("입자 {} · {:.0} fps · {}", self.sim.count, self.fps, rs.adapter.get_info().name));
            });
        });

        egui::Panel::right("side").min_size(220.0).show(ui, |ui| {
            ui.heading("재질");
            for (k, m) in MATS.iter().enumerate() {
                let col = egui::Color32::from_rgb(m.color[0], m.color[1], m.color[2]);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 3.0, col);
                    ui.selectable_value(&mut self.mat, k, m.name);
                });
            }
            ui.separator();
            ui.add(egui::Slider::new(&mut self.brush, 1.0..=30.0).text("붓 크기"));
            ui.add(egui::Slider::new(&mut self.sim.gravity, 0.0..=0.2).text("중력"));
            ui.add(egui::Slider::new(&mut self.substeps, 1..=32).text("세부 단계"));
        });

        egui::CentralPanel::default().show(ui, |ui| {
            let avail = ui.available_size();
            let scale = (avail.x / SIM_W as f32).min(avail.y / SIM_H as f32).max(0.1);
            let size = egui::vec2(SIM_W as f32 * scale, SIM_H as f32 * scale);
            let resp = ui.add(egui::Image::new(egui::load::SizedTexture::new(self.tex_id, size)).sense(egui::Sense::click_and_drag()));
            if resp.is_pointer_button_down_on() {
                if let Some(p) = resp.interact_pointer_pos() {
                    let local = (p - resp.rect.min) / scale;
                    self.paint(&rs.queue, egui::pos2(local.x, local.y));
                }
            }
        });

        self.sim.frame(&rs.device, &rs.queue, self.substeps, self.running);
        ctx.request_repaint();
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("파편 실험실").with_inner_size([1280.0, 800.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native("파편 실험실", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
