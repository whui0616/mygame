// 공통: 상수(W, H, NP, GSW, M_*)는 Rust가 앞에 붙인다.
const F_PIN: i32 = 1; const F_BURN: i32 = 2; const F_FRESH: i32 = 4; const F_WELD: i32 = 8;
const F_DET: i32 = 16; const F_BROKEN: i32 = 32; const F_FUSE: i32 = 64; const F_FISS: i32 = 128; const F_VAPOR: i32 = 256;
// 장갑 관통(armor.wgsl): 후면 파편, 성형 작약 분류, 지금 표적을 파고드는 탄 머리(물리 접촉이 몸 전체를 멈추지 않게)
const F_SPALL: i32 = 512; const F_JET: i32 = 1024; const F_PEN: i32 = 2048;
// 관통 운동량 장부: 이번 단계에 armor가 내 속도를 바꿨고 그 운동량을 xfer[나]에 적은 상대가 내야 한다 (phys가 읽고 지운다)
const F_XFER: i32 = 4096;
// phys 빠른 충돌 장부: 낱개 입자가 덩어리 입자와 부딪쳐 실제로 받은 운동량을 그 덩어리가 다음 단계에 낸다
const F_XFER2: i32 = 8192;
// 폭굉 번짐(detspread.wgsl)이 붙인 표시: 다음 세부 단계에 phys가 이 고폭약을 터뜨린다
const F_DETGO: i32 = 16384;
const F_LSM: i32 = 32768;   // 판 입자 (lsm.wgsl: 입자 단위 겹침 영역 모양 맞추기)
// phys: 이번 단계에 연성 금속 입자가 단단한 것(금속·뼈·돌·벽처럼 내 항복을 넘길 수 있는 것)에 닿았다. shape.wgsl이 강체 맞춤 소성 열을 이때만 센다
// (살·뇌 같은 무른 것에 눌린 강철 공이 겹친 조각 스프링 떨림을 열로 세어, 멈춘 뒤에도 계속 달아올랐다)
const F_HARDC: i32 = 65536;
// phys: 이 덩어리 입자가 xfer[3NP+i]에 (실제로 주고받은 충격량 xy, 벽·고정 입자와의 접촉 dp 평균 zw)를 썼다. gsum이 읽어
// 실제 충격량은 나누지 않고 더하고, 벽 접촉 몫은 벽 접촉 입자 수로 따로 나눈다 (덩어리끼리 맞닿은 몫(S.zw)과 섞어 평균하면 서로 묽어져 운동량이 샜다)
const F_DPX: i32 = 131072; const F_ANCF: i32 = 524288;   // F_ANCF: 이번 단계에 휘는 판이 닻으로 힘을 넘김 (heavy.wgsl이 판을 때린 깊이로 센다)
// phys: 화약 가스(M_PGAS)가 다 타고 퍼져 된 연기. 흑색화약 찌꺼기(탄산·황산칼륨 알갱이)라 희고 짙으며 오래 떠 있다 (fxdraw가 희고 퍼지는 구름으로 그린다)
const F_PSMOKE: i32 = 262144;
// 화약 가스(M_PGAS) 중 무연화약(M_SPOW)에서 온 것: 연소 값을 EX(M_SPOW)에서 읽고, 다 타면 흰 화약 연기 대신 옅은 연기가 된다
const F_SPG: i32 = 1048576;
// 홀로 나는 빠른 낱개 조각(이웃 없음): phys가 이번 단계에 칸 격자를 보며 여러 걸음 나아갔다. 세부 단계 쪼갬 속도(sleep)에서 뺀다
const F_FLASH: i32 = 8388608;   // FLASH_BURN: 이 금속 조각에 섞인 미세 가루가 이미 불붙어 탔다 (한 번만)
const F_MUSH: i32 = 4194304;   // MUSH_DUCT: 단단한 금속판에 버섯처럼 퍼져 덩어리에서 빠진 무른 탄 입자 (SPLASH_DBG 표시와 같은 비트, 시험 스위치끼리라 같이 안 씀)
const F_SOLO: i32 = 2097152;   // 262144는 화약 연기(F_PSMOKE), 524288은 F_ANCF, 1048576은 무연화약 가스(F_SPG)
const T_NONE: i32 = 0; const T_HEAT: i32 = 1; const T_COOL: i32 = 2; const T_SETT: i32 = 3; const T_PIN: i32 = 4; const T_UNPIN: i32 = 5;
const T_PAINT: i32 = 6; const T_UNPAINT: i32 = 7; const T_ZAP: i32 = 8; const T_FIRE: i32 = 9; const T_ERASE: i32 = 10;
const T_ATTRACT: i32 = 11; const T_REPEL: i32 = 12; const T_VORTEX: i32 = 13; const T_MIX: i32 = 14; const T_WELD: i32 = 15; const T_REPLACE: i32 = 16;
const MTW: i32 = 12;
// 입자 격자: 앞쪽 W×H개는 칸마다 개수, 그 뒤 GOFF부터 칸마다 입자번호+1 × GCAP. 세부단계마다 개수만 지우면 된다(옛 배치는 전부 지워 0.9 ms/프레임)
const GSTR: i32 = 1; const GCAP: u32 = 7u; const GOFF: i32 = W * H;
fn gE(cell: i32, L: u32) -> i32 { return GOFF + cell * 7 + i32(L); }

