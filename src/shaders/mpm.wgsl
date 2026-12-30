// 판 휨: 판 입자(F_LSM) 연속체 계산 (MLS-MPM, mpm.rs). 연성 금속판을 격자 연속체로 푼다: 입자가 질량·운동량·응력을 격자에 뿌리고(P2G),
// 격자에서 속도를 받아(G2P) 변형 기울기 F를 갱신한다. 탄성은 Hencky(로그 변형률), 소성은 von Mises 되돌림(항복 응력 MPM_YIELD).
// 휨·늘어남·찢어짐이 계산에서 나온다: 쌓인 소성 변형률이 MPM_FAIL을 넘은 입자는 판에서 떨어져 나간다(판 입자 표시를 떼고 덩어리에서 빠짐).
// 열 = 소성 일(항복 응력 × 소성 변형률 × 부피). phys는 지금처럼 판 입자를 움직이고 접촉 충격량을 S.zw에 적는다.
// 이 패스는 세부 단계 하나 동안을 MPM 작은 단계 iters번으로 나눠 풀고(작업 그룹 하나, 단계 사이는 장벽), 그동안 옮겨 간 거리 ÷ 세부 단계 시간을
// 입자 속도로 적는다(다음 세부 단계에 phys가 그만큼 옮김). 끝 속도·F·C는 상태 버퍼에 남긴다.
// 단위: 길이 칸, 시간 초, 속도 칸/초 (세부 단계 속도 × vs = 60·sub). 응력은 밀도로 나눠 (칸/초)².
struct MU { n: u32, iters: u32, dti: f32, vs: f32, mu: f32, la: f32, ys: f32, fail: f32, sdt: f32, stamp: u32, heat: f32, pinf: f32, vol: f32, q1: f32, q2: f32, q3: f32 };
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> st: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> lst: array<vec2<u32>>;            // (입자 번호, 덩어리 번호)
@group(0) @binding(3) var<storage, read_write> ms: array<vec4<f32>>;      // 입자마다 5칸: F, C, (x, v), (적은 속도, εp, 상태), (시작 x, 0, 0)
@group(0) @binding(4) var<storage, read_write> gr: array<atomic<i32>>;    // 격자 마디마다 4칸: 질량, 운동량 x·y (고정 소수), 고정 무게. 갱신 뒤 1·2는 속도(f32 비트)
@group(0) @binding(5) var<storage, read_write> stp: array<atomic<u32>>;   // 마디마다 이번 작은 단계 표시
@group(0) @binding(6) var<storage, read_write> nl: array<u32>;            // 이번 작은 단계에 쓴 마디 목록
@group(0) @binding(7) var<storage, read_write> ctr: array<atomic<u32>>;   // [0] 마디 수
@group(0) @binding(8) var<uniform> u: MU;
@group(0) @binding(9) var<storage, read_write> xfer: array<vec4<f32>>;   // phys와 같은 버퍼: [3NP+i]에 닻이 받은 판 하중
// 번져 나가는 판 휨 (범위 지정 없음). al[0] = 판 계산에 든 입자 수, al[1] = 꽉 참(창·입자 수 한계), al[AH..] = 든 입자의 목록 자리
// mk: 칸마다 이번 묶음 표시. 앞쪽 W×H = 날아온 것이 닿는 칸, 뒤쪽 W×H = 휘고 있는 판 입자 둘레 칸
@group(0) @binding(10) var<storage, read_write> al: array<atomic<u32>>;
@group(0) @binding(11) var<storage, read_write> mk: array<atomic<u32>>;
const AH: u32 = 4u;
fn act(q: u32) -> u32 { return atomicLoad(&al[AH + q]); }
const MSC: f32 = 65536.0;   // 질량 고정 소수
const PSC: f32 = 256.0;     // 운동량 고정 소수 (질량 × 칸/초)
const NT: u32 = 256u;
var<workgroup> awake: u32; var<workgroup> nActW: u32;
// 잠들기: 판이 세부 단계 QN번 내리 DQ칸 넘게 안 옮겨 갔으면(맞닿은 채 제자리 떨림 등) 잠든 자리에 붙들어 두고,
// 시작 속도가 깨움 기준의 SLEEP_K배를 넘는 큰 충격(새 탄 등)이나 새 판 입자가 올 때만 다시 깨운다. ctr[5] = 내리 조용한 세부 단계 수
var<workgroup> strongW: u32;
// 떨림 줄이기: 마지막 영구 변형 뒤 DMPN 세부 단계가 지나면 남은 건 탄성 떨림뿐이다. 실제로는 구조 전체로 퍼지고 마찰로 사라지지만 여기엔 그 길이 없어
// 휜 벽 끝이 영원히 흔들려 판이 잠들지 못했다. 남은 몸(닻) 속도 기준으로 초당 PLATE_DAMP 비율로 줄인다. ctr[40] = 마지막 영구 변형 뒤 세부 단계 수
var<workgroup> yldW: atomic<u32>; var<workgroup> dmpW: f32;
const DMPN: u32 = 16u;
const DMPZ: u32 = 96u;   // 이만큼 영구 변형이 없으면 천천히 밀리는 입자가 몇 개 있어도 재운다 (구멍에 낀 탄이 가장자리 9개를 0.4 m/s로 밀어 1100개를 계속 풀었다). 큰 충격은 다시 깨운다
const YMIN: f32 = 1e-4;  // 세부 단계 하나에 이보다 적게 늘어난 소성 변형률은 안 센다
// 재우는 때: 떨림 줄이기가 남은 떨림을 e^-DMPE까지 줄였을 때 (슬로모션은 세부 단계가 짧아 더 여러 번, 최대 DMPZ). 예전엔 늘 96번이라
// 맞은 뒤 아무 영구 변형도 없는 두 프레임을 통째로 풀어 0.3초씩 멈칫했다
fn dmpz() -> u32 { return min(DMPZ, DMPN + u32(ceil(DMPE / max(DAMP * u.sdt / u.vs, 1e-6)))); }
var<workgroup> mvd: atomic<u32>;
const QN: u32 = 48u;
const SLEEP_K: f32 = 40.0;
const DQ: f32 = 0.25;
// 빠른 길: 판 둘레 창(org, ww×wh 마디)의 격자를 작업 그룹 공유 메모리에 둔다 (전역 메모리 원자 연산보다 훨씬 빠름).
// 입자 상태는 스레드마다 PPT개를 레지스터에 들고 작은 단계를 돈다. 창이 NW 마디를 넘거나 입자가 NT×PPT개를 넘으면 예전 전역 길로
const PPT: u32 = 4u;
const PINW: f32 = 1024.0;   // 고정 입자 질량 배수: 걸친 마디 속도가 거의 0이 된다
const KQ: i32 = 4194304;    // 빠른 길: 고정 입자 질량은 이 단위로 묶어 더한다 (나머지 = 움직이는 입자 질량, 고정 마디가 지운 운동 에너지를 열로)
const PH_V2: f32 = 75625.0;   // 고정 마디 열 문턱 (판 계산 단위 속도², 약 3 m/s): 박힌 탄 둘레 제자리 떨림(약 0.5 m/s)이 세부 단계마다 열이 되어 쌓이지 않게
// 고정 마디 열은 큰 충격(새 판·큰 깨움) 뒤 PH_N 세부 단계 안에서만: 박혀 멈춘 탄이 맞닿은 판 입자를 세부 단계마다 같은 힘으로 밀고
// 고정 마디가 그 속도를 지우는 것은 실제로 잃는 에너지가 아니다 (켜 두면 실시간 강철막대 400 → 고정 33 cm에서 멈춘 뒤에도 열이 프레임마다 쌓여 1.17)
const PH_N: u32 = 64u;
fn pinHeat() -> bool { return (u32(u.q2) & 262144u) == 0u && atomicLoad(&jbF) == 0u && ((u32(u.q2) & 524288u) != 0u || atomicLoad(&ctr[30]) < PH_N); }
var<workgroup> sgm: array<atomic<i32>, NW>;
var<workgroup> sgx: array<atomic<i32>, NW>;
var<workgroup> sgy: array<atomic<i32>, NW>;
// 격자는 입자가 있는 4×4칸 타일만 둔다 (해시: 열쇠<<9 | 자리+1). 예전엔 판 입자를 감싼 네모 하나라, 앞판과 뒤 벽이 같이 휘면 빈속까지 세어
// 공유 메모리를 넘고 느린 전역 길로 빠져 맞는 순간 한 프레임이 0.3~0.6초 걸렸다. 정수로 더하므로 타일 순서가 달라도 답은 같다
const BIGN: u32 = 512u;   // 이보다 많고 여러 묶음 패스가 기록돼 있으면 그쪽이 빠르다
const HN: u32 = 512u; const NOT: u32 = 0xffffffffu;
var<workgroup> hsh: array<atomic<u32>, HN>; var<workgroup> tcnt: atomic<u32>; var<workgroup> tnew: atomic<u32>;
fn tkey(c: vec2<i32>) -> u32 { let q = clamp(c + 32, vec2<i32>(0), vec2<i32>(1023, 4094)); return u32(q.y) * 1024u + u32(q.x) + 1u; }
fn tput(c: vec2<i32>) {
  let key = tkey(c); var h = (key * 2654435761u) >> 23u;
  for (var n = 0u; n < HN; n++) {
    var a = atomicLoad(&hsh[h]);
    for (var r = 0u; r < 64u && a == 0u; r++) { let e = atomicCompareExchangeWeak(&hsh[h], 0u, key << 9u); if (e.exchanged) { atomicStore(&tnew, 1u); return; } a = e.old_value; }
    if ((a >> 9u) == key) { return; }
    h = (h + 1u) & (HN - 1u);
  }
}
fn tget(c: vec2<i32>) -> u32 {
  let key = tkey(c); var h = (key * 2654435761u) >> 23u;
  for (var n = 0u; n < HN; n++) { let a = atomicLoad(&hsh[h]); if (a == 0u) { return NOT; } if ((a >> 9u) == key) { return (a & 511u) - 1u; } h = (h + 1u) & (HN - 1u); }
  return NOT;
}
fn tputs(x: vec2<f32>) { let b = vec2<i32>(floor(x - 0.5)); let p = b >> vec2<u32>(2u); let q = (b + 2) >> vec2<u32>(2u);
  tput(p); if (q.x != p.x) { tput(vec2<i32>(q.x, p.y)); } if (q.y != p.y) { tput(vec2<i32>(p.x, q.y)); if (q.x != p.x) { tput(q); } } }
