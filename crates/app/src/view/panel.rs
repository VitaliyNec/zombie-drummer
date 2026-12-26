//! Настройки: устройства, строй, сдвиг, задержка, установка, громкость, темп, MIDI и запись.

use std::ops::RangeInclusive;

use eframe::egui::emath::{Numeric, remap_clamp};
use eframe::egui::style::HandleShape;
use eframe::egui::{Align, ComboBox, Id, Label, Layout, Rect, RichText, Slider, Ui, pos2};
use zd_audio::devices::DeviceInfo;
use zd_sampler::KitName;

use super::theme::{self, Palette};
use super::widgets::{Look, band, button, focus_ring, heading, note, segment};
use crate::lang::Lang;
use crate::model::{Message, Model, Note};
use crate::settings::{Chosen, NUDGE_MS, TEMPO, TUNING};
use crate::texts;

/// Уже этого настройки идут в один столбец.
const TWO_COLUMNS: f32 = 640.0;

pub fn show(ui: &mut Ui, model: &Model, out: &mut Vec<Message>) {
    let soft = Palette::of(ui).soft;
    band(ui, soft, 18, |ui| {
        heading(ui, model.lang().pick("Налаштування", "Settings"));
        ui.add_space(4.0);
        if ui.available_width() >= TWO_COLUMNS {
            let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 40.0);
            ui.columns_const(|[left, right]| {
                // Столбцы выравнивают текст по обоим краям, а это рвёт строки
                column(left, gap, |ui| source(ui, model, out));
                column(right, gap, |ui| sound(ui, model, out));
            });
            ui.spacing_mut().item_spacing.x = gap;
        } else {
            source(ui, model, out);
            sound(ui, model, out);
        }
        ui.add_space(8.0);
        bottom(ui, model, out);
    });
}

fn column(ui: &mut Ui, gap: f32, content: impl FnOnce(&mut Ui)) {
    ui.with_layout(Layout::top_down(Align::Min), |ui| {
        ui.spacing_mut().item_spacing.x = gap;
        content(ui);
    });
}

fn source(ui: &mut Ui, model: &Model, out: &mut Vec<Message>) {
    let l = model.lang();
    if let Some(input) = device(
        ui,
        l,
        l.pick("Вхід", "Input"),
        &model.settings.input,
        &model.inputs,
    ) {
        out.push(Message::Input(input));
    }
    let mut direct = model.settings.direct;
    let text = l.pick(
        "Мікрофон лише для цієї програми",
        "Microphone for this program only",
    );
    if ui.checkbox(&mut direct, RichText::new(text)).changed() {
        out.push(Message::Direct(direct));
    }
    note(
        ui,
        l.pick(
            "Так Windows не глушить гітару, коли з колонок грають барабани. Інші програми в цей час \
             мікрофона не чують. Якщо звук зник або хрипить, вимкни.",
            "This way Windows does not mute the guitar while the speakers play the drums. Other \
             programs can't hear the microphone meanwhile. If the sound is gone or crackles, turn \
             it off.",
        ),
    );
    ui.add_space(6.0);
    if let Some(output) = device(
        ui,
        l,
        l.pick("Вихід", "Output"),
        &model.settings.output,
        &model.outputs,
    ) {
        out.push(Message::Output(output));
    }
    let tuning = model.settings.tuning;
    choice(
        ui,
        l.pick("Стрій і каподастр", "Tuning and capo"),
        &texts::tuning(l, tuning),
        |ui| {
            for semitones in TUNING {
                let text = texts::tuning(l, semitones);
                if ui.selectable_label(tuning == semitones, text).clicked() {
                    out.push(Message::Tuning(semitones));
                }
            }
        },
    );
    name(ui, l.pick("Своя партія з MIDI", "Your own part from MIDI"));
    note(
        ui,
l.pick(
"Потрібен файл з ударними на 10-му каналі, перший такт збігається з першим тактом пісні. Удари \
прозвучать як у файлі, але у твоєму темпі.",
"Needs a file with drums on channel 10, its first bar being the first bar of the song. The \
hits sound as in the file but in your tempo.",
),
    );
    ui.horizontal_wrapped(|ui| {
        if button(
            ui,
            Look::Plain,
            true,
            l.pick("Завантажити MIDI", "Load MIDI"),
        )
        .clicked()
        {
            out.push(Message::PickMidi);
        }
        let Some(midi) = model.part.midi() else {
            return;
        };
        if button(
            ui,
            Look::Plain,
            true,
            l.pick("Прибрати MIDI", "Remove MIDI"),
        )
        .clicked()
        {
            out.push(Message::RemoveMidi);
        }
        if button(ui, Look::Plain, true, l.pick("−1 такт", "−1 bar")).clicked() {
            out.push(Message::ShiftMidi(-1));
        }
        ui.label(
            RichText::new(format!("{} {:+}", l.pick("зсув", "shift"), midi.shift))
                .font(theme::bold(16.0)),
        );
        if button(ui, Look::Plain, true, l.pick("+1 такт", "+1 bar")).clicked() {
            out.push(Message::ShiftMidi(1));
        }
    });
    if let Some(midi) = &model.notes.midi {
        note(ui, texts::note(l, midi));
    }
}

