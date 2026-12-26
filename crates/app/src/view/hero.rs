//! Красное поле: запуск, аккорд, темп, строка состояния и барабанщик.

use eframe::egui::accesskit::{Live, Role};
use eframe::egui::{
    Align, Color32, Frame, Id, Label, Layout, Margin, Pos2, Rect, RichText, Sense, Ui, UiBuilder,
    WidgetInfo, pos2, vec2,
};
use zd_core::chords::Chord;

use super::Artist;
use super::theme::{self, DEEP_RED, Palette, RADIUS, WHITE};
use super::widgets::{Look, band, button};
use super::{cue, drummer, metronome, subtitles};
use crate::lang::Lang;
use crate::model::{Message, Model};
use crate::texts;

/// Ниже этого рисунка под кнопками нет места аккорду: он встаёт сбоку от них.
const LOW: f32 = 290.0;
/// Барабанщик вместе с маятником: ширина к высоте.
const ASPECT: f32 = metronome::ASPECT + drummer::ASPECT;
/// Место аккорда, темпа и доли сбоку от кнопок.
const ASIDE: f32 = 230.0;
/// Просвет слева от маятника.
const GAP: f32 = 12.0;
/// Уже этого сбоку от кнопок ничего не поместится.
const WIDE: f32 = 1100.0;

/// `tallest`: высота барабанщика, если хватит ширины.
pub fn show(ui: &mut Ui, model: &Model, artist: &mut Artist, tallest: f32, out: &mut Vec<Message>) {
    let red = Palette::of(ui).red;
    band(ui, red, 12, |ui| {
        ui.visuals_mut().override_text_color = Some(WHITE);
        let area = ui.available_rect_before_wrap();
        let height = (area.width() * 0.5 / ASPECT).min(tallest);
        let aside = height < LOW && area.width() >= WIDE;
        let stage = Rect::from_min_size(
            area.right_top() - vec2(height * ASPECT, 4.0),
            vec2(height * ASPECT, height),
        );
        let mut left = area;
        left.max.x = stage.min.x - GAP;
        if aside {
            left.max.x -= ASIDE;
        }
        // Кнопки прижаты к низу рисунка. Их высота известна только с прошлого раза
        let id = Id::unique("высота кнопок");
        let known = ui.data(|data| data.get_temp::<f32>(id)).unwrap_or(height);
        left.min.y += (height - known).max(0.0);
        let column = ui.scope_builder(UiBuilder::new().max_rect(left), |ui| {
            controls(ui, model, artist.moves, out);
            if !aside {
                ui.add_space(4.0);
                now(ui, model);
            }
        });
        let actual = column.response.rect.height();
        if (actual - known).abs() > 0.5 {
            ui.data_mut(|data| data.insert_temp(id, actual));
            ui.ctx().request_discard("кнопки сменили высоту");
        }
        if aside {
            let from = pos2(left.max.x, stage.min.y);
            let place = Rect::from_min_max(from, pos2(from.x + ASIDE, stage.max.y));
            let layout = Layout::bottom_up(Align::Min);
            let place = UiBuilder::new().max_rect(place).layout(layout);
            ui.scope_builder(place, |ui| now(ui, model));
        }
        artist.paint(ui, stage, model);
        let lowest = (left.min.y + actual).max(stage.max.y);
        ui.advance_cursor_after_rect(Rect::from_min_max(area.min, pos2(area.max.x, lowest)));
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.scope(|ui| {
            // Высоту строки задаёт она, а не надпись
            ui.spacing_mut().interact_size.y = 24.0;
            input_level(ui, model);
        });
        let status = ui.add(Label::new(
            RichText::new(texts::status(model)).font(theme::bold(17.0)),
        ));
        // Диктор прочитает новое состояние сам
        ui.ctx()
            .accesskit_node_builder(status.id, |node| node.set_live(Live::Polite));
        for warning in texts::warnings(model) {
            Frame::new()
                .fill(WHITE)
                .corner_radius(RADIUS)
                .inner_margin(Margin::symmetric(14, 8))
                .show(ui, |ui| {
                    ui.take_available_width();
                    ui.label(RichText::new(warning).color(DEEP_RED));
                });
        }
    });
}

