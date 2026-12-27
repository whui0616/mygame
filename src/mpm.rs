//! 판 휨: 판 입자 연속체 계산 (MLS-MPM, shaders/mpm.wgsl). 고정된 납작한 연성 금속판의 입자를 판 입자(F_LSM)로 표시하고,
//! 세부 단계마다 shape 다음에 작업 그룹 하나로 MPM 작은 단계 여러 번을 푼다. 판 입자가 없으면 아무것도 하지 않는다.
//! 작은 단계 수는 탄성파가 한 단계에 0.3칸 넘게 못 가도록 (CFL) 정하고, 상한(MPM_MAXIT)에 걸리면 그 세부 단계만 탄성을 그만큼 무르게 한다
//! (느린 장면은 싸게, 빠른 탄으로 세부 단계가 잘게 쪼개질 때는 실제 강철에 가깝게).
use eframe::wgpu;
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct MU { n: u32, iters: u32, dti: f32, vs: f32, mu: f32, la: f32, ys: f32, fail: f32, sdt: f32, stamp: u32, heat: f32, pinf: f32, vol: f32, q1: f32, q2: f32, q3: f32 }
/// 판 입자 최대 수
pub const MAXP: u32 = 32768;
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
    /// 다음에 넣는 판 입자의 깊이 방향 받침 [κ (1/s²), 탄성 한계 w_y (칸)]. 0이면 없음 (set_support)
    pub sup: [f32; 2],
    /// 받침 판 두께 (칸)
    pub sup_t: f32,
}

