// 폭약과 폭발: 실제 폭약 자료(밀도, 폭속, 폭발열, 가스량, 폭발 온도)에서 게임 수치를 계산한다.
//
// 재질 표(assets/mats.json, 원본 web/a_mats.js)의 3번 칸(폭발 반지름 r, 위력 P, 종류 k)을 여기서 다시 정하고,
// 표 끝(NM*MTW 다음)에 재질마다 vec4 두 개를 덧붙인다. 셰이더에서는 `EX(m, 0|1)`로 읽는다.
//   EX0 = (생성 기체 온도 °C, 기체 팽창 압력, 폭발열, 폭연 지연 초)   — 0이면 웹판 기본 동작
//   EX1 = (파편·분류 속도 m/s, TNT 당량(부피당), CJ 압력 GPa, 폭속 m/s)
//
// 물리 근거
// - 폭굉(고폭약): 반응 면이 음속보다 빠른 충격파로 번진다. 폭속 D가 7 km/s면 세부 단계 하나(약 0.35 ms) 동안
//   2 m 넘게 가므로 화면 크기의 장약은 사실상 한 번에 터진다. 그래서 고폭약끼리의 차이는 번지는 속도보다
//   파쇄력(브리전스, Chapman–Jouguet 압력 P_cj = ρD²/4)과 밀어내는 힘(에너지, 가스량)에서 난다.
// - 폭연(흑색 화약, 가연 가스, 수소): 불꽃이 열전달로 번지므로 m/s 수준으로 느리다. 불이 붙은 입자는
//   잠깐 타다가(지연) 터지고, 그 열이 옆 입자에 불을 붙여 줄처럼 번져 간다. 충격파 대신 가스 압력으로 민다.
// - 생성 가스: 고체 폭약 1 kg이 표준 상태로 700~900 L의 기체가 되고, 폭발 온도(3000~4500 °C)에서는
//   그 10배 넘게 부푼다. 이 팽창이 공기 격자에 압력원으로 들어가 폭풍(압력파)이 된다.
// - 파편: 케이스가 받는 속도는 거니(Gurney) 식 v = √(2E) · √((C/M) / (1 + C/(2M)))  (원통형).
use crate::mats::MatDb;

pub struct Ex {
    /// 재질 키 (mats.json ids)
    pub key: &'static str,
    /// 밀도 g/cm³
    pub rho: f32,
    /// 폭속 m/s (폭연은 연소 전파 속도 대신 0)
    pub vod: f32,
    /// TNT 당량 (질량 기준, TNT = 1)
    pub re: f32,
    /// 생성 기체량 L/kg (표준 상태)
    pub gas: f32,
    /// 폭발 온도 °C
    pub t_det: f32,
    /// 폭연 지연 (초): 불이 붙은 입자가 터지기까지. 0이면 폭굉
    pub deflag: f32,
    /// 케이스·라이너 질량비 M/C (파편 폭약, 성형 작약). 0이면 맨 폭약
    pub case_ratio: f32,
    /// 거니 상수 √(2E) m/s
    pub gurney: f32,
    /// 폭발열 MJ/kg (생성 물은 기체로 센 값). 폭굉 생성 가스(HE_GAS)의 내부 에너지가 정확히 이만큼이다
    pub q: f32,
}

/// 기준 자료 (대표값. 군사·산업 폭약 편람의 흔한 수치)
pub const TABLE: &[Ex] = &[
    // TNT: 1.60 g/cm³, 6900 m/s, 740 L/kg, 약 2800 °C
    Ex { key: "TNT", rho: 1.60, vod: 6900.0, re: 1.00, gas: 740.0, t_det: 2800.0, deflag: 0.0, case_ratio: 0.0, gurney: 2440.0, q: 4.2 },
    // 니트로글리세린: 1.59 g/cm³, 7700 m/s, 715 L/kg, 약 4250 °C, TNT 당량 1.5
    Ex { key: "NITRO", rho: 1.59, vod: 7700.0, re: 1.50, gas: 715.0, t_det: 4250.0, deflag: 0.0, case_ratio: 0.0, gurney: 2900.0, q: 6.3 },
    // 고성능 폭약(RDX급): 1.80 g/cm³, 8750 m/s, 903 L/kg, 약 3600 °C, TNT 당량 1.6
    Ex { key: "HEX", rho: 1.80, vod: 8750.0, re: 1.60, gas: 903.0, t_det: 3600.0, deflag: 0.0, case_ratio: 0.0, gurney: 2930.0, q: 5.9 },
    // ── 실제 군용 폭약 (2026-12-12): LLNL Explosives Handbook(Dobratz 1981)·Meyer "Explosives" 편람의 공개 값. 폭발열은 생성 물을 기체로 센 값,
    // TNT 당량은 질량 기준. 고성능 폭약(HEX)이 RDX 값이다
    // C-4: RDX 91% + 가소제 9%. 밀도 1.59~1.60, 폭속 8,040 m/s, TNT 1.34배
    Ex { key: "C4", rho: 1.60, vod: 8040.0, re: 1.34, gas: 900.0, t_det: 3300.0, deflag: 0.0, case_ratio: 0.0, gurney: 2750.0, q: 5.6 },
    // 콤포지션 B: RDX 59.5% + TNT 39.5% + 왁스 1%. 밀도 1.72, 폭속 7,980 m/s, 폭발열은 RDX·TNT 질량 평균 약 5.2 MJ/kg
    Ex { key: "COMPB", rho: 1.72, vod: 7980.0, re: 1.33, gas: 840.0, t_det: 3200.0, deflag: 0.0, case_ratio: 0.0, gurney: 2700.0, q: 5.2 },
    // HMX: 밀도 1.90, 폭속 9,100 m/s(군용 단일 폭약 중 가장 빠름), 가스 782 L/kg
    Ex { key: "HMX", rho: 1.90, vod: 9100.0, re: 1.70, gas: 782.0, t_det: 3800.0, deflag: 0.0, case_ratio: 0.0, gurney: 2970.0, q: 5.7 },
    // PETN: 밀도 1.76, 폭속 8,400 m/s, 가스 780 L/kg, 폭발 온도 4,230 °C (산소 수지 −10%로 거의 다 탐)
    Ex { key: "PETN", rho: 1.76, vod: 8400.0, re: 1.66, gas: 780.0, t_det: 4230.0, deflag: 0.0, case_ratio: 0.0, gurney: 2930.0, q: 5.8 },
    // 셈텍스(H): PETN·RDX 약 85% + 스티렌-부타디엔 고무 결합제. 밀도 1.55, 폭속 약 7,400 m/s, TNT 1.35배
    Ex { key: "SEMTEX", rho: 1.55, vod: 7400.0, re: 1.35, gas: 830.0, t_det: 3500.0, deflag: 0.0, case_ratio: 0.0, gurney: 2600.0, q: 5.3 },
    // 도폭선: PETN 심지를 플라스틱 피복으로 싼 줄. 값은 '줄 1 kg당': 게임 한 칸(굵기 1.1 cm, 1.2 g/cm³)에 PETN 심지가 질량의 40%(약 40 g/m, 굵은 도폭선)라
    // PETN 값 × 0.4 (가스·폭발열·당량). 줄 속 폭속은 약 7,000 m/s (가는 심지라 PETN 덩어리보다 느림)
    Ex { key: "DETCORD", rho: 1.20, vod: 7000.0, re: 0.66, gas: 312.0, t_det: 4230.0, deflag: 0.0, case_ratio: 0.0, gurney: 0.0, q: 2.3 },
    // 파편 폭약: Comp B 충전 + 강철 케이스 (M/C ≈ 2)
    Ex { key: "FRAG", rho: 1.72, vod: 7900.0, re: 1.33, gas: 840.0, t_det: 3000.0, deflag: 0.0, case_ratio: 2.0, gurney: 2700.0, q: 5.0 },
    // 성형 작약: 옥톨 충전 + 구리 라이너. 분류 끝 속도는 8 km/s 안팎
    Ex { key: "HEATC", rho: 1.82, vod: 8480.0, re: 1.70, gas: 830.0, t_det: 3300.0, deflag: 0.0, case_ratio: 0.6, gurney: 2900.0, q: 5.6 },
    // 흑색 화약: 느슨하게 쌓인 가루, 폭연. 280 L/kg, 약 2100 °C, TNT 당량 0.55
    Ex { key: "GUNPOW", rho: 1.00, vod: 0.0, re: 0.55, gas: 280.0, t_det: 2100.0, deflag: 0.06, case_ratio: 0.0, gurney: 0.0, q: 3.0 },
    // 가연 가스(메탄-공기): 화염 온도 약 1950 °C, 연소로 부피 약 7.5배. 화염이 느리게 번진다
    Ex { key: "FGAS", rho: 0.0, vod: 0.0, re: 0.0, gas: 0.0, t_det: 1950.0, deflag: 0.01, case_ratio: 0.0, gurney: 0.0, q: 0.0 },
    // 수소-공기: 화염 온도 약 2100 °C, 불꽃 속도가 메탄의 6~8배
    Ex { key: "H", rho: 0.0, vod: 0.0, re: 0.0, gas: 0.0, t_det: 2100.0, deflag: 0.002, case_ratio: 0.0, gurney: 0.0, q: 0.0 },
];

