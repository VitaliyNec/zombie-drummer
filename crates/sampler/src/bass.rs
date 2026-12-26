//! Щипок басовой струны. Яркие обертоны затухают раньше основного тона.
//! Таблицы создаются до запуска звукового потока.
use std::f64::consts::TAU;
use zd_core::bass::Note;

const SIZE: usize = 4096;

#[derive(Clone, Copy)]
struct StringVoice {
    at: u64,
    end: u64,
    period: f64,
    velocity: f32,
}

pub(super) struct Bass {
    rate: f64,
    voices: [Option<StringVoice>; 4],
    wave: Vec<[f32; 2]>,
    gain: f32,
    target: f32,
    slew: f32,
}

impl Bass {
    pub fn new(rate: f64) -> Self {
        let wave = (0..SIZE)
            .map(|i| {
                let phase = TAU * i as f64 / SIZE as f64;
                let body = phase.sin() + 0.57 * (2.0 * phase).sin() + 0.24 * (3.0 * phase).sin();
                let edge: f64 = (4..=22)
                    .map(|h| {
                        let n = f64::from(h);
                        (phase * n).sin() * (n * 0.63).sin() / n
                    })
                    .sum();
                [body as f32, edge as f32]
            })
            .collect();
        Self {
            rate,
            voices: [None; 4],
            wave,
            gain: 0.0,
            target: 0.0,
            slew: (1.0 - (-1.0 / (rate * 0.006)).exp()) as f32,
        }
    }

    pub fn set_gain(&mut self, gain: f32) {
        self.target = gain.clamp(0.0, 1.2);
    }

    pub fn silence(&mut self) {
        self.voices.fill(None);
    }

    pub fn queue(&mut self, at: u64, note: Note) {
        let hz = 440.0 * 2.0_f64.powf((f64::from(note.midi) - 69.0) / 12.0);
        for voice in self.voices.iter_mut().flatten() {
            voice.end = voice.end.min(at);
        }
        if let Some(slot) = self.voices.iter_mut().min_by_key(|v| v.map(|s| s.at)) {
            *slot = Some(StringVoice {
                at,
                end: at.saturating_add((note.length.0 * self.rate) as u64),
                period: self.rate / hz,
                velocity: note.velocity,
            });
        }
    }

    pub fn sample(&mut self, now: u64) -> f32 {
        self.gain += (self.target - self.gain) * self.slew;
        if self.target == 0.0 && self.gain < 1e-5 {
            self.gain = 0.0;
            self.silence();
            return 0.0;
        }
        let mut out = 0.0;
        for slot in &mut self.voices {
            let Some(v) = *slot else { continue };
            if now >= v.end {
                *slot = None;
                continue;
            }
            if now < v.at {
                continue;
            }
            let age = (now - v.at) as f64;
            let t = age / self.rate;
            let attack = (t / 0.003).min(1.0);
            let release = ((v.end - now) as f64 / (0.045 * self.rate)).min(1.0);
            let phase = age / v.period;
            let idx = (phase.fract() * SIZE as f64) as usize;
            let [body, edge] = self.wave[idx];
            let tone = body + edge * (-t / 0.055).exp() as f32;
            out += tone * v.velocity * (attack * release * (-t / 0.62).exp()) as f32;
        }
        out * self.gain * 0.34
    }
}
