// 공기 막힘: 고체가 공기 격자의 압력·바람·산소를 막는다 (shaders/airwall.wgsl).
// 공기 한 프레임(air_step) 앞에서 입자 막힘 화소(mask)를 다시 그리고, 공기 칸 사이 면의 열림(faces)을 구한다.
// faces는 field.wgsl(air1·air2), o2.wgsl(산소 확산)이 읽고, mask는 splat.wgsl(폭발 가스 압력이 벽을 넘지 않게)과
// gaswall.wgsl(불·연기·증기 입자가 고체를 뚫고 지나가지 않게, 세부 단계마다)이 읽는다.
use eframe::wgpu;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct WU { count: u32, aw: i32, ah: i32, walls: i32, nc: i32, p0: i32, p1: i32, p2: i32 }

/// 엔진이 만들어 다른 셰이더에도 묶는 버퍼
pub struct Bufs { pub mask: wgpu::Buffer, pub faces: wgpu::Buffer }

impl Bufs {
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, w: u32, h: u32, aw: u32, ah: u32) -> Self {
        let su = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC;
        let mk = |label: &str, size: u64| d.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage: su, mapped_at_creation: false });
        let b = Bufs { mask: mk("air_mask", (w * h) as u64 * 4), faces: mk("air_faces", (aw * ah) as u64 * 8) };
        b.open_all(q, aw, ah);
        b
    }
    /// 모든 면을 연다 (처음과 전부 지우기 뒤: 다음 공기 단계에서 다시 구한다)
    pub fn open_all(&self, q: &wgpu::Queue, aw: u32, ah: u32) {
        q.write_buffer(&self.faces, 0, bytemuck::cast_slice(&vec![1.0f32; (aw * ah * 2) as usize]));
    }
}

pub struct AirWall {
    p_mark: wgpu::ComputePipeline, p_face: wgpu::ComputePipeline,
    p_gsave: wgpu::ComputePipeline, p_gblock: wgpu::ComputePipeline, g_gas: wgpu::BindGroup, g_gsave: wgpu::BindGroup, _prev: wgpu::Buffer,
    /// 불·연기 입자 막기 켜기 (끄면 예전처럼 접촉 힘만)
    pub gas_on: bool,
    g: wgpu::BindGroup, g_face: wgpu::BindGroup, u_buf: wgpu::Buffer, aw: u32, ah: u32, nc: u32,
    pub on: bool,
}

