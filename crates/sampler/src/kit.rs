//! Записанные установки: 9 инструментов по 5 слоёв силы, FLAC внутри программы.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Async, FixedAsync, Resampler, SincInterpolationParameters, SincInterpolationType,
    WindowFunction,
};
use serde::{Deserialize, Serialize};
use zd_core::song::Instrument;
use zd_core::time::SampleRate;

pub(crate) const LAYERS: usize = 5;
/// В JS-версии сэмплы сжаты в MP3 с этим уровнем. Баланс с комнатой и компрессором настроен на нём.
const LEVEL: f32 = 0.89;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KitName {
    #[default]
    Zeppelin,
    Pearl,
}

impl KitName {
    pub const ALL: [Self; 2] = [Self::Zeppelin, Self::Pearl];

    pub fn title(self) -> &'static str {
        match self {
            Self::Zeppelin => "Red Zeppelin",
            Self::Pearl => "Black Pearl",
        }
    }
}

/// Записанный инструмент. Высокого и низкого томов в наборах нет: оба играет подвесной.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Source {
    Kick,
    Snare,
    Tom,
    FloorTom,
    HatClosed,
    HatOpen,
    Crash,
    CrashTwo,
    Ride,
}

impl Source {
    pub const COUNT: usize = 9;
    const KEYS: [&'static str; Self::COUNT] = ["K", "S", "T", "F", "H", "O", "C", "D", "R"];

    /// Что звучит и во сколько раз быстрее.
    pub fn of(instrument: Instrument) -> (Self, f64) {
        match instrument {
            Instrument::Kick => (Self::Kick, 1.0),
            Instrument::Snare => (Self::Snare, 1.0),
            Instrument::TomHigh => (Self::Tom, 1.2),
            Instrument::TomLow => (Self::Tom, 1.0),
            Instrument::FloorTom => (Self::FloorTom, 1.0),
            Instrument::HatClosed => (Self::HatClosed, 1.0),
            Instrument::HatOpen => (Self::HatOpen, 1.0),
            Instrument::Crash => (Self::Crash, 1.0),
            Instrument::CrashTwo => (Self::CrashTwo, 1.0),
            Instrument::Ride => (Self::Ride, 1.0),
        }
    }
}

pub(crate) struct Sample {
    /// На частоте выхода, пик приведён к общему уровню.
    pub data: Vec<f32>,
}

pub(crate) struct Kit {
    layers: Vec<[Sample; LAYERS]>,
}

impl Kit {
    pub fn sample(&self, source: Source, layer: usize) -> &Sample {
        &self.layers[source as usize][layer.min(LAYERS - 1)]
    }
}

/// Обе установки, готовые к игре. Копируется дёшево.
#[derive(Clone)]
pub struct Kits {
    pub(crate) rate: SampleRate,
    kits: Arc<[Kit; KitName::ALL.len()]>,
}

#[derive(Debug)]
pub enum KitError {
    Description(serde_json::Error),
    Sound { file: String, problem: String },
}

impl fmt::Display for KitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Description(e) => write!(f, "the kit description can't be read: {e}"),
            Self::Sound { file, problem } => write!(f, "sound {file} can't be read: {problem}"),
        }
    }
}

impl std::error::Error for KitError {}

#[derive(Deserialize)]
struct Description {
    sample_rate: u32,
    layers_soft_to_loud: BTreeMap<String, Vec<Layer>>,
}

#[derive(Deserialize)]
struct Layer {
    file: String,
    peak: f32,
}

