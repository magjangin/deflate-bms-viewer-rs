[한국어](README.md) · [English](README.en.md) · [日本語](README.ja.md) · [简体中文](README.zh-CN.md)

> 本文是韩文 README 的翻译。

# deflate-bms-viewer-rs

**DEFLATE** 专用的独立资源包 BMS · 音频 · 封面图提取查看器。
本项目是将基于 C#/.NET 10 + Avalonia 开发的 `deflate-bms-viewer` 移植到 **Tauri v2 + Rust + React** 的版本。

## 主要功能
- 读取 `DEFLATE_Data\StreamingAssets\aa\StandaloneWindows64\defaultlocalgroup_assets_all_*.bundle`（单个约 1 GB 的资源包）。不会将整个文件载入内存，只解压并读取所需的区段。
- 将 `AssetBundle.m_Container` 中的 `Assets/_track/<ID>/...` 条目按曲目分组。
- 从 SonicBloom Koreography 谱面中读取 9 条轨道（`hihat_1~4`、`kick_left/right`、`snare_left/right`、`drop`），并区分长按音符。若速度信息为默认值（120 BPM），则根据 `beat` 音轨的间隔重新计算实际 BPM。
- 将谱面还原为 `#BMSEDITER_PROFILE deflate` 规格的 `.bms`。
- 支持曲目搜索与难度筛选、按难度预览·复制·保存 BMS，以及查看 Koreography 原始信息。
- 将勾选的曲目或当前曲目导出到 `<ID>_<Title>` 文件夹。可从全难度 `.bms`、音频（`ogg` / `mp3` / `wav` / `flac`）、`cover.png`、`info.json` 中任选所需内容。

## BMS 转换规格
- `#BMSEDITER_PROFILE deflate`
- 通道：`16`、`11`、`12`、`13`、`14`（同一 tick 上重叠时移至 `26` / `21` / `22` / `23` / `24`）
- `#WAV01`~`#WAV09` 为单键，`#WAV0A`~`#WAV0P` 为长按对
- `#BPM01`.. 扩展变速
- 按每小节 192 tick 排布后，再用最大公约数化简。

## 技术栈
- Tauri 2（`tauri-plugin-dialog`）
- Rust：`rayon`、`lz4_flex`、`lzma-rs`、`texture2ddecoder`、`png`
- React 19 + TypeScript + Vite

UnityFS 资源包（LZ4/LZMA）、SerializedFile 和 TypeTree 均由 Rust 代码直接读取，无需外部工具。

## 环境要求
- Windows
- Node.js 和 npm
- Rust 工具链（`cargo`）和 Tauri v2 构建环境
- FFmpeg：用于音频转换。会查找 `C:\ffmpeg\bin\ffmpeg.exe` 或 `PATH` 中的 `ffmpeg.exe`。
- 游戏安装目录：应用会先查找默认路径，找不到时在应用中手动选择即可。

## 构建与运行
```powershell
npm install
npx tauri dev                 # 以开发模式运行
npx tauri build --no-bundle   # 生成 Release 单文件可执行程序
```
可执行文件会生成在 `src-tauri\target\release\deflate-bms-viewer-rs.exe`。

## 测试
```powershell
cd src-tauri
cargo test --release -- --nocapture
```
如果找不到游戏文件夹，将跳过针对实际游戏资源包的测试。
