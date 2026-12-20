const reduceMotion = matchMedia('(prefers-reduced-motion: reduce)').matches;
const AREA = { wind: 1, push: 1, vac: 1, attract: 1, repel: 1, vortex: 1, mix: 1 };
const TOOLS = {
  attract:{ name: '인력', c: [210, 160, 255], brush: 1, d: '붓 둘레 안의 가루, 액체, 기체, 움직이는 덩어리를 가운데로 끌어당겨요.' },
  repel:  { name: '척력', c: [255, 160, 210], brush: 1, d: '붓 둘레 안의 것들을 바깥으로 밀어내요.' },
  vortex: { name: '소용돌이', c: [160, 230, 200], brush: 1, d: '붓 둘레 안을 시계 방향으로 휘감아 돌려요.' },
  mix:    { name: '뒤섞기', c: [200, 200, 150], brush: 1, d: '붓 둘레 안의 가루, 액체, 기체 위치를 마구 섞어요.' },
  fire:   { name: '점화', c: [255, 120, 30], brush: 1, d: '탈 것에 불을 붙이고 폭약을 터뜨려요. 빈 곳에는 불꽃이 생겨요.' },
  settemp:{ name: '온도 지정', c: [255, 200, 120], brush: 1, d: '붓 안의 온도를 정한 값으로 바로 맞춰요.' },
  paint:  { name: '색칠', c: [240, 120, 200], brush: 1, d: '재질은 그대로 두고 색만 칠해요. 칠한 색은 입자를 따라 움직여요. 기본 보기에서만 보여요.' },
  unpaint:{ name: '색 지우기', c: [150, 150, 160], brush: 1, d: '칠한 색을 지워 원래 색으로 돌려요.' },
  zap:    { name: '전기', c: [200, 240, 255], brush: 1, d: '붓 안의 전도체(강철, 구리, 텅스텐, 소금물, 쇳가루)에 전기를 흘려요.' },
  heat:   { name: '가열', c: [255, 90, 40], brush: 1, d: '붓 안을 달궈요. 오래 대면 돌도 녹아요.' },
  cool:   { name: '냉각', c: [90, 170, 255], brush: 1, d: '붓 안을 식혀요. 물을 얼리고 용암을 굳혀요.' },
  wind:   { name: '바람', c: [150, 220, 230], brush: 1, d: '끄는 방향으로 공기를 밀어요.' },
  push:   { name: '가압', c: [230, 120, 120], brush: 1, d: '기압을 높여요. 높은 압력은 약한 고체를 부숴요.' },
  vac:    { name: '진공', c: [120, 120, 230], brush: 1, d: '기압을 낮춰 주변을 빨아들여요.' },
  boom:   { name: '폭발', c: [255, 160, 60], d: '누른 곳이 터져요. 압력파가 퍼져요.' },
  pin:    { name: '핀 박기', c: [240, 172, 46], brush: 1, d: '고체를 고정해요. 한 칸만 박혀도 그 덩어리 전체가 버텨요. Ctrl+Shift+클릭: 누른 덩어리 전체를 고정.' },
  unpin:  { name: '핀 뽑기', c: [180, 140, 80], brush: 1, d: '고정을 풀어요. 풀린 덩어리는 중력을 받아요. Ctrl+Shift+클릭: 누른 덩어리 전체의 고정을 풀기.' },
  grab:   { name: '잡기', c: [220, 220, 220], d: '움직이는 덩어리를 잡아 끌고, 놓으면 던져져요.' },
  launch: { name: '발사', c: [255, 220, 120], d: '내가 그린 물체를 눌러서 끌었다 놓으면 날아가요. 영역 모드에서는 상자로 감싼 고체를 재질이 섞여 있어도 통째로 날려요. 쏜 모양은 탄으로 등록돼서 빈 곳에서 끌면 같은 모양이 계속 나가요.' },
  ptable: { name: '주기율표 열기', c: [120, 200, 160], d: '원소를 주기율표에서 골라요. 왼쪽 클릭은 주 재질, 오른쪽 클릭은 보조 재질이에요. 단축키 P.' },
  weld:   { name: '붙이기', c: [255, 190, 90], brush: 1, d: '붓이 지나간 자리에서 맞닿은 고체끼리 결합을 맺어 하나의 물체로 만들어요. 피부·뼈·뇌처럼 재질마다 따로 그린 것도 한 덩어리가 되어 같이 움직이고(잡기·발사도 통째로) 맞으면 같이 밀려요. 재질 사이 결합은 두 재질 중 약한 쪽만큼만 버텨서 세게 맞으면 그 경계가 먼저 찢어져 떨어져 나가요. 붙일 경계를 붓으로 문지르세요. 단축키 W.' },
  unweld: { name: '떼기', c: [150, 200, 255], brush: 1, d: '붓이 지나간 자리에서 서로 다른 재질 사이의 결합을 끊어요. 떨어진 부분은 따로 움직이는 덩어리가 돼요. 같은 재질 안의 결합은 그대로예요. 단축키 Shift+W.' },
};
const CATS = [
  ['고체', [WALL, STONE, CONCRETE, STEEL, TITAN, TUNG, ADAMANT, CERAMIC, ARAMID, ERA, LEAD, COPPER, ALUM, WOOD, PLASTIC, GLASS, ICE, RUBBER, COAL, VINE].map(m)],
  ['인체', [SKIN, FAT, MUSCLE, TENDON, CART, BONE, MARROW, ORGAN, LUNG, VESSEL, BRAIN, CSF, CORD, NERVE, SCLERA, CORNEA, LENS, VITREOUS, ENAMEL, DENTIN, TONGUE, MUCOSA, HAIR, BLOOD, BONEFRAG, GEL].map(m)],
  ['원소', ['ptable'].map(tl).concat(ELEMS.slice().sort((a, b) => MATS[a].Z - MATS[b].Z || (MATS[a].iso ? 1 : -1)).map(m))],
  ['방사능·자기', ['ptable'].map(tl).concat([EL.U, EL.U235, EL.PU, EL.TH, EL.RA, EL.RN, EL.PO, EL.CO60, EL.CF, EL.CM, EL.AM, EL.ES, EL.B, EL.CD, EL.GD, EL.HF, EL.C, EL.BE, LEAD, WATER, EL.ZR, MAGNET, EL.FE, EL.CO, EL.NI, STEEL, METAL].map(m))],
  ['가루', [SAND, GRAVEL, SAWDUST, METAL, SHARD, SALT, SNOW].map(m)],
  ['액체', [WATER, BRINE, OIL, ACID, MOLTEN, CRYO].map(m)],
  ['기체·불', [FIRE, SMOKE, STEAM, FGAS].map(m)],
  ['폭발물', [TNT, HEX, C4, COMPB, HMX, PETN, SEMTEX, DETCORD, HEATC, FRAG, ERA, THERMITE, CRYOB, EMPB, GUNPOW, SPOW, PRIMER, NITRO, FGAS].map(m)],
  ['포스', ['heat', 'cool', 'settemp', 'push', 'vac', 'wind', 'attract', 'repel', 'vortex', 'mix', 'fire', 'zap', 'boom'].map(tl)],
  ['장치', [HEATER, COOLER, PUMP, SUCK, FAN, CELL, CLONE, VOID].map(m)],
  ['전기', [CELL, COPPER, ALUM, STEEL, TITAN, ADAMANT, LEAD, BRINE].map(m).concat([tl('zap')])],
  ['도구', ['launch', 'weld', 'unweld', 'grab', 'pin', 'unpin', 'paint', 'unpaint'].map(tl).concat([m(E)])],
];
function m(id) { return { k: 'm', id }; }
function tl(id) { return { k: 't', id }; }
const itemName = it => it.k === 'm' ? MATS[it.id].name : TOOLS[it.id].name;
const itemColor = it => it.k === 'm' ? MATS[it.id].c : TOOLS[it.id].c;
const itemDesc = it => it.k === 'm' ? MATS[it.id].d : TOOLS[it.id].d;
const sameItem = (a, b) => a.k === b.k && a.id === b.id;
const isBrush = it => it.k === 'm' || TOOLS[it.id].brush;

