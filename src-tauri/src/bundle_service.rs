use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use base64::Engine;
use rayon::prelude::*;

use crate::models::{BpmEvent, ChartSlot, ParsedChart, ParsedNote, SongEntry};
use crate::unity_bundle::{
    AssetValue, SerializedFileIndex, UnityBundle, CLASS_ASSET_BUNDLE, CLASS_SPRITE, CLASS_TEXTURE2D,
};

pub const DEFAULT_GAME_PATH: &str = r"H:\steam\steamapps\common\DEFLATE";

const KNOWN_LANES: [&str; 9] = [
    "hihat_1",
    "hihat_2",
    "hihat_3",
    "hihat_4",
    "kick_left",
    "kick_right",
    "snare_left",
    "snare_right",
    "drop",
];

const DIFF_ORDER: [&str; 8] = ["ez", "easy", "nm", "normal", "hd", "hard", "ex", "sp"];

/// 1.13GB 단일 번들의 메타데이터(SerializedFile)만 메모리에保持하고,
/// 스트리밍 리소스(.resS/.resource)는 온디맨드로 읽는 스레드 안전 세션.
pub struct BundleSession {
    pub bundle_path: PathBuf,
    pub bundle: UnityBundle,
    sf_start: usize,
    sf_end: usize,
    pub sf_index: SerializedFileIndex,
}

impl BundleSession {
    pub fn open(bundle_path: &Path) -> Result<Self, String> {
        let bundle = UnityBundle::open_assets_only(bundle_path)?;
        let entry = bundle
            .main_assets_entry()
            .ok_or("번들에서 SerializedFile 엔트리를 찾지 못했습니다.")?;
        let sf_start = usize::try_from(entry.offset)
            .map_err(|_| "SerializedFile 오프셋 오버플로")?;
        let sf_size = usize::try_from(entry.size)
            .map_err(|_| "SerializedFile 크기 오버플로")?;
        let sf_end = sf_start
            .checked_add(sf_size)
            .ok_or("SerializedFile 오프셋 오버플로")?;
        if sf_end > bundle.data.len() {
            return Err("SerializedFile 데이터가 잘렸습니다.".into());
        }
        let sf_index = SerializedFileIndex::parse(&bundle.data[sf_start..sf_end])?;
        Ok(Self {
            bundle_path: bundle_path.to_path_buf(),
            bundle,
            sf_start,
            sf_end,
            sf_index,
        })
    }

    pub fn sf_bytes(&self) -> &[u8] {
        &self.bundle.data[self.sf_start..self.sf_end]
    }

    pub fn read_object_by_id(&self, path_id: i64) -> Option<AssetValue> {
        let obj = self.sf_index.get_object(path_id)?;
        self.sf_index.read_object(self.sf_bytes(), obj).ok()
    }
}

pub fn find_bundle_candidates(input_path: &str) -> Vec<PathBuf> {
    let trimmed = input_path.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let p = PathBuf::from(trimmed);
    if p.is_file()
        && p.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("bundle"))
            .unwrap_or(false)
    {
        return vec![p];
    }
    if !p.is_dir() {
        return Vec::new();
    }

    let aa_dir = p
        .join("DEFLATE_Data")
        .join("StreamingAssets")
        .join("aa")
        .join("StandaloneWindows64");
    let search_dir = if aa_dir.is_dir() { aa_dir } else { p };

    let mut tier_track_default: Vec<(PathBuf, u64)> = Vec::new();
    let mut tier_all_default: Vec<(PathBuf, u64)> = Vec::new();
    let mut tier_track_any: Vec<(PathBuf, u64)> = Vec::new();
    let mut tier_other: Vec<(PathBuf, u64)> = Vec::new();

    if let Ok(rd) = fs::read_dir(&search_dir) {
        for entry in rd.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !name.ends_with(".bundle") {
                continue;
            }
            let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if name.starts_with("defaultlocalgroup_assets__track_") {
                tier_track_default.push((path, len));
            } else if name.starts_with("defaultlocalgroup_assets_all_") {
                tier_all_default.push((path, len));
            } else if name.contains("track") {
                tier_track_any.push((path, len));
            } else {
                tier_other.push((path, len));
            }
        }
    }

    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    for mut tier in [tier_track_default, tier_all_default, tier_track_any, tier_other] {
        tier.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        for (path, _) in tier {
            if seen.insert(path.clone()) {
                candidates.push(path);
            }
        }
    }
    candidates
}

#[allow(dead_code)]
pub fn find_main_bundle(input_path: &str) -> Option<PathBuf> {
    find_bundle_candidates(input_path).into_iter().next()
}

