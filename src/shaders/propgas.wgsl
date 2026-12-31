// 화약 연소 가스의 압력 (src/propgas.rs). 세부 단계마다 sleep 다음, phys 앞에 돈다.
//
// 가스 입자(M_PGAS) 하나는 화약 한 알갱이(1 cm³)가 타며 낸 가스와 찌꺼기다. 압력은 가스가 실제로 차지한 부피로 정한다:
//   1) clear·mask: 고체·가루·액체 입자가 있는 칸(가스가 못 들어가는 칸)을 표시
//   2) relax·seed: 칸 주인 지도는 단계를 넘어 이어진다. 막히지 않은 칸은 자기와 네 이웃 칸 주인 가운데 가장 가까운 가스 입자를 주인으로 한다.
//      막힌 칸을 넘지 못하므로 포신 속 가스는 포탄 뒤 빈 공간을 빈틈없이 채우고, 열린 곳에서는 한 단계에 한 칸씩 퍼지며 압력이 떨어진다
//   3) vol: 칸 수 = 그 가스의 부피(cm³)
//   4) press: p = nRT/V (이상 기체), 게이지 압력. 단계가 커서 불안정해지지 않게 상한을 둔다
//   5) face: 가스 칸과 고체 칸 사이 면마다 p·A로 고체를 밀고 가스는 반작용을 받는다. 가스끼리는 두 압력 평균으로 서로 민다
//      (닫힌 칸에서는 힘 합이 0, 압력이 다르면 높은 쪽에서 낮은 쪽으로) → 운동량 보존
// phys가 칸 힘(pix)과 가스 입자 힘·부피(pg)를 읽어 가속·연소·단열 팽창을 계산한다.
struct PGU { count: u32, enabled: u32, dt: f32, sub: f32 };
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> cur: array<vec4<f32>>;
@group(0) @binding(2) var<uniform> u: PGU;
// 칸마다 [주인(거리²<<20 | 입자 번호), 막힘 입자 수, 힘 x, 힘 y] (힘은 N × PG_FS 고정소수)
@group(0) @binding(3) var<storage, read_write> pix: array<atomic<u32>>;
// 입자마다 [힘 x, 힘 y, 부피(칸 수), 0] (가스 입자만), 끝에 [켜짐, 이번 단계 가스 수, 장부 3칸, 0, 새 지도, 0]
@group(0) @binding(4) var<storage, read_write> pg: array<atomic<i32>>;
@group(0) @binding(5) var<storage, read_write> pgp: array<f32>;   // 입자마다 이번 단계 가스 게이지 압력 Pa (상한 적용)
@group(0) @binding(7) var<storage, read_write> pown: array<u32>;
@group(0) @binding(8) var<storage, read_write> pgw: array<atomic<i32>>;   // gaswall이 막은 가스 운동량 (화소마다 x, y: g·칸/세부단계 × PGW_S)   // 지난 단계 주인 지도 (넓히기용 복사본)
@group(0) @binding(9) var<storage, read_write> pvs: array<atomic<i32>>;   // PG_RECEDE: 화소를 막은 입자들의 속도 합 (x, y: 칸/세부단계 × PVS)
const PVS: f32 = 2000.0;
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
fn EXp(m: i32, k: i32) -> vec4<f32> { return matT[NM * MTW + m * 2 + k]; }
// 화약 가스 입자 질량 g: 고폭약 생성 가스(aux = 1000 + 폭약 재질)는 그 폭약 질량, 아니면 흑색 화약 가스
fn pgMassA(aux: f32) -> f32 { let o = ri(aux) - 1000; if (o > 0 && o < NM) { return MT(o, 0).y; } return MT(M_PGAS, 0).y; }

