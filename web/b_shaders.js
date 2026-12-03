const GSW = 256;

// ───────────────────────── GPU programs ─────────────────────────
const F_PIN = 1, F_BURN = 2, F_FRESH = 4, F_WELD = 8, F_DET = 16, F_BROKEN = 32, F_FUSE = 64, F_FISS = 128;
const T_NONE = 0, T_HEAT = 1, T_COOL = 2, T_SETT = 3, T_PIN = 4, T_UNPIN = 5, T_PAINT = 6, T_UNPAINT = 7, T_ZAP = 8, T_FIRE = 9,
      T_ERASE = 10, T_ATTRACT = 11, T_REPEL = 12, T_VORTEX = 13, T_MIX = 14, T_WELD = 15, T_REPLACE = 16;
const MAT_DEFINES = Object.entries({ WALL, SAND, WATER, OIL, STONE, STEEL, WOOD, GLASS, GRAVEL, SAWDUST, SHARD, SMOKE, STEAM, FIRE, TNT, METAL, GUNPOW, ICE, MOLTEN, CLONE, VOID, ACID, SALT, BRINE, SNOW, FGAS, NITRO, VINE, RUBBER, COPPER, COAL, TUNG, CRYO, CELL, TITAN, CERAMIC, CONCRETE, LEAD, ALUM, ARAMID, PLASTIC, HEX, FRAG, THERMITE, CRYOB, EMPB, HEATER, COOLER, PUMP, SUCK, FAN, ERA, HEATC, SKIN, FAT, MUSCLE, BONE, CART, TENDON, ORGAN, BRAIN, BLOOD, BONEFRAG, GEL, VAPOR, MAGNET })
  .map(([k, v]) => `#define M_${k} ${v}`).join('\n') + '\n' + Object.entries(EL).map(([k, v]) => `#define M_EL_${k} ${v}`).join('\n');
const HEAD = `#version 300 es
precision highp float; precision highp int; precision highp sampler2D;
#define PW ${PW}
#define PH ${PH}
#define WW ${W}
#define HH ${H}
${MAT_DEFINES}
uniform sampler2D uMat;
vec4 MT(int m, int k) { return texelFetch(uMat, ivec2(k, m), 0); }
ivec2 tc(int i) { return ivec2(i % PW, i / PW); }
`;
const VS_QUAD = `#version 300 es
void main() { vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2); gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0); }`;

// --- binning: up to three particles per cell, smallest index first (depth test keeps the lowest)
const VS_BIN = HEAD + `
uniform sampler2D uP, uQ;
flat out float vIdx;
void main() {
  int i = gl_VertexID; ivec2 t = tc(i);
  vec4 P = texelFetch(uP, t, 0); float m = texelFetch(uQ, t, 0).x;
  gl_PointSize = 1.0;
  if (m < 0.5) { gl_Position = vec4(2.0, 2.0, 2.0, 1.0); vIdx = 0.0; return; }
  vec2 c = clamp(floor(P.xy), vec2(0.0), vec2(float(WW) - 1.0, float(HH) - 1.0)) + 0.5;
  gl_Position = vec4(c.x / float(WW) * 2.0 - 1.0, c.y / float(HH) * 2.0 - 1.0, float(i) / float(PW * PH) * 2.0 - 1.0, 1.0);
  vIdx = float(i + 1);
}`;
const FS_BIN = `#version 300 es
precision highp float; precision highp int; precision highp sampler2D;
uniform sampler2D uG0, uG1; uniform int uLayer;
flat in float vIdx; out vec4 o;
void main() {
  ivec2 c = ivec2(gl_FragCoord.xy);
  if (uLayer >= 1 && vIdx <= texelFetch(uG0, c, 0).x + 0.5) discard;
  if (uLayer >= 2 && vIdx <= texelFetch(uG1, c, 0).x + 0.5) discard;
  o = vec4(vIdx, 0.0, 0.0, 1.0);
}`;

