// GPU 입자 엔진: 웹판 c_engine.js를 wgpu 계산 셰이더로 옮긴 것.
// 상태는 입자마다 vec4 8개 [P(위치·속도), Q(재질·온도·내구·보조), R(덩어리·플래그·전기·색), B0, B1, L0, L1, S].
// A 버퍼가 기준 상태다. 한 단계 = 격자 → 물리(A→B) → 덩어리 합(B) → 강체(B→A) → 폭풍·공기 원천(A).
use crate::mats::{MatDb, K_SOLID};
use bytemuck::{Pod, Zeroable};
use eframe::wgpu;
use std::sync::{Arc, Mutex};

mod nuc_read;
mod air_read;
mod condense;
pub use air_read::AirAt;
pub mod prof;

pub const NP: u32 = 1 << 18;
pub const GSW: u32 = 256;
pub const MAX_SUB: usize = 256;
/// 판 휨 자동 조각내기: 고정된 채 가만히 있는 걸 이만큼 읽은 뒤에 나눈다
const JOINT_WAIT: u32 = 20;
/// 평소 속도 상한 (칸/dt=1 세부단계, sub=48에서 약 5,340 m/s): 폭발·성형작약 분류가 여기서 잘린다. 한 세부단계 이동은 phys가 0.5칸으로 막고, 엔진이 세부단계를 쪼갠다.
/// 이보다 빠르게 쏘면 그 탄이 있는 동안만 Engine::vcap이 탄 속도까지 올라간다
pub const VCAP: f32 = 170.0;
/// 실제 척도: 칸 하나의 길이(m)와 화면 프레임(초). 세부단계 dt=1 = FRAME_S / sub 초. 모든 힘이 이 척도를 쓴다
pub const CELL_M: f32 = 0.0109;
pub const FRAME_S: f32 = 1.0 / 60.0;
pub const G_REAL: f32 = 9.81;
/// dt=1 세부단계 하나의 실제 시간(초)
pub fn sub_s(sub: u32) -> f32 { FRAME_S / sub.max(1) as f32 }
/// m/s → 칸/(dt=1 세부단계)
fn envf0(k: &str, d: f32) -> f32 { std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d) }
/// FLASH_BURN(기본 켬, =0 끔): 튀어 나간 뜨거운 금속 조각의 미세 가루 연소 (입구 섬광)
/// VAP_HC=1(시험): 금속 증기·플라스마 열용량을 원래 재질 것으로 (phys heatC와 같게)
pub fn plug_noaim() -> bool { std::env::var("PLUG_NOAIM").map(|v| v != "0").unwrap_or(false) }
/// 자동 조준(auto_aim)이 판 휨 표적에서 나온 덩어리(날아가는 마개·조각·맞은 차체)를 탄으로 보지 않음 (기본 켬, AIM_STRUCK=1이면 예전)
pub fn aim_struck_off() -> bool { std::env::var("AIM_STRUCK").map(|v| v == "0").unwrap_or(true) }
pub fn mpm_one() -> bool { std::env::var("MPM_ONE").map(|v| v != "0").unwrap_or(false) }
pub fn vap_hc() -> bool { std::env::var("VAP_HC").map(|v| v != "0").unwrap_or(true) }
/// BIO_BURN(기본 켬, =0 끔): 인체 조직 연소 (마름 잠열, 불길 번짐)
pub fn bio_burn() -> bool { std::env::var("BIO_BURN").map(|v| v != "0").unwrap_or(true) }
pub fn flash_burn() -> bool { std::env::var("FLASH_BURN").map(|v| v != "0").unwrap_or(true) }
pub fn ms_to_cells(ms: f32, sub: u32) -> f32 { ms * sub_s(sub) / CELL_M }
pub fn cells_to_ms(c: f32, sub: u32) -> f32 { c * CELL_M / sub_s(sub) }
pub const DRAW_S: u32 = 3;
/// 비교 시험용: DUCT_OFF=1 이면 연성 금속의 소성 흐름(shape.wgsl)을 끄고 예전처럼 자세에서 벗어나면 바로 부서진다
/// 시험용: LAUNCH_AIM=0이면 쏠 때 판 휨 조준을 안 해 자동 조준(auto_aim)만으로 본다
fn launch_aim() -> bool { static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("LAUNCH_AIM").map(|v| v != "0").unwrap_or(true)) }
fn duct_off() -> f32 { static V: std::sync::OnceLock<f32> = std::sync::OnceLock::new(); *V.get_or_init(|| if std::env::var("DUCT_OFF").is_ok() { 1.0 } else { 0.0 }) }
/// 시험용 비트: DUCT_DBG=2 강체 맞춤 열 끔, 4 충돌 열 끔
/// armor 이웃 읽기 방식 (ARM_SNAP): 기본은 고친 값을 옆 버퍼에 썼다 옮기기(arm_out), =copy면 예전 통째 복사 사본, =0이면 제자리(실행마다 다름)
fn arm_snap() -> bool { static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("ARM_SNAP").map(|v| v == "copy").unwrap_or(false)) }
pub fn arm_out() -> bool { static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("ARM_SNAP").map(|v| v != "0" && v != "copy").unwrap_or(true)) }
/// ADAPT_SPLIT(기본 켬, 0이면 예전, all이면 모든 속도): 평소 상한(VCAP, 약 5,300 m/s)보다 빠른 탄을 쏜 뒤 HYPER_FRAMES 프레임 동안, 쪼갬이 ADAPT_MIN 넘는 프레임을
/// ADAPT_K 묶음으로 나눠 묶음 끝 GPU 최고 속도로 다음 묶음 쪼갬을 다시 정함 (초고속 탄 렉)
const HYPER_FRAMES: u32 = 30;
fn adapt_all() -> bool { static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("ADAPT_SPLIT").map(|v| v == "all").unwrap_or(false)) }
fn adapt_split() -> bool { static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("ADAPT_SPLIT").map(|v| v != "0").unwrap_or(true)) }
fn adapt_min() -> usize { static V: std::sync::OnceLock<usize> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("ADAPT_MIN").ok().and_then(|v| v.parse().ok()).unwrap_or(8)) }
fn adapt_k() -> usize { static V: std::sync::OnceLock<usize> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("ADAPT_K").ok().and_then(|v| v.parse().ok()).unwrap_or(4)) }
fn ev(k: &str, d: f32) -> f32 { std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d) }
fn gs_every() -> usize { static V: std::sync::OnceLock<usize> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("GSPLIT_EVERY").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1)) }
fn duct_dbg() -> f32 { static V: std::sync::OnceLock<f32> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("DUCT_DBG").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0)) }
/// 시험용: SHAPE_DBG=1 실제 충격량 통로 끔, 2 벽 통로 끔, 4 덩어리끼리 평균 통로 끔
fn shape_dbg() -> f32 { static V: std::sync::OnceLock<f32> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("SHAPE_DBG").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0)) }
const RF: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const GF: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;

pub const F_PIN: i32 = 1;
pub const F_FRESH: i32 = 4;
pub const F_WELD: i32 = 8;
/// 물리 셰이더 도구 번호: 붙이기(용접 표시) (tools.rs tool_op의 "weld")
pub const T_WELD_CODE: i32 = 15;
pub const F_BROKEN: i32 = 32;
pub const F_LSM: i32 = 32768;
/// 무거운 표적 입자 (heavy.wgsl F_HEAVY와 같은 값)
pub const F_HEAVY: i32 = 524288;

pub struct Phys {
    pub kc: f32, pub kb: f32, pub cd: f32, pub cb: f32, pub heat: f32, pub dmg: f32, pub blast: f32, pub impd: f32,
    pub restv: f32, pub cdb: f32, pub velk: f32, pub sleep: f32, pub magk: f32, pub radh: f32, pub radd: f32, pub fisk: f32,
    pub actk: f32, pub ag: f32, pub an: f32, pub nucit: u32, pub br: f32, pub f0: f32, pub fdmg: f32, pub g0: f32, pub vmax: f32,
}
impl Default for Phys {
    fn default() -> Self {
        let sub = 48.0f32;
        Phys { kc: 0.3, kb: 0.3, cd: 0.12, cb: 0.06, heat: 400.0, dmg: 600.0, blast: 0.012, impd: 0.6, restv: 0.01, cdb: 0.12, velk: 1.0,
            sleep: 0.01, magk: 0.012, radh: 0.004, radd: 0.0012, fisk: 0.0008, actk: 0.00002, ag: 1.0, an: 1.0, nucit: 8, br: 2.6, f0: 0.06,
            fdmg: 200.0, g0: G_REAL * sub_s(sub as u32) * sub_s(sub as u32) / CELL_M, vmax: 0.5 }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub struct PU {
    pub grav: f32, pub vmax: f32, pub sub: f32, pub seed: f32,
    pub freeze: f32, pub edge: i32, pub step: i32, pub tool: i32,
    pub trect: [f32; 4],
    pub trect_on: i32, pub tr: f32, pub tp: [f32; 2],
    pub tf: f32, pub tset: f32, pub tcol: f32, pub tmat: i32,
    pub launch: i32, pub lgroup: f32, pub lnew: f32, pub fs: i32,
    pub lrect: [f32; 4],
    pub lvel: [f32; 2], pub grab_t: [f32; 2],
    pub grab_idx: i32, pub grab_group: f32, pub nrel: i32, pub rel_to: f32,
    pub rel: [[f32; 4]; 4],
    pub kc: f32, pub kb: f32, pub cd: f32, pub cb: f32,
    pub heat_k: f32, pub dmg_k: f32, pub blast_k: f32, pub imp_d: f32,
    pub f0: f32, pub fdmg: f32, pub rest_v: f32, pub cdb: f32,
    pub mag_k: f32, pub rad_heat: f32, pub rad_dmg: f32, pub fis_k: f32,
    pub act_k: f32, pub count: u32, pub dt: f32, pub vcap: f32,
    /// 1이면 잠자기를 끈다 (비교 시험용, NO_SLEEP)
    pub nosleep: f32, pub pad1: f32, pub pad2: f32, pub pad3: f32,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct SU { velk: f32, sleep: f32, relab_on: i32, count: u32, dt: f32, p0: f32, p1: f32, p2: f32 }
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct GU { pass: i32, count: u32, p0: u32, p1: u32 }
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct SPU { mode: i32, res: f32, br: f32, count: u32, pt: [f32; 4], pt_pow: [f32; 4], target: [f32; 2], p0: f32, p1: f32 }
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct DU { view: i32, grid: i32, time: f32, half: f32, canvas: [f32; 2], fire: [f32; 2], fade: f32, p0: f32, p1: f32, p2: f32 }

/// 한 번의 도구 동작 (UI가 프레임마다 채운다)
#[derive(Clone, Default)]
pub struct Op {
    pub tool: i32, pub tp: [f32; 2], pub tr: f32, pub tf: f32, pub tset: f32, pub tcol: f32, pub tmat: i32,
    pub rect: Option<[f32; 4]>,
    /// 0이 아니면 2 + 붓 모양: rect = [가로 반지름, 세로 반지름, 가운데 칸 x, y]로 칠하기 붓과 같은 칸을 고른다 (phys.wgsl brushIn)
    pub brush_shape: i32,
    pub grab_idx: i32, pub grab_t: [f32; 2], pub grab_group: f32,
}
/// 판 휨 중간안 마개는 무거운 표적(숨은 깊이 무게)을 물려받지 않는다: 마개는 탄 깊이만큼만 뚫려 나온 조각이라 제 질량뿐이다.
/// 예전엔 쏘는 순간 표적 입자에 F_HEAVY가 먼저 달린 뒤 마개로 떼어져 마개도 깊이 비(전차 ×23)만큼 무거웠다: 실시간 강철막대 300 → 3칸판 잔여 29%(슬로 67%, 끔 82%).
/// PLUG_HEAVY=1이면 예전
/// 분화구 팽창(시험, 기본 끔): CRATER=각(도). 중간안 마개가 판 뒷면을 다 빠져나가면 낱개 조각으로 풀고, 탄 축에서 옆 거리(마개 반폭 비)에 비례해
/// 속도 방향을 바깥으로 최대 이 각만큼 돌린다(크기 그대로라 운동 에너지 같음, 옆 운동량 합은 0으로 맞춤). 실제 판 뒤 파편은 구멍이 벌어지며
/// 반지름 방향 속도를 받아 수십 도 원뿔로 퍼지는데, 평평한 탄 머리가 마개를 축 방향으로만 밀어 원뿔이 1~6°였다
fn envf(k: &str, d: f32) -> f32 { std::env::var(k).ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(d) }
/// 분화구 팽창 최대 각(도). 기본 30, CRATER=0이면 끔. 속도 비례 문턱은 CRATER_SV0·CRATER_SV1 m/s
/// (CRATER_V0·CRATER_V1은 armor.wgsl 빠른 탄 구멍 넓히기 CRATER_W의 km/s 값이라 이름을 나눔)
fn crater_deg() -> f32 { std::env::var("CRATER").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(30.0) }
fn plug_light() -> f32 { if std::env::var("PLUG_HEAVY").is_ok() { 0.0 } else { 1.0 } }
/// 판 휨이 탄 하나에 바꿀 것 (plate_plan): 덩어리 g를 통째로(whole) 또는 맞을 자리 hit 둘레 반지름 rad칸(reg)만
#[derive(Clone, Debug)]
pub struct PlatePlan { pub g: i64, pub whole: bool, pub hit: [f32; 2], pub rad: f32, pub reg: Vec<u32>, pub mem: Vec<usize>, pub width: f32, pub mid: Option<[f32; 4]> }
#[derive(Clone)]
pub struct Launch { pub kind: i32, pub rect: [f32; 4], pub group: f32, pub new_group: f32, pub vel: [f32; 2] }
#[derive(Clone, Copy)]
pub struct Boom { pub x: f32, pub y: f32, pub r: f32, pub pow: [f32; 4] }

/// 단계별 패스가 이 장면에 필요한지 (읽어 온 입자로 정함. 사건 뒤 몇 프레임은 모두 켬)
fn pg_keep() -> bool { std::env::var("PG_KEEP").map(|v| v != "0").unwrap_or(false) }
#[derive(Default, Clone, Copy, Debug)]
pub struct Need { pub gas: bool, pub splat: bool, pub elec: bool, pub plants: bool, pub pgas: bool, pub he: bool, pub he_live: bool }

#[derive(Clone, Copy, Default)]
pub struct SpawnOpt { pub vx: f32, pub vy: f32, pub temp: Option<f32>, pub hp: Option<f32>, pub aux: Option<f32>, pub group: f32, pub flags: i32, pub elec: f32, pub deco: f32 }

/// CPU에서 읽어 온 상태 (화면 정보, 빈 칸, 쪼개진 덩어리 찾기)
#[derive(Default, Debug, Clone, Copy)]
pub struct Totals { pub n: usize, pub mass: f64, pub px: f64, pub py: f64, pub ke: f64, pub heat: f64, pub ke_j: f64, pub heat_j: f64 }
pub struct Readback {
    pub data: Vec<[f32; 4]>, // 입자당 8개
    pub n: usize, pub frame: u64, pub alive: usize, pub moving: usize,
    /// 방사선·중성자·자기 마당 (가로 W/4 × 세로 H/4)
    pub nuc: Vec<[f32; 4]>,
    /// 공기 마당 [속도 x, 속도 y, 기압, 공기 온도 °C] (가로 W/4 × 세로 H/4), 공기가 더 가진 열 합 J
    pub air: Vec<[f32; 4]>, pub air_heat_j: f64,
    /// 공기 습기 [수증기 g, 이슬점 °C] (공기 칸마다), 수증기 합 g
    pub hum: Vec<[f32; 2]>, pub air_vapor_g: f64,
}

struct Tex { tex: wgpu::Texture, view: wgpu::TextureView }
fn mk_tex(d: &wgpu::Device, w: u32, h: u32, f: wgpu::TextureFormat, label: &str) -> Tex { mk_tex_u(d, w, h, f, label, wgpu::TextureUsages::empty()) }
/// 계산 패스가 쓰는 텍스처 (공기 압력파 airwave.wgsl)
fn mk_tex_st(d: &wgpu::Device, w: u32, h: u32, f: wgpu::TextureFormat, label: &str) -> Tex { mk_tex_u(d, w, h, f, label, wgpu::TextureUsages::STORAGE_BINDING) }
fn mk_tex_u(d: &wgpu::Device, w: u32, h: u32, f: wgpu::TextureFormat, label: &str, extra: wgpu::TextureUsages) -> Tex {
    let tex = d.create_texture(&wgpu::TextureDescriptor {
        label: Some(label), size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1,
        dimension: wgpu::TextureDimension::D2, format: f,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST | extra,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    Tex { tex, view }
}

/// 되돌리기 한 칸: GPU 안에 복사해 둔 입자 상태
/// 공기 쪽(기압·바람·폭풍·방사선 마당, 공기 온도·수증기·산소)도 같이 복사해 둔다. UNDO_AIR=0이면 예전처럼 입자만
pub struct GpuSnap { buf: Option<wgpu::Buffer>, pub hw: u32, pub group_seq: f32, pub bytes: u64, air: Option<AirSnap> }
/// 되돌리기 한 칸의 공기 상태 (GPU 안 복사본)
struct AirSnap { tex: Vec<wgpu::Texture>, bufs: Vec<wgpu::Buffer>, o2_cur: usize, wave_acc: f32 }

pub struct Engine {
    pub device: wgpu::Device,
    queue: wgpu::Queue,
    pub db: MatDb,
    pub phys: Phys,
    pub w: u32, pub h: u32, aw: u32, ah: u32, bw: u32, bh: u32,
    st: [wgpu::Buffer; 2],
    grid: wgpu::Buffer,
    relab: wgpu::Buffer,
    spawn_buf: wgpu::Buffer, spawn_cap: u64,
    cnt_u: wgpu::Buffer, spawn_cnt_u: wgpu::Buffer,
    phys_u: wgpu::Buffer, shape_u: wgpu::Buffer, gsum_u: [wgpu::Buffer; 2], splat_u: [wgpu::Buffer; 4], field_u: wgpu::Buffer, draw_u: wgpu::Buffer, canvas_u: wgpu::Buffer,
    gs: Vec<Tex>, blast: Tex, air: [Tex; 2], air_src: Tex, nuc: [Tex; 2], n_src: Tex, n_abs: Tex,
    pub target: Tex, fire: [Tex; 2], fire_cur: usize, imp: wgpu::Buffer, slp: wgpu::Buffer, lst: wgpu::Buffer, nb: u32, p_wake: wgpu::ComputePipeline, g_wake: Vec<wgpu::BindGroup>, p_solo: wgpu::ComputePipeline, g_solo: Vec<wgpu::BindGroup>, _sol: wgpu::Buffer, solo_on: bool, solo_live: bool, solo_go: bool,
    p_glow_now: Option<wgpu::RenderPipeline>, g_glow_now: wgpu::BindGroup, glow_now: Tex,
    p_glow: wgpu::RenderPipeline, p_fade: wgpu::RenderPipeline, p_comp: wgpu::RenderPipeline, g_glow: wgpu::BindGroup, g_fade: [wgpu::BindGroup; 2], g_comp: [wgpu::BindGroup; 2],
    p_bin: wgpu::ComputePipeline, p_bsort: Option<(wgpu::ComputePipeline, wgpu::BindGroup)>, p_bovf: Option<(wgpu::ComputePipeline, wgpu::BindGroup)>, _bdrop: wgpu::Buffer, p_phys: wgpu::ComputePipeline, p_phys_lite: Option<(wgpu::ComputePipeline, Vec<wgpu::BindGroup>)>, p_shape: wgpu::ComputePipeline, p_spawn: wgpu::ComputePipeline,
    p_sclr: wgpu::ComputePipeline, p_scpy: wgpu::ComputePipeline, g_sclr: wgpu::BindGroup, g_scpy: wgpu::BindGroup, sclr_u: wgpu::Buffer,
    p_gsum0: wgpu::RenderPipeline, p_gsum1: wgpu::RenderPipeline, p_gsum1b: wgpu::RenderPipeline, g_gsum1b: wgpu::BindGroup, p_gclr: [wgpu::RenderPipeline; 2], p_splat_blast: wgpu::RenderPipeline, p_splat_air: wgpu::RenderPipeline,
    p_air2: wgpu::RenderPipeline, p_nuc: wgpu::RenderPipeline, p_nsplat: wgpu::RenderPipeline,
    p_bg: wgpu::RenderPipeline, p_draw: wgpu::RenderPipeline,
    g_bin: wgpu::BindGroup, g_phys: Vec<wgpu::BindGroup>, g_shape: Vec<wgpu::BindGroup>, g_spawn: wgpu::BindGroup,
    g_gsum0: wgpu::BindGroup, g_gsum1: wgpu::BindGroup, g_splat: [wgpu::BindGroup; 4],
    g_air2: wgpu::BindGroup, g_nuc: [wgpu::BindGroup; 2], g_nsplat: wgpu::BindGroup, g_bg: wgpu::BindGroup, g_draw: wgpu::BindGroup,
    pu_stride: u64, su_stride: u64,
    // CPU 쪽
    pub high_water: u32,
    free_list: Vec<u32>, in_free: Vec<bool>, spawned_at: Vec<u64>,
    spawn_recs: Vec<[f32; 4]>,
    pub frame_no: u64, step_count: i32, fiss_clear: bool,
    pub op: Op,
    /// 세부단계마다 하나씩 쓰는 도구 동작 (선·사각형). 비면 op를 쓴다
    pub tool_q: std::collections::VecDeque<Op>,
    pub launch: Option<Launch>, pub rel: Option<(Vec<f32>, f32)>, pub booms: Vec<Boom>, pub air_tools: Vec<Boom>,
    pub grav_dir: f32, pub edge_mode: i32, pub sub_steps: u32,
    pub group_seq: f32,
    relab_on: bool,
    /// relab 버퍼에 올려 둔 내용 (relab_on인 동안). 덩어리 나누기(find_splits)와 붙이기(merge_groups)가 같은 프레임에 서로 덮어쓰지 않게 모은다
    relab_cpu: Vec<[f32; 4]>,
    /// 붙이기로 합친 덩어리: 옛 번호 → 새 번호, 합친 프레임 (읽기 결과가 따라올 때까지 나누기·다시 합치기에 쓴다)
    merged: std::collections::HashMap<u32, (f32, u64)>,
    pub rb: Readback,
    pending_rb: Option<(wgpu::Buffer, u32, u64, Arc<Mutex<Option<bool>>>)>,
    pending_nuc: Option<nuc_read::NucPending>,
    pending_air: Option<air_read::AirPending>,
    /// 공기 온도 (airtemp.rs)
    pub airtemp: crate::airtemp::AirTemp,
    /// 공기 습기 (airvap.rs): pool(µg)·hum은 phys 묶음 16·17번
    pub airvap: crate::airvap::AirVap,
    /// 공기 압력파 (실제 소리 속도, 세부 단계마다)
    pub airwave: crate::airwave::AirWave,
    /// 폭굉 번짐 (실제 폭속, 세부 단계마다)
    pub detspread: crate::detspread::DetSpread,
    pub shock: Option<crate::shock::Shock>,
    /// 화약 연소 가스 압력 (propgas.rs)
    pub propgas: crate::propgas::PropGas,
    /// 과포화 공기 칸의 수증기를 물방울로 맺기 (condense.rs). 칸마다 마지막으로 맺은 프레임
    pub condense_on: bool, cond_last: Vec<u64>,
    /// 일시정지 중에 새 입자가 생겨 아직 결합을 못 맺음: 재생하는 첫 세부단계에 모두 깨운다
    fresh_wait: bool,
    /// GPU 단계별 시간 (PROBE_PROF)
    pub prof: Option<prof::Prof>,
    /// 모두 잠든 장면 건너뛰기: 깨어 있는 수 읽기(대기 중), 마지막으로 읽은 (그 프레임, 수), 마지막 사건 프레임, 장치·빛 입자가 있는지
    /// 무거운 프레임을 GPU 시간 기준으로 나눠 내기 (gpu_guard.rs, TDR·장치 끊김 대비)
    pub pace: crate::gpu_guard::Pace,
    awake_rb: Option<(wgpu::Buffer, u64, Arc<Mutex<Option<bool>>>)>, awake_seen: (u64, u32), ev_frame: u64, ev_all: u64, devs_live: bool, blast_dirty: bool,
    /// 잠자기 끄기 (비교 시험용; 환경 변수 NO_SLEEP로도)
    pub nosleep: bool,
    /// 지난 읽기로 본 장면에 있는 것: 기체·불·뜨거운 것(기체 막기·불), 폭약·폭발·증발(폭풍·공기 뿌리기), 전기, 씨앗·식물
    need: Need,
    /// 이번 프레임을 '모두 잠듦'으로 건너뛰었는지 (화면·시험 표시용)
    pub idle: bool,
    pub rigid: bool,
    /// 판 휨(실험): 고정된 연성 금속판을 자동으로 조각내 관절로 잇기
    pub joint_auto: bool,
    joint_done: std::collections::HashMap<i64, i64>,
    joint_seen: std::collections::HashMap<i64, u32>,
    joint_never: std::collections::HashSet<i64>,
    /// 판 휨: 발사 도구 말고 빠르게 날아가는 덩어리(대포 포탄·던진 물체)도 한 번씩 조준해 둔 덩어리 번호 (auto_aim)
    aimed: std::collections::HashSet<i64>,
    /// MPM_ONE: 맞을 자리 둘레만 판 입자로 바꾼 적 있는 덩어리
    mpm_part: std::collections::HashSet<i64>,
    /// PLATE_REST: 판 입자 덩어리(맞을 자리 둘레) → 원래 덩어리, 잠잠한 시간(초), 되돌리는 중(그때 프레임, (판 덩어리, 원래 덩어리)들)
    plate_parent: std::collections::HashMap<i64, i64>, plate_quiet: (u64, f32), plate_rest_ref: std::collections::HashMap<usize, [f32; 2]>, lsm_was: std::collections::HashSet<usize>, plate_rest_pend: Option<(u64, Vec<(i64, i64)>)>,
    /// 판 휨이 맞힌 표적 덩어리와 거기서 나온 덩어리(판 입자 덩어리·마개·나눠진 조각). 자동 조준은 이것들을 탄으로 보지 않는다 (AIM_STRUCK=1이면 예전)
    struck: std::collections::HashSet<i64>,
    /// 분화구 팽창(CRATER, 시험): 지켜보는 마개 (덩어리, 탄 방향, 판 뒷면 축 좌표, 마개 반폭, 만든 프레임)
    crater: Vec<(Vec<u32>, [f32; 2], f32, f32, f32, u64)>,
    /// 분화구 팽창: 판 휨 표적 덩어리마다 탄 축 (방향, 탄 가운데 자리, 반폭). 판 계산이 떼어 낸 조각(mpm_detach)에 쓴다
    crater_ax: std::collections::HashMap<i64, ([f32; 2], [f32; 2], f32)>,
    /// 판 입자 받침을 부른 쪽이 이미 정했는지 (plate_aim → lsm_convert)
    sup_l: f32,
    launch_hold: bool,   // 조각 덩어리 번호 → 원래 덩어리 번호
    /// 판 휨 입자 단위 영역 맞추기 (lsm.rs). PLATE_MODE=joint이면 예전 조각 강체+관절 방식
    pub lsm: crate::lsm::Lsm,
    /// 판 휨 연속체 계산 (mpm.rs). PLATE_MODE=lsm이면 예전 영역 맞추기, joint면 조각 강체+관절
    pub mpm: crate::mpm::Mpm, plate_mpm: bool,
    lsm_mode: bool,
    /// 이번 relab이 판 휨 조준(plate_aim)의 덩어리 번호 바꾸기뿐이면 참: 발사 프레임의 "발사만" 판정을 깨지 않는다
    relab_quiet: bool,
    /// 판 입자로 바꾼 덩어리 번호 → 그 입자 칸들 (되돌릴 때 이 번호로 다시 묶는다)
    lsm_done: std::collections::HashMap<i64, Vec<u32>>,
    /// 중력장과 환경 설정 (world.rs)
    pub world: crate::world::World,
    pub fx: crate::fx::Fx,
    /// 전기 부품과 구역 벽 (circuit.rs)
    pub circuit: crate::circuit::Circuit,
    /// 고체가 공기를 막는 면 (airwall.rs)
    pub airwall: crate::airwall::AirWall, air_bufs: crate::airwall::Bufs,
    pub view: i32, pub show_grid: bool,
    /// false면 이번 frame()에서 공기·방사선 단계를 건너뛴다 (느린 속도에서 공기만 빨라지지 않게)
    pub air_due: bool,
    /// 세부 단계 하나의 시간 간격 (1 = 보통, 슬로모션이면 작아진다). 속도 단위는 그대로 "dt=1 세부단계당 칸"이고 셰이더가 dt로 적분한다.
    pub dt: f32,
    /// 지난번 읽기에서 본 가장 빠른 입자 속도(칸/dt=1 세부단계). 새로 만든·발사한 입자 속도도 바로 반영. 세부단계 자동 분할에 쓴다.
    pub vfast: f32,
    /// 지금까지 쓴 가장 큰 덩어리 번호 (덩어리 합 텍스처에서 이 줄까지만 지우고 그린다)
    gmax: f32,
    vfast_frame: u64,
    touch_frame: u64,
    /// ADAPT_SPLIT: 묶음 끝 세부 단계 하나에서 GPU가 잰 최고 속도(발사 덧값 vbump 없이)와 그 값을 잴 세부 단계 번호
    vf_gpu: f32, vlast: usize,
    /// 평소 상한(VCAP)보다 빠른 것이 있었던 뒤 남은 프레임 수: 0보다 크면 ADAPT_SPLIT을 쓴다
    hyper_left: u32,
    /// 지난 그리기 이후 지나간 게임 시간(프레임): 잔광 식힘에 쓴다
    glow_age: f32,
    /// 이번 프레임 실제 세부단계 간격 (슬로모션 dt ÷ 자동 분할 배수). 세부단계마다 힘을 주는 모듈은 이 값을 곱하면 된다.
    pub sub_dt: f32,
    /// 이번 프레임 자동 분할 배수 (1이면 보통)
    pub split: u32,
    /// 시험용: 명령 기록(제출 전까지)·제출에 쓴 CPU 시간 누적 (초)
    pub t_enc: f64, pub t_submit: f64,
    /// 한 화면 프레임에 돌릴 수 있는 세부단계 최대 수 (성능 예산). 넘으면 게임 시간이 느려진다
    pub sub_budget: u32,
    vbump: f32, vbump_frame: u64,
    /// 지금 속도 상한 (VCAP 이상)
    pub vcap: f32, vcap_frame: u64,
    /// 지난 프레임 게임 시간 / 실제 시간 (1이면 실제 속도, 계산 한계로 느려지면 1보다 작다. 슬로모션은 따로)
    pub time_scale: f32,
    pub pg_clears: u32,
    /// 재시작·불러오기 뒤 폭약이 저절로 터지는지 지켜보기 (det_watch): (재시작한 프레임, 지난 읽기의 입자 앞 3칸, 이번 재시작에 적은 줄 수)
    det_w: (u64, Vec<[[f32; 4]; 3]>, u32),
    det_pf: u64, det_ev: u64,
    /// 게임 안에서 흐른 시간(초). 장면을 비우거나 불러오면 0부터 (화면 위 시간 표시)
    pub sim_t: f64,
    rng: u64,
    /// 발사 자세 맞추기와 비행 중 공기 힘 (shoot.rs)
    pub shoot: crate::shoot::ShootGpu,
    /// 장갑 관통 (armor.rs): 세부 단계마다 격자 다음·물리 앞
    pub armor: crate::armor::ArmorGpu,
    pub xfer_buf: wgpu::Buffer,
    pub dbg_st: Option<(wgpu::Buffer, wgpu::Buffer, wgpu::Buffer, wgpu::Buffer)>,
    /// 시험용(BS_TRACE): 입자 하나를 세부 단계마다 다섯 시점(시작·장갑 뒤·물리 뒤·형상 맞춤 뒤·끝)으로 베껴 둔다. 어느 패스가 옮겼는지 찾기
    pub trace: Option<(wgpu::Buffer, u32)>, pub trace_out: Vec<String>, pub trace_on: bool,
    /// 연성 금속 결합 길이 맞추기 (bondfix.rs): 세부 단계마다 형상 맞춤 다음
    pub bondfix: crate::bondfix::BondFix,
    /// 연성 금속 조각 강체 사이 소성 관절 (joint.rs): gsum 다음, shape 앞뒤
    pub joint: crate::joint::Joint,
    heavy: Option<crate::heavy::Heavy>,
    gsplit: Option<crate::gsplit::Gsplit>, gs_live: bool,
    /// 게임 안 실험 설정: 두꺼운 판 중간안(PLATE_MID 0.3 + 마개 + 덤), 판 휨 범위(PLATE_R 칸), 쏘는 표적을 무겁게(숨은 깊이 무게 ×HEAVY_K)
    pub plate_mid: bool, pub plate_lip: bool, pub plate_r: f32, pub heavy_target: bool,
}

fn bge(b: u32, r: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: b, resource: r } }

impl Engine {
    /// 시험용: GPU가 낸 일을 다 끝낼 때까지 기다린다 (프레임 시간 재기)
    pub fn gpu_wait(&self) { let _ = self.device.poll(wgpu::PollType::wait_indefinitely()); }
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let mut db = MatDb::load();
        crate::world::add_mats(&mut db);
        crate::fx::extend_mats(&mut db);
        crate::circuit::add_mats(&mut db);
        crate::du::add_mats(&mut db);
        // 재질을 다 붙인 다음 마지막에: 표 끝에 폭약 자료(EX)를 덧붙인다
        crate::explosives::apply(&mut db);
        crate::matlist::fill(&mut db);   // 고르기 목록만 바꾼다 (재질 표는 그대로)
        let (w, h) = (db.w, db.h);
        let (aw, ah, bw, bh) = (w / 4, h / 4, w / 2, h / 2);
        let d = device;
        let consts = db.wgsl_consts(GSW) + &include_str!("shaders/common.wgsl").replace("const WT_ALLMAT: bool = false;", if std::env::var("WT_ALLMAT").is_ok_and(|v| v == "1") { "const WT_ALLMAT: bool = true;" } else { "const WT_ALLMAT: bool = false;" }).replace("const WT_PENOK: bool = true;", if std::env::var("WT_PENOK").map(|v| v == "0").unwrap_or(false) { "const WT_PENOK: bool = false;" } else { "const WT_PENOK: bool = true;" }).replace("const WT_FAST: bool = true;", if std::env::var("WT_FAST").map(|v| v == "0").unwrap_or(false) { "const WT_FAST: bool = false;" } else { "const WT_FAST: bool = true;" }).replace("const WT_ALL: bool = true;", if std::env::var("WT_ALL").map(|v| v == "0").unwrap_or(false) { "const WT_ALL: bool = false;" } else { "const WT_ALL: bool = true;" }).replace("const WALL_TISSUE: bool = true;", if std::env::var("WALL_TISSUE").map(|v| v == "0").unwrap_or(false) { "const WALL_TISSUE: bool = false;" } else { "const WALL_TISSUE: bool = true;" }).replace("const HYPER_V: f32 = 10000.0;", &format!("const HYPER_V: f32 = {:?};", ev("HYPER_V", 10000.0))).replace("const GROUP_WAKE: bool = true;", if std::env::var("GROUP_WAKE").map(|v| v == "0").unwrap_or(false) { "const GROUP_WAKE: bool = false;" } else { "const GROUP_WAKE: bool = true;" }).replace("const DEPS: f32 = 0.03;", &format!("const DEPS: f32 = {:?};", std::env::var("SLEEP_DEPS").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.03))).replace("const QUIET_N: u32 = 144u * 1024u;", &format!("const QUIET_N: u32 = {}u * 1024u;", std::env::var("SLEEP_QN").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(144))).replace("const PIN_WAKE_LOOP: bool = false;", if std::env::var("PIN_WAKE_LOOP").map(|v| v != "0").unwrap_or(false) { "const PIN_WAKE_LOOP: bool = true;" } else { "const PIN_WAKE_LOOP: bool = false;" });
        // 판 입자와 맞닿은 충돌이 보는 둘레 질량 배수: 연속체(MPM)는 입자 하나(1), 영역 맞추기(LSM)는 둘레 9칸
        let plate_mpm = std::env::var("PLATE_MODE").map(|v| v != "lsm" && v != "joint").unwrap_or(true);
        let consts = consts + &format!("const CAV_NOHEAT: bool = {};\n", std::env::var("CAV_NOHEAT").is_ok()) + &format!("const SOFT_CAV: bool = {};\nconst CAV_R: f32 = {:.4};\nconst CAV_K: f32 = {:.3};\nconst CAV_V: f32 = {:.3};\nconst CAV_AX: f32 = {:.3};\nconst CAV_LAT: f32 = {:.3};\n", std::env::var("SOFT_CAV_OFF").is_err(), ev("CAV_R", 0.05), ev("CAV_K", 1.0), ev("CAV_V", 100.0), ev("CAV_AX", 0.5), ev("CAV_LAT", 0.3));
        let consts = consts + &format!("const PG_BURST_LOCAL: bool = {};\n", std::env::var("PG_BURST_LOCAL").is_ok());
        let consts = consts + &format!("const DUCT_LED: bool = {};\nconst DUCT_LED_V: f32 = {:.1};\nconst WALL_HEAT: bool = {};\n", std::env::var("DUCT_LED_OLD").is_err(), std::env::var("DUCT_LED_V").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(500.0), std::env::var("WALL_HEAT_OLD").is_err());
        let consts = consts + &format!("const BRIS_REAL: bool = {};\n", std::env::var("BRIS_REAL").map(|v| v != "0").unwrap_or(true)) + &format!("const HE_SHOCK: bool = {};\nconst SH_A: f32 = {:.4};\nconst SH_MIN: f32 = {:.4};\nconst SH_ACC: f32 = {:.4};\nconst SH_KD: f32 = {:.5};\nconst SH_K: f32 = {:.4};\nconst SH_LK: f32 = {:.4};\nconst SH_LM: f32 = {:.4};\nconst SH_PAR: bool = {};\n", std::env::var("HE_SHOCK").map(|v| v != "0").unwrap_or(true), ev("SH_A", 1.0), ev("SH_MIN", 0.1), ev("SH_ACC", 0.3), ev("SH_KD", 0.0), ev("SH_K", 3.0), ev("SH_LK", 0.27), ev("SH_LM", 1.0), std::env::var("SH_PAR").map(|v| v != "0").unwrap_or(true)) + &format!("const HE_CELLS: f32 = {:.3};\n", ev("HE_CELLS", 2.0)) + &format!("const SH_LSH: f32 = {:.3};\n", ev("SH_LSH", 0.3)) + &format!("const SH_GS: f32 = {:.3};\n", ev("SH_GS", 1.0)) + &format!("const SOLO_BROKEN: bool = {};\nconst PSMOKE_NOSPLIT: bool = {};\n", std::env::var("SOLO_BROKEN").map(|v| v != "0").unwrap_or(true), psmoke_nosplit()) + &format!("const HE_DRAG: bool = {};\nconst HE_DEPTH: f32 = {:.3};\n", std::env::var("HE_DRAG").map(|v| v != "0").unwrap_or(true), std::env::var("HE_DEPTH").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0)) + &format!("const GS_LREL: bool = {};\n", std::env::var("GS_LREL").map(|v| v != "0").unwrap_or(false) && std::env::var("GS_LREL_OFF").is_err()) + &format!("const PLAS_SUM: bool = {};\n", std::env::var("PLAS_SUM_OFF").is_err()) + &format!("const SOLID_COND: bool = {};\n", std::env::var("SOLID_COND_OFF").is_err()) + &format!("const PGW_DIAG: bool = {};\n", std::env::var("PGW_SPLIT").is_err()) + &format!("const YH_WALLN: bool = {};\n", std::env::var("YH_WALLN_OFF").is_err()) + &format!("const YH_DMG: bool = {};\n", std::env::var("YH_DMG").map(|v| v != "0").unwrap_or(true)) + &format!("const YH_D: f32 = {:.3};\n", std::env::var("YH_D").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.3)) + &format!("const YH_PAR: f32 = {:.3};\n", std::env::var("YH_PAR").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.26)) + &format!("const ANC_DBG: u32 = {}u;\n", std::env::var("ANC_DBG").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0)) + &format!("const SOLO_MARCH: bool = {};\nconst SOLO_MAX: u32 = {}u;\n", std::env::var("SOLO_MARCH").map(|v| v != "0").unwrap_or(true), std::env::var("SOLO_MAX").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(64)) + &format!("const EDGE_CAP: bool = {};\n", std::env::var("EDGE_OLD").is_err()) + &format!("const WALL_FRONT: bool = {};\nconst WALL_LB: f32 = {:.3};\n", std::env::var("WALL_FRONT_OFF").is_err(), std::env::var("WALL_LB").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.5)) + &format!("const WALL_FULL: bool = {};\nconst WALL_YREF: f32 = {:.4};\n", std::env::var("WALL_FULL").is_ok(), std::env::var("WALL_YREF").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.27)) + &format!("const WALL_S5: bool = {};\nconst WALL_KE: bool = {};\n", std::env::var("WALL_S5").is_ok(), std::env::var("WALL_KE").map(|v| v != "0").unwrap_or(true)) + &format!("const NEW_EXJ: bool = {};\nconst SLOW_EXJ: f32 = {:.3};\nconst LED_DBG: bool = {};\nconst LED_FWD: bool = {};\nconst LJ_ABS: bool = {};\nconst LED_FWD_ALL: bool = {};\nconst LJ_REL_ALL: bool = {};\nconst ARM_SNAP: bool = {};\nconst ARM_OUT: bool = {};\nconst BIN_OVF: bool = {};\nconst FWD_SCAN: bool = {};\nconst LED_PFWD: bool = {};\nconst PUSH_NOSE: bool = {};\n", std::env::var("EXJ_OLD").is_err(), std::env::var("SLOW_EXJ").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(2.0), std::env::var("LED_DBG").is_ok(), std::env::var("LED_OLD").is_err(), std::env::var("LJ_ABS").is_ok(), std::env::var("LED_FWD_ALL").is_ok(), std::env::var("LJ_DUCT_ABS").is_err(), arm_snap(), arm_out(), std::env::var("BIN_OVF").map(|v| v != "0").unwrap_or(true), std::env::var("FWD_SCAN").map(|v| v != "0").unwrap_or(true), std::env::var("LED_PFWD").map(|v| v != "0").unwrap_or(true), std::env::var("PUSH_NOSE").map(|v| v != "0").unwrap_or(true)) + &format!("const VAPOR_STICK: bool = {};\nconst EDGE_LIQ: bool = {};\n", std::env::var("VAPOR_REFL").is_err(), std::env::var("EDGE_LIQ_OLD").is_err()) + &format!("const LATE_HEAT: bool = {};\nconst CRUSH_HEAT: bool = {};\nconst CRUSH_YSPLIT: bool = {};\nconst CRUSH_YSPLIT_ALL: bool = {};\n", std::env::var("LATE_HEAT").is_ok(), std::env::var("CRUSH_HEAT_OFF").is_err(), std::env::var("CRUSH_YSPLIT_OFF").is_err(), std::env::var("CRUSH_YSPLIT_ALL").is_ok()) + &format!("const EDIAG: bool = {};\n", std::env::var("EDIAG").is_ok()) + &format!("const COLL_DTE: bool = {};\n", std::env::var("COLL_DTE").is_ok()) + &format!("const COLL_EX: bool = {};\n", std::env::var("COLL_EX_OFF").is_err()) + &format!("const COLL_EX_LL: bool = {};\n", std::env::var("COLL_EX_LL").is_ok()) + &format!("const COLL_EX_PIN: bool = {};\n", std::env::var("COLL_EX_PIN").is_ok()) + &format!("const COLL_EX_ANY: bool = {};\n", std::env::var("COLL_EX_ANY").is_ok()) + &format!("const DAMP_HEAT: bool = {};\n", std::env::var("DAMP_HEAT").is_ok()) + &format!("const BOND_DHEAT: bool = {};\n", std::env::var("BOND_DHEAT").is_ok()) + &format!("const DAMP_SPR: bool = {};\n", std::env::var("DAMP_SPR").is_ok()) + &format!("const COLL_EX_SOFT: bool = {};\n", std::env::var("COLL_EX_SOFT_OFF").is_err()) + &format!("const COLL_EX_OWN: bool = {};\n", std::env::var("COLL_EX_OWN").is_ok()) + &format!("const RIG_ONE: bool = {};\nconst EOV_ONE: bool = {};\nconst RIG_ONLYOV: bool = {};\nconst PUSH_SOFT: bool = {};\nconst PUSH_RMAX: f32 = {:.4};\n", std::env::var("RIG_TWICE").is_err(), std::env::var("EOV_SUM").is_err(), std::env::var("RIG_ONLYOV").is_ok(), std::env::var("PUSH_ALL").is_err(), std::env::var("PUSH_RMAX").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.1)) + &format!("const EOV_SWEEP: bool = {};\nconst EOV_W: f32 = {:.3};\n", std::env::var("EOV_OLD").is_err(), std::env::var("EOV_W").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.5)) + &format!("const EDGE_HEAT: bool = {};\nconst COLL_FDTE: bool = {};\n", std::env::var("EDGE_HEAT_OFF").is_err(), std::env::var("COLL_FDTE").is_ok()) + &format!("const EDGE_VSEP: f32 = {:.3};\n", ev("EDGE_VSEP", 0.1)) + &format!("const PIN_CAP: bool = {};\n", std::env::var("PIN_CAP_OFF").is_err()) + &format!("const GS_DW1E30: bool = {};\n", std::env::var("GS_DW1E30").is_ok()) + &format!("const LL_CAP: bool = {};\n", std::env::var("LL_CAP").is_ok()) + &format!("const FAST_FRIC: bool = {};\nconst FAST_MU: f32 = {:.3};\n", std::env::var("FAST_FRIC_OFF").is_err(), std::env::var("FAST_MU").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.3)) + &format!("const FAST_FRIC_ALL: bool = {};\nconst EDGE_BODY: bool = {};\n", std::env::var("FAST_FRIC_ALL").is_ok(), std::env::var("EDGE_BODY_OLD").is_err()) + &format!("const EDGE_STICK: bool = {};\n", std::env::var("EDGE_STICK").is_ok()) + &format!("const EDGE_SPONGE: bool = {};\nconst EDGE_SK: f32 = {:.3};\n", std::env::var("EDGE_SPONGE").is_ok(), ev("EDGE_SK", 0.5)) + &format!("const COLL_EX_HARD: bool = {};\nconst COLL_EX_HARDL: bool = {};\n", std::env::var("COLL_EX_HARD").is_ok(), std::env::var("COLL_EX_HARDL").is_ok()) + &format!("const YIELD_CHAIN: bool = {};\n", std::env::var("YIELD_CHAIN").is_ok()) + &format!("const ERODE: bool = {};\n", std::env::var("ERODE_OFF").is_err()) + &format!("const PSEP: bool = {};\nconst PSEP_R: f32 = {:.3};\nconst PSEP_K: f32 = {:.3};\nconst PSEP_MAX: f32 = {:.3};\n", std::env::var("PSEP_OFF").is_err(), ev("PSEP_R", 0.9), ev("PSEP_K", 0.5), ev("PSEP_MAX", 0.3)) + &format!("const ERODE_Y: f32 = {:.3};\n", std::env::var("ERODE_Y").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.2)) + &format!("const PLATE_MPM: bool = {plate_mpm};\nconst LSM_EXACT: bool = {};\nconst LSM_NOLED: bool = {};\nconst LSM_NOPAIR: bool = {};\nconst LSM_NOLOOSE: bool = {};\nconst LSM_KEFIX: bool = {};\nconst LSM_EBH: bool = {};\nconst LSM_PDBG: bool = {};\nconst LSM_FULL: bool = {};\nconst LSM_ONE: bool = {};\nconst LSM_KEX: bool = {};\n", std::env::var("LSM_EXACT").is_ok(), std::env::var("LSM_NOLED").is_ok(), std::env::var("LSM_NOPAIR").is_ok(), std::env::var("LSM_LOOSE_OLD").is_err(), std::env::var("LSM_KEFIX_OFF").is_err(), std::env::var("LSM_EBH").is_ok(), std::env::var("LSM_PDBG").is_ok(), std::env::var("LSM_FULL").is_ok(), std::env::var("LSM_ONE").map(|v| v != "0").unwrap_or(true), std::env::var("LSM_KEX").is_ok()) + &format!("const PLATE_MLOC: f32 = {:.3};\n", std::env::var("PLATE_MLOC").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(if std::env::var("PLATE_MODE").map(|v| v == "lsm").unwrap_or(false) { 9.0 } else { 1.0 }));
        // MELT_PUSH: 탄 머리 앞에서 녹거나 끓은 금속(구멍 판 입자)도 탄에 밀려 나간다 (예전엔 armor가 고체만 봐 탄이 녹은 금속을 유령처럼 지나가 구멍 속에 멈춘 채 데워지기만 했다). MELT_GHOST=1 예전
        let consts = consts + &format!("const MELT_PUSH: bool = {};\n", std::env::var("MELT_GHOST").is_err());
        // LJ_SPLIT: 깎이며 뚫는 탄 머리가 잃은 일 중 표적 몫은 U/V(경계면이 표적 쪽으로 간 몫), 나머지 (V−U)/V는 깎이는 탄 머리 자신의 소성 열 (테이트). 예전엔 전부 앞 표적 한 입자에 줘 구멍 판 입자가 깨지기도 전에 끓었다. 기본 끔(LJ_SPLIT=1로 켬): 8칸 판 뒤 파편이 6→3으로 줄어 뺌
        let consts = consts + &format!("const LJ_SPLIT: bool = {};\n", std::env::var("LJ_SPLIT").is_ok());
        // PSEP_BLOCK: 무른 금속 자리 밀기가 다른 고체 쪽으로 안 가게 (PSEP_THRU=1이면 예전: 녹은 납이 멀쩡한 판을 새어 지나감)
        let consts = consts + &format!("const PSEP_BLOCK: bool = {};\n", std::env::var("PSEP_THRU").is_err());
        // MOLTEN_HIT: 녹은 금속도 고체와 빠른 충돌은 충격량으로 (MOLTEN_SOFT=1이면 예전: 용수철만이라 녹은 납이 판 입자 사이를 지나감)
        let consts = consts + &format!("const MOLTEN_HIT: bool = {};\n", std::env::var("MOLTEN_SOFT").is_err());
        // MOLTEN_WALL: 녹은 금속이 멀쩡한 판 입자 틈으로 스며 지나가지 않게 (MOLTEN_WALL_OFF=1이면 예전)
        let consts = consts + &format!("const MOLTEN_WALL: bool = {};\n", std::env::var("MOLTEN_WALL_OFF").is_err());
        // MELT_BLOCK: 탄이 녹은 금속을 멀쩡한 판 쪽으로 밀어 넣지 않게 (MELT_BLOCK_OFF=1이면 예전)
        let consts = consts + &format!("const MELT_BLOCK: bool = {};\n", std::env::var("MELT_BLOCK_OFF").is_err());
        // BIO_BURN: 인체 조직이 마르고(100°C 잠열) 타고 불길이 옆 조직으로 번진다 (BIO_BURN=0이면 예전: 피부·근육 겉 몇 칸만 잠깐 탐).
        // BIO_FLAME_G: 타는 입자와 맞닿은 인체 조직 사이 불길 열 전달 W/K (복사·대류, 1 cm 칸 둘레 얇은 겉층 몫까지 뭉뚱그린 값)
        let consts = consts + &format!("const BIO_BURN: bool = {};\nconst BIO_FLAME_G: f32 = {:.4};\n", bio_burn(),
            std::env::var("BIO_FLAME_G").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(3.0));
        // TOUCH_SPLIT: 빠른 탄이 표적에 맞닿은 묶음 뒤에만 세부 단계를 TOUCH_CELL칸으로 잘게 (armor가 lst[LST_T]에 맞닿은 탄 속도를 적는다, 기본 끔)
        let envf = |k: &str, d: f32| std::env::var(k).ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(d);
        let consts = consts + &format!("const FUZE_BODY: bool = {};\nconst FUZE_HEATC_V: f32 = {:.1};\n", std::env::var("FUZE_BODY").map(|v| v != "0").unwrap_or(true), envf0("FUZE_HEATC_V", 150.0));
        let consts = consts + &format!("const YIELD_VHIT: f32 = {:.1};\nconst YIELD_SLIDE: f32 = {:.2};\nconst YIELD_DBG: bool = {};\nconst YIELD_SURF: bool = {};\nconst ED_SPLIT: bool = {};\nconst ED_PAIR: bool = {};\nconst ED_PAIRN: bool = {};\nconst LED_PHEAT: bool = {};\nconst LED_PHEAT_FULL: bool = {};\nconst FLASH_BURN: bool = {};\nconst FLASH_FINE: f32 = {:.4};\nconst FLASH_TIG: f32 = {:.1};\nconst FLASH_V: f32 = {:.1};\nconst BRK_RING: bool = {};\nconst BRK_K: f32 = {:.3};\nconst LED_PCAP: bool = {};\nconst ED_SEND: bool = {};\nconst MW_ROUTE: bool = {};\nconst BRK_ROD: bool = {};\nconst VAP_HC: bool = {};\nconst HEAT_RING: bool = {};\nconst HEAT_RING_R: f32 = {:.2};\nconst PLUG: bool = {};\nconst PLUG_N: f32 = {:.2};\nconst PLUG_F: f32 = {:.3};\nconst PLUG_LAT: f32 = {:.3};\nconst ED_SHP: bool = {};\nconst BOND_QX: bool = {};\nconst LED_LAG: bool = {};\nconst SPLAT: bool = {};\nconst SPLAT_K: f32 = {:.3};\nconst SPLAT_BACK: f32 = {:.3};\nconst MOLT_HEAT: bool = {};\nconst ED_K3: bool = {};\nconst MH_MASK: u32 = {}u;\nconst MPM_BAND: bool = {};\nconst BAND_TAIL: bool = {};\nconst MUSH_DUCT: bool = {};\nconst MUSH_V: f32 = {:.3};\nconst MUSH_ETA: f32 = {:.3};\nconst GAS_WORK: bool = {};\nconst LOOSE_HIT: bool = {};\nconst BODY_LIQ: bool = {};\nconst LOOSE_BODY: bool = {};\nconst LB_V: f32 = {:.1};\nconst LB_VR: f32 = {:.1};\n", std::env::var("YIELD_VHIT").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(50.0), std::env::var("YIELD_SLIDE").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0), std::env::var("YIELD_DBG").is_ok(), std::env::var("YIELD_SURF").map(|v| v != "0").unwrap_or(false), std::env::var("ED_SPLIT").is_ok(), std::env::var("ED_PAIR").is_ok(), std::env::var("ED_PAIR").map(|v| v == "neg").unwrap_or(false), std::env::var("LED_PHEAT").map(|v| v != "0").unwrap_or(true), std::env::var("LED_PHEAT_FULL").is_ok(), flash_burn(), envf0("FLASH_FINE", 0.015), envf0("FLASH_TIG", 700.0), envf0("FLASH_V", 100.0), std::env::var("BRK_RING").map(|v| v != "0").unwrap_or(false), envf0("BRK_K", 2.0), std::env::var("LED_PCAP").map(|v| v != "0").unwrap_or(false), std::env::var("ED_SEND").is_ok(), std::env::var("MW_ROUTE").map(|v| v != "0").unwrap_or(true), std::env::var("BRK_ROD").is_ok(), vap_hc(), std::env::var("HEAT_RING").map(|v| v != "0").unwrap_or(false), envf0("HEAT_RING_R", 2.0), std::env::var("PLUG").map(|v| v != "0").unwrap_or(true), envf0("PLUG_N", 2.0), envf0("PLUG_F", 0.9), envf0("PLUG_LAT", 0.35), std::env::var("ED_SHP").is_ok(), std::env::var("BOND_QX").map(|v| v != "0").unwrap_or(false), std::env::var("LED_LAG").map(|v| v != "0").unwrap_or(true) && std::env::var("PHYS_SPLIT").is_err() && std::env::var("LED_DBG").is_err(), std::env::var("SPLAT").map(|v| v != "0").unwrap_or(true), envf0("SPLAT_K", 0.8), envf0("SPLAT_BACK", 0.3), std::env::var("MOLT_HEAT").map(|v| v != "0").unwrap_or(true), std::env::var("ED_K3").is_ok(), std::env::var("MH_MASK").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(16), std::env::var("MPM_BAND").map(|v| v != "0").unwrap_or(true), std::env::var("BAND_TAIL").map(|v| v != "0").unwrap_or(true), std::env::var("MUSH_DUCT").map(|v| v != "0").unwrap_or(false), envf0("MUSH_V", 0.7), envf0("MUSH_ETA", 1.0), std::env::var("GAS_WORK").map(|v| v != "0").unwrap_or(false), std::env::var("LOOSE_HIT").map(|v| v != "0").unwrap_or(false), std::env::var("BODY_LIQ").map(|v| v != "0").unwrap_or(true), std::env::var("LOOSE_BODY").map(|v| v != "0").unwrap_or(true), envf0("LB_V", 60.0), envf0("LB_VR", 150.0)) + &format!("const COLL_EX_PV: f32 = {:.3};\nconst CRATER_SPLASH: bool = {};\nconst SPLASH_F: f32 = {:.3};\nconst SPLASH_ETA: f32 = {:.3};\nconst SPLASH_DBG: bool = {};\nconst SPLASH_A: f32 = {:.4};\nconst SPLASH_LAT: f32 = {:.3};\nconst SPLASH_FRONT: bool = {};\nconst SPLASH_W: f32 = {:.3};\nconst SPLASH_AD: f32 = {:.4};\nconst SPLASH_RD: f32 = {:.3};\n", envf("COLL_EX_PV", 600.0), std::env::var("CRATER_SPLASH").map(|v| v != "0").unwrap_or(true), envf("SPLASH_F", 1.0), envf("SPLASH_ETA", 1.0), std::env::var("SPLASH_DBG").is_ok(), envf("SPLASH_A", 70.0).to_radians(), envf("SPLASH_LAT", 0.0), std::env::var("SPLASH_FRONT").map(|v| v != "0").unwrap_or(true), envf("SPLASH_W", 3.0), { let a = envf("SPLASH_AD", 0.0); if a < 0.0 { -1.0 } else { a.to_radians() } }, envf("SPLASH_RD", 3.0));
        let consts = consts + &format!("const CRATER_W: bool = {};\nconst CRATER_L: f32 = {:.3};\nconst CRATER_V0: f32 = {:.3};\nconst CRATER_V1: f32 = {:.3};\n", std::env::var("CRATER_W").map(|v| v != "0").unwrap_or(true), envf("CRATER_L", 1.3), envf("CRATER_V0", 0.8), envf("CRATER_V1", 1.6));
        let consts = consts + &format!("const LJ_CAP: bool = {};\nconst LJ_CAPF: f32 = {:.3};\nconst LJ_CAPV: f32 = {:.3};\n", std::env::var("LJ_CAP").map(|v| v != "0").unwrap_or(true), std::env::var("LJ_CAPF").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.8), std::env::var("LJ_CAPV").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0));
        let consts = consts + &format!("const TOUCH_SPLIT: bool = {};\nconst TOUCH_LOOK: f32 = {:.3};\n", touch_split(), std::env::var("TOUCH_LOOK").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(3.0) * db.sub.max(1) as f32);
        // LOOSE_WALL(시험, 기본 끔): 판 틈 막기를 낱개 고체·가루에도. 켜면 강철막대 400 → 양끝고정 강철 열 비율 0.82→1.13(낀 조각을 막대가 세부 단계마다 다시 쳐서 충돌 열이 겹쳐 셈)
        let consts = consts + &format!("const LOOSE_WALL: bool = {};\nconst LWALL_HEAT: bool = {};\n", std::env::var("LOOSE_WALL").is_ok(), std::env::var("LWALL_HEAT").map(|v| v != "0").unwrap_or(true));
        // SOFT_WALL(기본 켬, SOFT_WALL=0이면 예전): 판 틈 막기를 무른 금속(납·구리) 낱개 고체에도. 슬로 DT 0.1 납 350 → 3칸 판 판 뒤 탄 8→0
        let consts = consts + &format!("const SOFT_WALL: bool = {};\n", std::env::var("SOFT_WALL").map(|v| v != "0").unwrap_or(true));
        // MW_POS(기본 켬, MW_POS_OFF=1이면 예전): 판 틈 막기가 속도만 지우고 이번 단계 이동(pos += v·dt, 막기보다 먼저)은 남겨 실시간 납이 속도 0으로 판을 기어 지나갔다. 판 쪽 이동도 되돌린다
        let consts = consts + &format!("const MW_POS: bool = {};\n", std::env::var("MW_POS_OFF").is_err());
        let consts = consts + &format!("const CRUSH_LL: bool = {};\n", std::env::var("CRUSH_LL").is_ok());
        let consts = consts + &format!("const GLASS_SPLIT: bool = {};\n", std::env::var("GLASS_CRACK").map(|v| v != "0").unwrap_or(true));
        let consts = consts + &format!("const MW_POSV: f32 = {:.1};\n", std::env::var("MW_POSV").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(100.0));
        // HEAT_SPREAD(시험, 기본 끔 HEAT_SPREAD=1로 켬): 장부 열이 한 입자를 HS_DT 넘게 데우면 같은 재질 이웃 HS_R칸 안과 나눔. 켜면 판 뒤 판 조각이 오히려 줄어(8칸 1700 12→3) 뺌
        let consts = consts + &format!("const HEAT_SPREAD: bool = {};\nconst HS_DT: f32 = {:.1};\nconst HS_R: f32 = {:.2};\n", std::env::var("HEAT_SPREAD").is_ok(), std::env::var("HS_DT").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(300.0), std::env::var("HS_R").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(2.0));
        let consts = consts + &format!("const PHYS_SPLIT_ACC: bool = {};\nconst FRIC_LED: bool = {};\nconst FRIC_LED_V: f32 = {:.3};\n", std::env::var("PHYS_SPLIT_ACC").is_ok(), std::env::var("FRIC_LED_OFF").is_err(), std::env::var("FRIC_LED_V").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(5.0)) + &format!("const PHYS_SPLIT: bool = {};\nconst PAIR_CAP_OLD: bool = {};\nconst REL_LED: bool = {};\nconst KDT_BODY: bool = {};\n", std::env::var("PHYS_SPLIT").is_ok(), std::env::var("PAIR_CAP_OLD").is_ok(), std::env::var("REL_LED_OFF").is_err(), std::env::var("KDT_BODY_OLD").is_err());
        let module = |name: &str, src: &str| d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(name), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{src}").into()) });
        let m_bin = module("bin", include_str!("shaders/bin.wgsl"));
        let m_phys = module("phys", include_str!("shaders/phys.wgsl"));
        let phys_src = include_str!("shaders/phys.wgsl");
        let pu_at = phys_src.find("struct PU {").expect("PU");
        let pu_src = &phys_src[pu_at..pu_at + phys_src[pu_at..].find("};").expect("PU end") + 2];
        let m_wake = module("sleep", &format!("{pu_src}\n{}", include_str!("shaders/sleep.wgsl")));
        let m_solo = module("solo", &format!("{pu_src}\n{}", include_str!("shaders/solo.wgsl")));
        let m_shape = module("shape", include_str!("shaders/shape.wgsl"));
        let m_gsum = module("gsum", include_str!("shaders/gsum.wgsl"));
        let m_splat = module("splat", &include_str!("shaders/splat.wgsl").replace("if (u.mode == 0) { if (mat == M_PGAS) { pw.x = 0.0; } }", if std::env::var("BLAST_ELSE_OLD").is_ok() { "if (u.mode == 0 && mat == M_PGAS) { pw.x = 0.0; }" } else { "if (u.mode == 0) { if (mat == M_PGAS) { pw.x = 0.0; } }" }));
        let m_field = module("field", include_str!("shaders/field.wgsl"));
        let m_nsplat = module("nsplat", include_str!("shaders/nsplat.wgsl"));
        let m_draw = module("draw", include_str!("shaders/draw.wgsl"));
        let m_spawn = module("spawn", include_str!("shaders/spawn.wgsl"));
        let m_sclr = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("sclr"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/sclr.wgsl").into()) });

        let buf = |label: &str, size: u64, usage: wgpu::BufferUsages| d.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false });
        let su = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC;
        let uu = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
        let st = [buf("stA", NP as u64 * 128, su), buf("stB", NP as u64 * 128, su)];
        let mat_buf = buf("mats", (db.table.len() * 4) as u64, su);
        // GPU 재질표 5행 x(셰이더에서 안 쓰던 칸)에 닻 강도 R(GPa, armor.rs 표적 저항)을 넣는다: 고정된 입자의 닻이 버티는 힘 = R × 단면 1칸² (phys.wgsl)
        let mut gtab = db.table.clone();
        for (m, st) in crate::armor::strength_table(&db).iter().enumerate() { gtab[(m * db.mtw + 5) * 4] = st[1]; }
        queue.write_buffer(&mat_buf, 0, bytemuck::cast_slice(&gtab));
        let grid = buf("grid", (w * h * 32) as u64, su);
        let relab = buf("relab", NP as u64 * 16, su);
        let spawn_cap = 1u64 << 20;
        let spawn_buf = buf("spawn", spawn_cap, su);
        let cnt_u = buf("cnt", 16, uu);
        let spawn_cnt_u = buf("spawn_cnt", 16, uu);
        let align = d.limits().min_uniform_buffer_offset_alignment as u64;
        let pu_stride = (std::mem::size_of::<PU>() as u64).div_ceil(align) * align;
        let su_stride = (std::mem::size_of::<SU>() as u64).div_ceil(align) * align;
        let phys_u = buf("phys_u", pu_stride * MAX_SUB as u64, uu);
        let shape_u = buf("shape_u", su_stride * MAX_SUB as u64, uu);
        let gsum_u = [buf("gsum0", 16, uu), buf("gsum1", 16, uu)];
        let splat_u = [buf("splat0", 64, uu), buf("splat1", 64, uu), buf("splat2", 64, uu), buf("splat3", 64, uu)];
        let field_u = buf("field_u", 16, uu);
        let draw_u = buf("draw_u", std::mem::size_of::<DU>() as u64, uu);
        let imp = buf("imp", NP as u64 * 4, su);
        // 관통 운동량 장부 (armor.wgsl → phys.wgsl): 입자마다 (받을 입자 번호+1, 이번 단계에 내가 얻은 운동량 xy, _)
        let xfer = buf("xfer", 9 * NP as u64 * 16, su | wgpu::BufferUsages::COPY_SRC);   // [0,NP) armor, [NP,3NP) phys 빠른 충돌 (단계 홀짝으로 번갈아), [3NP,4NP) 덩어리 입자의 실제 충격량(F_DPX, gsum이 읽음)
        let nb = (w.div_ceil(4) * h.div_ceil(4)) as u64;
        let slp = buf("sleep", (nb + 1 + NP as u64 + (GSW * GSW) as u64 + 1 + 2 * NP as u64 + 2 * (GSW * GSW) as u64) * 4, su);
        let lst = buf("awake", (96 + 3 * NP as u64) * 4, su | wgpu::BufferUsages::INDIRECT);
        let sol = buf("solo", (5 + NP as u64) * 4, su | wgpu::BufferUsages::INDIRECT);
        queue.write_buffer(&sol, 0, bytemuck::cast_slice(&[0u32, 0, 1, 1]));
        queue.write_buffer(&lst, (2 + NP as u64) * 4, bytemuck::cast_slice(&[6u32, 0, 0, 0]));
        let canvas_u = buf("canvas_u", 16, uu);

        let gs: Vec<Tex> = (0..7).map(|k| mk_tex(d, GSW, GSW, GF, &format!("gs{k}"))).collect();
        let blast = mk_tex(d, bw, bh, RF, "blast");
        let air = [mk_tex_st(d, aw, ah, RF, "air0"), mk_tex_st(d, aw, ah, RF, "air1")];
        let air_src = mk_tex(d, aw, ah, RF, "air_src");
        let air_bufs = crate::airwall::Bufs::new(d, queue, w, h, aw, ah);
        let at_bufs = crate::airtemp::AirTemp::bufs(d, aw, ah);
        let av_bufs = crate::airvap::AirVap::bufs(d, aw, ah);
        let nuc = [mk_tex(d, aw, ah, RF, "nuc0"), mk_tex(d, aw, ah, RF, "nuc1")];
        let n_src = mk_tex(d, aw, ah, RF, "n_src");
        let n_abs = mk_tex(d, aw, ah, RF, "n_abs");
        let target = mk_tex(d, w * DRAW_S, h * DRAW_S, wgpu::TextureFormat::Rgba8Unorm, "target");
        let fire = [mk_tex(d, w * DRAW_S / 2, h * DRAW_S / 2, RF, "fire0"), mk_tex(d, w * DRAW_S / 2, h * DRAW_S / 2, RF, "fire1")];
        let glow_now = mk_tex(d, w * DRAW_S / 2, h * DRAW_S / 2, RF, "glow_now");
        let lin = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("lin"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge, address_mode_v: wgpu::AddressMode::ClampToEdge, ..Default::default()
        });

        let cp = |m: &wgpu::ShaderModule, label: &str| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(label), layout: None, module: m, entry_point: Some("main"), compilation_options: Default::default(), cache: None });
        let add = Some(wgpu::BlendState { color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add }, alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add } });
        let rp = |m: &wgpu::ShaderModule, vs: &str, fs: &str, targets: &[(wgpu::TextureFormat, Option<wgpu::BlendState>)], topo: wgpu::PrimitiveTopology, label: &str| {
            let ts: Vec<Option<wgpu::ColorTargetState>> = targets.iter().map(|(f, b)| Some(wgpu::ColorTargetState { format: *f, blend: *b, write_mask: wgpu::ColorWrites::ALL })).collect();
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label), layout: None,
                vertex: wgpu::VertexState { module: m, entry_point: Some(vs), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState { module: m, entry_point: Some(fs), compilation_options: Default::default(), targets: &ts }),
                primitive: wgpu::PrimitiveState { topology: topo, ..Default::default() },
                depth_stencil: None, multisample: Default::default(), multiview_mask: None, cache: None,
            })
        };
        // 쓰기 마스크를 목표마다 정하는 판 (한 패스에서 목표 일부만 섞는 그리기)
        let rpm = |m: &wgpu::ShaderModule, vs: &str, fs: &str, masks: &[bool], blend: Option<wgpu::BlendState>, topo: wgpu::PrimitiveTopology, label: &str| {
            let ts: Vec<Option<wgpu::ColorTargetState>> = masks.iter().map(|on| Some(wgpu::ColorTargetState { format: GF, blend, write_mask: if *on { wgpu::ColorWrites::ALL } else { wgpu::ColorWrites::empty() } })).collect();
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label), layout: None,
                vertex: wgpu::VertexState { module: m, entry_point: Some(vs), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState { module: m, entry_point: Some(fs), compilation_options: Default::default(), targets: &ts }),
                primitive: wgpu::PrimitiveState { topology: topo, ..Default::default() },
                depth_stencil: None, multisample: Default::default(), multiview_mask: None, cache: None,
            })
        };
        use wgpu::PrimitiveTopology::{PointList, TriangleList};
        let p_bin = cp(&m_bin, "bin");
        let p_phys = cp(&m_phys, "phys");
        // 판 입자가 없을 때 쓸 가벼운 phys (판↔강체 쌍 한쪽 셈 LSM_ONE 끔): 쓰지 않는 갈래라도 레지스터를 잡아 판 휨을 꺼도 사격장이 +2.5 ms(데스크탑) 느렸다.
        // 자동 묶음 배치는 파이프라인끼리 못 나눠 바인드 그룹을 따로 만든다. PHYS_ONE_ALWAYS=1이면 늘 무거운 쪽
        let p_phys_lite = if consts.contains("const LSM_ONE: bool = true;") && std::env::var("PHYS_ONE_ALWAYS").is_err() {
            let src = format!("{}\n{}", consts.replace("const LSM_ONE: bool = true;", "const LSM_ONE: bool = false;"), include_str!("shaders/phys.wgsl"));
            let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("phys_lite"), source: wgpu::ShaderSource::Wgsl(src.into()) });
            Some(d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("phys_lite"), layout: None, module: &m, entry_point: Some("main"), compilation_options: Default::default(), cache: None }))
        } else { None };
        let p_wake = cp(&m_wake, "sleep");
        let p_solo = cp(&m_solo, "solo");
        let p_shape = cp(&m_shape, "shape");
        let p_spawn = cp(&m_spawn, "spawn");
        let cpe = |m: &wgpu::ShaderModule, e: &str| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(e), layout: None, module: m, entry_point: Some(e), compilation_options: Default::default(), cache: None });
        let p_sclr = cpe(&m_sclr, "clr"); let p_scpy = cpe(&m_sclr, "cpy");
        let p_gsum0 = rp(&m_gsum, "vs0", "fs3", &[(GF, add), (GF, add), (GF, add)], PointList, "gsum0");
        let p_gsum1 = rpm(&m_gsum, "vs1", "fs1m", &[true, true, false, false], add, PointList, "gsum1");
        let p_gsum1b = rpm(&m_gsum, "vs1b", "fs1bm", &[false, false, true, true], add, PointList, "gsum1b");
        let p_gclr = [rp(&m_gsum, "vsClr", "fsClr3", &[(GF, None), (GF, None), (GF, None)], TriangleList, "gsum_clr3"), rp(&m_gsum, "vsClr", "fsClr4", &[(GF, None), (GF, None), (GF, None), (GF, None)], TriangleList, "gsum_clr4")];
        let p_splat_blast = rp(&m_splat, "vs", "fs", &[(RF, add)], TriangleList, "splat_blast");
        let p_splat_air = rp(&m_splat, "vs", "fs", &[(RF, add)], TriangleList, "splat_air");
        let p_air2 = rp(&m_field, "vs", "air2", &[(RF, None)], TriangleList, "air2");
        let p_nuc = rp(&m_field, "vs", "nuc", &[(RF, None)], TriangleList, "nuc");
        let p_nsplat = rp(&m_nsplat, "vs", "fs", &[(RF, add), (RF, add)], PointList, "nsplat");
        let glow_trail = std::env::var("GLOW_TRAIL").map(|v| v != "0").unwrap_or(false);
        let p_glow = rp(&m_draw, if glow_trail { "vs_glow" } else { "vs_glow_keep" }, "fs_glow", &[(RF, add)], TriangleList, "glow");
        let p_glow_now = rp(&m_draw, "vs_glow_now", "fs_glow", &[(RF, add)], TriangleList, "glow_now");
        let p_fade = rp(&m_draw, "vs_full", "fs_fade", &[(RF, None)], TriangleList, "fade");
        let p_comp = rp(&m_draw, "vs_full", "fs_comp", &[(wgpu::TextureFormat::Rgba8Unorm, add)], TriangleList, "comp");
        let p_bg = rp(&m_draw, "vs_full", "fs_bg", &[(wgpu::TextureFormat::Rgba8Unorm, None)], TriangleList, "bg");
        let p_draw = rp(&m_draw, "vs", "fs", &[(wgpu::TextureFormat::Rgba8Unorm, Some(wgpu::BlendState::ALPHA_BLENDING))], TriangleList, "draw");

        let bg = |layout: wgpu::BindGroupLayout, entries: &[wgpu::BindGroupEntry]| d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &layout, entries });
        use wgpu::BindingResource as BR;
        fn tv(t: &Tex) -> wgpu::BindingResource<'_> { wgpu::BindingResource::TextureView(&t.view) }
        let detspread = crate::detspread::DetSpread::new(d, &consts, &st[0], &grid, &mat_buf, &slp, &lst);
        let propgas = crate::propgas::PropGas::new(d, &consts, &mat_buf, &st[0], w, h, NP);
        // 판 속 충격 전파 (shock.rs): 고폭약이 있을 때만 도는 따로 패스. HE_SHOCK=0이면 없음
        let shock = if std::env::var("HE_SHOCK").map(|v| v != "0").unwrap_or(true) { Some(crate::shock::Shock::new(d, &consts, &st[0], &grid, &mat_buf, &slp, &propgas.pg)) } else { None };
        let bdrop = buf("bdrop", NP as u64 * 4, su);
        let bin_ovf = std::env::var("BIN_OVF").map(|v| v != "0").unwrap_or(true);
        let g_bin = bg(p_bin.get_bind_group_layout(0), &[bge(0, st[0].as_entire_binding()), bge(1, grid.as_entire_binding()), bge(2, cnt_u.as_entire_binding()), bge(3, bdrop.as_entire_binding())]);
        // 넘친 칸 다시 넣기 (BIN_OVF=0이면 끔): 칸에 남는 입자가 실행마다 같게
        let p_bovf = if bin_ovf {
            let p = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("bin_ovf"), layout: None, module: &m_bin, entry_point: Some("ovf"), compilation_options: Default::default(), cache: None });
            let g = bg(p.get_bind_group_layout(0), &[bge(0, st[0].as_entire_binding()), bge(1, grid.as_entire_binding()), bge(2, cnt_u.as_entire_binding()), bge(3, bdrop.as_entire_binding())]);
            Some((p, g)) } else { None };
        // 칸 안 입자 순서 정렬 (BIN_SORT=0이면 끔): 실행마다 같은 결과
        let p_bsort = if std::env::var("BIN_SORT").map(|v| v != "0").unwrap_or(true) {
            let p = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("bin_sort"), layout: None, module: &m_bin, entry_point: Some("sortc"), compilation_options: Default::default(), cache: None });
            let g = bg(p.get_bind_group_layout(0), &[bge(0, st[0].as_entire_binding()), bge(1, grid.as_entire_binding()), bge(2, cnt_u.as_entire_binding())]);
            Some((p, g)) } else { None };
        fn ub(b: &wgpu::Buffer, off: u64, size: u64) -> wgpu::BindingResource<'_> { wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: b, offset: off, size: std::num::NonZeroU64::new(size) }) }
        let mk_gphys = |lay: wgpu::BindGroupLayout| -> Vec<wgpu::BindGroup> { (0..MAX_SUB).map(|s| bg(lay.clone(), &[
            bge(0, mat_buf.as_entire_binding()), bge(1, st[0].as_entire_binding()), bge(2, st[1].as_entire_binding()), bge(3, grid.as_entire_binding()),
            bge(4, tv(&gs[0])), bge(5, tv(&gs[1])), bge(6, tv(&nuc[0])), bge(7, tv(&air[0])), bge(8, tv(&blast)), bge(9, BR::Sampler(&lin)),
            bge(10, ub(&phys_u, s as u64 * pu_stride, std::mem::size_of::<PU>() as u64)), bge(11, imp.as_entire_binding()),
            bge(12, at_bufs.2.as_entire_binding()), bge(13, at_bufs.3.as_entire_binding()),
            bge(14, slp.as_entire_binding()), bge(15, lst.as_entire_binding()),
            bge(16, av_bufs.0.as_entire_binding()), bge(17, av_bufs.1.as_entire_binding()), bge(18, tv(&gs[2])), bge(19, xfer.as_entire_binding()), bge(20, tv(&gs[6])), bge(21, tv(&gs[5])),
            bge(22, propgas.pix.as_entire_binding()), bge(23, propgas.pg.as_entire_binding()), bge(24, sol.as_entire_binding()),
        ])).collect() };
        let g_phys = mk_gphys(p_phys.get_bind_group_layout(0));
        let p_phys_lite = p_phys_lite.map(|p| { let g = mk_gphys(p.get_bind_group_layout(0)); (p, g) });
        let g_solo: Vec<_> = (0..MAX_SUB).map(|s| bg(p_solo.get_bind_group_layout(0), &[
            bge(0, st[1].as_entire_binding()), bge(1, grid.as_entire_binding()), bge(2, ub(&phys_u, s as u64 * pu_stride, std::mem::size_of::<PU>() as u64)), bge(3, sol.as_entire_binding()),
        ])).collect();
        let g_wake: Vec<_> = (0..MAX_SUB).map(|s| bg(p_wake.get_bind_group_layout(0), &[
            bge(0, mat_buf.as_entire_binding()), bge(1, st[0].as_entire_binding()), bge(2, tv(&nuc[0])), bge(3, tv(&air[0])), bge(4, tv(&blast)), bge(5, BR::Sampler(&lin)),
            bge(6, ub(&phys_u, s as u64 * pu_stride, std::mem::size_of::<PU>() as u64)), bge(7, slp.as_entire_binding()), bge(8, lst.as_entire_binding()), bge(9, at_bufs.3.as_entire_binding()), bge(10, st[1].as_entire_binding()),
        ])).collect();
        let joint_jd = crate::joint::Joint::jd_buffer(d, GSW);
        let g_shape: Vec<_> = (0..MAX_SUB).map(|s| bg(p_shape.get_bind_group_layout(0), &[
            bge(0, mat_buf.as_entire_binding()), bge(1, st[1].as_entire_binding()), bge(2, st[0].as_entire_binding()),
            bge(3, tv(&gs[0])), bge(4, tv(&gs[1])), bge(5, tv(&gs[2])), bge(6, tv(&gs[3])), bge(7, tv(&gs[4])), bge(8, relab.as_entire_binding()),
            bge(9, ub(&shape_u, s as u64 * su_stride, std::mem::size_of::<SU>() as u64)), bge(10, joint_jd.as_entire_binding()), bge(11, tv(&gs[5])), bge(12, tv(&gs[6])), bge(13, lst.as_entire_binding()),
        ])).collect();
        let sclr_u = buf("sclr_u", 16, uu);
        let g_sclr = bg(p_sclr.get_bind_group_layout(0), &[bge(0, grid.as_entire_binding()), bge(1, lst.as_entire_binding()), bge(4, sclr_u.as_entire_binding()), bge(5, sol.as_entire_binding())]);
        let g_scpy = bg(p_scpy.get_bind_group_layout(0), &[bge(2, st[1].as_entire_binding()), bge(3, st[0].as_entire_binding()), bge(4, sclr_u.as_entire_binding())]);
        let g_spawn = bg(p_spawn.get_bind_group_layout(0), &[bge(0, st[0].as_entire_binding()), bge(1, spawn_buf.as_entire_binding()), bge(2, spawn_cnt_u.as_entire_binding()), bge(3, av_bufs.0.as_entire_binding())]);
        let g_gsum0 = bg(p_gsum0.get_bind_group_layout(0), &[bge(0, mat_buf.as_entire_binding()), bge(1, st[1].as_entire_binding()), bge(5, slp.as_entire_binding())]);
        let g_gsum1 = bg(p_gsum1.get_bind_group_layout(0), &[bge(0, mat_buf.as_entire_binding()), bge(1, st[1].as_entire_binding()), bge(2, tv(&gs[2])), bge(3, tv(&gs[0])), bge(4, tv(&gs[1])), bge(5, slp.as_entire_binding())]);
        let g_gsum1b = bg(p_gsum1b.get_bind_group_layout(0), &[bge(0, mat_buf.as_entire_binding()), bge(1, st[1].as_entire_binding()), bge(3, tv(&gs[0])), bge(4, tv(&gs[1])), bge(5, slp.as_entire_binding()), bge(6, xfer.as_entire_binding())]);
        let g_splat = [0, 1, 2, 3].map(|k| bg(p_splat_blast.get_bind_group_layout(0), &[bge(0, mat_buf.as_entire_binding()), bge(1, st[0].as_entire_binding()), bge(2, splat_u[k].as_entire_binding()), bge(3, air_bufs.mask.as_entire_binding())]));
        let airwave = crate::airwave::AirWave::new(d, &consts, [&air[0].view, &air[1].view], &air_src.view, &air_bufs.faces, &at_bufs.3, aw, ah, db.sub);
        let g_air2 = bg(p_air2.get_bind_group_layout(0), &[bge(0, tv(&air[1])), bge(3, BR::Sampler(&lin)), bge(5, air_bufs.faces.as_entire_binding())]);
        let g_nuc = [0, 1].map(|k| bg(p_nuc.get_bind_group_layout(0), &[bge(0, tv(&nuc[k])), bge(1, tv(&n_src)), bge(2, tv(&n_abs)), bge(4, field_u.as_entire_binding())]));
        let g_nsplat = bg(p_nsplat.get_bind_group_layout(0), &[bge(0, mat_buf.as_entire_binding()), bge(1, st[0].as_entire_binding())]);
        let g_bg = bg(p_bg.get_bind_group_layout(0), &[bge(2, tv(&air[0])), bge(3, tv(&nuc[0])), bge(4, BR::Sampler(&lin)), bge(5, draw_u.as_entire_binding()), bge(8, at_bufs.3.as_entire_binding())]);
        let g_glow = bg(p_glow.get_bind_group_layout(0), &[bge(0, mat_buf.as_entire_binding()), bge(1, st[0].as_entire_binding()), bge(5, draw_u.as_entire_binding())]);
        let g_glow_now = bg(p_glow_now.get_bind_group_layout(0), &[bge(0, mat_buf.as_entire_binding()), bge(1, st[0].as_entire_binding()), bge(5, draw_u.as_entire_binding())]);
        let g_fade = [0, 1].map(|k| bg(p_fade.get_bind_group_layout(0), &[bge(4, BR::Sampler(&lin)), bge(5, draw_u.as_entire_binding()), bge(6, tv(&fire[k]))]));
        let g_comp = [0, 1].map(|k| bg(p_comp.get_bind_group_layout(0), &[bge(4, BR::Sampler(&lin)), bge(5, draw_u.as_entire_binding()), bge(6, tv(&fire[k])), bge(9, tv(&glow_now))]));
        let g_draw = bg(p_draw.get_bind_group_layout(0), &[bge(0, mat_buf.as_entire_binding()), bge(1, st[0].as_entire_binding()), bge(3, tv(&nuc[0])), bge(4, BR::Sampler(&lin)), bge(5, draw_u.as_entire_binding()), bge(7, imp.as_entire_binding())]);

        let world = crate::world::World::new(d, queue, &consts, &db, MAX_SUB, crate::world::Bufs { mats: &mat_buf, st_a: &st[0], grid: &grid, air: &air[0].view });
        let fx = crate::fx::Fx::new(d, queue, crate::fx::Shared {
            consts: &consts, mat_buf: &mat_buf, st0: &st[0], grid: &grid, air0: &air[0].view, faces: &air_bufs.faces, target: &target.view,
            w, h, aw, ah, tw: w * DRAW_S, th: h * DRAW_S,
        });
        let circuit = crate::circuit::Circuit::new(d, queue, &db, GSW, NP, MAX_SUB, crate::circuit::Bufs { mats: &mat_buf, st_a: &st[0], st_b: &st[1], grid: &grid, air: &air[0].view });
        let bondfix = crate::bondfix::BondFix::new(d, &consts, &mat_buf, &st[0], NP);
        let joint = crate::joint::Joint::new(d, &consts, &mat_buf, &st[0], [&gs[0].view, &gs[1].view, &gs[2].view, &gs[4].view], &joint_jd, GSW);
        let heavy = crate::heavy::Heavy::new(d, &consts, [&gs[0].view, &gs[1].view, &gs[2].view, &gs[4].view, &gs[5].view, &gs[6].view], &joint_jd, [&st[0], &st[1]], GSW);
        let gsplit = crate::gsplit::Gsplit::new(d, &consts, &mat_buf, &st[1], &relab, NP);
        let lsm = crate::lsm::Lsm::new(d, &consts, &mat_buf, &st[0], NP);
        let mpm = crate::mpm::Mpm::new(d, &consts, &mat_buf, &st[0], &xfer, w, h);
        let shoot = crate::shoot::ShootGpu::new(d, &consts, &mat_buf, &st[0], &grid, &air[0].view, &lin);
        let airtemp = crate::airtemp::AirTemp::new(d, &consts, at_bufs, &air_bufs.mask, &air_bufs.faces, &air[0].view, aw, ah, db.amb);
        let airvap = crate::airvap::AirVap::new(d, &consts, av_bufs, &air_bufs.mask, &air_bufs.faces, &air[0].view, &airtemp.tc, aw, ah);
        let airwall = crate::airwall::AirWall::new(d, &consts, &mat_buf, &st[0], &air_bufs, circuit.wall_buf(), aw, ah, NP, &cnt_u, &propgas.pix, &propgas.wall);
        let armor = crate::armor::ArmorGpu::new(d, queue, &consts, &db, &mat_buf, &st[0], &grid, &xfer, &lst);
        let n = NP as usize;
        let mut e = Engine {
            circuit,
            airwall, air_bufs, airtemp, airvap, airwave, detspread, shock, propgas, condense_on: true, cond_last: Vec::new(), fresh_wait: false,
            world,
            device: d.clone(), queue: queue.clone(), phys: Phys::default(), w, h, aw, ah, bw, bh,
            st, grid, relab, spawn_buf, spawn_cap, cnt_u, spawn_cnt_u, phys_u, shape_u, gsum_u, splat_u, field_u, draw_u, canvas_u,
            gs, blast, air, air_src, nuc, n_src, n_abs, target, fire, fire_cur: 0, imp, slp, lst, nb: nb as u32, p_wake, g_wake, p_solo, g_solo, _sol: sol, solo_on: std::env::var("SOLO_MARCH").map(|v| v != "0").unwrap_or(true), solo_live: false, solo_go: false, p_glow, p_glow_now: if glow_trail { None } else { Some(p_glow_now) }, g_glow_now, glow_now, p_fade, p_comp, g_glow, g_fade, g_comp,
            p_sclr, p_scpy, g_sclr, g_scpy, sclr_u,
            p_bin, p_bsort, p_bovf, _bdrop: bdrop, p_phys, p_phys_lite, p_shape, p_spawn, p_gsum0, p_gsum1, p_gsum1b, g_gsum1b, p_gclr, p_splat_blast, p_splat_air, p_air2, p_nuc, p_nsplat, p_bg, p_draw,
            g_bin, g_phys, g_shape, g_spawn, g_gsum0, g_gsum1, g_splat, g_air2, g_nuc, g_nsplat, g_bg, g_draw,
            pu_stride, su_stride,
            high_water: 0, free_list: Vec::new(), in_free: vec![false; n], spawned_at: vec![u64::MAX; n], spawn_recs: Vec::new(),
            frame_no: 0, step_count: 0, fiss_clear: true,
            op: Op { grab_idx: -1, ..Default::default() }, tool_q: Default::default(), launch: None, rel: None, booms: Vec::new(), air_tools: Vec::new(),
            grav_dir: 1.0, edge_mode: 0, sub_steps: db.sub, group_seq: 10.0, relab_on: false, relab_quiet: false, relab_cpu: Vec::new(), merged: Default::default(),
            rb: Readback { data: vec![[0.0; 4]; n * 8], n: 0, frame: 0, alive: 0, moving: 0, nuc: Vec::new(), air: Vec::new(), air_heat_j: 0.0, hum: Vec::new(), air_vapor_g: 0.0 }, pending_rb: None, pending_nuc: None, pending_air: None, prof: None, pace: Default::default(), awake_rb: None, awake_seen: (0, u32::MAX), ev_frame: 0, ev_all: 0, devs_live: false, blast_dirty: true, nosleep: std::env::var("NO_SLEEP").is_ok(), idle: false, need: Need::default(), 
            heavy, plate_mid: true, plate_lip: true, plate_r: std::env::var("PLATE_R").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(16.0), heavy_target: std::env::var("HEAVY_TARGET").map(|v| v != "0").unwrap_or(true), rigid: true, trace: std::env::var("BS_TRACE").ok().and_then(|v| v.parse::<u32>().ok()).map(|i| (d.create_buffer(&wgpu::BufferDescriptor { label: Some("trace"), size: (MAX_SUB * 5 * 128) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false }), i)), trace_out: Vec::new(), trace_on: false, joint_auto: std::env::var("JOINT_AUTO").map(|v| v != "0").unwrap_or(true), joint_done: Default::default(), joint_seen: Default::default(), joint_never: Default::default(), aimed: Default::default(), mpm_part: Default::default(), plate_parent: Default::default(), plate_quiet: (0, 0.0), plate_rest_ref: Default::default(), lsm_was: Default::default(), plate_rest_pend: None, struck: Default::default(), crater: Vec::new(), crater_ax: Default::default(), gsplit, gs_live: false, sup_l: 0.0, launch_hold: false, t_enc: 0.0, t_submit: 0.0, lsm, mpm, plate_mpm, lsm_mode: std::env::var("PLATE_MODE").map(|v| v != "joint").unwrap_or(true), lsm_done: Default::default(), glow_age: 0.0, fx, view: 1, show_grid: true, air_due: true, dt: 1.0, vfast: 0.0, vfast_frame: 0, vf_gpu: f32::NAN, vlast: usize::MAX, hyper_left: 0, touch_frame: 0, gmax: 0.0, sub_dt: 1.0, split: 1, sub_budget: std::env::var("SUB_BUDGET").ok().and_then(|v| v.parse().ok()).unwrap_or(48 * 32), time_scale: 1.0, pg_clears: 0, det_w: (u64::MAX, Vec::new(), 0), det_pf: 0, det_ev: 0, sim_t: 0.0, vbump: 0.0, vbump_frame: 0, vcap: VCAP, vcap_frame: 0, rng: 0x9E3779B97F4A7C15, shoot, armor, xfer_buf: xfer.clone(), dbg_st: if std::env::var("LED_DBG").is_ok() { let mk = |l| d.create_buffer(&wgpu::BufferDescriptor { label: Some(l), size: NP as u64 * 128, usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }); Some((mk("dbg_pre"), mk("dbg_post"), mk("dbg_phys"), mk("dbg_shape"))) } else { None }, bondfix, joint,
            db,
        };
        let _ = (e.aw, e.ah, e.bw, e.bh, K_SOLID);
        e.reset();
        e
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13; self.rng ^= self.rng >> 7; self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }

    // ---- 칸 관리와 입자 만들기
    fn alloc_slot(&mut self) -> Option<u32> {
        while let Some(s) = self.free_list.pop() { self.in_free[s as usize] = false; if s < self.high_water { return Some(s); } }
        if self.high_water >= NP { return None; }
        self.high_water += 1;
        Some(self.high_water - 1)
    }
    pub fn spawn(&mut self, x: f32, y: f32, t: usize, mut o: SpawnOpt) -> Option<u32> {
        crate::fx::on_spawn(self, t, &mut o);
        let s = self.alloc_slot()?;
        self.gmax = self.gmax.max(o.group);
        self.bump_v((o.vx * o.vx + o.vy * o.vy).sqrt());
        let m = &self.db.mats[t];
        let mut fl = o.flags;
        if m.pin { fl |= F_PIN; }
        if m.kind == K_SOLID && fl & F_BROKEN == 0 { fl |= F_FRESH; }
        let sub = self.db.sub as f32;
        let mut aux = o.aux.unwrap_or(0.0);
        if o.aux.is_none() {
            if t == self.db.id("FIRE") { aux = (10.0 + self.rand() * 20.0) * sub; }
            if t == self.db.id("SMOKE") { aux = (60.0 + self.rand() * 120.0) * sub; }
            if t == self.db.id("MOLTEN") { aux = self.db.id("STONE") as f32; }
        }
        let m = &self.db.mats[t];
        self.spawn_recs.push([s as f32, 0.0, 0.0, 0.0]);
        self.spawn_recs.push([x, y, o.vx, o.vy]);
        self.spawn_recs.push([t as f32, o.temp.unwrap_or(m.t0), o.hp.unwrap_or(m.hp), aux]);
        self.spawn_recs.push([o.group, fl as f32, o.elec, o.deco]);
        self.spawned_at[s as usize] = self.frame_no + 1;
        Some(s)
    }
    pub fn flush_spawns(&mut self, enc: &mut wgpu::CommandEncoder) {
        let n = self.spawn_recs.len() / 4;
        if n == 0 { return; }
        let bytes = (self.spawn_recs.len() * 16) as u64;
        if bytes > self.spawn_cap {
            // 너무 많으면 나눠서 다음 프레임으로
            let keep = (self.spawn_cap / 64) as usize * 4;
            let rest = self.spawn_recs.split_off(keep);
            self.queue.write_buffer(&self.spawn_buf, 0, bytemuck::cast_slice(&self.spawn_recs));
            self.spawn_recs = rest;
            // 남은 입자는 다음 프레임에야 들어가니, 그 전에 읽은 결과에서 빈 칸으로 쳐서 잘라 내지 않게 한다
            let later = self.frame_no + 2;
            for r in self.spawn_recs.chunks(4) { self.spawned_at[r[0][0] as usize] = later; }
        } else {
            self.queue.write_buffer(&self.spawn_buf, 0, bytemuck::cast_slice(&self.spawn_recs));
            self.spawn_recs.clear();
        }
        let cnt = (bytes.min(self.spawn_cap) / 64) as u32;
        self.queue.write_buffer(&self.spawn_cnt_u, 0, bytemuck::cast_slice(&[cnt, 0, 0, 0]));
        let mut cp = enc.begin_compute_pass(&Default::default());
        cp.set_pipeline(&self.p_spawn); cp.set_bind_group(0, &self.g_spawn, &[]);
        cp.dispatch_workgroups(cnt.div_ceil(64), 1, 1);
    }

    pub fn reset(&mut self) {
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.clear_buffer(&self.st[0], 0, None); enc.clear_buffer(&self.st[1], 0, None); enc.clear_buffer(&self.imp, 0, None); enc.clear_buffer(&self.relab, 0, None); enc.clear_buffer(&self.slp, 0, None);
        self.clear_pg(&mut enc);
        for t in [&self.air[0], &self.air[1], &self.air_src, &self.nuc[0], &self.nuc[1], &self.n_src, &self.n_abs, &self.blast] { clear_tex(&mut enc, &t.view); }
        for t in self.gs.iter().chain(self.fire.iter()) { clear_tex(&mut enc, &t.view); }
        self.airwave.reset();
        self.queue.submit([enc.finish()]);
        self.sim_t = 0.0;
        self.det_w = (self.frame_no, Vec::new(), 0);
        self.lsm.reset(); self.mpm.reset(); self.lsm_done.clear(); self.struck.clear(); self.mpm_part.clear(); self.plate_parent.clear(); self.plate_quiet = (0, 0.0); self.plate_rest_ref.clear(); self.plate_rest_pend = None; self.aimed.clear(); self.crater.clear(); self.crater_ax.clear();
        self.high_water = 0; self.free_list.clear(); self.in_free.fill(false); self.spawned_at.fill(u64::MAX); self.spawn_recs.clear();
        self.rb.data.iter_mut().for_each(|v| *v = [0.0; 4]); self.rb.n = 0; self.rb.alive = 0;
        self.pending_rb = None;
        self.world.reset();
        self.fx.reset();
        self.circuit.reset();
        self.pending_nuc = None; self.rb.nuc.iter_mut().for_each(|v| *v = [0.0; 4]);
        self.air_bufs.open_all(&self.queue, self.aw, self.ah);
        self.airtemp.reset(&self.queue);
        self.airvap.reset(&self.queue);
        self.pending_air = None; self.rb.air.clear(); self.rb.air_heat_j = 0.0; self.rb.hum.clear(); self.rb.air_vapor_g = 0.0;
    }

    /// 시간 간격 dt0인 세부 단계 하나를 빠른 입자(막 쏘려는 것 포함) 때문에 몇으로 쪼개게 되는지. frame의 need와 같은 식, 예산까지만
    pub fn fine_split(&self, dt0: f32) -> u32 {
        let lv = self.launch.as_ref().map_or(0.0, |l| (l.vel[0] * l.vel[0] + l.vel[1] * l.vel[1]).sqrt());
        ((self.vfast.max(lv) * dt0) / split_cell() - 1e-3).ceil().clamp(1.0, self.sub_budget.max(1) as f32) as u32
    }

    // ---- 한 프레임: 세부 단계 여러 번 + 공기·방사선
    /// 한 화면 프레임. 모든 힘이 같은 실제 시간을 쓴다 (세부단계 dt=1 = 1/(60·sub)초, 칸 = CELL_M).
    /// 빠른 입자가 있으면 한 세부단계에 0.45칸 넘게 움직이지 않도록 세부단계를 필요한 만큼 쪼갠다 (게임 시간은 그대로).
    /// 쪼갠 단계가 sub_budget을 넘으면 그만큼만 돌리고 게임 시간이 실제보다 느리게 흐른다 (time_scale < 1, 화면에 표시).
    /// sub_budget 기본은 기본 세부단계의 32배 (SUB_BUDGET으로 바꿈). 낮추면 맞는 프레임 멈춤은 줄지만 게임 시간이 자동으로 느려진다(사용자가 싫어함)
    pub fn frame(&mut self, run: bool, freeze_once: bool) {
        if !run { self.time_scale = 1.0; return self.frame_chunk(false, freeze_once, 0, self.dt); }
        if let Some(l) = &self.launch { let v = (l.vel[0] * l.vel[0] + l.vel[1] * l.vel[1]).sqrt(); self.bump_v(v); }
        // TOUCH_SPLIT: 쏘는 프레임은 GPU 읽기가 아직 없으니, 지난 읽기로 탄 길 앞 3프레임 거리 안에 남의 고체가 있는지 CPU에서 본다
        if touch_split() && !self.launch_hold { if let Some(l) = self.launch.clone() { if self.launch_touch(&l) { self.touch_frame = self.frame_no.max(1); if std::env::var("SPLIT_DBG").is_ok() { eprintln!("쏘는 프레임 f{} 탄 길 앞에 표적: 잘게 쪼갬", self.frame_no); } } } }
        self.launch_hold = false;
        // 조각낸 판을 통째로 발사하면: 이번 프레임에 조각을 원래 덩어리로 합치고 다음 프레임에 쏜다 (발사는 덩어리 하나만 고른다)
        if let Some(g) = self.launch.as_ref().filter(|l| l.kind == 1).map(|l| l.group.round() as i64) {
            if let Some(&o) = self.joint_done.get(&g) {
                if !self.relab_on { self.unjoint(Some(o)); if let Some(l) = self.launch.as_mut() { l.group = o as f32; } }
                self.launch_hold = true;
            }
            if self.lsm_done.contains_key(&g) { self.unlsm(Some(g)); self.launch_hold = true; }
            self.joint_never.insert(self.launch.as_ref().map(|l| l.group.round() as i64).unwrap_or(g));
        }
        // 금속판 휨: 쏘는 순간 탄 길에 있는 연성 금속을 찾아 맞을 자리를 판 계산으로 바꿔 둔다 (기다리지 않고, 큰 구조는 그 둘레만)
        // 실험 "무거운 표적": 쏘는 순간 탄 길에서 처음 맞는 고체 덩어리에 숨은 깊이 무게를 단다 (판 휨과 따로)
        if self.heavy_target && self.rigid && !self.launch_hold { if let Some(l) = self.launch.clone() { self.heavy_aim(&l); } }
        // 세부 단계 덩어리 나누기(GSPLIT): 쏘는 순간 탄 길의 덩어리를 바로 지켜본다 (보통 속도에선 첫 프레임 안에 다 맞고 끝난다)
        if self.gsplit.is_some() && self.rigid && !self.launch_hold { if let Some(l) = self.launch.clone() { let lim = self.rb.n.min(self.rb.data.len() / 8); self.gs_pick(lim, Some(&l)); } }
        if !self.launch_hold { if let Some(l) = self.launch.clone() { self.shatter_aim(&l); } }
        if self.joint_auto && self.plate_mpm && self.rigid && !self.launch_hold && launch_aim() { if let Some(l) = self.launch.clone() { let t = std::time::Instant::now(); self.plate_aim(&l); if std::env::var("PLATE_FT").is_ok() { eprintln!("PLATE_FT 쏠 때 plate_aim {:.2} ms", t.elapsed().as_secs_f64() * 1e3); } } }
        else if self.launch.is_some() && std::env::var("PLATE_DBG").is_ok() { eprintln!("판 휨 조준 안 함: auto {} mpm {} rigid {} hold {}", self.joint_auto, self.plate_mpm, self.rigid, self.launch_hold); }
        let dt0 = if self.dt > 0.0 && self.dt < 1.0 { self.dt } else { 1.0 };
        self.glow_age += dt0;
        let base = self.sub_steps.max(1) as usize;
        // TOUCH_SPLIT: 빠른 탄이 표적에 맞닿은 묶음(읽기가 1~2묶음 늦다) 뒤 TOUCH_HOLD 묶음 동안만 TOUCH_CELL칸으로 잘게
        let touch = touch_split() && self.touch_frame > 0 && self.frame_no <= self.touch_frame + touch_hold();
        let sc = if touch { touch_cell() } else { split_cell() };
        // VFAST_MIN(시험): 세부 단계 쪼갬을 이 빠르기(칸/프레임) 이상으로 강제 (다른 빠른 것 — 화약 가스 등 — 이 있는 장면 흉내)
        let vf_min = std::env::var("VFAST_MIN").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
        let need = ((self.vfast.max(vf_min).min(self.vcap) * dt0) / sc - 1e-3).ceil().clamp(1.0, 1e9) as usize;
        let mut total = base * need;
        let mut sdt = dt0 / need as f32;
        // 고폭약이 터지는 동안(폭굉 대기·생성 가스가 있을 때)은 세부 단계 예산을 HE_BUDGET배(기본 8)로: 폭발 첫 몇 프레임이 예산(32배)을 꽉 채워
        // 실제 GPU에서 0.8초씩 멈췄다. 넘는 만큼은 게임 시간이 느려진다(물리는 같은 세부 단계 dt로 돈다)
        let budget = if self.need.he_live { (self.sub_budget as usize).min(he_budget() * base) } else { self.sub_budget as usize }.max(base);
        if total > budget { total = budget; sdt = (dt0 * base as f32 / budget as f32).min(sc / self.vfast.max(1e-6)); }
        self.time_scale = (total as f32 * sdt) / (base as f32 * dt0);
        self.split = need as u32; self.sub_dt = sdt;
        // 세부 단계 dt=1 하나 = FRAME_S / db.sub 초 (물리 상수가 이 척도로 정해져 있다)
        self.sim_t += total as f64 * sdt as f64 * (FRAME_S as f64 / self.db.sub.max(1) as f64);
        if std::env::var("SPLIT_DBG").is_ok() && need > 1 { eprintln!("split f{} {} vfast {:.3}", self.frame_no, need, self.vfast); }
        let pdt = if total > base || dt0 < 1.0 { sdt } else { self.dt };
        // MAX_SUB 단계씩 나눠 제출한다. 공기·방사선은 마지막 묶음에서만
        let air = self.air_due;
        // ADAPT_SPLIT(기본 켬, =0 예전): 한 프레임을 ADAPT_K(4) 묶음으로 나눠, 묶음 끝마다 GPU가 잰 최고 속도(마지막 세부 단계)를 기다려 읽고 다음 묶음의 쪼갬을 다시 정한다.
        // 발사 프레임은 탄 속도로 프레임 전체를 잘게 쪼갰다(포탄 800 → 51배, 노트북 f0 약 0.5초): 탄이 표적을 지나 화면 밖으로 사라지거나 서면 나머지 묶음은 덜 쪼갠다.
        // 12-08 claude/adapt-split-main 34df4dc를 지금 main에 옮김(그때 보류 원인 바닥 미끄러짐·dance 걸림은 끔에서도 나와 FRIC_LED 쪽이었음)
        // 보통 탄(VCAP 아래)은 예전 그대로 둔다: 거기까지 켜려면 실제 GPU에서 pen_suite·s:range 비교가 먼저다
        if self.vfast > VCAP { self.hyper_left = HYPER_FRAMES; } else { self.hyper_left = self.hyper_left.saturating_sub(1); }
        if adapt_split() && need >= adapt_min() && (self.hyper_left > 0 || adapt_all()) {
            let k = adapt_k().clamp(2, base.max(2)); let bsz = base.div_ceil(k); let cap = (budget / base).max(1);
            // 기본 세부 단계 하나가 흘리는 게임 시간 tau는 예전 식(total·sdt/base)과 같게: 켬·끔이 프레임마다 같은 게임 시간을 흘려야 한다
            let tau = total as f32 * sdt / base as f32;
            let (mut bleft, mut cur) = (base, need); let mut cov = 0.0f32;
            let pcap = self.pace.chunk(MAX_SUB);
            while bleft > 0 {
                let nb = bleft.min(bsz); bleft -= nb;
                let c2 = cur.clamp(1, cap); let sd = tau / c2 as f32;
                let pdt = if c2 > 1 || dt0 < 1.0 || (sd - self.dt).abs() > 1e-6 { sd } else { self.dt }; cov += (nb * c2) as f32 * sd;
                self.split = c2 as u32; self.sub_dt = sd;
                let mut left = nb * c2; let mut ci = 0usize;
                while left > 0 {
                    let c = left.min(pcap); left -= c;
                    if pcap < MAX_SUB && ci > 0 { self.pace.wait(&self.device); }
                    let last = left == 0 && bleft > 0;
                    // 묶음 끝 값을 새로 받으려면 걸려 있던 읽기를 먼저 비운다 (걸려 있으면 새 읽기를 안 건다)
                    if last && self.awake_rb.is_some() { let _ = self.device.poll(wgpu::PollType::wait_indefinitely()); self.awake_poll(); }
                    self.vlast = if last { c - 1 } else { usize::MAX };
                    self.air_due = air && left == 0 && bleft == 0;
                    self.frame_chunk(true, false, c, pdt);
                    self.pace.submitted(&self.queue, c as u32); ci += 1;
                }
                self.vlast = usize::MAX;
                if bleft > 0 {
                    self.vf_gpu = f32::NAN;
                    let _ = self.device.poll(wgpu::PollType::wait_indefinitely()); self.awake_poll();
                    let sc2 = if touch_split() && self.touch_frame > 0 && self.frame_no <= self.touch_frame + touch_hold() { touch_cell() } else { split_cell() };
                    if self.vf_gpu.is_finite() { let vcur = self.vf_gpu.min(self.vcap); let n2 = ((vcur * tau) / sc2 - 1e-3).ceil().max(1.0) as usize;
                        if std::env::var("SPLIT_DBG").is_ok() { eprintln!("adapt f{} 남은 {bleft} 쪼갬 {c2} → {n2}", self.frame_no); } cur = n2; }
                }
            }
            // 게임 시간: 위에서 예전 식(total·sdt)으로 더해 둔 것을 실제로 돈 만큼으로 고친다
            self.sim_t += (cov - total as f32 * sdt) as f64 * (FRAME_S as f64 / self.db.sub.max(1) as f64);
            self.time_scale = cov / (base as f32 * dt0);
            if std::env::var("SPLIT_DBG").is_ok() { eprintln!("adapt f{} 게임 시간 {:.5} (예전 식 {:.5})", self.frame_no, cov, total as f32 * sdt); }
            self.air_due = air;
            if std::env::var("AWAKE_DBG").is_ok() { let n = self.awake_count(); eprintln!("awake f{} {} idle {}", self.frame_no, n, self.idle); }
            return;
        }
        let mut left = total; let mut ci = 0usize;
        // 한 번에 GPU에 내는 일을 pace.chunk_ms(기본 250 ms) 안쪽으로: 무거운 장면에서만 MAX_SUB보다 잘게 나누고, 그때는 앞 묶음이 끝난 뒤 다음 묶음을 낸다
        // (몇 초짜리 일을 한 번에 몰아 내면 GPU가 오래 붙잡혀 장치가 끊겼다: 데스크탑 shardlab-crash.txt 21건)
        self.pace.update();
        let cap = self.pace.chunk(MAX_SUB);
        let paced = cap < MAX_SUB && total > cap;
        if paced { self.pace.split_frames += 1; if std::env::var("PACE_DBG").is_ok() { eprintln!("pace f{} {total}단계를 {cap}씩 (세부 단계당 {:.2} ms)", self.frame_no, self.pace.ms_sub); } }
        while left > 0 {
            let c = left.min(cap);
            if paced && ci > 0 { self.pace.wait(&self.device); }
            let s0 = total - left;
            left -= c;
            self.air_due = air && left == 0;
            self.frame_chunk(true, false, c, pdt);
            self.pace.submitted(&self.queue, c as u32);
            if self.trace_on && self.trace.is_some() { self.trace_read(c, s0, ci, total); }
            ci += 1;
        }
        self.air_due = air;
        if std::env::var("AWAKE_DBG").is_ok() { let n = self.awake_count(); eprintln!("awake f{} {} idle {}", self.frame_no, n, self.idle); }
    }

    /// 세부 단계들의 명령 기록 (frame_chunk 안쪽 반복). &self만 쓰니 여러 스레드가 나눠 기록할 수 있다 (발사 렉 3단계)
    fn rec_subs(&self, enc: &mut wgpu::CommandEncoder, range: std::ops::Range<usize>, c: &SubCtx, prof: &mut Option<prof::Prof>) {
        macro_rules! mk { ($l:expr) => { if let Some(p) = prof.as_mut() { p.mark(enc, $l); } } }
        for s in range {
            if c.idle {
                if c.air_n[s] > 0 && self.airwave.encode_n(enc, c.air_n[s]) { clear_tex(enc, &self.air_src.view); }
                if s == 0 {
                    enc.clear_buffer(&self.lst, 0, Some(4));
                    let mut cp = enc.begin_compute_pass(&Default::default());
                    cp.set_pipeline(&self.p_wake); cp.set_bind_group(0, &self.g_wake[s], &[]); cp.dispatch_workgroups(c.wg, 1, 1);
                }
                continue;
            }
            // ADAPT_SPLIT: 묶음 마지막 세부 단계의 sleep 패스만 최고 속도를 남기게 (묶음 전체 최댓값이 아니라 끝 무렵 속도로 다음 묶음 쪼갬을 정함)
            if s == c.vlast { enc.clear_buffer(&self.lst, (1 + NP as u64) * 4, Some(4)); }
            if c.old_clr {
                enc.clear_buffer(&self.grid, 0, Some(self.w as u64 * self.h as u64 * 4));   // 칸 개수만 (shaders/common.wgsl GOFF)
                enc.clear_buffer(&self.lst, 0, Some(4));
                enc.clear_buffer(&self.lst, (3 + NP as u64) * 4, Some(4));
                enc.clear_buffer(&self._sol, 0, Some(8));
            }
            mk!("grid_clear");
            if let Some((a, _, _, _)) = &self.dbg_st { enc.copy_buffer_to_buffer(&self.st[0], 0, a, 0, c.nv as u64 * 128); }
            if self.trace_on { if let Some((tb, ti)) = &self.trace { enc.copy_buffer_to_buffer(&self.st[0], *ti as u64 * 128, tb, ((s * 5 + 0) * 128) as u64, 128); } }
            {
                let mut cp = enc.begin_compute_pass(&Default::default());
                // 칸 지우기·목록 수 지우기를 같은 계산 패스의 디스패치로 (sclr.wgsl, 패스 밖 명령을 줄임)
                if !c.old_clr { cp.set_pipeline(&self.p_sclr); cp.set_bind_group(0, &self.g_sclr, &[]); let (x, y) = c.wg2(c.ncell.div_ceil(256)); cp.dispatch_workgroups(x, y, 1); }
                cp.set_pipeline(&self.p_bin); cp.set_bind_group(0, &self.g_bin, &[]); cp.dispatch_workgroups(c.wg, 1, 1);
                if let Some((p, g)) = &self.p_bovf { cp.set_pipeline(p); cp.set_bind_group(0, g, &[]); cp.dispatch_workgroups(c.wg, 1, 1); }
                if let Some((p, g)) = &self.p_bsort { cp.set_pipeline(p); cp.set_bind_group(0, g, &[]); cp.dispatch_workgroups(c.wg, 1, 1); }
                if c.split_pass { drop(cp); mk!("bin"); cp = enc.begin_compute_pass(&Default::default()); }
                if !c.freeze { if c.do_gas { self.airwall.gas_save(&mut cp, c.wg); } if c.do_armor { if arm_snap() { drop(cp); enc.copy_buffer_to_buffer(&self.st[0], 0, &self.armor.snap, 0, c.nv as u64 * 128); cp = enc.begin_compute_pass(&Default::default()); } self.armor.dispatch(&mut cp, s, c.wg); } }
                if let Some((_, b, _, _)) = &self.dbg_st { drop(cp); enc.copy_buffer_to_buffer(&self.st[0], 0, b, 0, c.nv as u64 * 128); cp = enc.begin_compute_pass(&Default::default()); }
                if self.trace_on && self.trace.is_some() { drop(cp); if self.trace_on { if let Some((tb, ti)) = &self.trace { enc.copy_buffer_to_buffer(&self.st[0], *ti as u64 * 128, tb, ((s * 5 + 1) * 128) as u64, 128); } } cp = enc.begin_compute_pass(&Default::default()); }
                if c.split_pass { drop(cp); mk!("armor+gas_save"); cp = enc.begin_compute_pass(&Default::default()); }
                // 잠자기 판정: 깨어 있는 입자 번호만 모은다 (sleep.wgsl)
                cp.set_pipeline(&self.p_wake); cp.set_bind_group(0, &self.g_wake[s], &[]); cp.dispatch_workgroups(c.wg, 1, 1);
                // 화약 연소 가스: 갇힌 부피 → 압력 → 면 힘 (가스가 없으면 간접 디스패치 0)
                if !c.freeze { if c.do_pg { self.propgas.dispatch(&mut cp); } else if s == 0 { self.propgas.idle(&mut cp); } }
                // 잠든 입자는 sleep 패스가 A→B로 옮겨 두고(예전엔 따로 통째 복사), phys는 깨어 있는 입자만 B에 쓴다.
                // 같은 계산 패스 안에서 이어 돌린다 (wgpu는 디스패치마다 따로 동기화하니 결과는 같고, 쪼갠 세부 단계마다 패스 하나를 덜 만든다)
                if c.split_pass { drop(cp); mk!("sleep"); cp = enc.begin_compute_pass(&Default::default()); }
                let (pp, gp) = match &self.p_phys_lite { Some((l, g)) if !self.mpm.live() && !self.lsm.live => (l, &g[s]), _ => (&self.p_phys, &self.g_phys[s]) };
                cp.set_pipeline(pp); cp.set_bind_group(0, gp, &[]); cp.dispatch_workgroups(c.wg, 1, 1);
                // 홀로 나는 낱개 조각 행진 (solo.wgsl): phys가 모은 후보만 (간접 디스패치). 후보가 있던 묶음 뒤나 빠른 입자(쪼갬을 부를 속도)가 있을 때만 기록
                if self.solo_go && self.solo_live { cp.set_pipeline(&self.p_solo); cp.set_bind_group(0, &self.g_solo[s], &[]); cp.dispatch_workgroups_indirect(&self._sol, 4); }
            }
            mk!("phys");
            if let Some((_, _, c2, _)) = &self.dbg_st { enc.copy_buffer_to_buffer(&self.st[1], 0, c2, 0, c.nv as u64 * 128); }
            if self.trace_on { if let Some((tb, ti)) = &self.trace { enc.copy_buffer_to_buffer(&self.st[1], *ti as u64 * 128, tb, ((s * 5 + 2) * 128) as u64, 128); } }
            // 일시정지 중(멈춘 단계)에도 덩어리 합을 새로 낸다: 발사·잡기가 멈춘 채 덩어리를 돌리면(orient) 형상 맞춤이
            // 돌리기 전 합으로 당겨, 재생하면 탄이 뒤틀리며 속도의 대부분을 잃고 끈 방향과 다르게 날아갔다
            if self.rigid {
                // 덩어리 번호 g는 텍스처 (g % GSW, g / GSW) 칸: 쓰는 줄까지만 지우고 그린다
                let rows = ((self.gmax.max(self.group_seq).max(0.0) as u64 / GSW as u64) + 1).min(GSW as u64) as u32;
                {
                    let mut rp = begin(enc, &[&self.gs[0].view, &self.gs[1].view, &self.gs[2].view], false);
                    rp.set_scissor_rect(0, 0, GSW, rows);
                    rp.set_pipeline(&self.p_gclr[0]); rp.draw(0..3, 0..1);
                    rp.set_pipeline(&self.p_gsum0); rp.set_bind_group(0, &self.g_gsum0, &[]); rp.draw(0..c.nv, 0..1);
                }
                {
                    // 두 번째 합(gsum1: 회전)과 실제·벽 충격량 합(gsum1b)은 둘 다 첫 합만 읽으니 한 렌더 패스에서 목표 넷으로 그린다
                    // (세부 단계마다 렌더 패스 하나를 덜 만든다: 빠른 탄으로 2000번 넘게 쪼갠 첫 프레임의 명령 기록·제출 비용)
                    let mut rp = begin(enc, &[&self.gs[3].view, &self.gs[4].view, &self.gs[5].view, &self.gs[6].view], false);
                    rp.set_scissor_rect(0, 0, GSW, rows);
                    rp.set_pipeline(&self.p_gclr[1]); rp.draw(0..3, 0..1);
                    rp.set_pipeline(&self.p_gsum1); rp.set_bind_group(0, &self.g_gsum1, &[]); rp.draw(0..c.nv, 0..1);
                    rp.set_pipeline(&self.p_gsum1b); rp.set_bind_group(0, &self.g_gsum1b, &[]); rp.draw(0..c.nv, 0..1);
                }
            }
            mk!("gsum");
            {
                // 강체를 끈 경우에도 B→A 복사를 겸한다 (덩어리 질량이 없으면 그대로 복사)
                if c.old_clr { enc.copy_buffer_to_buffer(&self.st[1], 0, &self.st[0], 0, c.nv as u64 * 128); }
                let mut cp = enc.begin_compute_pass(&Default::default());
                if !c.old_clr { cp.set_pipeline(&self.p_scpy); cp.set_bind_group(0, &self.g_scpy, &[]); let (x, y) = c.wg2((c.nv * 8).div_ceil(256)); cp.dispatch_workgroups(x, y, 1); }
                let jon = !c.freeze && self.rigid && self.joint_live();
                { let rows = ((self.gmax.max(self.group_seq).max(0.0) as u32 / GSW) + 1).min(GSW); let wgg = (rows * GSW).div_ceil(128);
                  if jon { self.joint.solve(&mut cp, c.wg, wgg); } else { self.joint.clear(&mut cp, wgg); }
                  if !c.freeze && self.rigid { if let Some(h) = self.heavy.as_ref().filter(|h| h.active) { h.dispatch(&mut cp, c.wg, (rows * GSW).div_ceil(64)); } } }
                // GSPLIT_EVERY(기본 1) 세부 단계마다: 결합 서명(gsplit.wgsl sig)이 같으면 조각 찾기를 건너뛰니 매 단계 돌아도 싸다. 서명 없이 매 단계면 노트북 f0 4.6배였음
                if !c.freeze && self.rigid && self.gs_live && s % gs_every() == 0 { if let Some(g) = self.gsplit.as_ref() { g.dispatch(&mut cp); } }
                cp.set_pipeline(&self.p_shape); cp.set_bind_group(0, &self.g_shape[s], &[]); cp.dispatch_workgroups(c.wg, 1, 1);
                if let Some((_, _, _, d3)) = &self.dbg_st { drop(cp); enc.copy_buffer_to_buffer(&self.st[0], 0, d3, 0, c.nv as u64 * 128); cp = enc.begin_compute_pass(&Default::default()); }
                if self.trace_on && self.trace.is_some() { drop(cp); if self.trace_on { if let Some((tb, ti)) = &self.trace { enc.copy_buffer_to_buffer(&self.st[0], *ti as u64 * 128, tb, ((s * 5 + 3) * 128) as u64, 128); } } cp = enc.begin_compute_pass(&Default::default()); }
                if jon { self.joint.finish(&mut cp, c.wg); }
                if !c.freeze && self.rigid { if self.plate_mpm { self.mpm.dispatch(&mut cp); } else { self.lsm.dispatch(&mut cp, c.wg, s == 0); } }
                if !c.freeze && self.rigid { self.bondfix.dispatch(&mut cp, c.wg); }
                if c.split_pass { drop(cp); mk!("shape"); cp = enc.begin_compute_pass(&Default::default()); }
                // 불·연기·증기 입자가 고체를 뚫고 지나가지 않게 (airwall.rs)
                if !c.freeze && c.do_gas { if c.do_pg { self.propgas.remask(&mut cp); } self.airwall.gas_block(&mut cp, c.wg); }
                // 고폭약 반응 면을 실제 폭속으로 번지게 (폭발이 있던 세부 단계에만 돈다)
                if !c.freeze && c.do_splat { self.detspread.dispatch(&mut cp); }
                if !c.freeze && self.need.he { if let Some(sh) = &self.shock { sh.dispatch(&mut cp, c.wg, s < 4); } }
            }
            mk!("gas_block");
            if c.do_world { self.world.step(enc, s, c.nv); }
            mk!("world");
            if c.do_fx { self.fx.substep(enc, s, c.nv); }
            mk!("fx");
            if c.do_circ { self.circuit.step(enc, s); }
            mk!("circuit");
            if c.do_splat {
                {
                    let mut rp = begin(enc, &[&self.blast.view], true);
                    rp.set_pipeline(&self.p_splat_blast); rp.set_bind_group(0, &self.g_splat[0], &[]); rp.draw_indirect(&self.lst, (2 + NP as u64) * 4);
                    if s == 0 && c.booms { rp.set_bind_group(0, &self.g_splat[3], &[]); rp.draw(0..6, 0..1); }
                }
                mk!("splat_blast");
                {
                    let mut rp = begin(enc, &[&self.air_src.view], false);
                    rp.set_pipeline(&self.p_splat_blast); rp.set_bind_group(0, &self.g_splat[1], &[]); rp.draw_indirect(&self.lst, (2 + NP as u64) * 4);
                }
            } else if c.clear_blast && s == 0 { clear_tex(enc, &self.blast.view); }
            mk!("splat_air");
            if c.air_n[s] > 0 && self.airwave.encode_n(enc, c.air_n[s]) { clear_tex(enc, &self.air_src.view); }
            mk!("airwave");
            if self.trace_on { if let Some((tb, ti)) = &self.trace { enc.copy_buffer_to_buffer(&self.st[0], *ti as u64 * 128, tb, ((s * 5 + 4) * 128) as u64, 128); } }
        }
    }

    fn frame_chunk(&mut self, run: bool, freeze_once: bool, nsub: usize, pdt: f32) {
        let t_chunk = std::time::Instant::now();
        self.world.sync(&mut self.grav_dir, &mut self.edge_mode);
        self.fx.game_s += if run { nsub as f32 * pdt / (self.sub_steps.max(1) as f32 * 60.0) } else { 0.0 };
        crate::fx::tick(self);
        self.awake_poll();
        // 모두 잠든 장면: 지난 읽기에서 깨어 있는 입자가 0이고 그 뒤로 사건(새 입자, 도구, 발사, 폭발, 바람 도구, 빛 발사구, 번개,
        // 회로 벽·장치, 세계 설정; 식물은 물이 있어야 자라는데 물은 잠들지 않으니 따로 안 봄)이 없으면 세부단계 계산을 건너뛴다. 잠든 입자는 어차피 그대로이니 같은 시간 흐름이다.
        // 공기·산소 마당은 그대로 돌고, 판정 패스만 한 번 돌려 바람 등으로 깨어날 입자가 생기면 다음 프레임부터 다시 계산한다.
        let w = &self.world.env;
        let event = !self.spawn_recs.is_empty() || self.op.tool != 0 || !self.tool_q.is_empty() || self.launch.is_some() || self.rel.is_some() || !self.shoot.pin_ops.is_empty()
            || !self.booms.is_empty() || !self.air_tools.is_empty() || self.relab_on || self.circuit.any_walls() || self.devs_live || !self.fx.quiet()
            || w.newton || w.amb_on || w.grav != crate::world::GravMode::Down || !self.world.holes.is_empty() || !self.world.portals.is_empty();
        if event || !run { self.ev_frame = self.frame_no + 1; }
        if event { self.det_ev = self.frame_no + 1; }   // 일시정지는 사건으로 안 침 (det_watch: 재시작 뒤 일시정지를 풀자마자 터지는 것도 잡게)
        // 이미 있는 물체를 발사하는 것만으로는 장면에 필요한 기능(기체·폭발·전기·식물)이 바뀌지 않는다: 발사만 있었으면 단계별 패스를 모두 켜지 않는다.
        // (발사 뒤 8프레임 동안 회로·세계·기체·폭발 패스가 빠른 탄 때문에 20~50배로 쪼갠 세부 단계마다 모두 돌아, 100% 속도에서 발사하면 첫 프레임이 0.65~1초 걸렸다)
        // 맞아서 뜨거워지면 다음 읽기가 need.gas를 켠다. LAUNCH_ALL=1이면 예전처럼
        let launch_only = self.launch.is_some() && self.spawn_recs.is_empty() && self.op.tool == 0 && self.tool_q.is_empty() && self.rel.is_none() && self.booms.is_empty() && (!self.relab_on || self.relab_quiet) && std::env::var("LAUNCH_ALL").is_err();
        if (event && !launch_only) || !run { self.ev_all = self.frame_no + 1; }
        if std::env::var("IDLE_DBG").is_ok() && self.frame_no % 10 == 0 { eprintln!("idle? spawns {} tool {} tq {} launch {} rel {} booms {} air {} relab {} walls {} devs {} fx {} world {}/{}/{}/{:?}/{}/{} seen {:?} ev {} need {:?} vfast {}",
            self.spawn_recs.len(), self.op.tool, self.tool_q.len(), self.launch.is_some(), self.rel.is_some(), self.booms.len(), self.air_tools.len(), self.relab_on, self.circuit.any_walls(), self.devs_live, !self.fx.quiet(),
            w.newton, w.plants, w.amb_on, w.grav, self.world.holes.len(), self.world.portals.len(), self.awake_seen, self.ev_frame, self.need, self.vfast); }
        let idle = run && !event && self.awake_seen.1 == 0 && self.awake_seen.0 > self.ev_frame + 1 && self.rb.frame > self.ev_frame && std::env::var("NO_IDLE").is_err();
        self.idle = idle;
        let mut enc = self.device.create_command_encoder(&Default::default());
        macro_rules! mk { ($l:expr) => { if let Some(p) = self.prof.as_mut() { p.mark(&mut enc, $l); } } }
        mk!("-");
        // 새 입자·용접(탄 돌리기·풀기)은 그 첫 세부단계에만 옆 입자와 결합을 맺으니, 그 단계는 모두 깨워 잠든 옆 입자도 결합을 맺게 한다
        // 일시정지 중에 생긴 새 입자·용접은 결합을 못 맺은 채 기다리니(F_FRESH 유지), 다시 재생하는 첫 단계에도 모두 깨운다
        let wake_new = !self.spawn_recs.is_empty() || self.shoot.orient.is_some() || !self.shoot.released.is_empty() || self.shoot.pin_ops.iter().any(|o| !o.1);
        let wake0 = wake_new || (run && self.fresh_wait);
        if run { self.fresh_wait = false; } else if wake_new { self.fresh_wait = true; }
        // 일시정지 중에 붙이기(용접 표시)를 칠했으면 재생하는 첫 단계에 모두 깨운다: 잠든 입자는 결합을 맺지 못하고 표시만 남는다
        if !run && (self.op.tool == T_WELD_CODE || self.tool_q.iter().any(|o| o.tool == T_WELD_CODE)) { self.fresh_wait = true; }
        // 핀 도구 Ctrl+Shift+클릭으로 덩어리 고정을 풀면 잠자기 장부를 비운다: 오래 고정돼 잠든 덩어리는 표시만 바뀌어선(phys가 바뀐 것으로 안 봄) 깨지 않고 공중에 떠 있었다
        if self.shoot.pin_ops.iter().any(|o| !o.1) { enc.clear_buffer(&self.slp, 0, None); }
        self.flush_spawns(&mut enc);
        mk!("spawns");
        let nv = self.high_water;
        self.frame_no += 1;
        // 일시정지 중에도 도구는 먹는다 (움직임 없이 한 단계씩)
        // 잡기 도구가 일시정지 중에 덩어리를 옮기는 것(orient)도 도구처럼 먹인다
        let mut pre_cb: Option<wgpu::CommandBuffer> = None; let mut mid_cbs: Vec<wgpu::CommandBuffer> = Vec::new();
        let tools_pending = self.op.tool != 0 || !self.tool_q.is_empty() || self.shoot.orient.is_some() || !self.shoot.pin_ops.is_empty();
        if nv > 0 && (run || freeze_once || tools_pending) {
            let subs = if run { nsub.clamp(1, MAX_SUB) } else if freeze_once { 1 } else { self.tool_q.len().clamp(1, MAX_SUB) };
            let vcap = self.vcap;
            // 홀로 나기 패스를 이 묶음에 돌릴지: 후보가 있던 묶음 뒤나 쪼갬을 부를 빠른 입자가 있을 때. phys도 같은 값(pad3 32)을 봐서, 패스가 안 도는 묶음엔 후보를 안 모으고 금속 낱개 속도 상한도 예전대로 건다
            // 패스 자체는 지난 읽기에 후보가 있었을 때만 (26d2f7d는 빠른 입자만 있어도 빈 간접 디스패치를 세부 단계마다 돌려 데스크탑 gsum +0.57 ms)
            let solo_go = self.solo_on && (self.solo_live || self.vfast > 0.45); self.solo_go = solo_go;
            let freeze = !run;
            // 고체·가루 막힘 화소 (airwall.rs: 공기 면, 불·연기 막기, 폭발 가스)
            self.airwall.mark(&self.queue, &mut enc, &self.air_bufs, nv, self.circuit.any_walls());
            self.queue.write_buffer(&self.cnt_u, 0, bytemuck::cast_slice(&[nv, 0, 0, 0]));
            // 세부 단계 덩어리 나누기(GSPLIT): 지켜볼 덩어리 목록을 올리고 새 번호를 미리 뗀다 (gsum 줄 수가 새 번호까지 덮게 rec_subs 전에)
            self.gs_live = false;
            if !freeze && self.rigid { if let Some(gs) = self.gsplit.as_mut() { if !gs.list.is_empty() {
                let ev = |k: &str, d: f32| std::env::var(k).ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(d);
                gs.prepare(&self.queue, self.group_seq + 1.0, ev("HOLE_BRIDGE", 5.0), ev("HOLE_BRIDGE_MIN", 40.0) as u32);
                self.group_seq += (gs.nres * gs.nw) as f32; self.gs_live = gs.nw > 0; } } }
            let mut pus = vec![0u8; self.pu_stride as usize * subs];
            let mut sus = vec![0u8; self.su_stride as usize * subs];
            self.fx.prepare(&mut enc, subs, self.db.sub as f32, self.step_count, self.db.amb, nv, freeze, pdt, vcap);
            // 화약 가스 압력: 읽어 온 상태에 화약·화약 가스가 없으면 propgas 패스(간접 디스패치 9개, 인자 0이어도 실제 GPU에선 세부 단계마다 ~1 ms)와
            // phys·sleep의 화약 가스 갈래를 건너뛴다 (pad3 4). 사건 뒤 '모두 켬'에는 넣지 않는다: 발사·충돌마다 켜져 화약 없는 장면도 비용을 냈다.
            // 새로 그린 화약은 다음 읽기(1~2 프레임)부터 보인다
            let do_pg = self.need.pgas || std::env::var("NO_GATE").is_ok();
            if do_pg && std::env::var("PG_DBG").is_ok() { eprintln!("PG_DBG propgas 켬 (단계 {})", self.step_count); }
            for s in 0..subs {
                self.step_count += 1;
                let qo = self.tool_q.pop_front();
                let p = &self.phys;
                let o = qo.as_ref().unwrap_or(&self.op);
                let mut u = PU {
                    grav: p.g0 * self.grav_dir, vmax: p.vmax, sub: self.db.sub as f32, seed: 0.0,
                    freeze: if freeze { 1.0 } else { 0.0 }, edge: self.edge_mode, step: self.step_count, tool: o.tool,
                    trect: o.rect.unwrap_or([0.0; 4]), trect_on: if o.brush_shape >= 2 { o.brush_shape } else { o.rect.is_some() as i32 }, tr: o.tr, tp: o.tp,
                    tf: o.tf, tset: o.tset, tcol: o.tcol, tmat: o.tmat,
                    fs: if s == 0 && self.fiss_clear { 1 } else { 0 },
                    grab_idx: o.grab_idx, grab_t: o.grab_t, grab_group: o.grab_group,
                    kc: p.kc, kb: p.kb, cd: p.cd, cb: p.cb, heat_k: p.heat, dmg_k: p.dmg, blast_k: p.blast, imp_d: p.impd,
                    f0: p.f0, fdmg: p.fdmg, rest_v: p.restv, cdb: p.cdb, mag_k: p.magk, rad_heat: p.radh, rad_dmg: p.radd, fis_k: p.fisk,
                    act_k: p.actk, count: nv, dt: pdt, vcap, nosleep: if self.nosleep || (s == 0 && wake0) { 1.0 } else { 0.0 }, pad1: duct_off(), pad2: ((duct_dbg() as u32) | if self.rigid && self.bondfix.iters > 0 { 64 } else { 0 } | if self.rigid && self.joint_live() { 128 } else { 0 }) as f32, pad3: (if self.propgas.off { 1.0 } else { 0.0 }) + (if crate::propgas::count_vel() { 2.0 } else { 0.0 }) + (if do_pg { 0.0 } else { 4.0 }) + (if crate::propgas::burst_off() { 8.0 } else { 0.0 }) + (if crate::propgas::psmoke_off() { 16.0 } else { 0.0 }) + (if solo_go { 32.0 } else { 0.0 }) + if liq_flow() { 256.0 } else { 0.0 }, ..Default::default()
                };
                u.seed = self.rand() * 100.0;
                if s == 0 {
                    if let Some(l) = if self.launch_hold { None } else { self.launch.take() } { u.launch = l.kind; u.lrect = l.rect; u.lgroup = l.group; u.lnew = l.new_group; u.lvel = l.vel; }
                    if let Some((from, to)) = self.rel.take() { for (k, g) in from.iter().take(16).enumerate() { u.rel[k / 4][k % 4] = *g; } u.nrel = from.len().min(16) as i32; u.rel_to = to; }
                }
                let off = s * self.pu_stride as usize;
                pus[off..off + std::mem::size_of::<PU>()].copy_from_slice(bytemuck::bytes_of(&u));
                let sv = SU { velk: self.phys.velk, sleep: self.phys.sleep, relab_on: ((s == 0 && self.relab_on) || self.gs_live) as i32, count: nv, dt: pdt, p0: vcap, p1: duct_off() + if (duct_dbg() as u32) & 2 != 0 { 2.0 } else { 0.0 } + 4.0 * shape_dbg(), p2: self.db.sub as f32 };
                let off = s * self.su_stride as usize;
                sus[off..off + std::mem::size_of::<SU>()].copy_from_slice(bytemuck::bytes_of(&sv));
            }
            if !freeze { self.fiss_clear = false; }
            self.shoot.encode(&self.queue, &mut enc, nv, subs as u32, run, pdt);
            self.queue.write_buffer(&self.phys_u, 0, &pus);
            self.queue.write_buffer(&self.shape_u, 0, &sus);
            self.queue.write_buffer(&self.gsum_u[0], 0, bytemuck::bytes_of(&GU { pass: 0, count: nv, ..Default::default() }));
            self.queue.write_buffer(&self.gsum_u[1], 0, bytemuck::bytes_of(&GU { pass: 1, count: nv, ..Default::default() }));
            self.queue.write_buffer(&self.splat_u[0], 0, bytemuck::bytes_of(&SPU { mode: 0, res: 2.0, br: self.phys.br, count: nv, ..Default::default() }));
            self.queue.write_buffer(&self.splat_u[1], 0, bytemuck::bytes_of(&SPU { mode: 1, res: 4.0, br: self.phys.br, count: nv, ..Default::default() }));
            let booms = std::mem::take(&mut self.booms);
            if let Some(b) = booms.first() {
                self.queue.write_buffer(&self.splat_u[3], 0, bytemuck::bytes_of(&SPU { mode: 3, res: 2.0, br: self.phys.br, count: 1, pt: [b.x, b.y, b.r, 0.0], pt_pow: b.pow, ..Default::default() }));
            }
            self.world.prepare(&mut enc, nv, subs, freeze, self.phys.g0, self.sub_dt);
            self.circuit.prepare(subs, nv, &self.op, self.sub_steps, freeze, self.sub_dt);
            if !freeze { let sd = self.rand() * 100.0; self.armor.prepare(&self.queue, subs, nv, sd, pdt); self.bondfix.prepare(&self.queue, nv, pdt, self.db.sub as f32, duct_off());
                let rows = ((self.gmax.max(self.group_seq).max(0.0) as u32 / GSW) + 1).min(GSW); self.joint.prepare(&self.queue, nv, rows * GSW, pdt, self.db.sub as f32, duct_off());
                if let Some(h) = self.heavy.as_ref().filter(|h| h.active) { h.prepare(&self.queue, nv, rows * GSW, self.rigid && self.joint_live(), self.phys.g0 * self.grav_dir * pdt); }
                self.lsm.prepare(&self.queue, nv, pdt, self.db.sub as f32); self.mpm.prepare(&self.queue, pdt, self.db.sub as f32); }
            self.detspread.prepare(&self.queue, nv, pdt, self.db.sub);
            if let Some(sh) = &self.shock { sh.prepare(&self.queue, nv); }
            self.propgas.prepare(&self.queue, nv, pdt, self.db.sub);
            let wg = nv.div_ceil(128);
            // 이 장면에 없는 기능의 단계별 패스는 건너뛴다 (사건 뒤 8프레임은 읽기가 따라올 때까지 모두 켬)
            let all = self.frame_no < self.ev_all + 8 || self.rb.frame <= self.ev_all || std::env::var("NO_GATE").is_ok();   // 사건 뒤에 읽은 적이 없으면 모르니 모두 켬
            let nd = self.need; let w = &self.world.env;
            let do_gas = all || nd.gas;
            let do_fx = do_gas || !self.fx.quiet();
            let do_splat = all || nd.splat || nd.gas || !booms.is_empty();
            let do_circ = all || nd.elec || self.devs_live || self.circuit.any_walls();
            let do_world = all || w.grav != crate::world::GravMode::Down || w.newton || w.amb_on || (w.plants && nd.plants) || !self.world.holes.is_empty() || !self.world.portals.is_empty();
            let do_armor = (all || self.vfast > 0.3) && std::env::var("NO_ARMOR").is_err();
            let clear_blast = !do_splat && self.blast_dirty;
            if do_splat { self.blast_dirty = true; }
            let split_pass = self.prof.is_some();
            mk!("pre");
            enc.clear_buffer(&self.lst, (1 + NP as u64) * 4, Some(4));
            if touch_split() { enc.clear_buffer(&self.lst, (88 + NP as u64) * 4, Some(4)); }
            enc.clear_buffer(&self._sol, 16, Some(4));
            // 공기 압력파는 세부 단계마다 그 시간 간격만큼 (airwave.rs). 원천은 그 단계의 폭발 가스까지 바로 들어간다
            let air_on = run && std::env::var("AIR_FRAME").is_err();
            // 세부 단계마다 하던 버퍼 지우기·B→A 복사를 계산 디스패치로 (OLD_CLR=1이면 예전처럼 패스 밖 명령)
            let old_clr = std::env::var("OLD_CLR").is_ok();
            let ncell = self.w * self.h;
            if !old_clr { self.queue.write_buffer(&self.sclr_u, 0, bytemuck::cast_slice(&[ncell, nv * 8, 3 + NP, 0u32])); }
            let air_n: Vec<u32> = (0..subs).map(|_| if air_on { self.airwave.take_n(pdt) } else { 0 }).collect();
            let c = SubCtx { idle, air_n, old_clr, ncell, nv, wg, freeze, do_gas, do_armor, split_pass, do_fx, do_world, do_circ, do_splat, do_pg, booms: !booms.is_empty(), clear_blast, pdt, vlast: self.vlast };
            let mut prof = self.prof.take();
            // 쪼갬이 많으면(빠른 탄) 세부 단계 기록을 여러 스레드로 나눠 따로 명령 버퍼를 만들고 순서대로 제출한다 (GPU 일은 똑같다). PAR_REC=1이면 끔, =n이면 스레드 수
            let nth = par_rec_threads().min(subs / PAR_REC_MIN).max(1);
            // 세부 단계를 따라 상태가 바뀌는 것(판 LSM 변환 첫 단계, 관절 지우기 표시)이 걸린 묶음은 한 스레드로 (결과가 똑같게)
            let jon = !freeze && self.rigid && self.joint_live();
            let seq_state = self.lsm.conv_on.load(std::sync::atomic::Ordering::Relaxed) || (!jon && self.joint.dirty.load(std::sync::atomic::Ordering::Relaxed));
            if nth > 1 && prof.is_none() && !seq_state {
                pre_cb = Some(std::mem::replace(&mut enc, self.device.create_command_encoder(&Default::default())).finish());
                let per = subs.div_ceil(nth);
                let me = ShareEng(&*self); let me = &me; let cr = &c;
                mid_cbs = std::thread::scope(|sc| {
                    let hs: Vec<_> = (0..nth).map(|k| sc.spawn(move || {
                        let mut e2 = me.0.device.create_command_encoder(&Default::default());
                        let mut np = None;
                        me.0.rec_subs(&mut e2, (k * per).min(subs)..((k + 1) * per).min(subs), cr, &mut np);
                        e2.finish()
                    })).collect();
                    hs.into_iter().map(|h| h.join().unwrap()).collect()
                });
            } else {
                self.rec_subs(&mut enc, 0..subs, &c, &mut prof);
            }
            self.prof = prof;
            if clear_blast { self.blast_dirty = false; }
            if self.relab_on || self.gs_live { self.relab_on = false; self.relab_quiet = false; self.relab_cpu.clear(); enc.clear_buffer(&self.relab, 0, None); }
            if run { if self.air_due { self.air_step(&mut enc, nv); self.world.after_air(&mut enc); } mk!("air"); self.fx.frame_end(&mut enc, subs); mk!("fx_end"); }
        }
        if run && nv > 0 && self.awake_rb.is_none() {
            let st = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("awake_rb"), size: 16, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            enc.copy_buffer_to_buffer(&self.lst, 0, &st, 0, 4);
            enc.copy_buffer_to_buffer(&self.lst, (1 + NP as u64) * 4, &st, 4, 4);
            enc.copy_buffer_to_buffer(&self._sol, 16, &st, 8, 4);
            if touch_split() { enc.copy_buffer_to_buffer(&self.lst, (88 + NP as u64) * 4, &st, 12, 4); }
            self.awake_rb = Some((st, self.frame_no, Arc::new(Mutex::new(None))));
        }
        let cb = enc.finish();
        self.t_enc += t_chunk.elapsed().as_secs_f64();
        let t_sub = std::time::Instant::now();
        self.queue.submit(pre_cb.into_iter().chain(mid_cbs).chain(std::iter::once(cb)));
        self.t_submit += t_sub.elapsed().as_secs_f64();
        if let Some((st, _, f)) = &self.awake_rb { if f.lock().unwrap().is_none() { let f2 = f.clone(); st.slice(..).map_async(wgpu::MapMode::Read, move |r| { *f2.lock().unwrap() = Some(r.is_ok()); }); } }
        if let Some(p) = self.prof.as_mut() { p.collect(&self.device, &self.queue); }
        self.world.after_submit();
    }

    /// 깨어 있는 입자 수 읽기가 끝났으면 받아 둔다 (기다리지 않음)
    fn awake_poll(&mut self) {
        let _ = self.device.poll(wgpu::PollType::Poll);
        let done = match &self.awake_rb { Some((_, _, f)) => *f.lock().unwrap(), None => return };
        let Some(ok) = done else { return };
        let (st, fr, _) = self.awake_rb.take().unwrap();
        if ok {
            let (v, vf, ns, tv) = { let m = st.slice(..).get_mapped_range().expect("map"); (u32::from_le_bytes([m[0], m[1], m[2], m[3]]), f32::from_bits(u32::from_le_bytes([m[4], m[5], m[6], m[7]])), u32::from_le_bytes([m[8], m[9], m[10], m[11]]), f32::from_bits(u32::from_le_bytes([m[12], m[13], m[14], m[15]]))) };
            if touch_split() && tv.is_finite() && tv > 0.0 { self.touch_frame = fr; if std::env::var("SPLIT_DBG").is_ok() { eprintln!("맞닿음 f{fr} 탄 속도 {tv:.3}"); } }
            // 홀로 나기 후보가 있던 묶음 뒤에만 solo 패스를 기록한다 (낱개가 없는 평소 장면은 디스패치·장벽 하나도 안 늘게)
            self.solo_live = ns > 0 || std::env::var("SOLO_ALWAYS").is_ok(); if ns > 0 && std::env::var("SOLO_DBG").is_ok() { eprintln!("홀로 후보 f{fr}: 세부 단계 {ns}개"); }
            st.unmap(); self.awake_seen = (fr, v);
            // 세부단계 분할용 최고 속도: 묶음마다 GPU에서 바로 잰 값으로 바꾼다 (전체 읽기는 드물어서, 한 번 잡힌 빠른 입자가 다음 읽기까지 남아 세부단계를 쓸데없이 늘렸다)
            if fr > self.vbump_frame { self.vbump = 0.0; }
            if vf.is_finite() { self.vfast = vf.max(self.vbump); self.vfast_frame = fr; } self.vf_gpu = vf;
        }
    }

    fn air_step(&mut self, enc: &mut wgpu::CommandEncoder, nv: u32) {
        self.queue.write_buffer(&self.splat_u[2], 0, bytemuck::bytes_of(&SPU { mode: 2, res: 4.0, br: self.phys.br, count: nv, ..Default::default() }));
        {
            let mut rp = begin(enc, &[&self.air_src.view], false);
            rp.set_pipeline(&self.p_splat_blast); rp.set_bind_group(0, &self.g_splat[2], &[]); rp.draw(0..6, 0..nv);
        }
        // 고체가 막는 면을 다시 구한다 (공기 1·2와 산소가 읽는다)
        self.airwall.encode(&self.queue, enc, &self.air_bufs);
        // 공기 온도: 입자가 대류로 준 열을 받고, 바람에 실려 가고, 섞인다 (air1이 더운 공기를 띄운다)
        self.airtemp.step(&self.queue, enc);
        // 공기 습기: 입자가 넣고 가져간 뒤의 수증기를 걷어 바람에 나르고, 이슬점을 구해 다시 pool에 둔다
        self.airvap.step(&self.queue, enc);
        // 압력파(속도·압력)는 세부 단계마다 돈다 (airwave.rs). AIR_FRAME=1이면 예전처럼 여기서 한 프레임 몫을 한꺼번에 (비교용)
        if std::env::var("AIR_FRAME").is_ok() {
            let n = self.airwave.it_per_sub * self.db.sub as f32;
            if self.airwave.substep(enc, n / self.airwave.it_per_sub) { clear_tex(enc, &self.air_src.view); }
        }
        enc.copy_texture_to_texture(self.air[0].tex.as_image_copy(), self.air[1].tex.as_image_copy(), wgpu::Extent3d { width: self.aw, height: self.ah, depth_or_array_layers: 1 });
        {
            let mut rp = begin(enc, &[&self.air[0].view], true);
            rp.set_pipeline(&self.p_air2); rp.set_bind_group(0, &self.g_air2, &[]); rp.draw(0..3, 0..1);
        }
        // 원천(air_src)은 비우지 않는다: 방금 더한 장치 바람은 다음 압력파 계산이 가져가며 비운다
        // 방사선·중성자·자기
        {
            let mut rp = begin(enc, &[&self.n_src.view, &self.n_abs.view], true);
            rp.set_pipeline(&self.p_nsplat); rp.set_bind_group(0, &self.g_nsplat, &[]); rp.draw(0..nv, 0..1);
        }
        self.queue.write_buffer(&self.field_u, 0, bytemuck::cast_slice(&[self.phys.ag, self.phys.an, 0.0, 0.0]));
        let it = (self.phys.nucit.max(2) / 2) * 2;
        for k in 0..it as usize {
            let (src, dst) = (k % 2, 1 - k % 2);
            let mut rp = begin(enc, &[&self.nuc[dst].view], true);
            rp.set_pipeline(&self.p_nuc); rp.set_bind_group(0, &self.g_nuc[src], &[]); rp.draw(0..3, 0..1);
        }
        self.fiss_clear = true;
    }

    /// 바람·가압·진공 도구: 공기 원천에 한 점 더하기
    pub fn air_point(&mut self, b: Boom) {
        self.queue.write_buffer(&self.splat_u[3], 0, bytemuck::bytes_of(&SPU { mode: 4, res: 4.0, br: self.phys.br, count: 1, pt: [b.x, b.y, b.r, 1.0], pt_pow: b.pow, ..Default::default() }));
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut rp = begin(&mut enc, &[&self.air_src.view], false);
            rp.set_pipeline(&self.p_splat_blast); rp.set_bind_group(0, &self.g_splat[3], &[]); rp.draw(0..6, 0..1);
        }
        self.queue.submit([enc.finish()]);
    }

    pub fn draw(&mut self, time: f32) {
        let (tw, th) = (self.w * DRAW_S, self.h * DRAW_S);
        let du = DU { view: if self.view == 7 || self.view == 8 { 1 } else { self.view }, grid: self.show_grid as i32, time, half: 0.56, canvas: [tw as f32, th as f32], fire: [(tw / 2) as f32, (th / 2) as f32],
            // 잔광은 그린 횟수가 아니라 지나간 게임 시간만큼 식는다 (몇 프레임마다 한 번 그려도 지난 빛이 남지 않게)
            fade: 0.86f32.powf(self.glow_age.max(1.0)), p0: 0.0, p1: 0.0, p2: 0.0 };
        self.glow_age = 0.0;
        self.queue.write_buffer(&self.draw_u, 0, bytemuck::bytes_of(&du));
        let mut enc = self.device.create_command_encoder(&Default::default());
        macro_rules! mk { ($l:expr) => { if let Some(p) = self.prof.as_mut() { p.mark(&mut enc, $l); } } }
        mk!("-");
        let (c, n) = (self.fire_cur, 1 - self.fire_cur);
        {
            let mut rp = begin(&mut enc, &[&self.fire[n].view], true);
            rp.set_pipeline(&self.p_fade); rp.set_bind_group(0, &self.g_fade[c], &[]); rp.draw(0..3, 0..1);
            if self.high_water > 0 { rp.set_pipeline(&self.p_glow); rp.set_bind_group(0, &self.g_glow, &[]); rp.draw(0..6, 0..self.high_water); }
        }
        {
            let mut rp = begin(&mut enc, &[&self.glow_now.view], true);
            if let Some(pg) = self.p_glow_now.as_ref() { if self.high_water > 0 { rp.set_pipeline(pg); rp.set_bind_group(0, &self.g_glow_now, &[]); rp.draw(0..6, 0..self.high_water); } }
        }
        self.fire_cur = n;
        mk!("draw_glow");
        {
            let mut rp = begin(&mut enc, &[&self.target.view], true);
            rp.set_pipeline(&self.p_bg); rp.set_bind_group(0, &self.g_bg, &[]); rp.draw(0..3, 0..1);
            if self.high_water > 0 { rp.set_pipeline(&self.p_draw); rp.set_bind_group(0, &self.g_draw, &[]); rp.draw(0..6, 0..self.high_water); }
            // 잔광(불꽃·열빛 번짐) 버퍼는 평소·잔상·산소 보기에서만 덧그린다. 입자만 보기(9)에선 느린 재생 때 잔광이 입자를 가렸고,
            // 분석 보기(기압·온도 등)에선 평소 보기에서 남은 불꽃 빛이 온도 색 위에 겹쳤다 (2026-12-13 사용자)
            if matches!(self.view, 1 | 7 | 8) { rp.set_pipeline(&self.p_comp); rp.set_bind_group(0, &self.g_comp[n], &[]); rp.draw(0..3, 0..1); }
        }
        mk!("draw_main");
        self.queue.submit([enc.finish()]);
        if let Some(p) = self.prof.as_mut() { p.collect(&self.device, &self.queue); }
        self.fx.post(&self.device, &self.target.view, self.view, self.high_water, self.db.sub as f32, time);
    }

    /// 새 셰이더 모듈(도구 등)이 A 버퍼를 직접 다룰 때 쓴다
    pub fn gpu(&self) -> (&wgpu::Device, &wgpu::Queue, &wgpu::Buffer) { (&self.device, &self.queue, &self.st[0]) }

    pub fn target_view(&self) -> &wgpu::TextureView { &self.target.view }
    pub fn target_tex(&self) -> &wgpu::Texture { &self.target.tex }

    // ---- 읽어 오기 (비동기)
    pub fn read_start(&mut self) {
        // 공기는 입자가 없어도 읽는다 (빈 곳의 기압·공기 온도)
        self.air_read_start();
        if self.pending_rb.is_some() || self.high_water == 0 { return; }
        let n = self.high_water;
        let size = n as u64 * 128;
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("rb"), size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.st[0], 0, &staging, 0, size);
        self.queue.submit([enc.finish()]);
        let flag = Arc::new(Mutex::new(None));
        let f2 = flag.clone();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |r| { *f2.lock().unwrap() = Some(r.is_ok()); });
        self.pending_rb = Some((staging, n, self.frame_no, flag));
        self.nuc_read_start();
    }
    /// 다 읽혔으면 true
    pub fn read_poll(&mut self) -> bool {
        let _ = self.device.poll(wgpu::PollType::Poll);
        self.nuc_read_poll();
        let air_was = self.pending_air.is_some();
        self.air_read_poll();
        if air_was && self.pending_air.is_none() { self.condense(); }
        let done = match &self.pending_rb { Some((_, _, _, f)) => f.lock().unwrap().is_some(), None => return false };
        if !done { return false; }
        let (buf, n, frame, flag) = self.pending_rb.take().unwrap();
        if flag.lock().unwrap().unwrap() {
            {
                let view = buf.slice(..).get_mapped_range().expect("map");
                let src: &[[f32; 4]] = bytemuck::cast_slice(&view);
                let m = n as usize * 8;
                self.rb.data[..m].copy_from_slice(&src[..m]);
                self.rb.data[m..].iter_mut().for_each(|v| *v = [0.0; 4]);
            }
            buf.unmap();
            self.rb.frame = frame;
            self.after_read(n);
        }
        true
    }
    /// 시험용(LED_DBG): xfer 버퍼 전체를 읽는다 (vec4 × 6NP)
    /// 시험용(LED_DBG): 마지막 세부 단계의 장갑 패스 앞(0)·뒤(1) 입자 버퍼
    pub fn read_dbg(&self, k: usize) -> Vec<[f32; 4]> {
        let Some(p) = &self.dbg_st else { return vec![] }; let src = match k { 0 => &p.0, 1 => &p.1, 2 => &p.2, _ => &p.3 }; let sz = src.size();
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("dbg_rb"), size: sz, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(src, 0, &buf, 0, sz);
        self.queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let raw = buf.slice(..).get_mapped_range().map(|v| v.to_vec()).unwrap_or_default();
        bytemuck::cast_slice::<u8, [f32; 4]>(&raw).to_vec()
    }
    /// 덩어리가 벽에 서며 벽 쪽으로 빠져나간 열 누적 J (shape.wgsl LST_WQ): 에너지 장부의 '빠져나간 열'
    /// EDIAG: 패스별 에너지 진단 누적 J 8칸 (shape/phys LST_ED)
    pub fn ediag(&self) -> [f64; 84] {
        let off = (8 + NP as u64) * 4;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("ed_rb"), size: 336, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.lst, off, &buf, 0, 336);
        self.queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let raw = buf.slice(..).get_mapped_range().map(|v| v.to_vec()).unwrap_or_default();
        let w = bytemuck::cast_slice::<u8, u32>(&raw); let mut o = [0.0; 84]; for k in 0..84.min(w.len()) { o[k] = w[k] as f64 * 0.01; } o
    }
    /// FLASH_BURN 금속 가루 연소로 생긴 화학 열 누적 J (lst[LST_CHEM], 64비트 0.01 J)
    pub fn chem_j(&self) -> f64 {
        let off = (92 + NP as u64) * 4;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("chem_rb"), size: 8, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.lst, off, &buf, 0, 8);
        self.queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let raw = buf.slice(..).get_mapped_range().map(|v| v.to_vec()).unwrap_or_default();
        let w = bytemuck::cast_slice::<u8, u32>(&raw); if w.len() < 2 { return 0.0; } (w[0] as f64 + w[1] as f64 * 4294967296.0) * 0.01
    }
    pub fn wall_out_j(&self) -> f64 {
        let off = (6 + NP as u64) * 4;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("wq_rb"), size: 8, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.lst, off, &buf, 0, 8);
        self.queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let raw = buf.slice(..).get_mapped_range().map(|v| v.to_vec()).unwrap_or_default();
        let w = bytemuck::cast_slice::<u8, u32>(&raw); if w.len() < 2 { return 0.0; }
        (w[0] as f64 + w[1] as f64 * 4294967296.0) * 0.01
    }
    /// n: 이 묶음 세부 단계 수, s0: 이 프레임에서 이 묶음 앞까지 지난 세부 단계 수, ci: 묶음 번호, total: 이 프레임 전체 세부 단계 수.
    /// 줄 이름 '엔진프레임 F 묶음 ci 세부 g/total'에서 g = s0 + 묶음 안 번호라 프레임 안에서 순서대로 오른다 (예전엔 묶음마다 0부터 다시 세서 239 → 118처럼 보였다)
    fn trace_read(&mut self, n: usize, s0: usize, ci: usize, total: usize) {
        let Some((tb, ti)) = &self.trace else { return }; let ti = *ti; let sz = (n * 5 * 128) as u64;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("trace_rb"), size: sz, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(tb, 0, &buf, 0, sz);
        self.queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let raw = buf.slice(..).get_mapped_range().map(|v| v.to_vec()).unwrap_or_default();
        let v = bytemuck::cast_slice::<u8, [f32; 4]>(&raw).to_vec();
        let cs = CELL_M * 60.0 * self.db.sub as f32;
        let names = ["시작", "장갑뒤", "물리뒤", "맞춤뒤", "끝"];
        let fno = self.frame_no; let sdt = self.sub_dt;   // 물리 패스는 v·dt만큼 옮기는 게 정상이라 그만큼 빼고 본다
        if ci == 0 { self.trace_out.push(format!("  trace #{ti} 엔진프레임 {fno}: 세부 단계 {total}개 ({}묶음)", total.div_ceil(MAX_SUB))); }
        for s in 0..n { let mut line = format!("  trace #{ti} 엔진프레임 {fno} 묶음{ci} 세부{}/{total}:", s0 + s); let mut last: Option<[f32; 4]> = None; let mut lq = [0.0f32; 4];
            for k in 0..5 { let b = (s * 5 + k) * 8; if b + 2 >= v.len() { break; } let p = v[b]; let q = v[b + 1]; let r = v[b + 2];
                let ch = std::env::var("TRACE_ALL").is_ok() || last.map(|l| { let ex = [p[0] - l[0] - if k == 2 { p[2] * sdt } else { 0.0 }, p[1] - l[1] - if k == 2 { p[3] * sdt } else { 0.0 }]; ex[0].abs() + ex[1].abs() > 0.3 || ((p[2] - l[2]).powi(2) + (p[3] - l[3]).powi(2)).sqrt() * cs > 20.0 || (q[0] - lq[0]).abs() > 0.5 || (q[1] - lq[1]).abs() > 50.0 }).unwrap_or(k == 0);
                if ch { line += &format!(" {} ({:.2},{:.2}) v({:.0},{:.0}) m{} T{:.0} g{:.0} fl{}", names[k], p[0], p[1], p[2] * cs, p[3] * cs, q[0] as i32, q[1], r[0], r[1] as i32); }
                last = Some(p); lq = q; }
            self.trace_out.push(line); }
    }
    pub fn read_xfer(&self) -> Vec<[f32; 4]> {
        let sz = self.xfer_buf.size();
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("xfer_rb"), size: sz, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.xfer_buf, 0, &buf, 0, sz);
        self.queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let raw = buf.slice(..).get_mapped_range().map(|v| v.to_vec()).unwrap_or_default();
        bytemuck::cast_slice::<u8, [f32; 4]>(&raw).to_vec()
    }
    /// 시험용: 덩어리 합 텍스처 gs[k]에서 덩어리 g의 값 (마지막 세부 단계의 합)
    pub fn read_gs(&self, k: usize, g: f32) -> [f32; 4] {
        let gi = (g.round() as u32) % (GSW * GSW); let (x, y) = (gi % GSW, gi / GSW);
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("gs_rb"), size: 320, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(wgpu::TexelCopyTextureInfo { texture: &self.gs[k].tex, mip_level: 0, origin: wgpu::Origin3d { x, y, z: 0 }, aspect: wgpu::TextureAspect::All }, wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(256), rows_per_image: None } }, wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 });
        self.queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let raw = buf.slice(..).get_mapped_range().map(|v| v.to_vec()).unwrap_or_default();
        let f: &[f32] = bytemuck::cast_slice(&raw[..16]); [f[0], f[1], f[2], f[3]]
    }
    /// 시험용(LED_DBG): xfer 버퍼의 장부 기록 칸(4NP..6NP)을 지운다
    pub fn clear_xfer_dbg(&self) { let np = self.xfer_buf.size() / 16 / 7; self.queue.write_buffer(&self.xfer_buf, 4 * np * 16, &vec![0u8; (2 * np * 16) as usize]); }
    /// 공기 격자(속도 xy, 압력 z)를 읽어 온다 (시험용, 기다림). 칸 (aw, ah) 순서.
    /// 시험용: 공기 온도 열 E 합(J), 수증기 pool 합(µg), 산소 평균 (되돌리기 시험 PROBE_SCENE=undoair)
    pub fn air_sums(&self) -> (f64, i64, f64) {
        let rd = |b: &wgpu::Buffer| -> Vec<u8> {
            let t = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("air_sum"), size: b.size(), usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            let mut enc = self.device.create_command_encoder(&Default::default());
            enc.copy_buffer_to_buffer(b, 0, &t, 0, b.size());
            self.queue.submit([enc.finish()]);
            t.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
            t.slice(..).get_mapped_range().map(|v| v.to_vec()).unwrap_or_default()
        };
        let n = (self.aw * self.ah) as usize;
        let e: Vec<f32> = bytemuck::pod_collect_to_vec(&rd(&self.airtemp.e)); let heat = e[..n].iter().map(|&v| v as f64).sum();
        let p: Vec<i32> = bytemuck::pod_collect_to_vec(&rd(&self.airvap.pool)); let vap = p[..n].iter().map(|&v| v as i64).sum();
        let o: Vec<f32> = bytemuck::pod_collect_to_vec(&rd(self.fx.o2_bufs()[self.fx.o2_cur()])); let o2 = o[..n].iter().map(|&v| v as f64).sum::<f64>() / n as f64;
        (heat, vap, o2)
    }
    pub fn read_air(&self) -> (u32, u32, Vec<[f32; 4]>) {
        let (aw, ah) = (self.aw, self.ah);
        let bpr = (aw * 8).div_ceil(256) * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("air_rb"), size: (bpr * ah) as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(self.air[0].tex.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: None } }, wgpu::Extent3d { width: aw, height: ah, depth_or_array_layers: 1 });
        self.queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let raw = buf.slice(..).get_mapped_range().map(|v| v.to_vec()).unwrap_or_default();
        fn h2f(h: u16) -> f32 {
            let (s, e, m) = ((h >> 15) as u32, ((h >> 10) & 31) as i32, (h & 1023) as f32);
            let v = if e == 0 { m * 2f32.powi(-24) } else if e == 31 { f32::INFINITY } else { (1.0 + m / 1024.0) * 2f32.powi(e - 15) };
            if s == 1 { -v } else { v }
        }
        let mut out = vec![[0.0f32; 4]; (aw * ah) as usize];
        for y in 0..ah { for x in 0..aw { let o = (y * bpr + x * 8) as usize; for k in 0..4 { out[(y * aw + x) as usize][k] = h2f(u16::from_le_bytes([raw[o + 2 * k], raw[o + 2 * k + 1]])); } } }
        (aw, ah, out)
    }
    /// 관절 패스를 돌릴지: 자동 조각내기면 조각낸 판이 있을 때만 (판 없는 장면에서 관절 패스가 늘 돌아 프레임이 10 ms 느려졌다)
    fn joint_live(&self) -> bool { self.joint.on() && (!self.joint_auto || !self.joint_done.is_empty()) }
    pub fn joint_dump(&self) { self.joint.dump(&self.device, &self.queue); }
    pub fn lsm_energy(&self) -> (f32, f32) { self.lsm.energy(&self.device, &self.queue) }
    pub fn mpm_dump(&self, ks: &[usize]) { self.mpm.dump(&self.device, &self.queue, ks); }
    pub fn mpm_paths(&self) -> [u64; 4] { self.mpm.paths(&self.device, &self.queue) }
    /// 재시작·불러오기 뒤 300프레임 동안: 지난 읽기에 멀쩡하던 폭약(화약 포함)이 이번 읽기에 타거나 터지면 그 입자와 둘레 2칸 입자의 지난 상태를
    /// exe 옆 shardlab-det.txt에 적는다 (재시작하면 폭약이 저절로 터진다는 신고의 원인 증거용, 재시작마다 최대 12줄)
    fn det_watch(&mut self) {
        let (f0, _, nlog) = self.det_w; if f0 == u64::MAX || self.frame_no < f0 { return; }
        let age = self.frame_no - f0; if age > 300 { self.det_w = (u64::MAX, Vec::new(), 0); return; }
        let n = self.rb.n.min(self.rb.data.len() / 8); let mtw = self.db.mtw;
        let expl = |db: &crate::mats::MatDb, m: usize| m > 0 && m < db.mats.len() && db.table.get((m * mtw + 3) * 4 + 1).copied().unwrap_or(0.0) > 0.0;
        let prev = std::mem::take(&mut self.det_w.1); let mut lines = Vec::new();
        // 지난 읽기 장면 어디에든 타거나 터지는 중이거나 아주 뜨거운(400°C 넘게) 입자가 있었으면 이미 폭발이 진행 중: 옮겨붙은 것으로 보고 적지 않는다 (DET_ALL=1이면 다 적음)
        // 지난 읽기 뒤로 새 입자·도구·발사·폭발 같은 사건이 있었으면(사용자가 한 것) 적지 않는다
        let quiet = self.det_ev <= self.det_pf;
        let calm = quiet && prev.iter().all(|p| p[1][0] < 0.5 || ((p[2][1] as i32) & (16 | 256 | 16384 | 2) == 0 && p[1][1] < 400.0));
        if !prev.is_empty() && nlog < 12 && (calm || std::env::var("DET_ALL").is_ok()) {
            for i in 0..n.min(prev.len()) {
                let (pq, pr) = (prev[i][1], prev[i][2]); let pm = pq[0] as usize; if !expl(&self.db, pm) { continue; }
                if (pr[1] as i32) & (16 | 256 | 16384 | 2) != 0 { continue; }
                let (q, r) = (self.rb.data[i * 8 + 1], self.rb.data[i * 8 + 2]); let fl = r[1] as i32;
                if q[0] as usize == pm && fl & (16 | 256 | 16384 | 2) == 0 { continue; }
                let pp = prev[i][0]; let ms = |v: f32| v * CELL_M * 60.0 * self.db.sub as f32;
                // 일부러 터뜨린 것은 뺀다: 지난 읽기에 둘레 3칸 안에 뜨겁거나(150°C 넘게) 타거나 터지는 중이거나 빠른(5 m/s 넘게) 입자가 있었으면 옮겨붙은 것
                let caused = prev.iter().enumerate().any(|(j, pj)| j != i && pj[1][0] > 0.5 && (pj[0][0] - pp[0]).hypot(pj[0][1] - pp[1]) <= 3.0
                    && (pj[1][1] > 150.0 || (pj[2][1] as i32) & (16 | 256 | 16384 | 2) != 0 || ms(pj[0][2].hypot(pj[0][3])) > 5.0));
                if (caused || pq[1] > 150.0) && std::env::var("DET_ALL").is_err() { continue; }
                let mut nb = Vec::new();
                for (j, pj) in prev.iter().enumerate() { if j == i || pj[1][0] < 0.5 { continue; } let d = (pj[0][0] - pp[0]).hypot(pj[0][1] - pp[1]); if d > 2.0 { continue; }
                    let mj = pj[1][0] as usize; nb.push(format!("{}#{j} T{:.0} v{:.0} fl{} d{:.1}", self.db.mats.get(mj).map(|m| m.name.as_str()).unwrap_or("?"), pj[1][1], ms(pj[0][2].hypot(pj[0][3])), pj[2][1] as i32, d)); if nb.len() >= 10 { break; } }
                lines.push(format!("[저절로] 재시작·불러오기 뒤 {age}프레임: {}#{i} ({:.1},{:.1}) 지난 T{:.0} v{:.0} m/s 깃발 {} aux {:.0} → 지금 {} T{:.0} 깃발 {} | 둘레: {}",
                    self.db.mats[pm].name, pp[0], pp[1], pq[1], ms(pp[2].hypot(pp[3])), pr[1] as i32, pq[3], self.db.mats.get(q[0] as usize).map(|m| m.name.as_str()).unwrap_or("?"), q[1], fl, nb.join(", ")));
                if lines.len() + nlog as usize >= 12 { break; }
            }
        }
        if !lines.is_empty() {
            let path = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("shardlab-det.txt"))).unwrap_or_else(|| "shardlab-det.txt".into());
            let mut txt = String::new(); for l in &lines { eprintln!("{l}"); txt += l; txt.push('\n'); }
            use std::io::Write; if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) { let _ = f.write_all(txt.as_bytes()); }
            self.det_w.2 += lines.len() as u32;
        }
        self.det_pf = self.frame_no;
        self.det_w.1 = (0..n).map(|i| [self.rb.data[i * 8], self.rb.data[i * 8 + 1], self.rb.data[i * 8 + 2]]).collect();
    }
    /// 입자별 pg 4칸만 비운다 (PG_CTL 제어 칸은 그대로)
    pub fn clear_pg(&self, enc: &mut wgpu::CommandEncoder) { if !pg_keep() { enc.clear_buffer(&self.propgas.pg, 0, Some(NP as u64 * 16)); } }
    /// 시험용: pg 칸 하나에 값을 쓴다 (지난 폭발이 남긴 값 흉내)
    pub fn pg_poke(&self, idx: usize, v: i32) { self.queue.write_buffer(&self.propgas.pg, (idx * 4) as u64, bytemuck::cast_slice(&[v])); }
    pub fn next_slots(&self) -> u32 { self.high_water }
    /// 시험용: 입자별 pg 4칸 (propgas 힘·부피, 충격 짝·홀) 앞 n개
    pub fn pg_dump(&self, n: usize) -> Vec<i32> {
        let n = n.min(NP as usize).max(1); let sz = (n * 16) as u64;
        let rb = self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: sz, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default()); enc.copy_buffer_to_buffer(&self.propgas.pg, 0, &rb, 0, sz); self.queue.submit([enc.finish()]);
        let sl = rb.slice(..); sl.map_async(wgpu::MapMode::Read, |_| {}); let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let v = { let mr = sl.get_mapped_range().unwrap(); bytemuck::cast_slice::<u8, i32>(&mr).to_vec() }; rb.unmap(); v
    }
    pub fn read_sync(&mut self) {
        // 이미 걸려 있던 읽기는 지금보다 앞 프레임의 상태다: 그것을 마저 받은 뒤 지금 프레임으로 한 번 더 읽는다
        // (예전에는 걸린 읽기만 기다려서, 빠른 GPU에서는 방금 바꾼 것이 안 보인 옛 상태를 돌려줬다)
        for _ in 0..2 {
            let want = self.frame_no;
            self.read_start();
            while self.pending_rb.is_some() || self.pending_air.is_some() {
                let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
                self.read_poll();
            }
            if self.rb.frame >= want || self.high_water == 0 { break; }
        }
    }
    /// 읽어 온 상태의 합계: (입자 수, 질량, 운동량 x·y, 운동 에너지, 열 에너지 근사). 질량은 녹은·증기·언 물질이면 원래 재질 질량.
    /// 열 에너지는 질량×온도(°C)×재질 비열 대신 1로 둔 근사 (보존 검사에서 운동 에너지가 어디로 갔는지 보는 용도)
    /// 새로 만든·발사한 입자 속도를 바로 세부단계 분할에 반영 (다음 읽기가 그 입자를 볼 때까지 유지)
    /// 화약 가스 시험 장부 (propgas::ledger)
    pub fn pg_ledger(&self) -> [f64; 4] { self.propgas.ledger(&self.device, &self.queue) }
    pub fn bump_v(&mut self, v: f32) { if v > VCAP { self.vcap = self.vcap.max(v); self.vcap_frame = self.frame_no; } if v > 0.3 { self.vbump = self.vbump.max(v); self.vbump_frame = self.frame_no; } self.vfast = self.vfast.max(v); }
    /// BIO_BURN: 인체 조직 입자 하나가 다 마를 때까지 받는 잠열 J (common.wgsl bioWaterF × 표 질량 × 2257). 인체 조직이 아니면 0
    /// common.wgsl isBio와 같은 인체 조직 판정 (SKIN..BRAIN, BIO2_LO..BIO2_HI: 법랑질·유리체·뇌척수액 등 포함)
    pub fn is_bio(&self, m: usize) -> bool {
        let id = |k: &str| self.db.ids.get(k).copied().unwrap_or(usize::MAX);
        (m >= id("SKIN") && m <= id("BRAIN")) || (m >= id("BIO2_LO") && m <= id("BIO2_HI"))
    }
    pub fn bio_dry_j(&self, m: usize) -> f32 {
        let id = |k: &str| self.db.ids.get(k).copied().unwrap_or(usize::MAX);
        let tab: [(&[&str], f32); 11] = [(&["HAIR"], 0.10), (&["FAT"], 0.15), (&["SKIN"], 0.65), (&["MUSCLE", "TONGUE"], 0.75), (&["BRAIN", "CORD"], 0.77),
            (&["ORGAN", "MUCOSA", "LUNG", "CORNEA"], 0.78), (&["CART", "VESSEL", "NERVE", "SCLERA"], 0.70), (&["TENDON", "LENS"], 0.62), (&["MARROW"], 0.40), (&["BONE"], 0.12), (&["DENTIN"], 0.10)];
        for (ks, wf) in tab { if ks.iter().any(|k| id(k) == m) { return wf * self.db.table_mass(m) * 2257.0; } }
        0.0
    }
    /// 입자 하나(1 cm³)의 열용량 J/K. phys.wgsl heatC0와 같은 표 (m: 지금 재질, base: 녹은 물질이면 원래 재질)
    pub fn heat_c(&self, m: usize, base: usize) -> f32 {
        let id = |k: &str| self.db.ids.get(k).copied().unwrap_or(usize::MAX);
        let vap = vap_hc() && (m == id("VAPOR") || m == self.db.ids.get("PLASMA").copied().unwrap_or(usize::MAX)) && base < self.db.mats.len() && base != m && self.db.mats[base].kind <= 3 && base != id("VAPOR");
        let mm = if m == id("MOLTEN") || vap { base } else { m };
        let tab = [("WATER", 4.18), ("BRINE", 4.0), ("BLOOD", 3.8), ("ICE", 1.93), ("SNOW", 0.6), ("STEAM", 2.0), ("STONE", 2.4), ("STEEL", 3.9), ("METAL", 3.9),
            ("COPPER", 3.45), ("LEAD", 1.45), ("ALUM", 2.4), ("GLASS", 2.1), ("SAND", 1.3), ("WOOD", 1.0), ("OIL", 1.7)];
        for (k, c) in tab { if mm == id(k) { return c; } }
        let bio = |k: &str| id(k) == mm;
        let lo = id("BIO2_LO"); let hi = id("BIO2_HI");
        if (mm >= id("SKIN") && mm <= id("BRAIN")) || (mm >= lo && mm <= hi) || bio("BONEFRAG") || bio("GEL") {
            // 인체 조직: 밀도 × 비열 (common.wgsl bioHC와 같은 값)
            let cp = if bio("FAT") { 2.4 } else if bio("BONE") || bio("BONEFRAG") || bio("DENTIN") { 1.3 } else if bio("ENAMEL") { 0.75 } else if bio("GEL") { 3.7 } else { 3.5 };
            return self.db.table_mass(mm) * cp;
        }
        if self.db.mats[mm].kind >= 4 { return 1.0; }
        (self.db.table_mass(mm) * 0.8).clamp(0.5, 3.8)
    }
    pub fn totals(&self) -> Totals { self.totals_of(&self.rb.data, self.rb.n) }
    /// 입자 버퍼(8 vec4/입자) 하나의 합계 (시험용: LED_DBG 패스별 에너지)
    pub fn totals_of(&self, data: &[[f32; 4]], n: usize) -> Totals {
        let mut t = Totals::default();
        let (mo, va, fr) = (self.db.id("MOLTEN"), self.db.id("VAPOR"), self.db.id("FROZEN"));
        let pl = self.db.ids.get("PLASMA").copied().unwrap_or(usize::MAX);
        let (water, ice, snow, steam) = (self.db.id("WATER"), self.db.id("ICE"), self.db.id("SNOW"), self.db.id("STEAM"));
        for s in 0..n.min(data.len() / 8) {
            let q = data[s * 8 + 1]; if q[0] < 0.5 { continue; }
            let mut m = q[0] as usize;
            if (m == mo || m == va || m == fr || m == pl) && q[3] > 0.5 && (q[3] as usize) < self.db.mats.len() { m = q[3] as usize; }
            let ms = self.db.table_mass(m);
            let p = data[s * 8];
            // 물질 질량: 얼음·눈·김 입자는 물 입자 하나가 얼거나 끓은 것(입자 수가 그대로)이라 물 입자 질량으로 센다.
            // 표 질량(얼음 0.9, 눈 0.3, 김 0.05 g)은 같은 부피 칸의 밀도라 움직임(관성·부력)에만 쓴다. 그래야 상변화와 공기 습기 사이에 질량 장부가 맞는다
            let sub_m = if m == ice || m == snow || m == steam { self.db.table_mass(water) } else { ms };
            t.n += 1; t.mass += sub_m as f64; t.px += (ms * p[2]) as f64; t.py += (ms * p[3]) as f64;
            t.ke += (0.5 * ms * (p[2] * p[2] + p[3] * p[3])) as f64; t.heat += (ms * q[1]) as f64;
            // 실제 단위 J: 입자 하나를 1 cm³로 보고(phys의 열용량 heatC와 같은 약속) 질량 = 표 질량 g, 속도 = cells_to_ms.
            // 열 = 열용량(J/K, phys heatC와 같은 표) × (온도 − 주변). 고정 온도·불꽃은 열원이라 뺀다
            let vr = cells_to_ms((p[2] * p[2] + p[3] * p[3]).sqrt(), self.db.sub) as f64;
            t.ke_j += 0.5 * ms as f64 * 1e-3 * vr * vr;
            let q0 = q[0] as usize; let kind = self.db.mats[q0].kind;
            let fixed_t = self.db.table[(q0 * self.db.mtw + 5) * 4 + 1] > -9000.0;
            // VAP_HC: 금속 플라스마(원래 재질이 고체·액체)는 kind 5여도 열을 센다 (phys·fx가 원래 재질 열용량으로 다룸)
            let metal_pl = vap_hc() && q0 == pl && m != q0 && m < self.db.mats.len() && self.db.mats[m].kind <= 3;
            if (kind != 5 || metal_pl) && !fixed_t { t.heat_j += self.heat_c(q0, m) as f64 * (q[1] as f64 - self.db.amb as f64); }
            // BIO_BURN: 마르는 중인 인체 조직은 받은 잠열을 aux에 들고 있다 (타는 중이면 aux는 남은 타는 시간)
            // 타는 중인 조직은 다 마른 뒤에야 붙으니 마를 열 전부를 든 채로 센다 (다 타면 그 몫이 김이 된다)
            if bio_burn() { let dj = self.bio_dry_j(q0); if dj > 0.0 { if (data[s * 8 + 2][1] as i32) & 2 != 0 { t.heat_j += dj as f64; } else if q[3] > 0.0 { t.heat_j += q[3].min(dj) as f64; } } }
        }
        // 공기가 주변보다 더 가진 열 (같은 때 읽은 공기 마당)
        t.heat_j += self.rb.air_heat_j;
        // 공기 속 수증기(식은 김이 섞인 것)도 질량이다
        t.mass += self.rb.air_vapor_g;
        t
    }
    fn after_read(&mut self, n: u32) {
        let mut alive = 0; let mut moving = 0; let mut vf = 0.0f32; let mut vfa = 0.0f32; let mut vfs = usize::MAX; let mut vfn = usize::MAX; let pgas = self.db.ids.get("PGAS").copied().unwrap_or(usize::MAX); let gpow = self.db.ids.get("GUNPOW").copied().unwrap_or(usize::MAX); let spow = self.db.ids.get("SPOW").copied().unwrap_or(usize::MAX);
        let lim = n.min(self.high_water) as usize;
        let (d0, d1, ph) = (self.db.id("SEMI_P") as f32, self.db.id("CONVEYOR") as f32, self.db.id("PHOTON") as f32);
        let mut devs = false;
        let (seed, plant) = (self.db.ids.get("SEED").copied().unwrap_or(usize::MAX), self.db.ids.get("PLANT").copied().unwrap_or(usize::MAX));
        let mut need = Need::default(); let amb = self.db.amb; let mtw = self.db.mtw; let smoke = self.db.id("SMOKE"); let mut hdbg = [0.0f32; 4];
        for s in 0..lim {
            let q = self.rb.data[s * 8 + 1];
            if q[0] < 0.5 {
                if !self.in_free[s] && self.spawned_at[s] <= self.rb.frame { self.in_free[s] = true; self.free_list.push(s as u32); }
                continue;
            }
            alive += 1;
            if (q[0] >= d0 - 0.5 && q[0] <= d1 + 0.5) || (q[0] - ph).abs() < 0.5 { devs = true; }
            {
                let m = q[0] as usize; let r = self.rb.data[s * 8 + 2]; let fl = r[1] as i32;
                let kind = self.db.mats.get(m).map(|x| x.kind).unwrap_or(0);
                if kind >= 4 || (q[0] - ph).abs() < 0.5 || q[1] > amb + 60.0 || fl & (2 | 16 | 256) != 0 { need.gas = true; }
                if fl & (16 | 256) != 0 || self.db.table.get((m * mtw + 3) * 4 + 1).copied().unwrap_or(0.0) > 0.0 { need.splat = true; }
                if r[2].abs() > 1e-4 { need.elec = true; }
                if m == seed || m == plant { need.plants = true; }
                // 고폭약(폭굉 생성 가스 EXG가 있는 재질)이나 그 생성 가스가 있으면 판 속 충격 패스를 둔다
                if (m == pgas && q[3] > 1000.5) || self.db.table.get((self.db.mats.len() * (self.db.mtw + 2) + m) * 4).copied().unwrap_or(0.0) > 0.0 { need.he = true; if m == pgas || fl & 16384 != 0 { need.he_live = true; } }
                if m == pgas || m == gpow || m == spow || (fl & 16384 != 0 && self.db.table.get((self.db.mats.len() * (self.db.mtw + 2) + m) * 4).copied().unwrap_or(0.0) > 0.0) { need.pgas = true; }   // 고폭약(폭굉 생성 가스 EXG)은 폭굉 대기(F_DETGO)일 때만: 놓여만 있으면 안 돈다   // 화약·화약 가스가 있을 때만 propgas 패스를 돈다
            }
            let p = self.rb.data[s * 8];
            if p[2].abs() + p[3].abs() > 0.004 { moving += 1; }
            // 화약 가스 알갱이 자체의 속도로는 쪼개지 않는다 (PGAS_V=1이면 예전처럼): 압력이 칸마다 달라 알갱이가 수천 m/s로 떨어도 압력은 칸 지도로 정해지고,
            // 움직임은 세부 단계마다 0.5칸, 벽은 gaswall이 막는다. 압력 안정은 가상 속도(vsig)로 쪼갠다
            if self.rb.data[s * 8 + 1][0] as usize == pgas { let he = self.rb.data[s * 8 + 1][3].round() as usize; let pm = if he > 1000 && he < 1000 + self.db.mats.len() { self.db.table_mass(he - 1000) } else { self.db.table_mass(pgas) }; let vsg = crate::propgas::vsig(self.rb.data[s * 8 + 5][3], pm, self.db.sub); vf = vf.max(vsg); if he > 1000 { hdbg[0] = hdbg[0].max(vsg); hdbg[1] = hdbg[1].max((p[2] * p[2] + p[3] * p[3]).sqrt()); hdbg[2] = hdbg[2].max(self.rb.data[s * 8 + 5][3]); hdbg[3] += 1.0; } if crate::propgas::count_vel() || (he > 1000 && he_gasv()) { vf = vf.max((p[2] * p[2] + p[3] * p[3]).sqrt()); } }
            else { let sp = (p[2] * p[2] + p[3] * p[3]).sqrt(); if sp > vfa { vfa = sp; vfs = s; }
                // 터지기를 기다리는 고폭약(F_DETGO, 폭굉 생성 가스 EXG): 세부 단계를 쪼개야 터진다 (phys.wgsl HE_VREQ와 같은 6 km/s)
                if (self.rb.data[s * 8 + 2][1] as i32) & 16384 != 0 && self.db.table.get((self.db.mats.len() * (self.db.mtw + 2) + self.rb.data[s * 8 + 1][0].round() as usize) * 4).copied().unwrap_or(0.0) > 0.0 { vf = vf.max(ms_to_cells(6000.0, self.db.sub)); } if (self.rb.data[s * 8 + 2][1] as i32) & 2097152 == 0 && !(psmoke_nosplit() && self.rb.data[s * 8 + 1][0] as usize == smoke && (self.rb.data[s * 8 + 2][1] as i32) & 262144 != 0) { if sp > vf { vf = sp; vfn = s; } } }   // 홀로 나는 조각(F_SOLO)은 쪼갬에서 뺀다 (sleep.wgsl과 같게)
        }
        if std::env::var("SPLIT_DBG").is_ok() && hdbg[3] > 0.0 { eprintln!("  고폭약 가스 {} 개: vsig 최고 {:.2} 속도 최고 {:.2} 칸/단계, 압력 최고 {:.0} bar", hdbg[3], hdbg[0], hdbg[1], hdbg[2]); }
        if std::env::var("SPLIT_DBG").is_ok() && vfs < self.rb.n { let r = self.rb.data[vfs * 8 + 2]; let p = self.rb.data[vfs * 8]; let ns = (0..self.rb.n).filter(|&k| (self.rb.data[k * 8 + 2][1] as i32) & 2097152 != 0).count(); eprintln!("홀로 {ns} 가장 빠른 입자 #{vfs} 재질 {} 깃발 {:x} 덩어리 {} 속도 {vfa:.3} (홀로 뺀 최고 {vf:.3}) 자리 ({:.1},{:.1})", self.rb.data[vfs * 8 + 1][0], r[1] as i32, r[0], p[0], p[1]);  if vfn < self.rb.n { let r = self.rb.data[vfn * 8 + 2]; let p = self.rb.data[vfn * 8]; let q = self.rb.data[vfn * 8 + 1]; let nb = (0..self.rb.n).filter(|&k| k != vfn && self.rb.data[k * 8 + 1][0] > 0.5 && { let o = self.rb.data[k * 8]; (o[0] - p[0]).powi(2) + (o[1] - p[1]).powi(2) < 1.69 }).count(); eprintln!("  홀로 아닌 가장 빠른 #{vfn} 재질 {} 깃발 {:x} 덩어리 {} v({:.2},{:.2}) 자리 ({:.1},{:.1}) 1.3칸 이웃 {nb}", q[0], r[1] as i32, r[0], p[2], p[3], p[0], p[1]); }}
        // 세부단계 자동 분할용: 읽은 시점의 최고 속도. 읽기를 시작한 뒤에 만든·발사한 빠른 입자(vbump)는 그 읽기에 안 보이니 남겨 둔다
        if self.rb.frame > self.vcap_frame { self.vcap = vfa.max(VCAP); }
        if self.rb.frame > self.vbump_frame { self.vbump = 0.0; }
        if self.rb.frame >= self.vfast_frame { self.vfast = vf.max(self.vbump); self.vfast_frame = self.rb.frame; }
        // 비어 있는 꼬리는 잘라서 계산을 줄인다
        let mut hw = self.high_water as usize;
        while hw > 0 && hw <= lim && self.rb.data[(hw - 1) * 8 + 1][0] < 0.5 && self.spawned_at[hw - 1] <= self.rb.frame { hw -= 1; }
        if hw + 4096 < self.high_water as usize {
            self.high_water = hw as u32;
            let hwu = hw as u32;
            let in_free = &mut self.in_free;
            self.free_list.retain(|&s| { if s >= hwu { in_free[s as usize] = false; false } else { true } });
        }
        // 폭발이 끝났거나(고폭약 가스·폭굉 대기 없어짐) 고폭약이 새로 나타나면 입자별 pg 칸(가스 힘·부피, 판 속 충격, 장약 크기)을 비운다.
        // 예전엔 지난 폭발의 충격 값이 입자 자리에 남아(재시작·불러오기·지우기 뒤에도) 그 자리를 물려받은 새 폭약이 장약 크기를 수천 칸으로 읽어,
        // 한동안 놀다 보면 어느 순간부터 폭약 하나에 화면의 고정 구조 전체가 깨지고 고정이 풀렸다. PG_KEEP=1이면 예전
        if !pg_keep() && ((self.need.he_live && !need.he_live) || (!self.need.he && need.he)) { let mut enc = self.device.create_command_encoder(&Default::default()); self.clear_pg(&mut enc); self.queue.submit([enc.finish()]); self.pg_clears += 1; if std::env::var("PGCLR_DBG").is_ok() { eprintln!("pg 비움 f{} he {}→{} live {}→{}", self.frame_no, self.need.he, need.he, self.need.he_live, need.he_live); } }
        self.rb.n = lim; self.rb.alive = alive; self.rb.moving = moving; self.devs_live = devs; self.need = need;
        self.det_watch();
        // PLATE_FT=1(시험): 읽은 뒤 CPU 일(덩어리 나누기·판 변환 등)이 0.3 ms 넘으면 찍기
        let pft = std::env::var("PLATE_FT").is_ok(); let mut tl: Vec<(&str, f64)> = Vec::new(); let mut tk = std::time::Instant::now();
        macro_rules! tm { ($n:expr) => { if pft { let d = tk.elapsed().as_secs_f64() * 1e3; tl.push(($n, d)); tk = std::time::Instant::now(); } } }
        tm!("앞");
        self.find_splits(lim); tm!("find_splits");
        for c in crate::armor::take_cracks(self) { self.glass_crack(&c, lim); }
        self.gs_pick(lim, None); tm!("gs_pick");
        self.auto_cluster(lim); tm!("auto_cluster");
        self.auto_aim(lim); tm!("auto_aim");
        self.mpm_detach(lim); tm!("mpm_detach");
        self.crater_check(lim); tm!("crater_check");
        self.plate_rest(lim); tm!("plate_rest");
        if pft && tl.iter().any(|x| x.1 > 0.3) { eprintln!("PLATE_FT 읽기 f{}: {}", self.rb.frame, tl.iter().map(|(n, d)| format!("{n} {d:.2}")).collect::<Vec<_>>().join(" · ")); }
    }
    /// 세부 단계 덩어리 나누기(GSPLIT)가 지켜볼 덩어리 고르기: 빠른 입자(GSPLIT_MS, 기본 80 m/s)가 앞으로 두 프레임 갈 길(8칸 격자)에 입자가 있는
    /// 다른 덩어리 중 많이 걸친 것 최대 4개. 고른 뒤 GSPLIT_HOLD(8) 읽기 동안 계속 본다. 판 입자(F_LSM)·붙이기 중(F_WELD)·너무 큰 덩어리는 뺀다
    fn gs_pick(&mut self, lim: usize, shot: Option<&Launch>) {
        let Some(gs) = self.gsplit.as_ref() else { return };
        let (nmax, frame) = (gs.nmax, self.rb.frame);
        let ev = |k: &str, d: f32| std::env::var(k).ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(d);
        let thr = ms_to_cells(ev("GSPLIT_MS", 80.0), self.db.sub); let hold = ev("GSPLIT_HOLD", 8.0) as u64;
        let look = 2.0 * self.db.sub as f32 * self.sub_dt.max(0.01);
        let d = &self.rb.data; const CS: f32 = 8.0;
        let mut mark: std::collections::HashSet<(i32, i32)> = Default::default();
        let mut fastg: std::collections::HashMap<i64, (f32, u32)> = Default::default();
        for s in 0..lim {
            let q = d[s * 8 + 1]; if q[0] < 0.5 { continue; }
            let mut p = d[s * 8]; let r = d[s * 8 + 2];
            if let Some(l) = shot { if if l.kind == 1 { (r[0] - l.group).abs() < 0.5 } else { p[0] >= l.rect[0] && p[0] <= l.rect[2] && p[1] >= l.rect[1] && p[1] <= l.rect[3] } { p[2] = l.vel[0]; p[3] = l.vel[1]; } }
            let v = (p[2] * p[2] + p[3] * p[3]).sqrt();
            if r[0] > 0.5 { let e = fastg.entry(r[0].round() as i64).or_insert((0.0, 0)); e.0 += v; e.1 += 1; }
            if v < thr { continue; }
            let len = (v * look).min(600.0); let nst = (len / (CS * 0.5)).ceil().max(1.0) as i32;
            for k in 0..=nst { let t = k as f32 / nst as f32 * look; let x = p[0] + p[2] * t; let y = p[1] + p[3] * t;
                for dy in -1..=1 { for dx in -1..=1 { mark.insert(((x / CS).floor() as i32 + dx, (y / CS).floor() as i32 + dy)); } } }
        }
        let mut cnt: std::collections::HashMap<i64, (u32, u32, bool)> = Default::default();   // 길 위 입자 수, 전체 입자 수, 뺄 덩어리
        for s in 0..lim {
            let q = d[s * 8 + 1]; if q[0] < 0.5 { continue; } let r = d[s * 8 + 2]; if r[0] < 0.5 { continue; }
            let g = r[0].round() as i64; let p = d[s * 8];
            let e = cnt.entry(g).or_insert((0, 0, false)); e.1 += 1;
            if (r[1] as i32) & (F_LSM | F_WELD) != 0 { e.2 = true; }
            if !mark.is_empty() && mark.contains(&((p[0] / CS).floor() as i32, (p[1] / CS).floor() as i32)) { e.0 += 1; }
        }
        let gs = self.gsplit.as_mut().unwrap();
        for (&g, &(on, n, bad)) in &cnt {
            let fast = fastg.get(&g).map(|&(sv, k)| sv / k.max(1) as f32 >= thr).unwrap_or(false);
            if on > 0 && !bad && !fast && n >= 2 && (n as usize) <= nmax { gs.watch.insert(g, frame); }
            if bad || n as usize > nmax { gs.watch.remove(&g); }
        }
        gs.watch.retain(|g, f| frame.saturating_sub(*f) <= hold && cnt.contains_key(g));
        let mut ws: Vec<(i64, u32)> = gs.watch.keys().map(|&g| (g, cnt.get(&g).map(|c| c.0).unwrap_or(0))).collect();
        ws.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0))); ws.truncate(crate::gsplit::GS_W);
        let mut lists: std::collections::HashMap<i64, Vec<u32>> = ws.iter().map(|&(g, _)| (g, Vec::new())).collect();
        if !lists.is_empty() { for s in 0..lim { let r = d[s * 8 + 2]; if r[0] < 0.5 || d[s * 8 + 1][0] < 0.5 { continue; } if let Some(v) = lists.get_mut(&(r[0].round() as i64)) { v.push(s as u32); } } }
        gs.list = ws.iter().map(|&(g, _)| (g as f32, lists.remove(&g).unwrap_or_default())).collect();
        if std::env::var("GSPLIT_DBG").is_ok() && !gs.list.is_empty() { eprintln!("세부 단계 나누기 f{frame}: 지켜봄 {:?}", gs.list.iter().map(|(g, m)| (*g, m.len())).collect::<Vec<_>>());
            // 결합 조각과 큰 조각 사이 쉼 자세 최소 거리 (셰이더 판단 확인용)
            for (g, m) in &gs.list {
                let idx: std::collections::HashMap<u32, usize> = m.iter().enumerate().map(|(k, &s)| (s, k)).collect();
                let mut par: Vec<usize> = (0..m.len()).collect();
                fn f(p: &mut [usize], mut x: usize) -> usize { while p[x] != x { p[x] = p[p[x]]; x = p[x]; } x }
                for (k, &s) in m.iter().enumerate() { let s = s as usize; for b in 0..8 { let jf = if b < 4 { d[s * 8 + 3][b] } else { d[s * 8 + 4][b - 4] }; if jf < 0.5 { continue; }
                    if let Some(&kj) = idx.get(&(jf.round() as u32 - 1)) { let (a, c) = (f(&mut par, k), f(&mut par, kj)); if a != c { par[a] = c; } } } }
                let mut cs: std::collections::HashMap<usize, Vec<usize>> = Default::default(); for k in 0..m.len() { let r = f(&mut par, k); cs.entry(r).or_default().push(k); }
                let mut big: Vec<&Vec<usize>> = cs.values().filter(|v| v.len() >= 40).collect(); big.sort_by_key(|v| std::cmp::Reverse(v.len()));
                let mut dm = Vec::new();
                for i in 0..big.len() { for j in i + 1..big.len() { let mut md = f32::MAX; for &a in big[i] { let qa = d[m[a] as usize * 8 + 7]; for &b in big[j] { let qb = d[m[b] as usize * 8 + 7]; md = md.min(((qa[0] - qb[0]).powi(2) + (qa[1] - qb[1]).powi(2)).sqrt()); } } dm.push((i, j, md)); } }
                eprintln!("  덩어리 {g}: 조각 {} 큰 조각 {:?} 쉼 거리 {:?}", cs.len(), big.iter().map(|v| v.len()).collect::<Vec<_>>(), dm);
            } }
    }
    /// 판 입자 중 고정 입자와 더는 이어지지 않은 조각(뜯겨 날아간 것)은 판 계산에서 빼 예전처럼 덩어리(강체, 지금 모양 그대로)로 돌린다.
    /// 떨어진 조각까지 판 둘레 창에 넣으면 창이 커져 빠른 길을 못 쓰고, 날아가는 조각이 판을 계속 깨워 맞은 뒤 프레임이 수백 ms 걸렸다.
    /// 조각 나누기는 다음 읽기에 find_splits가 결합으로 한다
    /// PLATE_REST(초, 기본 0.5, 0이면 끔): 맞은 판이 그만큼 잠잠하면(판 입자 0.3 m/s 아래, 둘레 12칸 안에 30 m/s 넘는 것 없음) 판 입자를 강체로 되돌리고
    /// 판 계산을 끈다. 예전엔 한 번 맞은 판이 끝까지 판 계산(세부 단계마다 작업 그룹 하나)에 남아 맞은 뒤 프레임마다 GPU가 약 0.6 ms 더 들었다(노트북).
    /// 큰 구조의 둘레만 바꾼 판은 원래 덩어리로 번호를 되돌리는데, 원래 덩어리가 쉼 자세에서 움직였으면(쉼 자세가 어긋나 끌려감) 되돌리지 않는다
    fn plate_rest(&mut self, lim: usize) {
        let thr = std::env::var("PLATE_REST").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.5);
        if thr <= 0.0 || !self.plate_mpm { return; }
        let dbg = std::env::var("PLATE_DBG").is_ok();
        if let Some((f0, gs)) = self.plate_rest_pend.clone() {
            if self.rb.frame <= f0 || self.relab_on { return; }
            let d = &self.rb.data; let mut rel = vec![[0.0f32; 4]; lim]; let mut nr = 0;
            let mut nl = 0;
            for &(ng, _) in &gs { for it in &self.mpm.items { if (it.1 & 0x0fff_ffff) as i64 == ng && it.1 & 0x8000_0000 == 0 { let s2 = it.0 as usize; if s2 < lim && d[s2 * 8 + 1][0] > 0.5 && (d[s2 * 8 + 2][1] as i32) & F_LSM != 0 { nl += 1; } } } }
            if nl > 0 { if dbg { eprintln!("판 휨: 되돌릴 판 입자 {nl}개가 아직 판 입자라 한 번 더 기다림"); } return; }
            // 둘레만 바꾼 판: 입자마다 가장 가까운 닻(둘레 강체 입자)의 지금 덩어리로 (구멍으로 판이 위아래 조각으로 나뉘었으면 각자 가까운 쪽으로)
            for &(ng, p) in &gs { if ng == p { continue; }
                let anc: Vec<([f32; 2], f32)> = self.mpm.items.iter().filter(|it| it.1 & 0x8000_0000 != 0 && (it.1 & 0x0fff_ffff) as i64 == ng).filter_map(|it| { let s2 = it.0 as usize; (s2 < lim && d[s2 * 8 + 1][0] > 0.5 && d[s2 * 8 + 2][0] > 0.5 && (d[s2 * 8 + 2][1] as i32) & F_LSM == 0 && (d[s2 * 8 + 2][0] - ng as f32).abs() > 0.25).then(|| ([d[s2 * 8][0], d[s2 * 8][1]], d[s2 * 8 + 2][0])) }).collect();
                let has_p = (0..lim).any(|s| d[s * 8 + 1][0] > 0.5 && (d[s * 8 + 2][0] - p as f32).abs() < 0.25);
                for s in 0..lim { if d[s * 8 + 1][0] < 0.5 || (d[s * 8 + 2][0] - ng as f32).abs() > 0.25 { continue; } let q = d[s * 8];
                    let near = anc.iter().map(|(a, g)| ((a[0] - q[0]).powi(2) + (a[1] - q[1]).powi(2), *g)).min_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
                    let to = match near { Some((r2, g)) if r2 < 36.0 => g, _ if has_p => p as f32, _ => continue };
                    rel[s] = [ng as f32, to, 4.0, 0.0]; nr += 1; } }   // F_FRESH(4): 붙을 덩어리 이웃과 첫 단계에 결합을 다시 맺는다 (판 입자로 있는 동안 둘레와 결합이 없어 붙여도 find_splits가 떼어 냈다)
            if nr > 0 { let was = self.relab_on; self.relab_put(&rel); if !was { self.relab_quiet = true; } }
            for &(ng, p) in &gs { self.lsm_done.remove(&ng); self.plate_parent.remove(&ng); self.mpm_part.remove(&p); }
            if self.lsm_done.is_empty() { self.mpm.reset(); }
            if dbg { eprintln!("판 휨: 잠잠한 판 {:?}을 강체로 되돌림 (번호 되돌림 {nr}입자){}", gs, if self.lsm_done.is_empty() { ", 판 계산 끔" } else { "" }); }
            self.plate_rest_pend = None; self.plate_quiet = (0, 0.0); self.plate_rest_ref.clear(); return;
        }
        if !self.mpm.live() || self.lsm_done.is_empty() || self.relab_on { self.plate_quiet = (0, 0.0); self.plate_rest_ref.clear(); return; }
        let d = &self.rb.data; let ms = |v: [f32; 4]| cells_to_ms((v[2] * v[2] + v[3] * v[3]).sqrt(), self.db.sub);
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN); let mut vp = 0.0f32; let mut np = 0;
        for it in &self.mpm.items { if it.1 & 0x8000_0000 != 0 { continue; } let s = it.0 as usize; if s >= lim || d[s * 8 + 1][0] < 0.5 || (d[s * 8 + 2][1] as i32) & F_LSM == 0 { continue; }
            let p = d[s * 8]; x0 = x0.min(p[0]); y0 = y0.min(p[1]); x1 = x1.max(p[0]); y1 = y1.max(p[1]); vp = vp.max(ms(p)); np += 1; }
        let mut vn = 0.0f32; let mut mn = 0usize;
        if x0 <= x1 { for s in 0..lim { if d[s * 8 + 1][0] < 0.5 { continue; } let p = d[s * 8]; if p[0] > x0 - 12.0 && p[0] < x1 + 12.0 && p[1] > y0 - 12.0 && p[1] < y1 + 12.0 { let v = ms(p); if v > vn { vn = v; mn = d[s * 8 + 1][0] as usize; } } } }
        // 판 입자가 제자리에서 떨기만 하는 경우(노트북 전차: 최고 0.44 m/s에서 안 내려감): 최고 PLATE_REST_VJ(2 m/s) 아래이고 잠잠 창 시작 뒤
        // 어느 판 입자도 PLATE_REST_DJ칸(0.3) 넘게 옮기지 않았으면 잠잠으로 본다 (천천히 흘러내리는 판은 곧 0.3칸을 넘어 창이 다시 시작)
        let vj = std::env::var("PLATE_REST_VJ").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(2.0);
        let dj = std::env::var("PLATE_REST_DJ").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.3);
        let mut disp = 0.0f32;
        for (&s, r) in &self.plate_rest_ref { if s < lim && d[s * 8 + 1][0] > 0.5 { let p = d[s * 8]; disp = disp.max((p[0] - r[0]).abs().max((p[1] - r[1]).abs())); } }
        let v0 = std::env::var("PLATE_REST_V").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.3);   // 0이면 떨림 길(이동 거리)만으로 시험
        let quiet = vn <= 30.0 && (vp <= v0 || (vp <= vj && disp <= dj));
        if dbg && std::env::var("PLATE_REST_DBG").is_ok() { eprintln!("판 휨 잠잠: 판 입자 {np} 최고 {vp:.2} m/s · 창 시작 뒤 최대 이동 {disp:.2}칸 · 둘레 최고 {vn:.0} m/s({}) · {:.2} s", self.db.mats.get(mn).map(|m| m.name.as_str()).unwrap_or("?"), self.plate_quiet.1); }
        // 잠잠한 시간: 읽기 사이 프레임 수 × 프레임 게임 시간 (읽기가 매 프레임이 아닐 수 있다)
        let fr = self.rb.frame;
        if !quiet { self.plate_quiet = (fr, 0.0); self.plate_rest_ref.clear(); return; }
        if self.plate_rest_ref.is_empty() { for it in &self.mpm.items { if it.1 & 0x8000_0000 != 0 { continue; } let s = it.0 as usize; if s < lim && d[s * 8 + 1][0] > 0.5 && (d[s * 8 + 2][1] as i32) & F_LSM != 0 { self.plate_rest_ref.insert(s, [d[s * 8][0], d[s * 8][1]]); } } }
        let df = if self.plate_quiet.0 == 0 { 1.0 } else { fr.saturating_sub(self.plate_quiet.0).max(1) as f32 }; self.plate_quiet = (fr, self.plate_quiet.1 + df * (if self.dt > 0.0 && self.dt < 1.0 { self.dt } else { 1.0 }) / 60.0);
        if self.plate_quiet.1 < thr { return; }
        let mut gs = Vec::new();
        for &ng in self.lsm_done.keys() { let p = self.plate_parent.get(&ng).copied().unwrap_or(ng);
            // 붙을 덩어리(닻들의 지금 덩어리, 없으면 원래 덩어리)가 쉼 자세에서 움직였으면 안 함 (지금 자리를 쉼 자세로 붙이면 어긋나 끌려감)
            if p != ng { let mut tg: std::collections::HashSet<i64> = self.mpm.items.iter().filter(|it| it.1 & 0x8000_0000 != 0 && (it.1 & 0x0fff_ffff) as i64 == ng).filter_map(|it| { let s2 = it.0 as usize; (s2 < lim && d[s2 * 8 + 1][0] > 0.5 && d[s2 * 8 + 2][0] > 0.5).then(|| d[s2 * 8 + 2][0].round() as i64) }).collect();
                if tg.is_empty() { tg.insert(p); }
                let mut mv = 0.0f32; for s in 0..lim { if d[s * 8 + 1][0] > 0.5 && tg.contains(&(d[s * 8 + 2][0].round() as i64)) && (d[s * 8 + 2][0] - d[s * 8 + 2][0].round()).abs() < 0.25 { let (a, b) = (d[s * 8], d[s * 8 + 7]); mv = mv.max((a[0] - b[0]).abs().max((a[1] - b[1]).abs())); } }
                if dbg { eprintln!("판 휨: 잠잠한 판 {ng} 붙을 덩어리 {tg:?} 쉼 자세 어긋남 {mv:.3}칸"); }
                if mv > 0.05 { if dbg { eprintln!("판 휨: 잠잠한 판 {ng}의 붙을 덩어리 {tg:?}가 쉼 자세에서 {mv:.2}칸 움직여 안 되돌림"); } continue; } }
            gs.push((ng, p)); }
        self.plate_quiet = (fr, 0.0); self.plate_rest_ref.clear();
        if gs.is_empty() { return; }
        for &(ng, _) in &gs { self.mpm.remove(&self.queue, Some(ng as u32)); }
        self.plate_rest_pend = Some((self.rb.frame, gs));
    }
    fn mpm_detach(&mut self, lim: usize) {
        if !self.plate_mpm || !self.mpm.live() || self.mpm.prof == 3 { return; }
        let d = &self.rb.data;
        let on = |s: usize| s < lim && d[s * 8 + 1][0] > 0.5 && (d[s * 8 + 2][1] as i32) & F_LSM != 0;
        let mut cell: std::collections::HashMap<(i32, i32), Vec<usize>> = Default::default();
        let mut idx: Vec<usize> = Vec::new();
        // 닻(큰 구조에서 둘레만 바꾼 판을 붙잡는 강체 입자)도 이어짐의 시작점이다
        let anc = |k: usize| self.mpm.items[k].1 & 0x8000_0000 != 0;
        let mut ancs: Vec<usize> = Vec::new();
        for (k, it) in self.mpm.items.iter().enumerate() { let s = it.0 as usize; let a = anc(k);
            if (a && s < lim && d[s * 8 + 1][0] > 0.5) || (!a && on(s)) { let p = d[s * 8]; cell.entry((p[0].floor() as i32, p[1].floor() as i32)).or_default().push(k); if a { ancs.push(k); } else { idx.push(k); } } }
        if idx.is_empty() { return; }
        let mut seen = vec![false; self.mpm.items.len()];
        let mut q: Vec<usize> = idx.iter().copied().filter(|&k| { let s = self.mpm.items[k].0 as usize; (d[s * 8 + 2][1] as i32) & F_PIN != 0 }).collect();
        q.extend(ancs);
        for &k in &q { seen[k] = true; }
        while let Some(k) = q.pop() {
            let s = self.mpm.items[k].0 as usize; let p = d[s * 8]; let (cx, cy) = (p[0].floor() as i32, p[1].floor() as i32);
            for dy in -2..=2 { for dx in -2..=2 { if let Some(v) = cell.get(&(cx + dx, cy + dy)) { for &j in v { if !seen[j] {
                let pj = d[self.mpm.items[j].0 as usize * 8]; let (ex, ey) = (pj[0] - p[0], pj[1] - p[1]);
                if ex * ex + ey * ey < 1.6 * 1.6 { seen[j] = true; q.push(j); }
            } } } } }
        }
        let off: Vec<usize> = idx.into_iter().filter(|&k| !seen[k]).collect();
        // 덩어리 전체가 핀·닻에 안 이어졌으면(자유 판) 판 계산에 남겨 휘게 하고 잠들 때 강체로 (mark_free). 고정된 판에서 떨어져 나간 조각만 바로 강체로
        let gm = |k: usize| self.mpm.items[k].1 & 0x0fff_ffff;
        let held: std::collections::HashSet<u32> = (0..self.mpm.items.len()).filter(|&k| seen[k]).map(gm).collect();
        let (free, det): (Vec<usize>, Vec<usize>) = off.into_iter().partition(|&k| !held.contains(&gm(k)));
        if !det.is_empty() && crater_deg() > 0.0 && !self.crater_ax.is_empty() { self.crater_det(&det); }
        if !det.is_empty() { self.mpm.detach(&self.queue, &det); }
        if !free.is_empty() { self.mpm.mark_free(&self.queue, &free); }
    }

    /// 판 휨(실험, joint_auto): 닻으로 고정된 연성 금속 덩어리를 조각으로 나눠 조각 사이를 소성 관절로 잇는다.
    /// 고정되지 않은 덩어리(탄자 등)는 그대로 둔다. 한 번 나눈 덩어리와 그 조각은 다시 나누지 않는다.
    /// 판 휨 켜고 끄기. 끄면 나눴던 조각을 원래 덩어리로 다시 합친다 (관절 없이 조각만 남으면 결합으로만 이어져 흐물거린다)
    pub fn set_plate_bend(&mut self, on: bool) {
        if self.lsm_mode { self.joint_auto = on; if !on { self.unlsm(None); } return; }
        if on { if self.joint.iters == 0 { self.joint.iters = 4; } self.joint_auto = true; return; }
        self.joint_auto = false; self.joint.iters = 0;
        self.unjoint(None);
    }
    /// 조각낸 판을 원래 덩어리로 다시 합친다 (origin이 None이면 모두)
    fn unjoint(&mut self, origin: Option<i64>) {
        if self.joint_done.is_empty() { return; }
        let d = &self.rb.data; let lim = self.rb.n;
        let rel: Vec<[f32; 4]> = (0..lim).map(|s| {
            let g = d[s * 8 + 2][0].round() as i64;
            match self.joint_done.get(&g) { Some(&o) if d[s * 8 + 1][0] > 0.5 && o != g && origin.is_none_or(|x| x == o) => [g as f32, o as f32, 0.0, 0.0], _ => [0.0; 4] }
        }).collect();
        self.queue.write_buffer(&self.relab, 0, bytemuck::cast_slice(&rel)); self.relab_on = true; self.relab_quiet = false;
        match origin { None => self.joint_done.clear(), Some(o) => { self.joint_done.retain(|_, v| *v != o); self.joint_never.insert(o); } }
    }
    /// 판 입자로 바꾼 판을 다시 덩어리로 (g가 None이면 모두). 찢어져 떨어진 부분은 다음 읽기에 find_splits가 나눈다
    fn unlsm(&mut self, g: Option<i64>) {
        let keys: Vec<i64> = self.lsm_done.keys().copied().filter(|k| g.is_none_or(|x| x == *k)).collect();
        if keys.is_empty() { return; }
        if self.plate_mpm { for k in keys { self.lsm_done.remove(&k); self.joint_never.insert(k); self.mpm.remove(&self.queue, Some(k as u32)); } return; }
        let mut req: Vec<[f32; 4]> = Vec::new(); let mut lo = u32::MAX;
        let mut items = Vec::new();
        for k in keys { if let Some(v) = self.lsm_done.remove(&k) { for s in v { lo = lo.min(s); items.push((s, k)); } } self.joint_never.insert(k); }
        let hi = items.iter().map(|e| e.0).max().unwrap_or(0);
        req.resize((hi - lo + 1) as usize, [0.0; 4]);
        for (s, k) in items { req[(s - lo) as usize] = [2.0, k as f32, 0.0, 0.0]; }
        self.queue.write_buffer(&self.lsm.conv, lo as u64 * 16, bytemuck::cast_slice(&req));
        self.lsm.conv_on.store(true, std::sync::atomic::Ordering::Relaxed);
        if self.lsm_done.is_empty() { self.lsm.live = false; }
    }
    /// 판 휨이 이 탄에 무엇을 바꿀지 정한다 (부수 효과 없음, 조준 중 화면 표시와 실제 발사가 같이 쓴다).
    /// org = 탄 앞끝, dir = 단위 방향, lo..hi = 앞끝 기준 옆 폭(칸), ke_j = 탄 운동 에너지(J), shot = 탄 입자인지
    /// 판 휨이 켜져 있어 쏠 때 판을 바꿀 수 있는지 (조준 중 화면 표시용)
    pub fn plate_bend_live(&self) -> bool { self.joint_auto && self.plate_mpm && self.rigid }
    pub fn plate_plan(&self, org: [f32; 2], dir: [f32; 2], lo: f32, hi: f32, ke_j: f64, shot: &dyn Fn(usize) -> bool) -> Result<PlatePlan, String> {
        let lim = self.rb.n.min(self.rb.data.len() / 8); if lim == 0 { return Err("입자 없음".into()); }
        let mtw = self.db.mtw * 4;
        let duct = |m: usize| self.bends(m);
        let d = &self.rb.data;
        let mut cell: std::collections::HashMap<(i32, i32), usize> = Default::default();
        for s in 0..lim { let q = d[s * 8 + 1]; let r = d[s * 8 + 2]; if q[0] < 0.5 || r[0] < 0.5 || shot(s) || self.db.table_kind(q[0] as usize) != 1 { continue; }
            let p = d[s * 8]; cell.insert((p[0].floor() as i32, p[1].floor() as i32), s); }
        // 탄 길: 앞끝에서 2000칸까지 0.5칸씩, 옆으로는 탄 폭 안을 1칸씩 본다
        let mut hit: Option<usize> = None;
        let mut t = 0.0f32;
        'm: while t < 2000.0 {
            let mut bb = lo; while bb <= hi + 0.01 {
                let x = org[0] + dir[0] * t - dir[1] * bb; let y = org[1] + dir[1] * t + dir[0] * bb;
                if let Some(&s) = cell.get(&(x.floor() as i32, y.floor() as i32)) { hit = Some(s); break 'm; }
                bb += 1.0; }
            t += 0.5;
        }
        let Some(hs) = hit else { return Err(format!("탄 길에 고체 없음 (앞끝 {org:?} 방향 {dir:?} 폭 {lo:.1}~{hi:.1} 고체 칸 {} 입자 {lim})", cell.len())); };
        // 시험 PLATE_PLUG_TD: 미리 판 입자로 바꿔 둔 곧은 판(쏘기 전 자동 변환)도 마개 뚫림 두께면 강체로 되돌려 구멍 모델로 (plate_aim이 '마개:' 를 보고 되돌림)
        // 시험 PLATE_MID: 같은 경우 되돌리지 않고 '중간:g:시선두께:탄폭' 으로 plate_aim이 구멍 둘레 받침만 키운다 (mid_grade)
        let mid_td = self.mid_td();
        if (d[hs * 8 + 2][1] as i32) & F_LSM != 0 { if let Some(td) = std::env::var("PLATE_PLUG_TD").ok().and_then(|v| v.parse::<f32>().ok()).or(mid_td) {
            let g = d[hs * 8 + 2][0].round() as i64; let hp = [d[hs * 8][0], d[hs * 8][1]];
            let tk_los = { let mut k = 0.0f32; while k < 64.0 { let x = hp[0] + dir[0] * k; let y = hp[1] + dir[1] * k;
                match cell.get(&(x.floor() as i32, y.floor() as i32)) { Some(&s) if (d[s * 8 + 2][0] - g as f32).abs() < 0.5 => k += 0.5, _ => break } } k };
            let wd = (hi - lo + 1.0).max(1.0);
            if std::env::var("PLATE_DBG").is_ok() { eprintln!("판 휨 조준(이미 판): 시선 두께 {tk_los:.1}칸, 탄 폭 {wd:.1}칸"); }
            if tk_los > td * wd && self.lsm_done.contains_key(&g) { return Err(if mid_td.is_some() { { let bc = 0.5 * (lo + hi); format!("중간:{g}:{tk_los}:{wd}:{}:{}", org[0] - dir[1] * bc, org[1] + dir[0] * bc) } } else { format!("마개:{g}") }); } } }
        if !duct(d[hs * 8 + 1][0] as usize) || (d[hs * 8 + 2][1] as i32) & F_LSM != 0 { return Err(format!("맞을 입자 #{hs}가 연성 금속 아님 또는 이미 판")); }
        let g = d[hs * 8 + 2][0].round() as i64; if self.joint_never.contains(&g) { return Err(format!("덩어리 {g}는 바꾸지 않기로 한 것")); }
        let hp = [d[hs * 8][0], d[hs * 8][1]];
        // PLATE_CTR(시험, 기본 끔): 원판 가운데를 탄 길에서 처음 닿은 칸(탄 폭의 한쪽 끝) 대신 탄 축이 그 덩어리에 닿는 칸으로.
        // 큰 포탄(지름 24칸)은 끝 칸이 축에서 12칸 떨어져 원판이 구멍 한쪽(위)에만 걸려 위쪽만 꽃잎처럼 말리고 아래는 곧게 뚫렸다
        let hp = if std::env::var("PLATE_CTR").map(|v| v != "0").unwrap_or(true) { let bc = 0.5 * (lo + hi); let mut k = 0.0f32; let mut c = hp;
            while k < 2000.0 { let x = org[0] + dir[0] * k - dir[1] * bc; let y = org[1] + dir[1] * k + dir[0] * bc;
                if let Some(&s) = cell.get(&(x.floor() as i32, y.floor() as i32)) { if (d[s * 8 + 2][0] - g as f32).abs() < 0.5 { c = [d[s * 8][0], d[s * 8][1]]; break; } } k += 0.5; }
            c } else { hp };
        let mem: Vec<usize> = (0..lim).filter(|&s| d[s * 8 + 1][0] > 0.5 && (d[s * 8 + 2][0] - g as f32).abs() < 0.5).collect();
        // MPM_ONE(시험, 기본 끔): 이미 판 입자 영역이 있는 덩어리에 둘째 영역을 또 바꾸지 않는다. 큰 포탄 → 그린 전차(한 덩어리)에서 앞벽 둘레를 판 입자로 바꾼 뒤
        // 날아간 조각이 버팀대를 칠 때 같은 덩어리 11의 둘째 영역을 바꾸면 그다음 프레임에 끝 열·운동 에너지가 처음 KE의 4~6배로 터졌다(4번 중 2~3번)
        if mpm_one() && (self.mpm_part.contains(&g) || mem.iter().any(|&s| (d[s * 8 + 2][1] as i32) & F_LSM != 0)) { return Err(format!("덩어리 {g}에 이미 판 입자 영역이 있음 (MPM_ONE)")); }
        let mut mid: Option<[f32; 4]> = None;
        // PLATE_RW(시험, 기본 0=끔): 탄 폭이 판 휨 원판보다 크면 원판이 탄 앞에서 통째로 뜯겨 날아간다(지름 26 cm 큰 포탄 → 선 전차 앞판이 사라짐).
        // 켜면 반지름을 탄 폭의 절반 + PLATE_RW칸 이상으로 키운다(큰 포탄에서 앞판이 꽃잎처럼 접혀 들어감)
        let rad = { let rw = std::env::var("PLATE_RW").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0); if rw > 0.0 { self.plate_r.max(0.5 * (hi - lo + 1.0) + rw) } else { self.plate_r } };
        let dist = |s: usize| { let p = d[s * 8]; ((p[0] - hp[0]).powi(2) + (p[1] - hp[1]).powi(2)).sqrt() };
        // 시험 PLATE_WIDE=1(기본 끔): 휘는 자리를 고정 반지름(16칸)으로 정하지 않는다: 맞은 곳에서 판을 따라 판 계산 창(마디 수)과 입자 수(900)가 받는 데까지 다 판 입자로 두고,
        // 어디까지 휠지는 힘이 정한다. 전차 포탄 800에서 처음 7프레임 1.8 → 4.6초, 바퀴 쪽 강철이 가루로 부서져 아직 못 켠다
        let rad = if !std::env::var("PLATE_WIDE").is_ok_and(|v| v == "1") { rad } else {
            let mut v: Vec<(f32, usize)> = mem.iter().copied().filter(|&s| duct(d[s * 8 + 1][0] as usize)).map(|s| (dist(s), s)).collect(); v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            let (mut b, mut r) = ([f32::MAX, f32::MAX, f32::MIN, f32::MIN], rad);
            for (k, &(t, s)) in v.iter().enumerate() { let p = d[s * 8]; b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
                if k >= 900 || ((b[2] - b[0] + 9.0) * (b[3] - b[1] + 9.0)) as f64 > self.mpm.nodes() as f64 { break; } r = r.max(t); }
            r.floor() };
        let reg: Vec<u32> = mem.iter().copied().filter(|&s| dist(s) <= rad && duct(d[s * 8 + 1][0] as usize)).map(|s| s as u32).collect();
        if reg.len() < 12 { return Err(format!("덩어리 {g} 둘레 입자 {}개 (12 미만)", reg.len())); }
        // 판이 받아 낼 수 있는 일 = 항복 응력 × 부피 × 변형률 PLATE_EPS (기본 10, 예전 2. 재질 찢어짐(MPM_FAIL)을 넣은 뒤로는 텅스텐 1500·1700 55°(받을 일의 4.6~4.9배)가 판이 안으로 휘며 꽃잎처럼 찢긴다. 전차 3칸판 포탄 800(6.1배)은 판 자리가 차체를 밀어 전차가 뒤집혀 아직 구멍 모델. 끄면(∞) 포탄 800·텅스텐 1500처럼 판이 받을 일의 8~17배인 탄이 판 자리를 닻 고리째 뜯어 날리고
        // 맞은 뒤 프레임이 +42% 느렸다(데스크탑). 납 350·강철막대 300·권총은 판 입자로)를 바꿀 입자 모두 더한 것. 탄 에너지가 이보다 크면 판이 뚫린다:
        // 그때 판 입자로 바꾸면 3칸 두께 판이 탄 앞에 천처럼 감겨 바꾼 영역 둘레(닻 고리)에서 통째로 뜯겨 탄과 같이 날아가 구멍이 탄보다 몇 배 크고
        // 그 원판이 뒤판까지 부쉈다 (납 350 m/s, 포탄 800 m/s). 뚫리는 탄은 판 휨을 끈 것처럼 구멍 모델로 둔다
        // 기본은 에너지 문턱 없음(1e9): 탄 길 판 두께 문턱(PLATE_TW)이 1700 55° 두꺼운 판을 막아 준 뒤로는 문턱 10이 전차 3칸판의 포탄 800·텅스텐·열화우라늄 1500만
        // 구멍 모델로 돌려 앞판이 곧은 구멍으로만 뚫렸다. 풀면 구멍 둘레가 안쪽으로 말리며 빛난다 (전차가 넘어지는 건 차체가 탄의 4.8배뿐이라 끔도 같음). PLATE_EPS=10이면 예전
        let eps = std::env::var("PLATE_EPS").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(1e9);
        let ycap = |ss: &mut dyn Iterator<Item = usize>| -> f64 { ss.map(|s| self.db.table_mass(d[s * 8 + 1][0] as usize) as f64 * 1e3 * (self.mpm.c as f64).powi(2) * self.mpm.ystr as f64 * 1e-6 * eps).sum() };
        let cap_reg = ycap(&mut reg.iter().map(|&s| s as usize));
        let cap_all = ycap(&mut mem.iter().copied());
        // 곧은 판(연성 금속만, 1024입자 이하, 판 둘레 창에 들어감, 절반 넘게 고정되지 않음)이면 통째로 바꾼다
        let npin = mem.iter().filter(|&&s| (d[s * 8 + 2][1] as i32) & F_PIN != 0).count();
        let whole = mem.len() <= 1024 && npin * 2 < mem.len() && mem.iter().all(|&s| duct(d[s * 8 + 1][0] as usize)) && {
            let (mut b, mut m) = ([f32::MAX, f32::MAX, f32::MIN, f32::MIN], [0.0f64; 5]);
            for &s in &mem { let p = d[s * 8]; b[0] = b[0].min(p[0]); b[1] = b[1].min(p[1]); b[2] = b[2].max(p[0]); b[3] = b[3].max(p[1]);
                let (x, y) = (p[0] as f64, p[1] as f64); m[0] += x; m[1] += y; m[2] += x * x; m[3] += y * y; m[4] += x * y; }
            let k = mem.len() as f64; let (mx, my) = (m[0] / k, m[1] / k); let (a, bb, c) = (m[2] / k - mx * mx, m[3] / k - my * my, m[4] / k - mx * my);
            let dt = ((a - bb) * (a - bb) / 4.0 + c * c).sqrt(); let (l1, l2) = ((a + bb) / 2.0 + dt, ((a + bb) / 2.0 - dt).max(0.0));
            let len = (12.0 * l1).sqrt().max(1.0);
            (12.0 * l2).sqrt() <= 2.0 * (k / len) + 2.0 && (((b[2] - b[0]) as f64 + 9.0) * ((b[3] - b[1]) as f64 + 9.0)) <= std::env::var("PLATE_WHOLE_NW").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(self.mpm.nodes() as f64) };   // 시험: 통째 판 크기 문턱(그래픽카드 공유 메모리로 정해져 데스크탑과 클라우드가 갈림)
        if whole && ke_j > cap_all { return Err(format!("탄 에너지 {ke_j:.0} J > 판이 받을 일 {cap_all:.0} J, 구멍 모델로 둠")); }
        if !whole && ke_j > cap_reg { return Err(format!("탄 에너지 {ke_j:.0} J > 맞을 자리가 받을 일 {cap_reg:.0} J, 구멍 모델로 둠")); }
        // 판이 받을 일의 2배(예전 문턱)를 넘는 센 탄은 탄 길로 본 판 두께가 탄 폭의 PLATE_TW배(기본 3) 이하일 때만 판 입자로: 얇은 판은 접시처럼 휘고 꽃잎으로
        // 찢기지만, 두꺼운 판은 구멍 둘레만 깎여 나간다. 이게 없으면 1700 m/s 55° 막대가 10칸 고정판(시선 17칸)을 두 동강 내 반쪽씩 30° 넘게 꺾었다
        let cap2 = (if whole { cap_all } else { cap_reg }) * 2.0 / eps;
        if ke_j > cap2 {
            let tk_los = { let mut k = 0.0f32; while k < 64.0 { let x = hp[0] + dir[0] * k; let y = hp[1] + dir[1] * k;
                match cell.get(&(x.floor() as i32, y.floor() as i32)) { Some(&s) if (d[s * 8 + 2][0] - g as f32).abs() < 0.5 => k += 0.5, _ => break } } k };
            let tw = std::env::var("PLATE_TW").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(3.0);
            let wd = (hi - lo + 1.0).max(1.0);
            if tk_los > tw * wd { return Err(format!("센 탄(받을 일의 {:.1}배)에 두꺼운 판(시선 {tk_los:.1}칸 > 탄 폭 {wd:.1}칸 × {tw}), 구멍 모델로 둠", ke_j / (cap2 / 2.0))); }
            // 시험 PLATE_PLUG_TD(기본 끔): 판 두께/탄 폭이 이 값을 넘으면 마개 뚫림(plugging) 영역으로 보고 구멍 모델로. 실제 판은 t/d가 약 0.3 넘으면
            // 꽃잎으로 말리지 않고 탄 지름만 한 마개가 밀려 나간다(구멍 ≈ 탄 지름). 포탄 800 → 6칸 판(t/d 0.46)이 U자로 말려 구멍이 탄의 2배 넘던 것
            if std::env::var("PLATE_DBG").is_ok() { eprintln!("판 휨 조준: 시선 두께 {tk_los:.1}칸, 탄 폭 {wd:.1}칸, 에너지 {ke_j:.0} J / 문턱 {cap2:.0} (빠른 길 마디 {})", self.mpm.nodes()); }
            let td = std::env::var("PLATE_PLUG_TD").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1e9);
            if tk_los > td * wd { return Err(format!("센 탄에 마개 뚫림 두께(시선 {tk_los:.1}칸 > 탄 폭 {wd:.1}칸 × {td}), 구멍 모델로 둠")); }
            if let Some(mt) = mid_td { if tk_los > mt * wd { let bc = 0.5 * (lo + hi); mid = Some([tk_los, wd, org[0] - dir[1] * bc, org[1] + dir[0] * bc]); } }
        }
        // 중간안은 센 탄(받을 일 2배 넘음)만이 아니라 판이 탄 폭에 비해 두꺼우면 늘 (PLATE_MID_ALL=0이면 센 탄만): 강철막대 300 → 전차 3칸판(두께/폭 1)은
        // 센 탄이 아니라 중간안이 안 걸려 깊이 받침이 막대를 잡아 앞판에서 300 → 96 m/s (끔 237, 마개 뚫림 어림 Recht-Ipson 약 240)
        if mid.is_none() && std::env::var("PLATE_MID_ALL").map(|v| v != "0").unwrap_or(true) { if let Some(mt) = mid_td {
            let tk_los = { let mut k = 0.0f32; while k < 64.0 { let x = hp[0] + dir[0] * k; let y = hp[1] + dir[1] * k;
                match cell.get(&(x.floor() as i32, y.floor() as i32)) { Some(&s) if (d[s * 8 + 2][0] - g as f32).abs() < 0.5 => k += 0.5, _ => break } } k };
            let wd = (hi - lo + 1.0).max(1.0);
            if tk_los > mt * wd { let bc = 0.5 * (lo + hi); mid = Some([tk_los, wd, org[0] - dir[1] * bc, org[1] + dir[0] * bc]); } } }
        Ok(PlatePlan { g, whole, hit: hp, rad, reg, mem, width: hi - lo + 1.0, mid })
    }
    /// TOUCH_SPLIT: 쏘는 탄 앞끝에서 진행 방향으로 3프레임(TOUCH_LOOK) 거리 안, 탄 폭 안에 남의 고체 입자가 있으면 true (지난 읽기 기준)
    fn launch_touch(&self, l: &Launch) -> bool {
        let d = &self.rb.data; let lim = self.rb.n.min(d.len() / 8); if lim == 0 { return false; }
        let vl = (l.vel[0] * l.vel[0] + l.vel[1] * l.vel[1]).sqrt(); if vl < 1e-4 { return false; }
        let dir = [l.vel[0] / vl, l.vel[1] / vl];
        let shot = |s: usize| { let p = d[s * 8]; let r = d[s * 8 + 2];
            if l.kind == 1 { (r[0] - l.group).abs() < 0.5 } else { p[0] >= l.rect[0] && p[0] <= l.rect[2] && p[1] >= l.rect[1] && p[1] <= l.rect[3] } };
        let (mut fr, mut lo, mut hi, mut any) = (f32::MIN, f32::MAX, f32::MIN, false);
        for s in 0..lim { if d[s * 8 + 1][0] < 0.5 || !shot(s) { continue; } let p = d[s * 8]; any = true;
            fr = fr.max(p[0] * dir[0] + p[1] * dir[1]); let b = -p[0] * dir[1] + p[1] * dir[0]; lo = lo.min(b); hi = hi.max(b); }
        if !any { return false; }
        let look = std::env::var("TOUCH_LOOK").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(3.0) * self.sub_steps.max(1) as f32 * vl + 2.0;
        (0..lim).any(|s| { if d[s * 8 + 1][0] < 0.5 || shot(s) || self.db.table_kind(d[s * 8 + 1][0] as usize) != 1 { return false; }
            let p = d[s * 8]; let a = p[0] * dir[0] + p[1] * dir[1] - fr; let b = -p[0] * dir[1] + p[1] * dir[0];
            a > -1.0 && a < look && b > lo - 1.0 && b < hi + 1.0 })
    }
    /// 실험 "무거운 표적": 탄 길에서 처음 만나는 고체 덩어리(쏘는 탄 제외)를 무겁게 표시한다. 덩어리 입자에 F_HEAVY가 붙어 갈라져도 무겁다
    /// SHATTER(시험, 기본 끔): 쏘는 단단한 탄(강도 ≥ 0.5 GPa)이 탄 축 앞 첫 표적에서 멈출지 포슬레 식으로 어림한다.
    /// 통째로 파고드는 깊이 P = (ρp·L/ρt)·ln(1 + ρt·V²/(2Rt)) 가 탄 축으로 본 표적 두께보다 작고, 맞는 압력 Rt + ½ρtV² 가 탄 강도의 SHATTER_K배(기본 3)를 넘으면
    /// 그 덩어리를 armor에 '부서질 탄'으로 알린다(armor.wgsl shat). 기준 영상에서 못 뚫은 철갑탄(85 mm·88 mm)이 부서지며 불꽃이 앞으로 튀는 것.
    /// 예전엔 강철탄 900 m/s → 강철 20칸이 통째로 박혀 빛나기만 했다. 통째 박힘 문턱 krig를 낮추면 뚫는 탄(포탄 800 30° → 8칸)까지 깎여 못 뚫어 쓸 수 없었다
    fn shatter_aim(&mut self, l: &Launch) {
        self.armor.k.shg = 0.0;
        if std::env::var("SHATTER").map(|v| v == "0").unwrap_or(true) || l.kind != 1 { return; }
        let lim = self.rb.n.min(self.rb.data.len() / 8); if lim == 0 { return; }
        let vl = (l.vel[0] * l.vel[0] + l.vel[1] * l.vel[1]).sqrt(); if vl < 1e-4 { return; }
        let dir = [l.vel[0] / vl, l.vel[1] / vl];
        let d = &self.rb.data; let tab = crate::armor::strength_table(&self.db);
        let (mut fr, mut bk, mut sm, mut sy, mut n, mut sb) = (f32::MIN, f32::MAX, 0.0f64, 0.0f64, 0usize, 0.0f64);
        let mut cell: std::collections::HashMap<(i32, i32), usize> = Default::default();
        for s in 0..lim { let q = d[s * 8 + 1]; if q[0] < 0.5 { continue; } let m = q[0] as usize; let p = d[s * 8]; let r = d[s * 8 + 2];
            if (r[0] - l.group).abs() < 0.5 { let a = p[0] * dir[0] + p[1] * dir[1]; fr = fr.max(a); bk = bk.min(a); let w = self.db.table_mass(m) as f64; sm += w; sy += w * tab.get(m).map(|t| t[0]).unwrap_or(0.0) as f64; n += 1; sb += (-p[0] * dir[1] + p[1] * dir[0]) as f64; }
            else if self.db.table_kind(m) == 1 && (r[1] as i32) & 32 == 0 { cell.insert((p[0].floor() as i32, p[1].floor() as i32), s); } }
        if n == 0 { return; }
        let (rho_p, yp) = ((sm / n as f64) as f32, (sy / sm.max(1e-9)) as f32);
        if yp < 0.5 { return; }   // 무른 탄(납·구리)은 MUSH·SPLAT 몫
        let bc = (sb / n as f64) as f32; let len = fr - bk + 1.0;
        // 탄 축: 앞끝에서 앞으로 0.5칸씩. 첫 고체에서 재질, 이어진 고체(1칸 빈틈까지) 두께
        let at = |t: f32| { let x = dir[0] * (fr + t) - dir[1] * bc; let y = dir[1] * (fr + t) + dir[0] * bc; cell.get(&(x.floor() as i32, y.floor() as i32)).copied() };
        let mut t = 0.0f32; let mut first = None; while t < 400.0 { if let Some(s) = at(t) { first = Some((s, t)); break; } t += 0.5; }
        let Some((s0, t0)) = first else { return };
        let mt = d[s0 * 8 + 1][0] as usize; let (rt, rho_t) = (tab.get(mt).map(|x| x[1]).unwrap_or(1.0), self.db.table_mass(mt).max(0.05));
        let mut tk = 0.0f32; let mut gap = 0.0f32; let mut k = t0; while k < t0 + 400.0 { if at(k).is_some() { tk += 0.5 + gap; gap = 0.0; } else { gap += 0.5; if gap > 1.0 { break; } } k += 0.5; }
        let v = cells_to_ms(vl, self.db.sub) / 1000.0;
        let pen = rho_p * len / rho_t * (1.0 + rho_t * v * v / (2.0 * rt.max(1e-3))).ln();
        let sig = rt + 0.5 * rho_t * v * v; let kk = std::env::var("SHATTER_K").ok().and_then(|x| x.parse::<f32>().ok()).unwrap_or(3.0);
        let go = pen < tk && sig > kk * yp;
        eprintln!("부서짐 어림: {} {:.0} m/s → {} 두께 {tk:.1}칸, 통째 파고듦 {pen:.1}칸, 압력/탄 강도 {:.1} → {}", n, v * 1000.0, self.db.mats[mt].name, sig / yp, if go { "부서짐" } else { "그대로" });
        if go { self.armor.k.shg = l.group; }
    }
    fn heavy_aim(&mut self, l: &Launch) {
        let Some(h) = self.heavy.as_mut() else { return; };
        let d = &self.rb.data; let lim = self.rb.n.min(d.len() / 8); if lim == 0 { return; }
        let vl = (l.vel[0] * l.vel[0] + l.vel[1] * l.vel[1]).sqrt(); if vl < 1e-4 { return; }
        let dir = [l.vel[0] / vl, l.vel[1] / vl];
        let shot = |s: usize| { let p = d[s * 8]; let r = d[s * 8 + 2];
            if l.kind == 1 { (r[0] - l.group).abs() < 0.5 } else { p[0] >= l.rect[0] && p[0] <= l.rect[2] && p[1] >= l.rect[1] && p[1] <= l.rect[3] } };
        let (mut fr, mut lo, mut hi, mut org, mut any) = (f32::MIN, f32::MAX, f32::MIN, [0.0f32; 2], false);
        for s in 0..lim { if d[s * 8 + 1][0] < 0.5 || !shot(s) { continue; } let p = d[s * 8]; any = true;
            let a = p[0] * dir[0] + p[1] * dir[1]; let b = -p[0] * dir[1] + p[1] * dir[0]; if a > fr { fr = a; org = [p[0], p[1]]; } lo = lo.min(b); hi = hi.max(b); }
        if !any { return; }
        let ob = -org[0] * dir[1] + org[1] * dir[0];
        let mut cell: std::collections::HashMap<(i32, i32), f32> = Default::default();
        for s in 0..lim { let r = d[s * 8 + 2]; if d[s * 8 + 1][0] < 0.5 || r[0] < 0.5 || shot(s) || self.db.table_kind(d[s * 8 + 1][0] as usize) != 1 { continue; }
            let p = d[s * 8]; cell.insert((p[0].floor() as i32, p[1].floor() as i32), r[0]); }
        let mut t = 0.0f32;
        while t < 2000.0 { let mut bb = lo - ob; while bb <= hi - ob + 0.01 {
                let x = org[0] + dir[0] * t - dir[1] * bb; let y = org[1] + dir[1] * t + dir[0] * bb;
                if let Some(&g) = cell.get(&(x.floor() as i32, y.floor() as i32)) { h.hg = g.round(); h.active = true;
                    // 배수 = 깊이 비 (HEAVY_AUTO=0이면 늘 HEAVY_K, 기본 100). 2D 한 장은 모든 물체가 1칸 깊이라 실제 무게 비에서 (표적 깊이 / 탄 깊이)배가 빠져 있다.
                    // 탄 깊이 = 탄 지름(탄 길에 수직인 폭), 표적 깊이 = 표적의 가장 긴 쪽(전차·상자처럼 앞뒤로도 그만큼 있다고 봄). 2026-12-15 사용자 결정: 전차는 무겁게
                    if std::env::var("HEAVY_AUTO").map(|v| v != "0").unwrap_or(true) && std::env::var("HEAVY_K").is_err() { let (mut b0, mut b1) = ([f32::MAX; 2], [f32::MIN; 2]);
                        for s in 0..lim { let r = d[s * 8 + 2]; if d[s * 8 + 1][0] < 0.5 || (r[0] - g).abs() > 0.5 { continue; } let p = d[s * 8]; for k in 0..2 { b0[k] = b0[k].min(p[k]); b1[k] = b1[k].max(p[k]); } }
                        let dt = (b1[0] - b0[0]).max(b1[1] - b0[1]) + 1.0; let ds = (hi - lo + 1.0).max(1.0); h.kt = (dt / ds).clamp(1.0, 1000.0);
                        eprintln!("무거운 표적 깊이 비: 표적 깊이 {dt:.0}칸 / 탄 깊이 {ds:.0}칸"); }
                    eprintln!("무거운 표적: 덩어리 {} ×{:.1}", h.hg, h.kt); return; }
                bb += 1.0; } t += 0.5; }
    }
    /// 쏘는 탄의 길을 따라가며 처음 만나는 연성 금속 덩어리를 찾는다 (지난 읽기 기준). 그 덩어리가 곧은 판이면 통째로,
    /// 아니면(전차 차체처럼 꺾이고 이어진 구조, 통째로 고정한 판) 맞을 자리 둘레 반지름 PLATE_R칸만 새 덩어리로 떼어 판 계산으로 바꾸고,
    /// 그 바깥 고리 3칸의 강체 입자를 닻으로 붙잡는다: 맞은 자리만 휘고 찢어지며 나머지 구조는 모양 그대로다
    fn plate_aim(&mut self, l: &Launch) {
        if l.kind == 1 { self.aimed.insert(l.group.round() as i64); }
        let lim = self.rb.n; if lim == 0 { return; }
        let vl = (l.vel[0] * l.vel[0] + l.vel[1] * l.vel[1]).sqrt(); if vl < 1e-4 { return; }
        let dir = [l.vel[0] / vl, l.vel[1] / vl];
        let d = &self.rb.data;
        let shot = |s: usize| { let p = d[s * 8]; let r = d[s * 8 + 2];
            if l.kind == 1 { (r[0] - l.group).abs() < 0.5 } else { p[0] >= l.rect[0] && p[0] <= l.rect[2] && p[1] >= l.rect[1] && p[1] <= l.rect[3] } };
        // 탄 입자: 앞끝과 옆 폭
        let (mut fr, mut lo, mut hi, mut any) = (f32::MIN, f32::MAX, f32::MIN, false); let mut org = [0.0f32; 2];
        for s in 0..lim { if d[s * 8 + 1][0] < 0.5 || !shot(s) { continue; } let p = d[s * 8]; any = true;
            let a = p[0] * dir[0] + p[1] * dir[1]; let b = -p[0] * dir[1] + p[1] * dir[0]; if a > fr { fr = a; org = [p[0], p[1]]; } lo = lo.min(b); hi = hi.max(b); }
        if !any { return; }
        // 탄 운동 에너지(J, 입자 하나 1 cm³ 약속): 판이 소성 흐름으로 받아 낼 수 있는 것보다 크면 판 입자로 바꾸지 않는다 (plate_plan)
        let ke_j: f64 = (0..lim).filter(|&s| d[s * 8 + 1][0] > 0.5 && shot(s)).map(|s| 0.5 * self.db.table_mass(d[s * 8 + 1][0] as usize) as f64 * 1e-3).sum::<f64>() * (cells_to_ms(vl, self.db.sub) as f64).powi(2);
        // 탄 재질 항복(질량 가중 평균, 중간안 마개 닻을 가를 때)
        let proj_y = { let (mut sy, mut sm) = (0.0f64, 0.0f64); for s in 0..lim { if d[s * 8 + 1][0] > 0.5 && shot(s) { let m = d[s * 8 + 1][0] as usize; let w = self.db.table_mass(m) as f64; sm += w; sy += w * self.db.table[m * self.db.mtw * 4 + 4] as f64; } } (sy / sm.max(1e-9)) as f32 };
        let ob = -org[0] * dir[1] + org[1] * dir[0];
        let plan = match self.plate_plan(org, dir, lo - ob, hi - ob, ke_j, &shot) { Ok(p) => p, Err(why) => {
            if let Some(r) = why.strip_prefix("중간:") { let v: Vec<f32> = r.split(':').filter_map(|x| x.parse().ok()).collect();
                if v.len() == 5 { let g = v[0] as i64; if let Some(mem) = self.lsm_done.get(&g).cloned() {
                    let t = self.plate_thick(&mem); self.mpm.set_support(t, 4.0 * t);
                    let f = Self::mid_grade([v[3], v[4]], dir, v[1], v[2], self.lip_w());
                    let d = &self.rb.data; self.mpm.regrade(&self.queue, g as u32, &|s| f([d[s as usize * 8][0], d[s as usize * 8][1]]));
                    eprintln!("판 휨: 두꺼운 판(시선 {:.1}칸 / 탄 폭 {:.1}칸) 중간안, 덩어리 {g} 구멍 둘레 받침 키움", v[1], v[2]);
                    self.mid_plug(g, [v[3], v[4]], dir, v[2], v[1], ke_j, proj_y, "미리 바뀐 판"); } } return; }
            if let Some(gs) = why.strip_prefix("마개:") { if let Ok(g) = gs.parse::<i64>() { self.mpm.remove(&self.queue, Some(g as u32)); self.lsm_done.remove(&g); self.joint_never.insert(g);
                eprintln!("판 휨: 마개 뚫림 두께라 판 입자 덩어리 {g}를 강체로 되돌려 구멍 모델로"); } return; }
            if std::env::var("PLATE_DBG").is_ok() || why.starts_with("탄 에너지") { eprintln!("판 휨 조준: {why}"); } return; } };
        let (g, whole, hp, rad, mut reg, mem) = (plan.g, plan.whole, plan.hit, plan.rad, plan.reg, plan.mem);
        self.struck.insert(g);
        if crater_deg() > 0.0 { let d = &self.rb.data; let lim = self.rb.n.min(d.len() / 8); let (mut cx, mut cy, mut n) = (0.0f32, 0.0f32, 0.0f32);
            for s in 0..lim { let p = d[s * 8]; let shot = if l.kind == 1 { (d[s * 8 + 2][0] - l.group).abs() < 0.5 } else { p[0] >= l.rect[0] && p[0] <= l.rect[2] && p[1] >= l.rect[1] && p[1] <= l.rect[3] };
                if shot && d[s * 8 + 1][0] > 0.5 { cx += p[0]; cy += p[1]; n += 1.0; } }
            if n > 0.0 { self.crater_ax.insert(g, (dir, [cx / n, cy / n], 0.5 * plan.width + 1.5)); }
            // 3단계: 중간안 마개가 없는 판(얇은 판 통째·큰 구조 둘레 판)도 탄 축 둘레(탄 폭 반 + 1.5칸) 첫 판 두께 입자를 마개처럼 적어 두고,
            // 판 뒷면을 지나 빠르게 나가면 낱개로 풀고 바깥으로 돌린다 (판 입자로 남은 것은 판 계산이 맡아 건너뜀). 전차 3칸판 포탄 800은
            // 구멍 재료 ~60입자가 탄 머리에 붙어 탄 속도 그대로 옆 속도 0으로 실려 가 차체 안에 파편이 안 보였다. CRATER_WHOLE=0이면 끔
            if n > 0.0 && plan.mid.is_none() && std::env::var("CRATER_WHOLE").map(|v| v != "0").unwrap_or(true) {
                let c = [cx / n, cy / n]; let nn = [-dir[1], dir[0]]; let r = 0.5 * plan.width + 1.5; let gf = g as f32;
                let mut band: Vec<(f32, u32)> = (0..lim).filter(|&s| d[s * 8 + 1][0] > 0.5 && (d[s * 8 + 2][0] - gf).abs() < 0.5).filter_map(|s| { let p = d[s * 8]; let (ex, ey) = (p[0] - c[0], p[1] - c[1]);
                    let a = ex * dir[0] + ey * dir[1]; if a > 0.0 && (ex * nn[0] + ey * nn[1]).abs() <= r { Some((a, s as u32)) } else { None } }).collect();
                band.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap());
                let mut ps: Vec<u32> = Vec::new(); let mut last = f32::MIN;
                for (a, s) in band { if last > f32::MIN && a - last > 1.5 { break; } ps.push(s); last = a; }
                if std::env::var("PLATE_DBG").is_ok() { eprintln!("분화구: 마개 없는 판 구멍 자리 {}입자 적음 (반지름 {r:.1}칸)", ps.len()); }
                self.crater_add(ps, dir, r);
            } }
        // PLATE_MOVE_MS(기본 30 m/s, 0이면 예전): 이미 빠르게 움직이는 표적 덩어리(맞고 밀려 가는 차체 등)는 판 입자로 바꾸지 않는다.
        // 판 계산의 닻은 바꾼 순간 자리에 멈춘 고정점이라, 120 m/s로 밀려 가던 그린 전차(덩어리 11)에 날아간 제 조각이 맞아 둘째 영역을 바꾸면
        // 닻과 판이 서로 다른 속도로 찢겨 다음 프레임에 열·운동 에너지가 처음 KE의 2.5~9배로 터졌다 (큰 포탄 800 → 그린 전차 앞벽 4칸, 4번 중 2번)
        { let thr = std::env::var("PLATE_MOVE_MS").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(30.0);
          if thr > 0.0 && !mem.is_empty() { let d = &self.rb.data; let (mut vx, mut vy) = (0.0f32, 0.0f32); for &s in &mem { vx += d[s * 8][2]; vy += d[s * 8][3]; }
            let n = mem.len() as f32; let sp = cells_to_ms((vx * vx + vy * vy).sqrt() / n, self.db.sub);
            if sp > thr { eprintln!("판 휨: 덩어리 {g}가 {sp:.0} m/s로 움직이는 중이라 판 입자로 안 바꿈 (PLATE_MOVE_MS {thr})"); return; } } }
        let midf = plan.mid.map(|m| Self::mid_grade([m[2], m[3]], dir, m[0], m[1], self.lip_w()));   // 탄 폭 가운데 줄 기준 (hp는 탄 옆 끝일 수 있음)
        if plan.mid.is_some() { eprintln!("판 휨: 두꺼운 판(시선 {:.1}칸 / 탄 폭 {:.1}칸) 중간안", plan.mid.unwrap()[0], plan.mid.unwrap()[1]); }
        // 시험: PLATE_PLAN_OUT=파일 → 화면 미리보기와 같은 칸 목록(세계 칸 좌표, 종류 r=바꿀 자리·a=닻·w=통째로)을 적는다
        if let Ok(f) = std::env::var("PLATE_PLAN_OUT") { let d = &self.rb.data; let mut o = format!("{} {} {}\n", self.w, self.h, if whole { "whole" } else { "region" });
            let dd = |s: usize| ((d[s * 8][0] - hp[0]).powi(2) + (d[s * 8][1] - hp[1]).powi(2)).sqrt();
            if whole { for &s in &mem { o += &format!("w {} {}\n", d[s * 8][0], d[s * 8][1]); } }
            else { for &s in &reg { o += &format!("r {} {}\n", d[s as usize * 8][0], d[s as usize * 8][1]); } for &s in &mem { let r = dd(s); if r > rad && r <= rad + 3.0 { o += &format!("a {} {}\n", d[s * 8][0], d[s * 8][1]); } } }
            let _ = std::fs::write(f, o); }
        let d = &self.rb.data;
        let dist = |s: usize| { let p = d[s * 8]; ((p[0] - hp[0]).powi(2) + (p[1] - hp[1]).powi(2)).sqrt() };
        let dw = plan.width;
        // 깊이 방향 받침: 눌린 자리 크기 ℓ = 탄 폭의 반 + 판 두께 (탄 폭만큼만 누르는 실제 둥근 탄)
        let tk = self.plate_thick(&reg);
        self.mpm.set_support(tk, (0.5 * dw + tk).max(2.0 * tk)); self.sup_l = 1.0;
        if whole { if self.lsm_convert(g, lim) { eprintln!("판 휨: 쏘는 길의 판 덩어리 {g}({}입자)를 통째로 판 입자로", mem.len());
            if let Some(f) = &midf { let d = &self.rb.data; self.mpm.regrade(&self.queue, g as u32, &|s| f([d[s as usize * 8][0], d[s as usize * 8][1]])); }
            if let Some(m) = plan.mid { self.mid_plug(g, [m[2], m[3]], dir, m[1], m[0], ke_j, proj_y, "통째"); } } return; }
        // 중간안 마개(PLATE_MID_PLUG): 큰 구조의 맞을 자리에선 마개를 판 입자로 바꾸지 않고 원래 강체 구조에 남긴다 (끔처럼 구멍 모델)
        let mut plug: Vec<(u32, bool)> = Vec::new();
        if let Some(m) = plan.mid { if self.mid_plug_on() {
            let r0 = Self::mid_r0(m[1]);
            let lat = |s: u32| (-(d[s as usize * 8][0] - m[2]) * dir[1] + (d[s as usize * 8][1] - m[3]) * dir[0]).abs();
            // 판보다 무른 탄(납, 탄 항복 < 판 항복 × PLATE_MID_SOFT 0.5)이면 통째 경로(mid_plug)처럼 둘레 PLATE_MID_PIN(2.5)칸 닻: 없으면 실시간 납 350이
            // 전차 3칸 앞판 마개를 통째로 밀어내고 뒤판까지 갔다(끔은 앞판에서 멈춤). 단단한 탄은 예전처럼 닻 없음. PLATE_MID_PIN_R이 먼저
            let pys: Vec<f32> = reg.iter().filter(|&&s| lat(s) <= r0).map(|&s| { let mm = d[s as usize * 8 + 1][0] as usize; self.db.table[mm * self.db.mtw * 4 + 4] }).collect();
            let plate_y = pys.iter().sum::<f32>() / pys.len().max(1) as f32;
            // 닻(F_PIN)은 세상에 붙은 점이라, 어디에도 고정되지 않은 덩어리(바닥에 놓인 상자·떠 있는 차체)에 걸면 탄 운동량이 세상으로 사라진다(핀 없는 상자 운동량 12095 → 0)
            let pinned_g = mem.iter().any(|&s| (d[s * 8 + 2][1] as i32) & F_PIN != 0);
            let soft = pinned_g && proj_y < plate_y * std::env::var("PLATE_MID_SOFT").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.5);
            let pw = std::env::var("PLATE_MID_PIN_R").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(if soft { std::env::var("PLATE_MID_PIN").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(2.5) } else { 0.0 });
            // 마개는 원래 덩어리에서 떼어 새 강체 덩어리로 (통째 판의 mid_plug와 같게). 예전엔 원래 덩어리에 남겨, 둘레가 판 입자로 빠진 뒤에도
            // 마개가 멀리 양끝 핀과 한 강체로 이어져 있었다: 포탄 800 30° → 양끝고정 8칸이 데스크탑에서 막히고 클라우드도 슬로 0.05에서 32%(끔 64%)
            // 큰 구조의 마개엔 닻을 안 둔다(PLATE_MID_PIN_R, 기본 0): 둘레 닻 2.5칸이면 30° 8칸에서 0.01·0.02·0.05가 18·21·33%로 막힐 듯했고, 닻 없이 58·59%(끔 64%)
            if std::env::var("PLATE_MID_STAY").is_err() { for &s in reg.iter() { let b = lat(s); if b <= r0 { plug.push((s, b > r0 - pw)); } } }
            reg.retain(|&s| lat(s) > r0); } }
        reg.truncate(900);
        let anc: Vec<u32> = mem.iter().copied().filter(|&s| { let r = dist(s); r > rad && r <= rad + 3.0 }).map(|s| s as u32).collect();
        // 닻 고리 쪽 굳기 기울기: 맞을 자리 둘레 반지름 rad의 바깥 PLATE_RING_B(기본 rad의 0.5)칸에서 깊이 받침을 1 → 1+PLATE_RING_G배로 서서히 (smoothstep).
        // 고리(딱딱한 닻)와 무른 판 사이가 갑자기 바뀌어 휜 자리 끝이 고리에서 꺾여 보였다. PLATE_RING_G=0이면 예전
        let rg = std::env::var("PLATE_RING_G").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
        let rbw = std::env::var("PLATE_RING_B").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.5 * rad).max(1.0);
        let mut grade: Vec<f32> = if rg > 0.0 { reg.iter().map(|&s| { let t = ((dist(s as usize) - (rad - rbw)) / rbw).clamp(0.0, 1.0); 1.0 + rg * t * t * (3.0 - 2.0 * t) }).collect() } else { Vec::new() };
        if let Some(f) = &midf { if grade.is_empty() { grade = vec![1.0; reg.len()]; } for (j, &s) in reg.iter().enumerate() { let p = d[s as usize * 8]; grade[j] *= f([p[0], p[1]]); } }
        let free = mem.iter().all(|&s| (d[s * 8 + 2][1] as i32) & F_PIN == 0);
        self.group_seq += 1.0; let ng = self.group_seq;
        let mut rel = vec![[0.0f32; 4]; lim];
        for &s in &reg { rel[s as usize] = [g as f32, ng, 0.0, 0.0]; }
        if !plug.is_empty() { self.group_seq += 1.0; let pg = self.group_seq; self.joint_never.insert(pg as i64); self.struck.insert(pg as i64); self.struck.insert(g);
            for &(s, pin) in &plug { rel[s as usize] = [g as f32, pg, if pin { F_PIN as f32 } else { 0.0 }, plug_light()]; }
            if crater_deg() > 0.0 { if let Some(m) = plan.mid { let ps: Vec<u32> = plug.iter().filter(|p| !p.1).map(|p| p.0).collect(); self.crater_add(ps, dir, Self::mid_r0(m[1])); } }
            eprintln!("판 휨: 중간안 마개 {}입자(닻 {})를 강체 덩어리 {pg}로 (큰 구조 경로)", plug.len(), plug.iter().filter(|p| p.1).count()); }
        let was = self.relab_on;
        self.relab_put(&rel);
        // 판 입자 자리 덩어리 번호만 바꾸는 relab은 회로·세계·기체·폭발 패스가 필요 없다: 이것 때문에 "발사만" 판정이 깨져 쪼갠 세부 단계마다 모든 패스가 돌았다
        // (켬일 때 맞은 첫 프레임 기록 시간 55→120 ms, 클라우드). PLATE_RELAB_ALL=1이면 예전
        if !was && std::env::var("PLATE_RELAB_ALL").is_err() { self.relab_quiet = true; }
        self.sup_l = 0.0;
        if !self.mpm.add_graded(&self.queue, &reg, ng as u32 | 0x4000_0000, &grade) { eprintln!("판 휨: 판 입자 자리가 없음"); return; }
        // 떼어 낸 덩어리가 어디에도 고정되지 않았으면(바닥에 놓인 상자·떠 있는 차체) 닻 하중을 켠다: 안 켜면 판이 받은 운동량이 고정 마디로 사라져
        // 핀 없는 강철 상자에 납 350을 쏘면 운동량 96%가 없어졌다. 고정된 덩어리는 핀이 받으니 끈다(켜면 45° 양끝 고정 판에서 열 폭주)
        self.mpm.add_anchors(&self.queue, &anc, ng as u32 | if free { 0x1000_0000 } else { 0 });
        self.lsm_done.insert(ng as i64, reg.clone()); self.plate_parent.insert(ng as i64, g);
        eprintln!("판 휨: 덩어리 {g}의 맞을 자리 둘레 {}입자(닻 {})를 판 입자로", reg.len(), anc.len());
        self.mpm_part.insert(g); self.struck.insert(g); self.struck.insert(ng as i64);
    }
    /// 시험 PLATE_MID(두께/탄 폭 문턱): 두꺼운 판의 중간안. 실제 두꺼운 판은 판 전체가 U자로 말리지 않고 탄 크기 마개가 밀려 나가며
    /// 구멍 둘레만 조금 부풀고 찢긴다 (깊이 쪽 재료가 둘레를 붙듦). 탄 길에서 옆 거리 b가 마개 반지름 r0 = 탄 폭의 반 × PLATE_MID_R(기본 1.0)
    /// 안이면 받침 그대로, 그 바깥 PLATE_MID_B(기본 시선 두께의 반)칸에 걸쳐 1 → F배로 (smoothstep). F = 1 + PLATE_MID_G(기본 10) × (두께/탄 폭) / 문턱
    fn mid_grade(hp: [f32; 2], dir: [f32; 2], tk: f32, wd: f32, lw: f32) -> impl Fn([f32; 2]) -> f32 {
        let env = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<f32>().ok());
        let td = env("PLATE_MID").filter(|&v| v > 0.0).unwrap_or(0.3).max(1e-3);
        let r0 = Self::mid_r0(wd);
        let bw = env("PLATE_MID_B").unwrap_or(0.5 * tk).max(1.0);
        let fin = env("PLATE_MID_IN").unwrap_or(1.0).max(0.0);   // 마개 안쪽 받침 배수 (0이면 마개가 깊이 받침 없이 밀려 나감)
        let ff = 1.0 + env("PLATE_MID_G").unwrap_or(10.0) * (tk / wd) / td;
        // 구멍 둘레 입술 lw(칸, lip_w: PLATE_LIP가 먼저, 없으면 게임 설정 plate_lip이면 6, 0=끔). 마개 바깥 w칸은 깊이 받침을 0에서 1로 서서히 (smoothstep), 굳힌 고리는 그 바깥부터.
        // 실제 판에서 구멍 가장자리는 깊이 방향으로도 끊긴 자유 끝이라 받쳐 줄 재료가 없다. 받침이 끝까지 있으면 구멍이 탄 크기로 깔끔히 뚫리기만 하고
        // 기준 영상의 뒤로 말린 입술(플랩)이 안 생겼다 (PLATE_KF=0이면 생김)
        move |p: [f32; 2]| { let b = (-(p[0] - hp[0]) * dir[1] + (p[1] - hp[1]) * dir[0]).abs();
            let t = ((b - r0 - lw) / bw).clamp(0.0, 1.0); let t = t * t * (3.0 - 2.0 * t);
            let lip = if lw > 0.0 { let u = ((b - r0) / lw).clamp(0.0, 1.0); u * u * (3.0 - 2.0 * u) } else { 1.0 };
            (fin + (ff - fin) * t) * lip }
    }
    /// 시험 PLATE_MID_PLUG=1 (PLATE_MID와 같이): 중간안에서 탄 길의 마개(탄 폭 가운데 줄에서 옆 거리 r0 안, 마개 반지름은 mid_grade와 같음)를
    /// 판 입자에서 빼 새 강체 덩어리로 두고, 둘레 PLATE_MID_PIN(기본 2.5)칸 입자를 힘 한계 있는 닻(F_PIN)으로 묶는다.
    /// 판 입자 마개는 강체 탄에 밀려도 탄 운동량을 거의 못 받아(접촉 몫이 작음) 잔여 속도가 켬과 같았다(포탄 800 → 6칸 79%, 끔 49%).
    /// 강체 마개는 끔처럼 구멍 모델로 깎이고, 닻이 전단 강도를 넘으면 한 덩어리로 밀려 나가 탄 운동량을 가져간다
    fn mid_plug(&mut self, g: i64, c: [f32; 2], dir: [f32; 2], wd: f32, tk: f32, ke_j: f64, proj_y: f32, how: &str) {
        if !self.mid_plug_on() { return; }
        let env = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<f32>().ok());
        // 둘레 닻(납 350 → 3칸이 막히게)을 언제 걸지. 처음엔 탄 에너지 / 마개 전단 일이 PLATE_MID_KE배 아래일 때만으로 봤다:
        // 닻 46개가 포탄 800 30° → 양끝고정 8칸을 막았다(데스크탑, 통째 경로. 슬로 0.02 9%, 0.05 28%, 끔 64%). 전단 일 ≈ τ(PLATE_MID_TAU 500 MPa) × 옆면 2×두께×1칸 × 밀린 거리 두께/2
        let cm = CELL_M as f64; let tkm = tk as f64 * cm;
        let wsh = env("PLATE_MID_TAU").unwrap_or(5e8) as f64 * 2.0 * tkm * cm * tkm * 0.5;
        let kr = ke_j / wsh.max(1.0);
        // 하지만 탄 에너지 비는 납 350 → 3칸(16)과 포탄 800 30° → 8칸(17)이 같아 못 가른다. 가르는 건 탄의 무름: 판보다 무른 탄(납)은 뭉개지며 하중을 넓게 퍼뜨려
        // 둘레가 같이 버티고(닻), 판만큼 단단한 탄(강철 포탄·텅스텐)은 마개만 깔끔히 밀어낸다. 탄 항복 < 판 항복 × PLATE_MID_SOFT(0.5)면 닻. PLATE_MID_KE를 주면 예전 에너지 비 기준
        let r0 = Self::mid_r0(wd);
        let d = &self.rb.data; let lim = self.rb.n.min(d.len() / 8);
        let lat = |s: usize| (-(d[s * 8][0] - c[0]) * dir[1] + (d[s * 8][1] - c[1]) * dir[0]).abs();
        let ks: Vec<usize> = self.mpm.items.iter().enumerate().filter(|(_, it)| it.1 & 0x8000_0000 == 0 && (it.1 & 0x0fff_ffff) as i64 == g && (it.0 as usize) < lim && lat(it.0 as usize) <= r0).map(|(k, _)| k).collect();
        if ks.is_empty() { return; }
        let plate_y = ks.iter().map(|&k| { let m = d[self.mpm.items[k].0 as usize * 8 + 1][0] as usize; self.db.table[m * self.db.mtw * 4 + 4] }).sum::<f32>() / ks.len() as f32;
        // 어디에도 고정되지 않은 판(덩어리에 F_PIN이 하나도 없음)엔 닻을 걸지 않는다: 닻은 세상에 붙은 점이라 탄 운동량이 세상으로 사라진다
        let pinned_g = (0..lim).any(|s| (d[s * 8 + 2][0] - g as f32).abs() < 0.25 && d[s * 8 + 1][0] > 0.5 && (d[s * 8 + 2][1] as i32) & F_PIN != 0);
        let anc_on = pinned_g && match env("PLATE_MID_KE") { Some(k) => kr < k as f64, None => proj_y < plate_y * env("PLATE_MID_SOFT").unwrap_or(0.5) };
        let pw = if anc_on { env("PLATE_MID_PIN").unwrap_or(2.5) } else { 0.0 };
        self.group_seq += 1.0; let ng = self.group_seq; self.struck.insert(ng as i64); self.struck.insert(g);
        let mut rel = vec![[0.0f32; 4]; lim]; let mut npin = 0;
        for &k in &ks { let s = self.mpm.items[k].0 as usize; let pin = lat(s) > r0 - pw; if pin { npin += 1; } rel[s] = [g as f32, ng, if pin { F_PIN as f32 } else { 0.0 }, plug_light()]; }
        self.mpm.detach(&self.queue, &ks);
        let was = self.relab_on; self.relab_put(&rel); if !was && std::env::var("PLATE_RELAB_ALL").is_err() { self.relab_quiet = true; }
        self.joint_never.insert(ng as i64);
        if crater_deg() > 0.0 { let ps: Vec<u32> = (0..rel.len()).filter(|&s| rel[s][1] == ng && rel[s][2] == 0.0).map(|s| s as u32).collect(); self.crater_add(ps, dir, r0); }
        eprintln!("판 휨: 중간안 마개 {}입자(닻 {npin})를 강체 덩어리 {ng}로 ({how} 경로, 탄 에너지 / 마개 전단 일 {kr:.1}, 탄 항복 / 판 항복 {:.2})", ks.len(), proj_y / plate_y.max(1e-9));
    }
    /// 구멍 둘레 입술 폭(칸): 환경 변수 PLATE_LIP가 먼저(0이면 끔), 없으면 게임 안 설정(plate_lip, 판 휨 켜면 기본 켬)이면 6칸
    fn lip_w(&self) -> f32 { std::env::var("PLATE_LIP").ok().and_then(|v| v.parse::<f32>().ok()).map(|v| v.max(0.0)).unwrap_or(if self.plate_lip { 6.0 } else { 0.0 }) }
    /// 두꺼운 판 중간안 문턱(두께/탄 폭): 환경 변수 PLATE_MID(0이면 끔)가 먼저, 없으면 게임 안 실험 설정(plate_mid)이면 0.3
    fn mid_td(&self) -> Option<f32> {
        match std::env::var("PLATE_MID").ok().and_then(|v| v.parse::<f32>().ok()) { Some(v) if v > 0.0 => Some(v), Some(_) => None, None => if self.plate_mid { Some(0.3) } else { None } }
    }
    /// 중간안 마개(강체 마개 + 둘레 닻): PLATE_MID_PLUG가 먼저(0이면 끔), 없으면 중간안이 켜져 있으면 켬
    fn mid_plug_on(&self) -> bool {
        match std::env::var("PLATE_MID_PLUG") { Ok(v) => v != "0", Err(_) => self.plate_mid && std::env::var("PLATE_MID").is_err() }
    }
    /// 중간안 마개 반지름(탄 길 가운데 줄에서 옆 거리, 칸) = 탄 폭의 반 × PLATE_MID_R(1.0) + PLATE_MID_M(1.5칸).
    /// 덤 1.5칸이 없으면 탄 옆 끝 줄이 굳힌 둘레 판 입자에 걸려 쓸리며 재생 속도마다 결과가 갈렸다: 강철막대 300 → 전차 3칸판이 슬로(0.05)는 뒤판까지
    /// 관통 123 m/s, 0.1은 뒤판에 거의 멈춤, 실시간은 뒤판에 박힘. 덤 1.5칸이면 0.1·0.5·실시간 모두 앞판 뒤 약 234, 뒤판 뒤 120~137 m/s
    fn mid_r0(wd: f32) -> f32 {
        let env = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<f32>().ok());
        0.5 * wd * env("PLATE_MID_R").unwrap_or(1.0) + env("PLATE_MID_M").unwrap_or(1.5)
    }
    /// 입자 묶음의 판 두께 어림 (칸): 주축 분석의 짧은 쪽 폭과 입자 수 ÷ 긴 쪽 길이 중 작은 것
    fn plate_thick(&self, mem: &[u32]) -> f32 {
        let d = &self.rb.data; let mut m = [0.0f64; 5]; let k = mem.len().max(1) as f64;
        for &s in mem { let p = d[s as usize * 8]; let (x, y) = (p[0] as f64, p[1] as f64); m[0] += x; m[1] += y; m[2] += x * x; m[3] += y * y; m[4] += x * y; }
        let (mx, my) = (m[0] / k, m[1] / k); let (a, b, c) = (m[2] / k - mx * mx, m[3] / k - my * my, m[4] / k - mx * my);
        let dt = ((a - b) * (a - b) / 4.0 + c * c).sqrt(); let (l1, l2) = ((a + b) / 2.0 + dt, ((a + b) / 2.0 - dt).max(0.0));
        ((12.0 * l2).sqrt().max(1.0)).min(k / (12.0 * l1).sqrt().max(1.0)) as f32
    }
    /// 판 하나를 판 입자로 바꾸라고 적는다
    fn lsm_convert(&mut self, g: i64, lim: usize) -> bool {
        let d = &self.rb.data;
        let mem: Vec<u32> = (0..lim).filter(|&s| d[s * 8 + 1][0] > 0.5 && (d[s * 8 + 2][0] - g as f32).abs() < 0.5).map(|s| s as u32).collect();
        if mem.is_empty() { return false; }
        if self.plate_mpm { if self.sup_l <= 0.0 { let t = self.plate_thick(&mem); self.mpm.set_support(t, 4.0 * t); } self.sup_l = 0.0;
            if !self.mpm.add(&self.queue, &mem, g as u32) { eprintln!("판 휨: 판 입자 자리가 없어 덩어리 {g}를 못 바꿈"); return false; } self.lsm_done.insert(g, mem); return true; }
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for &s in &mem { let p = d[s as usize * 8]; let (x, y) = (p[0].floor() as i32, p[1].floor() as i32); x0 = x0.min(x); y0 = y0.min(y); x1 = x1.max(x); y1 = y1.max(y); }
        let Some(at) = self.lsm.alloc((x1 - x0 + 1) as u32, (y1 - y0 + 1) as u32) else { eprintln!("판 휨: 격자 자리가 없어 덩어리 {g}를 못 바꿈"); return false; };
        let (ox, oy) = (at[0] as i32 - x0, at[1] as i32 - y0);
        let (lo, hi) = (mem[0], *mem.last().unwrap());
        let mut req = vec![[0.0f32; 4]; (hi - lo + 1) as usize];
        for &s in &mem { req[(s - lo) as usize] = [1.0, ox as f32, oy as f32, g as f32]; }
        self.queue.write_buffer(&self.lsm.conv, lo as u64 * 16, bytemuck::cast_slice(&req));
        self.lsm.conv_on.store(true, std::sync::atomic::Ordering::Relaxed); self.lsm.live = true;
        self.lsm_done.insert(g, mem);
        true
    }
    /// 판 휨: 발사 도구로 쏜 탄이 아니어도(대포로 쏜 포탄, 던지거나 떨어뜨린 물체) 빠르게 날아가는 덩어리가 연성 금속판으로 가면
    /// 쏠 때와 같은 규칙(plate_aim)으로 맞을 자리를 판 입자로 바꿔 둔다. 덩어리마다 한 번, 프레임마다 하나만. AUTO_AIM=0이면 끔, AUTO_AIM_MS=문턱 속도(m/s, 기본 80)
    fn auto_aim(&mut self, lim: usize) {
        if !self.joint_auto || !self.plate_mpm || !self.rigid || self.relab_on || self.launch.is_some() { return; }
        if std::env::var("AUTO_AIM").map(|v| v == "0").unwrap_or(false) { return; }
        let thr = std::env::var("AUTO_AIM_MS").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(80.0);
        let d = &self.rb.data;
        // 덩어리별 (입자 수, 속도 합, 고정 있음)
        let mut acc: std::collections::HashMap<i64, (usize, [f32; 2], bool)> = Default::default();
        for s in 0..lim {
            let q = d[s * 8 + 1]; if q[0] < 0.5 { continue; }
            let r = d[s * 8 + 2]; if r[0] < 0.5 || (r[1] as i32) & F_LSM != 0 { continue; }
            let p = d[s * 8]; let v2 = p[2] * p[2] + p[3] * p[3];
            let g = r[0].round() as i64;
            if v2 < 1e-6 && !acc.contains_key(&g) { continue; }
            let e = acc.entry(g).or_insert((0, [0.0; 2], false)); e.0 += 1; e.1[0] += p[2]; e.1[1] += p[3]; if (r[1] as i32) & F_PIN != 0 { e.2 = true; }
        }
        let thr_c = ms_to_cells(thr, self.db.sub);
        let mut best: Option<(i64, [f32; 2], f32)> = None;
        for (&g, &(n, v, pin)) in &acc {
            // PLUG_NOAIM(시험, 기본 끔): 판 휨이 만든 마개(중간안 마개 덩어리, joint_never)는 날아가도 탄으로 다시 조준하지 않는다.
            // 예전엔 탄에 밀린 마개(폭 4~11칸)를 탄으로 보고 다음 판에서 또 '두꺼운 판 중간안'을 켜(탄 폭이 좁으니) 마개 안에 마개를 만들었고,
            // 큰 포탄 → 그린 전차 앞벽 4칸 + 판 휨에서는 그때 끝 열·운동 에너지가 처음 KE의 4~6배로 터졌다
            if pin || n < 8 || n > 4000 || self.aimed.contains(&g) || self.lsm_done.contains_key(&g) || (plug_noaim() && self.joint_never.contains(&g)) || (aim_struck_off() && (self.struck.contains(&g) || self.joint_never.contains(&g))) { continue; }
            let vm = [v[0] / n as f32, v[1] / n as f32]; let sp = (vm[0] * vm[0] + vm[1] * vm[1]).sqrt();
            if sp < thr_c { continue; }
            if best.map(|b| sp > b.2).unwrap_or(true) { best = Some((g, vm, sp)); }
        }
        let Some((g, vm, _)) = best else { return };
        self.aimed.insert(g);
        let l = Launch { kind: 1, rect: [0.0; 4], group: g as f32, new_group: 0.0, vel: vm };
        if std::env::var("PLATE_DBG").is_ok() { eprintln!("판 휨 자동 조준: 덩어리 {g} 속도 {:.0} m/s", cells_to_ms((vm[0] * vm[0] + vm[1] * vm[1]).sqrt(), self.db.sub)); }
        self.plate_aim(&l);
    }
    /// 판 휨 계산으로 바꿀 수 있는 연성 금속인지. 항복이 강철(0.27)의 약 15배(4)를 넘는 금속(아다만티움)은 강체로 둔다:
    /// 판 휨은 모든 금속을 강철의 탄성으로 풀어서, 항복만 높으면 판이 고무처럼 늘어나다 격자에서 끊어졌다 (3칸 판이 강철 포탄 800 m/s에 찢어짐)
    fn bends(&self, m: usize) -> bool {
        let w = self.db.mtw * 4; let y = self.db.table.get(m * w + 4).copied().unwrap_or(0.0);
        y > 0.0 && y < 4.0 && self.db.table.get(m * w + 5 * 4 + 3).copied().unwrap_or(0.0) >= 0.69
    }
    fn auto_cluster(&mut self, lim: usize) {
        if !self.joint_auto || (!self.lsm_mode && !self.joint.on()) || !self.rigid || self.relab_on { return; }
        let d = &self.rb.data; let mtw = self.db.mtw * 4;
        let duct = |m: usize| self.bends(m);
        let csz = if self.lsm_mode { 2.0 } else { self.joint.csz.max(2.0) };
        let mut info: std::collections::HashMap<i64, (usize, bool, bool)> = Default::default();
        let mut moving: std::collections::HashSet<i64> = Default::default();
        let mut npin: std::collections::HashMap<i64, usize> = Default::default();
        let mut bb: std::collections::HashMap<i64, [f32; 4]> = Default::default();
        let mut mo: std::collections::HashMap<i64, [f64; 5]> = Default::default();   // 위치 합, 제곱 합 (곧은 판인지 보는 주축 분석)
        for s in 0..lim {
            let q = d[s * 8 + 1]; if q[0] < 0.5 { continue; }
            let r = d[s * 8 + 2]; if r[0] < 0.5 || (r[1] as i32) & F_LSM != 0 { continue; }
            let g = r[0].round() as i64; if self.joint_done.contains_key(&g) || self.lsm_done.contains_key(&g) { continue; }
            let e = info.entry(g).or_insert((0, false, true));
            e.0 += 1; if (r[1] as i32) & F_PIN != 0 { e.1 = true; *npin.entry(g).or_default() += 1; } if !duct(q[0] as usize) { e.2 = false; }
            let p = d[s * 8]; if p[2].abs() + p[3].abs() > 0.02 { moving.insert(g); } let b = bb.entry(g).or_insert([f32::MAX, f32::MAX, f32::MIN, f32::MIN]);
            b[0] = b[0].min(p[0]); b[1] = b[1].min(p[1]); b[2] = b[2].max(p[0]); b[3] = b[3].max(p[1]);
            let m = mo.entry(g).or_insert([0.0; 5]); let (x, y) = (p[0] as f64, p[1] as f64); m[0] += x; m[1] += y; m[2] += x * x; m[3] += y * y; m[4] += x * y;
        }
        // 곧은 판 하나만: 주축 방향 길이 L과 그 옆 방향 두께 t를 분산에서 잰다(곧은 띠면 옆 방향 분산 = t²/12).
        // 옆 방향으로 퍼진 정도가 입자 수로 본 두께(n/L)의 2배(+2칸)를 넘으면 상자·전차 차체처럼 꺾이고 이어진 구조라 바꾸지 않는다:
        // 차체 전체가 판 계산으로 넘어가 자기 무게에 국수처럼 처지고, 판 둘레 창(공유 메모리)에 안 들어가 느린 길로 갔다
        let straight = |g: &i64, n: usize| mo.get(g).map(|m| { let k = n as f64; let (mx, my) = (m[0] / k, m[1] / k);
            let (a, b, c) = (m[2] / k - mx * mx, m[3] / k - my * my, m[4] / k - mx * my);
            let tr = a + b; let dt = ((a - b) * (a - b) / 4.0 + c * c).sqrt(); let (l1, l2) = (tr / 2.0 + dt, (tr / 2.0 - dt).max(0.0));
            let len = (12.0 * l1).sqrt().max(1.0); let side = (12.0 * l2).sqrt(); side <= 2.0 * (k / len) + 2.0 }).unwrap_or(false);
        // 판 계산 빠른 길(작업 그룹 하나, 공유 메모리 격자)에 들어가는 크기만: 입자 1024개, 둘레 창 마디 수 nw 이하
        let nw = self.mpm.nodes();
        let fits = |g: &i64, n: usize| n <= 1024 && bb.get(g).map(|b| (((b[2] - b[0]) as f64 + 9.0) * ((b[3] - b[1]) as f64 + 9.0)) <= nw as f64).unwrap_or(false);
        let min_n = (csz * csz * 3.0) as usize;
        // 판 두께 ≈ 입자 수 / 긴 변: 조각 한 칸보다 얇으면(막대 탄 등) 나누지 않는다
        let thick = |g: &i64, n: usize| bb.get(g).map(|b| n as f32 / ((b[2] - b[0]).max(b[3] - b[1]) + 1.0)).unwrap_or(0.0);
        // 판처럼 납작한 것(긴 변 ≥ 두께 × 4)만: 포탄·덩어리 같은 뭉툭한 물체는 판째로 휘는 게 아니다
        let flat = |g: &i64, n: usize| bb.get(g).map(|b| { let l = (b[2] - b[0]).max(b[3] - b[1]) + 1.0; l * l >= 4.0 * n as f32 }).unwrap_or(false);
        // 고정된 채 가만히 JOINT_WAIT번 넘게 읽힌 판만 나눈다: 쏘려고 고정해 그린 탄(발사하면 핀이 풀림)이 쏘기 전에 조각나지 않게.
        // 발사된 적 있는 덩어리는 나누지 않는다
        let ok: Vec<i64> = info.iter().filter(|e| e.1.1 && e.1.2 && e.1.0 >= min_n && thick(e.0, e.1.0) >= csz && flat(e.0, e.1.0) && (!self.plate_mpm || (straight(e.0, e.1.0) && fits(e.0, e.1.0))) && !moving.contains(e.0) && !self.joint_never.contains(e.0)
            // 판 입자 방식: 절반 넘게 고정된 것(통째로 고정한 판, 쏘려고 고정해 둔 탄)은 휠 데가 없으니 바꾸지 않는다
            && (!self.lsm_mode || npin.get(e.0).copied().unwrap_or(0) * 2 < e.1.0)).map(|e| *e.0).collect();
        // 이미 맞을 자리 둘레만 판 입자로 바꾼 덩어리(남은 강체, 판 닻 입자가 든 덩어리)는 통째로 다시 바꾸지 않는다: 맞은 뒤 가만히 있는 남은 판(핀 달림)이 JOINT_WAIT 뒤
        // 통째로 판 입자로 넘어가면 판 계산이 전역 길로 바뀌어 세부 단계가 몇 배로 늘고, 닻 하중(8192)을 켠 45° 납 350 실시간은 그 순간(f48) 남은 덩어리 핀이 다 풀려 열 폭주.
        // 다음에 쏘면 plate_aim이 맞을 자리를 다시 바꾼다. PLATE_RECONV=1이면 예전
        let ok: Vec<i64> = if std::env::var("PLATE_RECONV").is_ok() { ok } else { { let anc_g: std::collections::HashSet<i64> = self.mpm.items.iter().filter(|it| it.1 & 0x8000_0000 != 0 && (it.0 as usize) < lim).map(|it| d[it.0 as usize * 8 + 2][0].round() as i64).collect(); ok.into_iter().filter(|g| !anc_g.contains(g)).collect() } };
        self.joint_seen.retain(|g, _| ok.contains(g));
        for g in &ok { *self.joint_seen.entry(*g).or_default() += 1; }
        let Some(g) = ok.iter().copied().filter(|g| self.joint_seen[g] > std::env::var("PLATE_WAIT").ok().and_then(|v| v.parse().ok()).unwrap_or(JOINT_WAIT)).max_by_key(|g| info[g].0) else { return; };
        self.joint_seen.remove(&g);
        if self.lsm_mode {
            if self.lsm_convert(g, lim) { eprintln!("판 휨: 덩어리 {g}({}입자)을 판 입자로", info[&g].0); } else { self.joint_never.insert(g); }
            return;
        }
        let before = self.group_seq;
        let k = self.cluster_group(g as f32, csz);
        self.joint_done.insert(g, g);
        let mut x = before + 1.0; while x <= self.group_seq { self.joint_done.insert(x.round() as i64, g); x += 1.0; }
        if k > 1 { eprintln!("판 휨: 덩어리 {g}({}입자, 재질 {:?})을 조각 {k}개로", info[&g].0, (0..lim).find(|&s| (self.rb.data[s * 8 + 2][0] - g as f32).abs() < 0.5).map(|s| self.db.mats[self.rb.data[s * 8 + 1][0] as usize].name.clone())); }
    }

    /// 부서진 덩어리: 본드로 이어진 부분을 찾아 부분마다 새 덩어리 번호를 준다.
    fn find_splits(&mut self, lim: usize) {
        if !self.rigid { return; }
        let d = &self.rb.data;
        let frame = self.rb.frame;
        let ok = |s: usize| -> bool {
            let t = d[s * 8 + 1][0] as usize; let r = d[s * 8 + 2];
            // 아직 결합을 맺지 않은 새 입자(일시정지 중에 그린 것)는 빼고 센다: 낱알로 보고 덩어리에서 떼어 내면 재생해도 결합을 못 맺는다
            t > 0 && self.db.mats[t].kind == K_SOLID && r[0] > 0.5 && (r[1] as i32 & (F_BROKEN | F_FRESH)) == 0 && self.spawned_at[s] <= frame
        };
        let mut par: Vec<u32> = (0..lim as u32).collect();
        fn find(p: &mut [u32], mut x: u32) -> u32 { while p[x as usize] != x { p[x as usize] = p[p[x as usize] as usize]; x = p[x as usize]; } x }
        let oks: Vec<bool> = (0..lim).map(ok).collect();
        for s in 0..lim {
            if !oks[s] { continue; }
            let g = d[s * 8 + 2][0];
            for k in 0..8 {
                let jf = if k < 4 { d[s * 8 + 3][k] } else { d[s * 8 + 4][k - 4] };
                if jf < 0.5 { continue; }
                let j = jf.round() as usize - 1;
                if j >= lim || !oks[j] || d[j * 8 + 2][0] != g { continue; }
                let a = find(&mut par, s as u32); let b = find(&mut par, j as u32); if a != b { par[a as usize] = b; }
            }
        }
        let mut groups: std::collections::HashMap<u32, std::collections::HashMap<u32, u32>> = Default::default();
        for s in 0..lim {
            if !oks[s] { continue; }
            let g = d[s * 8 + 2][0].to_bits(); let r = find(&mut par, s as u32);
            *groups.entry(g).or_default().entry(r).or_default() += 1;
        }
        // 2D 화면은 물체의 한 단면(두께 1칸)이다. 탄 구멍이 벽 띠를 가로지르면 단면에서는 위아래가 끊기지만, 실제 물체는 화면 앞뒤로
        // 구멍 둘레가 이어져 있어 떨어지지 않는다 (전차 앞판·뒤판을 뚫으면 지붕·포탑이 통째로 미끄러져 떨어졌다).
        // 그래서 큰 조각끼리 쉼 자세(S.xy, 같은 덩어리는 같은 기준)에서 HOLE_BRIDGE칸 안에 맞닿아 있던 곳이 있으면 나누지 않는다.
        // 작은 조각(파편·마개, HOLE_BRIDGE_MIN 입자 미만)은 그대로 떨어져 나간다. HOLE_BRIDGE=0이면 예전처럼 끊긴 대로 나눈다
        let br_gap = std::env::var("HOLE_BRIDGE").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(5.0);
        let br_min = std::env::var("HOLE_BRIDGE_MIN").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(40);
        if br_gap > 0.0 && groups.values().any(|m| m.values().filter(|c| **c >= br_min).count() >= 2) {
            let big: std::collections::HashSet<u32> = groups.values()
                .flat_map(|m| { let n = m.values().filter(|c| **c >= br_min).count(); m.iter().filter(move |(_, c)| n >= 2 && **c >= br_min).map(|(r, _)| *r) }).collect();
            // 쉼 자세 칸 해시: (덩어리, 칸x, 칸y) → 입자들
            let cs = br_gap.max(1.0); let mut hash: std::collections::HashMap<(u32, i32, i32), Vec<u32>> = Default::default();
            let mut cand = Vec::new();
            for s in 0..lim {
                if !oks[s] || (d[s * 8 + 2][1] as i32 & F_LSM) != 0 { continue; }
                let r = find(&mut par, s as u32); if !big.contains(&r) { continue; }
                let q = d[s * 8 + 7]; let key = (d[s * 8 + 2][0].to_bits(), (q[0] / cs).floor() as i32, (q[1] / cs).floor() as i32);
                hash.entry(key).or_default().push(s as u32); cand.push(s as u32);
            }
            let g2 = br_gap * br_gap;
            for &s in &cand {
                let s = s as usize; let q = d[s * 8 + 7]; let g = d[s * 8 + 2][0].to_bits(); let (cx, cy) = ((q[0] / cs).floor() as i32, (q[1] / cs).floor() as i32);
                for dy in -1..=1 { for dx in -1..=1 { if let Some(v) = hash.get(&(g, cx + dx, cy + dy)) { for &j in v {
                    let j = j as usize; if j <= s { continue; }
                    let p = d[j * 8 + 7]; let (ex, ey) = (p[0] - q[0], p[1] - q[1]); if ex * ex + ey * ey > g2 { continue; }
                    let a = find(&mut par, s as u32); let b = find(&mut par, j as u32); if a != b { par[a as usize] = b; }
                } } } }
            }
            groups.clear();
            for s in 0..lim {
                if !oks[s] { continue; }
                let g = d[s * 8 + 2][0].to_bits(); let r = find(&mut par, s as u32);
                *groups.entry(g).or_default().entry(r).or_default() += 1;
            }
        }
        // 무거운 표적(숨은 깊이 무게, F_HEAVY가 붙은 인체 조직 아닌 입자가 있는 덩어리)의 큰 조각끼리는 나누지 않는다: 깊이 비만큼 화면 앞뒤로 이어진
        // 물체라서 탄 지름만 한 구멍으로는 깊이 쪽 구조가 끊기지 않는다. 판 휨이 앞 경사판을 통째로 찢으면 HOLE_BRIDGE(쉼 자세 5칸)로도 못 이어
        // 위 차체(지붕·포탑)가 따로 무거운 덩어리가 돼, 숨은 무게(중력 안 받음)를 들고 앞이 들린 채 기울어 떠 있었다. HEAVY_SPLIT=1이면 예전
        if br_gap > 0.0 && std::env::var("HEAVY_SPLIT").is_err() {
            let mut hv_g: std::collections::HashSet<u32> = Default::default();
            // 인체 조직이 하나라도 든 덩어리는 빼고 늘 나눈다: 쏜 인형이 무거운 표적이 되면 법랑질·유리체·뇌척수액(조직 표 bio_dry_j에 없는 것)도
            // F_HEAVY를 받아, 반으로 잘린 인형의 발과 상체가 한 덩어리로 붙어 다녔다 (HEAVY_SPLIT_BIO=1 예전)
            let keep_bio = std::env::var("HEAVY_SPLIT_BIO").is_ok();
            let mut bio_g: std::collections::HashSet<u32> = Default::default();
            if !keep_bio { for s in 0..lim { if oks[s] && self.is_bio(d[s * 8 + 1][0] as usize) { bio_g.insert(d[s * 8 + 2][0].to_bits()); } } }
            for s in 0..lim { if oks[s] && (d[s * 8 + 2][1] as i32 & F_HEAVY) != 0 && self.bio_dry_j(d[s * 8 + 1][0] as usize) <= 0.0 { let g = d[s * 8 + 2][0].to_bits(); if !bio_g.contains(&g) { hv_g.insert(g); } } }
            let mut join: Vec<(u32, u32)> = Vec::new();
            for (g, m) in &groups { if !hv_g.contains(g) { continue; } let bigs: Vec<u32> = m.iter().filter(|(_, c)| **c >= br_min).map(|(r, _)| *r).collect(); for w in bigs.windows(2) { join.push((w[0], w[1])); } }
            if !join.is_empty() {
                for (a, b) in join { let a = find(&mut par, a); let b = find(&mut par, b); if a != b { par[a as usize] = b; } }
                groups.clear();
                for s in 0..lim { if !oks[s] { continue; } let g = d[s * 8 + 2][0].to_bits(); let r = find(&mut par, s as u32); *groups.entry(g).or_default().entry(r).or_default() += 1; }
            }
        }
        // 붙이기가 걸린 덩어리는 아직 나누지 않는다: 용접 표시(F_WELD)가 남은 입자가 있거나(일시정지 중엔 결합을 안 맺고 기다림)
        // 읽은 상태가 합치기 전 것이면 (재질 사이 결합이 맺히기 전이라 따로 떨어진 조각으로 보인다)
        let mut hold: std::collections::HashSet<u32> = Default::default();
        for s in 0..lim { if oks[s] && (d[s * 8 + 2][1] as i32 & F_WELD) != 0 { hold.insert(d[s * 8 + 2][0].to_bits()); } }
        for (g, (t, f)) in &self.merged { if *f >= frame { hold.insert(*g); hold.insert(t.to_bits()); } }
        let mut remap: std::collections::HashMap<u32, f32> = Default::default();
        for (g, m) in &groups {
            if hold.contains(g) { continue; }
            if m.len() < 2 { continue; }
            let best = m.iter().max_by_key(|(_, c)| **c).map(|(r, _)| *r).unwrap();
            let par_g = f32::from_bits(*g).round() as i64; let inh = self.struck.contains(&par_g);
            for (r, c) in m { if *r != best { let ng = if *c > 1 { self.group_seq += 1.0; self.group_seq } else { 0.0 }; if inh && ng > 0.0 { self.struck.insert(ng as i64); } remap.insert(*r, ng); } }
        }
        if remap.is_empty() { return; }
        let mut rel = vec![[0.0f32; 4]; lim];
        for s in 0..lim {
            if !oks[s] { continue; }
            let r = find(&mut par, s as u32);
            if let Some(ng) = remap.get(&r) { rel[s] = [d[s * 8 + 2][0], if *ng == 0.0 { 0.25 } else { *ng }, 0.0, 0.0]; }
        }
        self.relab_put(&rel);
    }

    /// 유리(취성 재질)에 탄이 처음 맞은 자리: 실제 유리판은 구멍에서 방사형 금(맞은 자리에서 사방으로)과 동심 금이 퍼지고,
    /// 뒷면은 원뿔(헤르츠 원뿔, 축에서 약 60°) 모양으로 넓게 떨어져 나간다. 그 금을 덩어리 나누기로 낸다:
    /// 맞은 자리에서 GLASS_CR칸 안을 무작위 방향 GLASS_NR개 금(부채꼴)과 반지름 절반의 동심 금으로 잘라 조각마다 새 덩어리(강체)로,
    /// 원뿔 안(뒤쪽, 축과 GLASS_CONE° 안, 시선 두께+2칸 안)은 낱개 파편으로. 조각 사이 결합은 다음 단계에 늘어나며 끊긴다(유리 결합 변형 한계).
    /// 에너지: 금 표면 에너지(유리 약 8 J/m²)는 1 cm² 금에 1 mJ라 무시. 조각이 얻는 운동은 탄이 접촉으로 준다(여기서 속도를 주지 않음)
    fn glass_crack(&mut self, c: &crate::armor::Crack, lim: usize) {
        let d = &self.rb.data;
        // 맞은 자리 가장 가까운 그 재질 덩어리
        let mut best = (f32::MAX, 0.0f32);
        for s in 0..lim { let q = d[s * 8 + 1]; let r = d[s * 8 + 2]; if q[0] as usize != c.mat || r[0] < 0.5 || (r[1] as i32 & (F_BROKEN | F_PIN)) == F_BROKEN { continue; }
            let p = d[s * 8]; let e2 = (p[0] - c.at[0]).powi(2) + (p[1] - c.at[1]).powi(2); if e2 < best.0 { best = (e2, r[0]); } }
        if best.0 > 16.0 { return; }
        let env = |k: &str, v: f32| std::env::var(k).ok().and_then(|x| x.parse::<f32>().ok()).unwrap_or(v);
        let (rmax, nr, cone) = (env("GLASS_CR", 24.0), env("GLASS_NR", 6.0).max(2.0) as usize, env("GLASS_CONE", 60.0).to_radians());
        // 금 방향: 무작위 시작각 + 고르게 나눈 각에 흔들림
        let a0 = self.rand() * std::f32::consts::TAU;
        let mut ang: Vec<f32> = (0..nr).map(|k| a0 + (k as f32 + (self.rand() - 0.5) * 0.6) * std::f32::consts::TAU / nr as f32).map(|a| a.rem_euclid(std::f32::consts::TAU)).collect();
        ang.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let ring = rmax * (0.4 + 0.2 * self.rand());
        let d = &self.rb.data;
        // 조각 번호: 부채꼴 k, 안쪽 고리면 + nr. 원뿔 안은 낱개(-1)
        let mut piece: Vec<i32> = vec![-2; lim];
        let mut cnt: std::collections::HashMap<i32, usize> = Default::default();
        for s in 0..lim {
            let r = d[s * 8 + 2]; if r[0] < 0.5 || d[s * 8 + 1][0] as usize != c.mat || (r[1] as i32 & F_BROKEN) != 0 { continue; }
            let p = d[s * 8]; let (rx, ry) = (p[0] - c.at[0], p[1] - c.at[1]); let dist = (rx * rx + ry * ry).sqrt();
            if dist > rmax { continue; }
            if r[1] as i32 & F_PIN != 0 { continue; }   // 고정(틀에 끼운) 자리는 그대로
            // 뒷면 원뿔: 겉면 안쪽(법선 반대)으로, 법선 축과 cone 안
            let inw = -(rx * c.nrm[0] + ry * c.nrm[1]); let lat = (rx * c.nrm[1] - ry * c.nrm[0]).abs();
            let k = if inw > -0.5 && inw < c.los + 1.0 && lat < env("GLASS_R0", 1.5) + inw.max(0.0) * cone.tan() { -1 } else {
                let a = ry.atan2(rx).rem_euclid(std::f32::consts::TAU); let sec = ang.iter().rposition(|&x| x <= a).unwrap_or(nr - 1) as i32;
                sec + if dist < ring { nr as i32 } else { 0 } };
            // 덩어리마다 따로 센다 (구멍으로 이미 갈라진 판 위·아래가 다른 덩어리일 수 있음)
            let k = if k < 0 { k } else { k + 1000 * (r[0].round() as i32 % 1000) }; piece[s] = k; *cnt.entry(k).or_default() += 1;
        }
        // 조각마다 새 덩어리 (가장 큰 바깥 조각 하나는 원래 번호 그대로 둬도 되지만, 고정된 바깥과 이어지게 남은 부분은 원래 덩어리)
        let mut gid: std::collections::HashMap<i32, f32> = Default::default();
        for (&k, &n) in &cnt { if k >= 0 && n > 1 { self.group_seq += 1.0; gid.insert(k, self.group_seq); } }
        let mut rel = vec![[0.0f32; 4]; lim]; let mut nl = 0;
        for s in 0..lim { let k = piece[s]; if k == -2 { continue; }
            let ng = gid.get(&k).copied().unwrap_or(0.25); if ng < 0.5 { nl += 1; }
            rel[s] = [d[s * 8 + 2][0], ng, if ng < 0.5 { F_BROKEN as f32 } else { 0.0 }, 0.0]; }
        if std::env::var("GLASS_DBG").is_ok() { eprintln!("유리 금: 덩어리 {:.0} 맞은 자리 ({:.1},{:.1}) 조각 {} 낱개 {nl} 고리 {ring:.1}", best.1, c.at[0], c.at[1], gid.len()); }
        self.relab_put(&rel);
    }

    /// 덩어리 번호 바꾸기(relab)를 더한다: 이미 올려 두고 아직 안 쓴 것과 합친다 (0인 칸은 그대로 둠, 붙이기가 나중에 넣은 칸이 이긴다)
    /// 분화구 팽창(CRATER): 판 계산이 떼어 낸 조각(얇은 판이 찢겨 나간 것) 중 탄 쪽으로 빠르게 나가는 입자의 속도 방향을 탄 축에서 옆 거리에 비례해 바깥으로 돌린다
    fn crater_det(&mut self, det: &[usize]) {
        let th = crater_deg().to_radians(); let (v0, v1) = (envf("CRATER_SV0", 300.0), envf("CRATER_SV1", 1200.0)); let sub = self.db.sub;
        let d = &self.rb.data; let mut by: std::collections::HashMap<i64, Vec<usize>> = Default::default();
        for &k in det { let s = self.mpm.items[k].0 as usize; let g = (self.mpm.items[k].1 & 0x0fff_ffff) as i64; if self.crater_ax.contains_key(&g) { by.entry(g).or_default().push(s); } }
        let mut n_all = 0;
        for (g, ss) in by {
            let (dir, c, r) = self.crater_ax[&g]; let n = [-dir[1], dir[0]];
            let mut out: Vec<(usize, [f32; 2])> = Vec::new(); let mut dl = 0.0f32;
            for s in ss { let v = [d[s * 8][2], d[s * 8][3]]; let sp = (v[0] * v[0] + v[1] * v[1]).sqrt(); if sp < 1e-6 || (v[0] * dir[0] + v[1] * dir[1]) < 0.5 * sp { continue; }
                let t = th * ((cells_to_ms(sp, sub) - v0) / (v1 - v0).max(1.0)).clamp(0.0, 1.0); if t <= 0.0 { continue; }
                let p = d[s * 8]; let b = ((p[0] - c[0]) * n[0] + (p[1] - c[1]) * n[1]) / r.max(1.0);
                let a = t * b.clamp(-1.0, 1.0); let (sn, cs) = a.sin_cos(); let w = [v[0] * cs - v[1] * sn, v[0] * sn + v[1] * cs];
                dl += (w[0] - v[0]) * n[0] + (w[1] - v[1]) * n[1]; out.push((s, w)); }
            if out.len() < 2 { continue; }
            dl /= out.len() as f32;
            for (s, w) in &out { let w = [w[0] - dl * n[0], w[1] - dl * n[1]]; self.queue.write_buffer(&self.st[0], (*s * 128 + 8) as u64, bytemuck::cast_slice(&w)); }
            n_all += out.len();
        }
        if n_all > 0 && std::env::var("PLATE_DBG").is_ok() { eprintln!("분화구: 판이 떼어 낸 조각 {n_all}입자 바깥으로 (f{})", self.frame_no); }
    }
    fn crater_add(&mut self, ps: Vec<u32>, dir: [f32; 2], r0: f32) {
        if ps.is_empty() { return; }
        let d = &self.rb.data; let n = [-dir[1], dir[0]];
        let back = ps.iter().map(|&s| { let p = d[s as usize * 8]; p[0] * dir[0] + p[1] * dir[1] }).fold(f32::MIN, f32::max);
        let lc = ps.iter().map(|&s| { let p = d[s as usize * 8]; p[0] * n[0] + p[1] * n[1] }).sum::<f32>() / ps.len() as f32;
        self.crater.push((ps, dir, back, r0, lc, self.frame_no));
    }
    /// 분화구 팽창(CRATER): 마개였던 입자가 판 뒷면(만들 때 마개 뒤끝 축 좌표)을 지나면(덩어리가 그새 갈라졌어도 입자마다) 낱개 조각으로 풀고
    /// 속도 방향을 바깥으로 돌린다. 한 번 돌린 입자는 목록에서 뺀다
    fn crater_check(&mut self, lim: usize) {
        if self.crater.is_empty() { return; }
        let th = crater_deg().to_radians(); let frame = self.frame_no;
        let mut keep = Vec::new(); let mut rel: Vec<[f32; 4]> = Vec::new();
        for (ps, dir, back, r0, lc, f0) in std::mem::take(&mut self.crater) {
            if frame > f0 + 600 { continue; }
            let d = &self.rb.data;
            let alive = |s: usize| s < lim && d[s * 8 + 1][0] > 0.5 && (d[s * 8 + 2][1] as i32) & F_PIN == 0;
            let ax = |s: usize| d[s * 8][0] * dir[0] + d[s * 8][1] * dir[1];
            // 아직 판 입자(F_LSM, 판 계산이 휘는 중)면 기다린다: 판에서 떨어져 강체·낱개가 된 뒤에만 푼다
            let lsm = |s: usize| (d[s * 8 + 2][1] as i32) & F_LSM != 0;
            let (out, rest): (Vec<u32>, Vec<u32>) = ps.into_iter().filter(|&s| alive(s as usize)).partition(|&s| ax(s as usize) > back + 0.5 && !lsm(s as usize));
            if !rest.is_empty() { keep.push((rest, dir, back, r0, lc, f0)); }
            if out.is_empty() { continue; }
            let n = [-dir[1], dir[0]]; let r = r0.max(1.0);
            let lat = |s: usize| d[s * 8][0] * n[0] + d[s * 8][1] * n[1];
            let (v0, v1) = (envf("CRATER_SV0", 300.0), envf("CRATER_SV1", 1200.0)); let sub = self.db.sub;
            // 빠를수록 넓게: 느린 마개(막는 판을 밀어낸 덩어리)는 거의 안 퍼지고 CRATER_V1(1200 m/s) 넘으면 최대 각. 실제로 빠른 탄일수록 마개가 부서져 파편 구름이 넓다
            let thv = |v: [f32; 2]| th * ((cells_to_ms((v[0] * v[0] + v[1] * v[1]).sqrt(), sub) - v0) / (v1 - v0).max(1.0)).clamp(0.0, 1.0);
            let mut nv: Vec<[f32; 2]> = out.iter().map(|&s| { let s = s as usize; let v = [d[s * 8][2], d[s * 8][3]]; let a = thv(v) * ((lat(s) - lc) / r).clamp(-1.0, 1.0); let (sn, cs) = a.sin_cos(); [v[0] * cs - v[1] * sn, v[0] * sn + v[1] * cs] }).collect();
            // 옆 운동량 합 0 (이번에 푸는 입자끼리): 돌리며 생긴 옆 속도 평균을 뺀다
            let k = out.len() as f32; let mut dl = 0.0f32;
            for (j, &s) in out.iter().enumerate() { let s = s as usize; dl += (nv[j][0] - d[s * 8][2]) * n[0] + (nv[j][1] - d[s * 8][3]) * n[1]; }
            dl /= k; if out.len() > 1 { for v in nv.iter_mut() { v[0] -= dl * n[0]; v[1] -= dl * n[1]; } } else { nv[0] = [d[out[0] as usize * 8][2], d[out[0] as usize * 8][3]]; let a = thv(nv[0]) * ((lat(out[0] as usize) - lc) / r).clamp(-1.0, 1.0); let (sn, cs) = a.sin_cos(); let v = nv[0]; nv[0] = [v[0] * cs - v[1] * sn, v[0] * sn + v[1] * cs]; }
            if rel.is_empty() { rel = vec![[0.0f32; 4]; lim]; }
            // 푼 입자에 후면 파편 표시(F_SPALL 512)를 단다: 화면의 잔 파편 빛 줄(FINE_SPARK, 뜨겁고 빠른 금속만)이 여기서도 나온다. 물리에서 F_SPALL을 읽는 곳은
            // armor.wgsl PLUG(F_BROKEN과 함께일 때)뿐이라 동작은 그대로. CRATER_SPALL=0이면 안 담
            let fsp = if std::env::var("CRATER_SPALL").map(|v| v == "0").unwrap_or(false) { 0.0 } else { 512.0 };
            for (j, &s) in out.iter().enumerate() { let s = s as usize; self.queue.write_buffer(&self.st[0], (s * 128 + 8) as u64, bytemuck::cast_slice(&nv[j])); let r = d[s * 8 + 2];
                if r[0] > 0.5 { rel[s] = [r[0], 0.25, fsp, 0.0]; } else if fsp > 0.0 && (r[1] as i32) & 512 == 0 { let w = [r[0], ((r[1] as i32) | 512) as f32]; self.queue.write_buffer(&self.st[0], (s * 128 + 32) as u64, bytemuck::cast_slice(&w)); } }
            if std::env::var("PLATE_DBG").is_ok() { let vm = out.iter().map(|&s| { let s = s as usize; (d[s * 8][2].powi(2) + d[s * 8][3].powi(2)).sqrt() }).sum::<f32>() / k; let tm = out.iter().map(|&s| d[s as usize * 8 + 1][1]).sum::<f32>() / k; let th450 = out.iter().filter(|&&s| d[s as usize * 8 + 1][1] >= 450.0).count();
                eprintln!("분화구: 마개 입자 {}개를 낱개로 풀고 바깥으로 최대 {:.0}° (f{frame}, 평균 속도 {:.0} m/s, 평균 {tm:.0}°C, 450°C 넘음 {th450})", out.len(), th.to_degrees(), cells_to_ms(vm, self.db.sub)); }
        }
        self.crater = keep;
        if !rel.is_empty() { self.relab_put(&rel); }
    }
    fn relab_put(&mut self, rel: &[[f32; 4]]) {
        if !self.relab_on { self.relab_cpu.clear(); }
        if self.relab_cpu.len() < rel.len() { self.relab_cpu.resize(rel.len(), [0.0; 4]); }
        for (k, r) in rel.iter().enumerate() { if r[0] > 0.5 { self.relab_cpu[k] = *r; } }
        self.queue.write_buffer(&self.relab, 0, bytemuck::cast_slice(&self.relab_cpu));
        self.relab_on = true;
    }

    /// 붙이기: 칸들(cells, 칸 번호 y*W+x) 안에 있는 고체가 속한 덩어리들을 한 덩어리로 합친다 (사람 머리처럼 여러 재질로 그린 것을 하나의 물체로).
    /// 합친 덩어리는 기준 자세를 지금 자리로 새로 잡는다(shape relab). 재질 사이 결합은 같은 붓이 거는 용접 표시(F_WELD, phys)가 다음 세부단계에 맺는다.
    /// 결합으로 이어지지 않은 부분은 다음 읽기에서 find_splits가 다시 나눈다 (맞닿지 않은 덩어리는 합쳐지지 않음).
    /// 돌려주는 값: 합친 덩어리 수 (1이면 이미 한 덩어리)
    pub fn merge_groups(&mut self, cells: &std::collections::HashSet<usize>) -> usize {
        if cells.is_empty() || !self.rigid { return 0; }
        let rbf = self.rb.frame;
        self.merged.retain(|_, (_, f)| *f >= rbf);
        let resolve = |m: &std::collections::HashMap<u32, (f32, u64)>, mut g: f32| { for _ in 0..8 { match m.get(&g.to_bits()) { Some((t, _)) if *t != g => g = *t, _ => break } } g };
        let (lim, w, h, mtw) = (self.rb.n, self.w as i32, self.h as i32, self.db.mtw);
        let movable = |e: &Self, s: usize| -> Option<f32> {
            let d = &e.rb.data; let t = d[s * 8 + 1][0] as usize; let r = d[s * 8 + 2];
            if t == 0 || t >= e.db.mats.len() || e.db.mats[t].kind != K_SOLID || r[0] < 0.5 || (r[1] as i32 & F_BROKEN) != 0 { return None; }
            if e.db.table[(t * mtw + 7) * 4 + 1] > 0.5 || e.db.table[(t * mtw) * 4 + 2] > 1e5 { return None; }
            Some(r[0])
        };
        let mut gs: std::collections::HashMap<u32, usize> = Default::default();
        for s in 0..lim {
            let Some(g) = movable(self, s) else { continue };
            let p = self.rb.data[s * 8]; let (x, y) = (p[0].floor() as i32, p[1].floor() as i32);
            if x < 0 || y < 0 || x >= w || y >= h || !cells.contains(&((y * w + x) as usize)) { continue; }
            gs.entry(resolve(&self.merged, g).to_bits()).or_insert(0);
        }
        if gs.len() < 2 { return gs.len(); }
        let mut rel = vec![[0.0f32; 4]; lim];
        let mut members = vec![];
        for s in 0..lim {
            let Some(g) = movable(self, s) else { continue };
            let rg = resolve(&self.merged, g);
            if let Some(c) = gs.get_mut(&rg.to_bits()) { *c += 1; members.push((s, g)); }
        }
        let target = f32::from_bits(*gs.iter().max_by_key(|(g, c)| (**c, std::cmp::Reverse(**g))).unwrap().0);
        for (s, g) in members { rel[s] = [g, target, 0.0, 0.0]; }
        let fno = self.frame_no;
        for g in gs.keys() { self.merged.insert(*g, (target, fno)); }
        self.relab_put(&rel);
        gs.len()
    }

    pub fn new_group(&mut self) -> f32 { self.group_seq += 1.0; self.group_seq }

    /// 큰 연성 금속 덩어리를 size칸 크기 조각 덩어리로 나눈다. 조각끼리는 이미 있는 금속 결합(소성 항복, phys.wgsl)으로만 이어져
    /// 판 전체가 한 강체로 버티지 않고 이음매마다 소성 힌지로 휘어진다 (판째로 휘는 것). 결합은 그대로 두고 덩어리 번호만 바꾼다.
    /// read_sync 뒤에 부른다
    /// 덩어리 g의 입자를 모두 덩어리 없음(0)으로 바꾼다 (결합은 그대로)
    pub fn ungroup(&mut self, g: f32) {
        let d = &self.rb.data; let lim = self.rb.n;
        let rel: Vec<[f32; 4]> = (0..lim).map(|s| if d[s * 8 + 1][0] > 0.5 && (d[s * 8 + 2][0] - g).abs() < 0.5 { [g, 0.0, 0.0, 0.0] } else { [0.0; 4] }).collect();
        self.queue.write_buffer(&self.relab, 0, bytemuck::cast_slice(&rel)); self.relab_on = true; self.relab_quiet = false;
    }
    pub fn cluster_group(&mut self, g: f32, size: f32) -> usize {
        let d = &self.rb.data; let lim = self.rb.n;
        let mut mn = [f32::MAX; 2];
        let members: Vec<usize> = (0..lim).filter(|&s| d[s * 8 + 1][0] > 0.5 && (d[s * 8 + 2][0] - g).abs() < 0.5).collect();
        for &s in &members { let p = d[s * 8]; mn[0] = mn[0].min(p[0]); mn[1] = mn[1].min(p[1]); }
        let mut ids: std::collections::HashMap<(i32, i32), f32> = Default::default();
        let mut rel = vec![[0.0f32; 4]; lim];
        for &s in &members {
            let p = d[s * 8]; let key = (((p[0] - mn[0]) / size).floor() as i32, ((p[1] - mn[1]) / size).floor() as i32);
            let ng = match ids.get(&key) { Some(v) => *v, None => { let v = if ids.is_empty() { g } else { self.group_seq += 1.0; self.group_seq }; ids.insert(key, v); v } };
            if ng != g { rel[s] = [g, ng, 0.0, 0.0]; }
        }
        if ids.len() > 1 { self.relab_put(&rel); }
        ids.len()
    }

    // ---- 저장·되돌리기 (src/snapshot.rs가 쓴다)
    /// 아직 GPU에 안 넣은 새 입자를 바로 넣는다
    pub fn sync_spawns(&mut self) {
        if self.spawn_recs.is_empty() { return; }
        while !self.spawn_recs.is_empty() {
            let mut enc = self.device.create_command_encoder(&Default::default());
            self.flush_spawns(&mut enc);
            self.queue.submit([enc.finish()]);
        }
    }
    /// 되돌리기용: 지금 상태(버퍼 A의 쓰는 부분)를 GPU 안에서 복사해 둔다
    pub fn snap_gpu(&mut self) -> GpuSnap {
        self.sync_spawns();
        let hw = self.high_water;
        let size = hw as u64 * 128;
        let buf = (size > 0).then(|| {
            let b = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("undo"), size, usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            let mut enc = self.device.create_command_encoder(&Default::default());
            enc.copy_buffer_to_buffer(&self.st[0], 0, &b, 0, size);
            self.queue.submit([enc.finish()]);
            b
        });
        let air = (std::env::var("UNDO_AIR").as_deref() != Ok("0")).then(|| self.snap_air());
        GpuSnap { buf, hw, group_seq: self.group_seq, bytes: size, air }
    }
    /// 공기 쪽 텍스처·버퍼 목록 (snap_air·restore_air가 같은 순서로 쓴다)
    fn air_parts(&self) -> (Vec<&wgpu::Texture>, Vec<&wgpu::Buffer>) {
        let tex = [&self.air[0], &self.air[1], &self.air_src, &self.blast, &self.nuc[0], &self.nuc[1], &self.n_src, &self.n_abs].map(|t| &t.tex).to_vec();
        let [o0, o1] = self.fx.o2_bufs();
        let bufs = vec![&self.airtemp.e, &self.airtemp.acc, &self.airtemp.tc, &self.airvap.pool, &self.airvap.hum, o0, o1];
        (tex, bufs)
    }
    fn snap_air(&mut self) -> AirSnap {
        let mut enc = self.device.create_command_encoder(&Default::default());
        let (tl, bl) = self.air_parts();
        let tex: Vec<wgpu::Texture> = tl.iter().map(|t| {
            let c = self.device.create_texture(&wgpu::TextureDescriptor { label: Some("undo_air"), size: t.size(), mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: t.format(), usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST, view_formats: &[] });
            enc.copy_texture_to_texture(t.as_image_copy(), c.as_image_copy(), t.size());
            c
        }).collect();
        let bufs: Vec<wgpu::Buffer> = bl.iter().map(|b| {
            let c = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("undo_air"), size: b.size(), usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            enc.copy_buffer_to_buffer(b, 0, &c, 0, b.size());
            c
        }).collect();
        self.queue.submit([enc.finish()]);
        AirSnap { tex, bufs, o2_cur: self.fx.o2_cur(), wave_acc: self.airwave.acc() }
    }
    fn restore_air(&mut self, a: &AirSnap) {
        let mut enc = self.device.create_command_encoder(&Default::default());
        let (tl, bl) = self.air_parts();
        for (t, c) in tl.iter().zip(&a.tex) { enc.copy_texture_to_texture(c.as_image_copy(), t.as_image_copy(), t.size()); }
        for (b, c) in bl.iter().zip(&a.bufs) { enc.copy_buffer_to_buffer(c, 0, b, 0, b.size()); }
        self.queue.submit([enc.finish()]);
        self.fx.set_o2_cur(a.o2_cur); self.airwave.set_acc(a.wave_acc);
        // 읽어 둔 공기 값은 옛 상태라 버린다 (다음 읽기에 새로 채워진다)
        self.pending_air = None; self.rb.air.clear(); self.rb.air_heat_j = 0.0; self.rb.hum.clear(); self.rb.air_vapor_g = 0.0;
        self.blast_dirty = true;   // 폭풍 마당은 입자에서 다시 그려지니, 그릴 게 없으면 다음 프레임에 비우게
    }
    /// 복사해 둔 상태로 되돌린다 (공기·방사선 마당도 복사해 뒀으면 같이)
    pub fn restore_gpu(&mut self, s: &GpuSnap) {
        self.spawn_recs.clear();
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.clear_buffer(&self.st[0], 0, None); enc.clear_buffer(&self.st[1], 0, None); enc.clear_buffer(&self.imp, 0, None); enc.clear_buffer(&self.relab, 0, None);
        self.clear_pg(&mut enc);
        if let Some(b) = &s.buf { enc.copy_buffer_to_buffer(b, 0, &self.st[0], 0, s.bytes); }
        self.queue.submit([enc.finish()]);
        if let Some(a) = &s.air { self.restore_air(a); }
        self.after_restore(s.hw, s.group_seq);
    }
    /// 파일에서 읽은 입자 상태(입자당 vec4 8개)를 통째로 넣는다. 공기 등은 비운다
    pub fn load_state(&mut self, data: &[[f32; 4]], group_seq: f32) {
        self.reset();
        let hw = ((data.len() / 8) as u32).min(NP);
        // 예전 판에서 일시정지 중 그린 획에 도구를 쓰면 결합을 맺기 전에 통째로 '깨짐'이 된 채 고정돼 저장됐다(어두운 강철, 탄이 겹쳐 지나감).
        // 덩어리 번호가 있고 고정된 채 결합이 하나도 없는 깨진 고체는 그렇게 생긴 것이니, 새 입자처럼 되돌려 첫 단계에 같은 덩어리 이웃과 다시 결합하게 한다
        let mut data = data[..hw as usize * 8].to_vec();
        for p in data.chunks_mut(8) {
            let t = p[1][0].round() as usize; let fl = p[2][1] as i32;
            let solid = t > 0 && t < self.db.mats.len() && self.db.mats[t].kind == K_SOLID && !self.db.mats[t].pin;
            let nob = p[3].iter().chain(p[4].iter()).all(|&b| b < 0.5);
            if solid && p[2][0] > 0.5 && fl & (F_PIN | F_BROKEN) == (F_PIN | F_BROKEN) && nob { p[2][1] = ((fl & !F_BROKEN) | F_FRESH) as f32; }
        }
        if hw > 0 { self.queue.write_buffer(&self.st[0], 0, bytemuck::cast_slice(&data)); }
        self.after_restore(hw, group_seq);
    }
    fn after_restore(&mut self, hw: u32, group_seq: f32) {
        self.high_water = hw;
        self.free_list.clear(); self.in_free.fill(false);
        self.spawned_at[..hw as usize].fill(0); self.spawned_at[hw as usize..].fill(u64::MAX);
        self.relab_on = false; self.relab_quiet = false; self.relab_cpu.clear(); self.merged.clear(); self.pending_rb = None; self.fiss_clear = true;
        self.launch = None; self.rel = None; self.booms.clear(); self.vcap_frame = 0;
        self.group_seq = self.group_seq.max(group_seq);
        if hw == 0 { self.rb.data.iter_mut().for_each(|v| *v = [0.0; 4]); self.rb.n = 0; self.rb.alive = 0; self.rb.moving = 0; }
        self.read_sync();
        // 되돌린 상태: 잠자기 장부를 비우고 사건으로 쳐서(정지 화면 건너뛰기 해제) 다시 판정하게, 덩어리 번호 최댓값은 읽은 상태에서
        let mut enc = self.device.create_command_encoder(&Default::default()); enc.clear_buffer(&self.slp, 0, None); self.queue.submit([enc.finish()]);
        self.ev_frame = self.frame_no + 1; self.ev_all = self.ev_frame;
        self.gmax = (0..self.rb.n).map(|k| self.rb.data[k * 8 + 2][0]).fold(self.group_seq, f32::max);
        self.drop_plate_state();
    }
    /// 되돌리기·불러오기 뒤: 판 휨 장부(판 입자 목록·조준한 덩어리)는 지금 입자와 안 맞으니 비우고, 읽어 온 판 입자(F_LSM)는 잠든 판처럼
    /// 지금 모양 그대로 강체 덩어리로 되돌린다 (mpm.wgsl 잠들기와 같게: 표시 빼고 쉼 자리 = 지금 자리). 남겨 두면 판 계산이 안 도는 판 입자가
    /// 강체 맞춤도 안 받아 흐물거린다. UNDO_PLATE_OLD=1이면 예전(장부·표시 그대로)
    fn drop_plate_state(&mut self) {
        if std::env::var("UNDO_PLATE_OLD").is_ok() { return; }
        self.lsm.reset(); self.mpm.reset(); self.lsm_done.clear(); self.struck.clear(); self.mpm_part.clear(); self.plate_parent.clear(); self.plate_quiet = (0, 0.0); self.plate_rest_ref.clear(); self.plate_rest_pend = None; self.aimed.clear(); self.crater.clear(); self.crater_ax.clear();
        let mut n = 0; self.lsm_was.clear();
        for s in 0..self.rb.n {
            let r = self.rb.data[s * 8 + 2]; let fl = r[1] as i32;
            if self.rb.data[s * 8 + 1][0] < 0.5 || fl & F_LSM == 0 { continue; }
            let p = self.rb.data[s * 8];
            self.queue.write_buffer(&self.st[0], (s * 128 + 32) as u64, bytemuck::cast_slice(&[r[0], (fl & !F_LSM) as f32, r[2], r[3]]));
            self.queue.write_buffer(&self.st[0], (s * 128 + 112) as u64, bytemuck::cast_slice(&[p[0], p[1], 0.0f32, 0.0]));
            self.rb.data[s * 8 + 2][1] = (fl & !F_LSM) as f32; n += 1; self.lsm_was.insert(s);
        }
        if n > 0 && std::env::var("PLATE_DBG").is_ok() { eprintln!("되돌리기: 판 입자 {n}개를 강체로"); }
        // 큰 구조 둘레를 판 입자로 바꾼 뒤 찍은 상태로 되돌리면 그 고리는 판 덩어리 번호로 따로 남아 핀 없는 덩어리가 된다(노트북 3차 H: 고리 68입자가
        // 따로 떨어져 다음 탄에 구멍 사이 조각이 기욺). 판 잠잠 되돌림(plate_rest)과 같게 고리 입자를 6칸 안 가장 큰 이웃 강체 덩어리로 붙이고
        // F_FRESH로 결합을 다시 맺는다(멀리 찢겨 나간 조각은 결합을 못 맺어 find_splits가 다시 뗀다). 붙을 덩어리가 쉼 자세에서 움직였으면 안 함.
        // DROP_PLATE_JOIN=0이면 예전
        if n == 0 || !std::env::var("DROP_PLATE_JOIN").map(|v| v != "0").unwrap_or(true) { return; }
        let lim = self.rb.n.min(self.rb.data.len() / 8); let d = &self.rb.data;
        let mut size: std::collections::HashMap<i64, usize> = Default::default(); let mut moved: std::collections::HashMap<i64, f32> = Default::default();
        for s in 0..lim { let r = d[s * 8 + 2]; if d[s * 8 + 1][0] < 0.5 || r[0] < 0.5 { continue; } let g = r[0].round() as i64; *size.entry(g).or_default() += 1;
            let (a, b) = (d[s * 8], d[s * 8 + 7]); let m = moved.entry(g).or_default(); *m = m.max((a[0] - b[0]).abs().max((a[1] - b[1]).abs())); }
        let was: Vec<usize> = (0..lim).filter(|&s| d[s * 8 + 1][0] > 0.5 && d[s * 8 + 2][0] > 0.5 && self.lsm_was.contains(&s)).collect();
        let mut cell: std::collections::HashMap<(i32, i32), Vec<usize>> = Default::default();
        for s in 0..lim { let r = d[s * 8 + 2]; if d[s * 8 + 1][0] < 0.5 || r[0] < 0.5 || self.lsm_was.contains(&s) || self.db.mats[d[s * 8 + 1][0] as usize].kind != K_SOLID { continue; } let p = d[s * 8]; cell.entry((p[0].floor() as i32, p[1].floor() as i32)).or_default().push(s); }
        let mut by_g: std::collections::HashMap<i64, Vec<usize>> = Default::default(); for &s in &was { by_g.entry(d[s * 8 + 2][0].round() as i64).or_default().push(s); }
        let mut nj = 0; let mut log = Vec::new(); let mut upd: Vec<(usize, f32)> = Vec::new();
        for (g, ms) in by_g {
            // 이 고리 6칸 안에 닿는 덩어리 중 가장 큰 것
            let mut best: Option<(usize, i64)> = None;
            for &s in &ms { let p = d[s * 8]; let (cx, cy) = (p[0].floor() as i32, p[1].floor() as i32);
                for dy in -6..=6 { for dx in -6..=6 { if let Some(v) = cell.get(&(cx + dx, cy + dy)) { for &j in v { let gj = d[j * 8 + 2][0].round() as i64; if gj == g { continue; }
                    let n = size.get(&gj).copied().unwrap_or(0); if best.is_none_or(|b| n > b.0) { best = Some((n, gj)); } } } } } }
            let Some((bn, to)) = best else { continue; };
            if bn <= ms.len() || moved.get(&to).copied().unwrap_or(0.0) > 0.05 { log.push((g, to, 0)); continue; }
            let mut k = 0;
            for &s in &ms { let r = d[s * 8 + 2]; let fl = (r[1] as i32) | F_FRESH;
                self.queue.write_buffer(&self.st[0], (s * 128 + 32) as u64, bytemuck::cast_slice(&[to as f32, fl as f32, r[2], r[3]])); k += 1; }
            for &s in &ms { upd.push((s, to as f32)); }
            nj += k; log.push((g, to, k));
        }
        for (s, to) in upd { self.rb.data[s * 8 + 2][0] = to; self.rb.data[s * 8 + 2][1] = ((self.rb.data[s * 8 + 2][1] as i32) | F_FRESH) as f32; }
        if std::env::var("PLATE_DBG").is_ok() { eprintln!("되돌리기: 판이던 입자 {nj}개를 이웃 덩어리에 다시 붙임 (판 덩어리, 붙을 덩어리, 입자) {log:?}"); }
    }

    /// 읽어 온 상태에서 한 칸에 있는 입자 (고체 우선)
    pub fn particle_at(&self, x: f32, y: f32) -> Option<usize> {
        let mut best: Option<(usize, f32)> = None;
        for s in 0..self.rb.n {
            let q = self.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
            let p = self.rb.data[s * 8];
            let d = (p[0] - x).powi(2) + (p[1] - y).powi(2);
            if d < 1.0 && best.is_none_or(|(_, bd)| d < bd) { best = Some((s, d)); }
        }
        best.map(|b| b.0)
    }
}

fn clear_tex(enc: &mut wgpu::CommandEncoder, v: &wgpu::TextureView) { drop(begin(enc, &[v], true)); }

fn begin<'a>(enc: &'a mut wgpu::CommandEncoder, views: &[&wgpu::TextureView], clear: bool) -> wgpu::RenderPass<'a> {
    let atts: Vec<Option<wgpu::RenderPassColorAttachment>> = views.iter().map(|v| Some(wgpu::RenderPassColorAttachment {
        view: v, depth_slice: None, resolve_target: None,
        ops: wgpu::Operations { load: if clear { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) } else { wgpu::LoadOp::Load }, store: wgpu::StoreOp::Store },
    })).collect();
    enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: None, color_attachments: &atts, depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None, multiview_mask: None }).forget_lifetime()
}

/// 세부 단계 기록에 필요한 이 묶음의 설정 (rec_subs)
struct SubCtx { idle: bool, air_n: Vec<u32>, old_clr: bool, ncell: u32, nv: u32, wg: u32, freeze: bool, do_gas: bool, do_armor: bool, split_pass: bool, do_fx: bool, do_world: bool, do_circ: bool, do_splat: bool, do_pg: bool, booms: bool, clear_blast: bool, pdt: f32, vlast: usize }
impl SubCtx { fn wg2(&self, n: u32) -> (u32, u32) { if n > 65535 { (65535u32, n.div_ceil(65535)) } else { (n.max(1), 1u32) } } }
/// 기록 스레드 하나가 맡을 최소 세부 단계 수 (적으면 스레드 띄우는 값이 더 든다)
const PAR_REC_MIN: usize = 12;
fn par_rec_threads() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| match std::env::var("PAR_REC").ok().and_then(|v| v.parse::<usize>().ok()) {
        Some(n) => n.max(1),
        None => std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).saturating_sub(1).clamp(1, 4),
    })
}
/// 여러 스레드가 세부 단계 명령을 나눠 기록할 때 엔진을 읽기 전용으로 나눠 준다.
/// Engine에는 시험용 RefCell·Cell(armor notes, mpm last_iters)이 있어 Sync가 아니지만, rec_subs는 그것들을 건드리지 않고
/// 단계마다 바뀌는 두 표시(lsm.conv_on, joint.dirty)는 원자 변수다. 기록하는 동안 주 스레드는 thread::scope에서 기다린다.
struct ShareEng<'a>(&'a Engine);
unsafe impl Sync for ShareEng<'_> {}

/// 빠른 입자가 한 세부 단계에 움직이는 칸 상한 (기본 0.5칸). 시험 SPLIT_CELL=0.25 등
/// TOUCH_CELL 기본 0.4칸: 0.25칸은 맞는 프레임 +24~38%(노트북)·포탄 800 30° 양끝고정 8칸이 박힘. 0.4칸이면 실시간 강철막대 400 열 비율 1.10→1.01, pen_suite 14/14
fn touch_split() -> bool { std::env::var("TOUCH_SPLIT").map(|v| v != "0").unwrap_or(false) }
fn touch_cell() -> f32 { std::env::var("TOUCH_CELL").ok().and_then(|v| v.parse::<f32>().ok()).filter(|v| *v > 0.05).unwrap_or(0.4) }
fn touch_hold() -> u64 { std::env::var("TOUCH_HOLD").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(2) }
fn split_cell() -> f32 { std::env::var("SPLIT_CELL").ok().and_then(|v| v.parse::<f32>().ok()).filter(|v| *v > 0.05).unwrap_or(0.5) }
/// 액체 흐름 시험 (LIQ_FLOW=1, pad3 256): U자관처럼 압력 차로 흘러야 할 물이 고른 격자 쌓임에 걸려 멈추는 것을 푼다
pub fn liq_flow() -> bool { std::env::var("LIQ_FLOW").map(|v| v != "0").unwrap_or(false) }

/// HE_GASV=0: 고폭약 생성 가스 알갱이 속도로는 세부 단계를 쪼개지 않음 (화약 가스처럼 vsig만)
pub fn he_gasv() -> bool { static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("HE_GASV").map(|v| v != "0").unwrap_or(true)) }
/// PSMOKE_SPLIT=1: 화약·폭약 연기(F_PSMOKE) 빠르기로도 세부 단계를 쪼갬 (예전)
pub fn psmoke_nosplit() -> bool { static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("PSMOKE_SPLIT").is_err()) }
/// HE_BUDGET: 고폭약이 터지는 동안 한 프레임 세부 단계 예산(기본 세부 단계의 배수, 기본 8. 32면 예전과 같음)
pub fn he_budget() -> usize { static V: std::sync::OnceLock<usize> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("HE_BUDGET").ok().and_then(|v| v.parse().ok()).unwrap_or(8)) }
