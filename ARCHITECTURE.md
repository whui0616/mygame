# 파편 실험실 설치형 구조 (여러 작업이 함께 붙기 위한 약속)

## 폴더
- `src/main.rs`: 창, 패널, 입력(egui). UI는 위 막대(실행·저장·장면·보기)와 오른쪽 패널(재질, 도구, 설정; `App::dock`). B로 오른쪽 패널 접기, F11 전체 화면, 시뮬레이션 그림은 남는 자리 가운데에 여백 없이. 헤드리스 시험 `PROBE=1` (아래 참고).
- `src/tools.rs`: 그리기 도구와 조작(붓 모양·크기, 자유·선·사각형·채우기, 포스 도구, 속성 지정, 고정 그리기, 도장, 화면 확대·돋보기: Z 켜고 끄기, 왼쪽 클릭 고정(배율도 고정), 휠 배율, 고정된 창 안에서 그리기). main.rs는 `Tools::panel`, `Tools::canvas`, `Tools::keys`만 부른다.
- `src/prop.rs` + `shaders/prop.wgsl`: 프레임 전에 A 버퍼에 바로 쓰는 속성 패스(칸 표시로 고른 입자 값 지정·더하기·없애기). 지우개, 덮어 그리기, 채우기, 속성 지정이 쓴다.
- `src/engine.rs`: GPU 버퍼·파이프라인, 한 프레임 순서, 입자 만들기(`spawn`), 읽어 오기(`read_*`).
- `src/matlist.rs`: 재질 고르기 목록. 고체·가루·액체·기체 칸에 그 상태 재질을 모두 채우고(`fill`, 재질 모듈이 다 끝난 뒤) 특성값으로 정렬한다(`Props`).
- `src/uishot.rs`: `UI_SHOT=폴더`면 창 없이 게임 화면 전체를 PNG로 찍는다 (UI 확인용).
- `src/mats.rs`: `assets/mats.json` 읽기, 셰이더 상수(`W`, `H`, `GSW`, `NM`, `M_<이름>`, `M_EL_<원소>`) 생성.
- `src/shaders/*.wgsl`: 앞에 `mats.rs` 상수 + `common.wgsl`이 붙어서 컴파일된다.
- `assets/mats.json`: 재질 표. 원본은 `web/a_mats.js`, `node tools/export_mats.js`로 다시 만든다.
- `web/`: 웹판 소스(웹판 스레드 전용), `dist/`: 배포 파일(물리 코어 스레드가 올림).

## 입자 상태 (버퍼 A/B, 입자 하나 = vec4 8개)
| 칸 | 이름 | 내용 |
|---|---|---|
| 0 | P | 위치 xy, 속도 zw (칸/세부단계) |
| 1 | Q | 재질 x, 온도 °C y, 내구 z, aux w (재질별 보조 값) |
| 2 | R | 덩어리 번호 x, 플래그 y (`F_*`), 전기 z, 꾸밈 색 w |
| 3,4 | B0,B1 | 결합 상대 8개 (입자번호+1), 고체만 |
| 5,6 | L0,L1 | 결합 기준 길이 8개, 고체만. **액체·기체는 L1.x에 지난 단계 밀도(SPH)** |
| 7 | S | 강체 기준 자세 xy, 충돌 보정 zw |

플래그(`common.wgsl`): PIN 1, BURN 2, FRESH 4, WELD 8, DET 16, BROKEN 32, FUSE 64, FISS 128, VAPOR 256(방금 기화, 한 단계만), SPALL 512(후면 파편), JET 1024(성형 작약 분류), PEN 2048(표적을 파고드는 탄 입자: 물리 접촉을 건너뛰고 armor.wgsl이 푼다). 새 플래그는 4096부터, 쓰기 전에 물리 코어 스레드에 알려 주세요.

