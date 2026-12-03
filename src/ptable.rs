// 주기율표 창: 원소를 골라 왼쪽(주)·오른쪽(보조) 버튼 재질로 지정한다. 단축키 P.
use crate::mats::{MatDb, K_GAS, K_LIQUID};
use eframe::egui;

const PSYM: [&str; 118] = [
    "H", "He", "Li", "Be", "B", "C", "N", "O", "F", "Ne", "Na", "Mg", "Al", "Si", "P", "S", "Cl", "Ar", "K", "Ca", "Sc", "Ti", "V", "Cr", "Mn", "Fe", "Co", "Ni", "Cu", "Zn", "Ga", "Ge", "As", "Se", "Br", "Kr",
    "Rb", "Sr", "Y", "Zr", "Nb", "Mo", "Tc", "Ru", "Rh", "Pd", "Ag", "Cd", "In", "Sn", "Sb", "Te", "I", "Xe", "Cs", "Ba", "La", "Ce", "Pr", "Nd", "Pm", "Sm", "Eu", "Gd", "Tb", "Dy", "Ho", "Er", "Tm", "Yb",
    "Lu", "Hf", "Ta", "W", "Re", "Os", "Ir", "Pt", "Au", "Hg", "Tl", "Pb", "Bi", "Po", "At", "Rn", "Fr", "Ra", "Ac", "Th", "Pa", "U", "Np", "Pu", "Am", "Cm", "Bk", "Cf", "Es", "Fm", "Md", "No", "Lr", "Rf",
    "Db", "Sg", "Bh", "Hs", "Mt", "Ds", "Rg", "Cn", "Nh", "Fl", "Mc", "Lv", "Ts", "Og",
];

/// 원자 번호 → (행, 열), 1부터. 란타넘족은 9행, 악티늄족은 10행.
pub fn pos(z: u32) -> (u32, u32) {
    match z {
        1 => (1, 1),
        2 => (1, 18),
        3..=4 => (2, z - 2),
        5..=10 => (2, z + 8),
        11..=12 => (3, z - 10),
        13..=18 => (3, z),
        19..=36 => (4, z - 18),
        37..=54 => (5, z - 36),
        55..=56 => (6, z - 54),
        57..=71 => (9, z - 54),
        72..=86 => (6, z - 68),
        87..=88 => (7, z - 86),
        89..=103 => (10, z - 86),
        _ => (7, z - 100),
    }
}

pub enum Pick {
    Left(usize),
    Right(usize),
}

#[derive(Default)]
pub struct PTable {
    pub open: bool,
    hover: Option<usize>,
}

/// 재질의 녹는점·끓는점 설명 (표의 값 기준: 2번 칸 x = 녹는점, 10번 칸 x = 끓는점)
pub fn phase_text(db: &MatDb, t: usize) -> String {
    let m = &db.mats[t];
    let mt = db.table[(t * db.mtw + 2) * 4];
    let bp = db.table[(t * db.mtw + 10) * 4];
    let state = match m.kind { K_GAS => "기체", K_LIQUID => "액체", 2 => "가루", 5 => "불", _ => "고체" };
    let mut s = format!("상온에서 {state}");
    if mt != 0.0 { s += &format!(" · 녹는점 {mt:.0}°C"); }
    if bp != 0.0 { s += &format!(" · {} {bp:.0}°C", if mt == 0.0 && m.kind <= 2 { "승화점" } else { "끓는점" }); }
    s
}

fn radioactive(db: &MatDb, t: usize) -> bool { db.table[(t * db.mtw + 8) * 4] > 0.0 }

impl PTable {
    pub fn toggle(&mut self) { self.open = !self.open; }

