//! Пульт: полоса у каждого инструмента, комната, общий компрессор, лимитер.

use zd_core::echo::sweep;
use zd_core::song::Instrument;

use crate::clicks::Clicks;
use crate::dynamics::{Compressor, Limiter, Settings};
use crate::filters::Biquad;
use crate::kit::{KitName, Kits};
use crate::room::Room;
use crate::voices::{Rng, Voices};

/// Настройка полосы: громкость, панорама, срез низа, подъёмы `(частота, дБ, добротность)`,
/// посыл в комнату.
struct Strip {
    instrument: Instrument,
    gain: f32,
    pan: f64,
    low_cut: f64,
    bells: &'static [(f64, f64, f64)],
    room: f32,
}

const TOM_BELLS: &[(f64, f64, f64)] = &[(380.0, -4.0, 1.0), (3800.0, 8.0, 0.8)];
const CRASH_BELLS: &[(f64, f64, f64)] = &[(6500.0, 6.0, 0.6)];

/// `STRIPS` из `drums.js`.
const STRIPS: [Strip; 10] = [
    Strip {
        instrument: Instrument::Kick,
        gain: 0.8,
        pan: 0.0,
        low_cut: 36.0,
        bells: &[(75.0, 1.0, 1.0), (320.0, -5.0, 1.0), (3400.0, 15.0, 0.7)],
        room: 0.07,
    },
    Strip {
        instrument: Instrument::Snare,
        gain: 0.85,
        pan: 0.08,
        low_cut: 90.0,
        bells: &[(210.0, 3.0, 1.2), (520.0, -3.0, 1.2), (5200.0, 6.0, 0.8)],
        room: 0.34,
    },
    Strip {
        instrument: Instrument::TomHigh,
        gain: 0.62,
        pan: 0.2,
        low_cut: 75.0,
        bells: TOM_BELLS,
        room: 0.3,
    },
    Strip {
        instrument: Instrument::TomLow,
        gain: 0.62,
        pan: -0.15,
        low_cut: 75.0,
        bells: TOM_BELLS,
        room: 0.3,
    },
    Strip {
        instrument: Instrument::FloorTom,
        gain: 0.62,
        pan: -0.45,
        low_cut: 55.0,
        bells: TOM_BELLS,
        room: 0.3,
    },
    Strip {
        instrument: Instrument::HatClosed,
        gain: 0.56,
        pan: 0.38,
        low_cut: 380.0,
        bells: &[(9000.0, 2.0, 0.7)],
        room: 0.08,
    },
    Strip {
        instrument: Instrument::HatOpen,
        gain: 0.48,
        pan: 0.38,
        low_cut: 320.0,
        bells: &[(7000.0, 3.0, 0.7)],
        room: 0.14,
    },
    Strip {
        instrument: Instrument::Crash,
        gain: 0.5,
        pan: 0.45,
        low_cut: 420.0,
        bells: CRASH_BELLS,
        room: 0.2,
    },
    Strip {
        instrument: Instrument::CrashTwo,
        gain: 0.5,
        pan: -0.5,
        low_cut: 420.0,
        bells: CRASH_BELLS,
        room: 0.2,
    },
    Strip {
        instrument: Instrument::Ride,
        gain: 0.4,
        pan: -0.55,
        low_cut: 300.0,
        bells: &[(6000.0, 3.0, 0.7)],
        room: 0.14,
    },
];

const BUS: Settings = Settings {
    threshold_db: -16.0,
    knee_db: 8.0,
    ratio: 3.2,
    attack: 0.018,
    release: 0.12,
};
const BUS_LIMIT: Settings = Settings {
    threshold_db: -3.0,
    knee_db: 0.0,
    ratio: 20.0,
    attack: 0.001,
    release: 0.06,
};
/// Громкость комнаты в миксе.
const WET: f32 = 0.55;
/// Чуть ниже -1 дБFS.
const CEILING: f32 = 0.89;
/// Звук считается такими кусками, как в Web Audio.
const QUANTUM: usize = 128;

/// Ручка громкости 0..100 в усиление. Кривая та же, что в JS-версии.
pub fn volume_gain(percent: f32) -> f32 {
    (percent.clamp(0.0, 100.0) / 100.0).powf(1.6) * 1.2
}

struct Channel {
    settings: &'static Strip,
    filters: [Option<Biquad>; 4],
    pan: [f32; 2],
}

