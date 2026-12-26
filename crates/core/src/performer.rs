//! Одно выступление под гитару: анализ, сессия и задержка звука вместе. Перенос `listen` из `app.js`.
//!
//! Потоков и часов здесь нет. Блоки приходят снаружи вместе со временем, тяжёлый поиск задержки
//! тоже выполняет вызывающий: [`Performer::leak_tape`] отдаёт запись, [`Performer::leak_measured`]
//! принимает ответ.

use crate::analyzer::{Analyzer, ONSET_LAG};
use crate::chords::Tuning;
use crate::echo::{EchoPath, SOUNDCHECK_CLARITY, Tape};
use crate::metronome::Click;
use crate::session::{Config, Hit, Input, Phase, Session, View};
use crate::song::Score;
use crate::time::{Bpm, Instant, SampleRate, Samples, Seconds};
use crate::trial::{Report, Trial};

/// На сколько вперёд удары отдаются звуковой карте.
pub const AHEAD: Seconds = Seconds(0.16);
/// Первая проверка, не слышны ли барабаны в микрофоне, и промежуток между следующими.
const FIRST_CHECK: Seconds = Seconds(6.0);
const NEXT_CHECK: Seconds = Seconds(4.0);
/// На этой доле отсчёта ищем в микрофоне его щелчки: последний уже отзвучал, гитара ещё нет.
const COUNT_HEARD: f64 = 3.6;
/// Сдвиг задержки, который ещё считается уточнением.
const SAME_PATH: f64 = 0.012;
/// Насколько должны совпасть два замера подряд, чтобы поверить новой задержке.
const SAME_GUESS: f64 = 0.008;
/// Через сколько после конца песни слушаем заново.
const REST: Seconds = Seconds(1.5);

/// Полная задержка звука и откуда мы её знаем.
#[derive(Clone, PartialEq, Debug)]
pub enum Latency {
    /// Барабаны слышны в микрофоне: задержка измерена, вычитание включено.
    Measured(EchoPath),
    /// Наушники: задержка измерена раньше для этой пары устройств.
    Remembered(Seconds),
    /// Не измерена. Оценка нужна, чтобы играть хоть как-то, за измерение её не выдаём.
    Unknown { estimate: Seconds },
}

impl Latency {
    pub fn seconds(&self) -> Seconds {
        match self {
            Self::Measured(path) => path.delay,
            Self::Remembered(delay) => *delay,
            Self::Unknown { estimate } => *estimate,
        }
    }

    pub fn path(&self) -> Option<&EchoPath> {
        match self {
            Self::Measured(path) => Some(path),
            Self::Remembered(_) | Self::Unknown { .. } => None,
        }
    }
}

/// Что выбрал человек.
#[derive(Clone, Debug)]
pub struct Choice {
    pub score: Score,
    pub tuning: Tuning,
    /// Круг формы, с которого начинаем.
    pub start: usize,
    pub bpm: Bpm,
    pub repeat: bool,
    /// Ручной сдвиг барабанов: больше нуля позже.
    pub nudge: Seconds,
    /// Темп метронома. `None`: выключен, но отсчёт перед игрой в темпе `bpm` звучит всё равно.
    pub metronome: Option<Bpm>,
    /// Барабаны молчат, программа показывает, что расслышала.
    pub trial: bool,
}

/// Блок микрофона и копия выхода, пересчитанная в те же часы.
#[derive(Clone, Copy, Debug)]
pub struct Block<'a> {
    pub mic: &'a [f32],
    pub reference: &'a [f32],
    /// Время сразу за последним отсчётом.
    pub end: Instant,
}

/// Просьба человека во время игры.
#[derive(Clone, Debug)]
pub enum Order {
    Queue(usize),
    Downbeat(Instant),
    Score(Score),
    Repeat(bool),
    Nudge(Seconds),
    Metronome(Option<Bpm>),
}

pub struct Performer {
    choice: Choice,
    rate: SampleRate,
    analyzer: Analyzer,
    bass_mode: Option<bool>,
    detected: Option<Tuning>,
    detector: Option<crate::bass::Detector>,
    session: Session,
    latency: Latency,
    heard: Samples,
    level: f64,
    next_check: Option<Instant>,
    /// Запись отсчёта уже отдана на поиск задержки.
    counted: bool,
    /// Ждём ответа именно про отсчёт.
    by_count: bool,
    /// Прошлый замер, который не совпал с текущей задержкой.
    guess: Option<Seconds>,
    finished: Option<Instant>,
    trial: Option<Trial>,
}

