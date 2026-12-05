// 판 휨: 입자 단위 겹침 영역 모양 맞추기 (lsm.rs). 연성 금속판을 한 덩어리 강체로 두면 판째로 휠 수 없고, 강체 조각 + 관절로 나누면
// 휨이 조각 이음매 한 곳(고정 뿌리)에 몰려 경첩처럼 접혔다. 여기서는 판 입자(F_LSM)마다 둘레 영역을 하나의 작은 강체로 맞추고,
// 입자 속도를 자기를 품은 영역들의 속도 평균 쪽으로 섞고(β), 쉼 자세로 되돌리는 몫은 속도로만 준다(위치를 순간이동시키면 접촉과 맞서 에너지가 생겼다).
// 판 입자는 덩어리 번호를 그대로 가져 phys·armor는 예전처럼 덩어리로 충돌을 푼다(충격량 dp, 다만 둘레 LSM_MLOC배 질량으로). shape.wgsl은 판 입자를 건너뛴다.
// 쉼 자세는 원래 칸 격자(그리드)에 둔다: 판으로 바꿀 때 입자마다 원래 칸 번호(orig)를 적고 그 칸에 입자 번호를 적는다.
// 소성: 쉼 자세와 어긋난 변형률이 LSM_YIELD를 넘으면 쉼 자세(S.xy)가 흘러 휜 채로 남는다. 영역이 주는 가속도에도 상한(LSM_AMAX)을 둬
// 판 굽힘 한계를 넘는 충격이면 판이 다 붙잡지 못하고 휜다.
// 찢어짐: 두 입자 지금 거리가 쉼 거리보다 많이 벌어지면 서로의 영역에서 빠진다. 결합 찢어짐은 phys가 그대로 본다.
// 열: 이 맞추기가 줄인 운동 에너지(부호 있는 합)만큼만, 줄어든 입자들에 나눠 준다 (heat 패스).
// 고정 입자(닻)는 움직이지 않고 무게 400으로 영역에 든다. 판이 닻을 미는 하중은 S.zw(닻 하중 새는 평균, phys.wgsl)에 더한다.
// 여러 크기 단계: 큰 영역(반지름 w, 표본 간격 ss)을 먼저, 작은 영역을 나중에 맞춘다. 작은 영역만으로는 판 전체 휨 강성이 영역 사이로 아주 느리게 퍼져
// 매단 판이 밧줄처럼 처졌다. 큰 영역은 칸을 ss 간격으로만 보니 비용은 단계마다 같다. lv 0 = 가장 큰 단계. 접촉 충격량과 닻 하중은 가장 작은(마지막) 단계에서 (p1 = 1)
struct LU { count: u32, gw: u32, gh: u32, w: i32, dt: f32, sub: f32, alpha: f32, beta: f32, heat: f32, conv: u32, tear: f32, yld: f32, ss: i32, lv: u32, p0: f32, p1: f32, amax: f32, q1: f32, q2: f32, q3: f32 };
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> st: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> grid: array<u32>;   // 원래 칸 → 입자 번호 + 1
@group(0) @binding(3) var<storage, read_write> orig: array<vec2<i32>>; // 입자 칸마다 원래 칸
@group(0) @binding(4) var<storage, read_write> reg: array<vec4<f32>>;  // 입자마다 3칸: (x̄, r̄), (V, θ, ω), (중심 자리, M, n)
@group(0) @binding(5) var<storage, read_write> conv: array<vec4<f32>>; // 바꾸기 요청: x 1 판으로(yz 칸 어긋남), 2 덩어리로 되돌림(y 새 덩어리)
@group(0) @binding(6) var<uniform> u: LU;
@group(0) @binding(7) var<storage, read_write> dke: array<f32>;          // 입자마다 이번 세부단계에 맞추기가 줄인 운동 에너지 (J, 부호 있음)
@group(0) @binding(8) var<storage, read_write> eacc: array<atomic<i32>>; // [0] 줄어든 합, [1] 줄어든 것만 합 (0.1 mJ 단위)
const EQ: f32 = 1e4;
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
const ANC_TAU_L: f32 = 1.0 / 2880.0;   // phys.wgsl ANC_TAU와 같은 값
const PIN_W: f32 = 400.0;              // gsum.wgsl 고정 입자 무게와 같은 값