fn ri(x: f32) -> i32 { return i32(floor(x + 0.5)); }
fn fmod(x: f32, y: f32) -> f32 { return x - y * floor(x / y); }
fn pcg(v: u32) -> u32 { let st = v * 747796405u + 2891336453u; let w = ((st >> ((st >> 28u) + 4u)) ^ st) * 277803737u; return (w >> 22u) ^ w; }
// BAND_TAIL(시험, 기본 끔): 얇은 전단 띠 열의 꼬리. R.w(음수)에 띠 열 Q(입자 평균 °C 몫, 0.5°C 단위)와 띠 폭 w(로그 64칸)를 함께 담는다:
// R.w = −(1 + round(2Q)·64 + w칸). 띠 열은 이미 입자 평균 T에 들어 있고(에너지 그대로), 폭만 w = δ0 + 2√(α·t)로 넓어진다(열 확산).
// 띠 온도 = T + Q·(칸/w − 1), 빛나는 넓이 몫 = w/칸. w가 칸에 닿으면 다 섞여 0. 폭 칸은 확률 반올림(아주 느린 슬로에서도 평균이 맞게)
const BT_D0: f32 = 0.0005; const BT_ALPHA: f32 = 1.2e-5;
fn btW(wc: f32) -> f32 { return BT_D0 * pow(CELL_M / BT_D0, wc / 63.0); }
fn btQ(rw: f32) -> f32 { if (rw > -0.5) { return 0.0; } let v = -rw - 1.0; return floor(v / 64.0) * 0.5; }
fn btWof(rw: f32) -> f32 { let v = max(-rw - 1.0, 0.0); return btW(v - floor(v / 64.0) * 64.0); }
fn btPack(Q: f32, w: f32, r: f32) -> f32 {
  if (Q < 0.25 || w >= CELL_M) { return 0.0; }
  let wc = clamp(floor(63.0 * log(max(w, BT_D0) / BT_D0) / log(CELL_M / BT_D0) + r), 0.0, 63.0);
  return -(1.0 + min(round(Q * 2.0), 250000.0) * 64.0 + wc);
}
// 새 띠 열 q(°C 몫)를 폭 δ0로 더한다: 합친 띠의 Q/w(빛나는 띠 온도 몫)가 두 띠의 합과 같게 폭을 정한다
fn btAdd(rw: f32, q: f32, r: f32) -> f32 { let Q0 = btQ(rw); let w0 = btWof(rw); let Qn = Q0 + q; if (Qn < 0.25) { return 0.0; } return btPack(Qn, Qn / (Q0 / w0 + q / BT_D0), r); }
fn btStep(rw: f32, dts: f32, r: f32) -> f32 { let Q = btQ(rw); if (Q <= 0.0) { return 0.0; } let x = btWof(rw) - BT_D0; return btPack(Q, BT_D0 + sqrt(x * x + 4.0 * BT_ALPHA * dts), r); }
fn gIdx(g: f32) -> i32 { return ri(g) % (GSW * GSW); }

