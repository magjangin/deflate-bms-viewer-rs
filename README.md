[한국어](README.md) · [English](README.en.md) · [日本語](README.ja.md) · [简体中文](README.zh-CN.md)

# deflate-bms-viewer-rs

**DEFLATE** 전용 독립 번들 BMS · 음원 · 커버 추출 뷰어입니다.
C#/.NET 10 + Avalonia로 만든 `deflate-bms-viewer`를 **Tauri v2 + Rust + React**로 옮긴 버전입니다.

## 주요 기능
- 곡 목록: 게임 화면처럼 맨 왼쪽에 자켓이 보이고 곡 제목·아티스트·난이도로 보여 주며, 제목·아티스트·ID로 검색됩니다.
- `DEFLATE_Data\StreamingAssets\aa\StandaloneWindows64\` 아래의 Addressables 번들을 `defaultlocalgroup_assets__track_*.bundle`(Build `27472588` 분할 번들, 약 895 MiB) → `defaultlocalgroup_assets_all_*.bundle`(구 단일 번들) → `*track*.bundle` → `*.bundle` 순서로 탐색해 곡이 발견된 첫 번들을 읽습니다. 파일 전체를 메모리에 올리지 않고 필요한 구간만 풀어서 읽습니다.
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

## BMS 출력 규칙
- **오프셋:** 첫 TempoSection의 `startSample`(파서가 마디 0으로 쓰는 샘플)을 샘플레이트로 나눈 음원 시각을 씁니다(파서 시간 모델과 동일). `beat` 트랙에서 BPM을 다시 계산한 곡은 마디 0을 음원 0초로 둡니다. 이 시각을 `T0`초라 하면 `#BMSEDITER_PROFILE` 바로 아래에 `#BMSEDITER_OFFSET <-T0×1000>`(ms, 최대 소수 4자리, 0이면 생략)을 씁니다. 에디터 기준으로 차트 시간 = 음원 시간 + ms/1000이므로 모든 노트에서 차트 시간 − 음원 시간이 같은 값이 됩니다. 마디 0보다 앞선 노트가 있으면 정수 마디만큼 리드인을 붙이고 오프셋에 반영합니다.
- **겹침 처리:** 같은 채널·같은 칸에 이벤트가 겹쳐도 덮어쓰지 않습니다. 겹치거나 192 분할로는 위치가 반올림되는 마디 줄만 384 → 768 분할로 세분화하고, 768에서도 겹치면(동시 노트, 홀드 끝 = 다음 홀드 시작) 홀드 끝 마커는 제자리에 두고 다른 이벤트를 1/768 마디 옆 빈 칸으로 옮깁니다. 그래도 자리가 없을 때만 합치고 개수를 경고로 알립니다.
- **1P/2P 채널:** 탭은 1P 칸이 차 있고 2P 칸이 비어 있을 때만 2P로 넘깁니다. 홀드는 머리·꼬리 두 틱과 같은 채널의 다른 홀드 구간을 함께 보고 채널을 한 번만 고르므로, 한 홀드가 1P와 2P로 갈라지지 않습니다. 두 채널 모두 막혀 있으면 1P에 두고 위 겹침 처리를 따릅니다.
- **BPM 테이블:** 1e-6 단위로 같은 값을 묶어 `#BPM01`..`#BPMFF`(255개)까지 씁니다. 넘치는 변경은 출력하지 못한 개수를 경고로 알립니다.
- **경고·오류 표시:** 변환 경고는 BMS 탭의 노란 상자와 추출 로그에, 읽지 못한 차트는 빨간 상자와 상태 표시줄에 사유와 함께 나타납니다.
- **파일 이름:** 금지 문자(`<>:"/\|?*`)와 제어 문자는 `_`로 바꾸고, 120자로 자른 뒤 끝의 공백·마침표를 지웁니다. `CON`·`PRN`·`AUX`·`NUL`·`COM1`–`COM9`·`LPT1`–`LPT9`(대소문자·확장자 무관)에는 `_`를 붙이고, 한 번의 추출 안에서 겹치는 이름에는 번호를 붙입니다.

## 알려진 한계
- `beat` 트랙에서 BPM을 읽은 곡은 마디 0을 음원 0초에 두고, 첫 마디의 BPM만 조절해 첫 가로줄이 마디 선에 오게 합니다. 그래서 `#BPM`과 첫 마디의 BPM이 다를 수 있고, 첫 마디 안의 노트는 박자선과 조금 어긋날 수 있습니다(노트 타이밍은 유지).
- 1/768 마디 옆으로 옮긴 이벤트는 원래 위치와 최대 약 1/768 마디(120 BPM에서 약 2.6 ms) 차이가 납니다.
- BPM 종류가 255개를 넘으면 초과분 변경은 출력되지 않고 경고만 표시됩니다.
- 실제 게임 음원과 맞춰 본 싱크 검증은 아직 없습니다.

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
