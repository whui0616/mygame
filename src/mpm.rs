//! 판 휨: 판 입자 연속체 계산 (MLS-MPM, shaders/mpm.wgsl). 고정된 납작한 연성 금속판의 입자를 판 입자(F_LSM)로 표시하고,
//! 세부 단계마다 shape 다음에 작업 그룹 하나로 MPM 작은 단계 여러 번을 푼다. 판 입자가 없으면 아무것도 하지 않는다.
//! 작은 단계 수는 탄성파가 한 단계에 0.3칸 넘게 못 가도록 (CFL) 정하고, 상한(MPM_MAXIT)에 걸리면 그 세부 단계만 탄성을 그만큼 무르게 한다
//! (느린 장면은 싸게, 빠른 탄으로 세부 단계가 잘게 쪼개질 때는 실제 강철에 가깝게).
use eframe::wgpu;
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct MU { n: u32, iters: u32, dti: f32, vs: f32, mu: f32, la: f32, ys: f32, fail: f32, sdt: f32, stamp: u32, heat: f32, pinf: f32, vol: f32, q1: f32, q2: f32, q3: f32 }
/// 판 입자 최대 수
pub const MAXP: u32 = 131072;
const CELL_M: f64 = 0.0109;
/// 강철 한 칸 질량(7.85 g)을 칸 부피로 나눈 밀도 (kg/m³)
const RHO: f64 = 7.85e-3 / (CELL_M * CELL_M * CELL_M);

pub struct Mpm {
    ctr: wgpu::Buffer, nw: u64, pub prof: u32,
    /// 번지기 앞 단계 [near, grow] (mpm.wgsl)
    pg: [(wgpu::ComputePipeline, wgpu::BindGroup); 2], al: wgpu::Buffer, fresh: bool,
    p: wgpu::ComputePipeline, g: wgpu::BindGroup, ub: wgpu::Buffer, lst: wgpu::Buffer, ms: wgpu::Buffer,
    /// 판으로 바꾼 입자 (번호, 덩어리). 목록에서 빼지 않고 되돌린 것은 GPU 상태로 끈다 (장면을 지울 때 비움)
    pub items: Vec<(u32, u32)>,
    stamp: u32,
    pub c: f64, pub nu: f64, pub ystr: f64, pub wake: f64, pub fail: f32, pub maxit: u32, pub cfl: f64, pub heat: f32, pub pinf: f32,
    /// 이번 세부 단계 MPM 작은 단계 수 (확인용)
    pub last_iters: std::cell::Cell<u32>,
    /// 여러 묶음 길 (창이 커서 전역 길로 도는 큰 휨): [mP0, mGP0, mGP1, mE, mG0, mG1] 와 끝내기 stepB. multi = GPU가 알려 온 전역 길 입자 수, 0이면 기록 안 함
    mp: Vec<wgpu::ComputePipeline>, mg: wgpu::BindGroup, pb: (wgpu::ComputePipeline, wgpu::BindGroup), pub multi: u32, keep: u32, big: u32, keep_n: u32, mon: bool,
    /// 빠른 탄이 있어 세부 단계를 잘게 쪼갠 프레임: 읽기를 기다리면 맞는 프레임이 다 지나가므로 여러 묶음 패스를 미리 기록해 둔다 (안 쓰면 셰이더가 바로 끝남)
    spec: bool,
}

