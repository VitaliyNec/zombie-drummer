//! Подсказка гитаристу на красном поле: идёт отсчёт, пора вступать, играй дальше.
//!
//! Гитара в кружке бледная, пока барабанщик считает, и загорается, когда пора играть.

use eframe::egui::accesskit::Role;
use eframe::egui::emath::Rot2;
use eframe::egui::{
    Align2, Color32, Painter, Pos2, Sense, Shape, Stroke, Ui, WidgetInfo, pos2, vec2,
};
use zd_core::metronome::Pulse;

use super::metronome::flash;
use super::theme::{self, Palette, WHITE};
use crate::lang::Lang;
use crate::model::Cue;
use crate::texts;

/// Столько же занимают заголовок и подсказка, на месте которых это стоит.
const TALL: f32 = 96.0;
const RADIUS: f32 = 42.0;
/// Насколько кружок растёт на каждую долю.
const BOUNCE: f32 = 4.0;
/// Цифры отсчёта и расстояние между ними.
const DIGIT: f32 = 40.0;
const APART: f32 = 46.0;

/// `pulse`: `None`, если метроном выключен или анимация в Windows запрещена.
pub fn show(ui: &mut Ui, l: Lang, cue: Cue, pulse: Option<&Pulse>) {
    let red = Palette::of(ui).red;
    let faint = red.lerp_to_gamma(WHITE, 0.45);
    let size = vec2(ui.available_width(), TALL);
    let (area, response) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    let center = area.left_center() + vec2(RADIUS + BOUNCE, 0.0);
    if let Cue::Count(_) = cue {
        painter.circle_stroke(center, RADIUS, Stroke::new(3.0, faint));
        guitar(painter, center, RADIUS, faint, red);
    } else {
        let radius = RADIUS + BOUNCE * pulse.map_or(0.0, flash);
        painter.circle_filled(center, radius, WHITE);
        guitar(painter, center, radius, red, WHITE);
    }

    let (title, hint) = texts::cue(l, cue);
    let left = area.left() + 2.0 * (RADIUS + BOUNCE) + 18.0;
    let middle = pos2(left, area.center().y + 6.0);
    let room = area.right() - left;
    if let Cue::Count(now) = cue {
        for beat in 0..4 {
            let is_now = now == Some(beat);
            painter.text(
                middle + vec2(beat as f32 * APART, 0.0),
                Align2::LEFT_BOTTOM,
                beat + 1,
                theme::head(DIGIT),
                if is_now { WHITE } else { faint },
            );
        }
    } else {
        line(painter, middle, Align2::LEFT_BOTTOM, title, 34.0, room);
    }
    line(painter, middle, Align2::LEFT_TOP, hint, 18.0, room);
    let spoken = format!("{title}. {hint}");
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, &spoken));
}

/// Строка в один ряд: в узком окне буквы мельче.
fn line(painter: &Painter, at: Pos2, side: Align2, text: &str, size: f32, room: f32) {
    let font = |size| {
        if size > 20.0 {
            theme::head(size)
        } else {
            theme::body(size)
        }
    };
    let wide = painter.layout_no_wrap(text.into(), font(size), WHITE);
    let fits = (room / wide.size().x).min(1.0);
    painter.text(at, side, text, font((size * fits).floor()), WHITE);
}

/// Гитара грифом вверх и вправо внутри круга. `back`: цвет розетки, порожка и струн.
fn guitar(painter: &Painter, center: Pos2, radius: f32, color: Color32, back: Color32) {
    let scale = radius / 60.0;
    let turn = Rot2::from_angle(-0.7);
    // Рисунок лежит вдоль оси X: дека слева, гриф справа
    let at = |x: f32, y: f32| center + turn * (vec2(x + 2.0, y) * scale);
    let circle = |x: f32, r: f32, color| painter.circle_filled(at(x, 0.0), r * scale, color);
    let bar = |from: (f32, f32), to: (f32, f32), color| {
        let ((x1, half1), (x2, half2)) = (from, to);
        let points = vec![at(x1, -half1), at(x2, -half2), at(x2, half2), at(x1, half1)];
        painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
    };
    circle(-27.0, 21.0, color);
    circle(1.0, 15.5, color);
    bar((-20.0, 16.0), (0.0, 13.0), color);
    bar((10.0, 3.4), (42.0, 2.6), color);
    bar((41.0, 4.2), (54.0, 6.0), color);
    for (x, side) in [(45.0, -1.0), (50.0, -1.0), (45.0, 1.0), (50.0, 1.0)] {
        painter.circle_filled(at(x, side * 7.6), 1.9 * scale, color);
    }
    circle(-3.0, 6.0, back);
    bar((-37.0, 8.0), (-34.0, 8.0), back);
    for y in [-1.3, 1.3] {
        let string = [at(-34.0, y), at(42.0, y)];
        painter.line_segment(string, Stroke::new(0.9 * scale, back));
    }
}
