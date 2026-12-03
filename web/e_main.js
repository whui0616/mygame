
// ───────────────────────── overlay canvas (cursor, aim, selections) ─────────────────────────
const viewportEl = cv.parentElement;
const ov = document.createElement('canvas'); ov.width = cv.width; ov.height = cv.height; ov.id = 'ov';
ov.style.cssText = 'position:absolute;pointer-events:none;image-rendering:pixelated';
viewportEl.appendChild(ov);
const ctx = ov.getContext('2d');
function placeOverlay() { const a = viewportEl.getBoundingClientRect(), b = cv.getBoundingClientRect(); Object.assign(ov.style, { left: (b.left - a.left) + 'px', top: (b.top - a.top) + 'px', width: b.width + 'px', height: b.height + 'px' }); }
new ResizeObserver(placeOverlay).observe(cv); window.addEventListener('resize', placeOverlay); placeOverlay();

// ───────────────────────── painting ─────────────────────────
function inBrush(dx, dy, r) {
  if (ui.shape === 1) return true;
  if (ui.shape === 2) return dy >= -r && Math.abs(dx) * 2 <= (dy + r) + 1;
  return dx * dx + dy * dy <= r * r + r * .8;
}
const isGasLike = t => KIND[t] === K_GAS || KIND[t] === K_FIRE;
function spawnMat(X, Y, t, jitter) {
  const k = KIND[t], o = {};
  if (k === K_SOLID && !ALWAYS_PIN(t)) { o.group = strokeOid; if (ui.pinMode || mouse.mode === 'free') o.flags = F_PIN; if (!ui.pinMode && mouse.mode === 'free') strokeRelease = strokeOid; }
  if (t === FAN) o.aux = ui.fanDir + 10 * ui.force;
  if (t === PUMP || t === SUCK) o.aux = ui.force;
  let x = X + .5, y = Y + .5;
  if (jitter && k !== K_SOLID) { x += (Math.random() - .5) * .3; y += (Math.random() - .5) * .3; }
  return spawn(x, y, t, o);
}
let full = false;
function applyCell(X, Y, it) {
  const c = Y * W + X, t = it.id;
  if (t === E) return;
  if (occ[c] && !ui.replace) {
    return;
  }
  const k = KIND[t];
  if (k === K_POWDER && Math.random() < .55 && mouse.mode === 'free') return;
  if (k === K_LIQUID && Math.random() < .3 && mouse.mode === 'free') return;
  if (k === K_GAS && Math.random() < .6) return;
  if (spawnMat(X, Y, t, true) < 0 && !full) { full = true; flash('입자 칸이 가득 찼어요(최대 13만 개). 일부를 지우면 다시 그릴 수 있어요.'); }
}
function brushCells(fx, fy, fn) {
  const r = ui.brush - 1, cx = fx | 0, cy = fy | 0;
  for (let dy = -r; dy <= r; dy++) for (let dx = -r; dx <= r; dx++) {
    if (!inBrush(dx, dy, r)) continue;
    const X = cx + dx, Y = cy + dy; if (X < 0 || Y < 0 || X >= W || Y >= H) continue;
    fn(X, Y);
  }
}
const TOOL_OP = { heat: T_HEAT, cool: T_COOL, settemp: T_SETT, pin: T_PIN, unpin: T_UNPIN, paint: T_PAINT, unpaint: T_UNPAINT, zap: T_ZAP, fire: T_FIRE, attract: T_ATTRACT, repel: T_REPEL, vortex: T_VORTEX, mix: T_MIX, weld: T_WELD };
const AREA_R = () => ui.brush + 4;
const toolQ = []; // queued one-substep tool ops (lines, rectangles)
function decoFloat(c) { return (c & 255) + ((c >> 8) & 255) * 256 + ((c >> 16) & 255) * 65536 || 1; }
function toolOpAt(fx, fy, it, into) {
  const o = into || op;
  if (it.k === 'm') { // eraser or replace
    if (it.id === E) { o.tool = T_ERASE; brushCells(fx, fy, (X, Y) => { occ[Y * W + X] = 0; }); }
    else if (ui.replace) { o.tool = T_REPLACE; o.tmat = it.id; }
    else return false;
    o.tp = [fx, fy]; o.tr = ui.brush - .5 + (ui.shape ? .5 : 0); return true;
  }
  const id = it.id, code = TOOL_OP[id]; if (!code) return false;
  o.tool = code; o.tp = [fx, fy]; o.tr = AREA[id] ? AREA_R() : ui.brush - .5; o.tf = ui.force; o.tset = ui.setT; o.tcol = decoFloat(ui.color);
  return true;
}
function paintAt(fx, fy, it) {
  if (it.k === 't') {
    const id = it.id;
    if (id === 'wind') { const L = Math.hypot(mouse.dvx, mouse.dvy); if (L > .05) airTools.push({ x: fx, y: fy, r: AREA_R(), pow: [mouse.dvx / L * .01 * ui.force, mouse.dvy / L * .01 * ui.force, 0, 0] }); return; }
    if (id === 'push' || id === 'vac') { airTools.push({ x: fx, y: fy, r: AREA_R(), pow: [0, 0, (id === 'push' ? .35 : -.35) * ui.force / 5, 0] }); return; }
    if (id === 'fire') brushCells(fx, fy, (X, Y) => { if (!occ[Y * W + X] && Math.random() < .12) spawn(X + .5, Y + .5, FIRE); });
    return;
  }
  if (it.id === FIRE) { brushCells(fx, fy, (X, Y) => { if (!occ[Y * W + X] && Math.random() < .3) spawn(X + .5, Y + .5, FIRE); }); return; }
  brushCells(fx, fy, (X, Y) => applyCell(X, Y, it));
}
function paintLine(x0, y0, x1, y1, it, queueTools) {
  const L = Math.max(1, Math.ceil(Math.hypot(x1 - x0, y1 - y0)));
  for (let s = 0; s <= L; s++) {
    const x = x0 + (x1 - x0) * s / L, y = y0 + (y1 - y0) * s / L;
    paintAt(x, y, it);
    if (queueTools && s % Math.max(1, ui.brush >> 1) === 0) { const o = {}; if (toolOpAt(x, y, it, o)) toolQ.push(o); }
  }
}
function paintRect(x0, y0, x1, y1, it) {
  const ax = Math.max(0, Math.min(x0, x1) | 0), bx = Math.min(W - 1, Math.max(x0, x1) | 0), ay = Math.max(0, Math.min(y0, y1) | 0), by = Math.min(H - 1, Math.max(y0, y1) | 0);
  const o = {}; if (toolOpAt(0, 0, it, o)) { o.rect = [ax, ay, bx + 1, by + 1]; toolQ.push(o); if (it.k === 'm' && it.id === E) for (let y = ay; y <= by; y++) for (let x = ax; x <= bx; x++) occ[y * W + x] = 0; }
  if (it.k === 'm' && it.id !== E) for (let y = ay; y <= by; y++) for (let x = ax; x <= bx; x++) { if (!occ[y * W + x] || ui.replace) spawnMat(x, y, it.id, true); }
}
function floodFill(x, y, it) {
  if (it.k !== 'm' || it.id === E) return;
  const start = (y | 0) * W + (x | 0); if (start < 0 || start >= W * H) return;
  if (occ[start]) { flash('채우기는 빈 곳을 눌러야 해요. 둘러싸인 빈 공간이 통째로 채워져요.'); return; }
  const seenF = new Uint8Array(W * H), st = [start]; seenF[start] = 1; let count = 0;
  while (st.length && count < 40000) {
    const c = st.pop(); spawnMat(c % W, (c / W) | 0, it.id, false); count++;
    const cx = c % W, cy = (c / W) | 0;
    for (const j of [cx > 0 ? c - 1 : -1, cx < W - 1 ? c + 1 : -1, cy > 0 ? c - W : -1, cy < H - 1 ? c + W : -1]) if (j >= 0 && !seenF[j] && !occ[j]) { seenF[j] = 1; st.push(j); }
  }
}

// ───────────────────────── picking, launching, ammo ─────────────────────────
const rbMat = s => rb.Q[s * 4] | 0, rbGroup = s => rb.R[s * 4], rbFlags = s => rb.R[s * 4 + 1] | 0;
function findSolid(fx, fy, rad) {
  const cx = fx | 0, cy = fy | 0;
  for (let r = 0; r <= rad; r++) for (let dy = -r; dy <= r; dy++) for (let dx = -r; dx <= r; dx++) {
    const X = cx + dx, Y = cy + dy; if (X < 0 || Y < 0 || X >= W || Y >= H) continue;
    const s = cellIdx[Y * W + X]; if (s < 0) continue; const t = rbMat(s);
    if (KIND[t] === K_SOLID && !ALWAYS_PIN(t) && rbGroup(s) > 0) return s;
  }
  return -1;
}
function groupSlots(g) { const out = []; for (let s = 0; s < highWater; s++) if (rb.Q[s * 4] !== 0 && Math.abs(rb.R[s * 4] - g) < .5) out.push(s); return out; }
function rectSlots(g) { const out = []; for (let s = 0; s < highWater; s++) { const t = rb.Q[s * 4] | 0; if (!t) continue; const x = rb.P[s * 4], y = rb.P[s * 4 + 1]; if (x >= g.x0 && x < g.x1 + 1 && y >= g.y0 && y < g.y1 + 1 && (KIND[t] === K_SOLID || KIND[t] === K_POWDER) && !ALWAYS_PIN(t) && MATS[t].hp !== Infinity) out.push(s); } return out; }
const VMAX = PHYS.VMAX;
const spdOf = p => p / 40 * VMAX * .98;
const perSec = v => v * ui.sub * 60;
function spdLabel(p) { return `초속 ${Math.round(perSec(spdOf(p)))}칸`; }
function launchSpeed(dx, dy) { if (ui.fixedSpeed) return spdOf(ui.power); const L = Math.hypot(dx, dy); return Math.min(spdOf(ui.power), spdOf(ui.power) * L / 45); }
function registerAmmo(slots) {
  if (!slots.length) return;
  const seen = new Map();
  for (const s of slots) { const k = (rb.P[s * 4 + 1] | 0) * W + (rb.P[s * 4] | 0); if (!seen.has(k)) seen.set(k, s); }
  let sx = 0, sy = 0, mass = 0, n = 0;
  for (const [k] of seen) { sx += k % W; sy += (k / W) | 0; n++; }
  sx = Math.round(sx / n); sy = Math.round(sy / n);
  const list = [], counts = {};
  for (const [k, s] of seen) { const t = rbMat(s); list.push([k % W - sx, ((k / W) | 0) - sy, t]); counts[t] = (counts[t] || 0) + 1; mass += Math.min(40, MATS[t].dens); }
  let minx = 1e9, miny = 1e9, maxx = -1e9, maxy = -1e9;
  for (const [dx, dy] of list) { minx = Math.min(minx, dx); maxx = Math.max(maxx, dx); miny = Math.min(miny, dy); maxy = Math.max(maxy, dy); }
  const kinds = Object.keys(counts).sort((a, b) => counts[b] - counts[a]);
  const name = kinds.length > 1 ? '복합 탄(' + kinds.slice(0, 3).map(k => MATS[k].name).join('+') + ')' : MATS[kinds[0]].name + ' 탄';
  ammo = { cells: list, minx, miny, w: maxx - minx + 1, h: maxy - miny + 1, mass, name };
  renderAmmo();
}
function launchObject(slot, dx, dy) {
  if (slot < 0) return;
  const g = rbGroup(slot), slots = groupSlots(g);
  if (slots.some(s => rbFlags(s) & F_PIN)) { flash('고정된 물체는 발사할 수 없어요. 핀 뽑기로 먼저 풀어 주세요.'); return; }
  const sp = launchSpeed(dx, dy), L = Math.hypot(dx, dy) || 1; if (sp < .005) return;
  registerAmmo(slots);
  pendingOnce.launch = { kind: 1, group: g, vel: [dx / L * sp, dy / L * sp] };
  startShot(g, ammo.name + ` (입자 ${slots.length}개)`, [dx / L * sp, dy / L * sp]);
}
function launchGroup(g, dx, dy) {
  const slots = rectSlots(g); if (!slots.length) { flash('상자 안에 날릴 고체가 없어요.'); return; }
  const sp = launchSpeed(dx, dy), L = Math.hypot(dx, dy) || 1; if (sp < .005) return;
  registerAmmo(slots);
  const ng = ++groupSeq, v = [dx / L * sp, dy / L * sp];
  pendingOnce.launch = { kind: 2, rect: [g.x0, g.y0, g.x1 + 1, g.y1 + 1], newGroup: ng, vel: v };
  startShot(ng, ammo.name + ` (입자 ${slots.length}개)`, v);
}
function fireAmmo(x, y, dx, dy) {
  if (!ammo) return false;
  const sp = launchSpeed(dx, dy), L = Math.hypot(dx, dy) || 1; if (sp < .005) return true;
  const g = ++groupSeq, v = [dx / L * sp, dy / L * sp]; let n = 0;
  for (const [ax, ay, t] of ammo.cells) {
    const X = (x | 0) + ax, Y = (y | 0) + ay; if (X < 0 || Y < 0 || X >= W || Y >= H) continue;
    if (occ[Y * W + X]) continue;
    if (spawn(X + .5, Y + .5, t, { group: g, vx: v[0], vy: v[1] }) >= 0) n++;
  }
  if (n) startShot(g, ammo.name + ` (입자 ${n}개)`, v);
  return true;
}

