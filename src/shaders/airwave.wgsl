// 공기 압력파 (속도 xy, 압력 z): 한 번 = 속도(압력 경사·부력·벽) → 압력(새 속도의 발산).
// 예전 field.wgsl air1·air1p 두 패스를 한 계산으로 합쳤다: 이웃 칸의 새 속도를 이 칸에서 다시 구해(반지름 2 칸의 옛 압력) 결과는 똑같다.
// 한 번 돌 때 소리가 공기 칸 AIR_CI(≈1)칸 간다. 엔진이 게임 시간에 맞춰 세부 단계마다 필요한 만큼 돌린다 (airwave.rs):
// 실제 소리 343 m/s = 세부 단계(dt=1) 하나에 공기 칸 약 2.7칸. 슬로모션에서는 그만큼 적게 돌아 압력이 게임 시간대로 매끄럽게 번진다.
// AIR_NF(게임 한 프레임에 도는 횟수), AIR_DV·AIR_DP(한 번의 감쇠), AIR_LK(찬 칸 새기), AIR_DF(번짐)는 airwave.rs가 앞에 붙인다.
@group(0) @binding(0) var tA: texture_2d<f32>;
@group(0) @binding(1) var tB: texture_2d<f32>;
@group(0) @binding(2) var outT: texture_storage_2d<rgba16float, write>;
// 공기 칸 사이 면의 열림 (airwall.wgsl): x = 오른쪽 이웃과의 면, y = 아래 이웃과의 면. 0 막힘 ~ 1 열림
@group(0) @binding(3) var<storage, read> faces: array<vec2<f32>>;
// 공기 온도 (airtemp.wgsl): (°C, 열용량)
@group(0) @binding(4) var<storage, read> airTC: array<vec2<f32>>;

const AIR_BUOY: f32 = 0.004; const AIR_VB: f32 = 0.064;
// 빈 공기 칸 하나의 열용량 J/K (airtemp.rs cell_cap)
const AIR_C0: f32 = 0.0250718;
const AIR_Z: f32 = sqrt(AIR_KB / (2.0 * AIR_KG));

