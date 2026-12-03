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
// 화면 밖은 열린 바깥 공기: 압력 0(대기압), 속도는 경계 칸 그대로 흘러 나간다.
// (예전엔 밖 압력을 경계 칸 압력으로 두어, 위로 빠져나가는 흐름이 맨 윗줄 압력을 끝없이 낮추고 그 음압이 다시 흐름을 끌어올렸다)
fn ldo(c: vec2<i32>) -> vec4<f32> {
  let sz = vec2<i32>(textureDimensions(tA));
  let q = textureLoad(tA, clamp(c, vec2<i32>(0), sz - 1), 0);
  if (c.x < 0 || c.y < 0 || c.x >= sz.x || c.y >= sz.y) { return vec4<f32>(q.xy, 0.0, q.w); }
  return q;
}
const AIR_BUOY: f32 = 0.004; const AIR_VB: f32 = 0.064;
// 공기 1: 압력과 속도 (tA = 공기, tB = 공기 원천)
// 막힌 면으로는 압력이 밀지 못하고(경사는 한쪽만), 흐름이 지나가지 못하며(발산은 면 흐름으로), 압력이 번지지 않는다.
// 모든 면이 열려 있으면 예전 식과 같다.
@fragment
fn air1(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
  let c = vec2<i32>(fc.xy);
  let a = ld(tA, c) + ld(tB, c);
  let l = ldo(c - vec2<i32>(1, 0)); let r = ldo(c + vec2<i32>(1, 0));
  let up = ldo(c - vec2<i32>(0, 1)); let d = ldo(c + vec2<i32>(0, 1));
  let f = fo(c); let oR = f.x; let oD = f.y;
  let oL = fo(c - vec2<i32>(1, 0)).x; let oU = fo(c - vec2<i32>(0, 1)).y;
  let g = vec2<f32>((r.z - a.z) * oR + (a.z - l.z) * oL, (d.z - a.z) * oD + (a.z - up.z) * oU);
  var v = a.xy - g * 0.05;
  let Ta = airTC[c.y * i32(textureDimensions(tA).x) + c.x].x;
  // 더운 공기 기둥의 속도는 실제로 √(g·L·ΔT/T) 정도(용암 위 1~3 m/s)에서 멈춘다: 그 속도까지만 밀어 올린다.
  // 0.045칸/세부 단계 ≈ 1.4 m/s (ΔT/T = 0.5). 차가운 공기는 같은 식으로 가라앉는다.
  let xb = clamp((Ta - AMB) / max(Ta + 273.15, 20.0), -1.0, 3.0);
  let vb = AIR_VB * sqrt(abs(xb));
  if (xb > 0.0 && v.y > -vb) { v.y = max(v.y - AIR_BUOY * xb, -vb); }
  if (xb < 0.0 && v.y < vb) { v.y = min(v.y - AIR_BUOY * xb, vb); }
  let div = ((a.x + r.x) * oR - (l.x + a.x) * oL + (a.y + d.y) * oD - (up.y + a.y) * oU) * 0.5;
  var p = a.z - div;
  p += 0.02 * (oR * (r.z - p) + oL * (l.z - p) + oD * (d.z - p) + oU * (up.z - p));
  // 벽으로 향하는 흐름은 멈춘다 (반쯤 열린 면까지는 그대로)
  v.x *= clamp(select(oL, oR, v.x > 0.0) * 2.0, 0.0, 1.0);
  v.y *= clamp(select(oU, oD, v.y > 0.0) * 2.0, 0.0, 1.0);
  return vec4<f32>(v * 0.995, p * 0.993, 0.0);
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
