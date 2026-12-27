// 깊이 무게: 화면은 깊이 한 칸짜리 조각이지만 모든 덩어리는 화면 앞뒤로도 이어져 있다. 그 깊이 D는 덩어리 자기 모양(짧은 쪽 폭)으로만 정한다.
// 진짜 질량 = 조각 질량 × D. 두 덩어리가 부딪히면 겹친 깊이 c = min(D나, D상대)에서만 힘이 오가므로, 조각으로 계산한 충격의 c/D만 몸 전체 운동이 된다.
// 양쪽이 받는 진짜 충격량(조각 충격량 × c)은 같다. 쏠 때 표적을 고르지 않고, 탄·전차·사람 모두 같은 식이다. 갈라진 조각은 그 순간부터 자기 모양의 깊이를 갖는다.
// 중력·바닥(고정 입자)·접촉 없는 힘(발사·공기)은 깊이 전체가 받으니 그대로다. 구멍·휨은 맞은 자리 조각에서 따로 계산한다(armor, mpm).
struct HU { ngroups: u32, on: u32, k: f32, gdt: f32, jon: u32, count: u32, dv0: f32, tis: f32 };
@group(0) @binding(0) var tGS0: texture_2d<f32>;
@group(0) @binding(1) var tGS1: texture_2d<f32>;
@group(0) @binding(2) var tGS2: texture_2d<f32>;
@group(0) @binding(3) var tGS4: texture_2d<f32>;
@group(0) @binding(4) var tGS5: texture_2d<f32>;
@group(0) @binding(5) var tGS6: texture_2d<f32>;
@group(0) @binding(6) var<storage, read_write> jd: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read_write> hv: array<vec4<f32>>;   // 덩어리마다 지난 단계 속도 xy, 각속도, 깊이 D(0 = 아직 없음)
@group(0) @binding(8) var<uniform> u: HU;
@group(0) @binding(9) var<storage, read> sA: array<vec4<f32>>;   // 지금 입자 (shape가 읽는 쪽)
@group(0) @binding(10) var<storage, read> grid: array<u32>;
@group(0) @binding(11) var<storage, read_write> hf: array<atomic<u32>>;   // 덩어리마다 3칸: 표시(1 인체 조직, 2 휘는 판), 접촉 세기 합, 접촉 세기 × 겹친 깊이 합
@group(0) @binding(12) var tGS3: texture_2d<f32>;
// 덩어리마다(앞 GSW²칸) 마지막으로 부딪힌 깊이, 그 뒤 입자마다: 덩어리에서 떨어져 나올 때 물려받은 깊이. 12칸 깊이 포탄이 뜯어낸 파편은 12칸 깊이만큼 나온 것의 한 조각이다. 0 = 뜯긴 적 없음(물·화약·가스: 깊이 전체)
@group(0) @binding(13) var<storage, read_write> ld: array<f32>;
const DMAX: f32 = 255.0;   // 고정된 덩어리(세상이 잡고 있음)와 가장 큰 물체의 깊이

