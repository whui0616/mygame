// 불과 연기가 다른 입자에 막히기: 기체·불 입자(불꽃, 연기, 증기, 플라스마, 불씨)가 세부 단계 동안 움직인 길이
// 고체 화소를 지나가면, 막히기 직전 자리에 멈추고 부딪힌 쪽 속도를 튕겨 낸다. 그래서 벽을 따라 퍼지고 구멍으로만 빠져나간다.
// - 고체: 언제나 막는다. 대각선으로만 닿은 두 화소 사이(계단 모양 얇은 벽)도 막는다.
// - 가루: 알갱이가 있는 화소는 막는다. 성기게 쌓인 더미의 빈 화소(틈)로는 지나간다.
//   (세부 단계가 잘게 쪼개지면 확률로 스미게 하는 방식은 단계 수에 따라 새는 양이 달라져 쓰지 않는다)
// - 액체: 막지 않는다. 액체 속 기체는 밀도 차로 물리 단계가 기포처럼 띄워 올린다.
// 막힘 화소는 airwall.wgsl의 mask(지난 공기 단계, 비트 8 고체 중심, 16 가루 중심)를 쓴다.
// 자기가 처음 있던 화소는 검사하지 않는다(타는 나무 속에서 생긴 불꽃은 빠져나올 수 있게).
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> cur: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> amask: array<u32>;
@group(0) @binding(3) var<storage, read_write> prev: array<vec4<f32>>;
@group(0) @binding(4) var<uniform> cnt: vec4<u32>;
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
// 화약 가스 입자 질량 g: 고폭약 생성 가스(aux = 1000 + 폭약 재질)는 그 폭약 질량, 아니면 흑색 화약 가스
fn pgMassA(aux: f32) -> f32 { let o = ri(aux) - 1000; if (o > 0 && o < NM) { return MT(o, 0).y; } return MT(M_PGAS, 0).y; }

fn gasLike(mat: i32) -> bool { return ri(MT(mat, 0).x) >= 4 || mat == M_EMBER; }

// 세부 단계 시작(물리 앞): 지난 자리 기억
@compute @workgroup_size(128)
fn save(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= cnt.x) { return; }
  let o = i32(gid.x) * 8;
  let mat = ri(cur[o + 1].x);
  if (mat <= 0 || mat >= NM || !gasLike(mat)) { prev[gid.x] = vec4<f32>(0.0); return; }
  prev[gid.x] = vec4<f32>(cur[o].xy, f32(mat), 1.0);
}

fn px(q: vec2<i32>) -> u32 {
  if (q.x < 0 || q.y < 0 || q.x >= W || q.y >= H) { return 0u; }
  return amask[q.y * W + q.x];
}
// 화약 가스(M_PGAS)는 이 세부 단계 끝 자리로 다시 그린 propgas 막힘 지도로 막는다. 공기 막힘 지도는 프레임에 한 번 그려져
// 한 프레임에 몇 칸씩 나가는 포탄의 예전 자리에 뒤따르던 가스가 걸려 튕겼다 (포탄을 미는 가스 운동량이 사라짐)
@group(0) @binding(5) var<storage, read> pgpix: array<u32>;
@group(0) @binding(6) var<storage, read_write> pgw: array<atomic<i32>>;   // 막아 세운 화약 가스 운동량 → 막은 화소 (propgas face가 고체 힘으로)
var<private> pgMode: bool;
fn shut(q: vec2<i32>, salt: u32) -> bool {
  if (pgMode) { if (q.x < 0 || q.y < 0 || q.x >= W || q.y >= H) { return false; } return pgpix[(q.y * W + q.x) * 4 + 1] != 0u; }
  return (px(q) & 24u) != 0u;
}

