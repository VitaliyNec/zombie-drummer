//! Проверка: что программа расслышала в каждом такте. Стоит на месте сетки партии.

use eframe::egui::accesskit::Role;
use eframe::egui::{
    Align2, Color32, Painter, Rangef, Rect, Sense, Stroke, Ui, WidgetInfo, pos2, vec2,
};
use zd_core::chords::Chord;
use zd_core::song::STEPS;
use zd_core::time::Seconds;
use zd_core::trial::{Bar, Change, IN_TIME, Report, Strum};

use super::score::{HEAD, bars};
use super::theme::{self, Palette};
use super::widgets::{Look, band, button, button_width, heading, note};
use crate::lang::Lang;
use crate::model::{Message, Model};
use crate::texts;

/// Место одного аккорда в ряду «на что похоже».
const METER: f32 = 74.0;
/// Место лампочки, которая вспыхивает на каждый удар.
const LAMP: f32 = 84.0;
/// За столько секунд она гаснет.
const FADE: f64 = 0.3;
/// Полоса ударов стоит чуть правее края, чтобы удар на первую долю был виден целиком.
const INSET: f32 = 6.0;
/// Над ударами счёт долей, под ними лента аккордов.
const COUNT: f32 = 17.0;
const RIBBON: f32 = 22.0;
/// Половина цветного пятна под ударом, на котором сменился аккорд.
const HALO: f32 = 9.0;

pub fn show(ui: &mut Ui, model: &Model, report: &Report, out: &mut Vec<Message>) {
    let l = model.lang();
    let back = Palette::of(ui).back;
    band(ui, back, 10, |ui| {
        title(ui, model, report, out);
        bars(ui, |ui, number, rect| bar(ui, model, report, number, rect));
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(texts::trial(l, report));
        ui.label(texts::changes(l, report));
        ui.add_space(4.0);
        note(
            ui,
            l.pick(
                "Стовпчик це удар по струнах: що вищий, то гучніший, червоний стоїть повз \
                 шістнадцяту. Стрічка внизу це акорд, який звучить. Кольорова пляма під ударом \
                 це перехід: колір нового акорду. Сіре це прохідний удар, зазвичай відкриті струни, поки рука переставляється. \
                 Акордів програма знає чотири, будь-який інший вважатиме найсхожішим.",
                "A column is a strum: the taller, the louder, a red one is off the sixteenths. The \
                 ribbon below is the chord that sounds. A coloured patch under a strum is a change, \
                 in the colour of the new chord. Grey is a passing strum, usually open strings while the hand moves. The program knows \
                 four chords and takes any other for the closest one.",
            ),
        );
    });
}

fn title(ui: &mut Ui, model: &Model, report: &Report, out: &mut Vec<Message>) {
    let l = model.lang();
    let over = l.pick("Показати партію", "Show the part");
    ui.horizontal(|ui| {
        let check = l.pick("Перевірка", "Check");
        heading(ui, format!("{check}. {}", texts::place(model)));
        let gap = ui.spacing().item_spacing.x;
        let closing = if model.is_idle() {
            button_width(ui, over) + gap
        } else {
            0.0
        };
        let meters = LAMP + METER * Chord::COUNT as f32;
        // В узком окне похожесть не поместится, но аккорд виден и так
        let spare = ui.available_width() - closing - meters;
        ui.add_space(spare.max(0.0));
        if spare >= 0.0 {
            now(ui, model, report);
        }
        if model.is_idle() && button(ui, Look::Plain, true, over).clicked() {
            out.push(Message::TrialOver);
        }
    });
}

