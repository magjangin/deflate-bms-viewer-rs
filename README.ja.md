[한국어](README.md) · [English](README.en.md) · [日本語](README.ja.md) · [简体中文](README.zh-CN.md)

> この文書は韓国語 README の翻訳です。

# deflate-bms-viewer-rs

**DEFLATE** 専用のスタンドアロン・バンドル BMS・音源・カバーアート抽出ビューアです。
C#/.NET 10 + Avalonia で作られた `deflate-bms-viewer` を **Tauri v2 + Rust + React** に移植したバージョンです。

## 主な機能
- 曲リスト：ゲーム画面のように左端にジャケットを表示し、曲名・アーティスト・難易度も並びます。曲名・アーティスト・IDで検索できます。
- `DEFLATE_Data\StreamingAssets\aa\StandaloneWindows64\` 配下の Addressables バンドルを `defaultlocalgroup_assets__track_*.bundle`（Build `27472588` 分割バンドル、約 895 MiB）→ `defaultlocalgroup_assets_all_*.bundle`（旧単一バンドル）→ `*track*.bundle` → `*.bundle` の順に探索し、楽曲が見つかった最初のバンドルを読み込みます。ファイル全体をメモリに載せず、必要な区間だけを展開して読み込みます。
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

## BMS 出力ルール
- **オフセット:** 最初の TempoSection の `startSample`（パーサーが小節 0 とするサンプル）をサンプルレートで割った音源時刻を使います（パーサーの時間モデルと同じ）。`beat` トラックから BPM を再計算した曲は、小節 0 を音源 0 秒とします。 この時刻を `T0` 秒とすると、`#BMSEDITER_PROFILE` の直後に `#BMSEDITER_OFFSET <-T0×1000>`（ms、小数 4 桁まで、0 なら省略）を書きます。エディタではチャート時間 = 音源時間 + ms/1000 なので、すべてのノートでチャート時間 − 音源時間が同じ値になります。小節 0 より前のノートがある場合は整数小節のリードインを付け、オフセットに反映します。
- **重なりの処理:** 同じチャンネル・同じ位置のイベントは上書きしません。重なる、または 192 分割では位置が丸められる小節行だけ 384 → 768 分割に細かくし、768 でも重なる場合（同時ノート、ホールド終端 = 次のホールド始点）はホールド終端マーカーをその場に残し、もう一方を 1/768 小節隣の空き位置へ移します。空きがない場合のみ統合し、件数を警告で表示します。
- **1P/2P チャンネル:** タップは 1P の位置が埋まっていて 2P が空いているときだけ 2P に回します。ホールドは始点・終点の両ティックと同じチャンネルの他のホールド区間を見てチャンネルを一度だけ決めるので、1 つのホールドが 1P と 2P に分かれることはありません。両方ふさがっている場合は 1P に置き、上の重なり処理に従います。
- **BPM テーブル:** 1e-6 単位で同じ値をまとめ、`#BPM01`..`#BPMFF`（255 個）まで書きます。収まらない変更は件数を警告で表示します。
- **警告・エラー表示:** 変換警告は BMS タブの黄色いボックスと抽出ログに、読み込めなかった譜面は赤いボックスとステータスバーに理由付きで表示されます。
- **ファイル名:** 禁止文字（`<>:"/\|?*`）と制御文字は `_` に置き換え、120 文字で切ってから末尾の空白・ピリオドを削除します。`CON`・`PRN`・`AUX`・`NUL`・`COM1`–`COM9`・`LPT1`–`LPT9`（大文字小文字・拡張子を問わない）には `_` を付け、1 回の抽出内で重複する名前には番号を付けます。

## 既知の制限
- `beat` トラックから BPM を読み取った曲は、小節 0 を音源 0 秒に置いたまま、最初の横線が小節線に重なるよう冒頭の小節の BPM だけを調整します。そのため `#BPM` と冒頭の BPM が異なることがあり、冒頭の小節内のノートは拍線から少しずれる場合があります（ノートのタイミングは保たれます）。
- 1/768 小節ずらしたイベントは本来の位置と最大約 1/768 小節（120 BPM で約 2.6 ms）ずれます。
- BPM の種類が 255 を超えると、超過分の変更は出力されず警告のみ表示されます。
- 実際のゲーム音源での同期検証はまだ行っていません。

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
