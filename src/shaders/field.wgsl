// 거친 마당: 공기(속도 xy, 압력 z)와 방사선·중성자·자기(nuc). 화면 전체 삼각형으로 한 칸씩 계산.
struct FU { ag: f32, an: f32, p0: f32, p1: f32 };
@group(0) @binding(0) var tA: texture_2d<f32>;
@group(0) @binding(1) var tB: texture_2d<f32>;
@group(0) @binding(2) var tC: texture_2d<f32>;
@group(0) @binding(3) var sLin: sampler;
@group(0) @binding(4) var<uniform> u: FU;

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
  let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
  return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
fn ld(t: texture_2d<f32>, c: vec2<i32>) -> vec4<f32> { let sz = vec2<i32>(textureDimensions(t)); return textureLoad(t, clamp(c, vec2<i32>(0), sz - 1), 0); }

// 공기 칸 사이 면의 열림 (airwall.wgsl): x = 오른쪽 이웃과의 면, y = 아래 이웃과의 면. 0 막힘 ~ 1 열림
@group(0) @binding(5) var<storage, read> faces: array<vec2<f32>>;
fn fo(c: vec2<i32>) -> vec2<f32> {
  let sz = vec2<i32>(textureDimensions(tA));
  if (c.x < 0 || c.y < 0 || c.x >= sz.x || c.y >= sz.y) { return vec2<f32>(1.0); }
  return faces[c.y * sz.x + c.x];
}
// 공기 온도 (airtemp.wgsl): (°C, 열용량). 더운 공기는 가벼워 떠오른다: 부력 ∝ (T − 주변)/T(K)
@group(0) @binding(6) var<storage, read> airTC: array<vec2<f32>>;
const AIR_BUOY: f32 = 0.004; const AIR_VB: f32 = 0.064;
// 공기 1은 한 프레임에 AIR_IT번 돈다 (속도 → 압력, 반쯤 엇갈린 순서라 소리가 빨라도 안정하다).
// 예전엔 프레임에 한 번, 소리가 프레임당 0.2칸(약 0.6 m/s)으로 기어서 폭발 압력이 몇 초씩 바닥에 고여 있고
// 그 압력이 만든 센 바람(수백 m/s)이 강철 덩어리까지 밀었다. 이제 AIR_IT × AIR_S배 빠르다(프레임당 약 10칸 ≈ 30 m/s):
// 열린 곳의 압력은 몇 프레임 안에 퍼져 화면 밖(대기압)으로 빠지고, 닫힌 상자 안 압력은 그대로 남는다.
// 압력 → 속도(AIR_KG)와 속도 → 압력(AIR_KB)을 같은 배수로 키워 같은 압력이 만드는 바람 세기(임피던스)는 예전과 같다.
// 빈 공기 칸 하나의 열용량 J/K (airtemp.rs cell_cap)
const AIR_C0: f32 = 0.0250718;
const AIR_IT: i32 = 16; const AIR_S: f32 = 3.0;
const AIR_KG: f32 = 0.05 * AIR_S; const AIR_KB: f32 = 0.5 * AIR_S;
// 한 번 돌 때의 감쇠 (프레임마다 예전과 같은 0.995·0.993)
const AIR_DV: f32 = 0.99968676; const AIR_DP: f32 = 0.99956107;
// 화면 밖은 열린 바깥 공기: 압력 0(대기압), 속도는 경계 칸 그대로 흘러 나간다.
// (예전엔 밖 압력을 경계 칸 압력으로 두어, 위로 빠져나가는 흐름이 맨 윗줄 압력을 끝없이 낮추고 그 음압이 다시 흐름을 끌어올렸다)
// 공기 원천(tB)은 첫 번째 돌기에서만 더해지고 그 뒤에는 비워진다
fn ldo(c: vec2<i32>) -> vec4<f32> {
  let sz = vec2<i32>(textureDimensions(tA));
  let cc = clamp(c, vec2<i32>(0), sz - 1);
  let q = textureLoad(tA, cc, 0) + textureLoad(tB, cc, 0);
  if (c.x < 0 || c.y < 0 || c.x >= sz.x || c.y >= sz.y) { return vec4<f32>(q.xy, 0.0, q.w); }
  return q;
}
// 공기 1 (속도): 압력 경사로 바람을 바꾸고, 더운 공기를 띄우고, 벽으로 향하는 흐름을 멈춘다. tA = 공기, tB = 공기 원천
// 막힌 면으로는 압력이 밀지 못한다(경사는 한쪽만).
@fragment
fn air1(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
  let c = vec2<i32>(fc.xy);
  let a = ldo(c);
  let l = ldo(c - vec2<i32>(1, 0)); let r = ldo(c + vec2<i32>(1, 0));
  let up = ldo(c - vec2<i32>(0, 1)); let d = ldo(c + vec2<i32>(0, 1));
  let f = fo(c); let oR = f.x; let oD = f.y;
  let oL = fo(c - vec2<i32>(1, 0)).x; let oU = fo(c - vec2<i32>(0, 1)).y;
  let g = vec2<f32>((r.z - a.z) * oR + (a.z - l.z) * oL, (d.z - a.z) * oD + (a.z - up.z) * oU);
  var v = a.xy - g * AIR_KG;
  let Ta = airTC[c.y * i32(textureDimensions(tA).x) + c.x].x;
  // 더운 공기 기둥의 속도는 실제로 √(g·L·ΔT/T) 정도(용암 위 1~3 m/s)에서 멈춘다: 그 속도까지만 밀어 올린다.
  // 0.045칸/세부 단계 ≈ 1.4 m/s (ΔT/T = 0.5). 차가운 공기는 같은 식으로 가라앉는다. (프레임당 AIR_BUOY, 한 번 돌 때 그 1/AIR_IT)
  let xb = clamp((Ta - AMB) / max(Ta + 273.15, 20.0), -1.0, 3.0);
  let vb = AIR_VB * sqrt(abs(xb));
  let bk = AIR_BUOY / f32(AIR_IT);
  if (xb > 0.0 && v.y > -vb) { v.y = max(v.y - bk * xb, -vb); }
  if (xb < 0.0 && v.y < vb) { v.y = min(v.y - bk * xb, vb); }
  // 벽으로 향하는 흐름은 멈춘다 (반쯤 열린 면까지는 그대로)
  v.x *= clamp(select(oL, oR, v.x > 0.0) * 2.0, 0.0, 1.0);
  v.y *= clamp(select(oU, oD, v.y > 0.0) * 2.0, 0.0, 1.0);
  return vec4<f32>(v * AIR_DV, a.z, 0.0);
}
// 공기 1 (압력): 방금 바뀐 바람의 발산(면 흐름)으로 압력을 바꾼다. tA = 공기 1(속도)의 결과, tB = 비어 있음.
// 막힌 면으로는 흐름이 지나가지 못하고 압력이 번지지 않는다.
@fragment
fn air1p(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
  let c = vec2<i32>(fc.xy);
  let a = ld(tA, c);
  let l = ldo(c - vec2<i32>(1, 0)); let r = ldo(c + vec2<i32>(1, 0));
  let up = ldo(c - vec2<i32>(0, 1)); let d = ldo(c + vec2<i32>(0, 1));
  let f = fo(c); let oR = f.x; let oD = f.y;
  let oL = fo(c - vec2<i32>(1, 0)).x; let oU = fo(c - vec2<i32>(0, 1)).y;
  let div = ((a.x + r.x) * oR - (l.x + a.x) * oL + (a.y + d.y) * oD - (up.y + a.y) * oU) * 0.5;
  var p = a.z - div * AIR_KB;
  p += 0.02 * (oR * (r.z - p) + oL * (l.z - p) + oD * (d.z - p) + oU * (up.z - p));
  // 반 넘게 입자로 찬 칸(잔해 틈, 덩어리 사이 좁은 틈)은 압력을 담아 두지 못한다: 알갱이 사이 틈으로 판 앞뒤 방 공기와 바로 통한다.
  // (그대로 두면 폭발 뒤 잔해에 갇힌 한 칸이 수십 단위 압력을 몇 초씩 들고 있었다.) 빈 칸이 대부분인 닫힌 상자 안 압력은 그대로다.
  // 열용량 tc.y = 빈 칸 비율 × 빈 칸 열용량 (airtemp.wgsl cap)
  let fr = airTC[c.y * i32(textureDimensions(tA).x) + c.x].y / AIR_C0;
  if (fr < 0.5) { p *= 0.7; }
  return vec4<f32>(a.xy, p * AIR_DP, 0.0);
}
// c에서 off(칸)만큼 떨어진 곳까지 지나는 면들의 열림 곱
fn pathOpen(c: vec2<i32>, off: vec2<f32>) -> f32 {
  let n = i32(min(ceil(max(abs(off.x), abs(off.y))), 8.0));
  var t = 1.0; var cc = c;
  for (var k = 1; k <= n; k++) {
    let q = vec2<i32>(floor(vec2<f32>(c) + 0.5 + off * f32(k) / f32(n)));
    if (q.x != cc.x) { let sx = select(-1, 1, q.x > cc.x); t *= select(fo(cc - vec2<i32>(1, 0)).x, fo(cc).x, sx > 0); cc.x += sx; }
    if (q.y != cc.y) { let sy = select(-1, 1, q.y > cc.y); t *= select(fo(cc - vec2<i32>(0, 1)).y, fo(cc).y, sy > 0); cc.y += sy; }
    if (t < 0.01) { break; }
  }
  return t;
}
// 공기 2: 속도를 실어 나르기 (벽 너머의 바람은 실어 오지 않는다)
@fragment
fn air2(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
  let sz = vec2<f32>(textureDimensions(tA)); let p = fc.xy;
  let a = textureSampleLevel(tA, sLin, p / sz, 0.0);
  let b = textureSampleLevel(tA, sLin, (p - a.xy * 4.0) / sz, 0.0);
  let t = pathOpen(vec2<i32>(p), -a.xy * 4.0);
  return vec4<f32>(mix(a.xy, b.xy, t), a.z, 0.0);
}
// 방사선: tA = 마당, tB = 원천, tC = 흡수
fn at(c: vec2<i32>, sz: vec2<i32>) -> vec4<f32> { if (c.x < 0 || c.y < 0 || c.x >= sz.x || c.y >= sz.y) { return vec4<f32>(0.0); } return textureLoad(tA, c, 0); }
@fragment
fn nuc(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
  let c = vec2<i32>(fc.xy); let sz = vec2<i32>(textureDimensions(tA));
  let avg = (at(c + vec2<i32>(1, 0), sz) + at(c - vec2<i32>(1, 0), sz) + at(c + vec2<i32>(0, 1), sz) + at(c - vec2<i32>(0, 1), sz)) * 0.25;
  let a = textureLoad(tC, c, 0); let s = textureLoad(tB, c, 0);
  let fast = avg.y * 0.97 * exp(-a.y * u.an * 0.15); let cv = clamp(a.z * 1.5, 0.0, 0.85);
  return vec4<f32>(s.x + avg.x * 0.99 * exp(-a.x * u.ag), s.y + fast * (1.0 - cv), s.z + avg.z * 0.96, (avg.w * 0.985 + fast * cv) * exp(-a.y * u.an));
}
