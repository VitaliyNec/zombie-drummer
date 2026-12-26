//! Сетка партии: четыре такта по 16 шагов, шесть строк, бегущая линия, правка щелчком и с
//! клавиатуры.

use eframe::egui::accesskit::Role;
use eframe::egui::{
    Align2, CursorIcon, EventFilter, Id, Key, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, pos2, vec2,
};
use zd_core::song::{Event, Instrument, Lane, STEPS};

use super::keys;
use super::theme::{self, Palette};
use super::widgets::{Look, band, button, button_width, heading, note};
use crate::model::{Cell, Message, Model};
use crate::texts;

const BARS: usize = 4;
/// Размер сетки в образце; от него считаются размеры значков.
const SAMPLE: (f32, f32) = (192.0, 114.0);
/// Выше сетка не растёт, чтобы влезать в невысокий экран.
const TALLEST: f32 = 128.0;
/// Место аккорда над тактом.
pub const HEAD: f32 = 32.0;
const NAMES: f32 = 58.0;
const APART: f32 = 18.0;
/// Уже этого такт не бывает.
pub const NARROWEST: f32 = 270.0;

pub fn show(ui: &mut Ui, model: &Model, out: &mut Vec<Message>) {
    let back = Palette::of(ui).back;
    band(ui, back, 10, |ui| {
        title(ui, model, out);
        bars(ui, |ui, number, rect| bar(ui, model, number, rect, out));
        let l = model.lang();
        let hint = l.pick(
            "Натисни на клітинку, щоб поставити, посилити чи прибрати удар. У хета хрестик \
             закритий, кружок відкритий. Правка змінює всі такти з тим самим малюнком.",
            "Click a cell to add, accent or remove a hit. On the hat a cross is closed, a circle \
             is open. An edit changes every bar with the same pattern.",
        );
        let said = model.notes.score.as_ref();
        note(ui, said.map_or(hint.into(), |said| texts::note(l, said)));
    });
}

/// Раскладывает четыре такта по ширине окна и рисует каждый через `draw`.
pub fn bars(ui: &mut Ui, mut draw: impl FnMut(&Ui, usize, Rect)) {
    let width = ui.available_width();
    let columns = match (width + APART) / (NARROWEST + APART) {
        n if n >= 4.0 => 4,
        n if n >= 2.0 => 2,
        _ => 1,
    };
    let wide = (width - APART * (columns - 1) as f32) / columns as f32;
    let tall = HEAD + ((wide - NAMES) * SAMPLE.1 / SAMPLE.0).min(TALLEST);
    for row in 0..BARS / columns {
        let size = vec2(width, tall + 2.0);
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        for column in 0..columns {
            let left = area.left() + column as f32 * (wide + APART);
            let rect = Rect::from_min_size(pos2(left, area.top()), vec2(wide, tall));
            draw(ui, row * columns + column, rect);
        }
    }
}

fn title(ui: &mut Ui, model: &Model, out: &mut Vec<Message>) {
    let l = model.lang();
    let undo = l.pick("Скасувати", "Undo");
    let reset = l.pick("Повернути початкову партію", "Restore the original part");
    ui.horizontal(|ui| {
        heading(ui, texts::place(model));
        // Кнопки у правого края, но по порядку: слева направо идёт и Tab
        let gap = ui.spacing().item_spacing.x;
        let buttons = button_width(ui, undo) + gap + button_width(ui, reset);
        ui.add_space((ui.available_width() - buttons).max(0.0));
        if button(ui, Look::Plain, model.part.can_undo(), undo).clicked() {
            out.push(Message::Undo);
        }
        if button(ui, Look::Plain, model.part.can_reset(), reset).clicked() {
            out.push(Message::Reset);
        }
    });
}

/// Имя такта для фокуса: по нему клавиши понимают, что выбрана сетка.
pub fn id(bar: usize) -> Id {
    Id::unique(("такт", bar))
}

pub fn is_focused(focus: Id) -> bool {
    (0..BARS).any(|bar| id(bar) == focus)
}

fn bar(ui: &Ui, model: &Model, number: usize, area: Rect, out: &mut Vec<Message>) {
    let p = Palette::of(ui);
    let Some(cycle) = model.part.score().get(model.cycle()) else {
        return;
    };
    let at = model
        .view()
        .and_then(|v| v.position)
        .map(|(at, _)| at.0 - (number * 4) as f64)
        .filter(|at| (0.0..4.0).contains(at));
    let chord = cycle.chords[number].name();
    let grid = Rect::from_min_max(area.min + vec2(NAMES, HEAD), area.max);
    let painter = ui.painter();
    painter.text(
        pos2(grid.left(), area.top()),
        Align2::LEFT_TOP,
        chord,
        theme::head(28.0),
        if at.is_some() { p.hit } else { p.ink },
    );
    let (cell_width, row) = (grid.width() / STEPS as f32, grid.height() / 6.0);
    for lane in Lane::ALL {
        let top = grid.top() + lane as usize as f32 * row;
        let shade = if lane as usize % 2 == 1 {
            p.back
        } else {
            p.soft
        };
        let strip = Rect::from_min_size(pos2(grid.left(), top), vec2(grid.width(), row));
        painter.rect_filled(strip, 0.0, shade);
        painter.text(
            pos2(grid.left() - 8.0, top + row / 2.0),
            Align2::RIGHT_CENTER,
            texts::lane(model.lang(), lane),
            theme::body(13.0),
            p.dim,
        );
    }
    for step in 0..=STEPS {
        let width = if step % 4 == 0 { 1.5 } else { 0.5 };
        let x = grid.left() + step as f32 * cell_width;
        painter.vline(x, grid.y_range(), Stroke::new(width, p.line));
    }
    let start = (number * 4) as f64;
    for event in &cycle.events {
        let beat = event.at.0 - start;
        if (0.0..4.0).contains(&beat) {
            mark(painter, grid, event, beat as f32, p);
        }
    }

    edit(ui, model, number, chord, grid, out);
    if let Some(at) = at {
        let x = grid.left() + at as f32 / 4.0 * grid.width();
        let line = grid.y_range().expand(4.0);
        painter.vline(x, line, Stroke::new(3.0, p.ink));
    }
}

