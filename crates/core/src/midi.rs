//! Партия ударных из MIDI-файла: ноты 10-го канала по раскладке General MIDI.

use std::fmt;

use midly::{MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};

use crate::song::{Event, Instrument};
use crate::time::{Bpm, CyclePos};

/// Удары MIDI-файла. Доли сквозные, от начала файла: их раскладывает
/// [`crate::song::Score::with_midi`].
#[derive(Clone, PartialEq, Debug)]
pub struct MidiPart {
    pub events: Vec<Event>,
    pub bpm: Bpm,
    /// Файл размечен в двойном темпе (около 167), доли сжаты вдвое.
    pub halved: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MidiError {
    NotMidi,
    /// Разметка в секундах вместо долей.
    Smpte,
    NoDrums,
    /// Последний удар стоит за часами музыки: файл испорчен.
    TooLong,
}

impl fmt::Display for MidiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotMidi => "This is not a MIDI file.",
            Self::Smpte => "The file is timed in seconds (SMPTE), not in beats.",
            Self::NoDrums => "The file has no drums on channel 10.",
            Self::TooLong => "The file is broken: its hits are spread over many hours.",
        })
    }
}

impl std::error::Error for MidiError {}

const DRUM_CHANNEL: u8 = 9;
const SIDE_STICK: u8 = 37;
/// Около трёх часов при обычном темпе песни.
const MAX_BEATS: f64 = 16_000.0;

fn instrument(key: u8) -> Option<Instrument> {
    Some(match key {
        35 | 36 => Instrument::Kick,
        37..=40 => Instrument::Snare,
        41 | 43 => Instrument::FloorTom,
        45 | 47 => Instrument::TomLow,
        48 | 50 => Instrument::TomHigh,
        42 | 44 => Instrument::HatClosed,
        46 => Instrument::HatOpen,
        49 => Instrument::Crash,
        52 | 55 | 57 => Instrument::CrashTwo,
        51 | 53 | 59 => Instrument::Ride,
        _ => return None,
    })
}

pub fn parse(bytes: &[u8]) -> Result<MidiPart, MidiError> {
    let smf = Smf::parse(bytes).map_err(|_| MidiError::NotMidi)?;
    let ticks_per_beat = match smf.header.timing {
        Timing::Metrical(t) if t.as_int() > 0 => f64::from(t.as_int()),
        Timing::Metrical(_) => return Err(MidiError::NotMidi),
        Timing::Timecode(..) => return Err(MidiError::Smpte),
    };
    let mut events = Vec::new();
    let mut tempo = None;
    for track in &smf.tracks {
        let mut tick = 0_u64;
        for event in track {
            tick += u64::from(event.delta.as_int());
            match event.kind {
                TrackEventKind::Meta(MetaMessage::Tempo(t)) if t.as_int() > 0 => {
                    tempo.get_or_insert(6e7 / f64::from(t.as_int()));
                }
                TrackEventKind::Midi {
                    channel,
                    message: MidiMessage::NoteOn { key, vel },
                } if channel.as_int() == DRUM_CHANNEL && vel.as_int() > 0 => {
                    let Some(instrument) = instrument(key.as_int()) else {
                        continue;
                    };
                    // Удар по ободу тише, чем по пластику
                    let full = if key.as_int() == SIDE_STICK {
                        254.0
                    } else {
                        127.0
                    };
                    events.push(Event {
                        at: CyclePos(tick as f64 / ticks_per_beat),
                        instrument,
                        velocity: f32::from(vel.as_int()) / full,
                    });
                }
                _ => {}
            }
        }
    }
    if events.is_empty() {
        return Err(MidiError::NoDrums);
    }
    let bpm = tempo.unwrap_or(120.0);
    let halved = bpm > 125.0;
    let scale = if halved { 0.5 } else { 1.0 };
    events.iter_mut().for_each(|e| e.at.0 *= scale);
    events.sort_by(|a, b| a.at.0.total_cmp(&b.at.0));
    if events.last().is_some_and(|e| e.at.0 > MAX_BEATS) {
        return Err(MidiError::TooLong);
    }
    Ok(MidiPart {
        events,
        bpm: Bpm(bpm * scale),
        halved,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn vlq(mut n: u32) -> Vec<u8> {
        let mut out = vec![(n & 127) as u8];
        while n > 127 {
            n >>= 7;
            out.insert(0, (n & 127 | 128) as u8);
        }
        out
    }

    /// Файл формата 1 с одной дорожкой и сокращёнными статусами, как в `song.test.js`.
    fn file(bpm: f64, division: u16, notes: &[(f64, u8, u8)]) -> Vec<u8> {
        let us = (6e7 / bpm) as u32;
        let mut track = vec![0, 0xff, 0x51, 3];
        track.extend(&us.to_be_bytes()[1..]);
        let mut last = 0;
        for (i, &(beat, key, vel)) in notes.iter().enumerate() {
            let tick = (beat * f64::from(division)).round() as u32;
            track.extend(vlq(tick - last));
            track.extend((i == 0).then_some(0x99));
            track.extend([key, vel]);
            last = tick;
        }
        track.extend([0, 0xff, 0x2f, 0]);
        let mut out = b"MThd\0\0\0\x06\0\x01\0\x01".to_vec();
        out.extend(division.to_be_bytes());
        out.extend(b"MTrk");
        out.extend((track.len() as u32).to_be_bytes());
        out.extend(track);
        out
    }

    #[test]
    fn reads_drums() {
        let notes = [
            (0.0, 36, 127),
            (0.5, 42, 64),
            (1.0, 38, 100),
            (17.0, 49, 127),
        ];
        let part = parse(&file(82.0, 480, &notes)).unwrap();
        assert!(!part.halved && (part.bpm.0 - 82.0).abs() < 0.01);
        assert_eq!(part.events.len(), 4);
        assert_eq!(part.events[2].instrument, Instrument::Snare);
        assert_eq!(part.events[3].at.0, 17.0);
    }

    #[test]
    fn double_tempo_is_halved() {
        let part = parse(&file(167.0, 960, &[(0.0, 36, 127), (8.0, 38, 100)])).unwrap();
        assert!(part.halved && (part.bpm.0 - 83.5).abs() < 0.01);
        assert_eq!(part.events[1].at.0, 4.0);
    }

    #[test]
    fn explains_unusable_files() {
        assert_eq!(parse(&[0; 3]), Err(MidiError::NotMidi));
        assert_eq!(parse(&file(82.0, 480, &[])), Err(MidiError::NoDrums));
        let mut smpte = file(82.0, 480, &[(0.0, 36, 127)]);
        smpte[12] = 0xe7; // -25 кадров в секунду
        assert_eq!(parse(&smpte), Err(MidiError::Smpte));
        let endless = file(82.0, 1, &[(0.0, 36, 127), (1e6, 38, 100)]);
        assert_eq!(parse(&endless), Err(MidiError::TooLong));
    }

    proptest! {
        #[test]
        fn never_panics_on_garbage(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
            let _ = parse(&bytes);
        }

        #[test]
        fn never_panics_on_a_damaged_file(at in 14_usize..60, with in any::<u8>(), cut in 0_usize..60) {
            let mut bytes = file(82.0, 480, &[(0.0, 36, 127), (0.5, 42, 64), (1.0, 38, 100)]);
            let len = bytes.len();
            bytes[at.min(len - 1)] = with;
            bytes.truncate(len - cut.min(len));
            if let Ok(part) = parse(&bytes) {
                prop_assert!(part.events.iter().all(|e| e.at.0.is_finite()));
            }
        }
    }
}
