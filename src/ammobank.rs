//! 저장한 탄 20칸 (발사 도구). 등록한 탄(모양·재질, 한 덩어리로 붙은 채)과 속도·머리 방향을 이름 붙여 칸에 넣고, 골라서 다시 쏜다.
//! 저장 폴더(snapshot::save_dir)의 ammo_slots.json에 남아 게임을 껐다 켜도 그대로.
//! 사용자 요청: 실수로 덮어쓰지 않게 빈 칸에만 저장, 지우기는 한 번 더 확인.
use crate::engine::Engine;
use crate::shoot::{dens, Ammo, Shooter};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const SLOTS: usize = 20;

#[derive(Serialize, Deserialize, Clone)]
pub struct Saved {
    pub name: String,
    /// (x, y, 재질 키) 머리가 +x를 보는 모양, 무게 중심 기준 칸
    pub cells: Vec<(i32, i32, String)>,
    pub round: bool,
    pub orig: f32,
    pub speed_ms: f32,
}

#[derive(Default)]
pub struct Bank {
    loaded: bool,
    pub slots: Vec<Option<Saved>>,
    /// 저장할 때 쓸 이름 (등록한 탄이 바뀌면 그 이름으로 다시 채움)
    name: String,
    name_src: String,
    /// 지우기를 누른 칸 (확인 줄에서 한 번 더 눌러야 지운다)
    confirm: Option<usize>,
    /// 마지막으로 꺼내거나 저장한 칸
    cur: Option<usize>,
}

fn path() -> std::path::PathBuf {
    std::env::var_os("AMMO_FILE").map(Into::into).unwrap_or_else(|| crate::snapshot::save_dir().join("ammo_slots.json"))
}

impl Bank {
    pub fn ensure(&mut self) {
        if self.loaded { return; }
        self.loaded = true;
        self.slots = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice::<Vec<Option<Saved>>>(&b).ok()).unwrap_or_default();
        self.slots.resize(SLOTS, None);
    }
    fn write(&self) -> Result<(), String> {
        let js = serde_json::to_vec(&self.slots).map_err(|e| e.to_string())?;
        let p = path(); let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, js).and_then(|_| std::fs::rename(&tmp, &p)).map_err(|e| format!("탄 저장 파일을 못 썼어요: {e}"))
    }
    pub fn filled(&self) -> usize { self.slots.iter().filter(|s| s.is_some()).count() }
}

pub fn to_saved(e: &Engine, a: &Ammo, name: &str, speed_ms: f32) -> Saved {
    let keys: HashMap<usize, &String> = e.db.ids.iter().map(|(k, v)| (*v, k)).collect();
    let mut cells: Vec<(i32, i32, String)> = a.cells.iter().filter_map(|(&(x, y), t)| keys.get(t).map(|k| (x, y, (*k).clone()))).collect();
    cells.sort();
    Saved { name: name.to_string(), cells, round: a.round, orig: a.orig, speed_ms }
}

/// 저장한 탄 → 쏠 수 있는 탄. 없어진 재질 칸 수도 같이
pub fn to_ammo(e: &Engine, s: &Saved) -> (Ammo, usize) {
    let mut cells = HashMap::new(); let mut lost = 0; let mut rad = 0; let mut mass = 0.0;
    for (x, y, k) in &s.cells {
        match e.db.ids.get(k) { Some(&t) => { cells.insert((*x, *y), t); rad = rad.max(x.abs().max(y.abs())); mass += dens(e, t).min(40.0); } None => lost += 1 }
    }
    (Ammo { n: cells.len(), cells, rad: rad + 1, name: s.name.clone(), mass, round: s.round, orig: s.orig }, lost)
}

