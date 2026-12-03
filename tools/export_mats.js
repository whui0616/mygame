// web/a_mats.js의 재질 정의를 네이티브용 assets/mats.json으로 내보낸다.
// 실행: node tools/export_mats.js
const fs = require('fs'), path = require('path');
const web = p => fs.readFileSync(path.join(__dirname, '..', 'web', p), 'utf8');
const mats = web('a_mats.js');
const eng = web('c_engine.js');
const items = web('d_items.js');
const bt = eng.slice(eng.indexOf('const MTW = 12;'), eng.indexOf('buildMatTable();'))
  .replace(/const MTW = 12; const matTex = [^\n]*\n/, 'const MTW = 12;\n')
  .replace(/\n\s*gl\.bindTexture[^\n]*\n/, '\n  return d;\n');
const tools = items.slice(items.indexOf('const TOOLS = {'), items.indexOf('function m(id)'));
const src = mats + `
const SUB_DEFAULT = 48;
${bt}
function m(id) { return { k: 'm', id }; }
function tl(id) { return { k: 't', id }; }
${tools}
const table = Array.from(buildMatTable());
const out = {
  W, H, AMB, MTW, SUB: SUB_DEFAULT,
  table,
  mats: MATS.map((m, t) => ({ id: t, name: m.name, desc: m.d || '', kind: m.kind, c: m.c, sym: m.sym || null, z: m.Z || null, iso: !!m.iso, pin: ALWAYS_PIN(t), hp: m.hp === Infinity ? 1e6 : (m.hp || 1), t0: m.t0 != null ? m.t0 : AMB })),
  tools: Object.fromEntries(Object.entries(TOOLS).map(([k, v]) => [k, { name: v.name, c: v.c, desc: v.d, brush: !!v.brush }])),
  cats: CATS.map(([n, list]) => ({ name: n, items: list.map(e => e.k === 'm' ? { m: e.id } : { t: e.id }) })),
  ids: { WALL, SAND, WATER, OIL, STONE, STEEL, WOOD, GLASS, GRAVEL, SAWDUST, SHARD, SMOKE, STEAM, FIRE, TNT, METAL, GUNPOW, ICE, MOLTEN, CLONE, VOID, ACID, SALT, BRINE, SNOW, FGAS, NITRO, VINE, RUBBER, COPPER, COAL, TUNG, CRYO, CELL, TITAN, CERAMIC, CONCRETE, LEAD, ALUM, ARAMID, PLASTIC, HEX, FRAG, THERMITE, CRYOB, EMPB, HEATER, COOLER, PUMP, SUCK, FAN, ERA, HEATC, SKIN, FAT, MUSCLE, BONE, CART, TENDON, ORGAN, BRAIN, BLOOD, BONEFRAG, GEL, VAPOR, MAGNET },
  el: EL,
};
require('fs').writeFileSync(process.argv[2], JSON.stringify(out));
console.log('mats', MATS.length, 'table', table.length);
})();
`;
fs.writeFileSync('/tmp/claude-0/exp.js', src);
require('child_process').execFileSync('node', ['/tmp/claude-0/exp.js', path.join(__dirname, '..', 'assets', 'mats.json')], { stdio: 'inherit' });
