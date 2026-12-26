//! Саундчек и вычитание собственных барабанов из микрофона.
//!
//! Мы точно знаем, что отдали звуковой карте, поэтому можем измерить путь «динамик → комната →
//! микрофон» и вычесть барабаны из записи. Из того же замера получается полная задержка звука.

use std::f64::consts::PI;
use std::fmt;

use realfft::RealFftPlanner;
use realfft::num_complex::Complex;

use crate::dsp::Decimator;
use crate::time::{SampleRate, Seconds, round_half_up};

/// Сколько длится скользящий тон.
pub const SWEEP: Seconds = Seconds(0.9);
/// Сколько потом ждём эхо.
pub const TAIL: Seconds = Seconds(0.75);
/// Чёткость пика, с которой верим саундчеку.
pub const SOUNDCHECK_CLARITY: f64 = 9.0;
/// Чёткость пика, с которой верим замеру во время игры.
pub const PLAYING_CLARITY: f64 = 7.5;

/// Самая большая задержка, которую ищем.
const LONGEST_DELAY: f64 = 0.7;
/// Длина адаптивного фильтра.
const FILTER: f64 = 0.13;
/// Насколько раньше измеренной задержки начинается фильтр.
const MARGIN: f64 = 0.02;

/// Скользящий тон 90 Гц..5 кГц.
pub fn sweep(rate: SampleRate) -> Vec<f32> {
    let ratio = (5000.0_f64 / 90.0).ln();
    (0..(rate.hz() * SWEEP.0).ceil() as usize)
        .map(|i| {
            let t = i as f64 / rate.hz();
            let edge = (t / 0.03).min((SWEEP.0 - t) / 0.03).min(1.0);
            let phase = 2.0 * PI * 90.0 * SWEEP.0 / ratio * ((t / SWEEP.0 * ratio).exp() - 1.0);
            (0.22 * edge * phase.sin()) as f32
        })
        .collect()
}

/// Одновременная запись микрофона и копии выхода после прореживания примерно до 12 кГц.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Tape {
    pub mic: Vec<f32>,
    pub reference: Vec<f32>,
    /// Частота обеих дорожек, Гц.
    pub hz: f64,
}

/// Прореживает блоки саундчека и складывает их в [`Tape`].
pub struct TapeRecorder {
    mic: Decimator,
    reference: Decimator,
    tape: Tape,
}

impl TapeRecorder {
    pub fn new(rate: SampleRate) -> Self {
        let mic = Decimator::new(rate);
        let hz = mic.output_hz(rate);
        Self {
            mic,
            reference: Decimator::new(rate),
            tape: Tape {
                hz,
                ..Tape::default()
            },
        }
    }

    pub fn push(&mut self, mic: &[f32], reference: &[f32]) {
        self.tape
            .mic
            .extend(mic.iter().filter_map(|&x| self.mic.push(x)));
        self.tape
            .reference
            .extend(reference.iter().filter_map(|&x| self.reference.push(x)));
    }

    pub fn finish(self) -> Tape {
        self.tape
    }
}

/// Путь барабанов в микрофон.
#[derive(Clone, PartialEq)]
pub struct EchoPath {
    /// Полная задержка: от копии выхода до микрофона.
    pub delay: Seconds,
    /// Во сколько раз пик выше фона.
    pub clarity: f64,
    /// Импульсный отклик, от нулевой задержки.
    response: Box<[f32]>,
}

impl fmt::Debug for EchoPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EchoPath")
            .field("delay", &self.delay)
            .field("clarity", &self.clarity)
            .finish_non_exhaustive()
    }
}

