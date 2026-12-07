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
  if (SLEEP_WHY && kind <= 3 && (SLEEP_G < 0.0 || abs(R.x - SLEEP_G) < 0.5)) { let b = LST_G + 4u; if (q < select(QUIET_N, QUIET_LIQ, kind == 3)) { atomicAdd(&lst[b], 1u); } else if (!(u.launch == 0 && u.grabIdx < 0 && u.nrel == 0 && u.trectOn == 0 && u.freeze < 0.5 && u.nosleep < 0.5)) { atomicAdd(&lst[b + 1u], 1u); } else if (!(length(P.zw) < VSLP && abs(Q.y - AMB) < 0.5 && abs(R.z) < 1e-4 && (fl & ~(F_PIN | F_BROKEN)) == 0)) { atomicAdd(&lst[b + 2u], 1u); } }
  if (q < select(QUIET_N, QUIET_LIQ, kind == 3)) { }
  else if (sleepableMat(mat, kind, MT(nucMat(mat, Q.w), 9), MT(mat, 10).y) && u.freeze < 0.5 && u.nosleep < 0.5 && (fl & ~(F_PIN | F_BROKEN)) == 0
      && length(P.zw) < VSLP && abs(Q.y - AMB) < 0.5 && abs(R.z) < 1e-4
      && u.launch == 0 && u.grabIdx < 0 && u.nrel == 0 && (u.tool == 0 || distance(P.xy, u.tp) > u.tr + 3.0) && u.trectOn == 0) {
    let uv = P.xy / vec2<f32>(f32(W), f32(H));
    let bf = smp(tBlast, uv); let nu = smp(tNuc, uv); let ai = smp(tAir, uv);
    let ac = clamp(vec2<i32>(floor(P.xy / 4.0)), vec2<i32>(0), vec2<i32>(W / 4 - 1, H / 4 - 1));
    let Ta = airTC[ac.y * (W / 4) + ac.x].x;
    if (abs(Ta - Q.y) <= 0.05 && dot(bf, bf) < 1e-12 && nu.x + nu.y + nu.w < 1e-6 && length(ai.xy) < 0.002 && abs(ai.z) < 0.05 && areaQuiet(P.xy)) { awake = false; }
    if (SLEEP_WHY && awake && (SLEEP_G < 0.0 || abs(R.x - SLEEP_G) < 0.5)) { let b = LST_G + 4u;
      if (abs(Ta - Q.y) > 0.05) { atomicAdd(&lst[b + 3u], 1u); } if (dot(bf, bf) >= 1e-12) { atomicAdd(&lst[b + 4u], 1u); } if (nu.x + nu.y + nu.w >= 1e-6) { atomicAdd(&lst[b + 5u], 1u); }
      if (length(ai.xy) >= 0.002) { atomicAdd(&lst[b + 6u], 1u); } if (abs(ai.z) >= 0.05) { atomicAdd(&lst[b + 7u], 1u); } if (!areaQuiet(P.xy)) { atomicAdd(&lst[b + 8u], 1u); } }
  }
  // 닻(고정 입자)은 자기 덩어리가 깨어 있으면 같이 깬다: 닻 하중(덩어리가 받은 운동량)은 닻 입자의 phys가 세는데, 맞은 자리에서 먼
  // 판 끝의 닻이 잠들어 있으면 하중을 한 번도 세지 않아 아무리 세게 쳐도 핀이 풀리지 않았다 (지난 단계 표시를 본다: 이번 단계 표시는 순서가 정해지지 않음)
  // 닻 깨움만으로 깬 입자는 덩어리 표시(아래)를 새로 하지 않는다: 하면 "덩어리 깸 → 닻 깸 → 덩어리 깸" 고리가 되어
  // 멈춘 고정 블록이 영영 잠들지 못했다 (PIN_WAKE_LOOP=1이면 예전처럼)
  var pinOnly = false;
  if (!awake && (fl & F_PIN) != 0 && kind == 1 && R.x > 0.5 && u32(u.step) - slp[SLP_G0 + gIdx(R.x)] <= 1u) { awake = true; pinOnly = !PIN_WAKE_LOOP; if (PIN_WAKE_LOOP) { mark(P.xy); } }
  // 깨어 있는 고체가 있는 덩어리만 이번 단계에 덩어리 합(gsum)을 낸다
  if (awake && !pinOnly && kind == 1 && R.x > 0.5 && (fl & F_BROKEN) == 0) { slp[SLP_G0 + gIdx(R.x)] = u32(u.step); if (atomicLoad(&lst[LST_G]) != u.count) { atomicStore(&lst[LST_G], u.count); } }
  return awake;
}
var<workgroup> wn: atomic<u32>;
var<workgroup> wbase: u32;
var<workgroup> wv: atomic<u32>;
var<workgroup> wk: array<u32, 128>;
@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
  if (li == 0u) { atomicStore(&wn, 0u); atomicStore(&wv, 0u); }
  workgroupBarrier();
  var awake = false;
  if (gid.x < u.count) { awake = decide(i32(gid.x)); }
  // 가장 빠른 속도 (양수 f32 비트는 u32 크기 순서와 같다). 빛 입자는 fx가 움직이니 뺀다
  if (gid.x < u.count) { let o = i32(gid.x) * 8; let m = ri(cur[o + 1].x); if (m != 0 && m != M_PHOTON && (!SOLO_MARCH || (ri(cur[o + 2].y) & F_SOLO) == 0)) { var v = length(cur[o].zw);
    // 화약 가스: 압력이 큰 가스가 한 단계에 0.3칸 넘게 밀리지 않을 만큼 세부 단계를 쪼개게 '가상 속도'를 낸다 (propgas.wgsl 상한과 같은 식)
    if (m == M_PGAS) { v = select(0.0, v, (u32(u.pad3) & 2u) != 0u); let pb = cur[o + 5].w * 1e5; if (pb > 0.0) { let s = 1.0 / (60.0 * u.sub); let a1 = 3.0 * PG_A * pb / (MT(M_PGAS, 0).y * 1e-3) * s * s / CELL_M; v = max(v, 0.5 * sqrt(a1 / 0.3)); } } if (v > 0.0) { atomicMax(&wv, bitcast<u32>(v)); } } }
  if (gid.x == 0u) { slp[SLP_STEP] = u32(u.step); }
  wk[li] = select(0u, 1u, awake || gid.x >= u.count);
  var k = 0u; if (awake) { k = atomicAdd(&wn, 1u); }
  workgroupBarrier();
  if (li == 0u) { wbase = atomicAdd(&lst[0], atomicLoad(&wn)); let v = atomicLoad(&wv); if (v > 0u) { atomicMax(&lst[LST_V], v); } }
  workgroupBarrier();
  if (awake) { atomicStore(&lst[1u + wbase + k], gid.x); }
  // 잠든 입자 A→B: 워크그룹 128개 입자(vec4 1024개)를 스레드들이 나란히 이어서 옮긴다 (한 스레드가 자기 입자 8개를 옮기면 메모리 접근이 흩어져 느림)
  let base = (gid.x - li) * 8u;
  for (var c = 0u; c < 8u; c++) { let idx = c * 128u + li; if (wk[idx / 8u] == 0u) { nxt[base + idx] = cur[base + idx]; } }
}
