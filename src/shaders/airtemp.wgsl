// 공기 온도: 공기 칸(4×4 입자 칸, 깊이 1칸)마다 주변보다 더 가진 열 E(J)를 둔다. 한 프레임에 한 번.
// - 공기 열용량 C = 실제 공기(1.204 kg/m³ × 1005 J/kg·K) × 그 칸에서 입자가 차지하지 않은 부피 비율
// - 입자가 대류로 내준(받은) 열은 phys.wgsl이 acc(µJ, 정수)에 더하고 빼며, 여기서 E에 넣는다 (양쪽 열량이 같다)
// - 바람에 실려 감: 칸 사이 면마다 같은 흐름을 양쪽이 똑같이 계산하는 상류 방식이라 열이 생기거나 사라지지 않는다
// - 섞임(난류 확산): 면을 통해 온도 차에 비례. 고체에 막힌 면(airwall faces)으로는 실려 가지도 섞이지도 않는다
// - 맨 위 줄은 하늘로 열려 있어 조금씩 주변 온도로 돌아간다. 모든 칸이 판 앞뒤로도 아주 조금씩 식는다 (그만큼은 세계 밖으로 나간 열)
// 결과 tc = (공기 온도 °C, 열용량 J/K): phys(대류), field air1(더운 공기 부력), 그리기(온도 보기)가 읽는다.
struct TU { aw: i32, ah: i32, kd: f32, sky: f32, c0: f32, p0: f32, p1: f32, p2: f32 };
@group(0) @binding(0) var<storage, read> eIn: array<f32>;
@group(0) @binding(1) var<storage, read_write> eOut: array<f32>;
@group(0) @binding(2) var<storage, read_write> acc: array<atomic<i32>>;
@group(0) @binding(3) var<storage, read_write> tc: array<vec2<f32>>;
@group(0) @binding(4) var<storage, read> amask: array<u32>;
@group(0) @binding(5) var<storage, read> faces: array<vec2<f32>>;
@group(0) @binding(6) var tAir: texture_2d<f32>;
@group(0) @binding(7) var<uniform> u: TU;

fn cap(c: vec2<i32>) -> f32 {
  var n = 0.0;
  for (var y = 0; y < 4; y++) { for (var x = 0; x < 4; x++) {
    let q = c * 4 + vec2<i32>(x, y);
    if (q.x < W && q.y < H && (amask[q.y * W + q.x] & 7u) == 0u) { n += 1.0; }
  } }
  return u.c0 * max(n / 16.0, 0.06);
}
fn idx(c: vec2<i32>) -> i32 { return c.y * u.aw + c.x; }
fn vel(c: vec2<i32>) -> vec2<f32> { return textureLoad(tAir, c, 0).xy; }
// 면 하나를 지나는 열 (a → b 쪽이 +). 양쪽 칸이 같은 값을 얻는다.
fn flux(a: vec2<i32>, b: vec2<i32>, axis: i32, open: f32, ca: f32, cb: f32) -> f32 {
  if (open <= 0.0) { return 0.0; }
  let ea = eIn[idx(a)]; let eb = eIn[idx(b)];
  var uf = 0.0;
  if (axis == 0) { uf = (vel(a).x + vel(b).x) * 2.0; } else { uf = (vel(a).y + vel(b).y) * 2.0; }
  uf = clamp(uf * open, -0.24, 0.24);
  let adv = select(uf * eb, uf * ea, uf > 0.0);
  let mix = u.kd * open * min(ca, cb) * (ea / ca - eb / cb);
  return adv + mix;
}

@compute @workgroup_size(8, 8)
fn step(@builtin(global_invocation_id) gid: vec3<u32>) {
  let c = vec2<i32>(gid.xy); if (c.x >= u.aw || c.y >= u.ah) { return; }
  let i = idx(c);
  let C = cap(c);
  var e = eIn[i];
  let f = faces[i];
  if (c.x + 1 < u.aw) { let n = c + vec2<i32>(1, 0); e -= flux(c, n, 0, f.x, C, cap(n)); }
  if (c.x > 0) { let n = c - vec2<i32>(1, 0); e += flux(n, c, 0, faces[idx(n)].x, cap(n), C); }
  if (c.y + 1 < u.ah) { let n = c + vec2<i32>(0, 1); e -= flux(c, n, 1, f.y, C, cap(n)); }
  if (c.y > 0) { let n = c - vec2<i32>(0, 1); e += flux(n, c, 1, faces[idx(n)].y, cap(n), C); }
  e += f32(atomicExchange(&acc[i], 0)) * 1e-6;
  if (c.y == 0) { e -= e * u.sky; }
  // 판 앞뒤(깊이 방향)와 벽으로 조금씩 빠지는 열: 뜨거운 공기도 몇 초면 식는다 (p0 = 프레임당 비율)
  e -= e * u.p0;
  eOut[i] = e;
  tc[i] = vec2<f32>(clamp(AMB + e / C, -273.0, 9000.0), C);
}
