// 공기 습기: 공기 칸(4×4 입자 칸)마다 수증기 양(g)을 둔다. 한 프레임에 한 번, 공기 온도(airtemp) 다음.
// - 화면은 깊이 VD칸(약 1 m) 방의 단면으로 본다: 그 방 공기 전체가 수증기를 담는다 (깊이 1칸 공기만으로는 칸당 0.35 mg이라 김을 못 담는다)
// - 입자와 주고받는 몫은 pool(µg, 정수 atomic)이다. 공기 단계 끝에 칸의 수증기를 전부 pool에 넣고, 다음 공기 단계 처음에 다시 걷는다.
//   phys.wgsl은 그 사이에 atomicAdd로 넣고(증기 입자가 식어 공기에 섞임), 음수가 되지 않게 가져간다(차가운 면에 맺힘). 정수라 질량이 정확히 보존된다.
// - 바람에 실려 감과 섞임은 airtemp와 같은 상류 방식(면마다 양쪽이 같은 흐름을 계산): 생기거나 사라지지 않는다. 막힌 면으로는 못 지나간다.
// - 하늘·판 앞뒤로 빠지지 않는다 (질량 보존).
// 결과 hum = (수증기 g, 이슬점 °C): phys(맺힘), 그리기·돋보기가 읽는다.
struct VU { aw: i32, ah: i32, kd: f32, vd: f32, c0: f32, p0: f32, p1: f32, p2: f32 };
@group(0) @binding(0) var<storage, read_write> vIn: array<i32>;
@group(0) @binding(2) var<storage, read_write> pool: array<atomic<i32>>;
@group(0) @binding(3) var<storage, read_write> hum: array<vec2<f32>>;
@group(0) @binding(4) var<storage, read> amask: array<u32>;
@group(0) @binding(5) var<storage, read> faces: array<vec2<f32>>;
@group(0) @binding(6) var tAir: texture_2d<f32>;
@group(0) @binding(7) var<storage, read> tc: array<vec2<f32>>;
@group(0) @binding(8) var<uniform> u: VU;

fn idx(c: vec2<i32>) -> i32 { return c.y * u.aw + c.x; }
fn free(c: vec2<i32>) -> f32 {
  var n = 0.0;
  for (var y = 0; y < 4; y++) { for (var x = 0; x < 4; x++) {
    let q = c * 4 + vec2<i32>(x, y);
    if (q.x < W && q.y < H && (amask[q.y * W + q.x] & 7u) == 0u) { n += 1.0; }
  } }
  return max(n / 16.0, 0.06);
}
fn vel(c: vec2<i32>) -> vec2<f32> { return textureLoad(tAir, c, 0).xy; }

// 1) 걷기: pool(µg)에 모인 것을 칸 수증기로 옮긴다
@compute @workgroup_size(8, 8)
fn collect(@builtin(global_invocation_id) gid: vec3<u32>) {
  let c = vec2<i32>(gid.xy); if (c.x >= u.aw || c.y >= u.ah) { return; }
  let i = idx(c);
  vIn[i] = atomicExchange(&pool[i], 0);
}
fn g(c: vec2<i32>) -> f32 { return f32(vIn[idx(c)]) * 1e-6; }

// 면 하나를 지나는 수증기 µg (a → b 쪽이 +). 양쪽 칸이 같은 식·같은 반올림으로 같은 정수를 얻어 정확히 보존된다.
// 섞임은 농도(g/자유 부피) 차에 비례. 가진 것보다 많이 내보내지 않게 한 면에 그 칸의 1/4까지만
fn flux(a: vec2<i32>, b: vec2<i32>, axis: i32, open: f32, fa: f32, fb: f32) -> i32 {
  if (open <= 0.0) { return 0; }
  let va = g(a); let vb = g(b);
  var uf = 0.0;
  if (axis == 0) { uf = (vel(a).x + vel(b).x) * 2.0; } else { uf = (vel(a).y + vel(b).y) * 2.0; }
  uf = clamp(uf * open, -0.24, 0.24);
  let adv = select(uf * vb, uf * va, uf > 0.0);
  let mix = u.kd * open * min(fa, fb) * (va / fa - vb / fb);
  let fl = clamp(adv + mix, -0.25 * vb, 0.25 * va);
  return i32(round(fl * 1e6));
}

// 이슬점 °C: 수증기 분압 e = ρv·Rv·T, Magnus 식(물 위). 1기압을 넘는 분압은 끓는점(100°C)으로 둔다
fn dew(g: f32, fr: f32, tK: f32) -> f32 {
  let rho = g * 1e-3 / (u.c0 * fr * u.vd);
  let e = rho * 461.5 * max(tK, 150.0);
  if (e < 1.0) { return -100.0; }
  let k = log(e / 611.2);
  return clamp(243.12 * k / (17.62 - k), -100.0, 100.0);
}

// 2) 나르기: 바람·섞임을 정수 µg로 주고받고, 결과를 pool에 둔다
@compute @workgroup_size(8, 8)
fn step(@builtin(global_invocation_id) gid: vec3<u32>) {
  let c = vec2<i32>(gid.xy); if (c.x >= u.aw || c.y >= u.ah) { return; }
  let i = idx(c);
  let F = free(c);
  var v = vIn[i];
  let f = faces[i];
  if (c.x + 1 < u.aw) { let n = c + vec2<i32>(1, 0); v -= flux(c, n, 0, f.x, F, free(n)); }
  if (c.x > 0) { let n = c - vec2<i32>(1, 0); v += flux(n, c, 0, faces[idx(n)].x, free(n), F); }
  if (c.y + 1 < u.ah) { let n = c + vec2<i32>(0, 1); v -= flux(c, n, 1, f.y, F, free(n)); }
  if (c.y > 0) { let n = c - vec2<i32>(0, 1); v += flux(n, c, 1, faces[idx(n)].y, free(n), F); }
  atomicStore(&pool[i], v);
  let gv = f32(v) * 1e-6;
  hum[i] = vec2<f32>(gv, dew(gv, F, tc[i].x + 273.15));
}
