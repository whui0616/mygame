// 공기 막힘: 고체가 공기 격자(4칸 단위)의 압력·바람·산소를 막게 한다.
// 1) mark: 입자마다 자기 자리 화소(2x2)에 막힘 비트를 남긴다. 4 고체, 2 액체, 1 가루 (공기 면에 씀).
//    입자 중심 화소 하나에는 8 고체, 16 가루를 더 남긴다 (gaswall.wgsl: 불·연기 입자 막기)
// 2) faces: 공기 칸마다 오른쪽·아래 이웃 칸과의 사이 면이 얼마나 열려 있는지(0~1)를 구한다.
//    칸 중심에서 이웃 칸 중심까지 화소 줄 4개를 따라가며 화소 투과율을 곱하고, 4줄의 평균을 낸다.
//    칸 중심 사이 선분은 평면을 빈틈없이 덮으므로 1화소 두께의 얇은 벽도 반드시 어떤 면을 끊는다.
//    줄 단위라 벽에 1화소 틈이 있으면 그 면은 1/4만 열린다(틈 너비에 비례하는 흐름).
// 투과율: 고체 0, 액체 화소당 0.5(기체는 액체를 못 지나가지만 액체가 밀려나며 압력을 전한다),
//         가루 화소당 0.75(알갱이 사이 틈으로 기체가 스며 나간다. 두꺼울수록 기하급수로 줄어든다).
// 회로 스레드의 구역 벽 중 입자를 막는 벽(막는 벽, 액체만, 가루만, 닫힌 전기 문)은 그 칸 전체를 막는다.
struct WU { count: u32, aw: i32, ah: i32, walls: i32, nc: i32, p0: i32, p1: i32, p2: i32 };
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> cur: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> mask: array<atomic<u32>>;
@group(0) @binding(3) var<storage, read_write> faces: array<vec2<f32>>;
@group(0) @binding(4) var<storage, read> walls: array<vec4<f32>>;
@group(0) @binding(5) var<uniform> u: WU;
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }

@compute @workgroup_size(128)
fn mark(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let o = i32(gid.x) * 8;
  let Q = cur[o + 1]; let mat = ri(Q.x); if (mat <= 0 || mat >= NM) { return; }
  let fl = ri(cur[o + 2].y); if ((fl & F_DET) != 0) { return; }
  let kind = ri(MT(mat, 0).x);
  var lv = 0u; var cb = 0u;
  if (kind == 1) { lv = 4u; cb = 8u; } else if (kind == 3) { lv = 2u; } else if (kind == 2) { lv = 1u; cb = 16u; }
  if (lv == 0u) { return; }
  // 폭약은 막지 않는다 (덩어리 속에서 먼저 터진 입자의 가스가 아직 안 터진 이웃에 갇히지 않게)
  if (MT(mat, 3).y > 0.0) { return; }
  let pc = vec2<i32>(floor(cur[o].xy));
  if (cb != 0u && pc.x >= 0 && pc.y >= 0 && pc.x < W && pc.y < H) { atomicOr(&mask[pc.y * W + pc.x], cb); }
  let p0 = vec2<i32>(floor(cur[o].xy - 0.5));
  for (var dy = 0; dy < 2; dy++) {
    for (var dx = 0; dx < 2; dx++) {
      let q = p0 + vec2<i32>(dx, dy);
      if (q.x < 0 || q.y < 0 || q.x >= W || q.y >= H) { continue; }
      atomicOr(&mask[q.y * W + q.x], lv);
    }
  }
}

fn tr(x: i32, y: i32) -> f32 {
  if (x < 0 || y < 0 || x >= W || y >= H) { return 1.0; }
  let lv = atomicLoad(&mask[y * W + x]);
  if ((lv & 4u) != 0u) { return 0.0; }
  if ((lv & 2u) != 0u) { return 0.5; }
  if ((lv & 1u) != 0u) { return 0.75; }
  return 1.0;
}
// 구역 벽 (circuit.wgsl의 막힘 규칙 중 기체를 막는 것)
fn wallShut(c: vec2<i32>) -> bool {
  if (u.walls == 0) { return false; }
  let id = c.y * u.aw + c.x;
  let t = ri(walls[id].x);
  if (t == 1 || t == 2 || t == 3) { return true; }
  if (t == 8) { return walls[u.nc + id].y <= 0.0 && walls[2 * u.nc + id].y <= 0.0; }
  return false;
}

@compute @workgroup_size(8, 8)
fn face(@builtin(global_invocation_id) gid: vec3<u32>) {
  let c = vec2<i32>(gid.xy); if (c.x >= u.aw || c.y >= u.ah) { return; }
  let shut = wallShut(c);
  var oR = 1.0; var oD = 1.0;
  if (c.x + 1 < u.aw) {
    var s = 0.0;
    for (var k = 0; k < 4; k++) {
      let y = c.y * 4 + k; var t = 1.0;
      for (var i = 0; i < 4; i++) { t *= tr(c.x * 4 + 2 + i, y); }
      s += t;
    }
    oR = select(s * 0.25, 0.0, shut || wallShut(c + vec2<i32>(1, 0)));
  }
  if (c.y + 1 < u.ah) {
    var s = 0.0;
    for (var k = 0; k < 4; k++) {
      let x = c.x * 4 + k; var t = 1.0;
      for (var i = 0; i < 4; i++) { t *= tr(x, c.y * 4 + 2 + i); }
      s += t;
    }
    oD = select(s * 0.25, 0.0, shut || wallShut(c + vec2<i32>(0, 1)));
  }
  faces[c.y * u.aw + c.x] = vec2<f32>(oR, oD);
}