/// 흑색 화약 연소 생성물: 질량의 약 44%가 가스(CO₂·N₂·CO 등), 나머지는 고체 찌꺼기(탄산칼륨·황산칼륨 등, 연기)
const GP_GASFRAC: f32 = 0.44;
/// 생성물 평균 비열 J/(g·K) (가스와 찌꺼기 합)
const GP_CV: f32 = 1.0;
/// 연소 속도 압력 지수 n (r = a·pⁿ, 흑색 화약 약 0.5)
const GP_BURN_N: f32 = 0.5;
/// 무연화약(SPOW): 니트로셀룰로스계 추진제. 단기(M6: 2570 K, 951 J/g)와 복기(M2: 3319 K, 1077 J/g) 사이 값.
/// 정적 불꽃 온도 2900 K(2627 °C), 가스 몰질량 24 g/mol → 41.7 mol/kg(930 L/kg), 비열비 γ 1.23 → cv = nR/(γ−1) 1.51 J/(g·K).
/// 폭발열 = cv·(2900−293) ≈ 3.9 MJ/kg, 화약력 nRT ≈ 1.0 MJ/kg (흑색 화약은 약 0.3 MJ/kg). 연기 찌꺼기 거의 없음(가스 비율 1).
/// 연소 속도 r = a·p^0.8 (무연화약 0.7~0.9). 1기압에서 한 알갱이(1 cm³ 입자)가 다 타는 데 1.0 s → 1000 bar 4.0 ms, 3000 bar 1.7 ms. 알갱이 크기(=이 시간)는 실제 포처럼 최고 압력이 약 3000 bar가 되게 고름: 이상화 내탄도 계산으로 게임 포(장약비 0.23)에서 0.6 s면 7900 bar, 1.0 s면 3100 bar
/// (흑색 화약: 0.06 s, 1000 bar 1.9 ms). 시험용 env: SPOW_T1(1기압 연소 시간 s), SPOW_N(지수)
const SP_T_C: f32 = 2627.0;
const SP_GAS: f32 = 930.0;
const SP_CV: f32 = 1.51;
const SP_M: f32 = 0.024;
const SP_T1: f32 = 1.0;
const SP_BURN_N: f32 = 0.8;
/// 무연화약 폭발열 J/kg (대포 시험의 효율 계산용)
pub const SP_HEAT: f64 = 3.9e6;
const TNT_RHO: f32 = 1.60;
const TNT_VOD: f32 = 6900.0;
const TNT_GAS: f32 = 740.0;
const TNT_T: f32 = 2800.0;

/// 게임 수치
#[derive(Debug, Clone, Copy, Default)]
pub struct Derived {
    pub r: f32,
    pub p: f32,
    pub heat: f32,
    pub air: f32,
    pub t_prod: f32,
    pub delay: f32,
    pub frag_v: f32,
    pub e: f32,
    pub pcj: f32,
}