// --- the physics step: forces, bonds, heat, electricity, reactions, tools; one texel per particle
const FS_PHYS = HEAD + `
uniform sampler2D uP, uQ, uR, uB0, uB1, uL0, uL1, uS, uG, uNuc, uAir, uBlast;
uniform sampler2D uGS0, uGS4; uniform int uOne, uNL, uNB; uniform float uRestV, uCDB, uModK, uMagK, uRadHeat, uRadDmg, uFisK, uActK; uniform int uFS;
ivec2 gTex(float g) { int gi = int(g + 0.5) % (${GSW} * ${GSW}); return ivec2(gi % ${GSW}, gi / ${GSW}); }
// effective mass of a body at a contact point (translation + rotation)
float effM(float g, float m, vec2 x, vec2 n) { if (g < 0.5) return m; ivec2 t = gTex(g); vec4 a = texelFetch(uGS0, t, 0); if (a.x <= m * 1.5) return m; vec4 b = texelFetch(uGS4, t, 0); vec2 rb = b.xy / a.x; float I = max(a.w - a.x * dot(rb, rb), 1e-3); vec2 p = x - (rb + a.yz / a.x); float pn = p.x * n.y - p.y * n.x; return 1.0 / (1.0 / a.x + pn * pn / I); }
float bodyM(float g, float m) { if (g < 0.5) return m; int gi = int(g + 0.5) % (${GSW} * ${GSW}); float M = texelFetch(uGS0, ivec2(gi % ${GSW}, gi / ${GSW}), 0).x; return max(m, M); }
uniform float uGrav, uVmax, uSub, uSeed, uFreeze;
uniform int uEdge, uStep;
uniform int uTool; uniform vec4 uTRect; uniform int uTRectOn; uniform vec2 uTP, uTV; uniform float uTR, uTF, uTSet, uTCol; uniform int uTMat;
uniform int uLaunch; uniform vec4 uLRect; uniform float uLGroup, uLNew; uniform vec2 uLVel;
uniform int uGrabIdx; uniform vec2 uGrabT; uniform float uGrabGroup;
uniform float uRel[16]; uniform int uNRel; uniform float uRelTo;
uniform float uKC, uKB, uCD, uCB, uHeatK, uDmgK, uBlastK, uImpD, uF0, uFDmg;
layout(location = 0) out vec4 oP; layout(location = 1) out vec4 oQ; layout(location = 2) out vec4 oR;
layout(location = 3) out vec4 oB0; layout(location = 4) out vec4 oB1; layout(location = 5) out vec4 oL0; layout(location = 6) out vec4 oL1; layout(location = 7) out vec4 oS;
float h1(float a) { return fract(sin(a * 12.9898 + uSeed * 78.233) * 43758.5453); }
uint pcg(uint v) { uint st = v * 747796405u + 2891336453u; uint w = ((st >> ((st >> 28u) + 4u)) ^ st) * 277803737u; return (w >> 22u) ^ w; }
float hq(int i, int salt) { return float(pcg(pcg(uint(i) * 3u + uint(salt)) ^ (uint(uStep) * 2654435761u) ^ uint(uSeed * 1000.0))) / 4294967296.0; }
vec4 msk(int k) { return vec4(equal(ivec4(k), ivec4(0, 1, 2, 3))); }
float g8(vec4 a, vec4 b, int k) { return dot(a, msk(k)) + dot(b, msk(k - 4)); }
void s8(inout vec4 a, inout vec4 b, int k, float v) { a = mix(a, vec4(v), msk(k)); b = mix(b, vec4(v), msk(k - 4)); }
int oct(vec2 d) { int k = int(floor(atan(d.y, d.x) / 0.78539816 + 0.5)); return (k + 8) % 8; }
void main() {
  ivec2 me = ivec2(gl_FragCoord.xy); int i = me.x + me.y * PW; float fi = float(i);
  vec4 P = texelFetch(uP, me, 0), Q = texelFetch(uQ, me, 0), R = texelFetch(uR, me, 0);
  int mat = int(Q.x + 0.5);
  if (mat == 0) { oP = P; oQ = vec4(0.0); oR = R; oB0 = vec4(0.0); oB1 = vec4(0.0); oL0 = vec4(0.0); oL1 = vec4(0.0); oS = vec4(0.0); return; }
  vec4 S = texelFetch(uS, me, 0); bool resetS = false;
  vec4 B0 = texelFetch(uB0, me, 0), B1 = texelFetch(uB1, me, 0), L0 = texelFetch(uL0, me, 0), L1 = texelFetch(uL1, me, 0);
  vec4 m0 = MT(mat, 0), m1 = MT(mat, 1), m2 = MT(mat, 2), m3 = MT(mat, 3), m4 = MT(mat, 4), m5 = MT(mat, 5), m7 = MT(mat, 7), m8 = MT(mat, 8), m9 = MT(mat, 9), m10 = MT(mat, 10), m11 = MT(mat, 11);
  bool bio = mat >= M_SKIN && mat <= M_BRAIN; bool oxNear = false, wreact = false;
  int kind = int(m0.x + 0.5); float mass = m0.y, HD = m0.z, strain = m0.w;
  int fl0 = int(R.y + 0.5);
  int fl = fl0 & ~(${F_FRESH} | ${F_DET} | ${F_FUSE} | ${F_WELD} | (uFS == 1 ? ${F_FISS} : 0));
  bool pinned = (fl & ${F_PIN}) != 0, broken = (fl & ${F_BROKEN}) != 0;
  bool fixedMat = m7.y > 0.5, infinite = HD > 1e5;
  vec2 pos = P.xy, vel = P.zw;
  float T = Q.y, hp = Q.z, aux = Q.w, grp = R.x, elec = R.z, deco = R.w;
  int baseMat = mat == M_MOLTEN && aux > 0.5 && aux < 999.0 ? int(aux + 0.5) : mat; float wrE = MT(baseMat, 10).y;
  if ((fl0 & ${F_DET}) != 0) aux = mat == M_FIRE ? (3.0 + h1(fi) * 5.0) * uSub : (mat == M_SMOKE ? (20.0 + h1(fi) * 40.0) * uSub : 0.0);
  bool solid = kind == 1 && !broken;
  bool frozen = uFreeze > 0.5;
  vec2 acc = vec2(0.0, uGrav * m4.y);
  float dT = 0.0, dmg = 0.0, cdmg = 0.0;
  bool elecHit = false, sparkNear = false, die = false, detonate = false;
  int newMat = -1;
  vec2 sameOff = vec2(0.0), tgtOff = vec2(0.0);
  vec4 nB0 = vec4(0.0), nB1 = vec4(0.0), nL0 = vec4(0.0), nL1 = vec4(0.0);
  float soft = m5.w;
  // ---- bonds that already exist
#ifndef NO_BONDS
  if (solid && !frozen) for (int k = 0; k < uNB; k++) {
    float jf = g8(B0, B1, k); if (jf < 0.5) continue;
    float rest = g8(L0, L1, k);
    int j = int(jf + 0.5) - 1; ivec2 tj = tc(j);
    vec4 Qj = texelFetch(uQ, tj, 0); int mj = int(Qj.x + 0.5); if (mj == 0) continue;
    vec4 Rj = texelFetch(uR, tj, 0); vec4 n0 = MT(mj, 0);
    if (int(n0.x + 0.5) != 1 || (int(Rj.y + 0.5) & ${F_BROKEN}) != 0) { if (m7.w > 0.0 && h1(fi + float(k) * 3.7) < m7.w * 0.6) { dmg += HD * 0.7; cdmg += 0.01; } continue; }
    int ko = (k + 4) % 8; float back = g8(texelFetch(uB0, tj, 0), texelFetch(uB1, tj, 0), ko);
    if (abs(back - (fi + 1.0)) > 0.5) continue;
    vec4 Pj = texelFetch(uP, tj, 0);
    vec2 d = Pj.xy - pos; float r = max(length(d), 1e-4); vec2 n = d / r; float s = (r - rest) / rest;
    float lim = min(strain, n0.w);
    if (s > lim || s < -lim * 2.5) { dT += 30.0 * lim; continue; }
    float yl = min(m1.x, MT(mj, 1).x);
    if (yl > 0.0 && abs(s) > yl) { float ds = (s - sign(s) * yl) * 0.5; rest += ds * rest; dT += abs(ds) * 150.0; s = (r - rest) / rest; }
    float red = min(1.3, 2.0 * n0.y / (mass + n0.y));
    vec2 rv = Pj.zw - vel; float vn = dot(rv, n);
    float kb = uKB * min(soft, MT(mj, 5).w);
    acc += n * (kb * s + uCB * vn) * red;
    acc += (rv - vn * n) * 0.06 * red;
    s8(nB0, nB1, k, jf); s8(nL0, nL1, k, rest);
  } else if (solid) { nB0 = B0; nB1 = B1; nL0 = L0; nL1 = L1; }
#endif
  // ---- neighbours from the bins
  vec4 cA = vec4(0.0), cB = vec4(0.0), cdA = vec4(9.0), cdB = vec4(9.0);
  ivec2 c = ivec2(floor(pos));
  float liqN = 0.0; vec2 liqV = vec2(0.0);
  float Mme = (solid && !pinned && !fixedMat && grp > 0.5) ? bodyM(grp, mass) : mass; bool inBody = Mme > mass * 1.5;
  vec2 dpSum = vec2(0.0); float dpN = 0.0;
#ifndef NO_NEIGH
  if (!frozen) for (int dy = -uOne; dy <= uOne; dy++) for (int dx = -uOne; dx <= uOne; dx++) {
    ivec2 cc = c + ivec2(dx, dy); if (cc.x < 0 || cc.y < 0 || cc.x >= WW || cc.y >= HH) continue;
    vec4 gg = texelFetch(uG, cc, 0);
    for (int L = 0; L < uNL; L++) {
      float gf = gg[L];
      if (gf < 0.5) break;
      int j = int(gf + 0.5) - 1; if (j == i) continue;
      ivec2 tj = tc(j); vec4 Pj = texelFetch(uP, tj, 0);
      vec2 d = Pj.xy - pos; float r = length(d); if (r > 1.6) continue;
      vec4 Qj = texelFetch(uQ, tj, 0); int mj = int(Qj.x + 0.5); if (mj == 0) continue;
      vec4 Rj = texelFetch(uR, tj, 0); vec4 n0 = MT(mj, 0), n1 = MT(mj, 1);
      int kj = int(n0.x + 0.5); int flj = int(Rj.y + 0.5);
      float fj = fi; float jj = float(j + 1);
      bool bonded = any(equal(B0, vec4(jj))) || any(equal(B1, vec4(jj)));
      if (mj == mat) sameOff += d; else if (kj == 1) tgtOff += d;
      // contact
      if (!bonded && r < 1.0) {
        vec2 n = r > 1e-4 ? d / r : normalize(vec2(h1(fi + 3.1) - 0.5, h1(fi + 7.7) - 0.5) + 1e-3);
        float delta = 1.0 - r; float mjm = n0.y; bool pinj = (flj & ${F_PIN}) != 0 || n0.z > 1e5 || MT(mj, 7).y > 0.5;
        bool jBody = kj == 1 && (flj & ${F_BROKEN}) == 0 && !pinj && Rj.x > 0.5;
        float Mj = jBody ? bodyM(Rj.x, mjm) : mjm, Mi = inBody ? Mme : mass;
        float ei = inBody ? effM(grp, mass, pos, n) : mass, ej = jBody ? effM(Rj.x, mjm, Pj.xy, n) : mjm;
        float mu = pinj ? ei : ((pinned || fixedMat) ? ej : ei * ej / (ei + ej));
        float red = pinj ? 1.3 : min(1.3, 2.0 * mjm / (mass + mjm));
        vec2 rv = Pj.zw - vel; float vn = dot(rv, n);
        float e = min(m1.z, n1.z);
        float kc = uKC;
        if (kind >= 4 && kj >= 4) kc *= 0.3; else if (kind >= 4 || kj >= 4) kc *= 0.5;
        if (kind == 3 && kj == 3) kc *= 0.7;
        float cdm = (inBody ? uCDB : uCD) * (1.0 - e);
        if (!inBody && vn < -0.05) cdm = max(cdm, uImpD * (1.0 - e) * clamp(min(HD, n0.z) / 120.0, 0.1, 1.0));
        float fn = kc * delta - (vn < 0.0 ? cdm * vn : 0.0);
        acc -= n * fn * red;
        vec2 vt = rv - vn * n; float vtl = length(vt);
        float muf = sqrt(m1.w * n1.w);
        if (!inBody && vtl > 1e-6) acc += vt / vtl * min(muf * max(fn, 0.0) * red, vtl * 0.45);
        float ithr = m3.y > 0.0 ? 0.12 : 0.03;
        bool sameBody = grp > 0.5 && abs(Rj.x - grp) < 0.5;
        float share = n0.z / (HD + n0.z);
        if (kind <= 2 && kj <= 2 && !sameBody && fn > uF0 * (m3.y > 0.0 ? 3.0 : 1.0)) { float fd = (fn - uF0 * (m3.y > 0.0 ? 3.0 : 1.0)) * share * uFDmg; dmg += fd; cdmg += fd; }
        if (vn < -uRestV && !sameBody) {
          float eE = vn > -0.02 ? 0.0 : e;
          float mud = min(mu, min(Mi, (pinj ? 1e9 : Mj)) > 0.0 ? min(mu, 8.0 * min(mass, pinj ? mass : mjm) + 0.0) : mu);
          float Ef = 0.5 * mud * vn * vn * (1.0 - eE * eE), Eu = Ef; bool brk = false;
          if (vn < -ithr) {
            if (kj <= 2 && n0.z < 1e5 && Ef * (1.0 - share) * uDmgK > max(Qj.z, 0.0)) { Eu = min(Eu, max(Qj.z, 0.0) / (max(1.0 - share, 1e-3) * uDmgK)); brk = true; }
            if (kind <= 2 && !infinite && Ef * share * uDmgK > max(hp, 0.0)) { Eu = min(Eu, max(hp, 0.0) / (max(share, 1e-3) * uDmgK)); brk = true; }
            if (kind <= 2) { dmg += Eu * share * uDmgK; cdmg += Eu * share * uDmgK; }
            dT += Eu * uHeatK * share / max(mass, 0.05);
          }
          if (inBody) {
            float dvn = brk ? -(vn + sqrt(max(vn * vn - 2.0 * Eu / mu, 0.0))) : -(1.0 + eE) * vn;
            dvn = max(dvn, 0.0);
            vec2 dp = -n * dvn * mu;
            if (vtl > 1e-6) dp += vt / vtl * min(vtl, muf * dvn) * mu;
            dpSum += dp; dpN += 1.0;
          }
        }
      }
      // heat
      float cm = min(m1.y, n1.y);
      dT += cm * (Qj.y - T) * clamp(1.6 - r, 0.0, 1.0);
      // electricity
      if (Rj.z >= 16.5 && MT(mj, 3).w > 0.5 && r < 1.4) { if (m3.w > 0.5) elecHit = true; sparkNear = true; }
      // liquids flow together
      if (kind == 3 && kj == 3 && r < 1.4) { liqN += 1.0; liqV += Pj.zw; if (r > 1.0) acc += normalize(d) * 0.0012 * (1.4 - r); }
#ifndef NO_REACT
      // reactions
      if (mj == M_VOID && !fixedMat && !infinite) die = true;
      if (mat == M_CLONE && aux < 0.5 && mj != M_CLONE && mj != M_WALL && mj != M_VOID && MT(mj, 7).y < 0.5) aux = float(mj);
      if (mat == M_SALT && (mj == M_WATER) && h1(fi + float(uStep)) < 0.004) newMat = M_BRINE;
      if (mat == M_FIRE && (mj == M_WATER || mj == M_BRINE || mj == M_SNOW || mj == M_ICE)) newMat = M_STEAM;
      vec4 n10 = MT(mj, 10), n11 = MT(mj, 11);
      if (n10.w > 0.0 && m10.w <= 0.0 && !(wrE >= 0.3 && mj == M_EL_CL) && mat != M_SALT && mat != M_GLASS && mat != M_SHARD && !infinite && kind <= 2) { hp -= (0.08 + 6.0 / max(HD, 1.0)) * n10.w; if (hp <= 0.0 && h1(fi + 2.0) < 0.5) die = true; }
      if (m10.w > 0.0 && n10.w <= 0.0 && kj <= 2 && mj != M_GLASS && mj != M_SHARD && n0.z < 1e5) aux += 0.02;
      if (bio && n11.x > 0.0 && r < 1.4) dmg += n11.x * 0.003;
      if (wrE > 0.0 && (mj == M_WATER || mj == M_BRINE || mj == M_ICE || mj == M_SNOW || mj == M_BLOOD) && r < 1.4) { dT += wrE * 0.25; if (wrE >= 0.5 && h1(fi + float(uStep) * 0.91) < wrE * wrE * 0.004) wreact = true; }
      float wrJ = mj == M_MOLTEN && Qj.w > 0.5 && Qj.w < 999.0 ? MT(int(Qj.w + 0.5), 10).y : n10.y;
      if ((mat == M_WATER || mat == M_BRINE) && wrJ > 0.0 && r < 1.4 && h1(fi + float(uStep) * 1.7) < wrJ * 0.003) newMat = M_EL_H;
      if (wrE >= 0.3 && mj == M_EL_CL && h1(fi + float(uStep) * 0.53) < 0.03) { newMat = M_SALT; dT += 40.0; }
      if (mat == M_EL_CL && wrJ >= 0.3 && h1(fi + float(uStep) * 0.57) < 0.03) die = true;
      if (m10.w > 0.0 && wrJ >= 0.3 && mat == M_EL_CL) aux -= 0.02;
      if (mat == M_EL_O && (mj == M_FIRE || (flj & ${F_BURN}) != 0) && h1(fi + float(uStep) * 0.31) < 0.02) { newMat = M_FIRE; T = max(T, 1200.0); }
      if (mj == M_EL_O) oxNear = true;
      if (mat == M_ALUM && mj == M_MOLTEN && abs(Qj.w - float(M_EL_GA)) < 0.5 && !broken) dmg += 0.02;
      if (mat == M_WATER && mj == M_SALT && h1(fi + float(uStep) * 1.3) < 0.002) newMat = M_BRINE;
      if (mat == M_CRYO && kj <= 3) dT -= 2.0;
#endif
      // bond candidates
      if (solid && kj == 1 && (flj & ${F_BROKEN}) == 0 && !bonded && r < 1.5 && r > 0.3) {
        bool sameG = abs(Rj.x - grp) < 0.5 && grp > 0.5;
        bool fI = (fl0 & ${F_FRESH}) != 0, fJ = (flj & ${F_FRESH}) != 0;
        bool wI = (fl0 & ${F_WELD}) != 0, wJ = (flj & ${F_WELD}) != 0;
        bool uI = (fl0 & ${F_FUSE}) != 0, uJ = (flj & ${F_FUSE}) != 0;
        if ((sameG && (fI || fJ)) || (wI && wJ) || (mj == mat && (uI || uJ))) {
          int k = oct(d); if (r < g8(cdA, cdB, k)) { s8(cdA, cdB, k, r); s8(cA, cB, k, jj); }
        }
      }
    }
  }
#endif
  if (solid) for (int k = 0; k < 8; k++) {
    float ck = g8(cA, cB, k); if (ck < 0.5) continue;
    if (g8(nB0, nB1, k) < 0.5) { s8(nB0, nB1, k, ck); s8(nL0, nL1, k, g8(cdA, cdB, k)); }
  }
  if (liqN > 0.0) acc += (liqV / liqN - vel) * m4.w;
  if (kind == 3) acc += vec2(h1(fi + 11.0) - 0.5, h1(fi + 13.0) - 0.5) * 0.0006;
  if (kind >= 4) acc += vec2(h1(fi + 17.0) - 0.5, h1(fi + 19.0) - 0.5) * 0.004;
  // ---- blast field and air
  vec2 uv = pos / vec2(float(WW), float(HH));
#ifndef NO_FIELD
  if (!frozen) {
    vec4 bf = texture(uBlast, uv);
    float bl = length(bf.xy);
    if (!pinned && !fixedMat && bl > 0.0) acc += bf.xy * uBlastK / sqrt(max(mass, 0.05));
    dT += bf.z;
    if (kind <= 2 && !infinite) dmg += bl * 0.35;
    if (bf.w > 0.05 && m3.w > 0.5) elecHit = true;
    vec4 nuc = texture(uNuc, uv);
    float fer = T < m11.z ? min(m11.y, 1.0) : 0.0;
    if (fer > 0.0 && !pinned && !fixedMat) {
      float ex = 2.0 / float(WW), ey = 2.0 / float(HH);
      vec2 gB = vec2(texture(uNuc, uv + vec2(ex, 0.0)).z - texture(uNuc, uv - vec2(ex, 0.0)).z, texture(uNuc, uv + vec2(0.0, ey)).z - texture(uNuc, uv - vec2(0.0, ey)).z);
      acc += gB * uMagK * fer / max(mass, 0.5);
    }
    dT += (nuc.x * m9.y + (nuc.y + nuc.w) * (m9.z + 0.02)) * uRadHeat;
    if (bio) dmg += (nuc.x + (nuc.y + nuc.w) * 3.0) * uRadDmg;
    if (m9.w > 0.0 && nuc.y + nuc.w > 0.0 && hq(i, 17) < m9.w * (nuc.y * 0.25 + nuc.w) * uFisK) {
      fl |= ${F_DET} | ${F_FISS} | ${F_BROKEN}; aux = 1000.0 + float(mat); newMat = h1(fi + 77.0) < 0.5 ? M_EL_BA : M_EL_KR; T += 4000.0; pinned = false; fl &= ~${F_PIN};
    }
    if (mat == M_EL_CO && nuc.w > 0.0 && hq(i, 19) < nuc.w * uActK) newMat = M_EL_CO60;
    if (mat == M_EL_U && nuc.w > 0.0 && hq(i, 23) < nuc.w * uActK * 0.3) newMat = M_EL_PU;
    vec4 air = texture(uAir, uv);
    acc += (air.xy - vel) * m4.z;
    float dx = 4.0 / float(WW), dy = 4.0 / float(HH);
    float pl = texture(uAir, uv - vec2(dx, 0.0)).z, pr = texture(uAir, uv + vec2(dx, 0.0)).z;
    float pu = texture(uAir, uv - vec2(0.0, dy)).z, pd = texture(uAir, uv + vec2(0.0, dy)).z;
    if (kind >= 2) acc -= vec2(pr - pl, pd - pu) * 0.0004 / max(mass, 0.08);
    if (kind == 1 && m7.x > 0.0 && abs(air.z) > m7.x) dmg += (abs(air.z) - m7.x) * 0.3;
  }
#endif
  // ---- tools
#ifndef NO_TOOLS
  vec2 tdv = pos - uTP; float td = length(tdv); bool inT = uTRectOn == 1 ? (pos.x >= uTRect.x && pos.x < uTRect.z && pos.y >= uTRect.y && pos.y < uTRect.w) : td <= uTR;
  if (uTool != 0 && inT) {
    float f = uTF;
    if (uTool == ${T_HEAT}) dT += 5.0 * f / uSub * 3.0;
    else if (uTool == ${T_COOL}) dT -= 5.0 * f / uSub * 3.0;
    else if (uTool == ${T_SETT}) { T = uTSet; dT = 0.0; }
    else if (uTool == ${T_PIN}) { if (kind == 1) fl |= ${F_PIN}; }
    else if (uTool == ${T_UNPIN}) { if (kind == 1 && !fixedMat) fl &= ~${F_PIN}; }
    else if (uTool == ${T_PAINT}) deco = uTCol;
    else if (uTool == ${T_UNPAINT}) deco = 0.0;
    else if (uTool == ${T_ZAP}) { if (m3.w > 0.5 && elec < 0.5) elec = 20.0; }
    else if (uTool == ${T_FIRE}) { if (m2.z > 0.0 || m3.y > 0.0 || mat == M_THERMITE) T = max(T, m2.z + 50.0); }
    else if (uTool == ${T_ERASE}) die = true;
    else if (uTool == ${T_REPLACE}) { if (mat != uTMat) die = true; }
    else if (uTool == ${T_WELD}) { if (kind == 1 && !fixedMat) fl |= ${F_WELD}; }
    else if (!pinned && !fixedMat && td > 0.3) {
      vec2 n = tdv / td; float k = 0.004 * f / 5.0;
      if (uTool == ${T_ATTRACT}) acc -= n * k;
      else if (uTool == ${T_REPEL}) acc += n * k;
      else if (uTool == ${T_VORTEX}) acc += vec2(-n.y, n.x) * k * 1.5;
      else if (uTool == ${T_MIX} && kind >= 2) acc += vec2(h1(fi + 23.0) - 0.5, h1(fi + 29.0) - 0.5) * k * 6.0;
    }
  }
  if (uLaunch == 1 && abs(grp - uLGroup) < 0.5 && !fixedMat) { vel = uLVel; pinned = false; fl &= ~${F_PIN}; acc = vec2(0.0); }
  if (uLaunch == 2 && pos.x >= uLRect.x && pos.x <= uLRect.z && pos.y >= uLRect.y && pos.y <= uLRect.w && (kind == 1 || kind == 2) && !fixedMat && !infinite) {
    vel = uLVel; grp = uLNew; resetS = true; pinned = false; fl = (fl & ~${F_PIN}) | ${F_WELD}; acc = vec2(0.0);
  }
  if (uGrabIdx >= 0 && abs(grp - uGrabGroup) < 0.5 && !pinned) {
    vec2 gp = texelFetch(uP, tc(uGrabIdx), 0).xy;
    if (distance(pos, gp) < 3.5) { vec2 pull = (uGrabT - gp) * 0.004; float pl = length(pull); if (pl > 0.03) pull *= 0.03 / pl; acc += pull - vel * 0.02; }
  }
  for (int k = 0; k < 16; k++) { if (k >= uNRel) break; if (abs(grp - uRel[k]) < 0.5) { grp = uRelTo; resetS = true; } }
#endif
  // ---- move
  if (!frozen && !pinned && !fixedMat) {
    vel += acc;
    float sp = length(vel); if (sp > uVmax) vel *= uVmax / sp;
    pos += vel;
    if (pos.x < 0.5 || pos.x > float(WW) - 0.5 || pos.y < 0.5 || pos.y > float(HH) - 0.5) {
      if (uEdge == 1) die = true;
      if (pos.x < 0.5) { pos.x = 0.5; vel.x = abs(vel.x) * 0.3; }
      if (pos.x > float(WW) - 0.5) { pos.x = float(WW) - 0.5; vel.x = -abs(vel.x) * 0.3; }
      if (pos.y < 0.5) { pos.y = 0.5; vel.y = abs(vel.y) * 0.3; }
      if (pos.y > float(HH) - 0.5) { pos.y = float(HH) - 0.5; vel.y = -abs(vel.y) * 0.3; vel.x *= 0.9; }
    }
  } else if (pinned || fixedMat) vel = vec2(0.0);
  // ---- heat, state, reactions
  T += dT;
  if (m5.y > -9000.0) T = m5.y;
  T = clamp(T, -273.0, 9000.0);
  bool burning = (fl & ${F_BURN}) != 0;
  float ign = m2.z, burnT = m2.w;
#ifndef NO_STATE
  if (!frozen) {
    if (sparkNear && (ign > 0.0 || m3.y > 0.0) && m7.z < 0.5 && mat != M_EL_H) { if (m3.y > 0.0) detonate = true; else if (burnT > 0.0 || mat == M_FGAS) T = max(T, ign + 20.0); }
    if (ign > 0.0 && T > ign && !burning) {
      if (m3.y > 0.0) detonate = true;
      else if (mat == M_THERMITE) { newMat = M_MOLTEN; aux = float(M_STEEL); T = 2800.0; }
      else if (burnT > 0.0) { burning = true; fl |= ${F_BURN}; aux = burnT * 60.0 * uSub * (0.6 + h1(fi + 31.0) * 0.8); }
    }
    if (burning) {
      T = max(T, (m10.z > 0.0 ? m10.z : 750.0) + (oxNear ? 300.0 : 0.0)); aux -= oxNear ? 3.0 : 1.0;
      if (kind == 1 && h1(fi + float(uStep) * 0.37) < 0.002) { fl |= ${F_BROKEN}; }
      if (aux <= 0.0) { newMat = (burnT < 1.0 || h1(fi + 41.0) < 0.6) ? M_FIRE : M_SMOKE; aux = newMat == M_FIRE ? (8.0 + h1(fi) * 16.0) * uSub : (40.0 + h1(fi) * 80.0) * uSub; fl &= ~${F_BURN}; }
    }
    if (mat == M_FIRE) { T = max(T, 700.0); aux -= 1.0; if (aux <= 0.0) { newMat = M_SMOKE; aux = (40.0 + h1(fi + 3.0) * 100.0) * uSub; } }
    else if (mat == M_SMOKE) { aux -= 1.0; if (aux <= 0.0) die = true; }
    else if (mat == M_WATER) { if (T < 0.0) newMat = M_ICE; else if (T > 100.0) newMat = M_STEAM; }
    else if (mat == M_BLOOD) { if (T < -2.0) newMat = M_ICE; else if (T > 100.0) newMat = M_STEAM; }
    else if (mat == M_ICE) { if (T > 0.0) newMat = M_WATER; }
    else if (mat == M_SNOW) { if (T > 2.0) newMat = M_WATER; }
    else if (mat == M_BRINE) { if (T < -20.0) newMat = M_ICE; else if (T > 102.0) newMat = h1(fi) < 0.3 ? M_SALT : M_STEAM; if (elec >= 16.5 && h1(fi + float(uStep)) < 0.004) newMat = M_FGAS; }
    else if (mat == M_CRYO) { if (T > -185.0 && h1(fi + float(uStep)) < 0.004) die = true; }
    else if (mat == M_STEAM) { if (T < 95.0 && h1(fi + float(uStep) * 0.7) < 0.003) newMat = M_WATER; }
    else if (mat == M_SAND) { if (T > 1600.0) { newMat = M_MOLTEN; aux = float(M_GLASS); } }
    else if (mat == M_MOLTEN) {
      int o = int(aux + 0.5); if (o <= 0) o = M_STONE; int ok = int(MT(o, 0).x + 0.5); float mt = MT(o, 2).x; float bp = MT(o, 10).x;
      if (ok == 4) { if (T > bp + 2.0) newMat = o; }
      else if (bp != 0.0 && T > bp) { newMat = M_VAPOR; aux = float(o); }
      else if (ok == 3) newMat = o;
      else { if (mt < 1.0) mt = 1100.0; if (T < mt - 60.0) { newMat = o; if (ok == 1) { fl |= ${F_FUSE}; grp = 0.0; } } }
    }
    else if (mat == M_VAPOR) {
      int o = int(aux + 0.5); if (o <= 0) die = true; else { float bp = MT(o, 10).x; if (T < bp - 20.0) { if (int(MT(o, 0).x + 0.5) == 3) newMat = o; else { newMat = M_MOLTEN; aux = float(o); } } }
    }
    if (newMat < 0 && m10.w > 0.0 && mat != M_MOLTEN && mat != M_VAPOR && aux > 6.0) die = true;
    if (newMat < 0 && m10.x != 0.0) {
      if (kind == 3 && mat != M_MOLTEN && T > m10.x) { newMat = M_VAPOR; aux = float(mat); }
      else if (kind == 4 && mat != M_VAPOR && T < m10.x - 2.0) { newMat = M_MOLTEN; aux = float(mat); }
      else if (kind <= 2 && m2.x <= 0.0 && T > m10.x) { newMat = M_VAPOR; aux = float(mat); }
    }
    if (newMat < 0 && m8.x > 0.0 && hq(i, 11) < 0.001 && hq(i, 13) < m8.x * 1000.0) { newMat = int(m8.y + 0.5); T += 40.0; }
    T += m8.z;
    if (wreact && newMat < 0) { fl |= ${F_DET}; aux = 1000.0 + float(baseMat); newMat = M_FIRE; T = max(T, 900.0); }
    if (newMat < 0 && m2.x > 0.0 && T > m2.x && mat != M_MOLTEN) { newMat = M_MOLTEN; aux = m2.y > 0.5 ? m2.y : float(mat); }
    if (mat == M_CELL && (uStep % 32) == 0) elec = 20.0;
    if (m3.w > 0.5) {
      if (elec >= 16.5) T += m4.x;
      if (elec < 0.5 && elecHit) elec = 20.0;
      else if (elec > 0.5 && mat != M_CELL) { elec -= 1.0; if (abs(elec - 16.0) < 0.5) elec = 6.0; }
      else if (mat == M_CELL && elec > 0.5) { elec -= 1.0; if (abs(elec - 16.0) < 0.5) elec = 6.0; }
    } else elec = 0.0;
    // damage
    if (!infinite) {
      hp -= dmg;
      if (hp <= 0.0) {
        if (m3.y > 0.0 && (m7.z < 0.5 || cdmg > 0.0)) detonate = true;
        else if (kind == 1 && !broken) { fl |= ${F_BROKEN}; fl &= ~${F_PIN}; pinned = false; int deb = int(m5.z + 0.5); if (deb > 0 && (deb != M_BLOOD || h1(fi + 57.0) < 0.35)) newMat = deb; hp = 0.0; }
      }
    }
    if (m7.z > 0.5 && cdmg > 4.0) detonate = true; // impact-armed (reactive tiles)
  }
#endif
  // ---- detonation: the particle itself turns into hot gas, a fragment, or a jet particle
#ifndef NO_DET
  if (detonate && m3.y > 0.0 && !die) {
    int k = int(m3.z + 0.5);
    vec2 so = length(sameOff) > 0.05 ? normalize(sameOff) : vec2(0.0, 1.0);
    fl |= ${F_DET}; aux = 1000.0 + float(mat); fl &= ~(${F_BURN} | ${F_PIN});
    if (k == 1) { newMat = M_STEEL; fl |= ${F_BROKEN}; vec2 dd = normalize(-so + vec2(h1(fi + 5.0) - 0.5, h1(fi + 6.0) - 0.5) * 0.9); vel = dd * uVmax * 0.9; T = 400.0; }
    else if (k == 4) { newMat = M_COPPER; fl |= ${F_BROKEN}; vec2 dir = length(vel) > 0.03 ? normalize(vel) : (length(tgtOff) > 0.05 ? normalize(tgtOff) : -so); vel = dir * uVmax; T = 500.0; pinned = false; fl &= ~${F_PIN}; }
    else if (k == 2) { newMat = M_SMOKE; T = -220.0; vel += -so * 0.1; }
    else if (k == 3) { newMat = M_SMOKE; T = 60.0; }
    else { newMat = M_FIRE; T = 2600.0; vel += -so * 0.15; }
  }
#endif
  // ---- write
  if (newMat >= 0 && newMat != mat) {
    if (newMat != M_MOLTEN && newMat != M_VAPOR && (fl & ${F_DET}) == 0) aux = (newMat == M_FIRE || newMat == M_SMOKE) ? aux : 0.0;
    hp = MT(newMat, 0).z;
    int nk = int(MT(newMat, 0).x + 0.5);
    if (nk != 1) fl &= ~(${F_PIN} | ${F_BROKEN});
    if (nk == 1 && kind != 1 && (fl & ${F_BROKEN}) == 0) fl |= ${F_FUSE};
    if ((fl & ${F_DET}) != 0 && (newMat == M_STEEL || newMat == M_COPPER)) hp = MT(newMat, 0).z;
    mat = newMat;
  }
  if (die) { oP = vec4(pos, 0.0, 0.0); oQ = vec4(0.0); oR = vec4(0.0); oB0 = vec4(0.0); oB1 = vec4(0.0); oL0 = vec4(0.0); oL1 = vec4(0.0); oS = vec4(0.0); return; }
  vec2 dpo = dpN > 0.0 ? dpSum / dpN : vec2(0.0);
  oS = vec4(resetS ? pos : S.xy, dpo);
  oP = vec4(pos, vel); oQ = vec4(float(mat), T, hp, aux); oR = vec4(grp, float(fl), elec, deco);
  bool keepBonds = int(MT(mat, 0).x + 0.5) == 1 && (fl & ${F_BROKEN}) == 0;
  if (keepBonds) { oB0 = nB0; oB1 = nB1; oL0 = nL0; oL1 = nL1; } else { oB0 = vec4(0.0); oB1 = vec4(0.0); oL0 = vec4(0.0); oL1 = vec4(0.0); }
}`;

