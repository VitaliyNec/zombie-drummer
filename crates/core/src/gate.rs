//! Порог: где тишина, где игра, где первый удар.

use crate::analyzer::Frame;

const MIN_THRESHOLD: f64 = 0.0015;
const RATIO: f64 = 4.0;
/// Громче этого фон не бывает, это уже игра.
pub(crate) const MAX_FLOOR: f64 = 0.02;
/// Первые 0,4 с слушаем только фон.
const WARM_UP: u32 = 40;
/// Полсекунды тишины перед ударом: с него игра и началась.
const FRESH: u32 = 50;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Heard {
    /// Гитара звучит или затихла меньше секунды назад.
    pub sounding: bool,
    /// Громкий удар по струнам: с него можно начинать.
    pub start: bool,
    /// Громче фона прямо сейчас.
    pub loud: bool,
    /// Перед этим кадром было тихо. Если нет, гитара уже играла, и удар с середины такта.
    pub fresh: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Gate {
    floor: f64,
    fade: f64,
    warm: u32,
    /// Сколько кадров назад было громко; `None`: ещё не было.
    since_loud: Option<u32>,
}

impl Gate {
    pub fn update(&mut self, frame: &Frame) -> Heard {
        if self.warm < WARM_UP {
            self.warm += 1;
            self.floor = self.floor.max(frame.rms.min(MAX_FLOOR));
            self.note(frame.rms > MAX_FLOOR);
            return Heard {
                sounding: false,
                start: false,
                loud: false,
                fresh: false,
            };
        }
        self.floor = if frame.rms < self.floor {
            self.floor + (frame.rms - self.floor) * 0.1
        } else {
            (self.floor * 1.0006).min(MAX_FLOOR)
        };
        let loud = frame.rms > (self.floor * RATIO).max(MIN_THRESHOLD);
        self.fade = if loud {
            1.0
        } else {
            (self.fade - 0.01).max(0.0)
        };
        let start = loud && frame.onset > 0.5;
        let fresh = self.since_loud.is_none_or(|frames| frames >= FRESH);
        // Тихое начало самого удара за прошлую игру не считаем
        self.note(loud);
        Heard {
            sounding: self.fade > 0.0,
            start,
            loud,
            fresh,
        }
    }

    fn note(&mut self, loud: bool) {
        self.since_loud = if loud {
            Some(0)
        } else {
            self.since_loud.map(|frames| frames.saturating_add(1))
        };
    }
}
