//! 잠자기(멈춘 입자 계산 건너뛰기)가 물리 결과를 바꾸지 않는지 확인.
//! 칠하기처럼 몇 프레임에 걸쳐 고정한 돌 원을 그리고(앞에 그린 쪽은 그사이 잠든다) 놓아 떨어뜨린다.
//! 잠자기를 끈 결과와 살아남은 입자 수·퍼진 폭이 같아야 한다. (예전에는 잠든 옆 입자가 새 입자와 결합을 못 맺어 바닥에서 부서졌다)
use crate::engine::{self, Engine, SpawnOpt};

/// (살아남은 돌 입자 수, 그린 수, 가로 폭)
pub fn stroke(e: &mut Engine, nosleep: bool) -> (usize, usize, f32) {
    e.nosleep = nosleep;
    let wall = e.db.id("WALL"); let mat = e.db.id("STONE");
    let (w, h) = (e.w as i32, e.h as i32);
    for x in 0..w { for y in h - 6..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    let g = e.new_group();
    let mut used = std::collections::HashSet::new(); let mut n = 0;
    for f in 0..6 {
        let (cx, cy) = (200.0 + f as f32 * 2.0, 100.0);
        for dy in -5..=5 { for dx in -5..=5 {
            if dx * dx + dy * dy > 25 || !used.insert(((cx as i32) + dx, (cy as i32) + dy)) { continue; }
            e.spawn(cx + dx as f32 + 0.5, cy + dy as f32 + 0.5, mat, SpawnOpt { group: g, flags: engine::F_PIN, ..Default::default() }); n += 1;
        } }
        e.frame(true, false);
    }
    e.launch = Some(engine::Launch { kind: 1, rect: [0.0; 4], group: g, new_group: 0.0, vel: [0.0, 0.0] });
    for _ in 0..60 { e.frame(true, false); }
    e.read_sync();
    let (mut mn, mut mx, mut c) = (1e9f32, -1e9f32, 0);
    for s in 0..e.rb.n { if e.rb.data[s * 8 + 1][0] as usize != mat { continue; } let x = e.rb.data[s * 8][0]; c += 1; mn = mn.min(x); mx = mx.max(x); }
    (c, n, mx - mn)
}

#[cfg(test)]
mod tests {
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
    fn sleep_stroke_same() {
        let Some(mut a) = engine() else { eprintln!("GPU 없음: 건너뜀"); return; };
        let (ca, n, wa) = super::stroke(&mut a, false);
        let Some(mut b) = engine() else { return; };
        let (cb, _, wb) = super::stroke(&mut b, true);
        println!("잠자기 켬: {ca}/{n} 폭 {wa:.1} / 끔: {cb}/{n} 폭 {wb:.1}");
        assert!(ca + 2 >= cb && cb + 2 >= ca, "살아남은 입자 수가 잠자기와 상관없이 같아야 함: {ca} vs {cb}");
        assert!((wa - wb).abs() < 3.0, "퍼진 폭이 같아야 함: {wa} vs {wb}");
    }
}
