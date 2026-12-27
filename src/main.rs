#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod airtemp;
mod ammobank;
mod airvap;
mod airwall;
mod bondfix;
mod joint;
mod heavy; mod gsplit;
mod lsm;
mod mpm;
mod airwave;
mod armor;
mod bounce;
mod cannon;
mod cookoff;
mod capture;
mod propgas;
mod circuit;
mod detspread;
mod shock;
mod du;
mod engine;
mod gpu_guard;
mod explosives;
mod fx;
mod labtest;
mod mats;
mod matlist;
mod uishot;
mod prop;
mod tools;
mod vecimg;
mod ptable;
mod shader_check;
mod sleep_check;
mod snapshot;
mod shoot;
mod grab;
mod weldtest;
mod world;
mod phase;
mod scenes;
mod scene_ui;

use eframe::{egui, wgpu};
use engine::{Engine, SpawnOpt};
use tools::{Sel, Tools};
use std::sync::Arc;

struct App {
    eng: Engine,
    tex_id: egui::TextureId,
    cat: usize,
    /// 재질 목록 정렬 (기준, 내림차순). None이면 기본 순서
    sort: Option<(matlist::Key, bool)>,
    props: matlist::Props,
    /// 붓·도구·도장·확대 (tools.rs)
    tools: Tools,
    running: bool,
    step_once: bool,
    start: std::time::Instant,
    last_frame: std::time::Instant,
    fps: f32,
    hover: Option<(f32, f32)>,
    read_every: u32,
    ptable: ptable::PTable,
    /// 저장·불러오기, 되돌리기, 속도
    save: snapshot::SaveLab,
    /// 장면 메뉴 (scene_ui.rs)
    scene: scene_ui::SceneUi,
    /// 발사·잡기 도구
    shooter: shoot::Shooter,
    /// 잡기 도구 (G): 덩어리를 통째로 잡아 옮기고 던진다
    grabber: grab::Grabber,
    /// G를 누르기 전에 고른 것 (다시 G를 누르면 돌아감)
    grab_prev: Option<Sel>,
    /// 오른쪽 패널을 펼쳤는지 (B로 접기)
    dock_open: bool,
    /// 단축키 모음 창 (F1)
    help: bool,
    /// 환경설정 창 (Esc: 취소할 게 없을 때)
    prefs: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_fonts(&cc.egui_ctx);
        let rs = cc.wgpu_render_state.as_ref().expect("wgpu 렌더러가 필요해요");
        // 장치 끊김·wgpu 오류를 panic 대신 crash 파일에 남기고, 끊기면 마지막 상태로 다시 켠다 (gpu_guard.rs)
        gpu_guard::install(&rs.device, Some(&rs.adapter.get_info()));
        let mut eng = Engine::new(&rs.device, &rs.queue);
        // 게임 창의 가장자리 기본값: 벽 너머는 사라짐 (사용자 요청). 시험 도구(PROBE·pen_suite)는 Env 기본값(벽) 그대로
        eng.world.env.edge = 1;
        let tex_id = rs.renderer.write().register_native_texture(&rs.device, eng.target_view(), wgpu::FilterMode::Linear);
        // 돋보기용 (칸이 또렷하게)
        let mag_id = rs.renderer.write().register_native_texture(&rs.device, eng.target_view(), wgpu::FilterMode::Nearest);
        let now = std::time::Instant::now();
        demo(&mut eng);
        let tools = Tools::new(&eng, mag_id);
        let scene = scene_ui::SceneUi::new(&eng.db);
        let mut save = snapshot::SaveLab::default();
        save.scenes = scene.choices();
        // 그래픽 장치가 끊겨 다시 켜진 것이면: 끊기기 직전에 읽어 둔 상태를 불러온다 (불러온 뒤 일시정지)
        if let Some(p) = std::env::var_os("SHARDLAB_RECOVER").map(std::path::PathBuf::from).filter(|p| p.exists()) { save.load_path(p); save.recovered = true; }
        else if std::env::var("SHARDLAB_RELAUNCH_N").is_ok() { save.flash("그래픽카드가 끊겨서 게임을 다시 켰어요. 끊기기 전 상태는 못 읽었어요."); }
        // exe에 SVG·그림 파일을 끌어다 놓거나 "연결 프로그램"으로 열면 벡터 그림 놓기·밑그림으로 시작
        save.vec_in = std::env::args_os().skip(1).map(std::path::PathBuf::from)
            .find(|p| p.exists() && p.extension().is_some_and(|e| ["svg", "svgz", "png", "jpg", "jpeg", "bmp", "webp"].iter().any(|x| e.eq_ignore_ascii_case(x))));
        let props = matlist::Props::new(&eng.db);
        Self { eng, tex_id, cat: 0, sort: None, props, tools, running: true, step_once: false, start: now, last_frame: now, fps: 0.0, hover: None, read_every: 0, ptable: Default::default(), scene, shooter: shoot::Shooter::default(), grabber: Default::default(), grab_prev: None, save, dock_open: true, help: false, prefs: false }.start_paused()
    }
}

impl App {
    /// 시험: START_PAUSED=1이면 일시정지로 시작 (클라우드 화면 시험은 실행 중 1fps라 입력이 잘 안 먹는다)
    fn start_paused(mut self) -> Self { if std::env::var("START_PAUSED").is_ok() { self.running = false; } self }
}

