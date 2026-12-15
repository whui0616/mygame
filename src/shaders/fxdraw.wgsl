// 불·빛 그리기: 빛 입자 줄기, 플라스마 빛, 번개, 섬광, 빛 번짐(블룸), 잔상, 산소 보기.
struct PU {
  canvas: vec2<f32>, streak: f32, flash: f32,
  nseg: u32, aw: i32, ah: i32, bloomK: f32,
  decay: f32, time: f32, q: vec2<f32>,
};
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> st: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> segs: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> o2: array<f32>;
@group(0) @binding(4) var sLin: sampler;
@group(0) @binding(5) var<uniform> u: PU;
@group(0) @binding(6) var tA: texture_2d<f32>;
@group(0) @binding(7) var tB: texture_2d<f32>;
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
fn clipW(w: vec2<f32>) -> vec4<f32> { return vec4<f32>(w.x / f32(W) * 2.0 - 1.0, 1.0 - w.y / f32(H) * 2.0, 0.5, 1.0); }

// 파장(nm) → 화면 색 (가시광선 380~700nm)
fn wl2rgb(l: f32) -> vec3<f32> {
  var c = vec3<f32>(0.0);
  if (l < 440.0) { c = vec3<f32>((440.0 - l) / 60.0, 0.0, 1.0); }
  else if (l < 490.0) { c = vec3<f32>(0.0, (l - 440.0) / 50.0, 1.0); }
  else if (l < 510.0) { c = vec3<f32>(0.0, 1.0, (510.0 - l) / 20.0); }
  else if (l < 580.0) { c = vec3<f32>((l - 510.0) / 70.0, 1.0, 0.0); }
  else if (l < 645.0) { c = vec3<f32>(1.0, (645.0 - l) / 65.0, 0.0); }
  else { c = vec3<f32>(1.0, 0.0, 0.0); }
  var f = 1.0;
  if (l < 420.0) { f = 0.3 + 0.7 * (l - 380.0) / 40.0; } else if (l > 680.0) { f = 0.3 + 0.7 * (700.0 - l) / 20.0; }
  return clamp(c * f, vec3<f32>(0.0), vec3<f32>(1.0));
}

struct VO { @builtin(position) pos: vec4<f32>, @location(0) loc: vec2<f32>, @location(1) @interpolate(flat) col: vec4<f32>, @location(2) @interpolate(flat) len: vec2<f32> };
fn none() -> VO { var o: VO; o.pos = vec4<f32>(2.0, 2.0, 0.5, 1.0); o.loc = vec2<f32>(0.0); o.col = vec4<f32>(0.0); o.len = vec2<f32>(0.0); return o; }
// a→b 선분을 감싸는 사각형 (폭 w). loc = (선분 방향 거리, 옆 거리)
fn capsule(vi: u32, a: vec2<f32>, b: vec2<f32>, w: f32) -> VO {
  var cs = array<vec2<f32>, 6>(vec2<f32>(0.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0));
  let c = cs[vi];
  var d = b - a; let L = length(d); if (L > 1e-4) { d /= L; } else { d = vec2<f32>(1.0, 0.0); }
  let nrm = vec2<f32>(-d.y, d.x);
  let al = -w + c.x * (L + 2.0 * w);
  var o = none();
  o.pos = clipW(a + d * al + nrm * c.y * w);
  o.loc = vec2<f32>(al, c.y * w); o.len = vec2<f32>(L, w);
  return o;
}
fn capF(i: VO) -> f32 {
  let x = i.loc.x - clamp(i.loc.x, 0.0, i.len.x); let d2 = x * x + i.loc.y * i.loc.y;
  let s = i.len.y * 0.4; return exp(-d2 / (s * s));
}

