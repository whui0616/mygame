// 연성 금속 조각 강체 사이 소성 용접 관절 (joint.rs). 판을 작은 강체 조각(덩어리)으로 나누면 조각끼리는 이음매 결합으로만 이어진다.
// 결합 그물의 위치 맞춤(bondfix)은 반복 몇 번으로는 긴 판의 굽힘을 못 버텨 판이 제 무게에도 늘어졌고, 결합마다 따로 푼 관절은 수렴이 느려 고무처럼 휘었다.
// 여기서는 두 조각 사이 이음매 결합들을 한 용접 관절로 묶는다: 두 강체의 상대 운동(이동 2 + 회전 1)을 한 번에 0으로 맞추는 충격량을 3×3 식으로 푼다.
// 관절이 한 세부 단계에 낼 수 있는 힘은 이음매 결합들의 항복 힘 합, 모멘트는 각 결합 항복 힘 × 팔 길이의 합(소성 모멘트)까지:
// 넘으면 관절이 항복해 그 이음매 결합들의 쉼 길이가 지금 길이로 바뀐다 (휜 채로 남음). 관절이 지운 운동 에너지는 이음매 입자들의 열로.
// 조각 쌍은 조각 격자 방향과 홀짝으로 8가지 색을 칠해, 같은 색끼리는 같은 조각을 안 건드리니 색 순서대로 풀면(가우스-자이델) 몇 번 만에 수렴한다.
struct JU { count: u32, ngroups: u32, iter: u32, flags: u32, dt: f32, sub: f32, omega: f32, beta: f32, ycap: f32, heat: f32, csz: f32, p1: f32 };
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> st: array<vec4<f32>>;
@group(0) @binding(2) var tGS0: texture_2d<f32>;
@group(0) @binding(3) var tGS1: texture_2d<f32>;
@group(0) @binding(4) var tGS2: texture_2d<f32>;
@group(0) @binding(5) var tGS4: texture_2d<f32>;
@group(0) @binding(6) var<storage, read_write> jacc: array<atomic<i32>>;   // 덩어리마다 4칸: 충격량 x, y, 회전 (고정 소수점)
@group(0) @binding(7) var<storage, read_write> jd: array<vec4<f32>>;      // 덩어리마다: 이번 세부 단계 관절이 바꾼 속도 x, y, 각속도
@group(0) @binding(8) var<storage, read_write> ptab: array<atomic<u32>>;  // 조각 쌍 해시 칸마다 PW칸 (아래)
@group(0) @binding(9) var<storage, read_write> pst: array<vec4<f32>>;     // 조각 쌍마다 4칸 (pinit)
@group(0) @binding(10) var<uniform> u: JU;
@group(0) @binding(11) var<storage, read_write> jcnt: array<atomic<u32>>;  // 덩어리 × 색: 그 색 쌍 수 (색이 겹치면 나눠 풀게)
override COLOR: u32 = 0u;
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
fn ductM(m: i32) -> bool { return MT(m, 1).x > 0.0 && MT(m, 5).w >= 0.69; }
const JS_LIN: f32 = 1000.0;
const JS_ANG: f32 = 100.0;
const J_YGPA: f32 = 1.0;   // phys.wgsl DUCT_YGPA와 같은 값
// 조각 쌍 해시 표
const PSLOTS: u32 = 8192u;
const PW: u32 = 16u;
// ptab 칸: 0 열쇠(작은 덩어리·65536 + 큰 덩어리 + 1), 1 결합 수, 2·3 결합 가운데점 합 x·y, 4 힘 한계 합, 5~10 A 행렬(대칭), 11~13 길이 오차 c, 14 모멘트 한계 합
const FX_MID: f32 = 1e4;
const FX_CAP: f32 = 1e3;
const FX_A: f32 = 1e4;
const FX_C: f32 = 1e5;
const FX_M: f32 = 1e2;

