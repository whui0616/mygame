
// ───────────────────────── GL engine ─────────────────────────
const cv = document.getElementById('cv');
const gl = cv.getContext('webgl2', { antialias: false, alpha: false, preserveDrawingBuffer: false, powerPreference: 'high-performance' });
const glOK = !!gl && !!gl.getExtension('EXT_color_buffer_float');
if (!glOK) {
  document.getElementById('hint').innerHTML = !gl ? '<b>브라우저가 이 페이지의 GPU 사용을 막았어요.</b> GPU가 몇 번 멈추면 크롬이 그 사이트의 WebGL을 잠시 막아요. 크롬 창을 전부 닫았다가 다시 열면 풀려요.' + (() => { try { const d = JSON.parse(localStorage.getItem('shardlab.diag4') || 'null'); const bz = JSON.parse(localStorage.getItem('shardlab.bisect1') || 'null'); if (window.__BISECT && bz) return '<pre style="white-space:pre-wrap;user-select:text">진단 모드: 크롬을 완전히 껐다 켜고 이 파일을 다시 열면 이어서 시험해요.\n\n' + bz.res.join('\n').replace(/[<&]/g, '') + '</pre>'; return d && d.hist ? '<pre style="white-space:pre-wrap;user-select:text">' + (d.next != null ? '크롬을 완전히 껐다 켠 뒤 이 파일을 다시 열면 다음 단계(' + d.next + '/2)부터 이어서 시험해요.\n\n' : '') + '지난 기록 (복사해서 보내 주세요):\n' + d.hist.join('\n').replace(/[<&]/g, '') + '</pre>' : ''; } catch (e) { return ''; } })() : '<b>이 브라우저에서는 GPU 계산(WebGL2 부동소수점 렌더링)을 쓸 수 없어요.</b> 최신 Chrome, Edge, Firefox, Safari에서 열어 주세요.';
  throw new Error('webgl2 float unavailable');
}
gl.getExtension('OES_texture_float_linear');
let ctxLostAt = 0;
cv.addEventListener('webglcontextlost', e => { e.preventDefault(); if (!ctxLostAt) ctxLostAt = performance.now(); if (window.__labReady) window.__labErr && window.__labErr('GPU 연결이 끊겼어요 (webglcontextlost). 셰이더가 너무 오래 걸렸거나 GPU 드라이버가 재시작됐을 수 있어요.'); });
const SUB_DEFAULT = 48;
const PHYS = { KC: 0.3, KB: 0.3, CD: 0.12, CB: 0.06, HEAT: 400, DMG: 600, BLAST: 0.012, IMPD: 0.6, RIGID: 1, RESTV: 0.01, CDB: 0.12, VELK: 1, SLEEP: 0.01, MAGK: 0.012, MODK: 2.5, RADH: 0.004, RADD: 0.0012, FISK: 0.0008, ACTK: 0.00002, AG: 1.0, AN: 1.0, NUCIT: 8, BR: 2.6, F0: 0.06, FDMG: 200, G0: 0.25 / (SUB_DEFAULT * SUB_DEFAULT), VMAX: 0.5 };
const AW = W / 4, AH = H / 4, BW = W / 2, BH = H / 2;
function compile(type, src) {
  const s = gl.createShader(type); gl.shaderSource(s, src); gl.compileShader(s);
  if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) { const log = gl.getShaderInfoLog(s); console.error(log, src.split('\n').map((l, k) => (k + 1) + ': ' + l).join('\n')); throw new Error('shader: ' + log); }
  return s;
}
function program(vs, fs) {
  const p = gl.createProgram(); gl.attachShader(p, compile(gl.VERTEX_SHADER, vs)); gl.attachShader(p, compile(gl.FRAGMENT_SHADER, fs)); gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error('link: ' + gl.getProgramInfoLog(p));
  const u = {}; const n = gl.getProgramParameter(p, gl.ACTIVE_UNIFORMS);
  for (let k = 0; k < n; k++) { const info = gl.getActiveUniform(p, k); const name = info.name.replace(/\[0\]$/, ''); u[name] = gl.getUniformLocation(p, info.name); }
  return { p, u };
}
function tex(w, h, ifmt, fmt, type, filter) {
  const t = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, t);
  gl.texStorage2D(gl.TEXTURE_2D, 1, ifmt, w, h);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filter || gl.NEAREST); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filter || gl.NEAREST);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  t.w = w; t.h = h; return t;
}
function fbo(texs, depth) {
  const f = gl.createFramebuffer(); gl.bindFramebuffer(gl.FRAMEBUFFER, f);
  texs.forEach((t, k) => gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0 + k, gl.TEXTURE_2D, t, 0));
  if (depth) gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, depth);
  gl.drawBuffers(texs.map((t, k) => gl.COLOR_ATTACHMENT0 + k));
  const st = gl.checkFramebufferStatus(gl.FRAMEBUFFER); if (st !== gl.FRAMEBUFFER_COMPLETE) throw new Error('fbo ' + st);
  f.texs = texs; return f;
}
// state: 7 textures (pos/vel, mat/temp/hp/aux, group/flags/elec/colour, 2x bond partners, 2x bond rest lengths), ping-ponged
const STATE_N = 8;
const mkState = () => { const ts = []; for (let k = 0; k < STATE_N; k++) ts.push(tex(PW, PH, gl.RGBA32F)); return { ts, fb: fbo(ts), single: ts.map(t => fbo([t])) }; };
let cur = mkState(), nxt = mkState();
const gridDepth = gl.createRenderbuffer(); gl.bindRenderbuffer(gl.RENDERBUFFER, gridDepth); gl.renderbufferStorage(gl.RENDERBUFFER, gl.DEPTH_COMPONENT24, W, H);
const gridT = [0, 1, 2].map(() => tex(W, H, gl.R32F)); const gridF = gridT.map(t => fbo([t], gridDepth));
const blastT = tex(BW, BH, gl.RGBA16F, 0, 0, gl.LINEAR), blastF = fbo([blastT]);
const airT = [tex(AW, AH, gl.RGBA16F, 0, 0, gl.LINEAR), tex(AW, AH, gl.RGBA16F, 0, 0, gl.LINEAR)], airF = airT.map(t => fbo([t]));
const airSrcT = tex(AW, AH, gl.RGBA16F, 0, 0, gl.NEAREST), airSrcF = fbo([airSrcT]);
let airCur = 0;
const gmT = tex(W, H, gl.RGBA32F), gmF = fbo([gmT]);
const nucT = [tex(AW, AH, gl.RGBA16F, 0, 0, gl.LINEAR), tex(AW, AH, gl.RGBA16F, 0, 0, gl.LINEAR)], nucF = nucT.map(t => fbo([t]));
const nSrcT = tex(AW, AH, gl.RGBA16F), nAbsT = tex(AW, AH, gl.RGBA16F, 0, 0, gl.LINEAR), nSplF = fbo([nSrcT, nAbsT]);
let nucCur = 0, fissClear = 1;
// material table texture: 8 vec4 per material
const MTW = 12; const matTex = tex(MTW, NM, gl.RGBA32F);
function buildMatTable() {
  const d = new Float32Array(MTW * 4 * NM);
  for (let t = 0; t < NM; t++) {
    const m = MATS[t], me = MECH[t] || {}, o = t * MTW * 4;
    const inf = m.hp === Infinity, kind = m.kind;
    const mass = kind === K_GAS || kind === K_FIRE ? 0.05 : Math.min(m.dens, 40);
    const PH_ = { [BONEFRAG]: 20, [GRAVEL]: 50, [SHARD]: 8, [METAL]: 150, [SAND]: 30, [SAWDUST]: 3 };
    const H_ = inf ? 1e6 : (kind === K_SOLID ? m.hp : (PH_[t] || Math.max(1, m.hp || 1)));
    const stv = me.st != null ? me.st : (kind === K_SOLID ? .15 : 0);
    d.set([kind, mass, H_, stv >= 99 ? stv : stv * 3], o);
    d.set([(me.y || 0) * 3, Math.min(.12, (m.cond || .05) * .45), me.re != null ? me.re : (kind === K_SOLID ? .2 : kind === K_POWDER ? .08 : kind === K_LIQUID ? 0 : .3), me.fr != null ? me.fr : (kind === K_SOLID ? .5 : kind === K_LIQUID ? .01 : kind === K_POWDER ? .65 : 0)], o + 4);
    const flamBurn = BURN[t] || 0;
    d.set([m.melt || 0, m.meltTo || 0, m.ign || 0, flamBurn], o + 8);
    const b = m.blast || null;
    d.set([b ? b.r : 0, b ? b.P : 0, b ? (b.k || 0) : 0, m.elec ? 1 : 0], o + 12);
    const grav = kind === K_GAS || kind === K_FIRE ? (m.grav || -.1) * 1.2 : 1;
    const drag = me.drag != null ? me.drag : (kind === K_GAS || kind === K_FIRE ? .1 : kind === K_POWDER ? .004 : kind === K_LIQUID ? .003 : .0006 / Math.max(.5, m.dens));
    d.set([(m.eheat || 0) / SUB_DEFAULT * 2, grav, drag, me.visc || (kind === K_LIQUID ? .1 : 0)], o + 16);
    const debris = (m.brittle || [STONE, CONCRETE, ICE, COAL, MUSCLE, ORGAN, BRAIN].includes(t)) && m.debris ? m.debris : 0;
    d.set([m.t0 != null ? m.t0 : AMB, m.keepT != null ? m.keepT : -99999, debris, me.soft || 1], o + 20);
    d.set([m.c[0], m.c[1], m.c[2], m.v || 8], o + 24);
    d.set([m.pb && m.pb !== Infinity ? m.pb / 6 : 0, ALWAYS_PIN(t) ? 1 : 0, m.sens ? 1 : 0, t === ICE ? .4 : (m.brittle || 0)], o + 28);
    const pDec = m.ht ? Math.LN2 / (m.ht * 60 * SUB_DEFAULT) : 0;
    d.set([pDec, m.to ? EL[m.to] : 0, m.selfHeat || 0, m.gam || 0], o + 32);
    d.set([m.neu || 0, kind === K_GAS || kind === K_FIRE ? 0 : (m.gab != null ? m.gab : Math.min(m.dens, 25) * .03), m.nab != null ? m.nab : (kind === K_SOLID ? .01 : 0), m.fis || 0], o + 36);
    d.set([m.boil || 0, m.wr || 0, m.burnT || 0, m.cor || 0], o + 40);
    d.set([m.tox || 0, m.fer || 0, m.cur != null ? m.cur : 1e9, m.mod || 0], o + 44);
  }
  gl.bindTexture(gl.TEXTURE_2D, matTex); gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, MTW, NM, gl.RGBA, gl.FLOAT, d);
}
buildMatTable();
// ---- 셰이더 준비 (비동기)
// 윈도우 D3D11(ANGLE)에서는 큰 셰이더 컴파일이 오래 걸려 크롬의 GPU 감시 타이머가 GPU 프로세스를 끊을 수 있다.
// KHR_parallel_shader_compile 이 있으면 컴파일을 백그라운드로 돌리고 끝날 때까지 기다린다(메인 GPU 스레드를 막지 않음).
const PSC = gl.getExtension('KHR_parallel_shader_compile');
const T_START = performance.now();
const DIAG = 'shardlab.diag4';
const dGet = () => { try { return JSON.parse(localStorage.getItem(DIAG) || 'null'); } catch (e) { return null; } };
const dSet = v => { try { if (v == null) localStorage.removeItem(DIAG); else localStorage.setItem(DIAG, JSON.stringify(v)); } catch (e) { } };
const sleep = ms => new Promise(r => setTimeout(r, ms));
const statEl = document.createElement('div');
statEl.style.cssText = 'position:fixed;left:50%;top:40%;transform:translate(-50%,-50%);z-index:97;background:#141a22ee;color:#dfe8f2;border:1px solid #3a4656;border-radius:10px;padding:14px 18px;font:14px/1.6 system-ui,sans-serif;white-space:pre-line;text-align:center;max-width:90vw';
document.body.appendChild(statEl);
const setStat = t => { statEl.textContent = t; };
const glInfo = () => { let s = ''; try { const d = gl.getExtension('WEBGL_debug_renderer_info'); s = (d ? gl.getParameter(d.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER)); } catch (e) { } return s + ' · 병렬 컴파일 ' + (PSC ? '있음' : '없음'); };
const diagLog = [];
const dlog = s => { diagLog.push(Math.round((performance.now() - T_START) / 100) / 10 + 's ' + s); };
dlog('시작 · ' + glInfo());
function startProgram(vs, fs) {
  const p = gl.createProgram();
  const v = gl.createShader(gl.VERTEX_SHADER); gl.shaderSource(v, vs); gl.compileShader(v);
  const f = gl.createShader(gl.FRAGMENT_SHADER); gl.shaderSource(f, fs); gl.compileShader(f);
  gl.attachShader(p, v); gl.attachShader(p, f); gl.linkProgram(p);
  return { p, v, f, t0: performance.now() };
}
const lostNow = () => !!ctxLostAt || gl.isContextLost();
async function finishProgram(h, label, limitS) {
  if (PSC) {
    let n = 0;
    for (;;) {
      if (lostNow()) break;
      if (gl.getProgramParameter(h.p, PSC.COMPLETION_STATUS_KHR)) break;
      const s = (performance.now() - h.t0) / 1000;
      if (s > limitS) break;
      if (++n % 4 === 0) setStat('GPU 셰이더 준비 중: ' + label + '\n' + s.toFixed(0) + '초 (처음 한 번은 1분 넘게 걸릴 수 있어요)');
      await sleep(50);
    }
  }
  const ms = Math.round(performance.now() - h.t0);
  const ok = !lostNow() && gl.getProgramParameter(h.p, gl.LINK_STATUS);
  if (ok) {
    const u = {}; const n = gl.getProgramParameter(h.p, gl.ACTIVE_UNIFORMS);
    for (let k = 0; k < n; k++) { const info = gl.getActiveUniform(h.p, k); u[info.name.replace(/\[0\]$/, '')] = gl.getUniformLocation(h.p, info.name); }
    if (label.startsWith('phys')) dlog(label + ' ok ' + ms + 'ms');
    return { p: h.p, u };
  }
  await sleep(300); // 끊김 이벤트가 늦게 오는 경우
  const lost = lostNow();
  let det = '';
  if (!lost) {
    const vs = gl.getShaderParameter(h.v, gl.COMPILE_STATUS), fs = gl.getShaderParameter(h.f, gl.COMPILE_STATUS);
    det = ' vs=' + vs + ' fs=' + fs + ' log=' + JSON.stringify(String(gl.getProgramInfoLog(h.p) || '').slice(0, 300)) + (fs ? '' : ' fslog=' + JSON.stringify(String(gl.getShaderInfoLog(h.f) || '').slice(0, 300))) + ' err=' + gl.getError();
  }
  const msg = label + ' FAIL ' + ms + 'ms · GPU끊김 ' + (lost ? '예(' + Math.round(ctxLostAt ? ctxLostAt - h.t0 : ms) + 'ms에)' : '아니오') + det;
  dlog(msg);
  const e = new Error(msg); e.lost = lost; throw e;
}
async function programA(vs, fs, label, limitS) { return finishProgram(startProgram(vs, fs), label, limitS || 240); }
const withDefs = (src, defs) => { const k = src.indexOf('\n'); return src.slice(0, k + 1) + defs.map(d => '#define ' + d + '\n').join('') + src.slice(k + 1); };
const PHYS_NAMES = { NO_BONDS: '고체 결합', NO_NEIGH: '입자 충돌', NO_REACT: '화학 반응', NO_FIELD: '폭풍·공기·방사선 영향', NO_TOOLS: '도구', NO_STATE: '상태 변화(녹음·연소·폭발)', NO_DET: '폭발 모양' };
// 단계: 0 전체 → 1 핵심(결합+충돌)만 → 2 전부 끔. 실패하면 GPU가 끊겨 같은 페이지에서는 더 못 하니, 기록을 남기고 새로고침해서 다음 단계로.
const PHYS_STAGES = [[], ['NO_REACT', 'NO_FIELD', 'NO_STATE', 'NO_DET', 'NO_TOOLS'], ['NO_BONDS', 'NO_NEIGH', 'NO_REACT', 'NO_FIELD', 'NO_STATE', 'NO_DET', 'NO_TOOLS']];
const prevD = dGet();
let stage = prevD && prevD.next != null ? prevD.next : 0;
const dHist = prevD && prevD.hist ? prevD.hist : [];
if (stage >= PHYS_STAGES.length) { dSet(null); stage = 0; dHist.length = 0; }
if (window.__BISECT) {
  // 진단 전용: 물리 셰이더를 부분별로 따로 컴파일해 보며 어느 부분이 GPU를 끊는지 찾는다
  const BK = 'shardlab.bisect1';
  const bGet = () => { try { return JSON.parse(localStorage.getItem(BK) || 'null'); } catch (e) { return null; } };
  const bSet = v => { try { localStorage.setItem(BK, JSON.stringify(v)); } catch (e) { } };
  const ALLD = ['NO_BONDS', 'NO_NEIGH', 'NO_REACT', 'NO_FIELD', 'NO_TOOLS', 'NO_STATE', 'NO_DET'];
  const but = (...on) => ALLD.filter(d => !on.includes(d));
  const decl = FS_PHYS.slice(0, FS_PHYS.indexOf('void main()'));
  const probeS = decl + 'void main() { ivec2 me = ivec2(gl_FragCoord.xy); vec4 a = texelFetch(uP, me, 0) + texelFetch(uQ, me, 0) + texelFetch(uR, me, 0) + texelFetch(uB0, me, 0) + texelFetch(uB1, me, 0) + texelFetch(uL0, me, 0) + texelFetch(uL1, me, 0) + texelFetch(uS, me, 0) + texelFetch(uG, me, 0) + texelFetch(uNuc, me, 0) + texelFetch(uAir, me, 0) + texelFetch(uBlast, me, 0) + texelFetch(uGS0, me, 0) + texelFetch(uGS4, me, 0) + MT(me.x % 8, 1);\n oP = a; oQ = a; oR = a; oB0 = a; oB1 = a; oL0 = a; oL1 = a; oS = a; }';
  const probe1 = decl + 'void main() { ivec2 me = ivec2(gl_FragCoord.xy); vec4 a = texelFetch(uP, me, 0); oP = a; oQ = a; oR = a; oB0 = a; oB1 = a; oL0 = a; oL1 = a; oS = a; }';
  const T = [
    ['최소(선언만)', probe1], ['샘플러15개 읽기', probeS],
    ['전부 끔', withDefs(FS_PHYS, ALLD)],
    ['+결합', withDefs(FS_PHYS, but('NO_BONDS'))], ['+충돌', withDefs(FS_PHYS, but('NO_NEIGH'))], ['+충돌+반응', withDefs(FS_PHYS, but('NO_NEIGH', 'NO_REACT'))],
    ['+장(폭풍·공기)', withDefs(FS_PHYS, but('NO_FIELD'))], ['+도구', withDefs(FS_PHYS, but('NO_TOOLS'))], ['+상태변화', withDefs(FS_PHYS, but('NO_STATE'))], ['+폭발모양', withDefs(FS_PHYS, but('NO_DET'))],
    ['전체', FS_PHYS]];
  let st = bGet(); if (!st || st.n !== T.length) st = { n: T.length, i: 0, res: [] };
  if (st.pending != null) { st.res.push(T[st.pending][0] + ': 페이지 멈춤'); st.i = st.pending + 1; delete st.pending; bSet(st); }
  statEl.remove();
  const box = document.createElement('div');
  box.style.cssText = 'position:fixed;left:12px;top:12px;z-index:99;max-width:720px;background:#10202a;color:#d8f0ff;border:1px solid #3a7a9a;border-radius:8px;padding:12px 14px;font:14px/1.6 system-ui,sans-serif;white-space:pre-wrap;user-select:text';
  document.body.appendChild(box);
  const show = extra => { box.textContent = '진단 모드 (' + Math.min(st.i, T.length) + '/' + T.length + ')\n' + glInfo() + '\n' + st.res.join('\n') + (extra ? '\n\n' + extra : ''); };
  window.__reloading = true;
  for (; st.i < T.length; st.i++) {
    const [name, fs] = T[st.i];
    show('시험 중: ' + name + ' …');
    st.pending = st.i; bSet(st);
    try { const r = await programA(VS_QUAD, fs, name, 120); gl.deleteProgram(r.p); delete st.pending; st.res.push(name + ': ok'); bSet(st); }
    catch (e) {
      delete st.pending; st.res.push(name + ': ' + String(e.message).replace(name + ' ', '')); st.i++; bSet(st);
      show('GPU가 끊겼어요. 2초 뒤 다시 불러와서 다음 항목을 시험해요.\n"WebGL2 없음"이 뜨면 크롬을 완전히 껐다 켜고 이 파일을 다시 열어 주세요. 이어서 해요.');
      setTimeout(() => location.reload(), 2000);
      return;
    }
  }
  show('끝! 위 글을 전부 복사해서 보내 주세요.');
  try { localStorage.removeItem(BK); } catch (e) { }
  return;
}
let prBin, prSplat, prPhys, prAir1, prAir2, prDraw, prBg, prSpawn, prBond, prGsum, prGsum2, prShape, prGM, prNS, prNuc;
try {
  setStat('GPU 셰이더 준비 중…');
  // 작은 셰이더들을 먼저 (한꺼번에 시작하고 기다림)
  const smalls = [['bin', VS_BIN, FS_BIN], ['splat', VS_SPLAT, FS_SPLAT], ['air1', VS_QUAD, FS_AIR1], ['air2', VS_QUAD, FS_AIR2], ['draw', VS_DRAW, FS_DRAW], ['bg', VS_QUAD, FS_BG], ['spawn', VS_SPAWN, FS_SPAWN], ['bond', VS_QUAD, FS_BOND], ['gsum', VS_GSUM, FS_GSUM], ['gsum2', VS_GSUM, FS_GSUM2], ['shape', VS_QUAD, FS_SHAPE], ['gmerge', VS_QUAD, FS_GMERGE], ['nsplat', VS_NSPLAT, FS_NSPLAT], ['nuc', VS_QUAD, FS_NUC]];
  dSet({ next: stage, hist: dHist, at: 'small' });
  const hs = smalls.map(([n, v, f]) => [n, startProgram(v, f)]);
  const got = {};
  for (const [n, h] of hs) got[n] = await finishProgram(h, n, 240);
  dlog('작은 셰이더 ' + hs.length + '개 ok');
  ({ bin: prBin, splat: prSplat, air1: prAir1, air2: prAir2, draw: prDraw, bg: prBg, spawn: prSpawn, bond: prBond, gsum: prGsum, gsum2: prGsum2, shape: prShape, gmerge: prGM, nsplat: prNS, nuc: prNuc } = got);
  // 물리 셰이더
  const defs = PHYS_STAGES[stage];
  dSet({ next: stage + 1, hist: dHist.concat(['단계' + stage + ' 시도 중 멈춤(기록 없음)']), at: 'phys' + stage });
  prPhys = await programA(VS_QUAD, withDefs(FS_PHYS, defs), 'phys' + stage, 240);
  if (stage > 0) {
    window.__physOff = defs.map(d => PHYS_NAMES[d]);
    window.__physDiag = dHist.concat(diagLog).join('\n');
    dSet({ next: stage, hist: dHist, at: 'ok' }); // 다음에도 이 단계로 (전체를 다시 시도하려면 상자 단추)
  } else dSet(null);
} catch (e) {
  statEl.remove();
  const hist2 = dHist.concat(diagLog);
  if (e && e.lost && stage + 1 < PHYS_STAGES.length && String(e.message).startsWith('phys')) {
    dSet({ next: stage + 1, hist: hist2 });
    window.__reloading = true;
    const d = document.createElement('div'); d.style.cssText = 'position:fixed;inset:0;display:flex;align-items:center;justify-content:center;background:#111d;color:#fe8;font:15px/1.6 system-ui,sans-serif;z-index:99;white-space:pre-line;text-align:center;padding:16px';
    d.textContent = '물리 셰이더 컴파일 중에 GPU 연결이 끊겼어요.\n기능을 줄여서 다시 시도할게요 (단계 ' + (stage + 1) + '/2).\n\n' + hist2.join('\n') + '\n\n3초 뒤 자동으로 다시 불러와요…';
    document.body.appendChild(d); setTimeout(() => location.reload(), 3000);
    throw new Error('__reload');
  }
  dSet(null);
  throw new Error('셰이더 준비 실패\n' + hist2.join('\n'));
}
statEl.remove();
window.__labReady = true;
const gsT = [0, 1, 2, 3, 4].map(() => tex(GSW, GSW, gl.RGBA32F)), gsF = fbo([gsT[0], gsT[1], gsT[2]]), gsF2 = fbo([gsT[3], gsT[4]]);
const floatBlend = !!gl.getExtension('EXT_float_blend');
const relT = tex(PW, PH, gl.RGBA32F), relF = fbo([relT]); let relabOn = 0;
const pTmpT = tex(PW, PH, gl.RGBA32F), pTmpF = fbo([pTmpT]);
const vao = gl.createVertexArray(); gl.bindVertexArray(vao);
function bindTex(pr, name, t, unit) { gl.activeTexture(gl.TEXTURE0 + unit); gl.bindTexture(gl.TEXTURE_2D, t); gl.uniform1i(pr.u[name], unit); }
function bindState(pr, st) { ['uP', 'uQ', 'uR', 'uB0', 'uB1', 'uL0', 'uL1', 'uS'].forEach((n, k) => { if (pr.u[n]) bindTex(pr, n, st.ts[k], k); }); if (pr.u.uMat) bindTex(pr, 'uMat', matTex, 15); }
function clearFB(f, w, h, r, g, b, a) { gl.bindFramebuffer(gl.FRAMEBUFFER, f); gl.viewport(0, 0, w, h); gl.clearColor(r || 0, g || 0, b || 0, a || 0); gl.clear(gl.COLOR_BUFFER_BIT); }
function clearState(st) { for (const f of st.single) { gl.bindFramebuffer(gl.FRAMEBUFFER, f); gl.viewport(0, 0, PW, PH); gl.clearBufferfv(gl.COLOR, 0, [0, 0, 0, 0]); } }
clearState(cur); clearState(nxt);
clearFB(nucF[0], AW, AH); clearFB(nucF[1], AW, AH); clearFB(nSplF, AW, AH); clearFB(airF[0], AW, AH); clearFB(airF[1], AW, AH); clearFB(airSrcF, AW, AH); clearFB(blastF, BW, BH); clearFB(relF, PW, PH);