/// Щелчки, клавиши и курсор одного такта.
fn edit(ui: &Ui, model: &Model, bar: usize, chord: &str, grid: Rect, out: &mut Vec<Message>) {
    let id = id(bar);
    let own = model.cursor.filter(|c| c.bar == bar);
    let cursor = own.unwrap_or(Cell::first(bar));
    let focused = ui.memory(|m| m.has_focus(id));
    if focused {
        // Раньше, чем `interact`: он принимает Enter за щелчок
        if keys::pressed(ui.ctx(), Key::Enter) {
            out.push(Message::Edit(cursor));
        }
        for (key, right, down) in [
            (Key::ArrowLeft, -1, 0),
            (Key::ArrowRight, 1, 0),
            (Key::ArrowUp, 0, -1),
            (Key::ArrowDown, 0, 1),
        ] {
            if keys::typed(ui.ctx(), key) {
                out.push(Message::MoveCursor(cursor.moved(right, down)));
            }
        }
    }
    let response = ui.interact(grid, id, Sense::click());
    let cycle = model.part.score().get(model.cycle());
    let pattern = cycle.and_then(|c| model.part.song().bar(c.bars.as_ref()?.get(bar)?));
    response.widget_info(|| {
        let l = model.lang();
        let cell = texts::cell(
            l,
            cursor,
            pattern.and_then(|p| p.cell(cursor.lane, cursor.step)),
        );
        let (name, keys) = l.pick(
            ("Такт", "Стрілки рухають курсор, Enter змінює удар"),
            ("Bar", "Arrows move the cursor, Enter changes the hit"),
        );
        let label = format!("{name} {}, {chord}. {cell}. {keys}", bar + 1);
        WidgetInfo::labeled(Role::Button, true, label)
    });
    if let Some(at) = response.interact_pointer_pos()
        && response.clicked()
    {
        out.push(Message::Edit(cell_at(bar, grid, at)));
        response.request_focus();
    }
    if response.has_focus() {
        let filter = EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            ..EventFilter::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
        let size = vec2(grid.width() / STEPS as f32, grid.height() / 6.0);
        let shift = vec2(cursor.step as f32, cursor.lane as usize as f32) * size;
        let rect = Rect::from_min_size(grid.min + shift, size);
        let ink = Palette::of(ui).ink;
        ui.painter()
            .rect_stroke(rect, 0.0, Stroke::new(2.0, ink), StrokeKind::Inside);
    }
    response.on_hover_cursor(CursorIcon::PointingHand);
}

fn cell_at(bar: usize, grid: Rect, at: Pos2) -> Cell {
    let place = (at - grid.min) / grid.size();
    let step = (place.x.max(0.0) * STEPS as f32) as usize;
    let lane = (place.y.max(0.0) * Lane::COUNT as f32) as usize;
    Cell {
        bar,
        lane: Lane::ALL[lane.min(Lane::COUNT - 1)],
        step: step.min(STEPS - 1),
    }
}

/// В какой строке сетки показать удар. Райд и напольный том бывают только в MIDI.
fn lane(instrument: Instrument) -> Lane {
    match instrument {
        Instrument::Crash | Instrument::CrashTwo => Lane::Crash,
        Instrument::HatClosed | Instrument::HatOpen | Instrument::Ride => Lane::Hat,
        Instrument::TomHigh => Lane::TomHigh,
        Instrument::TomLow | Instrument::FloorTom => Lane::TomLow,
        Instrument::Snare => Lane::Snare,
        Instrument::Kick => Lane::Kick,
    }
}

fn mark(painter: &Painter, grid: Rect, event: &Event, beat: f32, p: &Palette) {
    let lane = lane(event.instrument);
    let scale = grid.width() / SAMPLE.0;
    let center = pos2(
        grid.left() + (beat.min(3.99) * 4.0 + 0.5) * grid.width() / STEPS as f32,
        grid.top() + (lane as usize as f32 + 0.5) * grid.height() / Lane::COUNT as f32,
    );
    let r = (2.3 + 3.2 * event.velocity) * scale.min(grid.height() / SAMPLE.1);
    let thin = 1.8 * scale;
    let cross = |color| {
        for d in [vec2(r, r), vec2(r, -r)] {
            painter.line_segment([center - d, center + d], Stroke::new(thin, color));
        }
    };
    match event.instrument {
        Instrument::HatOpen => {
            painter.circle_stroke(center, r, Stroke::new(thin, p.ink));
        }
        Instrument::Crash | Instrument::CrashTwo => {
            cross(p.hit);
            let up = vec2(0.0, r * 1.4);
            painter.line_segment([center - up, center + up], Stroke::new(thin, p.hit));
        }
        Instrument::HatClosed | Instrument::Ride => cross(p.ink),
        _ => {
            painter.circle_filled(center, r + 0.5 * scale, p.hit);
        }
    }
}
