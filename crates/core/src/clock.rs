//! Часы песни: плавно следуют за трекером, а если место потеряно, перескакивают.

use crate::time::{BEATS, Beat, Bpm, Instant, wrap_beats};
use crate::tracker::Estimate;

const PHASE_GAIN: f64 = 0.09;
const TEMPO_GAIN: f64 = 0.06;
const CHANGE_TEMPO_GAIN: f64 = 0.28;
const CHANGE_PHASE_GAIN: f64 = 0.16;
/// При резкой смене темпа ждём ещё пять оценок (200 мс) вместо целой секунды.
const CHANGE_ESTIMATES: u32 = 5;
/// Ниже этой уверенности часы идут по инерции.
const TRUSTED: f64 = 0.45;
/// Расхождение, при котором гитарист считается ушедшим, доли.
const LOST: f64 = 0.3;
/// Уверенность, с которой часы встают на новое место сразу. Возможно, только пока барабаны молчат.
const SETTLED: f64 = 0.5;
/// Сколько оценок подряд это подтверждают. Оценка приходит раз в 40 мс, вместе около секунды.
const LOST_ESTIMATES: u32 = 25;
/// Под голосом темп меняется в десять раз неохотнее, а место за три секунды: слог легко принять
/// за удар по струнам.
const SUNG_TEMPO_GAIN: f64 = TEMPO_GAIN / 10.0;
const SUNG_LOST_ESTIMATES: u32 = 75;

/// Сколько долей гитарист мог сыграть до первого такта.
const PICKUP: f64 = 2.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Clock {
    beat: Beat,
    time: Instant,
    bpm: Bpm,
    /// Сколько оценок подряд трекер показывает другое место.
    off: u32,
}

/// Что слышно в микрофоне.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Guitar,
    /// Темп уже пойман, гитара слышна и голос её не перекрывает.
    PlayingGuitar,
    /// Голос громче гитары: трекеру верим меньше.
    Voice,
}

/// Что стало с часами после оценки трекера.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Followed {
    Smoothly(Clock),
    /// Человек пропустил или повторил такт: часы встали на новое место.
    Jumped(Clock),
}

impl Clock {
    /// Часы, у которых в момент `time` идёт доля `beat`.
    pub fn new(beat: Beat, time: Instant, bpm: Bpm) -> Self {
        Self {
            beat,
            time,
            bpm,
            off: 0,
        }
    }

    pub fn bpm(&self) -> Bpm {
        self.bpm
    }

    pub fn beat_at(&self, t: Instant) -> Beat {
        Beat(self.beat.0 + self.bpm.beats_in(t - self.time))
    }

    pub fn time_of(&self, beat: Beat) -> Instant {
        self.time + self.bpm.duration_of(beat.0 - self.beat.0)
    }

    /// Пока барабаны молчат, прыгать можно без ожидания. `None`, если часы и так на месте.
    pub fn settle(&self, estimate: &Estimate, t: Instant) -> Option<Self> {
        let now = self.beat_at(t).0;
        let error = wrap_beats(estimate.at.0 - now);
        if estimate.confidence < SETTLED || error.abs() <= LOST {
            return None;
        }
        let beat = now + error;
        // До первого такта бывает только затакт, остальное это середина первого круга
        let whole = if beat < -PICKUP { BEATS as f64 } else { 0.0 };
        Some(Self::new(Beat(beat + whole), t, estimate.bpm))
    }

