// 그리기: 배경(공기·방사선 보기)과 입자 사각형.
struct DU { view: i32, grid: i32, time: f32, half: f32 };
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> cur: array<vec4<f32>>;
@group(0) @binding(2) var tAir: texture_2d<f32>;
@group(0) @binding(3) var tNuc: texture_2d<f32>;
@group(0) @binding(4) var sLin: sampler;
@group(0) @binding(5) var<uniform> u: DU;
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
fn hh(a: f32) -> f32 { return fract(sin(a * 91.345) * 47453.5453); }
fn heatCol(t: f32) -> vec3<f32> {
  let x = clamp((t + 60.0) / 2000.0, 0.0, 1.0);
  var c = mix(vec3<f32>(0.05, 0.1, 0.55), vec3<f32>(0.1, 0.65, 0.9), smoothstep(0.0, 0.06, x));
  c = mix(c, vec3<f32>(0.2, 0.75, 0.3), smoothstep(0.03, 0.15, x));
  c = mix(c, vec3<f32>(0.95, 0.85, 0.2), smoothstep(0.12, 0.35, x));
  c = mix(c, vec3<f32>(0.95, 0.35, 0.1), smoothstep(0.3, 0.6, x));
  return mix(c, vec3<f32>(1.0), smoothstep(0.6, 1.0, x));
}

