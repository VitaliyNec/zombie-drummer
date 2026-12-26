//! Рисование окна: `состояние → события`. Само состояние отсюда не меняется.

mod about;
mod cue;
mod drummer;
mod figure;
mod form;
mod help;
mod hero;
mod keys;
mod metronome;
mod panel;
mod pose;
pub mod score;
mod subtitles;
pub mod theme;
mod trial;
mod widgets;

use eframe::egui::{Rangef, Rect, ScrollArea, Ui, vec2};
use zd_core::song::Score;
use zd_core::time::Bpm;

use self::drummer::Scene;
use self::pose::{Plan, Pose};
use self::theme::Palette;
use crate::model::{Message, Model};
use crate::texts;

/// Барабанщик: разобранный рисунок и разложенные по рукам удары текущего круга.
pub struct Artist {
    scene: Scene,
    plan: Option<(Score, usize, Plan)>,
    /// В Windows включена анимация.
    pub moves: bool,
}

impl Artist {
    pub fn new(moves: bool) -> Self {
        Self {
            scene: Scene::new(),
            plan: None,
            moves,
        }
    }

    /// Маятник слева, барабанщик справа, общей шириной `ASPECT` от высоты.
    fn paint(&mut self, ui: &Ui, area: Rect, model: &Model) {
        let (left, area) =
            area.split_left_right_at_x(area.min.x + area.height() * metronome::ASPECT);
        let pulse = model.view().and_then(|v| v.metronome);
        metronome::show(ui, left, pulse.as_ref(), self.moves, model);
        let pose = match model.playing_beat().filter(|_| self.moves) {
            None => Pose::still(),
            Some(beat) => {
                let bpm = model.view().and_then(|v| v.position);
                let bpm = bpm.map_or(Bpm(82.0), |(_, bpm)| bpm);
                Pose::at(self.plan(model), Some(beat), bpm)
            }
        };
        self.scene.paint(ui.painter(), area, &pose, Palette::of(ui));
    }

    /// Раскладка меняется, только когда меняется круг или партия.
    fn plan(&mut self, model: &Model) -> &Plan {
        let (score, cycle) = (model.part.score(), model.cycle());
        let fits = |(s, c, _): &(Score, usize, Plan)| *c == cycle && s.is_same(score);
        if !self.plan.as_ref().is_some_and(fits) {
            self.plan = None;
        }
        let new = || {
            let plan = Plan::new(drummer::around(score, cycle));
            (score.clone(), cycle, plan)
        };
        &self.plan.get_or_insert_with(new).2
    }
}

/// Сколько места по высоте занимает всё от верха окна до конца сетки, кроме барабанщика.
const REST: f32 = 476.0;
/// Высота одного предупреждения.
const WARNING: f32 = 42.0;
/// Ниже этого барабанщика уже не разглядеть: дальше выручает прокрутка.
const DRUMMER: Rangef = Rangef {
    min: 160.0,
    max: 330.0,
};

/// Высота барабанщика, при которой сетка партии ещё помещается в окно.
fn drummer_height(window: f32, warnings: usize) -> f32 {
    DRUMMER.clamp(window - REST - WARNING * warnings as f32)
}

/// Всё окно. Возвращает то, что сделал человек.
pub fn show(ui: &mut Ui, model: &Model, artist: &mut Artist) -> Vec<Message> {
    let mut out = keys::messages(ui.ctx(), model);
    // Под настройками может остаться место: оно того же цвета
    ui.painter()
        .rect_filled(ui.max_rect(), 0.0, Palette::of(ui).soft);
    if let Some(topic) = model.help {
        let page = ScrollArea::vertical().id_salt(("справка", topic as u8));
        page.auto_shrink(false).show(ui, |ui| {
            let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing, vec2(0.0, 0.0));
            ui.scope(|ui| help::show(ui, model, topic, gap, &mut out));
        });
        return out;
    }
    let drummer = drummer_height(ui.max_rect().height(), texts::warnings(model).len());
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing, vec2(0.0, 0.0));
        type Part<'a> = &'a mut dyn FnMut(&mut Ui, &mut Vec<Message>);
        let parts: [Part<'_>; 4] = [
            &mut |ui, out| hero::show(ui, model, artist, drummer, out),
            &mut |ui, out| form::show(ui, model, out),
            &mut |ui, out| match &model.trial {
                Some(report) => trial::show(ui, model, report, out),
                None => score::show(ui, model, out),
            },
            &mut |ui, out| panel::show(ui, model, out),
        ];
        for part in parts {
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing = gap;
                part(ui, &mut out);
            });
        }
    });
    if model.about {
        about::show(ui.ctx(), model.lang(), &mut out);
    }
    out
}

#[cfg(test)]
mod tests;
