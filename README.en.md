[한국어](README.md) · [English](README.en.md) · [日本語](README.ja.md) · [简体中文](README.zh-CN.md)

> This is a translation of the Korean README.

# deflate-bms-viewer-rs

A standalone bundle viewer for **DEFLATE** that extracts BMS, audio and cover art.
It is a port of `deflate-bms-viewer` (built with C#/.NET 10 + Avalonia) to **Tauri v2 + Rust + React**.

## Features
- Song list: jackets on the left like the in-game list, with song title, artist and levels; search by title, artist or ID
- Searches Addressables bundles under `DEFLATE_Data\StreamingAssets\aa\StandaloneWindows64\` in priority order: `defaultlocalgroup_assets__track_*.bundle` (Build `27472588` split bundle, ~895 MiB) → `defaultlocalgroup_assets_all_*.bundle` (legacy single bundle) → `*track*.bundle` → `*.bundle`, picking the first bundle that contains songs. Instead of loading the whole file into memory, it decompresses and reads only the sections it needs.
- Groups the `Assets/_track/<ID>/...` entries in `AssetBundle.m_Container` by song.
- Reads the 9 lanes (`hihat_1~4`, `kick_left/right`, `snare_left/right`, `drop`) from SonicBloom Koreography charts and distinguishes hold notes. When the tempo info is the default (120 BPM), it recalculates the actual BPM from the spacing of the `beat` track.
- Converts charts back to `.bms` in the `#BMSEDITER_PROFILE deflate` format.
- Supports song search and difficulty filters, per-difficulty BMS preview, copy and save, and viewing the original Koreography info.
- Extracts the checked songs or the current song into `<ID>_<Title>` folders. You can choose any of: `.bms` for all difficulties, audio (`ogg` / `mp3` / `wav` / `flac`), `cover.png` and `info.json`.

## BMS Conversion Format
- `#BMSEDITER_PROFILE deflate`
- Channels: `16`, `11`, `12`, `13`, `14` (notes that overlap on the same tick move to `26` / `21` / `22` / `23` / `24`)
- `#WAV01`~`#WAV09` short notes, `#WAV0A`~`#WAV0P` hold pairs
- `#BPM01`.. extended BPM changes
- Notes are placed at 192 ticks per measure, then reduced by the greatest common divisor.

## BMS Output Rules
- **Offset:** The audio time of the first TempoSection's `startSample` (the sample the parser uses as measure 0) divided by the sample rate is used (same as the parser's time model). For songs whose BPM is rebuilt from the `beat` track, measure 0 is audio 0 s. Calling that time `T0` seconds, `#BMSEDITER_OFFSET <-T0×1000>` (ms, up to 4 decimals, omitted when 0) is written right below `#BMSEDITER_PROFILE`. The editor treats chart time = audio time + ms/1000, so chart time − audio time is the same for every note. If notes come before measure 0, whole lead-in measures are added and folded into the offset.
- **Collisions:** events that land on the same channel and slot are never overwritten. Only a measure line that collides, or whose positions 192 divisions would round, is refined to 384 or 768 divisions; if they still collide at 768 (simultaneous notes, hold end = next hold start), the hold end marker stays in place and the other event moves to a free slot 1/768 measure away. Only when no slot is free are events merged, and the count is shown as a warning.
- **1P/2P channels:** a tap moves to 2P only when its 1P slot is taken and the 2P slot is free. A hold picks its channel once, checking both the head and tail ticks and other holds on that channel, so a hold is never split between 1P and 2P. If both channels are blocked it stays on 1P and follows the collision rule above.
- **BPM table:** values equal to 1e-6 are merged and written as `#BPM01`..`#BPMFF` (255 entries). Changes that do not fit are counted in a warning.
- **Warnings and errors:** conversion warnings appear in the yellow box on the BMS tab and in the export log; charts that failed to load appear in a red box and the status bar with the reason.
- **File names:** forbidden characters (`<>:"/\|?*`) and control characters become `_`, names are cut to 120 characters and trailing spaces/dots are removed. `CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9` and `LPT1`–`LPT9` (any case, with or without extension) get a `_`, and duplicate names within one export get a number.

## Known Limitations
- For songs whose BPM is read from the `beat` track, measure 0 stays at audio 0 s and only the BPM of the opening measure is adjusted so that the first bar line falls on a measure line. The opening BPM can therefore differ from `#BPM`, and notes inside that opening measure may sit slightly off the beat lines (note timing is kept).
- Events moved by 1/768 measure differ from their true position by up to about 1/768 measure (about 2.6 ms at 120 BPM).
- If there are more than 255 distinct BPM values, the extra changes are not written; only a warning is shown.
- Sync has not yet been verified against the actual game audio.

## Tech Stack
- Tauri 2 (`tauri-plugin-dialog`)
- Rust: `rayon`, `lz4_flex`, `lzma-rs`, `texture2ddecoder`, `png`
- React 19 + TypeScript + Vite

UnityFS bundles (LZ4/LZMA), SerializedFile and TypeTree are read directly in Rust code, with no external tools.

## Requirements
- Windows
- Node.js and npm
- Rust toolchain (`cargo`) and a Tauri v2 build environment
- FFmpeg: used for audio conversion. The app looks for `C:\ffmpeg\bin\ffmpeg.exe` or an `ffmpeg.exe` on `PATH`.
- Game installation folder: the app checks the default paths first; if it finds none, pick the folder in the app.

## Build & Run
```powershell
npm install
npx tauri dev                 # Run in development mode
npx tauri build --no-bundle   # Build a single Release executable
```
The executable is created at `src-tauri\target\release\deflate-bms-viewer-rs.exe`.

## Tests
```powershell
cd src-tauri
cargo test --release -- --nocapture
```
If the game folder is not found, the tests against the real game bundle are skipped.
