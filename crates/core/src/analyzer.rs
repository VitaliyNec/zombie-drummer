//! Блоки звука превращаются в кадры, 100 в секунду: атака, громкость, сходство с аккордами.

use crate::chords::{Chord, Chroma, Tuning, normalize, template};
use crate::dsp::{Decimator, History, Spectrum};
use crate::echo::{Canceller, EchoPath, Tape};
use crate::time::{SampleRate, Samples, Seconds, round_half_up};

/// От удара по струнам до пика атаки. Измерено тестом JS-версии.
pub const ONSET_LAG: Seconds = Seconds(0.028);

const FRAMES_PER_SECOND: f64 = 100.0;
const ONSET_WINDOW: usize = 256;
const CHROMA_WINDOW: usize = 2048;
/// С чем сравнивается спектр: кадр два шага назад.
const FLUX_SPAN: usize = 3;
/// Громче живой вход не бывает: такое число говорит о сбое драйвера.
const SANE_LEVEL: f32 = 1e3;
/// Полоса, в которой смотрим, стоят ли тоны на месте, Гц.
const TONES: (f64, f64) = (400.0, 3000.0);
/// С каким спектром сравниваем тоны: пять сравнений аккордов назад, 0,1 с.
const TONES_SPAN: usize = 5;
/// Столько частот в каждую сторону дают уровень, над которым тон заметен.
const TONES_NEAR: usize = 8;
/// Во сколько раз тон громче соседних частот.
const TONES_RATIO: f64 = 1.5;
/// Сколько последних секунд хранится для повторного поиска барабанов в микрофоне.
const RECENT: f64 = 5.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Frame {
    /// Сила атаки, `0..=1`.
    pub onset: f64,
    /// Громкость последних 20 мс.
    pub rms: f64,
    /// Сходство с аккордами в порядке [`Chord::ALL`], `-1..=1`.
    pub scores: [f32; Chord::COUNT],
    /// Стоят ли тоны на месте, `0..=1`. Струна держит ноту, голос скользит.
    pub steady: f64,
    /// Обработка звука заглушила микрофон, пока играют барабаны: гитары в нём не слышно.
    pub muted: bool,
    /// Сколько отсчётов входа пришло к концу кадра.
    pub end: Samples,
}

impl Frame {
    /// Самый похожий аккорд и его оценка.
    pub fn best(&self) -> (Chord, f64) {
        let first = (Chord::ALL[0], self.scores[0]);
        let (chord, score) = Chord::ALL
            .into_iter()
            .zip(self.scores)
            .fold(first, |a, b| if b.1 > a.1 { b } else { a });
        (chord, f64::from(score))
    }
}

/// Полоса хромы, в которую попадает частота спектра.
struct ChromaBin {
    bin: usize,
    pitch: usize,
    weight: f64,
}

pub struct Analyzer {
    rate: SampleRate,
    hop: usize,
    chroma: Chroma,
    templates: [Chroma; Chord::COUNT],
    decimator: Decimator,
    reference_decimator: Decimator,
    /// Частота после прореживания, Гц.
    hz: f64,
    canceller: Option<Canceller>,
    /// Микрофон и копия выхода до вычитания.
    recent: [History; 2],
    kept: usize,
    /// Микрофон без барабанов.
    clean: History,
    /// Барабаны, которые вычли.
    drums: History,
    onset_fft: Spectrum,
    drums_fft: Spectrum,
    chroma_fft: Spectrum,
    /// Границы полос для атак.
    edges: Vec<usize>,
    /// Логарифмический спектр последних кадров по кругу.
    bands: [Vec<f32>; FLUX_SPAN],
    chroma_map: Vec<ChromaBin>,
    mean: f64,
    peak: f64,
    scores: [f32; Chord::COUNT],
    tones: Tones,
    until_frame: usize,
    total: u64,
    tick: usize,
}