/// Что слышно прямо сейчас: вспышка на каждый удар и похожесть на аккорды.
fn now(ui: &mut Ui, model: &Model, report: &Report) {
    let p = Palette::of(ui);
    let l = model.lang();
    let size = vec2(LAMP + METER * Chord::COUNT as f32, 34.0);
    let (area, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| {
        let name = l.pick("Схожість на акорди", "Likeness to chords");
        WidgetInfo::labeled(Role::Label, true, name)
    });
    let painter = ui.painter();
    let since = report.last_strum.zip(model.live.at);
    let lit = since.map_or(0.0, |(strum, now)| 1.0 - (now - strum).0 / FADE);
    let color = p.line.lerp_to_gamma(p.hit, lit.clamp(0.0, 1.0) as f32);
    let lamp = pos2(area.left() + 8.0, area.top() + 10.0);
    painter.circle_filled(lamp, 7.0, color);
    painter.text(
        lamp + vec2(13.0, 0.0),
        Align2::LEFT_CENTER,
        l.pick("удар", "strum"),
        theme::bold(14.0),
        p.dim,
    );
    for chord in Chord::ALL {
        let left = area.left() + LAMP + chord.index() as f32 * METER;
        let sounds = report.chord == Some(chord);
        painter.text(
            pos2(left, area.top()),
            Align2::LEFT_TOP,
            chord.name(),
            theme::bold(14.0),
            if sounds { p.ink } else { p.dim },
        );
        let rail = Rect::from_min_size(pos2(left, area.bottom() - 9.0), vec2(METER - 12.0, 7.0));
        painter.rect_filled(rail, 3.5, p.line);
        let mut fill = rail;
        let likeness = report.scores[chord.index()] * chord.handicap() as f32;
        fill.set_width(rail.width() * likeness.clamp(0.0, 1.0));
        painter.rect_filled(fill, 3.5, paint_of(chord).0);
    }
}

/// Цвет аккорда и цвет надписи на нём. Одинаковы в обеих темах.
fn paint_of(chord: Chord) -> (Color32, Color32) {
    let dark = Color32::from_rgb(27, 15, 17);
    match chord {
        Chord::Em => (Color32::from_rgb(47, 109, 179), Color32::WHITE),
        Chord::C => (Color32::from_rgb(232, 172, 48), dark),
        Chord::G => (Color32::from_rgb(38, 131, 90), Color32::WHITE),
        Chord::DFsharp => (Color32::from_rgb(130, 84, 178), Color32::WHITE),
    }
}

