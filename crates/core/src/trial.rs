//! Проверка слуха: что программа поняла из игры. Барабаны при этом молчат.
//!
//! Здесь только запись услышанного. Место и темп берутся из той же сессии, что ведёт барабаны.

use crate::analyzer::Frame;
use crate::chords::Chord;
use crate::session::{Phase, View};
use crate::song::{STEPS, Score};
use crate::time::{Bpm, Instant, Seconds};

/// Слабее этого рост громкости ударом не считается.
const WEAKEST: f64 = 0.25;
/// Две струны одного удара звучат почти вместе.
const APART: Seconds = Seconds(0.07);
/// Хрома отстаёт от звука: начало такта ещё звучит прошлым аккордом.
const CHORD_LAG: Seconds = Seconds(0.15);
/// Сколько тактов помним: этот круг и прошлый.
const BARS: usize = 8;
/// Долей такта должно пройти, чтобы судить об аккорде.
const ENOUGH: f64 = 1.0;
/// Столько другой аккорд должен быть слышен подряд, чтобы это был он, а не шум удара.
const PROOF: Seconds = Seconds(0.15);
/// За сколько до появления аккорда в хроме мог быть удар, которым его взяли.
const STRUCK: Seconds = Seconds(0.3);
/// Звучал меньше доли: это не переход, а проходной удар. Обычно по открытым струнам, пока рука
/// переставляется.
const HOLD: f64 = 1.0;
/// Проходной удар и удар на первую долю разделяет столько долей.
const PASSING: std::ops::Range<f64> = 0.3..0.7;
/// Дальше от первой доли переход к ней уже не относится, доли.
const NEAREST: f64 = 2.0;
/// Сколько переходов, ударов и смен звучания помним: хватает на [`BARS`] тактов.
const CHANGES: usize = 8;
const SPANS: usize = 48;
/// Насколько переход может разойтись с первой долей и всё ещё быть вовремя.
pub const IN_TIME: Seconds = Seconds(0.06);

/// Удар по струнам, каким его услышала программа.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Strum {
    /// Доля внутри такта, `0..4`.
    pub at: f64,
    /// `0..=1`.
    pub strength: f64,
}

/// Переход с одного аккорда на другой.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Change {
    pub from: Chord,
    pub to: Chord,
    /// Когда ударили по новому аккорду.
    pub at: Instant,
}

/// С какого времени какой аккорд слышен.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Span {
    at: Instant,
    chord: Chord,
    /// Проходной удар между аккордами.
    passing: bool,
}

/// Кусок такта, где звучит одно и то же.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Piece {
    /// Доли внутри такта.
    pub from: f64,
    pub to: f64,
    /// `None`: проходной удар.
    pub chord: Option<Chord>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Bar {
    /// Круг формы и такт в нём.
    pub cycle: usize,
    pub number: usize,
    /// Аккорд по форме песни.
    pub expected: Chord,
    /// Сумма сходства с аккордами за такт.
    scores: [f64; Chord::COUNT],
    /// С какой доли программа слушает этот такт и до какой дошла.
    from: f64,
    to: f64,
    pub strums: Vec<Strum>,
    /// Когда началась первая доля и с каким темпом такт сыгран.
    start: Instant,
    bpm: Bpm,
}

impl Bar {
    /// Аккорд, который звучал большую часть такта. `None`: ещё рано судить или по струнам не били,
    /// и слышен только хвост прошлого такта.
    pub fn heard(&self) -> Option<Chord> {
        let is_clear = self.length() >= ENOUGH && !self.strums.is_empty();
        Chord::likely(self.scores).filter(|_| is_clear)
    }

    /// Сколько долей такта услышано.
    fn length(&self) -> f64 {
        self.to - self.from
    }

    pub fn is_right(&self) -> Option<bool> {
        self.heard().map(|chord| chord == self.expected)
    }
}

