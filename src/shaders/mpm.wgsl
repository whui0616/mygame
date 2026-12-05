// 판 휨: 판 입자(F_LSM) 연속체 계산 (MLS-MPM, mpm.rs). 연성 금속판을 격자 연속체로 푼다: 입자가 질량·운동량·응력을 격자에 뿌리고(P2G),
// 격자에서 속도를 받아(G2P) 변형 기울기 F를 갱신한다. 탄성은 Hencky(로그 변형률), 소성은 von Mises 되돌림(항복 응력 MPM_YIELD).
// 휨·늘어남·찢어짐이 계산에서 나온다: 쌓인 소성 변형률이 MPM_FAIL을 넘은 입자는 판에서 떨어져 나간다(판 입자 표시를 떼고 덩어리에서 빠짐).
// 열 = 소성 일(항복 응력 × 소성 변형률 × 부피). phys는 지금처럼 판 입자를 움직이고 접촉 충격량을 S.zw에 적는다.
// 이 패스는 세부 단계 하나 동안을 MPM 작은 단계 iters번으로 나눠 풀고(작업 그룹 하나, 단계 사이는 장벽), 그동안 옮겨 간 거리 ÷ 세부 단계 시간을
// 입자 속도로 적는다(다음 세부 단계에 phys가 그만큼 옮김). 끝 속도·F·C는 상태 버퍼에 남긴다.
// 단위: 길이 칸, 시간 초, 속도 칸/초 (세부 단계 속도 × vs = 60·sub). 응력은 밀도로 나눠 (칸/초)².
struct MU { n: u32, iters: u32, dti: f32, vs: f32, mu: f32, la: f32, ys: f32, fail: f32, sdt: f32, stamp: u32, heat: f32, pinf: f32, vol: f32, q1: f32, q2: f32, q3: f32 };
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> st: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> lst: array<vec2<u32>>;            // (입자 번호, 덩어리 번호)
@group(0) @binding(3) var<storage, read_write> ms: array<vec4<f32>>;      // 입자마다 5칸: F, C, (x, v), (적은 속도, εp, 상태), (시작 x, 0, 0)
@group(0) @binding(4) var<storage, read_write> gr: array<atomic<i32>>;    // 격자 마디마다 4칸: 질량, 운동량 x·y (고정 소수), 고정 무게. 갱신 뒤 1·2는 속도(f32 비트)
@group(0) @binding(5) var<storage, read_write> stp: array<atomic<u32>>;   // 마디마다 이번 작은 단계 표시
@group(0) @binding(6) var<storage, read_write> nl: array<u32>;            // 이번 작은 단계에 쓴 마디 목록
@group(0) @binding(7) var<storage, read_write> ctr: array<atomic<u32>>;   // [0] 마디 수
@group(0) @binding(8) var<uniform> u: MU;
const MSC: f32 = 65536.0;   // 질량 고정 소수
const PSC: f32 = 256.0;     // 운동량 고정 소수 (질량 × 칸/초)
const NT: u32 = 256u;
var<workgroup> awake: u32;
// 빠른 길: 판 둘레 창(org, ww×wh 마디)의 격자를 작업 그룹 공유 메모리에 둔다 (전역 메모리 원자 연산보다 훨씬 빠름).
// 입자 상태는 스레드마다 PPT개를 레지스터에 들고 작은 단계를 돈다. 창이 NW 마디를 넘거나 입자가 NT×PPT개를 넘으면 예전 전역 길로
const PPT: u32 = 4u;
const PINW: f32 = 1024.0;   // 고정 입자 질량 배수: 걸친 마디 속도가 거의 0이 된다
var<workgroup> sgm: array<atomic<i32>, NW>;
var<workgroup> sgx: array<atomic<i32>, NW>;
var<workgroup> sgy: array<atomic<i32>, NW>;
var<workgroup> bbx: array<atomic<i32>, 8>;
var<workgroup> win: vec4<i32>;
var<workgroup> fit: u32;
fn wt(fx: vec2<f32>, a: i32, b: i32) -> f32 {
  let w0 = 0.5 * (1.5 - fx) * (1.5 - fx); let w1 = 0.75 - (fx - 1.0) * (fx - 1.0); let w2 = 0.5 * (fx - 0.5) * (fx - 0.5);
  return select(select(w2.x, w1.x, a == 1), w0.x, a == 0) * select(select(w2.y, w1.y, b == 1), w0.y, b == 0);
}
fn kstress(F: vec4<f32>) -> vec4<f32> {
  let E = (F.x + F.w) * 0.5; let Fm = (F.x - F.w) * 0.5; let G = (F.z + F.y) * 0.5; let Hh = (F.z - F.y) * 0.5;
  let Qq = sqrt(E * E + Hh * Hh); let Rr = sqrt(Fm * Fm + G * G);
  let s1 = max(Qq + Rr, 1e-3); let s2 = max(Qq - Rr, 1e-3);
  let ph = (atan2(Hh, E) + atan2(G, Fm)) * 0.5;
  let l1 = log(s1); let l2 = log(s2); let tr = l1 + l2;
  let t1 = 2.0 * u.mu * l1 + u.la * tr; let t2 = 2.0 * u.mu * l2 + u.la * tr;
  let U = rotm(ph);
  return mm(mm(U, vec4<f32>(t1, 0.0, 0.0, t2)), vec4<f32>(U.x, U.z, U.y, U.w));
}
// 소성 되돌림: 새 F와 늘어난 등가 소성 변형률
struct PR { F: vec4<f32>, dg: f32 };
fn plastic(F: vec4<f32>, ysl: f32) -> PR {
  let E = (F.x + F.w) * 0.5; let Fm = (F.x - F.w) * 0.5; let G = (F.z + F.y) * 0.5; let Hh = (F.z - F.y) * 0.5;
  let Qq = sqrt(E * E + Hh * Hh); let Rr = sqrt(Fm * Fm + G * G);
  let s1 = max(Qq + Rr, 1e-3); let s2 = max(Qq - Rr, 1e-3);
  var l1 = log(s1); var l2 = log(s2);
  let hm = (l1 - l2) * 0.5; let dn = abs(hm) * 1.41421356;
  let lim = ysl * 0.81649658 / (2.0 * u.mu);
  if (dn <= lim || u.mu <= 0.0) { return PR(F, 0.0); }
  let a1 = atan2(G, Fm); let a2 = atan2(Hh, E); let th = (a2 - a1) * 0.5; let ph = (a2 + a1) * 0.5;
  let k2 = lim / dn; let mean = (l1 + l2) * 0.5;
  l1 = mean + hm * k2; l2 = mean - hm * k2;
  return PR(mm(mm(rotm(ph), vec4<f32>(exp(l1), 0.0, 0.0, exp(l2))), rotm(th)), (dn - lim) * 0.81649658);
}
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
fn mm(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {   // 2×2 행렬 곱 (행 우선 a00 a01 a10 a11)
  return vec4<f32>(a.x * b.x + a.y * b.z, a.x * b.y + a.y * b.w, a.z * b.x + a.w * b.z, a.z * b.y + a.w * b.w);
}
fn rotm(t: f32) -> vec4<f32> { let c = cos(t); let s = sin(t); return vec4<f32>(c, -s, s, c); }
fn pmass(m: i32) -> f32 { return MT(m, 0).y / 7.85; }
fn alive(k: u32) -> bool { return ms[k * 6u + 3u].w > 0.5 && ms[k * 6u + 3u].w < 1.5; }
fn pinned_i(i: u32) -> bool { return (ri(st[i * 8u + 2u].y) & F_PIN) != 0; }
// 닻 입자(목록 덩어리 번호의 맨 위 비트): 큰 구조에서 맞는 자리 둘레만 판으로 바꿀 때, 그 둘레 고리의 강체 입자.
// 판 계산에서는 고정 입자처럼 붙잡아 주지만 판 입자가 되지 않고(F_LSM 없음) 판 계산이 그 입자를 쓰지도 않는다 (강체가 그대로 움직임)
const AB: u32 = 0x80000000u;
fn anch(k: u32) -> bool { return (lst[k].y & AB) != 0u; }
// 둘레만 바꾼 판 입자(다음 비트): 고정(핀)을 풀고 바깥 닻 고리가 붙잡는다 (통째로 고정한 구조도 맞은 자리는 휘게)
const UB: u32 = 0x40000000u;
const GM: u32 = 0x3fffffffu;
fn pinned(k: u32) -> bool { return anch(k) || pinned_i(lst[k].x); }

// 세부 단계 시작: 새 입자 받아들이기, 되돌리기, 시작 속도(phys가 바꾼 몫 + 접촉 충격량)
fn begin(k: u32) {
  let e = lst[k]; let i = e.x; let o = i * 8u;
  var s3 = ms[k * 6u + 3u];
  let Q = st[o + 1u]; let R = st[o + 2u]; let P = st[o]; let S = st[o + 7u];
  if (s3.w < 0.5) {   // 새로: 덩어리가 그대로면 판 입자로
    // 닻은 남은 강체(다른 덩어리 번호) 입자다: 목록의 번호는 판 쪽 덩어리라 번호는 안 맞춘다
    if (Q.x < 0.5 || ((e.y & AB) == 0u && abs(R.x - f32(e.y & GM)) > 0.5) || (ri(R.y) & F_BROKEN) != 0) { ms[k * 6u + 3u] = vec4<f32>(0.0, 0.0, 0.0, 2.0); return; }
    if ((e.y & AB) == 0u) { var f = ri(R.y) | F_LSM; if ((e.y & UB) != 0u) { f &= ~F_PIN; } st[o + 2u] = vec4<f32>(R.x, f32(f), R.zw); }
    ms[k * 6u] = vec4<f32>(1.0, 0.0, 0.0, 1.0); ms[k * 6u + 1u] = vec4<f32>(0.0);
    ms[k * 6u + 2u] = vec4<f32>(P.xy, P.zw * u.vs);
    ms[k * 6u + 3u] = vec4<f32>(P.zw, 0.0, 1.0); ms[k * 6u + 4u] = vec4<f32>(P.xy, 0.0, 0.0);
    let sp = ms[k * 6u + 5u]; ms[k * 6u + 5u] = vec4<f32>(P.xy, sp.zw);
    return;
  }
  if (s3.w > 2.5) {   // 되돌리기: 덩어리 강체로 (지금 모양을 쉼 자세로)
    if ((ri(R.y) & F_LSM) != 0 && !anch(k)) { st[o + 2u] = vec4<f32>(R.x, f32(ri(R.y) & ~F_LSM), R.zw); st[o + 7u] = vec4<f32>(P.xy, 0.0, 0.0); }
    ms[k * 6u + 3u] = vec4<f32>(0.0, 0.0, 0.0, 2.0); return;
  }
  if (s3.w > 1.5) { return; }
  if (anch(k)) {   // 닻: 강체 입자가 지금 있는 자리에 멈춘 고정점으로 (덩어리 번호가 바뀌었거나 사라지면 뺀다)
    if (Q.x < 0.5 || (ri(R.y) & F_LSM) != 0) { ms[k * 6u + 3u] = vec4<f32>(s3.xyz, 2.0); return; }
    ms[k * 6u + 2u] = vec4<f32>(P.xy, 0.0, 0.0); ms[k * 6u + 4u] = vec4<f32>(P.xy, 0.0, 0.0); return;
  }
  if (Q.x < 0.5 || (ri(R.y) & F_LSM) == 0 || (ri(R.y) & F_BROKEN) != 0) { ms[k * 6u + 3u] = vec4<f32>(s3.xyz, 2.0); return; }
  let dbg = u32(u.q2);
  var v = ms[k * 6u + 2u].zw;
  if ((dbg & 1u) == 0u) { v += (P.zw - s3.xy) * u.vs; }
  if (!pinned(k)) { if ((dbg & 2u) == 0u) { v += S.zw / max(MT(ri(Q.x), 0).y, 1e-3) * u.vs; } } else { v = vec2<f32>(0.0); }
  // 깨어 있음: 맞닿은 충격량이 있거나 지난 끝 속도가 u.q1(칸/초)보다 빠르면
  if (!pinned(k) && (dot(S.zw, S.zw) > 1e-12 || length(ms[k * 6u + 2u].zw) > u.q1)) { awake = 1u; }
  ms[k * 6u + 2u] = vec4<f32>(P.xy, v);
  ms[k * 6u + 4u] = vec4<f32>(P.xy, 0.0, 0.0);
}

fn gidx(n: vec2<i32>) -> i32 { if (n.x < 0 || n.y < 0 || n.x >= W || n.y >= H) { return -1; } return n.y * W + n.x; }

fn p2g(k: u32, sv: u32) {
  if (!alive(k)) { return; }
  let i = lst[k].x; let mat = ri(st[i * 8u + 1u].x); let pin = pinned(k);
  let F = ms[k * 6u]; let C = ms[k * 6u + 1u]; let xv = ms[k * 6u + 2u];
  let x = xv.xy; let v = xv.zw;
  // Hencky 응력 (Kirchhoff τ / ρ): F = U Σ Vᵀ, τ = U (2μ lnΣ + λ tr lnΣ) Uᵀ
  let E = (F.x + F.w) * 0.5; let Fm = (F.x - F.w) * 0.5; let G = (F.z + F.y) * 0.5; let Hh = (F.z - F.y) * 0.5;
  let Qq = sqrt(E * E + Hh * Hh); let Rr = sqrt(Fm * Fm + G * G);
  let s1 = max(Qq + Rr, 1e-3); let s2 = max(Qq - Rr, 1e-3);
  let ph = (atan2(Hh, E) + atan2(G, Fm)) * 0.5;
  let l1 = log(s1); let l2 = log(s2); let tr = l1 + l2;
  let t1 = 2.0 * u.mu * l1 + u.la * tr; let t2 = 2.0 * u.mu * l2 + u.la * tr;
  let U = rotm(ph);
  let tau = mm(mm(U, vec4<f32>(t1, 0.0, 0.0, t2)), vec4<f32>(U.x, U.z, U.y, U.w));
  var mp = pmass(mat); var aff = C - tau * (4.0 * u.dti);
  if (pin) { aff = vec4<f32>(0.0); }
  let base = vec2<i32>(floor(x - 0.5)); let fx = x - vec2<f32>(base);
  let w0 = 0.5 * (1.5 - fx) * (1.5 - fx); let w1 = 0.75 - (fx - 1.0) * (fx - 1.0); let w2 = 0.5 * (fx - 0.5) * (fx - 0.5);
  for (var a = 0; a < 3; a++) { for (var b = 0; b < 3; b++) {
    let n = base + vec2<i32>(a, b); let gi = gidx(n); if (gi < 0) { continue; }
    let wa = select(select(w2.x, w1.x, a == 1), w0.x, a == 0); let wb = select(select(w2.y, w1.y, b == 1), w0.y, b == 0); let w = wa * wb;
    let dp = vec2<f32>(n) - x;
    let mv = w * mp * (v + vec2<f32>(aff.x * dp.x + aff.y * dp.y, aff.z * dp.x + aff.w * dp.y));
    let g4 = u32(gi) * 4u;
    atomicAdd(&gr[g4], i32(round(w * mp * MSC)));
    atomicAdd(&gr[g4 + 1u], i32(round(mv.x * PSC))); atomicAdd(&gr[g4 + 2u], i32(round(mv.y * PSC)));
    if (pin) { atomicAdd(&gr[g4 + 3u], i32(round(w * MSC))); }
    if (atomicExchange(&stp[gi], sv) != sv) { let c = atomicAdd(&ctr[0], 1u); nl[c] = u32(gi); }
  } }
}

fn gupd(c: u32) {
  let gi = nl[c]; let g4 = gi * 4u;
  let m = f32(atomicLoad(&gr[g4])) / MSC;
  var v = vec2<f32>(0.0);
  if (m > 1e-6) { v = vec2<f32>(f32(atomicLoad(&gr[g4 + 1u])), f32(atomicLoad(&gr[g4 + 2u]))) / PSC / m; }
  // 고정 입자가 많이 걸친 마디는 멈춘다 (닻)
  if (f32(atomicLoad(&gr[g4 + 3u])) / MSC > u.pinf * max(m, 1e-6)) { v = vec2<f32>(0.0); }
  atomicStore(&gr[g4 + 1u], bitcast<i32>(v.x)); atomicStore(&gr[g4 + 2u], bitcast<i32>(v.y));
}

fn g2p(k: u32) {
  if (!alive(k)) { return; }
  let i = lst[k].x; let o = i * 8u; let mat = ri(st[o + 1u].x);
  let xv = ms[k * 6u + 2u]; let x = xv.xy;
  if (pinned(k)) { ms[k * 6u + 2u] = vec4<f32>(x, 0.0, 0.0); ms[k * 6u + 1u] = vec4<f32>(0.0); return; }
  let base = vec2<i32>(floor(x - 0.5)); let fx = x - vec2<f32>(base);
  let w0 = 0.5 * (1.5 - fx) * (1.5 - fx); let w1 = 0.75 - (fx - 1.0) * (fx - 1.0); let w2 = 0.5 * (fx - 0.5) * (fx - 0.5);
  var v = vec2<f32>(0.0); var B = vec4<f32>(0.0);
  for (var a = 0; a < 3; a++) { for (var b = 0; b < 3; b++) {
    let n = base + vec2<i32>(a, b); let gi = gidx(n); if (gi < 0) { continue; }
    let wa = select(select(w2.x, w1.x, a == 1), w0.x, a == 0); let wb = select(select(w2.y, w1.y, b == 1), w0.y, b == 0); let w = wa * wb;
    let g4 = u32(gi) * 4u;
    let gv = vec2<f32>(bitcast<f32>(atomicLoad(&gr[g4 + 1u])), bitcast<f32>(atomicLoad(&gr[g4 + 2u])));
    let dp = vec2<f32>(n) - x;
    v += w * gv; B += w * vec4<f32>(gv.x * dp.x, gv.x * dp.y, gv.y * dp.x, gv.y * dp.y);
  } }
  let C = B * 4.0;
  var F = mm(vec4<f32>(1.0, 0.0, 0.0, 1.0) + C * u.dti, ms[k * 6u]);
  // 소성: 로그 변형률의 편차 성분이 항복을 넘으면 되돌린다 (von Mises, 2D 평면 변형)
  var s3 = ms[k * 6u + 3u];
  let E = (F.x + F.w) * 0.5; let Fm = (F.x - F.w) * 0.5; let G = (F.z + F.y) * 0.5; let Hh = (F.z - F.y) * 0.5;
  let Qq = sqrt(E * E + Hh * Hh); let Rr = sqrt(Fm * Fm + G * G);
  let s1 = max(Qq + Rr, 1e-3); let s2 = max(Qq - Rr, 1e-3);
  let a1 = atan2(G, Fm); let a2 = atan2(Hh, E); let th = (a2 - a1) * 0.5; let ph = (a2 + a1) * 0.5;
  var l1 = log(s1); var l2 = log(s2);
  let m1 = MT(mat, 1); let ysl = u.ys * m1.x / 0.27;   // 항복(τ/ρ, (칸/초)²)
  let hm = (l1 - l2) * 0.5; let dn = abs(hm) * 1.41421356;   // 편차 크기 ‖ε_dev‖
  let lim = ysl * 0.81649658 / (2.0 * u.mu);
  if (dn > lim && u.mu > 0.0) {
    let dg = dn - lim; let k2 = lim / dn; let mean = (l1 + l2) * 0.5;
    l1 = mean + hm * k2; l2 = mean - hm * k2;
    F = mm(mm(rotm(ph), vec4<f32>(exp(l1), 0.0, 0.0, exp(l2))), rotm(th));
    s3.z += dg * 0.81649658;
    // 소성 일 → 열 (J): τ_y × Δγ × 부피. 강철 한 칸 열용량 3.9 J/K (질량 비례)
    let W = ysl * dg * 0.81649658 * MT(mat, 0).y * 1e-3 * u.vol;
    let Q = st[o + 1u]; st[o + 1u] = vec4<f32>(Q.x, Q.y + u.heat * W / (3.9 * pmass(mat)), Q.zw);
  }
  var sp = ms[k * 6u + 5u]; let su = support(x, v, &sp); ms[k * 6u + 5u] = sp; v = su.xy;
  if (su.z > 0.0) { let Q = st[o + 1u]; st[o + 1u] = vec4<f32>(Q.x, Q.y + u.heat * su.z * 7.85e-3 * u.vol / 3.9, Q.zw); }
  ms[k * 6u] = F; ms[k * 6u + 1u] = C; ms[k * 6u + 3u] = s3;
  ms[k * 6u + 2u] = vec4<f32>(x + v * u.dti, v);
}

// 깊이 방향 받침 (mpm.rs set_support): 쉼 자리 sp.xy 쪽으로 κ·d 가속, |d|가 w_y를 넘으면 쉼 자리가 따라온다(소성). 돌려주는 값 = (새 속도, 소성 일 (칸/초)² 단위 질량당)
fn support(x: vec2<f32>, v: vec2<f32>, sp: ptr<function, vec4<f32>>) -> vec3<f32> {
  if ((*sp).z <= 0.0) { return vec3<f32>(v, 0.0); }
  var d = x - (*sp).xy; let l = length(d); var w = 0.0;
  if (l > (*sp).w) { let r = (*sp).xy + d * ((l - (*sp).w) / l); (*sp) = vec4<f32>(r, (*sp).zw); w = (*sp).z * (*sp).w * (l - (*sp).w); d = x - r; }
  return vec3<f32>(v - (*sp).z * d * u.dti, w);
}

fn gclr(c: u32) { let g4 = nl[c] * 4u; atomicStore(&gr[g4], 0); atomicStore(&gr[g4 + 1u], 0); atomicStore(&gr[g4 + 2u], 0); atomicStore(&gr[g4 + 3u], 0); }

// 세부 단계 끝: 옮긴 거리 ÷ 세부 단계 시간을 속도로 적는다. 찢어진 입자는 판에서 뗀다
fn finish(k: u32) {
  if (!alive(k) || anch(k)) { return; }
  let i = lst[k].x; let o = i * 8u;
  let xv = ms[k * 6u + 2u]; let x0 = ms[k * 6u + 4u].xy; var s3 = ms[k * 6u + 3u];
  let P = st[o]; let pin = pinned(k);
  var vw = (xv.xy - x0) / max(u.sdt, 1e-6);
  if (pin) { vw = vec2<f32>(0.0); }
  if (s3.z > u.fail && !pin) {
    // 찢어짐: 끝 속도로 떨어져 나간다 (결합은 phys가 그대로 본다)
    let R = st[o + 2u];
    st[o + 2u] = vec4<f32>(0.0, f32(ri(R.y) & ~F_LSM), R.zw); st[o + 7u] = vec4<f32>(P.xy, 0.0, 0.0);
    st[o] = vec4<f32>(P.xy, xv.zw / u.vs);
    ms[k * 6u + 3u] = vec4<f32>(s3.xyz, 2.0); return;
  }
  st[o] = vec4<f32>(P.xy, vw);
  let S = st[o + 7u]; if (!pin) { st[o + 7u] = vec4<f32>(S.xy, 0.0, 0.0); }
  ms[k * 6u + 3u] = vec4<f32>(vw, s3.zw);
}

@compute @workgroup_size(256)
fn step(@builtin(local_invocation_index) t: u32) {
  if (t == 0u) { awake = 0u; }
  workgroupBarrier();
  for (var k = t; k < u.n; k += NT) { begin(k); }
  storageBarrier(); workgroupBarrier();
  // 판이 모두 가만히 있고 아무것도 안 닿았으면 이번 세부 단계는 풀지 않고 멈춰 둔다 (중력은 판이 버틴다고 보고 버림)
  let go = workgroupUniformLoad(&awake);
  let iters = select(0u, u.iters, go != 0u);
  if (go == 0u) { for (var k = t; k < u.n; k += NT) { if (alive(k)) { let x = ms[k * 6u + 2u]; ms[k * 6u + 2u] = vec4<f32>(x.xy, 0.0, 0.0); } } }
  storageBarrier(); workgroupBarrier();
  // 창 크기: 깨어 있는 입자들의 바운딩 박스 + 3칸
  // 판 둘레 창: 판 입자 모두의 바운딩 박스 + 3칸. 공유 메모리에 안 들어가면(뜯겨 날아간 조각 등) 고정 입자 바운딩 박스를 들어가는 만큼 넓혀 쓰고,
  // 창 밖으로 나간 입자는 이번 세부 단계 동안 그냥 날아간다(속도 그대로). 다음 읽기에 엔진이 고정과 끊긴 조각을 강체로 돌린다
  if (t < 2u) { atomicStore(&bbx[t * 4u], 1 << 30); atomicStore(&bbx[t * 4u + 1u], 1 << 30); atomicStore(&bbx[t * 4u + 2u], -(1 << 30)); atomicStore(&bbx[t * 4u + 3u], -(1 << 30)); }
  workgroupBarrier();
  for (var k = t; k < u.n; k += NT) { if (alive(k)) {
    let x = vec2<i32>(floor(ms[k * 6u + 2u].xy)); atomicMin(&bbx[0], x.x); atomicMin(&bbx[1], x.y); atomicMax(&bbx[2], x.x); atomicMax(&bbx[3], x.y);
    if (pinned(k)) { atomicMin(&bbx[4], x.x); atomicMin(&bbx[5], x.y); atomicMax(&bbx[6], x.x); atomicMax(&bbx[7], x.y); }
  } }
  workgroupBarrier();
  if (t == 0u) {
    var a = vec4<i32>(atomicLoad(&bbx[0]) - 3, atomicLoad(&bbx[1]) - 3, atomicLoad(&bbx[2]) + 4, atomicLoad(&bbx[3]) + 4);
    var ok = u.n <= NT * PPT && u.q3 < 0.5 && a.z > a.x && a.w > a.y;
    if (ok && u32((a.z - a.x) * (a.w - a.y)) > NW) {
      let pb = vec4<i32>(atomicLoad(&bbx[4]), atomicLoad(&bbx[5]), atomicLoad(&bbx[6]), atomicLoad(&bbx[7]));
      ok = pb.z >= pb.x;
      var m = 40;
      loop { let b = vec4<i32>(max(pb.x - m, a.x), max(pb.y - m, a.y), min(pb.z + m + 1, a.z), min(pb.w + m + 1, a.w));
        if (u32((b.z - b.x) * (b.w - b.y)) <= NW || m <= 3) { a = b; break; } m -= 1; }
      ok = ok && u32((a.z - a.x) * (a.w - a.y)) <= NW;
    }
    win = a; fit = select(0u, 1u, ok);
  }
  let fast = workgroupUniformLoad(&fit);
  if (t == 0u && iters > 0u) { atomicAdd(&ctr[select(3u, 2u, fast != 0u)], 1u); atomicAdd(&ctr[4u], iters); }
  if (fast != 0u && iters > 0u) {
    let wv = win;
    let org = wv.xy; let ww = wv.z - wv.x; let wh = wv.w - wv.y;
    let nw = u32(ww * wh);
    for (var c = t; c < nw; c += NT) { atomicStore(&sgm[c], 0); atomicStore(&sgx[c], 0); atomicStore(&sgy[c], 0); }
    var rF: array<vec4<f32>, PPT>; var rC: array<vec4<f32>, PPT>; var rX: array<vec4<f32>, PPT>; var rE: array<f32, PPT>;
    var rS: array<vec4<f32>, PPT>; var rM: array<f32, PPT>; var rY: array<f32, PPT>; var rP: array<bool, PPT>; var rA: array<bool, PPT>; var rH: array<f32, PPT>;
    for (var j = 0u; j < PPT; j++) {
      let k = t + j * NT; rA[j] = k < u.n && alive(k); rH[j] = 0.0;
      if (rA[j]) {
        let i = lst[k].x; let mat = ri(st[i * 8u + 1u].x);
        rF[j] = ms[k * 6u]; rS[j] = ms[k * 6u + 5u]; rC[j] = ms[k * 6u + 1u]; rX[j] = ms[k * 6u + 2u]; rE[j] = ms[k * 6u + 3u].z;
        rM[j] = pmass(mat); rY[j] = u.ys * MT(mat, 1).x / 0.27; rP[j] = pinned(k);
      }
    }
    workgroupBarrier();
    for (var it = 0u; it < iters; it++) {
      for (var j = 0u; j < PPT; j++) { if (rA[j]) {
        let x = rX[j].xy; let v = rX[j].zw; let pin = rP[j];
        let lb = vec2<i32>(floor(x - 0.5)) - org; if (lb.x < 0 || lb.y < 0 || lb.x + 3 > ww || lb.y + 3 > wh) { continue; }
        var aff = rC[j] - kstress(rF[j]) * (4.0 * u.dti); var mp = rM[j];
        if (pin) { aff = vec4<f32>(0.0); mp *= PINW; }
        let vv = select(v, vec2<f32>(0.0), pin);
        let base = vec2<i32>(floor(x - 0.5)); let fx = x - vec2<f32>(base);
        for (var a = 0; a < 3; a++) { for (var b = 0; b < 3; b++) {
          let l = base + vec2<i32>(a, b) - org; if (l.x < 0 || l.y < 0 || l.x >= ww || l.y >= wh) { continue; }
          let w = wt(fx, a, b); let dp = vec2<f32>(base + vec2<i32>(a, b)) - x; let li = u32(l.y * ww + l.x);
          let mv = w * mp * (vv + vec2<f32>(aff.x * dp.x + aff.y * dp.y, aff.z * dp.x + aff.w * dp.y));
          atomicAdd(&sgm[li], i32(round(w * mp * MSC)));
          atomicAdd(&sgx[li], i32(round(mv.x * PSC))); atomicAdd(&sgy[li], i32(round(mv.y * PSC)));
        } }
      } }
      workgroupBarrier();
      for (var c = t; c < nw; c += NT) {
        let m = f32(atomicLoad(&sgm[c])) / MSC; var v = vec2<f32>(0.0);
        if (m > 1e-6) { v = vec2<f32>(f32(atomicLoad(&sgx[c])), f32(atomicLoad(&sgy[c]))) / PSC / m; }
        atomicStore(&sgx[c], bitcast<i32>(v.x)); atomicStore(&sgy[c], bitcast<i32>(v.y));
      }
      workgroupBarrier();
      for (var j = 0u; j < PPT; j++) { if (rA[j]) {
        let x = rX[j].xy;
        if (rP[j]) { rX[j] = vec4<f32>(x, 0.0, 0.0); rC[j] = vec4<f32>(0.0); continue; }
        let lb = vec2<i32>(floor(x - 0.5)) - org; if (lb.x < 0 || lb.y < 0 || lb.x + 3 > ww || lb.y + 3 > wh) { rX[j] = vec4<f32>(x + rX[j].zw * u.dti, rX[j].zw); rC[j] = vec4<f32>(0.0); continue; }
        let base = vec2<i32>(floor(x - 0.5)); let fx = x - vec2<f32>(base);
        var v = vec2<f32>(0.0); var B = vec4<f32>(0.0);
        for (var a = 0; a < 3; a++) { for (var b = 0; b < 3; b++) {
          let l = base + vec2<i32>(a, b) - org; if (l.x < 0 || l.y < 0 || l.x >= ww || l.y >= wh) { continue; }
          let w = wt(fx, a, b); let dp = vec2<f32>(base + vec2<i32>(a, b)) - x; let li = u32(l.y * ww + l.x);
          let gv = vec2<f32>(bitcast<f32>(atomicLoad(&sgx[li])), bitcast<f32>(atomicLoad(&sgy[li])));
          v += w * gv; B += w * vec4<f32>(gv.x * dp.x, gv.x * dp.y, gv.y * dp.x, gv.y * dp.y);
        } }
        let C = B * 4.0;
        var F = mm(vec4<f32>(1.0, 0.0, 0.0, 1.0) + C * u.dti, rF[j]);
        let pf = plastic(F, rY[j]);
        if (pf.dg > 0.0) { rE[j] += pf.dg; rH[j] += rY[j] * pf.dg * rM[j] * 7.85e-3 * u.vol; F = pf.F; }
        var sp = rS[j]; let su = support(x, v, &sp); rS[j] = sp; v = su.xy; rH[j] += su.z * rM[j] * 7.85e-3 * u.vol;
        rF[j] = F; rC[j] = C; rX[j] = vec4<f32>(x + v * u.dti, v);
      } }
      workgroupBarrier();
      for (var c = t; c < nw; c += NT) { atomicStore(&sgm[c], 0); atomicStore(&sgx[c], 0); atomicStore(&sgy[c], 0); }
      workgroupBarrier();
    }
    for (var j = 0u; j < PPT; j++) { if (rA[j]) {
      let k = t + j * NT; let i = lst[k].x; let o = i * 8u;
      ms[k * 6u] = rF[j]; ms[k * 6u + 5u] = rS[j]; ms[k * 6u + 1u] = rC[j]; ms[k * 6u + 2u] = rX[j]; let s3 = ms[k * 6u + 3u]; ms[k * 6u + 3u] = vec4<f32>(s3.xy, rE[j], s3.w);
      if (rH[j] > 0.0) { let Q = st[o + 1u]; st[o + 1u] = vec4<f32>(Q.x, Q.y + u.heat * rH[j] / (3.9 * rM[j]), Q.zw); }
    } }
    storageBarrier(); workgroupBarrier();
    for (var k = t; k < u.n; k += NT) { finish(k); }
    return;
  }
  // 마디 표시: 세부 단계마다 이어지는 수 (ctr[1])에서 작은 단계마다 하나씩
  let sb = atomicLoad(&ctr[1]);
  storageBarrier(); workgroupBarrier();
  if (t == 0u) { atomicStore(&ctr[1], sb + u.iters + 1u); }
  for (var it = 0u; it < iters; it++) {
    for (var k = t; k < u.n; k += NT) { p2g(k, sb + it + 1u); }
    storageBarrier(); workgroupBarrier();
    let nn = atomicLoad(&ctr[0]);
    for (var c = t; c < nn; c += NT) { gupd(c); }
    storageBarrier(); workgroupBarrier();
    for (var k = t; k < u.n; k += NT) { g2p(k); }
    storageBarrier(); workgroupBarrier();
    for (var c = t; c < nn; c += NT) { gclr(c); }
    storageBarrier(); workgroupBarrier();
    if (t == 0u) { atomicStore(&ctr[0], 0u); }
    storageBarrier(); workgroupBarrier();
  }
  for (var k = t; k < u.n; k += NT) { finish(k); }
}
