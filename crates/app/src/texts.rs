//! Всё, что программа говорит человеку: чистые функции от состояния и языка.

use std::fmt::Write as _;

use zd_audio::devices::{DeviceInfo, is_one_headset};
use zd_audio::engine::{Delay, Stage};
use zd_audio::sound::{Device, SoundError};
use zd_core::chords::Chord;
use zd_core::midi::MidiError;
use zd_core::session::{Phase, View};
use zd_core::song::{Lane, STEPS, Stroke};
use zd_core::time::{CyclePos, Seconds};
use zd_core::trial::{Bar, Change, IN_TIME, Report};

use crate::lang::Lang;
use crate::model::{Cell, Cue, MidiProblem, Model, Note};
use crate::subtitles::Misfit;

pub fn help(l: Lang) -> &'static str {
    l.pick("Довідка", "Help")
}

pub fn chords(l: Lang) -> &'static str {
    l.pick("Акорди", "Chords")
}

pub fn strumming(l: Lang) -> &'static str {
    l.pick("Бій", "Strumming")
}

pub fn form(l: Lang) -> &'static str {
    l.pick("Форма пісні", "Song form")
}

pub fn words(l: Lang) -> &'static str {
    l.pick("Текст з акордами", "Lyrics with chords")
}

/// Аккордов в тексте части больше или меньше, чем в ней тактов.
pub fn misfit(l: Lang, name: &str, misfit: &Misfit) -> String {
    let Misfit { chords, bars, .. } = misfit;
    let end = if chords < bars {
        l.pick("субтитри скінчаться раніше", "the subtitles will end early")
    } else {
        l.pick(
            "зайве в субтитри не потрапить",
            "the rest won't get into the subtitles",
        )
    };
    l.pick(
        format!("{name}: акордів {chords}, а тактів {bars}, {end}."),
        format!("{name}: {chords} chords for {bars} bars, {end}."),
    )
}

/// Сколько ждать следующих слов.
pub fn rest(l: Lang, beats: f64) -> String {
    let bars = (beats / 4.0).ceil().max(1.0) as usize;
    let bars = match l {
        Lang::Uk => plural(bars, ["такт", "такти", "тактів"]),
        Lang::En if bars == 1 => "1 bar".into(),
        Lang::En => format!("{bars} bars"),
    };
    l.pick(format!("Слова через {bars}"), format!("Words in {bars}"))
}

/// Строка под заголовком на бумаге.
pub fn song_line(l: Lang) -> &'static str {
    l.pick(
        "Звичайний стрій (E A D G B E), 4/4, по такту на акорд.",
        "Standard tuning (E A D G B E), 4/4, one bar per chord.",
    )
}

/// Столько долей вступления гитара играет одна.
const ALONE: f64 = 12.0;

pub fn title(l: Lang) -> &'static str {
    l.pick("Барабани до Zombie", "Drums for Zombie")
}

pub fn ms(l: Lang, time: Seconds) -> String {
    let unit = l.pick("мс", "ms");
    format!("{:.0} {unit}", time.0 * 1000.0)
}

/// Число и слово к нему: 1 удар, 3 удари, 11 ударів.
fn plural(n: usize, [one, few, many]: [&str; 3]) -> String {
    let word = match (n % 10, n % 100) {
        (_, 11..=14) => many,
        (1, _) => one,
        (2..=4, _) => few,
        _ => many,
    };
    format!("{n} {word}")
}

fn strums(l: Lang, n: usize) -> String {
    match l {
        Lang::Uk => plural(n, ["удар", "удари", "ударів"]),
        Lang::En if n == 1 => "1 strum".into(),
        Lang::En => format!("{n} strums"),
    }
}

/// То же об ударах барабанов.
fn hits(l: Lang, n: usize) -> String {
    match l {
        Lang::Uk => strums(l, n),
        Lang::En if n == 1 => "1 hit".into(),
        Lang::En => format!("{n} hits"),
    }
}

