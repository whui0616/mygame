// 불·빛: 불꽃, 불씨, 산소 마당, 플라스마, 번개, 빛 입자(반사·굴절·레이저), 빛 번짐, 잔상, 산소 보기.
// 다른 작업과 겹치지 않게 엔진 바깥 모듈로 둔다. 엔진은 세부 단계마다 `substep`, 프레임 끝에 `frame_end`,
// 그리기 끝에 `post`만 부르고, CPU 쪽 일(레이저 발사, 타는 면의 불꽃, 번개 경로)은 `tick`·`bolt`가 한다.
use crate::engine::{Boom, Engine, SpawnOpt};
use crate::mats::{Cat, CatItem, Mat, MatDb, Tool, K_FIRE, K_POWDER, K_SOLID};
use bytemuck::{Pod, Zeroable};
use eframe::wgpu;

const RF: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const T8: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub const MAX_SUB: usize = crate::engine::MAX_SUB;
const MAX_SEG: usize = 512;
/// 빛의 빠르기 (칸 / 세부 단계)
pub const LIGHT_C: f32 = 1.0;
/// 타는 입자 하나가 연료를 다 태우는 동안 내는 불꽃 입자 수 (불꽃은 연소 기체: 연료 질량을 넘지 않게 1 이하)
pub const FLAMES_PER_FUEL: f32 = 1.0;
/// 타는 고체·가루의 열전도 계수 상한 (세부단계당 이웃과 주고받는 비율)
pub const FUEL_COND: f32 = 0.0005;

// ---- 재질 추가 (네이티브 전용, 웹판 재질 표 뒤에 붙인다)
struct Row { kind: u32, mass: f32, hp: f32, cond: f32, grav: f32, drag: f32, t0: f32, c: [u8; 3], v: f32, elec: bool, pin: bool, re: f32, fr: f32 }
fn row(r: &Row) -> Vec<f32> {
    let mut d = vec![0.0f32; 48];
    let st = if r.kind == K_SOLID { 0.45 } else { 0.0 };
    d[0..4].copy_from_slice(&[r.kind as f32, r.mass, r.hp, st]);
    d[4..8].copy_from_slice(&[0.0, (r.cond * 0.45).min(0.12), r.re, r.fr]);
    d[12..16].copy_from_slice(&[0.0, 0.0, 0.0, if r.elec { 1.0 } else { 0.0 }]);
    d[16..20].copy_from_slice(&[0.0, r.grav, r.drag, 0.0]);
    d[20..24].copy_from_slice(&[r.t0, -99999.0, 0.0, 1.0]);
    d[24..28].copy_from_slice(&[r.c[0] as f32, r.c[1] as f32, r.c[2] as f32, r.v]);
    d[28..32].copy_from_slice(&[0.0, if r.pin { 1.0 } else { 0.0 }, 0.0, 0.0]);
    d[36..40].copy_from_slice(&[0.0, if r.kind >= 4 { 0.0 } else { r.mass.min(25.0) * 0.03 }, if r.kind == K_SOLID { 0.01 } else { 0.0 }, 0.0]);
    d[44..48].copy_from_slice(&[0.0, 0.0, 1e9, 0.0]);
    d
}

pub fn extend_mats(db: &mut MatDb) {
    if db.ids.contains_key("PHOTON") { return; }
    // 타는 고체·가루(나무, 석탄, 톱밥 등)는 열을 아주 못 전한다 (나무 0.12 W/m·K, 강철의 1/400).
    // 표의 값(나무 0.018)은 강철(0.099)과 5배 차이뿐이라, 탄 연료의 열로만 타게 하면 그 열이 차가운 이웃으로 금세 빠져 불이 안 붙고,
    // 반대로 뜨거운 것이 닿으면 덩어리 전체가 고르게 달아오른다. 타는 면만 뜨겁고 불이 이웃으로 천천히 번지게 낮춘다.
    for m in 1..db.mats.len() {
        let w = db.mtw * 4;
        let (burn_t, kind) = (db.table[m * w + 2 * 4 + 3], db.mats[m].kind);
        if burn_t > 0.0 && (1..=2).contains(&kind) { let c = &mut db.table[m * w + 4 + 1]; *c = c.min(FUEL_COND); }
    }
    let add = |db: &mut MatDb, key: &str, name: &str, desc: &str, r: Row| {
        let id = db.mats.len();
        assert_eq!(db.table.len(), id * db.mtw * 4);
        db.table.extend(row(&r));
        db.mats.push(Mat { id, name: name.into(), desc: desc.into(), kind: r.kind, c: r.c, sym: None, z: None, iso: false, pin: r.pin, hp: r.hp, t0: r.t0 });
        db.ids.insert(key.into(), id);
        id
    };
    let ember = add(db, "EMBER", "불씨", "불꽃에서 튀는 뜨거운 숯 조각. 스스로 빛을 내며(흑체 복사) 식고, 뜨거울 때는 더운 공기에 실려 떠올라요. 탈 것에 떨어지면 불을 옮겨요.",
        Row { kind: K_POWDER, mass: 0.3, hp: 1.0, cond: 0.06, grav: 1.0, drag: 0.03, t0: 1050.0, c: [255, 150, 60], v: 20.0, elec: false, pin: false, re: 0.08, fr: 0.65 });
    let plasma = add(db, "PLASMA", "플라스마", "수천 도로 이온화된 기체. 전기가 통하고 닿는 것을 순식간에 달궈요. 기체를 5000°C 넘게 달궈도 생겨요. 빠르게 식으면 불꽃이 돼요.",
        Row { kind: K_FIRE, mass: 0.05, hp: 1.0, cond: 0.3, grav: -0.7, drag: 0.1, t0: 8000.0, c: [190, 160, 255], v: 10.0, elec: true, pin: false, re: 0.3, fr: 0.0 });
    let photon = add(db, "PHOTON", "빛", "빛 입자. 곧게 날아가다 금속에서 반사되고, 유리·물·얼음·다이아몬드에서 굴절해요(색마다 꺾이는 정도가 달라 무지개가 생겨요). 나머지에 닿으면 흡수되어 열이 돼요.",
        Row { kind: K_FIRE, mass: 0.0, hp: 1.0, cond: 0.0, grav: 0.0, drag: 0.0, t0: 550.0, c: [255, 255, 240], v: 0.0, elec: false, pin: false, re: 0.0, fr: 0.0 });
    let laser = add(db, "LASER", "레이저", "한 가지 색의 빛 입자를 한 방향으로 계속 쏘아요. 방향과 색은 그리기 전에 고르세요. 고정돼요.",
        Row { kind: K_SOLID, mass: 40.0, hp: 1e6, cond: 0.02, grav: 1.0, drag: 0.0006, t0: 22.0, c: [200, 40, 70], v: 6.0, elec: false, pin: true, re: 0.2, fr: 0.5 });
    db.tools.insert("bolt".into(), Tool { name: "번개".into(), c: [200, 190, 255], desc: "누른 곳에서 아래로 번개가 쳐요. 지나는 길의 공기는 플라스마가 되고, 맞은 곳은 달궈지고 전기가 흘러요. 천둥 압력파가 퍼져요.".into(), brush: false });
    let tesla = add(db, "TESLA", "테슬라 코일", "높은 전압(기본 40만 V)이 걸린 고정 단자. 공기의 절연 파괴 세기(긴 불꽃 약 0.5 MV/m)를 넘는 거리 안에 물체가 있으면 그쪽으로 불꽃이 튀어요(전도체·높은 것으로 잘 튐). 기압이 낮거나 공기가 뜨거우면(밀도가 낮으면) 더 멀리 튀고, 닿을 것이 없으면 짧은 가지 방전만 나요. 불꽃 길의 공기는 플라스마가 되고, 맞은 전도체에 전기가 흘러요.",
        Row { kind: K_SOLID, mass: 40.0, hp: 1e6, cond: 0.3, grav: 1.0, drag: 0.0, t0: 22.0, c: [120, 200, 255], v: 6.0, elec: false, pin: true, re: 0.2, fr: 0.5 });
    let mut items: Vec<CatItem> = Vec::new();
    let m = |id: usize| CatItem { m: Some(id), t: None };
    for k in ["FIRE"] { items.push(m(db.ids[k])); }
    items.push(m(ember));
    for k in ["SMOKE"] { items.push(m(db.ids[k])); }
    items.push(m(plasma));
    items.push(CatItem { m: None, t: Some("bolt".into()) });
    items.push(CatItem { m: None, t: Some("fire".into()) });
    items.push(m(photon)); items.push(m(laser)); items.push(m(tesla));
    for k in ["GLASS", "WATER", "ICE", "STEEL", "WOOD", "COAL", "OIL", "THERMITE"] { if let Some(&id) = db.ids.get(k) { items.push(m(id)); } }
    for k in ["DIAMOND", "MG", "O"] { if let Some(&id) = db.el.get(k) { items.push(m(id)); } }
    let at = db.cats.iter().position(|c| c.name.contains("기체")).map(|p| p + 1).unwrap_or(db.cats.len());
    db.cats.insert(at, Cat { name: "불과 빛".into(), items });
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct FxU { sub: f32, step: i32, seed: f32, flags: i32, nbolt: i32, amb: f32, count: u32, c: f32, aw: i32, ah: i32, dt: f32, p1: f32, vcap: f32, pad: [f32; 3] }
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct OU { aw: i32, ah: i32, d: f32, k: f32 }
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct PostU { canvas: [f32; 2], streak: f32, flash: f32, nseg: u32, aw: i32, ah: i32, bloom_k: f32, decay: f32, time: f32, q: [f32; 2] }

struct Tex { view: wgpu::TextureView }
fn mk_tex(d: &wgpu::Device, w: u32, h: u32, f: wgpu::TextureFormat, label: &str) -> Tex {
    let tex = d.create_texture(&wgpu::TextureDescriptor {
        label: Some(label), size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1,
        dimension: wgpu::TextureDimension::D2, format: f,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[],
    });
    Tex { view: tex.create_view(&Default::default()) }
}
fn bge(b: u32, r: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: b, resource: r } }

/// 엔진이 가진 자원 중 불·빛이 쓰는 것
pub struct Shared<'a> {
    pub consts: &'a str,
    pub mat_buf: &'a wgpu::Buffer, pub st0: &'a wgpu::Buffer, pub grid: &'a wgpu::Buffer,
    pub air0: &'a wgpu::TextureView, pub faces: &'a wgpu::Buffer, pub target: &'a wgpu::TextureView,
    pub w: u32, pub h: u32, pub aw: u32, pub ah: u32, pub tw: u32, pub th: u32,
}

