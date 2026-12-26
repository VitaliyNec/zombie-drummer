//! Окно без звука и микрофона. Только в отладочной сборке:
//! `zombie-drummer --shots папка` снимает заранее заданные состояния,
//! `zombie-drummer --dance секунды` играет партию беззвучно и меряет плавность,
//! `zombie-drummer --fall main|game` нарочно падает.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    Context, Event, IconData, Modifiers, PointerButton, Pos2, RawInput, ThemePreference, Ui,
    ViewportBuilder, ViewportCommand, pos2,
};
use eframe::icon_data::IconDataExt;
use eframe::{Frame, NativeOptions};
use zd_audio::devices::DeviceInfo;
use zd_audio::engine::{self, Delay, Snapshot, Stage};
use zd_core::analyzer::Frame as ZdFrame;
use zd_core::chords::Chord;
use zd_core::metronome::Pulse;
use zd_core::session::{Phase, View};
use zd_core::song::Song;
use zd_core::time::{Beat, Bpm, CyclePos, Samples, Seconds};
use zd_core::trial::{Report, Trial};

use crate::lang::Lang;
use crate::model::{Cell, Message, Model, Topic};
use crate::part::Part;
use crate::print;
use crate::settings::{Edits, Settings};
use crate::sheet;
use crate::view::{self, Artist, theme};

/// Столько кадров даём окну принять размер, тему и масштаб.
const SETTLE: usize = 12;
const OPENED: usize = SETTLE + 2;
const CLOSED: usize = SETTLE + 3;

struct Shot {
    name: String,
    model: Model,
    theme: ThemePreference,
    scale: f32,
    size: [f32; 2],
    /// Куда щёлкнуть перед снимком, чтобы раскрыть список.
    click: Option<Pos2>,
}

/// Выполняет просьбу из командной строки. `false`: просьбы не было.
pub fn run() -> bool {
    let given = |name: &str| {
        let mut given = std::env::args().skip(1);
        given.find(|a| a == name)?;
        given.next()
    };
    if let Some(folder) = given("--shots") {
        if let Err(error) = papers(Path::new(&folder)) {
            println!("страницы для печати: {error}");
        }
        shoot(folder.into());
        return true;
    }
    if let Some(place) = given("--fall") {
        fall(&place);
    }
    let seconds = given("--dance").and_then(|seconds| seconds.parse().ok());
    seconds.map(dance).is_some()
}

/// Проверка сообщения о внутренней ошибке.
#[allow(clippy::panic, reason = "ради неё и вызывают")]
fn fall(place: &str) {
    if place == "main" {
        panic!("нарочно, в главном потоке");
    }
    let fallen = std::thread::Builder::new()
        .name("игра".into())
        .spawn(|| panic!("нарочно, в потоке игры"));
    if let Ok(fallen) = fallen {
        let _ = fallen.join();
    }
}

/// Страницы для печати на всех языках. Вместо текста песни заглушка, длиной с настоящий.
fn papers(folder: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let song = Song::built_in()?;
    let words = sheet::parse(&sheet::arranged(&[WORDS; 5].join("\n"), song.sections()));
    std::fs::create_dir_all(folder)?;
    for l in Lang::ALL {
        let page = print::page(l, &song, &words);
        let name = format!("print-{}.html", l.pick("uk", "en"));
        std::fs::write(folder.join(name), page)?;
    }
    Ok(())
}

fn shoot(folder: PathBuf) {
    let options = NativeOptions {
        viewport: ViewportBuilder::default().with_clamp_size_to_monitor_size(false),
        ..NativeOptions::default()
    };
    let shown = eframe::run_native(
        "Снимки",
        options,
        Box::new(|cc| {
            theme::install(&cc.egui_ctx);
            fs::create_dir_all(&folder)?;
            Ok(Box::new(Shots {
                folder,
                queue: all()?,
                artist: Artist::new(true),
                frame: 0,
            }))
        }),
    );
    if let Err(error) = shown {
        eprintln!("{error}");
    }
}

struct Shots {
    folder: PathBuf,
    queue: VecDeque<Shot>,
    artist: Artist,
    frame: usize,
}

