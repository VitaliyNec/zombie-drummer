//! Справка: аккорды, бой и песня с текстом. Занимает всё окно, музыка при этом не прерывается.

use eframe::egui::accesskit::Role;
use eframe::egui::{
    Align2, Color32, Id, Label, Layout, Rect, RichText, Sense, TextEdit, Ui, UiBuilder, Vec2,
    WidgetInfo, pos2, vec2,
};

use super::theme::{self, Palette, RADIUS, WHITE};
use super::widgets::{Look, band, button, heading, note, segment};
use crate::drawing::Drawing;
use crate::guide::{self, GRIPS, STRUMMINGS};
use crate::model::{Message, Model, Topic};
use crate::sheet::{self, Line, Piece};
use crate::texts;

/// Уже этого форма песни встаёт над текстом, а не рядом.
const WIDE: f32 = 860.0;
const FORM: f32 = 400.0;
const APART: f32 = 32.0;

/// `gap`: обычные промежутки. Между полосами их нет.
pub fn show(ui: &mut Ui, model: &Model, topic: Topic, gap: Vec2, out: &mut Vec<Message>) {
    top(ui, model, gap, out);
    topics(ui, model, topic, out);
    let back = Palette::of(ui).back;
    band(ui, back, 14, |ui| {
        ui.spacing_mut().item_spacing = gap;
        match topic {
            Topic::Chords => chords(ui, model),
            Topic::Strumming => strumming(ui, model),
            Topic::Song => song(ui, model, out),
        }
    });
}

/// Что играет, печать и выход. Остановить можно и отсюда.
fn top(ui: &mut Ui, model: &Model, gap: Vec2, out: &mut Vec<Message>) {
    let l = model.lang();
    let red = Palette::of(ui).red;
    band(ui, red, 10, |ui| {
        ui.spacing_mut().item_spacing = gap;
        ui.visuals_mut().override_text_color = Some(WHITE);
        ui.horizontal_wrapped(|ui| {
            heading(ui, texts::help(l));
            ui.add_space(12.0);
            let close = l.pick("Назад", "Back");
            if button(ui, Look::White, true, close).clicked() {
                out.push(Message::Help(None));
            }
            let print = l.pick("Надрукувати", "Print");
            if button(ui, Look::Outline, true, print).clicked() {
                out.push(Message::Print);
            }
            if !model.is_idle() {
                let stop = l.pick("Зупинити", "Stop");
                if button(ui, Look::Outline, true, stop).clicked() {
                    out.push(Message::Stop);
                }
            }
        });
        let said = match &model.notes.print {
            Some(said) if model.is_idle() => texts::note(l, said),
            _ if model.is_idle() => texts::song_line(l).into(),
            _ => texts::status(model),
        };
        ui.label(RichText::new(said).font(theme::bold(16.0)));
    });
}

fn topics(ui: &mut Ui, model: &Model, topic: Topic, out: &mut Vec<Message>) {
    let l = model.lang();
    let soft = Palette::of(ui).soft;
    band(ui, soft, 8, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (its, name) in [
                (Topic::Chords, texts::chords(l)),
                (Topic::Strumming, texts::strumming(l)),
                (Topic::Song, l.pick("Пісня", "Song")),
            ] {
                if segment(ui, its == topic, 130.0, name).clicked() {
                    out.push(Message::Help(Some(its)));
                }
            }
        });
    });
}

fn draw(ui: &mut Ui, drawing: &Drawing, name: &str) {
    let p = Palette::of(ui);
    let (rect, response) = ui.allocate_exact_size(drawing.size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, name));
    drawing.paint(ui.painter(), rect.min, p.ink);
}

fn chords(ui: &mut Ui, model: &Model) {
    let l = model.lang();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.spacing_mut().interact_size.y = 24.0;
        for finger in 1..=4 {
            let (drawing, name) = guide::finger(l, finger);
            draw(ui, &drawing, &finger.to_string());
            ui.label(RichText::new(name).font(theme::bold(16.0)));
            ui.add_space(14.0);
        }
    });
    // Четыре схемы в ряд, а если тесно, по две
    let width = ui.available_width();
    let gap = 16.0;
    let columns = if width >= 4.0 * 230.0 + 3.0 * gap {
        4
    } else {
        2
    };
    let wide = (width - gap * (columns - 1) as f32) / columns as f32;
    let playing = model.view().and_then(|v| v.heard).map(|c| c.name());
    let about = guide::grips(l);
    let grips: Vec<_> = GRIPS.iter().zip(about).collect();
    for row in grips.chunks(columns) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (grip, (full, strings)) in row {
                ui.vertical(|ui| {
                    ui.set_width(wide);
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let mut name = RichText::new(grip.name).font(theme::head(28.0));
                        if playing == Some(grip.name) {
                            name = name.color(Palette::of(ui).hit);
                        }
                        ui.label(name);
                        note(ui, *full);
                    });
                    let told = grip.told(l).join(". ");
                    draw(ui, &grip.drawing(l), &format!("{}. {told}", grip.name));
                    let strings = RichText::new(*strings).font(theme::bold(15.0));
                    ui.add(Label::new(strings).wrap());
                });
            }
        });
    }
    note(ui, guide::legend(l));
    ui.add_space(6.0);
    heading(ui, l.pick("Як міняти акорди", "Changing chords"));
    ui.spacing_mut().item_spacing.y = 4.0;
    for (what, how) in guide::moves(l) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().interact_size.y = 20.0;
            ui.vertical(|ui| {
                ui.set_width(110.0);
                ui.label(RichText::new(what).font(theme::bold(16.0)));
            });
            ui.add(Label::new(how).wrap());
        });
    }
}

