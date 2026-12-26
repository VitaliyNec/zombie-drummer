//! Текст песни с аккордами. Самого текста в программе нет, его вставляет человек. Понимает аккорды в
//! скобках, `[Em]слово`, и строку аккордов над строкой слов, как на сайтах с подборами.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde::{Deserialize, Serialize};
use zd_core::chords::Chord;
use zd_core::song::Section;

use crate::store::Saved;

/// Больше этого не вставить, букв.
pub const LIMIT: usize = 20_000;

/// Текст, который вставил человек.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Words {
    version: u32,
    pub text: String,
}

impl Default for Words {
    fn default() -> Self {
        Self {
            version: Self::VERSION,
            text: String::new(),
        }
    }
}

/// Текст можно положить рядом с программой, тогда вставлять его в окне не нужно.
pub const BESIDE: &str = "words.txt";

/// Текст из файла в этой папке. `None`: файла нет или он не читается.
pub fn beside(folder: &Path) -> Option<String> {
    let path = folder.join(BESIDE);
    match fs::read_to_string(&path) {
        Ok(text) => {
            log::info!("Words taken from {}", path.display());
            Some(clean(&text))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => {
            log::warn!("{} can't be read: {e}", path.display());
            None
        }
    }
}

/// Текст, который положили в `assets/words.txt` перед сборкой. В исходниках его нет.
pub fn built_in() -> Option<String> {
    let text = include_str!(concat!(env!("OUT_DIR"), "/words.txt"));
    (!text.trim().is_empty()).then(|| {
        log::info!("Words taken from the program itself");
        clean(text)
    })
}

/// «Блокнот» умеет ставить в начало метку порядка байтов.
fn clean(text: &str) -> String {
    let text = text.trim_start_matches('\u{feff}');
    text.chars().take(LIMIT).collect()
}

impl Saved for Words {
    const NAME: &'static str = "words";
    const VERSION: u32 = 1;

    fn version(&self) -> u32 {
        self.version
    }
}

/// Кусок строки: слова и аккорд над их началом.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Piece {
    pub chord: Option<String>,
    pub words: String,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Line {
    /// Часть песни: `[Куплет 1]` или «Куплет 1:».
    Title(String),
    Row(Vec<Piece>),
    Blank,
}

impl Piece {
    /// Можно ли здесь перенести строку. Аккорд не отрывается от стольких букв, сколько в нём самом:
    /// иначе он раздвинул бы слова.
    fn is_complete(&self) -> bool {
        let chord = self.chord.as_ref().map_or(0, String::len);
        self.words.ends_with(' ') && self.words.chars().count() > chord + 1
    }
}

impl Line {
    fn has_chords(&self) -> bool {
        matches!(self, Self::Row(pieces) if pieces.iter().any(|p| p.chord.is_some()))
    }

    fn is_bare(&self) -> bool {
        matches!(self, Self::Row(_)) && !self.has_chords()
    }
}

/// Похоже ли на аккорд: Em, C, G7, D/F#, Cmaj7.
fn is_chord(text: &str) -> bool {
    const KINDS: [&str; 7] = ["maj", "min", "dim", "aug", "sus", "add", "m"];
    let is_note = |c: char| ('A'..='G').contains(&c);
    let Some(mut rest) = text.strip_prefix(is_note) else {
        return false;
    };
    rest = rest.strip_prefix(['#', 'b']).unwrap_or(rest);
    while !rest.is_empty() {
        if let Some(bass) = rest.strip_prefix('/')
            && let Some(sharp) = bass.strip_prefix(is_note)
        {
            return matches!(sharp, "" | "#" | "b");
        }
        let kind = KINDS.iter().find_map(|kind| rest.strip_prefix(kind));
        let digit = rest.strip_prefix(|c: char| c.is_ascii_digit());
        match kind.or(digit) {
            Some(shorter) => rest = shorter,
            None => return false,
        }
    }
    true
}

/// Слово и его место в строке, в буквах.
fn tokens(line: &str) -> Vec<(usize, &str)> {
    let mut tokens = Vec::new();
    let mut start = None;
    for (count, (at, letter)) in line.char_indices().chain([(line.len(), ' ')]).enumerate() {
        match (letter.is_whitespace(), start) {
            (false, None) => start = Some((count, at)),
            (true, Some((column, from))) => {
                tokens.push((column, &line[from..at]));
                start = None;
            }
            _ => {}
        }
    }
    tokens
}

/// Аккорды строки, в которой, кроме них, ничего нет. Тактовые черты и повторы вроде «x2» не мешают.
fn only_chords(line: &str) -> Option<Vec<(usize, &str)>> {
    let is_mark = |text: &str| text.chars().all(|c| "|-–.:/x×()0123456789".contains(c));
    let mut chords = Vec::new();
    for (column, token) in tokens(line) {
        let bare = token.trim_start_matches('[').trim_end_matches(']');
        if is_chord(bare) {
            chords.push((column, bare));
        } else if !is_mark(token) {
            return None;
        }
    }
    (!chords.is_empty()).then_some(chords)
}

fn title(line: &str) -> Option<&str> {
    let line = line.trim();
    let inside = line.strip_prefix('[').and_then(|l| l.strip_suffix(']'));
    if let Some(name) = inside {
        return (!name.contains(['[', ']']) && !is_chord(name)).then_some(name);
    }
    line.strip_suffix(':')
        .filter(|name| (1..=4).contains(&name.split_whitespace().count()))
}

/// Ставит аккорды в скобках перед буквой с их номером. За концом строки добавляет пробелы.
fn with_chords(words: &str, chords: &[(usize, &str)]) -> String {
    let mut letters = words.chars();
    let mut taken = 0;
    let mut out = String::new();
    for &(column, chord) in chords {
        while taken < column {
            out.push(letters.next().unwrap_or(' '));
            taken += 1;
        }
        out.push_str(&format!("[{chord}]"));
    }
    out.extend(letters);
    out
}

/// Приводит к одному виду: аккорды внутри строки в скобках.
fn inline(text: &str) -> Vec<String> {
    let lines: Vec<String> = text.lines().map(|l| l.replace('\t', "    ")).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_end();
        let next = lines.get(i + 1).map(|l| l.trim_end()).filter(|next| {
            !next.trim().is_empty()
                && title(next).is_none()
                && only_chords(next).is_none()
                && !next.contains('[')
        });
        match (only_chords(line), next) {
            (Some(chords), Some(words)) if !line.contains('[') => {
                out.push(with_chords(words, &chords));
                i += 2;
            }
            _ => {
                out.push(line.to_owned());
                i += 1;
            }
        }
    }
    out
}

