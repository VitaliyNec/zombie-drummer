//! Форма песни, очередь, задержка и тишина. Часы здесь идут ровно, поэтому всё считается точно.

use proptest::prelude::*;
use zd_core::analyzer::Frame;
use zd_core::chords::Tuning;
use zd_core::metronome::Click;
use zd_core::replay::replay;
use zd_core::session::{Config, Hit, Input, Phase, Session, View};
use zd_core::song::{Event, Instrument};
use zd_core::time::{Bpm, CyclePos, Instant, Samples, Seconds};

use crate::accuracy::config;
use crate::files::recording;

/// Одна доля длится ровно полсекунды, круг: восемь.
const TEMPO: Bpm = Bpm(120.0);
const CYCLE: f64 = 8.0;

fn demo(start: usize) -> Session {
    let config = Config {
        start,
        bpm: TEMPO,
        delay: Seconds(0.0),
        ..config()
    };
    Session::demo(config, Instant(0.0))
}

/// Идёт до `to` шагами по 50 мс и собирает удары.
fn run(mut session: Session, from: f64, to: f64) -> (Session, Vec<Hit>) {
    let mut all = Vec::new();
    let mut now = from;
    while now < to {
        let hits;
        (session, hits) = session.update(due(now, 0.1));
        all.extend(hits);
        now += 0.05;
    }
    (session, all)
}

fn due(now: f64, ahead: f64) -> Input<'static> {
    Input::Due {
        now: Instant(now),
        ahead: Seconds(ahead),
    }
}

/// Какие круги формы звучали в начале каждого круга часов.
fn cycles_heard(session: Session, count: usize) -> Vec<usize> {
    let mut session = session;
    let mut heard = Vec::new();
    for n in 0..count {
        let start = n as f64 * CYCLE;
        (session, _) = run(session, start, start + CYCLE);
        heard.push(session.view(Instant(start + 1.0)).cycle);
    }
    heard
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]
    /// Как бы ни приходили запросы, каждый удар выдаётся один раз и вовремя.
    #[test]
    fn whole_song_plays_once(steps in prop::collection::vec((0.0..0.4_f64, 0.0..0.3_f64), 5..40)) {
        let mut session = demo(0);
        let (mut now, mut hits) = (0.0, Vec::new());
        for (step, ahead) in steps.iter().cycle() {
            let new;
            (session, new) = session.update(due(now, *ahead));
            hits.extend(new);
            if session.view(Instant(now)).phase == Phase::Finished {
                break;
            }
            now += step + 1e-3;
        }
        prop_assert_eq!(hits.len(), 1901);
        prop_assert!(hits.is_sorted_by(|a, b| a.beat <= b.beat));
        prop_assert!(hits.iter().all(|h| (h.at.0 - h.beat.0 / 2.0).abs() < 1e-6));
    }
}

#[test]
fn queued_cycle_starts_at_the_next_boundary() {
    let (session, _) = run(demo(2), 0.0, 3.0);
    let (session, _) = session.update(Input::Queue(10));
    assert_eq!(session.view(Instant(3.0)).queued, Some(10));
    let (session, _) = run(session, 3.0, 7.0);
    assert_eq!(session.view(Instant(7.0)).cycle, 2);
    let (session, _) = run(session, 7.0, 9.0);
    let view = session.view(Instant(9.0));
    assert_eq!((view.cycle, view.queued), (10, None));
    // Несуществующий круг не обрывает песню
    let (session, _) = session.update(Input::Queue(999));
    let (session, _) = run(session, 9.0, 17.0);
    assert_eq!(session.view(Instant(17.0)).cycle, 11);
}

#[test]
fn repeat_returns_to_the_start_of_the_part() {
    // Куплет 1: круги 4..=7
    let (session, _) = demo(6).update(Input::Repeat(true));
    assert_eq!(cycles_heard(session, 7), [6, 7, 4, 5, 6, 7, 4]);
}

