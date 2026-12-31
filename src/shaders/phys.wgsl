// 물리 한 단계: 힘, 본드, 열, 전기, 반응, 도구. 입자 하나당 스레드 하나. (웹판 FS_PHYS를 옮긴 것)
struct PU {
  grav: f32, vmax: f32, sub: f32, seed: f32,
  freeze: f32, edge: i32, step: i32, tool: i32,
  trect: vec4<f32>,
  trectOn: i32, tr: f32, tp: vec2<f32>,
  tf: f32, tset: f32, tcol: f32, tmat: i32,
  launch: i32, lgroup: f32, lnew: f32, fs: i32,
  lrect: vec4<f32>,
  lvel: vec2<f32>, grabT: vec2<f32>,
  grabIdx: i32, grabGroup: f32, nrel: i32, relTo: f32,
  rel: array<vec4<f32>, 4>,
  kc: f32, kb: f32, cd: f32, cb: f32,
  heatK: f32, dmgK: f32, blastK: f32, impD: f32,
  f0: f32, fdmg: f32, restV: f32, cdb: f32,
  magK: f32, radHeat: f32, radDmg: f32, fisK: f32,
  actK: f32, count: u32, dt: f32, vcap: f32,   // vcap: 속도 상한(세부단계 자동 분할에 맞춰 엔진이 정함, 0이면 vmax). dt: 슬로모션 시간 간격(0 또는 1 = 보통). 속도 단위는 dt=1 세부단계당 칸
  nosleep: f32, pad1: f32, pad2: f32, pad3: f32,
};
// 붓 모양 안인지 (tools.rs brush_in과 같은 식: 미리보기·칠하기·셰이더 도구가 같은 칸)
fn brushIn(s: i32, dx: i32, dy: i32, rx: i32, ry: i32) -> bool {
  if (abs(dx) > rx || abs(dy) > ry) { return false; }
  if (s == 1) { return true; }
  if (s == 2) { return ry == 0 || (dy >= -ry && abs(dx) * 2 * ry <= (dy + ry + 1) * rx); }
  if (s == 3) { return rx == 0 || ry == 0 || abs(dx) * ry + abs(dy) * rx <= rx * ry; }
  if (s == 4) { return abs(dy) <= ry / 6; }
  if (s == 5) { return abs(dx) <= rx / 6; }
  let ex = f32(rx) * f32(rx) + 0.8 * f32(rx); let ey = f32(ry) * f32(ry) + 0.8 * f32(ry);
  return f32(dx * dx) * ey + f32(dy * dy) * ex <= ex * ey;
}
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> cur: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> nxt: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> grid: array<u32>;
@group(0) @binding(4) var tGS0: texture_2d<f32>;
@group(0) @binding(5) var tGS1: texture_2d<f32>;
@group(0) @binding(6) var tNuc: texture_2d<f32>;
@group(0) @binding(7) var tAir: texture_2d<f32>;
@group(0) @binding(8) var tBlast: texture_2d<f32>;
@group(0) @binding(9) var sLin: sampler;
@group(0) @binding(10) var<uniform> u: PU;
@group(0) @binding(11) var<storage, read_write> imp: array<f32>;
// 공기 온도 (airtemp.rs): 칸마다 (공기 온도 °C, 열용량 J/K), 대류로 공기에 준 열 µJ (받으면 음수)
@group(0) @binding(12) var<storage, read_write> airAcc: array<atomic<i32>>;
@group(0) @binding(13) var<storage, read> airTC: array<vec2<f32>>;
// 잠자기(sleep.wgsl): [SLP_Q0+i] 입자 i가 연속으로 조용했던 단계 수를 여기서 센다. lst = 이번 단계에 계산할(깨어 있는) 입자 번호
@group(0) @binding(14) var<storage, read_write> slp: array<u32>;
@group(0) @binding(15) var<storage, read_write> lst: array<atomic<u32>>;
// 공기 습기 (airvap.wgsl): vpool = 공기 칸 수증기 µg(정수, 넣기만), hum = (수증기 g, 이슬점 °C). 칸 번호는 airTC와 같다
@group(0) @binding(16) var<storage, read_write> vpool: array<atomic<i32>>;
@group(0) @binding(17) var<storage, read> hum: array<vec2<f32>>;
// 덩어리별 합 셋째 장 (gsum.wgsl vs0 v2): x = Σ m·v.y. 닻 하중에 쓴다
@group(0) @binding(18) var tGS2: texture_2d<f32>;
// 관통 운동량 장부 (armor.wgsl): 이웃 j가 F_XFER이면 xfer[j] = (낼 입자 번호+1, j가 얻은 운동량 xy, _)
@group(0) @binding(19) var<storage, read_write> xfer: array<vec4<f32>>;
@group(0) @binding(21) var tGS5: texture_2d<f32>;   // 덩어리별 실제 충격량 합(xy), 지난 단계 짓눌림·장부 접촉 입자 수(w)
@group(0) @binding(20) var tGS6: texture_2d<f32>;
// 화약 연소 가스 압력 (propgas.wgsl): 칸마다 [주인, 막힘 입자 수, 힘 x, 힘 y], 입자마다 [힘 x, 힘 y, 부피, 0], 끝에 [켜짐, 가스 수]
@group(0) @binding(22) var<storage, read> pix: array<u32>;
@group(0) @binding(23) var<storage, read_write> pg: array<atomic<i32>>;   // 덩어리별 벽 접촉 dp 합(xy), 회전 몫(z), 지난 단계 벽 접촉 입자 수(w)
// 홀로 나기 후보 목록 ([0] 수, [1..3] solo.wgsl 간접 디스패치 크기, [4] 이번 묶음에 후보가 있던 세부 단계 수(엔진이 읽어 solo 패스를 켬), [5..] 입자 번호 | 0x80000000 = 막히면 속도 상한). 수는 sclr이 세부 단계마다 지운다
@group(0) @binding(24) var<storage, read_write> sol: array<atomic<u32>>;

fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
// 폭약 자료 (src/explosives.rs가 재질 표 끝에 붙인다): 0 = (생성 기체 °C, 가스 압력, 폭발열, 폭연 지연 초), 1 = (파편 m/s, TNT 당량, CJ GPa, 폭속)
fn EX(m: i32, k: i32) -> vec4<f32> { return matT[NM * MTW + m * 2 + k]; }
// 폭굉 생성 가스 (src/explosives.rs EXG): (입자 하나가 내는 가스 mol, 열용량 J/K, 폭발열 J, 0). x가 0이면 예전 폭풍 마당 방식
fn EXG(m: i32) -> vec4<f32> { return matT[NM * MTW + NM * 2 + m]; }
// 고폭약에서 온 화약 가스(aux = 1000 + 폭약 재질): 질량·열용량은 그 폭약 것
// BRIS_N·BRIS_K는 common.wgsl (shock.wgsl도 씀)
// 고폭약 생성 가스의 빠르기(어림, 폭발열에서 √(2Q)·1.5 안팎)와 그때 한 세부 단계에 가도 되는 칸 수
const HE_VREQ: f32 = 6000.0;   // HE_CELLS는 engine.rs가 넣는다
fn pgSrc(aux: f32) -> i32 { let o = ri(aux) - 1000; if (o > 0 && o < NM) { return o; } return 0; }
fn ld(i: i32, k: i32) -> vec4<f32> { return cur[i * 8 + k]; }
fn gTex(g: f32) -> vec2<i32> { let gi = gIdx(g); return vec2<i32>(gi % GSW, gi / GSW); }
// 판 입자(F_LSM)는 덩어리에 있어도 판 전체가 강체로 받지 않는다: 맞닿은 충돌은 둘레 몇 칸(LSM_MLOC배 질량)이 먼저 받고 lsm.wgsl이 퍼뜨린다
const LSM_MLOC: f32 = PLATE_MLOC;
fn effMf(g: f32, m: f32, x: vec2<f32>, n: vec2<f32>, f: i32) -> f32 { if ((f & F_LSM) != 0) { return m * LSM_MLOC; } return effM(g, m, x, n); }
fn effM(g: f32, m: f32, x: vec2<f32>, n: vec2<f32>) -> f32 {
  if (g < 0.5) { return m; }
  let t = gTex(g); let a = textureLoad(tGS0, t, 0); if (a.x <= m * 1.5) { return m; }
  let b = textureLoad(tGS1, t, 0); let rb = b.xy / a.x; let I = max(a.w - a.x * dot(rb, rb), 1e-3);
  let p = x - (rb + a.yz / a.x); let pn = p.x * n.y - p.y * n.x; return 1.0 / (1.0 / a.x + pn * pn / I);
}
// 탄성 한계 충돌 속도(칸/세부단계): v_el ≈ σ/(ρ·c). 강도를 재질 표 내구(hp)로, 1.2·√(내구/밀도) m/s로 잡는다
// (돌 약 5.9, 콘크리트 7.3, 얼음 4.9, 유리 1.9 m/s: 1 m 높이에서 떨어진 유리는 깨지고 돌은 튕긴다). 안 부서지는 것은 0
fn velEl(m: i32) -> f32 { let t = MT(m, 0); if (t.z > 1e5 || t.y <= 0.0) { return 0.0; } return ms2c(1.2 * sqrt(max(t.z, 0.0) / t.y)); }
fn bodyM(g: f32, m: f32) -> f32 { if (g < 0.5) { return m; } let M = textureLoad(tGS0, gTex(g), 0).x; return max(m, M); }
// 덩어리 g의 지난 단계 접촉 입자 수 (덩어리·탄과 맞닿은 입자, 벽·고정 입자와의 접촉은 따로 tGS6.w)
fn nCg(g: f32) -> f32 { return max(textureLoad(tGS2, gTex(g), 0).w, 1.0); }
// 짓눌림 판정에 쓰는 맞닿은 입자 수: 덩어리끼리·짓눌림(실제 충격량)·벽(고정) 접촉을 다 센다. 덩어리끼리만 세면 고정된 머리를 치는 공은 nC=1로 보여
// 맞닿은 쌍마다 몸 전체를 세우는 충격량을 견딤 상한과 비교해 모두 짓눌렸고, 그 상한을 다 더한 게 공을 세우는 충격량을 넘어 공이 거꾸로 튀었다
fn nCt(g: f32) -> f32 { let t = gTex(g); return max(textureLoad(tGS2, t, 0).w + textureLoad(tGS5, t, 0).w + textureLoad(tGS6, t, 0).w, 1.0); }
fn XNP() -> i32 { return i32(arrayLength(&xfer) / 9u); }   // 입자 수 NP (xfer = 9×NP, [6NP,7NP) 입구 분출 열 장부, [7NP,9NP) phys 둘째 장부 칸(MW_ROUTE, 단계 홀짝))
fn h1(a: f32) -> f32 { return fract(sin(a * 12.9898 + u.seed * 78.233) * 43758.5453); }
fn hq(i: i32, salt: i32) -> f32 { return f32(pcg(pcg(u32(i) * 3u + u32(salt)) ^ (u32(u.step) * 2654435761u) ^ u32(u.seed * 1000.0))) / 4294967296.0; }
fn oct(d: vec2<f32>) -> i32 { let k = i32(floor(atan2(d.y, d.x) / 0.78539816 + 0.5)); return (k + 8) % 8; }
// 기체 분자량 (g/mol). 공기는 29. 뜨고 가라앉는 건 이것과 온도로 정한 밀도를 공기와 비교해서 정한다.
fn gasM(m: i32) -> f32 {
  if (m == M_STEAM) { return 18.0; } if (m == M_SMOKE) { return 30.0; } if (m == M_FGAS) { return 16.0; } if (m == M_VAPOR) { return 60.0; }
  if (m == M_EL_H) { return 2.0; } if (m == M_EL_HE) { return 4.0; } if (m == M_EL_N) { return 28.0; } if (m == M_EL_O) { return 32.0; }
  if (m == M_EL_F) { return 38.0; } if (m == M_EL_NE) { return 20.2; } if (m == M_EL_CL) { return 70.9; } if (m == M_EL_AR) { return 39.9; }
  if (m == M_EL_KR) { return 83.8; } if (m == M_EL_XE) { return 131.3; } if (m == M_EL_RN) { return 222.0; }
  return 29.0;
}
// 아르키메데스: a = g (ρ기체 - ρ공기) / (ρ기체 + 0.5 ρ공기)  (0.5 ρ공기는 함께 밀려나는 공기 몫)
fn gasLift(m: i32, T: f32, airT: f32) -> f32 {
  let r = (gasM(m) / 29.0) * (airT + 273.15) / max(T + 273.15, 20.0);
  return (r - 1.0) / (r + 0.5);
}
// 입자 하나의 열용량 (J/K). 입자 하나를 1 cm³로 보고 부피 열용량(J/cm³·K)을 쓴다. 고체·액체는 대개 2~4 (뒬롱-프티).
// 기체 입자는 액체 한 입자가 끓어 된 것이라 같은 질량으로 본다 (증기 1 g × 2.0 J/g·K).
fn heatC0(m: i32, kind: i32, mass: f32) -> f32 {
  if (m == M_WATER) { return 4.18; } if (m == M_BRINE) { return 4.0; } if (m == M_BLOOD) { return 3.8; }
  if (m == M_ICE) { return 1.93; } if (m == M_SNOW) { return 0.6; } if (m == M_STEAM) { return 2.0; }
  if (m == M_STONE) { return 2.4; } if (m == M_STEEL || m == M_METAL) { return 3.9; }
  if (m == M_COPPER) { return 3.45; } if (m == M_LEAD) { return 1.45; } if (m == M_ALUM) { return 2.4; } if (m == M_GLASS) { return 2.1; }
  if (m == M_SAND) { return 1.3; } if (m == M_WOOD) { return 1.0; } if (m == M_OIL) { return 1.7; }
  if (m == M_PGAS) { return EX(M_PGAS, 0).z; }
  if (kind >= 4) { return 1.0; }
  let hb = bioHC(m, mass); if (hb > 0.0) { return hb; }
  return clamp(mass * 0.8, 0.5, 3.8);
}
// 녹은 것은 원래 재질의 열용량 (굳을 때 열이 생기거나 사라지지 않게)
fn heatC(m: i32, kind: i32, mass: f32, aux: f32) -> f32 {
  if (m == M_PGAS) { let o = pgSrc(aux); if (o > 0) { return EXG(o).y; } }
  if (m == M_MOLTEN) { var o = ri(aux); if (o <= 0 || o >= NM) { o = M_STONE; } let mo = MT(o, 0); return heatC0(o, ri(mo.x), mo.y); }
  // VAP_HC: 금속 증기·플라스마도 원래 재질 열용량 (예전 1.0: 강철이 5000°C에서 증기가 되면 열 19.5→5 kJ로 줄어 에너지가 사라졌다. 텅스텐 1700 → 8칸 슬로에서 잃은 운동 에너지의 절반)
  if (VAP_HC && (m == M_VAPOR || m == M_PLASMA)) { let o = ri(aux); if (o > 0 && o < NM && o != M_VAPOR && o != M_PLASMA && ri(MT(o, 0).x) <= 3) { let mo = MT(o, 0); return heatC0(o, ri(mo.x), mo.y); } }
  return heatC0(m, kind, mass);
}
// 잠열 (J, 입자 하나): 물 1 g 기화 2257 J, 얼음 1 cm³(0.917 g) 융해 306 J
const L_VAP: f32 = 2257.0; const L_FUS: f32 = 306.0;
// 끓는 물 종류의 끓는점 (0 = 해당 없음)
fn boilW(m: i32) -> f32 { if (m == M_WATER || m == M_BLOOD) { return 100.0; } if (m == M_BRINE) { return 102.0; } return 0.0; }
// SPH 밀도 커널 (반지름 h)
// 연성 금속 결합의 상대 속도 지우기 몫 (결합 하나당 한 단계에). 결합 8개가 다 걸려도 1을 넘지 않게
const DUCT_KV: f32 = 0.11;
// 장부로 낱개 입자가 한 단계에 받을 수 있는 속도 변화 (칸/단계, 약 3 m/s)
const LED_DVMAX: f32 = 0.1;
// 연성 금속 결합이 버티는 응력 (GPa, 강철 기준. 재질 표 항복 값에 비례)
const DUCT_YGPA: f32 = 1.0;
// 맞은 자리가 버티는 압력: 테이트 식의 표적 저항 Rt (강철 약 4.5 GPa, armor.rs STRENGTH 표와 같은 값). 항복 응력(1 GPa)보다 큰 까닭은 둘레 금속이 옆으로 못 퍼지게 붙잡기 때문(구속)
const DUCT_RGPA: f32 = 4.5;
// 연성 금속 결합이 찢어지는 늘어남 (원래 길이의 배수)
const DUCT_TEAR: f32 = 1.6;
// 연성 금속 결합의 탄성 한계 변형 (이보다 크면 소성)
const DUCT_EPS: f32 = 0.02;
const SPRING_KDT2: f32 = 2.0;
// 고체의 실제 열전도율 k (W/m·K). 모르는 재질은 −1 (예전 빠른 전도 그대로)
fn realK(m: i32) -> f32 {
  if (m == M_STEEL) { return 50.0; } if (m == M_TUNG) { return 170.0; } if (m == M_COPPER) { return 400.0; } if (m == M_ALUM) { return 237.0; }
  if (m == M_LEAD) { return 35.0; } if (m == M_TITAN) { return 22.0; } if (m == M_CERAMIC) { return 30.0; } if (m == M_CONCRETE) { return 1.7; }
  if (m == M_STONE) { return 2.5; } if (m == M_GLASS || m == M_SHARD) { return 1.0; } if (m == M_WOOD) { return 0.15; } if (m == M_ICE) { return 2.2; }
  if (m == M_BONE || m == M_BONEFRAG || m == M_DENTIN || m == M_ENAMEL) { return 0.5; } if (isBio(m) || m == M_GEL) { return 0.5; }
  return -1.0;
}
// 인장 강도 GPa (포·통이 터지는 압력용). 모르는 재질은 침투 저항 R의 1/10
fn burstS(m: i32) -> f32 {
  if (m == M_STEEL) { return 0.45; } if (m == M_TUNG) { return 0.98; } if (m == M_TITAN) { return 0.9; } if (m == M_COPPER) { return 0.22; }
  if (m == M_ALUM) { return 0.3; } if (m == M_LEAD) { return 0.018; } if (m == M_STONE) { return 0.008; } if (m == M_CONCRETE) { return 0.003; }
  if (m == M_WOOD) { return 0.05; } if (m == M_GLASS || m == M_SHARD) { return 0.04; } if (m == M_CERAMIC) { return 0.3; }
  return MT(m, 5).x * 0.1;
}
const PG_HCONV: f32 = 30000.0;   // 화약 가스 → 맞닿은 면 대류 열전달 계수 W/m²·K (포 안 발사 중 1e4~1e5)
const COND_WQ: f32 = 0.085;   // 한 쌍의 열전도 계수 × dt 상한 (이웃 10개가 다 걸려도 한 단계에 온도 차의 85%를 넘지 않게)
const DUCT_QV: f32 = 5.0;   // 이보다 느린(m/s) 결합 상대 속도는 소성 열로 세지 않는다 (끼인 입자 잔떨림)   // 한 입자의 용수철 강성 합 × dt² 상한 (반복 없는 명시적 적분의 안정 한계 4보다 여유 있게)
// 연성 금속 소성 일의 온도 상승 (K / 변형 1): 동적 항복 응력 약 1 GPa × 1 cm³ = 1000 J, 강철 열용량 3.9 J/K → 약 256 K. 찢긴 결합의 마지막 늘어남은 두 입자에 반씩
// 결합 하나는 입자 부피의 약 1/8을 맡는다(이웃 8개): 결합 하나의 소성 변형 열은 그 몫만큼 (예전엔 결합마다 입자 전체 몫을 줘서 열이 잃은 운동 에너지보다 커졌다)
const DUCT_HEAT: f32 = 256.0;
// 얇은 전단 띠가 주변으로 식는 시간 (초): δ²/α, δ = 0.5 mm, 강철 α ≈ 1.2e-5 m²/s
const BAND_TAU: f32 = 0.021;
// 연성 금속인가: 항복이 있고 단단한(soft 0.7 이상) 고체. 근육·피부·젤·플라스틱처럼 무른 재질은 항복이 있어도 금속처럼 휘지 않는다
// YH_WALLN: 덩어리가 고정 벽 입자를 세게 쳤을 때만(드묾) 이웃을 다시 훑어 벽 면 법선(고정 이웃 배치)과 YH_DMG(이웃에 깨진·풀린 고체, 녹은 것, 300°C 넘는 것)를 잰다.
// 예전엔 모든 고정 입자가 세부 단계마다 이웃 고리 안에서 셌다(노트북 phys +0.85 ms). 돌려주는 값 (법선 합 x, y, 손상 1/0)
fn yhWall(i: i32, pos: vec2<f32>) -> vec3<f32> {
  var ws = vec2<f32>(0.0); var bad = 0.0; let c = vec2<i32>(floor(pos));
  for (var dy = -1; dy <= 1; dy++) { for (var dx = -1; dx <= 1; dx++) {
    let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
    let cell = (cc.y * W + cc.x) * GSTR; let cnt = min(grid[cell], GCAP);
    for (var L = 0u; L < cnt; L++) {
      let gf = grid[gE(cell, L)]; if (gf == 0u) { continue; }
      let j = i32(gf) - 1; if (j == i) { continue; }
      let d = ld(j, 0).xy - pos; let r = length(d); if (r >= 1.6 || r <= 1e-4) { continue; }
      let Qj = ld(j, 1); let mj = ri(Qj.x); if (mj == 0) { continue; }
      let n0 = MT(mj, 0); let kj = ri(n0.x); let Rj = ld(j, 2); let flj = ri(Rj.y);
      let pinj0 = (flj & F_PIN) != 0 || n0.z > 1e5 || MT(mj, 7).y > 0.5;
      if (pinj0) { ws -= d / r; }
      if (YH_DMG && ((kj == 1 && ((flj & F_BROKEN) != 0 || (!pinj0 && Rj.x < 0.5))) || mj == M_MOLTEN || Qj.y > 300.0)) { bad = 1.0; }
    } } }
  return vec3<f32>(ws, bad);
}
// 장부 나머지 받을 이웃 찾기(넘길 게 있을 때만): 고체(kind 1)이고 1.5칸 안, 깨지지 않은 덩어리 입자나 고정 안 된 낱개 중
// 나머지 방향으로 나보다 느린 것(sv2 ≤ 0) 가운데 가장 느린 것. 돌려주는 값 (번호, sv2), 없으면 (-1, 1)
fn fwdFind(i: i32, pos: vec2<f32>, v: vec2<f32>, rem: vec2<f32>) -> vec2<f32> {
  // 후보는 예전 이웃 훑기 추적과 똑같이 고른다(같은 순서로 처음 만난 덩어리 입자, 그와 다른 덩어리의 첫 입자, 고정 안 된 첫 낱개): 전부 중에서 고르면 전차 지붕이 무너졌다
  var nb = -1; var nb2 = -1; var nbG = 0.0; var lo = -1; let c = vec2<i32>(floor(pos));
  for (var dy = -1; dy <= 1; dy++) { for (var dx = -1; dx <= 1; dx++) {
    let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
    let cell = (cc.y * W + cc.x) * GSTR; let cnt = min(grid[cell], GCAP);
    for (var L = 0u; L < cnt; L++) {
      let gf = grid[gE(cell, L)]; if (gf == 0u) { continue; }
      let j = i32(gf) - 1; if (j == i) { continue; }
      let Pj = ld(j, 0); if (length(Pj.xy - pos) >= 1.5) { continue; }
      let mj = ri(ld(j, 1).x); if (mj == 0) { continue; }
      let n0 = MT(mj, 0); if (ri(n0.x) != 1 || n0.z >= 1e5) { continue; }
      let Rj = ld(j, 2); let flj = ri(Rj.y);
      if (Rj.x > 0.5 && (flj & F_BROKEN) == 0) { if (nb < 0) { nb = j; nbG = Rj.x; } else if (nb2 < 0 && abs(Rj.x - nbG) > 0.5) { nb2 = j; } }
      if (lo < 0 && Rj.x < 0.5 && (flj & F_PIN) == 0) { lo = j; }
    } } }
  var to = -1; var best = 1.0;
  let s0 = fwdS(nb, v, rem); if (s0 <= 0.0) { to = nb; best = s0; }
  let s1 = fwdS(nb2, v, rem); if (s1 <= 0.0 && s1 < best) { to = nb2; best = s1; }
  let s2 = fwdS(lo, v, rem); if (s2 <= 0.0 && s2 < best) { to = lo; best = s2; }
  return vec2<f32>(f32(to), best);
}
// 장부 나머지 받을 후보: 나머지 방향으로 나보다 느린 정도 (없으면 1 = 못 받음)
fn fwdS(jc: i32, v: vec2<f32>, rem: vec2<f32>) -> f32 { if (jc < 0) { return 1.0; } return dot(ld(jc, 0).zw - v, rem); }
fn ductM(m: i32) -> bool { return MT(m, 1).x > 0.0 && MT(m, 5).w >= 0.69; }
// 연성 금속이 덩어리에서 빠져 소성 흐름을 시작하는 충돌 속도 (m/s)
const DUCT_VHIT: f32 = 50.0;
// 짓눌림(phys 덩어리 충돌): 맞닿은 입자 하나당 덩어리 입자 수가 이보다 많은 무거운 둔기만 (24 kg 강철 공은 약 100, 납탄 96입자는 10~20)
const CRUSH_NPC: f32 = 40.0;
// ---- 닻 (F_PIN): 고정은 입자를 세상에 붙든 닻이다. 닻 입자는 제자리에 있고(속도 0), 받아낸 힘이 닻 강도를 넘으면 그 닻만 뽑힌다.
// 닻 강도 = 재질 강도 R (GPa, armor.rs 표적 저항. 강철 4.5, 돌 0.6, 나무 0.12. GPU 재질표 5행 x) × 단면 1칸².
// 한 세부단계에 닻이 받아낼 수 있는 충격량 = 강도 × 단면 × 세부단계 시간 (힘 한계). 맞닿은 입자가 직접 주는 충격은 응력파가 한 칸을 지나는 시간(약 2 µs)이
// 세부단계보다 짧아 그 단계의 힘으로 본다 (연성 금속 접촉의 항복 상한 dpY와 같은 식).
// 덩어리를 거쳐 오는 하중(매단 물체의 무게, 몸통을 친 충격)은 구조가 휘며 전해지는 시간이 걸리니 ANC_TAU 동안의 평균 힘으로 본다:
// 슬로모션에서 돌멩이 하나가 매단 간판을 칠 때 한 세부단계 충격으로 핀이 뽑히지 않게 (보통 속도와 같은 결과)
const ANC_TAU: f32 = 1.0 / 2880.0;
const ANC_C: f32 = 4000.0;   // 하중이 덩어리를 건너는 속도 (m/s, 고체 소리 속도쯤)
// 덩어리·폭풍 하중은 닻을 뽑거나 끊는 힘(전단)이라 전단 강도로 받는다: 전단 강도 ≈ 항복의 절반, 테이트 R ≈ 동적 항복의 약 4배 → R/8
// (강철 약 0.56 GPa, 나무 15 MPa, 돌 75 MPa). 맞은 자리에 직접 오는 충격은 둘레에 갇혀 버티니 R 그대로
const ANC_SHEAR: f32 = 0.125;
fn ancCap(m: i32) -> f32 {
  return MT(m, 5).x * 1e9 * CELL_M * CELL_M * (u.dt / (60.0 * u.sub)) / 1e-3 / (CELL_M * 60.0 * u.sub);   // g·칸/세부단계
}
const GRAZE_D: f32 = 0.15; const GRAZE_K: f32 = 0.5;   // 덩어리가 고정 입자 벽을 스치는 접촉 (턱 충격량 대신 용수철 + 마찰)
const LIQ_KC: f32 = 0.05;   // 액체끼리 겹침 반발: 압력(SPH)이 주로 밀고 이건 겹침 막기만. 0.15면 같은 크기 알갱이가 격자로 굳어 댐 수면이 5칸 비탈로 남았다 (0.05: 2칸 안)
const H_LIQ: f32 = 1.6; const RHO_LIQ: f32 = 0.62; const K_LIQ: f32 = 0.0035;
const H_GAS: f32 = 3.0; const RHO_GAS: f32 = 0.3; const K_GAS: f32 = 0.0012;
// 녹거나 끓은 재질도 원래 원소의 핵 성질(중성자·감마 원천과 흡수, 핵분열성)을 그대로 지닌다
fn nucMat(m: i32, aux: f32) -> i32 { if ((m == M_MOLTEN || m == M_VAPOR) && aux > 0.5 && aux < 999.0) { return ri(aux); } return m; }
fn smp(t: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> { return textureSampleLevel(t, sLin, uv, 0.0); }

fn edSt(k: u32, dk: f32, m: f32) { if (EDIAG && dk < 0.0) { let cS = CELL_M * 60.0 * u.sub; edAdd(k, -0.5 * m * 1e-3 * cS * cS * dk); } }
fn edAdd(k: u32, J: f32) { if (EDIAG && J > 0.0) { atomicAdd(&lst[LST_ED + k], u32(min(J * 100.0 + 0.5, 4.0e9))); } }
fn writeAll(i: i32, P: vec4<f32>, Q: vec4<f32>, R: vec4<f32>, B0: vec4<f32>, B1: vec4<f32>, L0: vec4<f32>, L1: vec4<f32>, S: vec4<f32>) {
  let o = i * 8; nxt[o] = P; nxt[o + 1] = Q; nxt[o + 2] = R; nxt[o + 3] = B0; nxt[o + 4] = B1; nxt[o + 5] = L0; nxt[o + 6] = L1; nxt[o + 7] = S;
}

// 폭약 충격 감도: 이 속도(m/s) 넘게 부딪혀야 충격으로 터진다 (실제 탄·파편 충격 기폭 시험 범위). 느린 충돌로는 깨져도 안 터진다.
// 니트로글리세린은 아주 예민하고, TNT·성형 작약·수류탄 충전물은 소총탄에도 잘 안 터진다. 불·열·전기·뇌관(F_DET 이웃)은 따로 그대로 터뜨린다
fn shockV(m: i32) -> f32 {
  if (m == M_NITRO) { return 3.0; } if (m == M_GUNPOW) { return 60.0; } if (m == M_HEX) { return 700.0; }
  if (m == M_SPOW) { return 150.0; }   // 무연화약(니트로셀룰로스)은 흑색 화약보다 충격에 둔하다
  if (m == M_PRIMER) { return 8.0; }
  // 군용 폭약 충격 감도(맞는 속도 m/s): 낙추 감도 PETN 3 J < RDX·HMX 7 J < 콤포지션 B < TNT 15 J. C-4·셈텍스는 결합제 덕에 총알에도 잘 안 터진다
  if (m == M_PETN) { return 350.0; } if (m == M_DETCORD) { return 500.0; } if (m == M_HMX) { return 700.0; } if (m == M_COMPB) { return 850.0; }
  if (m == M_C4) { return 1300.0; } if (m == M_SEMTEX) { return 1200.0; }   // 뇌관(뇌홍): 공이로 때리는 정도에 터진다
  if (m == M_ERA) { return 1200.0; } if (m == M_FGAS) { return 1e9; }
  return 1000.0;
}
fn metalLike2(m: i32, ax: f32) -> bool { if (m == M_MOLTEN) { let o = ri(ax); return o > 0 && o < NM && ductM(o); } return ductM(m); }
fn metalLike(m: i32, ax: f32) -> bool { if (m == M_MOLTEN) { let o = ri(ax); return o > 0 && o < NM && ductM(o) && MT(o, 1).x < ERODE_Y; } return ductM(m) && MT(m, 1).x < ERODE_Y; }   // 무른 금속(납·구리)과 그 녹은 것
fn sameGrp(a: f32, b: f32) -> bool { return a > 0.5 && abs(a - b) < 0.5; }
// m/s → 칸/(dt=1 세부단계): 칸 CELL_M, 세부단계 1/(60·sub) 초
fn ms2c(ms: f32) -> f32 { return ms / (CELL_M * 60.0 * u.sub); }

// 입자 질량: 녹은 물질은 원래 재질 질량(액체는 고체보다 약 8% 가볍다). 녹을 때 운동량이 사라지지 않게
fn pmass(m: i32, aux: f32) -> f32 {
  if (m == M_MOLTEN && aux > 0.5 && aux < 999.0) { return MT(ri(aux), 0).y * 0.92; }
  if (m == M_PGAS) { let o = pgSrc(aux); if (o > 0) { return MT(o, 0).y; } }
  return MT(m, 0).y;
}

@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  // 화약·화약 가스가 있는 장면만 (엔진이 읽어 온 상태로 정함, pad3 4 = 없음): 없으면 화약 가스 갈래를 통째로 건너뛴다
  let pgScene = (u32(u.pad3) & 4u) == 0u;
  var li = 1u + gid.x;
  if (AWAKE_SORT) {
    let nh = atomicLoad(&lst[LST_H]); let hp = (nh + 63u) & ~63u;   // 어려운 것과 쉬운 것이 한 워크그룹에 안 섞이게
    if (gid.x >= nh) { if (gid.x < hp || gid.x - hp >= atomicLoad(&lst[LST_H + 1u])) { return; } li = 262144u - (gid.x - hp); }
  } else if (gid.x >= atomicLoad(&lst[0])) { return; }
  let i = i32(atomicLoad(&lst[li])); let fi = f32(i);
  // 세부 단계 시간 간격: 빠른 입자 때문에 단계를 쪼개면 1보다 작다. 확률로 일어나는 일(붕괴, 핵분열, 방사화, 화학 반응)도 여기에 비례해야
  // 단계를 쪼갤수록 더 자주 일어나지 않는다 (핵분열 파편이 빨라 단계가 쪼개지면 분열이 늘어 폭주하던 문제)
  let dt = select(1.0, u.dt, u.dt > 0.0 && u.dt < 1.0);
  let P = ld(i, 0); var Q = ld(i, 1); let R = ld(i, 2);
  var mat = ri(Q.x);
  let Z = vec4<f32>(0.0);
  if (mat == 0) { writeAll(i, P, Z, R, Z, Z, Z, Z, Z); return; }
  if (mat == M_PHOTON) { imp[i] = 0.0; writeAll(i, P, Q, R, Z, Z, Z, Z, ld(i, 7)); return; } // 빛 입자는 불·빛 계산(fx.wgsl)이 움직인다
  let S = ld(i, 7); var resetS = false;
  let B0 = ld(i, 3); let B1 = ld(i, 4); let L0 = ld(i, 5); let L1 = ld(i, 6);
  let m0 = MT(mat, 0); let m1 = MT(mat, 1); let m2 = MT(mat, 2); let m3 = MT(mat, 3); let m4 = MT(mat, 4); let m5 = MT(mat, 5);
  let m7 = MT(mat, 7); let m8 = MT(mat, 8); let m9 = MT(nucMat(mat, Q.w), 9); let m10 = MT(mat, 10); let m11 = MT(mat, 11);
  let bio = isBio(mat); var oxNear = false; var wreact = false; var wetNear = false;
  let kind = ri(m0.x);
  let sleepable = sleepableMat(mat, kind, m9, MT(mat, 10).y);
  let mass = pmass(mat, Q.w); let HD = m0.z; let strain = m0.w;
  let fl0 = ri(R.y);
  // 새 입자(F_FRESH)·용접(F_WELD)은 첫 단계에 옆 입자와 결합을 맺는다. 일시정지 중(도구만 먹는 멈춘 단계)에는 결합을 찾지 않으니 표시를 지우지 않고
  // 재생할 때까지 둔다 (멈춘 채 그리고 도구를 쓰면 결합 없이 표시만 지워져, 핀을 뽑으면 낱알로 흩어졌다)
  let keepNew = select(0, F_FRESH | F_WELD, u.freeze > 0.5);
  var fl = fl0 & ~F_SOLO & ~((F_FRESH | F_DET | F_FUSE | F_WELD | F_VAPOR | F_XFER | F_XFER2 | F_DETGO | F_HARDC | F_DPX | F_ANCF | select(0, F_FISS, u.fs == 1)) & ~keepNew);
  var pinned = (fl & F_PIN) != 0; let broken = (fl & F_BROKEN) != 0;
  let fixedMat = m7.y > 0.5; let infinite = HD > 1e5;
  var pos = P.xy; var vel = P.zw;
  var T = Q.y; var hp = Q.z; var aux = Q.w; var grp = R.x; var elec = R.z; var deco = R.w;
  var baseMat = mat; if (mat == M_MOLTEN && aux > 0.5 && aux < 999.0) { baseMat = ri(aux); }
  let wrE = MT(baseMat, 10).y;
  if ((fl0 & F_DET) != 0 && mat != M_PGAS) { aux = select(select(0.0, (20.0 + h1(fi) * 40.0) * u.sub, mat == M_SMOKE), (3.0 + h1(fi) * 5.0) * u.sub, mat == M_FIRE); }
  let solid = kind == 1 && !broken;
  let frozen = u.freeze > 0.5;
  var acc = vec2<f32>(0.0, u.grav * m4.y); var accC = vec2<f32>(0.0); var edAB = vec2<f32>(0.0); var edAF = vec2<f32>(0.0); var edAL = vec2<f32>(0.0); var dvMax = 0.0; var xferOut = vec2<f32>(0.0); var xferTo = -1; var xTag = 0.0; var mwOut = vec2<f32>(0.0); var mwTo = -1;
  var accS = vec2<f32>(0.0); var accSC = vec2<f32>(0.0); var kSum = 0.0;   // 용수철 힘(결합·접촉)과 그 강성 합: 한 입자에 용수철이 많이 걸리면 단계가 클 때 터진다 (아래 이동)   // 접촉 법선 힘만 따로, 접촉 하나가 줄 수 있는 가장 큰 속도 변화
  if (kind == 4 && mat != M_PGAS) { acc.y = u.grav * gasLift(mat, Q.y, AMB); }
  // 액체·기체 압력: 지난 단계 밀도(L1.x)로 정한다
  let rhoPrev = L1.x;
  // 시험 LIQ_FLOW(pad3 256): 같은 크기 물 입자가 고른 격자로 쌓여 버티는 힘(항복)을 없앤다. 음압·응집 당김을 끄고, 겹침 반발(0.05→0.006)·물 마찰(0)·점성(0.25→0.05)을
  // 줄이고 SPH 압력을 1.5배로 해 압력이 밀게 한다. 예전엔 U자관 칸막이 아래 12칸 틈으로 물이 덜 흘러 양쪽 수면이 6칸 차이로 굳었다(지금 0.5칸 안)
  let LQF = (u32(u.pad3) & 256u) != 0u; let LQN = select(-0.08, 0.0, LQF); let KLQ = select(K_LIQ, K_LIQ * 1.5, LQF);
  let Pi_l = KLQ * max(rhoPrev - RHO_LIQ, LQN);
  var rhoNew = 0.0; var nNb = 0.0;
  var dT = 0.0; var dmg = 0.0; var cdmg = 0.0; var impE = 0.0; var vImp = 0.0;
  // 전도: 에너지 보존 (열용량 C로 나눈다. 무거운 벽도 열용량대로 데워진다). 온도가 고정된 것(불꽃, 가열기)과의 접촉은 예전처럼 온도 차만 본다
  let resI = kind == 5 || m5.y > -9000.0;
  let Ci = heatC(mat, kind, mass, Q.w);
  let edK0 = dot(P.zw, P.zw); let edT0 = Q.y; var edKs = edK0;   // EDIAG: 이 패스 앞 운동·열
  var condT = 0.0; var condK = 0.0;
  var pgNb = 0.0; var pgInit = false; var briS = false;
  var elecHit = false; var sparkNear = false; var flameNear = false; var die = false; var detonate = false;
  var newMat = -1;
  var sameOff = vec2<f32>(0.0); var tgtOff = vec2<f32>(0.0); var bodyOff = vec2<f32>(0.0);
  var accDN = vec2<f32>(0.0);   // PHYS_SPLIT: 결합 힘
  var nB0 = vec4<f32>(0.0); var nB1 = vec4<f32>(0.0); var nL0 = vec4<f32>(0.0); var nL1 = vec4<f32>(0.0);
  let soft = m5.w;
  // 연성 금속이 크게 눌리거나 늘어나 항복한 자리: 고정과 덩어리에서 풀려 결합으로만 이어진 소성 영역이 된다 (아래 이동 직전에 적용)
  var dTe = 0.0;   // 한 번에 생기는 열(단계 길이 dt와 상관없이 그 단계에 실제로 잃은 운동 에너지만큼)
  var dTpl = 0.0;
  var plW = 0.0; var plD = vec2<f32>(0.0);   // PLAS_SUM: 항복한 결합 소성 흐름의 Σ½d·rv(고정 상대면 d·rv)와 Σd
  var ancJ = vec2<f32>(0.0); var ancA = vec2<f32>(0.0); var ancB = vec2<f32>(0.0);   // 이번 단계에 닻이 대신 받아낸 충격량 (고정된 입자만, g·칸/세부단계)   // 이번 단계 연성 금속 소성 일 열 (얇은 전단 띠 표시용, 아래)
  // ---- 이미 있는 본드
  if (solid && !frozen) {
    for (var k = 0; k < 8; k++) {
      let jf = select(B1[k - 4 + select(0, 4, k < 4) * 0], B0[k % 4], k < 4);
      let jf2 = select(B1[k % 4], B0[k % 4], k < 4);
      if (jf2 < 0.5) { continue; }
      var rest = select(L1[k % 4], L0[k % 4], k < 4);
      let j = ri(jf2) - 1;
      let Qj = ld(j, 1); let mj = ri(Qj.x); if (mj == 0) { continue; }
      let Rj = ld(j, 2); let n0 = MT(mj, 0);
      if (ri(n0.x) != 1 || (ri(Rj.y) & F_BROKEN) != 0) {
        if (m7.w > 0.0 && h1(fi + f32(k) * 3.7) < m7.w * 0.6) { dmg += HD * 0.7; cdmg += 0.01; }
        continue;
      }
      // GLASS_SPLIT: 서로 다른 덩어리(강체)에 속한 같은 재질 두 입자(연성 금속 빼고) 사이 결합은 잇지 않는다. 다른 재질끼리(피부-뼈 등)는 그대로 (유리 금으로 나뉜 조각, 시험 GLASS_CRACK=1일 때만).
      // 붙이기(W)로 묶은 물체는 한 덩어리라 해당 없고, 연성 금속 조각 덩어리(판 휨·관절)는 결합으로 이어진 채 둔다
      if (GLASS_SPLIT && grp > 0.5 && Rj.x > 0.5 && abs(Rj.x - grp) > 0.5 && mj == mat && !ductM(mat)) { continue; }
      let ko = (k + 4) % 8;
      let back = select(ld(j, 4)[ko % 4], ld(j, 3)[ko % 4], ko < 4);
      if (abs(back - (fi + 1.0)) > 0.5) { continue; }
      let Pj = ld(j, 0);
      let d = Pj.xy - pos; let r = max(length(d), 1e-4); let n = d / r; var s = (r - rest) / rest;
      let lim = min(strain, n0.w);
      // 소성 관절(joint.wgsl)이 맡는 이음매: 서로 다른 조각 덩어리 사이 연성 금속 결합 (관절이 켜졌을 때만 한 단계 늘어남으로 끊지 않는다)
      let seamJ = ductM(mat) && ductM(mj) && u.pad1 < 0.5 && (u32(u.pad2) & 128u) != 0u && grp > 0.5 && Rj.x > 0.5 && abs(Rj.x - grp) > 0.5;
      let dP0 = ductM(mat) && ductM(mj) && u.pad1 < 0.5 && ((u32(u.pad2) & 64u) != 0u || seamJ);   // bondfix·관절이 켜졌을 때만
      // 끊어질 때의 열: 부서지기 쉬운 재질만 (연성 금속끼리는 늘어나며 이미 소성 흐름 열로 받았다. 끊길 때마다 정해진 열을 또 더하면
      // 박힌 탄 둘레 결합이 한꺼번에 끊기는 프레임에 잃은 운동 에너지보다 많은 열이 생겼다)
      // 실제 단위: 끊어지는 결합에 쌓였던 탄성 에너지 ½·σ·ε·V (σ = 약한 쪽 강도 R, V = 한 칸 부피)를 둘이 반씩 받는다.
      // (예전 30·한계 ℃는 단위가 없어 뇌처럼 무른 조직이 짓눌려 결합이 끊길 때마다 수십 J씩 생겼다)
      if (!dP0 && (s > lim || s < -lim * 2.5)) { if (!(ductM(mat) && ductM(mj)) && (u32(u.pad2) & 512u) == 0u) { dTe += 0.25 * min(MT(mat, 5).x, MT(mj, 5).x) * 1e9 * CELL_M * CELL_M * CELL_M * lim / max(Ci, 0.1); if (EDIAG && ED_SHP) { edAdd(81u, 0.25 * min(MT(mat, 5).x, MT(mj, 5).x) * 1e9 * CELL_M * CELL_M * CELL_M * lim); } } continue; }
      // 연성 금속: 늘어나며 길이가 바뀐(소성) 결합도 원래 길이(1칸 또는 대각선 1.41칸)의 DUCT_TEAR배를 넘으면 찢어진다 (끝없이 실처럼 늘어나지 않게)
      if (ductM(mat) && u.pad1 < 0.5 && r > DUCT_TEAR * select(1.0, 1.4142, rest > 1.2 * DUCT_TEAR || abs(round(d.x)) + abs(round(d.y)) > 1.5)) {
        // 찢어지기 직전 목(네킹)에 몰린 소성 일: 항복 응력 × 마지막 늘어남(약 0.6)이 찢긴 가장자리 입자를 데운다 (찢긴 가장자리가 달궈져 빛나는 까닭)
        // 열은 늘어나는 동안의 소성 흐름 열로 이미 받았다: 여기서는 찢긴 가장자리 빛남(얇은 띠 표시)에만 더한다
        if (ductM(mj) && (u32(u.pad2) & 1024u) == 0u) { let q = DUCT_HEAT / 8.0 * 0.6 * min(m1.x, MT(mj, 1).x) / 0.27; dTpl += q; }
        continue;
      }
      // 판 입자끼리의 결합도 힘을 주지 않는다: 모양과 소성은 lsm.wgsl이 맡는다 (결합 길이가 따로 흘러 서로 다른 모양으로 당기면
      // 둘이 끝없이 싸우며 운동 에너지를 만들어 열이 잃은 운동 에너지의 몇 배가 됐다). 찢어짐(위 DUCT_TEAR)은 그대로 본다
      // LSM_SEAM: 휘는 판과 그 옆 강체(판이 떨어져 나온 원래 몸) 사이 결합도 마찬가지: 둘 사이 힘은 판 계산의 닻이 이미 푼다. 결합 용수철까지 당기면
      // 닻 하중이 옆 강체 입자를 밀고 → 늘어난 결합이 판을 당기고 → 닻 하중이 더 커지는 되먹임으로, 맞은 데서 먼 천장판이 1000 m/s로 튀었다
      let lsI = (fl & F_LSM) != 0; let lsJ = (ri(Rj.y) & F_LSM) != 0;
      if ((lsI && lsJ) || (LSM_SEAM && PLATE_MPM && lsI != lsJ && grp > 0.5 && Rj.x > 0.5 && ductM(mat) && ductM(mj))) { if (k < 4) { nB0[k] = jf2; nL0[k] = rest; } else { nB1[k - 4] = jf2; nL1[k - 4] = rest; } continue; }
      // 관절 이음매는 결합 힘을 여기서 주지 않는다 (관절이 덩어리 사이 충격량으로 푼다). 결합은 그대로 둔다
      if (seamJ) { if (k < 4) { nB0[k] = jf2; nL0[k] = rest; } else { nB1[k - 4] = jf2; nL1[k - 4] = rest; } continue; }
      let dPair = ductM(mat) && ductM(mj) && u.pad1 < 0.5;
      // 금속의 탄성 변형은 아주 작다(강철 항복 변형 약 0.1%). 연성 금속끼리의 결합은 DUCT_EPS 넘게 눌리거나 늘면 그 자리에서 길이가 바뀐다 (눌렸다가 용수철처럼 되돌아오지 않게)
      // 서로 다른 조각 덩어리 사이 연성 금속 이음매는 bondfix.wgsl이 항복 힘 한계로 맡는다: 여기서 2% 늘면 바로 길이를 바꾸면 힘 없이 꺾이는 사슬이 됐다
      let seamBF = dPair && (u32(u.pad2) & 64u) != 0u && ((grp > 0.5 && Rj.x > 0.5 && abs(Rj.x - grp) > 0.5) || (grp < 0.5 && Rj.x < 0.5));
      let yl = select(select(min(m1.x, MT(mj, 1).x), DUCT_EPS, dPair), 0.0, seamBF);
      // (결합이 크게 밀린 이웃까지 덩어리에서 풀어 주던 것은 뺐다: 풀린 줄이 마개처럼 통째로 밀려 나가 느린 탄이 33 cm 강철을 뚫었다)
      let yd = yl > 0.0 && abs(s) > yl && (u32(u.pad2) & 2048u) == 0u;   // 이 결합이 이번 단계에 항복(소성 흐름)했나
      // 소성 흐름 열 (실제 단위): 항복 응력(약한 쪽 강도 R) × 한 칸 부피 × 이번에 바뀐 길이 비율. 예전 150·Δ ℃는 뇌에서 실제의 약 500배였다
      if (yd) { let ds = (s - sign(s) * yl) * 0.5; rest += ds * rest; let qy = select(min(MT(mat, 5).x, MT(mj, 5).x) * 1e9 * CELL_M * CELL_M * CELL_M * abs(ds) * rest / max(Ci, 0.1), 0.0, dPair || (u32(u.pad2) & 16u) != 0u); dTe += qy; if (EDIAG && ED_SHP) { edAdd(81u, qy * max(Ci, 0.1)); } s = (r - rest) / rest; }
      let red = min(1.3, 2.0 * n0.y / (mass + n0.y));
      let rv = Pj.zw - vel; let vn = dot(rv, n);
      let kb = u.kb * min(soft, MT(mj, 5).w);
      acc += n * (kb * s + u.cb * vn) * red; if (EDIAG) { edAB += n * (kb * s + u.cb * vn) * red; } if (PHYS_SPLIT) { accDN += n * (kb * s + u.cb * vn) * red; }
      accS += n * kb * s * red; kSum += kb * red;
      // 연성 금속 결합의 소성 흐름(점성): 충격으로 밀린 입자가 이웃을 한 단계에 같은 속도 쪽으로 끌고 간다.
      // 실제 강철의 음속(약 5 km/s)을 결합 스프링으로 풀면 단계가 수백 배 필요해서, 대신 서로의 상대 속도를 단계마다 DUCT_KV씩 지운다
      // (양쪽이 같은 환산 질량으로 주고받아 운동량 보존, 무조건 안정). 그래서 판이 탄 모양대로 뚫리지 않고 이어진 판으로 휘고 늘어나다 결합이 찢어진다.
      // 열은 여기서 따로 셈하지 않는다: 늘어난 만큼(위 결합 항복의 소성 변형 열)만 데워진다
      // 결합 하나가 한 단계에 전할 수 있는 힘은 항복 응력 × 단면(1칸²)까지다: 그보다 세게 밀리면 결합은 버티지 못하고 늘어난다 (소성 힌지).
      // 이 상한이 없으면 맞은 자리가 이웃을 거쳐 판 전체(고정된 강체)에 붙들려 탄이 벽에 박힌 듯 멈춘다
      if (yl > 0.0 && u.pad1 < 0.5 && ductM(mat) && ductM(mj)) {
        let kv = DUCT_KV * select(1.0, red, red < 1.0);
        let sY = DUCT_YGPA * 1e9 * min(m1.x, MT(mj, 1).x) / 0.27;                     // Pa (강철 약 1 GPa)
        let dvY = sY * CELL_M * CELL_M * (dt / (60.0 * u.sub)) / (max(mass, 0.05) * 1e-3) / (CELL_M * 60.0 * u.sub); // 칸/세부단계
        var dv = rv * kv; let dl = length(dv); if (dl > dvY) { dv *= dvY / dl; }
        acc += dv / dt; if (EDIAG) { edAB += dv / dt; }
        // 소성 열 = 항복한 결합의 흐름이 실제로 지운 상대 운동 에너지 ½·m·(dv·rv − |dv|²) (상대가 고정이면 내 몫 전부 m·(dv·rv − ½|dv|²)).
        // 결합 길이가 바뀐 양 × 항복 응력으로 세던 열은 단계 dt=1(실시간)에서 잃은 운동 에너지의 몇 배가 되었다 (박히면 열이 갑자기 오름).
        // 고정되었거나 강체에 묶인 입자는 이 속도 변화가 남지 않으므로(덮어씀) 세지 않는다. 끼인 채 떠는 잔떨림(DUCT_QV 아래)도 세지 않는다
        let vsc = CELL_M * 60.0 * u.sub;
        let pinJ = (ri(Rj.y) & F_PIN) != 0;
        if (yd && !pinned && grp < 0.5 && length(rv) * vsc > DUCT_QV && (u32(u.pad2) & 16u) == 0u) {
          // PLAS_SUM (PLAS_SUM_OFF=1이면 예전): 결합마다 ½·(d·rv − |d|²)로 따로 세면 한 입자가 결합 여럿으로 같은 단계에 끌릴 때 Σd가 서로 겹치는 몫(|Σd|² ≠ Σ|d|²)을 빼지 못해,
          // 판에 막혀 짓눌린 탄 앞줄처럼 이웃끼리 엇갈려 떠는 입자에서 실제로 잃은 운동보다 몇 배의 열을 셌다 (실시간 400 강철막대 → 고정 강철 열 1.17). 그래서 Σ½d·rv − ½|Σd|²로 결합 루프 뒤에 한 번
          if (PLAS_SUM) { plW += select(0.5, 1.0, pinJ) * dot(dv, rv); plD += dv; } else {
          let w = select(0.5 * max(dot(dv, rv) - dot(dv, dv), 0.0), max(dot(dv, rv) - 0.5 * dot(dv, dv), 0.0), pinJ);
          let qd = w * max(mass, 0.05) * 1e-3 * vsc * vsc / max(Ci, 0.1);
          dTe += qd; if (EDIAG && metalLike2(mat, aux)) { edAdd(50u, qd * Ci); } dTpl += qd / dt; }
        }
      }
      acc += (rv - vn * n) * 0.06 * red; if (EDIAG) { edAB += (rv - vn * n) * 0.06 * red; }
      // BOND_DHEAT: 결합 감쇠(법선 u.cb, 접선 0.06)와 항복 안 한 결합의 DUCT_KV 점성이 지운 상대 운동 에너지를 열로 (양쪽이 각자 반씩).
      // 덩어리에 묶이거나 고정된 입자는 속도가 덮어써지니 빼다. 예전엔 열 없이 사라져 뭉개진 납이 결합으로 끌리며 잃는 운동 에너지(두개골+뇌에서 약 15 kJ)가 사라졌다
      if (BOND_DHEAT && !pinned && grp < 0.5 && (u32(u.pad2) & 16u) == 0u) {
        var dvd = (n * u.cb * vn + (rv - vn * n) * 0.06) * red * dt;
        if (yl > 0.0 && u.pad1 < 0.5 && ductM(mat) && ductM(mj) && !yd) { let kv = DUCT_KV * select(1.0, red, red < 1.0); let sY = DUCT_YGPA * 1e9 * min(m1.x, MT(mj, 1).x) / 0.27; let dvY = sY * CELL_M * CELL_M * (dt / (60.0 * u.sub)) / (max(mass, 0.05) * 1e-3) / (CELL_M * 60.0 * u.sub); var dvk = rv * kv; let dlk = length(dvk); if (dlk > dvY) { dvk *= dvY / dlk; } dvd += dvk; }
        let pinJ2 = (ri(Rj.y) & F_PIN) != 0;
        let w = select(0.5 * max(dot(dvd, rv) - dot(dvd, dvd), 0.0), max(dot(dvd, rv) - 0.5 * dot(dvd, dvd), 0.0), pinJ2);
        let vsc2 = CELL_M * 60.0 * u.sub; let qb = w * max(mass, 0.05) * 1e-3 * vsc2 * vsc2; dTe += qb / max(Ci, 0.1); edAdd(45u, qb);
      }
      if (k < 4) { nB0[k] = jf2; nL0[k] = rest; } else { nB1[k - 4] = jf2; nL1[k - 4] = rest; }
      _ = jf;
    }
    if (PLAS_SUM && plW > 0.0) { let vsc = CELL_M * 60.0 * u.sub; let qd = max(plW - 0.5 * dot(plD, plD), 0.0) * max(mass, 0.05) * 1e-3 * vsc * vsc / max(Ci, 0.1);
      dTe += qd; if (EDIAG && metalLike2(mat, aux)) { edAdd(50u, qd * Ci); } if (EDIAG && ED_SHP) { edAdd(81u, qd * max(Ci, 0.1)); } dTpl += qd / dt; }
  } else if (solid) { nB0 = B0; nB1 = B1; nL0 = L0; nL1 = L1; }
  // ---- 칸에서 찾은 이웃
  var cand = array<f32, 8>(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
  var candD = array<f32, 8>(9.0, 9.0, 9.0, 9.0, 9.0, 9.0, 9.0, 9.0);
  let c = vec2<i32>(floor(pos));
  var liqN = 0.0; var liqV = vec2<f32>(0.0);
  // 깨진 입자(F_BROKEN)는 덩어리 번호가 남아 있어도 강체 맞춤(shape)에서 빠진 낱개다: 덩어리 질량으로 셈하면 그 입자가 받은 충격량이
  // 어디에도 가지 않아, 공 속에 낀 깨진 조직이 공에 밀리기만 하고 되밀지 못해 운동량이 생겼다 (박힌 공·탄이 거꾸로 튕겨 나감)
  var Mme = mass; if (solid && !pinned && !fixedMat && grp > 0.5 && (!broken || (u32(u.pad2) & 134217728u) != 0u)) { Mme = bodyM(grp, mass); }
  let inBody = Mme > mass * 1.5; let edM0 = EDIAG && !inBody && metalLike2(mat, aux); let edN = EDIAG && !inBody && !metalLike2(mat, aux) && kind <= 2 && !pinned && !fixedMat; let edM = edM0 || edN; let edB = select(48u, 40u, edM0);
  let psepI = PSEP && !inBody && !pinned && kind <= 3 && metalLike(mat, aux);   // 이웃 고리 밖에서 한 번만
  var cavDbg = vec4<f32>(0.0); var tearDv = vec2<f32>(0.0);
  var dpSum = vec2<f32>(0.0); var dpN = 0.0; var dpCr = vec2<f32>(0.0); var dpCrMax = 0.0; var crV = 0.0; var crBoth = false; var yieldHit = false; var pairEx = false; var gImpBn = vec2<f32>(0.0); var yC = false; var yN = vec2<f32>(0.0); var yRv = vec2<f32>(0.0); var yDl = 0.0; var ledP = vec2<f32>(0.0); var ledH = 0.0; var gImpB = vec2<f32>(0.0); var gB = -1; var gBm = 0.0; var bodyNb = -1; var fwdNb = -1; var fwdNb2 = -1; var fwdG = 0.0; var fwdL = -1; var srcG = 0.0; var srcM = 0.0; var ebH = 0.0; var dpSumW = vec2<f32>(0.0); var dpNW = 0.0; var dpL = vec2<f32>(0.0); var ledA = vec2<f32>(0.0); var accDB = vec2<f32>(0.0); var accDL = vec2<f32>(0.0); var accDW = vec2<f32>(0.0); var accDE = vec2<f32>(0.0);
  // YH_WALLN: 덩어리가 고정 입자(벽)를 칠 때 벽 쪽 닻 하중의 다가옴 속도를 구슬 하나의 법선이 아니라 맞닿은 고정 입자(또는 덩어리 입자)들 법선 합(벽 면 법선)으로 잰다
  var awOld = vec2<f32>(0.0); var awV = vec2<f32>(0.0);   // 가장 센 얕은 접촉의 쌍 하중(-n·jn)과 그 쌍의 상대 속도만 들고 간다(레지스터 줄임)
  let ledPh = (u32(u.pad2) & 536870912u) == 0u;   // phys 빠른 충돌 장부 (끄기 비트)
  var hardNb = false;   // 아주 단단한 금속(HARD_Y, 아다만티움) 덩어리와 맞닿음: 아래 판 틈 막기
  var lqWall = false;   // WALL_TISSUE: 보통 액체 곁에 조직 아닌 멀쩡한 고체가 있음 (있을 때만 아래 틈 막기 고리를 돈다)
  var wallN = vec2<f32>(0.0);   // 맞닿은 고정 입자(고정 판·벽) 쪽 방향 합: 여러 이웃 충격량을 평균해도 고정된 것 속으로는 들어가지 않게 (아래 이동)
  var oneP = vec2<f32>(0.0); var oneJ = -1; var oneM = 0.0;   // LSM_ONE: 판 입자가 강체 입자와 맞은 쌍 충격량 합과 장부로 받을 강체 입자
  var fricB = vec2<f32>(0.0); var fbM = 0.0; var fbJ = -1; var gImp = vec2<f32>(0.0); var gImpN = 0.0; var fQ = 0.0; var sepD = vec2<f32>(0.0); var gD = vec2<f32>(0.0); var gW = 0.0; var gM = 0.0; var k3c = 0u; var dHd = 0.0;   // COLL_EX: 금속 빠른 충돌 중 정확히 열로 셀 몫의 속도 충격량 합(gD)과 상대 속도 일(gW)   // 빠른 낱알 충돌: 속도 단계 충격량 (스프링만으로는 빠른 입자를 못 세운다)
  var swapA = vec2<f32>(0.0); var swapN = 0.0;   // 밀도 자리 바꿈: 닿은 이웃 수만큼 커지지 않게 평균
  if (!frozen) {
    for (var dy = -1; dy <= 1; dy++) {
      for (var dx = -1; dx <= 1; dx++) {
        let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
        let cell = (cc.y * W + cc.x) * GSTR;
        let cnt = min(grid[cell], GCAP);
        for (var L = 0u; L < cnt; L++) {
          let gf = grid[gE(cell, L)];
          if (gf == 0u) { continue; }
          let j = i32(gf) - 1; if (j == i) { continue; }
          let Pj = ld(j, 0);
          let d = Pj.xy - pos; let r = length(d); if (r > 1.6) { continue; }
          let Qj = ld(j, 1); let mj = ri(Qj.x); if (mj == 0) { continue; }
          if (r < 1.3) { nNb += 1.0; }
          let Rj = ld(j, 2); let n0 = MT(mj, 0); let n1 = MT(mj, 1);
          let kj = ri(n0.x); let flj = ri(Rj.y);
          // 화약 가스는 다른 재질과 입자 접촉(밀기)을 하지 않는다: 미는 힘은 propgas가 면 압력 p·A로 주고, 벽은 gaswall이 막는다(막힌 운동량은 벽이 받음).
          // 포탄과 부딪히면 가스 알갱이와 포탄이 운동량을 서로 빼앗아 포탄이 프레임마다 느려졌고(가스 충격량의 절반 넘게 사라짐),
          // 고정된 포신 벽과 부딪히면 가스가 벽 입자 줄에 부딪혀 에너지를 잃어 화약 효율이 11%에 머물렀다 (빼니 15%, 실제 포 10~20%).
          // 열은 주고받는다: 맞닿은 면의 대류 열전달 h·A (포 안 발사 중 h ≈ 수만 W/m²·K)
          if (pgScene && (mat == M_PGAS) != (mj == M_PGAS)) {
            if (!resI && kj != 5 && MT(mj, 5).y <= -9000.0 && (u32(u.pad2) & 128u) == 0u) {
              let Cj = heatC(mj, kj, n0.y, Qj.w);
              let wq = min(PG_HCONV * CELL_M * CELL_M / (60.0 * max(u.sub, 1.0)) * (Ci + Cj) / (2.0 * Ci * Cj) * clamp(1.6 - r, 0.0, 1.0), COND_WQ / dt);
              let fq = 2.0 * Cj / (Ci + Cj); condT += wq * fq * (Qj.y - T); condK += wq * fq;
            }
            if (r < 1.6 && mj == M_PGAS && Qj.y > 300.0) { flameNear = true; pgNb = max(pgNb, ld(j, 5).w); }
            // 바로 옆 고폭약이 막 폭굉해 생성 가스가 됐으면 그 충격파로 나도 터진다 (아래 F_DET 이웃 기폭과 같은 것. 가스 이웃은 여기서 건너뛰므로)
            if ((flj & F_DET) != 0 && r < 1.5 && mj == M_PGAS && pgSrc(Qj.w) > 0) { vImp = max(vImp, ms2c(6000.0)); }
            // 파쇄력(브리전스): 맞닿은 고폭약 생성 가스의 충격 압력이 재질 강도(테이트 R)를 넘으면 그 입자가 부서진다.
            // 충격 압력은 CJ 압력 ρD²/4에서 시작해 생성 가스가 부풀며 p ∝ V^-3 (조밀한 생성 가스의 JWL 앞부분)으로 떨어진다.
            // 그래서 붙인 장약은 강철에 한두 칸, 콘크리트·돌은 몇 칸 파이고, 흑색 화약(폭연, 충격 없음)은 이 몫이 없다
            if (mj == M_PGAS && r < 1.5 && kind == 1 && !infinite && m3.y <= 0.0) {
              let hs = pgSrc(Qj.w);
              if (hs > 0) { let Lj = ld(j, 5); let Vj = max(select(Lj.y / (1.0 + 2.0 * HE_DEPTH * max(-Lj.z, 0.0)), Lj.y, HE_SHOCK && BRIS_REAL), 1.0); let sg = EX(hs, 1).z * pow(Vj, -BRIS_N);
              if (sg > MT(mat, 5).x * BRIS_K) { briS = true; } }
            }
            continue;
          }
          // 장부: armor가 j 속도를 바꾸며 그 운동량을 나에게 달아 두었으면 내가 낸다 (작용·반작용)
          if ((flj & (F_XFER | F_XFER2)) != 0) {
          if ((flj & F_XFER) != 0 && (u32(u.pad2) & 268435456u) == 0u) { let x = xfer[j]; if (i32(x.x + 0.5) - 1 == i) { ledP -= x.yz; ledH += x.w; }
            if (CRATER_SPLASH) { let x6 = xfer[6 * XNP() + j]; if (i32(x6.x + 0.5) - 1 == i) { ledP -= x6.yz; if (LED_DBG) { ledA -= x6.yz; } } }   // CRATER_SPLASH 둘째 장부 칸: 입구 분출 조각의 운동 에너지 몫을 탄 머리가 앞쪽 운동량으로 낸다
            if (i32(x.x + 0.5) - 1 == i) { if (LED_DBG) { ledA -= x.yz; } if (EDIAG && grp > 0.5) { let cS = CELL_M * 60.0 * u.sub; let w = dot(x.yz, vel) * 1e-3 * cS * cS; edAdd(select(select(select(28u, 27u, Rj.x < 0.5), 26u, (flj & F_PIN) != 0), 25u, sameGrp(grp, Rj.x)), w); edAdd(30u, x.w); } if (length(x.yz) > srcM) { srcM = length(x.yz); srcG = Rj.x; } } }
          // MW_ROUTE: 보낸 쪽이 둘째 칸(판 틈 막기 반작용)도 썼으면 첫 칸 받는 번호를 음수로 적는다 → 그때만 둘째 칸을 읽는다(예전엔 F_XFER2 이웃마다 늘 읽어 맞는 프레임 +17%)
          if ((flj & F_XFER2) != 0 && ledPh) { let x0 = xfer[(1 + ((u.step - 1) & 1)) * XNP() + j]; let x = vec4<f32>(abs(x0.x), x0.yzw);
            if (MW_ROUTE && x0.x < 0.0 && i32(x0.w) == u.step - 1) { let xm = xfer[(7 + ((u.step - 1) & 1)) * XNP() + j]; if (i32(xm.w) == u.step - 1 && i32(xm.x + 0.5) - 1 == i) { ledP -= xm.yz; if (LED_DBG) { accDB -= xm.yz / max(dt * mass, 1e-9); } } }
            if (i32(x.w) == u.step - 1 && i32(x.x + 0.5) - 1 == i) { ledP -= x.yz; if (LED_LAG && grp > 0.5) { let x4 = xfer[(4 + ((u.step - 1) & 1)) * XNP() + j]; if (i32(x4.w) == u.step - 1 && i32(x4.z + 0.5) - 1 == i && x4.y > 0.0) { let cS = CELL_M * 60.0 * u.sub; let over = clamp(x4.x - dot(x.yz, P.zw) * 1e-3 * cS * cS, 0.0, x4.y); if (over > 0.0) { atomicAdd(&lst[LST_HNEG + u32(j)], u32(min(over * 100.0 + 0.5, 4.0e9))); } } } if (EDIAG && grp > 0.5) { let cS = CELL_M * 60.0 * u.sub; let tg = fract(x.w); edAdd(select(select(29u, 31u, tg > 0.2), 26u, tg > 0.4), dot(x.yz, vel) * 1e-3 * cS * cS); } if (LED_DBG) { accDB -= x.yz / max(dt * mass, 1e-9); } if (length(x.yz) > srcM) { srcM = length(x.yz); srcG = Rj.x; } } } }
          let jj = f32(j + 1);
          // 바로 옆이 막 폭굉한 폭약이면 폭굉 충격파(수 km/s)를 받는다: 폭약 덩어리 안에서 폭굉이 번진다 (본드로 붙은 이웃도)
          if ((flj & F_DET) != 0 && r < 1.5) { let om = ri(Qj.w) - 1000; if (om > 0 && om < NM && MT(om, 3).y > 0.0 && EX(om, 0).w <= 0.0) { vImp = max(vImp, ms2c(6000.0)); } }
          let pinj0 = (flj & F_PIN) != 0 || n0.z > 1e5 || MT(mj, 7).y > 0.5;
          let bonded = any(B0 == vec4<f32>(jj)) || any(B1 == vec4<f32>(jj));
          // PSEP: 풀린 금속·녹은 금속끼리 깊이 겹치면(반 칸 안) 자리만 서로 밀어 부피를 지킨다 (속도는 안 바꿔 운동 에너지가 안 생긴다). 짓눌린 납이 판 앞에서 한 칸에 여럿 겹쳐 쌓이지 않고 옆으로 퍼진다
          if (psepI && r < PSEP_R && r > 1e-4 && kj <= 3 && (flj & F_PIN) == 0 && !(kj == 1 && Rj.x > 0.5 && (flj & F_BROKEN) == 0) && metalLike(mj, Qj.w)) { sepD -= d / r * (PSEP_R - r) * 0.5; }
          // PSEP_BLOCK: 자리 밀기가 무른 금속이 아닌 고체(강철 판·벽·고정 입자) 쪽으로는 안 가게 그 방향을 모은다. 예전엔 짓눌린 녹은 납이 자리 밀기로 멀쩡한 판 입자 사이를 넘어가 판 뒤에서 겹침 용수철에 튕겨 탄보다 빠르게 나갔다
          if (mj == mat) { sameOff += d; } else if (kj == 1 && grp > 0.5 && abs(Rj.x - grp) < 0.5) { bodyOff += d; } else if (kj == 1) { tgtOff += d; }
          // 장부 나머지를 넘길 이웃 후보: 덩어리 둘(서로 다른 덩어리), 낱개 하나. 나에게 운동량을 준 쪽(탄)에 되돌려 주면 탄이 다시 빨라져 열만 쌓였다
          if (!FWD_SCAN && kj == 1 && Rj.x > 0.5 && (flj & F_BROKEN) == 0 && r < 1.5 && n0.z < 1e5) { if (fwdNb < 0) { fwdNb = j; fwdG = Rj.x; } else if (fwdNb2 < 0 && abs(Rj.x - fwdG) > 0.5) { fwdNb2 = j; } }
          if (!FWD_SCAN && fwdL < 0 && kj == 1 && Rj.x < 0.5 && r < 1.5 && n0.z < 1e5 && (flj & F_PIN) == 0) { fwdL = j; }
          if (bodyNb < 0 && kj == 1 && grp > 0.5 && abs(Rj.x - grp) < 0.5 && (flj & (F_BROKEN | F_PIN)) == 0 && r < 1.5) { bodyNb = j; }
          // 액체 압력 (SPH): 빽빽하면 밀어내고 성기면 살짝 당긴다. 가벼운 액체일수록 많이 밀려서 뜬다
          if (kind == 3 && kj <= 3 && r < H_LIQ && r > 1e-4) {
            let w = 1.0 - r / H_LIQ; if (kj == 3 || pinj0) { rhoNew += w * w; }
            if (kj == 3 || pinj0) {
              var Pj = Pi_l; if (kj == 3) { Pj = KLQ * max(ld(j, 6).x - RHO_LIQ, LQN); }
              acc -= (d / r) * (Pi_l + Pj) * 0.5 * w / max(mass, 0.3); if (EDIAG) { edAL -= (d / r) * (Pi_l + Pj) * 0.5 * w / max(mass, 0.3); }
            }
          }
          // 물속 가루·고체: 둘레 액체의 압력을 받는다(아르키메데스). 무게가 더 크면 가라앉는다
          if (kind <= 2 && kj == 3 && r < H_LIQ && r > 1e-4 && !pinned && !fixedMat) {
            let w = 1.0 - r / H_LIQ;
            let Pj = KLQ * max(ld(j, 6).x - RHO_LIQ, 0.0);
            acc -= (d / r) * Pj * w / max(mass, 0.3);
          }
          // 접촉
          // 장갑 관통 중인 탄 머리는 표적과의 접촉을 armor.wgsl이 테이트 식으로 대신 푼다
          // 파고드는 탄(F_PEN)은 구멍 속 녹은 물질·증기와도 서로 밀지 않는다 (초고속 구멍의 분출물이 탄을 세우지 않게)
          // 고정된 입자(벽·고정 판)와 건너뛰는 건 파고드는 탄 몸통·분류뿐이다: 파편·녹은 물질·증기는 고정 입자에 언제나 부딪친다
          let projI = (grp > 0.5 && !broken) || (fl0 & F_JET) != 0;
          let projJ = (Rj.x > 0.5 && (flj & F_BROKEN) == 0) || (flj & F_JET) != 0;
          // 부서지지 않는 고정 재질(벽)이나 무한 질량과는 탄 몸통도 언제나 부딪친다
          let unbrkJ = n0.z > 1e5 || MT(mj, 7).y > 0.5;
          // 못 뚫는 단단한 비금속(세라믹·뼈·돌)에는 파고듦 표시가 있어도 부딪친다: 맞닿는 압력 ½ρV² + 탄 강도(≈0.4·R) < 표적 저항 R 이면 머무름(테이트).
          // 이게 없으면 세라믹 앞에서 깎인 납 조각이 뒤따르는 탄 몸 때문에 표시를 받아 멀쩡한 세라믹을 그냥 지나갔다
          let penP = (fl0 & F_PEN) != 0; let mP = select(mj, mat, penP); let mT = select(mat, mj, penP);
          let vRel = length(vel - Pj.zw) * CELL_M * 60.0 * u.sub * 1e-3;
          let stopT = kj == 1 && kind == 1 && !ductM(mT) && (select(flj, fl0, !penP) & F_BROKEN) == 0
            && 0.5 * MT(mP, 0).y * vRel * vRel + 0.4 * MT(mP, 5).x < MT(mT, 5).x && (u32(u.pad2) & 524288u) == 0u;
          // LOOSE_HIT(기본 켬, =0 예전): 낱개(깨진 조각·파편·살점)가 파고듦 표시를 달고 멀쩡한 덩어리(고정 안 된 판·전차)에 닿으면, 덩어리 쪽이 파고드는 탄이 아닌 한
          // 고정 입자처럼 언제나 부딪친다. 예전엔 고정 입자만 막아서, 핀 안 박은 전차 장갑을 폭발 파편·인체 조각이 구멍 없이 그냥 지나갔다(사용자 신고 12-16).
          // 낱개가 판을 정말 뚫으면 armor가 판 입자를 깨고(F_BROKEN), 깨진 입자와는 예전처럼 건너뛴다
          let intI = kind == 1 && grp > 0.5 && !broken && (fl0 & F_JET) == 0;
          let intJ = kj == 1 && Rj.x > 0.5 && (flj & F_BROKEN) == 0 && (flj & F_JET) == 0;
          if (WALL_TISSUE && (kind == 3 || kind == 2 || (WT_ALLMAT && kind == 1)) && kj == 1 && r < 0.95 && (flj & F_BROKEN) == 0 && !isBio(mj)) { lqWall = true; }
          let looseHit = LOOSE_HIT && ((intJ && !intI && (fl0 & F_JET) == 0 && (flj & F_PEN) == 0) || (intI && !intJ && (flj & F_JET) == 0 && (fl0 & F_PEN) == 0));
          let penI = ((fl0 | flj) & F_PEN) != 0 && kj <= 4 && kind <= 4 && !(grp > 0.5 && abs(Rj.x - grp) < 0.5)
            && !(pinj0 && !projI) && !(pinned && !projJ) && !unbrkJ && !fixedMat && !infinite && !stopT && !looseHit;
          if (!bonded && r < 1.0 && !penI) {
            var n: vec2<f32>;
            if (r > 1e-4) { n = d / r; } else { n = normalize(vec2<f32>(h1(fi + 3.1) - 0.5, h1(fi + 7.7) - 0.5) + 1e-3); }
            var delta = 1.0 - r; let mjm = pmass(mj, Qj.w); let pinj = (flj & F_PIN) != 0 || n0.z > 1e5 || MT(mj, 7).y > 0.5;
            let jBody = kj == 1 && (flj & F_BROKEN) == 0 && !pinj && Rj.x > 0.5; var exPair = false; var exSoft = false; var edDB = false;
            let Mj = select(mjm, bodyM(Rj.x, mjm), jBody); let Mi = select(mass, Mme, inBody);
            let ei = select(mass, effMf(grp, mass, pos, n, fl0), inBody); let ej = select(mjm, effMf(Rj.x, mjm, Pj.xy, n, flj), jBody);
            var mu = ei * ej / (ei + ej); if (pinned || fixedMat) { mu = ej; } if (pinj) { mu = ei; }
            // 접촉 힘의 몫: 각자 2·m상대/(m나+m상대)만큼 속도가 바뀌어야 둘이 주고받는 운동량이 같다. 가벼운 쪽을 1.3에서 자르면(안정용)
            // 무거운 쪽도 같은 비율로 줄인다. 한쪽만 자르면 무거운 쪽이 더 세게 밀려, 무른 조직·젤에 박힌 강철 탄·공이 겹친 이웃에 밀려
            // 반작용 없이 운동량을 얻어 거꾸로 튕겨 나갔다 (강철 8.5 g 대 뇌 1.1 g이면 강철이 1.37배 더 받음)
            let redK = select(min(1.0, 1.3 * (mass + mjm) / (2.0 * max(mass, mjm))), 1.0, (u32(u.pad2) & 134217728u) != 0u);
            let red = select(min(1.3, 2.0 * mjm / (mass + mjm) * redK), 1.3, pinj);
            if (pinj && r < 0.95) { wallN += n; }
            if (jBody && r < 0.95 && n1.x >= HARD_Y) { hardNb = true; }
            let rv = Pj.zw - vel; let vn = dot(rv, n);
            if (!(grp > 0.5 && abs(Rj.x - grp) < 0.5)) { vImp = max(vImp, -vn); }
            // 무른 조직 공동(SOFT_CAV): 탄에 밀려 빠르게 날아온 무른 조각이 아직 덩어리인 무른 조직을 치면, 맞닿는 압력 ½ρv²가 그 조직 강도를 넘을 때
            // 그 자리가 찢어져 덩어리에서 빠지고, 조각과 찢긴 입자가 입자 둘끼리 완전 비탄성으로 운동량을 나눈다(덩어리 전체에 장부로 넘기지 않는다).
            // 안 그러면 조각이 덩어리 벽에 막혀 옆으로 못 비키고 탄 앞에 쌓여 탄 속도까지 밀리며(눈삽) 뇌에서 저항 계수가 약 1.7이 됐다 (물 같은 매질은 약 1).
            // 나누지 않으면 조각이 속도를 잃지 않고 줄줄이 찢어 뇌 전체가 부서졌다. 양쪽이 같은 판단을 하도록 조건은 대칭으로 잰다
            if (SOFT_CAV && kind == 1 && kj == 1 && r < 1.2 && MT(mat, 5).x <= CAV_R && MT(mj, 5).x <= CAV_R && vn < 0.0) {
              let vms = -vn * CELL_M * 60.0 * u.sub;
              let bodyI = inBody && !broken && grp > 0.5 && !pinned && !fixedMat;
              let fragJ = ((flj & F_BROKEN) != 0 || Rj.x < 0.5) && (flj & F_PIN) == 0;
              let fragI = (broken || grp < 0.5) && !inBody && !pinned && !fixedMat;
              let bodyJ = jBody && bodyM(Rj.x, mjm) > mjm * 1.5;
              let tearI = bodyI && fragJ && vms > CAV_V && n0.y * 0.5 * vms * vms * 1e-6 > MT(mat, 5).x * CAV_K;
              let tearJ = fragI && bodyJ && vms > CAV_V && m0.y * 0.5 * vms * vms * 1e-6 > MT(mj, 5).x * CAV_K;
              if (tearI || tearJ) {
                let mu2 = mass * mjm / max(mass + mjm, 1e-4);
                tearDv += n * vn * mu2 / max(mass, 1e-4);
                // 완전 비탄성으로 잃은 법선 운동 에너지 ½μv²는 열로 (둘이 반씩: 상대 쪽도 같은 식으로 자기 몫을 받는다)
                if (!CAV_NOHEAT) { dTe += 0.25 * mu2 * 1e-3 * vms * vms / max(Ci, 0.1); if (edN) { edAdd(60u, 0.25 * mu2 * 1e-3 * vms * vms); } }
                if (tearI) { dmg += 1e6; cavDbg = vec4<f32>(vms, f32(j), length(Pj.zw - vel), -777.0); }
                continue;
              }
            }
            // 짓눌려 부서진 조각(살·뇌·뼈 정도로 무른 것)과 그보다 단단한 덩어리가 빠르게 부딪치면 스프링으로 밀어내지 않는다:
            // 조각은 완전 비탄성으로 그 덩어리 속도를 따라가고(운동량은 장부로 덩어리가 낸다), 덩어리는 조각을 지나 다음 멀쩡한 자리를 짓누른다.
            // (스프링이면 공과 머리 사이에 낀 조각 무더기가 겹친 채 눌려 에너지를 만들어 공이 튕겨 나오고 조각이 계속 달아올랐다)
            // 100 m/s 넘는 탄도 관통은 armor.wgsl(테이트 식·장부)이 조각을 맡으니 빼다 (같이 세면 납탄 → 근육 열이 잃은 운동 에너지의 1.6배)
            if ((u32(u.pad2) & 8388608u) == 0u && kind == 1 && kj == 1 && vn < -0.06 && -vn < ms2c(100.0) && !sameGrp(grp, Rj.x)) {
              let debI = broken && !pinned && MT(mat, 5).x <= 0.3 && jBody && MT(mj, 5).x > MT(mat, 5).x;
              let debJ = (flj & F_BROKEN) != 0 && (flj & F_PIN) == 0 && MT(mj, 5).x <= 0.3 && grp > 0.5 && !broken && !pinned && MT(mat, 5).x > MT(mj, 5).x;
              if (debI) {
                let gi = -n * (-vn); gImp += gi; gImpN += 1.0;
                if (dot(gi, gi) > gBm) { gBm = dot(gi, gi); gB = j; } gImpB += gi;
                let vm = vn * CELL_M * 60.0 * u.sub; dTe += 0.5 * mass * 1e-3 * vm * vm / max(Ci, 0.1); if (edN) { edAdd(61u, 0.5 * mass * 1e-3 * vm * vm); }   // 따라잡으며 잃은 상대 운동 에너지 (무거운 덩어리 기준)
                continue;
              }
              if (debJ) { continue; }
            }
            let e = min(m1.z, n1.z);
            // 닻 하중: 다가오는 낱알·고체가 고정된 입자에 주는 충격량 (같은 덩어리 안은 덩어리 하중으로 따로 센다).
            // 연성 금속은 닻이 풀리면 소성 영역(결합만)이 되니, 그 자리가 실제로 항복하는 경우만 센다: 단단한 금속이 탄도 속도(DUCT_VHIT)로 직접 칠 때, 접촉 하나씩.
            // (부서진 조각·느린 충돌까지 더하면 맞은 둘레가 줄줄이 풀려, 400 m/s 텅스텐 막대가 고정된 33 cm 강철을 마개처럼 뚫었다)
            // 스치며 지나가는 덩어리(아래 graze와 같은 조건, 벽 쪽에서 봄)는 벽 입자 턱의 기울기로 생긴 법선 속도라 닻을 당기지 않는다
            let vtW = length(rv - vn * n);
            let grazeW = jBody && delta < GRAZE_D && -vn < GRAZE_K * vtW && kind <= 2 && kj <= 2 && (u32(u.pad2) & 1u) == 0u;
            if (pinned && vn < 0.0 && kj <= 2 && !(grp > 0.5 && abs(Rj.x - grp) < 0.5) && !grazeW) {
              if (!ductM(mat)) { ancJ -= n * (1.0 + e) * (-vn) * mu; }
              // 맞닿는 압력(탄 쪽 ½ρv² + 탄 항복)이 장갑 저항보다 작으면 무른 탄이 표면에서 뭉개질 뿐 장갑은 풀리지 않는다 (400 m/s 납 → 강철: 1.6 < 4.5 GPa)
              else {
                let awOn = YH_WALLN && jBody && kj == 1 && (flj & F_BROKEN) == 0 && ductM(mj) && delta < YH_D;   // 얕게 겹친 접촉(구슬 벽 위 미끄럼)만: 깊이 파고드는 구멍 옆 벽은 예전대로
                if (kj == 1 && (flj & F_BROKEN) == 0 && ductM(mj) && -vn * CELL_M * 60.0 * u.sub > DUCT_VHIT
                       && 0.5 * n0.y * pow(-vn * CELL_M * 60.0 * u.sub * 1e-3, 2.0) + DUCT_RGPA * n1.x / 0.27 >= DUCT_RGPA * m1.x / 0.27) {
                  let jn = (1.0 + select(e, 0.0, vn > -0.02)) * (-vn) * mu;
                  if ((ANC_DBG & 8u) != 0u && jBody) { } else if ((ANC_DBG & 16u) != 0u && !jBody) { } else if (awOn) { if (jn > length(awOld)) { awOld = -n * jn; awV = rv; } } else if (jn > length(ancJ)) { ancJ = -n * jn; }
                }
              }
            }
            dvMax = max(dvMax, (1.0 + e) * min(mu / max(mass, 1e-4), 1.0) * max(-vn, 0.0));   // 이 접촉이 줄 수 있는 가장 큰 속도 변화 (반발 e)
            var kc = u.kc;
            if (kind >= 4 && kj >= 4) { kc *= 0.3; } else if (kind >= 4 || kj >= 4) { kc *= 0.5; }
            if (kind == 3 && kj == 3) { kc *= select(LIQ_KC, 0.006, LQF); }
            // 밀도 순서로 자리 바꾸기: 무거운 것이 가벼운 유체 위에 있으면 접촉을 무르게 하고 서로 비켜 지나가게 한다
            // BODY_LIQ(기본 켬, =0 예전): 멀쩡한 덩어리 입자(고정 안 된 판·전차·인체 덩어리)는 액체에게 고정 벽처럼 단단하다: 밀도 자리 바꾸기·무른 용수철에서 빼고
            // 빠르게 다가오는 액체는 아래 빠른 충돌(충격량, 장부로 덩어리에 넘김)로 막는다. 예전엔 고정 벽만 그래서, 핀 안 박은 전차 장갑을 피·뇌척수액이 50 m/s만 넘어도 그냥 지나갔다(사용자 신고 12-16)
            let bodyLiq = BODY_LIQ && ((jBody && kind == 3 && mat != M_MOLTEN && dot(Pj.zw, Pj.zw) < ms2c(LB_V) * ms2c(LB_V)) || (inBody && kj == 3 && mj != M_MOLTEN && dot(P.zw, P.zw) < ms2c(LB_V) * ms2c(LB_V)));   // 피 같은 보통 액체만: 녹은 금속·증기·기체는 예전대로(포탄 30° 양끝고정 잔여 62→43 m/s가 이 쌍 탓이었다)   // 느린 덩어리(전차·상자, LB_V m/s 아래)만: 빠른 탄 몸·판 마개는 예전대로
            let fluidPair = (kind >= 2 || kj >= 2) && (kind >= 3 || kj >= 3) && kind != 5 && kj != 5 && mat != mj && !pinned && !pinj && !fixedMat && !bodyLiq;
            if (fluidPair) { kc *= 0.5; }   // 유체와 알갱이는 서로 조금 물러서 깊이 겹쳐도 튀지 않게
            if (fluidPair && abs(mass - mjm) > 0.02 * max(mass, mjm)) {
              let gdir = sign(u.grav); let dyv = d.y * gdir;   // 중력 방향으로 j가 얼마나 아래에 있나
              let heavy = mass > mjm;
              if ((heavy && dyv > 0.2 * r) || (!heavy && dyv < -0.2 * r)) {
                kc *= 0.04;
                let dr = (mass - mjm) / (mass + mjm);
                swapA.y += gdir * abs(u.grav) * 20.0 * dr;
                swapA.x += (h1(fi + f32(u.step) * 0.13) - 0.5) * abs(u.grav) * 8.0;
                swapN += 1.0;
              }
            }
            // 빠르게 다가오는 낱알·조각(약 9 m/s 넘게)은 스프링 대신 충격량으로 바로 법선 속도를 지운다 (반발 e). 몸 입자는 아래 dpSum 경로
            // MOLTEN_HIT: 녹은 금속은 고체와 빠르게 부딪칠 때 고체 조각처럼 충격량으로 법선 속도를 지운다(양쪽 같은 판단, 녹은 것끼리는 예전대로 용수철).
            // 예전엔 액체라 용수철만 받아, 짓눌려 녹은 납이 100 m/s로 멀쩡한 강철 판 입자 사이를 그대로 지나갔다(납 350 → 3칸 판 '관통')
            let molI = MOLTEN_HIT && mat == M_MOLTEN; let molJ = MOLTEN_HIT && mj == M_MOLTEN;
            // REL_LED: 덩어리에 안 묶인 멀쩡한 고체 낱개(덩어리에서 풀린 연성 금속 소성 영역 등, 결합으로 이어져 있음)와 덩어리의 느린 쌍(restV < 다가오는 속도 < 0.3)도
            // 빠른 쌍처럼 낱개 쪽이 충격량을 받고 같은 양을 장부(gImpB)로 덩어리에 넘긴다. 예전엔 덩어리 쪽만 속도 충격량을 받고 낱개 쪽은 아무것도 안 받아,
            // 멈춘 포탄·탄이 결합 남은 제 조각들과 맞닿은 채 반작용 없이 밀려 혼자 떠오르고 춤췄다 (REL_LED_OFF=1이면 예전)
            let relL = REL_LED && ledPh && kind == 1 && !broken && grp < 0.5 && jBody && !infinite && vn < -u.restV;
            let fastHit = !inBody && ((((kind <= 2 && kj <= 2) || (pinj && kind <= 4 && kj <= 2) || (bodyLiq && jBody) || (molI && kj <= 2) || (kind <= 2 && molJ)) && vn < -0.3) || relL) && !sameGrp(grp, Rj.x) && !pinned && !fixedMat;   // 고정 벽에는 녹은 물질·증기도 막힌다
            // MOLT_HEAT: 녹은 금속 낱개, 그리고 깨져 풀린(solid 아님) 금속 조각이 고정 입자·벽에 빠르게 부딪힌 쌍은 아래 빠른 충돌에서 실제 충격량으로 센다(mhP).
            // 예전엔 깨진 조각은 ductI가 아니라 비연성 갈래의 입자 둘 환산 질량 몫(share)만 열이 됐다: 고정 벽은 무한 질량이라 실제 잃는 ½mv²(1−e²)의 일부뿐
            let mhP = MOLT_HEAT && fastHit && !inBody && !pinned && ((molI && (((MH_MASK & 1u) != 0u && jBody && !pinj) || ((MH_MASK & 2u) != 0u && pinj) || ((MH_MASK & 4u) != 0u && !jBody && !pinj))) || ((MH_MASK & 8u) != 0u && molJ && kind <= 2 && !jBody) || ((MH_MASK & 16u) != 0u && pinj && kind <= 2 && !solid && metalLike2(mat, aux) && (fl & F_MUSH) == 0) || ((MH_MASK & 32u) != 0u && jBody && !pinj && kind <= 2 && !solid && metalLike2(mat, aux) && ductM(mj)));
            let mhB = MOLT_HEAT && (MH_MASK & 32u) != 0u && inBody && !jBody && !pinj && kj == 1 && (flj & F_BROKEN) != 0 && metalLike2(mj, ld(j, 1).w) && ductM(mat);
            var cdm = select(u.cd, u.cdb, inBody) * (1.0 - e);
            if (fastHit) { cdm = 0.0; }
            if (!inBody && vn < -0.05) { cdm = max(cdm, u.impD * (1.0 - e) * clamp(min(HD, n0.z) / 120.0, 0.1, 1.0)); }
            // 감쇠가 한 세부단계에 법선 상대 속도를 다 지우고도 남으면 거꾸로 밀어 에너지가 생긴다(부서진 조각끼리 서로 키워 속도 상한까지 튀었다). 양쪽이 각각 절반까지만
            cdm = min(cdm, 0.5 / max(red * dt, 1e-3));
            if (!inBody && !jBody) { delta = min(delta, 0.5); }   // 깊이 겹친 낱알이 한꺼번에 튕겨 나가지 않게
            var fn_ = kc * delta - select(0.0, cdm * vn, vn < 0.0);
            // 겹친 깊이를 미는 스프링은 겹침을 풀기만 하고 서로 떨어지는 속도는 약 1 m/s까지만 만든다 (분리 속도 상한, 강체 엔진의 위치 보정과 같은 뜻).
            // 덩어리(강체)가 깊이 파고들었다 멈추면 그 겹침에 쌓인 스프링 에너지가 한꺼번에 풀려, 박힌 탄·공이 거꾸로 세게 튀어 나갔다
            if ((inBody || jBody) && !sameGrp(grp, Rj.x) && kind <= 2 && kj <= 2 && fn_ > 0.0 && (u32(u.pad2) & 2147483648u) == 0u) {
              let vsep = 1.0 / (CELL_M * 60.0 * max(u.sub, 1.0));
              // 상한은 두 쪽이 같은 힘(fn_)으로 자르게 둘 중 큰 몫(red)으로 정한다: 제 몫으로만 자르면 가벼운 쪽(깨진 뇌·피, red 1.3)은 잘리고
              // 무거운 쪽(구리 탄 입자, red 0.15)은 안 잘려 탄이 반작용 없이 밀려 났다 (멈춘 탄이 낱개 조각 속에서 혼자 춤춤). PAIR_CAP_OLD=1이면 예전
              let redO = select(min(1.3, 2.0 * mass / (mass + mjm) * redK), 1.3, pinned || fixedMat);
              let rC = select(max(red, redO), red, pinj || PAIR_CAP_OLD);
              fn_ = min(fn_, max(vsep - vn, 0.0) / max(rC * select(dt, 2.0 * dt, !pinj), 1e-4));
            }
            // PIN_CAP: 낱개 입자가 고정 입자(그린 벽·고정 장갑)에 겹쳐 밀려날 때도 떨어지는 속도는 탄성 한계 속도(velEl, 고체 몇 m/s)·1 m/s까지만 (화면 끝 EDGE_CAP과 같은 뜻).
            // 예전엔 겹침 스프링이 속도와 상관없이 되돌려, 1275 m/s로 날던 녹은 텅스텐이 전차 고정 장갑에 맞아 −124 m/s로 거꾸로 날았다
            // 낱개끼리(LL_CAP)도: 화면 윗줄·구석에 몰려 겹친 텅스텐 조각이 겹침 용수철로 −74·−115 m/s씩 차여 나갔다. 탄성 한계보다 빠르게 떨어지는 건 물리적으로도 안 튄다
            if (!inBody && fn_ > 0.0 && ((PIN_CAP && pinj) || (LL_CAP && !jBody && kind <= 2 && kj <= 2))) { let vcap = max(1.0 / (CELL_M * 60.0 * max(u.sub, 1.0)), select(0.0, velEl(mat), kind <= 2)); fn_ = min(fn_, max(vcap - vn, 0.0) / max(red * select(dt, 2.0 * dt, !pinj), 1e-4)); }
            acc -= n * fn_ * red; accC -= n * fn_ * red;
            if (LED_DBG && !PHYS_SPLIT) { if (jBody) { accDB -= n * fn_ * red; } else if (pinj) { accDW -= n * fn_ * red; } else { accDL -= n * fn_ * red; } }
            if (PHYS_SPLIT) { if (PHYS_SPLIT_ACC && jBody && !pinj) { accDE -= n * fn_ * red; } else if (pinj || jBody) { accDW -= n * fn_ * red; } else { accDL -= n * fn_ * red; } }
            accS -= n * kc * delta * red; accSC -= n * kc * delta * red; kSum += kc * red;
            let vt = rv - vn * n; let vtl = length(vt);
            let muf = select(sqrt(m1.w * n1.w), 0.0, LQF && (kind == 3 || kj == 3));
            if (!inBody && vtl > 1e-6) { acc += vt / vtl * min(muf * max(fn_, 0.0) * red, vtl * 0.45); if (FRIC_LED && jBody && !pinj && ledPh && kind == 1 && !broken && grp < 0.5 && vtl * CELL_M * 60.0 * u.sub < FRIC_LED_V) { let fa = vt / vtl * min(muf * max(fn_, 0.0) * red, vtl * 0.45); fricB += fa; if (dot(fa, fa) > fbM) { fbM = dot(fa, fa); fbJ = j; } } if (EDIAG) { edAF += vt / vtl * min(muf * max(fn_, 0.0) * red, vtl * 0.45); } }
            // DAMP_HEAT: 접촉 감쇠(법선)·마찰(접선)이 지운 상대 운동 에너지를 열로: 쌍마다 힘 × 상대 속도 × dt, 둘이 반씩 (양쪽이 각자 센다)
            if (DAMP_HEAT && kind <= 2 && kj <= 2 && !fixedMat) { let fdp = select(max(fn_ - kc * delta, 0.0), max(fn_, 0.0), DAMP_SPR && !inBody && jBody && !fastHit) * red; var w = fdp * max(-vn, 0.0); if (!inBody && vtl > 1e-6) { w += min(muf * max(fn_, 0.0) * red, vtl * 0.45 / max(dt, 1e-4)) * vtl; }
              let cS = CELL_M * 60.0 * u.sub; let hq = 0.5 * mass * 1e-3 * cS * cS * w * dt * select(0.5, 1.0, pinj || pinned); dHd += hq; }
            let ithr = select(0.03, 0.12, m3.y > 0.0);
            let sameBody = grp > 0.5 && abs(Rj.x - grp) < 0.5;
            let share = n0.z / (HD + n0.z);
            let f0k = u.f0 * select(1.0, 3.0, m3.y > 0.0);
            if (fn_ > u.f0) { impE += (fn_ - u.f0) * 0.5; }
            // 연성 금속끼리의 세찬 충돌: 충격 에너지로 체력을 깎아 가루로 부수지 않는다. 그 대신 맞은 자리가 밀려 휘고(소성 흐름), 결합이 찢어질 만큼 늘어나야 떨어져 나간다
            let ductI = solid && ductM(mat) && u.pad1 < 0.5;
            // 상대가 금속이 아니어도 내 항복을 넘길 만큼 단단하면(뼈·돌·세라믹에 맞은 납·구리탄) 나도 무너진다: 표적 저항 R(5행 x)이 내 R의 0.19배(≈ 동적 항복 Y/R) 이상
            let hardJ = kj == 1 && (flj & F_BROKEN) == 0 && !ductM(mj) && ductM(mat) && MT(mj, 5).x >= 0.19 * MT(mat, 5).x && (u32(u.pad2) & 131072u) == 0u;
            let ductJ = kj == 1 && (flj & F_BROKEN) == 0 && ductM(mj) && u.pad1 < 0.5;
            if (kind <= 2 && kj <= 2 && !sameBody && fn_ > f0k && !ductI) { let fd = (fn_ - f0k) * share * u.fdmg; dmg += fd; cdmg += fd; }
            var crushJ = -1.0;   // 맞닿은 자리가 짓눌려 부서지면 이 쌍이 덩어리에 줄 수 있는 충격량 상한
            var crushW = -1.0;   // 내가 짓눌려 부서질 때 그 일(J): 덩어리가 이 단계에 잃는 운동 에너지 = 버티는 충격량 × 상대 속도
            if (ductM(mat) && (ductM(mj) || n0.z > 1e5 || MT(mj, 7).y > 0.5 || MT(mj, 5).x >= 0.19 * MT(mat, 5).x)) { fl |= F_HARDC; }
            // 덩어리가 고정된 입자 벽을 스치며 미끄러질 때: 벽 입자가 구슬 줄이라 턱마다 중심을 잇는 법선이 앞뒤로 기울어,
            // 다가오는 쪽 턱에서만 충격량이 법선 속도를 지우고 멀어지는 쪽 턱은 돌려주지 않아 턱 하나마다 속도를 일정 비율 잃었다
            // (포신에 꽉 낀 포탄이 100 m/s로 들어가 다섯 칸 안에 섰다). 얕게 겹치고(delta < GRAZE_D) 접선으로 빨리 지나가면(|vn| < GRAZE_K·|vt|)
            // 그 턱 충격량은 건너뛰고 겹침 용수철이 받친다. 마찰은 그 용수철 힘(수직 항력)으로 준다 (아래). DUCT_DBG 1로 끔
            let graze = inBody && (pinj || jBody) && !sameBody && delta < GRAZE_D && -vn < GRAZE_K * vtl && kind <= 2 && kj <= 2 && (u32(u.pad2) & 1u) == 0u;
            // 마찰은 이 입자가 받는 용수철 수직 힘 × μ를 가속으로 (덩어리는 강체 맞춤이 입자들의 Σmv로 더한다: 덩어리 전체 마찰 = μ × 전체 수직 항력)
            if (graze && vtl > 1e-6) { acc += vt / vtl * min(muf * max(fn_, 0.0) * red, vtl * 0.45 / max(dt, 1e-3)); if (EDIAG) { edAF += vt / vtl * min(muf * max(fn_, 0.0) * red, vtl * 0.45 / max(dt, 1e-3)); } }
            if (vn < -u.restV && !sameBody && !graze) {
              // 탄성 한계 속도를 넘는 충돌은 맞닿은 자리가 소성으로 눌리고 부서지며 그 넘는 몫의 에너지를 가져가 덜 튄다 (e × v_el/v). 무른 조직을 짓누르는 무거운 공이 반발 계수를 다 받아 거꾸로 튀었다
              var eP = 1.0; let vEw = min(velEl(mat), velEl(mj));
              if ((u32(u.pad2) & 1073741824u) == 0u && -vn > vEw) { eP = max(vEw, 1e-6) / -vn; }
              let eE = select(e * eP, 0.0, vn > -0.02);
              var mud = mu;
              if (min(Mi, select(Mj, 1e9, pinj)) > 0.0) { mud = min(mu, 8.0 * min(mass, select(mjm, mass, pinj))); }
              let Ef = 0.5 * mud * vn * vn * (1.0 - eE * eE); var Eu = Ef; var brk = false; var brkI = false;
              impE += Ef;
              // 탄성 한계 속도: 이보다 느린 충돌의 충격 응력(ρ·c·v)은 재질 강도보다 작아 부서지지 않고 튕기기만 한다 (떨어뜨린 돌 덩어리의 아랫면이 매번 자갈로 부서지지 않게).
              // 손상에 드는 에너지는 이 속도를 넘는 몫만: ½·μ·(|v| − v_el)²
              let vElI = velEl(mat); let vElJ = velEl(mj);
              let EdI = 0.5 * mud * pow(max(-vn - vElI, 0.0), 2.0) * (1.0 - eE * eE);
              let EdJ = 0.5 * mud * pow(max(-vn - vElJ, 0.0), 2.0) * (1.0 - eE * eE);
              if (vn < -ithr) {
                // 내가 깨지는 쪽(brkI)이어도 같은 줄인 충격량을 받는다: 상대는 나를 깨며 지나가 줄인 충격량만 받으니, 나만 다 받으면 운동량이 생긴다
                // (고정 안 된 근육판에 납탄을 쏘면 판 전체가 탄 속도로 날아가 운동량이 2.5배가 됐다)
                // 깨지는 쪽이 상대(j)면 그 자리를 지나간다(충격량은 깨는 데 든 만큼만). 나만 깨지면 지나갈 수 없다: 고정 벽·안 깨지는 상대는 법선 속도를 다 지운다
                // 아주 단단한 표적(저항 1 GPa 넘는 세라믹·유리)은 구멍 낼 수 있을 때만(½ρV² + 내 강도(≈0.4·R) ≥ 상대 R) 깨며 지나간다. 아니면 납 덩어리가 멀쩡한 세라믹을 겹쳐 지나갔다.
                // 뼈·돌까지 걸면 겹친 채 갑자기 밀어내 뼛조각이 탄 속도로 튀어 뇌에 가시 자국을 냈다 (열도 잃은 운동 에너지의 1.5배)
                let vkH = -vn * CELL_M * 60.0 * u.sub * 1e-3;
                let holeJ = MT(mj, 5).x < 1.0 || 0.5 * MT(mat, 0).y * vkH * vkH + 0.4 * MT(mat, 5).x >= MT(mj, 5).x || (u32(u.pad2) & 2097152u) != 0u;
                let holeI = MT(mat, 5).x < 1.0 || 0.5 * MT(mj, 0).y * vkH * vkH + 0.4 * MT(mj, 5).x >= MT(mat, 5).x || (u32(u.pad2) & 2097152u) != 0u;
                // 상대가 깨지는지는 상대 쪽 계산과 똑같이 판단한다: 상대가 받는 몫 = 내 체력 상한 / (HD + 내 체력 상한) (상대 쪽 share와 같은 식).
                // 예전 (1 − share)는 상대 쪽과 달라서, 한쪽은 '깨며 지나감'(줄인 충격량) 다른 쪽은 보통 충돌로 계산해 운동량이 생기거나 샜다
                let shJ = select(1.0 - share, min(m0.z, 1e5) / (HD + min(m0.z, 1e5)), (u32(u.pad2) & 4194304u) == 0u);
                if (kj <= 2 && n0.z < 1e5 && !pinj && !ductJ && holeJ && EdJ * shJ * u.dmgK > max(Qj.z, 0.0)) { Eu = min(Eu, max(Qj.z, 0.0) / (max(shJ, 1e-3) * u.dmgK)); brk = true; }
                if (kind <= 2 && !infinite && !ductI && holeI && EdI * share * u.dmgK > max(hp, 0.0)) { Eu = min(Eu, max(hp, 0.0) / (max(share, 1e-3) * u.dmgK)); brkI = true; }
                if (kind <= 2 && !ductI) { let Ed = min(EdI, Eu); dmg += Ed * share * u.dmgK; cdmg += Ed * share * u.dmgK; }
                // 맞닿은 자리가 견디는 압력: 무거운 덩어리가 부딪치면 몸 전체의 충격량 J = (1+e)·μ·v 가 맞닿은 입자 몇 개(nC)로 지나간다.
                // 한 입자가 한 세부단계에 버틸 수 있는 충격량은 강도 R × 단면 1칸² × 시간이니, 넘치면 약한 쪽 입자가 짓눌려 부서지고
                // 지나가는 충격량도 그만큼으로 줄어 무거운 쪽은 계속 파고든다 (짓누르는 저항 = R × 맞닿은 넓이).
                // 탄성 한계 속도(velEl)보다 느리면 맞닿은 자리가 탄성으로 버틴다 (떨어진 돌 바닥면, 바닥에 놓인 물체는 그대로).
                // (예전에는 에너지 식만 있어 환산 질량을 입자 8개로 묶었고, 24 kg 강철 공이 50 m/s로 고정된 머리를 쳐도 피부 두 칸만 다치고 공이 그 자리에 멈췄다)
                if (kind <= 2 && kj <= 2 && !fixedMat && (u32(u.pad2) & 33554432u) == 0u) {
                  let nAll = (u32(u.pad2) & 4096u) == 0u && (u32(u.pad2) & 1048576u) == 0u;
                  var nCi = 1.0; if (inBody) { nCi = select(nCg(grp), nCt(grp), nAll); }
                  var nCj = 1.0; if (jBody) { nCj = select(nCg(Rj.x), nCt(Rj.x), nAll); }
                  // 짓누르는 쪽(부수는 상대)이 맞닿은 입자 하나당 떠받치는 질량이 큰 무거운 둔기일 때만 (쌍 양쪽이 같은 판단: 상대 쪽 계산에서는 나와 상대가 바뀐다)
                  // 고정된 표적은 예외: 짓눌리지 않으면 벽 접촉 평균이 몸 전체를 한 번에 세워 700 m/s 강철 막대가 고정된 머리 피부에서 그대로 멈췄다
                  let rI = Mi / (mass * nCi) > CRUSH_NPC || pinj || (u32(u.pad2) & 16777216u) != 0u;
                  let rJ = Mj / (mjm * nCj) > CRUSH_NPC || pinned || (u32(u.pad2) & 16777216u) != 0u;
                  let Jc = (1.0 + eE) * (-vn) * mu / max(nCi, nCj);
                  let jS = CELL_M * CELL_M * (dt / (60.0 * u.sub)) / 1e-3 / (CELL_M * 60.0 * u.sub) * 1e9;   // 강도 1 GPa가 한 칸·한 세부단계에 버티는 충격량
                  let canI = !ductI && !infinite && m0.z < 1e5 && -vn > velEl(mat);
                  let canJ = !ductJ && n0.z < 1e5 && MT(mj, 7).y < 0.5;
                  // 짓눌려 밀려나는 쪽이 버티는 압력 = 강도 R + 밀려나는 질량의 관성 ½ρv² (테이트 식의 표적 쪽과 같은 뜻, GPa).
                  // 관성 몫이 없으면 빠른 탄은 무른 조직(뇌 강도 아주 작음)을 거의 공짜로 짓눌러 지나가, 납탄이 두개골+뇌 40칸을 140 m/s로 뚫었다 (main은 멈춤)
                  let vms = -vn * CELL_M * 60.0 * u.sub; let qK = 0.5 * vms * vms * 1e-6;
                  let JRi = max(MT(mat, 5).x + MT(mat, 0).y * qK, 1e-4) * jS; let JRj = max(MT(mj, 5).x + MT(mj, 0).y * qK, 1e-4) * jS;
                  // 짓눌리는 입자를 상대가 반 칸 넘게 파고들었으면 이미 으깨진 것: 바로 부서진다. 견딤 상한만 받은 덩어리는 멀쩡한 입자 속으로 겹쳐 들어가고,
                  // 그 겹침 스프링이 멈출 때 한꺼번에 풀려 공이 거꾸로 튀었다
                  // 조직을 짓눌러 부수는 것도 그런 둔기만: 작은 탄이 걸면 맞닿은 근육이 줄줄이 부서져 굴이 넓어지고 납탄이 고정 근육 80칸을 140 m/s로 뚫었다
                  if (canI && Jc > JRi && rJ && (u32(u.pad2) & 32u) == 0u) { var dP = max(m0.z, 1.0) * min(Jc / JRi - 1.0, 4.0) / max(dt, 1e-3);
                    if (delta > 0.5 && (u32(u.pad2) & 16777216u) == 0u) { dP = max(dP, (max(hp, 0.0) + 1.0) / max(dt, 1e-3)); } dmg += dP; cdmg += dP;
                    let cS = CELL_M * 60.0 * u.sub; crushW = JRi * 1e-3 * cS * (-vn) * cS; }
                  var JRw = 1e30; if (canI && Jc > JRi && rJ) { JRw = JRi; } if (canJ && -vn > velEl(mj) && Jc > JRj && rI) { JRw = min(JRw, JRj); }
                  // 견딤 상한으로 충격량을 줄이는 건 맞닿은 입자 하나가 제 몫으로 떠받치는 질량이 큰(입자 CRUSH_NPC개 넘게) 둔기만: 작은 탄은 armor.wgsl 테이트 저항과 부서진 조각 장부가 저항을 맡는다.
                  // 작은 탄에도 걸면 맞닿은 조직이 부서지며 저항이 강도 몫으로만 줄어, 납탄이 두개골+뇌 40칸을 130~160 m/s로 뚫었다 (main은 멈춤)
                  if (JRw < 1e29 && (u32(u.pad2) & 64u) == 0u) { crushJ = JRw * select(nCi, 1.0, (u32(u.pad2) & 4096u) == 0u); }
                }
                // 연성 금속이 맞은 자리에서 받는 충격열은 입자끼리의 환산 질량으로 센다 (덩어리 전체 질량으로 세면 실제 잃은 운동 에너지보다 커진다)
                // 연성 금속이 낀 충돌은 금속끼리든 유리·돌·벽 같은 단단한 것과든 입자 둘의 환산 질량으로만 센다 (덩어리 질량으로 세면 바닥에 떨어진 강철이 수백 도로 달아올랐다).
                // 살·젤처럼 무른 것을 지나는 탄은 여기서 데우지 않는다: 그 열은 armor.wgsl 테이트 식이 구멍 쪽에 준다
                // LED_PHEAT(시험): 낱개↔덩어리 장부 쌍(아래 gImpB)은 그 쌍이 실제로 지운 운동 −(ΔK낱개+ΔK덩어리)을 낱개 쪽 열로 (이동 단계에서). 그 쌍의 ½μv² 반씩 열은 양쪽 다 뺀다.
                // 입자 둘 환산 질량 반씩이면 덩어리(무거움)에 막힌 낱개가 잃는 ½mv²의 약 1/4만 열이 됐다 (납 350 → 고정 강철: 그 쌍 지운 운동 30.3 kJ 중 5.4 kJ)
                let ledPair = LED_PHEAT && !pinj && kind <= 2 && kj <= 2 && (!(ductM(mat) && ductM(mj)) || (DUCT_LED && -vn * CELL_M * 60.0 * u.sub < DUCT_LED_V)) && ((jBody && !inBody) || (inBody && Rj.x < 0.5 && (flj & F_PIN) == 0));
                pairEx = false;
                if (ductI || ductJ) { edDB = true;
                  // 실제 단위: 이 충돌이 지우는 운동 에너지 ½·μ·v²·(1−e²) (μ = 충격량에 쓰는 환산 질량, 덩어리면 덩어리 몫)를 J로 바꿔 둘이 반씩 열로 받는다.
                  // 항복 상한에 걸린 충돌은 실제로 준 충격량 J만큼만: J·v − J²/2μ (아래 덩어리 경로에서 따로 더한다)
                  // 덩어리끼리 부딪쳐도 한 입자가 받는 열은 맞닿은 두 입자의 환산 질량으로만 센다 (덩어리 질량으로 세면 맞닿은 입자 수만큼 겹쳐 세어 가만히 놓인 강철이 달아올랐다).
                  // 덩어리 전체가 잃는 몫은 shape.wgsl이 강체 맞춤에서 센다
                  let vm = vn * CELL_M * 60.0 * u.sub; let muK = mass * mjm / max(mass + mjm, 1e-4) * 1e-3;
                  // MUSH_DUCT: 버섯처럼 퍼져 덩어리에서 빠진 무른 탄 입자(F_MUSH)가 고정 판에 눌리거나 퍼진 것끼리 부딪힐 때도 쌍 열을 정확히 (없으면 슬로 열/처음 KE 납 350 0.63, 구리 600 0.69)
                  let exP = COLL_EX && fastHit && ((jBody && (COLL_EX_ANY || (COLL_EX_OWN && mj == mat) || dot(Pj.zw, Pj.zw - P.zw) > 0.5 * dot(Pj.zw - P.zw, Pj.zw - P.zw))) || (pinj && (COLL_EX_PIN || (COLL_EX_PV > 0.0 && -vm > COLL_EX_PV) || (MUSH_DUCT && ductI && !inBody && ((fl & F_MUSH) != 0 || 1.5 * MT(mat, 1).x < MT(mj, 1).x)))) || (!jBody && !pinj && (COLL_EX_LL || (MUSH_DUCT && ((fl & F_MUSH) != 0 || (flj & F_MUSH) != 0))))) && kind <= 2 && kj <= 2 && ((m5.w >= 0.69 && MT(mj, 5).w >= 0.69) || (ductI && !ductJ && pinj)) && (u32(u.pad2) & 4u) == 0u;
                  // COLL_EX_SOFT: 풀린 금속 조각이 무른 조직(금속 아님, 단단하지 않음)을 칠 때도 실제 충격량으로 (조직 쪽은 이 쌍에 열을 안 센다). 뭉개진 납 조각이 뇌를 지날 때 잃는 운동 에너지가 열 없이 사라졌다
                  let exS = COLL_EX_SOFT && fastHit && ductI && !inBody && !pinj && kind <= 2 && kj <= 2 && ((MT(mj, 5).w < 0.69 && MT(mj, 5).x < 0.19 * MT(mat, 5).x) || (COLL_EX_HARD && !ductJ && (jBody || COLL_EX_HARDL))) && (u32(u.pad2) & 4u) == 0u;
                  pairEx = exP || exS; if (exP) { exPair = true; } else if (exS) { exPair = true; exSoft = true; }
                  else if (kind <= 2 && kj <= 2 && m5.w >= 0.69 && MT(mj, 5).w >= 0.69 && vm * vm > 25.0 && (u32(u.pad2) & 4u) == 0u && !ledPair && !mhP && !mhB) { let hq = 0.25 * muK * vm * vm * (1.0 - eE * eE) / max(Ci, 0.1); let oneS = COLL_DTE || (COLL_FDTE && fastHit); if (oneS) { dTe += hq; } else { dT += hq; } edAdd(select(27u, 25u, inBody || jBody), hq * Ci * select(dt, 1.0, oneS)); }
                    // COLL_FDTE: 빠른 충돌(fastHit)은 속도 충격량으로 한 세부 단계에 서므로 그 열은 한 번 생기는 열(dTe)이다. dT로 두면 T += dT·dt에서
                  // 슬로(dt 0.1)일 때 열이 10분의 1로 줄었다(실시간은 dt=1이라 같음). 느리게 맞닿아 여러 단계 이어지는 용수철 접촉은 그대로 dT. 시험 스위치 COLL_FDTE=1(기본 끔): 쪼갠 세부 단계마다 fastHit이 이어져 겹쳐 세면 실시간 400 강철막대가 1.38로 에너지가 생겼다
                  // 덩어리 밖 연성 금속 낱개가 벽·고정 입자(비연성)에 부딪힌 쌍: 벽은 안 데워지니 지운 ½μv²(1−e²)를 내가 다 받는다 (예전엔 열 없이 사라짐, WALL_KE=0이면 끔)
                  else if (WALL_KE && ductI && !ductJ && !inBody && pinj && kind <= 2 && vm * vm > 25.0) { let hq = 0.5 * muK * vm * vm * (1.0 - eE * eE) / max(Ci, 0.1); let oneS = COLL_DTE || (COLL_FDTE && fastHit); if (oneS) { dTe += hq; } else { dT += hq; } edAdd(28u, hq * Ci * select(dt, 1.0, oneS)); }
                } else if (kind <= 2 && kj <= 2 && (u32(u.pad2) & 67108864u) == 0u) {
                  // 실제 단위: 두 입자의 환산 질량으로 이 충돌이 지우는 운동 에너지 ½·μ·v²·(1−e²)를 J로 (깨며 지나가면 깬 몫 Eu/Ef만), 약한 쪽이 더 받게 share로 나눈다.
                  // 짓누르는 일은 아래 짓누르는 덩어리 쪽이 실제로 준 충격량으로 센다. 한 번에 생기는 열이라 dt를 곱하지 않는다(dTe).
                  // (예전 Eu·heatK 식은 단위가 없어 강철 공이 머리를 짓누를 때 열이 잃은 운동 에너지의 2~5배였다)
                  let vm = vn * CELL_M * 60.0 * u.sub; let muK = mass * mjm / max(mass + mjm, 1e-4) * 1e-3;
                  let Eph = 0.5 * muK * vm * vm * (1.0 - eE * eE) * min(Eu / max(Ef, 1e-12), 1.0);
                  // 짓눌리는 쌍은 멈추지 않고 버티는 충격량만 주고받으니 그 일(아래 짓누르는 열)만 센다: 여기서 또 세면 맞닿아 파고드는 동안 세부단계마다 ½μv²가 쌓였다
                  // 덩어리끼리(또는 덩어리와 벽) 맞닿은 쌍은 실제로 덩어리에 걸린 충격량으로 아래에서 센다(ebH): 입자 둘의 ½μv²를 세부단계·쌍마다 세면
                  // 덩어리가 천천히 서는 동안 계속 쌓여 열이 잃은 운동 에너지의 2~3배가 됐다
                  let bodyPair = inBody && (jBody || pinj) && !ductM(mat) && !ductM(mj) && (u32(u.pad2) & 8192u) == 0u;
                  if ((crushJ < 0.0 || (u32(u.pad2) & 8192u) != 0u) && !bodyPair && !mhP) { dTe += Eph * share / max(Ci, 0.1); edAdd(53u, Eph * share); if (EDIAG && ED_SHP) { edAdd(83u, Eph * share); } }
                } else if (kind <= 2 && kj <= 2) { dT += Eu * u.heatK * share / max(mass, 0.05); if (EDIAG && ED_SHP) { edAdd(83u, Eu * u.heatK * share / max(mass, 0.05) * Ci * dt); } }   // 액체·기체는 부딪혀서 데워지지 않게
              }
              // 깨뜨리며 지나가도 깨진 입자를 제 속도까지는 밀어야 한다(완전 비탄성 이상, 깨진 질량이 사라지지 않으니 운동량을 나눠야 한다).
              // 아니면 깨는 일만 잃고 겹쳐 지나가서, 떨어진 납 조각이 뇌를 거의 안 느려지고 가시처럼 뚫고, 납탄이 고정 안 된 세라믹을 멀쩡한 채로 통과했다
              if (fastHit) {
                var dvn = -(1.0 + eE) * vn;
                if (brk || (brkI && !pinned)) { dvn = -(vn + sqrt(max(vn * vn - 2.0 * Eu / mu, 0.0))); if ((grp < 0.5 || Rj.x < 0.5 || broken || (flj & F_BROKEN) != 0) && kind == 1 && kj == 1 && (u32(u.pad2) & 262144u) == 0u) { dvn = max(dvn, -vn); } }
                dvn = max(dvn, 0.0);
                // ERODE: 덩어리(탄 뒤쪽)가 제 앞에서 짓눌려 풀린 금속을 칠 때 한 쌍이 한 단계에 주고받는 충격량은 무른 쪽 항복까지만:
                // 뒤쪽은 항복 응력으로만 느려지고(테이트), 못 준 몫은 겹침이 되어 뒤쪽 입자가 다음에 항복해 풀린다
                if (ERODE && jBody && mj == mat && m1.x < ERODE_Y && ductM(mat) && -vn * CELL_M * 60.0 * u.sub > DUCT_VHIT) { let sY = DUCT_RGPA * 1e9 * min(m1.x, MT(mj, 1).x) / 0.27; let dpY = sY * CELL_M * CELL_M * (dt / (60.0 * u.sub)) / 1e-3 / (CELL_M * 60.0 * u.sub); dvn = min(dvn, dpY / max(mu, 1e-6)); }
                gImp += -n * dvn * mu / max(mass, 1e-4); gImpN += 1.0;
                // COLL_EX: 이 쌍이 지운 운동 에너지를 실제로 준 충격량으로 센다. 상대가 낱개면 상대도 같은 쌍을 제 쪽에서 세니 상대 속도 몫은 반씩,
                // 덩어리(장부로 받음)·고정이면 내가 다 센다, 장부를 못 받는 빠른 덩어리면 상대 쪽 일은 없다 (아래에서 평균·상한 뒤 −½|Δv|² 빼고 열로)
                if (ED_K3 && dvn > 0.0) { k3c = select(select(select(select(5u, 1u, molJ), 2u, kj <= 2 && ductM(mj) && !jBody && !pinj), 3u, jBody), select(6u, 4u, ductM(mj)), pinj); }
                if (EDIAG && !ED_K3 && !exPair && !inBody && metalLike2(mat, aux)) { let g = -n * dvn * mu / max(mass, 1e-4); let cS = CELL_M * 60.0 * u.sub; let bh = dot(Pj.zw, Pj.zw - P.zw) > 0.5 * dot(Pj.zw - P.zw, Pj.zw - P.zw); edAdd(select(select(79u, 78u, jBody), select(77u, 76u, !ductM(mj)), jBody && !bh || !edDB), -dot(g, P.zw) * mass * 1e-3 * cS * cS); }
                // MOLT_HEAT: 녹은 금속이 고체에 빠르게 부딪힌 쌍(MOLTEN_HIT)도 COLL_EX처럼 실제 충격량으로 센다. 벽·덩어리 상대면 녹은 쪽이 다, 낱개 고체 상대면 양쪽이 반씩(고체 쪽도 이 쌍은 다른 갈래에서 열을 안 센다)
                if (mhP && !exPair) { let g = -n * dvn * mu / max(mass, 1e-4); gD += g; if (pinj) { gW += dot(g, -P.zw); } else if (jBody) { gW += dot(g, Pj.zw - P.zw); } else { gW += 0.5 * dot(g, Pj.zw - P.zw); } }
                if (exPair) { let g = -n * dvn * mu / max(mass, 1e-4); gD += g;
                  let ledg = jBody && !pinj && (!(ductM(mat) && ductM(mj)) || (DUCT_LED && -vn * CELL_M * 60.0 * u.sub < DUCT_LED_V) || ((flj & F_LSM) != 0 && PLATE_MPM && (u32(u.pad2) & 1048576u) == 0u));
                  if (exSoft) { gW += dot(g, Pj.zw - P.zw); if (!jBody) { gM += dot(g, g) / max(mjm, 1e-4); } } else if (!jBody && !pinj) { gW += 0.5 * dot(g, Pj.zw - P.zw); } else if (ledg || pinj) { gW += dot(g, select(Pj.zw, vec2<f32>(0.0), pinj) - P.zw); } else { gW += dot(g, -P.zw); } }
                // FAST_FRIC: 빠른 충돌의 법선 충격량에는 쿨롱 마찰 충격량(≤ FAST_MU × 법선, 미끄럼을 멈추는 데까지)이 따른다. 예전엔 마찰이 겹침 용수철 힘에만 걸려
                // 1367 m/s 녹은 텅스텐이 고정 장갑에 비스듬히 맞으면 접선 속도 244 m/s를 그대로 들고 미끄러지다 다음 면에 맞아 −100 m/s로 거꾸로 날았다. 지운 미끄럼 에너지는 열로
                // 고정 입자(벽·고정 장갑)와의 쌍만: 상대 몫 장부가 필요 없고 비용이 작다 (FAST_FRIC_ALL=1이면 모든 빠른 충돌)
                var fdv = vec2<f32>(0.0);
                if (FAST_FRIC && (pinj || FAST_FRIC_ALL) && vtl > 1e-6 && dvn > 0.0) { let dl = min(FAST_MU * dvn, vtl); fdv = vt / vtl * dl * mu / max(mass, 1e-4); gImp += fdv; fQ += select(0.5, 1.0, pinj || jBody) * mu * (vtl * dl - 0.5 * dl * dl); }
                // 연성 금속끼리도 장부로 낸다(DUCT_LED). 단 맞닿는 속도 DUCT_LED_V(500 m/s) 넘는 탄도 관통은 armor 테이트 저항이 맡으니 예전대로(같이 세면 1700 m/s 텅스텐 막대가 판 조각에 30% 더 느려졌다).
                // 빼면 덩어리 쪽이 쌍 충격량을 맞닿은 수로 나눈 평균만 받아, 납탄에서 풀린 납이 핀 없는 강철 상자를 칠 때
                // 탄이 잃은 운동량의 절반 가까이가 사라졌다. 덩어리는 낱개 입자가 실제로 받은 만큼(평균·상한 뒤)만 받는다
                // 덩어리 입자에 맞은 낱개 입자: 실제로 받은 만큼(아래 평균·상한 뒤) 장부로 그 덩어리에 달아 둔다 (덩어리 쪽은 이 쌍을 dp로 따로 세지 않는다)
                if (jBody && !pinj && (!(ductM(mat) && ductM(mj)) || (DUCT_LED && -vn * CELL_M * 60.0 * u.sub < DUCT_LED_V) || ((flj & F_LSM) != 0 && PLATE_MPM && (u32(u.pad2) & 1048576u) == 0u))) { let gi = -n * dvn * mu / max(mass, 1e-4) + select(vec2<f32>(0.0), fdv, FAST_FRIC_ALL); gImpB += gi; if (!pairEx) { gImpBn += gi; } if (dot(gi, gi) > gBm) { gBm = dot(gi, gi); gB = j; } }
              }
              if (inBody) {
                var dvn = -(1.0 + eE) * vn;
                if (brk || (brkI && !pinned)) { dvn = -(vn + sqrt(max(vn * vn - 2.0 * Eu / mu, 0.0))); if ((grp < 0.5 || Rj.x < 0.5 || broken || (flj & F_BROKEN) != 0) && kind == 1 && kj == 1 && (u32(u.pad2) & 262144u) == 0u) { dvn = max(dvn, -vn); } }
                dvn = max(dvn, 0.0);
                var dp = -n * dvn * mu;
                // 마찰 충격량: 미끄럼을 멈추는 데 드는 양은 접선 방향 유효 질량(회전 포함)으로 잰다. 법선 방향 질량(막대 끝이면 몸 전체)을 쓰면
                // 회전으로 가벼운 접선 방향에 너무 많이 줘서 접선 속도가 뒤집히고 돌며, 벽에 정면으로 부딪힌 막대가 옆으로 30 m/s 튕겨 나갔다
                if (vtl > 1e-6) { let tt = vt / vtl; let eit = select(mass, effMf(grp, mass, pos, tt, fl0), inBody); var muT = eit;
                  if (!(pinned || fixedMat || pinj)) { let ejt = select(mjm, effMf(Rj.x, mjm, Pj.xy, tt, flj), jBody); muT = eit * ejt / (eit + ejt); } else if (pinned || fixedMat) { muT = select(mjm, effMf(Rj.x, mjm, Pj.xy, tt, flj), jBody); }
                  dp += tt * min(vtl * muT, muf * dvn * mu); }
                // 짓눌린 쌍은 맞닿은 입자마다 따로 버티므로 평균하지 않고 더한다(아래 dpCr): 평균하면 강철 입자 하나가 조직 셋을 누를 때
                // 덩어리는 한 쌍 몫만 잃는데 짓누른 열은 셋 몫이 생겨 열이 잃은 운동 에너지의 몇 배가 됐다. 다 더해도 그 쌍들이 덩어리를 세우는 충격량은 넘지 않게
                var crushed = false;
                if (crushJ > 0.0) { let dl = length(dp); if (dl > crushJ) { dp *= crushJ / dl; crushed = true; dpCrMax = max(dpCrMax, dl); crV = max(crV, -vn); if (jBody) { crBoth = true; }
                    // CRUSH_HEAT (late-heat 브랜치 방식): 짓누르는 일(버틴 충격량 × 다가오는 속도)을 쌍마다 바로 ledH에. 끝까지 따로 들고 가는 LATE_HEAT는 데스크탑 phys +2.5 ms라 기본 끔.
                    // 두 쪽 다 덩어리면 각자 제 몫(항복 강도에 반비례, 무른 쪽이 더 받음). 상대가 고정·낱개면 상대 쪽은 이 쌍을 안 세니 내가 다 받는다(안 그러면 그 몫이 사라져 막대 열 −6%)
                    // CRUSH_NOLL: 상대가 낱개이고 빠르게(fastHit 문턱 넘게) 맞으면 그 낱개가 COLL_EX로 실제 충격량 열을 이미 센다: 여기서 또 세면 구리 350 → 고정 강철 열 1.30배(CRUSH_LL=1이면 예전)
                    if (CRUSH_HEAT && (CRUSH_LL || jBody || pinj || !COLL_EX || -vn <= 0.3) && (u32(u.pad2) & (33554432u | 4096u | 1u)) == 0u) { let cS = CELL_M * 60.0 * u.sub; let yI = max(m1.x, 1e-3); let yJ = max(n1.x, 1e-3); ledH += crushJ * 1e-3 * cS * (-vn) * cS * select(select(1.0, 0.5, jBody), select(1.0, yJ / (yI + yJ), jBody || CRUSH_YSPLIT_ALL), CRUSH_YSPLIT); } } }
                // 연성 금속: 맞닿은 한 칸이 한 단계에 버틸 수 있는 충격량은 항복 응력 × 단면 × 시간까지다.
                // 그보다 세게 맞으면 그만큼만 덩어리에 전하고, 맞은 입자는 덩어리(강체)에서 빠져 소성 영역이 된다 (결합으로만 이웃과 이어져 밀리고 휘고 늘어남)
                if (ductI && !pinned) {
                  // 판 입자가 낀 쌍은 두 쪽이 같은 상한(무른 쪽 항복)으로 주고받는다: 판(강철) 쪽만 높은 상한으로 받으면 납탄이 잃은 것보다 판이 더 받아 운동량이 생겼다
                  // 연성 금속끼리는 언제나 무른 쪽 항복이 한 쌍의 상한이다 (납탄이 강철을 칠 때 강철 쪽만 제 항복까지 받으면 탄이 잃은 것보다 더 받고,
                  // 110 m/s 납 덩어리가 강철 벽을 풀어 차체가 위아래로 갈라졌다: 납이 낼 수 있는 압력은 강철 항복에 못 미친다)
                  // 상대가 무른 쪽이고 그 맞닿는 압력(½ρv² + 상대 항복, 닻 규칙과 같은 식)이 내 항복에 못 미치면 나는 풀리지 않는다
                  let vkP = -vn * CELL_M * 60.0 * u.sub * 1e-3;
                  let weakJ = MT(mj, 1).x < 0.5 * m1.x && 0.5 * n0.y * vkP * vkP + DUCT_RGPA * MT(mj, 1).x / 0.27 < DUCT_RGPA * m1.x / 0.27;
                  let lsmP = ductJ && ((((fl0 | flj) & F_LSM) != 0 && PLATE_MPM && (u32(u.pad2) & 16777216u) == 0u) || (weakJ && (u32(u.pad2) & 67108864u) == 0u));
                  let sY = DUCT_RGPA * 1e9 * select(m1.x, min(m1.x, MT(mj, 1).x), lsmP) / 0.27;
                  let dpY = sY * CELL_M * CELL_M * (dt / (60.0 * u.sub)) / 1e-3 / (CELL_M * 60.0 * u.sub);
                  // 탄도 충돌(맞닿는 속도 약 50 m/s 넘게)에서, 상대도 금속처럼 단단할 때만: 떨어지거나 굴러 부딪치는 보통 충돌은 강체로 받고,
                  // 살·물 같은 무른 것을 지날 때는 탄이 무너지지 않는다 (그 저항은 armor.wgsl 테이트 식이 정한다)
                  // YIELD_SURF(시험): 항복(덩어리 풀림) 판정의 맞닿는 속도를 쌍 법선 대신 상대 몸의 겉면 법선(상대 둘레 칸 점유로)으로 잰다.
                  // 입자 줄로 된 매끈한 벽(포신)을 미끄러질 때 비스듬한 이웃 쌍의 법선에 축 속도(600 m/s)가 30° 섞여 270~320 m/s로 재어져, 포탄 윗줄이 덩어리에서 풀렸다
                  let dl = length(dp); if (dl > dpY && (ductJ || (hardJ && u.pad1 < 0.5)) && -vn * CELL_M * 60.0 * u.sub > DUCT_VHIT) { dp *= dpY / dl; if ((Rj.x > 0.5 || pinj || ((YIELD_CHAIN || (ERODE && m1.x < ERODE_Y)) && Rj.x < 0.5 && ductJ && mj == mat)) && !(lsmP && MT(mj, 1).x < m1.x) && -vn * CELL_M * 60.0 * u.sub > YIELD_VHIT && (YIELD_SLIDE <= 0.0 || length(rv - n * vn) < -vn * YIELD_SLIDE)) { if (YIELD_SURF) { yC = true; if (dl > yDl) { yDl = dl; yRv = rv;
                    // 상대 몸(같은 덩어리 또는 고정 입자)의 겉면 법선: 상대가 결합으로 이어진 같은 몸 이웃 쪽의 반대
                    var sa = vec2<f32>(0.0); let jB0 = ld(j, 3); let jB1 = ld(j, 4);
                    for (var kb2 = 0; kb2 < 8; kb2++) {
                      let bf = select(jB1[kb2 % 4], jB0[kb2 % 4], kb2 < 4); if (bf < 0.5) { continue; } let jo = ri(bf) - 1; if (jo == i32(i)) { continue; }
                      let Ro = ld(jo, 2); let same = select((ri(Ro.y) & F_PIN) != 0, abs(Ro.x - Rj.x) < 0.5, Rj.x > 0.5); if (same) { sa += ld(jo, 0).xy - Pj.xy; } }
                    yN = -sa; } } else { yieldHit = true; } if (YIELD_DBG && !CRATER_SPLASH) { xfer[6 * XNP() + i32(i)] = vec4<f32>(f32(j) + 1.0, -vn * CELL_M * 60.0 * u.sub, length(rv - n * vn) * CELL_M * 60.0 * u.sub, f32(mj) + select(0.0, 1000.0, pinj) + select(0.0, 2000.0, Rj.x > 0.5)); } } }
                }
                // 낱개 입자가 빠르게 부딪친 쌍은 그 입자 쪽 장부(F_XFER2)로 낸다: 여기서 또 세면 두 번 센다.
                // 연성 금속끼리(강철 탄과 강철 판 조각)는 빼고 예전대로: 판 조각이 고정 판과 탄 사이에서 튀며 탄에 계속 달려 테이트 저항을 두 번 셌다
                let freeFast = (ledPh && !jBody && !pinj && (!(ductM(mat) && ductM(mj)) || (DUCT_LED && -vn * CELL_M * 60.0 * u.sub < DUCT_LED_V) || ((fl0 & F_LSM) != 0 && PLATE_MPM && (u32(u.pad2) & 1048576u) == 0u)) && kind <= 2 && kj <= 2 && vn < -0.3 && !sameGrp(grp, Rj.x) && n0.z < 1e5 && MT(mj, 7).y < 0.5)
                  || (REL_LED && ledPh && !jBody && !pinj && kj == 1 && (flj & F_BROKEN) == 0 && Rj.x < 0.5 && kind <= 2 && !sameGrp(grp, Rj.x) && n0.z < 1e5 && MT(mj, 7).y < 0.5 && vn < -u.restV);   // REL_LED: 위 낱개 쪽 relL과 같은 쌍
                // 판 입자가 강체 덩어리(탄)와 맞으면: 덩어리는 접촉 충격량 합을 접촉 입자 수로 나눠 받으니(강체 맞춤), 판 입자도 같은 수로 나눠 받아야
                // 주고받은 운동량이 같다 (안 나누면 판이 탄이 잃은 운동량의 접촉 수 배를 받아 에너지가 생겼다)
                if ((fl0 & F_LSM) != 0 && jBody && (flj & F_LSM) == 0 && PLATE_MPM && LSM_ONE && !freeFast) { oneP += dp; if (dot(dp, dp) > oneM) { oneM = dot(dp, dp); oneJ = j; } }
                else if ((fl0 & F_LSM) != 0 && jBody && (flj & F_LSM) == 0 && PLATE_MPM && !LSM_FULL) { dp /= max(textureLoad(tGS2, gTex(Rj.x), 0).w, 1.0); }
                // 낱개·조각(덩어리 아님, 고정 아님)과의 느린 쌍은 덩어리 쪽에서 속도 충격량을 주지 않는다: 조각 쪽은 용수철로만 받으니(빠른 쌍은 장부),
                // 여기서 dp를 더하면 덩어리만 잃고 조각은 못 받는다. 용수철 힘은 양쪽이 같게 받고 덩어리 쪽은 강체 맞춤의 Σmv로 들어간다.
                // (예전에는 이 dp가 맞닿은 수 nC를 부풀려 공과 맞닿아 받는 충격량까지 묽혔고, 짓눌리는 머리에서 운동량이 3프레임에 60% 사라져 공이 거꾸로 튀었다)
                let loneJ = NEW_EXJ && !bonded && -vn * CELL_M * 60.0 * u.sub < SLOW_EXJ;   // 나와 결합 안 된 조각과 천천히 맞닿은 쌍 (화면 끝 벽과 탄 사이에 낀 판 마개 조각)
                let exJ = !jBody && !pinj && ((flj & F_BROKEN) != 0 || kj != 1 || loneJ) && (!(ductM(mat) && ductM(mj)) || loneJ) && (u32(u.pad2) & 4096u) == 0u;   // 덩어리에서 풀린 연성 금속(소성 영역)은 결합으로 이어져 있어 예전대로
                // 덩어리 쌍이 지운 운동 에너지: 실제로 걸린 충격량 J(덩어리 추정 ÷ 접촉 수)로 J·v − J²/2μ (완전 비탄성이면 ½μv²(1−e²)). 둘 다 덩어리면 반씩
                if (!crushed && !freeFast && !exJ && kind <= 2 && kj <= 2 && ((!ductM(mat) && !ductM(mj)) || (LSM_EBH && PLATE_MPM && ((fl0 | flj) & F_LSM) != 0)) && (u32(u.pad2) & 8192u) == 0u && vn < -ithr) {
                  let cS = CELL_M * 60.0 * u.sub; let Jn = dvn * mu / nCg(grp) * 1e-3 * cS;
                  let vv = -vn * cS; let muS = mu * 1e-3;
                  ebH += max(Jn * vv - Jn * Jn / (2.0 * max(muS, 1e-9)), 0.0) * select(0.5, 1.0, pinj);
                }
                // 벽·고정 입자와의 쌍은 따로 평균한다(dpW, 덩어리별 벽 접촉 수로 나눔): 같이 평균하면 바닥에도 닿은 머리는 바닥 접촉까지 접촉 수에 들어가
                // 공과 주고받는 몫이 묽어져, 공만 다 받아 위로 튀거나 운동량이 새었다
                // 강체 탄 입자가 판 입자와 맞으면: 판 입자는 쌍 충격량 ÷ 덩어리 접촉 수를 받으니, 탄 입자도 쌍마다 합으로 내야 주고받은 운동량이 같다 (판 휨 dpL)
                if (!freeFast && (flj & F_LSM) != 0 && (fl0 & F_LSM) == 0 && PLATE_MPM && (u32(u.pad2) & 33554432u) == 0u) { if (!(LSM_ONE && jBody)) { dpL += dp; } }
                // 판 입자와 낱개(덩어리 아님) 입자의 느린 쌍은 판 쪽 dp로 세지 않는다(LSM_NOLOOSE): 낱개 쪽이 장부(gImpB)로 판 입자에 이미 달아 두어 두 번 셌다
                // (판 계산을 phys 속도로 시작한 뒤 핀 없는 상자 납 350 운동량 +40% → +8%)
                else if ((fl0 & F_LSM) != 0 && PLATE_MPM) { if (!freeFast && !(LSM_NOLOOSE && !jBody && !pinj)) { dpSum += dp; dpN += 1.0; } }
                else if (exJ) { } else if (crushed && !freeFast) { dpCr += dp; } else if (!freeFast) {
                  if (pinj && (u32(u.pad2) & 4096u) == 0u) { dpSumW += dp; dpNW += 1.0; } else { dpSum += dp; dpN += 1.0; } }
              }
            }
          }
          // 열
          // 한 쌍이 주고받는 열 q = k·ΔT 가 양쪽에 같다: 내 온도 변화 = q / C_i. 같은 열용량이면 예전 식과 같다
          // 기체가 낀 접촉은 더 느리게: 실제 기체 열전도율(증기 0.025~0.08 W/m·K)은 물(0.6)·돌(2)의 1/10~1/30 (레이든프로스트 증기막이 단열하는 까닭). 0.15였을 때는 용암에 닿은 증기가 한 프레임 안에 500°C를 넘었다
          // 막 끓음(라이덴프로스트): 물 종류가 300°C 넘는 것에 닿으면 사이에 증기막이 생겨 열이 훨씬 느리게 간다 (막 끓음 열전달은 핵 끓음의 수십 분의 1).
          // 양쪽이 같은 조건으로 보므로 주고받는 열은 같다. 이게 없으면 한 세부단계에 물이 수백 도를 받아 증기가 수백 °C로 태어난다
          // 서로 밀지 않고 스쳐 지나가는 쌍(파고드는 탄과 구멍 속 조각·분출물)은 열도 주고받지 않는다: 닿지 않았으니
          let film = (boilW(mat) > 0.0 && Qj.y > 300.0) || (boilW(mj) > 0.0 && T > 300.0);
          var wq = min(m1.y, n1.y) * clamp(1.6 - r, 0.0, 1.0) * select(1.0, 0.05, kind == 4 || kj == 4) * select(1.0, 0.08, film);
          // 불꽃(뜨거운 연소 기체)이 닿은 면을 데우는 것은 대류·복사라 고체 쪽 열전도율(나무는 아주 낮다)에 묶이지 않는다
          if (mat == M_FIRE || mj == M_FIRE) { wq = 0.0027 * clamp(1.6 - r, 0.0, 1.0); }
          if (penI) { wq = 0.0; }
          var fq = 1.0;
          if (!resI && !(kj == 5 || MT(mj, 5).y > -9000.0)) { let Cj = heatC(mj, kj, n0.y, Qj.w); fq = 2.0 * Cj / (Ci + Cj);
            // 고체끼리는 실제 열전도율로: 두 칸 사이 열 흐름 = k·L·ΔT (k는 두 재질의 조화 평균), 세부 단계 dt=1 = 1/(60·sub)초.
            // 예전 값은 강철이 실제보다 약 2600배 빨리 식어, 관통 구멍 가장자리가 800°C에서 실제 시간 8 ms 만에 400°C 아래로 식었다 (액체·기체는 대류를 대신해 예전처럼)
            let kA = realK(mat); let kB = realK(mj);
            if (kind <= 2 && kj <= 2 && kA > 0.0 && kB > 0.0 && wq > 0.0 && SOLID_COND) {
              let kE = 2.0 * kA * kB / (kA + kB); wq = kE * CELL_M / (60.0 * max(u.sub, 1.0)) * (Ci + Cj) / (2.0 * Ci * Cj) * clamp(1.6 - r, 0.0, 1.0);
            } }
          // BIO_BURN: 타는 입자의 불길(복사·대류)이 맞닿은 인체 조직을 데운다. 고체 속 전도(살 0.5 W/m·K)만으로는 불이 옆 칸으로 못 번져
          // 피부·근육은 불이 닿은 겉 몇 칸만 잠깐 타고 꺼졌다. 쌍의 열 전달 BIO_FLAME_G(W/K)는 양쪽이 같은 조건으로 보므로 주고받는 열이 같다
          if (BIO_BURN && wq > 0.0 && !resI && kind <= 2 && kj <= 2 && mat != M_FIRE && mj != M_FIRE && (((flj & F_BURN) != 0 && bio) || ((fl0 & F_BURN) != 0 && isBio(mj)))) {
            let Cb = heatC(mj, kj, n0.y, Qj.w);
            wq = max(wq, BIO_FLAME_G / (60.0 * max(u.sub, 1.0)) * (Ci + Cb) / (2.0 * Ci * Cb) * clamp(1.6 - r, 0.0, 1.0));
          }
          // 쌍마다 같은 상한(양쪽이 같은 값을 쓴다): 입자마다 따로 줄이면(아래 condK 상한) 이웃이 많은 쪽만 덜 주고받아 열이 생겼다 (끼인 탄 둘레가 계속 달아오름)
          wq = min(wq, COND_WQ / dt);
          if ((u32(u.pad2) & 128u) != 0u) { wq = 0.0; }
          condT += wq * fq * (Qj.y - T); condK += wq * fq;
          // 전기
          if (Rj.z >= 16.5 && MT(mj, 3).w > 0.5 && r < 1.4) { if (m3.w > 0.5) { elecHit = true; } sparkNear = true; }
          // 액체끼리 같이 흐름
          if (kind == 3 && kj == 3 && r < 1.4) { liqN += 1.0; liqV += Pj.zw; if (r > 1.0 && !LQF) { acc += normalize(d) * 0.0002 * (1.4 - r); } }
          // 반응
          if (mj == M_VOID && !fixedMat && !infinite) { die = true; }
          if (mat == M_CLONE && aux < 0.5 && mj != M_CLONE && mj != M_WALL && mj != M_VOID && MT(mj, 7).y < 0.5) { aux = f32(mj); }
          if (mat == M_SALT && mj == M_WATER && h1(fi + f32(u.step)) < 0.004 * dt) { newMat = M_BRINE; }
          if (mat == M_FIRE && (mj == M_WATER || mj == M_BRINE || mj == M_SNOW || mj == M_ICE)) { newMat = M_STEAM; }
          let n10 = MT(mj, 10); let n11 = MT(mj, 11);
          if (n10.w > 0.0 && m10.w <= 0.0 && !(wrE >= 0.3 && mj == M_EL_CL) && mat != M_SALT && mat != M_GLASS && mat != M_SHARD && !infinite && kind <= 2) {
            hp -= (0.08 + 6.0 / max(HD, 1.0)) * n10.w * dt; if (hp <= 0.0 && h1(fi + 2.0) < 0.5) { die = true; }
          }
          if (m10.w > 0.0 && n10.w <= 0.0 && kj <= 2 && mj != M_GLASS && mj != M_SHARD && n0.z < 1e5) { aux += 0.02 * dt; }
          if (bio && n11.x > 0.0 && r < 1.4) { dmg += n11.x * 0.003; }
          if (wrE > 0.0 && (mj == M_WATER || mj == M_BRINE || mj == M_ICE || mj == M_SNOW || mj == M_BLOOD) && r < 1.4) {
            dT += wrE * 0.25; if (wrE >= 0.5 && h1(fi + f32(u.step) * 0.91) < wrE * wrE * 0.004 * dt) { wreact = true; }
          }
          var wrJ = n10.y; if (mj == M_MOLTEN && Qj.w > 0.5 && Qj.w < 999.0) { wrJ = MT(ri(Qj.w), 10).y; }
          if ((mat == M_WATER || mat == M_BRINE) && wrJ > 0.0 && r < 1.4 && h1(fi + f32(u.step) * 1.7) < wrJ * 0.003 * dt) { newMat = M_EL_H; }
          if (wrE >= 0.3 && mj == M_EL_CL && h1(fi + f32(u.step) * 0.53) < 0.03 * dt) { newMat = M_SALT; dT += 40.0; }
          if (mat == M_EL_CL && wrJ >= 0.3 && h1(fi + f32(u.step) * 0.57) < 0.03 * dt) { die = true; }
          if (m10.w > 0.0 && wrJ >= 0.3 && mat == M_EL_CL) { aux -= 0.02 * dt; }
          if (mat == M_EL_O && (mj == M_FIRE || (flj & F_BURN) != 0) && h1(fi + f32(u.step) * 0.31) < 0.02 * dt) { newMat = M_FIRE; T = max(T, 1200.0); }
          if (mj == M_EL_O) { oxNear = true; }
          if (kj == 3 && r < 1.4) { wetNear = true; }
          if (r < 1.4 && (mj == M_FIRE || (flj & F_BURN) != 0)) { flameNear = true; }
          if (pgScene && r < 1.6 && mj == M_PGAS && Qj.y > 300.0) { flameNear = true; pgNb = max(pgNb, ld(j, 5).w); }
          if (mat == M_ALUM && mj == M_MOLTEN && abs(Qj.w - f32(M_EL_GA)) < 0.5 && !broken) { dmg += 0.02; }
          if (mat == M_WATER && mj == M_SALT && h1(fi + f32(u.step) * 1.3) < 0.002 * dt) { newMat = M_BRINE; }
          if (mat == M_CRYO && kj <= 3) { dT -= 2.0; }
          // 본드 후보
          if (solid && kj == 1 && (flj & F_BROKEN) == 0 && !bonded && r < 1.5 && r > 0.3) {
            let sameG = abs(Rj.x - grp) < 0.5 && grp > 0.5;
            let fI = (fl0 & F_FRESH) != 0; let fJ = (flj & F_FRESH) != 0;
            let wI = (fl0 & F_WELD) != 0; let wJ = (flj & F_WELD) != 0;
            let uI = (fl0 & F_FUSE) != 0; let uJ = (flj & F_FUSE) != 0;
            if ((sameG && (fI || fJ)) || (wI && wJ) || (mj == mat && (uI || uJ))) {
              let k = oct(d); if (r < candD[k]) { candD[k] = r; cand[k] = jj; }
            }
          }
        }
      }
    }
  }
  if (swapN > 0.0) { let sl = length(swapA); let cap = abs(u.grav) * 40.0; acc += swapA * min(1.0, cap / max(sl, 1e-9)); if (PHYS_SPLIT) { accDE += swapA * min(1.0, cap / max(sl, 1e-9)); } }
  // 화면 가장자리 = 고정된 벽 입자와 똑같은 접촉. 강체는 충격량(dp)으로 받아 덩어리 전체가 함께 튕긴다 (벽 접촉 통로: 물러나는 중이면 shape가 줄인다)
  // (예전에는 가장자리에 닿은 입자만 따로 멈춰서 덩어리가 반으로 갈라져 양쪽 구석으로 날아갔다)
  if (u.edge == 0 && !frozen && !pinned && !fixedMat) {
    for (var e = 0; e < 4; e++) {
      var n = vec2<f32>(0.0); var dist = 0.0;
      if (e == 0) { n = vec2<f32>(-1.0, 0.0); dist = pos.x; } else if (e == 1) { n = vec2<f32>(1.0, 0.0); dist = f32(W) - pos.x; }
      else if (e == 2) { n = vec2<f32>(0.0, -1.0); dist = pos.y; } else { n = vec2<f32>(0.0, 1.0); dist = f32(H) - pos.y; }
      if (dist >= 0.5) { continue; }
      let delta = 0.5 - dist; let vn = dot(-vel, n);  // 벽 쪽으로 가면 음수
      var e2 = m1.z * 0.5; if ((u32(u.pad2) & 1073741824u) == 0u && -dot(-vel, n) > velEl(mat)) { e2 *= velEl(mat) / -dot(-vel, n); }   // 탄성 한계 넘는 충돌은 덜 튄다 (입자끼리와 같음)
      var cdm = select(u.cd, u.cdb, inBody) * (1.0 - e2);
      var fn_ = u.kc * delta - select(0.0, cdm * vn, vn < 0.0);
      // 덩어리 입자는 겹침 스프링이 벽에서 떨어지는 속도를 약 1 m/s까지만 만든다 (입자끼리와 같음): 관통한 뒤 화면 끝 벽에 박힌 탄이
      // 항복해 바뀐 쉼 모양과 벽 겹침이 서로 밀어 세부 단계마다 같은 힘을 받아, 거꾸로 점점 빨라지며 50 m/s 넘게 날아갔다
      if (inBody && fn_ > 0.0 && (u32(u.pad2) & 2147483648u) == 0u) { let vsep = 1.0 / (CELL_M * 60.0 * max(u.sub, 1.0)); fn_ = min(fn_, max(vsep - vn, 0.0) / max(1.3 * dt, 1e-4)); }
      // EDGE_STICK: 화면 끝에 닿은 덩어리 입자가 vsep보다 빨리 떨어지려 하면 붙잡는다(끌어당김은 닿은 반 칸 안에서만). 끝에 박힌 포탄이 자세 보정·용수철 되돌림으로 수 m/s씩 되돌아왔다
      if (EDGE_STICK && inBody && vn > 1.0 / (CELL_M * 60.0 * max(u.sub, 1.0))) { fn_ = min(fn_, (1.0 / (CELL_M * 60.0 * max(u.sub, 1.0)) - vn) / max(1.3 * dt, 1e-4)); }
      // 낱개 입자도 화면 끝에서 떨어지는 속도를 탄성 한계 속도(velEl, 몇 m/s)까지만: 예전엔 겹침 스프링·감쇠가 속도와 상관없이 30%를 되돌려
      // 1000 m/s 조각이 300 m/s로 거꾸로 날아갔다 (그린 고정 벽 입자에는 같은 조각이 10 m/s 안팎으로 멈춘다)
      if (EDGE_CAP && !inBody && fn_ > 0.0) { let vcap = max(1.0 / (CELL_M * 60.0 * max(u.sub, 1.0)), velEl(mat)); fn_ = min(fn_, max(vcap - vn, 0.0) / max(1.3 * dt, 1e-4)); }
      acc -= n * fn_ * 1.3;
      // EDGE_SPONGE: 화면 끝은 실제 벽이 아니라 세계의 끝이다. 닿은 고체·가루는 떨어져 나가는 속도(끝에서 멀어지는 쪽)를 세부 단계마다 EDGE_SK 비율로 지우고 그 운동 에너지는 열로.
      // 끝에 박힌 포탄이 끝에 눌린 파편 더미를 용수철처럼 밀어 수 m/s로 되돌아왔다
      if (EDGE_SPONGE && kind <= 2 && vn > 0.0) { let dvS = vn * EDGE_SK; acc -= n * dvS / max(dt, 1e-4); let vmS = CELL_M * 60.0 * u.sub; dTe += 0.5 * mass * 1e-3 * vmS * vmS * (vn * vn - (vn - dvS) * (vn - dvS)) / max(Ci, 0.1); }
      let vt = -vel - vn * n; let vtl = length(vt); let muf = m1.w;
      if (!inBody && vtl > 1e-6) { acc += vt / vtl * min(muf * max(fn_, 0.0) * 1.3, vtl * 0.45); }
      if (inBody && vn >= -u.restV) {
        // 닿아서 쉬는 중: 접촉으로 세어 강체가 잠들 수 있게 하고, 미끄러지는 속도는 마찰로 줄인다
        var dp = -n * 1e-6;
        if (vtl > 1e-6) { dp += vt / vtl * min(vtl * 0.5, muf * max(fn_, 0.0)) * effMf(grp, mass, pos, vt / vtl, fl0); }
        if ((u32(u.pad2) & 4096u) == 0u) { dpSumW += dp; dpNW += 1.0; } else { dpSum += dp; dpN += 1.0; }
      }
      if (inBody && vn < -u.restV) {
        let mu = effMf(grp, mass, pos, n, fl0);
        let dvn = (1.0 + select(e2, 0.0, vn > -0.02)) * (-vn);
        var dp = -n * dvn * mu;
        if (vtl > 1e-6) { dp += vt / vtl * min(vtl * effMf(grp, mass, pos, vt / vtl, fl0), muf * dvn * mu); }   // 미끄럼 멈추는 몫은 접선 방향 유효 질량으로
        if ((u32(u.pad2) & 4096u) == 0u) { dpSumW += dp; dpNW += 1.0; } else { dpSum += dp; dpN += 1.0; }
      }
    }
  }
  // 기체 압력: 더 넓게(반지름 3칸) 보고, 주변 공기보다 빽빽하면 온도에 비례해 밀어낸다 → 기화하면 부푼다
  var accG = vec2<f32>(0.0);
  if (kind == 4 && !frozen && mat != M_PGAS) {
    let Pg = K_GAS * max(rhoPrev - RHO_GAS, 0.0) * (T + 273.15) / 373.0;
    for (var dy = -3; dy <= 3; dy++) {
      for (var dx = -3; dx <= 3; dx++) {
        let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
        let cell = (cc.y * W + cc.x) * GSTR;
        let cnt = min(grid[cell], GCAP);
        for (var L = 0u; L < cnt; L++) {
          let j = i32(grid[gE(cell, L)]) - 1; if (j < 0 || j == i) { continue; }
          let d = ld(j, 0).xy - pos; let r = length(d); if (r >= H_GAS || r < 1e-4) { continue; }
          let mj = ri(ld(j, 1).x); if (mj == 0 || ri(MT(mj, 0).x) != 4) { continue; }
          let w = 1.0 - r / H_GAS; rhoNew += w * w;
          let Qj = ld(j, 1);
          let Pgj = K_GAS * max(ld(j, 6).x - RHO_GAS, 0.0) * (Qj.y + 273.15) / 373.0;
          accG -= (d / r) * (Pg + Pgj) * 0.5 * w;
        }
      }
    }
    acc += accG;
    // GAS_WORK(시험, 기본 끔): 기체 압력이 해 준 일만큼 그 기체가 식는다(압축되면 데워짐). 예전엔 온도에 비례한 압력이 공짜로 밀어
    // 갇힌 금속 증기·플라스마(VAP_HC로 더 뜨거움)가 밀고·부딪혀 데워지고 다시 밀어 큰 포탄 → 그린 전차에서 끝 열·운동 에너지가 처음 KE의 4~6배가 됐다
    if (GAS_WORK) { let vs = CELL_M * 60.0 * u.sub; let dv = accG * dt; dTe -= max(mass, 0.01) * 1e-3 * vs * vs * (dot(vel, dv) + 0.5 * dot(dv, dv)) / max(Ci, 0.1); }
  }
  if (solid) {
    for (var k = 0; k < 8; k++) {
      if (cand[k] < 0.5) { continue; }
      if (k < 4) { if (nB0[k] < 0.5) { nB0[k] = cand[k]; nL0[k] = candD[k]; } }
      else { if (nB1[k - 4] < 0.5) { nB1[k - 4] = cand[k]; nL1[k - 4] = candD[k]; } }
    }
  }
  if (liqN > 0.0) { acc += (liqV / liqN - vel) * m4.w * select(0.25, 0.05, LQF); }
  if (kind == 3 && !LQF) { acc += vec2<f32>(h1(fi + 11.0) - 0.5, h1(fi + 13.0) - 0.5) * 0.00012; }
  if (kind >= 4) { acc += vec2<f32>(h1(fi + 17.0) - 0.5, h1(fi + 19.0) - 0.5) * 0.004; }
  // ---- 폭풍과 공기, 방사선, 자기
  let uv = pos / vec2<f32>(f32(W), f32(H));
  if (!frozen) {
    let bf = smp(tBlast, uv);
    let bl = length(bf.xy);
    // 폭풍은 드러난 면을 미는 압력이다: 가속 = 압력 × 드러난 넓이 / 질량. 덩어리 속 입자는 이웃에 가려 직접 밀리지 않고(묶음이 나눠 받는다),
    // 무거운 재질일수록 덜 밀린다(1/질량). 예전엔 모든 입자가 1/√질량으로 밀려, 강철 덩어리가 부피 전체로 받아 돌보다 겨우 2배 덜 날아갔다
    if (!pinned && !fixedMat && bl > 0.0) {
      let exB = select(clamp(1.0 - nNb / 4.0, 0.0, 1.0), 1.0, kind >= 4);
      acc += bf.xy * u.blastK * exB / max(mass, 0.05);
    }
    // 고정된 입자는 폭풍에 밀리지 않고 그 힘을 닻이 받는다 (센 폭발은 고정된 물체를 뜯어낸다)
    if (pinned && bl > 0.0) { ancB += bf.xy * u.blastK * clamp(1.0 - nNb / 4.0, 0.0, 1.0) * dt; }
    dT += bf.z;
    if (kind <= 2 && !infinite) { dmg += bl * 0.35; }
    impE += bl * 0.05;
    if (bf.w > 0.05 && m3.w > 0.5) { elecHit = true; }
    let nuc = smp(tNuc, uv);
    var fer = 0.0; if (T < m11.z) { fer = min(m11.y, 1.0); }
    if (fer > 0.0 && !pinned && !fixedMat) {
      let ex = 2.0 / f32(W); let ey = 2.0 / f32(H);
      let gB = vec2<f32>(smp(tNuc, uv + vec2<f32>(ex, 0.0)).z - smp(tNuc, uv - vec2<f32>(ex, 0.0)).z, smp(tNuc, uv + vec2<f32>(0.0, ey)).z - smp(tNuc, uv - vec2<f32>(0.0, ey)).z);
      acc += gB * u.magK * fer / max(mass, 0.5);
    }
    dT += (nuc.x * m9.y + (nuc.y + nuc.w) * (m9.z + 0.02)) * u.radHeat;
    if (bio) { dmg += (nuc.x + (nuc.y + nuc.w) * 3.0) * u.radDmg; }
    if (m9.w > 0.0 && nuc.y + nuc.w > 0.0 && hq(i, 17) < m9.w * (nuc.y * 0.25 + nuc.w) * u.fisK * dt) {
      fl |= F_DET | F_FISS | F_BROKEN; aux = 1000.0 + f32(mat); newMat = select(M_EL_KR, M_EL_BA, h1(fi + 77.0) < 0.5); T += 4000.0; pinned = false; fl &= ~F_PIN;
    }
    if (mat == M_EL_CO && nuc.w > 0.0 && hq(i, 19) < nuc.w * u.actK * dt) { newMat = M_EL_CO60; }
    if (mat == M_EL_U && nuc.w > 0.0 && hq(i, 23) < nuc.w * u.actK * 0.3 * dt) { newMat = M_EL_PU; }
    let air = smp(tAir, uv);
    // 공기 저항. 기체·불꽃은 공기와 섞이는 끌림(선형). 고체·가루·액체는 실제 항력 ½ρ_air·Cd·A·v² (공기에 드러난 면만):
    // 칸 단위로 a = 6e-4·Cd·v²/질량 (칸 CELL_M 정육면체, 질량 = 표 질량 g/cm³). Cd = m4.z/0.003 (보통 1, 깃털·종이처럼 m4.z가 크면 크다)
    // 전에는 모두 선형 0.003/단계라 물·모래가 초속 1 m 남짓에서 멈춘 듯 떨어지고 물이 퍼지지 않았다
    if (kind >= 4) { acc += (air.xy - vel) * m4.z; }
    else {
      let rv = vel - air.xy; let rs = length(rv);
      let exA = clamp(1.0 - nNb / 4.0, 0.0, 1.0);
      if (rs > 1e-6 && exA > 0.0) {
        let a = 6e-4 * (m4.z / 0.003) * rs * rs / max(mass, 0.05) * exA;
        acc -= rv / rs * min(a, rs / max(dt, 1e-3));
      }
    }
    let ddx = 4.0 / f32(W); let ddy = 4.0 / f32(H);
    let pl = smp(tAir, uv - vec2<f32>(ddx, 0.0)).z; let pr = smp(tAir, uv + vec2<f32>(ddx, 0.0)).z;
    let pu = smp(tAir, uv - vec2<f32>(0.0, ddy)).z; let pd = smp(tAir, uv + vec2<f32>(0.0, ddy)).z;
    if (kind >= 2) { acc -= vec2<f32>(pr - pl, pd - pu) * 0.0004 / max(mass, 0.08); }
    if (kind == 1 && m7.x > 0.0 && abs(air.z) > m7.x) { dmg += (abs(air.z) - m7.x) * 0.3; }
  }
  // ---- 도구
  let tdv = pos - u.tp; let td = length(tdv);
  var inT = td <= u.tr;
  if (u.trectOn == 1) { inT = pos.x >= u.trect.x && pos.x < u.trect.z && pos.y >= u.trect.y && pos.y < u.trect.w; }
  if (u.trectOn >= 2) { inT = brushIn(u.trectOn - 2, i32(floor(pos.x)) - i32(u.trect.z), i32(floor(pos.y)) - i32(u.trect.w), i32(u.trect.x), i32(u.trect.y)); }
  if (u.tool != 0 && inT) {
    let f = u.tf;
    if (u.tool == T_HEAT) { dT += 5.0 * f / u.sub * 3.0; }
    else if (u.tool == T_COOL) { dT -= 5.0 * f / u.sub * 3.0; }
    else if (u.tool == T_SETT) { T = u.tset; dT = 0.0; }
    else if (u.tool == T_PIN) { if (kind == 1) { fl |= F_PIN; } }
    else if (u.tool == T_UNPIN) { if (kind == 1 && !fixedMat) { fl &= ~F_PIN; } }
    else if (u.tool == T_PAINT) { deco = u.tcol; }
    else if (u.tool == T_UNPAINT) { deco = 0.0; }
    else if (u.tool == T_ZAP) { if (m3.w > 0.5 && elec < 0.5) { elec = 20.0; } }
    else if (u.tool == T_FIRE) { if (m2.z > 0.0 || m3.y > 0.0 || mat == M_THERMITE) { T = max(T, m2.z + 50.0); } }
    else if (u.tool == T_ERASE) { die = true; }
    else if (u.tool == T_REPLACE) { if (mat != u.tmat) { die = true; } }
    else if (u.tool == T_WELD) { if (kind == 1 && !fixedMat) { fl |= F_WELD; } }
    else if (!pinned && !fixedMat && td > 0.3) {
      let n = tdv / td; let k = 0.004 * f / 5.0;
      if (u.tool == T_ATTRACT) { acc -= n * k; }
      else if (u.tool == T_REPEL) { acc += n * k; }
      else if (u.tool == T_VORTEX) { acc += vec2<f32>(-n.y, n.x) * k * 1.5; }
      else if (u.tool == T_MIX && kind >= 2) { acc += vec2<f32>(h1(fi + 23.0) - 0.5, h1(fi + 29.0) - 0.5) * k * 6.0; }
    }
  }
  if (u.launch == 1 && abs(grp - u.lgroup) < 0.5 && !fixedMat) { vel = u.lvel; pinned = false; fl &= ~F_PIN; acc = vec2<f32>(0.0); }
  if (u.launch == 2 && pos.x >= u.lrect.x && pos.x <= u.lrect.z && pos.y >= u.lrect.y && pos.y <= u.lrect.w && (kind == 1 || kind == 2) && !fixedMat && !infinite) {
    vel = u.lvel; grp = u.lnew; resetS = true; pinned = false; fl = (fl & ~F_PIN) | F_WELD; acc = vec2<f32>(0.0);
  }
  if (u.grabIdx >= 0 && abs(grp - u.grabGroup) < 0.5 && !pinned) {
    let gp = ld(u.grabIdx, 0).xy;
    if (distance(pos, gp) < 3.5) { var pull = (u.grabT - gp) * 0.004; let pl = length(pull); if (pl > 0.03) { pull *= 0.03 / pl; } acc += pull - vel * 0.02; }
  }
  // YH_WALLN: 모은 법선 합(벽 면)으로 다가옴 속도를 다시 재서 탄도 속도(DUCT_VHIT)를 넘을 때만 항복·닻 하중. 구슬 벽 줄 위를 빠르게 미끄러지는 덩어리는 구슬마다 법선이 기울어 정면 충돌로 잡혔다
  let awJ = length(awOld);
  if (YH_WALLN && awJ > 0.0) { let wsq = yhWall(i, pos); let wsN = wsq.xy; let ls = length(wsN);
    // 벽 면 법선을 못 재면(고정 이웃 배치가 비었음) 예전 쌍 법선 그대로
    var keep = ls <= 0.5 || wsq.z > 0.5;
    if (!keep) { let nn = wsN / ls; let vb = awV;
      // 벽과 거의 나란히 미끄러지는 덩어리만 벽 면 법선으로 잰다. 비스듬히 파고드는 덩어리(판을 30°로 치는 포탄)는 예전처럼 쌍 법선
      keep = abs(dot(vb, nn)) >= YH_PAR * length(vb);
      if (!keep && -dot(vb, nn) * CELL_M * 60.0 * u.sub > DUCT_VHIT && awJ > length(ancJ)) { ancJ = -nn * awJ; } }
    if (keep && awJ > length(ancJ)) { ancJ = awOld; } }
  for (var k = 0; k < 16; k++) { if (k >= u.nrel) { break; } if (abs(grp - u.rel[k / 4][k % 4]) < 0.5) { grp = u.relTo; resetS = true; } }
  // 항복할 만큼 세게 맞은 연성 금속 입자는 덩어리에서 빠진다 (shape.wgsl이 더는 강체 자세로 붙잡지 않음, 결합은 그대로)
  // 판 입자는 덩어리에 남는다 (lsm.wgsl이 입자 단위로 휘게 하고, 맞은 자리가 너무 빨리 밀리면 거기서 마개처럼 뜯어낸다)
  if (YIELD_SURF && yC) { let L = length(yN); yieldHit = L < 0.5 || dot(yRv, yN / max(L, 1e-6)) * CELL_M * 60.0 * u.sub > DUCT_VHIT; if (YIELD_DBG && !CRATER_SPLASH) { xfer[6 * XNP() + i32(i)] = vec4<f32>(xfer[6 * XNP() + i32(i)].x, dot(yRv, yN / max(L, 1e-6)) * CELL_M * 60.0 * u.sub, L, select(0.0, 1.0, yieldHit)); } }
  if (yieldHit && grp > 0.5 && (u32(u.pad2) & 4104u) == 0u && (fl & F_LSM) == 0) { grp = 0.0; }
  // 파고듦 표시(F_PEN)는 armor.wgsl이 매 단계 지우고 다시 단다. 그런데 빠른 것이 하나도 없으면 armor가 돌지 않아 표시가 남고,
  // 표시가 남은 조각·탄은 고정되지 않은 물체를 모두 그냥 지나갔다. 느려진(엔진이 armor를 켜는 기준 0.3칸/단계 아래) 입자는 여기서 지운다
  // 녹은 물질·증기로 바뀐 조각(armor.wgsl은 고체만 본다)도 표시를 지운다: 남아 있으면 녹은 탄 조각이 몸·물체를 그냥 지나갔다
  if (length(vel) < 0.3 || kind != 1 || newMat >= 0) { fl &= ~F_PEN; }
  // ---- 닻이 뽑히는지: 이 입자가 직접 받은 충격량(접촉·폭풍)에 덩어리 몫을 더한 것이 닻 강도를 넘으면 이 닻만 풀린다.
  // 덩어리 몫: 같은 덩어리에서 고정 안 된 입자들이 지난 단계에 얻은 운동량(Σm·v, gsum)은 형상 맞춤이 닻들로 넘겨 지운다. 그 하중을 닻 수로 나눠 받는다.
  // 그래서 핀 몇 개로 매단 물체를 세게 치거나 무겁게 누르면 핀이 뽑히고, 남은 핀이 더 많은 몫을 받아 차례로 뽑힌다.
  // 결합으로 당기는 힘은 세지 않는다: 그건 재질 안의 응력이라 결합 자체가 늘어나 찢어진다 (세면 풀린 이웃이 당겨 닻이 줄줄이 풀려, 400 m/s 막대가 고정된 33 cm 강철을 마개처럼 뚫었다)
  if (pinned && solid && !frozen && !fixedMat && !infinite) {
    // 덩어리 몫은 S.zw(고정된 입자는 쓰지 않던 칸)에 ANC_TAU 동안 새는 합으로 모아 평균 힘으로 쓴다
    // 평균 내는 시간은 하중이 덩어리를 건너 닻까지 오는 시간(덩어리 크기 ÷ 소리 속도, 고체 약 4 km/s)으로 잡고 ANC_TAU를 넘지 않게 한다.
    // 늘 ANC_TAU(0.35 ms)로 평균 내면 판을 뚫는 탄처럼 0.1 ms 안에 끝나는 충격의 힘을 서너 배 작게 봐서, 보통 속도에서 핀 몇 개로 단 강철판을
    // 300 m/s 막대로 쳐도 핀이 버텼다 (슬로모션에서만 우연히 풀림)
    var tau = ANC_TAU;
    var A = S.zw;
    if (grp > 0.5) {
      let t = gTex(grp); let b = textureLoad(tGS1, t, 0); let a0 = textureLoad(tGS0, t, 0);
      if (a0.x > 0.0) { let rb = b.xy / a0.x; let rg = sqrt(max(a0.w / a0.x - dot(rb, rb), 1.0)); tau = clamp(rg * CELL_M / ANC_C, 1e-6, ANC_TAU); }
    }
    let kA = exp(-(u.dt / (60.0 * u.sub)) / tau);
    A *= kA;
    // S.zw는 세부단계당 충격량의 새는 평균을 담는다 (합이 아니라 평균이라 덩어리가 갈라져 평균 시간이 바뀌어도 지난 값이 부풀지 않는다)
    // 판 입자 닻은 덩어리 전체 운동량이 아니라 둘레 판이 실제로 미는 몫(lsm.wgsl이 S.zw에 더함)만 받는다: 강체로 보면 맞는 순간 판 전체 운동량이 닻에 걸려 판이 휘기도 전에 닻이 뽑혔다
    if (grp > 0.5 && (fl & F_LSM) == 0) { let t = gTex(grp); let b = textureLoad(tGS1, t, 0); if (b.z > 0.5) { A += vec2<f32>(b.w, textureLoad(tGS2, t, 0).x) / b.z * (1.0 - kA); } }
    ancA = A;
    // 폭풍(ancB)과 덩어리 하중은 전단 강도로, 직접 맞은 충격(ancJ)은 R로 견준다
    let Js = ancB + A; let cap = ancCap(mat);
    if (((ANC_DBG & 1u) == 0u && dot(ancJ, ancJ) > cap * cap) || ((ANC_DBG & 2u) == 0u && dot(Js, Js) > cap * cap * ANC_SHEAR * ANC_SHEAR)) {
      pinned = false; fl &= ~F_PIN; ancA = vec2<f32>(0.0);
      // 연성 금속은 덩어리(강체)에서도 빠져 결합으로만 이어진 소성 영역이 된다 (맞은 자리가 휘고 늘어나다 찢어지게)
      if (ductM(mat) && u.pad1 < 0.5 && (u32(u.pad2) & 8u) == 0u && (fl & F_LSM) == 0) { grp = 0.0; }
    }
  }
  // ---- 화약 연소 가스 압력 (propgas.wgsl이 이번 단계 칸·가스 힘을 셌다)
  let pgOn = pgScene && atomicLoad(&pg[PG_CTL]) != 0;
  let pgS = 1.0 / (60.0 * u.sub); let pgConv = pgS * pgS / CELL_M;   // 가속 m/s² → 칸/세부단계²
  // 고체·가루·액체: 맞닿은 가스 칸 면이 민 힘 (같은 칸 입자끼리 나눔). 고정된 것은 세계에 붙어 있어 받지 않는다
  if (pgOn && kind >= 1 && kind <= 3 && !frozen) {
    // 내가 막은 화소들(propgas mask와 같은 범위)이 받은 힘을 그 화소를 막은 입자 수로 나눠 모은다
    var f = vec2<f32>(0.0); var fPx = vec2<f32>(0.0);   // fPx: 가장 센 화소 하나의 힘 (그 화소 면의 압력 p·A)
    let c0 = vec2<i32>(floor(pos - PG_HW)); let c1 = vec2<i32>(floor(pos + PG_HW));
    for (var yy = c0.y; yy <= c1.y; yy++) { for (var xx = c0.x; xx <= c1.x; xx++) {
      if (xx < 0 || yy < 0 || xx >= W || yy >= H) { continue; }
      let b = (yy * W + xx) * 4; let nc = max(f32(pix[b + 1]), 1.0);
      let fp = vec2<f32>(f32(bitcast<i32>(pix[b + 2])), f32(bitcast<i32>(pix[b + 3]))) / PG_FS;
      f += fp / nc; if (dot(fp, fp) > dot(fPx, fPx)) { fPx = fp; }
    } }
    {
      // 장부(시험용): 받은 충격량 N·s × 1e4 — [+2] 풀린 고체, [+3] 가스, [+4] 고정된 것(세계가 받음)
      let jx = i32(round(f.x * dt * pgS * 1e4));
      if (pinned || fixedMat) { atomicAdd(&pg[PG_CTL + 4], jx); } else { atomicAdd(&pg[PG_CTL + 2], jx); atomicAdd(&pg[PG_CTL + 5], i32(round(f.y * dt * pgS * 1e4))); acc += f / (max(mass, 0.01) * 1e-3) * pgConv; }   // [+5] 풀린 고체 y
    }
    // 터짐: 가스를 가둔 고정 벽(포신)은 원통 벽처럼 둘레 응력으로 버틴다. 두꺼운 벽 파열 압력 p_b = σ_인장 · ln(1 + 2t/D)
    // (t = 힘 방향 뒤로 이어진 벽 두께, D = 가스를 가로질러 마주 보는 벽까지 = 안지름). 넘으면 그 입자가 닻·덩어리에서 풀려 가스에 밀려 나간다.
    // 고정 안 한 덩어리(포탄·고정 안 한 포신)는 아직 안 터진다 (포탄 가장자리가 같이 풀렸다)
    // (연성 금속은 결합으로 이어진 채 늘어나다 찢어진다). 화약을 너무 많이 넣은 포는 약실부터 터진다. pad3 8이면 끔
    let pPx = length(fPx) / PG_A;
    if (kind == 1 && !fixedMat && !infinite && pinned && pPx > 1e7 && (u32(u.pad3) & 8u) == 0u) {
      // 면 압력은 축 방향이라 방향을 가까운 축으로 (화소 힘에 섞인 gaswall 운동량이 방향을 비틀면 가로질러 재는 걸음이 포신 밖으로 샜다)
      let nr = select(vec2<f32>(0.0, sign(fPx.y)), vec2<f32>(sign(fPx.x), 0.0), abs(fPx.x) > abs(fPx.y));
      var t = 0.0; var q = pos;
      for (var k = 0; k < 16; k++) { let c = vec2<i32>(floor(q)); if (c.x < 0 || c.y < 0 || c.x >= W || c.y >= H || pix[(c.y * W + c.x) * 4 + 1] == 0u) { break; } t += 1.0; q += nr; }
      // 힘 반대쪽(가스 쪽)으로 처음 트인 칸을 찾아 그 칸에서 옆으로(힘에 수직) 트인 폭과 앞으로 트인 길이 중 작은 것을 안지름으로
      var g = pos - nr; var found = false;
      for (var k = 0; k < 4; k++) { let c = vec2<i32>(floor(g)); if (c.x < 0 || c.y < 0 || c.x >= W || c.y >= H) { break; } if (pix[(c.y * W + c.x) * 4 + 1] == 0u) { found = true; break; } g -= nr; }
      if (found) {
        let pd = vec2<f32>(-nr.y, nr.x);
        var wA = 0.0; var wB = 0.0; var wC = 0.0; var shA = false; var shB = false; var shC = false;
        for (var k = 1; k < 48; k++) { let c = vec2<i32>(floor(g + pd * f32(k))); if (c.x < 0 || c.y < 0 || c.x >= W || c.y >= H) { break; } if (pix[(c.y * W + c.x) * 4 + 1] != 0u) { shA = true; break; } wA += 1.0; }
        for (var k = 1; k < 48; k++) { let c = vec2<i32>(floor(g - pd * f32(k))); if (c.x < 0 || c.y < 0 || c.x >= W || c.y >= H) { break; } if (pix[(c.y * W + c.x) * 4 + 1] != 0u) { shB = true; break; } wB += 1.0; }
        for (var k = 1; k < 48; k++) { let c = vec2<i32>(floor(g - nr * f32(k))); if (c.x < 0 || c.y < 0 || c.x >= W || c.y >= H) { break; } if (pix[(c.y * W + c.x) * 4 + 1] != 0u) { shC = true; break; } wC += 1.0; }
        // 둘레 응력(원통 옆벽): 가로질러 마주 보는 벽까지 D = 안지름. 막힌 끝판(약실 뒤): 옆으로 막힌 폭 Wp를 지름으로 하는 고정 원판, p_b = σ·(4/3)·(2t/Wp)².
        // 둘 중 버티는 쪽이 큰 값 (옆벽은 둘레 응력, 끝판은 판 굽힘으로 버틴다)
        var pbS = 0.0; var any = false;
        if (shC) { pbS = max(pbS, log(1.0 + 2.0 * t / (1.0 + wC))); any = true; }
        if (shA && shB) { let Wp = 1.0 + wA + wB; pbS = max(pbS, 1.333 * pow(2.0 * t / Wp, 2.0)); any = true; }
        if (any && shC) {
          // 압력은 그 트인 칸 주인 가스 입자의 압력 (화소 힘에는 gaswall이 막아 세운 운동량도 섞여 있어 쓰지 않는다)
          // 벽이 받는 압력은 둘레 가스의 부피 평균 (Σ p·V / ΣV = ΣnRT/ΣV): 가스는 음속(~1 km/s)으로 압력을 고르게 하므로, 화소 하나를 겨우 가진
          // 가스 입자의 국소 압력(평균의 5~10배로 튐)으로 판정하면 평균 1800 bar에서도 3400 bar짜리 포신 벽 핀이 뽑혔다 (PG_BURST_LOCAL=1이면 예전)
          var pG = 0.0;
          if (PG_BURST_LOCAL) {
            let gc = vec2<i32>(floor(g)); let ow = pix[(gc.y * W + gc.x) * 4];
            if (ow != 0xFFFFFFFFu) { let jg = i32(ow & 0xFFFFFu); if (u32(jg) < u.count && ri(ld(jg, 1).x) == M_PGAS) { pG = ld(jg, 5).w * 1e5; } }
          } else {
            var ps = 0.0; var pn = 0.0;
            for (var a = -4; a <= 4; a++) { for (var b = 0; b < 4; b++) {
              let c = vec2<i32>(floor(g + pd * f32(a) - nr * f32(b))); if (c.x < 0 || c.y < 0 || c.x >= W || c.y >= H) { continue; }
              let ow = pix[(c.y * W + c.x) * 4]; if (ow == 0xFFFFFFFFu) { continue; }
              let jg = i32(ow & 0xFFFFFu); if (u32(jg) < u.count && ri(ld(jg, 1).x) == M_PGAS) { ps += ld(jg, 5).w * 1e5; pn += 1.0; }
            } }
            pG = ps / max(pn, 1.0);
          }
          let pb = burstS(mat) * 1e9 * pbS;
          if (pG > pb) {
            pinned = false; fl &= ~F_PIN; ancA = vec2<f32>(0.0);
            if (ductM(mat) && u.pad1 < 0.5) { grp = 0.0; } else { fl |= F_BROKEN; grp = 0.0; }
          }
        }
      }
    }
  }
  var pgL0 = vec4<f32>(0.0, 0.0, 1.0, 0.0);
  if (mat == M_PGAS) {
    // EX(M_PGAS): (불꽃 온도 °C, 다 탔을 때 가스 mol, 열용량 J/K, 1기압 연소 시간 s), (가스 몰질량 kg/mol, 연소 압력 지수, 0, 0)
    let spg = (fl & F_SPG) != 0;   // 무연화약 가스: 연소 값은 EX(M_SPOW)
    let e0 = select(EX(M_PGAS, 0), EX(M_SPOW, 0), spg); let e1 = select(EX(M_PGAS, 1), EX(M_SPOW, 1), spg);
    // 고폭약 생성 가스: 이미 다 반응했다(ub = 0). 열용량은 그 폭약 것(EXG)
    let heSrc = pgSrc(aux); let heG = heSrc > 0;
    if (HE_SHOCK && heG && !frozen && atomicLoad(&pg[PG_CTL + 7]) < 32) { atomicMax(&pg[PG_CTL + 7], 64); }
    var n = L0.x; let Vp = L0.y; var ub = L0.z;
    var V = max(Vp, 1.0);
    if (pgOn) {
      let fx = atomicExchange(&pg[i * 4], 0); let fy = atomicExchange(&pg[i * 4 + 1], 0);
      let vc = atomicExchange(&pg[i * 4 + 2], 0);
      if (vc > 0) { V = f32(vc); }   // 막힌 칸에 끼어 칸을 못 가졌으면 지난 부피 그대로
      // 고폭약 생성 가스: 그린 장약은 한 칸 두께 판이라 실제로는 생성 가스가 판 밖(앞뒤)으로도 판 안과 같은 빠르기로 퍼진다.
      // 그래서 가스 덩이 두께는 1 + 2·(지나온 거리 s칸). s는 ub 자리에 −s로 둔다(고폭약 가스는 이미 다 반응해 ub를 안 쓴다).
      // 이게 없으면 2D 판에서 1기압까지 풀리는 데 화면 수십 배 넓이가 들어, 가스가 화면 전체를 수십 bar로 채운다
      if (heG && HE_DEPTH > 0.0 && vc > 0) { V *= 1.0 + 2.0 * HE_DEPTH * max(-ub, 0.0); }
      // 바깥 공기 1기압까지만 팽창한다: 그보다 넓은 칸을 차지해도 가스 부피는 nRT/p_atm (열린 곳에서 끝없이 퍼지며 진공으로 팽창하듯 식지 않게)
      if (n > 0.0) { V = min(V, max(n * 8.314 * (max(T, -200.0) + 273.15) / 101325.0 * 1e6, 1.0)); }
      if (!frozen) { acc += vec2<f32>(f32(fx), f32(fy)) / PG_FS / (mass * 1e-3) * pgConv; atomicAdd(&pg[PG_CTL + 3], i32(round(f32(fx) / PG_FS * dt * pgS * 1e4))); }
    }
    if (!frozen) {
      let ss = dt * pgS;   // 이 단계의 실제 시간 (s)
      var Tk = max(T, -200.0) + 273.15;
      let C = select(e0.z, EXG(heSrc).y, heG);
      // 단열 팽창·압축: T·V^(γ−1) 일정, γ−1 = nR/C (찌꺼기까지 데우는 열용량 C). 가스가 한 일만큼 식는다
      if (n > 0.0 && Vp > 0.0 && pgOn) { Tk *= pow(Vp / V, n * 8.314 / C); }
      // 연소: 남은 화약 ub가 압력^지수로 빨라지며 탄다 (흑색 화약 연소 속도 r = a·p^0.5, 1기압에서 e0.w초)
      if (ub > 0.0) {
        let pb = n * 8.314 * Tk / (V * 1e-6) / 1e5;
        let du = min(ub, ss / e0.w * pow(max(pb, 1.0), e1.y));
        let dn = e0.y * du;
        Tk = (n * Tk + dn * (e0.x + 273.15)) / max(n + dn, 1e-12);
        n += dn; ub -= du;
        if (ub < 1e-4) { ub = 0.0; }
      }
      T = Tk - 273.15;
    }
    let pb = pgPress(n, T, V) / 1e5;
    if (heG && !frozen) { ub = -(max(-ub, 0.0) + length(vel) * dt); }
    // 폭굉 깃발(F_DET)은 옆 장약에 폭굉을 옮기고 공기 폭풍을 한 번 뿌리는 데만 쓴다: 3칸 넘게 떠난 가스는 내린다
    // (안 내리면 splat이 프레임마다 공기 압력을 또 뿌려 폭풍 에너지가 몇 배로 불고 불덩이를 날려 버린다)
    if (heG && -ub > 3.0) { fl &= ~F_DET; }
    pgL0 = vec4<f32>(n, V, ub, pb);
    // 풀린(3 bar 아래) 가스 제트는 둘레 공기와 섞여 몇 ms 안에 멈춘다 (포구 폭풍: 운동량은 공기로). 예전엔 가스 알갱이가 600 m/s로 수 m를 날아가 과녁 앞에서 연기가 됐다
    if (!frozen && pb < 3.0 && (u32(u.pad3) & 16u) == 0u) { vel *= exp(-dt / (60.0 * u.sub * 0.004)); }
    // 고폭약 생성 가스는 앞 공기를 쓸어 밀며 멈춘다(눈쟁기, 항력 ρ_air·v²·A, A = 가스 덩이 부피^(2/3)): 그 운동량·에너지는 공기 폭풍파로 간다.
    // 2D 판(깊이 한 칸)에서는 1기압까지 풀리는 데 화면 전체 넓이가 들어, 이게 없으면 생성 가스가 km/s로 화면 끝까지 날아가 화구가 안 생긴다.
    // 압축된(작은 V) 가스와 둘러싸인 가스는 거의 안 받으니 폭약 가까이의 미는 힘은 그대로
    if (!frozen && heG && HE_DRAG) {
      let rv = vel - smp(tAir, uv).xy; let rs = length(rv);
      let k = 1.2 * pow(V, 2.0 / 3.0) * 1e-4 / (mass * 1e-3) * clamp(1.0 - nNb / 4.0, 0.0, 1.0);   // 1/m
      if (rs > 1e-6) { vel -= rv * (1.0 - 1.0 / (1.0 + k * rs * CELL_M * dt)); }
    }
    // 다 타고 대기압 가까이(1.2 bar 아래)까지 퍼졌으면 연기(찌꺼기)로: 그 뒤 식고 흩어지는 건 연기·공기가 맡는다.
    // (예전 0.3 bar는 열린 곳에서 1기압 부피 상한 때문에 닿지 않아, 가스가 벽 입자와 부딪혀 식지 않으면 2000°C로 계속 남아 돌을 밀었다)
    // 고폭약 생성 가스가 멈추고 대기압까지 풀리면 화구(빛나는 생성 가스·그을음 구름)로: 생성 가스(CO·H₂·그을음)가 둘레 공기와 섞여 타며 빛난다
    // (아직 공기를 쓸며 빠르게 나는 동안은 가스로 두어 위 항력이 멈추게 한다: 화구는 생성 가스가 멈춘 자리에 선다)
    let heSlow = !heG || !HE_DRAG || length(vel) * CELL_M / pgS < 100.0;
    // 후연소하는 폭약(EXG.w > 0)은 식었어도 공기와 섞여 타며 CO·H₂ 공기 불꽃 온도(약 1900 °C)로 달아오른다(후연소 열은 폭발열과 따로, TNT 약 10 MJ/kg)
    if (!frozen && heG && heSlow && pb < 1.2) { newMat = M_SMOKE; T = max(T, select(T, 1900.0, EXG(heSrc).w > 0.0)); aux = 8.0 + h1(fi) * 4.0; fl |= F_PSMOKE; }   // 화구: 화약 포구 화염과 같은 빛나는 구름(fx가 식힘·멈춤)
    else if (!frozen && ub <= 0.0 && heSlow && ((!heG && n < 0.02 * e0.y) || pb < 1.2)) { newMat = M_SMOKE; aux = (40.0 + h1(fi) * 80.0) * u.sub; if ((u32(u.pad3) & 16u) == 0u && !spg) { aux = 8.0 + h1(fi) * 4.0; fl |= F_PSMOKE; } fl &= ~F_SPG; }   // 무연화약은 찌꺼기가 거의 없어 흰 연기 대신 금방 흩어지는 옅은 연기
  }
  if (mat == M_PGAS || newMat == M_PGAS) { atomicAdd(&pg[PG_CTL + 1], 1); }
  // ---- 이동
  if (!frozen && !pinned && !fixedMat) {
    // 낱알·조각의 접촉(충격량 + 법선 스프링·감쇠)으로 한 단계에 바뀌는 속도는 접촉 하나가 줄 수 있는 가장 큰 값((1+e)·환산 질량/내 질량·다가오던 속도)을 넘지 못한다.
    // 여러 이웃의 충격량·감쇠가 겹쳐 그보다 크게 밀면 에너지가 생겨, 부서진 조각 무더기가 서로 키워 속도 상한까지 튀었다
    // 단계 안정 한계: 용수철 강성 합 k에 대해 k·dt²이 SPRING_KDT2를 넘으면(풀려난 금속 입자가 결합 8개와 겹친 이웃 여럿에 걸린 채 끼어 있을 때)
    // 명시적 적분이 진동을 키워 운동 에너지가 생긴다. 박힌 탄 둘레가 실시간(dt=1) 단계에서 터지듯 튀어 그 에너지가 열이 되었다 (박히면 열이 갑자기 두세 배).
    // 그만큼 용수철 힘만 줄인다 (연성 금속만. 보통은 k·dt²이 이보다 작아 그대로)
    let kdt2 = kSum * dt * dt;
    // 덩어리(강체)에 묶인 입자는 빼다(KDT_BODY, KDT_BODY_OLD=1이면 예전): 덩어리 속도는 강체 맞춤이 몸 전체 질량으로 내니 입자 하나의 명시적 적분 안정은 상관없고,
    // 이 입자 쪽만 용수철 힘을 줄이면 상대(결합 남은 풀린 조각·낱개)는 다 받아 주고받기가 깨진다. 멈춘 포탄이 제 조각들에 둘러싸인 채 이 차이로
    // 공중에서도 중력의 10~20배 힘을 받아 혼자 떠오르고 춤췄다
    if (kdt2 > SPRING_KDT2 && solid && ductM(mat) && (u32(u.pad2) & 16384u) == 0u && !(KDT_BODY && inBody)) { let sc = 1.0 - SPRING_KDT2 / kdt2; acc -= accS * sc; accC -= accSC * sc; if (PHYS_SPLIT) { accDE -= accS * sc; } }
    var dvc = accC * dt; if (gImpN > 0.0) { dvc += gImp / gImpN; }
    var dvcK = 1.0;
    if (!inBody) { let lim = dvMax + u.kc * 0.5 * dt; let l = length(dvc); if (l > lim) { dvcK = lim / l; if (PHYS_SPLIT) { accDE += dvc * (dvcK - 1.0) / max(dt, 1e-4); } dvc *= dvcK; } }
    if (FAST_FRIC && fQ > 0.0 && gImpN > 0.0) { let cS = CELL_M * 60.0 * u.sub; dTe += fQ * dvcK / gImpN * 1e-3 * cS * cS / max(Ci, 0.1); if (EDIAG && ED_SHP) { edAdd(82u, fQ * dvcK / gImpN * 1e-3 * cS * cS); } }
    if (gB >= 0 && ledPh) { xferOut = gImpB / max(gImpN, 1.0) * dvcK * mass; xferTo = gB; xTag = 0.0; }
    // FRIC_LED (FRIC_LED_OFF=1이면 예전): 덩어리 입자와 맞닿은 멀쩡한 고체 낱개(풀린 제 조각 등)가 느리게(FRIC_LED_V m/s 아래) 비빌 때 겹침 용수철 마찰(!inBody만 받음)로 받은 힘의 반작용을 장부로 그 덩어리에 (덩어리 쪽은 느린 쌍 마찰을 안 받아 묶음 전체에 공짜 힘)
    if (FRIC_LED && fbJ >= 0) { if (xferTo < 0) { xferTo = fbJ; xferOut = fricB * dt * mass; xTag = 0.0; } else { xferOut += fricB * dt * mass; } }
    if (LED_PHEAT && gB >= 0 && ledPh && dot(gImpBn, gImpBn) > 0.0) { let cS = CELL_M * 60.0 * u.sub; let dvb = gImpBn / max(gImpN, 1.0) * dvcK; let vb = ld(gB, 0).zw;
      // 낱개 쪽 운동 잃음은 세지 않는다(덩어리가 잃은 몫 − 낱개가 얻은 몫만): 실시간 큰 단계에선 겹침 용수철이 낱개에 만든 운동까지 지워 열이 처음 운동보다 커졌다(납 1.08)
      let dKl = 0.5 * mass * (dot(vel + dvb, vel + dvb) - dot(vel, vel)); var q = (dot(dvb * mass, vb) - select(dKl, max(dKl, 0.0), !LED_PHEAT_FULL)) * 1e-3 * cS * cS;
      // LED_PCAP: 덩어리가 잃는 몫은 실제로 장부로 보내는 충격량(gImpB 전체, 다른 쌍의 되밀림 포함)으로 잰 것을 넘지 않는다.
      // 낱개가 탄 몸과 전차 사이에 끼면 탄 몸 쌍(+)과 전차 쌍(−, COLL_EX)이 같이 장부로 탄 몸에 가서 탄 몸은 차이만 잃는데, 탄 몸 쌍만으로 세어 열이 처음 운동의 1.47배가 됐다
      if (LED_PCAP) { let dvA = gImpB / max(gImpN, 1.0) * dvcK; q = min(q, (dot(dvA * mass, vb) - max(dKl, 0.0)) * 1e-3 * cS * cS); }
      if (q > 0.0) { dTe += q / max(Ci, 0.1); edAdd(25u, q); } }
    // 시험(ED_PAIR): 낱개↔덩어리 빠른 쌍의 실제 운동 변화 합 −(ΔK낱개 + ΔK덩어리)를 6번 칸에 (그 쌍에서 센 열 COLL_EX와 맞대 보기)
    if (ED_PAIR && EDIAG && gB >= 0 && ledPh) { let cS = CELL_M * 60.0 * u.sub; let dvb = gImpB / max(gImpN, 1.0) * dvcK; let vb = ld(gB, 0).zw;
      let dKl = 0.5 * mass * (dot(vel + dvb, vel + dvb) - dot(vel, vel)); let dKb = -dot(dvb * mass, vb);
      let q = -(dKl + dKb) * 1e-3 * cS * cS; edAdd(6u, select(q, -q, ED_PAIRN)); }
    if (COLL_EX && gImpN > 0.0 && dot(gD, gD) > 0.0) { let sK = dvcK / gImpN; let cS = CELL_M * 60.0 * u.sub; let hJ = mass * 1e-3 * cS * cS * (sK * gW - 0.5 * dot(gImp * sK, gD * sK) - 0.5 * mass * sK * sK * gM); if (hJ > 0.0) { dTe += hJ / max(Ci, 0.1); edAdd(27u, hJ); edAdd(72u, hJ); } }
    if (edM) { let k = dot(vel, vel); edSt(edB, k - edKs, mass); edKs = k; }
    let edK1 = dot(vel, vel);
    if (edM0) { let cS = CELL_M * 60.0 * u.sub; let v1 = vel + dvc; let q = 0.5 * mass * 1e-3 * cS * cS;
      let wB = dot(v1, edAB * dt) + 0.5 * dot(edAB * dt, edAB * dt); let wF = dot(v1, edAF * dt) + 0.5 * dot(edAF * dt, edAF * dt); let wL = dot(v1, edAL * dt) + 0.5 * dot(edAL * dt, edAL * dt);
      edAdd(62u, -2.0 * q * wB); edAdd(63u, 2.0 * q * wB); edAdd(64u, -2.0 * q * wF); edAdd(65u, 2.0 * q * wF); edAdd(66u, -2.0 * q * wL); edAdd(67u, 2.0 * q * wL);
      if (kind == 3) { edAdd(68u, q * (dot(vel, vel) - dot(v1 + (acc - accC) * dt, v1 + (acc - accC) * dt))); } }
    vel += dvc + (acc - accC) * dt;
    if (edM) { let k = dot(vel, vel); let kg = dot(vel - (acc - accC) * dt, vel - (acc - accC) * dt); edSt(edB + 1u, kg - edKs, mass); edSt(edB + 2u, k - kg, mass); edKs = k; if (edM0) { edSt(select(select(75u, 74u, gImpN > 0.0), 73u, dot(gD, gD) > 0.0), kg - edK1, mass); } }
    if (ED_K3 && edM0 && k3c != 0u) { let cS = CELL_M * 60.0 * u.sub; let un = 0.5 * mass * 1e-3 * cS * cS * (edK0 - dot(vel, vel)) - (dTe + dT * dt) * Ci; var sl = 81u; if (k3c == 1u) { sl = 76u; } else if (k3c == 2u) { sl = 77u; } else if (k3c == 3u) { sl = 78u; } else if (k3c == 4u) { sl = 79u; } else if (k3c == 5u) { sl = 82u; } else if (k3c == 6u) { sl = 83u; } edAdd(sl, un); }
    vel += tearDv;
    // 고정된 판·벽 쪽으로 남은 법선 속도는 지운다 (조각 무더기가 뒤에서 밀어도, 깨지지 않은 고정 장갑 속으로 스며들지 않는다)
    // 고체·낱알 조각만: 기체·액체는 원래대로 (고체 벽 기체 막기는 airwall이 따로 맡는다)
    // 지운 속도의 운동 에너지는 열로 (WALL_HEAT): 고정 판과 탄 사이에 낀 조각이 탄을 세운 일이 열 없이 사라지지 않게
    if (!inBody && kind <= 2 && length(wallN) > 0.3) { let wn = normalize(wallN); let vw = dot(vel, wn); if (vw > 0.0) { vel -= wn * vw; if (WALL_HEAT) { let vm = vw * CELL_M * 60.0 * u.sub; dTe += 0.5 * mass * 1e-3 * vm * vm / max(Ci, 0.1); if (EDIAG && ED_SHP) { edAdd(82u, 0.5 * mass * 1e-3 * vm * vm); } } } }
    // 안전장치: 값이 깨지면(NaN·무한대) 멈춘다
    if (!(abs(vel.x) < 1e12 && abs(vel.y) < 1e12)) { vel = vec2<f32>(0.0); }
    let vc = select(VCAP, u.vcap, u.vcap > 0.0); let sp = length(vel); if (sp > vc) { if (EDIAG) { let cS = CELL_M * 60.0 * u.sub; edAdd(6u, 0.5 * mass * 1e-3 * cS * cS * (sp * sp - vc * vc)); } vel *= vc / sp; }
    // 한 세부단계에 0.5칸 넘게 움직이지 않는다 (칸 건너뛰기 방지). 속도는 그대로 두고 엔진이 다음 프레임부터 단계를 쪼갠다
    var mv = vel * dt; let ml = length(mv);
    // 홀로 날 수 있는 빠른 낱개 조각 후보(덩어리 아님, 고정 아님, 기본 세부 단계에 0.45칸 넘게): 번호만 solo 목록에 넣는다.
    // 덩어리 번호가 남은 깨진 조각(F_BROKEN, 강체 맞춤에서 빠진 낱개)도 넣는다 (SOLO_BROKEN): 폭약이 판 겉면을 2 km/s로 떼어 내면 그 조각 하나 때문에 두세 프레임을 100배 넘게 쪼갰다
    // 이웃 보기와 칸 격자 행진은 solo.wgsl이 phys 뒤에 후보만 따로 한다 (여기 이웃 고리에 넣으면 낱개가 없는 평소 장면도 phys가 느려졌다)
    let cand = SOLO_MARCH && (u32(u.pad3) & 32u) != 0u && length(vel) > 0.45 && !inBody && (grp < 0.5 || (SOLO_BROKEN && broken)) && kind >= 1 && kind <= 3 && !pinned && !fixedMat && u.edge != 2;
    let dClamp = solid && !broken && grp < 0.5 && ductM(mat) && (u32(u.pad2) & 65536u) == 0u;
    if (cand) { let k = atomicAdd(&sol[0], 1u); if (k == 0u) { atomicAdd(&sol[4], 1u); } if (k + 5u < arrayLength(&sol)) { if (k % 64u == 0u) { atomicAdd(&sol[1], 1u); } atomicStore(&sol[k + 5u], u32(i) | select(0u, 0x80000000u, dClamp)); } }
    if (ml > 0.5) { mv *= 0.5 / ml;
      // 덩어리에서 풀려나 결합으로만 이어진 금속 입자는 한 단계 이동 상한을 넘는 속도를 갖지 않는다 (위치만 막고 속도를 남기면 결합·접촉 용수철이
      // 다음 단계에 그 차이를 다시 밀어 키운다: 박혀 끼인 탄·판이 큰 단계(dt=1)에서 수십 m/s로 튀며 운동 에너지가 생기고 그게 열이 되었다)
      if (dClamp) { if (EDIAG) { let cS = CELL_M * 60.0 * u.sub; edAdd(6u, 0.5 * mass * 1e-3 * cS * cS * dot(vel, vel) * (1.0 - 0.25 / (ml * ml))); } vel *= 0.5 / ml; } }   // 후보여도 금속 낱개 상한은 예전대로
    pos += mv;
    if (PSEP) { if (PSEP_BLOCK && psepI && dot(sepD, sepD) > 1e-12) {
      // PSEP_BLOCK 막는 쪽(겹친 금속 아닌 고체·고정 입자 방향 합)은 밀어낼 게 있는 입자만 여기서 따로 모은다 (접촉 고리 안 변수가 모든 입자 비용이 됐다)
      var sepB = vec2<f32>(0.0);
      for (var dy = -1; dy <= 1; dy++) { for (var dx = -1; dx <= 1; dx++) {
        let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
        let cell = (cc.y * W + cc.x) * GSTR; let cnt = min(grid[cell], GCAP);
        for (var L = 0u; L < cnt; L++) {
          let j = i32(grid[gE(cell, L)]) - 1; if (j < 0 || j == i) { continue; }
          let dd = ld(j, 0).xy - P.xy; let r = length(dd); if (r >= 1.2 || r <= 1e-4) { continue; }
          let Qj = ld(j, 1); let mj = ri(Qj.x); if (mj == 0) { continue; } let n0 = MT(mj, 0);
          if ((ri(n0.x) == 1 || (ri(ld(j, 2).y) & F_PIN) != 0) && !metalLike(mj, Qj.w)) { sepB += dd / r; }
        }
      } }
      let bl = length(sepB); if (bl > 1e-4) { let bn = sepB / bl; let tw = dot(sepD, bn); if (tw > 0.0) { sepD -= bn * tw; } } } let sl = length(sepD); if (sl > 1e-6) { pos += sepD * min(PSEP_K, PSEP_MAX / sl); } }
    // CROWD: 한 칸에 GCAP(7)알 넘게 모이면 넘친 알은 이웃 고리에 안 보여 서로 밀지 않고, 유폭 뒤 피·녹은 금속이 한 칸에 100알 넘게 겹쳐 쌓였다.
    // CROWD_N알을 넘는 칸의 낱개는 덜 붐비는 옆 칸(멀쩡한 덩어리·고정 입자가 없는 칸)으로 자리만 조금씩 옮긴다. 방향은 알마다 달리 골라 무더기째 옮겨 가지 않게
    if (CROWD && !inBody && kind >= 1 && kind <= 3 && c.x >= 0 && c.y >= 0 && c.x < W && c.y < H) {
      let nHere = grid[(c.y * W + c.x) * GSTR];
      if (nHere > CROWD_N) {
        let k0 = i32(hq(i, 53) * 4.0);
        for (var t = 0; t < 4; t++) {
          let b = (k0 + t) % 4; let dv = select(vec2<f32>(0.0, f32(b * 2 - 5)), vec2<f32>(f32(b * 2 - 1), 0.0), b < 2); let q = c + vec2<i32>(dv);   // 상하좌우만: 대각선은 얇은 벽 모서리를 넘을 수 있다
          if (q.x < 0 || q.y < 0 || q.x >= W || q.y >= H) { continue; }
          let cell = (q.y * W + q.x) * GSTR; let cn = grid[cell]; if (cn * 4u > nHere * 3u) { continue; }
          var ok = true;
          for (var L = 0u; L < min(cn, GCAP); L++) { let j = i32(grid[gE(cell, L)]) - 1; if (j < 0) { continue; } let Rj = ld(j, 2); let fj = ri(Rj.y); if ((fj & F_PIN) != 0 || (Rj.x > 0.5 && (fj & F_BROKEN) == 0)) { ok = false; break; } }
          if (ok) { pos += dv * 0.2; break; }
        }
      }
    }
    if (u.edge == 2) { pos = vec2<f32>(fmod(pos.x, f32(W)), fmod(pos.y, f32(H))); } // 가장자리 이어짐 (world.rs)
    else if (pos.x < 0.5 || pos.x > f32(W) - 0.5 || pos.y < 0.5 || pos.y > f32(H) - 0.5) {
      let edV = dot(vel, vel);
      if (u.edge == 1) { die = true; }
      // 되튀는 속도 상한: 낱개 고체·가루는 탄성 한계 속도(velEl, 몇 m/s)까지만. 빠른 조각은 한 단계에 0.5칸씩 움직여 겹침 스프링보다 먼저 여기 걸리는데,
      // 예전엔 속도와 상관없이 30%를 되돌려 1000 m/s 조각이 300 m/s로 화면을 거꾸로 가로질렀다 (그린 고정 벽에서는 10 m/s 안팎으로 멈춤)
      // 액체(녹은 금속 포함)도 화면 끝에 30%로 튀지 않는다: 폭발 뒤 260 m/s 녹은 강철이 화면 끝에서 −79 m/s로 되돌아왔다 (EDGE_LIQ_OLD=1이면 예전)
      // 금속 증기·금속 플라스마(aux = 고체·액체 원래 재질)도: 화면 끝에 닿은 텅스텐 증기가 e 0.22로 291 m/s 되돌아왔다 (식으면 다시 금속 조각이 된다)
      let edgeOb = ri(aux); let edgeMetalGas = EDGE_LIQ && (mat == M_VAPOR || mat == M_PLASMA) && edgeOb > 0 && edgeOb < NM && ri(MT(edgeOb, 0).x) <= 3;
      var rb = 1e30; if (EDGE_CAP && !inBody && (kind == 1 || kind == 2 || (kind == 3 && EDGE_LIQ) || edgeMetalGas)) { rb = max(1.0 / (CELL_M * 60.0 * max(u.sub, 1.0)), velEl(mat)); }
      // EDGE_BODY: 덩어리 입자도 화면 끝에서 되튀는 속도는 약 1 m/s까지만 (EDGE_BODY_OLD=1이면 예전 30%)
      if (EDGE_BODY && inBody) { rb = 1.0 / (CELL_M * 60.0 * max(u.sub, 1.0)); }
      let edV0 = vel;
      if (pos.x < 0.5) { pos.x = 0.5; vel.x = min(abs(vel.x) * 0.3, rb); }
      if (pos.x > f32(W) - 0.5) { pos.x = f32(W) - 0.5; vel.x = -min(abs(vel.x) * 0.3, rb); }
      if (pos.y < 0.5) { pos.y = 0.5; vel.y = min(abs(vel.y) * 0.3, rb); }
      if (pos.y > f32(H) - 0.5) { pos.y = f32(H) - 0.5; vel.y = -min(abs(vel.y) * 0.3, rb); vel.x *= 0.9; }
      // EDGE_FRIC: 화면 끝에 부딪혀 멈춘 만큼(법선 충격) 쿨롱 마찰로 미끄러짐도 준다 (Δv접선 = μ·Δv법선). 예전엔 자리만 막고 마찰을 안 줘,
      // 유폭 조각이 화면 끝을 따라 1~2 km/s로 끝없이 미끄러져 다녔고 그 한 알이 세부 단계를 100배 넘게 부르게 했다. 잃은 운동 에너지는 아래 EDGE_HEAT가 열로 셈한다
      if (EDGE_FRIC && !inBody && kind <= 3) {
        let dn = abs(edV0 - vel); let mu = m1.w;
        if (dn.x > 0.0) { vel.y -= sign(vel.y) * min(abs(vel.y), mu * dn.x); }
        if (dn.y > 0.0) { vel.x -= sign(vel.x) * min(abs(vel.x), mu * dn.y); }
      }
      if (EDIAG) { let cS = CELL_M * 60.0 * u.sub; edAdd(7u, 0.5 * mass * 1e-3 * cS * cS * (edV - dot(vel, vel))); }
      // EDGE_HEAT: 화면 끝은 세계의 끝에 선 강철 벽으로 본다. 되튐 상한으로 지운 운동 에너지는 부딪힌 두 쪽의 소성 일·마찰 열이다:
      // 입자는 벽과 항복 강도로 나눈 몫(덩어리 벽 열 WALL_YREF와 같은 규칙)을 dTe로 받고, 나머지는 벽으로 빠져나간 열 장부(LST_WQ)에 적는다.
      // 예전엔 열 없이 사라져 슬로(DT 0.1) 납 350 → 3칸 양끝고정 판에서 풀린 납이 화면 끝에 닿으며 4 kJ가 없어졌다(열 비율 0.02). EDGE_HEAT_OFF=1이면 예전
      if (EDGE_HEAT && !die && !inBody) {   // 덩어리 입자는 shape WALL_KE가 벽 몫 열을 셈한다
        let cS = CELL_M * 60.0 * u.sub; let dKe = max(0.5 * mass * 1e-3 * cS * cS * (edV - dot(vel, vel)), 0.0);
        let sh = select(WALL_YREF / (max(m1.x, 0.0) + WALL_YREF), 1.0, WALL_FULL);
        dTe += dKe * sh / max(Ci, 0.1); if (EDIAG && ED_SHP) { edAdd(83u, dKe * sh); } 
        let q = u32(min(dKe * (1.0 - sh) * 100.0 + 0.5, 4.0e9)); if (q > 0u) { let old = atomicAdd(&lst[LST_WQ], q); if (old + q < old) { atomicAdd(&lst[LST_WQ + 1u], 1u); } }
      }
    }
  } else if (pinned || fixedMat) { if (EDIAG) { let cS = CELL_M * 60.0 * u.sub; edAdd(24u, 0.5 * mass * 1e-3 * cS * cS * dot(vel, vel)); } vel = vec2<f32>(0.0); }
  // ---- 열, 상태, 반응
  // 한 단계에 이웃 온도를 넘어서지 않게 (이웃이 많고 열용량 차가 클 때만 줄어든다)
  if (condK * dt > 0.85 && (u32(u.pad2) & 256u) == 0u) { condT *= 0.85 / (condK * dt); }
  dT += condT;
  if (DAMP_HEAT && dHd > 0.0) { dTe += dHd / max(Ci, 0.1); edAdd(25u, dHd); }
  T += dT * dt + dTe; edAdd(19u, (dT * dt + dTe) * Ci); if (edN) { edAdd(56u, dTe * Ci); edAdd(57u, (dT - condT) * dt * Ci); edAdd(58u, condT * dt * Ci); }
  // 얇은 전단 띠 (표시만): 금속이 찢기고 크게 휠 때 소성 일은 실제로는 두께 BAND_D(약 0.5 mm)의 띠에 몰려 그 띠만 하얗게 달아오른다.
  // 입자(1.09 cm) 평균 온도 T에는 이미 다 더했다. 여기서는 최근에 받은 소성 열 몫을 R.w(칠하지 않은 입자만, 음수로)에 따로 들고 있다가
  // 띠가 주변으로 열을 빼앗기는 시간 τ = δ²/α (강철 열확산율 약 1.2e-5 m²/s → 약 0.02초)로 줄인다. 그리는 쪽(draw.wgsl)이 띠 온도 = T + 이 몫 × (칸 / δ)로 빛을 더한다
  if ((solid && ductM(mat) && deco <= 0.0) || (MPM_BAND && deco < 0.0)) {   // MPM_BAND: 찢겨 깨진 조각도 띠 몫이 식어 없어지게
    let dts = dt / (60.0 * u.sub);
    if (BAND_TAIL) { deco = btStep(deco, dts, hq(i, 61)); let qa = select(0.0, dTpl * dt, solid && ductM(mat)); if (qa > 0.0) { deco = btAdd(deco, qa, hq(i, 62)); } }
    else {
    var band = -deco * exp(-dts / BAND_TAU) + select(0.0, dTpl * dt, solid && ductM(mat));
    if (band < 0.3) { band = 0.0; }
    deco = -band; }
  }
  // 공기로 식기·데워지기 (복사 εσT⁴ + 대류 h·ΔT): 공기에 드러난 면에 비례 (이웃이 4개면 덩어리 속이라 안 닿음).
  // 입자 하나 = CELL_M 정육면체, 세부단계 하나 = dt/(60·sub) 초, 열용량 Ci(heatC, J/K).
  // 복사는 멀리(주변 온도의 세계)로 나가고, 대류는 그 자리 공기 칸(airtemp)과 주고받는다: 입자가 잃은 만큼 공기가 얻는다(µJ 정수로 맞춤).
  // 기체·불은 공기와 섞여 있으니 드러난 면 전체, 대류 계수도 크게.
  if (kind >= 1 && !fixedMat && !frozen && m5.y <= -9000.0) {
    let ac = clamp(vec2<i32>(floor(pos / 4.0)), vec2<i32>(0), vec2<i32>(W / 4 - 1, H / 4 - 1));
    let ai = ac.y * (W / 4) + ac.x;
    let atc = airTC[ai]; let Ta = atc.x;
    let ex = select(clamp(1.0 - nNb / 4.0, 0.0, 1.0), 1.0, kind >= 4);
    if (ex > 0.0 && (abs(T - Ta) > 0.05 || abs(T - AMB) > 0.5)) {
      let A = ex * 6.0 * CELL_M * CELL_M;
      let ts = dt / (60.0 * u.sub);
      let Cp = max(Ci, 0.05);
      // 대류: 한 단계에 두 쪽 온도가 엇갈리지 않게 (공기 칸은 한 프레임 동안 이 값으로 고정이라 프레임당 몫으로 나눈다)
      var qc = A * select(10.0, 25.0, kind >= 4) * (T - Ta) * ts;
      // 한 공기 칸에 입자가 16개까지 들어가니 칸 열용량의 1/16씩만: 입자가 빽빽한 칸(공기가 거의 없는 칸)이 한 프레임에 넘치게 데워지지 않게
      let lim = 0.25 * min(Cp, atc.y / 16.0) * abs(T - Ta) * dt / u.sub;
      qc = clamp(qc, -lim, lim);
      let qi = i32(round(qc * 1e6));
      if (qi != 0) { atomicAdd(&airAcc[ai], qi); T -= f32(qi) * 1e-6 / Cp; }
      if (kind <= 3) {
        let tk = max(T, -270.0) + 273.15; let ta = AMB + 273.15;
        let dTr = A * 0.8 * 5.67e-8 * (tk * tk * tk * tk - ta * ta * ta * ta) * ts / Cp;
        if (T > AMB) { T = max(T - dTr, AMB); } else { T = min(T - dTr, AMB); }
      }
    }
  }
  if (m5.y > -9000.0) { T = m5.y; }
  T = clamp(T, -273.0, 9000.0);
  var burning = (fl & F_BURN) != 0;
  let ign = m2.z; let burnT = m2.w;
  // 폭연 폭약(흑색 화약, 가연 가스, 수소): 불이 붙으면 잠깐 타다가 터진다. 타는 열이 옆으로 번져 줄처럼 탄다
  let ex0 = EX(mat, 0); let defl = ex0.w > 0.0 && m3.y > 0.0;
  let lit = defl && burning; var deflGo = false;
  // 옆 불꽃에 옮겨붙는 것도 게임 시간으로: dt=1 세부 단계 하나에 한 번 꼴 (슬로모션에서 세부 단계마다 옮겨붙으면 불꽃이 게임 시간으로 더 빨리 번졌다)
  // 화약 가스가 차지한 칸(propgas 주인 지도)이 내 둘레 칸이면 뜨거운 가스가 알갱이 겉에 닿은 것: 가스 입자 자체가 압력에 밀려 멀어져도 옮겨붙는다
  if (pgOn && defl && !lit && !frozen) {
    let pc = vec2<i32>(floor(pos));
    for (var dd = 0; dd < 4; dd++) {
      let q = pc + vec2<i32>(select(0, select(-1, 1, dd == 0), dd < 2), select(0, select(-1, 1, dd == 2), dd >= 2));
      if (q.x < 0 || q.y < 0 || q.x >= W || q.y >= H) { continue; }
      let o = pix[(q.y * W + q.x) * 4]; if (o == 0xFFFFFFFFu) { continue; }
      let j = i32(o & 0xFFFFFu); if (u32(j) >= u.count) { continue; }
      let Qj = ld(j, 1); if (ri(Qj.x) == M_PGAS && Qj.y > 300.0) { flameNear = true; pgNb = max(pgNb, ld(j, 5).w); }
    }
  }
  if (!lit && defl && flameNear && !frozen && hq(i, 71) < dt * max(1.0, sqrt(pgNb / 10.0))) { detonate = true; }
  // 타는 시간(aux, dt=1 세부 단계 수)은 게임 시간으로 준다 (예전엔 세부 단계마다 1씩 줄어 슬로모션 10%에서 화약이 게임 시간으로 5배 빨리 탔다)
  if (lit && !frozen) { aux -= dt; T = max(T, max(ign + 80.0, ex0.x * 0.5)); if (aux <= 0.0) { deflGo = true; detonate = true; } }
  if (!frozen) {
    if (sparkNear && (ign > 0.0 || m3.y > 0.0) && m7.z < 0.5 && mat != M_EL_H) { if (m3.y > 0.0) { detonate = true; } else if (burnT > 0.0 || mat == M_FGAS) { T = max(T, ign + 20.0); } }
    // BIO_BURN: 젖은 인체 조직은 100°C에서 물기부터 마른다. 그 위 열은 온도 대신 aux에 모은다(잠열). 다 마르면(aux = 마를 열) 온도가 다시 오르고
    // 그 뒤에야 불이 붙는다. 마른 물기는 증기로 빠져나간 몫인데, 입자 질량은 표 값으로 정해져 있어 다 탈 때 그 몫만큼(확률) 김 입자가 된다(아래)
    let bioDry = select(0.0, bioDryJ(mat, mass), BIO_BURN && bio && kind == 1);
    if (bioDry > 0.0 && !burning && aux >= 0.0 && aux < bioDry && T > 100.0) {
      aux += (T - 100.0) * Ci; T = 100.0;
      if (aux > bioDry) { T = 100.0 + (aux - bioDry) / Ci; aux = bioDry; }
    }
    if (ign > 0.0 && T > ign && !burning && (bioDry <= 0.0 || aux >= bioDry - 0.01)) {
      if (m3.y > 0.0) { detonate = true; }
      else if (mat == M_THERMITE) { newMat = M_MOLTEN; aux = f32(M_STEEL); T = 2800.0; }
      else if (burnT > 0.0) { burning = true; fl |= F_BURN; aux = burnT * 60.0 * u.sub * (0.6 + h1(fi + 31.0) * 0.8); }
    }
    if (burning && !defl) {
      // 탄 연료만큼만 열을 낸다 (온도를 붙잡아 두지 않는다). 연소열/비열: 나무 약 15 MJ/kg ÷ 1.7 kJ/kg·K ≈ 8,800 K 분량을
      // 연료 전체(burnT초 분량)에 걸쳐 내고, 대부분은 복사·대류·전도로 빠져나간다. 온도는 불꽃 온도(+산소 많으면 300°C)를 넘지 않는다. 연료가 다 타면 열도 끝난다.
      let tfl = select(750.0, m10.z, m10.z > 0.0) + select(0.0, 300.0, oxNear);
      let df = select(1.0, 3.0, oxNear) * dt;
      let bK = select(8800.0, burnK(mat), BIO_BURN);
      T = max(T, min(T + bK * df / max(burnT * 60.0 * u.sub, 1.0), tfl)); aux -= df;
      if (kind == 1 && h1(fi + f32(u.step) * 0.37) < 0.002) { fl |= F_BROKEN; }
      if (aux <= 0.0) {
        newMat = select(M_SMOKE, M_FIRE, burnT < 1.0 || h1(fi + 41.0) < 0.6);
        if (mat == M_DUFRAG) { newMat = M_DUOX; } // 다 탄 열화 우라늄 조각은 산화 우라늄 가루로 남는다
        // 다 탄 인체 조직: 마를 때 빠져나간 물기(입자 질량 중 물 g 몫)는 김으로 (김 입자 하나 = 물 1 g. 잠열은 김이 들고 있다가 맺힐 때 돌려준다)
        if (BIO_BURN && bio && h1(fi + 53.0) < bioWaterF(mat) * mass) { newMat = M_STEAM; T = max(T, 100.0); }
        aux = select((40.0 + h1(fi) * 80.0) * u.sub, (8.0 + h1(fi) * 16.0) * u.sub, newMat == M_FIRE); fl &= ~F_BURN;
      }
    }
    // 잠열: 끓는점(녹는점)을 넘는 열은 온도 대신 aux에 모은다. 잠열만큼 다 모여야 상태가 바뀌고, 다시 식으면 돌려준다
    // 물 종류 aux: + = 기화에 받은 열, - = 어는 데 잃은 열(물만. 피·소금물은 예전처럼 어는점에서 바로 언다). 얼음 aux = 녹는 데 받은 열. 증기 aux = 응결하며 잃은 열
    let bw = boilW(mat);
    if (bw > 0.0 && (fl & F_DET) == 0) {
      if (T > bw) { aux += (T - bw) * Ci; T = bw; }
      else if (aux > 0.0) { let g = min(aux, (bw - T) * Ci); aux -= g; T += g / Ci; }
      if (mat == M_WATER && T < 0.0) { aux -= (0.0 - T) * Ci; T = 0.0; }
      else if (aux < 0.0) { let g = min(-aux, T * Ci); aux += g; T -= g / Ci; }
      if (aux >= L_VAP) { newMat = select(M_STEAM, M_SALT, mat == M_BRINE && h1(fi) < 0.3); T = bw + (aux - L_VAP) / heatC0(M_STEAM, 4, 0.0); aux = 0.0; }
      else if (aux <= -L_FUS) { newMat = M_ICE; T = (aux + L_FUS) / heatC0(M_ICE, 1, 0.0); aux = 0.0; }
    }
    if (mat == M_ICE) {
      if (T > 0.0) { aux += T * Ci; T = 0.0; } else if (aux > 0.0) { let g = min(aux, -T * Ci); aux -= g; T += g / Ci; }
      if (aux >= L_FUS) { newMat = M_WATER; T = (aux - L_FUS) / heatC0(M_WATER, 3, 0.0); aux = 0.0; }
    }
    if (mat == M_STEAM) {
      // 공기와 섞이며 식는다 (연기보다 느리게): 이 열은 시뮬레이션 밖 공기로 간다
      T = AMB + (T - AMB) * (1.0 - 0.1 * dt / u.sub);
      // 100°C 아래로 식기 시작한 김: 그 자리 공기가 포화되지 않았으면(이슬점 < 공기 온도) 물방울이 되지 않고 공기 속 수증기로 섞인다.
      // 질량은 공기 칸 수증기(vpool, 정수 µg)로 옮기고 입자는 없앤다. 김 입자 하나는 물 입자 하나가 끓은 것이라 물 입자 질량만큼 넣는다 (맺히면 물 입자 하나로 돌아온다). 잠열은 수증기가 들고 있다가 맺힐 때 물방울에 돌아온다.
      // 포화된 공기에서는 예전처럼 맺혀 물이 된다 (공기가 더 못 담으니 김이 비·안개로 떨어진다)
      if (T < 100.0 && aux <= 0.0 && !frozen) {
        let vc = clamp(vec2<i32>(floor(pos / 4.0)), vec2<i32>(0), vec2<i32>(W / 4 - 1, H / 4 - 1));
        let vi = vc.y * (W / 4) + vc.x;
        if (hum[vi].y < airTC[vi].x - 0.5) { atomicAdd(&vpool[vi], i32(round(MT(M_WATER, 0).y * 1e6))); die = true; }
      }
      if (T < 100.0) { aux += (100.0 - T) * Ci; T = 100.0; } else if (aux > 0.0) { let g = min(aux, (T - 100.0) * Ci); aux -= g; T -= g / Ci; }
      if (aux >= L_VAP && !die) { newMat = M_WATER; T = 100.0 - (aux - L_VAP) / heatC0(M_WATER, 3, 0.0); aux = 0.0; }
    }
    if (mat == M_FIRE) { aux -= dt; if (aux <= 0.0) { newMat = M_SMOKE; aux = (40.0 + h1(fi + 3.0) * 100.0) * u.sub; } }
    else if (mat == M_SMOKE) { aux -= select(dt, dt / (60.0 * u.sub), (fl & F_PSMOKE) != 0); if (aux <= 0.0) { die = true; } }
    else if (mat == M_BLOOD) { if (T < -2.0) { newMat = M_ICE; } }
    else if (mat == M_SNOW) { if (T > 2.0) { newMat = M_WATER; } }
    else if (mat == M_BRINE) {
      if (T < -20.0) { newMat = M_ICE; }
      if (elec >= 16.5 && h1(fi + f32(u.step)) < 0.004) { newMat = M_FGAS; }
    }
    else if (mat == M_CRYO) { if (T > -185.0 && h1(fi + f32(u.step)) < 0.004) { die = true; } }
    else if (mat == M_SAND) { if (T > 1600.0) { newMat = M_MOLTEN; aux = f32(M_GLASS); } }
    else if (mat == M_MOLTEN) {
      var o = ri(aux); if (o <= 0) { o = M_STONE; } let ok = ri(MT(o, 0).x); var mt = MT(o, 2).x; let bp = MT(o, 10).x;
      // 액화 기체: 끓는점 위면 다시 기체, 녹는점(표 2번 칸 x) 아래면 언다
      if (ok == 4) { if (T > bp + 2.0) { newMat = o; } else if (mt != 0.0 && T < mt - 1.0) { newMat = M_FROZEN; aux = f32(o); } }
      else if (bp != 0.0 && T > bp) { newMat = M_VAPOR; aux = f32(o); }
      else if (ok == 3) { newMat = o; }
      // 굳는 온도는 녹는점보다 조금 아래(녹는점에 비례, 최대 60°C): 갈륨·세슘처럼 녹는점 낮은 금속이 상온에서 액체로 남지 않게
      else { if (mt < 1.0) { mt = 1100.0; } if (T < mt - min(60.0, 4.0 + abs(mt) * 0.03)) { newMat = o; if (ok == 1) { fl |= F_FUSE; grp = 0.0; } } }
    }
    else if (mat == M_VAPOR) {
      let o = ri(aux);
      if (o <= 0) { die = true; } else {
        let bp = MT(o, 10).x; let ok = ri(MT(o, 0).x);
        // 승화 물질(녹는점 없음: 흑연, 다이아몬드, 비소)은 액체를 거치지 않고 바로 고체로
        if (T < bp - 20.0) { if (ok == 3 || (ok <= 2 && MT(o, 2).x <= 0.0)) { newMat = o; } else { newMat = M_MOLTEN; aux = f32(o); } }
      }
    }
    else if (mat == M_FROZEN) {
      // 언 액체·기체: 녹는점을 넘으면 액체로 (기체였던 것은 액화 상태로)
      let o = ri(aux);
      if (o <= 0) { die = true; } else if (T > MT(o, 2).x + 1.0) { if (ri(MT(o, 0).x) == 3) { newMat = o; } else { newMat = M_MOLTEN; aux = f32(o); } }
    }
    let hyperB = HYPER_V > 0.0 && kind == 1 && grp > 0.5 && (fl & F_BROKEN) == 0 && max(length(P.zw), length(vel)) >= ms2c(HYPER_V);   // 초고속 탄 몸 (common.wgsl HYPER_V)
    if (newMat < 0 && m10.w > 0.0 && mat != M_MOLTEN && mat != M_VAPOR && aux > 6.0) { die = true; }
    if (newMat < 0 && m10.x != 0.0) {
      if (kind == 3 && mat != M_MOLTEN && T > m10.x) { newMat = M_VAPOR; aux = f32(mat); }
      else if (kind == 4 && mat != M_VAPOR && T < m10.x - 2.0) { newMat = M_MOLTEN; aux = f32(mat); }
      else if (kind <= 2 && !hyperB && m2.x <= 0.0 && T > m10.x) { newMat = M_VAPOR; aux = f32(mat); }
    }
    // 액체 원소(수은, 브로민)는 녹는점 아래에서 언다
    if (newMat < 0 && kind == 3 && mat != M_MOLTEN && m2.x != 0.0 && T < m2.x - 1.0) { newMat = M_FROZEN; aux = f32(mat); }
    if (newMat < 0 && m8.x > 0.0 && hq(i, 11) < 0.001 && hq(i, 13) < m8.x * 1000.0 * dt) { newMat = ri(m8.y); T += 40.0; }
    T += m8.z * dt;
    // 백린: 공기 중에서 천천히 산화하며 스스로 데워져 발화점(34°C)을 넘는다. 물에 잠겨 있으면 그대로
    if (mat == M_EL_P && !wetNear && !burning) { T += 0.004 * dt; }
    // 녹은 열화 우라늄은 공기 중에서 불티로 흩어져 탄다 (자연 발화성): 튀는 방울은 곧바로, 고인 것은 겉에서 천천히
    if (newMat < 0 && mat == M_MOLTEN && baseMat == M_DU && !wetNear && hq(i, 29) < select(0.0003, 0.03, length(vel) > 0.05) * dt) { newMat = M_DUFRAG; }
    if (wreact && newMat < 0) { fl |= F_DET; aux = 1000.0 + f32(baseMat); newMat = M_FIRE; T = max(T, 900.0); }
    // 성형 작약 분류(F_JET)는 녹는점 근처에서도 늘어나는 금속 줄기로 남는다
    if (newMat < 0 && kind <= 2 && m2.x > 0.0 && T > m2.x && mat != M_MOLTEN && mat != M_FROZEN && (fl & F_JET) == 0 && !hyperB) { newMat = M_MOLTEN; aux = select(f32(mat), m2.y, m2.y > 0.5); }
    if (mat == M_CELL && (u.step % 32) == 0) { elec = 20.0; }
    if (m3.w > 0.5) {
      if (elec >= 16.5) { T += m4.x; }
      if (elec < 0.5 && elecHit) { elec = 20.0; }
      else if (elec > 0.5) { elec -= 1.0; if (abs(elec - 16.0) < 0.5) { elec = 6.0; } }
    } else { elec = 0.0; }
    // 신관은 쏜 탄에서만 걸린다(실제 신관은 발사 충격으로 장전): 맞기 전 이 입자가 100 m/s 넘게 날고 있었을 때만 적는다. 선반에 놓인 탄은 파편에 맞아도 예전처럼 장약이 직접 맞아야 터진다
    if (FUZE_BODY && grp > 0.5 && vImp > ms2c(2.0) && length(P.zw) >= ms2c(100.0)) {
      let k = SLP_FZ + (u.step & 1) * GSW * GSW + gIdx(grp); let st16 = u32(u.step) & 0xFFFFu;
      let sp = u32(clamp(vImp * CELL_M * 60.0 * u.sub * 0.5, 0.0, 65535.0)); let old = slp[k];
      if ((old >> 16u) != st16 || (old & 0xFFFFu) < sp) { slp[k] = (st16 << 16u) | sp; }
    }
    // 충격 기폭: 감도 속도를 넘게 부딪히면 체력과 상관없이 터진다 (충격파가 폭약을 직접 기폭. 세부단계를 쪼개도 같게)
    var shockOk = vImp * CELL_M * 60.0 * u.sub >= shockV(mat);
    // 성형 작약탄은 머리 신관(압전)이 있어 빗맞아도 맞닿는 순간 터진다: 탄 몸이 FUZE_HEATC_V(기본 150 m/s) 넘게 부딪히면 (장약 자체 충격 감도 1000 m/s와 따로).
    // 예전엔 비스듬한 앞판에 1050~1100 m/s로 맞으면 법선 속도가 문턱 아래라 튕겨 나가며 타기만 했다
    // 탄 몸 충격 신관(FUZE_BODY): 덩어리(쏜 탄) 속 폭약은 자기가 직접 닿지 않아도, 지난 단계에 같은 덩어리의 껍질·머리가 감도 속도를 넘게 부딪혔으면 터진다.
    // 머리 쇠가 먼저 맞아 탄이 느려진 뒤에야 폭약이 표적에 닿으면, 문턱 가까운 속도(성형 작약 1050~1100 m/s)에서 불발했다 (실제 충격파는 쇠 껍질을 타고 장약에 바로 전해진다)
    if (FUZE_BODY && m3.y > 0.0 && grp > 0.5 && !shockOk) {
      let fz = slp[SLP_FZ + ((u.step - 1) & 1) * GSW * GSW + gIdx(grp)];
      if ((fz >> 16u) == (u32(u.step - 1) & 0xFFFFu) && f32(fz & 0xFFFFu) * 2.0 >= select(shockV(mat), FUZE_HEATC_V, mat == M_HEATC)) { shockOk = true; }
    }
    if (m3.y > 0.0 && shockOk && !infinite) { detonate = true; }
    // 폭굉 면이 이 세부 단계에 여기까지 왔다 (detspread.wgsl: 폭속 × 시간만큼 번짐)
    if ((fl0 & F_DETGO) != 0 && m3.y > 0.0 && !infinite && !frozen) { detonate = true; }
    // 판 속 충격 패스(shock.wgsl)를 깨운다: 고폭약이 터지거나 그 생성 가스가 있는 동안 + 64 세부 단계(충격이 판 속을 다 지나갈 때까지)
    if (HE_SHOCK && detonate && EXG(mat).x > 0.0) { atomicMax(&pg[PG_CTL + 7], 64); }
    // 손상
    if (!infinite) {
      if (briS) { hp = 0.0; }
      // 판 속 충격(HE_SHOCK) 손상은 shock.wgsl이 체력(hp)에 넣는다
      hp -= dmg * dt;
      if (hp <= 0.0) {
        // 폭약: 충격으로 부서질 만큼 맞았어도 감도 속도를 넘는 충돌이어야 터진다. 아니면 금만 가고 그대로 남는다
        if (m3.y > 0.0 && (m7.z < 0.5 || cdmg > 0.0) && (shockOk || cdmg <= 0.0)) { detonate = true; }
        else if (m3.y > 0.0) { hp = 0.01; }
        else if (kind == 1 && !broken) {
          fl |= F_BROKEN; fl &= ~F_PIN; pinned = false;
          // BRK_FREE: 덩어리에서 빠졌으니 번호도 지운다 (armor와 같음). 번호가 남으면 빠른 충돌·벽 막기가 '같은 몸'이라며 건너뛰어, 폭압에 깨진 겉면 강철이
          // 565 m/s로 제 몸의 멀쩡한 강철을 지나 맨 아랫줄에 겹쳐 박혔다(간격 0.02칸): 3칸 바닥판이 한 줄만 남아 찢어졌다.
          // 조직도 같다: 뼛조각(가루)에 번호가 남아 큰 몸의 일부로 보이면 벽 막기가 빠져 294 m/s로 멀쩡한 3칸 옆벽을 지나갔다
          if (BRK_FREE) { grp = 0.0; }
          let deb = ri(m5.z); if (deb > 0 && (deb != M_BLOOD || h1(fi + 57.0) < 0.35)) { newMat = deb; } hp = 0.0;
        }
      }
    }
    if (m7.z > 0.5 && cdmg > 4.0 && shockOk) { detonate = true; }
  }
  // ---- 흑색 화약은 불이 붙으면 바로 '화약 가스'(타는 알갱이 + 연소 가스)가 되어 압력에 따라 타고 갇힌 가스 압력으로 민다 (propgas.wgsl).
  // 예전에는 잠깐 뒤 한꺼번에 질량 없는 불꽃이 되어, 포신 속에 갇혀도 포탄을 밀지 못했다 (PG_OFF=1이면 예전 동작)
  if (detonate && (mat == M_GUNPOW || mat == M_SPOW) && !die && (u32(u.pad3) & 1u) == 0u) { detonate = false; newMat = M_PGAS; pgInit = true; T = max(T, EX(mat, 0).x); fl &= ~(F_BURN | F_PIN); if (mat == M_SPOW) { fl |= F_SPG; } }
  // ---- 폭발: 입자 자신이 뜨거운 기체, 파편, 금속 제트가 된다
  if (detonate && defl && !deflGo && !die) {
    detonate = false;
    if (!lit) { fl |= F_BURN; aux = max(1.0, ex0.w * 60.0 * u.sub * (0.5 + h1(fi + 91.0))); T = max(T, ign + 80.0); }
  }
  if (detonate && m3.y > 0.0 && !die) {
    let k = ri(m3.z); let ex1 = EX(mat, 1);
    var so = vec2<f32>(0.0, 1.0); if (length(sameOff) > 0.05) { so = normalize(sameOff); }
    fl |= F_DET; aux = 1000.0 + f32(mat); fl &= ~(F_BURN | F_PIN);
    if (k == 1) { newMat = M_STEEL; fl |= F_BROKEN; let dd = normalize(-so + vec2<f32>(h1(fi + 5.0) - 0.5, h1(fi + 6.0) - 0.5) * 0.9); vel = dd * ms2c(select(1700.0, ex1.x, ex1.x > 0.0)) * (0.7 + 0.3 * h1(fi + 7.0)); T = 400.0; }   // 파편 실제 속도 (EX 표 m/s)
    else if (k == 4) {
      newMat = M_COPPER; fl |= F_BROKEN;
      // 분류 방향: 탄 몸통(같은 덩어리의 다른 재질) 반대쪽 = 탄 머리 쪽. 몸통이 안 보이면 닿은 표적 쪽, 그것도 없으면 같은 재질 반대쪽
      var dir = -so; if (length(tgtOff) > 0.05) { dir = normalize(tgtOff); } if (length(bodyOff) > 0.05) { dir = -normalize(bodyOff); }
      // 깔때기가 축으로 무너지며 가는 분류가 된다: 같은 재질이 있는 쪽(축 쪽)으로 조금 모인다
      let lat = sameOff - dir * dot(sameOff, dir); if (length(lat) > 0.3) { dir = normalize(dir + normalize(lat) * 0.3); }
      vel = dir * ms2c(8000.0); T = 500.0; pinned = false; fl &= ~F_PIN;   // 성형 작약 분류 앞끝 약 8 km/s (VCAP에서 잘림)
    }
    else if (k == 2) { newMat = M_SMOKE; T = -220.0; vel += -so * 0.1; }
    else if (k == 3) { newMat = M_SMOKE; T = 60.0; }
    else if (EXG(mat).x > 0.0 && (u32(u.pad3) & 1u) == 0u && (u.dt * ms2c(HE_VREQ) > HE_CELLS || (pgScene && !pgOn))) {
      // (가스 압력 패스(propgas)가 아직 안 돌고 있어도 미룬다: 엔진은 폭굉 대기(F_DETGO)를 보고서야 그 패스를 켠다. 놓여만 있는 고폭약은 비용이 없게)
      // 세부 단계가 아직 커서(실시간 dt=1이면 생성 가스가 한 단계에 150칸 넘게 날아 표적을 뚫고 지나간다) 터지는 걸 미룬다:
      // 그 빠르기를 엔진에 알려(lst[LST_V]) 다음 묶음부터 세부 단계를 쪼개게 하고, 쪼개진 단계에서 터진다 (실시간에서 한두 프레임 늦음)
      fl = (fl & ~F_DET) | F_DETGO | (fl0 & F_PIN); aux = 0.0; newMat = -1;
      atomicMax(&lst[LST_V], bitcast<u32>(ms2c(HE_VREQ)));
      if (!pgOn) { atomicAdd(&pg[PG_CTL + 1], 1); }   // 다음 단계 가스 압력 패스를 켠다 (그 패스는 지난 단계 가스 입자 수로 켜진다)
    }
    else if (EXG(mat).x > 0.0 && (u32(u.pad3) & 1u) == 0u) {
      // 고폭약: 폭굉 면이 지나간 입자는 그 자리에서 폭발 온도의 생성 가스가 된다 (질량·운동량 그대로, 내부 에너지 = 폭발열).
      // 미는 힘은 화약 가스와 같은 압력 계산(propgas: p = nRT/V, 면마다 p·A)이 준다. 처음 부피는 입자 하나(1 cm³)라 수 GPa
      newMat = M_PGAS; T = ex0.x; fl &= ~F_SPG;
      let n0 = EXG(mat).x; pgL0 = vec4<f32>(n0, 1.0, 0.0, pgPress(n0, T, 1.0) / 1e5); pgInit = true;
    }
    else { newMat = M_FIRE; T = select(2600.0, ex0.x, ex0.x > 0.0); vel += -so * 0.15; }
  }
  // ---- 쓰기
  if (newMat >= 0 && newMat != mat) {
    if (newMat != M_MOLTEN && newMat != M_VAPOR && newMat != M_FROZEN && (fl & F_DET) == 0) { if (!(newMat == M_FIRE || newMat == M_SMOKE)) { aux = 0.0; } }
    hp = MT(newMat, 0).z;
    let nk = ri(MT(newMat, 0).x);
    if (nk != 1) { fl &= ~(F_PIN | F_BROKEN); }
    // 고체가 아닌 것(뼛조각·피 같은 가루·액체)이 된 입자는 덩어리 번호를 버린다: 번호가 남으면 원래 덩어리(머리)와는 '같은 몸'으로 보여
    // 서로 부딪치지 않고 그 속을 지나가, 공 속에 낀 채로 공과 함께 끌려다니며 공을 거꾸로 밀어냈다
    if (nk != 1 && (u32(u.pad2) & 134217728u) == 0u) { grp = 0.0; }
    if (nk == 1 && kind != 1 && (fl & F_BROKEN) == 0) { fl |= F_FUSE; }
    if (newMat == M_STEAM && kind == 3) { fl |= F_VAPOR; vel += vec2<f32>(h1(fi + 31.0) - 0.5, h1(fi + 37.0) - 0.8) * 0.06; }
    mat = newMat;
  }
  // dpo: 덩어리 전체 충격량 추정(맞닿은 입자끼리 평균, gsum이 접촉 수 nC로 나눈다). dpE: 실제로 주고받은 충격량(짓눌림·장부), gsum이 나누지 않고 더한다(xfer[3NP+i], F_DPX)
  var dpo = vec2<f32>(0.0); if (dpN > 0.0) { dpo = dpSum / dpN; }
  // 판 입자(F_LSM)는 강체 맞춤이 아니라 입자마다 받는다: 평균이 아니라 받은 충격량 합 그대로
  if ((fl & F_LSM) != 0 && PLATE_MPM) { dpo = select(dpSum, vec2<f32>(0.0), LSM_NOPAIR); }
  // 판 입자와의 쌍(dpL): 판 입자는 쌍 충격량 ÷ 이 덩어리의 지난 단계 접촉 수(tGS2.w)를 받으니, 덩어리 쪽도 같은 값으로 나눠 실제 충격량 통로(dpE)로 내야
  // 주고받는 운동량이 정확히 같다 (평균 통로로 내면 gsum이 이번 단계 접촉 수로 나눠 차이만큼 운동량이 생기거나 사라졌다). 접촉 수에는 남게 아주 작은 몫만 평균 통로에
  var dpLE = vec2<f32>(0.0);
  if (dot(dpL, dpL) > 0.0) { if (grp > 0.5 && inBody && LSM_FULL) { dpLE = dpL; dpo += dpL * 1e-6; } else if (grp > 0.5 && inBody && LSM_EXACT) { dpLE = dpL / max(textureLoad(tGS2, gTex(grp), 0).w, 1.0); dpo += dpL * 1e-6; } else { dpo += dpL; } }
  var dpE = dpLE;
  // 판 계산(mpm.wgsl)이 닻 입자에 남긴 판 하중: 실제 충격량으로 덩어리에 (표시 z = 1e30)
  if ((fl0 & F_DPX) != 0) { let xm = xfer[3 * XNP() + i]; if (xm.z > 1e29) { dpE += xm.xy; fl |= F_ANCF; } }
  // 덩어리 쌍 열(ebH)·짓누르는 일은 위에서 T에 dTe를 더한 뒤라 따로 모아 끝에서 더한다
  var lateQ = 0.0;
  if (ebH > 0.0) { let q = ebH / max(dpN, 1.0) / max(Ci, 0.1); if (LATE_HEAT) { lateQ += q; } edAdd(17u, ebH / max(dpN, 1.0)); }
  let nCo = nCg(R.x);
  let exOn = (u32(u.pad2) & 4096u) == 0u;
  if (dot(dpCr, dpCr) > 0.0) {
    // 짓눌린 쌍마다 버틴 충격량을 더하되, 다 더해도 그 쌍들이 덩어리를 세우는 충격량(덩어리 추정 dpCrMax의 한 몫)은 넘지 않게
    let l = length(dpCr); let dl = dpCr * select(min(1.0, dpCrMax / l), 1.0, exOn);
    if (exOn) { dpE += dl; } else { dpo += dl; }
    if (EDIAG) { let cS = CELL_M * 60.0 * u.sub; let w = dot(dl, vel) * 1e-3 * cS * cS; edAdd(select(22u, 23u, w > 0.0), abs(w)); }
    // 짓누르는 일 = 이 입자가 덩어리에 실제로 넘긴 충격량 × 맞닿는 속도. 둘 다 덩어리면 서로 반씩
    let cS = CELL_M * 60.0 * u.sub;
    if ((u32(u.pad2) & (33554432u | 1u)) == 0u) { let hC = length(dl) / select(nCo, 1.0, exOn) * 1e-3 * cS * crV * cS * select(1.0, 0.5, crBoth); if (LATE_HEAT && !CRUSH_HEAT) { lateQ += hC / max(Ci, 0.1); } edAdd(16u, hC); }
  }
  // 장부로 받은 운동량: 덩어리면 몸 전체로, 낱개면 내 속도로 (거꾸로 뒤집히지는 않게)
  // 판 입자(F_LSM)는 장부 운동량을 그 입자 하나가 받아 운동 에너지 Δp²/2m이 크다: armor는 탄이 잃은 운동 에너지를 다 열(ledH)로 적으니
  // 그 몫을 빼야 한다 (안 빼면 판 입자가 받은 운동이 판 계산에서 또 열이 되어, 깊이 받침이 단단할수록 열이 탄이 잃은 에너지보다 커졌다)
  if (LSM_KEFIX && grp > 0.5 && inBody && (fl & F_LSM) != 0 && PLATE_MPM && !pinned && ledH > 0.0 && dot(ledP, ledP) > 0.0) {
    // 같은 단계에 쌍 충격량(dpo)도 받으면 그 위에 더해지는 몫으로 센다: 두 몫이 같은 쪽이면 교차항 a·b/m만큼 판 운동 에너지가 더 커지고
    // 판 계산이 그걸 다 열로 바꿔, 쌍 충격량을 판 쪽에서 다 주는(LSM_ONE) 고정 33 cm 막대에서 열이 잃은 운동 에너지의 1.2배였다
    let cS = CELL_M * 60.0 * u.sub; let v1 = vel + select(vec2<f32>(0.0), dpo / max(mass, 1e-4), LSM_KEX); let v2 = v1 + ledP / max(mass, 1e-4);
    ledH = max(ledH - max(0.5 * mass * 1e-3 * cS * cS * (dot(v2, v2) - dot(v1, v1)), 0.0), 0.0);
  }
  // HEAT_SPREAD: 탄이 잃은 일(장부 열 ledH)이 입자 하나를 HS_DT도 넘게 데우면, 같은 재질 고체 이웃(HS_R칸 안)과 똑같이 나눈다.
  // 실제 소성 일은 넓은 소성 영역에 퍼지는데, 예전엔 맞닿은 판 입자 하나가 탄 머리의 일을 다 받아 깨지기도 전에 7000°C 증기가 되어 판 뒤 파편이 고체로 안 나왔다.
  // 이웃 몫은 pg[j*4+3](원자적 정수, mJ)에 더하고, 받는 입자는 다음 읽을 때 열로 더한다 (에너지 장부는 그대로: 준 쪽에서 한 번 셈). 시험 스위치 HEAT_SPREAD=1(기본 끔)
  if (HEAT_SPREAD && ledH > HS_DT * max(Ci, 0.05) && kind == 1 && !frozen) {
    var nH = 0.0; let R2 = i32(ceil(HS_R));
    for (var dy = -R2; dy <= R2; dy++) { for (var dx = -R2; dx <= R2; dx++) {
      let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
      let cell = (cc.y * W + cc.x) * GSTR; let cnt = min(grid[cell], GCAP);
      for (var L = 0u; L < cnt; L++) { let gf = grid[gE(cell, L)]; if (gf == 0u) { continue; } let j = i32(gf) - 1; if (j == i) { continue; }
        if (ri(ld(j, 1).x) != mat || length(ld(j, 0).xy - pos) > HS_R) { continue; } nH += 1.0; } } }
    if (nH > 0.0) {
      let sh = ledH / (nH + 1.0); let q = i32(round(sh * 1000.0));
      for (var dy = -R2; dy <= R2; dy++) { for (var dx = -R2; dx <= R2; dx++) {
        let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
        let cell = (cc.y * W + cc.x) * GSTR; let cnt = min(grid[cell], GCAP);
        for (var L = 0u; L < cnt; L++) { let gf = grid[gE(cell, L)]; if (gf == 0u) { continue; } let j = i32(gf) - 1; if (j == i) { continue; }
          if (ri(ld(j, 1).x) != mat || length(ld(j, 0).xy - pos) > HS_R) { continue; } atomicAdd(&pg[j * 4 + 3], q); } } }
      edAdd(18u, ledH); if (edN) { edAdd(59u, ledH); }
      ledH = ledH - f32(q) * 0.001 * nH; T += ledH / max(Ci, 0.05); ledH = 0.0;
    }
  }
  if (HEAT_SPREAD) { let hin = atomicExchange(&pg[i * 4 + 3], 0); if (hin != 0) { T += f32(hin) * 0.001 / max(Ci, 0.05); } }
  // LED_LAG: 지난 단계에 장부로 탄 몸을 세운다며 넣은 열 중, 장부가 닿을 때 탄 몸이 이미 다른 통로(armor 머리 감속 등)로 느려져 실제로는 덜 잃은 몫을 되돌린다 (받는 덩어리 입자가 적어 둠)
  if (LED_LAG) { let hn = atomicExchange(&lst[LST_HNEG + u32(i)], 0u); if (hn > 0u) { let q = f32(hn) * 0.01; T -= q / max(Ci, 0.05); } }
  if (HEAT_RING) { let hr = atomicExchange(&lst[LST_HACC + u32(i)], 0u); if (hr > 0u) { let q = f32(hr) * 0.01; T += q / max(Ci, 0.05); edAdd(18u, q); } }
  if (ledH > 0.0) { T += ledH / max(Ci, 0.05); edAdd(18u, ledH); if (edN) { edAdd(59u, ledH); } }
  // FLASH_BURN(시험, 사용자 결정 12-08 '금속 미세 가루가 타는 빛'): 맞아서 뜯겨 빠르게 튀어 나간 뜨거운 금속 조각에는 미세 가루(질량의 FLASH_FINE)가 섞여 있고,
  // 그 가루는 공기 중에서 바로(약 1 ms) 탄다. 연소열(실제 값, MJ/kg: 텅스텐 4.6, 강철·철 7.4, 구리 2.5, 납 1.1, 알루미늄 31, 티타늄 19.7)을 그 조각 열로 한 번 받고,
  // 화면은 불붙은 자리에 짧은 섬광을 그린다(fx.rs). 이 열은 운동 에너지에서 온 게 아니라 새 화학 에너지라 장부 lst[LST_CHEM]에 따로 적는다.
  // (산화물이 공기에서 얻는 산소 질량은 공기를 입자로 안 세니 뺀다: 가루 1.5%에 산소 약 0.5%)
  if (FLASH_BURN && (fl & F_FLASH) == 0 && !inBody && !pinned && !frozen && T > FLASH_TIG && length(vel) > ms2c(FLASH_V)) {
    let bm = select(mat, ri(aux), mat == M_MOLTEN);
    var hc = 0.0;
    if (bm == M_TUNG) { hc = 4.6e6; } else if (bm == M_STEEL || bm == M_METAL) { hc = 7.4e6; } else if (bm == M_COPPER) { hc = 2.5e6; }
    else if (bm == M_LEAD) { hc = 1.1e6; } else if (bm == M_ALUM) { hc = 3.1e7; } else if (bm == M_TITAN) { hc = 1.97e7; }
    if (hc > 0.0 && kind <= 3) {
      let q = FLASH_FINE * mass * 1e-3 * hc; T += q / max(Ci, 0.05); fl |= F_FLASH;
      let qi = u32(min(q * 100.0 + 0.5, 4.0e9)); let old = atomicAdd(&lst[LST_CHEM], qi); if (old + qi < old) { atomicAdd(&lst[LST_CHEM + 1u], 1u); }
    }
  }
  T += lateQ;
  if (edM) { let k = dot(vel, vel); edSt(edB + 3u, k - edKs, mass); edKs = k; }
  if (dot(ledP, ledP) > 0.0 && !pinned) {
    if (grp > 0.5 && inBody && (fl & F_LSM) != 0) { if (!LSM_NOLED) { dpo += ledP; } }   // 판 입자는 그 입자가 받는다
    else if (R.x > 0.5 && inBody) { if (exOn) { dpE += ledP; } else { dpo += ledP * nCo; } if (EDIAG) { let cS = CELL_M * 60.0 * u.sub; let w = dot(ledP, vel) * 1e-3 * cS * cS; edAdd(select(20u, 21u, w > 0.0), abs(w)); } }
    // 낱개(덩어리 번호는 있어도 혼자 남은 조각 포함)는 조금만: 탄 몸 전체의 감속 운동량을 입자 하나가 받으면 탄보다 빠른 뼛조각이 되어 뇌에 가시 줄을 그었다
    else { var dv = ledP / mass; let sv = length(vel); var l = length(dv); if (l > sv && dot(dv, vel) < 0.0) { dv *= sv / l; l = sv; } if (l > LED_DVMAX) { dv *= LED_DVMAX / l; } vel += dv;
      // 못 받은 나머지는 버리지 않고 이웃(덩어리 둘, 낱개 하나 중)에게 장부(F_XFER2)로 넘긴다. 받을 이웃이 없으면 내가 다 받는다.
      // 예전엔 버려서, 탄이 낸 운동량 일부(뇌 60칸에서 탄이 잃은 것의 1~2할)가 사라졌다
      let rem = ledP - dv * mass;
      // 화약 알갱이·가스(kind≠1)는 넘기지 않는다: 포신 안 화약이 포탄 뒤에서 나머지를 포탄 쪽 고체로 넘기면 포구 속도가 줄었다 (LED_FWD_ALL=1이면 예전 PR 95처럼 다 넘김)
      if (LED_FWD && LED_PFWD && (kind == 1 || LED_FWD_ALL) && dot(rem, rem) > 1e-12) {
        // 받을 이웃은 나머지 방향으로 나보다 빠르지 않은 것 중 가장 느린 것: 더 빠른 쪽(나를 민 탄)에 주면 탄이 다시 빨라지며 에너지가 생겼다
        // 후보 넷을 풀어 쓴다 (예전 array<i32,4>[k] 동적 색인은 GPU에서 지역 메모리로 빠져 phys 전체가 느려질 수 있다)
        var to = -1; var best = 1.0;
        // 이웃 훑기 때 자리(P.xy) 기준으로 찾는다(움직인 뒤 자리로 찾으면 다른 이웃을 골라 전차 지붕이 무너졌다).
        // FWD_SCAN(기본): 넘길 나머지가 있는 드문 입자만 여기서 이웃을 다시 훑는다. 예전엔 모든 입자가 이웃 훑기 내내 후보를 들고 다녀 phys가 데스크탑에서 2~3 ms 느려졌다
        if (FWD_SCAN) { let fb = fwdFind(i, P.xy, vel, rem); to = i32(fb.x); best = fb.y; }
        else {
        let s0 = fwdS(fwdNb, vel, rem); if (s0 <= 0.0) { to = fwdNb; best = s0; }
        let s1 = fwdS(fwdNb2, vel, rem); if (s1 <= 0.0 && s1 < best) { to = fwdNb2; best = s1; }
        let s2 = fwdS(fwdL, vel, rem); if (s2 <= 0.0 && s2 < best) { to = fwdL; best = s2; } }
        let s3 = fwdS(xferTo, vel, rem); if (s3 <= 0.0 && s3 < best) { to = xferTo; best = s3; }
        if (to >= 0 && to == xferTo) { xferOut -= rem; }
        else if (to >= 0 && xferTo < 0 && ledPh) { xferTo = to; xferOut = -rem; xTag = 0.25; }
        else { vel += rem / mass; }
      } }
  }
    // LWALL_HEAT(기본 켬, LWALL_HEAT=0이면 예전): 판 틈 막기가 지운 상대 운동 에너지 ½·m·vw²는 열로 (SOFT_WALL로 납·강철 낱개 고체도 막히면서 열 없이 사라졌다: 납 350 → 고정 강철 8칸 슬로 0.45→0.57, 실시간 0.55→0.69)
    // MOLTEN_WALL (장부로 받은 속도까지 다 더한 뒤): 짓눌린 녹은 금속은 멀쩡한 판 입자 둘 사이 틈(입자 격자의 빈 곳)으로 밀려 들어가지 않는다. 맞닿은 판 입자들 쪽 방향 합(틈 가운데 앞이면 판 안쪽을 가리킴)으로
    // 그 판에 대한 상대 속도를 지우고(완전 비탄성), 그 운동량은 맞닿은 판 덩어리에 장부로, 지운 상대 운동 에너지는 열로. 예전엔 실시간(세부 단계가 큰) 납 350이
    // 3칸 판을 구멍 없이 스며 지나갔다(MOLTEN_WALL_OFF=1이면 예전)
    // 비용: 접촉 고리 안에서 모으면 모든 입자의 레지스터가 늘어(노트북 s:range phys +0.17 ms) 녹은 금속만 여기서 따로 이웃을 본다
    // LOOSE_BODY(기본 켬, LOOSE_BODY=0이면 예전): 깨진 조직 조각·폭약 파편 같은 낱개 고체가 안 고정된 덩어리(그린 전차·상자) 입자 사이 틈을 기어 지나가 밖으로 새던 것(파편 폭약 → 핀 없는 강철 상자 안 인체: 조각 약 270개가 상자 밖으로).
    // 고정 벽은 그대로(LOOSE_WALL 열 겹침 문제는 고정 판에서 났다)
    var mwN = vec2<f32>(0.0); var mwV = vec2<f32>(0.0); var mwC = 0.0; var mwJ = -1; var mwR = 9.0;
    // BRK_WALL: 폭압에 깨진 금속 조각(탄이 깎은 부스러기 F_SPALL·탄 조각 F_PEN·분류가 아닌 것)도 막는다. 생성 가스가 조각을 계속 누르면 접촉 스프링만으로는 못 버텨 제 판을 지나 내려갔다
    let lwH = BRK_WALL && BRK_FREE && kind == 1 && (fl0 & F_BROKEN) != 0 && (fl0 & (F_SPALL | F_PEN | F_JET)) == 0 && grp < 0.5 && ductM(mat);
    let lwB = LOOSE_BODY && !LOOSE_WALL && kind <= 2 && (fl0 & F_BROKEN) != 0 && mat != M_MOLTEN && (!ductM(mat) || lwH);   // LOOSE_BODY: 금속 아닌 낱개 고체·가루(조직·뼈·돌 조각)만, 안 고정된 느린 덩어리 벽에. 금속 부스러기까지 막으면 포탄 800 → 양끝고정 8칸에서 탄 앞 부스러기가 판에 걸려 관통 못 함(잔여 107 → 11 m/s)
    // WALL_TISSUE(common.wgsl): 조직 조각·금속 아닌 깨진 조각(돌·유리·나무 등)·보통 액체. 벽은 덩어리·고정 입자·덩어리에서 풀렸지만 안 깨진 연성 금속(휜 장갑)
    let lwT = WALL_TISSUE && ((WT_ALLMAT && kind >= 1 && kind <= 3 && lqWall) || (mat != M_MOLTEN && ((kind <= 2 && (bio || ((fl0 & F_BROKEN) != 0 && !ductM(mat)))) || ((kind == 3 || (kind == 2 && !ductM(mat))) && (lqWall || (WT_FAST && dot(P.zw, P.zw) > ms2c(50.0) * ms2c(50.0))))))); var wtC = 0.0;   // 가루(뼛조각·모래)는 F_BROKEN이 지워지므로 종류로 본다
    // HARD_Y: 항복이 이보다 큰 금속 덩어리(아다만티움)는 뚫을 수 없는 속도(½ρv² < 저항 R)로 온 모든 낱개 고체를 막는다 (포탄 800 m/s가 짓눌려 3칸 판 틈으로 새어 나갔다)
    let hardOnly = hardNb && !(lwT || mat == M_MOLTEN || (LOOSE_WALL && kind <= 2) || lwB || (SOFT_WALL && kind <= 2 && metalLike(mat, aux)));
    // WT_BODY: 아직 안 깨져 몸에 붙은 조직도 빠르게(50 m/s 넘게) 멀쩡한 벽에 부딪히면 막는다. 예전엔 낱개만 막아서, 터진 몸의 뼈가 180 m/s로 강철 3칸 속까지 들어가 거기서 깨져 밖으로 나갔다
    let lwBody = WT_BODY && bio && inBody && !pinned && dot(P.zw, P.zw) > ms2c(50.0) * ms2c(50.0);
    if (MOLTEN_WALL && !frozen && (!inBody || (lwT && (broken || lwBody))) && (lwT || (hardNb && kind <= 2) || mat == M_MOLTEN || (LOOSE_WALL && kind <= 2) || lwB || (SOFT_WALL && kind <= 2 && metalLike(mat, aux)))) {
      for (var dy = -1; dy <= 1; dy++) { for (var dx = -1; dx <= 1; dx++) {
        let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
        let cell = (cc.y * W + cc.x) * GSTR; let cnt = min(grid[cell], GCAP);
        for (var L = 0u; L < cnt; L++) {
          let j = i32(grid[gE(cell, L)]) - 1; if (j < 0 || j == i) { continue; }
          let Pj = ld(j, 0); let dd = Pj.xy - P.xy; let r = length(dd); if (r >= 0.95 || r < 1e-4) { continue; }
          let mj = ri(ld(j, 1).x); if (mj == 0 || mj == M_MOLTEN) { continue; } let n0 = MT(mj, 0); if (ri(n0.x) != 1) { continue; }
          let Rj = ld(j, 2); let flj = ri(Rj.y); if ((flj & F_BROKEN) != 0 || sameGrp(grp, Rj.x)) { continue; }
          let pinj = (flj & F_PIN) != 0 || n0.z > 1e5 || MT(mj, 7).y > 0.5; let jBody = !pinj && Rj.x > 0.5;
          if (hardOnly) { let vh = length(P.zw - Pj.zw) * CELL_M * 60.0 * u.sub; if (MT(mj, 1).x < HARD_Y || 0.5 * m0.y * vh * vh * 1e-6 >= MT(mj, 5).x) { continue; } }
          let n = dd / r;
          if (lwT && !isBio(mj) && (WT_PENOK || (flj & F_PEN) == 0) && (jBody || pinj || ductM(mj)) && (pinj || dot(Pj.zw, Pj.zw) < ms2c(WT_V) * ms2c(WT_V))) {
            let vr = length(P.zw - select(Pj.zw, vec2<f32>(0.0), pinj)) * CELL_M * 60.0 * u.sub;
            if (WT_ALL || 0.5 * m0.y * vr * vr * 1e-6 < MT(mj, 5).x) { mwN += n; mwV += select(Pj.zw, vec2<f32>(0.0), pinj); mwC += 1.0; wtC += 1.0; if (!pinj && r < mwR) { mwR = r; mwJ = j; } continue; }
          }
          if (lwT && !lwB) { continue; }   // 액체와 안 깨진 조직 낱개는 위 규칙만
          if (!(jBody || pinj) || (lwB && (!jBody || (flj & F_PEN) != 0 || dot(Pj.zw, Pj.zw) >= ms2c(LB_V) * ms2c(LB_V) || dot(P.zw - Pj.zw, n) >= ms2c(LB_VR))) || dot(Pj.zw, -n) >= ms2c(5.0)) { continue; }
          mwN += n; mwV += select(Pj.zw, vec2<f32>(0.0), pinj); mwC += 1.0; if (jBody && r < mwR) { mwR = r; mwJ = j; }
        }
      } }
    }
    if (MOLTEN_WALL && !frozen && mwC > 0.0 && length(mwN) > 0.3 && !(kind == 3 && lwT && dot(vel - mwV / mwC, normalize(mwN)) < ms2c(WT_LV))) { let wn = normalize(mwN); let vb = mwV / mwC; let vw = dot(vel - vb, wn);
      if (MW_POS && u.edge != 2 && (hardNb || wtC > 0.0 || length(P.zw - vb) < ms2c(MW_POSV))) { let dw = dot(pos - P.xy - vb * dt, wn); if (dw > 0.0) { pos -= wn * dw; } }   // 이번 단계에 판 쪽으로 옮긴 몫도 되돌림 (속도만 지우면 자리가 판 틈을 기어 지나감). 느린 것만(MW_POSV): 빠른 탄 앞 녹은 조각까지 막으면 텅스텐 1500 몸이 1150→955 m/s로 더 느려짐
      if (vw > 0.0) { let dvw = -wn * vw; vel += dvw; let vm = vw * CELL_M * 60.0 * u.sub; if (LWALL_HEAT) { T += 0.5 * mass * 1e-3 * vm * vm / max(Ci, 0.1); }
        // MW_ROUTE: 이미 다른 덩어리(나를 미는 탄 몸)에 장부를 보내면 판 틈 막기 반작용은 둘째 칸으로 판(mwJ)에 보낸다.
        // 예전엔 판이 받을 반작용을 탄 몸 장부에 더해 탄 몸이 판에 밀려 도로 빨라지고, 다시 낀 납을 밀며 장부 쌍 열(LED_PHEAT)을 단계마다 셌다(전차 납 350 슬로 열 1.47배)
        if (mwJ >= 0 && ledPh) { if (xferTo < 0) { xferTo = mwJ; xferOut = dvw * mass; xTag = 0.0; } else if (MW_ROUTE && xferTo != mwJ) { mwOut += dvw * mass; mwTo = mwJ; } else { xferOut += dvw * mass; } } } }
    if (ED_SPLIT && edM0) { let k = dot(vel, vel); edSt(6u, k - edKs, mass); edKs = k; }   // 시험(ED_SPLIT): 풀린 금속 장부 받기~판 틈 막기 몫을 6번 칸(속도 상한 줄)에
  // 이번 단계에 깨져 덩어리에서 빠진 입자: 강체 맞춤(gsum)은 깨진 입자의 dp를 세지 않으니, 이 입자가 덩어리에 넘길 충격량을
  // 아직 붙어 있는 같은 덩어리 이웃에 장부(F_XFER2)로 넘겨 다음 단계에 덩어리가 받게 한다. 이게 없으면 상대(공)는 다 잃고 이쪽 덩어리는 못 받는다
  if ((fl & F_BROKEN) != 0 && (fl0 & (F_BROKEN | F_PIN)) == 0 && inBody && xferTo < 0 && bodyNb >= 0 && ledPh && (dot(dpo, dpo) + dot(dpE, dpE) + dpNW) > 0.0 && (u32(u.pad2) & 32768u) == 0u) {
    xTag = 0.5; xferTo = bodyNb; xferOut = -(dpo / nCo + dpE + select(vec2<f32>(0.0), dpSumW / max(dpNW, 1.0) / max(textureLoad(tGS6, gTex(R.x), 0).w, 1.0), dpNW > 0.0)); dpSumW = vec2<f32>(0.0); dpNW = 0.0; dpo = vec2<f32>(0.0); dpE = vec2<f32>(0.0);
  }
  if (PHYS_SPLIT && PHYS_SPLIT_ACC) { xfer[5 * XNP() + i] += vec4<f32>(accDN, accDW) * dt * mass; xfer[4 * XNP() + i] += vec4<f32>(accDL, accDE) * dt * mass; } else if (PHYS_SPLIT) { xfer[5 * XNP() + i] = vec4<f32>(accDN, accDW) * dt * mass; xfer[4 * XNP() + i] = vec4<f32>(accDL, accDE) * dt * mass; }   // PHYS_SPLIT: 결합, 고정·덩어리 접촉, 낱개 접촉, 밀도 자리바꾸기
  else if (LED_DBG) { xfer[5 * XNP() + i] = select(vec4<f32>(ledA.x, accDB.x * dt * mass, accDL.x * dt * mass, (vel.x - P.z) * mass), select(vec4<f32>(0.0), vec4<f32>(ledP.x, (vel.x - P.z) * mass, P.z * mass, dpo.x), (fl0 & F_LSM) != 0), LSM_PDBG); if (cavDbg.w < -700.0) { xfer[5 * XNP() + i] = cavDbg; } }
  // 강체 입자와 맞은 판 입자(LSM_ONE): 쌍 충격량은 판 쪽에서만 셈하고(나누지 않음), 강체에는 가장 세게 맞은 입자에 장부(F_XFER2)로 그 합을 넘긴다.
  // 양쪽이 따로 셈하면 쌍마다 값이 달라(맞닿은 수 나눔·평균 통로) 핀 없는 상자 납 350에서 운동량이 +11% 생겼다
  if (LSM_ONE && oneJ >= 0 && xferTo < 0 && ledPh && !die) { xferTo = oneJ; xferOut = oneP; }
  // LED_LAG(시험, 기본 끔): 장부로 덩어리 입자를 세우는 낱개는 그 덩어리 입자의 이번 단계 처음 속도로 덩어리가 잃는 운동(1차)을 셌다(COLL_EX·LED_PHEAT 열).
  // 그런데 장부는 다음 단계에 닿고, 가벼운 탄 몸(권총탄 6입자)은 그 사이 armor 머리 감속으로 거의 서 있어 실제로 잃는 몫이 훨씬 작다(권총 → 고정 강철 30칸 실시간 열 1.29배).
  // 센 1차 몫과 이번 단계에 넣은 열(되돌릴 상한)을 둘째 칸에 적어, 받는 쪽이 받는 때 속도로 다시 재 차이를 돌려준다
  if (LED_LAG) { var c = 0.0; var hcap = 0.0; var tg = -1.0; if (xferTo >= 0 && !die && xTag < 0.1 && ld(xferTo, 2).x > 0.5) { let cS = CELL_M * 60.0 * u.sub; c = dot(xferOut, ld(xferTo, 0).zw) * 1e-3 * cS * cS; hcap = max(dTe, 0.0) * max(Ci, 0.05); tg = f32(xferTo); }
    xfer[(4 + (u.step & 1)) * XNP() + i] = vec4<f32>(c, hcap, tg + 1.0, f32(u.step)); }
  if (ED_SEND && EDIAG && xferTo >= 0 && !die && xTag < 0.1) { let cS = CELL_M * 60.0 * u.sub; edAdd(6u, select(0.0, dot(xferOut, ld(xferTo, 0).zw) * 1e-3 * cS * cS, ld(xferTo, 2).x > 0.5)); }
  let mwW = MW_ROUTE && mwTo >= 0 && xferTo >= 0 && !die;
  if (mwW) { xfer[(7 + (u.step & 1)) * XNP() + i] = vec4<f32>(f32(mwTo + 1), mwOut, f32(u.step)); }
  if (xferTo >= 0 && !die) { xfer[(1 + (u.step & 1)) * XNP() + i] = vec4<f32>(select(1.0, -1.0, mwW) * f32(xferTo + 1), xferOut, f32(u.step) + select(0.0, xTag, EDIAG)); fl |= F_XFER2; }
  if (die) { imp[i] = 0.0; slp[SLP_Q0 + i] = SLP_DIED; writeAll(i, vec4<f32>(pos, 0.0, 0.0), Z, Z, Z, Z, Z, Z, Z); return; }
  if (mat != ri(Q.x)) { imp[i] = impE; } else { imp[i] = max(imp[i] * 0.99, impE); }
  var dpW = vec2<f32>(0.0); if (dpNW > 0.0) { dpW = dpSumW / dpNW; }
  if (inBody && !pinned && (dot(dpE, dpE) > 0.0 || dpNW > 0.0)) { xfer[3 * XNP() + i] = vec4<f32>(dpE, dpW); fl |= F_DPX; }
  if (pinned) { dpo = ancA; }   // 고정된 입자: S.zw = 덩어리 하중 누적 (gsum은 고정 입자의 dp를 세지 않는다)
  var sxy = S.xy; if (resetS) { sxy = pos; }
  let keepBonds = ri(MT(mat, 0).x) == 1 && (fl & F_BROKEN) == 0;
  if (!keepBonds) { nB0 = Z; nB1 = Z; nL0 = Z; nL1 = vec4<f32>(rhoNew, 0.0, 0.0, 0.0); }
  if (mat == M_PGAS || pgInit) { nL0 = pgL0; }   // 막 불붙은 화약: (0 mol, 부피 0, 남은 화약 1)
  // 잠자기 장부: 이번 단계에 변한 것이 없으면 조용한 단계 수를 늘리고, 변했으면 0 (0~15면 sleep.wgsl이 둘레 구역을 깨운다)
  let ra = SLP_R0 + 2 * i; let rp = vec2<f32>(bitcast<f32>(slp[ra]), bitcast<f32>(slp[ra + 1]));
  let near = distance(pos, rp) < DEPS;
  let still = sleepable && near && mat == ri(Q.x) && abs(T - Q.y) < 1e-4 && abs(T - AMB) < 0.5
    && hp == Q.z && aux == Q.w && f32(fl) == R.y && abs(elec) < 1e-4
    && (!keepBonds || (all(nB0 == B0) && all(nB1 == B1)));   // 결합이 새로 생기거나 바뀐 고체도 아직 조용하지 않다
  if (!still) { slp[ra] = bitcast<u32>(pos.x); slp[ra + 1] = bitcast<u32>(pos.y); }
  // 이번 단계에 굳은(F_FUSE)·용접된(F_WELD) 입자는 다음 단계에 둘레와 결합을 맺으니 둘레 구역을 미리 깨운다
  if ((fl & (F_FUSE | F_WELD)) != 0) { slp[blk(pos)] = u32(u.step); }
  let qi = SLP_Q0 + i; let qn = slp[qi];
  slp[qi] = select(0u, min(qn, 1000000u) + max(1u, u32(round(select(u.dt, 1.0, u.dt <= 0.0) * QTICK))), still && qn != SLP_DIED);   // 조용했던 게임 시간(QTICK 단위)
  if ((fl & (F_DET | F_VAPOR)) != 0 && atomicLoad(&lst[LST_A + 1u]) == 0u) { atomicStore(&lst[LST_A + 1u], u.count); }
  if (edM && !die) { let k = dot(vel, vel); edSt(edB + 4u, k - edKs, mass); }
  if (EDIAG && !die) { let cS = CELL_M * 60.0 * u.sub; let dE = 0.5 * mass * 1e-3 * cS * cS * (dot(vel, vel) - edK0) + (T - edT0) * Ci; edAdd(select(0u, 1u, dE > 0.0), abs(dE)); edAdd(select(36u, 38u, !metalLike2(mat, aux)) + select(0u, 1u, dE > 0.0), abs(dE)); if (edN) { edAdd(54u, (T - edT0) * Ci); edAdd(55u, 0.5 * mass * 1e-3 * cS * cS * (dot(vel, vel) - edK0)); } }
  writeAll(i, vec4<f32>(pos, vel), vec4<f32>(f32(mat), T, hp, aux), vec4<f32>(grp, f32(fl), elec, deco), nB0, nB1, nL0, nL1, vec4<f32>(sxy, dpo));
}
