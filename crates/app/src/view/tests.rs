//! Окно без окна: настоящая разметка, поддельные мышь и клавиатура. Кнопки ищутся по именам,
//! которые слышит экранный диктор.

use std::sync::Arc;
use std::time::Duration;

use eframe::egui::accesskit::{Node, Role};
use eframe::egui::{
    Color32, Context, Event, FontId, FullOutput, Key, Modifiers, PointerButton, Pos2, RawInput,
    Rect, Shape, Theme, Vec2, ViewportId, pos2,
};
use zd_audio::devices::DeviceInfo;
use zd_audio::engine::{Snapshot, Stage};
use zd_audio::sound::{Device, SoundError};
use zd_core::chords::Chord;
use zd_core::metronome::Pulse;
use zd_core::midi::MidiError;
use zd_core::performer::Order;
use zd_core::session::{Phase, View};
use zd_core::song::{Lane, Song};
use zd_core::time::{Beat, Bpm, CyclePos, Instant, Seconds};
use zd_core::trial::Change;

use super::score::NARROWEST;
use super::*;
use crate::lang::Lang;
use crate::model::{Cell, MidiProblem, Note, Topic};
use crate::part::Part;
use crate::settings::{Edits, Settings};

struct Screen {
    ctx: Context,
    size: Vec2,
    model: Model,
    artist: Artist,
    time: f64,
    output: FullOutput,
    /// Кнопки прошлого кадра: имя, роль, место.
    nodes: Vec<Node>,
}

impl Screen {
    fn new(stage: Stage) -> Self {
        let ctx = Context::default();
        ctx.enable_accesskit();
        theme::install(&ctx);
        let part = Part::new(Song::built_in().unwrap(), &Edits::default());
        let mut screen = Self {
            ctx,
            size: vec2(1280.0, 1700.0),
            model: Model::new(Settings::default(), part),
            artist: Artist::new(true),
            time: 0.0,
            output: FullOutput::default(),
            nodes: Vec::new(),
        };
        screen.model.live.stage = stage;
        screen.settle();
        screen
    }

    fn settle(&mut self) {
        for _ in 0..4 {
            assert_eq!(self.frame(Vec::new()).len(), 0, "само себя нажало");
        }
    }

    /// Один кадр. Состояние меняется так же, как в программе.
    fn frame(&mut self, events: Vec<Event>) -> Vec<String> {
        self.time += 0.05;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            focused: true,
            events,
            ..RawInput::default()
        };
        let (model, artist) = (&self.model, &mut self.artist);
        let mut messages = Vec::new();
        self.output = self
            .ctx
            .run_ui(input, |ui| messages.extend(show(ui, model, artist)));
        // Видеокарты нет, загружать шрифты некуда
        self.output.textures_delta.clear();
        if let Some(update) = self.output.platform_output.accesskit_update.take() {
            self.nodes = update.nodes.into_iter().map(|(_, node)| node).collect();
        }
        let said = messages.iter().map(|m| format!("{m:?}")).collect();
        for message in messages {
            let _ = self.model.update(message);
        }
        said
    }

    fn place(&self, name: &str) -> Pos2 {
        let node = self.nodes.iter().find(|n| said(n) == Some(name));
        let bounds = node.and_then(Node::bounds);
        let bounds = bounds.unwrap_or_else(|| panic!("нет кнопки «{name}»"));
        pos2(
            (bounds.x0 + bounds.x1) as f32 / 2.0,
            (bounds.y0 + bounds.y1) as f32 / 2.0,
        )
    }

    fn mouse(&mut self, at: Pos2, pressed: bool) -> Vec<String> {
        let button = Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(at), button])
    }

    fn click_at(&mut self, at: Pos2) -> Vec<String> {
        let mut said = self.frame(vec![Event::PointerMoved(at)]);
        said.extend(self.mouse(at, true));
        said.extend(self.mouse(at, false));
        said.extend(self.frame(Vec::new()));
        said
    }

    fn click(&mut self, name: &str) -> Vec<String> {
        self.click_at(self.place(name))
    }

    fn press(&mut self, key: Key) -> Vec<String> {
        self.key(key, Modifiers::NONE)
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) -> Vec<String> {
        let mut said = self.frame(vec![event(key, modifiers, true)]);
        said.extend(self.frame(vec![event(key, modifiers, false)]));
        said
    }
}

/// Что произнесёт диктор: у надписей текст лежит в значении.
fn said(node: &Node) -> Option<&str> {
    node.label().or(node.value())
}

fn event(key: Key, modifiers: Modifiers, pressed: bool) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        // Повтор библиотека узнаёт сама: клавишу нажали, не отпустив
        repeat: false,
        modifiers,
    }
}

