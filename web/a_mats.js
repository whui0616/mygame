(() => {
'use strict';
// ───────────────────────── world & materials ─────────────────────────
// Every grain is a particle with its own position and velocity, simulated on the GPU (WebGL2).
// Solids are particles tied together by breakable, bendable bonds; liquids, powders and gases are loose particles.
const W = 480, H = 208, S = 4, AMB = 22;
const PW = 512, PH = 256, NP = PW * PH;
const K_EMPTY = 0, K_SOLID = 1, K_POWDER = 2, K_LIQUID = 3, K_GAS = 4, K_FIRE = 5;
const E = 0, WALL = 1, SAND = 2, WATER = 3, OIL = 4, STONE = 5, STEEL = 6, WOOD = 7, GLASS = 8,
      GRAVEL = 9, SAWDUST = 10, SHARD = 11, SMOKE = 12, STEAM = 13, FIRE = 14, TNT = 15, METAL = 16, GUNPOW = 17,
      ICE = 18, MOLTEN = 19, CLONE = 20, VOID = 21, ACID = 22, SALT = 23, BRINE = 24, SNOW = 25, FGAS = 26, NITRO = 27,
      VINE = 28, RUBBER = 29, COPPER = 30, COAL = 31, TUNG = 32, CRYO = 33, CELL = 34,
      TITAN = 35, CERAMIC = 36, CONCRETE = 37, LEAD = 38, ALUM = 39, ARAMID = 40, PLASTIC = 41,
      HEX = 42, FRAG = 43, THERMITE = 44, CRYOB = 45, EMPB = 46, HEATER = 47, COOLER = 48, PUMP = 49, SUCK = 50, FAN = 51, ERA = 52, HEATC = 53,
      SKIN = 54, FAT = 55, MUSCLE = 56, BONE = 57, CART = 58, TENDON = 59, ORGAN = 60, BRAIN = 61, BLOOD = 62, BONEFRAG = 63, GEL = 64;
const FROZEN = 1; // oid shared by cells that solidify on their own
const MATS = [];
const def = (id, o) => { MATS[id] = Object.assign({ v: 8, drag: 0.02, grav: 1, dens: 1, hp: 1, cond: .1, t0: AMB, pb: Infinity }, o); };
def(E,      { name: '지우개', kind: K_EMPTY, c: [40, 44, 52], cond: .02, d: '붓 안의 모든 것을 지워요.' });
def(WALL,   { name: '벽', kind: K_SOLID, dens: 99, hp: Infinity, c: [64, 70, 82], v: 6, cond: .02, d: '부서지지 않고 늘 고정돼요. 열도 거의 막아요.' });
def(SAND,   { name: '모래', kind: K_POWDER, dens: 1.6, c: [212, 178, 112], v: 16, drag: .03, slip: .85, cond: .08, d: '쌓이며 흘러내리는 가루. 1600°C 넘게 달구면 녹아서 유리가 돼요.' });
def(WATER,  { name: '물', kind: K_LIQUID, dens: 1.0, c: [44, 110, 214], v: 7, disp: 5, cond: .2, d: '0°C 아래면 얼음, 100°C 넘으면 증기. 불을 꺼요.' });
def(OIL,    { name: '기름', kind: K_LIQUID, dens: .8, c: [104, 80, 34], v: 6, disp: 3, flam: .07, ign: 260, cond: .08, d: '물에 뜨고 잘 타요.' });
def(STONE,  { name: '돌', kind: K_SOLID, dens: 2.5, hp: 60, c: [128, 127, 122], v: 13, debris: GRAVEL, ric: .35, cond: .12, pb: 30, melt: 1100, d: '단단한 고체. 부서지면 자갈, 1100°C에서 녹아요. 내구 60.' });
def(STEEL,  { name: '강철', kind: K_SOLID, dens: 7.8, hp: 220, c: [152, 166, 184], v: 7, debris: METAL, ric: .85, spark: 1, cond: .22, melt: 1450, d: '가장 단단하고 무거운 고체. 열을 잘 전해요. 내구 220, 밀도 7.8.' });
def(WOOD,   { name: '나무', kind: K_SOLID, dens: .6, hp: 25, c: [150, 96, 52], v: 15, debris: SAWDUST, flam: .012, ign: 280, cond: .04, pb: 18, d: '가볍고 물에 떠요. 천천히 타요. 내구 25.' });
def(GLASS,  { name: '유리', kind: K_SOLID, dens: 2.5, hp: 6, c: [150, 210, 226], v: 9, debris: SHARD, brittle: 1, cond: .1, pb: 7, melt: 1400, d: '잘 깨지고 금이 번져요. 압력에도 약해요. 내구 6.' });
def(GRAVEL, { name: '자갈', kind: K_POWDER, dens: 2.5, c: [104, 104, 100], v: 20, drag: .015, slip: .55, cond: .1, melt: 1100, d: '돌이 부서진 가루.' });
def(SAWDUST,{ name: '톱밥', kind: K_POWDER, dens: .45, c: [198, 158, 98], v: 14, drag: .09, slip: .7, flam: .12, ign: 220, cond: .04, d: '가벼워서 바람에 잘 날리고 금방 타요.' });
def(SHARD,  { name: '유리 조각', kind: K_POWDER, dens: 2.5, c: [196, 236, 246], v: 18, drag: .02, slip: .6, cond: .1, melt: 1400, d: '깨진 유리.' });
def(SMOKE,  { name: '연기', kind: K_GAS, dens: .01, c: [84, 86, 94], v: 12, drag: .3, grav: -.12, life: [90, 220], cond: .03, d: '떠오르다 흩어져요.' });
def(STEAM,  { name: '증기', kind: K_GAS, dens: .01, c: [196, 206, 218], v: 8, drag: .3, grav: -.22, cond: .06, t0: 120, d: '식으면 다시 물방울이 돼요.' });
def(FIRE,   { name: '불', kind: K_FIRE, dens: .01, c: [255, 140, 40], v: 0, drag: .25, grav: -.35, life: [14, 40], cond: .2, t0: 900, d: '주변을 달구고 탈 것에 옮겨 붙어요.' });
def(TNT,    { name: '폭약', kind: K_SOLID, dens: 1.6, hp: 12, c: [196, 50, 44], v: 10, blast: { r: 5, P: 55 }, flam: .4, ign: 250, cond: .05, pb: 12, d: '충격, 불, 열에 터져요. 옆 폭약도 연쇄 폭발해요.' });
def(METAL,  { name: '쇳가루', kind: K_POWDER, dens: 4, c: [112, 118, 130], v: 14, drag: .015, slip: .5, cond: .18, melt: 1450, d: '강철이 부서진 가루.' });
def(GUNPOW, { name: '화약', kind: K_POWDER, dens: 1.2, c: [60, 60, 66], v: 14, drag: .03, slip: .75, flam: .9, ign: 200, cond: .05, d: '불이 닿으면 작게 터지는 가루.' });
def(ICE,    { name: '얼음', kind: K_SOLID, dens: .9, hp: 15, c: [176, 214, 240], v: 6, cond: .18, t0: -20, pb: 14, d: '0°C 넘으면 녹아요. 물보다 가벼워서 떠요.' });
def(MOLTEN, { name: '용암', kind: K_LIQUID, dens: 2.6, c: [255, 110, 20], v: 10, disp: 1, cond: .14, t0: 1500, d: '녹은 돌이나 금속. 식으면 원래 재질로 굳어요. 닿는 것을 달궈요.' });
def(CLONE,  { name: '복제기', kind: K_SOLID, dens: 99, hp: Infinity, c: [170, 150, 40], v: 8, cond: 0, d: '처음 닿은 재질을 기억하고 계속 만들어 내요. 고정돼요.' });
def(VOID,   { name: '소멸기', kind: K_SOLID, dens: 99, hp: Infinity, c: [70, 24, 92], v: 10, cond: 0, d: '닿는 것을 지워 없애요. 고정돼요.' });
def(ACID,   { name: '부식액', kind: K_LIQUID, dens: 1.1, c: [120, 230, 60], v: 10, disp: 4, cond: .1, d: '닿는 것을 녹여 없애며 스스로도 줄어요. 유리와 벽은 못 녹여요. 단단한 것일수록 오래 버텨요.' });
def(SALT,   { name: '소금', kind: K_POWDER, dens: 2.1, c: [236, 236, 230], v: 6, drag: .025, slip: .7, cond: .08, d: '물에 녹아 소금물이 돼요.' });
def(BRINE,  { name: '소금물', kind: K_LIQUID, dens: 1.03, c: [70, 140, 200], v: 8, disp: 5, cond: .2, d: '전기가 통해요. 전기를 흘리면 가연 가스가 올라와요. -20°C에서 얼어요.' });
def(SNOW,   { name: '눈', kind: K_POWDER, dens: .3, c: [232, 240, 250], v: 5, drag: .08, slip: .4, cond: .06, t0: -10, d: '가볍게 쌓이고 0°C 넘으면 녹아 물이 돼요.' });
def(FGAS,   { name: '가연 가스', kind: K_GAS, dens: .01, c: [160, 200, 120], v: 10, drag: .3, grav: -.05, cond: .03, flam: 1, ign: 400, d: '공기 중에 퍼지다가 불이나 불꽃이 닿으면 한꺼번에 터져요.' });
def(NITRO,  { name: '액체 폭약', kind: K_LIQUID, dens: 1.4, c: [200, 220, 90], v: 8, disp: 3, cond: .06, flam: .6, ign: 160, d: '세게 부딪히거나 달궈지면 크게 터지는 액체.' });
def(VINE,   { name: '덩굴', kind: K_SOLID, dens: .8, hp: 18, c: [60, 160, 70], v: 18, debris: SAWDUST, flam: .02, ign: 250, burns: 1, cond: .05, pb: 20, d: '닿은 물을 빨아들여 자라요. 그린 덩어리째로 커져요. 타요.' });
def(RUBBER, { name: '고무', kind: K_SOLID, dens: 1.1, hp: 40, c: [60, 52, 60], v: 10, cond: .02, bounce: .75, d: '부딪히면 튀어 올라요. 고무 탄이나 고무 바닥으로 써 보세요.' });
def(COPPER, { name: '구리', kind: K_SOLID, dens: 8.9, hp: 120, c: [200, 120, 70], v: 8, debris: METAL, ric: .5, cond: .25, melt: 1085, elec: 1, eheat: .5, d: '전기와 열을 가장 잘 전해요. 전선으로 쓰세요.' });
def(COAL,   { name: '석탄', kind: K_SOLID, dens: 1.3, hp: 30, c: [40, 38, 40], v: 14, flam: .006, ign: 400, burns: 3, cond: .04, d: '붙기 어렵지만 한번 타면 오래, 뜨겁게 타요.' });
def(TUNG,   { name: '텅스텐', kind: K_SOLID, dens: 19.3, hp: 600, c: [120, 124, 120], v: 6, debris: METAL, ric: .9, spark: 1, cond: .17, melt: 3400, elec: 1, eheat: 60, d: '아주 무겁고 단단해서 관통탄에 좋아요. 전기를 흘리면 뜨겁게 달아올라요. 내구 600, 밀도 19.3.' });
def(CRYO,   { name: '극저온액', kind: K_LIQUID, dens: .8, c: [180, 230, 255], v: 6, disp: 6, cond: .2, t0: -196, d: '-196°C 액체. 닿는 것을 순식간에 얼리고 데워지면 날아가요.' });
def(CELL,   { name: '전지', kind: K_SOLID, dens: 99, hp: Infinity, c: [230, 200, 60], v: 6, cond: .05, d: '붙어 있는 전도체(강철, 구리, 텅스텐, 소금물, 쇳가루)에 주기적으로 전기를 흘려요. 고정돼요.' });
MATS[STEEL].elec = 1; MATS[STEEL].eheat = 6; MATS[METAL].elec = 1; MATS[METAL].eheat = 4; MATS[BRINE].elec = 1; MATS[BRINE].eheat = .1;
def(TITAN,  { name: '티타늄', kind: K_SOLID, dens: 4.5, hp: 320, c: [176, 180, 192], v: 6, debris: METAL, ric: .8, spark: 1, cond: .07, melt: 1668, elec: 1, eheat: 3, d: '강철보다 가볍고 더 단단해요. 열은 잘 안 전해요. 내구 320, 밀도 4.5.' });
def(CERAMIC,{ name: '세라믹', kind: K_SOLID, dens: 3.9, hp: 280, c: [226, 220, 204], v: 5, brittle: .6, cond: .02, melt: 2050, pb: 60, d: '매우 단단하지만 깨질 때는 넓게 산산조각 나요. 열을 거의 막아요. 내구 280.' });
def(CONCRETE,{ name: '콘크리트', kind: K_SOLID, dens: 2.4, hp: 90, c: [150, 150, 144], v: 12, debris: GRAVEL, ric: .3, cond: .08, pb: 40, melt: 1500, meltTo: STONE, d: '돌보다 단단한 건축 재료. 부서지면 자갈. 내구 90.' });
def(LEAD,   { name: '납', kind: K_SOLID, dens: 11.3, hp: 45, c: [92, 98, 114], v: 6, debris: METAL, cond: .1, melt: 327, elec: 1, eheat: 2, d: '아주 무겁고 무른 금속. 납 탄은 무겁지만 부딪히면 잘 뭉개져요. 327°C에서 녹아요.' });
def(ALUM,   { name: '알루미늄', kind: K_SOLID, dens: 2.7, hp: 80, c: [200, 206, 216], v: 6, debris: METAL, cond: .24, melt: 660, elec: 1, eheat: .5, d: '가볍고 전기와 열을 잘 전해요. 660°C에서 녹아요.' });
def(ARAMID, { name: '아라미드 섬유', kind: K_SOLID, dens: 1.4, hp: 160, c: [214, 184, 70], v: 12, debris: SAWDUST, absorb: 1.5, flam: .01, ign: 450, burns: 1, cond: .02, d: '가볍지만 탄의 에너지를 크게 흡수하는 방탄 섬유. 세라믹 뒤에 받쳐 보세요.' });
def(PLASTIC,{ name: '플라스틱', kind: K_SOLID, dens: .95, hp: 20, c: [226, 92, 122], v: 8, debris: SAWDUST, cond: .02, melt: 160, flam: .02, ign: 350, d: '가볍고 물에 떠요. 160°C에서 녹아 흐르고 타요.' });
def(HEX,    { name: '고성능 폭약', kind: K_SOLID, dens: 1.7, hp: 30, c: [232, 222, 196], v: 6, blast: { r: 9, P: 110 }, ign: 450, cond: .03, d: '불로는 안 터지고 폭발, 전기, 강한 충격, 450°C 열로만 터져요. 위력이 아주 커요.' });
def(FRAG,   { name: '파편 폭약', kind: K_SOLID, dens: 3, hp: 20, c: [118, 96, 72], v: 10, blast: { r: 5, P: 40, k: 1 }, flam: .3, ign: 250, cond: .05, d: '터지면서 강철 파편 수십 개를 사방으로 쏴요. 파편도 관통 계산을 해요.' });
def(THERMITE,{ name: '테르밋', kind: K_POWDER, dens: 2.5, c: [150, 82, 70], v: 12, drag: .02, slip: .7, ign: 700, cond: .05, d: '불이 잘 안 붙지만 붙으면 2800°C 쇳물이 돼서 강철판도 녹여 뚫어요.' });
def(CRYOB,  { name: '냉기 폭탄', kind: K_SOLID, dens: 1.5, hp: 12, c: [120, 200, 232], v: 8, blast: { r: 8, P: 35, k: 2 }, flam: .3, ign: 250, cond: .05, d: '불 대신 영하 수백 도의 냉기를 뿜어 주변을 얼려요.' });
def(EMPB,   { name: '전자기 폭탄', kind: K_SOLID, dens: 2, hp: 12, c: [112, 120, 204], v: 8, blast: { r: 16, P: 10, k: 3 }, flam: .3, ign: 250, cond: .05, d: '넓은 범위의 전도체에 한꺼번에 전기를 흘려요. 폭발력은 약해요.' });
def(HEATER, { name: '가열판', kind: K_SOLID, dens: 99, hp: Infinity, c: [200, 74, 50], v: 6, cond: .25, fixed: 1, keepT: 800, d: '늘 800°C를 유지하며 닿는 것을 달궈요. 고정돼요.' });
def(COOLER, { name: '냉각판', kind: K_SOLID, dens: 99, hp: Infinity, c: [70, 140, 214], v: 6, cond: .25, fixed: 1, keepT: -150, d: '늘 -150°C를 유지하며 닿는 것을 얼려요. 고정돼요.' });
def(PUMP,   { name: '압력 펌프', kind: K_SOLID, dens: 99, hp: Infinity, c: [206, 120, 142], v: 6, cond: .02, fixed: 1, pump: 1, d: '주변 기압을 계속 높여요. 막힌 공간에 두면 압력으로 벽을 터뜨려요. 고정돼요.' });
def(SUCK,   { name: '흡입기', kind: K_SOLID, dens: 99, hp: Infinity, c: [120, 112, 206], v: 6, cond: .02, fixed: 1, pump: -1, d: '주변 기압을 낮춰 가루와 기체를 빨아들여요. 고정돼요.' });
def(FAN,    { name: '송풍기', kind: K_SOLID, dens: 99, hp: Infinity, c: [140, 204, 204], v: 6, cond: .02, fixed: 1, d: '정한 방향으로 계속 바람을 보내요. 방향은 그리기 전에 고르세요. 고정돼요.' });
def(ERA,    { name: '반응 장갑', kind: K_SOLID, dens: 2.2, hp: 30, c: [150, 128, 60], v: 8, debris: METAL, era: { r: 3, P: 40 }, cond: .05, d: '전차에 붙이는 폭발 반응 타일. 빠른 탄이 닿으면 스스로 터져 탄을 비틀고 늦추며, 성형 작약의 금속 분류를 크게 흩어요. 불이나 옆 폭발로는 안 터져요. 타일 사이를 띄워 붙이세요.' });
def(HEATC,  { name: '성형 작약', kind: K_SOLID, dens: 1.7, hp: 15, c: [214, 120, 60], v: 8, blast: { r: 3, P: 30, k: 4 }, ign: 300, cond: .04, d: '터지면 녹은 구리 분류를 한 방향으로 쏘아 두꺼운 강철도 뚫어요. 날아가던 중이면 나는 방향, 붙여 놓았으면 닿은 쪽으로 쏴요. 탄 머리에 붙여 쓰세요. 반응 장갑과 세라믹에 약해요.' });
def(SKIN,   { name: '피부', kind: K_SOLID, dens: 1.1, hp: 10, c: [222, 172, 140], v: 8, flam: .005, ign: 320, cond: .03, t0: 33, d: '질기고 잘 늘어나는 겉껍질. 늘어났다가 한계를 넘으면 찢어져요. 체온 33°C. 내구 10.' });
def(FAT,    { name: '지방', kind: K_SOLID, dens: .92, hp: 5, c: [238, 220, 160], v: 8, flam: .03, ign: 300, cond: .02, t0: 36, d: '무르고 가벼운 층. 충격을 조금 받아 주고 열을 막아요. 달구면 기름처럼 타요. 물에 떠요. 내구 5.' });
def(MUSCLE, { name: '근육', kind: K_SOLID, dens: 1.06, hp: 18, c: [170, 46, 52], v: 10, debris: BLOOD, flam: .004, ign: 340, cond: .05, t0: 37, d: '말랑하지만 질겨서 탄의 에너지를 먹어요. 찢어지면 피가 흘러요. 내구 18.' });
def(BONE,   { name: '뼈', kind: K_SOLID, dens: 1.9, hp: 70, c: [236, 230, 210], v: 6, debris: BONEFRAG, brittle: .5, cond: .04, t0: 37, pb: 25, d: '단단하지만 휘지 않아서 세게 맞으면 금이 번지며 부러지고 뼛조각이 튀어요. 내구 70.' });
def(CART,   { name: '연골', kind: K_SOLID, dens: 1.1, hp: 25, c: [196, 218, 214], v: 6, cond: .04, t0: 37, d: '뼈와 뼈 사이 관절에 넣는 탄력 있는 쿠션. 휘고 튀어요. 내구 25.' });
def(TENDON, { name: '힘줄', kind: K_SOLID, dens: 1.12, hp: 40, c: [240, 232, 214], v: 6, cond: .04, t0: 37, d: '근육과 뼈를 잇는 아주 질긴 끈. 많이 늘어나도 잘 안 끊겨요. 내구 40.' });
def(ORGAN,  { name: '장기', kind: K_SOLID, dens: 1.05, hp: 6, c: [140, 52, 74], v: 12, debris: BLOOD, cond: .05, t0: 37, d: '무르고 약한 속살. 충격파와 압력에도 잘 다쳐요. 터지면 피가 쏟아져요. 내구 6.' });
def(BRAIN,  { name: '뇌', kind: K_SOLID, dens: 1.04, hp: 3, c: [230, 176, 182], v: 8, debris: BLOOD, cond: .05, t0: 37, d: '가장 약한 조직. 머리뼈 안에 넣어 보세요. 내구 3.' });
def(BLOOD,  { name: '피', kind: K_LIQUID, dens: 1.06, c: [128, 10, 22], v: 8, disp: 3, cond: .15, t0: 37, d: '물보다 조금 무겁고 끈적해요. 전기가 통해요. 0°C 아래면 얼고 100°C 넘으면 증발해요.' });
def(BONEFRAG,{ name: '뼛조각', kind: K_POWDER, dens: 1.9, c: [214, 206, 182], v: 16, drag: .02, slip: .6, cond: .04, d: '부러진 뼈 부스러기.' });
def(GEL,    { name: '탄도 젤라틴', kind: K_SOLID, dens: 1.0, hp: 8, c: [226, 196, 120], v: 6, cond: .05, d: '사람 살과 비슷한 시험용 젤리 덩어리. 탄이 얼마나 깊이 들어가고 얼마나 넓게 찢는지 보기 좋아요. 내구 8.' });
MATS[BLOOD].elec = 1; MATS[BLOOD].eheat = .1;
MATS[WOOD].burns = 1; MATS[CERAMIC].erode = 1.8;
MATS[GUNPOW].blast = { r: 4, P: 30 }; MATS[NITRO].blast = { r: 6, P: 75 }; MATS[FGAS].blast = { r: 3, P: 18 };
MATS[GRAVEL].meltTo = STONE; MATS[SHARD].meltTo = GLASS; MATS[METAL].meltTo = STEEL; MATS[GLASS].brittle = 1;
MATS[ERA].blast = { r: 3, P: 45, k: 0 }; MATS[ERA].sens = 1; delete MATS[ERA].era;
MATS[CELL].elec = 1; MATS[CELL].eheat = 0;
const MECH_X = {}, BURN_X = {};
// ───── elements (generated by a_elems.py) ─────
const VAPOR = 65, MAGNET = 66;
const EL = {H: 67, HE: 68, LI: 69, BE: 70, B: 71, C: 72, DIAMOND: 73, N: 74, O: 75, F: 76, NE: 77, NA: 78, MG: 79, SI: 80, P: 81, S: 82, CL: 83, AR: 84, K: 85, CA: 86, SC: 87, V: 88, CR: 89, MN: 90, FE: 91, CO: 92, CO60: 93, NI: 94, ZN: 95, GA: 96, GE: 97, AS: 98, SE: 99, BR: 100, KR: 101, RB: 102, SR: 103, Y: 104, ZR: 105, NB: 106, MO: 107, TC: 108, RU: 109, RH: 110, PD: 111, AG: 112, CD: 113, IN: 114, SN: 115, SB: 116, TE: 117, I: 118, XE: 119, CS: 120, BA: 121, LA: 122, CE: 123, PR: 124, ND: 125, PM: 126, SM: 127, EU: 128, GD: 129, TB: 130, DY: 131, HO: 132, ER: 133, TM: 134, YB: 135, LU: 136, HF: 137, TA: 138, RE: 139, OS: 140, IR: 141, PT: 142, AU: 143, HG: 144, TL: 145, BI: 146, PO: 147, AT: 148, RN: 149, FR: 150, RA: 151, AC: 152, TH: 153, PA: 154, U: 155, U235: 156, NP: 157, PU: 158, AM: 159, CM: 160, BK: 161, CF: 162, ES: 163, FM: 164, AL: ALUM, TI: TITAN, CU: COPPER, W: TUNG, PB: LEAD};
const ELEMS = [];
def(VAPOR, { name: '증기', kind: K_GAS, dens: .01, c: [200, 200, 210], v: 10, drag: .3, grav: -.08, cond: .05, hide: 1, d: '끓어서 기체가 된 물질. 식으면 다시 액체로 돌아가요.' });
def(MAGNET, { name: '자석', kind: K_SOLID, dens: 7.5, hp: 90, c: [190, 60, 60], v: 6, debris: METAL, cond: .05, fer: 3, cur: 310, mag: 1, d: '네오디뮴 자석. 철, 코발트, 니켈, 강철, 쇳가루를 끌어당겨요. 310°C 넘게 달구면 자력을 잃어요.' });
def(67, { name: '수소', kind: K_GAS, dens: 0.004, c: [200, 170, 230], v: 7, sym: 'H', Z: 1, mp: -259, boil: -253, grav: -0.3, drag: .3, cond: .03, ign: 500, glow: 1, blast: { r: 3, P: 20 }, d: "가장 가벼운 기체. 불이나 불꽃이 닿으면 폭발해요. 전기를 흘리면 분홍빛으로 빛나요." }); ELEMS.push(67);
MECH_X[67] = { drag: .12 };
def(68, { name: '헬륨', kind: K_GAS, dens: 0.005, c: [240, 200, 160], v: 7, sym: 'He', Z: 2, mp: -272, boil: -269, grav: -0.25, drag: .3, cond: .03, glow: 1, d: "가볍고 아무것과도 반응하지 않는 기체. 전기를 흘리면 살구빛으로 빛나요. -269°C 아래로 식히면 액체가 돼요." }); ELEMS.push(68);
MECH_X[68] = { drag: .12 };
def(69, { name: '리튬', kind: K_SOLID, dens: 0.53, c: [196, 196, 190], v: 7, sym: 'Li', Z: 3, hp: 6, melt: 180, boil: 1330, cond: .1, ign: 180, wr: 0.3, nab: 0.6, burnT: 1000, elec: 1, eheat: 2, d: "가장 가벼운 금속. 물에 뜨면서 거품(수소)을 내며 반응해요. 중성자를 꽤 잘 흡수해요." }); ELEMS.push(69);
MECH_X[69] = { st: 0.3, y: 0.08 };
BURN_X[69] = 2;
def(70, { name: '베릴륨', kind: K_SOLID, dens: 1.85, c: [160, 170, 160], v: 7, sym: 'Be', Z: 4, hp: 120, melt: 1287, boil: 2470, cond: .1, tox: 0.5, mod: 0.7, elec: 1, eheat: 3, brittle: 0.3, d: "가볍고 단단한 금속. 중성자를 튕겨 되돌리는 감속재·반사재예요. 가루나 조각은 몸에 해로워요." }); ELEMS.push(70);
MECH_X[70] = { st: 0.05 };
def(71, { name: '붕소', kind: K_SOLID, dens: 2.34, c: [90, 70, 60], v: 7, sym: 'B', Z: 5, hp: 200, melt: 2076, boil: 3927, cond: .1, nab: 3, brittle: 0.3, d: "아주 단단하고 잘 깨지는 준금속. 중성자를 강하게 흡수해서 원자로 제어봉에 써요." }); ELEMS.push(71);
MECH_X[71] = { st: 0.05 };
def(72, { name: '흑연', kind: K_SOLID, dens: 2.2, c: [50, 52, 56], v: 7, sym: 'C', Z: 6, hp: 20, boil: 3640, cond: .1, ign: 750, mod: 1, burnT: 1500, elec: 1, eheat: 1, d: "무르고 미끄러운 탄소. 전기가 통하고 중성자를 늦춰서(감속) 핵분열을 잘 일어나게 해요. 녹지 않고 3640°C에서 바로 기체가 돼요." }); ELEMS.push(72);
MECH_X[72] = { st: 0.08 };
BURN_X[72] = 10;
def(73, { name: '다이아몬드', kind: K_SOLID, dens: 3.5, c: [200, 236, 245], v: 7, sym: 'C', Z: 6, hp: 900, boil: 3640, cond: .1, ign: 850, burnT: 1500, iso: 1, brittle: 0.25, d: "가장 단단한 물질. 하지만 세게 맞으면 결을 따라 쪼개지고, 850°C 넘게 달구면 타요." }); ELEMS.push(73);
MECH_X[73] = { st: 0.05 };
BURN_X[73] = 10;
def(74, { name: '질소', kind: K_GAS, dens: 0.01, c: [150, 120, 210], v: 7, sym: 'N', Z: 7, mp: -210, boil: -196, grav: -0.01, drag: .3, cond: .03, glow: 1, d: "공기의 대부분인 기체. -196°C 아래로 식히면 액체 질소가 돼요. 전기를 흘리면 보랏빛으로 빛나요." }); ELEMS.push(74);
MECH_X[74] = { drag: .12 };
def(75, { name: '산소', kind: K_GAS, dens: 0.011, c: [150, 190, 240], v: 7, sym: 'O', Z: 8, mp: -218, boil: -183, grav: 0.01, drag: .3, cond: .03, ox: 1, d: "불을 세게 만드는 기체. 타는 물체 옆에 있으면 더 뜨겁고 빠르게 타고, 불에 닿으면 함께 불길이 돼요. -183°C 아래면 액체 산소." }); ELEMS.push(75);
MECH_X[75] = { drag: .12 };
def(76, { name: '플루오린', kind: K_GAS, dens: 0.013, c: [220, 230, 140], v: 7, sym: 'F', Z: 9, mp: -220, boil: -188, grav: 0.02, drag: .3, cond: .03, cor: 2.5, tox: 0.6, d: "가장 사나운 원소. 거의 모든 것을 부식시키는 연노란 기체예요." }); ELEMS.push(76);
MECH_X[76] = { drag: .12 };
def(77, { name: '네온', kind: K_GAS, dens: 0.008, c: [255, 90, 50], v: 7, sym: 'Ne', Z: 10, mp: -249, boil: -246, grav: -0.08, drag: .3, cond: .03, glow: 1, d: "전기를 흘리면 주황빛으로 빛나는 기체(네온사인). 반응은 안 해요." }); ELEMS.push(77);
MECH_X[77] = { drag: .12 };
def(78, { name: '나트륨', kind: K_SOLID, dens: 0.97, c: [210, 210, 200], v: 7, sym: 'Na', Z: 11, hp: 4, melt: 98, boil: 883, cond: .1, ign: 130, wr: 0.7, burnT: 900, elec: 1, eheat: 1, d: "칼로 썰리는 무른 금속. 물에 닿으면 수소를 내며 터지고, 염소와 만나면 소금이 돼요." }); ELEMS.push(78);
MECH_X[78] = { st: 0.3, y: 0.08 };
BURN_X[78] = 2;
def(79, { name: '마그네슘', kind: K_SOLID, dens: 1.74, c: [200, 200, 205], v: 7, sym: 'Mg', Z: 12, hp: 50, melt: 650, boil: 1090, cond: .1, ign: 600, burnT: 3000, elec: 1, eheat: 1, d: "가벼운 금속. 불이 붙으면 3000°C로 눈부시게 타요." }); ELEMS.push(79);
MECH_X[79] = { st: 0.3, y: 0.08 };
BURN_X[79] = 3;
def(80, { name: '규소', kind: K_SOLID, dens: 2.33, c: [90, 100, 120], v: 7, sym: 'Si', Z: 14, hp: 80, melt: 1414, boil: 3265, cond: .1, brittle: 0.3, d: "반도체의 재료인 단단하고 잘 깨지는 준금속." }); ELEMS.push(80);
MECH_X[80] = { st: 0.05 };
def(81, { name: '인(백린)', kind: K_SOLID, dens: 1.82, c: [240, 236, 200], v: 7, sym: 'P', Z: 15, hp: 8, melt: 44, boil: 280, cond: .1, ign: 34, tox: 0.5, burnT: 800, brittle: 0.3, d: "34°C만 넘어도 저절로 불이 붙는 위험한 물질. 사람 체온에도 타올라요." }); ELEMS.push(81);
MECH_X[81] = { st: 0.05 };
BURN_X[81] = 1.5;
def(82, { name: '황', kind: K_POWDER, dens: 2.07, c: [230, 210, 60], v: 7, sym: 'S', Z: 16, melt: 115, boil: 445, cond: .1, ign: 232, burnT: 500, d: "노란 가루. 115°C에 녹고 불이 붙으면 파란 불꽃으로 타요." }); ELEMS.push(82);
BURN_X[82] = 2;
def(83, { name: '염소', kind: K_GAS, dens: 0.032, c: [190, 230, 90], v: 7, sym: 'Cl', Z: 17, mp: -101, boil: -34, grav: 0.08, drag: .3, cond: .03, cor: 1, tox: 0.6, d: "무겁고 독한 황록색 기체. 바닥으로 깔리며 닿는 것을 부식시켜요. 나트륨과 만나면 소금이 돼요." }); ELEMS.push(83);
MECH_X[83] = { drag: .12 };
def(84, { name: '아르곤', kind: K_GAS, dens: 0.018, c: [190, 120, 255], v: 7, sym: 'Ar', Z: 18, mp: -189, boil: -186, grav: 0.04, drag: .3, cond: .03, glow: 1, d: "공기보다 무거운 비활성 기체. 전기를 흘리면 보랏빛으로 빛나요." }); ELEMS.push(84);
MECH_X[84] = { drag: .12 };
def(85, { name: '칼륨', kind: K_SOLID, dens: 0.86, c: [200, 200, 210], v: 7, sym: 'K', Z: 19, hp: 3, melt: 63, boil: 759, cond: .1, ign: 100, wr: 1, burnT: 900, elec: 1, eheat: 1, d: "나트륨보다 더 사납게 물과 반응해 보랏빛 불꽃을 내며 터져요." }); ELEMS.push(85);
MECH_X[85] = { st: 0.3, y: 0.08 };
BURN_X[85] = 2;
def(86, { name: '칼슘', kind: K_SOLID, dens: 1.55, c: [214, 214, 206], v: 7, sym: 'Ca', Z: 20, hp: 40, melt: 842, boil: 1484, cond: .1, wr: 0.1, elec: 1, eheat: 1, d: "뼈와 석회의 원소. 물과 천천히 반응해 수소 거품을 내요." }); ELEMS.push(86);
MECH_X[86] = { st: 0.3, y: 0.08 };
def(87, { name: '스칸듐', kind: K_SOLID, dens: 2.99, c: [200, 200, 196], v: 7, sym: 'Sc', Z: 21, hp: 90, melt: 1541, boil: 2836, cond: .1, elec: 1, eheat: 3, d: "가볍고 단단한 금속. 알루미늄 합금에 조금 섞어 써요." }); ELEMS.push(87);
MECH_X[87] = { st: 0.3, y: 0.08 };
def(88, { name: '바나듐', kind: K_SOLID, dens: 6.0, c: [170, 175, 180], v: 7, sym: 'V', Z: 23, hp: 160, melt: 1910, boil: 3407, cond: .1, elec: 1, eheat: 4, d: "강철을 더 질기게 만드는 금속." }); ELEMS.push(88);
MECH_X[88] = { st: 0.3, y: 0.08 };
def(89, { name: '크로뮴', kind: K_SOLID, dens: 7.19, c: [190, 200, 214], v: 7, sym: 'Cr', Z: 24, hp: 200, melt: 1907, boil: 2671, cond: .1, elec: 1, eheat: 3, brittle: 0.3, d: "아주 단단하고 반짝이는 금속. 녹슬지 않는 도금에 써요." }); ELEMS.push(89);
MECH_X[89] = { st: 0.05 };
def(90, { name: '망가니즈', kind: K_SOLID, dens: 7.21, c: [160, 150, 150], v: 7, sym: 'Mn', Z: 25, hp: 120, melt: 1246, boil: 2061, cond: .1, elec: 1, eheat: 5, brittle: 0.3, d: "단단하지만 잘 부서지는 금속." }); ELEMS.push(90);
MECH_X[90] = { st: 0.05 };
def(91, { name: '철', kind: K_SOLID, dens: 7.87, c: [140, 140, 146], v: 7, sym: 'Fe', Z: 26, hp: 150, melt: 1538, boil: 2862, cond: .1, fer: 1, cur: 770, elec: 1, eheat: 4, d: "자석에 붙는 금속. 770°C(퀴리 온도) 넘게 달구면 자석에 안 붙어요. 전기를 흘리면 전자석이 돼요." }); ELEMS.push(91);
MECH_X[91] = { st: 0.3, y: 0.08 };
def(92, { name: '코발트', kind: K_SOLID, dens: 8.9, c: [120, 130, 170], v: 7, sym: 'Co', Z: 27, hp: 170, melt: 1495, boil: 2927, cond: .1, fer: 1, cur: 1115, act: 'CO60', elec: 1, eheat: 3, d: "자석에 붙는 금속. 중성자를 오래 쬐면 방사성 코발트-60이 돼요." }); ELEMS.push(92);
MECH_X[92] = { st: 0.3, y: 0.08 };
def(93, { name: '코발트-60', kind: K_SOLID, dens: 8.9, c: [110, 140, 200], v: 7, sym: 'Co', Z: 27, hp: 170, melt: 1495, boil: 2927, cond: .1, fer: 1, cur: 1115, gam: 4.0, selfHeat: 0.004, ht: 200, iso: 1, to: 'NI', elec: 1, eheat: 3, d: "강한 감마선을 내는 방사성 동위 원소. 의료용 방사선원이에요. 납으로 가려 보세요." }); ELEMS.push(93);
MECH_X[93] = { st: 0.3, y: 0.08 };
def(94, { name: '니켈', kind: K_SOLID, dens: 8.9, c: [180, 180, 170], v: 7, sym: 'Ni', Z: 28, hp: 150, melt: 1455, boil: 2913, cond: .1, fer: 0.7, cur: 358, elec: 1, eheat: 3, d: "자석에 붙는 은빛 금속. 358°C 넘으면 자성을 잃어요." }); ELEMS.push(94);
MECH_X[94] = { st: 0.3, y: 0.08 };
def(95, { name: '아연', kind: K_SOLID, dens: 7.14, c: [170, 180, 190], v: 7, sym: 'Zn', Z: 30, hp: 60, melt: 420, boil: 907, cond: .1, elec: 1, eheat: 2, d: "420°C에 녹고 907°C에 끓어 증기가 돼요." }); ELEMS.push(95);
MECH_X[95] = { st: 0.3, y: 0.08 };
def(96, { name: '갈륨', kind: K_SOLID, dens: 5.9, c: [190, 196, 206], v: 7, sym: 'Ga', Z: 31, hp: 10, melt: 30, boil: 2400, cond: .1, elec: 1, eheat: 3, brittle: 0.3, d: "30°C에 녹는 금속. 손 위나 따뜻한 곳에 두면 흘러내려요. 녹은 갈륨은 알루미늄을 파고들어 부스러뜨려요." }); ELEMS.push(96);
MECH_X[96] = { st: 0.05 };
def(97, { name: '저마늄', kind: K_SOLID, dens: 5.32, c: [150, 155, 150], v: 7, sym: 'Ge', Z: 32, hp: 70, melt: 938, boil: 2833, cond: .1, brittle: 0.3, d: "반도체로 쓰는 잘 깨지는 준금속." }); ELEMS.push(97);
MECH_X[97] = { st: 0.05 };
def(98, { name: '비소', kind: K_SOLID, dens: 5.73, c: [110, 110, 110], v: 7, sym: 'As', Z: 33, hp: 30, boil: 615, cond: .1, tox: 1, brittle: 0.3, d: "맹독성 준금속. 녹지 않고 615°C에서 바로 증기가 돼요." }); ELEMS.push(98);
MECH_X[98] = { st: 0.05 };
def(99, { name: '셀레늄', kind: K_POWDER, dens: 4.8, c: [140, 60, 60], v: 7, sym: 'Se', Z: 34, melt: 221, boil: 685, cond: .1, tox: 0.3, d: "붉은 가루. 221°C에 녹아요." }); ELEMS.push(99);
def(100, { name: '브로민', kind: K_LIQUID, dens: 3.1, c: [140, 40, 20], v: 7, sym: 'Br', Z: 35, mp: -7, boil: 59, cond: .1, cor: 1.2, tox: 0.5, d: "상온에서 액체인 비금속. 59°C면 끓어서 적갈색 증기가 되고, 닿는 것을 부식시켜요." }); ELEMS.push(100);
MECH_X[100] = { visc: 0.1 };
def(101, { name: '크립톤', kind: K_GAS, dens: 0.037, c: [235, 235, 255], v: 7, sym: 'Kr', Z: 36, mp: -157, boil: -153, grav: 0.1, drag: .3, cond: .03, glow: 1, d: "무거운 비활성 기체. 전기를 흘리면 흰빛으로 빛나요. 핵분열 때도 생겨요." }); ELEMS.push(101);
MECH_X[101] = { drag: .12 };
def(102, { name: '루비듐', kind: K_SOLID, dens: 1.53, c: [200, 190, 200], v: 7, sym: 'Rb', Z: 37, hp: 2, melt: 39, boil: 688, cond: .1, wr: 1.2, elec: 1, eheat: 1, d: "39°C에 녹는 무른 금속. 물에 닿으면 칼륨보다 격렬하게 터져요." }); ELEMS.push(102);
MECH_X[102] = { st: 0.3, y: 0.08 };
def(103, { name: '스트론튬', kind: K_SOLID, dens: 2.64, c: [210, 206, 180], v: 7, sym: 'Sr', Z: 38, hp: 30, melt: 777, boil: 1382, cond: .1, wr: 0.15, elec: 1, eheat: 2, d: "물과 천천히 반응하는 금속." }); ELEMS.push(103);
MECH_X[103] = { st: 0.3, y: 0.08 };
def(104, { name: '이트륨', kind: K_SOLID, dens: 4.47, c: [196, 196, 200], v: 7, sym: 'Y', Z: 39, hp: 80, melt: 1526, boil: 3345, cond: .1, elec: 1, eheat: 4, d: "은빛 금속. 초전도체와 레이저 재료에 들어가요." }); ELEMS.push(104);
MECH_X[104] = { st: 0.3, y: 0.08 };
def(105, { name: '지르코늄', kind: K_SOLID, dens: 6.52, c: [180, 184, 176], v: 7, sym: 'Zr', Z: 40, hp: 140, melt: 1855, boil: 4409, cond: .1, nab: 0.002, elec: 1, eheat: 4, d: "중성자를 거의 흡수하지 않아서 원자로 연료봉 껍데기로 써요." }); ELEMS.push(105);
MECH_X[105] = { st: 0.3, y: 0.08 };
def(106, { name: '나이오븀', kind: K_SOLID, dens: 8.57, c: [160, 170, 200], v: 7, sym: 'Nb', Z: 41, hp: 150, melt: 2477, boil: 4744, cond: .1, elec: 1, eheat: 3, d: "녹는점이 높은 회청색 금속." }); ELEMS.push(106);
MECH_X[106] = { st: 0.3, y: 0.08 };
def(107, { name: '몰리브데넘', kind: K_SOLID, dens: 10.28, c: [150, 156, 166], v: 7, sym: 'Mo', Z: 42, hp: 220, melt: 2623, boil: 4639, cond: .1, elec: 1, eheat: 2, d: "아주 높은 온도에서도 버티는 단단한 금속." }); ELEMS.push(107);
MECH_X[107] = { st: 0.3, y: 0.08 };
def(108, { name: '테크네튬', kind: K_SOLID, dens: 11.5, c: [170, 170, 176], v: 7, sym: 'Tc', Z: 43, hp: 150, melt: 2157, boil: 4265, cond: .1, gam: 0.05, ht: 900, to: 'RU', elec: 1, eheat: 3, d: "가장 가벼운 방사성 원소. 안정한 동위 원소가 하나도 없어요." }); ELEMS.push(108);
MECH_X[108] = { st: 0.3, y: 0.08 };
def(109, { name: '루테늄', kind: K_SOLID, dens: 12.45, c: [176, 176, 180], v: 7, sym: 'Ru', Z: 44, hp: 160, melt: 2334, boil: 4150, cond: .1, elec: 1, eheat: 3, brittle: 0.3, d: "단단하고 잘 깨지는 백금족 금속." }); ELEMS.push(109);
MECH_X[109] = { st: 0.05 };
def(110, { name: '로듐', kind: K_SOLID, dens: 12.41, c: [200, 200, 206], v: 7, sym: 'Rh', Z: 45, hp: 140, melt: 1964, boil: 3695, cond: .1, elec: 1, eheat: 2, d: "반짝이고 잘 부식되지 않는 귀금속." }); ELEMS.push(110);
MECH_X[110] = { st: 0.3, y: 0.08 };
def(111, { name: '팔라듐', kind: K_SOLID, dens: 12.0, c: [200, 198, 190], v: 7, sym: 'Pd', Z: 46, hp: 80, melt: 1555, boil: 2963, cond: .1, elec: 1, eheat: 3, d: "수소를 스펀지처럼 빨아들이는 귀금속." }); ELEMS.push(111);
MECH_X[111] = { st: 0.3, y: 0.08 };
def(112, { name: '은', kind: K_SOLID, dens: 10.49, c: [220, 222, 226], v: 7, sym: 'Ag', Z: 47, hp: 50, melt: 962, boil: 2162, cond: .1, nab: 0.15, elec: 1, eheat: 0.3, d: "전기와 열을 가장 잘 전하는 금속." }); ELEMS.push(112);
MECH_X[112] = { st: 0.3, y: 0.08 };
def(113, { name: '카드뮴', kind: K_SOLID, dens: 8.65, c: [170, 176, 190], v: 7, sym: 'Cd', Z: 48, hp: 25, melt: 321, boil: 767, cond: .1, tox: 0.5, nab: 2.5, elec: 1, eheat: 3, d: "중성자를 아주 강하게 흡수해서 제어봉에 써요. 몸에 해로워요." }); ELEMS.push(113);
MECH_X[113] = { st: 0.3, y: 0.08 };
def(114, { name: '인듐', kind: K_SOLID, dens: 7.31, c: [190, 190, 206], v: 7, sym: 'In', Z: 49, hp: 6, melt: 157, boil: 2072, cond: .1, nab: 0.4, elec: 1, eheat: 3, d: "손톱으로 긁히는 아주 무른 금속. 157°C에 녹아요." }); ELEMS.push(114);
MECH_X[114] = { st: 0.3, y: 0.08 };
def(115, { name: '주석', kind: K_SOLID, dens: 7.29, c: [196, 196, 190], v: 7, sym: 'Sn', Z: 50, hp: 20, melt: 232, boil: 2602, cond: .1, elec: 1, eheat: 3, d: "232°C에 녹는 무른 금속. 납땜에 써요." }); ELEMS.push(115);
MECH_X[115] = { st: 0.3, y: 0.08 };
def(116, { name: '안티모니', kind: K_SOLID, dens: 6.69, c: [160, 166, 176], v: 7, sym: 'Sb', Z: 51, hp: 40, melt: 631, boil: 1587, cond: .1, tox: 0.3, brittle: 0.3, d: "잘 부서지는 은회색 준금속." }); ELEMS.push(116);
MECH_X[116] = { st: 0.05 };
def(117, { name: '텔루륨', kind: K_SOLID, dens: 6.24, c: [170, 170, 160], v: 7, sym: 'Te', Z: 52, hp: 25, melt: 450, boil: 988, cond: .1, tox: 0.3, brittle: 0.3, d: "잘 부서지는 은빛 준금속." }); ELEMS.push(117);
MECH_X[117] = { st: 0.05 };
def(118, { name: '아이오딘', kind: K_POWDER, dens: 4.93, c: [70, 50, 90], v: 7, sym: 'I', Z: 53, melt: 114, boil: 184, cond: .1, tox: 0.2, d: "검보라색 결정. 달구면 보랏빛 증기가 돼요." }); ELEMS.push(118);
def(119, { name: '제논', kind: K_GAS, dens: 0.059, c: [110, 150, 255], v: 7, sym: 'Xe', Z: 54, mp: -112, boil: -108, grav: 0.15, drag: .3, cond: .03, glow: 1, d: "아주 무거운 비활성 기체. 전기를 흘리면 푸른빛으로 빛나요." }); ELEMS.push(119);
MECH_X[119] = { drag: .12 };
def(120, { name: '세슘', kind: K_SOLID, dens: 1.93, c: [220, 200, 140], v: 7, sym: 'Cs', Z: 55, hp: 2, melt: 28, boil: 671, cond: .1, wr: 1.4, elec: 1, eheat: 1, d: "28°C에 녹는 금빛 금속. 물에 닿으면 가장 격렬하게 터지는 원소예요." }); ELEMS.push(120);
MECH_X[120] = { st: 0.3, y: 0.08 };
def(121, { name: '바륨', kind: K_SOLID, dens: 3.62, c: [190, 190, 180], v: 7, sym: 'Ba', Z: 56, hp: 25, melt: 727, boil: 1845, cond: .1, wr: 0.2, elec: 1, eheat: 3, d: "무른 금속. 핵분열 때 생기는 조각이기도 해요." }); ELEMS.push(121);
MECH_X[121] = { st: 0.3, y: 0.08 };
def(122, { name: '란타넘', kind: K_SOLID, dens: 6.15, c: [190, 190, 186], v: 7, sym: 'La', Z: 57, hp: 60, melt: 920, boil: 3464, cond: .1, ign: 400, burnT: 1500, elec: 1, eheat: 4, d: "란타넘족의 첫 원소. 무른 은빛 금속." }); ELEMS.push(122);
MECH_X[122] = { st: 0.3, y: 0.08 };
BURN_X[122] = 1;
def(123, { name: '세륨', kind: K_SOLID, dens: 6.77, c: [200, 196, 170], v: 7, sym: 'Ce', Z: 58, hp: 50, melt: 795, boil: 3443, cond: .1, ign: 160, burnT: 2000, elec: 1, eheat: 4, d: "쉽게 불이 붙는 금속. 라이터 부싯돌의 재료예요." }); ELEMS.push(123);
MECH_X[123] = { st: 0.3, y: 0.08 };
BURN_X[123] = 1;
def(124, { name: '프라세오디뮴', kind: K_SOLID, dens: 6.77, c: [180, 190, 170], v: 7, sym: 'Pr', Z: 59, hp: 60, melt: 935, boil: 3520, cond: .1, elec: 1, eheat: 4, d: "란타넘족 금속. 녹색 유리 색소로 써요." }); ELEMS.push(124);
MECH_X[124] = { st: 0.3, y: 0.08 };
def(125, { name: '네오디뮴', kind: K_SOLID, dens: 7.01, c: [190, 190, 196], v: 7, sym: 'Nd', Z: 60, hp: 60, melt: 1024, boil: 3074, cond: .1, elec: 1, eheat: 4, d: "가장 강한 자석(네오디뮴 자석)의 재료예요. 순수한 금속 자체는 자석이 아니에요." }); ELEMS.push(125);
MECH_X[125] = { st: 0.3, y: 0.08 };
def(126, { name: '프로메튬', kind: K_SOLID, dens: 7.26, c: [190, 210, 190], v: 7, sym: 'Pm', Z: 61, hp: 60, melt: 1042, boil: 3000, cond: .1, gam: 0.08, selfHeat: 0.002, ht: 300, to: 'SM', elec: 1, eheat: 4, d: "란타넘족에서 유일한 방사성 원소. 어둠 속에서 은은히 빛나요." }); ELEMS.push(126);
MECH_X[126] = { st: 0.3, y: 0.08 };
def(127, { name: '사마륨', kind: K_SOLID, dens: 7.52, c: [196, 190, 176], v: 7, sym: 'Sm', Z: 62, hp: 60, melt: 1072, boil: 1900, cond: .1, nab: 1.2, elec: 1, eheat: 4, d: "중성자를 잘 흡수하는 금속. 사마륨-코발트 자석의 재료." }); ELEMS.push(127);
MECH_X[127] = { st: 0.3, y: 0.08 };
def(128, { name: '유로퓸', kind: K_SOLID, dens: 5.24, c: [200, 190, 170], v: 7, sym: 'Eu', Z: 63, hp: 30, melt: 826, boil: 1529, cond: .1, wr: 0.1, nab: 1.2, elec: 1, eheat: 4, d: "물과 반응하고 중성자를 잘 흡수하는 무른 금속." }); ELEMS.push(128);
MECH_X[128] = { st: 0.3, y: 0.08 };
def(129, { name: '가돌리늄', kind: K_SOLID, dens: 7.9, c: [186, 186, 190], v: 7, sym: 'Gd', Z: 64, hp: 60, melt: 1312, boil: 3273, cond: .1, fer: 0.8, cur: 20, nab: 4, elec: 1, eheat: 4, d: "중성자를 가장 강하게 흡수하는 원소. 20°C 아래로 식히면 자석에 붙어요." }); ELEMS.push(129);
MECH_X[129] = { st: 0.3, y: 0.08 };
def(130, { name: '터븀', kind: K_SOLID, dens: 8.23, c: [190, 196, 190], v: 7, sym: 'Tb', Z: 65, hp: 60, melt: 1356, boil: 3230, cond: .1, elec: 1, eheat: 4, d: "초록 형광체에 쓰는 란타넘족 금속." }); ELEMS.push(130);
MECH_X[130] = { st: 0.3, y: 0.08 };
def(131, { name: '디스프로슘', kind: K_SOLID, dens: 8.55, c: [196, 196, 200], v: 7, sym: 'Dy', Z: 66, hp: 60, melt: 1407, boil: 2567, cond: .1, fer: 0.6, cur: -185, nab: 0.6, elec: 1, eheat: 4, d: "-185°C 아래로 아주 차게 식히면 자석에 강하게 붙어요." }); ELEMS.push(131);
MECH_X[131] = { st: 0.3, y: 0.08 };
def(132, { name: '홀뮴', kind: K_SOLID, dens: 8.8, c: [196, 196, 196], v: 7, sym: 'Ho', Z: 67, hp: 60, melt: 1461, boil: 2720, cond: .1, elec: 1, eheat: 4, d: "자기 성질이 가장 강한 원소 중 하나(아주 낮은 온도에서)." }); ELEMS.push(132);
MECH_X[132] = { st: 0.3, y: 0.08 };
def(133, { name: '어븀', kind: K_SOLID, dens: 9.07, c: [200, 190, 196], v: 7, sym: 'Er', Z: 68, hp: 60, melt: 1529, boil: 2868, cond: .1, nab: 0.3, elec: 1, eheat: 4, d: "분홍빛 광섬유 증폭기에 쓰는 금속." }); ELEMS.push(133);
MECH_X[133] = { st: 0.3, y: 0.08 };
def(134, { name: '툴륨', kind: K_SOLID, dens: 9.32, c: [190, 196, 190], v: 7, sym: 'Tm', Z: 69, hp: 60, melt: 1545, boil: 1950, cond: .1, elec: 1, eheat: 4, d: "란타넘족에서 가장 드문 원소." }); ELEMS.push(134);
MECH_X[134] = { st: 0.3, y: 0.08 };
def(135, { name: '이터븀', kind: K_SOLID, dens: 6.9, c: [200, 200, 190], v: 7, sym: 'Yb', Z: 70, hp: 40, melt: 824, boil: 1196, cond: .1, elec: 1, eheat: 4, d: "무른 란타넘족 금속." }); ELEMS.push(135);
MECH_X[135] = { st: 0.3, y: 0.08 };
def(136, { name: '루테튬', kind: K_SOLID, dens: 9.84, c: [190, 190, 196], v: 7, sym: 'Lu', Z: 71, hp: 80, melt: 1652, boil: 3402, cond: .1, elec: 1, eheat: 4, d: "란타넘족의 마지막 원소. 가장 단단하고 무거워요." }); ELEMS.push(136);
MECH_X[136] = { st: 0.3, y: 0.08 };
def(137, { name: '하프늄', kind: K_SOLID, dens: 13.31, c: [176, 180, 186], v: 7, sym: 'Hf', Z: 72, hp: 170, melt: 2233, boil: 4603, cond: .1, nab: 0.8, elec: 1, eheat: 3, d: "녹는점이 높고 중성자를 잘 흡수해서 제어봉으로 써요." }); ELEMS.push(137);
MECH_X[137] = { st: 0.3, y: 0.08 };
def(138, { name: '탄탈럼', kind: K_SOLID, dens: 16.69, c: [150, 160, 180], v: 7, sym: 'Ta', Z: 73, hp: 220, melt: 3017, boil: 5458, cond: .1, elec: 1, eheat: 2, d: "3017°C까지 버티는 무겁고 질긴 금속." }); ELEMS.push(138);
MECH_X[138] = { st: 0.3, y: 0.08 };
def(139, { name: '레늄', kind: K_SOLID, dens: 21.02, c: [170, 176, 186], v: 7, sym: 'Re', Z: 75, hp: 250, melt: 3186, boil: 5596, cond: .1, elec: 1, eheat: 3, d: "녹는점이 세 번째로 높은 금속." }); ELEMS.push(139);
MECH_X[139] = { st: 0.3, y: 0.08 };
def(140, { name: '오스뮴', kind: K_SOLID, dens: 22.59, c: [140, 170, 200], v: 7, sym: 'Os', Z: 76, hp: 260, melt: 3033, boil: 5012, cond: .1, tox: 0.3, elec: 1, eheat: 3, brittle: 0.3, d: "가장 무거운(밀도가 가장 높은) 원소. 단단하지만 잘 깨져요." }); ELEMS.push(140);
MECH_X[140] = { st: 0.05 };
def(141, { name: '이리듐', kind: K_SOLID, dens: 22.56, c: [210, 210, 214], v: 7, sym: 'Ir', Z: 77, hp: 250, melt: 2446, boil: 4428, cond: .1, elec: 1, eheat: 2, d: "거의 가장 무겁고 녹슬지 않는 금속." }); ELEMS.push(141);
MECH_X[141] = { st: 0.3, y: 0.08 };
def(142, { name: '백금', kind: K_SOLID, dens: 21.45, c: [220, 220, 214], v: 7, sym: 'Pt', Z: 78, hp: 90, melt: 1768, boil: 3825, cond: .1, elec: 1, eheat: 3, d: "무겁고 녹슬지 않는 귀금속." }); ELEMS.push(142);
MECH_X[142] = { st: 0.3, y: 0.08 };
def(143, { name: '금', kind: K_SOLID, dens: 19.3, c: [240, 196, 60], v: 7, sym: 'Au', Z: 79, hp: 30, melt: 1064, boil: 2856, cond: .1, elec: 1, eheat: 0.6, d: "아주 무르고 잘 늘어나는 귀금속. 녹슬지 않아요." }); ELEMS.push(143);
MECH_X[143] = { st: 0.3, y: 0.02 };
def(144, { name: '수은', kind: K_LIQUID, dens: 13.53, c: [196, 200, 210], v: 7, sym: 'Hg', Z: 80, mp: -39, boil: 357, cond: .1, tox: 0.6, elec: 1, eheat: 4, d: "상온에서 액체인 금속. 아주 무거워서 쇳덩이도 위에 떠요. 357°C면 독한 증기가 돼요." }); ELEMS.push(144);
MECH_X[144] = { visc: 0.02 };
def(145, { name: '탈륨', kind: K_SOLID, dens: 11.85, c: [170, 176, 180], v: 7, sym: 'Tl', Z: 81, hp: 10, melt: 304, boil: 1473, cond: .1, tox: 1, elec: 1, eheat: 3, d: "무르고 맹독성인 금속." }); ELEMS.push(145);
MECH_X[145] = { st: 0.3, y: 0.08 };
def(146, { name: '비스무트', kind: K_SOLID, dens: 9.78, c: [210, 190, 200], v: 7, sym: 'Bi', Z: 83, hp: 30, melt: 271, boil: 1564, cond: .1, elec: 1, eheat: 6, brittle: 0.3, d: "무지갯빛 결정을 만드는 잘 부서지는 금속. 271°C에 녹아요." }); ELEMS.push(146);
MECH_X[146] = { st: 0.05 };
def(147, { name: '폴로늄', kind: K_SOLID, dens: 9.2, c: [190, 190, 170], v: 7, sym: 'Po', Z: 84, hp: 30, melt: 254, boil: 962, cond: .1, tox: 2, gam: 0.05, selfHeat: 0.05, ht: 40, to: 'PB', d: "알파선을 내며 스스로 수백 °C로 달아오르는 방사성 금속. 맹독성." }); ELEMS.push(147);
MECH_X[147] = { st: 0.3, y: 0.08 };
def(148, { name: '아스타틴', kind: K_SOLID, dens: 7, c: [60, 60, 70], v: 7, sym: 'At', Z: 85, hp: 20, melt: 302, boil: 337, cond: .1, gam: 0.2, selfHeat: 0.03, ht: 5, to: 'BI', brittle: 0.3, d: "지구에서 가장 드문 원소. 몇 초 만에 붕괴해 비스무트가 돼요." }); ELEMS.push(148);
MECH_X[148] = { st: 0.05 };
def(149, { name: '라돈', kind: K_GAS, dens: 0.1, c: [190, 90, 90], v: 7, sym: 'Rn', Z: 86, mp: -71, boil: -62, grav: 0.2, drag: .3, cond: .03, tox: 0.3, gam: 0.3, ht: 30, glow: 1, to: 'PO', d: "무겁고 방사성인 기체. 바닥에 고이고, 붕괴하면 폴로늄 알갱이로 변해요." }); ELEMS.push(149);
MECH_X[149] = { drag: .12 };
def(150, { name: '프랑슘', kind: K_SOLID, dens: 2.48, c: [210, 200, 150], v: 7, sym: 'Fr', Z: 87, hp: 2, melt: 27, boil: 677, cond: .1, wr: 1.4, gam: 0.4, selfHeat: 0.02, ht: 4, to: 'RA', elec: 1, eheat: 1, d: "몇 초 만에 붕괴하는 알칼리 금속. 물에도 격렬하게 반응해요." }); ELEMS.push(150);
MECH_X[150] = { st: 0.3, y: 0.08 };
def(151, { name: '라듐', kind: K_SOLID, dens: 5.5, c: [200, 220, 200], v: 7, sym: 'Ra', Z: 88, hp: 25, melt: 700, boil: 1737, cond: .1, wr: 0.2, tox: 0.5, gam: 0.5, selfHeat: 0.01, ht: 300, to: 'RN', elec: 1, eheat: 3, d: "어둠 속에서 푸르게 빛나는 방사성 금속. 붕괴하면 라돈 기체가 피어올라요." }); ELEMS.push(151);
MECH_X[151] = { st: 0.3, y: 0.08 };
def(152, { name: '악티늄', kind: K_SOLID, dens: 10.07, c: [190, 200, 220], v: 7, sym: 'Ac', Z: 89, hp: 60, melt: 1050, boil: 3200, cond: .1, gam: 0.3, selfHeat: 0.01, ht: 120, to: 'TH', elec: 1, eheat: 4, d: "푸르게 빛나는 방사성 금속." }); ELEMS.push(152);
MECH_X[152] = { st: 0.3, y: 0.08 };
def(153, { name: '토륨', kind: K_SOLID, dens: 11.72, c: [170, 170, 166], v: 7, sym: 'Th', Z: 90, hp: 90, melt: 1750, boil: 4788, cond: .1, gam: 0.05, fis: 0.05, ht: 3000, to: 'RA', elec: 1, eheat: 3, d: "약한 방사성 금속. 붕괴하면 라듐이 생겨요." }); ELEMS.push(153);
MECH_X[153] = { st: 0.3, y: 0.08 };
def(154, { name: '프로트악티늄', kind: K_SOLID, dens: 15.37, c: [180, 186, 190], v: 7, sym: 'Pa', Z: 91, hp: 100, melt: 1568, boil: 4027, cond: .1, gam: 0.15, ht: 600, to: 'AC', elec: 1, eheat: 4, d: "드물고 독한 방사성 금속." }); ELEMS.push(154);
MECH_X[154] = { st: 0.3, y: 0.08 };
def(155, { name: '우라늄', kind: K_SOLID, dens: 19.1, c: [130, 140, 120], v: 7, sym: 'U', Z: 92, hp: 150, melt: 1132, boil: 4131, cond: .1, tox: 0.3, nab: 0.05, gam: 0.04, neu: 0.01, fis: 0.12, ht: 4000, to: 'TH', act: 'PU', elec: 1, eheat: 4, d: "천연 우라늄. 아주 무거운 약한 방사성 금속. 대부분 핵분열이 잘 안 되는 우라늄-238이라 혼자서는 연쇄 반응이 안 나요. 중성자를 오래 맞으면 플루토늄이 생겨요." }); ELEMS.push(155);
MECH_X[155] = { st: 0.3, y: 0.08 };
def(156, { name: '농축 우라늄', kind: K_SOLID, dens: 19.1, c: [110, 170, 90], v: 7, sym: 'U', Z: 92, hp: 150, melt: 1132, boil: 4131, cond: .1, tox: 0.3, gam: 0.06, neu: 0.005, fis: 1, ht: 3000, iso: 1, to: 'TH', elec: 1, eheat: 4, d: "핵분열하는 우라늄-235를 많이 모은 것. 한곳에 많이 모이거나 물·흑연(감속재)과 섞이면 연쇄 반응이 일어나 엄청난 열과 폭발을 내요. 붕소·카드뮴·가돌리늄으로 중성자를 막으면 멈춰요." }); ELEMS.push(156);
MECH_X[156] = { st: 0.3, y: 0.08 };
def(157, { name: '넵투늄', kind: K_SOLID, dens: 20.45, c: [150, 160, 170], v: 7, sym: 'Np', Z: 93, hp: 100, melt: 644, boil: 3902, cond: .1, gam: 0.1, fis: 0.4, ht: 800, to: 'PA', elec: 1, eheat: 4, d: "우라늄 다음 원소. 방사성이고 핵분열도 조금 해요." }); ELEMS.push(157);
MECH_X[157] = { st: 0.3, y: 0.08 };
def(158, { name: '플루토늄', kind: K_SOLID, dens: 19.8, c: [160, 150, 140], v: 7, sym: 'Pu', Z: 94, hp: 100, melt: 640, boil: 3228, cond: .1, tox: 1, gam: 0.1, neu: 0.05, fis: 1.3, selfHeat: 0.003, ht: 1500, to: 'U', elec: 1, eheat: 6, d: "우라늄보다 적은 양으로도 연쇄 반응을 일으키는 핵분열 물질. 스스로 따뜻해요. 맹독성." }); ELEMS.push(158);
MECH_X[158] = { st: 0.3, y: 0.08 };
def(159, { name: '아메리슘', kind: K_SOLID, dens: 13.67, c: [200, 200, 200], v: 7, sym: 'Am', Z: 95, hp: 60, melt: 1176, boil: 2607, cond: .1, gam: 0.3, selfHeat: 0.003, ht: 400, to: 'NP', elec: 1, eheat: 4, d: "연기 감지기에 들어가는 방사성 금속." }); ELEMS.push(159);
MECH_X[159] = { st: 0.3, y: 0.08 };
def(160, { name: '퀴륨', kind: K_SOLID, dens: 13.51, c: [200, 200, 206], v: 7, sym: 'Cm', Z: 96, hp: 60, melt: 1340, boil: 3110, cond: .1, gam: 0.3, neu: 0.3, selfHeat: 0.03, ht: 100, to: 'PU', elec: 1, eheat: 4, d: "스스로 뜨겁게 달아오르는 방사성 금속. 탐사선 전원으로 써요." }); ELEMS.push(160);
MECH_X[160] = { st: 0.3, y: 0.08 };
def(161, { name: '버클륨', kind: K_SOLID, dens: 14.78, c: [200, 200, 196], v: 7, sym: 'Bk', Z: 97, hp: 60, melt: 986, boil: 2627, cond: .1, gam: 0.3, selfHeat: 0.01, ht: 60, to: 'CF', elec: 1, eheat: 4, d: "짧게 붕괴하는 방사성 금속. 붕괴하면 캘리포늄이 돼요." }); ELEMS.push(161);
MECH_X[161] = { st: 0.3, y: 0.08 };
def(162, { name: '캘리포늄', kind: K_SOLID, dens: 15.1, c: [200, 206, 200], v: 7, sym: 'Cf', Z: 98, hp: 60, melt: 900, boil: 1470, cond: .1, gam: 0.3, neu: 1.5, fis: 0.3, selfHeat: 0.02, ht: 120, to: 'CM', elec: 1, eheat: 4, d: "중성자를 아주 많이 뿜는 방사성 금속. 원자로를 켜는 중성자원으로 써요." }); ELEMS.push(162);
MECH_X[162] = { st: 0.3, y: 0.08 };
def(163, { name: '아인슈타이늄', kind: K_SOLID, dens: 8.84, c: [170, 220, 240], v: 7, sym: 'Es', Z: 99, hp: 50, melt: 860, boil: 996, cond: .1, gam: 0.6, selfHeat: 0.08, ht: 30, to: 'BK', elec: 1, eheat: 4, d: "스스로 빛날 만큼 뜨겁고 강한 방사성 금속." }); ELEMS.push(163);
MECH_X[163] = { st: 0.3, y: 0.08 };
def(164, { name: '페르뮴', kind: K_SOLID, dens: 9.7, c: [200, 220, 230], v: 7, sym: 'Fm', Z: 100, hp: 50, melt: 1527, cond: .1, gam: 0.8, neu: 0.5, selfHeat: 0.05, ht: 10, to: 'CF', elec: 1, eheat: 4, d: "아주 빨리 붕괴하는 방사성 금속. 실제로는 덩어리로 만든 적이 없어요." }); ELEMS.push(164);
MECH_X[164] = { st: 0.3, y: 0.08 };
MATS[ALUM].sym = 'Al'; MATS[ALUM].Z = 13; ELEMS.push(ALUM);
MATS[TITAN].sym = 'Ti'; MATS[TITAN].Z = 22; ELEMS.push(TITAN);
MATS[COPPER].sym = 'Cu'; MATS[COPPER].Z = 29; ELEMS.push(COPPER);
MATS[TUNG].sym = 'W'; MATS[TUNG].Z = 74; ELEMS.push(TUNG);
MATS[LEAD].sym = 'Pb'; MATS[LEAD].Z = 82; ELEMS.push(LEAD);
MATS[WATER].mod = .6; MATS[WATER].nab = .05; MATS[ICE].mod = .6; MATS[ICE].nab = .05; MATS[SNOW].mod = .3; MATS[BRINE].mod = .5; MATS[BRINE].nab = .08; MATS[PLASTIC].mod = .4;
MATS[STEEL].fer = .9; MATS[STEEL].cur = 770; MATS[METAL].fer = 1; MATS[METAL].cur = 770; MATS[ACID].cor = 1; MATS[COAL].burnT = 1100;
MATS[COPPER].boil = 2562; MATS[ALUM].boil = 2470; MATS[LEAD].boil = 1749; MATS[TUNG].boil = 5555; MATS[TITAN].boil = 3287; MATS[STEEL].boil = 2862;
MATS[LEAD].d += ' 감마선을 가장 잘 막는 재질이에요.'; MATS[STEEL].d += ' 자석에 붙어요.'; MATS[METAL].d += ' 자석에 붙어요.';
MATS[WATER].d += ' 중성자를 늦춰서(감속재) 핵분열을 돕고, 방사선도 조금 막아요.';
for (const t of ELEMS) {
  const m = MATS[t]; if (m.glow) { m.elec = 1; m.eheat = 0; }
  const ex = [];
  const mp = m.melt || m.mp; if (mp) ex.push(`녹는점 ${mp}°C`); if (m.boil) ex.push(`${m.melt === undefined && m.kind === K_SOLID ? '승화점' : '끓는점'} ${m.boil}°C`);
  ex.push(`밀도 ${m.kind === K_GAS ? '기체' : m.dens}`);
  if (m.ht) ex.push(`방사성, 게임 속 반감기 ${m.ht}초`);
  if (m.fis >= .9) ex.push('핵분열 물질'); if (m.nab >= .4) ex.push('중성자 흡수'); if (m.fer && m.fer < 2) ex.push('자석에 붙음');
  if (m.wr >= .3) ex.push('물과 폭발 반응'); if (m.tox >= .5) ex.push('독성'); if (m.cor) ex.push('부식성');
  m.d = `${m.sym} · ${m.Z}번 원소${m.iso ? '(동위 원소)' : ''}. ` + m.d + ' ' + ex.join(', ') + '.';
}
// ── 165: 설치형 전용 '얼어붙은 물질' 자리. 새 재질은 166부터 붙여 저장 파일의 재질 번호가 바뀌지 않게 한다
const ICED = 165;
def(ICED, { name: '얼어붙은 물질', kind: K_SOLID, dens: 3, hp: 20, c: [200, 220, 235], v: 6, cond: .1, brittle: .4, hide: 1, d: '액체나 액화 기체가 녹는점 아래로 식어 굳은 것. 녹는점을 넘으면 다시 녹아요.' });
// ── 인체 조직 2 (2026-12-05). 밀도·비열은 IT'IS 조직 물성 데이터베이스 v4.1, 강도·늘어나는 한계는 조직 역학 문헌 값
const SCLERA = 166, CORNEA = 167, LENS = 168, VITREOUS = 169, ENAMEL = 170, DENTIN = 171, VESSEL = 172, NERVE = 173,
      CORD = 174, CSF = 175, MARROW = 176, TONGUE = 177, MUCOSA = 178, LUNG = 179, HAIR = 180;
const BIO2 = [SCLERA, CORNEA, LENS, VITREOUS, ENAMEL, DENTIN, VESSEL, NERVE, CORD, CSF, MARROW, TONGUE, MUCOSA, LUNG, HAIR];
def(SCLERA,  { name: '공막', kind: K_SOLID, dens: 1.03, hp: 16, c: [238, 236, 226], v: 5, cond: .05, t0: 37, d: '눈알을 감싼 하얀 막. 콜라겐 섬유라 질기지만(인장 강도 약 10 MPa) 25% 넘게 늘어나면 찢어져요. 밀도 1.03. 내구 16.' });
def(CORNEA,  { name: '각막', kind: K_SOLID, dens: 1.05, hp: 8, c: [196, 222, 236], v: 5, cond: .05, t0: 34, d: '눈 앞쪽의 투명한 창. 공막보다 얇고 약해요(인장 강도 약 4 MPa). 공기에 닿아 34°C. 내구 8.' });
def(LENS,    { name: '수정체', kind: K_SOLID, dens: 1.08, hp: 4, c: [232, 226, 186], v: 5, cond: .04, t0: 37, d: '눈 속 볼록 렌즈. 단백질이 빽빽해서 물보다 무겁지만(밀도 1.08) 말랑해요. 내구 4.' });
def(VITREOUS,{ name: '유리체', kind: K_LIQUID, dens: 1.005, c: [206, 224, 216], v: 4, disp: 1, cond: .15, t0: 37, mp: -0.5, boil: 100, d: '눈알 속을 채운 투명한 젤. 99%가 물이라 공막이 찢어지면 끈적하게 흘러나와요.' });
def(ENAMEL,  { name: '법랑질', kind: K_SOLID, dens: 2.96, hp: 110, c: [246, 243, 230], v: 4, debris: BONEFRAG, brittle: .8, cond: .08, t0: 37, pb: 40, d: '치아 겉면. 몸에서 가장 단단한 조직이에요(경도 약 3.5 GPa, 밀도 2.96). 대신 휘지 않고 금이 번지며 깨져요. 내구 110.' });
def(DENTIN,  { name: '상아질', kind: K_SOLID, dens: 2.1, hp: 85, c: [238, 224, 186], v: 5, debris: BONEFRAG, brittle: .5, cond: .06, t0: 37, pb: 30, d: '법랑질 안쪽의 치아 몸통. 법랑질보다 무르고 덜 깨져요. 밀도 2.1. 내구 85.' });
def(VESSEL,  { name: '혈관', kind: K_SOLID, dens: 1.1, hp: 12, c: [178, 58, 70], v: 6, debris: BLOOD, cond: .05, t0: 37, d: '피가 흐르는 관의 벽. 아주 잘 늘어나요(70% 넘게). 관 모양으로 그리고 안에 피를 채워 보세요. 찢어지면 피가 나요. 내구 12.' });
def(NERVE,   { name: '신경', kind: K_SOLID, dens: 1.07, hp: 14, c: [244, 232, 176], v: 5, cond: .05, t0: 37, d: '몸 곳곳으로 뻗은 하얀 끈. 겉막 덕분에 생각보다 질겨요(인장 강도 약 8 MPa). 내구 14.' });
def(CORD,    { name: '척수', kind: K_SOLID, dens: 1.07, hp: 3, c: [236, 222, 198], v: 6, debris: BLOOD, cond: .05, t0: 37, d: '척추뼈 안을 지나는 신경 다발. 뇌만큼 무르고 약해요. 내구 3.' });
def(CSF,     { name: '뇌척수액', kind: K_LIQUID, dens: 1.007, c: [182, 210, 226], v: 4, disp: 5, cond: .15, t0: 37, mp: -0.5, boil: 100, d: '뇌와 척수를 감싸 충격을 받아 주는 맑은 물. 머리뼈와 뇌 사이에 얇게 채워 보세요.' });
def(MARROW,  { name: '골수', kind: K_SOLID, dens: 1.03, hp: 2, c: [184, 62, 56], v: 10, debris: BLOOD, cond: .03, t0: 37, d: '뼈 속을 채운 무른 조직. 피를 만드는 붉은 골수예요. 내구 2.' });
def(TONGUE,  { name: '혀', kind: K_SOLID, dens: 1.09, hp: 16, c: [204, 104, 116], v: 8, debris: BLOOD, flam: .004, ign: 340, cond: .05, t0: 37, d: '근육 덩어리. 근육처럼 질기고 찢어지면 피가 나요. 내구 16.' });
def(MUCOSA,  { name: '점막', kind: K_SOLID, dens: 1.1, hp: 5, c: [214, 130, 140], v: 6, debris: BLOOD, cond: .05, t0: 37, d: '입·코·목구멍 안쪽을 덮은 얇고 미끄러운 막. 약해서 쉽게 찢어지고 피가 비쳐요. 내구 5.' });
def(LUNG,    { name: '폐', kind: K_SOLID, dens: .39, hp: 2, c: [226, 150, 160], v: 10, debris: BLOOD, cond: .03, t0: 37, d: '공기 주머니(허파꽈리) 수억 개로 된 스펀지. 숨을 들이쉰 폐는 밀도 0.39로 물에 떠요. 아주 무르고 압력파에 쉽게 다쳐요. 내구 2.' });
def(HAIR,    { name: '머리카락', kind: K_SOLID, dens: .25, hp: 4, c: [44, 32, 26], v: 10, flam: .05, ign: 300, cond: .02, t0: 33, d: '케라틴 섬유 다발. 한 올은 인장 강도 약 200 MPa로 질기고 40% 가까이 늘어나지만, 머리숱은 가닥 사이가 대부분 공기라 덩어리 밀도는 약 0.25예요. 탄은 쉽게 지나가고, 불이 붙으면 금방 타요. 내구 4.' });
MECH_X[SCLERA] = { st: .3, y: .12, soft: .55, re: .15, fr: .7 }; MECH_X[CORNEA] = { st: .22, y: .1, soft: .5, re: .15, fr: .6 };
MECH_X[LENS] = { st: .25, y: .1, soft: .3, re: .05 }; MECH_X[VITREOUS] = { visc: .45 }; MECH_X[CSF] = { visc: .08 };
MECH_X[ENAMEL] = { st: .02, re: .3 }; MECH_X[DENTIN] = { st: .03, re: .3 };
MECH_X[VESSEL] = { st: .7, y: .2, soft: .55, re: .2, fr: .7 }; MECH_X[NERVE] = { st: .35, y: .15, soft: .55, re: .1, fr: .7 };
MECH_X[CORD] = { st: .2, y: .1, soft: .25, re: .02 }; MECH_X[MARROW] = { st: .15, y: .08, soft: .25, re: .02 };
MECH_X[TONGUE] = { st: .45, y: .15, soft: .45, re: .05, fr: .8 }; MECH_X[MUCOSA] = { st: .35, y: .12, soft: .4, re: .05, fr: .3 };
MECH_X[LUNG] = { st: .35, y: .1, soft: .2, re: .05 }; MECH_X[HAIR] = { st: .4, y: .2, soft: .5, re: .1, fr: .5 };
BURN_X[TONGUE] = 2; BURN_X[HAIR] = 1;
// 인체 조직 연소 (2026-12-12 사용자: 신체에 불이 아예 안 붙음): 단백질·지방 조직은 물기가 마르면(phys.wgsl BIO_BURN) 탄다. [재질, 발화점 °C, 1 cm³가 타는 시간 s]
// 지방은 녹은 기름처럼 오래 타며 둘레를 태우고(심지 효과), 머리카락은 순식간에 타 버린다. 뼈·치아는 무기질이라 타지 않고 그을리기만 한다
for (const [t, ig, bt] of [[SKIN, 320, 3], [FAT, 300, 8], [MUSCLE, 340, 4], [TONGUE, 340, 4], [HAIR, 300, .6], [ORGAN, 350, 4], [BRAIN, 350, 4], [CART, 360, 4], [TENDON, 360, 4],
  [MUCOSA, 340, 3], [LUNG, 330, 2], [VESSEL, 350, 3], [NERVE, 350, 3], [CORD, 350, 4], [MARROW, 320, 5], [SCLERA, 360, 3], [CORNEA, 360, 2], [LENS, 360, 3]]) { MATS[t].ign = ig; BURN_X[t] = bt; }
// ── 181: 화약 연소 가스 (2026-12-05, 설치형 전용). 불붙은 흑색 화약 입자가 이것이 되어 타면서 가스를 낸다.
// 질량은 화약 그대로(타고 남은 고체 찌꺼기 포함), 압력은 갇힌 부피에서 이상 기체식으로 셈한다 (src/propgas.rs). 공기 끌림 없음
const PGAS = 181;
def(PGAS, { name: '화약 가스', kind: K_GAS, dens: 1.2, c: [236, 176, 96], v: 10, drag: 0, grav: 1, cond: .05, t0: 2100, hide: 1, d: '타고 있는 흑색 화약과 그 연소 가스. 갇혀 있으면 압력이 수천 기압까지 올라 포탄을 밀어내고, 열린 곳으로는 빠르게 새어 나가 연기가 돼요.' });
MECH_X[PGAS] = { drag: 0 };
// ── 182: 뇌관 (2026-12-05). 뇌홍(뇌산수은) 같은 기폭약 알갱이: 세게 맞거나(공이로 때리기) 달궈지거나 전기가 닿으면 작게 터져 옆 화약에 불을 붙인다
const PRIMER = 182;
def(PRIMER, { name: '뇌관', kind: K_SOLID, dens: 4.4, hp: 2, c: [214, 186, 120], v: 8, blast: { r: 2, P: 10 }, flam: .5, ign: 170, cond: .05, d: '세게 맞거나(약 8 m/s 넘게), 170°C 넘게 달궈지거나, 전기가 닿으면 작게 터져요. 화약 옆에 한두 칸 두고 공이(쇠막대)로 치거나 전선을 대면 대포를 쏠 수 있어요.' });
MECH_X[PRIMER] = { st: .1 };
// ── 183: 무연화약 (2026-12-06, 설치형 전용). 니트로셀룰로스(+약간의 니트로글리세린) 알갱이. 흑색 화약보다 에너지가 조금 크고(약 4 MJ/kg)
// 거의 전부 가스가 되어(약 930 L/kg, 흑색 화약은 280) 같은 무게로 훨씬 세게 민다. 불이 붙으면 화약 가스(PGAS)가 되고, 압력이 높을수록 빨리 탄다 (src/explosives.rs SPOW)
// 밀도는 흑색 화약과 같게 둔다: 가스 입자 질량이 화약 입자 그대로라야 운동량이 맞는다 (실제 무연화약 쌓인 밀도 0.9~1.0, 알갱이 1.6)
const SPOW = 183;
def(SPOW, { name: '무연화약', kind: K_POWDER, dens: 1.2, c: [96, 104, 84], v: 10, drag: .03, slip: .75, flam: .9, ign: 170, cond: .05, blast: { r: 4, P: 30 }, d: '현대 대포·총에 쓰는 화약. 흑색 화약보다 같은 무게로 3배 넘는 가스를 내고 연기가 거의 없어요. 열린 곳에서는 천천히 타고, 갇혀서 압력이 오를수록 빨리 타요.' });
MECH_X[SPOW] = { fr: .7 };
// ── 184~189: 실제 군용 폭약 (2026-12-12, 설치형 전용). 공개된 편람 값(밀도, 폭속, 폭발열, 가스량, 폭발 온도: LLNL Explosives Handbook, Meyer "Explosives")을
// src/explosives.rs 표에 넣어 같은 폭굉 생성 가스 계산(HE_GAS)으로 터진다. 고성능 폭약(HEX)은 RDX 값이다
const C4 = 184, COMPB = 185, HMX = 186, PETN = 187, SEMTEX = 188, DETCORD = 189;
def(C4,      { name: 'C-4', kind: K_SOLID, dens: 1.6, hp: 20, c: [226, 220, 204], v: 4, blast: { r: 8, P: 100 }, ign: 230, cond: .03, d: 'RDX 91%에 가소제를 섞은 반죽 같은 플라스틱 폭약. 말랑해서 판에 붙이기 좋고, 불이나 총알 정도로는 안 터지고 폭발·전기·230°C 열로 터져요. 폭속 8,040 m/s.' });
def(COMPB,   { name: '콤포지션 B', kind: K_SOLID, dens: 1.72, hp: 25, c: [196, 170, 112], v: 6, blast: { r: 8, P: 95 }, ign: 220, cond: .04, d: 'RDX 60%와 TNT 40%를 녹여 부어 굳힌 폭약. 포탄·폭탄 속에 많이 들어가요. 폭속 7,980 m/s, TNT보다 약 1.35배 세요.' });
def(HMX,     { name: 'HMX', kind: K_SOLID, dens: 1.9, hp: 30, c: [244, 244, 236], v: 5, blast: { r: 9, P: 125 }, ign: 280, cond: .03, d: '흔히 쓰는 군용 폭약 중 가장 센 것. 무겁고 단단하며 폭속 9,100 m/s로 파쇄력이 아주 커요. 열에도 가장 잘 버텨요(280°C).' });
def(PETN,    { name: 'PETN', kind: K_SOLID, dens: 1.76, hp: 12, c: [250, 250, 250], v: 4, blast: { r: 9, P: 110 }, ign: 200, cond: .03, d: '도폭선과 기폭관 속에 쓰는 예민한 폭약. 폭발 온도가 가장 높고(4,200°C) 폭속 8,400 m/s. 다른 군용 폭약보다 충격과 열(200°C)에 잘 터져요.' });
def(SEMTEX,  { name: '셈텍스', kind: K_SOLID, dens: 1.55, hp: 20, c: [214, 104, 70], v: 5, blast: { r: 8, P: 85 }, ign: 210, cond: .03, d: 'PETN과 RDX를 고무에 섞은 주황색 플라스틱 폭약. C-4처럼 말랑하고 둔감하며 폭속 약 7,400 m/s로 조금 약해요.' });
def(DETCORD, { name: '도폭선', kind: K_SOLID, dens: 1.2, hp: 15, c: [226, 196, 40], v: 3, blast: { r: 4, P: 60 }, ign: 200, cond: .03, d: 'PETN 심지를 플라스틱으로 싼 줄. 한쪽 끝을 터뜨리면 약 7,000 m/s로 줄을 따라 번져 다른 폭약을 한꺼번에 터뜨려요. 한 칸 굵기라 실제보다 굵은 줄(심지 약 40 g/m)이에요.' });
MECH_X[C4] = { st: .35, y: .06, soft: .6 }; MECH_X[SEMTEX] = { st: .35, y: .06, soft: .6 };
MECH_X[COMPB] = { st: .1 }; MECH_X[HMX] = { st: .1 }; MECH_X[PETN] = { st: .1 }; MECH_X[DETCORD] = { st: .4, y: .1, soft: .5 };
// ── 190: 아다만티움 (설치형 전용, 지어낸 금속). 강도는 src/armor.rs STRENGTH. hp를 1e5 넘게 두면 셰이더가 '벽'처럼 무적으로 본다
const ADAMANT = 190;
def(ADAMANT, { name: '아다만티움', kind: K_SOLID, dens: 12, hp: 50000, c: [126, 148, 176], v: 5, ric: .95, spark: 1, cond: .1, melt: 6000, elec: 1, eheat: 3, d: '지구에는 없는, 말도 안 되게 튼튼한 금속. 강철보다 60배 넘게 질겨서 보통 탄과 폭약으로는 뚫리지 않아요. 텅스텐 탄도 초속 5,600 m쯤은 돼야 파고들기 시작해요. 밀도 12, 녹는점 6000°C.' });
MATS[ADAMANT].boil = 8500;
MECH_X[ADAMANT] = { st: .3, y: 6, re: .3 };
const NM = MATS.length;
const KIND = new Uint8Array(NM); for (let t = 0; t < NM; t++) KIND[t] = MATS[t].kind;
const ALWAYS_PIN = t => t === WALL || t === CLONE || t === VOID || t === CELL || !!MATS[t].fixed;
// particle mechanics per material: bond break strain, plastic yield strain, bounciness, friction, bond softness, air drag, viscosity
const MECH = {
  [WALL]: { st: 99 }, [STONE]: { st: .06 }, [CONCRETE]: { st: .045 }, [STEEL]: { st: .3, y: .09, re: .3 },
  [TITAN]: { st: .32, y: .1, re: .3 }, [TUNG]: { st: .22, y: .12, re: .25 }, [CERAMIC]: { st: .022 },
  [ARAMID]: { st: .9, y: .25, soft: .45 }, [ERA]: { st: .12 }, [LEAD]: { st: .9, y: .015, soft: .7, re: .05 },
  [COPPER]: { st: .45, y: .05 }, [ALUM]: { st: .4, y: .05 }, [WOOD]: { st: .14 }, [PLASTIC]: { st: .45, y: .1, soft: .6 },
  [GLASS]: { st: .02 }, [ICE]: { st: .04 }, [RUBBER]: { st: 1.4, soft: .22, re: .92, fr: .9 }, [COAL]: { st: .07 },
  [VINE]: { st: .35, soft: .6 }, [TNT]: { st: .1 }, [HEX]: { st: .1 }, [FRAG]: { st: .1 }, [CRYOB]: { st: .1 }, [EMPB]: { st: .1 }, [HEATC]: { st: .1 },
  [CLONE]: { st: 99 }, [VOID]: { st: 99 }, [CELL]: { st: 99 }, [HEATER]: { st: 99 }, [COOLER]: { st: 99 }, [PUMP]: { st: 99 }, [SUCK]: { st: 99 }, [FAN]: { st: 99 },
  [SAND]: { fr: .75 }, [GRAVEL]: { fr: .7 }, [SAWDUST]: { fr: .7, drag: .02 }, [METAL]: { fr: .6 }, [SHARD]: { fr: .6 }, [SALT]: { fr: .7 }, [SNOW]: { fr: .85, drag: .015 },
  [GUNPOW]: { fr: .7 }, [THERMITE]: { fr: .7 },
  [WATER]: { visc: .08 }, [BRINE]: { visc: .08 }, [OIL]: { visc: .25 }, [ACID]: { visc: .1 }, [MOLTEN]: { visc: .5 }, [CRYO]: { visc: .03 }, [NITRO]: { visc: .15 },
  [SKIN]: { st: .55, y: .2, soft: .5, re: .1, fr: .8 }, [FAT]: { st: .3, y: .15, soft: .35, re: .05, fr: .6 }, [MUSCLE]: { st: .45, y: .15, soft: .45, re: .05, fr: .7 },
  [BONE]: { st: .035, re: .3 }, [CART]: { st: .4, y: .12, soft: .55, re: .55 }, [TENDON]: { st: .8, y: .3, soft: .6, re: .2 },
  [ORGAN]: { st: .25, y: .12, soft: .3, re: .02 }, [BRAIN]: { st: .18, y: .1, soft: .25, re: .02 }, [GEL]: { st: .7, y: .2, soft: .3, re: .1, fr: .8 },
  [BLOOD]: { visc: .2 }, [BONEFRAG]: { fr: .65 },
  [SMOKE]: { drag: .12 }, [STEAM]: { drag: .12 }, [FIRE]: { drag: .1 }, [FGAS]: { drag: .12 },
};
// burn time (seconds of burning) for things that burn slowly instead of flashing to fire
const BURN = { [SKIN]: 2, [FAT]: 4, [MUSCLE]: 2, [WOOD]: 4, [VINE]: 3, [COAL]: 12, [ARAMID]: 3, [PLASTIC]: 2, [OIL]: .25, [SAWDUST]: .15 };
Object.assign(MECH, MECH_X); Object.assign(BURN, BURN_X);
