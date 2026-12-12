// 덩어리별 합: 입자 하나가 자기 덩어리 칸에 한 점을 더한다 (더하기 섞기).
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> cur: array<vec4<f32>>;
@group(0) @binding(3) var tGS0: texture_2d<f32>;
@group(0) @binding(4) var tGS1: texture_2d<f32>;
@group(0) @binding(5) var<storage, read> slp: array<u32>;
@group(0) @binding(2) var tGS2: texture_2d<f32>;   // 첫 합의 Σm·v.y (회전 합을 덩어리 평균 속도 기준으로 잴 때)
@group(0) @binding(6) var<storage, read> xfer: array<vec4<f32>>;   // [3NP+i]: phys가 F_DPX와 함께 쓴 실제 충격량(나누지 않고 더한다)
// 벽 열 앞쪽 무게: 움직이는 방향 앞쪽(덩어리 중심에서 본 자리 p·진행 방향)일수록 WALL_LB칸마다 e배. gsum이 덩어리별로 Σm·w를 모으고 shape가 같은 식으로 나눈다
fn wallW(p: vec2<f32>, v: vec2<f32>) -> f32 { let sv = length(v); if (!WALL_FRONT || sv < 1e-5) { return 1.0; } return exp(clamp(dot(p, v / sv) / WALL_LB, -40.0, 40.0)); }
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }

struct VO { @builtin(position) pos: vec4<f32>, @location(0) @interpolate(flat) v0: vec4<f32>, @location(1) @interpolate(flat) v1: vec4<f32>, @location(2) @interpolate(flat) v2: vec4<f32>, @location(3) @interpolate(flat) v3: vec4<f32> };
struct Pre { ok: bool, m: f32, x: vec2<f32>, v: vec2<f32>, r: vec2<f32>, dp: vec2<f32>, gt: vec2<i32>, pin: bool, dpx: bool, i: i32 };

fn pre(vi: u32) -> Pre {
  var p: Pre; p.ok = false;
  let b = i32(vi) * 8;
  let Q = cur[b + 1]; let mat = ri(Q.x); if (mat == 0) { return p; }
  let R = cur[b + 2]; let fl = ri(R.y); if (R.x < 0.5 || (fl & F_BROKEN) != 0) { return p; }
  let m0 = MT(mat, 0); if (ri(m0.x) != 1) { return p; }
  p.pin = (fl & F_PIN) != 0 || MT(mat, 7).y > 0.5; p.dpx = (fl & F_DPX) != 0; p.i = i32(vi);
  p.m = select(m0.y, 400.0, p.pin);
  let Pp = cur[b]; p.x = Pp.xy; p.v = select(Pp.zw, vec2<f32>(0.0), p.pin); let S = cur[b + 7]; p.r = S.xy; p.dp = select(S.zw, vec2<f32>(0.0), p.pin);   // 고정 입자의 S.zw는 닻 하중 누적(phys.wgsl)
  let g = gIdx(R.x); p.gt = vec2<i32>(g % GSW, g / GSW);
  if (slp[SLP_G0 + g] != slp[SLP_STEP]) { return p; } // 모두 잠든 덩어리는 이번 단계에 합을 내지 않는다 (shape도 그 덩어리는 건드리지 않음)
  p.ok = true; return p;
}
fn place(p: Pre) -> vec4<f32> { let at = (vec2<f32>(p.gt) + 0.5) / f32(GSW); return vec4<f32>(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.5, 1.0); }

