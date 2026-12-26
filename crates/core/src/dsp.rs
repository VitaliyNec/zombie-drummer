//! Прореживание и спектр. Числа хранятся как `f32`, считаются в `f64`: так же, как в JS.

use std::f64::consts::PI;
use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};

use crate::time::SampleRate;

/// Последние `n` отсчётов одним куском. Каждый отсчёт пишется дважды, поэтому стыка нет.
pub(crate) struct History {
    data: Vec<f32>,
    len: usize,
    head: usize,
}

impl History {
    pub fn new(len: usize) -> Self {
        Self {
            data: vec![0.0; len * 2],
            len,
            head: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn push(&mut self, x: f32) {
        self.data[self.head] = x;
        self.data[self.head + self.len] = x;
        self.head = (self.head + 1) % self.len;
    }

    /// Последние `n` отсчётов, от старого к новому.
    pub fn last(&self, n: usize) -> &[f32] {
        &self.data[self.head + self.len - n..self.head + self.len]
    }
}

/// Прореживание примерно до 12 кГц: гитаре выше не нужно, а вычитать барабаны так дешевле.
pub(crate) struct Decimator {
    step: usize,
    fir: Vec<f32>,
    history: History,
    phase: usize,
}

impl Decimator {
    pub fn new(rate: SampleRate) -> Self {
        let step = ((rate.hz() / 12_000.0).round() as usize).max(1);
        let taps = step * 12 + 1;
        let cutoff = 0.42 / step as f64;
        let mut fir: Vec<f32> = (0..taps)
            .map(|i| {
                let x = i as f64 - (taps - 1) as f64 / 2.0;
                let sinc = if x == 0.0 {
                    2.0 * cutoff
                } else {
                    (2.0 * PI * cutoff * x).sin() / (PI * x)
                };
                let hamming = 0.54 - 0.46 * (2.0 * PI * i as f64 / (taps - 1) as f64).cos();
                (sinc * hamming) as f32
            })
            .collect();
        let sum: f64 = fir.iter().map(|&x| f64::from(x)).sum();
        fir.iter_mut()
            .for_each(|x| *x = (f64::from(*x) / sum) as f32);
        Self {
            step,
            fir,
            history: History::new(taps),
            phase: 0,
        }
    }

    /// Частота после прореживания, Гц.
    pub fn output_hz(&self, rate: SampleRate) -> f64 {
        rate.hz() / self.step as f64
    }

    /// Новый отсчёт, если он пришёлся на этот вход.
    pub fn push(&mut self, x: f32) -> Option<f32> {
        self.history.push(x);
        self.phase = (self.phase + 1) % self.step;
        (self.phase == 0).then(|| {
            self.fir
                .iter()
                .zip(self.history.last(self.fir.len()))
                .map(|(&a, &b)| f64::from(a) * f64::from(b))
                .sum::<f64>() as f32
        })
    }
}

/// Амплитудный спектр с окном Ханна.
pub(crate) struct Spectrum {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    input: Vec<f32>,
    output: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    magnitudes: Vec<f32>,
}

impl Spectrum {
    pub fn new(n: usize) -> Self {
        let fft = RealFftPlanner::new().plan_fft_forward(n);
        Self {
            window: (0..n)
                .map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos()) as f32)
                .collect(),
            input: fft.make_input_vec(),
            output: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            magnitudes: vec![0.0; n / 2],
            fft,
        }
    }

    /// Амплитуды `n / 2` частот по последним `n` отсчётам.
    pub fn of(&mut self, history: &History) -> &[f32] {
        let recent = history.last(self.window.len());
        for ((to, x), w) in self.input.iter_mut().zip(recent).zip(&self.window) {
            *to = x * w;
        }
        // Ошибка здесь значит только «не та длина буфера», а длины заданы в `new`
        let done =
            self.fft
                .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch);
        debug_assert!(done.is_ok());
        let scale = 4.0 / self.window.len() as f32;
        for (to, bin) in self.magnitudes.iter_mut().zip(&self.output) {
            *to = bin.norm() * scale;
        }
        &self.magnitudes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectrum_finds_a_tone() {
        let mut history = History::new(2048);
        for i in 0..5000 {
            history.push((2.0 * PI * 40.0 * f64::from(i) / 2048.0).sin() as f32);
        }
        let mut spectrum = Spectrum::new(2048);
        let m = spectrum.of(&history);
        let top = (0..m.len()).max_by(|&a, &b| m[a].total_cmp(&m[b])).unwrap();
        // Окно Ханна вдвое ослабляет тон, множитель 4 / n это возвращает
        assert_eq!(top, 40);
        assert!((m[40] - 1.0).abs() < 1e-3);
    }

    #[test]
    fn decimator_keeps_level_and_drops_high_tones() {
        let rate = SampleRate::new(48_000).unwrap();
        let level = |hz: f64| {
            let mut d = Decimator::new(rate);
            assert_eq!(d.output_hz(rate), 12_000.0);
            let out: Vec<f32> = (0..48_000)
                .filter_map(|i| d.push((2.0 * PI * hz * f64::from(i) / 48_000.0).sin() as f32))
                .collect();
            assert_eq!(out.len(), 12_000);
            out[100..].iter().fold(0.0_f32, |a, x| a.max(x.abs()))
        };
        assert!((level(440.0) - 1.0).abs() < 0.01);
        assert!(level(9_000.0) < 0.01);
    }
}