/// 발사 설정 안의 '저장한 탄' 칸
pub fn ui(sh: &mut Shooter, ui: &mut egui::Ui, e: &Engine) {
    sh.bank.ensure();
    ui.label(egui::RichText::new(format!("저장한 탄 ({}/{SLOTS})", sh.bank.filled())).strong());
    if let Some(a) = &sh.ammo {
        if sh.bank.name_src != a.name { sh.bank.name_src = a.name.clone(); sh.bank.name = a.name.clone(); }
        ui.horizontal(|ui| {
            ui.label("이름");
            ui.add(egui::TextEdit::singleline(&mut sh.bank.name).desired_width(ui.available_width()).char_limit(40));
        });
        ui.weak("빈 칸을 누르면 지금 등록한 탄을 그 칸에 저장해요 (속도도 같이).");
    } else {
        ui.weak("물체를 한 번 쏘면 그 탄을 빈 칸에 저장할 수 있어요.");
    }
    let sp = ui.spacing().item_spacing.x;
    let bw = ((ui.available_width() - sp * 3.0) / 4.0).floor() - 2.0;
    let (mut save_to, mut load, mut ask) = (None, None, None);
    egui::Grid::new("ammo_bank").spacing([sp, sp]).show(ui, |ui| {
        for k in 0..SLOTS {
            match &sh.bank.slots[k] {
                Some(s) => {
                    let label = format!("{} {}", k + 1, s.name);
                    let b = egui::Button::new(egui::RichText::new(label).size(12.0)).min_size(egui::vec2(bw, 22.0)).truncate().selected(sh.bank.cur == Some(k));
                    let r = ui.add_sized([bw, 22.0], b).on_hover_text(format!("{}번: {}\n입자 {}개 · {:.0} m/s\n클릭: 꺼내서 쏠 탄으로 · 오른쪽 클릭: 지우기", k + 1, s.name, s.cells.len(), s.speed_ms));
                    if r.clicked() { load = Some(k); }
                    if r.secondary_clicked() { ask = Some(k); }
                }
                None => {
                    let b = egui::Button::new(egui::RichText::new(format!("{} 빈칸", k + 1)).size(12.0).weak()).frame(true);
                    let r = ui.add_sized([bw, 22.0], b).on_hover_text(if sh.ammo.is_some() { "클릭: 지금 등록한 탄을 여기에 저장" } else { "비어 있어요. 물체를 한 번 쏴서 탄을 등록하면 저장할 수 있어요." });
                    if r.clicked() { save_to = Some(k); }
                }
            }
            if k % 4 == 3 { ui.end_row(); }
        }
    });
    if let Some(k) = save_to {
        match &sh.ammo {
            Some(a) => {
                let name = if sh.bank.name.trim().is_empty() { a.name.clone() } else { sh.bank.name.trim().to_string() };
                sh.bank.slots[k] = Some(to_saved(e, a, &name, sh.speed_ms));
                match sh.bank.write() { Ok(()) => { sh.bank.cur = Some(k); sh.flash(&format!("{}번 칸에 '{name}'을(를) 저장했어요.", k + 1)); } Err(m) => sh.flash(&m) }
            }
            None => sh.flash("먼저 물체를 한 번 쏴서 탄을 등록하세요."),
        }
    }
    if let Some(k) = load {
        if let Some(s) = sh.bank.slots[k].clone() {
            let (a, lost) = to_ammo(e, &s);
            sh.bank.name_src = a.name.clone(); sh.bank.name = a.name.clone();
            sh.ammo = Some(a); sh.speed_ms = s.speed_ms; sh.bank.cur = Some(k); sh.bank.confirm = None;
            let extra = if lost > 0 { format!(" (지금 없는 재질 {lost}칸은 빠졌어요)") } else { String::new() };
            sh.flash(&format!("{}번 '{}'을(를) 꺼냈어요. 빈 곳을 끌면 이 탄이 {:.0} m/s로 나가요{extra}.", k + 1, s.name, s.speed_ms));
        }
    }
    if let Some(k) = ask { sh.bank.confirm = Some(k); }
    if let Some(k) = sh.bank.confirm {
        let name = sh.bank.slots.get(k).and_then(|s| s.as_ref()).map(|s| s.name.clone());
        match name {
            None => sh.bank.confirm = None,
            Some(n) => { ui.horizontal_wrapped(|ui| {
                ui.colored_label(egui::Color32::from_rgb(255, 170, 60), format!("{}번 '{n}'을(를) 지울까요?", k + 1));
                if ui.button("지우기").clicked() {
                    sh.bank.slots[k] = None; sh.bank.confirm = None;
                    if sh.bank.cur == Some(k) { sh.bank.cur = None; }
                    match sh.bank.write() { Ok(()) => sh.flash(&format!("{}번 칸을 비웠어요.", k + 1)), Err(m) => sh.flash(&m) }
                }
                if ui.button("취소").clicked() { sh.bank.confirm = None; }
            }); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_roundtrip_json() {
        let s = Saved { name: "납+강철".into(), cells: vec![(0, 0, "LEAD".into()), (1, 0, "STEEL".into())], round: false, orig: 0.3, speed_ms: 850.0 };
        let v = vec![Some(s), None];
        let js = serde_json::to_vec(&v).unwrap();
        let back: Vec<Option<Saved>> = serde_json::from_slice(&js).unwrap();
        assert_eq!(back[0].as_ref().unwrap().cells.len(), 2);
        assert!(back[1].is_none());
    }
}
