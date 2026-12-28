// 그리기: 배경(기압·흐름·방사선 보기), 입자, 열복사 빛과 불꽃(잔광 버퍼), 합성.
// 보기: 1 평소, 2 기압, 3 온도, 4 충격 강도, 5 흐름, 6 방사선, 9 입자만(불·연기·빛 효과 없이 모든 입자를 제 색 점으로)
struct DU { view: i32, grid: i32, time: f32, half: f32, canvas: vec2<f32>, fire: vec2<f32>, fade: f32, p0: f32, p1: f32, p2: f32 };
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> cur: array<vec4<f32>>;
@group(0) @binding(2) var tAir: texture_2d<f32>;
@group(0) @binding(3) var tNuc: texture_2d<f32>;
@group(0) @binding(4) var sLin: sampler;
@group(0) @binding(5) var<uniform> u: DU;
@group(0) @binding(6) var tFire: texture_2d<f32>;
@group(0) @binding(7) var<storage, read> imp: array<f32>;
// 공기 온도 (airtemp.wgsl): (°C, 열용량)
@group(0) @binding(8) var<storage, read> airTC: array<vec2<f32>>;
@group(0) @binding(9) var tNow: texture_2d<f32>;
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
fn hh(a: f32) -> f32 { return fract(sin(a * 91.345) * 47453.5453); }

// ---- 열복사: 플랑크 법칙으로 빨강(610nm)·초록(550nm)·파랑(465nm) 복사 세기를 구해
// 색은 세 파장의 비, 밝기는 로그 세기로 정한다. 798K(드레이퍼 점) 아래는 안 보인다.
fn logPlanck(lam: f32, tk: f32) -> f32 { let c = 14388.0 / (lam * tk); return -5.0 * log(lam) - (c + log(1.0 - exp(-c))); }
// 얇은 전단 띠(phys.wgsl이 R.w에 음수로 남긴 최근 소성 열): 두께 BAND_D의 띠 온도 = 입자 평균 + 그 몫 × (칸 / BAND_D), 녹는점까지.
// 띠가 차지하는 넓이 몫(BAND_D / 칸)만큼만 빛나므로 방사율에 그 몫을 곱한다 (빛의 양이 에너지와 맞게)
const BAND_D: f32 = 0.0005;
fn bandGlow(mat: i32, T: f32, rw: f32, eps: f32) -> vec3<f32> {
  if (rw > -0.3) { return vec3<f32>(0.0); }
  if (BAND_TAIL) { let Q = btQ(rw); let w = btWof(rw); let melt = MT(mat, 2).x; let tb = min(T + Q * (CELL_M / w - 1.0), select(1500.0, melt, melt > 0.0)); return glowCol(tb, eps * w / CELL_M); }
  let melt = MT(mat, 2).x; let tb = min(T + (-rw) * (CELL_M / BAND_D), select(1500.0, melt, melt > 0.0));
  return glowCol(tb, eps * BAND_D / CELL_M);
}
fn glowCol(tc: f32, eps: f32) -> vec3<f32> {
  let tk = tc + 273.15;
  if (tk < 760.0) { return vec3<f32>(0.0); }
  let lr = logPlanck(0.61, tk); let lg = logPlanck(0.55, tk); let lb = logPlanck(0.465, tk);
  var c = vec3<f32>(1.0, exp(lg - lr), exp(lb - lr));
  c = c / max(c.x, max(c.y, c.z));
  let x = (lr + log(eps) + 27.09) / 16.5; // 0: 막 보이기 시작, 1: 약 1500°C
  let I = pow(clamp(x, 0.0, 1.6), 1.5) * 1.6;
  return c * I;
}
// 달궈지거나 녹은 금속의 불빛 세기 (2026-12-29 사용자: 구멍 둘레가 하얗게 번져 너무 강하다). HOT_HALO: 둘레로 번지는 빛, HOT_BODY: 입자 자체의 빛. 1이면 예전
const HOT_HALO: f32 = 0.15;
const HOT_BODY: f32 = 0.4;
fn hotMetal(mat: i32, ax: f32) -> bool { var m = mat; if (mat == M_MOLTEN) { m = ri(ax); if (m <= 0) { return false; } } return MT(m, 0).x < 3.5 && MT(m, 3).w > 0.5; }   // 녹은 것은 원래 재질로 (용암은 그대로)
fn emissivity(mat: i32) -> f32 {
  let kind = ri(MT(mat, 0).x);
  if (kind >= 4) { return 0.03; }                 // 맑은 기체는 거의 빛나지 않는다
  if (MT(mat, 3).w > 0.5) { return 0.35; }        // 금속(전도체)은 방사율이 낮다
  if (mat == M_COAL || mat == M_EL_C) { return 0.95; }
  return 0.85;
}
fn heatCol(t: f32) -> vec3<f32> {
  // 온도 보기: 차가움(남색) → 실온(초록) → 뜨거움(노랑·빨강) → 아주 뜨거움(흰색)
  let x = clamp((t + 100.0) / 2600.0, 0.0, 1.0);
  var c = mix(vec3<f32>(0.1, 0.05, 0.45), vec3<f32>(0.05, 0.45, 0.95), smoothstep(0.0, 0.03, x));
  c = mix(c, vec3<f32>(0.15, 0.8, 0.35), smoothstep(0.03, 0.06, x));
  c = mix(c, vec3<f32>(0.95, 0.9, 0.2), smoothstep(0.07, 0.2, x));
  c = mix(c, vec3<f32>(0.95, 0.4, 0.08), smoothstep(0.2, 0.45, x));
  c = mix(c, vec3<f32>(0.75, 0.05, 0.1), smoothstep(0.45, 0.7, x));
  return mix(c, vec3<f32>(1.0), smoothstep(0.7, 1.0, x));
}
fn impCol(e: f32) -> vec3<f32> {
  let x = clamp(log(1.0 + e * 40.0) / 5.0, 0.0, 1.0);
  return mix(mix(vec3<f32>(0.08, 0.1, 0.16), vec3<f32>(0.2, 0.5, 1.0), smoothstep(0.0, 0.3, x)), mix(vec3<f32>(1.0, 0.85, 0.2), vec3<f32>(1.0, 1.0, 1.0), smoothstep(0.8, 1.0, x)), smoothstep(0.3, 0.8, x));
}

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
  let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
  return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