// ───────────────────────── shot records ─────────────────────────
const shots = []; let lastShot = null;
function startShot(group, name, v0) { shots.unshift({ group, name, v0, t0: frameNo, n0: 0, x0: null, y0: null, maxT: 0, maxSp: Math.hypot(v0[0], v0[1]), ric: false, touched: [], sp: Math.hypot(v0[0], v0[1]), cx: 0, cy: 0, n: 0, lost: 0 }); if (shots.length > 4) shots.length = 4; }
function trackShots() {
  for (let k = shots.length - 1; k >= 0; k--) {
    const sh = shots[k]; if (rb.frame < sh.t0 + 1) continue;
    let n = 0, cx = 0, cy = 0, vx = 0, vy = 0, maxT = sh.maxT, broken = 0, front = -1, fbest = -1e9;
    const ux = sh.v0[0] / (Math.hypot(sh.v0[0], sh.v0[1]) || 1), uy = sh.v0[1] / (Math.hypot(sh.v0[0], sh.v0[1]) || 1);
    for (let s = 0; s < highWater; s++) {
      if (rb.Q[s * 4] === 0 || Math.abs(rb.R[s * 4] - sh.group) > .5) continue;
      const x = rb.P[s * 4], y = rb.P[s * 4 + 1];
      n++; cx += x; cy += y; vx += rb.P[s * 4 + 2]; vy += rb.P[s * 4 + 3];
      if (rb.Q[s * 4 + 1] > maxT) maxT = rb.Q[s * 4 + 1];
      if (rbFlags(s) & F_BROKEN) broken++;
      const pr = x * ux + y * uy; if (pr > fbest) { fbest = pr; front = s; }
    }
    if (!sh.n0) { if (!n) continue; sh.n0 = n; sh.x0 = cx / n; sh.y0 = cy / n; }
    sh.maxT = maxT;
    if (n) {
      cx /= n; cy /= n; vx /= n; vy /= n; const sp = Math.hypot(vx, vy);
      sh.maxSp = Math.max(sh.maxSp, sp); sh.sp = sp; sh.cx = cx; sh.cy = cy; sh.n = n; sh.lost = broken;
      const ang = Math.acos(Math.max(-1, Math.min(1, (vx * ux + vy * uy) / (sp || 1)))) * 180 / Math.PI;
      if (ang > 55 && sp > .25 * Math.hypot(sh.v0[0], sh.v0[1]) && !sh.ric) sh.ric = Math.round(ang);
      if (front >= 0) { // what is right in front of the nose
        const fx = rb.P[front * 4], fy = rb.P[front * 4 + 1];
        for (let d = 1; d <= 3; d++) {
          const X = (fx + ux * d) | 0, Y = (fy + uy * d) | 0; if (X < 0 || Y < 0 || X >= W || Y >= H) break;
          const s2 = cellIdx[Y * W + X]; if (s2 < 0 || Math.abs(rbGroup(s2) - sh.group) < .5) continue;
          const t = rbMat(s2); if (KIND[t] === K_SOLID && sh.touched[sh.touched.length - 1] !== t && sh.touched.length < 8) sh.touched.push(t);
          break;
        }
      }
    }
    const age = rb.frame - sh.t0;
    if (!n || (age > 20 && sh.sp < VMAX * .015) || age > 1200) {
      let stop = !n ? '화면 밖으로 나갔거나 다 부서짐' : '멈춤';
      if (n && sh.touched.length) stop = MATS[sh.touched[sh.touched.length - 1]].name + '에 막혀 멈춤';
      if (n && age > 1200) stop = '계속 움직이는 중이라 기록 마감';
      lastShot = Object.assign({}, sh, { stop, dist: n ? Math.hypot(sh.cx - sh.x0, sh.cy - sh.y0) : null });
      shots.splice(k, 1); renderShot();
    }
  }
}
function renderShot() {
  const L = lastShot; if (!L) return;
  const bits = [`발사 초속 ${Math.round(perSec(Math.hypot(L.v0[0], L.v0[1])))}칸`];
  if (L.touched.length) bits.push('닿은 재질 ' + L.touched.map(t => MATS[t].name).join(' → '));
  if (L.ric) bits.push(`튕겨 나감(꺾인 각 ${L.ric}°)`);
  if (L.dist != null) bits.push(`날아간 거리 ${Math.round(L.dist)}칸`);
  if (L.n0) bits.push(`부서진 탄 입자 ${Math.round(L.lost / L.n0 * 100)}%`);
  if (L.maxT > 60) bits.push(`최고 ${Math.round(L.maxT)}°C`);
  shotEl.innerHTML = `<em>${L.name}</em> · ` + bits.join(' · ') + ` · ${L.stop}`;
}

// ───────────────────────── stamps ─────────────────────────
function copyStamp(x0, y0, x1, y1) {
  const ax = Math.max(0, Math.min(x0, x1) | 0), bx = Math.min(W - 1, Math.max(x0, x1) | 0), ay = Math.max(0, Math.min(y0, y1) | 0), by = Math.min(H - 1, Math.max(y0, y1) | 0);
  const w = bx - ax + 1, h = by - ay + 1; if (w < 2 || h < 2) return;
  readSync();
  const cells = [], seen = new Set();
  for (let s = 0; s < highWater; s++) {
    const t = rb.Q[s * 4] | 0; if (!t) continue;
    const X = rb.P[s * 4] | 0, Y = rb.P[s * 4 + 1] | 0; if (X < ax || X > bx || Y < ay || Y > by) continue;
    const key = Y * W + X; if (seen.has(key)) continue; seen.add(key);
    cells.push({ x: X - ax, y: Y - ay, t, f: rbFlags(s) & (F_PIN | F_BROKEN), o: rbGroup(s), T: rb.Q[s * 4 + 1], l: rb.Q[s * 4 + 3], hp: rb.Q[s * 4 + 2], d: rb.R[s * 4 + 3] });
  }
  stampClip = { w, h, cells }; buildStampCanvas();
  flash(`${w}×${h} 영역(입자 ${cells.length}개)을 복사했어요. L을 누르면 붙일 수 있어요.`);
}
function rotateStamp() {
  if (!stampClip) return;
  const { w, h, cells } = stampClip;
  stampClip = { w: h, h: w, cells: cells.map(c => Object.assign({}, c, { x: h - 1 - c.y, y: c.x })) };
  buildStampCanvas();
}
function buildStampCanvas() {
  stampCanvas = document.createElement('canvas'); stampCanvas.width = stampClip.w; stampCanvas.height = stampClip.h;
  const g = stampCanvas.getContext('2d'); for (const c of stampClip.cells) { g.fillStyle = `rgb(${MATS[c.t].c.join(',')})`; g.fillRect(c.x, c.y, 1, 1); }
}
function pasteStamp(cx, cy) {
  snapshot();
  const ox = Math.round(cx - stampClip.w / 2), oy = Math.round(cy - stampClip.h / 2), map = new Map();
  for (const c of stampClip.cells) {
    const X = ox + c.x, Y = oy + c.y; if (X < 0 || Y < 0 || X >= W || Y >= H) continue;
    let g = 0; if (c.o > .5) { if (!map.has(c.o)) map.set(c.o, ++groupSeq); g = map.get(c.o); }
    spawn(X + .5, Y + .5, c.t, { group: g, flags: c.f, temp: c.T, aux: c.l, hp: c.hp, deco: c.d });
  }
}
function setStampMode(mode) { stampMode = mode; updateModeTag(); }