fn perp(r: vec2<f32>) -> vec2<f32> { return vec2<f32>(-r.y, r.x); }
fn rot(t: f32, v: vec2<f32>) -> vec2<f32> { let c = cos(t); let s = sin(t); return vec2<f32>(c * v.x - s * v.y, s * v.x + c * v.y); }
fn isL(j: i32) -> bool {
  let Q = st[j * 8 + 1]; if (Q.x < 0.5) { return false; }
  let fl = ri(st[j * 8 + 2].y); return (fl & F_LSM) != 0 && (fl & F_BROKEN) == 0;
}
// 칸 c에 있는(원래 칸이 c인) 판 입자 번호, 없으면 -1
fn at(c: vec2<i32>) -> i32 {
  if (c.x < 0 || c.y < 0 || c.x >= i32(u.gw) || c.y >= i32(u.gh)) { return -1; }
  let v = grid[u32(c.y) * u.gw + u32(c.x)]; if (v == 0u) { return -1; }
  let j = i32(v) - 1; if (u32(j) >= u.count || !isL(j)) { return -1; }
  if (any(orig[j] != c)) { return -1; }
  return j;
}
// 두 입자가 아직 이어져 있나: 지금 거리가 쉼 거리보다 min(쉼 거리 × (tear−1), 2칸) + 0.5 넘게 멀어지면 찢어진 것으로 본다
// (큰 영역에서도 2.5칸 벌어진 틈은 끊어진 걸로 봐서, 큰 영역이 찢어진 틈을 다시 붙이지 않게)
fn linked(xa: vec2<f32>, xb: vec2<f32>, ra: vec2<f32>, rb: vec2<f32>) -> bool {
  let rl = distance(ra, rb);
  return distance(xa, xb) <= rl + min(rl * (u.tear - 1.0), 2.0) + 0.5;
}
fn massOf(j: i32) -> f32 { let fl = ri(st[j * 8 + 2].y); return select(MT(ri(st[j * 8 + 1].x), 0).y, PIN_W, (fl & F_PIN) != 0); }

// 0: 바꾸기 요청 처리 (엔진이 conv에 적은 입자만)
@compute @workgroup_size(128)
fn convert(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count || u.conv == 0u) { return; }
  let i = i32(gid.x); let c = conv[i]; if (c.x < 0.5) { return; }
  conv[i] = vec4<f32>(0.0);
  let o = i * 8; let Q = st[o + 1]; if (Q.x < 0.5) { return; }
  let R = st[o + 2]; var fl = ri(R.y); let P = st[o];
  if (c.x < 1.5) {
    if (abs(R.x - c.w) > 0.5 || (fl & F_BROKEN) != 0) { return; }   // 그새 다른 덩어리가 됐거나 부서진 입자는 그대로
    let oc = vec2<i32>(floor(P.xy)) + vec2<i32>(i32(c.y), i32(c.z));
    if (oc.x < 0 || oc.y < 0 || oc.x >= i32(u.gw) || oc.y >= i32(u.gh)) { return; }
    orig[i] = oc; grid[u32(oc.y) * u.gw + u32(oc.x)] = u32(i + 1);
    st[o + 2] = vec4<f32>(R.x, f32(fl | F_LSM), R.zw);
    st[o + 7] = vec4<f32>(vec2<f32>(oc) + 0.5, st[o + 7].zw);
  } else {
    if ((fl & F_LSM) == 0) { return; }
    st[o + 2] = vec4<f32>(c.y, f32(fl & ~F_LSM), R.zw);
    st[o + 7] = vec4<f32>(P.xy, 0.0, 0.0);
  }
}