// ---- 배경
@fragment
fn fs_bg(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
  let w = fc.xy / u.canvas;
  var c = vec3<f32>(0.027, 0.035, 0.047);
  let cell = w * vec2<f32>(f32(W), f32(H));
  if (u.grid == 1) { let g = abs(fract(cell / 16.0) - 0.5); if (min(g.x, g.y) > 0.485) { c = vec3<f32>(0.06, 0.075, 0.095); } }
  let a = textureSampleLevel(tAir, sLin, w, 0.0);
  if (u.view == 2) { let pr = clamp(a.z / 6.0, -1.0, 1.0); c = mix(c, select(vec3<f32>(0.15, 0.3, 0.85), vec3<f32>(0.8, 0.2, 0.12), pr > 0.0), pow(abs(pr), 0.7)); }
  if (u.view == 3) {
    // 온도 보기: 공기 온도를 바탕에 옅게 (주변 온도는 거의 안 보이고, 차이가 클수록 진하게)
    let ac = clamp(vec2<i32>(cell / 4.0), vec2<i32>(0), vec2<i32>(W / 4 - 1, H / 4 - 1));
    let ta = airTC[ac.y * (W / 4) + ac.x].x;
    c = mix(c, heatCol(ta), clamp(abs(ta - AMB) / 60.0, 0.0, 1.0) * 0.55);
  }
  if (u.view == 5) { let s = clamp(length(a.xy) * 6.0, 0.0, 1.0); let an = atan2(a.y, a.x); c = mix(c, 0.5 + 0.5 * cos(vec3<f32>(0.0, 2.1, 4.2) + an), s * 0.8); }
  if (u.view == 6) {
    let n = textureSampleLevel(tNuc, sLin, w, 0.0);
    c += vec3<f32>(0.55, 0.9, 0.15) * clamp(n.x * 0.8, 0.0, 1.0) + vec3<f32>(0.8, 0.2, 0.9) * clamp((n.y + n.w) * 0.8, 0.0, 1.0) + vec3<f32>(0.15, 0.35, 0.95) * clamp(abs(n.z) * 1.5, 0.0, 1.0);
  }
  return vec4<f32>(c, 1.0);
}