/// Насколько ровно ложатся удары.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Evenness {
    pub strums: usize,
    /// Среднее отклонение от ближайшей шестнадцатой.
    pub off: Seconds,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Report {
    /// От старых к новым. Последний ещё идёт.
    pub bars: Vec<Bar>,
    /// Сходство с каждым аккордом прямо сейчас, `-1..=1`.
    pub scores: [f32; Chord::COUNT],
    /// Аккорд, который звучит прямо сейчас.
    pub chord: Option<Chord>,
    /// Когда был последний удар.
    pub last_strum: Option<Instant>,
    /// Сколько ударов услышано с начала проверки.
    pub strums: usize,
    /// Последний темп.
    pub bpm: Option<Bpm>,
    /// Последние переходы, от старых к новым.
    pub changes: Vec<Change>,
    /// Сколько переходов услышано с начала проверки.
    pub changed: usize,
    spans: Vec<Span>,
}

impl Report {
    /// Последний услышанный такт с этим номером в круге.
    pub fn bar(&self, number: usize) -> Option<&Bar> {
        self.bars.iter().rev().find(|bar| bar.number == number)
    }

    /// Сколько тактов из законченных совпали по аккорду с формой.
    pub fn chords(&self) -> (usize, usize) {
        let done = self.bars.iter().filter(|b| b.length() > 3.0);
        let judged: Vec<bool> = done.filter_map(Bar::is_right).collect();
        (judged.iter().filter(|right| **right).count(), judged.len())
    }

    /// Что звучало в такте, по порядку.
    pub fn pieces(&self, bar: &Bar) -> Vec<Piece> {
        let beat = |at: Instant| bar.bpm.beats_in(at - bar.start);
        let ends = self.spans.iter().skip(1).map(|next| beat(next.at));
        self.spans
            .iter()
            .zip(ends.chain([f64::MAX]))
            .map(|(span, end)| Piece {
                from: beat(span.at).max(bar.from),
                to: end.min(bar.to),
                chord: (!span.passing).then_some(span.chord),
            })
            .filter(|piece| piece.to > piece.from)
            .fold(Vec::new(), |mut pieces: Vec<Piece>, piece| {
                match pieces.last_mut() {
                    Some(last) if last.chord == piece.chord => last.to = piece.to,
                    _ => pieces.push(piece),
                }
                pieces
            })
    }

    /// Переходы, которые случились внутри такта, и доли, на которые они пришлись.
    pub fn changes_inside(&self, bar: &Bar) -> impl Iterator<Item = (f64, Chord)> {
        self.changes
            .iter()
            .map(|change| (bar.bpm.beats_in(change.at - bar.start), change.to))
            .filter(|(at, _)| (0.0..4.0).contains(at))
    }

    /// Переход, который относится к первой доле такта.
    pub fn change_in(&self, bar: &Bar) -> Option<&Change> {
        let limit = bar.bpm.duration_of(NEAREST);
        let is_near = |change: &&Change| (change.at - bar.start).0.abs() < limit.0;
        self.changes.iter().rev().find(is_near)
    }

    /// На сколько переход позже первой доли; раньше неё: меньше нуля. `None`: место в песне ещё не
    /// найдено или переход посреди такта.
    pub fn late(&self, change: &Change) -> Option<Seconds> {
        self.bars
            .iter()
            .filter(|bar| self.change_in(bar) == Some(change))
            .map(|bar| change.at - bar.start)
            .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
    }

    /// Сколько последних переходов попало на первую долю и сколько их всего.
    pub fn in_time(&self) -> (usize, usize) {
        let late: Vec<_> = self.changes.iter().filter_map(|c| self.late(c)).collect();
        let right = late.iter().filter(|late| late.0.abs() <= IN_TIME.0);
        (right.count(), late.len())
    }

    /// Бой: шестнадцатые такта, на которые ударов больше, чем в половине целых тактов.
    pub fn pattern(&self) -> Option<[bool; STEPS]> {
        let whole = |bar: &&Bar| bar.length() > 3.5 && !bar.strums.is_empty();
        let whole: Vec<&Bar> = self.bars.iter().filter(whole).collect();
        let has = |bar: &Bar, step| {
            let steps = bar
                .strums
                .iter()
                .map(|s| (s.at * 4.0).round() as usize % STEPS);
            steps.into_iter().any(|own| own == step)
        };
        (whole.len() >= 2).then(|| {
            std::array::from_fn(|step| {
                2 * whole.iter().filter(|bar| has(bar, step)).count() > whole.len()
            })
        })
    }

