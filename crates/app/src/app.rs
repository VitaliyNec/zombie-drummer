//! Окно и внешний мир: события движка и диалогов внутрь, просьбы состояния наружу.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use eframe::Frame;
use eframe::egui::{Context, Event, Ui, ViewportCommand};
use rfd::FileDialog;
use windows::UI::ViewManagement::UISettings;
use zd_audio::devices;
use zd_audio::engine::{Engine, Windows};
use zd_audio::sound::Device;
use zd_core::midi;
use zd_core::song::Song;

use crate::fit::fit;
use crate::model::{Effect, Message, MidiProblem, Model, Note};
use crate::part::Part;
use crate::print;
use crate::settings::{Edits, Settings};
use crate::sheet::{self, Words};
use crate::shell;
use crate::store::{Saved, Store};
use crate::texts;
use crate::view::{self, Artist, theme};

/// Через сколько секунд после правки пишем её на диск.
const SAVE_AFTER: f64 = 0.5;
/// Файл MIDI больше этого не читаем, байты.
const MIDI_LIMIT: u64 = 4 << 20;

/// Папка записей внутри «Музыки».
const TAKES: &str = "Zombie Drummer";

type Problem = Box<dyn std::error::Error + Send + Sync>;

pub struct App {
    model: Model,
    artist: Artist,
    engine: Engine,
    is_dead: bool,
    /// Когда запустили программу. `None` после первого кадра.
    started: Option<Instant>,
    /// Окно уже подогнано под экран.
    fitted: bool,
    store: Option<Store>,
    /// Когда записать настройки и правки, по часам окна.
    settings_due: Option<f64>,
    edits_due: Option<f64>,
    words_due: Option<f64>,
    outbox: Sender<Message>,
    inbox: Receiver<Message>,
}

impl App {
    pub fn new(
        ctx: &Context,
        store: io::Result<Store>,
        settings: Settings,
        started: Instant,
    ) -> Result<Self, Problem> {
        theme::install(ctx);
        let edits = store.as_ref().map(Store::load::<Edits>).unwrap_or_default();
        let mut model = Model::new(settings, Part::new(Song::built_in()?, &edits));
        let words = store.as_ref().map(Store::load::<Words>).unwrap_or_default();
        let mut text = words.text;
        // Вставленный в окне текст важнее файла рядом, а тот важнее зашитого при сборке
        if text.trim().is_empty() {
            let program = std::env::current_exe().ok();
            let folder = program.as_deref().and_then(Path::parent);
            text = folder
                .and_then(sheet::beside)
                .or_else(sheet::built_in)
                .unwrap_or(text);
        }
        let music = shell::music();
        let home = store.as_ref().ok().map(|store| store.folder().to_owned());
        model.takes = music.or(home).unwrap_or_default().join(TAKES);
        model.rewrite(text);
        if let Err(error) = &store {
            model.said = Some(Note::NoFolder(error.to_string()));
        }
        let waker = ctx.clone();
        let engine = Engine::start(Windows::default(), move || waker.request_repaint())?;
        let (outbox, inbox) = channel();
        let app = Self {
            model,
            artist: Artist::new(animations()),
            engine,
            is_dead: false,
            started: Some(started),
            fitted: false,
            store: store.ok(),
            settings_due: None,
            edits_due: None,
            words_due: None,
            outbox,
            inbox,
        };
        app.scout(ctx);
        Ok(app)
    }

    /// Что случилось снаружи с прошлого кадра.
    fn news(&mut self) -> Vec<Message> {
        let mut news: Vec<_> = self.inbox.try_iter().collect();
        if self.is_dead {
            return news;
        }
        news.extend(std::iter::from_fn(|| self.engine.next_event()).map(Message::Engine));
        if self.engine.is_dead() {
            self.is_dead = true;
            news.push(Message::Dead);
        } else {
            news.push(Message::Live(self.engine.snapshot()));
        }
        news
    }

