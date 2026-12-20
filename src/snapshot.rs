// 저장·불러오기, 되돌리기, 시간 조절.
// - 되돌리기: 그리기·지우기·불러오기 직전에 입자 버퍼 A를 GPU 안에서 복사해 둔다 (Ctrl+Z / Ctrl+Y).
// - 저장 파일(.shard): 머리말 "SHARDLAB" + 판 번호 + JSON 메타 + deflate(미리보기 RGB, 입자 상태 원본).
//   입자 상태는 버퍼 A 그대로(입자당 vec4 8개)라 결합·덩어리·온도·내구가 모두 남는다.
//   재질 번호는 저장할 때의 재질 키 목록으로 다시 맞추므로 재질 표가 바뀌어도 읽힌다.
// - 시간 조절: 속도 0.1~100%. 프레임마다 세부 단계를 속도만큼 나눠 돌린다 (슬로모션).
use crate::engine::{Engine, GpuSnap, MAX_SUB};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 8] = b"SHARDLAB";
const VER: u32 = 1;
pub const EXT: &str = "shard";
/// 예전 저장 칸(slot1~12.shard) 수. 새 방식에서는 "N번 칸.shard"로 이름을 바꿔 옮긴다
const OLD_SLOTS: usize = 12;
/// 이름 글자 수 한도
const NAME_MAX: usize = 60;
const UNDO_MAX: usize = 12;

#[derive(Serialize, Deserialize, Clone)]
pub struct Meta {
    pub w: u32,
    pub h: u32,
    /// 저장한 칸 수 (죽은 칸 포함, 결합 번호가 그대로 맞도록)
    pub hw: u32,
    pub alive: u32,
    pub group_seq: f32,
    /// 재질 번호 → 재질 키 (assets/mats.json의 ids)
    pub mats: Vec<String>,
    pub grav_dir: f32,
    pub edge_mode: i32,
    pub sub_steps: u32,
    #[serde(default)]
    pub speed: f32,
    /// 유닉스 시각(초)
    pub saved_at: u64,
    pub tw: u32,
    pub th: u32,
    /// 구역 벽 칸 (circuit.rs) 가로·세로. 0이면 없음
    #[serde(default)]
    pub ww: u32,
    #[serde(default)]
    pub wh: u32,
}

fn mat_keys(e: &Engine) -> Vec<String> {
    let mut v = vec![String::new(); e.db.mats.len()];
    for (k, &i) in &e.db.ids { if i < v.len() { v[i] = k.clone(); } }
    v
}

/// 읽어 온 상태에서 미리보기 그림 (재질 색, 반 크기)
fn thumb(e: &Engine, tw: u32, th: u32) -> Vec<u8> {
    let mut img = vec![0u8; (tw * th * 3) as usize];
    for p in img.chunks_mut(3) { p.copy_from_slice(&[14, 16, 22]); }
    let (sx, sy) = (tw as f32 / e.w as f32, th as f32 / e.h as f32);
    for s in 0..e.rb.n {
        let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
        let p = e.rb.data[s * 8];
        let (x, y) = ((p[0] * sx) as i32, (p[1] * sy) as i32);
        if x < 0 || y < 0 || x >= tw as i32 || y >= th as i32 { continue; }
        let c = e.db.mats.get(q[0] as usize).map(|m| m.c).unwrap_or([255, 0, 255]);
        let i = (y as u32 * tw + x as u32) as usize * 3;
        img[i..i + 3].copy_from_slice(&c);
    }
    img
}

/// 지금 상태를 파일 바이트로
pub fn encode(e: &mut Engine, speed: f32) -> Vec<u8> {
    e.sync_spawns();
    e.read_sync();
    encode_cpu(e, speed)
}

/// GPU를 건드리지 않고 마지막으로 읽어 둔 입자 상태(rb)로 파일 바이트를 만든다 (그래픽 장치가 끊긴 뒤 복구용, gpu_guard.rs)
pub fn encode_cpu(e: &Engine, speed: f32) -> Vec<u8> {
    let hw = e.rb.n.min(e.high_water as usize);
    let (tw, th) = (e.w / 2, e.h / 2);
    let meta = Meta {
        w: e.w, h: e.h, hw: hw as u32, alive: e.rb.alive as u32, group_seq: e.group_seq, mats: mat_keys(e),
        grav_dir: e.grav_dir, edge_mode: e.edge_mode, sub_steps: e.sub_steps, speed,
        saved_at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0), tw, th,
        ww: e.circuit.ww, wh: e.circuit.wh,
    };
    let js = serde_json::to_vec(&meta).unwrap();
    let mut out = Vec::with_capacity(hw * 16 + 4096);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VER.to_le_bytes());
    out.extend_from_slice(&(js.len() as u32).to_le_bytes());
    out.extend_from_slice(&js);
    let mut z = flate2::write::DeflateEncoder::new(out, flate2::Compression::fast());
    z.write_all(&thumb(e, tw, th)).unwrap();
    z.write_all(bytemuck::cast_slice(&e.rb.data[..hw * 8])).unwrap();
    z.write_all(&e.circuit.walls).unwrap();
    z.finish().unwrap()
}

fn header(b: &[u8]) -> Result<(Meta, &[u8]), String> {
    if b.len() < 16 || &b[..8] != MAGIC { return Err("파편 실험실 저장 파일이 아니에요.".into()); }
    let ver = u32::from_le_bytes(b[8..12].try_into().unwrap());
    if ver > VER { return Err(format!("더 새 판({ver})에서 저장한 파일이에요. 게임을 업데이트해 주세요.")); }
    let n = u32::from_le_bytes(b[12..16].try_into().unwrap()) as usize;
    if b.len() < 16 + n { return Err("파일이 잘려 있어요.".into()); }
    let meta: Meta = serde_json::from_slice(&b[16..16 + n]).map_err(|_| "저장 정보를 읽지 못했어요.".to_string())?;
    Ok((meta, &b[16 + n..]))
}

/// 미리보기만 읽기 (저장 칸 목록용)
pub fn peek(b: &[u8]) -> Result<(Meta, Vec<u8>), String> {
    let (meta, body) = header(b)?;
    let mut img = vec![0u8; (meta.tw * meta.th * 3) as usize];
    flate2::read::DeflateDecoder::new(body).read_exact(&mut img).map_err(|_| "미리보기가 깨졌어요.".to_string())?;
    Ok((meta, img))
}

/// 파일 바이트를 읽어 세계에 넣는다. 돌려주는 값: 알림 글
pub fn decode(e: &mut Engine, b: &[u8]) -> Result<(Meta, String), String> {
    let (meta, body) = header(b)?;
    if meta.w != e.w || meta.h != e.h { return Err(format!("화면 크기가 달라요 (파일 {}×{}, 지금 {}×{}).", meta.w, meta.h, e.w, e.h)); }
    let mut raw = Vec::new();
    flate2::read::DeflateDecoder::new(body).read_to_end(&mut raw).map_err(|_| "저장 내용이 깨졌어요.".to_string())?;
    let skip = (meta.tw * meta.th * 3) as usize;
    let need = meta.hw as usize * 128;
    if raw.len() < skip + need { return Err("저장 내용이 잘려 있어요.".into()); }
    let mut data: Vec<[f32; 4]> = bytemuck::pod_collect_to_vec(&raw[skip..skip + need]);
    // 재질 번호 다시 맞추기
    let map: Vec<usize> = meta.mats.iter().map(|k| e.db.ids.get(k).copied().unwrap_or(0)).collect();
    let same = map.iter().enumerate().all(|(i, &j)| i == j || meta.mats[i].is_empty());
    let holds = [e.db.ids.get("MOLTEN"), e.db.ids.get("VAPOR"), e.db.ids.get("FROZEN")].map(|x| x.copied().unwrap_or(usize::MAX));
    let mut lost = 0usize;
    if !same {
        for s in 0..meta.hw as usize {
            let q = &mut data[s * 8 + 1];
            let t = q[0].round() as usize;
            if t == 0 { continue; }
            let nt = map.get(t).copied().unwrap_or(0);
            if nt == 0 { lost += 1; data[s * 8] = [0.0; 4]; data[s * 8 + 1] = [0.0; 4]; data[s * 8 + 2] = [0.0; 4]; continue; }
            q[0] = nt as f32;
            if holds.contains(&nt) { let a = q[3].round() as usize; if a > 0 { q[3] = map.get(a).copied().unwrap_or(0) as f32; } }
        }
    }
    e.load_state(&data, meta.group_seq);
    let nw = (meta.ww * meta.wh) as usize;
    if nw > 0 && meta.ww == e.circuit.ww && meta.wh == e.circuit.wh && raw.len() >= skip + need + nw { set_walls(e, &raw[skip + need..skip + need + nw]); }
    e.grav_dir = meta.grav_dir; e.edge_mode = meta.edge_mode;
    if meta.sub_steps >= 4 { e.sub_steps = meta.sub_steps.min(MAX_SUB as u32); }
    let mut msg = format!("입자 {}개를 불러왔어요.", e.rb.alive);
    if lost > 0 { msg += &format!(" 이 판에 없는 재질 입자 {lost}개는 뺐어요."); }
    Ok((meta, msg))
}

