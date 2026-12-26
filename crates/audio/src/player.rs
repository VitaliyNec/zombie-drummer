//! Саундчек, игра под гитару и показ партии. Один и тот же код для Windows и для симуляции.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use zd_core::chords::Tuning;
use zd_core::echo::{
    EchoPath, PLAYING_CLARITY, SOUNDCHECK_CLARITY, SWEEP, TAIL, Tape, TapeRecorder, measure_path,
};
use zd_core::metronome::Click;
use zd_core::performer::{Block, Choice, Latency, Order, Performer};
use zd_core::session::{Config, Hit, Input, Phase, Session, View};
use zd_core::time::{Instant, Seconds};
use zd_core::trial::Report;

use crate::ears::{Aligned, Ears, Health};
use crate::sound::{Command, Device, Sound, SoundError};
use crate::tape::{LastMinute, Take};

/// Через сколько после команды начинается свист.
const SWEEP_IN: Seconds = Seconds(0.15);
/// Сколько всего пишется саундчек.
const CHECK: Seconds = Seconds(SWEEP.0 + TAIL.0 + 0.25);
/// Сколько ждём, пока устройства начнут отдавать звук.
const START_PATIENCE: f64 = 3.0;
/// На сколько вперёд отдаются удары, когда гитары нет.
const DEMO_AHEAD: Seconds = Seconds(0.25);

/// Ждёт, пока оба устройства не начнут отдавать звук.
struct Start {
    asked: Instant,
    done: bool,
}

impl Start {
    fn new(asked: Instant) -> Self {
        Self { asked, done: false }
    }

    /// `heard`: пришёл ли сейчас блок микрофона. `true`: оба устройства работают.
    fn check(&mut self, now: Instant, ears: &Ears, heard: bool) -> Result<bool, SoundError> {
        let playing = ears.output_is_running();
        self.done |= heard && playing;
        if self.done || (now - self.asked).0 <= START_PATIENCE {
            return Ok(self.done);
        }
        let device = if playing {
            Device::Input
        } else {
            Device::Output
        };
        Err(SoundError::Lost { device })
    }
}

/// Чем кончился саундчек.
#[derive(Clone, PartialEq, Debug)]
pub enum Checked {
    /// Барабаны слышны в микрофоне.
    Heard(EchoPath),
    /// Не слышны: человек в наушниках.
    NotHeard,
    /// Человек передумал.
    Interrupted,
}

/// Свистит и слушает, через сколько свист вернётся в микрофон. Только по просьбе человека: перед
/// игрой задержку измеряют щелчки отсчёта.
///
/// `go_on` видит каждый блок и может прервать проверку.
pub fn soundcheck(
    sound: &mut impl Sound,
    ears: &mut Ears,
    mut go_on: impl FnMut(&Aligned) -> bool,
) -> Result<Checked, SoundError> {
    // Моно: путь до микрофона один, и замер чище
    sound.send(Command::Mono(true));
    let mut start = Start::new(sound.now());
    let mut recorder = TapeRecorder::new(sound.mic_rate());
    let mut started: Option<Instant> = None;
    loop {
        let block = ears.next(sound)?;
        start.check(sound.now(), ears, block.is_some())?;
        let Some(block) = block else {
            sound.wait();
            continue;
        };
        if !go_on(&block) {
            return Ok(Checked::Interrupted);
        }
        if started.is_none()
            && let Some(at) = ears.output_at(sound.now() + SWEEP_IN)
        {
            sound.send(Command::Sweep { at });
            started = Some(sound.now());
        }
        if let Some(started) = started {
            recorder.push(&block.mic, &block.reference);
            if (block.end - started).0 > CHECK.0 {
                let path = measure_path(&recorder.finish(), SOUNDCHECK_CLARITY);
                return Ok(path.map_or(Checked::NotHeard, Checked::Heard));
            }
        }
    }
}

/// Поиск задержки. Занимает миллисекунды и больше, поэтому в игре идёт в своём потоке.
enum Measurer {
    Background {
        tapes: Sender<Tape>,
        answers: Receiver<Option<EchoPath>>,
    },
    /// Сразу на месте: в симуляции время не идёт, пока мы считаем.
    Inline(Option<Option<EchoPath>>),
}

impl Measurer {
    fn background() -> Self {
        let (tapes, inbox) = channel::<Tape>();
        let (outbox, answers) = channel();
        let worker = thread::Builder::new()
            .name("delay search".into())
            .spawn(move || {
                for tape in inbox {
                    let found = measure_path(&tape, PLAYING_CLARITY);
                    if outbox.send(found).is_err() {
                        return;
                    }
                }
            });
        match worker {
            Ok(_) => Self::Background { tapes, answers },
            Err(_) => Self::Inline(None),
        }
    }

