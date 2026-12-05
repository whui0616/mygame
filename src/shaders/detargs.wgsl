struct DU { count: u32, nray: u32, dt: f32, sub: f32 };
// 간접 디스패치 인자: phys가 이번 세부 단계에 폭발(F_DET)·기화 입자를 썼을 때만(lst[LST_A+1] > 0) 위 계산을 돌린다
@group(0) @binding(0) var<storage, read> lst: array<u32>;
@group(0) @binding(1) var<storage, read_write> args: array<u32>;
@group(0) @binding(2) var<uniform> u: DU;
@compute @workgroup_size(1)
fn mkargs() {
  let on = lst[LST_A + 1u] > 0u && u.nray > 0u;
  args[0] = select(0u, (u.count + 127u) / 128u, on); args[1] = 1u; args[2] = 1u;
}