/// Строка состояния.
pub fn status(model: &Model) -> String {
    let l = model.lang();
    match &model.live.stage {
        Stage::Idle => match &model.said {
            Some(said) => note(l, said),
            None => l
                .pick(
                    "Натисни «Слухати гітару». Після чотирьох клацань починай з Em на першу долю.",
                    "Press “Listen to guitar”. After four clicks start with Em on beat one.",
                )
                .into(),
        },
        Stage::Preparing => l.pick("Готую барабани.", "Getting the drums ready.").into(),
        Stage::Measuring => whistling(l).into(),
        Stage::Demo(_) => l
            .pick(
                "Грає партія без гітари. Порівняй із записом і поправ удари в сітці.",
                "Playing the part without a guitar. Compare it with the record and fix hits in \
                 the grid.",
            )
            .into(),
        Stage::Away(error) => {
            let error = sound_error(l, error);
            let back = l.pick(
                "Щойно він повернеться, продовжу сам.",
                "I'll carry on as soon as it is back.",
            );
            format!("{error} {back}")
        }
        Stage::Listening(_) if model.live.overloaded => l
            .pick(
                "Вхід перевантажено. Зменш гучність мікрофона або відсунь його від гітари.",
                "The input is overloaded. Turn the microphone down or move it away from the \
                 guitar.",
            )
            .into(),
        Stage::Listening(view) if model.trial.is_some() => checking(l, view).into(),
        Stage::Listening(view) => listening(l, view, model.part.midi().is_some()).into(),
    }
}

fn whistling(l: Lang) -> &'static str {
    l.pick(
        "Слухаю свист, дві секунди.",
        "Listening to the whistle, two seconds.",
    )
}

/// То же в проверке: барабаны молчат.
fn checking(l: Lang, view: &View) -> &'static str {
    match view.phase {
        Phase::Waiting if view.counting => listening(l, view, false),
        Phase::Waiting => l.pick(
            "Перевірка, барабани мовчать. Починай з Em на першу долю.",
            "Check, the drums are silent. Start with Em on beat one.",
        ),
        Phase::Locking | Phase::Finished => listening(l, view, false),
        Phase::Playing if view.confidence < 0.5 => listening(l, view, false),
        Phase::Playing => l.pick(
            "Перевірка: грай як завжди, нижче видно, що я чую.",
            "Check: play as usual, what I hear is shown below.",
        ),
    }
}

/// Что сказать, пока барабаны ещё не вступили: крупно и мельче под ним.
pub fn cue(l: Lang, cue: Cue) -> (&'static str, &'static str) {
    match cue {
        Cue::Count(_) => l.pick(
            ("Рахую", "Гітара вступає після четвертого клацання"),
            ("Counting", "The guitar comes in after the fourth click"),
        ),
        Cue::Enter => l.pick(
            ("Твій вихід! Грай Em", "Далі C, G, D/F# по такту на акорд"),
            ("Your turn! Play Em", "Then C, G, D/F#, a bar per chord"),
        ),
        Cue::Keep => l.pick(
            ("Грай далі", "Ловлю твій темп"),
            ("Keep playing", "Catching your tempo"),
        ),
    }
}

fn listening(l: Lang, view: &View, midi: bool) -> &'static str {
    let intro = |(at, _): (CyclePos, _)| view.cycle == 0 && at.0 < ALONE && !midi;
    match view.phase {
        Phase::Waiting if view.counting => l.pick(
            "Рахую до чотирьох. Після четвертого клацання починай з Em.",
            "Counting to four. Start with Em after the fourth click.",
        ),
        Phase::Waiting => l.pick(
            "Готово. Починай з Em на першу долю.",
            "Ready. Start with Em on beat one.",
        ),
        Phase::Locking => l.pick("Чую тебе, ловлю темп.", "I hear you, catching the tempo."),
        Phase::Finished => l.pick(
            "Пісня скінчилася. Зараз почну слухати спочатку.",
            "The song is over. I'll start listening from the top.",
        ),
        Phase::Playing if view.deaf => l.pick(
            "Тримаю останній темп: поки грають барабани, гітару я майже не чую.",
            "Holding the last tempo: I can barely hear the guitar while the drums play.",
        ),
        Phase::Playing if view.voice => l.pick(
            "Чую голос гучніше за гітару, тож тримаю останній темп. Посунь мікрофон до гітари.",
            "Your voice is louder than the guitar, so I hold the last tempo. Move the microphone \
             closer to the guitar.",
        ),
        Phase::Playing if view.confidence < 0.5 => l.pick(
            "Гублю місце. Зіграй Em і на першу долю натисни «Зараз раз» або Enter.",
            "Losing my place. Play Em and press “Beat one now” or Enter on beat one.",
        ),
        Phase::Playing if view.position.is_some_and(intro) => l.pick(
            "Темп спіймав. Перші три такти гітара сама, барабани вступлять у четвертому.",
            "Got the tempo. The guitar plays alone for three bars, the drums come in on the \
             fourth.",
        ),
        Phase::Playing => l.pick("Тримаю твій темп.", "Following your tempo."),
    }
}