impl eframe::App for Shots {
    /// Мышь пользователя снимку не нужна, только своё нажатие.
    fn raw_input_hook(&mut self, _: &Context, input: &mut RawInput) {
        input.events.clear();
        let Some(at) = self.queue.front().and_then(|shot| shot.click) else {
            return;
        };
        // Второе нажатие, после снимка, закрывает список
        let pressed = match self.frame {
            6 | OPENED => true,
            7 | CLOSED => false,
            _ => return,
        };
        let press = Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        input.events.extend([Event::PointerMoved(at), press]);
        if self.frame == CLOSED {
            input.events.push(Event::PointerGone);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut Frame) {
        let ctx = ui.ctx().clone();
        let Some(shot) = self.queue.front() else {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        };
        ctx.request_repaint();
        if self.frame == 0 {
            ctx.set_theme(shot.theme);
            let native = ctx.native_pixels_per_point().unwrap_or(1.0);
            ctx.set_zoom_factor(shot.scale / native);
        } else if self.frame == 2 {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(shot.size.into()));
        }
        if shot.model.cursor.is_some() && self.frame == 4 {
            ctx.memory_mut(|m| m.request_focus(view::score::id(1)));
        }
        // Мышь пользователя снимку не нужна, поэтому события отбрасываем
        let _ = view::show(ui, &shot.model, &mut self.artist);
        if self.frame == SETTLE {
            let path = self.folder.join(format!("{}.png", shot.name));
            ctx.request_screenshot(move |image| {
                let [width, height] = image.resolution();
                let icon = IconData {
                    rgba: image.pixels().iter().flat_map(|p| p.to_array()).collect(),
                    width: width as u32,
                    height: height as u32,
                };
                let saved = icon
                    .to_png_bytes()
                    .and_then(|bytes| fs::write(&path, bytes).map_err(|error| error.to_string()));
                match saved {
                    Ok(()) => println!("{} {width}×{height}", path.display()),
                    Err(error) => eprintln!("{}: {error}", path.display()),
                }
            });
        }
        self.frame += 1;
        if self.frame > SETTLE + 4 {
            self.frame = 0;
            self.queue.pop_front();
        }
    }

    fn clear_color(&self, _: &eframe::egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 1.0]
    }
}

/// Беззвучная игра: доля идёт по часам.
struct Dance {
    model: Model,
    artist: Artist,
    started: Option<Instant>,
    last: Instant,
    /// Миллисекунды между кадрами и на разметку кадра.
    gaps: Vec<f64>,
    work: Vec<f64>,
    seconds: f64,
}

fn dance(seconds: f64) {
    let options = NativeOptions {
        viewport: ViewportBuilder::default().with_inner_size([1280.0, 900.0]),
        ..NativeOptions::default()
    };
    let shown = eframe::run_native(
        "Беззвучная игра",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            Ok(Box::new(Dance {
                model: model(Vec::new())?,
                artist: Artist::new(true),
                started: None,
                last: Instant::now(),
                gaps: Vec::new(),
                work: Vec::new(),
                seconds,
            }))
        }),
    );
    if let Err(error) = shown {
        eprintln!("{error}");
    }
}

impl eframe::App for Dance {
    fn ui(&mut self, ui: &mut Ui, _: &mut Frame) {
        let now = Instant::now();
        // Первая секунда уходит на шрифты и появление окна
        let started = *self.started.get_or_insert(now + Duration::from_secs(1));
        let time = now.saturating_duration_since(started).as_secs_f64();
        let beat = time * 82.0 / 60.0;
        let cycle = 4 + (beat / 16.0) as usize;
        let _ = self
            .model
            .update(playing(cycle, beat % 16.0, Delay::Unknown));
        let _ = view::show(ui, &self.model, &mut self.artist);
        if time > 0.0 {
            self.gaps.push((now - self.last).as_secs_f64() * 1000.0);
            self.work.push(now.elapsed().as_secs_f64() * 1000.0);
        }
        self.last = now;
        ui.ctx().request_repaint();
        if time > self.seconds {
            for (name, times) in [
                ("между кадрами", &mut self.gaps),
                ("разметка", &mut self.work),
            ] {
                times.sort_by(f64::total_cmp);
                let at = |part: f64| times[(part * (times.len() - 1) as f64) as usize];
                println!(
                    "{name}, мс: медиана {:.2}, 99 % {:.2}, максимум {:.2}, кадров {}",
                    at(0.5),
                    at(0.99),
                    at(1.0),
                    times.len()
                );
            }
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            self.seconds = f64::INFINITY;
        }
    }
}

