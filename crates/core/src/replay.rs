//! Прогон записи через анализ и сессию и сравнение ударов с разметкой.

use serde::Deserialize;

use crate::analyzer::{Analyzer, ONSET_LAG};
use crate::chords::{Chord, Tuning};
use crate::metronome::Click;
use crate::performer::{Block, Choice, Latency, Performer};
use crate::session::{Config, Hit, Input, Phase, Session, View};
use crate::song::Score;
use crate::time::{Bpm, CyclePos, Instant, SampleRate, Samples, Seconds, wrap_beats};

/// Отсчётов в блоке, как в эталонном прогоне.
const BLOCK: usize = 512;
/// На сколько вперёд запрашиваются удары.
const AHEAD: Seconds = Seconds(0.1);
/// Удар дальше четверти доли от гитары: место потеряно.
const LOST: f64 = 0.25;

/// Такт, как его слышит программа.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct HeardBar {
    pub at: Instant,
    /// Аккорд, который стоит на этом месте формы.
    pub chord: Chord,
    pub bpm: Bpm,
    pub confidence: f64,
    pub phase: Phase,
}

#[derive(Clone, Debug, Default)]
pub struct Replay {
    pub hits: Vec<Hit>,
    pub clicks: Vec<Click>,
    /// Состояние в конце каждого блока.
    pub views: Vec<(Instant, View)>,
}

/// Прогоняет запись целиком, как если бы она звучала сейчас.
pub fn replay(mic: &[f32], rate: SampleRate, tuning: Tuning, config: Config) -> Replay {
    let mut analyzer = Analyzer::new(rate, tuning);
    let mut session = Session::listening(config, analyzer.fps());
    let mut out = Replay::default();
    let mut frames = Vec::new();
    let mut end = Samples(0);
    for block in mic.as_chunks::<BLOCK>().0 {
        analyzer.push(block, &[], |f| frames.push(f));
        for frame in frames.drain(..) {
            let at = Instant(rate.duration(frame.end).0) - ONSET_LAG;
            (session, _) = session.update(Input::Frame { frame: &frame, at });
        }
        end.0 += BLOCK as u64;
        let now = Instant(rate.duration(end).0);
        let hits;
        (session, hits) = session.update(Input::Due { now, ahead: AHEAD });
        out.hits.extend(hits);
        let clicks;
        (session, clicks) = session.clicks(now, AHEAD);
        out.clicks.extend(clicks);
        out.views.push((now, session.view(now)));
    }
    out
}

/// То же, но как в самой программе: барабаны из второй дорожки вычитаются, задержка настоящая.
/// Блоки по 10 мс, искать задержку заново некому. Без метронома нет и отсчёта: в записи его не было,
/// и вставить его туда уже нельзя.
pub fn perform(
    mic: &[f32],
    reference: &[f32],
    rate: SampleRate,
    choice: Choice,
    latency: Latency,
) -> Replay {
    let counts = choice.metronome.is_some();
    let mut performer = Performer::new(rate, choice, latency);
    let mut out = Replay::default();
    let block = (rate.hz() / 100.0) as usize;
    let mut end = Samples(0);
    for (mic, reference) in mic.chunks(block).zip(reference.chunks(block)) {
        end.0 += mic.len() as u64;
        let now = Instant(rate.duration(end).0);
        let block = Block {
            mic,
            reference,
            end: now,
        };
        let hits;
        (performer, hits) = performer.hear(block, now);
        out.hits.extend(hits);
        if counts {
            let clicks;
            (performer, clicks) = performer.clicks(now);
            out.clicks.extend(clicks);
        }
        out.views.push((now, performer.view(now)));
    }
    out
}

impl Replay {
    /// Когда темп был пойман.
    pub fn locked_at(&self) -> Option<Instant> {
        self.views
            .iter()
            .find(|(_, v)| v.phase == Phase::Playing)
            .map(|(t, _)| *t)
    }

    /// Начала тактов по часам программы.
    pub fn bars(&self, score: &Score) -> Vec<HeardBar> {
        let mut last = None;
        let mut bars = Vec::new();
        for (now, view) in &self.views {
            let Some((at, bpm)) = view.position else {
                last = None;
                continue;
            };
            let bar = (at.0 / 4.0) as usize;
            if last.replace(bar) == Some(bar) {
                continue;
            }
            if let Some(cycle) = score.get(view.cycle) {
                bars.push(HeardBar {
                    at: *now - bpm.duration_of(at.0 % 4.0),
                    chord: cycle.chords[bar % cycle.chords.len()],
                    bpm,
                    confidence: view.confidence,
                    phase: view.phase,
                });
            }
        }
        bars
    }
}

