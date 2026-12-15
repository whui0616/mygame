//! 저장한 탄 (발사 도구). 등록한 탄(모양·재질, 한 덩어리로 붙은 채)과 속도·머리 방향을 이름 붙여 개수 제한 없이 저장하고, 골라서 다시 쏜다.
//! 저장 폴더(snapshot::save_dir)의 ammo_slots.json에 남아 게임을 껐다 켜도 그대로.
//! 사용자 요청(12-15): 칸 수 제한 없이, 이름 붙여 저장, 같은 이름이면 덮어쓸지 묻기. 지우기는 한 번 더 확인.
//! 예전 20칸 파일([탄 또는 null, ...])도 그대로 읽는다 (빈 칸만 빠짐).
use crate::engine::Engine;
use crate::shoot::{dens, Ammo, Shooter};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Serialize, Deserialize, Clone)]
pub struct Saved {
    pub name: String,
    /// (x, y, 재질 키) 머리가 +x를 보는 모양, 무게 중심 기준 칸
    pub cells: Vec<(i32, i32, String)>,
    pub round: bool,
    pub orig: f32,
    pub speed_ms: f32,
    /// 저장한 유닉스 시각(초). 예전 칸 파일에는 없어서 0
    #[serde(default)]
    pub saved_at: u64,
}

#[derive(Default)]
pub struct Bank {
    loaded: bool,
    /// 저장한 탄 (최근 저장이 앞)
    pub list: Vec<Saved>,
    /// 저장할 때 쓸 이름 (등록한 탄이 바뀌면 그 이름으로 다시 채움)
    name: String,
    name_src: String,
    /// 같은 이름이 있어 덮어쓸지 묻는 중인 이름
    confirm_over: Option<String>,
    /// 지우기를 누른 탄 이름 (확인 줄에서 한 번 더 눌러야 지운다)
    confirm: Option<String>,
    /// 마지막으로 꺼내거나 저장한 탄 이름
    cur: Option<String>,
    /// 목록 찾기 글
    find: String,
}

fn path() -> std::path::PathBuf {
    std::env::var_os("AMMO_FILE").map(Into::into).unwrap_or_else(|| crate::snapshot::save_dir().join("ammo_slots.json"))
}

fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }
fn same(a: &str, b: &str) -> bool { a.to_lowercase() == b.to_lowercase() }
/// 찾기용: 소문자, 띄어쓰기 뺌
fn norm(s: &str) -> String { s.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect() }

/// 저장 파일 바이트 → 목록. 예전 20칸 파일의 null(빈 칸)은 빼고, 칸 순서는 그대로 (1번 칸이 앞)
pub fn parse(b: &[u8]) -> Vec<Saved> {
    serde_json::from_slice::<Vec<Option<Saved>>>(b).map(|v| v.into_iter().flatten().collect()).unwrap_or_default()
}

impl Bank {
    pub fn ensure(&mut self) {
        if self.loaded { return; }
        self.loaded = true;
        self.list = std::fs::read(path()).map(|b| parse(&b)).unwrap_or_default();
        // 최근 저장이 앞 (예전 칸은 시각이 없어 칸 순서대로 뒤에)
        self.list.sort_by(|a, b| b.saved_at.cmp(&a.saved_at));
    }
    fn write(&self) -> Result<(), String> {
        let js = serde_json::to_vec(&self.list).map_err(|e| e.to_string())?;
        let p = path(); let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, js).and_then(|_| std::fs::rename(&tmp, &p)).map_err(|e| format!("탄 저장 파일을 못 썼어요: {e}"))
    }
    fn find(&self, n: &str) -> Option<usize> { self.list.iter().position(|s| same(&s.name, n)) }
    /// 이름으로 넣기: 같은 이름이 있으면 지우고 새 것을 맨 앞에
    fn put(&mut self, s: Saved) {
        self.list.retain(|o| !same(&o.name, &s.name));
        self.list.insert(0, s);
    }
}

