use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rayon::prelude::*;

use crate::bms_exporter;
use crate::bundle_service::{self, BundleSession};
use crate::models::{ExtractBatchResult, ExtractOptions, SongEntry, SongExportResult};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

const FFMPEG_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_FFMPEG_STDERR_BYTES: usize = 64 * 1024;

struct TempFileGuard {
    path: PathBuf,
    active: bool,
}

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn defuse(mut self) {
        self.active = false;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn sibling_temp_path(target: &Path, ext: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut os = OsString::from(target.as_os_str());
    os.push(format!(".tmp_{}_{}.{ext}", std::process::id(), seq));
    PathBuf::from(os)
}

/// 대상과 같은 디렉터리에 임시 파일을 쓴 뒤 `fs::rename`으로 원자적 교체한다.
/// 실패하거나 중간에 중단되면 임시 파일을 정리한다.
pub(crate) fn write_atomic(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temp = TempFileGuard::new(sibling_temp_path(target, "part"));
    fs::write(temp.path(), bytes)?;
    fs::rename(temp.path(), target)?;
    temp.defuse();
    Ok(())
}

fn unique_temp_path(ext: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "deflate_bms_rs_{}_{}_{}.{}",
        std::process::id(),
        ts,
        seq,
        ext
    ))
}

pub fn find_ffmpeg() -> Option<PathBuf> {
    let c_default = PathBuf::from(r"C:\ffmpeg\bin\ffmpeg.exe");
    if c_default.is_file() {
        return Some(c_default);
    }
    if let Ok(path_env) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let cand = dir.join("ffmpeg.exe");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let base = PathBuf::from(local);
        for sub in [
            r"DeflateBmsViewer\ffmpeg\ffmpeg.exe",
            r"MuseDashBmsViewer\ffmpeg\ffmpeg.exe",
            r"MuseDashBgmTool\ffmpeg\ffmpeg.exe",
            r"YouTubeTool\ffmpeg\ffmpeg.exe",
        ] {
            let cand = base.join(sub);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

/// 파일·폴더 이름을 Windows/macOS/Linux 모두에서 안전하게 만든다.
/// - 금지 문자(`<>:"/\|?*`)와 제어 문자 → `_`
/// - 120자 제한 후 끝의 공백·마침표 제거, 비면 기본 이름
/// - 예약 장치 이름(CON, PRN, AUX, NUL, COM1-9, LPT1-9; 대소문자·확장자 무관)은 이름 뒤에 `_`
pub fn sanitize_file_name(name: &str) -> String {
    let invalid = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    let mut s: String = name
        .chars()
        .map(|c| {
            if invalid.contains(&c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    if s.chars().count() > 120 {
        s = s.chars().take(120).collect();
    }
    s = s
        .trim()
        .trim_end_matches(['.', ' '])
        .to_string();
    if s.is_empty() {
        s = "untitled".to_string();
    }
    if is_reserved_device_name(&s) {
        let stem_end = s.find('.').unwrap_or(s.len());
        s.insert(stem_end, '_');
    }
    s
}

/// Windows 예약 장치 이름인지 (`con`, `Com7.bms`, `LPT9.txt` 등)
fn is_reserved_device_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    match (stem.get(..3), stem.get(3..)) {
        (Some("COM" | "LPT"), Some(n)) => {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        }
        _ => false,
    }
}

pub fn convert_fsb_with_ffmpeg(
    ffmpeg: &Path,
    fsb_path: &Path,
    output_path: &Path,
    format: &str,
) -> Result<(), String> {
    let mut cmd = Command::new(ffmpeg);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(fsb_path)
        .arg("-vn");

    match format {
        "mp3" => {
            cmd.args(["-c:a", "libmp3lame", "-b:a", "320k"]);
        }
        "wav" => {
            cmd.args(["-c:a", "pcm_s16le"]);
        }
        "flac" => {
            cmd.args(["-c:a", "flac"]);
        }
        _ => {
            cmd.args(["-c:a", "libvorbis", "-q:a", "8"]);
        }
    }
    cmd.arg(output_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    run_command_with_timeout(&mut cmd, FFMPEG_TIMEOUT, &format!("FFmpeg 변환 ({format})"))
}

fn run_command_with_timeout(
    cmd: &mut Command,
    timeout: Duration,
    label: &str,
) -> Result<(), String> {
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("{label} 실행 실패: {e}"))?;

    let stderr_handle = child.stderr.take().map(|mut err| {
        thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = err
                .by_ref()
                .take(MAX_FFMPEG_STDERR_BYTES as u64)
                .read_to_end(&mut buf);
            let _ = std::io::copy(&mut err, &mut std::io::sink());
            buf
        })
    });

    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    if let Some(h) = stderr_handle {
                        let _ = h.join();
                    }
                    return Err(format!(
                        "{label} 시간 초과 ({}초)",
                        timeout.as_secs()
                    ));
                }
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(h) = stderr_handle {
                    let _ = h.join();
                }
                return Err(format!("{label} 대기 실패: {e}"));
            }
        }
    };

    let stderr_bytes = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    if !status.success() {
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        return Err(format!("{label} 실패: {}", stderr.trim()));
    }
    Ok(())
}

