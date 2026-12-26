//! Пробник 3а: сетка 4×16×6 и двигающиеся руки на egui. Запуск: ui-egui.exe [масштаб]. Закроется сам через 23 с.
use common::{BARS, CHORDS, LANES, Meter, arms};
use eframe::{NativeOptions, egui::{self, Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, pos2, vec2}};

const INK: Color32 = Color32::from_rgb(27, 15, 17);
const HIT: Color32 = Color32::from_rgb(200, 30, 45);
const RED: Color32 = Color32::from_rgb(176, 24, 38);

fn board(p: &Painter, area: Rect) {
    let (bar_w, row) = ((area.width() - 70.0) / 4.0, (area.height() - 30.0) / 6.0);
    for (l, name) in LANES.iter().enumerate() {
        p.text(pos2(area.left(), area.top() + 30.0 + (l as f32 + 0.5) * row), Align2::LEFT_CENTER, name, FontId::proportional(15.0), INK);
    }
    for (b, lanes) in BARS.iter().enumerate() {
        let x0 = area.left() + 70.0 + b as f32 * bar_w;
        let cell = (bar_w - 10.0) / 16.0;
        p.text(pos2(x0, area.top()), Align2::LEFT_TOP, CHORDS[b], FontId::proportional(20.0), INK);
        for (l, steps) in lanes.iter().enumerate() {
            let y0 = area.top() + 30.0 + l as f32 * row;
            let shade = if l % 2 == 0 { Color32::from_gray(238) } else { Color32::from_gray(250) };
            p.rect_filled(Rect::from_min_size(pos2(x0, y0), vec2(cell * 16.0, row)), 0.0, shade);
            for (s, ch) in steps.chars().enumerate() {
                let c = pos2(x0 + (s as f32 + 0.5) * cell, y0 + row / 2.0);
                let r = if ch.is_uppercase() { 5.5 } else { 4.5 };
                p.vline(x0 + s as f32 * cell, y0..=y0 + row, Stroke::new(if s % 4 == 0 { 1.3 } else { 0.4 }, Color32::from_gray(150)));
                match (ch, l) {
                    ('.', _) => {}
                    ('o' | 'O', _) => { p.circle_stroke(c, r, Stroke::new(1.8, INK)); }
                    (_, 0 | 1) => for d in [1.0, -1.0] { p.line_segment([c - vec2(r, r * d), c + vec2(r, r * d)], Stroke::new(1.8, HIT)); },
                    _ => { p.circle_filled(c, r, HIT); }
                }
            }
        }
    }
}

fn head(p: &Painter, area: Rect, beat: f32) {
    let bar_w = (area.width() - 70.0) / 4.0;
    let x = area.left() + 70.0 + (beat / 4.0).floor() * bar_w + (beat % 4.0) / 4.0 * (bar_w - 10.0);
    p.vline(x, area.top() + 30.0..=area.bottom(), Stroke::new(3.0, HIT));
}

fn drummer(p: &Painter, area: Rect, beat: f32) {
    p.rect_filled(area, 0.0, RED);
    p.text(area.left_top() + vec2(24.0, 24.0), Align2::LEFT_TOP, "Барабаны к Zombie", FontId::proportional(32.0), Color32::WHITE);
    p.text(area.left_top() + vec2(24.0, 80.0), Align2::LEFT_TOP, format!("Держу твой темп. Доля {}", (beat % 4.0) as u32 + 1), FontId::proportional(18.0), Color32::WHITE);
    let at = |q: [f32; 2]| -> Pos2 { pos2(area.left() + q[0] * area.width(), area.top() + q[1] * area.height()) };
    p.circle_filled(at([0.5, 0.18]), 30.0, Color32::from_rgb(230, 168, 130));
    p.rect_filled(Rect::from_center_size(at([0.5, 0.48]), vec2(area.width() * 0.16, area.height() * 0.44)), 12.0, INK);
    for [shoulder, elbow, wrist, tip] in arms(beat) {
        p.line_segment([at(shoulder), at(elbow)], Stroke::new(24.0, INK));
        p.line_segment([at(elbow), at(wrist)], Stroke::new(16.0, Color32::from_rgb(230, 168, 130)));
        p.line_segment([at(wrist), at(tip)], Stroke::new(5.0, Color32::from_rgb(255, 224, 166)));
    }
}

fn main() -> eframe::Result {
    let mut meter = Meter::new(if cfg!(feature = "wgpu") { "egui-wgpu" } else { "egui-glow" });
    let mut last = 0.0;
    let options = NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([1280.0, 900.0]), ..Default::default() };
    eframe::run_ui_native("Пробник egui", options, move |ui, _| {
        common::drawn();
        ui.ctx().set_zoom_factor(common::scale());
        let beat = meter.tick();
        last = beat.unwrap_or(last);
        let all = ui.max_rect();
        let (top, bottom) = all.split_top_bottom_at_fraction(0.5);
        ui.painter().rect_filled(all, 0.0, Color32::WHITE);
        drummer(ui.painter(), top, last);
        board(ui.painter(), bottom.shrink(20.0));
        head(ui.painter(), bottom.shrink(20.0), last);
        if beat.is_some() { ui.ctx().request_repaint(); }
    })
}