fn model(messages: Vec<Message>) -> Result<Model, zd_core::song::SongError> {
    let part = Part::new(Song::built_in()?, &Edits::default());
    let mut model = Model::new(Settings::default(), part);
    for message in messages {
        let _ = model.update(message);
    }
    Ok(model)
}

fn pulse(beat: f64) -> Pulse {
    Pulse {
        beat: Beat(beat),
        count: beat.rem_euclid(4.0) as usize,
    }
}

/// Метроном отсчитывает третью долю, гитары ещё нет.
fn counting(delay: Delay) -> Message {
    let mut message = playing(0, 0.0, delay);
    if let Message::Live(Snapshot {
        stage: Stage::Listening(view),
        level,
        ..
    }) = &mut message
    {
        (view.phase, view.position, view.heard) = (Phase::Waiting, None, None);
        (view.queued, view.metronome, *level) = (None, Some(pulse(2.05)), 0.002);
        view.counting = true;
    }
    message
}

/// Четыре щелчка прозвучали, теперь очередь гитары.
fn entering(phase: Phase) -> Message {
    let mut message = counting(Delay::Measured(Seconds(0.187)));
    if let Message::Live(Snapshot {
        stage: Stage::Listening(view),
        ..
    }) = &mut message
    {
        (view.phase, view.counting, view.metronome) = (phase, false, Some(pulse(4.05)));
    }
    message
}

/// Игра записывается уже полторы минуты.
fn recording(delay: Delay) -> Message {
    let mut message = playing(5, 6.5, delay);
    if let Message::Live(live) = &mut message {
        live.recorded = Some(Seconds(93.0));
    }
    message
}

fn playing(cycle: usize, at: f64, delay: Delay) -> Message {
    Message::Live(Snapshot {
        stage: Stage::Listening(View {
            phase: Phase::Playing,
            cycle,
            queued: Some(cycle + 3),
            position: Some((CyclePos(at), Bpm(82.0))),
            confidence: 0.9,
            heard: Some(Chord::C),
            deaf: false,
            voice: false,
            counting: false,
            metronome: Some(pulse(at + 4.0)),
        }),
        level: 0.12,
        delay,
        tape: Seconds(60.0),
        ..Snapshot::default()
    })
}

/// Микрофон заглох от барабанов.
fn deaf(delay: Delay) -> Message {
    let mut message = playing(5, 6.5, delay);
    if let Message::Live(Snapshot {
        stage: Stage::Listening(view),
        level,
        ..
    }) = &mut message
    {
        (view.deaf, view.heard, *level) = (true, None, 0.002);
    }
    message
}

/// Проверка на середине второго такта.
fn trial(delay: Delay) -> Result<Message, zd_core::song::SongError> {
    let report = Some(Arc::new(sample_report()?));
    Ok(match playing(5, 6.5, delay) {
        Message::Live(live) => Message::Live(Snapshot { report, ..live }),
        other => other,
    })
}

/// Вместо текста песни: его в программе нет.
const WORDS: &str = "[Куплет 1]\nтут буде перший рядок твого тексту\nа тут уже другий рядок того ж \
                     куплета\nтретій рядок знову починає коло\nі четвертий рядок його \
                     замикає\n\n[Приспів]\nу приспіві акорди йдуть так само\nпо два на кожен \
                     рядок\n";

