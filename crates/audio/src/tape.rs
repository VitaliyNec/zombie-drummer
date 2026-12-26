//! Записи игры. Последняя минута, для разбора сбоев: левый канал микрофон до обработки, правый наши
//! барабаны. И вся игра целиком, чтобы её послушать: микрофон и барабаны сведены вместе.

use std::io::{self, Write};

use zd_core::time::{SampleRate, Seconds};

const LENGTH: Seconds = Seconds(60.0);

/// Кольцевая запись двух дорожек, 16 бит.
#[derive(Clone)]
pub struct LastMinute {
    rate: SampleRate,
    frames: Vec<[i16; 2]>,
    capacity: usize,
    /// Куда ляжет следующий отсчёт.
    at: usize,
}

impl LastMinute {
    pub fn new(rate: SampleRate) -> Self {
        let capacity = (rate.hz() * LENGTH.0).ceil() as usize;
        Self {
            rate,
            frames: Vec::with_capacity(capacity),
            capacity,
            at: 0,
        }
    }

    pub fn push(&mut self, mic: &[f32], drums: &[f32]) {
        for (&mic, &drums) in mic.iter().zip(drums) {
            let frame = [pcm(mic), pcm(drums)];
            if self.frames.len() < self.capacity {
                self.frames.push(frame);
            } else {
                self.frames[self.at] = frame;
            }
            self.at = (self.at + 1) % self.capacity;
        }
    }

    pub fn rate(&self) -> SampleRate {
        self.rate
    }

    pub fn length(&self) -> Seconds {
        Seconds(self.frames.len() as f64 / self.rate.hz())
    }

    pub fn write_wav(&self, to: &mut impl Write) -> io::Result<()> {
        let oldest = if self.frames.len() < self.capacity {
            0
        } else {
            self.at
        };
        let (new, old) = self.frames.split_at(oldest);
        write_wav(
            to,
            self.rate,
            old.iter().chain(new).copied(),
            self.frames.len(),
        )
    }
}

/// Запись хранится кусками, чтобы не копировать всё, когда она растёт.
const CHUNK: Seconds = Seconds(10.0);
/// Длиннее не пишем: песня идёт пять минут, а минута занимает в памяти 11 МБ.
const LONGEST: Seconds = Seconds(15.0 * 60.0);
/// Сколько оставляем перед первым ударом по струнам. Щелчки отсчёта сюда не попадают.
const BEFORE: Seconds = Seconds(0.4);
/// До такой громкости доводятся гитара и барабаны.
const LOUDNESS: f64 = 0.12;
/// Громче вместе с голосом не делаем: пики начнут сгибаться слишком часто.
const LOUDEST: f64 = 0.2;
/// Барабаны слышны и в самом микрофоне, но совсем без своей дорожки они звучали бы глухо.
const LEAST_DRUMS: f64 = 0.35;
/// Сильнее не усиливаем: дальше слышен уже только шум.
const MOST: f64 = 30.0;
/// Громкость считается по таким кускам и берётся у громких, чтобы паузы её не занижали.
const LOUDNESS_SPAN: Seconds = Seconds(0.1);
const LOUD_PART: f64 = 0.9;
/// Гитара звучит одна, если столько кусков подряд барабаны молчали.
const AFTER_DRUMS: usize = 5;
/// Столько кусков её одной хватает, чтобы узнать её громкость.
const ENOUGH_ALONE: usize = 20;
/// Выше этого пики сгибаются, а не срезаются.
const KNEE: f64 = 0.7;
const CEILING: f64 = 0.97;

/// Вся игра: гитара с голосом из микрофона и барабаны прямо из программы.
pub struct Take {
    rate: SampleRate,
    chunk: usize,
    longest: usize,
    chunks: Vec<Vec<[i16; 2]>>,
    /// С какого отсчёта пошла игра. `None`: гитары ещё не было.
    start: Option<usize>,
}