## 재질 표 (재질 하나 = vec4 12개, `MT(m, k)`)
0: 종류(1 고체, 2 가루, 3 액체, 4 기체, 5 불), 질량, 경도, 파단 / 1: 항복, 열전도, 반발, 마찰 / 2·3: 녹는점·연소·폭발 등 / 4: _, 중력 배수, 공기 끌림, _ / 5: 강체 강성 등 / 7: 압력 파손, 고정 재질 / 8~11: 붕괴·방사선·흡수·핵분열, 끓는점·물반응·연소온도·부식, 독성·강자성·퀴리·감속. 정확한 뜻은 `web/c_engine.js`의 `buildMatTable`.

설치형만의 차이(`tools/export_mats.js`): 액체·기체는 2번 칸 x에 녹는점(mp, 음수)을 넣어 얼기에 쓴다. 맨 끝 재질 `FROZEN`(얼어붙은 물질)은 설치형 전용으로, `MOLTEN`·`VAPOR`처럼 Q.w(aux)에 원래 재질 번호를 담는다.

### 폭약 자료 (`src/explosives.rs`)
재질 표 맨 끝(`NM*MTW` 다음)에 재질마다 vec4 두 개를 붙인다. 셰이더에서는 `EX(m, 0|1)`.
0 = (생성 기체 °C, 가스 팽창 압력, 폭발열, 폭연 지연 초), 1 = (파편 m/s, TNT 당량, CJ 압력 GPa, 폭속 m/s). 0이면 웹판 기본값.
`explosives::apply`는 재질을 더 붙이는 단계(`circuit::add_mats` 등)가 다 끝난 뒤 **마지막에** 불러야 한다. 새 재질을 붙이는 코드는 그 앞에 두세요.

## 한 프레임 순서 (`Engine::frame`)
도구 동작은 `op`(매 세부단계) 또는 `tool_q`(세부단계마다 하나씩, 선·사각형용). 일시정지 중에도 `op`/`tool_q`가 있으면 움직임 없는 세부단계를 돌려 도구를 먹인다.
세부단계마다: 격자 비우기 → bin(칸마다 7개, `GSTR`·`GCAP`) → phys(A→B) → gsum0/1(덩어리 합) → shape(B→A, 강체 맞춤 겸 복사) → 폭풍 splat → 공기 원천 splat.
프레임마다: 장치 바람 splat → 공기 air2 → 방사선 nsplat + nuc 반복. 압력파(airwave)는 세부 단계마다.
그리기: 배경 → 입자 → 불 잔광 합성. 보기 1~6은 `draw.wgsl`.

## 공유 파일 바꾸기
`phys.wgsl`, 입자 구조, `Engine::frame`, `main.rs` 입력 처리는 물리 코어 스레드와 먼저 맞춰 주세요. 새 기능은 되도록 새 셰이더/모듈로 넣고, `phys.wgsl`에는 짧은 호출만 더하는 방식이 충돌이 적어요.

## 헤드리스 시험
`cargo build --release && PROBE=1 ./target/release/shardlab` (창 없이 GPU 계산만). `PROBE_MAT=STONE`, `PROBE_NF=6`, `PROBE_STROKE=1`, `PROBE_DRIFT=1`, `PROBE_SET=blast=0,sleep=0`.
윈도우 exe: `cargo build --release --target x86_64-pc-windows-gnu` 후 `x86_64-w64-mingw32-strip`.

## 전기 부품과 구역 벽 (`src/circuit.rs`, `circuit.wgsl`, `circuit_cells.wgsl`)
- 세부단계마다 shape 다음에 `circuit.step`: 입자 단계(자기 입자의 A만 고침: 벽에 막히면 위치 되돌리기, 흡수, 정지, 컨베이어, 부품 논리) → 벽 칸 단계(전도·감지·문·정지 벽 전기).
- 부품 재질(`C_WIRE`, `SEMI_P`…`CONVEYOR`)은 `add_mats`가 재질 표 끝에 붙인다. 번호는 고정이 아니니 `M_<이름>`/`db.id()`로만 찾는다. 부품 번호는 `SEMI_P`~`CONVEYOR`가 연속.
- 부품 상태는 입자 상태와 따로 `circuit_dev` 버퍼(입자당 vec4 3개: 재질 꼬리표·설정값·전기 2벌 / 지난 위치·피스톤 원위치 / 지난 속도·타이머). 입자 구조는 바꾸지 않는다.
- 구역 벽은 4칸(공기 격자) 단위. 장면에서 `engine.circuit.set_wall(cx, cy, W_*)`로 넣을 수 있다.
- 시험: `cargo test --release circuit -- --nocapture` (소프트웨어 GPU면 `apt-get install mesa-vulkan-drivers`).

