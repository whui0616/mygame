// 구역 벽의 전기: 칸마다 한 번. 입자 단계가 남긴 입력(atom[WIN0+칸])과 이웃 벽 칸의 불꽃을 보고 다음 상태를 쓴다.
// 상태 = (전기 0~20, 열림 유지 시간). 문·정지 벽은 전기가 오면 잠시 열리거나 풀린다.
struct CU {
  count: u32, step: i32, walls: i32, hold: f32,
  tool: i32, tr: f32, tp: vec2<f32>,
  chan: f32, delay: f32, temp: f32, press: f32,
  plen: f32, dir: f32, cspd: f32, pspd: f32,
  dt: f32, q0: f32, q1: f32, q2: f32,   // dt: 세부단계 시간 간격(슬로모션·자동 분할), 보통 1
};
@group(0) @binding(4) var<storage, read_write> walls: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> atom: array<atomic<u32>>;
@group(0) @binding(7) var<uniform> u: CU;

fn wElec(t: i32) -> bool { return t == W_COND || t == W_DETECT || t == W_DOOR || t == W_STASIS; }

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  let c = i32(gid.x); if (c >= NC) { return; }
  let par = u.step & 1; let wpar = 1 - par;
  let inp0 = atomicExchange(&atom[WIN0 + c], 0u) != 0u;
  let t = ri(walls[c].x);
  if (!wElec(t)) { walls[NC * (1 + wpar) + c] = vec4<f32>(0.0); return; }
  let st = walls[NC * (1 + par) + c];
  var inp = inp0;
  let x = c % WW; let y = c / WW;
  for (var k = 0; k < 4; k++) {
    var nx = x; var ny = y;
    if (k == 0) { nx += 1; } else if (k == 1) { nx -= 1; } else if (k == 2) { ny += 1; } else { ny -= 1; }
    if (nx < 0 || ny < 0 || nx >= WW || ny >= WH) { continue; }
    let n = ny * WW + nx; let tn = ri(walls[n].x);
    if (!wElec(tn)) { continue; }
    if (walls[NC * (1 + par) + n].x >= 16.5) { inp = true; }
  }
  if (t == W_DETECT) { inp = inp0; }
  var e = st.x;
  if (e < 0.5) { e = select(0.0, 20.0, inp); } else { e -= 1.0; if (abs(e - 16.0) < 0.5) { e = 6.0; } }
  var hold = max(st.y - u.dt, 0.0);
  if (e >= 16.5) { hold = u.hold; }
  walls[NC * (1 + wpar) + c] = vec4<f32>(e, hold, 0.0, 0.0);
}
