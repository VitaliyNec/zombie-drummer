//! Синтетическая гитара: перенос `reference/tests/guitar.js`, голос Карплуса–Стронга.
//! Случайные числа те же, поэтому запись совпадает с JS и цифры можно сравнивать.

use zd_core::time::{CyclePos, Instant, SampleRate};

/// Струны Em, C, G, D/F# как ноты MIDI.
const CHORDS: [&[i32]; 4] = [
    &[40, 47, 52, 55, 59, 64],
    &[48, 52, 55, 60, 64],
    &[43, 47, 50, 55, 59, 67],
    &[42, 50, 57, 62, 66],
];
/// Бой «zombie»: доля такта и сила.
pub const STRUM: [(f64, f64); 9] = [
    (0.0, 1.0),
    (1.0, 0.8),
    (1.5, 0.6),
    (2.0, 0.85),
    (2.25, 0.35),
    (2.5, 0.6),
    (3.0, 0.8),
    (3.5, 0.6),
    (3.75, 0.45),
];
const JITTER: f64 = 0.008;
const DROP: f64 = 0.05;
const NOISE: f64 = 0.002;
const GAIN: f64 = 0.3;
/// Тишина перед первой долей, секунды.
const LEAD: f64 = 1.0;

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(self.0) / 2_f64.powi(32)
    }

    // 6,283 вместо 2π: как в JS, иначе запись будет другой
    #[allow(clippy::approx_constant)]
    fn gauss(&mut self) -> f64 {
        let radius = (-2.0 * (self.next() + 1e-9).min(1.0).ln()).sqrt();
        radius * (6.283 * self.next()).cos()
    }
}

pub struct Take {
    pub audio: Vec<f32>,
    /// Время каждой доли и её место в круге; у конца записи места нет.
    pub beats: Vec<(Instant, Option<CyclePos>)>,
    /// Когда рука ударила по струнам и насколько сильно.
    pub strums: Vec<(Instant, f64)>,
}

struct Strum {
    at: f64,
    level: f64,
    chord: usize,
    down: bool,
}

/// `transpose`: каподастр или пониженный строй, полутоны.
pub fn play(rate: SampleRate, bpm: f64, cycles: usize, transpose: i32) -> Take {
    play_with_tempo(rate, |_| bpm, cycles, transpose)
}

pub fn play_with_tempo(
    rate: SampleRate,
    tempo: impl Fn(usize) -> f64,
    cycles: usize,
    transpose: i32,
) -> Take {
    let hz = rate.hz();
    let mut rng = Rng(1);
    let beats = cycles * 16;
    let mut times = vec![LEAD];
    for i in 0..=beats + 2 {
        let bpm = tempo(i);
        // Восемь шагов на долю, как в JS: там темп может меняться внутри доли
        let end = (0..8).fold(times[i], |t, _| t + 60.0 / bpm / 8.0);
        times.push(end);
    }

    let mut strums = Vec::new();
    for i in 0..beats {
        for (q, level) in STRUM {
            let within = q - (i % 4) as f64;
            if !(0.0..1.0).contains(&within) || (q > 0.0 && rng.next() < DROP) {
                continue;
            }
            let late = if i > 0 || within > 0.0 {
                rng.gauss() * JITTER
            } else {
                0.0
            };
            strums.push(Strum {
                at: times[i] + (times[i + 1] - times[i]) * within + late,
                level: level * (0.85 + 0.3 * rng.next()),
                chord: i / 4 % 4,
                down: within == 0.0,
            });
        }
    }

    let mut audio = vec![0.0_f32; ((times[beats] + 1.0) * hz).ceil() as usize];
    for (i, strum) in strums.iter().enumerate() {
        let next = strums.get(i + 1).map_or(strum.at + 3.0, |s| s.at) + 0.04;
        let mut strings = CHORDS[strum.chord].to_vec();
        if !strum.down {
            strings.reverse();
            strings.truncate(4);
        }
        for (s, note) in strings.into_iter().enumerate() {
            let start = ((strum.at + s as f64 * 0.004) * hz).floor() as usize;
            let len = (audio.len().saturating_sub(start)).min(((next - strum.at) * hz) as usize);
            let sound = pluck(hz, note + transpose, len, &mut rng);
            for (k, (to, x)) in audio[start..start + len].iter_mut().zip(sound).enumerate() {
                let fade = ((len - k) as f64 / 900.0).min(1.0);
                *to = (f64::from(*to) + f64::from(x) * strum.level * 0.3 * fade) as f32;
            }
        }
    }
    for x in &mut audio {
        *x = (f64::from(*x) * GAIN * 2.0 + rng.gauss() * NOISE) as f32;
    }
    let beats = (0..=beats)
        .map(|i| {
            let at = (i < beats).then_some(CyclePos((i % 16) as f64));
            (Instant(times[i]), at)
        })
        .collect();
    let strums = strums.iter().map(|s| (Instant(s.at), s.level)).collect();
    Take {
        audio,
        beats,
        strums,
    }
}

/// Струна Карплуса–Стронга.
fn pluck(hz: f64, note: i32, len: usize, rng: &mut Rng) -> Vec<f32> {
    let period = hz / (440.0 * 2_f64.powf(f64::from(note - 69) / 12.0));
    let n = period.floor() as usize;
    let fraction = period - period.floor();
    let mut out = vec![0.0_f32; len];
    let mut noise = 0.0;
    for i in 0..len {
        out[i] = if i <= n {
            noise += 0.55 * ((rng.next() * 2.0 - 1.0) - noise);
            noise as f32
        } else {
            let at = |back: usize| (i >= n + back).then(|| f64::from(out[i - n - back]));
            let (a, b, c) = (at(0), at(1), at(2));
            let (a, b, c) = (a.unwrap_or(0.0), b.unwrap_or(0.0), c.unwrap_or(0.0));
            (0.997 * 0.5 * ((1.0 - fraction) * (a + b) + fraction * (b + c))) as f32
        };
    }
    out
}
