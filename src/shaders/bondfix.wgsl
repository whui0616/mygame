// 연성 금속 결합 길이 맞추기 (위치 기반, 야코비 반복). 형상 맞춤 다음, 세부 단계 끝에 A 버퍼를 고친다.
// 실제 강철은 음속이 약 5 km/s라 맞은 자리의 힘이 판 전체로 거의 바로 퍼진다. 결합 스프링·상대 속도 감쇠(phys.wgsl)만으로는 그만큼 단단하지 못해
// 조각 덩어리로 나눈 판이 사슬처럼 늘어졌다. 여기서는 결합 길이를 지금 쉼 길이(소성으로 바뀐 길이, phys.wgsl이 L에 적음)로 바로 당긴다.
// 고정 입자와 무한 질량 재질은 움직이지 않는다(질량 무한). 결합의 소성 흐름(DUCT_EPS 넘는 늘어남은 쉼 길이가 바뀜)은 phys가 그대로 맡는다.
const DUCT_YGPA: f32 = 1.0;   // phys.wgsl와 같은 값
const DUCT_HEAT: f32 = 256.0;
// 반복마다 결합 하나가 맞추는 몫의 분모: 이웃 수(최대 8)로 고정한다. 입자마다 실제 결합 수로 나누면 두 끝이 같은 결합을 다르게 봐서 쉼 길이가 어긋난다
const BF_NB: f32 = 8.0;
const BF_CMIN: f32 = 0.92;
struct BU { count: u32, iter: u32, omega: f32, velk: f32, dt: f32, sub: f32, off: f32, ycap: f32, heat: f32, p1: f32, p2: f32, p3: f32 };
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> cur: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> dx: array<vec4<f32>>;
@group(0) @binding(3) var<uniform> u: BU;
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
fn ductM(m: i32) -> bool { return MT(m, 1).x > 0.0 && MT(m, 5).w >= 0.69; }
// 움직일 수 있는 연성 금속 입자의 1/질량 (고정·부서짐·연성 아님이면 0)
fn invM(i: i32) -> f32 {
  let Q = cur[i * 8 + 1]; let m = ri(Q.x); if (m == 0) { return -1.0; }
  let m0 = MT(m, 0); if (ri(m0.x) != 1 || !ductM(m)) { return -1.0; }
  let fl = ri(cur[i * 8 + 2].y); if ((fl & F_BROKEN) != 0) { return -1.0; }
  if ((fl & F_PIN) != 0 || m0.z > 1e5 || MT(m, 7).y > 0.5) { return 0.0; }
  return 1.0 / max(m0.y, 0.05);
}

