// ---- 산소 마당 갱신 (한 프레임에 한 번, 공기 칸마다)
struct OU { aw: i32, ah: i32, d: f32, k: f32 };
@group(0) @binding(0) var<storage, read> o2in: array<f32>;
@group(0) @binding(1) var<storage, read_write> o2out: array<f32>;
@group(0) @binding(2) var<storage, read> consR: array<u32>;
@group(0) @binding(3) var<storage, read> occR: array<u32>;
@group(0) @binding(4) var tAir: texture_2d<f32>;
@group(0) @binding(5) var<uniform> ou: OU;
// 공기 칸 사이 면의 열림 (airwall.wgsl): 얇은 고체 벽도 산소 확산을 막는다
@group(0) @binding(6) var<storage, read> faces: array<vec2<f32>>;
fn faceTo(c: vec2<i32>, k: i32) -> f32 {
  if (k == 0) { return faces[c.y * ou.aw + c.x].x; }
  if (k == 1) { return faces[c.y * ou.aw + c.x - 1].x; }
  if (k == 2) { return faces[c.y * ou.aw + c.x].y; }
  return faces[(c.y - 1) * ou.aw + c.x].y;
}
fn openAt(c: vec2<i32>) -> f32 { return 1.0 - clamp(f32(occR[c.y * ou.aw + c.x]) / 13.0, 0.0, 1.0); }
fn oAt(c: vec2<i32>) -> f32 { return o2in[c.y * ou.aw + c.x]; }
fn oSample(p: vec2<f32>) -> f32 {
  let q = clamp(p - 0.5, vec2<f32>(0.0), vec2<f32>(f32(ou.aw - 1), f32(ou.ah - 1)));
  let a = vec2<i32>(floor(q)); let f = q - vec2<f32>(a); let b2 = min(a + 1, vec2<i32>(ou.aw - 1, ou.ah - 1));
  return mix(mix(oAt(a), oAt(vec2<i32>(b2.x, a.y)), f.x), mix(oAt(vec2<i32>(a.x, b2.y)), oAt(b2), f.x), f.y);
}
@compute @workgroup_size(8, 8)
fn o2step(@builtin(global_invocation_id) gid: vec3<u32>) {
  let c = vec2<i32>(gid.xy); if (c.x >= ou.aw || c.y >= ou.ah) { return; }
  let i = c.y * ou.aw + c.x;
  let op = openAt(c);
  var o = oAt(c);
  // 바람에 실려 옴 (열린 칸만)
  let v = textureLoad(tAir, c, 0).xy;
  if (op > 0.2) { o = mix(o, oSample(vec2<f32>(c) + 0.5 - v * 4.0), op); }
  // 확산: 막힌 칸(고체·가루·액체로 찬 칸)은 통하지 않는다. 화면 가장자리는 바깥 공기(1.0)
  var s = 0.0;
  let ns = array<vec2<i32>, 4>(vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1));
  for (var k = 0; k < 4; k++) {
    let n = c + ns[k];
    if (n.x < 0 || n.y < 0 || n.x >= ou.aw || n.y >= ou.ah) { s += op * (1.0 - o); }
    else { s += min(op, openAt(n)) * faceTo(c, k) * (oAt(n) - o); }
  }
  o += ou.d * s;
  o -= f32(consR[i]) * ou.k;
  o2out[i] = clamp(o, 0.0, 1.0);
}