/// 우선순위 후보 번들을 순서대로 열어 곡이 발견된 첫 번들과 곡 목록을 반환한다.
pub fn open_library_bundle(input_path: &str) -> Result<(BundleSession, Vec<SongEntry>), String> {
    let candidates = find_bundle_candidates(input_path);
    if candidates.is_empty() {
        return Err(format!("DEFLATE 메인 번들을 찾을 수 없습니다: {input_path}"));
    }

    let mut first_empty: Option<BundleSession> = None;
    let mut errors: Vec<String> = Vec::new();

    for candidate in candidates {
        match BundleSession::open(&candidate) {
            Ok(session) => {
                let songs = scan_songs(&session);
                if !songs.is_empty() {
                    return Ok((session, songs));
                }
                if first_empty.is_none() {
                    first_empty = Some(session);
                }
            }
            Err(e) => errors.push(format!("{}: {e}", candidate.display())),
        }
    }

    if let Some(session) = first_empty {
        return Ok((session, Vec::new()));
    }
    Err(format!(
        "DEFLATE 번들을 열 수 없습니다: {}",
        errors.join(" / ")
    ))
}

fn read_asset_bundle_container(session: &BundleSession) -> Vec<(String, i64)> {
    let mut result = Vec::new();
    let sf_bytes = session.sf_bytes();

    for obj in session.sf_index.objects_of_class(CLASS_ASSET_BUNDLE) {
        let Ok(bf) = session.sf_index.read_object(sf_bytes, obj) else {
            continue;
        };
        let Some(entries) = bf
            .get("m_Container")
            .and_then(|v| v.get("Array"))
            .and_then(AssetValue::as_array)
        else {
            continue;
        };
        for entry in entries {
            let path = entry.get("first").and_then(AssetValue::as_str).unwrap_or("");
            let path_id = entry
                .get("second")
                .and_then(|s| s.get("asset"))
                .and_then(|a| a.get("m_PathID"))
                .and_then(AssetValue::as_i64)
                .unwrap_or(0);
            if !path.is_empty() && path_id != 0 {
                result.push((path.to_string(), path_id));
            }
        }
    }
    result
}

fn match_known_lane_suffix(stem: &str) -> Option<&'static str> {
    let lower = stem.to_ascii_lowercase();
    for lane in KNOWN_LANES {
        let suffix = format!("_{lane}");
        if lower.ends_with(&suffix) {
            return Some(lane);
        }
    }
    if lower.ends_with("_beat") {
        return Some("beat");
    }
    None
}

fn file_stem(rel_path: &str) -> &str {
    let fname = rel_path.rsplit('/').next().unwrap_or(rel_path);
    match fname.rfind('.') {
        Some(idx) if idx > 0 => &fname[..idx],
        _ => fname,
    }
}

fn derive_title(track_id: &str, audio_rel_path: Option<&str>) -> String {
    let Some(rel) = audio_rel_path else {
        return track_id.to_string();
    };
    if rel.is_empty() {
        return track_id.to_string();
    }
    let stem = file_stem(rel);
    if let Some(rest) = stem
        .get(..track_id.len())
        .filter(|p| p.eq_ignore_ascii_case(track_id))
        .and_then(|_| stem.get(track_id.len()..))
    {
        let trimmed = rest.trim_start_matches(['_', '-', ' ']);
        if !trimmed.trim().is_empty() {
            return trimmed.to_string();
        }
    }
    stem.to_string()
}