// 1: 입자마다 자기 둘레 영역을 강체로 맞춘다 (무게중심·회전·속도·각속도)
@compute @workgroup_size(128)
fn region(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let c = i32(gid.x); if (!isL(c)) { return; }
  let oc = orig[c]; let xc = st[c * 8].xy; let rc = st[c * 8 + 7].xy; let gc = st[c * 8 + 2].x;
  var M = 0.0; var sx = vec2<f32>(0.0); var sr = vec2<f32>(0.0); var sv = vec2<f32>(0.0); var n = 0.0;
  var sdp = vec2<f32>(0.0); var ndp = 0.0;
  let K = u.w / u.ss;
  for (var ky = -K; ky <= K; ky++) { for (var kx = -K; kx <= K; kx++) {
    let d = vec2<i32>(kx, ky) * u.ss; let j = at(oc + d); if (j < 0) { continue; }
    if (abs(st[j * 8 + 2].x - gc) > 0.5) { continue; }   // 찢어져 다른 덩어리가 된 조각은 섞지 않는다
    let x = st[j * 8].xy; if (!linked(xc, x, rc, st[j * 8 + 7].xy)) { continue; }
    let m = massOf(j); let pin = (ri(st[j * 8 + 2].y) & F_PIN) != 0;
    M += m; sx += m * x; sr += m * st[j * 8 + 7].xy; if (!pin) { sv += m * st[j * 8].zw; } n += 1.0;
    if (!pin && u.p1 > 0.5) { let dp = st[j * 8 + 7].zw; if (dot(dp, dp) > 1e-12) { sdp += dp; ndp += 1.0; } }
  } }
  // 접촉 충격량: 판 입자는 덩어리에 남아 있어 phys가 맞닿은 충돌을 충격량(dp, S.zw)으로 푼다 (둘레 LSM_MLOC배 질량으로 셈).
  // 가장 작은(마지막) 단계 영역이 그 충격량을 받아 맞은 자리가 먼저 움직이고, 다음 단계부터 큰 영역이 판 전체로 퍼뜨린다.
  // 충격량은 섞기 비율(β)과 상관없이 다 건다 (β만큼만 걸면 나머지 운동량이 사라져 판이 안 밀렸다)
  if (M <= 0.0 || n < 2.5) { reg[c * 4] = vec4<f32>(xc, st[c * 8 + 7].xy); reg[c * 4 + 1] = vec4<f32>(st[c * 8].zw, 0.0, 0.0); reg[c * 4 + 2] = vec4<f32>(xc, 0.0, n); reg[c * 4 + 3] = vec4<f32>(0.0); return; }
  let xb = sx / M; let rb = sr / M; let V = sv / M;
  var a = vec4<f32>(0.0); var L = 0.0; var I = 0.0; var Ld = 0.0;
  for (var ky = -K; ky <= K; ky++) { for (var kx = -K; kx <= K; kx++) {
    let d = vec2<i32>(kx, ky) * u.ss; let j = at(oc + d); if (j < 0) { continue; }
    if (abs(st[j * 8 + 2].x - gc) > 0.5) { continue; }   // 찢어져 다른 덩어리가 된 조각은 섞지 않는다
    let x = st[j * 8].xy; if (!linked(xc, x, rc, st[j * 8 + 7].xy)) { continue; }
    let m = massOf(j); let pin = (ri(st[j * 8 + 2].y) & F_PIN) != 0;
    let p = x - xb; let q = st[j * 8 + 7].xy - rb;
    a += m * vec4<f32>(p.x * q.x, p.x * q.y, p.y * q.x, p.y * q.y);
    if (!pin) { let v = st[j * 8].zw - V; L += m * (p.x * v.y - p.y * v.x);
      if (ndp > 0.5) { let dp = st[j * 8 + 7].zw; if (dot(dp, dp) > 1e-12) { Ld += p.x * dp.y - p.y * dp.x; } } }
    I += m * dot(p, p);
  } }
  let th = atan2(a.z - a.y, a.x + a.w);
  let w = select(0.0, L / I, I > 1e-4);
  let wd = select(0.0, Ld / I, I > 1e-4);
  reg[c * 4] = vec4<f32>(xb, rb); reg[c * 4 + 1] = vec4<f32>(V, th, w); reg[c * 4 + 2] = vec4<f32>(xc, M, n); reg[c * 4 + 3] = vec4<f32>(sdp / M, wd, 0.0);
}

