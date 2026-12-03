//! 헤드리스 시험용 화면 저장과 값 기록.
//! `PROBE=1 PROBE_SCENE=... PROBE_PNG=폴더 PROBE_EVERY=10` 이면 실제 그리기 결과(보기 모드 그대로)를
//! 프레임마다 PNG로 떨어뜨리고, `PROBE_STATS=1` 이면 재질별 개수·평균 높이·최대 속력·최대 온도를 찍는다.
use crate::engine::{Engine, DRAW_S};
use eframe::wgpu;

/// 지금 상태를 그려서 PNG로 저장한다
pub fn save_png(e: &mut Engine, path: &std::path::Path, time: f32) {
    e.draw(time);
    let (w, h) = (e.w * DRAW_S, e.h * DRAW_S);
    let row = (w * 4).div_ceil(256) * 256;
    let (dev, q, _) = e.gpu();
    let buf = dev.create_buffer(&wgpu::BufferDescriptor { label: Some("cap"), size: (row * h) as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let mut enc = dev.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: e.target_tex(), mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    q.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    let _ = dev.poll(wgpu::PollType::wait_indefinitely());
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    {
        let v = buf.slice(..).get_mapped_range().expect("map");
        for y in 0..h as usize { let s = y * row as usize; px.extend_from_slice(&v[s..s + w as usize * 4]); }
    }
    buf.unmap();
    for a in px.chunks_mut(4) { a[3] = 255; }
    let f = std::fs::File::create(path).expect("png file");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
    enc.set_color(png::ColorType::Rgba); enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&px).unwrap();
}

/// 재질별 개수, 평균 y, 최대 속력(칸/세부단계)과 그 위치, 최대 온도
pub fn stats(e: &mut Engine, k: usize) {
    e.read_sync();
    let mut acc: std::collections::BTreeMap<String, (i32, f32, f32, [f32; 2], f32)> = Default::default();
    for s in 0..e.rb.n {
        let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
        let p = e.rb.data[s * 8];
        let a = acc.entry(e.db.mats[q[0] as usize].name.clone()).or_insert((0, 0.0, -1.0, [0.0; 2], -1e9));
        a.0 += 1; a.1 += p[1];
        let v = (p[2] * p[2] + p[3] * p[3]).sqrt();
        if v > a.2 || !v.is_finite() { a.2 = v; a.3 = [p[0], p[1]]; }
        a.4 = a.4.max(q[1]);
    }
    // 전체 질량×온도, 운동 에너지, 그리고 (PROBE_HOT=x,y,r) 그 자리에서 r칸 넘게 떨어진 곳에서 30°C 넘는 입자
    let hot: Option<(f32, f32, f32)> = std::env::var("PROBE_HOT").ok().and_then(|s| { let v: Vec<f32> = s.split(',').filter_map(|t| t.parse().ok()).collect(); (v.len() == 3).then(|| (v[0], v[1], v[2])) });
    let (mut mt, mut ke, mut far_n, mut far_t) = (0.0f64, 0.0f64, 0, 0.0f32);
    let mut far_mats: std::collections::BTreeMap<String, i32> = Default::default();
    let mut mat_mt: std::collections::BTreeMap<String, f64> = Default::default();
    for s in 0..e.rb.n {
        let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
        let p = e.rb.data[s * 8]; let m = e.db.table_mass(q[0] as usize) as f64;
        *mat_mt.entry(e.db.mats[q[0] as usize].name.clone()).or_default() += m * q[1] as f64;
        mt += m * q[1] as f64; ke += 0.5 * m * (p[2] as f64 * p[2] as f64 + p[3] as f64 * p[3] as f64);
        if let Some((hx, hy, r)) = hot { if ((p[0] - hx).powi(2) + (p[1] - hy).powi(2)).sqrt() > r && q[1] > 30.0 { far_n += 1; far_t = far_t.max(q[1]); *far_mats.entry(e.db.mats[q[0] as usize].name.clone()).or_default() += 1; } }
    }
    if std::env::var("PROBE_AIR").is_ok() {
        // 공기 격자: 압력(z) 평균·최소·최대와 그 위치, 바람(xy) 최대
        let (aw, _ah, air) = e.read_air();
        let (mut sum, mut lo, mut hi, mut at, mut wmax) = (0.0f64, f32::MAX, f32::MIN, (0u32, 0u32), 0.0f32);
        for (i, a) in air.iter().enumerate() { sum += a[2] as f64; lo = lo.min(a[2]); if a[2] > hi { hi = a[2]; at = (i as u32 % aw, i as u32 / aw); } wmax = wmax.max((a[0] * a[0] + a[1] * a[1]).sqrt()); }
        println!("{k}: 기압 평균 {:.5} 최소 {lo:.4} 최대 {hi:.4}@칸{at:?} · 바람 최대 {wmax:.4}", sum / air.len().max(1) as f64);
    }
    if std::env::var("PROBE_SURF").is_ok() {
        // 물 표면 고르기: 칸 열마다 물 입자 수(= 쌓인 높이). 물이 있는 열의 표준편차와 10~90% 범위
        let water = e.db.id("WATER"); let mut col = vec![0u32; e.w as usize + 1];
        let mut above = 0;
        for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize != water { continue; } let p = e.rb.data[s * 8]; let x = (p[0].max(0.0) as usize).min(e.w as usize); col[x] += 1; if p[1] < e.h as f32 * 0.5 { above += 1; } }
        let mut v: Vec<f32> = col.iter().filter(|&&c| c > 2).map(|&c| c as f32).collect();
        if !v.is_empty() {
            let m = v.iter().sum::<f32>() / v.len() as f32; let sd = (v.iter().map(|a| (a - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt();
            v.sort_by(|a, b| a.partial_cmp(b).unwrap()); let p = |f: f32| v[((v.len() - 1) as f32 * f) as usize];
            println!("{k}: 물 표면 열 {}개 평균 높이 {m:.1} 표준편차 {sd:.2} (10% {:.0} · 90% {:.0}) · 화면 위쪽 절반 물 {above}", v.len(), p(0.1), p(0.9));
        }
    }
    let tt = e.totals(); println!("{k}: 열 heat_j {:.0} J · 운동 ke_j {:.1} J", tt.heat_j, tt.ke_j);
    println!("{k}: 합계 질량×온도 {mt:.0} · 운동에너지 {ke:.3}{}", if hot.is_some() { format!(" · 먼 곳 30°C 넘는 입자 {far_n}개 (최고 {far_t:.0}°C) {far_mats:?}") } else { String::new() });
    if let Some(bx) = std::env::var("PROBE_BEYOND").ok().and_then(|v| v.parse::<f32>().ok()) {
        let mut beyond: std::collections::BTreeMap<String, i32> = Default::default();
        for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; } let p = e.rb.data[s * 8]; if p[0] > bx { *beyond.entry(e.db.mats[q[0] as usize].name.clone()).or_default() += 1; } }
        println!("{k}: x>{bx} 넘어간 입자 {beyond:?}");
    }
    println!("{k}: 재질별 질량×온도 {}", mat_mt.iter().map(|(n, v)| format!("{n} {v:.0}")).collect::<Vec<_>>().join(" · "));
    println!("{k}: {}", acc.iter().filter(|(n, _)| n.as_str() != "벽").map(|(n, a)| format!("{n} n{} y{:.1} vmax{:.3}@({:.0},{:.0}) T{:.0}", a.0, a.1 / a.0 as f32, a.2, a.3[0], a.3[1], a.4)).collect::<Vec<_>>().join(" | "));
}

/// PROBE_PNG / PROBE_EVERY / PROBE_STATS 설정을 보고 프레임 k에서 할 일을 한다
pub fn tick(e: &mut Engine, k: usize) {
    let every: usize = std::env::var("PROBE_EVERY").ok().and_then(|v| v.parse().ok()).unwrap_or(10);
    if k % every != 0 { return; }
    if std::env::var("PROBE_STATS").is_ok() {
        // 지난 기록 뒤로 프레임당 걸린 실제 시간(ms, GPU 끝날 때까지)과 계산 한계 비율
        thread_local!(static LAST: std::cell::Cell<Option<(std::time::Instant, usize)>> = const { std::cell::Cell::new(None) });
        let (dev, _, _) = e.gpu(); let _ = dev.poll(wgpu::PollType::wait_indefinitely());
        let now = std::time::Instant::now();
        LAST.with(|l| { if let Some((t, k0)) = l.get() { if k > k0 { println!("{k}: 프레임당 {:.1} ms · 계산 한계 실제의 {:.0}% · split {} vfast {:.2}", now.duration_since(t).as_secs_f64() * 1000.0 / (k - k0) as f64, e.time_scale * 100.0, e.split, e.vfast); } } l.set(Some((now, k))); });
        stats(e, k);
    }
    if let Ok(dir) = std::env::var("PROBE_PNG") {
        let _ = std::fs::create_dir_all(&dir);
        // PROBE_VIEW=3 이면 온도 보기로 그린다 (1 평소, 2 기압, 3 온도, 4 충격 강도 …)
        if let Some(v) = std::env::var("PROBE_VIEW").ok().and_then(|v| v.parse().ok()) { e.view = v; }
        save_png(e, &std::path::Path::new(&dir).join(format!("f{k:05}.png")), k as f32 / 60.0);
    }
}
