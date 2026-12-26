//! Субтитры: что петь на каком аккорде. Аккорд в тексте это такт песни, поэтому место каждого аккорда
//! известно, и всё, что над ним поётся, загорается вместе, как в караоке. Внутри такта места слов
//! неизвестны: ритма пения в тексте нет.

use zd_core::song::Section;

use crate::sheet::{self, Line, Piece};

/// Долей в такте.
const BAR: f64 = 4.0;
/// Слоги до первого аккорда строки поются перед ним, по полдоли каждый.
const PICKUP: f64 = 0.5;
/// Дольше этого слова перед аккордом не длятся: прошлой строке надо допеть свой такт.
const LONGEST_PICKUP: f64 = 2.0;
/// Столько долей допетая строка ещё видна.
const HOLD: f64 = 1.0;

/// Всё, что поётся на одном аккорде.
#[derive(Clone, PartialEq, Debug)]
pub struct Part {
    pub text: String,
    /// Аккорд сменился посреди слова: эта часть продолжает его без пробела.
    pub joined: bool,
    /// Доли от начала песни.
    start: f64,
    end: f64,
}

/// Строка текста. В ней есть хотя бы одна часть.
#[derive(Clone, PartialEq, Debug)]
pub struct Phrase {
    pub parts: Vec<Part>,
}

impl Phrase {
    fn start(&self) -> f64 {
        self.parts.first().map_or(0.0, |part| part.start)
    }

    fn end(&self) -> f64 {
        self.parts.last().map_or(0.0, |part| part.end)
    }

    pub fn text(&self) -> String {
        let mut text = String::new();
        for part in &self.parts {
            if !text.is_empty() && !part.joined {
                text.push(' ');
            }
            text += &part.text;
        }
        text
    }
}

/// Аккордов в тексте части не столько, сколько в ней тактов.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Misfit {
    pub section: usize,
    pub chords: usize,
    pub bars: usize,
}

/// Что показать прямо сейчас.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Now<'a> {
    pub phrase: &'a Phrase,
    /// Часть строки, которая поётся. `None`: пауза или строка ещё впереди.
    pub part: Option<usize>,
    /// Через сколько долей начнётся эта строка, если она впереди.
    pub wait: Option<f64>,
    pub next: Option<&'a Phrase>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Subtitles {
    /// По возрастанию начала.
    phrases: Vec<Phrase>,
    pub misfits: Vec<Misfit>,
}

impl Subtitles {
    pub fn new(text: &str, form: &[Section]) -> Self {
        let lines = sheet::parse(&sheet::arranged(text, form));
        let rows = rows(&lines, form);
        let mut found = Self::default();
        let mut sung = Vec::new();
        let mut first = 0;
        for (section, rows) in rows.iter().enumerate() {
            let bars = sheet::bars(&form[section]);
            let mut bar = 0;
            let mut has_words = false;
            for row in rows {
                let own = Sung::new(row, first + bar);
                has_words |= !own.parts.is_empty();
                if bar < bars && !own.parts.is_empty() {
                    sung.push(own);
                }
                bar += chords(row);
            }
            // Аккорды без слов, как в проигрыше, субтитрам не мешают
            if has_words && bar != bars {
                let chords = bar;
                found.misfits.push(Misfit {
                    section,
                    chords,
                    bars,
                });
            }
            first += bars;
        }
        sung.sort_by(|a, b| a.start().total_cmp(&b.start()));
        let starts: Vec<f64> = sung.iter().map(Sung::start).collect();
        for (number, own) in sung.into_iter().enumerate() {
            let next = starts.get(number + 1).copied();
            found
                .phrases
                .push(own.phrase(next.unwrap_or(f64::INFINITY)));
        }
        found
    }

    pub fn is_empty(&self) -> bool {
        self.phrases.is_empty()
    }

    /// `beat`: доли от начала песни. `None`: петь больше нечего.
    pub fn at(&self, beat: f64) -> Option<Now<'_>> {
        let begun = self.phrases.partition_point(|p| p.start() <= beat);
        let sung = begun
            .checked_sub(1)
            .filter(|&i| beat < self.phrases[i].end() + HOLD);
        let shown = sung.unwrap_or(begun);
        let phrase = self.phrases.get(shown)?;
        let is_now = |part: &Part| (part.start..part.end).contains(&beat);
        Some(Now {
            phrase,
            part: phrase.parts.iter().position(is_now),
            wait: Some(phrase.start() - beat).filter(|wait| *wait > 0.0),
            next: self.phrases.get(shown + 1),
        })
    }
}

fn chords(row: &[Piece]) -> usize {
    row.iter().filter(|piece| piece.chord.is_some()).count()
}