fn sz() -> vec2<i32> { return vec2<i32>(textureDimensions(tA)); }
fn fo(c: vec2<i32>) -> vec2<f32> {
  let s = sz();
  if (c.x < 0 || c.y < 0 || c.x >= s.x || c.y >= s.y) { return vec2<f32>(1.0); }
  return faces[c.y * s.x + c.x];
}
// 옛 값(+ 원천). 화면 밖은 열린 바깥 공기이고 밖에서 들어오는 파는 없다: 밖 칸 압력 = 임피던스 × 경계 칸의 밖으로 향한 바람
// (들어오는 특성값 p − Z·v_n = 0). 나가는 압력파가 가장자리에서 되튀지 않고 빠져나간다. 바람이 없으면 대기압(0)이라 멈춘 압력은 예전처럼 빠진다.
// 예전 '밖 압력 0'은 파를 뒤집어 되돌려 보내 폭발 뒤 화면 안에서 압력이 수백 ms 출렁였다. 속도는 경계 칸 그대로 흘러 나간다.
// Z = √(KB / (2·KG)): 기울기는 양옆 차(2칸), 발산은 그 절반이라 v_t = −2KG·p_x, p_t = −KB·v_x
fn ldo(c: vec2<i32>, src: bool) -> vec4<f32> {
  let s = sz();
  let cc = clamp(c, vec2<i32>(0), s - 1);
  var q = textureLoad(tA, cc, 0);
  if (src) { q += textureLoad(tB, cc, 0); }
  if (c.x < 0 || c.y < 0 || c.x >= s.x || c.y >= s.y) {
    let n = vec2<f32>(c - cc);
    return vec4<f32>(q.xy, AIR_Z * dot(q.xy, n), q.w);
  }
  return q;
}
// 칸 c의 새 속도 (화면 밖이면 경계 칸의 것)
fn vel(c0: vec2<i32>, src: bool) -> vec2<f32> {
  let c = clamp(c0, vec2<i32>(0), sz() - 1);
  let a = ldo(c, src);
  let l = ldo(c - vec2<i32>(1, 0), src); let r = ldo(c + vec2<i32>(1, 0), src);
  let up = ldo(c - vec2<i32>(0, 1), src); let d = ldo(c + vec2<i32>(0, 1), src);
  let f = fo(c); let oR = f.x; let oD = f.y;
  let oL = fo(c - vec2<i32>(1, 0)).x; let oU = fo(c - vec2<i32>(0, 1)).y;
  let g = vec2<f32>((r.z - a.z) * oR + (a.z - l.z) * oL, (d.z - a.z) * oD + (a.z - up.z) * oU);
  var v = a.xy - g * AIR_KG;
  let Ta = airTC[c.y * sz().x + c.x].x;
  // 더운 공기 기둥은 √(g·L·ΔT/T) 정도에서 멈춘다: 그 속도까지만 밀어 올린다 (게임 한 프레임에 AIR_BUOY, 한 번에 그 1/AIR_NF)
  let xb = clamp((Ta - AMB) / max(Ta + 273.15, 20.0), -1.0, 3.0);
  let vb = AIR_VB * sqrt(abs(xb));
  let bk = AIR_BUOY / AIR_NF;
  if (xb > 0.0 && v.y > -vb) { v.y = max(v.y - bk * xb, -vb); }
  if (xb < 0.0 && v.y < vb) { v.y = min(v.y - bk * xb, vb); }
  // 벽으로 향하는 흐름은 멈춘다 (반쯤 열린 면까지는 그대로)
  v.x *= clamp(select(oL, oR, v.x > 0.0) * 2.0, 0.0, 1.0);
  v.y *= clamp(select(oU, oD, v.y > 0.0) * 2.0, 0.0, 1.0);
  return v * AIR_DV;
}
fn stepAt(c: vec2<i32>, src: bool) {
  let s = sz();
  if (c.x >= s.x || c.y >= s.y) { return; }
  let a = ldo(c, src);
  let va = vel(c, src);
  let vl = vel(c - vec2<i32>(1, 0), src); let vr = vel(c + vec2<i32>(1, 0), src);
  let vu = vel(c - vec2<i32>(0, 1), src); let vd = vel(c + vec2<i32>(0, 1), src);
  let pl = ldo(c - vec2<i32>(1, 0), src).z; let pr = ldo(c + vec2<i32>(1, 0), src).z;
  let pu = ldo(c - vec2<i32>(0, 1), src).z; let pd = ldo(c + vec2<i32>(0, 1), src).z;
  let f = fo(c); let oR = f.x; let oD = f.y;
  let oL = fo(c - vec2<i32>(1, 0)).x; let oU = fo(c - vec2<i32>(0, 1)).y;
  // 막힌 면으로는 흐름이 지나가지 못하고 압력이 번지지 않는다
  let div = ((va.x + vr.x) * oR - (vl.x + va.x) * oL + (va.y + vd.y) * oD - (vu.y + va.y) * oU) * 0.5;
  var p = a.z - div * AIR_KB;
  p += AIR_DF * (oR * (pr - p) + oL * (pl - p) + oD * (pd - p) + oU * (pu - p));
  // 반 넘게 입자로 찬 칸(잔해 틈)은 압력을 담아 두지 못한다 (게임 시간당 예전과 같은 비율로 샌다)
  let fr = airTC[c.y * s.x + c.x].y / AIR_C0;
  if (fr < 0.5) { p *= AIR_LK; }
  textureStore(outT, c, vec4<f32>(va, p * AIR_DP, 0.0));
}
// 원천(폭발 가스, 기화, 장치 바람)을 더하는 첫 번째
@compute @workgroup_size(8, 8)
fn step_src(@builtin(global_invocation_id) id: vec3<u32>) { stepAt(vec2<i32>(id.xy), true); }
@compute @workgroup_size(8, 8)
fn step(@builtin(global_invocation_id) id: vec3<u32>) { stepAt(vec2<i32>(id.xy), false); }