// ---- slots
let highWater = 0; const freeList = []; const inFree = new Uint8Array(NP); const spawnedAt = new Int32Array(NP).fill(-1);
let frameNo = 0;
function allocSlot() {
  while (freeList.length) { const s = freeList.pop(); inFree[s] = 0; if (s < highWater) return s; }
  if (highWater >= NP) return -1;
  return highWater++;
}
// ---- spawning
let spawnBuf = new Float32Array(13 * 4096), spawnN = 0;
const spawnVBO = gl.createBuffer();
const occ = new Uint8Array(W * H); // CPU view of filled cells (from readback + new spawns)
let groupSeq = 10;
let spawnLog = []; // cells filled since the last readback: [cell, frame, ...]
function spawn(x, y, t, o) {
  o = o || {};
  const s = o.slot != null ? o.slot : allocSlot(); if (s < 0) return -1;
  if ((spawnN + 1) * 13 > spawnBuf.length) { const nb = new Float32Array(spawnBuf.length * 2); nb.set(spawnBuf); spawnBuf = nb; }
  const m = MATS[t], k = spawnN * 13;
  let fl = (o.flags || 0);
  if (ALWAYS_PIN(t)) fl |= F_PIN;
  if (KIND[t] === K_SOLID && !(fl & F_BROKEN)) fl |= F_FRESH;
  const hpv = m.hp === Infinity ? 1e6 : (m.hp || 1);
  let aux = o.aux != null ? o.aux : 0;
  if (t === FIRE && o.aux == null) aux = (10 + Math.random() * 20) * SUB_DEFAULT;
  if (t === SMOKE && o.aux == null) aux = (60 + Math.random() * 120) * SUB_DEFAULT;
  if (t === MOLTEN && o.aux == null) aux = STONE;
  spawnBuf.set([s, x, y, o.vx || 0, o.vy || 0, t, o.temp != null ? o.temp : (m.t0 != null ? m.t0 : AMB), o.hp != null ? o.hp : hpv, aux, o.group || 0, fl, o.elec || 0, o.deco || 0], k);
  spawnN++; spawnedAt[s] = frameNo + 1;
  const cx = x | 0, cy = y | 0; if (cx >= 0 && cy >= 0 && cx < W && cy < H) { occ[cy * W + cx] = 1; spawnLog.push(cy * W + cx, frameNo + 1); }
  return s;
}
function flushSpawns() {
  if (!spawnN) return;
  gl.useProgram(prSpawn.p);
  gl.bindBuffer(gl.ARRAY_BUFFER, spawnVBO); gl.bufferData(gl.ARRAY_BUFFER, spawnBuf.subarray(0, spawnN * 13), gl.STREAM_DRAW);
  const loc = n => gl.getAttribLocation(prSpawn.p, n);
  const attrs = [['aSlot', 1, 0], ['aP', 4, 1], ['aQ', 4, 5], ['aR', 4, 9]];
  for (const [n, sz, off] of attrs) { const l = loc(n); gl.enableVertexAttribArray(l); gl.vertexAttribPointer(l, sz, gl.FLOAT, false, 52, off * 4); }
  gl.bindFramebuffer(gl.FRAMEBUFFER, cur.fb); gl.viewport(0, 0, PW, PH); gl.disable(gl.BLEND);
  gl.drawArrays(gl.POINTS, 0, spawnN);
  for (const [n] of attrs) gl.disableVertexAttribArray(loc(n));
  spawnN = 0;
}
// ---- per-step inputs set by the UI
const op = { tool: 0, tp: [0, 0], tr: 0, tf: 5, tset: 0, tcol: 0, tmat: 0, launch: 0, lrect: [0, 0, 0, 0], lgroup: 0, lnew: 0, lvel: [0, 0], grabIdx: -1, grabT: [0, 0], grabGroup: 0, rel: [], relTo: 0 };
const pendingOnce = { launch: null, rel: null };
let gravDir = 1, edgeMode = 0, subSteps = SUB_DEFAULT, stepCount = 0;
const vmax = () => PHYS.VMAX;
function rows() { return Math.min(PH, Math.ceil(Math.max(1, highWater) / PW)); }
function substep(freeze, o) {
  o = o || op;
  const nv = highWater; if (!nv) return;
  stepCount++;
  // bin
  gl.useProgram(prBin.p); bindState(prBin, cur);
  gl.enable(gl.DEPTH_TEST); gl.depthFunc(gl.LESS); gl.disable(gl.BLEND);
  for (let L = 0; L < 3; L++) {
    gl.bindFramebuffer(gl.FRAMEBUFFER, gridF[L]); gl.viewport(0, 0, W, H);
    gl.clearColor(0, 0, 0, 0); gl.clearDepth(1); gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    bindTex(prBin, 'uG0', L === 0 ? gridT[2] : gridT[0], 8); bindTex(prBin, 'uG1', L === 2 ? gridT[1] : gridT[2 - L === 1 ? 0 : 2], 9);
    if (L === 1) bindTex(prBin, 'uG1', gridT[2], 9);
    if (L === 0) bindTex(prBin, 'uG1', gridT[1], 9);
    gl.uniform1i(prBin.u.uLayer, L);
    gl.drawArrays(gl.POINTS, 0, nv);
  }
  gl.disable(gl.DEPTH_TEST);
  gl.useProgram(prGM.p); bindTex(prGM, 'uG0', gridT[0], 0); bindTex(prGM, 'uG1', gridT[1], 1); bindTex(prGM, 'uG2', gridT[2], 2);
  gl.bindFramebuffer(gl.FRAMEBUFFER, gmF); gl.viewport(0, 0, W, H); gl.drawArrays(gl.TRIANGLES, 0, 3);
  // physics
  const pr = prPhys; gl.useProgram(pr.p); bindState(pr, cur);
  bindTex(pr, 'uG', gmT, 8); bindTex(pr, 'uNuc', nucT[nucCur], 9); gl.uniform1i(pr.u.uOne, 1); gl.uniform1i(pr.u.uNL, 3); gl.uniform1i(pr.u.uNB, 8);
  gl.uniform1f(pr.u.uMagK, PHYS.MAGK); gl.uniform1f(pr.u.uModK, PHYS.MODK); gl.uniform1f(pr.u.uRadHeat, PHYS.RADH); gl.uniform1f(pr.u.uRadDmg, PHYS.RADD); gl.uniform1f(pr.u.uFisK, PHYS.FISK); gl.uniform1f(pr.u.uActK, PHYS.ACTK); gl.uniform1i(pr.u.uFS, fissClear); if (!freeze) fissClear = 0;
  bindTex(pr, 'uAir', airT[airCur], 11); bindTex(pr, 'uBlast', blastT, 12);
  bindTex(pr, 'uGS4', gsT[1], 13); bindTex(pr, 'uGS0', gsT[0], 14); gl.uniform1f(pr.u.uRestV, PHYS.RESTV); gl.uniform1f(pr.u.uCDB, PHYS.CDB);
  gl.uniform1f(pr.u.uGrav, PHYS.G0 * gravDir); gl.uniform1f(pr.u.uVmax, PHYS.VMAX); gl.uniform1f(pr.u.uSub, SUB_DEFAULT);
  gl.uniform1f(pr.u.uSeed, Math.random() * 100); gl.uniform1f(pr.u.uFreeze, freeze ? 1 : 0);
  gl.uniform1i(pr.u.uEdge, edgeMode); gl.uniform1i(pr.u.uStep, stepCount);
  gl.uniform1f(pr.u.uKC, PHYS.KC); gl.uniform1f(pr.u.uKB, PHYS.KB); gl.uniform1f(pr.u.uCD, PHYS.CD); gl.uniform1f(pr.u.uCB, PHYS.CB);
  gl.uniform1f(pr.u.uHeatK, PHYS.HEAT); gl.uniform1f(pr.u.uDmgK, PHYS.DMG); gl.uniform1f(pr.u.uBlastK, PHYS.BLAST); gl.uniform1f(pr.u.uImpD, PHYS.IMPD); gl.uniform1f(pr.u.uF0, PHYS.F0); gl.uniform1f(pr.u.uFDmg, PHYS.FDMG);
  gl.uniform1i(pr.u.uTool, o.tool || 0); gl.uniform2fv(pr.u.uTP, o.tp || [0, 0]); gl.uniform1f(pr.u.uTR, o.tr || 0); gl.uniform1f(pr.u.uTF, o.tf || 0);
  gl.uniform1f(pr.u.uTSet, o.tset || 0); gl.uniform1f(pr.u.uTCol, o.tcol || 0); gl.uniform1i(pr.u.uTMat, o.tmat || 0);
  gl.uniform4fv(pr.u.uTRect, o.rect || [0, 0, 0, 0]); gl.uniform1i(pr.u.uTRectOn, o.rect ? 1 : 0); gl.uniform2fv(pr.u.uTV, [0, 0]);
  const L1 = pendingOnce.launch;
  gl.uniform1i(pr.u.uLaunch, L1 ? L1.kind : 0);
  gl.uniform4fv(pr.u.uLRect, L1 && L1.rect ? L1.rect : [0, 0, 0, 0]); gl.uniform1f(pr.u.uLGroup, L1 ? L1.group || 0 : 0); gl.uniform1f(pr.u.uLNew, L1 ? L1.newGroup || 0 : 0); gl.uniform2fv(pr.u.uLVel, L1 ? L1.vel : [0, 0]);
  gl.uniform1i(pr.u.uGrabIdx, op.grabIdx); gl.uniform2fv(pr.u.uGrabT, op.grabT); gl.uniform1f(pr.u.uGrabGroup, op.grabGroup);
  const RL = pendingOnce.rel; const relArr = new Float32Array(16); let nrel = 0;
  if (RL) { for (const g of RL.from) if (nrel < 16) relArr[nrel++] = g; }
  gl.uniform1fv(pr.u.uRel, relArr); gl.uniform1i(pr.u.uNRel, nrel); gl.uniform1f(pr.u.uRelTo, RL ? RL.to : 0);
  pendingOnce.launch = null; pendingOnce.rel = null;
  gl.bindFramebuffer(gl.FRAMEBUFFER, nxt.fb); gl.viewport(0, 0, PW, rows());
  gl.drawArrays(gl.TRIANGLES, 0, 3);
  const t = cur; cur = nxt; nxt = t;
  if (!freeze && floatBlend && PHYS.RIGID) {
    gl.useProgram(prGsum.p); bindState(prGsum, cur);
    gl.uniform1i(prGsum.u.uPass, 0);
    gl.bindFramebuffer(gl.FRAMEBUFFER, gsF); gl.viewport(0, 0, GSW, GSW); for (let k = 0; k < 3; k++) gl.clearBufferfv(gl.COLOR, k, [0, 0, 0, 0]);
    gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ONE); gl.drawArrays(gl.POINTS, 0, nv);
    gl.useProgram(prGsum2.p); bindState(prGsum2, cur); bindTex(prGsum2, 'uGS0', gsT[0], 8); bindTex(prGsum2, 'uGS1', gsT[1], 9); gl.uniform1i(prGsum2.u.uPass, 1);
    gl.bindFramebuffer(gl.FRAMEBUFFER, gsF2); gl.viewport(0, 0, GSW, GSW); gl.clearBufferfv(gl.COLOR, 0, [0, 0, 0, 0]); gl.clearBufferfv(gl.COLOR, 1, [0, 0, 0, 0]);
    gl.drawArrays(gl.POINTS, 0, nv); gl.disable(gl.BLEND);
    gl.useProgram(prShape.p); bindState(prShape, cur);
    bindTex(prShape, 'uGS0', gsT[0], 8); bindTex(prShape, 'uGS1', gsT[1], 9); bindTex(prShape, 'uGS2', gsT[2], 10); bindTex(prShape, 'uGS3', gsT[3], 11); bindTex(prShape, 'uGS4', gsT[4], 12); bindTex(prShape, 'uRelab', relT, 13); gl.uniform1i(prShape.u.uRelabOn, relabOn); gl.uniform1f(prShape.u.uVelK, PHYS.VELK); gl.uniform1f(prShape.u.uSleep, PHYS.SLEEP);
    gl.bindFramebuffer(gl.FRAMEBUFFER, nxt.fb); gl.viewport(0, 0, PW, rows()); gl.drawArrays(gl.TRIANGLES, 0, 3);
    const t2 = cur; cur = nxt; nxt = t2;
    if (relabOn) { relabOn = 0; clearFB(relF, PW, PH); }
  }
  // blast splats from particles that just went off
  gl.useProgram(prSplat.p); bindState(prSplat, cur);
  gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ONE);
  clearFB(blastF, BW, BH);
  gl.uniform1f(prSplat.u.uBR, PHYS.BR); gl.uniform1i(prSplat.u.uMode, 0); gl.uniform1f(prSplat.u.uRes, 2); gl.drawArrays(gl.POINTS, 0, nv);
  if (pendingBoom.length) { for (const b of pendingBoom) splatPoint(0, b); pendingBoom.length = 0; gl.bindFramebuffer(gl.FRAMEBUFFER, blastF); gl.viewport(0, 0, BW, BH); }
  gl.bindFramebuffer(gl.FRAMEBUFFER, airSrcF); gl.viewport(0, 0, AW, AH);
  gl.uniform1i(prSplat.u.uMode, 1); gl.uniform1f(prSplat.u.uRes, 4); gl.drawArrays(gl.POINTS, 0, nv);
  gl.disable(gl.BLEND);
}
const pendingBoom = [];
function splatPoint(target, b) { // target 0: blast field, 1: air source
  gl.useProgram(prSplat.p); bindState(prSplat, cur);
  gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ONE);
  if (target === 0) { gl.bindFramebuffer(gl.FRAMEBUFFER, blastF); gl.viewport(0, 0, BW, BH); gl.uniform1i(prSplat.u.uMode, 3); gl.uniform1f(prSplat.u.uRes, 2); }
  else { gl.bindFramebuffer(gl.FRAMEBUFFER, airSrcF); gl.viewport(0, 0, AW, AH); gl.uniform1i(prSplat.u.uMode, 4); gl.uniform1f(prSplat.u.uRes, 4); }
  gl.uniform4fv(prSplat.u.uPt, [b.x, b.y, b.r, target === 1 ? 1 : 0]); gl.uniform4fv(prSplat.u.uPtPow, b.pow);
  gl.drawArrays(gl.POINTS, 0, 1);
}
const airTools = [];
function airStep() {
  const nv = highWater;
  gl.useProgram(prSplat.p); bindState(prSplat, cur);
  gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ONE);
  gl.bindFramebuffer(gl.FRAMEBUFFER, airSrcF); gl.viewport(0, 0, AW, AH);
  gl.uniform1i(prSplat.u.uMode, 2); gl.uniform1f(prSplat.u.uRes, 4); if (nv) gl.drawArrays(gl.POINTS, 0, nv);
  for (const a of airTools) splatPoint(1, a); airTools.length = 0;
  gl.disable(gl.BLEND);
  gl.useProgram(prAir1.p); bindTex(prAir1, 'uA', airT[airCur], 0); bindTex(prAir1, 'uS', airSrcT, 1);
  gl.bindFramebuffer(gl.FRAMEBUFFER, airF[1 - airCur]); gl.viewport(0, 0, AW, AH); gl.drawArrays(gl.TRIANGLES, 0, 3);
  gl.useProgram(prAir2.p); bindTex(prAir2, 'uA', airT[1 - airCur], 0);
  gl.bindFramebuffer(gl.FRAMEBUFFER, airF[airCur]); gl.viewport(0, 0, AW, AH); gl.drawArrays(gl.TRIANGLES, 0, 3);
  clearFB(airSrcF, AW, AH);
  nucStep();
}
function nucStep() {
  const nv = highWater;
  gl.bindFramebuffer(gl.FRAMEBUFFER, nSplF); gl.viewport(0, 0, AW, AH); gl.clearBufferfv(gl.COLOR, 0, [0, 0, 0, 0]); gl.clearBufferfv(gl.COLOR, 1, [0, 0, 0, 0]);
  if (nv) { gl.useProgram(prNS.p); bindState(prNS, cur); gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ONE); gl.drawArrays(gl.POINTS, 0, nv); gl.disable(gl.BLEND); }
  gl.useProgram(prNuc.p); bindTex(prNuc, 'uSrc', nSrcT, 1); bindTex(prNuc, 'uAbs', nAbsT, 2); gl.uniform1f(prNuc.u.uAG, PHYS.AG); gl.uniform1f(prNuc.u.uAN, PHYS.AN);
  for (let k = 0; k < PHYS.NUCIT; k++) {
    bindTex(prNuc, 'uF', nucT[nucCur], 0);
    gl.bindFramebuffer(gl.FRAMEBUFFER, nucF[1 - nucCur]); gl.viewport(0, 0, AW, AH); gl.drawArrays(gl.TRIANGLES, 0, 3);
    nucCur = 1 - nucCur;
  }
  fissClear = 1;
}
let view = 1;
function draw() {
  gl.bindFramebuffer(gl.FRAMEBUFFER, null); gl.viewport(0, 0, cv.width, cv.height);
  gl.useProgram(prBg.p); bindTex(prBg, 'uA', airT[airCur], 0); bindTex(prBg, 'uNuc', nucT[nucCur], 1); gl.uniform1i(prBg.u.uView, view); gl.uniform1i(prBg.u.uGrid, ui.grid ? 1 : 0); gl.uniform2f(prBg.u.uCanvas, cv.width, cv.height);
  gl.drawArrays(gl.TRIANGLES, 0, 3);
  if (!highWater) return;
  gl.useProgram(prDraw.p); bindState(prDraw, cur); bindTex(prDraw, 'uNuc', nucT[nucCur], 8); gl.uniform1f(prDraw.u.uTime, performance.now() / 1000);
  gl.uniform1i(prDraw.u.uView, view); gl.uniform1f(prDraw.u.uPS, S * 1.12 * cv.width / (W * S));
  gl.enable(gl.BLEND); gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
  gl.drawArrays(gl.POINTS, 0, highWater);
  gl.disable(gl.BLEND);
}
// ---- reading particles back to the CPU (for hover, picking, saving, shot records)
const rb = { P: new Float32Array(NP * 4), Q: new Float32Array(NP * 4), R: new Float32Array(NP * 4), B0: new Float32Array(NP * 4), B1: new Float32Array(NP * 4), frame: -1, n: 0 };
const RBA = () => [rb.P, rb.Q, rb.R, rb.B0, rb.B1];
const cellIdx = new Int32Array(W * H).fill(-1);
const pbo = [0, 1, 2, 3, 4].map(() => gl.createBuffer());
let pend = null;
function readSync() {
  for (let k = 0; k < 5; k++) {
    gl.bindFramebuffer(gl.FRAMEBUFFER, cur.single[k]);
    gl.readPixels(0, 0, PW, rows(), gl.RGBA, gl.FLOAT, RBA()[k]);
  }
  const rws = rows(); for (const a of RBA()) a.fill(0, rws * PW * 4);
  rb.frame = frameNo; afterRead();
}
function readAsyncStart() {
  if (pend) return;
  const rws = rows(), bytes = PW * rws * 16;
  for (let k = 0; k < 5; k++) {
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, pbo[k]); gl.bufferData(gl.PIXEL_PACK_BUFFER, bytes, gl.STREAM_READ);
    gl.bindFramebuffer(gl.FRAMEBUFFER, cur.single[k]); gl.readPixels(0, 0, PW, rws, gl.RGBA, gl.FLOAT, 0);
  }
  gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
  pend = { sync: gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0), rws, frame: frameNo };
  gl.flush();
}
function readAsyncPoll() {
  if (!pend) return false;
  const st = gl.clientWaitSync(pend.sync, 0, 0);
  if (st !== gl.ALREADY_SIGNALED && st !== gl.CONDITION_SATISFIED) return false;
  gl.deleteSync(pend.sync);
  const n = PW * pend.rws * 4;
  RBA().forEach((a, k) => { gl.bindBuffer(gl.PIXEL_PACK_BUFFER, pbo[k]); gl.getBufferSubData(gl.PIXEL_PACK_BUFFER, 0, a, 0, n); a.fill(0, n); });
  gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
  rb.frame = pend.frame; pend = null; afterRead(); return true;
}
function afterRead() {
  cellIdx.fill(-1); occ.fill(0);
  let n = 0, moving = 0;
  const lim = Math.min(highWater, NP);
  for (let s = 0; s < lim; s++) {
    const t = rb.Q[s * 4] | 0;
    if (t === 0) { if (!inFree[s] && spawnedAt[s] <= rb.frame) { inFree[s] = 1; freeList.push(s); } continue; }
    n++;
    const x = rb.P[s * 4] | 0, y = rb.P[s * 4 + 1] | 0;
    if (x >= 0 && y >= 0 && x < W && y < H) { const c = y * W + x; occ[c] = 1; if (cellIdx[c] < 0 || KIND[t] === K_SOLID) cellIdx[c] = s; }
    if (Math.abs(rb.P[s * 4 + 2]) + Math.abs(rb.P[s * 4 + 3]) > 0.004) moving++;
  }
  // a fully empty tail can be trimmed so passes stay short
  let hw = highWater; while (hw > 0 && rb.Q[(hw - 1) * 4] === 0 && spawnedAt[hw - 1] <= rb.frame) hw--;
  if (hw < highWater - 4096) { highWater = hw; for (let k = freeList.length - 1; k >= 0; k--) if (freeList[k] >= hw) { inFree[freeList[k]] = 0; freeList.splice(k, 1); } }
  const keep = [];
  for (let k = 0; k < spawnLog.length; k += 2) if (spawnLog[k + 1] > rb.frame) { occ[spawnLog[k]] = 1; keep.push(spawnLog[k], spawnLog[k + 1]); }
  spawnLog = keep;
  rb.n = n; rb.moving = moving;
  findSplits();
  onReadback();
}