    fn run(&mut self, effect: Effect, ctx: &Context, frame: &Frame) {
        let due = ctx.input(|i| i.time) + SAVE_AFTER;
        let l = self.model.lang();
        match effect {
            Effect::Engine(request) => self.engine.send(request),
            Effect::SaveSettings => self.settings_due = Some(due),
            Effect::SaveEdits => self.edits_due = Some(due),
            Effect::SaveWords => self.words_due = Some(due),
            Effect::Print => {
                let words = sheet::parse(&self.model.words().text);
                let page = print::page(l, self.model.part.song(), &words);
                let path = self
                    .store
                    .as_ref()
                    .map_or_else(std::env::temp_dir, |store| store.folder().to_owned())
                    .join("print.html");
                self.aside(ctx, move || {
                    let opened = print::open(&path, &page);
                    if let Err(error) = &opened {
                        log::warn!("printing, {}: {error}", path.display());
                    }
                    Some(Message::Printed(opened.map_err(|e| e.to_string())))
                });
            }
            Effect::Retitle => {
                let title = texts::title(self.model.lang()).into();
                ctx.send_viewport_cmd(ViewportCommand::Title(title));
            }
            Effect::PickMidi => {
                let dialog = FileDialog::new()
                    .set_parent(frame)
                    .set_title(l.pick("Партія з MIDI", "Part from MIDI"))
                    .add_filter("MIDI", &["mid", "midi"]);
                self.aside(ctx, move || dialog.pick_file().map(|path| read_midi(&path)));
            }
            Effect::PickTape(name) => {
                let dialog = FileDialog::new()
                    .set_parent(frame)
                    .set_title(l.pick("Остання хвилина", "The last minute"))
                    .set_file_name(name)
                    .add_filter("WAV", &["wav"]);
                self.aside(ctx, move || dialog.save_file().map(Message::SaveTape));
            }
            Effect::Open(path) => self.aside(ctx, move || {
                // Папки ещё нет, если ни одной записи не было. Файл могли уже удалить
                let ready = if path.extension().is_none() {
                    fs::create_dir_all(&path)
                } else {
                    fs::metadata(&path).map(drop)
                };
                let opened = ready.and_then(|()| shell::open(&path));
                opened.err().map(|error| {
                    log::warn!("opening {}: {error}", path.display());
                    Message::NotOpened(format!("{}: {error}", path.display()))
                })
            }),
            Effect::Scout => self.scout(ctx),
        }
    }

    /// Делает долгое дело в своём потоке, чтобы окно не замирало.
    fn aside(&self, ctx: &Context, job: impl FnOnce() -> Option<Message> + Send + 'static) {
        let (outbox, ctx) = (self.outbox.clone(), ctx.clone());
        let started = thread::Builder::new().spawn(move || {
            if let Some(message) = job() {
                // Окно могли закрыть раньше
                let _ = outbox.send(message);
                ctx.request_repaint();
            }
        });
        if let Err(error) = started {
            log::error!("thread did not start: {error}");
        }
    }

    fn scout(&self, ctx: &Context) {
        self.aside(ctx, || {
            let list = |device| {
                devices::list(device).unwrap_or_else(|error| {
                    log::warn!("list of devices: {error}");
                    Vec::new()
                })
            };
            Some(Message::Devices {
                inputs: list(Device::Input),
                outputs: list(Device::Output),
            })
        });
    }

    /// Пишет то, чему пришло время.
    fn save(&mut self, now: f64) {
        let is_due = |due: &mut Option<f64>| due.take_if(|due| *due <= now).is_some();
        if is_due(&mut self.settings_due) {
            self.write(&self.model.settings);
        }
        if is_due(&mut self.edits_due) {
            self.write(&self.model.part.edits());
        }
        if is_due(&mut self.words_due) {
            self.write(self.model.words());
        }
    }

    fn write<T: Saved>(&self, value: &T) {
        if let Some(Err(error)) = self.store.as_ref().map(|store| store.save(value)) {
            log::warn!("{} not saved: {error}", T::NAME);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut Frame) {
        let ctx = ui.ctx().clone();
        let returned = ctx.input(|i| i.events.contains(&Event::WindowFocused(true)));
        if returned {
            // Пока окно было в стороне, могли поменять и устройства, и настройки Windows
            self.artist.moves = animations();
            self.scout(&ctx);
        }
        self.fitted = self.fitted || fit(&ctx);
        if let Some(started) = self.started.take() {
            log::info!("Window ready in {} ms", started.elapsed().as_millis());
        }
        let mut effects = Vec::new();
        for message in self.news() {
            effects.extend(self.model.update(message));
        }
        for message in view::show(ui, &self.model, &mut self.artist) {
            effects.extend(self.model.update(message));
        }
        for effect in effects {
            self.run(effect, &ctx, frame);
        }
        let now = ctx.input(|i| i.time);
        self.save(now);
        if self
            .settings_due
            .or(self.edits_due)
            .or(self.words_due)
            .is_some()
        {
            ctx.request_repaint_after(Duration::from_secs_f64(SAVE_AFTER));
        }
        // Пока ничего не играет, окно не перерисовывается и не ест процессор
        if !self.model.is_idle() {
            ctx.request_repaint();
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save(f64::INFINITY);
    }
}

/// Включена ли анимация в настройках Windows. Не узнали: считаем, что да.
fn animations() -> bool {
    UISettings::new()
        .and_then(|settings| settings.AnimationsEnabled())
        .unwrap_or(true)
}

fn read_midi(path: &Path) -> Message {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut bytes = Vec::new();
    let read = File::open(path).and_then(|file| file.take(MIDI_LIMIT + 1).read_to_end(&mut bytes));
    let part = match read {
        Err(error) => Err(MidiProblem::Unreadable(error.to_string())),
        Ok(size) if size as u64 > MIDI_LIMIT => Err(MidiProblem::TooBig),
        Ok(_) => midi::parse(&bytes).map_err(MidiProblem::Wrong),
    };
    Message::Midi {
        name: name.into_owned(),
        part,
    }
}
