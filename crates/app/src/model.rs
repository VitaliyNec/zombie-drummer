//! Состояние окна. Меняет его только [`Model::update`], и только от событий. Всё, что касается
//! внешнего мира, она не делает сама, а возвращает списком [`Effect`].

use std::path::PathBuf;
use std::sync::Arc;

use zd_audio::devices::DeviceInfo;
use zd_audio::engine::{BassMix, Delay, Event, Request, Setup, Snapshot, Stage};
use zd_audio::live::Devices;
use zd_audio::sound::SoundError;
use zd_core::midi::{MidiError, MidiPart};
use zd_core::performer::{Choice, Order};
use zd_core::session::{Phase, View};
use zd_core::song::{Lane, STEPS};
use zd_core::time::{Instant, Seconds};
use zd_core::trial::Report;
use zd_sampler::{KitName, volume_gain};

use crate::lang::Lang;
use crate::part::{Midi, Part};
use crate::settings::{Chosen, Pair, Settings};
use crate::sheet::{self, Words};
use crate::subtitles::{Now, Subtitles};

/// Раздел справки.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Topic {
    Chords,
    Strumming,
    Song,
}

/// Подсказка гитаристу перед вступлением барабанов.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cue {
    /// Идёт отсчёт, прозвучала эта доля от нуля. `None`: ещё ни одной.
    Count(Option<usize>),
    /// Пора вступать.
    Enter,
    /// Гитару слышно, темп ловится.
    Keep,
}

/// Клетка сетки под клавиатурным курсором.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cell {
    pub bar: usize,
    pub lane: Lane,
    pub step: usize,
}

impl Cell {
    pub const fn first(bar: usize) -> Self {
        Self {
            bar,
            lane: Lane::Crash,
            step: 0,
        }
    }

    /// Соседняя клетка того же такта. За край курсор не уходит.
    #[must_use]
    pub fn moved(self, right: isize, down: isize) -> Self {
        let step = self.step.saturating_add_signed(right).min(STEPS - 1);
        let row = (self.lane as usize).saturating_add_signed(down);
        Self {
            lane: Lane::ALL.get(row).copied().unwrap_or(self.lane),
            step,
            ..self
        }
    }
}

/// Что окно должно сказать. Слова к этому подбирает [`crate::texts::note`], когда рисует, поэтому
/// при смене языка меняются и они.
#[derive(Clone, PartialEq, Debug)]
pub enum Note {
    /// Папка настроек недоступна.
    NoFolder(String),
    Failed(SoundError),
    /// Поток игры упал.
    Crashed,
    Stopped,
    DemoStopped,
    TrialStopped,
    DemoOver,
    Whistling,
    Measured(Seconds),
    WhistleLost,
    /// Правке мешает загруженный MIDI.
    MidiPlays,
    MidiLoaded {
        name: String,
        hits: usize,
        halved: bool,
    },
    MidiFailed {
        name: String,
        why: MidiProblem,
    },
    TapeShort,
    TapeSaved {
        name: String,
        length: Seconds,
    },
    TapeEmpty,
    TapeFailed(String),
    /// Вся игра лежит в файле. `measured`: барабаны в нём стоят на своём месте.
    Recorded {
        name: String,
        length: Seconds,
        measured: bool,
        /// Микрофон глох от барабанов, и гитары местами не слышно.
        muted: bool,
    },
    NotRecorded(String),
    /// Файл или папка не открылись.
    NotOpened(String),
    /// Страница для печати открывается.
    Printing,
    NotPrinted(String),
}

/// Подписи под кнопками.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Notes {
    pub delay: Option<Note>,
    pub midi: Option<Note>,
    pub tape: Option<Note>,
    pub takes: Option<Note>,
    pub score: Option<Note>,
    pub print: Option<Note>,
}

pub struct Model {
    pub settings: Settings,
    pub part: Part,
    /// Круг, с которого начнём, пока ничего не играет.
    cell: usize,
    pub live: Snapshot,
    /// Что программа расслышала. `Some`, пока на экране проверка, даже если она уже остановлена.
    pub trial: Option<Arc<Report>>,
    /// За эту игру микрофон хоть раз заглох от барабанов.
    pub deafened: bool,
    /// Последнее, что нужно сказать, пока ничего не играет.
    pub said: Option<Note>,
    pub notes: Notes,
    /// Папка с записями игры.
    pub takes: PathBuf,
    /// Последняя запись: её можно послушать.
    pub taken: Option<PathBuf>,
    pub cursor: Option<Cell>,
    pub inputs: Vec<DeviceInfo>,
    pub outputs: Vec<DeviceInfo>,
    /// Для каких устройств была последняя игра.
    played_on: Option<Pair>,
    pub about: bool,
    /// Открытый раздел справки.
    pub help: Option<Topic>,
    /// Текст песни, который вставил человек. Меняет его только [`Model::rewrite`].
    words: Words,
    subtitles: Subtitles,
    /// Текст сейчас правят.
    pub writing: bool,
}