fn bonded(o: i32, j: i32) -> bool {
  let q = f32(j + 1); let a = abs(sA[o + 3] - q); let b = abs(sA[o + 4] - q);
  return min(min(min(a.x, a.y), min(a.z, a.w)), min(min(b.x, b.y), min(b.z, b.w))) < 0.5;
}
// 입자마다: 이번 단계에 힘을 받았으면 맞닿은 다른 덩어리를 찾아 겹친 깊이를 적는다
@compute @workgroup_size(128)
fn mark(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let i = i32(gid.x); let o = i * 8; let R = sA[o + 2]; let pi = GSW * GSW + i;
  let Q = sA[o + 1]; if (Q.x < 0.5) { ld[pi] = 0.0; return; }
  let fl = ri(R.y); if (R.x < 0.5 || (fl & F_BROKEN) != 0) { return; }
  let g = gIdx(R.x); ld[pi] = ld[g]; let plate = (fl & F_LSM) != 0;
  if (u.tis > 0.5 && isBio(ri(Q.x))) { atomicOr(&hf[g * 3], 1u); }
  if (plate) { atomicOr(&hf[g * 3], 2u); }
  if (u.on == 0u || (fl & F_PIN) != 0) { return; }
  let P = sA[o]; let h = hv[g]; if (h.w < 0.5) { return; }
  let S = sA[o + 7]; let push = dot(S.zw, S.zw) > 0.0 || (fl & F_DPX) != 0;
  let dv = length(P.zw - h.xy); if (!push && dv < u.dv0) { return; }
  let cc = vec2<i32>(floor(P.xy)); var c = 0.0; var cl = 0.0; var held = false;
  for (var y = -1; y <= 1; y++) { for (var x = -1; x <= 1; x++) {
    let n = cc + vec2<i32>(x, y); if (n.x < 0 || n.y < 0 || n.x >= W || n.y >= H) { continue; }
    let cell = (n.y * W + n.x) * GSTR; let cnt = min(grid[cell], GCAP);
    for (var k = 0u; k < cnt; k++) {
      let j = i32(grid[gE(cell, k)]) - 1; if (j < 0 || j == i) { continue; }
      let Rj = sA[j * 8 + 2]; if (sA[j * 8 + 1].x < 0.5) { continue; }
      let fj = ri(Rj.y); let loose = Rj.x < 0.5 || (fj & F_BROKEN) != 0; if (!loose && abs(Rj.x - R.x) < 0.5) { continue; }
      let d = sA[j * 8].xy - P.xy; if (dot(d, d) > 2.56) { continue; }
      if (loose) { var lj = ld[GSW * GSW + j]; if (lj < 0.5 && (fj & F_BROKEN) != 0) { lj = max(ld[g], 1.0); }   // 맞은 그 단계에 뜯긴 파편은 물려받은 값이 아직 없다: 이 몸이 맞은 깊이
        cl = max(cl, lj); continue; }
      if ((fj & F_PIN) != 0) { held = true; continue; }   // 고정 입자가 미는 몫은 따로 센다 (깊이 전체)
      if (plate && bonded(o, j)) { continue; }            // 휘는 판과 그 판이 붙은 몸은 한 물체: 판의 깊이는 판을 때린 것의 깊이
      c = max(c, max(hv[gIdx(Rj.x)].w, 1.0));
    }
  } }
  if (c < 0.5) { if (cl < 0.5 && (!push || held)) { return; } c = cl; if (c < 0.5 && (fl & F_ANCF) != 0) { c = max(ld[g], 1.0); } if (c < 0.5) { if (isBio(ri(Q.x))) { return; } c = DMAX; } }   // 파편은 물려받은 깊이, 뜯긴 적 없는 낱개는 깊이 전체
  if (!plate) { c = min(c, h.w); }
  let w = u32(ceil(min(length(S.zw) + MASS0 * dv, 500.0) * 4.0)) + 1u;
  atomicAdd(&hf[g * 3 + 1], w); atomicAdd(&hf[g * 3 + 2], u32(f32(w) * c + 0.5));
}
const MASS0: f32 = 7.85;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.ngroups) { return; }
  let g = i32(gid.x);
  let kind = atomicExchange(&hf[g * 3], 0u); let sw = atomicExchange(&hf[g * 3 + 1], 0u); let sc = atomicExchange(&hf[g * 3 + 2], 0u);
  let t = vec2<i32>(g % GSW, g / GSW);
  let s0 = textureLoad(tGS0, t, 0); let M = s0.x; if (M <= 1e-3) { return; }   // 잠들었거나 없음
  let s1 = textureLoad(tGS1, t, 0); let s2b = textureLoad(tGS2, t, 0); let A = textureLoad(tGS3, t, 0) / M;
  let s4 = textureLoad(tGS4, t, 0); let s5 = textureLoad(tGS5, t, 0); let s6 = textureLoad(tGS6, t, 0);
  let nC = max(s2b.w, 1.0); let nW = max(s6.w, 1.0); let h = hv[g]; let pinned = s1.z > 0.5;
  let hit = sw > 0u; let c = select(1.0, f32(sc) / f32(max(sw, 1u)), hit);
  // 깊이 = 짧은 쪽 폭: 질량 퍼짐(공분산)의 작은 쪽 고윳값 λ에서 √(12λ + 1) (속이 찬 폭 b칸 막대·판이면 정확히 b)
  let ax = 0.5 * (A.y + A.z); let df = 0.5 * (A.x - A.w); let lam = max(0.5 * (A.x + A.w) - sqrt(df * df + ax * ax), 0.0);
  var D = clamp(sqrt(12.0 * lam + 1.0), 1.0, DMAX); if (pinned) { D = DMAX; }
  if ((kind & 2u) != 0u) { D = select(max(h.w, 1.0), c, hit); }
  if (hit) { ld[g] = c; }
  var jb = vec4<f32>(0.0); if (u.jon != 0u) { jb = jd[g]; }
  let V = (vec2<f32>(s1.w, s2b.x) + s2b.yz / nC + s5.xy + s6.xy / nW) / M + jb.xy;
  var w = jb.z; if (s4.y > 1e-4) { w += (s4.x + s4.z / nC + s5.z + s6.z / nW) / s4.y; }
  let bio = (kind & 1u) != 0u;
  // 몸 전체가 받는 몫: 부딪히는 중이면 겹친 깊이 ÷ 내 깊이. 인체 조직은 접촉 없이 받는 폭발 압력도 몸 깊이(u.k)로 나눠 받는다
  var f = 1.0; if (u.on != 0u && hit) { f = clamp(c / D, 0.0, 1.0); } else if (bio) { f = 1.0 / max(u.k, 1.0); }
  if (h.w < 0.5 || f > 0.999) { hv[g] = vec4<f32>(V, w, D); jd[g] = jb; return; }
  var Vp = h.xy + s6.xy / nW / M; if (!pinned) { Vp.y += u.gdt; }
  var wp = h.z; if (s4.y > 1e-4) { wp += s6.z / nW / s4.y; }
  let Vn = Vp + (V - Vp) * f; let wn = wp + (w - wp) * f;
  hv[g] = vec4<f32>(Vn, wn, D);
  jd[g] = jb + vec4<f32>(Vn - V, wn - w, 0.0);
}