impl AirWall {
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, consts: &str, mats: &wgpu::Buffer, st_a: &wgpu::Buffer, b: &Bufs, walls: &wgpu::Buffer, aw: u32, ah: u32, np: u32, cnt_u: &wgpu::Buffer, pgpix: &wgpu::Buffer, pgw: &wgpu::Buffer, cells: u64) -> Self {
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("airwall"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{}", include_str!("shaders/airwall.wgsl")).into()) });
        let cp = |e: &str| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(e), layout: None, module: &m, entry_point: Some(e), compilation_options: Default::default(), cache: None });
        let p_mark = cp("mark"); let p_face = cp("face");
        let u_buf = d.create_buffer(&wgpu::BufferDescriptor { label: Some("airwall_u"), size: std::mem::size_of::<WU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        fn e(i: u32, r: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: i, resource: r } }
        let lay = p_face.get_bind_group_layout(0);
        let g = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("airwall"), layout: &lay, entries: &[
            e(2, b.mask.as_entire_binding()), e(3, b.faces.as_entire_binding()), e(4, walls.as_entire_binding()), e(5, u_buf.as_entire_binding()),
        ] });
        // mark 쪽은 재질·입자·mask·균일값
        let gm = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("airwall_mark"), layout: &p_mark.get_bind_group_layout(0), entries: &[
            e(0, mats.as_entire_binding()), e(1, st_a.as_entire_binding()), e(2, b.mask.as_entire_binding()), e(5, u_buf.as_entire_binding()),
        ] });
        let mg = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("gaswall"), source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{}", include_str!("shaders/gaswall.wgsl")).into()) });
        let cpg = |e: &str| d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(e), layout: None, module: &mg, entry_point: Some(e), compilation_options: Default::default(), cache: None });
        let p_gsave = cpg("save"); let p_gblock = cpg("block");
        let prev = d.create_buffer(&wgpu::BufferDescriptor { label: Some("gas_prev"), size: np as u64 * 16, usage: wgpu::BufferUsages::STORAGE, mapped_at_creation: false });
        let wgr = d.create_buffer(&wgpu::BufferDescriptor { label: Some("gas_wgr"), size: cells * 16, usage: wgpu::BufferUsages::STORAGE, mapped_at_creation: false });   // 칸마다 고체·가루 입자 4개 (gaswall.wgsl wput)
        let g_gas = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("gaswall"), layout: &p_gblock.get_bind_group_layout(0), entries: &[
            e(0, mats.as_entire_binding()), e(1, st_a.as_entire_binding()), e(2, b.mask.as_entire_binding()), e(3, prev.as_entire_binding()), e(4, cnt_u.as_entire_binding()), e(5, pgpix.as_entire_binding()), e(6, pgw.as_entire_binding()), e(7, wgr.as_entire_binding()),
        ] });
        let g_gsave = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("gaswall_save"), layout: &p_gsave.get_bind_group_layout(0), entries: &[
            e(0, mats.as_entire_binding()), e(1, st_a.as_entire_binding()), e(3, prev.as_entire_binding()), e(4, cnt_u.as_entire_binding()), e(7, wgr.as_entire_binding()),
        ] });
        AirWall { p_mark, p_face, p_gsave, p_gblock, g_gas, g_gsave, _prev: prev, gas_on: true, g: gm, g_face: g, u_buf, aw, ah, nc: aw * ah, on: true }
    }

    /// 세부 단계 시작(물리 앞, 같은 계산 패스 안): 기체·불 입자의 자리 기억
    pub fn gas_save(&self, cp: &mut wgpu::ComputePass<'_>, wg: u32) {
        if !self.gas_on { return; }
        cp.set_pipeline(&self.p_gsave); cp.set_bind_group(0, &self.g_gsave, &[]); cp.dispatch_workgroups(wg, 1, 1);
    }
    /// 세부 단계 끝(강체 맞춤 뒤): 고체 화소를 지나간 기체·불 입자를 막힌 자리에 세운다
    pub fn gas_block(&self, cp: &mut wgpu::ComputePass<'_>, wg: u32) {
        if !self.gas_on { return; }
        cp.set_pipeline(&self.p_gblock); cp.set_bind_group(0, &self.g_gas, &[]); cp.dispatch_workgroups(wg, 1, 1);
    }

    /// 프레임 시작(새 입자를 넣은 뒤, 세부 단계 앞): 막힘 화소를 다시 그린다. 불·연기 막기와 폭발 가스가 이 프레임 동안 쓴다
    pub fn mark(&self, q: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, b: &Bufs, count: u32, any_walls: bool) {
        q.write_buffer(&self.u_buf, 0, bytemuck::bytes_of(&WU { count, aw: self.aw as i32, ah: self.ah as i32, walls: any_walls as i32, nc: self.nc as i32, p0: 0, p1: 0, p2: 0 }));
        enc.clear_buffer(&b.mask, 0, None);
        if count == 0 { return; }
        let mut cp = enc.begin_compute_pass(&Default::default());
        cp.set_pipeline(&self.p_mark); cp.set_bind_group(0, &self.g, &[]); cp.dispatch_workgroups(count.div_ceil(128), 1, 1);
    }
    /// 공기 단계 바로 앞에서: 막힘 화소 → 면 열림 (끄면 모든 면을 연다: 예전 동작)
    pub fn encode(&self, q: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, b: &Bufs) {
        if !self.on { b.open_all(q, self.aw, self.ah); return; }
        let mut cp = enc.begin_compute_pass(&Default::default());
        cp.set_pipeline(&self.p_face); cp.set_bind_group(0, &self.g_face, &[]); cp.dispatch_workgroups(self.aw.div_ceil(8), self.ah.div_ceil(8), 1);
    }
}

