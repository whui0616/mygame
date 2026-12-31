// 잠자기 판정 (phys.wgsl 바로 앞, 세부단계마다): 깨어 있는 입자 번호만 목록(lst)에 모은다. phys는 이 목록만 계산하고,
// 잠든 입자는 엔진이 A→B 버퍼 복사로 그대로 넘긴다. struct PU는 엔진이 phys.wgsl에서 떼어 앞에 붙인다.
// 잠드는 조건: 고체·가루가 QUIET_N 단계 연속 변화가 없었고(phys가 센다), 멈춰 있고, 주변 온도이고, 전기가 없고,
// 둘레 4×4칸 구역들(가로세로 12칸)에 WAKE_W 단계 안에 움직임·변화가 없고, 그 자리 공기 온도가 같고, 바람·폭풍·방사선·도구·발사·잡기가 닿지 않음.
// 잠든 입자끼리는 힘도 열도 주고받지 않는 평형이라 건너뛰어도 같은 시간 흐름이다.
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> cur: array<vec4<f32>>;
@group(0) @binding(2) var tNuc: texture_2d<f32>;
@group(0) @binding(3) var tAir: texture_2d<f32>;
@group(0) @binding(4) var tBlast: texture_2d<f32>;
@group(0) @binding(5) var sLin: sampler;
@group(0) @binding(6) var<uniform> u: PU;
@group(0) @binding(7) var<storage, read_write> slp: array<u32>;
@group(0) @binding(8) var<storage, read_write> lst: array<atomic<u32>>;
// 공기 온도 (airtemp.rs): 칸(4×4)마다 (온도 °C, 열용량). 공기가 입자와 온도가 다르면 열을 주고받으니 깨어 있어야 한다
@group(0) @binding(9) var<storage, read> airTC: array<vec2<f32>>;
// 잠든(계산하지 않는) 입자는 여기서 A→B로 옮긴다. 깨어 있는 입자는 phys가 B에 쓴다
@group(0) @binding(10) var<storage, read_write> nxt: array<vec4<f32>>;
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
// 화약 가스 입자 질량 g: 고폭약 생성 가스(aux = 1000 + 폭약 재질)는 그 폭약 질량, 아니면 흑색 화약 가스
fn pgMassA(aux: f32) -> f32 { let o = ri(aux) - 1000; if (o > 0 && o < NM) { return MT(o, 0).y; } return MT(M_PGAS, 0).y; }
fn smp(t: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> { return textureSampleLevel(t, sLin, uv, 0.0); }
fn nucMat(m: i32, aux: f32) -> i32 { if ((m == M_MOLTEN || m == M_VAPOR) && aux > 0.5 && aux < 999.0) { return ri(aux); } return m; }
fn mark(p: vec2<f32>) { slp[blk(p)] = u32(u.step); }
fn areaQuiet(p: vec2<f32>) -> bool {
  let c = clamp(vec2<i32>(floor(p)) / SB, vec2<i32>(0), vec2<i32>(BW - 1, BH - 1));
  let st = u32(u.step);
  for (var dy = -1; dy <= 1; dy++) { for (var dx = -1; dx <= 1; dx++) {
    let b = c + vec2<i32>(dx, dy); if (b.x < 0 || b.y < 0 || b.x >= BW || b.y >= BH) { continue; }
    if (st - slp[b.y * BW + b.x] <= WAKE_W) { return false; }
  } }
  return true;
}
fn decide(i: i32) -> bool {
  let o = i * 8;
  let Q = cur[o + 1]; let mat = ri(Q.x); let qi = SLP_Q0 + i; let q = slp[qi];
  if (mat == 0) { if (q == SLP_DIED) { mark(cur[o].xy); } if (q != 0u) { slp[qi] = 0u; } return false; }
  if (mat == M_PHOTON) { return false; }   // 빛 입자는 fx.wgsl이 움직인다
  if (mat == M_PGAS) { mark(cur[o].xy); return true; }   // 화약 가스는 늘 깨어 있고 둘레(포탄·포신)도 깨운다
  let P = cur[o]; let R = cur[o + 2];
  let kind = ri(MT(mat, 0).x); let fl = ri(R.y);
  var awake = true;
  // 최근에 변한 입자는 둘레 구역을 깨운다. 다만 주변 온도의 기체(식은 연기·증기)는 고체·액체에 열도 힘도 거의 주지 않으니 깨우지 않는다
  let coolGas = kind == 4 && abs(Q.y - AMB) < 1.0;
  if (q < QUIET_N && !coolGas) { mark(P.xy); }
  if (q < select(QUIET_N, QUIET_LIQ, kind == 3)) { }
  else if (sleepableMat(mat, kind, MT(nucMat(mat, Q.w), 9), MT(mat, 10).y) && u.freeze < 0.5 && u.nosleep < 0.5 && (fl & ~(F_PIN | F_BROKEN)) == 0
      && length(P.zw) < VSLP && abs(Q.y - AMB) < 0.5 && abs(R.z) < 1e-4
      && u.launch == 0 && u.grabIdx < 0 && u.nrel == 0 && (u.tool == 0 || distance(P.xy, u.tp) > u.tr + 3.0) && (u.trectOn == 0 || u.trectOn >= 2)) {
    let uv = P.xy / vec2<f32>(f32(W), f32(H));
    let bf = smp(tBlast, uv); let nu = smp(tNuc, uv); let ai = smp(tAir, uv);
    let ac = clamp(vec2<i32>(floor(P.xy / 4.0)), vec2<i32>(0), vec2<i32>(W / 4 - 1, H / 4 - 1));
    let Ta = airTC[ac.y * (W / 4) + ac.x].x;
    if (abs(Ta - Q.y) <= 0.05 && dot(bf, bf) < 1e-12 && nu.x + nu.y + nu.w < 1e-6 && length(ai.xy) < 0.002 && abs(ai.z) < 0.05 && areaQuiet(P.xy)) { awake = false; }
  }
  // HEAT_RING: 장갑이 둘레 열을 맡겨 둔 입자는 깨워야 phys가 받는다 (잠든 채면 그 열이 사라짐)
  if (HEAT_RING && !awake && atomicLoad(&lst[LST_HACC + u32(i)]) != 0u) { awake = true; mark(P.xy); }
  // 닻(고정 입자)은 자기 덩어리가 깨어 있으면 같이 깬다: 닻 하중(덩어리가 받은 운동량)은 닻 입자의 phys가 세는데, 맞은 자리에서 먼
  // 판 끝의 닻이 잠들어 있으면 하중을 한 번도 세지 않아 아무리 세게 쳐도 핀이 풀리지 않았다 (지난 단계 표시를 본다: 이번 단계 표시는 순서가 정해지지 않음)
  // 강체 덩어리는 통째로 깨어 있는다(GROUP_WAKE): 일부만 잠들면 형상 맞춤이 어긋나 쌓인 더미가 안 잠들 때보다 2~3배 떨려 영영 잠들지 못했다.
  // 닻 깨움·덩어리 깨움만으로 깬 입자는 둘레 구역 표시와 덩어리 표시(아래)를 새로 하지 않는다: 하면 "덩어리 깸 → 닻 깸·구역 표시 → 둘레가 다 깸 →
  // 덩어리 깸" 고리가 되어 멈춘 고정 블록·고정 판이 영영 잠들지 못했다 (s:range 깨어 있는 입자 7.6천 → 2.3천). PIN_WAKE_LOOP=1이면 예전처럼
  var pinOnly = false;
  if (!awake && ((fl & F_PIN) != 0 || (GROUP_WAKE && (fl & F_BROKEN) == 0)) && kind == 1 && R.x > 0.5 && u32(u.step) - slp[SLP_G0 + gIdx(R.x)] <= 1u) { awake = true; pinOnly = !PIN_WAKE_LOOP; if (PIN_WAKE_LOOP) { mark(P.xy); } }
  // 깨어 있는 고체가 있는 덩어리만 이번 단계에 덩어리 합(gsum)을 낸다
  if (awake && !pinOnly && kind == 1 && R.x > 0.5 && (fl & F_BROKEN) == 0) { slp[SLP_G0 + gIdx(R.x)] = u32(u.step); }
  return awake;
}
var<workgroup> wn: atomic<u32>;
var<workgroup> wbase: u32;
var<workgroup> wh: atomic<u32>;   // AWAKE_SORT: 이 워크그룹의 어려운 입자 수
var<workgroup> whb: u32;
var<workgroup> wpt: atomic<u32>; var<workgroup> wpo: atomic<u32>; var<workgroup> wpv: atomic<u32>;   // 화약 가스 수, 그중 PG_VCAP을 넘는 수와 최고 (엔진이 비율로 한도를 정한다: propgas.rs vsig_cap)
// AWAKE_SORT: phys에서 오래 걸리는 입자(덩어리에서 풀린 것, 판, 깨진 것, 고체 아닌 것)인지. 덩어리 속 입자는 같은 덩어리 이웃을 건너뛰어 금방 끝난다.
// 그래픽카드는 스레드 수십 개가 발맞춰 돌아, 둘이 섞이면 쉬운 입자도 어려운 입자를 기다린다. 목록 앞에 어려운 것, 뒤에서부터 쉬운 것을 채운다
fn hardP(i: i32) -> bool { let R = cur[i * 8 + 2]; return R.x < 0.5 || (ri(R.y) & (F_BROKEN | F_LSM)) != 0 || ri(MT(ri(cur[i * 8 + 1].x), 0).x) != 1; }
var<workgroup> wv: atomic<u32>;
var<workgroup> wk: array<u32, 128>;
@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
  if (li == 0u) { atomicStore(&wn, 0u); atomicStore(&wh, 0u); atomicStore(&wpt, 0u); atomicStore(&wpo, 0u); atomicStore(&wpv, 0u); atomicStore(&wv, 0u); }
  workgroupBarrier();
  var awake = false;
  if (gid.x < u.count) { awake = decide(i32(gid.x)); }
  // 가장 빠른 속도 (양수 f32 비트는 u32 크기 순서와 같다). 빛 입자는 fx가 움직이니 뺀다. 화약·폭약 연기(F_PSMOKE)도 뺀다: 고체는 gas_block이 막아 주고 부딪쳐 줄 일이 없다
  if (gid.x < u.count) { let o = i32(gid.x) * 8; let m = ri(cur[o + 1].x); if (m != 0 && m != M_PHOTON && (!SOLO_MARCH || (ri(cur[o + 2].y) & F_SOLO) == 0) && !(PSMOKE_NOSPLIT && m == M_SMOKE && (ri(cur[o + 2].y) & F_PSMOKE) != 0) && !(GAS_NOSPLIT && m != M_PGAS && ri(MT(m, 0).x) >= 4)) { var v = length(cur[o].zw);
    // 화약 가스: 압력이 큰 가스가 한 단계에 0.3칸 넘게 밀리지 않을 만큼 세부 단계를 쪼개게 '가상 속도'를 낸다 (propgas.wgsl 상한과 같은 식)
    if (m == M_PGAS) { v = select(0.0, v, (u32(u.pad3) & 2u) != 0u || (HE_GASV && cur[o + 1].w > 1000.5));   // 고폭약 생성 가스는 제 빠르기(수 km/s)로도 쪼갠다
      let pb = cur[o + 5].w * 1e5; if (pb > 0.0) { let s = 1.0 / (60.0 * u.sub); let a1 = 3.0 * PG_A * pb / (pgMassA(cur[o + 1].w) * 1e-3) * s * s / CELL_M; let vp = 0.5 * sqrt(a1 / 0.3); atomicAdd(&wpt, 1u); if (vp > PG_VCAP) { atomicAdd(&wpo, 1u); atomicMax(&wpv, bitcast<u32>(vp)); } v = max(v, min(vp, PG_VCAP)); } } if (v > 0.0) { atomicMax(&wv, bitcast<u32>(v)); } } }
  if (gid.x == 0u) { slp[SLP_STEP] = u32(u.step); }
  wk[li] = select(0u, 1u, awake || gid.x >= u.count);
  let hard = AWAKE_SORT && awake && hardP(i32(gid.x));
  var k = 0u; if (hard) { k = atomicAdd(&wh, 1u); } else if (awake) { k = atomicAdd(&wn, 1u); }
  workgroupBarrier();
  if (li == 0u) { let nh = atomicLoad(&wh); let ne = atomicLoad(&wn); if (AWAKE_SORT) { atomicAdd(&lst[0], nh + ne); whb = atomicAdd(&lst[LST_H], nh); wbase = atomicAdd(&lst[LST_H + 1u], ne); } else { wbase = atomicAdd(&lst[0], ne); } let v = atomicLoad(&wv); if (v > 0u) { atomicMax(&lst[LST_V], v); }
    let pt = atomicLoad(&wpt); if (pt > 0u) { atomicAdd(&lst[LST_V + 89u], pt); let po = atomicLoad(&wpo); if (po > 0u) { atomicAdd(&lst[LST_V + 88u], po); atomicMax(&lst[LST_V + 90u], atomicLoad(&wpv)); } } }
  workgroupBarrier();
  if (hard) { atomicStore(&lst[1u + whb + k], gid.x); } else if (awake) { atomicStore(&lst[select(1u + wbase + k, 262144u - wbase - k, AWAKE_SORT)], gid.x); }
  // 잠든 입자 A→B: 워크그룹 128개 입자(vec4 1024개)를 스레드들이 나란히 이어서 옮긴다 (한 스레드가 자기 입자 8개를 옮기면 메모리 접근이 흩어져 느림)
  let base = (gid.x - li) * 8u;
  for (var c = 0u; c < 8u; c++) { let idx = c * 128u + li; if (wk[idx / 8u] == 0u) { nxt[base + idx] = cur[base + idx]; } }
}
