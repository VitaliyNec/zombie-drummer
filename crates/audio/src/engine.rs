//! Поток, который ведёт игру. Окно посылает ему просьбы и читает снимок состояния.
//!
//! Устройства могут пропасть в любой момент: тогда движок говорит об этом, ждёт их и сам
//! продолжает с того же круга.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use log::{info, warn};
use zd_core::performer::{Choice, Latency, Order};
use zd_core::session::{Config, Input, View};
use zd_core::time::{Instant, Seconds};
use zd_core::trial::Report;
use zd_sampler::{KitName, Kits, Sampler};

use crate::devices::output_rate;
use crate::ears::{Aligned, Ears, Health};
use crate::live::{Devices, Live};
use crate::player::{Checked, Demo, Listening, Search, soundcheck};
use crate::sound::{Command, Sound, SoundError};
use crate::tape::{LastMinute, Take};

#[derive(Clone, Copy, Debug, Default)]
pub struct BassMix {
    pub enabled: bool,
    pub auto: bool,
    pub volume: u8,
}

impl BassMix {
    fn gain(self) -> f32 {
        if self.enabled {
            zd_sampler::volume_gain(f32::from(self.volume))
        } else {
            0.0
        }
    }
}

/// Громче этого вход считается перегруженным.
const OVERLOAD: f32 = 0.99;
/// Сколько держится предупреждение о перегрузке.
const OVERLOAD_HOLD: f64 = 2.0;
/// Как часто проверяем, не вернулось ли устройство.
const RETRY: Duration = Duration::from_secs(1);
/// Сколько тишины оставляем после конца партии.
const REST: f64 = 1.5;
/// Примерная задержка самих устройств, пока её не измерили.
const GUESS: f64 = 0.01;

/// Всё, что нужно для запуска.
#[derive(Clone, Debug)]
pub struct Setup {
    pub bass: BassMix,
    pub devices: Devices,
    pub choice: Choice,
    pub kit: KitName,
    /// Усиление из [`zd_sampler::volume_gain`].
    pub volume: f32,
    /// Задержка, измеренная раньше для этой пары устройств.
    pub remembered: Option<Seconds>,
    /// Папка, куда записать всю игру. `None`: не записывать.
    pub record: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub enum Request {
    Bass(BassMix),
    Listen(Setup),
    /// Партия без гитары.
    Demo(Setup),
    /// Измерить задержку в наушниках.
    Measure(Setup),
    Stop,
    Order(Order),
    Volume(f32),
    Kit(KitName),
    SaveTape(PathBuf),
    /// Записывать игру в эту папку. `None`: перестать и сохранить, что есть.
    Record(Option<PathBuf>),
}

/// Чем движок занят.
#[derive(Clone, PartialEq, Debug, Default)]
pub enum Stage {
    #[default]
    Idle,
    Preparing,
    Measuring,
    Listening(View),
    /// `None`, пока выход не разогнался.
    Demo(Option<View>),
    /// Устройство пропало, ждём его.
    Away(SoundError),
}

/// Что известно о задержке звука.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Delay {
    #[default]
    Unknown,
    /// Наушники: измерена раньше.
    Remembered(Seconds),
    /// Барабаны слышны в микрофоне.
    Measured(Seconds),
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Snapshot {
    pub detected: Option<i8>,
    pub stage: Stage,
    /// Громкость гитары без барабанов.
    pub level: f64,
    pub overloaded: bool,
    /// Звук микрофона обрабатывается, и выключить это не вышло.
    pub processed: bool,
    pub delay: Delay,
    pub health: Health,
    /// Сколько отсчётов потеряно, потому что программа не успевала.
    pub dropped: u64,
    /// Сколько звука можно сохранить.
    pub tape: Seconds,
    /// Сколько уже записано. `None`: не пишем или гитары ещё не было.
    pub recorded: Option<Seconds>,
    /// Что программа расслышала. Есть только в проверке слуха.
    pub report: Option<Arc<Report>>,
    /// Время снимка: по нему видно, давно ли был удар.
    pub at: Option<Instant>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Event {
    Failed(SoundError),
    /// Ответ на [`Request::Measure`]. `None`: свиста не слышно.
    Measured(Option<Seconds>),
    /// Задержка нашлась во время игры, её стоит запомнить.
    Found(Seconds),
    /// Партия без гитары доиграла до конца.
    DemoOver,
    Saved {
        path: PathBuf,
        length: Seconds,
    },
    /// Запись не сохранилась. `None`: записывать ещё нечего.
    NotSaved(Option<String>),
    /// Вся игра записана. `measured`: задержка известна, поэтому барабаны стоят на своём месте.
    Recorded {
        path: PathBuf,
        length: Seconds,
        measured: bool,
    },
    NotRecorded(String),
}

/// Откуда берутся работающие вход и выход.
pub trait Studio: Send + 'static {
    type Sound: Sound;

    /// Готовит всё, что можно, пока человек ещё ничего не нажал.
    fn prepare(&mut self) {}

    /// `with_input`: нужен ли микрофон.
    fn open(&mut self, setup: &Setup, with_input: bool) -> Result<Self::Sound, SoundError>;
}

/// Настоящие устройства. Установка пересчитывается под частоту выхода один раз.
#[derive(Default)]
pub struct Windows {
    kits: Option<Kits>,
}

impl Windows {
    fn kits(&mut self, output: Option<&str>) -> Result<Kits, SoundError> {
        let rate = output_rate(output)?;
        if let Some(kits) = self.kits.as_ref().filter(|k| k.rate() == rate) {
            return Ok(kits.clone());
        }
        let kits = Kits::load(rate).map_err(|e| SoundError::Failed {
            doing: "loading the drums",
            reason: e.to_string(),
        })?;
        self.kits = Some(kits.clone());
        Ok(kits)
    }
}

impl Studio for Windows {
    type Sound = Live;

