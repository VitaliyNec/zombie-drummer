use super::*;
use zd_audio::sound::{Device, SoundError};
use zd_core::chords::Chord;
use zd_core::metronome::Pulse;
use zd_core::song::Song;
use zd_core::time::{Beat, Bpm, CyclePos};

use crate::settings::Edits;
use crate::texts::{note, status, warnings};

fn model() -> Model {
    let part = Part::new(Song::built_in().unwrap(), &Edits::default());
    Model::new(Settings::default(), part)
}

/// Скармливает события по очереди и отдаёт всё, что попросили сделать.
fn after(mut model: Model, messages: impl IntoIterator<Item = Message>) -> (Model, Vec<Effect>) {
    let effects = messages.into_iter().flat_map(|m| model.update(m)).collect();
    (model, effects)
}

fn live(stage: Stage) -> Message {
    Message::Live(Snapshot {
        stage,
        ..Snapshot::default()
    })
}

const PLAYING: View = View {
    phase: Phase::Playing,
    cycle: 5,
    queued: None,
    position: Some((CyclePos(6.5), Bpm(82.0))),
    confidence: 0.9,
    heard: Some(Chord::C),
    deaf: false,
    voice: false,
    counting: false,
    metronome: None,
};

fn started(effects: &[Effect]) -> Option<&Setup> {
    effects.iter().rev().find_map(|e| match e {
        Effect::Engine(Request::Listen(setup) | Request::Demo(setup)) => Some(setup),
        _ => None,
    })
}

#[test]
fn the_metronome_keeps_the_tempo_from_the_settings() {
    let (on, effects) = after(model(), [Message::Metronome(true), Message::Tempo(90)]);
    assert!(effects.iter().all(|e| matches!(e, Effect::SaveSettings)));
    let (playing, effects) = after(on, [Message::Listen]);
    let choice = &started(&effects).unwrap().choice;
    assert_eq!((choice.metronome, choice.bpm), (Some(Bpm(90.0)), Bpm(90.0)));
    // Во время игры меняется сразу
    let orders = |effects: &[Effect]| -> Vec<Option<Bpm>> {
        let order = |e: &Effect| match e {
            Effect::Engine(Request::Order(Order::Metronome(bpm))) => Some(*bpm),
            _ => None,
        };
        effects.iter().filter_map(order).collect()
    };
    let messages = [
        live(Stage::Listening(PLAYING)),
        Message::Tempo(96),
        Message::Metronome(false),
        Message::Tempo(100),
    ];
    let (_, effects) = after(playing, messages);
    assert_eq!(orders(&effects), [Some(Bpm(96.0)), None]);
}

#[test]
fn the_trial_is_silent_and_keeps_its_result() {
    let (trial, effects) = after(model(), [Message::Trial]);
    assert!(started(&effects).unwrap().choice.trial);
    let mut heard = Report::default();
    heard.strums = 7;
    let heard = Arc::new(heard);
    let snapshot = Snapshot {
        stage: Stage::Listening(PLAYING),
        report: Some(Arc::clone(&heard)),
        ..Snapshot::default()
    };
    let stopped = [
        Message::Live(snapshot),
        Message::Tuning(1),
        Message::Stop,
        live(Stage::Idle),
    ];
    let (trial, effects) = after(trial, stopped);
    assert!(started(&effects).unwrap().choice.trial, "новый строй");
    assert_eq!(trial.trial.as_ref().unwrap().strums, 7);
    assert_eq!(status(&trial), "Перевірку зупинено. Нижче те, що я розчув.");
    let (normal, effects) = after(trial, [Message::Listen]);
    assert!(!started(&effects).unwrap().choice.trial && normal.trial.is_none());
}

/// Микрофон глохнет рывками, а совет должен оставаться на экране.
#[test]
fn a_muted_microphone_is_explained() {
    let stage = |deaf| Stage::Listening(View { deaf, ..PLAYING });
    let (heard, _) = after(model(), [Message::Listen, live(stage(true))]);
    assert!(status(&heard).starts_with("Тримаю останній темп"));
    let (heard, _) = after(heard, [live(stage(false))]);
    assert_eq!(status(&heard), "Тримаю твій темп.");
    let advice = |m: &Model| warnings(m).iter().any(|w| w.starts_with("Мікрофон глухне"));
    assert!(advice(&heard));
    let (again, _) = after(heard, [Message::Listen, live(stage(false))]);
    assert!(!advice(&again));
}

