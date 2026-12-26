//! Что слышно на выходе: точный старт, потолок громкости, глушение хэта.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use zd_core::song::{Instrument, Song};
use zd_core::time::SampleRate;
use zd_sampler::{KitName, Kits, Sampler, volume_gain};

const ALL: [Instrument; 10] = [
    Instrument::Crash,
    Instrument::CrashTwo,
    Instrument::HatClosed,
    Instrument::HatOpen,
    Instrument::Ride,
    Instrument::TomHigh,
    Instrument::TomLow,
    Instrument::FloorTom,
    Instrument::Snare,
    Instrument::Kick,
];

fn rate(hz: u32) -> SampleRate {
    SampleRate::new(hz).unwrap()
}

/// Рисует `len` отсчётов кусками по `block`.
fn render(sampler: &mut Sampler, first: u64, len: usize, block: usize) -> Vec<[f32; 2]> {
    let mut out = vec![[0.0; 2]; len];
    let mut at = first;
    for part in out.chunks_mut(block) {
        sampler.render(at, part);
        at += part.len() as u64;
    }
    out
}

fn energy(sound: &[[f32; 2]]) -> f64 {
    sound.iter().flatten().map(|&x| f64::from(x).powi(2)).sum()
}

#[test]
fn sound_does_not_depend_on_block_size() {
    let kits = Kits::load(rate(48_000)).unwrap();
    let play = |block| {
        let mut sampler = Sampler::new(kits.clone(), KitName::Pearl, 1.0, 3);
        for (i, instrument) in ALL.into_iter().enumerate() {
            sampler.hit(instrument, 0.8, 1000 + 1777 * i as u64);
        }
        render(&mut sampler, 0, 30_000, block)
    };
    assert_eq!(play(480), play(133));
}

#[test]
fn whole_song_stays_below_the_ceiling() {
    let rate = rate(48_000);
    let kits = Kits::load(rate).unwrap();
    let score = Song::built_in().unwrap().score();
    let beat = 60.0 / 83.0 * rate.hz();
    std::thread::scope(|scope| {
        for name in KitName::ALL {
            let (kits, score) = (kits.clone(), &score);
            scope.spawn(move || {
                let mut sampler = Sampler::new(kits, name, volume_gain(100.0), 5);
                let len = (16.0 * beat) as u64 / 480 * 480;
                let mut peak = 0.0_f32;
                let mut hits = 0;
                for (c, cycle) in score.cycles().iter().enumerate() {
                    let first = c as u64 * len;
                    // Удары приходят по одному за 0,16 с, как в программе
                    let mut out = [[0.0; 2]; 480];
                    for block in 0..len / 480 {
                        let now = block * 480..(block + 1) * 480;
                        for event in &cycle.events {
                            let at = (event.at.0 * beat) as u64;
                            if now.contains(&at) {
                                sampler.hit(event.instrument, event.velocity, first + at + 7680);
                                hits += 1;
                            }
                        }
                        sampler.render(first + now.start, &mut out);
                        peak = out.iter().flatten().fold(peak, |a, x| a.max(x.abs()));
                    }
                }
                assert_eq!(hits, 1901);
                let db = 20.0 * peak.log10();
                println!("{name:?}: пик {db:.2} дБFS");
                assert!((-3.0..=-1.0).contains(&db), "{name:?}: пик {db} дБFS");
            });
        }
    });
}

#[test]
fn a_new_hat_chokes_the_open_one() {
    let kits = Kits::load(rate(48_000)).unwrap();
    let tail = |second: Option<Instrument>| {
        let mut sampler = Sampler::new(kits.clone(), KitName::Zeppelin, 1.0, 3);
        sampler.hit(Instrument::HatOpen, 0.9, 1000);
        if let Some(second) = second {
            // Почти неслышный второй удар: слышно только глушение
            sampler.hit(second, 0.01, 5000);
        }
        let out = render(&mut sampler, 0, 24_000, 480);
        energy(&out[12_000..])
    };
    let free = tail(None);
    assert!(tail(Some(Instrument::HatClosed)) < free * 0.02);
    assert!(tail(Some(Instrument::HatOpen)) < free * 0.2);
    assert!(tail(Some(Instrument::Snare)) > free * 0.5);
}

