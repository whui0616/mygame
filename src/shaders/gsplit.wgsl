// 세부 단계마다 덩어리 나누기 (시험, GSPLIT=1): CPU find_splits는 읽기(프레임 끝)마다라 보통 속도에선 충격 중 두 동강 난 판이
// 그 프레임 내내 한 강체로 남아(형상 맞춤이 끊긴 조각을 같이 끌고) 닻 하중도 판 전체로 나눠 봤다. 슬로에선 충격이 여러 프레임에 걸쳐 조각마다 따로 받았다.
// CPU가 고른 덩어리(빠른 탄 길에 있는 것, 최대 4개)마다 작업그룹 하나가 결합으로 이어진 조각을 공유 메모리에서 찾고(최소 번호 퍼뜨리기 + 건너뛰기),
// find_splits와 같은 규칙으로 나눈다: 큰 조각(HOLE_BRIDGE_MIN 입자 이상)끼리 쉼 자세가 HOLE_BRIDGE칸 안이면 안 나눔(2D 단면 구멍 다리),
// 가장 큰 조각은 원래 번호, 나머지는 CPU가 미리 떼어 둔 번호(조각 둘 이상 입자) 또는 낱개(0.25). 실제 바꾸기는 relab으로 shape가 한다.
// 다리 판정은 격자(HOLE_BRIDGE칸) 3×3 이웃이라 CPU 정확한 거리보다 조금 넓게 잇는다(덜 나눔): 남은 건 다음 읽기에 CPU가 나눈다.
struct GU { nw: u32, nres: u32, brgap: f32, brmin: u32, base: f32, bmax: f32, bcur: f32, p2: u32 };   // bmax: SPLIT_BOND_MAX, bcur: HOLE_BRIDGE_CUR (0이면 끔)
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> cur: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> relab: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> mem: array<u32>;            // [덩어리마다 (시작, 수, 덩어리 번호 비트, 0)] × 4, 그 뒤 입자 번호
@group(0) @binding(4) var<storage, read_write> loc: array<u32>;       // 입자 번호 → 목록 안 자리 (같은 패스가 쓴다)
@group(0) @binding(5) var<storage, read_write> wk: array<atomic<u32>>; // 덩어리 칸마다 GS_N × 3: 조각 크기, 큰 조각 번호/새 번호, 격자 표시
@group(0) @binding(6) var<uniform> u: GU;
@group(0) @binding(7) var<storage, read_write> cnt: array<atomic<u32>>;   // 덩어리 칸마다 이번 프레임에 쓴 새 번호 수 (CPU가 프레임마다 지움)
// 덩어리 칸마다 지난번에 "한 조각"으로 끝났을 때의 결합 서명 (CPU가 프레임마다 INV로). 이번 서명이 같으면 결합이 안 끊겼으니
// 다시 퍼뜨려도 같은 한 조각이라 건너뛴다 (GSPLIT_SIG=0이면 늘 다시 계산)
@group(0) @binding(8) var<storage, read_write> sig: array<u32>;

const INV: u32 = 0xffffffffu;
const BIGMAX: u32 = 32u;
var<workgroup> lab: array<u32, GS_N>;
var<workgroup> chg: u32;
var<workgroup> uq: u32;
var<workgroup> brt: array<u32, 32>;
var<workgroup> ncomp: atomic<u32>;
var<workgroup> nbig: atomic<u32>;
var<workgroup> best: atomic<u32>;
var<workgroup> adj: array<atomic<u32>, 32>;
var<workgroup> adjc: array<atomic<u32>, 32>;
var<workgroup> bpar: array<u32, 32>;
var<workgroup> bsz: array<u32, 32>;
var<workgroup> bb: array<atomic<i32>, 4>;
var<workgroup> sga: atomic<u32>;
fn hsh(x0: u32) -> u32 { var x = x0 * 0x9e3779b1u; x ^= x >> 15u; x *= 0x85ebca77u; x ^= x >> 13u; return x; }

fn MT0(m: i32) -> vec4<f32> { return matT[m * MTW]; }
fn okp(i: u32, g: f32) -> bool {
  let o = i * 8u; let Q = cur[o + 1u]; let R = cur[o + 2u]; let m = ri(Q.x);
  if (m <= 0 || ri(MT0(m).x) != 1) { return false; }
  if (R.x < 0.5 || abs(R.x - g) > 0.25) { return false; }
  return (ri(R.y) & (F_BROKEN | F_FRESH)) == 0;
}
fn bfind(x0: u32) -> u32 { var x = x0; for (var k = 0; k < 32; k++) { if (bpar[x] == x) { break; } x = bpar[x]; } return x; }