    fn start(&mut self, tape: Tape) {
        match self {
            Self::Background { tapes, .. } => {
                // Поток живёт, пока жив приёмник, а потерянный замер повторится через 4 секунды
                let _ = tapes.send(tape);
            }
            Self::Inline(answer) => *answer = Some(measure_path(&tape, PLAYING_CLARITY)),
        }
    }

    fn answer(&mut self) -> Option<Option<EchoPath>> {
        match self {
            Self::Background { answers, .. } => answers.try_recv().ok(),
            Self::Inline(answer) => answer.take(),
        }
    }
}

/// Где искать задержку во время игры.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Search {
    Background,
    Inline,
}

/// Что случилось за шаг.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Step {
    /// Был ли новый блок микрофона. Если нет, пора подождать.
    pub heard: bool,
    /// Самый громкий отсчёт входа в этом блоке.
    pub peak: f32,
    /// Назначенные удары и отсчёты выхода, на которых они начнутся.
    pub hits: Vec<(Hit, u64)>,
    /// Щелчки метронома и отсчёты выхода, на которых они начнутся.
    pub clicks: Vec<(Click, u64)>,
    /// Задержка нашлась во время игры: её стоит запомнить для этой пары устройств.
    pub found: Option<Seconds>,
}

/// Игра под гитару.
pub struct Listening {
    ears: Ears,
    performer: Performer,
    measurer: Measurer,
    start: Start,
    tape: LastMinute,
    /// Запись всей игры, если её просили.
    take: Option<Take>,
}

impl Listening {
    pub fn new(
        sound: &mut impl Sound,
        ears: Ears,
        choice: Choice,
        latency: Latency,
        search: Search,
        record: bool,
    ) -> Self {
        let rate = sound.mic_rate();
        // Из колонок играем моно: барабаны вычитаются чище
        sound.send(Command::Mono(latency.path().is_some()));
        Self {
            ears,
            performer: Performer::new(rate, choice, latency),
            measurer: match search {
                Search::Background => Measurer::background(),
                Search::Inline => Measurer::Inline(None),
            },
            start: Start::new(sound.now()),
            tape: LastMinute::new(rate),
            take: record.then(|| Take::new(rate)),
        }
    }

    /// Обрабатывает один блок, если он пришёл.
    /// Себя возвращает и при сбое: последняя минута нужна как раз тогда.
    pub fn step(mut self, sound: &mut impl Sound) -> (Self, Result<Step, SoundError>) {
        let mut step = Step::default();
        if let Some(found) = self.measurer.answer() {
            let changed;
            (self.performer, changed) = self.performer.leak_measured(found);
            if changed {
                sound.send(Command::Mono(true));
                step.found = Some(self.performer.latency().seconds());
            }
        }
        let now = sound.now();
        let heard = self.ears.next(sound).and_then(|block| {
            let ready = self.start.check(now, &self.ears, block.is_some())?;
            Ok((block, ready))
        });
        let (block, ready) = match heard {
            Ok((Some(block), ready)) => (block, ready),
            Ok((None, _)) => return (self, Ok(step)),
            Err(error) => return (self, Err(error)),
        };
        self.tape.push(&block.mic, &block.reference);
        if let Some(take) = &mut self.take {
            take.push(&block.mic, &block.reference);
        }
        let hits;
        (self.performer, hits) = self.performer.hear(
            Block {
                mic: &block.mic,
                reference: &block.reference,
                end: block.end,
            },
            now,
        );
        if let Some(take) = &mut self.take
            && self.performer.view(now).phase != Phase::Waiting
        {
            take.begin();
        }
        step.heard = true;
        step.peak = block.peak;
        bass(sound, &self.ears, self.performer.bass_notes());
        step.hits = strike(sound, &self.ears, hits);
        // Пока выход не разогнался, щелчки отсчёта пропали бы
        if ready {
            let clicks;
            (self.performer, clicks) = self.performer.clicks(now);
            step.clicks = click(sound, &self.ears, clicks);
        }
        if let Some(tape) = self.performer.leak_tape(now) {
            self.measurer.start(tape);
        }
        (self, Ok(step))
    }

    #[must_use]
    pub fn order(mut self, order: Order) -> Self {
        self.performer = self.performer.order(order);
        self
    }

    pub fn view(&self, now: Instant) -> View {
        self.performer.view(now)
    }

    pub fn set_bass(&mut self, enabled: bool, auto: bool) {
        self.performer.set_bass(enabled, auto);
    }