/// Установка целиком. [`Sampler::render`] не выделяет память.
pub struct Sampler {
    voices: Voices,
    rng: Rng,
    kit: KitName,
    channels: Vec<Channel>,
    room: Room,
    bus: Compressor,
    bus_limit: Compressor,
    limiter: Limiter,
    volume: f32,
    volume_target: f32,
    volume_step: f32,
    mono: bool,
    /// Свист саундчека: идёт поверх барабанов, мимо обработки.
    sweep: Vec<f32>,
    sweep_at: Option<u64>,
    /// Метроном: тоже мимо обработки.
    clicks: Clicks,
    bass: crate::bass::Bass,
    /// Готовый кусок звука и сколько из него уже отдано.
    ready: [[f32; 2]; QUANTUM],
    taken: usize,
    /// Отсчёт выхода, с которого начнётся следующий кусок.
    next: u64,
    latency: u64,
}

impl Sampler {
    pub fn new(kits: Kits, kit: KitName, volume: f32, seed: u32) -> Self {
        let kits_rate = kits.rate;
        let rate = kits_rate.hz();
        let mut rng = Rng::new(seed);
        let room = Room::new(rate, &mut rng);
        let bus = Compressor::new(BUS, rate as f32);
        let bus_limit = Compressor::new(BUS_LIMIT, rate as f32);
        let limiter = Limiter::new(CEILING, rate as f32);
        let channels = STRIPS
            .iter()
            .map(|settings| {
                let mut filters = [None; 4];
                filters[0] = Some(Biquad::highpass(settings.low_cut, rate));
                for (slot, &(hz, db, q)) in filters[1..].iter_mut().zip(settings.bells) {
                    *slot = Some(Biquad::peaking(hz, db, q, rate));
                }
                let angle = (settings.pan + 1.0) / 2.0 * std::f64::consts::FRAC_PI_2;
                Channel {
                    settings,
                    filters,
                    pan: [angle.cos() as f32, angle.sin() as f32],
                }
            })
            .collect();
        Self {
            latency: (bus.latency() + bus_limit.latency() + limiter.latency()) as u64,
            voices: Voices::new(kits),
            rng,
            kit,
            channels,
            room,
            bus,
            bus_limit,
            limiter,
            volume,
            volume_target: volume,
            volume_step: 1.0 - (-1.0 / (0.02 * rate as f32)).exp(),
            mono: false,
            sweep: sweep(kits_rate),
            sweep_at: None,
            clicks: Clicks::new(rate),
            bass: crate::bass::Bass::new(rate),
            ready: [[0.0; 2]; QUANTUM],
            taken: QUANTUM,
            next: 0,
        }
    }

    /// Назначает удар: сэмпл начнётся ровно на отсчёте выхода `at`.
    ///
    /// Компрессоры и лимитер смотрят вперёд, и их задержка здесь уже учтена. Поэтому удар нужно
    /// назначить хотя бы на [`Sampler::latency`] отсчётов заранее, иначе он прозвучит позже.
    pub fn hit(&mut self, instrument: Instrument, velocity: f32, at: u64) {
        // Живой человек не бьёт дважды одинаково
        let velocity = velocity * (0.95 + self.rng.next() as f32 * 0.1);
        let start = at.saturating_sub(self.latency).max(self.next);
        self.voices
            .start(instrument, velocity, start, self.kit, &mut self.rng);
    }

    /// На сколько отсчётов вперёд нужно назначать удары.
    pub fn latency(&self) -> u64 {
        self.latency
    }

    /// Свистит для саундчека, начиная с отсчёта выхода `at`.
    pub fn play_sweep(&mut self, at: u64) {
        self.sweep_at = Some(at);
    }

    /// Щелчок метронома на отсчёте выхода `at`.
    pub fn click(&mut self, at: u64, accent: bool) {
        self.clicks.start(at, accent);
    }

    pub fn set_kit(&mut self, kit: KitName) {
        self.kit = kit;
    }

    /// Усиление из [`volume_gain`].
    pub fn set_volume(&mut self, gain: f32) {
        self.volume_target = gain;
    }

    /// Из колонок играем моно: путь до микрофона один, и барабаны вычитаются чище.
    pub fn set_bass_volume(&mut self, gain: f32) {
        self.bass.set_gain(gain);
    }

    pub fn bass_note(&mut self, at: u64, note: zd_core::bass::Note) {
        self.bass.queue(at, note);
    }

