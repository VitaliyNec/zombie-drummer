//! Клавиши окна: пробел, стрелки и Enter работают, пока фокус не занят другим.

use eframe::egui::{Context, Event, Key, Modifiers, Popup};

use super::score;
use crate::model::{Message, Model, Topic};

/// Забирает нажатия клавиши. `true`, если она только что нажата: удержание не считается.
pub fn pressed(ctx: &Context, key: Key) -> bool {
    take(ctx, key).contains(&false)
}

/// То же, но удержание повторяет нажатие.
pub fn typed(ctx: &Context, key: Key) -> bool {
    !take(ctx, key).is_empty()
}

/// Забирает нажатия без Ctrl, Alt и Shift; для каждого отдаёт, повтор ли это.
fn take(ctx: &Context, wanted: Key) -> Vec<bool> {
    let mut taken = Vec::new();
    ctx.input_mut(|input| {
        input.events.retain(|event| match event {
            Event::Key {
                key,
                pressed: true,
                repeat,
                modifiers,
                ..
            } if *key == wanted && *modifiers == Modifiers::NONE => {
                taken.push(*repeat);
                false
            }
            _ => true,
        });
    });
    taken
}

pub fn messages(ctx: &Context, model: &Model) -> Vec<Message> {
    let focus = ctx.memory(|m| m.focused());
    let in_score = focus.is_some_and(score::is_focused);
    if model.about || Popup::is_any_open(ctx) || (focus.is_some() && !in_score) {
        return Vec::new();
    }
    let mut messages = Vec::new();
    if pressed(ctx, Key::F1) {
        messages.push(Message::Help(match model.help {
            Some(_) => None,
            None => Some(Topic::Chords),
        }));
    }
    if model.help.is_some() && pressed(ctx, Key::Escape) {
        messages.push(Message::Help(None));
    }
    if pressed(ctx, Key::Space) {
        messages.push(Message::Toggle);
    }
    // В сетке стрелки и Enter заняты курсором
    if in_score {
        return messages;
    }
    if model.is_listening() && pressed(ctx, Key::Enter) {
        messages.push(Message::Downbeat(zd_audio::live::now()));
    }
    // В справке стрелками листают глаза, а не песня
    if model.help.is_some() {
        return messages;
    }
    for (key, step) in [(Key::ArrowLeft, -1), (Key::ArrowRight, 1)] {
        if pressed(ctx, key) {
            messages.push(Message::Section(step));
        }
    }
    messages
}