/// 위 막대(재생 속도·보기 전환. 나머지는 단축키) + 오른쪽 패널(재질, 도구, 설정). B로 오른쪽 패널을 접으면 시뮬레이션 화면이 넓어진다.
impl App {
    fn dock(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("top").show(ui, |ui| {
            egui::ScrollArea::horizontal().id_salt("bar").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                ui.horizontal(|ui| {
                    // 위쪽 띠에는 재생 속도와 보기 전환만. 나머지는 단축키 (F1 단축키 창)
                    // 재생/멈춤 버튼 (Space와 같음): 지금 상태를 아이콘과 글씨로 보인다 (글꼴에 ▶⏸가 없을 수 있어 직접 그린다)
                    {
                        let txt = if self.running { "     멈춤" } else { "     재생" };
                        let fill = if self.running { egui::Color32::from_rgb(45, 48, 54) } else { egui::Color32::from_rgb(150, 105, 20) };
                        let r = ui.add(egui::Button::new(txt).fill(fill).min_size(egui::vec2(68.0, 0.0))).on_hover_text("재생 / 일시정지 (Space)");
                        let c = egui::pos2(r.rect.left() + 16.0, r.rect.center().y); let col = egui::Color32::from_gray(230);
                        if self.running {
                            for dx in [-4.0f32, 2.0] { ui.painter().rect_filled(egui::Rect::from_min_size(c + egui::vec2(dx, -6.0), egui::vec2(3.0, 12.0)), 0.0, col); }
                        } else {
                            ui.painter().add(egui::Shape::convex_polygon(vec![c + egui::vec2(-4.0, -6.5), c + egui::vec2(6.0, 0.0), c + egui::vec2(-4.0, 6.5)], col, egui::Stroke::NONE));
                        }
                        if r.clicked() { self.running = !self.running; r.surrender_focus(); }
                    }
                    self.save.speed_bar(ui);
                    // 빠른 탄 때문에 세부단계가 예산을 넘으면 게임 시간이 실제보다 느리게 흐른다: 그때만 보인다
                    // 실제 시간 대비 속도: 한 화면 프레임에 게임 시간 1/60초 × time_scale이 흐른다. 화면이 60fps보다 느리면 그만큼 더 느리다
                    let rt = self.eng.time_scale * (self.fps / 60.0).min(1.0);
                    if self.running && self.save.time.speed >= 100.0 && rt < 0.95 {
                        let why = if self.eng.time_scale < 0.95 { "빠른 탄이 칸을 건너뛰지 않게 계산을 잘게 나누느라" } else { "그래픽카드가 한 프레임(1/60초) 계산을 제때 못 끝내서" };
                        ui.colored_label(egui::Color32::from_rgb(255, 170, 60), format!("실제의 {:.0}% 속도", rt * 100.0))
                            .on_hover_text(format!("{why} 지금은 실제 시간보다 느리게 흐르고 있어요. 물리 계산은 그대로 정확해요."));
                    }
                    ui.separator();
                    for (v, n) in [(1, "평소"), (2, "기압"), (3, "온도"), (4, "충격 강도"), (5, "공기 흐름"), (6, "방사선"), (7, "잔상"), (8, "산소"), (9, "입자만")] { ui.selectable_value(&mut self.eng.view, v, n).on_hover_text(format!("{v} 키")); }
                    ui.separator();
                    if ui.add(egui::Button::new(egui::RichText::new("단축키 (F1)").weak()).frame(false)).on_hover_text("단축키 모음 보기").clicked() { self.help = !self.help; }
                });
            });
        });
        if !self.dock_open { return; }
        // 오른쪽 패널: 가장 좁은 너비로 고정 (사용자 요청: 끌어서 크기 바꾸지 않음)
        egui::Panel::right("side").exact_size(SIDE_W).resizable(false).show(ui, |ui| {
            let h = ui.available_height();
            ui.allocate_ui(egui::vec2(ui.available_width(), h * 0.45), |ui| self.materials(ui));
            ui.separator();
            egui::ScrollArea::vertical().id_salt("opts").auto_shrink([false, false]).show(ui, |ui| {
                self.tools.panel(ui, &mut self.eng);
                ui.separator();
                self.settings(ui);
            });
        });
    }

    /// 단축키 모음 (F1). 위쪽 띠의 버튼을 뺀 대신 여기서 찾는다
    fn help_window(&mut self, ctx: &egui::Context) {
        if !self.help { return; }
        let mut open = true;
        const KEYS: &[(&str, &[(&str, &str)])] = &[
            ("실행", &[("Space", "일시정지 / 계속"), ("F (누르고 있기)", "한 칸씩 천천히 진행"), ("- / =", "재생 속도 한 단계 느리게 / 빠르게"), ("1 ~ 9", "보기 전환 (평소, 기압, 온도, 충격 강도, 공기 흐름, 방사선, 잔상, 산소, 입자만: 불·연기·빛 효과 없이 입자 점만)")]),
            ("저장·장면", &[("Ctrl+S (위쪽 저장 버튼)", "저장 창: 이름 적고 Enter로 저장 (개수 제한 없음, 같은 이름이면 덮어쓸지 물어봄) · 내 저장 목록(최근 순) · 기본 장면 · 저장 폴더 열기"), ("Ctrl+F", "저장 창의 찾기 칸으로: 치는 대로 내 저장·기본 장면을 거름, Enter면 맨 위 것 불러오기"), ("Ctrl+O", "파일 열기"), ("Ctrl+Z", "되돌리기"), ("Ctrl+Y", "다시 하기 (Ctrl+Shift+Z도 됨)"), ("Ctrl+R / F5 (위쪽 재시작 버튼)", "마지막으로 불러오거나 저장한 상태로 리셋 (아직 없으면 켰을 때 처음 화면)"), ("Ctrl+Delete", "전부 지우기 (Ctrl+Z로 되돌릴 수 있음)")]),
            ("화면", &[("B", "오른쪽 패널 접기 / 펼치기"), ("F11", "전체 화면 / 창 모드"), ("P", "주기율표"), ("Z", "돋보기 켜기 / 끄기"), ("0 / Home", "확대 원래대로"), ("F1", "이 창 열기 / 닫기"), ("Esc", "환경설정 창 (취소할 게 있으면 취소가 먼저)")]),
            ("그리기", &[("Ctrl+C", "영역 끌어서 복사 (온도·결합·고정도 같이)"), ("Ctrl+X", "영역 끌어서 잘라내기"), ("Ctrl+V", "붙이기 (클릭해서 놓기)"), ("U", "밑그림 보이기·숨기기 (PNG·JPG를 Ctrl+O나 끌어다 놓기로 깔면 반투명 밑그림, 그 위에 붓으로 따라 그리기)"), ("Ctrl+O / 끌어다 놓기", "SVG 벡터 그림 불러오기: 윤곽선만 왼쪽 버튼 재질로 (끌기 옮기기 · 휠 크기 · Shift+휠 선 굵기 · Alt+휠 회전 · R/H/V · Enter 놓기 · Esc 취소)"), ("휠 / [ ]", "붓 크기 (가로·세로 같이)"), ("Shift+휠", "붓 가로만 늘이기·줄이기 (타원 붓)"), ("Alt+휠", "붓 세로만 늘이기·줄이기 (타원 붓)"), ("Tab", "붓 모양 바꾸기"), ("G", "잡기 도구: 덩어리를 눌러 끌기, 실행 중엔 놓으면 던져짐 (다시 G: 원래 도구로)"), ("W", "붙이기 도구: 문지른 자리에서 맞닿은 재질끼리 결합해 한 물체로 (다시 W: 원래 도구로)"), ("Shift+W", "떼기 도구: 문지른 자리의 다른 재질 사이 결합 끊기"), ("Q", "고정 그리기 켜기 / 끄기"), ("S", "영역 복사"), ("X", "영역 잘라내기"), ("L", "복사한 것 붙이기"), ("R / H / V", "붙이기 중 돌리기 / 좌우 뒤집기 / 상하 뒤집기"), ("Esc", "취소 (취소할 게 없으면 환경설정 창)"), ("Shift+끌기", "선 그리기"), ("Ctrl+끌기", "사각형 그리기"), ("Ctrl+Shift+클릭", "채우기")]),
            ("발사 도구", &[("좌클릭+끌기", "누른 물체 하나를 끈 방향으로 쏘기 (빈 곳: 등록한 탄)"), ("Shift+끌기", "영역 상자 그리기 (안의 고체를 한 탄으로 묶음)"), ("상자 안을 끌기", "그 영역을 쏘기. 상자는 남아서 다시 끌면 같은 탄이 또 나감"), ("Shift+클릭", "영역 상자 지우기"), ("저장한 탄 (발사 설정)", "이름 적고 저장(Enter): 지금 탄 저장, 개수 제한 없음, 같은 이름이면 덮어쓸지 물어봄 · 찾기 칸: 이름으로 거르기 · 목록 클릭: 꺼내기 · 오른쪽 클릭: 지우기(확인)")]),
        ];
        egui::Window::new("단축키").open(&mut open).pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center()).collapsible(false).resizable(false).show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                for (gi, (title, rows)) in KEYS.iter().enumerate() {
                    if gi > 0 { ui.separator(); }
                    ui.vertical(|ui| {
                        ui.strong(*title);
                        egui::Grid::new(("help", gi)).num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                            for (k, d) in rows.iter() { ui.label(egui::RichText::new(*k).monospace().color(egui::Color32::from_rgb(140, 200, 255))); ui.label(*d); ui.end_row(); }
                        });
                    });
                }
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) { open = false; }
        if !open { self.help = false; }
    }

    /// 재질·도구 고르기: 분류 탭 + 버튼 (가로로 흘려 채움)
    fn materials(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for (k, c) in self.eng.db.cats.iter().enumerate() { ui.selectable_value(&mut self.cat, k, &c.name); }
        });
        // 특성별 정렬: 한 번 누르면 오름차순(↑), 같은 것을 또 누르면 내림차순(↓)
        let keys = self.props.keys(&self.eng.db.cats[self.cat].items);
        let sort = self.sort.filter(|s| keys.contains(&s.0));
        if !keys.is_empty() {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if ui.selectable_label(sort.is_none(), "기본순").clicked() { self.sort = None; }
                for k in keys {
                    let on = sort.filter(|s| s.0 == k).map(|s| s.1);
                    let t = match on { Some(false) => format!("{} ↑", k.label()), Some(true) => format!("{} ↓", k.label()), None => k.label().into() };
                    if ui.selectable_label(on.is_some(), t).on_hover_text(format!("{}\n한 번 더 누르면 거꾸로 정렬해요.", k.tip())).clicked() { self.sort = Some((k, on == Some(false))); }
                }
            });
        }
        ui.separator();
        egui::ScrollArea::vertical().id_salt("items").auto_shrink([false, true]).show(ui, |ui| {
            let sort = self.sort.filter(|s| self.props.keys(&self.eng.db.cats[self.cat].items).contains(&s.0));
            let items = match sort { Some((k, desc)) => self.props.sorted(&self.eng.db.cats[self.cat].items, k, desc), None => self.eng.db.cats[self.cat].items.clone() };
            ui.horizontal_wrapped(|ui| {
                for it in &items {
                    let (label, col, sel, tip) = if let Some(m) = it.m {
                        let mm = &self.eng.db.mats[m];
                        (mm.sym.clone().map(|s| format!("{} {}", s, mm.name)).unwrap_or(mm.name.clone()), mm.c, Sel::Mat(m), mm.desc.clone())
                    } else {
                        let t = it.t.clone().unwrap_or_default();
                        let tl = self.eng.db.tools.get(&t).cloned();
                        (tl.as_ref().map(|x| x.name.clone()).unwrap_or(t.clone()), tl.as_ref().map(|x| x.c).unwrap_or([200, 200, 200]), Sel::Tool(t), tl.map(|x| x.desc).unwrap_or_default())
                    };
                    // 칸은 재질 색 그대로(불투명), 글씨는 밝은 칸이면 검정·어두운 칸이면 흰색 (WCAG 대비 기준)
                    let c = egui::Color32::from_rgb(col[0], col[1], col[2]);
                    let b = egui::Button::new(egui::RichText::new(label).color(label_color(col)).strong()).fill(c).selected(self.tools.sel == sel);
                    // 정렬 중이면 한 줄에 하나씩, 오른쪽에 그 값
                    let b = match (sort, it.m) { (Some((k, _)), Some(m)) => b.min_size(egui::vec2(ui.max_rect().width(), 0.0)).right_text(egui::RichText::new(self.props.text(m, k)).color(label_color(col))), _ => b };
                    // 왼쪽 버튼에 지정된 칸은 흰 테두리, 오른쪽 버튼은 파란 테두리
                    let b = if self.tools.sel == sel { b.stroke(egui::Stroke::new(2.0, egui::Color32::WHITE)) }
                        else if self.tools.sel_r == sel { b.stroke(egui::Stroke::new(2.0, egui::Color32::from_rgb(120, 180, 255))) } else { b };
                    let r = ui.add(b).on_hover_text(format!("{tip}\n왼쪽 클릭: 왼쪽 버튼에 지정 · 오른쪽 클릭: 오른쪽 버튼에 지정"));
                    if sel == Sel::Tool("ptable".into()) { if r.clicked() || r.secondary_clicked() { self.ptable.toggle(); } continue; }
                    if r.clicked() { self.tools.sel = sel.clone(); }
                    if r.secondary_clicked() { self.tools.sel_r = sel; }
                }
            });
        });
    }

    /// 고른 항목별 설정(레이저·발사)과 시뮬레이션 설정
    fn settings(&mut self, ui: &mut egui::Ui) {
        let laser = self.eng.db.id("LASER");
        if self.tools.sel == Sel::Mat(laser) || self.tools.sel_r == Sel::Mat(laser) {
            ui.horizontal_wrapped(|ui| {
                ui.label("레이저 방향");
                for (d, n) in [(0, "→"), (1, "↓"), (2, "←"), (3, "↑")] { ui.selectable_value(&mut self.eng.fx.laser_dir, d, n); }
            });
            ui.add(egui::Slider::new(&mut self.eng.fx.laser_nm, 400.0..=700.0).text("레이저 파장 nm"));
            ui.separator();
        }
        if matches!(&self.tools.sel, Sel::Tool(t) if t == "launch") || matches!(&self.tools.sel_r, Sel::Tool(t) if t == "launch") {
            self.shooter.options_ui(ui, &mut self.eng);
            ui.separator();
        }
        if matches!(&self.tools.sel, Sel::Tool(t) if t == "grab") || matches!(&self.tools.sel_r, Sel::Tool(t) if t == "grab") {
            ui.label(egui::RichText::new("잡기 (G)").strong());
            ui.label(egui::RichText::new(format!("고체 덩어리를 누른 채로 끌면 통째로 따라와요. 실행 중엔 놓는 순간의 속도로 던져져요 (손 속도 최대 {:.0} m/s). 일시정지 중엔 다른 물체에 막히는 데까지 옮기기만 해요. 고정된 덩어리는 핀 뽑기로 먼저 풀어 주세요.", grab::MAX_MS)).small());
            ui.separator();
        }
    }

    /// Esc 환경설정 창: 패널에서 뺀 설정들 (사용자 요청: 패널은 재질·도구와 지금 고른 도구에 바로 필요한 것만).
    /// 금속판 휨은 기본 켬, 시뮬레이션 칸에서 끌 수 있다
    fn prefs_window(&mut self, ctx: &egui::Context) {
        if !self.prefs { return; }
        let mut open = true;
        egui::Window::new("환경설정 (Esc)").open(&mut open).pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center())
            .collapsible(false).resizable(true).default_width(440.0).default_height(ctx.content_rect().height() * 0.8).show(ctx, |ui| {
            egui::ScrollArea::vertical().id_salt("prefs").auto_shrink([false, false]).show(ui, |ui| {
                self.tools.prefs_ui(ui, &mut self.eng);
                ui.separator();
                self.shooter.prefs_ui(ui, &mut self.eng);
                ui.separator();
                ui.strong("화면");
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.eng.fx.bloom, "빛 번짐");
                    ui.checkbox(&mut self.eng.show_grid, "격자 보이기");
                });
                ui.separator();
                ui.strong("시뮬레이션");
                ui.add(egui::Slider::new(&mut self.eng.sub_steps, 4..=64).text("세부 단계"));
                ui.checkbox(&mut self.eng.rigid, "강체 덩어리");
                let mut pb = self.eng.joint_auto;
                if ui.checkbox(&mut pb, "금속판 휨").on_hover_text("쏠 때 탄 길에서 처음 맞는 연성 금속(강철·알루미늄·구리 등)을 연속체(MPM)로 바꿔 휘고 찢어지게 해요.\n곧은 판은 통째로, 전차처럼 큰 구조는 맞을 자리 둘레만. 두꺼운 판은 탄 크기 마개가 빠지고 둘레가 말려요.\n끄면 예전처럼 구멍만 나요").changed() { self.eng.set_plate_bend(pb); }
                ui.checkbox(&mut self.eng.heavy_target, "무거운 표적").on_hover_text("쏘는 순간 탄 길에서 처음 맞는 고체 덩어리를 무겁게 해요. 배수는 깊이 비(표적 가장 긴 쪽 ÷ 탄 지름): 앞뒤 깊이가 있는 진짜 전차처럼.\n2D 한 장이라 가벼운 전차가 포탄에 뒤집혀 날아가던 것을 막아요. 쪼개진 조각도 무거운 채로 남아요.\n한 번 무거워진 덩어리는 장면을 다시 불러올 때까지 무거워요");
                ui.separator();
                self.eng.circuit.ui(ui);
                self.eng.world.ui(ui);
            });
        });
        if !open { self.prefs = false; }
    }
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
        self.gpu_lost_check();
        let ctx = ui.ctx().clone();
        let now = std::time::Instant::now();
        let dt = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;
        if dt > 0.0 { self.fps = self.fps * 0.9 + 0.1 / dt; }
        self.eng.op = engine::Op { grab_idx: -1, ..Default::default() };

        // Esc: 취소할 것(창·붙이기·벡터 그림·돋보기·누르는 중 등)이 있으면 그걸 먼저, 없으면 환경설정 창 열기/닫기
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !ctx.egui_wants_keyboard_input();
        let esc_busy = self.help || self.ptable.open || self.save.is_open() || self.tools.esc_busy() || self.shooter.is_down() || self.grabber.is_down();
        if esc { if self.prefs { self.prefs = false; } else if !esc_busy { self.prefs = true; } }
        self.save.input(&ctx);
        // 위쪽 띠에서 뺀 버튼들의 단축키 (Ctrl 조합은 붓 단축키 R보다 먼저 가져간다)
        let mut clear_all = false;
        ctx.input_mut(|i| {
            use egui::{Key, Modifiers as M};
            if i.consume_key(M::COMMAND, Key::Delete) || i.consume_key(M::COMMAND, Key::Backspace) { clear_all = true; }
            if i.consume_key(M::NONE, Key::F1) { self.help = !self.help; }
        });
        if clear_all { self.save.hist.push(&mut self.eng); self.eng.reset(); self.tools.clear_occ(); self.shooter.reset(); self.grabber.reset(); self.save.flash("전부 지웠어요. Ctrl+Z로 되돌릴 수 있어요."); }
        // 숫자 입력 칸에 글자를 칠 때는 단축키를 쓰지 않는다
        if !ctx.egui_wants_keyboard_input() { ctx.input(|i| {
            if i.key_pressed(egui::Key::Space) { self.running = !self.running; }
            if i.key_pressed(egui::Key::P) { self.ptable.toggle(); }
            // F: 누르고 있는 동안 아주 느린 속도로 이어서 진행 (떼면 멈춤)
            if i.key_down(egui::Key::F) && !i.modifiers.command { self.step_once = true; self.running = false; }
            if i.key_pressed(egui::Key::B) { self.dock_open = !self.dock_open; }
            // W: 붙이기 도구, Shift+W: 떼기 도구 (다시 누르면 원래 도구)
            if i.key_pressed(egui::Key::W) {
                let t = Sel::Tool(if i.modifiers.shift { "unweld" } else { "weld" }.into());
                if self.tools.sel == t { self.tools.sel = self.grab_prev.take().unwrap_or(Sel::Mat(self.eng.db.id("STONE"))); }
                else { let prev = std::mem::replace(&mut self.tools.sel, t); if !matches!(&prev, Sel::Tool(n) if n == "weld" || n == "unweld" || n == "grab") { self.grab_prev = Some(prev); } }
            }
            if i.key_pressed(egui::Key::G) {
                let grab = Sel::Tool("grab".into());
                if self.tools.sel == grab { self.tools.sel = self.grab_prev.take().unwrap_or(Sel::Mat(self.eng.db.id("STONE"))); }
                else { self.grab_prev = Some(std::mem::replace(&mut self.tools.sel, grab)); }
            }
            for (k, v) in [(egui::Key::Num1, 1), (egui::Key::Num2, 2), (egui::Key::Num3, 3), (egui::Key::Num4, 4), (egui::Key::Num5, 5), (egui::Key::Num6, 6), (egui::Key::Num7, 7), (egui::Key::Num8, 8), (egui::Key::Num9, 9)] { if i.key_pressed(k) { self.eng.view = v; } }
        }); }
        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
            let fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fs));
        }
        self.tools.keys(&ctx, &mut self.eng);

        self.dock(ui);
        self.help_window(&ctx);
        self.prefs_window(&ctx);

        let cur = |s: &Sel| if let Sel::Mat(m) = s { Some(*m) } else { None };
        match self.ptable.show(&ctx, &self.eng.db, cur(&self.tools.sel), cur(&self.tools.sel_r)) {
            Some(ptable::Pick::Left(t)) => self.tools.sel = Sel::Mat(t),
            Some(ptable::Pick::Right(t)) => self.tools.sel_r = Sel::Mat(t),
            None => {}
        }

        // 시뮬레이션 영역: 여백 없이 남은 자리를 다 쓰고, 그림은 가운데에 (비율 유지)
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(egui::Color32::from_rgb(8, 9, 11))).show(ui, |ui| {
            let avail = ui.available_rect_before_wrap();
            let (gw, gh) = (self.eng.w as f32, self.eng.h as f32);
            let s = (avail.width() / gw).min(avail.height() / gh).max(0.1);
            let fit = egui::Rect::from_center_size(avail.center(), egui::vec2(gw * s, gh * s));
            ui.scope_builder(egui::UiBuilder::new().max_rect(fit), |ui| {
            let running = self.running;
            // 그림판을 누르기 시작하면 되돌리기 기록을 남긴다 (칠하기 전 상태)
            let (press, pos) = ctx.input(|i| (i.pointer.any_pressed(), i.pointer.interact_pos()));
            if self.tools.vec_commit_pending() { self.save.hist.push(&mut self.eng); }
            if press && !self.tools.vec_active() && !self.tools.mag_takes_click(&ctx) && pos.is_some_and(|p| self.tools.cv.rect.contains(p)) && ctx.layer_id_at(pos.unwrap()).is_none_or(|l| l.order == egui::Order::Background) { self.save.hist.push(&mut self.eng); }
            self.hover = self.tools.canvas(ui, &ctx, &mut self.eng, self.tex_id, running);
            // 발사·잡기 도구는 누름·끌기·뗌을 따로 다룬다 (그리기 도구는 이 둘을 건너뜀)
            let cv = self.tools.cv;
            let (pd, sd) = ctx.input(|i| (i.pointer.primary_down(), i.pointer.secondary_down()));
            let held = cv.held;
            let cur_sel = if sd && !pd { self.tools.sel_r.clone() } else { self.tools.sel.clone() };
            let shoot_tool = match &cur_sel { Sel::Tool(t) if shoot::handles(t) => Some(t.clone()), _ => None };
            let at = cv.at;
            self.shooter.shift = ctx.input(|i| i.modifiers.shift);
            if self.shooter.is_down() || (held && shoot_tool.is_some()) {
                self.shooter.pointer(&mut self.eng, at, held, shoot_tool.as_deref().unwrap_or(""));
            } else if let Some(p) = at { if !held { self.shooter.pointer(&mut self.eng, Some(p), false, ""); } }
            let grab_sel = matches!(&cur_sel, Sel::Tool(t) if t == "grab");
            if self.grabber.is_down() || (held && grab_sel) { self.grabber.pointer(&mut self.eng, at, held, running); }
            else { self.grabber.pointer(&mut self.eng, at, false, running); }
            // 쏘면 일시정지 (사용자 요청: 100% 속도로 빠른 탄이 나가는 프레임이 길게 멈춰 튕김). 연사는 손을 뗀 뒤에
            if !self.shooter.is_down() && std::mem::take(&mut self.shooter.fired) && self.running {
                self.running = false;
                self.shooter.msg = Some(("쏘고 일시정지했어요. 속도를 고른 뒤 Space로 재생하세요.".into(), std::time::Instant::now()));
            }
            let ov_tool = if self.shooter.is_down() { shoot_tool.clone() } else { match &self.tools.sel { Sel::Tool(t) => Some(t.clone()), _ => None } };
            self.eng.world.overlay(&ui.painter_at(cv.rect), cv.origin, cv.ppc);
            self.shooter.overlay(&ui.painter_at(cv.rect), cv.origin, cv.ppc, &self.eng, ov_tool.as_deref());
            self.grabber.overlay(&ui.painter_at(cv.rect), cv.origin, cv.ppc, &self.eng, matches!(&self.tools.sel, Sel::Tool(t) if t == "grab"));
            let gm = self.grabber.msg.clone().filter(|(_, t0)| t0.elapsed().as_secs_f32() < 4.0);
            let sm = self.shooter.msg.clone().filter(|(_, t0)| t0.elapsed().as_secs_f32() < 4.0);
            let newer = match (&gm, &sm) { (Some(a), Some(b)) => if a.1 > b.1 { gm.clone() } else { sm.clone() }, (a, b) => a.clone().or(b.clone()) };
            if let Some((m, t0)) = &newer { if t0.elapsed().as_secs_f32() < 4.0 {
                egui::Area::new(egui::Id::new("shootmsg")).fixed_pos(cv.rect.left_bottom() + egui::vec2(8.0, -30.0)).show(&ctx, |ui| { ui.label(egui::RichText::new(m).background_color(egui::Color32::from_black_alpha(200))); });
            } }
            self.scene.overlay(&ctx, cv.rect);
            // 오른쪽 아래 작은 상태 글: 위쪽 띠에서 뺀 시간·입자 수·fps와 일시정지
            {
                let pause = if self.running { String::new() } else { "일시정지 (Space) · ".into() };
                let txt = format!("{pause}t = {} · 입자 {} · 움직임 {} · {:.0} fps", crate::shoot::fmt_time(self.eng.sim_t), self.eng.rb.alive, self.eng.rb.moving, self.fps);
                let col = if self.running { egui::Color32::from_white_alpha(110) } else { egui::Color32::from_rgb(255, 200, 90) };
                ui.painter_at(cv.rect).text(cv.rect.right_bottom() + egui::vec2(-8.0, -6.0), egui::Align2::RIGHT_BOTTOM, txt, egui::FontId::monospace(12.0), col);
            }
            if let Some((x, y)) = self.hover {
                // 커서 칸 정보: 입자가 있으면 재질·온도, 어디서나 그 칸의 공기 온도·기압과 방사선. 돋보기가 떠 있으면 그 아래에
                let e = &self.eng;
                let mut s = match e.particle_at(x, y) {
                    Some(p) => {
                        let q = e.rb.data[p * 8 + 1];
                        let m = &e.db.mats[q[0] as usize];
                        // 웹판처럼 내구는 처음 대비 %로 (고체만, 부술 수 없는 재질은 빼고)
                        let dur = if m.kind == mats::K_SOLID && m.hp < 1e5 { format!(" · 내구 {:.0}%", (q[2] / m.hp.max(1e-3) * 100.0).max(0.0)) } else { String::new() };
                        format!("{} · {:.0}°C{}", e.db.state_name(q[0] as usize, q[3]), q[1], dur)
                    }
                    None => String::new(),
                };
                let air = e.air_at(x, y);
                // 기압 눈금: 공기 격자 1 = 5 kPa (게이지압). 재질 '압력 파손' 문턱이 실제 파손 압력과 맞도록 골랐다
                // (유리 1.17 → 5.8 kPa, 나무 15, 돌 25, 콘크리트 33 kPa)
                const ATM_KPA: f32 = 101.325; const AIR_P_KPA: f32 = 5.0;
                let kpa = (ATM_KPA + air.p * AIR_P_KPA).max(0.0);
                let dp = kpa - ATM_KPA;
                if !s.is_empty() { s += " · "; }
                s += &format!("공기 {:.0}°C · 기압 {:.1} kPa ({:.2} atm{})", air.temp_c, kpa, kpa / ATM_KPA, if dp.abs() >= 0.05 { format!(", {:+.1}", dp) } else { String::new() });
                s += &format!(" · ({:.0}, {:.0})", x.floor(), y.floor());
                // 방사선·중성자 세기 (웹판과 같은 눈금)
                let n = e.nuc_at(x, y);
                if n[0] > 0.01 || n[1] + n[3] > 0.01 { s += &format!(" · 방사선 {:.0} · 중성자 {:.0}", n[0] * 100.0, (n[1] + n[3]) * 100.0); }
                let at = match self.tools.mag_rect { Some(r) => r.left_bottom() + egui::vec2(-2.0, 10.0), None => self.tools.cv.rect.left_top() + egui::vec2(8.0, 8.0) };
                egui::Area::new(egui::Id::new("hover")).order(egui::Order::Foreground).fixed_pos(at).interactable(false).show(&ctx, |ui| {
                    egui::Frame::new().fill(egui::Color32::from_black_alpha(200)).corner_radius(4.0).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(s).color(egui::Color32::WHITE).size(15.0)).extend());
                    });
                });
            }
            });
        });

        self.save.window(&ctx);
        // 불러오기·재시작 뒤에는 일시정지로 시작 (사용자 요청)
        if let Some(p) = self.save.vec_in.take() { self.tools.open_path(&ctx, &p); }
        if self.save.apply(&mut self.eng) { self.tools.clear_occ(); self.tools.rebuild_occ(&self.eng); self.shooter.reset(); self.grabber.reset(); self.running = false; }
        // 저장 창에서 고른 기본 장면, 또는 기본 장면으로 리셋(Ctrl+R)
        if let Some(k) = self.save.scene_req.take() {
            self.save.hist.push(&mut self.eng);
            if let Some((l, r)) = self.scene.load(&mut self.eng, k) {
                self.tools.clear_occ(); self.shooter.reset(); self.grabber.reset(); self.running = false;
                let conv = |p: scenes::Pick| match p { scenes::Pick::Mat(m) => Sel::Mat(m), scenes::Pick::Tool(t) => Sel::Tool(t.to_string()) };
                if let Some(l) = l { self.tools.sel = conv(l); }
                if let Some(r) = r { self.tools.sel_r = conv(r); }
            }
        }


        if std::mem::take(&mut self.save.start_req) {
            self.save.hist.push(&mut self.eng);
            self.eng.reset(); demo(&mut self.eng);
            self.tools.clear_occ(); self.shooter.reset(); self.running = false;
            self.save.flash("처음 화면으로 다시 시작했어요(일시정지). Space로 재생 · Ctrl+Z로 되돌리기.");
        }

        // 속도(0.1~100%): 느리면 세부 단계의 시간 간격을 줄여 더 촘촘히. F를 누르고 있으면 F 속도로 매 프레임 이어서
        let once = std::mem::take(&mut self.step_once);
        self.save.time.fine = self.eng.fine_split(snapshot::DT_MIN);
        let (n, dt) = if once { self.save.time.step_frame(self.eng.sub_steps) } else { self.save.time.steps(self.eng.sub_steps, self.running) };
        self.save.time.run(&mut self.eng, n, dt);
        self.eng.draw(self.start.elapsed().as_secs_f32());
        self.read_every += 1;
        if self.eng.read_poll() { self.tools.rebuild_occ(&self.eng); self.shooter.after_read(&mut self.eng); }
        if self.read_every % 4 == 0 { self.eng.read_start(); }
        // 이번 프레임에 장치가 끊겼으면 egui가 그리기 전에(그리다 panic) 복구 파일을 쓰고 다시 켠다
        self.gpu_lost_check();
        // GPU 메모리를 몇 초에 한 번 재 둔다 (끊길 때 crash 파일에 같이 남김). MEM_DBG=1이면 터미널에도
        if self.read_every % 240 == 1 { if let Some((a, r)) = gpu_guard::sample_mem(&self.eng.device) { if std::env::var("MEM_DBG").is_ok() { eprintln!("GPU 메모리 할당 {a:.0} MB / 예약 {r:.0} MB"); } } }
        // 시험: SIM_LOST=n 이면 n번째 화면 프레임에 장치를 일부러 없애 끊김 → 복구 → 다시 켜기 흐름을 본다
        if std::env::var("SIM_LOST").ok().and_then(|v| v.parse::<u32>().ok()) == Some(self.read_every) && std::env::var("SHARDLAB_RELAUNCH_N").is_err() { eprintln!("SIM_LOST: 장치 없앰"); self.eng.device.destroy(); gpu_guard::mark_lost(); self.gpu_lost_check(); }
        ctx.request_repaint();
    }
}

