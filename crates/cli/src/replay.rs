//! `zd replay`: прогон записи и отчёт о точности.

use std::path::Path;
use std::time;

use zd_core::chords::Tuning;
use zd_core::replay::{Replay, Truth, replay};
use zd_core::session::{Config, Phase};
use zd_core::song::{Score, Song};
use zd_core::time::{Bpm, Instant, Samples, Seconds};

use crate::recording;

/// Условия эталонного замера: по ним получена таблица в разделе 8 ТЗ.
const START: usize = 1;
const TEMPO: Bpm = Bpm(83.0);
const DELAY: Seconds = Seconds(0.05);

pub fn run(path: &Path, truth: Option<&Path>) -> Result<(), String> {
    let recording = recording::read(path)?;
    let truth = truth.map(read_truth).transpose()?;
    let score = Song::built_in().map_err(|e| e.to_string())?.score();
    let config = Config {
        score: score.clone(),
        start: START,
        bpm: TEMPO,
        delay: DELAY,
        bleed: false,
        repeat: false,
        metronome: None,
        silent: false,
    };
    let length = recording.rate.duration(Samples(recording.mic.len() as u64));
    println!(
        "{}: {:.1} с, {} Гц, каналов {}",
        path.display(),
        length.0,
        recording.rate.hz(),
        recording.channels
    );

    let clock = time::Instant::now();
    let replay = replay(&recording.mic, recording.rate, Tuning::default(), config);
    let took = clock.elapsed().as_secs_f64();
    println!(
        "Прогон занял {took:.3} с, в {:.0} раз быстрее звука",
        length.0 / took
    );

    match (replay.locked_at(), &truth) {
        (None, _) => println!("Темп не пойман"),
        (Some(t), Some(truth)) => {
            let first = truth.starts_at().unwrap_or(Instant(0.0));
            println!("Темп пойман через {:.1} с после первой доли", (t - first).0);
        }
        (Some(t), None) => println!("Темп пойман на {:.1} с", t.0),
    }
    println!("Ударов: {}", replay.hits.len());
    match truth {
        None => print_bars(&replay, &score),
        Some(truth) => match truth.compare(&replay.hits, DELAY) {
            None => println!("Сравнивать нечего: ни один удар не попал на размеченные доли"),
            Some(a) => println!(
                "Медиана {:.1} мс, p95 {:.1} мс, мимо {:.1} % из {}",
                a.median.0 * 1000.0,
                a.p95.0 * 1000.0,
                a.lost_percent,
                a.compared
            ),
        },
    }
    Ok(())
}

fn read_truth(path: &Path) -> Result<Truth, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Truth::from_json(&text).map_err(|e| format!("{}: разметка не читается: {e}", path.display()))
}

/// Без разметки показываем, где программа слышит начало каждого такта.
fn print_bars(replay: &Replay, score: &Score) {
    println!("Такты:");
    for bar in replay.bars(score) {
        println!(
            "  {:6.2} с  {:<4}  темп {:5.1}  уверенность {:.2}{}",
            bar.at.0,
            bar.chord.name(),
            bar.bpm.0,
            bar.confidence,
            if bar.phase == Phase::Locking {
                "  ловлю темп"
            } else {
                ""
            }
        );
    }
}
