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
@group(0) @binding(12) var tGS6: texture_2d<f32>;
@group(0) @binding(13) var<storage, read_write> lst: array<atomic<u32>>;   // [LST_WQ..+1]: 벽으로 빠져나간 열 누적 (0.01 J, 64비트)   // 벽·고정 입자와의 접촉 dp 합(xy), 회전 몫(z), 벽 접촉 입자 수(w): 벽 접촉끼리만 평균
// 벽 열 앞쪽 무게: 움직이는 방향 앞쪽(덩어리 중심에서 본 자리 p·진행 방향)일수록 WALL_LB칸마다 e배. gsum이 덩어리별로 Σm·w를 모으고 shape가 같은 식으로 나눈다
fn wallW(p: vec2<f32>, v: vec2<f32>) -> f32 { let sv = length(v); if (!WALL_FRONT || sv < 1e-5) { return 1.0; } return exp(clamp(dot(p, v / sv) / WALL_LB, -40.0, 40.0)); }
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
// 연성 금속 입자가 덩어리에서 빠져 소성 영역이 되는 벗어남 (항복 거리의 배수)
const DUCT_REL: f32 = 3.0;

fn edAdd(k: u32, J: f32) { if (EDIAG && J > 0.0) { atomicAdd(&lst[LST_ED + k], u32(min(J * 100.0 + 0.5, 4.0e9))); } }