## 중력장과 환경 (`src/world.rs`, `shaders/world.wgsl`)
- 프레임 시작에 `world.sync`가 `grav_dir`(세로 중력 배수)와 `edge_mode`(0 벽, 1 사라짐, 2 이어짐)를 정한다. 이어짐은 `phys.wgsl` 이동 끝에서 `fmod`로 감는다.
- 세부단계마다 shape 다음에 `world.step`: A 버퍼의 자기 입자만 고친다(가로·중심 중력, 뉴턴 중력장, 블랙홀·화이트홀, 포털, 주변 열, 식물 자라기). 프레임마다 뉴턴 중력이 켜져 있으면 `wmass`(8칸 격자에 질량 모으기) → `wfield`(칸끼리 1/r² 합).
- 공기 방식은 `air_step` 뒤 `world.after_air`가 공기 칸 채널에 상수를 곱해(혼합 상수) 압력·흐름을 지운다.
- `add_mats`가 `PLANT`(식물, 고정·가연), `SEED`(씨앗, 가루)와 도구 `blackhole`·`whitehole`·`portal`, 분류 "중력·자연"을 붙인다. 도구 입력은 `tools.rs`의 `paint_at`에서 `world.paint_tool`이 먼저 받는다.
- 시험: `cargo test --release world_gpu -- --nocapture` (소프트웨어 GPU면 `apt-get install mesa-vulkan-drivers`).
## 저장·되돌리기·속도 (`src/snapshot.rs`)
- 저장 파일 `.shard`: `SHARDLAB` + 판 번호(u32) + JSON 메타 길이(u32) + JSON 메타(`Meta`: 크기, 칸 수, 재질 키 목록, 중력·가장자리·세부 단계, 속도, 미리보기 크기, 구역 벽 크기) + deflate(미리보기 RGB, 버퍼 A 원본 `hw*128` 바이트, 구역 벽 칸).
  재질 번호는 저장된 키 목록으로 다시 맞춘다(녹은·기체·언 물질의 aux도). 입자 구조나 버퍼 A 뒤에 붙는 새 상태를 바꾸면 `VER`를 올리고 읽기 쪽을 맞춰 주세요.
- 저장 칸은 실행 파일 옆 `saves/slotN.shard`(못 쓰면 `%APPDATA%\shardlab\saves`). Ctrl+S 창, Ctrl+O 파일 열기, 파일을 창에 끌어 놓기.
- 되돌리기: 바꾸기 직전에 `save.hist.push(&mut eng)`를 부르면 버퍼 A를 GPU 안에서 복사해 둔다(최대 12개, Ctrl+Z / Ctrl+Y). 그림판 누름, 전부 지우기, 불러오기는 이미 연결돼 있다. 장면 불러오기 등 세계를 바꾸는 새 기능도 그 전에 부르면 된다.
- 속도 0.001~100% (빠른 재생 없음): `save.time.steps()`가 (세부 단계 수, dt)를 정하고 `save.time.run()`이 64개씩 나눠 `Engine::frame`을 부른다. 100% 미만은 단계 수는 그대로, `Engine::dt`(PU.dt, SU.dt)를 속도만큼 줄여 더 촘촘히 계산한다. 공기·방사선은 게임 시간 한 프레임마다(`Engine::air_due`). 헤드리스 시험 `PROBE=1 PROBE_SAVE=1`.