fn temp_audio_path(out_base: &Path, ext: &str) -> PathBuf {
    sibling_temp_path(out_base, ext)
}

fn write_audio_formats(
    fsb_bytes: &[u8],
    ffmpeg: &Path,
    out_base: &Path,
    formats: &[String],
    warnings: &mut Vec<String>,
) -> Result<Vec<String>, String> {
    let temp_fsb = TempFileGuard::new(unique_temp_path("fsb"));
    fs::write(temp_fsb.path(), fsb_bytes).map_err(|e| format!("임시 FSB 저장 실패: {e}"))?;

    let mut written = Vec::new();
    let mut seen_formats = HashSet::new();
    for fmt in formats {
        let f = fmt.trim().to_ascii_lowercase();
        if !matches!(f.as_str(), "ogg" | "mp3" | "wav" | "flac") {
            continue;
        }
        if !seen_formats.insert(f.clone()) {
            continue;
        }
        let out_path = out_base.with_extension(&f);
        let temp_out = TempFileGuard::new(temp_audio_path(out_base, &f));
        if let Err(e) = convert_fsb_with_ffmpeg(ffmpeg, temp_fsb.path(), temp_out.path(), &f) {
            warnings.push(e);
            continue;
        }
        if let Err(e) = fs::rename(temp_out.path(), &out_path) {
            warnings.push(format!("음원 파일 저장 실패 ({f}): {e}"));
            continue;
        }
        temp_out.defuse();
        written.push(out_path.to_string_lossy().to_string());
    }

    Ok(written)
}