@vertex fn vs0(@builtin(vertex_index) vi: u32) -> VO {
  var o: VO; o.pos = vec4<f32>(2.0, 2.0, 0.5, 1.0); o.v0 = vec4<f32>(0.0); o.v1 = vec4<f32>(0.0); o.v2 = vec4<f32>(0.0); o.v3 = vec4<f32>(0.0);
  let p = pre(vi); if (!p.ok) { return o; }
  o.pos = place(p); let m = p.m; let uu = p.x - p.r; let r = p.r; let v = p.v; let dp = p.dp;
  o.v0 = vec4<f32>(m, m * uu.x, m * uu.y, m * dot(r, r));
  o.v1 = vec4<f32>(m * r.x, m * r.y, select(0.0, 1.0, p.pin), m * v.x);
  o.v2 = vec4<f32>(m * v.y, dp, select(0.0, 1.0, dot(dp, dp) > 0.0));
  return o;
}
@vertex fn vs1(@builtin(vertex_index) vi: u32) -> VO {
  var o: VO; o.pos = vec4<f32>(2.0, 2.0, 0.5, 1.0); o.v0 = vec4<f32>(0.0); o.v1 = vec4<f32>(0.0); o.v2 = vec4<f32>(0.0); o.v3 = vec4<f32>(0.0);
  let pp = pre(vi); if (!pp.ok) { return o; }
  o.pos = place(pp); let m = pp.m; let uu = pp.x - pp.r; let r = pp.r; let v = pp.v; let dp = pp.dp;
  let s0 = textureLoad(tGS0, pp.gt, 0); let s1 = textureLoad(tGS1, pp.gt, 0);
  let ub = s0.yz / s0.x; let rb = s1.xy / s0.x; let q = r - rb; let p = q + (uu - ub);
  o.v0 = vec4<f32>(m * p.x * q.x, m * p.x * q.y, m * p.y * q.x, m * p.y * q.y);
  // w: 벽 열을 앞쪽에 몰아줄 무게 합 Σm·wf (shape.wgsl wallW와 같은 식이라 나눠 주는 열의 합이 정확히 맞다)
  // 각운동량은 덩어리 평균 속도에 대한 상대 속도로 잰다(GS_LREL). 그냥 v로 재면 Σm·p가 0이어야 하는데 중심(rb·ub)을 f32 합으로 구한 오차 δc만큼
  // δc × (M·V)가 회전으로 새어, 공기·중력 없이 40 m/s로 나는 막대가 프레임마다 0.5~1°씩 혼자 돌았다(화면 높이·속도에 비례, 80 m/s면 2°)
  var vw = v; if (GS_LREL) { let s2 = textureLoad(tGS2, pp.gt, 0); vw = v - vec2<f32>(s1.w, s2.x) / s0.x; }
  o.v1 = vec4<f32>(m * (p.x * vw.y - p.y * vw.x), m * dot(p, p), p.x * dp.y - p.y * dp.x, m * wallW(p, v));
  return o;
}
// 실제 충격량(gs5)·벽 접촉(gs6) 합: F_DPX 입자(맞닿은 몇 개)만 점을 찍는다. 다른 입자는 화면 밖이라 섞기 일이 없다
// (gsum1에 두 목표를 더 달면 모든 입자가 네 목표에 섞어 써서 gsum이 15% 느려졌다)
@vertex fn vs1b(@builtin(vertex_index) vi: u32) -> VO {
  var o: VO; o.pos = vec4<f32>(2.0, 2.0, 0.5, 1.0); o.v0 = vec4<f32>(0.0); o.v1 = vec4<f32>(0.0); o.v2 = vec4<f32>(0.0); o.v3 = vec4<f32>(0.0);
  let b = i32(vi) * 8; if ((ri(cur[b + 2].y) & F_DPX) == 0) { return o; }
  let pp = pre(vi); if (!pp.ok || !pp.dpx || pp.pin) { return o; }
  o.pos = place(pp); let uu = pp.x - pp.r;
  let s0 = textureLoad(tGS0, pp.gt, 0); let s1 = textureLoad(tGS1, pp.gt, 0);
  let ub = s0.yz / s0.x; let rb = s1.xy / s0.x; let p = (pp.r - rb) + (uu - ub);
  let xe = xfer[3 * i32(arrayLength(&xfer) / 7u) + pp.i]; let de = xe.xy; let dw = select(xe.zw, vec2<f32>(0.0), xe.z > 1e29 && !GS_DW1E30);   // z = 1e30은 판 계산(mpm)이 닻에 남긴 표시: phys가 안 지나가고(잠든 입자) 남으면 벽 충격량 1e30으로 읽혀 폭주했다
  o.v0 = vec4<f32>(de, p.x * de.y - p.y * de.x, select(0.0, 1.0, dot(de, de) > 0.0)); o.v1 = vec4<f32>(dw, p.x * dw.y - p.y * dw.x, select(0.0, 1.0, dot(dw, dw) > 0.0));
  return o;
}
struct F3 { @location(0) a: vec4<f32>, @location(1) b: vec4<f32>, @location(2) c: vec4<f32> };
struct F2 { @location(0) a: vec4<f32>, @location(1) b: vec4<f32> };
@fragment fn fs3(i: VO) -> F3 { return F3(i.v0, i.v1, i.v2); }
@fragment fn fs2(i: VO) -> F2 { return F2(i.v0, i.v1); }
struct F4 { @location(0) a: vec4<f32>, @location(1) b: vec4<f32>, @location(2) c: vec4<f32>, @location(3) d: vec4<f32> };
@fragment fn fs4(i: VO) -> F4 { return F4(i.v0, i.v1, i.v2, i.v3); }
// 한 렌더 패스(목표 넷: gs3·gs4·gs5·gs6)에서 gsum1과 gsum1b를 이어 그린다: 쓰지 않는 목표는 파이프라인 쓰기 마스크를 비워 섞지 않는다
@fragment fn fs1m(i: VO) -> F4 { return F4(i.v0, i.v1, vec4<f32>(0.0), vec4<f32>(0.0)); }
@fragment fn fs1bm(i: VO) -> F4 { return F4(vec4<f32>(0.0), vec4<f32>(0.0), i.v0, i.v1); }
@fragment fn fsClr4() -> F4 { return F4(vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0)); }
// 지우기: 화면 전체 삼각형으로 0을 쓴다 (가위 사각형으로 쓰는 줄만 지운다: 덩어리 번호가 작으면 256×256 전체를 지우지 않게)
@vertex fn vsClr(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
  let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u)); return vec4<f32>(p * 2.0 - 1.0, 0.5, 1.0);
}
@fragment fn fsClr3() -> F3 { return F3(vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0)); }
@fragment fn fsClr2() -> F2 { return F2(vec4<f32>(0.0), vec4<f32>(0.0)); }