fn bar(ui: &Ui, model: &Model, report: &Report, number: usize, area: Rect) {
    let p = Palette::of(ui);
    let l = model.lang();
    let Some(cycle) = model.part.score().get(model.cycle()) else {
        return;
    };
    let expected = cycle.chords[number];
    let bar = report.bar(number);
    let change = bar.and_then(|bar| report.change_in(bar));
    let change = change.map(|change| (change, report.late(change)));
    let said = texts::trial_bar(l, number, expected, bar, change);
    let response = ui.interact(
        area,
        ui.scope_id().with(("проверка", number)),
        Sense::hover(),
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));

    let painter = ui.painter();
    let name = painter.text(
        area.left_top(),
        Align2::LEFT_TOP,
        expected.name(),
        theme::head(28.0),
        p.ink,
    );
    let (text, color) = match bar.and_then(|bar| Some((bar.heard()?, bar.is_right()?))) {
        None => (l.pick("чекаю", "waiting").into(), p.dim),
        Some((chord, right)) => {
            let late = change.and_then(|(_, late)| late);
            let in_time = late.is_none_or(|late| late.0.abs() <= IN_TIME.0);
            let color = if right && in_time { p.dim } else { p.hit };
            let room = area.right() - name.right() - 10.0;
            let text = heard(painter, room, l, (chord, right), change);
            (text, color)
        }
    };
    let below = pos2(name.right() + 10.0, name.bottom() - 4.0);
    painter.text(below, Align2::LEFT_BOTTOM, text, theme::bold(15.0), color);

    let lane = Rect::from_min_max(area.min + vec2(0.0, HEAD), area.max);
    painter.rect_filled(lane, 0.0, p.soft);
    let inner = lane.shrink2(vec2(INSET, 0.0));
    let x = |beat: f64| inner.left() + beat as f32 / 4.0 * inner.width();
    let middle = Rangef::new(lane.top() + COUNT, lane.bottom() - RIBBON);
    for step in 0..=STEPS {
        let width = if step % 4 == 0 { 1.5 } else { 0.5 };
        let at = x(step as f64 / 4.0);
        painter.vline(at, middle, Stroke::new(width, p.line));
        if step < STEPS && step % 2 == 0 {
            let on_beat = step % 4 == 0;
            let text = match on_beat {
                true => (step / 4 + 1).to_string(),
                false => texts::half(l, step).into(),
            };
            let place = pos2(at, lane.top() + 1.0);
            painter.text(place, Align2::CENTER_TOP, text, theme::bold(12.0), p.dim);
        }
    }
    if let Some(bar) = bar {
        ribbon(painter, report, bar, lane, x, p);
        // Удар, на котором сменился аккорд, стоит на пятне цвета нового аккорда
        for (at, chord) in report.changes_inside(bar) {
            let halo = Rangef::new(x(at) - HALO, x(at) + HALO);
            let halo = Rect::from_x_y_ranges(halo, middle).intersect(lane);
            painter.rect_filled(halo, 0.0, paint_of(chord).0.gamma_multiply(0.6));
        }
        for strum in &bar.strums {
            let tall = middle.span() * (0.2 + 0.8 * strum.strength.clamp(0.0, 1.0) as f32);
            let foot = pos2(x(strum.at), middle.max);
            let color = if is_between(strum) { p.hit } else { p.ink };
            let stick = Rect::from_min_max(foot - vec2(2.5, tall), foot + vec2(2.5, 0.0));
            painter.rect_filled(stick, 1.0, color);
        }
    }
    let at = model.playing_beat().map(|at| at - (number * 4) as f64);
    if let Some(at) = at.filter(|at| (0.0..4.0).contains(at)) {
        painter.vline(x(at), lane.y_range().expand(3.0), Stroke::new(3.0, p.hit));
    }
}

/// Подпись такта. В тесном окне остаётся только опоздание: сам переход виден на ленте.
pub fn heard(
    painter: &Painter,
    room: f32,
    l: Lang,
    (chord, right): (Chord, bool),
    change: Option<(&Change, Option<Seconds>)>,
) -> String {
    let text = texts::heard_in_bar(l, chord, right, change);
    let size = painter.layout_no_wrap(text.clone(), theme::bold(15.0), Color32::WHITE);
    match change.and_then(|(_, late)| late) {
        Some(late) if right && size.size().x > room => texts::late_by(l, late),
        _ => text,
    }
}

/// Какой аккорд когда звучал. Граница цвета это миг перехода.
fn ribbon(
    painter: &Painter,
    report: &Report,
    bar: &Bar,
    lane: Rect,
    x: impl Fn(f64) -> f32,
    p: &Palette,
) {
    let y = Rangef::new(lane.bottom() - RIBBON, lane.bottom());
    for piece in report.pieces(bar) {
        let left = if piece.from <= 0.0 {
            lane.left()
        } else {
            x(piece.from)
        };
        let right = if piece.to >= 3.95 {
            lane.right()
        } else {
            x(piece.to)
        };
        let rect = Rect::from_x_y_ranges(Rangef::new(left, right), y);
        let Some(chord) = piece.chord else {
            painter.rect_filled(rect, 0.0, p.dim.gamma_multiply(0.45));
            continue;
        };
        let (fill, ink) = paint_of(chord);
        painter.rect_filled(rect, 0.0, fill);
        let name = painter.layout_no_wrap(chord.name().into(), theme::bold(14.0), ink);
        if name.size().x + 8.0 < rect.width() {
            let at = pos2(left + 6.0, rect.center().y - name.size().y / 2.0);
            painter.galley(at, name, ink);
        }
    }
}

/// Удар ближе к середине между шестнадцатыми, чем к любой из них.
fn is_between(strum: &Strum) -> bool {
    let step = strum.at * 4.0;
    (step - step.round()).abs() > 0.25
}
