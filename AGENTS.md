# deflate-bms-viewer-rs (`AGENTS.md`)

**DEFLATE (`dizzylab.castor`, Steam App ID `3921360`)** 전용 독립 번들 BMS 뷰어 & 추출기의 **Tauri v2 + Rust + React** 이식판 (`H:\source\repos\deflate-bms-viewer` 원본 100% 패리티).

## 대상 게임 & 번들 구조
- **대상 게임:** DEFLATE (Build `27472588` 호환, 이전 `26402105` 단일 번들 호환; Unity `2022.3.62f2`, IL2CPP x64), 기본 경로 `H:\steam\steamapps\common\DEFLATE`
- **번들 위치:** `DEFLATE_Data\StreamingAssets\aa\StandaloneWindows64\`
  - Build `27472588`부터 Addressables 번들이 `storecatalog`(약 2.37 GiB / 2,547,497,760 bytes), `__track_`(약 895 MiB / 938,248,112 bytes), `__videos_`(약 70 MiB / 73,249,440 bytes) 3종으로 분할되었다.
  - `find_bundle_candidates()` / `open_library_bundle()`는 `defaultlocalgroup_assets__track_*.bundle` → `defaultlocalgroup_assets_all_*.bundle` → `*track*.bundle` → `*.bundle` 순서(각 우선순위 내 크기 내림차순)로 후보를 열어 **곡이 발견된 첫 번들**을 선택한다. 최대 크기 번들(`storecatalog`)을 먼저 고르면 0곡이 반환되므로 반드시 이 우선순위를 유지한다.
- **스트리밍 최적화 (`src-tauri/src/unity_bundle.rs`):**
  - `UnityBundle::open_assets_only()`는 번들 파일 전체를 메모리에 올리지 않고, `File` + `Seek`로 UnityFS 헤더·블록 테이블과 `SerializedFile` 영역만 압축 해제한다.
  - 트랙 번들은 압축하지 않은 **블록 하나가 파일 전체(938MB)** 다. 그래서 비압축 블록은 `BlockMeta::append_raw()`로 필요한 구간만 파일에서 바로 읽는다. 블록째 읽으면 메모리를 926MB(여는 동안 2.7GB)까지 쓴다(2027-01-01 수정).
  - 헤더 C-string 길이 상한, `comp_info_size`/`uncomp_info_size` 상한 및 `try_reserve_exact`, `checked_add`/`usize::try_from`, 비압축 블록 크기 일치 검증, `read_node`의 `string`/`TypelessData`/`Array` 길이 검증으로 손상된 입력의 OOM/중단을 방지한다.
  - `SerializedFileIndex`는 `path_id -> index` 해시맵으로 O(1) 오브젝트 조회를 제공하고, `Arc<BundleSession>`으로 세션에 캐시된다. `read_node`는 TypeTree 재귀 깊이 상한(64)과 0바이트 원소 거대 배열(65,536 초과) 거부를 적용한다. 압축 텍스처(BC1/BC3/BC7/ETC1/ETC2)는 디코딩 전 최소 블록 크기를 검증하며 `m_TextureFormat`은 `i32::try_from`으로 변환한다.
  - 커버(`Texture2D` / `Sprite -> m_RD.texture`, `.resS`) 및 음원(`AudioClip`, `.resource`)은 `read_uncompressed_range()`로 해당 오프셋에 겹치는 LZ4 블록만 온디맨드로 디코드하며, 리소스 폴백 시 빈 파일명 매칭과 `.resS`↔`.resource` 교차 폴백을 막는다.

## 차트 파싱 · BMS 역변환 · 미디어 추출
- **인덱싱 (`src-tauri/src/bundle_service.rs`):** `AssetBundle.m_Container`의 `Assets/_track/<ID>/...` 항목을 `rayon` 병렬로 그룹화하여 119곡 / 355개 차트를 인덱싱한다(Build `27472588` `__track_` 번들 실측 완료). `derive_title()`과 `scan_songs()`는 UTF-8 문자 경계 안전한 슬라이싱을 사용한다.
- **차트 파싱:** SonicBloom Koreography(`Koreography` + `KoreographyTrackBase` `mEventList`)에서 9개 레인(`hihat_1~4`, `kick_left/right`, `snare_left/right`, `drop`)을 읽는다. 각 트랙 `MonoBehaviour`는 한 번만 역직렬화해 재사용하며, `sample_rate`/`samplesPerBeat`/`bpm` 유한성·범위 가드를 적용한다. `mTempoSections`가 기본값(120 BPM 단일 섹션)이면 `beat` 트랙 박자선 간격 중앙값으로 실제 BPM을 복원하며, `EndSample > StartSample && (EndTimeSec - TimeSec) > 0.15` 초과 이벤트만 홀드 노트로 분류한다. Koreography 에셋 읽기 실패 시 분할 트랙도 없으면 오류로 보고한다.
- **BMS 규격 (`src-tauri/src/bms_exporter.rs`):** `#BMSEDITER_PROFILE deflate` (`16, 11, 12, 13, 14` 채널, 동일 틱 중첩 시 `26/21/22/23/24` 오버플로, `#WAV01~09` 단노트, `#WAV0A~0P` 홀드 쌍, `#BPM01..` 확장 변속, 768틱 마디 GCD 압축). 첫 TempoSection 기준 `#BMSEDITER_OFFSET`을 쓰고, 홀드는 머리·꼬리를 같은 채널에 두며, 겹친 칸은 덮어쓰지 않고 이웃 칸으로 보존한다(README의 "BMS 출력 규칙" 참고). `#TITLE` 제어 문자(개행 포함) 제거 및 비유한(`NaN`/`Infinity`) BPM·beat 방어를 적용한다. `EventGrid`는 `&'static str` 채널과 차용(`&str`) 코드를 사용해 불필요한 문자열 할당을 제거한다.
- **음원·커버 일괄 추출 (`src-tauri/src/media_exporter.rs`):** `rayon` 병렬로 곡별 `<ID>_<Title>` 폴더에 전 난이도 `.bms`, `music.{ogg|mp3|wav|flac}`(FFmpeg FSB5 변환 — 120초 타임아웃 및 stderr 64KB 드레인, 중복 포맷 제거), `cover.png`(상하 반전 RGBA → PNG), `info.json`(단독 추출 지원)을 동일 디렉터리 임시 파일 + `fs::rename` 원자적 교체(`write_atomic` / `TempFileGuard`)로 저장한다. `save_text_file` 역시 `write_atomic`을 사용하며, `export_songs`는 중복 곡 ID를 제거해 실행한다.