// 2: 입자마다 자기를 품은 영역들의 목표 자리·속도 평균으로 끌고, 항복하면 쉼 자세를 흘린다
@compute @workgroup_size(128)
fn apply(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let i = i32(gid.x); if (!isL(i)) { return; }
  let o = i * 8; let P = st[o]; let Q = st[o + 1]; let R = st[o + 2]; let S = st[o + 7];
  let fl = ri(R.y); let pin = (fl & F_PIN) != 0; let mat = ri(Q.x);
  let oi = orig[i];
  var g = vec2<f32>(0.0); var vg = vec2<f32>(0.0); var cs = vec2<f32>(0.0); var n = 0.0; var vd = vec2<f32>(0.0);
  var mfree = 0.0;
  let K = u.w / u.ss;
  for (var ky = -K; ky <= K; ky++) { for (var kx = -K; kx <= K; kx++) {
    let d = vec2<i32>(kx, ky) * u.ss; let c = at(oi - d); if (c < 0 || abs(st[c * 8 + 2].x - R.x) > 0.5) { continue; }
    let r2 = reg[c * 4 + 2]; if (r2.w < 2.5 || !linked(r2.xy, P.xy, st[c * 8 + 7].xy, S.xy)) { continue; }
    let r0 = reg[c * 4]; let r1 = reg[c * 4 + 1];
    let gi = rot(r1.z, S.xy - r0.zw) + r0.xy;
    g += gi; vg += r1.xy + r1.w * perp(P.xy - r0.xy); cs += vec2<f32>(cos(r1.z), sin(r1.z)); n += 1.0;
    let r3 = reg[c * 4 + 3]; vd += r3.xy + r3.z * perp(P.xy - r0.xy);
    if (kx == 0 && ky == 0) { mfree = r2.z; }
  } }
  if (n < 0.5) { return; }
  g /= n; vg /= n; vd /= n;
  let v0 = P.zw + vd;   // 접촉 충격량을 받은 속도
  // 마개 파괴: 맞은 자리가 둘레 판보다 LSM_PLUG(m/s, 재질 항복에 비례)보다 빠르게 밀리면 전단으로 뜯겨 나간다.
  // 그 입자는 판 입자 표시를 떼고 덩어리에서 빠져 결합으로만 이어진 소성 영역이 된다(판 휨을 끈 때와 같은 길).
  // 이게 없으면 800 m/s 포탄이 맞은 자리를 못 뚫고 판을 통째로 닻에서 뽑아 갔다. 느린 탄은 이 속도를 못 넘어 판이 접시처럼 휜다
  if (!pin && u.p1 > 0.5 && u.q3 > 0.0) {
    let cS0 = CELL_M * 60.0 * max(u.sub, 1.0);
    if (length(v0 - vg) * cS0 > u.q3 * MT(mat, 1).x / 0.27) {
      st[o] = vec4<f32>(P.xy, v0); st[o + 2] = vec4<f32>(0.0, f32(fl & ~F_LSM), R.zw); st[o + 7] = vec4<f32>(P.xy, 0.0, 0.0);
      return;
    }
  }
  let tavg = atan2(cs.y, cs.x);
  // 닻: 움직이지 않고, 둘레 판이 닻 쪽으로 밀거나 당기는 운동량(닻 영역 속도 × 그 영역의 닻 아닌 질량)을 닻 하중(S.zw 새는 평균)에 더한다.
  // phys가 닻 강도와 견준다 (가장 작은 단계에서만 센다)
  if (pin) {
    if (u.p1 < 0.5) { return; }
    let kA = exp(-(u.dt / (60.0 * u.sub)) / ANC_TAU_L);
    let J = (vg + vd) * max(mfree - PIN_W, 0.0);
    st[o + 7] = vec4<f32>(S.xy, S.zw + J * (1.0 - kA));
    return;
  }
  // 항복은 변형률로: 영역 반지름 w에서 쉼 자세와 어긋난 거리 ÷ w가 εy(LSM_YIELD, 재질 항복 m1.x에 비례)를 넘으면 흐른다
  let m1 = MT(mat, 1); let yl = u.yld * m1.x / 0.27 * f32(max(u.w, 1));
  var dev = g - P.xy; let d = length(dev);
  var Sxy = S.xy;
  var hpN = Q.z;
  if (yl > 0.0 && d > yl) {
    // 파괴: 쌓인 소성 변형률(흐른 거리 ÷ w)이 LSM_FRAC을 넘으면 그 입자는 판에서 떨어져 나간 조각이 된다(F_BROKEN, shape.wgsl과 같은 표시).
    // 체력(hp)을 그만큼 깎아 센다. 이게 없으면 판이 끝없이 늘어나기만 해 800 m/s 포탄도 8칸 판을 못 뚫고 박혔다
    if (u.q2 > 0.0) { hpN = Q.z - max(MT(mat, 0).z, 1e-3) * ((d - yl) / f32(max(u.w, 1))) / max(u.q2, 1e-3); }
    // 소성 흐름: 목표가 지금 자리 쪽으로 오게 쉼 자세를 옮긴다 (평균 회전의 역회전으로 쉼 공간에 돌려서)
    let k = 1.0 - yl / d;
    Sxy -= rot(-tavg, dev * k);
    dev *= yl / d;
  }
  let a = u.alpha; let b = u.beta;
  // 영역 속도로 끌어 맞추는 몫(내부 응력)에 상한: 판 굽힘이 버티는 힘(소성 모멘트)을 넘는 충격이면 다 붙잡지 못하고 미끄러져 소성으로 휜다.
  // 상한이 없으면 큰 영역이 맞은 순간 판 전체 운동량을 닻으로 넘겨(닻 힘이 굽힘 한계의 수십 배) 판이 곧은 채 버텼다.
  // 가속도 상한 LSM_AMAX(m/s², 재질 항복 m1.x에 비례) × 단계 시간. 중력·가벼운 하중은 이보다 훨씬 작아 다 버틴다
  var nv = mix(v0, vg + vd, b);
  var dvm = 1e30;
  { let cS = CELL_M * 60.0 * max(u.sub, 1.0); let dts = u.dt / (60.0 * max(u.sub, 1.0));
    dvm = u.amax * MT(mat, 1).x / 0.27 * dts / cS; let dv = nv - v0; let l = length(dv); if (l > dvm && u.q1 < 0.5) { nv = v0 + dv * (dvm / l); } }
  // 자리 보정은 속도에도 넘긴다(위치 기반 동역학처럼 v = 옮긴 거리 / 단계 시간): 속도 없이 옮기기만 하면 접촉(탄·이웃)과 맞서는 자리로
  // 순간이동한 몫이 다음 단계에 접촉 용수철 힘이 되어 운동 에너지가 생기고, 그걸 다시 열로 지워 열이 잃은 운동 에너지의 몇 배가 됐다
  // 되돌리는 속도는 탄성 한계 입자 속도(항복 응력 ÷ (밀도 × 소리 속도), 강철 약 20 m/s)를 넘지 않는다: 단계가 짧을 때 (옮길 거리 ÷ 단계 시간)이
  // 수백 m/s가 되어, 탄이 밀어낸 구멍 벽이 그 속도로 탄 쪽으로 되돌아와 다시 맞고(armor.wgsl) 열이 잃은 운동 에너지의 몇 배가 됐다
  let cSv = CELL_M * 60.0 * max(u.sub, 1.0);
  var cv = dev * a * select(0.0, 1.0 / max(u.dt, 1e-3), u.p0 > 0.5);
  let cvl = length(cv); let cvm = u.p0 / cSv; if (cvl > cvm) { cv *= cvm / cvl; }
  st[o] = vec4<f32>(P.xy, nv + cv);
  if (hpN != Q.z) {
    if (hpN <= 0.0) { st[o + 2] = vec4<f32>(R.x, f32(fl | F_BROKEN), R.zw); st[o + 1] = vec4<f32>(Q.x, Q.y, 0.0, Q.w); }
    else { st[o + 1] = vec4<f32>(Q.x, Q.y, hpN, Q.w); }
  }
  { let cS = CELL_M * 60.0 * max(u.sub, 1.0); let m = MT(mat, 0).y * 1e-3 * cS * cS * 0.5; let v2 = nv + cv;
    atomicAdd(&eacc[3], i32(round((dot(v2, v2) - dot(nv, nv)) * m * 100.0))); }
  st[o + 7] = vec4<f32>(Sxy, S.zw);
  // 열: 이 맞추기가 실제로 줄인 운동 에너지 ½·m·(|v|² − |v'|²) (자리 보정 몫 속도는 빼고: 그건 탄성 복원).
  // 입자마다 부호 있게 모아 두고, 세부단계 끝(heat 패스)에 전체 합만큼만 줄어든 입자들에 나눠 데운다.
  // 입자마다 줄어든 몫만 데우면(늘어난 입자는 주변 온도라 식힐 수 없어) 평균으로 섞을 때 열이 잃은 운동 에너지의 몇 배가 됐다
  let cS = CELL_M * 60.0 * max(u.sub, 1.0);
  { let vf = nv + cv; dke[i] += 0.5 * MT(mat, 0).y * 1e-3 * (dot(v0, v0) - dot(vf, vf)) * cS * cS; }
}