/// Что сделал человек или что случилось.
#[derive(Clone, Debug)]
pub enum Message {
    Listen,
    /// Слушать без барабанов и показывать, что расслышано.
    Trial,
    /// Убрать итоги проверки с экрана.
    TrialOver,
    Demo,
    Stop,
    /// Пробел: запустить или остановить.
    Toggle,
    Downbeat(Instant),
    Jump(usize),
    /// Соседняя часть песни.
    Section(isize),
    Repeat(bool),
    Edit(Cell),
    MoveCursor(Cell),
    Undo,
    Reset,
    Input(Option<Chosen>),
    Output(Option<Chosen>),
    /// Занимать микрофон только для себя.
    Direct(bool),
    Tuning(i8),
    Nudge(i32),
    Kit(KitName),
    Volume(u8),
    Bass(bool),
    BassAuto(bool),
    BassVolume(u8),
    Tempo(u16),
    Metronome(bool),
    Subtitles(bool),
    Record(bool),
    /// Послушать последнюю запись.
    PlayTake,
    /// Открыть папку с записями.
    ShowTakes,
    NotOpened(String),
    Language(Lang),
    Measure,
    PickMidi,
    Midi {
        name: String,
        part: Result<MidiPart, MidiProblem>,
    },
    RemoveMidi,
    ShiftMidi(i32),
    PickTape,
    SaveTape(PathBuf),
    About(bool),
    Help(Option<Topic>),
    /// Человек изменил текст песни.
    Words(String),
    /// Начать или закончить правку текста.
    Write(bool),
    ArrangeChords,
    RemoveChords,
    Print,
    /// Страница для печати открылась или нет.
    Printed(Result<(), String>),
    Devices {
        inputs: Vec<DeviceInfo>,
        outputs: Vec<DeviceInfo>,
    },
    Engine(Event),
    Live(Snapshot),
    /// Поток игры упал.
    Dead,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum MidiProblem {
    Unreadable(String),
    TooBig,
    Wrong(MidiError),
}

/// Что сделать снаружи.
#[derive(Clone, Debug)]
pub enum Effect {
    Engine(Request),
    SaveSettings,
    SaveEdits,
    SaveWords,
    Print,
    /// Заголовок окна на новом языке.
    Retitle,
    PickMidi,
    /// Предложить имя файла и спросить, куда его положить.
    PickTape(String),
    /// Открыть файл или папку тем, что для них назначено в Windows.
    Open(PathBuf),
    /// Перечитать список устройств.
    Scout,
}

impl Model {
    pub fn new(settings: Settings, part: Part) -> Self {
        Self {
            settings,
            part,
            cell: 0,
            live: Snapshot::default(),
            trial: None,
            deafened: false,
            said: None,
            notes: Notes::default(),
            takes: PathBuf::new(),
            taken: None,
            cursor: None,
            inputs: Vec::new(),
            outputs: Vec::new(),
            played_on: None,
            about: false,
            help: None,
            words: Words::default(),
            subtitles: Subtitles::default(),
            writing: false,
        }
    }

    pub fn words(&self) -> &Words {
        &self.words
    }

    pub fn subtitles(&self) -> &Subtitles {
        &self.subtitles
    }

    pub fn rewrite(&mut self, text: String) {
        self.subtitles = Subtitles::new(&text, self.part.song().sections());
        self.words.text = text;
    }

    /// Слова, которые поются сейчас. `None`: субтитры выключены, текста нет или ничего не играет.
    pub fn sung(&self) -> Option<Now<'_>> {
        let beat = self.playing_beat().filter(|_| self.settings.subtitles)?;
        let before: usize = self.part.score().cycles()[..self.cycle()]
            .iter()
            .map(|cycle| cycle.chords.len())
            .sum();
        self.subtitles.at(before as f64 * 4.0 + beat)
    }

