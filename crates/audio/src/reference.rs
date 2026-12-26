//! Копия выхода, пересчитанная в часы микрофона.
//!
//! Чтобы вычесть барабаны из микрофона, обе дорожки должны идти по одним часам. Для каждого блока
//! микрофона известно, какому месту выхода он соответствует; `rubato` читает копию с этого места,
//! а коэффициент каждый раз подбирается так, чтобы к концу блока снова попасть точно.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Adjustable, Async, FixedAsync, Resampler, Resizable, SincInterpolationParameters,
    SincInterpolationType, WindowFunction,
};
use zd_core::time::SampleRate;

/// Длина фильтра передискретизации, отсчёты.
const TAPS: usize = 64;
/// Сколько последних секунд выхода хранится.
const KEEP: f64 = 3.0;
const LONGEST_BLOCK: usize = 4096;
/// Разошлись сильнее: был пропуск, читаем заново.
const DRIFTED: f64 = 4.0;
/// Коэффициент может отойти от номинального не больше чем во столько раз.
const RATIO_RANGE: f64 = 1.05;

pub struct Reference {
    /// Копия выхода по кругу: отсчёт `k` лежит в ячейке `k % len`.
    ring: Vec<f32>,
    written: u64,
    resampler: Async<f32>,
    /// Место выхода, прочитанное последним. `None`: читать ещё не начинали или был разрыв.
    last: Option<f64>,
    /// Следующий отсчёт копии, который нужно отдать `rubato`.
    fed: i64,
    chunk: Vec<f32>,
}

impl Reference {
    /// `None`, если такие частоты `rubato` не принимает.
    pub fn new(output: SampleRate, mic: SampleRate) -> Option<Self> {
        let parameters = SincInterpolationParameters {
            sinc_len: TAPS,
            f_cutoff: None,
            oversampling_factor: 256,
            interpolation: SincInterpolationType::Linear,
            window: WindowFunction::BlackmanHarris2,
        };
        let resampler = Async::new_sinc(
            mic.hz() / output.hz(),
            RATIO_RANGE,
            &parameters,
            LONGEST_BLOCK,
            1,
            FixedAsync::Output,
        );
        Some(Self {
            ring: vec![0.0; (output.hz() * KEEP) as usize],
            written: 0,
            resampler: resampler.ok()?,
            last: None,
            fed: 0,
            chunk: Vec::new(),
        })
    }

    /// Дописывает то, что отдали звуковой карте.
    pub fn push(&mut self, samples: impl IntoIterator<Item = f32>) {
        let len = self.ring.len() as u64;
        for x in samples {
            self.ring[(self.written % len) as usize] = x;
            self.written += 1;
        }
    }

    /// Сколько отсчётов выхода уже отдано карте.
    pub fn written(&self) -> u64 {
        self.written
    }

    /// Сколько отсчётов выхода нужно, чтобы прочитать блок, который кончается в месте `end`.
    pub fn needed(end: f64) -> u64 {
        (end.max(0.0)) as u64 + TAPS as u64
    }

    /// Заполняет `out` копией выхода: последний отсчёт блока приходится на место `end`.
    /// `step`: сколько отсчётов выхода проходит за один отсчёт микрофона.
    /// Чего в копии нет, то считается тишиной.
    pub fn read(&mut self, end: f64, step: f64, out: &mut [f32]) {
        let total = out.len();
        let mut done = 0;
        for part in out.chunks_mut(LONGEST_BLOCK) {
            done += part.len();
            if self
                .read_part(end - step * (total - done) as f64, step, part)
                .is_none()
            {
                part.fill(0.0);
                self.last = None;
            }
        }
    }

    fn read_part(&mut self, end: f64, step: f64, out: &mut [f32]) -> Option<()> {
        let start = end - step * out.len() as f64;
        let last = match self.last.filter(|last| (last - start).abs() < DRIFTED) {
            Some(last) => last,
            None => self.seek(start, step)?,
        };
        // Небольшая ошибка места выправляется к концу блока
        let step = (end - last) / out.len() as f64;
        self.resample(step, out)?;
        self.last = Some(end);
        Some(())
    }