pub fn scan_songs(session: &BundleSession) -> Vec<SongEntry> {
    let container_items = read_asset_bundle_container(session);
    let prefix = "assets/_track/";
    let mut by_track: HashMap<String, (String, Vec<(String, i64)>)> = HashMap::new();

    for (container_path, path_id) in container_items {
        let Some(rest) = container_path
            .get(..prefix.len())
            .filter(|p| p.eq_ignore_ascii_case(prefix))
            .and_then(|_| container_path.get(prefix.len()..))
        else {
            continue;
        };
        let Some(slash) = rest.find('/') else {
            continue;
        };
        if slash == 0 {
            continue;
        }
        let track_id = &rest[..slash];
        let rel = &rest[slash + 1..];
        if track_id.starts_with('_') {
            continue;
        }
        let key = track_id.to_ascii_lowercase();
        let entry = by_track
            .entry(key)
            .or_insert_with(|| (track_id.to_string(), Vec::new()));
        entry.1.push((rel.to_string(), path_id));
    }

    let bundle_path_str = session.bundle_path.to_string_lossy().to_string();
    let track_groups: Vec<(String, Vec<(String, i64)>)> = by_track.into_values().collect();

    let mut songs: Vec<SongEntry> = track_groups
        .into_par_iter()
        .filter_map(|(track_id, items)| {
            // 1. 오디오 후보 (.ogg/.wav/.mp3, clip 제외 본곡 우선)
            let audio_candidates: Vec<&(String, i64)> = items
                .iter()
                .filter(|(rel, _)| {
                    if rel.contains('/') {
                        return false;
                    }
                    let l = rel.to_ascii_lowercase();
                    l.ends_with(".ogg") || l.ends_with(".wav") || l.ends_with(".mp3")
                })
                .collect();

            let main_audio = audio_candidates
                .iter()
                .find(|(rel, _)| !file_stem(rel).to_ascii_lowercase().ends_with("clip"))
                .or_else(|| audio_candidates.first())
                .copied();

            // 2. 커버 후보 (.jpg/.jpeg/.png, cover 포함 우선 -> 이름 길이순)
            let mut cover_candidates: Vec<&(String, i64)> = items
                .iter()
                .filter(|(rel, _)| {
                    if rel.contains('/') {
                        return false;
                    }
                    let l = rel.to_ascii_lowercase();
                    l.ends_with(".jpg") || l.ends_with(".jpeg") || l.ends_with(".png")
                })
                .collect();
            cover_candidates.sort_by(|a, b| {
                let a_cov = if a.0.to_ascii_lowercase().contains("cover") {
                    0
                } else {
                    1
                };
                let b_cov = if b.0.to_ascii_lowercase().contains("cover") {
                    0
                } else {
                    1
                };
                a_cov.cmp(&b_cov).then_with(|| a.0.len().cmp(&b.0.len()))
            });

            let (cover_path_id, cover_container_path) = match cover_candidates.first() {
                Some((rel, pid)) => (Some(*pid), Some(rel.clone())),
                None => (None, None),
            };

            // 3. 난이도별 Koreography 차트
            type DiffGroup = (Option<i64>, Option<String>, HashMap<String, i64>);
            let mut diff_groups: HashMap<String, DiffGroup> = HashMap::new();
            for (rel, path_id) in &items {
                if !rel.to_ascii_lowercase().ends_with(".asset") {
                    continue;
                }
                let parts: Vec<&str> = rel.split('/').collect();
                if parts.len() < 2 {
                    continue;
                }
                let diff_dir = parts[0].to_ascii_lowercase();
                if !DIFF_ORDER.contains(&diff_dir.as_str()) {
                    continue;
                }
                let grp = diff_groups
                    .entry(diff_dir)
                    .or_insert_with(|| (None, None, HashMap::new()));
                if parts.len() == 2 {
                    grp.0 = Some(*path_id);
                    grp.1 = Some(rel.clone());
                } else if parts.len() >= 3 && parts[1].eq_ignore_ascii_case("split") {
                    let stem = file_stem(parts[parts.len() - 1]);
                    if let Some(lane) = match_known_lane_suffix(stem) {
                        grp.2.insert(lane.to_string(), *path_id);
                    }
                }
            }

            let mut charts = Vec::new();
            for diff in DIFF_ORDER {
                let Some((main_pid, main_rel, splits)) = diff_groups.remove(diff) else {
                    continue;
                };
                if main_pid.is_none() && splits.is_empty() {
                    continue;
                }
                let chart_name = match &main_rel {
                    Some(rel) => file_stem(rel).to_string(),
                    None => format!("{track_id}_{diff}"),
                };
                charts.push(ChartSlot {
                    name: chart_name,
                    difficulty: diff.to_ascii_uppercase(),
                    koreo_path_id: main_pid.unwrap_or(0),
                    container_path: main_rel.unwrap_or_else(|| diff.to_string()),
                    split_track_path_ids: splits,
                });
            }

            if charts.is_empty() {
                return None;
            }

            let (audio_path_id, audio_container_path) = match main_audio {
                Some((rel, pid)) => (Some(*pid), Some(rel.clone())),
                None => (None, None),
            };
            let title = derive_title(&track_id, audio_container_path.as_deref());

            Some(SongEntry {
                id: track_id,
                title,
                bundle_path: bundle_path_str.clone(),
                charts,
                cover_path_id,
                cover_container_path,
                audio_path_id,
                audio_container_path,
            })
        })
        .collect();

    songs.sort_by_key(|a| a.id.to_ascii_lowercase());
    songs
}

