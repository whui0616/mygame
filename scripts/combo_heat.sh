#!/usr/bin/env bash
# frag-energy 기본 끔 스위치들을 한꺼번에 켰을 때 열/처음 운동 에너지 표 (창 없이).
# 사용: scripts/combo_heat.sh [실행 파일] [조합 이름...]
#   조합 이름: off(예전 기본, 모두 끔) def(지금 기본) combo(켬 후보 전부) combo_ts(combo + TOUCH_SPLIT=1) combo_mpm(combo + 판 휨 MPM)
#   기본: off def combo_ts
# 각 줄: 장면 | 조합별 '절대:' 줄의 끝 열 / 처음 운동 에너지 (1 넘으면 에너지가 생긴 것, 0.8 아래면 새는 것)
# 노트북: 하나씩 돌리므로 오래 걸림(클라우드 4코어 약 40분). JOBS=1 기본
B=${1:-./target/release/shardlab}; shift
SETS=${*:-off def combo_ts}
COMBO="VAP_HC=1 COLL_EX_PV=600 MW_ROUTE=1 LED_LAG=1 GLASS_CRACK=1 PLUG=1 SPLAT=1 MOLT_HEAT=1 MPM_BAND=1 BAND_TAIL=1 PLATE_CTR=1 MUSH_DUCT=1"
envof() { case $1 in
  off) echo "VAP_HC=0 COLL_EX_PV=0 LED_LAG=0 GLASS_CRACK=0 PLUG=0 SPLAT=0 MOLT_HEAT=0 MH_MASK=62 PLATE_CTR=0 MW_ROUTE=0 MPM_BAND=0 BAND_TAIL=0" ;;   # frag-energy-main 전 기본(모두 끔)
  def) echo "" ;;   # 지금 기본(frag-energy-main: C4 묶음 켬)
  combo) echo "$COMBO" ;;
  combo_ts) echo "$COMBO TOUCH_SPLIT=1" ;;
  combo_mpm) echo "$COMBO PROBE_UI=mid JOINT_AUTO=1" ;;
  *) echo "$1" | tr ',' ' ' ;;   # 직접: VAP_HC=1,MW_ROUTE=1
esac; }
CASES=(
  "납350→강철3 양끝 실시간|PROBE_CASE=lead PROBE_MS=350 PROBE_T=3 PROBE_PIN=edge PROBE_DT=1 PROBE_NF=12"
  "납350→선 전차 슬로|PROBE_HULL=tank PROBE_CASE=lead PROBE_MS=350 PROBE_T=3 PROBE_NF=8"
  "납350→선 전차 실시간|PROBE_HULL=tank PROBE_CASE=lead PROBE_MS=350 PROBE_T=3 PROBE_DT=1 PROBE_NF=8"
  "납350→고정 강철8 실시간|PROBE_CASE=lead PROBE_MS=350 PROBE_T=8 PROBE_PIN=full PROBE_DT=1 PROBE_NF=12"
  "납600→강철10 양끝 슬로|PROBE_CASE=lead PROBE_MS=600 PROBE_T=10 PROBE_PIN=edge PROBE_DT=0.03 PROBE_NF=10"
  "납600→강철10 양끝 실시간|PROBE_CASE=lead PROBE_MS=600 PROBE_T=10 PROBE_PIN=edge PROBE_DT=1 PROBE_NF=12"
  "구리600→고정 강철16 실시간|PROBE_CASE=copper PROBE_MS=600 PROBE_T=16 PROBE_DT=1 PROBE_NF=10"
  "구리600→고정 강철16 슬로|PROBE_CASE=copper PROBE_MS=600 PROBE_T=16 PROBE_DT=0.03 PROBE_NF=10"
  "권총→고정 강철30 실시간|PROBE_CASE=pistol PROBE_MS=350 PROBE_T=30 PROBE_PIN=full PROBE_DT=1 PROBE_NF=12"
  "강철막대400→티타늄10 실시간|PROBE_CASE=steelrod PROBE_MS=400 PROBE_PLATE=TITAN PROBE_T=10 PROBE_PIN=full PROBE_DT=1 PROBE_NF=6"
  "강철막대400→고정 강철30 실시간|PROBE_CASE=steelrod PROBE_MS=400 PROBE_T=30 PROBE_PIN=full PROBE_DT=1 PROBE_NF=12"
)
ratio() { env ARMOR_PROBE=1 "$@" "$B" 2>&1 | grep "절대:" | tail -1 | sed -n 's/.*추정) \([0-9.]*\) J · 끝 열 \([0-9.-]*\) J.*/\2 \1/p' | awk '{ if ($2 > 0) printf "%.2f", $1 / $2; else print "?" }'; }
printf '%-34s' "장면"; for s in $SETS; do printf ' %-9s' "$s"; done; echo
for c in "${CASES[@]}"; do
  name=${c%%|*}; args=${c#*|}
  printf '%-34s' "$name"
  for s in $SETS; do r=$(ratio $(envof $s) $args); printf ' %-9s' "${r:-?}"; done; echo
done
