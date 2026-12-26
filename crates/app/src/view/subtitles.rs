//! Субтитры на красном поле: строка, которую поют, жирным то, что поётся на этом аккорде, ниже
//! следующая строка.

use eframe::egui::accesskit::Role;
use eframe::egui::{Align2, Painter, Pos2, Sense, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2};

use super::theme::{self, WHITE};
use crate::lang::Lang;
use crate::subtitles::{Now, Phrase};
use crate::texts;

/// Столько же занимают заголовок и подсказка, на месте которых стоят субтитры.
const TALL: f32 = 96.0;
const LARGE: f32 = 30.0;
const SMALL: f32 = 19.0;
/// Пока строка не мельче этого, она стоит в один ряд, иначе переносится.
const SINGLE: f32 = 22.0;
/// Мельче на ходу не прочитать.
const LEAST: f32 = 13.0;
/// Высота ряда к размеру букв.
const LEADING: f32 = 1.4;
/// Строка впереди дальше этого числа долей: сначала пишем, сколько ждать.
const SOON: f64 = 4.0;

pub fn show(ui: &mut Ui, l: Lang, now: &Now<'_>) {
    let size = vec2(ui.available_width(), TALL);
    let (area, response) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter().with_clip_rect(area.expand2(vec2(0.0, 2.0)));
    let below = pos2(area.left(), area.top() + 56.0);
    let next = |phrase| {
        let size = one_row(&painter, phrase, area.width(), SMALL).unwrap_or(LEAST);
        write(&painter, below, f32::INFINITY, size, phrase, None);
    };
    let spoken = if let Some(wait) = now.wait.filter(|wait| *wait > SOON) {
        let text = texts::rest(l, wait);
        let font = theme::body(LARGE - 4.0);
        painter.text(area.left_top(), Align2::LEFT_TOP, &text, font, WHITE);
        next(now.phrase);
        text
    } else {
        let (phrase, room) = (now.phrase, area.width());
        match one_row(&painter, phrase, room, LARGE).filter(|size| *size >= SINGLE) {
            Some(size) => {
                write(&painter, area.left_top(), room, size, phrase, now.part);
                if let Some(phrase) = now.next {
                    next(phrase);
                }
            }
            // Длинная строка занимает и место следующей
            None => {
                let size = several_rows(&painter, phrase, area.size());
                write(&painter, area.left_top(), room, size, phrase, now.part);
            }
        }
        phrase.text()
    };
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &spoken));
}

fn sizes(from: f32) -> impl Iterator<Item = f32> {
    (LEAST as u8..=from as u8).rev().map(f32::from)
}

/// Самые большие буквы, при которых строка влезает в один ряд.
fn one_row(painter: &Painter, phrase: &Phrase, room: f32, largest: f32) -> Option<f32> {
    sizes(largest).find(|size| places(painter, phrase, room, *size).1 == 1)
}

fn several_rows(painter: &Painter, phrase: &Phrase, room: Vec2) -> f32 {
    sizes(LARGE)
        .find(|size| {
            let rows = places(painter, phrase, room.x, *size).1;
            rows as f32 * size * LEADING <= room.y
        })
        .unwrap_or(LEAST)
}

/// Кусок слова, который рисуется одним шрифтом. Обычно это всё слово.
struct Bit<'a> {
    text: &'a str,
    /// Из какой он части строки.
    part: usize,
    at: Vec2,
    wide: f32,
}

/// Где стоит каждое слово и сколько вышло рядов. Место под слово такое, чтобы жирным оно не сдвинуло
/// соседей.
fn places<'a>(
    painter: &Painter,
    phrase: &'a Phrase,
    room: f32,
    size: f32,
) -> (Vec<Bit<'a>>, usize) {
    // Слово целиком: аккорд мог смениться посреди него, но переносить его по частям нельзя
    let mut words: Vec<Vec<Bit<'a>>> = Vec::new();
    for (number, part) in phrase.parts.iter().enumerate() {
        for (i, text) in part.text.split_whitespace().enumerate() {
            let bold = painter.layout_no_wrap(text.to_owned(), theme::bold(size), WHITE);
            let bit = Bit {
                text,
                part: number,
                at: Vec2::ZERO,
                wide: bold.size().x,
            };
            match words.last_mut().filter(|_| i == 0 && part.joined) {
                Some(word) => word.push(bit),
                None => words.push(vec![bit]),
            }
        }
    }
    let (mut x, mut row) = (0.0, 0);
    let mut placed = Vec::new();
    for word in words {
        let wide: f32 = word.iter().map(|bit| bit.wide).sum();
        if x > 0.0 && x + wide > room {
            (x, row) = (0.0, row + 1);
        }
        for bit in word {
            let at = vec2(x, row as f32 * size * LEADING);
            x += bit.wide;
            placed.push(Bit { at, ..bit });
        }
        x += size * 0.28;
    }
    (placed, row + 1)
}

fn write(
    painter: &Painter,
    corner: Pos2,
    room: f32,
    size: f32,
    phrase: &Phrase,
    now: Option<usize>,
) {
    let (bits, _) = places(painter, phrase, room, size);
    // Черта под всем, что поётся сейчас, вместе с пробелами. Перенеслось: у каждого ряда своя
    let mut lines: Vec<(Pos2, f32)> = Vec::new();
    for bit in bits {
        let is_now = now == Some(bit.part);
        let (font, color) = if is_now {
            (theme::bold(size), WHITE)
        } else {
            (theme::body(size), WHITE.gamma_multiply(0.75))
        };
        let galley = painter.layout_no_wrap(bit.text.to_owned(), font, color);
        let at = corner + bit.at;
        if is_now {
            let (below, right) = (at.y + galley.size().y, at.x + bit.wide);
            match lines.last_mut().filter(|(from, _)| from.y == below) {
                Some((_, to)) => *to = right,
                None => lines.push((pos2(at.x, below), right)),
            }
        }
        painter.galley(at, galley, color);
    }
    for (from, to) in lines {
        painter.hline(from.x..=to, from.y, Stroke::new(3.0, WHITE));
    }
}