/// Круг и полтора такта, сыгранные боем песни. В третьем такте вместо G звучит Em, перед ним удар по
/// открытым струнам, а D/F# взят с опозданием.
fn sample_report() -> Result<Report, zd_core::song::SongError> {
    const FPS: f64 = 100.0;
    const LATE: f64 = 0.3;
    const STRUMS: [f64; 6] = [0.0, 1.0, 1.52, 2.5, 3.0, 3.5];
    let score = Song::built_in()?.score();
    let bpm = Bpm(82.0);
    let mut trial = Trial::default();
    for i in 0..(bpm.duration_of(22.5).0 * FPS) as u64 {
        let at = Seconds(i as f64 / FPS);
        let beat = bpm.beats_in(at);
        let (bar, inside) = ((beat / 4.0) as usize, beat % 4.0);
        let played = match (bar, inside) {
            (1, 3.5..) => 2,
            (3, ..LATE) => 0,
            _ => [0, 1, 0, 3, 0, 1][bar.min(5)],
        };
        let strike = |&strum: &f64| {
            let strum = if bar == 3 && strum == 0.0 {
                LATE
            } else {
                strum
            };
            let level = if strum % 1.0 == 0.0 { 0.9 } else { 0.55 };
            level * (-((inside - strum) / 0.03).powi(2)).exp()
        };
        let view = View {
            phase: Phase::Playing,
            cycle: 4 + bar / 4,
            queued: None,
            position: Some((CyclePos(beat % 16.0), bpm)),
            confidence: 0.9,
            heard: Some(Chord::ALL[played]),
            deaf: false,
            voice: false,
            counting: false,
            metronome: None,
        };
        let mut scores = [0.12; Chord::COUNT];
        scores[played] = 0.86;
        let frame = ZdFrame {
            onset: STRUMS.iter().map(strike).fold(0.0, f64::max),
            scores,
            rms: 0.1,
            steady: 1.0,
            muted: false,
            end: Samples(i * 480),
        };
        trial = trial.hear(&frame, zd_core::time::Instant(at.0), &view, &score);
    }
    Ok(trial.report().clone())
}