// ---- 입자 (바탕색)
struct VO { @builtin(position) pos: vec4<f32>, @location(0) @interpolate(flat) col: vec4<f32>, @location(1) d: vec2<f32> };
fn corner(vi: u32) -> vec2<f32> {
  var cs = array<vec2<f32>, 6>(vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0));
  return cs[vi];
}
fn clip(w: vec2<f32>) -> vec4<f32> { return vec4<f32>(w.x / f32(W) * 2.0 - 1.0, 1.0 - w.y / f32(H) * 2.0, 0.5, 1.0); }

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VO {
  var o: VO; o.pos = vec4<f32>(2.0, 2.0, 0.5, 1.0); o.col = vec4<f32>(0.0); o.d = vec2<f32>(0.0);
  let i = i32(ii); let b = i * 8;
  let Q = cur[b + 1]; let mat = ri(Q.x); if (mat == 0) { return o; }
  let P = cur[b]; let R = cur[b + 2];
  let fl = ri(R.y); let kind = ri(MT(mat, 0).x);
  let m6 = MT(mat, 6);
  let sh = (hh(f32(i)) - 0.5) * m6.w * 2.0 / 255.0;
  var col = m6.rgb / 255.0 + sh;
  var a = 1.0;
  if (mat == M_MOLTEN) { var om = ri(Q.w); if (om <= 0) { om = M_STONE; } col = MT(om, 6).rgb / 255.0 * 0.55 + sh; }
  if (mat == M_FROZEN) { let om = ri(Q.w); if (om > 0) { col = mix(MT(om, 6).rgb / 255.0, vec3<f32>(0.8, 0.9, 1.0), 0.35) + sh * 0.5; } }
  if (mat == M_VAPOR) { let om = ri(Q.w); if (om > 0) { col = mix(MT(om, 6).rgb / 255.0, vec3<f32>(1.0), 0.25); } }
  // 다친 인체 조직 (2026-12-05 사용자 기준): 뇌만 다칠수록 피 색으로 물든다. 다른 조직은 부서져도 제 색에 가깝게 남는다.
  // 말랑한 조직은 찢어진 자리에 피가 살짝(최대 20%) 비치고, 뼈·연골·치아·눈·머리카락 같은 단단한 조직은 아주 조금(최대 8%)만 어두워진다
  // (예전엔 뼈가 다치면 밝기가 절반, 떨어진 조각은 다시 0.8배가 돼 회색으로 보였다)
  let bioS = isBio(mat) && kind == 1;
  if (bioS) {
    let hpf = clamp(Q.z / max(MT(mat, 0).z, 1.0), 0.0, 1.0);
    var wnd = 1.0 - hpf; if ((fl & F_BROKEN) != 0) { wnd = max(wnd, 0.85); }
    let blood = MT(M_BLOOD, 6).rgb / 255.0 + sh * 0.5;
    if (mat == M_BRAIN) { col = mix(col, blood, clamp(wnd * 1.2, 0.0, 1.0)); }
    else if (mat == M_BONE || mat == M_CART || mat == M_TENDON || mat == M_ENAMEL || mat == M_DENTIN || mat == M_SCLERA || mat == M_CORNEA || mat == M_LENS || mat == M_NERVE || mat == M_HAIR) { col *= 1.0 - 0.08 * wnd; }
    else { col = mix(col, blood, 0.2 * wnd); }
    // 불에 마르고 그을린 조직 (BIO_BURN: aux = 마르며 받은 잠열). 부서진 색(위)과 달리 갈색에서 검게 탄다. 뼈·치아도 겉이 그을린다
    let dj = bioDryJ(mat, MT(mat, 0).y);
    if (dj > 0.0 && Q.w > 0.0 && (fl & F_BURN) == 0) { let ch = clamp(Q.w / dj, 0.0, 1.0); col = mix(col, mix(vec3<f32>(0.45, 0.27, 0.14), vec3<f32>(0.13, 0.08, 0.05), ch), 0.85 * ch); }
  }
  if (R.w > 0.5) { let d = R.w; col = vec3<f32>(fmod(d, 256.0), fmod(floor(d / 256.0), 256.0), floor(d / 65536.0)) / 255.0; }
  if ((fl & F_BROKEN) != 0 && !bioS) { col *= 0.8; }
  if (kind == 4) { a = select(0.45, clamp(Q.w / 250.0, 0.15, 0.55), mat == M_SMOKE); }
  if ((fl & F_BURN) != 0) { col = mix(col, vec3<f32>(0.25, 0.12, 0.05), 0.5); } // 타는 면은 그을린다
  if (mat == M_FIRE || mat == M_PHOTON || mat == M_PLASMA || (mat == M_SMOKE && u.view == 1)) { a = 0.0; } // 빛과 플라스마는 fxdraw.wgsl이 그린다
  if (kind == 4 && MT(mat, 3).w > 0.5 && mat != M_VAPOR) {
    if (R.z > 0.5) { col = min(m6.rgb / 255.0 * 1.5 + 0.15, vec3<f32>(1.0)); a = 0.95; } else { a = 0.3; }
  } else if (R.z >= 16.5) { col = mix(col, vec3<f32>(0.75, 0.9, 1.0), 0.75); }
  let gm = MT(mat, 8).w; if (gm >= 0.25) { col = mix(col, vec3<f32>(0.55, 1.0, 0.75), 0.25 + 0.15 * sin(u.time * 3.0 + hh(f32(i)) * 6.28)); }
  let nf = textureSampleLevel(tNuc, sLin, P.xy / vec2<f32>(f32(W), f32(H)), 0.0);
  if ((mat == M_WATER || mat == M_BRINE || mat == M_ICE) && nf.x + nf.y + nf.w > 0.6) { col = mix(col, vec3<f32>(0.35, 0.6, 1.0), clamp((nf.x + nf.y + nf.w - 0.6) * 0.5, 0.0, 0.8)); }
  if ((fl & F_PIN) != 0 && kind == 1 && MT(mat, 7).y < 0.5 && MT(mat, 0).z < 1e5) { col *= 0.88; }
  // 열복사: 바탕색 위에 빛을 더한다 (뜨거운 물체는 제 색보다 빛이 앞선다)
  if (u.view == 1 && mat != M_FIRE) {
    let e = vec3<f32>(1.0) - exp(-max(glowCol(Q.y, emissivity(mat)), bandGlow(mat, Q.y, R.w, emissivity(mat))) * 2.0 * select(1.0, HOT_BODY, hotMetal(mat, Q.w))); let em = max(e.x, max(e.y, e.z));
    col = col * (1.0 - clamp(em * 1.5, 0.0, 1.0)) + e; if (kind >= 4) { a = max(a, min(em, 0.8)); }
  }
  if (u.view == 9) {
    // 입자만 보기: 열복사 빛·불꽃 번짐·연기 구름 없이 입자 하나하나를 점으로. 고체·액체는 불투명,
    // 기체(불꽃·연기·증기·플라스마 포함)는 옅은 점이라 폭발 속에서도 파편이 가려지지 않는다. 빛 입자(광자)는 물질이 아니라 안 그린다
    a = select(1.0, 0.3, kind >= 4);
    if (mat == M_PHOTON) { a = 0.0; }
  }
  // 온도 보기: 물질 온도 색만. 불꽃(FIRE)과 빛 입자는 불길처럼 보여 그리지 않는다 (불의 열은 바탕 공기 온도에 보인다, 2026-12-13 사용자)
  if (u.view == 3) { col = heatCol(Q.y); a = select(1.0, 0.45, kind >= 4); if (mat == M_FIRE || mat == M_PHOTON) { a = 0.0; } }
  else if (u.view == 4) { col = impCol(imp[i]); a = select(1.0, 0.3, kind >= 4); }
  else if (u.view == 2 || u.view == 5 || u.view == 6) { col *= 0.5; }
  let w = P.xy + corner(vi) * u.half;
  o.pos = clip(w);
  o.col = vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), a);
  return o;
}
@fragment fn fs(i: VO) -> @location(0) vec4<f32> { return i.col; }

