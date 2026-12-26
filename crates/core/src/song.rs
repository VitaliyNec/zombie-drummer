//! Партия как данные: рисунки тактов, форма песни и плоский список кругов.
//!
//! Встроенная партия и MIDI дают одинаковый результат: [`Score`].

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use serde::Deserialize;

use crate::chords::Chord;
use crate::time::{BEATS, CyclePos};

pub const STEPS: usize = 16;
const BARS_PER_CYCLE: usize = 4;
const BEATS_PER_BAR: usize = 4;

/// Что звучит.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Instrument {
    /// Крэш на первой доле такта.
    Crash,
    /// Второй крэш, в остальных местах.
    CrashTwo,
    HatClosed,
    HatOpen,
    Ride,
    TomHigh,
    TomLow,
    FloorTom,
    Snare,
    Kick,
}

/// Строка сетки. Порядок совпадает с экраном и с порядком одновременных ударов.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lane {
    Crash,
    Hat,
    TomHigh,
    TomLow,
    Snare,
    Kick,
}

impl Lane {
    pub const COUNT: usize = 6;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Crash,
        Self::Hat,
        Self::TomHigh,
        Self::TomLow,
        Self::Snare,
        Self::Kick,
    ];

    /// Имя строки в файле партии.
    fn key(self) -> &'static str {
        match self {
            Self::Crash => "C",
            Self::Hat => "H",
            Self::TomHigh => "T",
            Self::TomLow => "M",
            Self::Snare => "S",
            Self::Kick => "K",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|lane| lane.key() == key)
    }

    fn instrument(self, stroke: Stroke, step: usize) -> Instrument {
        match self {
            Self::Crash if step == 0 => Instrument::Crash,
            Self::Crash => Instrument::CrashTwo,
            Self::Hat if stroke.is_open() => Instrument::HatOpen,
            Self::Hat => Instrument::HatClosed,
            Self::TomHigh => Instrument::TomHigh,
            Self::TomLow => Instrument::TomLow,
            Self::Snare => Instrument::Snare,
            Self::Kick => Instrument::Kick,
        }
    }
}

/// Удар в клетке сетки. Открытыми бывают только удары по хэту.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stroke {
    Ghost,
    Normal,
    Accent,
    Open,
    OpenAccent,
}

impl Stroke {
    pub fn is_open(self) -> bool {
        matches!(self, Self::Open | Self::OpenAccent)
    }

    fn symbol(self) -> char {
        match self {
            Self::Ghost => 'g',
            Self::Normal => 'x',
            Self::Accent => 'X',
            Self::Open => 'o',
            Self::OpenAccent => 'O',
        }
    }

    fn from_symbol(symbol: char) -> Option<Self> {
        [
            Self::Ghost,
            Self::Normal,
            Self::Accent,
            Self::Open,
            Self::OpenAccent,
        ]
        .into_iter()
        .find(|s| s.symbol() == symbol)
    }
}

/// Что станет с клеткой после щелчка.
fn toggled(lane: Lane, cell: Option<Stroke>) -> Option<Stroke> {
    match (lane, cell) {
        (_, None) => Some(Stroke::Normal),
        (Lane::Hat, Some(s)) if s.is_open() => None,
        (Lane::Hat, Some(_)) => Some(Stroke::Open),
        (_, Some(Stroke::Normal)) => Some(Stroke::Accent),
        (_, Some(_)) => None,
    }
}

/// Рисунок такта: 6 строк по 16 шагов.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Bar([[Option<Stroke>; STEPS]; Lane::COUNT]);

impl Bar {
    pub fn cell(&self, lane: Lane, step: usize) -> Option<Stroke> {
        self.0[lane as usize].get(step).copied().flatten()
    }

    fn row(&self, lane: Lane) -> String {
        self.0[lane as usize]
            .iter()
            .map(|cell| cell.map_or('.', Stroke::symbol))
            .collect()
    }
}

/// Рисунки тактов как текст: имя рисунка, имя строки, 16 символов.
pub type BarRows = BTreeMap<String, BTreeMap<String, String>>;

