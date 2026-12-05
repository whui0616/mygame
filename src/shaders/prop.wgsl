// 속성 도구 패스: 영역 안의 입자 값 하나를 바꾸거나 없앤다. 물리 계산 전에 A 버퍼에 바로 쓴다.
// area 0 = 원(tp, tr), 1 = 사각형(rect), 2 = 칸 표시(mask, 칸마다 0/1)
// mode 0 = 값 지정, 1 = 더하기, 2 = 없애기, 3 = 다른 재질과의 결합 끊기 (떼기 도구. 상대 쪽 결합은 phys가 되돌림 확인에서 같이 버린다)
struct PropU {
  tp: vec2<f32>, tr: f32, area: i32,
  rect: vec4<f32>,
  slot: u32, comp: u32, mode: i32, only: i32,
  value: f32, count: u32, w: u32, h: u32,
};
@group(0) @binding(0) var<storage, read_write> st: array<vec4<f32>>;
@group(0) @binding(1) var<uniform> u: PropU;
@group(0) @binding(2) var<storage, read> mask: array<u32>;

@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  let i = gid.x;
  if (i >= u.count) { return; }
  let b = i * 8u;
  let q = st[b + 1u];
  if (q.x < 0.5) { return; }
  if (u.only >= 0 && i32(q.x + 0.5) != u.only) { return; }
  let pos = st[b].xy;
  var inside = false;
  if (u.area == 0) { inside = length(pos - u.tp) <= u.tr; }
  else if (u.area == 1) { inside = pos.x >= u.rect.x && pos.x < u.rect.z && pos.y >= u.rect.y && pos.y < u.rect.w; }
  else {
    let cx = i32(floor(pos.x)); let cy = i32(floor(pos.y));
    if (cx >= 0 && cy >= 0 && cx < i32(u.w) && cy < i32(u.h)) { inside = mask[u32(cy) * u.w + u32(cx)] != 0u; }
  }
  if (!inside) { return; }
  if (u.mode == 2) {
    let z = vec4<f32>(0.0);
    st[b] = vec4<f32>(pos, 0.0, 0.0);
    for (var k = 1u; k < 8u; k++) { st[b + k] = z; }
    return;
  }
  if (u.mode == 3) {
    let me = i32(q.x + 0.5);
    for (var h = 0u; h < 2u; h++) {
      var B = st[b + 3u + h]; var L = st[b + 5u + h];
      for (var k = 0u; k < 4u; k++) {
        if (B[k] < 0.5) { continue; }
        let j = u32(B[k] + 0.5) - 1u; if (j >= u.count) { continue; }
        if (i32(st[j * 8u + 1u].x + 0.5) != me) { B[k] = 0.0; L[k] = 0.0; }
      }
      st[b + 3u + h] = B; st[b + 5u + h] = L;
    }
    return;
  }
  var v = st[b + u.slot];
  var nv = u.value;
  if (u.mode == 1) { nv = v[u.comp] + u.value; }
  v[u.comp] = nv;
  st[b + u.slot] = v;
}