// ---- 빛 번짐과 불꽃: 잔광 버퍼에 부드러운 빛 점을 더한다
// 잔광 버퍼(식으며 남음)에는 불꽃·연기·포구 가스·타는 입자만, 달궈진 고체·액체의 열빛은 그 프레임 버퍼(tNow, 매번 지움)에.
// 예전엔 열빛도 잔광 버퍼에 쌓여 빠르게 나는 달궈진 탄 머리가 화살 모양 빛 자국을 줄줄이 남겼다(실제 달궈진 쇠는 지나간 자리에 빛이 안 남는다). GLOW_TRAIL=1이면 예전
@vertex fn vs_glow(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VO { return glowV(vi, ii, 0); }
@vertex fn vs_glow_keep(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VO { return glowV(vi, ii, 1); }
@vertex fn vs_glow_now(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VO { return glowV(vi, ii, 2); }
fn glowV(vi: u32, ii: u32, mode: i32) -> VO {
  var o: VO; o.pos = vec4<f32>(2.0, 2.0, 0.5, 1.0); o.col = vec4<f32>(0.0); o.d = vec2<f32>(0.0);
  if (u.view != 1) { return o; }
  let i = i32(ii); let b = i * 8;
  let Q = cur[b + 1]; let mat = ri(Q.x); if (mat == 0) { return o; }
  if (mat == M_PHOTON || mat == M_PLASMA) { return o; }
  let P = cur[b]; let R = cur[b + 2]; let fl = ri(R.y);
  var g = vec3<f32>(0.0); var rad = 1.6; var keep = true;
  let fl_ = hh(f32(i) * 1.7 + floor(u.time * 20.0));
  if (mat == M_FIRE) {
    // 불꽃: 그을음 알갱이의 흑체 빛(방사율 약 0.5) + 뜨거운 바닥의 파란 화학 발광
    g = glowCol(Q.y + 120.0 * fl_, 0.5) * (0.85 + 0.3 * fl_) * 0.22;
    if (Q.y > 1300.0) { g += vec3<f32>(0.03, 0.06, 0.25) * clamp((Q.y - 1300.0) / 1500.0, 0.0, 1.0); }
    rad = 2.2; // 불꽃 입자 하나는 작은 빛 덩어리. 여럿이 겹쳐야 불길이 된다 (예전 4.2는 입자 하나가 너무 크게 보였다)
  } else if (mat == M_SMOKE && (fl & F_PSMOKE) != 0 && Q.y > 500.0) {
    // 포구 화염의 남은 빛: 갓 연기가 된 뜨거운 화약 가스 구름 (fx.wgsl이 약 20 ms로 식힘)
    let hk = clamp((Q.y - 500.0) / 800.0, 0.0, 1.5);
    g = max(glowCol(Q.y + 150.0 * fl_, 0.5) * 0.35, vec3<f32>(1.0, 0.55, 0.2) * 0.7 * hk) * (0.85 + 0.3 * fl_); rad = 8.0;
  } else if (mat == M_PGAS) {
    // 포구 화염: 포신을 빠져나와 몇 bar로 풀린 뜨거운 화약 가스(그을음·칼륨염 알갱이)의 빛. 포신 속 고압 가스는 벽에 가려 안 보이니 압력이 높으면 빛을 줄인다
    // 고폭약 생성 가스(aux > 1000)는 열린 곳에서 터지니 압력과 상관없이 밝게 (폭발 섬광)
    let he = Q.w > 1000.5;
    let pb = cur[b + 5].w; let op = select(1.0 - smoothstep(4.0, 40.0, pb), 1.6, he);
    g = glowCol(Q.y + 150.0 * fl_, 0.5) * (0.85 + 0.3 * fl_) * 0.3 * op; rad = select(3.0, 5.0, he);
  } else if ((fl & F_BURN) != 0) {
    g = glowCol(max(Q.y, 900.0) + 200.0 * fl_, 0.6) * 0.25; rad = 2.0;
  } else {
    keep = false;
    g = max(glowCol(Q.y, emissivity(mat)), bandGlow(mat, Q.y, R.w, emissivity(mat))) * 0.06; rad = 1.6;
    // 달궈진 고체 한 칸(1 cm)은 화면에서 점 하나라 안 보였다: 실제 눈·카메라는 밝은 점 둘레가 번져 보이니 고체는 빛 번짐을 넓고 세게 (액체·기체는 예전대로, 용암이 하얗게 뜨지 않게)
    if (ri(MT(mat, 0).x) <= 2) { g *= 2.5; rad = 2.6; }
    if (R.z >= 16.5 && MT(mat, 0).x < 3.5) { g += vec3<f32>(0.04, 0.06, 0.1); rad = 1.6; } // 불꽃 튀는 전류
  }
  if (mat != M_FIRE && mat != M_SMOKE && mat != M_PGAS && hotMetal(mat, Q.w)) { g *= HOT_HALO; }
  if (dot(g, g) < 1e-5) { return o; }
  if ((mode == 1 && !keep) || (mode == 2 && keep)) { return o; }
  if (mode == 2) { g *= 1.0 / (1.0 - 0.86); }   // 잔광 버퍼에서는 멈춘 빛이 프레임마다 쌓여 1/(1−0.86)배가 됐다: 멈춘 달궈진 쇠 밝기는 예전과 같게
  let c = corner(vi);
  o.pos = clip(P.xy + c * rad);
  o.col = vec4<f32>(g, 1.0); o.d = c;
  return o;
}
@fragment fn fs_glow(i: VO) -> @location(0) vec4<f32> { let r2 = dot(i.d, i.d); let f = exp(-r2 * 3.2); return vec4<f32>(i.col.rgb * f, 0.0); }

// 잔광: 이전 버퍼를 살짝 위로 밀고 퍼뜨리며 식힌다 (뜨거운 공기가 올라가는 느낌)
@fragment
fn fs_fade(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
  let px = 1.0 / u.fire; let uv = fc.xy * px + vec2<f32>(0.0, px.y * 0.9);
  var s = textureSampleLevel(tFire, sLin, uv, 0.0) * 0.4;
  s += textureSampleLevel(tFire, sLin, uv + vec2<f32>(px.x, 0.0), 0.0) * 0.15;
  s += textureSampleLevel(tFire, sLin, uv - vec2<f32>(px.x, 0.0), 0.0) * 0.15;
  s += textureSampleLevel(tFire, sLin, uv + vec2<f32>(0.0, px.y), 0.0) * 0.15;
  s += textureSampleLevel(tFire, sLin, uv - vec2<f32>(0.0, px.y), 0.0) * 0.15;
  return vec4<f32>(s.rgb * u.fade, 0.0);
}
// 합성: 잔광 버퍼를 화면에 더한다 (너무 밝으면 부드럽게 눌러 흰색으로)
@fragment
fn fs_comp(@builtin(position) fc: vec4<f32>) -> @location(0) vec4<f32> {
  let f = textureSampleLevel(tFire, sLin, fc.xy / u.canvas, 0.0).rgb + textureSampleLevel(tNow, sLin, fc.xy / u.canvas, 0.0).rgb;
  let m = vec3<f32>(1.0) - exp(-f * 1.3);
  return vec4<f32>(m, 1.0);
}
