//! Одно исполнение: слышит кадры анализа, ведёт часы и форму песни, выдаёт удары заранее.
//!
//! Снаружи чистая функция: [`Session::update`] берёт состояние и вход, возвращает новое состояние
//! и удары. Время везде то, на котором пишет микрофон. Гитара приходит с задержкой записи,
//! барабан звучит с задержкой вывода, поэтому удар назначается раньше на полную задержку.

use std::mem;

use crate::analyzer::Frame;
use crate::chords::Chord;
use crate::clock::{Clock, Followed, Source};
use crate::gate::{Gate, Heard, MAX_FLOOR};
use crate::metronome::{COUNT_IN, Click, Metronome, Pulse};
use crate::song::{Instrument, Score};
use crate::time::{BEATS, Beat, Bpm, CyclePos, Instant, Seconds, wrap_beats};
use crate::tracker::{NARROW, Tracker, WIDE};

/// Столько долей тишины заканчивают игру.
const SILENCE_BEATS: f64 = 5.0;
/// Сколько после заглушённого кадра не верить микрофону.
const DEAF: Seconds = Seconds(1.0);
/// Столько долей тишины отменяют захват: это был случайный звук.
const FALSE_START_BEATS: f64 = 1.0;
/// Насколько верить атаке, совпавшей с нашим же ударом из колонок.
const OWN_HIT_TRUST: f64 = 0.6;
/// Скачок задержки, после которого опоздавшие удары пропускаются.
const DELAY_JUMP: f64 = 0.015;
/// Трекер оценивается раз в столько кадров.
const ESTIMATE_EVERY: u32 = 4;
/// Сколько после щелчка своего метронома не верить началу игры на слово.
const CLICK_TAIL: f64 = 0.08;
/// То же, пока не знаем, слышит ли щелчки микрофон и с какой задержкой.
const LATE_CLICK: f64 = 0.7;
/// Через сколько после сомнительного удара видно, гитара это или щелчок.
const PROOF: Seconds = Seconds(0.15);
/// Насколько темп гитары может отличаться от метронома, чтобы его слушать.
const SAME_TEMPO: f64 = 0.08;
/// Насколько сетка метронома может не совпадать с гитарой, когда вступают барабаны, доли.
const OUT_OF_STEP: f64 = 0.2;
/// Через сколько после включения звучит первый щелчок.
const FIRST_CLICK: Seconds = Seconds(0.3);
/// Столько после громкого ясного аккорда гитара ещё звучит: хватает от удара до удара.
const RINGING: Seconds = Seconds(0.5);
/// Сходство с аккордами, которым считается игра, когда мешают свои барабаны.
const CLEAR_CHORDS: f64 = 0.38;
const FIRST_CLARITY: f64 = 0.7;
/// За сколько кадров сглаживается, стоят ли тоны на месте: около 0,4 с.
const STEADY_SPAN: f64 = 40.0;
/// Если тоны скользят сильнее, голос громче гитары. Одна гитара на записях так низко не опускается,
/// а у пения поверх гитары сглаженное значение половину времени ниже 0,4.
const VOICE: f64 = 0.45;
/// Столько после голоса часы ещё идут осторожно: трекер помнит слоги.
const SINGING: Seconds = Seconds(2.0);
/// Под голосом гитару может быть не слышно, поэтому тишина копится во столько раз медленнее.
const SUNG_SILENCE: f64 = 4.0;

#[derive(Clone, Debug)]
pub struct Config {
    pub score: Score,
    /// Круг формы, с которого начинаем.
    pub start: usize,
    /// Темп, пока он не пойман.
    pub bpm: Bpm,
    /// Полная задержка: вывод вместе с записью.
    pub delay: Seconds,
    /// Барабаны слышны в микрофоне.
    pub bleed: bool,
    /// Повторять текущую часть.
    pub repeat: bool,
    /// Темп метронома. `None`: выключен.
    pub metronome: Option<Bpm>,
    /// Барабаны молчат: проверяем, что слышит программа.
    pub silent: bool,
}

