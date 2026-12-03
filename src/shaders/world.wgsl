// 중력장과 환경 (world.rs). 물리 코어(phys.wgsl)는 건드리지 않고, shape 다음에 A 버퍼의 자기 입자만 고친다.
// mass: 입자 질량을 거친 칸(CELL)에 모은다 → field: 칸마다 뉴턴 중력(1/r², 부드럽게)을 모든 칸에서 더한다
// → step(세부단계마다): 중력 방향·중심 중력, 뉴턴 중력장, 블랙홀·화이트홀, 포털, 주변 열, 식물 자라기.
struct WU {
  count: u32, step: i32, freeze: i32, flags: i32,
  g0: f32, gx: f32, radial: f32, newtonK: f32,
  ambT: f32, ambK: f32, seed: f32, nholes: i32,
  nport: i32, fw: i32, fh: i32, cell: f32,
  plantHp: f32, growK: f32, dt: f32, p1: f32,   // dt: 세부단계 시간 간격(슬로모션·자동 분할), 보통 1
  holes: array<vec4<f32>, 8>,
  port: array<vec4<f32>, 4>,
  portR: vec4<f32>,
};
const WF_NEWTON: i32 = 1; const WF_PLANT: i32 = 2; const WF_AMB: i32 = 4; const WF_WHITE: i32 = 8;
const MSCALE: f32 = 1024.0;

@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> st: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> grid: array<u32>;
@group(0) @binding(3) var<storage, read_write> fld: array<vec2<f32>>;
@group(0) @binding(4) var<uniform> u: WU;
@group(0) @binding(5) var<storage, read_write> mg: array<atomic<u32>>;
@group(0) @binding(6) var<storage, read_write> eaten: array<atomic<u32>>;

fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
fn rnd(i: u32, salt: u32) -> f32 { return f32(pcg(pcg(i * 7u + salt) ^ (u32(u.step) * 2654435761u) ^ u32(u.seed * 1000.0))) / 4294967296.0; }

// 질량 모으기 (프레임마다 한 번)
@compute @workgroup_size(128)
fn wmass(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let o = gid.x * 8u;
  let m = ri(st[o + 1u].x); if (m == 0) { return; }
  let p = st[o].xy;
  let c = clamp(vec2<i32>(floor(p / u.cell)), vec2<i32>(0), vec2<i32>(u.fw - 1, u.fh - 1));
  atomicAdd(&mg[c.y * u.fw + c.x], u32(max(MT(m, 0).y, 0.0) * MSCALE));
}

// 칸마다 중력 가속도 (질량 단위 그대로, 세기는 step에서 곱한다)
@compute @workgroup_size(64)
fn wfield(@builtin(global_invocation_id) gid: vec3<u32>) {
  let n = u.fw * u.fh;
  let c = i32(gid.x); if (c >= n) { return; }
  let pc = (vec2<f32>(f32(c % u.fw), f32(c / u.fw)) + 0.5) * u.cell;
  let eps = u.cell * u.cell * 0.5;
  var a = vec2<f32>(0.0);
  for (var j = 0; j < n; j++) {
    let mj = f32(atomicLoad(&mg[j])) / MSCALE;
    if (mj <= 0.0) { continue; }
    let d = (vec2<f32>(f32(j % u.fw), f32(j / u.fw)) + 0.5) * u.cell - pc;
    let r2 = dot(d, d) + eps;
    a += mj * d / (r2 * sqrt(r2));
  }
  fld[c] = a;
}

fn fieldAt(p: vec2<f32>) -> vec2<f32> {
  let q = p / u.cell - 0.5;
  let b = vec2<i32>(floor(q)); let f = q - floor(q);
  let lo = vec2<i32>(0); let hi = vec2<i32>(u.fw - 1, u.fh - 1);
  let c00 = clamp(b, lo, hi); let c11 = clamp(b + vec2<i32>(1, 1), lo, hi);
  let a = fld[c00.y * u.fw + c00.x]; let bb = fld[c00.y * u.fw + c11.x];
  let c = fld[c11.y * u.fw + c00.x]; let d = fld[c11.y * u.fw + c11.x];
  return mix(mix(a, bb, f.x), mix(c, d, f.x), f.y);
}

