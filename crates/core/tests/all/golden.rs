//! Покадровая сверка с JS-версией: сначала анализ, потом трекер.
//!
//! Допуски из раздела 8 ТЗ: 0,02 для атаки и сходства с аккордами, 0,05 доли для позиции.

use zd_core::analyzer::Analyzer;
use zd_core::chords::{Chord, Tuning};
use zd_core::gate::Gate;
use zd_core::time::{Bpm, CyclePos, wrap_beats};
use zd_core::tracker::{Tracker, WIDE};

use crate::files::{recording, text};

struct Row {
    end: u64,
    onset: f64,
    rms: f64,
    scores: [f64; 4],
    estimate: Option<[f64; 3]>,
}

fn golden(name: &str) -> Vec<Row> {
    text(&format!("golden/{name}.csv"))
        .lines()
        .skip(1)
        .map(|line| {
            let v: Vec<Option<f64>> = line.split(',').map(|x| x.parse().ok()).collect();
            Row {
                end: v[1].unwrap() as u64,
                onset: v[2].unwrap(),
                rms: v[3].unwrap(),
                scores: [4, 5, 6, 7].map(|i| v[i].unwrap()),
                estimate: v[8].map(|beat| [beat, v[9].unwrap(), v[10].unwrap()]),
            }
        })
        .collect()
}

#[derive(Debug, Default)]
struct Worst {
    onset: f64,
    rms: f64,
    scores: f64,
    beat: f64,
    bpm: f64,
    confidence: f64,
    estimates: usize,
}

fn compare(name: &str) {
    let (mic, rate) = recording(name);
    let rows = golden(name);
    let mut analyzer = Analyzer::new(rate, Tuning::default());
    let mut tracker = Tracker::new(analyzer.fps());
    let mut gate = Gate::default();
    let mut frames = Vec::new();
    analyzer.push(&mic, &[], |f| frames.push(f));
    assert_eq!(frames.len(), rows.len(), "{name}: число кадров");

    let (mut started, mut steps, mut worst) = (false, 0, Worst::default());
    for (i, (f, row)) in frames.iter().zip(&rows).enumerate() {
        assert_eq!(f.end.0, row.end, "{name}: конец кадра {i}");
        worst.onset = worst.onset.max((f.onset - row.onset).abs());
        worst.rms = worst.rms.max((f.rms - row.rms).abs());
        for (a, b) in f.scores.iter().zip(row.scores) {
            worst.scores = worst.scores.max((f64::from(*a) - b).abs());
        }
        let heard = gate.update(f);
        let mut estimate = None;
        if started {
            tracker.step(f.onset, &f.scores, &Chord::MAIN, heard.sounding);
            steps += 1;
            if steps % 4 == 0 {
                estimate = Some(tracker.estimate());
            }
        } else if heard.start {
            tracker.reset(CyclePos(0.0), Bpm(83.0), WIDE);
            started = true;
        }
        assert_eq!(
            estimate.is_some(),
            row.estimate.is_some(),
            "{name}: кадр {i}, оценка трекера в другом месте"
        );
        if let (Some(e), Some([beat, bpm, confidence])) = (estimate, row.estimate) {
            worst.beat = worst.beat.max(wrap_beats(e.at.0 - beat).abs());
            worst.bpm = worst.bpm.max((e.bpm.0 - bpm).abs());
            worst.confidence = worst.confidence.max((e.confidence - confidence).abs());
            worst.estimates += 1;
        }
    }
    println!(
        "{name}: кадров {}, наибольшее расхождение {worst:?}",
        frames.len()
    );
    assert!(
        worst.onset <= 0.02 && worst.scores <= 0.02,
        "{name}: {worst:?}"
    );
    assert!(
        worst.estimates > 0 && worst.beat <= 0.05,
        "{name}: {worst:?}"
    );
}

#[test]
fn steady_83_acoustic() {
    compare("steady-83-acoustic");
}

#[test]
fn steady_97_at_44100_hz() {
    compare("steady-97-44100hz");
}

#[test]
fn real_guitar() {
    compare("real-guitar-80bpm");
}
