//! Партия на экране: правки с отменой и чужая партия из MIDI.

use zd_core::midi::MidiPart;
use zd_core::song::{Lane, Score, Song};

use crate::settings::Edits;

/// Сколько правок можно отменить.
const HISTORY: usize = 50;

#[derive(Clone, PartialEq, Debug)]
pub struct Midi {
    pub name: String,
    pub part: MidiPart,
    /// Сдвиг в тактах.
    pub shift: i32,
}

#[derive(Clone, Debug)]
pub struct Part {
    original: Song,
    song: Song,
    history: Vec<Song>,
    midi: Option<Midi>,
    score: Score,
}

impl Part {
    /// Правки, которые не подходят к этой партии, отбрасываются.
    pub fn new(original: Song, edits: &Edits) -> Self {
        let song = original
            .clone()
            .with_changes(&edits.bars)
            .unwrap_or_else(|e| {
                log::warn!("part edits did not fit: {e}");
                original.clone()
            });
        Self {
            score: song.score(),
            original,
            song,
            history: Vec::new(),
            midi: None,
        }
    }

    pub fn score(&self) -> &Score {
        &self.score
    }

    pub fn song(&self) -> &Song {
        &self.song
    }

    pub fn midi(&self) -> Option<&Midi> {
        self.midi.as_ref()
    }

    pub fn edits(&self) -> Edits {
        Edits::new(self.song.changes(&self.original))
    }

    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }

    pub fn can_reset(&self) -> bool {
        self.midi.is_none() && self.song != self.original
    }

    /// Меняет удар в клетке. Пока играет MIDI, править нечего.
    #[must_use]
    pub fn toggled(self, cycle: usize, bar: usize, lane: Lane, step: usize) -> Self {
        let name = self
            .score
            .get(cycle)
            .and_then(|c| c.bars.as_ref()?.get(bar).cloned());
        let Some(name) = name else { return self };
        let song = self.song.clone().with_toggled(&name, lane, step);
        self.changed(song)
    }

    #[must_use]
    pub fn reset(self) -> Self {
        let song = self.original.clone();
        self.changed(song)
    }

    #[must_use]
    pub fn undone(mut self) -> Self {
        if let Some(song) = self.history.pop() {
            self.song = song;
        }
        self.rebuilt()
    }

    #[must_use]
    pub fn with_midi(mut self, midi: Option<Midi>) -> Self {
        self.midi = midi;
        self.rebuilt()
    }

    #[must_use]
    pub fn shifted(mut self, bars: i32) -> Self {
        if let Some(midi) = &mut self.midi {
            midi.shift += bars;
        }
        self.rebuilt()
    }

    fn changed(mut self, song: Song) -> Self {
        self.history.push(std::mem::replace(&mut self.song, song));
        if self.history.len() > HISTORY {
            self.history.remove(0);
        }
        self.rebuilt()
    }

    fn rebuilt(mut self) -> Self {
        let score = self.song.score();
        self.score = match &self.midi {
            Some(midi) => score.with_midi(&midi.part.events, midi.shift),
            None => score,
        };
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zd_core::song::{Event, Instrument};
    use zd_core::time::{Bpm, CyclePos};

    fn part() -> Part {
        Part::new(Song::built_in().unwrap(), &Edits::default())
    }

    #[test]
    fn edits_can_be_undone_and_reset() {
        let part = part()
            .toggled(4, 0, Lane::Kick, 1)
            .toggled(4, 0, Lane::Kick, 1);
        assert!(part.can_undo() && part.can_reset());
        let twice = part.score().clone();
        let once = part.clone().undone();
        assert_ne!(once.score(), &twice);
        assert_eq!(once.undone().score(), &Song::built_in().unwrap().score());
        let reset = part.reset();
        assert!(!reset.can_reset() && reset.can_undo());
        assert_eq!(reset.undone().score(), &twice);
    }

    #[test]
    fn an_edit_changes_every_bar_with_the_same_pattern() {
        let before = part();
        let cycles = before.score().cycles();
        let name = cycles[4].bars.as_ref().unwrap()[0].clone();
        let places = cycles
            .iter()
            .flat_map(|c| c.bars.iter().flatten())
            .filter(|n| **n == name)
            .count();
        let count = |p: &Part| {
            p.score()
                .cycles()
                .iter()
                .map(|c| c.events.len())
                .sum::<usize>()
        };
        assert!(
            before
                .song()
                .bar(&name)
                .unwrap()
                .cell(Lane::TomHigh, 1)
                .is_none()
        );
        let after = before.clone().toggled(4, 0, Lane::TomHigh, 1);
        assert!(places > 1);
        assert_eq!(count(&after), count(&before) + places);
        let restored = Part::new(Song::built_in().unwrap(), &after.edits());
        assert_eq!(restored.score(), after.score());
    }

    #[test]
    fn midi_replaces_the_part_and_cannot_be_edited() {
        let event = Event {
            at: CyclePos(5.0),
            instrument: Instrument::Snare,
            velocity: 0.8,
        };
        let midi = Midi {
            name: "a.mid".into(),
            part: MidiPart {
                events: vec![event],
                bpm: Bpm(83.0),
                halved: false,
            },
            shift: 0,
        };
        let playing = part().with_midi(Some(midi)).shifted(1);
        assert_eq!(playing.score().cycles()[0].events[0].at, CyclePos(9.0));
        let same = playing.clone().toggled(0, 0, Lane::Kick, 0);
        assert_eq!(same.score(), playing.score());
        assert!(!same.can_undo() && !same.can_reset());
        assert_eq!(same.with_midi(None).score(), part().score());
    }

    #[test]
    fn foreign_edits_do_not_break_the_start() {
        let edits = Edits::new([("такого такта нет".into(), [].into())].into());
        let part = Part::new(Song::built_in().unwrap(), &edits);
        assert!(!part.can_reset());
    }
}