// 기체가 중력 방향으로 받는 몫 (phys.wgsl의 gasLift와 같은 식: 분자량·온도로 정한 밀도를 공기와 비교)
fn gasMw(m: i32) -> f32 {
  if (m == M_STEAM) { return 18.0; } if (m == M_SMOKE) { return 30.0; } if (m == M_FGAS) { return 16.0; } if (m == M_VAPOR) { return 60.0; }
  if (m == M_EL_H) { return 2.0; } if (m == M_EL_HE) { return 4.0; } if (m == M_EL_N) { return 28.0; } if (m == M_EL_O) { return 32.0; }
  if (m == M_EL_F) { return 38.0; } if (m == M_EL_NE) { return 20.2; } if (m == M_EL_CL) { return 70.9; } if (m == M_EL_AR) { return 39.9; }
  if (m == M_EL_KR) { return 83.8; } if (m == M_EL_XE) { return 131.3; } if (m == M_EL_RN) { return 222.0; }
  return 29.0;
}
fn gasW(m: i32, T: f32) -> f32 { let r = (gasMw(m) / 29.0) * (AMB + 273.15) / max(T + 273.15, 20.0); return (r - 1.0) / (r + 0.5); }

// 둘레 칸에 그 재질이 있는지 (1칸 격자, 칸마다 입자 GCAP개까지)
fn near(p: vec2<f32>, want: i32, self_i: u32) -> bool {
  let c = vec2<i32>(floor(p));
  for (var dy = -1; dy <= 1; dy++) {
    for (var dx = -1; dx <= 1; dx++) {
      let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
      let cell = (cc.y * W + cc.x) * GSTR;
      let cnt = min(grid[cell], GCAP);
      for (var L = 0u; L < cnt; L++) {
        let gf = grid[cell + 1 + i32(L)]; if (gf == 0u || gf - 1u == self_i) { continue; }
        let j = gf - 1u;
        if (ri(st[j * 8u + 1u].x) == want && distance(st[j * 8u].xy, p) < 1.6) { return true; }
      }
    }
  }
  return false;
}

fn kill(o: u32) {
  let p = st[o].xy; let z = vec4<f32>(0.0);
  st[o] = vec4<f32>(p, 0.0, 0.0);
  for (var k = 1u; k < 8u; k++) { st[o + k] = z; }
}