/// 저장 칸 폴더: 실행 파일 옆 saves/, 못 쓰면 %APPDATA%\shardlab\saves
/// (한 번 정하면 그대로 씀: 저장 창이 매 프레임 불러도 시험 파일을 다시 쓰지 않게)
pub fn save_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(find_save_dir).clone()
}
fn find_save_dir() -> PathBuf {
    let near = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("saves")));
    if let Some(d) = near && std::fs::create_dir_all(&d).is_ok() && std::fs::metadata(&d).is_ok_and(|m| !m.permissions().readonly()) {
        let probe = d.join(".w"); if std::fs::write(&probe, b"").is_ok() { let _ = std::fs::remove_file(probe); return d; }
    }
    let base = std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))).unwrap_or_else(|| ".".into());
    let d = base.join("shardlab").join("saves");
    let _ = std::fs::create_dir_all(&d);
    d
}
fn named_path(n: &str) -> PathBuf { save_dir().join(format!("{n}.{EXT}")) }

/// 저장 이름 다듬기: 윈도우 파일 이름에 못 쓰는 글자는 _로, 앞뒤 공백·끝 점 빼기, 예약 이름(CON 등) 피하기
pub fn clean_name(s: &str) -> String {
    let mut n: String = s.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c }).take(NAME_MAX).collect();
    n = n.trim().trim_end_matches(['.', ' ']).trim().to_string();
    let up = n.to_uppercase();
    let base = up.split('.').next().unwrap_or("");
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&base) || ((base.starts_with("COM") || base.starts_with("LPT")) && base.len() == 4 && base.as_bytes()[3].is_ascii_digit());
    if reserved { n.push('_'); }
    n
}

/// 예전 번호 칸(slotK.shard)을 이름 붙인 저장("K번 칸.shard")으로 옮긴다. 이미 같은 이름이 있으면 그대로 둔다
fn migrate_slots(dir: &Path) {
    for k in 1..=OLD_SLOTS {
        let old = dir.join(format!("slot{k}.{EXT}"));
        let new = dir.join(format!("{k}번 칸.{EXT}"));
        if old.exists() && !new.exists() { let _ = std::fs::rename(&old, &new); }
    }
}

/// 저장 폴더의 .shard 파일 (이름, 경로)
fn list_saves(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd.filter_map(|d| d.ok()).map(|d| d.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case(EXT)))
        .filter_map(|p| p.file_stem().map(|s| (s.to_string_lossy().into_owned(), p.clone())))
        .collect()
}

/// 구역 벽 칸을 통째로 바꾼다 (바뀐 칸만 다시 올라간다)
fn set_walls(e: &mut Engine, w: &[u8]) {
    let ww = e.circuit.ww.max(1);
    for (i, &t) in w.iter().enumerate().take(e.circuit.walls.len()) { if e.circuit.walls[i] != t { e.circuit.set_wall(i as u32 % ww, i as u32 / ww, t); } }
}

// ---- 되돌리기 기록
#[derive(Default)]
pub struct History { undo: VecDeque<(GpuSnap, Vec<u8>)>, redo: Vec<(GpuSnap, Vec<u8>)> }
fn snap(e: &mut Engine) -> (GpuSnap, Vec<u8>) { (e.snap_gpu(), e.circuit.walls.clone()) }
fn restore(e: &mut Engine, s: &(GpuSnap, Vec<u8>)) { e.restore_gpu(&s.0); set_walls(e, &s.1); }
impl History {
    /// 바꾸기 직전에 부른다
    pub fn push(&mut self, e: &mut Engine) {
        self.redo.clear();
        self.undo.push_back(snap(e));
        while self.undo.len() > UNDO_MAX { self.undo.pop_front(); }
    }
    pub fn undo(&mut self, e: &mut Engine) -> bool {
        let Some(s) = self.undo.pop_back() else { return false };
        self.redo.push(snap(e));
        restore(e, &s);
        true
    }
    pub fn redo(&mut self, e: &mut Engine) -> bool {
        let Some(s) = self.redo.pop() else { return false };
        self.undo.push_back(snap(e));
        restore(e, &s);
        true
    }
}

// ---- 시간 조절
/// 속도 0.001~100% (0.1% 미만은 0.001% 단위, 1% 미만은 0.01% 단위, 그 위는 0.1% 단위). 100%보다 빠른 재생은 없다 (단계가 거칠어지므로).
/// - 100% 미만(슬로모션): 화면 프레임마다 세부 단계 수는 그대로 두고 세부 단계 하나의 시간 간격 dt를 속도만큼 줄인다.
///   같은 게임 시간을 100/속도 배 많은 단계로 계산하므로 느리게 볼수록 더 정밀해진다 (10%면 10배, 1%면 100배).
///   1%보다 느리면 단계 간격은 1%의 것으로 두고 화면 프레임당 단계 수를 줄인다 (f32 정밀도 한계, slow 참고).
/// - 100%: dt=1, 보통 세부 단계.
/// 공기·방사선 마당은 게임 시간이 한 프레임만큼 찰 때마다 한 번 돈다.
/// step_speed: F(한 칸)를 누르고 있는 동안 쓰는 속도(%). 화면 프레임마다 이 속도로 이어서 진행한다
/// gate_*: 느린 속도(SPEED_GATE 미만)에서 손으로 한 번에 SPEED_GATE 이상으로 올리지 못하게 막는 잠금.
/// 막히면 바로 아래(9.9%)에서 멈추고, 손을 뗀 뒤 GATE_WIN초 안에 한 번 더 올리면 그때 넘어간다
/// (실수로 바를 건드려 100%로 뛰면 부하가 몰려 그래픽 장치가 끊겼음, 사용자 요청 12-16)
pub struct TimeCtl { pub speed: f32, pub step_speed: f32, acc: f32, air_acc: f32, gate_pending: bool, gate_armed: Option<std::time::Instant>,
    /// 빠른 탄 때문에 엔진이 DT_MIN 한 단계를 몇으로 쪼갤지 (Engine::fine_split). slow가 쪼갠 조각을 여러 화면 프레임에 나눠 돌린다
    pub fine: u32 }
