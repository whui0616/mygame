// 강체 형상 맞춤: 덩어리별 합(gsum)을 보고 각 고체 입자를 덩어리의 최적 자세로 당긴다.
struct SU { velK: f32, sleep: f32, relabOn: i32, count: u32, dt: f32, vcap: f32, p1: f32, sub: f32 };
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> cur: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> nxt: array<vec4<f32>>;
@group(0) @binding(3) var tGS0: texture_2d<f32>;
@group(0) @binding(4) var tGS1: texture_2d<f32>;
@group(0) @binding(5) var tGS2: texture_2d<f32>;
@group(0) @binding(6) var tGS3: texture_2d<f32>;
@group(0) @binding(7) var tGS4: texture_2d<f32>;
@group(0) @binding(8) var<storage, read> relab: array<vec4<f32>>;
@group(0) @binding(9) var<uniform> u: SU;
@group(0) @binding(10) var<storage, read> jd: array<vec4<f32>>;   // 소성 관절(joint.wgsl)이 이번 단계에 바꾼 덩어리 속도·각속도
@group(0) @binding(11) var tGS5: texture_2d<f32>;   // 실제 충격량 합(xy)과 그 회전 몫(z): 접촉 수로 나누지 않는다
@group(0) @binding(12) var tGS6: texture_2d<f32>;   // 벽·고정 입자와의 접촉 dp 합(xy), 회전 몫(z), 벽 접촉 입자 수(w): 벽 접촉끼리만 평균
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
// 연성 금속 입자가 덩어리에서 빠져 소성 영역이 되는 벗어남 (항복 거리의 배수)
const DUCT_REL: f32 = 3.0;