/// Сила удара для каждого символа.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Velocities([f32; 5]);

impl Velocities {
    fn of(self, stroke: Stroke) -> f32 {
        self.0[stroke as usize]
    }
}

/// Удар внутри круга.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Event {
    pub at: CyclePos,
    pub instrument: Instrument,
    pub velocity: f32,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Section {
    pub name: String,
    pub chords: [Chord; BARS_PER_CYCLE],
    /// Имена рисунков, по четыре на круг.
    pub cycles: Vec<[String; BARS_PER_CYCLE]>,
}

/// Песня: рисунки тактов и форма.
#[derive(Clone, PartialEq, Debug)]
pub struct Song {
    velocities: Velocities,
    bars: BTreeMap<String, Bar>,
    sections: Vec<Section>,
}

/// Круг формы, готовый к исполнению.
#[derive(Clone, PartialEq, Debug)]
pub struct Cycle {
    pub section: usize,
    /// Номер круга внутри части.
    pub index: usize,
    /// Последний ли это круг части.
    pub last: bool,
    pub chords: [Chord; BARS_PER_CYCLE],
    /// Имена рисунков; `None`, если удары пришли из MIDI и в сетке их не правят.
    pub bars: Option<[String; BARS_PER_CYCLE]>,
    /// По возрастанию доли.
    pub events: Vec<Event>,
}

/// Вся партия по кругам, хотя бы один круг. Копируется дёшево.
#[derive(Clone, PartialEq, Debug)]
pub struct Score {
    cycles: Arc<[Cycle]>,
}

#[derive(Debug)]
pub enum SongError {
    Json(serde_json::Error),
    UnknownLane { bar: String, lane: String },
    BadRow { bar: String, lane: String },
    UnknownStroke { symbol: String },
    UnknownChord { section: String, chord: String },
    UnknownBar { section: String, bar: String },
    Empty,
}

impl fmt::Display for SongError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(e) => write!(f, "the part can't be read: {e}"),
            Self::UnknownLane { bar, lane } => {
                write!(f, "bar {bar}: unknown instrument {lane}")
            }
            Self::BadRow { bar, lane } => write!(
                f,
                "bar {bar}, row {lane}: {STEPS} symbols of “.gxX” are needed, “oO” for the hat too"
            ),
            Self::UnknownStroke { symbol } => {
                write!(f, "stroke “{symbol}”: expected g, x, X, o or O")
            }
            Self::UnknownChord { section, chord } => {
                write!(f, "{section}: unknown chord {chord}")
            }
            Self::UnknownBar { section, bar } => write!(f, "{section}: no bar {bar}"),
            Self::Empty => write!(f, "the form has no rounds"),
        }
    }
}

impl std::error::Error for SongError {}

#[derive(Deserialize)]
struct RawSong {
    velocity: BTreeMap<String, f32>,
    bars: BarRows,
    form: Vec<RawSection>,
}

#[derive(Deserialize)]
struct RawSection {
    name: String,
    chords: [String; BARS_PER_CYCLE],
    cycles: Vec<[String; BARS_PER_CYCLE]>,
}

impl Song {
    /// Партия Zombie, встроенная в программу.
    pub fn built_in() -> Result<Self, SongError> {
        Self::from_json(include_str!("../../../assets/song.json"))
    }

