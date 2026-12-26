//! Трекер: байесовский фильтр «указатель такта».
//!
//! Состояние: пара (темп, место в круге), около 66 тысяч ячеек. Наблюдения: атаки и сходство
//! с аккордами. Каждый кадр вся вероятность сдвигается на шаг вперёд, а темп может меняться
//! только на границе доли.

use crate::chords::Chord;
use crate::time::{BEATS, Bpm, CyclePos, round_half_up, wrap_beats};

const MIN_BPM: f64 = 52.0;
const MAX_BPM: f64 = 150.0;
const ONSET_GAIN: f64 = 1.1;
const CHORD_GAIN: f64 = 0.16;
/// Насколько верить щелчку метронома.
const CLICK_GAIN: f64 = 0.3;
/// Хрома отстаёт от звука: её окно длиннее, секунды.
const CHORD_LAG: f64 = 0.1;
/// Штраф за смену темпа.
const TEMPO_LAMBDA: f64 = 90.0;
/// Во время игры оставляем 1% вероятности на более широкую смену темпа.
const CHANGE_WEIGHT: f64 = 0.01;
const CHANGE_LAMBDA: f64 = 10.0;
/// Разброс темпа, когда он ещё только угадан.
pub const WIDE: f64 = 0.13;
/// Разброс темпа, когда он уже известен.
pub const NARROW: f64 = 0.05;
const BEATS_PER_BAR: usize = 4;
/// Делений на долю при поиске самого вероятного места.
const BINS_PER_BEAT: usize = 16;

/// Где человек сейчас и насколько мы в этом уверены.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Estimate {
    pub at: CyclePos,
    pub bpm: Bpm,
    /// Доля вероятности рядом с самым вероятным местом, `0..=1`.
    pub confidence: f64,
}

/// Все места в круге при одном темпе.
#[derive(Clone)]
struct Tempo {
    /// Кадров на долю.
    len: usize,
    /// Вероятности по кругу. Начало круга лежит в `head`: сдвигаем его, а не данные.
    cells: Vec<f64>,
    head: usize,
    /// Насколько ждём удар по струнам в каждом кадре доли.
    strum: Vec<f64>,
}

impl Tempo {
    /// Ячейка, с которой начинается доля.
    fn beat_start(&self, beat: usize) -> usize {
        (self.head + beat * self.len) % self.cells.len()
    }

    /// Вероятность в кадре `k` от начала круга.
    fn at(&self, k: usize) -> f64 {
        self.cells[(self.head + k) % self.cells.len()]
    }
}

#[derive(Clone)]
pub struct Tracker {
    fps: f64,
    tempos: Vec<Tempo>,
    /// Вероятности перехода между темпами, построчно.
    transitions: Vec<f64>,
    flexible: Vec<f64>,
    chord_lag: usize,
    // Рабочие буферы
    before: Vec<f64>,
    after: Vec<f64>,
    gains: Vec<f64>,
}

impl Tracker {
    pub fn new(fps: f64) -> Self {
        let shortest = (60.0 * fps / MAX_BPM).ceil() as usize;
        let longest = (60.0 * fps / MIN_BPM).floor() as usize;
        let mut tempos = Vec::new();
        let mut len = shortest;
        while len <= longest {
            tempos.push(Tempo {
                len,
                cells: vec![0.0; len * BEATS],
                head: 0,
                strum: (0..len)
                    .map(|q| strum_profile(q as f64 / len as f64) - 0.3)
                    .collect(),
            });
            len += if len < 80 { 1 } else { 2 };
        }
        let transitions: Vec<f64> = tempos
            .iter()
            .flat_map(|from| {
                let row = tempos.iter().map(|to| {
                    (-TEMPO_LAMBDA * (to.len as f64 / from.len as f64 - 1.0).abs()).exp()
                });
                let sum: f64 = row.clone().sum();
                row.map(move |x| x / sum)
            })
            .collect();
        let count = tempos.len();
        let mut flexible = transitions.clone();
        for (from, row) in tempos.iter().zip(flexible.chunks_exact_mut(count)) {
            // Логарифм даёт одинаковую цену ускорению и обратному замедлению.
            let weight =
                |to: &Tempo| (-CHANGE_LAMBDA * (to.len as f64 / from.len as f64).ln().abs()).exp();
            let sum: f64 = tempos.iter().map(weight).sum();
            for (p, to) in row.iter_mut().zip(&tempos) {
                *p = (1.0 - CHANGE_WEIGHT) * *p + CHANGE_WEIGHT * weight(to) / sum;
            }
        }
        Self {
            fps,
            tempos,
            transitions,
            flexible,
            chord_lag: round_half_up(CHORD_LAG * fps) as usize,
            before: vec![0.0; count],
            after: vec![0.0; count],
            gains: vec![1.0; longest],
        }
    }

    /// Начальная гипотеза: место почти точно известно, темп примерно.
    pub fn reset(&mut self, at: CyclePos, bpm: Bpm, spread: f64) {
        self.assume(bpm, spread, |beat| {
            let d = wrap_beats(beat - at.0).abs();
            let background = if d < 6.0 { 2e-5 } else { 1e-5 };
            (-0.5 * (d / 0.06).powi(2)).exp() + background
        });
    }

