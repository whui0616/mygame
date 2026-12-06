// 발사 직전 한 번: 탄 덩어리를 무게 중심을 축으로 돌려 머리가 발사 방향을 보게 놓는다.
// kind 1 = 덩어리 번호로 고른 물체, kind 2 = 상자 안 고체·가루를 새 덩어리로 묶고 용접 표시,
// kind 3 = 맞닿은 여러 덩어리(gl0, gl1의 번호들)를 새 덩어리로 묶고 용접 표시 (복합 재료 탄).
// kind 4 = 붓 획이 끝난 덩어리들(gl0, gl1)의 고정만 푼다 (그리는 동안 걸어 둔 고정. 돌리지 않음).
// kind 5 / 6 = 핀 도구 Ctrl+Shift+클릭: 덩어리들(gl0, gl1)의 고체를 통째로 고정 / 고정 풀기 (재질 자체가 고정인 것은 풀지 않음).
// 위치만 바꾸고 결합 길이는 그대로라 강체 맞춤이 새 자세를 그대로 받아들인다.
struct OU { kind: i32, count: u32, group: f32, newg: f32, rect: vec4<f32>, c: vec2<f32>, cs: vec2<f32>, gl0: vec4<f32>, gl1: vec4<f32>, off: vec2<f32>, pad: vec2<f32> };
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> cur: array<vec4<f32>>;
@group(0) @binding(2) var<uniform> u: OU;
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }

@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let o = i32(gid.x) * 8;
  let Q = cur[o + 1]; let mat = ri(Q.x); if (mat == 0) { return; }
  let P = cur[o]; let R = cur[o + 2];
  let m0 = MT(mat, 0); let kind = ri(m0.x);
  let fixedMat = MT(mat, 7).y > 0.5; let infinite = m0.z > 1e5;
  var sel = false;
  if (u.kind == 4) {
    let g = R.x;
    if (g > 0.5 && (any(abs(u.gl0 - vec4<f32>(g)) < vec4<f32>(0.5)) || any(abs(u.gl1 - vec4<f32>(g)) < vec4<f32>(0.5)))) { cur[o + 2] = vec4<f32>(R.x, f32(ri(R.y) & ~F_PIN), R.zw); }
    return;
  }
  if (u.kind == 5 || u.kind == 6) {
    let g = R.x;
    if (kind == 1 && g > 0.5 && (any(abs(u.gl0 - vec4<f32>(g)) < vec4<f32>(0.5)) || any(abs(u.gl1 - vec4<f32>(g)) < vec4<f32>(0.5)))) {
      if (u.kind == 5) { cur[o + 2] = vec4<f32>(R.x, f32(ri(R.y) | F_PIN), R.zw); }
      else if (!fixedMat) { cur[o + 2] = vec4<f32>(R.x, f32(ri(R.y) & ~F_PIN), R.zw); }
    }
    return;
  }
  if (u.kind == 1) { sel = abs(R.x - u.group) < 0.5 && !fixedMat; }
  else if (u.kind == 3) {
    let g = R.x;
    sel = g > 0.5 && !fixedMat && (any(abs(u.gl0 - vec4<f32>(g)) < vec4<f32>(0.5)) || any(abs(u.gl1 - vec4<f32>(g)) < vec4<f32>(0.5)));
  }
  else { sel = P.x >= u.rect.x && P.x <= u.rect.z && P.y >= u.rect.y && P.y <= u.rect.w && (kind == 1 || kind == 2) && !fixedMat && !infinite; }
  if (!sel) { return; }
  let d = P.xy - u.c;
  // off: 돌린 모양이 바닥·벽에 파묻히지 않게 옮길 만큼
  var np = u.c + u.off + vec2<f32>(u.cs.x * d.x - u.cs.y * d.y, u.cs.y * d.x + u.cs.x * d.y);
  np = clamp(np, vec2<f32>(0.5), vec2<f32>(f32(W) - 0.5, f32(H) - 0.5));
  cur[o] = vec4<f32>(np, 0.0, 0.0);
  // 기준 모양(S)도 돌린 자리로 옮긴다: 강체 맞춤이 큰 회전을 원래 자세로 되돌리려 하지 않게
  cur[o + 7] = vec4<f32>(np, 0.0, 0.0);
  if (u.kind >= 2) {
    let fl = (ri(R.y) & ~F_PIN) | F_WELD;
    cur[o + 2] = vec4<f32>(u.newg, f32(fl), R.zw);
  } else {
    cur[o + 2] = vec4<f32>(R.x, f32(ri(R.y) & ~F_PIN), R.zw);
  }
}