// 세부 단계 끝(강체 맞춤 뒤): 지나온 길 검사
@compute @workgroup_size(128)
fn block(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= cnt.x) { return; }
  let pv = prev[gid.x]; if (pv.w < 0.5) { return; }
  let o = i32(gid.x) * 8;
  let mat = ri(cur[o + 1].x); if (mat <= 0 || mat >= NM || !gasLike(mat)) { return; }
  if ((ri(cur[o + 2].y) & F_PIN) != 0) { return; }
  pgMode = mat == M_PGAS;
  let P = cur[o]; let a = pv.xy; let d = P.xy - a; let len = length(d);
  if (len < 1e-5 || len > 4.0) { return; }   // 멀리 뛴 것(가장자리 이어짐, 순간 이동)은 건너뛴다
  var c = vec2<i32>(floor(a));
  if (all(c == vec2<i32>(floor(P.xy)))) { return; }
  let n = i32(ceil(len * 3.0)) + 1;
  var last = a; var hitX = false; var hitY = false; var hit = false; var qcHit = vec2<i32>(-1);
  var qcX = vec2<i32>(-1); var qcY = vec2<i32>(-1);   // x·y 성분을 막은 화소 (대각선 걸음이면 옆 화소가 각각 막는다)
  let salt0 = gid.x * 2654435761u ^ bitcast<u32>(P.x * 977.0 + P.y);
  for (var k = 1; k <= n; k++) {
    let q = a + d * (f32(k) / f32(n)); let qc = vec2<i32>(floor(q));
    if (all(qc == c)) { last = q; continue; }
    let s = salt0 + u32(k) * 747796405u;
    let mx = qc.x != c.x; let my = qc.y != c.y;
    var b = shut(qc, s);
    // 대각선 걸음: 옆의 두 화소가 모두 막혀 있으면 그 사이로 빠질 수 없다
    if (!b && mx && my) { b = shut(vec2<i32>(qc.x, c.y), s + 1u) && shut(vec2<i32>(c.x, qc.y), s + 2u); }
    if (b) {
      hit = true; qcHit = qc; qcX = qc; qcY = qc;
      if (mx && my) {
        // 어느 쪽 면에 부딪혔나: 옆 화소로 보아 막힌 쪽
        let sx = shut(vec2<i32>(qc.x, c.y), s + 3u); let sy = shut(vec2<i32>(c.x, qc.y), s + 4u);
        hitX = sx || !sy;
        hitY = shut(vec2<i32>(c.x, qc.y), s + 5u) || !hitX;
        // 운동량 받는 쪽: x 성분은 옆(x) 화소가 막았으면 그 화소, y 성분은 옆(y) 화소가 막았으면 그 화소 (기본 PGW_DIAG=예전: 둘 다 대각선 화소, PGW_SPLIT=1이면 나눠 받음).
        // 예전엔 포탄 뒷면 모서리에서 아래 벽(대각선)에 막힌 가스의 x 운동량까지 벽에, 포탄 화소에 y 운동량이 몰려 포탄이 포신 속에서 아래로 밀리다 튀었다
        if (!PGW_DIAG) { if (sx) { qcX = vec2<i32>(qc.x, c.y); } if (sy) { qcY = vec2<i32>(c.x, qc.y); } }
      } else { hitX = mx; hitY = my; }
      break;
    }
    c = qc; last = q;
  }
  if (!hit) { return; }
  var v = P.zw;
  // 금속 증기(M_VAPOR, 녹은 탄·판이 끓은 무거운 입자)는 벽에 닿으면 들러붙어 식으므로 법선 속도만 잃는다.
  // 예전엔 가벼운 기체처럼 −0.2배로 튕겨서, 1.3 km/s로 앞으로 가던 텅스텐 증기가 장갑에 닿자 −260 m/s로 뒤집히고
  // 곧 고체로 굳어 거꾸로 날아가는 조각이 됐다(bounce:mbt #8950). VAPOR_REFL=1이면 예전
  // 6000°C 넘게 달궈진 금속 증기는 플라스마(M_PLASMA, aux = 원래 금속)가 된다: 이것도 식으면 다시 금속이 되니 똑같이 들러붙는다.
  // 예전 고침은 M_VAPOR만 봐서, 1300 m/s 텅스텐 증기 시험(bounce:edge BS_MATS=VAPOR:TUNG:6000)에서 플라스마로 바뀐 입자가 −240 m/s로 뒤집혔다
  let ob = ri(cur[o + 1].w); let metalPl = mat == M_PLASMA && ob > 0 && ob < NM && ri(MT(ob, 0).x) <= 3;
  let rb = select(-0.2, 0.0, VAPOR_STICK && (mat == M_VAPOR || metalPl));
  if (hitX) { v.x = rb * v.x; }
  if (hitY) { v.y = rb * v.y; }
  // 화약 가스가 잃은 운동량은 막은 화소의 고체가 받는다 (작용·반작용)
  if (pgMode) {
    let dp = (P.zw - v) * pgMassA(cur[o + 1].w) * PGW_S;
    if (all(qcX >= vec2<i32>(0)) && qcX.x < W && qcX.y < H && dp.x != 0.0) { atomicAdd(&pgw[(qcX.y * W + qcX.x) * 2], i32(round(dp.x))); }
    if (all(qcY >= vec2<i32>(0)) && qcY.x < W && qcY.y < H && dp.y != 0.0) { atomicAdd(&pgw[(qcY.y * W + qcY.x) * 2 + 1], i32(round(dp.y))); }
  }
  // 막히기 직전 자리 (화소 경계에서 살짝 안쪽)
  let cf = vec2<f32>(c);
  let pos = clamp(last, cf + 0.02, cf + 0.98);
  cur[o] = vec4<f32>(pos, v);
}
