use std::collections::{BTreeSet, HashMap};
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
        let sf_start = entry.offset as usize;
        let sf_end = sf_start
            .checked_add(entry.size as usize)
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

pub fn find_main_bundle(input_path: &str) -> Option<PathBuf> {
    let trimmed = input_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let p = PathBuf::from(trimmed);
    if p.is_file()
        && p.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("bundle"))
            .unwrap_or(false)
    {
        return Some(p);
    }
    if !p.is_dir() {
        return None;
    }

    let aa_dir = p
        .join("DEFLATE_Data")
        .join("StreamingAssets")
        .join("aa")
        .join("StandaloneWindows64");
    let search_dir = if aa_dir.is_dir() { aa_dir } else { p };

    let mut default_group: Vec<(PathBuf, u64)> = Vec::new();
    let mut all_bundles: Vec<(PathBuf, u64)> = Vec::new();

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
            if name.starts_with("defaultlocalgroup_assets_all_") {
                default_group.push((path.clone(), len));
            }
            all_bundles.push((path, len));
        }
    }

    default_group.sort_by(|a, b| b.1.cmp(&a.1));
    if let Some((best, _)) = default_group.first() {
        return Some(best.clone());
    }
    all_bundles.sort_by(|a, b| b.1.cmp(&a.1));
    all_bundles.first().map(|(best, _)| best.clone())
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
    if stem.len() >= track_id.len() && stem[..track_id.len()].eq_ignore_ascii_case(track_id) {
        let trimmed = stem[track_id.len()..].trim_start_matches(['_', '-', ' ']);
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
        if container_path.len() <= prefix.len()
            || !container_path[..prefix.len()].eq_ignore_ascii_case(prefix)
        {
            continue;
        }
        let rest = &container_path[prefix.len()..];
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
            let mut diff_groups: HashMap<String, (Option<i64>, Option<String>, HashMap<String, i64>)> =
                HashMap::new();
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

    songs.sort_by(|a, b| a.id.to_ascii_lowercase().cmp(&b.id.to_ascii_lowercase()));
    songs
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
                if sr > 0 {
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
                    let start_sample = ts
                        .get("startSample")
                        .and_then(AssetValue::as_i64)
                        .unwrap_or(0) as i32;
                    let spb = ts
                        .get("samplesPerBeat")
                        .and_then(AssetValue::as_f64)
                        .unwrap_or(0.0);
                    let bpm_measure = ts
                        .get("beatsPerMeasure")
                        .and_then(AssetValue::as_i64)
                        .unwrap_or(4) as i32;
                    if spb > 0.0 {
                        raw_sections.push((start_sample, spb, bpm_measure));
                    }
                }
                raw_sections.sort_by_key(|x| x.0);

                let mut cum_measure = 0.0f64;
                for (i, &(start_sample, spb, _)) in raw_sections.iter().enumerate() {
                    if i > 0 {
                        let prev = raw_sections[i - 1];
                        let delta_samples = (start_sample - prev.0) as f64;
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

    // 1-b. mTempoSections가 기본값(120 BPM 단일 섹션)인 경우 beat 트랙에서 실제 BPM 복원
    if bpm_events.len() == 1 && (bpm_events[0].bpm - 120.0).abs() < 0.01 {
        let mut beat_pid = slot.split_track_path_ids.get("beat").copied().unwrap_or(0);
        if beat_pid == 0 {
            for &(_, pid) in &track_path_ids {
                if let Some(tbf) = session.read_object_by_id(pid) {
                    if let Some(eid) = tbf.get("mEventID").and_then(AssetValue::as_str) {
                        if eid.eq_ignore_ascii_case("beat") {
                            beat_pid = pid;
                            break;
                        }
                    }
                }
            }
        }

        if beat_pid != 0 {
            if let Some(bbf) = session.read_object_by_id(beat_pid) {
                if let Some(beat_arr) = bbf
                    .get("mEventList")
                    .and_then(|v| v.get("Array"))
                    .and_then(AssetValue::as_array)
                {
                    if beat_arr.len() >= 4 {
                        let mut starts: Vec<i32> = beat_arr
                            .iter()
                            .filter_map(|e| e.get("mStartSample").and_then(AssetValue::as_i64))
                            .map(|v| v as i32)
                            .collect();
                        starts.sort_unstable();

                        let mut deltas: Vec<i32> = Vec::new();
                        for i in 1..starts.len() {
                            let d = starts[i] - starts[i - 1];
                            if d > sample_rate / 20 {
                                deltas.push(d);
                            }
                        }
                        if !deltas.is_empty() {
                            deltas.sort_unstable();
                            let median_delta = deltas[deltas.len() / 2] as f64;
                            let mut inferred_bpm = 60.0 * (sample_rate as f64) / median_delta;
                            while inferred_bpm < 65.0 {
                                inferred_bpm *= 2.0;
                            }
                            while inferred_bpm > 260.0 {
                                inferred_bpm /= 2.0;
                            }
                            let rounded_bpm = (inferred_bpm * 100.0).round() / 100.0;
                            let spb = 60.0 * (sample_rate as f64) / rounded_bpm;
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

    let sample_to_measure_beat = |sample: i32| -> f64 {
        let mut active = &bpm_events[0];
        for ev in bpm_events.iter().skip(1) {
            if ev.start_sample <= sample {
                active = ev;
            } else {
                break;
            }
        }
        let delta_samples = (sample - active.start_sample) as f64;
        active.measure_beat + delta_samples / (active.samples_per_beat * 4.0)
    };

    // 2. 각 KoreographyTrack 읽기
    let mut notes: Vec<ParsedNote> = Vec::new();
    let mut used_lanes: BTreeSet<String> = BTreeSet::new();

    for (hint_lane, pid) in &track_path_ids {
        let Some(tbf) = session.read_object_by_id(*pid) else {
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
            let start_sample = ev
                .get("mStartSample")
                .and_then(AssetValue::as_i64)
                .unwrap_or(0) as i32;
            let mut end_sample = ev
                .get("mEndSample")
                .and_then(AssetValue::as_i64)
                .unwrap_or(start_sample as i64) as i32;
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
        let tex_pid = sprite_bf
            .get("m_RD")
            .and_then(|rd| rd.get("texture"))
            .and_then(|t| t.get("m_PathID"))
            .and_then(AssetValue::as_i64)?;
        if tex_pid == 0 {
            return None;
        }
        session.read_object_by_id(tex_pid)?
    } else {
        return None;
    };

    let width = tex_bf.get("m_Width").and_then(AssetValue::as_i64)? as usize;
    let height = tex_bf.get("m_Height").and_then(AssetValue::as_i64)? as usize;
    let fmt = tex_bf.get("m_TextureFormat").and_then(AssetValue::as_i64)? as i32;
    if width == 0 || height == 0 {
        return None;
    }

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

fn u32_bgra_to_rgba(pixels: &[u32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixels.len() * 4);
    for &p in pixels {
        let b = (p & 0xFF) as u8;
        let g = ((p >> 8) & 0xFF) as u8;
        let r = ((p >> 16) & 0xFF) as u8;
        let a = ((p >> 24) & 0xFF) as u8;
        out.extend_from_slice(&[r, g, b, a]);
    }
    out
}

fn decode_unity_texture(data: &[u8], w: usize, h: usize, fmt: i32) -> Option<Vec<u8>> {
    let count = w.checked_mul(h)?;
    match fmt {
        // RGB24
        3 => {
            if data.len() < count * 3 {
                return None;
            }
            let mut out = Vec::with_capacity(count * 4);
            for chunk in data[..count * 3].chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            Some(out)
        }
        // RGBA32
        4 => {
            if data.len() < count * 4 {
                return None;
            }
            Some(data[..count * 4].to_vec())
        }
        // ARGB32
        5 => {
            if data.len() < count * 4 {
                return None;
            }
            let mut out = Vec::with_capacity(count * 4);
            for c in data[..count * 4].chunks_exact(4) {
                out.extend_from_slice(&[c[1], c[2], c[3], c[0]]);
            }
            Some(out)
        }
        // BGRA32
        14 => {
            if data.len() < count * 4 {
                return None;
            }
            let mut out = Vec::with_capacity(count * 4);
            for c in data[..count * 4].chunks_exact(4) {
                out.extend_from_slice(&[c[2], c[1], c[0], c[3]]);
            }
            Some(out)
        }
        // DXT1 (BC1)
        10 => {
            let mut buf = vec![0u32; count];
            texture2ddecoder::decode_bc1(data, w, h, &mut buf).ok()?;
            Some(u32_bgra_to_rgba(&buf))
        }
        // DXT5 (BC3)
        12 => {
            let mut buf = vec![0u32; count];
            texture2ddecoder::decode_bc3(data, w, h, &mut buf).ok()?;
            Some(u32_bgra_to_rgba(&buf))
        }
        // BC7
        25 => {
            let mut buf = vec![0u32; count];
            texture2ddecoder::decode_bc7(data, w, h, &mut buf).ok()?;
            Some(u32_bgra_to_rgba(&buf))
        }
        // ETC_RGB4
        34 => {
            let mut buf = vec![0u32; count];
            texture2ddecoder::decode_etc1(data, w, h, &mut buf).ok()?;
            Some(u32_bgra_to_rgba(&buf))
        }
        // ETC2_RGB
        45 => {
            let mut buf = vec![0u32; count];
            texture2ddecoder::decode_etc2_rgb(data, w, h, &mut buf).ok()?;
            Some(u32_bgra_to_rgba(&buf))
        }
        // ETC2_RGBA8
        47 => {
            let mut buf = vec![0u32; count];
            texture2ddecoder::decode_etc2_rgba8(data, w, h, &mut buf).ok()?;
            Some(u32_bgra_to_rgba(&buf))
        }
        _ => None,
    }
}

fn encode_flipped_png(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let row_bytes = (width as usize) * 4;
    if rgba.len() < row_bytes * (height as usize) {
        return None;
    }
    let mut flipped = Vec::with_capacity(rgba.len());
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
