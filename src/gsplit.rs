//! 세부 단계마다 덩어리 나누기 (시험, GSPLIT=1, shaders/gsplit.wgsl). 읽기마다 CPU가 빠른 탄 길에 있는 덩어리를 최대 4개 고르고(gs_pick),
//! 프레임마다 그 덩어리 입자 목록과 미리 뗀 새 번호를 올린다. 패스는 shape 바로 앞에서 덩어리마다 작업그룹 하나로 돈다. 꺼져 있으면 만들지도 않는다.
use eframe::wgpu;
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct GU { nw: u32, nres: u32, brgap: f32, brmin: u32, base: f32, bmax: f32, bcur: f32, p2: u32 }

pub const GS_W: usize = 4;
pub struct Gsplit { p: wgpu::ComputePipeline, g: wgpu::BindGroup, ub: wgpu::Buffer, mem: wgpu::Buffer, cnt: wgpu::Buffer, sig: wgpu::Buffer, pub nmax: usize, pub nres: u32, pub nw: u32,
    /// 지켜보는 덩어리: 번호 → 마지막으로 고른 읽기 프레임
    pub watch: std::collections::HashMap<i64, u64>, pub list: Vec<(f32, Vec<u32>)> }
impl Gsplit {
    pub fn new(d: &wgpu::Device, consts: &str, mat: &wgpu::Buffer, cur: &wgpu::Buffer, relab: &wgpu::Buffer, np: u32) -> Option<Self> {
        if std::env::var("GSPLIT").map(|v| v == "0").unwrap_or(true) { return None; }
        // 공유 메모리: 조각 번호(4바이트 × N). 작은 GPU(16 KB)에서도 돌게 나머지 여유를 남긴다
        let nmax = (((d.limits().max_compute_workgroup_storage_size as usize).saturating_sub(1024)) / 4).clamp(256, 4096);
        let src = format!("{consts}\nconst GS_N: u32 = {nmax}u;\n{}", include_str!("shaders/gsplit.wgsl"));
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("gsplit"), source: wgpu::ShaderSource::Wgsl(src.into()) });
        let p = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("gsplit"), layout: None, module: &m, entry_point: Some("main"), compilation_options: Default::default(), cache: None });
        let mk = |l, sz: u64, u: wgpu::BufferUsages| d.create_buffer(&wgpu::BufferDescriptor { label: Some(l), size: sz, usage: u, mapped_at_creation: false });
        let st = wgpu::BufferUsages::STORAGE;
        let mem = mk("gsplit_mem", (16 + GS_W * nmax) as u64 * 4, st | wgpu::BufferUsages::COPY_DST);
        let loc = mk("gsplit_loc", np as u64 * 4, st);
        let wk = mk("gsplit_wk", (GS_W * nmax * 3) as u64 * 4, st);
        let cnt = mk("gsplit_cnt", GS_W as u64 * 4, st | wgpu::BufferUsages::COPY_DST);
        let sig = mk("gsplit_sig", GS_W as u64 * 4, st | wgpu::BufferUsages::COPY_DST);
        let ub = mk("gsplit_u", std::mem::size_of::<GU>() as u64, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        let g = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("gsplit"), layout: &p.get_bind_group_layout(0), entries: &[
            be(0, mat.as_entire_binding()), be(1, cur.as_entire_binding()), be(2, relab.as_entire_binding()), be(3, mem.as_entire_binding()),
            be(4, loc.as_entire_binding()), be(5, wk.as_entire_binding()), be(6, ub.as_entire_binding()), be(7, cnt.as_entire_binding()), be(8, sig.as_entire_binding()) ] });
        let nres = std::env::var("GSPLIT_RES").ok().and_then(|v| v.parse().ok()).unwrap_or(8);
        eprintln!("세부 단계 덩어리 나누기 켬 (덩어리당 최대 {nmax}입자, 새 번호 {nres}개씩)");
        Some(Self { p, g, ub, mem, cnt, sig, nmax, nres, nw: 0, watch: Default::default(), list: Vec::new() })
    }
    /// 이번 프레임 목록 올리기. base = 미리 뗀 새 번호의 첫 번호 (덩어리 w는 base + w·nres부터 nres개)
    pub fn prepare(&mut self, q: &wgpu::Queue, base: f32, brgap: f32, brmin: u32) {
        self.nw = self.list.len().min(GS_W) as u32;
        if self.nw == 0 { return; }
        let mut hd = vec![0u32; 16]; let mut ids: Vec<u32> = Vec::new();
        for (w, (g, m)) in self.list.iter().take(GS_W).enumerate() { hd[w * 4] = (16 + ids.len()) as u32; hd[w * 4 + 1] = m.len() as u32; hd[w * 4 + 2] = g.to_bits(); ids.extend_from_slice(m); }
        hd.extend_from_slice(&ids);
        q.write_buffer(&self.mem, 0, bytemuck::cast_slice(&hd));
        q.write_buffer(&self.cnt, 0, bytemuck::cast_slice(&[0u32; GS_W]));
        q.write_buffer(&self.sig, 0, bytemuck::cast_slice(&[u32::MAX; GS_W]));
        // 덩어리 w는 base + w·nres부터 nres개를 쓴다
        q.write_buffer(&self.ub, 0, bytemuck::bytes_of(&GU { nw: self.nw, nres: self.nres, brgap, brmin, base, bmax: envf("SPLIT_BOND_MAX", 3.0), bcur: envf("HOLE_BRIDGE_CUR", 2.0), p2: if std::env::var("GSPLIT_SIG").map(|v| v == "0").unwrap_or(false) { 0 } else { 1 } }));
    }
    pub fn dispatch(&self, cp: &mut wgpu::ComputePass<'_>) {
        if self.nw == 0 { return; }
        cp.set_pipeline(&self.p); cp.set_bind_group(0, &self.g, &[]); cp.dispatch_workgroups(self.nw, 1, 1);
    }
}

fn be(b: u32, r: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: b, resource: r } }

/// find_splits(대포 스레드 claude/shell-selfmove-fix)와 같은 규칙 값: SPLIT_BOND_MAX(3칸, 넘게 늘어난 결합으로 안 이음), HOLE_BRIDGE_CUR(2칸, 다리는 지금 거리도 쉼 거리+이만큼 안). 0이면 끔
fn envf(k: &str, d: f32) -> f32 { std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d) }
