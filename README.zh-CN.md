[한국어](README.md) · [English](README.en.md) · [日本語](README.ja.md) · [简体中文](README.zh-CN.md)

> 本文是韩文 README 的翻译。

# deflate-bms-viewer-rs

**DEFLATE** 专用的独立资源包 BMS · 音频 · 封面图提取查看器。
本项目是将基于 C#/.NET 10 + Avalonia 开发的 `deflate-bms-viewer` 移植到 **Tauri v2 + Rust + React** 的版本。

## 主要功能
- 曲目列表：像游戏里一样在最左侧显示封面，并列出曲名、艺术家和难度；可按曲名、艺术家或 ID 搜索。
- 按优先级搜索 `DEFLATE_Data\StreamingAssets\aa\StandaloneWindows64\` 下的 Addressables 资源包：`defaultlocalgroup_assets__track_*.bundle`（Build `27472588` 拆分包，约 895 MiB）→ `defaultlocalgroup_assets_all_*.bundle`（旧单包）→ `*track*.bundle` → `*.bundle`，并选择第一个包含曲目的资源包。不会将整个文件载入内存，只解压并读取所需的区段。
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

## BMS 输出规则
- **偏移：** 使用第一个 TempoSection 的 `startSample`（解析器作为第 0 小节的采样点）除以采样率得到的音频时刻（与解析器的时间模型一致）。由 `beat` 轨道重新推算 BPM 的歌曲，第 0 小节视为音频 0 秒。 设该时刻为 `T0` 秒，则在 `#BMSEDITER_PROFILE` 下一行写入 `#BMSEDITER_OFFSET <-T0×1000>`（毫秒，最多 4 位小数，为 0 时省略）。编辑器按 谱面时间 = 音频时间 + ms/1000 处理，因此每个音符的 谱面时间 − 音频时间 都相同。若有音符早于第 0 小节，会补整数小节的前导并计入偏移。
- **重叠处理：** 同一通道同一位置的事件不会被覆盖。仅对发生重叠、或 192 细分会使位置被取整的小节行，把细分提高到 384、768；若在 768 仍重叠（同时音符、长按结尾 = 下一长按开头），长按结尾标记保持原位，把另一事件移到相邻 1/768 小节的空位。只有找不到空位时才合并，并以警告显示数量。
- **1P/2P 通道：** 单键仅在 1P 位置已占用且 2P 位置空闲时才移到 2P。长按会同时检查头尾两个 tick 以及该通道上的其他长按区间，只选一次通道，因此一个长按不会被拆到 1P 和 2P。两个通道都被占用时留在 1P，并按上面的重叠处理。
- **BPM 表：** 按 1e-6 精度合并相同值，最多写入 `#BPM01`..`#BPMFF`（255 个）。放不下的变速会以警告显示数量。
- **警告与错误：** 转换警告显示在 BMS 标签页的黄色框和导出日志中；读取失败的谱面会连同原因显示在红色框和状态栏中。
- **文件名：** 禁用字符（`<>:"/\|?*`）和控制字符替换为 `_`，截断到 120 个字符后去掉末尾空格和句点。`CON`、`PRN`、`AUX`、`NUL`、`COM1`–`COM9`、`LPT1`–`LPT9`（不区分大小写，带不带扩展名均算）会加 `_`，同一次导出内重名的文件会加编号。

## 已知限制
- 从 `beat` 轨道读取 BPM 的歌曲，第 0 小节仍放在音频 0 秒，只调整开头小节的 BPM，使第一条横线落在小节线上。因此 `#BPM` 与开头的 BPM 可能不同，开头小节内的音符可能与拍线略有偏差（音符时机保持不变）。
- 被移动 1/768 小节的事件与原位置最多相差约 1/768 小节（120 BPM 时约 2.6 ms）。
- BPM 种类超过 255 个时，超出的变速不会输出，只显示警告。
- 尚未用实际游戏音频验证同步。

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