// ---- 배경
@vertex
fn vs_bg(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
  let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
  return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
@group(0) @binding(6) var<uniform> canvas: vec4<f32>;
@fragment
fn fs_bg(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
  let w = fc.xy / canvas.xy;
  var c = vec3<f32>(0.027, 0.035, 0.047);
  let cell = w * vec2<f32>(f32(W), f32(H));
  if (u.grid == 1) { let g = abs(fract(cell / 16.0) - 0.5); if (min(g.x, g.y) > 0.49) { c = vec3<f32>(0.06, 0.075, 0.095); } }
  let a = textureSampleLevel(tAir, sLin, w, 0.0);
  if (u.view == 2) { let pr = clamp(a.z / 6.0, -1.0, 1.0); c = mix(c, select(vec3<f32>(0.15, 0.3, 0.85), vec3<f32>(0.75, 0.18, 0.12), pr > 0.0), abs(pr)); }
  if (u.view == 3) { let s = clamp(length(a.xy) * 6.0, 0.0, 1.0); let an = atan2(a.y, a.x); c = mix(c, 0.5 + 0.5 * cos(vec3<f32>(0.0, 2.1, 4.2) + an), s * 0.8); }
  if (u.view == 5) {
    let n = textureSampleLevel(tNuc, sLin, w, 0.0);
    c += vec3<f32>(0.55, 0.9, 0.15) * clamp(n.x * 0.8, 0.0, 1.0) + vec3<f32>(0.8, 0.2, 0.9) * clamp((n.y + n.w) * 0.8, 0.0, 1.0) + vec3<f32>(0.15, 0.35, 0.95) * clamp(abs(n.z) * 1.5, 0.0, 1.0);
  }
  return vec4<f32>(c, 1.0);
}

// ---- 입자
struct VO { @builtin(position) pos: vec4<f32>, @location(0) @interpolate(flat) col: vec4<f32> };
@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VO {
  var o: VO; o.pos = vec4<f32>(2.0, 2.0, 0.5, 1.0); o.col = vec4<f32>(0.0);
  let i = i32(ii); let b = i * 8;
  let Q = cur[b + 1]; let mat = ri(Q.x); if (mat == 0) { return o; }
  let P = cur[b]; let R = cur[b + 2];
  let fl = ri(R.y); let kind = ri(MT(mat, 0).x);
  let m6 = MT(mat, 6);
  let sh = (hh(f32(i)) - 0.5) * m6.w * 2.0 / 255.0;
  var col = m6.rgb / 255.0 + sh;
  if (mat == M_MOLTEN) {
    var om = ri(Q.w); if (om <= 0) { om = M_STONE; }
    let g = clamp((Q.y - 600.0) / 1600.0, 0.0, 1.0); col = mix(vec3<f32>(0.55, 0.12, 0.05), vec3<f32>(1.0, 0.75, 0.25), g) + sh;
    if (Q.y < 550.0) { col = MT(om, 6).rgb / 255.0 * 1.1 + 0.06 + sh; }
  }
  if (mat == M_VAPOR) { let om = ri(Q.w); if (om > 0) { col = mix(MT(om, 6).rgb / 255.0, vec3<f32>(1.0), 0.25); } }
  if (mat >= M_SKIN && mat <= M_BRAIN) { col *= 0.5 + 0.5 * clamp(Q.z / max(MT(mat, 0).z, 1.0), 0.0, 1.0); }
  if (R.w > 0.5) { let d = R.w; col = vec3<f32>(fmod(d, 256.0), fmod(floor(d / 256.0), 256.0), floor(d / 65536.0)) / 255.0; }
  if ((fl & F_BROKEN) != 0) { col *= 0.8; }
  var a = 1.0;
  if (kind == 4) { a = select(0.5, clamp(Q.w / 250.0, 0.15, 0.55), mat == M_SMOKE); }
  if (mat == M_FIRE) { col = mix(vec3<f32>(1.0, 0.85, 0.3), vec3<f32>(0.9, 0.25, 0.05), hh(f32(i) + Q.w)); a = 0.9; }
  if ((fl & F_BURN) != 0) { col = mix(col, vec3<f32>(1.0, 0.45 + 0.3 * hh(f32(i) + Q.w), 0.1), 0.6); }
  if (kind <= 3 && Q.y > 480.0 && mat != M_MOLTEN && mat != M_HEATER) { col = mix(col, vec3<f32>(1.0, 0.45, 0.12), clamp((Q.y - 480.0) / 900.0, 0.0, 0.85)); }
  if (kind == 4 && MT(mat, 3).w > 0.5 && mat != M_VAPOR) {
    if (R.z > 0.5) { col = min(m6.rgb / 255.0 * 1.5 + 0.15, vec3<f32>(1.0)); a = 0.95; } else { a = 0.3; }
  } else if (R.z >= 16.5) { col = mix(col, vec3<f32>(0.75, 0.9, 1.0), 0.75); }
  let gm = MT(mat, 8).w; if (gm >= 0.25) { col = mix(col, vec3<f32>(0.55, 1.0, 0.75), 0.25 + 0.15 * sin(u.time * 3.0 + hh(f32(i)) * 6.28)); }
  let nf = textureSampleLevel(tNuc, sLin, P.xy / vec2<f32>(f32(W), f32(H)), 0.0);
  if ((mat == M_WATER || mat == M_BRINE || mat == M_ICE) && nf.x + nf.y + nf.w > 0.6) { col = mix(col, vec3<f32>(0.35, 0.6, 1.0), clamp((nf.x + nf.y + nf.w - 0.6) * 0.5, 0.0, 0.8)); }
  if ((fl & F_PIN) != 0 && kind == 1 && MT(mat, 7).y < 0.5 && MT(mat, 0).z < 1e5) { col *= 0.88; }
  if (u.view == 4) { col = heatCol(Q.y); a = select(1.0, 0.4, kind >= 4); }
  else if (u.view == 2 || u.view == 3 || u.view == 5) { col *= 0.5; }
  var cs = array<vec2<f32>, 6>(vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0));
  let w = P.xy + cs[vi] * u.half;
  o.pos = vec4<f32>(w.x / f32(W) * 2.0 - 1.0, 1.0 - w.y / f32(H) * 2.0, 0.5, 1.0);
  o.col = vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), a);
  return o;
}
@fragment fn fs(i: VO) -> @location(0) vec4<f32> { return i.col; }