    /// `None`, пока место в песне не найдено.
    pub fn evenness(&self) -> Option<Evenness> {
        let off: Vec<f64> = self
            .bars
            .iter()
            .flat_map(|bar| &bar.strums)
            .map(|strum| (strum.at * 4.0 - (strum.at * 4.0).round()).abs() / 4.0)
            .collect();
        let mean = off.iter().sum::<f64>() / off.len() as f64;
        (!off.is_empty()).then_some(Evenness {
            strums: off.len(),
            off: self.bpm?.duration_of(mean),
        })
    }
}

/// Ведёт [`Report`] кадр за кадром.
#[derive(Clone, Debug, Default)]
pub struct Trial {
    report: Report,
    /// Два последних кадра: пик виден, только когда он прошёл.
    before: [(Option<Instant>, f64); 2],
    /// Пик, который ещё может уступить место соседу посильнее.
    peak: Option<(Instant, f64)>,
    /// Последние удары: переход случился на одном из них.
    struck: Vec<Instant>,
    /// Аккорд, который держится: с него и считается переход.
    chord: Option<Chord>,
    /// Другой аккорд и время, с которого он слышен подряд.
    rival: Option<(Chord, Instant)>,
    /// Аккорд, который только взяли, и удар, которым его взяли.
    fresh: Option<(Chord, Instant)>,
}

impl Trial {
    pub fn report(&self) -> &Report {
        &self.report
    }

    /// `view`: состояние сессии в момент `at`.
    #[must_use]
    pub fn hear(mut self, frame: &Frame, at: Instant, view: &View, score: &Score) -> Self {
        self.report.scores = frame.scores;
        self.report.chord = view.heard;
        self.follow(frame, at, view, score);
        let [(_, earlier), (peak_at, peak)] = self.before;
        self.before = [self.before[1], (Some(at), frame.onset)];
        if let Some((peak_at, strength)) = self.peak
            && (at - peak_at).0 > APART.0
        {
            self.peak = None;
            self.report.last_strum = Some(peak_at);
            self.report.strums += 1;
            self.struck.push(peak_at);
            keep_last(&mut self.struck, CHANGES);
            self.write(peak_at, at, strength, view);
        }
        // В тишине за удары сошёл бы и шум
        if let Some(peak_at) = peak_at
            && view.heard.is_some()
            && peak >= WEAKEST
            && peak >= earlier
            && peak > frame.onset
            && self.peak.is_none_or(|(_, rival)| peak > rival)
        {
            self.peak = Some((peak_at, peak));
        }
        if let Some((chord, (_, bpm))) = view.heard.zip(view.position) {
            self.sound(chord, at, bpm);
            // Удар, который сменил аккорд, становится виден с опозданием: ждём и его
            self.settle(at - CHORD_LAG - PROOF, bpm);
        }
        self
    }

    /// `chord`: на что похож звук в этом кадре. Новое звучание начинается с удара.
    fn sound(&mut self, chord: Chord, at: Instant, bpm: Bpm) {
        if self.report.spans.last().is_some_and(|s| s.chord == chord) {
            self.rival = None;
            return;
        }
        let since = match self.rival {
            Some((rival, since)) if rival == chord => since,
            _ => at,
        };
        self.rival = Some((chord, since));
        if (at - since).0 < PROOF.0 {
            return;
        }
        self.rival = None;
        let is_near = |struck: &&Instant| (0.0..STRUCK.0).contains(&(since - **struck).0);
        let struck = self.struck.iter().rev().find(is_near).copied();
        let struck = struck.unwrap_or(since - CHORD_LAG);
        self.settle(struck, bpm);
        if self.fresh.take().is_some()
            && let [.., before, last] = &mut self.report.spans[..]
        {
            // Прошлый аккорд не успел продержаться
            last.passing = true;
            // А до него звучал этот же: значит, он и не кончался
            if before.chord == chord {
                before.passing = false;
                self.fresh = (self.chord != Some(chord)).then_some((chord, before.at));
                self.span(chord, struck);
                return;
            }
        }
        self.fresh = Some((chord, struck));
        self.span(chord, struck);
    }

