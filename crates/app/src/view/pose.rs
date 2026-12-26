//! Поза барабанщика: чистая функция от партии и доли. Перенос `drummer.js`.
//! Он сидит лицом к нам, поэтому его правая рука слева.

use eframe::egui::{Pos2, Vec2, pos2, vec2};
use zd_core::song::{Event, Instrument};
use zd_core::time::Bpm;

const REST_RIGHT: Pos2 = pos2(262.0, 194.0);
const REST_LEFT: Pos2 = pos2(446.0, 260.0);
const SHOULDER_RIGHT: Pos2 = pos2(276.0, 138.0);
const SHOULDER_LEFT: Pos2 = pos2(364.0, 138.0);
/// Удары ближе этого считаются одновременными, доли.
const TOGETHER: f64 = 0.02;
/// «Удара ещё не было».
const NEVER: f64 = 99.0;

/// Куда приходит кончик палочки. У бочки его нет: по ней бьёт нога.
pub const fn target(instrument: Instrument) -> Option<Pos2> {
    Some(match instrument {
        Instrument::Snare => pos2(446.0, 262.0),
        Instrument::HatClosed | Instrument::HatOpen => pos2(540.0, 214.0),
        Instrument::Crash => pos2(500.0, 112.0),
        Instrument::CrashTwo => pos2(146.0, 104.0),
        Instrument::Ride => pos2(104.0, 178.0),
        Instrument::TomHigh => pos2(368.0, 196.0),
        Instrument::TomLow => pos2(262.0, 196.0),
        Instrument::FloorTom => pos2(166.0, 260.0),
        Instrument::Kick => return None,
    })
}

fn is_drum(instrument: Instrument) -> bool {
    matches!(
        instrument,
        Instrument::Snare | Instrument::TomHigh | Instrument::TomLow | Instrument::FloorTom
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hand {
    Right,
    Left,
}

/// Один удар одной руки.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Blow {
    beat: f64,
    at: Pos2,
    velocity: f32,
}

/// Кто какой рукой бьёт. Тарелки ведёт правая, малый левая, дробь и шестнадцатые по очереди.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Plan {
    events: Vec<Event>,
    right: Vec<Blow>,
    left: Vec<Blow>,
}

impl Plan {
    /// `events`: удары предыдущего, текущего и следующего кругов в долях текущего. Соседи нужны,
    /// чтобы рука успела замахнуться через границу.
    pub fn new(events: Vec<Event>) -> Self {
        let mut plan = Self::default();
        let mut last: Option<(Hand, f64)> = None;
        let mut rest = &events[..];
        while let Some(first) = rest.first() {
            let beat = first.at.0;
            let group;
            (group, rest) = rest.split_at(rest.partition_point(|e| e.at.0 - beat < TOGETHER));
            let find = |wanted: fn(Instrument) -> bool| {
                group.iter().find(|e| wanted(e.instrument)).copied()
            };
            let drum = find(is_drum);
            let metal = find(|i| !is_drum(i) && i != Instrument::Kick);
            let hand = match (drum, metal) {
                (Some(drum), Some(metal)) => {
                    plan.give(Hand::Left, drum);
                    plan.give(Hand::Right, metal);
                    Hand::Right
                }
                (Some(event), None) | (None, Some(event)) => {
                    let hand = match last {
                        Some((Hand::Right, before)) if beat - before < 0.3 => Hand::Left,
                        Some((Hand::Left, before)) if beat - before < 0.3 => Hand::Right,
                        _ if event.instrument == Instrument::Snare => Hand::Left,
                        _ => Hand::Right,
                    };
                    plan.give(hand, event);
                    hand
                }
                (None, None) => continue,
            };
            last = Some((hand, beat));
        }
        plan.events = events;
        plan
    }

    fn give(&mut self, hand: Hand, event: Event) {
        let Some(at) = target(event.instrument) else {
            return;
        };
        let blow = Blow {
            beat: event.at.0,
            at,
            velocity: event.velocity,
        };
        match hand {
            Hand::Right => self.right.push(blow),
            Hand::Left => self.left.push(blow),
        }
    }