impl Default for TimeCtl { fn default() -> Self { TimeCtl { speed: 100.0, step_speed: 1.0, acc: 0.0, air_acc: 0.0, gate_pending: false, gate_armed: None, fine: 1 } } }
pub const SPEED_MIN: f32 = 0.001;
/// 위 막대의 미세 슬라이드(SPEED_MIN~이 값 %)와 보통 슬라이드(0~100%)의 경계
pub const SPEED_FINE: f32 = 0.1;
/// 이 속도(%) 미만에서 이 이상으로 올리려면 한 번 더 눌러야 한다
pub const SPEED_GATE: f32 = 10.0;
/// 막힌 뒤 손을 떼고 다시 누르면 넘어가는 시간(초)
const GATE_WIN: f32 = 4.0;
/// 세부 단계 시간 간격의 하한 (속도 1%에 해당)
pub const DT_MIN: f32 = 0.01;
/// 0.1% 미만은 0.001% 단위, 1% 미만은 0.01% 단위, 그 위는 0.1% 단위로 반올림
fn snap_speed(v: f32) -> f32 { if v < 0.0995 { (v * 1000.0).round() / 1000.0 } else if v < 0.995 { (v * 100.0).round() / 100.0 } else { (v * 10.0).round() / 10.0 } }
const LADDER: [f32; 19] = [0.0, 0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 50.0, 75.0, 100.0];
impl TimeCtl {
    pub fn set(&mut self, v: f32) { self.speed = if v <= 0.0 { 0.0 } else { snap_speed(v).clamp(SPEED_MIN, 100.0) }; }
    /// 손으로 바꾸는 속도(바·숫자 칸·100% 버튼·= 키): SPEED_GATE 미만에서 그 이상으로 가려면 한 번 더.
    /// 처음엔 SPEED_GATE 바로 아래에서 멈추고, 손을 뗀 뒤(gate_tick) GATE_WIN초 안에 다시 올리면 넘어간다
    pub fn ui_set(&mut self, v: f32) {
        let up = self.speed < SPEED_GATE && snap_speed(v.max(0.0)) >= SPEED_GATE;
        if up && !self.gate_open() {
            self.set(SPEED_GATE - 0.1);
            self.gate_pending = true;
            self.gate_armed = None;
            return;
        }
        if up { self.gate_armed = None; self.gate_pending = false; }
        self.set(v);
    }
    /// 막힌 뒤 한 번 더 누르면 넘어가는 중인지
    fn gate_open(&self) -> bool { !self.gate_pending && self.gate_armed.is_some_and(|t| t.elapsed().as_secs_f32() < GATE_WIN) }
    /// 매 프레임: 막힌 조작에서 손(마우스)을 떼면 다음 한 번을 열어 둔다. 시간이 지나면 다시 잠근다
    pub fn gate_tick(&mut self, pointer_down: bool) {
        if self.gate_pending && !pointer_down { self.gate_pending = false; self.gate_armed = Some(std::time::Instant::now()); }
        if self.gate_armed.is_some_and(|t| t.elapsed().as_secs_f32() >= GATE_WIN) { self.gate_armed = None; }
        if self.speed >= SPEED_GATE { self.gate_pending = false; self.gate_armed = None; }
    }
    /// 잠금 표시용: (막혀서 손 떼기 기다림, 열려 있으면 남은 초)
    pub fn gate_state(&self) -> (bool, Option<f32>) {
        (self.gate_pending, self.gate_armed.map(|t| (GATE_WIN - t.elapsed().as_secs_f32()).max(0.0)))
    }
    /// 이번 프레임: (세부 단계 수, 시간 간격)
    pub fn steps(&mut self, base: u32, running: bool) -> (u32, f32) {
        if !running || self.speed <= 0.0 { self.acc = 0.0; return (0, 1.0); }
        if self.speed < 100.0 { return self.slow(base, self.speed); }
        self.acc += base as f32 * self.speed / 100.0;
        let n = self.acc.floor();
        self.acc -= n;
        ((n as u32).min(base * 2), 1.0)
    }
    /// F를 누르고 있는 프레임: (세부 단계 수, 시간 간격). 지금 속도와 F 속도 중 느린 쪽
    pub fn step_frame(&mut self, base: u32) -> (u32, f32) {
        let sp = if self.speed > 0.0 { self.speed.min(self.step_speed) } else { self.step_speed };
        if sp >= 100.0 { self.acc = 0.0; return (base, 1.0); }
        self.slow(base, sp)
    }
    /// 슬로모션 한 프레임. 세부 단계 간격은 DT_MIN(1%)까지만 줄인다: 그보다 잘게 나누면 위치(f32)에 더하는 이동량이
    /// 소수점 정밀도 아래로 떨어져 물체가 덜 움직인다 (0.01%에서 돌이 거의 안 떨어졌음).
    /// 그보다 느리면 간격은 DT_MIN 그대로 두고 화면 프레임마다 단계 수를 줄인다 (나머지는 다음 프레임으로 넘김).
    fn slow(&mut self, base: u32, sp: f32) -> (u32, f32) {
        let r = (sp / 100.0).clamp(SPEED_MIN / 100.0, 1.0);
        if r >= DT_MIN { self.acc = 0.0; return (base, r); }
        // 한 화면에 한 단계도 안 되는 아주 느린 속도(0.001%면 약 20~40프레임에 한 단계): 빠른 탄이 있으면 엔진이 그 한 단계를 어차피 fine개로 쪼개므로,
        // 몰아서 돌리지 않고 쪼갠 조각을 화면마다 나눠 돌린다 (계산 간격은 같고 화면만 부드러워진다)
        let rate = base as f32 * r / DT_MIN;
        let f = if rate < 1.0 { self.fine.max(1) as f32 } else { 1.0 };
        self.acc += rate;
        let n = (self.acc * f + 1e-3).floor();
        self.acc = (self.acc - n / f).max(0.0);
        (n as u32, DT_MIN / f)
    }
    /// - / = 키: 눈금 사다리를 한 칸씩
    pub fn nudge(&mut self, up: bool) {
        let s = self.speed;
        let v = if up { LADDER.iter().copied().find(|&x| x > s + 1e-4).unwrap_or(100.0) } else { LADDER.iter().rev().copied().find(|&x| x < s - 1e-4).unwrap_or(0.0) };
        self.ui_set(v);
    }
    /// 세부 단계 n번을 시간 간격 dt로 돌린다. 0이면 움직이지 않고, 도구만 쓰는 중이면 멈춘 채 도구만 적용한다.
    pub fn run(&mut self, e: &mut Engine, n: u32, dt: f32) {
        if n == 0 { let tool = e.op.tool != 0; e.air_due = false; e.frame(false, tool); e.air_due = true; return; }
        let base = e.sub_steps.max(1);
        let mut left = n;
        e.dt = dt;
        while left > 0 {
            let c = left.min(MAX_SUB as u32);
            self.air_acc += c as f32 * dt / base as f32;
            e.air_due = self.air_acc >= 0.999;
            if e.air_due { self.air_acc = (self.air_acc - 1.0).max(0.0); }
            e.sub_steps = c;
            e.frame(true, false);
            left -= c;
        }
        e.sub_steps = base; e.dt = 1.0; e.air_due = true;
    }
}

// ---- 화면: 저장 창, 단축키, 위 막대 버튼
// 저장은 이름 붙여 저장 폴더에 개수 제한 없이 (이름.shard). 같은 이름이면 덮어쓸지 한 번 묻는다.
enum Act { Undo, Redo, Scene(usize), Reset, SaveNamed(String, bool), LoadSaved(PathBuf, String), DelSaved(PathBuf), SaveFile, OpenFile, LoadPath(PathBuf) }

struct SaveView { name: String, path: PathBuf, mtime: Option<std::time::SystemTime>, meta: Option<Meta>, tex: Option<egui::TextureHandle>, err: Option<String> }
impl SaveView {
    /// 최근 순 정렬 기준 (저장 시각, 못 읽으면 파일 고친 시각)
    fn when_key(&self) -> u64 {
        self.meta.as_ref().map(|m| m.saved_at).unwrap_or_else(|| self.mtime.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0))
    }
}

#[derive(Default)]
pub struct SaveLab {
    pub hist: History,
    pub time: TimeCtl,
    open: bool,
    acts: Vec<Act>,
    /// 내 저장 목록 (최근 순). None이면 창을 그릴 때 다시 읽는다
    saves: Option<Vec<SaveView>>,
    msg: Option<(String, std::time::Instant)>,
    last_path: Option<PathBuf>,
    /// 저장할 이름 칸
    name: String,
    /// 다음 그릴 때 이름 칸에 커서를 넣는다 (Ctrl+S)
    focus_name: bool,
    /// 불러오기 찾기 글 (내 저장·기본 장면을 같이 거름)
    find: String,
    /// 다음 그릴 때 찾기 칸에 커서를 넣는다 (Ctrl+F)
    focus_find: bool,
    /// 같은 이름이 있어 덮어쓸지 묻는 중인 이름
    confirm_over: Option<String>,
    /// 지우기를 한 번 누른 저장 (한 번 더 눌러야 지운다)
    confirm_del: Option<PathBuf>,
    /// 기본 장면 목록 (main이 처음에 채운다): (이름, 못 쓰면 빠진 재질)
    pub scenes: Vec<(&'static str, Option<String>)>,
    /// main이 불러올 기본 장면 (저장 창에서 고르거나 리셋)
    pub scene_req: Option<usize>,
    /// 재시작: 게임을 켰을 때의 처음 화면으로 (아직 불러오거나 저장한 게 없을 때)
    pub start_req: bool,
    /// 리셋(Ctrl+R)으로 돌아갈 곳: 마지막으로 불러오거나 저장한 것
    reset_src: Option<Src>,
    /// 그래픽 장치가 끊겨 다시 켜졌고 복구 파일을 불러오는 중 (불러온 뒤 안내 글)
    pub recovered: bool,
    /// 불러온 SVG·그림 파일 (main이 벡터 그림 놓기·밑그림으로 가져감)
    pub vec_in: Option<PathBuf>,
}

#[derive(Clone)]
enum Src { Scene(usize), File(PathBuf) }

impl SaveLab {
    pub fn flash(&mut self, s: impl Into<String>) { self.msg = Some((s.into(), std::time::Instant::now())); }
    /// 파일 하나를 불러오게 줄 세운다 (다음 apply에서, 불러온 뒤 일시정지)
    pub fn load_path(&mut self, p: PathBuf) { self.acts.push(Act::LoadPath(p)); }
    pub fn is_open(&self) -> bool { self.open }
    fn open_win(&mut self) { self.open = true; self.saves = None; self.focus_name = true; self.confirm_over = None; self.confirm_del = None; }

