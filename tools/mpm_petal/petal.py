# 따로 떨어진 시험(게임 본체와 연결 안 함): 큰 포탄(지름 24칸) 800 m/s → 강철 판 4칸.
# 칸당 판 입자 수(ppc)와 격자 간격(dx)에 따라 꽃잎(입술) 길이가 어떻게 바뀌는지 본다.
# MLS-MPM(APIC, 2차 B-스플라인), Hencky 탄성 + von Mises 소성(게임 mpm.wgsl과 같은 꼴), 평면 변형.
# 탄은 강체(속도 고정), 격자 마디에서 미끄럼 경계(마찰 없음 또는 MU). 판 위·아래 끝(|y| > PIN)은 고정.
# 쓰기: python3 petal.py OUT_DIR ppc dx fail [nose]
import sys, time, numpy as np
from PIL import Image, ImageDraw

CELL = 0.0109                     # m
out, ppc, dx, fail = sys.argv[1], int(sys.argv[2]), float(sys.argv[3]), float(sys.argv[4])
NOSE = float(sys.argv[5]) if len(sys.argv) > 5 else 36.0
MU_F = float(sys.argv[6]) if len(sys.argv) > 6 else 0.0
E, NU, RHO = 200e9, 0.3, 7850.0
SY = float(sys.argv[7]) * 1e9 if len(sys.argv) > 7 else 1.0e9
mu = E / (2 * (1 + NU)) / RHO / CELL**2; la = E * NU / ((1 + NU) * (1 - 2 * NU)) / RHO / CELL**2; ys = SY / RHO / CELL**2
V = 800.0 / CELL                  # 칸/초
c = np.sqrt((la + 2 * mu))        # 칸/초
dt = 0.3 * dx / (c + V)
T_PL, H_PL, PIN, HW = 4.0, 44.0, 40.0, 12.0
# 판 입자: 칸마다 n×n
n = int(round(np.sqrt(ppc))); s = 1.0 / n
xs = np.arange(0, T_PL, s) + s / 2; ys_ = np.arange(-H_PL, H_PL, s) + s / 2
X = np.array([(a, b) for a in xs for b in ys_], dtype=np.float64)
N = len(X); vol = s * s; m = vol                     # 밀도 1 (응력은 밀도로 나눈 값)
Vp = np.zeros((N, 2)); F = np.tile(np.eye(2), (N, 1, 1)); C = np.zeros((N, 2, 2)); ep = np.zeros(N); dead = np.zeros(N, bool)
pin = np.abs(X[:, 1]) > PIN
# 격자
x0, x1, y0, y1 = -10.0, 120.0, -50.0, 50.0
GW, GH = int((x1 - x0) / dx) + 3, int((y1 - y0) / dx) + 3
inv = 1.0 / dx
# 탄 (탄 기준 좌표: 앞끝 x=0, 뒤로 몸)
poly = np.array([(-NOSE - 56, -HW), (-NOSE, -HW), (0.0, 0.0), (-NOSE, HW), (-NOSE - 56, HW)])
def sdf(P):
    d = np.full(len(P), 1e9); inside = np.zeros(len(P), bool)
    for k in range(len(poly)):
        a, b = poly[k], poly[(k + 1) % len(poly)]
        ab = b - a; ap = P - a; t = np.clip((ap @ ab) / (ab @ ab), 0, 1)
        q = a + t[:, None] * ab; d = np.minimum(d, np.linalg.norm(P - q, axis=1))
        cond = ((a[1] > P[:, 1]) != (b[1] > P[:, 1])) & (P[:, 0] < (b[0] - a[0]) * (P[:, 1] - a[1]) / (b[1] - a[1] + 1e-12) + a[0])
        inside ^= cond
    return np.where(inside, -d, d)
