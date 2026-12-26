//! Движок в смоделированной комнате: запуск, остановка, пропавшее устройство, запись.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant as Real};

use zd_audio::engine::{Delay, Engine, Event, Request, Setup, Stage, Studio};
use zd_audio::live::Devices;
use zd_audio::simulated::{Room, SimulatedSound};
use zd_audio::sound::{Device, SoundError};
use zd_core::chords::Tuning;
use zd_core::performer::{Choice, Order};
use zd_core::session::Phase;
use zd_core::song::Song;
use zd_core::time::{Bpm, SampleRate, Seconds};
use zd_sampler::{KitName, Kits, Sampler, volume_gain};

use crate::guitar;
use crate::simulate;

const LOST: SoundError = SoundError::Lost {
    device: Device::Input,
};

/// Что случится при очередном открытии устройств.
#[derive(Clone)]
enum Opening {
    /// Столько кругов гитары, потом микрофон пропадёт.
    Guitar(usize),
    Silence,
    Fails(SoundError),
}

struct Simulation {
    kits: Kits,
    room: Room,
    openings: std::vec::IntoIter<Opening>,
    /// С какого круга просили начать при каждом открытии.
    starts: Arc<Mutex<Vec<usize>>>,
}

impl Studio for Simulation {
    type Sound = SimulatedSound;

    fn open(&mut self, setup: &Setup, with_input: bool) -> Result<SimulatedSound, SoundError> {
        self.starts.lock().unwrap().push(setup.choice.start);
        let rate = self.kits.rate();
        let mut mic = Vec::new();
        if with_input {
            mic.resize((4.0 * rate.hz()) as usize, 0.0);
            match self.openings.next().unwrap_or(Opening::Silence) {
                Opening::Guitar(cycles) => mic.extend(guitar::play(rate, 92.0, cycles, 0).audio),
                Opening::Silence => mic.resize(30 * rate.hz() as usize, 0.0),
                Opening::Fails(error) => return Err(error),
            }
        }
        let sampler = Sampler::new(self.kits.clone(), setup.kit, setup.volume, 1);
        let room = self.room.clone();
        Ok(SimulatedSound::new(mic, rate, rate, sampler, room))
    }
}

struct Bench {
    engine: Engine,
    starts: Arc<Mutex<Vec<usize>>>,
}

impl Bench {
    fn new(leak: f32, openings: Vec<Opening>) -> Self {
        let starts = Arc::new(Mutex::new(Vec::new()));
        let studio = Simulation {
            kits: Kits::load(SampleRate::new(48_000).unwrap()).unwrap(),
            room: Room {
                leak,
                ..simulate::Options::default().room
            },
            openings: openings.into_iter(),
            starts: Arc::clone(&starts),
        };
        Self {
            engine: Engine::start(studio, || {}).unwrap(),
            starts,
        }
    }