#[test]
fn shorter_score_in_the_middle_of_a_song_is_not_a_crash() {
    let score = config().score;
    let late = [Event {
        at: CyclePos(500.0),
        instrument: Instrument::Kick,
        velocity: 1.0,
    }];
    let session = demo(30).update(Input::Score(score.with_midi(&late, 0))).0;
    let (session, _) = run(session, 0.0, 1.0);
    let (session, hits) = session.update(Input::Score(score));
    assert!(hits.is_empty());
    let (session, _) = run(session, 1.0, 20.0);
    assert_eq!(session.view(Instant(20.0)).phase, Phase::Finished);
}

#[test]
fn downbeat_moves_to_the_nearest_start_of_a_cycle() {
    let after = |at: f64| {
        let (session, _) = run(demo(5), 0.0, at);
        let (session, _) = session.update(Input::Downbeat(Instant(at)));
        let (session, hits) = session.update(due(at, 0.1));
        let view = session.view(Instant(at));
        (view.cycle, view.position.unwrap().0.0, hits[0].at)
    };
    assert_eq!(after(1.0), (5, 0.0, Instant(1.0)));
    assert_eq!(after(7.0), (6, 0.0, Instant(7.0)));
}

/// Скачок задержки во время игры выдавал пачку опоздавших ударов.
#[test]
fn late_hits_are_skipped_after_a_delay_jump() {
    let after = |delay: f64| {
        let (session, _) = run(demo(5), 0.0, 4.0);
        let (session, _) = session.update(Input::Delay(Seconds(delay)));
        run(session, 4.0, 8.0).1
    };
    let same = after(0.0);
    let jumped = after(0.4);
    assert!(jumped.iter().all(|h| h.at.0 >= 4.0), "{:?}", jumped[0]);
    // Малая поправка ничего не теряет
    let nudged = after(0.012);
    assert_eq!(nudged[0].beat, same[0].beat);
    assert!(nudged.iter().all(|h| h.at.0 > 4.0 - 0.012));
}

/// Показ с метрономом: удары, щелчки и снимки каждые 50 мс. `change` меняет настройку на ходу.
fn demo_with_metronome(
    change: impl Fn(usize) -> Option<Option<Bpm>>,
) -> (Vec<Hit>, Vec<Click>, Vec<(f64, View)>) {
    let config = Config {
        start: 5,
        bpm: TEMPO,
        delay: Seconds(0.0),
        metronome: Some(TEMPO),
        ..config()
    };
    let mut session = Session::demo(config, Instant(0.15));
    let (mut hits, mut clicks, mut views) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..400 {
        let now = i as f64 * 0.05;
        if let Some(bpm) = change(i) {
            (session, _) = session.update(Input::Metronome(bpm));
        }
        let (new, clicked);
        (session, new) = session.update(due(now, 0.1));
        (session, clicked) = session.clicks(Instant(now), Seconds(0.1));
        hits.extend(new);
        clicks.extend(clicked);
        views.push((now, session.view(Instant(now))));
    }
    (hits, clicks, views)
}

/// Четыре щелчка, и сразу за ними песня. Дальше метроном молчит, но стоит на её долях.
#[test]
fn a_demo_starts_right_after_the_count_in() {
    let (hits, clicks, views) = demo_with_metronome(|_| None);
    let times: Vec<_> = clicks.iter().map(|c| (c.at.0 * 100.0).round()).collect();
    assert_eq!(times, [15.0, 65.0, 115.0, 165.0]);
    let accents: Vec<_> = clicks.iter().map(|c| c.accent).collect();
    assert_eq!(accents, [true, false, false, false]);
    assert!((hits[0].at.0 - 2.15).abs() < 1e-9, "{:?}", hits[0]);
    for (now, view) in views {
        let pulse = view.metronome.unwrap();
        assert_eq!(pulse.is_counting(), now < 2.15, "{now}");
        assert_eq!(view.position.is_none(), now < 2.15, "{now}");
        if let Some((at, _)) = view.position {
            assert_eq!(pulse.count, at.0 as usize % 4, "{now}");
        }
    }
}

