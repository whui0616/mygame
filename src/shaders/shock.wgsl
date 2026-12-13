// 판 속 충격 전파 (shock.rs). 붙인 고폭약의 충격파는 맞닿은 면에서 끝나지 않고 고체 속으로 칸마다 약해지며 나아간다.
// 예전엔 phys 안에 있었는데, 고폭약이 없는 장면에서도 phys가 그만큼 무거워져(실제 GPU에서 phys +0.8 ms) 따로 뺐다.
// 고폭약 가스가 있거나 폭굉을 기다리는 장약이 있을 때만 세부 단계마다 돌고, 놓여만 있는 장약이 있으면 프레임 첫 세부 단계에만
// 장약 크기 풀기를 돈다. 고폭약이 없으면 아예 안 돈다. phys·shape 다음(새 상태 cur)에서 돈다.
//
// pg[i*4+2]·[i*4+3] (고체): 단계 짝·홀로 번갈아 받은 충격 (압력 << 15 | 펄스 길이 0.1칸). 지난 단계에 받은 것만 읽어 GPU·CPU가 같게.
// pg[i*4+3] (고폭약 입자, 그 생성 가스가 물려받음): (장약 반두께 M << 15 | 가장자리까지 거리 d), 0.1칸 단위.
// 펄스 길이 = 장약 두께(2M): 실제 접촉 폭약 충격파는 장약 두께쯤 가서야 뒤따르는 팽창파에 깎여 약해진다(칸마다 exp(−1/(SH_LK·L))·SH_A).
struct SU { count: u32, full: u32, a: u32, b: u32 };
@group(0) @binding(0) var<storage, read_write> cur: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> grid: array<u32>;
@group(0) @binding(2) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> slp: array<u32>;
@group(0) @binding(4) var<storage, read_write> pg: array<atomic<i32>>;
@group(0) @binding(5) var<uniform> u: SU;
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
fn EX(m: i32, k: i32) -> vec4<f32> { return matT[NM * MTW + m * 2 + k]; }
fn EXG(m: i32) -> vec4<f32> { return matT[NM * MTW + NM * 2 + m]; }
fn pgSrc(aux: f32) -> i32 { let o = ri(aux) - 1000; if (o > 0 && o < NM) { return o; } return 0; }
fn shEnc(a: f32, L: f32) -> i32 { return (min(i32(a * 1000.0), 65000) << 15u) | clamp(i32(L * 10.0), 0, 32767); }

