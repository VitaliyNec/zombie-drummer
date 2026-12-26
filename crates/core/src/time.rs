//! Время, доли и отсчёты: отдельные типы, чтобы их нельзя было перепутать.

use std::ops::{Add, Sub};

/// Долей в круге: 4 такта по 4 доли.
pub const BEATS: usize = 16;

/// Время на шкале QPC, секунды. При прогоне файла: время от его начала.
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
pub struct Instant(pub f64);

/// Промежуток времени, секунды.
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug, Default)]
pub struct Seconds(pub f64);

/// Сквозная доля от начала запуска.
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
pub struct Beat(pub f64);

/// Место внутри круга, доли `0..16`.
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
pub struct CyclePos(pub f64);

/// Темп, долей в минуту.
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
pub struct Bpm(pub f64);

/// Номер отсчёта на входе от начала записи.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Samples(pub u64);

/// Частота дискретизации, на которой анализ имеет смысл.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SampleRate(u32);

impl SampleRate {
    /// `None`, если частота вне 8..384 кГц.
    pub fn new(hz: u32) -> Option<Self> {
        (8_000..=384_000).contains(&hz).then_some(Self(hz))
    }

    pub fn hz(self) -> f64 {
        f64::from(self.0)
    }

    /// Сколько длится столько отсчётов.
    pub fn duration(self, samples: Samples) -> Seconds {
        Seconds(samples.0 as f64 / self.hz())
    }
}

impl Add<Seconds> for Instant {
    type Output = Self;
    fn add(self, d: Seconds) -> Self {
        Self(self.0 + d.0)
    }
}

impl Sub<Seconds> for Instant {
    type Output = Self;
    fn sub(self, d: Seconds) -> Self {
        Self(self.0 - d.0)
    }
}

impl Sub for Instant {
    type Output = Seconds;
    fn sub(self, other: Self) -> Seconds {
        Seconds(self.0 - other.0)
    }
}

impl Bpm {
    /// Сколько долей проходит за это время.
    pub fn beats_in(self, d: Seconds) -> f64 {
        d.0 * self.0 / 60.0
    }

    /// Сколько длится столько долей.
    pub fn duration_of(self, beats: f64) -> Seconds {
        Seconds(beats * 60.0 / self.0)
    }
}

impl Beat {
    /// Доля `pos` в круге номер `cycle`.
    pub fn in_cycle(cycle: usize, pos: CyclePos) -> Self {
        Self((cycle * BEATS) as f64 + pos.0)
    }

    /// Номер круга, в который попадает доля. До начала: нулевой.
    pub fn cycle(self) -> usize {
        (self.0 / BEATS as f64).floor().max(0.0) as usize
    }

    pub fn position(self) -> CyclePos {
        CyclePos(self.0.rem_euclid(BEATS as f64))
    }
}

/// Кратчайшая разница внутри круга, доли `-8..=8`.
pub fn wrap_beats(d: f64) -> f64 {
    let n = BEATS as f64;
    d - n * round_half_up(d / n)
}

/// `Math.round` из JS: половины вверх, а не от нуля, как `f64::round`.
pub(crate) fn round_half_up(x: f64) -> f64 {
    (x + 0.5).floor()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_takes_the_short_way_round() {
        assert_eq!(wrap_beats(15.5), -0.5);
        assert_eq!(wrap_beats(-15.5), 0.5);
        assert_eq!(wrap_beats(33.0), 1.0);
        assert_eq!(wrap_beats(3.0), 3.0);
    }

    #[test]
    fn beat_knows_its_cycle() {
        let b = Beat::in_cycle(2, CyclePos(5.0));
        assert_eq!((b, b.cycle(), b.position()), (Beat(37.0), 2, CyclePos(5.0)));
        assert_eq!(Beat(-0.4).cycle(), 0);
    }

    #[test]
    fn sample_rate_rejects_nonsense() {
        assert!(SampleRate::new(0).is_none());
        assert!(SampleRate::new(44_100).is_some());
    }
}