    pub fn detected(&self) -> Option<i8> {
        self.performer.detected().map(Tuning::semitones)
    }

    pub fn latency(&self) -> &Latency {
        self.performer.latency()
    }

    /// Что программа расслышала. `None`, если идёт обычная игра.
    pub fn report(&self) -> Option<&Report> {
        self.performer.report()
    }

    pub fn level(&self) -> f64 {
        self.performer.level()
    }

    pub fn health(&self) -> Health {
        self.ears.health()
    }

    /// Последняя минута звука.
    pub fn tape(&self) -> &LastMinute {
        &self.tape
    }

    /// Сколько уже записано. `None`: не пишем или гитары ещё не было.
    pub fn recorded(&self) -> Option<Seconds> {
        self.take.as_ref()?.length()
    }

    /// Отдаёт запись, в которую больше не помещается, и начинает следующую.
    pub fn take_full(&mut self) -> Option<Take> {
        let full = self.take.take_if(|take| take.is_full())?;
        self.take = Some(Take::new(full.rate()));
        Some(full)
    }

    /// Включает запись на ходу или выключает и отдаёт то, что уже есть.
    pub fn record(&mut self, on: bool) -> Option<Take> {
        if !on {
            return self.take.take();
        }
        let rate = self.tape.rate();
        self.take.get_or_insert_with(|| Take::new(rate));
        None
    }

    pub fn into_tapes(self) -> (LastMinute, Option<Take>) {
        (self.tape, self.take)
    }
}

fn bass(sound: &mut impl Sound, ears: &Ears, notes: impl Iterator<Item = zd_core::bass::Note>) {
    for note in notes {
        if let Some(at) = ears.output_at(note.at) {
            sound.send(Command::Bass { at, note });
        }
    }
}

/// Отдаёт удары карте на точных отсчётах.
fn strike(sound: &mut impl Sound, ears: &Ears, hits: Vec<Hit>) -> Vec<(Hit, u64)> {
    hits.into_iter()
        .filter_map(|hit| {
            let at = ears.output_at(hit.at)?;
            sound.send(Command::Hit {
                instrument: hit.instrument,
                velocity: hit.velocity,
                at,
            });
            Some((hit, at))
        })
        .collect()
}

fn click(sound: &mut impl Sound, ears: &Ears, clicks: Vec<Click>) -> Vec<(Click, u64)> {
    clicks
        .into_iter()
        .filter_map(|click| {
            let at = ears.output_at(click.at)?;
            let accent = click.accent;
            sound.send(Command::Click { at, accent });
            Some((click, at))
        })
        .collect()
}

/// Показ партии без гитары: нужен только выход.
pub struct Demo {
    bass: Option<Tuning>,
    ears: Ears,
    config: Config,
    /// `None`, пока выход не разогнался.
    session: Option<Session>,
}

impl Demo {
    pub fn new(sound: &mut impl Sound, ears: Ears, config: Config) -> Self {
        sound.send(Command::Mono(false));
        Self {
            ears,
            config,
            session: None,
            bass: None,
        }
    }

    pub fn set_bass(&mut self, tuning: Option<Tuning>) {
        self.bass = tuning;
    }

    pub fn step(mut self, sound: &mut impl Sound) -> Result<(Self, Vec<(Hit, u64)>), SoundError> {
        // Микрофона нет, но копия выхода приносит его часы
        self.ears.next(sound)?;
        let now = sound.now();
        if self.session.is_none() && self.ears.output_is_running() {
            self.session = Some(Session::demo(self.config.clone(), now + SWEEP_IN));
        }
        let Some(mut session) = self.session.take() else {
            return Ok((self, Vec::new()));
        };
        session.set_bass(self.bass);
        let ahead = DEMO_AHEAD;
        let (session, hits) = session.update(Input::Due { now, ahead });
        let (mut session, clicks) = session.clicks(now, ahead);
        bass(sound, &self.ears, session.bass_notes());
        self.session = Some(session);
        let hits = strike(sound, &self.ears, hits);
        click(sound, &self.ears, clicks);
        Ok((self, hits))
    }

    #[must_use]
    pub fn input(mut self, input: Input<'_>) -> Self {
        self.session = self.session.map(|s| s.update(input).0);
        self
    }

    /// `None`, пока выход не разогнался.
    pub fn view(&self, now: Instant) -> Option<View> {
        self.session.as_ref().map(|s| s.view(now))
    }

    pub fn is_over(&self, now: Instant) -> bool {
        self.view(now).is_some_and(|v| v.phase == Phase::Finished)
    }

    pub fn health(&self) -> Health {
        self.ears.health()
    }
}
