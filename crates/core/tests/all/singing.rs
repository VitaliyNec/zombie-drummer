//! Запись пользователя, на которой сбивался темп: человек поёт, голос в микрофоне громче гитары,
//! и программа принимала слоги за удары по струнам.

use zd_core::chords::Tuning;
use zd_core::echo::{EchoPath, TapeRecorder, measure_path};
use zd_core::performer::{Choice, Latency};
use zd_core::replay::{Truth, perform, replay};
use zd_core::session::Phase;
use zd_core::song::Song;
use zd_core::time::{Bpm, SampleRate, Seconds};

use crate::accuracy::{DELAY, config};
use crate::files::{channel, recording, text};

const NAME: &str = "singing-169ms";
/// Гитара с известным темпом: 83 удара в минуту.
const GUITAR: &str = "steady-83-acoustic";
/// Запись начинается, когда барабаны играют эту долю круга. Здесь её же играет `GUITAR`.
const JOIN: Seconds = Seconds(34.39);

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt()
}

/// Саундчека в записи нет, а барабанов в микрофоне почти не слышно. Путь придуман: прямой звук с
/// задержкой 169 мс, как у пользователя, и два отражения. `leak`: громкость барабанов.
fn path(drums: &[f32], rate: SampleRate, leak: f32) -> EchoPath {
    let samples = |s: f64| (s * rate.hz()) as usize;
    let span = samples(5.0)..samples(10.0);
    let back = |i: usize, delay: f64| drums[i - samples(delay)];
    let mic: Vec<f32> = span
        .clone()
        .map(|i| leak * (back(i, 0.169) + 0.5 * back(i, 0.174) - 0.35 * back(i, 0.188)))
        .collect();
    let mut tape = TapeRecorder::new(rate);
    tape.push(&mic, &drums[span]);
    measure_path(&tape.finish(), 9.0).unwrap()
}

/// Запись начата посреди песни. Чтобы программа уже держала темп, перед ней звучит чистая гитара.
#[test]
fn singing_does_not_move_the_tempo() {
    let (guitar, rate) = recording(GUITAR);
    let (voice, _) = recording(NAME);
    let (own, _) = channel(NAME, 1);
    let join = (JOIN.0 * rate.hz()) as usize;
    let gain = 0.1 / rms(&guitar);
    let before = guitar[..join].iter().map(|x| x * gain);
    let mic: Vec<f32> = before.chain(voice).collect();
    let drums = [&vec![0.0; join], &own[..]].concat();
    for leak in [0.03, 0.1, 0.3, 1.0] {
        let choice = Choice {
            score: Song::built_in().unwrap().score(),
            tuning: Tuning::default(),
            start: 13,
            bpm: Bpm(83.0),
            repeat: false,
            nudge: Seconds(0.0),
            metronome: None,
            trial: false,
        };
        let latency = Latency::Measured(path(&own, rate, leak));
        let run = perform(&mic, &drums, rate, choice, latency);
        let singing = run.views.iter().filter(|(t, _)| t.0 > JOIN.0);
        let mut tempos = Vec::new();
        for (t, view) in singing.clone() {
            assert_eq!(view.phase, Phase::Playing, "утечка {leak}, {:.2} с", t.0);
            tempos.push(view.position.unwrap().1.0);
        }
        let low = tempos.iter().copied().fold(f64::MAX, f64::min);
        let high = tempos.iter().copied().fold(0.0, f64::max);
        let heard = singing.clone().filter(|(_, v)| v.voice).count();
        println!("{NAME}, утечка {leak}: темп {low:.1}..{high:.1}");
        // Было 78..89, барабаны то спешили, то отставали
        assert!(low > 81.0 && high < 87.0, "темп {low:.1}..{high:.1}");
        assert!(heard * 10 > singing.count() * 8, "голос не узнан");
    }
}

/// То же пение поверх размеченной гитары: пока её слышно, барабаны остаются с ней.
#[test]
fn the_guitar_is_followed_under_a_voice() {
    let (guitar, rate) = recording(GUITAR);
    let (voice, _) = recording(NAME);
    let voice = &voice[2 * rate.hz() as usize..];
    let from = 12 * rate.hz() as usize;
    let truth = Truth::from_json(&text(&format!("{GUITAR}.beats.json"))).unwrap();
    // Голос вдвое и вчетверо громче гитары
    for louder in [2.0, 4.0] {
        let gain = louder * rms(&guitar) / rms(voice);
        let mut mic = guitar.clone();
        for (x, v) in mic[from..].iter_mut().zip(voice.iter().cycle()) {
            *x += v * gain;
        }
        mic.iter_mut().for_each(|x| *x *= 0.3);
        let run = replay(&mic, rate, Tuning::default(), config());
        let a = truth.compare(&run.hits, DELAY).unwrap();
        println!("голос громче в {louder}: {a:?}");
        assert!(a.median.0 < 0.015 && a.lost_percent < 1.0, "{a:?}");
        assert!(a.compared > 180, "{a:?}");
    }
}

/// Одну гитару программа за голос не принимает: иначе она плохо следила бы за темпом.
#[test]
fn a_guitar_alone_is_not_a_voice() {
    for name in [
        "real-guitar-80bpm",
        "laptop-mic-96",
        "fast-118-distorted",
        "slow-62-acoustic",
        "accel-80-to-100",
    ] {
        let (mic, rate) = recording(name);
        let run = replay(&mic, rate, Tuning::default(), config());
        let playing = |v: &zd_core::session::View| v.phase == Phase::Playing;
        let all = run.views.iter().filter(|(_, v)| playing(v)).count();
        let voice = run.views.iter().filter(|(_, v)| playing(v) && v.voice);
        let part = 100.0 * voice.count() as f64 / all as f64;
        println!("{name}: за голос принято {part:.1} % времени");
        assert!(part < 5.0, "{name}: {part:.1} %");
    }
}
