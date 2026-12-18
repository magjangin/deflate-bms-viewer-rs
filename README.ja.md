[한국어](README.md) · [English](README.en.md) · [日本語](README.ja.md) · [简体中文](README.zh-CN.md)

> この文書は韓国語 README の翻訳です。

# deflate-bms-viewer-rs

**DEFLATE** 専用のスタンドアロン・バンドル BMS・音源・カバーアート抽出ビューアです。
C#/.NET 10 + Avalonia で作られた `deflate-bms-viewer` を **Tauri v2 + Rust + React** に移植したバージョンです。

## 主な機能
- `DEFLATE_Data\StreamingAssets\aa\StandaloneWindows64\defaultlocalgroup_assets_all_*.bundle`（約 1 GB のバンドル 1 つ）を読み込みます。ファイル全体をメモリに載せず、必要な区間だけを展開して読み込みます。
- `AssetBundle.m_Container` の `Assets/_track/<ID>/...` 項目を楽曲ごとにまとめます。
- SonicBloom Koreography 譜面から 9 つのレーン（`hihat_1~4`、`kick_left/right`、`snare_left/right`、`drop`）を読み込み、ホールドノーツを区別します。テンポ情報が既定値（120 BPM）の場合は、`beat` トラックの間隔から実際の BPM を再計算します。
- 譜面を `#BMSEDITER_PROFILE deflate` 仕様の `.bms` に戻します。
- 楽曲の検索・難易度フィルター、難易度別の BMS プレビュー・コピー・保存、Koreography の元情報の表示に対応しています。
- チェックした楽曲または現在の楽曲を `<ID>_<Title>` フォルダに抽出します。全難易度の `.bms`、音源（`ogg` / `mp3` / `wav` / `flac`）、`cover.png`、`info.json` のうち、必要なものを選べます。

## BMS 変換仕様
- `#BMSEDITER_PROFILE deflate`
- チャンネル: `16`、`11`、`12`、`13`、`14`（同じティックで重なる場合は `26` / `21` / `22` / `23` / `24` に回します）
- `#WAV01`~`#WAV09` は単ノーツ、`#WAV0A`~`#WAV0P` はホールドのペア
- `#BPM01`.. による拡張 BPM 変化
- 1 小節あたり 192 ティックで配置したあと、最大公約数で約分します。

## 技術スタック
- Tauri 2（`tauri-plugin-dialog`）
- Rust: `rayon`, `lz4_flex`, `lzma-rs`, `texture2ddecoder`, `png`
- React 19 + TypeScript + Vite

UnityFS バンドル（LZ4/LZMA）、SerializedFile、TypeTree は外部ツールを使わず、Rust のコードで直接読み込みます。

## 必要環境
- Windows
- Node.js と npm
- Rust ツールチェーン（`cargo`）と Tauri v2 のビルド環境
- FFmpeg: 音源の変換に使います。`C:\ffmpeg\bin\ffmpeg.exe` または `PATH` 上にある `ffmpeg.exe` を探します。
- ゲームのインストールフォルダ: アプリが既定のパスを先に探します。見つからない場合は、アプリ上で直接選択してください。

## ビルドと実行
```powershell
npm install
npx tauri dev                 # 開発モードで実行
npx tauri build --no-bundle   # Release の単一実行ファイルを作成
```
実行ファイルは `src-tauri\target\release\deflate-bms-viewer-rs.exe` に作成されます。

## テスト
```powershell
cd src-tauri
cargo test --release -- --nocapture
```
ゲームフォルダが見つからない場合、実際のゲームバンドルを使うテストはスキップされます。