fn controls(ui: &mut Ui, model: &Model, moves: bool, out: &mut Vec<Message>) {
    let l = model.lang();
    let stop = l.pick("Зупинити", "Stop");
    // Вместо названия и подсказки: пока барабаны молчат, пора ли вступать, а потом слова
    match (model.sung(), model.cue()) {
        (Some(now), _) => subtitles::show(ui, l, &now),
        (None, Some(cue)) => {
            let pulse = model.view().and_then(|v| v.metronome).filter(|_| moves);
            cue::show(ui, l, cue, pulse.as_ref());
        }
        (None, None) => greeting(ui, l),
    }
    ui.horizontal_wrapped(|ui| {
        if !model.is_idle() && !model.is_demo() {
            if button(ui, Look::White, true, stop).clicked() {
                out.push(Message::Stop);
            }
            if !model.is_listening() {
                return;
            }
            let one = l.pick("Зараз «раз»", "Beat one now");
            let one = button(ui, Look::Outline, true, one);
            // По нажатию, а не по отпусканию: важен сам момент
            let pressed = one.is_pointer_button_down_on()
                && ui.input(|input| input.pointer.primary_pressed());
            let by_key = one.clicked() && ui.input(|input| !input.pointer.primary_released());
            if pressed || by_key {
                out.push(Message::Downbeat(zd_audio::live::now()));
            }
            return;
        }
        let listen = l.pick("Слухати гітару", "Listen to guitar");
        let demo = l.pick(
            "Послухати партію без гітари",
            "Play the part without guitar",
        );
        let trial = l.pick("Перевірка без барабанів", "Check without drums");
        if button(ui, Look::White, true, listen).clicked() {
            out.push(Message::Listen);
        }
        if model.is_demo() {
            if button(ui, Look::Outline, true, stop).clicked() {
                out.push(Message::Stop);
            }
        } else if button(ui, Look::Outline, true, demo).clicked() {
            out.push(Message::Demo);
        }
        if button(ui, Look::Outline, true, trial).clicked() {
            out.push(Message::Trial);
        }
        let take = l.pick("Прослухати запис", "Play the recording");
        if model.taken.is_some() && button(ui, Look::Outline, true, take).clicked() {
            out.push(Message::PlayTake);
        }
    });
}

fn greeting(ui: &mut Ui, l: Lang) {
    let title = (ui.available_width() * 0.105).clamp(32.0, 40.0);
    ui.label(RichText::new(texts::title(l)).font(theme::head(title)));
    let text = l.pick(
        "Грай Em, C, G, D/F# по такту на акорд. Барабанщик спіймає твій темп і піде за формою \
         пісні.",
        "Play Em, C, G, D/F#, a bar per chord. The drummer catches your tempo and follows the \
         song.",
    );
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width().min(520.0));
        ui.label(text);
    });
}

/// Аккорд, темп и доля. Аккорд и числа стоят на одной строке.
fn now(ui: &mut Ui, model: &Model) {
    let (at, bpm) = match model.view().and_then(|v| v.position) {
        Some((at, bpm)) => (Some(at.0), bpm),
        None => (None, model.settings.bpm()),
    };
    let bar = at.map_or(0, |at| (at / 4.0) as usize).min(3);
    let cycle = model.part.score().get(model.cycle());
    let chord = match &model.trial {
        // В проверке важно, что слышно, а не что должно звучать
        Some(report) => report.chord.map_or("…", Chord::name),
        None => cycle.map_or("", |c| c.chords[bar].name()),
    };
    // Пока гитара молчит, доли считает метроном
    let pulse = model.view().and_then(|v| v.metronome);
    let counted = pulse.filter(|p| p.beat.0 >= 0.0).map_or(0, |p| p.count);
    let beat = at.map_or(counted, |at| (at % 4.0) as usize) + 1;
    let size = (ui.available_width() * 0.17).clamp(56.0, 76.0);
    let width = ui.available_width();
    let (area, response) = ui.allocate_exact_size(vec2(width, size), Sense::hover());
    let l = model.lang();
    let tempo_name = l.pick("Темп", "Tempo");
    let beat_name = l.pick("Доля", "Beat");
    let text = format!(
        "{chord}, {} {:.0}, {} {beat}",
        tempo_name.to_lowercase(),
        bpm.0,
        beat_name.to_lowercase()
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
    let painter = ui.painter();
    // `at`: где начинается строка
    let write = |at: Pos2, font, text: String| {
        let galley = painter.layout_no_wrap(text, font, WHITE);
        let glyph = galley.rows.first().and_then(|row| row.glyphs.first());
        let baseline = glyph.map_or(0.0, |glyph| glyph.pos.y);
        painter.galley(at - vec2(0.0, baseline), galley, WHITE);
    };
    let left = area.left_bottom() - vec2(0.0, 6.0);
    write(left, theme::head(size), chord.into());
    let mut left = left + vec2(size * 2.4, 0.0);
    for (name, value) in [
        (tempo_name, format!("{:.0}", bpm.0)),
        (beat_name, beat.to_string()),
    ] {
        write(left - vec2(0.0, 28.0), theme::body(14.0), name.into());
        write(left, theme::head(30.0), value);
        left.x += 56.0;
    }
}

fn input_level(ui: &mut Ui, model: &Model) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(texts::heard(model)).font(theme::bold(16.0)));
        if model.is_recording() {
            let (dot, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
            ui.painter().circle_filled(dot.center(), 6.0, WHITE);
            let text = texts::recording(model.lang(), model.live.recorded);
            ui.label(RichText::new(text).font(theme::bold(16.0)));
        }
        let size = vec2(ui.available_width(), 10.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let fill = texts::meter(model.live.level);
        response.widget_info(|| {
            let name = model.lang().pick("Рівень входу", "Input level");
            let mut info = WidgetInfo::labeled(Role::Meter, true, name);
            info.value = Some(f64::from((fill * 100.0).round()));
            info
        });
        let painter = ui.painter();
        painter.rect_filled(rect, 5.0, Color32::from_black_alpha(51));
        let mut level = rect;
        level.set_width(rect.width() * fill);
        // Перегрузка видна и без чтения
        let color = if model.live.overloaded {
            Color32::from_rgb(255, 200, 60)
        } else {
            WHITE
        };
        painter.rect_filled(level, 5.0, color);
    });
}