// ───────────────────────── save codes ─────────────────────────
async function encodeWorld() {
  readSync();
  const live = []; for (let s = 0; s < highWater; s++) if (rb.Q[s * 4] !== 0) live.push(s);
  const n = live.length, gmap = new Map();
  const cols = { x: new Uint16Array(n), y: new Uint16Array(n), vx: new Int16Array(n), vy: new Int16Array(n), t: new Uint8Array(n), T: new Int16Array(n), hp: new Uint8Array(n), aux: new Int16Array(n), g: new Uint16Array(n), f: new Uint8Array(n), e: new Uint8Array(n), d: new Uint32Array(n) };
  live.forEach((s, k) => {
    const t = rb.Q[s * 4] | 0, m = MATS[t];
    cols.x[k] = Math.round(rb.P[s * 4] * 64); cols.y[k] = Math.round(rb.P[s * 4 + 1] * 64);
    cols.vx[k] = Math.round(rb.P[s * 4 + 2] * 60000); cols.vy[k] = Math.round(rb.P[s * 4 + 3] * 60000);
    cols.t[k] = t; cols.T[k] = Math.max(-32000, Math.min(32000, Math.round(rb.Q[s * 4 + 1])));
    cols.hp[k] = m.hp === Infinity ? 255 : Math.max(0, Math.min(254, Math.round(rb.Q[s * 4 + 2] / (m.hp || 1) * 254)));
    cols.aux[k] = Math.max(-32000, Math.min(32000, Math.round(rb.Q[s * 4 + 3])));
    const g = rb.R[s * 4]; if (g > .5 && !gmap.has(g)) gmap.set(g, gmap.size + 1); cols.g[k] = g > .5 ? gmap.get(g) : 0;
    cols.f[k] = rbFlags(s) & (F_PIN | F_BURN | F_BROKEN); cols.e[k] = rb.R[s * 4 + 2] | 0; cols.d[k] = rb.R[s * 4 + 3] >>> 0;
  });
  const parts = [cols.x, cols.y, cols.vx, cols.vy, cols.t, cols.T, cols.hp, cols.aux, cols.g, cols.f, cols.e, cols.d];
  let total = 12; for (const p of parts) total += p.byteLength;
  const raw = new Uint8Array(total), dv = new DataView(raw.buffer);
  raw.set([83, 76, 53, 0]); dv.setUint32(4, n, true); dv.setUint32(8, 0, true);
  let o = 12; for (const p of parts) { raw.set(new Uint8Array(p.buffer), o); o += p.byteLength; }
  if (window.CompressionStream) {
    const cs = new Blob([raw]).stream().pipeThrough(new CompressionStream('deflate'));
    return 'G' + b64(new Uint8Array(await new Response(cs).arrayBuffer()));
  }
  return 'H' + b64(raw);
}
async function decodeWorld(code) {
  code = code.trim();
  if (code[0] === 'Z' || code[0] === 'R') throw new Error('old');
  let bytes = unb64(code.slice(1));
  if (code[0] === 'G') { const ds = new Blob([bytes]).stream().pipeThrough(new DecompressionStream('deflate')); bytes = new Uint8Array(await new Response(ds).arrayBuffer()); }
  else if (code[0] !== 'H') throw new Error('bad');
  if (bytes[0] !== 83 || bytes[1] !== 76 || bytes[2] !== 53) throw new Error('bad');
  const buf = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength), dv = new DataView(buf);
  const n = dv.getUint32(4, true); let o = 12;
  const take = (C, sz) => { const a = new C(buf.slice(o, o + n * sz)); o += n * sz; return a; };
  const x = take(Uint16Array, 2), y = take(Uint16Array, 2), vx = take(Int16Array, 2), vy = take(Int16Array, 2), t = take(Uint8Array, 1), T = take(Int16Array, 2), hp = take(Uint8Array, 1), aux = take(Int16Array, 2), g = take(Uint16Array, 2), f = take(Uint8Array, 1), e = take(Uint8Array, 1), d = take(Uint32Array, 4);
  resetWorld();
  const gbase = groupSeq; let gmax = 0;
  for (let k = 0; k < n; k++) {
    const m = MATS[t[k]]; if (!m || !t[k]) continue;
    spawn(x[k] / 64, y[k] / 64, t[k], { vx: vx[k] / 60000, vy: vy[k] / 60000, temp: T[k], hp: m.hp === Infinity ? 1e6 : hp[k] / 254 * m.hp, aux: aux[k], group: g[k] ? gbase + g[k] : 0, flags: f[k], elec: e[k], deco: d[k] });
    gmax = Math.max(gmax, g[k]);
  }
  groupSeq = gbase + gmax + 1;
  flushSpawns();
}
function b64(u8) { let s = ''; for (let i = 0; i < u8.length; i += 0x8000) s += String.fromCharCode.apply(null, u8.subarray(i, i + 0x8000)); return btoa(s); }
function unb64(s) { const b = atob(s.replace(/\s+/g, '')); const u = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) u[i] = b.charCodeAt(i); return u; }
const LS = 'shardlab.gpu.save.';
function lsGet(k) { try { return localStorage.getItem(k); } catch (e) { return null; } }
function lsSet(k, v) { try { localStorage.setItem(k, v); return true; } catch (e) { return false; } }
function thumb() { draw(); const c = document.createElement('canvas'); c.width = 160; c.height = 90; const g = c.getContext('2d'); g.imageSmoothingEnabled = false; g.drawImage(cv, 0, 0, 160, 90); return c.toDataURL('image/png'); }
const modal = document.getElementById('saveModal'), saveGrid = document.getElementById('saveGrid'), codeBox = document.getElementById('codeBox'), codeMsg = document.getElementById('codeMsg');
let wasPaused = false;
function openSave() { wasPaused = ui.paused; setPaused(true); renderSaves(); modal.hidden = false; document.getElementById('saveClose').focus(); }
function closeSave() { modal.hidden = true; setPaused(wasPaused); }
function renderSaves() {
  saveGrid.innerHTML = '';
  for (let k = 1; k <= 6; k++) {
    let meta = null; try { meta = JSON.parse(lsGet(LS + k + '.meta') || 'null'); } catch (e) {}
    const d = document.createElement('div'); d.className = 'save';
    d.innerHTML = (meta ? `<img alt="${k}번 칸 미리보기" src="${meta.thumb}">` : '<div class="empty">빈 칸</div>') +
      `<div class="meta">${k}번 칸 · ${meta ? new Date(meta.time).toLocaleString('ko-KR', { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit' }) : '저장 없음'}</div>` +
      `<div class="acts"><button class="btn" type="button" data-a="save">여기에 저장</button><button class="btn" type="button" data-a="load" ${meta ? '' : 'disabled'}>불러오기</button></div>`;
    d.querySelector('[data-a=save]').onclick = async () => {
      const code = await encodeWorld();
      const ok = lsSet(LS + k, code) && lsSet(LS + k + '.meta', JSON.stringify({ time: Date.now(), thumb: thumb() }));
      if (!ok) codeMsg.textContent = '이 브라우저 저장 공간이 모자라거나 막혀 있어요. 공유 코드를 복사해 두세요.';
      renderSaves();
    };
    d.querySelector('[data-a=load]').onclick = async () => {
      const code = lsGet(LS + k); if (!code) return;
      snapshot(); try { await decodeWorld(code); closeSave(); flash(`${k}번 칸을 불러왔어요.`); } catch (e) { codeMsg.textContent = '저장 내용을 읽지 못했어요.'; }
    };
    saveGrid.appendChild(d);
  }
}
document.getElementById('saveOpen').onclick = openSave;
document.getElementById('saveClose').onclick = closeSave;
modal.onclick = e => { if (e.target === modal) closeSave(); };
document.getElementById('codeMake').onclick = async () => { codeBox.value = await encodeWorld(); codeMsg.textContent = `코드 길이 ${codeBox.value.length.toLocaleString('ko-KR')}자. 복사해서 보관하거나 보내세요.`; };
document.getElementById('codeCopy').onclick = async () => {
  if (!codeBox.value) codeBox.value = await encodeWorld();
  try { await navigator.clipboard.writeText(codeBox.value); codeMsg.textContent = '복사했어요.'; }
  catch (e) { codeBox.select(); codeMsg.textContent = '자동 복사가 막혀 있어요. 선택된 코드를 Ctrl+C로 복사하세요.'; }
};
document.getElementById('codeLoad').onclick = async () => {
  if (!codeBox.value.trim()) { codeMsg.textContent = '먼저 코드를 붙여 넣으세요.'; return; }
  snapshot();
  try { await decodeWorld(codeBox.value); closeSave(); flash('코드에서 불러왔어요.'); }
  catch (e) { codeMsg.textContent = e.message === 'old' ? '예전 격자판(v4)의 코드예요. 입자 엔진에서는 읽을 수 없어요. 보관해 둔 격자판 파일에서 열어 주세요.' : '코드를 읽지 못했어요. 처음부터 끝까지 빠짐없이 붙여 넣었는지 확인해 주세요.'; }
};

// ───────────────────────── UI wiring ─────────────────────────
function segWire(id, fn) { document.getElementById(id).onclick = e => { const v = e.target.closest('button')?.dataset.v; if (v != null) fn(v); }; }
function segSet(id, v) { for (const b of document.querySelectorAll('#' + id + ' button')) b.setAttribute('aria-pressed', b.dataset.v === String(v)); }
function setPinMode(v) { ui.pinMode = +v; segSet('pinMode', ui.pinMode); renderOpts(); }
function setShape(v) { ui.shape = +v; segSet('shapeSeg', ui.shape); }
function setGrav(v) { gravDir = +v; segSet('gravSeg', +v); }
function setEdge(v) { edgeMode = +v; segSet('edgeSeg', +v); }
const VIEWS = { 1: '기본', 2: '압력', 3: '공기 흐름', 4: '열화상' };
function setView(v) { view = +v; segSet('viewSeg', view); updateModeTag(); }
function updateModeTag() {
  const tag = document.getElementById('modeTag');
  tag.textContent = stampMode === 'select' ? '영역 복사: 끌어서 고르세요 (Esc 취소)' : stampMode === 'place' ? '붙이기: 클릭해서 놓기 · R 회전 · Esc 취소' : `보기 ${view} · ${VIEWS[view]}`;
}
document.getElementById('replaceChk').onchange = e => { ui.replace = e.target.checked; };
document.getElementById('gridChk').onchange = e => { ui.grid = e.target.checked; };
segWire('pinMode', setPinMode); segWire('shapeSeg', setShape); segWire('gravSeg', setGrav); segWire('edgeSeg', setEdge); segWire('viewSeg', setView);
const brushEl = document.getElementById('brush'), brushOut = document.getElementById('brushOut');
function setBrush(v) { ui.brush = Math.max(1, Math.min(30, v)); brushEl.value = ui.brush; brushOut.textContent = ui.brush; }
brushEl.oninput = () => setBrush(+brushEl.value);
const playBtn = document.getElementById('play');
function setPaused(p) { ui.paused = p; playBtn.innerHTML = (p ? '재생' : '일시정지') + ' <kbd>Space</kbd>'; }
playBtn.onclick = () => setPaused(!ui.paused);
let stepOnce = 0;
document.getElementById('stepBtn').onclick = () => { setPaused(true); stepOnce = ui.sub; };
document.getElementById('undoBtn').onclick = undo;
const speedEl = document.getElementById('speed'), speedOut = document.getElementById('speedOut');
function setSpeed(v) { ui.speed = Math.max(0, Math.min(200, Math.round(v))); speedEl.value = ui.speed; speedOut.textContent = ui.speed + '%'; }
speedEl.oninput = () => setSpeed(+speedEl.value);
document.getElementById('loadScene').onclick = () => { snapshot(); loadScene(document.getElementById('scene').value); };
document.getElementById('scene').onchange = e => { snapshot(); loadScene(e.target.value); };
document.getElementById('clearAll').onclick = () => { snapshot(); loadScene('blank'); };

