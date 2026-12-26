//! Что показывает справка: как зажимать аккорды и какой бой играть. Из этого же собирается печать.

use eframe::egui::{Color32, vec2};
use zd_core::song::STEPS;

use crate::drawing::{Drawing, arrow};
use crate::lang::Lang;
use crate::texts;

const STRINGS: usize = 6;

/// Как взять аккорд. Струны от шестой, самой толстой, к первой.
pub struct Grip {
    pub name: &'static str,
    /// Лад на каждой струне: `0` открытая, `None` не звучит.
    frets: [Option<u8>; STRINGS],
    /// Палец на каждой струне: от указательного `1` до мизинца `4`, `0` никакой.
    fingers: [u8; STRINGS],
}

/// Аккорды песни в том порядке, в котором они идут. Пальцы как в листках пользователя `Zombie-UA.pdf`
/// и `Zombie-EN.pdf`.
pub const GRIPS: [Grip; 4] = [
    Grip {
        name: "Em",
        frets: [Some(0), Some(2), Some(2), Some(0), Some(0), Some(0)],
        fingers: [0, 1, 2, 0, 0, 0],
    },
    Grip {
        name: "C",
        frets: [None, Some(3), Some(2), Some(0), Some(1), Some(0)],
        fingers: [0, 3, 2, 0, 1, 0],
    },
    Grip {
        name: "G",
        frets: [Some(3), Some(2), Some(0), Some(0), Some(0), Some(3)],
        fingers: [2, 1, 0, 0, 0, 3],
    },
    Grip {
        name: "D/F#",
        frets: [Some(2), None, Some(0), Some(2), Some(3), Some(2)],
        fingers: [1, 0, 0, 2, 4, 3],
    },
];

/// Полное имя аккорда и какие струны играть, в порядке [`GRIPS`].
pub fn grips(l: Lang) -> [(&'static str, &'static str); 4] {
    [
        (
            l.pick("Мі мінор", "E minor"),
            l.pick("Грай усі 6 струн", "Play all 6 strings"),
        ),
        (
            l.pick("До мажор", "C major"),
            l.pick("Починай із 5-ї струни", "Start on the 5th string"),
        ),
        (
            l.pick("Соль мажор", "G major"),
            l.pick("Грай усі 6 струн", "Play all 6 strings"),
        ),
        (
            l.pick("Ре з фа-дієзом у басу", "D major over F#"),
            l.pick(
                "Грай 6-ту струну, приглуши 5-ту",
                "Play the 6th string, mute the 5th",
            ),
        ),
    ]
}

impl Grip {
    /// Номер струны, как их считают гитаристы: первая самая тонкая.
    fn number(place: usize) -> usize {
        STRINGS - place
    }

    /// Струна и лад каждого пальца, от указательного.
    fn places(&self) -> Vec<(u8, usize, u8)> {
        let mut places: Vec<_> = self
            .fingers
            .iter()
            .zip(self.frets)
            .enumerate()
            .filter(|(_, (finger, _))| **finger > 0)
            .filter_map(|(i, (finger, fret))| Some((*finger, Self::number(i), fret?)))
            .collect();
        places.sort_unstable();
        places
    }

    /// То же словами, для экранного диктора.
    pub fn told(&self, l: Lang) -> Vec<String> {
        let mut lines: Vec<_> = self
            .places()
            .into_iter()
            .map(|(finger, string, fret)| {
                let finger = finger_name(l, finger);
                l.pick(
                    format!("{finger}: струна {string}, лад {fret}"),
                    format!("{finger}: string {string}, fret {fret}"),
                )
            })
            .collect();
        let silent: Vec<_> = (0..STRINGS)
            .filter(|&i| self.frets[i].is_none())
            .map(|i| Self::number(i).to_string())
            .collect();
        if !silent.is_empty() {
            let text = l.pick("Мовчать струни", "Silent strings");
            lines.push(format!("{text}: {}", silent.join(", ")));
        }
        lines
    }