impl App {
    /// 그래픽 장치가 끊겼으면: 마지막으로 읽어 둔 입자 상태를 복구 파일로 쓰고, 게임을 새로 띄운 뒤 이 프로세스는 끝낸다
    fn gpu_lost_check(&mut self) {
        if !gpu_guard::lost() { return; }
        let path = snapshot::save_dir().join(format!("그래픽카드-끊김-복구.{}", snapshot::EXT));
        let ok = self.eng.rb.n > 0 && std::fs::write(&path, snapshot::encode_cpu(&self.eng, self.save.time.speed)).is_ok();
        if ok { gpu_guard::set_recover_file(path.clone()); }
        gpu_guard::log(&format!("복구: 입자 {}개(프레임 {} 읽기)를 {}에 {} → 게임 다시 켜기", self.eng.rb.alive, self.eng.rb.frame, path.display(), if ok { "저장" } else { "저장 못 함" }));
        gpu_guard::relaunch(ok.then_some(path));
        std::process::exit(3);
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
thread_local! { static SHOT0: std::cell::RefCell<Vec<[f32; 2]>> = Default::default(); }
fn probe_scene(e: &mut Engine, sc: &str) {
    let (w, h) = (e.w as i32, e.h as i32);
    let wall = e.db.id("WALL"); let water = e.db.id("WATER"); let oil = e.db.id("OIL");
    let bare = sc == "drop" || sc == "demo" || sc.starts_with("s:");
    if !bare { for x in 0..w { for y in h - 4..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } } }
    if !bare { for y in h - 80..h - 4 { for x in [100, 101, 220, 221] { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } } }
    if sc == "dam" {
        for x in 102..130 { for y in h - 64..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, water, SpawnOpt::default()); } }
        for x in 130..150 { for y in h - 30..h - 20 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, oil, SpawnOpt::default()); } }
    } else if sc == "rest" {
        // 바닥 위에 놓인 강체 덩어리들이 멈추는지 (잠자기): 3×1 돌, 8×3 돌, 12×2 나무, 2×6 나무 기둥
        let (stone, wood) = (e.db.id("STONE"), e.db.id("WOOD"));
        for (x0, w0, h0, m) in [(150, 3, 1, stone), (170, 8, 3, stone), (200, 12, 2, wood), (230, 2, 6, wood)] {
            let g = e.new_group();
            for x in 0..w0 { for y in 0..h0 { e.spawn(x0 as f32 + x as f32 + 0.5, (h - 5 - h0 + y) as f32 + 0.5, m, SpawnOpt { group: g, ..Default::default() }); } }
        }
        if std::env::var("PROBE_STACK").is_ok() {
            // 사격장처럼 쌓은 나무 상자 셋과 그 위 돌 (아래 두 개, 가운데 하나, 맨 위 돌)
            let fy = h - 5; // 바닥 윗면 아래 칸
            for (x0, y0, x1, y1, m) in [(262, fy - 13, 275, fy, wood), (277, fy - 13, 290, fy, wood), (269, fy - 27, 282, fy - 14, wood), (272, fy - 37, 279, fy - 28, stone)] {
                let g = e.new_group();
                for x in x0..=x1 { for y in y0..=y1 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, m, SpawnOpt { group: g, ..Default::default() }); } }
            }
        }
    } else if sc == "pin" {
        // 핀 박고 그린 고체(붓처럼 한 덩어리 번호, F_PIN)를 30프레임 뒤 핀 뽑기 도구로 푼다: 한 덩어리로 떨어져야 함 (PROBE_MAT, 기본 돌)
        let m = e.db.id(&std::env::var("PROBE_MAT").unwrap_or("STONE".into()));
        let g = e.new_group();
        let fresh = std::env::var("PROBE_NOPINDRAW").is_err();
        let y0: i32 = std::env::var("PROBE_Y0").ok().and_then(|v| v.parse().ok()).unwrap_or(80); let strips: i32 = std::env::var("PROBE_STRIPS").ok().and_then(|v| v.parse().ok()).unwrap_or(1); let gs: Vec<f32> = (0..strips).map(|k| if k == 0 { g } else { e.new_group() }).collect(); let pg = std::env::var("PROBE_NOGROUP").is_err(); for x in 140..170 { let g = if pg { gs[((x - 140) * strips / 30) as usize] } else { 0.0 }; for y in y0..y0 + 15 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, m, SpawnOpt { group: g, flags: if fresh { engine::F_PIN } else { 0 }, ..Default::default() }); } }
        // 일시정지 중에 그리고(도구가 멈춘 채 한 단계씩 먹는 동안) 재생: 결합이 맺혀야 함
        if std::env::var("PROBE_PAUSEDRAW").is_ok() { e.op.tool = 1; e.op.tp = [400.0, 20.0]; e.op.tr = 2.0; for _ in 0..3 { e.frame(false, true); } e.op.tool = 0; }
    } else if sc == "hang" {
        // 닻 시험: 판(PROBE_MAT, 기본 나무) 40×4를 왼쪽 2줄(닻 8개)만 고정해 매달고, 20프레임 뒤 강철 덩어리(PROBE_SLUG 칸, 기본 4)를 판 끝에 PROBE_V m/s로 떨어뜨린다.
        // 닻이 버티면 판이 그대로, 넘으면 닻이 뽑혀 판이 떨어진다 (PROBE_HANGPIN=0이면 핀 없이)
        let m = e.db.id(&std::env::var("PROBE_MAT").unwrap_or("WOOD".into()));
        let g = e.new_group(); let npin: i32 = std::env::var("PROBE_HANGPIN").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
        for x in 140..180 { for y in 100..104 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, m, SpawnOpt { group: g, flags: if x < 140 + npin { engine::F_PIN } else { 0 }, ..Default::default() }); } }
    } else if sc == "wallshot" {
        // 빠른 낱알·녹은 물질·증기를 고정 벽(WALL 4칸)에 쏜다: 벽 뒤로 넘어간 수를 센다 (0이어야 함)
        let wall = e.db.id("WALL"); let steel = e.db.id("STEEL"); let molten = e.db.id("MOLTEN"); let vapor = e.db.id("VAPOR");
        let v: f32 = std::env::var("PROBE_V").ok().and_then(|v| v.parse().ok()).unwrap_or(57.0);
        if std::env::var("ARMOR_OFF").is_ok() { e.armor.k.on = false; }
        for x in 300..304 { for y in 20..(h as i32 - 4) { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
        for k in 0..300 { let (t, aux, fl) = match k % 3 { 0 => (steel, None, engine::F_BROKEN), 1 => (molten, Some(steel as f32), 0), _ => (vapor, Some(steel as f32), 0) };
            let (x, y) = (100.0 + (k % 20) as f32 * 2.0 + 0.5, 60.0 + (k / 20) as f32 * 3.0 + 0.5);
            e.spawn(x, y, t, SpawnOpt { vx: v, vy: 0.0, temp: Some(if t == steel { 300.0 } else { 2000.0 }), aux, flags: fl, ..Default::default() }); }
        for f in 0..20 { e.frame(true, false); e.read_sync();
            let mut by = [0; 3]; let mut tot = [0; 3];
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let m = q[0] as usize; let k = if m == steel { 0 } else if m == molten { 1 } else if m == vapor { 2 } else { continue }; tot[k] += 1; if e.rb.data[s * 8][0] > 304.0 { by[k] += 1; } }
            println!("f{f} 벽 뒤: 조각 {}/{} 녹은 {}/{} 증기 {}/{} split={} ts={:.2}", by[0], tot[0], by[1], tot[1], by[2], tot[2], e.split, e.time_scale); }
        return;
    } else if sc == "rod" {
        let steel = e.db.id(&std::env::var("PROBE_A").unwrap_or("STEEL".into())); let wood = e.db.id(&std::env::var("PROBE_B").unwrap_or("WOOD".into())); let g = e.new_group();
        let flip = std::env::var("PROBE_FLIP").is_ok();
        for x in 0..30 { for y in 0..3 { let heavy = if flip { x < 6 } else { x >= 24 }; e.spawn(100.0 + x as f32 + 0.5, 60.0 + y as f32 + 0.5, if heavy { steel } else { wood }, SpawnOpt { group: g, flags: engine::F_PIN, ..Default::default() }); } }
        e.frame(true, false);
        e.launch = Some(engine::Launch { kind: 1, rect: [0.0; 4], group: g, new_group: 0.0, vel: [0.3, 0.0] });
        for k in 0..30 { for (kk, v) in std::env::var("PROBE_SET").unwrap_or_default().split(',').filter_map(|s| s.split_once('=')) { let v: f32 = v.parse().unwrap(); match kk { "velk" => e.phys.velk = v, "sleep" => e.phys.sleep = v, _ => {} } } if std::env::var("PROBE_NORIGID").is_ok() { e.rigid = false; } e.frame(true, false); e.read_sync();
            let (mut mx, mut mvx, mut mm, mut ys) = (0.0f32, 0.0f32, 0.0f32, (1e9f32, -1e9f32));
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let qm = q[0] as usize; if qm != steel && qm != wood { continue; } let m = e.db.table_mass(qm); let p = e.rb.data[s * 8]; mx += m * p[0]; mvx += m * p[2]; mm += m; ys.0 = ys.0.min(p[1]); ys.1 = ys.1.max(p[1]); }
            println!("{k}: x{:.1} vx{:.4} y {:.1}..{:.1}", mx / mm, mvx / mm, ys.0, ys.1); }
        return;
    } else if sc == "vine" {
        for x in 102..220 { for y in h - 40..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, water, SpawnOpt::default()); } }
        let vine = e.db.id("VINE"); let g = e.new_group();
        for x in 150..170 { for y in h - 60..h - 30 { if y >= h - 40 { continue; } e.spawn(x as f32 + 0.5, y as f32 + 0.5, vine, SpawnOpt { group: g, ..Default::default() }); } }
    } else if sc == "tesla" {
        // 테슬라 코일 불꽃: 코일 기둥(x 120..124, 높이 30칸) 오른쪽 PROBE_GAP칸(기본 40) 떨어진 곳에 강철 기둥. 불꽃 수·닿은 수·평균 길이·도달 거리를 찍는다
        let tesla = e.db.id("TESLA"); let steel = e.db.id("STEEL");
        let gap = std::env::var("PROBE_GAP").ok().and_then(|v| v.parse::<i32>().ok()).unwrap_or(40);
        for x in 120..124 { for y in h - 34..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, tesla, SpawnOpt::default()); } }
        if gap > 0 { let tx = 124 + gap; for x in tx..tx + 4 { for y in h - 34..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, steel, SpawnOpt { flags: 1, ..Default::default() }); } } }
        let nf: usize = std::env::var("PROBE_N").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
        for k in 0..nf { e.frame(true, false); if k % 4 == 0 { e.read_sync(); } }
        e.read_sync();
        let (mut tmax, mut pl) = (f32::MIN, 0); let plasma = e.db.id("PLASMA");
        for q in 0..e.rb.n { let m = e.rb.data[q * 8 + 1][0] as usize; if m == steel { tmax = tmax.max(e.rb.data[q * 8 + 1][1]); } if m == plasma { pl += 1; } }
        println!("테슬라: 불꽃 {} · 물체에 닿음 {} · 닿은 불꽃 평균 길이 {:.1}칸 · 도달 거리 {:.1}칸 · 강철 최고 {:.0}°C · 플라스마 {pl}", e.fx.arcs, e.fx.arc_hits, e.fx.arc_len_sum / e.fx.arc_hits.max(1) as f64, e.fx.arc_reach, tmax);
        return;
    } else if sc == "drop" {
        let conc = e.db.id(&std::env::var("PROBE_MAT").unwrap_or("CONCRETE".into())); let g = e.new_group();
        for dy in -7i32..=7 { for dx in -7i32..=7 { if dx * dx + dy * dy > 49 { continue; } e.spawn(240.5 + dx as f32, 60.5 + dy as f32, conc, SpawnOpt { group: g, ..Default::default() }); } }
    } else if sc == "utube" {
        // U자관 수면 평형: 그릇(벽 100·220) 가운데 칸막이(x 159..161, 바닥 위 PROBE_GAP(12)칸은 뚫림)로 나누고 왼쪽에만 물을 채운다.
        // 프레임마다 왼쪽·오른쪽 물 높이(물 입자 수 ÷ 폭, 칸)를 찍는다. 실제는 양쪽 수면이 같아진다
        let gap = std::env::var("PROBE_GAP").ok().and_then(|v| v.parse::<i32>().ok()).unwrap_or(12);
        let liq = e.db.id(&std::env::var("PROBE_LIQ").unwrap_or("WATER".into()));
        for y in h - 80..h - 4 - gap { for x in 159..162 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
        let top = std::env::var("PROBE_FILL").ok().and_then(|v| v.parse::<i32>().ok()).unwrap_or(50);
        for x in 102..159 { for y in h - 4 - top..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, liq, SpawnOpt::default()); } }
        for x in 159..162 { for y in h - 4 - gap..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, liq, SpawnOpt::default()); } }
        let nf: usize = std::env::var("PROBE_N").ok().and_then(|v| v.parse().ok()).unwrap_or(600);
        for k in 0..nf {
            e.frame(true, false);
            if k % 30 == 29 || k == nf - 1 { e.read_sync(); let (mut l, mut r, mut n) = (0usize, 0usize, 0usize); let mut vmax = 0.0f32;
                for q in 0..e.rb.n { let m = e.rb.data[q * 8 + 1][0]; if m < 0.5 || (m as usize != liq && e.db.mats[m as usize].kind != 3) { continue; } let p = e.rb.data[q * 8]; n += 1;
                    if p[1] < (h - 4 - gap) as f32 { if p[0] < 159.0 { l += 1; } else if p[0] >= 162.0 { r += 1; } }
                    vmax = vmax.max((p[2] * p[2] + p[3] * p[3]).sqrt()); }
                // 실제 수면: 열마다 가장 위 액체 입자 y의 가운데 값 (바닥 h-4에서 잰 높이)
                let mut cols = vec![f32::MAX; 240];
                for q in 0..e.rb.n { let m = e.rb.data[q * 8 + 1][0]; if m < 0.5 || (m as usize != liq && e.db.mats[m as usize].kind != 3) { continue; } let p = e.rb.data[q * 8]; let c = p[0].floor() as usize; if c < 240 { cols[c] = cols[c].min(p[1]); } }
                let med = |a: usize, b: usize| { let mut v: Vec<f32> = cols[a..b].iter().cloned().filter(|y| *y < f32::MAX).collect(); v.sort_by(|x, y| x.partial_cmp(y).unwrap()); if v.is_empty() { 0.0 } else { (h - 4) as f32 - v[v.len() / 2] } };
                if k == nf - 1 && std::env::var("PROBE_MAP").is_ok() { let mut g = vec![vec![b' '; 130]; 45]; for q in 0..e.rb.n { let m = e.rb.data[q * 8 + 1][0]; if m < 0.5 { continue; } let p = e.rb.data[q * 8]; let (cx, cy) = (p[0] as i32 - 96, p[1] as i32 - (h - 44)); if cx >= 0 && cx < 130 && cy >= 0 && cy < 45 { let c = &mut g[cy as usize][cx as usize]; let ch = if m as usize == liq { b'~' } else { b'#' }; if *c == b' ' || ch == b'#' { *c = ch; } else if *c == b'~' { *c = b'o'; } } } for row in g { println!("|{}", String::from_utf8_lossy(&row)); } }
                println!("{k}: 표면 왼쪽 {:.1}칸 · 오른쪽 {:.1}칸 · 차이 {:.1}칸 · 움직임 {}", med(105, 156), med(165, 217), med(105, 156) - med(165, 217), e.rb.moving);
                // 칸막이 아래 틈 위 높이 = gap + (입자 수 / 폭)
                println!("{k}: 왼쪽 수면 {:.1}칸 · 오른쪽 수면 {:.1}칸 · 차이 {:.1}칸 · 액체 {n} · 최고 속도 {:.3}", gap as f32 + l as f32 / 57.0, gap as f32 + r as f32 / 58.0, (l as f32 / 57.0) - (r as f32 / 58.0), vmax); }
        }
        return;
    } else if sc == "pour" {
        for x in 102..220 { for y in h - 40..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, water, SpawnOpt::default()); } }
        let sand = e.db.id("SAND");
        let n: usize = std::env::var("PROBE_N").ok().and_then(|v| v.parse().ok()).unwrap_or(200);
        for k in 0..n {
            if k < 60 { for dx in -3i32..=3 { for dy in -3i32..=3 { if dx * dx + dy * dy > 9 { continue; } e.spawn(160.5 + dx as f32 + (k % 7) as f32 * 3.0, 100.5 + dy as f32, sand, SpawnOpt::default()); } } }
            capture::tick(e, k);
            e.frame(true, false);
            if k % 20 == 19 { e.read_sync(); let (mut up, mut hi, mut vmax) = (0, 0, 0.0f32);
                for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let m = q[0] as usize; if m != sand && m != water { continue; } let p = e.rb.data[s * 8]; let sp = (p[2] * p[2] + p[3] * p[3]).sqrt(); vmax = vmax.max(sp); if p[3] < -0.05 { up += 1; } if m == water && p[1] < (h - 60) as f32 { hi += 1; } }
                println!("{k}: 위로 빠른 {up} · 물 위로 튄 물 {hi} · 최대 속도 {vmax:.3}"); }
        }
        return;
    } else if sc == "demo" {
        demo(e);
    } else if let Some(key) = sc.strip_prefix("s:") {
        match scenes::build(&e.db, key) { Some(s) => { scenes::commit(e, &s); } None => println!("장면 없음: {key}") }
    } else if sc == "creep" {
        // 잠들기 문턱(DEPS) 시험: 느리게 움직이는 것들이 잠들어 얼지 않는지. 비탈 위 돌 덩어리, 살짝 기운 나무 기둥, 가파른 모래 더미, 물 붓기
        let (stone, wood, sand) = (e.db.id("STONE"), e.db.id("WOOD"), e.db.id("SAND"));
        let sl: f32 = std::env::var("PROBE_SLOPE").ok().and_then(|v| v.parse().ok()).unwrap_or(4.0);
        for x in 240..400 { let top = h - 5 - ((400 - x) as f32 / sl) as i32; for y in top..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
        let g = e.new_group(); let bx = 250;
        for x in bx..bx + 8 { let top = h - 5 - ((400 - x) as f32 / sl) as i32; for y in 1..=4 { e.spawn(x as f32 + 0.5, (top - y) as f32 + 0.5, stone, SpawnOpt { group: g, ..Default::default() }); } }
        let gp = e.new_group(); let lean: f32 = std::env::var("PROBE_LEAN").ok().and_then(|v| v.parse().ok()).unwrap_or(0.08);
        for y in 0..30 { for x in 0..2 { e.spawn(120.5 + x as f32 + y as f32 * lean, (h - 5 - y) as f32 + 0.5, wood, SpawnOpt { group: gp, ..Default::default() }); } }
        for y in 0..24 { for x in (170 - (24 - y))..(170 + (24 - y)) { e.spawn(x as f32 + 0.5, (h - 5 - y) as f32 + 0.5, sand, SpawnOpt::default()); } }
        for x in 30..60 { for y in h - 60..h - 30 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, water, SpawnOpt::default()); } }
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
        capture::tick(e, k);
        // PROBE_SHOT=프레임: 그 프레임에 왼쪽에서 텅스텐 막대(1,500 m/s)를 쏘고, 20프레임 뒤 1칸 넘게 움직인 표적 입자 수를 센다 (잠든 장면이 깨어나는지)
        if let Some(f) = std::env::var("PROBE_SHOT").ok().and_then(|v| v.parse::<usize>().ok()) {
            if k == f { e.read_sync(); SHOT0.with(|s0| { *s0.borrow_mut() = (0..e.rb.n).map(|s| [e.rb.data[s * 8][0], e.rb.data[s * 8][1]]).collect(); });
                let w = e.db.id("TUNG"); let g = e.new_group(); let v = engine::ms_to_cells(1500.0, e.db.sub as u32); let y0: f32 = std::env::var("PROBE_SHOT_Y").ok().and_then(|v| v.parse().ok()).unwrap_or(e.h as f32 * 0.5);
                for x in 0..12 { for y in 0..2 { e.spawn(20.5 + x as f32, y0 + y as f32, w, SpawnOpt { vx: v, group: g, ..Default::default() }); } } }
            if k == f + 20 { e.read_sync(); let wt = e.db.id("TUNG") as f32; let moved = SHOT0.with(|s0| { let s0 = s0.borrow(); (0..s0.len().min(e.rb.n)).filter(|&s| { let q = e.rb.data[s * 8 + 1]; q[0] > 0.5 && (q[0] - wt).abs() > 0.5 && { let p = e.rb.data[s * 8]; (p[0] - s0[s][0]).hypot(p[1] - s0[s][1]) > 1.0 } }).count() });
                println!("발사 20프레임 뒤 1칸 넘게 움직인 표적 입자 {moved}"); }
        }
        // PROBE_BOMB=프레임: 사용자 영상(12-12) 재현. 왼쪽에서 복합 탄(뇌관 앞 1줄 + 파편 폭약 + 강철 뒤)을 PROBE_BOMB_MS(350) m/s로 몸통 높이(PROBE_BOMB_Y 150)에 쏜다.
        // 뒤로 프레임마다 인체 조직 입자의 질량 가중 평균 속도·최고 속도·운동 에너지와 탄 쪽 운동량을 찍는다
        // PROBE_BOX=t (PROBE_BOMB와 같이): 사용자 신고(12-16) '인체 조각이 전차 장갑을 뚫고 나옴' 재현. 첫 프레임에 인체(와 쏘는 자리 PROBE_BOMB_X)를 둘러싼
        // 두께 t칸 강철 상자(한 덩어리, 고정 없음, 바닥은 세상 바닥)를 그리고, 폭발 뒤 3프레임마다 상자 밖(벽 바깥 면 너머)으로 나간 입자를 재질별로 센다
        if let Some(bt) = std::env::var("PROBE_BOX").ok().and_then(|v| v.parse::<i32>().ok()) {
            if k == 1 { e.read_sync(); let (mut x0, mut x1, mut y0) = (1e9f32, -1e9f32, 1e9f32);
                for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let mi = q[0] as usize; if !e.db.mats[mi].name.is_empty() && ["SKIN","BONE","BRAIN","MUSCLE","FAT","ORGAN"].iter().any(|kk| e.db.ids.get(*kk) == Some(&mi)) { let p = e.rb.data[s * 8]; x0 = x0.min(p[0]); x1 = x1.max(p[0]); y0 = y0.min(p[1]); } }
                let bx: f32 = std::env::var("PROBE_BOMB_X").ok().and_then(|v| v.parse().ok()).unwrap_or(250.0); x0 = x0.min(bx);
                let (l, r, t, b) = (x0 as i32 - 6 - bt, x1 as i32 + 8, y0 as i32 - 10 - bt, e.h as i32 - 5);
                let st = e.db.id("STEEL"); let g = e.new_group();
                for y in t..=b { for x in l..=r { if x < l + bt || x > r - bt || y < t + bt { e.spawn(x as f32 + 0.5, y as f32 + 0.5, st, engine::SpawnOpt { group: g, flags: if std::env::var("PROBE_BOX_PIN").is_ok() { engine::F_PIN } else { 0 }, ..Default::default() }); } } }
                BOX.with(|c| *c.borrow_mut() = (l, r, t, b, bt)); println!("상자: x {l}..{r} y {t}..{b} 두께 {bt} 덩어리 {g}"); }
            // PROBE_BOX_SHOT=재질: 3프레임에 오른쪽 벽 안쪽 위쪽에서 그 재질 낱개 입자를 5·12·50·200 m/s로 오른쪽 벽에 쏜다 (폭발 없이 한 입자 시험)
            if k == 3 { if let Ok(m) = std::env::var("PROBE_BOX_SHOT") { let (_l, r, t, _b, _bt) = BOX.with(|c| *c.borrow()); let mi = e.db.id(&m);
                for (row, ms) in [5.0f32, 12.0, 50.0, 200.0].iter().enumerate() { let v = engine::ms_to_cells(*ms, e.db.sub as u32);
                    let sg = if std::env::var("PROBE_BOX_SHOTG").is_ok() { e.new_group() } else { 0.0 }; let sf = std::env::var("PROBE_BOX_SHOTF").ok().and_then(|x| x.parse::<i32>().ok()).unwrap_or(0); let id = e.spawn(r as f32 - 12.5, t as f32 + 6.5 + row as f32 * 4.0, mi, engine::SpawnOpt { vx: v, group: sg, flags: sf, ..Default::default() }); println!("한 입자 {m} {ms} m/s id {:?}", id); } } }
            if k == 3 { if let Some(d) = std::env::var("PROBE_BOX_DT").ok().and_then(|v| v.parse::<f32>().ok()) { e.dt = d; } }
            if k >= 4 && (k % 2 == 0 || std::env::var("PROBE_BOX_DT").is_ok()) && k <= 60 && std::env::var("PROBE_BOX_SHOT").is_ok() { let (_l, r, t, _b, _bt) = BOX.with(|c| *c.borrow()); e.read_sync(); let mi = e.db.id(&std::env::var("PROBE_BOX_SHOT").unwrap());
                let mut line = String::new(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize != mi { continue; } let sfl = std::env::var("PROBE_BOX_SHOTF").ok().and_then(|x| x.parse::<i32>().ok()).unwrap_or(0); if sfl != 0 && (e.rb.data[s * 8 + 2][1] as i32 & sfl) == 0 { continue; } let p = e.rb.data[s * 8]; if p[1] < t as f32 + 22.0 { line += &format!(" ({:.2},{:.1} v{:.2} fl{:x} T{:.0} hp{:.1})", p[0] - r as f32, p[1], p[2], e.rb.data[s * 8 + 2][1] as i32, q[1], q[2]); } }
                println!("한 입자 f{k} (x는 오른쪽 벽 기준):{line}"); }
            if k >= 5 && k <= 12 && std::env::var("PROBE_BOX_TR").is_ok() { let (l, r, t, _b, _bt) = BOX.with(|c| *c.borrow()); e.read_sync(); let st = e.db.id("STEEL");
                let cur: Vec<[f32; 4]> = (0..e.rb.n).map(|s| e.rb.data[s * 8]).collect();
                BOXP.with(|bp| { let prev = bp.borrow(); let mut shown = 0;
                    for s in 0..e.rb.n.min(prev.len()) { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 || q[0] as usize == st { continue; } let p = cur[s]; let pp = prev[s];
                        let outN = p[0] > r as f32 + 1.5 || p[1] < t as f32 - 0.5 || p[0] < l as f32 - 0.5; let inP = pp[0] <= r as f32 + 1.5 && pp[1] >= t as f32 - 0.5 && pp[0] >= l as f32 - 0.5 && pp[0] > l as f32 + 2.0;
                        if outN && inP && shown < 8 { shown += 1; let rr = e.rb.data[s * 8 + 2]; println!("  넘음 f{k} #{s} {} ({:.1},{:.1})→({:.1},{:.1}) v({:.2},{:.2}) 깃발 {:x} 덩어리 {}", e.db.mats[q[0] as usize].name, pp[0], pp[1], p[0], p[1], p[2], p[3], rr[1] as i32, rr[0]); } } });
                BOXP.with(|bp| *bp.borrow_mut() = cur); }
            if k > 1 && k % 3 == 0 && k <= 120 { let (l, r, t, _b, _bt) = BOX.with(|c| *c.borrow()); e.read_sync(); let mut out: std::collections::BTreeMap<String, usize> = Default::default(); let mut nwall = 0;
                let st = e.db.id("STEEL");
                for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; let mi = q[0] as usize; if mi == st { nwall += 1; if p[0] < l as f32 - 1.5 || p[0] > r as f32 + 2.5 || p[1] < t as f32 - 1.5 { *out.entry("강철(밖)".into()).or_default() += 1; } continue; }
                    if p[0] < l as f32 - 0.5 || p[0] > r as f32 + 1.5 || p[1] < t as f32 - 0.5 { *out.entry(e.db.mats[mi].name.clone()).or_default() += 1; if std::env::var("PROBE_BOX_WHO").ok().and_then(|x| x.parse::<usize>().ok()).map(|w| w == k as usize).unwrap_or(false) && e.db.mats[mi].name == "피" { println!("  밖 피 #{s} ({:.1},{:.1}) v({:.2},{:.2})", p[0], p[1], p[2], p[3]); } } }
                println!("box f{k}: 강철 {nwall} · 상자 밖 {:?}", out); }
        }
        if let Some(f) = std::env::var("PROBE_BOMB").ok().and_then(|v| v.parse::<usize>().ok()) {
            let bms: f32 = std::env::var("PROBE_BOMB_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(350.0);
            if k == f { let (pr, fr, st) = (e.db.id("PRIMER"), e.db.id("FRAG"), e.db.id("STEEL")); let g = e.new_group(); let v = engine::ms_to_cells(bms, e.db.sub as u32);
                let y0: f32 = std::env::var("PROBE_BOMB_Y").ok().and_then(|v| v.parse().ok()).unwrap_or(150.0); let x0: f32 = std::env::var("PROBE_BOMB_X").ok().and_then(|v| v.parse().ok()).unwrap_or(250.0);
                for y in 0..5 { e.spawn(x0 + 8.5, y0 + y as f32 + 0.5, pr, SpawnOpt { vx: v, group: g, ..Default::default() });
                    for x in 2..8 { e.spawn(x0 + x as f32 + 0.5, y0 + y as f32 + 0.5, fr, SpawnOpt { vx: v, group: g, ..Default::default() }); }
                    for x in 0..2 { e.spawn(x0 + x as f32 + 0.5, y0 + y as f32 + 0.5, st, SpawnOpt { vx: v, group: g, ..Default::default() }); } }
                println!("복합 탄 발사: 41입자 {bms} m/s 덩어리 {g}"); }
            if k >= f && (k - f) % 3 == 0 && k <= f + 60 { e.read_sync(); let (mut m, mut px, mut py, mut ke, mut vmax, mut n) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f32, 0);
                for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let mi = q[0] as usize; let base = if e.db.mats[mi].kind >= 3 && q[3] > 0.5 { q[3] as usize } else { mi };
                    if !["SKIN","FAT","BONE","BRAIN","MUSCLE","CART","ORGAN","TENDON","SCLERA","CORNEA","LENS","VITREOUS","ENAMEL","DENTIN","VESSEL","CORD","CSF","MARROW","TONGUE","MUCOSA","LUNG","HAIR","BLOOD"].iter().any(|k| e.db.ids.get(*k) == Some(&base)) { continue; }
                    let p = e.rb.data[s * 8]; let ms = e.db.table_mass(mi) as f64 * 1e-3; let vx = engine::cells_to_ms(p[2], e.db.sub) as f64; let vy = engine::cells_to_ms(p[3], e.db.sub) as f64;
                    m += ms; px += ms * vx; py += ms * vy; ke += 0.5 * ms * (vx * vx + vy * vy); vmax = vmax.max((vx * vx + vy * vy).sqrt() as f32); n += 1; }
                println!("bomb f{}: 조직 {n}개 {:.2} kg · 평균 v ({:+.2},{:+.2}) m/s · 최고 {:.0} m/s · KE {:.0} J", k - f, m, px / m.max(1e-9), py / m.max(1e-9), vmax, ke); }
        }
        let tf = std::time::Instant::now();
        e.frame(true, false);
        if sc == "creep" && k % 100 == 99 { e.read_sync(); let (stone, wood, sand) = (e.db.id("STONE") as f32, e.db.id("WOOD") as f32, e.db.id("SAND") as f32);
            let (mut sx, mut sn, mut wtop, mut wty, mut s0, mut s1, mut sy, mut wa0, mut wa1) = (0f64, 0, 0f32, 1e9f32, 1e9f32, -1e9f32, 1e9f32, 1e9f32, -1e9f32);
            for i in 0..e.rb.n { let q = e.rb.data[i * 8 + 1][0]; let p = e.rb.data[i * 8];
                if q == stone { sx += p[0] as f64; sn += 1; } if q == wood && p[1] < wty { wty = p[1]; wtop = p[0]; }
                if q == sand { s0 = s0.min(p[0]); s1 = s1.max(p[0]); sy = sy.min(p[1]); } if (q - e.db.id("WATER") as f32).abs() < 0.1 { wa0 = wa0.min(p[0]); wa1 = wa1.max(p[0]); } }
            println!("creep f{k}: 비탈 돌 x {:.3} · 기둥 꼭대기 ({wtop:.2}, {wty:.2}) · 모래 폭 {s0:.1}..{s1:.1} 꼭대기 {sy:.2} · 물 폭 {wa0:.1}..{wa1:.1} · 깨어 있음 {}", sx / sn.max(1) as f64, e.awake_count()); }
        if let Some(p) = e.prof.as_mut() { p.frames += 1; if k % 50 == 49 { println!("{k}: {}", p.report()); } }
        if let Some(ti) = std::env::var("PROBE_TRACE").ok().and_then(|v| v.parse::<usize>().ok()) { if (25..34).contains(&k) { e.read_sync(); let d = &e.rb.data[ti * 8..ti * 8 + 8]; println!("추적 f{k}: P{:?} Q{:?} R{:?} S{:?}", d[0], d[1], d[2], d[7]);
            if k == 25 || k == 29 { let mut cols: std::collections::BTreeMap<i32, String> = Default::default(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; if (p[0] - 334.0).abs() < 0.5 && p[1] > 160.0 && p[1] < 210.0 { cols.entry(p[1] as i32).or_default().push_str(&format!("{}({}) ", e.db.mats[q[0] as usize].name, e.rb.data[s * 8 + 2][1])); } } println!("  열 334: {:?}", cols); } } }
        if std::env::var("PROBE_FAST").is_ok() { e.read_sync(); let mut best = (0.0f32, 0usize);
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; let v = p[2].hypot(p[3]); if v > best.0 { best = (v, s); } }
            if best.0 > 0.45 { let s = best.1; let (p, q, r) = (e.rb.data[s * 8], e.rb.data[s * 8 + 1], e.rb.data[s * 8 + 2]);
                println!("빠름 f{k}: #{s} {} v {:.2} ({:.2},{:.2}) at ({:.1},{:.1}) T {:.0} aux {:.1} grp {} fl {} split {}", e.db.mats[q[0] as usize].name, best.0, p[2], p[3], p[0], p[1], q[1], q[3], r[0], r[1], e.split); } }
        if std::env::var("PROBE_PERF").is_ok() { e.read_sync(); let ms = tf.elapsed().as_secs_f32() * 1000.0;
            if k % 10 == 0 { let mut top: std::collections::BTreeMap<String, f32> = Default::default();
                for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; let v = (p[2] * p[2] + p[3] * p[3]).sqrt(); let a = top.entry(e.db.mats[q[0] as usize].name.clone()).or_insert(0.0); *a = a.max(v); }
                let mut tv: Vec<_> = top.into_iter().collect(); tv.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
                let zz = e.awake_count();
                if std::env::var("PROBE_AWAKE").is_ok() { let l = e.awake_list(); let mut c: std::collections::BTreeMap<String, (usize, f32, f32)> = Default::default();
                    for &s in &l { let s = s as usize; let q = e.rb.data[s * 8 + 1]; let p = e.rb.data[s * 8]; let r = e.rb.data[s * 8 + 2]; let a = c.entry(format!("{}{}", e.db.mats[q[0] as usize].name, if (r[1] as i32) & 1 != 0 { "(고정)" } else { "" })).or_insert((0, 0.0, 0.0)); a.0 += 1; a.1 = a.1.max((q[1] - e.db.amb).abs()); a.2 = a.2.max((p[2] * p[2] + p[3] * p[3]).sqrt()); }
                    if std::env::var("PROBE_QQ").is_ok() { let qq = e.quiet_counts(); let mut h: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
                        for &s in &l { let s = s as usize; let q = e.rb.data[s * 8 + 1]; let a = h.entry(e.db.mats[q[0] as usize].name.clone()).or_insert((0, 0)); if qq[s] < 16 { a.0 += 1; } else { a.1 += 1; } }
                        println!("  (q<16, q>=16): {:?}", h); }
                    if let Ok(mn) = std::env::var("PROBE_QM") { let mi = e.db.id(&mn) as f32; let mut c = 0; let qq = e.quiet_counts(); for &s in &l { let s = s as usize; if (e.rb.data[s * 8 + 1][0] - mi).abs() < 0.5 && c < 3 { c += 1; println!("    #{s} P{:?} Q{:?} R{:?} S{:?} q {}", e.rb.data[s * 8], e.rb.data[s * 8 + 1], e.rb.data[s * 8 + 2], e.rb.data[s * 8 + 7], qq[s]); } } }
                    println!("  깨어 있음: {}", c.iter().map(|(k, v)| format!("{k} {}개 |ΔT|{:.1} v{:.4}", v.0, v.1, v.2)).collect::<Vec<_>>().join(", ")); } println!("perf {k}: {ms:.0}ms split={} vfast={:.2} ts={:.2} n={} 깨어 있음 {}{} | {}", e.split, e.vfast, e.time_scale, e.rb.alive, zz, if e.idle { " (모두 잠듦: 건너뜀)" } else { "" }, tv.iter().take(4).map(|(n, v)| format!("{n} {v:.2}")).collect::<Vec<_>>().join(", ")); } }
        if k % 25 == 24 && std::env::var("PROBE_MEAN").is_ok() { e.read_sync(); let mut acc: std::collections::BTreeMap<String, (f32, f32, i32)> = Default::default();
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; let a = acc.entry(e.db.mats[q[0] as usize].name.clone()).or_insert((0.0, -1e9, 0)); a.0 += p[1]; a.1 = a.1.max(q[1]); a.2 += 1; }
            println!("{k}: {}", acc.iter().map(|(n, a)| format!("{n} y{:.1} Tmax{:.0}", a.0 / a.2 as f32, a.1)).collect::<Vec<_>>().join(" | ")); }
        let pt: usize = std::env::var("PROBE_PINAT").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        let grp = std::env::var("PROBE_GRP").is_ok();
        if sc == "pin" && std::env::var("PROBE_BRK").is_ok() && (26..32).contains(&k) { e.read_sync(); let mut v: Vec<(f32, f32, f32, f32)> = Vec::new(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if (q[0] - 5.0).abs() > 0.1 || q[3] < 1000.0 { continue; } let a = q[3] as f64; let nc = (a / 1e6).floor(); let r = a - nc * 1e6 - 1000.0; let dv = (r / 1000.0).floor(); let d = (r - dv * 1000.0) / 100.0; v.push((e.rb.data[s * 8][1], d as f32, (dv / 100.0) as f32, nc as f32)); }
            v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap()); println!("brk f{k}: {} 개, 예: {:?}", v.len(), v.iter().step_by((v.len() / 8).max(1)).take(10).map(|x| format!("y{:.1} d{:.3} dvB{:.2} nC{}", x.0, x.1, x.2, x.3)).collect::<Vec<_>>()); }
        if sc == "pin" && pt > 0 && k == pt && !grp { e.op.tool = 4; e.op.tp = [155.0, 190.0]; e.op.tr = 40.0; }
        if sc == "pin" && pt > 0 && k == pt + 2 { e.op.tool = 0; }
        let ut: usize = std::env::var("PROBE_UNPINAT").ok().and_then(|v| v.parse().ok()).unwrap_or(30);
        // PROBE_GRP=1: 핀 뽑기 붓 대신 Ctrl+Shift+클릭처럼 덩어리 통째로 고정 풀기 (PROBE_PINAT 프레임에는 통째로 고정)
        if sc == "pin" && grp && (k == ut || (pt > 0 && k == pt)) { e.read_sync();
            if let Some(s) = (0..e.rb.n).find(|&s| { let q = e.rb.data[s * 8 + 1]; q[0] > 0.5 && e.db.mats[q[0] as usize].kind == 1 && !e.db.mats[q[0] as usize].pin && e.rb.data[s * 8 + 2][0] > 0.5 }) {
                let g = e.rb.data[s * 8 + 2][0]; e.shoot.pin_ops.push((g, k != ut)); println!("덩어리 {g} 통째로 {}", if k != ut { "고정" } else { "풀기" }); } }
        if sc == "pin" && k == ut && !grp { e.op.tool = 5; e.op.tp = if pt > 0 { [155.0, 190.0] } else { [155.0, std::env::var("PROBE_Y0").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(80.0) + 7.0] }; e.op.tr = 40.0; }
        if sc == "pin" && k == ut + 2 && std::env::var("PROBE_SWEEP").is_err() { e.op.tool = 0; }
        // 일시정지 중에 핀 뽑기 (도구만 먹고 움직이지 않는 프레임 3번) 뒤 다시 재생
        if sc == "pin" && k == ut && std::env::var("PROBE_PAUSE").is_ok() { for _ in 0..3 { e.frame(false, false); } e.op.tool = 0; }
        // 핀 뽑기 붓(반지름 PROBE_TR, 기본 4)을 왼쪽에서 오른쪽으로 프레임마다 1칸씩 끌며 조금씩 푼다
        if sc == "pin" && std::env::var("PROBE_SWEEP").is_ok() && k >= ut { let tr: f32 = std::env::var("PROBE_TR").ok().and_then(|v| v.parse().ok()).unwrap_or(4.0); let x = 136.0 + (k - ut) as f32; if x < 175.0 { e.op.tool = 5; e.op.tr = tr; e.op.tp = [x, e.op.tp[1]]; } else { e.op.tool = 0; } }
        if sc == "pin" && (k % 2 == 1 || k == ut - 1 || k == ut + 1) { e.read_sync(); let (mut n, mut nb, mut nbr, mut npin, mut y0, mut y1, mut x0, mut x1) = (0, 0, 0, 0, 1e9f32, -1e9f32, 1e9f32, -1e9f32); let mut svy = 0.0f32; let mut gs = std::collections::BTreeSet::new();
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let r = e.rb.data[s * 8 + 2]; if e.db.mats[q[0] as usize].kind != 1 || e.db.mats[q[0] as usize].pin { continue; } let p = e.rb.data[s * 8]; n += 1; svy += p[3]; let fl = r[1] as i32; if fl & 1 != 0 { npin += 1; } if fl & 32 != 0 { nbr += 1; } gs.insert(r[0] as i32);
                for k in 0..4 { if e.rb.data[s * 8 + 3][k] > 0.5 { nb += 1; } if e.rb.data[s * 8 + 4][k] > 0.5 { nb += 1; } } y0 = y0.min(p[1]); y1 = y1.max(p[1]); x0 = x0.min(p[0]); x1 = x1.max(p[0]); }
            println!("pin {k}: vy {:.2} m/s n {n} 결합/입자", engine::cells_to_ms(svy / n.max(1) as f32, e.db.sub)); print!("    {:.2} 부서짐 {nbr} 핀 {npin} 덩어리 {:?} 범위 x {x0:.0}~{x1:.0} y {y0:.0}~{y1:.0}", nb as f32 / n.max(1) as f32, gs.iter().take(6).collect::<Vec<_>>()); }
        // PROBE_HANGFREE=1: 5프레임째에 판 덩어리를 풀어 결합으로만 잇는다 (bondfix 판 휨 시험)
        if sc == "hang" && k == 5 && std::env::var("PROBE_HANGFREE").is_ok() { e.read_sync(); let m = e.db.id(&std::env::var("PROBE_MAT").unwrap_or("WOOD".into())) as f32;
            if let Some(s) = (0..e.rb.n).find(|&s| (e.rb.data[s * 8 + 1][0] - m).abs() < 0.5 && e.rb.data[s * 8 + 2][0] > 0.5) { let g = e.rb.data[s * 8 + 2][0]; if let Some(c) = std::env::var("PROBE_HANGCLUSTER").ok().and_then(|v| v.parse::<f32>().ok()) { let n = e.cluster_group(g, c); println!("판 조각 {n}개"); } else { e.ungroup(g); println!("판 덩어리 {g} 풀기"); } } }
        if sc == "hang" && k == 20 { if let Some(b) = std::env::var("PROBE_BOOM").ok().and_then(|v| v.parse::<f32>().ok()) { e.booms.push(engine::Boom { x: 165.0, y: 110.0, r: b, pow: [b * 3.0, b * 2.0, 0.0, 0.0] }); } }
        if sc == "hang" && k == 20 && std::env::var("PROBE_BOOM").is_err() {
            let st = e.db.id("STEEL"); let g = e.new_group(); let sz: i32 = std::env::var("PROBE_SLUG").ok().and_then(|v| v.parse().ok()).unwrap_or(4);
            let v: f32 = std::env::var("PROBE_V").ok().and_then(|v| v.parse().ok()).unwrap_or(5.0); let vy = engine::ms_to_cells(v, e.db.sub);
            for x in 0..sz { for y in 0..sz { e.spawn(176.0 - sz as f32 + x as f32 + 0.5, 98.0 - sz as f32 + y as f32 + 0.5, st, SpawnOpt { group: g, vy, ..Default::default() }); } }
        }
        if sc == "hang" && (k % 4 == 3 || (19..30).contains(&k)) { e.read_sync(); let m = e.db.id(&std::env::var("PROBE_MAT").unwrap_or("WOOD".into())) as f32;
            let (mut n, mut np, mut nbk, mut y0, mut y1, mut yl, mut yr) = (0, 0, 0, 1e9f32, -1e9f32, 0.0f32, 0.0f32); let (mut nl, mut nr, mut nl0) = (0, 0, 0);
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if (q[0] - m).abs() > 0.5 { continue; } let p = e.rb.data[s * 8]; let fl = e.rb.data[s * 8 + 2][1] as i32; n += 1;
                if fl & engine::F_PIN != 0 { np += 1; } if fl & engine::F_BROKEN != 0 { nbk += 1; } if fl & engine::F_LSM != 0 { nl0 += 1; if std::env::var("LSM_DBG").is_ok() && s % 7 == 0 { eprint!("[{:.0},{:.0} d{:.0}] ", p[0], p[1], e.rb.data[s * 8 + 2][3]); } } y0 = y0.min(p[1]); y1 = y1.max(p[1]); if p[0] < 150.0 { yl += p[1]; nl += 1; } if p[0] > 170.0 { yr += p[1]; nr += 1; } }
            if std::env::var("JOINT_DBG").is_ok() { e.joint_dump(); } let t = e.totals(); println!("hang {k}: 판 {n} 판입자 {nl0} 닻 {np} 부서짐 {nbk} y {y0:.1}~{y1:.1} 왼끝 y {:.1} 오른끝 y {:.1} · 운동 {:.1} J 열 {:.1} J 합 {:.1}", yl / nl.max(1) as f32, yr / nr.max(1) as f32, t.ke_j, t.heat_j, t.ke_j + t.heat_j); }
        if sc == "s:lava" && k % 50 == 49 { e.read_sync(); let (wa, st) = (e.db.id("WATER") as f32, e.db.id("STEAM") as f32); let (mut win, mut wout, mut nst, mut stout, mut wair) = (0, 0, 0, 0, 0); let so = e.db.id("STONE") as f32; let (mut sx0, mut sx1, mut sy0) = (1e9f32, -1e9f32, 1e9f32);
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if (q[0] - so).abs() < 0.5 && e.rb.data[s * 8 + 2][1] as i32 & 1 != 0 { let p = e.rb.data[s * 8]; sx0 = sx0.min(p[0]); sx1 = sx1.max(p[0]); sy0 = sy0.min(p[1]); } }
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let p = e.rb.data[s * 8]; let inside = p[0] > sx0 && p[0] < sx1;
                if (q[0] - wa).abs() < 0.5 { if inside { win += 1; } else { wout += 1; if p[1] < sy0 + 40.0 { wair += 1; } } } if (q[0] - st).abs() < 0.5 { nst += 1; if !inside { stout += 1; } } }
            let tt = e.totals(); let (ic, sn) = (e.db.id("ICE") as f32, e.db.id("SNOW") as f32); let nice = (0..e.rb.n).filter(|&s| { let q = e.rb.data[s * 8 + 1][0]; (q - ic).abs() < 0.5 || (q - sn).abs() < 0.5 }).count(); if std::env::var("LAVA_MASS").is_ok() { let mut mm: std::collections::BTreeMap<String, (usize, f64)> = Default::default(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let m = q[0] as usize; let o = if q[3] > 0.5 && (q[3] as usize) < e.db.mats.len() { q[3] as usize } else { 0 }; let a = mm.entry(format!("{}/{}", e.db.mats[m].name, if o > 0 && e.db.mats[m].name == "MOLTEN" { e.db.mats[o].name.clone() } else { String::new() })).or_default(); a.0 += 1; } println!("  {:?}", mm.iter().map(|(k, v)| format!("{k}:{}", v.0)).collect::<Vec<_>>()); } println!("용암 {k}: 통 x {sx0:.0}~{sx1:.0} 위 {sy0:.0} | 물 안 {win} 밖 {wout}(공중 {wair}) 증기 {nst}(밖 {stout}) 얼음·눈 {nice} | 공기 수증기 {:.1} g, 물 합(입자+수증기) {:.1}, 전체 질량 {:.1} g", e.rb.air_vapor_g, (win + wout + nst + nice) as f64 + e.rb.air_vapor_g, tt.mass); }
        if sc == "dam" && k % 100 == 99 { e.read_sync(); let wa = e.db.id("WATER") as f32; let mut top = [1e9f32; 12]; let mut vm = 0.0f32;
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if (q[0] - wa).abs() > 0.5 { continue; } let p = e.rb.data[s * 8]; vm = vm.max(p[2].hypot(p[3])); let b = ((p[0] - 102.0) / 10.0) as i32; if (0..12).contains(&b) { top[b as usize] = top[b as usize].min(p[1]); } }
            println!("수면 {k}: {} · 최대 속도 {vm:.4}", top.iter().map(|t| format!("{t:.1}")).collect::<Vec<_>>().join(" ")); }
        if k % 100 == 99 || k == n - 1 { e.read_sync(); println!("== frame {k} ({:.0}s)", t0.elapsed().as_secs_f32()); if sc == "drop" { ascii(e, 160, 320, 140, e.h as usize, 2, 3); } else { ascii(e, 96, 232, 0, e.h as usize, 2, 4); } }
    }
}
fn probe() {
    let inst = wgpu::Instance::default();
    let ad = pollster::block_on(inst.request_adapter(&Default::default())).expect("adapter");
    { let i = ad.get_info(); println!("GPU: {} ({:?}, {:?})", i.name, i.backend, i.device_type); }
    let mut want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
    if std::env::var("PROBE_PROF").is_ok() { want |= wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS; }
    let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).expect("device");
    let mut e = Engine::new(&dev, &q);
    if std::env::var("PROBE_PROF").is_ok() { e.prof = engine::prof::Prof::new(&dev); println!("GPU 단계 시간: {}", if e.prof.is_some() { "켬" } else { "이 장치는 지원 안 함" }); }
    if std::env::var("PROBE_DRIFT").is_ok() { probe_drift(&mut e); return; }
    if let Some(nf) = std::env::var("PROBE_DEMO_AIR").ok().and_then(|v| v.parse::<usize>().ok()) {
        // 시작 장면(demo)에서 공기 기압 장부: 원천 없이 기압이 생기는지
        demo(&mut e);
        for f in 0..nf {
            e.frame(true, false);
            if (f + 1) % 10 == 0 {
                let (aw, _, air) = e.read_air();
                let (mut s, mut sa, mut mx, mut at) = (0.0f32, 0.0f32, 0.0f32, 0usize);
                for (k, v) in air.iter().enumerate() { s += v[2]; sa += v[2].abs(); if v[2].abs() > mx { mx = v[2].abs(); at = k; } }
                let w = (air.iter().map(|v| v[0].abs() + v[1].abs()).sum::<f32>()) as f32;
                println!("demo f{:4}: Σp {s:9.4} Σ|p| {sa:9.4} 최대 {mx:.4} @({},{}) 바람 Σ {w:.4}", f + 1, (at as u32 % aw) * 4, (at as u32 / aw) * 4);
            }
        }
        return;
    }
    if std::env::var("PROBE_SAVE").is_ok() { demo(&mut e); snapshot::probe(&mut e); return; }
    if let Ok(sc) = std::env::var("PROBE_SCENE") { if sc == "airbox" { airwall::probe(&mut e); return; } if sc == "airwave" { airwave::probe(&mut e); return; } if sc == "undoair" { snapshot::probe_air(&mut e); return; } if sc == "det" { detspread::probe(&mut e); return; } if sc == "cannon" { cannon::probe(&mut e); return; }
        if sc == "cook" { cookoff::probe(&mut e); return; }
        if sc == "slide" { cannon::slide(&mut e); return; }
        if sc == "climb" { cannon::climb(&mut e); return; }
        if sc == "dance" { cannon::dance(&mut e); return; }
        if sc == "primer" { cannon::primer(&mut e); return; }
        if sc == "percussion" { cannon::percussion(&mut e); return; } if let Some(k) = sc.strip_prefix("bounce:") { bounce::probe(&mut e, k); return; } if let Some(k) = sc.strip_prefix("hemelt:") { explosives::melt_probe(&mut e, k); return; } if let Some(k) = sc.strip_prefix("rsdet:") { explosives::restart_probe(&mut e, k); return; } if let Some(k) = sc.strip_prefix("hot:") { armor::hot_probe(&mut e, k); return; } if let Some(k) = sc.strip_prefix("scene:") { phase::probe(&mut e, k); return; } probe_scene(&mut e, &sc); return; }
    if let Ok(m) = std::env::var("PROBE_EX") { explosives::probe(&mut e, &m); return; }
    if let Ok(m) = std::env::var("PROBE_EXE") { explosives::probe_energy(&mut e, &m); return; }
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

