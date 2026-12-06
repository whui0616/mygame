// 입자를 1칸 격자에 넣는다. 칸마다 [개수, 입자1+1, 입자2+1, 입자3+1].
@group(0) @binding(0) var<storage, read> cur: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> grid: array<atomic<u32>>;
@group(0) @binding(2) var<uniform> cnt: vec4<u32>;
// 칸이 넘쳐(GCAP 넘게) 못 들어간 입자 표시 (ovf가 번호 작은 순으로 다시 넣는다)
@group(0) @binding(3) var<storage, read_write> bdrop: array<u32>;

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
  if (BIN_OVF) { bdrop[i] = select(0u, 1u, k >= GCAP); }
}

// 넘친 칸: 누가 칸에 들어가고 누가 빠지는지가 atomicAdd 순서(실행마다 다름)에 달려 있었다. 빠진 입자는 칸 자리들을 차례로 atomicMin으로 지나가며
// 더 큰 번호를 밀어낸다: 끝에서 밀려나는 건 언제나 그때 칸 안의 가장 큰 번호라, 다 끝나면 칸에는 번호가 가장 작은 GCAP개가 남는다(순서와 상관없이 같음)
@compute @workgroup_size(128)
fn ovf(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= cnt.x) { return; }
  let i = gid.x;
  if (bdrop[i] == 0u) { return; }
  let mt = cur[i * 8u + 1u].x;
  if (mt < 0.5 || ri(mt) == M_PHOTON) { return; }
  let p = cur[i * 8u].xy;
  let c = clamp(vec2<i32>(floor(p)), vec2<i32>(0), vec2<i32>(W - 1, H - 1));
  let cell = (c.y * W + c.x) * GSTR;
  var v = i + 1u;
  for (var s = 0u; s < GCAP; s++) { let old = atomicMin(&grid[gE(cell, s)], v); v = max(old, v); }
}

// 칸 안 입자 순서를 번호 순으로 맞춘다: atomicAdd 순서가 실행마다 달라 이웃을 훑는 순서(가장 가까운 표적 고르기, 합 순서)가 바뀌어
// 같은 장면도 실행마다 결과가 크게 갈렸다 (1700 m/s 55° 텅스텐 막대 잔여 속도 420~760 m/s). 칸에서 가장 작은 번호 입자가 그 칸을 정렬한다
@compute @workgroup_size(128)
fn sortc(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= cnt.x) { return; }
  let i = gid.x;
  let mt = cur[i * 8u + 1u].x;
  if (mt < 0.5 || ri(mt) == M_PHOTON) { return; }
  let p = cur[i * 8u].xy;
  let c = clamp(vec2<i32>(floor(p)), vec2<i32>(0), vec2<i32>(W - 1, H - 1));
  let cell = (c.y * W + c.x) * GSTR;
  let n = min(atomicLoad(&grid[cell]), GCAP);
  if (n < 2u) { return; }
  var a: array<u32, 7>; var mn = 0xffffffffu;
  for (var k = 0u; k < n; k++) { a[k] = atomicLoad(&grid[gE(cell, k)]); mn = min(mn, a[k]); }
  if (mn != i + 1u) { return; }
  for (var k = 1u; k < n; k++) { let x = a[k]; var j = k; while (j > 0u && a[j - 1u] > x) { a[j] = a[j - 1u]; j--; } a[j] = x; }
  for (var k = 0u; k < n; k++) { atomicStore(&grid[gE(cell, k)], a[k]); }
}
