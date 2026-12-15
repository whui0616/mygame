// 벡터 그림(SVG) 불러오기: 도형의 윤곽선만 꺾은선으로 뽑아 두고, 크기·자리·회전·선 굵기를 정해 격자 칸으로 바꾼다.
// 속 채우기는 하지 않는다 (선만). 칸으로 바꾼 뒤 재질 입자로 놓는 일은 tools.rs가 한다.
use std::path::Path;

/// 불러온 그림: 꺾은선들 (그림 단위, 왼쪽 위가 0), 그림 크기
#[derive(Clone)]
pub struct VecImg { pub name: String, pub polys: Vec<Vec<[f32; 2]>>, pub size: [f32; 2] }

/// 놓는 중인 그림: 가운데 자리(칸), 칸/그림 단위, 회전(도), 뒤집기, 선 굵기(칸)
#[derive(Clone)]
pub struct Place { pub img: VecImg, pub pos: [f32; 2], pub scale: f32, pub rot: f32, pub flip_h: bool, pub flip_v: bool, pub thick: f32 }

pub fn load(p: &Path) -> Result<VecImg, String> {
    let b = std::fs::read(p).map_err(|e| format!("파일을 열지 못했어요: {e}"))?;
    let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    parse(&b, name)
}

pub fn parse(b: &[u8], name: String) -> Result<VecImg, String> {
    let mut opt = usvg::Options::default();
    opt.resources_dir = None;
    let tree = usvg::Tree::from_data(b, &opt, &usvg::Resolvers::default()).map_err(|e| format!("SVG를 읽지 못했어요: {e}"))?;
    let mut polys = Vec::new();
    let s = tree.size();
    let tol = (s.width().max(s.height()) / 600.0).max(1e-4);
    walk(tree.root(), tol, &mut polys);
    polys.retain(|p: &Vec<[f32; 2]>| p.len() >= 2);
    if polys.is_empty() { return Err("그림에 선이 없어요 (글자·사진은 빼고 도형만 읽어요. 글자는 그림 프로그램에서 윤곽선으로 바꿔 주세요).".into()); }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in &polys { for q in p { x0 = x0.min(q[0]); y0 = y0.min(q[1]); x1 = x1.max(q[0]); y1 = y1.max(q[1]); } }
    for p in &mut polys { for q in p.iter_mut() { q[0] -= x0; q[1] -= y0; } }
    Ok(VecImg { name, polys, size: [(x1 - x0).max(1e-3), (y1 - y0).max(1e-3)] })
}

fn walk(g: &usvg::Group, tol: f32, out: &mut Vec<Vec<[f32; 2]>>) {
    for n in g.children() {
        match n {
            usvg::Node::Group(g) => walk(g, tol, out),
            usvg::Node::Path(p) if p.is_visible() => {
                let ts = p.abs_transform();
                let tp = |q: usvg::tiny_skia_path::Point| { let mut q = q; ts.map_point(&mut q); [q.x, q.y] };
                let mut cur: Vec<[f32; 2]> = Vec::new();
                let mut start = [0.0f32; 2];
                for seg in p.data().segments() {
                    use usvg::tiny_skia_path::PathSegment as S;
                    match seg {
                        S::MoveTo(a) => { if cur.len() >= 2 { out.push(std::mem::take(&mut cur)); } cur.clear(); start = tp(a); cur.push(start); }
                        S::LineTo(a) => cur.push(tp(a)),
                        S::QuadTo(c, a) => {
                            let p0 = *cur.last().unwrap_or(&start); let (c, a) = (tp(c), tp(a));
                            let n = seg_n(&[p0, c, a], tol);
                            for k in 1..=n { let t = k as f32 / n as f32; let u = 1.0 - t;
                                cur.push([u * u * p0[0] + 2.0 * u * t * c[0] + t * t * a[0], u * u * p0[1] + 2.0 * u * t * c[1] + t * t * a[1]]); }
                        }
                        S::CubicTo(c1, c2, a) => {
                            let p0 = *cur.last().unwrap_or(&start); let (c1, c2, a) = (tp(c1), tp(c2), tp(a));
                            let n = seg_n(&[p0, c1, c2, a], tol);
                            for k in 1..=n { let t = k as f32 / n as f32; let u = 1.0 - t;
                                let (b0, b1, b2, b3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                                cur.push([b0 * p0[0] + b1 * c1[0] + b2 * c2[0] + b3 * a[0], b0 * p0[1] + b1 * c1[1] + b2 * c2[1] + b3 * a[1]]); }
                        }
                        S::Close => { if !cur.is_empty() { cur.push(start); } if cur.len() >= 2 { out.push(std::mem::take(&mut cur)); } cur.clear(); }
                    }
                }
                if cur.len() >= 2 { out.push(cur); }
            }
            _ => {}
        }
        // 무늬·잘라내기 안의 도형은 보이는 선이 아니라 뺀다
    }
}

/// 곡선을 몇 토막으로 나눌지: 조절점 꺾은선 길이 / 허용 오차
fn seg_n(p: &[[f32; 2]], tol: f32) -> usize {
    let l: f32 = p.windows(2).map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt()).sum();
    ((l / tol).sqrt().ceil() as usize).clamp(2, 64)
}

