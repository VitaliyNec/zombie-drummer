//! Обработка звука, которую Windows и драйвер включают на микрофоне: эхоподавление, шумодав,
//! автоусиление. Барабаны из колонок для неё эхо, и вместе с ними она глушит гитару.
//!
//! Выключить можно не всё. То, что осталось, показываем, а не прячем.

use wasapi::AudioClient;
use windows::Win32::Media::Audio::{
    AUDIO_EFFECT, AUDIO_EFFECT_STATE_OFF, AUDIO_EFFECT_STATE_ON, IAudioEffectsManager,
};
use windows::Win32::Media::KernelStreaming::{
    AUDIO_EFFECT_TYPE_ACOUSTIC_ECHO_CANCELLATION, AUDIO_EFFECT_TYPE_AUTOMATIC_GAIN_CONTROL,
    AUDIO_EFFECT_TYPE_CONSTANT_TONE_REMOVAL, AUDIO_EFFECT_TYPE_DEEP_NOISE_SUPPRESSION,
    AUDIO_EFFECT_TYPE_NOISE_SUPPRESSION,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::core::GUID;

/// Обработка, которая портит гитару.
const HARMFUL: [(GUID, &str); 5] = [
    (
        AUDIO_EFFECT_TYPE_ACOUSTIC_ECHO_CANCELLATION,
        "echo cancellation",
    ),
    (AUDIO_EFFECT_TYPE_NOISE_SUPPRESSION, "noise suppression"),
    (
        AUDIO_EFFECT_TYPE_DEEP_NOISE_SUPPRESSION,
        "deep noise suppression",
    ),
    (AUDIO_EFFECT_TYPE_AUTOMATIC_GAIN_CONTROL, "automatic gain"),
    (
        AUDIO_EFFECT_TYPE_CONSTANT_TONE_REMOVAL,
        "stationary tone removal",
    ),
];

/// Что стало с обработкой звука при открытии микрофона.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Processing {
    /// Микрофон открыт без обработки Windows.
    pub raw: bool,
    /// Микрофон занят только нами, движок Windows звука не касается.
    pub exclusive: bool,
    /// Почему занять его не вышло. `None`: вышло или не просили.
    pub refused: Option<String>,
    pub turned_off: Vec<&'static str>,
    pub still_on: Vec<&'static str>,
}

impl Processing {
    pub fn is_harmful(&self) -> bool {
        !(self.raw || self.exclusive) || !self.still_on.is_empty()
    }
}

/// Выключает вредную обработку у открытого, но ещё не запущенного потока микрофона.
pub(crate) fn turn_off(client: &AudioClient, raw: bool) -> Processing {
    let mut processing = Processing {
        raw,
        ..Processing::default()
    };
    // SAFETY: поток уже открыт, а клиент живёт до конца этой функции.
    let manager = unsafe {
        client
            .as_iaudioclient()
            .GetService::<IAudioEffectsManager>()
    };
    // До Windows 11 такого управления нет: тогда об обработке говорит только RAW
    let Ok(manager) = manager else {
        return processing;
    };
    for effect in list(&manager) {
        let Some((id, name)) = HARMFUL.into_iter().find(|(id, _)| *id == effect.id) else {
            continue;
        };
        if effect.state != AUDIO_EFFECT_STATE_ON {
            continue;
        }
        // SAFETY: менеджер живёт до конца функции, `id` передаётся по значению.
        let set = || unsafe { manager.SetAudioEffectState(id, AUDIO_EFFECT_STATE_OFF) };
        if effect.canSetState.as_bool() && set().is_ok() {
            processing.turned_off.push(name);
        } else {
            processing.still_on.push(name);
        }
    }
    processing
}

fn list(manager: &IAudioEffectsManager) -> Vec<AUDIO_EFFECT> {
    let (mut effects, mut count) = (std::ptr::null_mut(), 0);
    // SAFETY: Windows пишет в две локальные переменные, обе живут до конца вызова.
    let found = unsafe { manager.GetAudioEffects(&mut effects, &mut count) };
    if found.is_err() || effects.is_null() {
        return Vec::new();
    }
    // SAFETY: при успехе `effects` указывает на `count` заполненных записей, и эта память теперь
    // наша. Копируем записи и освобождаем её один раз тем способом, который требует Windows.
    unsafe {
        let copy = std::slice::from_raw_parts(effects, count as usize).to_vec();
        CoTaskMemFree(Some(effects.cast()));
        copy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_could_not_be_turned_off_is_reported() {
        let clean = Processing {
            raw: true,
            turned_off: vec!["echo cancellation"],
            ..Processing::default()
        };
        assert!(!clean.is_harmful());
        let deaf = Processing {
            still_on: vec!["echo cancellation"],
            ..clean.clone()
        };
        assert!(deaf.is_harmful());
        assert!(
            Processing {
                raw: false,
                ..clean.clone()
            }
            .is_harmful()
        );
        let alone = Processing {
            raw: false,
            exclusive: true,
            ..clean
        };
        assert!(!alone.is_harmful(), "мимо движка обработки нет");
    }
}