## 장갑 관통 (`src/armor.rs`, `shaders/armor.wgsl`)
세부 단계마다 격자(bin) 다음·물리(phys) 앞에 A 버퍼를 제자리에서 고친다. 빠른 고체 입자가 다른 물체의 고체에 들어갈 때:
- 테이트 식 ½ρp(V−U)² + Yp = ½ρt U² + Rt 로 U를 구하고, 맞닿은 탄·표적 입자 쌍마다 표적이 물러날 확률 U/V, 탄 머리가 깎일 확률 1−U/V (양쪽이 같은 쌍 해시로 같은 결정).
- 느리고 단단한 탄(½ρtV²+Rt < 6·Yp)은 깎이지 않고 통째로 파고들며 Rt로 감속.
- 입사각이 임계각보다 크면 도탄: tan³θc = 10.5·ρp V²/Rt.
- 표적 뒷면 입자는 후면 파편(F_SPALL)으로 원뿔 모양으로 튄다. 구멍 속 입자는 85%가 사라지고 나머지는 옆으로 튄다.
- 재질 강도표(Y, R, GPa)는 `armor.rs`의 `STRENGTH`. 속도 단위: 1.8 km/s = 세부단계(dt=1)당 0.5칸 (`VREAL_KMS`, `V_REF`).
- 시험: `ARMOR_PROBE=1 PROBE_CASE=rod|shot|heat|lead PROBE_T=두께 PROBE_ANG=각도 PROBE_V=속도(1.8 km/s 배)`.

## 공기 막힘 (`src/airwall.rs`, `shaders/airwall.wgsl`)
- 공기 단계(`air_step`) 맨 앞에서: `mark`가 입자마다 자리 화소(2x2)에 막힘 등급을 남기고(`air_mask`, W×H, 3 고체·2 액체·1 가루, 폭약은 빼고), `face`가 공기 칸마다 오른쪽·아래 이웃과의 면 열림(`air_faces`, 0~1)을 구한다. 칸 중심 사이 화소 줄 4개의 투과율 곱(고체 0, 액체 0.5, 가루 0.75)을 평균한다. 그래서 1입자 두께 벽도 막고, 틈은 너비만큼만 연다.
- 회로 구역 벽 중 막는 벽·액체만·가루만·닫힌 전기 문은 그 칸의 네 면을 닫는다.
- `field.wgsl` air1(압력 경사·발산·번짐·벽 쪽 흐름)과 air2(벽 너머 바람 실어 오기), `o2.wgsl`(산소 확산)이 `air_faces`를 읽는다. 모든 면이 열려 있으면 예전 식과 같다.
- `splat.wgsl` 모드 1(폭발·기화 가스 압력)은 `air_mask`의 고체 화소가 가로막는 칸에는 놓지 않는다(벽 너머로 바로 새지 않게).
- 막힘 화소(`air_mask`)는 프레임 시작(새 입자 넣은 뒤)에 다시 그린다. 비트: 1 가루·2 액체·4 고체(2x2, 공기 면용), 8 고체·16 가루(입자 중심 화소, 불·연기 막기용).
- 불·연기 막기(`shaders/gaswall.wgsl`): 세부 단계마다 물리 앞 `gas_save`가 기체·불·불씨 입자 자리를 기억하고, shape 뒤 `gas_block`이 지나온 길이 고체 화소(대각선 틈 포함)를 지나면 막히기 직전 자리에 세우고 부딪힌 쪽 속도를 튕긴다. 가루 알갱이 화소도 막고(성긴 더미의 빈 틈으로는 지나감), 액체는 막지 않는다(기포처럼 떠오름은 물리 단계 몫). `engine.airwall.gas_on = false`면 끈다.
- `engine.airwall.on = false`면 모든 면을 연다(예전 동작). 시험: `PROBE=1 PROBE_SCENE=airbox`, `cargo test --release airwall -- --nocapture`.