/// Что запомнило окно: итог последнего действия или ошибка.
pub fn note(l: Lang, note: &Note) -> String {
    let text = match note {
        Note::NoFolder(why) => {
            let text = l.pick(
                "Тека налаштувань недоступна, тому вони не збережуться.",
                "The settings folder is not available, so they won't be saved.",
            );
            return format!("{text} {why}");
        }
        Note::Failed(error) => return sound_error(l, error),
        Note::Crashed => l.pick(
            "Внутрішня помилка: гра зупинилася. Перезапусти програму, подробиці в журналі.",
            "Internal error: playing has stopped. Restart the program, details are in the log.",
        ),
        Note::Stopped => l.pick("Зупинено.", "Stopped."),
        Note::DemoStopped => l.pick(
            "Зупинено. Наступний запуск почнеться з цього кола.",
            "Stopped. Next time it starts from this round.",
        ),
        Note::TrialStopped => l.pick(
            "Перевірку зупинено. Нижче те, що я розчув.",
            "The check is stopped. What I heard is below.",
        ),
        Note::DemoOver => l.pick(
            "Партія скінчилася. Наступний запуск почнеться спочатку.",
            "The part is over. Next time it starts from the top.",
        ),
        Note::Whistling => whistling(l),
        Note::Measured(delay) => {
            let delay = ms(l, *delay);
            return l.pick(
                format!("Готово: {delay}. Виміряй знову, якщо зміниш навушники або вхід."),
                format!("Done: {delay}. Measure again if you change headphones or input."),
            );
        }
        Note::WhistleLost => l.pick(
            "Свисту не розчув. Притисни навушник до мікрофона, зроби гучніше й повтори.",
            "Didn't hear the whistle. Press the earphone to the microphone, turn it up and try \
             again.",
        ),
        Note::MidiPlays => l.pick(
            "Зараз грає MIDI. Прибери його, щоб правити вбудовану партію.",
            "MIDI is playing now. Remove it to edit the built-in part.",
        ),
        Note::MidiLoaded {
            name,
            hits: n,
            halved,
        } => {
            let n = hits(l, *n);
            let halved = match (halved, l) {
                (false, _) => "",
                (true, Lang::Uk) => " Файл записано в подвійному темпі, перерахував удвічі.",
                (true, Lang::En) => " The file was in double tempo, so I halved it.",
            };
            let shift = l.pick(
                "Якщо частини не збіглися, зсунь на такт.",
                "If the sections don't line up, shift it by a bar.",
            );
            return format!("{name}: {n}.{halved} {shift}");
        }
        Note::MidiFailed { name, why } => return midi_problem(l, name, why),
        Note::TapeShort => l.pick(
            "Спершу пограй із програмою, хоча б пів хвилини.",
            "Play with the program first, half a minute at least.",
        ),
        Note::TapeSaved { name, length } => {
            let s = format!("{:.0}", length.0);
            return l.pick(
                format!("Файл {name}: останні {s} с."),
                format!("File {name}: the last {s} s."),
            );
        }
        Note::TapeEmpty => l.pick("Записувати поки нічого.", "Nothing to save yet."),
        Note::TapeFailed(why) => {
            let text = l.pick("Зберегти не вийшло.", "Could not save.");
            return format!("{text} {why}");
        }
        Note::Recorded {
            name,
            length,
            measured,
            muted,
        } => {
            let length = clock(*length);
            let mut text = l.pick(
                format!("Записано: {name}, {length}."),
                format!("Recorded: {name}, {length}."),
            );
            if *muted {
                text += l.pick(
                    " Обробка мікрофона місцями заглушила гітару.",
                    " The microphone processing muted the guitar in places.",
                );
            }
            if !*measured {
                text += l.pick(
                    " Затримку не виміряно, тому барабани в записі можуть не збігатися з гітарою.",
                    " The delay is not measured, so the drums may be off the guitar in it.",
                );
            }
            return text;
        }
        Note::NotRecorded(why) => {
            let text = l.pick("Гру не записано.", "The play was not recorded.");
            return format!("{text} {why}");
        }
        Note::NotOpened(why) => {
            let text = l.pick("Не відкрилося.", "Could not open.");
            return format!("{text} {why}");
        }
        Note::Printing => l.pick(
            "Відкриваю сторінку в браузері, друк почнеться там.",
            "Opening the page in the browser, printing starts there.",
        ),
        Note::NotPrinted(why) => {
            let text = l.pick(
                "Не вдалося відкрити сторінку для друку.",
                "Could not open the page for printing.",
            );
            return format!("{text} {why}");
        }
    };
    text.into()
}