@compute @workgroup_size(128)
fn wstep(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count || u.freeze != 0) { return; }
  let i = gid.x; let o = i * 8u;
  var Q = st[o + 1u];
  let mat = ri(Q.x); if (mat == 0) { return; }
  var P = st[o]; var R = st[o + 2u];
  let fl = ri(R.y);
  let m0 = MT(mat, 0); let m4 = MT(mat, 4); let m5 = MT(mat, 5); let m7 = MT(mat, 7);
  let kind = ri(m0.x);
  let fixedP = (fl & F_PIN) != 0 || m7.y > 0.5 || m0.z > 1e5;
  let inBody = kind == 1 && (fl & F_BROKEN) == 0 && R.x > 0.5;
  var changedP = false; var changedQ = false;

  if (!fixedP) {
    let w = select(m4.y, gasW(mat, Q.y), kind == 4);
    var acc = vec2<f32>(u.g0 * u.gx * w, 0.0);
    if (u.radial != 0.0) {
      let d = vec2<f32>(f32(W), f32(H)) * 0.5 - P.xy; let r = length(d);
      if (r > 0.5) { acc += d / r * u.g0 * u.radial * w; }
    }
    if ((u.flags & WF_NEWTON) != 0) { acc += fieldAt(P.xy) * u.newtonK; }
    // 블랙홀(+)과 화이트홀(-): holes[k] = (x, y, 끌림 세기, 사건 지평선 반지름)
    var white = -1;
    for (var k = 0; k < 8; k++) { if (k >= u.nholes) { break; } if (u.holes[k].z < 0.0) { white = k; break; } }
    for (var k = 0; k < 8; k++) {
      if (k >= u.nholes) { break; }
      let h = u.holes[k];
      let d = h.xy - P.xy; let r2 = dot(d, d) + 4.0; let r = sqrt(r2);
      acc += h.z * d / (r2 * r);
      if (h.z > 0.0 && r < h.w && !inBody) {
        atomicAdd(&eaten[k], 1u);
        if (white >= 0) {
          // 화이트홀이 있으면 삼킨 물질이 그쪽으로 튀어나온다
          let wh = u.holes[white];
          let a = rnd(i, 11u) * 6.2831853;
          let dir = vec2<f32>(cos(a), sin(a));
          P = vec4<f32>(wh.xy + dir * (wh.w + 1.5), dir * 0.12);
          changedP = true;
        } else { kill(o); return; }
      }
    }
    if (dot(acc, acc) > 0.0) { P = vec4<f32>(P.xy, P.zw + acc * u.dt); changedP = true; }
    // 포털: 입구 원 안에 들어온 입자를 출구로 (속도 유지). 강체 덩어리는 찢어지므로 건너뛴다
    if (!inBody) {
      for (var k = 0; k < 4; k++) {
        if (k >= u.nport) { break; }
        let pt = u.port[k]; let pr = u.portR[k];
        let d = P.xy - pt.xy;
        if (dot(d, d) < pr * pr) {
          var np = pt.zw + d;
          np = clamp(np, vec2<f32>(0.6), vec2<f32>(f32(W), f32(H)) - 0.6);
          P = vec4<f32>(np, P.zw);
          changedP = true; break;
        }
      }
    }
  }

  // 주변 열: 주변 온도로 천천히 맞춘다 (온도가 고정된 재질은 빼고). 열전도가 클수록 빨리.
  if ((u.flags & WF_AMB) != 0 && m5.y <= -9000.0) {
    let rate = u.ambK * (0.3 + min(MT(mat, 1).y * 4.0, 2.0)) * select(1.0, 0.3, kind == 4);
    Q.y += (u.ambT - Q.y) * min(rate * u.dt, 0.5);
    changedQ = true;
  }

  // 식물: 물에 닿은 씨앗이 싹트고, 식물 곁의 물은 식물이 된다 (물을 빨아들여 자란다)
  if ((u.flags & WF_PLANT) != 0 && Q.y > 0.0 && Q.y < 60.0) {
    var grow = false;
    if (mat == M_SEED && near(P.xy, M_WATER, i) && rnd(i, 3u) < u.growK * 4.0 * u.dt) { grow = true; }
    if (mat == M_WATER && near(P.xy, M_PLANT, i) && rnd(i, 5u) < u.growK * u.dt) { grow = true; }
    if (grow) {
      Q = vec4<f32>(f32(M_PLANT), Q.y, u.plantHp, 0.0);
      R = vec4<f32>(0.0, f32(F_PIN), 0.0, R.w);
      P = vec4<f32>(P.xy, 0.0, 0.0);
      st[o + 3u] = vec4<f32>(0.0); st[o + 4u] = vec4<f32>(0.0); st[o + 5u] = vec4<f32>(0.0); st[o + 6u] = vec4<f32>(0.0);
      st[o + 7u] = vec4<f32>(P.xy, 0.0, 0.0);
      st[o + 2u] = R;
      changedP = true; changedQ = true;
    }
  }
  if (changedP) { st[o] = P; }
  if (changedQ) { st[o + 1u] = Q; }
}