// 새 타일에 자리를 주고 그 마디를 비운다
fn tassign(t: u32) {
  for (var h = t; h < HN; h += NT) { let a = atomicLoad(&hsh[h]); if (a == 0u || (a & 511u) != 0u) { continue; }
    let s = atomicAdd(&tcnt, 1u); if (s >= TM) { continue; }
    for (var c = s * 16u; c < s * 16u + 16u; c++) { atomicStore(&sgm[c], 0); atomicStore(&sgx[c], 0); atomicStore(&sgy[c], 0); }
    atomicStore(&hsh[h], a | (s + 1u)); }
}
var<workgroup> fit: u32;
// 닻(둘레 강체)이 바꾼 뒤로 옮겨 간 평균 (깊이 방향 받침의 쉼 자리가 강체와 같이 가도록. 바퀴 핀에 얹힌 전차처럼 강체가 조금 내려앉으면
// 세상에 박힌 쉼 자리가 판을 둘레 강체에 계속 밀어붙여 판이 잠들지 못했다)
var<workgroup> ancS: array<atomic<i32>, 7>;
var<workgroup> jbF: atomic<u32>;   // 이 판 자리의 닻이 핀 없는 덩어리(JB)면 1: 고정 마디 열을 안 센다 (깊이 받침 쉼 자리가 세상에 고정이라 움직이는 상자에선 판을 끌며 열이 계속 생겼다)
var<workgroup> ancR: vec2<f32>;
var<workgroup> ancO: atomic<u32>;   // 닻 끌기: 평균에서 크게 벗어난 닻 수 (맞아서 튄 닻이 섞이면 평균 속도로 판 전체를 끌어 에너지가 생겼다)   // 닻 입자의 실제(phys) 평균 속도 (판 계산 단위): 고정 마디가 지운 운동 에너지는 이 속도 기준으로 센다 (차체와 같이 움직이는 판은 열을 안 냄)
var<workgroup> ancM: vec2<f32>;
// 닻 없는 판(핀 없는 자유 판): 깊이 받침 쉼 자리를 판 평균 자리 따라 옮긴다(받침 힘 합 0 → 운동량 보존). 작은 단계마다 판 평균 속도로 나아간다
var<workgroup> freeV: vec2<f32>; var<workgroup> freeOn: u32;
// 자유 판 받침 알짜 힘 장부: 작은 단계마다 받침이 준 Σm·Δv(×64)와 Σm. 받침 쉼 자리가 세상 기준이라 입자마다 굳기(κ)·항복이 달라 알짜 힘이 0이 아니었다(핀 없는 판 운동량 +29%) → 고르게 빼서 0으로
var<workgroup> fsS: array<atomic<i32>, 3>;
var<workgroup> ancV: vec2<f32>;
var<workgroup> ancD: array<atomic<i32>, 3>;   // 수치 소산 장부: ΣD, Σ(D>0) (J×64)   // 닻(남은 강체) 평균 속도 (판 계산 단위): 고정 마디는 0이 아니라 이 속도로 (차체가 움직이면 판도 같이)
// 닻 하중: 이번 세부 단계에 판 계산이 판 입자에서 뺀 운동량(고정 마디·닻 마디·깊이 받침이 받은 몫) 합 ×JSC. 끝에 고정 안 된 닻들(남은 강체)에 나눠 준다
var<workgroup> ancJ: array<atomic<i32>, 3>;
// 시험(MPM_DBGB 8388608, ALOC): 닻 하중을 판 전체 운동량 변화의 평균 대신 닻 입자마다 자기가 걸친 마디에서 실제로 받은 운동량으로 (빠른 길만).
// 세상 핀 입자가 받은 몫은 세상으로 간다. 예전(평균)은 핀 달린 덩어리를 통째로 판으로 바꾸면 그 판 무게가 다른 덩어리 닻에 다 실려 그 핀이 한꺼번에 풀렸다(45° 납 350 실시간 f48)
var<workgroup> alocF: u32;
fn aloc() -> bool { return (u32(u.q2) & 8388608u) != 0u; }
const JSC: f32 = 256.0;
fn dadd(c: u32, p: vec2<f32>) { if ((u32(u.q2) & 16u) != 0u) { atomicAdd(&ctr[c], bitcast<u32>(i32(round(p.x * JSC)))); atomicAdd(&ctr[c + 1u], bitcast<u32>(i32(round(p.y * JSC)))); } }
fn jadd(p: vec2<f32>) { atomicAdd(&ancJ[0], i32(round(p.x * JSC))); atomicAdd(&ancJ[1], i32(round(p.y * JSC))); }
fn wt(fx: vec2<f32>, a: i32, b: i32) -> f32 {
  let w0 = 0.5 * (1.5 - fx) * (1.5 - fx); let w1 = 0.75 - (fx - 1.0) * (fx - 1.0); let w2 = 0.5 * (fx - 0.5) * (fx - 0.5);
  return select(select(w2.x, w1.x, a == 1), w0.x, a == 0) * select(select(w2.y, w1.y, b == 1), w0.y, b == 0);
}
fn kstress(F: vec4<f32>) -> vec4<f32> {
  let E = (F.x + F.w) * 0.5; let Fm = (F.x - F.w) * 0.5; let G = (F.z + F.y) * 0.5; let Hh = (F.z - F.y) * 0.5;
  let Qq = sqrt(E * E + Hh * Hh); let Rr = sqrt(Fm * Fm + G * G);
  let s1 = max(Qq + Rr, 1e-3); let s2 = max(Qq - Rr, 1e-3);
  let ph = (atan2(Hh, E) + atan2(G, Fm)) * 0.5;
  let l1 = log(s1); let l2 = log(s2); let tr = l1 + l2;
  let t1 = 2.0 * u.mu * l1 + u.la * tr; let t2 = 2.0 * u.mu * l2 + u.la * tr;
  let U = rotm(ph);
  return mm(mm(U, vec4<f32>(t1, 0.0, 0.0, t2)), vec4<f32>(U.x, U.z, U.y, U.w));
}
// 입자 하나의 에너지 (J): 운동 + 탄성(Hencky, 판 계산 단위 (칸/초)²) + 열(온도 × 열용량, 열 끔이면 빼고). 수치 소산 장부에 쓴다
fn penergy(v: vec2<f32>, F: vec4<f32>, T: f32, mat: i32) -> f32 {
  let E = (F.x + F.w) * 0.5; let Fm = (F.x - F.w) * 0.5; let G = (F.z + F.y) * 0.5; let Hh = (F.z - F.y) * 0.5;
  let Qq = sqrt(E * E + Hh * Hh); let Rr = sqrt(Fm * Fm + G * G);
  let l1 = log(max(Qq + Rr, 1e-3)); let l2 = log(max(Qq - Rr, 1e-3)); let tr = l1 + l2;
  let psi = u.mu * (l1 * l1 + l2 * l2) + 0.5 * u.la * tr * tr;
  let th = select(0.0, T * 3.9 * pmass(mat) / u.heat, u.heat > 0.0);
  return (0.5 * dot(v, v) + psi) * MT(mat, 0).y * 1e-3 * u.vol + th;
}
// 소성 되돌림: 새 F와 늘어난 등가 소성 변형률
struct PR { F: vec4<f32>, dg: f32 };
// MPM_BAND: 판 소성 열(입자 평균 온도에 이미 더함)을 얇은 전단 띠 표시 몫 R.w(음수, 칠하지 않은 입자만)에도 적는다. 에너지는 안 바뀐다(표시만)
fn bandAdd(o: u32, dT: f32) { if (MPM_BAND && dT > 0.0) { let R = st[o + 2u]; if (R.w <= 0.0) { var nw = R.w - dT; if (BAND_TAIL) { nw = btAdd(R.w, dT, f32(pcg(o ^ (u.stamp * 2654435761u))) / 4294967296.0); } st[o + 2u] = vec4<f32>(R.xyz, nw); } } }
fn plastic(F: vec4<f32>, ysl: f32) -> PR {
  let E = (F.x + F.w) * 0.5; let Fm = (F.x - F.w) * 0.5; let G = (F.z + F.y) * 0.5; let Hh = (F.z - F.y) * 0.5;
  let Qq = sqrt(E * E + Hh * Hh); let Rr = sqrt(Fm * Fm + G * G);
  let s1 = max(Qq + Rr, 1e-3); let s2 = max(Qq - Rr, 1e-3);
  var l1 = log(s1); var l2 = log(s2);
  let hm = (l1 - l2) * 0.5; let dn = abs(hm) * 1.41421356;
  let lim = ysl * 0.81649658 / (2.0 * u.mu);
  if (dn <= lim || u.mu <= 0.0) { return PR(F, 0.0); }
  let a1 = atan2(G, Fm); let a2 = atan2(Hh, E); let th = (a2 - a1) * 0.5; let ph = (a2 + a1) * 0.5;
  let k2 = lim / dn; let mean = (l1 + l2) * 0.5;
  l1 = mean + hm * k2; l2 = mean - hm * k2;
  return PR(mm(mm(rotm(ph), vec4<f32>(exp(l1), 0.0, 0.0, exp(l2))), rotm(th)), (dn - lim) * 0.81649658);
}
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
fn mm(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {   // 2×2 행렬 곱 (행 우선 a00 a01 a10 a11)
  return vec4<f32>(a.x * b.x + a.y * b.z, a.x * b.y + a.y * b.w, a.z * b.x + a.w * b.z, a.z * b.y + a.w * b.w);
}
fn rotm(t: f32) -> vec4<f32> { let c = cos(t); let s = sin(t); return vec4<f32>(c, -s, s, c); }
// 닻 질량은 KQ 단위로 묶어 더하니 운동량도 묶은 질량으로 (안 맞으면 움직이는 닻이 걸친 마디 속도가 몇 배로 틀렸다)
fn pinMv(w: f32, mp: f32, v: vec2<f32>) -> vec2<f32> { return round(w * mp * MSC / f32(KQ)) * f32(KQ) / MSC * v; }
fn pmass(m: i32) -> f32 { return MT(m, 0).y / 7.85; }
fn alive(k: u32) -> bool { return ms[k * 7u + 3u].w > 0.5 && ms[k * 7u + 3u].w < 1.5; }
fn pinned_i(i: u32) -> bool { return (ri(st[i * 8u + 2u].y) & F_PIN) != 0; }
// 닻 입자(목록 덩어리 번호의 맨 위 비트): 큰 구조에서 맞는 자리 둘레만 판으로 바꿀 때, 그 둘레 고리의 강체 입자.
// 판 계산에서는 고정 입자처럼 붙잡아 주지만 판 입자가 되지 않고(F_LSM 없음) 판 계산이 그 입자를 쓰지도 않는다 (강체가 그대로 움직임)
const AB: u32 = 0x80000000u;
fn anch(k: u32) -> bool { return (lst[k].y & AB) != 0u; }
// 둘레만 바꾼 판 입자(다음 비트): 고정(핀)을 풀고 바깥 닻 고리가 붙잡는다 (통째로 고정한 구조도 맞은 자리는 휘게)
const UB: u32 = 0x40000000u;
// 핀·닻에 안 이어진 판(통째로 바꾼 자유 판, 엔진 mpm_detach가 표시): 맞은 뒤 잠들면 지금 모양 그대로 강체로 되돌린다
// (잠든 판은 잠든 자리에 붙들기 때문에 자유 판이 그대로면 공중에 멈춘다)
const FB: u32 = 0x20000000u;
const GM: u32 = 0x03ffffffu;
// 엔진이 켜는 표시: 이 입자를 휨 계산에 넣어라 (휜 자리 너머로 끊겨 나온 작은 조각, engine.rs find_splits)
const JN: u32 = 0x04000000u;
// 대기 입자(DYN): 표적의 연성 금속 전부. 강체로 있다가 날아온 것이 닿거나, 이웃한 판 입자가 준 응력이 항복에 가까워지면 스스로 판 입자가 된다
const DYN: u32 = 0x08000000u;
// 닻 입자 표시: 이 판 자리가 떨어져 나온 덩어리가 어디에도 고정되지 않았다 → 닻 하중(판이 잃은 운동량을 남은 덩어리로)을 기본으로 켠다
const JB: u32 = 0x10000000u;
fn ancJon(k: u32) -> bool { return (u32(u.q2) & 8192u) != 0u || (lst[k].y & JB) != 0u; }
fn pinned(k: u32) -> bool { return anch(k) || pinned_i(lst[k].x); }

// 세부 단계 시작: 새 입자 받아들이기, 되돌리기, 시작 속도(phys가 바꾼 몫 + 접촉 충격량)
fn begin(k: u32) {
  let e = lst[k]; let i = e.x; let o = i * 8u;
  var s3 = ms[k * 7u + 3u];
  let Q = st[o + 1u]; let R = st[o + 2u]; let P = st[o]; let S = st[o + 7u];
  if (s3.w < 0.5) {   // 새로: 덩어리가 그대로면 판 입자로
    // 닻은 남은 강체(다른 덩어리 번호) 입자다: 목록의 번호는 판 쪽 덩어리라 번호는 안 맞춘다
    if (Q.x < 0.5 || ((e.y & (AB | DYN)) == 0u && abs(R.x - f32(e.y & GM)) > 0.5) || (ri(R.y) & F_BROKEN) != 0) { ms[k * 7u + 3u] = vec4<f32>(0.0, 0.0, 0.0, 2.0); return; }
    if ((e.y & AB) == 0u) { var f = ri(R.y) | F_LSM; if ((e.y & UB) != 0u) { f &= ~F_PIN; } st[o + 2u] = vec4<f32>(select(R.x, f32(e.y & GM), (e.y & DYN) != 0u), f32(f), R.zw); }
    ms[k * 7u] = vec4<f32>(1.0, 0.0, 0.0, 1.0); ms[k * 7u + 1u] = vec4<f32>(0.0);
    ms[k * 7u + 2u] = vec4<f32>(P.xy, P.zw * u.vs);
    ms[k * 7u + 3u] = vec4<f32>(P.zw, 0.0, 1.0); ms[k * 7u + 4u] = vec4<f32>(P.xy, ms[k * 7u + 4u].zw);
    let sp = ms[k * 7u + 5u]; let pr = P.xy - vec2<f32>(bitcast<f32>(atomicLoad(&ctr[60])), bitcast<f32>(atomicLoad(&ctr[61])));   // 쉼 자리는 차체와 같이 가는 기준으로 적는다: 그냥 적으면 움직이는 차체에 늦게 들어온 닻이 옮김 평균(ancM)을 깎아, 받침이 판을 엉뚱한 자리로 당겨 휨이 끝없이 번졌다
    ms[k * 7u + 5u] = vec4<f32>(pr, sp.zw); ms[k * 7u + 6u] = vec4<f32>(pr, 0.0, 0.0); if ((e.y & AB) == 0u || (e.y & DYN) == 0u) { strongW = 2u; }
    if ((e.y & AB) == 0u && ((ri(R.y) & F_PIN) == 0 || (e.y & UB) != 0u)) { jadd(MT(ri(Q.x), 0).y * P.zw); }
    return;
  }
  if (s3.w > 2.5) {   // 되돌리기: 덩어리 강체로 (지금 모양을 쉼 자세로)
    if ((ri(R.y) & F_LSM) != 0 && !anch(k)) { st[o + 2u] = vec4<f32>(R.x, f32(ri(R.y) & ~F_LSM), R.zw); st[o + 7u] = vec4<f32>(P.xy, 0.0, 0.0); }
    ms[k * 7u + 3u] = vec4<f32>(0.0, 0.0, 0.0, 2.0); return;
  }
  if (s3.w > 1.5) { return; }
  if (anch(k)) {   // 닻: 강체 입자가 지금 있는 자리에 멈춘 고정점으로 (덩어리 번호가 바뀌었거나 사라지면 뺀다)
    if (Q.x < 0.5 || (ri(R.y) & F_LSM) != 0) { ms[k * 7u + 3u] = vec4<f32>(s3.xyz, 2.0); return; }
    let va = select(vec2<f32>(0.0), P.zw * u.vs, (u32(u.q2) & 2048u) != 0u && !pinned_i(lst[k].x));   // 닻은 차체 속도로 움직인다 (기본 켬, MPM_DBGB=2048이면 예전처럼 멈춘 닻). 멈춘 닻은 차체가 밀려날 때마다 판을 거꾸로 당겨, 맞은 데서 먼 천장판이 튀었다
    ms[k * 7u + 2u] = vec4<f32>(P.xy, va); ms[k * 7u + 4u] = vec4<f32>(P.xy, ms[k * 7u + 4u].zw); return;
  }
  if (Q.x < 0.5 || (ri(R.y) & F_LSM) == 0 || (ri(R.y) & F_BROKEN) != 0) { ms[k * 7u + 3u] = vec4<f32>(s3.xyz, 2.0); return; }
  let dbg = u32(u.q2);
  var v = ms[k * 7u + 2u].zw;
  if ((dbg & 1u) == 0u) { v += (P.zw - s3.xy) * u.vs; }
  // 판 계산을 끝 속도 대신 phys가 가진 속도(넘긴 평균 속도 + phys 변화)로 시작한다: 끝 속도와 평균 속도 차이(판이 감속 중이면 평균이 큼)가
  // 매 단계 운동량으로 사라졌다 (핀 없는 상자 납 350 −24%). 32768이면 예전(끝 속도)
  if ((dbg & 32768u) == 0u) { v = P.zw * u.vs; }
  if (!pinned(k)) { if ((dbg & 2u) == 0u) { v += S.zw / max(MT(ri(Q.x), 0).y, 1e-3) * u.vs; } } else {
    v = vec2<f32>(0.0); }
  // 깨어 있음: 맞닿은 충격량이 있거나 지난 끝 속도가 u.q1(칸/초)보다 빠르면
  // 맞닿은 충격량은 그 속도 변화가 u.q1의 절반을 넘을 때만 깨운다 (쉬는 접촉의 아주 작은 충격량이 다른 덩어리가 된 둘레 강체와 늘 맞닿아 판이 잠들지 못했다)
  let wS = (dbg & 4u) == 0u && length(S.zw / max(MT(ri(Q.x), 0).y, 1e-3)) * u.vs > 0.5 * u.q1; let wV = (dbg & 8u) == 0u && length(ms[k * 7u + 2u].zw) > u.q1;
  if (!pinned(k) && (wS || wV)) { awake = 1u; if ((dbg & 16u) != 0u) { atomicAdd(&ctr[8], 1u); atomicStore(&ctr[9], i); atomicStore(&ctr[10], select(0u, 1u, wS) + select(0u, 2u, wV)); } }
  // 큰 충격: 들어온 속도 변화가 기준의 SLEEP_K배를 넘고 지난 세부 단계들의 최댓값(조금씩 줄어듦)의 두 배를 넘을 때 (구멍에 낀 탄처럼 늘 같은 세기로 미는 맞닿음은 안 깨운다)
  let r6 = ms[k * 7u + 6u]; let sv = length(v - ms[k * 7u + 2u].zw); ms[k * 7u + 6u] = vec4<f32>(r6.xy, max(sv, r6.z * 0.98), 0.0);
  if (!pinned(k) && sv > SLEEP_K * u.q1 && sv > 2.0 * r6.z) { strongW = 1u; if ((dbg & 16u) != 0u) { atomicAdd(&ctr[11], 1u); } }
  ms[k * 7u + 2u] = vec4<f32>(P.xy, v);
  ms[k * 7u + 4u] = vec4<f32>(P.xy, ms[k * 7u + 4u].zw);
  // 수치 소산 장부 시작: 이 세부 단계 시작 에너지를 ms[6].w에 (finish가 끝 에너지와 빼서 사라진 몫을 열로)
  { let r6b = ms[k * 7u + 6u]; ms[k * 7u + 6u] = vec4<f32>(r6b.xyz, select(0.0, penergy(v, ms[k * 7u], Q.y, ri(Q.x)), !pinned(k))); }
  // 닻 하중 장부: 판 계산 안쪽 속도로 센다 (phys가 보는 평균 속도 P.zw로 세면 운동량이 사라지고, 접촉 충격량을 더하면 두 번 센다)
  if (!pinned(k)) { jadd(MT(ri(Q.x), 0).y * v / u.vs); }
  if (!pinned(k)) { dadd(16u, MT(ri(Q.x), 0).y * P.zw + S.zw); dadd(18u, MT(ri(Q.x), 0).y * v / u.vs); }
}

fn gidx(n: vec2<i32>) -> i32 { if (n.x < 0 || n.y < 0 || n.x >= W || n.y >= H) { return -1; } return n.y * W + n.x; }

// 여러 묶음 길(아래 mP·mG·mGP·mE)이 같은 함수를 쓰게: 마디 목록 센 자리(ctr)와 시작, 속도 칸 시작 (0이면 한 묶음 전역 길)
var<private> nlC: u32 = 0u; var<private> nlO: u32 = 0u; var<private> gO: u32 = 0u;
fn p2g(k: u32, sv: u32) {
  if (!alive(k)) { return; }
  let i = lst[k].x; let mat = ri(st[i * 8u + 1u].x); let pin = pinned(k);
  let F = ms[k * 7u]; let C = ms[k * 7u + 1u]; let xv = ms[k * 7u + 2u];
  let x = xv.xy; let v = xv.zw;
  // Hencky 응력 (Kirchhoff τ / ρ): F = U Σ Vᵀ, τ = U (2μ lnΣ + λ tr lnΣ) Uᵀ
  let E = (F.x + F.w) * 0.5; let Fm = (F.x - F.w) * 0.5; let G = (F.z + F.y) * 0.5; let Hh = (F.z - F.y) * 0.5;
  let Qq = sqrt(E * E + Hh * Hh); let Rr = sqrt(Fm * Fm + G * G);
  let s1 = max(Qq + Rr, 1e-3); let s2 = max(Qq - Rr, 1e-3);
  let ph = (atan2(Hh, E) + atan2(G, Fm)) * 0.5;
  let l1 = log(s1); let l2 = log(s2); let tr = l1 + l2;
  let t1 = 2.0 * u.mu * l1 + u.la * tr; let t2 = 2.0 * u.mu * l2 + u.la * tr;
  let U = rotm(ph);
  let tau = mm(mm(U, vec4<f32>(t1, 0.0, 0.0, t2)), vec4<f32>(U.x, U.z, U.y, U.w));
  var mp = pmass(mat); var aff = C - tau * (4.0 * u.dti);
  if (pin) { aff = vec4<f32>(0.0); mp *= PINW; }   // 빠른 길과 같은 규칙
  let base = vec2<i32>(floor(x - 0.5)); let fx = x - vec2<f32>(base);
  let w0 = 0.5 * (1.5 - fx) * (1.5 - fx); let w1 = 0.75 - (fx - 1.0) * (fx - 1.0); let w2 = 0.5 * (fx - 0.5) * (fx - 0.5);
  for (var a = 0; a < 3; a++) { for (var b = 0; b < 3; b++) {
    let n = base + vec2<i32>(a, b); let gi = gidx(n); if (gi < 0) { continue; }
    let wa = select(select(w2.x, w1.x, a == 1), w0.x, a == 0); let wb = select(select(w2.y, w1.y, b == 1), w0.y, b == 0); let w = wa * wb;
    let dp = vec2<f32>(n) - x;
    var mv = w * mp * (v + vec2<f32>(aff.x * dp.x + aff.y * dp.y, aff.z * dp.x + aff.w * dp.y)); if (pin) { mv = pinMv(w, mp, v); }
    let g4 = u32(gi) * 4u;
    atomicAdd(&gr[g4], select(i32(round(w * mp * MSC)), i32(round(w * mp * MSC / f32(KQ))) * KQ, pin));
    atomicAdd(&gr[g4 + 1u], i32(round(mv.x * PSC))); atomicAdd(&gr[g4 + 2u], i32(round(mv.y * PSC)));
    if (atomicExchange(&stp[gi], sv) != sv) { let c = atomicAdd(&ctr[nlC], 1u); nl[nlO + c] = u32(gi); }
  } }
}

fn gupd(c: u32) {
  let gi = nl[c]; let g4 = gi * 4u;
  let mi = atomicLoad(&gr[g4]); let m = f32(mi) / MSC;
  var v = vec2<f32>(0.0);
  if (m > 1e-6) { v = vec2<f32>(f32(atomicLoad(&gr[g4 + 1u])), f32(atomicLoad(&gr[g4 + 2u]))) / PSC / m; }
  // 고정 입자가 걸친 마디: 빠른 길과 같은 식
  var eN = 0.0; let mf = f32(mi % KQ) / MSC;
  if (mi >= KQ && mf > 1e-3 && pinHeat()) { let dv = v * m / mf - ancR; eN = select(0.0, 0.5 * dot(dv, dv) * max(1.0 - mf / m, 0.0), dot(dv, dv) > PH_V2); }
  atomicStore(&gr[g4 + 3u], bitcast<i32>(eN));
  atomicStore(&gr[g4 + 1u], bitcast<i32>(v.x)); atomicStore(&gr[g4 + 2u], bitcast<i32>(v.y));
}

fn g2p(k: u32) {
  if (!alive(k)) { return; }
  let i = lst[k].x; let o = i * 8u; let mat = ri(st[o + 1u].x);
  let xv = ms[k * 7u + 2u]; let x = xv.xy;
  if (pinned(k)) {
    if (anch(k)) {   // 닻이 받은 운동량(ms[1].zw에 쌓고 anchY가 응력 ÷ 항복으로 바꿔 grow가 읽는다)
      let pb = vec2<i32>(floor(x - 0.5)); let pf = x - vec2<f32>(pb); var gs = vec2<f32>(0.0);
      for (var a = 0; a < 3; a++) { for (var b = 0; b < 3; b++) { let gi = gidx(pb + vec2<i32>(a, b)); if (gi < 0) { continue; } let g4 = gO + u32(gi) * 4u;
        gs += wt(pf, a, b) * vec2<f32>(bitcast<f32>(atomicLoad(&gr[g4 + 1u])), bitcast<f32>(atomicLoad(&gr[g4 + 2u]))); } }
      let c1 = ms[k * 7u + 1u]; ms[k * 7u + 1u] = vec4<f32>(0.0, 0.0, c1.zw + PINW * (gs - xv.zw));
    }
    ms[k * 7u + 2u] = vec4<f32>(x + xv.zw * u.dti, xv.zw); return; }
  let base = vec2<i32>(floor(x - 0.5)); let fx = x - vec2<f32>(base);
  let w0 = 0.5 * (1.5 - fx) * (1.5 - fx); let w1 = 0.75 - (fx - 1.0) * (fx - 1.0); let w2 = 0.5 * (fx - 0.5) * (fx - 0.5);
  var v = vec2<f32>(0.0); var B = vec4<f32>(0.0); var eP = 0.0;
  for (var a = 0; a < 3; a++) { for (var b = 0; b < 3; b++) {
    let n = base + vec2<i32>(a, b); let gi = gidx(n); if (gi < 0) { continue; }
    let wa = select(select(w2.x, w1.x, a == 1), w0.x, a == 0); let wb = select(select(w2.y, w1.y, b == 1), w0.y, b == 0); let w = wa * wb;
    let g4 = gO + u32(gi) * 4u;
    let gv = vec2<f32>(bitcast<f32>(atomicLoad(&gr[g4 + 1u])), bitcast<f32>(atomicLoad(&gr[g4 + 2u])));
    let dp = vec2<f32>(n) - x;
    v += w * gv; B += w * vec4<f32>(gv.x * dp.x, gv.x * dp.y, gv.y * dp.x, gv.y * dp.y);
    eP += w * bitcast<f32>(atomicLoad(&gr[g4 + 3u]));
  } }
  if (eP > 0.0) { let Wp = eP * MT(mat, 0).y * 1e-3 * u.vol; let Qp = st[o + 1u]; st[o + 1u] = vec4<f32>(Qp.x, Qp.y + u.heat * Wp / (3.9 * pmass(mat)), Qp.zw); bandAdd(o, u.heat * Wp / (3.9 * pmass(mat))); if ((u32(u.q2) & 16u) != 0u) { atomicAdd(&ctr[26], u32(Wp * 1000.0 + 0.5)); } }
  let C = B * 4.0;
  var F = mm(vec4<f32>(1.0, 0.0, 0.0, 1.0) + C * u.dti, ms[k * 7u]);
  // 소성: 로그 변형률의 편차 성분이 항복을 넘으면 되돌린다 (von Mises, 2D 평면 변형)
  var s3 = ms[k * 7u + 3u];
  let E = (F.x + F.w) * 0.5; let Fm = (F.x - F.w) * 0.5; let G = (F.z + F.y) * 0.5; let Hh = (F.z - F.y) * 0.5;
  let Qq = sqrt(E * E + Hh * Hh); let Rr = sqrt(Fm * Fm + G * G);
  let s1 = max(Qq + Rr, 1e-3); let s2 = max(Qq - Rr, 1e-3);
  let a1 = atan2(G, Fm); let a2 = atan2(Hh, E); let th = (a2 - a1) * 0.5; let ph = (a2 + a1) * 0.5;
  var l1 = log(s1); var l2 = log(s2);
  let m1 = MT(mat, 1); let ysl = u.ys * m1.x / 0.27;   // 항복(τ/ρ, (칸/초)²)
  let hm = (l1 - l2) * 0.5; let dn = abs(hm) * 1.41421356;   // 편차 크기 ‖ε_dev‖
  let lim = ysl * 0.81649658 / (2.0 * u.mu);
  if (dn > lim && u.mu > 0.0) {
    let dg = dn - lim; let k2 = lim / dn; let mean = (l1 + l2) * 0.5;
    l1 = mean + hm * k2; l2 = mean - hm * k2;
    F = mm(mm(rotm(ph), vec4<f32>(exp(l1), 0.0, 0.0, exp(l2))), rotm(th));
    if (dg > YMIN * 0.01) { atomicStore(&yldW, 1u); }
    s3.z += dg * 0.81649658; if (s3.z > GEP) { s3.w = 1.25; }
    // 소성 일 → 열 (J): τ_y × Δγ × 부피. 강철 한 칸 열용량 3.9 J/K (질량 비례)
    let W = ysl * dg * 0.81649658 * MT(mat, 0).y * 1e-3 * u.vol;
    let Q = st[o + 1u]; st[o + 1u] = vec4<f32>(Q.x, Q.y + u.heat * W / (3.9 * pmass(mat)), Q.zw); bandAdd(o, u.heat * W / (3.9 * pmass(mat)));
  }
  var sp = ms[k * 7u + 5u]; let s4 = ms[k * 7u + 4u]; var hw = s4.zw; let su = support(x, v, &sp, &hw); ms[k * 7u + 5u] = sp; ms[k * 7u + 4u] = vec4<f32>(s4.xy, hw);
  if (freeOn != 0u) { let dj = (su.xy - v) * pmass(mat) * 64.0; atomicAdd(&fsS[0], i32(round(dj.x))); atomicAdd(&fsS[1], i32(round(dj.y))); }
  v = su.xy - (su.xy - ancR) * dmpW;
  if (su.z > 0.0) { let Q = st[o + 1u]; st[o + 1u] = vec4<f32>(Q.x, Q.y + u.heat * su.z * 7.85e-3 * u.vol / 3.9, Q.zw); }
  ms[k * 7u] = F; ms[k * 7u + 1u] = C; ms[k * 7u + 3u] = s3;
  ms[k * 7u + 2u] = vec4<f32>(x + v * u.dti, v);
}

// 깊이 방향 받침 (mpm.rs set_support): 쉼 자리 sp.xy 쪽으로 κ·d 가속, |d|가 w_y를 넘으면 쉼 자리가 따라온다(소성). 돌려주는 값 = (새 속도, 소성 일 (칸/초)² 단위 질량당)
fn support(x: vec2<f32>, v: vec2<f32>, sp: ptr<function, vec4<f32>>, hw: ptr<function, vec2<f32>>) -> vec3<f32> {
  if ((*sp).z <= 0.0) { return vec3<f32>(v, 0.0); }
  // 소성 받침의 한계는 판이 크게 처질수록 커진다 (막 늘어남: 원판 붕괴 하중 P/P0 ≈ 1 + 4/3·(w/t)², Jones). 쌓인 소성 처짐 hw.y, 판 두께 hw.x.
  // 이게 없으면(완전 소성) 한계를 넘은 뒤 판 전체가 같은 힘으로 밀려 맞은 자리보다 훨씬 넓게(닻 고리까지) S자로 굳었다
  let wr = (*hw).y / max((*hw).x, 1.0); let wy = (*sp).w * (1.0 + SUP_HARD * wr);
  // 막이 찢어짐(SUP_TEAR): 쌓인 소성 처짐이 판 두께의 SUP_TEAR배를 넘으면 그 입자의 깊이 받침이 끊긴다 (마개·꽃잎이 밀려 나감).
  // 없으면 처짐에 비례해 굳는 받침이 막대를 끝까지 세워, 300 m/s 막대가 3칸 판에 막혔다
  if (wr > SUP_TEAR) { (*sp).z = 0.0; return vec3<f32>(v, 0.0); }
  let r0 = (*sp).xy + ancM;
  var d = x - r0; let l = length(d); var w = 0.0;
  if (l > wy) { let r = r0 + d * ((l - wy) / l); (*sp) = vec4<f32>(r - ancM, (*sp).zw); w = (*sp).z * wy * (l - wy); (*hw).y += l - wy; d = x - r; }
  // 감쇠(ζ = PLATE_ZETA 기본 0.3, 받침 진동수 기준): 받침 용수철이 끝없이 떨면 판이 잠들지 못해 세부 단계마다 판 계산을 돌렸다 (맞는 프레임 비용 2배). 지운 운동 에너지는 열
  let v1 = v - (*sp).z * d * u.dti;
  let vn = v1 / (1.0 + 2.0 * SUP_ZETA * sqrt((*sp).z) * u.dti);
  return vec3<f32>(vn, w + 0.5 * max(dot(v1, v1) - dot(vn, vn), 0.0));
}

fn gclr(c: u32) { let g4 = nl[c] * 4u; atomicStore(&gr[g4], 0); atomicStore(&gr[g4 + 1u], 0); atomicStore(&gr[g4 + 2u], 0); atomicStore(&gr[g4 + 3u], 0); }

fn anchY(k: u32, start: bool) {
  if (!anch(k) || !alive(k)) { return; }
  if (!start) { let r6 = ms[k * 7u + 6u]; let ys = u.ys * MT(ri(st[lst[k].x * 8u + 1u].x), 1).x / 0.27;
    ms[k * 7u + 6u] = vec4<f32>(r6.xy, length(ms[k * 7u + 1u].zw) * u.vs / max(u.sdt, 1e-9) / max(ys, 1e-6), r6.w); }
  ms[k * 7u + 1u] = vec4<f32>(0.0);
}
// 세부 단계 끝: 옮긴 거리 ÷ 세부 단계 시간을 속도로 적는다. 찢어진 입자는 판에서 뗀다
fn finish(k: u32, go: u32) {
  if (!alive(k) || anch(k)) { return; }
  let i = lst[k].x; let o = i * 8u;
  let xv = ms[k * 7u + 2u]; let x0 = ms[k * 7u + 4u].xy; var s3 = ms[k * 7u + 3u];
  let P = st[o]; let pin = pinned(k);
  var vw = (xv.xy - x0) / max(u.sdt, 1e-6);
  if ((u32(u.q2) & 4096u) != 0u) { vw = xv.zw / u.vs; }   // 실험: 끝 속도를 그대로 phys에 (평균 속도와의 차이가 닻 끌기에서 운동량을 만듦)
  if (pin) { vw = vec2<f32>(0.0); }
  if (s3.z > u.fail && !pin) {
    // 찢어짐: 끝 속도로 떨어져 나간다 (결합은 phys가 그대로 본다)
    let R = st[o + 2u];
    st[o + 2u] = vec4<f32>(0.0, f32(ri(R.y) & ~F_LSM), R.zw); st[o + 7u] = vec4<f32>(P.xy, 0.0, 0.0);
    st[o] = vec4<f32>(P.xy, xv.zw / u.vs);
    jadd(-MT(ri(st[o + 1u].x), 0).y * xv.zw / u.vs);
    ms[k * 7u + 3u] = vec4<f32>(s3.xyz, 2.0); return;
  }
  // 비트 4096: phys에 끝 속도를 주고, phys가 그 속도로 옮겼을 때 판 계산 자리에 닿게 시작 자리를 되짚어 둔다 (평균 속도와 끝 속도가 달라 운동량이 어긋나던 것)
  if ((u32(u.q2) & 4096u) != 0u && !pin) { st[o] = vec4<f32>(xv.xy - vw * u.sdt, vw); } else { st[o] = vec4<f32>(P.xy, vw); }
  // 닻 하중 장부 끝: phys에 넘기는 평균 속도(vw)로 (비트 16384 = 끝 마디 속도: 끌기 중 흐름은 줄지만 맞는 순간 운동량이 1.4배)
  if (!pin) { jadd(-MT(ri(st[o + 1u].x), 0).y * select(vw, xv.zw / u.vs, (u32(u.q2) & 16384u) != 0u)); }
  if (!pin) { dadd(20u, MT(ri(st[o + 1u].x), 0).y * vw); dadd(22u, MT(ri(st[o + 1u].x), 0).y * xv.zw / u.vs); }
  if (go != 0u && !pin && length(xv.xy - ancM - ms[k * 7u + 6u].xy) > DQ) { ms[k * 7u + 6u] = vec4<f32>(xv.xy - ancM, ms[k * 7u + 6u].zw); atomicStore(&mvd, 1u); }
  let S = st[o + 7u]; if (!pin) { st[o + 7u] = vec4<f32>(S.xy, 0.0, 0.0); }
  ms[k * 7u + 3u] = vec4<f32>(vw, s3.zw);
  // 수치 소산(실험, 131072): 시작 에너지 − 끝 에너지(운동·탄성·열)를 열로. 고정 판 열 비율은 끔에 가까워지지만(강철막대 400 0.31→0.41)
  // 핀 없는 상자에선 phys가 판에 넘긴 남는 운동까지 열이 되어 열+운동이 처음 운동 에너지를 넘었다(납 350 +27%, 권총 1.7배). 고정 마디에서 사라진 몫만 따로 세야 함
  { let r6 = ms[k * 7u + 6u]; var D = 0.0; let Qn = st[o + 1u];
    if (!pin && ((u32(u.q2) & 131072u) != 0u || (u32(u.q2) & 2097152u) == 0u) && r6.w != 0.0) { D = r6.w - penergy(xv.zw, ms[k * 7u], Qn.y, ri(Qn.x)); }
    ms[k * 7u + 6u] = vec4<f32>(r6.xyz, D);
    // 시험(비트 1048576): 판 계산 한 세부 단계의 에너지 장부(시작 − 끝, 열 포함) 합을 ctr[31]에 J로 쌓는다. 음수면 판 계산이 에너지를 만든 것
    if ((u32(u.q2) & 1048576u) != 0u && !pin && r6.w != 0.0) { atomicAdd(&ctr[31], bitcast<u32>(i32(round(r6.w - penergy(xv.zw, ms[k * 7u], Qn.y, ri(Qn.x)))))); }
    if ((u32(u.q2) & 16u) != 0u && !pin) { atomicAdd(&ctr[27], u32(max(penergy(vec2<f32>(0.0), ms[k * 7u], 0.0, ri(Qn.x)), 0.0) * 1000.0)); atomicAdd(&ctr[28], u32(max(penergy(xv.zw, vec4<f32>(1.0, 0.0, 0.0, 1.0), 0.0, ri(Qn.x)), 0.0) * 1000.0)); }
    if (D != 0.0) { atomicAdd(&ancD[0], i32(round(D * 64.0))); if (D > 0.0) { atomicAdd(&ancD[1], i32(round(D * 64.0))); } else { atomicAdd(&ancD[2], i32(round(D * 64.0))); } } }
}
// 수치 소산 열 나누기: 덩어리 전체에서 사라진 에너지(ΣD > 0)를 에너지를 잃은 입자(D > 0)에 잃은 만큼씩 열로
fn dissip(k: u32) {
  if (!alive(k) || anch(k) || pinned(k)) { return; }
  let Dt = f32(atomicLoad(&ancD[0])) / 64.0; let Dp = f32(atomicLoad(&ancD[1])) / 64.0; let D = ms[k * 7u + 6u].w;
  // 장부 맞춤(비트 2097152 끔): 판 계산 한 세부 단계가 에너지를 만들었으면(시작 − 끝 합 < 0, 끝에 열 포함) 그만큼 열을 되돌린다.
  // 에너지를 얻은 입자(D < 0)에서 얻은 만큼씩. 고정 마디 열은 마디 속도로 세는데 그 속도에 응력으로 생긴 몫이 섞여, 변형 에너지는 그대로 남은 채
  // 열이 또 생겼다(텅스텐 400 → 고정 33 cm에서 판 계산이 2프레임에 약 12 kJ, 판 쪽 충격량을 다 주면 31 kJ를 만듦)
  if ((u32(u.q2) & 131072u) == 0u) {
    let Dn = f32(atomicLoad(&ancD[2])) / 64.0;
    if (Dt >= 0.0 || Dn >= 0.0 || D >= 0.0 || u.heat <= 0.0 || (u32(u.q2) & 2097152u) != 0u) { return; }
    let i = lst[k].x; let o = i * 8u; let Q = st[o + 1u]; let W = Dt * D / Dn;   // 음수: 되돌릴 열
    let pm = pmass(ri(Q.x)); let Tn = max(Q.y + u.heat * W / (3.9 * pm), min(Q.y, AMB));
    if ((u32(u.q2) & 1048576u) != 0u) { atomicAdd(&ctr[31], bitcast<u32>(i32(round((Q.y - Tn) * 3.9 * pm / u.heat)))); }
    st[o + 1u] = vec4<f32>(Q.x, Tn, Q.zw); return;
  }
  if (Dt <= 0.0 || Dp <= 0.0 || D <= 0.0 || u.heat <= 0.0) { return; }
  let i = lst[k].x; let o = i * 8u; let Q = st[o + 1u]; let W = Dt * D / Dp;
  if ((u32(u.q2) & 16u) != 0u) { atomicAdd(&ctr[26], u32(W * 1000.0 + 0.5)); }
  st[o + 1u] = vec4<f32>(Q.x, Q.y + u.heat * W / (3.9 * pmass(ri(Q.x))), Q.zw);
}

fn sleepK(k: u32, snap: bool, hitSeen: bool) {
  let x = ms[k * 7u + 2u];
  if ((lst[k].y & FB) != 0u && !anch(k) && hitSeen) { if (!pinned(k) && freeOn == 0u) { jadd(-MT(ri(st[lst[k].x * 8u + 1u].x), 0).y * x.zw / u.vs); } ms[k * 7u + 2u] = select(vec4<f32>(x.xy, 0.0, 0.0), vec4<f32>(x.xy + x.zw / u.vs * u.sdt, x.zw), freeOn != 0u && !pinned(k)); ms[k * 7u + 3u] = vec4<f32>(0.0, 0.0, 0.0, 3.0); return; } if (snap) { ms[k * 7u + 6u] = vec4<f32>(x.xy - ancM, ms[k * 7u + 6u].zw); }
  if (freeOn != 0u && !pinned(k)) { ms[k * 7u + 2u] = vec4<f32>(x.xy + x.zw / u.vs * u.sdt, x.zw); return; }
  ms[k * 7u + 2u] = vec4<f32>(select(x.xy, ms[k * 7u + 6u].xy + ancM, !pinned(k)), select(vec2<f32>(0.0), ancV, !pinned(k)));
}
fn ancSum(k: u32) {
  if (anch(k) && ms[k * 7u + 3u].w > 0.5 && ms[k * 7u + 3u].w < 1.5) {
    let dd = st[lst[k].x * 8u].xy - ms[k * 7u + 5u].xy; atomicAdd(&ancS[0], i32(round(dd.x * 1024.0))); atomicAdd(&ancS[1], i32(round(dd.y * 1024.0))); atomicAdd(&ancS[2], 1);
    let va = ms[k * 7u + 2u].zw; atomicAdd(&ancS[3], i32(round(va.x * 1024.0))); atomicAdd(&ancS[4], i32(round(va.y * 1024.0)));
    if ((lst[k].y & JB) != 0u) { atomicStore(&jbF, 1u); }
    let vr = st[lst[k].x * 8u].zw * u.vs; atomicAdd(&ancS[5], i32(round(vr.x * 1024.0))); atomicAdd(&ancS[6], i32(round(vr.y * 1024.0))); } }
@compute @workgroup_size(256)
fn step(@builtin(local_invocation_index) t: u32) {
  if (t == 0u) { nActW = atomicLoad(&al[0]); atomicStore(&ctr[MS], 0u); atomicStore(&ctr[MW], 0u); }
  let nAct = workgroupUniformLoad(&nActW); if (nAct == 0u) { return; }
  if (t == 0u) { awake = 0u; strongW = 0u; atomicStore(&mvd, 0u); atomicStore(&yldW, 0u); dmpW = 0.0; }
  workgroupBarrier();
  if (t < 3u) { atomicStore(&ancJ[t], 0); }
  if (t == 0u) { alocF = 0u; }
  if (t == 2u) { atomicStore(&ancD[2], 0); }
  if (t < 2u) { atomicStore(&ancD[t], 0); if ((u32(u.q2) & 16u) != 0u) { atomicStore(&ctr[27u + t], 0u); } }
  if (t < 7u) { atomicStore(&ancS[t], 0); }
  if (t == 0u) { atomicStore(&jbF, 0u); atomicStore(&ancO, 0u); }
  workgroupBarrier();
  // begin과 닻 합을 한 고리로 (같은 k만 읽고 써서 그 사이 장벽이 필요 없다): 한 묶음으로 도는 판 계산의 세부 단계마다 고정 비용 줄이기. MPM_DBGB 비트 67108864면 예전
  let fuse = (u32(u.q2) & 67108864u) == 0u;
  for (var q = t; q < nAct; q += NT) { let k = act(q); begin(k); if (fuse) { ancSum(k); } }
  storageBarrier(); workgroupBarrier();
  if (!fuse) { for (var q = t; q < nAct; q += NT) { let k = act(q); ancSum(k); } }
  workgroupBarrier();
  if (t == 0u) { let c = f32(max(atomicLoad(&ancS[2]), 1)); ancM = vec2<f32>(f32(atomicLoad(&ancS[0])), f32(atomicLoad(&ancS[1]))) / 1024.0 / c; ancV = vec2<f32>(f32(atomicLoad(&ancS[3])), f32(atomicLoad(&ancS[4]))) / 1024.0 / c; ancR = vec2<f32>(f32(atomicLoad(&ancS[5])), f32(atomicLoad(&ancS[6]))) / 1024.0 / c; }
  workgroupBarrier();
  // 자유 판(닻 0개): 받침이 세상에 고정이면 핀 없는 판을 제자리에 붙들어 맞은 운동량이 사라졌다(판이 안 밀림). 쉼 자리를 판 평균 벗어남만큼 옮긴다 (FREE_SUP_OLD 비트 8388608이면 예전)
  if (t == 0u) { freeOn = select(0u, 1u, atomicLoad(&ancS[2]) == 0 && (u32(u.q2) & 8388608u) == 0u); freeV = vec2<f32>(0.0); }
  workgroupBarrier();
  if (workgroupUniformLoad(&freeOn) != 0u) {
    if (t < 7u) { atomicStore(&ancS[t], 0); }
    if (t < 3u) { atomicStore(&fsS[t], 0); }
    workgroupBarrier();
    for (var q = t; q < nAct; q += NT) { let k = act(q); if (alive(k) && pinned(k)) { atomicStore(&fsS[2], -(1 << 30)); } if (alive(k) && !anch(k) && !pinned(k)) { atomicAdd(&fsS[2], i32(round(pmass(ri(st[lst[k].x * 8u + 1u].x)) * 64.0))); } }
    for (var q = t; q < nAct; q += NT) { let k = act(q); if (alive(k) && !anch(k) && !pinned(k)) {
      let dd = ms[k * 7u + 2u].xy - ms[k * 7u + 5u].xy; let vv = ms[k * 7u + 2u].zw;
      atomicAdd(&ancS[0], i32(round(dd.x * 1024.0))); atomicAdd(&ancS[1], i32(round(dd.y * 1024.0))); atomicAdd(&ancS[2], 1);
      atomicAdd(&ancS[3], i32(round(vv.x * 64.0))); atomicAdd(&ancS[4], i32(round(vv.y * 64.0))); } }
    workgroupBarrier();
    if (t == 0u) { let c = atomicLoad(&ancS[2]); if (c > 0 && atomicLoad(&fsS[2]) > 0) { let cf = f32(c); ancM = vec2<f32>(f32(atomicLoad(&ancS[0])), f32(atomicLoad(&ancS[1]))) / 1024.0 / cf; freeV = vec2<f32>(f32(atomicLoad(&ancS[3])), f32(atomicLoad(&ancS[4]))) / 64.0 / cf; } else { freeOn = 0u; } }
  }
  workgroupBarrier();
  // 다음 세부 단계에 들어올 입자가 쓸 차체 옮김 (한 단계 앞으로 내다본 값)
  if (t == 0u) { let vb = select(ancR, freeV, freeOn != 0u); let mb = ancM + vb / u.vs * u.sdt; atomicStore(&ctr[60], bitcast<u32>(mb.x)); atomicStore(&ctr[61], bitcast<u32>(mb.y)); }
  if ((u32(u.q2) & 2048u) != 0u) {
    for (var q = t; q < nAct; q += NT) { let k = act(q); if (anch(k) && ms[k * 7u + 3u].w > 0.5 && ms[k * 7u + 3u].w < 1.5 && !pinned_i(lst[k].x)) {
      if (length(ms[k * 7u + 2u].zw - ancV) > 0.2 * length(ancV) + 2.0 * u.q1) { atomicAdd(&ancO, 1u); } } }
    workgroupBarrier();
    if (t == 0u && f32(atomicLoad(&ancO)) * 10.0 > f32(max(atomicLoad(&ancS[2]), 1))) { ancV = vec2<f32>(0.0); if ((u32(u.q2) & 16u) != 0u) { atomicAdd(&ctr[29], 1u); } }
    workgroupBarrier();
  }
  // 판이 모두 가만히 있고 아무것도 안 닿았으면 이번 세부 단계는 풀지 않고 멈춰 둔다 (중력은 판이 버틴다고 보고 버림)
  // 시험(비트 16777216): 자유 판은 평균 속도가 깨움 기준(q1)보다 빠르면 안 잠든다 (기본은 잠들며 속도 그대로 강체로 되돌림, 아래)
  // 큰 충격은 잠든 판만 깨운다 (깨어 있는 동안의 맞닿은 떨림은 옮긴 거리로만 본다). 새 판 입자는 늘 깨운다 (strongW = 2)
  if (t == 0u) { if (strongW != 0u) { atomicStore(&ctr[30], 0u); } else { atomicAdd(&ctr[30], 1u); } }
  if (t == 0u) { if (strongW == 2u) { atomicAdd(&ctr[58], 1u); } if (strongW == 1u && (atomicLoad(&ctr[5]) >= QN || atomicLoad(&ctr[40]) >= dmpz())) { atomicAdd(&ctr[59], 1u); } }
  if (t == 0u && strongW == 1u) { atomicStore(&ctr[15], 1u); }
  if (t == 0u && strongW > 1u) { atomicStore(&ctr[15], 0u); }
  if (t == 0u) { let q = atomicLoad(&ctr[5]); if (strongW > 1u || (strongW != 0u && q >= QN)) { atomicStore(&ctr[5], 0u); } else if (q >= QN && !(freeOn != 0u && length(freeV) > u.q1 && (u32(u.q2) & 16777216u) != 0u)) { awake = 0u; } }
  if (t == 0u && (strongW == 2u || (strongW != 0u && atomicLoad(&ctr[40]) >= dmpz()))) { atomicStore(&ctr[40], 0u); }
  if (t == 0u && freeOn == 0u && atomicLoad(&ctr[40]) >= dmpz()) { awake = 0u; }
  if (t == 0u && freeOn == 0u && atomicLoad(&ctr[40]) >= DMPN) { dmpW = min(DAMP * u.dti, 0.5); }
  let go = workgroupUniformLoad(&awake);
  if (t == 0u && go == 0u && (u32(u.q2) & 16u) != 0u) { atomicAdd(&ctr[6], 1u); }
  let iters = select(0u, u.iters, go != 0u);
  // 잠든 판은 잠든 자리에 둔다 (phys가 옮긴 중력 몫 등은 끝 속도로 되돌림: 잠든 채 판이 조금씩 처지던 것)
  // 자유 판(FB, 닻 없음)이 움직이며 잠들면(받침 자리가 판과 같이 가서 날아가는 판도 '안 옮겨 감'으로 잠듦) 지금 속도 그대로 강체로 되돌린다.
  // 예전엔 되돌릴 때 속도를 0으로 두고(옮긴 거리 0 → phys에 넘기는 속도 0), 큰 충격을 못 본 채 잠들면 쉼 자리에 붙들려 실시간(DT=1)에서 맞은 운동량이 거의 다 사라졌다
  // (납 350 → 6칸 자유 판 12095 → −48). 잠든 자유 판도 쉼 자리(ms6 + 받침 기준 평균 벗어남)로 끌지 않고 지금 속도로 간다: 잠든 자리와 받침 자리가 어긋난 만큼을
  // 세부 단계마다 '되돌림 속도'(어긋남 ÷ 세부 단계 시간)로 넘겨 판이 한 프레임에 33칸 튀어 벽에 부딪혔다
  // 막 잠드는 세부 단계에는 잠든 자리를 지금 자리로 (예전 자리로 끌어당기면 최대 DQ칸을 한 세부 단계에 옮기는 속도가 생겨 에너지가 생겼다)
  let snap = go == 0u && atomicLoad(&ctr[12]) != 0u;
  for (var h = t; h < HN; h += NT) { atomicStore(&hsh[h], 0u); } if (t == 0u) { atomicStore(&tcnt, 0u); atomicStore(&tnew, 0u); }
  storageBarrier(); workgroupBarrier();
  if (t == 0u) { atomicStore(&ctr[12], go); }
  let hitSeen = atomicLoad(&ctr[15]) != 0u || (freeOn != 0u && length(freeV) > u.q1);
  // 잠든 세부 단계: 잠든 자리 고리 바로 뒤에 같은 k의 끝내기(finish)를 붙인다 (fuse, 고리 하나 덜기)
  if (go == 0u) { for (var q = t; q < nAct; q += NT) { let k = act(q); if (alive(k)) { sleepK(k, snap, hitSeen); } if (fuse) { finish(k, 0u); } } }
  if (!fuse) { storageBarrier(); workgroupBarrier(); }   // 잠든 판 자리 고리와 창 크기 고리도 같은 k라 장벽 없이 (fuse)
  // 잠든 세부 단계(iters 0)는 창을 안 쓰니 창 크기 고리를 건너뛴다 (fuse일 때만, 판 계산 고정 비용)
  let needWin = iters > 0u || !fuse;
  if (needWin) { for (var q = t; q < nAct; q += NT) { let k = act(q); if (alive(k)) { tputs(ms[k * 7u + 2u].xy); } } }
  workgroupBarrier();
  if (needWin) { tassign(t); }
  workgroupBarrier();
  if (t == 0u && !needWin) { fit = 0u; }
  if (t == 0u && needWin) {
    let nt = atomicLoad(&tcnt); atomicStore(&tnew, 0u);
    // 타일 여유 TR개는 이번 세부 단계에 판이 옮겨 가며 새로 쓸 몫
    fit = select(0u, 1u, nAct <= NT * PPT && !(nAct > BIGN && (u32(u.q3) & 2u) != 0u && freeOn == 0u) && (u32(u.q3) & 1u) == 0u && nt > 0u && nt + TR <= TM);
    atomicStore(&al[1], select(0u, 1u, LIMIT && (nAct + 96u > NT * PPT || nt + 2u * TR > TM)));
    if ((u32(u.q2) & 16u) != 0u) { atomicMax(&ctr[62], nt); }
  }
  let fast = workgroupUniformLoad(&fit);
  if (t == 0u && iters > 0u) { atomicAdd(&ctr[select(3u, 2u, fast != 0u)], 1u); atomicAdd(&ctr[4u], iters);  }
  if (fast != 0u && iters > 0u) {
    if (t == 0u && nAct > BIGN && freeOn == 0u) { atomicStore(&ctr[MW], nAct); }
    var rF: array<vec4<f32>, PPT>; var rC: array<vec4<f32>, PPT>; var rX: array<vec4<f32>, PPT>; var rE: array<f32, PPT>;
    var rS: array<vec4<f32>, PPT>; var rW: array<vec2<f32>, PPT>; var rM: array<f32, PPT>; var rY: array<f32, PPT>; var rP: array<bool, PPT>; var rA: array<bool, PPT>; var rH: array<f32, PPT>; var rHs: array<f32, PPT>; var rJ: array<vec2<f32>, PPT>; var rK: array<u32, PPT>; var rL: array<vec2<f32>, PPT>;
    var rB: array<vec2<i32>, PPT>; var rT: array<vec4<u32>, PPT>; var rN: array<bool, PPT>; var rV: array<bool, PPT>;   // 걸친 타일의 왼쪽 아래 번호·자리 넷·다시 찾아야 하나·다 있나
    for (var j = 0u; j < PPT; j++) {
      let qk = t + j * NT; let k = act(min(qk, nAct - 1u)); rK[j] = k; rL[j] = vec2<f32>(0.0); rA[j] = qk < nAct && alive(k); rN[j] = rA[j]; rV[j] = false; rH[j] = 0.0; rHs[j] = 0.0; rJ[j] = vec2<f32>(0.0);
      if (rA[j]) {
        let i = lst[k].x; let mat = ri(st[i * 8u + 1u].x);
        rF[j] = ms[k * 7u]; rS[j] = ms[k * 7u + 5u]; rW[j] = ms[k * 7u + 4u].zw; rC[j] = ms[k * 7u + 1u]; rX[j] = ms[k * 7u + 2u]; rE[j] = ms[k * 7u + 3u].z;
        rM[j] = pmass(mat); rY[j] = u.ys * MT(mat, 1).x / 0.27; rP[j] = pinned(k);
      }
    }
    workgroupBarrier();
    for (var it = 0u; it < iters; it++) {
      if (workgroupUniformLoad(&freeOn) != 0u) { if (t == 0u) { ancM += freeV * u.dti; } workgroupBarrier(); }
      if (t == 0u) { atomicStore(&tnew, 0u); }
      for (var j = 0u; j < PPT; j++) { if (rA[j]) {
        if (rN[j]) { let b0 = vec2<i32>(floor(rX[j].xy - 0.5)); let p = b0 >> vec2<u32>(2u); let q = (b0 + 2) >> vec2<u32>(2u); rB[j] = p; rN[j] = false;
          let s0 = tget(p); let s1 = tget(vec2<i32>(q.x, p.y)); let s2 = tget(vec2<i32>(p.x, q.y)); let s3 = tget(q); rT[j] = vec4<u32>(s0, s1, s2, s3); rV[j] = max(max(s0, s1), max(s2, s3)) < TM; }
        let x = rX[j].xy; let v = rX[j].zw; let pin = rP[j];
        if (!rV[j]) { continue; }
        var aff = rC[j] - kstress(rF[j]) * (4.0 * u.dti); var mp = rM[j];
        if (pin) { aff = vec4<f32>(0.0); mp *= PINW; }
        let vv = v;   // 고정 입자: begin이 정한 속도(핀 0, 닻은 강체 속도)
        let base = vec2<i32>(floor(x - 0.5)); let fx = x - vec2<f32>(base);
        for (var a = 0; a < 3; a++) { for (var b = 0; b < 3; b++) {
          let l = base + vec2<i32>(a, b); let tl = (l >> vec2<u32>(2u)) - rB[j]; let li = rT[j][u32(tl.y * 2 + tl.x)] * 16u + u32((l.y & 3) * 4 + (l.x & 3));
          let w = wt(fx, a, b); let dp = vec2<f32>(base + vec2<i32>(a, b)) - x;
          var mv = w * mp * (vv + vec2<f32>(aff.x * dp.x + aff.y * dp.y, aff.z * dp.x + aff.w * dp.y)); if (pin) { mv = pinMv(w, mp, vv); }
          atomicAdd(&sgm[li], select(i32(round(w * mp * MSC)), i32(round(w * mp * MSC / f32(KQ))) * KQ, pin));
          atomicAdd(&sgx[li], i32(round(mv.x * PSC))); atomicAdd(&sgy[li], i32(round(mv.y * PSC)));
        } }
      } }
      workgroupBarrier();
      let nw = min(atomicLoad(&tcnt), TM) * 16u;
      for (var c = t; c < nw; c += NT) {
        let mi = atomicLoad(&sgm[c]); let m = f32(mi) / MSC; var v = vec2<f32>(0.0);
        if (m > 1e-6) { v = vec2<f32>(f32(atomicLoad(&sgx[c])), f32(atomicLoad(&sgy[c]))) / PSC / m; }
        // 고정 입자가 걸친 마디: 움직이는 몫(나머지)의 운동량을 무거운 고정 질량이 받아 멈춘다. 사라진 운동 에너지의 움직이는 질량당 몫을 sgm에 (g2p가 열로)
        var eN = 0.0; let mf = f32(mi % KQ) / MSC;
        if (mi >= KQ && mf > 1e-3 && pinHeat()) { let dv = v * m / mf - ancR; eN = select(0.0, 0.5 * dot(dv, dv) * max(1.0 - mf / m, 0.0), dot(dv, dv) > PH_V2); }
        atomicStore(&sgx[c], bitcast<i32>(v.x)); atomicStore(&sgy[c], bitcast<i32>(v.y)); atomicStore(&sgm[c], bitcast<i32>(eN));
      }
      workgroupBarrier();
      for (var j = 0u; j < PPT; j++) { if (rA[j]) {
        let x = rX[j].xy;
        if (rP[j]) {
          // ALOC: 고정 입자가 받은 운동량 = 고정 질량(rM·PINW) × 걸친 마디 속도 (무거운 질량이 마디를 거의 멈추며 가져간 몫)
          { let k = rK[j]; if (anch(k) && rV[j]) {
            let base = vec2<i32>(floor(x - 0.5)); let fx = x - vec2<f32>(base); var gs = vec2<f32>(0.0);
            for (var a = 0; a < 3; a++) { for (var b = 0; b < 3; b++) {
              let l = base + vec2<i32>(a, b); let tl = (l >> vec2<u32>(2u)) - rB[j]; let li = rT[j][u32(tl.y * 2 + tl.x)] * 16u + u32((l.y & 3) * 4 + (l.x & 3));
              gs += wt(fx, a, b) * vec2<f32>(bitcast<f32>(atomicLoad(&sgx[li])), bitcast<f32>(atomicLoad(&sgy[li])));
            } }
            rL[j] += PINW * (gs - rX[j].zw); if (aloc() && !pinned_i(lst[k].x) && ancJon(k)) { rJ[j] += 7.85 * rM[j] * PINW * (gs - rX[j].zw) / u.vs; }
          } }
          rX[j] = vec4<f32>(x + rX[j].zw * u.dti, rX[j].zw); rC[j] = vec4<f32>(0.0); continue; }
        if (!rV[j]) { rX[j] = vec4<f32>(x + rX[j].zw * u.dti, rX[j].zw); rC[j] = vec4<f32>(0.0); continue; }
        let base = vec2<i32>(floor(x - 0.5)); let fx = x - vec2<f32>(base);
        var v = vec2<f32>(0.0); var B = vec4<f32>(0.0);
        for (var a = 0; a < 3; a++) { for (var b = 0; b < 3; b++) {
          let l = base + vec2<i32>(a, b); let tl = (l >> vec2<u32>(2u)) - rB[j]; let li = rT[j][u32(tl.y * 2 + tl.x)] * 16u + u32((l.y & 3) * 4 + (l.x & 3));
          let w = wt(fx, a, b); let dp = vec2<f32>(base + vec2<i32>(a, b)) - x;
          let gv = vec2<f32>(bitcast<f32>(atomicLoad(&sgx[li])), bitcast<f32>(atomicLoad(&sgy[li])));
          v += w * gv; B += w * vec4<f32>(gv.x * dp.x, gv.x * dp.y, gv.y * dp.x, gv.y * dp.y);
          if (!rP[j]) { let eh = w * bitcast<f32>(atomicLoad(&sgm[li])) * rM[j] * 7.85e-3 * u.vol; rH[j] += eh; rHs[j] += eh; }
        } }
        let C = B * 4.0;
        var F = mm(vec4<f32>(1.0, 0.0, 0.0, 1.0) + C * u.dti, rF[j]);
        let pf = plastic(F, rY[j]);
        if (pf.dg > 0.0) { rE[j] += pf.dg; rH[j] += rY[j] * pf.dg * rM[j] * 7.85e-3 * u.vol; F = pf.F; }
        var sp = rS[j]; var hw = rW[j]; let su = support(x, v, &sp, &hw); rS[j] = sp; rW[j] = hw;
        if (freeOn != 0u) { let dj = (su.xy - v) * rM[j] * 64.0; atomicAdd(&fsS[0], i32(round(dj.x))); atomicAdd(&fsS[1], i32(round(dj.y))); }
        v = su.xy - (su.xy - ancR) * dmpW; rH[j] += su.z * rM[j] * 7.85e-3 * u.vol; rHs[j] += su.z * rM[j] * 7.85e-3 * u.vol;
        rF[j] = F; rC[j] = C; rX[j] = vec4<f32>(x + v * u.dti, v);
      } }
      workgroupBarrier();
      if (workgroupUniformLoad(&freeOn) != 0u) {
        let dlt = vec2<f32>(f32(atomicLoad(&fsS[0])), f32(atomicLoad(&fsS[1]))) / 64.0 / max(f32(atomicLoad(&fsS[2])) / 64.0, 1e-6);
        for (var j = 0u; j < PPT; j++) { if (rA[j] && !rP[j]) { rX[j] = vec4<f32>(rX[j].xy - dlt * u.dti, rX[j].zw - dlt); } }
        workgroupBarrier(); if (t == 0u) { atomicStore(&fsS[0], 0); atomicStore(&fsS[1], 0); } workgroupBarrier();
      }
      for (var c = t; c < nw; c += NT) { atomicStore(&sgm[c], 0); atomicStore(&sgx[c], 0); atomicStore(&sgy[c], 0); }
      // 옮겨 가서 걸친 타일이 바뀐 입자: 없던 타일이면 새로 만든다
      for (var j = 0u; j < PPT; j++) { if (rA[j]) { let b0 = vec2<i32>(floor(rX[j].xy - 0.5)); let p = b0 >> vec2<u32>(2u); let q = (b0 + 2) >> vec2<u32>(2u);
        if (!rV[j] || any(p != rB[j]) || rT[j].x == rT[j].y && q.x != p.x || rT[j].x == rT[j].z && q.y != p.y) { rN[j] = true; tputs(rX[j].xy); } } }
      workgroupBarrier();
      if (atomicLoad(&tnew) != 0u) { tassign(t); }
      workgroupBarrier();
    }
    for (var j = 0u; j < PPT; j++) { if (rA[j]) {
      let k = rK[j]; let i = lst[k].x; let o = i * 8u;
      // 닻이 이번 세부 단계에 받은 평균 응력 ÷ 항복 응력 (한 칸 면으로 당기거나 미는 가속 = 응력 ÷ 밀도). grow가 읽는다
      if (rP[j] && anch(k)) { let r6 = ms[k * 7u + 6u]; ms[k * 7u + 6u] = vec4<f32>(r6.xy, length(rL[j]) * u.vs / max(u.sdt, 1e-9) / max(rY[j], 1e-6), r6.w); }
      if (!rP[j] && rE[j] > ms[k * 7u + 3u].z + YMIN) { atomicStore(&yldW, 1u); }
      ms[k * 7u] = rF[j]; ms[k * 7u + 5u] = rS[j]; let s4 = ms[k * 7u + 4u]; ms[k * 7u + 4u] = vec4<f32>(s4.xy, rW[j]); ms[k * 7u + 1u] = select(rC[j], vec4<f32>(rJ[j], 0.0, 0.0), rP[j] && aloc()); ms[k * 7u + 2u] = rX[j]; let s3 = ms[k * 7u + 3u]; ms[k * 7u + 3u] = vec4<f32>(s3.xy, rE[j], select(1.0, 1.25, !rP[j] && rE[j] > s3.z && rE[j] > GEP));
      if ((u32(u.q2) & 16u) != 0u) { atomicAdd(&ctr[13], u32(rHs[j] * 1000.0 + 0.5)); atomicAdd(&ctr[14], u32((rH[j] - rHs[j]) * 1000.0 + 0.5)); }
      if (rH[j] > 0.0) { let Q = st[o + 1u]; st[o + 1u] = vec4<f32>(Q.x, Q.y + u.heat * rH[j] / (3.9 * rM[j]), Q.zw); bandAdd(o, u.heat * rH[j] / (3.9 * rM[j])); }
    } }
    storageBarrier(); workgroupBarrier();
    if (t == 0u) { alocF = select(0u, 1u, aloc()); }
    for (var q = t; q < nAct; q += NT) { let k = act(q); finish(k, go); }
    storageBarrier(); workgroupBarrier();
    for (var q = t; q < nAct; q += NT) { let k = act(q); dissip(k); if (fuse) { ancCnt(k); } }
    quiet(t, go, fuse, nAct);
    return;
  }
  // 마디 표시: 세부 단계마다 이어지는 수 (ctr[1])에서 작은 단계마다 하나씩
  let sb = atomicLoad(&ctr[1]);
  storageBarrier(); workgroupBarrier();
  if (t == 0u) { atomicStore(&ctr[1], sb + u.iters + 1u); }
  if (iters > 0u) { for (var q = t; q < nAct; q += NT) { anchY(act(q), true); let kq = act(q); if (alive(kq)) { ms[kq * 7u + 3u].w = 1.0; } } storageBarrier(); workgroupBarrier(); }
  // 창이 커서 전역 길이면 묶음 하나로는 그래픽카드 대부분이 논다(1100개에 작은 단계당 약 0.12 ms). 엔진이 여러 묶음 패스를 기록해 뒀으면(q3 비트 2) 상태만 적고 넘긴다
  if (iters > 0u && workgroupUniformLoad(&freeOn) == 0u) {
    if (t == 0u) { atomicStore(&ctr[MW], nAct); }
    if ((u32(u.q3) & 2u) != 0u) {
      if (t == 0u) { msave(); atomicStore(&ctr[MS], nAct); }
      return;
    }
  }
  for (var it = 0u; it < iters; it++) {
    if (workgroupUniformLoad(&freeOn) != 0u) { if (t == 0u) { ancM += freeV * u.dti; } workgroupBarrier(); }
    for (var q = t; q < nAct; q += NT) { let k = act(q); p2g(k, sb + it + 1u); }
    storageBarrier(); workgroupBarrier();
    let nn = atomicLoad(&ctr[0]);
    for (var c = t; c < nn; c += NT) { gupd(c); }
    storageBarrier(); workgroupBarrier();
    for (var q = t; q < nAct; q += NT) { let k = act(q); g2p(k); }
    storageBarrier(); workgroupBarrier();
    if (workgroupUniformLoad(&freeOn) != 0u) {
      let dlt = vec2<f32>(f32(atomicLoad(&fsS[0])), f32(atomicLoad(&fsS[1]))) / 64.0 / max(f32(atomicLoad(&fsS[2])) / 64.0, 1e-6);
      for (var q = t; q < nAct; q += NT) { let k = act(q); if (alive(k) && !pinned(k)) { let xv = ms[k * 7u + 2u]; ms[k * 7u + 2u] = vec4<f32>(xv.xy - dlt * u.dti, xv.zw - dlt); } }
      storageBarrier(); workgroupBarrier(); if (t == 0u) { atomicStore(&fsS[0], 0); atomicStore(&fsS[1], 0); } workgroupBarrier();
    }
    for (var c = t; c < nn; c += NT) { gclr(c); }
    storageBarrier(); workgroupBarrier();
    if (t == 0u) { atomicStore(&ctr[0], 0u); }
    storageBarrier(); workgroupBarrier();
  }
  if (iters > 0u) { for (var q = t; q < nAct; q += NT) { anchY(act(q), false); } storageBarrier(); workgroupBarrier(); }
  if (go != 0u || !fuse) { for (var q = t; q < nAct; q += NT) { let k = act(q); finish(k, go); } }
  storageBarrier(); workgroupBarrier();
  for (var q = t; q < nAct; q += NT) { let k = act(q); dissip(k); if (fuse) { ancCnt(k); } }
  quiet(t, go, fuse, nAct);
}
// ---- 여러 묶음 길: step(준비) → mP0 → [mG, mGP]… → mG → mE → stepB(끝내기). 식은 한 묶음 전역 길과 같고 나눠 도는 것만 다르다.
// 옮긴 마디 속도는 gr 뒤쪽 절반에 두고 앞쪽은 그 자리에서 비운다: 한 패스에서 지난 속도를 읽으며(g2p) 다음 질량을 쌓을(p2g) 수 있어 작은 단계마다 패스 2번
const MS: u32 = 41u;   // ctr: 여러 묶음으로 돌 입자 수 (0이면 패스들이 바로 끝남)
const ML: u32 = 48u;   // ctr: 마디 목록 둘(짝·홀 작은 단계)의 수
const MY: u32 = 50u;   // ctr: 이번 세부 단계에 영구 변형이 있었나
const MW: u32 = 57u;   // ctr: 전역 길로 깨어 있는 입자 수 (엔진이 읽어 패스를 기록할지 정한다)
const MSV: u32 = 0xffffffffu;
fn cf(i: u32, v: f32) { atomicStore(&ctr[i], bitcast<u32>(v)); }
fn cg(i: u32) -> f32 { return bitcast<f32>(atomicLoad(&ctr[i])); }
fn msave() {
  cf(42u, ancR.x); cf(43u, ancR.y); cf(44u, ancM.x); cf(45u, ancM.y); cf(46u, dmpW); atomicStore(&ctr[47], atomicLoad(&jbF));
  atomicStore(&ctr[ML], 0u); atomicStore(&ctr[ML + 1u], 0u); atomicStore(&ctr[MY], atomicLoad(&yldW));
  for (var j = 0u; j < 3u; j++) { atomicStore(&ctr[51u + j], bitcast<u32>(atomicLoad(&ancJ[j]))); }
}
fn mload(t: u32) { if (t == 0u) { ancR = vec2<f32>(cg(42u), cg(43u)); ancM = vec2<f32>(cg(44u), cg(45u)); dmpW = cg(46u); atomicStore(&jbF, atomicLoad(&ctr[47])); } workgroupBarrier(); }
fn myld(t: u32) { workgroupBarrier(); if (t == 0u && atomicLoad(&yldW) != 0u) { atomicStore(&ctr[MY], 1u); } }
fn mpart(t: u32, g: u32, tot: u32, par: u32, doG: bool, doP: bool) {
  mload(t); let n = atomicLoad(&ctr[MS]); gO = u32(W * H) * 4u; nlC = ML + par; nlO = par * (arrayLength(&nl) / 2u);
  for (var q = g; q < n; q += tot) { let k = act(q); if (doG) { g2p(k); } if (doP) { p2g(k, MSV); } }
  myld(t);
}
fn mnode(t: u32, g: u32, tot: u32, par: u32) {
  mload(t); if (atomicLoad(&ctr[MS]) == 0u) { return; }
  let nn = atomicLoad(&ctr[ML + par]); let lo = par * (arrayLength(&nl) / 2u); let vo = u32(W * H) * 4u;
  for (var c = g; c < nn; c += tot) {
    let gi = nl[lo + c]; let g4 = gi * 4u; let mi = atomicLoad(&gr[g4]); let m = f32(mi) / MSC;
    var v = vec2<f32>(0.0); if (m > 1e-6) { v = vec2<f32>(f32(atomicLoad(&gr[g4 + 1u])), f32(atomicLoad(&gr[g4 + 2u]))) / PSC / m; }
    var eN = 0.0; let mf = f32(mi % KQ) / MSC;
    if (mi >= KQ && mf > 1e-3 && pinHeat()) { let dv = v * m / mf - ancR; eN = select(0.0, 0.5 * dot(dv, dv) * max(1.0 - mf / m, 0.0), dot(dv, dv) > PH_V2); }
    atomicStore(&gr[vo + g4 + 1u], bitcast<i32>(v.x)); atomicStore(&gr[vo + g4 + 2u], bitcast<i32>(v.y)); atomicStore(&gr[vo + g4 + 3u], bitcast<i32>(eN));
    atomicStore(&gr[g4], 0); atomicStore(&gr[g4 + 1u], 0); atomicStore(&gr[g4 + 2u], 0); atomicStore(&stp[gi], 0u);
  }
  if (g == 0u) { atomicStore(&ctr[ML + 1u - par], 0u); }   // 지난 작은 단계 목록은 다 썼다
}
@compute @workgroup_size(64) fn mP0(@builtin(local_invocation_index) t: u32, @builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) w: vec3<u32>) { mpart(t, g.x, w.x * 64u, 0u, false, true); }
@compute @workgroup_size(64) fn mGP0(@builtin(local_invocation_index) t: u32, @builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) w: vec3<u32>) { mpart(t, g.x, w.x * 64u, 0u, true, true); }
@compute @workgroup_size(64) fn mGP1(@builtin(local_invocation_index) t: u32, @builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) w: vec3<u32>) { mpart(t, g.x, w.x * 64u, 1u, true, true); }
@compute @workgroup_size(64) fn mE(@builtin(local_invocation_index) t: u32, @builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) w: vec3<u32>) { mpart(t, g.x, w.x * 64u, 0u, true, false); }
@compute @workgroup_size(64) fn mG0(@builtin(local_invocation_index) t: u32, @builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) w: vec3<u32>) { mnode(t, g.x, w.x * 64u, 0u); }
@compute @workgroup_size(64) fn mG1(@builtin(local_invocation_index) t: u32, @builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) w: vec3<u32>) { mnode(t, g.x, w.x * 64u, 1u); }
@compute @workgroup_size(256)
fn stepB(@builtin(local_invocation_index) t: u32) {
  if (t == 0u) { nActW = atomicLoad(&ctr[MS]); }
  let nAct = workgroupUniformLoad(&nActW); if (nAct == 0u) { return; }
  mload(t);
  if (t == 0u) { awake = 1u; alocF = 0u; atomicStore(&yldW, atomicLoad(&ctr[MY])); for (var j = 0u; j < 3u; j++) { atomicStore(&ancJ[j], bitcast<i32>(atomicLoad(&ctr[51u + j]))); atomicStore(&ancD[j], 0); } atomicStore(&mvd, 0u); }
  workgroupBarrier();
  for (var q = t; q < nAct; q += NT) { anchY(act(q), false); }
  storageBarrier(); workgroupBarrier();
  for (var q = t; q < nAct; q += NT) { finish(act(q), 1u); }
  storageBarrier(); workgroupBarrier();
  for (var q = t; q < nAct; q += NT) { let k = act(q); dissip(k); ancCnt(k); }
  quiet(t, 1u, true, nAct);
}
fn ancCnt(k: u32) { if (anch(k) && alive(k) && !pinned_i(lst[k].x) && ancJon(k)) { atomicAdd(&ancJ[2], 1); } }
fn quiet(t: u32, go: u32, fuse: bool, nAct: u32) {
  storageBarrier(); workgroupBarrier();
  // 닻 하중: 판이 잃은(또는 얻은) 운동량을 고정 안 된 닻 입자(남은 강체)에 같은 몫씩 속도로 준다. 다음 phys·gsum이 덩어리 운동량으로 더해
  // 판이 받친 무게·맞은 충격이 강체(차체)로 간다 (없으면 판 계산의 고정 마디가 운동량을 세상 밖으로 지웠다)
  if (!fuse) { for (var q = t; q < nAct; q += NT) { let k = act(q); ancCnt(k); } }
  workgroupBarrier();
  let af = workgroupUniformLoad(&alocF);
  // 고정 덩어리(JB 아님, 8192)는 판이 잠잠하면(awake 0) 닻 하중을 안 넘긴다: 멈춘 판의 늘 같은 무게가 핀 걸린 덩어리를 매 단계 밀고 핀이 되밀어
  // 형상 맞춤이 그 떨림을 지우며 열이 프레임마다 약 10 J씩 쌓였다(45° 납 350 실시간 f19~f99 +790 J, 끔은 0). 비트 33554432면 예전
  let aw = workgroupUniformLoad(&awake) != 0u || (u32(u.q2) & 33554432u) != 0u;
  let nA = atomicLoad(&ancJ[2]);
  if (nA > 0 && (u32(u.q2) & 192u) == 0u) {   // 닻 하중: 모든 덩어리 기본(8192, ANC_JB_ONLY=1이면 예전처럼 고정 안 된 덩어리 JB만). 고정 판에 켜면 닻을 멈춘 점으로 보는 동안 덩어리가 움직여 판이 늘어나 45° 판에서 열 폭주
    var J = vec2<f32>(f32(atomicLoad(&ancJ[0])), f32(atomicLoad(&ancJ[1]))) / JSC / f32(nA);
    // 시험(MPM_DBGB 4194304): 닻 하중의 느린 몫(판 무게·받침이 늘 받는 힘)은 빼고 충격만 넘긴다 (ctr[32..33], 장부 비트 16의 ctr[16..25]와 겹치지 않게 = 지수 평균, 세부 단계마다 2%).
    // 고정 판에 닻 하중을 켜면 맞은 뒤에도 늘 같은 하중이 남은 덩어리에 들어가 몇십 프레임 뒤 그 덩어리 핀이 다 풀리고 판이 늘어나 열 폭주
    if ((u32(u.q2) & 4194304u) != 0u) {
      let ema = vec2<f32>(bitcast<f32>(atomicLoad(&ctr[32])), bitcast<f32>(atomicLoad(&ctr[33])));
      let e2 = ema + (J - ema) * 0.02;
      workgroupBarrier();
      if (t == 0u) { atomicStore(&ctr[32], bitcast<u32>(e2.x)); atomicStore(&ctr[33], bitcast<u32>(e2.y)); }
      J -= ema;
    }
    for (var q = t; q < nAct; q += NT) { let k = act(q); if (anch(k) && alive(k) && !pinned_i(lst[k].x) && ancJon(k) && (aw || (lst[k].y & JB) != 0u)) {
      // 실제 충격량 통로(xfer[3NP+i], F_DPX): 다음 phys가 이 입자의 dpE에 더해 gsum이 덩어리 운동량에 나누지 않고 더한다 (z = 1e30 표시)
      // (닻 입자 속도에 바로 더하면 형상 맞춤이 일부만 덩어리로 섞어, 닻 속도로 판을 끄는 것과 되먹임이 생겨 실시간에서 폭주했다)
      let o = lst[k].x * 8u; let R = st[o + 2u]; let xa = 3u * (arrayLength(&xfer) / 9u) + lst[k].x;
      var Jk = J; if (af != 0u) { Jk = ms[k * 7u + 1u].xy; ms[k * 7u + 1u] = vec4<f32>(0.0); }
      xfer[xa] = vec4<f32>(Jk, 1e30, 0.0); dadd(24u, Jk); st[o + 2u] = vec4<f32>(R.x, f32(ri(R.y) | F_DPX), R.zw);
    } }
  }
  workgroupBarrier();
  if (t == 0u && go != 0u) { atomicAdd(&ctr[63], 1u); if (atomicLoad(&yldW) != 0u) { atomicAdd(&ctr[62], 1u); atomicStore(&ctr[40], 0u); } else { atomicAdd(&ctr[40], 1u); } }
  if (t == 0u && go != 0u) { if (atomicLoad(&mvd) != 0u) { atomicStore(&ctr[5], 0u); if ((u32(u.q2) & 16u) != 0u) { atomicAdd(&ctr[7], 1u); } } else { atomicAdd(&ctr[5], 1u); } }
}