// --- splats: blast impulses (mode 0), blast pressure into air (1), devices into air (2), one tool/boom point (3, 4)
// --- bond projection: a few position-based passes per substep make bonded bodies far stiffer than springs alone
const FS_BOND = HEAD + `
uniform sampler2D uP, uQ, uR, uB0, uB1, uL0, uL1; uniform float uOmega, uVelK;
out vec4 o;
void main() {
  ivec2 me = ivec2(gl_FragCoord.xy); vec4 P = texelFetch(uP, me, 0);
  vec4 Q = texelFetch(uQ, me, 0); int mat = int(Q.x + 0.5); if (mat == 0) { o = P; return; }
  vec4 R = texelFetch(uR, me, 0); int fl = int(R.y + 0.5);
  vec4 m0 = MT(mat, 0);
  if (int(m0.x + 0.5) != 1 || (fl & (${F_BROKEN} | ${F_PIN})) != 0 || MT(mat, 7).y > 0.5 || m0.z > 1e5) { o = P; return; }
  vec4 B0 = texelFetch(uB0, me, 0), B1 = texelFetch(uB1, me, 0), L0 = texelFetch(uL0, me, 0), L1 = texelFetch(uL1, me, 0);
  float wi = 1.0 / m0.y; vec2 corr = vec2(0.0);
  for (int k = 0; k < 8; k++) {
    float jf = k < 4 ? B0[k] : B1[k - 4]; if (jf < 0.5) continue;
    float rest = k < 4 ? L0[k] : L1[k - 4];
    int j = int(jf + 0.5) - 1; ivec2 tj = tc(j);
    vec4 Qj = texelFetch(uQ, tj, 0); int mj = int(Qj.x + 0.5); if (mj == 0) continue;
    vec4 Rj = texelFetch(uR, tj, 0); int flj = int(Rj.y + 0.5); vec4 n0 = MT(mj, 0);
    if (int(n0.x + 0.5) != 1 || (flj & ${F_BROKEN}) != 0) continue;
    float wj = ((flj & ${F_PIN}) != 0 || MT(mj, 7).y > 0.5 || n0.z > 1e5) ? 0.0 : 1.0 / n0.y;
    vec2 d = texelFetch(uP, tj, 0).xy - P.xy; float r = length(d); if (r < 1e-4) continue;
    float C = r - rest; if (abs(C) > rest * 0.6) continue;
    corr += d / r * C * wi / (wi + wj);
  }
  vec2 dx = corr * uOmega; float l = length(dx); if (l > 0.2) dx *= 0.2 / l;
  o = vec4(P.xy + dx, P.zw + dx * uVelK);
}`;
// --- rigid shape matching: per-group sums (additive points), then every solid particle is pulled to its body's best-fit pose
const VS_GSUM = HEAD + `
uniform sampler2D uP, uQ, uR, uS, uGS0, uGS1; uniform int uPass;
flat out vec4 v0; flat out vec4 v1; flat out vec4 v2;
void main() {
  gl_PointSize = 1.0; gl_Position = vec4(2.0, 2.0, 2.0, 1.0); v0 = vec4(0.0); v1 = vec4(0.0); v2 = vec4(0.0);
  ivec2 t = tc(gl_VertexID);
  vec4 Q = texelFetch(uQ, t, 0); int mat = int(Q.x + 0.5); if (mat == 0) return;
  vec4 R = texelFetch(uR, t, 0); int fl = int(R.y + 0.5); if (R.x < 0.5 || (fl & ${F_BROKEN}) != 0) return;
  vec4 m0 = MT(mat, 0); if (int(m0.x + 0.5) != 1) return;
  bool pin = (fl & ${F_PIN}) != 0 || MT(mat, 7).y > 0.5;
  float m = pin ? 400.0 : m0.y;
  vec4 Pp = texelFetch(uP, t, 0); vec2 x = Pp.xy, v = pin ? vec2(0.0) : Pp.zw; vec2 r = texelFetch(uS, t, 0).xy;
  int g = int(R.x + 0.5) % (${GSW} * ${GSW}); ivec2 gt = ivec2(g % ${GSW}, g / ${GSW});
  vec2 at = (vec2(gt) + 0.5) / float(${GSW});
  gl_Position = vec4(at * 2.0 - 1.0, 0.0, 1.0);
  vec2 u = x - r;
  if (uPass == 0) { v0 = vec4(m, m * u.x, m * u.y, m * dot(r, r)); v1 = vec4(m * r.x, m * r.y, pin ? 1.0 : 0.0, m * v.x); vec2 dp = texelFetch(uS, t, 0).zw; v2 = vec4(m * v.y, dp, dot(dp, dp) > 0.0 ? 1.0 : 0.0); }
  else {
    vec4 s0 = texelFetch(uGS0, gt, 0), s1 = texelFetch(uGS1, gt, 0);
    vec2 ub = s0.yz / s0.x, rb = s1.xy / s0.x; vec2 q = r - rb, p = q + (u - ub);
    v0 = vec4(m * p.x * q.x, m * p.x * q.y, m * p.y * q.x, m * p.y * q.y);
    vec2 dp = texelFetch(uS, t, 0).zw;
    v1 = vec4(m * (p.x * v.y - p.y * v.x), m * dot(p, p), p.x * dp.y - p.y * dp.x, 0.0);
  }
}`;
const FS_GSUM = `#version 300 es
precision highp float;
flat in vec4 v0; flat in vec4 v1; flat in vec4 v2;
layout(location = 0) out vec4 o0; layout(location = 1) out vec4 o1; layout(location = 2) out vec4 o2;
void main() { o0 = v0; o1 = v1; o2 = v2; }`;
const FS_GSUM2 = `#version 300 es
precision highp float;
flat in vec4 v0; flat in vec4 v1; flat in vec4 v2;
layout(location = 0) out vec4 o0; layout(location = 1) out vec4 o1;
void main() { o0 = v0; o1 = v1; }`;
const FS_SHAPE = HEAD + `
uniform sampler2D uP, uQ, uR, uB0, uB1, uL0, uL1, uS, uGS0, uGS1, uGS2, uGS3, uGS4, uRelab; uniform float uVelK, uSleep; uniform int uRelabOn;
layout(location = 0) out vec4 oP; layout(location = 1) out vec4 oQ; layout(location = 2) out vec4 oR;
layout(location = 3) out vec4 oB0; layout(location = 4) out vec4 oB1; layout(location = 5) out vec4 oL0; layout(location = 6) out vec4 oL1; layout(location = 7) out vec4 oS;
void main() {
  ivec2 me = ivec2(gl_FragCoord.xy);
  vec4 P = texelFetch(uP, me, 0), Q = texelFetch(uQ, me, 0), R = texelFetch(uR, me, 0), S = texelFetch(uS, me, 0);
  oQ = Q; oB0 = texelFetch(uB0, me, 0); oB1 = texelFetch(uB1, me, 0); oL0 = texelFetch(uL0, me, 0); oL1 = texelFetch(uL1, me, 0);
  oP = P; oR = R; oS = S;
  int mat = int(Q.x + 0.5); if (mat == 0) return;
  if (uRelabOn == 1) { vec4 rl = texelFetch(uRelab, me, 0); if (rl.x > 0.5 && abs(R.x - rl.x) < 0.5) { oR.x = rl.y; oS = vec4(P.xy, 0.0, 0.0); return; } }
  int fl = int(R.y + 0.5); if (R.x < 0.5 || (fl & ${F_BROKEN}) != 0) return;
  vec4 m0 = MT(mat, 0); if (int(m0.x + 0.5) != 1) return;
  if ((fl & ${F_PIN}) != 0 || MT(mat, 7).y > 0.5 || m0.z > 1e5) return;
  int g = int(R.x + 0.5) % (${GSW} * ${GSW}); ivec2 gt = ivec2(g % ${GSW}, g / ${GSW});
  vec4 s0 = texelFetch(uGS0, gt, 0), s1 = texelFetch(uGS1, gt, 0), s2 = texelFetch(uGS3, gt, 0), s4 = texelFetch(uGS4, gt, 0); vec4 s2b = texelFetch(uGS2, gt, 0); float mvy = s2b.x; float nC = max(s2b.w, 1.0);
  float M = s0.x; if (M < m0.y * 1.5) return;
  vec2 ub = s0.yz / M, rb = s1.xy / M; vec2 c = rb + ub;
  float a00 = s2.x, a01 = s2.y, a10 = s2.z, a11 = s2.w;
  float th = atan(a10 - a01, a00 + a11); float cs = cos(th), sn = sin(th);
  vec2 q = S.xy - rb; vec2 Rq = vec2(cs * q.x - sn * q.y, sn * q.x + cs * q.y); vec2 gp = c + Rq;
  vec2 dev = (S.xy - P.xy) + ub + (Rq - q); float d = length(dev);
  vec4 m1 = MT(mat, 1), m5 = MT(mat, 5);
  float brk = m0.w * 0.6, yl = m1.x * 0.6;
  if (d > brk) { oR.y = float(fl | ${F_BROKEN}); return; }
  if (yl > 0.0 && d > yl) {
    vec2 back = q + (P.xy - S.xy) - ub; vec2 rc = rb + vec2(cs * back.x + sn * back.y, -sn * back.x + cs * back.y);
    float k = 1.0 - yl / d; oS.xy = S.xy + (rc - S.xy) * k; dev *= yl / d;
  }
  float a = clamp(m5.w, 0.05, 1.0) * 0.9;
  vec2 V = (vec2(s1.w, mvy) + s2b.yz / nC) / M; float w = s4.y > 1e-4 ? (s4.x + s4.z / nC) / s4.y : 0.0; vec2 pr = Rq;
  if (s2b.w > 0.5 && uSleep > 0.0) { float rg = sqrt(max(s4.y, 0.0) / M); float sl = length(V) + abs(w) * rg; float k = smoothstep(uSleep, uSleep * 0.3, sl) * 0.6; V *= 1.0 - k; w *= 1.0 - k; }
  vec2 vr = V + w * vec2(-pr.y, pr.x);
  vec2 nv = mix(P.zw, vr, a); float sp = length(nv); if (sp > 0.5) nv *= 0.5 / sp;
  oP = vec4(P.xy + dev * a, nv + dev * a * uVelK);
}`;
const VS_SPLAT = HEAD + `
uniform sampler2D uP, uQ, uR; uniform int uMode; uniform float uRes, uBR; uniform vec4 uPt; uniform vec4 uPtPow;
flat out vec4 vPow; flat out float vMode;
void main() {
  gl_PointSize = 1.0; gl_Position = vec4(2.0, 2.0, 2.0, 1.0); vPow = vec4(0.0); vMode = 0.0;
  vec2 at; float rad = 0.0; vec4 pw = vec4(0.0);
  if (uMode >= 3) { at = uPt.xy; rad = uPt.z; pw = uPtPow; vMode = uPt.w; }
  else {
    int i = gl_VertexID; ivec2 t = tc(i);
    vec4 Q = texelFetch(uQ, t, 0); int mat = int(Q.x + 0.5); if (mat == 0) return;
    vec4 R = texelFetch(uR, t, 0); int fl = int(R.y + 0.5);
    at = texelFetch(uP, t, 0).xy;
    if (uMode <= 1) {
      if ((fl & ${F_DET}) == 0) return;
      int om = int(Q.w - 1000.0 + 0.5); if (om < 1 || om > 120) return;
      vec4 m3 = MT(om, 3); if (m3.y <= 0.0) { float w = MT(om, 10).y; m3 = MT(om, 9).w > 0.0 ? vec4(3.0, 22.0, 0.0, 0.0) : vec4(2.0 + w * 2.0, w * 25.0, 0.0, 0.0); } int k = int(m3.z + 0.5);
      rad = m3.x * (k == 4 ? 0.6 : 1.0) * uBR; float P = m3.y * (k == 4 ? 0.5 : 1.0);
      if (uMode == 0) pw = vec4(P, k == 2 ? -P * 0.9 : (k == 3 ? 0.0 : P * 0.55), k == 3 ? 1.0 : 0.0, 0.0);
      else { pw = vec4(0.0, 0.0, P * 0.08, 0.0); rad *= 1.4; }
      vMode = 0.0;
    } else {
      if (mat == M_PUMP || mat == M_SUCK) { rad = 3.0; pw = vec4(0.0, 0.0, (mat == M_PUMP ? 0.06 : -0.06) * Q.w, 0.0); vMode = 1.0; }
      else if (mat == M_FAN) { int dd = int(mod(Q.w, 10.0) + 0.5); float st = floor(Q.w / 10.0); vec2 dir = dd == 0 ? vec2(1.0, 0.0) : dd == 1 ? vec2(0.0, 1.0) : dd == 2 ? vec2(-1.0, 0.0) : vec2(0.0, -1.0); rad = 2.0; pw = vec4(dir * 0.004 * st, 0.0, 0.0); vMode = 1.0; }
      else return;
    }
  }
  gl_Position = vec4(at.x / float(WW) * 2.0 - 1.0, at.y / float(HH) * 2.0 - 1.0, 0.0, 1.0);
  gl_PointSize = max(1.0, 2.0 * rad / uRes + 1.0);
  vPow = pw;
}`;
const FS_SPLAT = `#version 300 es
precision highp float; precision highp int;
flat in vec4 vPow; flat in float vMode; uniform int uMode; out vec4 o;
void main() {
  vec2 d = gl_PointCoord * 2.0 - 1.0; d.y = -d.y; float l = length(d); if (l > 1.0) discard; float f = 1.0 - l;
  if (vMode > 0.5) { o = vec4(vPow.xy * f, vPow.z * f, 0.0); return; }
  vec2 dir = l > 1e-3 ? d / l : vec2(0.0);
  if (uMode == 0 || uMode == 3) o = vec4(dir * vPow.x * f, vPow.y * f, vPow.z * f);
  else o = vec4(dir * vPow.z * 0.3 * f, vPow.z * f, 0.0);
}`;

