// 장갑 관통 (세부 단계마다, 격자 다음·물리 앞에 A 버퍼를 제자리에서 고친다. 자기 입자만 쓴다).
// 빠른 고체 입자(탄)가 다른 물체의 고체 입자(표적)에 들어가는 순간을 테이트(Tate) 침투 모델로 푼다:
//   ½ρp(V−U)² + Yp = ½ρt U² + Rt      (V 충돌 속도, U 구멍이 파고드는 속도, Y 탄 강도, R 표적 저항)
//   - 표적 입자는 세부 단계마다 U칸 비율로 깨져 구멍 밖으로 밀려난다 (뒷면이면 후면 파편으로 튄다)
//   - 탄 머리 입자는 (V−U)칸 비율로 깎여 나간다 (녹은 조각이 옆·뒤로 흩어짐)
//   - 아직 깎이지 않은 탄 입자는 자기 강도만큼 느려진다 (Yp/ρp: 테이트의 꼬리 감속)
//   - 입사각이 임계각보다 크면 튕긴다: tan³θc = K ρp V² / Rt
// 실제 단위: 속도 km/s (vmax = u.vreal), 밀도 g/cm³ (재질 표 질량), 강도 GPa → 압력이 GPa로 맞는다.
struct AU { count: u32, step: i32, seed: f32, vmax: f32, vreal: f32, kric: f32, kdec: f32, jet: f32, vmin: f32, jetlen: f32, vanish: f32, krig: f32, dt: f32, p0: f32, p1: f32, p2: f32, shg: f32, shk: f32, sh0: f32, sh1: f32 };
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> cur: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> grid: array<u32>;
@group(0) @binding(3) var<storage, read> strT: array<vec4<f32>>; // 재질마다 (Y 탄 강도, R 표적 저항, 깨질 때 열 배율, _)
@group(0) @binding(4) var<uniform> u: AU;
// 운동량 장부: 이 패스가 바꾼 내 속도만큼의 운동량(질량 × Δv)을 누가 내는지 적는다. phys.wgsl이 받을 입자 쪽에서 빼 준다
@group(0) @binding(5) var<storage, read_write> xfer: array<vec4<f32>>;
// 이웃은 이 패스 시작 때 값으로 읽어야 한다(제자리에서 고치면 이웃이 이미 고쳐진 값인지가 실행마다 달랐다).
// ARM_OUT(기본): 고친 값은 cur 대신 aout(snap 버퍼)에 쓰고 aflag에 칸 표시, 패스 뒤 aapply가 표시된 칸만 cur로 옮긴다 (입자 버퍼 통째 복사 없음).
// ARM_SNAP(ARM_SNAP=copy): 예전처럼 패스 앞에 입자 버퍼를 통째로 snap에 복사해 이웃을 거기서 읽는다
@group(0) @binding(6) var<storage, read_write> snap: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read_write> aflag: array<u32>;
@group(0) @binding(8) var<storage, read_write> lstA: array<atomic<u32>>;   // EDIAG: aapply가 armor 패스 운동·열 증감을 적는다 (phys lst와 같은 버퍼)
fn nb(j: i32, k: i32) -> vec4<f32> { if (ARM_SNAP) { return snap[j * 8 + k]; } return cur[j * 8 + k]; }
// 내 입자 칸 쓰기·읽기 (자기 입자만 쓰니 aflag는 원자 연산이 필요 없다)
fn wr(idx: i32, v: vec4<f32>) { if (ARM_OUT) { snap[idx] = v; let i = idx / 8; aflag[i] = aflag[i] | (1u << u32(idx % 8)); } else { cur[idx] = v; } }
fn rd(idx: i32) -> vec4<f32> { if (ARM_OUT) { if ((aflag[idx / 8] & (1u << u32(idx % 8))) != 0u) { return snap[idx]; } } return cur[idx]; }
// 장부: 내가 얻은 운동량 dp를 입자 to가 낸다 (to < 0이면 적지 않음). 적었으면 true (호출한 쪽이 F_XFER를 세운다)
// heat: 받는 입자가 열로 받을 에너지 (J). 탄이 잃은 운동 에너지 중 표적 몸이 운동으로 못 받은 몫(구멍을 판 일)
fn ledger(i: i32, to: i32, dp: vec2<f32>, heat: f32) -> bool {
  if (to < 0 || (u32(u.p1) & 1024u) != 0u || (dot(dp, dp) < 1e-12 && heat <= 0.0)) { return false; }
  xfer[i] = vec4<f32>(f32(to + 1), dp, select(max(heat, 0.0), 0.0, (u32(u.p1) & 2048u) != 0u));
  if (ED_SEND && heat > 0.0) { let rr = length(nb(to, 0).xy - nb(i, 0).xy); if (rr > 1.6) { edA(6u, heat); } else if ((ri(nb(to, 2).y) & F_PIN) != 0) { edA(4u, heat); } }
  if (LED_DBG) { xfer[4 * i32(arrayLength(&xfer) / 9u) + i] = vec4<f32>(f32(to + 1), dp, 0.0); }
  if (CRATER_SPLASH) { xfer[6 * i32(arrayLength(&xfer) / 9u) + i] = vec4<f32>(0.0); }
  return true;
}
// CRATER_W(기본 켬, CRATER_W=0이면 예전): 빠른 탄(유체 영역)의 구멍은 탄 지름보다 넓다 (텅스텐 장봉 1.5~2 km/s 강철 구멍 지름 ≈ 탄 지름 1.5~2배).
// 탄 몸이 비켜 지나가는 옆 표적도 비켜난 거리 CRATER_L칸까지 구멍 벽으로 깎는다 (예전 0.8칸 = 탄 폭 구멍). CRATER_V0~V1 km/s 사이에서 0.8→CRATER_L로 늘림. 분류(jet)와 무른 조직(Rt ≤ CAV_R, SOFT_CAV가 맡음)은 예전대로
fn craterL(vk: f32, jet: bool) -> f32 {
  if (!CRATER_W || jet) { return 0.8; }
  return 0.8 + (CRATER_L - 0.8) * clamp((vk - CRATER_V0) / max(CRATER_V1 - CRATER_V0, 1e-3), 0.0, 1.0);
}
// LJ_CAP: 탄 머리가 잃은 일(lj)을 받는 앞 표적 한 입자가 녹는점 LJ_CAPF배를 넘지 않을 만큼만 받고, 넘는 몫은 탄 머리(나) 자신의 열이 된다.
// 예전엔 탄 전체 소성 일이 구멍 입자 하나에 들어가 깨지기 전에 7000°C 증기가 되어, 마개·후면 파편이 못 나갔다 (LJ_CAP=0이면 예전)
// TISSUE_HEAT: 인체 조직 표적은 한 입자가 TISSUE_T(°C, 물이 끓는 100)까지만 받고, 넘는 몫은 heatRing이 둘레 조직(TISSUE_R칸)에 남은 자리만큼 나눈다. 둘레도 다 차면(아주 빠른 탄) 남는 몫은 탄 머리가 아니라 맞은 조직 입자에 그대로(증기가 됨).
// 예전엔 작은 탄이 뇌에서 멈출 때 잃은 일이 구멍 입자 몇 개에 몰려 뇌가 600°C를 넘었다 (실제로는 빈 공동 둘레 넓은 조직이 받는다)
fn tisJ(j: i32) -> bool { return TISSUE_HEAT && j >= 0 && isBio(ri(nb(j, 1).x)); }
fn ljCap2(j: i32, h: f32, fast: bool) -> f32 {
  if (tisJ(j)) { if (h <= 0.0) { return h; } let Qj = nb(j, 1); let mj = ri(Qj.x); return min(h, max((TISSUE_T - Qj.y) * aHC(mj, MT(mj, 0).y), 0.0)); }
  return select(h, ljCap(j, h), fast);
}
fn ljCap(j: i32, h: f32) -> f32 {
  if (!LJ_CAP || j < 0 || h <= 0.0) { return h; }
  let Qj = nb(j, 1); let mj = ri(Qj.x); let tm = MT(mj, 2).x; if (tm <= 0.0 || ri(MT(mj, 0).x) != 1) { return h; }
  return min(h, max((tm * LJ_CAPF - Qj.y) * aHC(mj, MT(mj, 0).y), 0.0));
}
// HEAT_RING(시험): LJ_CAP으로 맞은 표적 한 입자에 못 넣은 소성 일은 탄 머리 대신 둘레 HEAT_RING_R칸 안 멀쩡한 표적 입자들(구멍 둘레 소성 영역)에
// 녹는점 LJ_CAPF배까지 남은 만큼 나눠 준다 (lst[LST_HACC], phys가 받는다). 남는 것만 탄 머리. 예전엔 넘친 몫이 다 탄 머리로 가 텅스텐 머리 24입자가 6000°C 플라스마가 됐다
// (실제 침식되는 탄 머리 온도는 ½ρp(V−U)² 몫이라 텅스텐 1700 m/s에서 2000°C 안팎)
fn heatRing(i: i32, pos: vec2<f32>, g: f32, h: f32, tis: bool) -> f32 {
  if ((!HEAT_RING && !tis) || h <= 0.0) { return h; }
  let RR = select(HEAT_RING_R, TISSUE_R, tis);
  let c = vec2<i32>(floor(pos)); let R = i32(ceil(RR));
  var room = 0.0;
  for (var ps = 0; ps < 2; ps++) {
    let k = select(0.0, min(h / max(room, 1e-6), 1.0), ps == 1);
    if (ps == 1 && room <= 0.0) { break; }
    for (var dy = -R; dy <= R; dy++) { for (var dx = -R; dx <= R; dx++) {
      let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
      let cell = (cc.y * W + cc.x) * GSTR; let cnt = min(grid[cell], GCAP);
      for (var L = 0u; L < cnt; L++) {
        let j = i32(grid[gE(cell, L)]) - 1; if (j < 0 || j == i) { continue; }
        let Qj = nb(j, 1); let mj = ri(Qj.x); if (mj == 0 || ri(MT(mj, 0).x) != 1) { continue; }
        let Rj = nb(j, 2); if (sameBody(g, Rj.x)) { continue; }
        if (tis) { if (!isBio(mj)) { continue; } } else if ((ri(Rj.y) & F_BROKEN) != 0) { continue; }
        let tm = select(MT(mj, 2).x * LJ_CAPF, TISSUE_T, tis); if (tm <= 0.0) { continue; }
        if (length(nb(j, 0).xy - pos) > RR) { continue; }
        let rj = max((tm - Qj.y) * aHC(mj, MT(mj, 0).y), 0.0);
        if (ps == 0) { room += rj; } else if (rj > 0.0) { atomicAdd(&lstA[LST_HACC + u32(j)], u32(min(rj * k * 100.0 + 0.5, 4.0e9))); }
      } } }
  }
  return h - min(h, room);
}
// 입자 하나의 열용량 J/K (phys.wgsl heatC0와 같은 값)
// 끌려가거나 튀는 조각의 속도 변화 dv를 에너지가 맞게 줄인다: 탄(속도 vA)이 내는 일 2·vA·dv 보다 조각 운동 에너지가 더 늘면
// (옆으로 비켜나는 속도는 탄 쪽 일이 0이라) 그만큼만 준다 → 열 = 남는 몫 ≥ 0, 에너지가 생기지 않는다
fn eScale(dv: vec2<f32>, vA: vec2<f32>, v0: vec2<f32>) -> f32 {
  let d2 = dot(dv, dv); if (d2 < 1e-12) { return 1.0; }
  return clamp(2.0 * dot(dv, vA - v0) / d2, 0.0, 1.0);
}
fn aHC(m: i32, mass: f32) -> f32 {
  if (m == M_WATER) { return 4.18; } if (m == M_BRINE) { return 4.0; } if (m == M_BLOOD) { return 3.8; }
  if (m == M_ICE) { return 1.93; } if (m == M_SNOW) { return 0.6; }
  if (m == M_STONE) { return 2.4; } if (m == M_STEEL || m == M_METAL) { return 3.9; }
  if (m == M_COPPER) { return 3.45; } if (m == M_LEAD) { return 1.45; } if (m == M_ALUM) { return 2.4; } if (m == M_GLASS) { return 2.1; }
  if (m == M_SAND) { return 1.3; } if (m == M_WOOD) { return 1.0; } if (m == M_OIL) { return 1.7; }
  let hb = bioHC(m, mass); if (hb > 0.0) { return hb; }
  return clamp(mass * 0.8, 0.5, 3.8);
}
// (받을 표적이 낱개면 운동량은 못 넘기고 열만 그 표적에 준다: 탄 자신을 데우면 뜨거워진 탄이 물러져 잘 안 뚫었다)
// 탄 감속을 표적에 넘길 때: 받을 표적이 덩어리에 속하거나(강체 맞춤이 몸 전체로 나눈다) 고정돼(닻이 받는다) 있을 때만.
// 낱개 입자 하나에 탄 몸 전체의 감속 운동량을 주면 그 입자가 튀어 나간다
// 무른 조직(R < 0.1 GPa)은 고정된 입자만: 덩어리 전체(머리 모형의 뇌 판)가 강체로 탄 감속 운동량을 받으면 뇌 수천 입자가 한꺼번에 탄 앞으로 밀려 나갔다
// (실제 조직은 탄 둘레만 밀리고 운동량은 압력파로 퍼진다. 그 몫은 아직 장부에 없음)
// 깨짐 표시가 있지만 고정됐거나 멈춰 있는 고체 (ARM_DBG 8388608이면 예전처럼 분출물로 본다)
fn restBrk(f: i32, v: vec2<f32>) -> bool { return (f & F_BROKEN) != 0 && (f & F_JET) == 0 && ((f & F_PIN) != 0 || length(v) < u.vmin) && (u32(u.p1) & 8388608u) == 0u; }
fn bodyTo(j: i32) -> i32 {
  if (j < 0) { return -1; } let Rj = nb(j, 2);
  if ((ri(Rj.y) & F_PIN) != 0) { return j; }
  if (Rj.x > 0.5 && (strT[ri(nb(j, 1).x)].y >= 0.1 || (u32(u.p1) & 2097152u) != 0u)) { return j; }
  return -1;
}
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
fn edA(k: u32, J: f32) { if (EDIAG && J > 0.0) { atomicAdd(&lstA[LST_ED + k], u32(min(J * 100.0 + 0.5, 4.0e9))); } }
// 시험용(LED_DBG): 장부를 못 적은 까닭 1 표적 없음, 2 낱개(안 깨짐), 3 깨졌지만 멈춤, 4 무른 덩어리
fn lostCat(j: i32) -> f32 { if (j < 0) { return 1.0; } let Rj = nb(j, 2); if ((ri(Rj.y) & F_BROKEN) != 0) { return 3.0; } if (Rj.x < 0.5) { return 2.0; } return 4.0; }
// 초고속 충돌로 깎인 입자: 지우지 않고 충격열로 녹은 물질(넘치면 증기)로 바꾼다. 덩어리·결합은 끊고 속도는 그대로.
// 녹는점이 없는 재질(승화·분해)은 끓는점이 있으면 증기, 없으면 부서진 뜨거운 조각으로 남는다.
// 충격 가열: 소성 일·충격이 열로 가는 비율, 1 MJ/kg 가 몇 도인지 (비열 약 0.5 kJ/kg·K)
const PUSH_AX: f32 = 0.5;
const PUSH_LAT: f32 = 0.15;   // 탄 몸에 끌려가는 조각이 탄 축에서 비켜나는 속도 (탄 속도 대비, 순간 공동이 벌어지는 빠르기)
const HEAT_ETA: f32 = 0.35; const HEAT_K: f32 = 2000.0;
fn shockMelt(o: i32, pos: vec2<f32>, vel: vec2<f32>, T: f32, Q: vec4<f32>, R: vec4<f32>) {
  let m = ri(Q.x); var nm = m; var t = T; var f = F_BROKEN;
  if (m != M_MOLTEN && m != M_VAPOR) {
    let mp = MT(m, 2).x; let bp = MT(m, 10).x;
    if (mp > 1.0) { t = max(t, mp + 150.0); nm = M_MOLTEN; }
    if (bp > 0.0 && t > bp) { nm = M_VAPOR; f |= F_VAPOR; }
  }
  var aux = Q.w; if (nm != m) { aux = f32(m); }
  wr(o, vec4<f32>(pos, vel)); wr(o + 1, vec4<f32>(f32(nm), t, Q.z, aux)); wr(o + 2, vec4<f32>(0.0, f32(f), R.z, R.w));
  for (var k = 3; k < 7; k++) { wr(o + k, vec4<f32>(0.0)); }
  wr(o + 7, vec4<f32>(pos, 0.0, 0.0));
}
fn hq(i: i32, salt: i32) -> f32 { return f32(pcg(pcg(u32(i) * 7u + u32(salt)) ^ (u32(u.step) * 2654435761u) ^ u32(u.seed * 1000.0))) / 4294967296.0; }