struct Body { ok: bool, M: f32, I: f32, V: vec2<f32>, w: f32, c: vec2<f32>, r0: vec2<f32>, gi: i32 };
fn texAt(g: i32) -> vec2<i32> { return vec2<i32>(g % GSW, g / GSW); }
// 덩어리 상태: shape.wgsl과 같은 식 (gsum 합) + 이번 단계 관절이 바꾼 몫
fn bodyG(g: i32) -> Body {
  var b: Body; b.ok = false; b.gi = g; let t = texAt(g);
  let s0 = textureLoad(tGS0, t, 0); let s1 = textureLoad(tGS1, t, 0); let s2b = textureLoad(tGS2, t, 0); let s4 = textureLoad(tGS4, t, 0);
  let M = s0.x; if (M <= 0.0 || s4.y <= 1e-4) { return b; }
  let nC = max(s2b.w, 1.0);
  b.M = M; b.I = s4.y; b.r0 = s1.xy / M; b.c = b.r0 + s0.yz / M;
  b.V = (vec2<f32>(s1.w, s2b.x) + s2b.yz / nC) / M;
  b.w = (s4.x + s4.z / nC) / s4.y;
  let d = jd[g]; b.V += d.xy; b.w += d.z;
  // 고정 입자(닻)가 있는 조각은 관절에서 움직이지 않는 몸으로 본다 (닻은 phys가 따로 힘 한계로 푼다).
  // 닻 무게 400으로 센 덩어리 속도·각속도는 풀린 입자들 흔들림이 섞여 관절이 헛미끄러짐을 세고 열을 지어냈다
  if (s1.z > 0.5) { b.M = 1e12; b.I = 1e12; b.V = vec2<f32>(0.0); b.w = 0.0; }
  b.ok = true; return b;
}
fn perp(r: vec2<f32>) -> vec2<f32> { return vec2<f32>(-r.y, r.x); }
fn cross2(a: vec2<f32>, b: vec2<f32>) -> f32 { return a.x * b.y - a.y * b.x; }
fn fx(v: f32, s: f32) -> u32 { return bitcast<u32>(i32(round(v * s))); }
fn ufx(k: u32, s: f32) -> f32 { return f32(bitcast<i32>(atomicLoad(&ptab[k]))) / s; }