#[test]
fn a_click_on_a_circle_chooses_the_start_or_queues_it() {
    let (chosen, effects) = after(model(), [Message::Jump(9)]);
    assert!(effects.is_empty());
    assert_eq!(chosen.cycle(), 9);
    let (_, effects) = after(chosen, [Message::Listen]);
    assert_eq!(started(&effects).unwrap().choice.start, 9);

    let (playing, effects) = after(model(), [live(Stage::Listening(PLAYING)), Message::Jump(9)]);
    assert_eq!(playing.cycle(), 5);
    assert!(matches!(
        effects[..],
        [Effect::Engine(Request::Order(Order::Queue(9)))]
    ));
}

#[test]
fn space_starts_and_stops_and_the_next_start_is_from_here() {
    let (_, effects) = after(model(), [Message::Toggle]);
    assert!(started(&effects).is_some());
    let (stopped, effects) = after(
        model(),
        [
            live(Stage::Listening(PLAYING)),
            Message::Toggle,
            live(Stage::Idle),
        ],
    );
    assert!(matches!(effects[..], [Effect::Engine(Request::Stop)]));
    assert_eq!(
        (stopped.cycle(), status(&stopped).as_str()),
        (5, "Зупинено.")
    );
}

#[test]
fn arrows_go_through_the_sections() {
    let section = |m: &Model| m.part.score().cycles()[m.cycle()].section;
    let (next, _) = after(model(), [Message::Section(1)]);
    assert_eq!(
        (
            section(&next),
            next.part.score().cycles()[next.cycle()].index
        ),
        (1, 0)
    );
    let (back, _) = after(next, [Message::Section(-1), Message::Section(-1)]);
    assert_eq!(back.cycle(), 0);
    let (end, _) = after(back, (0..40).map(|_| Message::Section(1)));
    assert_eq!(section(&end), end.part.song().sections().len() - 1);
}

#[test]
fn edits_reach_the_drummer_and_the_disk() {
    let cell = Cell {
        lane: Lane::Kick,
        ..Cell::first(1)
    };
    let (edited, effects) = after(
        model(),
        [live(Stage::Listening(PLAYING)), Message::Edit(cell)],
    );
    assert!(matches!(
        effects[..],
        [
            Effect::Engine(Request::Order(Order::Score(_))),
            Effect::SaveEdits
        ]
    ));
    assert!(edited.part.can_undo());
    let (undone, _) = after(edited, [Message::Undo]);
    assert!(!undone.part.can_undo() && !undone.part.can_reset());
}

#[test]
fn a_new_device_restarts_the_game_from_the_same_circle() {
    let chosen = Chosen {
        id: "id".into(),
        name: "Focusrite".into(),
    };
    let input = Message::Input(Some(chosen));
    let (_, effects) = after(model(), [input.clone()]);
    assert!(matches!(effects[..], [Effect::SaveSettings]));
    let (_, effects) = after(model(), [live(Stage::Listening(PLAYING)), input.clone()]);
    let setup = started(&effects).unwrap();
    assert_eq!(setup.choice.start, 5);
    assert_eq!(setup.devices.input.as_deref(), Some("id"));
    // Партии без гитары микрофон не нужен
    let (_, effects) = after(model(), [live(Stage::Demo(Some(PLAYING))), input]);
    assert!(started(&effects).is_none());
}

#[test]
fn a_measured_delay_is_remembered_for_these_devices_only() {
    let measured = Message::Engine(Event::Measured(Some(Seconds(0.123))));
    let (known, effects) = after(model(), [Message::Measure, measured]);
    assert!(matches!(effects.last(), Some(Effect::SaveSettings)));
    assert_eq!(known.delay(), Delay::Remembered(Seconds(0.123)));
    let (_, effects) = after(known, [Message::Listen]);
    assert_eq!(started(&effects).unwrap().remembered, Some(Seconds(0.123)));

    let other = Chosen {
        id: "other".into(),
        name: String::new(),
    };
    let measured = Message::Engine(Event::Measured(Some(Seconds(0.123))));
    let (moved, _) = after(model(), [measured, Message::Output(Some(other))]);
    assert_eq!(moved.delay(), Delay::Unknown);
}

