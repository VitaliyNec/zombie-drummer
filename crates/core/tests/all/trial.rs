//! Проверка слуха и метроном на записях.

use serde_json::Value;
use zd_core::chords::{Chord, Tuning};
use zd_core::performer::{Block, Choice, Latency, Performer};
use zd_core::replay::{Truth, replay};
use zd_core::session::Config;
use zd_core::song::{STEPS, Song};
use zd_core::time::{Bpm, Instant, SampleRate, Samples, Seconds};
use zd_core::trial::{Bar, Change, Report};

use crate::accuracy::config;
use crate::files::{recording, text};
use crate::guitar;

/// Играет запись в режиме проверки и показывает отчёт после каждых 10 мс.
fn listen(mic: &[f32], rate: SampleRate, start: usize, mut each: impl FnMut(Instant, &Report)) {
    let choice = Choice {
        score: Song::built_in().unwrap().score(),
        tuning: Tuning::default(),
        start,
        bpm: Bpm(83.0),
        repeat: false,
        nudge: Seconds(0.0),
        metronome: None,
        trial: true,
    };
    let latency = Latency::Remembered(Seconds(0.1));
    let mut performer = Performer::new(rate, choice, latency);
    let length = (rate.hz() / 100.0) as usize;
    let silence = vec![0.0; length];
    let mut heard = Samples(0);
    for mic in mic.chunks_exact(length) {
        heard.0 += length as u64;
        let now = Instant(rate.duration(heard).0);
        let block = Block {
            mic,
            reference: &silence,
            end: now,
        };
        let hits;
        (performer, hits) = performer.hear(block, now);
        assert!(hits.is_empty(), "в проверке барабаны молчат");
        each(now, performer.report().unwrap());
    }
}

/// Все такты, расслышанные до `end` секунд, без последнего недоигранного.
fn bars(name: &str, start: usize, end: f64) -> Vec<Bar> {
    let (mic, rate) = recording(name);
    let (mut done, mut current) = (Vec::new(), None::<Bar>);
    listen(&mic, rate, start, |now, report| {
        if now.0 > end {
            return;
        }
        let last = report.bars.last().cloned();
        let key = |bar: &Option<Bar>| bar.as_ref().map(|b| (b.cycle, b.number));
        if key(&last) != key(&current) {
            done.extend(current.take());
        }
        current = last;
    });
    done
}

/// Все переходы записи и насколько каждый, по мнению программы, опоздал к первой доле.
fn changes(name: &str, start: usize) -> Vec<(Change, Option<Seconds>)> {
    let (mic, rate) = recording(name);
    let mut all: Vec<(Change, Option<Seconds>)> = Vec::new();
    listen(&mic, rate, start, |_, report| {
        if report.changed > all.len() {
            all.push((*report.changes.last().unwrap(), None));
        }
        // Такт, к которому относится переход, может начаться позже
        for (change, late) in all.iter_mut().rev().take(2) {
            *late = report.late(change).or(*late);
        }
    });
    all
}

/// Сверяет переходы с разметкой: ни одного пропущенного, ни одного лишнего. Возвращает ошибки времени.
fn check_changes(
    name: &str,
    truth: &[(f64, Chord)],
    heard: &[(Change, Option<Seconds>)],
) -> Vec<f64> {
    let named = |chords: Vec<Chord>| chords.into_iter().map(Chord::name).collect::<Vec<_>>();
    assert_eq!(
        named(heard.iter().map(|(change, _)| change.to).collect()),
        named(truth.iter().map(|&(_, chord)| chord).collect()),
        "{name}"
    );
    let errors = heard.iter().zip(truth).map(|((c, _), (at, _))| c.at.0 - at);
    let mut errors: Vec<f64> = errors.map(f64::abs).collect();
    errors.sort_by(f64::total_cmp);
    println!(
        "{name}: переходов {}, ошибка по медиане {:.0} мс, наибольшая {:.0} мс",
        errors.len(),
        errors[errors.len() / 2] * 1000.0,
        errors[errors.len() - 1] * 1000.0
    );
    errors
}

/// Программа замечает каждую смену аккорда и ничего не выдумывает.
#[test]
fn every_change_of_chord_is_noticed_in_time() {
    for name in [
        "steady-83-acoustic",
        "slow-62-acoustic",
        "fast-118-distorted",
        "sloppy-84",
        "drift-83-4pct",
        "accel-80-to-100",
        "steady-97-44100hz",
        "laptop-mic-96",
        "extra-two-beats",
    ] {
        let json: Value = serde_json::from_str(&text(&format!("{name}.beats.json"))).unwrap();
        let beats = json["beats"].as_array().unwrap().iter();
        let truth: Vec<(f64, Chord)> = beats
            .filter_map(|beat| Some((beat[0].as_f64()?, beat[1].as_u64()? as usize)))
            .filter(|(_, place)| place % 4 == 0)
            .map(|(at, place)| (at, Chord::MAIN[place / 4]))
            .skip(1)
            .collect();
        let errors = check_changes(name, &truth, &changes(name, 1));
        assert!(errors[errors.len() / 2] < 0.02, "{name}: {errors:?}");
        assert!(errors[errors.len() * 8 / 10] < 0.1, "{name}: {errors:?}");
    }
}