impl Analyzer {
    pub fn new(rate: SampleRate, tuning: Tuning) -> Self {
        let hop = round_half_up(rate.hz() / FRAMES_PER_SECOND) as usize;
        let decimator = Decimator::new(rate);
        let hz = decimator.output_hz(rate);
        let edges = band_edges(hz);
        let bands = std::array::from_fn(|_| vec![0.0; edges.len() - 1]);
        Self {
            rate,
            hop,
            chroma: [0.0; 24],
            templates: Chord::ALL.map(|c| template(c, tuning)),
            decimator,
            reference_decimator: Decimator::new(rate),
            hz,
            canceller: None,
            recent: [(); 2].map(|()| History::new(round_half_up(hz * RECENT) as usize)),
            kept: 0,
            clean: History::new(CHROMA_WINDOW),
            drums: History::new(ONSET_WINDOW),
            onset_fft: Spectrum::new(ONSET_WINDOW),
            drums_fft: Spectrum::new(ONSET_WINDOW),
            chroma_fft: Spectrum::new(CHROMA_WINDOW),
            edges,
            bands,
            chroma_map: chroma_map(hz),
            mean: 0.0,
            peak: 0.2,
            scores: [0.0; Chord::COUNT],
            tones: Tones::new(hz),
            until_frame: hop,
            total: 0,
            tick: 0,
        }
    }

    /// Точная частота кадров: шаг кратен целому числу отсчётов.
    pub fn fps(&self) -> f64 {
        self.rate.hz() / self.hop as f64
    }

    /// Путь барабанов в микрофон: с ним включается вычитание. `None`: барабанов не слышно.
    pub fn set_path(&mut self, path: Option<&EchoPath>) {
        self.canceller = path.map(|p| Canceller::new(p, self.hz));
    }

    /// Последние 5 секунд для [`crate::echo::measure_path`], если столько уже накопилось.
    pub fn recent(&self) -> Option<Tape> {
        let [mic, reference] = &self.recent;
        (self.kept >= mic.len()).then(|| Tape {
            mic: mic.last(mic.len()).to_vec(),
            reference: reference.last(reference.len()).to_vec(),
            hz: self.hz,
        })
    }

    /// То же, сколько бы ни накопилось: отсчёт перед игрой короче пяти секунд.
    pub fn so_far(&self) -> Tape {
        let [mic, reference] = &self.recent;
        let length = self.kept.min(mic.len());
        Tape {
            mic: mic.last(length).to_vec(),
            reference: reference.last(length).to_vec(),
            hz: self.hz,
        }
    }

    /// `mic` и `reference` одновременны: микрофон и то, что мы сами отдали на выход.
    /// Если копии выхода нет или она короче, недостающее считается тишиной.
    /// Нечисловые значения заменяются нулём: одно такое навсегда испортило бы фильтры.
    pub fn push(&mut self, mic: &[f32], reference: &[f32], mut on_frame: impl FnMut(Frame)) {
        self.push_with_chroma(mic, reference, |frame, _| on_frame(frame));
    }

    pub(crate) fn push_with_chroma(
        &mut self,
        mic: &[f32],
        reference: &[f32],
        mut on_frame: impl FnMut(Frame, Chroma),
    ) {
        let sane = |x: f32| if x.abs() <= SANE_LEVEL { x } else { 0.0 };
        let reference = reference.iter().copied().chain(std::iter::repeat(0.0));
        for (&x, r) in mic.iter().zip(reference) {
            let x = self.decimator.push(sane(x));
            let r = self.reference_decimator.push(sane(r));
            if let (Some(x), Some(r)) = (x, r) {
                self.recent[0].push(x);
                self.recent[1].push(r);
                self.kept += 1;
                let (clean, drums) = match &mut self.canceller {
                    Some(canceller) => canceller.push(x, r),
                    None => (x, 0.0),
                };
                self.clean.push(clean);
                self.drums.push(drums);
            }
            self.total += 1;
            self.until_frame -= 1;
            if self.until_frame == 0 {
                self.until_frame = self.hop;
                on_frame(self.frame(), self.chroma);
            }
        }
    }

