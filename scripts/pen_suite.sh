#!/usr/bin/env bash
# 관통 통과 기준 시험 (창 없이). 사용: scripts/pen_suite.sh [실행 파일]  (기본 ./target/release/shardlab)
# 각 줄: 기대 결과(stop = 관통 못 함, pass = 관통)와 에너지 비율(늘어난 열 / 잃은 운동 에너지) ≤ 1
B=${1:-./target/release/shardlab}
fail=0
run() { # 이름 기대 환경변수...
  local name=$1 want=$2; shift 2
  local out; out=$(env ARMOR_PROBE=1 "$@" "$B" 2>&1)
  local rec; rec=$(echo "$out" | grep "기록:" | tail -1)
  local ratio; ratio=$(echo "$out" | grep "에너지:" | tail -1 | sed -n 's/.*비율 \([0-9.]*\).*/\1/p')
  local got=pass; echo "$rec" | grep -q "관통 못 함" && got=stop
  local ok=OK
  [ "$got" != "$want" ] && ok=FAIL
  awk -v r="${ratio:-9}" 'BEGIN{exit !(r>1.0)}' && ok=FAIL
  [ $ok = FAIL ] && fail=1
  printf '%-4s %-38s 기대 %-4s 결과 %-4s 비율 %-5s | %s\n' "$ok" "$name" "$want" "$got" "${ratio:-?}" "$(echo "$rec" | sed 's/^기록: //' | cut -c1-90)"
}
run "강철막대 400 m/s → 고정 강철 33cm" stop PROBE_PIN=full PROBE_CASE=steelrod PROBE_PLATE=STEEL PROBE_T=30 PROBE_MS=400 PROBE_NF=40 PROBE_DT=0.05
run "텅스텐막대 400 m/s → 고정 강철 33cm" stop PROBE_PIN=full PROBE_CASE=rod PROBE_PLATE=STEEL PROBE_T=30 PROBE_MS=400 PROBE_NF=40 PROBE_DT=0.05
run "강철막대 400 m/s → 양끝고정 강철 33cm" stop PROBE_PIN=edge PROBE_CASE=steelrod PROBE_PLATE=STEEL PROBE_T=30 PROBE_MS=400 PROBE_NF=40 PROBE_DT=0.05
run "포탄 800 m/s 30° → 고정 강철 8칸" pass PROBE_PIN=full PROBE_CASE=shell PROBE_PLATE=STEEL PROBE_T=8 PROBE_MS=800 PROBE_ANG=30 PROBE_NF=30 PROBE_DT=0.02
run "포탄 800 m/s 30° → 양끝고정 강철 8칸" pass PROBE_PIN=edge PROBE_CASE=shell PROBE_PLATE=STEEL PROBE_T=8 PROBE_MS=800 PROBE_ANG=30 PROBE_NF=30 PROBE_DT=0.02
run "텅스텐막대 1500 m/s → 고정 강철 8칸" pass PROBE_PIN=full PROBE_CASE=rod PROBE_PLATE=STEEL PROBE_T=8 PROBE_MS=1500 PROBE_NF=16
run "텅스텐막대 1700 m/s 55° → 고정 강철 10칸" pass PROBE_PIN=full PROBE_CASE=rod PROBE_PLATE=STEEL PROBE_T=10 PROBE_ANG=55 PROBE_MS=1700 PROBE_NF=24 PROBE_DT=0.01
run "텅스텐막대 1500 m/s → 근육 33cm" pass PROBE_PIN=edge PROBE_CASE=rod PROBE_PLATE=MUSCLE PROBE_T=30 PROBE_MS=1500 PROBE_NF=16
run "열화우라늄 5000 m/s → 근육 33cm" pass PROBE_PIN=edge PROBE_CASE=du PROBE_PLATE=MUSCLE PROBE_T=30 PROBE_MS=5000 PROBE_NF=16
run "납탄 350 m/s → 근육 33cm" pass PROBE_PIN=edge PROBE_CASE=lead PROBE_PLATE=MUSCLE PROBE_T=30 PROBE_MS=350 PROBE_NF=16
exit $fail