    /// Что делать гитаристу, пока барабаны не вступили.
    pub fn cue(&self) -> Option<Cue> {
        let Stage::Listening(view) = &self.live.stage else {
            return None;
        };
        match view.phase {
            Phase::Waiting if view.counting => {
                let pulse = view.metronome.filter(|pulse| pulse.beat.0 >= 0.0);
                Some(Cue::Count(pulse.map(|pulse| pulse.count)))
            }
            Phase::Waiting => Some(Cue::Enter),
            Phase::Locking => Some(Cue::Keep),
            Phase::Playing | Phase::Finished => None,
        }
    }

    pub fn lang(&self) -> Lang {
        self.settings.language
    }

    /// Что сейчас играет.
    pub fn view(&self) -> Option<&View> {
        match &self.live.stage {
            Stage::Listening(view) | Stage::Demo(Some(view)) => Some(view),
            Stage::Idle
            | Stage::Preparing
            | Stage::Measuring
            | Stage::Demo(None)
            | Stage::Away(_) => None,
        }
    }

    /// Круг на экране.
    pub fn cycle(&self) -> usize {
        let cycle = self.view().map_or(self.cell, |v| v.cycle);
        cycle.min(self.part.score().cycles().len().saturating_sub(1))
    }

    /// Круг, который начнётся следующим по просьбе человека.
    pub fn queued(&self) -> Option<usize> {
        self.view().and_then(|v| v.queued)
    }

    /// Место в круге, если барабанщику есть что играть.
    pub fn playing_beat(&self) -> Option<f64> {
        let view = self.view()?;
        let plays = self.is_demo() || view.phase == Phase::Playing;
        view.position.filter(|_| plays).map(|(at, _)| at.0)
    }

    pub fn is_idle(&self) -> bool {
        self.live.stage == Stage::Idle
    }

    pub fn is_demo(&self) -> bool {
        matches!(self.live.stage, Stage::Demo(_))
    }

    pub fn is_listening(&self) -> bool {
        matches!(self.live.stage, Stage::Listening(_) | Stage::Away(_))
    }

    /// Готовится или меряет задержку: кнопки запуска подождут.
    pub fn is_busy(&self) -> bool {
        matches!(self.live.stage, Stage::Preparing | Stage::Measuring)
    }

    /// Выбранные устройства с настоящими идентификаторами, даже если выбрано «по умолчанию».
    pub fn pair(&self) -> Pair {
        let resolve = |chosen: &Option<Chosen>, devices: &[DeviceInfo]| match chosen {
            Some(chosen) => Some(chosen.id.clone()),
            None => devices.iter().find(|d| d.is_default).map(|d| d.id.clone()),
        };
        Pair {
            input: resolve(&self.settings.input, &self.inputs),
            output: resolve(&self.settings.output, &self.outputs),
        }
    }

    /// Задержка для выбранных устройств.
    pub fn delay(&self) -> Delay {
        let pair = self.pair();
        match self.live.delay {
            Delay::Measured(delay) if self.played_on.as_ref() == Some(&pair) => {
                Delay::Measured(delay)
            }
            _ => self
                .settings
                .delay_for(&pair)
                .map_or(Delay::Unknown, Delay::Remembered),
        }
    }

    fn bass(&self) -> BassMix {
        BassMix {
            enabled: self.settings.bass,
            auto: self.settings.bass_auto,
            volume: self.settings.bass_volume,
        }
    }

    fn save_bass(&self) -> Vec<Effect> {
        vec![
            Effect::SaveSettings,
            Effect::Engine(Request::Bass(self.bass())),
        ]
    }

    fn setup(&self) -> Setup {
        let id = |chosen: &Option<Chosen>| chosen.as_ref().map(|c| c.id.clone());
        Setup {
            devices: Devices {
                input: id(&self.settings.input),
                output: id(&self.settings.output),
                direct: self.settings.direct,
            },
            choice: Choice {
                score: self.part.score().clone(),
                tuning: self.settings.tuning(),
                start: self.cycle(),
                bpm: self.settings.bpm(),
                repeat: self.settings.repeat,
                nudge: self.settings.nudge(),
                metronome: self.settings.metronome(),
                trial: self.trial.is_some(),
            },
            kit: self.settings.kit,
            volume: self.volume(),
            bass: self.bass(),
            remembered: self.settings.delay_for(&self.pair()),
            record: self.record_to(),
        }
    }

