//! Ошибки, которые уже случались в JS-версии (раздел 7 ТЗ). Здесь то, что проверяется без
//! звуковых устройств. Непрерывность блоков, двое часов и громкие барабаны: `zd-cli`, `simulate`.

use proptest::prelude::*;
use zd_core::analyzer::Analyzer;
use zd_core::chords::Tuning;
use zd_core::echo::{PLAYING_CLARITY, TapeRecorder, measure_path};
use zd_core::replay::{HeardBar, Truth, replay};
use zd_core::session::{Config, Phase};
use zd_core::time::{Bpm, Instant, SampleRate};

use crate::accuracy::{DELAY, Expected, check, config};
use crate::files::{channel, recording};
use crate::guitar;

/// Цифры `js` сняты с JS-версии на такой же синтетической записи.
fn synthetic(name: &str, hz: u32, bpm: f64, cycles: usize, from: f64, shift: i8, js: Expected) {
    let rate = SampleRate::new(hz).unwrap();
    let take = guitar::play(rate, bpm, cycles, i32::from(shift));
    let config = Config {
        bpm: Bpm(from),
        ..config()
    };
    let run = replay(&take.audio, rate, Tuning::new(shift).unwrap(), config);
    check(
        name,
        js,
        Truth::new(take.beats).compare(&run.hits, DELAY).unwrap(),
    );
}

const fn js(median_ms: f64, p95_ms: f64, lost_percent: f64, hits: usize) -> Expected {
    Expected {
        median_ms,
        p95_ms,
        lost_percent,
        hits,
    }
}

/// На 44,1 кГц анализ выдавал NaN и молча не работал.
#[test]
fn works_at_every_common_rate() {
    for (hz, js) in [
        (32_000, js(5.53, 12.85, 0.0, 441)),
        (44_100, js(4.92, 12.78, 0.0, 443)),
        (48_000, js(5.46, 13.5, 0.0, 443)),
        (96_000, js(4.56, 14.97, 0.0, 403)),
    ] {
        synthetic(&format!("{hz} Гц"), hz, 92.0, 6, 83.0, 0, js);
    }
}

/// При пределе 112 BPM барабаны отставали от быстрой игры. `from`: начальный темп.
#[test]
fn follows_slow_playing() {
    synthetic("53", 48_000, 53.0, 4, 53.0, 0, js(11.8, 25.32, 0.0, 277));
    synthetic(
        "53 с 83",
        48_000,
        53.0,
        4,
        83.0,
        0,
        js(11.79, 24.18, 3.17, 284),
    );
    synthetic("60", 48_000, 60.0, 4, 60.0, 0, js(6.03, 12.13, 0.0, 277));
    synthetic(
        "60 с 83",
        48_000,
        60.0,
        4,
        83.0,
        0,
        js(6.1, 12.07, 0.0, 262),
    );
}

#[test]
fn follows_fast_playing() {
    synthetic("115", 48_000, 115.0, 6, 115.0, 0, js(5.62, 12.59, 0.0, 445));
    synthetic(
        "115 с 83",
        48_000,
        115.0,
        6,
        83.0,
        0,
        js(5.61, 12.75, 0.0, 414),
    );
    synthetic("130", 48_000, 130.0, 6, 130.0, 0, js(5.4, 11.44, 0.0, 445));
    synthetic(
        "130 с 83",
        48_000,
        130.0,
        6,
        83.0,
        0,
        js(5.38, 11.95, 2.13, 423),
    );
    synthetic("148", 48_000, 148.0, 6, 148.0, 0, js(4.83, 14.22, 0.0, 430));
    synthetic(
        "148 с 83",
        48_000,
        148.0,
        6,
        83.0,
        0,
        js(5.01, 14.22, 2.62, 420),
    );
}

#[test]
fn understands_capo_and_lowered_tuning() {
    synthetic(
        "строй -2",
        48_000,
        83.0,
        4,
        83.0,
        -2,
        js(5.9, 11.69, 0.0, 277),
    );
    synthetic(
        "строй +3",
        48_000,
        83.0,
        4,
        83.0,
        3,
        js(6.08, 13.99, 0.0, 277),
    );
    synthetic(
        "строй +5",
        48_000,
        83.0,
        4,
        83.0,
        5,
        js(5.79, 12.84, 0.0, 277),
    );
}

/// После повторного запуска программа вела себя иначе. Общего состояния между запусками нет.
#[test]
fn three_runs_in_a_row_are_the_same() {
    let (mic, rate) = recording("steady-83-acoustic");
    let runs = [(); 3].map(|()| replay(&mic, rate, Tuning::default(), config()));
    assert!(!runs[0].hits.is_empty());
    assert!(
        runs.iter()
            .all(|r| r.hits == runs[0].hits && r.views == runs[0].views)
    );
}

/// Один NaN на входе навсегда портил фильтры.
#[test]
fn bad_numbers_are_the_same_as_silence() {
    let (mic, rate) = recording("steady-83-acoustic");
    let spoiled = |bad: f32| {
        let mut mic = mic.clone();
        mic.iter_mut()
            .skip(1000)
            .step_by(4801)
            .for_each(|x| *x = bad);
        replay(&mic, rate, Tuning::default(), config()).hits
    };
    let silence = spoiled(0.0);
    assert!(silence.len() > 150);
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX] {
        assert_eq!(spoiled(bad), silence, "{bad}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn frames_are_always_numbers(
        hz in 8_000_u32..200_000,
        noise in prop::collection::vec(any::<f32>(), 1..64),
    ) {
        let rate = SampleRate::new(hz).unwrap();
        let mut analyzer = Analyzer::new(rate, Tuning::default());
        let mic: Vec<f32> = noise.iter().copied().cycle().take(hz as usize / 4).collect();
        let mut frames = Vec::new();
        analyzer.push(&mic, &[], |f| frames.push(f));
        prop_assert!(frames.len() >= 24);
        for f in frames {
            prop_assert!((0.0..=1.0).contains(&f.onset) && f.rms.is_finite());
            prop_assert!(f.scores.iter().all(|s| s.abs() <= 1.001), "{:?}", f.scores);
        }
    }
}

