//! `zd soundcheck`: пять саундчеков подряд на настоящих устройствах.
//!
//! Каждый раз потоки открываются заново, поэтому заодно видно, что повторный запуск ничего не
//! ломает: блоки должны идти без разрывов.

use zd_audio::devices::{is_one_headset, list, output_rate};
use zd_audio::ears::Ears;
use zd_audio::live::{Devices, Live};
use zd_audio::player::{Checked, soundcheck};
use zd_audio::sound::{Device, Sound};
use zd_core::time::Seconds;
use zd_sampler::{KitName, Kits, Sampler, volume_gain};

use crate::devices::pick;

const TIMES: usize = 5;
/// Насколько могут разойтись саундчеки подряд.
const ALLOWED_MS: f64 = 3.0;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Options {
    pub input: Option<usize>,
    pub output: Option<usize>,
    /// 0..100, как в окне программы.
    pub volume: Option<f32>,
    /// Открыть микрофон как все программы, а не только для себя.
    pub shared: bool,
}

pub fn run(options: &Options) -> Result<(), String> {
    let text = |e: zd_audio::sound::SoundError| e.to_string();
    let devices = Devices {
        input: pick(Device::Input, options.input)?,
        output: pick(Device::Output, options.output)?,
        direct: !options.shared,
    };
    warn_about_headset(&devices);
    println!("Будет {TIMES} раз свист по две секунды. Не играй и не двигай микрофон.");
    let rate = output_rate(devices.output.as_deref()).map_err(text)?;
    let kits = Kits::load(rate).map_err(|e| e.to_string())?;
    let volume = volume_gain(options.volume.unwrap_or(80.0));

    let mut delays = Vec::new();
    for n in 1..=TIMES {
        let sampler = Sampler::new(kits.clone(), KitName::Zeppelin, volume, 1);
        let mut sound = Live::open(&devices, sampler, rate).map_err(text)?;
        let mut ears = Ears::new(&sound).map_err(text)?;
        if n == 1 {
            let processing = sound.processing();
            for (what, effects) in [
                ("Выключено", &processing.turned_off),
                ("НЕ ВЫКЛЮЧАЕТСЯ", &processing.still_on),
            ] {
                if !effects.is_empty() {
                    println!("Обработка микрофона. {what}: {}", effects.join(", "));
                }
            }
            if let Some(why) = &processing.refused {
                println!("Занять микрофон только для себя не вышло: {why}");
            }
            println!(
                "Вход {} Гц, {}. Выход {} Гц, звук отдаётся за {:.1} мс",
                sound.mic_rate().hz(),
                if processing.exclusive {
                    "занят только этой программой, мимо обработки Windows"
                } else if processing.raw {
                    "без обработки Windows"
                } else {
                    "RAW НЕ РАБОТАЕТ: Windows может давить гитару"
                },
                rate.hz(),
                sound.output_lead().0 * 1000.0
            );
        }
        // Блоки обязаны стыковаться по времени: конец прошлого это начало следующего
        let (mut last, mut worst) = (None, 0.0_f64);
        let mut peak = 0.0_f32;
        let hz = sound.mic_rate().hz();
        let checked = soundcheck(&mut sound, &mut ears, |block| {
            let length = block.mic.len() as f64 / hz;
            if let Some(last) = last.replace(block.end) {
                worst = worst.max(((block.end - last).0 - length).abs());
            }
            peak = peak.max(block.peak);
            true
        })
        .map_err(text)?;
        let health = ears.health();
        let heard = match checked {
            Checked::Heard(path) => {
                delays.push(path.delay);
                format!(
                    "задержка {:.1} мс, чёткость {:.0}",
                    path.delay.0 * 1000.0,
                    path.clarity
                )
            }
            Checked::NotHeard | Checked::Interrupted => "свиста в микрофоне не слышно".into(),
        };
        println!(
            "{n}: {heard}. Часы {:+.0} ppm, разброс отметок {:.2}/{:.2} мс, стыки до {:.2} мс, \
             пропусков входа {}, выхода {}, потеряно отсчётов {}, пик входа {:.2}{}",
            health.drift_ppm,
            health.input_jitter.0 * 1000.0,
            health.output_jitter.0 * 1000.0,
            worst * 1000.0,
            health.input_gaps,
            health.output_gaps,
            sound.dropped(),
            peak,
            if peak > 0.99 {
                " ПЕРЕГРУЗКА"
            } else {
                ""
            }
        );
    }
    println!("{}", verdict(&delays));
    Ok(())
}

fn verdict(delays: &[Seconds]) -> String {
    if delays.len() < TIMES {
        return format!(
            "Свист слышен {} раз из {TIMES}. Прижми наушник к микрофону, сделай громче и повтори.",
            delays.len()
        );
    }
    let ms = delays.iter().map(|d| d.0 * 1000.0);
    let spread = ms.clone().fold(f64::MIN, f64::max) - ms.fold(f64::MAX, f64::min);
    let result = if spread <= ALLOWED_MS {
        "ПРОШЛО"
    } else {
        "НЕ ПРОШЛО"
    };
    format!("Разброс {spread:.1} мс, допустимо {ALLOWED_MS} мс: {result}")
}

/// Предупреждает, если вход и выход это одна Bluetooth-гарнитура.
pub fn warn_about_headset(devices: &Devices) {
    let find = |kind, id: &Option<String>| {
        list(kind).ok()?.into_iter().find(|d| match id {
            Some(id) => &d.id == id,
            None => d.is_default,
        })
    };
    let input = find(Device::Input, &devices.input);
    let output = find(Device::Output, &devices.output);
    if let (Some(input), Some(output)) = (input, output)
        && is_one_headset(&input, &output)
    {
        println!(
            "Микрофон и наушники: одна Bluetooth-гарнитура. Windows может перевести её в режим \
             звонка, и звук резко ухудшится. Лучше взять другой микрофон."
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdict_compares_the_extremes() {
        let delays = |ms: [f64; 5]| ms.map(|x| Seconds(x / 1000.0));
        assert!(verdict(&delays([100.0, 101.0, 102.9, 100.0, 100.5])).ends_with(": ПРОШЛО"));
        assert!(verdict(&delays([100.0, 101.0, 103.1, 100.0, 100.5])).ends_with("НЕ ПРОШЛО"));
        assert!(verdict(&delays([0.0; 5])[..3]).contains("3 раз из 5"));
    }
}