// --- coarse air: velocity (xy) and pressure (z), updated once a frame
const FS_AIR1 = `#version 300 es
precision highp float; precision highp int; precision highp sampler2D;
uniform sampler2D uA, uS; out vec4 o;
void main() {
  ivec2 c = ivec2(gl_FragCoord.xy); ivec2 sz = textureSize(uA, 0);
  vec4 a = texelFetch(uA, c, 0) + texelFetch(uS, c, 0);
  vec4 l = texelFetch(uA, clamp(c - ivec2(1, 0), ivec2(0), sz - 1), 0), r = texelFetch(uA, clamp(c + ivec2(1, 0), ivec2(0), sz - 1), 0);
  vec4 u = texelFetch(uA, clamp(c - ivec2(0, 1), ivec2(0), sz - 1), 0), d = texelFetch(uA, clamp(c + ivec2(0, 1), ivec2(0), sz - 1), 0);
  vec2 v = a.xy - vec2(r.z - l.z, d.z - u.z) * 0.05;
  float p = a.z - ((r.x - l.x) + (d.y - u.y)) * 0.5;
  p = mix(p, (l.z + r.z + u.z + d.z) * 0.25, 0.08);
  o = vec4(v * 0.995, p * 0.993, 0.0);
}`;
const FS_AIR2 = `#version 300 es
precision highp float; precision highp int; precision highp sampler2D;
uniform sampler2D uA; out vec4 o;
void main() {
  vec2 sz = vec2(textureSize(uA, 0)); vec2 p = gl_FragCoord.xy;
  vec4 a = texture(uA, p / sz);
  vec4 b = texture(uA, (p - a.xy * 4.0) / sz);
  o = vec4(b.xy, a.z, 0.0);
}`;