    fn frame(&mut self) -> Frame {
        let onset = self.onset();
        let energy: f64 = self
            .clean
            .last(ONSET_WINDOW)
            .iter()
            .map(|&x| f64::from(x).powi(2))
            .sum();
        if self.tick.is_multiple_of(2) {
            self.scores = self.compare_chords();
        }
        self.tick += 1;
        Frame {
            onset,
            rms: (energy / ONSET_WINDOW as f64).sqrt(),
            scores: self.scores,
            steady: self.tones.steady,
            muted: self.canceller.as_ref().is_some_and(Canceller::is_muted),
            end: Samples(self.total),
        }
    }

    /// Рост логарифмического спектра с порогом, который подстраивается под игру.
    fn onset(&mut self) -> f64 {
        let magnitudes = self.onset_fft.of(&self.clean);
        let own = match self.canceller {
            Some(_) => Some(self.drums_fft.of(&self.drums)),
            None => None,
        };
        let count = (self.edges.len() - 1) as f64;
        let now = self.tick % FLUX_SPAN;
        let before = (self.tick + 1) % FLUX_SPAN;
        let mut flux = 0.0;
        for (b, edge) in self.edges.windows(2).enumerate() {
            let band = |bins: &[f32]| {
                let bins = &bins[edge[0]..edge[1]];
                bins.iter().map(|&m| f64::from(m)).sum::<f64>() / bins.len() as f64
            };
            let level = band(magnitudes);
            // Что фильтр не довычел, гасим по спектру
            let level = own.map_or(level, |own| (level - 0.35 * band(own)).max(level * 0.15));
            let log = (400.0 * level).ln_1p() as f32;
            self.bands[now][b] = log;
            flux += (f64::from(log) - f64::from(self.bands[before][b])).max(0.0) / count;
        }
        self.mean += (flux - self.mean) * 0.008;
        self.peak = flux.max(self.peak + ((self.mean * 3.0).max(0.12) - self.peak) * 0.004);
        let floor = 1.4 * self.mean;
        ((flux - floor) / (self.peak * 0.75 - floor + 1e-6)).clamp(0.0, 1.0)
    }

    pub(crate) fn tune(&mut self, tuning: Tuning) {
        self.templates = Chord::ALL.map(|c| template(c, tuning));
    }

    fn compare_chords(&mut self) -> [f32; Chord::COUNT] {
        let magnitudes = self.chroma_fft.of(&self.clean);
        self.tones.hear(magnitudes);
        let mut chroma: Chroma = [0.0; 24];
        for m in &self.chroma_map {
            let level = m.weight * f64::from(magnitudes[m.bin]).sqrt();
            chroma[m.pitch] = (f64::from(chroma[m.pitch]) + level) as f32;
        }
        normalize(&mut chroma);
        self.chroma = chroma;
        self.templates.each_ref().map(|t| {
            let dot: f64 = chroma
                .iter()
                .zip(t)
                .map(|(&a, &b)| f64::from(a) * f64::from(b))
                .sum();
            dot as f32
        })
    }
}

/// Тоны последних спектров: по ним голос отличается от гитары.
struct Tones {
    from: usize,
    /// По кругу: каждая строка это тоны одного спектра.
    past: [Vec<f32>; TONES_SPAN + 1],
    tick: usize,
    steady: f64,
}

impl Tones {
    fn new(hz: f64) -> Self {
        let bin = |f: f64| round_half_up(f * CHROMA_WINDOW as f64 / hz) as usize;
        let from = bin(TONES.0);
        // Соседи последней частоты тоже должны попасть в спектр
        let to = bin(TONES.1).min(CHROMA_WINDOW / 2 - TONES_NEAR);
        Self {
            from,
            past: std::array::from_fn(|_| vec![0.0; to - from]),
            tick: 0,
            steady: 1.0,
        }
    }