fn midi_problem(l: Lang, name: &str, why: &MidiProblem) -> String {
    let error = match why {
        MidiProblem::Unreadable(why) => {
            let text = l.pick("не читається", "can't be read");
            return format!("{name} {text}: {why}");
        }
        MidiProblem::TooBig => {
            let text = l.pick("файл завеликий", "the file is too big");
            return format!("{name}: {text}.");
        }
        MidiProblem::Wrong(error) => error,
    };
    match error {
        MidiError::NotMidi => l.pick("Це не MIDI-файл.", "This is not a MIDI file."),
        MidiError::Smpte => l.pick(
            "Файл розмічено в секундах (SMPTE), а не в долях. Такий не підійде.",
            "The file is timed in seconds (SMPTE), not in beats. It won't do.",
        ),
        MidiError::NoDrums => l.pick(
            "У файлі немає ударних на 10-му каналі.",
            "The file has no drums on channel 10.",
        ),
        MidiError::TooLong => l.pick(
            "Файл зіпсовано: удари розкидані на багато годин.",
            "The file is broken: its hits are spread over many hours.",
        ),
    }
    .into()
}

fn sound_error(l: Lang, error: &SoundError) -> String {
    use Device::{Input, Output};
    match error {
        SoundError::Lost { device: Input } => l.pick(
            "Вхід від'єднався. Перевір кабель або вибери інший вхід.",
            "The input is gone. Check the cable or choose another input.",
        ),
        SoundError::Lost { device: Output } => l.pick(
            "Вихід від'єднався. Перевір навушники або вибери інший вихід.",
            "The output is gone. Check the headphones or choose another output.",
        ),
        SoundError::Busy { device: Input } => l.pick(
            "Вхід зайнятий іншою програмою. Закрий її та спробуй знову.",
            "Another program is using the input. Close it and try again.",
        ),
        SoundError::Busy { device: Output } => l.pick(
            "Вихід зайнятий іншою програмою. Закрий її та спробуй знову.",
            "Another program is using the output. Close it and try again.",
        ),
        SoundError::Forbidden => l.pick(
            "Windows не дає доступу до мікрофона. Дозволь його: Параметри → Конфіденційність → \
             Мікрофон, пункт «Дозволити класичним програмам доступ до мікрофона».",
            "Windows blocks the microphone. Allow it: Settings → Privacy → Microphone, “Let \
             desktop apps access your microphone”.",
        ),
        SoundError::Missing { device: Input } => l.pick(
            "Не знайшов жодного мікрофона чи аудіоінтерфейсу.",
            "No microphone or audio interface found.",
        ),
        SoundError::Missing { device: Output } => l.pick(
            "Не знайшов ні навушників, ні колонок.",
            "No headphones or speakers found.",
        ),
        // Что именно делали, есть в логе
        SoundError::Failed { reason, .. } => {
            let text = l.pick("Не вдалося увімкнути звук", "Could not turn the sound on");
            return format!("{text}: {reason}");
        }
    }
    .into()
}