## 프론트엔드 & Tauri 설정
- **Vite dev port:** `1423` (`vite.config.ts`)
- **Tauri Identifier / Product:** `com.hwayoungwang.deflate-bms-viewer-rs` / `DEFLATE BMS Viewer RS`
- **UI (`src/App.tsx`, `src/styles.css`):** 다크 모드 2-Pane 레이아웃 — 게임 폴더 선택·스캔, 검색·난이도 필터, 체크박스 일괄 추출, 난이도별 BMS 뷰어·복사·저장(기본 파일명 금지 문자 치환), Koreography 원본 미리보기, 추출 설정 & 결과 테이블. 프론트엔드 요청 시퀀스 ID(`useRef`, 언마운트 시 무효화 포함), `exportingRef` 이중 클릭 방지 및 백엔드 `scan_gen`(`AtomicU64`) 세대 가드로 스캔/곡 선택 비동기 경쟁 상태와 이전 곡 상세 잔류를 방지한다.

## 빌드 · 테스트 명령
```powershell
# 프론트엔드 빌드 (타입 검사 포함)
Set-Location "H:\source\repos\deflate-bms-viewer-rs"
npm install
npm run build

# Rust 단위 + 실제 DEFLATE 번들 통합 테스트
Set-Location "H:\source\repos\deflate-bms-viewer-rs\src-tauri"
cargo test --release -- --nocapture

# Clippy 정적 점검
cargo clippy --all-targets

# Release 단일 실행 파일(.exe) 패키징
Set-Location "H:\source\repos\deflate-bms-viewer-rs"
npx tauri build --no-bundle
# 출력: H:\source\repos\deflate-bms-viewer-rs\src-tauri\target\release\deflate-bms-viewer-rs.exe
```

