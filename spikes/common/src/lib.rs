//! Общее для пробников интерфейса: сцена и замеры. Рисование у каждого варианта своё.
use std::{fs, sync::atomic::{AtomicU32, Ordering::Relaxed}, thread, time::{Duration, Instant}};
use windows::Win32::{Foundation::FILETIME, System::{ProcessStatus::*, SystemInformation::GetSystemTimePreciseAsFileTime, Threading::{GetCurrentProcess, GetProcessTimes}}};

const WARMUP: f32 = 2.0;
const PLAY: f32 = 15.0;
const IDLE: u64 = 5;
const E: &str = "................";
pub const CHORDS: [&str; 4] = ["Em", "C", "G", "D/F#"];
pub const LANES: [&str; 6] = ["Крэш", "Хэт", "Том 1", "Том 2", "Малый", "Бочка"];
/// Припев 1: такты c1, g2, c3, c4 из song.json, строки в порядке LANES.
pub const BARS: [[&str; 6]; 4] = [
    ["X...........X...", "..o.O.o.O.o...o.", E, E, "....X.......X...", "X.x...x.X.x...x."],
    ["..............X.", "O.o.O.o.O.o.O...", E, E, "....X.......X.x.", "X.....x.X.x....."],
    ["............X...", "O.o.O.o.O.o...o.", E, E, "....X.......X...", "X.x...x.X.x...x."],
    [E, "O.o.O.o.O.......", E, E, "....X.....xx.XXX", "X.....x.X......."],
];

pub type Pt = [f32; 2];
/// Плечо, локоть, кисть, кончик палочки в долях сцены 0..1. Правая бьёт восьмые, левая вторую и четвёртую доли.
pub fn arms(beat: f32) -> [[Pt; 4]; 2] {
    let arm = |x: f32, out: f32, lift: f32| [[x, 0.25], [x + out * 0.10, 0.52], [x + out * 0.16, 0.62 - lift * 0.18], [x + out * 0.34, 0.74 - lift * 0.40]];
    use std::f32::consts::PI;
    [arm(0.42, -1.0, (PI * beat * 2.0).sin().abs()), arm(0.58, 1.0, (PI * (beat - 1.0) / 2.0).sin().abs())]
}

static DRAWN: AtomicU32 = AtomicU32::new(0);
/// Вызывать при каждом рисовании: так видно, перерисовывается ли окно в покое.
pub fn drawn() { DRAWN.fetch_add(1, Relaxed); }
pub fn scale() -> f32 { std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(1.0) }

fn ticks(t: FILETIME) -> u64 { u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime) }
/// Процессорное время процесса и его возраст, секунды.
fn cpu_and_age() -> (f64, f64) {
    let [mut born, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: псевдодескриптор текущего процесса всегда годен, функции пишут только в локальные переменные.
    let now = unsafe { let _ = GetProcessTimes(GetCurrentProcess(), &mut born, &mut end, &mut kernel, &mut user); GetSystemTimePreciseAsFileTime() };
    ((ticks(kernel) + ticks(user)) as f64 / 1e7, (ticks(now) - ticks(born)) as f64 / 1e7)
}
fn memory_mb() -> usize {
    let mut m = PROCESS_MEMORY_COUNTERS::default();
    // SAFETY: размер структуры передан верно, запись идёт только в неё.
    unsafe { let _ = K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, size_of::<PROCESS_MEMORY_COUNTERS>() as u32); }
    m.WorkingSetSize >> 20
}

pub struct Meter { name: &'static str, start: Instant, first: f64, cpu: Option<f64>, stamps: Vec<Instant>, done: bool }
impl Meter {
    pub fn new(name: &'static str) -> Self { Self { name, start: Instant::now(), first: 0.0, cpu: None, stamps: Vec::with_capacity(8192), done: false } }

    /// Доля для рисования или None, когда проигрывание кончилось и окно должно замереть.
    pub fn tick(&mut self) -> Option<f32> {
        if self.first == 0.0 { self.first = cpu_and_age().1; self.start = Instant::now(); }
        let t = self.start.elapsed().as_secs_f32();
        if t >= WARMUP && !self.done { self.cpu.get_or_insert_with(|| cpu_and_age().0); self.stamps.push(Instant::now()); }
        if t >= WARMUP + PLAY && !self.done { self.done = true; self.report(); }
        (!self.done).then_some((t * 83.0 / 60.0) % 16.0)
    }

    fn report(&self) {
        let mut gap: Vec<f64> = self.stamps.windows(2).map(|w| (w[1] - w[0]).as_secs_f64() * 1e3).collect();
        gap.sort_by(f64::total_cmp);
        let wall = (*self.stamps.last().unwrap_or(&self.start) - self.stamps[0]).as_secs_f64();
        let (cpu, at) = (cpu_and_age().0, |p: f64| gap[((gap.len() - 1) as f64 * p) as usize]);
        let head = format!("{}: первый кадр через {:.0} мс, {:.1} к/с, кадр мс: медиана {:.2}, p99 {:.2}, макс {:.2}, ЦП {:.1} % ядра, память {} МБ",
            self.name, self.first * 1e3, gap.len() as f64 / wall, at(0.5), at(0.99), at(1.0), (cpu - self.cpu.unwrap_or(cpu)) / wall * 100.0, memory_mb());
        let name = self.name;
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(1));
            let (drawn, cpu) = (DRAWN.load(Relaxed), cpu_and_age().0);
            thread::sleep(Duration::from_secs(IDLE));
            let line = format!("{head}; в покое за {IDLE} с: перерисовок {}, ЦП {:.2} %", DRAWN.load(Relaxed) - drawn, (cpu_and_age().0 - cpu) / IDLE as f64 * 100.0);
            println!("{line}");
            let _ = fs::write(format!("ui-{name}.txt"), &line);
            std::process::exit(0);
        });
    }
}