    /// 단축키 (다른 도구보다 먼저 불러서 Ctrl 조합 키를 가져간다)
    pub fn input(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        ctx.input_mut(|i| {
            use egui::{Key, Modifiers as M};
            if i.consume_key(M::COMMAND, Key::Z) { self.acts.push(Act::Undo); }
            if i.consume_key(M::COMMAND, Key::Y) || i.consume_key(M::COMMAND | M::SHIFT, Key::Z) { self.acts.push(Act::Redo); }
            if i.consume_key(M::COMMAND, Key::S) { self.open_win(); }
            // Ctrl+F: 저장 창을 열고(열려 있으면 그대로) 불러오기 찾기 칸으로
            if i.consume_key(M::COMMAND, Key::F) { if !self.open { self.open_win(); } self.focus_name = false; self.focus_find = true; }
            if i.consume_key(M::COMMAND, Key::O) { self.acts.push(Act::OpenFile); }
            if i.consume_key(M::COMMAND, Key::R) || i.consume_key(M::NONE, Key::F5) { self.acts.push(Act::Reset); }
            if !typing {
                if i.consume_key(M::NONE, Key::Minus) { self.time.nudge(false); }
                if i.consume_key(M::NONE, Key::Equals) || i.consume_key(M::SHIFT, Key::Plus) || i.consume_key(M::NONE, Key::Plus) { self.time.nudge(true); }
            }
            // Esc: 덮어쓰기·지우기 확인 중이면 그것만 취소, 아니면 창 닫기
            if self.open && i.consume_key(M::NONE, Key::Escape) {
                if self.confirm_over.is_some() || self.confirm_del.is_some() { self.confirm_over = None; self.confirm_del = None; } else { self.open = false; }
            }
            for f in &i.raw.dropped_files { let p = f.path(); if !p.as_os_str().is_empty() { self.acts.push(Act::LoadPath(p.to_path_buf())); } }
        });
    }

    /// 위 막대의 재생 속도 칸 (되돌리기·저장은 단축키로: Ctrl+Z · Ctrl+Y · Ctrl+S · Ctrl+O)
    pub fn speed_bar(&mut self, ui: &mut egui::Ui) {
        let tip = "슬로모션은 느릴수록 계산을 더 잘게 나눠서 더 정밀해져요 (10%면 10배, 1% 이하는 100배 촘촘히).\n- / = 키: 0.001·0.002·0.005·0.01·0.02·0.05·0.1·0.2·0.5·1·2·5·10·20·30·50·75·100%";
        // 슬라이드 둘이 같은 속도 하나를 바꾼다: 미세(0.001~0.1%)와 보통(0~100%). 둘 다 낮은 쪽이 넓은 로그 눈금이고, 지금 속도가 들어 있는 쪽 이름이 밝다
        let s = self.time.speed; let in_fine = s > 0.0 && s <= SPEED_FINE;
        let name = |t: &str, on: bool| egui::RichText::new(t).size(12.0).color(if on { egui::Color32::from_rgb(120, 200, 255) } else { egui::Color32::from_gray(140) });
        ui.label(name("0.001~0.1%", in_fine)).on_hover_text(tip);
        ui.spacing_mut().slider_width = 170.0;
        let mut v = s.clamp(SPEED_MIN, SPEED_FINE);
        let r = ui.add(egui::Slider::new(&mut v, SPEED_MIN..=SPEED_FINE).logarithmic(true).show_value(false)).on_hover_text(tip);
        // 범위 밖(더 빠름·멈춤)일 때는 손잡이가 끝에 있어서, 그 자리를 그대로 눌러도 먹게 한다
        if r.changed() || (r.is_pointer_button_down_on() && !in_fine) { self.time.ui_set(v); }
        ui.label(name("0~100%", !in_fine)).on_hover_text(tip);
        ui.spacing_mut().slider_width = 260.0;
        let mut v = self.time.speed;
        let r = ui.add(egui::Slider::new(&mut v, 0.0..=100.0).logarithmic(true).smallest_positive(SPEED_FINE as f64).show_value(false)).on_hover_text(tip);
        if r.changed() { self.time.ui_set(v); }
        let dec = |x: f32| if x < SPEED_FINE { (0.001, 3) } else if x < 1.0 { (0.01, 2) } else { (0.1, 1) };
        let mut d = self.time.speed; let (ds, dd) = dec(d);
        if ui.add(egui::DragValue::new(&mut d).range(0.0..=100.0).speed(ds).max_decimals(3).min_decimals(dd).suffix("%")).on_hover_text(tip).changed() { self.time.ui_set(d); }
        if ui.small_button("100%").clicked() { self.time.ui_set(100.0); }
        self.gate_ui(ui, &r);
        // 맵 재시작: Ctrl+R / F5와 같다 (마지막으로 불러오거나 저장한 상태로)
        if ui.button("재시작").on_hover_text("마지막으로 불러오거나 저장한 상태로 되돌려요 (Ctrl+R / F5). Ctrl+Z로 다시 돌아갈 수 있어요.").clicked() { self.acts.push(Act::Reset); }
        // 저장 창 (Ctrl+S와 같다): 이름 붙여 저장, 내 저장 목록, 기본 장면, 파일 열기
        if ui.button("저장").on_hover_text("저장·불러오기 창 (Ctrl+S): 이름 적고 Enter로 저장, 내 저장 목록, 기본 장면, 파일 열기").clicked() { if self.open { self.open = false; } else { self.open_win(); } }
        let mut f = self.time.step_speed; let (fs, fd) = dec(f);
        if ui.add(egui::DragValue::new(&mut f).range(SPEED_MIN..=100.0).speed(fs).max_decimals(3).min_decimals(fd).prefix("F ").suffix("%")).on_hover_text("F(한 칸)를 누르고 있는 동안의 속도. 누르는 동안 매 프레임 이 속도로 부드럽게 이어서 가고, 떼면 멈춰요. 지금 속도가 더 느리면 그 속도를 써요.").changed() { self.time.step_speed = snap_speed(f).clamp(SPEED_MIN, 100.0); }
    }

    /// 10% 잠금 표시: 느린 속도일 때 바 위 10% 자리에 주황 금, 막히면 안내 글
    fn gate_ui(&mut self, ui: &mut egui::Ui, bar: &egui::Response) {
        let down = ui.input(|i| i.pointer.any_down());
        self.time.gate_tick(down);
        if self.time.speed >= SPEED_GATE { return; }
        let orange = egui::Color32::from_rgb(255, 170, 60);
        // 보통 슬라이드의 10% 자리 (로그 눈금 0.1~100%, 왼쪽 끝은 0: 손잡이 반지름만큼 안쪽에서 비례)
        let h = ui.spacing().interact_size.y; let rad = h / 2.5;
        let (x0, x1) = (bar.rect.left() + rad, bar.rect.left() + ui.spacing().slider_width - rad);
        let t = ((SPEED_GATE / SPEED_FINE).ln() / (100.0 / SPEED_FINE).ln()).clamp(0.0, 1.0);
        let x = x0 + (x1 - x0) * t; let cy = bar.rect.top() + h / 2.0;
        let (pending, open) = self.time.gate_state();
        let col = if open.is_some() { egui::Color32::from_rgb(120, 220, 120) } else { orange };
        ui.painter().line_segment([egui::pos2(x, cy - h * 0.45), egui::pos2(x, cy + h * 0.45)], egui::Stroke::new(2.0, col));
        let tip = "느린 속도(10% 미만)에서 실수로 바를 건드려 갑자기 빨라지면 부하가 몰려 꺼질 수 있어서 잠가 뒀어요.\n10% 위로 올리면 처음엔 9.9%에서 멈추고, 손을 뗀 뒤 4초 안에 한 번 더 올리면(바·숫자 칸·100% 버튼·= 키) 넘어가요.";
        let (txt, c) = if pending { ("10%↑ 잠김: 손 떼고 한 번 더".to_string(), orange) }
            else if let Some(s) = open { (format!("한 번 더 올리면 10%↑ ({:.0}초)", s.ceil()), egui::Color32::from_rgb(120, 220, 120)) }
            else { ("10%↑ 잠김".to_string(), egui::Color32::from_gray(150)) };
        ui.label(egui::RichText::new(txt).color(c).size(12.0)).on_hover_text(tip);
        if open.is_some() { ui.ctx().request_repaint_after(std::time::Duration::from_millis(250)); }
    }

