//! 헤드리스 시험용 화면 저장과 값 기록.
//! `PROBE=1 PROBE_SCENE=... PROBE_PNG=폴더 PROBE_EVERY=10` 이면 실제 그리기 결과(보기 모드 그대로)를
//! 프레임마다 PNG로 떨어뜨리고, `PROBE_STATS=1` 이면 재질별 개수·평균 높이·최대 속력·최대 온도를 찍는다.
use crate::engine::{Engine, DRAW_S};
use eframe::wgpu;

/// 지금 상태를 그려서 PNG로 저장한다
pub fn save_png(e: &mut Engine, path: &std::path::Path, time: f32) {
    if let Some(v) = std::env::var("PROBE_PNG_VIEW").ok().and_then(|v| v.parse::<i32>().ok()) { e.view = v; }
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
    println!("{k}: {}", acc.iter().filter(|(n, _)| n.as_str() != "벽").map(|(n, a)| format!("{n} n{} y{:.1} vmax{:.3}@({:.0},{:.0}) T{:.0}", a.0, a.1 / a.0 as f32, a.2, a.3[0], a.3[1], a.4)).collect::<Vec<_>>().join(" | "));
}

/// PROBE_PNG / PROBE_EVERY / PROBE_STATS 설정을 보고 프레임 k에서 할 일을 한다
pub fn tick(e: &mut Engine, k: usize) {
    let every: usize = std::env::var("PROBE_EVERY").ok().and_then(|v| v.parse().ok()).unwrap_or(10);
    if k % every != 0 { return; }
    if std::env::var("PROBE_STATS").is_ok() { stats(e, k); }
    if let Ok(dir) = std::env::var("PROBE_PNG") {
        let _ = std::fs::create_dir_all(&dir);
        save_png(e, &std::path::Path::new(&dir).join(format!("f{k:05}.png")), k as f32 / 60.0);
    }
}