@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let i = i32(gid.x); let o = i * 8;
  // B→A 전체 복사는 엔진이 바로 앞에서 버퍼 복사로 한다(입자마다 반복문으로 옮기는 것보다 훨씬 빠름). 여기서는 바뀌는 칸만 쓴다
  let P = cur[o]; let Q = cur[o + 1]; let R = cur[o + 2]; let S = cur[o + 7];
  let mat = ri(Q.x); if (mat == 0) { return; }
  if (u.relabOn == 1) { let rl = relab[i]; if (rl.x > 0.5 && abs(R.x - rl.x) < 0.5) { nxt[o + 2] = vec4<f32>(rl.y, R.yzw);
    // 판 입자의 쉼 자세(S.xy)는 lsm 격자 좌표라 그대로 둔다 (지우면 lsm이 엉뚱한 칸을 이웃으로 읽어 판이 터지고 열이 폭주했다)
    if ((ri(R.y) & F_LSM) == 0) { nxt[o + 7] = vec4<f32>(P.xy, 0.0, 0.0); } return; } }
  let fl = ri(R.y); if (R.x < 0.5 || (fl & F_BROKEN) != 0) { return; }
  if ((fl & F_LSM) != 0) { return; }   // 판 입자: 모양은 lsm.wgsl이 입자 단위 영역으로 맞춘다 (덩어리 합은 충돌·닻 계산에 그대로 쓴다)
  let m0 = MT(mat, 0); if (ri(m0.x) != 1) { return; }
  if ((fl & F_PIN) != 0 || MT(mat, 7).y > 0.5 || m0.z > 1e5) { return; }
  let g = gIdx(R.x); let gt = vec2<i32>(g % GSW, g / GSW);
  let s0 = textureLoad(tGS0, gt, 0); let s1 = textureLoad(tGS1, gt, 0); let s2 = textureLoad(tGS3, gt, 0); let s4 = textureLoad(tGS4, gt, 0);
  let s2b = textureLoad(tGS2, gt, 0); let mvy = s2b.x; let nC = max(s2b.w, 1.0); let s5 = textureLoad(tGS5, gt, 0);
  let s6 = textureLoad(tGS6, gt, 0); let nW = max(s6.w, 1.0);
  let Dp = s2b.yz / nC + s5.xy + s6.xy / nW; let touch = s2b.w > 0.5 || s6.w > 0.5; let hit = touch || dot(s5.xy, s5.xy) > 0.0;
  let M = s0.x; if (M < m0.y * 1.5) { return; }
  let ub = s0.yz / M; let rb = s1.xy / M; let c = rb + ub;
  let a00 = s2.x; let a01 = s2.y; let a10 = s2.z; let a11 = s2.w;
  let th = atan2(a10 - a01, a00 + a11); let cs = cos(th); let sn = sin(th);
  let q = S.xy - rb; let Rq = vec2<f32>(cs * q.x - sn * q.y, sn * q.x + cs * q.y);
  var dev = (S.xy - P.xy) + ub + (Rq - q); let d = length(dev);
  let m1 = MT(mat, 1); let m5 = MT(mat, 5);
  let brk = m0.w * 0.6; let yl = m1.x * 0.6;
  // 연성 금속(항복이 있는 재질): 한 단계에 자세에서 벗어난 양이 아니라 결합이 끊어져야 떨어져 나간다.
  // 휘고 늘어나는 판은 결합(phys.wgsl, 변형 한계 m0.w)이 찢어질 때까지 이어져 있고, 결합을 다 잃은 입자만 조각이 된다
  let duct = yl > 0.0 && MT(mat, 5).w >= 0.69 && u.p1 < 0.5;   // 연성 금속만
  let noHeat = u.p1 > 1.5;
  var lone = false;
  // 결합이 하나도 없는 연성 금속 = 다 끊어진 조각. 단, 아직 결합을 맺을 기회가 없던 새 입자(F_FRESH: 일시정지 중에 그림)와
  // 막 옮겨져 다시 붙을 입자(F_WELD)는 빼야 한다: 일시정지 중 그린 획이 핀 박기 등 도구 한 단계에 통째로 '깨짐'이 돼
  // 어둡게 남고(결합 없이 제자리), 그 강철은 탄이 겹쳐 지나가는 분출물로 취급됐다
  if (duct && (fl & (F_FRESH | F_WELD)) == 0) { let B0 = cur[o + 3]; let B1 = cur[o + 4]; lone = all(B0 < vec4<f32>(0.5)) && all(B1 < vec4<f32>(0.5)); }
  if ((!duct && d > brk) || (duct && (lone || d > brk * 4.0))) { nxt[o + 2] = vec4<f32>(R.x, f32(fl | F_BROKEN), R.zw); return; }
  // 소성 흐름: 항복한 입자는 탄성 몫(yl)만큼만 덩어리 자세로 당기고, 속도도 그 비율로만 덩어리 속도에 맞춘다.
  // 그래야 밀린 자리가 덩어리 전체에 붙잡혀 되돌아오지 않고 움푹 꺼지고 휘어진다
  // 항복해 덩어리에서 빠지는 건 phys.wgsl(금속끼리 탄도 충돌, 항복 충격량 초과)이 정한다. 여기서 따로 풀어 주면
  // armor.wgsl이 탄 머리 입자에만 건 감속(강체 맞춤이 몸 전체로 나눔)까지 소성으로 잘못 보고 탄이 무른 표적에서 무너졌다
  let plast = 1.0;
  if (yl > 0.0 && d > yl) {
    let back = q + (P.xy - S.xy) - ub; let rc = rb + vec2<f32>(cs * back.x + sn * back.y, -sn * back.x + cs * back.y);
    let k = 1.0 - yl / d; nxt[o + 7] = vec4<f32>(S.xy + (rc - S.xy) * k, S.zw); dev *= yl / d;
  }
  let a = clamp(m5.w, 0.05, 1.0) * 0.9;
  var V = (vec2<f32>(s1.w, mvy) + Dp) / M;
  var w = 0.0; if (s4.y > 1e-4) { w = (s4.x + s4.z / nC + s5.z + s6.z / nW) / s4.y; }
  if (touch && u.sleep > 0.0) {
    let rg = sqrt(max(s4.y, 0.0) / M); let sl = length(V) + abs(w) * rg;
    let k = (1.0 - smoothstep(u.sleep * 0.3, u.sleep, sl)) * 0.6; V *= 1.0 - k; w *= 1.0 - k;
  }
  // 소성 관절이 바꾼 몫: 덩어리 속도에 더하고, 입자 속도에도 같은 몫을 더해 섞음 비율(av)과 상관없이 다 걸리게
  let jv = jd[g]; V += jv.xy; w += jv.z;
  let dJ = jv.xy + jv.z * vec2<f32>(-Rq.y, Rq.x);
  let vr = V + w * vec2<f32>(-Rq.y, Rq.x);
  // 닿아 있을 때는 속도를 강체 속도로 바로 맞춘다: 충돌 충격량(dpSum)이 몸 전체에 한 단계 안에 걸리게 (빠른 탄이 벽을 지나가지 않게)
  let av = select(a, 1.0, hit && length(Dp) / M > 0.05);
  // 접촉 충격량으로 덩어리 속도가 바뀐 몫(dV)은 입자 쪽에도 다 더한 뒤 섞는다: 그냥 섞으면 그 몫의 α만 들어가서 (무른 몸일수록) 충격량이 새어 운동량이 사라졌다
  let dVc = Dp / M;
  var nv = mix(P.zw + dVc + dJ, vr, av * plast); let vc = select(0.5, u.vcap, u.vcap > 0.0); let sp = length(nv); if (sp > vc) { nv *= vc / sp; }
  // 자세 보정을 속도로도 넘기는 건(velK) 닿아 있을 때만: 공중에서는 회전 추정 오차가 운동량을 갉아먹어 빠른 강체가 느려지거나 되돌아온다
  let vk = select(0.0, u.velK, touch);
  nxt[o] = vec4<f32>(P.xy + dev * a * plast, nv + dev * a * vk * plast);
  // 강체 맞춤이 입자 속도를 덩어리 속도로 끌어당기며 지우는 운동 에너지 ½·m·α(2−α)·|v − V|² 는 충돌·변형의 소성 일이다 (덩어리 전체를 더하면 정확히 사라진 운동 에너지).
  // 연성 금속은 그만큼 데워진다: 세게 맞은 자리일수록 덩어리 속도와 많이 달라서 가장 뜨거워진다. 잔떨림(5 m/s 아래)은 세지 않는다
  if (duct) {
    let al = av * plast; let cS = CELL_M * 60.0 * max(u.sub, 1.0);
    // 충돌 충격량(dp)으로 덩어리 속도가 바뀐 몫은 빼고 잰다 (그건 충돌 열로 phys가 셈): 입자끼리 서로 다른 속도를 맞추며 지운 몫만
    let dvm = length(P.zw + dJ - (vr - Dp / M)) * cS;
    if (dvm > 5.0 && !noHeat && (fl & F_HARDC) != 0) {
      var C = clamp(m0.y * 0.8, 0.5, 3.8); if (mat == M_STEEL || mat == M_METAL) { C = 3.9; } if (mat == M_COPPER) { C = 3.45; } if (mat == M_LEAD) { C = 1.45; } if (mat == M_ALUM) { C = 2.4; }
      let E = 0.5 * m0.y * 1e-3 * al * (2.0 - al) * dvm * dvm;
      nxt[o + 1] = vec4<f32>(Q.x, Q.y + E / C, Q.z, Q.w);
    }
  }
}
