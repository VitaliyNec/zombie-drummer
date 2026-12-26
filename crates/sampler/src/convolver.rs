//! Свёртка с длинным откликом по частям: спектр каждой части считается один раз.

use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

pub struct Convolver {
    block: usize,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
    /// Спектры частей отклика подряд.
    response: Vec<Complex<f32>>,
    /// Спектры последних блоков входа по кругу.
    history: Vec<Complex<f32>>,
    newest: usize,
    parts: usize,
    /// Прошлый и текущий блоки входа.
    input: Vec<f32>,
    output: Vec<f32>,
    filled: usize,
    // Рабочие буферы
    time: Vec<f32>,
    sum: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
}

impl Convolver {
    /// Звук выходит на `block` отсчётов позже, чем при обычной свёртке. `block`: степень двойки.
    pub fn new(response: &[f32], block: usize) -> Self {
        let mut planner = RealFftPlanner::new();
        let forward = planner.plan_fft_forward(2 * block);
        let inverse = planner.plan_fft_inverse(2 * block);
        let bins = block + 1;
        let parts = response.len().div_ceil(block).max(1);
        let scratch = forward.get_scratch_len().max(inverse.get_scratch_len());
        let mut out = Self {
            block,
            response: Vec::with_capacity(parts * bins),
            history: vec![Complex::default(); parts * bins],
            newest: 0,
            parts,
            input: vec![0.0; 2 * block],
            output: vec![0.0; block],
            filled: 0,
            time: vec![0.0; 2 * block],
            sum: vec![Complex::default(); bins],
            scratch: vec![Complex::default(); scratch],
            forward,
            inverse,
        };
        for part in 0..parts {
            let tail = &response[(part * block).min(response.len())..];
            let part = &tail[..tail.len().min(block)];
            out.time.fill(0.0);
            out.time[..part.len()].copy_from_slice(part);
            let mut spectrum = vec![Complex::default(); bins];
            let done =
                out.forward
                    .process_with_scratch(&mut out.time, &mut spectrum, &mut out.scratch);
            debug_assert!(done.is_ok());
            out.response.extend(spectrum);
        }
        out
    }

    /// Заменяет вход результатом.
    pub fn process(&mut self, samples: &mut [f32]) {
        for x in samples {
            let input = std::mem::replace(x, self.output[self.filled]);
            self.input[self.block + self.filled] = input;
            self.filled += 1;
            if self.filled == self.block {
                self.filled = 0;
                self.convolve();
            }
        }
    }

    fn convolve(&mut self) {
        let bins = self.block + 1;
        self.newest = (self.newest + self.parts - 1) % self.parts;
        self.time.copy_from_slice(&self.input);
        self.input.copy_within(self.block.., 0);
        let slot = self.newest * bins;
        // Длины заданы в `new`, поэтому ошибок здесь не бывает
        let done = self.forward.process_with_scratch(
            &mut self.time,
            &mut self.history[slot..slot + bins],
            &mut self.scratch,
        );
        debug_assert!(done.is_ok());
        self.sum.fill(Complex::default());
        let newer = self.history[slot..].chunks_exact(bins);
        let older = self.history[..slot].chunks_exact(bins);
        for (x, h) in newer.chain(older).zip(self.response.chunks_exact(bins)) {
            for ((sum, x), h) in self.sum.iter_mut().zip(x).zip(h) {
                *sum += x * h;
            }
        }
        // Мнимые части у краёв спектра вещественного сигнала равны нулю, округление их портит
        self.sum[0].im = 0.0;
        self.sum[self.block].im = 0.0;
        let done =
            self.inverse
                .process_with_scratch(&mut self.sum, &mut self.time, &mut self.scratch);
        debug_assert!(done.is_ok());
        let scale = 1.0 / (2 * self.block) as f32;
        for (to, x) in self.output.iter_mut().zip(&self.time[self.block..]) {
            *to = x * scale;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_plain_convolution() {
        let noise = |seed: u32, n: usize| -> Vec<f32> {
            let mut x = seed;
            (0..n)
                .map(|_| {
                    x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    x as f32 / 2_f32.powi(31) - 1.0
                })
                .collect()
        };
        let (sound, response) = (noise(1, 2000), noise(2, 700));
        let mut fast = sound.clone();
        fast.resize(2064, 0.0);
        let mut convolver = Convolver::new(&response, 64);
        for chunk in fast.chunks_mut(37) {
            convolver.process(chunk);
        }
        for n in 0..2000 {
            let plain: f32 = (0..=n.min(699)).map(|k| response[k] * sound[n - k]).sum();
            assert!(
                (fast[n + 64] - plain).abs() < 1e-3,
                "{n}: {} {plain}",
                fast[n + 64]
            );
        }
    }
}
