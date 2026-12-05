// 붙이기·떼기 도구 헤드리스 시험 (WELD_PROBE=1): 재질마다 따로 그린 머리 단면(피부 고리, 뼈 고리, 뇌)을
// 붙이기로 한 물체로 만든 뒤 덩어리 수, 재질 사이 결합 수, 잡아 들어 올렸을 때 재질마다 같이 움직이는지,
// 되돌리기 복사·되살리기 뒤에도 결합이 남는지, 떼기로 다시 나뉘는지, 강철 공에 맞았을 때 어떻게 되는지 본다.
use crate::engine::{self, Engine, Launch, Op, SpawnOpt};
use crate::grab::Grabber;
use crate::prop::{self, PropPass, PropU};
use std::collections::{HashMap, HashSet};

struct St { n: usize, groups: Vec<(f32, usize)>, cross: usize, cen: Vec<(String, f32, f32)>, wtag: usize }

fn stat(e: &Engine, mats: &[usize]) -> St {
    let d = &e.rb.data;
    let mut gm: HashMap<u32, usize> = HashMap::new();
    let mut cross = 0; let mut n = 0; let mut wtag = 0;
    let mut cen: Vec<(f64, f64, usize)> = vec![(0.0, 0.0, 0); mats.len()];
    for s in 0..e.rb.n {
        let t = d[s * 8 + 1][0] as usize; let Some(k) = mats.iter().position(|&m| m == t) else { continue };
        n += 1; let r = d[s * 8 + 2];
        if (r[1] as i32) & engine::F_WELD != 0 { wtag += 1; }
        *gm.entry(r[0].to_bits()).or_default() += 1;
        let p = d[s * 8]; cen[k].0 += p[0] as f64; cen[k].1 += p[1] as f64; cen[k].2 += 1;
        for h in 0..2 { for q in 0..4 {
            let b = d[s * 8 + 3 + h][q]; if b < 0.5 { continue; }
            let j = b.round() as usize - 1; if j < e.rb.n && d[j * 8 + 1][0] as usize != t { cross += 1; }
        } }
    }
    let mut groups: Vec<(f32, usize)> = gm.into_iter().map(|(g, c)| (f32::from_bits(g), c)).collect();
    groups.sort_by(|a, b| b.1.cmp(&a.1));
    let cen = cen.iter().zip(mats).map(|(c, &m)| (e.db.mats[m].name.clone(), (c.0 / c.2.max(1) as f64) as f32, (c.1 / c.2.max(1) as f64) as f32)).collect();
    St { n, groups, cross: cross / 2, cen, wtag }
}

fn show(tag: &str, s: &St) {
    let gs: Vec<String> = s.groups.iter().take(6).map(|(g, c)| format!("{}:{}", g, c)).collect();
    let cs: Vec<String> = s.cen.iter().map(|(n, x, y)| format!("{n}({x:.1},{y:.1})")).collect();
    println!("{tag}: 입자 {} 덩어리 {}개 [{}] 재질 사이 결합 {} 용접표시 {} 중심 {}", s.n, s.groups.len(), gs.join(" "), s.cross, s.wtag, cs.join(" "));
}