fn strumming(ui: &mut Ui, model: &Model) {
    let l = model.lang();
    for (strumming, (name, about)) in STRUMMINGS.iter().zip(guide::strummings(l)) {
        let counted = strumming.counted(l);
        let drawing = strumming.drawing(l);
        let beside = ui.available_width() - drawing.size.x - APART;
        ui.horizontal_top(|ui| {
            draw(ui, &drawing, &format!("{name}: {counted}"));
            ui.add_space(APART - ui.spacing().item_spacing.x);
            ui.vertical(|ui| {
                ui.set_width(beside.max(200.0));
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(name).font(theme::bold(18.0)));
                ui.add(Label::new(about).wrap());
                note(ui, counted);
            });
        });
        ui.add_space(8.0);
    }
    note(ui, guide::strumming_note(l));
}

fn song(ui: &mut Ui, model: &Model, out: &mut Vec<Message>) {
    let area = ui.available_rect_before_wrap();
    if area.width() < WIDE {
        form(ui, model);
        ui.add_space(12.0);
        words(ui, model, out);
        return;
    }
    let left = Rect::from_min_size(area.min, vec2(FORM, area.height()));
    let right = Rect::from_min_max(pos2(left.right() + APART, area.top()), area.max);
    let place = |rect| UiBuilder::new().max_rect(rect).layout(Layout::default());
    let left = ui.scope_builder(place(left), |ui| form(ui, model));
    let right = ui.scope_builder(place(right), |ui| words(ui, model, out));
    let bottom = left
        .response
        .rect
        .bottom()
        .max(right.response.rect.bottom());
    ui.advance_cursor_after_rect(Rect::from_min_max(area.min, pos2(area.right(), bottom)));
}