    fn prepare(&mut self) {
        // Не вышло: причину скажем, когда человек нажмёт на кнопку
        let _ = self.kits(None);
    }

    fn open(&mut self, setup: &Setup, with_input: bool) -> Result<Live, SoundError> {
        let kits = self.kits(setup.devices.output.as_deref())?;
        let rate = kits.rate();
        let seed = (crate::live::now().0 * 1000.0) as u32;
        let sampler = Sampler::new(kits, setup.kit, setup.volume, seed);
        if with_input {
            Live::open(&setup.devices, sampler, rate)
        } else {
            Live::open_output(&setup.devices, sampler, rate)
        }
    }
}

/// Конец окна. Когда значение уничтожается, игра останавливается и устройства закрываются.
pub struct Engine {
    requests: Option<Sender<Request>>,
    events: Receiver<Event>,
    shared: Arc<Mutex<Snapshot>>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// `wake` будит окно, когда меняется занятие движка или приходит событие.
    pub fn start(studio: impl Studio, wake: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let (requests, inbox) = channel();
        let (outbox, events) = channel();
        let shared = Arc::new(Mutex::new(Snapshot::default()));
        let worker = Worker {
            studio,
            inbox,
            waiting: VecDeque::new(),
            outbox,
            shared: Arc::clone(&shared),
            wake: Box::new(wake),
            tape: None,
            away: None,
            played: false,
            saving: Vec::new(),
            overloaded_until: Instant(f64::MIN),
            logged: Health::default(),
        };
        let thread = thread::Builder::new()
            .name("playing".into())
            .spawn(move || worker.run())?;
        Ok(Self {
            requests: Some(requests),
            events,
            shared,
            thread: Some(thread),
        })
    }