/// Удар для звуковой карты.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Hit {
    pub instrument: Instrument,
    pub velocity: f32,
    /// Когда отдать его на выход, чтобы он прозвучал вовремя.
    pub at: Instant,
    pub beat: Beat,
}

#[derive(Clone, Debug)]
pub enum Input<'a> {
    /// Кадр анализа и время, к которому он относится.
    Frame {
        frame: &'a Frame,
        at: Instant,
    },
    /// Запрос ударов от прошлого запроса до `now + ahead`.
    Due {
        now: Instant,
        ahead: Seconds,
    },
    /// Задержка уточнилась.
    Delay(Seconds),
    /// Барабаны стали слышны в микрофоне или пропали из него.
    Bleed(bool),
    /// Следующим сыграть этот круг.
    Queue(usize),
    /// «Сейчас раз»: идёт первая доля Em.
    Downbeat(Instant),
    /// Партию поправили на ходу.
    Score(Score),
    Repeat(bool),
    Metronome(Option<Bpm>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    /// Ждём первый удар по струнам.
    Waiting,
    /// Ловим темп, барабаны молчат.
    Locking,
    Playing,
    Finished,
}

/// Снимок для экрана.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct View {
    pub phase: Phase,
    /// Круг формы, который звучит или с которого начнём.
    pub cycle: usize,
    pub queued: Option<usize>,
    /// Место и темп; `None`, пока игра не началась.
    pub position: Option<(CyclePos, Bpm)>,
    pub confidence: f64,
    /// Аккорд, который слышим; `None` в тишине.
    pub heard: Option<Chord>,
    /// Обработка звука глушит микрофон, пока играют барабаны: идём прежним темпом.
    pub deaf: bool,
    /// Голос громче гитары: темп меняем неохотно.
    pub voice: bool,
    /// Отсчёт ещё не кончился: гитаре вступать рано.
    pub counting: bool,
    /// `None`, если метроном выключен.
    pub metronome: Option<Pulse>,
}

/// Удар, который мог оказаться щелчком метронома в колонках.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Doubt {
    at: Instant,
    fresh: bool,
}

/// Одна игра от первого удара до тишины или конца формы.
#[derive(Clone, Debug)]
struct Run {
    clock: Clock,
    /// Какой круг формы звучит в каждом круге часов. `None` закрывает список: форма кончилась.
    plan: Vec<Option<usize>>,
    /// До этой доли удары уже выданы.
    cursor: Option<Beat>,
    quiet: Seconds,
}

#[derive(Clone, Debug)]
enum State {
    Waiting,
    Locking {
        run: Run,
        /// Сколько оценок подряд темп стоит на месте.
        settled: u32,
    },
    Playing {
        run: Run,
        enters_at: Beat,
    },
    Finished {
        cycle: usize,
    },
}

impl State {
    fn run_mut(&mut self) -> Option<&mut Run> {
        match self {
            Self::Locking { run, .. } | Self::Playing { run, .. } => Some(run),
            Self::Waiting | Self::Finished { .. } => None,
        }
    }
}

impl Run {
    fn new(start: usize, at: Instant, bpm: Bpm) -> Self {
        Self {
            clock: Clock::new(Beat(0.0), at, bpm),
            plan: vec![Some(start)],
            cursor: None,
            quiet: Seconds(0.0),
        }
    }

    /// Круг формы для `n`-го круга часов. Решение принимается в момент входа в него:
    /// заказанный круг, повтор части или следующий по порядку.
    fn cycle(&mut self, n: usize, queued: &mut Option<usize>, config: &Config) -> Option<usize> {
        while self.plan.len() <= n {
            let Some(Some(current)) = self.plan.last().copied() else {
                return None;
            };
            let exists = |&c: &usize| config.score.get(c).is_some();
            let ordered = queued.take().filter(exists);
            let next = ordered.or_else(|| next_cycle(current, config).filter(exists));
            self.plan.push(next);
        }
        self.plan[n]
    }

    fn last_cycle(&self) -> Option<usize> {
        self.plan.iter().rev().copied().flatten().next()
    }
}

