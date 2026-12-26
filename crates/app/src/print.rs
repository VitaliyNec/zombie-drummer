//! Печать: одна страница HTML, которую открывает браузер и сразу предлагает напечатать.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

use zd_core::song::Song;

use crate::drawing::escaped;
use crate::guide::{self, GRIPS, STRUMMINGS};
use crate::lang::Lang;
use crate::sheet::{Line, Piece};
use crate::shell;
use crate::texts;

const STYLE: &str = "\
@page { size: A4; margin: 11mm 14mm }
* { box-sizing: border-box }
body { font: 11pt/1.35 'Segoe UI', sans-serif; color: #000; background: #fff; max-width: 182mm; margin: 0 auto }
h1 { font-size: 20pt; margin: 0 0 1mm }
h2 { font-size: 14pt; margin: 4mm 0 1.5mm }
h3 { font-size: 11pt; margin: 0 }
p { margin: 0 0 2mm }
svg { display: block } svg line { stroke-linecap: round }
svg text { font-family: 'Segoe UI', sans-serif; font-weight: 600; text-anchor: middle; dominant-baseline: central }
.grips { display: flex; justify-content: space-between; gap: 3mm }
.grips h3 { font-size: 15pt } .grips svg { width: 100%; height: auto; max-width: 36mm; margin: 1mm 0 }
.grips div { flex: 1; margin-bottom: 2mm; font-size: 9pt }
.strum { display: flex; gap: 6mm; align-items: center; margin-bottom: 2mm; break-inside: avoid }
.strum svg { width: 92mm; height: auto; flex: none }
.small { font-size: 9pt }
table { border-collapse: collapse; width: 100%; font-size: 10pt } td { padding: .6mm 3mm .6mm 0; vertical-align: top } td b { white-space: nowrap }
.form { columns: 2; column-gap: 10mm; break-inside: avoid }
.form div { display: grid; grid-template-columns: 26mm repeat(4, 1fr) 9mm; break-inside: avoid; line-height: 1.6 }
.form b { font-weight: 600 }
.words { break-before: page }
.columns { columns: 2; column-gap: 8mm; font-size: 10.5pt }
.columns h3 { margin: 3mm 0 1mm; break-after: avoid }
.row { break-inside: avoid; margin-bottom: 1mm }
.row span { display: inline-block; white-space: pre; vertical-align: bottom }
.row b { display: block; min-height: 1.2em; line-height: 1.2; padding-right: .5em }
.blank { height: 3mm }";

/// Вся справка на бумаге: схемы, бой, форма песни и текст человека, если он есть.
pub fn page(l: Lang, song: &Song, words: &[Line]) -> String {
    let code = l.pick("uk", "en");
    let mut out = format!(
        "<!DOCTYPE html>\n<html lang=\"{code}\"><head><meta charset=\"utf-8\">\
         <title>Zombie, The Cranberries</title><style>{STYLE}</style></head>\n\
         <body onload=\"print()\">\n<h1>Zombie, The Cranberries</h1>\n<p>{}</p>\n",
        texts::song_line(l)
    );
    // Запись в строку не бывает неудачной
    let _ = write_grips(&mut out, l);
    let _ = write_strumming(&mut out, l);
    let _ = write_form(&mut out, l, song);
    if !words.is_empty() {
        let _ = write_words(&mut out, l, words);
    }
    out.push_str("</body></html>\n");
    out
}

fn write_grips(out: &mut String, l: Lang) -> std::fmt::Result {
    write!(out, "<h2>{}</h2><div class=\"grips\">", texts::chords(l))?;
    for (grip, (full, strings)) in GRIPS.iter().zip(guide::grips(l)) {
        let svg = grip.drawing(l).svg();
        write!(
            out,
            "<div><h3>{}</h3>{full}{svg}<b>{strings}</b></div>",
            grip.name
        )?;
    }
    writeln!(
        out,
        "</div><p class=\"small\">{}. {}</p><table>",
        guide::fingers(l),
        guide::legend(l)
    )?;
    for (what, how) in guide::moves(l) {
        write!(out, "<tr><td><b>{what}</b></td><td>{how}</td></tr>")?;
    }
    writeln!(out, "</table>")
}

fn write_strumming(out: &mut String, l: Lang) -> std::fmt::Result {
    write!(out, "<h2>{}</h2>", texts::strumming(l))?;
    for (strumming, (name, about)) in STRUMMINGS.iter().zip(guide::strummings(l)) {
        let svg = strumming.drawing(l).svg();
        write!(
            out,
            "<div class=\"strum\">{svg}<div><h3>{name}</h3>{about}</div></div>"
        )?;
    }
    writeln!(out, "<p class=\"small\">{}</p>", guide::strumming_note(l))
}

fn write_form(out: &mut String, l: Lang, song: &Song) -> std::fmt::Result {
    write!(out, "<h2>{}</h2><div class=\"form\">", texts::form(l))?;
    for section in song.sections() {
        let name = escaped(&texts::section(l, &section.name));
        write!(out, "<div><span>{name}</span>")?;
        for chord in section.chords {
            write!(out, "<b>{}</b>", chord.name())?;
        }
        write!(out, "<span>× {}</span></div>", section.cycles.len())?;
    }
    writeln!(out, "</div>")
}

fn write_words(out: &mut String, l: Lang, words: &[Line]) -> std::fmt::Result {
    write!(
        out,
        "<section class=\"words\"><h2>{}</h2><div class=\"columns\">",
        texts::words(l)
    )?;
    for line in words {
        match line {
            Line::Title(name) => write!(out, "<h3>{}</h3>", escaped(name))?,
            Line::Blank => out.push_str("<div class=\"blank\"></div>"),
            Line::Row(pieces) => {
                out.push_str("<div class=\"row\">");
                let has_chords = pieces.iter().any(|p| p.chord.is_some());
                for Piece { chord, words } in pieces {
                    out.push_str("<span>");
                    if has_chords {
                        let chord = chord.as_deref().unwrap_or_default();
                        write!(out, "<b>{}</b>", escaped(chord))?;
                    }
                    write!(out, "{}</span>", escaped(words))?;
                }
                out.push_str("</div>");
            }
        }
    }
    writeln!(out, "</div></section>")
}

/// Пишет страницу и открывает её программой, которая в Windows назначена для HTML: это браузер.
pub fn open(path: &Path, page: &str) -> io::Result<()> {
    fs::write(path, page)?;
    shell::open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet;

    #[test]
    fn everything_is_on_the_paper() {
        let song = Song::built_in().unwrap();
        for l in Lang::ALL {
            let bare = page(l, &song, &[]);
            assert_eq!(bare.matches("<svg").count(), GRIPS.len() + STRUMMINGS.len());
            for section in song.sections() {
                assert!(bare.contains(&texts::section(l, &section.name)));
            }
            assert!(!bare.contains("class=\"words\""));
            let words = sheet::parse("[Em]раз <script>alert(1)</script> & [C]два");
            let full = page(l, &song, &words);
            assert!(full.contains("<span><b>Em</b>раз </span>"));
            assert!(full.contains("&lt;script&gt;") && full.contains("&amp; "));
            assert!(!full.contains("<script"));
            // Ничего не тянет из интернета
            assert!(!full.contains("http"));
            for tag in [
                "div", "span", "table", "tr", "td", "svg", "b", "h2", "h3", "text",
            ] {
                let opened = full.matches(&format!("<{tag}>")).count()
                    + full.matches(&format!("<{tag} ")).count();
                let closed = full.matches(&format!("</{tag}>")).count();
                assert_eq!(opened, closed, "{tag}");
            }
        }
    }
}
