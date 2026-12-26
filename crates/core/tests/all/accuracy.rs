//! Точность ударов на размеченных записях. Порог из раздела 8 ТЗ: медиана и p95 не хуже
//! JS-версии больше чем на 3 мс, «мимо» не больше чем на 1 процентный пункт.

use std::collections::BTreeMap;

use serde::Deserialize;
use zd_core::chords::Tuning;
use zd_core::replay::{Accuracy, Replay, Truth, replay};
use zd_core::session::Config;
use zd_core::song::Song;
use zd_core::time::{Bpm, Seconds};

use crate::files::{recording, text};

pub const DELAY: Seconds = Seconds(0.05);

/// Условия эталонного замера: со второго круга формы, темп 83, задержка 50 мс.
pub fn config() -> Config {
    Config {
        score: Song::built_in().unwrap().score(),
        start: 1,
        bpm: Bpm(83.0),
        delay: DELAY,
        bleed: false,
        repeat: false,
        metronome: None,
        silent: false,
    }
}

#[derive(Deserialize, Clone, Copy, Debug)]
pub struct Expected {
    pub median_ms: f64,
    pub p95_ms: f64,
    pub lost_percent: f64,
    pub hits: usize,
}

pub fn check(name: &str, js: Expected, rust: Accuracy) {
    let (median, p95) = (rust.median.0 * 1000.0, rust.p95.0 * 1000.0);
    println!(
        "{name:<22} медиана {median:5.1} ({:5.1})  p95 {p95:5.1} ({:5.1})  мимо {:3.1} % ({:3.1})  ударов {} ({})",
        js.median_ms, js.p95_ms, rust.lost_percent, js.lost_percent, rust.compared, js.hits
    );
    assert!(median <= js.median_ms + 3.0, "{name}: медиана {median}");
    assert!(p95 <= js.p95_ms + 3.0, "{name}: p95 {p95}");
    assert!(
        rust.lost_percent <= js.lost_percent + 1.0,
        "{name}: мимо {}",
        rust.lost_percent
    );
    // Мало ударов: тоже провал, даже если все они точны
    assert!(
        rust.compared * 100 >= js.hits * 95,
        "{name}: ударов {}",
        rust.compared
    );
}

fn run(name: &str) -> Replay {
    let (mic, rate) = recording(name);
    replay(&mic, rate, Tuning::default(), config())
}

fn against_js(name: &str) {
    let truth = Truth::from_json(&text(&format!("{name}.beats.json"))).unwrap();
    let all: BTreeMap<String, Expected> = serde_json::from_str(&text("expected.json")).unwrap();
    let accuracy = truth.compare(&run(name).hits, DELAY).unwrap();
    check(name, all[name], accuracy);
}

macro_rules! recordings {
    ($($test:ident => $name:literal),* $(,)?) => {
        $(#[test] fn $test() { against_js($name); })*

        #[test]
        fn every_expected_recording_is_checked() {
            let all: BTreeMap<String, Expected> = serde_json::from_str(&text("expected.json")).unwrap();
            let mut checked = [$($name),*];
            checked.sort_unstable();
            assert!(all.keys().eq(checked.iter()));
        }
    };
}

recordings! {
    steady_83_acoustic => "steady-83-acoustic",
    fast_118_distorted => "fast-118-distorted",
    slow_62_acoustic => "slow-62-acoustic",
    drift_83 => "drift-83-4pct",
    accel_80_to_100 => "accel-80-to-100",
    sloppy_84 => "sloppy-84",
    extra_two_beats => "extra-two-beats",
    laptop_mic_96 => "laptop-mic-96",
    steady_97_at_44100_hz => "steady-97-44100hz",
}