fn sound(ui: &mut Ui, model: &Model, out: &mut Vec<Message>) {
    let l = model.lang();
    let settings = &model.settings;
    let nudge = Knob {
        name: l.pick("Зсув барабанів", "Drum shift"),
        value: settings.nudge_ms,
        range: NUDGE_MS,
        step: 5.0,
        text: texts::nudge(l, settings.nudge_ms),
    };
    if let Some(ms) = nudge.show(ui) {
        out.push(Message::Nudge(ms));
    }
    note(
        ui,
        l.pick(
            "Якщо барабани запізнюються, веди ліворуч.",
            "If the drums are late, move it left.",
        ),
    );
    ui.add_space(6.0);

    let delay = texts::delay(l, model.delay());
    name(
        ui,
        &format!("{}: {delay}", l.pick("Затримка звуку", "Sound delay")),
    );
    if button(
        ui,
        Look::Plain,
        !model.is_busy(),
        l.pick("Виміряти в навушниках", "Measure in headphones"),
    )
    .clicked()
    {
        out.push(Message::Measure);
    }
    let hint = l.pick(
        "З колонками програма міряє її сама за чотирма клацаннями перед грою. У навушниках притисни \
один навушник до мікрофона й натисни кнопку, досить одного разу: пролунає свист.",
        "With speakers the program measures it from the four clicks before playing. With headphones \
press one earphone to the microphone and click the button, once is enough: you will hear a \
whistle.",
    );
    said(ui, l, model.notes.delay.as_ref(), hint);
    ui.add_space(6.0);

    name(ui, l.pick("Установка", "Drum kit"));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let width = (ui.available_width() - 4.0) / 2.0;
        for kit in KitName::ALL {
            if segment(ui, settings.kit == kit, width, kit.title()).clicked() {
                out.push(Message::Kit(kit));
            }
        }
    });
    ui.add_space(6.0);

    let volume = Knob {
        name: l.pick("Гучність барабанів", "Drum volume"),
        value: settings.volume,
        range: 0..=100,
        step: 1.0,
        text: format!("{} %", settings.volume),
    };
    if let Some(volume) = volume.show(ui) {
        out.push(Message::Volume(volume));
    }
    let mut bass = settings.bass;
    if ui
        .checkbox(&mut bass, l.pick("Бас-гітара", "Bass guitar"))
        .changed()
    {
        out.push(Message::Bass(bass));
    }
    if bass {
        let control = Knob {
            name: l.pick("Гучність баса", "Bass volume"),
            value: settings.bass_volume,
            range: 0..=100,
            step: 1.0,
            text: format!("{} %", settings.bass_volume),
        };
        if let Some(volume) = control.show(ui) {
            out.push(Message::BassVolume(volume));
        }
        let mut auto = settings.bass_auto;
        if ui
            .checkbox(
                &mut auto,
                l.pick("Автовизначення тональності", "Auto-detect key"),
            )
            .changed()
        {
            out.push(Message::BassAuto(auto));
        }
        let shift = if auto && model.is_listening() {
            model.live.detected
        } else {
            None
        };
        let key = ["Dm", "D♯m", "Em", "Fm", "F♯m", "Gm", "G♯m", "Am"]
            [(shift.unwrap_or(settings.tuning) + 2) as usize];
        let status = if auto && !model.is_demo() {
            if shift.is_some() {
                l.pick("Визначено", "Detected")
            } else {
                l.pick("Початкова тональність", "Initial key")
            }
        } else {
            l.pick("Вручну", "Manual")
        };
        name(ui, &format!("{status} · {key}"));
        note(ui, l.pick(
            "Бас іде за партією та уточнює акорд на слух. Для ручного вибору вимкни автоматичний режим і задай стрій та каподастр.",
            "Bass follows the chart and adjusts to clear chords. For manual control, turn off auto-detection and set Tuning and capo.",
        ));
    }
    let tempo = Knob {
        name: l.pick("Твій темп приблизно", "Your tempo, roughly"),
        value: settings.tempo,
        range: TEMPO,
        step: 1.0,
        text: settings.tempo.to_string(),
    };
    if let Some(tempo) = tempo.show(ui) {
        out.push(Message::Tempo(tempo));
    }
}