    pub fn set_mono(&mut self, mono: bool) {
        self.mono = mono;
    }

    pub fn silence(&mut self) {
        self.voices.silence(self.next);
        self.sweep_at = None;
        self.clicks.silence();
        self.bass.silence();
    }

    /// Заполняет `out`; `first`: номер его первого отсчёта от запуска выхода.
    pub fn render(&mut self, first: u64, out: &mut [[f32; 2]]) {
        let position = self.next - (QUANTUM - self.taken) as u64;
        if first != position {
            // Выход пропустил кусок: продолжаем с нужного места
            self.taken = QUANTUM;
            self.next = first;
        }
        for frame in out {
            if self.taken == QUANTUM {
                self.quantum();
                self.taken = 0;
            }
            *frame = self.ready[self.taken];
            self.taken += 1;
        }
    }

    fn quantum(&mut self) {
        let mut mix = [[0.0_f32; 2]; QUANTUM];
        let mut room = [[0.0_f32; QUANTUM]; 2];
        let mut strips = [[0.0_f32; QUANTUM]; STRIPS.len()];
        self.voices.render(self.next, &mut strips);
        for channel in &mut self.channels {
            let settings = channel.settings;
            let mut strip = strips[settings.instrument as usize];
            strip.iter_mut().for_each(|x| *x *= settings.gain);
            for filter in channel.filters.iter_mut().flatten() {
                filter.process(&mut strip);
            }
            for (i, x) in strip.into_iter().enumerate() {
                for side in 0..2 {
                    let x = x * channel.pan[side];
                    mix[i][side] += x;
                    room[side][i] += x * settings.room;
                }
            }
        }
        for (side, samples) in room.iter_mut().enumerate() {
            self.room.process(side, samples);
            for (frame, x) in mix.iter_mut().zip(samples) {
                frame[side] += *x * WET;
            }
        }
        self.bus.process(&mut mix);
        self.bus_limit.process(&mut mix);
        for (i, frame) in mix.iter_mut().enumerate() {
            self.volume += (self.volume_target - self.volume) * self.volume_step;
            if self.mono {
                *frame = [(frame[0] + frame[1]) / 2.0; 2];
            }
            let now = self.next + (i + self.limiter.latency()) as u64;
            let click = self.clicks.sample(now);
            frame.iter_mut().for_each(|y| *y += click);
            if let Some(at) = self.sweep_at {
                let x = now.checked_sub(at).and_then(|k| self.sweep.get(k as usize));
                frame.iter_mut().for_each(|y| *y += x.unwrap_or(&0.0));
            }
            let bass = self.bass.sample(now);
            frame.iter_mut().for_each(|x| *x = *x * self.volume + bass);
        }
        self.limiter.process(&mut mix);
        self.ready = mix;
        self.next += QUANTUM as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::Source;
    use zd_core::time::SampleRate;

    #[test]
    fn a_hit_starts_exactly_where_asked() {
        // На 44,1 кГц сэмпл звучит как записан, и его первый отсчёт виден на выходе
        let kits = Kits::load(SampleRate::new(44_100).unwrap()).unwrap();
        for instrument in STRIPS.map(|s| s.instrument) {
            for (at, block) in [(3000, 441), (3001, 441), (4095, 37), (5000, 1024)] {
                let mut sampler = Sampler::new(kits.clone(), KitName::Zeppelin, 1.0, 3);
                sampler.hit(instrument, 0.9, at);
                let (source, speed) = Source::of(instrument);
                let layer = sampler.voices.layer(source).unwrap();
                let sample = &kits.get(KitName::Zeppelin).sample(source, layer).data;
                // Перед ударом в самом файле может быть немного тишины
                let silence = sample.iter().position(|x| *x != 0.0).unwrap() as f64 / speed;
                let mut out = vec![[0.0; 2]; 8000];
                let mut first = 0;
                for part in out.chunks_mut(block) {
                    sampler.render(first, part);
                    first += part.len() as u64;
                }
                let start = out.iter().position(|x| *x != [0.0; 2]).unwrap() as f64;
                let late = start - at as f64 - silence;
                // Кривая между отсчётами начинается на отсчёт раньше
                assert!((-2.0..=1.0).contains(&late), "{instrument:?}: {late}");
                if silence == 0.0 {
                    assert_eq!(late, 0.0, "{instrument:?}");
                }
            }
        }
    }
}