pub struct Fx {
    queue: wgpu::Queue,
    aw: u32, ah: u32, w: u32, h: u32, tw: u32, th: u32,
    fx_u: wgpu::Buffer, fx_stride: u64, o2_u: wgpu::Buffer, post_u: wgpu::Buffer,
    o2: [wgpu::Buffer; 2], cons: wgpu::Buffer, occ: wgpu::Buffer, energy: wgpu::Buffer, bolt_buf: wgpu::Buffer, seg_buf: wgpu::Buffer,
    p_fx: wgpu::ComputePipeline, g_fx: Vec<[wgpu::BindGroup; 2]>,
    p_o2: wgpu::ComputePipeline, g_o2: [wgpu::BindGroup; 2],
    p_part: wgpu::RenderPipeline, g_part: wgpu::BindGroup, p_smoke: wgpu::RenderPipeline, g_smoke: wgpu::BindGroup,
    p_seg: wgpu::RenderPipeline, g_seg: wgpu::BindGroup,
    p_flash: wgpu::RenderPipeline, g_flash: wgpu::BindGroup,
    p_bright: wgpu::RenderPipeline, g_bright: wgpu::BindGroup,
    p_blurh: wgpu::RenderPipeline, g_blurh: wgpu::BindGroup,
    p_blurv: wgpu::RenderPipeline, g_blurv: wgpu::BindGroup,
    p_bloom: wgpu::RenderPipeline, g_bloom: wgpu::BindGroup,
    p_trail: wgpu::RenderPipeline, g_trail: [wgpu::BindGroup; 2],
    p_copy: wgpu::RenderPipeline, g_copy: [wgpu::BindGroup; 2],
    p_o2v: wgpu::RenderPipeline, g_o2v: [wgpu::BindGroup; 2],
    bloom_a: Tex, bloom_b: Tex, trail: [Tex; 2], trail_cur: usize, trail_fresh: bool,
    o2_cur: usize,
    // CPU 쪽 상태
    pub bloom: bool,
    pub laser_dir: i32,
    pub laser_nm: f32,
    pub flash: f32,
    bolt_pending: Vec<[f32; 4]>,
    /// 테슬라 코일 불꽃 선분 (번개 뒤에 붙여 GPU로: 기체는 플라스마, 고체는 조금만 데우고 전도체에 전기)
    arc_pending: Vec<[f32; 4]>,
    /// 테슬라 코일 단자(덩어리마다 가장 위 칸)와 다음 불꽃까지 남은 프레임
    teslas: Vec<(f32, f32)>, tesla_next: f32,
    /// 게임 시간 누계(초): 엔진이 세부 단계를 돌린 만큼 더한다 (일시정지면 안 늘고 슬로모션이면 느리게)
    pub game_s: f32,
    segs: Vec<([f32; 4], f32, f32)>, // 선분, 세기, 폭
    emitters: Vec<(f32, f32, i32, f32)>,
    last_rb: u64,
    /// 지난 읽기 때 타던 입자: 칸 → (재질, 남은 연료)
    burn_prev: std::collections::HashMap<u32, (u32, f32)>,
    /// FLASH_BURN: 지난 읽기 때 가루가 이미 탄 입자(F_FLASH)와, 그린 섬광 (x, y, 연소열 J, 지난 시뮬레이션 시간 s)
    flash_prev: std::collections::HashSet<u32>, dust: Vec<(f32, f32, f32, f32, u32)>,
    /// FINE_SPARK(화면만, 기본 끔): 판 뒤로 튄 뜨거운 금속 조각(1칸 = 1 cm) 하나가 실제로는 mm 크기 파편 여럿이다. 그 잔 파편을 빛나는 줄로 그린다
    /// (x0, y0, 방향 x, 방향 y, 처음 속도 칸/s, 공기 감속 k 1/칸, 지난 시간 s, 온도 °C). 물리 입자가 아니라 질량·운동량·에너지에 안 들어감
    spark_prev: std::collections::HashSet<u32>, sparks: Vec<[f32; 9]>, spark_fs: f32,
    /// 검사용 누계: 탄 연료(입자 개수 단위)와 그 연료로 만든 불꽃 입자 수
    pub fuel_burned: f64, pub flames_made: u64,
    /// 검사용 누계: 테슬라 불꽃 수, 물체에 닿은 수, 닿은 불꽃 길이 합(칸), 마지막 도달 거리(칸)
    pub arcs: u64, pub arc_hits: u64, pub arc_len_sum: f64, pub arc_reach: f32,
    rng: u64,
    bolt_cool: u32,
    nbolt_now: i32,
}

