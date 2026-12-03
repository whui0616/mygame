// 새 입자를 빈 칸(slot)에 쓴다. 기록 하나 = vec4 4개: [slot, -, -, -], P, Q, R.
@group(0) @binding(0) var<storage, read_write> cur: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> recs: array<vec4<f32>>;
@group(0) @binding(2) var<uniform> cnt: vec4<u32>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= cnt.x) { return; }
  let r = gid.x * 4u;
  let s = u32(recs[r].x + 0.5); let b = s * 8u;
  let P = recs[r + 1u];
  cur[b] = P; cur[b + 1u] = recs[r + 2u]; cur[b + 2u] = recs[r + 3u];
  cur[b + 3u] = vec4<f32>(0.0); cur[b + 4u] = vec4<f32>(0.0); cur[b + 5u] = vec4<f32>(0.0); cur[b + 6u] = vec4<f32>(0.0);
  cur[b + 7u] = vec4<f32>(P.xy, 0.0, 0.0);
}
