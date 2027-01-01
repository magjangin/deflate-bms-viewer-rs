use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine;
use rayon::prelude::*;

use crate::beat_line_tempo;
use crate::jackets::{self, ListRow};
use crate::models::{BpmEvent, ChartSlot, ParsedChart, ParsedNote, SongEntry};
use crate::texture_png;
use crate::titles;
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
                let mut songs = scan_songs(&session);
                if !songs.is_empty() {
                    titles::apply(&mut songs, &session.bundle_path);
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
                row: ListRow::default(),
            })
        })
        .collect();

    songs.sort_by_key(|a| a.id.to_ascii_lowercase());
    songs
}

fn clamp_i32(v: i64) -> i32 {
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// 역직렬화한 KoreographyTrack 하나. 레인 이름은 분리 트랙으로 찾았을 때만 안다.
struct LoadedTrack {
    hint_lane: Option<String>,
    path_id: i64,
    object: Option<AssetValue>,
}

impl LoadedTrack {
    fn event_id(&self) -> &str {
        self.object
            .as_ref()
            .and_then(|o| o.get("mEventID"))
            .and_then(AssetValue::as_str)
            .unwrap_or("")
    }
}

/// Koreography 최상위 에셋에서 읽은 것.
struct Koreography {
    sample_rate: i32,
    bpm_events: Vec<BpmEvent>,
    track_path_ids: Vec<i64>,
}

pub fn load_chart(
    session: &BundleSession,
    song: &SongEntry,
    slot: &ChartSlot,
) -> Result<ParsedChart, String> {
    let mut preview = String::with_capacity(1024);
    let _ = writeln!(preview, "Song: {} - {}", song.id, song.title);
    let _ = writeln!(preview, "Chart: {} ({})", slot.name, slot.difficulty);

    let Koreography {
        sample_rate,
        mut bpm_events,
        track_path_ids,
    } = read_koreography(session, slot, &mut preview)?;
    if bpm_events.is_empty() {
        bpm_events.push(BpmEvent {
            time_sec: 0.0,
            measure_beat: 0.0,
            bpm: 120.0,
            start_sample: 0,
            samples_per_beat: (sample_rate as f64) * 0.5,
        });
    }

    // 각 KoreographyTrack을 한 번만 역직렬화해 BPM 추정과 노트 추출에서 재사용한다.
    let tracks = load_tracks(session, slot, &track_path_ids);

    let mut main_bpm = bpm_events[0].bpm;
    if is_default_tempo(&bpm_events) {
        if let Some((bpm, events)) = infer_tempo(session, slot, &tracks, sample_rate) {
            main_bpm = bpm;
            bpm_events = events;
            let _ = writeln!(
                preview,
                "Inferred BPM from beat track: {main_bpm:.3} ({} sections)",
                bpm_events.len()
            );
        }
    }

    let (notes, lane_names) = read_notes(&tracks, sample_rate, &bpm_events, &mut preview);
    let duration_sec = notes
        .iter()
        .map(|n| n.time_sec.max(n.end_time_sec))
        .fold(0.0f64, f64::max);
    let tap_count = notes.iter().filter(|n| !n.is_hold()).count();
    let hold_count = notes.len() - tap_count;
    let _ = writeln!(
        preview,
        "Total Notes: {} (Tap={tap_count}, Hold={hold_count}), Duration={duration_sec:.1}s",
        notes.len()
    );

    Ok(ParsedChart {
        song_id: song.id.clone(),
        chart_name: slot.name.clone(),
        sample_rate,
        initial_bpm: main_bpm,
        duration_sec,
        lane_names,
        notes,
        bpm_events,
        raw_preview_text: preview,
    })
}

fn array_of<'a>(object: &'a AssetValue, field: &str) -> Option<&'a [AssetValue]> {
    object
        .get(field)
        .and_then(|v| v.get("Array"))
        .and_then(AssetValue::as_array)
}