fn all() -> Result<VecDeque<Shot>, zd_core::song::SongError> {
    let device = |name: &str| DeviceInfo {
        id: name.into(),
        name: name.into(),
        is_default: true,
        hz: 48_000,
        channels: 2,
        raw: Some(true),
        bluetooth: false,
        container: None,
    };
    let devices = || Message::Devices {
        inputs: vec![device("Мікрофон (Realtek Audio)")],
        outputs: vec![device("Динаміки (Realtek Audio)")],
    };
    let measured = Delay::Measured(Seconds(0.187));
    let mut shots = VecDeque::new();
    for (look, theme) in [
        ("light", ThemePreference::Light),
        ("dark", ThemePreference::Dark),
    ] {
        for (percent, scale) in [(100, 1.0), (150, 1.5)] {
            for (state, messages) in [
                ("idle", vec![devices()]),
                (
                    "playing",
                    vec![devices(), Message::Listen, playing(5, 6.5, measured)],
                ),
            ] {
                shots.push_back(Shot {
                    name: format!("{state}-{look}-{percent}"),
                    model: model(messages)?,
                    theme,
                    scale,
                    size: [1280.0, 900.0],
                    click: None,
                });
            }
        }
        for (name, size, messages) in [
            (
                "page",
                [1280.0, 1500.0],
                vec![devices(), Message::Listen, playing(5, 8.02, measured)],
            ),
            (
                "narrow",
                [720.0, 1900.0],
                vec![
                    devices(),
                    playing(9, 2.3, Delay::Unknown),
                    Message::MoveCursor(Cell::first(1)),
                ],
            ),
            ("small", [720.0, 640.0], vec![devices()]),
            (
                "low",
                [1280.0, 640.0],
                vec![devices(), Message::Listen, playing(5, 6.5, measured)],
            ),
            ("low-idle", [1280.0, 640.0], vec![devices()]),
            ("languages", [1280.0, 640.0], vec![devices()]),
            (
                "count",
                [1280.0, 640.0],
                vec![devices(), Message::Listen, counting(measured)],
            ),
            (
                "enter",
                [1280.0, 640.0],
                vec![devices(), Message::Listen, entering(Phase::Waiting)],
            ),
            (
                "enter-narrow",
                [720.0, 760.0],
                vec![
                    Message::Language(Lang::En),
                    Message::Record(true),
                    Message::Listen,
                    entering(Phase::Locking),
                ],
            ),
            (
                "recording",
                [1280.0, 640.0],
                vec![
                    devices(),
                    Message::Record(true),
                    Message::Listen,
                    recording(measured),
                ],
            ),
            (
                "recorded",
                [1280.0, 1500.0],
                vec![
                    devices(),
                    Message::Record(true),
                    Message::Listen,
                    recording(measured),
                    Message::Stop,
                    Message::Live(Snapshot::default()),
                    Message::Engine(engine::Event::Recorded {
                        path: "Zombie 3.wav".into(),
                        length: Seconds(192.0),
                        measured: true,
                    }),
                ],
            ),
            (
                "deaf",
                [1280.0, 760.0],
                vec![devices(), Message::Listen, deaf(measured)],
            ),
            (
                "trial",
                [1280.0, 640.0],
                vec![devices(), Message::Trial, trial(measured)?],
            ),
            (
                "trial-en",
                [1280.0, 640.0],
                vec![
                    Message::Language(Lang::En),
                    devices(),
                    Message::Trial,
                    trial(measured)?,
                ],
            ),
            (
                "narrow-en",
                [720.0, 1900.0],
                vec![Message::Language(Lang::En), devices()],
            ),
            (
                "subtitles",
                [1280.0, 640.0],
                vec![
                    devices(),
                    Message::Words(WORDS.into()),
                    Message::Listen,
                    playing(5, 9.2, measured),
                ],
            ),
            (
                "subtitles-tall",
                [1280.0, 900.0],
                vec![
                    devices(),
                    Message::Words(WORDS.into()),
                    Message::Listen,
                    playing(5, 13.2, measured),
                ],
            ),
            (
                "subtitles-narrow",
                [720.0, 900.0],
                vec![
                    Message::Language(Lang::En),
                    Message::Words(
                        "[Verse 1]\n[Em]a rather long line of your own words [C]that needs a second row\nnext".into(),
                    ),
                    Message::Listen,
                    playing(4, 1.6, measured),
                ],
            ),
            (
                "subtitles-long",
                [1280.0, 640.0],
                vec![
                    Message::Words(
                        "[Куплет 1]\n[Em]тут буде довгий рядок твого тексту, на шіст[C]десят літер із гаком\nдалі".into(),
                    ),
                    Message::Listen,
                    playing(4, 5.1, measured),
                ],
            ),
            (
                "subtitles-wait",
                [1280.0, 640.0],
                vec![
                    devices(),
                    Message::Words(WORDS.into()),
                    Message::Listen,
                    playing(2, 6.5, measured),
                ],
            ),
            (
                "chords",
                [1280.0, 640.0],
                vec![devices(), Message::Help(Some(Topic::Chords))],
            ),
            (
                "chords-en",
                [1280.0, 900.0],
                vec![
                    Message::Language(Lang::En),
                    Message::Help(Some(Topic::Chords)),
                ],
            ),
            (
                "strumming",
                [1280.0, 640.0],
                vec![devices(), Message::Help(Some(Topic::Strumming))],
            ),
            (
                "song",
                [1280.0, 640.0],
                vec![
                    devices(),
                    playing(5, 6.5, measured),
                    Message::Words(WORDS.into()),
                    Message::ArrangeChords,
                    Message::Write(false),
                    Message::Help(Some(Topic::Song)),
                ],
            ),
            (
                "song-empty",
                [1280.0, 640.0],
                vec![Message::Help(Some(Topic::Song))],
            ),
            (
                "song-narrow",
                [720.0, 1100.0],
                vec![
                    Message::Language(Lang::En),
                    Message::Words("[Verse 1]\nEm         C\nyour own words go here\nG       D/F#\nand here they go on".into()),
                    Message::Help(Some(Topic::Song)),
                ],
            ),
            (
                "about",
                [1280.0, 900.0],
                vec![devices(), Message::About(true)],
            ),
        ] {
            shots.push_back(Shot {
                name: format!("{name}-{look}"),
                model: model(messages)?,
                theme,
                scale: 1.0,
                size,
                click: (name == "languages").then_some(pos2(1190.0, 341.0)),
            });
        }
    }
    Ok(shots)
}