/// 닫힌 상자 시험: 1입자 두께 벽 상자 안에 압력을 넣고 안팎 평균 압력을 잰다.
/// hole = 오른쪽 벽에 뚫는 구멍 높이(입자 칸), on = 공기 막힘 켜기.
/// 돌려주는 값: |압력|의 시간 평균 (안, 밖 전체, 구멍 쪽 밖, 반대쪽 밖)
pub fn box_case(e: &mut crate::engine::Engine, hole: i32, on: bool, off: i32, frames: usize) -> (f32, f32, f32, f32) {
    use crate::engine::{Boom, SpawnOpt};
    e.reset();
    e.airwall.on = on;
    let wall = e.db.id("WALL");
    let (x0, x1, y0, y1): (i32, i32, i32, i32) = (100 + off, 160 + off, 60 + off, 100 + off);
    for x in x0..=x1 { for y in [y0, y1] { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    let mid: i32 = (y0 + y1) / 2;
    for y in y0..=y1 {
        e.spawn(x0 as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default());
        if (y - mid).abs() * 2 >= hole.max(1) || hole == 0 { e.spawn(x1 as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); }
    }
    // 압력은 파동처럼 출렁이므로 프레임마다 |압력|의 평균을 모아 시간 평균을 낸다
    let mut acc = [0.0f32; 4];
    for f in 0..frames {
        if f < frames / 2 { e.air_point(Boom { x: 130.0 + off as f32, y: mid as f32, r: 10.0, pow: [0.0, 0.0, 0.4, 0.0] }); }
        e.frame(true, false);
        let (aw, ah, air) = e.read_air();
        let p = |cx: i32, cy: i32| -> f32 { if cx < 0 || cy < 0 || cx >= aw as i32 || cy >= ah as i32 { 0.0 } else { air[(cy as u32 * aw + cx as u32) as usize][2].abs() } };
        let mean = |xa: i32, xb: i32, ya: i32, yb: i32| -> f32 { let mut s = 0.0; let mut n = 0.0; for cy in ya..=yb { for cx in xa..=xb { s += p(cx, cy); n += 1.0; } } s / n };
        // 칸 범위: 벽이 걸친 칸은 빼고
        let inside = mean(x0 / 4 + 1, x1 / 4 - 1, y0 / 4 + 1, y1 / 4 - 1);
        let right = mean(x1 / 4 + 1, x1 / 4 + 8, y0 / 4 - 2, y1 / 4 + 2);
        let left = mean(x0 / 4 - 8, x0 / 4 - 1, y0 / 4 - 2, y1 / 4 + 2);
        let top = mean(x0 / 4 - 8, x1 / 4 + 8, y0 / 4 - 8, y0 / 4 - 1);
        let bot = mean(x0 / 4 - 8, x1 / 4 + 8, y1 / 4 + 1, y1 / 4 + 8);
        let k = 1.0 / frames as f32;
        acc[0] += inside * k; acc[1] += (right + left + top + bot) * 0.25 * k; acc[2] += right * k; acc[3] += left * k;
    }
    e.airwall.on = true;
    (acc[0], acc[1], acc[2], acc[3])
}

/// 폭약 시험: 닫힌 벽 상자 안에서 TNT를 터뜨리고 안팎 |압력| 최댓값을 잰다 (on = 공기 막힘)
pub fn boom_case(e: &mut crate::engine::Engine, on: bool, frames: usize) -> (f32, f32) {
    use crate::engine::SpawnOpt;
    e.reset();
    e.airwall.on = on;
    let wall = e.db.id("WALL"); let tnt = e.db.id("TNT");
    let (x0, x1, y0, y1): (i32, i32, i32, i32) = (100, 160, 60, 100);
    for x in x0..=x1 { for y in [y0, y1] { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    for y in y0..=y1 { for x in [x0, x1] { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    for x in 126..134 { for y in 92..100 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, tnt, SpawnOpt::default()); } }
    e.frame(false, false);
    e.spawn(125.5, 99.5, tnt, SpawnOpt { temp: Some(3000.0), ..Default::default() });
    let (mut pin, mut pout) = (0.0f32, 0.0f32);
    for _ in 0..frames {
        e.frame(true, false);
        let (aw, ah, air) = e.read_air();
        for cy in 0..ah as i32 { for cx in 0..aw as i32 {
            let v = air[(cy as u32 * aw + cx as u32) as usize][2].abs();
            let inside = cx > x0 / 4 && cx < x1 / 4 && cy > y0 / 4 && cy < y1 / 4;
            let near_out = (cx < x0 / 4 || cx > x1 / 4 || cy < y0 / 4 || cy > y1 / 4) && cx > x0 / 4 - 10 && cx < x1 / 4 + 10 && cy > y0 / 4 - 10 && cy < y1 / 4 + 10;
            if inside { pin = pin.max(v); } else if near_out { pout = pout.max(v); }
        } }
    }
    e.airwall.on = true;
    (pin, pout)
}

/// 연기 상자 시험: 1입자 두께 벽 상자 안에서 나무에 불을 붙이고(또는 연기를 세게 쏘고)
/// 기체·불 입자(불꽃, 연기, 증기, 불씨)가 상자 밖으로 나간 수를 센다.
/// lid = 상자 위를 벽 대신 이 재질 3줄로 덮기(예: "SAND", 떨어지지 않게 고정), hole = 오른쪽 벽 구멍 높이.
/// 돌려주는 값: (안에 있는 기체·불 입자 최대 수, 밖에서 본 기체·불 입자 최대 수)
/// rows·sv = 세게 쏘는 연기 줄 수(최대 20)와 속도(칸/세부 단계).
#[allow(clippy::too_many_arguments)]
pub fn smoke_case(e: &mut crate::engine::Engine, lid: Option<&str>, hole: i32, gas: bool, rows: i32, sv: f32, frames: usize) -> (usize, usize) {
    use crate::engine::SpawnOpt;
    e.reset();
    e.airwall.gas_on = gas;
    let wall = e.db.id(&std::env::var("PROBE_WALLMAT").unwrap_or("WALL".into())); let wood = e.db.id("WOOD"); let fire = e.db.id("FIRE"); let smoke = e.db.id("SMOKE");
    let (x0, x1, y0, y1): (i32, i32, i32, i32) = (100, 160, 60, 100);
    let mid: i32 = (y0 + y1) / 2;
    for x in x0..=x1 {
        e.spawn(x as f32 + 0.5, y1 as f32 + 0.5, wall, SpawnOpt { flags: crate::engine::F_PIN, ..Default::default() });
        match lid {
            None => { e.spawn(x as f32 + 0.5, y0 as f32 + 0.5, wall, SpawnOpt { flags: crate::engine::F_PIN, ..Default::default() }); }
            Some(k) => { let m = e.db.id(k); for dy in 0..3 { e.spawn(x as f32 + 0.5, (y0 + dy) as f32 + 0.5, m, SpawnOpt { flags: crate::engine::F_PIN, ..Default::default() }); } }
        }
    }
    for y in y0..=y1 {
        e.spawn(x0 as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt { flags: crate::engine::F_PIN, ..Default::default() });
        if hole == 0 || (y - mid).abs() * 2 >= hole { e.spawn(x1 as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt { flags: crate::engine::F_PIN, ..Default::default() }); }
    }
    let g = e.new_group();
    for x in 120..140 { for y in 92..100 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wood, SpawnOpt { group: g, ..Default::default() }); } }
    for x in 120..140 { e.spawn(x as f32 + 0.5, 91.5, fire, SpawnOpt { temp: Some(1200.0), ..Default::default() }); }
    // 세게 위로 쏘는 연기 (벽에 부딪혀 뚫고 나가는지)
    let rows = rows.clamp(0, 20);
    for x in 104..156 { for y in 84 - rows..84 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, smoke, SpawnOpt { vy: if y % 2 == 0 { -sv } else { sv }, vx: if x % 2 == 0 { sv } else { -sv }, temp: Some(400.0), ..Default::default() }); } }
    let (mut inside_max, mut out_max) = (0usize, 0usize);
    for _ in 0..frames {
        e.frame(true, false); e.read_sync();
        let (mut nin, mut nout) = (0usize, 0usize);
        for s in 0..e.rb.n {
            let q = e.rb.data[s * 8 + 1]; let m = q[0] as usize; if m == 0 || m >= e.db.mats.len() { continue; }
            if e.db.mats[m].kind < 4 && m != e.db.id("EMBER") { continue; }
            let p = e.rb.data[s * 8];
            let inside = p[0] > x0 as f32 && p[0] < (x1 + 1) as f32 && p[1] > y0 as f32 && p[1] < (y1 + 1) as f32;
            if inside { nin += 1; } else { nout += 1; }
        }
        inside_max = inside_max.max(nin); out_max = out_max.max(nout);
    }
    e.airwall.gas_on = true;
    (inside_max, out_max)
}

