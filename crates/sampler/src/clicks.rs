//! Деревянный метроном. Удар бойка и затухающие резонансы корпуса.
//!
//! Широкополосная атака нужна и для замера задержки по четырём щелчкам отсчёта.

use std::f64::consts::TAU;

/// Сколько длится щелчок, секунды.
const LENGTH: f64 = 0.05;
/// Щелчки назначаются не больше чем на пару долей вперёд.
const AHEAD: usize = 4;
/// Высота и громкость.
const USUAL: (f64, f64) = (895.0, 0.54);
const ACCENT: (f64, f64) = (1240.0, 0.78);

#[derive(Clone, Copy, Debug)]
struct Click {
    at: u64,
    accent: bool,
}

pub(crate) struct Clicks {
    usual: Vec<f32>,
    accent: Vec<f32>,
    waiting: [Option<Click>; AHEAD],
}

impl Clicks {
    pub fn new(rate: f64) -> Self {
        Self {
            usual: knock(rate, USUAL),
            accent: knock(rate, ACCENT),
            waiting: [None; AHEAD],
        }
    }

    pub fn start(&mut self, at: u64, accent: bool) {
        let click = Click { at, accent };
        // Мест хватает с запасом. Если нет, пропадает самый старый: он уже отзвучал
        let slot = self.waiting.iter_mut().min_by_key(|c| c.map(|c| c.at));
        if let Some(slot) = slot {
            *slot = Some(click);
        }
    }

    pub fn silence(&mut self) {
        self.waiting = [None; AHEAD];
    }

    pub fn sample(&self, now: u64) -> f32 {
        self.waiting
            .iter()
            .flatten()
            .filter_map(|click| {
                let sound = if click.accent {
                    &self.accent
                } else {
                    &self.usual
                };
                sound.get(usize::try_from(now.checked_sub(click.at)?).ok()?)
            })
            .sum()
    }
}

fn knock(rate: f64, (hz, level): (f64, f64)) -> Vec<f32> {
    // У деревянного бруска высокие призвуки гаснут быстрее.
    let mut sound: Vec<f32> = (0..(rate * LENGTH) as usize)
        .map(|i| {
            let t = i as f64 / rate;
            let mode = |freq: f64, decay: f64| (TAU * freq * t).sin() * (-t / decay).exp();
            let wood = mode(hz, 0.009)
                + 0.63 * mode(hz * 2.67, 0.004)
                + 0.28 * mode(hz * 4.38, 0.0016)
                + 0.46 * mode(475.0, 0.006);
            // Короткий контакт бойка с деревом и слабый отскок.
            let tap = |time: f64| {
                let x = time.max(0.0) / 0.000045;
                x * (-x).exp()
            };
            let impact = 5.0 * tap(t) - 1.4 * tap(t - 0.00135) + probe(t);
            let fade = ((LENGTH - t) / 0.006).min(1.0);
            (fade * (impact + wood * (t / 0.00025).min(1.0))) as f32
        })
        .collect();
    let peak = sound.iter().fold(0.0_f32, |a, x| a.max(x.abs()));
    let gain = level as f32 / peak.max(f32::EPSILON);
    sound.iter_mut().for_each(|x| *x *= gain);
    sound
}

// Быстрый спад высоты под стуком даёт энергию во всём диапазоне измерения эха.
fn probe(t: f64) -> f64 {
    let length = 0.020;
    if t >= length {
        return 0.0;
    }
    let slope = (90.0_f64 / 4800.0).ln() / length;
    let phase = TAU * 4800.0 * (t * slope).exp_m1() / slope;
    let edge = (t / 0.0003).min((length - t) / 0.004).min(1.0);
    0.85 * edge * phase.sin()
}