    /// Сколько долей прошло с последнего удара и какой он был силы.
    fn since(&self, wanted: &[Instrument], beat: f64) -> (f64, f32) {
        self.events
            .iter()
            .take_while(|e| e.at.0 <= beat)
            .filter(|e| wanted.contains(&e.instrument))
            .last()
            .map_or((NEVER, 0.0), |e| (beat - e.at.0, e.velocity))
    }
}

/// Палочка: где её кончик над целью и как высоко он поднят.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Tip {
    at: Pos2,
    lift: f32,
}

/// Перелёт, замах, удар ровно в долю.
fn tip(blows: &[Blow], beat: f64, rest: Pos2) -> Tip {
    let next = blows.partition_point(|b| b.beat <= beat);
    let (past, coming) = (next.checked_sub(1).map(|i| blows[i]), blows.get(next));
    let (gap, end) = match (past, coming) {
        (None, None) => {
            return Tip {
                at: rest,
                lift: 0.0,
            };
        }
        (past, Some(q)) => ((q.beat - past.map_or(-9.0, |p| p.beat)).min(1.5), q.beat),
        (Some(p), None) => (1.2, p.beat + 1.2),
    };
    let from = past.map_or(rest, |p| p.at);
    let to = coming.map_or(rest, |q| q.at);
    let k = ((beat - end + gap) / gap).clamp(0.0, 1.0) as f32;
    let u = (k * 1.15).min(1.0);
    let way = u * u * (3.0 - 2.0 * u);
    let force = 0.6 + 0.5 * coming.map_or(0.2, |q| q.velocity);
    let height = (gap as f32 / 0.8).min(1.0) * 62.0 * force;
    Tip {
        at: from + (to - from) * way,
        lift: (std::f32::consts::PI * k.powf(1.5)).sin() * height,
    }
}

/// Рука с палочкой. Вид спереди: перспектива укорачивает всё, поэтому длины не постоянны.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Arm {
    pub shoulder: Pos2,
    pub elbow: Pos2,
    pub wrist: Pos2,
    pub tip: Pos2,
}

impl Arm {
    fn new(hand: Hand, tip: Tip, bob: f32) -> Self {
        let (out, shoulder) = match hand {
            Hand::Right => (-1.0, SHOULDER_RIGHT),
            Hand::Left => (1.0, SHOULDER_LEFT),
        };
        let shoulder = shoulder + vec2(0.0, bob);
        let far = ((shoulder.x - tip.at.x) * 0.62).clamp(-84.0, 84.0);
        let far = if far.abs() < 20.0 { -out * 20.0 } else { far };
        let wrist = tip.at + vec2(far, -30.0 - tip.lift * 0.5);
        let reach = wrist - shoulder;
        let bend = vec2(out * 17.0 + reach.x * 0.5, 58.0 + reach.y.min(0.0) * 0.45);
        Self {
            shoulder,
            elbow: shoulder + bend,
            wrist,
            tip: tip.at - vec2(0.0, tip.lift),
        }
    }
}

/// Тарелка на стойке: середина и наклон в покое, градусы.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cymbal {
    pub instrument: Instrument,
    pub center: Pos2,
    pub radius: f32,
    pub tilt: f32,
    /// Где стоит стойка.
    pub base: f32,
}

pub const CYMBALS: [Cymbal; 3] = [
    Cymbal {
        instrument: Instrument::CrashTwo,
        center: pos2(146.0, 104.0),
        radius: 74.0,
        tilt: 12.0,
        base: 120.0,
    },
    Cymbal {
        instrument: Instrument::Ride,
        center: pos2(104.0, 178.0),
        radius: 62.0,
        tilt: 8.0,
        base: 84.0,
    },
    Cymbal {
        instrument: Instrument::Crash,
        center: pos2(500.0, 112.0),
        radius: 70.0,
        tilt: -12.0,
        base: 548.0,
    },
];