/// Щелчок начинается точно в срок, первая доля громче, а громкость общая с барабанами.
#[test]
fn metronome_clicks_start_on_time() {
    let kits = Kits::load(rate(48_000)).unwrap();
    let play = |volume, accent| {
        let mut sampler = Sampler::new(kits.clone(), KitName::Zeppelin, volume, 1);
        sampler.click(5_000, accent);
        render(&mut sampler, 0, 12_000, 480)
    };
    let peak = |sound: &[[f32; 2]]| sound.iter().fold(0.0_f32, |a, x| a.max(x[0].abs()));
    let usual = play(volume_gain(80.0), false);
    let start = usual.iter().position(|x| x[0].abs() > 1e-6).unwrap();
    assert!((5_000..5_004).contains(&start), "{start}");
    assert!(usual[8_000..].iter().all(|x| x[0].abs() < 1e-3), "короткий");
    assert!(peak(&play(volume_gain(80.0), true)) > 1.2 * peak(&usual));
    assert!(peak(&play(volume_gain(0.0), true)) < 1e-3);
    // Рядом с барабанами его слышно
    let mut sampler = Sampler::new(kits.clone(), KitName::Zeppelin, volume_gain(80.0), 1);
    sampler.hit(Instrument::HatClosed, 0.8, 5_000);
    let hat = peak(&render(&mut sampler, 0, 12_000, 480));
    println!("щелчок {:.3}, хэт {hat:.3}", peak(&usual));
    assert!(peak(&usual) > hat, "щелчок тише хэта");
}

#[test]
fn mono_sweep_and_silence() {
    let kits = Kits::load(rate(48_000)).unwrap();
    let mut sampler = Sampler::new(kits, KitName::Zeppelin, 1.0, 3);
    sampler.set_mono(true);
    sampler.hit(Instrument::Crash, 1.0, 1000);
    let crash = render(&mut sampler, 0, 9600, 480);
    assert!(energy(&crash) > 1.0 && crash.iter().all(|x| x[0] == x[1]));
    sampler.silence();
    render(&mut sampler, 9600, 48_000, 480);
    sampler.play_sweep(58_000);
    let sweep = render(&mut sampler, 57_600, 48_000, 480);
    let start = sweep.iter().position(|x| x[0].abs() > 1e-6).unwrap();
    assert!((400..=402).contains(&start), "{start}");
    assert!(energy(&sweep) > 100.0);
}

#[test]
fn a_gap_in_the_output_does_not_shift_later_hits() {
    let kits = Kits::load(rate(44_100)).unwrap();
    let mut sampler = Sampler::new(kits, KitName::Zeppelin, 1.0, 3);
    render(&mut sampler, 0, 4410, 441);
    sampler.hit(Instrument::Kick, 0.9, 20_000);
    let out = render(&mut sampler, 10_000, 15_000, 441);
    let start = out.iter().position(|x| *x != [0.0; 2]).unwrap();
    assert!(start.abs_diff(10_000) <= 1, "{start}");
}

#[test]
fn bass_has_independent_gain_and_fades_on_mute() {
    use zd_core::{
        bass::Note,
        time::{Instant, Seconds},
    };
    let kits = Kits::load(rate(48_000)).unwrap();
    let play = |level| {
        let mut sampler = Sampler::new(kits.clone(), KitName::Zeppelin, 0.0, 1);
        sampler.set_bass_volume(level);
        sampler.bass_note(
            4800,
            Note {
                at: Instant(0.1),
                midi: 45,
                velocity: 1.0,
                length: Seconds(0.9),
            },
        );
        let mut samples = render(&mut sampler, 0, 14400, 480);
        sampler.set_bass_volume(0.0);
        samples.extend(render(&mut sampler, 14400, 9600, 480));
        samples
    };
    let loud = play(0.8);
    let soft = play(0.4);
    assert!(loud[..4800].iter().all(|f| f[0].abs() < 1e-6));
    assert!(loud[4820..4900].iter().any(|f| f[0].abs() > 0.001));
    let rms = |samples: &[[f32; 2]]| {
        (samples.iter().map(|v| v[0].powi(2)).sum::<f32>() / samples.len() as f32).sqrt()
    };
    assert!(rms(&loud[6000..14400]) > 0.05);
    assert!((rms(&loud) / rms(&soft) - 2.0).abs() < 0.02);
    assert!(rms(&loud[20000..]) < 1e-5);
    assert_eq!(rms(&play(0.0)), 0.0);
}
