# 파편 실험실

2D GPU 입자 물리 샌드박스. 네이티브(윈도우) 버전은 Rust + wgpu + egui로 만들어요. 이어서 개발한다면 `HANDOFF.md`부터 읽어 주세요.

- `src/` 네이티브 버전 (작업 중)
- `web/` 기존 WebGL2 웹판 소스 (옮길 때 참고용)

## 윈도우용 빌드

```
cargo build --release
```

리눅스에서 교차 빌드: `cargo build --release --target x86_64-pc-windows-gnu` (mingw-w64 필요)

글꼴: IBM Plex Sans KR (SIL OFL 1.1, `assets/OFL.txt`)
