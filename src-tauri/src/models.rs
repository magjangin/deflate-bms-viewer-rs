use std::collections::HashMap;
use serde::{Deserialize, Serialize};

use crate::jackets::ListRow;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartSlot {
    pub name: String,
    pub difficulty: String,
    pub koreo_path_id: i64,
    pub container_path: String,
    pub split_track_path_ids: HashMap<String, i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongEntry {
    pub id: String,
    pub title: String,
    pub bundle_path: String,
    pub charts: Vec<ChartSlot>,
    pub cover_path_id: Option<i64>,
    pub cover_container_path: Option<String>,
    pub audio_path_id: Option<i64>,
    pub audio_container_path: Option<String>,
    /// 곡 목록에 보일 것
    pub row: ListRow,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BpmEvent {
    pub time_sec: f64,
    pub measure_beat: f64,
    pub bpm: f64,
    pub start_sample: i32,
    pub samples_per_beat: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedNote {
    pub time_sec: f64,
    pub end_time_sec: f64,
    pub measure_beat: f64,
    pub end_measure_beat: f64,
    pub start_sample: i32,
    pub end_sample: i32,
    pub lane_name: String,
}

impl ParsedNote {
    pub fn is_hold(&self) -> bool {
        self.end_sample > self.start_sample && (self.end_time_sec - self.time_sec) > 0.15
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedChart {
    pub song_id: String,
    pub chart_name: String,
    pub sample_rate: i32,
    pub initial_bpm: f64,
    pub duration_sec: f64,
    pub lane_names: Vec<String>,
    pub notes: Vec<ParsedNote>,
    pub bpm_events: Vec<BpmEvent>,
    pub raw_preview_text: String,
}

impl ParsedChart {
    pub fn tap_count(&self) -> usize {
        self.notes.iter().filter(|n| !n.is_hold()).count()
    }

    pub fn hold_count(&self) -> usize {
        self.notes.iter().filter(|n| n.is_hold()).count()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexResponse {
    pub game_root: String,
    pub bundle_path: String,
    pub total_songs: usize,
    pub total_charts: usize,
    pub duration_ms: u128,
    pub songs: Vec<SongEntry>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartViewItem {
    pub name: String,
    pub difficulty: String,
    pub sample_rate: i32,
    pub initial_bpm: f64,
    pub duration_sec: f64,
    pub total_notes: usize,
    pub tap_count: usize,
    pub hold_count: usize,
    pub lane_names: Vec<String>,
    pub bpm_change_count: usize,
    pub bms_text: String,
    pub raw_preview_text: String,
    /// BMS 출력 경고 (충돌 병합 · BPM 초과 · 동기 불일치)
    pub bms_warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SongDetailResponse {
    pub song_id: String,
    pub cover_data_url: Option<String>,
    pub charts: Vec<ChartViewItem>,
    /// 불러오지 못한 차트별 오류 메시지
    pub chart_errors: Vec<String>,
    pub load_ms: u128,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractOptions {
    pub formats: Vec<String>,
    pub include_bms: bool,
    pub include_cover: bool,
    pub include_info: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SongExportResult {
    pub song_id: String,
    pub title: String,
    pub output_dir: String,
    pub exported_files: Vec<String>,
    pub bms_count: usize,
    pub warnings: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractBatchResult {
    pub total: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub duration_ms: u128,
    pub results: Vec<SongExportResult>,
}