pub fn to_saved(e: &Engine, a: &Ammo, name: &str, speed_ms: f32) -> Saved {
    let keys: HashMap<usize, &String> = e.db.ids.iter().map(|(k, v)| (*v, k)).collect();
    let mut cells: Vec<(i32, i32, String)> = a.cells.iter().filter_map(|(&(x, y), t)| keys.get(t).map(|k| (x, y, (*k).clone()))).collect();
    cells.sort();
    Saved { name: name.to_string(), cells, round: a.round, orig: a.orig, speed_ms, saved_at: now() }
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
    ui.label(egui::RichText::new(format!("저장한 탄 ({}개)", sh.bank.list.len())).strong());
    let mut save = false;
    if let Some(a) = &sh.ammo {
        if sh.bank.name_src != a.name { sh.bank.name_src = a.name.clone(); sh.bank.name = a.name.clone(); sh.bank.confirm_over = None; }
        let busy = sh.bank.confirm_over.is_some();
        ui.horizontal(|ui| {
            ui.label("이름");
            let bw = 44.0;
            let r = ui.add_enabled(!busy, egui::TextEdit::singleline(&mut sh.bank.name).desired_width((ui.available_width() - bw - 8.0).max(60.0)).char_limit(40));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.add_enabled(!busy, egui::Button::new("저장")).on_hover_text("지금 등록한 탄을 이 이름으로 저장 (속도도 같이). 이름 칸에서 Enter도 돼요.").clicked() || enter) && !busy { save = true; }
        });
    } else {
        ui.weak("물체를 한 번 쏘면 그 탄을 이름 붙여 저장할 수 있어요.");
    }
    if save && let Some(a) = &sh.ammo {
        let n = sh.bank.name.trim().to_string();
        let n = if n.is_empty() { a.name.clone() } else { n };
        sh.bank.name = n.clone();
        if sh.bank.find(&n).is_some() { sh.bank.confirm_over = Some(n); } else { store(sh, e, &n, false); }
    }
    if let Some(n) = sh.bank.confirm_over.clone() {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(egui::Color32::from_rgb(255, 170, 60), format!("'{n}'은(는) 이미 있어요. 덮어쓸까요?"));
            if ui.button(egui::RichText::new("덮어쓰기").color(egui::Color32::from_rgb(255, 120, 100))).clicked() { sh.bank.confirm_over = None; store(sh, e, &n, true); }
            if ui.button("취소").clicked() { sh.bank.confirm_over = None; }
        });
    }
    let (mut load, mut ask) = (None, None);
    if sh.bank.list.is_empty() {
        ui.weak("아직 저장한 탄이 없어요.");
    } else {
        // 찾기: 치는 대로 목록을 거름 (대소문자·띄어쓰기 무시)
        ui.horizontal(|ui| {
            ui.label("찾기");
            let w = (ui.available_width() - 8.0).max(60.0);
            ui.add(egui::TextEdit::singleline(&mut sh.bank.find).hint_text("탄 이름으로 찾기").desired_width(w));
        });
        let f = norm(&sh.bank.find);
        if !f.is_empty() && !sh.bank.list.iter().any(|s| norm(&s.name).contains(&f)) { ui.weak("찾는 이름이 없어요."); }
        egui::ScrollArea::vertical().id_salt("ammo_bank").max_height(180.0).auto_shrink([false, true]).show(ui, |ui| {
            for (k, s) in sh.bank.list.iter().enumerate().filter(|(_, s)| f.is_empty() || norm(&s.name).contains(&f)) {
                let sel = sh.bank.cur.as_deref().is_some_and(|c| same(c, &s.name));
                let b = egui::Button::new(egui::RichText::new(format!("{}  ·  {:.0} m/s", s.name, s.speed_ms)).size(12.0)).min_size(egui::vec2(ui.available_width(), 22.0)).truncate().selected(sel);
                let r = ui.add(b).on_hover_text(format!("{}\n입자 {}개 · {:.0} m/s\n클릭: 꺼내서 쏠 탄으로 · 오른쪽 클릭: 지우기", s.name, s.cells.len(), s.speed_ms));
                if r.clicked() { load = Some(k); }
                if r.secondary_clicked() { ask = Some(s.name.clone()); }
            }
        });
    }
    if let Some(k) = load {
        if let Some(s) = sh.bank.list.get(k).cloned() {
            let (a, lost) = to_ammo(e, &s);
            sh.bank.name_src = a.name.clone(); sh.bank.name = a.name.clone(); sh.bank.confirm_over = None;
            sh.ammo = Some(a); sh.speed_ms = s.speed_ms; sh.bank.cur = Some(s.name.clone()); sh.bank.confirm = None;
            let extra = if lost > 0 { format!(" (지금 없는 재질 {lost}칸은 빠졌어요)") } else { String::new() };
            sh.flash(&format!("'{}'을(를) 꺼냈어요. 빈 곳을 끌면 이 탄이 {:.0} m/s로 나가요{extra}.", s.name, s.speed_ms));
        }
    }
    if let Some(n) = ask { sh.bank.confirm = Some(n); }
    if let Some(n) = sh.bank.confirm.clone() {
        if sh.bank.find(&n).is_none() { sh.bank.confirm = None; } else {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(egui::Color32::from_rgb(255, 170, 60), format!("'{n}'을(를) 지울까요?"));
                if ui.button("지우기").clicked() {
                    sh.bank.list.retain(|s| !same(&s.name, &n)); sh.bank.confirm = None;
                    if sh.bank.cur.as_deref().is_some_and(|c| same(c, &n)) { sh.bank.cur = None; }
                    match sh.bank.write() { Ok(()) => sh.flash(&format!("'{n}'을(를) 지웠어요.")), Err(m) => sh.flash(&m) }
                }
                if ui.button("취소").clicked() { sh.bank.confirm = None; }
            });
        }
    }
}

/// 지금 등록한 탄을 이름으로 저장 (over: 같은 이름을 덮어씀)
fn store(sh: &mut Shooter, e: &Engine, n: &str, over: bool) {
    let Some(a) = &sh.ammo else { sh.flash("먼저 물체를 한 번 쏴서 탄을 등록하세요."); return };
    let s = to_saved(e, a, n, sh.speed_ms);
    sh.bank.put(s);
    match sh.bank.write() {
        Ok(()) => { sh.bank.cur = Some(n.to_string()); sh.flash(&format!("'{n}'{}", if over { "에 덮어썼어요." } else { "(으)로 저장했어요." })); }
        Err(m) => sh.flash(&m),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_roundtrip_json() {
        let s = Saved { name: "납+강철".into(), cells: vec![(0, 0, "LEAD".into()), (1, 0, "STEEL".into())], round: false, orig: 0.3, speed_ms: 850.0, saved_at: 5 };
        let js = serde_json::to_vec(&vec![s]).unwrap();
        let back = parse(&js);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].cells.len(), 2);
        assert_eq!(back[0].saved_at, 5);
    }
    #[test]
    fn old_slot_file_reads() {
        // 예전 20칸 파일: 시각 없음, 빈 칸은 null
        let old = br#"[null,{"name":"a","cells":[[0,0,"LEAD"]],"round":false,"orig":0.0,"speed_ms":400.0},null]"#;
        let v = parse(old);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "a");
        assert_eq!(v[0].saved_at, 0);
    }
}