// ---- 빛 입자 줄기와 플라스마 빛
@vertex
fn vs_part(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VO {
  let b = i32(ii) * 8;
  let Q = st[b + 1]; let mat = ri(Q.x);
  if (mat == M_PHOTON) {
    // 한 프레임 동안 지나온 길: 꺾인 점(S.xy)부터 지금까지, 그리고 꺾이기 전 방향(S.zw)으로 남은 길이만큼
    let P = st[b]; let S = st[b + 7];
    var d = P.zw; let dl = length(d); if (dl < 1e-6) { return none(); } d /= dl;
    let L = u.streak; let dS = distance(S.xy, P.xy);
    let col = vec4<f32>(wl2rgb(Q.y) * 0.55, 1.0);
    if (vi < 6u) {
      var a = P.xy - d * L; if (dS < L) { a = S.xy; }
      var o = capsule(vi, a, P.xy, 1.3); o.col = col; return o;
    }
    if (dS >= L || dot(S.zw, S.zw) < 0.5) { return none(); }
    var o = capsule(vi - 6u, S.xy - normalize(S.zw) * (L - dS), S.xy, 1.3); o.col = col; return o;
  }
  if (mat == M_PLASMA) {
    let P = st[b];
    let k = clamp((Q.y - 2500.0) / 6000.0, 0.0, 1.2);
    // 금속 플라스마(aux = 원래 고체·액체 재질: 성형 작약 구리 분류, 관통 때 증발한 강철)는 전기 방전이 아니라 달궈진 금속 증기다:
    // 보라·파랑 번개 색과 속도×6 긴 줄 대신 흑체 색(주황 → 흰 노랑)의 짧은 줄(3칸까지). 예전엔 빠른 금속 플라스마가 보라 줄로 그려져 터질 때 전기가 튀는 것처럼 보였다
    let om = ri(Q.w);
    if (om > 0 && om < NM && om != M_PLASMA && om != M_VAPOR && ri(MT(om, 0).x) <= 3) {
      var tv = P.zw * 6.0; let tl = length(tv); if (tl > 3.0) { tv *= 3.0 / tl; }
      var o = capsule(vi, P.xy - tv, P.xy, 2.2);
      let w = clamp((Q.y - 2500.0) / 5000.0, 0.0, 1.0);
      o.col = vec4<f32>(mix(vec3<f32>(1.0, 0.55, 0.22), vec3<f32>(1.0, 0.93, 0.80), w) * max(k, 0.15) * 0.45, 1.0);
      return o;
    }
    // 전류가 흐르지 않는 플라스마(폭약·불꽃·뜨거운 기체가 5000°C를 넘은 것)도 번개 색이 아니라 달궈진 기체 빛(흰 노랑 짧은 줄)으로.
    // 보라 번개 줄은 번개·전기 도구로 전류가 흐르는(R.z > 0.5) 플라스마만. PLASMA_OLD=1이면 예전처럼 모두 보라 줄
    if (st[b + 2].z <= 0.5 && ri(MT(0, 0).x) > -99) {
      var tv = P.zw * 6.0; let tl = length(tv); if (tl > 3.0) { tv *= 3.0 / tl; }
      var o = capsule(vi, P.xy - tv, P.xy, 2.2);
      let w = clamp((Q.y - 2500.0) / 5000.0, 0.0, 1.0);
      o.col = vec4<f32>(mix(vec3<f32>(1.0, 0.6, 0.28), vec3<f32>(1.0, 0.95, 0.85), w) * max(k, 0.15) * 0.4, 1.0);
      return o;
    }
    var o = capsule(vi, P.xy - P.zw * 6.0, P.xy, 2.6);
    o.col = vec4<f32>(mix(vec3<f32>(0.45, 0.35, 1.0), vec3<f32>(1.0, 0.95, 1.0), k * 0.7) * k * 0.45, 1.0);
    return o;
  }
  return none();
}
// ---- 연기: 부드러운 회색 덩어리 (알파 섞기). 진할수록(수명이 많이 남을수록) 짙다
@vertex
fn vs_smoke(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VO {
  let b = i32(ii) * 8;
  let Q = st[b + 1]; if (ri(Q.x) != M_SMOKE) { return none(); }
  let P = st[b];
  let R = st[b + 2];
  if ((i32(R.y) & 262144) != 0) {
    // 흑색화약 연기(F_PSMOKE): 칼륨염 찌꺼기 알갱이라 희고 짙다. 남은 수명이 줄수록 넓게 퍼지며 옅어진다
    // Q.w = 남은 수명(초, 처음 8~12 s). 처음 몇 초 동안 4칸에서 20칸으로 부풀고, 마지막 3초에 사라진다
    let grow = clamp((11.0 - Q.w) / 5.0, 0.0, 1.0);
    // 한 입자(화약 1 g 찌꺼기)를 덩어리 하나로 그리면 구름이 공처럼 뭉쳐 보였다: 넓은 사각형 하나 안에서 fs_smoke가 작은 뭉게 5개를 그린다 (입자·정점 수는 그대로)
    let r = 4.0 + 16.0 * sqrt(grow);
    var p = capsule(vi, P.xy, P.xy, r * 1.9);
    p.len.x = -1.0 - fract(f32(ii) * 0.6180339);   // 음수 = 화약 연기 표시 + 뭉게 배치 씨앗
    p.col = vec4<f32>(vec3<f32>(0.70, 0.70, 0.68) + 0.08 * h2(P.xy), 0.30 / (1.0 + 2.0 * grow) * clamp(Q.w / 3.0, 0.0, 1.0));
    return p;
  }
  var o = capsule(vi, P.xy, P.xy + P.zw * 4.0, 3.2);
  let a = clamp(Q.w / (60.0 * 48.0), 0.0, 1.0);
  o.col = vec4<f32>(vec3<f32>(0.22, 0.22, 0.24) + 0.08 * h2(P.xy), 0.10 * a + 0.02);
  return o;
}
fn h2(p: vec2<f32>) -> f32 { return fract(sin(dot(floor(p), vec2<f32>(12.9898, 78.233))) * 43758.5453); }
@fragment fn fs_smoke(i: VO) -> @location(0) vec4<f32> {
  var f = 0.0;
  if (i.len.x < 0.0) {
    let sd = -1.0 - i.len.x; let r = i.len.y / 1.9;
    for (var k = 0; k < 5; k++) {
      let fk = f32(k);
      let h = vec3<f32>(fract(sin(sd * 91.7 + fk * 12.9898) * 43758.55), fract(sin(sd * 47.3 + fk * 78.233) * 24634.63), fract(sin(sd * 13.1 + fk * 37.719) * 15731.74));
      let c = (h.xy - 0.5) * 1.3 * r; let sg = r * (0.30 + 0.25 * h.z); let d = i.loc - c;
      f += exp(-dot(d, d) / (sg * sg)) * (0.55 + 0.45 * h.z);
    }
    f = min(f, 1.0);
  } else { f = capF(i); }
  return vec4<f32>(i.col.rgb * i.col.a * f, i.col.a * f);
}
@fragment fn fs_part(i: VO) -> @location(0) vec4<f32> { return vec4<f32>(i.col.rgb * capF(i), 0.0); }

// ---- 번개 줄기: segs[2k] = 선분, segs[2k+1] = (세기, 폭, 0, 0)
@vertex
fn vs_seg(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VO {
  let s = segs[ii * 2u]; let p = segs[ii * 2u + 1u];
  var o = capsule(vi, s.xy, s.zw, p.y * 3.0);
  o.col = vec4<f32>(p.x, p.z, p.w, 1.0);
  return o;
}
@fragment fn fs_seg(i: VO) -> @location(0) vec4<f32> {
  let x = i.loc.x - clamp(i.loc.x, 0.0, i.len.x); let d = sqrt(x * x + i.loc.y * i.loc.y);
  let w = i.len.y / 3.0;
  let core = exp(-(d * d) / (w * w * 0.25)); let halo = exp(-(d * d) / (w * w * 4.0));
  // 금속 가루 연소 섬광(segs[2k+1].z = 1, FLASH_BURN): 타는 철·텅스텐 가루(약 2500~3000 K)의 흰 노란 빛, 둘레는 주황
  // 잔 파편(segs[2k+1].z = 2, FINE_SPARK): 달궈진 mm 쇠 조각 줄. 색은 온도(col.z °C)로 어두운 빨강 → 주황 → 흰 노랑
  if (i.col.y > 1.5) { let tt = clamp((i.col.z - 500.0) / 1800.0, 0.0, 1.0);
    let c = mix(vec3<f32>(0.9, 0.18, 0.03), mix(vec3<f32>(1.0, 0.55, 0.12), vec3<f32>(1.0, 0.92, 0.7), clamp(tt * 2.0 - 1.0, 0.0, 1.0)), clamp(tt * 2.0, 0.0, 1.0));
    return vec4<f32>((c * core + c * halo * 0.25) * i.col.x, 0.0); }
  if (i.col.y > 0.5) { return vec4<f32>((vec3<f32>(1.0, 0.93, 0.78) * core + vec3<f32>(1.0, 0.55, 0.18) * halo * 0.7) * i.col.x, 0.0); }
  return vec4<f32>((vec3<f32>(1.0, 0.97, 1.0) * core + vec3<f32>(0.35, 0.3, 0.9) * halo * 0.6) * i.col.x, 0.0);
}

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
  let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
  return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
@fragment fn fs_flash(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> { return vec4<f32>(vec3<f32>(0.55, 0.55, 0.75) * u.flash * 0.4, 0.0); }

// ---- 빛 번짐: 밝은 부분만 뽑아(1/4 크기) 가우스 흐림을 두 번 하고 더한다
@fragment fn fs_bright(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
  let c = textureSampleLevel(tA, sLin, fc.xy / u.q, 0.0).rgb;
  let l = max(c.r, max(c.g, c.b));
  return vec4<f32>(c * smoothstep(0.86, 1.0, l), 1.0);
}
fn blur(fc: vec2<f32>, dir: vec2<f32>) -> vec4<f32> {
  let px = dir / u.q;
  var s = textureSampleLevel(tA, sLin, fc / u.q, 0.0).rgb * 0.227;
  let w = array<f32, 4>(0.194, 0.122, 0.054, 0.016);
  for (var k = 1; k < 5; k++) {
    let o = px * f32(k) * 1.5;
    s += (textureSampleLevel(tA, sLin, fc / u.q + o, 0.0).rgb + textureSampleLevel(tA, sLin, fc / u.q - o, 0.0).rgb) * w[k - 1];
  }
  return vec4<f32>(s, 1.0);
}
@fragment fn fs_blurh(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> { return blur(fc.xy, vec2<f32>(1.0, 0.0)); }
@fragment fn fs_blurv(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> { return blur(fc.xy, vec2<f32>(0.0, 1.0)); }
@fragment fn fs_bloom(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
  return vec4<f32>(textureSampleLevel(tA, sLin, fc.xy / u.canvas, 0.0).rgb * u.bloomK, 0.0);
}

// ---- 잔상: 지난 화면을 천천히 지우며 지금 화면과 겹친다
@fragment fn fs_trail(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
  let uv = fc.xy / u.canvas;
  let c = textureSampleLevel(tA, sLin, uv, 0.0).rgb; let p = textureSampleLevel(tB, sLin, uv, 0.0).rgb;
  return vec4<f32>(max(c, p * u.decay), 1.0);
}
@fragment fn fs_copy(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
  return vec4<f32>(textureSampleLevel(tA, sLin, fc.xy / u.canvas, 0.0).rgb, 1.0);
}

// ---- 산소 보기: 파랑 = 보통 공기(21%), 빨강 = 산소가 바닥남
@fragment fn fs_o2(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
  let w = fc.xy / u.canvas * vec2<f32>(f32(u.aw), f32(u.ah));
  let c = clamp(vec2<i32>(floor(w)), vec2<i32>(0), vec2<i32>(u.aw - 1, u.ah - 1));
  let o = clamp(o2[c.y * u.aw + c.x], 0.0, 1.0);
  let col = mix(vec3<f32>(0.95, 0.15, 0.1), vec3<f32>(0.1, 0.4, 0.95), o);
  return vec4<f32>(col, 0.65 + 0.25 * (1.0 - o));
}