## 열전달과 상변화 (`phys.wgsl`, 시험 `src/phase.rs`)
- 전도는 에너지 보존: 한 쌍이 주고받는 열이 같고, 온도 변화는 입자 열용량 `heatC`(J/K, 입자 = 1 cm³)로 나눈다. 같은 열용량끼리는 예전 식과 같다. 불꽃·가열기처럼 온도가 고정된 것과의 접촉은 예전처럼 온도 차만 본다. 무거운 벽도 열용량대로 데워진다(물리 코어의 질량 비 수정을 열용량 비로 대신함). 기체가 낀 접촉은 0.15배(기체 열전도율이 작다).
- 잠열은 `aux`에 모은다: 물·소금물·피는 끓는점 위 열을 모아 2257 J가 차야 증기가 되고(증기는 끓는점 근처 온도로 생긴다), 물은 0°C 아래 306 J를 잃어야 언다. 얼음은 306 J를 받아야 녹고, 증기는 2257 J를 잃어야 물이 된다. 다시 반대로 데워지거나 식으면 모은 열을 돌려준다.
- 증기는 공기와 섞이며 식는다(세부 단계마다 `0.1/sub`). 이 열은 시뮬레이션 밖 공기로 간다.
- 시험: `PROBE=1 PROBE_SCENE=scene:lava ./target/release/shardlab` (아무 장면 키나 `scene:<키>`, `PROBE_N`, `PROBE_EVERY`, `PROBE_ASCII=1`), `cargo test --release phase -- --nocapture`. 증기 생성 온도, 처음 용암이던 입자 높이, 총 열에너지(0°C 물 기준, 잠열 포함)를 본다. Rust 쪽 `phase::heat_c`는 셰이더 `heatC`와 같은 값을 써야 한다.

## 공기 온도 (`src/airtemp.rs`, `shaders/airtemp.wgsl`, `src/engine/air_read.rs`)
- 공기 칸마다 주변보다 더 가진 열 `E`(J, `air_e`)와 그로부터 구한 `(공기 온도 °C, 열용량 J/K)`(`air_tc`). 열용량은 실제 공기(1.204 kg/m³ × 1005 J/kg·K) × 칸 부피(4×4×1 입자 칸) × 입자가 차지하지 않은 비율.
- `phys.wgsl` 대류: 입자가 그 자리 공기 칸과 h·A·(T − T공기)로 열을 주고받고, 준 만큼 `air_acc`(µJ 정수, atomic)에 더한다. 입자 쪽도 정수로 반올림한 그 값만큼만 바뀌어 양쪽 열량이 같다. 복사(εσT⁴)는 멀리 나가는 열이라 공기에 넣지 않는다. 기체·불도 공기와 주고받는다(불은 연소 열원).
- 공기 단계(`air_step`)에서 면 열림 다음, air1 앞에 `airtemp.step`: acc를 받고, 바람에 실려 가고(칸 사이 면마다 같은 값을 양쪽이 계산하는 상류 방식), 섞이고, 고체에 막힌 면으로는 안 지나간다. 맨 위 줄은 하늘로 조금씩 빠진다.
- `field.wgsl` air1: 더운 공기 부력 `AIR_BUOY`·(T − 주변)/T(K). 그리기 온도 보기(3)는 바탕에 공기 온도.
- CPU: `Engine::air_at(x, y) -> AirAt { p, temp_c, vx, vy }` (read_start/read_poll이 같이 읽는다), `Totals::heat_j`에 공기 몫(`rb.air_heat_j`) 포함.
- 시험: `cargo test --release airtemp -- --nocapture` (열 보존, 벽 밖 공기 그대로, 뜨거운 덩어리 위 대류).

## 공기 습기 (`src/airvap.rs`, `shaders/airvap.wgsl`)
- 공기 칸마다 수증기 양을 **정수 µg**으로 둔다. 화면은 깊이 `VAP_DEPTH_M`(1 m) 방의 단면으로 보고, 그 공기 전체가 수증기를 담는다 (깊이 1칸 공기만으로는 칸당 0.35 mg이라 김을 못 담는다).
- 버퍼: `pool`(i32 µg, atomic)과 `hum`(vec2: 수증기 g, 이슬점 °C). 칸 번호는 airTC와 같은 `cy*(W/4)+cx`. phys 묶음 16·17번 (코어가 셰이더에서 씀).
- 공기 단계(airtemp 다음): `collect`가 pool을 걷고, `step`이 바람(상류 방식)·섞임을 면마다 같은 정수로 주고받은 뒤 결과를 다시 pool에 둔다. 질량이 정확히 보존되고, 막힌 면으로는 못 지나가며, 하늘·판 앞뒤로 빠지지 않는다.
- phys 약속: 식은 증기 입자는 질량 µg을 pool에 atomicAdd하고 사라진다(잠열은 수증기가 들고 감). 이슬점보다 차가운 면 입자는 pool에서 음수가 되지 않게 CAS로 가져간다.
- CPU: `rb.hum`, `rb.air_vapor_g`, `AirAt { vapor_g, dew_c }`, `Engine::vapor_set_cell`. 시험 `cargo test --release airvap`.