tip0 = -0.5
def tipx(t): return tip0 + V * t
snaps = [6.0, 14.0, 22.0, 32.0, 44.0, 60.0]; si = 0; frames = []
t = 0.0; steps = 0; t0 = time.time()
gi_off = np.array([[i, j] for i in range(3) for j in range(3)])
while si < len(snaps):
    # P2G
    base = np.floor((X - [x0, y0]) * inv - 0.5).astype(int); fx = (X - [x0, y0]) * inv - base
    w = [0.5 * (1.5 - fx) ** 2, 0.75 - (fx - 1.0) ** 2, 0.5 * (fx - 0.5) ** 2]
    U, S, Vt = np.linalg.svd(F); S = np.maximum(S, 1e-4); lS = np.log(S)
    # 소성 되돌림 (von Mises, 로그 변형률)
    tr = lS.sum(1, keepdims=True); dev = lS - tr / 2; dn = np.linalg.norm(dev, axis=1)
    dg = dn - ys / (2 * mu) * np.sqrt(2 / 3)
    yl = (dg > 0) & ~dead
    lS = np.where(yl[:, None], lS - (dg / np.maximum(dn, 1e-12))[:, None] * dev, lS)
    ep += np.where(yl, np.sqrt(2 / 3) * dg, 0.0)
    newd = (ep > fail) & ~dead & ~pin; dead |= newd
    F = U @ (np.exp(lS)[:, :, None] * Vt)
    tau_d = 2 * mu * lS + la * lS.sum(1, keepdims=True)
    tau = U @ (tau_d[:, :, None] * np.transpose(U, (0, 2, 1)))
    tau[dead] = 0.0
    aff = -dt * vol * 4 * inv * inv * tau + m * C
    gm = np.zeros((GW, GH)); gv = np.zeros((GW, GH, 2))
    for (i, j) in gi_off:
        wt = w[i][:, 0] * w[j][:, 1]
        dpos = (np.array([i, j]) - fx) * dx
        mv = wt[:, None] * (m * Vp + np.einsum('nab,nb->na', aff, dpos))
        ix = base[:, 0] + i; iy = base[:, 1] + j
        np.add.at(gm, (ix, iy), wt * m); np.add.at(gv[:, :, 0], (ix, iy), mv[:, 0]); np.add.at(gv[:, :, 1], (ix, iy), mv[:, 1])
    act = gm > 1e-12
    gv[act] /= gm[act][:, None]
    # 경계: 고정 줄, 탄 미끄럼
    ii, jj = np.nonzero(act)
    P = np.stack([x0 + ii * dx, y0 + jj * dx], 1)
    gv[ii[np.abs(P[:, 1]) > PIN], jj[np.abs(P[:, 1]) > PIN]] = 0.0
    tx = tipx(t + dt)
    Pr = P - [tx, 0.0]
    ph = sdf(Pr); hit = ph < 0.5 * dx
    if hit.any():
        Q = Pr[hit]; h = 0.05
        nx = (sdf(Q + [h, 0]) - sdf(Q - [h, 0])); ny = (sdf(Q + [0, h]) - sdf(Q - [0, h]))
        nrm = np.stack([nx, ny], 1); nrm /= np.maximum(np.linalg.norm(nrm, axis=1, keepdims=True), 1e-9)
        vg = gv[ii[hit], jj[hit]]; vr = vg - [V, 0.0]; vn = (vr * nrm).sum(1)
        into = vn < 0
        vt = vr - vn[:, None] * nrm
        vtl = np.linalg.norm(vt, axis=1, keepdims=True)
        vt = vt * np.maximum(1 - MU_F * (-vn[:, None]) / np.maximum(vtl, 1e-9), 0)
        vr2 = np.where(into[:, None], vt, vr)
        gv[ii[hit], jj[hit]] = vr2 + [V, 0.0]
    # G2P
    nv = np.zeros_like(Vp); nC = np.zeros_like(C)
    for (i, j) in gi_off:
        wt = w[i][:, 0] * w[j][:, 1]
        g = gv[base[:, 0] + i, base[:, 1] + j]
        dpos = (np.array([i, j]) - fx) * dx
        nv += wt[:, None] * g; nC += 4 * inv * inv * wt[:, None, None] * np.einsum('na,nb->nab', g, dpos)
    Vp, C = nv, nC
    F = F + dt * np.einsum('nab,nbc->nac', C, F)
    X = X + dt * Vp
    t += dt; steps += 1
    if tipx(t) >= snaps[si]:
        frames.append((tipx(t), X.copy(), ep.copy(), dead.copy())); si += 1
el = time.time() - t0
# 그림
SC = 4; cx0, cy0, cw, ch = -6, -40, 110, 80
row = Image.new('RGB', (cw * SC * 3, ch * SC * 2), (10, 12, 16))
for k, (tx, Xs, es, ds) in enumerate(frames):
    im = Image.new('RGB', (cw * SC, ch * SC), (10, 12, 16)); dr = ImageDraw.Draw(im)
    pp = [((x + tx - cx0) * SC, (y - cy0) * SC) for (x, y) in poly]
    dr.polygon(pp, fill=(70, 75, 85))
    for (x, y), e, d in zip(Xs, es, ds):
        u = min(e / 1.0, 1.0); col = (230, 60, 40) if d else (int(170 + 85 * u), int(175 - 40 * u), int(185 - 150 * u))
        r = max(SC * s * 0.5, 1)
        px, py = (x - cx0) * SC, (y - cy0) * SC
        dr.rectangle([px - r, py - r, px + r, py + r], fill=col)
    dr.text((4, 4), f"tip x {tx:.0f}", fill=(220, 220, 220))
    row.paste(im, ((k % 3) * cw * SC, (k // 3) * ch * SC))
row = row.resize((row.size[0] // 2, row.size[1] // 2))
tag = f"ppc{ppc}_dx{dx}_f{fail}_n{int(NOSE)}_mu{MU_F}_y{SY/1e9:g}"
row.save(f"{out}/{tag}.png")
# 입술 길이: 판 원래 자리(x<4)보다 탄 쪽으로 나간 살아 있는 입자 중 구멍 가장자리(|y|<HW+3) 최대 x - 4
Xs, es, ds = frames[-1][1], frames[-1][2], frames[-1][3]
lip = Xs[(~ds) & (np.abs(Xs[:, 1]) < HW + 4)]
L = (lip[:, 0].max() - T_PL) if len(lip) else 0.0
print(f"{tag}: 입자 {N}, 단계 {steps}, 걸린 시간 {el:.1f} s ({el / steps * 1e3:.2f} ms/단계), 찢겨 떨어짐 {ds.sum()} ({ds.mean() * 100:.0f}%), 입술(구멍 둘레 살아 있는 판 앞끝) {L:.1f}칸")
