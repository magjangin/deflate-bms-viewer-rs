use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use crate::models::ParsedChart;

const TICKS_PER_MEASURE: usize = 192;

fn format_3dp(v: f64) -> String {
    let rounded = (v * 1000.0).round() / 1000.0;
    let s = format!("{rounded:.3}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

struct LaneMapping {
    ch_1p: &'static str,
    ch_2p: &'static str,
    tap_code: &'static str,
    head_code: &'static str,
    tail_code: &'static str,
}

fn try_map_lane(lane_name: &str) -> Option<LaneMapping> {
    match lane_name.trim().to_ascii_lowercase().as_str() {
        "hihat_1" => Some(LaneMapping {
            ch_1p: "16",
            ch_2p: "26",
            tap_code: "01",
            head_code: "0B",
            tail_code: "0A",
        }),
        "hihat_2" => Some(LaneMapping {
            ch_1p: "11",
            ch_2p: "21",
            tap_code: "02",
            head_code: "0D",
            tail_code: "0C",
        }),
        "hihat_3" => Some(LaneMapping {
            ch_1p: "12",
            ch_2p: "22",
            tap_code: "03",
            head_code: "0F",
            tail_code: "0E",
        }),
        "hihat_4" => Some(LaneMapping {
            ch_1p: "13",
            ch_2p: "23",
            tap_code: "04",
            head_code: "0H",
            tail_code: "0G",
        }),
        "kick_left" => Some(LaneMapping {
            ch_1p: "11",
            ch_2p: "21",
            tap_code: "05",
            head_code: "0J",
            tail_code: "0I",
        }),
        "kick_right" => Some(LaneMapping {
            ch_1p: "12",
            ch_2p: "22",
            tap_code: "06",
            head_code: "0L",
            tail_code: "0K",
        }),
        "snare_left" => Some(LaneMapping {
            ch_1p: "16",
            ch_2p: "26",
            tap_code: "07",
            head_code: "0N",
            tail_code: "0M",
        }),
        "snare_right" => Some(LaneMapping {
            ch_1p: "13",
            ch_2p: "23",
            tap_code: "08",
            head_code: "0P",
            tail_code: "0O",
        }),
        "drop" => Some(LaneMapping {
            ch_1p: "14",
            ch_2p: "24",
            tap_code: "09",
            head_code: "",
            tail_code: "",
        }),
        _ => None,
    }
}

fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

fn gcd_all(arr: &[String]) -> usize {
    let mut g = TICKS_PER_MEASURE;
    for (i, code) in arr.iter().enumerate() {
        if code != "00" {
            g = gcd(g, i);
        }
    }
    g.max(1)
}

/// DEFLATE Koreography 파싱 결과를 `#BMSEDITER_PROFILE deflate` 규격(`.bms`)으로 변환한다.
pub fn to_bms(chart: &ParsedChart, title_override: Option<&str>) -> String {
    let mut sb = String::with_capacity(4096);
    let title = title_override.unwrap_or(&chart.song_id);

    let _ = writeln!(sb, "*---------------------- HEADER FIELD");
    let _ = writeln!(sb, "#PLAYER 1");
    let _ = writeln!(sb, "#TITLE {title} [{}]", chart.chart_name);
    let _ = writeln!(sb, "#SUBTITLE DEFLATE");
    let _ = writeln!(sb, "#BPM {}", format_3dp(chart.initial_bpm));
    let _ = writeln!(sb, "#BMSEDITER_PROFILE deflate");

    // 단노트 (#WAV01 ~ #WAV09)
    let _ = writeln!(sb, "#WAV01 hihat_1.wav");
    let _ = writeln!(sb, "#WAV02 hihat_2.wav");
    let _ = writeln!(sb, "#WAV03 hihat_3.wav");
    let _ = writeln!(sb, "#WAV04 hihat_4.wav");
    let _ = writeln!(sb, "#WAV05 kick_left.wav");
    let _ = writeln!(sb, "#WAV06 kick_right.wav");
    let _ = writeln!(sb, "#WAV07 snare_left.wav");
    let _ = writeln!(sb, "#WAV08 snare_right.wav");
    let _ = writeln!(sb, "#WAV09 drop.wav");

    // 홀드 쌍 (#WAV0A ~ #WAV0P)
    let _ = writeln!(sb, "#WAV0A hihat_1 홀드 끝.wav");
    let _ = writeln!(sb, "#WAV0B hihat_1 홀드 시작.wav");
    let _ = writeln!(sb, "#WAV0C hihat_2 홀드 끝.wav");
    let _ = writeln!(sb, "#WAV0D hihat_2 홀드 시작.wav");
    let _ = writeln!(sb, "#WAV0E hihat_3 홀드 끝.wav");
    let _ = writeln!(sb, "#WAV0F hihat_3 홀드 시작.wav");
    let _ = writeln!(sb, "#WAV0G hihat_4 홀드 끝.wav");
    let _ = writeln!(sb, "#WAV0H hihat_4 홀드 시작.wav");
    let _ = writeln!(sb, "#WAV0I kick_left 홀드 끝.wav");
    let _ = writeln!(sb, "#WAV0J kick_left 홀드 시작.wav");
    let _ = writeln!(sb, "#WAV0K kick_right 홀드 끝.wav");
    let _ = writeln!(sb, "#WAV0L kick_right 홀드 시작.wav");
    let _ = writeln!(sb, "#WAV0M snare_left 홀드 끝.wav");
    let _ = writeln!(sb, "#WAV0N snare_left 홀드 시작.wav");
    let _ = writeln!(sb, "#WAV0O snare_right 홀드 끝.wav");
    let _ = writeln!(sb, "#WAV0P snare_right 홀드 시작.wav");

    // 확장 BPM 테이블 (#BPM01..)
    let mut bpm_ids: HashMap<i64, String> = HashMap::new();
    let mut next_bpm_idx: usize = 1;
    for ev in chart.bpm_events.iter().skip(1) {
        let key = (ev.bpm * 1000.0).round() as i64;
        if bpm_ids.contains_key(&key) {
            continue;
        }
        let id = format!("{next_bpm_idx:02X}");
        let rounded = (key as f64) / 1000.0;
        let _ = writeln!(sb, "#BPM{id} {}", format_3dp(rounded));
        bpm_ids.insert(key, id);
        next_bpm_idx += 1;
        if next_bpm_idx > 255 {
            break;
        }
    }

    let _ = writeln!(sb);
    let _ = writeln!(sb, "*---------------------- MAIN DATA FIELD");

    let mut events_by_measure: BTreeMap<(i32, String), Vec<String>> = BTreeMap::new();

    let mut place_event =
        |beat_raw: f64, primary_channel: &str, code: &str, overflow_channel: Option<&str>| {
            let beat = beat_raw.max(0.0);
            let mut measure = beat.floor() as i32;
            let mut tick = ((beat - measure as f64) * TICKS_PER_MEASURE as f64).round() as usize;
            if tick >= TICKS_PER_MEASURE {
                measure += 1;
                tick -= TICKS_PER_MEASURE;
            }

            let mut channel = primary_channel.to_string();
            if let Some(existing) = events_by_measure.get(&(measure, channel.clone())) {
                if existing[tick] != "00" {
                    if let Some(ov) = overflow_channel {
                        if !ov.is_empty() {
                            channel = ov.to_string();
                        }
                    }
                }
            }

            let arr = events_by_measure
                .entry((measure, channel))
                .or_insert_with(|| vec!["00".to_string(); TICKS_PER_MEASURE]);
            arr[tick] = code.to_string();
        };

    for ev in chart.bpm_events.iter().skip(1) {
        let key = (ev.bpm * 1000.0).round() as i64;
        if let Some(id) = bpm_ids.get(&key) {
            place_event(ev.measure_beat, "08", id, None);
        }
    }

    for note in &chart.notes {
        let Some(m) = try_map_lane(&note.lane_name) else {
            continue;
        };
        if note.is_hold() && !m.head_code.is_empty() {
            place_event(note.measure_beat, m.ch_1p, m.head_code, Some(m.ch_2p));
            place_event(note.end_measure_beat, m.ch_1p, m.tail_code, Some(m.ch_2p));
        } else {
            place_event(note.measure_beat, m.ch_1p, m.tap_code, Some(m.ch_2p));
        }
    }

    for ((measure, channel), arr) in &events_by_measure {
        let step = gcd_all(arr);
        let _ = write!(sb, "#{measure:03}{channel}:");
        let mut i = 0;
        while i < TICKS_PER_MEASURE {
            sb.push_str(&arr[i]);
            i += step;
        }
        let _ = writeln!(sb);
    }

    sb
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{BpmEvent, ParsedNote};

    #[test]
    fn parsed_note_is_hold_requires_positive_span_and_duration_over_threshold() {
        let tap = ParsedNote {
            time_sec: 1.0,
            end_time_sec: 1.05,
            measure_beat: 0.5,
            end_measure_beat: 0.525,
            start_sample: 44100,
            end_sample: 46305,
            lane_name: "hihat_1".into(),
        };
        let hold = ParsedNote {
            time_sec: 1.0,
            end_time_sec: 1.5,
            measure_beat: 0.5,
            end_measure_beat: 0.75,
            start_sample: 44100,
            end_sample: 66150,
            lane_name: "hihat_1".into(),
        };
        assert!(!tap.is_hold());
        assert!(hold.is_hold());
    }

    #[test]
    fn to_bms_generates_valid_header_notes_and_overflow() {
        let notes = vec![
            ParsedNote {
                time_sec: 0.0,
                end_time_sec: 0.0,
                measure_beat: 0.0,
                end_measure_beat: 0.0,
                start_sample: 0,
                end_sample: 0,
                lane_name: "hihat_1".into(),
            },
            // 동일 틱 중첩 (hihat_1과 snare_left는 둘 다 16 -> 오버플로 26)
            ParsedNote {
                time_sec: 0.0,
                end_time_sec: 0.0,
                measure_beat: 0.0,
                end_measure_beat: 0.0,
                start_sample: 0,
                end_sample: 0,
                lane_name: "snare_left".into(),
            },
            ParsedNote {
                time_sec: 0.5,
                end_time_sec: 1.0,
                measure_beat: 0.25,
                end_measure_beat: 0.5,
                start_sample: 22050,
                end_sample: 44100,
                lane_name: "hihat_2".into(),
            },
        ];
        let bpms = vec![
            BpmEvent {
                time_sec: 0.0,
                measure_beat: 0.0,
                bpm: 120.0,
                start_sample: 0,
                samples_per_beat: 22050.0,
            },
            BpmEvent {
                time_sec: 2.0,
                measure_beat: 1.0,
                bpm: 150.0,
                start_sample: 88200,
                samples_per_beat: 17640.0,
            },
        ];
        let chart = ParsedChart {
            song_id: "074".into(),
            chart_name: "Hard".into(),
            sample_rate: 44100,
            initial_bpm: 120.0,
            duration_sec: 2.0,
            lane_names: vec!["hihat_1".into(), "hihat_2".into(), "snare_left".into()],
            notes,
            bpm_events: bpms,
            raw_preview_text: "preview".into(),
        };

        assert_eq!(chart.tap_count(), 2);
        assert_eq!(chart.hold_count(), 1);

        let bms = to_bms(&chart, Some("DEFLATE Test Song"));
        assert!(bms.contains("#TITLE DEFLATE Test Song [Hard]"));
        assert!(bms.contains("#BMSEDITER_PROFILE deflate"));
        assert!(bms.contains("#BPM 120"));
        assert!(bms.contains("#BPM01 150"));
        assert!(bms.contains("#00016:01"));
        assert!(bms.contains("#00026:07"));
        assert!(bms.contains("#00011:000D0C00"));
        assert!(bms.contains("#00108:01"));
    }
}
