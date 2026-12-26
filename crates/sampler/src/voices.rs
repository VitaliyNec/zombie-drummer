//! Звучащие сэмплы: точный старт, высота, глушение открытого хэта.

use zd_core::song::Instrument;

use crate::kit::{KitName, Kits, LAYERS, Source};

/// Случайные числа как в тестах JS-версии. Для разброса ударов этого хватает.
pub(crate) struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Self(seed)
    }

    /// Число `0..1`.
    pub fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(self.0) / 2_f64.powi(32)
    }
}

/// Затухание, которое началось в заданный отсчёт.
#[derive(Clone, Copy, Debug)]
struct Fade {
    from: u64,
    level: f32,
    /// Во сколько раз тише с каждым отсчётом.
    step: f32,
}

#[derive(Clone, Copy, Debug)]
struct Voice {
    instrument: Instrument,
    kit: KitName,
    source: Source,
    layer: usize,
    /// Отсчёт выхода, с которого звучит сэмпл.
    start: u64,
    position: f64,
    speed: f64,
    gain: f32,
    fade: Option<Fade>,
}

/// Вместе с хвостами тарелок и назначенными вперёд ударами партия занимает около 40.
const MAX_VOICES: usize = 128;

pub(crate) struct Voices {
    kits: Kits,
    voices: [Option<Voice>; MAX_VOICES],
    open_hat: Option<usize>,
    last_layer: [Option<usize>; Source::COUNT],
}

impl Voices {
    pub fn new(kits: Kits) -> Self {
        Self {
            kits,
            voices: [None; MAX_VOICES],
            open_hat: None,
            last_layer: [None; Source::COUNT],
        }
    }

    /// Слой по силе удара, соседний слой и высота слегка случайны: дробь не звучит механически.
    pub fn start(
        &mut self,
        instrument: Instrument,
        velocity: f32,
        start: u64,
        kit: KitName,
        rng: &mut Rng,
    ) {
        let (source, speed) = Source::of(instrument);
        let velocity = f64::from(velocity);
        let layer = (velocity * 5.0 - 1.0 + (rng.next() - 0.5) * 0.9 + 0.5).floor();
        let mut layer = layer.clamp(0.0, (LAYERS - 1) as f64) as usize;
        if self.last_layer[source as usize] == Some(layer) && rng.next() < 0.5 {
            layer = if layer > 0 { layer - 1 } else { 1 };
        }
        self.last_layer[source as usize] = Some(layer);
        let speed = speed * (1.0 + (rng.next() - 0.5) * 0.014);
        let voice = Voice {
            instrument,
            kit,
            source,
            layer,
            start,
            position: 0.0,
            speed,
            gain: velocity.powf(1.5) as f32,
            fade: None,
        };
        let slot = self.free_slot();
        self.voices[slot] = Some(voice);
        let is_hat = matches!(instrument, Instrument::HatClosed | Instrument::HatOpen);
        if is_hat {
            // Любой новый удар по хэту глушит прошлый открытый, закрытый быстрее
            let open = instrument == Instrument::HatOpen;
            let seconds = if open { 0.05 } else { 0.015 };
            if let Some(ringing) = self.open_hat.filter(|&i| i != slot) {
                self.fade(ringing, start, seconds);
            }
            self.open_hat = open.then_some(slot);
        }
    }

    /// Слой последнего удара.
    #[cfg(test)]
    pub fn layer(&self, source: Source) -> Option<usize> {
        self.last_layer[source as usize]
    }

    /// Свободное место, а если его нет, самый давний звук.
    fn free_slot(&self) -> usize {
        let age = |i: &usize| self.voices[*i].map_or(0, |v| v.start + 1);
        (0..MAX_VOICES).min_by_key(age).unwrap_or(0)
    }

    fn fade(&mut self, slot: usize, from: u64, seconds: f64) {
        let step = (-1.0 / (seconds * self.kits.rate.hz())).exp() as f32;
        if let Some(voice) = &mut self.voices[slot] {
            voice.fade = Some(Fade {
                from,
                // Уже затухающий звук не должен снова стать громким
                level: voice.fade.map_or(1.0, |f| f.level),
                step,
            });
        }
    }

    /// Глушит всё, что звучит, и отменяет назначенное.
    pub fn silence(&mut self, now: u64) {
        for slot in 0..MAX_VOICES {
            if self.voices[slot].is_some_and(|v| v.start >= now) {
                self.voices[slot] = None;
            } else {
                self.fade(slot, now, 0.008);
            }
        }
        self.open_hat = None;
    }

    /// Добавляет звуки в полосы своих инструментов. `first`: номер первого отсчёта полос.
    pub fn render<const N: usize>(&mut self, first: u64, strips: &mut [[f32; N]]) {
        for slot in &mut self.voices {
            let Some(voice) = slot else { continue };
            let strip = &mut strips[voice.instrument as usize];
            let sample = &self
                .kits
                .get(voice.kit)
                .sample(voice.source, voice.layer)
                .data;
            let skip = voice.start.saturating_sub(first).min(N as u64) as usize;
            for (i, to) in strip.iter_mut().enumerate().skip(skip) {
                let mut gain = voice.gain;
                if let Some(fade) = &mut voice.fade
                    && first + i as u64 >= fade.from
                {
                    fade.level *= fade.step;
                    gain *= fade.level;
                }
                *to += gain * interpolate(sample, voice.position);
                voice.position += voice.speed;
            }
            let faded = voice.fade.is_some_and(|f| f.level < 1e-4);
            if faded || voice.position >= sample.len() as f64 {
                *slot = None;
            }
        }
        if self.open_hat.is_some_and(|i| self.voices[i].is_none()) {
            self.open_hat = None;
        }
    }
}

/// Кривая через четыре соседних отсчёта.
fn interpolate(data: &[f32], position: f64) -> f32 {
    let i = position as usize;
    let t = (position - i as f64) as f32;
    let at = |k: usize| data.get(k).copied().unwrap_or(0.0);
    let (a, b, c, d) = (
        if i > 0 { at(i - 1) } else { 0.0 },
        at(i),
        at(i + 1),
        at(i + 2),
    );
    let slope = 0.5 * (c - a);
    let bend = a - 2.5 * b + 2.0 * c - 0.5 * d;
    let twist = 0.5 * (d - a) + 1.5 * (b - c);
    ((twist * t + bend) * t + slope) * t + b
}