/// Ищет барабаны в микрофоне. `None`: не слышно.
///
/// Годится и для саундчека, и для обычной игры: гитара с барабанами не связана и в среднем гасится.
/// Работает десятки миллисекунд, поэтому во время игры вызывается в фоновом потоке.
pub fn measure_path(tape: &Tape, clarity_needed: f64) -> Option<EchoPath> {
    let samples = tape.mic.len();
    let hz = tape.hz;
    let end = round_half_up(hz * LONGEST_DELAY) as usize;
    if samples == 0 || samples < end || tape.reference.len() != samples {
        return None;
    }
    let n = (samples as f64 * 1.3).log2().ceil().exp2() as usize;
    let mut planner = RealFftPlanner::<f32>::new();
    let forward = planner.plan_fft_forward(n);
    let inverse = planner.plan_fft_inverse(n);
    let spectrum = |x: &[f32]| {
        let mut input = forward.make_input_vec();
        input[..x.len()].copy_from_slice(x);
        let mut output = forward.make_output_vec();
        forward.process(&mut input, &mut output).ok()?;
        Some(output)
    };
    let mic = spectrum(&tape.mic)?;
    let reference = spectrum(&tape.reference)?;

    let power: Vec<f32> = reference.iter().map(|c| c.norm_sqr()).collect();
    let smooth = smoothed(&power, n, round_half_up(40.0 * n as f64 / hz) as usize);
    let top = smooth.iter().fold(0.0_f32, |a, &b| a.max(b));
    if top < 1e-9 {
        return None;
    }

    let mut whitened = inverse.make_input_vec();
    let mut transfer = inverse.make_input_vec();
    for (i, (x, r)) in mic.iter().zip(&reference).enumerate() {
        let f = i as f64 * hz / n as f64;
        if !(100.0..=4200.0).contains(&f) {
            continue;
        }
        let cross = Complex::new(
            f64::from(x.re) * f64::from(r.re) + f64::from(x.im) * f64::from(r.im),
            f64::from(x.im) * f64::from(r.re) - f64::from(x.re) * f64::from(r.im),
        );
        let white = 1.0 / (cross.norm().powf(0.7) + 1e-9);
        let level = f64::from(power[i]) + f64::from(smooth[i]) + f64::from(top) * 1e-4;
        whitened[i] = to_f32(cross * white);
        transfer[i] = to_f32(cross / level);
    }
    let response_of = |mut bins: Vec<Complex<f32>>| {
        let mut out = inverse.make_output_vec();
        inverse.process(&mut bins, &mut out).ok()?;
        out.truncate(end);
        out.iter_mut().for_each(|x| *x /= n as f32);
        Some(out)
    };

    // Отбелённая корреляция даёт острый пик
    let peaks = response_of(whitened)?;
    let at = (0..end).fold(0, |a, b| {
        if peaks[b].abs() > peaks[a].abs() {
            b
        } else {
            a
        }
    });
    let energy: f64 = peaks.iter().map(|&x| f64::from(x).powi(2)).sum();
    let clarity = f64::from(peaks[at].abs()) / ((energy / end as f64).sqrt() + 1e-12);
    if clarity < clarity_needed {
        return None;
    }
    Some(EchoPath {
        delay: Seconds(at as f64 / hz),
        clarity,
        response: response_of(transfer)?.into(),
    })
}

fn to_f32(c: Complex<f64>) -> Complex<f32> {
    Complex::new(c.re as f32, c.im as f32)
}

/// Сглаженный спектр барабанов: по нему отличаем частоты, где есть что измерять.
/// `half` частот в каждую сторону; `power`: половина спектра длины `n`, вторая ей зеркальна.
fn smoothed(power: &[f32], n: usize, half: usize) -> Vec<f32> {
    let at = |i: usize| f64::from(power[i.min(n - i)]);
    let mut sum: f64 = (0..half).map(at).sum();
    (0..power.len())
        .map(|i| {
            sum += at((i + half) % n);
            if i > 0 {
                // Как в JS: окно у нулевой частоты начинается пустым, из-за этого все значения
                // меньше на энергию ниже 40 Гц
                sum -= at((i + n - half - 1) % n);
            }
            (sum.max(0.0) / (2 * half + 1) as f64) as f32
        })
        .collect()
}

