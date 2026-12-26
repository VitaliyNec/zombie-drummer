//! Фильтры второго порядка с коэффициентами Web Audio.

use std::f64::consts::PI;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Self {
            b: b.map(|x| x / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    /// Срез низа. Подъём у частоты среза 1 дБ: значение Web Audio по умолчанию.
    pub fn highpass(hz: f64, rate: f64) -> Self {
        let w = 2.0 * PI * hz / rate;
        let alpha = w.sin() / (2.0 * 10_f64.powf(1.0 / 20.0));
        let c = w.cos();
        Self::new(
            [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0],
            [1.0 + alpha, -2.0 * c, 1.0 - alpha],
        )
    }

    /// Подъём или провал вокруг частоты.
    pub fn peaking(hz: f64, db: f64, q: f64, rate: f64) -> Self {
        // Выше половины частоты дискретизации фильтру делать нечего
        let w = 2.0 * PI * (hz / rate).min(0.499);
        let gain = 10_f64.powf(db / 40.0);
        let alpha = w.sin() / (2.0 * q);
        let c = w.cos();
        Self::new(
            [1.0 + alpha * gain, -2.0 * c, 1.0 - alpha * gain],
            [1.0 + alpha / gain, -2.0 * c, 1.0 - alpha / gain],
        )
    }

    pub fn process(&mut self, samples: &mut [f32]) {
        for s in samples {
            let x = f64::from(*s);
            let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
                - self.a[0] * self.y[0]
                - self.a[1] * self.y[1];
            self.x = [x, self.x[0]];
            self.y = [y, self.y[0]];
            *s = y as f32;
        }
        // Затухший хвост обнуляем: числа у самого нуля процессор считает в разы медленнее
        if self.y.iter().chain(&self.x).all(|v| v.abs() < 1e-15) {
            self.x = [0.0; 2];
            self.y = [0.0; 2];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain_db(mut filter: Biquad, hz: f64) -> f64 {
        let mut tone: Vec<f32> = (0..48_000)
            .map(|i| (2.0 * PI * hz * f64::from(i) / 48_000.0).sin() as f32)
            .collect();
        filter.process(&mut tone);
        let peak = tone[24_000..].iter().fold(0.0_f32, |a, x| a.max(x.abs()));
        20.0 * f64::from(peak).log10()
    }

    #[test]
    fn filters_do_what_they_say() {
        let tom = Biquad::peaking(3800.0, 8.0, 0.8, 48_000.0);
        assert!((gain_db(tom, 3800.0) - 8.0).abs() < 0.05);
        assert!(gain_db(tom, 50.0).abs() < 0.1);
        let low_cut = Biquad::highpass(380.0, 48_000.0);
        assert!((gain_db(low_cut, 380.0) - 1.0).abs() < 0.05);
        assert!(gain_db(low_cut, 38.0) < -35.0);
    }
}
