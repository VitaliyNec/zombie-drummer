//! Метроном: ровная сетка долей. Гитарист играет под неё, а трекеру она подсказка.
//!
//! Перед началом он отсчитывает вслух [`COUNT_IN`] доли, дальше его только видно. За гитарой сетка
//! не ходит, иначе по ней нельзя было бы понять, что темп уплыл.

use crate::clock::Clock;
use crate::time::{Beat, Bpm, Instant, Seconds};

/// Щелчок для звуковой карты.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Click {
    /// Когда отдать его на выход, чтобы он прозвучал вовремя.
    pub at: Instant,
    /// Первая доля такта.
    pub accent: bool,
}

/// Столько щелчков звучит перед началом.
pub const COUNT_IN: f64 = 4.0;

/// Где метроном сейчас, для экрана.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pulse {
    /// Доли от первого щелчка. До него меньше нуля.
    pub beat: Beat,
    /// Доля такта от нуля.
    pub count: usize,
}

impl Pulse {
    /// Идёт отсчёт перед началом.
    pub fn is_counting(&self) -> bool {
        self.beat.0 < COUNT_IN
    }
}

/// Щелчок опоздал настолько, что играть его уже поздно.
const LATE: Seconds = Seconds(0.03);

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Metronome {
    grid: Clock,
    /// Номер первой доли, до которой ещё не дошло. Звучат те, что меньше [`COUNT_IN`].
    next: f64,
}

impl Metronome {
    /// Отсчёт начнётся в момент `start`.
    pub fn new(start: Instant, bpm: Bpm) -> Self {
        Self {
            grid: Clock::new(Beat(0.0), start, bpm),
            next: 0.0,
        }
    }

    /// Включился после `after`, когда песня уже идёт: стоит на её долях и молчит. Песня начинается
    /// сразу за отсчётом, поэтому её доля 0 это доля [`COUNT_IN`] сетки.
    pub fn joining(song: &Clock, after: Instant, bpm: Bpm) -> Self {
        let beat = song.beat_at(after).0.ceil();
        let next = beat + COUNT_IN;
        Self {
            grid: Clock::new(Beat(next), song.time_of(Beat(beat)), bpm),
            next,
        }
    }

    /// Когда кончится отсчёт и начнётся песня.
    pub fn count_ends(&self) -> Instant {
        self.grid.time_of(Beat(COUNT_IN))
    }

    /// `song`: часы песни, если она уже идёт.
    pub fn pulse(&self, song: Option<&Clock>, at: Instant) -> Pulse {
        let beat = self.grid.beat_at(at);
        let shift = song.map_or(0.0, |song| (song.beat_at(at).0 - beat.0).round());
        Pulse {
            beat,
            count: (beat.0.floor() + shift).rem_euclid(4.0) as usize,
        }
    }

    pub fn bpm(&self) -> Bpm {
        self.grid.bpm()
    }

    /// Номер и время каждой доли от `now` до `until`, звучит она или нет.
    #[must_use]
    pub fn due(mut self, now: Instant, until: Instant) -> (Self, Vec<(Beat, Instant)>) {
        let first = self.grid.beat_at(now - LATE).0.ceil().max(self.next);
        let mut clicks = Vec::new();
        self.next = first;
        while self.grid.time_of(Beat(self.next)) < until {
            clicks.push((Beat(self.next), self.grid.time_of(Beat(self.next))));
            self.next += 1.0;
        }
        (self, clicks)
    }

    /// Новый темп начинается с последнего отданного щелчка, поэтому сбоя не слышно.
    #[must_use]
    pub fn retimed(self, bpm: Bpm) -> Self {
        let last = Beat(self.next - 1.0);
        Self {
            grid: Clock::new(last, self.grid.time_of(last), bpm),
            ..self
        }
    }

    /// На сколько долей `clock` впереди ближайшего щелчка, `-0,5..=0,5`.
    pub fn ahead(&self, clock: &Clock, at: Instant) -> f64 {
        let apart = clock.beat_at(at).0 - self.grid.beat_at(at).0;
        apart - apart.round()
    }

    /// Переставляет сетку на доли `clock`. Темп остаётся своим.
    #[must_use]
    pub fn aligned(self, clock: &Clock, at: Instant) -> Self {
        let beat = self.grid.beat_at(at).0 + self.ahead(clock, at);
        let grid = Clock::new(Beat(beat), at, self.bpm());
        let last = self.grid.time_of(Beat(self.next - 1.0));
        Self {
            grid,
            // Отданный щелчок не вернуть, поэтому следующий хотя бы через треть доли. И отсчёт от
            // сдвига не удлиняется
            next: (grid.beat_at(last).0 + 0.35)
                .ceil()
                .max(self.next.min(COUNT_IN)),
        }
    }

