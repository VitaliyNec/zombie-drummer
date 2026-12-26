//! Что программа помнит между запусками: настройки и задержки, измеренные для пар устройств.

use serde::{Deserialize, Serialize};
use zd_core::chords::Tuning;
use zd_core::song::BarRows;
use zd_core::time::{Bpm, Seconds};
use zd_sampler::KitName;

use crate::lang::Lang;
use crate::store::Saved;

pub const NUDGE_MS: std::ops::RangeInclusive<i32> = -150..=150;
pub const TEMPO: std::ops::RangeInclusive<u16> = 52..=150;
pub const TUNING: std::ops::RangeInclusive<i8> = -2..=5;

/// Устройство, выбранное человеком. Имя нужно, чтобы назвать его, когда оно отключено.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Chosen {
    pub id: String,
    pub name: String,
}

/// Вход и выход, для которых измеряли задержку. `None`: Windows не назвала устройство.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Pair {
    pub input: Option<String>,
    pub output: Option<String>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct KnownDelay {
    #[serde(flatten)]
    pair: Pair,
    /// Микрофон был занят только программой: в общем режиме звук идёт дольше.
    #[serde(default)]
    direct: bool,
    ms: f64,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    version: u32,
    pub language: Lang,
    /// `None`: то, что выбрано в Windows.
    pub input: Option<Chosen>,
    pub output: Option<Chosen>,
    /// Занимать микрофон только для себя: так Windows не глушит гитару вместе с барабанами.
    pub direct: bool,
    /// Полутоны.
    pub tuning: i8,
    /// Ручной сдвиг барабанов: больше нуля позже.
    pub nudge_ms: i32,
    /// 0..100.
    pub volume: u8,
    pub bass: bool,
    pub bass_auto: bool,
    pub bass_volume: u8,
    pub tempo: u16,
    /// Щёлкать в темпе `tempo`.
    pub metronome: bool,
    /// Слова песни во время игры.
    pub subtitles: bool,
    /// Записывать каждую игру в файл.
    pub record: bool,
    pub kit: KitName,
    pub repeat: bool,
    delays: Vec<KnownDelay>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: Self::VERSION,
            language: Lang::default(),
            input: None,
            output: None,
            direct: true,
            tuning: 0,
            nudge_ms: 0,
            volume: 80,
            bass: false,
            bass_auto: true,
            bass_volume: 65,
            tempo: 83,
            metronome: true,
            subtitles: true,
            record: false,
            kit: KitName::default(),
            repeat: false,
            delays: Vec::new(),
        }
    }
}

impl Saved for Settings {
    const NAME: &'static str = "settings";
    const VERSION: u32 = 1;

    fn version(&self) -> u32 {
        self.version
    }
}

impl Settings {
    /// Файл мог править человек, поэтому лишнее возвращаем в пределы.
    #[must_use]
    pub fn sane(mut self) -> Self {
        self.tuning = self.tuning.clamp(*TUNING.start(), *TUNING.end());
        self.nudge_ms = self.nudge_ms.clamp(*NUDGE_MS.start(), *NUDGE_MS.end());
        self.volume = self.volume.min(100);
        self.bass_volume = self.bass_volume.min(100);
        self.tempo = self.tempo.clamp(*TEMPO.start(), *TEMPO.end());
        self.delays.retain(|d| (0.0..2000.0).contains(&d.ms));
        self
    }

    pub fn delay_for(&self, pair: &Pair) -> Option<Seconds> {
        let mut delays = self.delays.iter();
        let known = delays.find(|d| d.pair == *pair && d.direct == self.direct)?;
        Some(Seconds(known.ms / 1000.0))
    }

    #[must_use]
    pub fn with_delay(mut self, pair: Pair, delay: Seconds) -> Self {
        let direct = self.direct;
        self.delays.retain(|d| d.pair != pair || d.direct != direct);
        // В файле хватит десятых долей миллисекунды
        let ms = (delay.0 * 10_000.0).round() / 10.0;
        self.delays.push(KnownDelay { pair, direct, ms });
        self
    }