/// Предупреждения, которые не мешают играть.
pub fn warnings(model: &Model) -> Vec<&'static str> {
    let l = model.lang();
    let mut warnings = Vec::new();
    let listening = matches!(model.live.stage, Stage::Listening(_));
    // Пока идёт отсчёт, задержка как раз измеряется
    let counting = model.view().is_some_and(|view| view.counting);
    if listening && !counting && model.live.delay == Delay::Unknown {
        warnings.push(l.pick(
            "Барабанів у мікрофоні не чую, отже ти в навушниках. Один раз виміряй затримку в \
             налаштуваннях.",
            "I don't hear the drums in the microphone, so you must be wearing headphones. \
             Measure the delay once in the settings.",
        ));
    }
    if listening && model.deafened && !model.settings.direct {
        warnings.push(l.pick(
            "Мікрофон глухне, щойно вступають барабани: Windows глушить їх, а з ними й гітару. \
             Увімкни в налаштуваннях «Мікрофон лише для цієї програми».",
            "The microphone goes deaf when the drums come in: Windows mutes them and the guitar \
             too. Turn on “Microphone for this program only” in the settings.",
        ));
    } else if listening && model.deafened {
        warnings.push(l.pick(
            "Мікрофон глухне, щойно вступають барабани: їх глушить обробка звуку, а з ними й \
             гітару. Вимкни в мікрофона поліпшення звуку й шумозаглушення або надінь навушники. \
             Зупинку гітари я можу не почути, тоді тисни «Зупинити».",
            "The microphone goes deaf when the drums come in: sound processing mutes them and \
             the guitar too. Turn off audio enhancements and noise suppression for the \
             microphone or use headphones. I may miss the moment you stop, then press “Stop”.",
        ));
    } else if listening && model.live.processed {
        warnings.push(l.pick(
            "Цей вхід не віддає чистий звук: Windows може глушити гітару як шум. Якщо місце \
             губиться, вибери інший вхід.",
            "This input does not give clean sound: Windows may mute the guitar as noise. If I \
             keep losing my place, choose another input.",
        ));
    }
    let pair = model.pair();
    let find = |devices: &[DeviceInfo], id: Option<String>| {
        devices.iter().find(|d| Some(&d.id) == id.as_ref()).cloned()
    };
    let input = find(&model.inputs, pair.input);
    let output = find(&model.outputs, pair.output);
    if let (Some(input), Some(output)) = (input, output)
        && is_one_headset(&input, &output)
    {
        warnings.push(l.pick(
            "Мікрофон і навушники: одна Bluetooth-гарнітура. Windows може перевести її в режим \
             дзвінка, і звук різко погіршиться. Краще взяти інший мікрофон.",
            "The microphone and the headphones are one Bluetooth headset. Windows may switch it \
             to call mode and the sound will get much worse. Better use another microphone.",
        ));
    }
    warnings
}