fn playing() -> Stage {
    Stage::Listening(View {
        phase: Phase::Playing,
        cycle: 5,
        queued: None,
        position: Some((CyclePos(6.5), Bpm(82.0))),
        confidence: 0.9,
        heard: None,
        deaf: false,
        voice: false,
        counting: false,
        metronome: None,
    })
}

/// Барабаны ещё не вступили.
fn before(phase: Phase, counting: bool) -> Stage {
    let Stage::Listening(view) = playing() else {
        unreachable!()
    };
    Stage::Listening(View {
        phase,
        counting,
        position: None,
        ..view
    })
}

#[test]
fn buttons_do_what_they_say() {
    let mut screen = Screen::new(Stage::Idle);
    for (name, message) in [
        ("Слухати гітару", "Listen"),
        ("Послухати партію без гітари", "Demo"),
        ("Приспів 1, коло 2", "Jump(9)"),
        ("Частина назад", "Section(-1)"),
        ("Частина вперед", "Section(1)"),
        ("Повторювати частину", "Repeat(true)"),
        ("Метроном", "Metronome(false)"),
        ("Перевірка без барабанів", "Trial"),
        ("Показати партію", "TrialOver"),
        ("Виміряти в навушниках", "Measure"),
        ("Black Pearl", "Kit(Pearl)"),
        ("Завантажити MIDI", "PickMidi"),
        ("Зберегти останню хвилину", "PickTape"),
        ("Запис", "Record(true)"),
        ("Мікрофон лише для цієї програми", "Direct(false)"),
        ("Відкрити теку записів", "ShowTakes"),
    ] {
        assert_eq!(screen.click(name), [message], "{name}");
    }
    screen.model.live.stage = playing();
    screen.settle();
    assert_eq!(screen.click("Зупинити"), ["Stop"]);
    screen.model.live.stage = Stage::Idle;
    screen.model.taken = Some("Zombie 1.wav".into());
    screen.settle();
    assert_eq!(screen.click("Прослухати запис"), ["PlayTake"]);
}

/// Проверка стоит на месте партии и остаётся на экране, пока её не закроют.
#[test]
fn the_trial_shows_what_was_heard() {
    let mut screen = Screen::new(Stage::Idle);
    let bar = |screen: &Screen| {
        let mut labels = screen.nodes.iter().filter_map(said);
        labels.find(|l| l.starts_with("Такт 2")).unwrap().to_owned()
    };
    assert!(bar(&screen).contains("Стрілки рухають курсор"));
    screen.click("Перевірка без барабанів");
    screen.model.live.stage = playing();
    screen.settle();
    assert_eq!(
        bar(&screen),
        "Такт 2, чекаю C, акорд ще не розчутий, 0 ударів"
    );
    screen.model.live.stage = Stage::Idle;
    screen.settle();
    assert_eq!(screen.click("Показати партію"), ["TrialOver"]);
    screen.settle();
    assert!(bar(&screen).contains("Стрілки рухають курсор"));
}

/// Самая длинная подпись такта не залезает на соседний такт и в самом узком окне.
#[test]
fn the_longest_change_fits_into_its_bar() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut widest = 0.0_f32;
    let mut output = ctx.run_ui(RawInput::default(), |ui| {
        let wide = |text: &str, font| {
            let text = ui
                .painter()
                .layout_no_wrap(text.into(), font, Color32::WHITE);
            text.size().x
        };
        for (l, from, to) in Lang::ALL
            .into_iter()
            .flat_map(|l| Chord::ALL.map(|from| (l, from)))
            .flat_map(|(l, from)| Chord::ALL.map(|to| (l, from, to)))
        {
            let at = Instant(0.0);
            let change = Change { from, to, at };
            // Позже чем на две доли переход к такту уже не относится
            let late = Some((&change, Some(Seconds(-1.888))));
            let taken = wide(to.name(), theme::head(28.0)) + 10.0;
            let room = NARROWEST - taken;
            let text = trial::heard(ui.painter(), room, l, (to, true), late);
            widest = widest.max(taken + wide(&text, theme::bold(15.0)));
        }
    });
    output.textures_delta.clear();
    println!("шире всего {widest}");
    assert!(widest > 100.0 && widest <= NARROWEST, "{widest}");
}

