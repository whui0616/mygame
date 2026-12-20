// 불·빛 계산: 물리 한 단계가 끝난 뒤(A 버퍼) 입자마다 한 번.
// - 산소 마당: 타는 입자와 불꽃이 산소를 먹고, 산소가 모자라면 불이 약해지고 꺼져 연기가 된다.
// - 불꽃: 나이에 따라 식는 온도(색은 그리기의 플랑크 법칙이 정한다), 소용돌이로 일렁임, 열에 따른 부력, 불씨.
// - 불씨: 복사(T⁴)로 식고, 뜨거울 때는 떠오른다.
// - 플라스마: 기체가 5000°C를 넘으면 이온화된다. 빠르게 식어 불꽃으로 돌아간다.
// - 번개: 경로 선분 가까이 있는 입자를 달구고 전기를 흘린다.
// - 빛 입자: 직진, 금속에서 반사, 투명한 물질에서 굴절(파장별 굴절률, 프레넬 반사), 나머지에서 흡수되어 열이 된다.
struct FxU {
  sub: f32, step: i32, seed: f32, flags: i32,
  nbolt: i32, amb: f32, count: u32, c: f32,
  aw: i32, ah: i32, dt: f32, p1: f32,
  vcap: f32, pad0: f32, pad1: f32, pad2: f32,
};
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> st: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> grid: array<u32>;
@group(0) @binding(3) var<storage, read> o2: array<f32>;
@group(0) @binding(4) var<storage, read_write> cons: array<atomic<u32>>;
@group(0) @binding(5) var<storage, read_write> occ: array<atomic<u32>>;
@group(0) @binding(6) var<storage, read_write> energy: array<atomic<u32>>;
@group(0) @binding(7) var<storage, read> bolts: array<vec4<f32>>;
@group(0) @binding(8) var<uniform> u: FxU;

fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
fn rnd(i: i32, salt: u32) -> f32 { return f32(pcg(pcg(u32(i) * 7u + salt) ^ (u32(u.step) * 2654435761u) ^ u32(u.seed * 1000.0))) / 4294967296.0; }
fn h2(p: vec2<f32>) -> f32 { return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453); }
fn vnoise(p: vec2<f32>) -> f32 {
  let i = floor(p); let f = fract(p); let w = f * f * (3.0 - 2.0 * f);
  return mix(mix(h2(i), h2(i + vec2<f32>(1.0, 0.0)), w.x), mix(h2(i + vec2<f32>(0.0, 1.0)), h2(i + vec2<f32>(1.0, 1.0)), w.x), w.y);
}
// 위로 흘러가는 잡음의 회전(curl): 발산이 없는 소용돌이 흐름이라 불꽃이 자연스럽게 일렁인다
fn curl(p: vec2<f32>) -> vec2<f32> {
  let t = f32(u.step) / u.sub;
  let q = p * 0.11 + vec2<f32>(0.0, t * 0.09);
  let e = 0.05;
  let n = vnoise(q) + 0.5 * vnoise(q * 2.3 + 7.0);
  let nx = vnoise(q + vec2<f32>(e, 0.0)) + 0.5 * vnoise((q + vec2<f32>(e, 0.0)) * 2.3 + 7.0);
  let ny = vnoise(q + vec2<f32>(0.0, e)) + 0.5 * vnoise((q + vec2<f32>(0.0, e)) * 2.3 + 7.0);
  return vec2<f32>(ny - n, -(nx - n)) / e;
}
fn acell(p: vec2<f32>) -> i32 {
  let c = clamp(vec2<i32>(floor(p / 4.0)), vec2<i32>(0), vec2<i32>(u.aw - 1, u.ah - 1));
  return c.y * u.aw + c.x;
}