    /// Папка, если игру надо записывать. В проверке барабаны молчат, и песни там не выйдет.
    fn record_to(&self) -> Option<PathBuf> {
        let records = self.settings.record && self.trial.is_none();
        records.then(|| self.takes.clone())
    }

    /// Игра сейчас пишется или начнёт писаться с первым ударом по струнам.
    pub fn is_recording(&self) -> bool {
        self.is_listening() && self.record_to().is_some()
    }

    fn volume(&self) -> f32 {
        volume_gain(f32::from(self.settings.volume))
    }

    #[must_use]
    pub fn update(&mut self, message: Message) -> Vec<Effect> {
        match message {
            Message::Listen => {
                self.trial = None;
                self.listen()
            }
            Message::Trial => {
                self.trial = Some(Arc::default());
                self.listen()
            }
            Message::TrialOver => {
                self.trial = None;
                Vec::new()
            }
            Message::Demo => {
                self.trial = None;
                self.said = None;
                vec![Effect::Engine(Request::Demo(self.setup()))]
            }
            Message::Stop => self.stop(),
            Message::Toggle if self.is_idle() => self.update(Message::Listen),
            Message::Toggle => self.stop(),
            Message::Downbeat(at) => self.order(Order::Downbeat(at)),
            Message::Jump(cycle) => self.jump(cycle),
            Message::Section(step) => {
                let cycles = self.part.score().cycles();
                let last = cycles.last().map_or(0, |c| c.section);
                let section = cycles
                    .get(self.cycle())
                    .map_or(0, |c| c.section.saturating_add_signed(step).min(last));
                let cycle = cycles.iter().position(|c| c.section == section);
                self.jump(cycle.unwrap_or(0))
            }
            Message::Repeat(repeat) => {
                self.settings.repeat = repeat;
                self.saved_with(Order::Repeat(repeat))
            }
            Message::Edit(cell) => {
                self.cursor = Some(cell);
                if self.part.midi().is_some() {
                    self.notes.score = Some(Note::MidiPlays);
                    return Vec::new();
                }
                let cycle = self.cycle();
                self.part = self
                    .part
                    .clone()
                    .toggled(cycle, cell.bar, cell.lane, cell.step);
                self.part_changed()
            }
            Message::MoveCursor(cell) => {
                self.cursor = Some(cell);
                Vec::new()
            }
            Message::Undo => {
                self.part = self.part.clone().undone();
                self.part_changed()
            }
            Message::Reset => {
                self.part = self.part.clone().reset();
                self.part_changed()
            }
            Message::Input(input) => {
                self.settings.input = input;
                self.notes.delay = None;
                self.restarted(false)
            }
            Message::Output(output) => {
                self.settings.output = output;
                self.notes.delay = None;
                self.restarted(true)
            }
            Message::Direct(direct) => {
                self.settings.direct = direct;
                self.notes.delay = None;
                self.restarted(false)
            }
            Message::Tuning(tuning) => {
                self.settings.tuning = tuning;
                self.restarted(self.settings.bass)
            }
            Message::Nudge(ms) => {
                self.settings.nudge_ms = ms;
                let nudge = self.settings.nudge();
                self.saved_with(Order::Nudge(nudge))
            }
            Message::Kit(kit) => {
                self.settings.kit = kit;
                vec![Effect::SaveSettings, Effect::Engine(Request::Kit(kit))]
            }
            Message::Bass(on) => {
                self.settings.bass = on;
                self.save_bass()
            }
            Message::BassAuto(auto) => {
                self.settings.bass_auto = auto;
                self.save_bass()
            }
            Message::BassVolume(volume) => {
                self.settings.bass_volume = volume.min(100);
                self.save_bass()
            }
            Message::Volume(volume) => {
                self.settings.volume = volume;
                let gain = self.volume();
                vec![Effect::SaveSettings, Effect::Engine(Request::Volume(gain))]
            }
            Message::Tempo(tempo) => {
                self.settings.tempo = tempo;
                if self.settings.metronome {
                    self.saved_with(Order::Metronome(self.settings.metronome()))
                } else {
                    vec![Effect::SaveSettings]
                }
            }
            Message::Metronome(on) => {
                self.settings.metronome = on;
                self.saved_with(Order::Metronome(self.settings.metronome()))
            }
            Message::Subtitles(on) => {
                self.settings.subtitles = on || self.subtitles.is_empty();
                if self.subtitles.is_empty() {
                    // Показывать нечего: ведём туда, где вставляют текст
                    self.help = Some(Topic::Song);
                }
                vec![Effect::SaveSettings]
            }
            Message::Record(on) => {
                self.settings.record = on;
                let mut effects = vec![Effect::SaveSettings];
                if self.is_listening() || self.is_busy() {
                    effects.push(Effect::Engine(Request::Record(self.record_to())));
                }
                effects
            }
            Message::PlayTake => self.taken.clone().map(Effect::Open).into_iter().collect(),
            Message::ShowTakes => vec![Effect::Open(self.takes.clone())],
            Message::NotOpened(why) => {
                self.notes.takes = Some(Note::NotOpened(why));
                Vec::new()
            }
            Message::Language(language) => {
                self.settings.language = language;
                vec![Effect::SaveSettings, Effect::Retitle]
            }
            Message::Measure => {
                self.cell = self.cycle();
                self.said = None;
                self.notes.delay = Some(Note::Whistling);
                vec![Effect::Engine(Request::Measure(self.setup()))]
            }
            Message::PickMidi => vec![Effect::PickMidi],
            Message::Midi { name, part } => match part {
                Ok(part) => {
                    self.notes.midi = Some(Note::MidiLoaded {
                        name: name.clone(),
                        hits: part.events.len(),
                        halved: part.halved,
                    });
                    let midi = Midi {
                        name,
                        part,
                        shift: 0,
                    };
                    self.part = self.part.clone().with_midi(Some(midi));
                    self.score_changed()
                }
                Err(why) => {
                    self.notes.midi = Some(Note::MidiFailed { name, why });
                    Vec::new()
                }
            },
            Message::RemoveMidi => {
                self.notes.midi = None;
                self.part = self.part.clone().with_midi(None);
                self.score_changed()
            }
            Message::ShiftMidi(bars) => {
                self.part = self.part.clone().shifted(bars);
                self.score_changed()
            }
            Message::PickTape if self.live.tape.0 < 3.0 => {
                self.notes.tape = Some(Note::TapeShort);
                Vec::new()
            }
            Message::PickTape => vec![Effect::PickTape(self.tape_name())],
            Message::SaveTape(path) => vec![Effect::Engine(Request::SaveTape(path))],
            Message::About(open) => {
                self.about = open;
                Vec::new()
            }
            Message::Help(topic) => {
                self.help = topic;
                self.notes.print = None;
                Vec::new()
            }
            Message::Words(text) => {
                // Стёрли всё или вставили первое: поле остаётся открытым, пока человек не закончит
                self.writing = true;
                self.rewrite(text);
                vec![Effect::SaveWords]
            }
            Message::Write(writing) => {
                self.writing = writing;
                Vec::new()
            }
            Message::ArrangeChords => {
                let text = sheet::arranged(&self.words.text, self.part.song().sections());
                self.rewrite(text);
                vec![Effect::SaveWords]
            }
            Message::RemoveChords => {
                let text = sheet::bare(&self.words.text);
                self.rewrite(text);
                vec![Effect::SaveWords]
            }
            Message::Print => vec![Effect::Print],
            Message::Printed(result) => {
                self.notes.print = Some(match result {
                    Ok(()) => Note::Printing,
                    Err(why) => Note::NotPrinted(why),
                });
                Vec::new()
            }
            Message::Devices { inputs, outputs } => {
                (self.inputs, self.outputs) = (inputs, outputs);
                Vec::new()
            }
            Message::Engine(event) => self.told(event),
            Message::Live(snapshot) => {
                // Устройство могли выдернуть или вернуть: список уже не тот
                let was_away = matches!(self.live.stage, Stage::Away(_));
                let is_away = matches!(snapshot.stage, Stage::Away(_));
                if let Some(view) = self.view() {
                    self.cell = view.cycle;
                }
                self.live = snapshot;
                self.deafened |= self.view().is_some_and(|view| view.deaf);
                if let (Some(trial), Some(report)) = (&mut self.trial, &self.live.report) {
                    *trial = Arc::clone(report);
                }
                if was_away == is_away {
                    Vec::new()
                } else {
                    vec![Effect::Scout]
                }
            }
            Message::Dead => {
                self.live = Snapshot::default();
                self.said = Some(Note::Crashed);
                Vec::new()
            }
        }
    }

