//! Компрессор Web Audio и последний ограничитель.
//!
//! `DynamicsCompressorNode` в Chromium сам поднимает громкость и смотрит на 6 мс вперёд. На это
//! настроен баланс установки, поэтому перенесён весь алгоритм, а не похожий.

use std::f32::consts::FRAC_PI_2;

fn to_db(x: f32) -> f32 {
    20.0 * x.log10()
}

fn from_db(db: f32) -> f32 {
    10_f32.powf(0.05 * db)
}

/// Настройки `DynamicsCompressorNode`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Settings {
    pub threshold_db: f32,
    pub knee_db: f32,
    pub ratio: f32,
    pub attack: f32,
    pub release: f32,
}

/// Во что превращается уровень: прямая до порога, плавное колено, дальше постоянное сжатие.
#[derive(Clone, Copy, Debug)]
struct Curve {
    threshold: f32,
    knee_end: f32,
    knee_end_db: f32,
    after_knee_db: f32,
    slope: f32,
    k: f32,
}

impl Curve {
    fn new(s: &Settings) -> Self {
        let threshold = from_db(s.threshold_db);
        let slope = 1.0 / s.ratio;
        let knee_end_db = s.threshold_db + s.knee_db;
        let knee_end = from_db(knee_end_db);
        // Подбираем крутизну колена так, чтобы в его конце наклон совпал со сжатием
        let (mut low, mut high, mut k) = (0.1_f32, 10_000.0_f32, 5.0_f32);
        for _ in 0..15 {
            if knee_slope(knee_end, threshold, k) < slope {
                high = k;
            } else {
                low = k;
            }
            k = (low * high).sqrt();
        }
        Self {
            threshold,
            knee_end,
            knee_end_db,
            after_knee_db: to_db(knee(knee_end, threshold, k)),
            slope,
            k,
        }
    }

    fn apply(&self, x: f32) -> f32 {
        if x < self.knee_end {
            knee(x, self.threshold, self.k)
        } else {
            from_db(self.after_knee_db + self.slope * (to_db(x) - self.knee_end_db))
        }
    }
}

fn knee(x: f32, threshold: f32, k: f32) -> f32 {
    if x < threshold {
        x
    } else {
        threshold + (1.0 - (-k * (x - threshold)).exp()) / k
    }
}

fn knee_slope(x: f32, threshold: f32, k: f32) -> f32 {
    if x < threshold {
        return 1.0;
    }
    let next = x * 1.001;
    (to_db(knee(next, threshold, k)) - to_db(knee(x, threshold, k))) / (to_db(next) - to_db(x))
}

/// Сколько кадров подряд считается с одной скоростью.
const DIVISION: usize = 32;
/// На сколько компрессор смотрит вперёд, секунды.
const LOOK_AHEAD: f32 = 0.006;

pub(crate) struct Compressor {
    curve: Curve,
    makeup: f32,
    attack_frames: f32,
    /// Многочлен, по которому отпускание зависит от силы сжатия.
    release: [f32; 5],
    detector_release_frames: f32,
    delay: Vec<[f32; 2]>,
    at: usize,
    detector: f32,
    gain: f32,
    deepest_attack: Option<f32>,
}

impl Compressor {
    pub fn new(s: Settings, rate: f32) -> Self {
        let curve = Curve::new(&s);
        let frames = rate * s.release;
        let [y1, y2, y3, y4] = [0.09, 0.16, 0.42, 0.98].map(|zone| frames * zone);
        Self {
            curve,
            makeup: (1.0 / curve.apply(1.0)).powf(0.6),
            attack_frames: s.attack.max(0.001) * rate,
            release: [
                y1,
                -1.578_832 * y1 + 2.330_583_7 * y2 - 0.914_119_4 * y3 + 0.162_367_75 * y4,
                0.533_414_3 * y1 - 1.272_736_8 * y2 + 0.925_885_6 * y3 - 0.186_563_1 * y4,
                0.087_834_63 * y1 - 0.169_416_3 * y2 + 0.085_880_58 * y3 - 0.004_298_914 * y4,
                -0.042_416_88 * y1 + 0.111_569_38 * y2 - 0.097_646_76 * y3 + 0.028_494_263 * y4,
            ],
            detector_release_frames: 0.0025 * rate,
            delay: vec![[0.0; 2]; ((LOOK_AHEAD * rate) as usize).max(1)],
            at: 0,
            detector: 0.0,
            gain: 1.0,
            deepest_attack: None,
        }
    }

    /// На сколько отсчётов звук выходит позже.
    pub fn latency(&self) -> usize {
        self.delay.len()
    }

    /// Длина кратна [`DIVISION`].
    pub fn process(&mut self, frames: &mut [[f32; 2]]) {
        for division in frames.chunks_mut(DIVISION) {
            self.process_division(division);
        }
    }