    /// 저장 폴더를 다시 읽는다 (바뀌지 않은 파일의 미리보기는 그대로 씀)
    fn refresh_saves(&mut self, ctx: &egui::Context) {
        let dir = save_dir();
        migrate_slots(&dir);
        let mut old: std::collections::HashMap<PathBuf, SaveView> = self.saves.take().unwrap_or_default().into_iter().map(|v| (v.path.clone(), v)).collect();
        let mut v: Vec<SaveView> = list_saves(&dir).into_iter().map(|(name, path)| {
            let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            if let Some(o) = old.remove(&path) && o.mtime == mtime && mtime.is_some() { return SaveView { name, ..o }; }
            match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| peek(&b)) {
                Ok((m, img)) => {
                    let ci = egui::ColorImage::from_rgb([m.tw as usize, m.th as usize], &img);
                    let tex = ctx.load_texture(format!("save:{}", path.display()), ci, egui::TextureOptions::LINEAR);
                    SaveView { name, path, mtime, meta: Some(m), tex: Some(tex), err: None }
                }
                Err(e) => SaveView { name, path, mtime, meta: None, tex: None, err: Some(e) },
            }
        }).collect();
        v.sort_by(|a, b| b.when_key().cmp(&a.when_key()).then_with(|| a.name.cmp(&b.name)));
        self.saves = Some(v);
    }

    /// 저장 버튼·Enter: 같은 이름이 있으면 먼저 묻는다
    fn try_save(&mut self) {
        let mut n = clean_name(&self.name);
        if n.is_empty() {
            // 이름을 비우면 "저장 N" (비어 있는 가장 작은 번호)
            n = (1..).map(|k| format!("저장 {k}")).find(|c| !self.has_name(c)).unwrap();
        }
        self.name = n.clone();
        if self.has_name(&n) { self.confirm_over = Some(n); } else { self.acts.push(Act::SaveNamed(n, false)); }
    }
    /// 같은 이름 저장이 있는지 (윈도우는 대소문자를 안 가리므로 여기서도 안 가림)
    fn has_name(&self, n: &str) -> bool {
        let l = n.to_lowercase();
        self.saves.as_ref().is_some_and(|v| v.iter().any(|s| s.name.to_lowercase() == l)) || named_path(n).exists()
    }