/// 물속 연기 시험: 위가 열린 벽 그릇에 물을 채우고 바닥 가까이 연기를 넣는다. 돌려주는 값: (물 위로 올라온 연기 수, 처음 연기 수)
pub fn bubble_case(e: &mut crate::engine::Engine, frames: usize) -> (usize, usize) {
    use crate::engine::SpawnOpt;
    e.reset();
    let wall = e.db.id("WALL"); let water = e.db.id("WATER"); let smoke = e.db.id("SMOKE");
    let pin = SpawnOpt { flags: crate::engine::F_PIN, ..Default::default() };
    for x in 100..=160 { e.spawn(x as f32 + 0.5, 100.5, wall, pin); }
    for y in 60..=100 { e.spawn(100.5, y as f32 + 0.5, wall, pin); e.spawn(160.5, y as f32 + 0.5, wall, pin); }
    for x in 101..160 { for y in 80..100 { if y >= 96 && (120..140).contains(&x) { continue; } e.spawn(x as f32 + 0.5, y as f32 + 0.5, water, SpawnOpt::default()); } }
    let mut n0 = 0;
    for x in 120..140 { for y in 96..100 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, smoke, SpawnOpt { temp: Some(300.0), ..Default::default() }); n0 += 1; } }
    for _ in 0..frames { e.frame(true, false); }
    e.read_sync();
    let mut up = 0;
    for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize != smoke { continue; } if e.rb.data[s * 8][1] < 79.0 { up += 1; } }
    (up, n0)
}

