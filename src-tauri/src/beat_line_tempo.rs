//! 게임 화면의 가로줄(beat 트랙)에서 BPM 구간을 되살린다. 대부분의 곡은 mTempoSections가 기본값 그대로라
//! 실제 BPM은 여기에만 있다. .NET판 BeatLineTempo.cs와 같은 규칙이다.

use crate::models::BpmEvent;

#[derive(Clone, Copy)]
struct Run {
    start_sample: i32,
    count: usize,
    interval: f64,
}

/// 줄이 모자라면 `None`. 첫 값은 가장 긴 구간의 BPM(화면·헤더 표시용)이다.
pub fn infer(line_samples: &[i32], sample_rate: i32) -> Option<(f64, Vec<BpmEvent>)> {
    if sample_rate <= 0 {
        return None;
    }
    let rate = sample_rate as f64;
    // 겹쳐 찍힌 줄은 하나로 본다. 1ms 안쪽에서 시작하면 0에서 시작한 것으로 본다.
    let mut sorted = line_samples.to_vec();
    sorted.sort_unstable();
    let mut lines: Vec<i32> = Vec::with_capacity(sorted.len());
    let min_gap = (sample_rate / 20) as i64;
    for s in sorted {
        if s >= 0
            && lines
                .last()
                .is_none_or(|&last| (s as i64 - last as i64) > min_gap)
        {
            lines.push(if s <= sample_rate / 1000 { 0 } else { s });
        }
    }
    if lines.len() < 4 {
        return None;
    }

    let mut main = Run {
        start_sample: 0,
        count: 0,
        interval: 0.0,
    };
    for run in split_runs(&lines, rate) {
        if run.count > main.count && run.interval.is_finite() && run.interval > 0.0 {
            main = run;
        }
    }
    if main.count == 0 || !main.interval.is_finite() || main.interval <= 0.0 {
        return None;
    }
    let mut beats_per_line = 1.0;
    let mut main_bpm = 60.0 * rate / main.interval;
    if !main_bpm.is_finite() || main_bpm <= 0.0 {
        return None;
    }
    while main_bpm < 65.0 {
        main_bpm *= 2.0;
        beats_per_line *= 2.0;
    }
    while main_bpm > 260.0 {
        main_bpm /= 2.0;
        beats_per_line /= 2.0;
    }
    main_bpm = snap(main_bpm);
    if !main_bpm.is_finite() || main_bpm <= 0.0 {
        return None;
    }

    let mut events = Vec::new();
    let mut measure = 0.0;
    let mut first = 0;
    if lines[0] > 0 {
        // 0마디는 음원 시작에 둔 채(모드는 오프셋을 읽지 않는다) 첫머리 BPM만 조절해 가로줄을 마디 선에 맞춘다
        let measure_samples = 240.0 * rate / main_bpm;
        if !measure_samples.is_finite() || measure_samples <= 0.0 {
            return None;
        }
        first = (0..lines.len()).find(|&i| {
            lines[i] as f64 >= measure_samples / 2.0 && (i as f64 * beats_per_line) % 4.0 == 0.0
        })?;
        let lead_samples = lines[first] as f64;
        if lead_samples <= 0.0 {
            return None;
        }
        measure = (lead_samples / measure_samples).round().max(1.0);
        let lead_spb = lead_samples / (measure * 4.0);
        let lead_bpm = 60.0 * rate / lead_spb;
        if !lead_spb.is_finite() || lead_spb <= 0.0 || !lead_bpm.is_finite() || lead_bpm <= 0.0 {
            return None;
        }
        events.push(BpmEvent {
            time_sec: 0.0,
            measure_beat: 0.0,
            bpm: lead_bpm,
            start_sample: 0,
            samples_per_beat: lead_spb,
        });
    }

    for run in split_runs(&lines[first..], rate) {
        if !run.interval.is_finite() || run.interval <= 0.0 {
            continue;
        }
        // 줄이 빠지거나(배수 간격) 1~2ms 흔들린 것은 템포 변화가 아니다. 노트는 원래 박자를 그대로 따른다
        let ratio = run.interval / main.interval;
        if !ratio.is_finite() || ratio <= 0.0 {
            continue;
        }
        let step = if ratio >= 1.0 {
            ratio.round()
        } else {
            let inv = (1.0 / ratio).round();
            if inv <= 0.0 {
                continue;
            }
            1.0 / inv
        };
        let drift = (run.interval - step * main.interval).abs() * run.count as f64;
        let (beats, bpm) = if drift <= rate / 500.0 {
            (beats_per_line * step, main_bpm)
        } else {
            (
                beats_per_line,
                snap(60.0 * rate * beats_per_line / run.interval),
            )
        };
        if !bpm.is_finite() || bpm <= 0.0 {
            continue;
        }
        if events.last().is_none_or(|e: &BpmEvent| e.bpm != bpm) {
            let spb = 60.0 * rate / bpm;
            if spb.is_finite() && spb > 0.0 {
                events.push(BpmEvent {
                    time_sec: run.start_sample as f64 / rate,
                    measure_beat: measure,
                    bpm,
                    start_sample: run.start_sample,
                    samples_per_beat: spb,
                });
            }
        }
        measure += beats * run.count as f64 / 4.0;
    }
    if events.is_empty() {
        return None;
    }
    Some((main_bpm, events))
}