// 테이트 식에서 U (0..V)
fn tate(rp: f32, rt: f32, Y: f32, R: f32, V: f32) -> f32 {
  let c = 0.5 * rp * V * V + Y - R;
  if (c <= 0.0) { return 0.0; }                       // 표적이 너무 단단함: 탄만 깎인다 (머무름)
  if (Y - R >= 0.5 * rt * V * V) { return V; }        // 탄이 너무 단단함: 깎이지 않고 그대로 뚫는다
  let a = 0.5 * (rp - rt); let b = -rp * V;
  if (abs(a) < 1e-4) { return clamp(c / (rp * V), 0.0, V); }
  let D = max(b * b - 4.0 * a * c, 0.0);
  return clamp((-b - sqrt(D)) / (2.0 * a), 0.0, V);
}
// 탄이 깎이지 않고 통째로 파고드는 경우 (속도가 느리고 탄이 단단할 때): 맞닿은 압력이 탄 강도의 몇 배 안쪽이면
// 표적은 탄이 미는 만큼 밀려나고(공동 확장), 탄은 표적 저항 Rt로 느려진다. 그 밖이면 테이트 식(깎이며 뚫음).
fn rigidP(Y: f32, rt: f32, R: f32, V: f32, krig: f32) -> bool { return 0.5 * rt * V * V + R < krig * Y; }
// 탄 입자 a와 표적 입자 b가 맞닿은 한 번의 "만남": 양쪽이 같은 값을 계산해서 둘 중 하나만 물러나게 한다
fn pairH(a: i32, b: i32, salt: u32) -> f32 { return f32(pcg(pcg(u32(a) * 2654435761u + salt) ^ pcg(u32(b) + 7u * salt) ^ (u32(u.step) * 362437u))) / 4294967296.0; }
fn rot(v: vec2<f32>, a: f32) -> vec2<f32> { let c = cos(a); let s = sin(a); return vec2<f32>(c * v.x - s * v.y, s * v.x + c * v.y); }
// 연성 금속(재질 표 항복 > 0): 느리고 단단한 탄에 맞으면 깎여 나가지 않고 이어진 판으로 휘고 늘어나다 찢어진다.
// 그런 만남은 여기서 풀지 않고 보통 접촉 + 결합 소성(phys.wgsl) + 덩어리 소성 흐름(shape.wgsl)에 맡긴다
fn ductile(m: i32) -> bool { return MT(m, 1).x > 0.0 && MT(m, 5).w >= 0.69; }   // 연성 금속만 (근육·젤처럼 무른 재질은 빼고)
fn sameBody(ga: f32, gb: f32) -> bool { return ga > 0.5 && abs(ga - gb) < 0.5; }
// 칸 (x, y)에 깨지지 않은 고체가 있나 (탄 덩어리 g는 빼고)
// 그 칸에 재질 m인 안 깨진 입자가 있나 (CRATER_SPLASH 입구 겉면 찾기: 탄 몸·깎인 탄 조각은 빼고 판만 본다)
fn matAt(p: vec2<f32>, m: i32) -> bool {
  let c = vec2<i32>(floor(p)); if (c.x < 0 || c.y < 0 || c.x >= W || c.y >= H) { return false; }
  let cell = (c.y * W + c.x) * GSTR; let cnt = min(grid[cell], GCAP);
  for (var L = 0u; L < cnt; L++) { let j = i32(grid[gE(cell, L)]) - 1; if (j < 0) { continue; } if (ri(nb(j, 1).x) == m && (ri(nb(j, 2).y) & F_BROKEN) == 0) { return true; } }
  return false;
}
// 칸에 깨지지 않은 같은 재질 입자가 있나 (BRK_RING: 떨어져 나간 파편은 빈칸으로 본다)
fn intactAt(p: vec2<f32>, m: i32) -> bool {
  let c = vec2<i32>(floor(p)); if (c.x < 0 || c.y < 0 || c.x >= W || c.y >= H) { return false; }
  let cell = (c.y * W + c.x) * GSTR; let cnt = min(grid[cell], GCAP);
  for (var L = 0u; L < cnt; L++) {
    let j = i32(grid[gE(cell, L)]) - 1; if (j < 0) { continue; }
    if (ri(nb(j, 1).x) == m && (ri(nb(j, 2).y) & F_BROKEN) == 0) { return true; }
  }
  return false;
}
fn solidAt(p: vec2<f32>, g: f32) -> bool {
  let c = vec2<i32>(floor(p)); if (c.x < 0 || c.y < 0 || c.x >= W || c.y >= H) { return false; }
  let cell = (c.y * W + c.x) * GSTR; let cnt = min(grid[cell], GCAP);
  for (var L = 0u; L < cnt; L++) {
    let j = i32(grid[gE(cell, L)]) - 1; if (j < 0) { continue; }
    let Qj = nb(j, 1); let mj = ri(Qj.x); if (mj == 0) { continue; }
    let Rj = nb(j, 2);
    // 떨어져 나간 조각도 질량이 그 자리에 있다 (무른 조직 속에서 탄 앞의 으깨진 조각을 빈칸으로 보면 맨 앞 입자가 뒷면 파편처럼 탄보다 빠르게 튀어 조직을 뚫고 나갔다)
    if (ri(MT(mj, 0).x) == 1 && !sameBody(Rj.x, g)) { return true; }
  }
  return false;
}
// PLUG(시험, 기본 끔): 내 앞(d 방향)으로 판이 PLUG_N칸 안에서 끝나나 (뒷면이 가깝다: 남은 판이 버티지 못하고 마개로 빠진다)
fn thinAhead(p: vec2<f32>, d: vec2<f32>, g: f32) -> bool {
  for (var k = 0.0; k <= PLUG_N; k += 1.0) { let b = p + d * (1.2 + k); if (!solidAt(b, g) && !solidAt(b + d, g)) { return true; } }
  return false;
}