// ───────────────────────── input ─────────────────────────
let strokePts = [];
function toSim(e) { const r = cv.getBoundingClientRect(); return [(e.clientX - r.left) / r.width * W, (e.clientY - r.top) / r.height * H]; }
cv.addEventListener('contextmenu', e => e.preventDefault());
cv.addEventListener('pointerdown', e => {
  cv.setPointerCapture(e.pointerId);
  const [x, y] = toSim(e);
  hideHint(); full = false;
  Object.assign(mouse, { x, y, sx: x, sy: y, lx: x, ly: y, down: true, btn: e.button, dvx: 0, dvy: 0, autoT: 0 });
  if (stampMode === 'place') { if (e.button === 2) setStampMode(null); else { pasteStamp(x, y); setStampMode(null); } mouse.down = false; return; }
  if (stampMode === 'select') { mouse.mode = 'stamp'; return; }
  if (e.button === 1 || (e.button === 0 && e.altKey)) { // eyedropper
    e.preventDefault(); const s = cellIdx[(y | 0) * W + (x | 0)]; if (s >= 0) setItem('L', m(rbMat(s))); mouse.down = false; return;
  }
  const it = e.button === 2 ? ui.R : ui.L; mouse.item = it;
  strokeOid = ++groupSeq; strokePts = [[x, y]];
  if (it.k === 't' && !TOOLS[it.id].brush) {
    mouse.mode = 'click';
    if (it.id === 'boom') { snapshot(); pendingBoom.push({ x, y, r: ui.boom, pow: [ui.boom * 2.2, ui.boom * 6, 0, 0] }); airTools.push({ x, y, r: ui.boom * 1.4, pow: [0, 0, ui.boom * .5, 0] }); }
    else if (it.id === 'grab') {
      const s = findSolid(x, y, 3);
      if (s >= 0) { const g = rbGroup(s); if (groupSlots(g).some(q => rbFlags(q) & F_PIN)) flash('고정된 덩어리는 잡을 수 없어요. 핀 뽑기로 먼저 풀어 주세요.'); else { op.grabIdx = s; op.grabGroup = g; op.grabT = [x, y]; } }
    } else if (it.id === 'launch' && ui.lmode === 1) {
      if (lgroup && x >= lgroup.x0 - 1 && x <= lgroup.x1 + 2 && y >= lgroup.y0 - 1 && y <= lgroup.y1 + 2) launchSel = -2;
      else { lgroup = null; launchSel = -1; mouse.mode = 'lsel'; }
    } else if (it.id === 'launch') {
      launchSel = findSolid(x, y, 2); launchGroupId = launchSel >= 0 ? rbGroup(launchSel) : 0;
      if (launchSel < 0 && !ammo) flash('먼저 그린 물체를 눌러서 끌었다 놓아 보세요. 한 번 쏜 모양은 탄으로 등록돼요.');
    }
    return;
  }
  snapshot();
  if (e.ctrlKey && e.shiftKey) { mouse.mode = 'fill'; floodFill(x, y, it); mouse.down = false; return; }
  if (e.shiftKey) { mouse.mode = 'line'; return; }
  if (e.ctrlKey || e.metaKey) { mouse.mode = 'rect'; return; }
  mouse.mode = 'free';
  paintAt(x, y, it);
});
cv.addEventListener('pointermove', e => {
  const [x, y] = toSim(e);
  mouse.inside = true;
  if (mouse.down) {
    mouse.dvx = mouse.dvx * .6 + (x - mouse.lx) * .4; mouse.dvy = mouse.dvy * .6 + (y - mouse.ly) * .4;
    if (mouse.mode === 'free') { paintLine(mouse.lx, mouse.ly, x, y, mouse.item, true); strokePts.push([x, y]); }
  }
  mouse.lx = x; mouse.ly = y; mouse.x = x; mouse.y = y;
  if (op.grabIdx >= 0) op.grabT = [x, y];
}, { passive: true });
let strokeRelease = 0;
function endPointer() {
  if (!mouse.down) return;
  mouse.down = false;
  if (strokeRelease) { flushSpawns(); pendingOnce.launch = { kind: 1, group: strokeRelease, vel: [0, 0] }; strokeRelease = 0; }
  const it = mouse.item, x = mouse.x, y = mouse.y;
  if (mouse.mode === 'stamp') { copyStamp(mouse.sx, mouse.sy, x, y); setStampMode(null); }
  else if (mouse.mode === 'lsel') {
    const g = { x0: Math.max(0, Math.min(mouse.sx, x) | 0), x1: Math.min(W - 1, Math.max(mouse.sx, x) | 0), y0: Math.max(0, Math.min(mouse.sy, y) | 0), y1: Math.min(H - 1, Math.max(mouse.sy, y) | 0) };
    const n = rectSlots(g).length;
    if (!n) { lgroup = null; flash('상자 안에 날릴 수 있는 고체나 가루가 없어요. 벽, 장치는 빠져요.'); }
    else { lgroup = g; flash(`입자 ${n}개를 묶었어요. 상자 안을 눌러 날릴 방향으로 끌었다 놓으세요. 맞닿은 것끼리는 용접돼요.`); }
  }
  else if (mouse.mode === 'line') { paintLine(mouse.sx, mouse.sy, x, y, it, true); }
  else if (mouse.mode === 'rect') paintRect(mouse.sx, mouse.sy, x, y, it);
  else if (it && it.k === 't' && it.id === 'launch') {
    const dx = x - mouse.sx, dy = y - mouse.sy;
    if (Math.hypot(dx, dy) < 2) { if (launchSel !== -1 || ammo) flash('누른 채로 날릴 방향으로 끌었다가 놓으세요.'); }
    else if (launchSel === -2 && lgroup) { snapshot(); launchGroup(lgroup, dx, dy); lgroup = null; }
    else if (launchSel >= 0) { snapshot(); launchObject(launchSel, dx, dy); }
    else if (!ui.auto) { snapshot(); fireAmmo(mouse.sx, mouse.sy, dx, dy); }
    launchSel = -1;
  }
  if (it && it.k === 't' && it.id === 'weld') { // merge every group the stroke touched into one
    const gs = new Set();
    for (const [px, py] of strokePts) brushCells(px, py, (X, Y) => { const s = cellIdx[Y * W + X]; if (s >= 0 && KIND[rbMat(s)] === K_SOLID && rbGroup(s) > .5) gs.add(rbGroup(s)); });
    if (gs.size) { pendingOnce.rel = { from: [...gs].slice(0, 16), to: strokeOid }; toolQ.push({ tool: T_WELD, tp: [mouse.x, mouse.y], tr: .1, tf: 5, tset: 0, tcol: 0, tmat: 0 }); }
  }
  op.grabIdx = -1;
}
cv.addEventListener('pointerup', endPointer);
cv.addEventListener('pointercancel', endPointer);
cv.addEventListener('pointerleave', () => { mouse.inside = false; });
cv.addEventListener('wheel', e => { e.preventDefault(); setBrush(ui.brush + (e.deltaY < 0 ? 1 : -1)); }, { passive: false });
cv.addEventListener('auxclick', e => e.preventDefault());
function toolTick() {
  op.tool = 0;
  if (!mouse.down) return;
  const it = mouse.item;
  if (mouse.mode === 'free') {
    toolOpAt(mouse.x, mouse.y, it);
    if (!(it.k === 'm' && KIND[it.id] === K_SOLID)) paintAt(mouse.x, mouse.y, it);
  } else if (mouse.mode === 'click' && it && it.id === 'launch' && ui.auto && launchSel === -1 && ui.lmode === 0 && ammo) {
    const dx = mouse.x - mouse.sx, dy = mouse.y - mouse.sy;
    if (Math.hypot(dx, dy) > 3 && (mouse.autoT++ % 8) === 0) fireAmmo(mouse.sx, mouse.sy, dx, dy);
  }
}
function brushOutline(x, y, r) {
  ctx.beginPath();
  if (ui.shape === 1) ctx.rect((x - r - .5) * S, (y - r - .5) * S, (2 * r + 1) * S, (2 * r + 1) * S);
  else if (ui.shape === 2) { ctx.moveTo(x * S, (y - r - .5) * S); ctx.lineTo((x + r + .5) * S, (y + r + .5) * S); ctx.lineTo((x - r - .5) * S, (y + r + .5) * S); ctx.closePath(); }
  else ctx.arc(x * S, y * S, Math.max(1, r + .5) * S, 0, 7);
  ctx.stroke();
}
function drawOverlay() {
  ctx.clearRect(0, 0, ov.width, ov.height);
  ctx.lineWidth = 1.5;
  const x = mouse.x, y = mouse.y;
  if (stampMode === 'place' && stampClip && mouse.inside) {
    const ox = Math.round(x - stampClip.w / 2), oy = Math.round(y - stampClip.h / 2);
    ctx.imageSmoothingEnabled = false;
    ctx.globalAlpha = .6; ctx.drawImage(stampCanvas, ox * S, oy * S, stampClip.w * S, stampClip.h * S); ctx.globalAlpha = 1;
    ctx.strokeStyle = 'rgba(111,179,224,.9)'; ctx.setLineDash([8, 6]); ctx.strokeRect(ox * S, oy * S, stampClip.w * S, stampClip.h * S); ctx.setLineDash([]);
    return;
  }
  if (lgroup || (mouse.down && mouse.mode === 'lsel')) {
    const g = lgroup || { x0: Math.min(mouse.sx, x), y0: Math.min(mouse.sy, y), x1: Math.max(mouse.sx, x) - 1, y1: Math.max(mouse.sy, y) - 1 };
    ctx.strokeStyle = 'rgba(240,172,46,.95)'; ctx.setLineDash([8, 6]); ctx.strokeRect(g.x0 * S, g.y0 * S, (g.x1 - g.x0 + 1) * S, (g.y1 - g.y0 + 1) * S); ctx.setLineDash([]);
    if (lgroup) { ctx.fillStyle = 'rgba(240,172,46,.3)'; for (const s of rectSlots(lgroup)) ctx.fillRect((rb.P[s * 4] | 0) * S, (rb.P[s * 4 + 1] | 0) * S, S, S); }
    if (mouse.down && mouse.mode === 'lsel') return;
  }
  if (mouse.down && mouse.mode === 'stamp') {
    ctx.strokeStyle = 'rgba(111,179,224,.9)'; ctx.setLineDash([8, 6]);
    ctx.strokeRect(Math.min(mouse.sx, x) * S, Math.min(mouse.sy, y) * S, Math.abs(x - mouse.sx) * S, Math.abs(y - mouse.sy) * S); ctx.setLineDash([]);
    return;
  }
  if (!mouse.inside && !mouse.down) return;
  const it = mouse.down ? mouse.item : ui.L;
  if (mouse.down && mouse.mode === 'line') { ctx.strokeStyle = 'rgba(255,255,255,.7)'; ctx.lineWidth = Math.max(1, ui.brush * 2 - 1) * S; ctx.globalAlpha = .35; ctx.beginPath(); ctx.moveTo(mouse.sx * S, mouse.sy * S); ctx.lineTo(x * S, y * S); ctx.stroke(); ctx.globalAlpha = 1; ctx.lineWidth = 1.5; }
  if (mouse.down && mouse.mode === 'rect') { ctx.strokeStyle = 'rgba(255,255,255,.8)'; ctx.strokeRect(Math.min(mouse.sx, x) * S, Math.min(mouse.sy, y) * S, Math.abs(x - mouse.sx) * S, Math.abs(y - mouse.sy) * S); }
  if (it && it.k === 't' && it.id === 'launch') {
    if (mouse.down && mouse.mode === 'click') {
      const dx = x - mouse.sx, dy = y - mouse.sy, L = Math.hypot(dx, dy);
      if (launchSel >= 0) {
        ctx.fillStyle = 'rgba(240,172,46,.35)';
        for (const s of groupSlots(launchGroupId)) ctx.fillRect(rb.P[s * 4] * S - S / 2, rb.P[s * 4 + 1] * S - S / 2, S, S);
      } else if (launchSel === -1 && ammo) {
        ctx.fillStyle = 'rgba(240,172,46,.45)';
        for (const [ax, ay] of ammo.cells) ctx.fillRect(((mouse.sx | 0) + ax) * S, ((mouse.sy | 0) + ay) * S, S, S);
      }
      if (L > 2 && (launchSel !== -1 || ammo)) {
        const sp = launchSpeed(dx, dy); let px = mouse.sx, py = mouse.sy, qx = dx / L * sp, qy = dy / L * sp;
        ctx.fillStyle = 'rgba(240,172,46,.9)';
        const g = PHYS.G0 * gravDir;
        for (let k = 0; k < 40 * ui.sub; k++) { qy += g; px += qx; py += qy; if (px < 0 || px > W || py < 0 || py > H) break; if (k % ui.sub === 0) ctx.fillRect(px * S - 2, py * S - 2, 4, 4); }
        ctx.strokeStyle = 'rgba(240,172,46,.9)'; ctx.beginPath(); ctx.moveTo(mouse.sx * S, mouse.sy * S); ctx.lineTo(x * S, y * S); ctx.stroke();
        ctx.font = '600 22px "JetBrains Mono", monospace'; ctx.fillText(`초속 ${Math.round(perSec(sp))}칸`, x * S + 12, y * S - 10);
      }
    } else {
      ctx.strokeStyle = 'rgba(240,172,46,.9)'; ctx.beginPath();
      ctx.moveTo(x * S - 14, y * S); ctx.lineTo(x * S - 5, y * S); ctx.moveTo(x * S + 5, y * S); ctx.lineTo(x * S + 14, y * S);
      ctx.moveTo(x * S, y * S - 14); ctx.lineTo(x * S, y * S - 5); ctx.moveTo(x * S, y * S + 5); ctx.lineTo(x * S, y * S + 14); ctx.stroke();
    }
    return;
  }
  if (op.grabIdx >= 0) {
    const gx = rb.P[op.grabIdx * 4] * S, gy = rb.P[op.grabIdx * 4 + 1] * S;
    ctx.strokeStyle = 'rgba(240,172,46,.9)'; ctx.beginPath(); ctx.moveTo(gx, gy); ctx.lineTo(x * S, y * S); ctx.stroke();
  }
  ctx.strokeStyle = it && it.k === 'm' && it.id === E ? 'rgba(255,106,58,.9)' : 'rgba(255,255,255,.6)';
  if (it && it.k === 't' && it.id === 'boom') { ctx.beginPath(); ctx.arc(x * S, y * S, ui.boom * S, 0, 7); ctx.stroke(); }
  else if (it && it.k === 't' && AREA[it.id]) { ctx.beginPath(); ctx.arc(x * S, y * S, AREA_R() * S, 0, 7); ctx.stroke(); }
  else if (it && isBrush(it)) brushOutline(x | 0, y | 0, ui.brush - 1);
  if (zoomOn && mouse.inside) drawZoom();
}
function drawZoom() {
  const zw = 40, zh = 24, sx = Math.max(0, Math.min(W - zw, Math.round(mouse.x - zw / 2))), sy = Math.max(0, Math.min(H - zh, Math.round(mouse.y - zh / 2)));
  const dw = 480, dh = 288, dx = mouse.x * S > cv.width / 2 ? 16 : cv.width - dw - 16, dy = 16;
  ctx.imageSmoothingEnabled = false;
  ctx.fillStyle = '#000'; ctx.fillRect(dx - 3, dy - 3, dw + 6, dh + 6);
  ctx.drawImage(cv, sx * S, sy * S, zw * S, zh * S, dx, dy, dw, dh);
  ctx.strokeStyle = '#f0ac2e'; ctx.lineWidth = 2; ctx.strokeRect(dx - 2, dy - 2, dw + 4, dh + 4);
  ctx.strokeStyle = 'rgba(240,172,46,.5)'; ctx.strokeRect(sx * S, sy * S, zw * S, zh * S);
}
window.addEventListener('keydown', e => {
  if (e.target.tagName === 'TEXTAREA' || (e.target.tagName === 'INPUT' && e.target.type !== 'range' && e.target.type !== 'checkbox') || e.target.tagName === 'SELECT') return;
  const k = e.key, lk = k.toLowerCase();
  if (!modal.hidden) { if (k === 'Escape') closeSave(); return; }
  if (ptEl && !ptEl.hidden) { if (k === 'Escape' || lk === 'p') closePTable(); return; }
  if ((e.ctrlKey || e.metaKey) && lk === 'z') { e.preventDefault(); undo(); return; }
  if ((e.ctrlKey || e.metaKey) && lk === 's') { e.preventDefault(); openSave(); return; }
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  if (k === ' ') { e.preventDefault(); setPaused(!ui.paused); return; }
  if (k === 'Tab') { e.preventDefault(); setShape((ui.shape + 1) % 3); return; }
  if (k === 'Escape') { setStampMode(null); lgroup = null; return; }
  if (k === '[') { setBrush(ui.brush - 1); return; }
  if (k === ']') { setBrush(ui.brush + 1); return; }
  if (k >= '1' && k <= '5') { setView(+k); return; }
  switch (lk) {
    case 'f': setPaused(true); stepOnce = ui.sub; break;
    case 'w': setGrav(gravDir > 0 ? 0 : gravDir === 0 ? -1 : 1); break;
    case 'q': setPinMode(ui.pinMode ? 0 : 1); break;
    case 'e': e.preventDefault(); searchEl.focus(); searchEl.select(); break;
    case 'z': zoomOn = true; break;
    case 's': setStampMode('select'); break;
    case 'l': if (stampClip) setStampMode('place'); else flash('먼저 S를 누르고 영역을 끌어서 복사하세요.'); break;
    case 'r': if (stampMode === 'place') rotateStamp(); break;
    case 'p': if (ptEl && !ptEl.hidden) closePTable(); else openPTable(); break;
    case 'g': ui.grid = !ui.grid; document.getElementById('gridChk').checked = ui.grid; break;
    case '-': setSpeed(ui.speed - 10); break;
    case '=': case '+': setSpeed(ui.speed + 10); break;
    case 'h': ui.hud = !ui.hud; document.getElementById('app').classList.toggle('nohud', !ui.hud); break;
  }
});
window.addEventListener('keyup', e => { if (e.key.toLowerCase() === 'z') zoomOn = false; });
window.addEventListener('blur', () => { zoomOn = false; });

