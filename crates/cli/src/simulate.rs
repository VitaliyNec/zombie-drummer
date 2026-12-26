//! `zd simulate`: весь путь программы в смоделированной комнате с разными часами.

use std::time;

use zd_audio::ears::{Ears, Health};
use zd_audio::player::{Listening, Search};
use zd_audio::simulated::{Room, SimulatedSound};
use zd_audio::sound::Sound;
use zd_core::chords::Tuning;
use zd_core::performer::{Choice, Latency};
use zd_core::replay::{Accuracy, Truth};
use zd_core::session::{Hit, Phase};
use zd_core::song::Song;
use zd_core::time::{Bpm, Instant, SampleRate, Seconds};
use zd_sampler::{KitName, Kits, Sampler, volume_gain};

use crate::guitar;

/// Условия эталонного замера: старт со второго круга, программа начинает с темпа 83.
const START: usize = 1;
const TEMPO: Bpm = Bpm(83.0);
/// Громкость барабанов, с которой программа открывается впервые.
const VOLUME: f32 = 80.0;

#[derive(Clone, PartialEq, Debug)]
pub struct Options {
    pub bpm: f64,
    pub cycles: usize,
    /// Темп метронома, если он включён.
    pub metronome: Option<f64>,
    /// Барабаны молчат, программа показывает, что расслышала.
    pub trial: bool,
    /// Тишина перед гитарой: на неё приходится отсчёт.
    pub quiet: Seconds,
    pub room: Room,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            bpm: 92.0,
            cycles: 8,
            metronome: None,
            trial: false,
            quiet: Seconds(4.0),
            room: Room {
                leak: 1.0,
                delay: Seconds(0.2),
                ppm: 50.0,
                jitter: Seconds(100e-6),
                lost: Vec::new(),
                swallowed: Seconds(0.0),
                seed: 1,
                muted_from: None,
            },
        }
    }
}

pub struct Outcome {
    /// Задержка, измеренная к началу игры по щелчкам отсчёта. `None`: в микрофоне их не слышно.
    pub checked: Option<Seconds>,
    /// Какой программа считала задержку в начале и после каждого уточнения.
    pub delays: Vec<Seconds>,
    pub accuracy: Option<Accuracy>,
    /// Только удары, назначенные после первого замера задержки во время игры.
    pub recovered: Option<Accuracy>,
    pub hits: usize,
    /// Когда звучали щелчки метронома.
    pub clicks: Vec<Instant>,
    /// Удары по струнам: настоящие и расслышанные в проверке.
    pub strums: Vec<(Instant, f64)>,
    pub heard_strums: Vec<Instant>,
    /// Сколько тактов из законченных программа поняла верно.
    pub chords: (usize, usize),
    /// Сколько раз программа решала, что гитара заиграла.
    pub starts: usize,
    /// Когда прозвучал первый удар по струнам.
    pub guitar_at: Instant,
    pub health: Health,
    /// Во сколько раз барабаны в микрофоне громче гитары.
    pub loudness: f64,
}

/// Одна игра. Время настоящее ни разу не используется, поэтому результат повторяется.
///
/// `rate`: частота микрофона, частота выхода берётся у `kits`.
pub fn play(kits: &Kits, rate: SampleRate, options: &Options) -> Result<Outcome, String> {
    play_with_bass(kits, rate, options, false)
}