@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let i = i32(gid.x); let o = i * 8;
  let Q = cur[o + 1]; let mat = ri(Q.x); if (mat == 0) { return; }
  let m0 = MT(mat, 0); let fluidP = MELT_PUSH && (mat == M_MOLTEN || mat == M_VAPOR) && ri(m0.x) != 1; if (ri(m0.x) != 1 && !fluidP) { return; }
  var R = cur[o + 2]; var fl = ri(R.y);
  let P = cur[o]; let pos = P.xy; var vel = P.zw; var T = Q.y;
  let infinite = m0.z > 1e5 || MT(mat, 7).y > 0.5;
  if (infinite) { return; }
  // 폭발물(성형 작약, 반응 장갑, 폭약)은 물리 접촉으로 터져야 하니 여기서 깎거나 부수지 않는다
  if (MT(mat, 3).y > 0.0) { return; }
  let fl0 = fl;
  // 성형 작약이 막 터져 생긴 구리 분류: 표시를 남겨 둔다 (F_DET는 한 단계만 남는다)
  if (mat == M_COPPER && (fl & F_DET) != 0 && (fl & F_BROKEN) != 0) { fl |= F_JET; R.x = 0.0; } // 분류는 탄 껍데기와 따로 논다
  let grp = R.x;
  let isJet = (fl & F_JET) != 0;
  let pinned = (fl & F_PIN) != 0;
  let sp = length(vel);
  let broken = (fl & F_BROKEN) != 0 && !restBrk(fl, vel);
  let st = strT[mat];
  let rho = max(m0.y, 0.05);
  let k2v = u.vreal / u.vmax;                         // 칸/세부단계 → km/s
  let c = vec2<i32>(floor(pos));

  // 이웃 훑기: 나를 때리는 탄(표적 역할), 내가 들어가는 표적(탄 역할)
  var hitV = 0.0; var hitDir = vec2<f32>(0.0); var hitVc = 0.0; var hitRho = 1.0; var hitY = 0.0; var hitJet = false; var hitG = 0.0;
  var tgtN = vec2<f32>(0.0); var tgtW = 0.0; var tRho = 0.0; var tR = 0.0; var tZ = 0.0; var tV = vec2<f32>(0.0); var tGot = false;
  var bJ = -1; var myBody = vec2<f32>(0.0); var wall = false; var sideT = false; var ahead = false; var overlap = false; var allN = vec2<f32>(0.0);
  var dvDeb = 0.0; var pushV = vec2<f32>(0.0); var pushS = 0.0; var pushD = vec2<f32>(0.0); var pushJ = -1; var pushG = 0.0; var aheadG = -1.0;
  var sideDuct = false; var tDuct = 0.0;
  var brkJ = -1; var brkS = 0.0; var brkD = vec2<f32>(0.0);   // BRK_RING: 나를 끌고 나가는 가장 빠른 후면 파편
  var tgtNO = vec2<f32>(0.0); var tgtWO = 0.0; var tRhoO = 0.0; var tRO = 0.0; var tZO = 0.0; var tVO = vec2<f32>(0.0); var tDuctO = 0.0;
  var nearAtk = false; var eOv = 0.0; var nOv = 0.0; var hitJ = -1; var hitR = 9.0; var hitWc = 0.0; var tJ = -1; var tRr = 9.0; var plJ = -1; var plS = 0.0; var plV = vec2<f32>(0.0); var plRho = 1.0; var ljF = 1.0;
  fl &= ~(F_PEN | F_XFER);
  let ledOn = (u32(u.p1) & 1024u) == 0u && (u32(u.p1) & 131072u) == 0u;
  let KJ = 0.5e-3 * k2v * k2v * 1e6;   // 운동 에너지 J = KJ × 질량(재질 표) × 속도²(칸/단계)
  let Ci = aHC(mat, m0.y);
  // MELT_PUSH: 녹은·끓은 금속은 표적·탄 역할 없이, 빠르게 다가오는 탄 몸(깨지지 않은 덩어리 고체)에 밀리기만 한다 (조각 끌기와 같은 식, 운동량은 장부로 그 탄 입자가 낸다)
  if (fluidP) {
    var fS = 0.0; var fV = vec2<f32>(0.0); var fD = vec2<f32>(0.0); var fJ = -1; var bN = vec2<f32>(0.0);   // MELT_BLOCK: 밀리지 않고 버티는 멀쩡한 고체(판·고정) 쪽 방향 합
    for (var dy = -1; dy <= 1; dy++) { for (var dx = -1; dx <= 1; dx++) {
      let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
      let cell = (cc.y * W + cc.x) * GSTR; let cnt = min(grid[cell], GCAP);
      for (var L = 0u; L < cnt; L++) {
        let j = i32(grid[gE(cell, L)]) - 1; if (j < 0 || j == i) { continue; }
        let mj = ri(nb(j, 1).x); if (mj == 0 || ri(MT(mj, 0).x) != 1) { continue; }
        let Rj = nb(j, 2); let pinJ = (ri(Rj.y) & F_PIN) != 0;
        if ((Rj.x < 0.5 && !pinJ) || (ri(Rj.y) & F_BROKEN) != 0) { continue; }
        let Pj = nb(j, 0); let d = Pj.xy - pos; let r = length(d); if (r > 1.0 || r < 1e-4) { continue; }
        let wj = Pj.zw - vel; let spj = length(wj); let dn = d / r;
        if (MELT_BLOCK && (pinJ || !(spj > u.vmin && dot(wj, -dn) > 0.0))) { bN += dn; }
        if (Rj.x < 0.5) { continue; }
        if (spj > u.vmin && dot(wj, -dn) > 0.0 && spj > fS) { fS = spj; fV = Pj.zw; fD = -dn; fJ = j; }
      } } }
    if (fJ < 0 || !ledOn || (u32(u.p1) & 8u) != 0u) { return; }
    var v = vel; let a = fV / max(length(fV), 1e-5); let along = dot(v, a); let tg = length(fV) * PUSH_AX;
    if (along < tg) { v += a * (tg - along); }
    let lat = fD - a * dot(fD, a);
    if (length(lat) > 1e-3) { let ln = normalize(lat); let lv = dot(v, ln); let lt = length(fV) * PUSH_LAT; if (lv < lt) { v += ln * (lt - lv); } }
    { let vm = length(fV); let sv = length(v); if (sv > vm) { v *= vm / sv; } }
    // MELT_BLOCK: 탄 앞 녹은 금속이 멀쩡한 판에 맞닿아 있으면 판 쪽으로는 밀지 않는다(옆으로만 흘러 나감). 예전엔 탄 속도로 판 입자 사이 틈에 밀어 넣어,
    // 실시간 납 350이 3칸 판을 구멍 없이 스며 지나갔다 (MELT_BLOCK_OFF=1이면 예전)
    if (MELT_BLOCK && dot(bN, a) > 0.3) { let bn = normalize(bN); let vb = dot(v, bn); let v0b = max(dot(P.zw, bn), 0.0); if (vb > v0b) { v -= bn * (vb - v0b); } }
    v = P.zw + (v - P.zw) * eScale(v - P.zw, fV, P.zw);
    if (ledger(i, fJ, rho * (v - P.zw), 0.0)) {
      let dvv = v - P.zw; T += max(KJ * rho * dot(dvv, 2.0 * fV - P.zw - v), 0.0) / Ci;
      fl |= F_XFER; wr(o, vec4<f32>(pos, v)); wr(o + 1, vec4<f32>(Q.x, T, Q.z, Q.w)); wr(o + 2, vec4<f32>(R.x, f32(fl), R.z, R.w));
    }
    return;
  }
  for (var dy = -1; dy <= 1; dy++) {
    for (var dx = -1; dx <= 1; dx++) {
      let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
      let cell = (cc.y * W + cc.x) * GSTR; let cnt = min(grid[cell], GCAP);
      for (var L = 0u; L < cnt; L++) {
        let j = i32(grid[gE(cell, L)]) - 1; if (j < 0 || j == i) { continue; }
        let Qj = nb(j, 1); let mj = ri(Qj.x); if (mj == 0) { continue; }
        let n0 = MT(mj, 0);
        if (ri(n0.x) != 1) {
          // 녹은 물질·증기(구멍 속 분출물): 표적은 아니지만 빠른 탄 몸이 이것에 붙잡히지 않게 파고듦 표시를 준다
          if (ri(n0.x) >= 3 && !pinned && length(vel - nb(j, 0).zw) > 3.0 * u.vmin && length(nb(j, 0).xy - pos) < 1.2) { sideT = true; }
          continue;
        }
        let Pj = nb(j, 0); let d = Pj.xy - pos; let r = length(d); if (r > 1.45 || r < 1e-4) { continue; }
        // 깨짐 표시가 있어도 가만히 있는(고정됐거나 쌓여 멈춘) 고체는 흘러가는 분출물이 아니라 표적이다:
        // 예전엔 깨짐 표시만 보고 빠른 탄이 그대로 겹쳐 지나가서, 깨진 채 고정된 강철 속으로 탄이 흔적 없이 쑥 들어가 박혔다
        let Rj = nb(j, 2); let flj = select(ri(Rj.y), ri(Rj.y) & ~F_BROKEN, restBrk(ri(Rj.y), Pj.zw));
        if (sameBody(grp, Rj.x) || (mj == mat && broken == ((flj & F_BROKEN) != 0) && grp < 0.5 && Rj.x < 0.5)) { myBody += d; if (bJ < 0 && sameBody(grp, Rj.x) && (flj & F_BROKEN) == 0) { bJ = j; } if (sp > 1e-4 && dot(d, vel) > 0.5 * r * sp && r < 1.2 && (grp > 0.5 || (u32(u.p1) & 32u) == 0u)) { ahead = true; } continue; }
        let w = vel - Pj.zw;                               // 내가 j 쪽으로 다가가는 상대 속도
        let dn = d / r;
        // 스쳐 지나가는 쌍: 진행 선이 상대 입자 중심에서 0.8칸 넘게 비켜 가면(벽에 나란히 미끄러지는 포탄 가장자리) 파고들지 않는다.
        // 이게 없으면 포신 벽 입자 줄 옆을 300 m/s 넘게 지나가는 포탄을 벽을 뚫는 탄으로 보고 테이트 감속을 걸어, 포탄이 300 m/s에서 더 빨라지지 않았다 (ARM_DBG 4194304로 끔)
        let grzOn = (u32(u.p1) & 4194304u) == 0u;
        // SHATTER: 멈출 탄으로 어림한 덩어리는 구멍 바닥에 깔린 제 머리 부스러기(판에 받쳐 있음)를 표적처럼 깎으며 들어간다(머물며 깎임, dwell).
        // 예전엔 부스러기를 밀기만 해서(dvDeb·물리 접촉) 몸이 두 겹만 깎이고 통째로 섰다(강철 공 900: 104개 중 16개)
        let shatD = u.shg > 0.5 && u.sh0 < 0.5 && abs(grp - u.shg) < 0.5 && !broken && (flj & F_BROKEN) != 0 && (flj & F_JET) == 0;
        // 탄 역할: 내가 빠르고 j가 깨지지 않은 고체이며 내 앞에 있다
        let hard = n0.z > 1e5 || MT(mj, 7).y > 0.5 || MT(mj, 3).y > 0.0;
        if (hard && r < 1.2) { wall = true; }
        // 떨어져 나간 조각·분출물은 빠르게(1 km/s 넘게) 스칠 때만 흘려보내고, 느리면 보통 접촉으로 밀고 밀린다
        // 구멍을 낼 수 있을 때만(테이트: ½ρpV² + Yp > Rt). 못 뚫는 탄·조각이 표면에 닿았다고 장갑 속으로 스며들지 않게
        let vkS = length(w) * k2v;
        let canHole = 0.5 * rho * vkS * vkS + st.x > strT[mj].y || rigidP(st.x, n0.y, strT[mj].y, vkS, u.krig);
        if (!pinned && !hard && sp > u.vmin && r < 1.2 && canHole && dot(dn, vel / sp) > -0.4 && ((flj & F_BROKEN) == 0 || length(vel - Pj.zw) > 3.0 * u.vmin)) {
          sideT = true;
          if ((flj & F_BROKEN) == 0 && ductile(mj) && rigidP(st.x, n0.y, strT[mj].y, length(w) * k2v, u.krig)) { sideDuct = true; }
        }
        // 구멍 속 조각을 탄 몸이 밀고 나갈 때: 물리 접촉(한 점 충격량이 몸 전체를 비틀어 튕겨 낸다) 대신 여기서 진행 방향으로만 운동량을 낸다.
        // 조각은 아래 조각 역할에서 탄 속도로 끌려간다. 탄이 잃는 운동량 = 조각 질량 × 다가간 속도 (비탄성: 에너지는 잃는 쪽)
        if (grp > 0.5 && !broken && !pinned && !hard && sp > u.vmin && (flj & F_BROKEN) != 0 && (flj & F_JET) == 0 && r < 1.0 && !shatD) {
          let cs = dot(w, dn);
          // 탄이 잃는 운동량 = 조각이 실제로 받는 운동량(아래 조각 역할의 끌기와 같은 식: 진행 방향 속도를 탄 속도 0.95배까지). 예전 고정 몫(다가간 속도 × 0.05)은 조각이 받는 것과 안 맞아 운동량이 샜다
          if (cs > 0.0) { sideT = true; if ((u32(u.p1) & 512u) == 0u) { dvDeb += n0.y / rho * cs * 0.05; } else { let ah = vel / sp; dvDeb += n0.y / rho * max(0.95 * sp - dot(Pj.zw, ah), 0.0); } }
        }
        if ((flj & F_BROKEN) == 0 && !hard) { allN += dn; }
        // BRK_RING 후보: 막 떨어져 나간 같은 재질 판 조각이 나한테서 멀어진다
        if (BRK_RING && !broken && r < 1.2 && (((flj & F_BROKEN) != 0 && (flj & F_JET) == 0 && mj == mat) || (BRK_ROD && (flj & F_BROKEN) == 0 && Rj.x > 0.5 && !sameBody(grp, Rj.x) && mj != mat))) { let wv = Pj.zw - vel; let s = length(wv); if (s > 2.0 * u.vmin && dot(wv, dn) > 0.0 && s > brkS) { brkS = s; brkJ = j; brkD = d; } }
        // 내가 겹쳐 지나가는 표적(겹치면 표적 쪽에서 바로 물러난다): 그 일을 내가 낸다 (Rt + 밀어내는 관성)
        // EOV_SWEEP: 일 = 저항 × 이번 세부 단계에 쓸고 간 부피(지나간 거리 sp·dt ÷ 겹침 창 EOV_W칸). 예전엔 겹친 표적 하나에 세부 단계마다 한 입자 부피를 통째로 매겨
        // 겹친 동안(2~3단계) 여러 번 셌다: 374 g 포탄이 6.5 cm 나무판에서 36 kJ(기대 약 13 kJ)를 잃고 720→520 m/s. EOV_OLD=1이면 예전
        if (!pinned && (flj & F_BROKEN) == 0 && !hard && r < 0.75 && sp > u.vmin) { let vk = length(vel - Pj.zw) * k2v; eOv += (strT[mj].y + select(0.6 * n0.y * vk * vk, 0.0, ledOn)) * select(1.0, min(sp * max(u.dt, 1e-3) / EOV_W, 1.0), EOV_SWEEP); nOv += 1.0; }
        if (!pinned && !hard && sp > u.vmin && ((flj & F_BROKEN) == 0 || shatD) && dot(w, dn) > 0.0 && dot(dn, vel / sp) > 0.35) {
          let wt = dot(dn, vel / sp);
          // 진행 선에서 비켜난 표적(0.8칸 넘게)은 따로 모아, 진행 선 위 표적이 하나라도 있을 때만 더한다 (아래 tGot 뒤).
          // 옆으로만 표적이 있으면 벽을 따라 스치는 것이라 파고들지 않는다 (포신 벽을 스치는 포탄). 비스듬히 판을 칠 때는 진행 선 위 표적이 있어 그대로
          if (grzOn && abs(vel.x * dn.y - vel.y * dn.x) / sp * r > 0.6) {
            if (ductile(mj)) { tDuctO += wt; }
            tgtNO += dn * wt; tgtWO += wt; tRhoO += n0.y * wt; tRO += strT[mj].y * wt; tZO += strT[mj].z * wt; tVO += Pj.zw * wt;
          } else {
            if (ductile(mj)) { tDuct += wt; }
            tgtN += dn * wt; tgtW += wt; tRho += n0.y * wt; tR += strT[mj].y * wt; tZ += strT[mj].z * wt; tV += Pj.zw * wt; tGot = true;
            if (r < tRr) { tRr = r; tJ = j; }
          }
        }
        // 표적 역할: j가 빠르게 나에게 온다
        let vj = Pj.zw; let wj = vj - vel; let spj = length(wj);
        // PLUG: 마개 조각(구멍 속에서 앞으로 밀려 빠진 판 조각, F_SPALL)이 나에게 다가온다
        if (PLUG && !broken && (flj & (F_SPALL | F_BROKEN)) == (F_SPALL | F_BROKEN) && spj > u.vmin && r < 1.45 && dot(wj, -dn) > 0.7 * spj && spj > plS) { plS = spj; plJ = j; plV = vj; plRho = n0.y; }
        // 이미 떨어져 나간 조각(분류 빼고)은 파고들지 않는다: 보통 물리 접촉으로 부딪힌다
        let atk = (flj & F_BROKEN) == 0 || (flj & F_JET) != 0 || (mj == M_COPPER && (flj & F_DET) != 0); // 막 터져 아직 분류 표시 전인 구리도 분류
        // 빠른 탄 몸이 나에게 올 때만 (가만히 있는 장갑 쪽으로 내가 날아가는 건 빼고: 그건 보통 접촉으로 튕기거나 쌓인다)
        if (broken && atk && spj > u.vmin && length(vj) > u.vmin && dot(wj, -dn) > 0.0 && (flj & F_PIN) == 0 && r < 1.2) { nearAtk = true; }
        if (broken && !isJet && (flj & F_BROKEN) == 0 && Rj.x > 0.5 && spj > u.vmin && r < 1.0 && dot(wj, -dn) > 0.0 && spj > pushS) { pushS = spj; pushV = vj; pushD = -dn; pushJ = j; pushG = Rj.x; }
        // 나보다 앞에 있는 빠른 덩어리 입자(탄 몸 옆에 낀 조각인지 보기)
        if (broken && !isJet && (flj & F_BROKEN) == 0 && Rj.x > 0.5 && spj > u.vmin && r < 1.45 && dot(d, vj) > 0.3 * r * length(vj)) { aheadG = Rj.x; }
        if (atk && !broken && (fl0 & F_PEN) == 0 && !(grp > 0.5 && sp > max(u.vmin, 0.5 * length(vj))) && spj > u.vmin && ((dot(wj, -dn) > 0.0 && dot(-dn, wj / spj) > 0.35 && !(grzOn && abs(wj.x * dn.y - wj.y * dn.x) / spj * r > craterL(spj * k2v, (flj & F_JET) != 0 || st.y <= CAV_R))) || (r < 0.75 && (flj & F_PEN) != 0))) {
          if (r < 0.75 && (flj & F_PEN) != 0) { overlap = true; }
          let jj = (flj & F_JET) != 0 || (mj == M_COPPER && (flj & (F_DET | F_BROKEN)) == (F_DET | F_BROKEN));
          let Vj = spj * k2v * select(1.0, u.jet, jj);
          if (r < hitR) { hitR = r; hitJ = j; hitWc = spj; }
          if (Vj > hitV) { hitV = Vj; hitVc = spj; hitDir = wj / spj; hitRho = n0.y; hitY = strT[mj].x; hitJet = jj; hitG = Rj.x; }
        }
      }
    }
  }

  // ── 뒷면 깨짐 고리 (BRK_RING, 시험): 출구 둘레 뒷면은 탄 머리에 직접 맞지 않아도 먼저 떨어져 나간 후면 파편에 당겨져 원뿔처럼 깨져 나간다.
  // 내 뒤(파편 가는 쪽)가 비었고, 당기는 파편의 동압 ½ρv²가 항복 Y의 BRK_K배(스폴 강도)를 넘을 때. 받는 속도는 상대 속도의 0.35~0.65배(세대마다 줄어 고리가 몇 칸에서 멈춤),
  // 파편 축에서 바깥으로 비켜남. 운동량은 당긴 파편이 장부로 내고, 파편이 잃는 운동 에너지 중 내가 운동으로 못 받은 몫은 내 열 (claude/brk-ring b8d9b4b 옮김)
  if (BRK_RING && hitV <= 0.0 && brkJ >= 0 && ledOn) {
    let Pj = nb(brkJ, 0); let mj = ri(nb(brkJ, 1).x); let wv = Pj.zw - vel; let s = length(wv); let ax = wv / s;
    let vk = s * k2v;
    if (0.5 * MT(mj, 0).y * vk * vk > BRK_K * st.x && !intactAt(pos + ax * 1.2, mat) && !intactAt(pos + ax * 2.2, mat)) {
      var lat = -(brkD - ax * dot(brkD, ax)); if (length(lat) > 1e-3) { lat = normalize(lat); }
      let dir = normalize(ax + lat * (0.2 + 0.4 * hq(i, 21)));
      var nv = vel + dir * s * (0.35 + 0.3 * hq(i, 22));
      nv = vel + (nv - vel) * eScale(nv - vel, Pj.zw, vel);
      if (ledger(i, brkJ, rho * (nv - vel), 0.0)) {
        let dvv = nv - vel; T += max(KJ * rho * dot(dvv, 2.0 * Pj.zw - vel - nv), 0.0) / Ci;
        fl |= F_BROKEN | F_SPALL | F_XFER; fl &= ~F_PIN; R.x = 0.0;
        wr(o, vec4<f32>(pos, nv)); wr(o + 1, vec4<f32>(Q.x, T, 0.0, Q.w)); wr(o + 2, vec4<f32>(R.x, f32(fl), R.z, R.w));
        return;
      }
    }
  }
  // 조각을 밀고 나가는 탄: 진행 방향으로만 감속 (비틀림 없음)
  // 장부가 켜져 있으면 조각이 실제로 받은 운동량을 장부로 낸다 (어림값 dvDeb는 안 씀)
  if (!ledOn && (u32(u.p1) & 256u) == 0u && dvDeb > 0.0 && sp > 1e-4) { vel -= (vel / sp) * min(dvDeb, 0.25 * sp); }
  // PLUG: 탄에 안 맞았지만 마개 조각이 밀고 들어오고 내 앞 뒷면이 가까우면(남은 판이 얇아 못 버팀) 그 조각과 비탄성으로 합쳐 함께 빠진다.
  // 공통 속도 (m_i v_i + m_j v_j)/(m_i+m_j), 운동량은 장부로 그 조각이 낸다, 잃은 운동 에너지 ½μw²는 내 열
  if (PLUG && ledOn && plJ >= 0 && hitV <= 0.0 && thinAhead(pos, normalize(plV - vel), 0.0)) {
    let vn = (plRho * plV + rho * vel) / (plRho + rho);
    let w = plV - vel; let mu = rho * plRho / (rho + plRho);
    if (ledger(i, plJ, rho * (vn - P.zw), 0.0)) {
      fl |= F_BROKEN | F_SPALL | F_XFER; fl &= ~F_PIN; R.x = 0.0;
      T += KJ * mu * dot(w, w) / Ci;
      wr(o, vec4<f32>(pos, vn)); wr(o + 1, vec4<f32>(Q.x, T, 0.0, Q.w)); wr(o + 2, vec4<f32>(R.x, f32(fl), R.z, R.w));
      return;
    }
  }
  // ── 표적 역할: 구멍이 U칸/단계로 파고든다
  if (hitV > 0.0) {
    // 내 겉면 방향 (같은 몸 이웃의 반대쪽) 으로 입사각을 잰다
    var cosI = 1.0;
    if (length(myBody) > 0.5) { let nOut = -normalize(myBody); cosI = max(dot(-hitDir, nOut), 0.0); }
    let tanc = pow(u.kric * hitRho * hitV * hitV / max(st.y, 0.01), 1.0 / 3.0);
    let ric = !hitJet && cosI < cos(atan(tanc));
    let Vn = select(hitV, hitV * max(cosI, 0.2), ric);
    let rig = !hitJet && rigidP(hitY, rho, st.y, Vn, u.krig);
    var U = tate(hitRho, rho, hitY, st.y, Vn);
    if (rig) { U = Vn; }
    // 연성 금속 판이 느리고 단단한 탄에 밀릴 때: 깎아 내지 않는다 (보통 접촉으로 밀리고 휘다가 결합이 찢어진다)
    let handOff = rig && ductile(mat) && !ric;
    let uc = hitVc * U / max(hitV, 1e-4);              // 칸/단계
    // 맞닿은 만남마다 표적이 물러날 확률 U/V (탄 머리가 깎일 확률은 나머지): 깎인 탄 길이 대비 구멍 깊이가 U/(V−U)가 된다
    var give = false;
    // 구멍 바닥은 U로 나아간다: 탄 머리가 닿아 있는 동안 내 체력을 U·dt 칸만큼 깎고(한 칸 = 체력 전부), 다 깎이면 물러난다.
    // 탄 쪽은 구멍 바닥(이 입자)에 닿으면 깎이므로, 깎인 탄 길이 대비 구멍 깊이가 저절로 U/(V−U)가 된다 (테이트). 확률을 쓰지 않아 실행마다 같다
    var hpN = Q.z;
    // 구멍 벽 소성 일: 탄 머리가 닿아 있는 동안 깎인 체력만큼 열을 받는다 (다 깎여 떨어져 나가면 나머지를 받는다).
    // 그래서 끝까지 깎이지 않고 남은 구멍 가장자리도 받은 일만큼 달궈져 빛난다. 열 합계는 예전(떨어질 때 한 번에)과 같다
    let eHole = select(1.0, 0.0, ledOn && (u32(u.p1) & 65536u) == 0u) * min(6000.0, HEAT_ETA * (0.5 * U * U + st.y / rho) * 1000.0 / max(st.w, 0.1));
    let hp0h = max(m0.z, 1e-3);
    if (hitJ >= 0 && !handOff) {
      let hp0 = max(m0.z, 1e-3);
      hpN = Q.z - hp0 * uc * u.dt * u.p0 * 1.5;
      give = hpN <= 0.0;
    }
    if (rig && overlap && !handOff) { give = true; }
    if (ric) { give = hq(i, 3) < uc * 0.15 * u.dt; }
    if (handOff) { give = false; hpN = Q.z; }
    if (U > 0.0 && give) {
      fl |= F_BROKEN; fl &= ~F_PIN; R.x = 0.0; // 떨어져 나간 조각: 덩어리에서 빠진다
      let q = 0.5 * hitRho * Vn * Vn;
      // 충격 가열: 단위 질량당 에너지 e = ½U² + Rt/ρt (MJ/kg, 구멍 벽을 밀어내는 운동 에너지와 소성 일). 절반쯤이 열이 된다고 보고 비열 약 0.5 kJ/kg·K.
      // 이 온도로 물리 패스가 녹이거나 기화시킨다 (지우지 않는다)
      // 무른 재질과 잘 깨지는 재질은 그 에너지가 대부분 움직임·균열이 되어 열이 적다 (st.w = 비열 ÷ 열이 되는 몫)
      T += eHole * clamp(Q.z / hp0h, 0.0, 1.0);   // 아직 받지 않은 몫
      _ = q;
      let side = vec2<f32>(-hitDir.y, hitDir.x);
      let behind = pos + hitDir * 1.2; var splash = false; var splE = 0.0;
      if (!solidAt(behind, hitG) && !solidAt(behind + hitDir, hitG)) {
        // 뒷면: 후면 파편. 탄 진행 방향으로 원뿔 모양 (±30°)
        fl |= F_SPALL;
        vel = rot(hitDir, (hq(i, 5) - 0.5) * 1.05) * hitVc * (0.45 + 0.5 * hq(i, 6)) * st.z + vel;
        // 맞은 표적 입자는 탄보다 빨라질 수 없다 (비탄성: 이미 끌려가던 속도에 또 더하면 탄의 1.5~1.9배가 됐다)
        { let vmax = max(length(P.zw), 0.95 * hitVc); let sv = length(vel); if (sv > vmax) { vel *= vmax / sv; } }
      } else {
        // 구멍 속: 지우지 않고, 뜨거운 파편(녹으면 용융물, 더 뜨거우면 증기)으로 구멍 벽 바깥과 입구 쪽으로 튄다 (크레이터 분출)
        var sgn = select(-1.0, 1.0, hq(i, 7) < 0.5);
        if (length(myBody) > 0.5) { sgn = select(1.0, -1.0, dot(myBody, side) > 0.0); }
        // 무른 재질은 옆으로 조금 밀리고 탄을 따라 끌려갈 뿐 멀리 튀지 않는다 (좁은 통로)
        vel = vel + (side * sgn * uc * (0.6 + 0.6 * hq(i, 8)) - hitDir * uc * (0.3 + 0.7 * hq(i, 9))) * st.z + hitDir * uc * 0.3 * (1.0 - st.z);
        // 단단한 탄(강도 CAV_R 넘음)에 맞았을 때만: 조각이 조각을 치는 데까지 걸면 조각마다 다음 입자를 같은 식으로 쳐 내 뇌 전체가 줄줄이 부서졌다
        // 무른 조직 공동(SOFT_CAV): 물 같은 매질은 탄 머리 앞에서 옆으로 흘러 비킨다. 탄 방향으로는 머리 속도의 CAV_AX배, 탄 축에서 바깥쪽으로 CAV_LAT배
        // (운동 에너지 ½(AX²+LAT²)U²가 탄이 잃는 일 AX·U²를 넘지 않게: LAT² ≤ 2AX − AX²). 저항 계수가 약 2·AX가 된다
        if (SOFT_CAV && rig && st.y <= CAV_R && hitY > CAV_R) {
          let hp = nb(max(hitJ, 0), 0).xy; let off = pos - hp; var lat = off - hitDir * dot(off, hitDir);
          var out = side * sgn; if (length(lat) > 0.15) { out = normalize(lat); }
          vel = P.zw + hitDir * uc * CAV_AX + out * uc * CAV_LAT * (0.85 + 0.3 * hq(i, 8));
        }
        // PLUG: 남은 판이 얇으면(뒷면 PLUG_N칸 안) 구멍 속 조각은 뒤·옆으로 튀지 못하고 탄 머리에 밀려 앞으로 빠진다(마개·후면 파편).
        // 상대 속도의 PLUG_F배 앞 + PLUG_LAT배 안 옆. 에너지는 아래 eScale이 탄이 줄 수 있는 만큼으로 줄이고, 운동량은 탄 머리(hitJ)가 장부로 낸다
        var plugged = false;
        if (PLUG && ledOn && hitJ >= 0 && thinAhead(pos, hitDir, hitG)) {
          let rel = nb(hitJ, 0).zw - P.zw;
          vel = P.zw + rel * PLUG_F + side * sgn * length(rel) * PLUG_LAT * hq(i, 8);
          fl |= F_SPALL; plugged = true;
        }
        // CRATER_SPLASH(시험, 기본 끔): 입구 겉면 가까운 구멍 조각(탄 몸 말고 앞이 비었고, SPLASH_W칸 옆 앞도 비었음 = 깊은 구멍 속이 아니라 겉면)은 크레이터 가장자리 분출로 뒤·바깥 45°, 속도 SPLASH_F·U로 튄다.
        // 운동량은 남는 판(같은 몸 이웃 bJ, 고정이면 닻)이 낸다(판이 앞으로 밀림, 탄은 뒤로 일을 못 하므로). 운동 에너지는 탄 머리(hitJ)가 앞쪽 운동량을 더 내어(감속) 낸다
        // (xfer 6NP 둘째 장부 칸): 구멍을 판 일 중 관성 몫 ½ρU²(조각마다 ½mU²의 SPLASH_ETA배까지)이 판 물질의 옆·뒤 흐름이 되는 것
        let spSurf = SPLASH_W <= 0.0 || (!matAt(pos - hitDir * 1.2 + side * SPLASH_W, mat) && !matAt(pos - hitDir * 1.2 - side * SPLASH_W, mat));   // 겉면(옆 앞도 빔) 아니면 깊은 구멍 속: SPLASH_AD(≥0)면 구멍 벽 따라 뒤로 빠지는 각. SPLASH_RD: 내 뒤(탄 쪽) SPLASH_RD칸에 판이 남아 있을 때만 (얇은 판·뒷면 가까이는 마개·후면 파편으로 앞으로 나간다)
        let spOff = pos - nb(max(hitJ, 0), 0).xy; let spLat = length(spOff - hitDir * dot(spOff, hitDir));
        if (CRATER_SPLASH && !plugged && !rig && st.y > CAV_R && hitJ >= 0 && bodyTo(bJ) >= 0 && ((SPLASH_LAT > 0.0 && spLat > SPLASH_LAT) || (!matAt(pos - hitDir * 1.2, mat) && !matAt(pos - hitDir * 2.2, mat) && SPLASH_FRONT && (SPLASH_W <= 0.0 || SPLASH_AD >= 0.0 || spSurf) && (SPLASH_RD <= 0.0 || matAt(pos + hitDir * SPLASH_RD, mat))))) {
          let hp = nb(hitJ, 0).xy; let off = pos - hp; let lat = off - hitDir * dot(off, hitDir);
          var out = side * sgn; if (length(lat) > 0.15) { out = normalize(lat); }
          let spA = select(SPLASH_AD, SPLASH_A, spSurf); var dv = (out * sin(spA) - hitDir * cos(spA)) * uc * SPLASH_F * (0.8 + 0.4 * hq(i, 8));
          let avail = KJ * rho * uc * uc * SPLASH_ETA;   // 이 조각 몫의 관성 일 ½·m·U²까지
          let ke = KJ * rho * dot(dv, dv); if (ke > avail) { dv *= sqrt(avail / max(ke, 1e-9)); }
          splE = KJ * rho * dot(dv, dv); if (splE > 0.0) { vel = P.zw + dv; splash = true; if (SPLASH_DBG) { fl |= 4194304; } }
        }
        if (!splash) { let vmax = max(length(P.zw), 0.95 * hitVc); let sv = length(vel); if (sv > vmax) { vel *= vmax / sv; } }
        // 지우지 않는다: 일부는 충격열로 녹거나 기화해 운동량을 가진 채 흘러나간다 (질량 보존, 구멍이 막히지 않음)
        if (hq(i, 10) < u.vanish) { fl |= F_BROKEN; R.x = 0.0; shockMelt(o, pos, vel, T, Q, R); return; }
      }
      // 분출 장부: 조각이 얻는 운동량 m·dv 중 앞쪽 m·w는 탄 머리(hitJ)가, 나머지는 판(bJ)이 낸다. w = |dv|²/(2·vb)라 탄이 잃는 운동 에너지 m·w·vb = 조각이 얻는 ½m|dv|² (판은 덩어리·닻이라 운동 에너지 거의 안 받음)
      if (splash) { let vb = dot(nb(hitJ, 0).zw - P.zw, hitDir); let dvS = vel - P.zw; let w = select(0.0, dot(dvS, dvS) / (2.0 * vb), vb > 1e-3);
        if (vb > 1e-3 && ledger(i, bodyTo(bJ), rho * (dvS - hitDir * w), 0.0)) { fl |= F_XFER; xfer[6 * i32(arrayLength(&xfer) / 9u) + i] = vec4<f32>(f32(hitJ + 1), rho * hitDir * w, 0.0); } else { vel = P.zw; }
        wr(o, vec4<f32>(pos, vel)); wr(o + 1, vec4<f32>(Q.x, T, 0.0, Q.w)); wr(o + 2, vec4<f32>(R.x, f32(fl), R.z, R.w)); return; }
      if (ledOn) { let vA0 = nb(max(hitJ, 0), 0).zw; vel = P.zw + (vel - P.zw) * eScale(vel - P.zw, vA0, P.zw); }
      // LJ_CAP(탄 속도 LJ_CAPV km/s 넘을 때만, 느린 납탄은 예전대로): 쳐 내진 조각이 받는 열도 녹는점 LJ_CAPF배까지만, 넘는 몫은 장부 열로 쳐 낸 탄 입자(탄 머리 소성 일)에게
      var hX = 0.0; var hMe = 0.0;
      { let vA = nb(max(hitJ, 0), 0).zw; let dvv = vel - P.zw; hMe = select(max(KJ * rho * dot(dvv, 2.0 * vA - P.zw - vel), 0.0), 0.0, (u32(u.p1) & 4096u) != 0u);
        if (LJ_CAP && MT(mat, 2).x > 0.0 && hitV > LJ_CAPV) { let room = max((MT(mat, 2).x * LJ_CAPF - T) * Ci, 0.0); hX = max(hMe - room, 0.0); hMe -= hX; } }
      if ((u32(u.p1) & 16384u) == 0u && ledger(i, hitJ, rho * (vel - P.zw), hX)) { fl |= F_XFER;   // 나를 쳐 낸 탄 입자가 낸다
        // 탄이 잃은 운동 에너지(탄 속도 · 준 운동량) 중 내가 운동으로 못 받은 몫은 맞은 자리 열이 된다
        T += hMe / Ci; }
      wr(o, vec4<f32>(pos, vel)); wr(o + 1, vec4<f32>(Q.x, T, 0.0, Q.w)); wr(o + 2, vec4<f32>(R.x, f32(fl), R.z, R.w));
      return;
    }
    if (hpN != Q.z) { wr(o + 1, vec4<f32>(Q.x, Q.y + eHole * clamp((Q.z - max(hpN, 0.0)) / hp0h, 0.0, 1.0), hpN, Q.w)); }
  }

  // ── 탄 역할 (떨어져 나간 조각은 빼고, 분류는 넣는다)
  var hpOut = Q.z;
  // EOV_ONE: 탄 입자 하나가 쓸고 가는 면은 하나다. 겹친 표적이 둘셋이어도(입자 격자 사이를 지날 때) 일은 평균 한 몫만 (예전엔 겹친 수만큼 더해
  // 374 g 포탄 424 m/s가 나무 6.5 cm에서 운동량 25%를 잃음, 기대 약 12%). EOV_SUM=1이면 예전
  if (EOV_ONE && nOv > 1.0) { eOv /= nOv; }
  // TOUCH_SPLIT: 맞닿았거나, 앞으로 TOUCH_LOOK 단계(약 3프레임) 안에 닿을 남의 고체가 진행 선 위에 있으면 그 속도를 적는다.
  // 엔진이 묶음마다 읽어 다음 묶음들을 TOUCH_CELL칸으로 잘게 쪼갠다 (읽기가 1~2묶음 늦어서 미리 본다). 덩어리 탄 몸 입자만, 칸마다 첫 입자만 본다
  if (TOUCH_SPLIT && !broken && grp > 0.5 && sp > u.vmin) {
    var hit = tJ >= 0 && tRr < 1.6;
    let dir = vel / sp; let L = min(sp * TOUCH_LOOK, 96.0);
    for (var s = 1.5; s < L && !hit; s += 1.0) {
      let cc = vec2<i32>(floor(pos + dir * s)); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { break; }
      let cell = (cc.y * W + cc.x) * GSTR; let cnt = min(grid[cell], GCAP);
      for (var L2 = 0u; L2 < cnt; L2++) {
        let j = i32(grid[gE(cell, L2)]) - 1; if (j < 0) { continue; }
        let mj = ri(nb(j, 1).x); if (mj == 0 || ri(MT(mj, 0).x) != 1) { continue; }
        if (sameBody(grp, nb(j, 2).x)) { continue; }
        hit = true; break;
      }
    }
    if (hit) { atomicMax(&lstA[LST_T], bitcast<u32>(sp)); }
  }
  if (tGot) { tgtN += tgtNO; tgtW += tgtWO; tRho += tRhoO; tR += tRO; tZ += tZO; tV += tVO; tDuct += tDuctO; }
  if (tGot && tgtW > 0.0 && (!broken || isJet)) {
    // 겉면 방향은 둘레의 표적 입자 전부로 잰다: 평평한 겉면이면 법선, 이미 판 구멍 속이면 벽이 서로 지워져 앞쪽이 된다
    var n = normalize(tgtN); if (length(allN) > 0.3) { n = normalize(allN); }
    let rt = tRho / tgtW; let Rt = tR / tgtW; let hz = tZ / tgtW; let vt = tV / tgtW;
    let w = vel - vt; let wc = length(w); let wd = w / max(wc, 1e-5);
    var V = wc * k2v; if (isJet) { V *= u.jet; }
    let cosI = max(dot(wd, n), 0.0);
    let tanc = pow(u.kric * rho * V * V / max(Rt, 0.01), 1.0 / 3.0);
    if (!isJet && cosI < cos(atan(tanc))) {
      // 도탄: 표적 쪽 속도 성분을 꺾는다 (조금만 되튐), 미끄러지는 쪽은 마찰로 약간 줄인다
      let vn = dot(w, n);
      if (vn > 0.0) { vel -= n * vn * 1.15; vel -= (w - n * vn) * 0.02; }
      T += min(200.0, 20.0 * 0.5 * rho * V * V * cosI);
    } else {
      // SHATTER(시험, 기본 끔): 쏠 때 엔진이 '멈출 탄'으로 어림한 덩어리(u.shg)는 통째로 박히지 않고 머리가 깎이며 부서진다(아래 판 면 따라 튐)
      let shat = u.shg > 0.5 && abs(grp - u.shg) < 0.5 && !isJet;
      let rig = !isJet && rigidP(st.x, rt, Rt, V, u.krig) && !shat;
      if (rig && tDuct > 0.5 * tgtW) {
        // 연성 금속 판을 미는 느린 탄: 보통 접촉으로 민다 (파고듦 표시 없음). 판이 휘고 탄도 뭉개진다.
        // 그래도 금속을 밀어 헤치는 저항은 받는다: 표적 저항 Rt × 머리 넓이 (풀려난 판 입자가 가볍게 비켜나도 탄은 그만큼 느려진다. 이게 없으면 느린 탄이 두꺼운 강철을 뚫었다)
        // 구멍 바닥이 단계마다 1.5·V·dt 칸 물러난다고 보고, 그 부피 × Rt 만큼의 일을 탄 머리가 낸다 (강체 맞춤이 몸 전체로 나눈다). 잃은 운동 에너지의 1할만 머리가 소성 일로 데워진다(나머지는 판 쪽이 휘고 데워지며 받는다)
        if (tJ >= 0 && !ahead && tRr < 1.45 && grp > 0.5) {
          let E = Rt * min(wc * u.dt * 1.5, 1.0);
          let dvk = E / (max(rho, 0.05) * max(V, 1e-3));
          let v0 = vel;
          vel -= wd * min(dvk / k2v, wc * 0.5);
          let dke = 0.5 * (dot(v0, v0) - dot(vel, vel)) * k2v * k2v;
          // 강체 관통은 소성 일 대부분이 표적 쪽(구멍 둘레)에서 난다. 탄 머리는 1할만 받고, 녹는점 0.8배 위로는 이 열로 못 올린다 (머리 입자 몇 개가 몸 전체 감속 일을 다 받아 텅스텐이 3500°C까지 갔다)
          if ((u32(u.p1) & 16u) == 0u) { let Tcap = 0.8 * MT(mat, 2).x; if (T < Tcap) { T = min(Tcap, T + min(600.0, 0.1 * max(dke, 0.0) * 1000.0 / max(st.w, 0.1))); } }
          // 모든 표적 vt 기준(LJ_DUCT_ABS=1이면 연성 금속 표적만 예전 방식: 대포 장면 포구 속도는 올랐지만 강철 표적 열 비율이 1.01~1.26으로 에너지가 생겨 기본은 끔)
          // 열 lj는 표적 속도 vt 기준(받는 쪽이 운동으로 받는 몫 dp·vt를 뺀 나머지)이라 장부상 에너지가 정확하다. 탄이 잃은 운동 에너지를 그대로 열로 주면(LJ_ABS=1)
          // 표적이 받아 간 운동 에너지를 한 번 더 세어 납탄→근육 열 비율이 1을 넘었다(데스크탑 1.02~1.04, 공동 찢기 열까지 넣으면 1.25)
          { let v0r = P.zw - select(vec2<f32>(0.0), vt, LED_FWD && !LJ_ABS && (LJ_REL_ALL || tDuct < 0.5 * tgtW)); let v1r = vel - select(vec2<f32>(0.0), vt, LED_FWD && !LJ_ABS && (LJ_REL_ALL || tDuct < 0.5 * tgtW)); let lj = select(KJ * rho * (dot(v0r, v0r) - dot(v1r, v1r)) - (T - Q.y) * Ci, 0.0, (u32(u.p1) & 524288u) != 0u); let to = select(bodyTo(tJ), tJ, LED_FWD); edA(69u, lj); edA(71u, -lj); if (LJ_SPLIT && lj > 0.0) { T += lj * (1.0 - ljF) / max(Ci, 0.05); } let ljC = ljCap2(tJ, lj * ljF, sp * k2v > LJ_CAPV); let tisT = tisJ(tJ); let hx = heatRing(i, pos, grp, lj * ljF - ljC, tisT); T += select(hx, 0.0, tisT) / max(Ci, 0.05); let ljK = select(ljC, ljC + hx, tisT); if (ledger(i, to, rho * (vel - P.zw), ljK)) { fl |= F_XFER; } else { if (ledger(i, tJ, vec2<f32>(0.0), ljK)) { fl |= F_XFER; } else { edA(70u, lj); } if (LED_DBG && any(vel != P.zw)) { xfer[4 * i32(arrayLength(&xfer) / 9u) + i] = vec4<f32>(-1.0, rho * (vel - P.zw), lostCat(tJ)); } } }   // 탄이 잃은 운동량은 밀린 판이 받는다
          wr(o, vec4<f32>(pos, vel)); wr(o + 1, vec4<f32>(Q.x, T, Q.z, Q.w));
        }
        wr(o + 2, vec4<f32>(R.x, f32(fl), R.z, R.w));
        return;
      }
      var U = tate(rho, rt, st.x, Rt, V);
      if (rig) { U = V; }
      if (LJ_SPLIT) { ljF = clamp(U / max(V, 1e-4), 0.0, 1.0); }
      let ec = wc * (1.0 - U / max(V, 1e-4));          // 깎이는 속도 칸/단계
      var erode = false;
      // 탄 머리도 닿아 있는 동안 (V−U)·dt 만큼 체력이 깎이고 다 깎이면 떨어져 나간다.
      // 서로 다가간 거리를 표적 U/V, 탄 (V−U)/V 몫으로 나누는 셈이라 깎인 길이 대비 구멍 깊이가 테이트 식 U/(V−U)가 된다 (1.5는 닿는 거리 보정)
      // MUSH_DUCT(시험, 기본 끔): 연성 금속 판이라도 탄보다 훨씬 단단하면(Rt > 4·탄 강도, 납·구리 → 강철) MUSH_V(km/s) 아래에서는 머리가 떨어져 나가지 않고 퍼진다(버섯).
      // 예전엔 비금속 표적만이라 납 350 → 강철판이 머리부터 낱알로 깎여 판 앞에 빛나는 덩어리로 쌓이고 몸은 곧은 토막으로 남았다
      let mushT = tDuct < 0.5 * tgtW || (MUSH_DUCT && Rt > 4.0 * st.x && V < MUSH_V);
      let mushOK = ductile(mat) && grp > 0.5 && !isJet && !rig && mushT && Rt > 0.5 * st.x && V < 1.0 && (u32(u.p1) & 1048576u) == 0u;
      var hpP = Q.z;
      if (!ahead && !rig && tJ >= 0) {
        hpP = Q.z - max(m0.z, 1e-3) * ec * u.dt * 1.5 / select(1.0, max(u.jetlen, 0.1), isJet);
        erode = hpP <= select(select(0.0, 0.6 * max(m0.z, 1e-3), mushOK), u.shk * max(m0.z, 1e-3), shat && u.shk > 0.0);   // SHATTER_HP: 멈출 탄은 체력 이만큼 남아도 깎여 나간다(1이면 닿자마자)   // 뭉개지는 탄은 체력 4할만 깎여도 퍼진다 (납은 금방 흐른다)
        hpOut = max(hpP, 0.0);
      }
      // 분류: 입자 하나가 실제 분류의 긴 토막이라, 만날 때마다 표적은 물러나고 분류는 (V−U)/U ÷ jetlen 확률로 닳는다.
      // 분류 입자 하나가 파는 깊이 = jetlen × U/(V−U) ≈ jetlen × √(ρ분류/ρ표적)
      _ = ec;
      // 뭉개짐(버섯 모양): 무른 연성 금속 탄(납·구리)이 자기보다 단단한 비금속(뼈·세라믹·돌)을 느리게(1 km/s 아래) 때리면
      // 머리가 떨어져 나가지 않고 덩어리(강체)에서만 빠져 결합으로 이어진 채 옆으로 퍼진다 (phys 결합 소성이 납작하게 늘린다).
      // 이미 퍼진 입자(덩어리 밖)가 또 깎이면 그때 떨어져 나간다
      let mush = erode && mushOK;
      if (mush) {
        R.x = 0.0; fl &= ~F_PIN;
        let side = vec2<f32>(-wd.y, wd.x);
        var sgn = select(-1.0, 1.0, hq(i, 12) < 0.5);
        if (length(myBody) > 0.5) { sgn = select(1.0, -1.0, dot(myBody, side) > 0.0); }
        let uc = wc * U / max(V, 1e-4);
        let v0 = vel;
        vel = vt + wd * uc + side * sgn * ec * (0.25 + 0.15 * hq(i, 13));
        let dke = 0.5 * (dot(v0, v0) - dot(vel, vel)) * k2v * k2v;
        // MUSH_DUCT로 단단한 금속판에 퍼질 때는 판이 거의 안 움직여 잃은 운동 에너지가 다 탄의 소성 열이 된다(η 몫만 주면 장부 0.44)
        let mhd = MUSH_DUCT && tDuct >= 0.5 * tgtW;
        if (mhd) { fl |= F_MUSH; }
        T += min(600.0, select(HEAT_ETA, MUSH_ETA, mhd) * max(dke, 0.0) * 1000.0 / max(st.w, 0.1));
        hpOut = max(m0.z, 1e-3);
      } else if (erode) {
        // 탄 머리가 깎여 나간다: 대부분 녹아 흩어지고, 남은 조각은 구멍 벽을 따라 옆·뒤로
        fl |= F_BROKEN; fl &= ~(F_PIN | F_JET); R.x = 0.0;
        let side = vec2<f32>(-wd.y, wd.x);
        var sgn = select(-1.0, 1.0, hq(i, 12) < 0.5);
        if (length(myBody) > 0.5) { sgn = select(1.0, -1.0, dot(myBody, side) > 0.0); }
        let uc = wc * U / max(V, 1e-4);
        let v0 = vel;
        // 깎인 탄 머리는 구멍 바닥을 따라 옆으로 흘러나가는데, 그 일 대부분이 소성 변형열이 된다: 옆 속도는 깎이는 속도의 0.15~0.35배 (예전 0.3~0.7배면 납 조각이 탄보다 빨리 사방으로 튀어 조직을 뚫었다)
        vel = vt + wd * uc * 0.7 + side * sgn * ec * (0.15 + 0.2 * hq(i, 13));
        // SPLAT(시험, 기본 끔): 무른 연성 탄(납·구리)이 자기보다 훨씬 단단한 판에 거의 못 들어가면(U < ¼V) 깎인 머리는 판 면을 따라 옆·조금 뒤로
        // 거의 처음 빠르기로 흩어진다(유체처럼 흐름, 납 강도 일 Yp/ρ는 ½V²의 몇 %뿐). 예전엔 옆 0.15~0.35배라 납이 판 앞에 덩어리로 서서
        // 운동 에너지 거의 다가 그 자리 열이 됐다(납 600 → 강철 10칸, 납 최고 3000°C). 남은 운동 에너지는 그대로 조각에 남고 열(lj)은 잃은 몫만
        var spl = false;
        if ((SPLAT && ductile(mat) && Rt > 4.0 * st.x && U < 0.25 * V && !isJet) || shat) { spl = true;
          if (shat) { sgn = select(-1.0, 1.0, hq(i, 12) < 0.5); fl |= F_MUSH; }   // F_MUSH: 부서진 탄 부스러기 표시(phys MOLT_HEAT 고정 판 쌍 열에서 뺌)   // 멈출 탄은 구멍 바닥 가운데에서 양옆으로 고르게 (몸 쪽 판정은 거의 뒤라 한쪽으로만 쏠렸다)
          let kf = sqrt(max(1.0 - 2.0 * (st.x / max(rho, 0.05)) / max(ec * ec * k2v * k2v, 1e-6), 0.0));
          let dir = normalize(side * sgn * (1.0 - 0.3 * hq(i, 13)) - wd * SPLAT_BACK * (0.5 + hq(i, 15)));
          vel = vt + wd * uc + dir * ec * SPLAT_K * kf;
        }
        // 깎인 탄 머리의 충격 가열: 이 입자가 잃은 운동 에너지의 일부만 열이 된다 (잃은 것보다 많이 데우지 않는다)
        // 깎인 탄 머리가 받는 충격열: 탄 쪽 충격 압축 ½(V−U)²와 소성 일 Yp/ρp (MJ/kg). 잃은 운동 에너지의 나머지는 조각의 움직임과 표적 쪽으로 간다
        let dke = 0.5 * (dot(v0, v0) - dot(vel, vel)) * k2v * k2v;    // MJ/kg
        let eh = select(min(0.5 * (V - U) * (V - U) + st.x / rho, max(dke, 0.0)), max(dke, 0.0), spl);   // SPLAT: 흩어진 조각이 표적에 남기는 몫은 없다(판에 막힘): 잃은 운동 다 열
        T += min(6000.0, HEAT_ETA * eh * 1000.0 / max(st.w, 0.1));
        // 깎인 탄 머리도 지우지 않고 일부는 녹은·증기 입자로 바꿔 속도를 유지한 채 날려 보낸다
        if (hq(i, 14) < u.vanish) { shockMelt(o, pos, vel, T, Q, R); return; }
      } else {
        if ((u32(u.p1) & 4u) == 0u && !wall && U > 0.02 * V) { fl |= F_PEN; }
        // 깎이며 뚫을 때: 내 앞 표적이 물러나면(표적 쪽과 같은 쌍 해시) 그 표적을 데운 열 η(½U² + Rt/ρt)를 내가 낸다.
        // ΔV = E / (ρp V) (km/s). 통째로 파고들 땐 감속 힘이 이미 그 일을 하므로 따로 내지 않는다
        if (tJ >= 0 && !ahead) {
          // 구멍 바닥은 단계마다 1.5·U·dt 칸 물러난다(표적 쪽 체력 깎기와 같은 양). 그 부피만큼:
          //   깎이며 뚫을 때는 데운 열 η(½U² + Rt/ρt)을, 통째로 파고들 때는 밀어낸 일 전부(Rt/ρt + 0.6V²: 저항과 조각을 밀어내는 관성)를 낸다
          if (tRr < 1.45) {
            // 깎이며 뚫을 때 구멍 바닥에서 떨어진 조각에 준 운동 에너지도 낸다 (표적 쪽 튀는 속도와 같은 식, h = 튀는 몫)
            let kick = 0.5 * ((0.9 * hz) * (0.9 * hz) + (0.3 * (1.0 - hz) - 0.65 * hz) * (0.3 * (1.0 - hz) - 0.65 * hz)) * U * U;
            // 장부가 켜져 있으면 떨어진 조각의 움직임은 조각 쪽 장부로 따로 내므로 여기서는 구멍 벽 저항 일(Rt)만 (열이 된다)
            var es = select(HEAT_ETA * hz * (0.5 * U * U + Rt / max(rt, 0.05)) + kick, Rt / max(rt, 0.05) + 0.6 * V * V, rig);
            if (ledOn) { es = select(HEAT_ETA * hz * (0.5 * U * U + Rt / max(rt, 0.05)), Rt / max(rt, 0.05), rig); }
            let E = rt * es * min(wc * U / max(V, 1e-4) * u.dt * 1.5, 1.0);
            let dvk = E / (max(rho, 0.05) * max(V, 1e-3));
            // RIG_ONE: 통째로 파고들 때(rig)는 겹친 표적 경로(eOv, 아래)가 저항 Rt 일을 이미 낸다. 여기서도 구멍 바닥 부피 × Rt(1.5배)를 또 매기면 Rt를 두 번 셌다
            // (374 g 포탄 424 m/s → 나무 6.5 cm 운동량 25% 잃음, 기대 약 12%). RIG_TWICE=1이면 예전
            if ((u32(u.p1) & 64u) == 0u && !(RIG_ONE && rig && (eOv > 0.0 || RIG_ONLYOV))) { vel -= wd * min(dvk / k2v, wc * 0.5); }
          }
        }
      }
      if ((u32(u.p1) & 128u) == 0u && (fl & F_BROKEN) == 0 && eOv > 0.0 && (fl & F_PEN) != 0 && rig) {
        // 통째로 파고들 땐 겹친 표적이 바로 물러나니 밀어낸 일 전부를 낸다 (깎이며 뚫을 땐 구멍 바닥 쪽에서 낸다)
        let dvk = eOv / (max(rho, 0.05) * max(V, 1e-3));
        vel -= wd * min(dvk / k2v, wc * 0.5);
      }
      if ((fl & F_BROKEN) == 0 && grp > 0.5 && !ahead) {
        // 감속: 깎이며 뚫을 땐 탄 강도 Yp (테이트 꼬리 감속), 통째로 파고들 땐 표적 저항 Rt와 밀어내는 관성 ½ρtV²가 몸 전체를 늦춘다.
        // 에너지: 통째로 파고들 때 이 힘 × 거리가 구멍 부피 × (Rt + ½ρtV²)이고, 표적 쪽 가열(η(½U² + Rt/ρt), U=V)은 그 일부라 열이 잃은 운동 에너지를 넘지 않는다.
        // 깎이며 뚫을 땐 깎인 탄 머리가 잃은 운동 에너지가 구멍을 판다 (테이트).
        // 머리 입자에만 걸면 강체 맞춤이 몸 전체로 나눈다 → 몸 감속 = 강도 / (밀도 × 길이)
        let dv = select(min(u.kdec * st.x / rho * u.dt, wc * 0.5), 0.0, rig); // 통째로 파고들 땐 겹친 표적을 밀어낸 일(위)이 감속이다
        vel -= wd * dv;
      }
    }
    { let v0r = P.zw - select(vec2<f32>(0.0), vt, LED_FWD && !LJ_ABS && (LJ_REL_ALL || tDuct < 0.5 * tgtW)); let v1r = vel - select(vec2<f32>(0.0), vt, LED_FWD && !LJ_ABS && (LJ_REL_ALL || tDuct < 0.5 * tgtW)); let lj = KJ * rho * (dot(v0r, v0r) - dot(v1r, v1r)) - (T - Q.y) * Ci; let to = select(bodyTo(tJ), tJ, LED_FWD); edA(69u, lj); edA(71u, -lj); if (LJ_SPLIT && lj > 0.0) { T += lj * (1.0 - ljF) / max(Ci, 0.05); } let ljC = ljCap2(tJ, lj * ljF, sp * k2v > LJ_CAPV); let tisT = tisJ(tJ); let hx = heatRing(i, pos, grp, lj * ljF - ljC, tisT); T += select(hx, 0.0, tisT) / max(Ci, 0.05); let ljK = select(ljC, ljC + hx, tisT); if (ledger(i, to, rho * (vel - P.zw), ljK)) { fl |= F_XFER; } else { if (ledger(i, tJ, vec2<f32>(0.0), ljK)) { fl |= F_XFER; } else { edA(70u, lj); } if (LED_DBG && any(vel != P.zw)) { xfer[4 * i32(arrayLength(&xfer) / 9u) + i] = vec4<f32>(-1.0, rho * (vel - P.zw), lostCat(tJ)); } } }   // 탄(머리)이 잃은 운동량은 파고든 표적이 받는다
    wr(o, vec4<f32>(pos, vel)); wr(o + 1, vec4<f32>(Q.x, T, hpOut, Q.w)); wr(o + 2, vec4<f32>(R.x, f32(fl), R.z, R.w));
    return;
  }
  // 옆면만 구멍 벽에 닿은 탄 입자: 구멍 벽이 몸 전체를 붙잡지 않게 (실제 구멍은 탄보다 넓다)
  if ((u32(u.p1) & 1u) == 0u && sideT && !sideDuct && !wall && ((grp > 0.5 && !broken) || isJet)) { fl |= F_PEN; }
  // 구멍 속 조각이 빠른 탄과 겹쳐 있으면 서로 밀어내지 않는다 (겹침 밀어내기가 탄을 가속시키지 않게). 조각은 이미 튀는 속도를 받았다
  if ((u32(u.p1) & 2u) == 0u && broken && !isJet && nearAtk) { fl |= F_PEN; }
  // 조각 역할: 탄 몸과 겹친 조각은 탄 속도로 끌려가고 탄 축에서 조금 비켜난다 (탄이 그 운동량을 위에서 냈다)
  var velOut = any(vel != P.zw); var Tchg = false;
  // 탄 몸 옆에 낀 조각(같은 탄 몸이 내 앞에도 있음)은 다시 끌지 않는다: 이미 밀려난 조각을 탄이 지나가는 내내 끌면
  // 조각이 구멍 벽에 비벼 잃는 운동량을 탄이 계속 대신 내서 무른 조직(뇌)에서 감속이 2배쯤 됐다. 탄 머리 앞의 조각만 끈다
  // 연성 금속 조각(강철판에서 떨어진 것)은 빼고 무른 조직 조각에만: 데스크탑 1700 m/s 55° 강철에서 잔여 속도가 22.96→17.87로 떨어졌다
  if (PUSH_NOSE && !ductile(mat) && pushS > 0.0 && abs(aheadG - pushG) < 0.5) { pushS = 0.0; }
  // PUSH_SOFT: 탄 속도로 끌고 가는 조각 역할은 물처럼 흐르는 무른 조직(저항 R < PUSH_RMAX GPa)만. 나무·플라스틱·뼈처럼 단단한 조각은 탄 앞 물리 접촉이 이미 밀어내서
  // 끌기까지 하면 관성 몫을 두 번 셌다 (374 g 포탄 424 m/s → 나무 6.5 cm 잔여 74%, 끌기 빼면 78%). PUSH_ALL=1이면 예전
  if (PUSH_SOFT && pushS > 0.0 && st.y >= PUSH_RMAX) { pushS = 0.0; }
  if (pushS > 0.0 && (u32(u.p1) & 8u) == 0u) {
    let a = pushV / max(length(pushV), 1e-5); let along = dot(vel, a);
    let tgt = length(pushV) * PUSH_AX;
    if (along < tgt) { vel += a * (tgt - along); }
    let lat = pushD - a * dot(pushD, a);
    // 옆으로 비켜나는 속도는 목표값까지만 (단계마다 더하면 쌓여서 조각이 탄보다 빨라지고 탄 앞으로 튀어 나가 조직을 다 부쉈다)
    if (length(lat) > 1e-3) { let ln = normalize(lat); let lv = dot(vel, ln); let lt = length(pushV) * select(PUSH_LAT, u.p2, u.p2 > 0.0); if (lv < lt) { vel += ln * (lt - lv); } }
    // 끌려가는 조각은 탄보다 빠를 수 없다
    { let vm = length(pushV); let sv = length(vel); if (sv > vm) { vel *= vm / sv; } }
    velOut = true;
    if (ledOn) { vel = P.zw + (vel - P.zw) * eScale(vel - P.zw, pushV, P.zw); }
    if ((u32(u.p1) & 32768u) == 0u && ledger(i, pushJ, rho * (vel - P.zw), 0.0)) { fl |= F_XFER;   // 끌고 가는 탄 입자가 낸다
      let dvv = vel - P.zw; T += select(max(KJ * rho * dot(dvv, 2.0 * pushV - P.zw - vel), 0.0) / Ci, 0.0, (u32(u.p1) & 8192u) != 0u); Tchg = true; }
  }
  if (velOut) { wr(o, vec4<f32>(pos, vel)); }
  if (Tchg) { wr(o + 1, vec4<f32>(Q.x, T, rd(o + 1).z, Q.w)); }
  if (fl != fl0 || R.x != rd(o + 2).x) { wr(o + 2, vec4<f32>(R.x, f32(fl), R.z, R.w)); }
}