// ---- 번지기: 세부 단계마다 판 계산(step) 앞에 near, grow 차례로 (작업 그룹 여럿) ----
const HITR: i32 = 3;   // 날아온 입자에서 이 칸 안 = 이번 세부 단계에 맞닿는 자리 (한 단계 최대 0.5칸 이동 + 판 계산 마디 폭)
fn mark(c: vec2<i32>, r: i32, off: u32, v: u32) {
  for (var y = -r; y <= r; y++) { for (var x = -r; x <= r; x++) { let gi = gidx(c + vec2<i32>(x, y)); if (gi >= 0) { atomicStore(&mk[off + u32(gi)], v); } } }
}
// 날아온 것 표시: 칸마다 서로 다른 물체 번호 둘까지 (첫째 칸 = 먼저 온 것, 넷째 구역 = 그와 다른 것). 하나만 두면 빠르게 움직이는 표적이 제 번호로 덮어써 탄이 닿은 걸 놓친다
fn markHit(c: vec2<i32>, v: u32) {
  for (var y = -HITR; y <= HITR; y++) { for (var x = -HITR; x <= HITR; x++) { let gi = gidx(c + vec2<i32>(x, y)); if (gi < 0) { continue; }
    var a = atomicLoad(&mk[gi]);
    for (var t = 0; t < 8 && a / 16384u != v / 16384u; t++) { let r = atomicCompareExchangeWeak(&mk[gi], a, v); if (r.exchanged) { a = v; } else { a = r.old_value; } }
    if (a != v) { atomicStore(&mk[3 * W * H + gi], v); }
  } }
}
fn hitBy(gi: i32, g1: u32, g2: u32) -> bool {
  for (var s = 0; s < 2; s++) { let h = atomicLoad(&mk[s * 3 * W * H + gi]); let q = h & 16383u; if (h / 16384u == (u.stamp & 262143u) && q != (g1 & 16383u) && q != (g2 & 16383u)) { return true; } }
  return false;
}
@compute @workgroup_size(64)
fn near(@builtin(global_invocation_id) id: vec3<u32>) {
  let k = id.x; if (k >= u.n) { return; }
  let w = ms[k * 7u + 3u].w; let o = lst[k].x * 8u; let P = st[o]; if (st[o + 1u].x < 0.5) { return; }
  let v = u.stamp * 16384u + (lst[k].y & GM & 16383u); let hv = u.stamp * 16384u + (u32(max(st[o + 2u].x, 0.0)) & 16383u);
  // 날아온 것(상태 5): 항복 충돌 속도(항복 변형률 × 탄성파 속도)보다 빠르면 닿는 금속이 항복한다
  if (w > 4.5) { if (length(P.zw) * u.vs > YV) { markHit(vec2<i32>(floor(P.xy)), hv); } return; }
  // 대기 금속도 빠르게 움직이면 남에게는 날아온 것이다 (자기 몸은 번호로 뺀다)
  if (w > 3.5 && length(P.zw) * u.vs > YV) { markHit(vec2<i32>(floor(P.xy)), v); return; }
  if (w > 0.5 && w < 1.5 && (lst[k].y & (AB | DYN)) == DYN) { mark(vec2<i32>(floor(P.xy)), 2, u32(W * H), v); if (w > 1.1) { mark(vec2<i32>(floor(P.xy)), 2, u32(2 * W * H), v); } }
}
// 번지기: 강체 입자는 이웃(2칸)한 판 입자가 이번 세부 단계에 실제로 영구 변형됐을 때(쌓인 소성 변형률 > GEP) 들어온다.
// 힘이 지나가기만 한 곳은 강체로 남는다. 예전(GEP 0)엔 닻이 받은 응력이 항복의 YK배면 들어와 충격파가 지나간 차체 전체가 들어왔다
fn enlist(k: u32) { let c = atomicAdd(&al[0], 1u); atomicStore(&al[AH + c], k); }
@compute @workgroup_size(64)
fn grow(@builtin(global_invocation_id) id: vec3<u32>) {
  let k = id.x; if (k >= u.n) { return; }
  let w = ms[k * 7u + 3u].w; let e = lst[k];
  if (w == 0.0) { ms[k * 7u + 3u].w = 0.25; enlist(k); return; }   // 통째로 바꾸는 판
  if ((e.y & DYN) == 0u) { return; }
  if ((e.y & JN) != 0u) {
    lst[k].y = e.y & ~JN; let oj = e.x * 8u; let Rj = st[oj + 2u]; let wt4 = w > 3.5 && w < 4.5;
    if ((!wt4 && !(w > 0.5 && w < 1.5)) || st[oj + 1u].x < 0.5 || Rj.x < 0.5 || (ri(Rj.y) & (F_BROKEN | F_LSM)) != 0) { return; }
    ms[k * 7u + 3u] = vec4<f32>(0.0, 0.0, 0.0, 0.25); if (wt4) { enlist(k); } return;
  }
  let dorm = w > 3.5 && w < 4.5; let anc = w > 0.5 && w < 1.5 && (e.y & AB) != 0u; if (!dorm && !anc) { return; }
  let o = e.x * 8u; let R = st[o + 2u];
  if (st[o + 1u].x < 0.5 || R.x < 0.5 || (ri(R.y) & (F_BROKEN | F_LSM)) != 0) { return; }
  let gi = gidx(vec2<i32>(floor(st[o].xy))); if (gi < 0) { return; }
  let v = u.stamp * 16384u + (e.y & GM & 16383u); let full = atomicLoad(&al[1]) != 0u;
  // 닿은 것: 이번 묶음에 '다른' 덩어리의 날아온 입자가 표시한 칸. 나도 움직이는 중이어도 휜다 (닻이 차체 속도로 움직인다. 예전엔 멈춘 점이라 30 m/s 넘게 움직이는 금속은 강체로 뒀다)
  let hit = hitBy(gi, u32(R.x), e.y & GM);
  if (!full && (hit || (anc && select(ms[k * 7u + 6u].z > YK, atomicLoad(&mk[2 * W * H + gi]) == v, GEP > 0.0)))) {
    lst[k].y = e.y & ~AB; ms[k * 7u + 3u] = vec4<f32>(0.0, 0.0, 0.0, 0.25); if (dorm) { enlist(k); } return;
  }
  if (dorm && atomicLoad(&mk[W * H + gi]) == v) { lst[k].y = e.y | AB; ms[k * 7u + 3u] = vec4<f32>(0.0, 0.0, 0.0, 0.25); enlist(k); }
}