impl Take {
    pub fn new(rate: SampleRate) -> Self {
        let samples = |time: Seconds| (rate.hz() * time.0).ceil() as usize;
        Self {
            rate,
            chunk: samples(CHUNK),
            longest: samples(LONGEST),
            chunks: Vec::new(),
            start: None,
        }
    }

    pub fn push(&mut self, mic: &[f32], drums: &[f32]) {
        for (&mic, &drums) in mic.iter().zip(drums) {
            if self.is_full() {
                return;
            }
            if self.chunks.last().is_none_or(|c| c.len() == self.chunk) {
                // Пока ждём гитару, помним только последнее
                if self.start.is_none() && self.chunks.len() > 1 {
                    self.chunks.remove(0);
                }
                self.chunks.push(Vec::with_capacity(self.chunk));
            }
            if let Some(chunk) = self.chunks.last_mut() {
                chunk.push([pcm(mic), pcm(drums)]);
            }
        }
    }

    /// Гитара заиграла. Повторы ничего не меняют.
    pub fn begin(&mut self) {
        let before = (self.rate.hz() * BEFORE.0) as usize;
        let now = self.end().saturating_sub(before);
        self.start.get_or_insert(now);
    }

    fn end(&self) -> usize {
        let last = self.chunks.last().map_or(0, Vec::len);
        self.chunks.len().saturating_sub(1) * self.chunk + last
    }

    /// Сколько сыграно. `None`: гитары ещё не было, и сохранять нечего.
    pub fn length(&self) -> Option<Seconds> {
        let samples = self.end() - self.start?;
        Some(Seconds(samples as f64 / self.rate.hz()))
    }

    pub fn rate(&self) -> SampleRate {
        self.rate
    }

    /// Больше не помещается: пора сохранять.
    pub fn is_full(&self) -> bool {
        self.start
            .is_some_and(|start| self.end() - start >= self.longest)
    }

    fn track(&self, number: usize, from: usize) -> impl Iterator<Item = i16> {
        let (first, inside) = (from / self.chunk, from % self.chunk);
        let chunks = self.chunks.iter().skip(first).enumerate();
        chunks
            .flat_map(move |(i, chunk)| &chunk[if i == 0 { inside.min(chunk.len()) } else { 0 }..])
            .map(move |frame| frame[number])
    }

    /// Сводит дорожки и пишет WAV. `delay`: на столько барабаны приходят в микрофон позже, чем
    /// отданы карте, и на столько же позже под них играет человек.
    pub fn write_wav(&self, to: &mut impl Write, delay: Seconds) -> io::Result<()> {
        let start = self.start.unwrap_or(0);
        let late = (delay.0.max(0.0) * self.rate.hz()).round() as usize;
        let from = start.saturating_sub(late);
        // Если барабаны отданы раньше начала записи, недостающее это тишина
        let missing = late - (start - from);
        let drummed = || std::iter::repeat_n(0, missing).chain(self.track(1, from));
        let span = (self.rate.hz() * LOUDNESS_SPAN.0) as usize;
        let mix = Mix::new(
            &levels(self.track(0, start), span),
            &levels(drummed(), span),
        );
        let frames = self.track(0, start).zip(drummed()).map(|(x, d)| {
            let sum = bent(level(x) * mix.mic + level(d) * mix.drums);
            [pcm(sum as f32); 2]
        });
        write_wav(to, self.rate, frames, self.end() - start)
    }
}

/// Во сколько раз усилить микрофон и барабаны.
#[derive(Debug)]
struct Mix {
    mic: f64,
    drums: f64,
}

