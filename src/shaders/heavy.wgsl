// 무거운 덩어리(시험, HEAVY_G·HEAVY_K): 2D 한 장 뒤 깊이 쪽에 숨은 무게(엔진·궤도 등, 덩어리 질량의 K−1배)가 덩어리와 함께 움직인다고 보고,
// 이번 세부 단계 덩어리 속도·각속도 변화를 1/K로 줄인다. 숨은 몫은 지난 속도를 그대로 들고 가며 중력만 받는다(고정 핀이 있으면 핀이 받쳐 안 받음).
// 줄인 몫은 관절 속도 칸(jd)에 얹어 shape가 입자 속도 전체에 같은 몫으로 더한다. 운동량: 입자 몫 + 숨은 몫((K−1)·M·Vh)이 보존된다.
struct HU { ngroups: u32, jon: u32, k: f32, gdt: f32, hg: f32, p0: f32, p1: f32, p2: f32 };
@group(0) @binding(0) var tGS0: texture_2d<f32>;
@group(0) @binding(1) var tGS1: texture_2d<f32>;
@group(0) @binding(2) var tGS2: texture_2d<f32>;
@group(0) @binding(3) var tGS4: texture_2d<f32>;
@group(0) @binding(4) var tGS5: texture_2d<f32>;
@group(0) @binding(5) var tGS6: texture_2d<f32>;
@group(0) @binding(6) var<storage, read_write> jd: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read_write> hv: array<vec4<f32>>;   // 덩어리마다 숨은 몫 속도 xy, 각속도, 1=값 있음
@group(0) @binding(8) var<uniform> u: HU;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.ngroups) { return; }
  let g = i32(gid.x);
  if (abs(f32(g) - u.hg) > 0.5) { return; }
  let t = vec2<i32>(g % GSW, g / GSW);
  let s0 = textureLoad(tGS0, t, 0); let M = s0.x; if (M <= 1e-3) { return; }   // 잠들었거나 없음: 숨은 몫 그대로
  let s1 = textureLoad(tGS1, t, 0); let s2b = textureLoad(tGS2, t, 0); let s4 = textureLoad(tGS4, t, 0); let s5 = textureLoad(tGS5, t, 0); let s6 = textureLoad(tGS6, t, 0);
  let nC = max(s2b.w, 1.0); let nW = max(s6.w, 1.0);
  var jb = vec4<f32>(0.0); if (u.jon != 0u) { jb = jd[g]; }
  let Dp = s2b.yz / nC + s5.xy + s6.xy / nW;
  let V = (vec2<f32>(s1.w, s2b.x) + Dp) / M + jb.xy;
  var w = jb.z; if (s4.y > 1e-4) { w += (s4.x + s4.z / nC + s5.z + s6.z / nW) / s4.y; }
  let h = hv[g];
  if (h.w < 0.5) { hv[g] = vec4<f32>(V, w, 1.0); jd[g] = jb; return; }
  let pinned = s1.z > 0.5;
  let Vp = h.xy + select(vec2<f32>(0.0, u.gdt), vec2<f32>(0.0), pinned);
  let Vn = Vp + (V - Vp) / u.k; let wn = h.z + (w - h.z) / u.k;
  hv[g] = vec4<f32>(Vn, wn, 1.0);
  jd[g] = jb + vec4<f32>(Vn - V, wn - w, 0.0);
}