const ui = { sub: SUB_DEFAULT, L: m(SAND), R: m(E), brush: 4, shape: 0, pinMode: 0, power: 20, fixedSpeed: true, auto: false, boom: 10, paused: false, speed: 100, cat: 0, hud: true, force: 5, setT: 1000, color: 0xff3c8cf0, fanDir: 0, replace: false, grid: true, lmode: 0 };
const mouse = { x: -100, y: -100, down: false, btn: 0, sx: 0, sy: 0, lx: 0, ly: 0, inside: false, item: null, mode: 'free', dvx: 0, dvy: 0, autoT: 0 };
let strokeOid = 0, ammo = null, launchSel = -1, launchGroupId = 0, zoomOn = false, lgroup = null;
let stampMode = null, stampClip = null, stampCanvas = null; // stampMode: 'select' | 'place'

const tabsEl = document.getElementById('tabs'), itemsEl = document.getElementById('items'), descEl = document.getElementById('desc'), searchEl = document.getElementById('search');
CATS.forEach(([name], idx) => {
  const b = document.createElement('button'); b.type = 'button'; b.className = 'tab'; b.textContent = name;
  b.onclick = () => { ui.cat = idx; searchEl.value = ''; renderItems(); }; tabsEl.appendChild(b);
});
function renderItems() {
  const q = searchEl.value.trim();
  for (let k = 0; k < tabsEl.children.length; k++) tabsEl.children[k].setAttribute('aria-pressed', !q && k === ui.cat);
  const list = q ? CATS.flatMap(c => c[1]).filter(it => itemName(it).includes(q)) : CATS[ui.cat][1];
  itemsEl.innerHTML = '';
  for (const it of list) {
    const b = document.createElement('button'); b.type = 'button'; b.className = 'it';
    if (sameItem(it, ui.L)) b.classList.add('l');
    if (sameItem(it, ui.R)) b.classList.add('r');
    b.innerHTML = `<i style="background:rgb(${itemColor(it).join(',')})"></i><span>${itemName(it)}</span>`;
    b.title = itemDesc(it);
    b.onclick = () => setItem('L', it);
    b.oncontextmenu = e => { e.preventDefault(); setItem('R', it); };
    b.onmouseenter = b.onfocus = () => { descEl.textContent = itemDesc(it); };
    itemsEl.appendChild(b);
  }
  if (!list.length) itemsEl.innerHTML = '<p class="desc" style="grid-column:1/-1">찾는 이름이 없어요.</p>';
}
searchEl.oninput = renderItems;
searchEl.onkeydown = e => {
  if (e.key === 'Enter') { const first = itemsEl.querySelector('.it'); if (first) first.click(); searchEl.blur(); }
  if (e.key === 'Escape') { searchEl.value = ''; renderItems(); searchEl.blur(); }
};
function setItem(side, it) {
  if (it.k === 't' && it.id === 'ptable') { openPTable(); return; }
  ui[side] = it;
  const sw = document.getElementById('sw' + side), nm = document.getElementById('name' + side);
  sw.style.background = `rgb(${itemColor(it).join(',')})`; nm.textContent = itemName(it);
  descEl.textContent = itemDesc(it);
  renderItems(); renderOpts();
}

