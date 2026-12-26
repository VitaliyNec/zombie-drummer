//! Небольшая живая комната: ранние отражения и плотный хвост.

use crate::convolver::Convolver;
use crate::voices::Rng;

/// Время первого отражения. До него отклик пуст, и свёртка успевает посчитать блок без задержки.
const FIRST: f64 = 0.0061;
/// Отражения: время, сила.
const REFLECTIONS: [(f64, f64); 5] = [
    (FIRST, 0.5),
    (0.0097, 0.4),
    (0.0143, 0.45),
    (0.0212, 0.3),
    (0.0307, 0.22),
];

pub(crate) struct Room {
    channels: [Convolver; 2],
}

impl Room {
    pub fn new(rate: f64, rng: &mut Rng) -> Self {
        let mut impulse = [0, 1].map(|channel| response(rate, channel, rng));
        let scale = normalization(&impulse, rate);
        impulse.iter_mut().flatten().for_each(|x| *x *= scale);
        let first = (rate * FIRST).round() as usize;
        let block = 1 << first.ilog2();
        Self {
            // Пустое начало отклика ровно закрывает задержку свёртки
            channels: impulse.map(|x| Convolver::new(&x[block..], block)),
        }
    }

    pub fn process(&mut self, channel: usize, samples: &mut [f32]) {
        self.channels[channel].process(samples);
    }
}

fn response(rate: f64, channel: usize, rng: &mut Rng) -> Vec<f32> {
    let mut low = 0.0;
    let mut out: Vec<f32> = (0..(rate * 0.9).ceil() as usize)
        .map(|i| {
            let t = i as f64 / rate;
            let x = rng.next() * 2.0 - 1.0;
            // Верх гаснет раньше низа
            low += (0.12 + 0.6 * (-t / 0.16).exp()) * (x - low);
            let tail = 0.7 * (-t / 0.07).exp() + 0.3 * (-t / 0.22).exp();
            if t < 0.011 { 0.0 } else { (low * tail) as f32 }
        })
        .collect();
    for (t, gain) in REFLECTIONS {
        out[(rate * (t + channel as f64 * 0.0013)).round() as usize] += gain as f32;
    }
    out
}

/// Громкость отклика приводится так же, как это делает `ConvolverNode`.
fn normalization(impulse: &[Vec<f32>; 2], rate: f64) -> f32 {
    let energy: f64 = impulse
        .iter()
        .flatten()
        .map(|&x| f64::from(x).powi(2))
        .sum();
    let count: usize = impulse.iter().map(Vec::len).sum();
    let power = (energy / count as f64).sqrt().max(0.000_125);
    (0.00125 / power * 44_100.0 / rate) as f32
}