/// Части песни и их аккорды, такт на аккорд. Пока играет, видно, где мы.
fn form(ui: &mut Ui, model: &Model) {
    let l = model.lang();
    heading(ui, texts::form(l));
    let p = Palette::of(ui);
    let now = model.playing_beat().and_then(|beat| {
        let cycle = model.part.score().get(model.cycle())?;
        Some((cycle.section, (beat / 4.0) as usize))
    });
    ui.spacing_mut().item_spacing.y = 2.0;
    for (number, section) in model.part.song().sections().iter().enumerate() {
        let size = vec2(ui.available_width().min(FORM), 30.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let name = texts::section(l, &section.name);
        let times = format!("× {}", section.cycles.len());
        let chords = section.chords.map(|chord| chord.name());
        response.widget_info(|| {
            let text = format!("{name}: {}, {times}", chords.join(", "));
            WidgetInfo::labeled(Role::Label, true, text)
        });
        let painter = ui.painter();
        let here = now.filter(|(section, _)| *section == number);
        if here.is_some() {
            painter.rect_filled(rect, RADIUS, p.soft);
        }
        let write = |x: f32, text: &str, font, color: Color32| {
            let at = pos2(rect.left() + x, rect.center().y);
            painter.text(at, Align2::LEFT_CENTER, text, font, color);
        };
        write(8.0, &name, theme::body(16.0), p.ink);
        for (bar, chord) in chords.into_iter().enumerate() {
            let sounds = here.is_some_and(|(_, now)| now == bar);
            let color = if sounds { p.hit } else { p.ink };
            write(124.0 + 56.0 * bar as f32, chord, theme::bold(17.0), color);
        }
        write(356.0, &times, theme::body(16.0), p.dim);
    }
}

fn words(ui: &mut Ui, model: &Model, out: &mut Vec<Message>) {
    let l = model.lang();
    let text = &model.words().text;
    let lines = sheet::parse(text);
    let (has_bare, has_chords) = sheet::marks(&lines);
    let is_empty = lines.is_empty();
    let editing = model.writing || is_empty;
    let title = ui.horizontal_wrapped(|ui| {
        let title = ui.label(RichText::new(texts::words(l)).font(theme::head(25.0)));
        if !is_empty {
            let change = if editing {
                l.pick("Готово", "Done")
            } else {
                l.pick("Правити", "Edit")
            };
            if button(ui, Look::Plain, true, change).clicked() {
                out.push(Message::Write(!editing));
            }
        }
        if has_bare {
            let arrange = l.pick("Розставити акорди", "Place chords");
            if button(ui, Look::Plain, true, arrange).clicked() {
                out.push(Message::ArrangeChords);
            }
        }
        if has_chords && editing {
            let strip = l.pick("Прибрати акорди", "Remove chords");
            if button(ui, Look::Plain, true, strip).clicked() {
                out.push(Message::RemoveChords);
            }
        }
        title.id
    });
    for misfit in &model.subtitles().misfits {
        let name = model.part.song().sections().get(misfit.section);
        let name = name.map_or_else(String::new, |section| texts::section(l, &section.name));
        note(ui, texts::misfit(l, &name, misfit));
    }
    if !editing {
        for line in &lines {
            self::line(ui, line);
        }
        return;
    }
    note(
        ui,
        l.pick(
            "Тексту пісні в програмі немає: він захищений авторським правом. Встав свій сюди, він \
             лишиться тільки на цьому комп'ютері. Акорд пиши у дужках перед складом, на якому \
             його береш: [Em]. Рядок акордів над рядком слів теж підходить. Один акорд це один \
             такт: за ними субтитри знають, що на якому співати. «Розставити акорди» ділить їх порівну, \
             точне місце поправ на слух. Щоб текст підхоплювався сам і на іншому комп'ютері, \
             поклади його у файл words.txt поруч із програмою.",
            "The program does not include the lyrics: they are under copyright. Paste your own \
             here, they stay on this computer only. Write a chord in brackets before the syllable \
             it falls on: [Em]. A line of chords above a line of words works too. One chord is one \
             bar: this is how the subtitles know what to sing on it. “Place chords” spreads them \
             evenly, adjust the exact spots by ear. To have the text picked up by itself on another \
             computer too, put it into words.txt next to the program.",
        ),
    );
    let mut text = text.clone();
    let hint = l.pick(
        "[Куплет 1]\n[Em]перша половина [C]рядка\n[G]друга половина [D/F#]рядка",
        "[Verse 1]\n[Em]first half of [C]the line\n[G]second half of [D/F#]the line",
    );
    // Имя постоянное: иначе поле теряет курсор, когда над ним появляется новая строка
    let field = TextEdit::multiline(&mut text)
        .id(Id::unique("текст песни"))
        .desired_width(f32::INFINITY)
        .desired_rows(12)
        .char_limit(sheet::LIMIT)
        .hint_text(hint);
    let field = ui.add(field).labelled_by(title.inner);
    if field.changed() {
        out.push(Message::Words(text));
    }
}

/// Строка текста: слова, над ними аккорды. Не влезла: переносится по словам.
fn line(ui: &mut Ui, line: &Line) {
    let p = Palette::of(ui);
    let pieces = match line {
        Line::Blank => {
            ui.add_space(8.0);
            return;
        }
        Line::Title(name) => {
            ui.label(RichText::new(name).font(theme::bold(16.0)).color(p.dim));
            return;
        }
        Line::Row(pieces) => pieces,
    };
    let above = if pieces.iter().any(|p| p.chord.is_some()) {
        20.0
    } else {
        0.0
    };
    let painter = ui.painter().clone();
    let laid: Vec<_> = pieces
        .iter()
        .map(|Piece { chord, words }| {
            let words = painter.layout_no_wrap(words.clone(), theme::body(17.0), p.ink);
            let chord = chord
                .as_ref()
                .map(|c| painter.layout_no_wrap(c.clone(), theme::bold(16.0), p.hit));
            let least = chord.as_ref().map_or(0.0, |c| c.size().x + 8.0);
            (words.size().x.max(least), chord, words)
        })
        .collect();
    // Где начинается каждый кусок
    let (width, tall) = (ui.available_width(), above + 24.0);
    let (mut x, mut y) = (0.0, 0.0);
    let mut places = Vec::new();
    for (wide, ..) in &laid {
        if x > 0.0 && x + wide > width {
            (x, y) = (0.0, y + tall);
        }
        places.push(vec2(x, y));
        x += wide;
    }
    let (rect, response) = ui.allocate_exact_size(vec2(width, y + tall), Sense::hover());
    response.widget_info(|| {
        let spoken = pieces.iter().map(|Piece { chord, words }| match chord {
            Some(chord) => format!("[{chord}] {words}"),
            None => words.clone(),
        });
        WidgetInfo::labeled(Role::Label, true, spoken.collect::<String>())
    });
    for ((_, chord, words), place) in laid.into_iter().zip(places) {
        let at = rect.min + place;
        if let Some(chord) = chord {
            painter.galley(at, chord, p.hit);
        }
        painter.galley(at + vec2(0.0, above), words, p.ink);
    }
}