/// Разметка записи: что гитарист играл на самом деле.
#[derive(Clone, PartialEq, Debug, Deserialize)]
pub struct Truth {
    /// Время доли в секундах и её место в круге; `null`, если доля лишняя.
    beats: Vec<(f64, Option<f64>)>,
}

/// Насколько удары совпали с гитарой.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Accuracy {
    pub median: Seconds,
    pub p95: Seconds,
    /// Какая часть ударов прозвучала дальше четверти доли от своего места, проценты.
    pub lost_percent: f64,
    /// Сколько ударов попало на размеченные доли.
    pub compared: usize,
}

impl Truth {
    /// Разметка от генератора: время каждой доли и её место, `None` у лишних и у конца записи.
    pub fn new(beats: Vec<(Instant, Option<CyclePos>)>) -> Self {
        Self {
            beats: beats
                .into_iter()
                .map(|(t, at)| (t.0, at.map(|p| p.0)))
                .collect(),
        }
    }

    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    /// Та же разметка для записи, у которой отрезали начало до `from`.
    #[must_use]
    pub fn since(mut self, from: Instant) -> Self {
        for beat in &mut self.beats {
            beat.0 -= from.0;
        }
        self
    }

    pub fn starts_at(&self) -> Option<Instant> {
        self.beats.first().map(|b| Instant(b.0))
    }

    /// Место в круге и длина доли в момент `t`. `None` за краями разметки и на лишних долях.
    fn at(&self, t: Instant) -> Option<(CyclePos, Seconds)> {
        let next = self.beats.partition_point(|b| b.0 <= t.0);
        let (start, position) = *self.beats.get(next.checked_sub(1)?)?;
        let length = self.beats.get(next)?.0 - start;
        Some((
            CyclePos(position? + (t.0 - start) / length),
            Seconds(length),
        ))
    }

    /// `delay`: через сколько после назначенного времени удар слышно.
    /// `None`, если сравнивать нечего.
    pub fn compare(&self, hits: &[Hit], delay: Seconds) -> Option<Accuracy> {
        let errors: Vec<(f64, f64)> = hits
            .iter()
            .filter_map(|hit| {
                let (at, length) = self.at(hit.at + delay)?;
                let beats = wrap_beats(hit.beat.0 - at.0).abs();
                Some((beats, beats * length.0))
            })
            .collect();
        let mut near: Vec<f64> = errors
            .iter()
            .filter(|(beats, _)| *beats < LOST)
            .map(|(_, seconds)| *seconds)
            .collect();
        near.sort_by(f64::total_cmp);
        Some(Accuracy {
            median: percentile(&near, 0.5)?,
            p95: percentile(&near, 0.95)?,
            lost_percent: 100.0 * (errors.len() - near.len()) as f64 / errors.len() as f64,
            compared: errors.len(),
        })
    }
}

fn percentile(sorted: &[f64], p: f64) -> Option<Seconds> {
    let i = (p * sorted.len() as f64) as usize;
    sorted
        .get(i.min(sorted.len().checked_sub(1)?))
        .map(|&x| Seconds(x))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::Instrument;
    use crate::time::Beat;

    #[test]
    fn compares_hits_with_the_guitar() {
        let truth = Truth::from_json(r#"{"beats":[[1,15],[2,0],[3,null],[4,1],[5,2]]}"#).unwrap();
        let hit = |at, beat| Hit {
            instrument: Instrument::Kick,
            velocity: 1.0,
            at: Instant(at),
            beat: Beat(beat),
        };
        let hits = [
            hit(0.5, 14.5),  // до разметки
            hit(1.51, 15.5), // опоздал на 10 мс
            hit(2.0, 16.4),  // мимо
            hit(3.5, 17.0),  // на лишней доле
            hit(5.5, 18.0),  // после разметки
        ];
        let a = truth.compare(&hits, Seconds(0.0)).unwrap();
        assert_eq!((a.compared, a.lost_percent), (2, 50.0));
        assert!((a.median.0 - 0.01).abs() < 1e-9);
        assert_eq!(truth.compare(&[], Seconds(0.0)), None);
    }
}
