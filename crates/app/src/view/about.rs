//! «О программе»: авторы звуков и партии, лицензии.

use eframe::egui::{Context, Frame, Id, Label, Modal, RichText, ScrollArea, vec2};

use super::theme;
use super::widgets::{Look, button, heading, note};
use crate::lang::Lang;
use crate::model::Message;
use crate::texts;

/// Авторы и условия коротко. Полный текст в `assets/LICENSES.md`.
fn credits(l: Lang) -> [(&'static str, &'static str); 2] {
    l.pick(
        [
            (
                "Звуки ударних",
                "AVL Drumkits, установки Black Pearl і Red Zeppelin. Автор Glen MacArthur, 2015.\n\
                 Ліцензія: Creative Commons Attribution-ShareAlike 3.0 \
                 (https://creativecommons.org/licenses/by-sa/3.0/).\n\
                 Джерело: пакет Ubuntu avldrums.lv2-soundfont, проєкт \
                 https://github.com/x42/avldrums.lv2\n\n\
                 Зміни: окремі семпли витягнуто з SF2, обрізано тишу й хвости, збережено у FLAC. \
                 Змінені семпли поширюються на тих самих умовах.",
            ),
            (
                "Партія ударних",
                "Зведена з аматорських розшифровок і описів для особистого користування:\n\
                 • https://www.cifraclub.com.br/the-cranberries/zombie/tabs-bateria/\n\
                 • https://www.guitaretab.com/c/cranberries/196587.html\n\
                 • https://melodics.com/learn-to-play/zombie-by-the-cranberries-on-drums\n\
                 • порядок частин: \
                 https://tabs.ultimate-guitar.com/tab/the_cranberries/zombie_chords_844902\n\n\
                 Пісня Zombie, The Cranberries, 1994. Перед публічним поширенням програми перевір \
                 права на пісню.",
            ),
        ],
        [
            (
                "Drum sounds",
                "AVL Drumkits, the Black Pearl and Red Zeppelin kits. Author: Glen MacArthur, \
                 2015.\n\
                 Licence: Creative Commons Attribution-ShareAlike 3.0 \
                 (https://creativecommons.org/licenses/by-sa/3.0/).\n\
                 Source: Ubuntu package avldrums.lv2-soundfont, project \
                 https://github.com/x42/avldrums.lv2\n\n\
                 Changes: samples were extracted from SF2, silence and tails trimmed, saved as \
                 FLAC. The changed samples are shared under the same terms.",
            ),
            (
                "Drum part",
                "Put together from amateur transcriptions and descriptions for personal use:\n\
                 • https://www.cifraclub.com.br/the-cranberries/zombie/tabs-bateria/\n\
                 • https://www.guitaretab.com/c/cranberries/196587.html\n\
                 • https://melodics.com/learn-to-play/zombie-by-the-cranberries-on-drums\n\
                 • order of sections: \
                 https://tabs.ultimate-guitar.com/tab/the_cranberries/zombie_chords_844902\n\n\
                 The song Zombie, The Cranberries, 1994. Check the rights to the song before \
                 sharing the program publicly.",
            ),
        ],
    )
}

pub fn show(ctx: &Context, l: Lang, out: &mut Vec<Message>) {
    let modal = Modal::new(Id::unique("о программе"));
    let frame = Frame::popup(&ctx.global_style()).inner_margin(24.0);
    let modal = modal.frame(frame).show(ctx, |ui| {
        let screen = ctx.content_rect().size();
        ui.set_width((screen.x - 80.0).min(620.0));
        heading(ui, texts::title(l));
        let version = env!("CARGO_PKG_VERSION");
        note(
            ui,
            l.pick(
                format!("Версія {version}. Барабанщик, який слухає гітару."),
                format!("Version {version}. A drummer that listens to your guitar."),
            ),
        );
        ScrollArea::vertical()
            .max_height((screen.y - 260.0).max(160.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (title, text) in credits(l) {
                    ui.add_space(8.0);
                    ui.label(RichText::new(title).font(theme::bold(16.0)));
                    let text = RichText::new(text).font(theme::body(14.0));
                    ui.add(Label::new(text).selectable(true));
                }
            });
        ui.add_space(8.0);
        ui.allocate_space(vec2(ui.available_width(), 0.0));
        button(ui, Look::Plain, true, l.pick("Закрити", "Close")).clicked()
    });
    if modal.inner || modal.should_close() {
        out.push(Message::About(false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authors_and_licences_are_named() {
        for l in Lang::ALL {
            let all = credits(l);
            let text = all.iter().map(|(_, text)| *text).collect::<String>();
            for wanted in ["Glen MacArthur", "Attribution-ShareAlike 3.0", "cifraclub"] {
                assert!(text.contains(wanted), "{wanted}");
            }
        }
    }
}