impl Ex {
    /// 장약 부피당 에너지 (TNT = 1)
    pub fn energy(&self) -> f32 { self.re * self.rho / TNT_RHO }
    /// Chapman–Jouguet 압력 GPa = ρ D² / 4
    pub fn pcj(&self) -> f32 { self.rho * 1000.0 * self.vod * self.vod / 4.0 / 1e9 }
    /// 케이스가 가져가는 몫을 뺀 남은 에너지 비율 (거니: 케이스 운동 에너지 = ½Mv²)
    fn left(&self) -> f32 {
        if self.case_ratio <= 0.0 { return 1.0; }
        let v = self.frag_v();
        let ke = 0.5 * self.case_ratio * v * v; // C = 1 kg 기준 케이스 운동 에너지
        let e = 0.5 * self.gurney * self.gurney; // 거니 에너지 (J/kg)
        (1.0 - ke / (e * 2.2)).clamp(0.2, 1.0)
    }
    /// 거니 식(원통)으로 구한 파편 속도 m/s
    pub fn frag_v(&self) -> f32 {
        if self.case_ratio <= 0.0 { return 0.0; }
        let cm = 1.0 / self.case_ratio;
        self.gurney * (cm / (1.0 + cm / 2.0)).sqrt()
    }
    /// 생성 가스가 폭발 온도에서 차지하는 부피 (TNT = 1, 장약 부피당)
    fn gas_rel(&self) -> f32 {
        let tk = |t: f32| t + 273.15;
        (self.gas * self.rho * tk(self.t_det)) / (TNT_GAS * TNT_RHO * tk(TNT_T))
    }
    pub fn derive(&self, web_r: f32, web_p: f32) -> Derived {
        let mut d = Derived { t_prod: self.t_det, delay: self.deflag, frag_v: self.frag_v(), pcj: self.pcj(), ..Default::default() };
        if self.rho <= 0.0 {
            // 기체 연료는 입자 하나가 연료-공기 혼합 덩어리라 웹판 r, P를 그대로 쓰고 열과 가스만 바꾼다.
            // 연소 가스는 부피가 7~8배로 늘어 (온도비 약 7.5) 충격파 없이 가스 압력으로 민다.
            d.e = web_p / 55.0; d.r = web_r; d.p = web_p * 0.6;
            d.heat = 30.0 * d.e * (self.t_det / TNT_T);
            d.air = 4.4 * d.e * 1.6;
            return d;
        }
        let e = self.energy();
        let left = self.left();
        d.e = e;
        // 2차원에서 같은 과압이 닿는 거리는 에너지의 제곱근에 비례 (3차원 홉킨슨 세제곱근 법칙의 2차원판)
        d.r = 5.0 * (e * left).sqrt();
        d.p = if self.vod > 0.0 {
            // 폭굉: 파쇄력은 CJ 압력에 비례 (TNT 55)
            55.0 * (self.pcj() / (TNT_RHO * 1000.0 * TNT_VOD * TNT_VOD / 4.0 / 1e9)) * left
        } else {
            // 폭연: 충격파가 약하고 가스로 민다
            55.0 * 0.5 * e.sqrt()
        };
        d.heat = 30.0 * e * left * (self.t_det / TNT_T);
        d.air = 4.4 * self.gas_rel() * left * if self.vod > 0.0 { 1.0 } else { 1.8 };
        d
    }
}

/// HE_GAS=0이면 고폭약이 예전처럼 폭풍 마당(반지름·위력)으로만 민다
pub fn he_gas() -> bool { std::env::var("HE_GAS").map(|v| v != "0").unwrap_or(true) }

/// 재질 표에 반영한다. 재질을 더 붙이는 단계(circuit::add_mats 등)가 다 끝난 뒤 마지막에 한 번
pub fn apply(db: &mut MatDb) {
    if std::env::var("EX_OFF").is_ok() { return; }
    let nm = db.mats.len();
    let base = nm * db.mtw * 4;
    db.table.truncate(base);
    // 재질마다 vec4 두 개(EX) + 하나(EXG: 폭굉 생성 가스)
    db.table.resize(base + nm * 3 * 4, 0.0);
    for x in TABLE {
        let id = if x.key == "H" { db.el.get("H").copied() } else { db.ids.get(x.key).copied() };
        let Some(m) = id else { continue };
        let o3 = (m * db.mtw + 3) * 4;
        let d = x.derive(db.table[o3], db.table[o3 + 1]);
        db.table[o3] = d.r;
        db.table[o3 + 1] = d.p;
        let o = base + m * 8;
        db.table[o..o + 8].copy_from_slice(&[d.t_prod, d.air, d.heat, d.delay, d.frag_v, d.e, d.pcj, x.vod]);
        // EXG(m) = (생성 가스 mol, 열용량 J/K, 폭발열 J, 0) — 입자 하나 기준. 맨 고폭약(케이스·라이너 없는 폭굉)만:
        // 터지는 순간 입자가 그 자리에서 '폭굉 생성 가스'(화약 가스 PGAS와 같은 압력 계산, 질량은 폭약 그대로)가 된다.
        // 열용량 C = 폭발열 / (폭발 온도 − 상온)이라 가스 내부 에너지가 실제 폭발열과 같고, 압력 nRT/V로 둘레를 밀며 단열 팽창으로 식는다.
        // γ − 1 = nR/C: TNT 0.18, RDX 0.21 (실제 생성 가스 1.2 안팎). 1 cm³에 갇힌 처음 압력은 2~3 GPa
        if he_gas() && x.vod > 0.0 && x.case_ratio <= 0.0 && x.q > 0.0 {
            let m_g = db.table_mass(m);
            let n = x.gas * 1e-3 * (m_g * 1e-3) / 0.022414;
            let qj = x.q * 1e3 * m_g;                        // MJ/kg × g = kJ → J
            let c = qj / (x.t_det - 22.0);
            let og = base + nm * 8 + m * 4;
            // w: 산소 수지가 음수(TNT −74 %, RDX −22 %)라 생성 가스에 CO·H₂·그을음이 남아 둘레 공기와 다시 타는(후연소) 폭약이면 1.
            // 그 불덩이가 화구다(TNT는 후연소 열이 폭발열보다 크다). 니트로글리세린(+3.5 %)은 남는 연료가 없어 0
            let ab = if x.key == "NITRO" { 0.0 } else { 1.0 };
            db.table[og..og + 4].copy_from_slice(&[n, c, qj, ab]);
        }
    }
    // 화약 연소 가스(PGAS, src/propgas.rs): 흑색 화약 한 입자(1 cm³)가 다 타면 내는 가스와 그 성질
    if let (Some(&pg), Some(&gp)) = (db.ids.get("PGAS"), db.ids.get("GUNPOW")) {
        let x = TABLE.iter().find(|x| x.key == "GUNPOW").unwrap();
        let m_g = db.table_mass(gp);                       // 화약 입자 질량 g (재질 표 밀도 × 1 cm³)
        db.table[(pg * db.mtw) * 4 + 1] = m_g;            // 가스 입자 질량 = 타기 전 화약 그대로 (찌꺼기 포함, 운동량 보존)
        let n = x.gas * 1e-3 * (m_g * 1e-3) / 0.022414;     // 표준 상태 gas L/kg → mol
        let c = m_g * GP_CV;                               // 연소 생성물(가스 + 찌꺼기) 열용량 J/K
        let o = base + pg * 8;
        // EX0 = (불꽃 온도 °C, 다 탔을 때 가스 mol, 열용량 J/K, 1기압에서 다 타는 시간 s), EX1 = (가스 몰질량 kg/mol, 연소 압력 지수, 0, 0)
        db.table[o..o + 8].copy_from_slice(&[x.t_det, n, c, x.deflag, GP_GASFRAC * m_g * 1e-3 / n, GP_BURN_N, 0.0, 0.0]);
    }
    // 무연화약(SPOW): 불이 붙으면 같은 화약 가스(PGAS) 입자가 되고 F_SPG 표시로 이 칸의 값을 쓴다 (phys.wgsl). EX(SPOW) 배치는 EX(PGAS)와 같다:
    // (불꽃 온도 °C, 다 탔을 때 가스 mol, 열용량 J/K, 1기압 연소 시간 s), (가스 몰질량 kg/mol, 연소 압력 지수, 0, 0).
    // 0이 아닌 4번째 값(연소 시간)이 '폭연 폭약'(불이 옆으로 번짐) 표시도 겸한다
    if let (Some(&_pg), Some(&sp)) = (db.ids.get("PGAS"), db.ids.get("SPOW")) {
        let envf = |k: &str, d: f32| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        let m_g = db.table_mass(sp);
        let n = SP_GAS * 1e-3 * (m_g * 1e-3) / 0.022414;
        let o = base + sp * 8;
        db.table[o..o + 8].copy_from_slice(&[SP_T_C, n, m_g * SP_CV, envf("SPOW_T1", SP_T1), SP_M, envf("SPOW_N", SP_BURN_N), 0.0, 0.0]);
    }
}

