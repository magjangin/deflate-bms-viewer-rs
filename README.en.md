[한국어](README.md) · [English](README.en.md) · [日本語](README.ja.md) · [简体中文](README.zh-CN.md)

> This is a translation of the Korean README.

# deflate-bms-viewer-rs

A standalone bundle viewer for **DEFLATE** that extracts BMS, audio and cover art.
It is a port of `deflate-bms-viewer` (built with C#/.NET 10 + Avalonia) to **Tauri v2 + Rust + React**.

## Features
- Reads `DEFLATE_Data\StreamingAssets\aa\StandaloneWindows64\defaultlocalgroup_assets_all_*.bundle` (a single bundle of about 1 GB). Instead of loading the whole file into memory, it decompresses and reads only the sections it needs.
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
