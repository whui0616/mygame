// 장면 고르기 메뉴와 장면 안내 문구. 불러오기 자체는 main이 load()를 불러 한다 (되돌리기 기록을 먼저 남길 수 있게).
use crate::engine::Engine;
use crate::scenes::{self, Pick};
use eframe::egui;

pub struct SceneUi {
    pub cur: usize,
    missing: Vec<Vec<String>>,
    hint: Option<(String, String, std::time::Instant)>,
}

impl SceneUi {
    pub fn new(db: &crate::mats::MatDb) -> Self { SceneUi { cur: 0, missing: scenes::availability(db), hint: None } }

    /// 위쪽 줄 메뉴. 불러올 장면 번호를 돌려준다.
    pub fn bar(&mut self, ui: &mut egui::Ui) -> Option<usize> {
        let mut want = None;
        egui::ComboBox::from_id_salt("scene").selected_text(scenes::LIST[self.cur].name).show_ui(ui, |ui| {
            for (k, sc) in scenes::LIST.iter().enumerate() {
                let miss = &self.missing[k];
                let r = ui.add_enabled(miss.is_empty(), egui::Button::selectable(self.cur == k, sc.name));
                let r = if miss.is_empty() { r } else { r.on_disabled_hover_text(format!("아직 설치형에 없는 재질: {}", miss.join(", "))) };
                if r.clicked() { want = Some(k); }
            }
        });
        if ui.button("장면 다시").on_hover_text("지금 장면을 처음 상태로").clicked() { want = Some(self.cur); }
        want
    }

    /// 엔진을 비우고 장면을 넣는다. 장면이 골라 둔 왼쪽·오른쪽 항목을 돌려준다.
    pub fn load(&mut self, e: &mut Engine, k: usize) -> Option<(Option<Pick>, Option<Pick>)> {
        let sc = &scenes::LIST[k];
        let s = scenes::build(&e.db, sc.key)?;
        if !s.missing.is_empty() { self.flash(sc.name, &format!("이 장면에 쓰는 재질({})이 아직 설치형에 없어요.", s.missing.join(", "))); return None; }
        self.cur = k;
        e.reset();
        scenes::commit(e, &s);
        e.view = s.view.unwrap_or(1);
        self.flash(s.title, s.msg);
        Some((s.left, s.right))
    }
    pub fn flash(&mut self, title: &str, msg: &str) { self.hint = Some((title.into(), msg.into(), std::time::Instant::now())); }

    /// 화면 왼쪽 아래 안내 (14초 뒤 사라짐)
    pub fn overlay(&mut self, ctx: &egui::Context, canvas: egui::Rect) {
        let Some((title, msg, at)) = &self.hint else { return };
        if at.elapsed().as_secs_f32() > 14.0 { self.hint = None; return; }
        let (title, msg) = (title.clone(), msg.clone());
        let mut close = false;
        egui::Area::new(egui::Id::new("scene_hint")).fixed_pos(canvas.left_bottom() + egui::vec2(10.0, -40.0)).pivot(egui::Align2::LEFT_BOTTOM).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width((canvas.width() - 40.0).clamp(200.0, 720.0));
                ui.horizontal_wrapped(|ui| {
                    if !title.is_empty() { ui.strong(&title); }
                    ui.label(&msg);
                    if ui.small_button("닫기").clicked() { close = true; }
                });
            });
        });
        if close { self.hint = None; }
    }
}

/// 시험용 (PROBE_SCENES=1, PROBE_SCENE=키로 하나만): 장면을 넣고 몇 프레임 돌려 입자 수를 본다
pub fn probe() {
    use eframe::wgpu;
    let inst = wgpu::Instance::default();
    let ad = pollster::block_on(inst.request_adapter(&Default::default())).expect("adapter");
    let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
    let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).expect("device");
    let mut e = Engine::new(&dev, &q);
    let mut ui = SceneUi::new(&e.db);
    let only = std::env::var("PROBE_SCENE").ok();
    for (k, sc) in scenes::LIST.iter().enumerate() {
        if only.as_deref().is_some_and(|o| o != sc.key) { continue; }
        let n = scenes::build(&e.db, sc.key).map(|s| s.cells()).unwrap_or(0);
        ui.load(&mut e, k);
        // PROBE_AIR=프레임 수: 장면마다 공기 기압 장부 (Σp, Σ|p|, 최대 |p|)
        if let Some(nf) = std::env::var("PROBE_AIR").ok().and_then(|v| v.parse::<usize>().ok()) {
            for f in 0..nf {
                e.frame(true, false);
                if (f + 1) % (nf / 5).max(1) == 0 {
                    let (_, _, air) = e.read_air();
                    let (mut s, mut sa, mut mx) = (0.0f32, 0.0f32, 0.0f32);
                    for v in &air { s += v[2]; sa += v[2].abs(); mx = mx.max(v[2].abs()); }
                    println!("{:8} f{:4}: Σp {s:9.3} Σ|p| {sa:9.3} 최대 {mx:.3}", sc.key, f + 1);
                }
            }
            continue;
        }
        for _ in 0..6 { e.frame(true, false); }
        e.read_sync(); e.read_sync();
        println!("{:8} 칸 {n:6} → 입자 {:6}", sc.key, e.rb.alive);
    }
}
