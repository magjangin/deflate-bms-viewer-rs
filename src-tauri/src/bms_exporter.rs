use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use crate::models::ParsedChart;

fn format_3dp(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    let rounded = (v * 1000.0).round() / 1000.0;
    let s = format!("{rounded:.3}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

fn sanitize_header_text(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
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

// ---------------------------------------------------------------------------
// 공통 출력 규칙: 오프셋 · BPM 테이블 · 충돌 없는 마디 그리드
// ---------------------------------------------------------------------------

/// 가장 고운 분할(한 마디 768칸)
const FINE_TICKS: usize = 768;
/// 마디 0보다 이만큼(1/384 마디) 이상 앞선 이벤트가 있으면 리드인 마디를 추가한다.
const LEAD_IN_THRESHOLD: f64 = 1.0 / 384.0;
/// 음원 시각 ↔ BPM 모델 불일치 경고 임계값 (ms)
const SYNC_WARN_MS: f64 = 5.0;
/// BMS `#BPMxx` 테이블 최대 개수 (01..FF)
const MAX_BPM_IDS: usize = 255;

fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

/// `#BMSEDITER_OFFSET` 값 포맷 (C# `ToString("0.####")` 호환). 0이면 `None` (줄 생략).
fn format_offset_ms(ms: f64) -> Option<String> {
    if !ms.is_finite() {
        return None;
    }
    let s = format!("{ms:.4}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "0" || trimmed == "-0" {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// 가장 이른 이벤트(마디 단위)가 0보다 앞서면 필요한 리드인 마디 수(정수)를 돌려준다.
fn lead_in_measures(min_beat: f64) -> f64 {
    if min_beat.is_finite() && min_beat < -LEAD_IN_THRESHOLD {
        (-min_beat - 1e-9).ceil().max(0.0)
    } else {
        0.0
    }
}

/// BMS 차트 시간(초): 마디 0 = 0초, `initial_bpm`에서 시작해 `changes`(마디, BPM) 순서로 적분한다.
fn chart_seconds_at(beat: f64, initial_bpm: f64, changes: &[(f64, f64)]) -> f64 {
    if !beat.is_finite() {
        return 0.0;
    }
    let mut sec = 0.0;
    let mut cur_beat = 0.0;
    let mut cur_bpm = if initial_bpm.is_finite() && initial_bpm > 0.0 {
        initial_bpm
    } else {
        120.0
    };
    for &(b, bpm) in changes {
        if !b.is_finite() {
            continue;
        }
        if b >= beat {
            break;
        }
        if b > cur_beat {
            sec += (b - cur_beat) * 240.0 / cur_bpm;
            cur_beat = b;
        }
        if bpm.is_finite() && bpm > 0.0 {
            cur_bpm = bpm;
        }
    }
    sec + (beat - cur_beat) * 240.0 / cur_bpm
}

/// BPM 값 키 (1e-6 단위 반올림으로 부동소수 잡음만 같은 값으로 묶는다)
fn bpm_key(bpm: f64) -> i64 {
    if !bpm.is_finite() || bpm <= 0.0 {
        return 0;
    }
    (bpm * 1_000_000.0)
        .round()
        .clamp(i64::MIN as f64, (i64::MAX - 1024) as f64) as i64
}

struct BpmTable {
    ids: HashMap<i64, String>,
    defs: Vec<(String, f64)>,
}

impl BpmTable {
    fn build<I: IntoIterator<Item = f64>>(bpms: I) -> Self {
        let mut table = BpmTable {
            ids: HashMap::new(),
            defs: Vec::new(),
        };
        for bpm in bpms {
            if !bpm.is_finite() || bpm <= 0.0 {
                continue;
            }
            let key = bpm_key(bpm);
            if table.ids.contains_key(&key) || table.defs.len() >= MAX_BPM_IDS {
                continue;
            }
            let id = format!("{:02X}", table.defs.len() + 1);
            table.ids.insert(key, id.clone());
            table.defs.push((id, bpm));
        }
        table
    }

    fn id_of(&self, bpm: f64) -> Option<&str> {
        if !bpm.is_finite() || bpm <= 0.0 {
            return None;
        }
        self.ids.get(&bpm_key(bpm)).map(String::as_str)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotKind {
    Tap,
    HoldStart,
    HoldEnd,
    Bpm,
}

#[derive(Clone, Debug)]
struct GridEvent<'a> {
    /// 마디 안 위치 (0.0 이상 1.0 미만, 반올림 전 실제 값)
    pos: f64,
    code: &'a str,
    kind: SlotKind,
}

/// 채널별 마디 라인 모음. 같은 칸이 겹쳐도 덮어쓰지 않고, 출력 시 해상도를 올리거나
/// 1/768 마디 안의 빈 칸으로 밀어 모든 이벤트를 보존한다.
#[derive(Default)]
struct EventGrid<'a> {
    lines: BTreeMap<(i32, &'static str), Vec<GridEvent<'a>>>,
    max_measure: i32,
}

impl<'a> EventGrid<'a> {
    /// (마디, 마디 안 위치)
    fn locate(beat: f64) -> (i32, f64) {
        let b = if beat.is_finite() { beat.max(0.0) } else { 0.0 };
        // 마디 끝에서 반올림으로 다음 마디 첫 칸이 되는 이벤트는 다음 마디로 넘긴다
        let whole = b.floor();
        let carry = (fine_tick(b - whole) >= FINE_TICKS) as i64;
        let measure = (whole as i64).saturating_add(carry).min(i32::MAX as i64) as i32;
        let pos = (b - measure as f64).clamp(0.0, 1.0);
        (measure, pos)
    }

    fn place(&mut self, beat: f64, channel: &'static str, code: &'a str, kind: SlotKind) {
        let (measure, pos) = Self::locate(beat);
        if measure > self.max_measure {
            self.max_measure = measure;
        }
        self.lines
            .entry((measure, channel))
            .or_default()
            .push(GridEvent { pos, code, kind });
    }

    /// 모든 라인을 `#mmmcc:` 형식으로 출력하고, 빈 칸을 찾지 못해 합쳐진(버려진) 이벤트 수를 돌려준다.
    fn render(&self, out: &mut String) -> usize {
        let mut merged = 0;
        for ((measure, channel), events) in &self.lines {
            let (res, slots, lost) = resolve_line(events);
            merged += lost;
            let step = slots.iter().fold(res, |g, &(t, _)| gcd(g, t)).max(1);
            let mut cells = vec!["00"; res / step];
            for &(t, code) in &slots {
                cells[t / step] = code;
            }
            let _ = write!(out, "#{measure:03}{channel}:");
            for c in cells {
                out.push_str(c);
            }
            out.push('\n');
        }
        merged
    }
}

/// 마디 안 위치를 놓을 768분할 칸(마디 끝이면 768). 192분할로 반올림하면 1/128·1/256마디나 5·7연음이
/// 최대 1/384마디 어긋난다(줄 길이는 `render`가 최대공약수로 줄이므로 길어지지 않는다).
fn fine_tick(pos: f64) -> usize {
    if !pos.is_finite() || pos <= 0.0 {
        return 0;
    }
    (pos * FINE_TICKS as f64).round().max(0.0) as usize
}

fn tick_at(pos: f64) -> usize {
    fine_tick(pos).min(FINE_TICKS - 1)
}

/// 한 라인의 이벤트를 칸에 배치한다. 반환: (해상도, (틱, 코드) 목록, 합쳐진 이벤트 수)
fn resolve_line<'a>(events: &'a [GridEvent<'a>]) -> (usize, Vec<(usize, &'a str)>, usize) {
    // 같은 위치의 BPM 변경은 마지막 값만 의미가 있으므로 덮어쓴다 (경고 대상 아님).
    let mut evs: Vec<&GridEvent<'a>> = Vec::with_capacity(events.len());
    for e in events {
        if e.kind == SlotKind::Bpm {
            let t = tick_at(e.pos);
            if let Some(i) = evs
                .iter()
                .position(|o| o.kind == SlotKind::Bpm && tick_at(o.pos) == t)
            {
                evs[i] = e;
                continue;
            }
        }
        evs.push(e);
    }

    // 1) 모든 이벤트가 서로 다른 칸에 들어가면 그대로 쓴다.
    let mut used = [false; FINE_TICKS];
    if evs
        .iter()
        .all(|e| !std::mem::replace(&mut used[tick_at(e.pos)], true))
    {
        let slots = evs.iter().map(|e| (tick_at(e.pos), e.code)).collect();
        return (FINE_TICKS, slots, 0);
    }

    // 2) 겹치면(동시 노트 · 끝=다음 시작) 끝 마커를 먼저 고정하고,
    //    나머지는 1/768 마디 이웃 빈 칸으로 민다. 홀드 시작은 뒤로만 민다.
    let rank = |k: SlotKind| match k {
        SlotKind::HoldEnd => 0,
        SlotKind::Bpm => 1,
        SlotKind::HoldStart | SlotKind::Tap => 2,
    };
    let mut order = evs;
    order.sort_by(|a, b| {
        rank(a.kind)
            .cmp(&rank(b.kind))
            .then(tick_at(a.pos).cmp(&tick_at(b.pos)))
    });
    let mut taken = vec![false; FINE_TICKS];
    let mut slots: Vec<(usize, &'a str)> = Vec::with_capacity(order.len());
    let mut lost = 0;
    for e in order {
        let d = tick_at(e.pos) as i64;
        let deltas: &[i64] = match e.kind {
            SlotKind::HoldEnd => &[0, -1, 1],
            SlotKind::HoldStart => &[0, 1],
            SlotKind::Bpm => &[0],
            SlotKind::Tap => &[0, 1, -1],
        };
        let free = deltas
            .iter()
            .map(|o| d + o)
            .find(|&t| t >= 0 && (t as usize) < FINE_TICKS && !taken[t as usize]);
        match free {
            Some(t) => {
                taken[t as usize] = true;
                slots.push((t as usize, e.code));
            }
            None => lost += 1,
        }
    }
    slots.sort_by_key(|s| s.0);
    (FINE_TICKS, slots, lost)
}

/// 출력 경고 문구 (UI 상태줄 / 추출 로그에 표시)
fn collect_warnings(merged: usize, dropped_bpm: usize, sync: Option<(usize, f64)>) -> Vec<String> {
    let mut w = Vec::new();
    if merged > 0 {
        w.push(format!(
            "같은 채널·위치에 겹친 이벤트 {merged}개를 1/768 마디 안에 배치하지 못해 합쳤습니다."
        ));
    }
    if dropped_bpm > 0 {
        w.push(format!(
            "BPM 값 종류가 {MAX_BPM_IDS}개를 넘어 BPM 변경 {dropped_bpm}개를 출력하지 못했습니다."
        ));
    }
    if let Some((count, max_ms)) = sync {
        if count > 0 {
            w.push(format!(
                "노트 {count}개가 BPM 모델과 음원 시각이 {SYNC_WARN_MS}ms 이상 어긋납니다 (최대 {max_ms:.1}ms, 정지·워프 구간 추정)."
            ));
        }
    }
    w
}

impl EventGrid<'_> {
    /// 이 박자가 놓일 칸이 비어 있는지
    fn is_free(&self, beat: f64, channel: &'static str) -> bool {
        let (measure, pos) = Self::locate(beat);
        let t = tick_at(pos);
        self.lines
            .get(&(measure, channel))
            .is_none_or(|evs| evs.iter().all(|e| tick_at(e.pos) != t))
    }
}

/// BMS 변환 결과 (텍스트 + 손실·불일치 경고)
pub struct BmsOutput {
    pub text: String,
    /// 출력 중 생긴 손실·불일치 경고 (비어 있으면 문제 없음)
    pub warnings: Vec<String>,
}

/// DEFLATE Koreography 파싱 결과를 `#BMSEDITER_PROFILE deflate` 규격(`.bms`)으로 변환한다.
/// (경고가 필요 없는 호출용 간편 함수 — 앱 본체는 [`to_bms_report`]를 쓴다)
#[allow(dead_code)]
pub fn to_bms(chart: &ParsedChart, title_override: Option<&str>) -> String {
    to_bms_report(chart, title_override).text
}

/// [`to_bms`]와 같지만 출력 경고도 함께 돌려준다.
pub fn to_bms_report(chart: &ParsedChart, title_override: Option<&str>) -> BmsOutput {
    let mut sb = String::with_capacity(4096);
    let title = sanitize_header_text(title_override.unwrap_or(&chart.song_id));
    let chart_name = sanitize_header_text(&chart.chart_name);
    let initial_bpm = if chart.initial_bpm.is_finite() && chart.initial_bpm > 0.0 {
        chart.initial_bpm
    } else {
        120.0
    };

    // 파서 시간 모델: 마디 0 = 첫 TempoSection의 startSample. 그 음원 시각 T0를 오프셋으로 쓰고,
    // 0보다 앞선 노트가 있으면 정수 마디 리드인을 붙인다. (beat 트랙에서 BPM을 추정한 경우 T0 = 0)
    let min_beat = chart
        .notes
        .iter()
        .map(|n| n.measure_beat)
        .chain(chart.bpm_events.iter().map(|e| e.measure_beat))
        .fold(0.0_f64, f64::min);
    let lead = lead_in_measures(min_beat);
    let first = chart.bpm_events.first();
    let anchor_bpm = first
        .map(|e| e.bpm)
        .filter(|b| b.is_finite() && *b > 0.0)
        .unwrap_or(initial_bpm);
    let t0 = first
        .filter(|e| e.time_sec.is_finite() && e.measure_beat.is_finite())
        .map(|e| e.time_sec - e.measure_beat * 240.0 / anchor_bpm)
        .unwrap_or(0.0)
        - lead * 240.0 / anchor_bpm;
    let raw_offset_ms = -t0 * 1000.0;
    let offset_ms = if raw_offset_ms.is_finite() {
        raw_offset_ms
    } else {
        0.0
    };

    let _ = writeln!(sb, "*---------------------- HEADER FIELD");
    let _ = writeln!(sb, "#PLAYER 1");
    let _ = writeln!(sb, "#TITLE {title} [{chart_name}]");
    let _ = writeln!(sb, "#SUBTITLE DEFLATE");
    let _ = writeln!(sb, "#BPM {}", format_3dp(initial_bpm));
    let _ = writeln!(sb, "#BMSEDITER_PROFILE deflate");
    if let Some(v) = format_offset_ms(raw_offset_ms) {
        let _ = writeln!(sb, "#BMSEDITER_OFFSET {v}");
    }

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

    // 확장 BPM 테이블 (#BPM01..#BPMFF, 1e-6 단위로 같은 값 병합)
    // 첫 구간 BPM이 #BPM과 같으면 헤더로 충분하다. 다르면(첫머리를 맞춘 곡) 0마디에도 적는다
    let header_covers_first = first.is_some_and(|e| (e.bpm - initial_bpm).abs() < 5e-4);
    let written_bpms = &chart.bpm_events[usize::from(header_covers_first)..];
    let bpm_table = BpmTable::build(written_bpms.iter().map(|e| e.bpm));
    for (id, bpm) in &bpm_table.defs {
        let _ = writeln!(sb, "#BPM{id} {}", format_3dp(*bpm));
    }

    let _ = writeln!(sb);
    let _ = writeln!(sb, "*---------------------- MAIN DATA FIELD");

    let mut grid = EventGrid::default();
    let mut dropped_bpm = 0usize;
    let mut bpm_changes: Vec<(f64, f64)> = Vec::new();

    for ev in written_bpms {
        if !ev.bpm.is_finite() || ev.bpm <= 0.0 || !ev.measure_beat.is_finite() {
            continue;
        }
        match bpm_table.id_of(ev.bpm) {
            Some(code) => {
                grid.place(ev.measure_beat + lead, "08", code, SlotKind::Bpm);
                bpm_changes.push((ev.measure_beat + lead, ev.bpm));
            }
            None => dropped_bpm += 1,
        }
    }

    // 채널별로 이미 놓인 홀드 구간 (시작, 끝). 같은 채널에서 홀드가 겹치면 시작/끝 짝이 꼬인다.
    let mut hold_spans: HashMap<&'static str, Vec<(f64, f64)>> = HashMap::new();
    let overlaps_hold =
        |spans: &HashMap<&'static str, Vec<(f64, f64)>>, ch: &str, a: f64, b: f64| {
            spans
                .get(ch)
                .is_some_and(|v| v.iter().any(|&(s, e)| a <= e && s <= b))
        };

    for note in &chart.notes {
        if !note.measure_beat.is_finite() {
            continue;
        }
        let Some(m) = try_map_lane(&note.lane_name) else {
            continue;
        };
        let head = note.measure_beat + lead;
        if note.is_hold()
            && !m.head_code.is_empty()
            && note.end_measure_beat.is_finite()
            && note.end_measure_beat >= note.measure_beat
        {
            // 머리와 꼬리를 한 채널에 둔다: 1P가 두 틱 모두 비어 있고 다른 홀드와 겹치지 않으면 1P,
            // 아니면 2P가 그 조건을 만족할 때 2P, 둘 다 안 되면 1P (그리드가 1/768 마디 안에서 해소)
            let tail = note.end_measure_beat + lead;
            let fits = |ch: &'static str| {
                grid.is_free(head, ch)
                    && grid.is_free(tail, ch)
                    && !overlaps_hold(&hold_spans, ch, head, tail)
            };
            let ch = if fits(m.ch_1p) {
                m.ch_1p
            } else if fits(m.ch_2p) {
                m.ch_2p
            } else {
                m.ch_1p
            };
            grid.place(head, ch, m.head_code, SlotKind::HoldStart);
            grid.place(tail, ch, m.tail_code, SlotKind::HoldEnd);
            hold_spans.entry(ch).or_default().push((head, tail));
        } else {
            let ch = if grid.is_free(head, m.ch_1p) || !grid.is_free(head, m.ch_2p) {
                m.ch_1p
            } else {
                m.ch_2p
            };
            grid.place(head, ch, m.tap_code, SlotKind::Tap);
        }
    }

    let merged = grid.render(&mut sb);

    // 진단: 모든 노트에서 (차트 시간 - 음원 시간)이 -T0로 일정한지 확인
    let mut off_sync = 0usize;
    let mut max_dev_ms = 0.0_f64;
    for note in &chart.notes {
        if !note.measure_beat.is_finite() || !note.time_sec.is_finite() {
            continue;
        }
        let chart_sec = chart_seconds_at(note.measure_beat + lead, initial_bpm, &bpm_changes);
        let dev_ms = ((chart_sec - note.time_sec) * 1000.0 - offset_ms).abs();
        if dev_ms > SYNC_WARN_MS {
            off_sync += 1;
            max_dev_ms = max_dev_ms.max(dev_ms);
        }
    }

    BmsOutput {
        text: sb,
        warnings: collect_warnings(merged, dropped_bpm, Some((off_sync, max_dev_ms))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{BpmEvent, ParsedNote};

    type ReadBackEvent = (String, f64, f64, String);

    /// 테스트용 최소 BMS 리더: (#BPM, #BMSEDITER_OFFSET ms, [(채널, 차트 초, 마디 위치, 코드)])
    fn read_back(text: &str) -> (f64, f64, Vec<ReadBackEvent>) {
        let mut initial = 120.0;
        let mut offset = 0.0;
        let mut defs: HashMap<String, f64> = HashMap::new();
        let mut raw: Vec<(String, f64, String)> = Vec::new();
        for line in text.lines() {
            if let Some(v) = line.strip_prefix("#BPM ") {
                initial = v.trim().parse().unwrap();
            } else if let Some(v) = line.strip_prefix("#BMSEDITER_OFFSET ") {
                offset = v.trim().parse().unwrap();
            } else if line.starts_with("#BPM") && line.len() > 7 && &line[6..7] == " " {
                defs.insert(line[4..6].to_string(), line[7..].trim().parse().unwrap());
            } else if line.len() > 7
                && line.as_bytes()[6] == b':'
                && line[1..4].chars().all(|c| c.is_ascii_digit())
            {
                let measure: f64 = line[1..4].parse().unwrap();
                let ch = line[4..6].to_string();
                let body = &line[7..];
                let n = body.len() / 2;
                for i in 0..n {
                    let code = &body[i * 2..i * 2 + 2];
                    if code != "00" {
                        raw.push((ch.clone(), measure + i as f64 / n as f64, code.to_string()));
                    }
                }
            }
        }
        let mut changes: Vec<(f64, f64)> = raw
            .iter()
            .filter(|(ch, _, _)| ch == "08")
            .map(|(_, b, c)| (*b, defs[c]))
            .collect();
        changes.sort_by(|a, b| a.0.total_cmp(&b.0));
        let events = raw
            .into_iter()
            .filter(|(ch, _, _)| ch != "08")
            .map(|(ch, b, c)| (ch, chart_seconds_at(b, initial, &changes), b, c))
            .collect();
        (initial, offset, events)
    }

    fn note(lane: &str, beat: f64, end_beat: f64, spb: f64, sr: f64, base: i32) -> ParsedNote {
        // 마디 = 4박, 샘플 = base + beat*4*spb
        let start_sample = base + (beat * 4.0 * spb).round() as i32;
        let end_sample = base + (end_beat * 4.0 * spb).round() as i32;
        ParsedNote {
            time_sec: start_sample as f64 / sr,
            end_time_sec: end_sample as f64 / sr,
            measure_beat: beat,
            end_measure_beat: end_beat,
            start_sample,
            end_sample,
            lane_name: lane.into(),
        }
    }

    fn chart_with(notes: Vec<ParsedNote>, base: i32) -> ParsedChart {
        let sr = 44100;
        ParsedChart {
            song_id: "t".into(),
            chart_name: "Hard".into(),
            sample_rate: sr,
            initial_bpm: 120.0,
            duration_sec: 10.0,
            lane_names: vec![],
            notes,
            bpm_events: vec![BpmEvent {
                time_sec: base as f64 / sr as f64,
                measure_beat: 0.0,
                bpm: 120.0,
                start_sample: base,
                samples_per_beat: 22050.0,
            }],
            raw_preview_text: String::new(),
        }
    }

    #[test]
    fn offset_follows_first_tempo_section_start() {
        // 첫 TempoSection이 음원 1.5초(66150 샘플)에서 시작 → 차트 = 음원 - 1.5초
        let base = 66150;
        let notes = vec![
            note("hihat_1", 0.0, 0.0, 22050.0, 44100.0, base),
            note("kick_left", 1.25, 1.25, 22050.0, 44100.0, base),
        ];
        let chart = chart_with(notes, base);
        let out = to_bms_report(&chart, None);
        assert!(out
            .text
            .contains("#BMSEDITER_PROFILE deflate\n#BMSEDITER_OFFSET -1500\n"));
        let (_, offset_ms, events) = read_back(&out.text);
        for n in &chart.notes {
            let want = n.time_sec + offset_ms / 1000.0;
            assert!(events
                .iter()
                .any(|(_, sec, _, _)| (sec - want).abs() < 0.002));
        }
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    }

    #[test]
    fn early_note_adds_lead_in_and_positive_offset() {
        // 마디 0이 음원 0.5초, 노트 하나가 그보다 0.25마디(0.5초) 앞(음원 0초)
        let base = 22050;
        let notes = vec![note("hihat_2", -0.25, -0.25, 22050.0, 44100.0, base)];
        let chart = chart_with(notes, base);
        let out = to_bms_report(&chart, None);
        // T0 = 0.5 - 1마디(2초) = -1.5초 → 오프셋 +1500
        assert!(out.text.contains("#BMSEDITER_OFFSET 1500\n"));
        assert!(out.text.contains("#00011:00000002"));
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    }

    #[test]
    fn hold_keeps_head_and_tail_on_one_channel() {
        // 1P(16) 꼬리 위치에 snare_left 탭이 먼저 있으면 hihat_1 홀드는 머리·꼬리 모두 2P(26)로 간다.
        let base = 0;
        let notes = vec![
            note("snare_left", 0.5, 0.5, 22050.0, 44100.0, base),
            note("hihat_1", 0.0, 0.5, 22050.0, 44100.0, base),
        ];
        let out = to_bms_report(&chart_with(notes, base), None);
        assert!(out.text.contains("#00016:0007"), "{}", out.text);
        assert!(out.text.contains("#00026:0B0A"), "{}", out.text);
        assert!(!out.text.contains("#BMSEDITER_OFFSET"));
    }

    #[test]
    fn chained_holds_and_simultaneous_notes_are_not_overwritten() {
        let base = 0;
        let notes = vec![
            // 같은 레인 연속 홀드: 첫 끝 = 두 번째 시작 (0.5) → 두 번째는 2P로 가서 정확한 위치 유지
            note("hihat_2", 0.0, 0.5, 22050.0, 44100.0, base),
            note("hihat_2", 0.5, 0.75, 22050.0, 44100.0, base),
            // 같은 채널(16/26)을 쓰는 세 노트가 같은 틱에 동시에 → 1P, 2P, 1P(1/768 마디 뒤)
            note("hihat_1", 1.0, 1.0, 22050.0, 44100.0, base),
            note("snare_left", 1.0, 1.0, 22050.0, 44100.0, base),
            note("hihat_1", 1.0, 1.0, 22050.0, 44100.0, base),
        ];
        let out = to_bms_report(&chart_with(notes, base), None);
        let (_, _, events) = read_back(&out.text);
        let count = |code: &str| events.iter().filter(|(_, _, _, c)| c == code).count();
        assert_eq!(count("0D"), 2, "{}", out.text);
        assert_eq!(count("0C"), 2, "{}", out.text);
        assert_eq!(count("01"), 2, "{}", out.text);
        assert_eq!(count("07"), 1, "{}", out.text);
        assert!(out.text.contains("#00011:0D0C"), "{}", out.text);
        assert!(out.text.contains("#00021:00000D0C"), "{}", out.text);
        assert!(out.text.contains("#00126:07"), "{}", out.text);
        assert!(events.iter().any(|(ch, _, b, c)| ch == "16"
            && c == "01"
            && (b - (1.0 + 1.0 / 768.0)).abs() < 1e-9));
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    }

    #[test]
    fn hold_start_shifts_after_end_when_both_channels_are_taken() {
        let base = 0;
        let notes = vec![
            note("hihat_2", 0.0, 0.5, 22050.0, 44100.0, base), // 11
            note("kick_left", 0.25, 0.5, 22050.0, 44100.0, base), // 11과 겹침 → 21
            note("hihat_2", 0.5, 0.75, 22050.0, 44100.0, base), // 둘 다 0.5 사용 중 → 11, 시작만 뒤로
        ];
        let out = to_bms_report(&chart_with(notes, base), None);
        let (_, _, events) = read_back(&out.text);
        let at = |ch: &str, code: &str, b: f64| {
            events
                .iter()
                .any(|(c, _, x, k)| c == ch && k == code && (x - b).abs() < 1e-9)
        };
        assert!(at("11", "0C", 0.5), "{}", out.text);
        assert!(at("11", "0D", 0.5 + 1.0 / 768.0), "{}", out.text);
        assert!(at("11", "0C", 0.75), "{}", out.text);
        assert!(at("21", "0J", 0.25) && at("21", "0I", 0.5), "{}", out.text);
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    }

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

    #[test]
    fn grid_prefers_a_resolution_that_keeps_positions_exact() {
        // 1/128 마디 간격은 192 분할에서는 반올림되지만 서로 다른 칸에 들어간다.
        // 이런 경우에도 오차 없는 384 분할을 골라야 한다.
        let mut grid = EventGrid::default();
        for i in 0..3 {
            grid.place(i as f64 / 128.0, "11", "01", SlotKind::Tap);
        }
        let mut out = String::new();
        assert_eq!(grid.render(&mut out), 0);
        let line = out.trim_end();
        assert!(line.starts_with("#00011:010101"), "{line}");
        assert_eq!(line.len() - "#00011:".len(), 128 * 2, "{line}");
    }

    #[test]
    fn sanitizes_title_newlines_and_non_finite_values() {
        let chart = ParsedChart {
            song_id: "001".into(),
            chart_name: "Hard\n#BPM 999".into(),
            sample_rate: 44100,
            initial_bpm: f64::NAN,
            duration_sec: 1.0,
            lane_names: vec!["hihat_1".into()],
            notes: vec![
                ParsedNote {
                    time_sec: f64::NAN,
                    end_time_sec: f64::INFINITY,
                    measure_beat: f64::NAN,
                    end_measure_beat: f64::INFINITY,
                    start_sample: 0,
                    end_sample: 0,
                    lane_name: "hihat_1".into(),
                },
                ParsedNote {
                    time_sec: 0.0,
                    end_time_sec: 1.0,
                    measure_beat: 0.0,
                    end_measure_beat: f64::INFINITY,
                    start_sample: 0,
                    end_sample: 44100,
                    lane_name: "hihat_1".into(),
                },
            ],
            bpm_events: vec![
                BpmEvent {
                    time_sec: f64::INFINITY,
                    measure_beat: f64::NAN,
                    bpm: f64::INFINITY,
                    start_sample: 0,
                    samples_per_beat: f64::NAN,
                },
                BpmEvent {
                    time_sec: 1.0,
                    measure_beat: 0.5,
                    bpm: f64::NAN,
                    start_sample: 44100,
                    samples_per_beat: 22050.0,
                },
            ],
            raw_preview_text: String::new(),
        };
        let out = to_bms_report(&chart, Some("Line1\r\n#WAV01 evil.wav"));
        assert!(out
            .text
            .contains("#TITLE Line1  #WAV01 evil.wav [Hard #BPM 999]\n"), "{}", out.text);
        assert!(out.text.contains("#BPM 120\n"), "{}", out.text);
        assert!(!out.text.contains("#BPM01"), "{}", out.text);
        assert!(!out.text.contains("NaN"), "{}", out.text);
        assert!(!out.text.contains("inf"), "{}", out.text);
        assert!(out.text.contains("#00016:01\n"), "{}", out.text);
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    }

    /// 렌더 결과 한 줄에서 채워진 칸의 (마디 안 위치) 목록
    fn line_positions(line: &str) -> Vec<f64> {
        let data = &line[7..];
        let n = data.len() / 2;
        (0..n)
            .filter(|i| &data[i * 2..i * 2 + 2] != "00")
            .map(|i| i as f64 / n as f64)
            .collect()
    }

    #[test]
    fn grid_rounds_off_grid_notes_to_768ths() {
        // 5·7연음은 192분할로 놓으면 최대 1/384마디(BPM 120에서 5.2ms) 어긋난다
        for div in [5usize, 7, 11] {
            let mut grid = EventGrid::default();
            for i in 0..div {
                grid.place(i as f64 / div as f64, "11", "01", SlotKind::Tap);
            }
            let mut out = String::new();
            assert_eq!(grid.render(&mut out), 0);
            let got = line_positions(out.trim_end());
            assert_eq!(got.len(), div, "{out}");
            for (i, pos) in got.iter().enumerate() {
                assert!(
                    (pos - i as f64 / div as f64).abs() <= 0.5001 / 768.0,
                    "1/{div} #{i}: {pos}"
                );
            }
        }
    }

    #[test]
    fn grid_keeps_jittered_notes_on_the_192_grid() {
        // 음원 시각에서 되돌린 위치의 작은 흔들림 때문에 줄이 768칸으로 늘어나지 않는다
        let mut grid = EventGrid::default();
        grid.place(0.25 + 0.0005, "11", "01", SlotKind::Tap);
        grid.place(0.75 - 0.0005, "11", "01", SlotKind::Tap);
        let mut out = String::new();
        assert_eq!(grid.render(&mut out), 0);
        assert_eq!(out.trim_end(), "#00011:00010001");
    }

    #[test]
    fn grid_carries_only_near_measure_ends_to_the_next_measure() {
        let mut grid = EventGrid::default();
        grid.place(1.0 - 0.4 / 768.0, "11", "01", SlotKind::Tap);
        grid.place(3.0 - 1.4 / 768.0, "11", "01", SlotKind::Tap);
        let mut out = String::new();
        assert_eq!(grid.render(&mut out), 0);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "#00111:01");
        assert!(lines[1].starts_with("#00211:"), "{out}");
        assert_eq!(line_positions(lines[1]), vec![767.0 / 768.0]);
    }
}
