#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Барабаны к Zombie: окно.

mod app;
mod drawing;
mod failure;
mod fit;
mod guide;
mod lang;
mod model;
mod part;
mod print;
mod settings;
mod sheet;
mod shell;
#[cfg(debug_assertions)]
mod shots;
mod store;
mod subtitles;
mod texts;
mod view;

use std::time::Instant;

use eframe::egui::{IconData, ViewportBuilder};
use eframe::icon_data::from_png_bytes;
use eframe::{NativeOptions, Renderer};

use crate::app::App;
use crate::settings::Settings;
use crate::store::Store;

/// Ловит выделение памяти в звуковых потоках. В обычной сборке его нет.
#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

/// Без значка окно тоже работает.
fn icon() -> IconData {
    from_png_bytes(ICON).unwrap_or_default()
}

const ICON: &[u8] = include_bytes!("../../../assets/icon/icon.png");

fn main() {
    let started = Instant::now();
    let store = Store::open();
    if let Ok(store) = &store {
        // Второй раз лог не включить, а больше ошибаться здесь нечему, кроме самого файла
        let _ = store.start_log();
    }
    let settings = store.as_ref().map(Store::load::<Settings>);
    let settings = settings.map(Settings::sane).unwrap_or_default();
    let l = settings.language;
    failure::catch_panics(l, store.as_ref().ok().map(Store::log_path));
    log::info!("Started, version {}", env!("CARGO_PKG_VERSION"));

    #[cfg(debug_assertions)]
    if shots::run() {
        return;
    }

    let options = NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(texts::title(l))
            .with_inner_size([1280.0, 900.0])
            .with_min_inner_size([720.0, 480.0])
            .with_icon(icon()),
        renderer: Renderer::Glow,
        centered: true,
        ..NativeOptions::default()
    };
    let shown = eframe::run_native(
        texts::title(l),
        options,
        Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx, store, settings, started)?))),
    );
    match shown {
        Ok(()) => log::info!("Window closed"),
        Err(eframe::Error::AppCreation(error)) => {
            let text = l.pick("Не запустилося", "Could not start");
            failure::say(l, &format!("{text}: {error}"));
        }
        Err(error) => {
            let (text, advice) = l.pick(
                (
                    "Вікно не відкрилося",
                    "Потрібен OpenGL 2.0 або новіший. Онови драйвер відеокарти.",
                ),
                (
                    "The window did not open",
                    "OpenGL 2.0 or newer is needed. Update the graphics driver.",
                ),
            );
            failure::say(l, &format!("{text}: {error}\n\n{advice}"));
        }
    }
}