fn row(line: &str) -> Line {
    // Строка из одних аккордов без скобок: это тоже аккорды, а не слова
    let bracketed = match only_chords(line) {
        Some(chords) if !line.contains('[') => {
            let spelled: Vec<_> = chords.iter().map(|(_, c)| format!("[{c}]   ")).collect();
            Some(spelled.concat())
        }
        _ => None,
    };
    let mut rest = bracketed.as_deref().unwrap_or(line);
    let mut pieces = vec![Piece::default()];
    while let Some(letter) = rest.chars().next() {
        let chord = rest
            .strip_prefix('[')
            .and_then(|r| r.split_once(']'))
            .filter(|(name, _)| is_chord(name));
        if let Some((name, after)) = chord {
            pieces.push(Piece {
                chord: Some(name.to_owned()),
                words: String::new(),
            });
            rest = after;
            continue;
        }
        if let Some(last) = pieces.last_mut() {
            // Новое слово начинает новый кусок: по кускам строка переносится
            if last.is_complete() && letter != ' ' {
                pieces.push(Piece {
                    chord: None,
                    words: letter.to_string(),
                });
            } else {
                last.words.push(letter);
            }
        }
        rest = &rest[letter.len_utf8()..];
    }
    pieces.retain(|p| p.chord.is_some() || !p.words.is_empty());
    Line::Row(pieces)
}

fn read(line: &str) -> Line {
    match title(line) {
        _ if line.trim().is_empty() => Line::Blank,
        Some(name) => Line::Title(name.to_owned()),
        None => row(line),
    }
}

/// Разбирает текст. Пустые строки по краям и подряд убирает.
pub fn parse(text: &str) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    for line in inline(text) {
        let line = read(&line);
        let is_extra = line == Line::Blank && matches!(lines.last(), None | Some(Line::Blank));
        if !is_extra {
            lines.push(line);
        }
    }
    if lines.last() == Some(&Line::Blank) {
        lines.pop();
    }
    lines
}

/// Есть ли строки без аккордов и есть ли строки с ними.
pub fn marks(lines: &[Line]) -> (bool, bool) {
    let bare = lines.iter().any(Line::is_bare);
    (bare, lines.iter().any(Line::has_chords))
}