fn read_koreography(
    session: &BundleSession,
    slot: &ChartSlot,
    preview: &mut String,
) -> Result<Koreography, String> {
    let mut koreo = Koreography {
        sample_rate: 44100,
        bpm_events: Vec::new(),
        track_path_ids: Vec::new(),
    };
    if slot.koreo_path_id == 0 {
        return Ok(koreo);
    }

    let Some(object) = session.read_object_by_id(slot.koreo_path_id) else {
        if slot.split_track_path_ids.is_empty() {
            return Err(format!(
                "Koreography 에셋(PathID={})을 읽지 못했습니다.",
                slot.koreo_path_id
            ));
        }
        let _ = writeln!(
            preview,
            "Warning: Koreography asset could not be read (PathID={}), using split tracks",
            slot.koreo_path_id
        );
        return Ok(koreo);
    };

    if let Some(rate) = object
        .get("mSampleRate")
        .and_then(AssetValue::as_i64)
        .and_then(|rate| i32::try_from(rate).ok())
        .filter(|&rate| rate > 0)
    {
        koreo.sample_rate = rate;
    }
    let _ = writeln!(preview, "SampleRate: {}", koreo.sample_rate);

    if let Some(sections) = array_of(&object, "mTempoSections") {
        koreo.bpm_events = read_tempo_sections(sections, koreo.sample_rate, preview);
    }
    if let Some(tracks) = array_of(&object, "mTracks") {
        koreo.track_path_ids = tracks
            .iter()
            .filter_map(|ptr| ptr.get("m_PathID").and_then(AssetValue::as_i64))
            .filter(|&id| id != 0)
            .collect();
    }
    Ok(koreo)
}

fn read_tempo_sections(
    sections: &[AssetValue],
    sample_rate: i32,
    preview: &mut String,
) -> Vec<BpmEvent> {
    let bpm_of = |samples_per_beat: f64| 60.0 * (sample_rate as f64) / samples_per_beat;
    let mut starts: Vec<(i32, f64)> = sections
        .iter()
        .map(|section| {
            let start = section
                .get("startSample")
                .and_then(AssetValue::as_i64)
                .unwrap_or(0);
            let samples_per_beat = section
                .get("samplesPerBeat")
                .and_then(AssetValue::as_f64)
                .unwrap_or(0.0);
            (clamp_i32(start), samples_per_beat)
        })
        .filter(|&(_, spb)| {
            let bpm = bpm_of(spb);
            spb.is_finite() && spb > 0.0 && bpm.is_finite() && bpm > 0.0
        })
        .collect();
    starts.sort_by_key(|&(start, _)| start);

    let mut events: Vec<BpmEvent> = Vec::with_capacity(starts.len());
    let mut measure = 0.0f64;
    for (i, &(start_sample, samples_per_beat)) in starts.iter().enumerate() {
        if let Some(prev) = events.last() {
            let delta_samples = (start_sample as i64 - prev.start_sample as i64) as f64;
            measure += delta_samples / (prev.samples_per_beat * 4.0);
        }
        let bpm = bpm_of(samples_per_beat);
        events.push(BpmEvent {
            time_sec: (start_sample as f64) / (sample_rate as f64),
            measure_beat: measure,
            bpm,
            start_sample,
            samples_per_beat,
        });
        let _ = writeln!(
            preview,
            "TempoSection[{i}]: sample={start_sample}, spb={samples_per_beat:.3}, bpm={bpm:.3}, measure={measure:.3}"
        );
    }
    events
}

/// Koreography가 가리키는 트랙을 읽는다. 하나도 없으면 레인별로 나뉜 트랙을 쓴다.
fn load_tracks(
    session: &BundleSession,
    slot: &ChartSlot,
    track_path_ids: &[i64],
) -> Vec<LoadedTrack> {
    let load = |hint_lane: Option<String>, path_id: i64| LoadedTrack {
        hint_lane,
        path_id,
        object: session.read_object_by_id(path_id),
    };
    if track_path_ids.is_empty() {
        slot.split_track_path_ids
            .iter()
            .map(|(lane, &id)| load(Some(lane.clone()), id))
            .collect()
    } else {
        track_path_ids.iter().map(|&id| load(None, id)).collect()
    }
}

/// mTempoSections가 기본값(한 박 22050샘플, 44.1kHz에서 120 BPM) 하나뿐인지.
fn is_default_tempo(bpm_events: &[BpmEvent]) -> bool {
    let [only] = bpm_events else {
        return false;
    };
    (only.bpm - 120.0).abs() < 0.01 || (only.samples_per_beat - 22050.0).abs() < 0.01
}