    /// 저장 창과 알림 글
    pub fn window(&mut self, ctx: &egui::Context) {
        if self.open {
            if self.saves.is_none() { self.refresh_saves(ctx); }
            let mut open = self.open;
            egui::Window::new("저장·불러오기").open(&mut open).pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center()).collapsible(false).resizable(false).default_width(560.0).show(ctx, |ui| {
                ui.set_width(560.0);
                // 이름 붙여 저장 (Ctrl+S로 열면 커서가 여기 있다)
                ui.strong("이름 붙여 저장");
                let busy = self.confirm_over.is_some();
                ui.horizontal(|ui| {
                    let te = egui::TextEdit::singleline(&mut self.name).hint_text("이름 (비우면 '저장 1'처럼)").char_limit(NAME_MAX).desired_width(400.0);
                    let r = ui.add_enabled(!busy, te);
                    if std::mem::take(&mut self.focus_name) {
                        r.request_focus();
                        // 남아 있는 이름은 통째로 골라 둔다: 바로 치면 새 이름, Enter면 같은 이름(덮어쓸지 물어봄)
                        let n = self.name.chars().count();
                        if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(n))));
                            st.store(ui.ctx(), r.id);
                        }
                    }
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (ui.add_enabled(!busy, egui::Button::new("저장 (Enter)")).clicked() || enter) && !busy { self.try_save(); }
                });
                if let Some(n) = self.confirm_over.clone() {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(egui::Color32::from_rgb(255, 170, 60), format!("'{n}'은(는) 이미 있어요. 덮어쓸까요?"));
                        if ui.button(egui::RichText::new("덮어쓰기").color(egui::Color32::from_rgb(255, 120, 100))).clicked() { self.acts.push(Act::SaveNamed(n, true)); self.confirm_over = None; }
                        if ui.button("취소 (Esc)").clicked() { self.confirm_over = None; self.focus_name = true; }
                    });
                }
                ui.add_space(4.0);
                ui.separator();
                let total = self.saves.as_ref().map_or(0, |v| v.len());
                // 불러오기: 찾기 칸 하나로 내 저장과 기본 장면을 같이 거른다 (치는 대로 바로, 대소문자·띄어쓰기 무시)
                ui.strong("불러오기");
                let mut load_top = false;
                ui.horizontal(|ui| {
                    ui.label("찾기");
                    let te = egui::TextEdit::singleline(&mut self.find).hint_text("이름으로 찾기 (Ctrl+F) · 내 저장과 기본 장면에서").desired_width(430.0);
                    let r = ui.add(te);
                    if std::mem::take(&mut self.focus_find) { r.request_focus(); }
                    load_top = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !self.find.trim().is_empty();
                    if ui.add_enabled(!self.find.is_empty(), egui::Button::new("지우기").small()).on_hover_text("찾기 글 지우기").clicked() { self.find.clear(); self.focus_find = true; }
                });
                let find = norm(&self.find);
                let hit = |n: &str| find.is_empty() || norm(n).contains(&find);
                let n_hit = self.saves.as_deref().unwrap_or(&[]).iter().filter(|s| hit(&s.name)).count();
                let scene_hits: Vec<usize> = self.scenes.iter().enumerate().filter(|(_, (n, _))| hit(n)).map(|(k, _)| k).collect();
                if !find.is_empty() { ui.label(egui::RichText::new(format!("내 저장 {n_hit}개 · 기본 장면 {}개 찾음. Enter: 맨 위 것 불러오기", scene_hits.len())).small().weak()); }
                // 찾기 칸에서 Enter: 걸린 것 중 맨 위(내 저장 최근 것, 없으면 기본 장면) 불러오기
                if load_top {
                    if let Some(s) = self.saves.as_deref().unwrap_or(&[]).iter().find(|s| hit(&s.name) && s.meta.is_some()) { self.acts.push(Act::LoadSaved(s.path.clone(), s.name.clone())); }
                    else if let Some(&k) = scene_hits.iter().find(|&&k| self.scenes[k].1.is_none()) { self.acts.push(Act::Scene(k)); }
                    else { self.flash("찾는 이름이 없어요."); }
                }
                ui.add_space(2.0);
                ui.strong(if find.is_empty() { format!("내 저장 ({total}개, 최근 순)") } else { format!("내 저장 ({n_hit}/{total}개, 최근 순)") });
                let mut acts = Vec::new();
                let mut fill = None;
                egui::ScrollArea::vertical().max_height(330.0).auto_shrink([false, true]).show(ui, |ui| {
                    let list = self.saves.as_deref().unwrap_or(&[]);
                    if list.is_empty() { ui.weak("아직 저장한 게 없어요. 위에 이름을 적고 Enter를 누르면 저장돼요."); }
                    let mut shown = 0;
                    for s in list.iter().filter(|s| hit(&s.name)) {
                        shown += 1;
                        ui.horizontal(|ui| {
                            let size = egui::vec2(96.0, 42.0);
                            match &s.tex {
                                Some(t) => { ui.add(egui::Image::new(egui::load::SizedTexture::new(t.id(), size))); }
                                None => { let (r, _) = ui.allocate_exact_size(size, egui::Sense::hover()); ui.painter().rect_filled(r, 4.0, egui::Color32::from_gray(30)); ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "읽기 실패", egui::FontId::proportional(12.0), egui::Color32::GRAY); }
                            }
                            ui.vertical(|ui| {
                                let r = ui.add(egui::Label::new(egui::RichText::new(&s.name).strong()).truncate().sense(egui::Sense::click())).on_hover_text("클릭: 이 이름을 위 이름 칸에 넣기 (같은 이름으로 다시 저장하면 덮어쓸지 물어봐요)");
                                if r.clicked() { fill = Some(s.name.clone()); }
                                let info = match (&s.meta, &s.err) { (Some(m), _) => format!("{} · 입자 {}", when(m.saved_at), m.alive), (_, Some(e)) => e.clone(), _ => String::new() };
                                ui.label(egui::RichText::new(info).small().weak());
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if self.confirm_del.as_ref() == Some(&s.path) {
                                    if ui.small_button("취소").clicked() { acts.push(None); }
                                    if ui.add(egui::Button::new(egui::RichText::new("정말 지우기").color(egui::Color32::from_rgb(255, 120, 100))).small()).clicked() { acts.push(Some(Act::DelSaved(s.path.clone()))); }
                                } else {
                                    if ui.small_button("지우기").on_hover_text("이 저장 지우기 (한 번 더 눌러야 지워져요)").clicked() { self.confirm_del = Some(s.path.clone()); }
                                    if ui.add_enabled(s.meta.is_some(), egui::Button::new("불러오기").small()).clicked() { acts.push(Some(Act::LoadSaved(s.path.clone(), s.name.clone()))); }
                                }
                            });
                        });
                    }
                    if shown == 0 && !list.is_empty() { ui.weak("찾는 이름이 없어요."); }
                });
                for a in acts { match a { Some(a) => { self.acts.push(a); self.confirm_del = None; } None => self.confirm_del = None } }
                if let Some(n) = fill { self.name = n; self.confirm_over = None; self.focus_name = true; }
                ui.separator();
                ui.strong("기본 장면");
                ui.horizontal_wrapped(|ui| {
                    if scene_hits.is_empty() { ui.weak("찾는 이름이 없어요."); }
                    for &k in &scene_hits {
                        let (n, miss) = &self.scenes[k];
                        let r = ui.add_enabled(miss.is_none(), egui::Button::new(*n).small());
                        let r = match miss { Some(m) => r.on_disabled_hover_text(format!("아직 설치형에 없는 재질: {m}")), None => r };
                        if r.clicked() { self.acts.push(Act::Scene(k)); }
                    }
                });
                ui.label(egui::RichText::new("기본 장면은 지우거나 덮어쓸 수 없어요. 불러온 뒤 Ctrl+R을 누르면 불러온 처음 상태로 돌아가요.").small().weak());
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("파일로 저장…").clicked() { self.acts.push(Act::SaveFile); }
                    if ui.button("파일 열기… (Ctrl+O)").clicked() { self.acts.push(Act::OpenFile); }
                    // 저장 파일이 든 폴더를 윈도우 탐색기로 연다
                    if ui.button("저장 폴더 열기").on_hover_text("저장 파일(.shard)이 있는 폴더를 탐색기로 열어요").clicked() {
                        let d = save_dir();
                        #[cfg(windows)] let r = std::process::Command::new("explorer").arg(&d).spawn();
                        #[cfg(not(windows))] let r = std::process::Command::new("xdg-open").arg(&d).spawn();
                        if r.is_err() { self.flash(format!("폴더를 못 열었어요: {}", d.display())); }
                    }
                });
                ui.label(egui::RichText::new(format!("저장 위치: {}\n.shard 파일은 다른 컴퓨터로 옮겨서 열 수 있어요. 창에 끌어 놓아도 열려요.", save_dir().display())).small().weak());
            });
            if !open { self.open = false; self.confirm_del = None; self.confirm_over = None; }
        }
        if let Some((m, t)) = &self.msg {
            if t.elapsed().as_secs_f32() > 4.0 { self.msg = None; } else {
                egui::Area::new(egui::Id::new("save_msg")).anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -24.0)).show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| { ui.label(m.as_str()); });
                });
            }
        }
    }

    /// 쌓인 일을 처리한다. 세계를 통째로 바꿨으면 true (붓 겹침 표시 등을 다시 만들 것)
    pub fn apply(&mut self, e: &mut Engine) -> bool {
        let mut changed = false;
        for a in std::mem::take(&mut self.acts) {
            match a {
                Act::Scene(k) => { self.scene_req = Some(k); self.reset_src = Some(Src::Scene(k)); self.open = false; }
                Act::Reset => match self.reset_src.clone() {
                    // 아직 아무것도 안 불러왔으면 게임을 켰을 때의 처음 화면으로
                    None => { self.start_req = true; }
                    Some(Src::Scene(k)) => { self.scene_req = Some(k); }
                    Some(Src::File(p)) => { if !p.exists() { self.flash(format!("{}이(가) 지워져서 되돌아갈 수 없어요.", name(&p))); } else { changed |= self.load_file(e, &p, &format!("{} 처음 상태", stem(&p))); } }
                },
                Act::Undo => { if self.hist.undo(e) { self.flash("되돌렸어요."); changed = true; } else { self.flash("되돌릴 기록이 없어요."); } }
                Act::Redo => { if self.hist.redo(e) { self.flash("다시 했어요."); changed = true; } else { self.flash("다시 할 기록이 없어요."); } }
                Act::SaveNamed(n, over) => {
                    let p = named_path(&n);
                    // 창이 열린 뒤 다른 곳에서 같은 이름이 생겼으면 다시 묻는다
                    if p.exists() && !over { self.confirm_over = Some(n); self.saves = None; continue; }
                    let b = encode(e, self.time.speed);
                    // 임시 파일에 다 쓴 뒤 바꿔 넣어서 쓰다 끊겨도 예전 저장이 남게
                    let tmp = p.with_extension(format!("{EXT}.tmp"));
                    if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); }
                    match std::fs::write(&tmp, &b).and_then(|_| std::fs::rename(&tmp, &p)) {
                        Ok(_) => { self.reset_src = Some(Src::File(p.clone())); self.flash(format!("'{n}'{} ({} KB).", if over { "에 덮어썼어요" } else { "(으)로 저장했어요" }, b.len() / 1024)); self.open = false; }
                        Err(er) => { let _ = std::fs::remove_file(&tmp); self.flash(format!("저장하지 못했어요: {er}")); }
                    }
                    self.saves = None;
                }
                Act::LoadSaved(p, n) => { if self.load_file(e, &p, &format!("'{n}'")) { changed = true; self.open = false; self.reset_src = Some(Src::File(p)); } }
                Act::DelSaved(p) => {
                    match std::fs::remove_file(&p) { Ok(_) => self.flash(format!("'{}'을(를) 지웠어요.", stem(&p))), Err(er) => self.flash(format!("지우지 못했어요: {er}")) }
                    self.saves = None;
                    if matches!(&self.reset_src, Some(Src::File(q)) if *q == p) { self.reset_src = None; }
                }
                Act::SaveFile => {
                    let mut d = rfd::FileDialog::new().add_filter("파편 실험실 저장", &[EXT]).set_file_name(format!("실험.{EXT}"));
                    if let Some(dir) = self.last_path.as_ref().and_then(|p| p.parent()) { d = d.set_directory(dir); }
                    if let Some(mut p) = d.save_file() {
                        if p.extension().is_none() { p.set_extension(EXT); }
                        let b = encode(e, self.time.speed);
                        match std::fs::write(&p, &b) { Ok(_) => { self.flash(format!("{}에 저장했어요.", name(&p))); self.reset_src = Some(Src::File(p.clone())); } Err(er) => self.flash(format!("저장하지 못했어요: {er}")) }
                        self.last_path = Some(p);
                        self.saves = None;
                    }
                }
                Act::OpenFile => {
                    let mut d = rfd::FileDialog::new().add_filter("저장 파일 · 벡터 그림 · 밑그림", &[EXT, "svg", "svgz", "png", "jpg", "jpeg", "bmp", "webp"]).add_filter("파편 실험실 저장", &[EXT]).add_filter("벡터 그림 (SVG)", &["svg", "svgz"]).add_filter("밑그림 (PNG·JPG)", &["png", "jpg", "jpeg", "bmp", "webp"]);
                    if let Some(dir) = self.last_path.as_ref().and_then(|p| p.parent()) { d = d.set_directory(dir); }
                    if let Some(p) = d.pick_file().filter(|p| !self.take_vec(p)) { if self.load_file(e, &p, &name(&p)) { changed = true; self.open = false; self.reset_src = Some(Src::File(p.clone())); self.last_path = Some(p); } }
                }
                Act::LoadPath(p) if self.take_vec(&p) => {}
                Act::LoadPath(p) => { if self.load_file(e, &p, &name(&p)) { changed = true; self.open = false; self.reset_src = Some(Src::File(p.clone())); self.last_path = Some(p); }
                    if std::mem::take(&mut self.recovered) { self.flash("그래픽카드가 끊겨서 게임을 다시 켜고 끊기기 직전 상태를 불러왔어요(일시정지). 원인은 shardlab-crash.txt에 남겼어요."); } }
            }
        }
        changed
    }

    /// SVG·그림 파일이면 저장 파일로 읽지 않고 벡터 그림 놓기·밑그림으로 넘긴다 (main.rs가 vec_in을 가져감)
    fn take_vec(&mut self, p: &Path) -> bool {
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ["svg", "svgz", "png", "jpg", "jpeg", "bmp", "webp"].contains(&ext.as_str()) { self.vec_in = Some(p.to_path_buf()); self.open = false; true } else { false }
    }

    fn load_file(&mut self, e: &mut Engine, p: &Path, label: &str) -> bool {
        let b = match std::fs::read(p) { Ok(b) => b, Err(er) => { self.flash(format!("{label}을(를) 열지 못했어요: {er}")); return false; } };
        if let Err(er) = header(&b) { self.flash(er); return false; }
        self.hist.push(e);
        match decode(e, &b) {
            Ok((m, msg)) => { if m.speed > 0.0 { self.time.set(m.speed); } self.flash(format!("{label}: {msg} Ctrl+Z로 되돌릴 수 있어요.")); true }
            // 읽기 오류는 모두 세계를 바꾸기 전에 나므로 방금 쌓은 기록만 버린다
            Err(er) => { self.hist.undo.pop_back(); self.flash(er); false }
        }
    }
}