/// Ноутбук 1920×1080 при масштабе 150 %: на окно остаётся 1280×640. Всё, что нужно во время игры,
/// видно без прокрутки.
#[test]
fn a_low_window_shows_the_whole_part() {
    for (l, name, last, stop) in [
        (Lang::Uk, "Слухати гітару", "Такт 4, D", "Зупинити"),
        (Lang::En, "Listen to guitar", "Bar 4, D", "Stop"),
        (
            Lang::Uk,
            "Перевірка без барабанів",
            "Такт 4, чекаю D",
            "Зупинити",
        ),
        (
            Lang::En,
            "Check without drums",
            "Bar 4, waiting for D",
            "Stop",
        ),
    ] {
        let mut screen = Screen::new(Stage::Idle);
        screen.size = vec2(1280.0, 640.0);
        screen.model.settings.language = l;
        screen.settle();
        screen.click(name);
        screen.model.live.stage = playing();
        screen.settle();
        let bar = screen
            .nodes
            .iter()
            .find(|n| said(n).is_some_and(|l| l.starts_with(last)))
            .unwrap();
        let bottom = bar.bounds().unwrap().y1;
        println!("{name}: сетка кончается на {bottom}");
        assert!(bottom <= 632.0, "{name}: {bottom}");
        // Кнопки не наезжают на аккорд и барабанщика
        let stop = screen.place(stop);
        assert!(stop.y < 260.0, "{stop:?}");
    }
}

/// Всё, что нарисовано и что услышит диктор.
fn everything_said(screen: &Screen) -> Vec<String> {
    let drawn = screen.output.shapes.iter().filter_map(|s| match &s.shape {
        Shape::Text(text) => Some(text.galley.text().to_owned()),
        _ => None,
    });
    let spoken = screen.nodes.iter().filter_map(said).map(Into::into);
    drawn.chain(spoken).collect()
}

/// Буква, которой в этом языке не бывает.
fn is_foreign(l: Lang, letter: char) -> bool {
    let cyrillic = ('а'..='я').contains(&letter) || "ёіїєґ".contains(letter);
    match l {
        Lang::Uk => "ыэёъ".contains(letter),
        Lang::En => cyrillic,
    }
}

fn check_language(l: Lang, texts: impl IntoIterator<Item = String>) {
    let names = Lang::ALL.map(Lang::name);
    for text in texts {
        let foreign = text.to_lowercase().chars().any(|c| is_foreign(l, c));
        assert!(!foreign || names.contains(&text.as_str()), "{l:?}: {text}");
    }
}

/// На каждом языке всё окно на нём: и надписи, и то, что читает диктор.
#[test]
fn nothing_is_left_untranslated() {
    let device = |name: &str| DeviceInfo {
        id: name.into(),
        name: name.into(),
        is_default: true,
        hz: 48_000,
        channels: 2,
        raw: Some(true),
        bluetooth: true,
        container: Some("one".into()),
    };
    let lost = || SoundError::Lost {
        device: Device::Input,
    };
    for l in Lang::ALL {
        for stage in [
            Stage::Idle,
            Stage::Preparing,
            Stage::Measuring,
            Stage::Demo(None),
            Stage::Away(lost()),
            playing(),
            before(Phase::Waiting, true),
            before(Phase::Waiting, false),
            before(Phase::Locking, false),
        ] {
            for trial in [false, true] {
                let mut screen = Screen::new(Stage::Idle);
                screen.model.settings.language = l;
                screen.model.trial = trial.then(Arc::default);
                screen.model.inputs = vec![device("Mic")];
                screen.model.outputs = vec![device("Headset")];
                screen.model.live.stage = stage.clone();
                screen.model.live.processed = true;
                screen.model.settings.record = true;
                screen.model.taken = Some("take.wav".into());
                screen.settle();
                check_language(l, everything_said(&screen));
                screen.model.deafened = true;
                screen.model.about = true;
                screen.settle();
                let said = everything_said(&screen);
                assert!(said.len() > 60);
                check_language(l, said);
            }
        }
    }
}

const TOPICS: [Topic; 3] = [Topic::Chords, Topic::Strumming, Topic::Song];

/// Вся справка на одном языке, и ни в каком окне ничего не торчит за край.
#[test]
fn help_is_translated_and_fits() {
    for l in Lang::ALL {
        for topic in TOPICS {
            for (text, writing) in [("", false), ("[Em]la la la [C]la\nla", false), ("la", true)] {
                for width in [720.0, 1280.0] {
                    let mut screen = Screen::new(playing());
                    screen.model.settings.language = l;
                    screen.model.help = Some(topic);
                    screen.model.rewrite(text.into());
                    screen.model.writing = writing;
                    screen.size = vec2(width, 1600.0);
                    screen.settle();
                    check_language(l, everything_said(&screen));
                    for node in screen.nodes.iter().filter(|n| said(n).is_some()) {
                        let bounds = node.bounds().unwrap_or_default();
                        let fits = bounds.x1 <= f64::from(width) + 0.5 && bounds.x0 >= -0.5;
                        assert!(fits, "{l:?} {topic:?}: {node:?}");
                    }
                }
            }
        }
    }
}