impl Mpm {
    pub fn new(d: &wgpu::Device, consts: &str, mat: &wgpu::Buffer, st: &wgpu::Buffer, xfer: &wgpu::Buffer, w: u32, h: u32) -> Self {
        // 공유 메모리 격자 마디 수: 마디마다 i32 3개, 나머지 몇 바이트는 다른 공유 변수
        // GPU마다 공유 메모리가 달라(데스크탑·노트북 48 KB → 4074 마디, 클라우드 32 KB → 2709) 같은 판이 GPU에 따라 판으로 바뀌는지·빠른 길 창을 핀 둘레로 자르는지가 갈렸다.
        // 모든 GPU가 보장하는 32 KB 기준(MPM_NW, 기본 2709)으로 묶어 어디서나 같은 길을 타게 한다. MPM_NW=0이면 예전(장치 한계 그대로)
        let dev = ((d.limits().max_compute_workgroup_storage_size as u64).saturating_sub(256) / 12).clamp(64, 8192);
        let cap = std::env::var("MPM_NW").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or((32768 - 256) / 12);
        let nw = if cap == 0 { dev } else { dev.min(cap) };
        // 번지기: YV = 닿은 금속이 항복하는 충돌 속도(항복 변형률 × 탄성파 속도, 기본 25 m/s, 칸/초로). YK = 가장자리 강체 입자가 받은 응력이 항복의 이 배수를 넘으면 그 입자도 휜다
        let ev = |k: &str, v: f64| std::env::var(k).ok().and_then(|s| s.parse::<f64>().ok()).unwrap_or(v);
        let (yv, yk) = (ev("MPM_YSTRAIN", 0.005) * ev("MPM_C", 5000.0) / CELL_M, ev("PLATE_YK", 0.5));
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("mpm"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\nconst NW: u32 = {nw}u;\nconst YV: f32 = {:.1};\nconst YK: f32 = {:.4};\nconst SUP_ZETA: f32 = {:.4};\nconst SUP_HARD: f32 = {:.4};\nconst SUP_TEAR: f32 = {:.4};\n{}", yv, yk, std::env::var("PLATE_ZETA").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0), std::env::var("PLATE_HARD").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(10.0), std::env::var("PLATE_TEAR").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1e9), include_str!("shaders/mpm.wgsl")).into()) });
        let sb = |l: &str, n: u64, extra: wgpu::BufferUsages| d.create_buffer(&wgpu::BufferDescriptor { label: Some(l), size: n.max(16), usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | extra, mapped_at_creation: false });
        let nodes = w as u64 * h as u64;
        let lst = sb("mpm_lst", MAXP as u64 * 8, wgpu::BufferUsages::empty());
        let ms = sb("mpm_ms", MAXP as u64 * 112, wgpu::BufferUsages::COPY_SRC);
        let gr = sb("mpm_gr", nodes * 16, wgpu::BufferUsages::empty());
        let stp = sb("mpm_stp", nodes * 4, wgpu::BufferUsages::empty());
        let nl = sb("mpm_nl", MAXP as u64 * 9 * 4, wgpu::BufferUsages::empty());
        let ctr = sb("mpm_ctr", 256, wgpu::BufferUsages::COPY_SRC);
        let ub = d.create_buffer(&wgpu::BufferDescriptor { label: Some("mpm_u"), size: std::mem::size_of::<MU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let p = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("mpm"), layout: None, module: &m, entry_point: Some("step"), compilation_options: Default::default(), cache: None });
        let al = sb("mpm_al", MAXP as u64 * 4 + 64, wgpu::BufferUsages::COPY_SRC); let mk = sb("mpm_mk", nodes * 8, wgpu::BufferUsages::empty());
        let g = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("mpm"), layout: &p.get_bind_group_layout(0), entries: &[
            ent(0, mat), ent(1, st), ent(2, &lst), ent(3, &ms), ent(4, &gr), ent(5, &stp), ent(6, &nl), ent(7, &ctr), ent(8, &ub), ent(9, xfer), ent(10, &al),
        ] });
        let pre = |n: &str, es: &[wgpu::BindGroupEntry<'_>]| { let p = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(n), layout: None, module: &m, entry_point: Some(n), compilation_options: Default::default(), cache: None });
            let g = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(n), layout: &p.get_bind_group_layout(0), entries: es }); (p, g) };
        let pg = [pre("near", &[ent(1, st), ent(2, &lst), ent(3, &ms), ent(8, &ub), ent(11, &mk)]), pre("grow", &[ent(1, st), ent(2, &lst), ent(3, &ms), ent(8, &ub), ent(10, &al), ent(11, &mk)])];
        let env = |k: &str, v: f64| std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(v);
        Self { ctr, nw, pg, al, fresh: true, p, g, ub, lst, ms, items: Vec::new(), stamp: 1, prof: std::env::var("MPM_PROF").ok().and_then(|v| v.parse().ok()).unwrap_or(0),
            c: env("MPM_C", 5000.0), nu: env("MPM_NU", 0.3), ystr: env("MPM_YSTRAIN", 0.005), wake: env("MPM_WAKE", 0.3), fail: env("MPM_FAIL", 0.35) as f32, maxit: env("MPM_MAXIT", 400.0) as u32, cfl: env("MPM_CFL", 0.7),
            heat: env("MPM_HEAT", 1.0) as f32, pinf: env("MPM_PINF", 0.25) as f32, last_iters: Default::default(), sup: [0.0; 2], sup_t: 0.0 }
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
    /// 깊이 방향 받침: 2D 칸 한 줄은 깊이 1 cm 조각이라, 탄 폭만 한 자리를 누르면 실제 판(깊이 방향으로도 이어짐)이 받쳐 주는 몫이 빠진다.
    /// 그 몫을 판 두께 t, 눌린 자리 크기 ℓ(칸)인 판의 굽힘으로 어림한다: κ = c²t²/(4ℓ⁴) (깊이 방향 굽힘 D·w/ℓ⁴ ÷ ρt),
    /// 탄성 한계 처짐 w_y = 2·ε_y·ℓ²/t. 넘으면 쉼 자리가 따라가며(소성) 그 일은 열이 된다
    pub fn set_support(&mut self, t: f32, l: f32) {
        let kf = std::env::var("PLATE_KF").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
        let wf = std::env::var("PLATE_WF").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
        self.sup_t = t;
        if kf <= 0.0 || t <= 0.0 || l <= 0.0 { self.sup = [0.0; 2]; return; }
        let cc = (self.c / CELL_M) as f32;
        self.sup = [kf * cc * cc * t * t / (4.0 * l.powi(4)), wf * 2.0 * self.ystr as f32 * l * l / t];
    }
    pub fn live(&self) -> bool { !self.items.is_empty() }
    /// 장면을 지울 때
    pub fn reset(&mut self) { self.items.clear(); self.fresh = true; }
    /// 판 하나(입자 번호들, 덩어리 번호)를 판 입자로. 자리가 없으면 false
    pub fn add(&mut self, q: &wgpu::Queue, mem: &[u32], g: u32) -> bool { self.add_graded(q, mem, g, &[]) }
    /// add와 같되 자리마다 깊이 받침(굳기 κ·탄성 한계 w_y)에 배수 gr[j]를 곱한다 (비면 1): 닻 고리 쪽으로 갈수록 서서히 굳게 해 고리에서 꺾이지 않게
    pub fn add_graded(&mut self, q: &wgpu::Queue, mem: &[u32], g: u32, gr: &[f32]) -> bool { self.add_state(q, mem, g, gr, 0.0) }
    /// 표적의 연성 금속 입자를 '대기'로 올린다: 강체 그대로 있다가 날아온 것이 닿거나 이웃 판 입자가 준 응력이 항복에 가까워지면 셰이더(grow)가 판 입자로 바꾼다
    pub fn add_waiting(&mut self, q: &wgpu::Queue, mem: &[u32], g: u32, gr: &[f32]) -> bool { self.add_state(q, mem, g | 0x4800_0000, gr, 4.0) }
    /// 날아가는 것(탄)의 입자: 판 입자가 되지 않고, 덩어리 g의 대기 입자를 닿는 자리에서 깨우기만 한다
    pub fn add_strikers(&mut self, q: &wgpu::Queue, mem: &[u32], g: u32) -> bool { self.add_state(q, mem, g, &[], 5.0) }
    fn add_state(&mut self, q: &wgpu::Queue, mem: &[u32], g: u32, gr: &[f32], w: f32) -> bool {
        if self.items.len() + mem.len() > MAXP as usize { return false; }
        let k0 = self.items.len();
        let l: Vec<[u32; 2]> = mem.iter().map(|&s| [s, g]).collect();
        q.write_buffer(&self.lst, k0 as u64 * 8, bytemuck::cast_slice(&l));
        // 자리마다 7칸: F, C, x·v, 적은 속도·εp·상태, 세부 단계 시작 자리, 깊이 방향 받침(쉼 자리 xy, κ, 탄성 한계 w_y), 잠든 자리
        let mut z = vec![[0.0f32; 4]; mem.len() * 7]; for j in 0..mem.len() { z[j * 7 + 3] = [0.0, 0.0, 0.0, w]; z[j * 7 + 4] = [0.0, 0.0, self.sup_t, 0.0]; let f = gr.get(j).copied().unwrap_or(1.0); z[j * 7 + 5] = [0.0, 0.0, self.sup[0] * f, self.sup[1] * f]; }
        q.write_buffer(&self.ms, k0 as u64 * 112, bytemuck::cast_slice(&z));
        self.items.extend(mem.iter().map(|&s| (s, g)));
        true
    }
    /// 이미 판 입자인 덩어리 g의 깊이 받침(κ·w_y)을 지금 받침값(set_support) × f(입자 번호)로 다시 쓴다 (쉼 자리 xy는 그대로)
    pub fn regrade(&self, q: &wgpu::Queue, g: u32, f: &dyn Fn(u32) -> f32) {
        for (k, it) in self.items.iter().enumerate() {
            if it.1 & 0x8000_0000 != 0 || it.1 & 0x07ff_ffff != g { continue; }
            let m = f(it.0); q.write_buffer(&self.ms, k as u64 * 112 + 5 * 16 + 8, bytemuck::cast_slice(&[self.sup[0] * m, self.sup[1] * m]));
        }
    }
    /// 덩어리 g(None이면 모두)를 다시 강체로
    pub fn remove(&mut self, q: &wgpu::Queue, g: Option<u32>) {
        for (k, it) in self.items.iter().enumerate() {
            if g.is_none_or(|x| x == it.1 & 0x07ff_ffff) { q.write_buffer(&self.ms, k as u64 * 112 + 48, bytemuck::cast_slice(&[0.0f32, 0.0, 0.0, 3.0])); }
        }
    }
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
        let vs = 60.0 * sub as f64;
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
            ys: (e * self.ystr / RHO * c2) as f32, fail: self.fail, sdt: sdt as f32, stamp: self.stamp, heat: self.heat, pinf: self.pinf, vol: (CELL_M * CELL_M) as f32, q1: (self.wake / CELL_M) as f32, q2: (std::env::var("MPM_DBGB").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) as u32 | if std::env::var("PIN_HEAT").is_ok() { 0 } else { 262144 } | if std::env::var("ANC_JB_ONLY").is_ok() { 0 } else { 8192 }) as f32, q3: if std::env::var("MPM_SLOW").is_ok() { 1.0 } else { 0.0 } };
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
    }
}

fn ent(b: u32, r: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: b, resource: r.as_entire_binding() } }