fn shoot_drawn() -> bool {
    let inst = wgpu::Instance::default();
    let ad = pollster::block_on(inst.request_adapter(&Default::default())).expect("adapter");
    { let i = ad.get_info(); println!("GPU: {} ({:?}, {:?})", i.name, i.backend, i.device_type); }
    let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
    let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).expect("device");
    let mut e = Engine::new(&dev, &q);
    if std::env::var("PINAPP").is_ok() { pinapp(&mut e); return true; }
    if std::env::var("BRKAPP").is_ok() { return brkapp(&mut e); }
    if std::env::var("SHOOT_SCENES").is_ok() { return shoot::probe_scenes(&mut e); }
    if std::env::var("SHOOT_BLOCK").is_ok() { shoot::probe_block(&mut e); return true; }
    shoot::probe_drawn(&mut e)
}

fn shoot_probe() {
    let inst = wgpu::Instance::default();
    let ad = pollster::block_on(inst.request_adapter(&Default::default())).expect("adapter");
    { let i = ad.get_info(); println!("GPU: {} ({:?}, {:?})", i.name, i.backend, i.device_type); }
    let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
    let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).expect("device");
    let mut e = Engine::new(&dev, &q);
    shoot::probe(&mut e);
}

fn armor_probe() {
    let inst = wgpu::Instance::default();
    let ad = pollster::block_on(inst.request_adapter(&Default::default())).expect("adapter");
    { let i = ad.get_info(); println!("GPU: {} ({:?}, {:?})", i.name, i.backend, i.device_type); }
    let mut want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
    if std::env::var("PROBE_PROF").is_ok() { want |= wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS; }
    let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).expect("device");
    let mut e = Engine::new(&dev, &q);
    if std::env::var("PROBE_PROF").is_ok() { e.prof = engine::prof::Prof::new(&dev); println!("GPU 단계 시간: {}", if e.prof.is_some() { "켬" } else { "이 장치는 지원 안 함" }); }
    armor::probe(&mut e);
}