fn play_with_bass(
    kits: &Kits,
    rate: SampleRate,
    options: &Options,
    bass: bool,
) -> Result<Outcome, String> {
    let failed = |e: &dyn std::fmt::Display| e.to_string();
    let take = guitar::play(rate, options.bpm, options.cycles, 0);
    let quiet = (options.quiet.0 * rate.hz()) as usize;
    let mut mic = vec![0.0; quiet];
    mic.extend(&take.audio);

    let sampler = Sampler::new(kits.clone(), KitName::Zeppelin, volume_gain(VOLUME), 7);
    let mut sound = SimulatedSound::new(mic, rate, kits.rate(), sampler, options.room.clone());
    let clocks = sound.clocks();
    let time_of = |at: Instant| clocks.mic(quiet as f64 + at.0 * rate.hz());
    let ears = Ears::new(&sound).map_err(|e| failed(&e))?;
    let latency = if options.room.leak > 0.0 {
        // Догадка нарочно неверная: программа должна найти задержку сама
        Latency::Unknown {
            estimate: Seconds(0.06),
        }
    } else {
        // В наушниках задержку измеряют один раз отдельно
        Latency::Remembered(options.room.delay)
    };

    let score = Song::built_in().map_err(|e| failed(&e))?.score();
    let choice = Choice {
        score,
        tuning: Tuning::default(),
        start: START,
        bpm: options.metronome.map_or(TEMPO, Bpm),
        repeat: false,
        nudge: Seconds(0.0),
        metronome: options.metronome.map(Bpm),
        trial: options.trial,
    };
    let mut listening = Listening::new(&mut sound, ears, choice, latency, Search::Inline, false);
    if bass {
        listening.set_bass(true, true);
        sound.send(zd_audio::sound::Command::BassVolume(volume_gain(65.0)));
    }
    let mut hits = Vec::new();
    // Когда гитара смолкнет, проверять уже нечего
    let end = time_of(take.strums.last().ok_or("в записи нет ударов")?.0);
    let mut clicks = Vec::new();
    let (mut heard_strums, mut chords) = (Vec::new(), (0, 0));
    let (mut starts, mut last) = (0, Phase::Waiting);
    let mut drums = 0.0;
    let mut delays = vec![listening.latency().seconds()];
    let mut checked = None;
    let mut recovered_from = None;
    while !sound.is_over() {
        let step;
        (listening, step) = listening.step(&mut sound);
        let step = step.map_err(|e| failed(&e))?;
        if step.found.is_some() && checked.is_none() && sound.now() >= time_of(Instant(0.0)) {
            recovered_from.get_or_insert(hits.len());
        }
        // Когда удар начался на самом деле, а не когда программа этого хотела
        hits.extend(step.hits.into_iter().map(|(hit, at)| Hit {
            at: clocks.output(at as f64),
            ..hit
        }));
        clicks.extend(step.clicks.iter().map(|&(_, at)| clocks.output(at as f64)));
        let phase = listening.view(sound.now()).phase;
        starts += usize::from(last == Phase::Waiting && phase == Phase::Locking);
        last = phase;
        if let Some(report) = listening.report() {
            heard_strums.extend(
                report
                    .last_strum
                    .filter(|at| heard_strums.last() != Some(at)),
            );
            if sound.now().0 < end.0 {
                chords = report.chords();
            }
        }
        if !step.heard {
            sound.wait();
        }
        if sound.now().0 < time_of(Instant(0.0)).0 {
            checked = listening.latency().path().map(|p| p.delay);
        }
        let delay = listening.latency().seconds();
        if delays.last() != Some(&delay) {
            delays.push(delay);
        }
        drums += sound.take_drum_energy();
    }
    let strums = take
        .strums
        .into_iter()
        .map(|(at, level)| (time_of(at), level))
        .collect();
    let beats: Vec<(Instant, _)> = take
        .beats
        .into_iter()
        .map(|(at, place)| (time_of(at), place))
        .collect();
    let guitar_at = beats.first().ok_or("в записи нет ни одной доли")?.0;
    let truth = Truth::new(beats);
    let guitar: f64 = take.audio.iter().map(|&x| f64::from(x).powi(2)).sum();
    Ok(Outcome {
        checked,
        delays,
        accuracy: truth.compare(&hits, options.room.delay),
        recovered: recovered_from.and_then(|i| truth.compare(&hits[i..], options.room.delay)),
        hits: hits.len(),
        clicks,
        strums,
        heard_strums,
        chords,
        starts,
        guitar_at,
        health: listening.health(),
        loudness: (drums / guitar).sqrt(),
    })
}