// ───────────────────────── status ─────────────────────────
const hoverEl = document.getElementById('hover'), shotEl = document.getElementById('shot'), perfEl = document.getElementById('perf'), hintEl = document.getElementById('hint');
let flashT = 0;
function flash(msg) { hintEl.textContent = msg; hintEl.classList.remove('gone'); clearTimeout(flashT); flashT = setTimeout(hideHint, 2800); }
function hideHint() { hintEl.classList.add('gone'); }
const airPx = new Float32Array(4);
function updateHover() {
  const x = mouse.x | 0, y = mouse.y | 0;
  if (x < 0 || y < 0 || x >= W || y >= H || !mouse.inside) { hoverEl.textContent = '—'; return; }
  gl.bindFramebuffer(gl.FRAMEBUFFER, airF[airCur]); gl.readPixels(x >> 2, y >> 2, 1, 1, gl.RGBA, gl.FLOAT, airPx);
  const s = cellIdx[y * W + x];
  let str = `(${String(x).padStart(3, ' ')},${String(y).padStart(3, ' ')}) `;
  if (s < 0) str += '공기';
  else {
    const t = rbMat(s), mm = MATS[t], f = rbFlags(s), T = rb.Q[s * 4 + 1], hp = rb.Q[s * 4 + 2], aux = rb.Q[s * 4 + 3];
    if (KIND[t] === K_SOLID) {
      str += `${mm.name} · ${f & F_PIN || ALWAYS_PIN(t) ? '고정' : '움직임'}` + (f & F_BROKEN ? ' · 떨어져 나온 조각' : '') + (mm.hp !== Infinity ? ` · 내구 ${Math.max(0, Math.round(hp / mm.hp * 100))}%` : '') + (f & F_BURN ? ' · 타는 중' : '');
      if (t === CLONE && aux > .5) str += ` · ${MATS[aux | 0].name} 복제 중`;
    } else str += t === MOLTEN ? (KIND[(aux | 0)] === K_GAS ? `액체 ${MATS[aux | 0].name}` : (MATS[(aux | 0)]?.Z ? `액체 ${MATS[aux | 0].name}` : `용암(${MATS[(aux | 0) || STONE].name})`)) : t === VAPOR ? `${MATS[(aux | 0)]?.name || ''} 증기` : mm.name;
    str += ` · ${Math.round(T)}°C · 속도 ${Math.round(perSec(Math.hypot(rb.P[s * 4 + 2], rb.P[s * 4 + 3])))}칸/초`;
  }
  str += ` · 기압 ${airPx[2] >= 0 ? '+' : ''}${airPx[2].toFixed(1)}`;
  gl.bindFramebuffer(gl.FRAMEBUFFER, nucF[nucCur]); gl.readPixels(x >> 2, y >> 2, 1, 1, gl.RGBA, gl.FLOAT, airPx);
  if (airPx[0] > .01 || airPx[1] + airPx[3] > .01) str += ` · 방사선 ${(airPx[0] * 100).toFixed(0)} · 중성자 ${((airPx[1] + airPx[3]) * 100).toFixed(0)}`;
  if (Math.abs(airPx[2]) > .01) str += ` · 자기장 ${(airPx[2] * 100).toFixed(0)}`;
  hoverEl.textContent = str;
}
let fpsT = performance.now(), fpsN = 0, fps = 60, lastMs = 0;
function updatePerf() {
  perfEl.textContent = `입자 ${rb.n.toLocaleString('ko-KR')} · 움직이는 입자 ${(rb.moving || 0).toLocaleString('ko-KR')} · ${fps} fps · 속도 ${ui.speed}%${ui.paused ? ' · 정지' : ''}`;
}
// ───────────────────────── CPU-side growth: cloners and vines (need free space, which only the CPU tracks) ─────────────────────────
function onReadback() {
  trackShots();
  let budget = 300;
  for (let s = 0; s < highWater && budget > 0; s++) {
    const t = rb.Q[s * 4] | 0;
    if (t === CLONE) {
      const src = rb.Q[s * 4 + 3] | 0; if (src <= 0 || src >= NM) continue;
      const X = (rb.P[s * 4] | 0) + ((Math.random() * 3) | 0) - 1, Y = (rb.P[s * 4 + 1] | 0) + ((Math.random() * 3) | 0) - 1;
      if (X < 0 || Y < 0 || X >= W || Y >= H || occ[Y * W + X]) continue;
      if (Math.random() < .5) { spawn(X + .5, Y + .5, src, KIND[src] === K_SOLID ? { group: ++groupSeq } : {}); budget--; }
    } else if (t === VINE && Math.random() < .25) {
      const X0 = rb.P[s * 4] | 0, Y0 = rb.P[s * 4 + 1] | 0;
      for (let q = 0; q < 4; q++) {
        const X = X0 + [1, -1, 0, 0][q], Y = Y0 + [0, 0, 1, -1][q]; if (X < 0 || Y < 0 || X >= W || Y >= H) continue;
        const w = cellIdx[Y * W + X]; if (w < 0 || rbMat(w) !== WATER) continue;
        spawn(X + .5, Y + .5, VINE, { slot: w, group: rbGroup(s), flags: rbFlags(s) & F_PIN }); budget--; break;
      }
    }
  }
}