fn clamp_i32(v: i64) -> i32 {
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

pub fn load_chart(
    session: &BundleSession,
    song: &SongEntry,
    slot: &ChartSlot,
) -> Result<ParsedChart, String> {
    let mut sample_rate: i32 = 44100;
    let mut bpm_events: Vec<BpmEvent> = Vec::new();
    let mut track_path_ids: Vec<(Option<String>, i64)> = Vec::new();
    let mut raw_sb = String::with_capacity(1024);

    let _ = writeln!(raw_sb, "Song: {} - {}", song.id, song.title);
    let _ = writeln!(raw_sb, "Chart: {} ({})", slot.name, slot.difficulty);

    // 1. Koreography 최상위 에셋 읽기
    if slot.koreo_path_id != 0 {
        if let Some(kbf) = session.read_object_by_id(slot.koreo_path_id) {
            if let Some(sr) = kbf.get("mSampleRate").and_then(AssetValue::as_i64) {
                if sr > 0 && sr <= i32::MAX as i64 {
                    sample_rate = sr as i32;
                }
            }
            let _ = writeln!(raw_sb, "SampleRate: {sample_rate}");

            // mTempoSections
            if let Some(tempo_arr) = kbf
                .get("mTempoSections")
                .and_then(|v| v.get("Array"))
                .and_then(AssetValue::as_array)
            {
                let mut raw_sections: Vec<(i32, f64, i32)> = Vec::new();
                for ts in tempo_arr {
                    let start_sample = clamp_i32(
                        ts.get("startSample")
                            .and_then(AssetValue::as_i64)
                            .unwrap_or(0),
                    );
                    let spb = ts
                        .get("samplesPerBeat")
                        .and_then(AssetValue::as_f64)
                        .unwrap_or(0.0);
                    let bpm_measure = clamp_i32(
                        ts.get("beatsPerMeasure")
                            .and_then(AssetValue::as_i64)
                            .unwrap_or(4),
                    );
                    if spb.is_finite() && spb > 0.0 {
                        let bpm = 60.0 * (sample_rate as f64) / spb;
                        if bpm.is_finite() && bpm > 0.0 {
                            raw_sections.push((start_sample, spb, bpm_measure));
                        }
                    }
                }
                raw_sections.sort_by_key(|x| x.0);

                let mut cum_measure = 0.0f64;
                for (i, &(start_sample, spb, _)) in raw_sections.iter().enumerate() {
                    if i > 0 {
                        let prev = raw_sections[i - 1];
                        let delta_samples = (start_sample as i64 - prev.0 as i64) as f64;
                        cum_measure += delta_samples / (prev.1 * 4.0);
                    }
                    let bpm = 60.0 * (sample_rate as f64) / spb;
                    let time_sec = (start_sample as f64) / (sample_rate as f64);
                    bpm_events.push(BpmEvent {
                        time_sec,
                        measure_beat: cum_measure,
                        bpm,
                        start_sample,
                        samples_per_beat: spb,
                    });
                    let _ = writeln!(
                        raw_sb,
                        "TempoSection[{i}]: sample={start_sample}, spb={spb:.3}, bpm={bpm:.3}, measure={cum_measure:.3}"
                    );
                }
            }

            // mTracks
            if let Some(tracks_arr) = kbf
                .get("mTracks")
                .and_then(|v| v.get("Array"))
                .and_then(AssetValue::as_array)
            {
                for ptr in tracks_arr {
                    let pid = ptr.get("m_PathID").and_then(AssetValue::as_i64).unwrap_or(0);
                    if pid != 0 {
                        track_path_ids.push((None, pid));
                    }
                }
            }
        } else if slot.split_track_path_ids.is_empty() {
            return Err(format!(
                "Koreography 에셋(PathID={})을 읽지 못했습니다.",
                slot.koreo_path_id
            ));
        } else {
            let _ = writeln!(
                raw_sb,
                "Warning: Koreography asset could not be read (PathID={}), using split tracks",
                slot.koreo_path_id
            );
        }
    }

    if bpm_events.is_empty() {
        bpm_events.push(BpmEvent {
            time_sec: 0.0,
            measure_beat: 0.0,
            bpm: 120.0,
            start_sample: 0,
            samples_per_beat: (sample_rate as f64) * 0.5,
        });
    }

    if track_path_ids.is_empty() {
        for (lane, &pid) in &slot.split_track_path_ids {
            track_path_ids.push((Some(lane.clone()), pid));
        }
    }

    // 각 KoreographyTrack을 한 번만 역직렬화해 BPM 추정과 노트 추출에서 재사용한다.
    let mut loaded_tracks: Vec<(Option<String>, i64, Option<AssetValue>)> =
        Vec::with_capacity(track_path_ids.len());
    for (hint_lane, pid) in track_path_ids {
        let obj = session.read_object_by_id(pid);
        loaded_tracks.push((hint_lane, pid, obj));
    }

    // 1-b. mTempoSections가 기본값(120 BPM 단일 섹션)인 경우 beat 트랙에서 실제 BPM 복원
    if bpm_events.len() == 1 && (bpm_events[0].bpm - 120.0).abs() < 0.01 {
        let split_beat_pid = slot
            .split_track_path_ids
            .get("beat")
            .copied()
            .filter(|&id| id != 0);
        let loaded_beat_obj = split_beat_pid
            .and_then(|id| loaded_tracks.iter().find(|(_, pid, _)| *pid == id))
            .and_then(|(_, _, obj)| obj.as_ref());
        let owned_beat_obj = split_beat_pid
            .filter(|&id| loaded_tracks.iter().all(|(_, pid, _)| *pid != id))
            .and_then(|id| session.read_object_by_id(id));
        let mut beat_obj: Option<&AssetValue> = loaded_beat_obj.or(owned_beat_obj.as_ref());
        if beat_obj.is_none() {
            for (_, _, obj) in &loaded_tracks {
                if let Some(tbf) = obj.as_ref() {
                    if let Some(eid) = tbf.get("mEventID").and_then(AssetValue::as_str) {
                        if eid.eq_ignore_ascii_case("beat") {
                            beat_obj = Some(tbf);
                            break;
                        }
                    }
                }
            }
        }

        if let Some(bbf) = beat_obj {
            if let Some(beat_arr) = bbf
                .get("mEventList")
                .and_then(|v| v.get("Array"))
                .and_then(AssetValue::as_array)
            {
                if beat_arr.len() >= 4 {
                    let mut starts: Vec<i32> = beat_arr
                        .iter()
                        .filter_map(|e| e.get("mStartSample").and_then(AssetValue::as_i64))
                        .map(clamp_i32)
                        .collect();
                    starts.sort_unstable();

                    let mut deltas: Vec<i64> = Vec::new();
                    let min_delta = (sample_rate as i64) / 20;
                    for i in 1..starts.len() {
                        let d = starts[i] as i64 - starts[i - 1] as i64;
                        if d > min_delta {
                            deltas.push(d);
                        }
                    }
                    if !deltas.is_empty() {
                        deltas.sort_unstable();
                        let median_delta = deltas[deltas.len() / 2] as f64;
                        let mut inferred_bpm = 60.0 * (sample_rate as f64) / median_delta;
                        if inferred_bpm.is_finite() && inferred_bpm > 0.0 {
                            while inferred_bpm < 65.0 {
                                inferred_bpm *= 2.0;
                            }
                            while inferred_bpm > 260.0 {
                                inferred_bpm /= 2.0;
                            }
                            let rounded_bpm = (inferred_bpm * 100.0).round() / 100.0;
                            let spb = 60.0 * (sample_rate as f64) / rounded_bpm;
                            if rounded_bpm.is_finite()
                                && rounded_bpm > 0.0
                                && spb.is_finite()
                                && spb > 0.0
                            {
                                bpm_events[0] = BpmEvent {
                                    time_sec: 0.0,
                                    measure_beat: 0.0,
                                    bpm: rounded_bpm,
                                    start_sample: 0,
                                    samples_per_beat: spb,
                                };
                                let _ = writeln!(
                                    raw_sb,
                                    "Inferred BPM from beat track: {rounded_bpm:.2} (medianDelta={median_delta:.1} samples)"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    let sample_to_measure_beat = |sample: i32| -> f64 {
        let mut active = &bpm_events[0];
        for ev in bpm_events.iter().skip(1) {
            if ev.start_sample <= sample {
                active = ev;
            } else {
                break;
            }
        }
        let delta_samples = (sample as i64 - active.start_sample as i64) as f64;
        active.measure_beat + delta_samples / (active.samples_per_beat * 4.0)
    };

    // 2. 각 KoreographyTrack 읽기
    let mut notes: Vec<ParsedNote> = Vec::new();
    let mut used_lanes: BTreeSet<String> = BTreeSet::new();

    for (hint_lane, pid, obj) in &loaded_tracks {
        let Some(tbf) = obj.as_ref() else {
            let _ = writeln!(raw_sb, "Warning: Track could not be read (PathID={pid})");
            continue;
        };
        let raw_event_id = tbf
            .get("mEventID")
            .and_then(AssetValue::as_str)
            .unwrap_or("")
            .trim();
        let event_id = if raw_event_id.is_empty() {
            hint_lane.as_deref().unwrap_or("")
        } else {
            raw_event_id
        };

        let ev_arr = tbf
            .get("mEventList")
            .and_then(|v| v.get("Array"))
            .and_then(AssetValue::as_array);
        let ev_count = ev_arr.map(|a| a.len()).unwrap_or(0);
        let _ = writeln!(raw_sb, "Track '{event_id}' (PathID={pid}): {ev_count} events");

        if event_id.eq_ignore_ascii_case("beat") {
            continue;
        }
        let is_known = KNOWN_LANES
            .iter()
            .any(|k| k.eq_ignore_ascii_case(event_id));
        if !is_known {
            continue;
        }

        used_lanes.insert(event_id.to_string());
        let Some(events) = ev_arr else {
            continue;
        };

        for ev in events {
            let start_sample = clamp_i32(
                ev.get("mStartSample")
                    .and_then(AssetValue::as_i64)
                    .unwrap_or(0),
            );
            let mut end_sample = clamp_i32(
                ev.get("mEndSample")
                    .and_then(AssetValue::as_i64)
                    .unwrap_or(start_sample as i64),
            );
            if end_sample < start_sample {
                end_sample = start_sample;
            }

            let start_sec = (start_sample as f64) / (sample_rate as f64);
            let end_sec = (end_sample as f64) / (sample_rate as f64);
            let start_beat = sample_to_measure_beat(start_sample);
            let end_beat = sample_to_measure_beat(end_sample);

            notes.push(ParsedNote {
                time_sec: start_sec,
                end_time_sec: end_sec,
                measure_beat: start_beat,
                end_measure_beat: end_beat,
                start_sample,
                end_sample,
                lane_name: event_id.to_string(),
            });
        }
    }

    notes.sort_by(|a, b| {
        a.start_sample.cmp(&b.start_sample).then_with(|| {
            a.lane_name
                .to_ascii_lowercase()
                .cmp(&b.lane_name.to_ascii_lowercase())
        })
    });

    let duration_sec = notes
        .iter()
        .map(|n| n.time_sec.max(n.end_time_sec))
        .fold(0.0f64, f64::max);
    let tap_count = notes.iter().filter(|n| !n.is_hold()).count();
    let hold_count = notes.len() - tap_count;
    let _ = writeln!(
        raw_sb,
        "Total Notes: {} (Tap={tap_count}, Hold={hold_count}), Duration={duration_sec:.1}s",
        notes.len()
    );

    Ok(ParsedChart {
        song_id: song.id.clone(),
        chart_name: slot.name.clone(),
        sample_rate,
        initial_bpm: bpm_events[0].bpm,
        duration_sec,
        lane_names: used_lanes.into_iter().collect(),
        notes,
        bpm_events,
        raw_preview_text: raw_sb,
    })
}

/// Texture2D(또는 Sprite → Texture2D)에서 상하 반전 RGBA → PNG 바이트 추출
pub fn extract_cover_png(session: &BundleSession, song: &SongEntry) -> Option<Vec<u8>> {
    let cover_pid = song.cover_path_id?;
    let info = session.sf_index.get_object(cover_pid)?;
    let sf_bytes = session.sf_bytes();

    let tex_bf = if info.class_id == CLASS_TEXTURE2D {
        session.sf_index.read_object(sf_bytes, info).ok()?
    } else if info.class_id == CLASS_SPRITE {
        let sprite_bf = session.sf_index.read_object(sf_bytes, info).ok()?;
        let tex_ref = sprite_bf.get("m_RD").and_then(|rd| rd.get("texture"))?;
        if tex_ref.get("m_FileID").and_then(AssetValue::as_i64).unwrap_or(0) != 0 {
            return None;
        }
        let tex_pid = tex_ref.get("m_PathID").and_then(AssetValue::as_i64)?;
        if tex_pid == 0 {
            return None;
        }
        session.read_object_by_id(tex_pid)?
    } else {
        return None;
    };

    let width_i64 = tex_bf.get("m_Width").and_then(AssetValue::as_i64)?;
    let height_i64 = tex_bf.get("m_Height").and_then(AssetValue::as_i64)?;
    let fmt = i32::try_from(tex_bf.get("m_TextureFormat").and_then(AssetValue::as_i64)?).ok()?;
    if width_i64 <= 0 || height_i64 <= 0 || width_i64 > 16384 || height_i64 > 16384 {
        return None;
    }
    let width = width_i64 as usize;
    let height = height_i64 as usize;

    let mut img_bytes = tex_bf
        .get("image data")
        .and_then(AssetValue::as_bytes)
        .map(|b| b.to_vec())
        .unwrap_or_default();

    if img_bytes.is_empty() {
        if let Some(sd) = tex_bf.get("m_StreamData") {
            let offset = sd.get("offset").and_then(AssetValue::as_u64).unwrap_or(0);
            let size = sd.get("size").and_then(AssetValue::as_u64).unwrap_or(0);
            let path = sd.get("path").and_then(AssetValue::as_str).unwrap_or("");
            if size > 0 {
                if let Some(res) = session.bundle.read_resource_bytes(path, offset, size) {
                    img_bytes = res;
                }
            }
        }
    }
    if img_bytes.is_empty() {
        return None;
    }

    let rgba = decode_unity_texture(&img_bytes, width, height, fmt)?;
    encode_flipped_png(&rgba, width as u32, height as u32)
}

pub fn cover_to_data_url(png_bytes: &[u8]) -> String {
    let b64 = base64::engine::general_purpose::STANDARD.encode(png_bytes);
    format!("data:image/png;base64,{b64}")
}

/// AudioClip에서 FSB5 원시 바이트 추출 (m_Resource 스트리밍 우선, m_AudioData 폴백)
pub fn extract_audio_fsb(session: &BundleSession, song: &SongEntry) -> Option<Vec<u8>> {
    let audio_pid = song.audio_path_id?;
    let bf = session.read_object_by_id(audio_pid)?;

    if let Some(res) = bf.get("m_Resource") {
        let source = res.get("m_Source").and_then(AssetValue::as_str).unwrap_or("");
        let offset = res.get("m_Offset").and_then(AssetValue::as_u64).unwrap_or(0);
        let size = res.get("m_Size").and_then(AssetValue::as_u64).unwrap_or(0);
        if !source.is_empty() && size > 0 {
            if let Some(bytes) = session.bundle.read_resource_bytes(source, offset, size) {
                return Some(bytes);
            }
        }
    }

    bf.get("m_AudioData")
        .and_then(|v| v.get("Array").or(Some(v)))
        .and_then(AssetValue::as_bytes)
        .filter(|b| !b.is_empty())
        .map(|b| b.to_vec())
}

fn u32_bgra_to_rgba(pixels: &[u32]) -> Option<Vec<u8>> {
    let byte_len = pixels.len().checked_mul(4)?;
    let mut out = Vec::new();
    out.try_reserve_exact(byte_len).ok()?;
    for &p in pixels {
        let b = (p & 0xFF) as u8;
        let g = ((p >> 8) & 0xFF) as u8;
        let r = ((p >> 16) & 0xFF) as u8;
        let a = ((p >> 24) & 0xFF) as u8;
        out.extend_from_slice(&[r, g, b, a]);
    }
    Some(out)
}

fn alloc_u32_buf(count: usize) -> Option<Vec<u32>> {
    let mut buf = Vec::new();
    buf.try_reserve_exact(count).ok()?;
    buf.resize(count, 0);
    Some(buf)
}

const MAX_TEXTURE_PIXELS: usize = 64_000_000;

fn block_encoded_len(w: usize, h: usize, bytes_per_block: usize) -> Option<usize> {
    let bw = w.div_ceil(4);
    let bh = h.div_ceil(4);
    bw.checked_mul(bh)?.checked_mul(bytes_per_block)
}

fn decode_unity_texture(data: &[u8], w: usize, h: usize, fmt: i32) -> Option<Vec<u8>> {
    let count = w.checked_mul(h)?;
    if count == 0 || count > MAX_TEXTURE_PIXELS {
        return None;
    }
    match fmt {
        // RGB24
        3 => {
            let src_len = count.checked_mul(3)?;
            let dst_len = count.checked_mul(4)?;
            if data.len() < src_len {
                return None;
            }
            let mut out = Vec::new();
            out.try_reserve_exact(dst_len).ok()?;
            for chunk in data[..src_len].as_chunks::<3>().0 {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            Some(out)
        }
        // RGBA32
        4 => {
            let len = count.checked_mul(4)?;
            if data.len() < len {
                return None;
            }
            let mut out = Vec::new();
            out.try_reserve_exact(len).ok()?;
            out.extend_from_slice(&data[..len]);
            Some(out)
        }
        // ARGB32
        5 => {
            let len = count.checked_mul(4)?;
            if data.len() < len {
                return None;
            }
            let mut out = Vec::new();
            out.try_reserve_exact(len).ok()?;
            for c in data[..len].as_chunks::<4>().0 {
                out.extend_from_slice(&[c[1], c[2], c[3], c[0]]);
            }
            Some(out)
        }
        // BGRA32
        14 => {
            let len = count.checked_mul(4)?;
            if data.len() < len {
                return None;
            }
            let mut out = Vec::new();
            out.try_reserve_exact(len).ok()?;
            for c in data[..len].as_chunks::<4>().0 {
                out.extend_from_slice(&[c[2], c[1], c[0], c[3]]);
            }
            Some(out)
        }
        // DXT1 (BC1)
        10 => {
            if data.len() < block_encoded_len(w, h, 8)? {
                return None;
            }
            let mut buf = alloc_u32_buf(count)?;
            texture2ddecoder::decode_bc1(data, w, h, &mut buf).ok()?;
            u32_bgra_to_rgba(&buf)
        }
        // DXT5 (BC3)
        12 => {
            if data.len() < block_encoded_len(w, h, 16)? {
                return None;
            }
            let mut buf = alloc_u32_buf(count)?;
            texture2ddecoder::decode_bc3(data, w, h, &mut buf).ok()?;
            u32_bgra_to_rgba(&buf)
        }
        // BC7
        25 => {
            if data.len() < block_encoded_len(w, h, 16)? {
                return None;
            }
            let mut buf = alloc_u32_buf(count)?;
            texture2ddecoder::decode_bc7(data, w, h, &mut buf).ok()?;
            u32_bgra_to_rgba(&buf)
        }
        // ETC_RGB4
        34 => {
            if data.len() < block_encoded_len(w, h, 8)? {
                return None;
            }
            let mut buf = alloc_u32_buf(count)?;
            texture2ddecoder::decode_etc1(data, w, h, &mut buf).ok()?;
            u32_bgra_to_rgba(&buf)
        }
        // ETC2_RGB
        45 => {
            if data.len() < block_encoded_len(w, h, 8)? {
                return None;
            }
            let mut buf = alloc_u32_buf(count)?;
            texture2ddecoder::decode_etc2_rgb(data, w, h, &mut buf).ok()?;
            u32_bgra_to_rgba(&buf)
        }
        // ETC2_RGBA8
        47 => {
            if data.len() < block_encoded_len(w, h, 16)? {
                return None;
            }
            let mut buf = alloc_u32_buf(count)?;
            texture2ddecoder::decode_etc2_rgba8(data, w, h, &mut buf).ok()?;
            u32_bgra_to_rgba(&buf)
        }
        _ => None,
    }
}

fn encode_flipped_png(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let row_bytes = (width as usize).checked_mul(4)?;
    let total_bytes = row_bytes.checked_mul(height as usize)?;
    if rgba.len() < total_bytes {
        return None;
    }
    let mut flipped = Vec::new();
    flipped.try_reserve_exact(total_bytes).ok()?;
    for y in (0..height as usize).rev() {
        let start = y * row_bytes;
        flipped.extend_from_slice(&rgba[start..start + row_bytes]);
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(Cursor::new(&mut out), width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(&flipped).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn find_bundle_candidates_prefers_track_over_larger_storecatalog() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "deflate_bms_rs_bundle_test_{}_{}",
            std::process::id(),
            stamp
        ));
        let aa_dir = root
            .join("DEFLATE_Data")
            .join("StreamingAssets")
            .join("aa")
            .join("StandaloneWindows64");
        fs::create_dir_all(&aa_dir).unwrap();

        let write_sized = |name: &str, size: usize| {
            fs::write(aa_dir.join(name), vec![0u8; size]).unwrap();
        };
        write_sized(
            "defaultlocalgroup_assets_storecatalog_02d68bd9.bundle",
            4096,
        );
        write_sized("defaultlocalgroup_assets__track_fbb986a5.bundle", 1024);
        write_sized("defaultlocalgroup_assets__videos_37bf2c08.bundle", 512);
        write_sized("defaultlocalgroup_assets_all_deadbeef.bundle", 2048);
        write_sized("custom_track_extra.bundle", 256);

        let cands = find_bundle_candidates(root.to_str().unwrap());
        let names: Vec<String> = cands
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();

        let _ = fs::remove_dir_all(&root);

        assert_eq!(
            names,
            vec![
                "defaultlocalgroup_assets__track_fbb986a5.bundle",
                "defaultlocalgroup_assets_all_deadbeef.bundle",
                "custom_track_extra.bundle",
                "defaultlocalgroup_assets_storecatalog_02d68bd9.bundle",
                "defaultlocalgroup_assets__videos_37bf2c08.bundle",
            ]
        );
    }

    #[test]
    fn derive_title_handles_multibyte_utf8_without_panicking() {
        assert_eq!(derive_title("ab", Some("a가나다.ogg")), "a가나다");
        assert_eq!(derive_title("074", Some("074_テスト曲.ogg")), "テスト曲");
        assert_eq!(derive_title("001", Some("가.ogg")), "가");
    }

    #[test]
    fn decode_unity_texture_rejects_huge_dimensions_without_oom() {
        assert!(decode_unity_texture(&[], 16384, 16384, 4).is_none());
        assert!(decode_unity_texture(&[0u8; 4], 1, 2, 4).is_none());
        for fmt in [10, 12, 25, 34, 45, 47] {
            assert!(decode_unity_texture(&[0u8; 4], 4, 4, fmt).is_none(), "fmt={fmt}");
        }
    }
}