// ---- 빛 입자가 만나는 물질
// 굴절률: 코시 식 n(λ) = A + B/λ² (λ는 μm). 값은 실제 물질 값(589nm 기준).
fn refr(m: i32, lam: f32) -> f32 {
  let l = lam / 1000.0; let x = 1.0 / (l * l) - 2.8826; // 1/0.589²
  if (m == M_WATER || m == M_BRINE) { return 1.333 + 0.0031 * x; }
  if (m == M_ICE) { return 1.309 + 0.0030 * x; }
  if (m == M_GLASS || m == M_SHARD) { return 1.517 + 0.0042 * x; }
  if (m == M_EL_DIAMOND) { return 2.417 + 0.0170 * x; }
  if (m == M_OIL) { return 1.47 + 0.0045 * x; }
  if (m == M_CRYO) { return 1.20 + 0.0020 * x; }
  if (m == M_EL_SI) { return 0.0; }
  return 0.0;
}
fn isMirror(m: i32) -> bool {
  if (m == M_BLOOD || m == M_BRINE || m == M_LASER) { return false; }
  return MT(m, 3).w > 0.5; // 전도체(금속)는 빛을 거의 다 되돌린다
}
// (종류, 굴절률): 0 빈 곳·기체, 1 투명, 2 거울, 3 흡수
fn medium(c: vec2<i32>, lam: f32) -> vec2<f32> {
  if (c.x < 0 || c.y < 0 || c.x >= W || c.y >= H) { return vec2<f32>(0.0, 1.0); }
  let cell = (c.y * W + c.x) * GSTR;
  let cnt = min(grid[cell], GCAP);
  for (var L = 0u; L < cnt; L++) {
    let gf = grid[gE(cell, L)]; if (gf == 0u) { continue; }
    let j = i32(gf) - 1;
    let m = ri(st[j * 8 + 1].x); if (m == 0) { continue; }
    if (ri(MT(m, 0).x) >= 4) { continue; }
    let n = refr(m, lam); if (n > 0.0) { return vec2<f32>(1.0, n); }
    if (isMirror(m)) { return vec2<f32>(2.0, 1.0); }
    return vec2<f32>(3.0, 1.0);
  }
  return vec2<f32>(0.0, 1.0);
}
// 액체처럼 입자 사이에 빈틈이 있는 투명 물질: 빈 칸이라도 이웃 넷 중 셋 이상이 같은 투명 물질이면 그 안으로 본다
fn mediumF(c: vec2<i32>, lam: f32) -> vec2<f32> {
  let m = medium(c, lam); if (m.x != 0.0) { return m; }
  var best = vec2<f32>(0.0, 1.0); var cnt = 0;
  let ns = array<vec2<i32>, 4>(vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1));
  for (var k = 0; k < 4; k++) { let q = medium(c + ns[k], lam); if (q.x == 1.0) { cnt += 1; best = q; } }
  if (cnt >= 3) { return best; }
  return m;
}
fn sameMed(a: vec2<f32>, b: vec2<f32>) -> bool { return a.x == b.x && abs(a.y - b.y) < 0.02; }
// 경계면의 법선: 5×5 칸에서 '같은 물질' 쪽으로 향하는 기울기의 반대. 들어오는 빛 쪽을 향하게 맞춘다.
fn normalAt(c: vec2<i32>, md: vec2<f32>, lam: f32, dir: vec2<f32>) -> vec2<f32> {
  var g = vec2<f32>(0.0);
  for (var dy = -2; dy <= 2; dy++) {
    for (var dx = -2; dx <= 2; dx++) {
      if (dx == 0 && dy == 0) { continue; }
      let o = vec2<f32>(f32(dx), f32(dy));
      if (sameMed(mediumF(c + vec2<i32>(dx, dy), lam), md)) { g += o / dot(o, o); }
    }
  }
  var n = -dir;
  if (length(g) > 0.3) { n = -normalize(g); }
  if (dot(n, dir) > 0.0) { n = -n; }
  return n;
}

fn setMat(i: i32, Q: ptr<function, vec4<f32>>, R: ptr<function, vec4<f32>>, nm: i32) {
  (*Q).x = f32(nm); (*Q).z = MT(nm, 0).z;
  (*R).y = f32(ri((*R).y) & ~(F_PIN | F_BROKEN | F_BURN));
  for (var k = 3; k < 7; k++) { st[i * 8 + k] = vec4<f32>(0.0); }
}