## 공기 압력이 퍼지는 빠르기 (`src/airwave.rs`, `shaders/airwave.wgsl`, 2026-12-05)
- 압력파(속도 → 압력 한 번)를 실제 소리 속도 343 m/s로 돌린다. 한 번에 공기 칸 1칸(4.36 cm)이라 세부 단계(dt=1) 하나에 약 2.7번, 게임 한 프레임에 약 131번.
- 게임 시간 한 프레임마다 한꺼번에 돌던 것을 세부 단계마다 그 시간 간격(dt)만큼 돌린다 (`AirWave::substep`, 두 번씩 묶어 air[0]로 끝남). 슬로모션에서도 압력이 게임 시간대로 매끄럽게 번지고, 폭발 가스 압력(splat 모드 1)이 터진 그 세부 단계에 바로 들어간다. 면 열림·공기 온도·습기·바람 실어 나르기(air2)·방사선은 예전처럼 게임 한 프레임마다(`air_due`).
- 예전 air1·air1p 두 패스를 계산 패스 하나로 합쳤다(이웃의 새 속도를 그 칸에서 다시 구함, 결과 같음). 압력 → 속도(KG)와 속도 → 압력(KB)의 비는 예전(1:10) 그대로라 같은 압력이 만드는 바람 세기는 같다. 감쇠·번짐·찬 칸 새기는 게임 시간당 예전과 같게 나눴다.
- 화면 밖은 들어오는 파가 없는 열린 공기: 밖 칸 압력 = Z × 경계 칸의 밖으로 향한 바람(Z = √(KB/2KG)). 압력파가 가장자리에서 되튀지 않고 빠져나간다(예전 '밖 압력 0'은 파를 뒤집어 돌려보내 폭발 뒤 압력이 수백 ms 출렁였다).
- 측정: `PROBE=1 PROBE_SCENE=airwave` (PROBE_SPEED %, PROBE_LONG=1 오래, PROBE_LINE=길이 줄 장약, PROBE_SUB1=n 세부 단계 하나씩). 비교용 `AIR_C=29 AIR_FRAME=1`이면 예전처럼 느리게, 프레임마다.
- 반 넘게 입자로 찬 칸(잔해 틈)은 압력을 담지 못한다(air1p에서 한 번 돌 때마다 ×0.7). 빈 칸이 대부분인 닫힌 상자는 압력을 그대로 지킨다.
- 폭풍(phys.wgsl)은 드러난 면만 1/질량으로 민다 (`exB`). 측정: `PROBE=1 PROBE_SCENE=airbox PROBE_BLAST=1`.

## 폭굉 번짐 (`src/detspread.rs`, `shaders/detspread.wgsl`, 2026-12-05)
- 고폭약(폭속 > 0, 폭연 지연 없음)의 반응 면이 실제 폭속으로 번진다. 세부 단계마다 phys·shape 다음에, 이번 단계에 터진(F_DET) 고폭약 입자마다 광선 32개를 쏘아 이어진 폭약(빈 칸 2칸까지)을 따라 폭속 × 단계 시간만큼 떨어진 곳까지 `F_DETGO`(16384)를 붙이고 그 구역을 깨운다. phys는 `F_DETGO`가 붙은 폭약을 다음 단계에 터뜨리고 표시를 지운다(phys 수정은 이 두 줄뿐).
- phys가 폭발·기화 입자를 쓴 단계에만(lst[LST_A+1] > 0) 간접 디스패치로 돈다. `DET_RAYS=0`이면 예전 동작(이웃 1.5칸만, 세부 단계마다 1~2칸).
- 측정: `PROBE=1 PROBE_SCENE=det` (PROBE_DT 세부 단계 간격, PROBE_LINE 길이, PROBE_EXM 재질, PROBE_SETTLE 잠재우기).

