//! `zd`: проверка барабанщика без окна.

mod devices;
#[cfg(test)]
mod engine;
mod guitar;
mod play;
mod recording;
mod replay;
mod simulate;
mod soundcheck;

use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::process::ExitCode;

use zd_core::time::Seconds;
use zd_sampler::KitName;

/// В отладке потоки звука проверяются: выделят память, программа остановится.
#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

const USAGE: &str = "\
Проверка барабанщика без окна.

  zd replay <запись.flac> [--truth <разметка.json>]
      Прогоняет запись через анализ, трекер и сессию. С разметкой считает точность ударов.
      Микрофон берётся из первого канала.
  zd simulate [--bpm 92] [--cycles 8] [--metronome 92] [--trial 1] [--leak 1.0] [--delay 0.2] [--ppm 50]
      Вся программа в смоделированной комнате: барабаны слышны в микрофоне, у входа и выхода
      разные часы. leak: громкость барабанов в микрофоне, delay: задержка в секундах,
      ppm: насколько выход спешит относительно входа, trial: барабаны молчат, проверяется слух.
  zd devices
      Входы и выходы Windows, их частоты и поддержка RAW. Ничего не открывает.
  zd soundcheck [--input 1] [--output 2] [--volume 80] [--shared 1]
      Пять раз свистит и меряет задержку. Включает микрофон и звук.
  zd play [--cycle 8] [--bpm 83] [--kit zeppelin|pearl] [--volume 80] [--output 2] [--wav <файл>]
      Играет круг партии. С --wav пишет его в файл и звук не включает.";

#[derive(Debug, PartialEq)]
enum Command {
    Help,
    Replay {
        recording: PathBuf,
        truth: Option<PathBuf>,
    },
    Simulate(simulate::Options),
    Devices,
    Soundcheck(soundcheck::Options),
    Play(play::Options),
}

fn parse(args: &[String]) -> Result<Command, String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] | ["help" | "--help" | "-h"] => Ok(Command::Help),
        ["replay", recording] if !recording.starts_with("--") => Ok(Command::Replay {
            recording: recording.into(),
            truth: None,
        }),
        ["replay", recording, "--truth", truth] | ["replay", "--truth", truth, recording] => {
            Ok(Command::Replay {
                recording: recording.into(),
                truth: Some(truth.into()),
            })
        }
        ["replay", ..] => Err("replay: нужна одна запись и, если есть, --truth с разметкой".into()),
        ["simulate", rest @ ..] => simulation(rest).map(Command::Simulate),
        ["devices"] => Ok(Command::Devices),
        ["soundcheck", rest @ ..] => check(rest).map(Command::Soundcheck),
        ["play", rest @ ..] => playing(rest).map(Command::Play),
        [other, ..] => Err(format!("нет такой команды: {other}")),
    }
}

/// Параметр и его значение.
#[derive(Clone, Copy)]
struct Given<'a> {
    name: &'a str,
    value: &'a str,
}

impl Given<'_> {
    fn number(self, range: RangeInclusive<f64>) -> Result<f64, String> {
        let Self { name, value } = self;
        let number = value.parse().ok().filter(|x| range.contains(x));
        let (from, to) = (range.start(), range.end());
        number.ok_or_else(|| format!("{name} {value}: нужно число от {from} до {to}"))
    }

    /// Номер из списка, с единицы.
    fn ordinal(self) -> Result<usize, String> {
        let Self { name, value } = self;
        let number = value.parse().ok().filter(|&x| x > 0);
        number.ok_or_else(|| format!("{name} {value}: нужен номер, начиная с 1"))
    }

    fn unknown<T>(self) -> Result<T, String> {
        Err(format!("нет такого параметра: {}", self.name))
    }
}

fn given<'a>(args: &[&'a str]) -> Result<Vec<Given<'a>>, String> {
    let (pairs, rest) = args.as_chunks::<2>();
    match rest {
        [] => Ok(pairs
            .iter()
            .map(|&[name, value]| Given { name, value })
            .collect()),
        [name, ..] => Err(format!("после {name} нужно значение")),
    }
}