impl Mix {
    /// Громкость гитары берётся там, где она одна: дальше в микрофоне слышны ещё барабаны из колонок
    /// и голос, и по ним гитара вышла бы тихой. Барабаны из колонок уже звучат в микрофоне, поэтому
    /// своей дорожки им достаётся меньше.
    fn new(mic: &[f64], drums: &[f64]) -> Self {
        let drummed = loud(drums.iter().copied());
        let is_silent = |level: &f64| *level <= drummed * 0.02;
        let alone = mic.iter().enumerate().filter(|(i, _)| {
            let recent = drums.get(i.saturating_sub(AFTER_DRUMS)..=*i);
            recent.is_none_or(|recent| recent.iter().all(is_silent))
        });
        let alone: Vec<f64> = alone.map(|(_, level)| *level).filter(is_heard).collect();
        let heard = loud(mic.iter().copied());
        let guitar = if alone.len() >= ENOUGH_ALONE {
            loud(alone.into_iter())
        } else {
            heard
        };
        let up_to = |wanted: f64, level: f64| {
            if level > 0.0 {
                (wanted / level).min(MOST)
            } else {
                0.0
            }
        };
        let gain = up_to(LOUDNESS, guitar);
        let bleed = (leak(mic, drums) * drummed).min(heard) * gain;
        let left = (LOUDNESS.powi(2) - bleed.powi(2)).max((LOUDNESS * LEAST_DRUMS).powi(2));
        let together = (heard * gain).hypot(left.sqrt());
        let quieter = (LOUDEST / together).min(1.0);
        Self {
            mic: gain * quieter,
            drums: up_to(left.sqrt(), drummed) * quieter,
        }
    }
}

/// Во сколько раз барабаны в микрофоне тише или громче своей дорожки. Гитара и голос звучат сами по
/// себе, а барабаны из колонок растут и гаснут вместе с дорожкой, поэтому сравниваем не громкость, а
/// её скачки: долгий голос на них не влияет.
fn leak(mic: &[f64], drums: &[f64]) -> f64 {
    let jumps = |levels: &[f64]| -> Vec<f64> {
        let jump = |pair: &[f64; 2]| pair[1].powi(2) - pair[0].powi(2);
        levels.array_windows().map(jump).collect()
    };
    let (mic, drums) = (jumps(mic), jumps(drums));
    let both: f64 = mic.iter().zip(&drums).map(|(m, d)| m * d).sum();
    let own: f64 = drums.iter().map(|d| d * d).sum();
    if own > 0.0 {
        (both / own).max(0.0).sqrt()
    } else {
        0.0
    }
}

/// Громкость каждого куска дорожки.
fn levels(mut track: impl Iterator<Item = i16>, span: usize) -> Vec<f64> {
    let mut levels = Vec::new();
    loop {
        let (count, energy) = track
            .by_ref()
            .take(span)
            .fold((0, 0.0), |(n, sum), x| (n + 1, sum + level(x).powi(2)));
        if count == 0 {
            return levels;
        }
        levels.push((energy / f64::from(count)).sqrt());
    }
}

/// Тишина громкости не говорит: барабаны вступают не сразу, и человек делает паузы.
fn is_heard(level: &f64) -> bool {
    *level > 1e-4
}

fn loud(levels: impl Iterator<Item = f64>) -> f64 {
    let mut levels: Vec<f64> = levels.filter(is_heard).collect();
    levels.sort_by(f64::total_cmp);
    let loud = levels.get((levels.len() as f64 * LOUD_PART) as usize);
    loud.copied().unwrap_or(0.0)
}

fn level(x: i16) -> f64 {
    f64::from(x) / 32_767.0
}

fn bent(x: f64) -> f64 {
    let room = CEILING - KNEE;
    let over = x.abs() - KNEE;
    if over <= 0.0 {
        x
    } else {
        x.signum() * (KNEE + room * (over / room).tanh())
    }
}

/// Нечисловое значение становится тишиной.
fn pcm(x: f32) -> i16 {
    (x.clamp(-1.0, 1.0) * 32_767.0) as i16
}

/// Пишет стерео WAV, 16 бит.
pub fn write_stereo(to: &mut impl Write, rate: SampleRate, sound: &[[f32; 2]]) -> io::Result<()> {
    write_wav(to, rate, sound.iter().map(|f| f.map(pcm)), sound.len())
}