// --- drawing
const VS_DRAW = HEAD + `
uniform sampler2D uP, uQ, uR, uNuc; uniform int uView; uniform float uPS, uTime;
flat out vec4 vCol;
float hh(float a) { return fract(sin(a * 91.345) * 47453.5453); }
vec3 heatCol(float t) {
  float x = clamp((t + 60.0) / 2000.0, 0.0, 1.0);
  vec3 c = mix(vec3(0.05, 0.1, 0.55), vec3(0.1, 0.65, 0.9), smoothstep(0.0, 0.06, x));
  c = mix(c, vec3(0.2, 0.75, 0.3), smoothstep(0.03, 0.15, x));
  c = mix(c, vec3(0.95, 0.85, 0.2), smoothstep(0.12, 0.35, x));
  c = mix(c, vec3(0.95, 0.35, 0.1), smoothstep(0.3, 0.6, x));
  return mix(c, vec3(1.0), smoothstep(0.6, 1.0, x));
}
void main() {
  int i = gl_VertexID; ivec2 t = tc(i);
  vec4 Q = texelFetch(uQ, t, 0); int mat = int(Q.x + 0.5);
  gl_PointSize = uPS;
  if (mat == 0) { gl_Position = vec4(2.0, 2.0, 2.0, 1.0); vCol = vec4(0.0); return; }
  vec4 P = texelFetch(uP, t, 0), R = texelFetch(uR, t, 0);
  int fl = int(R.y + 0.5); int kind = int(MT(mat, 0).x + 0.5);
  vec4 m6 = MT(mat, 6);
  float sh = (hh(float(i)) - 0.5) * m6.w * 2.0 / 255.0;
  vec3 col = m6.rgb / 255.0 + sh;
  if (mat == M_MOLTEN) { int o = int(Q.w + 0.5); if (o <= 0) o = M_STONE; float g = clamp((Q.y - 600.0) / 1600.0, 0.0, 1.0); col = mix(vec3(0.55, 0.12, 0.05), vec3(1.0, 0.75, 0.25), g) + sh; if (Q.y < 550.0) col = MT(o, 6).rgb / 255.0 * 1.1 + 0.06 + sh; }
  if (mat == M_VAPOR) { int o = int(Q.w + 0.5); if (o > 0) col = mix(MT(o, 6).rgb / 255.0, vec3(1.0), 0.25); }
  if (mat >= M_SKIN && mat <= M_BRAIN) col *= 0.5 + 0.5 * clamp(Q.z / max(MT(mat, 0).z, 1.0), 0.0, 1.0);
  if (R.w > 0.5) { float d = R.w; col = vec3(mod(d, 256.0), mod(floor(d / 256.0), 256.0), floor(d / 65536.0)) / 255.0; }
  if ((fl & ${F_BROKEN}) != 0) col *= 0.8;
  float a = 1.0;
  if (kind == 4) a = mat == M_SMOKE ? clamp(Q.w / 250.0, 0.15, 0.55) : 0.5;
  if (mat == M_FIRE) { col = mix(vec3(1.0, 0.85, 0.3), vec3(0.9, 0.25, 0.05), hh(float(i) + Q.w)); a = 0.9; }
  if ((fl & ${F_BURN}) != 0) col = mix(col, vec3(1.0, 0.45 + 0.3 * hh(float(i) + Q.w), 0.1), 0.6);
  if (kind <= 3 && Q.y > 480.0 && mat != M_MOLTEN && mat != M_HEATER) col = mix(col, vec3(1.0, 0.45, 0.12), clamp((Q.y - 480.0) / 900.0, 0.0, 0.85));
  if (kind == 4 && MT(mat, 3).w > 0.5 && mat != M_VAPOR) { if (R.z > 0.5) { col = min(m6.rgb / 255.0 * 1.5 + 0.15, vec3(1.0)); a = 0.95; } else a = 0.3; }
  else if (R.z >= 16.5) col = mix(col, vec3(0.75, 0.9, 1.0), 0.75);
  float gm = MT(mat, 8).w; if (gm >= 0.25) col = mix(col, vec3(0.55, 1.0, 0.75), 0.25 + 0.15 * sin(uTime * 3.0 + hh(float(i)) * 6.28));
  vec4 nf = texture(uNuc, P.xy / vec2(float(WW), float(HH)));
  if ((mat == M_WATER || mat == M_BRINE || mat == M_ICE) && nf.x + nf.y + nf.w > 0.6) col = mix(col, vec3(0.35, 0.6, 1.0), clamp((nf.x + nf.y + nf.w - 0.6) * 0.5, 0.0, 0.8));
  if ((fl & ${F_PIN}) != 0 && kind == 1 && MT(mat, 7).y < 0.5 && MT(mat, 0).z < 1e5) col *= 0.88;
  if (uView == 4) { col = heatCol(Q.y); a = kind >= 4 ? 0.4 : 1.0; }
  else if (uView == 2 || uView == 3 || uView == 5) col *= 0.5;
  gl_Position = vec4(P.x / float(WW) * 2.0 - 1.0, 1.0 - P.y / float(HH) * 2.0, 0.0, 1.0);
  vCol = vec4(col, a);
}`;
const FS_DRAW = `#version 300 es
precision highp float; precision highp int; flat in vec4 vCol; out vec4 o; void main() { o = vCol; }`;
const FS_BG = `#version 300 es
precision highp float; precision highp int; precision highp sampler2D;
uniform sampler2D uA, uNuc; uniform int uView; uniform int uGrid; uniform vec2 uCanvas; out vec4 o;
void main() {
  vec2 p = gl_FragCoord.xy / uCanvas; vec2 w = vec2(p.x, 1.0 - p.y);
  vec3 c = vec3(0.027, 0.035, 0.047);
  vec2 cell = w * vec2(${W}.0, ${H}.0);
  if (uGrid == 1) { vec2 g = abs(fract(cell / 16.0) - 0.5); if (min(g.x, g.y) > 0.49) c = vec3(0.06, 0.075, 0.095); }
  vec4 a = texture(uA, w);
  if (uView == 2) { float pr = clamp(a.z / 6.0, -1.0, 1.0); c = mix(c, pr > 0.0 ? vec3(0.75, 0.18, 0.12) : vec3(0.15, 0.3, 0.85), abs(pr)); }
  if (uView == 3) { float s = clamp(length(a.xy) * 6.0, 0.0, 1.0); float an = atan(a.y, a.x); c = mix(c, 0.5 + 0.5 * cos(vec3(0.0, 2.1, 4.2) + an), s * 0.8); }
  if (uView == 5) { vec4 n = texture(uNuc, w); c += vec3(0.55, 0.9, 0.15) * clamp(n.x * 0.8, 0.0, 1.0) + vec3(0.8, 0.2, 0.9) * clamp((n.y + n.w) * 0.8, 0.0, 1.0) + vec3(0.15, 0.35, 0.95) * clamp(abs(n.z) * 1.5, 0.0, 1.0); }
  o = vec4(c, 1.0);
}`;