    fn span(&mut self, chord: Chord, at: Instant) {
        let spans = &mut self.report.spans;
        // Удар мог найтись только один на два звучания
        spans.retain(|span| span.at.0 < at.0);
        spans.push(Span {
            at,
            chord,
            passing: false,
        });
        keep_last(spans, SPANS);
    }

    /// Аккорд продержался до `until`: это переход, если до него держался другой.
    fn settle(&mut self, until: Instant, bpm: Bpm) {
        let Some((to, struck)) = self.fresh else {
            return;
        };
        if bpm.beats_in(until - struck) < HOLD {
            return;
        }
        self.fresh = None;
        let Some(from) = self.chord.replace(to).filter(|&from| from != to) else {
            return;
        };
        let at = self.after_open_strings(to, struck, bpm).unwrap_or(struck);
        self.report.changed += 1;
        self.report.changes.push(Change { from, to, at });
        keep_last(&mut self.report.changes, CHANGES);
    }

    /// Открытые струны звучат почти как G. Поэтому перед самим G проходной удар с ним сливается, и
    /// настоящий переход это следующий удар, если он пришёлся на первую долю.
    fn after_open_strings(&mut self, to: Chord, struck: Instant, bpm: Bpm) -> Option<Instant> {
        let bar = self.report.bars.last().filter(|_| to == Chord::G)?;
        let is_first = |at: &&Instant| {
            (**at - bar.start).0.abs() < CHORD_LAG.0
                && PASSING.contains(&bpm.beats_in(**at - struck))
        };
        let first = self.struck.iter().find(is_first).copied()?;
        if let Some(last) = self.report.spans.last_mut() {
            last.passing = true;
        }
        self.span(to, first);
        Some(first)
    }

    /// Такт, который идёт сейчас, и его аккорд.
    fn follow(&mut self, frame: &Frame, at: Instant, view: &View, score: &Score) {
        let Some((place, bpm)) = view.position.filter(|_| view.phase == Phase::Playing) else {
            return;
        };
        let Some(cycle) = score.get(view.cycle) else {
            return;
        };
        self.report.bpm = Some(bpm);
        let number = (place.0 / 4.0) as usize % cycle.chords.len();
        let current = self.report.bars.last();
        if current.is_none_or(|bar| (bar.cycle, bar.number) != (view.cycle, number)) {
            self.report.bars.push(Bar {
                cycle: view.cycle,
                number,
                expected: cycle.chords[number],
                scores: [0.0; Chord::COUNT],
                from: place.0 % 4.0,
                to: 0.0,
                strums: Vec::new(),
                start: at,
                bpm,
            });
            keep_last(&mut self.report.bars, BARS);
        }
        let Some(bar) = self.report.bars.last_mut() else {
            return;
        };
        bar.to = place.0 % 4.0;
        // Часы ещё уточняются, поэтому начало такта считаем заново
        (bar.start, bar.bpm) = (at - bpm.duration_of(bar.to), bpm);
        if bar.to > bpm.beats_in(CHORD_LAG) && view.heard.is_some() {
            for (sum, score) in bar.scores.iter_mut().zip(frame.scores) {
                *sum += f64::from(score);
            }
        }
    }

    /// Удар мог попасть в самый конец прошлого такта.
    fn write(&mut self, peak_at: Instant, at: Instant, strength: f64, view: &View) {
        let Some((place, bpm)) = view.position.filter(|_| view.phase == Phase::Playing) else {
            return;
        };
        let place = place.0 % 4.0 - bpm.beats_in(at - peak_at);
        let bars = &mut self.report.bars;
        let (bar, place) = match (place < 0.0, bars.len()) {
            (true, n) if n >= 2 => (&mut bars[n - 2], place + 4.0),
            (_, 0) => return,
            (_, n) => (&mut bars[n - 1], place.max(0.0)),
        };
        bar.strums.push(Strum {
            at: place,
            strength,
        });
    }
}

fn keep_last<T>(all: &mut Vec<T>, count: usize) {
    let extra = all.len().saturating_sub(count);
    all.drain(..extra);
}