/// 찾기용: 소문자, 띄어쓰기 뺌
fn norm(s: &str) -> String { s.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect() }
fn stem(p: &Path) -> String { p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() }
fn name(p: &Path) -> String { p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() }

/// 저장 시각을 "12/3 23:40"처럼 (현지 시간대를 몰라 UTC 기준이 아니라 경과 시간으로)
fn when(t: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let d = now.saturating_sub(t);
    if d < 60 { "방금".into() } else if d < 3600 { format!("{}분 전", d / 60) } else if d < 86400 { format!("{}시간 전", d / 3600) } else { format!("{}일 전", d / 86400) }
}

/// 헤드리스 시험 (PROBE=1 PROBE_SAVE=1): 저장→다시 읽기, 되돌리기, 속도
pub fn probe(e: &mut Engine) {
    let live = |e: &Engine| -> Vec<[f32; 4]> { e.rb.data[..e.rb.n * 8].to_vec() };
    let diff = |a: &[[f32; 4]], b: &[[f32; 4]]| -> usize { a.len().max(b.len()) - a.iter().zip(b).filter(|(x, y)| x == y).count() };
    for _ in 0..20 { e.frame(true, false); }
    e.sync_spawns(); e.read_sync();
    let a = live(e); let alive = e.rb.alive;
    let t0 = std::time::Instant::now();
    let bytes = encode(e, 100.0);
    println!("encode: {} 입자, 칸 {}, {} KB, {:.0} ms", alive, e.rb.n, bytes.len() / 1024, t0.elapsed().as_secs_f32() * 1000.0);
    let (m, img) = peek(&bytes).unwrap();
    println!("peek: {}x{} 미리보기 {} B, 재질 {}개", m.tw, m.th, img.len(), m.mats.len());
    for _ in 0..30 { e.frame(true, false); }
    e.read_sync();
    println!("30 프레임 뒤 달라진 vec4: {}", diff(&a, &live(e)));
    let t0 = std::time::Instant::now();
    let (_, msg) = decode(e, &bytes).unwrap();
    println!("decode: {msg} {:.0} ms, 저장 때와 달라진 vec4: {}", t0.elapsed().as_secs_f32() * 1000.0, diff(&a, &live(e)));
    // 재질 번호가 바뀐 판에서 읽기: 가짜로 두 재질 키를 바꿔 넣는다
    {
        let (mut meta, body) = header(&bytes).map(|(m, b)| (m, b.to_vec())).unwrap();
        let (sa, wa) = (e.db.id("SAND"), e.db.id("WATER"));
        meta.mats.swap(sa, wa);
        let js = serde_json::to_vec(&meta).unwrap();
        let mut b2 = MAGIC.to_vec(); b2.extend_from_slice(&VER.to_le_bytes()); b2.extend_from_slice(&(js.len() as u32).to_le_bytes()); b2.extend_from_slice(&js); b2.extend_from_slice(&body);
        decode(e, &b2).unwrap();
        let (mut ns, mut nw) = (0, 0);
        for s in 0..e.rb.n { let t = e.rb.data[s * 8 + 1][0] as usize; if t == sa { ns += 1; } if t == wa { nw += 1; } }
        let (mut os, mut ow) = (0, 0);
        for s in 0..a.len() / 8 { let t = a[s * 8 + 1][0] as usize; if t == sa { os += 1; } if t == wa { ow += 1; } }
        println!("재질 다시 맞추기: 모래 {os}→{ns}, 물 {ow}→{nw} (서로 바뀌면 정상)");
        decode(e, &bytes).unwrap();
    }
    // 되돌리기
    let mut h = History::default();
    let b0 = live(e);
    h.push(e);
    let sand = e.db.id("SAND");
    for x in 0..40 { e.spawn(100.0 + x as f32, 20.5, sand, Default::default()); }
    for _ in 0..10 { e.frame(true, false); }
    e.read_sync();
    let n1 = e.rb.alive;
    let t0 = std::time::Instant::now();
    h.undo(e);
    println!("undo: 입자 {n1} → {} ({:.0} ms), 기록 때와 달라진 vec4: {}", e.rb.alive, t0.elapsed().as_secs_f32() * 1000.0, diff(&b0, &live(e)));
    h.redo(e);
    println!("redo: 입자 {}", e.rb.alive);
    // 다시 칠할 수 있는지 (빈 칸 재사용)
    for x in 0..10 { e.spawn(200.0 + x as f32, 20.5, sand, Default::default()); }
    e.frame(true, false); e.read_sync();
    println!("redo 뒤 새로 칠하기: 입자 {}", e.rb.alive);
    // 속도
    let mut t = TimeCtl::default();
    for sp in [0.0, 0.1, 10.0, 50.0, 100.0, 200.0] { t.set(sp); let r: Vec<(u32, f32)> = (0..60).map(|_| t.steps(48, true)).collect(); let n: u32 = r.iter().map(|x| x.0).sum(); let gt: f32 = r.iter().map(|x| x.0 as f32 * x.1).sum::<f32>() / 48.0; println!("속도 {sp}%: 60프레임 세부 단계 {n}, 게임 시간 {gt:.2}프레임"); }
    for _ in 0..3 { t.nudge(false); } println!("100%에서 - 세 번: {}%", t.speed);
    t.set(0.1); t.nudge(false); println!("0.1%에서 -: {}%", t.speed);
    t.set(0.01); t.nudge(false); println!("0.01%에서 -: {}%", t.speed); t.set(0.01); t.nudge(true); println!("0.01%에서 =: {}%", t.speed); t.set(0.037); println!("0.037% 입력: {}%", t.speed);
    // 슬로모션이 같은 게임 시간에 같은 곳에 도착하는지: 돌 덩어리를 떨어뜨린다
    let stone = e.db.id(&std::env::var("PROBE_MAT").unwrap_or("STONE".into()));
    let sps: Vec<f32> = std::env::var("PROBE_SPEEDS").map(|v| v.split(',').map(|x| x.parse().unwrap()).collect()).unwrap_or(vec![100.0, 10.0, 1.0]);
    for sp in sps {
        e.reset(); let g = e.new_group(); if std::env::var("PROBE_NORIGID").is_ok() { e.rigid = false; } if std::env::var("PROBE_NOAERO").is_ok() { e.shoot.aero = 0.0; }
        for x in 0..6 { for y in 0..6 { e.spawn(240.5 + x as f32, 20.5 + y as f32, stone, crate::engine::SpawnOpt { group: g, ..Default::default() }); } }
        t.set(sp);
        let gf: f32 = std::env::var("PROBE_GF").ok().and_then(|v| v.parse().ok()).unwrap_or(20.0);
        let frames = (gf * 100.0 / sp).round() as usize;
        let t0 = std::time::Instant::now();
        for _ in 0..frames { let (n, dt) = t.steps(e.sub_steps, true); t.run(e, n, dt); }
        e.read_sync();
        let (mut y, mut vy, mut c) = (0.0, 0.0, 0);
        for s in 0..e.rb.n { if e.rb.data[s * 8 + 1][0] as usize == stone { y += e.rb.data[s * 8][1]; vy += e.rb.data[s * 8][3]; c += 1; } }
        println!("속도 {sp}%: 게임 {gf}프레임 ({frames} 화면 프레임, {:.1}s) 뒤 돌 y={:.3} vy={:.5}", t0.elapsed().as_secs_f32(), y / c as f32, vy / c as f32);
    }
    // 아주 느린 속도에서 빠른 탄(10,000 m/s)이 화면마다 고르게 움직이는지: 쪼갬 나눠 돌리기(fine) 끔·켬
    let steel = e.db.id("STEEL"); let v = 10_000.0 / 31.392;
    for (sp, on) in [(0.001, false), (0.001, true), (0.01, true)] {
        e.reset(); e.shoot.aero = 0.0; let g = e.new_group();
        for x in 0..3 { for y in 0..3 { e.spawn(60.5 + x as f32, 100.5 + y as f32, steel, crate::engine::SpawnOpt { group: g, vx: v, ..Default::default() }); } }
        e.frame(false, false); e.read_sync(); let mut t = TimeCtl::default(); t.set(sp);
        let mx = |e: &Engine| { let (mut x, mut c) = (0.0, 0); for s in 0..e.rb.n { if e.rb.data[s * 8 + 1][0] as usize == steel { x += e.rb.data[s * 8][0]; c += 1; } } x / c.max(1) as f32 };
        let x0 = mx(e); let (mut last, mut moved, mut big) = (x0, 0, 0.0f32); let nf = 200;
        for _ in 0..nf { t.fine = if on { e.fine_split(DT_MIN) } else { 1 }; let (n, dt) = t.steps(e.sub_steps, true); t.run(e, n, dt); e.read_sync(); let x = mx(e); if x != last { moved += 1; } big = big.max(x - last); last = x; }
        println!("빠른 탄 속도 {sp}% 나눠 돌리기 {}: {nf}화면 중 {moved}번 움직임, 한 화면 최대 {big:.3}칸, 간 거리 {:.2}칸 (기대 {:.2})", if on { "켬" } else { "끔" }, last - x0, v * e.sub_steps as f32 * sp / 100.0 * nf as f32);
    }
}