@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let i = i32(gid.x); let b = i * 8;
  var Q = st[b + 1]; var mat = ri(Q.x); if (mat == 0) { return; }
  var P = st[b]; var R = st[b + 2];
  let m0 = MT(mat, 0); let kind = ri(m0.x);
  let first = (u.flags & 1) != 0; let last = (u.flags & 2) != 0;
  var T = Q.y; var aux = Q.w; var fl = ri(R.y);
  var die = false;

  // ---- 빛 입자
  if (mat == M_PHOTON) {
    var pos = P.xy; var dir = P.zw; let dl = length(dir); if (dl < 1e-6) { dir = vec2<f32>(1.0, 0.0); } else { dir /= dl; }
    let lam = Q.y; var nCur = max(Q.z, 1.0); var S = st[b + 7]; // S.xy = 출발점 또는 마지막으로 꺾인 점, S.zw = 꺾이기 전 방향
    if (aux < 0.0) { // 흡수된 빛: 한 프레임 동안 맞은 자리에 머물러 줄기가 끝까지 그려지게 한다
      aux -= 1.0;
      if (aux < -u.sub) { st[b] = vec4<f32>(pos, 0.0, 0.0); st[b + 1] = vec4<f32>(0.0); st[b + 2] = vec4<f32>(0.0); st[b + 7] = vec4<f32>(0.0); }
      else { st[b + 1].w = aux; }
      return;
    }
    for (var h = 0; h < 2; h++) {
      let np = pos + dir * (u.c * 0.5);
      if (np.x < 0.0 || np.y < 0.0 || np.x >= f32(W) || np.y >= f32(H)) { pos = clamp(np, vec2<f32>(0.0), vec2<f32>(f32(W), f32(H))); aux = -1.0; break; }
      let cc = vec2<i32>(floor(np));
      if (all(cc == vec2<i32>(floor(pos)))) { pos = np; continue; }
      let md = mediumF(cc, lam);
      if (md.x == 3.0) { atomicAdd(&energy[cc.y * W + cc.x], 1u); pos = np; aux = -1.0; break; }
      if (md.x == 2.0) { let n = normalAt(cc, md, lam, dir); S = vec4<f32>(pos, dir); dir = reflect(dir, n); continue; }
      let nT = select(1.0, md.y, md.x == 1.0);
      if (abs(nT - nCur) > 1e-4) {
        let tgt = select(vec2<f32>(0.0, 1.0), md, md.x == 1.0);
        let n = normalAt(cc, tgt, lam, dir);
        let ci = clamp(-dot(dir, n), 0.0, 1.0); let eta = nCur / nT;
        let k = 1.0 - eta * eta * (1.0 - ci * ci);
        let r0 = (nCur - nT) / (nCur + nT); let R0 = r0 * r0;
        let Rf = R0 + (1.0 - R0) * pow(1.0 - ci, 5.0);
        S = vec4<f32>(pos, dir);
        if (k < 0.0 || rnd(i, 101u + u32(h)) < Rf) { dir = reflect(dir, n); continue; }   // 전반사 또는 프레넬 반사
        dir = normalize(eta * dir + (eta * ci - sqrt(k)) * n); nCur = nT;                // 스넬 굴절
      }
      pos = np;
    }
    if (aux >= 0.0) { aux -= 1.0; if (aux <= 0.0) { aux = -1.0; } }
    st[b] = vec4<f32>(pos, dir * u.c); st[b + 1] = vec4<f32>(Q.x, lam, nCur, aux); st[b + 7] = S;
    return;
  }

  let pos = P.xy; var vel = P.zw;
  let ac = acell(pos);
  let ox = clamp(o2[ac], 0.0, 1.0);
  if (first && kind >= 1 && kind <= 3) { atomicAdd(&occ[ac], 1u); }

  // ---- 흡수한 빛은 열이 된다 (마지막 세부 단계에서 한 번)
  if (last) {
    let c = clamp(vec2<i32>(floor(pos)), vec2<i32>(0), vec2<i32>(W - 1, H - 1));
    let e = atomicLoad(&energy[c.y * W + c.x]);
    if (e > 0u && MT(mat, 5).y < -9000.0) { T += f32(e) * 18.0 / sqrt(max(m0.y, 0.25)); }
  }

  // ---- 번개
  for (var k = 0; k < 128; k++) {
    if (k >= u.nbolt) { break; }
    let s = bolts[k]; let a = s.xy; let d = s.zw - a; let t = clamp(dot(pos - a, d) / max(dot(d, d), 1e-4), 0.0, 1.0);
    if (distance(pos, a + d * t) < 1.8) {
      // u.p1개까지는 번개, 그 뒤는 테슬라 코일 불꽃: 기체는 플라스마 온도, 닿은 물체는 조금만 데운다(불꽃 에너지 수 J)
      if (f32(k) >= u.p1) { if (kind >= 4) { T = max(T, 3000.0); } else { T += 2.0; } }
      else if (kind >= 4) { T = 9000.0; } else { T += 1500.0; if (m0.z < 1e5) { Q.z -= 40.0; } }
      if (MT(mat, 3).w > 0.5) { R.z = 20.0; }
      break;
    }
  }

  // ---- 타는 고체·가루·액체
  // 타는 중 표시가 탈 수 없는 재질에 남아 있으면 지운다 (타던 입자가 파편·녹은 것 등으로 바뀐 경우). 폭연 폭약은 이 표시로 불붙음을 센다
  if ((fl & F_BURN) != 0 && MT(mat, 2).w <= 0.0 && MT(mat, 3).y <= 0.0) { fl &= ~F_BURN; }
  // 폭연 폭약(흑색 화약·가연 가스·수소)은 산화제(또는 섞인 공기)를 품고 있어 바깥 산소와 상관없이 탄다: 되돌리기·꺼짐을 하지 않는다.
  // (예전엔 여기서 타는 시간을 세부 단계마다 0.9씩 되돌려, 슬로모션(dt 0.1)에선 phys가 줄이는 0.1보다 커서 화약이 영영 안 터지고
  //  연소열을 거두는 몫이 쌓여 온도가 −273 °C까지 떨어졌다)
  if ((fl & F_BURN) != 0 && MT(mat, 3).y <= 0.0) {
    // 인체 조직은 실제로 타는 빠르기(마른 연료 ÷ 타는 시간)에 맞춘 산소를 쓴다 (나무 = 1). 정수 칸이라 소수 몫은 확률로
    if (isBio(mat)) { let w = bioO2(mat); atomicAdd(&cons[ac], u32(floor(w)) + select(0u, 1u, rnd(i, 29u) < fract(w))); } else { atomicAdd(&cons[ac], 1u); }
    // 산소가 모자라면 덜 탄다: phys가 이번 세부단계에 태운 연료 일부를 되돌리고, 그 연료가 낸 연소열(phys와 같은 8,800 K 분량)도 함께 거둔다
    // phys가 태운 양이 dt에 비례하니 되돌리는 양도 dt에 비례 (게임 시간 척도)
    let back = (1.0 - ox) * 0.9 * u.dt;
    aux += back;
    T -= burnK(mat) * back / max(MT(mat, 2).w * 60.0 * u.sub, 1.0);   // phys와 같은 연소열 분량 (인체 조직은 BIO_BURN 값)
    // 숨 막혀 꺼짐 (불씨는 남는다). 인체 조직(BIO_BURN)은 온도를 깎지 않는다: 꺼진 순간 열이 사라지지 않고, 산소가 다시 들면 그 열로 다시 붙어
    // 산소가 들어오는 만큼만 타는 숯불(훈소)이 된다 (예전처럼 발화점 아래로 깎으면 그 열이 어디로도 안 가고 사라졌다)
    if (ox < 0.42 && rnd(i, 7u) < 0.02) { fl &= ~F_BURN; if (!isBio(mat)) { T = min(T, MT(mat, 2).z - 40.0); } }
  }

  // ---- 불꽃
  if (mat == M_FIRE) {
    atomicAdd(&cons[ac], 1u);
    if (ox < 0.38 && rnd(i, 11u) < 0.05) {
      setMat(i, &Q, &R, M_SMOKE); mat = M_SMOKE; aux = (40.0 + rnd(i, 13u) * 80.0) * u.sub;  // 산소가 없으면 그을음 연기만
    } else {
      // 불꽃 온도: 갓 생긴 불꽃이 가장 뜨겁고(약 1100~1500°C, 산소에 따라), 수명이 다해 갈수록 식는다
      let young = smoothstep(0.0, 4.0 * u.sub, aux);
      let flick = 0.82 + 0.36 * vnoise(pos * 0.35 + vec2<f32>(0.0, f32(u.step) / u.sub * 0.5));
      let tgt = u.amb + (1100.0 + 400.0 * ox - u.amb) * young * flick;
      // 불꽃은 연소 기체라 생길 때의 열만 가진다: 목표 온도로 끌어올리지 않고 식기만 한다 (깜박임은 그리기 쪽 몫)
      T = min(max(tgt, u.amb), u.amb + (T - u.amb) * (1.0 - 1.0 / (15.0 * u.sub)));   // 식는 시간 약 15프레임(0.25초)
      vel += curl(pos) * 0.004;
      Q.z += 1.0;                                               // 나이 (불꽃의 내구 값은 쓰지 않으니 나이로 쓴다)
      let lift = smoothstep(0.5 * u.sub, 2.0 * u.sub, Q.z);     // 갓 생긴 불꽃은 잠시 연료에 붙어 달군 뒤 떠오른다
      vel.y -= 0.006 * lift * clamp((T - u.amb) / 1000.0, 0.0, 2.0);       // 뜨거울수록 크게 뜬다 (부력 ∝ 온도 차)
      if (aux > 3.0 * u.sub && rnd(i, 17u) < 0.00004) {         // 불씨가 튄다
        setMat(i, &Q, &R, M_EMBER); mat = M_EMBER; T = max(T, 1050.0); aux = 0.0;
        vel += (vec2<f32>(rnd(i, 19u), rnd(i, 23u)) - vec2<f32>(0.5, 0.9)) * 0.06;
      }
    }
  } else if (mat == M_SMOKE) {
    // 공기와 섞이며 빨리 식는다. 화약 연기(F_PSMOKE)는 포구 화염: 1500 °C 넘는 가스·찌꺼기 구름이 약 20 ms 동안 빛나며 식는다 (실시간 한 프레임 16 ms에도 보이게)
    if ((fl & 262144) != 0) { T = u.amb + (T - u.amb) * exp(-u.dt / (60.0 * u.sub * 0.02)); }
    else { T = u.amb + (T - u.amb) * (1.0 - 0.5 / u.sub); }
    // 흑색화약 연기(F_PSMOKE): 포구를 빠져나온 가스 제트는 둘레 공기와 섞여 몇 ms 안에 멈추고 구름으로 남는다 (미세 알갱이는 공기 속도를 곧바로 따른다).
    // 4 ms 시간 상수로 공기 속도(0)로 늦춘다. 이 운동량은 포구 폭풍으로 공기에 넘어간 몫이다 (PSMOKE_OFF=1이면 표시가 안 붙어 예전대로)
    if ((fl & 262144) != 0) { vel *= exp(-u.dt / (60.0 * u.sub * 0.004)); }
    vel += curl(pos * 0.7) * 0.0025;
    vel.y -= 0.0012 + 0.003 * clamp((T - u.amb) / 300.0, 0.0, 1.5);
  } else if (mat == M_EMBER) {
    // 슈테판-볼츠만 복사 냉각: dT ∝ -(T⁴ - T₀⁴)
    let tk = T + 273.15; let ta = u.amb + 273.15;
    // 불티는 1 mm 안팎이라 부피에 비해 겉면이 아주 넓다: 복사와 대류로 1초 안팎에 어두워진다
    T -= 1.8e-13 * (tk * tk * tk * tk - ta * ta * ta * ta) * 48.0 / u.sub;
    T = u.amb + (T - u.amb) * (1.0 - 0.025 / u.sub);
    vel.y -= 0.00016 * clamp((T - 350.0) / 700.0, 0.0, 1.5);
    vel += curl(pos) * 0.0012;
    aux += 1.0;
    // 식으면(또는 10초 뒤) 사라지지 않고 숯 조각(석탄, 흩어진 조각)으로 남는다
    if (T < 380.0 || aux > 10.0 * 60.0 * u.sub) { setMat(i, &Q, &R, M_COAL); mat = M_COAL; fl = ri(R.y) | F_BROKEN; aux = 0.0; }
  }

  // ---- 플라스마
  // 기체가 플라스마가 될 때 원래 물질을 aux에 남긴다 (증기는 이미 원래 재질, 다른 기체는 자기 번호, 불꽃은 -1). 식으면 그 물질로 돌아가 질량이 사라지지 않는다
  if (kind >= 4 && mat != M_PLASMA && T > 5000.0) {
    if (mat == M_FIRE) { aux = -1.0; } else if (mat != M_VAPOR) { aux = f32(mat); }
    setMat(i, &Q, &R, M_PLASMA); mat = M_PLASMA;
  }
  if (mat == M_PLASMA) {
    // VAP_HC: 금속 플라스마는 원래 재질 열용량으로 흑체 복사(ε 0.5, 겉넓이 약 3.5 cm²)만큼 식는다 (실제 시간 u.dt/(60·sub) 초). 예전엔 단계마다 15%씩 열을 지워
    // 슬로모션일수록 아주 빨리 식으며 에너지가 사라졌다(텅스텐 1700 → 8칸 슬로 잃은 운동 에너지의 1/3쯤)
    let po = ri(aux);
    if (VAP_HC && aux > 0.5 && po > 0 && po < NM && po != M_PLASMA && po != M_VAPOR && ri(MT(po, 0).x) <= 3) {
      var C = clamp(MT(po, 0).y * 0.8, 0.5, 3.8);
      if (po == M_STEEL || po == M_METAL) { C = 3.9; } else if (po == M_COPPER) { C = 3.45; } else if (po == M_LEAD) { C = 1.45; } else if (po == M_ALUM) { C = 2.4; }
      let tk = T + 273.15; let ta = u.amb + 273.15;
      T = max(T - 0.5 * 5.67e-8 * 3.5e-4 * (tk * tk * tk * tk - ta * ta * ta * ta) * u.dt / (60.0 * u.sub) / C, u.amb);
    } else { T = u.amb + (T - u.amb) * (1.0 - 0.15 / u.sub); }
    vel += curl(pos * 1.3) * 0.0012;
    // 플라스마는 전도체일 뿐 전원이 아니다: 스스로 전기를 만들지 않는다 (전류는 전지·번개·전기 도구에서만)
    if (T < 3000.0) {
      let o = ri(aux);
      if (aux > 0.5 && o > 0 && o < NM && o != M_PLASMA) {
        if (ri(MT(o, 0).x) == 4) { setMat(i, &Q, &R, o); mat = o; aux = 0.0; }
        else { setMat(i, &Q, &R, M_VAPOR); mat = M_VAPOR; }            // aux = 원래 재질 그대로
      } else { setMat(i, &Q, &R, M_FIRE); mat = M_FIRE; aux = 2.0 * u.sub; }
    }
  }

  if (die) { st[b] = vec4<f32>(pos, 0.0, 0.0); st[b + 1] = vec4<f32>(0.0); st[b + 2] = vec4<f32>(0.0); st[b + 7] = vec4<f32>(0.0); return; }
  let sp = length(vel); if (sp > u.vcap) { vel *= u.vcap / sp; }   // 물리 코어 속도 상한 (세부단계 자동 분할)
  st[b] = vec4<f32>(pos, vel);
  st[b + 1] = vec4<f32>(Q.x, clamp(T, -273.0, 9000.0), Q.z, aux);
  st[b + 2] = vec4<f32>(R.x, f32(fl), R.z, R.w);
}

