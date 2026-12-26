//! Сводит микрофон и копию выхода к одним часам.

use zd_core::time::{Instant, SampleRate, Seconds};

use crate::reference::Reference;
use crate::sound::{Heard, Sound, SoundError};
use crate::timeline::{DeviceClock, Observed, Stream};

/// Сколько ждём копию выхода для блока, который уже пришёл. Дольше: выход встал, там тишина.
const PATIENCE: f64 = 0.06;

/// Одновременные отсчёты микрофона и копии выхода.
#[derive(Clone, PartialEq, Debug)]
pub struct Aligned {
    pub mic: Vec<f32>,
    pub reference: Vec<f32>,
    /// Время сразу за последним отсчётом.
    pub end: Instant,
    /// Самый громкий отсчёт входа.
    pub peak: f32,
}

/// Сбои и часы. Ничего не прячем: это видно в окне и в логе.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Health {
    /// Сколько раз терялся звук микрофона.
    pub input_gaps: u32,
    pub lost: Seconds,
    /// Сколько раз карте было нечего играть.
    pub output_gaps: u32,
    /// Сколько раз часы пришлось запускать заново.
    pub restarts: u32,
    /// Насколько выход спешит относительно микрофона, миллионные доли.
    pub drift_ppm: f64,
    /// Разброс отметок времени микрофона и выхода.
    pub input_jitter: Seconds,
    pub output_jitter: Seconds,
}

struct Block {
    mic: Vec<f32>,
    /// Номер первого отсчёта вместе с заполненными пропусками.
    first: u64,
    peak: f32,
}

pub struct Ears {
    mic: DeviceClock,
    output: DeviceClock,
    mic_rate: SampleRate,
    lead: Seconds,
    reference: Reference,
    /// Сколько отсчётов микрофона уже принято вместе с заполненными пропусками.
    taken: u64,
    pending: Option<Block>,
    copy: Vec<f32>,
    health: Health,
}

impl Ears {
    pub fn new(sound: &impl Sound) -> Result<Self, SoundError> {
        let (mic_rate, output_rate) = (sound.mic_rate(), sound.output_rate());
        let reference =
            Reference::new(output_rate, mic_rate).ok_or_else(|| SoundError::Failed {
                doing: "resampling",
                reason: format!("{} → {} Hz", output_rate.hz(), mic_rate.hz()),
            })?;
        Ok(Self {
            mic: DeviceClock::new(Stream::Input, mic_rate),
            output: DeviceClock::new(Stream::Output, output_rate),
            mic_rate,
            lead: sound.output_lead(),
            reference,
            taken: 0,
            pending: None,
            copy: Vec::new(),
            health: Health::default(),
        })
    }

    /// Выход заработал, и время его отсчётов известно.
    pub fn output_is_running(&self) -> bool {
        self.output.is_running()
    }

    /// Какой отсчёт выхода отдаётся карте в этот момент.
    pub fn output_at(&self, at: Instant) -> Option<u64> {
        let sample = self.output.sample_at(at)?;
        Some(sample.max(0.0).round() as u64)
    }

    pub fn health(&self) -> Health {
        Health {
            drift_ppm: self.output.ppm() - self.mic.ppm(),
            input_jitter: self.mic.spread(),
            output_jitter: self.output.spread(),
            ..self.health
        }
    }

    /// Следующий блок обеих дорожек. `None`: пока не готов.
    pub fn next(&mut self, sound: &mut impl Sound) -> Result<Option<Aligned>, SoundError> {
        self.collect_output(sound)?;
        let block = match self.pending.take() {
            Some(block) => block,
            None => {
                let mut mic = Vec::new();
                let Some(heard) = sound.hear(&mut mic)? else {
                    return Ok(None);
                };
                let Some(block) = self.admit(mic, heard) else {
                    return Ok(None);
                };
                block
            }
        };
        let len = block.mic.len();
        let Some(end) = self.mic.time_of((block.first + len as u64) as f64) else {
            return Ok(None);
        };
        let place = |sample: f64| {
            let at = self.mic.time_of(block.first as f64 + sample)?;
            self.output.sample_at(at)
        };
        let mut reference = vec![0.0; len];
        // Последний отсчёт блока и тот, что перед первым
        if let (Some(from), Some(to)) = (place(-1.0), place(len as f64 - 1.0)) {
            let late = self.reference.written() < Reference::needed(to);
            if late && (sound.now() - end).0 < PATIENCE {
                self.pending = Some(block);
                return Ok(None);
            }
            self.reference
                .read(to, (to - from) / len as f64, &mut reference);
        }
        Ok(Some(Aligned {
            mic: block.mic,
            reference,
            end,
            peak: block.peak,
        }))
    }

    fn collect_output(&mut self, sound: &mut impl Sound) -> Result<(), SoundError> {
        self.copy.clear();
        while let Some(played) = sound.played(&mut self.copy)? {
            self.reference.push(self.copy.drain(..));
            self.health.output_gaps += u32::from(played.starved);
            if let Some((sample, at)) = played.position
                && self.output.observe(sample, at - self.lead, played.starved)
                    == Observed::Restarted
            {
                self.health.restarts += 1;
            }
        }
        Ok(())
    }

    /// Ставит блок на его место во времени. Потерянное заполняется тишиной и считается.
    fn admit(&mut self, mut mic: Vec<f32>, heard: Heard) -> Option<Block> {
        let first = self.taken;
        if let Some(at) = heard.at {
            match self.mic.observe(self.taken, at, heard.gap) {
                Observed::Steady | Observed::Suspicious => {}
                Observed::Lost(lost) => {
                    mic.splice(0..0, std::iter::repeat_n(0.0, lost as usize));
                    self.health.input_gaps += 1;
                    self.health.lost.0 += lost as f64 / self.mic_rate.hz();
                }
                Observed::Restarted => {
                    self.health.input_gaps += 1;
                    self.health.restarts += 1;
                }
            }
        }
        // Пока время неизвестно, поставить блок некуда
        if !self.mic.is_running() || mic.is_empty() {
            return None;
        }
        self.taken += mic.len() as u64;
        Some(Block {
            mic,
            first,
            peak: heard.peak,
        })
    }
}
