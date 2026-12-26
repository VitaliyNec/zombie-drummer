//! Внутренние ошибки: любая паника в любом потоке попадает в лог и на экран.

use std::backtrace::Backtrace;
use std::panic;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use rfd::{MessageDialog, MessageLevel};

use crate::lang::Lang;
use crate::texts;

/// Пишет в лог и показывает сообщение.
pub fn say(l: Lang, text: &str) {
    log::error!("{text}");
    MessageDialog::new()
        .set_level(MessageLevel::Error)
        .set_title(texts::title(l))
        .set_description(text)
        .show();
}

/// Одного сообщения хватит: за первой ошибкой часто тянутся другие, они остаются в логе.
pub fn catch_panics(l: Lang, log: Option<PathBuf>) {
    static SAID: AtomicBool = AtomicBool::new(false);
    panic::set_hook(Box::new(move |info| {
        let thread = thread::current();
        let name = thread.name().unwrap_or("unnamed");
        log::error!(
            "Panic in thread “{name}”: {info}\n{}",
            Backtrace::force_capture()
        );
        if SAID.swap(true, Ordering::Relaxed) {
            return;
        }
        let details = match &log {
            Some(path) => {
                let text = l.pick("Подробиці у файлі", "Details are in the file");
                format!("{text} {}", path.display())
            }
            None => info.to_string(),
        };
        let text = l.pick(
            "У програмі помилка, вона зупинилася. Запусти її знову.",
            "The program hit an error and stopped. Start it again.",
        );
        let text = format!("{text}\n\n{details}");
        // Сообщение ждёт человека. Держать им упавший поток игры нельзя: окно не узнает о
        // поломке. А без главного потока программа закончится, поэтому он ждёт.
        let shown = thread::Builder::new().spawn(move || say(l, &text));
        if let Ok(shown) = shown
            && name == "main"
        {
            let _ = shown.join();
        }
    }));
}