const NOWN: u32 = 0xFFFFFFFFu;
fn pidx(c: vec2<i32>) -> i32 { return (c.y * W + c.x) * 4; }
fn inside(c: vec2<i32>) -> bool { return c.x >= 0 && c.y >= 0 && c.x < W && c.y < H; }
fn blocked(c: vec2<i32>) -> bool { return atomicLoad(&pix[pidx(c) + 1]) != 0u; }

// 1) 지우기 (칸 전체): 막힘 수와 힘만. 주인은 단계를 넘어 이어진다 (가스가 차지한 영역이 소리 속도 정도로 퍼지게)
@compute @workgroup_size(256)
fn clear(@builtin(global_invocation_id) gid: vec3<u32>) {
  let k = i32(gid.x); if (k >= W * H) { return; }
  atomicStore(&pix[k * 4 + 1], 0u); atomicStore(&pix[k * 4 + 2], 0u); atomicStore(&pix[k * 4 + 3], 0u);
  if (PG_RECEDE) { atomicStore(&pvs[k * 2], 0); atomicStore(&pvs[k * 2 + 1], 0); }
  // 가스가 없다가 새로 생긴 단계: 지난번 가스의 주인 지도를 버린다
  var o = atomicLoad(&pix[k * 4]); if (atomicLoad(&pg[PG_CTL + 6]) != 0) { o = NOWN; atomicStore(&pix[k * 4], NOWN); }
  pown[k] = o;
}
// 세부 단계 끝(phys·강체 맞춤 뒤) gaswall 앞: 막힘 칸을 지금 자리로 다시 그린다 (unmask → mask). gaswall이 화약 가스를 이 지도로 막는다
@compute @workgroup_size(256)
fn unmask(@builtin(global_invocation_id) gid: vec3<u32>) {
  let k = i32(gid.x); if (k >= W * H) { return; }
  atomicStore(&pix[k * 4 + 1], 0u);
}
// 막힘 칸 (고체·가루·액체 입자)
@compute @workgroup_size(128)
fn mask(@builtin(global_invocation_id) gid: vec3<u32>) {
  let i = i32(gid.x); if (u32(i) >= u.count) { return; }
  let Q = cur[i * 8 + 1]; let m = ri(Q.x); if (m == 0) { return; }
  let kind = ri(MT(m, 0).x); if (kind < 1 || kind > 3) { return; }
  // 입자 한 칸 넓이(조금 줄여 ±PG_HW)가 걸친 화소를 모두 막는다 (1~4개). 화소 중심에서 반 칸 비낀 포탄 줄도 두 화소를 다 막아,
  // 포탄과 벽 사이에 한 화소 틈이 생겨 수천 기압 가스가 옆으로 들어가 포탄을 벽에 짓누르지 않게 한다. phys도 같은 화소에서 힘을 모은다
  let p = cur[i * 8].xy; let c0 = vec2<i32>(floor(p - PG_HW)); let c1 = vec2<i32>(floor(p + PG_HW));
  for (var y = c0.y; y <= c1.y; y++) { for (var x = c0.x; x <= c1.x; x++) {
    let c = vec2<i32>(x, y); if (inside(c)) { atomicAdd(&pix[pidx(c) + 1], 1u);
      if (PG_RECEDE) { let v = clamp(cur[i * 8].zw, vec2<f32>(-400.0), vec2<f32>(400.0)); let k = (c.y * W + c.x) * 2; atomicAdd(&pvs[k], i32(round(v.x * PVS))); atomicAdd(&pvs[k + 1], i32(round(v.y * PVS))); } }
  } }
}
fn alive(o: u32) -> bool { if (o == NOWN) { return false; } let i = i32(o & 0xFFFFFu); return u32(i) < u.count && ri(cur[i * 8 + 1].x) == M_PGAS; }
fn keyFor(o: u32, c: vec2<i32>) -> u32 { let i = i32(o & 0xFFFFFu); let d = vec2<f32>(c) + 0.5 - cur[i * 8].xy; return (u32(min(dot(d, d) * 4.0, 4095.0)) << 20u) | u32(i); }
const DIRS = array<vec2<i32>, 4>(vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1));
// 2) 넓히기·다시 나누기: 막히지 않은 칸은 자기와 네 이웃 칸 주인 가운데 가장 가까운 가스 입자를 주인으로 한다.
// 막히지 않은 칸으로만 한 칸씩 번지므로 벽을 넘지 못하고 (포신 바깥 칸을 차지하지 않음), 갇힌 공간은 몇 단계 안에 다 찬다.
// 열린 곳에서는 세부 단계마다 한 칸씩(약 소리 속도) 넓어져 압력이 떨어진다
@compute @workgroup_size(256)
fn relax(@builtin(global_invocation_id) gid: vec3<u32>) {
  let k = i32(gid.x); if (k >= W * H) { return; }
  let c = vec2<i32>(k % W, k / W);
  if (blocked(c)) { atomicStore(&pix[k * 4], NOWN); return; }
  var best = NOWN;
  let o0 = pown[k]; if (alive(o0)) { best = keyFor(o0, c); }
  for (var d = 0; d < 4; d++) {
    let b = c + DIRS[d]; if (!inside(b) || (PG_NEAR && blocked(b))) { continue; }
    let o = pown[b.y * W + b.x]; if (!alive(o)) { continue; }
    let kk = keyFor(o, c); if (kk < best) { best = kk; }
  }
  atomicStore(&pix[k * 4], best);
}
// 가스 입자는 자기가 있는 칸을 차지한다 (막힌 칸이면 못 함)
@compute @workgroup_size(64)
fn seed(@builtin(global_invocation_id) gid: vec3<u32>) {
  let i = i32(gid.x); if (u32(i) >= u.count) { return; }
  if (ri(cur[i * 8 + 1].x) != M_PGAS) { return; }
  let p = cur[i * 8].xy; let c = vec2<i32>(floor(p)); if (!inside(c)) { return; }
  let pw = cur[i * 8 + 1].w < 999.5;   // 화약 가스만 (고폭약 가스는 pg[+3]을 shock.wgsl이 쓴다)
  if (!blocked(c)) { atomicMin(&pix[pidx(c)], keyFor(u32(i), c)); if (PG_NEAR && pw) { atomicStore(&pg[i * 4 + 3], 0); } return; }
  // PG_NEAR: 고체에 파묻힌 가스 알은 둘레(3×3)의 가장 가까운 빈 칸을 차지한다. 예전엔 칸을 하나도 못 가져 처음 부피 1칸·1만 2천 기압이
  // 영영 안 풀렸다(틈으로 새는 데 PG_LEAK_US 걸린다고 본다. 바로 풀면 약실에서 막 탄 가스까지 풀려 포구 속도가 476 → 352 m/s로 떨어졌다): 그 압력이 세부 단계를 100배로 쪼개게 해 게임 시간이 0.3배로 느려지고, 나중에 빈 칸을 만나면 그때 터졌다
  if (!PG_NEAR || !pw) { return; }
  if (atomicAdd(&pg[i * 4 + 3], i32(ceil(u.dt * 1e6 / (60.0 * u.sub)))) < PG_LEAK_US) { return; }
  var bd = 1e9; var bc = c;
  for (var y = -1; y <= 1; y++) { for (var x = -1; x <= 1; x++) {
    let q = c + vec2<i32>(x, y); if (!inside(q) || blocked(q)) { continue; }
    let d = distance(vec2<f32>(q) + 0.5, p); if (d < bd) { bd = d; bc = q; }
  } }
  // 사방이 막혔으면 제 칸을 갖고 둘레 고체를 민다 (이 칸에서는 이웃 빈 칸으로 번지지 않는다: relax가 막힌 이웃을 건너뜀)
  atomicMin(&pix[pidx(bc)], keyFor(u32(i), bc));
}
fn owner(c: vec2<i32>) -> i32 { if (!inside(c)) { return -2; } let o = atomicLoad(&pix[pidx(c)]); if (o == NOWN) { return -1; } return i32(o & 0xFFFFFu); }
// 3) 부피
@compute @workgroup_size(256)
fn vol(@builtin(global_invocation_id) gid: vec3<u32>) {
  let k = i32(gid.x); if (k >= W * H) { return; }
  let c = vec2<i32>(k % W, k / W);
  let i = owner(c); if (i < 0) { return; }
  atomicAdd(&pg[i * 4 + 2], 1);
}
// 4) 압력: phys와 같은 식 (pgPress). 상한: 가스 입자가 이번 단계에 0.3칸 넘게 밀리지 않게 (면 3개에서 같은 쪽으로 받는다고 봄)
@compute @workgroup_size(128)
fn press(@builtin(global_invocation_id) gid: vec3<u32>) {
  let i = i32(gid.x); if (u32(i) >= u.count) { return; }
  let Q = cur[i * 8 + 1]; if (ri(Q.x) != M_PGAS) { return; }
  let L0 = cur[i * 8 + 5];
  let V = max(f32(atomicLoad(&pg[i * 4 + 2])), 0.5);
  var p = pgPress(L0.x, Q.y, V);
  let mkg = pgMassA(Q.w) * 1e-3; let s = 1.0 / (60.0 * u.sub); let conv = s * s / CELL_M;
  let cap = 0.3 / (u.dt * u.dt * conv) * mkg / (3.0 * PG_A);
  pgp[i] = min(p, cap);
}
fn addF(base: i32, f: vec2<f32>) { atomicAdd(&pg[base], i32(round(f.x * PG_FS))); atomicAdd(&pg[base + 1], i32(round(f.y * PG_FS))); }
fn addPix(c: vec2<i32>, f: vec2<f32>) { atomicAdd(&pix[pidx(c) + 2], bitcast<u32>(i32(round(f.x * PG_FS)))); atomicAdd(&pix[pidx(c) + 3], bitcast<u32>(i32(round(f.y * PG_FS)))); }
// PG_RECEDE(시험, 기본 끔: 유폭 속도에 이득이 없고 포구 속도만 476 → 456 m/s): 달아나는 면이 받는 압력 비율. 고체 면이 가스보다 u만큼 빨리 멀어지면 가스는 팽창파로 따라가며 압력이 떨어진다 (단순파, 피스톤 식):
// p/p0 = (1 − (γ−1)/2 · u/c)^(2γ/(γ−1)), c² = γ·nRT/m. 예전엔 아무리 빨리 달아나도 멈춘 벽과 같은 압력으로 밀어 피·살·나무 한 알이 4 km/s까지 갔고,
// 그 한 알 때문에 세부 단계가 200배 넘게 필요해 유폭 내내 게임 시간이 느려졌다. 가스가 받는 반작용도 같은 비율이라 운동량은 보존된다
fn recede(i: i32, b: vec2<i32>, n: vec2<f32>) -> f32 {
  let k = (b.y * W + b.x) * 2; let nc = max(f32(atomicLoad(&pix[pidx(b) + 1])), 1.0);
  let vs = vec2<f32>(f32(atomicLoad(&pvs[k])), f32(atomicLoad(&pvs[k + 1]))) / (PVS * nc);
  let ur = dot(vs - cur[i * 8].zw, n) * CELL_M * 60.0 * u.sub; if (ur <= 0.0) { return 1.0; }
  let Q = cur[i * 8 + 1]; let o = ri(Q.w) - 1000; let he = o > 0 && o < NM;
  let C = select(EXp(M_PGAS, 0).z, matT[NM * (MTW + 2) + o * i32(he)].y, he);
  let nR = max(cur[i * 8 + 5].x, 1e-9) * 8.314; let g1 = clamp(nR / max(C, 1e-6), 0.05, 0.67);
  // 음속은 가스 몰질량으로: 알 무게에는 아직 안 탄 화약이 들어 있어, 그걸로 나누면 막 타기 시작한 가스의 음속이 몇십 m/s가 됐다
  let mol = select(max(EXp(M_PGAS, 1).x, 1e-3), pgMassA(Q.w) * 1e-3 / max(cur[i * 8 + 5].x, 1e-9), he);
  let c = sqrt((1.0 + g1) * 8.314 * max(Q.y + 273.15, 50.0) / mol);
  // 음속까지는 가스 알끼리의 압력·움직임이 이미 팽창을 셈한다(여기서 또 깎으면 포구 속도 476 → 409 m/s). 그보다 빨리 달아나면 알갱이가 못 따라가는데도 힘을 그대로 줬다
  return pow(clamp(1.0 - 0.5 * g1 * (ur - c) / c, 0.0, 1.0), 2.0 * (1.0 + g1) / g1);
}
// 5) 면 힘
@compute @workgroup_size(256)
fn face(@builtin(global_invocation_id) gid: vec3<u32>) {
  let k = i32(gid.x); if (k >= W * H) { return; }
  let c = vec2<i32>(k % W, k / W);
  // 지난 단계 끝에 gaswall이 벽에 막아 세운 가스 운동량: 그 화소를 막은 고체가 반작용으로 받는다 (고정 안 한 포신이 가스를 가두며 받는 힘).
  // 이게 없으면 가스가 벽에 막혀 잃은 운동량이 아무 데도 안 가서 고정 안 한 포신이 반동을 몇 배로 받았다
  let wx = atomicExchange(&pgw[k * 2], 0); let wy = atomicExchange(&pgw[k * 2 + 1], 0);
  if (wx != 0 || wy != 0) { let s = 1.0 / (60.0 * u.sub); addPix(c, vec2<f32>(f32(wx), f32(wy)) / PGW_S * 1e-3 / (max(u.dt, 1e-4) * s * s / CELL_M)); }
  let i = owner(c); if (i < 0) { return; }
  let pi = pgp[i];
  for (var d = 0; d < 4; d++) {
    let b = c + DIRS[d]; if (!inside(b)) { continue; }
    let n = vec2<f32>(DIRS[d]);
    if (blocked(b)) {
      // 가스 → 고체: 고체 칸은 바깥쪽으로 p·A, 가스는 반대로
      if (pi > 0.0) { var f = n * pi * PG_A; if (PG_RECEDE) { f *= recede(i, b, n); } addPix(b, f); addF(i * 4, -f); }
    } else if (d == 0 || d == 2) {
      let j = owner(b);
      if (j >= 0 && j != i) { let f = n * (pi + pgp[j]) * 0.5 * PG_A; addF(i * 4, -f); addF(j * 4, f); }
    }
  }
}
// 0) 지난 단계 phys가 센 가스 입자 수로 이번 단계에 돌지 정한다 (없으면 간접 디스패치 0: 비용 없음)
@group(0) @binding(6) var<storage, read_write> args: array<u32>;
@compute @workgroup_size(1)
fn mkargs() {
  let n = atomicExchange(&pg[PG_CTL + 1], 0);
  let on = n > 0 && u.enabled != 0u;
  let was = atomicExchange(&pg[PG_CTL], select(0, 1, on)) != 0;
  atomicStore(&pg[PG_CTL + 6], select(0, 1, on && !was));
  let px = select(0u, u32((W * H + 255) / 256), on);
  let pc = select(0u, (u.count + 127u) / 128u, on);
  let ps = select(0u, (u.count + 63u) / 64u, on);
  // clear, mask, relax, seed, vol, press, face
  let a = array<u32, 7>(px, pc, px, ps, px, pc, px);
  for (var k = 0; k < 7; k++) { args[k * 3] = a[k]; args[k * 3 + 1] = 1u; args[k * 3 + 2] = 1u; }
}