    pub fn tuning(&self) -> Tuning {
        Tuning::new(self.tuning).unwrap_or_default()
    }

    pub fn nudge(&self) -> Seconds {
        Seconds(f64::from(self.nudge_ms) / 1000.0)
    }

    pub fn bpm(&self) -> Bpm {
        Bpm(f64::from(self.tempo))
    }

    /// Темп метронома, если он включён.
    pub fn metronome(&self) -> Option<Bpm> {
        self.metronome.then(|| self.bpm())
    }
}

/// Правки партии: только изменённые такты.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Edits {
    version: u32,
    pub bars: BarRows,
}

impl Edits {
    pub fn new(bars: BarRows) -> Self {
        Self {
            version: Self::VERSION,
            bars,
        }
    }
}

impl Saved for Edits {
    const NAME: &'static str = "part";
    const VERSION: u32 = 1;

    fn version(&self) -> u32 {
        self.version
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_belong_to_pairs_of_devices() {
        let pair = |input: &str| Pair {
            input: Some(input.into()),
            output: None,
        };
        let settings = Settings::default()
            .with_delay(pair("a"), Seconds(0.2))
            .with_delay(pair("b"), Seconds(0.1))
            .with_delay(pair("a"), Seconds(0.123_456));
        assert_eq!(settings.delay_for(&pair("a")), Some(Seconds(0.1235)));
        assert_eq!(settings.delay_for(&pair("b")), Some(Seconds(0.1)));
        assert_eq!(settings.delay_for(&pair("c")), None);
        assert_eq!(settings.delays.len(), 2);
        // В общем режиме звук идёт дольше, и чужое измерение там не годится
        let shared = Settings {
            direct: false,
            ..settings
        };
        assert_eq!(shared.delay_for(&pair("a")), None);
        let mut both = shared.with_delay(pair("a"), Seconds(0.15));
        assert_eq!(both.delay_for(&pair("a")), Some(Seconds(0.15)));
        both.direct = true;
        assert_eq!(both.delay_for(&pair("a")), Some(Seconds(0.1235)));
    }

    /// Файл прошлой версии: микрофон занимаем сами, а задержка в нём измерена ещё в общем режиме.
    #[test]
    fn an_old_delay_is_not_trusted_in_the_new_mode() {
        let old = r#"{"version":1,"delays":[{"input":"a","output":null,"ms":120.0}]}"#;
        let mut old: Settings = serde_json::from_str(old).unwrap();
        let pair = Pair {
            input: Some("a".into()),
            output: None,
        };
        assert!(old.direct);
        assert_eq!(old.delay_for(&pair), None);
        old.direct = false;
        assert_eq!(old.delay_for(&pair), Some(Seconds(0.12)));
    }

    /// Файл от версии без языков открывается, и язык в нём украинский.
    #[test]
    fn the_language_is_ukrainian_until_chosen() {
        let old: Settings = serde_json::from_str(r#"{"version":1,"tempo":90}"#).unwrap();
        assert_eq!((old.language, old.tempo), (Lang::Uk, 90));
        // Русский был в прошлых версиях: остальные настройки при этом не теряются
        let old: Settings =
            serde_json::from_str(r#"{"version":1,"language":"ru","tempo":90}"#).unwrap();
        assert_eq!((old.language, old.tempo), (Lang::Uk, 90));
        let chosen = Settings {
            language: Lang::En,
            ..Settings::default()
        };
        let text = serde_json::to_string(&chosen).unwrap();
        assert!(text.contains(r#""language":"en""#), "{text}");
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), chosen);
    }

    #[test]
    fn wild_numbers_are_tamed() {
        let text = r#"{"version":1,"tuning":90,"nudge_ms":-999,"volume":200,"tempo":1,
            "delays":[{"input":null,"output":"x","ms":-5}]}"#;
        let settings: Settings = serde_json::from_str(text).unwrap();
        let expected = Settings {
            tuning: 5,
            nudge_ms: -150,
            volume: 100,
            tempo: 52,
            ..Settings::default()
        };
        assert_eq!(settings.sane(), expected);
    }
}
