// 새 입자를 빈 칸(slot)에 쓴다. 기록 하나 = vec4 4개: [slot, 가져갈 수증기 µg, 공기 칸 번호, -], P, Q, R.
// 가져갈 수증기가 있으면(공기 습기가 맺혀 생기는 물방울) 그 공기 칸 vpool에서 음수가 되지 않게 가져간다.
// 그 사이 바람에 실려 가 모자라면 입자를 만들지 않는다 (빈 칸으로 남아 CPU가 나중에 다시 쓴다): 질량이 생기지 않는다.
@group(0) @binding(0) var<storage, read_write> cur: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> recs: array<vec4<f32>>;
@group(0) @binding(2) var<uniform> cnt: vec4<u32>;
@group(0) @binding(3) var<storage, read_write> vpool: array<atomic<i32>>;
fn take(c: u32, ug: i32) -> bool {
  var old = atomicLoad(&vpool[c]);
  var ok = false;
  for (var n = 0; n < 64; n++) {
    if (old < ug) { break; }
    let r = atomicCompareExchangeWeak(&vpool[c], old, old - ug);
    if (r.exchanged) { ok = true; break; }
    old = r.old_value;
  }
  return ok;
}
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= cnt.x) { return; }
  let r = gid.x * 4u;
  let h = recs[r];
  let s = u32(h.x + 0.5); let b = s * 8u;
  let P = recs[r + 1u];
  let ug = i32(h.y + 0.5);
  if (ug > 0 && !take(u32(h.z + 0.5), ug)) {
    for (var k = 0u; k < 8u; k++) { cur[b + k] = vec4<f32>(0.0); }
    return;
  }
  cur[b] = P; cur[b + 1u] = recs[r + 2u]; cur[b + 2u] = recs[r + 3u];
  cur[b + 3u] = vec4<f32>(0.0); cur[b + 4u] = vec4<f32>(0.0); cur[b + 5u] = vec4<f32>(0.0); cur[b + 6u] = vec4<f32>(0.0);
  cur[b + 7u] = vec4<f32>(P.xy, 0.0, 0.0);
}