@compute @workgroup_size(128)
fn corr(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let i = i32(gid.x); let o = i * 8;
  dx[i] = vec4<f32>(0.0);
  let wi = invM(i); if (wi <= 0.0) { return; }
  // 조각 덩어리 사이 이음매 결합만 맞춘다: 한 덩어리 안은 형상 맞춤이 단단히 잡고, 덩어리에서 풀린 입자(구멍 둘레 소성 영역, 조각)는
  // 결합 스프링으로만 이어 둔다 (풀린 입자까지 위치를 당기면 탄 길목으로 되밀려 들어가 겹침이 밀어내며 운동 에너지가 생겼다)
  let gi = cur[o + 2].x;
  let B0 = cur[o + 3]; let B1 = cur[o + 4]; var L0 = cur[o + 5]; var L1 = cur[o + 6];
  let xi = cur[o].xy; let vi = cur[o].zw;
  let mi = ri(cur[o + 1].x); let yi = MT(mi, 1).x;
  // 결합 하나가 한 반복에 낼 수 있는 충격량 한계 (질량·칸/세부단계): 항복 응력 × 결합 단면(입자 단면 1칸²의 약 절반: 결합 8개가 단면을 나눠 맡음) × 세부 단계 시간.
  // 이보다 세게 당겨지면 결합은 더 버티지 않고 그만큼 쉼 길이가 바뀐다(소성 흐름). 그래서 이음매가 힘 없이 꺾이는 사슬(예전: 2% 늘면 무조건 길이가 바뀜)이 아니라
  // 항복 모멘트까지는 단단히 버티다 넘으면 휜 채로 남는 판이 된다
  let tS = u.dt / (60.0 * u.sub);
  let jUnit = CELL_M * CELL_M * tS / 1e-3 / (CELL_M * 60.0 * u.sub) * 0.5 * u.ycap / f32(max(u.iter, 1u));
  var s = vec2<f32>(0.0); var sv = vec2<f32>(0.0); var n = 0.0; var hA = 0.0; var hB = 0.0; var Lch = false;
  for (var k = 0; k < 8; k++) {
    let jf = select(B1[k % 4], B0[k % 4], k < 4); if (jf < 0.5) { continue; }
    let rest = select(L1[k % 4], L0[k % 4], k < 4);
    let j = ri(jf) - 1;
    let wj = invM(j); if (wj < 0.0) { continue; }
    // 맞출 결합: 서로 다른 조각 덩어리 사이 이음매, 또는 덩어리 없이 결합으로만 이어진 연성 금속끼리 (같은 덩어리 안은 형상 맞춤이 맡음)
    let gj = cur[j * 8 + 2].x;
    let seam = (gi > 0.5 && gj > 0.5 && abs(gj - gi) > 0.5) || (gi < 0.5 && gj < 0.5);
    if (!seam) { continue; }
    // 한쪽만 남은 결합(상대가 이미 끊음)은 당기지 않는다
    let ko = (k + 4) % 8;
    let back = select(cur[j * 8 + 4][ko % 4], cur[j * 8 + 3][ko % 4], ko < 4);
    if (abs(back - f32(i + 1)) > 0.5) { continue; }
    let d = cur[j * 8].xy - xi; let r = length(d); if (r < 1e-4) { continue; }
    let wS = wi + wj; if (wS <= 0.0) { continue; }
    var C = r - rest;
    let nn = d / r; let f = wi / wS;
    let sY = DUCT_YGPA * 1e9 * min(yi, MT(ri(cur[j * 8 + 1].x), 1).x) / 0.27;
    let Jy = sY * jUnit;                 // 이 결합의 한 반복 충격량 한계
    // 한 반복에 결합 하나가 실제로 맞추는 몫은 ω/8이다 (아래 dx): 그 몫이 항복 충격량을 넘는 만큼만 흐른다.
    // (예전엔 맞추기 전 어긋남을 한계와 견줘서, 실제로 낸 힘은 한계의 1/8쯤인데 흘러 판이 너무 물렀다)
    let kb = u.omega / BF_NB;
    let Cy = Jy * wS * u.dt / kb;        // 그 충격량으로 맞출 수 있는 길이 (맞추기 전 어긋남 기준)
    if (abs(C) > Cy && u.off < 0.5) {
      // 넘친 만큼은 쉼 길이가 따라간다 (양쪽이 같은 값을 계산해 각자 제 쪽 쉼 길이에 적는다)
      let dl = sign(C) * (abs(C) - Cy);
      // 쇠는 부피가 거의 안 줄어든다: 결합이 눌려 줄어드는 흐름은 원래 길이(곧은 1칸, 대각선 1.41칸)의 BF_CMIN배까지만.
      // 더 줄이면 입자끼리 겹쳐 phys의 접촉 반발이 밀어내고 여기서 다시 당기며 운동 에너지를 만들었다
      let orig = select(1.0, 1.4142, rest > 1.2);
      let nr = max(rest + dl, orig * BF_CMIN);
      if (k < 4) { L0[k % 4] = nr; } else { L1[k % 4] = nr; }
      Lch = true;
      C = sign(C) * Cy;
    }
    s += f * C * nn;
    // 결합 방향 상대 속도도 지운다 (비탄성), 역시 항복 충격량까지만
    let dv0 = dot(cur[j * 8].zw - vi, nn);
    let dvY = Jy * wS / kb; let dvn = clamp(dv0, -dvY, dvY);
    sv += f * dvn * nn;
    // 열: 이 결합이 실제로 지운 상대 운동 에너지 ½·μ·(v² − (v−Δ)²) (μ = 두 입자 환산 질량)를 두 입자가 반씩 받는다.
    // 항복해 쉼 길이만 바뀐 몫(위치 맞춤)은 운동 에너지를 건드리지 않으니 열을 따로 주지 않는다 (예전엔 항복 힘 × 흐른 길이를 줘서 잃은 운동 에너지보다 열이 컸다)
    // (실제 지운 몫 Δ = dvn·ω/8)
    hA += (1e-3 / wS) * dv0 * dvn; hB += (1e-3 / wS) * dvn * dvn;
    n += 1.0;
  }
  if (Lch) { cur[o + 5] = L0; cur[o + 6] = L1; }
  if (n > 0.0 && hA > 0.0) {
    let kk = u.omega / BF_NB; let vms = CELL_M * 60.0 * u.sub;
    let E = max(0.25 * (2.0 * hA * kk - hB * kk * kk), 0.0) * vms * vms;   // J (입자 몫 절반)
    var Ci = clamp(MT(mi, 0).y * 0.8, 0.5, 3.8); if (mi == M_STEEL || mi == M_METAL) { Ci = 3.9; } if (mi == M_COPPER) { Ci = 3.45; } if (mi == M_LEAD) { Ci = 1.45; } if (mi == M_ALUM) { Ci = 2.4; } { let hb = bioHC(mi, MT(mi, 0).y); if (hb > 0.0) { Ci = hb; } }   // shape.wgsl과 같은 입자 열용량 (J/K)
    let Q = cur[o + 1]; cur[o + 1] = vec4<f32>(Q.x, Q.y + E / Ci * u.heat, Q.z, Q.w);
  }
  if (n > 0.0) { dx[i] = vec4<f32>(s * (u.omega / BF_NB * u.p1), sv * (u.omega / BF_NB)); }
}

@compute @workgroup_size(128)
fn apply(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let i = i32(gid.x); let o = i * 8;
  let c = dx[i]; if (all(c == vec4<f32>(0.0))) { return; }
  let P = cur[o];
  cur[o] = vec4<f32>(P.xy + c.xy, P.zw + c.zw + c.xy * u.velk);
}