- **`cargo build --release`로 실행 파일을 만들지 말 것.** 화면 파일이 빠져, 켜면 "localhost 연결을 거부했습니다"만 나온다(2026-12-31에 만든 것이 그랬다). `src/main.rs`가 컴파일 단계에서 막는다. 만든 뒤에는 창 제목만 보지 말고 목록이 뜨는지까지 볼 것.

> **쓰는 실행 파일은 `publish\deflate-bms-viewer-rs.exe`에 둔다(Git 제외, 2026-12-26):** `src-tauri\target`은 디스크를 정리할 때 통째로 지워져 EXE까지 두 번 사라졌다. 새로 빌드하면 `target\release`의 EXE를 `publish`로 복사한다.

## BPM은 가로줄(beat 트랙)에서 읽는다 (2026-12-22 확인)

곡 대부분(355채보 중 346개)은 `mTempoSections`가 만들다 만 기본값(한 박 22050샘플)이라 진짜 BPM은 `beat` 트랙에만 있다. 구현은 `src-tauri/src/beat_line_tempo.rs`.

- BPM은 줄 하나의 간격이 아니라 **구간 전체의 평균 간격**으로 구하고 정수·.5에 맞춘다. 줄 위치가 정수 샘플(일부 곡은 1ms)로 잘려 있어 간격 하나로 재면 220이 219.99로 나와 뒤로 갈수록 노트가 격자에서 벗어난다.
- 닷넷판과 Rust판은 **아주 가까운 두 노트(1/768마디 안)** 를 놓는 방식이 다르다. 닷넷판은 같은 채널의 옆 칸으로 밀고, Rust판은 2P 예비 채널로 넘겨 위치를 지킨다. 설치된 355개 차트 중 `038_hd`·`048_nm` 두 개만 이 때문에 출력이 다르고 나머지는 같다.
- 마디 선은 첫 가로줄에 맞춘다. 다만 **0마디는 음원 시작에 그대로 두고** 첫머리의 BPM만 조절한다. DEFLATE 모드의 BMS 파서는 `#BMSEDITER_OFFSET`을 읽지 않으므로, 오프셋으로 풀면 모드에서 노래와 어긋난다. 그래서 `#BPM`(대표 BPM)과 0마디의 08 채널 BPM이 다를 수 있다.
- 줄이 하나 빠졌거나(간격 두 배) 1~2ms 흔들린 것은 템포 변화가 아니다. 진짜로 템포가 변하는 곡은 004·088·118뿐이다.
- 48kHz 곡(028·075·078)의 기본값은 130.612 BPM으로 보인다. BPM이 아니라 한 박 22050샘플로 판정해야 한다.
- 효과(노트 239,170개): 1/192 격자에서 0.5ms 안에 놓이는 노트 55.4% → 93.8%, 4ms 넘게 벗어나는 노트 6,243 → 1,170개. 남은 것은 원래 격자 밖에 놓인 노트였고, 768분할로 바꾸면서 해결했다(아래 "노트를 놓는 격자"). `019_ez`는 `beat` 트랙마저 기본값(120)이라 격자가 맞지 않는다(실제 110, 시각은 맞음).
- 이 날짜보다 먼저 뽑은 `.bms`도 시각은 최대 12ms 안에서 맞지만, 에디터에서 고치려면 다시 뽑는 편이 좋다.
- .NET판 `deflate-bms-viewer`와 355채보 중 351개가 똑같이 나와야 한다(나머지 4개는 같은 칸에 겹친 노트를 푸는 방식 차이).