    pub fn from_json(text: &str) -> Result<Self, SongError> {
        let raw: RawSong = serde_json::from_str(text).map_err(SongError::Json)?;
        let bars = raw
            .bars
            .into_iter()
            .map(|(name, rows)| parse_bar(&name, &rows).map(|bar| (name, bar)))
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let sections = raw
            .form
            .into_iter()
            .map(|section| parse_section(section, &bars))
            .collect::<Result<Vec<_>, _>>()?;
        if sections.iter().all(|s| s.cycles.is_empty()) {
            return Err(SongError::Empty);
        }
        Ok(Self {
            velocities: parse_velocities(&raw.velocity)?,
            bars,
            sections,
        })
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    pub fn bar(&self, name: &str) -> Option<&Bar> {
        self.bars.get(name)
    }

    /// Щелчок по клетке. Меняет рисунок, а значит, все такты, где он стоит.
    pub fn with_toggled(mut self, bar: &str, lane: Lane, step: usize) -> Self {
        if let Some(cell) = self
            .bars
            .get_mut(bar)
            .and_then(|b| b.0[lane as usize].get_mut(step))
        {
            *cell = toggled(lane, *cell);
        }
        self
    }

    /// Рисунки, которые отличаются от `original`, в том же виде, что в файле партии.
    pub fn changes(&self, original: &Self) -> BarRows {
        self.bars
            .iter()
            .filter(|(name, bar)| original.bars.get(*name) != Some(*bar))
            .map(|(name, bar)| {
                let rows = Lane::ALL.map(|lane| (lane.key().to_owned(), bar.row(lane)));
                (name.clone(), rows.into())
            })
            .collect()
    }

    /// Обратное к [`Song::changes`].
    pub fn with_changes(mut self, changes: &BarRows) -> Result<Self, SongError> {
        for (name, rows) in changes {
            let Some(bar) = self.bars.get_mut(name) else {
                return Err(SongError::UnknownBar {
                    section: "edits".into(),
                    bar: name.clone(),
                });
            };
            *bar = parse_bar(name, rows)?;
        }
        Ok(self)
    }

    /// Форма и рисунки тактов, развёрнутые в список кругов.
    pub fn score(&self) -> Score {
        let cycles = self
            .sections
            .iter()
            .enumerate()
            .flat_map(|(section, s)| {
                s.cycles
                    .iter()
                    .enumerate()
                    .map(move |(index, names)| Cycle {
                        section,
                        index,
                        last: index + 1 == s.cycles.len(),
                        chords: s.chords,
                        bars: Some(names.clone()),
                        events: self.events(names),
                    })
            })
            .collect();
        Score { cycles }
    }

    fn events(&self, names: &[String; BARS_PER_CYCLE]) -> Vec<Event> {
        let mut events = Vec::new();
        for (number, bar) in names.iter().map(|n| self.bars.get(n)).enumerate() {
            let Some(bar) = bar else { continue };
            for lane in Lane::ALL {
                for (step, stroke) in bar.0[lane as usize].iter().enumerate() {
                    let Some(stroke) = *stroke else { continue };
                    events.push(Event {
                        at: CyclePos((number * BEATS_PER_BAR) as f64 + step as f64 / 4.0),
                        instrument: lane.instrument(stroke, step),
                        velocity: self.velocities.of(stroke),
                    });
                }
            }
        }
        events.sort_by(|a, b| a.at.0.total_cmp(&b.at.0));
        events
    }
}

fn parse_velocities(raw: &BTreeMap<String, f32>) -> Result<Velocities, SongError> {
    let mut levels = [None; 5];
    for (symbol, &level) in raw {
        let mut chars = symbol.chars();
        match (chars.next().and_then(Stroke::from_symbol), chars.next()) {
            (Some(stroke), None) => levels[stroke as usize] = Some(level),
            _ => {
                return Err(SongError::UnknownStroke {
                    symbol: symbol.clone(),
                });
            }
        }
    }
    let [Some(g), Some(x), Some(accent), Some(o), Some(open)] = levels else {
        return Err(SongError::UnknownStroke {
            symbol: String::new(),
        });
    };
    Ok(Velocities([g, x, accent, o, open]))
}

fn parse_bar(name: &str, rows: &BTreeMap<String, String>) -> Result<Bar, SongError> {
    let mut bar = Bar::default();
    for (key, row) in rows {
        let lane = Lane::from_key(key).ok_or_else(|| SongError::UnknownLane {
            bar: name.to_owned(),
            lane: key.clone(),
        })?;
        bar.0[lane as usize] = parse_row(lane, row).ok_or_else(|| SongError::BadRow {
            bar: name.to_owned(),
            lane: key.clone(),
        })?;
    }
    Ok(bar)
}

fn parse_row(lane: Lane, row: &str) -> Option<[Option<Stroke>; STEPS]> {
    let cells = row
        .chars()
        .map(|symbol| match (symbol, Stroke::from_symbol(symbol)) {
            ('.', _) => Some(None),
            (_, Some(s)) if lane == Lane::Hat || !s.is_open() => Some(Some(s)),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    cells.try_into().ok()
}

fn parse_section(raw: RawSection, bars: &BTreeMap<String, Bar>) -> Result<Section, SongError> {
    let mut chords = Chord::MAIN;
    for (slot, name) in chords.iter_mut().zip(&raw.chords) {
        *slot = Chord::from_name(name).ok_or_else(|| SongError::UnknownChord {
            section: raw.name.clone(),
            chord: name.clone(),
        })?;
    }
    if let Some(bar) = raw.cycles.iter().flatten().find(|b| !bars.contains_key(*b)) {
        return Err(SongError::UnknownBar {
            section: raw.name.clone(),
            bar: bar.clone(),
        });
    }
    Ok(Section {
        name: raw.name,
        chords,
        cycles: raw.cycles,
    })
}

impl Score {
    /// Та же самая партия, без сравнения ударов.
    pub fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.cycles, &other.cycles)
    }

    pub fn cycles(&self) -> &[Cycle] {
        &self.cycles
    }

    pub fn get(&self, cycle: usize) -> Option<&Cycle> {
        self.cycles.get(cycle)
    }

    pub(crate) fn last_index(&self) -> usize {
        self.cycles.len().saturating_sub(1)
    }

    /// Удары из MIDI вместо встроенных. Форма и аккорды остаются, лишнее идёт в последнюю часть.
    /// Доли в `events` сквозные, `shift_bars` сдвигает их на целые такты.
    pub fn with_midi(&self, events: &[Event], shift_bars: i32) -> Self {
        let n = BEATS as f64;
        let moved: Vec<Event> = events
            .iter()
            .map(|e| Event {
                at: CyclePos(e.at.0 + f64::from(shift_bars) * BEATS_PER_BAR as f64),
                ..*e
            })
            .filter(|e| e.at.0 > -0.1)
            .collect();
        let needed = moved.last().map_or(0, |e| (e.at.0 / n).ceil() as usize);
        let own = self.cycles.len();
        let mut cycles: Vec<Cycle> = (0..own.max(needed))
            .filter_map(|c| {
                let base = match (self.cycles.get(c), self.cycles.last()) {
                    (Some(cycle), _) => cycle.clone(),
                    (None, Some(tail)) => Cycle {
                        index: tail.index + c + 1 - own,
                        chords: Chord::MAIN,
                        ..tail.clone()
                    },
                    (None, None) => return None,
                };
                // Удар чуть раньше границы круга относится к следующему: так играют живые люди
                let start = c as f64 * n;
                let events = moved
                    .iter()
                    .filter(|e| e.at.0 >= start - 0.1 && e.at.0 < start + n - 0.1)
                    .map(|e| Event {
                        at: CyclePos((e.at.0 - start).max(0.0)),
                        ..*e
                    })
                    .collect();
                Some(Cycle {
                    bars: None,
                    events,
                    ..base
                })
            })
            .collect();
        let sections: Vec<usize> = cycles.iter().map(|c| c.section).collect();
        for (i, cycle) in cycles.iter_mut().enumerate() {
            cycle.last = sections.get(i + 1) != Some(&cycle.section);
        }
        Self {
            cycles: cycles.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> Song {
        Song::built_in().unwrap()
    }

    #[test]
    fn form_has_27_cycles_and_1901_hits() {
        let score = song().score();
        assert_eq!(song().sections().len(), 10);
        assert_eq!(score.cycles().len(), 27);
        let hits: usize = score.cycles().iter().map(|c| c.events.len()).sum();
        assert_eq!(hits, 1901);
    }

    #[test]
    fn first_crash_of_a_bar_differs_from_the_others() {
        let score = song().score();
        let crashes: Vec<_> = score.cycles()[1]
            .events
            .iter()
            .filter(|e| matches!(e.instrument, Instrument::Crash | Instrument::CrashTwo))
            .map(|e| (e.at.0, e.instrument))
            .collect();
        assert_eq!(
            crashes,
            [(0.0, Instrument::Crash), (7.5, Instrument::CrashTwo)]
        );
    }

    #[test]
    fn clicks_go_round_and_touch_only_one_bar() {
        let steps = |lane, start: &Song| {
            let mut s = start.clone();
            let mut seen = Vec::new();
            for _ in 0..3 {
                s = s.with_toggled("rest", lane, 3);
                seen.push(s.bar("rest").unwrap().cell(lane, 3));
            }
            (seen, s)
        };
        let (kick, after) = steps(Lane::Kick, &song());
        assert_eq!(kick, [Some(Stroke::Normal), Some(Stroke::Accent), None]);
        assert_eq!(after, song());
        let (hat, _) = steps(Lane::Hat, &song());
        assert_eq!(hat, [Some(Stroke::Normal), Some(Stroke::Open), None]);
        // Незнакомый такт или шаг не портят партию
        assert_eq!(song().with_toggled("нет такого", Lane::Kick, 0), song());
        assert_eq!(song().with_toggled("rest", Lane::Kick, 99), song());
    }

    #[test]
    fn broken_songs_are_refused() {
        let text = include_str!("../../../assets/song.json");
        let broken = |from: &str, to: &str| Song::from_json(&text.replacen(from, to, 1));
        assert!(matches!(Song::from_json("{"), Err(SongError::Json(_))));
        assert!(matches!(
            broken("\"K\":\"X", "\"Z\":\"X"),
            Err(SongError::UnknownLane { .. })
        ));
        assert!(matches!(
            broken("\"K\":\"X", "\"K\":\"XX"),
            Err(SongError::BadRow { .. })
        ));
        assert!(matches!(
            broken("\"K\":\"X", "\"K\":\"o"),
            Err(SongError::BadRow { .. })
        ));
        assert!(matches!(
            broken("[\"Em\"", "[\"Am\""),
            Err(SongError::UnknownChord { .. })
        ));
        assert!(matches!(
            broken("[[\"rest\"", "[[\"нет\""),
            Err(SongError::UnknownBar { .. })
        ));
        assert!(matches!(
            broken("\"g\": 0.36, ", ""),
            Err(SongError::UnknownStroke { .. })
        ));
    }

    #[test]
    fn midi_replaces_hits_but_keeps_the_form() {
        let at = |beat, instrument| Event {
            at: CyclePos(beat),
            instrument,
            velocity: 1.0,
        };
        let events = [
            at(0.0, Instrument::Kick),
            at(15.95, Instrument::Snare),
            at(17.0, Instrument::Crash),
        ];
        let score = song().score();
        let midi = score.with_midi(&events, 0);
        assert_eq!(midi.cycles().len(), 27);
        // 15,95: это «раз» следующего круга, сыгранный чуть раньше
        assert_eq!(
            midi.cycles()[1].events,
            [at(0.0, Instrument::Snare), at(1.0, Instrument::Crash)]
        );
        assert_eq!(midi.cycles()[7].chords, score.cycles()[7].chords);
        assert_eq!(score.with_midi(&events, 1).cycles()[1].events[1].at.0, 5.0);

        let long = score.with_midi(&[at(500.0, Instrument::Kick)], 0);
        assert_eq!(long.cycles().len(), 32);
        assert!(long.cycles()[31].last && !long.cycles()[26].last);
        assert_eq!(long.cycles()[31].chords, Chord::MAIN);
    }

    #[test]
    fn edits_survive_being_written_down() {
        let original = Song::built_in().unwrap();
        assert!(original.changes(&original).is_empty());
        let names = original.score().cycles()[5].bars.clone().unwrap();
        let edited = original
            .clone()
            .with_toggled(&names[0], Lane::Hat, 3)
            .with_toggled(&names[1], Lane::Kick, 0);
        let changes = edited.changes(&original);
        assert!(!changes.is_empty() && changes.len() <= 2);
        assert_eq!(original.clone().with_changes(&changes).unwrap(), edited);
        let wrong = BarRows::from([("нет такого".into(), BTreeMap::new())]);
        assert!(original.with_changes(&wrong).is_err());
    }
}