impl Performer {
    pub fn new(rate: SampleRate, choice: Choice, latency: Latency) -> Self {
        let mut analyzer = Analyzer::new(rate, choice.tuning);
        analyzer.set_path(latency.path());
        let session = Session::listening(config(&choice, &latency), analyzer.fps());
        let trial = choice.trial.then(Trial::default);
        Self {
            trial,
            choice,
            rate,
            analyzer,
            bass_mode: None,
            detected: None,
            detector: None,
            session,
            latency,
            heard: Samples(0),
            level: 0.0,
            next_check: None,
            counted: false,
            by_count: false,
            guess: None,
            finished: None,
        }
    }

    pub fn set_bass(&mut self, enabled: bool, auto: bool) {
        let mode = (enabled && self.trial.is_none()).then_some(auto);
        if self.bass_mode == mode {
            return;
        }
        self.bass_mode = mode;
        // Выключение баса не должно сбивать трекер гитары посреди игры.
        self.detector = None;
        if !auto {
            self.detected = None;
            self.analyzer.tune(self.choice.tuning);
        }
        let tuning = self.detected.unwrap_or(self.choice.tuning);
        self.session.set_bass(mode.map(|_| tuning));
    }

    pub fn detected(&self) -> Option<Tuning> {
        self.detected
    }

    pub fn bass_notes(&mut self) -> impl Iterator<Item = crate::bass::Note> + '_ {
        self.session.bass_notes()
    }

    fn detect(
        &mut self,
        view: &View,
        frame: &crate::analyzer::Frame,
        chroma: &crate::chords::Chroma,
    ) {
        if self.bass_mode != Some(true) || self.detected.is_some() {
            return;
        }
        let Some((beat, _)) = view.position else {
            self.detector = None;
            return;
        };
        if view.counting || view.deaf || frame.steady < 0.42 || frame.rms < 0.003 {
            return;
        }
        let Some(part) = self.choice.score.get(view.cycle) else {
            return;
        };
        let chord = if view.phase == Phase::Locking {
            part.chords[0]
        } else {
            part.chords[(beat.0 as usize / 4) % 4]
        };

        let detector = self.detector.get_or_insert_with(crate::bass::Detector::new);
        if let Some(tuning) = detector.hear(chroma, chord) {
            self.detected = Some(tuning);
            self.analyzer.tune(tuning);
            self.session.set_bass(Some(tuning));
            self.detector = None;
        }
    }

    /// Слышит очередной блок и отдаёт удары, которые пора назначить. `now`: текущее время.
    #[must_use]
    pub fn hear(mut self, block: Block<'_>, now: Instant) -> (Self, Vec<Hit>) {
        self.heard.0 += block.mic.len() as u64;
        let mut frames = Vec::with_capacity(4);
        self.analyzer
            .push_with_chroma(block.mic, block.reference, |f, c| frames.push((f, c)));
        for (frame, chroma) in &frames {
            self.level = frame.rms;
            let since = self.rate.duration(Samples(self.heard.0 - frame.end.0));
            let at = block.end - since - ONSET_LAG;
            (self.session, _) = self.session.update(Input::Frame { frame, at });
            let view = self.session.view(at);
            self.detect(&view, frame, chroma);
            let score = &self.choice.score;
            self.trial = self.trial.map(|trial| trial.hear(frame, at, &view, score));
        }
        let ahead = AHEAD;
        let hits;
        (self.session, hits) = self.session.update(Input::Due { now, ahead });
        if self.session.view(now).phase == Phase::Finished {
            let finished = *self.finished.get_or_insert(now);
            if (now - finished).0 > REST.0 {
                self.choice.start = 0;
                self.finished = None;
                self.session = self.session.again(0);
            }
        } else {
            self.finished = None;
        }
        (self, hits)
    }

    /// Щелчки отсчёта, которые пора назначить. Первый вызов его и начинает.
    #[must_use]
    pub fn clicks(mut self, now: Instant) -> (Self, Vec<Click>) {
        let clicks;
        (self.session, clicks) = self.session.clicks(now, AHEAD);
        // Отсчёт нужен и без метронома: по нему вступает гитара и измеряется задержка
        let pulse = self.session.view(now).metronome;
        if self.choice.metronome.is_none() && pulse.is_some_and(|p| !p.is_counting()) {
            (self.session, _) = self.session.update(Input::Metronome(None));
        }
        (self, clicks)
    }

    #[must_use]
    pub fn order(mut self, order: Order) -> Self {
        let input = match order {
            Order::Queue(cycle) => Input::Queue(cycle),
            Order::Downbeat(at) => Input::Downbeat(at),
            Order::Score(score) => {
                self.choice.score = score.clone();
                Input::Score(score)
            }
            Order::Repeat(repeat) => {
                self.choice.repeat = repeat;
                Input::Repeat(repeat)
            }
            Order::Nudge(nudge) => {
                self.choice.nudge = nudge;
                Input::Delay(delay(&self.latency, nudge))
            }
            Order::Metronome(bpm) => {
                self.choice.metronome = bpm;
                if bpm.is_none() {
                    // Начатый отсчёт дозвучит, потом метронома не станет
                    return self;
                }
                Input::Metronome(bpm)
            }
        };
        (self.session, _) = self.session.update(input);
        self
    }

    /// Пора ли искать себя в микрофоне. Сначала по щелчкам отсчёта. Bluetooth часто глотает первый
    /// звук, поэтому ищем и во время игры, уже по барабанам.
    pub fn leak_tape(&mut self, now: Instant) -> Option<Tape> {
        let pulse = self.session.view(now).metronome;
        if !self.counted && pulse.is_some_and(|p| p.beat.0 >= COUNT_HEARD) {
            self.counted = true;
            self.by_count = true;
            return Some(self.analyzer.so_far());
        }
        let check = *self.next_check.get_or_insert(now + FIRST_CHECK);
        if now <= check {
            return None;
        }
        self.next_check = Some(now + NEXT_CHECK);
        let playing = self.session.view(now).phase == Phase::Playing;
        playing.then(|| self.analyzer.recent()).flatten()
    }

    /// Ответ на [`Performer::leak_tape`]. `true`, если барабаны впервые нашлись в микрофоне или
    /// их задержка стала другой: выход пора перевести в моно.
    #[must_use]
    pub fn leak_measured(mut self, found: Option<EchoPath>) -> (Self, bool) {
        let by_count = std::mem::take(&mut self.by_count);
        let Some(found) = found else {
            return (self, false);
        };
        if let Latency::Measured(path) = &mut self.latency {
            let off = found.delay.0 - path.delay.0;
            if off.abs() < SAME_PATH {
                path.delay.0 += off * 0.5;
                let delay = delay(&self.latency, self.choice.nudge);
                (self.session, _) = self.session.update(Input::Delay(delay));
                return (self, false);
            }
        }
        // Четырём щелчкам в тишине верим сразу, замеру под гитару только со второго раза
        let confirmed = by_count && found.clarity >= SOUNDCHECK_CLARITY
            || self
                .guess
                .is_some_and(|guess| (guess.0 - found.delay.0).abs() <= SAME_GUESS);
        if !confirmed {
            self.guess = Some(found.delay);
            return (self, false);
        }
        self.guess = None;
        self.analyzer.set_path(Some(&found));
        self.latency = Latency::Measured(found);
        let delay = delay(&self.latency, self.choice.nudge);
        (self.session, _) = self.session.update(Input::Bleed(true));
        (self.session, _) = self.session.update(Input::Delay(delay));
        (self, true)
    }

    pub fn view(&self, now: Instant) -> View {
        self.session.view(now)
    }

    /// Что программа расслышала. `None`, если идёт обычная игра.
    pub fn report(&self) -> Option<&Report> {
        self.trial.as_ref().map(Trial::report)
    }

    pub fn latency(&self) -> &Latency {
        &self.latency
    }

    /// Громкость гитары без барабанов.
    pub fn level(&self) -> f64 {
        self.level
    }
}