/// Строки текста по частям песни. Части узнаёт по заголовкам. Куски без заголовков идут подряд по
/// куплетам и припевам, а припев без своего текста берёт текст прошлого.
fn rows<'a>(lines: &'a [Line], form: &[Section]) -> Vec<Vec<&'a [Piece]>> {
    let mut rows: Vec<Vec<&[Piece]>> = vec![Vec::new(); form.len()];
    let mut stanzas: Vec<Vec<&[Piece]>> = vec![Vec::new()];
    for (line, place) in lines.iter().zip(sheet::places(lines, form)) {
        match (line, place) {
            (Line::Row(row), Some(section)) => rows[section].push(row),
            (Line::Row(row), None) => {
                if let Some(stanza) = stanzas.last_mut() {
                    stanza.push(row);
                }
            }
            (Line::Blank | Line::Title(_), _) => stanzas.push(Vec::new()),
        }
    }
    let is_free = |i: &usize| rows[*i].is_empty() && sheet::is_sung(&form[*i]);
    let mut free = (0..form.len())
        .filter(is_free)
        .collect::<Vec<_>>()
        .into_iter();
    let mut section = free.next();
    for stanza in stanzas {
        let new: usize = stanza.iter().map(|row| chords(row)).sum();
        if let Some(i) = section {
            let taken: usize = rows[i].iter().map(|row| chords(row)).sum();
            if taken > 0 && taken + new > sheet::bars(&form[i]) {
                section = free.next();
            }
        }
        if let Some(i) = section {
            rows[i].extend(stanza);
        }
    }
    let mut last = Vec::new();
    for (rows, section) in rows.iter_mut().zip(form) {
        if sheet::is_chorus(section) {
            if rows.is_empty() {
                rows.clone_from(&last);
            }
            last.clone_from(rows);
        }
    }
    rows
}

/// Строка, разложенная по аккордам.
struct Sung {
    parts: Vec<Piecemeal>,
    /// Слоги до первого аккорда.
    before: usize,
    /// Такт первого аккорда, от начала песни.
    first: usize,
}

struct Piecemeal {
    text: String,
    joined: bool,
    /// Какой это аккорд строки, считая с единицы. 0: до первого аккорда.
    chord: usize,
}

impl Sung {
    fn new(row: &[Piece], first: usize) -> Self {
        // Буквы и аккорд, который над ними звучит
        let mut letters = Vec::new();
        let mut chord = 0;
        for piece in row {
            chord += usize::from(piece.chord.is_some());
            letters.extend(piece.words.chars().map(|letter| (letter, chord)));
        }
        let words = letters.split(|(letter, _)| letter.is_whitespace());
        let mut parts: Vec<Piecemeal> = Vec::new();
        let mut before = 0;
        for word in words.filter(|word| !word.is_empty()) {
            let mut begin = 0;
            for end in cut(word) {
                // Аккорд посреди слога относится ко всему слогу: на сайтах он часто съезжает на букву
                let chord = word[end - 1].1;
                before += usize::from(chord == 0);
                let syllable = word[begin..end].iter().map(|(letter, _)| letter);
                match parts.last_mut().filter(|part| part.chord == chord) {
                    Some(part) => {
                        if begin == 0 {
                            part.text.push(' ');
                        }
                        part.text.extend(syllable);
                    }
                    None => parts.push(Piecemeal {
                        text: syllable.collect(),
                        joined: begin > 0,
                        chord,
                    }),
                }
                begin = end;
            }
        }
        Self {
            parts,
            before,
            first,
        }
    }

    /// Сколько длятся слова до первого аккорда.
    fn pickup(&self) -> f64 {
        (self.before as f64 * PICKUP).min(LONGEST_PICKUP)
    }

    fn start(&self) -> f64 {
        self.first as f64 * BAR - self.pickup()
    }

    /// Раскладывает строку по долям. `next`: когда начинается следующая, к этому времени надо допеть.
    fn phrase(self, next: f64) -> Phrase {
        let (start, first) = (self.start(), self.first);
        let place = |chord: usize| match chord.checked_sub(1) {
            None => (start, first as f64 * BAR),
            Some(before) => {
                let origin = (first + before) as f64 * BAR;
                let room = (next - origin).clamp(BAR - LONGEST_PICKUP, BAR);
                (origin, origin + room)
            }
        };
        let parts = self.parts.into_iter().map(|part| {
            let (start, end) = place(part.chord);
            Part {
                text: part.text,
                joined: part.joined,
                start,
                end,
            }
        });
        Phrase {
            parts: parts.collect(),
        }
    }
}