/// Справку открывают и закрывают мышью и с клавиатуры, музыку можно остановить прямо из неё.
#[test]
fn help_opens_and_closes() {
    let mut screen = Screen::new(Stage::Idle);
    assert_eq!(screen.click("Довідка"), ["Help(Some(Chords))"]);
    screen.settle();
    assert_eq!(screen.click("Бій"), ["Help(Some(Strumming))"]);
    screen.settle();
    assert_eq!(screen.click("Надрукувати"), ["Print"]);
    assert_eq!(screen.press(Key::Space), ["Toggle"]);
    assert!(screen.press(Key::ArrowRight).is_empty());
    screen.model.live.stage = playing();
    screen.settle();
    assert_eq!(screen.click("Зупинити"), ["Stop"]);
    assert_eq!(screen.press(Key::Escape), ["Help(None)"]);
    assert_eq!(screen.press(Key::F1), ["Help(Some(Chords))"]);
    screen.settle();
    assert_eq!(screen.click("Назад"), ["Help(None)"]);
    assert_eq!(screen.model.help, None);
}

/// Человек вставляет текст, программа расставляет аккорды. Пробел в поле это пробел.
#[test]
fn the_words_are_typed_and_marked() {
    let mut screen = Screen::new(Stage::Idle);
    screen.model.help = Some(Topic::Song);
    screen.settle();
    let field = screen
        .nodes
        .iter()
        .find(|n| n.role() == Role::MultilineTextInput)
        .and_then(Node::bounds)
        .unwrap();
    let at = pos2(field.x0 as f32 + 40.0, field.y0 as f32 + 20.0);
    screen.click_at(at);
    let typed = screen.frame(vec![Event::Text("раз два три".into())]);
    assert_eq!(typed, [r#"Words("раз два три")"#]);
    let space = screen.frame(vec![
        event(Key::Space, Modifiers::NONE, true),
        Event::Text(" ".into()),
    ]);
    assert_eq!(space, [r#"Words("раз два три ")"#], "не «запустить»");
    screen.settle();
    assert_eq!(screen.click("Розставити акорди"), ["ArrangeChords"]);
    assert_eq!(screen.model.words().text, "[Em]раз [C]два три");
    screen.settle();
    assert_eq!(screen.click("Готово"), ["Write(false)"]);
    screen.settle();
    let row = "[Em] раз [C] два три";
    assert!(screen.nodes.iter().any(|n| said(n) == Some(row)));
    assert_eq!(screen.click("Правити"), ["Write(true)"]);
    screen.settle();
    assert_eq!(screen.click("Прибрати акорди"), ["RemoveChords"]);
    assert_eq!(screen.model.words().text, "раз два три");
}

/// Кнопки под кругами песни в окне ноутбука стоят в один ряд на любом языке.
#[test]
fn the_row_of_buttons_does_not_wrap() {
    for (l, back) in [(Lang::Uk, "Частина назад"), (Lang::En, "Section back")] {
        let mut screen = Screen::new(Stage::Idle);
        screen.model.settings.language = l;
        screen.size = vec2(1280.0, 640.0);
        screen.settle();
        let row = screen.place(back).y;
        for name in [texts::help(l), l.pick("Мова", "Language")] {
            assert!((screen.place(name).y - row).abs() < 3.0, "{l:?}: {name}");
        }
    }
}

/// Куплет 1 начинается с пятого круга: две доли до конца вступления, потом слова.
#[test]
fn the_words_appear_while_playing() {
    let text = "[Куплет 1]\n[Em]раз два [C]три\n[G]чотири [D/F#]пять\n";
    let at = |cycle, beat| {
        let mut stage = playing();
        if let Stage::Listening(view) = &mut stage {
            view.cycle = cycle;
            view.position = Some((CyclePos(beat), Bpm(83.0)));
        }
        stage
    };
    let shown = |screen: &Screen, text: &str| screen.nodes.iter().any(|n| said(n) == Some(text));
    let bold = |screen: &Screen| {
        let texts = screen.output.shapes.iter().filter_map(|s| match &s.shape {
            Shape::Text(text) => Some(text),
            _ => None,
        });
        let is_bold = |font: &FontId| *font == theme::bold(font.size) && font.size == 30.0;
        texts
            .filter(|t| {
                t.galley
                    .job
                    .sections
                    .iter()
                    .any(|s| is_bold(&s.format.font_id))
            })
            .map(|t| t.galley.text().to_owned())
            .collect::<Vec<_>>()
    };
    let mut screen = Screen::new(at(4, 1.2));
    screen.size = vec2(1280.0, 640.0);
    screen.settle();
    assert!(
        shown(&screen, "Барабани до Zombie"),
        "без текста всё как было"
    );
    let grid = |screen: &Screen| {
        let mut nodes = screen.nodes.iter();
        let bar = nodes.find(|n| said(n).is_some_and(|l| l.starts_with("Такт 1, Em")));
        bar.and_then(Node::bounds).unwrap().y0
    };
    let before = grid(&screen);
    screen.model.rewrite(text.into());
    screen.settle();
    assert!(shown(&screen, "раз два три") && !shown(&screen, "Барабани до Zombie"));
    assert_eq!(bold(&screen), ["раз", "два"]);
    assert_eq!(grid(&screen), before, "сетка не сдвинулась");
    screen.model.live.stage = at(4, 8.5);
    screen.settle();
    assert!(shown(&screen, "чотири пять"));
    assert_eq!(bold(&screen), ["чотири"]);
    screen.model.live.stage = at(3, 4.0);
    screen.settle();
    assert!(shown(&screen, "Слова через 3 такти"));
    assert!(bold(&screen).is_empty());
    // Выключили: на месте слов снова название
    assert_eq!(screen.click("Субтитри"), ["Subtitles(false)"]);
    screen.settle();
    assert!(shown(&screen, "Барабани до Zombie") && !shown(&screen, "Слова через 3 такти"));
    assert_eq!(screen.click("Субтитри"), ["Subtitles(true)"]);
    assert_eq!(screen.model.help, None);
    // Показывать нечего: открывается место для текста
    screen.model.rewrite(String::new());
    screen.settle();
    assert_eq!(screen.click("Субтитри"), ["Subtitles(true)"]);
    assert_eq!(screen.model.help, Some(Topic::Song));
}

/// Длинная строка мельчает, но за край и на барабанщика не лезет.
#[test]
fn long_words_fit_beside_the_drummer() {
    let line = "[Em]дуже довгий рядок пісні, [C]у якому слів набагато більше, ніж звичайно";
    for size in [vec2(720.0, 900.0), vec2(1280.0, 640.0), vec2(1280.0, 900.0)] {
        let mut stage = playing();
        if let Stage::Listening(view) = &mut stage {
            (view.cycle, view.position) = (4, Some((CyclePos(1.0), Bpm(83.0))));
        }
        let mut screen = Screen::new(stage);
        screen.model.rewrite(format!("[Куплет 1]\n{line}\n{line}"));
        screen.size = size;
        screen.settle();
        let pendulum = screen.place("Маятник метронома").x;
        let words = screen.output.shapes.iter().filter_map(|s| match &s.shape {
            Shape::Text(text) if line.contains(text.galley.text()) => {
                Some(text.visual_bounding_rect())
            }
            _ => None,
        });
        let words: Vec<_> = words
            .filter(|r| r.width() > 0.0 && r.top() < 200.0)
            .collect();
        assert!(words.len() > 8, "{size}: {}", words.len());
        let right = words.iter().map(|r| r.right()).fold(0.0, f32::max);
        println!("{size}: слова до {right}, маятник на {pendulum}");
        assert!(right < pendulum, "{size}: {right}");
    }
}

/// В невысоком окне ноутбука схемы и бой видны без прокрутки.
#[test]
fn a_low_window_shows_the_charts() {
    for l in Lang::ALL {
        for topic in [Topic::Chords, Topic::Strumming] {
            let mut screen = Screen::new(Stage::Idle);
            screen.model.settings.language = l;
            screen.model.help = Some(topic);
            screen.size = vec2(1280.0, 640.0);
            screen.settle();
            let charts = screen.nodes.iter().filter(|n| n.role() == Role::Image);
            let bottom = charts
                .filter_map(Node::bounds)
                .map(|b| b.y1)
                .fold(0.0, f64::max);
            println!("{l:?} {topic:?}: рисунки кончаются на {bottom}");
            assert!(bottom > 200.0 && bottom <= 632.0, "{bottom}");
        }
    }
}

/// Сообщения, которые окно хранит, меняют язык вместе с ним.
#[test]
fn every_note_is_translated() {
    let why = || "code 5".to_owned();
    let midi = |why| Note::MidiFailed {
        name: "a.mid".into(),
        why,
    };
    let mut notes = vec![
        Note::NoFolder(why()),
        Note::Crashed,
        Note::Stopped,
        Note::DemoStopped,
        Note::TrialStopped,
        Note::DemoOver,
        Note::Whistling,
        Note::Measured(Seconds(0.1)),
        Note::WhistleLost,
        Note::MidiPlays,
        Note::TapeShort,
        Note::TapeEmpty,
        Note::TapeFailed(why()),
        Note::Printing,
        Note::NotPrinted(why()),
        Note::TapeSaved {
            name: "a.wav".into(),
            length: Seconds(60.0),
        },
        midi(MidiProblem::Unreadable(why())),
        midi(MidiProblem::TooBig),
        midi(MidiProblem::Wrong(MidiError::NotMidi)),
        midi(MidiProblem::Wrong(MidiError::Smpte)),
        midi(MidiProblem::Wrong(MidiError::NoDrums)),
        midi(MidiProblem::Wrong(MidiError::TooLong)),
        Note::Failed(SoundError::Forbidden),
        Note::Failed(SoundError::Failed {
            doing: "opening",
            reason: why(),
        }),
    ];
    for hits in [1, 3, 5] {
        notes.push(Note::MidiLoaded {
            name: "a.mid".into(),
            hits,
            halved: true,
        });
    }
    for device in [Device::Input, Device::Output] {
        notes.push(Note::Failed(SoundError::Lost { device }));
        notes.push(Note::Failed(SoundError::Busy { device }));
        notes.push(Note::Failed(SoundError::Missing { device }));
    }
    for l in Lang::ALL {
        check_language(l, notes.iter().map(|note| texts::note(l, note)));
    }
}

/// Язык выбирают в списке, и называется каждый на себе самом. Выбор уходит в файл настроек.
#[test]
fn the_language_is_chosen_from_a_list() {
    assert_eq!(Settings::default().language, Lang::Uk);
    let mut screen = Screen::new(Stage::Idle);
    screen.model.said = Some(Note::Stopped);
    for (list, now, name, message, said) in [
        ("Мова", "Українська", "English", "Language(En)", "Stopped."),
        (
            "Language",
            "English",
            "Українська",
            "Language(Uk)",
            "Зупинено.",
        ),
    ] {
        let has = |screen: &Screen, text: &str| everything_said(screen).iter().any(|t| t == text);
        assert!(has(&screen, now) && !has(&screen, name), "{list} закрыт");
        let at = screen.place(list) + vec2(100.0, 0.0);
        assert!(screen.click_at(at).is_empty());
        screen.settle();
        assert_eq!(screen.click(name), [message]);
        screen.settle();
        assert!(has(&screen, said), "{said}");
    }
    let effects = screen.model.update(Message::Language(Lang::En));
    assert!(
        format!("{effects:?}").contains("SaveSettings"),
        "{effects:?}"
    );
}

/// Пока гитара молчит, метроном считает доли вслух и на экране.
#[test]
fn the_count_in_is_visible_before_the_guitar() {
    let mut screen = Screen::new(Stage::Idle);
    screen.click("Слухати гітару");
    let waiting = |beat: f64| {
        let Stage::Listening(view) = playing() else {
            unreachable!()
        };
        Stage::Listening(View {
            phase: Phase::Waiting,
            counting: beat < 4.0,
            position: None,
            metronome: Some(Pulse {
                beat: Beat(beat),
                count: beat as usize % 4,
            }),
            ..view
        })
    };
    let shows = |screen: &Screen, text: &str| {
        let has = |n: &Node| said(n).is_some_and(|l| l.contains(text));
        assert!(screen.nodes.iter().any(has), "нет «{text}»");
    };
    screen.model.live.stage = waiting(2.1);
    screen.settle();
    shows(&screen, "темп 83, доля 3");
    shows(&screen, "Рахую до чотирьох");
    shows(&screen, "Гітара вступає після четвертого клацання");
    screen.model.live.stage = waiting(5.1);
    screen.settle();
    shows(&screen, "темп 83, доля 2");
    shows(&screen, "Готово. Починай");
    shows(&screen, "Твій вихід! Грай Em");
}

/// Маятник стоит рядом с барабанщиком и ни на что не наезжает.
#[test]
fn the_pendulum_has_its_own_place() {
    for size in [
        vec2(720.0, 1700.0),
        vec2(1000.0, 700.0),
        vec2(1100.0, 640.0),
        vec2(1280.0, 640.0),
        vec2(1280.0, 900.0),
        vec2(1920.0, 1000.0),
    ] {
        for stage in [Stage::Idle, playing()] {
            let mut screen = Screen::new(stage);
            screen.size = size;
            screen.settle();
            let bounds = |name: &str| {
                // Имена кнопок целиком: те же слова есть и в строке состояния
                let is_it = |n: &&Node| {
                    said(n).is_some_and(|l| l == name || (name == ", темп " && l.contains(name)))
                };
                screen.nodes.iter().find(is_it).and_then(Node::bounds)
            };
            let pendulum = bounds("Маятник метронома").unwrap();
            assert!(pendulum.width() > 50.0, "{size:?}: {pendulum:?}");
            for name in [
                "Слухати гітару",
                "Перевірка без барабанів",
                "Зупинити",
                "Зараз «раз»",
                ", темп ",
                "Барабани до Zombie",
            ] {
                let Some(other) = bounds(name) else { continue };
                assert!(
                    other.x1 <= pendulum.x0,
                    "{size:?}, {name}: {other:?} и {pendulum:?}"
                );
            }
        }
    }
}

#[test]
fn a_circle_waits_for_its_turn_while_playing() {
    let mut screen = Screen::new(playing());
    let at = screen.place("Соло, коло 1");
    let effects = screen.model.update(Message::Jump(20));
    assert!(matches!(
        effects[..],
        [crate::model::Effect::Engine(
            zd_audio::engine::Request::Order(Order::Queue(20))
        )]
    ));
    assert_eq!(screen.click_at(at).len(), 1);
    if let Stage::Listening(view) = &mut screen.model.live.stage {
        view.queued = Some(20);
    }
    screen.settle();
    let names: Vec<_> = screen.nodes.iter().filter_map(Node::label).collect();
    assert!(names.iter().any(|n| n.ends_with("наступне")), "{names:?}");
}

#[test]
fn the_downbeat_is_marked_on_the_press_not_on_the_release() {
    let mut screen = Screen::new(playing());
    let at = screen.place("Зараз «раз»");
    screen.frame(vec![Event::PointerMoved(at)]);
    let pressed = screen.mouse(at, true);
    assert_eq!(pressed.len(), 1, "{pressed:?}");
    assert!(pressed[0].starts_with("Downbeat"));
    assert_eq!(screen.frame(Vec::new()).len(), 0, "держим кнопку");
    assert_eq!(screen.mouse(at, false).len(), 0);
}

#[test]
fn keys_work_without_the_mouse() {
    let mut screen = Screen::new(Stage::Idle);
    assert_eq!(screen.press(Key::Space), ["Toggle"]);
    assert_eq!(screen.press(Key::ArrowRight), ["Section(1)"]);
    assert_eq!(screen.press(Key::ArrowLeft), ["Section(-1)"]);
    assert!(
        screen.press(Key::Enter).is_empty(),
        "до запуска «раз» некому"
    );
    assert!(screen.key(Key::Space, Modifiers::CTRL).is_empty());
    let space = || vec![event(Key::Space, Modifiers::NONE, true)];
    assert_eq!(screen.frame(space()), ["Toggle"]);
    assert!(screen.frame(space()).is_empty(), "удержание");
    screen.frame(vec![event(Key::Space, Modifiers::NONE, false)]);
    screen.model.live.stage = playing();
    let one = screen.press(Key::Enter);
    assert!(one.len() == 1 && one[0].starts_with("Downbeat"), "{one:?}");
}

#[test]
fn keys_still_work_after_the_mouse() {
    let mut screen = Screen::new(Stage::Idle);
    screen.click("Частина вперед");
    assert_eq!(screen.press(Key::Space), ["Toggle"]);
    let at = screen.place("Гучність барабанів");
    let slider = screen.click_at(at + vec2(100.0, 30.0));
    assert!(slider.iter().all(|m| m.starts_with("Volume")) && !slider.is_empty());
    assert_eq!(screen.press(Key::ArrowRight), ["Section(1)"]);
}

#[test]
fn a_button_chosen_by_tab_takes_the_keys() {
    let mut screen = Screen::new(Stage::Idle);
    screen.press(Key::Tab);
    assert_eq!(screen.press(Key::Space), ["Listen"], "первая кнопка окна");
    screen.press(Key::Tab);
    assert_eq!(screen.press(Key::Enter), ["Demo"]);
}

#[test]
fn an_open_list_keeps_the_arrows() {
    let mut screen = Screen::new(Stage::Idle);
    let at = screen.place("Стрій і каподастр") + vec2(60.0, 35.0);
    assert!(screen.click_at(at).is_empty());
    assert!(screen.press(Key::ArrowRight).is_empty());
    assert_eq!(screen.click("Капо на 2-му ладу"), ["Tuning(2)"]);
}

#[test]
fn the_grid_is_edited_by_mouse_and_keyboard() {
    let mut screen = Screen::new(Stage::Idle);
    let grid = |screen: &Screen| {
        let start = "Такт 1, Em.";
        let node = screen
            .nodes
            .iter()
            .find(|n| n.label().is_some_and(|l| l.starts_with(start)));
        let node = node.unwrap();
        (node.bounds().unwrap(), node.label().unwrap().to_owned())
    };
    let (area, _) = grid(&screen);
    // Седьмой шаг бочки
    let at = pos2(
        (area.x0 + (area.x1 - area.x0) * 6.5 / 16.0) as f32,
        (area.y1 - 5.0) as f32,
    );
    let cell = Cell {
        bar: 0,
        lane: Lane::Kick,
        step: 6,
    };
    let edit = |cell| format!("{:?}", Message::Edit(cell));
    let moved = |cell| format!("{:?}", Message::MoveCursor(cell));
    assert_eq!(screen.click_at(at), [edit(cell)]);
    screen.settle();
    assert!(
        grid(&screen).1.contains("Бочка, доля 2, крок 3: удар"),
        "{}",
        grid(&screen).1
    );
    // Рамка курсора стоит на той же клетке
    let frames = |screen: &Screen| {
        let is_frame = |shape: &Shape| match shape {
            Shape::Rect(r) if r.fill == Color32::TRANSPARENT && r.stroke.width == 2.0 => {
                r.rect.contains(at)
            }
            _ => false,
        };
        let shapes = &screen.output.shapes;
        shapes.iter().filter(|s| is_frame(&s.shape)).count()
    };
    assert_eq!(frames(&screen), 1);
    let up = cell.moved(0, -1);
    assert_eq!(screen.press(Key::ArrowUp), [moved(up)]);
    assert_eq!(screen.press(Key::ArrowRight), [moved(up.moved(1, 0))]);
    assert_eq!(screen.press(Key::Enter), [edit(up.moved(1, 0))]);
    // Пробел и в сетке запускает игру
    assert_eq!(screen.press(Key::Space), ["Toggle"]);
}

#[test]
fn everything_clickable_has_a_name() {
    for stage in [Stage::Idle, playing()] {
        let screen = Screen::new(stage);
        let clickable = [
            Role::Button,
            Role::CheckBox,
            Role::ComboBox,
            Role::RadioButton,
            Role::Slider,
            Role::SpinButton,
        ];
        let mut count = 0;
        for node in screen
            .nodes
            .iter()
            .filter(|n| clickable.contains(&n.role()))
        {
            let named =
                node.label().is_some_and(|l| !l.is_empty()) || !node.labelled_by().is_empty();
            assert!(named, "{node:?}");
            count += 1;
        }
        assert!(count > 40, "{count}");
    }
}

#[test]
fn an_idle_window_does_not_redraw_itself() {
    let mut screen = Screen::new(Stage::Idle);
    // Анимации самой библиотеки успевают закончиться
    for _ in 0..20 {
        screen.frame(Vec::new());
    }
    let delay = screen.output.viewport_output[&ViewportId::ROOT].repaint_delay;
    assert!(delay > Duration::from_secs(60), "{delay:?}");
}

#[test]
fn nothing_sticks_out_at_the_smallest_size() {
    for l in Lang::ALL {
        let theme = if l == Lang::En {
            Theme::Dark
        } else {
            Theme::Light
        };
        let mut screen = Screen::new(playing());
        screen.model.settings.language = l;
        screen.size = vec2(720.0, 2400.0);
        screen.ctx.set_theme(theme);
        screen.model.live = Snapshot {
            stage: playing(),
            overloaded: true,
            processed: true,
            ..Snapshot::default()
        };
        screen.settle();
        for node in screen.nodes.iter().filter(|n| n.label().is_some()) {
            let bounds = node.bounds().unwrap_or_default();
            assert!(bounds.x1 <= 720.5 && bounds.x0 >= -0.5, "{node:?}");
        }
    }
}

#[test]
fn bass_controls_work_while_playing() {
    let mut screen = Screen::new(playing());
    assert_eq!(screen.click("Бас-гітара"), ["Bass(true)"]);
    screen.settle();
    assert!(screen.model.settings.bass_auto);
    assert_eq!(
        screen.click("Автовизначення тональності"),
        ["BassAuto(false)"]
    );
    screen.settle();
    let at = screen.place("Гучність баса");
    let slider = screen.click_at(at + vec2(100.0, 30.0));
    assert!(
        !slider.is_empty() && slider.iter().all(|m| m.starts_with("BassVolume")),
        "{slider:?}"
    );
    assert_eq!(screen.click("Бас-гітара"), ["Bass(false)"]);
}