    fn listen(&mut self) -> Vec<Effect> {
        self.said = None;
        self.deafened = false;
        self.played_on = Some(self.pair());
        vec![Effect::Engine(Request::Listen(self.setup()))]
    }

    fn stop(&mut self) -> Vec<Effect> {
        if self.is_idle() {
            return Vec::new();
        }
        self.cell = self.cycle();
        self.said = Some(if self.is_demo() {
            Note::DemoStopped
        } else if self.trial.is_some() {
            Note::TrialStopped
        } else {
            Note::Stopped
        });
        if self.live.stage == Stage::Measuring {
            self.notes.delay = None;
        }
        vec![Effect::Engine(Request::Stop)]
    }

    fn jump(&mut self, cycle: usize) -> Vec<Effect> {
        self.cell = cycle;
        self.order(Order::Queue(cycle))
    }

    /// Новое устройство или строй: играть надо заново, с того же круга.
    fn restarted(&mut self, even_demo: bool) -> Vec<Effect> {
        let mut effects = vec![Effect::SaveSettings];
        self.cell = self.cycle();
        let playing = matches!(
            self.live.stage,
            Stage::Preparing | Stage::Listening(_) | Stage::Away(_)
        );
        if even_demo && self.is_demo() {
            effects.push(Effect::Engine(Request::Demo(self.setup())));
        } else if playing {
            effects.extend(self.listen());
        }
        effects
    }