@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let i = i32(gid.x); let o = i * 8;
  // B→A 전체 복사는 엔진이 바로 앞에서 버퍼 복사로 한다(입자마다 반복문으로 옮기는 것보다 훨씬 빠름). 여기서는 바뀌는 칸만 쓴다
  let P = cur[o]; let Q = cur[o + 1]; let R = cur[o + 2]; let S = cur[o + 7];
  let mat = ri(Q.x); if (mat == 0) { return; }
  if (u.relabOn == 1) { let rl = relab[i]; if (rl.x > 0.5 && abs(R.x - rl.x) < 0.5 || (rl.x > 0.5 && rl.w > 0.1 && rl.w < 0.4 && abs(R.x - rl.y) < 0.5)) { let again = abs(R.x - rl.x) >= 0.5;   // rl.w 0.25: 번호가 바뀐 뒤에도 이 프레임 동안 쉼 자세를 몸 전체와 같이 다시 잡는다 (굳는 판)
    nxt[o + 2] = vec4<f32>(rl.y, f32((ri(R.y) & select(-1, ~524288, rl.w > 0.5)) | select(ri(rl.z), 0, again)), R.zw);   // rl.z: 함께 켤 표시(예: 마개 닻 F_PIN), 보통 0. rl.w 1: 무거운 표시(F_HEAVY) 떼기 (판 휨 마개)
    // 판 입자의 쉼 자세(S.xy)는 lsm 격자 좌표라 그대로 둔다 (지우면 lsm이 엉뚱한 칸을 이웃으로 읽어 판이 터지고 열이 폭주했다)
    if ((ri(R.y) & F_LSM) == 0) { nxt[o + 7] = vec4<f32>(P.xy, 0.0, 0.0); } return; } }
  let fl = ri(R.y); if (R.x < 0.5 || (fl & F_BROKEN) != 0) { return; }
  if ((fl & F_LSM) != 0) { return; }   // 판 입자: 모양은 lsm.wgsl이 입자 단위 영역으로 맞춘다 (덩어리 합은 충돌·닻 계산에 그대로 쓴다)
  let m0 = MT(mat, 0); if (ri(m0.x) != 1) { return; }
  if ((fl & F_PIN) != 0 || MT(mat, 7).y > 0.5 || m0.z > 1e5) { return; }
  let g = gIdx(R.x); let gt = vec2<i32>(g % GSW, g / GSW);
  let s0 = textureLoad(tGS0, gt, 0); let s1 = textureLoad(tGS1, gt, 0); let s2 = textureLoad(tGS3, gt, 0); let s4 = textureLoad(tGS4, gt, 0);
  let s2b = textureLoad(tGS2, gt, 0); let mvy = s2b.x; let nC = max(s2b.w, 1.0); let s5r = textureLoad(tGS5, gt, 0);
  let pm = u.p1 % 4.0; let s6 = textureLoad(tGS6, gt, 0); let nW = max(s6.w, 1.0);
  let sd = u32(u.p1) / 4u; var s5 = s5r; if ((sd & 1u) != 0u) { s5 = vec4<f32>(0.0); } var s6b = s6; if ((sd & 2u) != 0u) { s6b = vec4<f32>(0.0); } var s2c = s2b.yz; if ((sd & 4u) != 0u) { s2c = vec2<f32>(0.0); }
  let M0 = max(s0.x, 1e-6); let V0 = vec2<f32>(s1.w, mvy) / M0;
  // 벽·고정 입자 통로: 접촉 입자마다 '몸 전체를 세우는 충격량'을 내고 그 평균을 받는다. 그런데 다가오는 쌍만 세니, 몸은 이미 서거나 물러나는데
  // 떨림으로 국소 속도가 다가오는 입자 하나가 몸 전체 충격량을 또 줘서 박힌 공이 세부 단계마다 뒤로 더 밀려 거꾸로 튀었다.
  // 몸이 그 접촉점에서 이미 물러나는 중(선속도 + 회전, 충격량의 회전 몫으로 접촉점을 얻음)이면 그만큼 줄인다
  let IW = s6b.xy / nW; let iwl = length(IW);
  if (iwl > 1e-9 && (sd & 16u) == 0u && s4.y > 1e-4) {
    let h = IW / iwl; let tq = s6b.z / nW; let w0 = s4.x / s4.y; let rh = tq / iwl;   // rh = (r × h)
    let vc = dot(V0, h) + w0 * rh; let Me = 1.0 / (1.0 / M0 + rh * rh / s4.y);
    // 접촉점이 이미 벽에서 떨어지는 중이면(vc > 0) 그 몫만큼 줄여 0까지: 다가오는 중에는 그대로 둔다 (굴러가는 공의 바닥 마찰·받침까지 깎지 않게)
    let Imax = Me * 1.3 * max(-vc, 0.0); if (iwl > Imax) { s6b = vec4<f32>(s6b.xyz * (Imax / iwl), s6b.w); }
  }
  // 실제 충격량(짓눌림·장부)은 맞닿은 쌍마다 더한다. 짓눌리는 건 완전 비탄성이라 덩어리를 세울 수는 있어도 거꾸로 밀어낼 수는 없다:
  // 평균 통로(덩어리끼리·벽)가 이미 세웠거나 되튀게 했으면 그 방향으로 더 얹지 않는다 (고정된 머리를 친 강철 공이 짓누른 쌍의 상한을 다 더해 받아 반대로 튀었다)
  // 접촉점(충격량의 회전 몫으로 얻음)이 그 방향으로 실제로 다가오는 속도까지만: 몸이 이미 물러나는 중이면 더 밀지 않는다
  let IE = s5.xy; let iel = length(IE);
  // 상대 속도를 아는 건 상대가 고정일 때뿐이라 벽·고정 입자와 맞닿은 덩어리에만 건다 (가만히 있다 맞은 덩어리는 다가오는 속도가 0이라 짓눌림 몫을 못 받았다)
  if (iel > 1e-9 && s6.w > 0.5 && (sd & 32u) == 0u && s4.y > 1e-4) {
    let h = IE / iel; let rh = s5.z / iel; let Vb = V0 + (s2c / nC + s6b.xy / nW) / M0; let wb = (s4.x + s4.z / nC + s6b.z / nW) / s4.y;
    let vc = dot(Vb, h) + wb * rh; let Me = 1.0 / (1.0 / M0 + rh * rh / s4.y);
    let Imax = Me * max(-vc, 0.0);
    if (iel > Imax) { s5 = vec4<f32>(s5.xyz * (Imax / iel), s5.w); }
  }
  let Dp = s2c / nC + s5.xy + s6b.xy / nW; let touch = s2b.w > 0.5 || s6.w > 0.5; let hit = touch || dot(s5.xy, s5.xy) > 0.0;
  let M = s0.x; if (M < m0.y * 1.5) { return; }
  let ub = s0.yz / M; let rb = s1.xy / M; let c = rb + ub;
  let a00 = s2.x; let a01 = s2.y; let a10 = s2.z; let a11 = s2.w;
  let th = atan2(a10 - a01, a00 + a11); let cs = cos(th); let sn = sin(th);
  let q = S.xy - rb; let Rq = vec2<f32>(cs * q.x - sn * q.y, sn * q.x + cs * q.y);
  var dev = (S.xy - P.xy) + ub + (Rq - q); let d = length(dev); let dev0 = dev;
  let m1 = MT(mat, 1); let m5 = MT(mat, 5);
  let brk = m0.w * 0.6; let yl = m1.x * 0.6;
  // 연성 금속(항복이 있는 재질): 한 단계에 자세에서 벗어난 양이 아니라 결합이 끊어져야 떨어져 나간다.
  // 휘고 늘어나는 판은 결합(phys.wgsl, 변형 한계 m0.w)이 찢어질 때까지 이어져 있고, 결합을 다 잃은 입자만 조각이 된다
  let duct = yl > 0.0 && MT(mat, 5).w >= 0.69 && pm < 0.5;   // 연성 금속만
  let noHeat = pm > 1.5;
  var lone = false;
  // 결합이 하나도 없는 연성 금속 = 다 끊어진 조각. 단, 아직 결합을 맺을 기회가 없던 새 입자(F_FRESH: 일시정지 중에 그림)와
  // 막 옮겨져 다시 붙을 입자(F_WELD)는 빼야 한다: 일시정지 중 그린 획이 핀 박기 등 도구 한 단계에 통째로 '깨짐'이 돼
  // 어둡게 남고(결합 없이 제자리), 그 강철은 탄이 겹쳐 지나가는 분출물로 취급됐다
  if (duct && (fl & (F_FRESH | F_WELD)) == 0) { let B0 = cur[o + 3]; let B1 = cur[o + 4]; lone = all(B0 < vec4<f32>(0.5)) && all(B1 < vec4<f32>(0.5)); }
  // 벽 열은 깨져 떨어지는 입자도 받는다: 앞쪽에 몰아준 열이 가장 세게 맞아 깨지는 맨 앞 입자 몫이라, 여기서 빠뜨리면 그만큼 사라졌다
  var Ew = 0.0; let cSw = CELL_M * 60.0 * max(u.sub, 1.0);
  // 벽·고정 입자에 부딪혀 덩어리가 잃은 운동 에너지 −(V0·Dw + Dw²/2M): 벽은 움직이지 않으니 잃은 몫이 다 열이다.
  // phys는 연성 금속과 비연성(벽) 쌍의 충돌 열을 세지 않아, 납탄이 끝 벽에 박히면 운동 에너지가 열 없이 사라졌다(실시간 열 비율이 낮던 주원인).
  // 몸 전체에 질량 비율로 나눈다 (WALL_KE=0이면 예전)
  if (duct && WALL_KE && !noHeat && s6.w > 0.5) { let Dw = s6b.xy / nW + select(vec2<f32>(0.0), s5.xy, WALL_S5); var dK = -(dot(V0, Dw) + dot(Dw, Dw) / (2.0 * M)); let dK0 = dK;
    // 지운 에너지는 부딪힌 두 쪽이 소성 변형 일로 나눠 가진다: 무른 쪽이 더 받는다. 벽(화면 끝·고정 입자)은 강철로 보고(항복 WALL_YREF, 기본 강철 0.27)
    // 내 몫 = Y벽/(Y나+Y벽): 납 0.86, 강철 0.5, 텅스텐 0.43. 벽 몫은 벽이 받는다(화면 끝은 세상 밖, 그린 벽은 아직 안 데움).
    // 예전(PR 104)엔 다 탄이 받아 텅스텐 막대가 1100 m/s로 화면 끝에 부딪히면 통째로 3600°C 녹았다 (WALL_FULL=1이면 예전)
    if (!WALL_FULL) { let yb = max(MT(mat, 1).x, 0.0); dK *= WALL_YREF / (yb + WALL_YREF); }
    // 앞쪽(진행 방향, 벽에 박히는 쪽)에 몰아준다: 막대 뒤쪽은 전도로만 데워진다 (WALL_FRONT_OFF=1이면 몸 전체에 질량 비율로)
    var wq = m0.y / M; if (WALL_FRONT && s4.w > 1e-6) { let pc = P.xy - (s1.xy + s0.yz) / M0; wq = m0.y * wallW(pc, P.zw) / s4.w; }
    if (dK > 0.0) { Ew = dK * 1e-3 * cSw * cSw * wq; }
    // 한 입자가 받는 벽 열은 끓는점까지만: 넘는 몫은 벽이 받는다(화면 끝은 세상 밖). 몰아준 열이 수만 도가 되어 9000°C 상한에서 말없이 버려지던 것을 드러내 정한다
    if (WALL_FRONT && Ew > 0.0) { var C = clamp(m0.y * 0.8, 0.5, 3.8); if (mat == M_STEEL || mat == M_METAL) { C = 3.9; } if (mat == M_COPPER) { C = 3.45; } if (mat == M_LEAD) { C = 1.45; } if (mat == M_ALUM) { C = 2.4; } { let hb = bioHC(mat, m0.y); if (hb > 0.0) { C = hb; } }
      let bp = MT(mat, 10).x; if (bp > 0.0) { Ew = min(Ew, max(bp - Q.y, 0.0) * C); } }
    // 장부: 벽 몫(탄과 나눈 나머지)과 끓는점 상한을 넘어 벽으로 간 몫을 '벽으로 빠져나간 열'로 센다 (0.01 J 단위 64비트, lst[NP+6..7])
    if (dK0 > 0.0) { let lost = max(dK0 * 1e-3 * cSw * cSw * wq - Ew, 0.0); let q = u32(min(lost * 100.0 + 0.5, 4.0e9)); if (q > 0u) { let old = atomicAdd(&lst[LST_WQ], q); if (old + q < old) { atomicAdd(&lst[LST_WQ + 1u], 1u); } } } }
  if ((!duct && d > brk) || (duct && (lone || d > brk * 4.0))) { nxt[o + 2] = vec4<f32>(R.x, f32(fl | F_BROKEN), R.zw);
    if (Ew > 0.0) { var C = clamp(m0.y * 0.8, 0.5, 3.8); if (mat == M_STEEL || mat == M_METAL) { C = 3.9; } if (mat == M_COPPER) { C = 3.45; } if (mat == M_LEAD) { C = 1.45; } if (mat == M_ALUM) { C = 2.4; } { let hb = bioHC(mat, m0.y); if (hb > 0.0) { C = hb; } } nxt[o + 1] = vec4<f32>(Q.x, Q.y + Ew / C, Q.z, Q.w); }
    return; }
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
  var w = 0.0; if (s4.y > 1e-4) { w = (s4.x + s4.z / nC + s5.z + s6b.z / nW) / s4.y; }
  if (touch && u.sleep > 0.0) {
    let rg = sqrt(max(s4.y, 0.0) / M); let sl = length(V) + abs(w) * rg;
    let k = (1.0 - smoothstep(u.sleep * 0.3, u.sleep, sl)) * 0.6; V *= 1.0 - k; w *= 1.0 - k;
  }
  // 소성 관절이 바꾼 몫: 덩어리 속도에 더하고, 입자 속도에도 같은 몫을 더해 섞음 비율(av)과 상관없이 다 걸리게
  let jv = jd[g]; V += jv.xy; w += jv.z;
  let dJ = jv.xy + jv.z * vec2<f32>(-Rq.y, Rq.x);
  let vr = V + w * vec2<f32>(-Rq.y, Rq.x);
  // 닿아 있을 때는 속도를 강체 속도로 바로 맞춘다: 충돌 충격량(dpSum)이 몸 전체에 한 단계 안에 걸리게 (빠른 탄이 벽을 지나가지 않게)
  // 휘는 판을 붙드는 닻(F_ANCF)은 늘 강체 속도 그대로: 판 계산이 이 속도로 움직이는 벽으로 본다
  let av = select(a, 1.0, (hit && length(Dp) / M > 0.05) || (fl & F_ANCF) != 0);
  // 접촉 충격량으로 덩어리 속도가 바뀐 몫(dV)은 입자 쪽에도 다 더한 뒤 섞는다: 그냥 섞으면 그 몫의 α만 들어가서 (무른 몸일수록) 충격량이 새어 운동량이 사라졌다
  let dVc = Dp / M;
  var nv = mix(P.zw + dVc + dJ, vr, av * plast); let vc = select(0.5, u.vcap, u.vcap > 0.0); let sp = length(nv); if (sp > vc) { nv *= vc / sp; }
  // 자세 보정을 속도로도 넘기는 건(velK) 닿아 있을 때만: 공중에서는 회전 추정 오차가 운동량을 갉아먹어 빠른 강체가 느려지거나 되돌아온다
  let vk = select(0.0, u.velK, touch && ((u32(u.p1) / 4u) & 8u) == 0u);
  // 자세 보정을 속도로 넘기는 몫은 항복으로 줄이기 전 벗어남(dev0)으로: 덩어리 전체 합이 0이라 운동량을 만들지 않는다.
  // 줄인 dev로 넘기면 맞닿아 항복한 앞면만 덜 당겨지고 나머지는 다 당겨져, 박힌 강철 공·탄이 몸 전체 속도를 얻어 뒤로 계속 밀려 나갔다
  let dvk = select(dev0, dev, ((u32(u.p1) / 4u) & 64u) != 0u);
  nxt[o] = vec4<f32>(P.xy + dev * a * plast, nv + dvk * a * vk * plast);
  if (EDIAG) { let cS = CELL_M * 60.0 * max(u.sub, 1.0); let v1 = nv + dvk * a * vk * plast; let dKb = 0.5 * m0.y * 1e-3 * cS * cS * (dot(v1, v1) - dot(P.zw, P.zw)); edAdd(select(select(47u, 46u, dKb < 0.0), select(47u, 46u, dKb < 0.0) - 0u, duct) + select(0u, 0u, duct), abs(dKb) * select(1.0, 0.0, duct)); }
  if (EDIAG) { let cS = CELL_M * 60.0 * max(u.sub, 1.0); let v1 = nv + dvk * a * vk * plast; let kk = 0.5 * m0.y * 1e-3 * cS * cS; let va = P.zw + dVc; let vb = va + dJ; let vcm = mix(vb, vr, av * plast); let w1 = P.zw + s6b.xy / nW / M; let w2 = w1 + s5.xy / M; let e1 = kk * (dot(w1, w1) - dot(P.zw, P.zw)); let e2 = kk * (dot(w2, w2) - dot(w1, w1)); let e0 = kk * (dot(va, va) - dot(w2, w2)); edAdd(select(0u, 1u, e0 > 0.0), 0.0 * abs(e0)); let e3 = kk * (dot(nv, nv) - dot(vb, vb)); let e4 = kk * (dot(v1, v1) - dot(nv, nv)); edAdd(select(8u, 9u, e1 > 0.0), abs(e1)); edAdd(select(10u, 11u, e2 > 0.0), abs(e2)); edAdd(select(12u, 13u, e3 > 0.0), abs(e3)); edAdd(select(14u, 15u, e4 > 0.0), abs(e4)); let dvm = length(P.zw + dJ - (vr - Dp / M)) * cS; let al = av * plast; edAdd(4u, 0.5 * m0.y * 1e-3 * al * (2.0 - al) * dvm * dvm); let dK = 0.5 * m0.y * 1e-3 * cS * cS * (dot(v1, v1) - dot(P.zw, P.zw)); edAdd(select(2u, 3u, dK > 0.0), abs(dK)); }
  // 강체 맞춤이 입자 속도를 덩어리 속도로 끌어당기며 지우는 운동 에너지 ½·m·α(2−α)·|v − V|² 는 충돌·변형의 소성 일이다 (덩어리 전체를 더하면 정확히 사라진 운동 에너지).
  // 연성 금속은 그만큼 데워진다: 세게 맞은 자리일수록 덩어리 속도와 많이 달라서 가장 뜨거워진다. 잔떨림(5 m/s 아래)은 세지 않는다
  if (duct) {
    let al = av * plast; let cS = CELL_M * 60.0 * max(u.sub, 1.0);
    // 충돌 충격량(dp)으로 덩어리 속도가 바뀐 몫은 빼고 잰다 (그건 충돌 열로 phys가 셈): 입자끼리 서로 다른 속도를 맞추며 지운 몫만
    let dvm = length(P.zw + dJ - (vr - Dp / M)) * cS;
    var E = 0.0;
    if (dvm > 5.0 && !noHeat && (fl & F_HARDC) != 0) { E = 0.5 * m0.y * 1e-3 * al * (2.0 - al) * dvm * dvm; }
    E += Ew;
    if (EDIAG) { edAdd(5u, E - Ew); edAdd(3u, E); }
    if (E > 0.0) {
      var C = clamp(m0.y * 0.8, 0.5, 3.8); if (mat == M_STEEL || mat == M_METAL) { C = 3.9; } if (mat == M_COPPER) { C = 3.45; } if (mat == M_LEAD) { C = 1.45; } if (mat == M_ALUM) { C = 2.4; } { let hb = bioHC(mat, m0.y); if (hb > 0.0) { C = hb; } }
      nxt[o + 1] = vec4<f32>(Q.x, Q.y + E / C, Q.z, Q.w);
    }
  }
}