    fn process_division(&mut self, frames: &mut [[f32; 2]]) {
        // Синус в конце сглаживает переходы, поэтому цель заранее искажена обратно
        let wanted = self.detector.clamp(0.0, 1.0).asin() / FRAC_PI_2;
        let difference = to_db(self.gain / wanted);
        let releasing = wanted > self.gain;
        let rate = if releasing {
            self.deepest_attack = None;
            let difference = if difference.is_finite() {
                difference
            } else {
                -1.0
            };
            let x = 0.25 * (difference.clamp(-12.0, 0.0) + 12.0);
            let frames = self.release.iter().rev().fold(0.0, |sum, c| sum * x + c);
            from_db(5.0 / frames)
        } else {
            let difference = if difference.is_finite() {
                difference
            } else {
                1.0
            };
            let deepest = self
                .deepest_attack
                .map_or(difference, |d| d.max(difference));
            self.deepest_attack = Some(deepest);
            1.0 - (0.25 / deepest.max(0.5)).powf(1.0 / self.attack_frames)
        };
        for frame in frames {
            let level = frame[0].abs().max(frame[1].abs());
            let attenuation = if level <= 1e-4 {
                1.0
            } else {
                self.curve.apply(level) / level
            };
            let speed = if attenuation > self.detector {
                let db = (-to_db(attenuation)).max(2.0);
                from_db(db / self.detector_release_frames) - 1.0
            } else {
                1.0
            };
            self.detector = (self.detector + (attenuation - self.detector) * speed).min(1.0);
            self.gain = if releasing {
                (self.gain * rate).min(1.0)
            } else {
                self.gain + (wanted - self.gain) * rate
            };
            let gain = self.makeup * (FRAC_PI_2 * self.gain).sin();
            let delayed = std::mem::replace(&mut self.delay[self.at], *frame);
            self.at = (self.at + 1) % self.delay.len();
            *frame = delayed.map(|x| x * gain);
        }
    }
}

/// Последний ограничитель: ни один отсчёт не выйдет за потолок.
///
/// Усиление падает заранее и плавно: минимум на окне вперёд, потом среднее по тому же окну.
pub(crate) struct Limiter {
    ceiling: f32,
    release: f32,
    delay: Vec<[f32; 2]>,
    needed: Vec<f32>,
    held: Vec<f32>,
    at: usize,
    level: f32,
}

impl Limiter {
    pub fn new(ceiling: f32, rate: f32) -> Self {
        let window = ((0.0015 * rate) as usize).max(1);
        Self {
            ceiling,
            release: 1.0 - (-1.0 / (0.06 * rate)).exp(),
            delay: vec![[0.0; 2]; window],
            needed: vec![1.0; window],
            held: vec![1.0; window],
            at: 0,
            level: 1.0,
        }
    }

    pub fn latency(&self) -> usize {
        self.delay.len()
    }

    pub fn process(&mut self, frames: &mut [[f32; 2]]) {
        for frame in frames {
            let peak = frame[0].abs().max(frame[1].abs());
            self.needed[self.at] = if peak > self.ceiling {
                self.ceiling / peak
            } else {
                1.0
            };
            let lowest = self.needed.iter().fold(1.0_f32, |a, &b| a.min(b));
            self.level = (self.level + (1.0 - self.level) * self.release).min(lowest);
            self.held[self.at] = self.level;
            let gain = self.held.iter().sum::<f32>() / self.held.len() as f32;
            let delayed = std::mem::replace(&mut self.delay[self.at], *frame);
            self.at = (self.at + 1) % self.delay.len();
            // Среднее накапливает ошибку округления, потолок держим точно
            *frame = delayed.map(|x| (x * gain).clamp(-self.ceiling, self.ceiling));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiter_keeps_the_ceiling_and_leaves_quiet_sound_alone() {
        let mut limiter = Limiter::new(0.89, 48_000.0);
        let latency = limiter.latency();
        let sound: Vec<[f32; 2]> = (0..48_000)
            .map(|i| {
                let level = if (20_000..21_000).contains(&i) {
                    3.0
                } else {
                    0.5
                };
                let x = (i as f32 * 0.7).sin() * level;
                [x, -x]
            })
            .collect();
        let mut out = sound.clone();
        limiter.process(&mut out);
        assert!(out.iter().flatten().all(|x| x.abs() <= 0.89));
        for i in 0..10_000 {
            assert!((out[i + latency][0] - sound[i][0]).abs() < 1e-5);
        }
    }

    #[test]
    fn compressor_delays_by_its_look_ahead() {
        let settings = Settings {
            threshold_db: -3.0,
            knee_db: 0.0,
            ratio: 20.0,
            attack: 0.001,
            release: 0.06,
        };
        let mut c = Compressor::new(settings, 48_000.0);
        assert_eq!(c.latency(), 288);
        let mut sound = vec![[0.0; 2]; 640];
        sound[0] = [0.1, 0.1];
        c.process(&mut sound);
        let first = sound.iter().position(|x| x[0] != 0.0);
        assert_eq!(first, Some(288));
    }
}
