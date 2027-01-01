mod beat_line_tempo;
mod bms_exporter;
mod bundle_service;
mod ffmpeg_runner;
mod jackets;
mod media_exporter;
mod models;
mod texture_png;
mod titles;
mod unity_bundle;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rayon::prelude::*;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportProgressEvent {
    done: usize,
    total: usize,
}

use bundle_service::BundleSession;
use models::{
    ChartViewItem, ExtractBatchResult, ExtractOptions, IndexResponse, SongDetailResponse, SongEntry,
};

struct AppState {
    session: Mutex<Option<Arc<BundleSession>>>,
    songs_by_id: Mutex<HashMap<String, SongEntry>>,
    scan_gen: AtomicU64,
}

#[tauri::command(async)]
fn get_default_paths() -> (String, Option<String>) {
    let ff = ffmpeg_runner::find().map(|p| p.to_string_lossy().to_string());
    (bundle_service::DEFAULT_GAME_PATH.to_string(), ff)
}

#[tauri::command]
async fn load_library(
    state: State<'_, AppState>,
    path: Option<String>,
) -> Result<IndexResponse, String> {
    let game_root = path
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| bundle_service::DEFAULT_GAME_PATH.to_string());
    let gen = state.scan_gen.fetch_add(1, Ordering::AcqRel) + 1;
    let game_root_clone = game_root.clone();

    let (session, songs, duration_ms) = tauri::async_runtime::spawn_blocking(move || {
        let started = Instant::now();
        let (session, songs) = bundle_service::open_library_bundle(&game_root_clone)?;
        let elapsed = started.elapsed().as_millis();
        Ok::<_, String>((Arc::new(session), songs, elapsed))
    })
    .await
    .map_err(|e| format!("인덱싱 스레드 오류: {e}"))??;

    let bundle_path_str = session.bundle_path.to_string_lossy().to_string();
    let total_songs = songs.len();
    let total_charts: usize = songs.iter().map(|s| s.charts.len()).sum();

    // 더 최신 스캔이 시작됐으면 오래된 스캔 결과로 백엔드 상태를 덮어쓰지 않는다.
    if state.scan_gen.load(Ordering::Acquire) == gen {
        let mut s_guard = state.session.lock().unwrap_or_else(|e| e.into_inner());
        if state.scan_gen.load(Ordering::Acquire) == gen {
            *s_guard = Some(session);
            let mut map = state.songs_by_id.lock().unwrap_or_else(|e| e.into_inner());
            map.clear();
            for s in &songs {
                map.insert(s.id.clone(), s.clone());
            }
        }
    }

    Ok(IndexResponse {
        game_root,
        bundle_path: bundle_path_str,
        total_songs,
        total_charts,
        duration_ms,
        songs,
    })
}