#[test]
fn the_status_line_follows_the_spec() {
    let say = |stage| status(&after(model(), [live(stage)]).0);
    let view = |phase, cycle, at, confidence| {
        Stage::Listening(View {
            phase,
            cycle,
            position: Some((CyclePos(at), Bpm(82.0))),
            confidence,
            ..PLAYING
        })
    };
    for (stage, text) in [
        (
            Stage::Idle,
            "Натисни «Слухати гітару». Після чотирьох клацань починай з Em на першу долю.",
        ),
        (
            view(Phase::Waiting, 0, 0.0, 0.0),
            "Готово. Починай з Em на першу долю.",
        ),
        (view(Phase::Locking, 0, 0.0, 0.0), "Чую тебе, ловлю темп."),
        (
            view(Phase::Playing, 0, 11.9, 0.9),
            "Темп спіймав. Перші три такти гітара сама, барабани вступлять у четвертому.",
        ),
        (view(Phase::Playing, 0, 12.0, 0.9), "Тримаю твій темп."),
        (view(Phase::Playing, 3, 2.0, 0.9), "Тримаю твій темп."),
        (
            view(Phase::Playing, 0, 2.0, 0.49),
            "Гублю місце. Зіграй Em і на першу долю натисни «Зараз раз» або Enter.",
        ),
    ] {
        assert_eq!(say(stage), text);
    }
    let overloaded = Message::Live(Snapshot {
        stage: Stage::Listening(PLAYING),
        overloaded: true,
        delay: Delay::Measured(Seconds(0.2)),
        ..Snapshot::default()
    });
    let (loud, _) = after(model(), [overloaded]);
    assert_eq!(
        status(&loud),
        "Вхід перевантажено. Зменш гучність мікрофона або відсунь його від гітари."
    );
    assert!(warnings(&loud).is_empty());
    let (headphones, _) = after(model(), [live(Stage::Listening(PLAYING))]);
    assert_eq!(
        warnings(&headphones),
        [
            "Барабанів у мікрофоні не чую, отже ти в навушниках. Один раз виміряй затримку в налаштуваннях."
        ]
    );
}

#[test]
fn failures_are_said_aloud() {
    let lost = SoundError::Lost {
        device: Device::Input,
    };
    let (failed, _) = after(model(), [Message::Engine(Event::Failed(lost.clone()))]);
    assert_eq!(
        status(&failed),
        "Вхід від'єднався. Перевір кабель або вибери інший вхід."
    );
    let (away, effects) = after(model(), [live(Stage::Away(lost))]);
    assert!(status(&away).ends_with("продовжу сам."));
    assert!(matches!(effects[..], [Effect::Scout]));
    let (over, _) = after(
        model(),
        [
            live(Stage::Demo(Some(PLAYING))),
            Message::Engine(Event::DemoOver),
            live(Stage::Idle),
        ],
    );
    assert_eq!(over.cycle(), 0);
}

#[test]
fn midi_blocks_editing_and_says_why() {
    let part = MidiPart {
        events: Vec::new(),
        bpm: Bpm(83.0),
        halved: true,
    };
    let midi = Message::Midi {
        name: "z.mid".into(),
        part: Ok(part),
    };
    let (blocked, effects) = after(model(), [midi, Message::Edit(Cell::first(0))]);
    assert!(effects.is_empty());
    assert!(blocked.notes.score.is_some() && !blocked.part.can_undo());
    let broken = Message::Midi {
        name: "x".into(),
        part: Err(MidiProblem::Wrong(MidiError::NoDrums)),
    };
    let (same, _) = after(blocked, [broken]);
    assert!(
        same.part.midi().is_some(),
        "негодный файл не выгоняет годный"
    );
}

#[test]
fn the_cursor_stays_inside_the_bar() {
    let corner = Cell::first(2).moved(-1, -1);
    assert_eq!(corner, Cell::first(2));
    let far = corner.moved(100, 0).moved(0, 5);
    assert_eq!((far.lane, far.step), (Lane::Kick, STEPS - 1));
    assert_eq!(far.moved(0, 1), far);
}