// --- writing new particles into free slots
const VS_SPAWN = `#version 300 es
in float aSlot; in vec4 aP; in vec4 aQ; in vec4 aR;
flat out vec4 vP; flat out vec4 vQ; flat out vec4 vR;
void main() {
  int s = int(aSlot + 0.5); vec2 tx = (vec2(float(s % ${PW}), float(s / ${PW})) + 0.5) / vec2(${PW}.0, ${PH}.0);
  gl_Position = vec4(tx * 2.0 - 1.0, 0.0, 1.0); gl_PointSize = 1.0;
  vP = aP; vQ = aQ; vR = aR;
}`;
const FS_SPAWN = `#version 300 es
precision highp float; precision highp int;
flat in vec4 vP; flat in vec4 vQ; flat in vec4 vR;
layout(location = 0) out vec4 oP; layout(location = 1) out vec4 oQ; layout(location = 2) out vec4 oR;
layout(location = 3) out vec4 oB0; layout(location = 4) out vec4 oB1; layout(location = 5) out vec4 oL0; layout(location = 6) out vec4 oL1; layout(location = 7) out vec4 oS;
void main() { oP = vP; oQ = vQ; oR = vR; oB0 = vec4(0.0); oB1 = vec4(0.0); oL0 = vec4(0.0); oL1 = vec4(0.0); oS = vec4(vP.xy, 0.0, 0.0); }`;
// --- the three bin layers packed into one texture (frees texture units for the physics pass)
const FS_GMERGE = `#version 300 es
precision highp float; precision highp int; precision highp sampler2D;
uniform sampler2D uG0, uG1, uG2; out vec4 o;
void main() { ivec2 c = ivec2(gl_FragCoord.xy); o = vec4(texelFetch(uG0, c, 0).x, texelFetch(uG1, c, 0).x, texelFetch(uG2, c, 0).x, 0.0); }`;
// --- radiation / neutron / magnetic field: particles splat sources (target 0) and absorbers (target 1) into coarse cells
const VS_NSPLAT = HEAD + `
uniform sampler2D uP, uQ, uR;
flat out vec4 vS; flat out vec4 vA;
void main() {
  gl_PointSize = 1.0; gl_Position = vec4(2.0, 2.0, 2.0, 1.0); vS = vec4(0.0); vA = vec4(0.0);
  ivec2 t = tc(gl_VertexID); vec4 Q = texelFetch(uQ, t, 0); int mat = int(Q.x + 0.5); if (mat == 0) return;
  vec4 R = texelFetch(uR, t, 0); int fl = int(R.y + 0.5); vec4 P = texelFetch(uP, t, 0);
  vec4 m8 = MT(mat, 8), m9 = MT(mat, 9), m11 = MT(mat, 11);
  bool fis = (fl & ${F_FISS}) != 0;
  float fer = Q.y < m11.z ? m11.y : 0.0;
  float mag = fer >= 2.0 ? fer - 2.0 : (fer > 0.0 && R.z > 0.5 ? fer * 0.6 : 0.0);
  vS = vec4(m8.w + (fis ? 6.0 : 0.0), m9.x + (fis ? 16.0 : 0.0), mag, 0.0) / 16.0;
  vA = vec4(m9.y, m9.z, m11.w, 0.0) / 16.0;
  if (dot(vS, vec4(1.0)) + dot(vA, vec4(1.0)) <= 0.0) return;
  gl_Position = vec4(P.x / float(WW) * 2.0 - 1.0, P.y / float(HH) * 2.0 - 1.0, 0.0, 1.0);
}`;
const FS_NSPLAT = `#version 300 es
precision highp float;
flat in vec4 vS; flat in vec4 vA; layout(location = 0) out vec4 o0; layout(location = 1) out vec4 o1;
void main() { o0 = vS; o1 = vA; }`;
const FS_NUC = `#version 300 es
precision highp float; precision highp int; precision highp sampler2D;
uniform sampler2D uF, uSrc, uAbs; uniform float uAG, uAN; out vec4 o;
vec4 at(ivec2 c, ivec2 sz) { if (c.x < 0 || c.y < 0 || c.x >= sz.x || c.y >= sz.y) return vec4(0.0); return texelFetch(uF, c, 0); }
void main() {
  ivec2 c = ivec2(gl_FragCoord.xy); ivec2 sz = textureSize(uF, 0);
  vec4 avg = (at(c + ivec2(1, 0), sz) + at(c - ivec2(1, 0), sz) + at(c + ivec2(0, 1), sz) + at(c - ivec2(0, 1), sz)) * 0.25;
  vec4 a = texelFetch(uAbs, c, 0), s = texelFetch(uSrc, c, 0);
  float fast = avg.y * 0.97 * exp(-a.y * uAN * 0.15); float cv = clamp(a.z * 1.5, 0.0, 0.85);
  o = vec4(s.x + avg.x * 0.99 * exp(-a.x * uAG), s.y + fast * (1.0 - cv), s.z + avg.z * 0.96, (avg.w * 0.985 + fast * cv) * exp(-a.y * uAN));
}`;