type Files = [[&'static [u8]; LAYERS]; Source::COUNT];

macro_rules! layer {
    ($kit:literal, $key:literal, $n:literal) => {
        include_bytes!(concat!(
            "../../../assets/kits/",
            $kit,
            "/",
            $key,
            $n,
            ".flac"
        ))
    };
}
macro_rules! files {
    ($kit:literal: $($key:literal)*) => {
        [$([
            layer!($kit, $key, "1"),
            layer!($kit, $key, "2"),
            layer!($kit, $key, "3"),
            layer!($kit, $key, "4"),
            layer!($kit, $key, "5"),
        ]),*]
    };
}

/// Порядок инструментов тот же, что в [`Source::KEYS`].
static ZEPPELIN: Files = files!("zeppelin": "K" "S" "T" "F" "H" "O" "C" "D" "R");
static PEARL: Files = files!("pearl": "K" "S" "T" "F" "H" "O" "C" "D" "R");

impl Kits {
    /// Распаковывает обе установки и переводит их на частоту выхода.
    pub fn load(rate: SampleRate) -> Result<Self, KitError> {
        let zeppelin = include_str!("../../../assets/kits/zeppelin/kit.json");
        let pearl = include_str!("../../../assets/kits/pearl/kit.json");
        std::thread::scope(|scope| {
            let other = scope.spawn(|| load_kit(pearl, &PEARL, rate));
            let first = load_kit(zeppelin, &ZEPPELIN, rate)?;
            let second = other.join().map_err(|_| KitError::Sound {
                file: "pearl".into(),
                problem: "unpacking failed".into(),
            })??;
            Ok(Self {
                rate,
                kits: Arc::new([first, second]),
            })
        })
    }

    /// Частота, для которой пересчитаны звуки.
    pub fn rate(&self) -> SampleRate {
        self.rate
    }

    pub(crate) fn get(&self, name: KitName) -> &Kit {
        &self.kits[name as usize]
    }
}

fn load_kit(description: &str, files: &Files, rate: SampleRate) -> Result<Kit, KitError> {
    let description: Description =
        serde_json::from_str(description).map_err(KitError::Description)?;
    let layers = Source::KEYS
        .iter()
        .zip(files)
        .map(|(key, files)| {
            let known = description.layers_soft_to_loud.get(*key);
            let load = |n: usize| {
                let layer = known
                    .and_then(|l| l.get(n))
                    .ok_or_else(|| KitError::Sound {
                        file: format!("{key}{}", n + 1),
                        problem: "not in the description".into(),
                    })?;
                let failed = |problem: String| KitError::Sound {
                    file: layer.file.clone(),
                    problem,
                };
                let sound = decode(files[n]).map_err(|e| failed(e.to_string()))?;
                let mut data = resample(sound, f64::from(description.sample_rate), rate.hz())
                    .map_err(failed)?;
                data.iter_mut().for_each(|x| *x *= LEVEL / layer.peak);
                Ok(Sample { data })
            };
            Ok([load(0)?, load(1)?, load(2)?, load(3)?, load(4)?])
        })
        .collect::<Result<Vec<_>, KitError>>()?;
    Ok(Kit { layers })
}

fn decode(bytes: &[u8]) -> Result<Vec<f32>, claxon::Error> {
    let mut reader = claxon::FlacReader::new(bytes)?;
    let full = 2_f32.powi(reader.streaminfo().bits_per_sample as i32 - 1);
    reader.samples().map(|s| Ok(s? as f32 / full)).collect()
}

/// Передискретизация целого звука с фильтром от наложения частот.
fn resample(sound: Vec<f32>, from: f64, to: f64) -> Result<Vec<f32>, String> {
    if from == to {
        return Ok(sound);
    }
    let parameters = SincInterpolationParameters {
        sinc_len: 64,
        f_cutoff: None,
        oversampling_factor: 256,
        interpolation: SincInterpolationType::Linear,
        window: WindowFunction::BlackmanHarris2,
    };
    let mut resampler =
        Async::<f32>::new_sinc(to / from, 1.0, &parameters, 1024, 1, FixedAsync::Input)
            .map_err(|e| e.to_string())?;
    let mut out = vec![0.0; resampler.process_all_needed_output_len(sound.len())];
    let frames = out.len();
    let input = InterleavedSlice::new(&sound, 1, sound.len()).map_err(|e| e.to_string())?;
    let mut output = InterleavedSlice::new_mut(&mut out, 1, frames).map_err(|e| e.to_string())?;
    let (_, written) = resampler
        .process_all_into_buffer(&input, &mut output, sound.len(), None)
        .map_err(|e| e.to_string())?;
    out.truncate(written);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Энергия ниже 10 кГц, приведённая ко времени.
    fn audible(sound: &[f32], hz: f64) -> f64 {
        let mut planner = realfft::RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(sound.len().next_power_of_two());
        let mut input = fft.make_input_vec();
        input[..sound.len()].copy_from_slice(sound);
        let mut bins = fft.make_output_vec();
        fft.process(&mut input, &mut bins).unwrap();
        let top = (10_000.0 / hz * input.len() as f64) as usize;
        let sum: f64 = bins[..top].iter().map(|c| f64::from(c.norm_sqr())).sum();
        sum / input.len() as f64 / hz
    }

    fn description_peak(name: KitName, source: usize, file: &[u8]) -> f32 {
        let (text, files) = match name {
            KitName::Zeppelin => (
                include_str!("../../../assets/kits/zeppelin/kit.json"),
                &ZEPPELIN,
            ),
            KitName::Pearl => (include_str!("../../../assets/kits/pearl/kit.json"), &PEARL),
        };
        let layer = files[source]
            .iter()
            .position(|f| std::ptr::eq(*f, file))
            .unwrap();
        let description: Description = serde_json::from_str(text).unwrap();
        description.layers_soft_to_loud[Source::KEYS[source]][layer].peak
    }

    #[test]
    fn both_kits_load_at_every_rate() {
        for hz in [44_100, 48_000, 96_000] {
            let rate = SampleRate::new(hz).unwrap();
            let kits = Kits::load(rate).unwrap();
            for name in KitName::ALL {
                let files = match name {
                    KitName::Zeppelin => &ZEPPELIN,
                    KitName::Pearl => &PEARL,
                };
                for (source, files) in files.iter().enumerate() {
                    for (sample, file) in kits.get(name).layers[source].iter().zip(files) {
                        let peak = sample.data.iter().fold(0.0_f32, |a, x| a.max(x.abs()));
                        if hz == 44_100 {
                            assert!((peak - LEVEL).abs() < 0.005, "{name:?} {source}: {peak}");
                        }
                        // Пересчёт срезает только неслышимый верх
                        let loud = audible(&sample.data, rate.hz());
                        let original = audible(&decode(file).unwrap(), 44_100.0);
                        let scale = f64::from(description_peak(name, source, file));
                        let ratio = loud / original * (scale / f64::from(LEVEL)).powi(2);
                        assert!((ratio - 1.0).abs() < 0.02, "{name:?} {source}: {ratio}");
                        let seconds = sample.data.len() as f64 / rate.hz();
                        let original = decode(file).unwrap().len() as f64 / 44_100.0;
                        assert!((seconds - original).abs() < 0.001, "{seconds} {original}");
                    }
                }
            }
        }
    }
}