    fn hear(&mut self, magnitudes: &[f32]) {
        let now = self.tick % self.past.len();
        let before = (self.tick + 1) % self.past.len();
        self.tick += 1;
        for (i, tone) in self.past[now].iter_mut().enumerate() {
            let at = self.from + i;
            let near = &magnitudes[at - TONES_NEAR..=at + TONES_NEAR];
            let level = near.iter().map(|&m| f64::from(m)).sum::<f64>() / near.len() as f64;
            *tone = (f64::from(magnitudes[at]) - TONES_RATIO * level).max(0.0) as f32;
        }
        let dot = |a: &[f32], b: &[f32]| -> f64 {
            a.iter()
                .zip(b)
                .map(|(&a, &b)| f64::from(a) * f64::from(b))
                .sum()
        };
        let (new, old) = (&self.past[now], &self.past[before]);
        let size = (dot(new, new) * dot(old, old)).sqrt();
        // В тишине тонов нет: о голосе это не говорит
        if size > 0.0 {
            self.steady = dot(new, old) / size;
        }
    }
}

/// Полосы для атак, 90 Гц..5 кГц. Внизу полосы не уже одной частоты спектра.
fn band_edges(hz: f64) -> Vec<usize> {
    let top = (round_half_up(ONSET_WINDOW as f64 * 5000.0 / hz) as usize).min(ONSET_WINDOW / 2);
    let mut last = 2;
    let mut edges = vec![last];
    let mut width = 2.0;
    while last < top {
        width *= 1.2;
        last = (round_half_up(width) as usize).max(last + 1).min(top);
        edges.push(last);
    }
    edges
}

/// 12 басовых классов высоты до 205 Гц и 12 верхних до 1500 Гц.
fn chroma_map(hz: f64) -> Vec<ChromaBin> {
    (1..CHROMA_WINDOW / 2)
        .filter_map(|bin| {
            let f = bin as f64 * hz / CHROMA_WINDOW as f64;
            if !(74.0..=1500.0).contains(&f) {
                return None;
            }
            let midi = 69.0 + 12.0 * (f / 440.0).log2();
            let nearest = round_half_up(midi);
            let half = if f < 205.0 { 0 } else { 12 };
            Some(ChromaBin {
                bin,
                pitch: half + (nearest as i32).rem_euclid(12) as usize,
                weight: (-0.5 * ((midi - nearest) / 0.28).powi(2)).exp(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Сглаженное за полсекунды значение в конце звука из `partials` гармоник. `glide`: во сколько
    /// раз меняется высота за секунду.
    fn steadiness(notes: &[f64], partials: usize, glide: f64) -> f64 {
        let rate = SampleRate::new(48_000).unwrap();
        let mut analyzer = Analyzer::new(rate, Tuning::default());
        let sound: Vec<f32> = (0..96_000)
            .map(|i| {
                let t = f64::from(i) / rate.hz();
                // Голос ходит вверх и вниз пять раз за две секунды
                let bend = glide.ln() * (2.0 * std::f64::consts::PI * 2.5 * t).sin() / 5.0;
                let tone = |f: f64, n: usize| {
                    (2.0 * std::f64::consts::PI * f * n as f64 * (t + bend * t.min(1.0) / 10.0))
                        .sin()
                        / n as f64
                };
                let all = notes
                    .iter()
                    .flat_map(|&f| (1..=partials).map(move |n| tone(f, n)));
                (0.05 * all.sum::<f64>()) as f32
            })
            .collect();
        let mut last = Vec::new();
        analyzer.push(&sound, &[], |frame| last.push(frame.steady));
        last[150..].iter().sum::<f64>() / (last.len() - 150) as f64
    }

    #[test]
    fn strings_hold_their_notes_and_a_voice_glides() {
        let chord = steadiness(&[82.4, 123.5, 164.8, 196.0, 246.9, 329.6], 8, 1.0);
        let voice = steadiness(&[220.0], 12, 1.5);
        assert!(chord > 0.9, "аккорд {chord:.2}");
        assert!(voice < 0.4, "голос {voice:.2}");
    }
}