/// Минуты и секунды.
fn clock(length: Seconds) -> String {
    let seconds = length.0 as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Подпись о записи, пока она идёт.
pub fn recording(l: Lang, recorded: Option<Seconds>) -> String {
    match recorded {
        Some(length) => format!("{} {}", l.pick("Запис", "Recording"), clock(length)),
        None => l
            .pick(
                "Запис почнеться з гітарою",
                "Recording starts with the guitar",
            )
            .into(),
    }
}

/// Подпись у индикатора входа.
pub fn heard(model: &Model) -> String {
    let l = model.lang();
    match &model.live.stage {
        Stage::Listening(View {
            heard: Some(chord), ..
        }) => format!("{} {}", l.pick("Чую", "I hear"), chord.name()),
        Stage::Listening(_) => l.pick("Мікрофон увімкнено", "Microphone on").into(),
        Stage::Measuring => l.pick("Міряю затримку", "Measuring the delay").into(),
        Stage::Idle | Stage::Preparing | Stage::Demo(_) | Stage::Away(_) => {
            l.pick("Мікрофон вимкнено", "Microphone off").into()
        }
    }
}

/// Итог проверки об ударах одной строкой: сколько, насколько ровно и какой бой.
pub fn trial(l: Lang, report: &Report) -> String {
    if report.strums == 0 {
        return l
            .pick("Ударів по струнах поки не чую.", "No strums heard yet.")
            .into();
    }
    let heard = l.pick("Чую", "I hear");
    let strums = strums(l, report.strums);
    let Some(evenness) = report.evenness() else {
        let text = l.pick("ловлю місце в пісні", "finding the place in the song");
        return format!("{heard} {strums}, {text}.");
    };
    let off = ms(l, evenness.off);
    let off = l.pick(
        format!("у середньому повз сітку на {off}"),
        format!("{off} off the grid on average"),
    );
    let pattern = match report.pattern() {
        Some(steps) => format!("{}: {}. ", l.pick("Бій", "Strumming"), pattern(l, steps)),
        None => String::new(),
    };
    format!("{pattern}{heard} {strums}, {off}.")
}

/// Бой счётом: «1, 2, 2і, 3 і між ними 2 на шістнадцяті».
pub fn pattern(l: Lang, steps: [bool; STEPS]) -> String {
    let mut said = String::new();
    for step in (0..STEPS).step_by(2).filter(|&step| steps[step]) {
        if !said.is_empty() {
            said.push_str(", ");
        }
        let _ = write!(said, "{}{}", step / 4 + 1, half(l, step));
    }
    let between = steps.iter().skip(1).step_by(2).filter(|on| **on).count();
    if between > 0 {
        let more = match l {
            Lang::Uk => format!(" і між ними {between} на шістнадцяті"),
            Lang::En => format!(" plus {between} on the sixteenths between"),
        };
        said.push_str(&more);
    }
    said
}

/// Как считают вслух вторую половину доли.
pub fn half(l: Lang, step: usize) -> &'static str {
    if step.is_multiple_of(4) {
        ""
    } else {
        l.pick("і", "&")
    }
}

/// Итог проверки о переходах одной строкой.
pub fn changes(l: Lang, report: &Report) -> String {
    let Some(last) = report.changes.last() else {
        return l
            .pick(
                "Переходів поки не чув: зміни акорд.",
                "No chord changes heard yet: switch the chord.",
            )
            .into();
    };
    let mut said = match report.in_time() {
        (_, 0) => String::new(),
        (right, all) => l.pick(
            format!("Останні переходи: вчасно {right} з {all}. "),
            format!("Last changes: {right} of {all} on time. "),
        ),
    };
    let (from, to) = (last.from.name(), last.to.name());
    let _ = write!(said, "{from} → {to}");
    if let Some(late) = report.late(last) {
        let _ = write!(said, " {}", late_by(l, late));
    }
    said.push('.');
    if let (right, all @ 1..) = report.chords() {
        said.push_str(&l.pick(
            format!(" За формою пісні {right} з {all} тактів."),
            format!(" {right} of {all} bars match the song."),
        ));
    }
    said
}

/// «Вовремя» или на сколько мимо первой доли.
pub fn late_by(l: Lang, late: Seconds) -> String {
    let by = ms(l, Seconds(late.0.abs()));
    if late.0.abs() <= IN_TIME.0 {
        l.pick("вчасно", "on time").into()
    } else if late.0 > 0.0 {
        l.pick(format!("пізніше на {by}"), format!("{by} late"))
    } else {
        l.pick(format!("раніше на {by}"), format!("{by} early"))
    }
}

/// Что расслышано в такте, рядом с ожидаемым аккордом: «Em → C вовремя».
pub fn heard_in_bar(
    l: Lang,
    chord: Chord,
    right: bool,
    change: Option<(&Change, Option<Seconds>)>,
) -> String {
    match change {
        _ if !right => {
            let (hear, wrong) = l.pick(("чую", "не те"), ("I hear", "not it"));
            format!("{hear} {}, {wrong}", chord.name())
        }
        Some((change, Some(late))) => {
            let (from, to) = (change.from.name(), change.to.name());
            format!("{from} → {to} {}", late_by(l, late))
        }
        _ => format!("{} {}", l.pick("чую", "I hear"), chord.name()),
    }
}