// ---- bodies that broke into pieces: find bond-connected parts on the CPU and give each part its own group
const ufPar = new Int32Array(NP); let relBuf = new Float32Array(3 * 4096); const relVBO = gl.createBuffer();
const prRel = program(`#version 300 es
in float aSlot; in vec2 aV; flat out vec2 vV;
void main() { int s = int(aSlot + 0.5); vec2 tx = (vec2(float(s % ${PW}), float(s / ${PW})) + 0.5) / vec2(${PW}.0, ${PH}.0); gl_Position = vec4(tx * 2.0 - 1.0, 0.0, 1.0); gl_PointSize = 1.0; vV = aV; }`, `#version 300 es
precision highp float; flat in vec2 vV; out vec4 o; void main() { o = vec4(vV, 0.0, 0.0); }`);
function findSplits() {
  if (!PHYS.RIGID || PHYS.NOSPLIT) return;
  const lim = Math.min(highWater, NP), Q = rb.Q, Rr = rb.R;
  const ok = s => { const t = Q[s * 4] | 0; return t > 0 && KIND[t] === K_SOLID && Rr[s * 4] > .5 && !((Rr[s * 4 + 1] | 0) & F_BROKEN) && spawnedAt[s] <= rb.frame; };
  const find = x => { while (ufPar[x] !== x) { ufPar[x] = ufPar[ufPar[x]]; x = ufPar[x]; } return x; };
  for (let s = 0; s < lim; s++) ufPar[s] = s;
  for (let s = 0; s < lim; s++) {
    if (!ok(s)) continue; const g = Rr[s * 4];
    for (let k = 0; k < 8; k++) {
      const jf = k < 4 ? rb.B0[s * 4 + k] : rb.B1[s * 4 + k - 4]; if (jf < .5) continue;
      const j = Math.round(jf) - 1; if (j < 0 || j >= lim || !ok(j) || Rr[j * 4] !== g) continue;
      const a = find(s), b = find(j); if (a !== b) ufPar[a] = b;
    }
  }
  const groups = new Map(); // group -> Map(root -> count)
  for (let s = 0; s < lim; s++) { if (!ok(s)) continue; const g = Rr[s * 4], r = find(s); let m = groups.get(g); if (!m) groups.set(g, m = new Map()); m.set(r, (m.get(r) || 0) + 1); }
  const remap = new Map(); // root -> new group
  for (const [g, m] of groups) {
    if (m.size < 2) continue;
    let best = -1, bn = -1; for (const [r, c] of m) if (c > bn) { bn = c; best = r; }
    for (const [r, c] of m) if (r !== best) remap.set(r, c > 1 ? ++groupSeq : 0);
  }
  if (!remap.size) return;
  let n = 0;
  for (let s = 0; s < lim; s++) {
    if (!ok(s)) continue; const r = find(s); if (!remap.has(r)) continue;
    if ((n + 1) * 3 > relBuf.length) { const nb = new Float32Array(relBuf.length * 2); nb.set(relBuf); relBuf = nb; }
    relBuf[n * 3] = s; relBuf[n * 3 + 1] = Rr[s * 4]; relBuf[n * 3 + 2] = remap.get(r) || 0.25; n++;
  }
  gl.useProgram(prRel.p); gl.bindBuffer(gl.ARRAY_BUFFER, relVBO); gl.bufferData(gl.ARRAY_BUFFER, relBuf.subarray(0, n * 3), gl.STREAM_DRAW);
  const la = gl.getAttribLocation(prRel.p, 'aSlot'), lv = gl.getAttribLocation(prRel.p, 'aV');
  gl.enableVertexAttribArray(la); gl.vertexAttribPointer(la, 1, gl.FLOAT, false, 12, 0);
  gl.enableVertexAttribArray(lv); gl.vertexAttribPointer(lv, 2, gl.FLOAT, false, 12, 4);
  gl.bindFramebuffer(gl.FRAMEBUFFER, relF); gl.viewport(0, 0, PW, PH); gl.disable(gl.BLEND);
  gl.drawArrays(gl.POINTS, 0, n);
  gl.disableVertexAttribArray(la); gl.disableVertexAttribArray(lv);
  relabOn = 1;
}
// ---- undo: GPU-side copies of the whole state
const undoStack = []; const undoPool = [];
function copyState(src, dst) {
  for (let k = 0; k < STATE_N; k++) {
    gl.bindFramebuffer(gl.READ_FRAMEBUFFER, src.single[k]); gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, dst.single[k]);
    gl.blitFramebuffer(0, 0, PW, PH, 0, 0, PW, PH, gl.COLOR_BUFFER_BIT, gl.NEAREST);
  }
  gl.bindFramebuffer(gl.READ_FRAMEBUFFER, null); gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, null);
}
function snapshot() {
  flushSpawns();
  let s = undoStack.length >= 6 ? undoStack.shift() : (undoPool.pop() || { st: mkState() });
  copyState(cur, s.st); s.hw = highWater; s.groupSeq = groupSeq; s.spawnedAt = null;
  undoStack.push(s);
}
function undo() {
  const s = undoStack.pop(); if (!s) { flash('되돌릴 기록이 없어요.'); return; }
  spawnN = 0; copyState(s.st, cur); highWater = s.hw; groupSeq = Math.max(groupSeq, s.groupSeq);
  freeList.length = 0; inFree.fill(0); spawnedAt.fill(-1);
  undoPool.push(s); shots.length = 0; readSync(); flash('되돌렸어요.');
}
function resetGPU() {
  spawnN = 0; clearState(cur); clearState(nxt); highWater = 0; freeList.length = 0; inFree.fill(0); spawnedAt.fill(-1);
  clearFB(airF[0], AW, AH); clearFB(airF[1], AW, AH); clearFB(airSrcF, AW, AH); clearFB(blastF, BW, BH); clearFB(nucF[0], AW, AH); clearFB(nucF[1], AW, AH); clearFB(nSplF, AW, AH);
  occ.fill(0); spawnLog = []; cellIdx.fill(-1); rb.Q.fill(0); rb.P.fill(0); rb.R.fill(0); rb.n = 0;
}
