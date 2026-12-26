//! Запись пользователя, на которой барабаны бросали играть и начинали со вступления: колонки
//! глушили микрофон, и программа принимала это за конец игры.

use serde::Deserialize;
use zd_core::chords::Tuning;
use zd_core::echo::{EchoPath, TapeRecorder, measure_path};
use zd_core::performer::{Choice, Latency};
use zd_core::replay::{Replay, Truth, perform};
use zd_core::session::Phase;
use zd_core::song::Song;
use zd_core::time::{BEATS, Bpm, CyclePos, Instant, SampleRate, Seconds};

use crate::files::{channel, recording, text};

const NAME: &str = "muted-mic-152ms";
/// Измерена саундчеком на компьютере пользователя.
const DELAY: Seconds = Seconds(0.152);

#[derive(Deserialize)]
struct Expected {
    bars: Vec<(f64, String)>,
}

/// Как это было у пользователя: со вступления, из колонок, задержка измерена саундчеком.
fn play() -> Replay {
    let (mic, rate) = recording(NAME);
    let (drums, _) = channel(NAME, 1);
    let choice = Choice {
        score: Song::built_in().unwrap().score(),
        tuning: Tuning::default(),
        start: 0,
        bpm: Bpm(83.0),
        repeat: false,
        nudge: Seconds(0.0),
        metronome: None,
        trial: false,
    };
    let latency = Latency::Measured(path(&mic, &drums, rate));
    perform(&mic, &drums, rate, choice, latency)
}

/// Саундчека в записи нет. Путь взят из первых двух секунд барабанов, пока их ещё слышно.
fn path(mic: &[f32], drums: &[f32], rate: SampleRate) -> EchoPath {
    let span = (10.4 * rate.hz()) as usize..(12.4 * rate.hz()) as usize;
    let mut tape = TapeRecorder::new(rate);
    tape.push(&mic[span.clone()], &drums[span]);
    measure_path(&tape.finish(), 7.5).unwrap()
}

#[test]
fn a_muted_microphone_does_not_stop_the_drums() {
    let run = play();
    let playing = |(t, _): &&(Instant, _)| (7.0..37.0).contains(&t.0);
    for (t, view) in run.views.iter().filter(playing) {
        assert_eq!(view.phase, Phase::Playing, "{:.2} с", t.0);
        // Первый Em второго круга на 11,9 с, третьего на 23,6 с
        let around = |bar: f64| (t.0 - bar).abs() < 0.3;
        if !around(11.9) && !around(23.6) && !around(35.0) {
            let cycle = [11.9, 23.6, 35.0].iter().filter(|&&s| t.0 > s).count();
            assert_eq!(view.cycle, cycle, "{:.2} с", t.0);
        }
    }
    // На втором и третьем кругах барабаны есть в каждом такте
    for bar in 4..12 {
        let from = f64::from(bar * 4);
        let hits = |h: &&zd_core::session::Hit| (from..from + 4.0).contains(&h.beat.0);
        assert!(run.hits.iter().filter(hits).count() >= 10, "такт {bar}");
    }
}

/// Доли гитары между размеченными началами тактов.
fn truth(bars: &[(f64, String)]) -> Truth {
    let chords = ["Em", "C", "G", "D/F#"];
    let bar_of = |chord: &str| chords.iter().position(|c| *c == chord).unwrap();
    let mut beats = Vec::new();
    for pair in bars.windows(2) {
        let [(from, a), (to, b)] = pair else {
            unreachable!()
        };
        let (a, b) = (bar_of(a), bar_of(b));
        let count = ((b + 4 - a) % 4) * 4;
        for i in 0..count {
            let at = from + (to - from) * i as f64 / count as f64;
            let place = CyclePos(((a * 4 + i) % BEATS) as f64);
            beats.push((Instant(at), Some(place)));
        }
    }
    beats.push((Instant(bars.last().unwrap().0), None));
    Truth::new(beats)
}

/// Гитара звучала раньше, чем её начали слушать, и первый услышанный удар не был первой долей.
#[test]
fn the_drums_play_where_the_guitar_is() {
    let expected: Expected = serde_json::from_str(&text(&format!("{NAME}.expected.json"))).unwrap();
    let run = play();
    let a = truth(&expected.bars).compare(&run.hits, DELAY).unwrap();
    println!(
        "{NAME}: медиана {:.1} мс, p95 {:.1} мс, мимо {:.1} % из {}",
        a.median.0 * 1000.0,
        a.p95.0 * 1000.0,
        a.lost_percent,
        a.compared
    );
    // Разметка сделана по атакам с шагом 10 мс, гитара живая: точнее 40 мс спрашивать нечестно.
    // Мимо остаётся начало сбивки на 10-й секунде: аккорды там меняются на восьмую раньше такта
    assert!(a.median.0 < 0.04 && a.lost_percent < 5.0, "{a:?}");
    assert!(a.compared > 100, "{a:?}");
}