/// Такт проверки вслух, для экранного диктора.
pub fn trial_bar(
    l: Lang,
    number: usize,
    expected: Chord,
    bar: Option<&Bar>,
    change: Option<(&Change, Option<Seconds>)>,
) -> String {
    let heard = match bar.and_then(Bar::heard) {
        None => l.pick("акорд ще не розчутий", "no chord heard yet").into(),
        Some(chord) => format!("{} {}", l.pick("чую", "I hear"), chord.name()),
    };
    let change = change.map_or(String::new(), |(change, late)| {
        let late = late.map_or(String::new(), |late| format!(" {}", late_by(l, late)));
        let (from, to) = (change.from.name(), change.to.name());
        format!(", {} {from} → {to}{late}", l.pick("перехід", "change"))
    });
    let strums = strums(l, bar.map_or(0, |bar| bar.strums.len()));
    let (bar, wait) = l.pick(("Такт", "чекаю"), ("Bar", "waiting for"));
    let expected = expected.name();
    format!(
        "{bar} {}, {wait} {expected}, {heard}{change}, {strums}",
        number + 1
    )
}

/// Заполнение индикатора: 0..1, три декады.
pub fn meter(level: f64) -> f32 {
    if level <= 0.0 {
        return 0.0;
    }
    (1.0 + (level * 2.0).log10() / 3.0).clamp(0.0, 1.0) as f32
}

pub fn delay(l: Lang, delay: Delay) -> String {
    let (delay, how) = match delay {
        Delay::Unknown => return l.pick("не виміряна", "not measured").into(),
        Delay::Remembered(delay) => (delay, l.pick("виміряна раніше", "measured earlier")),
        Delay::Measured(delay) => (
            delay,
            l.pick("виміряна з колонок", "measured from the speakers"),
        ),
    };
    format!("{}, {how}", ms(l, delay))
}

pub fn nudge(l: Lang, ms: i32) -> String {
    match ms {
        0 => l.pick("без зсуву", "no shift").into(),
        1.. => l.pick(format!("{ms} мс пізніше"), format!("{ms} ms later")),
        _ => l.pick(format!("{} мс раніше", -ms), format!("{} ms earlier", -ms)),
    }
}

pub fn tuning(l: Lang, semitones: i8) -> String {
    match semitones {
        -2 => l.pick("На тон нижче", "One tone down").into(),
        -1 => l.pick("На півтону нижче", "Half a tone down").into(),
        0 => l.pick("Стандартний стрій", "Standard tuning").into(),
        n => l.pick(format!("Капо на {n}-му ладу"), format!("Capo on fret {n}")),
    }
}

/// Часть песни. Внутри партии названия всегда одни, русские: по ним она сверена с JS.
pub fn section(l: Lang, name: &str) -> String {
    let (word, number) = match name.rsplit_once(' ') {
        Some((word, number)) if number.parse::<u8>().is_ok() => (word, Some(number)),
        _ => (name, None),
    };
    let word = match word {
        "Вступление" => l.pick("Вступ", "Intro"),
        "Куплет" => l.pick("Куплет", "Verse"),
        "Припев" => l.pick("Приспів", "Chorus"),
        "Проигрыш" => l.pick("Програш", "Interlude"),
        "Брейк" => l.pick("Брейк", "Break"),
        "Соло" => l.pick("Соло", "Solo"),
        "Кода" => l.pick("Кода", "Outro"),
        other => other,
    };
    match number {
        Some(number) => format!("{word} {number}"),
        None => word.into(),
    }
}

/// «Припев 1, круг 1 из 2».
pub fn place(model: &Model) -> String {
    let l = model.lang();
    let cycles = model.part.score().cycles();
    let Some(cycle) = cycles.get(model.cycle()) else {
        return String::new();
    };
    let count = cycles.iter().filter(|c| c.section == cycle.section).count();
    let name = section(l, &model.part.song().sections()[cycle.section].name);
    let (round, of) = l.pick(("коло", "з"), ("round", "of"));
    format!("{name}, {round} {} {of} {count}", cycle.index + 1)
}