// 이 입자의 k번째 결합이 관절 이음매인지: 상대 번호(없으면 -1)
fn seamJ(i: i32, k: i32) -> i32 {
  let o = i * 8;
  let jf = select(st[o + 4][k % 4], st[o + 3][k % 4], k < 4); if (jf < 0.5) { return -1; }
  let j = ri(jf) - 1;
  let gi = st[o + 2].x; let gj = st[j * 8 + 2].x;
  if (gi < 0.5 || gj < 0.5 || abs(gi - gj) < 0.5) { return -1; }
  let mi = ri(st[o + 1].x); let mj = ri(st[j * 8 + 1].x); if (mi == 0 || mj == 0 || !ductM(mi) || !ductM(mj)) { return -1; }
  if ((ri(st[o + 2].y) & F_BROKEN) != 0 || (ri(st[j * 8 + 2].y) & F_BROKEN) != 0) { return -1; }
  let ko = (k + 4) % 8;
  let back = select(st[j * 8 + 4][ko % 4], st[j * 8 + 3][ko % 4], ko < 4);
  if (abs(back - f32(i + 1)) > 0.5) { return -1; }
  return j;
}
fn rest(i: i32, k: i32) -> f32 { return select(st[i * 8 + 6][k % 4], st[i * 8 + 5][k % 4], k < 4); }
// 결합 하나의 한 세부 단계 충격량 한계 (질량 g · 칸/세부단계): 항복 응력 × 결합 단면(1칸²의 절반) × 세부 단계 시간
// 가공 경화: 이미 소성으로 늘거나 줄어든 결합(쉼 길이가 원래 길이에서 벗어난 만큼)은 더 세게 버틴다 (강철은 항복 뒤 늘어날수록 응력이 오른다).
// 없으면 한 번 항복한 이음매가 가장 약해 같은 자리만 계속 꺾여, 판이 곡면으로 휘지 않고 고정 뿌리 한 칸에서 경첩처럼 접혔다
fn hardJ(i: i32, k: i32, j: i32) -> f32 {
  let d = st[j * 8].xy - st[i * 8].xy;
  let orig = select(1.0, 1.4142, abs(round(d.x)) + abs(round(d.y)) > 1.5);   // phys.wgsl 찢어짐 판정과 같은 식
  return 1.0 + u.p1 * min(abs(rest(i, k) / orig - 1.0), 0.5);
}
fn capJ(mi: i32, mj: i32) -> f32 {
  let sY = J_YGPA * 1e9 * min(MT(mi, 1).x, MT(mj, 1).x) / 0.27;
  let tS = u.dt / (60.0 * u.sub);
  return sY * CELL_M * CELL_M * 0.5 * tS / 1e-3 / (CELL_M * 60.0 * u.sub) * u.ycap;
}
fn pkey(ga: i32, gb: i32) -> u32 { return u32(min(ga, gb)) * 65536u + u32(max(ga, gb)) + 1u; }
fn phash(key: u32) -> u32 { return (key * 2654435761u) >> 19u; }   // 13비트 = 8192칸
// 쌍 칸 찾기 (ins면 없을 때 넣음). 못 찾으면 PSLOTS
fn pslot(key: u32, ins: bool) -> u32 {
  let h = phash(key);
  for (var t = 0u; t < 64u; t++) {
    let s = (h + t) % PSLOTS; let k0 = atomicLoad(&ptab[s * PW]);
    if (k0 == key) { return s; }
    if (k0 == 0u) {
      if (!ins) { return PSLOTS; }
      // 약한 비교-교환은 값이 0이어도 가끔 그냥 실패한다: 그때 다음 칸으로 넘어가면 같은 쌍이 두 칸에 나뉘어 들어갔다
      for (var tr = 0; tr < 16; tr++) {
        let r = atomicCompareExchangeWeak(&ptab[s * PW], 0u, key);
        if (r.exchanged || r.old_value == key) { return s; }
        if (r.old_value != 0u) { break; }
      }
    }
  }
  return PSLOTS;
}

