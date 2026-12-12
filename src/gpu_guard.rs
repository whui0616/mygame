//! 그래픽 장치(GPU) 끊김 대비 (2026-12-12, 사용자 신고 "조금만 부하 걸려도 바로 튕긴다").
//!
//! 데스크탑 shardlab-crash.txt 21건이 모두 같은 모양이었다: GPU 장치가 끊긴 뒤(윈도우 TDR 등) 새로 만든 읽기 버퍼가
//! '잘못된 버퍼'가 되고, 그걸 map_async 하다 wgpu 기본 오류 처리기가 panic → 게임 꺼짐. 진짜 원인(끊긴 이유)은 기록에 안 남았다.
//!
//! 여기서 하는 일
//! 1. 장치 끊김 콜백: 끊긴 이유를 crash 파일에 남기고 표시(LOST)만 한다.
//! 2. 잡히지 않은 wgpu 오류: panic 대신 crash 파일에 남긴다(처음 몇 개만). 끊김 뒤 증상(잘못된·없어진 버퍼)이면 LOST로 본다.
//! 3. 끊기면(main.rs): 마지막으로 읽어 둔 입자 상태를 복구 파일로 쓰고 게임을 새로 띄워 그 상태를 일시정지로 불러온다.
//! 4. 페이스(Pace): 세부 단계 묶음 하나에 GPU가 쓴 시간을 재서, 한 번에 내는 일을 CHUNK_MS 안쪽으로 나눈다(engine.rs frame).
//!    무거운 프레임이 몇 초짜리 한 덩어리로 GPU에 들어가 TDR(2초)에 걸리지 않게. 가벼운 장면은 예전과 똑같이 한 번에 낸다.

use eframe::wgpu;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

static LOST: AtomicBool = AtomicBool::new(false);
static ERRS: AtomicU32 = AtomicU32::new(0);
static RELAUNCHED: AtomicBool = AtomicBool::new(false);
/// 마지막으로 잰 GPU 메모리 (할당 합, 예약 합 바이트) — 끊길 때 기록에 같이 남긴다
static MEM: Mutex<(u64, u64)> = Mutex::new((0, 0));
static RECOVER_FILE: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);

/// 이번 실행에서 다시 띄운 횟수 (부모가 넘겨 줌). 이게 MAX_RELAUNCH면 더 띄우지 않는다 (끊김 → 다시 켜기 → 끊김 무한 반복 막기)
pub const MAX_RELAUNCH: u32 = 3;

pub fn crash_path() -> std::path::PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("shardlab-crash.txt"))).unwrap_or_else(|| "shardlab-crash.txt".into())
}

/// crash 파일 끝에 한 덩어리 붙인다 (시각·빌드 머리 포함)
pub fn log(text: &str) {
    let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let s = format!("[unix {when}] 빌드 {}\n{text}\n\n", env!("SHARDLAB_BUILD"));
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(crash_path()) { let _ = f.write_all(s.as_bytes()); }
}

/// GPU 메모리 사용량을 재 둔다 (Vulkan·DX12만, 몇 초에 한 번). (할당 MB, 예약 MB)
pub fn sample_mem(device: &wgpu::Device) -> Option<(f32, f32)> {
    let r = device.generate_allocator_report()?;
    if let Ok(mut m) = MEM.lock() { *m = (r.total_allocated_bytes, r.total_reserved_bytes); }
    Some((r.total_allocated_bytes as f32 / 1048576.0, r.total_reserved_bytes as f32 / 1048576.0))
}
fn mem_line() -> String { let (a, b) = MEM.lock().map(|m| *m).unwrap_or((0, 0)); if b == 0 { String::new() } else { format!("\n마지막으로 잰 GPU 메모리: 할당 {} MB / 예약 {} MB", a >> 20, b >> 20) } }

pub fn lost() -> bool { LOST.load(Ordering::Relaxed) }
pub fn mark_lost() { LOST.store(true, Ordering::Relaxed); }

/// 게임 창의 장치에 끊김 콜백과 오류 처리기를 단다
pub fn install(device: &wgpu::Device, adapter: Option<&wgpu::AdapterInfo>) {
    let gpu = adapter.map(|i| format!("{} ({:?}, 드라이버 {} {})", i.name, i.backend, i.driver, i.driver_info)).unwrap_or_default();
    let g2 = gpu.clone();
    device.set_device_lost_callback(move |reason, msg| {
        // 끝낼 때(Destroyed) 부르는 건 기록하지 않는다
        if matches!(reason, wgpu::DeviceLostReason::Destroyed) { return; }
        mark_lost();
        log(&format!("그래픽 장치 끊김: {reason:?} {msg}\nGPU: {g2}\n(드라이버가 장치를 잃었다고 알림: GPU 메모리 부족, 윈도우 TDR, 드라이버 멈춤 등. 게임이 마지막 상태로 다시 켜짐){}", mem_line()));
    });
    device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
        let s = e.to_string();
        // 끊긴 장치에서 만든 버퍼는 '잘못된(invalid)' 것이 되고, 그걸 쓰면 이 오류가 난다 → 끊김으로 본다
        let after_lost = s.contains("is invalid") || s.contains("has been destroyed") || s.contains("Device is lost") || s.contains("Parent device is lost");
        let oom = matches!(e, wgpu::Error::OutOfMemory { .. });
        if after_lost || oom { mark_lost(); }
        let n = ERRS.fetch_add(1, Ordering::Relaxed);
        if n < 6 { log(&format!("wgpu 오류{} (게임은 끄지 않음){}:\n{s}\nGPU: {gpu}{}", if oom { "(메모리 부족)" } else { "" }, if after_lost { " — 장치 끊김 뒤 증상" } else { "" }, mem_line())); }
    }));
}