fn simulation(args: &[&str]) -> Result<simulate::Options, String> {
    given(args)?
        .into_iter()
        .try_fold(simulate::Options::default(), |mut options, given| {
            match given.name {
                "--bpm" => options.bpm = given.number(40.0..=200.0)?,
                "--cycles" => options.cycles = given.number(1.0..=26.0)? as usize,
                "--trial" => options.trial = given.number(0.0..=1.0)? > 0.0,
                "--metronome" => options.metronome = Some(given.number(52.0..=150.0)?),
                "--leak" => options.room.leak = given.number(0.0..=10.0)? as f32,
                "--delay" => options.room.delay = Seconds(given.number(0.02..=0.65)?),
                "--ppm" => options.room.ppm = given.number(-1000.0..=1000.0)?,
                _ => return given.unknown(),
            }
            Ok(options)
        })
}

fn check(args: &[&str]) -> Result<soundcheck::Options, String> {
    given(args)?
        .into_iter()
        .try_fold(soundcheck::Options::default(), |mut options, given| {
            match given.name {
                "--input" => options.input = Some(given.ordinal()?),
                "--output" => options.output = Some(given.ordinal()?),
                "--volume" => options.volume = Some(given.number(0.0..=100.0)? as f32),
                "--shared" => options.shared = given.number(0.0..=1.0)? > 0.5,
                _ => return given.unknown(),
            }
            Ok(options)
        })
}

fn playing(args: &[&str]) -> Result<play::Options, String> {
    given(args)?
        .into_iter()
        .try_fold(play::Options::default(), |mut options, given| {
            match given.name {
                "--cycle" => options.cycle = given.ordinal()?,
                "--bpm" => options.bpm = given.number(52.0..=150.0)?,
                "--kit" => {
                    options.kit = match given.value {
                        "zeppelin" => KitName::Zeppelin,
                        "pearl" => KitName::Pearl,
                        other => return Err(format!("нет такой установки: {other}")),
                    }
                }
                "--volume" => options.volume = given.number(0.0..=100.0)? as f32,
                "--output" => options.output = Some(given.ordinal()?),
                "--wav" => options.wav = Some(given.value.into()),
                _ => return given.unknown(),
            }
            Ok(options)
        })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let done = match parse(&args) {
        Ok(Command::Help) => {
            println!("{USAGE}");
            Ok(())
        }
        Ok(Command::Replay { recording, truth }) => replay::run(&recording, truth.as_deref()),
        Ok(Command::Simulate(options)) => simulate::run(&options),
        Ok(Command::Devices) => devices::run(),
        Ok(Command::Soundcheck(options)) => soundcheck::run(&options),
        Ok(Command::Play(options)) => play::run(&options),
        Err(problem) => {
            eprintln!("{problem}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> Result<Command, String> {
        parse(
            &line
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn understands_replay() {
        let with = |truth: Option<&str>| {
            Ok(Command::Replay {
                recording: "a.flac".into(),
                truth: truth.map(PathBuf::from),
            })
        };
        assert_eq!(parsed("replay a.flac"), with(None));
        assert_eq!(parsed("replay a.flac --truth t.json"), with(Some("t.json")));
        assert_eq!(parsed("replay --truth t.json a.flac"), with(Some("t.json")));
        assert_eq!(parsed(""), Ok(Command::Help));
    }

    #[test]
    fn understands_options() {
        let Ok(Command::Simulate(s)) = parsed("simulate --bpm 92 --leak 1.5 --delay 0.2 --ppm -50")
        else {
            panic!("simulate");
        };
        assert_eq!((s.bpm, s.room.leak, s.room.ppm), (92.0, 1.5, -50.0));
        let play = play::Options {
            cycle: 8,
            kit: KitName::Pearl,
            wav: Some("a.wav".into()),
            ..play::Options::default()
        };
        assert_eq!(
            parsed("play --cycle 8 --kit pearl --wav a.wav"),
            Ok(Command::Play(play))
        );
        let soundcheck = soundcheck::Options {
            input: Some(2),
            ..soundcheck::Options::default()
        };
        assert_eq!(
            parsed("soundcheck --input 2"),
            Ok(Command::Soundcheck(soundcheck))
        );
        assert_eq!(parsed("devices"), Ok(Command::Devices));
    }

    #[test]
    fn refuses_the_rest() {
        for line in [
            "replay",
            "replay --truth",
            "replay a.flac --truth",
            "replay a b",
            "sing",
            "simulate --bpm",
            "simulate --bpm быстро",
            "simulate --delay 5",
            "soundcheck --input 0",
            "play --cycle 0",
            "play --kit трещотка",
            "play --громче 5",
        ] {
            assert!(parsed(line).is_err(), "{line}");
        }
    }
}
