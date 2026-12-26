//! Комната без комнаты: гитара из записи, барабаны возвращаются в микрофон через «колонки»,
//! у входа и выхода разные часы. Перенос `reference/tests/loop.js` на два кварца.

use std::collections::VecDeque;
use std::f64::consts::PI;

use zd_core::time::{Instant, SampleRate, Seconds};
use zd_sampler::{Convolver, Sampler};

use crate::sound::{Command, Device, Heard, Played, Sound, SoundError};

/// Отсчётов в блоке входа и выхода.
const PERIOD: usize = 480;
/// Сколько отсчётов отдано карте раньше, чем они прозвучат.
const LEAD: u64 = 480;
/// Время запуска на шкале QPC: у настоящего компьютера оно тоже не ноль.
const START: f64 = 5_000.0;
/// Через сколько после конца блока он доходит до программы.
const DELIVERY: f64 = 0.002;
/// Шаг ожидания.
const TICK: f64 = 0.002;
/// Свёртка считается такими блоками, её задержка потом вычитается.
const ECHO_BLOCK: usize = 64;

#[derive(Clone, PartialEq, Debug)]
pub struct Room {
    /// Во сколько раз громче барабаны из колонок попадают в микрофон. 0: наушники.
    pub leak: f32,
    /// От отдачи карте до микрофона.
    pub delay: Seconds,
    /// Насколько выход спешит относительно микрофона, миллионные доли.
    pub ppm: f64,
    /// Дрожание отметок времени, в обе стороны.
    pub jitter: Seconds,
    /// Номера блоков микрофона, которые не дошли до программы.
    pub lost: Vec<u64>,
    /// Сколько времени после запуска колонки молчат: Bluetooth глотает первый звук.
    pub swallowed: Seconds,
    pub seed: u32,
    /// С этого времени обработка звука глушит микрофон, пока играют барабаны.
    pub muted_from: Option<Seconds>,
}

/// Настоящие частоты и время запуска устройств.
#[derive(Clone, Copy, Debug)]
pub struct TrueClocks {
    mic_hz: f64,
    output_hz: f64,
}

impl TrueClocks {
    /// Когда прозвучал отсчёт записи.
    pub fn mic(&self, sample: f64) -> Instant {
        Instant(START + sample / self.mic_hz)
    }

    /// Когда отсчёт выхода отдан карте.
    pub fn output(&self, sample: f64) -> Instant {
        Instant(START + sample / self.output_hz)
    }
}

pub struct SimulatedSound {
    room: Room,
    clocks: TrueClocks,
    mic_rate: SampleRate,
    output_rate: SampleRate,
    guitar: Vec<f32>,
    sampler: Sampler,
    now: f64,
    rng: u32,
    /// Сколько блоков микрофона и выхода уже прошло.
    heard: u64,
    rendered: u64,
    inbox: VecDeque<(Vec<f32>, Heard)>,
    copies: VecDeque<(Vec<f32>, Played)>,
    /// Звук колонок в комнате, от запуска.
    air: Vec<f32>,
    echo: Convolver,
    low_cut: (f32, f32),
    /// Энергия барабанов в микрофоне с прошлого вопроса.
    drum_energy: f64,
    /// Во сколько раз обработка сейчас приглушила микрофон.
    muffled: f32,
    sinc: Sinc,
}

impl SimulatedSound {
    pub fn new(
        guitar: Vec<f32>,
        mic_rate: SampleRate,
        output_rate: SampleRate,
        sampler: Sampler,
        room: Room,
    ) -> Self {
        let half = room.ppm * 0.5e-6;
        Self {
            clocks: TrueClocks {
                mic_hz: mic_rate.hz() * (1.0 - half),
                output_hz: output_rate.hz() * (1.0 + half),
            },
            mic_rate,
            output_rate,
            guitar,
            sampler,
            now: START,
            rng: room.seed,
            heard: 0,
            rendered: 0,
            inbox: VecDeque::new(),
            copies: VecDeque::new(),
            air: Vec::new(),
            echo: Convolver::new(&walls(output_rate), ECHO_BLOCK),
            low_cut: (0.0, 0.0),
            drum_energy: 0.0,
            muffled: 1.0,
            sinc: Sinc::new(),
            room,
        }
    }