/// 끊김을 알아챘을 때: 복구 파일(있으면)을 넘기며 게임을 새로 띄운다. 이미 띄웠거나 횟수가 다 찼으면 false
pub fn relaunch(recover: Option<std::path::PathBuf>) -> bool {
    if RELAUNCHED.swap(true, Ordering::SeqCst) { return false; }
    let n: u32 = std::env::var("SHARDLAB_RELAUNCH_N").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    if n >= MAX_RELAUNCH { log(&format!("다시 켜기를 {n}번 했는데 또 끊겨서 이번엔 다시 켜지 않음")); return false; }
    let Ok(exe) = std::env::current_exe() else { return false };
    let mut c = std::process::Command::new(exe);
    c.env("SHARDLAB_RELAUNCH_N", (n + 1).to_string());
    match recover.or_else(|| RECOVER_FILE.lock().ok().and_then(|g| g.clone())) { Some(p) => { c.env("SHARDLAB_RECOVER", p); } None => { c.env_remove("SHARDLAB_RECOVER"); } }
    match c.spawn() { Ok(_) => true, Err(er) => { log(&format!("다시 켜기 실패: {er}")); false } }
}
pub fn set_recover_file(p: std::path::PathBuf) { if let Ok(mut g) = RECOVER_FILE.lock() { *g = Some(p); } }

/// 세부 단계 묶음 하나에 GPU가 쓴 시간 재기 → 한 번에 낼 세부 단계 수 정하기
pub struct Pace {
    /// 낸 묶음: (낸 시각, 세부 단계 수, 끝난 시각 — 콜백이 채움)
    q: VecDeque<(Instant, u32, Arc<Mutex<Option<Instant>>>)>,
    last_done: Option<Instant>,
    /// 세부 단계 하나에 드는 GPU 시간(ms) 지수 평균. 0이면 아직 모름
    pub ms_sub: f32,
    /// 한 번에 낼 GPU 일의 목표 상한(ms). PACE_MS로 바꿈, 0이면 끔(예전처럼)
    pub chunk_ms: f32,
    /// 이번 실행에서 나눠 낸 프레임 수 (시험·표시용)
    pub split_frames: u64,
}
impl Default for Pace {
    fn default() -> Self {
        let chunk_ms = std::env::var("PACE_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(250.0);
        Self { q: VecDeque::new(), last_done: None, ms_sub: 0.0, chunk_ms, split_frames: 0 }
    }
}
impl Pace {
    pub fn on(&self) -> bool { self.chunk_ms > 0.0 }
    /// 끝난 묶음들로 평균을 고친다 (기다리지 않음)
    pub fn update(&mut self) {
        while let Some((t0, n, d)) = self.q.front() {
            let Some(done) = *d.lock().unwrap() else { break };
            let start = match self.last_done { Some(l) if l > *t0 => l, _ => *t0 };
            let ms = done.saturating_duration_since(start).as_secs_f32() * 1000.0;
            let per = ms / (*n).max(1) as f32;
            // 무거워지는 쪽은 바로 따라가고(안전), 가벼워지는 쪽은 천천히
            self.ms_sub = if self.ms_sub <= 0.0 || per > self.ms_sub { per } else { self.ms_sub * 0.8 + per * 0.2 };
            self.last_done = Some(done);
            self.q.pop_front();
        }
        while self.q.len() > 64 { self.q.pop_front(); }
    }
    /// 방금 낸 묶음을 적어 둔다
    pub fn submitted(&mut self, queue: &wgpu::Queue, subs: u32) {
        if !self.on() { return; }
        let d = Arc::new(Mutex::new(None)); let d2 = d.clone();
        queue.on_submitted_work_done(move || { *d2.lock().unwrap() = Some(Instant::now()); });
        self.q.push_back((Instant::now(), subs, d));
    }
    /// 한 번에 낼 세부 단계 수 (지금까지 잰 GPU 시간으로). 모르면 cap 그대로
    pub fn chunk(&self, cap: usize) -> usize {
        if !self.on() || self.ms_sub <= 0.0 { return cap; }
        ((self.chunk_ms / self.ms_sub) as usize).clamp(1, cap)
    }
    /// 앞서 낸 일이 다 끝날 때까지 기다리고 평균을 고친다 (끊긴 장치면 바로 돌아온다)
    pub fn wait(&mut self, device: &wgpu::Device) {
        let _ = device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(Duration::from_secs(8)) });
        self.update();
    }
}