// 3: 세부단계 끝. 줄어든 운동 에너지 합(부호 있음)과 줄어든 몫만의 합
@compute @workgroup_size(128)
fn hsum(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let e = dke[gid.x]; if (e == 0.0) { return; }
  atomicAdd(&eacc[0], i32(round(clamp(e, -2e5, 2e5) * EQ)));
  atomicAdd(&eacc[2], i32(round(e * 100.0)));
  if (e > 0.0) { atomicAdd(&eacc[1], i32(round(min(e, 2e5) * EQ))); }
}
// 4: 전체로 줄어든 만큼만, 줄어든 입자에 그 몫에 비례해 열로
@compute @workgroup_size(128)
fn heat(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let i = i32(gid.x); let e = dke[gid.x]; if (e == 0.0) { return; }
  dke[gid.x] = 0.0;
  let net = f32(atomicLoad(&eacc[0])); let pos = f32(atomicLoad(&eacc[1]));
  if (e <= 0.0 || net <= 0.0 || pos <= 0.0 || u.heat <= 0.0) { return; }
  let E = e * min(net / pos, 1.0) * u.heat;
  let Q = st[i * 8 + 1]; let mat = ri(Q.x);
  var C = clamp(MT(mat, 0).y * 0.8, 0.5, 3.8); if (mat == M_STEEL || mat == M_METAL) { C = 3.9; } if (mat == M_COPPER) { C = 3.45; } if (mat == M_LEAD) { C = 1.45; } if (mat == M_ALUM) { C = 2.4; } { let hb = bioHC(mat, MT(mat, 0).y); if (hb > 0.0) { C = hb; } }
  st[i * 8 + 1] = vec4<f32>(Q.x, Q.y + E / C, Q.z, Q.w);
}
@compute @workgroup_size(1)
fn eclr() { atomicStore(&eacc[0], 0); atomicStore(&eacc[1], 0); }