/// 재질 색 칸 위 글씨 색: 상대 휘도가 0.18보다 밝으면 검정, 아니면 흰색 (어느 쪽이든 대비 4.5:1 이상)
fn label_color(c: [u8; 3]) -> egui::Color32 {
    let lin = |v: u8| { let x = v as f32 / 255.0; if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) } };
    let l = 0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2]);
    if l > 0.179 { egui::Color32::BLACK } else { egui::Color32::WHITE }
}

/// 오른쪽 패널 너비 (고정)
const SIDE_W: f32 = 262.0;

thread_local! { static BOXP: std::cell::RefCell<Vec<[f32; 4]>> = std::cell::RefCell::new(Vec::new()); }
thread_local! { static BOX: std::cell::RefCell<(i32, i32, i32, i32, i32)> = std::cell::RefCell::new((0, 0, 0, 0, 0)); }
fn main() -> eframe::Result {
    // 꺼질 때 원인을 남긴다: exe 옆 shardlab-crash.txt (그래픽 장치 끊김 등도 여기 찍힘)
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let bt = std::backtrace::Backtrace::force_capture();
        gpu_guard::log(&format!("{info}\n{bt}"));
        // 장치가 끊긴 뒤의 panic(egui 그리기 등)이면 게임을 다시 켠다 (복구 파일을 이미 썼으면 그것도 넘긴다)
        // 끊김 콜백보다 egui 그리기가 먼저 터진 경우도 끊김으로 본다 (그리기용 임시 버퍼를 못 만듦 = 장치 없음)
        let m = info.to_string();
        if m.contains("Failed to create staging buffer") || m.contains("is invalid") || m.contains("has been destroyed") || m.contains("Device lost") || m.contains("device lost") { gpu_guard::mark_lost(); }
        if gpu_guard::lost() && gpu_guard::relaunch(None) { gpu_guard::log("panic 뒤 게임 다시 켬"); }
        prev(info);
    }));
    if std::env::var("PROBE_SCENES").is_ok() { scene_ui::probe(); return Ok(()); }
    if std::env::var("PROBE").is_ok() { probe(); return Ok(()); }
    if let Ok(scene) = std::env::var("FXSHOT") { fx::shot(&scene); return Ok(()); }
    if let Ok(n) = std::env::var("FIRECHECK") {
        let inst = wgpu::Instance::default();
        let ad = pollster::block_on(inst.request_adapter(&Default::default())).expect("adapter");
        let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
        let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).expect("device");
        let mut e = Engine::new(&dev, &q); fx::firecheck(&mut e, n.parse().unwrap_or(120)); return Ok(());
    }
    if std::env::var("SHOOT_PROBE").is_ok() { shoot_probe(); return Ok(()); }
    if std::env::var("SHOOT_DRAWN").is_ok() || std::env::var("SHOOT_BLOCK").is_ok() || std::env::var("SHOOT_SCENES").is_ok() || std::env::var("PINAPP").is_ok() || std::env::var("BRKAPP").is_ok() { std::process::exit(if shoot_drawn() { 0 } else { 1 }); }
    if std::env::var("ARMOR_PROBE").is_ok() { armor_probe(); return Ok(()); }
    if std::env::var("GRAB_PROBE").is_ok() {
        let inst = wgpu::Instance::default();
        let ad = pollster::block_on(inst.request_adapter(&Default::default())).expect("adapter");
        let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
        let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).expect("device");
        let mut e = Engine::new(&dev, &q); grab::probe(&mut e); return Ok(());
    }
    if std::env::var("WELD_PROBE").is_ok() {
        let inst = wgpu::Instance::default();
        let ad = pollster::block_on(inst.request_adapter(&Default::default())).expect("adapter");
        let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
        let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).expect("device");
        let mut e = Engine::new(&dev, &q); weldtest::probe(&mut e); return Ok(());
    }
    if let Ok(d) = std::env::var("UI_SHOT") { uishot::run(&d); return Ok(()); }
    if let Ok(w) = std::env::var("LABTEST") { labtest::run_all(&w); return Ok(()); }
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
        viewport: egui::ViewportBuilder::default().with_title(concat!("파편 실험실 · ", env!("SHARDLAB_BUILD"))).with_inner_size([1500.0, 860.0]).with_maximized(true),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options,
        // Ctrl+C·X·V를 글자 복사가 아니라 격자 복사·잘라내기·붙이기로 쓴다 (tools.rs)
        clipboard_shortcuts: false,
        ..Default::default()
    };
    eframe::run_native("파편 실험실", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

/// 멀쩡히 그린 고체가 '깨짐'(F_BROKEN) 표시를 단 채 남는지: 붓처럼 획(한 덩어리, 그리는 동안 고정)을 그리고 도구를 쓴 뒤 센다.
/// BRKAPP=1 BRK_CASE=pausefree_pin|pausefree_tool|pausepin_unpin|pausepin_unpin_tool|pausepin_run|pausefree_run|runfree|runpin|runfree_pin|load (PROBE_MAT 기본 강철)
/// pause = 일시정지 중에 그림, free = 보통 붓(획 끝에 고정 풀림), pin = 핀 박고 그리기. 뒤의 _pin/_unpin = 일시정지 중 핀 박기/뽑기 도구
/// 통과: 모든 경우 '깨짐 0' (뽑은 뒤 떨어지는 건 괜찮음, 가루가 되면 안 됨)
fn brkapp(e: &mut Engine) -> bool {
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or(d.into());
    let mat = e.db.id(&env("PROBE_MAT", "STEEL")); let case = env("BRK_CASE", "pausefree_pin");
    let (w, h) = (e.w as i32, e.h as i32);
    let wall = e.db.id("WALL");
    for x in 0..w { for y in h - 6..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    let mut n = 0u32;
    let mut tick = |e: &mut Engine, run: bool| {
        if run { e.frame(true, false); } else { let t = e.op.tool != 0 || !e.tool_q.is_empty(); e.frame(false, t); }
        n += 1; let _ = e.read_poll(); if n % 4 == 0 { e.read_start(); }
    };
    if case == "load" {
        // 예전 판이 저장한 '깨짐+고정' 획을 불러오면 다시 결합해 멀쩡해져야 함
        for _ in 0..3 { tick(e, true); }
        let g = e.new_group();
        for x in 120..180 { for y in 60..63 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, mat, SpawnOpt { group: g, flags: engine::F_PIN | engine::F_BROKEN, ..Default::default() }); } }
        for _ in 0..5 { tick(e, true); }
        e.read_sync(); let data: Vec<[f32; 4]> = e.rb.data[..e.rb.n * 8].to_vec(); let gs = e.group_seq;
        let cnt = |e: &mut Engine, tag: &str| { e.read_sync(); let (mut b, mut nb) = (0, 0); for s in 0..e.rb.n { if e.rb.data[s * 8 + 1][0] as usize != mat { continue; } if e.rb.data[s * 8 + 2][1] as i32 & engine::F_BROKEN != 0 { b += 1; } for k in 0..4 { if e.rb.data[s * 8 + 3][k] > 0.5 { nb += 1; } } } println!("{tag}: 깨짐 {b} 결합 {nb}"); b };
        cnt(e, "불러오기 전");
        e.load_state(&data, gs);
        for _ in 0..10 { tick(e, true); }
        return cnt(e, "불러온 뒤") == 0;
    }
    let paused = case.starts_with("pause"); let pinmode = case.contains("pin_") || case.ends_with("runpin") || case == "pausepin_run";
    for _ in 0..3 { tick(e, true); }
    // 획 셋: 가로 띠(3칸), 대각선(3칸 굵기), 세로 기둥(2칸) - 공중에 그린다
    let strokes: Vec<Vec<(i32, i32)>> = vec![
        (0..60).flat_map(|x| (0..3).map(move |y| (120 + x, 60 + y))).collect(),
        (0..40).flat_map(|k| (0..3).map(move |t| (130 + k, 80 + k + t))).collect(),
        (0..2).flat_map(|x| (0..50).map(move |y| (200 + x, 70 + y))).collect(),
    ];
    let mut groups = vec![];
    for st in &strokes {
        let g = e.new_group(); groups.push(g);
        for (k, &(x, y)) in st.iter().enumerate() {
            e.spawn(x as f32 + 0.5, y as f32 + 0.5, mat, SpawnOpt { group: g, flags: engine::F_PIN, ..Default::default() });
            if k % 12 == 11 { tick(e, !paused); }
        }
        if !pinmode { e.shoot.released.push(g); } // 보통 붓: 획 끝에 고정 풀기
        tick(e, !paused);
    }
    let report = |e: &mut Engine, tag: &str| -> usize { e.read_sync(); let (mut c, mut nb, mut br_, mut np, mut bp) = (0, 0, 0, 0, 0);
        for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize != mat { continue; } let r = e.rb.data[s * 8 + 2]; let fl = r[1] as i32; c += 1;
            if fl & engine::F_BROKEN != 0 { br_ += 1; } if fl & engine::F_PIN != 0 { np += 1; } if fl & (engine::F_BROKEN | engine::F_PIN) == (engine::F_BROKEN | engine::F_PIN) { bp += 1; }
            for k in 0..4 { if e.rb.data[s * 8 + 3][k] > 0.5 { nb += 1; } if e.rb.data[s * 8 + 4][k] > 0.5 { nb += 1; } } }
        println!("{tag}: n {c} 결합/입자 {:.2} 깨짐 {br_} 핀 {np} 깨짐+핀(어두움) {bp}", nb as f32 / c.max(1) as f32); br_ };
    for _ in 0..4 { tick(e, !paused); }
    report(e, "그린 뒤");
    let drag = |e: &mut Engine, tool: i32, run: bool, tick: &mut dyn FnMut(&mut Engine, bool)| {
        for y in (55..125).step_by(6) { for x in (110..215).step_by(6) {
            e.tool_q.push_back(engine::Op { tool, tp: [x as f32, y as f32], tr: 4.5, tf: 5.0, grab_idx: -1, ..Default::default() });
        } tick(e, run); }
        e.op = engine::Op { grab_idx: -1, ..Default::default() }; tick(e, run);
    };
    if case.ends_with("_pin") { drag(e, 4, !paused, &mut tick); report(e, "핀 박기 도구 뒤"); }
    if case.ends_with("_unpin") || case.ends_with("_unpin_tool") { drag(e, 5, !paused, &mut tick); report(e, "핀 뽑기 도구 뒤"); }
    if case.ends_with("_tool") { drag(e, 7, !paused, &mut tick); report(e, "아무 도구(색 지우기) 뒤"); }
    let mut last = 0;
    for k in 0..40 { tick(e, true); if k % 13 == 12 { last = report(e, &format!("재생 {k}")); } }
    last == 0
}