    pub fn clocks(&self) -> TrueClocks {
        self.clocks
    }

    /// Запись кончилась, и последний блок уже забрали.
    pub fn is_over(&self) -> bool {
        self.is_recorded() && self.inbox.is_empty()
    }

    fn is_recorded(&self) -> bool {
        self.heard as usize * PERIOD >= self.guitar.len()
    }

    /// Сколько энергии барабанов попало в микрофон с прошлого вызова.
    pub fn take_drum_energy(&mut self) -> f64 {
        std::mem::take(&mut self.drum_energy)
    }

    fn random(&mut self) -> f64 {
        self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(self.rng) / 2_f64.powi(32)
    }

    fn stamp(&mut self, at: Instant) -> Instant {
        at + Seconds((self.random() * 2.0 - 1.0) * self.room.jitter.0)
    }

    fn render(&mut self) {
        let first = self.rendered * PERIOD as u64;
        let mut out = [[0.0; 2]; PERIOD];
        self.sampler.render(first, &mut out);
        let copy: Vec<f32> = out.iter().map(|x| (x[0] + x[1]) / 2.0).collect();
        let mut air = copy.clone();
        self.echo.process(&mut air);
        let hold = (-2.0 * PI * 140.0 / self.output_rate.hz()).exp() as f32;
        for x in &mut air {
            self.low_cut = (*x, hold * (self.low_cut.1 + *x - self.low_cut.0));
            *x = self.low_cut.1;
        }
        self.air.extend(air);
        let position = first.checked_sub(LEAD).filter(|&p| p > 0);
        let at = self.clocks.output(first as f64);
        let position = position.map(|p| (p, self.stamp(at)));
        self.copies.push_back((
            copy,
            Played {
                position,
                starved: false,
            },
        ));
        self.rendered += 1;
    }

    fn capture(&mut self) {
        let block = self.heard;
        self.heard += 1;
        let first = block as usize * PERIOD;
        let mut energy = 0.0;
        let mic: Vec<f32> = (first..first + PERIOD)
            .map(|i| {
                let guitar = self.guitar.get(i).copied().unwrap_or(0.0);
                if self.room.leak == 0.0 {
                    return guitar;
                }
                let left = self.clocks.mic(i as f64) - self.room.delay;
                let place = (left.0 - START) * self.clocks.output_hz + ECHO_BLOCK as f64;
                let drums = if left.0 - START < self.room.swallowed.0 {
                    0.0
                } else {
                    self.sinc.read(&self.air, place)
                };
                // Динамик на громком звуке искажает
                let drums = (drums * 1.2).tanh() / 1.2 * self.room.leak;
                energy += f64::from(drums).powi(2);
                let muting = |from: Seconds| left.0 - START > from.0;
                if self.room.muted_from.is_some_and(muting) {
                    // Глохнет за четверть секунды, оживает быстрее
                    self.muffled = if drums.abs() > 0.003 {
                        (self.muffled * 0.9994).max(3e-4)
                    } else {
                        (self.muffled * 1.002).min(1.0)
                    };
                }
                (guitar + drums) * self.muffled
            })
            .collect();
        self.drum_energy += energy;
        let at = self.clocks.mic(first as f64);
        let at = self.stamp(at);
        if self.room.lost.contains(&block) {
            return;
        }
        let peak = mic.iter().fold(0.0_f32, |a, x| a.max(x.abs()));
        self.inbox.push_back((
            mic,
            Heard {
                at: Some(at),
                gap: false,
                peak,
            },
        ));
    }
}

impl Sound for SimulatedSound {
    fn now(&self) -> Instant {
        Instant(self.now)
    }

    fn mic_rate(&self) -> SampleRate {
        self.mic_rate
    }

    fn output_rate(&self) -> SampleRate {
        self.output_rate
    }

    fn output_lead(&self) -> Seconds {
        Seconds(LEAD as f64 / self.output_rate.hz())
    }

