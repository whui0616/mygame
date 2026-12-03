// 입자를 1칸 격자에 넣는다. 칸마다 [개수, 입자1+1, 입자2+1, 입자3+1].
@group(0) @binding(0) var<storage, read> cur: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> grid: array<atomic<u32>>;
@group(0) @binding(2) var<uniform> cnt: vec4<u32>;

@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= cnt.x) { return; }
  let i = gid.x;
  let mt = cur[i * 8u + 1u].x;
  if (mt < 0.5 || ri(mt) == M_PHOTON) { return; } // 빛 입자는 칸을 차지하지 않는다
  let p = cur[i * 8u].xy;
  let c = clamp(vec2<i32>(floor(p)), vec2<i32>(0), vec2<i32>(W - 1, H - 1));
  let cell = u32((c.y * W + c.x) * GSTR);
  let k = atomicAdd(&grid[cell], 1u);
  if (k < GCAP) { atomicStore(&grid[gE(i32(cell), k)], i + 1u); }
}