impl Fx {
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, s: Shared<'_>) -> Self {
        let module = |name: &str, src: &str| d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(name), source: wgpu::ShaderSource::Wgsl(format!("{}\n{src}", s.consts).into()) });
        let m_fx = module("fx", include_str!("shaders/fx.wgsl"));
        let m_o2 = module("o2", include_str!("shaders/o2.wgsl"));
        let m_draw = module("fxdraw", &include_str!("shaders/fxdraw.wgsl").replace("ri(MT(om, 0).x) <= 3)", if std::env::var("PLASMA_OLD").is_ok() { "ri(MT(om, 0).x) <= -99)" } else { "ri(MT(om, 0).x) <= 3)" }).replace("ri(MT(0, 0).x) > -99)", if std::env::var("PLASMA_OLD").is_ok() { "ri(MT(0, 0).x) < -99)" } else { "ri(MT(0, 0).x) > -99)" }));   // PLASMA_OLD=1: 금속 플라스마도 예전 보라 긴 줄
        let buf = |label: &str, size: u64, usage: wgpu::BufferUsages| d.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false });
        let su = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let uu = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
        let align = d.limits().min_uniform_buffer_offset_alignment as u64;
        let fx_stride = (std::mem::size_of::<FxU>() as u64).div_ceil(align) * align;
        let fx_u = buf("fx_u", fx_stride * MAX_SUB as u64, uu);
        let o2_u = buf("o2_u", 16, uu);
        let post_u = buf("post_u", std::mem::size_of::<PostU>() as u64, uu);
        let na = (s.aw * s.ah) as u64;
        let o2 = [buf("o2a", na * 4, su | wgpu::BufferUsages::COPY_SRC), buf("o2b", na * 4, su | wgpu::BufferUsages::COPY_SRC)];
        let cons = buf("cons", na * 4, su);
        let occ = buf("occ", na * 4, su);
        let energy = buf("energy", (s.w * s.h) as u64 * 4, su);
        let bolt_buf = buf("bolts", 128 * 16, su);
        let seg_buf = buf("segs", MAX_SEG as u64 * 32, su);
        let (qw, qh) = (s.tw / 4, s.th / 4);
        let bloom_a = mk_tex(d, qw, qh, RF, "bloomA");
        let bloom_b = mk_tex(d, qw, qh, RF, "bloomB");
        let trail = [mk_tex(d, s.tw, s.th, T8, "trail0"), mk_tex(d, s.tw, s.th, T8, "trail1")];
        let lin = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("fxlin"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge, address_mode_v: wgpu::AddressMode::ClampToEdge, ..Default::default()
        });

        let cp = |m: &wgpu::ShaderModule, ep: &str| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(ep), layout: None, module: m, entry_point: Some(ep), compilation_options: Default::default(), cache: None });
        let add = Some(wgpu::BlendState { color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add }, alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add } });
        let rp = |vs: &str, fs: &str, f: wgpu::TextureFormat, blend: Option<wgpu::BlendState>| d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(fs), layout: None,
            vertex: wgpu::VertexState { module: &m_draw, entry_point: Some(vs), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState { module: &m_draw, entry_point: Some(fs), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: f, blend, write_mask: wgpu::ColorWrites::ALL })] }),
            primitive: Default::default(), depth_stencil: None, multisample: Default::default(), multiview_mask: None, cache: None,
        });
        let p_fx = cp(&m_fx, "main");
        let p_o2 = cp(&m_o2, "o2step");
        let p_part = rp("vs_part", "fs_part", T8, add);
        let premul = Some(wgpu::BlendState { color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add }, alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add } });
        let p_smoke = rp("vs_smoke", "fs_smoke", T8, premul);
        let p_seg = rp("vs_seg", "fs_seg", T8, add);
        let p_flash = rp("vs_full", "fs_flash", T8, add);
        let p_bright = rp("vs_full", "fs_bright", RF, None);
        let p_blurh = rp("vs_full", "fs_blurh", RF, None);
        let p_blurv = rp("vs_full", "fs_blurv", RF, None);
        let p_bloom = rp("vs_full", "fs_bloom", T8, add);
        let p_trail = rp("vs_full", "fs_trail", T8, None);
        let p_copy = rp("vs_full", "fs_copy", T8, None);
        let p_o2v = rp("vs_full", "fs_o2", T8, Some(wgpu::BlendState::ALPHA_BLENDING));

        use wgpu::BindingResource as BR;
        let bg = |p: &wgpu::BindGroupLayout, e: &[wgpu::BindGroupEntry]| d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: p, entries: e });
        fn ub(b: &wgpu::Buffer, off: u64, size: u64) -> wgpu::BindingResource<'_> { wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: b, offset: off, size: std::num::NonZeroU64::new(size) }) }
        let l_fx = p_fx.get_bind_group_layout(0);
        let g_fx: Vec<[wgpu::BindGroup; 2]> = (0..MAX_SUB).map(|k| [0, 1].map(|o| bg(&l_fx, &[
            bge(0, s.mat_buf.as_entire_binding()), bge(1, s.st0.as_entire_binding()), bge(2, s.grid.as_entire_binding()), bge(3, o2[o].as_entire_binding()),
            bge(4, cons.as_entire_binding()), bge(5, occ.as_entire_binding()), bge(6, energy.as_entire_binding()), bge(7, bolt_buf.as_entire_binding()),
            bge(8, ub(&fx_u, k as u64 * fx_stride, std::mem::size_of::<FxU>() as u64)),
        ]))).collect();
        let l_o2 = p_o2.get_bind_group_layout(0);
        let g_o2 = [0, 1].map(|o| bg(&l_o2, &[bge(0, o2[o].as_entire_binding()), bge(1, o2[1 - o].as_entire_binding()), bge(2, cons.as_entire_binding()), bge(3, occ.as_entire_binding()), bge(4, BR::TextureView(s.air0)), bge(5, o2_u.as_entire_binding()), bge(6, s.faces.as_entire_binding())]));
        let g_part = bg(&p_part.get_bind_group_layout(0), &[bge(0, s.mat_buf.as_entire_binding()), bge(1, s.st0.as_entire_binding()), bge(5, post_u.as_entire_binding())]);
        let g_smoke = bg(&p_smoke.get_bind_group_layout(0), &[bge(1, s.st0.as_entire_binding())]);
        let g_seg = bg(&p_seg.get_bind_group_layout(0), &[bge(2, seg_buf.as_entire_binding())]);
        let g_flash = bg(&p_flash.get_bind_group_layout(0), &[bge(5, post_u.as_entire_binding())]);
        let tex2 = |p: &wgpu::RenderPipeline, a: &wgpu::TextureView| bg(&p.get_bind_group_layout(0), &[bge(4, BR::Sampler(&lin)), bge(5, post_u.as_entire_binding()), bge(6, BR::TextureView(a))]);
        let g_bright = tex2(&p_bright, s.target);
        let g_blurh = tex2(&p_blurh, &bloom_a.view);
        let g_blurv = tex2(&p_blurv, &bloom_b.view);
        let g_bloom = tex2(&p_bloom, &bloom_a.view);
        let g_trail = [0, 1].map(|c| bg(&p_trail.get_bind_group_layout(0), &[bge(4, BR::Sampler(&lin)), bge(5, post_u.as_entire_binding()), bge(6, BR::TextureView(s.target)), bge(7, BR::TextureView(&trail[c].view))]));
        let g_copy = [0, 1].map(|n| tex2(&p_copy, &trail[n].view));
        let g_o2v = [0, 1].map(|o| bg(&p_o2v.get_bind_group_layout(0), &[bge(3, o2[o].as_entire_binding()), bge(5, post_u.as_entire_binding())]));

        let mut fx = Fx {
            queue: q.clone(), aw: s.aw, ah: s.ah, w: s.w, h: s.h, tw: s.tw, th: s.th,
            fx_u, fx_stride, o2_u, post_u, o2, cons, occ, energy, bolt_buf, seg_buf,
            p_fx, g_fx, p_o2, g_o2, p_part, g_part, p_smoke, g_smoke, p_seg, g_seg, p_flash, g_flash, p_bright, g_bright, p_blurh, g_blurh, p_blurv, g_blurv,
            p_bloom, g_bloom, p_trail, g_trail, p_copy, g_copy, p_o2v, g_o2v,
            bloom_a, bloom_b, trail, trail_cur: 0, trail_fresh: true, o2_cur: 0,
            bloom: true, laser_dir: 0, laser_nm: 650.0, flash: 0.0,
            bolt_pending: Vec::new(), arc_pending: Vec::new(), teslas: Vec::new(), tesla_next: 0.0, game_s: 0.0, segs: Vec::new(), emitters: Vec::new(), last_rb: u64::MAX, burn_prev: Default::default(), spark_prev: Default::default(), sparks: Vec::new(), spark_fs: 0.0, flash_prev: Default::default(), dust: Vec::new(), fuel_burned: 0.0, flames_made: 0, arcs: 0, arc_hits: 0, arc_len_sum: 0.0, arc_reach: 0.0, rng: 0x2545F4914F6CDD1D, bolt_cool: 0, nbolt_now: 0,
        };
        fx.reset();
        fx
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13; self.rng ^= self.rng >> 7; self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }

    /// 되돌리기용: 공기 칸 산소 버퍼 두 장과 지금 쓰는 쪽
    pub fn o2_bufs(&self) -> [&wgpu::Buffer; 2] { [&self.o2[0], &self.o2[1]] }
    pub fn o2_cur(&self) -> usize { self.o2_cur }
    pub fn set_o2_cur(&mut self, c: usize) { self.o2_cur = c & 1; }

    pub fn reset(&mut self) {
        let ones = vec![1.0f32; (self.aw * self.ah) as usize];
        for b in &self.o2 { self.queue.write_buffer(b, 0, bytemuck::cast_slice(&ones)); }
        let z = vec![0u32; (self.aw * self.ah) as usize];
        self.queue.write_buffer(&self.cons, 0, bytemuck::cast_slice(&z));
        self.queue.write_buffer(&self.occ, 0, bytemuck::cast_slice(&z));
        self.queue.write_buffer(&self.energy, 0, bytemuck::cast_slice(&vec![0u32; (self.w * self.h) as usize]));
        self.segs.clear(); self.emitters.clear(); self.bolt_pending.clear(); self.arc_pending.clear(); self.teslas.clear(); self.flash = 0.0; self.trail_fresh = true; self.last_rb = u64::MAX; self.burn_prev.clear(); self.spark_prev.clear(); self.sparks.clear(); self.flash_prev.clear(); self.dust.clear();
    }

    /// 한 프레임의 세부 단계 균일값을 미리 쓴다 (엔진 frame 안에서, 세부 단계 계산 전에)
    pub fn prepare(&mut self, enc: &mut wgpu::CommandEncoder, subs: usize, sub: f32, step0: i32, amb: f32, count: u32, freeze: bool, dt: f32, vcap: f32) {
        let mut bytes = vec![0u8; self.fx_stride as usize * subs];
        let nfull = self.bolt_pending.len().min(128);
        let mut all = std::mem::take(&mut self.bolt_pending); all.truncate(nfull);
        all.extend(self.arc_pending.drain(..).take(128 - nfull));
        let nb = all.len();
        if nb > 0 { self.queue.write_buffer(&self.bolt_buf, 0, bytemuck::cast_slice(&all[..nb])); }
        self.nbolt_now = nb as i32;
        for s in 0..subs {
            let flags = (if s == 0 { 1 } else { 0 }) | (if s + 1 == subs { 2 } else { 0 }) | (if freeze { 4 } else { 0 });
            let u = FxU { sub, step: step0 + s as i32 + 1, seed: self.rand() * 100.0, flags, nbolt: if s == 0 { nb as i32 } else { 0 }, amb, count, c: LIGHT_C, aw: self.aw as i32, ah: self.ah as i32, dt: if dt > 0.0 && dt < 1.0 { dt } else { 1.0 }, p1: nfull as f32, vcap, pad: [0.0; 3] };
            let off = s * self.fx_stride as usize;
            bytes[off..off + std::mem::size_of::<FxU>()].copy_from_slice(bytemuck::bytes_of(&u));
        }
        self.queue.write_buffer(&self.fx_u, 0, &bytes);
        enc.clear_buffer(&self.occ, 0, None);
        enc.clear_buffer(&self.energy, 0, None);
    }
    /// 세부 단계 s: 물리(A 버퍼 갱신) 뒤에
    /// 빛 발사구도 번개도 없음 (모두 잠든 장면을 건너뛸 수 있는지 볼 때)
    pub fn quiet(&self) -> bool { self.emitters.is_empty() && self.bolt_pending.is_empty() && self.arc_pending.is_empty() && self.teslas.is_empty() }
    pub fn substep(&self, enc: &mut wgpu::CommandEncoder, s: usize, count: u32) {
        let mut cp = enc.begin_compute_pass(&Default::default());
        cp.set_pipeline(&self.p_fx); cp.set_bind_group(0, &self.g_fx[s][self.o2_cur], &[]); cp.dispatch_workgroups(count.div_ceil(128), 1, 1);
    }
    /// 프레임 끝: 산소 마당 갱신
    pub fn frame_end(&mut self, enc: &mut wgpu::CommandEncoder, subs: usize) {
        let k = 4.0e-5 * 48.0 / subs.max(1) as f32;
        self.queue.write_buffer(&self.o2_u, 0, bytemuck::bytes_of(&OU { aw: self.aw as i32, ah: self.ah as i32, d: 0.2, k }));
        {
            let mut cp = enc.begin_compute_pass(&Default::default());
            cp.set_pipeline(&self.p_o2); cp.set_bind_group(0, &self.g_o2[self.o2_cur], &[]); cp.dispatch_workgroups(self.aw.div_ceil(8), self.ah.div_ceil(8), 1);
        }
        self.o2_cur = 1 - self.o2_cur;
        enc.clear_buffer(&self.cons, 0, None);
    }

    /// 그리기 끝에: 빛 입자·플라스마·번개를 더하고, 잔상(view 7)·빛 번짐·산소 보기(view 8). 분석 보기(2~6)와 입자만 보기(9)는 아무것도 더하지 않는다
    pub fn post(&mut self, d: &wgpu::Device, target: &wgpu::TextureView, view: i32, count: u32, sub: f32, time: f32) {
        // 번개 줄기는 몇 프레임에 걸쳐 사라진다
        for s in self.segs.iter_mut() { s.1 *= 0.72; }
        self.segs.retain(|s| s.1 > 0.03);
        let tau = std::env::var("FLASH_TAU").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.002);
        let nbolt = self.segs.len().min(MAX_SEG);
        let ndust = self.dust.len().min(MAX_SEG - nbolt);
        let nspk = self.sparks.len().min(MAX_SEG - nbolt - ndust);
        let nseg = nbolt + ndust + nspk;
        if nseg > 0 {
            let mut v: Vec<[f32; 4]> = Vec::with_capacity(nseg * 2);
            for s in &self.segs[..nbolt] { v.push(s.0); v.push([s.1, s.2, 0.0, 0.0]); }
            // 가루 섬광: 길이 0 캡슐(점), 세기·크기는 연소열(J), 시뮬레이션 시간으로 사라짐
            for d in &self.dust[..ndust] {
                let k = (0.5 * (d.2 / 1000.0).sqrt()).clamp(0.05, 1.0) * (-d.3 / tau).exp();
                v.push([d.0, d.1, d.0, d.1]); v.push([k, 1.5 + (d.2 / 1000.0).sqrt().min(2.0), 1.0, 0.0]);
            }
            // 잔 파편: 지금 자리에서 이번 프레임 동안 지나온 길(최대 FINE_STREAK칸)을 줄로. 세기는 온도
            for k in &self.sparks[..nspk] {
                let (x, y) = spark_at(k, k[6]); let (xp, yp) = spark_at(k, (k[6] - self.spark_fs).max(0.0));
                let (mut dx, mut dy) = (x - xp, y - yp); let l = (dx * dx + dy * dy).sqrt(); let lm = fine_streak();
                if l > lm { dx *= lm / l; dy *= lm / l; }
                // 긴 줄(실시간 한 프레임에 멀리 감)은 노출이 길이에 퍼지니 어둡게(바닥 0.3). 너무 길면 지난 자리에서 시작하는 앞쪽 FINE_STREAK칸만 (화면 밖으로 나간 끝 대신 보이는 쪽)
                let b = ((k[7] - 450.0) / 1200.0).clamp(0.05, 1.0) * (8.0 / l.max(8.0)).sqrt().max(0.3);
                v.push([xp, yp, xp + dx, yp + dy]); v.push([b * 0.8, 0.45, 2.0, k[7]]);
            }
            self.queue.write_buffer(&self.seg_buf, 0, bytemuck::cast_slice(&v));
        }
        let pu = PostU { canvas: [self.tw as f32, self.th as f32], streak: LIGHT_C * sub, flash: self.flash, nseg: nseg as u32, aw: self.aw as i32, ah: self.ah as i32,
            bloom_k: 0.9, decay: 0.965, time, q: [(self.tw / 4) as f32, (self.th / 4) as f32] };
        self.queue.write_buffer(&self.post_u, 0, bytemuck::bytes_of(&pu));
        let mut enc = d.create_command_encoder(&Default::default());
        {
            let mut rp = pass(&mut enc, target, false);
            if count > 0 && (view == 1 || view == 7) { rp.set_pipeline(&self.p_smoke); rp.set_bind_group(0, &self.g_smoke, &[]); rp.draw(0..6, 0..count); }
            if count > 0 && matches!(view, 1 | 7 | 8) { rp.set_pipeline(&self.p_part); rp.set_bind_group(0, &self.g_part, &[]); rp.draw(0..12, 0..count); }
            // 빛 입자·번개·가루 섬광·잔 파편 불꽃 줄·화면 번쩍임은 평소·잔상·산소 보기에서만. 분석 보기(기압·온도·충격·흐름·방사선)와
            // 입자만 보기(9)에서는 그리지 않는다: 온도 보기에 불꽃이 겹쳐 보였다 (2026-12-13 사용자). 물리는 그대로
            let fx_on = matches!(view, 1 | 7 | 8);
            if nseg > 0 && fx_on { rp.set_pipeline(&self.p_seg); rp.set_bind_group(0, &self.g_seg, &[]); rp.draw(0..6, 0..nseg as u32); }
            if self.flash > 0.01 && fx_on { rp.set_pipeline(&self.p_flash); rp.set_bind_group(0, &self.g_flash, &[]); rp.draw(0..3, 0..1); }
        }
        self.flash *= 0.6;
        if view == 7 {
            let (c, n) = (self.trail_cur, 1 - self.trail_cur);
            if self.trail_fresh { drop(pass(&mut enc, &self.trail[c].view, true)); self.trail_fresh = false; }
            { let mut rp = pass(&mut enc, &self.trail[n].view, true); rp.set_pipeline(&self.p_trail); rp.set_bind_group(0, &self.g_trail[c], &[]); rp.draw(0..3, 0..1); }
            { let mut rp = pass(&mut enc, target, false); rp.set_pipeline(&self.p_copy); rp.set_bind_group(0, &self.g_copy[n], &[]); rp.draw(0..3, 0..1); }
            self.trail_cur = n;
        } else { self.trail_fresh = true; }
        if self.bloom && (view == 1 || view == 7) {
            { let mut rp = pass(&mut enc, &self.bloom_a.view, true); rp.set_pipeline(&self.p_bright); rp.set_bind_group(0, &self.g_bright, &[]); rp.draw(0..3, 0..1); }
            for _ in 0..2 {
                { let mut rp = pass(&mut enc, &self.bloom_b.view, true); rp.set_pipeline(&self.p_blurh); rp.set_bind_group(0, &self.g_blurh, &[]); rp.draw(0..3, 0..1); }
                { let mut rp = pass(&mut enc, &self.bloom_a.view, true); rp.set_pipeline(&self.p_blurv); rp.set_bind_group(0, &self.g_blurv, &[]); rp.draw(0..3, 0..1); }
            }
            { let mut rp = pass(&mut enc, target, false); rp.set_pipeline(&self.p_bloom); rp.set_bind_group(0, &self.g_bloom, &[]); rp.draw(0..3, 0..1); }
        }
        if view == 8 {
            let mut rp = pass(&mut enc, target, false); rp.set_pipeline(&self.p_o2v); rp.set_bind_group(0, &self.g_o2v[self.o2_cur], &[]); rp.draw(0..3, 0..1);
        }
        self.queue.submit([enc.finish()]);
    }
}