#[test]
fn the_tape_name_does_not_pretend_the_delay_is_known() {
    let name = |delay| {
        let snapshot = Snapshot {
            delay,
            tape: Seconds(30.0),
            ..Snapshot::default()
        };
        let (_, effects) = after(model(), [Message::Live(snapshot), Message::PickTape]);
        let Some(Effect::PickTape(name)) = effects.into_iter().next() else {
            panic!("не спросил имя");
        };
        name
    };
    assert_eq!(name(Delay::Unknown), "zombie-unmeasured-headphones.wav");
    assert_eq!(
        name(Delay::Measured(Seconds(0.205))),
        "zombie-205ms-speakers.wav"
    );
    assert_eq!(
        name(Delay::Remembered(Seconds(0.1))),
        "zombie-100ms-headphones.wav"
    );
    let (short, effects) = after(model(), [Message::PickTape]);
    assert!(effects.is_empty() && short.notes.tape.is_some());
}

fn waiting(phase: Phase, counting: bool, beat: f64) -> Message {
    live(Stage::Listening(View {
        phase,
        counting,
        position: None,
        metronome: Some(Pulse {
            beat: Beat(beat),
            count: beat.rem_euclid(4.0) as usize,
        }),
        ..PLAYING
    }))
}

/// Гитара загорается, только когда четыре щелчка прозвучали. Пока их слушаем, о неизмеренной
/// задержке говорить рано.
#[test]
fn the_guitar_is_called_after_the_count_in() {
    let shown = |message| {
        let (model, _) = after(model(), [message]);
        (model.cue(), warnings(&model).len())
    };
    assert_eq!(
        shown(waiting(Phase::Waiting, true, -0.3)),
        (Some(Cue::Count(None)), 0)
    );
    assert_eq!(
        shown(waiting(Phase::Waiting, true, 3.9)),
        (Some(Cue::Count(Some(3))), 0)
    );
    assert_eq!(
        shown(waiting(Phase::Waiting, false, 4.0)),
        (Some(Cue::Enter), 1)
    );
    assert_eq!(
        shown(waiting(Phase::Locking, false, 5.0)),
        (Some(Cue::Keep), 1)
    );
    assert_eq!(shown(live(Stage::Listening(PLAYING))).0, None);
    assert_eq!(after(model(), []).0.cue(), None);
}

#[test]
fn a_loud_voice_is_explained() {
    let view = View {
        voice: true,
        confidence: 0.9,
        ..PLAYING
    };
    let (singing, _) = after(model(), [live(Stage::Listening(view))]);
    assert!(status(&singing).starts_with("Чую голос гучніше за гітару"));
}

/// Запись включают до игры или на ходу. В проверке барабаны молчат, её не пишем.
#[test]
fn the_play_is_recorded_when_asked() {
    let mut model = model();
    model.takes = "takes".into();
    let folder = Some(PathBuf::from("takes"));
    let (model, effects) = after(model, [Message::Listen]);
    assert_eq!(started(&effects).unwrap().record, None);
    let playing = live(Stage::Listening(PLAYING));
    let (model, effects) = after(model, [playing, Message::Record(true)]);
    let [Effect::SaveSettings, Effect::Engine(Request::Record(now))] = &effects[..] else {
        panic!("{effects:?}");
    };
    assert!(*now == folder && model.is_recording());
    let (model, effects) = after(model, [Message::Trial]);
    assert_eq!(started(&effects).unwrap().record, None);
    let (model, effects) = after(model, [Message::Listen]);
    assert_eq!(started(&effects).unwrap().record, folder);

    // Запись дописывается после остановки, и слушать её можно прямо из окна
    let recorded = |measured| {
        Message::Engine(Event::Recorded {
            path: "takes/Zombie 7.wav".into(),
            length: Seconds(192.6),
            measured,
        })
    };
    let playing = live(Stage::Listening(PLAYING));
    let stopped = [playing, Message::Stop, live(Stage::Idle), recorded(true)];
    let (model, _) = after(model, stopped);
    assert_eq!(status(&model), "Записано: Zombie 7.wav, 3:12.");
    let (model, effects) = after(model, [Message::PlayTake]);
    assert!(matches!(&effects[..], [Effect::Open(path)] if path.ends_with("Zombie 7.wav")));
    let (model, _) = after(model, [Message::Stop, recorded(false)]);
    assert!(note(Lang::Uk, model.notes.takes.as_ref().unwrap()).contains("не виміряно"));
}