/// 기압 장부: 조용한 장면에서 공기 기압 합(Σp)과 |p| 합이 저절로 커지는지 본다.
/// kind 0 = 바닥·돌벽·모래 더미·물 웅덩이(아무 원천 없음), 1 = 닫힌 벽 상자(빈 것), 2 = 닫힌 상자 안 나무 불, 3 = 바닥 위 물 웅덩이만
pub fn pressure_case(e: &mut crate::engine::Engine, kind: i32, frames: usize, every: usize) -> Vec<(usize, f32, f32, f32)> {
    use crate::engine::SpawnOpt;
    e.reset();
    let (w, h) = (e.w as i32, e.h as i32);
    let id = |e: &crate::engine::Engine, k: &str| e.db.id(k);
    let pin = SpawnOpt { flags: crate::engine::F_PIN, ..Default::default() };
    let wall = id(e, "WALL");
    if kind != 1 && kind != 2 { for x in 0..w { for y in h - 4..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, pin); } } }
    if kind == 0 {
        let stone = id(e, "STONE"); let sand = id(e, "SAND"); let water = id(e, "WATER");
        for y in h - 60..h - 4 { for x in [60, 61, 200] { e.spawn(x as f32 + 0.5, y as f32 + 0.5, stone, pin); } }
        for x in 80..140 { for y in h - 30..h - 4 { if (x - 110i32).abs() < (y - (h - 30)) + 2 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, sand, SpawnOpt::default()); } } }
        for x in 201..300 { for y in h - 24..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, water, SpawnOpt::default()); } }
    }
    if kind == 3 { let water = id(e, "WATER"); for x in 100..300 { for y in h - 30..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, water, SpawnOpt::default()); } } }
    if kind == 1 || kind == 2 {
        for x in 100..=160 { e.spawn(x as f32 + 0.5, 60.5, wall, pin); e.spawn(x as f32 + 0.5, 100.5, wall, pin); }
        for y in 60..=100 { e.spawn(100.5, y as f32 + 0.5, wall, pin); e.spawn(160.5, y as f32 + 0.5, wall, pin); }
        if kind == 2 {
            let wood = id(e, "WOOD"); let fire = id(e, "FIRE"); let g = e.new_group();
            for x in 120..140 { for y in 92..100 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wood, SpawnOpt { group: g, ..Default::default() }); } }
            for x in 120..140 { e.spawn(x as f32 + 0.5, 91.5, fire, SpawnOpt { temp: Some(1200.0), ..Default::default() }); }
        }
    }
    let mut out = Vec::new();
    for f in 0..frames {
        e.frame(true, false);
        if (f + 1) % every == 0 {
            let (_, _, air) = e.read_air();
            let (mut s, mut sa, mut mx) = (0.0f32, 0.0f32, 0.0f32);
            for v in &air { if v[2].is_finite() { s += v[2]; sa += v[2].abs(); mx = mx.max(v[2].abs()); } else { sa = f32::INFINITY; } }
            out.push((f + 1, s, sa, mx));
        }
    }
    out
}