    /// Сдвигает всю сетку: щелчки слышны позже или раньше, чем мы думали.
    #[must_use]
    pub fn shifted(self, by: Seconds) -> Self {
        let start = self.grid.time_of(Beat(0.0)) + by;
        Self {
            grid: Clock::new(Beat(0.0), start, self.bpm()),
            ..self
        }
    }

    /// Попадает ли щелчок в кадр длиной `frame`, который кончается в момент `at`.
    pub fn clicks_in(&self, at: Instant, frame: Seconds) -> bool {
        self.grid.beat_at(at).0.floor() > self.grid.beat_at(at - frame).0.floor()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Время щелчков за `seconds` при запросах каждые 10 мс на 160 мс вперёд.
    fn times(mut metronome: Metronome, from: f64, seconds: f64) -> (Metronome, Vec<f64>) {
        let mut all = Vec::new();
        for i in 0..(seconds * 100.0) as usize {
            let now = Instant(from + i as f64 / 100.0);
            let clicks;
            (metronome, clicks) = metronome.due(now, now + Seconds(0.16));
            all.extend(clicks.iter().map(|(_, t)| t.0));
        }
        (metronome, all)
    }

    #[test]
    fn clicks_come_once_and_evenly() {
        let (_, all) = times(Metronome::new(Instant(1.0), Bpm(120.0)), 0.9, 3.0);
        assert_eq!(all, [1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0]);
    }

    #[test]
    fn a_new_tempo_continues_from_the_last_click() {
        let (metronome, all) = times(Metronome::new(Instant(0.0), Bpm(120.0)), 0.0, 1.0);
        assert_eq!(all, [0.0, 0.5, 1.0]);
        let (_, all) = times(metronome.retimed(Bpm(60.0)), 1.0, 2.0);
        assert_eq!(all, [2.0, 3.0]);
    }

    #[test]
    fn clicks_missed_during_a_pause_are_dropped() {
        let (metronome, _) = times(Metronome::new(Instant(0.0), Bpm(120.0)), 0.0, 1.0);
        let (_, all) = times(metronome, 7.2, 0.5);
        assert_eq!(all, [7.5]);
    }

    #[test]
    fn a_metronome_joining_a_song_stands_on_its_beats_and_is_silent() {
        let song = Clock::new(Beat(8.0), Instant(10.0), Bpm(120.0));
        let metronome = Metronome::joining(&song, Instant(10.6), Bpm(120.0));
        let (_, beats) = metronome.due(Instant(10.6), Instant(11.6));
        assert_eq!(
            beats,
            [(Beat(14.0), Instant(11.0)), (Beat(15.0), Instant(11.5))]
        );
        let pulse = metronome.pulse(Some(&song), Instant(11.1));
        assert!(!pulse.is_counting());
        assert_eq!(pulse.count, 2);
    }

    #[test]
    fn the_shift_does_not_repeat_a_counted_beat() {
        let (metronome, _) = times(Metronome::new(Instant(0.0), Bpm(120.0)), 0.0, 1.4);
        assert_eq!(metronome.next, 4.0);
        for late in 1..10 {
            let song = Clock::new(Beat(3.0), Instant(1.4 + f64::from(late) * 0.05), Bpm(120.0));
            let moved = metronome.aligned(&song, Instant(1.5));
            assert!(moved.next >= COUNT_IN, "{moved:?}");
        }
    }

    #[test]
    fn the_grid_moves_to_the_beats_of_the_song() {
        let (metronome, _) = times(Metronome::new(Instant(0.0), Bpm(120.0)), 0.0, 1.0);
        let song = Clock::new(Beat(8.0), Instant(1.2), Bpm(118.0));
        assert!((metronome.ahead(&song, Instant(1.2)) + 0.4).abs() < 1e-9);
        let (moved, all) = times(metronome.aligned(&song, Instant(1.2)), 1.2, 1.0);
        assert!(
            (all[0] - 1.7).abs() < 1e-9 || (all[0] - 1.2).abs() < 1e-9,
            "{all:?}"
        );
        assert!(moved.ahead(&song, Instant(1.2)).abs() < 1e-9);
        assert_eq!(moved.bpm(), Bpm(120.0));
    }
}
