//! Маятник слева от барабанщика: ровный темп, который видно и без звука.

use std::f64::consts::PI;

use eframe::egui::accesskit::Role;
use eframe::egui::epaint::{EllipseShape, PathShape};
use eframe::egui::{Color32, Id, Pos2, Rect, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use zd_core::metronome::Pulse;

use crate::model::Model;

use super::drummer::{GOLD, OLD_GOLD, OUTLINE, SHELL, SHELL_SHADE};

/// Ширина к высоте барабанщика. Высота рисунка та же, масштаб тоже.
pub const ASPECT: f32 = 128.0 / 366.0;
const SIZE: Rect = Rect {
    min: pos2(-64.0, 0.0),
    max: pos2(64.0, 366.0),
};
/// Ось маятника.
const PIVOT: Pos2 = pos2(0.0, 300.0);
const ROD: f32 = 210.0;
/// Крайнее отклонение, радианы.
const SWING: f32 = 0.27;
/// За столько долей гаснет вспышка.
const FADE: f64 = 0.35;

/// Отклонение от `-1` до `1`: на каждую долю маятник приходит в крайнее положение.
fn swing(pulse: &Pulse) -> f32 {
    -(pulse.beat.0 * PI).cos() as f32
}

/// Яркость вспышки на долю, `0..=1`.
pub fn flash(pulse: &Pulse) -> f32 {
    (1.0 - pulse.beat.0.rem_euclid(1.0) / FADE).max(0.0) as f32
}

/// `pulse`: `None`, если метроном выключен или игра не идёт. `moves`: анимация в Windows разрешена.
pub fn show(ui: &Ui, area: Rect, pulse: Option<&Pulse>, moves: bool, model: &Model) {
    let l = model.lang();
    let response = ui.interact(area, Id::unique("маятник"), Sense::hover());
    response.widget_info(|| {
        let name = l.pick("Маятник метронома", "Metronome pendulum");
        WidgetInfo::labeled(Role::Image, true, name)
    });
    if !model.settings.metronome {
        response.on_hover_text(l.pick(
            "Увімкни «Метроном» під колами пісні",
            "Turn on “Metronome” below the song rounds",
        ));
    }

    let scale = area.height() / SIZE.height();
    let at = |x: f32, y: f32| area.min + (pos2(x, y) - SIZE.min) * scale;
    let painter = ui.painter();
    let line = Stroke::new(3.0 * scale, OUTLINE);
    let shape = |points: &[(f32, f32)], fill: Color32, line: Stroke| {
        let points = points.iter().map(|&(x, y)| at(x, y)).collect();
        painter.add(PathShape::convex_polygon(points, fill, line));
    };

    let shadow = vec2(62.0, 7.0) * scale;
    painter.add(EllipseShape::filled(
        at(0.0, 358.0),
        shadow,
        Color32::from_black_alpha(60),
    ));
    shape(
        &[(-20.0, 118.0), (20.0, 118.0), (46.0, 312.0), (-46.0, 312.0)],
        SHELL,
        line,
    );
    shape(
        &[(8.0, 121.0), (18.0, 121.0), (43.0, 310.0), (20.0, 310.0)],
        SHELL_SHADE,
        Stroke::NONE,
    );

    let angle = pulse.filter(|_| moves).map_or(0.0, swing) * SWING;
    let along = |length: f32| {
        at(
            PIVOT.x + length * angle.sin(),
            PIVOT.y - length * angle.cos(),
        )
    };
    painter.line_segment([along(0.0), along(ROD)], Stroke::new(5.0 * scale, OUTLINE));
    let lit = pulse.map_or(0.0, flash);
    let weight = along(ROD * 0.72);
    painter.circle(
        weight,
        15.0 * scale,
        OLD_GOLD.lerp_to_gamma(GOLD, 0.4 + 0.6 * lit),
        line,
    );

    shape(
        &[(-54.0, 306.0), (54.0, 306.0), (58.0, 356.0), (-58.0, 356.0)],
        OUTLINE,
        line,
    );
    for beat in 0..4 {
        let is_now = pulse.is_some_and(|p| p.beat.0 >= 0.0 && p.count == beat);
        // Первая доля крупнее: по ней вступают
        let radius = if beat == 0 { 12.0 } else { 9.0 };
        let color = if is_now { GOLD } else { Color32::from_gray(96) };
        painter.circle_filled(at(-37.5 + 25.0 * beat as f32, 331.0), radius * scale, color);
    }
}

#[cfg(test)]
mod tests {
    use zd_core::time::Beat;

    use super::*;

    #[test]
    fn the_pendulum_turns_and_flashes_on_every_beat() {
        let pulse = |beat| Pulse {
            beat: Beat(beat),
            count: 0,
        };
        for beat in 0..8 {
            let beat = f64::from(beat);
            let side = swing(&pulse(beat));
            assert!((side.abs() - 1.0).abs() < 1e-6);
            assert!(
                (side + swing(&pulse(beat + 1.0))).abs() < 1e-6,
                "другая сторона"
            );
            assert!(swing(&pulse(beat + 0.5)).abs() < 1e-6, "посередине");
            assert!(flash(&pulse(beat)) > 0.99 && flash(&pulse(beat + 0.5)) == 0.0);
        }
    }
}