    /// Над грифом номера струн, слева номера ладов.
    pub fn drawing(&self, l: Lang) -> Drawing {
        const LEFT: f32 = 52.0;
        const RIGHT: f32 = 18.0;
        const APART: f32 = 30.0;
        const MARKS: f32 = 30.0;
        const NUT: f32 = 44.0;
        const FRET: f32 = 38.0;
        const FRETS: u8 = 3;
        let x = |string: usize| LEFT + APART * string as f32;
        let y = |fret: u8| NUT + FRET * f32::from(fret);
        let (right, bottom) = (x(STRINGS - 1), y(FRETS));
        let mut drawing = Drawing::new(vec2(right + RIGHT, bottom + 6.0));
        drawing.text((16.0, MARKS), 13.0, l.pick("Лад", "Fret"));
        for fret in 0..=FRETS {
            let width = if fret == 0 { 6.0 } else { 1.5 };
            drawing.line((LEFT, y(fret)), (right, y(fret)), width);
            if fret > 0 {
                drawing.text((16.0, y(fret) - FRET / 2.0), 15.0, fret.to_string());
            }
        }
        for (i, fret) in self.frets.into_iter().enumerate() {
            // Толстые струны слева, как на грифе
            let width = 3.0 - 0.36 * i as f32;
            drawing.line((x(i), NUT), (x(i), bottom), width);
            drawing.text((x(i), 9.0), 15.0, Self::number(i).to_string());
            match fret {
                None => drawing.text((x(i), MARKS), 20.0, "×"),
                Some(0) => drawing.ring((x(i), MARKS), 5.5),
                Some(fret) => {
                    let at = (x(i), y(fret) - FRET / 2.0);
                    let finger = self.fingers[i];
                    drawing.dot(at, 13.0, color(finger), finger.to_string());
                }
            }
        }
        drawing
    }
}

/// У каждого пальца свой цвет, одинаковый на всех схемах. Белая цифра читается на любом.
fn color(finger: u8) -> Color32 {
    match finger {
        1 => Color32::from_rgb(8, 99, 175),
        2 => Color32::from_rgb(0, 122, 94),
        3 => Color32::from_rgb(181, 65, 24),
        _ => Color32::from_rgb(122, 63, 158),
    }
}

/// Кружок пальца для подписи: цвет и цифра те же, что на схемах.
pub fn finger(l: Lang, finger: u8) -> (Drawing, &'static str) {
    let mut drawing = Drawing::new(vec2(24.0, 24.0));
    drawing.dot((12.0, 12.0), 12.0, color(finger), finger.to_string());
    let name = finger_name(l, finger);
    (drawing, name.split_once(' ').map_or(name, |(_, name)| name))
}

fn finger_name(l: Lang, finger: u8) -> &'static str {
    match finger {
        1 => l.pick("1 вказівний", "1 index"),
        2 => l.pick("2 середній", "2 middle"),
        3 => l.pick("3 безіменний", "3 ring"),
        _ => l.pick("4 мізинець", "4 little"),
    }
}

/// Какой палец какой цифрой. На бумаге заменяет строчки под каждой схемой.
pub fn fingers(l: Lang) -> String {
    [1, 2, 3, 4].map(|finger| finger_name(l, finger)).join(", ")
}

/// Пояснение к схемам.
pub fn legend(l: Lang) -> &'static str {
    l.pick(
        "Ліва рука. 6-та струна найтовстіша, 1-ша найтонша. ○ відкрита струна, × не грати. \
         Притискай біля самого ладу, не посередині.",
        "Left hand. String 6 is the thickest, string 1 the thinnest. ○ is an open string, × means \
         do not play. Press right behind the fret, not in the middle.",
    )
}

/// Как переставлять руку: с какого на какой аккорд и что сделать.
pub fn moves(l: Lang) -> [(&'static str, &'static str); 5] {
    [
        (
            "Em → C",
            l.pick(
                "Залиш середній палець на 2-му ладу 4-ї струни. Вказівним затисни 2-гу струну на \
                 1-му ладу, а безіменним 5-ту струну на 3-му ладу.",
                "Keep your middle finger on the 4th string at fret 2. Move your index finger to \
                 the 2nd string at fret 1 and place your ring finger on the 5th string at fret 3.",
            ),
        ),
        (
            "C → G",
            l.pick(
                "Середній іде на 6-ту струну, 3-й лад, вказівний на 5-ту, 2-й лад, безіменний на \
                 1-шу, 3-й лад.",
                "The middle finger goes to string 6, fret 3, the index to string 5, fret 2, the \
                 ring to string 1, fret 3.",
            ),
        ),
        (
            "G → D/F#",
            l.pick(
                "Вказівний на тому ж ладу йде на 6-ту струну, його кінчик глушить 5-ту. Безіменний \
                 зсувається на 2-й лад 1-ї струни.",
                "The index stays at fret 2 and moves to string 6, its tip mutes string 5. The ring \
                 slides to fret 2 on string 1.",
            ),
        ),
        (
            "D/F# → Em",
            l.pick(
                "Лад той самий: вказівний на одну струну тонше, середній на одну товще.",
                "Same fret: the index moves one string thinner, the middle one string thicker.",
            ),
        ),
        (
            l.pick("Не встигаєш", "Too slow"),
            l.pick(
                "Останній удар такту («4і») зіграй по відкритих струнах, поки рука переставляється.",
                "Play the last strum of the bar (“4&”) on open strings while the hand moves.",
            ),
        ),
    ]
}

