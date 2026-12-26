//! Простой рисунок из линий, точек и подписей. Одинаково ложится и на экран, и в печать.

use std::fmt::Write as _;

use eframe::egui::{Align2, Color32, Painter, Pos2, Stroke, Vec2, pos2};

use crate::view::theme;

#[derive(Clone, PartialEq, Debug)]
enum Shape {
    Line {
        from: Pos2,
        to: Pos2,
        width: f32,
    },
    /// Закрашенный кружок с белой подписью внутри.
    Dot {
        at: Pos2,
        radius: f32,
        color: Color32,
        text: String,
    },
    Ring {
        at: Pos2,
        radius: f32,
    },
    /// Подпись, середина которой в этой точке.
    Text {
        at: Pos2,
        size: f32,
        text: String,
    },
}

#[derive(Clone, PartialEq, Debug)]
pub struct Drawing {
    pub size: Vec2,
    shapes: Vec<Shape>,
}

impl Drawing {
    pub fn new(size: Vec2) -> Self {
        Self {
            size,
            shapes: Vec::new(),
        }
    }

    pub fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32) {
        let (from, to) = (from.into(), to.into());
        self.shapes.push(Shape::Line { from, to, width });
    }

    pub fn dot(&mut self, at: (f32, f32), radius: f32, color: Color32, text: impl Into<String>) {
        self.shapes.push(Shape::Dot {
            at: at.into(),
            radius,
            color,
            text: text.into(),
        });
    }

    pub fn ring(&mut self, at: (f32, f32), radius: f32) {
        let at = at.into();
        self.shapes.push(Shape::Ring { at, radius });
    }

    pub fn text(&mut self, at: (f32, f32), size: f32, text: impl Into<String>) {
        let (at, text) = (at.into(), text.into());
        self.shapes.push(Shape::Text { at, size, text });
    }

    pub fn paint(&self, painter: &Painter, corner: Pos2, ink: Color32) {
        let place = |at: &Pos2| corner + at.to_vec2();
        let write = |at, size, text: &str, color| {
            painter.text(at, Align2::CENTER_CENTER, text, theme::bold(size), color);
        };
        for shape in &self.shapes {
            match shape {
                Shape::Line { from, to, width } => {
                    let ends = [place(from), place(to)];
                    painter.line_segment(ends, Stroke::new(*width, ink));
                }
                Shape::Dot {
                    at,
                    radius,
                    color,
                    text,
                } => {
                    painter.circle_filled(place(at), *radius, *color);
                    write(place(at), radius * 1.4, text, theme::WHITE);
                }
                Shape::Ring { at, radius } => {
                    painter.circle_stroke(place(at), *radius, Stroke::new(1.5, ink));
                }
                Shape::Text { at, size, text } => write(place(at), *size, text, ink),
            }
        }
    }

    pub fn svg(&self) -> String {
        let Vec2 { x, y } = self.size;
        let mut out = format!(r#"<svg viewBox="0 0 {x} {y}" width="{x}" height="{y}">"#);
        let write = |out: &mut String, at: &Pos2, size: f32, text: &str, fill: &str| {
            let _ = write!(
                out,
                r#"<text x="{}" y="{}" font-size="{size}" fill="{fill}">{}</text>"#,
                at.x,
                at.y,
                escaped(text)
            );
        };
        for shape in &self.shapes {
            // Запись в строку не бывает неудачной
            let _ = match shape {
                Shape::Line { from, to, width } => write!(
                    out,
                    r##"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="#000" stroke-width="{width}"/>"##,
                    from.x, from.y, to.x, to.y
                ),
                Shape::Dot {
                    at, radius, color, ..
                } => {
                    let [r, g, b, _] = color.to_array();
                    write!(
                        out,
                        r##"<circle cx="{}" cy="{}" r="{radius}" fill="#{r:02x}{g:02x}{b:02x}"/>"##,
                        at.x, at.y
                    )
                }
                Shape::Ring { at, radius } => write!(
                    out,
                    r##"<circle cx="{}" cy="{}" r="{radius}" fill="none" stroke="#000" stroke-width="1.5"/>"##,
                    at.x, at.y
                ),
                Shape::Text { .. } => Ok(()),
            };
            match shape {
                Shape::Dot {
                    at, radius, text, ..
                } => write(&mut out, at, radius * 1.4, text, "#fff"),
                Shape::Text { at, size, text } => write(&mut out, at, *size, text, "#000"),
                Shape::Line { .. } | Shape::Ring { .. } => {}
            }
        }
        out.push_str("</svg>");
        out
    }
}

/// Текст внутри HTML: разметкой он стать не может.
pub fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            other => out.push(other),
        }
    }
    out
}

/// Стрелка: движение руки от `from` к `to`.
pub fn arrow(drawing: &mut Drawing, x: f32, from: f32, to: f32, width: f32) {
    let back = if to > from { -9.0 } else { 9.0 };
    drawing.line((x, from), (x, to), width);
    for side in [-6.0, 6.0] {
        let head = pos2(x + side, to + back);
        drawing.line((head.x, head.y), (x, to), width);
    }
}