const optsEl = document.getElementById('toolOpts'), optTitle = document.getElementById('optTitle');
let ammoCanvas = null;
function renderOpts() {
  const it = ui.L;
  optTitle.textContent = itemName(it) + (it.k === 't' ? ' 설정' : '');
  let h = '';
  if (it.k === 't' && it.id === 'launch') {
    h = `<div class="row"><label for="power">탄 속도</label><input id="power" type="range" min="1" max="40" value="${ui.power}"><output>${spdLabel(ui.power)}</output></div>
      <div class="row"><span class="l">고르는 법</span><div class="seg" id="lMode"><button type="button" data-v="0" aria-pressed="${ui.lmode === 0}">누른 물체</button><button type="button" data-v="1" aria-pressed="${ui.lmode === 1}">영역 통째로</button></div></div>
      <div class="row"><span class="l">속도 정하는 법</span><div class="seg" id="spdMode"><button type="button" data-v="1" aria-pressed="${ui.fixedSpeed}">항상 이 속도</button><button type="button" data-v="0" aria-pressed="${!ui.fixedSpeed}">끈 길이만큼</button></div></div>
      <div class="ammo"><canvas id="ammoCv" width="96" height="54"></canvas><div style="flex:1;font-size:12px;color:var(--dim);line-height:1.5" id="ammoTxt"></div></div>
      <div class="row"><label for="autoFire">등록한 탄 연사</label><input type="checkbox" id="autoFire" ${ui.auto ? 'checked' : ''}><button class="btn" id="ammoClear" type="button" style="padding:3px 8px;font-size:12px">탄 비우기</button></div>
      <p>${ui.lmode ? '<b style="color:var(--fg)">영역 통째로</b>: 먼저 끌어서 상자를 그리면 안의 고체가 재질이 섞여 있어도 한 덩어리로 묶여요. 그다음 상자 안을 눌러 날릴 방향으로 끌었다 놓으세요. 상자 밖을 누르면 새로 골라요. ' : ''}물체 위를 누르면 그 물체를, 빈 곳을 누르면 등록한 탄을 같은 모양으로 새로 만들어 쏴요. 끄는 방향이 발사 방향이에요. 입자 하나하나가 부딪히며 결합이 끊어지는 식으로 뚫리니, 단단하고 무겁고 길쭉한 탄일수록, 빠를수록 잘 뚫어요. 슬로모션으로 보면 관통 과정이 잘 보여요.</p>`;
  } else if (it.k === 't' && (AREA[it.id] || it.id === 'heat' || it.id === 'cool')) {
    h = `<div class="row"><label for="force">세기</label><input id="force" type="range" min="1" max="10" value="${ui.force}"><output>${ui.force}</output></div><p>${TOOLS[it.id].d}</p>`;
  } else if (it.k === 't' && it.id === 'settemp') {
    h = `<div class="row"><label for="setT">맞출 온도</label><input id="setT" type="range" min="-273" max="4000" step="1" value="${ui.setT}"><output>${ui.setT}°C</output></div><p>${TOOLS[it.id].d}</p>`;
  } else if (it.k === 't' && it.id === 'paint') {
    const hex = '#' + [ui.color & 255, (ui.color >> 8) & 255, (ui.color >> 16) & 255].map(v => v.toString(16).padStart(2, '0')).join('');
    h = `<div class="row"><label for="colorPick">칠할 색</label><input id="colorPick" type="color" value="${hex}"></div><p>${TOOLS[it.id].d}</p>`;
  } else if (it.k === 'm' && it.id === FAN) {
    h = `<div class="row"><span class="l">바람 방향</span><div class="seg" id="fanSeg">${['→', '↓', '←', '↑'].map((a, k) => `<button type="button" data-v="${k}" aria-pressed="${ui.fanDir === k}">${a}</button>`).join('')}</div></div><div class="row"><label for="force">세기</label><input id="force" type="range" min="1" max="10" value="${ui.force}"><output>${ui.force}</output></div><p>${MATS[FAN].d}</p>`;
  } else if (it.k === 'm' && MATS[it.id].pump) {
    h = `<div class="row"><label for="force">세기</label><input id="force" type="range" min="1" max="10" value="${ui.force}"><output>${ui.force}</output></div><p>${MATS[it.id].d}</p>`;
  } else if (it.k === 't' && it.id === 'boom') {
    h = `<div class="row"><label for="boomSize">폭발 크기</label><input id="boomSize" type="range" min="4" max="30" value="${ui.boom}"><output>${ui.boom}</output></div>`;
  } else if (it.k === 'm') {
    h = `<p>${MATS[it.id].d}</p>` + (KIND[it.id] === K_SOLID && !ALWAYS_PIN(it.id) ? `<p>한 번에 그은 고체는 입자끼리 결합해 한 덩어리가 돼요. 결합은 세게 당기거나 부딪히면 끊어지고, 무른 금속은 휘어요. 지금은 손을 떼면 <b style="color:var(--fg)">${ui.pinMode ? '고정된 채로 남아요' : '중력을 받아 움직여요'}</b> (Q로 바꾸기).</p>` : '');
  } else h = `<p>${TOOLS[it.id].d}</p>`;
  optsEl.innerHTML = h;
  const pw = document.getElementById('power'); if (pw) pw.oninput = () => { ui.power = +pw.value; pw.nextElementSibling.textContent = spdLabel(ui.power); };
  const af = document.getElementById('autoFire'); if (af) af.onchange = () => { ui.auto = af.checked; };
  const lm = document.getElementById('lMode'); if (lm) lm.onclick = e => { const v = e.target.closest('button')?.dataset.v; if (v != null) { ui.lmode = +v; lgroup = null; renderOpts(); } };
  const sm = document.getElementById('spdMode'); if (sm) sm.onclick = e => { const v = e.target.closest('button')?.dataset.v; if (v != null) { ui.fixedSpeed = v === '1'; renderOpts(); } };
  const fo = document.getElementById('force'); if (fo) fo.oninput = () => { ui.force = +fo.value; fo.nextElementSibling.textContent = fo.value; };
  const st = document.getElementById('setT'); if (st) st.oninput = () => { ui.setT = +st.value; st.nextElementSibling.textContent = st.value + '°C'; };
  const cp = document.getElementById('colorPick'); if (cp) cp.oninput = () => { const h = cp.value; ui.color = (0xff000000 | (parseInt(h.slice(5, 7), 16) << 16) | (parseInt(h.slice(3, 5), 16) << 8) | parseInt(h.slice(1, 3), 16)) >>> 0; };
  const fs = document.getElementById('fanSeg'); if (fs) fs.onclick = e => { const v = e.target.closest('button')?.dataset.v; if (v != null) { ui.fanDir = +v; renderOpts(); } };
  const ac = document.getElementById('ammoClear'); if (ac) ac.onclick = () => { ammo = null; renderAmmo(); };
  const bs = document.getElementById('boomSize'); if (bs) bs.oninput = () => { ui.boom = +bs.value; bs.nextElementSibling.textContent = bs.value; };
  ammoCanvas = document.getElementById('ammoCv');
  renderAmmo();
}
function renderAmmo() {
  const c = document.getElementById('ammoCv'), tx = document.getElementById('ammoTxt'); if (!c) return;
  const g = c.getContext('2d'); g.fillStyle = '#0c0f14'; g.fillRect(0, 0, 96, 54);
  if (!ammo) { tx.textContent = '등록된 탄 없음. 그린 물체를 한 번 쏘면 그 모양이 탄이 돼요.'; return; }
  const sc = Math.max(1, Math.min(6, Math.floor(Math.min(90 / ammo.w, 48 / ammo.h))));
  const ox = (96 - ammo.w * sc) / 2, oy = (54 - ammo.h * sc) / 2;
  for (const [dx, dy, t] of ammo.cells) { g.fillStyle = `rgb(${MATS[t].c.join(',')})`; g.fillRect(ox + (dx - ammo.minx) * sc, oy + (dy - ammo.miny) * sc, sc, sc); }
  tx.innerHTML = `<b style="color:var(--fg)">${ammo.name}</b><br>입자 ${ammo.cells.length}개 · 질량 ${ammo.mass.toFixed(0)}`;
}