fn pass<'a>(enc: &'a mut wgpu::CommandEncoder, v: &wgpu::TextureView, clear: bool) -> wgpu::RenderPass<'a> {
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: v, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: if clear { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) } else { wgpu::LoadOp::Load }, store: wgpu::StoreOp::Store } })],
        depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None, multiview_mask: None,
    }).forget_lifetime()
}

fn dir_vec(d: i32) -> (f32, f32) { match d.rem_euclid(4) { 0 => (1.0, 0.0), 1 => (0.0, 1.0), 2 => (-1.0, 0.0), _ => (0.0, -1.0) } }

/// 새 입자 기본값: 빛(흰빛이면 파장과 방향을 무작위로), 레이저(방향)
pub fn on_spawn(e: &mut Engine, t: usize, o: &mut SpawnOpt) {
    if t == e.db.id("PHOTON") {
        if o.vx == 0.0 && o.vy == 0.0 {
            let a = e.fx.rand() * std::f32::consts::TAU;
            o.vx = a.cos() * LIGHT_C; o.vy = a.sin() * LIGHT_C;
        }
        if o.temp.is_none() { o.temp = Some(400.0 + e.fx.rand() * 300.0); }
        if o.aux.is_none() { o.aux = Some(6000.0); }
        o.hp = Some(1.0);
    } else if t == e.db.id("LASER") && o.aux.is_none() {
        o.aux = Some(e.fx.laser_dir as f32 + 10.0 * e.fx.laser_nm.round());
    }
}

/// 매 프레임 CPU 쪽 일: 읽어 온 상태로 레이저 발사구와 타는 면을 찾고, 빛과 불꽃을 만든다.
pub fn tick(e: &mut Engine) {
    if e.fx.bolt_cool > 0 { e.fx.bolt_cool -= 1; }
    let (w, h) = (e.w as usize, e.h as usize);
    let fresh = e.rb.frame != e.fx.last_rb && e.rb.n > 0;
    if fresh {
        e.fx.last_rb = e.rb.frame;
        let laser = e.db.id("LASER"); let fire = e.db.id("FIRE"); let tesla = e.db.id("TESLA");
        let mut tcells: Vec<(usize, usize)> = Vec::new();
        let n = e.rb.n;
        let mut occ = vec![0u8; w * h]; // 1 고체·가루·액체, 2 레이저
        let mut lasers = Vec::new(); let mut burning = Vec::new();
        for s in 0..n {
            let q = e.rb.data[s * 8 + 1]; let t = q[0].round() as usize; if t == 0 { continue; }
            let p = e.rb.data[s * 8];
            let (x, y) = (p[0] as usize, p[1] as usize); if x >= w || y >= h { continue; }
            let k = e.db.mats[t].kind;
            if (1..=3).contains(&k) { occ[y * w + x] = if t == laser { 2 } else { 1 }; }
            if t == laser { lasers.push((x, y, q[3])); }
            if t == tesla { tcells.push((x, y)); }
            if (e.rb.data[s * 8 + 2][1] as i32) & 2 != 0 { burning.push((s, t, p[0], p[1], q[3])); }
        }
        e.fx.emitters.clear();
        e.fx.teslas = tesla_tops(&tcells, w, h);
        for (x, y, aux) in lasers {
            let d = (aux.round() as i32).rem_euclid(10); let nm = (aux / 10.0).floor().clamp(380.0, 700.0);
            let (dx, dy) = dir_vec(d);
            let (fx, fy) = (x as i32 + dx as i32, y as i32 + dy as i32);
            if fx < 0 || fy < 0 || fx >= w as i32 || fy >= h as i32 { continue; }
            if occ[fy as usize * w + fx as usize] == 2 { continue; }
            if e.fx.emitters.len() < 1024 { e.fx.emitters.push((x as f32 + 0.5 + dx * 0.8, y as f32 + 0.5 + dy * 0.8, d, nm)); }
        }
        // 타는 면 위로 불꽃이 피어오른다. 불꽃은 연료가 탄 만큼만 나온다:
        // GPU에서 타는 입자의 연료(aux, 남은 세부단계)는 산소가 많을수록 빨리 줄고 모자라면 거의 안 준다.
        // 지난 읽기 이후 줄어든 연료 ÷ 처음 연료(burnT초) × FLAMES_PER_FUEL 만큼만 불꽃을 낸다(확률 반올림).
        // 그래서 한 프레임의 불꽃 수는 연소 속도(산소)에 묶이고, 연료가 다 타면 더 안 나온다.
        // 탈 수 없는 재질(연소 시간 0)은 '타는 중' 표시가 남아 있어도 불꽃을 내지 않는다.
        let sub = e.db.sub as f32;
        let mtw = e.db.mtw;
        let mut made = 0;
        let mut seen = std::collections::HashMap::with_capacity(burning.len());
        for (s, t, x, y, aux) in burning {
            let row = (t * mtw + 2) * 4;
            let (ign, burn_t) = (e.db.table[row + 2], e.db.table[row + 3]);
            if ign <= 0.0 || burn_t <= 0.0 || e.db.mats[t].kind > 3 { continue; }
            seen.insert(s as u32, (t as u32, aux));
            let Some(&(pt, pa)) = e.fx.burn_prev.get(&(s as u32)) else { continue };
            if pt != t as u32 || pa <= aux { continue; }
            let burned = (pa - aux) / (burn_t * 60.0 * sub);
            e.fx.fuel_burned += burned as f64;
            let want = burned * FLAMES_PER_FUEL;
            let n = want.floor() as i32 + (e.fx.rand() < want.fract()) as i32;
            if n <= 0 || made > 3000 { continue; }
            // 불꽃이 나올 빈 칸: 위가 막혔으면 옆(왼쪽·오른쪽 중 빈 쪽). 세로 벽처럼 옆으로 드러난 면(몸 옆구리 등)이 타도 불꽃이 보이게
            let (cx, cy) = (x as isize, y as isize);
            let free = |dx: isize, dy: isize| { let (a, b) = (cx + dx, cy + dy); a >= 0 && b >= 0 && (a as usize) < w && (b as usize) < h && occ[b as usize * w + a as usize] == 0 };
            let side = if e.fx.rand() < 0.5 { [-1isize, 1] } else { [1, -1] };
            let Some((ox, oy)) = [(0isize, -1isize), (side[0], 0), (side[1], 0)].into_iter().find(|&(dx, dy)| free(dx, dy)) else { continue };
            for _ in 0..n {
                let o = SpawnOpt { vx: (e.fx.rand() - 0.5) * 0.02 + ox as f32 * 0.01, vy: -0.01 - e.fx.rand() * 0.02, temp: Some(1100.0), aux: Some((3.0 + e.fx.rand() * 4.0) * sub), ..Default::default() };
                let (jx, jy) = (e.fx.rand() - 0.5, e.fx.rand() * 0.8);
                let (sx, sy) = if oy < 0 { (x + jx, y - 1.0 - jy) } else { (x + ox as f32 * (1.0 + jy), y + jx) };
                if e.spawn(sx, sy, fire, o).is_some() { made += 1; e.fx.flames_made += 1; }
            }
        }
        e.fx.burn_prev = seen;
        // FLASH_BURN: 이번 읽기에 새로 가루가 탄(F_FLASH) 금속 조각 자리에 섬광. 세기는 연소열, 시뮬레이션 시간 FLASH_TAU(2 ms)로 사라진다
        // (실시간 한 프레임 17 ms면 한 장만, 슬로모션이면 여러 장에 걸쳐 보인다)
        let fs = crate::engine::FRAME_S * e.dt.max(1e-4);
        // 섬광은 타는 조각을 따라간다(가루 구름이 조각과 같이 날아감)
        for d in e.fx.dust.iter_mut() { d.3 += fs; let s = d.4 as usize; if s < n { let p = e.rb.data[s * 8]; d.0 = p[0]; d.1 = p[1]; } }
        let tau = std::env::var("FLASH_TAU").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.002);
        e.fx.dust.retain(|d| d.3 < tau * 5.0);
        if crate::engine::flash_burn() {
            let fine = std::env::var("FLASH_FINE").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.015);
            let molten = e.db.id("MOLTEN");
            let ids: Vec<(usize, f32)> = [("TUNG", 4.6e6f32), ("STEEL", 7.4e6), ("METAL", 7.4e6), ("COPPER", 2.5e6), ("LEAD", 1.1e6), ("ALUM", 3.1e7), ("TITAN", 1.97e7)].iter().filter_map(|(k, v)| e.db.ids.get(*k).map(|&i| (i, *v))).collect();
            let hc = |t: usize| -> f32 { ids.iter().find(|(i, _)| *i == t).map(|(_, v)| *v).unwrap_or(0.0) };
            let mut now = std::collections::HashSet::new();
            for s in 0..n {
                let q = e.rb.data[s * 8 + 1]; let t = q[0].round() as usize; if t == 0 { continue; }
                if (e.rb.data[s * 8 + 2][1] as i32) & 8388608 == 0 { continue; }
                now.insert(s as u32);
                if e.fx.flash_prev.contains(&(s as u32)) || e.fx.dust.len() >= 256 { continue; }
                let bt = if t == molten { q[3].round() as usize } else { t };
                let j = fine * e.db.table_mass(bt) * 1e-3 * hc(bt);
                let p = e.rb.data[s * 8]; e.fx.dust.push((p[0], p[1], j, 0.0, s as u32));
            }
            e.fx.flash_prev = now;
        }
        if fine_spark() { fine_sparks(e, n, fs); }
    }
    // 테슬라 코일: 단자마다 불꽃 하나
    if !e.fx.teslas.is_empty() && e.fx.game_s >= e.fx.tesla_next {
        // 불꽃 빈도 TESLA_HZ(기본 15번/초)는 게임 시간으로: 일시정지면 안 튀고 슬로모션이면 느리게 튄다
        let hz = std::env::var("TESLA_HZ").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(15.0).max(0.1);
        e.fx.tesla_next = e.fx.game_s.max(e.fx.tesla_next) + 1.0 / hz;
        let ts = e.fx.teslas.clone();
        for (x, y) in ts { tesla_arc(e, x, y); }
    }
    // 레이저: 프레임마다 발사구 하나에 빛 하나 (빛은 한 프레임에 세부 단계 수만큼 나아가니 줄기가 이어진다)
    let photon = e.db.id("PHOTON");
    let em = e.fx.emitters.clone();
    for (x, y, d, nm) in em {
        let (dx, dy) = dir_vec(d);
        e.spawn(x, y, photon, SpawnOpt { vx: dx * LIGHT_C, vy: dy * LIGHT_C, temp: Some(nm), aux: Some(6000.0), hp: Some(1.0), ..Default::default() });
    }
}