fn next_cycle(current: usize, config: &Config) -> Option<usize> {
    let cycle = config.score.get(current)?;
    Some(if config.repeat && cycle.last {
        current - cycle.index.min(current)
    } else {
        current + 1
    })
}

/// Звучит ли в момент `at` один из своих звуков или его хвост длиной `tail`.
fn is_near(sounds: &[Instant], at: Instant, tail: f64) -> bool {
    sounds
        .iter()
        .any(|sound| at.0 > sound.0 - 0.03 && at.0 < sound.0 + tail)
}

pub struct Session {
    bass: Option<crate::bass::Bass>,
    config: Config,
    fps: f64,
    /// `None`: показ партии без гитары.
    tracker: Option<Tracker>,
    gate: Gate,
    state: State,
    queued: Option<usize>,
    frames: u32,
    confidence: f64,
    heard: Option<Chord>,
    /// Насколько чисто слышны аккорды, сглажено примерно за секунду.
    clarity: f64,
    /// Стоят ли тоны на месте, сглажено: у гитары стоят, у голоса скользят.
    steady: f64,
    /// До этого времени считаем, что человек поёт.
    sung_until: Instant,
    /// Обработка звука глушила микрофон, и до этого времени ему верить нельзя.
    deaf_until: Instant,
    /// До этого времени последний ясный аккорд ещё звучит.
    ringing_until: Instant,
    /// Когда звучат наши удары. Нужно, только если их слышит микрофон.
    own_hits: Vec<Instant>,
    own_clicks: Vec<Instant>,
    metronome: Option<Metronome>,
    doubt: Option<Doubt>,
}

impl Session {
    pub fn set_bass(&mut self, tuning: Option<crate::chords::Tuning>) {
        if self.bass.as_ref().map(|b| b.tuning) != tuning {
            self.bass = tuning.map(crate::bass::Bass::new);
        }
    }