// ───────────────────────── scenes (built on a cell sketch, then turned into particles) ─────────────────────────
const sType = new Uint8Array(W * H), sFlags = new Uint8Array(W * H), sOid = new Int32Array(W * H), sAux = new Float32Array(W * H);
const type = sType, flags = sFlags;
function put(i, t, id) { sType[i] = t; sFlags[i] = ALWAYS_PIN(t) ? F_PIN : 0; sOid[i] = id || 0; sAux[i] = t === MOLTEN ? STONE : 0; }
function commitSketch() {
  for (let i = 0; i < W * H; i++) {
    const t = sType[i]; if (!t) continue;
    spawn(i % W + .5, ((i / W) | 0) + .5, t, { group: KIND[t] === K_SOLID ? sOid[i] : 0, flags: sFlags[i] & F_PIN, aux: sAux[i] || undefined });
  }
  sType.fill(0); sFlags.fill(0); sOid.fill(0); sAux.fill(0);
}
function resetWorld() { resetGPU(); shots.length = 0; op.grabIdx = -1; lgroup = null; sType.fill(0); sFlags.fill(0); sOid.fill(0); }

const KX = W / 320, DY = H - 180;
const SX0 = x => Math.max(0, Math.round(x * KX)), SX1 = x => Math.min(W - 1, Math.round((x + 1) * KX) - 1), SY = y => Math.max(0, Math.min(H - 1, y + DY));
function rect(x0, y0, x1, y1, t, pin, id) {
  if (id == null) id = KIND[t] === K_SOLID && !ALWAYS_PIN(t) ? ++groupSeq : 0;
  x0 = SX0(x0); x1 = SX1(x1); y0 = SY(y0); y1 = SY(y1);
  for (let y = y0; y <= y1; y++) for (let x = x0; x <= x1; x++) { const i = y * W + x; put(i, t, id); if (pin) flags[i] |= F_PIN; }
  return id;
}
function disc(cx, cy, r, t, id) { if (id == null) id = ++groupSeq; cx = Math.round(cx * KX); cy = SY(cy); for (let y = -r; y <= r; y++) for (let x = -r; x <= r; x++) if (x * x + y * y <= r * r + r * .5) put((cy + y) * W + cx + x, t, id); return id; }
function pinRect(x0, y0, x1, y1) { x0 = SX0(x0); x1 = SX1(x1); y0 = SY(y0); y1 = SY(y1); for (let y = y0; y <= y1; y++) for (let x = x0; x <= x1; x++) { const i = y * W + x; if (KIND[type[i]] === K_SOLID) flags[i] |= F_PIN; } }
function NR(x0, y0, x1, y1, t, pin, id) {
  if (id == null) id = KIND[t] === K_SOLID && !ALWAYS_PIN(t) ? ++groupSeq : 0;
  for (let y = Math.max(0, y0); y <= Math.min(H - 1, y1); y++) for (let x = Math.max(0, x0); x <= Math.min(W - 1, x1); x++) { const i = y * W + x; put(i, t, id); if (pin) flags[i] |= F_PIN; }
  return id;
}
const SCENES = {
  mbt() {
    NR(0, 200, W - 1, H - 1, WALL);
    // ammunition rack, left
    // rack heights are set so a level shot at full speed lands on: turret, glacis, glacis, lower plate
    NR(0, 119, 44, 120, WALL); { const h = NR(10, 113, 25, 118, STEEL); NR(26, 114, 27, 117, STEEL, false, h); }     // full-calibre steel shot
    NR(0, 137, 44, 138, WALL); NR(4, 134, 37, 136, TUNG);                                   // long-rod penetrator
    NR(0, 147, 44, 148, WALL); { const h = NR(8, 142, 21, 146, STEEL); NR(22, 142, 24, 146, HEATC, false, h); } // shaped-charge shell
    NR(0, 172, 44, 173, WALL); { const h = NR(8, 165, 23, 171, STEEL); NR(10, 167, 21, 169, TNT, false, h); }  // high-explosive shell
    // hull
    for (let x = 268; x <= 436; x += 28) { const id = ++groupSeq; for (let y = -6; y <= 6; y++) for (let dx = -6; dx <= 6; dx++) if (dx * dx + y * y <= 39) { const i = (193 + y) * W + x + dx; put(i, RUBBER, id); flags[i] |= F_PIN; } }
    NR(262, 180, 446, 184, STEEL, true);                      // belly
    NR(442, 128, 446, 179, STEEL, true);                      // rear
    NR(300, 128, 441, 131, STEEL, true);                      // roof
    const gl = ++groupSeq;                                         // upper glacis, ~63 degrees from vertical
    for (let y = 128; y <= 152; y++) { const xl = 300 - 2 * (y - 128); NR(xl, y, xl + 8, y, STEEL, true, gl); }
    NR(246, 153, 248, 183, STEEL, true); NR(249, 153, 253, 183, CERAMIC, true); NR(254, 153, 256, 183, ARAMID, true); NR(257, 153, 259, 183, STEEL, true); // composite lower plate
    NR(260, 181, 262, 183, STEEL, true);
    // crew and ammunition inside
    NR(300, 171, 302, 179, PLASTIC); NR(318, 171, 320, 179, PLASTIC); NR(360, 116, 362, 127, PLASTIC);
    NR(400, 172, 420, 179, STEEL, true); NR(403, 174, 417, 178, TNT);
    // turret
    NR(330, 104, 337, 127, STEEL, true); NR(338, 104, 420, 106, STEEL, true); NR(416, 107, 420, 127, STEEL, true);
    NR(262, 112, 329, 114, STEEL, true);                      // gun
    NR(322, 104, 327, 109, ERA, true); NR(322, 118, 327, 123, ERA, true); // reactive tiles, spaced
    setItem('L', tl('launch')); setItem('R', m(E)); ui.lmode = 0; if (ui.power < 30) ui.power = 40; renderOpts();
    return '<b>전차 장갑 시험</b>. 왼쪽 선반 위부터 강철 철갑탄, 텅스텐 관통자(긴 막대), 성형작약탄(머리가 성형 작약), 고폭탄이에요. 발사 도구로 탄을 눌러 오른쪽으로 끌었다 놓으세요. 탄도 중력으로 떨어지니 노릴 곳보다 조금 위로 끌어야 해요. 윗부분 경사 장갑은 약 63°라 느린 탄이나 무른 탄은 튕겨 나가요(노란 원). 아래는 강철+세라믹+아라미드 복합 장갑, 포탑 앞엔 반응 장갑(하늘색)이 있어요. 뚫으면 안쪽에 후면 파편(빨간 원)이 튀어 승무원 인형과 탄약고를 맞혀요. 4번 키 열화상으로 충돌 열을 보고, 아래 기록에서 입사각, 시선 두께, 잔여 속도를 확인하세요.';
  },
  body() {
    NR(0, 200, W - 1, H - 1, WALL);
    // ammunition shelves, left
    NR(0, 112, 40, 113, WALL); { const h = NR(6, 108, 17, 111, STEEL); NR(18, 109, 19, 110, STEEL, false, h); }
    NR(0, 150, 40, 151, WALL); { const h = NR(6, 146, 17, 149, LEAD); NR(18, 147, 19, 148, LEAD, false, h); }
    NR(0, 176, 40, 177, WALL); NR(4, 172, 31, 174, TUNG);
    // ballistic gelatin block on a stand
    NR(150, 186, 186, 199, CONCRETE, true); NR(152, 140, 184, 185, GEL); for (let x = 152; x <= 184; x++) flags[185 * W + x] |= F_PIN;
    // dummy (side cut): every layer is one body, feet held to the floor
    const g = ++groupSeq, P = (x0, y0, x1, y1, t) => NR(x0, y0, x1, y1, t, false, g);
    const C = (cx, cy, r, t) => { for (let y = -r; y <= r; y++) for (let x = -r; x <= r; x++) if (x * x + y * y <= r * r + r * .5) put((cy + y) * W + cx + x, t, g); };
    const X = 330;
    C(X + 15, 107, 11, SKIN); C(X + 15, 107, 10, FAT); C(X + 15, 107, 9, BONE); C(X + 15, 107, 7, BRAIN);
    P(X + 9, 117, X + 21, 127, SKIN); P(X + 10, 118, X + 20, 127, MUSCLE); P(X + 17, 117, X + 19, 127, BONE); P(X + 16, 117, X + 16, 127, CART);
    P(X, 128, X + 30, 186, SKIN); P(X + 1, 129, X + 29, 185, FAT); P(X + 3, 131, X + 27, 183, MUSCLE);
    P(X + 6, 134, X + 23, 170, ORGAN);
    for (let y = 134; y <= 168; y += 5) { P(X + 4, y, X + 26, y + 1, BONE); P(X + 6, y, X + 23, y + 1, ORGAN); }
    P(X + 24, 132, X + 26, 182, BONE); for (let y = 136; y <= 180; y += 6) P(X + 24, y, X + 26, y, CART);
    P(X + 6, 175, X + 24, 181, BONE); P(X + 6, 171, X + 23, 174, ORGAN);
    for (const lx of [X + 2, X + 17]) {
      P(lx, 187, lx + 11, 199, SKIN); P(lx + 1, 187, lx + 10, 199, MUSCLE); P(lx + 5, 187, lx + 6, 199, BONE);
      P(lx + 3, 186, lx + 8, 186, TENDON);
    }
    for (let x = X; x <= X + 30; x++) for (const y of [198, 199]) { const i = y * W + x; if (type[i]) flags[i] |= F_PIN; }
    setItem('L', tl('launch')); setItem('R', m(E)); ui.lmode = 0; if (ui.power < 30) ui.power = 40; renderOpts();
    return '<b>인체 시험</b>. 오른쪽 인형은 피부, 지방, 근육, 갈비뼈와 척추, 장기, 머리뼈와 뇌를 겹쳐 만든 단면이에요. 가운데는 탄도 젤라틴 덩어리예요. 왼쪽 선반의 강철탄(위), 납탄(가운데), 텅스텐 막대(아래)를 발사 도구로 오른쪽으로 끌어 쏘세요. 뼈는 부러지며 뼛조각이 튀고, 근육과 장기는 찢어지면 피가 흘러요. 재질 목록 <b>인체</b> 칸에서 조직을 골라 직접 인형을 만들 수도 있어요. 덩어리를 하나로 묶으려면 용접 도구로 이어 주세요.';
  },
  nuke() {
    NR(0, 200, W - 1, H - 1, WALL);
    // gamma: cobalt-60 source, a lead wall, muscle on both sides
    NR(40, 186, 45, 191, EL.CO60, true); NR(36, 192, 49, 199, CONCRETE, true);
    NR(22, 175, 32, 199, MUSCLE, true); NR(21, 174, 33, 174, SKIN, true);
    NR(54, 150, 57, 199, LEAD, true); NR(60, 175, 70, 199, MUSCLE, true); NR(59, 174, 71, 174, SKIN, true);
    // reactor: concrete pool of water, enriched uranium rods, cadmium control rods between them
    NR(130, 110, 133, 199, CONCRETE, true); NR(287, 110, 290, 199, CONCRETE, true); NR(134, 196, 286, 199, CONCRETE, true);
    NR(134, 118, 286, 195, WATER);
    for (let k = 0; k < 6; k++) { const x = 150 + k * 22; NR(x, 140, x + 2, 195, EL.U235, true); }
    for (let k = 0; k < 5; k++) { const x = 160 + k * 22; NR(x, 96, x + 2, 186, EL.CD, true); }
    // criticality: two halves of a uranium core, apart; push them together
    NR(338, 184, 349, 199, EL.U235, true); NR(392, 184, 403, 199, EL.U235);
    NR(404, 182, 412, 199, STEEL);
    // radium in a glass jar: glows, and its radon gas seeps out
    NR(440, 180, 441, 199, GLASS, true); NR(462, 180, 463, 199, GLASS, true); NR(442, 198, 461, 199, GLASS, true);
    NR(448, 193, 455, 197, EL.RA);
    setItem('L', tl('unpin')); setItem('R', m(E)); setView(5);
    return '<b>원자로와 방사선</b>. 5번 보기(방사선)로 열었어요. 왼쪽 코발트-60은 감마선을 뿜어요. 왼쪽 근육은 그대로 맞아 서서히 상하고, 납 벽 뒤 근육은 멀쩡해요. 가운데 물속 연료봉(농축 우라늄) 사이에 카드뮴 제어봉이 꽂혀 있어요. <b>핀 뽑기</b>로 제어봉 윗부분을 눌러 풀면 떨어지고, <b>잡기</b>로 끌어 올리면 물이 중성자를 늦춰 연쇄 반응이 커지고 물이 끓어요. 오른쪽 우라늄 두 덩이는 하나로는 임계 질량이 안 돼요. 잡기로 오른쪽 덩이를 왼쪽에 붙이면 폭주해요. 맨 오른쪽 유리병 속 라듐은 빛나며 라돈 기체를 내요. 1번 키로 기본 보기.';
  },
  chem() {
    NR(0, 200, W - 1, H - 1, WALL);
    // alkali metals over a water trough, held by pins
    NR(10, 150, 11, 199, GLASS, true); NR(150, 150, 151, 199, GLASS, true); NR(12, 198, 149, 199, GLASS, true); NR(12, 165, 149, 197, WATER);
    [EL.LI, EL.NA, EL.K, EL.RB, EL.CS].forEach((t, k) => NR(20 + k * 26, 140, 25 + k * 26, 144, t, true));
    // sodium meets chlorine in a closed glass box
    NR(165, 160, 166, 199, GLASS, true); NR(205, 160, 206, 199, GLASS, true); NR(167, 160, 204, 161, GLASS, true); NR(167, 198, 204, 199, GLASS, true);
    NR(170, 190, 180, 197, EL.NA); NR(181, 166, 203, 197, EL.CL);
    // mercury pool: iron floats on it
    NR(215, 180, 216, 199, GLASS, true); NR(255, 180, 256, 199, GLASS, true); NR(217, 198, 254, 199, GLASS, true); NR(217, 186, 254, 197, EL.HG);
    NR(228, 172, 238, 177, EL.FE);
    // magnet and iron filings, nickel, copper (not magnetic)
    NR(270, 186, 279, 199, MAGNET, true);
    NR(292, 194, 305, 199, METAL); NR(312, 192, 317, 199, EL.NI); NR(326, 192, 331, 199, COPPER);
    // gas discharge tubes, wired to cells
    [EL.HE, EL.NE, EL.AR, EL.KR, EL.XE, EL.H].forEach((t, k) => {
      const x = 350 + k * 21;
      NR(x, 120, x, 170, GLASS, true); NR(x + 8, 120, x + 8, 170, GLASS, true);
      NR(x + 1, 123, x + 7, 167, t); NR(x + 1, 120, x + 7, 122, COPPER, true); NR(x + 1, 168, x + 7, 170, COPPER, true);
      NR(x + 3, 112, x + 5, 119, COPPER, true); NR(x + 2, 108, x + 6, 111, CELL);
    });
    // gallium on a heater plate, phosphorus under water
    NR(350, 196, 370, 199, HEATER, true); NR(356, 190, 364, 195, EL.GA);
    NR(385, 182, 386, 199, GLASS, true); NR(405, 182, 406, 199, GLASS, true); NR(387, 198, 404, 199, GLASS, true); NR(387, 186, 404, 197, WATER); NR(392, 192, 398, 196, EL.P);
    setItem('L', tl('unpin')); setItem('R', m(E));
    return '<b>원소 반응</b>. 왼쪽 물통 위에 리튬, 나트륨, 칼륨, 루비듐, 세슘이 고정돼 있어요. <b>핀 뽑기</b>로 하나씩 눌러 떨어뜨려 보세요. 아래로 갈수록 격렬해요. 유리 상자 안에서는 나트륨이 염소 기체와 만나 소금이 돼요. 수은 위에는 쇠가 떠 있고, 빨간 자석은 쇳가루와 니켈은 당기지만 구리는 못 당겨요. 오른쪽 유리관에는 헬륨, 네온, 아르곤, 크립톤, 제논, 수소가 들어 있어 전지의 전기로 저마다 다른 색으로 빛나요. 가열판 위 갈륨은 금방 녹고, 물속 백린은 물을 빼면 저절로 불이 붙어요.';
  },
  range() {
    rect(0, 172, W - 1, H - 1, WALL);
    rect(0, 120, 70, 123, WALL);
    rect(6, 113, 21, 116, STEEL);            // steel slug
    rect(4, 108, 23, 109, TUNG);             // tungsten rod
    rect(28, 115, 47, 116, WOOD);            // wooden dowel
    disc(56, 115, 2, GLASS);                 // glass ball
    rect(63, 113, 67, 116, TNT);             // explosive shell
    rect(104, 92, 105, 171, GLASS, true);
    rect(130, 92, 135, 171, WOOD, true);
    rect(160, 92, 163, 171, STONE, true);
    rect(190, 92, 192, 171, STEEL, true);
    rect(212, 158, 225, 171, WOOD); rect(227, 158, 240, 171, WOOD); rect(219, 144, 232, 157, WOOD); rect(222, 134, 229, 143, STONE);
    rect(250, 14, 318, 17, STEEL, true);
    const rope = rect(283, 18, 283, 58, STEEL, false); pinRect(283, 18, 283, 18);
    rect(278, 59, 288, 68, WOOD, false, rope);
    rect(258, 118, 259, 171, GLASS, true); rect(312, 118, 313, 171, GLASS, true);
    rect(260, 132, 311, 171, WATER);
    setItem('L', tl('launch')); setItem('R', m(E));
    return '<b>관통 시험장</b>. 왼쪽 선반에 강철, 나무, 유리, 폭약으로 만든 탄이 있어요. 발사 도구로 탄을 누르고 오른쪽으로 끌었다 놓으세요. 쏜 모양은 탄으로 등록돼서 빈 곳에서 끌면 같은 탄이 또 나가요. 직접 그린 모양도 똑같이 쏠 수 있어요.';
  },
  bridge() {
    rect(0, 172, W - 1, H - 1, WALL);
    rect(0, 100, 46, 171, STONE, true); rect(274, 100, 319, 171, STONE, true);
    rect(47, 140, 273, 171, WATER);
    const deck = rect(30, 95, 290, 99, WOOD, false); pinRect(30, 95, 46, 99); pinRect(274, 95, 290, 99);
    for (const x of [96, 156, 216]) rect(x, 100, x + 3, 171, STONE);
    rect(110, 85, 125, 94, STEEL); rect(160, 80, 174, 94, STONE); rect(205, 88, 212, 94, TNT);
    rect(10, 40, 80, 60, SAND); rect(0, 61, 90, 63, WOOD, true);
    rect(150, 20, 160, 24, STEEL);
    setItem('L', tl('launch'));
    return '<b>무너지는 다리</b>. 나무 다리는 양쪽 절벽에 고정돼 있고, 물속 돌기둥 세 개가 가운데를 받쳐요. 발사 도구로 강철 덩어리를 기둥에 쏘거나 다리 위 폭약을 맞혀 보세요. 받침을 잃은 다리는 제 무게로 휘다가 끊어져요.';
  },
  tank() {
    rect(0, 172, W - 1, H - 1, WALL);
    rect(60, 60, 62, 171, GLASS, true); rect(258, 60, 260, 171, GLASS, true); rect(63, 169, 257, 171, GLASS, true);
    rect(63, 84, 257, 168, WATER); rect(63, 76, 257, 83, OIL);
    rect(90, 60, 140, 66, WOOD); rect(180, 30, 196, 44, STONE); rect(220, 20, 232, 30, STEEL);
    rect(280, 140, 310, 171, SAND);
    rect(10, 150, 25, 153, STEEL);
    setItem('L', tl('launch'));
    return '<b>유리 수조</b>. 왼쪽 아래 강철 막대를 수조 쪽으로 쏘면 유리가 깨져 물이 새어 나와요. 기름층에 불을 붙이거나 가열 도구로 물을 끓여 보세요.';
  },
  tower() {
    rect(0, 172, W - 1, H - 1, WALL);
    let y = 171;
    for (let lv = 0; lv < 4; lv++) {
      rect(112, y - 23, 118, y - 6, STONE); rect(202, y - 23, 208, y - 6, STONE);
      if (lv === 0) { rect(110, y - 8, 120, y, TNT); rect(202, y - 5, 208, y, STONE); }
      else { rect(112, y - 5, 118, y, STONE); rect(202, y - 5, 208, y, STONE); }
      rect(104, y - 27, 216, y - 24, STONE);
      y -= 28;
    }
    rect(150, y - 10, 170, y, GLASS);
    rect(20, 150, 60, 171, GUNPOW);
    rect(270, 160, 285, 163, STEEL);
    setItem('L', tl('launch'));
    return '<b>탑 폭파</b>. 왼쪽 기둥 밑에 폭약이 있어요. 오른쪽 강철 막대를 폭약 쪽으로 쏘거나 불을 붙이면 받침을 잃은 층이 미끄러지며 무너져요.';
  },
  lava() {
    rect(0, 172, W - 1, H - 1, WALL);
    rect(80, 120, 83, 171, STONE, true); rect(236, 120, 239, 171, STONE, true);
    rect(84, 150, 235, 171, WATER);
    rect(120, 120, 150, 140, ICE); rect(180, 110, 200, 125, ICE);
    rect(140, 20, 180, 45, MOLTEN);
    rect(30, 150, 60, 171, SAND);
    setItem('L', tl('heat')); setItem('R', tl('cool'));
    return '<b>용암과 얼음</b>. 용암이 얼음과 물 위로 떨어져요. 4번 키로 열화상을 켜 보세요. 왼쪽 클릭은 가열, 오른쪽 클릭은 냉각이에요. 모래를 1600°C 넘게 달구면 녹아서 유리가 돼요.';
  },
  circuit() {
    rect(0, 172, W - 1, H - 1, WALL);
    rect(28, 98, 33, 106, CELL);
    rect(34, 102, 199, 102, COPPER, true);
    rect(200, 100, 206, 104, TUNG, true);
    rect(206, 105, 206, 152, COPPER, true);
    rect(188, 135, 189, 171, GLASS, true); rect(238, 135, 239, 171, GLASS, true);
    rect(190, 150, 237, 171, BRINE);
    rect(255, 125, 256, 171, GLASS, true); rect(300, 125, 301, 171, GLASS, true);
    rect(257, 145, 299, 171, ACID);
    rect(268, 100, 285, 112, STONE);
    rect(50, 150, 51, 171, GLASS, true); rect(130, 150, 131, 171, GLASS, true);
    rect(52, 156, 129, 171, WATER);
    rect(88, 146, 90, 155, VINE, true);
    rect(120, 60, 150, 62, RUBBER, true);
    disc(135, 30, 3, RUBBER);
    setItem('L', tl('zap')); setItem('R', m(E));
    return '<b>전기와 화학</b>. 전지가 구리선으로 전기를 보내요. 텅스텐은 달아오르고, 소금물에서는 가연 가스가 올라와 뜨거운 텅스텐에 닿으면 터져요. 오른쪽 부식액은 돌을 녹이고, 왼쪽 덩굴은 물을 먹고 자라요. 고무공은 튀어요.';
  },
  armor() {
    rect(0, 172, W - 1, H - 1, WALL);
    rect(0, 88, 26, 89, WALL); rect(2, 84, 23, 87, TUNG);
    rect(0, 104, 26, 105, WALL); rect(4, 98, 19, 103, STEEL);
    rect(0, 120, 26, 121, WALL); rect(4, 114, 17, 119, LEAD);
    rect(0, 136, 26, 137, WALL); rect(4, 130, 19, 135, TITAN);
    rect(0, 152, 26, 153, WALL); rect(4, 146, 19, 151, ALUM);
    rect(110, 70, 112, 171, CERAMIC, true); rect(113, 70, 116, 171, ARAMID, true);
    rect(150, 70, 153, 171, TITAN, true);
    rect(185, 70, 196, 171, CONCRETE, true);
    rect(225, 70, 227, 171, STEEL, true);
    rect(260, 70, 262, 171, LEAD, true);
    rect(290, 70, 297, 171, ALUM, true);
    setItem('L', tl('launch')); setItem('R', m(E));
    return '<b>장갑 시험</b>. 왼쪽 선반에 텅스텐, 강철, 납, 티타늄, 알루미늄 탄이 있어요. 오른쪽으로 세라믹+아라미드 복합판, 티타늄, 콘크리트, 강철, 납, 알루미늄 판이 서 있어요. 발사 설정에서 탄 속도를 바꿔 가며 쏘고, 아래 기록으로 몇 칸을 뚫었는지 비교해 보세요.';
  },
  bombs() {
    rect(0, 172, W - 1, H - 1, WALL);
    const cup = (x0, mat, label) => { rect(x0, 150, x0 + 1, 171, CONCRETE, true); rect(x0 + 28, 150, x0 + 29, 171, CONCRETE, true); rect(x0 + 10, 160, x0 + 19, 171, mat); };
    cup(10, TNT); cup(60, HEX); cup(110, FRAG); cup(160, CRYOB); cup(210, EMPB);
    rect(170, 140, 189, 149, WATER, false);
    rect(222, 120, 300, 121, COPPER, true); rect(298, 122, 300, 150, COPPER, true); rect(296, 151, 302, 156, TNT);
    rect(222, 122, 223, 159, COPPER, true);
    rect(258, 100, 290, 103, STEEL, true); rect(262, 92, 286, 99, THERMITE);
    for (let x = 0; x < 320; x += 50) rect(x + 20, 40, x + 22, 80, WOOD, true);
    setItem('L', tl('fire')); setItem('R', m(E));
    return '<b>폭약 시험장</b>. 왼쪽부터 폭약, 고성능 폭약, 파편 폭약, 냉기 폭탄, 전자기 폭탄이에요. 점화 도구로 하나씩 눌러 보세요. 고성능 폭약은 불로는 안 터지니 옆 폭약을 먼저 터뜨리거나 전기를 흘려야 해요. 오른쪽 강철판 위 테르밋도 점화해 보세요. 속도 슬라이더를 10%쯤으로 낮추면 슬로모션으로 볼 수 있어요.';
  },
  empty() { rect(0, 172, W - 1, H - 1, WALL); setItem('L', m(STONE)); return '<b>빈 실험대</b>. 재질을 골라 그려 보세요. 그린 고체는 덩어리째 떨어지고, Q로 고정을 켜면 제자리에 남아요. 그린 물체는 발사 도구로 탄처럼 쏠 수 있어요.'; },
  blank() { return '모두 지웠어요. Ctrl+Z로 되돌릴 수 있어요.'; },
};