fn write_wav(
    to: &mut impl Write,
    rate: SampleRate,
    frames: impl Iterator<Item = [i16; 2]>,
    count: usize,
) -> io::Result<()> {
    let whole = u32::try_from(count * 4 + 36)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "the recording is over 4 GB"))?;
    let bytes = whole - 36;
    let hz = rate.hz() as u32;
    to.write_all(b"RIFF")?;
    to.write_all(&whole.to_le_bytes())?;
    to.write_all(b"WAVEfmt ")?;
    to.write_all(&16_u32.to_le_bytes())?;
    // PCM, два канала
    to.write_all(&1_u16.to_le_bytes())?;
    to.write_all(&2_u16.to_le_bytes())?;
    to.write_all(&hz.to_le_bytes())?;
    to.write_all(&(hz * 4).to_le_bytes())?;
    to.write_all(&4_u16.to_le_bytes())?;
    to.write_all(&16_u16.to_le_bytes())?;
    to.write_all(b"data")?;
    to.write_all(&bytes.to_le_bytes())?;
    for [left, right] in frames {
        to.write_all(&left.to_le_bytes())?;
        to.write_all(&right.to_le_bytes())?;
    }
    to.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(wav: &[u8]) -> Vec<f64> {
        let frames = wav[44..].as_chunks::<4>().0;
        let left = |f: &[u8; 4]| level(i16::from_le_bytes([f[0], f[1]]));
        frames.iter().map(left).collect()
    }

    /// Барабан отдан карте в 27-ю секунду, а человек услышал его на 0,2 с позже и ещё через секунду
    /// заиграл. В записи между ними обязана остаться секунда, а щелчки отсчёта пропасть.
    #[test]
    fn the_whole_take_is_mixed_in_step() {
        let rate = SampleRate::new(8_000).unwrap();
        let mut take = Take::new(rate);
        let pulse = |at: usize, i: usize| {
            if (at..at + 800).contains(&i) {
                0.1
            } else {
                0.0
            }
        };
        assert_eq!(take.length(), None);
        // 25 секунд ожидания, потом 15 секунд игры
        let play = |take: &mut Take, range: std::ops::Range<usize>| {
            for i in range {
                let click = pulse(24 * 8_000, i);
                let strum = if i >= 28 * 8_000 + 1_600 { 0.01 } else { 0.0 };
                take.push(&[strum], &[click + pulse(27 * 8_000, i)]);
            }
        };
        play(&mut take, 0..25 * 8_000);
        take.begin();
        play(&mut take, 25 * 8_000..40 * 8_000);
        take.begin();
        assert_eq!(take.length(), Some(Seconds(15.4)));
        assert!(!take.is_full());

        let mut wav = Vec::new();
        take.write_wav(&mut wav, Seconds(0.2)).unwrap();
        let mixed = samples(&wav);
        assert_eq!(mixed.len(), (15.4 * 8_000.0) as usize);
        // 27,2 с от начала, а запись начинается с 24,6 с
        let at = 26 * 800;
        assert!(
            mixed[..at].iter().all(|x| x.abs() < 1e-6),
            "щелчок попал в запись"
        );
        // Обе дорожки одинаково громкие, хотя гитара была вдесятеро тише
        let near = |i: usize, wanted: f64| {
            assert!((mixed[i] - wanted).abs() < 0.015, "{i}: {}", mixed[i]);
        };
        near(at + 400, LOUDNESS);
        near(at + 1_200, 0.0);
        near(at + 7_900, 0.0);
        near(at + 8_100, LOUDNESS);
    }

    /// Колонки: барабаны в микрофоне до двух раз громче гитары. Три такта она одна, дальше вместе.
    /// Тише, чем слышно в комнате, она быть не должна, и барабаны не должны прозвучать дважды.
    #[test]
    fn the_guitar_is_not_drowned_by_the_speakers() {
        let rate = SampleRate::new(8_000).unwrap();
        let mixed = |leak: f32, voice: f32| {
            let mut take = Take::new(rate);
            take.begin();
            for i in 0..40 * 8_000_usize {
                let time = i as f32 / 8_000.0;
                let tone = |hz: f32| (time * hz * std::f32::consts::TAU).sin();
                let hit = (-(time % 0.7) * 12.0).exp() * tone(1_000.0);
                let drums = if time < 9.0 { 0.0 } else { 0.3 * hit };
                let sung = if (20.0..30.0).contains(&time) {
                    voice * tone(600.0)
                } else {
                    0.0
                };
                take.push(&[0.03 * tone(200.0) + leak * drums + sung], &[drums]);
            }
            let mut wav = Vec::new();
            take.write_wav(&mut wav, Seconds(0.0)).unwrap();
            // Сила каждого звука в сведённой записи, пока играют все
            let part = samples(&wav)[31 * 8_000..39 * 8_000].to_vec();
            [200.0, 1_000.0].map(|hz: f64| {
                let (mut re, mut im) = (0.0, 0.0);
                for (i, x) in part.iter().enumerate() {
                    let (sin, cos) = (i as f64 / 8_000.0 * hz * std::f64::consts::TAU).sin_cos();
                    (re, im) = (re + x * cos, im + x * sin);
                }
                2.0 * f64::hypot(re, im) / part.len() as f64
            })
        };
        let [guitar, drums] = mixed(0.0, 0.0);
        for (leak, voice) in [(0.1, 0.0), (0.33, 0.0), (0.0, 0.12), (0.33, 0.12)] {
            let [g, d] = mixed(leak, voice);
            let balance = 20.0 * ((g / d) / (guitar / drums)).log10();
            println!("протечка {leak}, голос {voice}: гитара {g:.3}, к барабанам {balance:+.1} дБ");
            // Голос вчетверо громче гитары: ему нужен запас, поэтому тише становится всё сразу
            assert!(g > guitar * 0.35, "гитара утонула: {g} вместо {guitar}");
            assert!(balance.abs() < 8.0, "{balance}");
        }
    }

    #[test]
    fn a_take_ends_when_there_is_no_more_room() {
        let mut take = Take::new(SampleRate::new(8_000).unwrap());
        take.begin();
        let second = [0.5; 8_000];
        for _ in 0..16 * 60 {
            take.push(&second, &second);
        }
        assert!(take.is_full());
        assert_eq!(take.length(), Some(LONGEST));
        let mut wav = Vec::new();
        take.write_wav(&mut wav, Seconds(0.1)).unwrap();
        assert!(samples(&wav).iter().all(|x| x.abs() <= CEILING));
    }

    #[test]
    fn keeps_the_last_minute_in_order() {
        let rate = SampleRate::new(8_000).unwrap();
        let mut tape = LastMinute::new(rate);
        tape.push(&[f32::NAN, 2.0], &[0.5, -2.0]);
        assert_eq!(tape.frames, [[0, 16_383], [32_767, -32_767]]);
        // 70 секунд: первые десять должны забыться
        for second in 0..70 {
            tape.push(&[second as f32 / 100.0; 8_000], &[0.0; 8_000]);
        }
        assert_eq!(tape.length(), Seconds(60.0));
        let mut wav = Vec::new();
        tape.write_wav(&mut wav).unwrap();
        assert_eq!(wav.len(), 44 + 60 * 8_000 * 4);
        assert_eq!((&wav[..4], &wav[8..16]), (&b"RIFF"[..], &b"WAVEfmt "[..]));
        assert_eq!(wav[24..28], 8_000_u32.to_le_bytes());
        let sample = |i: usize| i16::from_le_bytes([wav[44 + i * 4], wav[45 + i * 4]]);
        assert_eq!(sample(0), pcm(0.1));
        assert_eq!(sample(60 * 8_000 - 1), pcm(0.69));
        let ordered = (1..60 * 8_000).all(|i| sample(i) >= sample(i - 1));
        assert!(ordered);
    }
}