    pub fn bass_notes(&mut self) -> impl Iterator<Item = crate::bass::Note> + '_ {
        self.bass.iter_mut().flat_map(|b| b.notes.drain(..))
    }

    /// Слушает гитару. `fps`: частота кадров анализа.
    pub fn listening(config: Config, fps: f64) -> Self {
        Self::new(config, fps, Some(Tracker::new(fps)), State::Waiting)
    }

    /// Играет партию без гитары с момента `at`. С метрономом сначала отсчёт.
    pub fn demo(config: Config, at: Instant) -> Self {
        let metronome = config.metronome.map(|bpm| Metronome::new(at, bpm));
        let start = metronome.map_or(at, |m| m.count_ends());
        let mut run = Run::new(config.start, start, config.bpm);
        // Во время отсчёта барабаны молчат
        run.cursor = metronome.map(|_| Beat(0.0));
        let state = State::Playing {
            run,
            enters_at: Beat(0.0),
        };
        Self {
            metronome,
            ..Self::new(config, 100.0, None, state)
        }
    }

    /// Слушает заново с круга `start`. Метроном при этом не сбивается.
    #[must_use]
    pub fn again(self, start: usize) -> Self {
        let config = Config {
            start,
            ..self.config
        };
        Self {
            bass: self.bass,
            metronome: self.metronome,
            ..Self::listening(config, self.fps)
        }
    }

    fn new(config: Config, fps: f64, tracker: Option<Tracker>, state: State) -> Self {
        Self {
            bass: None,
            config,
            fps,
            tracker,
            gate: Gate::default(),
            state,
            queued: None,
            frames: 0,
            confidence: 0.0,
            heard: None,
            clarity: FIRST_CLARITY,
            steady: 1.0,
            sung_until: Instant(f64::MIN),
            deaf_until: Instant(f64::MIN),
            ringing_until: Instant(f64::MIN),
            own_hits: Vec::new(),
            own_clicks: Vec::new(),
            metronome: None,
            doubt: None,
        }
    }

    /// Новое состояние и удары, которые пора отдать звуковой карте.
    #[must_use]
    pub fn update(mut self, input: Input<'_>) -> (Self, Vec<Hit>) {
        let mut hits = Vec::new();
        match input {
            Input::Frame { frame, at } => self.hear(frame, at),
            Input::Due { now, ahead } => hits = self.due(now, ahead),
            Input::Delay(delay) => self.set_delay(delay),
            Input::Bleed(bleed) => self.config.bleed = bleed,
            Input::Queue(cycle) => self.queued = Some(cycle),
            Input::Downbeat(at) => self.downbeat(at),
            Input::Score(score) => self.config.score = score,
            Input::Repeat(repeat) => self.config.repeat = repeat,
            Input::Metronome(bpm) => {
                self.config.metronome = bpm;
                self.config.bpm = bpm.unwrap_or(self.config.bpm);
                self.metronome = self.metronome.zip(bpm).map(|(m, bpm)| m.retimed(bpm));
                // Гитары в показе нет, темп задаёт метроном. Меняем его с последнего отданного удара
                if self.tracker.is_none()
                    && let (Some(bpm), State::Playing { run, .. }) = (bpm, &mut self.state)
                    && let Some(cursor) = run.cursor
                {
                    let at = match &self.metronome {
                        Some(metronome) if cursor.0 <= 0.0 => metronome.count_ends(),
                        _ => run.clock.time_of(cursor),
                    };
                    run.clock = Clock::new(cursor, at, bpm);
                    self.metronome = self.metronome.map(|m| m.aligned(&run.clock, at));
                }
            }
        }
        (self, hits)
    }

    /// Часы песни, когда они уже пойманы.
    fn song(&self) -> Option<&Clock> {
        match &self.state {
            State::Playing { run, .. } => Some(&run.clock),
            State::Waiting | State::Locking { .. } | State::Finished { .. } => None,
        }
    }

    /// Щелчки отсчёта, которые прозвучат до `now + ahead`. После него метроном только виден.
    #[must_use]
    pub fn clicks(mut self, now: Instant, ahead: Seconds) -> (Self, Vec<Click>) {
        let Some(bpm) = self.config.metronome else {
            return (self, Vec::new());
        };
        let delay = self.config.delay;
        let heard_at = now + delay;
        let first = heard_at + FIRST_CLICK;
        let metronome = self.metronome.unwrap_or_else(|| match &self.state {
            // Включили посреди игры: считать поздно
            State::Locking { run, .. } | State::Playing { run, .. } => {
                Metronome::joining(&run.clock, first, bpm)
            }
            State::Waiting | State::Finished { .. } => Metronome::new(first, bpm),
        });
        let (metronome, due) = metronome.due(heard_at, heard_at + ahead);
        let song = self.song();
        let clicks: Vec<Click> = due
            .into_iter()
            .filter(|(number, _)| number.0 < COUNT_IN)
            .map(|(number, at)| {
                // Пока гитара не играет, такт считаем от первого щелчка
                let beat = song.map_or(number, |song| song.beat_at(at));
                Click {
                    at: at - delay,
                    accent: (beat.0.round() as i64).rem_euclid(4) == 0,
                }
            })
            .collect();
        self.metronome = Some(metronome);
        self.own_clicks.retain(|click| click.0 > now.0 - 1.0);
        self.own_clicks.extend(clicks.iter().map(|c| c.at + delay));
        (self, clicks)
    }

    pub fn view(&self, now: Instant) -> View {
        let phase = match self.state {
            State::Waiting => Phase::Waiting,
            State::Locking { .. } => Phase::Locking,
            State::Playing { .. } => Phase::Playing,
            State::Finished { .. } => Phase::Finished,
        };
        let start = self.config.start;
        let (cycle, position) = match &self.state {
            State::Waiting => (start, None),
            State::Finished { cycle } => (*cycle, None),
            // Показ ещё не начался: идёт отсчёт
            State::Playing { run, .. }
                if self.tracker.is_none() && run.clock.beat_at(now).0 < 0.0 =>
            {
                (start, None)
            }
            State::Locking { run, .. } | State::Playing { run, .. } => {
                let beat = Beat(run.clock.beat_at(now).0.max(0.0));
                let planned = run.plan.get(beat.cycle()).copied().flatten();
                let cycle = planned.or_else(|| run.last_cycle()).unwrap_or(start);
                (cycle, Some((beat.position(), run.clock.bpm())))
            }
        };
        View {
            phase,
            cycle,
            queued: self.queued,
            position,
            confidence: position.map_or(0.0, |_| self.confidence),
            heard: position.and(self.heard),
            deaf: position.is_some() && now < self.deaf_until,
            voice: position.is_some() && now < self.sung_until,
            counting: self.config.metronome.is_some()
                && self
                    .metronome
                    .is_none_or(|m| m.pulse(None, now).is_counting()),
            metronome: self.metronome.map(|m| m.pulse(self.song(), now)),
        }
    }

    /// Первый удар: щелчок метронома в колонках за него не принимаем, пока не услышим аккорд.
    /// `None`: начинать рано.
    fn first_strum(&mut self, heard: Heard, similarity: f64, at: Instant) -> Option<Doubt> {
        if let Some(doubt) = self.doubt {
            if (at - doubt.at).0 < PROOF.0 {
                return None;
            }
            self.doubt = None;
            if heard.loud && similarity > CLEAR_CHORDS {
                return Some(doubt);
            }
        }
        // Хвост своей тарелки за гитару не принимаем
        if !heard.start || is_near(&self.own_hits, at, 1.4) {
            return None;
        }
        let strum = Doubt {
            at,
            fresh: heard.fresh,
        };
        let tail = if self.config.bleed {
            CLICK_TAIL
        } else {
            LATE_CLICK
        };
        if is_near(&self.own_clicks, at, tail) {
            self.doubt = Some(strum);
            return None;
        }
        Some(strum)
    }

    fn hear(&mut self, frame: &Frame, at: Instant) {
        let own = self.config.bleed
            && (is_near(&self.own_hits, at, 0.05) || is_near(&self.own_clicks, at, 0.05));
        let gate = self.gate.update(frame);
        let (_, best) = frame.best();
        self.clarity += (best - self.clarity) * 0.012;
        self.steady += (frame.steady - self.steady) / STEADY_SPAN;
        if gate.loud && self.steady < VOICE {
            self.sung_until = at + SINGING;
        }
        if frame.muted {
            self.deaf_until = at + DEAF;
        }
        let deaf = at < self.deaf_until;

        if matches!(self.state, State::Waiting) {
            if let Some(strum) = self.first_strum(gate, best, at) {
                self.begin(strum, at);
            }
            return;
        }
        let Some(tracker) = self.tracker.as_mut() else {
            return;
        };
        let playing = matches!(self.state, State::Playing { .. });
        let run = match &mut self.state {
            State::Finished { .. } | State::Waiting => return,
            State::Locking { run, .. } | State::Playing { run, .. } => run,
        };

        let cycle = run
            .cycle(
                run.clock.beat_at(at).cycle(),
                &mut self.queued,
                &self.config,
            )
            .unwrap_or(self.config.score.last_index());
        let chords = self
            .config
            .score
            .get(cycle)
            .map_or(Chord::MAIN, |c| c.chords);
        // Порог тишины растёт, пока гитара не смолкает, и за минуту догоняет негромкую игру. Но
        // громкие ясные аккорды фоном не бывают
        if frame.rms > MAX_FLOOR && best > CLEAR_CHORDS {
            self.ringing_until = at + RINGING;
        }
        // Из колонок барабаны слышны всегда, поэтому там тишина это отсутствие аккордов
        let sounding = if self.config.bleed {
            self.clarity > CLEAR_CHORDS
        } else {
            gate.sounding || at < self.ringing_until
        };
        // Заглушённый микрофон о гитаре не говорит ничего: идём прежним темпом
        run.quiet = if deaf {
            run.quiet
        } else if sounding {
            Seconds(0.0)
        } else {
            let sung = if at < self.sung_until {
                SUNG_SILENCE
            } else {
                1.0
            };
            Seconds(run.quiet.0 + 1.0 / self.fps / sung)
        };
        let onset = if own {
            frame.onset * OWN_HIT_TRUST
        } else {
            frame.onset
        };
        let hearing = sounding && !deaf;
        tracker.advance(
            onset,
            &frame.scores,
            &chords,
            hearing,
            playing && hearing && at >= self.sung_until,
        );
        let bpm = run.clock.bpm();
        let step = Seconds(1.0 / self.fps);
        if let Some(metronome) = &self.metronome
            && metronome.clicks_in(at, step)
            && (bpm.0 / metronome.bpm().0 - 1.0).abs() < SAME_TEMPO
        {
            tracker.click();
        }
        if let Some(bass) = &mut self.bass {
            let clear = hearing && !own && at >= self.sung_until && gate.loud;
            bass.listen(frame.scores, clear, run.clock.beat_at(at));
        }
        self.heard = Chord::likely(frame.scores.map(f64::from)).filter(|_| hearing);
        self.frames = self.frames.wrapping_add(1);
        if self.frames.is_multiple_of(ESTIMATE_EVERY) {
            self.follow(at);
        }
    }

    /// Гитара заиграла: `strum` это её первый услышанный удар, сейчас `at`.
    fn begin(&mut self, strum: Doubt, at: Instant) {
        let bpm = self.config.bpm;
        let run = Run::new(self.config.start, strum.at, bpm);
        if let Some(tracker) = &mut self.tracker {
            let passed = CyclePos(bpm.beats_in(at - strum.at));
            if strum.fresh {
                tracker.reset(passed, bpm, WIDE);
            } else {
                tracker.reset_midway(passed, bpm, WIDE);
            }
        }
        self.clarity = FIRST_CLARITY;
        self.state = State::Locking { run, settled: 0 };
    }

    /// Подводит часы к трекеру и решает, пора ли вступать или замолчать.
    fn follow(&mut self, at: Instant) {
        let locking = matches!(self.state, State::Locking { .. });
        let (Some(tracker), Some(run)) = (&self.tracker, self.state.run_mut()) else {
            return;
        };
        let estimate = tracker.estimate();
        self.confidence = estimate.confidence;
        if locking && let Some(clock) = run.clock.settle(&estimate, at) {
            run.clock = clock;
            run.cursor = None;
        }
        // Пока барабаны молчат, темп ещё только ловится: осторожничать рано
        let source = if at < self.sung_until && !locking {
            Source::Voice
        } else if !locking && at >= self.deaf_until && run.quiet.0 == 0.0 {
            Source::PlayingGuitar
        } else {
            Source::Guitar
        };
        run.clock = match run.clock.follow(&estimate, at, source) {
            // В паузе трекер только прогнозирует. Переносить такт по такому прогнозу нельзя.
            Followed::Jumped(_) if run.quiet.0 > 0.0 || at < self.deaf_until => {
                Clock::new(run.clock.beat_at(at), at, run.clock.bpm())
            }
            Followed::Smoothly(clock) => clock,
            Followed::Jumped(clock) => {
                run.cursor = None;
                clock
            }
        };
        let beat = run.clock.beat_at(at);
        let bpm = run.clock.bpm();
        let quiet_beats = bpm.beats_in(run.quiet);
        // Темп устоялся, а не просто угадан
        let steady = estimate.confidence > 0.6
            && (estimate.bpm.0 / bpm.0 - 1.0).abs() < 0.02
            && wrap_beats(estimate.at.0 - beat.0).abs() < 0.07;

        self.state = match mem::replace(&mut self.state, State::Waiting) {
            State::Locking { run, settled } => {
                let settled = if steady { settled + 1 } else { 0 };
                if beat.0 > 3.0 && settled > 12 {
                    // Начал не под щелчок: дальше метроном щёлкает по его долям
                    self.metronome = self.metronome.map(|m| {
                        if m.ahead(&run.clock, at).abs() > OUT_OF_STEP {
                            m.aligned(&run.clock, at)
                        } else {
                            m
                        }
                    });
                    let soon = beat.0 + bpm.beats_in(self.config.delay);
                    State::Playing {
                        run,
                        enters_at: Beat((soon / 4.0 - 0.05).ceil() * 4.0),
                    }
                } else {
                    State::Locking { run, settled }
                }
            }
            other => other,
        };
        let patience = match self.state {
            State::Locking { .. } => FALSE_START_BEATS,
            _ => SILENCE_BEATS,
        };
        if quiet_beats > patience {
            self.state = State::Waiting;
            self.queued = None;
        }
    }

    fn due(&mut self, now: Instant, ahead: Seconds) -> Vec<Hit> {
        let delay = self.config.delay;
        // Пока темп ловится, форма уже идёт, но удары не выдаются
        let (run, enters_at) = match &mut self.state {
            State::Waiting | State::Finished { .. } => return Vec::new(),
            State::Locking { run, .. } => (run, None),
            State::Playing { run, enters_at } => (run, Some(*enters_at)),
        };
        let heard_at = now + delay;
        let from = run.cursor.unwrap_or_else(|| run.clock.beat_at(heard_at));
        let to = run.clock.beat_at(heard_at + ahead);
        if to <= from {
            return Vec::new();
        }
        let mut hits = Vec::new();
        let mut finished = None;
        for n in from.cycle()..=to.cycle() {
            let Some(cycle) = run.cycle(n, &mut self.queued, &self.config) else {
                if run.clock.beat_at(now).0 > (n * BEATS) as f64 {
                    finished = run.last_cycle();
                }
                break;
            };
            if let (Some(bass), Some(entry), Some(part)) =
                (&mut self.bass, enters_at, self.config.score.get(cycle))
                && !self.config.silent
            {
                let first = from.0.max(entry.0).max((n * BEATS) as f64).ceil() as usize;
                let end = (to.0.ceil() as usize).min((n + 1) * BEATS);
                for i in first..end {
                    let beat = Beat(i as f64);
                    let chord = part.chords[(i % BEATS) / 4];
                    bass.schedule(i, chord, run.clock.time_of(beat) - delay, run.clock.bpm());
                }
            }
            let events = self.config.score.get(cycle).map_or(&[][..], |c| &c.events);
            for event in events {
                let beat = Beat::in_cycle(n, event.at);
                let entered = enters_at.is_some_and(|e| beat.0 >= e.0 - 0.01);
                if beat >= from && beat < to && entered {
                    hits.push(Hit {
                        instrument: event.instrument,
                        velocity: event.velocity,
                        at: run.clock.time_of(beat) - delay,
                        beat,
                    });
                }
            }
        }
        run.cursor = Some(to);
        if self.config.silent {
            hits.clear();
        }
        if let Some(cycle) = finished {
            self.state = State::Finished { cycle };
        }
        if self.config.bleed {
            self.own_hits.retain(|hit| hit.0 > now.0 - 1.6);
            self.own_hits.extend(hits.iter().map(|h| h.at + delay));
        }
        hits
    }

    /// При большом скачке опоздавшие удары пропускаются, а не играются пачкой.
    fn set_delay(&mut self, delay: Seconds) {
        let off = Seconds(delay.0 - self.config.delay.0);
        let jump = off.0.abs();
        self.config.delay = delay;
        // Щелчки уже отданы, и слышно их на столько же позже, чем мы думали. Гитара вступит по ним
        if matches!(self.state, State::Waiting | State::Locking { .. }) {
            self.metronome = self.metronome.map(|m| m.shifted(off));
            for click in &mut self.own_clicks {
                *click = *click + off;
            }
        }
        if let Some(run) = self.state.run_mut()
            && jump > DELAY_JUMP
        {
            run.cursor = None;
        }
    }

    fn downbeat(&mut self, at: Instant) {
        let Some(run) = self.state.run_mut() else {
            return;
        };
        let cycle = (run.clock.beat_at(at).0 / BEATS as f64).round().max(0.0);
        let bpm = run.clock.bpm();
        run.clock = Clock::new(Beat(cycle * BEATS as f64), at, bpm);
        run.cursor = None;
        if let Some(tracker) = &mut self.tracker {
            tracker.reset(CyclePos(0.0), bpm, NARROW);
        }
    }
}
