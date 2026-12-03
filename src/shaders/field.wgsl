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

// 공기 1: 압력과 속도 (tA = 공기, tB = 공기 원천)
@fragment
fn air1(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
  let c = vec2<i32>(fc.xy);
  let a = ld(tA, c) + ld(tB, c);
  let l = ld(tA, c - vec2<i32>(1, 0)); let r = ld(tA, c + vec2<i32>(1, 0));
  let up = ld(tA, c - vec2<i32>(0, 1)); let d = ld(tA, c + vec2<i32>(0, 1));
  let v = a.xy - vec2<f32>(r.z - l.z, d.z - up.z) * 0.05;
  var p = a.z - ((r.x - l.x) + (d.y - up.y)) * 0.5;
  p = mix(p, (l.z + r.z + up.z + d.z) * 0.25, 0.08);
  return vec4<f32>(v * 0.995, p * 0.993, 0.0);
}
// 공기 2: 속도를 실어 나르기
@fragment
fn air2(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
  let sz = vec2<f32>(textureDimensions(tA)); let p = fc.xy;
  let a = textureSampleLevel(tA, sLin, p / sz, 0.0);
  let b = textureSampleLevel(tA, sLin, (p - a.xy * 4.0) / sz, 0.0);
  return vec4<f32>(b.xy, a.z, 0.0);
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