/// Где кончается каждый слог слова. Согласные между гласными поются со следующим слогом, в конце слова
/// с последним. В латинице гласные подряд это один слог.
fn ends(word: &[(char, usize)]) -> Vec<usize> {
    let mut ends = Vec::new();
    let mut sung = None;
    for (i, &(letter, _)) in word.iter().enumerate() {
        if is_vowel(letter) {
            let is_joined = letter.is_ascii() && sung == Some(i);
            ends.extend(sung.filter(|_| !is_joined));
            sung = Some(i + 1);
        }
    }
    if is_silent(word) {
        ends.pop();
    }
    ends.push(word.len());
    ends
}

/// То же, но если аккорд внутри слова стоит перед гласной, согласные делит он сам: gui-tar, а не
/// gu-itar. В начале слова не делим: туда аккорд обычно попал, съехав на букву.
fn cut(word: &[(char, usize)]) -> Vec<usize> {
    let mut ends = ends(word);
    for i in 1..ends.len() {
        let syllable = &word[ends[i - 1]..ends[i]];
        let chord = syllable.last().map(|(_, chord)| *chord);
        let before = syllable.iter().take_while(|x| Some(x.1) != chord);
        let consonants = before.clone().count();
        if before.into_iter().all(|(letter, _)| !is_vowel(*letter)) {
            ends[i - 1] += consonants;
        }
    }
    ends
}

/// Немая «e» в конце английского слова: one, five, used, но не little и не wanted.
fn is_silent(word: &[(char, usize)]) -> bool {
    let letters = word.iter().rev().map(|(letter, _)| letter);
    let last: Vec<char> = letters
        .skip_while(|letter| !letter.is_alphanumeric())
        .take(3)
        .map(char::to_ascii_lowercase)
        .collect();
    let is_mute =
        |c: char, loud: &str| c.is_ascii_alphabetic() && !is_vowel(c) && !loud.contains(c);
    match last[..] {
        ['e', before, ..] => is_mute(before, "l"),
        ['d', 'e', before] => is_mute(before, "td"),
        _ => false,
    }
}

fn is_vowel(letter: char) -> bool {
    let letter = letter.to_lowercase().next().unwrap_or(letter);
    "aeiouyаеёиоуыэюяіїє".contains(letter) || ('à'..='ü').contains(&letter)
}

#[cfg(test)]
mod tests {
    use zd_core::song::Song;

    use super::*;

    fn form() -> Vec<Section> {
        Song::built_in().unwrap().sections().to_vec()
    }

    /// Что поётся на этой доле, или «-».
    fn sung(subtitles: &Subtitles, beat: f64) -> String {
        let now = subtitles.at(beat);
        let part = now.and_then(|now| Some(now.phrase.parts[now.part?].text.clone()));
        part.unwrap_or_else(|| "-".into())
    }

    /// Куплет 1 начинается после четырёх кругов вступления, то есть с доли 64.
    #[test]
    fn everything_on_a_chord_lights_up_together() {
        let text = "[Куплет 1]\n[Em]раз два [C]три [G]че-ты-ре [D/F#]пять";
        let subtitles = Subtitles::new(text, &form());
        for (beat, word) in [
            (63.9, "-"),
            (64.0, "раз два"),
            (67.9, "раз два"),
            (68.0, "три"),
            (71.9, "три"),
            (72.0, "че-ты-ре"),
            (76.0, "пять"),
            (79.9, "пять"),
            (80.0, "-"),
        ] {
            assert_eq!(sung(&subtitles, beat), word, "доля {beat}");
        }
        let misfit = Misfit {
            section: 1,
            chords: 4,
            bars: 16,
        };
        assert_eq!(subtitles.misfits, [misfit]);
    }

    /// Слова перед аккордом поются до него. Аккорд сменился посреди слова: загорается остаток слова.
    #[test]
    fn pickups_and_split_words_are_kept() {
        let text = "Куплет 1:\nи вот [Em]нача[C]ло\nи [G]даль[D/F#]ше";
        let subtitles = Subtitles::new(text, &form());
        assert_eq!(sung(&subtitles, 62.9), "-");
        assert_eq!(sung(&subtitles, 63.0), "и вот");
        assert_eq!(sung(&subtitles, 64.0), "нача");
        assert_eq!(sung(&subtitles, 68.5), "ло");
        assert_eq!(sung(&subtitles, 71.5), "и");
        assert_eq!(sung(&subtitles, 72.0), "даль");
        assert_eq!(sung(&subtitles, 76.5), "ше");
        assert_eq!(subtitles.at(64.0).unwrap().phrase.text(), "и вот начало");
    }