/// Первые удары шли до того, как темп устоялся.
#[test]
fn drums_enter_on_a_bar_after_the_tempo_settles() {
    for name in [
        "steady-83-acoustic",
        "fast-118-distorted",
        "slow-62-acoustic",
        "sloppy-84",
    ] {
        let (mic, rate) = recording(name);
        let run = replay(&mic, rate, Tuning::default(), config());
        let locked = run.locked_at().unwrap();
        let first = run.hits[0];
        assert!(first.at.0 > locked.0, "{name}: удар до захвата темпа");
        assert!(
            (first.beat.0 % 4.0).abs() < 1e-9,
            "{name}: вступление с доли {}",
            first.beat.0
        );
        assert!(
            first.beat.0 >= 4.0,
            "{name}: вступление с доли {}",
            first.beat.0
        );
    }
}

/// Настоящая игра пользователя, раздел 8 ТЗ.
#[test]
fn real_guitar_bars_are_where_they_should_be() {
    let expected: serde_json::Value =
        serde_json::from_str(&crate::files::text("real-guitar-80bpm.expected.json")).unwrap();
    let tolerance = expected["bar_tolerance_s"].as_f64().unwrap();
    let (mic, rate) = recording("real-guitar-80bpm");
    let config = config();
    let score = config.score.clone();
    let run = replay(&mic, rate, Tuning::default(), config);

    let bars = run.bars(&score);
    for want in expected["bars_by_attacks"].as_array().unwrap() {
        let (at, chord) = (want[0].as_f64().unwrap(), want[1].as_str().unwrap());
        let near = |bar: &&HeardBar| (bar.at.0 - at).abs() <= tolerance;
        let found: Vec<_> = bars.iter().filter(near).map(|b| b.chord.name()).collect();
        assert_eq!(found, [chord], "такт на {at} с: {bars:?}");
    }
    let range = [0, 1].map(|i| expected["tempo_bpm"][i].as_f64().unwrap());
    let tempos = run
        .views
        .iter()
        .filter(|(_, v)| v.phase == Phase::Playing)
        .filter_map(|(_, v)| v.position.map(|(_, bpm)| bpm.0));
    let (low, high) = tempos.fold((f64::MAX, 0.0_f64), |(a, b), x| (a.min(x), b.max(x)));
    println!("темп {low:.1}–{high:.1}");
    assert!(low >= range[0] && high <= range[1], "темп {low}–{high}");
}

/// Главная ошибка JS-версии: барабаны в микрофоне опаздывали, и трекер ловил сам себя.
/// Каналы записи начинаются одновременно, поэтому задержка видна прямо в ней.
#[test]
fn finds_the_drums_in_the_microphone_of_the_real_recording() {
    let expected: serde_json::Value =
        serde_json::from_str(&crate::files::text("real-guitar-80bpm.expected.json")).unwrap();
    let [from, to] = [0, 1].map(|i| expected["drum_leak_delay_ms"][i].as_f64().unwrap());
    let (mic, rate) = recording("real-guitar-80bpm");
    let (drums, _) = channel("real-guitar-80bpm", 1);
    // Отрезки той же длины, что программа берёт во время игры
    let window = 4 * rate.hz() as usize;
    let mut found = 0;
    for start in (0..mic.len() - window).step_by(window) {
        let mut tape = TapeRecorder::new(rate);
        tape.push(&mic[start..start + window], &drums[start..start + window]);
        if let Some(path) = measure_path(&tape.finish(), PLAYING_CLARITY) {
            let ms = path.delay.0 * 1000.0;
            println!(
                "с {:.0}-й секунды: {ms:.1} мс, чёткость {:.0}",
                start as f64 / rate.hz(),
                path.clarity
            );
            assert!((from..=to).contains(&ms), "{ms}");
            found += 1;
        }
    }
    assert!(found >= 5, "нашлись только {found} раз");
}

/// Гитара уже играла, когда её начали слушать. Первый услышанный удар принимали за первую долю,
/// и барабаны вступали не в том месте: в среднем мимо было 7 % ударов, местами 36 %.
#[test]
fn joins_a_guitar_that_is_already_playing() {
    for (name, cut) in [
        ("steady-83-acoustic", 4.3),
        ("steady-83-acoustic", 12.5),
        ("slow-62-acoustic", 4.3),
        ("fast-118-distorted", 4.3),
        ("accel-80-to-100", 12.5),
        ("sloppy-84", 12.5),
        ("laptop-mic-96", 7.1),
    ] {
        let (mic, rate) = recording(name);
        let from = (cut * rate.hz()) as usize;
        let run = replay(&mic[from..], rate, Tuning::default(), config());
        let truth = Truth::from_json(&crate::files::text(&format!("{name}.beats.json"))).unwrap();
        let accuracy = truth.since(Instant(cut)).compare(&run.hits, DELAY).unwrap();
        let locked = run.locked_at().unwrap().0;
        println!(
            "{name} с {cut}: вступили на {locked:.1} с, мимо {:.1} %",
            accuracy.lost_percent
        );
        assert!(accuracy.lost_percent < 8.0, "{name} с {cut}: {accuracy:?}");
        assert!(locked < 8.0, "{name} с {cut}: {locked}");
    }
}