#[tauri::command]
async fn load_song_detail(
    state: State<'_, AppState>,
    song_id: String,
) -> Result<SongDetailResponse, String> {
    let session = {
        state
            .session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or("먼저 게임 폴더를 스캔하세요.")?
    };
    let song = {
        let map = state.songs_by_id.lock().unwrap_or_else(|e| e.into_inner());
        map.get(&song_id)
            .cloned()
            .ok_or_else(|| format!("곡을 찾을 수 없습니다: {song_id}"))?
    };

    tauri::async_runtime::spawn_blocking(move || {
        let started = Instant::now();

        let cover_data_url = bundle_service::extract_cover_png(&session, &song)
            .map(|png| bundle_service::cover_to_data_url(&png));

        // 실패한 차트는 목록에서 사라지지 않도록 (난이도, 오류)로 모아 UI에 보여 준다.
        let results: Vec<Result<ChartViewItem, String>> = song
            .charts
            .par_iter()
            .map(|slot| {
                let chart = bundle_service::load_chart(&session, &song, slot)
                    .map_err(|e| format!("{} ({}): {e}", slot.name, slot.difficulty))?;
                let bms = bms_exporter::to_bms_report(&chart, Some(&song.title));
                let tap_count = chart.tap_count();
                let hold_count = chart.hold_count();
                let bpm_change_count = chart.bpm_events.len().saturating_sub(1);
                Ok(ChartViewItem {
                    name: slot.name.clone(),
                    difficulty: slot.difficulty.clone(),
                    sample_rate: chart.sample_rate,
                    initial_bpm: chart.initial_bpm,
                    duration_sec: chart.duration_sec,
                    total_notes: chart.notes.len(),
                    tap_count,
                    hold_count,
                    lane_names: chart.lane_names,
                    bpm_change_count,
                    bms_text: bms.text,
                    raw_preview_text: chart.raw_preview_text,
                    bms_warnings: bms.warnings,
                })
            })
            .collect();
        let mut chart_items: Vec<ChartViewItem> = Vec::with_capacity(results.len());
        let mut chart_errors: Vec<String> = Vec::new();
        for r in results {
            match r {
                Ok(item) => chart_items.push(item),
                Err(e) => chart_errors.push(e),
            }
        }

        Ok(SongDetailResponse {
            song_id: song.id,
            cover_data_url,
            charts: chart_items,
            chart_errors,
            load_ms: started.elapsed().as_millis(),
        })
    })
    .await
    .map_err(|e| format!("곡 로드 스레드 오류: {e}"))?
}

#[tauri::command]
async fn export_songs(
    app: AppHandle,
    state: State<'_, AppState>,
    song_ids: Vec<String>,
    output_dir: String,
    options: ExtractOptions,
) -> Result<ExtractBatchResult, String> {
    if output_dir.trim().is_empty() {
        return Err("출력 폴더를 선택하세요.".into());
    }
    let session = {
        state
            .session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or("먼저 게임 폴더를 스캔하세요.")?
    };
    let songs: Vec<SongEntry> = {
        let map = state.songs_by_id.lock().unwrap_or_else(|e| e.into_inner());
        let mut seen = HashSet::new();
        song_ids
            .iter()
            .filter(|id| seen.insert(id.as_str()))
            .filter_map(|id| map.get(id).cloned())
            .collect()
    };
    if songs.is_empty() {
        return Err("추출할 곡이 없습니다.".into());
    }
    let out_path = PathBuf::from(output_dir.trim());

    tauri::async_runtime::spawn_blocking(move || {
        let last_emit = Mutex::new(None::<Instant>);
        media_exporter::export_batch_with_progress(
            &session,
            &songs,
            &out_path,
            &options,
            |done, total| {
                let should_emit = {
                    let mut last = last_emit.lock().unwrap_or_else(|e| e.into_inner());
                    let now = Instant::now();
                    if done >= total
                        || last.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(80))
                    {
                        *last = Some(now);
                        true
                    } else {
                        false
                    }
                };
                if should_emit {
                    let _ = app.emit("export-progress", ExportProgressEvent { done, total });
                }
            },
        )
    })
    .await
    .map_err(|e| format!("추출 스레드 오류: {e}"))
}

#[tauri::command(async)]
fn save_text_file(path: String, content: String) -> Result<usize, String> {
    let target = path.trim();
    if target.is_empty() {
        return Err("저장 경로가 비어 있습니다.".into());
    }
    let bytes = content.as_bytes();
    media_exporter::write_atomic(Path::new(target), bytes)
        .map_err(|e| format!("파일 저장 실패: {e}"))?;
    Ok(bytes.len())
}