/// 번개: 누른 곳에서 아래로 갈라지며 내려가 처음 닿는 물체(또는 바닥)를 친다.
pub fn bolt(e: &mut Engine, x: f32, y: f32) {
    if e.fx.bolt_cool > 0 { return; }
    e.fx.bolt_cool = 12;
    let (w, h) = (e.w as usize, e.h as usize);
    let mut occ = vec![false; w * h];
    let mut cond = vec![false; w * h];
    let mtw = e.db.mtw * 4;
    for s in 0..e.rb.n {
        let t = e.rb.data[s * 8 + 1][0].round() as usize; if t == 0 { continue; }
        if !(1..=3).contains(&e.db.mats[t].kind) { continue; }
        let p = e.rb.data[s * 8]; let (cx, cy) = (p[0] as usize, p[1] as usize);
        if cx < w && cy < h { occ[cy * w + cx] = true; cond[cy * w + cx] = e.db.table[t * mtw + 15] > 0.5; }
    }
    // 번개는 가까운 높은 물체, 특히 전도체(금속·물)로 끌린다: 아래쪽 부채꼴에서 가장 끌리는 칸을 찾는다
    let lure = |px: f32, py: f32| -> Option<(f32, f32)> {
        let mut best: Option<(f32, f32, f32)> = None;
        for dy in (0..36).step_by(2) { for dx in (-36..=36).step_by(2) {
            let (x, y) = (px as i32 + dx, py as i32 + dy);
            if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 { continue; }
            let k = y as usize * w + x as usize; if !occ[k] { continue; }
            let d = ((dx * dx + dy * dy) as f32).sqrt() / if cond[k] { 2.5 } else { 1.0 };
            if best.is_none_or(|b| d < b.2) { best = Some((x as f32 + 0.5, y as f32 + 0.5, d)); }
        } }
        best.map(|b| (b.0, b.1))
    };
    let hit = |px: f32, py: f32| -> bool { let (cx, cy) = (px as isize, py as isize); cx < 0 || cy < 0 || cx >= w as isize || cy >= h as isize || occ[cy as usize * w + cx as usize] };
    let mut segs: Vec<([f32; 4], f32, f32)> = Vec::new();
    let mut main_path: Vec<(f32, f32)> = vec![(x, y)];
    // 줄기 하나를 긋는다: 매 걸음 방향을 조금씩 틀고(아래로 끌림), 닿으면 멈춘다
    let walk = |fx: &mut Fx, mut p: (f32, f32), mut dir: (f32, f32), steps: usize, width: f32, pull: f32, out: &mut Vec<(f32, f32)>, segs: &mut Vec<([f32; 4], f32, f32)>| -> bool {
        for _ in 0..steps {
            let a = (fx.rand() - 0.5) * 1.3;
            let (c, s) = (a.cos(), a.sin());
            let mut nd = (dir.0 * c - dir.1 * s, dir.0 * s + dir.1 * c);
            nd = (nd.0 * (1.0 - pull), nd.1 * (1.0 - pull) + pull);
            if let Some(t) = lure(p.0, p.1) {
                let (tx, ty) = (t.0 - p.0, t.1 - p.1); let tl = (tx * tx + ty * ty).sqrt().max(1e-3);
                nd = (nd.0 * 0.45 + tx / tl * 0.55, nd.1 * 0.45 + ty / tl * 0.55);
            }
            let l = (nd.0 * nd.0 + nd.1 * nd.1).sqrt().max(1e-3); nd = (nd.0 / l, nd.1 / l);
            let len = 2.0 + fx.rand() * 4.0;
            let mut q = p; let mut stop = false;
            let mut t = 0.0;
            while t < len { t += 0.5; let c = (p.0 + nd.0 * t, p.1 + nd.1 * t); if hit(c.0, c.1) { stop = true; break; } q = c; }
            if q.1 >= h as f32 - 1.0 { stop = true; }
            segs.push(([p.0, p.1, q.0, q.1], 1.0, width));
            out.push(q);
            p = q; dir = nd;
            if stop { return true; }
        }
        false
    };
    let mut path = Vec::new();
    {
        let f = &mut e.fx;
        walk(f, (x, y), (0.0, 1.0), 400, 1.4, 0.35, &mut path, &mut segs);
    }
    main_path.extend(path.iter().copied());
    // 가지
    let n = main_path.len();
    for k in 1..n.saturating_sub(2) {
        if e.fx.rand() < 0.12 {
            let p = main_path[k];
            let side = if e.fx.rand() < 0.5 { -1.0 } else { 1.0 };
            let mut br = Vec::new();
            let steps = 3 + (e.fx.rand() * 10.0) as usize;
            let f = &mut e.fx;
            walk(f, p, (0.7 * side, 0.7), steps, 0.7, 0.15, &mut br, &mut segs);
        }
    }
    e.fx.segs.extend(segs.iter().copied());
    // 계산용 선분(본줄기 우선)
    e.fx.bolt_pending = segs.iter().take(128).map(|s| s.0).collect();
    // 본줄기의 공기는 플라스마가 된다
    let plasma = e.db.id("PLASMA");
    for win in main_path.windows(2) {
        let (a, b) = (win[0], win[1]);
        let l = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        let mut t = 0.0;
        while t < l { let p = (a.0 + (b.0 - a.0) * t / l.max(1e-3), a.1 + (b.1 - a.1) * t / l.max(1e-3)); if !hit(p.0, p.1) { e.spawn(p.0, p.1, plasma, SpawnOpt { temp: Some(9000.0), ..Default::default() }); } t += 1.2; }
    }
    // 맞은 곳: 달구고 전기를 흘리고, 길을 따라 천둥(압력파)
    let end = *main_path.last().unwrap();
    e.booms.push(Boom { x: end.0, y: end.1, r: 5.0, pow: [12.0, 60.0, 1.0, 0.0] });
    for k in (0..n).step_by((n / 5).max(1)) { let p = main_path[k]; e.air_point(Boom { x: p.0, y: p.1, r: 4.0, pow: [0.0, 0.0, 4.0, 0.0] }); }
    e.fx.flash = 1.0;
}