function loadScene(name) {
  resetWorld();
  const msg = SCENES[name]();
  commitSketch(); flushSpawns(); readSync();
  hintEl.innerHTML = msg; hintEl.classList.remove('gone');
  clearTimeout(flashT); flashT = setTimeout(hideHint, 14000);
}

// ───────────────────────── main loop ─────────────────────────
let simAcc = 0, lastRead = 0;
function frame(ts) {
  frameNo++;
  toolTick();
  flushSpawns();
  let n = 0;
  if (!ui.paused) { simAcc += ui.sub * ui.speed / 100; n = Math.floor(simAcc); simAcc -= n; n = Math.min(n, ui.sub * 2); }
  if (stepOnce) { n += stepOnce; stepOnce = 0; }
  if (n > 0) {
    for (let k = 0; k < n; k++) substep(false, toolQ.length ? toolQ.shift() : op);
    airStep();
  } else if (op.tool || toolQ.length || pendingOnce.launch || pendingOnce.rel) {
    // paused: tools still act, but nothing moves
    substep(true, toolQ.length ? toolQ.shift() : op);
    while (toolQ.length) substep(true, toolQ.shift());
  }
  draw(); drawOverlay();
  if (!readAsyncPoll() && !pend && frameNo - lastRead >= 6) { readAsyncStart(); lastRead = frameNo; }
  fpsN++;
  if (ts - fpsT > 500) { fps = Math.round(fpsN * 1000 / (ts - fpsT)); fpsN = 0; fpsT = ts; updatePerf(); if (mouse.inside) updateHover(); }
  requestAnimationFrame(frame);
}
setItem('R', m(E)); setItem('L', m(SAND)); setBrush(4);
loadScene('range');
requestAnimationFrame(frame);
window.__lab = { substep, airStep, draw, readMat(t) { const f = fbo([matTex]); gl.bindFramebuffer(gl.FRAMEBUFFER, f); const a = new Float32Array(MTW * 4); gl.readPixels(0, t, MTW, 1, gl.RGBA, gl.FLOAT, a); return Array.from(a); }, readNuc(a, x, y) { gl.bindFramebuffer(gl.FRAMEBUFFER, nucF[nucCur]); gl.readPixels(x, y, 1, 1, gl.RGBA, gl.FLOAT, a); }, readGS(k, g) { const a = new Float32Array(4); const f = fbo([gsT[k]]); gl.bindFramebuffer(gl.FRAMEBUFFER, f); gl.readPixels(g % 256, (g / 256) | 0, 1, 1, gl.RGBA, gl.FLOAT, a); return Array.from(a).map(v => +v.toFixed(3)); }, readTex(k) { const a = new Float32Array(PW * rows() * 4); gl.bindFramebuffer(gl.FRAMEBUFFER, cur.single[k]); gl.readPixels(0, 0, PW, rows(), gl.RGBA, gl.FLOAT, a); return a; }, setItem, tl, m, get toolQ() { return toolQ; }, MATS, W, H, rb, cellIdx, get highWater() { return highWater; }, get lastShot() { return lastShot; }, get shots() { return shots; }, loadScene, launchObject, launchGroup, fireAmmo, findSolid, encodeWorld, decodeWorld, undo, snapshot, setView, readSync, spawn, flushSpawns, pendingBoom, op, ui, PHYS, gl, get ammo() { return ammo; } };
if (window.__physOff) {
  const box = document.createElement('div');
  box.style.cssText = 'position:fixed;left:12px;bottom:12px;z-index:98;max-width:640px;background:#2a2410;color:#ffe9b0;border:1px solid #b8902a;border-radius:8px;padding:10px 12px;font:13px/1.5 system-ui,sans-serif;white-space:pre-wrap;user-select:text';
  box.textContent = '이 GPU에서는 물리 셰이더 전체가 컴파일되지 않아서 일부를 끄고 시작했어요.\n꺼진 기능: ' + window.__physOff.join(', ') + '\n\n진단:\n' + window.__physDiag + '\n\n(이 상자는 눌러서 닫을 수 있어요)';
  box.onclick = () => box.remove();
  const rb = document.createElement('button'); rb.textContent = '전체 기능으로 다시 시도'; rb.style.cssText = 'display:block;margin-top:8px;padding:4px 10px;cursor:pointer';
  rb.onclick = ev => { ev.stopPropagation(); try { localStorage.removeItem('shardlab.diag4'); } catch (e) { } location.reload(); };
  box.appendChild(rb);
  document.body.appendChild(box);
}