    fn hear(&mut self, samples: &mut Vec<f32>) -> Result<Option<Heard>, SoundError> {
        // Запись кончилась: микрофон выдернули. Без записи микрофона и не было
        if self.is_over() && !self.guitar.is_empty() {
            return Err(SoundError::Lost {
                device: Device::Input,
            });
        }
        Ok(self.inbox.pop_front().map(|(mic, heard)| {
            samples.extend(mic);
            heard
        }))
    }

    fn played(&mut self, copy: &mut Vec<f32>) -> Result<Option<Played>, SoundError> {
        Ok(self.copies.pop_front().map(|(sound, played)| {
            copy.extend(sound);
            played
        }))
    }

    fn send(&mut self, command: Command) {
        apply(&mut self.sampler, command);
    }

    fn wait(&mut self) {
        self.now += TICK;
        while self.clocks.output((self.rendered * PERIOD as u64) as f64).0 <= self.now {
            self.render();
        }
        let end = |blocks: u64| (blocks * PERIOD as u64) as f64;
        // После записи блоков нет, иначе отставший прогон не кончился бы никогда
        while !self.is_recorded() && self.clocks.mic(end(self.heard + 1)).0 + DELIVERY <= self.now {
            self.capture();
        }
    }
}

/// Команда установке. Память не выделяет: то же самое делает поток звуковой карты.
pub(crate) fn apply(sampler: &mut Sampler, command: Command) {
    match command {
        Command::Hit {
            instrument,
            velocity,
            at,
        } => sampler.hit(instrument, velocity, at),
        Command::Click { at, accent } => sampler.click(at, accent),
        Command::Sweep { at } => sampler.play_sweep(at),
        Command::Silence => sampler.silence(),
        Command::BassVolume(gain) => sampler.set_bass_volume(gain),
        Command::Bass { at, note } => sampler.bass_note(at, note),
        Command::Volume(gain) => sampler.set_volume(gain),
        Command::Mono(mono) => sampler.set_mono(mono),
        Command::Kit(kit) => sampler.set_kit(kit),
    }
}

/// Отклик комнаты из `loop.js`: прямой звук, два отражения и хвост.
fn walls(rate: SampleRate) -> Vec<f32> {
    let hz = rate.hz();
    let mut seed = 5_u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(seed) / 2_f64.powi(32)
    };
    let mut out: Vec<f32> = (0..(hz * 0.09) as usize)
        .map(|i| match i {
            0 => 1.0,
            1..60 => 0.0,
            _ => ((next() * 2.0 - 1.0) * 0.05 * (-(i as f64) / hz / 0.022).exp()) as f32,
        })
        .collect();
    out[190] += 0.35;
    out[410] -= 0.25;
    out
}

/// Чтение звука между отсчётами. Своё, а не `rubato`: иначе симуляция проверяла бы его им же.
struct Sinc {
    table: Vec<[f32; Self::TAPS]>,
}

impl Sinc {
    const TAPS: usize = 32;
    const PHASES: usize = 1024;

    fn new() -> Self {
        let half = (Self::TAPS / 2) as f64;
        let table = (0..=Self::PHASES).map(|p| {
            let phase = p as f64 / Self::PHASES as f64;
            std::array::from_fn(|k| {
                let x = k as f64 - half + 1.0 - phase;
                let sinc = if x == 0.0 {
                    1.0
                } else {
                    (PI * x).sin() / (PI * x)
                };
                (sinc * (0.5 + 0.5 * (PI * x / half).cos())) as f32
            })
        });
        Self {
            table: table.collect(),
        }
    }

    fn read(&self, sound: &[f32], place: f64) -> f32 {
        if place < 0.0 {
            return 0.0;
        }
        let whole = place as usize;
        let phase = (place - whole as f64) * Self::PHASES as f64;
        let row = phase as usize;
        let mix = (phase - row as f64) as f32;
        let first = whole as i64 - (Self::TAPS / 2) as i64 + 1;
        let (a, b) = (&self.table[row], &self.table[row + 1]);
        (0..Self::TAPS)
            .filter_map(|k| {
                let x = sound.get(usize::try_from(first + k as i64).ok()?)?;
                Some(x * (a[k] + (b[k] - a[k]) * mix))
            })
            .sum()
    }
}