@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  let iu = gid.x; if (iu >= u.count || iu >= 262144u) { return; }
  let i = i32(iu);
  let Q = cur[i * 8 + 1]; let mat = ri(Q.x); if (mat <= 0 || mat >= NM) { return; }
  let step = slp[SLP_STEP];
  let shW = i32(select(3u, 2u + (step & 1u), SH_PAR)); let shR = i32(select(3u, 2u + ((step + 1u) & 1u), SH_PAR));
  // 고폭약 생성 가스: 맞닿은 고체 면에 충격 압력을 넣는다 (phys 파쇄력과 같은 식: CJ 압력에서 p ∝ V^-BRIS_N).
  // 가스 쪽에서 넣으니 충격이 없는 고체는 칸 하나 읽고 끝난다
  if (mat == M_PGAS) {
    if (u.full == 0u) { return; }
    let hs = pgSrc(Q.w); if (hs <= 0) { return; }
    let Li = cur[i * 8 + 5];
    let V = max(select(Li.y / (1.0 + 2.0 * HE_DEPTH * max(-Li.z, 0.0)), Li.y, BRIS_REAL), 1.0);
    let sg = EX(hs, 1).z * pow(V, -BRIS_N); if (sg <= SH_MIN) { return; }
    let M = f32(atomicLoad(&pg[i * 4 + 3]) >> 15u) * 0.1;   // 가스가 물려받은 장약 반두께 (펄스 길이 = 장약 두께)
    // 맞닿은 면 충격은 장약 바로 옆에서만: 생성 가스가 장약 두께보다 멀리 날아간 뒤에는 넣지 않는다 (그 뒤는 가스 압력·폭풍 몫).
    // 예전엔 날아가는 가스가 부피 갱신 없이 CJ 압력을 그대로 들고 차체 속을 휩쓸며 닿는 고체마다 충격을 넣어, 쏜 복합탄 하나에 전차 전체가 깨지고 고정이 풀렸다
    if (SH_GS > 0.0 && max(-Li.z, 0.0) > SH_GS * max(2.0 * M, 1.0) + 1.0) { return; }
    let e = shEnc(sg, SH_LM * 2.0 * max(M, 0.5));
    let pos = cur[i * 8].xy; let c = vec2<i32>(floor(pos));
    for (var dy = -1; dy <= 1; dy++) {
      for (var dx = -1; dx <= 1; dx++) {
        let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
        let cell = (cc.y * W + cc.x) * GSTR;
        let cnt = min(grid[cell], GCAP);
        for (var L = 0u; L < cnt; L++) {
          let gf = grid[gE(cell, L)]; if (gf == 0u) { continue; }
          let j = i32(gf) - 1; if (j == i || j >= 262144) { continue; }
          if (length(cur[j * 8].xy - pos) > 1.5) { continue; }
          let mj = ri(cur[j * 8 + 1].x); if (mj <= 0 || mj >= NM) { continue; }
          let n0 = MT(mj, 0);
          if (ri(n0.x) == 1 && n0.z < 1e5 && MT(mj, 3).y <= 0.0) { atomicMax(&pg[j * 4 + shW], e); }
        }
      }
    }
    return;
  }
  let m0 = MT(mat, 0); if (ri(m0.x) != 1 || m0.z > 1e5) { return; }   // 고체만, 고정 벽(무한 강도)은 받지도 넘기지도 않는다
  let pos = cur[i * 8].xy; let c = vec2<i32>(floor(pos));
  // 놓인 고폭약: 장약 크기 풀기 (프레임 첫 세부 단계에만). 8방이 같은 폭약으로 막혀 있지 않으면 가장자리(d=0). M = 이웃 M과 내 d의 최대
  if (EXG(mat).x > 0.0) {
    if (u.full != 0u) { return; }
    var heD = 1e4; var heM = 0.0; var heN = 0;
    for (var dy = -1; dy <= 1; dy++) {
      for (var dx = -1; dx <= 1; dx++) {
        let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
        let cell = (cc.y * W + cc.x) * GSTR;
        let cnt = min(grid[cell], GCAP);
        for (var L = 0u; L < cnt; L++) {
          let gf = grid[gE(cell, L)]; if (gf == 0u) { continue; }
          let j = i32(gf) - 1; if (j == i || j >= 262144) { continue; }
          let r = length(cur[j * 8].xy - pos); if (r > 1.5) { continue; }
          if (ri(cur[j * 8 + 1].x) == mat) { let pv = atomicLoad(&pg[j * 4 + 3]); heD = min(heD, f32(pv & 32767) * 0.1 + r); heM = max(heM, f32(pv >> 15u) * 0.1); heN += 1; }
        }
      }
    }
    let d = select(min(heD, 3000.0), 0.0, heN < 8); let M = max(min(heM, 3000.0), d);
    atomicStore(&pg[i * 4 + 3], (i32(M * 10.0) << 15u) | i32(d * 10.0));
    return;
  }
  if (u.full == 0u) { return; }
  // 고체: 지난 단계에 받은 충격이 없으면 끝
  if (atomicLoad(&pg[i * 4 + shR]) == 0) { return; }
  let sv = atomicExchange(&pg[i * 4 + shR], 0);
  let shIn = f32(sv >> 15u) * 1e-3; let shL = f32(sv & 32767) * 0.1;
  if (shIn <= 0.0) { return; }
  // 넘기기: 맞닿은 고체 이웃에 한 칸 약해진 값으로 (깨진 조각 사이로도, 고정 벽·폭약으로는 안 감)
  let shFwd = shIn * SH_A * exp(-1.0 / max(SH_LK * shL, 0.3));
  // 한 칸 갈 때마다 펄스 길이도 SH_LSH칸씩 줄인다: 2차원으로 퍼지며 약해지는 몫 대신 거리 상한을 둔다 (장약 두께의 약 3배 너머로는 안 감).
  // 예전엔 고정 구조가 이어져 있으면 감쇠가 느린 큰 장약의 충격이 장면 끝까지 번질 수 있었다
  let shL2 = shL - SH_LSH;
  if (shFwd > SH_MIN && shL2 > 0.0) {
    let e = shEnc(shFwd, shL2);
    for (var dy = -1; dy <= 1; dy++) {
      for (var dx = -1; dx <= 1; dx++) {
        let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
        let cell = (cc.y * W + cc.x) * GSTR;
        let cnt = min(grid[cell], GCAP);
        for (var L = 0u; L < cnt; L++) {
          let gf = grid[gE(cell, L)]; if (gf == 0u) { continue; }
          let j = i32(gf) - 1; if (j == i || j >= 262144) { continue; }
          if (length(cur[j * 8].xy - pos) > 1.3) { continue; }
          let mj = ri(cur[j * 8 + 1].x); if (mj <= 0 || mj >= NM) { continue; }
          let n0 = MT(mj, 0);
          if (ri(n0.x) == 1 && n0.z < 1e5 && EXG(mj).x <= 0.0) { atomicMax(&pg[j * 4 + shW], e); }
        }
      }
    }
  }
  // 손상: 깨는 문턱(파쇄와 같은 R·BRIS_K·SH_K)을 넘으면 체력 0 (다음 세부 단계에 phys가 깬다). 그 아래라도 SH_ACC배를 넘으면 조금씩 금이 쌓인다
  let shT = MT(mat, 5).x * BRIS_K * SH_K;
  var hp = Q.z;
  if (shIn > shT) { hp = min(hp, 0.0); } else if (shIn > SH_ACC * shT) { hp -= m0.z * SH_KD * shIn / shT; }
  if (hp != Q.z) { cur[i * 8 + 1].z = hp; slp[blk(pos)] = step; }
}

// 간접 디스패치 인자: phys가 고폭약 폭굉·생성 가스를 보면 pg[PG_CTL+7]을 64로 올린다. 0보다 크면 이번 세부 단계에 돌고 하나 줄인다
@group(0) @binding(6) var<storage, read_write> args: array<u32>;
@compute @workgroup_size(1)
fn mkargs() {
  let k = atomicLoad(&pg[PG_CTL + 7]);
  if (k > 0) { args[0] = (min(u.count, 262144u) + 127u) / 128u; atomicStore(&pg[PG_CTL + 7], k - 1); } else { args[0] = 0u; }
  args[1] = 1u; args[2] = 1u;
}
