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
  if (u.relabOn == 1) { let rl = relab[i]; if (rl.x > 0.5 && abs(R.x - rl.x) < 0.5) { nxt[o + 2] = vec4<f32>(rl.y, R.yzw); nxt[o + 7] = vec4<f32>(P.xy, 0.0, 0.0); return; } }
  let fl = ri(R.y); if (R.x < 0.5 || (fl & F_BROKEN) != 0) { return; }
  let m0 = MT(mat, 0); if (ri(m0.x) != 1) { return; }
  if ((fl & F_PIN) != 0 || MT(mat, 7).y > 0.5 || m0.z > 1e5) { return; }
  let g = gIdx(R.x); let gt = vec2<i32>(g % GSW, g / GSW);
  let s0 = textureLoad(tGS0, gt, 0); let s1 = textureLoad(tGS1, gt, 0); let s2 = textureLoad(tGS3, gt, 0); let s4 = textureLoad(tGS4, gt, 0);
  let s2b = textureLoad(tGS2, gt, 0); let mvy = s2b.x; let nC = max(s2b.w, 1.0);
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
  let duct = yl > 0.0 && u.p1 < 0.5;
  var lone = false;
  if (duct) { let B0 = cur[o + 3]; let B1 = cur[o + 4]; lone = all(B0 < vec4<f32>(0.5)) && all(B1 < vec4<f32>(0.5)); }
  if ((!duct && d > brk) || (duct && (lone || d > brk * 4.0))) { nxt[o + 2] = vec4<f32>(R.x, f32(fl | F_BROKEN), R.zw); return; }
  // 소성 흐름: 항복한 입자는 탄성 몫(yl)만큼만 덩어리 자세로 당기고, 속도도 그 비율로만 덩어리 속도에 맞춘다.
  // 그래야 밀린 자리가 덩어리 전체에 붙잡혀 되돌아오지 않고 움푹 꺼지고 휘어진다
  var plast = 1.0;
  if (duct && d > yl) { plast = yl / d; }
  if (yl > 0.0 && d > yl) {
    let back = q + (P.xy - S.xy) - ub; let rc = rb + vec2<f32>(cs * back.x + sn * back.y, -sn * back.x + cs * back.y);
    let k = 1.0 - yl / d; nxt[o + 7] = vec4<f32>(S.xy + (rc - S.xy) * k, S.zw); dev *= yl / d;
  }
  let a = clamp(m5.w, 0.05, 1.0) * 0.9;
  var V = (vec2<f32>(s1.w, mvy) + s2b.yz / nC) / M;
  var w = 0.0; if (s4.y > 1e-4) { w = (s4.x + s4.z / nC) / s4.y; }
  if (s2b.w > 0.5 && u.sleep > 0.0) {
    let rg = sqrt(max(s4.y, 0.0) / M); let sl = length(V) + abs(w) * rg;
    let k = (1.0 - smoothstep(u.sleep * 0.3, u.sleep, sl)) * 0.6; V *= 1.0 - k; w *= 1.0 - k;
  }
  let vr = V + w * vec2<f32>(-Rq.y, Rq.x);
  // 닿아 있을 때는 속도를 강체 속도로 바로 맞춘다: 충돌 충격량(dpSum)이 몸 전체에 한 단계 안에 걸리게 (빠른 탄이 벽을 지나가지 않게)
  let av = select(a, 1.0, s2b.w > 0.5 && length(s2b.yz) / (nC * M) > 0.05);
  // 이번 단계에 맞은 입자는 아직 자세에서 덜 벗어났어도, 덩어리 속도와 다른 몫이 한 단계에 항복 거리를 넘으면 항복한 것으로 본다
  // (속도를 먼저 덩어리 속도로 되돌리면 영영 항복하지 못하고 판 전체가 강체처럼 탄을 받아낸다)
  if (duct) {
    let sdt = select(1.0, u.dt, u.dt > 0.0 && u.dt < 1.0); let rel = length(P.zw - vr) * sdt;
    // 소성 영역: 맞아서 덩어리 자세·속도에서 크게 벗어난 입자는 강체 맞춤에서 빠진다(덩어리 번호 0, 결합은 그대로, 부서진 것 아님).
    // 그 뒤로는 결합(늘어나면 항복해 길이가 바뀌고, 한계를 넘으면 찢어짐)만으로 이웃과 이어져 판이 휘고 늘어난다. 속도는 제 것 그대로(운동량 보존)
    if (d + rel > yl * DUCT_REL) { nxt[o + 2] = vec4<f32>(0.0, R.yzw); return; }
    if (d + rel > yl) { plast = min(plast, yl / (d + rel)); }
  }
  var nv = mix(P.zw, vr, av * plast); let vc = select(0.5, u.vcap, u.vcap > 0.0); let sp = length(nv); if (sp > vc) { nv *= vc / sp; }
  // 자세 보정을 속도로도 넘기는 건(velK) 닿아 있을 때만: 공중에서는 회전 추정 오차가 운동량을 갉아먹어 빠른 강체가 느려지거나 되돌아온다
  let vk = select(0.0, u.velK, s2b.w > 0.5);
  nxt[o] = vec4<f32>(P.xy + dev * a * plast, nv + dev * a * vk * plast);
  // 강체 맞춤이 입자 속도를 덩어리 속도로 끌어당기며 지우는 운동 에너지 ½·m·α(2−α)·|v − V|² 는 충돌·변형의 소성 일이다 (덩어리 전체를 더하면 정확히 사라진 운동 에너지).
  // 연성 금속은 그만큼 데워진다: 세게 맞은 자리일수록 덩어리 속도와 많이 달라서 가장 뜨거워진다. 잔떨림(5 m/s 아래)은 세지 않는다
  if (duct) {
    let al = av * plast; let cS = CELL_M * 60.0 * max(u.sub, 1.0);
    let dvm = length(P.zw - vr) * cS;
    if (dvm > 5.0) {
      var C = clamp(m0.y * 0.8, 0.5, 3.8); if (mat == M_STEEL || mat == M_METAL) { C = 3.9; } if (mat == M_COPPER) { C = 3.45; } if (mat == M_LEAD) { C = 1.45; } if (mat == M_ALUM) { C = 2.4; }
      let E = 0.5 * m0.y * 1e-3 * al * (2.0 - al) * dvm * dvm;
      nxt[o + 1] = vec4<f32>(Q.x, Q.y + E / C, Q.z, Q.w);
    }
  }
}