/// 줄 간격이 1ms 안에서 같은 동안을 한 구간으로 묶는다.
fn split_runs(lines: &[i32], rate: f64) -> Vec<Run> {
    let tolerance = rate / 1000.0 + 1.0;
    let mut runs: Vec<Run> = Vec::new();
    for pair in lines.windows(2) {
        let interval = (pair[1] as i64 - pair[0] as i64) as f64;
        match runs.last_mut() {
            Some(last) if (last.interval - interval).abs() <= tolerance => {
                last.count += 1;
                last.interval = (pair[1] as i64 - last.start_sample as i64) as f64
                    / last.count as f64;
            }
            _ => runs.push(Run {
                start_sample: pair[0],
                count: 1,
                interval,
            }),
        }
    }
    runs
}

/// 줄 위치가 정수 샘플(일부 곡은 1ms)로 잘려 생긴 오차를 지운다. 게임 곡은 모두 정수 또는 .5 BPM이다.
fn snap(bpm: f64) -> f64 {
    if !bpm.is_finite() || bpm <= 0.0 {
        return bpm;
    }
    let snapped = (bpm * 2.0).round() / 2.0;
    if (snapped / bpm - 1.0).abs() < 5e-5 {
        snapped
    } else {
        bpm
    }
}

// .NET판 BeatLineTempoTests.cs와 같은 값을 쓴다.
#[cfg(test)]
mod tests {
    use super::*;

    const RATE: i32 = 44100;

    /// (줄 수, 한 줄의 샘플 수) 구간을 이어 붙이고 게임처럼 정수 샘플로 자른다.
    fn lines(start: f64, parts: &[(usize, f64)]) -> Vec<i32> {
        let mut at = start;
        let mut out = vec![at as i32];
        for &(count, step) in parts {
            for _ in 0..count {
                at += step;
                out.push((at + 1e-6) as i32);
            }
        }
        out
    }

    fn beat(bpm: f64) -> f64 {
        60.0 * RATE as f64 / bpm
    }

    fn sections(events: &[BpmEvent]) -> Vec<(f64, f64)> {
        events.iter().map(|e| (e.measure_beat, e.bpm)).collect()
    }

    #[test]
    fn whole_track_gives_the_exact_bpm() {
        // 한 박 12027.27샘플: 간격 하나만 보면 220.005 BPM이 된다
        let (main, events) = infer(&lines(0.0, &[(400, beat(220.0))]), RATE).unwrap();
        assert_eq!(main, 220.0);
        assert_eq!(sections(&events), [(0.0, 220.0)]);
    }

    #[test]
    fn late_first_line_lands_on_a_measure_without_moving_measure_zero() {
        // 첫 줄 19548샘플(한 마디 81415샘플의 1/4): 다음 마디의 줄까지를 첫 마디로 삼는다
        let (main, events) = infer(&lines(19548.0, &[(200, beat(130.0))]), RATE).unwrap();
        assert_eq!(main, 130.0);
        assert_eq!(events.len(), 2);
        assert_eq!((events[0].time_sec, events[0].measure_beat), (0.0, 0.0));
        assert!((events[0].bpm - 104.83).abs() < 0.01);
        assert_eq!((events[1].measure_beat, events[1].bpm), (1.0, 130.0));
        assert_eq!(events[1].start_sample, 100963);
    }

    #[test]
    fn tempo_changes_become_sections() {
        // 004: 반 박마다 줄이 있고 220 → 218 → 220 BPM
        let track = lines(
            0.0,
            &[(480, beat(440.0)), (8, beat(436.0)), (400, beat(440.0))],
        );
        let (main, events) = infer(&track, RATE).unwrap();
        assert_eq!(main, 220.0);
        assert_eq!(
            sections(&events)
                .iter()
                .map(|&(m, b)| (m, (b * 100.0).round() / 100.0))
                .collect::<Vec<_>>(),
            [(0.0, 220.0), (60.0, 218.0), (61.0, 220.0)]
        );
    }

    #[test]
    fn skipped_lines_are_not_a_tempo_change() {
        // 118: 가운데 48줄만 두 배 간격
        let quarter = beat(544.0);
        let track = lines(0.0, &[(1024, quarter), (48, quarter * 2.0), (286, quarter)]);
        let (main, events) = infer(&track, RATE).unwrap();
        assert_eq!(main, 136.0);
        assert_eq!(sections(&events), [(0.0, 136.0)]);
    }

    #[test]
    fn a_missing_or_shaky_line_keeps_the_tempo() {
        // 113: 한 줄이 빠져 간격이 두 배인 곳, 039: 한 줄이 1.4ms 늦은 곳
        let b = beat(87.0);
        let track = lines(
            0.0,
            &[(100, b), (1, b * 2.0), (60, b), (1, b + 62.0), (100, b)],
        );
        let (main, events) = infer(&track, RATE).unwrap();
        assert_eq!(main, 87.0);
        assert_eq!(sections(&events), [(0.0, 87.0)]);
    }

    #[test]
    fn too_few_lines_are_ignored() {
        assert!(infer(&[0, 22050, 22051, 44100], RATE).is_none());
    }

    #[test]
    fn invalid_sample_rate_returns_none_without_hanging() {
        let track = lines(0.0, &[(16, beat(120.0))]);
        assert!(infer(&track, 0).is_none());
        assert!(infer(&track, -44100).is_none());
    }
}
