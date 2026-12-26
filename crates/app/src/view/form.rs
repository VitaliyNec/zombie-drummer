//! Форма песни: части и круги, переход между ними.

use eframe::egui::accesskit::Role;
use eframe::egui::{
    Align2, Color32, ComboBox, CornerRadius, CursorIcon, DragValue, Painter, Rect, RichText, Sense,
    Stroke, StrokeKind, TextStyle, Ui, WidgetInfo, WidgetText, pos2, vec2,
};

use super::theme::{self, Palette};
use super::widgets::{Look, band, button, focus_ring};
use crate::lang::Lang;
use crate::model::{Message, Model, Topic};
use crate::settings::TEMPO;
use crate::texts;

const CIRCLE: f32 = 32.0;
const NEAR: f32 = 4.0;
const APART: f32 = 14.0;
const LABEL: f32 = 20.0;
const TALL: f32 = 34.0;

/// Часть песни на экране: имя и номера её кругов в форме.
struct Section {
    name: String,
    cycles: Vec<usize>,
    /// Уже этого часть не сделать: не влезет имя.
    narrowest: f32,
}

pub fn show(ui: &mut Ui, model: &Model, out: &mut Vec<Message>) {
    let l = model.lang();
    let soft = Palette::of(ui).soft;
    band(ui, soft, 8, |ui| {
        let sections = sections(ui, model);
        for row in rows(&sections, ui.available_width()) {
            show_row(ui, model, row, out);
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if button(
                ui,
                Look::Plain,
                true,
                l.pick("Частина назад", "Section back"),
            )
            .clicked()
            {
                out.push(Message::Section(-1));
            }
            if button(
                ui,
                Look::Plain,
                true,
                l.pick("Частина вперед", "Section forward"),
            )
            .clicked()
            {
                out.push(Message::Section(1));
            }
            let mut repeat = model.settings.repeat;
            let text = l.pick("Повторювати частину", "Repeat section");
            if ui.checkbox(&mut repeat, RichText::new(text)).changed() {
                out.push(Message::Repeat(repeat));
            }
            metronome(ui, model, out);
            subtitles(ui, model, out);
            let mut record = model.settings.record;
            let text = l.pick("Запис", "Record");
            let record_box = ui.checkbox(&mut record, RichText::new(text));
            if record_box.changed() {
                out.push(Message::Record(record));
            }
            record_box.on_hover_text(l.pick(
                "Записувати гітару, голос і барабани разом у файл",
                "Record the guitar, the voice and the drums into one file",
            ));
            let help = button(ui, Look::Plain, true, texts::help(l));
            if help.on_hover_text("F1").clicked() {
                out.push(Message::Help(Some(Topic::Chords)));
            }
            languages(ui, l, out);
        });
    });
}

/// Включатель субтитров. Пока текста нет, ведёт туда, где его вставляют.
fn subtitles(ui: &mut Ui, model: &Model, out: &mut Vec<Message>) {
    let l = model.lang();
    let has_words = !model.subtitles().is_empty();
    let mut on = model.settings.subtitles && has_words;
    let name = l.pick("Субтитри", "Subtitles");
    let label = ui.checkbox(&mut on, RichText::new(name));
    if label.changed() {
        out.push(Message::Subtitles(on));
    }
    if !has_words {
        label.on_hover_text(l.pick(
            "Спершу встав текст пісні: «Довідка», «Пісня»",
            "Paste the lyrics first: “Help”, “Song”",
        ));
    }
}

/// Список языков у правого края. Названы каждый на себе самом: так свой найдёт любой.
fn languages(ui: &mut Ui, current: Lang, out: &mut Vec<Message>) {
    const WIDE: f32 = 140.0;
    let name = WidgetText::from(current.pick("Мова", "Language"));
    let name = name.into_galley(ui, None, f32::INFINITY, TextStyle::Body);
    let taken = name.size().x + ui.spacing().item_spacing.x + WIDE;
    let spare = ui.available_size_before_wrap().x - taken;
    if spare > 0.0 {
        ui.add_space(spare);
    }
    let label = ui.label(name);
    let list = ComboBox::from_id_salt("язык")
        .width(WIDE)
        .selected_text(RichText::new(current.name()).font(theme::bold(16.0)))
        .show_ui(ui, |ui| {
            for lang in Lang::ALL {
                let choice = ui.selectable_label(lang == current, lang.name());
                if choice.clicked() && lang != current {
                    out.push(Message::Language(lang));
                }
            }
        });
    let ink = Palette::of(ui).ink;
    focus_ring(ui, &list.response.labelled_by(label.id), ink);
}

/// Включатель и темп. Темп тот же, что «Твой темп примерно» в настройках.
fn metronome(ui: &mut Ui, model: &Model, out: &mut Vec<Message>) {
    let l = model.lang();
    let mut on = model.settings.metronome;
    let name = l.pick("Метроном", "Metronome");
    let label = ui.checkbox(&mut on, RichText::new(name));
    if label.changed() {
        out.push(Message::Metronome(on));
    }
    let mut tempo = model.settings.tempo;
    let field = DragValue::new(&mut tempo)
        .range(TEMPO)
        .speed(0.25)
        .suffix(" BPM");
    let field = ui.add(field).labelled_by(label.id);
    let ink = Palette::of(ui).ink;
    focus_ring(ui, &field, ink);
    if field.changed() {
        out.push(Message::Tempo(tempo));
    }
    field.on_hover_text(l.pick(
        "Потягни ліворуч чи праворуч або клацни й впиши число",
        "Drag left or right, or click and type a number",
    ));
}