fn delay(latency: &Latency, nudge: Seconds) -> Seconds {
    Seconds((latency.seconds().0 - nudge.0).max(0.0))
}

fn config(choice: &Choice, latency: &Latency) -> Config {
    Config {
        score: choice.score.clone(),
        start: choice.start,
        bpm: choice.bpm,
        delay: delay(latency, choice.nudge),
        bleed: latency.path().is_some(),
        repeat: choice.repeat,
        metronome: Some(choice.metronome.unwrap_or(choice.bpm)),
        silent: choice.trial,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::Song;

    /// Метроном выключен, а четыре щелчка всё равно звучат: по ним вступает гитара.
    #[test]
    fn the_count_in_sounds_without_a_metronome_too() {
        let rate = SampleRate::new(48_000).unwrap();
        let choice = Choice {
            score: Song::built_in().unwrap().score(),
            tuning: Tuning::default(),
            start: 0,
            bpm: Bpm(120.0),
            repeat: false,
            nudge: Seconds(0.0),
            metronome: None,
            trial: false,
        };
        let latency = Latency::Remembered(Seconds(0.1));
        let mut performer = Performer::new(rate, choice, latency).order(Order::Metronome(None));
        assert!(performer.view(Instant(0.0)).counting);
        let mut clicks = Vec::new();
        for i in 0..500 {
            let clicked;
            (performer, clicked) = performer.clicks(Instant(f64::from(i) / 100.0));
            clicks.extend(clicked);
        }
        assert_eq!(clicks.len(), 4);
        let view = performer.view(Instant(5.0));
        assert_eq!((view.counting, view.metronome), (false, None));
    }
}