/// 헤드리스 시험 (PROBE=1 PROBE_SCENE=undoair): 기록 → 폭약 터뜨리기 → 되돌리기 전후 공기 상태.
/// 되돌린 직후·몇 프레임 뒤 Σ|p|·Σ|바람|·공기 열이 기록 때 값으로 돌아가야 한다. UNDO_AIR=0이면 예전(입자만 되돌림)
pub fn probe_air(e: &mut Engine) {
    use crate::engine::SpawnOpt;
    e.reset();
    let (w, h) = (e.w as i32, e.h as i32);
    let wall = e.db.id("WALL"); let tnt = e.db.id("TNT");
    for x in 0..w { for y in h - 4..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt { flags: crate::engine::F_PIN, ..Default::default() }); } }
    for _ in 0..5 { e.frame(true, false); }
    let show = |e: &mut Engine, tag: &str| {
        e.sync_spawns(); e.read_sync();
        let (_, _, air) = e.read_air();
        let sp: f32 = air.iter().map(|v| v[2].abs()).sum();
        let sv: f32 = air.iter().map(|v| (v[0] * v[0] + v[1] * v[1]).sqrt()).sum();
        let pm = air.iter().map(|v| v[2].abs()).fold(0.0f32, f32::max);
        let (heat, vap, o2) = e.air_sums();
        println!("{tag:<16} 입자 {:6} | Σ|p| {sp:10.2}  최대|p| {pm:8.3} | Σ|바람| {sv:10.2} | 공기 열 {heat:12.1} J | 수증기 {vap:10} µg | 산소 평균 {o2:.4}", e.rb.alive);
        (sp, sv, heat)
    };
    let a0 = show(e, "기록 때");
    let mut hst = History::default();
    hst.push(e);
    let (cx, cy) = (w / 3, h - 12);
    for x in cx - 4..cx + 4 { for y in cy - 4..cy + 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, tnt, SpawnOpt::default()); } }
    e.frame(false, false);
    e.spawn(cx as f32 + 0.5, cy as f32 + 0.5, tnt, SpawnOpt { temp: Some(3000.0), ..Default::default() });
    let nf: usize = std::env::var("PROBE_NF").ok().and_then(|v| v.parse().ok()).unwrap_or(8);
    for _ in 0..nf { e.frame(true, false); }
    let a1 = show(e, &format!("폭발 {nf}프레임 뒤"));
    hst.undo(e);
    let a2 = show(e, "되돌린 직후");
    for _ in 0..10 { e.frame(true, false); }
    let a3 = show(e, "되돌리고 10프레임");
    hst.redo(e);
    show(e, "다시 하기");
    let near = |x: f32, y: f32| (x - y).abs() <= 0.02 * y.abs().max(1.0);
    let ok = near(a2.0, a0.0) && near(a2.1, a0.1) && (a2.2 - a0.2).abs() <= 0.02 * a0.2.abs().max(1.0) && a3.0 <= a0.0 * 1.5 + 1.0 && a1.0 > a0.0 * 2.0 + 1.0;
    println!("undoair: {} (폭발로 Σ|p| {:.1}→{:.1}, 되돌린 직후 {:.1}, 10프레임 뒤 {:.1})", if ok { "통과" } else { "실패" }, a0.0, a1.0, a2.0, a3.0);
}

#[cfg(test)]
mod save_name_tests {
    use super::*;
    #[test]
    fn clean_names() {
        assert_eq!(clean_name("  전차 시험 "), "전차 시험");
        assert_eq!(clean_name("a/b:c?"), "a_b_c_");
        assert_eq!(clean_name("끝 점..."), "끝 점");
        assert_eq!(clean_name("con"), "con_");
        assert_eq!(clean_name("COM1.x"), "COM1.x_");
        assert_eq!(clean_name("COM10"), "COM10");
        assert_eq!(clean_name("가".repeat(80).as_str()).chars().count(), NAME_MAX);
    }
    #[test]
    fn old_slots_move_to_names() {
        let d = std::env::temp_dir().join(format!("shardlab-mig-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(format!("slot3.{EXT}")), b"a").unwrap();
        std::fs::write(d.join(format!("slot5.{EXT}")), b"b").unwrap();
        std::fs::write(d.join(format!("5번 칸.{EXT}")), b"keep").unwrap();
        migrate_slots(&d);
        let mut names: Vec<String> = list_saves(&d).into_iter().map(|x| x.0).collect(); names.sort();
        assert_eq!(names, vec!["3번 칸".to_string(), "5번 칸".to_string(), "slot5".to_string()]);
        assert_eq!(std::fs::read(d.join(format!("5번 칸.{EXT}"))).unwrap(), b"keep");
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[cfg(test)]
mod gate_tests {
    use super::*;
    /// 0.001%까지 내려가고, 화면에 나눠 돌려도 흐른 게임 시간이 속도와 맞는다 (빠른 탄이 있을 때·없을 때)
    #[test]
    fn slowest_speed_keeps_game_time() {
        let mut t = TimeCtl::default();
        t.set(0.001); assert_eq!(t.speed, 0.001); t.set(0.0374); assert_eq!(t.speed, 0.037); t.set(0.0001); assert_eq!(t.speed, 0.001);
        t.nudge(true); assert_eq!(t.speed, 0.002); t.nudge(false); t.nudge(false); assert_eq!(t.speed, 0.0);
        for sp in [0.001, 0.005, 0.02, 0.1, 0.5] { for fine in [1, 7, 300] { for base in [24u32, 48] {
            let mut t = TimeCtl::default(); t.set(sp); t.fine = fine;
            let nf = 60_000; let (mut gt, mut moved) = (0.0f64, 0);
            for _ in 0..nf { let (n, dt) = t.steps(base, true); gt += n as f64 * dt as f64 / base as f64; moved += (n > 0) as u32; }
            let want = nf as f64 * sp as f64 / 100.0; assert!((gt / want - 1.0).abs() < 0.01, "속도 {sp} 쪼갬 {fine} 기본 {base}: {gt} / {want}");
            if fine == 300 { assert_eq!(moved, nf, "빠른 탄이 있으면 매 화면 움직여야 한다"); }
        } } }
    }
    #[test]
    fn slow_speed_needs_second_press_to_pass_10() {
        let mut t = TimeCtl::default();
        t.set(0.5);
        // 끄는 중(손 누름): 한 번에 100%로 못 감, 계속 끌어도 9.9%
        t.ui_set(100.0); assert_eq!(t.speed, 9.9);
        t.gate_tick(true); t.ui_set(100.0); assert_eq!(t.speed, 9.9);
        // 10% 아래 안에서는 그대로 움직임
        t.ui_set(3.0); assert_eq!(t.speed, 3.0);
        // 손을 떼면 다음 한 번이 열림
        t.gate_tick(false); t.ui_set(100.0); assert_eq!(t.speed, 100.0);
        // 10% 이상이면 막지 않음
        t.ui_set(20.0); assert_eq!(t.speed, 20.0);
        // = 키: 5% → 10%는 9.9%에서 멈추고, 다음 = 에서 10%
        t.set(5.0); t.nudge(true); assert_eq!(t.speed, 9.9);
        t.gate_tick(false); t.nudge(true); assert_eq!(t.speed, 10.0);
        // 열림 뒤 한 번 쓰면 다시 잠김
        t.set(1.0); t.gate_tick(false); t.ui_set(50.0); assert_eq!(t.speed, 9.9);
        // 내리는 것과 불러오기(set)는 안 막음
        t.set(0.2); t.set(100.0); assert_eq!(t.speed, 100.0);
    }
}
