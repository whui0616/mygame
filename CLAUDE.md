# 이 저장소에서 일하는 Claude에게

작업을 시작하기 전에 `HANDOFF.md`(인수인계: 게임 목표, 사용자 결정, 시험·배포 방법, 열린 일)와 `ARCHITECTURE.md`(코드 구조)를 먼저 읽어.

꼭 지킬 것 (자세한 이유는 HANDOFF.md):
- 사용자와는 한국어 반말로, 결과부터 짧게.
- 물리 변경은 실제 그래픽카드에서 통과한 뒤에만 main에 합치고, 그 전에는 "고쳐졌다"고 말하지 않기. 눈으로 볼 것은 화면으로 확인.
- 실제 GPU에서 통과한 것은 묻지 말고 합치고 `dist/shardlab.exe`를 올리기.
- PR에서 사용자를 담당자 지정·리뷰 요청·@멘션하지 않기.
- `assets/mats.json`은 생성 파일: 재질은 `web/a_mats.js`, 도구는 `web/d_items.js`에서 고치고 `node tools/export_mats.js`로 다시 만들기.
- 사용자 PC에서 exe를 돌릴 때는 `PROBE=1`이나 `ARMOR_PROBE=1`을 붙여 창이 안 뜨게.