/// Тактов в части песни.
pub fn bars(section: &Section) -> usize {
    section.cycles.len() * section.chords.len()
}

/// Как часть называется в партии, без номера: «Куплет».
fn base(section: &Section) -> &str {
    let name = section.name.as_str();
    name.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ')
}

pub fn is_chorus(section: &Section) -> bool {
    base(section) == "Припев"
}

/// Поют ли в этой части обычно.
pub fn is_sung(section: &Section) -> bool {
    is_chorus(section) || base(section) == "Куплет"
}

/// О какой части говорит заголовок. Имена частей те, что в партии.
fn meant(title: &str) -> Option<&'static str> {
    const NAMES: [(&str, &[&str]); 7] = [
        ("Куплет", &["куплет", "verse"]),
        ("Припев", &["припев", "приспів", "chorus", "refrain"]),
        (
            "Проигрыш",
            &[
                "проигрыш",
                "програш",
                "интерлюд",
                "інтерлюд",
                "interlude",
                "instrumental",
            ],
        ),
        ("Брейк", &["брейк", "break", "bridge", "бридж"]),
        ("Соло", &["соло", "solo"]),
        ("Кода", &["кода", "концовк", "кінцівк", "outro", "ending"]),
        ("Вступление", &["вступ", "intro"]),
    ];
    let title = title.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| title.contains(word));
    let found = NAMES.iter().find(|(_, words)| has(words));
    found.map(|(name, _)| *name)
}

/// «Pre-Chorus» и «предприпев» это конец куплета, а не припев.
fn is_before_chorus(title: &str) -> bool {
    let title = title.to_lowercase().replace([' ', '-'], "");
    ["prechorus", "предприпев", "передприспів"]
        .iter()
        .any(|name| title.contains(name))
}

/// К какой части песни относится каждая строка, если судить по заголовкам.
pub fn places(lines: &[Line], form: &[Section]) -> Vec<Option<usize>> {
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    let mut place = None;
    let mut places = Vec::with_capacity(lines.len());
    for line in lines {
        if let Line::Title(title) = line
            && !is_before_chorus(title)
        {
            place = meant(title).and_then(|name| {
                let number = title.split_whitespace().last();
                let number = number.and_then(|word| word.parse().ok());
                let count = seen.entry(name).or_default();
                *count = number.unwrap_or(*count + 1);
                let own = form.iter().enumerate().filter(|(_, s)| base(s) == name);
                own.map(|(i, _)| i).nth(count.checked_sub(1)?)
            });
        }
        places.push(place);
    }
    places
}

/// Сколько аккордов поставить на каждую строку, чтобы текст части занял все её такты. Лишние достаются
/// первым строкам. Больше четырёх на строку не ставим.
fn share(bars: usize, rows: usize) -> Vec<usize> {
    // По два такта, а если строк слишком много, то по одному
    let unit = if rows * 2 <= bars { 2 } else { 1 };
    let units = bars / unit;
    let own = |row| units / rows + usize::from(row < units % rows);
    (0..rows).map(|row| (unit * own(row)).clamp(1, 4)).collect()
}

/// Расставляет аккорды там, где их нет, равномерно по строке. Если часть песни понятна по
/// заголовку, то столько, чтобы хватило на все её такты, иначе по два на строку, и каждый кусок
/// начинается с Em. Точное место на слух поправит человек.
pub fn arranged(text: &str, form: &[Section]) -> String {
    let texts = inline(text);
    let lines: Vec<Line> = texts.iter().map(|line| read(line)).collect();
    let places = places(&lines, form);
    // Сколько аккордов получит каждая строка каждой части
    let shares: Vec<Vec<usize>> = (0..form.len())
        .map(|section| {
            let own = || {
                let all = lines.iter().zip(&places);
                all.filter(|(_, p)| **p == Some(section)).map(|(l, _)| l)
            };
            let rows = own().filter(|line| line.is_bare()).count();
            // Часть уже размечена человеком: остальное обычным образом
            if own().any(Line::has_chords) {
                vec![2; rows]
            } else {
                share(bars(&form[section]), rows)
            }
        })
        .collect();
    let mut shares: Vec<_> = shares.into_iter().map(Vec::into_iter).collect();
    let mut turn = 0;
    let mut before = None;
    let mut out = Vec::new();
    for ((text, line), place) in texts.iter().zip(&lines).zip(&places) {
        let circle = place.map_or(Chord::MAIN, |section| form[section].chords);
        if *place != before {
            (turn, before) = (0, *place);
        }
        match line {
            // У безымянных кусков место в песне неизвестно, и круг начинается заново
            Line::Blank | Line::Title(_) if place.is_none() => turn = 0,
            Line::Blank | Line::Title(_) => {}
            Line::Row(_) if line.is_bare() => {
                let count = place.and_then(|section| shares[section].next());
                let count = count.unwrap_or(2);
                let chords: Vec<_> = columns(text, count)
                    .into_iter()
                    .enumerate()
                    .map(|(i, column)| (column, circle[(turn + i) % circle.len()].name()))
                    .collect();
                out.push(with_chords(text, &chords));
                turn += count;
                continue;
            }
            Line::Row(pieces) => turn += pieces.iter().filter(|p| p.chord.is_some()).count(),
        }
        out.push(text.clone());
    }
    out.join("\n")
}