pub fn probe(e: &mut Engine) {
    let (w, h) = (e.w as i32, e.h as i32);
    let wall = e.db.id("WALL");
    let (skin, bone, brain, steel) = (e.db.id("SKIN"), e.db.id("BONE"), e.db.id("BRAIN"), e.db.id("STEEL"));
    let mats = [skin, bone, brain];
    for x in 0..w { for y in h - 6..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    // 머리 단면: 붓 획마다 덩어리가 따로인 것처럼 재질마다 다른 덩어리
    let (cx, cy, r) = (200i32, h - 6 - 15, 14i32);
    let (gs, gb, gr) = (e.new_group(), e.new_group(), e.new_group());
    for y in -r..=r { for x in -r..=r {
        let d = ((x * x + y * y) as f32).sqrt();
        let (t, g) = if d <= 9.5 { (brain, gr) } else if d <= 12.0 { (bone, gb) } else if d <= r as f32 + 0.3 { (skin, gs) } else { continue };
        e.spawn((cx + x) as f32 + 0.5, (cy + y) as f32 + 0.5, t, SpawnOpt { group: g, ..Default::default() });
    } }
    let mut k = 0u32;
    let mut step = |e: &mut Engine, run: bool| { e.frame(run, false); e.read_poll(); k += 1; if k % 4 == 0 { e.read_start(); } };
    for _ in 0..120 { step(e, true); }
    e.read_sync(); let s0 = stat(e, &mats); show("그린 그대로", &s0);

    // 붙이기 (일시정지 중): 머리 전체를 붓으로 문지름
    let mut cells = HashSet::new();
    for y in cy - r - 1..=cy + r + 1 { for x in cx - r - 1..=cx + r + 1 { if (x - cx).pow(2) + (y - cy).pow(2) <= (r + 1).pow(2) { cells.insert((y * w + x) as usize); } } }
    let op = Op { tool: engine::T_WELD_CODE, tp: [cx as f32 + 0.5, cy as f32 + 0.5], tr: r as f32 + 1.5, tf: 5.0, grab_idx: -1, ..Default::default() };
    for _ in 0..3 { e.op = op.clone(); let n = e.merge_groups(&cells); println!("  합친 덩어리 수 {n}"); step(e, false); }
    e.op = Op { grab_idx: -1, ..Default::default() };
    for _ in 0..3 { step(e, false); }
    e.read_sync(); show("붙이기 직후(일시정지)", &stat(e, &mats));
    for _ in 0..30 { step(e, true); }
    e.read_sync(); let s1 = stat(e, &mats); show("재생 0.5초", &s1);

    // 잡아 들어 올리기 (피부 맨 위를 잡음)
    let top = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0] as usize == skin).min_by(|&a, &b| e.rb.data[a * 8][1].total_cmp(&e.rb.data[b * 8][1])).unwrap();
    let tp = e.rb.data[top * 8]; let c = [tp[0], tp[1]];
    let mut gr = Grabber::default();
    let mut gstep = |e: &mut Engine, gr: &mut Grabber, at: [f32; 2], down: bool| { gr.pointer(e, Some((at[0], at[1])), down, true); e.frame(true, false); e.read_poll(); e.read_start(); };
    for f in 0..60 { let t = f as f32 / 60.0; gstep(e, &mut gr, [c[0], c[1] - 40.0 * t], true); }
    for _ in 0..30 { gstep(e, &mut gr, [c[0], c[1] - 40.0], true); }
    e.read_sync(); show("피부를 잡고 40칸 들어 올림", &stat(e, &mats));
    gstep(e, &mut gr, [c[0], c[1] - 40.0], false);
    for _ in 0..180 { step(e, true); }
    e.read_sync(); let s2 = stat(e, &mats); show("놓고 3초 (떨어져 바닥)", &s2);

    // 되돌리기 복사·되살리기 (저장 파일도 같은 버퍼 A 원본)
    let snap = e.snap_gpu();
    e.reset(); e.read_sync();
    e.restore_gpu(&snap); for _ in 0..10 { step(e, true); }
    e.read_sync(); show("되살린 뒤", &stat(e, &mats));

    // 떼기: 머리 전체
    let mut pp = PropPass::new(e);
    pp.apply(e, PropU { area: prop::AREA_CIRCLE, tp: [cx as f32 + 0.5, (cy) as f32 + 0.5], tr: 60.0, mode: prop::MODE_UNBOND, only: -1, ..Default::default() });
    for _ in 0..20 { step(e, true); }
    e.read_sync(); show("떼기 뒤", &stat(e, &mats));

    // 다시 붙이고 강철 공을 옆에서 쏨
    e.read_sync();
    let hc = { let s = stat(e, &mats); (s.cen[0].1, s.cen[0].2) };
    let mut cells = HashSet::new();
    for y in (hc.1 as i32) - 20..=(hc.1 as i32) + 20 { for x in (hc.0 as i32) - 20..=(hc.0 as i32) + 20 { if x >= 0 && y >= 0 && x < w && y < h { cells.insert((y * w + x) as usize); } } }
    let op = Op { tool: engine::T_WELD_CODE, tp: [hc.0, hc.1], tr: 20.0, tf: 5.0, grab_idx: -1, ..Default::default() };
    for _ in 0..2 { e.op = op.clone(); e.merge_groups(&cells); step(e, true); }
    e.op = Op { grab_idx: -1, ..Default::default() };
    for _ in 0..30 { step(e, true); }
    e.read_sync(); show("다시 붙임", &stat(e, &mats));
    let ms: f32 = std::env::var("PROBE_V").ok().and_then(|v| v.parse().ok()).unwrap_or(300.0);
    let gball = e.new_group();
    let (bx, by) = (hc.0 - 40.0, hc.1);
    for y in -3..=3 { for x in -3..=3 { if x * x + y * y <= 10 { e.spawn(bx + x as f32, by + y as f32, steel, SpawnOpt { group: gball, ..Default::default() }); } } }
    for _ in 0..3 { step(e, true); }
    let v = ms / (engine::CELL_M * 60.0 * e.db.sub as f32);
    e.launch = Some(Launch { kind: 1, rect: [0.0; 4], group: gball, new_group: 0.0, vel: [v, 0.0] }); e.bump_v(v);
    for f in 0..90 { step(e, true); if f == 10 || f == 89 { e.read_sync(); show(&format!("강철 공 {ms} m/s 맞고 {}프레임", f + 1), &stat(e, &mats)); } }
}