/// За сколько секунд сглаживается громкость, по которой узнаём заглушённый микрофон.
const MUTE_SPAN: f64 = 0.1;
/// Ожидаемое эхо считается по каждому восьмому отсчёту: для громкости этого хватает.
const MUTE_STRIDE: usize = 8;
/// Микрофон заглушён, если в нём в четыре раза тише, чем должны звучать одни барабаны.
const MUTE_RATIO: f64 = 0.25;
/// Тише этого барабаны не считаются: судить не по чему.
const MUTE_FLOOR: f64 = 0.003;

/// Адаптивный фильтр NLMS: начинает с измеренного пути и подстраивается, если что-то сдвинулось.
pub(crate) struct Canceller {
    weights: Vec<f32>,
    /// С какого отсчёта в прошлом начинается фильтр.
    start: usize,
    /// Копия выхода, от нового отсчёта к старому. Каждый пишется дважды, поэтому стыка нет.
    ring: Vec<f32>,
    len: usize,
    head: usize,
    energy: f64,
    echo: f64,
    rest: f64,
    quiet: usize,
    /// Путь, каким его измерили. Не подстраивается: по нему видно, что барабаны из микрофона пропали.
    measured: Box<[f32]>,
    /// Мощность барабанов, которая должна быть в микрофоне, и мощность всего, что в нём есть.
    expected: f64,
    heard: f64,
    smoothing: f64,
    tick: usize,
}

impl Canceller {
    pub fn new(path: &EchoPath, hz: f64) -> Self {
        let start = round_half_up((path.delay.0 - MARGIN) * hz).max(0.0) as usize;
        let taps = round_half_up(hz * FILTER) as usize;
        let len = taps + start + 1;
        let weights: Vec<f32> = (0..taps)
            .map(|i| {
                let known = path.response.get(start + i).copied().unwrap_or(0.0);
                let fade = ((taps - i) as f64 / (taps as f64 * 0.15)).min(1.0);
                (f64::from(known) * fade) as f32
            })
            .collect();
        Self {
            measured: weights.as_slice().into(),
            expected: 0.0,
            heard: 0.0,
            smoothing: 1.0 / (MUTE_SPAN * hz),
            tick: 0,
            weights,
            start,
            ring: vec![0.0; 2 * len],
            len,
            head: 0,
            energy: 0.0,
            echo: 0.0,
            rest: 1e-6,
            quiet: len,
        }
    }

    /// Возвращает микрофон без барабанов и то, что вычли.
    pub fn push(&mut self, mic: f32, reference: f32) -> (f32, f32) {
        self.head = if self.head > 0 { self.head } else { self.len } - 1;
        self.ring[self.head] = reference;
        self.ring[self.head + self.len] = reference;
        self.quiet = if reference.abs() > 1e-5 {
            0
        } else {
            self.quiet + 1
        };
        let taps = self.weights.len();
        let from = self.head + self.start;
        let square = |x: f32| f64::from(x).powi(2);
        self.energy =
            (self.energy + square(self.ring[from]) - square(self.ring[from + taps])).max(0.0);
        self.heard += (square(mic) - self.heard) * self.smoothing;
        if self.quiet > self.len {
            self.energy = 0.0;
            self.expected = 0.0;
            return (mic, 0.0);
        }
        let recent = &self.ring[from..from + taps];
        self.tick += 1;
        if self.tick.is_multiple_of(MUTE_STRIDE) {
            let known = dot(&self.measured, recent).powi(2);
            self.expected += (known - self.expected) * self.smoothing * MUTE_STRIDE as f64;
        }
        let echo = dot(&self.weights, recent);
        let rest = f64::from(mic) - echo;
        self.echo += (echo * echo - self.echo) * 0.004;
        self.rest += (rest * rest - self.rest) * 0.004;
        if self.energy > taps as f64 * 1e-6 {
            // Громче гитара: осторожнее шаг
            let trust = (self.echo / (self.rest * 4.0 + 1e-9)).min(1.0);
            let step = (0.25 * trust * rest / (self.energy + taps as f64 * 2e-6)) as f32;
            for (w, x) in self.weights.iter_mut().zip(recent) {
                *w += step * x;
            }
        }
        (rest as f32, echo as f32)
    }