/// Бой виден таким, каким сыгран. Самые тихие шестнадцатые могут не расслышаться, но лишних нет.
#[test]
fn the_strumming_pattern_is_recognised() {
    let rate = SampleRate::new(48_000).unwrap();
    for bpm in [66.0, 83.0, 104.0] {
        let take = guitar::play(rate, bpm, 6, 0);
        let mut pattern = None;
        listen(&take.audio, rate, 1, |_, report| {
            pattern = report.pattern().or(pattern);
        });
        let pattern = pattern.unwrap();
        let mut played = [0.0; STEPS];
        for (at, level) in guitar::STRUM {
            played[(at * 4.0) as usize] = level;
        }
        println!("{bpm}: сыграно {played:?}, слышно {pattern:?}");
        for (step, (heard, level)) in pattern.into_iter().zip(played).enumerate() {
            assert!(heard || level <= 0.5, "{bpm}: не слышен {step}");
            assert!(!heard || level > 0.0, "{bpm}: лишний {step}");
        }
    }
}

/// То же на игре пользователя. Там перед каждой сменой есть удар по открытым струнам: он похож на G,
/// но переходом не считается.
#[test]
fn open_strings_are_not_taken_for_a_change() {
    for (name, key, muted) in [
        ("real-guitar-80bpm", "bars_by_attacks", 99.0..99.0),
        // Здесь барабаны глушили микрофон, в проверке такого не бывает
        ("muted-mic-152ms", "bars", 17.7..21.4),
    ] {
        let json: Value = serde_json::from_str(&text(&format!("{name}.expected.json"))).unwrap();
        let truth: Vec<(f64, Chord)> = json[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|bar| {
                let chord = Chord::from_name(bar[1].as_str().unwrap()).unwrap();
                (bar[0].as_f64().unwrap(), chord)
            })
            .collect();
        let mut heard = changes(name, 0);
        heard.retain(|(change, _)| !muted.contains(&change.at.0));
        let errors = check_changes(name, &truth, &heard);
        // Один раз Em взят на пол-доли позже такта: программа это и показывает. Ещё один переход
        // случился, пока она ловила место в песне, и проходной удар отличить было не по чему
        assert!(errors[errors.len() - 3] < 0.05, "{name}: {errors:?}");
        let late = heard
            .iter()
            .filter(|(_, late)| late.is_some_and(|l| l.0 > 0.2));
        assert_eq!(late.count(), 1, "{name}: {heard:?}");
    }
}

/// Настоящая гитара и синтетическая: каждый полностью услышанный такт назван верно.
#[test]
fn every_bar_is_named_right() {
    for (name, start, end) in [
        ("real-guitar-80bpm", 0, 29.0),
        ("muted-mic-152ms", 0, 32.0),
        ("steady-83-acoustic", 1, 60.0),
        ("slow-62-acoustic", 1, 60.0),
        ("fast-118-distorted", 1, 60.0),
        ("sloppy-84", 1, 60.0),
        ("drift-83-4pct", 1, 60.0),
    ] {
        let bars = bars(name, start, end);
        let judged: Vec<_> = bars.iter().filter(|b| b.is_right().is_some()).collect();
        let wrong: Vec<_> = judged
            .iter()
            .filter(|b| b.is_right() == Some(false))
            .map(|b| (b.expected.name(), b.heard().unwrap().name()))
            .collect();
        println!("{name}: тактов {}, ошибок {wrong:?}", judged.len());
        assert!(judged.len() >= 6 && wrong.is_empty(), "{name}: {wrong:?}");
    }
}

/// Метроном только подсказывает: гитара главнее, даже если он чуть быстрее или медленнее.
#[test]
fn the_metronome_does_not_pull_the_drums_off_the_guitar() {
    for (name, bpm) in [
        ("steady-83-acoustic", 83.0),
        ("slow-62-acoustic", 62.0),
        ("fast-118-distorted", 118.0),
        ("steady-97-44100hz", 97.0),
    ] {
        let (mic, rate) = recording(name);
        let truth = Truth::from_json(&text(&format!("{name}.beats.json"))).unwrap();
        for off in [0.95, 1.0, 1.05] {
            let metronome = Bpm(bpm * off);
            let config = Config {
                bpm: metronome,
                metronome: Some(metronome),
                ..config()
            };
            let delay = config.delay;
            let run = replay(&mic, rate, Tuning::default(), config);
            let a = truth.compare(&run.hits, delay).unwrap();
            println!("{name}, метроном {:.0}: {a:?}", metronome.0);
            assert!(
                a.median.0 <= 0.012 && a.lost_percent <= 1.0,
                "{name}: {a:?}"
            );
            // Звучит только отсчёт. Сетка идёт ровно, за гитарой не ходит
            assert_eq!(run.clicks.len(), 4, "{name}");
            let beats: Vec<_> = run
                .views
                .iter()
                .filter_map(|(at, view)| Some((at.0, view.metronome?.beat.0)))
                .collect();
            let uneven = beats.windows(2).filter(|w| {
                let expected = metronome.beats_in(Seconds(w[1].0 - w[0].0));
                (w[1].1 - w[0].1 - expected).abs() > 1e-6
            });
            assert!(
                beats.len() > 1000 && uneven.count() <= 1,
                "{name}: сетка неровная"
            );
        }
    }
}
