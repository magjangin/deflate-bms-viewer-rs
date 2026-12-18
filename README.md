[한국어](README.md) · [English](README.en.md) · [日本語](README.ja.md) · [简体中文](README.zh-CN.md)

# deflate-bms-viewer-rs

**DEFLATE** 전용 독립 번들 BMS · 음원 · 커버 추출 뷰어입니다.
C#/.NET 10 + Avalonia로 만든 `deflate-bms-viewer`를 **Tauri v2 + Rust + React**로 옮긴 버전입니다.

## 주요 기능
- `DEFLATE_Data\StreamingAssets\aa\StandaloneWindows64\defaultlocalgroup_assets_all_*.bundle`(약 1 GB짜리 번들 하나)을 읽습니다. 파일 전체를 메모리에 올리지 않고 필요한 구간만 풀어서 읽습니다.
- `AssetBundle.m_Container`의 `Assets/_track/<ID>/...` 항목을 곡별로 묶습니다.
- SonicBloom Koreography 차트에서 9개 레인(`hihat_1~4`, `kick_left/right`, `snare_left/right`, `drop`)을 읽고, 홀드 노트를 구분합니다. 템포 정보가 기본값(120 BPM)이면 `beat` 트랙 간격으로 실제 BPM을 다시 계산합니다.
- 차트를 `#BMSEDITER_PROFILE deflate` 규격의 `.bms`로 되돌립니다.
- 곡 검색·난이도 필터, 난이도별 BMS 미리보기·복사·저장, Koreography 원본 정보 보기를 지원합니다.
- 체크한 곡이나 현재 곡을 `<ID>_<Title>` 폴더로 추출합니다. 전 난이도 `.bms`, 음원(`ogg` / `mp3` / `wav` / `flac`), `cover.png`, `info.json` 중 원하는 것을 고를 수 있습니다.

## BMS 변환 규격
- `#BMSEDITER_PROFILE deflate`
- 채널: `16`, `11`, `12`, `13`, `14` (같은 틱에 겹치면 `26` / `21` / `22` / `23` / `24`로 넘김)
- `#WAV01`~`#WAV09` 단노트, `#WAV0A`~`#WAV0P` 홀드 쌍
- `#BPM01`.. 확장 변속
- 마디당 192틱으로 배치한 뒤 최대공약수로 줄입니다.

## 기술 스택
- Tauri 2 (`tauri-plugin-dialog`)
- Rust: `rayon`, `lz4_flex`, `lzma-rs`, `texture2ddecoder`, `png`
- React 19 + TypeScript + Vite

UnityFS 번들(LZ4/LZMA), SerializedFile, TypeTree는 외부 도구 없이 Rust 코드로 직접 읽습니다.

## 준비물
- Windows
- Node.js와 npm
- Rust 툴체인(`cargo`)과 Tauri v2 빌드 환경
- FFmpeg: 음원 변환에 씁니다. `C:\ffmpeg\bin\ffmpeg.exe` 또는 `PATH`에 있는 `ffmpeg.exe`를 찾습니다.
- 게임 설치 폴더: 앱이 기본 경로를 먼저 찾아보고, 없으면 앱에서 직접 고르면 됩니다.

## 빌드 및 실행
```powershell
npm install
npx tauri dev                 # 개발 모드로 실행
npx tauri build --no-bundle   # Release 단일 실행 파일 만들기
```
실행 파일은 `src-tauri\target\release\deflate-bms-viewer-rs.exe`에 만들어집니다.

## 테스트
```powershell
cd src-tauri
cargo test --release -- --nocapture
```
게임 폴더를 찾지 못하면 실제 게임 번들 테스트는 건너뜁니다.