/// PROBE=1 PROBE_SCENE=airbox: 닫힌 상자 / 구멍 난 상자 / 막힘 끈 상자
pub fn probe(e: &mut crate::engine::Engine) {
    if std::env::var("PROBE_BLAST").is_ok() { blast_probe(e); return; }
    if std::env::var("PROBE_PRESSURE").is_ok() {
        let nf = std::env::var("PROBE_NF").ok().and_then(|v| v.parse().ok()).unwrap_or(300);
        for (k, name) in [(3, "물 웅덩이"), (0, "조용한 장면(돌·모래·물)"), (1, "빈 닫힌 상자"), (2, "닫힌 상자 안 나무 불")] {
            for (f, s, sa, mx) in pressure_case(e, k, nf, nf / 6) { println!("{name} f{f}: Σp {s:.3}  Σ|p| {sa:.3}  최대 |p| {mx:.4}"); }
        }
        return;
    }
    let nf = std::env::var("PROBE_NF").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
    for (name, lid, hole, gas) in [("벽 상자 연기", None, 0, true), ("벽 상자 연기 (막기 끔, 예전)", None, 0, false), ("모래 뚜껑 상자 연기", Some("SAND"), 0, true), ("오른쪽 구멍 8칸 연기", None, 8, true)] {
        let rows = std::env::var("PROBE_ROWS").ok().and_then(|v| v.parse().ok()).unwrap_or(20);
        let sv = std::env::var("PROBE_SV").ok().and_then(|v| v.parse().ok()).unwrap_or(1.5);
        let (i, o) = smoke_case(e, lid, hole, gas, rows, sv, nf);
        println!("{name}: 안 최대 {i}  밖 최대 {o}");
    }
    let (up, n0) = bubble_case(e, nf);
    println!("물속 연기: {n0}개 중 {up}개가 물 위로 떠오름");
    if std::env::var("PROBE_SMOKE_ONLY").is_ok() { return; }
    for (name, hole, on, off) in [("닫힌 상자", 0, true, 0), ("닫힌 상자(벽이 칸 가운데)", 0, true, 2), ("오른쪽 구멍 8칸", 8, true, 0), ("막힘 끔(예전)", 0, false, 0)] {
        let (i, o, r, l) = box_case(e, hole, on, off, 60);
        println!("{name}: 안 {i:.4}  밖 평균 {o:.5}  구멍 쪽 {r:.5}  반대쪽 {l:.5}  (밖/안 {:.3})", o / i.max(1e-6));
    }
    for on in [true, false] {
        let (i, o) = boom_case(e, on, 30);
        println!("벽 상자 안 TNT 폭발 (막힘 {}): 안 최고 {i:.3}  밖 최고 {o:.4}", if on { "켬" } else { "끔" });
    }
}