/// beat 트랙의 박자선에서 실제 BPM을 되살린다.
fn infer_tempo(
    session: &BundleSession,
    slot: &ChartSlot,
    tracks: &[LoadedTrack],
    sample_rate: i32,
) -> Option<(f64, Vec<BpmEvent>)> {
    let split_id = slot
        .split_track_path_ids
        .get("beat")
        .copied()
        .filter(|&id| id != 0);
    let owned = split_id
        .filter(|&id| tracks.iter().all(|t| t.path_id != id))
        .and_then(|id| session.read_object_by_id(id));
    let beat = split_id
        .and_then(|id| tracks.iter().find(|t| t.path_id == id))
        .and_then(|t| t.object.as_ref())
        .or(owned.as_ref())
        .or_else(|| {
            tracks
                .iter()
                .find(|t| t.event_id().eq_ignore_ascii_case("beat"))
                .and_then(|t| t.object.as_ref())
        })?;

    let lines: Vec<i32> = array_of(beat, "mEventList")?
        .iter()
        .filter_map(|e| e.get("mStartSample").and_then(AssetValue::as_i64))
        .map(clamp_i32)
        .collect();
    beat_line_tempo::infer(&lines, sample_rate)
}

fn measure_beat_of(bpm_events: &[BpmEvent], sample: i32) -> f64 {
    let active = bpm_events
        .iter()
        .skip(1)
        .take_while(|e| e.start_sample <= sample)
        .last()
        .unwrap_or(&bpm_events[0]);
    let delta_samples = (sample as i64 - active.start_sample as i64) as f64;
    active.measure_beat + delta_samples / (active.samples_per_beat * 4.0)
}

/// 아는 레인의 트랙에서 노트를 모아 (노트, 쓰인 레인 이름)을 돌려준다.
fn read_notes(
    tracks: &[LoadedTrack],
    sample_rate: i32,
    bpm_events: &[BpmEvent],
    preview: &mut String,
) -> (Vec<ParsedNote>, Vec<String>) {
    let mut notes: Vec<ParsedNote> = Vec::new();
    let mut used_lanes: BTreeSet<String> = BTreeSet::new();

    for track in tracks {
        let Some(object) = track.object.as_ref() else {
            let _ = writeln!(
                preview,
                "Warning: Track could not be read (PathID={})",
                track.path_id
            );
            continue;
        };
        let lane = match track.event_id().trim() {
            "" => track.hint_lane.as_deref().unwrap_or(""),
            id => id,
        };
        let events = array_of(object, "mEventList").unwrap_or_default();
        let _ = writeln!(
            preview,
            "Track '{lane}' (PathID={}): {} events",
            track.path_id,
            events.len()
        );
        // beat 트랙과 판정에 쓰지 않는 트랙은 KNOWN_LANES에 없다
        if !KNOWN_LANES.iter().any(|k| k.eq_ignore_ascii_case(lane)) {
            continue;
        }

        used_lanes.insert(lane.to_string());
        for event in events {
            let start = event
                .get("mStartSample")
                .and_then(AssetValue::as_i64)
                .unwrap_or(0);
            let start_sample = clamp_i32(start);
            let end_sample = event
                .get("mEndSample")
                .and_then(AssetValue::as_i64)
                .map_or(start_sample, clamp_i32)
                .max(start_sample);
            notes.push(ParsedNote {
                time_sec: (start_sample as f64) / (sample_rate as f64),
                end_time_sec: (end_sample as f64) / (sample_rate as f64),
                measure_beat: measure_beat_of(bpm_events, start_sample),
                end_measure_beat: measure_beat_of(bpm_events, end_sample),
                start_sample,
                end_sample,
                lane_name: lane.to_string(),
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
    (notes, used_lanes.into_iter().collect())
}

/// Texture2D(또는 Sprite → Texture2D)에서 상하 반전 RGBA → PNG 바이트 추출.
/// 채보 번들에 커버가 없는 곡은 곡 목록에 보이는 자켓을 쓴다.
pub fn extract_cover_png(session: &BundleSession, song: &SongEntry) -> Option<Vec<u8>> {
    let Some(cover_pid) = song.cover_path_id else {
        return jackets::full_png(song.row.jacket.as_ref()?).ok()?;
    };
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

    texture_png::encode(&img_bytes, width, height, fmt)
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

}
