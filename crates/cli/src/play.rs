//! `zd play`: сыграть круг партии на устройстве или в файл.

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use zd_audio::devices::output_rate;
use zd_audio::ears::Ears;
use zd_audio::live::{Devices, Live};
use zd_audio::player::Demo;
use zd_audio::sound::{Device, Sound};
use zd_audio::tape::write_stereo;
use zd_core::session::Config;
use zd_core::song::{Cycle, Song};
use zd_core::time::{Bpm, SampleRate, Seconds};
use zd_sampler::{KitName, Kits, Sampler, volume_gain};

use crate::devices::pick;

/// Сколько дать отзвучать тарелкам.
const TAIL: Seconds = Seconds(3.0);

#[derive(Clone, PartialEq, Debug)]
pub struct Options {
    /// Номер круга в форме, с единицы.
    pub cycle: usize,
    pub bpm: f64,
    pub kit: KitName,
    pub volume: f32,
    pub output: Option<usize>,
    /// Записать сюда, а не играть.
    pub wav: Option<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            cycle: 1,
            bpm: 83.0,
            kit: KitName::default(),
            volume: 80.0,
            output: None,
            wav: None,
        }
    }
}

pub fn run(options: &Options) -> Result<(), String> {
    let song = Song::built_in().map_err(|e| e.to_string())?;
    let score = song.score();
    let count = score.cycles().len();
    let cycle = options.cycle.checked_sub(1).and_then(|c| score.get(c));
    let cycle = cycle.ok_or_else(|| format!("кругов {count}, нет круга {}", options.cycle))?;
    println!(
        "Круг {} из {count}: {}, круг {} части, темп {}, ударов {}",
        options.cycle,
        song.sections()[cycle.section].name,
        cycle.index + 1,
        options.bpm,
        cycle.events.len()
    );
    match &options.wav {
        Some(path) => write(options, cycle, path),
        None => play(options, score.clone()),
    }
}

/// Рисует круг в память и пишет файл.
fn write(options: &Options, cycle: &Cycle, path: &Path) -> Result<(), String> {
    let rate = SampleRate::new(48_000).ok_or("частота 48 кГц не подходит")?;
    let sound = draw(options, cycle, rate)?;
    let failed = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut file = BufWriter::new(File::create(path).map_err(failed)?);
    write_stereo(&mut file, rate, &sound).map_err(failed)?;
    let peak = sound.iter().flatten().fold(0.0_f32, |a, x| a.max(x.abs()));
    println!(
        "{}: {:.1} с, пик {:.1} дБFS",
        path.display(),
        sound.len() as f64 / rate.hz(),
        20.0 * peak.log10()
    );
    Ok(())
}

fn draw(options: &Options, cycle: &Cycle, rate: SampleRate) -> Result<Vec<[f32; 2]>, String> {
    let kits = Kits::load(rate).map_err(|e| e.to_string())?;
    let mut sampler = Sampler::new(kits, options.kit, volume_gain(options.volume), 1);
    let bpm = Bpm(options.bpm);
    let start = sampler.latency();
    for event in &cycle.events {
        let at = bpm.duration_of(event.at.0).0 * rate.hz();
        sampler.hit(event.instrument, event.velocity, start + at.round() as u64);
    }
    let length = bpm.duration_of(16.0).0 + TAIL.0;
    // Удар можно назначить только на `latency` вперёд, поэтому эту тишину отрезаем
    let mut sound = vec![[0.0; 2]; start as usize + (length * rate.hz()) as usize];
    sampler.render(0, &mut sound);
    sound.drain(..start as usize);
    Ok(sound)
}

fn play(options: &Options, score: zd_core::song::Score) -> Result<(), String> {
    let text = |e: zd_audio::sound::SoundError| e.to_string();
    let devices = Devices {
        input: None,
        output: pick(Device::Output, options.output)?,
        direct: false,
    };
    let rate = output_rate(devices.output.as_deref()).map_err(text)?;
    let kits = Kits::load(rate).map_err(|e| e.to_string())?;
    let sampler = Sampler::new(kits, options.kit, volume_gain(options.volume), 1);
    let mut sound = Live::open_output(&devices, sampler, rate).map_err(text)?;
    let ears = Ears::new(&sound).map_err(text)?;
    let start = options.cycle - 1;
    let config = Config {
        score,
        start,
        bpm: Bpm(options.bpm),
        delay: Seconds(0.0),
        bleed: false,
        repeat: false,
        metronome: None,
        silent: false,
    };
    let mut demo = Demo::new(&mut sound, ears, config);
    let mut ended = None;
    loop {
        (demo, _) = demo.step(&mut sound).map_err(text)?;
        let now = sound.now();
        if demo.view(now).is_some_and(|v| v.cycle != start) || demo.is_over(now) {
            // Первые удары следующего круга уже отданы карте, поэтому глушим сразу
            let ended = *ended.get_or_insert_with(|| {
                sound.send(zd_audio::sound::Command::Silence);
                now
            });
            if (now - ended).0 > 0.2 {
                break;
            }
        }
        sound.wait();
    }
    println!("Пропусков выхода: {}", demo.health().output_gaps);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawn_cycle_starts_at_once_and_is_not_too_loud() {
        let score = Song::built_in().unwrap().score();
        let rate = SampleRate::new(48_000).unwrap();
        for number in [5, 9] {
            let options = Options {
                cycle: number,
                ..Options::default()
            };
            let sound = draw(&options, &score.cycles()[number - 1], rate).unwrap();
            let start = sound.iter().position(|x| x[0].abs() > 1e-4).unwrap();
            assert!(start < 480, "{start}");
            let peak = sound.iter().flatten().fold(0.0_f32, |a, x| a.max(x.abs()));
            assert!((0.3..=0.8913).contains(&peak), "{peak}");
        }
    }
}
