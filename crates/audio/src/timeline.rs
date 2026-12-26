//! Часы устройства: какому отсчёту какое время QPC соответствует и какова настоящая частота.
//!
//! У микрофона и наушников разные кварцы, номинальной частоте верить нельзя. Каждый блок приносит
//! отметку «отсчёт, время», прямая через отметки последних секунд даёт настоящую частоту.

use std::collections::VecDeque;

use zd_core::time::{Instant, SampleRate, Seconds};

/// По скольким последним секундам считается частота.
const WINDOW: f64 = 20.0;
/// Насколько время может отстать от ожидаемого, пока мы не заподозрим пропуск.
const TOLERANCE: f64 = 0.004;
/// Столько отметок подряд подтверждают пропуск, если само устройство о нём не сообщило.
const CONFIRMED: u32 = 3;
/// Более долгий перерыв не заполняем тишиной, а начинаем отсчёт заново: компьютер спал.
const LONGEST_GAP: f64 = 1.0;
/// Вес номинальной частоты, пока отметок мало: разброс отметок 0,3 мс против ухода 200 ppm.
const PRIOR: f64 = 2.25;

/// Что рассказала очередная отметка времени.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Observed {
    /// Устройство идёт ровно.
    Steady,
    /// Отметка не сошлась с ожидаемой, но пока одна. В расчёт не взята.
    Suspicious,
    /// Перед этим отсчётом потерялось столько отсчётов.
    Lost(u64),
    /// Время прыгнуло, и отсчёт начат заново.
    Restarted,
}

/// Прямая через отметки.
#[derive(Clone, Copy, Debug)]
struct Line {
    sample: f64,
    time: f64,
    /// Секунд на отсчёт.
    slope: f64,
    /// Разброс отметок вокруг прямой, секунды.
    spread: f64,
}

/// Что происходит с номерами отсчётов, когда звук прервался.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stream {
    /// Микрофон: потерянные отсчёты прозвучали, но до нас не дошли. Их место нужно оставить пустым.
    Input,
    /// Выход: карте нечего было играть, и те же отсчёты прозвучат позже.
    Output,
}

#[derive(Debug)]
pub struct DeviceClock {
    stream: Stream,
    rate: SampleRate,
    marks: VecDeque<(f64, f64)>,
    line: Option<Line>,
    doubts: u32,
}

impl DeviceClock {
    pub fn new(stream: Stream, rate: SampleRate) -> Self {
        Self {
            stream,
            rate,
            marks: VecDeque::new(),
            line: None,
            doubts: 0,
        }
    }

    pub fn is_running(&self) -> bool {
        self.line.is_some()
    }

    /// Отметка «отсчёт `sample` пришёлся на `at`». `flagged`: устройство само сообщило о пропуске.
    pub fn observe(&mut self, sample: u64, at: Instant, flagged: bool) -> Observed {
        let sample = sample as f64;
        let Some(line) = self.line else {
            self.add(sample, at.0);
            return Observed::Steady;
        };
        let late = at.0 - (line.time + (sample - line.sample) * line.slope);
        let tolerance = TOLERANCE.max(6.0 * line.spread);
        if late.abs() <= tolerance {
            self.doubts = 0;
            self.add(sample, at.0);
            return Observed::Steady;
        }
        self.doubts += 1;
        if self.doubts < CONFIRMED && !flagged {
            return Observed::Suspicious;
        }
        self.doubts = 0;
        let filled = self.stream == Stream::Input && (0.0..=LONGEST_GAP).contains(&late);
        if !filled {
            self.marks.clear();
            self.add(sample, at.0);
            return Observed::Restarted;
        }
        let lost = (late / line.slope).round();
        self.add(sample + lost, at.0);
        Observed::Lost(lost as u64)
    }

    fn add(&mut self, sample: f64, time: f64) {
        self.marks.push_back((sample, time));
        while self.marks.front().is_some_and(|m| m.1 < time - WINDOW) {
            self.marks.pop_front();
        }
        let n = self.marks.len() as f64;
        let nominal = 1.0 / self.rate.hz();
        // Считаем отклонения от номинальной частоты: так точность не теряется на больших числах
        let deviation = |m: &(f64, f64)| ((m.0 - sample) * nominal, m.1 - time);
        let (x, y) = self
            .marks
            .iter()
            .map(deviation)
            .fold((0.0, 0.0), |a, d| (a.0 + d.0 / n, a.1 + (d.1 - d.0) / n));
        let (sxx, sxy) = self.marks.iter().map(deviation).fold((0.0, 0.0), |a, d| {
            let dx = d.0 - x;
            (a.0 + dx * dx, a.1 + dx * (d.1 - d.0 - y))
        });
        let drift = sxy / (sxx + PRIOR);
        let rest = self.marks.iter().map(deviation).map(|d| {
            let e = d.1 - d.0 - y - drift * (d.0 - x);
            e * e
        });
        self.line = Some(Line {
            sample,
            time: time + y - drift * x,
            slope: nominal * (1.0 + drift),
            spread: (rest.sum::<f64>() / n).sqrt(),
        });
    }