// 평소 속도 상한 (칸/dt=1 세부단계, sub=48이면 약 5,340 m/s, 더 빠르게 쏘면 엔진이 u.vcap으로 올린다). 한 세부단계 이동은 0.5칸까지, 엔진이 세부단계를 쪼갠다 (engine.rs VCAP과 같은 값)
// 실제 척도: 칸 = 0.0109 m (중력 9.81 m/s²가 원래 g0와 맞는 크기), dt=1 세부단계 = 1/(60·sub) 초 (engine.rs CELL_M, FRAME_S)
const VCAP: f32 = 170.0;
// 항복(재질 표 1행 x, 강철 0.27)이 이보다 크면 지구에 없는 금속(아다만티움): 휘지 않는 강체로 두고(engine.rs bends) 낱개가 틈으로 새지 못한다
const HARD_Y: f32 = 4.0;
// 초고속 탄(HYPER_V m/s 넘게 나는 깨지지 않은 덩어리 고체)은 뜨거워도 덩어리로 남는다: 이 속도의 충돌 압력(수 TPa)에서는 끓어도 기체로 퍼질 틈 없이 고체 밀도의 유체로 뚫는다.
// 예전엔 닿자마자 탄 몸 전체가 증기·플라스마가 되고, 금속 증기는 벽에 닿으면 속도를 잃기만 해(gaswall) 초속 5만 m 텅스텐이 강철 8칸을 못 뚫었다. 깎여 나간 조각은 예전대로 녹고 끓는다. 0이면 예전
const HYPER_V: f32 = 10000.0;
// 살·뼈·피·깨진 조각이 벽을 못 지나가게(WALL_TISSUE, false면 예전): 조직 조각, 금속 아닌 깨진 조각, 보통 액체는 충돌 압력 ½ρv²가 벽 재질 저항(재질 표 5행 x, GPa)보다 작으면 속도와 상관없이 벽 입자 사이 틈으로 못 들어간다.
// 예전 LOOSE_BODY는 다가오는 속도 150 m/s, 벽 속도 60 m/s 아래에서만 막아, 전차 유폭처럼 둘 다 넘으면 승무원 조직이 장갑을 지나 밖으로 새고, 액체와 휘어 덩어리에서 풀린 장갑은 아예 빠져 있었다
const WALL_TISSUE: bool = true;
// 벽으로 보는 최고 속도 m/s (이보다 빠른 덩어리는 날아가는 탄 몸으로 보고 armor.wgsl에 맡긴다)
const WT_V: f32 = 200.0;
// 액체는 이 속도(m/s) 넘게 벽으로 다가올 때만: 고인 물·피는 예전대로 겹침 용수철이 받친다
const WT_LV: f32 = 2.0;
// 켜면 아주 빠른 조직·액체도 벽 저항과 상관없이 막는다(구멍은 armor.wgsl이 벽 입자를 깨서만 난다)
const WT_ALL: bool = true;
const WT_PENOK: bool = true;
const WT_FAST: bool = true;
// 시험(기본 끔): 금속 파편·녹은 금속까지. 금속은 이 규칙 없이도 유폭 차체 밖 0알이고, 켜면 탄 앞 부스러기가 판과 탄 사이에 끼어 포탄 800이 강철 8칸을 못 뚫는다
const WT_ALLMAT: bool = false;
const CELL_M: f32 = 0.0109;