/// 화면 없이 시험 장면을 돌려 그림으로 저장한다 (FXSHOT=장면 FXOUT=폴더).
pub fn shot(scene: &str) {
    let inst = wgpu::Instance::default();
    let ad = pollster::block_on(inst.request_adapter(&Default::default())).expect("adapter");
    let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
    let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).expect("device");
    let out = std::env::var("FXOUT").unwrap_or("/tmp".into());
    // 파일 이름에 장면 키를 쓰되 윈도우에서 못 쓰는 글자('s:body'의 ':'는 NTFS 대체 스트림이 된다)는 '_'로
    let fname: String = scene.chars().map(|c| if matches!(c, ':' | '/' | '\\' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c }).collect();
    let mut e = Engine::new(&dev, &q);
    let id = |e: &Engine, k: &str| e.db.id(k);
    let (w, h) = (e.w as i32, e.h as i32);
    let fill = |e: &mut Engine, t: usize, x0: i32, y0: i32, x1: i32, y1: i32, o: SpawnOpt| { let g = if e.db.mats[t].kind == K_SOLID { e.new_group() } else { 0.0 }; for x in x0..x1 { for y in y0..y1 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, t, SpawnOpt { group: g, ..o }); } } };
    let wall = id(&e, "WALL");
    if !scene.starts_with("s:") { fill(&mut e, wall, 0, h - 6, w, h, SpawnOpt::default()); }
    let frames: Vec<u32> = std::env::var("FXFRAMES").unwrap_or("20,60,120".into()).split(',').map(|v| v.parse().unwrap()).collect();
    let views: Vec<i32> = std::env::var("FXVIEWS").unwrap_or("1".into()).split(',').map(|v| v.parse().unwrap()).collect();
    let mut white_beam: Option<(f32, f32, f32, f32)> = None;
    match scene {
        "fire" => {
            let wood = id(&e, "WOOD"); let fire = id(&e, "FIRE"); let coal = id(&e, "COAL");
            fill(&mut e, wood, 40, h - 16, 120, h - 6, SpawnOpt::default());
            fill(&mut e, coal, 140, h - 12, 180, h - 6, SpawnOpt::default());
            fill(&mut e, fire, 50, h - 19, 170, h - 16, SpawnOpt { temp: Some(900.0), ..Default::default() });
            // 닫힌 상자 안의 나무: 산소가 떨어지면 꺼진다
            fill(&mut e, wall, 260, h - 70, 264, h - 6, SpawnOpt::default());
            fill(&mut e, wall, 340, h - 70, 344, h - 6, SpawnOpt::default());
            fill(&mut e, wall, 260, h - 74, 344, h - 70, SpawnOpt::default());
            fill(&mut e, wood, 275, h - 16, 330, h - 6, SpawnOpt::default());
            fill(&mut e, fire, 280, h - 19, 325, h - 16, SpawnOpt { temp: Some(900.0), ..Default::default() });
            // 열린 쪽 비교용
            fill(&mut e, wood, 380, h - 16, 435, h - 6, SpawnOpt::default());
            fill(&mut e, fire, 385, h - 19, 430, h - 16, SpawnOpt { temp: Some(900.0), ..Default::default() });
        }
        "light" => {
            let glass = id(&e, "GLASS"); let steel = id(&e, "STEEL"); let water = id(&e, "WATER"); let laser = id(&e, "LASER"); let wood = id(&e, "WOOD");
            // 유리 삼각 프리즘
            let g = e.new_group();
            for y in 40..100 { let half = (y - 40) / 2; for x in (150 - half)..(150 + half) { e.spawn(x as f32 + 0.5, y as f32 + 0.5, glass, SpawnOpt { group: g, flags: 1, ..Default::default() }); } }
            white_beam = Some((20.0, 78.0, 1.0, -0.12));
            // 레이저 → 거울(강철) → 나무
            e.fx.laser_dir = 0; e.fx.laser_nm = 532.0;
            fill(&mut e, laser, 20, 150, 26, 153, SpawnOpt { flags: 1, ..Default::default() });
            let g = e.new_group();
            for k in 0..30 { for t in 0..3 { e.spawn(300.0 + k as f32 + 0.5 + t as f32, 165.0 - k as f32 + 0.5, steel, SpawnOpt { group: g, flags: 1, ..Default::default() }); } }
            fill(&mut e, wood, 300, 30, 340, 40, SpawnOpt { flags: 1, ..Default::default() });
            // 물 웅덩이에 비스듬히 비추는 빛
            fill(&mut e, wall, 380, 150, 384, h - 6, SpawnOpt::default());
            fill(&mut e, wall, 470, 150, 474, h - 6, SpawnOpt::default());
            fill(&mut e, water, 384, 160, 470, h - 6, SpawnOpt::default());
        }
        "bolt" => {
            let steel = id(&e, "STEEL"); let wood = id(&e, "WOOD");
            fill(&mut e, steel, 100, h - 30, 140, h - 6, SpawnOpt::default());
            fill(&mut e, wood, 300, h - 20, 360, h - 6, SpawnOpt::default());
        }
        "tesla" => {
            // 테슬라 코일(왼쪽) → 강철 기둥(전도체, 오른쪽 45칸) · 나무 덩어리(가운데 위, 부도체) · 오른쪽 끝 둘째 코일은 닿을 것 없이 가지 방전
            let tesla = id(&e, "TESLA"); let steel = id(&e, "STEEL"); let wood = id(&e, "WOOD");
            fill(&mut e, tesla, 120, h - 46, 126, h - 6, SpawnOpt::default());
            fill(&mut e, steel, 170, h - 40, 176, h - 6, SpawnOpt { flags: 1, ..Default::default() });
            fill(&mut e, wood, 140, h - 70, 150, h - 64, SpawnOpt { flags: 1, ..Default::default() });
            fill(&mut e, tesla, 400, h - 120, 404, h - 6, SpawnOpt::default());
        }
        "boom" => {
            let tnt = id(&e, "TNT"); let stone = id(&e, "STONE"); let hex = id(&e, "HEX"); let fire = id(&e, "FIRE");
            fill(&mut e, stone, 60, h - 40, 200, h - 6, SpawnOpt::default());
            fill(&mut e, tnt, 120, h - 52, 140, h - 40, SpawnOpt::default());
            fill(&mut e, fire, 125, h - 55, 135, h - 52, SpawnOpt { temp: Some(900.0), ..Default::default() });
            fill(&mut e, hex, 330, h - 30, 345, h - 6, SpawnOpt::default());
        }
        k if k.starts_with("s:") => { let sk = crate::scenes::build(&e.db, &k[2..]).expect("장면"); crate::scenes::commit(&mut e, &sk); }
        _ => panic!("장면: fire, light, bolt, boom"),
    }
    let last = *frames.iter().max().unwrap();
    let photon = id(&e, "PHOTON");
    let (tw, th) = (e.w * crate::engine::DRAW_S, e.h * crate::engine::DRAW_S);
    let t0 = std::time::Instant::now();
    for f in 0..=last {
        if let Some((x, y, dx, dy)) = white_beam { for k in 0..6 { let l = (dx * dx + dy * dy).sqrt(); let nm = 405.0 + 58.0 * k as f32 + 5.0 * (f % 3) as f32; e.spawn(x, y + (f % 2) as f32 * 0.4, photon, SpawnOpt { vx: dx / l * LIGHT_C, vy: dy / l * LIGHT_C, temp: Some(nm), ..Default::default() }); } }
        if scene == "bolt" && (f == 10 || f == 40) { bolt(&mut e, if f == 10 { 120.0 } else { 330.0 }, 10.0); }
        if scene == "boom" && f == 30 { e.booms.push(Boom { x: 337.0, y: (h - 32) as f32, r: 10.0, pow: [30.0, 20.0, 0.0, 0.0] }); }
        e.frame(true, false);
        if f % 4 == 0 || (scene.starts_with("s:") && frames.contains(&f)) { e.read_sync(); }
        if scene.starts_with("s:") && frames.contains(&f) && std::env::var("FXPROBE").is_ok() {
            // 화면 비율 영역 안의 입자 (FXPROBE=x0,y0,x1,y1 은 0~1 비율)
            let r: Vec<f32> = std::env::var("FXPROBE").unwrap().split(',').map(|v| v.parse().unwrap()).collect();
            let (x0, y0, x1, y1) = (r[0] * w as f32, r[1] * h as f32, r[2] * w as f32, r[3] * h as f32);
            let mut acc: std::collections::BTreeMap<String, (usize, f32)> = Default::default(); let mut dead_hot = 0;
            for s in 0..e.rb.n { let p = e.rb.data[s * 8]; if p[0] < x0 || p[0] > x1 || p[1] < y0 || p[1] > y1 { continue; } let q = e.rb.data[s * 8 + 1]; let m = q[0].round() as usize;
                if m == 0 { if q[1] > 100.0 { dead_hot += 1; } continue; } let en = acc.entry(format!("{}#{m} aux{:.0} v{:.3} fl{}", e.db.mats[m].name, q[3], (p[2] * p[2] + p[3] * p[3]).sqrt().min(9.0) * 0.0 + p[3], e.rb.data[s * 8 + 2][1] as i32)).or_default(); en.0 += 1; en.1 = en.1.max(q[1]); }
            println!("영역 {f}: {acc:?}, 빈 칸인데 뜨거운 것 {dead_hot}");
        }
        for &v in &views {
            if !frames.contains(&f) && v == 7 { e.view = 7; e.draw(f as f32 / 60.0); continue; }
            if !frames.contains(&f) { continue; }
            e.view = v;
            e.draw(f as f32 / 60.0);
            let bpr = (tw * 4).div_ceil(256) * 256;
            let buf = dev.create_buffer(&wgpu::BufferDescriptor { label: None, size: (bpr * th) as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            let mut enc = dev.create_command_encoder(&Default::default());
            enc.copy_texture_to_buffer(e.target_tex().as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: None } }, wgpu::Extent3d { width: tw, height: th, depth_or_array_layers: 1 });
            q.submit([enc.finish()]);
            buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            let _ = dev.poll(wgpu::PollType::wait_indefinitely());
            let data = buf.slice(..).get_mapped_range().expect("map");
            let mut ppm = format!("P6\n{tw} {th}\n255\n").into_bytes();
            for y in 0..th { for x in 0..tw { let o = (y * bpr + x * 4) as usize; ppm.extend_from_slice(&data[o..o + 3]); } }
            std::fs::write(format!("{out}/{fname}_v{v}_f{f}.ppm"), ppm).unwrap();
        }
        if f % 20 == 0 {
            let mut c = std::collections::BTreeMap::new();
            for s in 0..e.rb.n { let t = e.rb.data[s * 8 + 1][0].round() as usize; if t > 0 { *c.entry(e.db.mats[t].name.clone()).or_insert(0) += 1; } }
            println!("f{f} {:.1}s {:?}", t0.elapsed().as_secs_f32(), c);
        }
    }
}

