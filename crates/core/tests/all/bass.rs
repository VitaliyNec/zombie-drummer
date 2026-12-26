//! Слушаем синтетическую гитару через тот же Performer, что и в окне.
use crate::{accuracy::config, guitar};
use zd_core::chords::Tuning;
use zd_core::performer::{Block, Choice, Latency, Performer};
use zd_core::time::{Bpm, Instant, SampleRate, Seconds};

fn listen(rate: SampleRate, audio: &[f32], manual: i8, auto: bool) -> (Option<i8>, Vec<u8>) {
    let choice = Choice {
        score: config().score,
        tuning: Tuning::new(manual).unwrap(),
        start: 1,
        bpm: Bpm(83.0),
        repeat: false,
        nudge: Seconds(0.0),
        metronome: None,
        trial: false,
    };
    let mut player = Performer::new(rate, choice, Latency::Remembered(Seconds(0.05)));
    player.set_bass(true, auto);
    let mut notes = Vec::new();
    let size = (rate.hz() / 100.0) as usize;
    let silence = vec![0.0; size];
    for (i, mic) in audio.chunks_exact(size).enumerate() {
        let end = Instant((i + 1) as f64 * size as f64 / rate.hz());
        (player, _) = player.hear(
            Block {
                mic,
                reference: &silence,
                end,
            },
            end,
        );
        (player, _) = player.clicks(end);
        notes.extend(player.bass_notes().map(|n| n.midi));
    }
    let key = player.detected();
    player.set_bass(false, auto);
    assert_eq!(player.detected(), key);
    player.set_bass(true, auto);
    assert_eq!(player.detected(), key);
    player.set_bass(true, false);
    assert_eq!(player.detected(), None);
    (key.map(Tuning::semitones), notes)
}

#[test]
fn recognizes_guitar_transposition() {
    let rate = SampleRate::new(48000).unwrap();
    let mut found = Vec::new();
    for shift in -2..=5 {
        let mut audio = vec![0.0; 3 * 48000];
        audio.extend(guitar::play(rate, 83.0, 1, shift).audio);
        let (key, notes) = listen(rate, &audio, 0, true);
        println!("shift {shift} detected {key:?}");
        found.push(key);
        assert!(notes.len() >= 12);
        assert_eq!(notes[0] as i32 - shift, 36);
        assert!(
            notes[..12]
                .iter()
                .all(|&n| [28, 30, 31, 36].contains(&(i32::from(n) - shift)))
        );
    }
    assert_eq!(found, (-2..=5).map(Some).collect::<Vec<_>>());
}

#[test]
fn standard_guitar_recordings() {
    for name in [
        "real-guitar-80bpm",
        "steady-83-acoustic",
        "laptop-mic-96",
        "slow-62-acoustic",
        "fast-118-distorted",
    ] {
        let (mic, rate) = crate::files::recording(name);
        let mut audio = vec![0.0; (rate.hz() * 4.0) as usize];
        audio.extend(mic.into_iter().take((rate.hz() * 10.0) as usize));
        let (key, _) = listen(rate, &audio, 0, true);
        assert_eq!(key, Some(0), "{name}");
    }
}

#[test]
fn manual_tuning_is_respected() {
    let rate = SampleRate::new(48000).unwrap();
    let mut audio = vec![0.0; 3 * 48000];
    audio.extend(guitar::play(rate, 83.0, 1, 2).audio);
    let (key, notes) = listen(rate, &audio, 2, false);
    assert_eq!(key, None);
    assert_eq!(notes[0], 38);
}