/// 앱처럼(비동기 읽기, 붓 획, 도구 줄 tool_q) 고체를 고정해 그리고 핀 뽑기 붓으로 끌어 푼다: PINAPP=1 ./shardlab
/// PROBE_MAT(돌), PINAPP_MODE=run|pause|slow(뽑는 동안), PINAPP_BR(붓 크기 6), PINAPP_STROKES(획 수 1), PINAPP_HOW=pindraw|pintool(바닥에 그려 핀 박기)|scene
fn pinapp(e: &mut Engine) {
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or(d.into());
    let mat = e.db.id(&env("PROBE_MAT", "STONE")); let mode = env("PINAPP_MODE", "run"); let br: f32 = env("PINAPP_BR", "6").parse().unwrap();
    let strokes: i32 = env("PINAPP_STROKES", "1").parse().unwrap(); let how = env("PINAPP_HOW", "pindraw");
    let (w, h) = (e.w as i32, e.h as i32);
    let wall = e.db.id("WALL");
    for x in 0..w { for y in h - 6..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    let mut n = 0u32;
    let mut tick = |e: &mut Engine, m: &str| {
        match m { "pause" => { let t = e.op.tool != 0; e.frame(false, t); } "slow" => { e.dt = 0.02; e.frame(true, false); e.dt = 1.0; } _ => { e.frame(true, false); } }
        n += 1; let _ = e.read_poll(); if n % 4 == 0 { e.read_start(); }
    };
    let (x0, x1) = (140, 170); let (y0, y1) = if how == "pintool" { (h - 21, h - 7) } else { (60, 74) };
    for _ in 0..3 { tick(e, "run"); }
    let rows = (y1 - y0 + 1) / strokes;
    for s in 0..strokes {
        let g = e.new_group(); let (ya, yb) = (y0 + s * rows, if s == strokes - 1 { y1 } else { y0 + (s + 1) * rows - 1 });
        let mut x = x0;
        while x <= x1 { for xx in x..(x + 3).min(x1 + 1) { for y in ya..=yb { e.spawn(xx as f32 + 0.5, y as f32 + 0.5, mat, SpawnOpt { group: g, flags: engine::F_PIN, ..Default::default() }); } } x += 3; tick(e, "run"); }
        if how == "pintool" { e.shoot.released.push(g); }
    }
    let drag = |e: &mut Engine, tool: i32, m: &str, tick: &mut dyn FnMut(&mut Engine, &str)| {
        let r = br - 0.5; let step = ((br as i32 / 2).max(1) as f32 * (br * 0.5).max(1.0)).max(1.0);
        let mut y = y0 as f32 + 0.5;
        while y < y1 as f32 + br { let mut x = x0 as f32 - 4.0; while x < x1 as f32 + 5.0 {
            for k in 0..3 { let xx = x + k as f32 * step; e.tool_q.push_back(engine::Op { tool, tp: [xx, y], tr: r, tf: 5.0, grab_idx: -1, ..Default::default() }); }
            e.op = engine::Op { tool, tp: [x + 2.0 * step, y], tr: r, tf: 5.0, grab_idx: -1, ..Default::default() }; tick(e, m); x += 3.0 * step; }
            y += br; }
        e.op = engine::Op { grab_idx: -1, ..Default::default() }; tick(e, m);
    };
    if how == "pintool" { for _ in 0..60 { tick(e, "run"); } drag(e, 4, "run", &mut tick); }
    for _ in 0..20 { tick(e, "run"); }
    let report = |e: &mut Engine, tag: &str| { e.read_sync(); let (mut c, mut nb, mut br_, mut np, mut ymin, mut ymax) = (0, 0, 0, 0, 1e9f32, -1e9f32); let mut gs: std::collections::BTreeMap<i64, usize> = Default::default();
        for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize != mat { continue; } let r = e.rb.data[s * 8 + 2]; let fl = r[1] as i32; c += 1; if fl & engine::F_BROKEN != 0 { br_ += 1; } if fl & engine::F_PIN != 0 { np += 1; }
            for k in 0..4 { if e.rb.data[s * 8 + 3][k] > 0.5 { nb += 1; } if e.rb.data[s * 8 + 4][k] > 0.5 { nb += 1; } } let p = e.rb.data[s * 8]; ymin = ymin.min(p[1]); ymax = ymax.max(p[1]); *gs.entry(r[0] as i64).or_default() += 1; }
        println!("{tag}: n {c} 결합/입자 {:.2} 부서짐 {br_} 핀 {np} y {ymin:.0}~{ymax:.0} 덩어리 {:?}", nb as f32 / c.max(1) as f32, gs); };
    report(e, "뽑기 전");
    drag(e, 5, &mode, &mut tick);
    report(e, "뽑은 직후");
    for k in 0..40 { tick(e, "run"); if k % 8 == 7 { report(e, &format!("재생 {k}")); } }
}