fn bottom(ui: &mut Ui, model: &Model, out: &mut Vec<Message>) {
    let l = model.lang();
    name(ui, l.pick("Записи гри", "Recordings"));
    let folder = l.pick("Відкрити теку записів", "Open the recordings folder");
    if button(ui, Look::Plain, true, folder).clicked() {
        out.push(Message::ShowTakes);
    }
    let hint = l.pick(
        "Увімкни «Запис» під колами пісні. Після зупинки гітара, голос і барабани будуть \
в одному файлі.",
        "Turn on “Record” below the song rounds. When you stop, the guitar, the voice \
and the drums will be in one file.",
    );
    said(ui, l, model.notes.takes.as_ref(), hint);
    ui.add_space(6.0);

    name(ui, l.pick("Барабани збиваються?", "Drums off the beat?"));
    ui.horizontal_wrapped(|ui| {
        if button(
            ui,
            Look::Plain,
            true,
            l.pick("Зберегти останню хвилину", "Save the last minute"),
        )
        .clicked()
        {
            out.push(Message::PickTape);
        }
        if button(ui, Look::Plain, true, l.pick("Про програму", "About")).clicked() {
            out.push(Message::About(true));
        }
    });
    let hint = l.pick(
        "Файл із тим, що чув мікрофон. Він лишається в тебе, поки ти сам його не надішлеш.",
        "A file with what the microphone heard. It stays with you until you send it yourself.",
    );
    said(ui, l, model.notes.tape.as_ref(), hint);
}

/// Последнее сообщение, а пока его нет, подсказка.
fn said(ui: &mut Ui, l: Lang, said: Option<&Note>, hint: &str) {
    note(ui, said.map_or(hint.into(), |said| texts::note(l, said)));
}

fn name(ui: &mut Ui, text: &str) -> Id {
    let label = Label::new(RichText::new(text).font(theme::bold(16.0)));
    ui.add(label).id
}

/// Выпадающий список с подписью.
fn choice(ui: &mut Ui, title: &str, chosen: &str, list: impl FnOnce(&mut Ui)) {
    let title_id = name(ui, title);
    let combo = ComboBox::from_id_salt(title)
        .width(ui.available_width())
        .selected_text(RichText::new(chosen).font(theme::bold(16.0)))
        .truncate()
        .show_ui(ui, list);
    let ink = Palette::of(ui).ink;
    focus_ring(ui, &combo.response.labelled_by(title_id), ink);
    ui.add_space(6.0);
}

/// Список устройств. `Some`, если человек выбрал другое.
fn device(
    ui: &mut Ui,
    l: Lang,
    title: &str,
    chosen: &Option<Chosen>,
    devices: &[DeviceInfo],
) -> Option<Option<Chosen>> {
    let default = devices.iter().find(|d| d.is_default);
    let usual = l.pick("Типовий", "Default");
    let default = match default {
        Some(device) => format!("{usual}: {}", device.name),
        None => usual.into(),
    };
    let shown = match chosen {
        None => default.clone(),
        Some(chosen) if devices.iter().any(|d| d.id == chosen.id) => chosen.name.clone(),
        Some(chosen) => format!("{} ({})", chosen.name, l.pick("від'єднано", "unplugged")),
    };
    let mut picked = None;
    choice(ui, title, &shown, |ui| {
        if ui.selectable_label(chosen.is_none(), default).clicked() {
            picked = Some(None);
        }
        for device in devices {
            let on = chosen.as_ref().is_some_and(|c| c.id == device.id);
            if ui.selectable_label(on, &device.name).clicked() {
                picked = Some(Some(Chosen {
                    id: device.id.clone(),
                    name: device.name.clone(),
                }));
            }
        }
    });
    picked
}

/// Ползунок с подписью сверху и значением справа.
struct Knob<T> {
    name: &'static str,
    value: T,
    range: RangeInclusive<T>,
    step: f64,
    text: String,
}

/// Красная ручка поверх стандартной: у той цвет общий с дорожкой.
fn handle<T: Numeric>(ui: &Ui, rect: Rect, value: f64, range: &RangeInclusive<T>) {
    const RADIUS: f32 = 11.5;
    let (from, to) = (range.start().to_f64(), range.end().to_f64());
    // Так же отступает от краёв сам ползунок
    let rail = rect.x_range().shrink(rect.height() / 2.5);
    let x = remap_clamp(value, from..=to, f64::from(rail.min)..=f64::from(rail.max));
    let center = pos2(x as f32, rect.center().y);
    let red = Palette::of(ui).hit;
    ui.painter().circle_filled(center, RADIUS, red);
}

impl<T: Numeric> Knob<T> {
    fn show(self, ui: &mut Ui) -> Option<T> {
        let title = name(ui, self.name);
        let mut value = self.value;
        let changed = ui
            .horizontal(|ui| {
                // Место под самую длинную подпись, чтобы ползунок не прыгал
                ui.spacing_mut().slider_width = ui.available_width() - 120.0;
                ui.spacing_mut().interact_size.y = 28.0;
                let p = Palette::of(ui);
                // Этим же цветом нарисована и дорожка
                ui.visuals_mut().widgets.inactive.bg_fill = p.line;
                let slider = Slider::new(&mut value, self.range.clone())
                    .step_by(self.step)
                    .handle_shape(HandleShape::Circle)
                    .show_value(false);
                let response = ui.add(slider).labelled_by(title);
                handle(ui, response.rect, value.to_f64(), &self.range);
                focus_ring(ui, &response, p.ink);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(self.text).font(theme::bold(16.0)));
                });
                response.changed()
            })
            .inner;
        changed.then_some(value)
    }
}