    /// Аккорд внутри слова делит его там, где стоит, а съехавший на первую букву не делит.
    #[test]
    fn a_chord_cuts_a_word_where_it_stands() {
        for (line, first, second) in [
            ("[Em]и гром[C]че", "и гром", "че"),
            ("[Em]a win[C]dow", "a win", "dow"),
            ("[Em]a w[C]indow", "a", "window"),
            ("[Em]a wi[C]ndow", "a wi", "ndow"),
            ("[Em]a windo[C]w", "a wi", "ndow"),
        ] {
            let subtitles = Subtitles::new(&format!("[Verse 1]\n{line}"), &form());
            let now = [64.0, 68.0].map(|beat| sung(&subtitles, beat));
            assert_eq!(now, [first, second], "{line}");
        }
    }

    #[test]
    fn syllables_are_counted() {
        for (word, count) in [
            ("мы", 1),
            ("гитара", 3),
            ("моє", 2),
            ("в", 1),
            ("head", 1),
            ("little", 2),
            ("guitar", 2),
            ("one", 1),
            ("time,", 1),
            ("tree", 1),
            ("used", 1),
            ("wanted", 2),
            ("la-la-la", 3),
        ] {
            let letters: Vec<_> = word.chars().map(|letter| (letter, 0)).collect();
            assert_eq!(ends(&letters).len(), count, "{word}");
        }
    }

    /// Устроен как подбор, который прислал пользователь: в куплете строки на 4, 4, 2, 2, 2 и 2 такта,
    /// слова до аккорда, аккорды съехали на букву, у проигрыша и концовки слов нет. Слова свои.
    const SHEET: &str = "\
[Куплет]
Em     C             G            D/F#
Новая песня началась, струны зазвенели
Em           C            G      D/F#
Тихо за окном сегодня, только мы запели
     Em                         C
И вот друг мой верный, старая моя гитара
     G                    D/F#
Мы с ней вдвоём, мы с ней играем
       Em                       C
А за окном и дождь, и снег, и град, и ветер
     G                  D/F#
Мы с ней вдвоём, мы с ней играем

[Приспів]
     Em      C        G     D/F#
А ну громче, громче, гитара, гита-а-ра
       Em      C        G     D/F#
Ещё раз громче, громче, гитара, гита-а-ра, о

[Інтерлюдія]
Em C G D/F#

Em C G D/F#


[Куплет]
Em     C             G            D/F#
Новая песня началась, струны зазвенели
Em           C            G      D/F#
Тихо за окном сегодня, только мы запели
     Em                         C
И вот друг мой верный, старая моя гитара
     G                    D/F#
Мы с ней вдвоём, мы с ней играем
       Em                       C
А за окном и дождь, и снег, и град, и ветер
     G                  D/F#
Мы с ней вдвоём, мы с ней играем

[Приспів]
     Em      C        G     D/F#
А ну громче, громче, гитара, гита-а-ра
       Em      C        G     D/F#
Ещё раз громче, громче, гитара, гита-а-ра

[Кінцівка]
Em C G D/F#";

    #[test]
    fn a_sheet_from_a_site_fits_the_song() {
        let subtitles = Subtitles::new(SHEET, &form());
        assert_eq!(subtitles.misfits, []);
        assert_eq!(subtitles.phrases.len(), 16);
        // Где первый аккорд строки: такты от начала песни
        let verse = |first: usize| [0, 4, 8, 10, 12, 14].map(|bar| first + bar);
        let chorus = |first: usize| [0, 4].map(|bar| first + bar);
        let bars = [&verse(16)[..], &chorus(32), &verse(48), &chorus(64)].concat();
        for (phrase, bar) in subtitles.phrases.iter().zip(bars) {
            let beat = bar as f64 * BAR;
            assert!(
                (beat - LONGEST_PICKUP..=beat).contains(&phrase.start()),
                "{}: {}, а аккорд на {beat}",
                phrase.text(),
                phrase.start()
            );
        }
        // Аккорд съехал на букву внутрь слова, но слово загорается вместе с ним
        assert_eq!(sung(&subtitles, 64.0), "Новая");
        assert_eq!(sung(&subtitles, 68.0), "песня началась,");
        // Каждая часть загорается, и по порядку
        let mut seen: Vec<(String, String)> = Vec::new();
        for step in 0..34 * 16 * 16 {
            let Some(now) = subtitles.at(f64::from(step) / 16.0) else {
                break;
            };
            if let Some(part) = now.part {
                let part = (now.phrase.text(), part.to_string());
                if seen.last() != Some(&part) {
                    seen.push(part);
                }
            }
        }
        let all: Vec<_> = subtitles
            .phrases
            .iter()
            .flat_map(|p| (0..p.parts.len()).map(|i| (p.text(), i.to_string())))
            .collect();
        assert_eq!(seen, all);
    }