    /// Гитара уже играла: удар попал на какую-то восьмую круга, на какую, скажут аккорды.
    /// `passed`: сколько долей прошло после удара.
    pub fn reset_midway(&mut self, passed: CyclePos, bpm: Bpm, spread: f64) {
        self.assume(bpm, spread, |beat| {
            let since = beat - passed.0;
            let eighth = round_half_up(since * 2.0) / 2.0;
            (-0.5 * ((since - eighth) / 0.06).powi(2)).exp() + 1e-5
        });
    }

    /// `place`: насколько вероятна каждая доля круга.
    fn assume(&mut self, bpm: Bpm, spread: f64, place: impl Fn(f64) -> f64) {
        for t in &mut self.tempos {
            let own = 60.0 * self.fps / t.len as f64;
            let prior = (-0.5 * ((own / bpm.0).ln() / spread).powi(2)).exp() + 2e-3;
            t.head = 0;
            for (k, cell) in t.cells.iter_mut().enumerate() {
                *cell = prior / t.len as f64 * place(k as f64 / t.len as f64);
            }
        }
        let total: f64 = self.tempos.iter().flat_map(|t| &t.cells).sum();
        self.rescale(total, 0.0);
    }

    /// Один кадр. `chords`: аккорды четырёх тактов текущего круга.
    /// В тишине (`active == false`) указатель просто идёт вперёд.
    pub fn step(
        &mut self,
        onset: f64,
        scores: &[f32; Chord::COUNT],
        chords: &[Chord; 4],
        active: bool,
    ) {
        self.advance(onset, scores, chords, active, false);
    }

    pub(crate) fn advance(
        &mut self,
        onset: f64,
        scores: &[f32; Chord::COUNT],
        chords: &[Chord; 4],
        active: bool,
        flexible: bool,
    ) {
        for t in &mut self.tempos {
            let n = t.cells.len();
            t.head = (t.head + n - 1) % n;
        }
        self.change_tempo(flexible);
        let total = self.weigh(onset, scores, chords, active);
        self.rescale(total, 1e-12);
    }

    /// Подсказка метронома: щелчок прозвучал, значит, доля скорее всего начинается сейчас.
    /// Слабее удара по струнам, поэтому гитару не пересиливает.
    pub fn click(&mut self) {
        let mut total = 0.0;
        for t in &mut self.tempos {
            let gains = &mut self.gains[..t.len];
            for (q, gain) in gains.iter_mut().enumerate() {
                let x = q as f64 / t.len as f64;
                *gain = (CLICK_GAIN * (bump(x, 0.0, 0.035) + bump(x, 1.0, 0.035))).exp();
            }
            for beat in 0..BEATS {
                let start = t.beat_start(beat);
                total += scale(&mut t.cells, start, gains, 1.0);
            }
        }
        self.rescale(total, 1e-12);
    }

    /// Смена темпа на границах долей.
    fn change_tempo(&mut self, flexible: bool) {
        let transitions = if flexible {
            &self.flexible
        } else {
            &self.transitions
        };
        let count = self.tempos.len();
        for beat in 0..BEATS {
            for (x, t) in self.before.iter_mut().zip(&self.tempos) {
                *x = t.cells[t.beat_start(beat)];
            }
            self.after.fill(0.0);
            for (mass, row) in self.before.iter().zip(transitions.chunks_exact(count)) {
                for (to, p) in self.after.iter_mut().zip(row) {
                    *to += mass * p;
                }
            }
            for (x, t) in self.after.iter().zip(&mut self.tempos) {
                let start = t.beat_start(beat);
                t.cells[start] = *x;
            }
        }
    }

    /// Умножает вероятности на правдоподобие и возвращает новую сумму.
    fn weigh(
        &mut self,
        onset: f64,
        scores: &[f32; Chord::COUNT],
        chords: &[Chord; 4],
        active: bool,
    ) -> f64 {
        let score = chords.map(|c| f64::from(scores[c.index()]));
        let max = score.into_iter().fold(-9.0, f64::max);
        let bars = score.map(|s| {
            if active {
                (CHORD_GAIN * (s - max)).exp()
            } else {
                1.0
            }
        });
        let hit = active && onset > 0.05;
        let mut total = 0.0;
        for t in &mut self.tempos {
            let gains = &mut self.gains[..t.len];
            if hit {
                for (g, w) in gains.iter_mut().zip(&t.strum) {
                    *g = (ONSET_GAIN * onset * w).exp();
                }
            } else {
                gains.fill(1.0);
            }
            for beat in 0..BEATS {
                let bar = beat / BEATS_PER_BAR;
                let start = t.beat_start(beat);
                // В начале такта хрома ещё показывает прошлый аккорд
                let late = if beat % BEATS_PER_BAR == 0 {
                    self.chord_lag.min(t.len)
                } else {
                    0
                };
                let previous = bars[(bar + bars.len() - 1) % bars.len()];
                total += scale(&mut t.cells, start, &gains[..late], previous);
                total += scale(&mut t.cells, start + late, &gains[late..], bars[bar]);
            }
        }
        total
    }

