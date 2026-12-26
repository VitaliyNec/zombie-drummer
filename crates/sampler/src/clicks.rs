//! Щелчки метронома: короткий высокий стук, который не спутать ни с барабаном, ни с гитарой.
//!
//! Под стуком спрятан быстрый скользящий тон на все частоты барабанов. По нему программа узнаёт,
//! через сколько и как её звук возвращается в микрофон, поэтому отдельный свист перед игрой не нужен.

use std::f64::consts::PI;

/// Сколько длится щелчок, секунды.
const LENGTH: f64 = 0.05;
/// Щелчки назначаются не больше чем на пару долей вперёд.
const AHEAD: usize = 4;
/// Высота и громкость.
const USUAL: (f64, f64) = (1900.0, 0.3);
const ACCENT: (f64, f64) = (2700.0, 0.45);
/// Скользящий тон: откуда, куда, за сколько секунд и насколько громче стука.
const GLIDE: (f64, f64, f64, f64) = (4800.0, 90.0, 0.035, 0.7);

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
    (0..(rate * LENGTH) as usize)
        .map(|i| {
            let t = i as f64 / rate;
            // Полмиллисекунды на разгон, чтобы не было треска
            let shape = (t / 0.0005).min(1.0) * (-t / 0.008).exp();
            let tone = (2.0 * PI * hz * t).sin() + 0.4 * (2.0 * PI * hz * 1.51 * t).sin();
            (level * (shape * tone + glide(t))) as f32
        })
        .collect()
}

fn glide(t: f64) -> f64 {
    let (from, to, length, level) = GLIDE;
    if t >= length {
        return 0.0;
    }
    let ratio = (to / from).ln();
    let phase = 2.0 * PI * from * length / ratio * ((t / length * ratio).exp() - 1.0);
    let edge = (t / 0.0005).min((length - t) / 0.005).min(1.0);
    level * edge * phase.sin()
}