    /// 창을 그리고, 원소를 고르면 돌려준다 (고르면 창이 닫힌다)
    pub fn show(&mut self, ctx: &egui::Context, db: &MatDb, cur_l: Option<usize>, cur_r: Option<usize>) -> Option<Pick> {
        if !self.open { return None; }
        let mut by_z = [None::<usize>; 119];
        for m in &db.mats { if let Some(z) = m.z { if !m.iso && (z as usize) < by_z.len() { by_z[z as usize] = Some(m.id); } } }
        let mut specials: Vec<usize> = ["DIAMOND", "CO60", "U235"].iter().filter_map(|k| db.el.get(*k).copied()).collect();
        if let Some(&mg) = db.ids.get("MAGNET") { specials.push(mg); }

        let mut pick = None;
        let mut open = self.open;
        let mut hover = None;
        egui::Window::new("주기율표").open(&mut open).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label("원소를 고르세요. 왼쪽 클릭은 주 재질(왼쪽 버튼), 오른쪽 클릭은 보조 재질(오른쪽 버튼). 초록 기호는 방사성, 흐린 칸(101번 이후)은 너무 빨리 붕괴해서 넣지 않았어요.");
            let (cw, ch, gap) = (54.0f32, 54.0f32, 3.0f32);
            let rows = 10.0; // 8행은 비우고 9~11행을 한 칸 올려 그린다
            let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0 * (cw + gap), rows * (ch + gap) + 10.0), egui::Sense::hover());
            let cell_rect = |row: f32, col: f32, span: f32| {
                let r = if row >= 9.0 { row - 1.0 } else { row };
                let y = rect.top() + (r - 1.0) * (ch + gap) + if row >= 9.0 { 10.0 } else { 0.0 };
                egui::Rect::from_min_size(egui::pos2(rect.left() + (col - 1.0) * (cw + gap), y), egui::vec2(span * (cw + gap) - gap, ch))
            };
            let painter = ui.painter_at(rect.expand(2.0));
            let small = egui::FontId::proportional(10.0);
            let big = egui::FontId::proportional(18.0);
            let dim = egui::Color32::from_gray(90);
            let mut cell = |ui: &mut egui::Ui, r: egui::Rect, t: usize, z_label: Option<u32>, sym: &str| {
                let m = &db.mats[t];
                let resp = ui.interact(r, ui.scope_id().with(("ptable", t)), egui::Sense::click());
                let base = egui::Color32::from_rgb(m.c[0], m.c[1], m.c[2]);
                let fill = if resp.hovered() { base.gamma_multiply(0.55) } else { base.gamma_multiply(0.28) };
                painter.rect_filled(r, 4.0, fill);
                let (sl, sr) = (cur_l == Some(t), cur_r == Some(t));
                if sl || sr {
                    let c = if sl { egui::Color32::from_rgb(255, 220, 120) } else { egui::Color32::from_rgb(120, 180, 255) };
                    painter.rect_stroke(r, 4.0, egui::Stroke::new(2.0, c), egui::StrokeKind::Inside);
                }
                painter.rect_filled(egui::Rect::from_min_size(r.right_top() + egui::vec2(-10.0, 4.0), egui::vec2(6.0, 6.0)), 1.0, base);
                if let Some(z) = z_label { painter.text(r.left_top() + egui::vec2(4.0, 2.0), egui::Align2::LEFT_TOP, z.to_string(), small.clone(), egui::Color32::from_gray(200)); }
                let sc = if radioactive(db, t) { egui::Color32::from_rgb(120, 240, 120) } else { egui::Color32::WHITE };
                painter.text(r.center() + egui::vec2(0.0, -3.0), egui::Align2::CENTER_CENTER, sym, big.clone(), sc);
                let nf = if m.name.chars().count() > 4 { egui::FontId::proportional(8.5) } else { small.clone() };
                painter.text(r.center_bottom() + egui::vec2(0.0, -2.0), egui::Align2::CENTER_BOTTOM, &m.name, nf, egui::Color32::from_gray(210));
                let resp = resp.on_hover_ui(|ui| {
                    ui.strong(&m.name);
                    ui.label(&m.desc);
                    ui.label(egui::RichText::new(phase_text(db, t)).color(egui::Color32::from_gray(170)));
                });
                if resp.hovered() { hover = Some(t); }
                if resp.clicked() { pick = Some(Pick::Left(t)); }
                if resp.secondary_clicked() { pick = Some(Pick::Right(t)); }
            };
            for z in 1..=118u32 {
                let (row, col) = pos(z);
                let r = cell_rect(row as f32, col as f32, 1.0);
                match by_z[z as usize] {
                    Some(t) => cell(ui, r, t, Some(z), PSYM[z as usize - 1]),
                    None => {
                        painter.rect_stroke(r, 4.0, egui::Stroke::new(1.0, egui::Color32::from_gray(50)), egui::StrokeKind::Inside);
                        painter.text(r.left_top() + egui::vec2(4.0, 2.0), egui::Align2::LEFT_TOP, z.to_string(), small.clone(), dim);
                        painter.text(r.center(), egui::Align2::CENTER_CENTER, PSYM[z as usize - 1], big.clone(), dim);
                    }
                }
            }
            for (row, txt) in [(6.0, "57–71"), (7.0, "89–103")] {
                let r = cell_rect(row, 3.0, 1.0);
                painter.rect_stroke(r, 4.0, egui::Stroke::new(1.0, egui::Color32::from_gray(60)), egui::StrokeKind::Inside);
                painter.text(r.center(), egui::Align2::CENTER_CENTER, txt, small.clone(), egui::Color32::from_gray(140));
            }
            // 맨 아래 줄: 동위 원소와 특수 재질
            let row = 11.0;
            for (k, &t) in specials.iter().enumerate() {
                let sym = db.mats[t].sym.clone().unwrap_or_else(|| "자".into());
                cell(ui, cell_rect(row, k as f32 * 2.0 + 1.0, 2.0), t, None, &sym);
            }
            let lr = cell_rect(row, specials.len() as f32 * 2.0 + 1.0, 8.0);
            painter.text(lr.left_center() + egui::vec2(6.0, 0.0), egui::Align2::LEFT_CENTER, "← 동위 원소·특수 재질", egui::FontId::proportional(12.0), egui::Color32::from_gray(150));
            ui.separator();
            let info = hover.or(self.hover).map(|t| format!("{} — {}", db.mats[t].name, phase_text(db, t))).unwrap_or_else(|| "칸 위에 마우스를 올리면 녹는점·끓는점이 보여요. Esc나 P로 닫아요.".into());
            ui.label(info);
        });
        self.hover = hover;
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) { open = false; }
        if pick.is_some() { open = false; }
        self.open = open;
        pick
    }
}
