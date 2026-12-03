// 전기 부품과 구역 벽: 물리(A→B)와 강체(B→A) 다음에 입자마다 한 번 돈다.
// 자기 입자의 A만 고친다(위치 되돌리기, 흡수, 정지, 피스톤 위치, 전기 상태). 이웃은 B와 dev(부품 상태)에서 읽는다.
// 상수 WC, WW, WH, NC, SIG_N, SIG_CH, SIG_CONV, WIN0, DEV_FIRST, DEV_LAST, W_* 는 circuit.rs가 앞에 붙인다.
struct CU {
  count: u32, step: i32, walls: i32, hold: f32,
  tool: i32, tr: f32, tp: vec2<f32>,
  chan: f32, delay: f32, temp: f32, press: f32,
  plen: f32, dir: f32, cspd: f32, pspd: f32,
  dt: f32, q0: f32, q1: f32, q2: f32,   // dt: 세부단계 시간 간격(슬로모션·자동 분할), 보통 1
};
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> stA: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> stB: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> grid: array<u32>;
@group(0) @binding(4) var<storage, read> walls: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> atom: array<atomic<u32>>;
@group(0) @binding(6) var<storage, read_write> dev: array<vec4<f32>>;
@group(0) @binding(7) var<uniform> u: CU;
@group(0) @binding(8) var tAir: texture_2d<f32>;

fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
fn isDev(m: i32) -> bool { return m >= DEV_FIRST && m <= DEV_LAST; }
fn fire(s: f32, inp: bool) -> f32 {
  if (s < 0.5) { return select(0.0, 20.0, inp); }
  let n = s - 1.0; if (abs(n - 16.0) < 0.5) { return 6.0; } return n;
}
fn wcellC(p: vec2<f32>) -> vec2<i32> { return clamp(vec2<i32>(floor(p / f32(WC))), vec2<i32>(0), vec2<i32>(WW - 1, WH - 1)); }
fn wid(c: vec2<i32>) -> i32 { return c.y * WW + c.x; }
fn wtype(c: i32) -> i32 { return ri(walls[c].x); }
fn wstate(c: i32, par: i32) -> vec4<f32> { return walls[NC * (1 + par) + c]; }
fn wblocks(c: vec2<i32>, kind: i32, par: i32) -> bool {
  let id = wid(c); let t = wtype(id);
  if (t == W_BLOCK) { return true; }
  if (t == W_LIQ) { return kind != 3; }
  if (t == W_POW) { return kind != 2; }
  if (t == W_GAS) { return kind < 4; }
  if (t == W_DOOR) { return wstate(id, par).y <= 0.0; }
  return false;
}
fn wElec(t: i32) -> bool { return t == W_COND || t == W_DETECT || t == W_DOOR || t == W_STASIS; }
fn devState(j: i32, mj: i32, par: i32) -> f32 {
  let d = dev[j * 3];
  if (ri(d.x) != mj) { return 0.0; }
  return select(d.w, d.z, par == 0);
}
fn dirv(d: i32) -> vec2<f32> {
  if (d == 1) { return vec2<f32>(0.0, 1.0); }
  if (d == 2) { return vec2<f32>(-1.0, 0.0); }
  if (d == 3) { return vec2<f32>(0.0, -1.0); }
  return vec2<f32>(1.0, 0.0);
}
fn rgb(r: f32, g: f32, b: f32) -> f32 { return r + g * 256.0 + b * 65536.0; }
fn initParam(m: i32) -> f32 {
  let d = f32(ri(u.dir));
  if (m == M_RADIO) { return u.chan; }
  if (m == M_DELAY) { return u.delay; }
  if (m == M_TSENSE) { return u.temp; }
  if (m == M_PSENSE) { return u.press; }
  if (m == M_PISTON) { return floor(u.plen) * 4.0 + d; }
  if (m == M_CONVEYOR) { return d; }
  return 0.0;
}

