//! 헤드리스 시험: 창을 띄우지 않고 게임 화면 전체(위 막대·재질 패널 포함)를 그려 PNG로 저장한다.
//! `UI_SHOT=폴더` 이면 아래 장면들을 차례로 찍는다. UI_SIZE=1920x1040 (점 단위 크기)
use crate::{App, matlist::Key};
use eframe::{egui, egui_wgpu, wgpu};
use std::sync::Arc;

pub fn run(dir: &str) {
    let dir = std::path::PathBuf::from(dir); std::fs::create_dir_all(&dir).expect("폴더");
    let (w, h) = std::env::var("UI_SIZE").ok().and_then(|v| v.split_once('x').map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap()))).unwrap_or((1920u32, 1040u32));
    let inst = wgpu::Instance::default();
    let ad = pollster::block_on(inst.request_adapter(&Default::default())).expect("adapter");
    let want = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
    let (dev, q) = pollster::block_on(ad.request_device(&wgpu::DeviceDescriptor { required_features: ad.features() & want, required_limits: ad.limits(), ..Default::default() })).expect("device");
    let fmt = wgpu::TextureFormat::Rgba8Unorm;
    let rd = Arc::new(egui::mutex::RwLock::new(egui_wgpu::Renderer::new(&dev, fmt, Default::default())));
    let ctx = egui::Context::default();
    let mut cc = eframe::CreationContext::_new_kittest(ctx.clone());
    cc.wgpu_render_state = Some(egui_wgpu::RenderState { adapter: ad.clone(), available_adapters: vec![], instance: inst.clone(), device: dev.clone(), queue: q.clone(), target_format: fmt, renderer: rd.clone() });
    let mut app = App::new(&cc); app.running = false;
    let mut fr = eframe::Frame::_new_kittest();
    let cat = |app: &App, n: &str| app.eng.db.cats.iter().position(|c| c.name.starts_with(n)).unwrap();
    let shots: [(&str, &str, Option<(Key, bool)>, f32); 8] = [
        ("1_solid", "고체", None, 100.0), ("2_solid_melt", "고체", Some((Key::Melt, false)), 0.001), ("3_solid_strength_desc", "고체", Some((Key::Strength, true)), 0.02), ("4_solid_weight", "고체", Some((Key::Weight, false)), 0.1),
        ("5_liquid", "액체", None, 0.5), ("6_liquid_weight", "액체", Some((Key::Weight, false)), 5.0), ("7_gas_weight", "기체", Some((Key::Weight, false)), 50.0), ("8_devices", "장치", Some((Key::Weight, false)), 0.0),
    ];
    for (name, c, sort, speed) in shots {
        app.cat = cat(&app, c); app.sort = sort; app.save.time.set(speed);
        // 배치가 자리 잡게 몇 번 돌린 뒤 마지막 것을 그린다
        for k in 0..4 {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32, h as f32))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| eframe::App::ui(&mut app, ui, &mut fr));
            for (id, d) in std::mem::take(&mut out.textures_delta.set) { for d in d.iter() { rd.write().update_texture(&dev, &q, id, d); } }
            if k == 3 { let jobs = ctx.tessellate(std::mem::take(&mut out.shapes), 1.0); save(&dev, &q, &rd, fmt, &jobs, w, h, &dir.join(format!("{name}.png"))); }
        }
        println!("{name}: {c}칸 {}개, 정렬 {}, 속도 {}%", app.eng.db.cats[app.cat].items.len(), sort.map_or("기본순".into(), |s| format!("{}{}", s.0.label(), if s.1 { " ↓" } else { " ↑" })), app.save.time.speed);
    }
}

#[allow(clippy::too_many_arguments)]
fn save(dev: &wgpu::Device, q: &wgpu::Queue, rd: &egui::mutex::RwLock<egui_wgpu::Renderer>, fmt: wgpu::TextureFormat, jobs: &[egui::ClippedPrimitive], w: u32, h: u32, path: &std::path::Path) {
    let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
    let tex = dev.create_texture(&wgpu::TextureDescriptor { label: Some("uishot"), size, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: fmt, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[] });
    let view = tex.create_view(&Default::default()); let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: [w, h], pixels_per_point: 1.0 };
    let row = (w * 4).div_ceil(256) * 256;
    let buf = dev.create_buffer(&wgpu::BufferDescriptor { label: Some("uishot"), size: (row * h) as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let mut enc = dev.create_command_encoder(&Default::default());
    let mut cmds = rd.write().update_buffers(dev, q, &mut enc, jobs, &sd);
    {
        let at = wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } };
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("uishot"), color_attachments: &[Some(at)], ..Default::default() }).forget_lifetime();
        rd.read().render(&mut rp, jobs, &sd);
    }
    enc.copy_texture_to_buffer(tex.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } }, size);
    cmds.push(enc.finish()); q.submit(cmds);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {}); let _ = dev.poll(wgpu::PollType::wait_indefinitely());
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    { let v = buf.slice(..).get_mapped_range().expect("map"); for y in 0..h as usize { let s = y * row as usize; px.extend_from_slice(&v[s..s + w as usize * 4]); } }
    for a in px.chunks_mut(4) { a[3] = 255; }
    let mut enc = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path).expect("png")), w, h);
    enc.set_color(png::ColorType::Rgba); enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&px).unwrap();
}