#[cfg(test)]
mod tests {
    // 소프트웨어 GPU(lavapipe 등): cargo test --release airwall -- --nocapture
    use crate::engine::Engine;
    use eframe::wgpu;
    fn engine() -> Option<Engine> {
        let inst = wgpu::Instance::default();
        let ad = pollster::block_on(inst.request_adapter(&Default::default())).ok()?;
        let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
        let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).ok()?;
        Some(Engine::new(&dev, &q))
    }
    #[test]
    fn airwall_box() {
        let Some(mut e) = engine() else { eprintln!("GPU 없음: 건너뜀"); return; };
        let (i0, o0, _, _) = super::box_case(&mut e, 0, true, 0, 60);
        let (i3, o3, _, _) = super::box_case(&mut e, 0, true, 2, 60);
        let (i1, o1, r1, l1) = super::box_case(&mut e, 8, true, 0, 60);
        let (i2, o2, _, _) = super::box_case(&mut e, 0, false, 0, 60);
        println!("닫힘: 안 {i0:.4} 밖 {o0:.5} / 구멍: 안 {i1:.4} 밖 {o1:.5} (구멍 쪽 {r1:.5}, 반대쪽 {l1:.5}) / 끔: 안 {i2:.4} 밖 {o2:.5}");
        assert!(i0 > 0.05, "상자 안에 압력이 있어야 함");
        assert!(o0.abs() < 0.02 * i0, "닫힌 상자 밖으로 새면 안 됨: {o0} / {i0}");
        assert!(i3 > 0.05 && o3.abs() < 0.02 * i3, "칸 가운데를 지나는 얇은 벽도 막아야 함: {o3} / {i3}");
        // 소리가 실제 속도(343 m/s)라 막힘을 끄면 압력이 한 프레임 안에 화면 밖으로 빠진다: 절대값 대신 안팎 비율로 본다
        assert!(o2 > 10.0 * o0.abs() && o2 > 0.3 * i2, "막힘을 끄면 새야 함(시험이 의미 있는지): 밖 {o2} 안 {i2} / 닫힘 밖 {o0}");
        // 소리가 빨라져(공기 1을 프레임에 16번) 구멍으로 나간 압력이 상자를 돌아 반대쪽에도 조금 닿는다: 구멍 쪽이 뚜렷이 커야 한다
        assert!(r1 > 2.5 * l1.abs().max(1e-4) && r1 > 0.02 * i1, "구멍 쪽으로 빠져나가야 함: {r1} vs {l1}");
        assert!(i1 < i0, "구멍 난 상자는 압력이 빠져야 함");
    }
    #[test]
    fn airwall_smoke() {
        let Some(mut e) = engine() else { eprintln!("GPU 없음: 건너뜀"); return; };
        // 나무 불 + 빽빽하고 빠른 연기 1040개(세부 단계당 1.5칸)를 1입자 두께 벽 상자 안에
        let (i0, o0) = super::smoke_case(&mut e, None, 0, true, 20, 1.5, 60);
        let (_, o1) = super::smoke_case(&mut e, None, 0, false, 20, 1.5, 60);
        let (i2, o2) = super::smoke_case(&mut e, Some("SAND"), 0, true, 20, 1.5, 60);
        let (_, o3) = super::smoke_case(&mut e, None, 8, true, 20, 1.5, 60);
        let (up, n0) = super::bubble_case(&mut e, 100);
        println!("벽 상자: 안 {i0} 밖 {o0} / 막기 끔: 밖 {o1} / 고정 모래 뚜껑: 안 {i2} 밖 {o2} / 구멍: 밖 {o3} / 물속 연기 {up}/{n0} 떠오름");
        assert!(i0 > 500, "상자 안에 연기가 있어야 함");
        assert_eq!(o0, 0, "닫힌 벽 상자 밖으로 연기·불이 새면 안 됨");
        assert!(o1 > 0, "막기를 끄면 새야 함(시험이 의미 있는지)");
        assert_eq!(o2, 0, "가루 뚜껑도 연기를 막아야 함");
        assert!(o3 > 0, "구멍으로는 빠져나가야 함");
        assert!(up * 3 > n0, "물속 연기는 떠올라야 함");
    }
}