    pub fn follow(self, estimate: &Estimate, t: Instant, source: Source) -> Followed {
        let now = self.beat_at(t);
        let error = wrap_beats(estimate.at.0 - now.0);
        if estimate.confidence < TRUSTED {
            return Followed::Smoothly(Self::new(now, t, self.bpm));
        }
        let delta = estimate.bpm.0 / self.bpm.0 - 1.0;
        // Гитара одновременно опережает долю и ускоряется или отстаёт и замедляется.
        // При расхождении признаков сохраняем обычное сглаживание.
        let changing = source == Source::PlayingGuitar
            && estimate.confidence >= 0.65
            && delta.abs() > 0.012
            && error.abs() > 0.015
            && delta * error > 0.0;
        if error.abs() <= LOST {
            let gain = match source {
                Source::PlayingGuitar if changing => CHANGE_TEMPO_GAIN,
                Source::Guitar | Source::PlayingGuitar => TEMPO_GAIN,
                Source::Voice => SUNG_TEMPO_GAIN,
            };
            let bpm = self.bpm.0 + gain * (estimate.bpm.0 - self.bpm.0);
            let phase = if changing {
                CHANGE_PHASE_GAIN
            } else {
                PHASE_GAIN
            };
            return Followed::Smoothly(Self::new(Beat(now.0 + phase * error), t, Bpm(bpm)));
        }
        let (patience, bpm) = match source {
            Source::PlayingGuitar if changing && error.abs() < 1.2 && delta.abs() > 0.06 => {
                (CHANGE_ESTIMATES, estimate.bpm)
            }
            Source::Guitar | Source::PlayingGuitar => (LOST_ESTIMATES, estimate.bpm),
            // Место можно потерять, а темп от этого не меняется
            Source::Voice => (SUNG_LOST_ESTIMATES, self.bpm),
        };
        if self.off >= patience {
            return Followed::Jumped(Self::new(Beat(now.0 + error), t, bpm));
        }
        Followed::Smoothly(Self {
            beat: now,
            time: t,
            off: self.off + 1,
            ..self
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::CyclePos;

    fn estimate(at: f64, confidence: f64) -> Estimate {
        Estimate {
            at: CyclePos(at),
            bpm: Bpm(90.0),
            confidence,
        }
    }

    /// Стоящие на месте часы: темп 60, доля 0 в момент 0. Возвращает номер прыжка и сами часы.
    fn follow_for(n: u32, est: &Estimate, source: Source) -> (Option<u32>, Clock) {
        let mut clock = Clock::new(Beat(0.0), Instant(0.0), Bpm(60.0));
        for i in 0..n {
            match clock.follow(est, Instant(0.0), source) {
                Followed::Smoothly(c) => clock = c,
                Followed::Jumped(c) => return (Some(i + 1), c),
            }
        }
        (None, clock)
    }

    #[test]
    fn small_errors_are_smoothed() {
        let (jump, clock) = follow_for(1, &estimate(0.2, 0.9), Source::Guitar);
        assert_eq!(jump, None);
        assert!((clock.beat_at(Instant(0.0)).0 - 0.018).abs() < 1e-12);
        assert!((clock.bpm().0 - 61.8).abs() < 1e-12);
    }

    #[test]
    fn while_the_drums_are_silent_the_clock_jumps_at_once() {
        let clock = Clock::new(Beat(1.0), Instant(0.0), Bpm(60.0));
        let place = |at, confidence| {
            let settled = clock.settle(&estimate(at, confidence), Instant(0.0));
            settled.map(|c| c.beat_at(Instant(0.0)).0)
        };
        assert_eq!(place(5.0, 0.9), Some(5.0));
        assert_eq!(place(5.0, 0.49), None);
        assert_eq!(place(1.2, 0.9), None);
        // Затакт остаётся до начала, а середина круга не превращается в прошлый круг
        assert_eq!(place(15.0, 0.9), Some(-1.0));
        assert_eq!(place(11.0, 0.9), Some(11.0));
    }

    #[test]
    fn a_lost_place_needs_a_second_to_jump() {
        let (jump, clock) = follow_for(100, &estimate(4.0, 0.9), Source::Guitar);
        assert_eq!(jump, Some(26));
        assert_eq!(clock, Clock::new(Beat(4.0), Instant(0.0), Bpm(90.0)));
    }

    #[test]
    fn under_a_voice_the_tempo_hardly_moves() {
        let (jump, clock) = follow_for(1, &estimate(0.2, 0.9), Source::Voice);
        assert_eq!(jump, None);
        assert!((clock.beat_at(Instant(0.0)).0 - 0.018).abs() < 1e-12);
        assert!((clock.bpm().0 - 60.18).abs() < 1e-12);
        let (jump, clock) = follow_for(100, &estimate(4.0, 0.9), Source::Voice);
        assert_eq!(jump, Some(76));
        assert_eq!(clock, Clock::new(Beat(4.0), Instant(0.0), Bpm(60.0)));
    }

    #[test]
    fn without_confidence_the_clock_just_runs() {
        let (jump, clock) = follow_for(100, &estimate(4.0, 0.44), Source::Guitar);
        assert_eq!((jump, clock.bpm()), (None, Bpm(60.0)));
    }

    #[test]
    fn time_and_beat_are_inverse() {
        let clock = Clock::new(Beat(5.0), Instant(2.0), Bpm(83.0));
        let t = clock.time_of(Beat(19.25));
        assert!((clock.beat_at(t).0 - 19.25).abs() < 1e-9);
    }
}