#[test]
fn the_tempo_may_change_during_the_count_in_and_after_it() {
    let (hits, clicks, views) = demo_with_metronome(|i| match i {
        20 => Some(Some(Bpm(90.0))),
        137 => Some(Some(Bpm(100.0))),
        _ => None,
    });
    assert_eq!(clicks.len(), 4);
    // Последний щелчок и первый удар разделяет ровно доля нового темпа
    let gap = hits[0].at.0 - clicks[3].at.0;
    assert!((gap - 60.0 / 90.0).abs() < 1e-9, "{gap}");
    for (now, view) in views {
        if let Some((at, _)) = view.position {
            let apart = view.metronome.unwrap().beat.0 - at.0;
            assert!((apart - apart.round()).abs() < 1e-6, "{now}: {apart}");
        }
    }
}

/// Щелчки отданы по догадке о задержке, а слышно их позже. Когда по ним измерили настоящую, сетка
/// обязана встать на то, что слышит человек: по ней он и вступит.
#[test]
fn the_grid_moves_to_the_clicks_as_they_were_heard() {
    let config = Config {
        bpm: TEMPO,
        delay: Seconds(0.05),
        metronome: Some(TEMPO),
        ..config()
    };
    let mut session = Session::listening(config, 100.0);
    let mut clicks = Vec::new();
    for i in 0..220 {
        let clicked;
        (session, clicked) = session.clicks(Instant(f64::from(i) * 0.01), Seconds(0.1));
        clicks.extend(clicked);
    }
    assert_eq!(clicks.len(), 4);
    assert!(session.view(Instant(2.2)).counting);
    (session, _) = session.update(Input::Delay(Seconds(0.25)));
    // Пятая доля через полсекунды после того, как четвёртый щелчок услышали
    let ends = clicks[3].at.0 + 0.25 + 0.5;
    let counting = |at| session.view(Instant(at)).counting;
    assert!(counting(ends - 0.01) && !counting(ends + 0.01));
}

/// Посреди песни отсчитывать нечего: метроном только появляется на экране.
#[test]
fn a_metronome_turned_on_midway_is_silent() {
    let (_, clicks, views) = demo_with_metronome(|i| match i {
        100 => Some(None),
        200 => Some(Some(TEMPO)),
        _ => None,
    });
    assert_eq!(clicks.len(), 4);
    assert_eq!(views[150].1.metronome, None);
    let (_, view) = views[250];
    let (pulse, (at, _)) = (view.metronome.unwrap(), view.position.unwrap());
    assert_eq!(pulse.count, at.0 as usize % 4);
    assert!(!pulse.is_counting());
}

/// Кадр анализа, который слышит уверенный Em.
fn frame(onset: f64, rms: f64) -> Frame {
    Frame {
        onset,
        rms,
        scores: [0.8, 0.1, 0.1, 0.0],
        steady: 1.0,
        muted: false,
        end: Samples(0),
    }
}

/// Полсекунды фона, потом `frames`. Возвращает фазу в конце и все удары.
fn listen(session: Session, frames: impl Iterator<Item = Frame>) -> (Session, Vec<Hit>) {
    let mut session = session;
    let mut all = Vec::new();
    let quiet = std::iter::repeat_n(frame(0.0, 1e-4), 50);
    for (i, frame) in quiet.chain(frames).enumerate() {
        let now = i as f64 / 100.0;
        let input = Input::Frame {
            frame: &frame,
            at: Instant(now),
        };
        (session, _) = session.update(input);
        let hits;
        (session, hits) = session.update(due(now, 0.1));
        all.extend(hits);
    }
    (session, all)
}