    /// Когда звучал отсчёт. `None`, пока не пришло ни одной отметки.
    pub fn time_of(&self, sample: f64) -> Option<Instant> {
        self.line
            .map(|l| Instant(l.time + (sample - l.sample) * l.slope))
    }

    /// Какой отсчёт звучал в этот момент.
    pub fn sample_at(&self, at: Instant) -> Option<f64> {
        self.line.map(|l| l.sample + (at.0 - l.time) / l.slope)
    }

    /// Насколько настоящая частота выше номинальной, миллионные доли.
    pub fn ppm(&self) -> f64 {
        self.line
            .map_or(0.0, |l| (1.0 / (l.slope * self.rate.hz()) - 1.0) * 1e6)
    }

    pub fn spread(&self) -> Seconds {
        Seconds(self.line.map_or(0.0, |l| l.spread))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rate() -> SampleRate {
        SampleRate::new(48_000).unwrap()
    }

    /// Дрожание отметок до ±100 мкс.
    fn jitter(i: u64) -> f64 {
        let x = (i as u32).wrapping_mul(2_654_435_761) >> 8;
        (f64::from(x) / f64::from(1 << 24) - 0.5) * 200e-6
    }

    fn time(sample: u64, ppm: f64) -> f64 {
        1000.0 + sample as f64 / (48_000.0 * (1.0 + ppm * 1e-6))
    }

    #[test]
    fn measures_the_real_rate() {
        for ppm in [-100.0, 0.0, 37.0, 100.0] {
            let mut clock = DeviceClock::new(Stream::Input, rate());
            for i in 0..6000 {
                let at = Instant(time(i * 480, ppm) + jitter(i));
                assert_eq!(clock.observe(i * 480, at, false), Observed::Steady);
                if i > 300 {
                    let now = clock.time_of((i * 480) as f64).unwrap();
                    let error = now.0 - time(i * 480, ppm);
                    assert!(error.abs() < 30e-6, "{ppm} ppm, блок {i}: {error}");
                }
            }
            assert!(
                (clock.ppm() - ppm).abs() < 1.0,
                "{} вместо {ppm}",
                clock.ppm()
            );
            let there = clock.time_of(123_456.5).unwrap();
            assert!((clock.sample_at(there).unwrap() - 123_456.5).abs() < 1e-3);
        }
    }

    #[test]
    fn finds_a_lost_block_by_time() {
        let mut clock = DeviceClock::new(Stream::Input, rate());
        let mut lost = 0;
        for i in 0..1000 {
            if i == 500 {
                continue;
            }
            // Устройство не заметило пропуска: номера отсчётов идут подряд
            let sample = (i - u64::from(i > 500)) * 480 + lost;
            let at = Instant(time(i * 480, 50.0) + jitter(i));
            match clock.observe(sample, at, false) {
                Observed::Steady => {}
                Observed::Suspicious => assert!((501..503).contains(&i)),
                Observed::Lost(n) => {
                    assert_eq!(i, 503);
                    assert!(n.abs_diff(480) < 8, "{n}");
                    lost += n;
                }
                Observed::Restarted => panic!("блок {i}"),
            }
        }
        assert!(lost > 0);
    }

    #[test]
    fn a_starved_output_plays_the_same_samples_later() {
        let mut clock = DeviceClock::new(Stream::Output, rate());
        for i in 0..200 {
            let pause = if i >= 100 { 0.05 } else { 0.0 };
            let seen = clock.observe(i * 480, Instant(time(i * 480, 0.0) + pause), false);
            assert_eq!(seen == Observed::Restarted, i == 102, "блок {i}: {seen:?}");
        }
        let there = clock.time_of(96_000.0).unwrap();
        assert!((there.0 - time(96_000, 0.0) - 0.05).abs() < 1e-5);
    }

    #[test]
    fn one_wrong_stamp_changes_nothing() {
        let mut clock = DeviceClock::new(Stream::Input, rate());
        for i in 0..1000 {
            let wrong = if i == 400 { 0.02 } else { 0.0 };
            let seen = clock.observe(i * 480, Instant(time(i * 480, 0.0) + wrong), false);
            assert_eq!(seen == Observed::Suspicious, i == 400, "блок {i}: {seen:?}");
        }
    }

    #[test]
    fn sleep_starts_the_clock_again() {
        let mut clock = DeviceClock::new(Stream::Input, rate());
        for i in 0..100 {
            clock.observe(i * 480, Instant(time(i * 480, 0.0)), false);
        }
        let later = |i: u64| Instant(time(i * 480, 0.0) + 3600.0);
        assert_eq!(
            clock.observe(100 * 480, later(100), true),
            Observed::Restarted
        );
        let there = clock.time_of(48_000.0).unwrap();
        assert!((there.0 - later(100).0).abs() < 1e-6);
    }
}