// ---- periodic table picker
const PSYM = 'H He Li Be B C N O F Ne Na Mg Al Si P S Cl Ar K Ca Sc Ti V Cr Mn Fe Co Ni Cu Zn Ga Ge As Se Br Kr Rb Sr Y Zr Nb Mo Tc Ru Rh Pd Ag Cd In Sn Sb Te I Xe Cs Ba La Ce Pr Nd Pm Sm Eu Gd Tb Dy Ho Er Tm Yb Lu Hf Ta W Re Os Ir Pt Au Hg Tl Pb Bi Po At Rn Fr Ra Ac Th Pa U Np Pu Am Cm Bk Cf Es Fm Md No Lr Rf Db Sg Bh Hs Mt Ds Rg Cn Nh Fl Mc Lv Ts Og'.split(' ');
function pPos(z) {
  if (z === 1) return [1, 1]; if (z === 2) return [1, 18];
  if (z <= 10) return [2, z <= 4 ? z - 2 : z + 8]; if (z <= 18) return [3, z <= 12 ? z - 10 : z];
  if (z <= 36) return [4, z - 18]; if (z <= 54) return [5, z - 36];
  if (z <= 56) return [6, z - 54]; if (z <= 71) return [9, z - 54]; if (z <= 86) return [6, z - 68];
  if (z <= 88) return [7, z - 86]; if (z <= 103) return [10, z - 86]; return [7, z - 100];
}
let ptEl = null;
function openPTable() {
  if (!ptEl) {
    ptEl = document.createElement('div'); ptEl.className = 'ptab'; ptEl.hidden = true;
    ptEl.onclick = e => { if (e.target === ptEl) closePTable(); };
    document.body.appendChild(ptEl);
  }
  const byZ = {}; for (const t of ELEMS) { const mm = MATS[t]; if (!mm.iso) byZ[mm.Z] = t; }
  const cell = (t, label, z) => {
    const mm = MATS[t]; const cls = ['el']; if (mm.ht) cls.push('rad');
    if (ui.L.k === 'm' && ui.L.id === t) cls.push('l'); if (ui.R.k === 'm' && ui.R.id === t) cls.push('r');
    return `<button type="button" class="${cls.join(' ')}" data-t="${t}" title="${mm.name}: ${mm.d.replace(/"/g, '')}">${z ? `<small>${z}</small>` : ''}<b>${label}</b><small>${mm.name}</small><i style="background:rgb(${mm.c.join(',')})"></i></button>`;
  };
  let g = '';
  for (let z = 1; z <= 118; z++) {
    const [row, col] = pPos(z); const t = byZ[z];
    g += t ? cell(t, PSYM[z - 1], z).replace('<button', `<button style="grid-row:${row};grid-column:${col}"`) : `<div class="el no" style="grid-row:${row};grid-column:${col}" title="${z}번 ${PSYM[z - 1]}: 실제로 덩어리를 만들 수 없을 만큼 빨리 붕괴해서 넣지 않았어요."><small>${z}</small><b>${PSYM[z - 1]}</b></div>`;
  }
  g += `<div class="el no" style="grid-row:6;grid-column:3"><small>57–71</small></div><div class="el no" style="grid-row:7;grid-column:3"><small>89–103</small></div><div class="gap" style="grid-row:8"></div>`;
  const extra = [EL.DIAMOND, EL.CO60, EL.U235, MAGNET].map((t, k) => cell(t, MATS[t].sym || '자', 0).replace("<button", `<button style="grid-row:11;grid-column:${k * 2 + 1} / span 2;aspect-ratio:2.2/1.1"`)).join('');
  ptEl.innerHTML = `<div class="box" role="dialog" aria-label="주기율표"><div class="top"><p>원소를 고르세요. 왼쪽 클릭은 주 재질, 오른쪽 클릭은 보조 재질. 초록 기호는 방사성, 흐린 칸(101번 이후)은 몇 초도 못 버티고 붕괴해서 넣지 않았어요. 맨 아래 줄은 동위 원소와 특수 재질이에요.</p><button class="btn" type="button" id="ptClose">닫기</button></div><div class="grid">${g}<div class="gap" style="grid-row:11;grid-column:9 / span 10;font-size:12px;color:var(--dim);display:flex;align-items:center;height:auto">← 동위 원소·특수 재질</div>${extra}</div></div>`;
  ptEl.querySelectorAll('button.el').forEach(b => {
    const t = +b.dataset.t;
    b.onclick = () => { setItem('L', m(t)); closePTable(); };
    b.oncontextmenu = e => { e.preventDefault(); setItem('R', m(t)); closePTable(); };
    b.onmouseenter = () => { descEl.textContent = MATS[t].d; };
  });
  document.getElementById('ptClose').onclick = closePTable;
  ptEl.hidden = false;
}
function closePTable() { if (ptEl) ptEl.hidden = true; }