    pub fn send(&self, request: Request) {
        if let Some(requests) = &self.requests {
            // Поток умирает только от внутренней ошибки, её видно по `is_dead`
            let _ = requests.send(request);
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Занятие в [`Engine::snapshot`] меняется раньше, чем приходит событие о его конце.
    pub fn next_event(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    /// Поток упал: играть больше некому.
    pub fn is_dead(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.requests = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Занятие, которое длится, пока его не остановят.
enum Job {
    Listen(Setup),
    Demo(Setup),
    Measure(Setup),
}

struct Worker<S> {
    studio: S,
    inbox: Receiver<Request>,
    /// Просьбы, пришедшие во время замера.
    waiting: VecDeque<Request>,
    outbox: Sender<Event>,
    shared: Arc<Mutex<Snapshot>>,
    wake: Box<dyn Fn() + Send>,
    /// Последняя минута прошлой игры.
    tape: Option<LastMinute>,
    /// Чего ждём.
    away: Option<SoundError>,
    /// Занятие уже дошло до музыки, значит, устройства были исправны.
    played: bool,
    /// Записи, которые сейчас пишутся на диск.
    saving: Vec<JoinHandle<()>>,
    overloaded_until: Instant,
    logged: Health,
}

impl<S: Studio> Worker<S> {
    fn run(mut self) {
        self.work();
        // Окно закрыли сразу после песни: запись всё равно должна дописаться
        for saving in self.saving {
            let _ = saving.join();
        }
    }

    fn work(&mut self) {
        self.studio.prepare();
        let mut next = None;
        loop {
            let job = match next.take() {
                Some(job) => job,
                None => {
                    self.show(Stage::Idle);
                    let Ok(request) = self.inbox.recv() else {
                        return;
                    };
                    match request {
                        Request::Listen(setup) => Job::Listen(setup),
                        Request::Demo(setup) => Job::Demo(setup),
                        Request::Measure(setup) => Job::Measure(setup),
                        Request::SaveTape(path) => {
                            save(self.tape.clone(), path, self.outbox.clone());
                            continue;
                        }
                        // Остальное относится к игре, а она не идёт
                        Request::Stop
                        | Request::Order(_)
                        | Request::Bass(_)
                        | Request::Volume(_)
                        | Request::Kit(_)
                        | Request::Record(_) => continue,
                    }
                }
            };
            next = self.perform(job);
        }
    }

    /// Выполняет занятие до остановки. Отдаёт следующее, если человек его уже попросил.
    fn perform(&mut self, mut job: Job) -> Option<Job> {
        self.away = None;
        self.played = false;
        loop {
            let done = match &mut job {
                Job::Listen(setup) => self.listen(setup),
                Job::Demo(setup) => self.demo(setup),
                Job::Measure(setup) => self.measure(setup),
            };
            let error = match done {
                Ok(next) => return next,
                Err(error) => error,
            };
            warn!("{error}");
            let returns = matches!(error, SoundError::Lost { .. }) && self.played;
            if !returns && self.away.is_none() {
                self.show(Stage::Idle);
                self.tell(Event::Failed(error));
                return None;
            }
            let reason = self.away.get_or_insert(error).clone();
            self.show(Stage::Away(reason));
            match self.rest(RETRY) {
                Rested::Interrupted(next) => return next,
                Rested::Fully => {}
            }
        }
    }

    fn listen(&mut self, setup: &mut Setup) -> Result<Option<Job>, SoundError> {
        self.show_if_not_away(Stage::Preparing);
        let mut sound = self.studio.open(setup, true)?;
        self.away = None;
        let ears = Ears::new(&sound)?;
        let processing = sound.processing();
        info!("microphone processing: {processing:?}");
        self.publish(|s| {
            s.processed = processing.is_harmful();
            s.dropped = 0;
        });
        // Настоящую задержку скажут щелчки отсчёта, если их слышно в микрофоне
        let latency = setup.remembered.map_or_else(
            || Latency::Unknown {
                estimate: Seconds(sound.output_lead().0 + GUESS),
            },
            Latency::Remembered,
        );
        info!("before the count-in: {}", describe(&latency));
        let mut listening = Listening::new(
            &mut sound,
            ears,
            setup.choice.clone(),
            latency,
            Search::Background,
            setup.record.is_some(),
        );
        listening.set_bass(setup.bass.enabled, setup.bass.auto);
        sound.send(Command::BassVolume(setup.bass.gain()));
        self.logged = Health::default();
        let ended = loop {
            while let Some(request) = self.next_request() {
                match request {
                    Request::Order(order) => {
                        remember(&mut setup.choice, &order);
                        listening = listening.order(order);
                    }
                    Request::Bass(bass) => {
                        setup.bass = bass;
                        listening.set_bass(bass.enabled, bass.auto);
                        sound.send(Command::BassVolume(bass.gain()));
                    }
                    Request::Volume(volume) => {
                        setup.volume = volume;
                        sound.send(Command::Volume(volume));
                    }
                    Request::Kit(kit) => {
                        setup.kit = kit;
                        sound.send(Command::Kit(kit));
                    }
                    Request::SaveTape(path) => {
                        save(Some(listening.tape().clone()), path, self.outbox.clone());
                    }
                    Request::Record(folder) => {
                        if let Some(take) = listening.record(folder.is_some()) {
                            self.record(take, listening.latency(), setup);
                        }
                        setup.record = folder;
                    }
                    other => {
                        self.waiting.push_front(other);
                        self.finish(listening, setup);
                        return Ok(self.next_job());
                    }
                }
            }
            let step;
            (listening, step) = listening.step(&mut sound);
            let step = match step {
                Ok(step) => step,
                Err(error) => break error,
            };
            self.played |= step.heard;
            if let Some(take) = listening.take_full() {
                self.record(take, listening.latency(), setup);
            }
            let now = sound.now();
            let view = listening.view(now);
            // Если устройство пропадёт, продолжим отсюда
            setup.choice.start = view.cycle;
            if let Some(found) = step.found {
                info!("in the microphone: {}", describe(listening.latency()));
                setup.remembered = Some(found);
                self.tell(Event::Found(found));
            }
            if step.heard && step.peak >= OVERLOAD {
                self.overloaded_until = now + Seconds(OVERLOAD_HOLD);
            }
            let overloaded = now < self.overloaded_until;
            let health = listening.health();
            self.log_troubles(health, sound.dropped());
            self.publish(|s| {
                s.stage = Stage::Listening(view);
                s.detected = listening.detected();
                s.level = listening.level();
                s.overloaded = overloaded;
                s.delay = known(listening.latency());
                s.health = health;
                s.dropped = sound.dropped();
                s.tape = listening.tape().length();
                s.recorded = listening.recorded();
                s.at = Some(now);
                if step.heard {
                    s.report = listening.report().cloned().map(Arc::new);
                }
            });
            if !step.heard {
                sound.wait();
            }
        };
        self.finish(listening, setup);
        Err(ended)
    }

    fn finish(&mut self, listening: Listening, setup: &Setup) {
        let latency = listening.latency().clone();
        let (tape, take) = listening.into_tapes();
        self.tape = Some(tape);
        if let Some(take) = take {
            self.record(take, &latency, setup);
        }
    }

    /// Сводит и пишет игру в своём потоке. Если гитары не было, писать нечего.
    fn record(&mut self, take: Take, latency: &Latency, setup: &Setup) {
        let (Some(folder), Some(length)) = (setup.record.clone(), take.length()) else {
            return;
        };
        let measured = !matches!(latency, Latency::Unknown { .. });
        let delay = latency.seconds();
        let outbox = self.outbox.clone();
        self.saving.retain(|saving| !saving.is_finished());
        self.saving.push(thread::spawn(move || {
            let event = match write_take(&take, delay, &folder) {
                Ok(path) => {
                    info!("recorded {:.0} s to {}", length.0, path.display());
                    Event::Recorded {
                        path,
                        length,
                        measured,
                    }
                }
                Err(e) => {
                    warn!("recording to {}: {e}", folder.display());
                    Event::NotRecorded(format!("{}: {e}", folder.display()))
                }
            };
            let _ = outbox.send(event);
        }));
    }

    fn demo(&mut self, setup: &mut Setup) -> Result<Option<Job>, SoundError> {
        self.show_if_not_away(Stage::Preparing);
        let mut sound = self.studio.open(setup, false)?;
        self.away = None;
        let ears = Ears::new(&sound)?;
        let config = Config {
            score: setup.choice.score.clone(),
            start: setup.choice.start,
            bpm: setup.choice.bpm,
            delay: Seconds(0.0),
            bleed: false,
            repeat: setup.choice.repeat,
            metronome: setup.choice.metronome,
            silent: false,
        };
        let mut demo = Demo::new(&mut sound, ears, config);
        demo.set_bass(setup.bass.enabled.then_some(setup.choice.tuning));
        sound.send(Command::BassVolume(setup.bass.gain()));
        self.show(Stage::Demo(None));
        self.played = true;
        let mut over = None;
        loop {
            while let Some(request) = self.next_request() {
                match request {
                    Request::Order(order) => {
                        remember(&mut setup.choice, &order);
                        demo = match order {
                            Order::Queue(cycle) => demo.input(Input::Queue(cycle)),
                            Order::Score(score) => demo.input(Input::Score(score)),
                            Order::Repeat(repeat) => demo.input(Input::Repeat(repeat)),
                            Order::Metronome(bpm) => demo.input(Input::Metronome(bpm)),
                            // Без гитары нет ни первой доли, ни задержки
                            Order::Downbeat(_) | Order::Nudge(_) => demo,
                        };
                    }
                    Request::Bass(bass) => {
                        setup.bass = bass;
                        demo.set_bass(bass.enabled.then_some(setup.choice.tuning));
                        sound.send(Command::BassVolume(bass.gain()));
                    }
                    Request::Volume(volume) => {
                        setup.volume = volume;
                        sound.send(Command::Volume(volume));
                    }
                    Request::Kit(kit) => {
                        setup.kit = kit;
                        sound.send(Command::Kit(kit));
                    }
                    Request::SaveTape(path) => {
                        save(self.tape.clone(), path, self.outbox.clone());
                    }
                    // Партию без гитары не записываем
                    Request::Record(_) => {}
                    other => {
                        self.waiting.push_front(other);
                        return Ok(self.next_job());
                    }
                }
            }
            (demo, _) = demo.step(&mut sound)?;
            let now = sound.now();
            let view = demo.view(now);
            if let Some(view) = view {
                setup.choice.start = view.cycle;
            }
            self.publish(|s| {
                s.stage = Stage::Demo(view);
                s.level = 0.0;
                s.health = demo.health();
            });
            if demo.is_over(now) && (now - *over.get_or_insert(now)).0 > REST {
                self.show(Stage::Idle);
                self.tell(Event::DemoOver);
                return Ok(None);
            }
            sound.wait();
        }
    }

    fn measure(&mut self, setup: &Setup) -> Result<Option<Job>, SoundError> {
        self.show(Stage::Preparing);
        let mut sound = self.studio.open(setup, true)?;
        let mut ears = Ears::new(&sound)?;
        self.show(Stage::Measuring);
        let found = match self.check(&mut sound, &mut ears)? {
            Checked::Heard(path) => Some(path.delay),
            Checked::NotHeard => None,
            Checked::Interrupted => return Ok(self.next_job()),
        };
        if let Some(delay) = found {
            self.publish(|s| s.delay = Delay::Remembered(delay));
        }
        self.show(Stage::Idle);
        self.tell(Event::Measured(found));
        Ok(None)
    }

    fn check(&mut self, sound: &mut S::Sound, ears: &mut Ears) -> Result<Checked, SoundError> {
        soundcheck(sound, ears, |block| {
            self.show_level(block);
            !self.is_interrupted()
        })
    }

    fn show_level(&mut self, block: &Aligned) {
        let energy: f32 = block.mic.iter().map(|x| x * x).sum();
        let level = f64::from(energy / block.mic.len().max(1) as f32).sqrt();
        self.publish(|s| s.level = level);
    }

    /// Собирает просьбы, пока идёт замер. `true`, если среди них остановка или новый запуск.
    fn is_interrupted(&mut self) -> bool {
        loop {
            match self.inbox.try_recv() {
                Ok(Request::SaveTape(path)) => {
                    save(self.tape.clone(), path, self.outbox.clone());
                }
                Ok(request) => self.waiting.push_back(request),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return true,
            }
        }
        self.waiting.iter().any(ends_the_job)
    }

    fn next_request(&mut self) -> Option<Request> {
        if let Some(request) = self.waiting.pop_front() {
            return Some(request);
        }
        match self.inbox.try_recv() {
            Ok(request) => Some(request),
            Err(TryRecvError::Empty) => None,
            // Окна больше нет
            Err(TryRecvError::Disconnected) => Some(Request::Stop),
        }
    }

    /// Последняя просьба об остановке или запуске. Остальные вошли в неё или уже не важны.
    fn next_job(&mut self) -> Option<Job> {
        self.is_interrupted();
        let last = self.waiting.iter().rposition(ends_the_job)?;
        match self.waiting.drain(..=last).next_back()? {
            Request::Listen(setup) => Some(Job::Listen(setup)),
            Request::Demo(setup) => Some(Job::Demo(setup)),
            Request::Measure(setup) => Some(Job::Measure(setup)),
            _ => None,
        }
    }

    /// Ждёт, не попросят ли чего-нибудь другого.
    fn rest(&mut self, time: Duration) -> Rested {
        match self.inbox.recv_timeout(time) {
            Ok(request) => self.waiting.push_back(request),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Rested::Interrupted(None),
        }
        if self.is_interrupted() {
            Rested::Interrupted(self.next_job())
        } else {
            Rested::Fully
        }
    }

    fn show_if_not_away(&self, stage: Stage) {
        if self.away.is_none() {
            self.show(stage);
        }
    }

    fn show(&self, stage: Stage) {
        self.publish(|s| {
            s.stage = stage;
            s.level = 0.0;
            s.overloaded = false;
            s.report = None;
            s.recorded = None;
            s.at = None;
        });
        (self.wake)();
    }

    fn publish(&self, change: impl FnOnce(&mut Snapshot)) {
        change(&mut self.shared.lock().unwrap_or_else(PoisonError::into_inner));
    }

    fn tell(&self, event: Event) {
        // Окно закрылось: рассказывать некому
        let _ = self.outbox.send(event);
        (self.wake)();
    }

    /// Пишет в лог каждый новый сбой. Прятать их нельзя.
    fn log_troubles(&mut self, now: Health, dropped: u64) {
        let old = self.logged;
        if (now.input_gaps, now.output_gaps, now.restarts)
            != (old.input_gaps, old.output_gaps, old.restarts)
        {
            warn!(
                "sound trouble: input gaps {}, lost {:.0} ms, output gaps {}, \
                 clock restarts {}, {dropped} samples not picked up in time",
                now.input_gaps,
                now.lost.0 * 1000.0,
                now.output_gaps,
                now.restarts
            );
            self.logged = now;
        }
    }
}

enum Rested {
    Fully,
    Interrupted(Option<Job>),
}

fn ends_the_job(request: &Request) -> bool {
    match request {
        Request::Listen(_) | Request::Demo(_) | Request::Measure(_) | Request::Stop => true,
        Request::Order(_)
        | Request::Bass(_)
        | Request::Volume(_)
        | Request::Kit(_)
        | Request::SaveTape(_)
        | Request::Record(_) => false,
    }
}

/// Держит выбор свежим: после возвращения устройства игра начнётся с него.
fn remember(choice: &mut Choice, order: &Order) {
    match order {
        Order::Score(score) => choice.score = score.clone(),
        Order::Repeat(repeat) => choice.repeat = *repeat,
        Order::Nudge(nudge) => choice.nudge = *nudge,
        Order::Metronome(bpm) => choice.metronome = *bpm,
        Order::Queue(_) | Order::Downbeat(_) => {}
    }
}

fn known(latency: &Latency) -> Delay {
    match latency {
        Latency::Measured(path) => Delay::Measured(path.delay),
        Latency::Remembered(delay) => Delay::Remembered(*delay),
        Latency::Unknown { .. } => Delay::Unknown,
    }
}

fn describe(latency: &Latency) -> String {
    let ms = latency.seconds().0 * 1000.0;
    match latency {
        Latency::Measured(path) => {
            format!(
                "drums are heard, delay {ms:.0} ms, clarity {:.0}",
                path.clarity
            )
        }
        Latency::Remembered(_) => format!("headphones, delay {ms:.0} ms measured earlier"),
        Latency::Unknown { .. } => {
            format!("drums are not heard, delay is NOT measured, {ms:.0} ms for now")
        }
    }
}

/// Пишет файл в своём потоке: диск бывает медленным, а игра ждать не может.
fn save(tape: Option<LastMinute>, path: PathBuf, outbox: Sender<Event>) {
    thread::spawn(move || {
        let event = match tape.map(|tape| (write(&tape, &path), tape.length())) {
            Some((Ok(()), length)) => Event::Saved { path, length },
            Some((Err(e), _)) => Event::NotSaved(Some(format!("{}: {e}", path.display()))),
            None => Event::NotSaved(None),
        };
        let _ = outbox.send(event);
    });
}

fn write(tape: &LastMinute, path: &Path) -> io::Result<()> {
    tape.write_wav(&mut BufWriter::new(File::create(path)?))
}

/// Кладёт игру в первый свободный файл «Zombie 1.wav», «Zombie 2.wav»… Чужое не затирает.
fn write_take(take: &Take, delay: Seconds, folder: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let mut number = 1;
    let (path, file) = loop {
        let path = folder.join(format!("Zombie {number}.wav"));
        match File::create_new(&path) {
            Ok(file) => break (path, file),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => number += 1,
            Err(e) => return Err(e),
        }
    };
    let written = take.write_wav(&mut BufWriter::new(file), delay);
    if let Err(error) = written {
        // Половина файла никому не нужна, а создали его мы сами
        let _ = fs::remove_file(&path);
        return Err(error);
    }
    Ok(path)
}