/// Бой на один такт.
pub struct Strumming {
    /// Доля удара и вниз ли он.
    strokes: &'static [(f32, bool)],
}

/// От простого к живому. Основной второй.
pub const STRUMMINGS: [Strumming; 3] = [
    Strumming {
        strokes: &[(0.0, true), (1.0, true), (2.0, true), (3.0, true)],
    },
    Strumming {
        strokes: &[
            (0.0, true),
            (0.5, true),
            (1.0, true),
            (1.5, true),
            (2.0, true),
            (2.5, true),
            (3.0, true),
            (3.5, true),
        ],
    },
    Strumming {
        strokes: &[
            (0.0, true),
            (0.5, true),
            (1.0, true),
            (1.5, true),
            (1.75, false),
            (2.0, true),
            (2.5, true),
            (3.0, true),
        ],
    },
];

impl Strumming {
    fn steps(&self) -> [bool; STEPS] {
        let mut steps = [false; STEPS];
        for (at, _) in self.strokes {
            steps[(at * 4.0) as usize] = true;
        }
        steps
    }

    /// Тот же счёт, что пишет «Проверка без барабанов».
    pub fn counted(&self, l: Lang) -> String {
        texts::pattern(l, self.steps())
    }

    pub fn drawing(&self, l: Lang) -> Drawing {
        const BEAT: f32 = 96.0;
        const LEFT: f32 = 20.0;
        const HALVES: usize = 8;
        let x = |beat: f32| LEFT + beat * BEAT;
        let mut drawing = Drawing::new(vec2(x(4.0), 82.0));
        for &(at, down) in self.strokes {
            if down {
                arrow(&mut drawing, x(at), 6.0, 50.0, 3.0);
            } else {
                arrow(&mut drawing, x(at), 50.0, 20.0, 2.0);
            }
        }
        for half in 0..HALVES {
            let at = (x(half as f32 / 2.0), 68.0);
            if half % 2 == 0 {
                drawing.text(at, 18.0, (half / 2 + 1).to_string());
            } else {
                drawing.text(at, 14.0, texts::half(l, half * 2));
            }
        }
        drawing
    }
}

/// Название боя и что о нём сказать, в порядке [`STRUMMINGS`].
pub fn strummings(l: Lang) -> [(&'static str, &'static str); 3] {
    [
        (
            l.pick("Для початку", "To start with"),
            l.pick(
                "Один удар на долю, усі вниз. Грай так, поки зміна акордів не стане рівною.",
                "One strum per beat, all down. Stay here until the chord changes are even.",
            ),
        ),
        (
            l.pick("Основний", "The main one"),
            l.pick(
                "Рівні восьмі, усі вниз: так пісню показують в уроках, на цьому вона й тримається. \
                 Куплет тихіше, приспів на повну.",
                "Even eighths, all down: this is how lessons teach the song and what drives it. \
                 Verse softer, chorus full on.",
            ),
        ),
        (
            l.pick("Живіше", "Livelier"),
            l.pick(
                "Після «2і» легкий удар угору, а «4і» пропусти: буде час переставити руку.",
                "Add a light upstroke after “2&” and skip “4&”: it gives time to move the hand.",
            ),
        ),
    ]
}

pub fn strumming_note(l: Lang) -> &'static str {
    l.pick(
        "↓ від товстої струни до тонкої, ↑ назад. Рахуй уголос: цифра це доля, «і» її половина. \
         Акорд міняється на «раз». Рука не зупиняється, навіть коли пропускає удар. Чи виходить \
         рівно, покаже «Перевірка без барабанів»: там той самий запис рахунком.",
        "↓ from the thick string to the thin one, ↑ back. Count aloud: a number is a beat, “&” is \
         its half. The chord changes on beat one. The hand never stops, even when it skips a \
         strum. “Check without drums” shows if it is even: it uses the same counting.",
    )
}