    /// Ждёт, пока `ready` не ответит.
    fn until<T>(&self, what: &str, mut ready: impl FnMut(&Engine) -> Option<T>) -> T {
        let started = Real::now();
        loop {
            if let Some(answer) = ready(&self.engine) {
                return answer;
            }
            let stage = self.engine.snapshot().stage;
            assert!(!self.engine.is_dead(), "движок упал: {what}");
            assert!(
                started.elapsed().as_secs() < 40,
                "не дождался: {what}, {stage:?}"
            );
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// Следующее событие. Найденная задержка приходит при каждом запуске, она не в счёт.
    fn event(&self) -> Event {
        self.until("событие", |e| {
            std::iter::from_fn(|| e.next_event()).find(|e| !matches!(e, Event::Found(_)))
        })
    }

    fn idle(&self) {
        self.until("остановка", |e| {
            (e.snapshot().stage == Stage::Idle).then_some(())
        });
    }
}

fn setup(start: usize) -> Setup {
    Setup {
        devices: Devices::default(),
        choice: Choice {
            score: Song::built_in().unwrap().score(),
            tuning: Tuning::default(),
            start,
            bpm: Bpm(83.0),
            repeat: false,
            nudge: Seconds(0.0),
            metronome: None,
            trial: false,
        },
        kit: KitName::Zeppelin,
        bass: Default::default(),
        volume: volume_gain(80.0),
        remembered: None,
        record: None,
    }
}

#[test]
fn continues_from_the_same_place_when_the_device_returns() {
    let bench = Bench::new(
        1.0,
        vec![Opening::Guitar(5), Opening::Fails(LOST), Opening::Guitar(5)],
    );
    bench.engine.send(Request::Listen(setup(1)));
    let away = bench.until("пропажа", |e| match e.snapshot().stage {
        Stage::Away(error) => Some(error),
        _ => None,
    });
    assert_eq!(away, LOST);
    bench.until("возвращение", |e| match e.snapshot().stage {
        Stage::Listening(view) => (view.phase == Phase::Playing).then_some(()),
        _ => None,
    });
    let snapshot = bench.engine.snapshot();
    let Delay::Measured(delay) = snapshot.delay else {
        panic!("{:?}", snapshot.delay);
    };
    assert!((delay.0 - 0.2).abs() < 0.003);
    bench.engine.send(Request::Stop);
    bench.idle();
    // Пять кругов со второго: пропажа застала шестой или его край
    let starts = bench.starts.lock().unwrap().clone();
    assert_eq!((starts[0], starts.len()), (1, 3));
    assert!(
        (4..=6).contains(&starts[1]) && starts[1] == starts[2],
        "{starts:?}"
    );

    // Последняя минута переживает остановку
    let path = std::env::temp_dir().join(format!("zd-{}.wav", std::process::id()));
    bench.engine.send(Request::SaveTape(path.clone()));
    let Event::Saved { length, .. } = bench.event() else {
        panic!("запись не сохранилась");
    };
    let size = std::fs::metadata(&path).unwrap().len();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(size, 44 + (length.0 * 48_000.0).round() as u64 * 4);
}

#[test]
fn stop_works_during_the_count_in_too() {
    let bench = Bench::new(1.0, vec![Opening::Silence, Opening::Guitar(5)]);
    bench.engine.send(Request::Listen(setup(0)));
    bench.until("отсчёт", |e| match e.snapshot().stage {
        Stage::Listening(view) => view.metronome?.is_counting().then_some(()),
        _ => None,
    });
    bench.engine.send(Request::Stop);
    bench.idle();
    assert_eq!(bench.engine.next_event(), None);
    bench.engine.send(Request::Listen(setup(3)));
    bench.until("игра", |e| match e.snapshot().stage {
        Stage::Listening(view) => (view.phase == Phase::Playing).then_some(()),
        _ => None,
    });
    assert_eq!(*bench.starts.lock().unwrap(), [0, 3]);
}

/// Записывается только игра: без ожидания и щелчков, в новый файл, и пропажа устройства её не губит.
#[test]
fn the_whole_play_is_recorded() {
    let folder = std::env::temp_dir().join(format!("zd-takes-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("Zombie 1.wav"), "чужой").unwrap();
    let recorded = |start| Setup {
        record: Some(folder.clone()),
        ..setup(start)
    };
    let bench = Bench::new(1.0, vec![Opening::Guitar(5), Opening::Silence]);
    bench.engine.send(Request::Listen(recorded(1)));
    let event = bench.event();
    let Event::Recorded {
        path,
        length,
        measured,
    } = event
    else {
        panic!("{event:?}");
    };
    assert!(measured && path == folder.join("Zombie 2.wav"), "{path:?}");
    // Вся гитара и то, что оставлено перед первым ударом
    let guitar = guitar::play(SampleRate::new(48_000).unwrap(), 92.0, 5, 0);
    let played = guitar.audio.len() as f64 / 48_000.0 - guitar.strums[0].0.0 + 0.4;
    assert!(
        (length.0 - played).abs() < 0.3,
        "{length:?}, а сыграно {played}"
    );
    let size = std::fs::metadata(&path).unwrap().len();
    assert_eq!(size, 44 + (length.0 * 48_000.0).round() as u64 * 4);

    // Никто не играл: сохранять нечего
    bench.engine.send(Request::Stop);
    bench.idle();
    bench.engine.send(Request::Listen(recorded(1)));
    bench.until("ожидание", |e| {
        matches!(e.snapshot().stage, Stage::Listening(_)).then_some(())
    });
    drop(bench);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_failed_start_is_explained_and_does_not_retry() {
    let bench = Bench::new(1.0, vec![Opening::Fails(SoundError::Forbidden)]);
    bench.engine.send(Request::Listen(setup(0)));
    assert_eq!(bench.event(), Event::Failed(SoundError::Forbidden));
    bench.idle();
    assert_eq!(bench.starts.lock().unwrap().len(), 1);
    bench.engine.send(Request::SaveTape("никуда.wav".into()));
    assert!(matches!(bench.event(), Event::NotSaved(_)));
}

#[test]
fn measures_the_delay_or_admits_that_it_could_not() {
    for (leak, heard) in [(1.0, true), (0.0, false)] {
        let bench = Bench::new(leak, vec![Opening::Silence]);
        bench.engine.send(Request::Measure(setup(0)));
        let Event::Measured(found) = bench.event() else {
            panic!("нет ответа");
        };
        assert_eq!(found.is_some(), heard);
        assert!(found.is_none_or(|d| (d.0 - 0.2).abs() < 0.003));
        bench.idle();
        let delay = bench.engine.snapshot().delay;
        assert_eq!(matches!(delay, Delay::Remembered(_)), heard, "{delay:?}");
    }
}

#[test]
fn headphones_without_a_measured_delay_are_not_called_measured() {
    for remembered in [None, Some(Seconds(0.12))] {
        let bench = Bench::new(0.0, vec![Opening::Guitar(3)]);
        let request = Setup {
            remembered,
            ..setup(1)
        };
        bench.engine.send(Request::Listen(request));
        bench.until("игра", |e| {
            matches!(e.snapshot().stage, Stage::Listening(_)).then_some(())
        });
        let expected = remembered.map_or(Delay::Unknown, Delay::Remembered);
        assert_eq!(bench.engine.snapshot().delay, expected);
    }
}

#[test]
fn the_demo_ends_by_itself_and_a_new_start_replaces_the_old_one() {
    let bench = Bench::new(0.0, vec![Opening::Silence]);
    let last = setup(0).choice.score.cycles().len() - 1;
    bench.engine.send(Request::Demo(setup(last)));
    assert_eq!(bench.event(), Event::DemoOver);
    bench.idle();
    bench.engine.send(Request::Demo(setup(3)));
    bench.engine.send(Request::Order(Order::Queue(9)));
    bench.until("очередь", |e| match e.snapshot().stage {
        Stage::Demo(Some(view)) => (view.cycle == 9).then_some(()),
        _ => None,
    });
    // Остановка сразу после запуска: до игры дело не доходит
    bench.engine.send(Request::Listen(setup(0)));
    bench.engine.send(Request::Stop);
    bench.idle();
    bench.engine.send(Request::Stop);
    assert_eq!(bench.engine.next_event(), None);
}