    /// Обработка звука глушит микрофон: играют барабаны, а в нём тише, чем было бы от них одних.
    pub fn is_muted(&self) -> bool {
        self.expected > MUTE_FLOOR.powi(2) && self.heard < self.expected * MUTE_RATIO.powi(2)
    }
}

fn dot(a: &[f32], b: &[f32]) -> f64 {
    let (a, last_a) = a.as_chunks::<8>();
    let (b, last_b) = b.as_chunks::<8>();
    let mut sums = [0.0_f32; 8];
    for (x, y) in a.iter().zip(b) {
        for i in 0..8 {
            sums[i] += x[i] * y[i];
        }
    }
    let rest: f32 = last_a.iter().zip(last_b).map(|(x, y)| x * y).sum();
    f64::from(sums.iter().sum::<f32>() + rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ: f64 = 12_000.0;

    /// Шум, который повторяется от запуска к запуску.
    fn noise(seed: u32, len: usize) -> Vec<f32> {
        let mut x = seed;
        (0..len)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (f64::from(x) / 2_f64.powi(31) - 1.0) as f32
            })
            .collect()
    }

    /// Барабаны `reference` приходят в микрофон через `delay` отсчётов и отражение от стены.
    fn tape(delay: usize, leak: f32, guitar: f32) -> Tape {
        let reference: Vec<f32> = noise(7, 60_000).iter().map(|x| x * 0.2).collect();
        let other = noise(99, 60_000);
        let at = |i: usize, back: usize| i.checked_sub(back).map_or(0.0, |i| reference[i]);
        let mic = (0..60_000)
            .map(|i| leak * (at(i, delay) - 0.4 * at(i, delay + 90)) + guitar * other[i])
            .collect();
        Tape {
            mic,
            reference,
            hz: HZ,
        }
    }

    #[test]
    fn finds_the_delay_under_a_guitar() {
        for delay in [0, 480, 2400, 6000] {
            let path = measure_path(&tape(delay, 1.0, 0.1), PLAYING_CLARITY).unwrap();
            assert!((path.delay.0 * HZ - delay as f64).abs() <= 1.0, "{path:?}");
        }
    }

    #[test]
    fn headphones_are_not_mistaken_for_speakers() {
        assert_eq!(measure_path(&tape(2400, 0.0, 0.1), PLAYING_CLARITY), None);
        let mut silent = tape(2400, 1.0, 0.1);
        silent.reference.fill(0.0);
        assert_eq!(measure_path(&silent, PLAYING_CLARITY), None);
        assert_eq!(measure_path(&Tape::default(), PLAYING_CLARITY), None);
    }

    #[test]
    fn subtracts_drums_twice_as_loud_as_the_guitar() {
        let level = |x: &[f32]| x.iter().map(|x| f64::from(x * x)).sum::<f64>().sqrt();
        let (loud, guitar) = (tape(2400, 1.0, 0.05), tape(2400, 0.0, 0.05));
        let path = measure_path(&loud, PLAYING_CLARITY).unwrap();
        let mut canceller = Canceller::new(&path, HZ);
        let rest: Vec<f32> = loud
            .mic
            .iter()
            .zip(&loud.reference)
            .zip(&guitar.mic)
            .map(|((&x, &r), &g)| canceller.push(x, r).0 - g)
            .collect();
        let drums: Vec<f32> = loud
            .mic
            .iter()
            .zip(&guitar.mic)
            .map(|(x, g)| x - g)
            .collect();
        let left = level(&rest[30_000..]) / level(&drums[30_000..]);
        assert!(left < 0.1, "осталось {left}");
    }
}