impl Place {
    /// 그림 단위 점 → 칸 좌표
    pub fn map(&self, q: [f32; 2]) -> [f32; 2] {
        let mut x = q[0] - self.img.size[0] / 2.0; let mut y = q[1] - self.img.size[1] / 2.0;
        if self.flip_h { x = -x; } if self.flip_v { y = -y; }
        let (s, c) = self.rot.to_radians().sin_cos();
        [self.pos[0] + (x * c - y * s) * self.scale, self.pos[1] + (x * s + y * c) * self.scale]
    }
    /// 돌린 뒤의 네 모서리 (칸 좌표)
    pub fn corners(&self) -> [[f32; 2]; 4] {
        let [w, h] = self.img.size;
        [self.map([0.0, 0.0]), self.map([w, 0.0]), self.map([w, h]), self.map([0.0, h])]
    }
    /// 선이 지나가는 칸 (격자 w×h 안). 선 굵기 thick 칸: 칸 가운데가 선분에서 thick/2 안이면 칠한다 (1칸 굵기는 끊김 없는 한 줄)
    pub fn cells(&self, w: usize, h: usize) -> Vec<(i32, i32)> {
        let mut m = vec![false; w * h];
        // 칸 경계에 딱 걸친 선이 양쪽 칸을 다 칠하지 않게 아주 조금 비켜 놓는다
        let r = (self.thick * 0.5).max(0.5);
        for p in &self.img.polys {
            let pts: Vec<[f32; 2]> = p.iter().map(|&q| { let m = self.map(q); [m[0] + 1.3e-3, m[1] + 0.7e-3] }).collect();
            for s in pts.windows(2) { stamp_seg(&mut m, w, h, s[0], s[1], r); }
            if pts.len() == 1 { stamp_seg(&mut m, w, h, pts[0], pts[0], r); }
        }
        let mut v = Vec::new();
        for y in 0..h { for x in 0..w { if m[y * w + x] { v.push((x as i32, y as i32)); } } }
        v
    }
}

fn stamp_seg(m: &mut [bool], w: usize, h: usize, a: [f32; 2], b: [f32; 2], r: f32) {
    let x0 = ((a[0].min(b[0]) - r).floor() as i32).max(0); let x1 = ((a[0].max(b[0]) + r).ceil() as i32).min(w as i32 - 1);
    let y0 = ((a[1].min(b[1]) - r).floor() as i32).max(0); let y1 = ((a[1].max(b[1]) + r).ceil() as i32).min(h as i32 - 1);
    if x0 > x1 || y0 > y1 { return; }
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let ll = dx * dx + dy * dy;
    for y in y0..=y1 { for x in x0..=x1 {
        let (px, py) = (x as f32 + 0.5 - a[0], y as f32 + 0.5 - a[1]);
        let t = if ll > 0.0 { ((px * dx + py * dy) / ll).clamp(0.0, 1.0) } else { 0.0 };
        let (ex, ey) = (px - t * dx, py - t * dy);
        if ex * ex + ey * ey <= r * r { m[y as usize * w + x as usize] = true; }
    } }
}