#[cfg(test)]
mod tests {
    use zd_core::chords::Chord;

    use super::*;

    fn notes(grip: &Grip) -> Vec<i32> {
        const OPEN: [i32; STRINGS] = [40, 45, 50, 55, 59, 64];
        OPEN.iter()
            .zip(grip.frets)
            .filter_map(|(open, fret)| Some(open + i32::from(fret?)))
            .collect()
    }

    fn grip(name: &str) -> &'static Grip {
        GRIPS.iter().find(|g| g.name == name).unwrap()
    }

    /// Схемы дают ровно те ноты, что и аккорды песни: G и D/F# те же, что у синтетической гитары.
    #[test]
    fn the_grips_sound_like_the_chords() {
        assert_eq!(
            Chord::MAIN.map(|c| c.name()),
            GRIPS.each_ref().map(|g| g.name)
        );
        for (name, bass, chord) in [
            ("Em", 4, [4, 7, 11]),
            ("C", 0, [0, 4, 7]),
            ("G", 7, [7, 11, 2]),
            ("D/F#", 6, [2, 6, 9]),
        ] {
            let notes = notes(grip(name));
            assert_eq!(notes[0] % 12, bass, "{name}");
            for note in &notes {
                assert!(chord.contains(&(note % 12)), "{name}: {note}");
            }
            for class in chord {
                assert!(notes.iter().any(|n| n % 12 == class), "{name}: нет {class}");
            }
        }
        assert_eq!(notes(grip("G")), [43, 47, 50, 55, 59, 67]);
        assert_eq!(notes(grip("D/F#")), [42, 50, 57, 62, 66]);
    }

    /// Листки пользователя: палец, струна, лад.
    #[test]
    fn the_fingers_are_as_on_the_users_sheets() {
        for (name, places) in [
            ("Em", vec![(1, 5, 2), (2, 4, 2)]),
            ("C", vec![(1, 2, 1), (2, 4, 2), (3, 5, 3)]),
            ("G", vec![(1, 5, 2), (2, 6, 3), (3, 1, 3)]),
            ("D/F#", vec![(1, 6, 2), (2, 3, 2), (3, 1, 2), (4, 2, 3)]),
        ] {
            assert_eq!(grip(name).places(), places, "{name}");
        }
    }

    /// Палец стоит там, где струна зажата, и каждый только один раз.
    #[test]
    fn a_hand_can_take_every_grip() {
        for grip in &GRIPS {
            for (fret, finger) in grip.frets.iter().zip(grip.fingers) {
                assert_eq!(fret.is_some_and(|f| f > 0), finger > 0, "{}", grip.name);
            }
            let places = grip.places();
            assert!(places.windows(2).all(|p| p[0].0 != p[1].0), "{}", grip.name);
            // Указательный не дальше от порожка, чем остальные
            assert!(places.iter().all(|p| p.2 >= places[0].2), "{}", grip.name);
        }
    }

    /// Советы о смене аккордов сверены со схемами.
    #[test]
    fn the_advice_matches_the_grips() {
        let place = |name, finger| {
            let places = grip(name).places();
            places.iter().find(|p| p.0 == finger).map(|p| (p.1, p.2))
        };
        assert_eq!(
            (place("Em", 2), place("C", 2)),
            (Some((4, 2)), Some((4, 2)))
        );
        assert_eq!((place("C", 1), place("C", 3)), (Some((2, 1)), Some((5, 3))));
        assert_eq!((place("G", 2), place("G", 1)), (Some((6, 3)), Some((5, 2))));
        assert_eq!(
            (place("G", 3), place("D/F#", 3)),
            (Some((1, 3)), Some((1, 2)))
        );
        assert_eq!(place("D/F#", 1), Some((6, 2)));
        assert_eq!(place("Em", 1), Some((5, 2)));
        assert_eq!(place("D/F#", 2), Some((3, 2)));
        assert_eq!(place("Em", 2), Some((4, 2)));
    }

    #[test]
    fn the_strumming_is_counted_like_in_the_check() {
        let counted = STRUMMINGS.each_ref().map(|s| s.counted(Lang::Uk));
        assert_eq!(counted[0], "1, 2, 3, 4");
        assert_eq!(counted[1], "1, 1і, 2, 2і, 3, 3і, 4, 4і");
        assert_eq!(
            counted[2],
            "1, 1і, 2, 2і, 3, 3і, 4 і між ними 1 на шістнадцяті"
        );
    }
}