/// 관통 뒤 불난리 시험: 강철판 관통(armor::probe)을 돌린 뒤 더 돌리며 불꽃·연기·불티·플라스마와 '타는 중' 표시가 붙은 입자를 재질별로 센다.
/// 실행: FIRECHECK=120 PROBE_NF=40 shardlab  (PROBE_CASE, PROBE_PLATE 등은 armor::probe와 같다)
pub fn firecheck(e: &mut Engine, more: usize) {
    if std::env::var("FIRECHECK_SCENE").as_deref() == Ok("woodfire") {
        // 나무 더미 위에 불꽃 한 줄: 불이 붙어 번지고, 연료가 다 타면 꺼지는지 (온도를 붙잡지 않고 탄 연료의 열만으로)
        let (wall, wood, fire) = (e.db.id("WALL"), e.db.id("WOOD"), e.db.id("FIRE"));
        let (w, h) = (e.w as i32, e.h as i32);
        for x in 0..w { for y in h - 6..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
        for x in 100..160 { for y in h - 16..h - 6 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wood, SpawnOpt::default()); } }
        for x in 105..155 { for y in h - 19..h - 16 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, fire, SpawnOpt { temp: Some(900.0), ..Default::default() }); } }
        let nf: usize = std::env::var("PROBE_NF").ok().and_then(|v| v.parse().ok()).unwrap_or(600);
        for f in 0..=nf {
            e.frame(true, false); e.read_sync();
            if f % 50 != 0 { continue; }
            let (mut nw, mut nb, mut tm, mut tb, mut nf_) = (0, 0, f32::MIN, 0.0, 0);
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let m = q[0].round() as usize; if m == fire { nf_ += 1; } if m != wood { continue; } nw += 1; tm = tm.max(q[1]);
                if (e.rb.data[s * 8 + 2][1] as i32) & 2 != 0 { nb += 1; tb += q[1]; } }
            println!("나무불 {f}: 나무 {nw}개(타는 중 {nb}개, 평균 {:.0}°C), 최고 {tm:.0}°C, 불꽃 {nf_}개, 누계 연료 {:.0} 불꽃 {}", tb / nb.max(1) as f32, e.fx.fuel_burned, e.fx.flames_made);
        }
        return;
    }
    if std::env::var("FIRECHECK_SCENE").as_deref() == Ok("hotwall") {
        // 바닥 벽 위의 뜨거운 강철 덩어리 하나 + 멀리 떨어진 나무 블록: 열이 벽을 따라 퍼져 나무에 불이 붙는지
        let (wall, steel, wood) = (e.db.id("WALL"), e.db.id("STEEL"), e.db.id("WOOD"));
        let (w, h) = (e.w as i32, e.h as i32);
        for x in 0..w { for y in h - 6..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
        let g = e.new_group(); for x in 100..106 { for y in h - 12..h - 6 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, steel, SpawnOpt { group: g, temp: Some(900.0), ..Default::default() }); } }
        let g = e.new_group(); for x in 160..180 { for y in h - 20..h - 6 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wood, SpawnOpt { group: g, ..Default::default() }); } }
        for f in 0..=300 {
            e.frame(true, false);
            if f % 30 != 0 { continue; }
            e.read_sync();
            let mut acc: std::collections::BTreeMap<String, (usize, f32, f64)> = Default::default();
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let m = q[0].round() as usize; if m == 0 { continue; } let en = acc.entry(e.db.mats[m].name.clone()).or_default(); en.0 += 1; en.1 = en.1.max(q[1]); en.2 += (q[1] - 22.0) as f64 * e.db.table_mass(m) as f64; }
            let mut hw = 0; let mut far = 0.0f32; for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0].round() as usize == wall && q[1] > 100.0 { hw += 1; far = far.max((e.rb.data[s * 8][0] - 103.0).abs()); } }
            println!("벽 {f}: {:?} | 100°C 넘는 벽 {hw}개, 가장 먼 것 {far:.0}칸", acc.iter().map(|(k, v)| format!("{k} 최고{:.0} 열{:.0}", v.1, v.2)).collect::<Vec<_>>());
        }
        return;
    }
    if std::env::var("FIRECHECK_SCENE").as_deref() == Ok("ember") {
        // 불씨 하나가 식는 시간과 통과 여부: 공중에 20개, 돌판 위로 떨어지는 20개
        let (em, stone) = (e.db.id("EMBER"), e.db.id("STONE")); let g = e.new_group();
        for x in 200..260 { for y in 150..154 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, stone, SpawnOpt { group: g, flags: 1, ..Default::default() }); } }
        for k in 0..20 { e.spawn(60.5 + k as f32 * 4.0, 60.5, em, SpawnOpt { temp: Some(1050.0), ..Default::default() }); }
        for k in 0..20 { e.spawn(205.5 + k as f32 * 2.5, 140.5, em, SpawnOpt { temp: Some(1050.0), vy: 0.3, ..Default::default() }); }
        let coal = e.db.id("COAL");
        for f in 0..=180 {
            e.frame(true, false);
            if f % 15 != 0 { continue; }
            e.read_sync();
            let (mut n, mut t, mut c, mut below) = (0, 0.0, 0, 0);
            for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let m = q[0].round() as usize; let p = e.rb.data[s * 8];
                if m == em { n += 1; t += q[1]; } if m == coal { c += 1; }
                if (m == em || m == coal) && p[0] > 200.0 && p[0] < 260.0 && p[1] > 154.0 { below += 1; } }
            println!("불씨 {f}프레임: 불씨 {n}개 평균 {:.0}°C, 숯 조각 {c}개, 돌판을 뚫고 아래로 간 것 {below}개", t / n.max(1) as f32);
        }
        return;
    }
    if let Ok(key) = std::env::var("FIRECHECK_SCENE") {
        // 관통 시험장: 왼쪽 선반의 탄(PROBE_BULLET, 기본 STEEL)을 오른쪽으로 쏜다
        let sk = crate::scenes::build(&e.db, &key).expect("장면");
        crate::scenes::commit(e, &sk);
        for _ in 0..3 { e.frame(true, false); } e.read_sync();
        let bm = e.db.id(&std::env::var("PROBE_BULLET").unwrap_or("STEEL".into()));
        let mut g = 0.0; let mut ys = 0.0;
        for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let p = e.rb.data[s * 8]; if q[0].round() as usize == bm && p[0] < e.w as f32 * 0.15 { g = e.rb.data[s * 8 + 2][0]; ys = p[1]; break; } }
        let v = std::env::var("PROBE_V").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0f32) * crate::armor::V_REF;
        println!("장면 {key}: 탄 덩어리 {g} y {ys:.0} 속도 {v}");
        if std::env::var("PROBE_NOSHOT").is_err() { e.launch = Some(crate::engine::Launch { kind: 1, rect: [0.0; 4], group: g, new_group: 0.0, vel: [v, -0.01] }); }
        let nf = std::env::var("PROBE_NF").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
        for _ in 0..nf { e.frame(true, false); e.read_sync(); }
    } else { crate::armor::probe(e); }
    let names = ["FIRE", "SMOKE", "EMBER", "PLASMA"];
    for f in 0..=more {
        if f > 0 { e.frame(true, false); }
        e.read_sync(); // 창 모드처럼 매 프레임 읽는다 (불꽃 생성은 읽을 때마다 일어난다)
        if f % 20 != 0 { continue; }
        let ids: Vec<usize> = names.iter().map(|k| e.db.id(k)).collect();
        let mut cnt = [0usize; 4]; let mut burn: std::collections::BTreeMap<String, usize> = Default::default();
        for s in 0..e.rb.n {
            let t = e.rb.data[s * 8 + 1][0].round() as usize; if t == 0 { continue; }
            if let Some(k) = ids.iter().position(|&i| i == t) { cnt[k] += 1; }
            if (e.rb.data[s * 8 + 2][1] as i32) & 2 != 0 { *burn.entry(e.db.mats[t].name.clone()).or_default() += 1; }
        }
        println!("관통 뒤 {f}프레임: 불꽃 {} 연기 {} 불티 {} 플라스마 {} | 타는 중 {burn:?}", cnt[0], cnt[1], cnt[2], cnt[3]);
        { let wood = e.db.id("WOOD"); let (mut n, mut tmax, mut hot, mut xs) = (0, f32::MIN, 0, (f32::MAX, f32::MIN));
          for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0].round() as usize != wood { continue; } n += 1; tmax = tmax.max(q[1]); if q[1] > 150.0 { hot += 1; let x = e.rb.data[s * 8][0]; xs = (xs.0.min(x), xs.1.max(x)); } }
          println!("   나무 {n}개, 최고 {tmax:.0}°C, 150°C 넘는 것 {hot}개 x {:.0}~{:.0}", xs.0, xs.1); }
        { let wood = e.db.id("WOOD"); let x0: f32 = std::env::var("PROBE_WX").ok().and_then(|v| v.parse().ok()).unwrap_or(300.0);
          let (mut n, mut t, mut tm, mut sp, mut spm) = (0, 0.0, f32::MIN, 0.0, 0.0f32);
          for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let p = e.rb.data[s * 8]; if q[0].round() as usize != wood || p[0] < x0 { continue; } n += 1; t += q[1]; tm = tm.max(q[1]); let v = (p[2] * p[2] + p[3] * p[3]).sqrt(); sp += v; spm = spm.max(v); }
          println!("   x>{x0} 나무 {n}개 평균 {:.0}°C 최고 {tm:.0}°C, 평균 속도 {:.4} 최대 {spm:.4}", t / n.max(1) as f32, sp / n.max(1) as f32); }
        { let mut hot: std::collections::BTreeMap<String, (usize, f32)> = Default::default();
          for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let m = q[0].round() as usize; if m == 0 || q[1] < 200.0 { continue; } let en = hot.entry(e.db.mats[m].name.clone()).or_default(); en.0 += 1; en.1 = en.1.max(q[1]); }
          println!("   200°C 넘는 입자 {hot:?}"); }
        println!("   누계: 탄 연료 {:.1}입자분, 연료로 만든 불꽃 {}개", e.fx.fuel_burned, e.fx.flames_made);
        // 불꽃 수는 탄 연료를 넘지 않아야 한다 (확률 반올림 여유 3σ)
        let lim = e.fx.fuel_burned * FLAMES_PER_FUEL as f64; assert!((e.fx.flames_made as f64) <= lim + 3.0 * lim.sqrt() + 3.0, "불꽃이 탄 연료보다 많다");
    }
}

/// 테슬라 코일 단자: 이어진 코일 칸 덩어리마다 가장 위(같으면 가운데) 칸
fn tesla_tops(cells: &[(usize, usize)], w: usize, h: usize) -> Vec<(f32, f32)> {
    if cells.is_empty() { return Vec::new(); }
    let mut id = std::collections::HashMap::with_capacity(cells.len());
    for (k, &(x, y)) in cells.iter().enumerate() { id.insert(y * w + x, k); }
    let mut seen = vec![false; cells.len()]; let mut out = Vec::new();
    for k0 in 0..cells.len() {
        if seen[k0] { continue; }
        let mut st = vec![k0]; seen[k0] = true; let mut top: Vec<(usize, usize)> = Vec::new();
        while let Some(k) = st.pop() {
            let (x, y) = cells[k];
            if top.is_empty() || y < top[0].1 { top.clear(); top.push((x, y)); } else if y == top[0].1 { top.push((x, y)); }
            for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy); if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 { continue; }
                if let Some(&j) = id.get(&(ny as usize * w + nx as usize)) { if !seen[j] { seen[j] = true; st.push(j); } }
            }
        }
        top.sort(); let (x, y) = top[top.len() / 2];
        if out.len() < 16 { out.push((x as f32 + 0.5, y as f32 + 0.5)); }
    }
    out
}

/// 테슬라 코일 불꽃 (공기 절연 파괴): 단자 전압 V(TESLA_KV, 기본 400 kV)를 긴 불꽃의 평균 파괴 세기 E_b(0.5 MV/m, 1기압·20°C)로 나눈 거리까지 튄다.
/// 기체의 파괴 세기는 기체 밀도에 비례한다(파셴 법칙의 높은 pd 쪽): E_b = E_b0 × (p/p0) × (T0/T). 그래서 기압이 낮거나 공기가 뜨거우면 더 멀리 튄다.
/// 그 거리 안에서 가장 '끌리는' 물체(전도체는 2.5배 가까이 친다, 번개와 같은 규칙)로 휘어 가며 긋고, 없으면 거리의 1/3쯤 짧은 가지 방전만 낸다.
pub fn tesla_arc(e: &mut Engine, x: f32, y: f32) {
    let (w, h) = (e.w as usize, e.h as usize);
    let tesla = e.db.id("TESLA"); let mtw = e.db.mtw * 4;
    let mut occ = vec![0u8; w * h]; // 1 물체, 2 전도체, 3 코일
    for s in 0..e.rb.n {
        let t = e.rb.data[s * 8 + 1][0].round() as usize; if t == 0 || !(1..=3).contains(&e.db.mats[t].kind) { continue; }
        let p = e.rb.data[s * 8]; let (cx, cy) = (p[0] as usize, p[1] as usize); if cx >= w || cy >= h { continue; }
        occ[cy * w + cx] = if t == tesla { 3 } else if e.db.table[t * mtw + 15] > 0.5 { 2 } else { 1 };
    }
    let kv = std::env::var("TESLA_KV").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(400.0);
    let air = e.air_at(x, y - 2.0);
    let p_kpa = (101.325 + 5.0 * air.p).max(1.0);
    // 뜨거운 공기(지난 불꽃이 데운 길)는 덜 버티지만 공기 칸 평균이라 단자 바로 옆 불꽃 열로 끝없이 길어지지 않게 밀도 비는 0.5까지만
    let rel = (p_kpa / 101.325).max(0.02) * (293.15 / (air.temp_c + 273.15).max(50.0)).clamp(0.5, 1.5);
    let reach = (kv * 1e3 / (0.5e6 * rel) / crate::engine::CELL_M).clamp(2.0, 400.0);
    // 끌리는 곳: 단자에서 reach 안, 코일이 아닌 물체 (전도체는 거리/2.5). 바닥(화면 아래 끝)도 땅
    let r = reach.ceil() as i32; let mut best: Option<(f32, f32, f32)> = None;
    for dy in -r..=r { for dx in -r..=r {
        let (cx, cy) = (x as i32 + dx, y as i32 + dy); if cx < 0 || cy < 0 || cx >= w as i32 || cy >= h as i32 { continue; }
        let o = occ[cy as usize * w + cx as usize]; if o == 0 || o == 3 { continue; }
        let d = ((dx * dx + dy * dy) as f32).sqrt(); if d > reach { continue; }
        let sc = d / if o == 2 { 2.5 } else { 1.0 };
        if best.is_none_or(|b| sc < b.2) { best = Some((cx as f32 + 0.5, cy as f32 + 0.5, sc)); }
    } }
    if best.is_none() && (h as f32 - 1.0 - y) <= reach { best = Some((x, h as f32 - 1.0, h as f32 - 1.0 - y)); }
    let (tx, ty, hit_target) = match best { Some(b) => (b.0, b.1, true), None => {
        let a = (e.fx.rand() - 0.5) * 2.4 - std::f32::consts::FRAC_PI_2; let l = reach * (0.2 + 0.15 * e.fx.rand());
        (x + a.cos() * l, y + a.sin() * l, false) } };
    let blocked = |px: f32, py: f32| -> u8 { let (cx, cy) = (px as isize, py as isize); if cx < 0 || cy < 0 || cx >= w as isize || cy >= h as isize { 1 } else { occ[cy as usize * w + cx as usize] } };
    // 단자 위·옆 빈칸에서 출발
    let mut p = (x, y - 1.0);
    let mut path = vec![p]; let mut segs: Vec<([f32; 4], f32, f32)> = Vec::new();
    let maxs = (reach * 3.0) as usize + 8;
    let mut dir = { let (dx, dy) = (tx - p.0, ty - p.1); let l = (dx * dx + dy * dy).sqrt().max(1e-3); (dx / l, dy / l) };
    let mut reached = false;
    for _ in 0..maxs {
        let (gx, gy) = (tx - p.0, ty - p.1); let gl = (gx * gx + gy * gy).sqrt();
        if gl < 1.2 { reached = true; break; }
        let a = (e.fx.rand() - 0.5) * 1.1; let (c, s) = (a.cos(), a.sin());
        let mut nd = (dir.0 * c - dir.1 * s, dir.0 * s + dir.1 * c);
        nd = (nd.0 * 0.65 + gx / gl * 0.35, nd.1 * 0.65 + gy / gl * 0.35);
        let l = (nd.0 * nd.0 + nd.1 * nd.1).sqrt().max(1e-3); nd = (nd.0 / l, nd.1 / l);
        let len = (1.0 + e.fx.rand() * 2.5).min(gl);
        let mut q = p; let mut t = 0.0; let mut stop = false;
        while t < len { t += 0.5; let c = (p.0 + nd.0 * t, p.1 + nd.1 * t); let b = blocked(c.0, c.1); if b != 0 && b != 3 { stop = true; break; } q = c; }
        segs.push(([p.0, p.1, q.0, q.1], 1.0, if hit_target { 0.8 } else { 0.5 }));
        path.push(q); p = q; dir = nd;
        if stop { reached = true; break; }
    }
    // 가는 가지 몇 개
    for k in 1..path.len().saturating_sub(1) {
        if e.fx.rand() < 0.15 { let o = path[k]; let a = (e.fx.rand() - 0.5) * 3.0; let l = 1.0 + e.fx.rand() * 3.0;
            segs.push(([o.0, o.1, o.0 + (dir.0 * a.cos() - dir.1 * a.sin()) * l, o.1 + (dir.0 * a.sin() + dir.1 * a.cos()) * l], 0.7, 0.35)); }
    }
    e.fx.arc_pending.extend(segs.iter().filter(|s| s.2 > 0.4).take(96).map(|s| s.0));
    e.fx.segs.extend(segs.iter().copied());
    // 불꽃 길에 플라스마 입자는 새로 만들지 않는다: 몇 J짜리 불꽃이라 번개처럼 뜨거운 기체 덩어리를 남기지 않고(남기면 식으며 불·연기가 됐다),
    // 그 길에 이미 있던 기체만 GPU 선분 계산이 달군다
    // 딱 소리(작은 압력파): 맞은 곳에서만
    if hit_target && reached { let end = *path.last().unwrap(); e.air_point(Boom { x: end.0, y: end.1, r: 2.0, pow: [0.0, 0.0, 0.6, 0.0] }); }
    e.fx.arcs += 1; if hit_target && reached { e.fx.arc_hits += 1; e.fx.arc_len_sum += path.windows(2).map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt()).sum::<f32>() as f64; }
    e.fx.arc_reach = reach;
}