## 화약 가스 압력 (`src/propgas.rs`, `shaders/propgas.wgsl`, 시험 `src/cannon.rs`, 2026-12-05)
- 흑색 화약(GUNPOW)은 불이 붙으면 바로 '화약 가스'(PGAS, 181, 숨은 재질, 질량은 화약 그대로)가 된다. L0 = (가스 mol, 지난 부피 cm³, 남은 화약 비율, 게이지 압력 bar). 표 EX(PGAS) = (불꽃 온도, 다 탔을 때 mol, 열용량 J/K, 1기압 연소 시간 s), (가스 몰질량, 연소 압력 지수).
- 세부 단계마다 sleep 다음·phys 앞에 propgas가 돈다: clear → mask(고체·가루·액체 입자가 ±PG_HW 걸친 화소) → relax(막히지 않은 화소만 이웃 주인 중 가장 가까운 가스 입자로, 주인 지도는 단계를 넘어 이어짐) → seed → vol(칸 수 = 부피) → press(p = nRT/V, 안정 상한) → face(가스-고체 면 p·A, 가스-가스 면 평균 압력). phys는 고체가 막은 화소의 힘을 모아 가속하고(고정된 것은 세계가 받음), 가스는 반작용·단열 팽창(1기압 부피까지)·압력 따라 빨라지는 연소(r ∝ p^0.5)를 한다.
- 화약 가스는 풀린 물체와 입자 접촉을 하지 않는다(면 압력만). gaswall은 화약 가스를 세부 단계 끝에 다시 그린 propgas 막힘 지도로 막는다(`remask`). 화약 알갱이는 둘레 화소 주인이 뜨거운 화약 가스면 옮겨붙는다.
- 가스가 없으면 간접 디스패치 0이라 비용이 없다. `PG_OFF=1`이면 예전(잠깐 타다 불꽃으로 터짐). 압력이 높으면 sleep·CPU vfast가 가상 속도(`propgas::vsig`)로 세부 단계를 쪼갠다.
- 시험: `PROBE=1 PROBE_SCENE=cannon` (CANNON_BORE·WALL·LEN·POW·SHOT·GAP·CLR·BALL·BAR, CANNON_SCENE=1이면 기본 장면 '화약 대포', CANNON_DBG 가스 분포, CANNON_LOST 떨어진 입자).

## 붙이기·떼기 (`tools.rs` weld/unweld, `Engine::merge_groups`, `prop.wgsl` mode 3, 시험 `src/weldtest.rs`)
- 붙이기(W, 도구 칸 "붙이기"): 붓이 지나간 칸의 고체가 속한 덩어리들을 프레임마다 한 덩어리로 합친다(`merge_groups` → relab, 합친 덩어리 전체 기준 자세 S를 지금 자리로). 같은 붓이 phys 도구 15(F_WELD)를 걸어 다음 세부 단계에 재질 사이 결합을 맺는다. 결합 세기는 원래 규칙 그대로(두 재질 중 작은 파단 변형, 강성은 무른 쪽). 그래서 머리처럼 여러 재질로 그린 것이 잡기·발사·충돌에서 한 물체로 움직이고, 세게 맞으면 경계 결합이 끊겨 find_splits가 떨어진 조각에 새 덩어리를 준다.
- find_splits는 용접 표시가 남은(일시정지 중 붙이기) 덩어리와 읽은 상태가 합치기 전인 덩어리는 나누지 않는다. relab은 `relab_put`으로 모아 올린다(나누기·붙이기·조각 나누기가 같은 프레임에 덮어쓰지 않게).
- 떼기(Shift+W): prop 패스 mode 3이 칸 표시 안 입자의 다른 재질 상대와의 결합 칸을 지운다(상대 쪽은 phys 되돌림 확인에서 같이 버림). 이어짐이 끊긴 부분은 find_splits가 따로 나눈다.
- 시험: `WELD_PROBE=1` (피부·뼈·뇌 따로 그린 머리 → 붙이기 → 잡아 들기 → 되살리기 → 떼기 → 다시 붙여 강철 공 `PROBE_V` m/s).