// ARM_OUT: armor가 aout에 쓴 칸을 cur로 옮기고 표시를 지운다
@compute @workgroup_size(128)
fn aapply(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let i = i32(gid.x); let f = aflag[i]; if (f == 0u) { return; }
  if (EDIAG) {
    let P0 = cur[i * 8]; let Q0 = cur[i * 8 + 1]; var P1 = P0; var Q1 = Q0; if ((f & 1u) != 0u) { P1 = snap[i * 8]; } if ((f & 2u) != 0u) { Q1 = snap[i * 8 + 1]; }
    let m = ri(Q1.x); if (m > 0) { let m0 = MT(m, 0); let k2v = u.vreal / u.vmax; let KJ = 0.5e-3 * k2v * k2v * 1e6; let dK = KJ * max(m0.y, 0.05) * (dot(P1.zw, P1.zw) - dot(P0.zw, P0.zw)); let dH = (Q1.y - Q0.y) * aHC(m, m0.y);
      if (dK < 0.0) { edA(32u, -dK); } else { edA(33u, dK); } if (dH > 0.0) { edA(34u, dH); } else { edA(35u, -dH); } }
  }
  for (var k = 0; k < 8; k++) { if (((f >> u32(k)) & 1u) != 0u) { cur[i * 8 + k] = snap[i * 8 + k]; } }
  aflag[i] = 0u;
}