fn export_single_song(
    session: &BundleSession,
    song: &SongEntry,
    out_root: &Path,
    options: &ExtractOptions,
    ffmpeg: Option<&Path>,
    folder_name: String,
) -> SongExportResult {
    let mut exported_files = Vec::new();
    let mut warnings = Vec::new();
    let mut bms_count = 0usize;

    let dir = out_root.join(folder_name);
    let created_dir = !dir.exists();
    if let Err(e) = fs::create_dir_all(&dir) {
        return SongExportResult {
            song_id: song.id.clone(),
            title: song.title.clone(),
            output_dir: dir.to_string_lossy().to_string(),
            exported_files,
            bms_count: 0,
            warnings,
            error: Some(format!("출력 폴더 생성 실패: {e}")),
        };
    }

    // 1. 커버 PNG
    if options.include_cover {
        if let Some(png_bytes) = bundle_service::extract_cover_png(session, song) {
            let p = dir.join("cover.png");
            match write_atomic(&p, &png_bytes) {
                Ok(()) => exported_files.push(p.to_string_lossy().to_string()),
                Err(e) => warnings.push(format!("cover.png 저장에 실패했습니다: {e}")),
            }
        } else {
            warnings.push("커버 이미지를 찾지 못했습니다.".into());
        }
    }

    // 2. 오디오 FSB5 → FFmpeg 변환
    if !options.formats.is_empty() {
        if let Some(fsb_bytes) = bundle_service::extract_audio_fsb(session, song) {
            if let Some(ff) = ffmpeg {
                match write_audio_formats(
                    &fsb_bytes,
                    ff,
                    &dir.join("music"),
                    &options.formats,
                    &mut warnings,
                ) {
                    Ok(files) => exported_files.extend(files),
                    Err(e) => warnings.push(e),
                }
            } else {
                warnings.push("FFmpeg를 찾지 못해 음원 변환을 건너뛰었습니다.".into());
            }
        } else {
            warnings.push("본곡 AudioClip을 찾지 못했습니다.".into());
        }
    }

    // 3. 전 난이도 BMS
    let mut chart_summaries = Vec::new();
    if options.include_bms || options.include_info {
        let mut used = HashSet::new();
        for slot in &song.charts {
            match bundle_service::load_chart(session, song, slot) {
                Ok(chart) => {
                    chart_summaries.push(serde_json::json!({
                        "name": slot.name,
                        "difficulty": slot.difficulty,
                        "sampleRate": chart.sample_rate,
                        "initialBpm": chart.initial_bpm,
                        "durationSec": chart.duration_sec,
                        "totalNotes": chart.notes.len(),
                        "tapCount": chart.tap_count(),
                        "holdCount": chart.hold_count(),
                        "lanes": chart.lane_names,
                    }));

                    if options.include_bms {
                        let bms = bms_exporter::to_bms_report(&chart, Some(&song.title));
                        for w in &bms.warnings {
                            warnings.push(format!("차트 '{}': {w}", slot.name));
                        }
                        let bms = bms.text;
                        let base = sanitize_file_name(&slot.name);
                        let mut candidate = format!("{base}.bms");
                        let mut dup = 2;
                        while !used.insert(candidate.to_ascii_lowercase()) {
                            candidate = format!("{base}_{dup}.bms");
                            dup += 1;
                        }
                        let p = dir.join(&candidate);
                        match write_atomic(&p, bms.as_bytes()) {
                            Ok(()) => {
                                exported_files.push(p.to_string_lossy().to_string());
                                bms_count += 1;
                            }
                            Err(e) => warnings.push(format!("{candidate} 저장 실패: {e}")),
                        }
                    }
                }
                Err(e) => warnings.push(format!("{} 파싱 실패: {e}", slot.name)),
            }
        }
    }

    let info_only = !options.include_bms && !options.include_cover && options.formats.is_empty();

    // 4. info.json (다른 산출물이 있거나 info.json 단독 추출일 때만 생성)
    if options.include_info && (!exported_files.is_empty() || info_only) {
        let info_obj = serde_json::json!({
            "id": song.id,
            "title": song.title,
            "coverContainerPath": song.cover_container_path,
            "audioContainerPath": song.audio_container_path,
            "charts": chart_summaries,
        });
        match serde_json::to_string_pretty(&info_obj) {
            Ok(json) => {
                let p = dir.join("info.json");
                match write_atomic(&p, json.as_bytes()) {
                    Ok(()) => exported_files.push(p.to_string_lossy().to_string()),
                    Err(e) => warnings.push(format!("info.json 저장 실패: {e}")),
                }
            }
            Err(e) => warnings.push(format!("info.json 직렬화 실패: {e}")),
        }
    }

    if exported_files.is_empty() {
        if created_dir {
            let _ = fs::remove_dir(&dir);
        }
        return SongExportResult {
            song_id: song.id.clone(),
            title: song.title.clone(),
            output_dir: dir.to_string_lossy().to_string(),
            exported_files,
            bms_count: 0,
            warnings: warnings.clone(),
            error: Some(if warnings.is_empty() {
                "추출할 파일이 없습니다.".into()
            } else {
                warnings.join("; ")
            }),
        };
    }

    SongExportResult {
        song_id: song.id.clone(),
        title: song.title.clone(),
        output_dir: dir.to_string_lossy().to_string(),
        exported_files,
        bms_count,
        warnings,
        error: None,
    }
}

#[allow(dead_code)]
pub fn export_batch(
    session: &BundleSession,
    songs: &[SongEntry],
    out_root: &Path,
    options: &ExtractOptions,
) -> ExtractBatchResult {
    export_batch_with_progress(session, songs, out_root, options, |_, _| {})
}