pub fn run(options: &Options) -> Result<(), String> {
    let rate = SampleRate::new(48_000).ok_or("частота 48 кГц не подходит")?;
    let kits = Kits::load(rate).map_err(|e| e.to_string())?;
    let clock = time::Instant::now();
    let outcome = play(&kits, rate, options)?;
    let ms = |s: Seconds| s.0 * 1000.0;
    println!(
        "Гитара {} BPM, кругов {}, задержка {:.0} мс, расхождение часов {:+} ppm",
        options.bpm,
        options.cycles,
        ms(options.room.delay),
        options.room.ppm
    );
    println!(
        "Барабаны в микрофоне громче гитары в {:.2} раза",
        outcome.loudness
    );
    match outcome.checked {
        Some(delay) => println!("Отсчёт: щелчки слышны, задержка {:.1} мс", ms(delay)),
        None => println!("Отсчёт: щелчков в микрофоне не слышно"),
    }
    let last = outcome.delays.last().copied().unwrap_or_default();
    println!("Задержка в конце игры {:.1} мс", ms(last));
    println!(
        "Расхождение часов по отметкам {:+.1} ppm, пропусков входа {}",
        outcome.health.drift_ppm, outcome.health.input_gaps
    );
    if options.metronome.is_some() {
        let early = outcome.clicks.iter().filter(|c| c.0 < outcome.guitar_at.0);
        println!(
            "Щелчков {}, из них до гитары {}. Начал игру {} раз",
            outcome.clicks.len(),
            early.count(),
            outcome.starts
        );
    }
    if options.trial {
        println!(
            "Проверка: ударов {}, расслышал {}, аккорды верны в {} тактах из {}",
            outcome.strums.len(),
            outcome.heard_strums.len(),
            outcome.chords.0,
            outcome.chords.1
        );
    }
    match outcome.accuracy {
        None => println!("Барабаны не вступили"),
        Some(a) => println!(
            "Ударов {}: медиана {:.1} мс, p95 {:.1} мс, мимо {:.1} %",
            outcome.hits,
            ms(a.median),
            ms(a.p95),
            a.lost_percent
        ),
    }
    if let Some(a) = outcome.recovered {
        println!(
            "После замера в игре: {} ударов, медиана {:.1} мс, p95 {:.1} мс, мимо {:.1} %",
            a.compared,
            ms(a.median),
            ms(a.p95),
            a.lost_percent
        );
    }
    println!("Прогон занял {:.1} с", clock.elapsed().as_secs_f64());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::thread;
    use zd_audio::player::{Checked, soundcheck};

    fn options(leak: f32, delay: f64, ppm: f64) -> Options {
        let base = Options::default();
        Options {
            room: Room {
                leak,
                delay: Seconds(delay),
                ppm,
                ..base.room
            },
            ..base
        }
    }

    /// Прогоняет случаи параллельно и отдаёт результаты в том же порядке.
    fn play_all(cases: &[Options]) -> Vec<Outcome> {
        play_at(48_000, 48_000, cases)
    }

    fn play_at(mic_hz: u32, output_hz: u32, cases: &[Options]) -> Vec<Outcome> {
        let rate = SampleRate::new(mic_hz).unwrap();
        let kits = Kits::load(SampleRate::new(output_hz).unwrap()).unwrap();
        let next = Mutex::new(0);
        let done = Mutex::new(Vec::new());
        thread::scope(|scope| {
            for _ in 0..thread::available_parallelism()
                .map_or(4, usize::from)
                .min(cases.len())
            {
                scope.spawn(|| {
                    loop {
                        let i = {
                            let mut next = next.lock().unwrap();
                            *next += 1;
                            *next - 1
                        };
                        let Some(case) = cases.get(i) else { break };
                        let outcome = play(&kits, rate, case).unwrap();
                        done.lock().unwrap().push((i, outcome));
                    }
                });
            }
        });
        let mut done = done.into_inner().unwrap();
        done.sort_by_key(|(i, _)| *i);
        done.into_iter().map(|(_, o)| o).collect()
    }

    /// Медиана в миллисекундах и доля промахов в процентах.
    fn report(case: &Options, o: &Outcome) -> (f64, f64) {
        let a = o.accuracy.expect("барабаны не вступили");
        println!(
            "утечка {} ({:.2} гитары), задержка {:.0} мс, {:+} ppm: по отсчёту {:?}, в конце {:.1} мс, \
             часы {:+.1} ppm, медиана {:.1} мс, p95 {:.1} мс, мимо {:.1} % из {}",
            case.room.leak,
            o.loudness,
            case.room.delay.0 * 1000.0,
            case.room.ppm,
            o.checked.map(|d| (d.0 * 10_000.0).round() / 10.0),
            o.delays.last().unwrap().0 * 1000.0,
            o.health.drift_ppm,
            a.median.0 * 1000.0,
            a.p95.0 * 1000.0,
            a.lost_percent,
            a.compared
        );
        (a.median.0 * 1000.0, a.lost_percent)
    }

    #[test]
    fn bass_in_the_microphone_does_not_disrupt_the_clock() {
        let rate = SampleRate::new(48_000).unwrap();
        let kits = Kits::load(rate).unwrap();
        let case = options(1.0, 0.2, 100.0);
        let outcome = play_with_bass(&kits, rate, &case, true).unwrap();
        let (median, lost) = report(&case, &outcome);
        assert_eq!(outcome.starts, 1);
        assert!(median <= 12.0 && lost <= 1.0);
    }

    #[test]
    fn follows_the_guitar_with_two_clocks_and_loud_drums() {
        let mut cases = Vec::new();
        for ppm in [-100.0, 100.0] {
            for leak in [0.5, 1.0, 2.0] {
                for delay in [0.04, 0.2, 0.4] {
                    cases.push(options(leak, delay, ppm));
                }
            }
        }
        let mut bad = 0;
        for (case, outcome) in cases.iter().zip(play_all(&cases)) {
            let (median, lost) = report(case, &outcome);
            bad += u32::from(median > 12.0 || lost > 1.0);
            let checked = outcome.checked.expect("щелчков отсчёта не слышно");
            assert!((checked.0 - case.room.delay.0).abs() < 0.003);
            assert!((outcome.health.drift_ppm - case.room.ppm).abs() < 2.0);
        }
        assert_eq!(bad, 0, "не прошли порог");
    }

    #[test]
    fn clocks_do_not_drift_apart_over_a_whole_song() {
        // Без поправки за 270 секунд набежало бы 27 мс
        let cases = [-100.0, 100.0].map(|ppm| Options {
            cycles: 26,
            ..options(1.0, 0.2, ppm)
        });
        for (case, outcome) in cases.iter().zip(play_all(&cases)) {
            let (median, lost) = report(case, &outcome);
            assert!(median <= 12.0 && lost <= 1.0);
            // Первая задержка: догадка, с которой программа начинает до отсчёта
            assert!(outcome.delays.len() > 1);
            for delay in &outcome.delays[1..] {
                assert!((delay.0 - 0.2).abs() < 0.001, "{delay:?}");
            }
        }
    }

    #[test]
    fn one_device_needs_no_correction() {
        let case = options(1.0, 0.2, 0.0);
        let outcome = play_all(std::slice::from_ref(&case)).remove(0);
        report(&case, &outcome);
        assert!(outcome.health.drift_ppm.abs() < 1.5);
        assert_eq!((outcome.health.input_gaps, outcome.health.restarts), (0, 0));
    }

    #[test]
    fn lost_blocks_are_counted_and_do_not_shift_the_drums() {
        let mut case = options(1.0, 0.2, 50.0);
        // По одному, пачкой в 50 мс и ещё раз под конец
        case.room.lost = [900, 2000, 2001, 2002, 2003, 2004, 5000].to_vec();
        let outcome = play_all(std::slice::from_ref(&case)).remove(0);
        let (median, lost) = report(&case, &outcome);
        assert!(median <= 12.0 && lost <= 1.0);
        assert_eq!(outcome.health.input_gaps, 3);
        assert!((outcome.health.lost.0 - 0.07).abs() < 0.001);
        assert!((outcome.delays.last().unwrap().0 - 0.2).abs() < 0.002);
    }

    #[test]
    fn finds_the_delay_while_playing_if_the_count_in_was_swallowed() {
        let mut case = options(1.0, 0.25, 50.0);
        case.room.swallowed = Seconds(4.0);
        case.cycles = 12;
        let outcome = play_all(std::slice::from_ref(&case)).remove(0);
        report(&case, &outcome);
        assert_eq!(outcome.checked, None);
        println!("задержки: {:?}", outcome.delays);
        assert!((outcome.delays.last().unwrap().0 - 0.25).abs() < 0.002);
        let recovered = outcome.recovered.expect("после замера нет ударов");
        println!("После замера: {recovered:?}");
        assert!(recovered.compared * 2 >= outcome.accuracy.unwrap().compared);
        assert!(recovered.median.0 <= 0.012 && recovered.lost_percent <= 1.0);
    }

    #[test]
    fn works_at_different_rates() {
        for (mic, output) in [(44_100, 48_000), (48_000, 44_100), (96_000, 48_000)] {
            let case = options(1.0, 0.2, 80.0);
            let outcome = play_at(mic, output, std::slice::from_ref(&case)).remove(0);
            println!("вход {mic} Гц, выход {output} Гц:");
            let (median, lost) = report(&case, &outcome);
            assert!(median <= 12.0 && lost <= 1.0);
        }
    }

    #[test]
    fn headphones_do_not_pretend_to_be_measured() {
        let case = options(0.0, 0.2, 50.0);
        let outcome = play_all(std::slice::from_ref(&case)).remove(0);
        let (median, lost) = report(&case, &outcome);
        assert!(median <= 12.0 && lost <= 1.0);
        assert_eq!((outcome.checked, outcome.delays.len()), (None, 1));
    }

    /// Щелчки из колонок слышит и микрофон. Принимать их за гитару нельзя, а гитару, которая играет
    /// точно под них, нельзя пропустить.
    #[test]
    fn the_metronome_is_not_mistaken_for_a_guitar() {
        let with = |leak, metronome| Options {
            metronome: Some(metronome),
            quiet: Seconds(6.0),
            ..options(leak, 0.2, 50.0)
        };
        // Свой темп, чуть медленнее, быстрее и совсем чужой: гитара всегда главнее
        let cases = [
            with(1.0, 92.0),
            with(0.0, 92.0),
            with(1.0, 88.0),
            with(1.0, 95.0),
            with(0.5, 70.0),
            with(0.0, 115.0),
            with(0.5, 64.0),
        ];
        for (case, outcome) in cases.iter().zip(play_all(&cases)) {
            let early = outcome
                .clicks
                .iter()
                .filter(|c| c.0 < outcome.guitar_at.0)
                .count();
            println!(
                "метроном {:?}: щелчков {}, до гитары {early}",
                case.metronome,
                outcome.clicks.len()
            );
            let (median, lost) = report(case, &outcome);
            assert_eq!(
                (outcome.clicks.len(), early),
                (4, 4),
                "щёлкает только отсчёт"
            );
            assert_eq!(outcome.starts, 1, "щелчок приняли за гитару");
            assert!(median <= 12.0 && lost <= 1.0);
        }
    }

    /// Проверка: барабаны молчат, а каждый удар по струнам и каждый аккорд виден. Щелчки метронома
    /// в колонках за удары не считаются.
    #[test]
    fn the_trial_shows_every_strum_and_chord() {
        let trial = |leak, metronome| Options {
            trial: true,
            metronome,
            ..options(leak, 0.2, 50.0)
        };
        let cases = [trial(1.0, None), trial(1.0, Some(92.0)), trial(0.0, None)];
        for (case, o) in cases.iter().zip(play_all(&cases)) {
            let is_near = |a: Instant, b: Instant| (a - b).0.abs() < 0.05;
            let found = |s: Instant| o.heard_strums.iter().any(|&h| is_near(h, s));
            let real = |h: Instant| o.strums.iter().any(|&(s, _)| is_near(h, s));
            // Сильные: доли и восьмые. Тихие шестнадцатые между ними трекер и сам почти не слышит
            let (loud, soft): (Vec<_>, Vec<_>) =
                o.strums.iter().partition(|(_, level)| *level > 0.5);
            let count = |strums: &[(Instant, f64)]| strums.iter().filter(|s| found(s.0)).count();
            let (loud_found, soft_found) = (count(&loud), count(&soft));
            let extra = o.heard_strums.iter().filter(|&&h| !real(h)).count();
            println!(
                "метроном {:?}, утечка {}: сильных ударов {loud_found} из {}, тихих {soft_found} из {}, \
                 лишних {extra}, аккорды {:?}",
                case.metronome,
                case.room.leak,
                loud.len(),
                soft.len(),
                o.chords
            );
            assert_eq!(o.hits, 0, "барабаны должны молчать");
            assert_eq!(o.chords, (8, 8));
        }
    }

    /// Как у пользователя: барабаны заиграли, и обработка звука заглушила микрофон.
    #[test]
    fn a_muting_microphone_does_not_restart_the_song() {
        let muted = |metronome| {
            let mut case = options(1.0, 0.15, 50.0);
            case.room.muted_from = Some(Seconds(2.4));
            case.metronome = metronome;
            case
        };
        // Гитарист вступает под метроном, поэтому сначала узнаём, когда приходят его доли
        let mut with_clicks = muted(Some(92.0));
        let probe = play_all(std::slice::from_ref(&with_clicks)).remove(0);
        let delay = with_clicks.room.delay;
        let beat = 60.0 / 92.0;
        let early = probe.guitar_at - (*probe.clicks.last().unwrap() + delay);
        let late = (early.0 / beat).ceil() * beat - early.0;
        with_clicks.quiet = Seconds(with_clicks.quiet.0 + late);
        let cases = [muted(None), with_clicks];
        let outcomes = play_all(&cases);
        for (case, outcome) in cases.iter().zip(&outcomes) {
            report(case, outcome);
            assert_eq!(outcome.starts, 1, "игра началась заново");
        }
        // Гитару не слышно, но с метрономом темп держать легко
        let a = outcomes[1].accuracy.unwrap();
        assert!(a.p95.0 < 0.04 && a.lost_percent <= 1.0, "{a:?}");
    }

    /// Раньше прошлый запуск не закрывался и подмешивал в запись тишину. Здесь каждый блок обязан
    /// начинаться там, где кончился предыдущий, а пять саундчеков подряд обязаны совпасть.
    #[test]
    fn repeated_starts_agree_and_do_not_tear_the_sound() {
        let rate = SampleRate::new(48_000).unwrap();
        let kits = Kits::load(rate).unwrap();
        let mut delays = Vec::new();
        for seed in 1..=5 {
            let mut room = options(1.0, 0.2, 50.0).room;
            room.jitter = Seconds(300e-6);
            room.seed = seed;
            let silence = vec![0.0; 3 * 48_000];
            let sampler = Sampler::new(kits.clone(), KitName::Zeppelin, volume_gain(VOLUME), 7);
            let mut sound = SimulatedSound::new(silence, rate, rate, sampler, room);
            let mut ears = Ears::new(&sound).unwrap();
            let mut last: Option<Instant> = None;
            let checked = soundcheck(&mut sound, &mut ears, |block| {
                if let Some(last) = last.replace(block.end) {
                    let length = block.mic.len() as f64 / rate.hz();
                    let gap = (block.end - last).0 - length;
                    assert!(gap.abs() < 0.001, "запуск {seed}: разрыв {gap} с");
                }
                true
            });
            let Ok(Checked::Heard(path)) = checked else {
                panic!("запуск {seed}: свиста не слышно");
            };
            delays.push(path.delay.0 * 1000.0);
        }
        println!("{delays:.2?}");
        let (low, high) = delays
            .iter()
            .fold((f64::MAX, 0.0_f64), |(a, b), &x| (a.min(x), b.max(x)));
        assert!(high - low <= 3.0, "{delays:?}");
    }
}
