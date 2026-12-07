// 날아가는 덩어리의 겉면에 걸리는 공기 힘 (프레임마다 한 번, 세부 단계 전에 A 버퍼 속도에 더한다).
// 입자마다 같은 덩어리 이웃 쪽의 반대를 겉면 방향 n으로 보고, 공기에 대한 상대 속도 쪽을 향한 면만 힘을 받는다.
//   항력: 바람을 정면으로 받는 면일수록 크다 (cos² 비례, 진행 반대 방향)
//   양력: 비스듬히 받는 면을 면의 수직 방향으로 민다 (cos 비례)
//   마찰: 겉면 전체에 약하게
// 힘이 겉면에 퍼져 걸리니 압력 중심은 겉모양이 정하고, 회전은 무게 중심과의 거리로 생긴다.
// 그래서 무게 중심이 앞이면 진행 방향으로 머리를 돌리고(안정), 뒤면 뒤집힌다. 강체 맞춤이 이 충격량을 덩어리의 운동량과 각운동량으로 모은다.
struct AU { count: u32, subs: f32, kd: f32, kl: f32, kf: f32, vmin: f32, p0: f32, p1: f32 };
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> cur: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> grid: array<u32>;
@group(0) @binding(3) var tAir: texture_2d<f32>;
@group(0) @binding(4) var sLin: sampler;
@group(0) @binding(5) var<uniform> u: AU;
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }

@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let i = i32(gid.x); let o = i * 8;
  let Q = cur[o + 1]; let mat = ri(Q.x); if (mat == 0) { return; }
  let R = cur[o + 2]; let grp = R.x; let fl = ri(R.y);
  if (grp < 0.5 || (fl & (F_PIN | F_BROKEN)) != 0) { return; }
  let m0 = MT(mat, 0);
  if (ri(m0.x) != 1 || m0.z > 1e5 || MT(mat, 7).y > 0.5) { return; }
  let P = cur[o]; let pos = P.xy; let vel = P.zw;
  let air = textureSampleLevel(tAir, sLin, pos / vec2<f32>(f32(W), f32(H)), 0.0).xy;
  let rel = vel - air; let sp = length(rel);
  if (sp < u.vmin) { return; }
  let uh = rel / sp;
  // 이웃 훑기: 같은 덩어리 쪽 벡터 합, 다른 물체와 닿았는지
  var s = vec2<f32>(0.0); var nn = 0.0; var t0 = vec2<f32>(0.0);
  let c = vec2<i32>(floor(pos));
  for (var dy = -1; dy <= 1; dy++) {
    for (var dx = -1; dx <= 1; dx++) {
      let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
      let cell = (cc.y * W + cc.x) * GSTR;
      let cnt = min(grid[cell], GCAP);
      for (var L = 0u; L < cnt; L++) {
        let gf = grid[gE(cell, L)]; if (gf == 0u) { continue; }
        let j = i32(gf) - 1; if (j == i) { continue; }
        let Qj = cur[j * 8 + 1]; let mj = ri(Qj.x); if (mj == 0) { continue; }
        let d = cur[j * 8].xy - pos; let r = length(d); if (r > 1.6 || r < 1e-4) { continue; }
        let Rj = cur[j * 8 + 2];
        if (abs(Rj.x - grp) < 0.5) { s += d; nn += 1.0; t0 = d / r; }
        else if (r < 1.25 && ri(MT(mj, 0).x) <= 3) { return; } // 다른 물체에 닿아 있으면 접촉 힘이 맡는다
      }
    }
  }
  var n: vec2<f32>;
  let sl = length(s);
  if (sl > 0.9) { n = -s / sl; }                       // 겉면
  else if (nn > 0.5 && nn < 3.5) { n = vec2<f32>(-t0.y, t0.x); if (dot(n, uh) < 0.0) { n = -n; } } // 한 줄 두께 막대
  else if (nn < 0.5) { n = uh; }                       // 외톨이 입자
  else { return; }                                     // 속 입자: 가려져 있음
  let cn = dot(n, uh);
  let q = sp * sp;
  var F = -uh * (u.kf * q);
  if (cn > 0.0) {
    if (u.p0 > 0.5) { let cf = select(cn * cn, min(u.p1 * cn, 1.0), u.p1 > 0.0); F -= q * u.kl * cf * (n - cn * uh); }   // AERO_LIN=K: 아음속 선형 법선 힘 min(K·cn,1)   // AERO_PHYS: 뉴턴 흐름 면 압력 −k·cn²·n 중 진행에 수직인 몫만 (항력 몫은 phys.wgsl)
    else { F -= q * (u.kd * cn * cn * uh + u.kl * cn * (n - cn * uh)); } }
  var dv = F * u.subs / max(m0.y, 0.05);
  let dl = length(dv); let cap = 0.25 * sp; if (dl > cap) { dv *= cap / dl; }
  cur[o] = vec4<f32>(pos, vel + dv);
}