/// 마우스 정보 창 등에 쓸 한 줄 설명
#[allow(dead_code)]
pub fn describe(db: &MatDb, m: usize) -> Option<String> {
    let o = db.mats.len() * db.mtw * 4 + m * 8;
    let ex = db.table.get(o..o + 8)?;
    if ex[0] <= 0.0 || Some(&m) == db.ids.get("PGAS") { return None; }
    let kind = if ex[7] > 0.0 { format!("폭굉 {:.0} m/s, CJ 압력 {:.0} GPa", ex[7], ex[6]) } else { "폭연 (불꽃이 번지며 탐)".to_string() };
    let mut s = format!("{kind}, 폭발 온도 {:.0}°C", ex[0]);
    if ex[5] > 0.0 { s += &format!(", TNT 당량 {:.2}", ex[5]); }
    if ex[4] > 0.0 { s += &format!(", 파편 {:.0} m/s", ex[4]); }
    Some(s)
}


/// 헤드리스 시험: PROBE=1 PROBE_EX=TNT  (바닥에 80칸 줄 장약, 왼쪽 끝에 불, 오른쪽에 돌 덩어리)
pub fn probe(e: &mut crate::engine::Engine, key: &str) {
    use crate::engine::SpawnOpt;
    let (w, h) = (e.w as i32, e.h as i32);
    let wall = e.db.id("WALL"); let stone = e.db.id("STONE");
    let m = if key == "H" { e.db.el["H"] } else { e.db.id(key) };
    let gas = e.db.mats[m].kind == crate::mats::K_GAS;
    for x in 0..w { for y in h - 4..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    let y0 = h - 4;
    let (x0, x1, th) = (100, 180, if gas { 10 } else { 3 });
    let mut nex = 0;
    for x in x0..x1 { for y in y0 - th..y0 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, m, SpawnOpt::default()); nex += 1; } }
    // 시험 PROBE_EX_STEEL=1: 장약 위아래에 강철 판(반응 장갑·전차 금속에 붙은 폭약)
    if std::env::var("PROBE_EX_STEEL").is_ok() { let st = e.db.id("STEEL"); let gs = e.new_group(); for x in x0 - 10..x1 + 10 { for y in [y0 - th - 2, y0 - th - 1] { e.spawn(x as f32 + 0.5, y as f32 + 0.5, st, SpawnOpt { group: gs, ..Default::default() }); } } }
    let g = e.new_group();
    for x in 190..200 { for y in y0 - 10..y0 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, stone, SpawnOpt { group: g, ..Default::default() }); } }
    e.frame(false, false);
    // 기폭: 왼쪽 끝을 3000 °C로
    for y in y0 - th..y0 { e.spawn(x0 as f32 - 0.5, y as f32 + 0.5, m, SpawnOpt { temp: Some(3000.0), ..Default::default() }); }
    let t0 = std::time::Instant::now();
    let nf: usize = std::env::var("PROBE_N").ok().and_then(|v| v.parse().ok()).unwrap_or(24);
    let mut done_at = None;
    for k in 0..nf {
        e.frame(true, false);
        e.read_sync();
        let (mut left, mut front, mut smax, mut tmax, mut hot, mut moved) = (0, f32::MAX, 0.0f32, -300.0f32, 0, 0);
        for s in 0..e.rb.n {
            let p = e.rb.data[s * 8]; let q = e.rb.data[s * 8 + 1]; let mm = q[0] as usize; if mm == 0 { continue; }
            if mm == m && p[0] > x0 as f32 { left += 1; front = front.min(p[0]); }
            if mm == stone || e.db.mats[mm].name.contains("자갈") { smax = smax.max((p[2] * p[2] + p[3] * p[3]).sqrt()); if p[0] > 205.0 { moved += 1; } }
            if mm != wall { tmax = tmax.max(q[1]); if q[1] > 1000.0 { hot += 1; } }
        }
        { let mut ne = 0; let mut nm: std::collections::BTreeMap<String, usize> = Default::default(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let r = e.rb.data[s * 8 + 2]; if q[0] >= 0.5 && r[2] > 0.5 { ne += 1; *nm.entry(format!("{}:{:.0}", e.db.mats[q[0] as usize].name, r[2])).or_default() += 1; } } let pl = e.db.id("PLASMA"); let mut npl: std::collections::BTreeMap<String, usize> = Default::default(); let mut tpl = 0.0f32; for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0] as usize == pl { let a = q[3] as i32; let nmz = if a > 0 && (a as usize) < e.db.mats.len() { e.db.mats[a as usize].name.clone() } else { format!("aux{a}") }; *npl.entry(nmz).or_default() += 1; tpl = tpl.max(q[1]); } } println!("  ELEC f{k}: {ne} {:?} arcs {} | 플라스마 {:?} 최고 {tpl:.0}°C", nm, e.fx.arcs, npl); }
        if let Ok(dir) = std::env::var("PROBE_PNG") { let _ = std::fs::create_dir_all(&dir); crate::capture::save_png(e, &std::path::Path::new(&dir).join(format!("f{k:04}.png")), 0.0); }
        if left == 0 && done_at.is_none() { done_at = Some(k); }
        println!("{key} f{k:02}: 남은 장약 {left}/{nex} 앞 x{front:.0} | 돌 최고 속도 {smax:.3} 밀려난 돌 {moved} | 최고 {tmax:.0}°C, 1000°C 넘는 입자 {hot} ({:.0}s)", t0.elapsed().as_secs_f32());
    }
    println!("{key}: 다 터진 프레임 {done_at:?}");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers() {
        for x in TABLE { let d = x.derive(3.0, 18.0); println!("{:7} {:?}", x.key, d); }
        let tnt = TABLE[0].derive(5.0, 55.0);
        assert!((tnt.r - 5.0).abs() < 0.01 && (tnt.p - 55.0).abs() < 0.1 && (tnt.air - 4.4).abs() < 0.01);
        let by = |k: &str| TABLE.iter().find(|x| x.key == k).unwrap();
        let hex = by("HEX").derive(9.0, 110.0);
        assert!(hex.p > 80.0 && hex.r > tnt.r);
        let frag = by("FRAG");
        // 군용 폭약: 파쇄력(CJ 압력) 순서 HMX > HEX(RDX) > PETN > 콤포 B > C-4 > TNT (실제 CJ 압력 39 > 34 > 31 > 29 > 26 > 19 GPa)
        assert!(by("HMX").pcj() > hex.pcj && hex.pcj > by("PETN").pcj() && by("PETN").pcj() > by("COMPB").pcj() && by("COMPB").pcj() > by("C4").pcj() && by("C4").pcj() > TABLE[0].pcj());
        assert!(frag.frag_v() > 1300.0 && frag.frag_v() < 2000.0, "{}", frag.frag_v());
    }
}