    /// Встаёт так, чтобы последним прочитанным оказалось место `at` с точностью до полуотсчёта.
    fn seek(&mut self, at: f64, step: f64) -> Option<f64> {
        // Фильтр заполняется настоящим звуком, а не тишиной: первые отсчёты читаем впустую
        let mut warm_up = [0.0; TAPS];
        let half = (TAPS / 2) as f64;
        let from = (at - step * TAPS as f64 + half).round();
        self.resampler.reset();
        self.fed = from as i64;
        self.resample(step, &mut warm_up)?;
        // После сброса `rubato` стоит на полфильтра раньше первого отданного отсчёта
        Some(from - half + step * TAPS as f64)
    }

    fn resample(&mut self, step: f64, out: &mut [f32]) -> Option<()> {
        self.resampler.set_chunk_size(out.len()).ok()?;
        self.resampler.set_resample_ratio(1.0 / step, false).ok()?;
        let count = self.resampler.input_frames_next();
        let oldest = self.written.saturating_sub(self.ring.len() as u64) as i64;
        let known = oldest..self.written as i64;
        let len = self.ring.len() as i64;
        self.chunk.clear();
        self.chunk
            .extend((self.fed..self.fed + count as i64).map(|k| {
                if known.contains(&k) {
                    self.ring[(k % len) as usize]
                } else {
                    0.0
                }
            }));
        self.fed += count as i64;
        let frames = out.len();
        let input = InterleavedSlice::new(&self.chunk, 1, count).ok()?;
        let mut output = InterleavedSlice::new_mut(out, 1, frames).ok()?;
        self.resampler
            .process_into_buffer(&input, &mut output, None)
            .ok()?;
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rate(hz: u32) -> SampleRate {
        SampleRate::new(hz).unwrap()
    }

    /// Звук выхода как функция места: несколько тонов до 5 кГц.
    fn sound(at: f64) -> f64 {
        [0.05, 0.21, 0.65]
            .map(|w| (w * at).sin() * 0.3)
            .iter()
            .sum()
    }

    /// Наибольшая ошибка чтения, если место чуть дрожит, как у настоящих часов.
    fn worst(output: u32, mic: u32, ppm: f64, wobble: f64) -> f64 {
        let mut reference = Reference::new(rate(output), rate(mic)).unwrap();
        let step = f64::from(output) / f64::from(mic) * (1.0 + ppm * 1e-6);
        let mut worst = 0.0_f64;
        let mut out = vec![0.0; 480];
        for block in 1..400_u64 {
            let shift = wobble * (block as f64 * 0.9).sin();
            let end = 1000.0 + step * (block * 480 - 1) as f64 + shift;
            while reference.written() < Reference::needed(end) {
                let k = reference.written();
                reference.push([sound(k as f64) as f32]);
            }
            reference.read(end, step, &mut out);
            if block > 2 {
                for (i, x) in out.iter().enumerate() {
                    let at = end - step * (479 - i) as f64;
                    worst = worst.max((f64::from(*x) - sound(at)).abs());
                }
            }
        }
        worst
    }

    #[test]
    fn reads_the_right_place_at_any_clock_difference() {
        for ppm in [-100.0, 0.0, 100.0] {
            for (output, mic) in [(48_000, 48_000), (44_100, 48_000), (48_000, 44_100)] {
                let error = worst(output, mic, ppm, 0.0);
                assert!(error < 0.01, "{output}→{mic}, {ppm} ppm: {error}");
            }
        }
        // Дрожание места на десятую отсчёта сглаживается, а не щёлкает
        assert!(worst(48_000, 48_000, 50.0, 0.1) < 0.1);
    }

    #[test]
    fn follows_a_jump_and_treats_the_unknown_as_silence() {
        let mut reference = Reference::new(rate(48_000), rate(48_000)).unwrap();
        reference.push((0..48_000).map(|k| sound(f64::from(k)) as f32));
        let mut out = vec![0.0; 480];
        for end in [5_000.0, 5_480.0, 20_000.5, 20_480.5] {
            reference.read(end, 1.0, &mut out);
            let error = f64::from(out[479]) - sound(end);
            assert!(error.abs() < 0.01, "{end}: {error}");
        }
        reference.read(200_000.0, 1.0, &mut out);
        assert!(out.iter().all(|x| x.abs() < 1e-6));
        let mut long = vec![0.0; 10_000];
        reference.read(30_000.0, 1.0, &mut long);
        for (i, x) in long.iter().enumerate() {
            let at = 30_000.0 - (9_999 - i) as f64;
            assert!((f64::from(*x) - sound(at)).abs() < 0.01, "{i}");
        }
    }
}