#[tauri::command(async)]
fn open_folder(path: String) -> Result<(), String> {
    let p = Path::new(path.trim());
    if !p.is_dir() {
        return Err(format!("폴더가 존재하지 않습니다: {path}"));
    }
    Command::new("explorer")
        .arg(p)
        .spawn()
        .map_err(|e| format!("탐색기 실행 실패: {e}"))?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState {
            session: Mutex::new(None),
            songs_by_id: Mutex::new(HashMap::new()),
            scan_gen: AtomicU64::new(0),
        })
        .register_asynchronous_uri_scheme_protocol(jackets::SCHEME, {
            let loader = jackets::JacketLoader::new("deflate");
            move |context, request, responder| {
                let state = context.app_handle().state::<AppState>();
                jackets::serve(&loader, &request, responder, |id| {
                    let songs = state.songs_by_id.lock().unwrap_or_else(|e| e.into_inner());
                    songs.get(id)?.row.jacket.clone()
                });
            }
        })
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            get_default_paths,
            load_library,
            load_song_detail,
            export_songs,
            save_text_file,
            open_folder
        ])
        .run(tauri::generate_context!())
        .expect("DEFLATE BMS Viewer RS 실행 중 오류가 발생했습니다.");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_real_deflate_bundle_index_and_bms() {
        if bundle_service::find_main_bundle(bundle_service::DEFAULT_GAME_PATH).is_none() {
            println!("Skipping real DEFLATE bundle test: game folder not found");
            return;
        }

        let t0 = Instant::now();
        let (session, songs) =
            bundle_service::open_library_bundle(bundle_service::DEFAULT_GAME_PATH)
                .expect("번들 열기 실패");
        let elapsed_ms = t0.elapsed().as_millis();
        let bundle_path = &session.bundle_path;

        let total_charts: usize = songs.iter().map(|s| s.charts.len()).sum();
        println!(
            "[DEFLATE RS 실측] 총 {}곡, 차트 {}개 — 인덱싱 {} ms (번들: {})",
            songs.len(),
            total_charts,
            elapsed_ms,
            bundle_path.display()
        );
        assert!(songs.len() >= 100, "songs={}", songs.len());
        assert!(total_charts >= 200, "total_charts={}", total_charts);

        let sample = songs
            .iter()
            .find(|s| s.id.eq_ignore_ascii_case("074"))
            .or_else(|| songs.first())
            .expect("샘플 곡 없음");

        let t1 = Instant::now();
        let cover_song = songs
            .iter()
            .find(|s| s.cover_path_id.is_some())
            .expect("커버가 있는 곡 없음");
        let cover = bundle_service::extract_cover_png(&session, cover_song);
        assert!(cover.is_some(), "커버 PNG 디코딩 실패: {}", cover_song.id);
        let cover_len = cover.unwrap().len();

        let fsb = bundle_service::extract_audio_fsb(&session, sample);
        assert!(fsb.is_some(), "오디오 FSB5 추출 실패: {}", sample.id);
        let fsb_len = fsb.unwrap().len();

        assert!(!sample.charts.is_empty(), "차트 없음: {}", sample.id);
        let mut first_bms_bytes = 0usize;
        for (idx, slot) in sample.charts.iter().enumerate() {
            let chart = bundle_service::load_chart(&session, sample, slot).expect("차트 파싱 실패");
            let bms = bms_exporter::to_bms(&chart, Some(&sample.title));
            assert!(bms.contains("#BMSEDITER_PROFILE deflate"));
            assert!(bms.contains("#TITLE"));
            assert!(bms.contains("#BPM"));
            assert!(!chart.notes.is_empty(), "노트가 비어 있음: {}", slot.name);
            if idx == 0 {
                first_bms_bytes = bms.len();
            }
            println!(
                "  - [{}] {}: BPM={:.2}, Notes={} (Tap={}, Hold={}), Lanes={}, BMS={} B",
                slot.difficulty,
                slot.name,
                chart.initial_bpm,
                chart.notes.len(),
                chart.tap_count(),
                chart.hold_count(),
                chart.lane_names.len(),
                bms.len()
            );
        }

        println!(
            "[DEFLATE RS 실측] 샘플 '{} - {}' (난이도 {}개, 첫 난이도 BMS {}바이트, FSB5 {}바이트) / 커버 샘플 '{} - {}' ({}바이트 PNG) — {} ms",
            sample.id,
            sample.title,
            sample.charts.len(),
            first_bms_bytes,
            fsb_len,
            cover_song.id,
            cover_song.title,
            cover_len,
            t1.elapsed().as_millis()
        );
    }
}