/// 헤드리스 에너지 시험: PROBE=1 PROBE_EXE=HEX [EXE_N=8 장약 한 변 칸, EXE_GAP=6 강철 덩어리까지 칸, PROBE_N=20]
/// 공중에 정사각 장약, 오른쪽에 고정 안 한 강철 덩어리(12×6). 프레임마다 화학 에너지·가스 내부 에너지·운동 에너지 장부와 강철 덩어리 속도
pub fn probe_energy(e: &mut crate::engine::Engine, key: &str) {
    use crate::engine::SpawnOpt;
    let envu = |k: &str, d: i32| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let (w, h) = (e.w as i32, e.h as i32);
    let wall = e.db.id("WALL"); let steel = e.db.id("STEEL");
    let m = e.db.id(key);
    let pgas = e.db.id("PGAS");
    let ns = envu("EXE_N", 8); let gap = envu("EXE_GAP", 6);
    for x in 0..w { for y in h - 3..h { e.spawn(x as f32 + 0.5, y as f32 + 0.5, wall, SpawnOpt::default()); } }
    let (cx, cy) = (w / 2 - 20, h - 3 - 40);
    let mut nex = 0;
    for x in cx - ns / 2..cx + ns / 2 { for y in cy - ns / 2..cy + ns / 2 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, m, SpawnOpt::default()); nex += 1; } }
    let g = e.new_group();
    let sx0 = cx + ns / 2 + gap;
    // EXE_TGT: 표적 재질(기본 STEEL), EXE_TW·EXE_TH: 두께·높이 칸, EXE_PIN=1: 고정
    let steel = std::env::var("EXE_TGT").ok().map(|k| e.db.id(&k)).unwrap_or(steel);
    let (tw, th) = (envu("EXE_TW", 6), envu("EXE_TH", 12));
    let pin = std::env::var("EXE_PIN").is_ok();
    for x in sx0..sx0 + tw { for y in cy - th / 2..cy + th / 2 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, steel, SpawnOpt { group: g, flags: if pin { 1 } else { 0 }, ..Default::default() }); } }
    e.frame(false, false);
    let nm = e.db.mats.len(); let base = nm * e.db.mtw * 4;
    let exg = |db: &crate::mats::MatDb, mm: usize| -> [f32; 4] { let o = base + nm * 8 + mm * 4; [db.table[o], db.table[o + 1], db.table[o + 2], db.table[o + 3]] };
    let x = TABLE.iter().find(|x| x.key == key);
    let q_each = x.map(|x| x.q * 1e3 * e.db.table_mass(m)).unwrap_or(0.0);
    println!("{key}: 장약 {nex}칸 {:.0} g, 폭발열 {:.1} kJ (입자당 {:.0} J), EXG {:?}", nex as f32 * e.db.table_mass(m), nex as f32 * q_each / 1e3, q_each, exg(&e.db, m));
    // EXE_SETTLE(기본 8): 기폭 전에 물리를 돌리는 프레임 수. 장약 크기(가장자리까지 거리)가 이웃끼리 풀려 맞춰지는 데 장약 반두께만큼 풀기가 든다(shock.rs가 프레임마다 앞 4 세부 단계에 푼다)
    for _ in 0..envu("EXE_SETTLE", 8) { e.frame(true, false); }
    // 기폭: 왼쪽 가장자리에 3000 °C 하나. 기다리는 동안 장약이 떨어져 움직였을 수 있으니 지금 자리에서 가운데 줄의 가장 왼쪽 장약 옆에
    e.read_sync();
    let (mut ix, mut iy) = ((cx - ns / 2) as f32 - 0.5, cy as f32 + 0.5);
    { let mut best = f32::MAX; let mut yc = 0.0f32; let mut nn = 0.0f32; for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0].round() as usize == m { yc += e.rb.data[s * 8][1]; nn += 1.0; } } if nn > 0.0 { yc /= nn; for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let p = e.rb.data[s * 8]; if q[0].round() as usize == m && (p[1] - yc).abs() < 0.6 && p[0] < best { best = p[0]; ix = p[0] - 1.0; iy = p[1]; } } } }
    e.spawn(ix, iy, m, SpawnOpt { temp: Some(3000.0), ..Default::default() });
    let nf: usize = std::env::var("PROBE_N").ok().and_then(|v| v.parse().ok()).unwrap_or(20);
    if let Some(dt) = std::env::var("EXE_DT").ok().and_then(|v| v.parse::<f32>().ok()) { e.dt = dt; }
    let cs = crate::engine::cells_to_ms(1.0, e.db.sub);
    let t0 = std::time::Instant::now();
    for k in 0..nf {
        // 프레임 벽시계 시간(GPU 끝날 때까지): 폭발 순간 세부 단계 쪼개기 비용을 main 예전 모델(HE_GAS=0)과 비교
        let tf = std::time::Instant::now();
        e.frame(true, false);
        e.read_sync();
        let fms = tf.elapsed().as_secs_f64() * 1e3;
        let (mut ug, mut kg, mut ks, mut left, mut ngas, mut pmax, mut vg, mut gx) = (0.0f64, 0.0f64, 0.0f64, 0, 0, 0.0f32, 0.0f32, 0.0f32);
        let (mut sp, mut sm, mut sn) = ([0.0f64; 2], 0.0f64, 0);
        for s in 0..e.rb.n {
            let p = e.rb.data[s * 8]; let q = e.rb.data[s * 8 + 1]; let mm = q[0].round() as usize; if mm == 0 || mm == wall { continue; }
            let v2 = ((p[2] * cs).powi(2) + (p[3] * cs).powi(2)) as f64;
            if mm == m { left += 1; }
            if mm == pgas && q[3] > 1000.5 {
                let src = q[3].round() as usize - 1000; let g4 = exg(&e.db, src); let mg = e.db.table_mass(src) as f64;
                ug += g4[1] as f64 * (q[1] as f64 - 22.0); kg += 0.5 * mg * 1e-3 * v2; ngas += 1; pmax = pmax.max(e.rb.data[s * 8 + 5][3]); vg = vg.max(v2.sqrt() as f32); gx = gx.max((p[0] - cx as f32).abs().max((p[1] - cy as f32).abs()));
            } else {
                let mg = e.db.table_mass(mm) as f64; ks += 0.5 * mg * 1e-3 * v2;
                if mm == steel { sp[0] += mg * (p[2] * cs) as f64; sp[1] += mg * (p[3] * cs) as f64; sm += mg; sn += 1; }
            }
        }
        let nbr = (0..e.rb.n).filter(|&s| e.rb.data[s * 8 + 1][0].round() as usize == steel && (e.rb.data[s * 8 + 2][1] as i32) & 32 != 0).count();
        // 표적 처음 칸(sx0..)마다 깨진 수: 두께 방향으로 어디까지 깨졌는지 (EXE_DBG)
        if std::env::var("EXE_DBG").is_ok() { let mut col = vec![0usize; tw as usize]; for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0].round() as usize != steel || (e.rb.data[s * 8 + 2][1] as i32) & 32 == 0 { continue; } let x0 = e.rb.data[s * 8][0]; let c = (x0 - sx0 as f32).floor() as i64; if c >= 0 && (c as usize) < tw as usize { col[c as usize] += 1; } } println!("   표적 칸별(앞→뒤) 깨짐 {col:?}"); }
        if std::env::var("EXE_DBG").is_ok() { let mut rows = vec![0usize; th as usize]; for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let p = e.rb.data[s * 8]; if q[0].round() as usize != steel || (e.rb.data[s * 8 + 2][1] as i32) & 32 != 0 || p[0] < sx0 as f32 - 1.0 || p[0] >= (sx0 + tw) as f32 + 1.0 { continue; } let r = (p[1] - (cy - th / 2) as f32).floor() as i64; if r >= 0 && (r as usize) < th as usize { rows[r as usize] += 1; } } let open = rows.iter().filter(|&&c| c == 0).count(); let thin = rows.iter().map(|&c| c).min().unwrap_or(0); println!("   뚫린 줄 {open} / {th}, 가장 얇은 줄 {thin}칸 (안 깨진 칸만)"); if std::env::var("EXE_ROWS").is_ok() { println!("   줄별 {rows:?}"); } }
        if let Ok(dir) = std::env::var("PROBE_PNG") { let _ = std::fs::create_dir_all(&dir); crate::capture::save_png(e, &std::path::Path::new(&dir).join(format!("{key}_f{k:02}.png")), k as f32 / 60.0); }
        if std::env::var("EXE_DBG").is_ok() { let mut hm: std::collections::BTreeMap<(usize, i32, i32), usize> = Default::default(); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; let mm = q[0].round() as usize; if mm == 0 || mm == wall || mm == steel { continue; } *hm.entry((mm, q[3].round() as i32 / 1000, (e.rb.data[s * 8 + 2][1] as i32) & (16 | 16384))).or_default() += 1; } println!("   재질(번호, aux/1000, 깃발 DET|DETGO): {hm:?}"); let fire = e.db.id("FIRE"); let (mut c, mut st, mut x0, mut x1, mut y0, mut y1, mut vs) = (0usize, 0f32, 1e9f32, -1e9f32, 1e9f32, -1e9f32, 0f32); for s in 0..e.rb.n { let q = e.rb.data[s * 8 + 1]; if q[0].round() as usize != fire { continue; } let p = e.rb.data[s * 8]; c += 1; st += q[1]; x0 = x0.min(p[0]); x1 = x1.max(p[0]); y0 = y0.min(p[1]); y1 = y1.max(p[1]); vs += (p[2] * p[2] + p[3] * p[3]).sqrt(); } if c > 0 { println!("   불 {c}개 평균 {:.0}°C x {x0:.0}~{x1:.0} y {y0:.0}~{y1:.0} 평균 속도(칸/단계) {:.3}", st / c as f32, vs / c as f32); } }
        let vs = if sm > 0.0 { ((sp[0] / sm).powi(2) + (sp[1] / sm).powi(2)).sqrt() } else { 0.0 };
        println!("{key} f{k:02} t={:.2}ms: 남은 장약 {left} 가스 {ngas} 최고 {pmax:.0} bar 빠르기 {vg:.0} m/s 퍼짐 {gx:.0}칸 | 가스 내부 {:.2} kJ 가스 운동 {:.2} kJ 고체·기타 운동 {:.2} kJ | 표적 {sn}칸(깨짐 {nbr}) {:.0} m/s ({:.0}s, 프레임 {fms:.1} ms)",
            e.sim_t * 1e3, ug / 1e3, kg / 1e3, ks / 1e3, vs, t0.elapsed().as_secs_f32());
    }
}