fn sections(ui: &Ui, model: &Model) -> Vec<Section> {
    let cycles = model.part.score().cycles();
    let own = |number| {
        (0..cycles.len())
            .filter(|&i| cycles[i].section == number)
            .collect::<Vec<_>>()
    };
    model
        .part
        .song()
        .sections()
        .iter()
        .enumerate()
        .map(|(number, section)| {
            let cycles = own(number);
            let n = cycles.len() as f32;
            let section_name = texts::section(model.lang(), &section.name);
            let name = ui.painter().layout_no_wrap(
                section_name.clone(),
                theme::bold(14.0),
                Color32::WHITE,
            );
            Section {
                name: section_name,
                narrowest: (n * (CIRCLE + NEAR) - NEAR).max(name.size().x),
                cycles,
            }
        })
        .collect()
}

/// Раскладывает части по строкам, сколько влезет.
fn rows(sections: &[Section], width: f32) -> Vec<&[Section]> {
    let mut rows = Vec::new();
    let mut rest = sections;
    while !rest.is_empty() {
        let mut taken = 0.0;
        let fits = rest
            .iter()
            .take_while(|s| {
                taken += s.narrowest + APART;
                taken - APART <= width
            })
            .count()
            .max(1);
        let (row, tail) = rest.split_at(fits);
        rows.push(row);
        rest = tail;
    }
    rows
}

fn show_row(ui: &mut Ui, model: &Model, row: &[Section], out: &mut Vec<Message>) {
    let width = ui.available_width();
    let (area, _) = ui.allocate_exact_size(vec2(width, LABEL + TALL), Sense::hover());
    let taken: f32 = row.iter().map(|s| s.narrowest + APART).sum::<f32>() - APART;
    let count: usize = row.iter().map(|s| s.cycles.len()).sum();
    // Свободное место делится поровну между кругами, но растягивать их без меры некрасиво
    let spare = ((width - taken) / count.max(1) as f32).clamp(0.0, 26.0);
    let ink = Palette::of(ui).ink;
    let mut x = area.left();
    for section in row {
        let n = section.cycles.len() as f32;
        let own = section.narrowest + spare * n;
        ui.painter().text(
            pos2(x, area.top()),
            Align2::LEFT_TOP,
            &section.name,
            theme::bold(14.0),
            ink,
        );
        let wide = ((own + NEAR) / n - NEAR).min(60.0);
        for (i, &cycle) in section.cycles.iter().enumerate() {
            let left = x + i as f32 * (wide + NEAR);
            let rect = Rect::from_min_size(pos2(left, area.top() + LABEL), vec2(wide, TALL));
            circle(ui, model, rect, &section.name, i, cycle, out);
        }
        x += own + APART;
    }
}

fn circle(
    ui: &Ui,
    model: &Model,
    rect: Rect,
    section: &str,
    index: usize,
    cycle: usize,
    out: &mut Vec<Message>,
) {
    let p = Palette::of(ui);
    let response = ui.interact(rect, ui.scope_id().with(("круг", cycle)), Sense::click());
    let (on, next) = (model.cycle() == cycle, model.queued() == Some(cycle));
    response.widget_info(|| {
        let (round, state) = model
            .lang()
            .pick(("коло", ", наступне"), ("round", ", next"));
        let state = if next { state } else { "" };
        let label = format!("{section}, {round} {}{state}", index + 1);
        WidgetInfo::selected(Role::Button, true, on, label)
    });
    let radius = CornerRadius::same(5);
    let (fill, ink) = match (on, next) {
        (true, _) => (p.red, Color32::WHITE),
        (false, true) => (p.back, p.ink),
        (false, false) => (p.back, p.dim),
    };
    let painter = ui.painter();
    painter.rect_filled(rect, radius, fill);
    if next {
        dashed(painter, rect.shrink(1.0), Stroke::new(2.0, p.hit));
    } else if !on {
        let edge = if response.hovered() { p.dim } else { p.line };
        painter.rect_stroke(rect, radius, Stroke::new(2.0, edge), StrokeKind::Inside);
    }
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        index + 1,
        theme::bold(15.0),
        ink,
    );
    focus_ring(ui, &response, p.ink);
    if response.clicked() {
        out.push(Message::Jump(cycle));
    }
    response.on_hover_cursor(CursorIcon::PointingHand);
}

/// Пунктирная рамка: круг ждёт своей очереди.
fn dashed(painter: &Painter, rect: Rect, stroke: Stroke) {
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
        rect.left_top(),
    ];
    painter.extend(eframe::egui::Shape::dashed_line(&corners, stroke, 5.0, 4.0));
}