    /// Аккорд перед последней буквой слога забирает весь слог, пробелы и дефисы остаются на месте.
    #[test]
    fn a_line_reads_the_same_when_split() {
        for line in [
            "[Em]one two[C]three four",
            "ля-[Em]ля-ля, [C]ля![G]",
            "a[Em] b [C] c",
        ] {
            let subtitles = Subtitles::new(&format!("[Verse 1]\n{line}"), &form());
            let plain = sheet::bare(line);
            let plain: Vec<&str> = plain.split_whitespace().collect();
            assert_eq!(subtitles.phrases[0].text(), plain.join(" "), "{line}");
        }
    }

    /// Обычный текст без аккордов и заголовков тоже ложится на песню.
    #[test]
    fn plain_text_fills_verses_and_choruses() {
        let line = "ля ля ля ля\n";
        let (verse, chorus) = (line.repeat(8), "на на на на\n".repeat(4));
        let text = format!("{verse}\n{chorus}\n{verse}");
        let subtitles = Subtitles::new(&text, &form());
        assert_eq!(subtitles.misfits, []);
        // Куплет 1: доли 64..128, припев 1: 128..160, проигрыш: 160..192, куплет 2: 192..256
        for (beat, word) in [
            (64.0, "ля ля"),
            (124.5, "ля ля"),
            (128.0, "на на"),
            (156.5, "на на"),
            (164.0, "-"),
            (192.0, "ля ля"),
            // Второй припев повторяет первый
            (256.0, "на на"),
        ] {
            assert_eq!(sung(&subtitles, beat), word, "доля {beat}");
        }
        let wait = subtitles.at(172.0).unwrap().wait;
        assert_eq!(wait, Some(20.0), "в проигрыше видно, сколько ждать");
        assert_eq!(subtitles.at(300.0), None);
    }

    #[test]
    fn titles_in_three_languages_find_their_sections() {
        for text in [
            "[Verse 1]\nla\n[Pre-Chorus]\nlu\n[Chorus]\nna\n[Verse 2]\nda\n[Chorus]\n[Solo]\noh",
            "Куплет 1:\nla\nПеред-приспів:\nlu\nПриспів:\nna\nКуплет 2:\nda\nПриспів:\n\nСоло:\noh",
            "[Куплет]\nla\n\nlu\n[Припев]\nna\n[Куплет]\nda\n[Припев]\nna\n[Соло]\noh",
        ] {
            let form = form();
            let subtitles = Subtitles::new(text, &form);
            let starts: Vec<_> = subtitles
                .phrases
                .iter()
                .map(|p| (p.text(), p.start()))
                .collect();
            let first = |name: &str| {
                let before = form.iter().take_while(|s| s.name != name);
                before.map(sheet::bars).sum::<usize>() as f64 * BAR
            };
            let wanted = [
                ("la", first("Куплет 1")),
                ("lu", first("Куплет 1") + 4.0 * BAR),
                ("na", first("Припев 1")),
                ("da", first("Куплет 2")),
                ("na", first("Припев 2")),
                ("oh", first("Соло")),
            ];
            let wanted = wanted.map(|(text, at)| (text.to_owned(), at));
            assert_eq!(starts, wanted, "{text}");
        }
    }

    #[test]
    fn strange_text_is_survived() {
        for text in [
            "",
            "[Chorus]",
            "[Em]",
            "!!! ...",
            "🎸 [C]🎸",
            "Em C G D/F#",
            ":",
            "[Verse 99]\nla",
        ] {
            let subtitles = Subtitles::new(text, &form());
            for beat in 0..500 {
                let _ = subtitles.at(f64::from(beat));
            }
        }
        assert!(Subtitles::new("la", &[]).is_empty());
    }

    /// Больше тактов, чем есть в части, не поместится: об этом скажем.
    #[test]
    fn extra_lines_are_reported() {
        let text = format!("[Припев 1]\n{}", "[Em]ля [C]ля\n".repeat(6));
        let subtitles = Subtitles::new(&text, &form());
        assert_eq!(subtitles.misfits[0].chords, 12);
        assert_eq!(subtitles.misfits[0].bars, 8);
        assert!(subtitles.phrases.iter().take(4).all(|p| p.start() < 160.0));
        assert_eq!(
            subtitles.phrases.len(),
            8,
            "по четыре строки в двух припевах"
        );
    }
}