/// 폭약 하나에 장면 전체 고정이 풀리던 신고 재현: PROBE=1 PROBE_SCENE=hemelt:mbt [HM_EX=PETN HM_AT=x,y HM_N=한 변 칸 HM_PNG=폴더 PROBE_N]
/// 장면을 깔고 장약(정사각)을 놓아 한 프레임 둔 뒤 한쪽 모서리에 3000 °C를 붙인다. 프레임마다 고정(F_PIN)·깨짐 입자 수와 거리대별 깨짐을 찍는다
fn exk_g() -> String { std::env::var("HM_EX").unwrap_or("PETN".into()) }
pub fn melt_probe(e: &mut crate::engine::Engine, key: &str) {
    use crate::engine::SpawnOpt;
    if std::env::var("HM_AGAIN").is_err() || std::env::var("HM_NORESET").is_err() { let s = crate::scenes::build(&e.db, key).expect("장면"); crate::scenes::commit(e, &s); }
    // HM_FLOOR=x0,x1,y0,y1: 고정 강철 판을 깐다 (사용자 장면처럼 큰 고정 구조)
    if let Some(f) = std::env::var("HM_FLOOR").ok().map(|v| v.split(',').filter_map(|x| x.parse::<i32>().ok()).collect::<Vec<_>>()) { let st = e.db.id("STEEL"); let g = e.new_group(); for y in f[2]..f[3] { for x in f[0]..f[1] { e.spawn(x as f32 + 0.5, y as f32 + 0.5, st, SpawnOpt { group: g, flags: crate::engine::F_PIN, ..Default::default() }); } } }
    let exk = std::env::var("HM_EX").unwrap_or("PETN".into()); let m = e.db.id(&exk);
    let at: Vec<f32> = std::env::var("HM_AT").ok().map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or(vec![200.0, 190.0]);
    let n: i32 = std::env::var("HM_N").ok().and_then(|v| v.parse().ok()).unwrap_or(6);
    // HM_V=m/s: 사용자 '복합 탄'처럼 장약을 한 덩어리(용접)로 묶어 +x로 쏜다. HM_NOSE=k: 앞 k열은 강철. 불은 안 붙인다(맞아서 터지는지 본다)
    let hv: Option<f32> = std::env::var("HM_V").ok().and_then(|v| v.parse().ok());
    let nose: i32 = std::env::var("HM_NOSE").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let hw: i32 = std::env::var("HM_W").ok().and_then(|v| v.parse().ok()).unwrap_or(n);
    // HM_STALE=k: 장약이 받을 다음 입자 자리 k개(앞에서부터)의 충격 칸(3)에 지난 폭발이 남긴 듯한 값(압력 20 GPa급·펄스 10칸)을 미리 써 둔다
    if let Some(k) = std::env::var("HM_STALE").ok().and_then(|v| v.parse::<usize>().ok()) { let h = e.next_slots() as usize; for i in h..h + k { e.pg_poke(i * 4 + 3, (20000 << 15) | 100); } println!("   지난 값 흉내: 자리 {h}..{} 칸 3", h + k); }
    let sg = if hv.is_some() { e.new_group() } else { 0.0 };
    let vx = hv.map(|v| crate::armor::ms_to_cells(v)).unwrap_or(0.0);
    for y in 0..n { for x in 0..hw { let mm = if x >= hw - nose { e.db.id("STEEL") } else { m }; e.spawn(at[0] + x as f32 + 0.5, at[1] - y as f32 - 0.5, mm, SpawnOpt { group: sg, vx, flags: if hv.is_some() { crate::engine::F_WELD } else { 0 }, ..Default::default() }); } }
    // HM_AT2=x,y: 두 번째 장약(같은 크기, 따로 놓임: 첫 장약 가스에 닿아 옮겨 터진다)
    if let Some(a2) = std::env::var("HM_AT2").ok().map(|v| v.split(',').filter_map(|x| x.parse::<f32>().ok()).collect::<Vec<_>>()) { for y in 0..n { for x in 0..n { e.spawn(a2[0] + x as f32 + 0.5, a2[1] - y as f32 - 0.5, m, SpawnOpt::default()); } } }
    if hv.is_none() { for _ in 0..4 { e.frame(true, false); } } else { e.frame(false, false); }
    let count = |e: &mut crate::engine::Engine| { e.read_sync(); let (mut pin, mut brk, mut alive, mut far_brk, mut far_unpin) = (0, 0, 0, 0, 0);
        for i in 0..e.rb.n { let q = e.rb.data[i * 8 + 1]; if q[0] < 0.5 { continue; } alive += 1; let fl = e.rb.data[i * 8 + 2][1] as i32; let p = e.rb.data[i * 8];
            let far = (p[0] - at[0]).hypot(p[1] - at[1]) > 40.0;
            if fl & 1 != 0 { pin += 1; } if fl & 32 != 0 { brk += 1; if far { far_brk += 1; } } if far && fl & 1 == 0 && e.db.mats[q[0] as usize].kind == crate::mats::K_SOLID && p[1] < 199.0 { far_unpin += 1; } }
        if std::env::var("HM_PG").is_ok() { let pg = e.pg_dump(e.rb.n); let (mut mx, mut mxg, mut s23) = (0i32, 0i32, 0usize); let (pgas, ) = (e.db.id("PGAS"), );
            for i in 0..e.rb.n { let q = e.rb.data[i * 8 + 1]; if q[0] < 0.5 { continue; } let mm = q[0] as usize; let v3 = pg[i * 4 + 3];
                if mm == pgas { mxg = mxg.max(v3 >> 15); } else if e.db.mats[mm].name == exk_g() { mx = mx.max(v3 >> 15); } else if pg[i * 4 + 2] != 0 || v3 != 0 { s23 += 1; } }
            println!("   pg: 폭약 M 최대 {:.1}칸, 가스 M 최대 {:.1}칸, 충격 남은 고체 {s23}", mx as f32 * 0.1, mxg as f32 * 0.1); }
        if std::env::var("HM_HIST").is_ok() { let mut h = vec![0usize; 26]; let mut hy = vec![0usize; 11]; for i in 0..e.rb.n { let q = e.rb.data[i * 8 + 1]; if q[0] < 0.5 { continue; } let fl = e.rb.data[i * 8 + 2][1] as i32; if fl & 32 == 0 { continue; } let p = e.rb.data[i * 8]; h[((p[0] / 20.0) as usize).min(25)] += 1; hy[((p[1] / 20.0) as usize).min(10)] += 1; } println!("   깨짐 x 20칸 묶음 {:?} y {:?}", h, hy); }
        (alive, pin, brk, far_brk, far_unpin) };
    println!("기폭 전 (입자, 고정, 깨짐, 40칸 밖 깨짐, 40칸 밖 안 고정 고체) {:?}", count(e));
    if hv.is_none() && std::env::var("HM_NOIGN").is_err() { e.spawn(at[0] - 0.5, at[1] - 0.5, m, SpawnOpt { temp: Some(3000.0), ..Default::default() }); }
    let mut tc = crate::snapshot::TimeCtl::default(); tc.set(std::env::var("HM_TIME").ok().and_then(|v| v.parse().ok()).unwrap_or(100.0)); let base = e.sub_steps.max(1);
    let nf: usize = std::env::var("PROBE_N").ok().and_then(|v| v.parse().ok()).unwrap_or(10);
    for k in 0..nf {
        let t = std::time::Instant::now(); if std::env::var("HM_TIME").is_ok() { let (ns, dt) = tc.steps(base, true); tc.run(e, ns, dt); } else { e.frame(true, false); } let c = count(e);
        println!("{exk} f{k:02} (입자, 고정, 깨짐, 40칸 밖 깨짐, 40칸 밖 안 고정 고체) {c:?} 쪼갬 {} ({:.0} ms)", e.split, t.elapsed().as_secs_f64() * 1e3);
        // HM_RT=k: k 프레임 뒤 장치 끊김 복구처럼 마지막 읽기 상태(rb)로 저장하고 다시 불러온다 (PR 120 경로)
        if std::env::var("HM_RT").ok().and_then(|v| v.parse::<usize>().ok()) == Some(k) { let b = crate::snapshot::encode_cpu(e, 1.0); e.reset(); let r = crate::snapshot::decode(e, &b); for _ in 0..2 { e.frame(false, false); } println!("   복구 왕복 {:?} → {:?}", r.as_ref().map(|x| x.1.clone()), count(e)); }
        if let Ok(dir) = std::env::var("HM_PNG") { let _ = std::fs::create_dir_all(&dir); crate::capture::save_png(e, &std::path::Path::new(&dir).join(format!("f{k:02}.png")), k as f32 / 60.0); }
    }
    // HM_TWICE=1: 장면을 다시 깔고(재시작 버튼처럼) 같은 장약을 한 번 더 터뜨린다 (지난 폭발이 남긴 pg 값이 새 입자에 남는지)
    if std::env::var("HM_TWICE").is_ok() && std::env::var("HM_AGAIN").is_err() { unsafe { std::env::set_var("HM_AGAIN", "1"); for kv in std::env::var("HM_TWICE").unwrap_or_default().split(';').filter(|x| x.contains('=')) { let (k, v) = kv.split_once('=').unwrap(); if v.is_empty() { std::env::remove_var(k); } else { std::env::set_var(k, v); } } } if std::env::var("HM_NORESET").is_ok() { for _ in 0..30 { e.frame(true, false); } } else if std::env::var("HM_RELOAD").is_ok() { let b = crate::snapshot::encode_cpu(e, 1.0); e.reset(); let _ = crate::snapshot::decode(e, &b); } else { e.reset(); } println!("--- 다시 깔고 한 번 더"); let k2 = std::env::var("HM_KEY2").unwrap_or(key.to_string()); melt_probe(e, &k2); }
}

