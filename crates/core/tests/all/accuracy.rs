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

/// Меняем темп после двух кругов. Проверяем и показания часов, и реальные удары.
#[test]
fn follows_tempo_changes() {
    let rate = zd_core::time::SampleRate::new(48_000).unwrap();
    for metronome in [false, true] {
        for (from, to) in [(80.0, 96.0), (96.0, 80.0), (84.0, 92.0), (92.0, 84.0)] {
            let take = crate::guitar::play_with_tempo(
                rate,
                |beat| if beat < 32 { from } else { to },
                3,
                0,
            );
            let start = take.beats[32].0;
            let mut cfg = config();
            cfg.bpm = Bpm(from);
            cfg.metronome = metronome.then_some(Bpm(from));
            let run = replay(&take.audio, rate, Tuning::default(), cfg);
            // Новый темп должен удержаться хотя бы секунду в пределах 2 BPM.
            let mut since = None;
            let settled = run
                .views
                .iter()
                .filter(|(t, _)| *t >= start)
                .find_map(|(at, view)| {
                    if !view.position.is_some_and(|(_, b)| (b.0 - to).abs() < 2.0) {
                        since = None;
                        return None;
                    }
                    let first = *since.get_or_insert(*at);
                    ((*at - first).0 >= 1.0).then_some((first - start).0)
                })
                .expect("новый темп не удержался");
            let limit = if (from - to).abs() > 10.0 { 3.1 } else { 2.5 };
            println!("{from} → {to}, метроном {metronome}: {settled:.2} с");
            assert!(settled < limit);
            let after = run.hits.partition_point(|h| h.at < start + Seconds(limit));
            let accuracy = Truth::new(take.beats)
                .compare(&run.hits[after..], DELAY)
                .unwrap();
            assert!(
                accuracy.compared > 20 && accuracy.lost_percent < 1.0 && accuracy.median.0 < 0.015,
                "{accuracy:?}"
            );
        }
    }
}