## 노트를 놓는 격자 (2026-12-23)

- 노트와 BPM 변경은 한 마디 **768분할**에 반올림해 놓고, 줄 길이는 최대공약수로 줄인다(`src-tauri/src/bms_exporter.rs`의 `fine_tick`). 닷넷판 `BmsEventGrid.BasePos`와 같은 규칙이며, 두 판을 함께 고친다.
- 예전에는 192분할에 먼저 반올림하고 칸이 겹칠 때만 768분할을 썼다. 그래서 5·7연음처럼 격자 밖에 놓인 노트가 최대 1/384마디(BPM 120에서 5.2ms) 어긋났다. **192분할로 되돌리지 말 것.**
- 전체 355개 채보를 모드 파서로 다시 읽은 비교: 3ms 넘게 어긋난 노트 2,775 → 2개(108개 채보 → 2개, 남은 것은 마디가 아주 느린 `088`의 1/768칸 반올림 3.6ms). **셋잇단·사람 손맛이 들어간 채보는 다시 뽑는 편이 좋다.**
- 두 판 비교(2026-12-23): 355개 채보 중 353개가 두 판에서 완전히 같다. `038_hd`·`048_nm`은 겹친 노트를 1P·2P 중 어느 쪽에 두느냐만 다르다.
- 테스트: `grid_*` 포함 `cargo test --lib` 48개 통과.

## 곡 목록과 자켓 (2026-12-23)

