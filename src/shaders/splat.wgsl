// 폭풍(0)과 공기 압력(1), 장치 바람(2), 한 점(3: 폭풍, 4: 공기)을 마당에 더한다.
struct SPU { mode: i32, res: f32, br: f32, count: u32, pt: vec4<f32>, ptPow: vec4<f32>, target_: vec2<f32>, p0: f32, p1: f32 };
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> cur: array<vec4<f32>>;
@group(0) @binding(2) var<uniform> u: SPU;
// 공기 막힘 화소 (airwall.wgsl, 지난 공기 단계): 비트 4 = 고체
@group(0) @binding(3) var<storage, read> amask: array<u32>;
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
fn EX(m: i32, k: i32) -> vec4<f32> { return matT[NM * MTW + m * 2 + k]; }

struct VO { @builtin(position) pos: vec4<f32>, @location(0) d: vec2<f32>, @location(1) @interpolate(flat) pw: vec4<f32>, @location(2) @interpolate(flat) vm: f32, @location(3) @interpolate(flat) ctr: vec3<f32> };

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VO {
  var o: VO; o.pos = vec4<f32>(2.0, 2.0, 0.5, 1.0); o.d = vec2<f32>(0.0); o.pw = vec4<f32>(0.0); o.vm = 0.0; o.ctr = vec3<f32>(0.0);
  var at: vec2<f32>; var rad = 0.0; var pw = vec4<f32>(0.0); var vm = 0.0;
  if (u.mode >= 3) { at = u.pt.xy; rad = u.pt.z; pw = u.ptPow; vm = u.pt.w; }
  else {
    let b = i32(ii) * 8;
    let Q = cur[b + 1]; let mat = ri(Q.x); if (mat == 0) { return o; }
    let R = cur[b + 2]; let fl = ri(R.y);
    at = cur[b].xy;
    if (u.mode == 1 && (fl & F_VAPOR) != 0) { rad = 2.5; pw = vec4<f32>(0.0, 0.0, 0.1, 0.0); }
    else if (u.mode <= 1) {
      if ((fl & F_DET) == 0) { return o; }
      // 고폭약 생성 가스(HE_GAS)는 압력으로 직접 민다(propgas): 폭풍 마당의 미는 몫은 0. 열과 공기 압력(폭풍파)은 그대로 뿌린다
      let om = ri(Q.w - 1000.0); if (om < 1 || om > NM - 1) { return o; }
      var m3 = MT(om, 3);
      if (m3.y <= 0.0) { let w = MT(om, 10).y; if (MT(om, 9).w > 0.0) { m3 = vec4<f32>(3.0, 22.0, 0.0, 0.0); } else { m3 = vec4<f32>(2.0 + w * 2.0, w * 25.0, 0.0, 0.0); } }
      let k = ri(m3.z);
      rad = m3.x * select(1.0, 0.6, k == 4) * u.br; let P = m3.y * select(1.0, 0.5, k == 4);
      // 폭발열과 생성 가스 팽창은 실제 폭약 자료(EX)에서, 없으면 웹판 비율
      let ex = EX(om, 0);
      let heat = select(P * 0.55, ex.z * select(1.0, 0.5, k == 4), ex.x > 0.0);
      if (u.mode == 0) { pw = vec4<f32>(P, select(select(heat, 0.0, k == 3), -P * 0.9, k == 2), select(0.0, 1.0, k == 3), 0.0); }
      // 고폭약 생성 가스는 미는 몫(x)만 뺀다: 폭발 열(불덩이·달궈진 면)은 예전처럼 뿌린다
      // (2026-12-12 이 줄이 if와 else 사이에 끼어 else가 여기에 붙었었다: 폭풍 마당(mode 0)에서 생성 가스가 아닌 폭발(성형 작약 분류·파편탄 등)은
      //  미는 몫·열 대신 공기 압력 값이 넷째 칸(EMP)에 들어가, 슬로모션에서 그 둘레 금속에 전류가 켜져 전기가 흐르는 것처럼 보였다. BLAST_ELSE_OLD=1이면 예전)
      if (u.mode == 0) { if (mat == M_PGAS) { pw.x = 0.0; } }
      else { pw = vec4<f32>(0.0, 0.0, select(P * 0.08, ex.y * select(1.0, 0.5, k == 4), ex.x > 0.0), 0.0); rad *= 1.4; }
    } else {
      if (mat == M_PUMP || mat == M_SUCK) { rad = 3.0; pw = vec4<f32>(0.0, 0.0, select(-0.06, 0.06, mat == M_PUMP) * Q.w, 0.0); vm = 1.0; }
      else if (mat == M_FAN) {
        let dd = ri(fmod(Q.w, 10.0)); let st = floor(Q.w / 10.0);
        var dir = vec2<f32>(0.0, -1.0); if (dd == 0) { dir = vec2<f32>(1.0, 0.0); } else if (dd == 1) { dir = vec2<f32>(0.0, 1.0); } else if (dd == 2) { dir = vec2<f32>(-1.0, 0.0); }
        rad = 2.0; pw = vec4<f32>(dir * 0.004 * st, 0.0, 0.0); vm = 1.0;
      } else { return o; }
    }
  }
  // 웹판의 점 크기(2*rad/res+1 화소)와 같은 정사각형
  let half = rad + u.res * 0.5;
  var cs = array<vec2<f32>, 6>(vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0));
  let c = cs[vi];
  let w = at + c * half;
  o.pos = vec4<f32>(w.x / f32(W) * 2.0 - 1.0, 1.0 - w.y / f32(H) * 2.0, 0.5, 1.0);
  o.d = c; o.pw = pw; o.vm = vm; o.ctr = vec3<f32>(at, half);
  return o;
}
// 터진 곳에서 이 화소까지 고체 화소가 가로막는지 (폭발 가스 압력이 벽 너머 칸에 바로 놓이지 않게)
fn blocked(a0: vec2<f32>, a1: vec2<f32>) -> bool {
  let dd = a1 - a0; let n = i32(min(ceil(length(dd)), 48.0));
  for (var k = 1; k <= n; k++) {
    let q = vec2<i32>(floor(a0 + dd * f32(k) / f32(n)));
    if (q.x < 0 || q.y < 0 || q.x >= W || q.y >= H) { return false; }
    if ((amask[q.y * W + q.x] & 4u) != 0u) { return true; }
  }
  return false;
}
@fragment
fn fs(i: VO) -> @location(0) vec4<f32> {
  let d = i.d; let l = length(d); if (l > 1.0) { discard; } let f = 1.0 - l;
  if (u.mode == 1 && i.vm < 0.5 && blocked(i.ctr.xy, i.ctr.xy + d * i.ctr.z)) { discard; }
  if (i.vm > 0.5) { return vec4<f32>(i.pw.xy * f, i.pw.z * f, 0.0); }
  var dir = vec2<f32>(0.0); if (l > 1e-3) { dir = d / l; }
  if (u.mode == 0 || u.mode == 3) { return vec4<f32>(dir * i.pw.x * f, i.pw.y * f, i.pw.z * f); }
  return vec4<f32>(dir * i.pw.z * 0.3 * f, i.pw.z * f, 0.0);
}