#[test]
fn a_single_noise_is_not_a_song() {
    let knock = std::iter::once(frame(1.0, 0.1));
    let silence = |n| std::iter::repeat_n(frame(0.0, 1e-4), n);
    let start = || Session::listening(config(), 100.0);
    let (session, _) = listen(start(), knock.clone().chain(silence(50)));
    assert_eq!(session.view(Instant(1.0)).phase, Phase::Locking);
    let (session, hits) = listen(start(), knock.chain(silence(400)));
    assert_eq!(session.view(Instant(4.5)).phase, Phase::Waiting);
    assert!(hits.is_empty());
}

/// В наушниках порог тишины медленно растёт, пока гитара не смолкает. Через минуту он догонял
/// негромкую игру, и барабаны начинали песню заново.
#[test]
fn a_long_quiet_performance_is_not_taken_for_silence() {
    let beat = |i: usize| i.is_multiple_of(70);
    let playing = (0..15_000).map(|i| frame(f64::from(u8::from(beat(i))), 0.05));
    let (session, _) = listen(Session::listening(config(), 100.0), playing.clone());
    assert_eq!(session.view(Instant(150.0)).phase, Phase::Playing);
    // Шум такой же громкости песней не считается
    let noise = std::iter::repeat_n(frame(0.0, 0.05), 3_000).map(|f| Frame {
        scores: [0.1; 4],
        ..f
    });
    let (session, _) = listen(Session::listening(config(), 100.0), playing.chain(noise));
    assert_eq!(session.view(Instant(180.0)).phase, Phase::Waiting);
}

#[test]
fn silence_ends_the_song_and_a_new_strum_starts_it_again() {
    let (take, rate) = recording("steady-83-acoustic");
    let silence = vec![0.0; 8 * rate.hz() as usize];
    let mic = [&take[..], &silence, &take].concat();
    let run = replay(&mic, rate, Tuning::default(), config());
    let mut phases: Vec<Phase> = run.views.iter().map(|(_, v)| v.phase).collect();
    phases.dedup();
    use Phase::{Locking, Playing, Waiting};
    assert_eq!(
        phases,
        [Waiting, Locking, Playing, Waiting, Locking, Playing]
    );
    let again = run.hits.windows(2).find(|w| w[1].beat < w[0].beat).unwrap();
    let pause = again[1].at.0 - again[0].at.0;
    assert!(pause > 8.0, "барабаны играли в тишине: пауза {pause}");
}

/// Программа слышала свою тарелку и начинала сначала.
#[test]
fn own_cymbal_is_not_a_guitar() {
    let phase = |bleed: bool| {
        let config = Config {
            start: 26,
            bpm: TEMPO,
            delay: Seconds(0.0),
            bleed,
            ..config()
        };
        let mut session = Session::listening(config, 100.0);
        // Ровная игра: удар по струнам на каждую восьмую, пока барабаны не вступят
        let strums = (0..700).map(|i| frame(if i % 25 == 0 { 1.0 } else { 0.0 }, 0.1));
        let hits;
        (session, hits) = listen(session, strums);
        assert!(!hits.is_empty(), "барабаны должны были вступить");
        let last = hits.last().unwrap().at.0;
        // Гитара замолчала, в микрофоне только хвост тарелки
        let mut now = 7.5;
        while session.view(Instant(now)).phase != Phase::Waiting {
            let silent = Frame {
                scores: [0.0; 4],
                ..frame(0.0, 1e-4)
            };
            let at = Instant(now);
            (session, _) = session.update(Input::Frame { frame: &silent, at });
            now += 0.01;
            assert!(now < 30.0, "тишина не закончила игру");
        }
        let ring = frame(1.0, 0.1);
        let at = Instant(last + 0.5);
        (session, _) = session.update(Input::Frame { frame: &ring, at });
        session.view(at).phase
    };
    assert_eq!(phase(false), Phase::Locking);
    assert_eq!(phase(true), Phase::Waiting);
}