/// 칸 묶음을 이어진 덩어리(8방향)로 나눈다: 덩어리마다 번호 (cells와 같은 순서)
pub fn components(cells: &[(i32, i32)], w: usize, h: usize) -> Vec<u32> {
    let mut idx = vec![u32::MAX; w * h];
    for (k, &(x, y)) in cells.iter().enumerate() { idx[y as usize * w + x as usize] = k as u32; }
    let mut comp = vec![u32::MAX; cells.len()];
    let mut n = 0;
    for k in 0..cells.len() {
        if comp[k] != u32::MAX { continue; }
        comp[k] = n; let mut st = vec![k];
        while let Some(j) = st.pop() {
            let (x, y) = cells[j];
            for dy in -1..=1 { for dx in -1..=1 {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h { continue; }
                let i = idx[ny as usize * w + nx as usize];
                if i != u32::MAX && comp[i as usize] == u32::MAX { comp[i as usize] = n; st.push(i as usize); }
            } }
        }
        n += 1;
    }
    comp
}

#[cfg(test)]
mod tests {
    use super::*;
    const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100" viewBox="0 0 200 100">
        <rect x="10" y="10" width="80" height="80" fill="red"/>
        <g transform="translate(100,0)"><circle cx="50" cy="50" r="40" fill="none" stroke="black"/></g>
        <text x="0" y="0">무시</text></svg>"#;

    fn place() -> Place {
        let img = parse(SVG.as_bytes(), "t.svg".into()).unwrap();
        Place { img, pos: [100.0, 60.0], scale: 1.0, rot: 0.0, flip_h: false, flip_v: false, thick: 1.0 }
    }

    #[test]
    fn reads_outlines_only() {
        let p = place();
        // 사각형 + 원 = 꺾은선 둘, 그림 크기는 도형 범위 (10..190 × 10..90)
        assert_eq!(p.img.polys.len(), 2);
        assert!((p.img.size[0] - 180.0).abs() < 0.5 && (p.img.size[1] - 80.0).abs() < 0.5, "{:?}", p.img.size);
        let c = p.cells(480, 208);
        // 속은 안 채움: 사각형 가운데 칸은 비어 있다 (사각형은 왼쪽 위 10,20 → 90,100 칸)
        assert!(!c.contains(&(50, 60)));
        assert!(c.contains(&(10, 60)) || c.contains(&(9, 60)));
        // 사각형 둘레 ~320칸 + 원 둘레 ~251칸 정도, 속을 채웠다면 수천 칸
        assert!(c.len() > 450 && c.len() < 800, "{}", c.len());
    }

    #[test]
    fn one_cell_lines_are_connected() {
        let mut p = place();
        for rot in [0.0, 17.0, 33.0, 45.0, 71.0] {
            p.rot = rot;
            let c = p.cells(480, 208);
            let comp = components(&c, 480, 208);
            let n = comp.iter().max().unwrap() + 1;
            assert_eq!(n, 2, "회전 {rot}°에서 선이 끊김: 덩어리 {n}개");
        }
    }

    #[test]
    fn scale_and_thickness() {
        let mut p = place();
        let a = p.cells(480, 208).len();
        p.thick = 3.0;
        let b = p.cells(480, 208).len();
        assert!(b as f32 > a as f32 * 2.5, "{a} {b}");
        p.thick = 1.0; p.scale = 0.5;
        let c = p.cells(480, 208).len();
        assert!((c as f32) < a as f32 * 0.6, "{a} {c}");
    }

    #[test]
    fn rejects_empty() {
        assert!(parse(b"<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'></svg>", "e".into()).is_err());
        assert!(parse(b"not svg", "e".into()).is_err());
    }
}