    fn rescale(&mut self, total: f64, floor: f64) {
        for t in &mut self.tempos {
            t.cells.iter_mut().for_each(|x| *x = *x / total + floor);
        }
    }

    /// Самое вероятное место, темп вокруг него и доля вероятности рядом.
    pub fn estimate(&self) -> Estimate {
        const BINS: usize = BEATS * BINS_PER_BEAT;
        let mut bins = [0.0; BINS];
        for t in &self.tempos {
            let (tail, front) = t.cells.split_at(t.head);
            for (k, p) in front.iter().chain(tail).enumerate() {
                // Округление k * 16 / len к ближайшему целому
                bins[(k * 2 * BINS_PER_BEAT + t.len) / (2 * t.len) % BINS] += p;
            }
        }
        let around = |i: usize| bins[(i + BINS - 1) % BINS] + bins[i] + bins[(i + 1) % BINS];
        let best = (1..BINS).fold(0, |a, b| if around(b) > around(a) { b } else { a });

        let center = best as f64 / BINS_PER_BEAT as f64;
        let (mut mass, mut offset, mut rate) = (0.0, 0.0, 0.0);
        for t in &self.tempos {
            let (n, len) = (t.cells.len(), t.len as f64);
            let first = ((center - 0.22) * len).floor() as i64;
            let last = ((center + 0.22) * len).ceil() as i64;
            for k in first..=last {
                let d = k as f64 / len - center;
                if d.abs() < 0.22 {
                    let p = t.at(k.rem_euclid(n as i64) as usize);
                    mass += p;
                    offset += p * d;
                    rate += p / len;
                }
            }
        }
        Estimate {
            at: CyclePos((center + offset / mass).rem_euclid(BEATS as f64)),
            bpm: Bpm(60.0 * self.fps * rate / mass),
            confidence: mass,
        }
    }
}

/// Умножает ячейки по кругу, начиная со `start`, на `gains * bar`. Возвращает их сумму.
fn scale(cells: &mut [f64], start: usize, gains: &[f64], bar: f64) -> f64 {
    let start = start % cells.len();
    let straight = gains.len().min(cells.len() - start);
    let (a, b) = gains.split_at(straight);
    scale_run(&mut cells[start..start + a.len()], a, bar) + scale_run(&mut cells[..b.len()], b, bar)
}

fn scale_run(cells: &mut [f64], gains: &[f64], bar: f64) -> f64 {
    // Четыре независимые суммы компилятор считает одной векторной командой
    let mut sums = [0.0; 4];
    let (cells, last_cells) = cells.as_chunks_mut::<4>();
    let (gains, last_gains) = gains.as_chunks::<4>();
    for (c, g) in cells.iter_mut().zip(gains) {
        for i in 0..4 {
            c[i] *= bar * g[i];
            sums[i] += c[i];
        }
    }
    let mut rest = 0.0;
    for (c, g) in last_cells.iter_mut().zip(last_gains) {
        *c *= bar * g;
        rest += *c;
    }
    sums.iter().sum::<f64>() + rest
}

/// Где внутри доли ждём удар по струнам: сама доля, восьмая, шестнадцатые.
fn strum_profile(x: f64) -> f64 {
    bump(x, 0.0, 0.035)
        + bump(x, 1.0, 0.035)
        + 0.75 * bump(x, 0.5, 0.035)
        + 0.34 * bump(x, 0.25, 0.03)
        + 0.4 * bump(x, 0.75, 0.03)
}

fn bump(x: f64, center: f64, width: f64) -> f64 {
    (-0.5 * ((x - center) / width).powi(2)).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tempo_range_is_52_to_150() {
        let t = Tracker::new(100.0);
        assert_eq!(t.tempos.first().unwrap().len, 40);
        assert_eq!(t.tempos.last().unwrap().len, 114);
        assert_eq!(
            t.tempos.iter().map(|t| t.cells.len()).sum::<usize>(),
            66_016
        );
    }

    #[test]
    fn mass_stays_one() {
        let mut t = Tracker::new(100.0);
        t.reset(CyclePos(0.0), Bpm(83.0), WIDE);
        for i in 0..500 {
            let onset = if i % 72 == 0 { 1.0 } else { 0.0 };
            t.step(onset, &[0.5, 0.1, -0.2, 0.0], &Chord::MAIN, true);
        }
        let total: f64 = t.tempos.iter().flat_map(|t| &t.cells).sum();
        assert!((total - 1.0).abs() < 1e-6, "{total}");
    }

    #[test]
    fn in_silence_the_pointer_runs_at_its_tempo() {
        let mut t = Tracker::new(100.0);
        t.reset(CyclePos(0.0), Bpm(100.0), NARROW);
        for _ in 0..300 {
            t.step(1.0, &[1.0, 0.0, 0.0, 0.0], &Chord::MAIN, false);
        }
        let e = t.estimate();
        assert!((e.at.0 - 5.0).abs() < 0.15, "{e:?}");
        assert!((e.bpm.0 - 100.0).abs() < 2.0, "{e:?}");
    }
}