- 왼쪽 목록은 리듬게임 곡 목록처럼 **맨 왼쪽에 자켓**이 온다. 자켓을 빼거나 글자만 있는 목록으로 되돌리지 말 것(사용자 요청). 닷넷판 `deflate-bms-viewer`도 같은 모양이다.
- 자켓 출처: 채보 번들의 커버(`_track/<번호>/`)가 먼저고, 없으면 게임 곡 정보가 가리키는 `data.unity3d` 안의 자켓을 쓴다(`번들 안 파일#PathId`). 119곡 모두 자켓이 있다.
- 제목 출처: `data.unity3d`의 `level*` 안에 곡마다 하나씩 있는 MonoBehaviour(형식 정보 없음, `titles.rs`가 칸 순서대로 읽음). 같은 정보가 화면마다 되풀이되므로 곡을 다 찾으면 멈춘다. 곡 정보의 칸 순서는 이름, 고유 번호, **0/1 표시(글자 아님, 119곡 중 49곡이 1)**, 앨범 번호, 제목, 정렬 글자, 아티스트, 앨범, 음반사, 채보, 그림, 자켓, **표시 글자(3곡에만 있음)**, 주소, (채보 경로, 난이도) 3쌍이다. 앞의 두 칸을 잘못 읽어 49곡의 제목·난이도가 빠진 적이 있다. 닷넷판과 `-rs`판이 똑같이 틀려 서로 견주는 것으로는 드러나지 않았으니, 원본에서 `_track/<번호>/`를 세어 확인할 것.
- `_track` 번들(약 895 MiB)은 압축하지 않은 조각 하나로 되어 있다. 조각을 통째로 읽지 않고 쓸 만큼만 읽는다(`asset_file.rs`의 `Source::read`).
- 화면에 보이는 제목·아티스트는 목록과 상세 제목에만 쓴다. BMS의 `#TITLE`과 추출 폴더 이름은 전과 같다.
- `src-tauri/src/jackets/`, `src/SongRow.tsx`, `src/song-row.css`는 `-rs` 뷰어 8곳이 함께 쓰는 같은 파일이다. **한 곳만 고치지 말 것.** 게임마다 다른 것은 자켓 위치(`JacketRef`)와 제목(`ListRow`)을 정하는 부분뿐이다.
- `src-tauri/src/texture_png.rs`(Unity 텍스처 → PNG)도 `-rs` 뷰어 일곱 곳(UNBEATABLE 제외)이 같은 파일을 쓴다. 텍스처 형식을 더하거나 고치면 일곱 곳에 함께 넣는다.
- `src-tauri/src/ffmpeg_runner.rs`(FFmpeg 찾기·변환·시간 제한)는 deflate·grc·muse-dash·stargazer·startrail·unbeatable 여섯 곳이 같은 파일을 쓴다. 시간을 넘겨 FFmpeg를 끈 뒤 stderr 스레드를 `join`하지 않는다. 껍데기 exe가 띄운 자식이 파이프를 쥐고 있으면 `join`이 끝나지 않아 시간 제한이 듣지 않는다(2026-12-31에 실제로 그랬다).
- 읽는 방식: 줄은 가상 목록이 아니라 `<img loading="lazy">`로 그린다. 보이는 줄의 그림을 `http://jacket.localhost/<곡 ID>`로 요청하면 `jackets::serve`가 작업자 2개로 읽는다. 방금 보인 것이 먼저고, 한 파일은 한 작업자만 연다. 번들은 풀지 않고 필요한 조각만 읽는다.
- 줄인 그림(짧은 변 112px PNG)은 `%LOCALAPPDATA%\hwa-bms-viewer-rs\jackets\deflate`에 남아 다음 실행 때 바로 나온다. 게임 파일의 크기나 수정 시각이 바뀌면 새로 읽고, 4000장을 넘으면 오래된 것부터 지운다. 폴더를 통째로 지워도 된다.
- 화면 배치: `.workspace`의 오른쪽 칸은 `minmax(0, 1fr)`이다. `1fr`로 두면 긴 BMS 줄이 칸을 창보다 넓게 밀어내 추출·복사·저장 버튼이 잘린다(DEFLATE에서 실제로 잘려 있었다).
- 자켓을 읽지 못하면 ♪ 칸으로 두고 목록·변환·추출은 그대로 돌아간다.
- 확인: 단위 시험 44개. 실제 게임 자료로 모든 곡의 제목·아티스트·자켓을 읽어 닷넷판과 대조했고, 앱을 띄워 목록·선택·체크·중간으로 바로 내리기를 확인했다.
  - 모든 곡 표로 뽑기: `$env:JACKET_ROWS="C:\경로\rows.tsv"; cargo test --release --lib -- --nocapture`

## UI/UX · 비동기 IPC · 일괄 추출 최적화 (2026-12-31)
- **프론트엔드 반응성 (`src/App.tsx`):** `SongRow`에 `useCallback` 안정 참조 핸들러(`onSelectId`/`onCheckId`)를 연결해 체크/선택 시 변경된 줄만 리렌더. `searchBlobs`와 검색 토큰에 `.normalize("NFC").toLowerCase()` + `useDeferredValue`를 적용하고 검색어 `Escape`/지우기 버튼, 대용량 BMS/원본 `<pre>`의 `useDeferredValue`, 좌측 곡 목록 `ArrowUp`/`ArrowDown` 탐색(`scrollIntoView({ block: "nearest" })`)을 추가.
- **비동기 IPC & 일괄 추출 (`src-tauri/src/lib.rs`, `media_exporter.rs`):** `get_default_paths`, `save_text_file`, `open_folder`에 `#[tauri::command(async)]`를 적용해 창 스레드 블로킹을 제거. 모든 콘솔 서브프로세스(`ffmpeg`)의 `CREATE_NO_WINDOW`(`0x08000000`) 적용 재확인. 일괄 추출을 `rayon::ThreadPoolBuilder::new().num_threads(4)`로 제한하고 `export-progress` 이벤트(80ms 쓰로틀 + 완료 즉시 전송)로 진행 상태(`완료/전체`)를 UI에 표시.