impl Mpm {
    pub fn new(d: &wgpu::Device, consts: &str, mat: &wgpu::Buffer, st: &wgpu::Buffer, xfer: &wgpu::Buffer, w: u32, h: u32) -> Self {
        // 공유 메모리 격자 마디 수: 마디마다 i32 3개, 나머지 몇 바이트는 다른 공유 변수
        // GPU마다 공유 메모리가 달라(데스크탑·노트북 48 KB → 4074 마디, 클라우드 32 KB → 2709) 같은 판이 GPU에 따라 판으로 바뀌는지·빠른 길 창을 핀 둘레로 자르는지가 갈렸다.
        // 이제 어느 길로 풀어도 답이 같아(크기 한계 없음) 3840마디까지 쓴다(MPM_NW). MPM_NW=0이면 예전(장치 한계 그대로)
        let dev = ((d.limits().max_compute_workgroup_storage_size as u64).saturating_sub(256 + 2048 + 512) / 12).clamp(64, 8192);
        let cap = std::env::var("MPM_NW").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(3840);
        let nw = if cap == 0 { dev } else { dev.min(cap) };
        // 번지기: YV = 닿은 금속이 항복하는 충돌 속도(항복 변형률 × 탄성파 속도, 기본 25 m/s, 칸/초로). YK = 가장자리 강체 입자가 받은 응력이 항복의 이 배수를 넘으면 그 입자도 휜다
        let ev = |k: &str, v: f64| std::env::var(k).ok().and_then(|s| s.parse::<f64>().ok()).unwrap_or(v);
        let (yv, yk) = (ev("MPM_YSTRAIN", 0.005) * ev("MPM_C", 5000.0) / CELL_M, ev("PLATE_YK", 0.5));
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("mpm"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\nconst LIMIT: bool = {};\nconst GEP: f32 = {:.5};\nconst DAMP: f32 = {:.3};\nconst DMPE: f32 = {:.3};\nconst NW: u32 = {nw}u;\nconst TM: u32 = NW / 16u;\nconst TR: u32 = 12u;\nconst YV: f32 = {:.1};\nconst YK: f32 = {:.4};\nconst SUP_ZETA: f32 = {:.4};\nconst SUP_HARD: f32 = {:.4};\nconst SUP_TEAR: f32 = {:.4};\n{}", std::env::var("MPM_LIMIT").is_ok_and(|v| v == "1"), ev("PLATE_EP", 0.03), ev("PLATE_DAMP", 1000.0), ev("PLATE_DMPE", 6.0), yv, yk, std::env::var("PLATE_ZETA").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0), std::env::var("PLATE_HARD").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(10.0), std::env::var("PLATE_TEAR").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1e9), include_str!("shaders/mpm.wgsl")).into()) });
        let sb = |l: &str, n: u64, extra: wgpu::BufferUsages| d.create_buffer(&wgpu::BufferDescriptor { label: Some(l), size: n.max(16), usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | extra, mapped_at_creation: false });
        let nodes = w as u64 * h as u64;
        let lst = sb("mpm_lst", MAXP as u64 * 8, wgpu::BufferUsages::COPY_SRC);
        let ms = sb("mpm_ms", MAXP as u64 * 112, wgpu::BufferUsages::COPY_SRC);
        let gr = sb("mpm_gr", nodes * 32, wgpu::BufferUsages::empty());
        let stp = sb("mpm_stp", nodes * 4, wgpu::BufferUsages::empty());
        let nl = sb("mpm_nl", MAXP as u64 * 9 * 4 * 2, wgpu::BufferUsages::empty());
        let ctr = sb("mpm_ctr", 256, wgpu::BufferUsages::COPY_SRC);
        let ub = d.create_buffer(&wgpu::BufferDescriptor { label: Some("mpm_u"), size: std::mem::size_of::<MU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let p = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("mpm"), layout: None, module: &m, entry_point: Some("step"), compilation_options: Default::default(), cache: None });
        let al = sb("mpm_al", MAXP as u64 * 4 + 64, wgpu::BufferUsages::COPY_SRC); let mk = sb("mpm_mk", nodes * 16, wgpu::BufferUsages::empty());
        let g = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("mpm"), layout: &p.get_bind_group_layout(0), entries: &[
            ent(0, mat), ent(1, st), ent(2, &lst), ent(3, &ms), ent(4, &gr), ent(5, &stp), ent(6, &nl), ent(7, &ctr), ent(8, &ub), ent(9, xfer), ent(10, &al),
        ] });
        let pre = |n: &str, es: &[wgpu::BindGroupEntry<'_>]| { let p = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(n), layout: None, module: &m, entry_point: Some(n), compilation_options: Default::default(), cache: None });
            let g = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(n), layout: &p.get_bind_group_layout(0), entries: es }); (p, g) };
        let pg = [pre("near", &[ent(1, st), ent(2, &lst), ent(3, &ms), ent(8, &ub), ent(11, &mk)]), pre("grow", &[ent(1, st), ent(2, &lst), ent(3, &ms), ent(8, &ub), ent(10, &al), ent(11, &mk)])];
        let en = |b: u32, ty: wgpu::BufferBindingType| wgpu::BindGroupLayoutEntry { binding: b, visibility: wgpu::ShaderStages::COMPUTE, ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let rw = wgpu::BufferBindingType::Storage { read_only: false };
        let ml = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("mpm_multi"), entries: &[en(0, wgpu::BufferBindingType::Storage { read_only: true }), en(1, rw), en(2, rw), en(3, rw), en(4, rw), en(5, rw), en(6, rw), en(7, rw), en(8, wgpu::BufferBindingType::Uniform), en(10, rw)] });
        let mg = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("mpm_multi"), layout: &ml, entries: &[ent(0, mat), ent(1, st), ent(2, &lst), ent(3, &ms), ent(4, &gr), ent(5, &stp), ent(6, &nl), ent(7, &ctr), ent(8, &ub), ent(10, &al)] });
        let mpl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("mpm_multi"), bind_group_layouts: &[Some(&ml)], immediate_size: 0 });
        let mp = ["mP0", "mGP0", "mGP1", "mE", "mG0", "mG1"].iter().map(|n| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(n), layout: Some(&mpl), module: &m, entry_point: Some(n), compilation_options: Default::default(), cache: None })).collect();
        let pb = pre("stepB", &[ent(0, mat), ent(1, st), ent(2, &lst), ent(3, &ms), ent(7, &ctr), ent(8, &ub), ent(9, xfer), ent(10, &al)]);
        let env = |k: &str, v: f64| std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(v);
        Self { ctr, nw, pg, al, fresh: true, p, g, ub, lst, ms, items: Vec::new(), stamp: 1, prof: std::env::var("MPM_PROF").ok().and_then(|v| v.parse().ok()).unwrap_or(0),
            c: env("MPM_C", 5000.0), nu: env("MPM_NU", 0.3), ystr: env("MPM_YSTRAIN", 0.005), wake: env("MPM_WAKE", 0.3), fail: env("MPM_FAIL", 0.35) as f32, maxit: env("MPM_MAXIT", 400.0) as u32, cfl: env("MPM_CFL", 0.7),
            heat: env("MPM_HEAT", 1.0) as f32, pinf: env("MPM_PINF", 0.25) as f32, last_iters: Default::default(), mp, mg, pb, multi: 0, keep: 0, big: 0, keep_n: env("MULTI_KEEP", 1.0) as u32, spec: false, mon: std::env::var("MPM_MULTI").map(|v| v != "0").unwrap_or(true) }
    }
    /// 확인용: 살아 있는 판 입자·닻 전부의 (목록 번호, 입자, 닻인지, F, x·v, 쌓인 소성, 받침 쉼 자리)
    pub fn dump_all(&self, d: &wgpu::Device, q: &wgpu::Queue) -> Vec<(usize, u32, bool, [f32; 4], [f32; 4], f32, [f32; 4])> {
        let n = self.items.len().max(1) as u64 * 112;
        let rb = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: n, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let lb = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: n / 14, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut enc = d.create_command_encoder(&Default::default()); enc.copy_buffer_to_buffer(&self.ms, 0, &rb, 0, n); enc.copy_buffer_to_buffer(&self.lst, 0, &lb, 0, n / 14); q.submit([enc.finish()]);
        rb.slice(..).map_async(wgpu::MapMode::Read, |_| {}); lb.slice(..).map_async(wgpu::MapMode::Read, |_| {}); let _ = d.poll(wgpu::PollType::wait_indefinitely());
        let (mr, ml) = (rb.slice(..).get_mapped_range().unwrap(), lb.slice(..).get_mapped_range().unwrap());
        let v: Vec<[f32; 4]> = bytemuck::cast_slice::<u8, [f32; 4]>(&mr).to_vec(); let l: Vec<[u32; 2]> = bytemuck::cast_slice::<u8, [u32; 2]>(&ml).to_vec();
        (0..self.items.len()).filter(|&k| v[k * 7 + 3][3] > 0.5).map(|k| (k, self.items[k].0, l[k][1] & 0x8000_0000 != 0, v[k * 7], v[k * 7 + 2], v[k * 7 + 3][2] + if v[k * 7 + 3][3] > 1.5 { 100.0 } else { 0.0 }, v[k * 7 + 5])).collect()
    }
    /// 확인용: 판 입자 몇 개의 상태 (F, C, x·v, 적은 속도·εp·상태)
    pub fn dump(&self, d: &wgpu::Device, q: &wgpu::Queue, ks: &[usize]) {
        let n = self.items.len().max(1) as u64 * 112;
        let rb = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: n, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut enc = d.create_command_encoder(&Default::default()); enc.copy_buffer_to_buffer(&self.ms, 0, &rb, 0, n); q.submit([enc.finish()]);
        let sl = rb.slice(..); sl.map_async(wgpu::MapMode::Read, |_| {}); let _ = d.poll(wgpu::PollType::wait_indefinitely());
        { let mr = sl.get_mapped_range().unwrap(); let v: &[[f32; 4]] = bytemuck::cast_slice(&mr);
          for &k in ks { if k < self.items.len() { let b = k * 7; eprintln!("  mpm[{k}] i={} F={:?} C={:?} xv={:?} s3={:?}", self.items[k].0, v[b], v[b + 1], v[b + 2], v[b + 3]); } }
          if std::env::var("MPM_DBG").as_deref() == Ok("fast") { let mut h: Vec<(f32, usize)> = (0..self.items.len()).filter(|&k| v[k * 7 + 3][3] > 0.5 && v[k * 7 + 3][3] < 1.5).map(|k| ((v[k * 7 + 2][2].powi(2) + v[k * 7 + 2][3].powi(2)).sqrt(), k)).collect();
            h.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap()); let nf = h.iter().filter(|x| x.0 > (self.wake / CELL_M) as f32).count();
            eprintln!("  빠른 입자 {nf}/{}", h.len()); for &(sp, k) in h.iter().take(6) { let b = k * 7; eprintln!("   k{k} |v|={sp:.2} xv={:?} s4={:?} s5={:?} 목록={:x}", v[b + 2], v[b + 4], v[b + 5], self.items[k].1); } } }
        rb.unmap();
    }
    /// 확인용: (빠른 길 세부 단계 수, 전역 길 세부 단계 수, 작은 단계 합, 공유 마디 수)
    pub fn paths(&self, d: &wgpu::Device, q: &wgpu::Queue) -> [u64; 4] {
        let rb = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: 128, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut enc = d.create_command_encoder(&Default::default()); enc.copy_buffer_to_buffer(&self.ctr, 0, &rb, 0, 128); q.submit([enc.finish()]);
        let sl = rb.slice(..); sl.map_async(wgpu::MapMode::Read, |_| {}); let _ = d.poll(wgpu::PollType::wait_indefinitely());
        let r = { let mr = sl.get_mapped_range().unwrap(); let v: &[u32] = bytemuck::cast_slice(&mr); [v[2] as u64, v[3] as u64, v[4] as u64, self.nw] }; if std::env::var("MPM_DBGB").is_ok() { let mr = sl.get_mapped_range().unwrap(); let v: &[u32] = bytemuck::cast_slice(&mr); eprintln!("    깨움 {} 마지막 입자 {} 이유 {} 조용 {} 옮김 {} 큰깨움 {} 잠든 단계 {} 받침열 {} J 소성열 {} J 소산열 {} J 맞음 {} 탄성 {} J 운동 {} J 끌기끔 {}", v[8], v[9], v[10], v[5], v[7], v[11], v[6], v[13] / 1000, v[14] / 1000, v[26] / 1000, v[15], v[27] / 1000, v[28] / 1000, v[29]); let f = |k: usize| v[k] as i32 as f32 / 256.0; eprintln!("    판 계산 에너지 사라짐 누적(음수면 생김) {} J", v[31] as i32); eprintln!("    장부x: 시작(phys) {:.1} 시작(판) {:.1} 끝(평균) {:.1} 끝(판) {:.1} 닻 {:.1}", f(16), f(18), f(20), f(22), f(24)); }
        rb.unmap(); r
    }
    /// 시험: 지금까지 (새 입자로 깬 단계, 큰 충격으로 깬 단계, 영구 변형 있던 단계, 푼 단계, 작은 단계 수, 깨운 입자)
    pub fn wake_why(&self, d: &wgpu::Device, q: &wgpu::Queue) -> [u32; 7] {
        let rb = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: 272, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut enc = d.create_command_encoder(&Default::default()); enc.copy_buffer_to_buffer(&self.ctr, 0, &rb, 0, 256); enc.copy_buffer_to_buffer(&self.al, 0, &rb, 256, 16); q.submit([enc.finish()]);
        let sl = rb.slice(..); sl.map_async(wgpu::MapMode::Read, |_| {}); let _ = d.poll(wgpu::PollType::wait_indefinitely());
        let mr = sl.get_mapped_range().unwrap(); let v: &[u32] = bytemuck::cast_slice(&mr); [v[58], v[59], v[62], v[63], v[2], v[3], v[64]]
    }
    pub fn live(&self) -> bool { !self.items.is_empty() }
    /// 장면을 지울 때
    pub fn reset(&mut self) { self.items.clear(); self.fresh = true; self.multi = 0; self.keep = 0; self.big = 0; }
    /// 세는 칸 버퍼에서 전역 길 입자 수(ctr[57]) 자리
    pub fn want_src(&self) -> (&wgpu::Buffer, u64) { (&self.ctr, 57 * 4) }
    /// GPU가 알려 온, 느린 길에 깨어 있던 입자 수 (마지막 세부 단계 값). 판이 잠깐 잠들면 0이 오는데, 바로 믿으면 다시 깬 프레임을 묶음 하나로 풀어
    /// 단계당 20 ms(여러 묶음 약 8 ms)가 걸렸다. 그래서 MULTI_KEEP번은 지난 값을 더 쓴다
    pub fn seen(&mut self, w: u32) {
        if w > 0 { self.multi = w; self.keep = self.keep_n; } else if self.keep > 0 { self.keep -= 1; } else { self.multi = 0; }
        if w > 0 { self.big = w; }
    }
    /// 큰 판에 새 입자를 넣는다: 다음 묶음은 틀림없이 깨니 미리 여러 묶음으로
    fn expect_wake(&mut self) { if self.big > 0 && self.keep_n > 0 { self.multi = self.big; self.keep = self.keep.max(1); } }
    fn many(&self) -> bool { self.mon && (self.multi > 0 || self.spec) && self.prof == 0 }
    /// 표적의 연성 금속 입자를 '대기'로 올린다: 강체 그대로 있다가 날아온 것이 닿거나 이웃 판 입자가 준 응력이 항복에 가까워지면 셰이더(grow)가 판 입자로 바꾼다
    pub fn add_waiting(&mut self, q: &wgpu::Queue, mem: &[u32], g: u32, th: &[f32]) -> bool { self.add_state(q, mem, g | 0x4800_0000, th, 4.0) }
    /// 날아가는 것(탄)의 입자: 판 입자가 되지 않고, 다른 덩어리의 대기 입자를 닿는 자리에서 깨우기만 한다
    pub fn add_strikers(&mut self, q: &wgpu::Queue, mem: &[u32]) -> bool { self.add_state(q, mem, 0, &[], 5.0) }
    /// 깊이 방향 받침: 화면은 깊이 1 cm 조각이라 실제 판이 깊이 방향으로도 이어져 받쳐 주는 몫이 빠진다. 그 몫을 그 자리 판 두께 t(칸)만으로 정한다
    /// (탄·맞을 자리는 안 봄, 모든 금속 같은 식): 눌린 자리 크기 ℓ = PLATE_SL(2)·t인 판의 굽힘 κ = c²t²/(4ℓ⁴), 탄성 한계 처짐 w_y = 2·ε_y·ℓ²/t. 넘으면 소성(열).
    /// 크기 PLATE_KF 0.1은 실제 강철판 관통 한계(BRL 식 E = 1.4e9·(지름·두께)^1.5 J, 3칸 판에 납 덩어리·강철막대 약 200 m/s)에 맞춘 값 하나를 모든 금속에 쓴다
    fn support(&self, t: f32) -> [f32; 2] {
        let ev = |k: &str, v: f32| std::env::var(k).ok().and_then(|s| s.parse::<f32>().ok()).unwrap_or(v);
        let (kf, l) = (ev("PLATE_KF", 0.1), ev("PLATE_SL", 2.0) * t); if kf <= 0.0 || t <= 0.0 || l <= 0.0 { return [0.0; 2]; }
        let cc = (self.c / CELL_M) as f32; [kf * cc * cc * t * t / (4.0 * l.powi(4)), ev("PLATE_WF", 1.0) * 2.0 * self.ystr as f32 * l * l / t]
    }
    fn add_state(&mut self, q: &wgpu::Queue, mem: &[u32], g: u32, th: &[f32], w: f32) -> bool {
        if self.items.len() + mem.len() > MAXP as usize { return false; }
        let k0 = self.items.len();
        let l: Vec<[u32; 2]> = mem.iter().map(|&s| [s, g]).collect();
        q.write_buffer(&self.lst, k0 as u64 * 8, bytemuck::cast_slice(&l));
        // 자리마다 7칸: F, C, x·v, 적은 속도·εp·상태, 세부 단계 시작 자리, 깊이 방향 받침(쉼 자리 xy, κ, 탄성 한계 w_y), 잠든 자리
        let mut z = vec![[0.0f32; 4]; mem.len() * 7]; let mut memo: std::collections::HashMap<u32, [f32; 2]> = Default::default();
        for j in 0..mem.len() { z[j * 7 + 3] = [0.0, 0.0, 0.0, w]; if let Some(&t) = th.get(j) { let s = *memo.entry(t.to_bits()).or_insert_with(|| self.support(t)); z[j * 7 + 4] = [0.0, 0.0, t, 0.0]; z[j * 7 + 5] = [0.0, 0.0, s[0], s[1]]; } }
        q.write_buffer(&self.ms, k0 as u64 * 112, bytemuck::cast_slice(&z));
        self.items.extend(mem.iter().map(|&s| (s, g)));
        true
    }
    /// 쏜 것의 입자를 대기 목록에서도 뺀다 (휜 데가 하나도 없는 통짜일 때만 부른다): 던질 때마다 '날아온 것'으로만 두어, 처음 쏜 탄과 다시 쏜 탄이 똑같이 굴게
    pub fn retire_waiting(&mut self, q: &wgpu::Queue, mem: &std::collections::HashSet<u32>) -> Vec<u32> {
        let mut gs = Vec::new();
        for (k, it) in self.items.iter_mut().enumerate() { if it.1 != 0 && mem.contains(&it.0) { q.write_buffer(&self.ms, k as u64 * 112 + 48, bytemuck::cast_slice(&[0.0f32, 0.0, 0.0, 2.0])); let g = it.1 & 0x03ff_ffff; if !gs.contains(&g) { gs.push(g); } it.1 = 0; } }
        gs
    }
    /// 날아온 것이던 입자들을 그 목록에서 뺀다 (멈춰서 이제 맞을 수 있는 것으로 올릴 때)
    pub fn retire_strikers(&mut self, q: &wgpu::Queue, mem: &std::collections::HashSet<u32>) {
        for (k, it) in self.items.iter().enumerate() { if it.1 == 0 && mem.contains(&it.0) { q.write_buffer(&self.ms, k as u64 * 112 + 48, bytemuck::cast_slice(&[0.0f32, 0.0, 0.0, 2.0])); } }
    }
    /// 덩어리 g(None이면 모두)를 다시 강체로
    pub fn remove(&mut self, q: &wgpu::Queue, g: Option<u32>) {
        for (k, it) in self.items.iter().enumerate() {
            if g.is_none_or(|x| x == it.1 & 0x07ff_ffff) { q.write_buffer(&self.ms, k as u64 * 112 + 48, bytemuck::cast_slice(&[0.0f32, 0.0, 0.0, 3.0])); }
        }
    }
    /// 목록 자리 ks의 강체 입자를 다음 세부 단계에 휨 계산에 넣는다 (닻이었으면 닻에서 뺀다)
    pub fn join(&mut self, q: &wgpu::Queue, ks: &[usize]) { if !ks.is_empty() { self.expect_wake(); } for &k in ks { q.write_buffer(&self.lst, k as u64 * 8 + 4, bytemuck::bytes_of(&((self.items[k].1 & 0x7fff_ffff) | 0x0400_0000))); } }
    /// 목록 자리 ks를 자유 판으로 표시한다 (맞은 뒤 잠들면 셰이더가 강체로 되돌림)
    pub fn mark_free(&mut self, q: &wgpu::Queue, ks: &[usize]) {
        for &k in ks { if k >= self.items.len() || self.items[k].1 & 0x2000_0000 != 0 { continue; } self.items[k].1 |= 0x2000_0000;
            q.write_buffer(&self.lst, k as u64 * 8, bytemuck::cast_slice(&[self.items[k].0, self.items[k].1])); }
    }
    /// 목록 자리 ks의 입자를 강체로 되돌린다
    pub fn detach(&self, q: &wgpu::Queue, ks: &[usize]) {
        for &k in ks { q.write_buffer(&self.ms, k as u64 * 112 + 48, bytemuck::cast_slice(&[0.0f32, 0.0, 0.0, 3.0])); }
    }
    /// sub_dt: 세부 단계 시간 비율(슬로모션·쪼갬), sub: 초당 세부 단계 기준(60·sub)
    pub fn prepare(&mut self, q: &wgpu::Queue, sub_dt: f32, sub: f32) {
        if !self.live() { return; }
        if self.fresh { self.fresh = false; q.write_buffer(&self.al, 0, &[0u8; 16]); }
        let sdt = if sub_dt <= 0.0 || sub_dt >= 1.0 { 1.0 } else { sub_dt } as f64;
        let vs = 60.0 * sub as f64; self.spec = sdt < 0.3;
        let t = sdt / vs;   // 세부 단계 하나의 실제 시간 (초)
        // 탄성은 늘 같게: 세부 단계마다 탄성을 바꾸면 쌓인 탄성 변형이 갑자기 단단해질 때 에너지가 튀어 판이 터졌다.
        // 탄성파 속도 MPM_C(m/s)로 E = ρc² (실제 강철 약 5000 m/s보다 무르게 둬 작은 단계 수를 줄인다), 항복 = E × MPM_YSTRAIN
        let e = RHO * self.c * self.c;
        let mu = e / (2.0 * (1.0 + self.nu)) / RHO; let la = e * self.nu / ((1.0 + self.nu) * (1.0 - 2.0 * self.nu)) / RHO;
        let c = ((la + 2.0 * mu).max(1e-9)).sqrt();   // P파 속도 m/s
        let k = ((c * t / (self.cfl * CELL_M)).ceil() as u32).clamp(1, self.maxit.max(1));
        let dti = t / k as f64;
        let soft = ((self.cfl * CELL_M / dti) / c).powi(2).min(1.0);   // 상한에 걸릴 때만 (MPM_MAXIT)
        let c2 = 1.0 / (CELL_M * CELL_M);   // (m/s)² → (칸/초)²
        self.last_iters.set(k);
        let u = MU { n: self.items.len() as u32, iters: if self.prof == 2 { 0 } else { k }, dti: dti as f32, vs: vs as f32, mu: (mu * soft * c2) as f32, la: (la * soft * c2) as f32,
            ys: (e * self.ystr / RHO * c2) as f32, fail: self.fail, sdt: sdt as f32, stamp: self.stamp, heat: self.heat, pinf: self.pinf, vol: (CELL_M * CELL_M) as f32, q1: (self.wake / CELL_M) as f32, q2: ((std::env::var("MPM_DBGB").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) as u32 ^ 2048) | if std::env::var("PIN_HEAT").is_ok() { 0 } else { 262144 } | if std::env::var("ANC_JB_ONLY").is_ok() { 0 } else { 8192 }) as f32, q3: if std::env::var("MPM_SLOW").is_ok() { 1.0 } else { 0.0 } + if self.many() { 2.0 } else { 0.0 } };
        self.stamp = self.stamp.wrapping_add(k + 1).max(1);
        q.write_buffer(&self.ub, 0, bytemuck::bytes_of(&u));
    }
    /// 빠른 길 공유 메모리 격자 마디 수
    pub fn nodes(&self) -> u64 { self.nw }
    pub fn dispatch(&self, cp: &mut wgpu::ComputePass<'_>) {
        if !self.live() { return; }
        // 시간 재기용 MPM_PROF: 1 = 판 계산을 아예 안 돌림, 2 = 돌리되 작은 단계 0번 (고정 비용만)
        if self.prof == 1 { return; }
        for (p, g) in &self.pg { cp.set_pipeline(p); cp.set_bind_group(0, g, &[]); cp.dispatch_workgroups((self.items.len() as u32).div_ceil(64), 1, 1); }
        cp.set_pipeline(&self.p); cp.set_bind_group(0, &self.g, &[]); cp.dispatch_workgroups(1, 1, 1);
        let n = self.last_iters.get();
        if self.many() && n > 0 {
            // 묶음 수는 지난 읽기 값으로 어림 (늘었어도 셰이더가 건너뛰며 다 돈다)
            let m = if self.multi > 0 { self.multi } else { 768 }; let np = (m + m / 8).div_ceil(64).clamp(1, 128); let nn = (m * 3 / 2).div_ceil(64).clamp(1, 192);
            cp.set_bind_group(0, &self.mg, &[]); cp.set_pipeline(&self.mp[0]); cp.dispatch_workgroups(np, 1, 1);
            for i in 0..n {
                cp.set_pipeline(&self.mp[4 + (i & 1) as usize]); cp.dispatch_workgroups(nn, 1, 1);
                cp.set_pipeline(&self.mp[if i + 1 == n { 3 } else { 1 + ((i + 1) & 1) as usize }]); cp.dispatch_workgroups(np, 1, 1);
            }
            cp.set_pipeline(&self.pb.0); cp.set_bind_group(0, &self.pb.1, &[]); cp.dispatch_workgroups(1, 1, 1);
        }
    }
}

fn ent(b: u32, r: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: b, resource: r.as_entire_binding() } }
