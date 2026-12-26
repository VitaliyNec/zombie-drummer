//! Бас следует сетке сессии. Уверенно слышимый аккорд уточняет текущий такт.
use crate::chords::{Chord, Chroma, Tuning, template};
use crate::time::{Beat, Bpm, Instant, Seconds};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub at: Instant,
    pub midi: u8,
    pub length: Seconds,
    pub velocity: f32,
}

/// Сравниваем все аккорды при каждом строе. Ожидаемый аккорд даёт небольшую
/// прибавку, но запись может начинаться с середины такта.
pub(crate) struct Detector {
    templates: Vec<(Tuning, [Chroma; 4], f32)>,
    frames: usize,
}

impl Detector {
    pub fn new() -> Self {
        Self {
            templates: (-2..=5)
                .filter_map(Tuning::new)
                .map(|t| (t, Chord::ALL.map(|c| template(c, t)), 0.0))
                .collect(),
            frames: 0,
        }
    }

    pub fn hear(&mut self, chroma: &Chroma, expected: Chord) -> Option<Tuning> {
        self.frames += 1;
        let (mut best, mut next, mut choice) = (-1.0, -1.0_f32, None);
        for (tuning, templates, sum) in &mut self.templates {
            let score = templates
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let dot = chroma.iter().zip(t).map(|(s, w)| s * w).sum::<f32>();
                    if i == expected.index() {
                        dot + 0.08
                    } else {
                        dot
                    }
                })
                .fold(0.0_f32, f32::max);
            *sum += score;
            let avg = *sum / self.frames as f32;
            if avg > best {
                next = best;
                best = avg;
                choice = Some(*tuning);
            } else {
                next = next.max(avg);
            }
        }
        choice.filter(|_| self.frames >= 60 && best > 0.44 && best - next > 0.075)
    }
}

pub(crate) struct Bass {
    pub tuning: Tuning,
    pub notes: Vec<Note>,
    bar: i64,
    candidate: Option<Chord>,
    duration: u32,
}

impl Bass {
    pub fn new(tuning: Tuning) -> Self {
        Self {
            tuning,
            notes: Vec::new(),
            bar: -1,
            candidate: None,
            duration: 0,
        }
    }

    pub fn listen(&mut self, scores: [f32; 4], clear: bool, beat: Beat) {
        let bar = (beat.0 / 4.0).floor() as i64;
        let scores = scores.map(f64::from);
        let chord = Chord::likely(scores).filter(|c| {
            let score = |k: Chord| scores[k.index()] * k.handicap();
            clear
                && score(*c) > 0.38
                && Chord::ALL
                    .into_iter()
                    .all(|k| k == *c || score(*c) - score(k) > 0.08)
        });
        if self.bar != bar || self.candidate != chord {
            self.duration = 0;
        }
        self.bar = bar;
        self.candidate = chord;
        self.duration = self.duration.saturating_add(1);
    }

    pub fn schedule(&mut self, beat: usize, planned: Chord, at: Instant, bpm: Bpm) {
        // На границе тактов следующий аккорд ещё не прозвучал.
        let heard = self
            .candidate
            .filter(|_| self.bar == (beat / 4) as i64 && self.duration >= 22);
        let pitch: i8 = match heard.unwrap_or(planned) {
            Chord::Em => 28,
            Chord::C => 36,
            Chord::G => 31,
            Chord::DFsharp => 30,
        };
        let strong = beat.is_multiple_of(2);
        self.notes.push(Note {
            at,
            midi: (pitch + self.tuning.semitones()) as u8,
            velocity: if strong { 1.0 } else { 0.72 },
            length: bpm.duration_of(if strong { 0.91 } else { 0.68 }),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_clear_chord_can_override_the_chart_within_its_bar() {
        let mut bass = Bass::new(Tuning::default());
        let clear = [0.02, 0.0, 0.88, 0.12];
        let play = |bass: &mut Bass, beat| bass.schedule(beat, Chord::Em, Instant(0.0), Bpm(90.0));
        bass.listen(clear, true, Beat(0.1));
        play(&mut bass, 1);
        for _ in 0..30 {
            bass.listen(clear, true, Beat(1.4));
        }
        play(&mut bass, 2);
        play(&mut bass, 4);
        bass.listen(clear, false, Beat(1.5));
        play(&mut bass, 3);
        assert_eq!(bass.notes[0].midi, bass.notes[3].midi);
        assert_ne!(bass.notes[1].midi, bass.notes[0].midi);
        assert_eq!(bass.notes[2].midi, bass.notes[0].midi);
    }
}
