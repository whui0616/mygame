// 강체 형상 맞춤: 덩어리별 합(gsum)을 보고 각 고체 입자를 덩어리의 최적 자세로 당긴다.
struct SU { velK: f32, sleep: f32, relabOn: i32, count: u32, dt: f32, vcap: f32, p1: f32, p2: f32 };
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
@group(0) @binding(10) var<storage, read> glst: array<u32>;   // 덩어리에 속한 입자 목록 (sleep.wgsl): 그 입자들만 본다
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }

@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= glst[0]) { return; }
  let i = i32(glst[8u + gid.x]); let o = i * 8;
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
  if (d > brk) { nxt[o + 2] = vec4<f32>(R.x, f32(fl | F_BROKEN), R.zw); return; }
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
  var nv = mix(P.zw, vr, av); let vc = select(0.5, u.vcap, u.vcap > 0.0); let sp = length(nv); if (sp > vc) { nv *= vc / sp; }
  // 자세 보정을 속도로도 넘기는 건(velK) 닿아 있을 때만: 공중에서는 회전 추정 오차가 운동량을 갉아먹어 빠른 강체가 느려지거나 되돌아온다
  let vk = select(0.0, u.velK, s2b.w > 0.5);
  nxt[o] = vec4<f32>(P.xy + dev * a, nv + dev * a * vk);
}