pub fn fine_spark() -> bool { std::env::var("FINE_SPARK").map(|v| v != "0").unwrap_or(true) }
fn fine_streak() -> f32 { std::env::var("FINE_STREAK").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(160.0) }
/// 잔 파편 자리: 공기 저항 ½ρC_dA v²로 느려지는 구(v = v0/(1+k·v0·t), 간 거리 ln(1+k·v0·t)/k)
/// k[8]: 처음 자리에서 진행 방향으로 벽(덩어리·고정 고체)까지 거리. 줄이 벽을 뚫고 그려지지 않게 그 앞에서 멈춘다 (SPARK_WALL=0이면 예전)
fn spark_d(k: &[f32; 9], t: f32) -> f32 { (1.0 + k[5] * k[4] * t).ln() / k[5] }
fn spark_at(k: &[f32; 9], t: f32) -> (f32, f32) { let d = spark_d(k, t).min(k[8]); (k[0] + k[2] * d, k[1] + k[3] * d) }
/// FINE_SPARK: 이번 읽기에 새로 후면 파편(F_SPALL, 덩어리 밖)이 된 뜨겁고 빠른 금속 입자마다 잔 파편 FINE_N개를 그 자리에서 낸다.
/// 크기 0.5~2 mm 구(공기 감속 k = 0.9/(ρ_금속·d) 1/m), 방향은 입자 진행 방향 ±FINE_CONE°, 속도 0.7~1.05배, 온도는 입자 온도. 복사 냉각은 mm 쇠구슬이 수백 K/s라 무시
fn fine_sparks(e: &mut Engine, n: usize, fs: f32) {
    e.fx.spark_fs = fs;
    for k in e.fx.sparks.iter_mut() { k[6] += fs; }
    let (w, h) = (e.w as f32, e.h as f32);
    e.fx.sparks.retain(|k| { let (x, y) = spark_at(k, k[6]); let v = k[4] / (1.0 + k[5] * k[4] * k[6]); x > -2.0 && y > -2.0 && x < w + 2.0 && y < h + 2.0 && v * crate::engine::CELL_M > 30.0 && k[6] < 2.0 && spark_d(k, (k[6] - fs).max(0.0)) < k[8] });
    let nk = std::env::var("FINE_N").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(8);
    let cone = std::env::var("FINE_CONE").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(15.0).to_radians();
    let tmin = std::env::var("FINE_TMIN").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(450.0);
    let metals: Vec<usize> = ["TUNG", "STEEL", "METAL", "COPPER", "LEAD", "ALUM", "TITAN", "DU", "IRON"].iter().filter_map(|k| e.db.ids.get(*k).copied()).collect();
    let molten = e.db.id("MOLTEN");
    let cs = crate::engine::CELL_M / crate::engine::sub_s(e.db.sub);   // 칸/세부단계 → m/s
    let mut now = std::collections::HashSet::new();
    let wall_clip = std::env::var("SPARK_WALL").map(|v| v != "0").unwrap_or(true);
    let shear_on = std::env::var("SHEAR_BAND").map(|v| v != "0").unwrap_or(true);
    let shear_w = std::env::var("SHEAR_W").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(2.0);
    let shear_beta = std::env::var("SHEAR_BETA").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.5);
    // 덩어리·고정에 붙은 고체 칸 (잔 파편이 나온 판 뒷면을 거슬러 찾을 때). 처음 필요할 때 한 번 만든다
    let (wi, hi) = (e.w as usize, e.h as usize); let mut body: Vec<u8> = Vec::new();
    for s in 0..n {
        let q = e.rb.data[s * 8 + 1]; let t = q[0].round() as usize; if t == 0 { continue; }
        let r = e.rb.data[s * 8 + 2]; if (r[1] as i32) & 512 == 0 || r[0] > 0.5 { continue; }
        let bt = if t == molten { q[3].round() as usize } else { t }; if !metals.contains(&bt) { continue; }
        let p = e.rb.data[s * 8]; let vms = (p[2] * p[2] + p[3] * p[3]).sqrt() * cs;
        // SHEAR_BAND(화면만, 기본 켬, SHEAR_BAND=0이면 끔): 1칸(1 cm) 입자 온도는 그 안의 평균이다. 마개·구멍이 떨어져 나갈 때 소성 일은 얇은 단열 전단띠에 몰리고
        // (Taylor–Quinney로 소성 일의 ~90%가 열, 그중 SHEAR_BETA 몫이 띠에서 남), 판 뒤로 쏟아지는 mm 잔 파편은 바로 그 띠가 부서진 것이다.
        // 띠 두께 SHEAR_W mm가 입자 1 cm 중 차지하는 비율 f = w/10 이면 띠 온도 상승 = 평균 상승 × β / f (녹는점 1450°C에서 멈춤).
        // 입자의 물리 온도·열 장부는 그대로 두고, 잔 파편 빛 줄의 문턱·색에만 띠 온도를 쓴다 (띠 열 β·Q + 나머지 (1−β)·Q = Q, 합은 같음)
        let tb = if shear_on { let f = (shear_w / 10.0).clamp(0.01, 1.0); (20.0 + (q[1] - 20.0).max(0.0) * shear_beta / f).min(1450.0).max(q[1]) } else { q[1] };
        if tb < tmin || vms < 150.0 { continue; }
        now.insert(s as u32);
        if e.fx.spark_prev.contains(&(s as u32)) || e.fx.sparks.len() + nk > 448 { continue; }
        let rho = e.db.table[bt * e.db.mtw * 4 + 1].max(1.0) * 1000.0; let (ux, uy) = (p[2] / (vms / cs), p[3] / (vms / cs));
        // 읽기 사이(실시간 한 프레임 17 ms면 수십 m)에 조각이 이미 멀리 갔을 수 있다: 진행 방향 반대로 거슬러 판(덩어리·고정 고체)에 닿는 데까지가
        // 잔 파편이 나온 자리. 거기서부터 그만큼 날아온 시간으로 시작한다 (곧게 난다고 봄, 600칸까지)
        if body.is_empty() { body = vec![0u8; wi * hi]; for j in 0..n { let qj = e.rb.data[j * 8 + 1]; let tj = qj[0].round() as usize; if tj == 0 || e.db.mats[tj].kind != 1 { continue; }
            let rj = e.rb.data[j * 8 + 2]; if rj[0] < 0.5 && (rj[1] as i32) & 1 == 0 { continue; } let pj = e.rb.data[j * 8]; let (x, y) = (pj[0] as usize, pj[1] as usize);
            // 2 = 빠르게 움직이는 덩어리(구멍을 막 빠져나가는 탄 등): 뒤로 거슬러 찾을 때는 벽이지만 빛 줄을 자르지는 않는다 (뒷벽 구멍 밖 부채꼴이 바로 앞 탄에 막혀 사라졌었음)
            if x < wi && y < hi { body[y * wi + x] = if (pj[2] * pj[2] + pj[3] * pj[3]).sqrt() * cs > 50.0 { 2 } else { 1 }; } } }
        let mut back = 0.0f32;
        for k in 0..600 { let (x, y) = (p[0] - ux * k as f32, p[1] - uy * k as f32); if x < 0.0 || y < 0.0 || x >= wi as f32 || y >= hi as f32 { break; } if body[y as usize * wi + x as usize] != 0 { back = (k as f32 - 1.0).max(0.0); break; } }
        let (bx, by) = (p[0] - ux * back, p[1] - uy * back);
        for _ in 0..nk {
            let a = (e.fx.rand() + e.fx.rand() + e.fx.rand() - 1.5) * cone * 1.4; let (ca, sa) = (a.cos(), a.sin());
            let d_m = 0.0005 + 0.0015 * e.fx.rand();
            let kc = 0.9 / (rho * d_m) * crate::engine::CELL_M;
            let v0 = vms * (0.7 + 0.35 * e.fx.rand()) / crate::engine::CELL_M;
            let (ox, oy) = (e.fx.rand() - 0.5, e.fx.rand() - 0.5);
            let t0 = if back > 0.0 { ((kc * back).exp() - 1.0) / (kc * v0) } else { 0.0 };
            let (sx, sy, dx, dy) = (bx + ox, by + oy, ux * ca - uy * sa, ux * sa + uy * ca);
            // 벽까지 거리: 1칸부터 반 칸씩 걸어 덩어리·고정 고체 칸을 만나면 그 앞까지 (나온 판 바로 옆에서 시작하니 첫 칸은 건너뜀)
            let mut dm = f32::MAX;
            if wall_clip { let mut t = 1.0f32; while t < 900.0 { let (x, y) = (sx + dx * t, sy + dy * t); if x < 0.0 || y < 0.0 || x >= wi as f32 || y >= hi as f32 { break; } if body[y as usize * wi + x as usize] == 1 { dm = (t - 0.5).max(0.0); break; } t += 0.5; } }
            e.fx.sparks.push([sx, sy, dx, dy, v0, kc, t0, tb, dm]);
        }
    }
    e.fx.spark_prev = now;
}