/// 열린 바닥 위 TNT 폭발 옆 강철·돌 덩어리: 공기 압력이 얼마나 오래 남는지, 덩어리가 얼마나 빨리 날아가는지.
/// PROBE=1 PROBE_SCENE=airbox PROBE_BLAST=1 (PROBE_NF 프레임, PROBE_TNT 한 변)
pub fn blast_probe(e: &mut crate::engine::Engine) {
    use crate::engine::{SpawnOpt, F_PIN};
    e.reset();
    let (w, h) = (e.w as i32, e.h as i32);
    let nf: usize = std::env::var("PROBE_NF").ok().and_then(|v| v.parse().ok()).unwrap_or(240);
    let tn: i32 = std::env::var("PROBE_TNT").ok().and_then(|v| v.parse().ok()).unwrap_or(8);
    let wall = e.db.id("WALL"); let tnt = e.db.id("TNT"); let steel = e.db.id("STEEL"); let stone = e.db.id("STONE");
    for x in 0..w { for y in h - 4..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt { flags: F_PIN, ..Default::default() }); } }
    let gs = e.new_group(); let gr = e.new_group();
    let cx = w / 2;
    for x in cx + 10..cx + 40 { for y in h - 19..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, steel, SpawnOpt { group: gs, ..Default::default() }); } }
    for x in cx - 40..cx - 10 { for y in h - 19..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, stone, SpawnOpt { group: gr, ..Default::default() }); } }
    for x in cx - tn / 2..cx + tn / 2 { for y in h - 4 - tn..h - 4 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, tnt, SpawnOpt::default()); } }
    e.frame(false, false);
    e.spawn(cx as f32 + 0.5, (h - 5) as f32 + 0.5, tnt, SpawnOpt { temp: Some(3000.0), ..Default::default() });
    let sub = e.db.sub;
    let mut vmax = [0.0f32; 2];
    for f in 1..=nf {
        e.frame(true, false);
        if f % 5 != 0 && f > 20 && f % 30 != 0 { continue; }
        e.read_sync();
        let (aw, ah, air) = e.read_air();
        let (mut pm, mut ps) = (0.0f32, 0.0f64);
        let mut am = 0usize;
        for (i, v) in air.iter().take((aw * ah) as usize).enumerate() { if v[2].abs() > pm { pm = v[2].abs(); am = i; } ps += v[2].abs() as f64; }
        if std::env::var("PROBE_WHERE").is_ok() && f % 30 == 0 {
            let (x, y) = ((am as u32 % aw) as f32 * 4.0 + 2.0, (am as u32 / aw) as f32 * 4.0 + 2.0);
            let a = e.air_at(x, y);
            let neg = air.iter().filter(|v| v[2] < -1.0).count(); let pos = air.iter().filter(|v| v[2] > 1.0).count();
            println!("   최대 칸 ({x},{y}) {:?}  |p|>1 칸: 양 {pos} 음 {neg}, 이웃 p: {:?}", a, [-1i32, 1].map(|d| air[(am as i32 + d) as usize][2]));
        }
        let mut acc = [[0.0f64; 5]; 2]; // n, Σvx, Σvy, Σx, max|v|
        for s in 0..e.rb.n {
            let q = e.rb.data[s * 8 + 1]; let m = q[0] as usize; if q[0] < 0.5 { continue; }
            let k = if m == steel { 0 } else if m == stone { 1 } else { continue };
            let p = e.rb.data[s * 8];
            let a = &mut acc[k]; a[0] += 1.0; a[1] += p[2] as f64; a[2] += p[3] as f64; a[3] += p[0] as f64;
            a[4] = a[4].max(((p[2] * p[2] + p[3] * p[3]).sqrt()) as f64);
        }
        let ms = |c: f64| crate::engine::cells_to_ms(c as f32, sub);
        let wmax = air.iter().take((aw * ah) as usize).map(|v| (v[0] * v[0] + v[1] * v[1]).sqrt()).fold(0.0f32, f32::max);
        let mut line = format!("f{f:4}: 공기 최대 |p| {pm:7.3} Σ|p| {ps:9.2} 바람 최고 {:6.1} m/s", crate::engine::cells_to_ms(wmax, sub));
        for (k, name) in [(0, "강철"), (1, "돌")] {
            let a = acc[k]; let n = a[0].max(1.0);
            let vm = ms(((a[1] / n).powi(2) + (a[2] / n).powi(2)).sqrt());
            vmax[k] = vmax[k].max(vm);
            line += &format!(" | {name} {:.0}개 덩어리 속도 {vm:6.2} m/s 최고 입자 {:6.2} m/s x이동 {:6.1}", a[0], ms(a[4]), a[3] / n - if k == 0 { (cx + 25) as f64 } else { (cx - 25) as f64 });
        }
        println!("{line}");
    }
    println!("최고 덩어리 속도: 강철 {:.2} m/s, 돌 {:.2} m/s", vmax[0], vmax[1]);
}
