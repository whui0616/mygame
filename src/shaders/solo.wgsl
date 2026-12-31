// 홀로 나는 빠른 낱개 조각 (SOLO_MARCH, phys 바로 뒤 세부 단계마다): phys가 목록(sol)에 넣은 후보만 본다 (간접 디스패치, 후보 없으면 0개).
// 1.3칸 안에 '맞설' 이웃(덩어리 입자, 고정 입자, 상대 속도가 큰 입자)이 없으면 F_SOLO를 달고, 한 단계 이동이 0.5칸을 넘으면
// phys가 옮긴 0.5칸 뒤로 0.5칸씩 칸 격자를 보며 남은 거리를 나아간다. 이 조각들은 세부 단계 쪼갬 속도(sleep.wgsl·엔진)에서 빠지니,
// 조각 하나 때문에 화면 전체를 잘게 쪼개지 않아도 칸을 건너뛰지 않는다.
// 앞길에 맞설 입자가 보이면 그 앞에서 멈추고 F_SOLO를 지워 다음 프레임 쪼갬이 이 조각 속도를 다시 본다(다가가 부딪히는 건 잘게).
// 지금 자리에 이미 맞설 이웃이 있으면 보통 이동(phys 0.5칸 상한) 그대로이고, 막힌 금속 낱개는 phys와 같은 속도 상한을 건다
// (예전 cbb04ff는 이 상한을 빼먹어 막힌 강철 낱개가 큰 단계에서 결합·접촉 용수철에 튀어 거꾸로 60 m/s로 날았다)
@group(0) @binding(0) var<storage, read_write> nxt: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> grid: array<u32>;
@group(0) @binding(2) var<uniform> u: PU;
@group(0) @binding(3) var<storage, read> sol: array<u32>;
// SOLO_SOFT: 맞설 이웃이 낱알(덩어리도 고정도 아님)뿐이면 2를 준다: 그 앞에서 멈춰 보통 충돌을 받되, 화면 전체의 쪼갬은 부르지 않는다.
// 예전엔 유폭 파편 구름에서 낱알 둘이 스치기만 해도 화면 전체를 100배 넘게 쪼개 게임 시간이 느려졌다. 덩어리·고정 입자(장갑·벽)가 있으면 1: 예전처럼 잘게
fn foe(i: i32, q: vec2<f32>, vel: vec2<f32>, dt: f32) -> i32 {
  var res = 0;
  let cq = vec2<i32>(floor(q));
  for (var dy = -1; dy <= 1; dy++) { for (var dx = -1; dx <= 1; dx++) {
    let cc = cq + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
    let cell = (cc.y * W + cc.x) * GSTR; let cn = min(grid[cell], GCAP);
    for (var L = 0u; L < cn; L++) {
      let gf = grid[gE(cell, L)]; if (gf == 0u) { continue; } let j = i32(gf) - 1; if (j == i) { continue; }
      if (ri(nxt[j * 8 + 1].x) == 0) { continue; }
      let Pq = nxt[j * 8]; let Rq = nxt[j * 8 + 2];
      // 같이 나는 조각(덩어리 아님, 고정 아님, 상대 속도 작음)은 맞설 이웃이 아니다: 빠른 파편은 둘셋씩 붙어 난다
      if (Rq.x < 0.5 && (ri(Rq.y) & F_PIN) == 0 && length(Pq.zw - vel) * dt <= 0.05) { continue; }
      if (length(Pq.xy - q) < 1.3) { if (!SOLO_SOFT || Rq.x >= 0.5 || (ri(Rq.y) & F_PIN) != 0) { return 1; } res = 2; }
    } } }
  return res;
}
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  let n = min(sol[0], arrayLength(&sol) - 5u);
  let k = gid.x; if (k >= n) { return; }
  let dt = select(1.0, u.dt, u.dt > 0.0 && u.dt < 1.0);
  let e = sol[k + 5u]; let i = i32(e & 0x7fffffffu); let o = i * 8;
  var P = nxt[o]; var R = nxt[o + 2]; if (ri(nxt[o + 1].x) == 0) { return; }
  let vel = P.zw; let ml = length(vel) * dt;
  let f0 = foe(i, P.xy, vel, dt);
  if (f0 != 0) {
    if ((e & 0x80000000u) != 0u && ml > 0.5) { nxt[o] = vec4<f32>(P.xy, vel * (0.5 / ml)); }
    else if (f0 == 2) { R.y = f32(ri(R.y) | F_SOLO); nxt[o + 2] = R; }
    return;
  }
  var fl = ri(R.y) | F_SOLO;
  if (ml > 0.5) {
    let dir = vel / length(vel); var q = P.xy; var went = 0.5; var hit = false;
    for (var s = 0u; s < SOLO_MAX; s++) {
      let st = min(0.5, ml - went); if (st <= 1e-4) { break; }
      let qn = q + dir * st;
      if (qn.x < 0.5 || qn.y < 0.5 || qn.x > f32(W) - 0.5 || qn.y > f32(H) - 0.5) { break; }
      let f1 = foe(i, qn, vel, dt); if (f1 != 0) { hit = f1 == 1; break; }
      q = qn; went += st;
    }
    if (hit) { fl = fl & ~F_SOLO; }
    nxt[o] = vec4<f32>(q, P.zw);
  }
  R.y = f32(fl); nxt[o + 2] = R;
}