/// 재시작하면 폭약이 저절로 터지던 신고 재현: PROBE_SCENE=rsdet:장면. 바닥 위에 화약·HMX 덩이(안 건드림)와 PETN 장약을 놓고 저장(재시작 기준) →
/// PETN에 불 → RS_N프레임 돌림 → 저장 상태로 되돌림(재시작 버튼과 같은 불러오기) → RS_AFTER프레임 동안 화약·HMX가 저절로 터지거나 타는지 센다.
/// RS_TIME=%: 슬로모션, RS_SHOT=1: 폭발 대신 강철 탄을 쏨, RS_REP=k: 폭발→재시작을 k번 되풀이
pub fn restart_probe(e: &mut crate::engine::Engine, key: &str) {
    use crate::engine::SpawnOpt;
    let s = crate::scenes::build(&e.db, key).expect("장면"); crate::scenes::commit(e, &s);
    let env = |k: &str, d: f32| std::env::var(k).ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(d);
    let (gp, hmx, petn, st) = (e.db.id("GUNPOW"), e.db.id("HMX"), e.db.id("PETN"), e.db.id("STEEL"));
    let g = e.new_group();
    if std::env::var("RS_NOFLOOR").is_err() { for y in 185..199 { for x in 40..300 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, st, SpawnOpt { group: g, flags: crate::engine::F_PIN, ..Default::default() }); } } }
    if std::env::var("RS_NOGP").is_err() { for y in env("RS_Y", 175.0) as i32..env("RS_Y", 175.0) as i32 + 10 { for x in env("RS_GX", 60.0) as i32..env("RS_GX", 60.0) as i32 + 10 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, gp, SpawnOpt::default()); } } }
    let hx = env("RS_HX", 110.0) as i32;
    for y in env("RS_Y", 175.0) as i32..env("RS_Y", 175.0) as i32 + 10 { for x in hx..hx + 10 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, hmx, SpawnOpt::default()); } }
    let px = env("RS_PX", 200.0) as i32;
    for y in 177..185 { for x in px..px + 8 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, petn, SpawnOpt::default()); } }
    for _ in 0..4 { e.frame(true, false); e.read_sync(); }
    let save = crate::snapshot::encode_cpu(e, 1.0);
    let count = |e: &mut crate::engine::Engine| { e.read_sync(); let (mut ngp, mut nh, mut gas, mut hot, mut burn) = (0, 0, 0, 0, 0); let pg = e.db.id("PGAS");
        for i in 0..e.rb.n { let q = e.rb.data[i * 8 + 1]; if q[0] < 0.5 { continue; } let m = q[0] as usize; let fl = e.rb.data[i * 8 + 2][1] as i32;
            if m == gp { ngp += 1; if q[1] > 100.0 { hot += 1; } if fl & (16 | 16384 | 256) != 0 { burn += 1; } } if m == hmx { nh += 1; if q[1] > 100.0 { hot += 1; } if fl & (16 | 16384 | 256) != 0 { burn += 1; } } if m == pg { gas += 1; } }
        (ngp, nh, gas, hot, burn) };
    println!("처음 (화약, HMX, 화약 가스, 뜨거운 화약·HMX, 타는·폭굉 깃발) {:?}", count(e));
    let mut tc = crate::snapshot::TimeCtl::default(); tc.set(env("RS_TIME", 100.0)); let base = e.sub_steps.max(1);
    let mut step = |e: &mut crate::engine::Engine, tc: &mut crate::snapshot::TimeCtl| { if env("RS_TIME", 100.0) < 100.0 { let (n, dt) = tc.steps(base, true); tc.run(e, n, dt); } else { e.frame(true, false); } };
    for rep in 0..env("RS_REP", 1.0) as usize {
        if std::env::var("RS_SHOT").is_ok() { let v = crate::armor::ms_to_cells(env("RS_V", 1500.0)); for y in 170..174 { for x in 150..160 { e.spawn(x as f32 + 0.5, y as f32 + 0.5, st, SpawnOpt { vx: v * 0.7, vy: v * 0.7, ..Default::default() }); } } }
        else { e.spawn(px as f32 - 0.5, 184.5, petn, SpawnOpt { temp: Some(3000.0), ..Default::default() }); }
        for k in 0..env("RS_N", 10.0) as usize { step(e, &mut tc); if k % 5 == 4 { println!("  [{rep}] 폭발 f{k:02} {:?}", count(e)); } }
        let r = crate::snapshot::decode(e, &save); println!("--- 재시작 {:?}", r.as_ref().map(|x| x.1.clone()).err()); if std::env::var("RS_POKE").is_ok() { for _ in 0..3 { step(e, &mut tc); let _ = count(e); } let hx = env("RS_HX", 110.0); e.spawn(hx - 0.5, 180.5, hmx, SpawnOpt { temp: Some(3000.0), ..Default::default() }); }
        for k in 0..env("RS_AFTER", 30.0) as usize { step(e, &mut tc); let c = count(e); if k < 3 || k % 5 == 4 || c.2 > 0 || c.4 > 0 { println!("  [{rep}] 재시작 뒤 f{k:02} {c:?}"); } }
    }
}