@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x >= u.count) { return; }
  let i = i32(gid.x); let o = i * 8; let od = i * 3;
  let par = u.step & 1; let wpar = 1 - par;
  let Q = stA[o + 1]; let mat = ri(Q.x);
  if (mat == 0) { dev[od] = vec4<f32>(0.0); return; }
  let P = stA[o]; let R = stA[o + 2];
  var d0 = dev[od]; var d1 = dev[od + 1]; var d2 = dev[od + 2];
  let fresh = ri(d0.x) != mat;
  if (fresh) { d0 = vec4<f32>(f32(mat), initParam(mat), 0.0, 0.0); d1 = vec4<f32>(P.xy, P.xy); d2 = vec4<f32>(P.zw, 0.0, 0.0); }
  let m0 = MT(mat, 0); let kind = ri(m0.x); let cond = MT(mat, 3).w > 0.5;
  let fl = ri(R.y);
  let fixedM = MT(mat, 7).y > 0.5 || m0.z > 1e5;
  let still = fixedM || (fl & F_PIN) != 0;
  let devM = isDev(mat);
  var pos = P.xy; var vel = P.zw; var elec = R.z; var deco = R.w; var die = false;
  let inTool = distance(pos, u.tp) <= u.tr;

  // ---- 구역 벽: 막기, 흡수, 정지
  if (u.walls == 1 && !still && !fresh) {
    let prev = d1.xy;
    let cn = wcellC(pos); let cp = wcellC(prev);
    let tn = wtype(wid(cn));
    if (tn == W_ABSORB) { die = true; }
    else if (tn == W_STASIS && wstate(wid(cn), par).y <= 0.0) { pos = prev; vel = d2.xy; }
    else if (any(cn != cp) && wblocks(cn, kind, par) && !wblocks(cp, kind, par)) {
      let bx = cn.x != cp.x && wblocks(vec2<i32>(cn.x, cp.y), kind, par);
      let by = cn.y != cp.y && wblocks(vec2<i32>(cp.x, cn.y), kind, par);
      if (bx) { pos.x = prev.x; vel.x = -vel.x * 0.2; }
      if (by) { pos.y = prev.y; vel.y = -vel.y * 0.2; }
      if (!bx && !by) { pos = prev; vel = -vel * 0.2; }
    } else if (wblocks(cn, kind, par)) {
      // 막는 칸 안에 이미 있음(문이 닫힐 때 안에 있던 입자 등): 가장 가까운 열린 이웃 칸 쪽으로 밀어낸다.
      // 지우지 않고, 한 단계에 0.5칸까지만 옮기며, 벽 쪽으로 향한 속도만 없앤다
      let lo = pos - vec2<f32>(cn * WC); let hi = vec2<f32>((cn + 1) * WC) - pos;
      var best = 1e9; var dir = vec2<f32>(0.0);
      if (cn.x > 0 && !wblocks(cn + vec2<i32>(-1, 0), kind, par) && lo.x < best) { best = lo.x; dir = vec2<f32>(-1.0, 0.0); }
      if (cn.x < WW - 1 && !wblocks(cn + vec2<i32>(1, 0), kind, par) && hi.x < best) { best = hi.x; dir = vec2<f32>(1.0, 0.0); }
      if (cn.y > 0 && !wblocks(cn + vec2<i32>(0, -1), kind, par) && lo.y < best) { best = lo.y; dir = vec2<f32>(0.0, -1.0); }
      if (cn.y < WH - 1 && !wblocks(cn + vec2<i32>(0, 1), kind, par) && hi.y < best) { best = hi.y; dir = vec2<f32>(0.0, 1.0); }
      if (best < 1e8) {
        pos += dir * min(best + 0.05, 0.5);
        let vn = dot(vel, dir); if (vn < 0.0) { vel -= dir * vn; }
      }
    }
    if (tn == W_DETECT) { atomicStore(&atom[WIN0 + wid(cn)], 1u); }
  }
  // 전도체와 전기 벽 사이: 불꽃이면 벽에 알리고, 벽이 불꽃이면 받는다
  var wallSpark = false;
  if (u.walls == 1 && (cond || devM)) {
    for (var k = 0; k < 5; k++) {
      var off = vec2<f32>(0.0);
      if (k == 1) { off = vec2<f32>(0.8, 0.0); } else if (k == 2) { off = vec2<f32>(-0.8, 0.0); } else if (k == 3) { off = vec2<f32>(0.0, 0.8); } else if (k == 4) { off = vec2<f32>(0.0, -0.8); }
      let c = wid(wcellC(pos + off)); let t = wtype(c);
      if (!wElec(t)) { continue; }
      if (cond && elec >= 16.5) { atomicStore(&atom[WIN0 + c], 1u); }
      if ((t == W_COND || t == W_DETECT) && wstate(c, par).x >= 16.5) { wallSpark = true; }
    }
    if (!devM && cond && elec < 0.5 && wallSpark) { elec = 20.0; }
  }

  // ---- 부품
  if (devM) {
    var s = select(d0.w, d0.z, par == 0);
    var ctr = pos; if (mat == M_PISTON) { ctr = d1.zw; }
    var inp = wallSpark; var fromP = false; var fromN = false; var seen = false; var hot = Q.y;
    let c = vec2<i32>(floor(ctr));
    for (var dy = -1; dy <= 1; dy++) {
      for (var dx = -1; dx <= 1; dx++) {
        let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
        let cell = (cc.y * W + cc.x) * GSTR;
        let cnt = min(grid[cell], GCAP);
        for (var L = 0u; L < cnt; L++) {
          let j = i32(grid[cell + 1 + i32(L)]) - 1; if (j < 0 || j == i) { continue; }
          let Bj = stB[j * 8]; if (distance(Bj.xy, ctr) > 1.45) { continue; }
          let mj = ri(stB[j * 8 + 1].x); if (mj == 0) { continue; }
          let Rj = stB[j * 8 + 2];
          let nfix = MT(mj, 7).y > 0.5 || MT(mj, 0).z > 1e5 || (ri(Rj.y) & F_PIN) != 0;
          // 온도 감지기는 열전대처럼 닿은 입자의 온도를 바로 읽는다 (자기 몸이 데워지길 기다리지 않음)
          if (!isDev(mj)) { hot = max(hot, stB[j * 8 + 1].y); if (!nfix) { seen = true; } }
          var sp = false;
          if (isDev(mj)) { sp = devState(j, mj, par) >= 16.5; } else { sp = MT(mj, 3).w > 0.5 && Rj.z >= 16.5; }
          if (!sp) { continue; }
          if (mj == M_SEMI_P) { fromP = true; }
          if (mj == M_SEMI_N) { fromN = true; }
          var ok = true;
          if (mat == M_SEMI_P && mj == M_SEMI_N) { ok = false; }
          if (mat == M_SWITCH && (mj == M_SEMI_P || mj == M_SEMI_N)) { ok = false; }
          if (mat == M_RADIO && mj == M_RADIO) { ok = false; }
          if (mat == M_PISTON && mj == M_PISTON) { ok = false; }
          if (ok) { inp = true; }
        }
      }
    }
    let zap = u.tool == T_ZAP && inTool;
    if (mat == M_SEMI_P || mat == M_SEMI_N) { s = fire(s, inp || zap); }
    else if (mat == M_SWITCH) {
      var on = d2.w > 0.5;
      if (zap && d2.z < 0.5) { on = !on; }
      d2.z = select(0.0, 1.0, zap);
      if (fromP) { on = true; } if (fromN) { on = false; }
      d2.w = select(0.0, 1.0, on);
      if (on) { s = fire(s, inp); deco = rgb(90.0, 215.0, 120.0); } else { s = 0.0; deco = rgb(120.0, 60.0, 55.0); }
    }
    else if (mat == M_DELAY) {
      if (s > 0.5) { s = fire(s, false); }
      else if (d2.z > 0.5) { d2.z -= u.dt; if (d2.z < 0.5) { s = 20.0; } }
      else if (inp || zap) { d2.z = max(d0.y, 1.0); }
      deco = select(0.0, rgb(240.0, 200.0, 90.0), d2.z > 0.5);
    }
    else if (mat == M_RADIO) {
      let ch = clamp(ri(d0.y), 0, 255);
      if (s < 0.5 && (inp || zap)) { s = 20.0; atomicStore(&atom[wpar * SIG_N + SIG_CH + ch], 1u); }
      else if (s < 0.5 && atomicLoad(&atom[par * SIG_N + SIG_CH + ch]) != 0u) { s = 20.0; }
      else { s = fire(s, false); }
    }
    else if (mat == M_DETECT) { s = fire(s, seen); }
    else if (mat == M_TSENSE) { s = fire(s, hot > d0.y); }
    else if (mat == M_PSENSE) {
      let ac = clamp(vec2<i32>(floor(pos / 4.0)), vec2<i32>(0), vec2<i32>(W / 4 - 1, H / 4 - 1));
      s = fire(s, textureLoad(tAir, ac, 0).z > d0.y);
    }
    else if (mat == M_PISTON) {
      let g = gIdx(R.x);
      if (inp || zap) { atomicStore(&atom[wpar * SIG_N + g], 1u); }
      let pw = inp || zap || atomicLoad(&atom[par * SIG_N + g]) != 0u;
      if (pw) { d2.z = u.hold; } else { d2.z = max(d2.z - u.dt, 0.0); }
      let len = floor(d0.y / 4.0); let dv = dirv(ri(d0.y - len * 4.0));
      let e0 = d2.w;
      if (d2.z > 0.5) { d2.w = min(e0 + u.pspd, len); } else { d2.w = max(e0 - u.pspd, 0.0); }
      pos = d1.zw + dv * d2.w; vel = dv * (d2.w - e0) / max(u.dt, 1e-3);
      s = 0.0; deco = select(0.0, rgb(200.0, 200.0, 150.0), d2.z > 0.5);
    }
    else if (mat == M_CONVEYOR) {
      atomicStore(&atom[wpar * SIG_N + SIG_CONV], 1u);
      s = 0.0;
    }
    if (par == 0) { dev[od].w = s; } else { dev[od].z = s; }
    if (fresh) { dev[od].x = d0.x; dev[od].y = d0.y; if (par == 0) { dev[od].z = 0.0; } else { dev[od].w = 0.0; } }
    elec = s;
  } else if (fresh) { dev[od] = d0; }

  // ---- 컨베이어 위의 입자: 컨베이어 방향으로 끌려간다
  if (!still && !devM && !die && atomicLoad(&atom[par * SIG_N + SIG_CONV]) != 0u) {
    let c = vec2<i32>(floor(pos));
    var push = vec2<f32>(0.0); var hit = false;
    for (var dy = -1; dy <= 1; dy++) {
      for (var dx = -1; dx <= 1; dx++) {
        let cc = c + vec2<i32>(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= W || cc.y >= H) { continue; }
        let cell = (cc.y * W + cc.x) * GSTR;
        let cnt = min(grid[cell], GCAP);
        for (var L = 0u; L < cnt; L++) {
          let j = i32(grid[cell + 1 + i32(L)]) - 1; if (j < 0 || j == i) { continue; }
          if (ri(stB[j * 8 + 1].x) != M_CONVEYOR) { continue; }
          if (distance(stB[j * 8].xy, pos) > 1.35) { continue; }
          let dj = dev[j * 3]; if (ri(dj.x) != M_CONVEYOR) { continue; }
          push = dirv(ri(dj.y)); hit = true;
        }
      }
    }
    if (hit) {
      let tv = push * u.cspd;
      let kc = 1.0 - pow(0.75, u.dt);
      if (abs(push.x) > 0.5) { vel.x += (tv.x - vel.x) * kc; } else { vel.y += (tv.y - vel.y) * kc; }
    }
  }

  if (die) {
    stA[o] = vec4<f32>(pos, 0.0, 0.0);
    for (var k = 1; k < 8; k++) { stA[o + k] = vec4<f32>(0.0); }
    dev[od] = vec4<f32>(0.0);
    return;
  }
  stA[o] = vec4<f32>(pos, vel);
  stA[o + 2] = vec4<f32>(R.xy, elec, deco);
  dev[od + 1] = vec4<f32>(pos, d1.zw);
  dev[od + 2] = vec4<f32>(vel, d2.zw);
}
