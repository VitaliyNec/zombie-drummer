//! Кнопки и полосы, общие для всего окна.

use eframe::egui::accesskit::Role;
use eframe::egui::{
    Align2, Color32, CursorIcon, Frame, Margin, Response, RichText, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, vec2,
};

use super::theme::{self, DEEP_RED, Palette, RADIUS, WHITE};

/// Ширина содержимого, дальше растут только поля.
const WIDEST: f32 = 1240.0;
/// Поля кнопки слева и справа вместе.
const PADDING: f32 = 32.0;
const TALL: f32 = 38.0;

/// Вид кнопки.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    Plain,
    /// Главная кнопка красного поля.
    White,
    /// Остальные кнопки красного поля.
    Outline,
}

pub fn button(ui: &mut Ui, look: Look, enabled: bool, text: &str) -> Response {
    let p = Palette::of(ui);
    let (fill, edge, ink) = match look {
        Look::Plain => (p.back, p.line, p.ink),
        Look::White => (WHITE, WHITE, DEEP_RED),
        Look::Outline => (Color32::TRANSPARENT, WHITE, WHITE),
    };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), theme::bold(16.0), ink);
    let size = vec2(galley.size().x + PADDING, TALL);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, text));
    let mut painter = ui.painter().clone();
    if !enabled {
        painter.multiply_opacity(0.45);
    }
    painter.rect(
        rect,
        RADIUS,
        fill,
        Stroke::new(2.0, edge),
        StrokeKind::Inside,
    );
    if enabled && response.hovered() {
        painter.rect_filled(rect, RADIUS, ink.gamma_multiply(0.1));
    }
    painter.galley(rect.center() - galley.size() / 2.0, galley, ink);
    let ring = if look == Look::Plain { p.ink } else { WHITE };
    focus_ring(ui, &response, ring);
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Сколько места займёт кнопка.
pub fn button_width(ui: &Ui, text: &str) -> f32 {
    let font = theme::bold(16.0);
    let galley = ui.painter().layout_no_wrap(text.into(), font, WHITE);
    galley.size().x + PADDING
}

/// Рамка вокруг того, что выбрано с клавиатуры.
pub fn focus_ring(ui: &Ui, response: &Response, color: Color32) {
    if response.has_focus() {
        let stroke = Stroke::new(3.0, color);
        let rect = response.rect.expand(3.0);
        ui.painter()
            .rect_stroke(rect, RADIUS, stroke, StrokeKind::Outside);
    }
}

/// Половина переключателя.
pub fn segment(ui: &mut Ui, on: bool, width: f32, text: &str) -> Response {
    let p = Palette::of(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(width, TALL), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, text));
    let (fill, edge, ink) = if on {
        (p.ink, p.ink, p.back)
    } else {
        (p.back, p.line, p.ink)
    };
    let stroke = Stroke::new(2.0, edge);
    ui.painter()
        .rect(rect, RADIUS, fill, stroke, StrokeKind::Inside);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        theme::bold(16.0),
        ink,
    );
    focus_ring(ui, &response, p.hit);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Полоса во всю ширину окна со своим фоном.
pub fn band<R>(ui: &mut Ui, fill: Color32, height: i8, content: impl FnOnce(&mut Ui) -> R) -> R {
    let side = ((ui.available_width() - WIDEST) / 2.0).clamp(20.0, 120.0) as i8;
    let frame = Frame::new()
        .fill(fill)
        .inner_margin(Margin::symmetric(side, height));
    let show = |ui: &mut Ui| {
        ui.take_available_width();
        content(ui)
    };
    frame.show(ui, show).inner
}

pub fn heading(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).font(theme::head(25.0)));
}

/// Мелкая пояснительная надпись.
pub fn note(ui: &mut Ui, text: impl Into<String>) {
    let dim = Palette::of(ui).dim;
    ui.label(RichText::new(text).font(theme::body(14.0)).color(dim));
}