pub fn lane(l: Lang, lane: Lane) -> &'static str {
    match lane {
        Lane::Crash => l.pick("Креш", "Crash"),
        Lane::Hat => l.pick("Хет", "Hat"),
        Lane::TomHigh => l.pick("Том 1", "Tom 1"),
        Lane::TomLow => l.pick("Том 2", "Tom 2"),
        Lane::Snare => l.pick("Малий", "Snare"),
        Lane::Kick => l.pick("Бочка", "Kick"),
    }
}

/// Клетка вслух, для экранного диктора.
pub fn cell(l: Lang, cell: Cell, stroke: Option<Stroke>) -> String {
    let what = match stroke {
        None => l.pick("порожньо", "empty"),
        Some(Stroke::Ghost) => l.pick("тихий удар", "ghost note"),
        Some(Stroke::Normal) => l.pick("удар", "hit"),
        Some(Stroke::Accent) => l.pick("акцент", "accent"),
        Some(Stroke::Open) => l.pick("відкритий", "open"),
        Some(Stroke::OpenAccent) => l.pick("відкритий, акцент", "open, accent"),
    };
    let (beat, quarter) = (cell.step / 4 + 1, cell.step % 4 + 1);
    let (b, s) = l.pick(("доля", "крок"), ("beat", "step"));
    format!("{}, {b} {beat}, {s} {quarter}: {what}", lane(l, cell.lane))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_agree_with_words() {
        let words = ["удар", "удари", "ударів"];
        let said: Vec<_> = [0, 1, 2, 5, 11, 14, 21, 104, 112]
            .iter()
            .map(|&n| plural(n, words))
            .collect();
        let expected = [
            "0 ударів",
            "1 удар",
            "2 удари",
            "5 ударів",
            "11 ударів",
            "14 ударів",
            "21 удар",
            "104 удари",
            "112 ударів",
        ];
        assert_eq!(said, expected);
    }

    #[test]
    fn a_change_is_told_from_chord_to_chord() {
        let change = Change {
            from: Chord::Em,
            to: Chord::C,
            at: zd_core::time::Instant(1.0),
        };
        let said = |l, late| heard_in_bar(l, Chord::C, true, Some((&change, Some(Seconds(late)))));
        assert_eq!(said(Lang::Uk, 0.02), "Em → C вчасно");
        assert_eq!(said(Lang::Uk, 0.22), "Em → C пізніше на 220 мс");
        assert_eq!(said(Lang::En, -0.1), "Em → C 100 ms early");
        // Неверный аккорд важнее, чем то, вовремя ли он взят
        let wrong = heard_in_bar(Lang::Uk, Chord::C, false, Some((&change, None)));
        assert_eq!(wrong, "чую C, не те");
    }

    #[test]
    fn the_strumming_is_counted_aloud() {
        let mut steps = [false; STEPS];
        for step in [0, 4, 6, 10, 12, 14] {
            steps[step] = true;
        }
        assert_eq!(pattern(Lang::Uk, steps), "1, 2, 2і, 3і, 4, 4і");
        steps[9] = true;
        assert_eq!(
            pattern(Lang::En, steps),
            "1, 2, 2&, 3&, 4, 4& plus 1 on the sixteenths between"
        );
    }

    #[test]
    fn an_unmeasured_delay_is_never_a_number() {
        assert_eq!(delay(Lang::Uk, Delay::Unknown), "не виміряна");
        assert_eq!(
            delay(Lang::Uk, Delay::Measured(Seconds(0.2054))),
            "205 мс, виміряна з колонок"
        );
        assert_eq!(
            delay(Lang::Uk, Delay::Remembered(Seconds(0.1))),
            "100 мс, виміряна раніше"
        );
    }

    #[test]
    fn the_meter_covers_three_decades() {
        assert_eq!((meter(0.0), meter(0.5), meter(9.0)), (0.0, 1.0, 1.0));
        assert!((meter(0.05) - 2.0 / 3.0).abs() < 1e-6);
        assert_eq!(meter(1e-9), 0.0);
    }
}