/// Буквы, перед которыми встанут аккорды: начала слов, ближайшие к равным долям строки. Слов мало:
/// остальные аккорды уходят за конец.
fn columns(line: &str, count: usize) -> Vec<usize> {
    let length = line.trim_end().chars().count();
    let starts: Vec<usize> = tokens(line).iter().map(|(column, _)| *column).collect();
    let mut taken = 0;
    (0..count)
        .map(|i| {
            let ideal = i * length / count;
            let left = starts.iter().enumerate().skip(taken);
            let nearest = left.min_by_key(|(_, start)| start.abs_diff(ideal));
            match nearest {
                Some((number, start)) => {
                    taken = number + 1;
                    *start
                }
                None => {
                    taken += 1;
                    length + 1 + (taken - starts.len() - 1) * 5
                }
            }
        })
        .collect()
}

/// Убирает все аккорды, слова остаются.
pub fn bare(text: &str) -> String {
    let mut out = Vec::new();
    for line in inline(text) {
        match row(&line) {
            parsed if title(&line).is_none() && parsed.has_chords() => {
                let Line::Row(pieces) = parsed else { continue };
                let words: String = pieces.into_iter().map(|p| p.words).collect();
                if !words.trim().is_empty() {
                    out.push(words.trim_end().to_owned());
                }
            }
            _ => out.push(line),
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use zd_core::song::Song;

    use super::*;

    fn pieces(line: &str) -> Vec<(String, String)> {
        let Line::Row(pieces) = row(line) else {
            panic!("{line}")
        };
        let told = |p: Piece| (p.chord.unwrap_or_default(), p.words);
        pieces.into_iter().map(told).collect()
    }

    fn pair(chord: &str, words: &str) -> (String, String) {
        (chord.into(), words.into())
    }

    #[test]
    fn the_text_is_found_beside_the_program() {
        let folder = std::env::temp_dir().join(format!("zd-beside-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(BESIDE);
        assert_eq!(beside(&folder), None);
        fs::write(&path, "\u{feff}[Куплет]\r\n[Em]раз").unwrap();
        assert_eq!(beside(&folder).as_deref(), Some("[Куплет]\r\n[Em]раз"));
        fs::write(&path, b"\xff\xfe\x00").unwrap();
        assert_eq!(beside(&folder), None);
        fs::write(&path, "я".repeat(LIMIT + 5)).unwrap();
        assert_eq!(beside(&folder).unwrap().chars().count(), LIMIT);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn chords_are_told_from_words() {
        for chord in [
            "Em", "C", "G", "D/F#", "D/F", "Cmaj7", "Am7", "Bb", "F#m", "Dsus4",
        ] {
            assert!(is_chord(chord), "{chord}");
        }
        for word in [
            "", "em", "Hey", "Bad", "Come", "Еm", "D/", "Go", "E-", "Dog", "D/F#x",
        ] {
            assert!(!is_chord(word), "{word}");
        }
    }

    #[test]
    fn a_row_is_split_by_words_and_chords() {
        let expected = [pair("Em", "раз "), pair("", "два "), pair("C", "три")];
        assert_eq!(pieces("[Em]раз два [C]три"), expected);
        let expected = [pair("D/F#", "в том "), pair("", "же "), pair("", "месте")];
        assert_eq!(pieces("[D/F#]в том же месте"), expected);
        // Скобки, в которых не аккорд, остаются словами
        assert_eq!(pieces("раз [тихо]"), [pair("", "раз "), pair("", "[тихо]")]);
        assert_eq!(pieces("Em  C | G x2").len(), 3);
    }

    /// Так тексты выглядят на сайтах с подборами.
    #[test]
    fn chords_above_the_words_are_understood() {
        let text = "[Куплет 1]\nEm      C\nраз два три\n\n\nG   D/F#\n\nПрипев:\nля ля";
        let lines = parse(text);
        let title = |name: &str| Line::Title(name.into());
        assert_eq!(lines[0], title("Куплет 1"));
        assert_eq!(lines[1], row("[Em]раз два [C]три"));
        assert_eq!(lines[2], Line::Blank);
        assert_eq!(lines[3], row("[G]   [D/F#]   "));
        assert_eq!(lines[4], Line::Blank);
        assert_eq!(lines[5], title("Припев"));
        assert_eq!(lines[6], row("ля ля"));
        assert_eq!(marks(&lines), (true, true));
        assert_eq!(parse("\n \n"), []);
    }

    #[test]
    fn chords_past_the_end_are_kept() {
        assert_eq!(parse("Em       C\nраз"), [row("[Em]раз      [C]")]);
    }

    #[test]
    fn chords_are_arranged_in_a_circle() {
        let text = "раз два три четыре\nпять шесть семь восемь\n\nля ля\nля";
        let expected = "[Em]раз два [C]три четыре\n[G]пять шесть [D/F#]семь восемь\n\n\
                        [Em]ля [C]ля\n[G]ля [D/F#]";
        assert_eq!(arranged(text, &[]), expected);
        assert_eq!(arranged(expected, &[]), expected, "второй раз не меняет");
        assert_eq!(bare(expected).trim_end(), text);
        // Поставленное человеком не трогаем и продолжаем после него
        assert_eq!(
            arranged("[Em]раз [C]два\nтри четыре", &[]),
            "[Em]раз [C]два\n[G]три [D/F#]четыре"
        );
    }

    /// В куплете 16 тактов, в припеве 8: сколько строк, столько аккордов на каждую и выходит.
    #[test]
    fn the_chords_fill_the_section() {
        let song = Song::built_in().unwrap();
        let line = "раз два три четыре пять\n";
        for (title, rows, each) in [
            ("[Куплет 1]", 4, 4),
            ("[Verse 1]", 8, 2),
            ("Приспів:", 4, 2),
            ("[Припев]", 8, 1),
            ("[Припев]", 2, 4),
        ] {
            let text = format!("{title}\n{}", line.repeat(rows));
            let lines = parse(&arranged(&text, song.sections()));
            let chords = lines.iter().filter_map(|line| match line {
                Line::Row(pieces) => Some(pieces.iter().filter(|p| p.chord.is_some()).count()),
                _ => None,
            });
            assert_eq!(chords.collect::<Vec<_>>(), vec![each; rows], "{title}");
        }
        // Поровну не делится: лишние такты достаются первым строкам
        assert_eq!(share(16, 6), [4, 4, 2, 2, 2, 2]);
        assert_eq!(share(8, 6), [2, 2, 1, 1, 1, 1]);
        assert!(share(8, 0).is_empty());
        // В брейке свой круг
        let brake = arranged("[Break]\nраз два\nтри четыре", song.sections());
        assert!(brake.contains("[Em]") && !brake.contains("[G]"), "{brake}");
    }

    #[test]
    fn short_lines_keep_all_their_chords() {
        assert_eq!(columns("ля", 4), [0, 3, 8, 13]);
        assert_eq!(columns("раз два три", 2), [0, 4]);
        assert_eq!(
            with_chords("ля", &[(0, "Em"), (3, "C"), (8, "G")]),
            "[Em]ля [C]     [G]"
        );
    }

    /// Что бы ни вставили, программа не падает и слов не теряет.
    #[test]
    fn strange_text_is_survived() {
        for text in [
            "[",
            "]",
            "[]",
            "[Em",
            "Em]",
            "[[Em]]",
            "\t\tEm\n\u{301}я",
            "🎸 [C]🎸",
            ":",
            "|",
        ] {
            let lines = parse(text);
            let _ = (arranged(text, &[]), bare(text), marks(&lines));
        }
        assert_eq!(pieces("[Em"), [pair("", "[Em")]);
        assert_eq!(pieces("🎸 [C]🎸"), [pair("", "🎸 "), pair("C", "🎸")]);
    }
}