/// Барабаны, которые вспыхивают от удара. Порядок тот же, что у [`Pose::flashes`].
pub const DRUMS: [Instrument; 4] = [
    Instrument::TomLow,
    Instrument::TomHigh,
    Instrument::FloorTom,
    Instrument::Snare,
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pose {
    pub right: Arm,
    pub left: Arm,
    /// Сдвиг тела и головы.
    pub body: Vec2,
    pub head: Vec2,
    /// Поворот головы, градусы.
    pub turn: f32,
    pub flashes: [f32; DRUMS.len()],
    pub kick_flash: f32,
    /// На сколько пластик бочки прогнулся.
    pub kick_dent: f32,
    /// Наклон каждой из [`CYMBALS`], градусы.
    pub tilts: [f32; CYMBALS.len()],
    pub hat_lift: f32,
    pub hat_tilt: f32,
}

impl Pose {
    /// Сидит и ждёт.
    pub fn still() -> Self {
        Self::at(&Plan::default(), None, Bpm(82.0))
    }

    /// `beat`: доля в круге. `None`: ничего не играет.
    pub fn at(plan: &Plan, beat: Option<f64>, bpm: Bpm) -> Self {
        let near = |beat: f64| plan.events.iter().any(|e| (e.at.0 - beat).abs() < 1.5);
        let nod = beat
            .filter(|&beat| near(beat))
            .map_or(0.0, |beat| (-(beat % 1.0) * 4.0).exp() as f32 * 5.0);
        let arm = |hand, blows: &[Blow], rest| {
            let tip = beat.map_or(
                Tip {
                    at: rest,
                    lift: 0.0,
                },
                |beat| tip(blows, beat, rest),
            );
            Arm::new(hand, tip, nod * 0.4)
        };
        // Секунды с последнего удара и его сила
        let age = |wanted: &[Instrument]| {
            let (beats, velocity) = beat.map_or((NEVER, 0.0), |beat| plan.since(wanted, beat));
            (bpm.duration_of(beats).0 as f32, velocity)
        };
        let (kick, kick_force) = age(&[Instrument::Kick]);
        let (hat, hat_force) = age(&[Instrument::HatClosed, Instrument::HatOpen]);
        let is_open = beat.is_some_and(|beat| {
            let open = plan.since(&[Instrument::HatOpen], beat).0;
            open <= plan.since(&[Instrument::HatClosed], beat).0 && hat < 1.0
        });
        Self {
            right: arm(Hand::Right, &plan.right, REST_RIGHT),
            left: arm(Hand::Left, &plan.left, REST_LEFT),
            body: vec2(0.0, nod * 0.4),
            head: vec2(0.0, nod),
            turn: beat.map_or(0.0, |b| {
                (b * std::f64::consts::FRAC_PI_2).sin() as f32 * 3.0
            }),
            flashes: DRUMS.map(|drum| {
                let (time, force) = age(&[drum]);
                force * (-time * 9.0).exp()
            }),
            kick_flash: kick_force * 0.8 * (-kick * 9.0).exp(),
            kick_dent: 3.0 * kick_force * (-kick * 14.0).exp(),
            tilts: CYMBALS.map(|c| {
                let (time, force) = age(&[c.instrument]);
                let swing = force * 15.0 * (-time * 2.0).exp() * (time * 13.0 + 1.0).sin();
                c.tilt - swing * c.tilt.signum()
            }),
            hat_lift: if is_open { 5.0 } else { 0.0 },
            hat_tilt: if is_open {
                hat_force * 7.0 * (-hat * 6.0).exp() * (hat * 26.0).sin()
            } else {
                0.0
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zd_core::song::{Score, Song};
    use zd_core::time::CyclePos;

    fn plan(score: &Score, cycle: usize) -> Plan {
        Plan::new(super::super::drummer::around(score, cycle))
    }

    #[test]
    fn a_stick_touches_the_drum_exactly_on_the_hit() {
        let score = Song::built_in().unwrap().score();
        let mut checked = 0;
        for cycle in 0..score.cycles().len() {
            let plan = plan(&score, cycle);
            for (blows, is_right) in [(&plan.right, true), (&plan.left, false)] {
                for blow in blows.iter().filter(|b| (0.0..16.0).contains(&b.beat)) {
                    // Одновременные удары одной рукой невозможны, но проверить это стоит здесь же
                    for beat in [blow.beat, blow.beat - 1e-9] {
                        let pose = Pose::at(&plan, Some(beat), Bpm(83.0));
                        let arm = if is_right { pose.right } else { pose.left };
                        assert!(
                            arm.tip.distance(blow.at) < 0.01,
                            "круг {cycle}, {blow:?}: {arm:?}"
                        );
                    }
                    checked += 1;
                }
            }
        }
        assert!(checked > 1000, "{checked}");
    }

    #[test]
    fn every_hit_has_a_hand() {
        let score = Song::built_in().unwrap().score();
        for cycle in 0..score.cycles().len() {
            let plan = plan(&score, cycle);
            for event in plan
                .events
                .iter()
                .filter(|e| e.instrument != Instrument::Kick)
            {
                let at = target(event.instrument);
                let hits = plan.right.iter().chain(&plan.left);
                let near = |b: &Blow| (b.beat - event.at.0).abs() < TOGETHER && Some(b.at) == at;
                assert!(hits.into_iter().any(near), "круг {cycle}: {event:?}");
            }
        }
    }

    /// Числа сделаны из `drummer.js` скриптом `pose_js.mjs`, там они округлены до десятых.
    #[test]
    fn the_pose_is_the_same_as_in_js() {
        let score = Song::built_in().unwrap().score();
        let golden = include_str!("../../../../testdata/golden/drummer.csv");
        for line in golden.lines().skip(1) {
            let row: Vec<f32> = line.split(',').map(|n| n.parse().unwrap()).collect();
            let plan = plan(&score, row[0] as usize);
            let beat: f64 = line.split(',').nth(1).unwrap().parse().unwrap();
            let pose = Pose::at(&plan, Some(beat), Bpm(83.0));
            let points = [pose.right, pose.left]
                .into_iter()
                .flat_map(|a| [a.shoulder, a.elbow, a.wrist, a.tip])
                .flat_map(|p| [p.x, p.y]);
            let ours: Vec<f32> = points
                .chain([pose.body.y, pose.head.y, pose.turn])
                .chain(pose.flashes)
                .chain([pose.kick_flash, 64.0 - pose.kick_dent])
                .chain(pose.tilts)
                .chain([-pose.hat_lift, pose.hat_tilt])
                .collect();
            assert_eq!(ours.len(), row.len() - 2);
            for (i, (ours, js)) in ours.iter().zip(&row[2..]).enumerate() {
                assert!(
                    (ours - js).abs() < 0.0502,
                    "столбец {i}: {ours}, а в JS {js}\n{line}"
                );
            }
        }
    }

    #[test]
    fn a_hit_flashes_and_fades() {
        let event = |at, instrument| Event {
            at: CyclePos(at),
            instrument,
            velocity: 1.0,
        };
        let plan = Plan::new(vec![
            event(1.0, Instrument::Snare),
            event(2.0, Instrument::Kick),
            event(3.0, Instrument::HatOpen),
        ]);
        let at = |beat| Pose::at(&plan, Some(beat), Bpm(120.0));
        assert_eq!(at(0.99).flashes, [0.0; 4]);
        assert_eq!(at(1.0).flashes[3], 1.0);
        assert!(at(1.5).flashes[3] < 0.2);
        assert_eq!((at(2.0).kick_dent, at(1.9).kick_dent), (3.0, 0.0));
        assert_eq!((at(3.0).hat_lift, at(2.9).hat_lift), (5.0, 0.0));
        assert_eq!(Pose::at(&plan, None, Bpm(120.0)), Pose::still());
    }
}
