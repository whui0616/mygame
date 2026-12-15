// 무거운 덩어리(시험, HEAVY_G·HEAVY_K): 2D 한 장 뒤 깊이 쪽에 숨은 무게(엔진·궤도 등, 덩어리 질량의 K−1배)가 덩어리와 함께 움직인다고 보고,
// 이번 세부 단계 덩어리 속도·각속도 변화를 1/K로 줄인다. 숨은 몫은 지난 속도를 그대로 들고 가며 중력만 받는다(고정 핀이 있으면 핀이 받쳐 안 받음).
// 줄인 몫은 관절 속도 칸(jd)에 얹어 shape가 입자 속도 전체에 같은 몫으로 더한다. 운동량: 입자 몫 + 숨은 몫((K−1)·M·Vh)이 보존된다.
struct HU { ngroups: u32, jon: u32, k: f32, gdt: f32, hg: f32, count: u32, p1: f32, p2: f32, kt: f32, q1: f32, q2: f32, q3: f32 };
const F_HEAVY: i32 = 524288;   // 무거운 덩어리 입자 표시: 갈라져 새 덩어리가 돼도 따라간다
@group(0) @binding(0) var tGS0: texture_2d<f32>;
@group(0) @binding(1) var tGS1: texture_2d<f32>;
@group(0) @binding(2) var tGS2: texture_2d<f32>;
@group(0) @binding(3) var tGS4: texture_2d<f32>;
@group(0) @binding(4) var tGS5: texture_2d<f32>;
@group(0) @binding(5) var tGS6: texture_2d<f32>;
@group(0) @binding(6) var<storage, read_write> jd: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read_write> hv: array<vec4<f32>>;   // 덩어리마다 숨은 몫 속도 xy, 각속도, 1=값 있음
@group(0) @binding(8) var<uniform> u: HU;
@group(0) @binding(9) var<storage, read_write> sA: array<vec4<f32>>;   // 지금 입자 (shape가 읽는 쪽)
@group(0) @binding(10) var<storage, read_write> sB: array<vec4<f32>>;  // 복사본 (shape가 쓰는 쪽)
@group(0) @binding(11) var<storage, read_write> hflag: array<atomic<u32>>;   // 덩어리마다 이번 단계 무거운 입자: 1 몸 조직만, 2 표적(조직 아닌 무거운 입자 있음)

// 입자마다: HEAVY_G 덩어리 입자에 표시를 달고(한 번), 표시 단 입자의 덩어리를 무겁다고 적는다
@compute @workgroup_size(128)
fn mark(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let b = gid.x * 8u + 2u; let R = sA[b]; if (R.x < 0.5) { return; }
  var fl = ri(R.y); if ((fl & F_BROKEN) != 0) { return; }
  // HEAVY_TISSUE(u.p2): 인체 조직 입자는 덩어리 번호와 상관없이 무겁다(2D 한 장 1 cm 뒤로 몸 깊이 약 25 cm가 숨어 있다)
  let bio = u.p2 > 0.5 && isBio(ri(sA[gid.x * 8u + 1u].x));
  if ((fl & F_HEAVY) == 0 && (abs(R.x - u.hg) < 0.5 || bio)) { fl |= F_HEAVY; sA[b] = vec4<f32>(R.x, f32(fl), R.zw); let Rb = sB[b]; sB[b] = vec4<f32>(Rb.x, f32(ri(Rb.y) | F_HEAVY), Rb.zw); }
  if ((fl & F_HEAVY) != 0) { atomicMax(&hflag[gIdx(R.x)], select(2u, 1u, bio)); }
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.ngroups) { return; }
  let g = i32(gid.x);
  let hk = atomicExchange(&hflag[g], 0u);
  if (hk == 0u) { if (hv[g].w > 0.5) { hv[g] = vec4<f32>(0.0); } return; }   // 무거운 입자 없는 덩어리: 숨은 몫을 지워 번호를 다시 쓸 때 옛 속도가 안 남게
  let t = vec2<i32>(g % GSW, g / GSW);
  let s0 = textureLoad(tGS0, t, 0); let M = s0.x; if (M <= 1e-3) { return; }   // 잠들었거나 없음: 숨은 몫 그대로
  let s1 = textureLoad(tGS1, t, 0); let s2b = textureLoad(tGS2, t, 0); let s4 = textureLoad(tGS4, t, 0); let s5 = textureLoad(tGS5, t, 0); let s6 = textureLoad(tGS6, t, 0);
  let nC = max(s2b.w, 1.0); let nW = max(s6.w, 1.0);
  var jb = vec4<f32>(0.0); if (u.jon != 0u) { jb = jd[g]; }
  let Dp = s2b.yz / nC + s5.xy + s6.xy / nW;
  let V = (vec2<f32>(s1.w, s2b.x) + Dp) / M + jb.xy;
  var w = jb.z; if (s4.y > 1e-4) { w += (s4.x + s4.z / nC + s5.z + s6.z / nW) / s4.y; }
  let h = hv[g];
  let tis = u.p2 > 0.5 && hk == 1u;
  // hv.w = 이 덩어리의 배수 K(처음 무거워질 때 정함): 뒤에 다른 표적을 쏴 u.kt가 바뀌어도 먼저 무거워진 전차는 제 배수 그대로
  if (h.w < 0.5) { hv[g] = vec4<f32>(V, w, max(select(u.kt, u.k, tis), 1.0)); jd[g] = jb; return; }
  let pinned = s1.z > 0.5;
  // 숨은 무게는 깊이 쪽(2D 한 장 앞뒤)에서 이어진 구조가 받친다고 본다(HEAVY_FALL=1이면 핀 없는 덩어리의 숨은 무게도 떨어짐): 구멍이 앞·뒤 벽을 다 끊어
  // 2D에선 위 차체가 떨어져 나가도 실제 전차는 옆벽으로 이어져 있다. 예전엔 위 차체가 1000배 무게로 떨어져 바퀴를 짓눌렀다
  let fall = !pinned && u.p1 > 0.5;
  var Vp = h.xy + select(vec2<f32>(0.0), vec2<f32>(0.0, u.gdt), fall);
  var wp = h.z;
  // HEAVY_TISSUE: 몸은 깊이 전체가 중력을 받고 바닥·벽(고정 입자 접촉 s6)도 깊이 전체를 받친다 → 그 둘은 그대로, 나머지(탄·폭발 가스·파편·다른 덩어리와 부딪힘)만 1/K
  if (tis) { Vp = h.xy + vec2<f32>(0.0, u.gdt) + s6.xy / nW / M; if (s4.y > 1e-4) { wp = h.z + s6.z / nW / s4.y; } }
  let K = select(h.w, u.k, tis);
  let Vn = Vp + (V - Vp) / K; let wn = wp + (w - wp) / K;
  hv[g] = vec4<f32>(Vn, wn, h.w);
  jd[g] = jb + vec4<f32>(Vn - V, wn - w, 0.0);
}
