// 세부 단계마다 하던 버퍼 지우기·복사를 계산 패스 안의 디스패치로 (engine.rs): 패스 밖 명령이 세부 단계마다 넷 줄어,
// 빠른 탄으로 2000번 넘게 쪼갠 프레임의 명령 기록·제출 비용이 준다. 하는 일은 clear_buffer·copy_buffer_to_buffer와 같다
struct CU { ncell: u32, nvec: u32, lst2: u32, pad: u32 };
@group(0) @binding(0) var<storage, read_write> grid: array<u32>;
@group(0) @binding(1) var<storage, read_write> lstw: array<u32>;
@group(0) @binding(2) var<storage, read> srcB: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> dstA: array<vec4<f32>>;
@group(0) @binding(4) var<uniform> cu: CU;
// 홀로 나기 후보 목록 수·간접 디스패치 x (solo.wgsl)
@group(0) @binding(5) var<storage, read_write> solw: array<u32>;
// 칸 개수 지우기 + 깨어 있는 입자 수(lst[0])·다음 목록 수(lst[3+NP]) 지우기
@compute @workgroup_size(256) fn clr(@builtin(global_invocation_id) gid: vec3<u32>) {
  let i = gid.x + gid.y * 65535u * 256u;
  if (i < cu.ncell) { grid[i] = 0u; }
  if (i == 0u) { lstw[0] = 0u; lstw[cu.lst2] = 0u; lstw[cu.lst2 + 91u] = 0u; lstw[cu.lst2 + 92u] = 0u; solw[0] = 0u; solw[1] = 0u; }
}
// 입자 상태 B → A (입자마다 vec4 여덟)
@compute @workgroup_size(256) fn cpy(@builtin(global_invocation_id) gid: vec3<u32>) {
  let i = gid.x + gid.y * 65535u * 256u;
  if (i < cu.nvec) { dstA[i] = srcB[i]; }
}