// ---- 세부 단계 시작
@compute @workgroup_size(128)
fn clrG(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x < u.ngroups) { let g = i32(gid.x); jd[g] = vec4<f32>(0.0); for (var c = 0; c < 4; c++) { atomicStore(&jacc[g * 4 + c], 0); } for (var c = 0; c < 8; c++) { atomicStore(&jcnt[g * 8 + c], 0u); } }
  if (gid.x < PSLOTS) { for (var c = 0u; c < PW; c++) { atomicStore(&ptab[gid.x * PW + c], 0u); } }
}
// 1: 조각 쌍을 찾아 넣고 결합 수·가운데점·힘 한계를 더한다 (번호가 작은 입자가 맡음)
@compute @workgroup_size(128)
fn pair1(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let i = i32(gid.x); let o = i * 8; if (st[o + 1].x < 0.5) { return; }
  let ga = gIdx(st[o + 2].x); let mi = ri(st[o + 1].x);
  for (var k = 0; k < 8; k++) {
    let j = seamJ(i, k); if (j < 0 || j < i) { continue; }
    let gb = gIdx(st[j * 8 + 2].x); if (ga == gb) { continue; }
    let s = pslot(pkey(ga, gb), true); if (s >= PSLOTS) { continue; }
    let mid = 0.5 * (st[o].xy + st[j * 8].xy);
    atomicAdd(&ptab[s * PW + 1], 1u);
    atomicAdd(&ptab[s * PW + 2], fx(mid.x, FX_MID)); atomicAdd(&ptab[s * PW + 3], fx(mid.y, FX_MID));
    atomicAdd(&ptab[s * PW + 4], fx(capJ(mi, ri(st[j * 8 + 1].x)) * hardJ(i, k, j), FX_CAP));
  }
}
// 2: 관절 점(가운데점 평균) 기준으로 A = Σ a·aᵀ, c = Σ a·(길이 오차), 모멘트 한계 = Σ 힘 한계·|팔| (a = 결합 방향, 팔 × 방향)
@compute @workgroup_size(128)
fn pair2(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let i = i32(gid.x); let o = i * 8; if (st[o + 1].x < 0.5) { return; }
  let ga = gIdx(st[o + 2].x); let mi = ri(st[o + 1].x);
  for (var k = 0; k < 8; k++) {
    let j = seamJ(i, k); if (j < 0 || j < i) { continue; }
    let gb = gIdx(st[j * 8 + 2].x); if (ga == gb) { continue; }
    let s = pslot(pkey(ga, gb), false); if (s >= PSLOTS) { continue; }
    let nb = f32(atomicLoad(&ptab[s * PW + 1])); if (nb < 0.5) { continue; }
    let p = vec2<f32>(ufx(s * PW + 2, FX_MID), ufx(s * PW + 3, FX_MID)) / nb;
    // 방향은 작은 덩어리 → 큰 덩어리 쪽으로 맞춘다 (쌍마다 같은 부호)
    var xa = st[o].xy; var xb = st[j * 8].xy; if (ga > gb) { let t = xa; xa = xb; xb = t; }
    let d = xb - xa; let r = length(d); if (r < 1e-4) { continue; }
    let n = d / r; let mid = 0.5 * (xa + xb); let rn = cross2(mid - p, n);
    let C = r - rest(i, k);
    atomicAdd(&ptab[s * PW + 5], fx(n.x * n.x, FX_A)); atomicAdd(&ptab[s * PW + 6], fx(n.x * n.y, FX_A)); atomicAdd(&ptab[s * PW + 7], fx(n.x * rn, FX_A));
    atomicAdd(&ptab[s * PW + 8], fx(n.y * n.y, FX_A)); atomicAdd(&ptab[s * PW + 9], fx(n.y * rn, FX_A)); atomicAdd(&ptab[s * PW + 10], fx(rn * rn, FX_A));
    atomicAdd(&ptab[s * PW + 11], fx(n.x * C, FX_C)); atomicAdd(&ptab[s * PW + 12], fx(n.y * C, FX_C)); atomicAdd(&ptab[s * PW + 13], fx(rn * C, FX_C));
    atomicAdd(&ptab[s * PW + 14], fx(capJ(mi, ri(st[j * 8 + 1].x)) * hardJ(i, k, j) * abs(rn), FX_M));
  }
}
fn inv3(m: mat3x3<f32>) -> mat3x3<f32> {
  let a = m[0]; let b = m[1]; let c = m[2];
  let r0 = cross(b, c); let r1 = cross(c, a); let r2 = cross(a, b);
  let det = dot(a, r0); if (abs(det) < 1e-12) { return mat3x3<f32>(vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0)); }
  return transpose(mat3x3<f32>(r0, r1, r2)) * (1.0 / det);
}
// 3: 쌍마다 목표 상대 운동(벌어진 만큼 beta로 되돌림)과 색을 정한다
@compute @workgroup_size(128)
fn pinit(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= PSLOTS) { return; }
  let s = gid.x; let key = atomicLoad(&ptab[s * PW]);
  pst[s * 4] = vec4<f32>(0.0); pst[s * 4 + 1] = vec4<f32>(0.0); pst[s * 4 + 2] = vec4<f32>(0.0); pst[s * 4 + 3] = vec4<f32>(-1.0);
  if (key == 0u) { return; }
  let nb = f32(atomicLoad(&ptab[s * PW + 1])); if (nb < 0.5) { return; }
  let ga = i32((key - 1u) / 65536u); let gb = i32((key - 1u) % 65536u);
  let A = bodyG(ga); let B = bodyG(gb); if (!A.ok || !B.ok) { return; }
  let p = vec2<f32>(ufx(s * PW + 2, FX_MID), ufx(s * PW + 3, FX_MID)) / nb;
  // 길이 오차를 가장 잘 설명하는 상대 변위(이동 2, 회전 1): A·x = c (결합이 한두 개라 A가 모자라면 작은 값을 더해 푼다)
  let a11 = ufx(s * PW + 5, FX_A); let a12 = ufx(s * PW + 6, FX_A); let a13 = ufx(s * PW + 7, FX_A);
  let a22 = ufx(s * PW + 8, FX_A); let a23 = ufx(s * PW + 9, FX_A); let a33 = ufx(s * PW + 10, FX_A);
  let eps = 1e-3 * nb;
  let Am = mat3x3<f32>(vec3<f32>(a11 + eps, a12, a13), vec3<f32>(a12, a22 + eps, a23), vec3<f32>(a13, a23, a33 + eps));
  let cv = vec3<f32>(ufx(s * PW + 11, FX_C), ufx(s * PW + 12, FX_C), ufx(s * PW + 13, FX_C));
  let xd = inv3(Am) * cv;
  // 목표 상대 운동 (b가 a에 대해): 벌어진 만큼(xd)을 beta 비율로 되돌리는 속도
  let tgt = -u.beta * xd / max(u.dt, 1e-4);
  // 색: 두 조각의 쉼 무게중심 격자 차이 방향(가로·세로·두 대각) × 아래쪽 칸의 홀짝 → 0~7 (격자에서 벗어난 쌍은 번호로)
  var dv = round((B.r0 - A.r0) / u.csz); var base = floor(A.r0 / u.csz);
  if (dv.x < 0.0 || (dv.x == 0.0 && dv.y < 0.0)) { dv = -dv; base = floor(B.r0 / u.csz); }
  let px = u32(i32(base.x) & 1); let py = u32(i32(base.y) & 1);
  var col = u32((ga + gb) & 7);
  if (dv.x == 1.0 && dv.y == 0.0) { col = 0u + px; } else if (dv.x == 0.0 && dv.y == 1.0) { col = 2u + py; }
  else if (dv.x == 1.0 && dv.y == 1.0) { col = 4u + px; } else if (dv.x == 1.0 && dv.y == -1.0) { col = 6u + px; }
  let Fc = ufx(s * PW + 4, FX_CAP); let Mc = ufx(s * PW + 14, FX_M);
  atomicAdd(&jcnt[ga * 8 + i32(col)], 1u); atomicAdd(&jcnt[gb * 8 + i32(col)], 1u);
  pst[s * 4] = vec4<f32>(tgt, f32(col));
  pst[s * 4 + 1] = vec4<f32>(0.0);                          // 누적 충격량 Px, Py, τ, 지운 에너지 J
  pst[s * 4 + 2] = vec4<f32>(p, Fc, Mc);
  pst[s * 4 + 3] = vec4<f32>(f32(ga), f32(gb), nb, 0.0);    // w: 항복
}
// 쌍의 결합 방향 (A 행렬 이동 칸의 주된 방향)
fn pdir(s: u32) -> vec2<f32> {
  let a11 = ufx(s * PW + 5, FX_A); let a12 = ufx(s * PW + 6, FX_A); let a22 = ufx(s * PW + 8, FX_A);
  let th = 0.5 * atan2(2.0 * a12, a11 - a22);
  return vec2<f32>(cos(th), sin(th));
}
// 4: 같은 색 쌍들을 푼다 (이 색끼리는 덩어리를 나눠 쓰지 않음)
@compute @workgroup_size(128)
fn psolve(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= PSLOTS) { return; }
  let s = gid.x; let P3 = pst[s * 4 + 3]; if (P3.x < 0.0) { return; }
  let P0 = pst[s * 4]; if (u32(P0.w) != COLOR) { return; }
  let ga = i32(P3.x); let gb = i32(P3.y);
  let A = bodyG(ga); let B = bodyG(gb); if (!A.ok || !B.ok) { return; }
  let P2 = pst[s * 4 + 2]; let p = P2.xy;
  let rA = p - A.c; let rB = p - B.c;
  // 지금 상대 운동 (b − a, 관절 점에서)
  let tw = vec3<f32>((B.V + B.w * perp(rB)) - (A.V + A.w * perp(rA)), B.w - A.w);
  let err = tw - P0.xyz;
  // K: 관절 점의 충격량 (Px, Py)과 짝힘 τ (b에 +, a에 −)이 상대 운동을 바꾸는 3×3
  let iM = 1.0 / A.M + 1.0 / B.M;
  var K: mat3x3<f32>;
  for (var c = 0; c < 3; c++) {
    var e3 = vec3<f32>(0.0); e3[c] = 1.0;
    let P = e3.xy; let t = e3.z;
    let wB = (cross2(rB, P) + t) / B.I; let wA = (cross2(rA, P) + t) / A.I;
    K[c] = vec3<f32>(P * iM + wB * perp(rB) + wA * perp(rA), wB + wA);
  }
  // 결합이 한두 개뿐인 쌍(대각선으로 모서리만 닿은 조각)은 모멘트를 못 버틴다: 회전은 풀어 두고 이동만 맞춘다
  let rot = P3.z > 2.5;
  // 같은 색인데 한 덩어리를 나눠 쓰는 쌍이 있으면(조각 격자가 흐트러진 곳) 그 수로 나눠 풀어 넘치지 않게
  let shr = f32(max(atomicLoad(&jcnt[ga * 8 + i32(COLOR)]), atomicLoad(&jcnt[gb * 8 + i32(COLOR)])));
  let om = u.omega / max(shr, 1.0);
  var y: vec3<f32>;
  if (rot) { y = (inv3(K) * err) * (-om); }
  else {
    // 결합 방향으로만 (밀고 당기기): 옆으로 미끄러짐·회전까지 붙잡으면 둘레 쌍들과 엇갈려 늘 항복하며 열을 지어냈다
    let nv = P2.xy * 0.0 + pdir(s);
    let kn = dot(nv, K[0].xy * nv.x + K[1].xy * nv.y);
    var yn = 0.0; if (kn > 1e-12) { yn = -om * dot(err.xy, nv) / kn; }
    y = vec3<f32>(nv * yn, 0.0);
  }
  // 항복 한계: 이번 세부 단계 누적 힘 ≤ 결합 항복 힘 합, 누적 모멘트 ≤ 소성 모멘트
  let cum = pst[s * 4 + 1]; let Fc = P2.z; let Mc = P2.w;
  var nc = cum.xyz + y; var yl = false;
  let fl = length(nc.xy); if (fl > Fc) { nc = vec3<f32>(nc.xy * (Fc / fl), nc.z); yl = true; }
  if (rot && abs(nc.z) > Mc) { nc.z = sign(nc.z) * Mc; yl = true; }
  y = nc - cum.xyz;
  pst[s * 4 + 1] = vec4<f32>(nc, 0.0);
  if (yl) { pst[s * 4 + 3] = vec4<f32>(P3.xyz, 1.0); }
  // 덩어리에: b에 +P(점 p)·+τ, a에 −
  let P = y.xy; let tB = cross2(rB, P) + y.z; let tA = cross2(rA, P) + y.z;
  atomicAdd(&jacc[gb * 4 + 0], i32(round(P.x * JS_LIN))); atomicAdd(&jacc[gb * 4 + 1], i32(round(P.y * JS_LIN))); atomicAdd(&jacc[gb * 4 + 2], i32(round(tB * JS_ANG)));
  atomicAdd(&jacc[ga * 4 + 0], i32(round(-P.x * JS_LIN))); atomicAdd(&jacc[ga * 4 + 1], i32(round(-P.y * JS_LIN))); atomicAdd(&jacc[ga * 4 + 2], i32(round(-tA * JS_ANG)));
}
// 5: 반복이 끝난 뒤 항복한 관절의 소성 일 = 관절 힘(항복 한계) × 이번 단계에 미끄러진 상대 변위 (J).
// 관절이 버틴 쌍은 열을 주지 않는다: 접촉 반발·무게처럼 단계마다 더해지고 관절이 다시 지우는 속도는 실제로 움직이지 않았으니 일이 아니다
// (지운 운동 에너지를 열로 세면 가만히 놓인 판이 끝없이 달아올랐다)
@compute @workgroup_size(128)
fn pwork(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= PSLOTS) { return; }
  let s = gid.x; let P3 = pst[s * 4 + 3]; if (P3.x < 0.0 || P3.w < 0.5) { return; }
  let A = bodyG(i32(P3.x)); let B = bodyG(i32(P3.y)); if (!A.ok || !B.ok) { return; }
  let p = pst[s * 4 + 2].xy; let rA = p - A.c; let rB = p - B.c;
  let tw = vec3<f32>((B.V + B.w * perp(rB)) - (A.V + A.w * perp(rA)), B.w - A.w);
  let cum = pst[s * 4 + 1]; let vms = CELL_M * 60.0 * u.sub;
  let wk = max(-dot(cum.xyz, tw), 0.0) * 1e-3 * vms * vms;
  pst[s * 4 + 1] = vec4<f32>(cum.xyz, wk);
  atomicAdd(&jacc[7], i32(round(min(wk, 1e5) * EN_FX)));
}
// 관절이 이번 세부 단계에 실제로 덩어리들에서 뺀 운동 에너지 (J). 소성 일 합이 이보다 크면 열을 이만큼으로 줄인다:
// 조각마다 쌍 여럿이 같이 밀어 쌍 하나의 '충격량 × 미끄럼 속도'를 더하면 실제 잃은 에너지보다 커졌다 (비율 1.3~1.4)
const EN_FX: f32 = 1000.0;
@compute @workgroup_size(128)
fn gke(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.ngroups) { return; }
  let g = i32(gid.x); let d = jd[g]; if (d.x == 0.0 && d.y == 0.0 && d.z == 0.0) { return; }
  let b = bodyG(g); if (!b.ok || b.M > 1e11) { return; }
  let V0 = b.V - d.xy; let w0 = b.w - d.z; let vms = CELL_M * 60.0 * u.sub;
  let dk = (b.M * (dot(V0, d.xy) + 0.5 * dot(d.xy, d.xy)) + b.I * (w0 * d.z + 0.5 * d.z * d.z)) * 1e-3 * vms * vms;
  atomicAdd(&jacc[3], i32(round(clamp(-dk, -1e5, 1e5) * EN_FX)));
}
// 모은 충격량을 덩어리 속도·각속도로
@compute @workgroup_size(128)
fn applyG(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.ngroups) { return; }
  let g = i32(gid.x);
  let ax = atomicExchange(&jacc[g * 4 + 0], 0); let ay = atomicExchange(&jacc[g * 4 + 1], 0); let aw = atomicExchange(&jacc[g * 4 + 2], 0);
  if (ax == 0 && ay == 0 && aw == 0) { return; }
  let t = texAt(g); let M = textureLoad(tGS0, t, 0).x; let I = textureLoad(tGS4, t, 0).y; if (M <= 0.0 || I <= 1e-4) { return; }
  var d = jd[g]; d.x += f32(ax) / JS_LIN / M; d.y += f32(ay) / JS_LIN / M; d.z += f32(aw) / JS_ANG / I; jd[g] = d;
}
// shape 앞: 항복한 관절의 이음매 결합은 쉼 길이를 지금 길이로 (휜 채로 남음).
// 쉼 길이는 관절이 길이 오차를 잰 것과 같은 위치(phys 직후, 형상 맞춤 전)로 맞춘다: 형상 맞춤 뒤 위치로 맞추면 다음 단계에 조각 안쪽 흔들림만큼
// 늘 어긋나 관절이 계속 항복하며 열을 지어냈다
@compute @workgroup_size(128)
fn flow(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count || (u.flags & 1u) != 0u) { return; }
  let i = i32(gid.x); let o = i * 8;
  if (st[o + 1].x < 0.5) { return; }
  var R0 = st[o + 5]; var R1 = st[o + 6]; var ch = false;
  let ga = gIdx(st[o + 2].x);
  for (var k = 0; k < 8; k++) {
    let j = seamJ(i, k); if (j < 0) { continue; }
    let gb = gIdx(st[j * 8 + 2].x); if (ga == gb) { continue; }
    let s = pslot(pkey(ga, gb), false); if (s >= PSLOTS) { continue; }
    let P3 = pst[s * 4 + 3]; if (P3.x < 0.0 || P3.w < 0.5) { continue; }
    let r = length(st[j * 8].xy - st[o].xy);
    let orig = select(1.0, 1.4142, rest(i, k) > 1.2);
    let nr = max(r, orig * 0.5);   // 안쪽이 눌리는 흐름도 받아 준다 (막으면 눌린 결합이 판을 도로 펴는 용수철이 돼 에너지가 생겼다)
    if (k < 4) { R0[k % 4] = nr; } else { R1[k % 4] = nr; }
    ch = true;
  }
  if (ch) { st[o + 5] = R0; st[o + 6] = R1; }
}
// shape 다음: 항복한 관절의 소성 일(pwork)을 그 쌍 결합 수로 나눠 결합 두 끝 입자가 반씩 열로
@compute @workgroup_size(128)
fn fin(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count || u.heat <= 0.0) { return; }
  let i = i32(gid.x); let o = i * 8;
  if (st[o + 1].x < 0.5) { return; }
  var E = 0.0;
  let mi = ri(st[o + 1].x); let ga = gIdx(st[o + 2].x);
  for (var k = 0; k < 8; k++) {
    let j = seamJ(i, k); if (j < 0) { continue; }
    let gb = gIdx(st[j * 8 + 2].x); if (ga == gb) { continue; }
    let s = pslot(pkey(ga, gb), false); if (s >= PSLOTS) { continue; }
    let P3 = pst[s * 4 + 3]; if (P3.x < 0.0 || P3.w < 0.5) { continue; }
    E += 0.5 * pst[s * 4 + 1].w / max(P3.z, 1.0);
  }
  let lost = f32(atomicLoad(&jacc[3])) / EN_FX; let wsum = f32(atomicLoad(&jacc[7])) / EN_FX;
  if (wsum > 0.0) { E *= clamp(lost / wsum, 0.0, 1.0); }
  if (E > 0.0) {
    var Ci = clamp(MT(mi, 0).y * 0.8, 0.5, 3.8); if (mi == M_STEEL || mi == M_METAL) { Ci = 3.9; } if (mi == M_COPPER) { Ci = 3.45; } if (mi == M_LEAD) { Ci = 1.45; } if (mi == M_ALUM) { Ci = 2.4; } { let hb = bioHC(mi, MT(mi, 0).y); if (hb > 0.0) { Ci = hb; } }
    let Q = st[o + 1]; st[o + 1] = vec4<f32>(Q.x, Q.y + E / Ci * u.heat, Q.z, Q.w);
  }
}