@compute @workgroup_size(256)
fn main(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
  let w = wid.x; if (w >= u.nw) { return; }
  let hd = vec4<u32>(mem[w * 4u], mem[w * 4u + 1u], mem[w * 4u + 2u], mem[w * 4u + 3u]);
  let off = hd.x; let n = min(hd.y, GS_N); let g = bitcast<f32>(hd.z);
  let wb = w * GS_N * 3u;
  if (li == 0u) { atomicStore(&sga, 0u); atomicStore(&ncomp, 0u); atomicStore(&nbig, 0u); atomicStore(&best, 0u);
    atomicStore(&bb[0], 1 << 30); atomicStore(&bb[1], 1 << 30); atomicStore(&bb[2], -(1 << 30)); atomicStore(&bb[3], -(1 << 30)); }
  if (li < 32u) { atomicStore(&adj[li], 0u); atomicStore(&adjc[li], 0u); bpar[li] = li; bsz[li] = 0u; }
  for (var k = li; k < n; k += 256u) { let i = mem[off + k]; loc[i] = k; lab[k] = select(INV, k, okp(i, g)); }
  for (var k = li; k < GS_N; k += 256u) { atomicStore(&wk[wb + k], 0u); atomicStore(&wk[wb + GS_N + k], INV); atomicStore(&wk[wb + 2u * GS_N + k], 0u); }
  storageBarrier(); workgroupBarrier();
  // 결합 서명: 쓸 수 있는 입자와 이을 수 있는 결합(같은 목록·늘어남 한계 안)의 해시 합
  if (u.p2 != 0u) {
    for (var k = li; k < n; k += 256u) {
      if (lab[k] == INV) { continue; }
      let i = mem[off + k]; let o = i * 8u; var h = hsh(i + 1u);
      for (var b = 0u; b < 8u; b++) {
        var jf = 0.0; if (b < 4u) { jf = cur[o + 3u][b]; } else { jf = cur[o + 4u][b - 4u]; } if (jf < 0.5) { continue; }
        let j = u32(round(jf)) - 1u; let kj = loc[j];
        if (kj >= n || mem[off + kj] != j || lab[kj] == INV) { continue; }
        if (u.bmax > 0.0 && distance(cur[o].xy, cur[j * 8u].xy) > u.bmax) { continue; }
        h += hsh((i + 1u) * 0x01000193u ^ (j + 7u));
      }
      atomicAdd(&sga, h);
    }
    workgroupBarrier();
    if (li == 0u) { let sv = atomicLoad(&sga); chg = select(0u, 1u, sig[w] == sv && sv != INV); if (chg == 0u) { sig[w] = INV; } }   // 한 조각으로 끝날 때만 아래에서 적는다
    if (workgroupUniformLoad(&chg) != 0u) { return; }
  }
  // 결합으로 이어진 조각: 이웃의 작은 번호를 받고 자기 번호가 가리키는 번호로 건너뛴다(줄 길이 L이면 대략 log L ~ L 번)
  var done = false;
  for (var it = 0; it < 512; it++) {
    if (li == 0u) { chg = 0u; }
    workgroupBarrier();
    for (var k = li; k < n; k += 256u) {
      var m = lab[k]; if (m == INV) { continue; }
      let i = mem[off + k]; let o = i * 8u;
      for (var b = 0u; b < 8u; b++) {
        var jf = 0.0; if (b < 4u) { jf = cur[o + 3u][b]; } else { jf = cur[o + 4u][b - 4u]; } if (jf < 0.5) { continue; }
        let j = u32(round(jf)) - 1u; let kj = loc[j];
        if (kj >= n || mem[off + kj] != j) { continue; }
        // find_splits와 같게: 지금 거리가 SPLIT_BOND_MAX 넘게 늘어난 결합(무른 결합이 실처럼 남은 것)으로는 잇지 않는다
        if (u.bmax > 0.0 && distance(cur[o].xy, cur[j * 8u].xy) > u.bmax) { continue; }
        let lj = lab[kj]; if (lj != INV) { m = min(m, lj); }
      }
      m = min(m, lab[m]);
      if (m < lab[k]) { lab[k] = m; chg = 1u; }
    }
    workgroupBarrier();
    if (workgroupUniformLoad(&chg) == 0u) { done = true; break; }
  }
  if (!done) { return; }
  // 조각 크기 (뿌리 = 조각 안 가장 작은 자리)
  for (var k = li; k < n; k += 256u) { let r = lab[k]; if (r == INV) { continue; } atomicAdd(&wk[wb + r], 1u); if (r == k) { atomicAdd(&ncomp, 1u); } }
  storageBarrier(); workgroupBarrier();
  if (li == 0u) { uq = atomicLoad(&ncomp); if (u.p2 != 0u && uq < 2u) { sig[w] = atomicLoad(&sga); } }
  if (workgroupUniformLoad(&uq) < 2u) { return; }
  // 큰 조각 번호 매기기와 쉼 자세 범위
  for (var k = li; k < n; k += 256u) {
    let r = lab[k]; if (r == INV) { continue; }
    if (r == k && atomicLoad(&wk[wb + k]) >= u.brmin) { let b = atomicAdd(&nbig, 1u); if (b < BIGMAX) { atomicStore(&wk[wb + GS_N + k], b); bsz[b] = atomicLoad(&wk[wb + k]); brt[b] = k; } }
  }
  storageBarrier(); workgroupBarrier();
  let cs = max(u.brgap, 1.0);
  if (li == 0u) { uq = atomicLoad(&nbig); }
  let nb = workgroupUniformLoad(&uq);
  if (nb > BIGMAX) { return; }   // 큰 조각이 너무 많음: CPU에 맡김
  if (nb >= 2u && u.brgap > 0.0) {
    for (var k = li; k < n; k += 256u) {
      let r = lab[k]; if (r == INV) { continue; } let b = atomicLoad(&wk[wb + GS_N + r]); if (b == INV) { continue; }
      let S = cur[mem[off + k] * 8u + 7u]; let c = vec2<i32>(floor(S.xy / cs));
      atomicMin(&bb[0], c.x); atomicMin(&bb[1], c.y); atomicMax(&bb[2], c.x); atomicMax(&bb[3], c.y);
    }
    workgroupBarrier();
    let x0 = atomicLoad(&bb[0]); let y0 = atomicLoad(&bb[1]); let gw = atomicLoad(&bb[2]) - x0 + 1; let gh = atomicLoad(&bb[3]) - y0 + 1;
    if (li == 0u) { uq = select(0u, 1u, gw * gh > i32(GS_N)); }
    if (workgroupUniformLoad(&uq) != 0u) { return; }   // 격자 칸이 모자람: CPU에 맡김
    for (var k = li; k < n; k += 256u) {
      let r = lab[k]; if (r == INV) { continue; } let b = atomicLoad(&wk[wb + GS_N + r]); if (b == INV) { continue; }
      let S = cur[mem[off + k] * 8u + 7u]; let c = vec2<i32>(floor(S.xy / cs)) - vec2<i32>(x0, y0);
      atomicOr(&wk[wb + 2u * GS_N + u32(c.y * gw + c.x)], 1u << b);
    }
    storageBarrier(); workgroupBarrier();
    for (var k = li; k < n; k += 256u) {
      let r = lab[k]; if (r == INV) { continue; } let b = atomicLoad(&wk[wb + GS_N + r]); if (b == INV) { continue; }
      let S = cur[mem[off + k] * 8u + 7u]; let c = vec2<i32>(floor(S.xy / cs)) - vec2<i32>(x0, y0);
      var mk = 0u;
      for (var dy = -1; dy <= 1; dy++) { for (var dx = -1; dx <= 1; dx++) { let q = c + vec2<i32>(dx, dy);
        if (q.x < 0 || q.y < 0 || q.x >= gw || q.y >= gh) { continue; } mk |= atomicLoad(&wk[wb + 2u * GS_N + u32(q.y * gw + q.x)]); } }
      mk &= ~(1u << b); if (mk != 0u) { atomicOr(&adj[b], mk); }
    }
    workgroupBarrier();
    // find_splits와 같게(HOLE_BRIDGE_CUR): 지금 자리도 가까워야(쉼 거리 + bcur 안) 다리로 잇는다. 격자(칸 = 다리 거리 + bcur) 3×3 이웃으로 어림
    if (u.bcur > 0.0) {
      let cs2 = cs + u.bcur;
      if (li == 0u) { atomicStore(&bb[0], 1 << 30); atomicStore(&bb[1], 1 << 30); atomicStore(&bb[2], -(1 << 30)); atomicStore(&bb[3], -(1 << 30)); }
      for (var k = li; k < GS_N; k += 256u) { atomicStore(&wk[wb + 2u * GS_N + k], 0u); }
      storageBarrier(); workgroupBarrier();
      for (var k = li; k < n; k += 256u) {
        let r = lab[k]; if (r == INV) { continue; } let b = atomicLoad(&wk[wb + GS_N + r]); if (b == INV) { continue; }
        let c = vec2<i32>(floor(cur[mem[off + k] * 8u].xy / cs2));
        atomicMin(&bb[0], c.x); atomicMin(&bb[1], c.y); atomicMax(&bb[2], c.x); atomicMax(&bb[3], c.y);
      }
      workgroupBarrier();
      let cx0 = atomicLoad(&bb[0]); let cy0 = atomicLoad(&bb[1]); let cgw = atomicLoad(&bb[2]) - cx0 + 1; let cgh = atomicLoad(&bb[3]) - cy0 + 1;
      if (li == 0u) { uq = select(0u, 1u, cgw * cgh > i32(GS_N)); }
      if (workgroupUniformLoad(&uq) != 0u) { return; }
      for (var k = li; k < n; k += 256u) {
        let r = lab[k]; if (r == INV) { continue; } let b = atomicLoad(&wk[wb + GS_N + r]); if (b == INV) { continue; }
        let c = vec2<i32>(floor(cur[mem[off + k] * 8u].xy / cs2)) - vec2<i32>(cx0, cy0);
        atomicOr(&wk[wb + 2u * GS_N + u32(c.y * cgw + c.x)], 1u << b);
      }
      storageBarrier(); workgroupBarrier();
      for (var k = li; k < n; k += 256u) {
        let r = lab[k]; if (r == INV) { continue; } let b = atomicLoad(&wk[wb + GS_N + r]); if (b == INV) { continue; }
        let c = vec2<i32>(floor(cur[mem[off + k] * 8u].xy / cs2)) - vec2<i32>(cx0, cy0);
        var mk = 0u;
        for (var dy = -1; dy <= 1; dy++) { for (var dx = -1; dx <= 1; dx++) { let q = c + vec2<i32>(dx, dy);
          if (q.x < 0 || q.y < 0 || q.x >= cgw || q.y >= cgh) { continue; } mk |= atomicLoad(&wk[wb + 2u * GS_N + u32(q.y * cgw + q.x)]); } }
        mk &= ~(1u << b); if (mk != 0u) { atomicOr(&adjc[b], mk); }
      }
      workgroupBarrier();
      if (li < 32u) { atomicAnd(&adj[li], atomicLoad(&adjc[li])); }
      workgroupBarrier();
    }
    if (li == 0u) {
      for (var a = 0u; a < nb; a++) { let m = atomicLoad(&adj[a]); for (var c = 0u; c < nb; c++) { if ((m & (1u << c)) != 0u) { let ra = bfind(a); let rc = bfind(c); if (ra != rc) { bpar[max(ra, rc)] = min(ra, rc); } } } }
      for (var a = 0u; a < nb; a++) { let ra = bfind(a); if (ra != a) { bsz[ra] += bsz[a]; bsz[a] = 0u; } }
    }
    workgroupBarrier();
  }
  // 묶은 조각 열쇠: 큰 조각은 다리로 이은 묶음의 대표(BIGMAX + 묶음 번호), 작은 조각은 뿌리 자리. 가장 큰 묶음이 원래 번호를 갖는다
  for (var k = li; k < n; k += 256u) {
    let r = lab[k]; if (r != k) { continue; }
    let b = atomicLoad(&wk[wb + GS_N + k]); var sz = atomicLoad(&wk[wb + k]); var key = k;
    if (b != INV) { let rb = bfind(b); if (rb != b) { continue; } sz = bsz[b]; key = GS_N + b; }
    atomicMax(&best, (min(sz, 65535u) << 16u) | min(key, 65535u));
  }
  workgroupBarrier();
  let bk = atomicLoad(&best) & 65535u;
  // 새 번호: 묶음 대표 뿌리마다 하나 (두 입자 이상), 낱개는 0.25
  for (var k = li; k < n; k += 256u) {
    let r = lab[k]; if (r != k) { continue; }
    let b = atomicLoad(&wk[wb + GS_N + k]); var key = k; var sz = atomicLoad(&wk[wb + k]);
    if (b != INV) { let rb = bfind(b); key = GS_N + rb; sz = bsz[rb]; if (rb != b) { continue; } }
    if (key == bk) { continue; }
    if (sz > 1u) { let id = atomicAdd(&cnt[w], 1u); atomicStore(&wk[wb + 2u * GS_N + k], select(0u, id + 1u, id < u.nres)); }
    else { atomicStore(&wk[wb + 2u * GS_N + k], 0xfffffffeu); }
  }
  storageBarrier(); workgroupBarrier();
  // 큰 조각은 묶음 대표 뿌리의 번호를 따른다
  for (var k = li; k < n; k += 256u) {
    let r = lab[k]; if (r == INV) { continue; }
    let b = atomicLoad(&wk[wb + GS_N + r]); var rr = r; var key = r;
    if (b != INV) { let rb = bfind(b); key = GS_N + rb; if (rb != b) { rr = brt[rb]; } }
    if (key == bk || rr == INV) { continue; }
    let t = atomicLoad(&wk[wb + 2u * GS_N + rr]); if (t == 0u) { continue; }
    let ng = select(u.base + f32(w * u.nres + t - 1u), 0.25, t == 0xfffffffeu);
    relab[mem[off + k]] = vec4<f32>(g, ng, 0.0, 0.0);
  }
}