// 잠자기 버퍼(phys.wgsl) 배치: [0, NB) 4×4칸 구역의 마지막 활동 단계, [NB] 잠든 수, [SLP_Q0+i] 입자 i의 조용한 단계 수,
// [SLP_G0+g] 덩어리 g에 깨어 있는 고체가 있던 마지막 단계, [SLP_STEP] 지금 단계
const SB: i32 = 4; const BW: i32 = (W + SB - 1) / SB; const BH: i32 = (H + SB - 1) / SB; const NB: i32 = BW * BH;
const LST_V: u32 = 1u + 262144u;
const LST_H: u32 = 94u + 262144u;   // lst[LST_H]: AWAKE_SORT 깨어 있는 어려운 입자 수(목록 앞에서부터), [+1] 쉬운 입자 수(목록 끝에서부터)
const LST_WQ: u32 = 6u + 262144u;
const LST_HNEG: u32 = 96u + 2u * 262144u;   // lst[LST_HNEG + i]: LED_LAG 장부 열 중 덩어리가 실제로 덜 잃어 되돌릴 몫 (0.01 J, 받는 덩어리 입자가 더하고 보낸 낱개가 다음 단계에 뺌)
const LST_HACC: u32 = 96u + 262144u;   // lst[LST_HACC + i]: HEAT_RING 입자 i가 받을 열 (0.01 J, armor가 더하고 phys가 비움)
const LST_CHEM: u32 = 92u + 262144u;   // lst[LST_CHEM..+1]: FLASH_BURN 금속 가루 연소로 생긴 화학 열 누적 (0.01 J, 64비트)
const LST_T: u32 = 88u + 262144u;   // TOUCH_SPLIT: 표적에 맞닿은 탄 입자의 가장 빠른 속도 (f32 비트, atomicMax, 묶음마다 비움)
const LST_ED: u32 = 8u + 262144u;   // lst[LST_ED..+16]: EDIAG=1일 때 패스별 에너지 진단 (0.01 J, phys 잃음/얻음, shape 잃음/얻음, 맞춤이 지운 KE/그중 열, phys 속도 상한, 화면 끝 되튐)   // lst[LST_WQ..+1]: 덩어리가 벽에 서며 벽 쪽으로 빠져나간 열 누적 (shape.wgsl, 0.01 J 단위 64비트)
const LST_A: u32 = 2u + 262144u;   // lst[LST_A..+4]: 폭풍·공기 뿌리기 간접 그리기 인자 [6, 인스턴스 수, 0, 0]. phys가 폭발(F_DET)·기화(F_VAPOR) 입자를 쓰면 인스턴스 수를 전체로, 없으면 0이라 그리지 않는다   // lst[LST_V]: 이 묶음 세부단계들에서 본 가장 빠른 입자 속도(f32 비트, atomicMax). 엔진이 매 묶음 비우고 읽어 세부단계 분할에 쓴다
const SLP_Q0: i32 = NB + 1; const SLP_G0: i32 = NB + 1 + 262144; const SLP_STEP: i32 = SLP_G0 + GSW * GSW; const SLP_R0: i32 = SLP_STEP + 1; const SLP_FZ: i32 = SLP_R0 + 2 * 262144;   // [SLP_FZ + 짝홀·GSW² + 덩어리] 이번 단계 덩어리가 받은 가장 센 맞닿음 (단계 하위 16비트 << 16 | m/s/2) — 탄 몸을 타고 전해지는 충격 신관 // [SLP_R0+2i, +1] 조용해지기 시작한 자리(f32 비트)
const SLP_DIED: u32 = 0xFFFFFFFFu;   // phys가 방금 없앤 입자: 다음 판정에서 그 자리 구역을 깨운다
const PIN_WAKE_LOOP: bool = false;   // true = 닻 깨움으로 깬 입자도 구역·덩어리를 깨움 (예전: 고정 블록이 안 잠드는 고리, 엔진이 PIN_WAKE_LOOP=1이면 바꿈)
const GROUP_WAKE: bool = true;   // 강체 덩어리는 통째로 잠들고 깬다 (엔진이 GROUP_WAKE=0이면 false: 예전)
const DEPS: f32 = 0.03;   // 조용해지기 시작한 자리에서 이만큼(0.3 mm) 안에 머물면 멈춘 것. 예전 0.01은 쌓인 강체 더미의 떨림이 넘어 영영 못 잠듦 (SLEEP_DEPS)
const VSLP: f32 = 0.02;    // 이보다 빠르면(약 60 cm/s) 잠들지 않는다
const QTICK: f32 = 1024.0;  // 조용한 시간 단위: 세부단계 dt=1을 1024로 센다 (슬로모션 dt=0.001도 1 이상)
const QUIET_N: u32 = 144u * 1024u;   // 게임 시간으로 이만큼(dt=1 세부단계 144개 = 세 프레임, 예전 16개. SLEEP_QN) 연속으로 조용해야 잠든다. 단계 수가 아니라 시간이라 슬로모션에서 일찍 잠들지 않는다
const WAKE_W: u32 = 24u;    // 둘레 구역에 이 단계 안에 움직임·변화가 있었으면 깨어 있는다
fn blk(p: vec2<f32>) -> i32 { let c = clamp(vec2<i32>(floor(p)) / SB, vec2<i32>(0), vec2<i32>(BW - 1, BH - 1)); return c.y * BW + c.x; }
// 잠들 수 있는 재질: 고체·가루 가운데 생물·복제·세포·방사성·핵분열성·물과 반응하는 것·소금(물에 녹음)은 빼고, 액체는 물·기름만
// 살아 있는 인체 조직 (피·뼛조각·젤라틴 빼고): 피부~뇌, 그리고 166번부터 붙인 인체 조직 2
fn isBio(m: i32) -> bool { return (m >= M_SKIN && m <= M_BRAIN) || (m >= M_BIO2_LO && m <= M_BIO2_HI); }
fn sleepableMat(mat: i32, kind: i32, m9: vec4<f32>, wrE: f32) -> bool {
  if (kind == 3) { return mat == M_WATER || mat == M_OIL; }
  return (kind == 1 || kind == 2) && !isBio(mat) && mat != M_CLONE && mat != M_CELL && mat != M_SALT && m9.x <= 0.0 && m9.w <= 0.0 && wrE <= 0.0;
}
// 인체 조직 입자 하나(1 cm³)의 열용량 J/K = 밀도 × 비열 (근육·뇌·피부 약 3.5 J/g·K, 지방 2.4, 뼈·상아질 1.3, 법랑질 0.75). 조직이 아니면 −1.
// (예전엔 표 질량 × 0.8이라 뇌가 0.83 J/K였고 피는 3.8이라, 뇌가 부서져 피로 바뀌면 같은 온도에서 열이 4.6배로 뛰었다)
// 인체 조직 연소 (BIO_BURN). 젖은 조직은 먼저 물기가 100°C에서 말라야(잠열) 온도가 더 오르고 불이 붙는다.
// 수분 질량 비율 (지방 15%, 피부 65%, 근육 75%, 뇌 77%, 머리카락 10%, 뼈 12%, 법랑질 거의 0). 입자(1 cm³) 하나에 든 물 g = 비율 × 표 질량
fn bioWaterF(m: i32) -> f32 {
  var wf = 0.0;
  if (m == M_HAIR) { wf = 0.10; } else if (m == M_FAT) { wf = 0.15; } else if (m == M_SKIN) { wf = 0.65; } else if (m == M_MUSCLE || m == M_TONGUE) { wf = 0.75; }
  else if (m == M_BRAIN || m == M_CORD) { wf = 0.77; } else if (m == M_ORGAN || m == M_MUCOSA || m == M_LUNG || m == M_CORNEA) { wf = 0.78; }
  else if (m == M_CART || m == M_VESSEL || m == M_NERVE || m == M_SCLERA) { wf = 0.70; } else if (m == M_TENDON || m == M_LENS) { wf = 0.62; }
  else if (m == M_MARROW) { wf = 0.40; } else if (m == M_BONE) { wf = 0.12; } else if (m == M_DENTIN) { wf = 0.10; } else if (m == M_ENAMEL) { wf = 0.0; }
  return wf;
}
// 타는 동안 쓰는 산소를 나무(0.6 g × 1.4 g O₂/g ÷ 4초) 대비로: 마른 몫 × 산소/연료 비(지방 2.9, 단백질 1.5, 뇌 지질 2.2) ÷ 타는 시간.
// 지방 1.35, 머리카락 2.7, 피부 0.92, 근육 0.47 (근육은 물이 많아 마른 연료가 적으니 산소도 덜 쓰며 천천히 탄다)
fn bioO2(m: i32) -> f32 {
  if (m == M_FAT) { return 1.35; } if (m == M_HAIR) { return 2.7; } if (m == M_SKIN) { return 0.92; } if (m == M_MARROW) { return 1.5; }
  if (m == M_BRAIN || m == M_CORD || m == M_NERVE) { return 0.63; } if (m == M_LUNG) { return 0.28; }
  return 0.5;
}
// 다 마를 때까지 받아야 할 잠열 J (물 1 g 기화 2257 J). mass = 표 질량 g
fn bioDryJ(m: i32, mass: f32) -> f32 { return bioWaterF(m) * mass * 2257.0; }
// 타는 동안 내는 연소열을 그 입자 열용량으로 나눈 온도 분량 K (마른 몫 × 연소열 ÷ 비열). 나무는 15 MJ/kg ÷ 1.7 kJ/kg·K ≈ 8,800 K.
// 지방 39 MJ/kg(마른 몫 85%) ≈ 13,800 K, 머리카락(케라틴) 20 MJ/kg ≈ 5,100 K, 피부 마른 몫 35% ≈ 2,000 K, 근육·장기 ≈ 1,400 K, 골수(지방 많음) ≈ 6,000 K
fn burnK(m: i32) -> f32 {
  if (m == M_FAT) { return 13800.0; } if (m == M_HAIR) { return 5100.0; } if (m == M_MARROW) { return 6000.0; } if (m == M_BRAIN || m == M_CORD || m == M_NERVE) { return 2000.0; }
  if (m == M_SKIN || m == M_TENDON || m == M_CART) { return 2000.0; }
  if (isBio(m)) { return 1400.0; }
  return 8800.0;
}
fn bioHC(m: i32, mass: f32) -> f32 {
  if (!isBio(m) && m != M_BONEFRAG && m != M_GEL) { return -1.0; }
  var cp = 3.5; if (m == M_FAT) { cp = 2.4; } if (m == M_BONE || m == M_BONEFRAG || m == M_DENTIN) { cp = 1.3; } if (m == M_ENAMEL) { cp = 0.75; } if (m == M_GEL) { cp = 3.7; }
  return mass * cp;
}
const QUIET_LIQ: u32 = 144u * 1024u;   // 액체는 세 프레임 내내 0.01칸 안에 머물러야 잠든다 (천천히 수평을 맞추는 흐름을 멈추지 않게)
// 화약 연소 가스 (propgas.wgsl): 보로노이 반지름(칸), 면 넓이(m², 입자 1 cm³ 약속), 힘 고정소수 배율(1/N)
const PG_HW: f32 = 0.45;   // propgas: 입자가 막는 화소 범위 (중심 ± 반 너비)
 const PG_A: f32 = 1e-4; const PG_FS: f32 = 16.0;
// 가스 n mol, 온도 °C, 부피 cm³ → 게이지 압력 Pa (이상 기체 pV = nRT, 대기압 1 atm을 뺀다)
fn pgPress(n: f32, Tc: f32, Vcm3: f32) -> f32 { return max(n * 8.314 * (Tc + 273.15) / (max(Vcm3, 0.5) * 1e-6) - 101325.0, 0.0); }
const PGW_S: f32 = 1000.0;   // gaswall → propgas 운동량 고정 소수 배율 (g·칸/세부단계)
const PG_CTL: i32 = 4 * 262144;   // pg[PG_CTL] = 이번 단계 가스 압력 계산 켜짐, [PG_CTL + 1] = phys가 센 가스 입자 수 (다음 단계용)
const BRIS_N: f32 = 2.0; const BRIS_K: f32 = 0.3;   // 고폭약 파쇄력: 생성 가스 충격 압력 p ∝ V^-BRIS_N, 깨는 문턱 R·BRIS_K (phys·shock)