    /// Просьба к тому, что сейчас играет.
    fn order(&self, order: Order) -> Vec<Effect> {
        if self.is_idle() {
            return Vec::new();
        }
        vec![Effect::Engine(Request::Order(order))]
    }

    fn saved_with(&self, order: Order) -> Vec<Effect> {
        let mut effects = self.order(order);
        effects.push(Effect::SaveSettings);
        effects
    }

    fn part_changed(&mut self) -> Vec<Effect> {
        self.notes.score = None;
        let mut effects = self.score_changed();
        effects.push(Effect::SaveEdits);
        effects
    }

    fn score_changed(&mut self) -> Vec<Effect> {
        self.cell = self.cycle();
        self.order(Order::Score(self.part.score().clone()))
    }

    fn told(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Failed(error) => {
                self.notes.delay = None;
                self.said = Some(Note::Failed(error));
                vec![Effect::Scout]
            }
            Event::Measured(Some(delay)) => {
                self.played_on = None;
                self.notes.delay = Some(Note::Measured(delay));
                self.know(delay)
            }
            Event::Measured(None) => {
                self.notes.delay = Some(Note::WhistleLost);
                Vec::new()
            }
            Event::Found(delay) => self.know(delay),
            Event::DemoOver => {
                self.cell = 0;
                self.live.stage = Stage::Idle;
                self.said = Some(Note::DemoOver);
                Vec::new()
            }
            Event::Saved { path, length } => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.notes.tape = Some(Note::TapeSaved {
                    name: name.into_owned(),
                    length,
                });
                Vec::new()
            }
            Event::Recorded {
                path,
                length,
                measured,
            } => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let note = Note::Recorded {
                    name: name.into_owned(),
                    length,
                    measured,
                    muted: self.deafened,
                };
                self.taken = Some(path);
                self.recorded(note)
            }
            Event::NotRecorded(why) => self.recorded(Note::NotRecorded(why)),
            Event::NotSaved(why) => {
                self.notes.tape = Some(why.map_or(Note::TapeEmpty, Note::TapeFailed));
                Vec::new()
            }
        }
    }

    /// Запись дописалась уже после остановки, поэтому итог важнее слова «остановлено».
    fn recorded(&mut self, note: Note) -> Vec<Effect> {
        if self.said == Some(Note::Stopped) {
            self.said = Some(note.clone());
        }
        self.notes.takes = Some(note);
        Vec::new()
    }

    fn know(&mut self, delay: Seconds) -> Vec<Effect> {
        let pair = self.pair();
        self.settings = std::mem::take(&mut self.settings).with_delay(pair, delay);
        vec![Effect::SaveSettings]
    }

    /// Имя файла сразу говорит, с какой задержкой играли и слышны ли барабаны в микрофоне.
    fn tape_name(&self) -> String {
        let delay = match self.live.delay {
            Delay::Unknown => return "zombie-unmeasured-headphones.wav".into(),
            Delay::Remembered(delay) | Delay::Measured(delay) => delay,
        };
        let place = if matches!(self.live.delay, Delay::Measured(_)) {
            "speakers"
        } else {
            "headphones"
        };
        let played = (delay.0 - self.settings.nudge().0).max(0.0) * 1000.0;
        format!("zombie-{played:.0}ms-{place}.wav")
    }
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
