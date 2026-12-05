// 폭굉 번짐 (detspread.rs). 고폭약의 반응 면은 폭속 D(TNT 6,900 m/s)로 번져 세부 단계(dt=1, 0.35 ms) 하나에 2 m 넘게 간다.
// phys는 F_DET 이웃(1.5칸 안)이 있어야 다음 세부 단계에 터지므로 세부 단계마다 1~2칸(약 50 m/s)만 번졌다.
// 여기서는 이번 세부 단계에 터진 고폭약 입자마다 사방으로 광선을 쏘아, 이어진 폭약(빈 칸 2칸까지 건너뜀)을 따라
// D × (이 세부 단계 시간)만큼 떨어진 곳까지의 폭약에 F_DETGO를 붙인다. phys가 다음 세부 단계에 그 입자를 터뜨린다.
// 슬로모션(dt 작음)에선 그만큼 짧게 번져 게임 시간대로 같은 속도다. 폭연 폭약(흑색 화약·가스)은 건드리지 않는다.
struct DU { count: u32, nray: u32, dt: f32, sub: f32 };
@group(0) @binding(0) var<storage, read_write> cur: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> grid: array<u32>;
@group(0) @binding(2) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> slp: array<u32>;
@group(0) @binding(4) var<uniform> u: DU;
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
fn EX(m: i32, k: i32) -> vec4<f32> { return matT[NM * MTW + m * 2 + k]; }
// 폭굉하는 고폭약 (폭속 > 0, 폭연 지연 없음)
fn heMat(m: i32) -> bool { return m > 0 && m < NM && MT(m, 3).y > 0.0 && EX(m, 0).w <= 0.0 && EX(m, 1).w > 0.0; }
const RMAX: f32 = 256.0;

@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  let i = gid.x; if (i >= u.count) { return; }
  let R = cur[i * 8u + 2u]; let fl = ri(R.y);
  if ((fl & F_DET) == 0) { return; }
  let Q = cur[i * 8u + 1u];
  let om = ri(Q.w) - 1000; if (!heMat(om)) { return; }
  // 이 세부 단계 시간 동안 반응 면이 가는 칸 수 (1.5칸은 phys가 이미 번진다)
  let reach = min(EX(om, 1).w * u.dt / (60.0 * u.sub) / CELL_M, RMAX);
  if (reach <= 1.5) { return; }
  let p0 = cur[i * 8u].xy;
  let a0 = f32(pcg(i * 7919u + slp[SLP_STEP]) % 1000u) / 1000.0;
  let step = slp[SLP_STEP];
  for (var r = 0u; r < u.nray; r++) {
    let ang = (f32(r) + a0) / f32(u.nray) * 6.2831853;
    let d = vec2<f32>(cos(ang), sin(ang));
    var gap = 0; var t = 0.7;
    loop {
      if (t > reach) { break; }
      let q = vec2<i32>(floor(p0 + d * t));
      if (q.x < 0 || q.y < 0 || q.x >= W || q.y >= H) { break; }
      let cell = q.y * W + q.x;
      let n = min(grid[cell], GCAP);
      var ex = false;
      for (var k = 0u; k < n; k++) {
        let j = grid[gE(cell, k)] - 1u;
        let Qj = cur[j * 8u + 1u]; let mj = ri(Qj.x);
        let Rj = cur[j * 8u + 2u]; let flj = ri(Rj.y);
        if ((flj & F_DET) != 0 && heMat(ri(Qj.w) - 1000)) { ex = true; continue; }
        if (heMat(mj)) {
          ex = true;
          if ((flj & F_DETGO) == 0) {
            cur[j * 8u + 2u].y = f32(flj | F_DETGO);
            slp[blk(cur[j * 8u].xy)] = step;   // 잠든 장약도 깨워 다음 세부 단계에 터지게
          }
        }
      }
      if (ex) { gap = 0; } else { gap += 1; if (gap > 2) { break; } }
      t += 0.7;
    }
  }
}