pub fn export_batch_with_progress(
    session: &BundleSession,
    songs: &[SongEntry],
    out_root: &Path,
    options: &ExtractOptions,
    on_progress: impl Fn(usize, usize) + Sync,
) -> ExtractBatchResult {
    let started = Instant::now();
    let ffmpeg = find_ffmpeg();
    let total = songs.len();

    // 곡 폴더 이름을 한 번의 추출 안에서 대소문자 무시로 중복 제거한다.
    let mut used = HashSet::new();
    let folder_names: Vec<String> = songs
        .iter()
        .map(|s| {
            let base = sanitize_file_name(&format!("{}_{}", s.id, s.title));
            let mut cand = base.clone();
            let mut n = 2;
            while !used.insert(cand.to_ascii_lowercase()) {
                cand = format!("{base} ({n})");
                n += 1;
            }
            cand
        })
        .collect();

    let done = AtomicUsize::new(0);
    let run_items = || {
        songs
            .par_iter()
            .zip(folder_names.into_par_iter())
            .map(|(s, folder)| {
                let res =
                    export_single_song(session, s, out_root, options, ffmpeg.as_deref(), folder);
                let cur = done.fetch_add(1, Ordering::Relaxed) + 1;
                on_progress(cur, total);
                res
            })
            .collect::<Vec<SongExportResult>>()
    };

    // SMR HDD 병렬 쓰기 폭주를 줄이기 위해 추출 전용 풀을 4개 워커로 제한한다.
    let results: Vec<SongExportResult> = match rayon::ThreadPoolBuilder::new().num_threads(4).build()
    {
        Ok(pool) => pool.install(run_items),
        Err(_) => run_items(),
    };

    let succeeded = results.iter().filter(|r| r.error.is_none()).count();
    let failed = results.len() - succeeded;

    ExtractBatchResult {
        total: results.len(),
        succeeded,
        failed,
        duration_ms: started.elapsed().as_millis(),
        results,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_handles_reserved_device_names_case_insensitively() {
        for n in [
            "CON", "prn", "Aux", "nul", "CONIN$", "conout$", "COM1", "com5", "Com9", "LPT1",
            "lpt3", "LPT9",
        ] {
            let s = sanitize_file_name(n);
            assert_ne!(s.to_ascii_uppercase(), n.to_ascii_uppercase(), "{n}");
            assert!(!is_reserved_device_name(&s), "{n} -> {s}");
        }
        assert_eq!(sanitize_file_name("com7.bms"), "com7_.bms");
        assert_eq!(sanitize_file_name("COM10"), "COM10");
        assert_eq!(sanitize_file_name("CONSOLE"), "CONSOLE");
        assert_eq!(sanitize_file_name("a:b?c*"), "a_b_c_");
        assert_eq!(sanitize_file_name("  trailing. . "), "trailing");
        assert_eq!(sanitize_file_name("..."), "untitled");
        assert_eq!(sanitize_file_name(&"가".repeat(200)).chars().count(), 120);
    }

    #[test]
    fn write_atomic_replaces_target_and_leaves_no_temp_files() {
        let dir = std::env::temp_dir().join(format!(
            "deflate_bms_rs_atomic_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("chart.bms");
        write_atomic(&target, b"first").unwrap();
        write_atomic(&target, b"second").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"second");
        let left: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left.len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn temp_file_guard_removes_file_unless_defused() {
        let dir = std::env::temp_dir();
        let dropped = dir.join(format!("deflate_bms_rs_guard_drop_{}.tmp", std::process::id()));
        fs::write(&dropped, b"x").unwrap();
        {
            let _g = TempFileGuard::new(dropped.clone());
        }
        assert!(!dropped.exists());

        let kept = dir.join(format!("deflate_bms_rs_guard_keep_{}.tmp", std::process::id()));
        fs::write(&kept, b"y").unwrap();
        {
            let g = TempFileGuard::new(kept.clone());
            g.defuse();
        }
        assert!(kept.exists());
        let _ = fs::remove_file(&kept);
    }
}
