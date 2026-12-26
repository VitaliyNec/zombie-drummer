//! Звук как набор операций. Реализаций две: Windows и смоделированная комната.

use std::fmt;

use crate::effects::Processing;
use zd_core::song::Instrument;
use zd_core::time::{Instant, SampleRate, Seconds};
use zd_sampler::KitName;

/// Команда ударной установке. Номера отсчётов считаются от запуска выхода.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    Hit {
        instrument: Instrument,
        velocity: f32,
        at: u64,
    },
    /// Щелчок метронома.
    Click {
        at: u64,
        accent: bool,
    },
    /// Свист саундчека.
    Sweep {
        at: u64,
    },
    Silence,
    /// Усиление из [`zd_sampler::volume_gain`].
    Volume(f32),
    BassVolume(f32),
    Bass {
        at: u64,
        note: zd_core::bass::Note,
    },
    Mono(bool),
    Kit(KitName),
}

/// Что известно о пришедшем блоке микрофона.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Heard {
    /// Время первого отсчёта. `None`, если устройство не смогло его назвать.
    pub at: Option<Instant>,
    /// Устройство сообщило, что перед блоком что-то потерялось.
    pub gap: bool,
    /// Самый громкий отсчёт среди каналов до сложения.
    pub peak: f32,
}

/// Что известно об отданном на выход блоке.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Played {
    /// Какой отсчёт и когда прозвучал. `None`, пока выход не разогнался.
    pub position: Option<(u64, Instant)>,
    /// Карта успела доиграть всё раньше, чем пришёл этот блок.
    pub starved: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub enum SoundError {
    /// Устройство отключили, сменили его частоту или компьютер спал.
    Lost { device: Device },
    /// Устройство занято другой программой.
    Busy { device: Device },
    /// Windows запретила доступ к микрофону.
    Forbidden,
    /// Нет ни одного подходящего устройства.
    Missing { device: Device },
    /// Остальное: что делали и что ответила Windows.
    Failed { doing: &'static str, reason: String },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Device {
    Input,
    Output,
}

impl fmt::Display for SoundError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Lost {
                device: Device::Input,
            } => "The input is gone. Check the cable or choose another input.",
            Self::Lost {
                device: Device::Output,
            } => "The output is gone. Check the headphones or choose another output.",
            Self::Busy {
                device: Device::Input,
            } => "Another program is using the input. Close it and try again.",
            Self::Busy {
                device: Device::Output,
            } => "Another program is using the output. Close it and try again.",
            Self::Forbidden => {
                "Windows blocks the microphone. Allow it: Settings → Privacy → Microphone, “Let \
                 desktop apps access your microphone”."
            }
            Self::Missing {
                device: Device::Input,
            } => "No microphone or audio interface found.",
            Self::Missing {
                device: Device::Output,
            } => "No headphones or speakers found.",
            Self::Failed { doing, reason } => {
                return write!(f, "Could not turn the sound on ({doing}): {reason}");
            }
        };
        f.write_str(text)
    }
}

impl std::error::Error for SoundError {}

/// Вход и выход, которые уже работают.
pub trait Sound {
    /// Текущее время на шкале QPC.
    fn now(&self) -> Instant;
    fn mic_rate(&self) -> SampleRate;
    fn output_rate(&self) -> SampleRate;
    /// На сколько раньше звучания отсчёт отдаётся карте.
    fn output_lead(&self) -> Seconds;
    /// Следующий блок микрофона дописывается в `samples`. `None`: ещё не пришёл.
    fn hear(&mut self, samples: &mut Vec<f32>) -> Result<Option<Heard>, SoundError>;
    /// Копия следующего отданного на выход блока, моно, дописывается в `copy`.
    fn played(&mut self, copy: &mut Vec<f32>) -> Result<Option<Played>, SoundError>;
    fn send(&mut self, command: Command);
    /// Что известно об обработке звука микрофона.
    fn processing(&self) -> Processing {
        Processing {
            raw: true,
            ..Processing::default()
        }
    }
    /// Сколько отсчётов потеряно, потому что программа не успевала их забрать.
    fn dropped(&self) -> u64 {
        0
    }
    /// Ждёт немного, пока придёт что-нибудь новое.
    fn wait(&mut self);
}
