//! The doc editor's text (web DocumentPanel.svelte's CodeMirror: `minimalSetup` + `markdown()`): monospace with the
//! Markdown as you write it. The marks are dimmed, headings bold and underlined, **strong** bold, _emphasis_
//! slanted, ~~struck~~, links underlined with their address in its own colour; a ``` block's inside stays plain.
//! Inline marks are the composer's (`md::field_marks`), one line at a time.

use crate::md::{self, FieldMark};
use crate::theme::Palette;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, Galley, Rect, Stroke, pos2};
use std::ops::Range;

/// The app's text size (Rafael's rule, AGENTS.md "Type size"; the web's editor is 15) at the web's line height.
pub const SIZE: f32 = crate::ds::BODY;
pub const LINE: f32 = 21.0;

/// How a piece of the text is drawn (CodeMirror's defaultHighlightStyle).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// The marks themselves: `#`, `**`, `>`, `-`, `[`, `](`, ```` ``` ````.
    pub mark: bool,
    /// A link's address, a ``` block's language, a `---` line.
    pub url: bool,
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub strike: bool,
}

/// The marks at a line's start: `# ` to `###### ` (the line is a heading), `> `, `- `, `* `, `+ `, `1. `.
/// Returns how many bytes they take, after the indent, and whether the line is a heading.
fn lead(line: &str) -> Option<(usize, bool)> {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && matches!(line.as_bytes().get(hashes), None | Some(b' ')) {
        return Some((hashes, true));
    }
    if line.starts_with('>') {
        return Some((1, false));
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let n = if (1..=9).contains(&digits) && matches!(line.as_bytes().get(digits), Some(b'.' | b')')) { digits + 1 } else { usize::from(line.starts_with(['-', '*', '+'])) };
    (n > 0 && line.as_bytes().get(n) == Some(&b' ')).then_some((n, false))
}

/// `---`, `***`, `___`: three or more of one, spaces between them or not.
fn rule(line: &str) -> bool {
    let mut c = line.chars().filter(|c| !c.is_whitespace());
    let Some(first) = c.next().filter(|c| "-*_".contains(*c)) else { return false };
    let rest: Vec<char> = c.collect();
    rest.len() >= 2 && rest.iter().all(|c| *c == first)
}

/// One line's pieces, in order and covering all of it.
fn line_looks(line: &str) -> Vec<(Range<usize>, Look)> {
    if rule(line) {
        return vec![(0..line.len(), Look { url: true, ..Default::default() })];
    }
    let mut all: Vec<(Range<usize>, Look)> = vec![];
    let mut base = Look::default();
    let mut at = line.len() - line.trim_start().len();
    // a list inside a quote, a heading inside a list: their marks one after the other
    while let Some((n, heading)) = lead(&line[at..]) {
        all.push((at..at + n, Look { mark: true, ..Default::default() }));
        at += n;
        if heading {
            (base.bold, base.under) = (true, true);
            break;
        }
        at += line[at..].len() - line[at..].trim_start().len();
    }
    let rest = &line[at..];
    for (r, m) in if rest.starts_with("```") { vec![] } else { md::field_marks(rest) } {
        let r = r.start + at..r.end + at;
        let mut l = Look::default();
        match m {
            FieldMark::Marker => {
                l.mark = true;
                // `](address)`: the address apart from its marks
                if line[r.clone()].starts_with("](") {
                    all.push((r.start + 2..r.end - 1, Look { url: true, ..l }));
                    l.under = true;
                }
                l.under |= &line[r.clone()] == "[";
            }
            FieldMark::Bold | FieldMark::Underline => l.bold = true, // `__x__` is strong in Markdown
            FieldMark::Italic => l.italic = true,
            FieldMark::Strike => l.strike = true,
            FieldMark::Link => l.under = true,
            FieldMark::Code | FieldMark::Quote => continue,
        }
        all.push((r, l));
    }
    let mut cuts: Vec<usize> = all.iter().flat_map(|(r, _)| [r.start, r.end]).chain([0, line.len()]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let piece = |a: usize, b: usize| {
        let on = all.iter().filter(|(r, _)| r.start <= a && b <= r.end);
        let mut l = on.fold(base, |l, (_, x)| Look {
            mark: l.mark | x.mark,
            url: l.url | x.url,
            bold: l.bold | x.bold,
            italic: l.italic | x.italic,
            under: l.under | x.under,
            strike: l.strike | x.strike,
        });
        l.mark &= !l.url;
        (a..b, l)
    };
    cuts.windows(2).map(|w| piece(w[0], w[1])).collect()
}

/// The whole text's pieces, in order and covering all of it (the line breaks too).
pub fn looks(text: &str) -> Vec<(Range<usize>, Look)> {
    let mut out: Vec<(Range<usize>, Look)> = vec![];
    let (mut at, mut fence) = (0, false);
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches('\n');
        let ticks = body.trim_start().starts_with("```");
        if ticks {
            let lang = body.len() - body.trim_start().trim_start_matches('`').len();
            out.push((at..at + lang, Look { mark: true, ..Default::default() }));
            out.push((at + lang..at + body.len(), Look { url: true, ..Default::default() }));
            fence = !fence;
        } else if fence {
            out.push((at..at + body.len(), Look::default()));
        } else {
            out.extend(line_looks(body).into_iter().map(|(r, l)| (r.start + at..r.end + at, l)));
        }
        out.push((at + body.len()..at + line.len(), Look::default()));
        at += line.len();
    }
    out.retain(|(r, _)| !r.is_empty());
    out
}

/// A piece's colour. The web's two (#404740, #221199) don't read on its dark background: there, the theme's own.
fn ink(l: Look, dark: bool, p: &Palette) -> Color32 {
    match (l.url, l.mark) {
        (true, _) => if dark { p.link } else { Color32::from_rgb(0x22, 0x11, 0x99) },
        (_, true) => if dark { p.muted_fg } else { Color32::from_rgb(0x40, 0x47, 0x40) },
        _ => p.foreground,
    }
}

/// The underlines of `text` laid out as `g`, 2 under the baseline where a browser draws them (egui's own go at the
/// row's bottom, 5 px lower at this line height). Relative to the galley.
pub fn underlines(text: &str, g: &Galley, dark: bool, p: &Palette) -> Vec<(Rect, Color32)> {
    let mut looks = looks(text).into_iter().flat_map(|(r, l)| text[r].chars().map(move |_| l));
    let mut out: Vec<(Rect, Color32)> = vec![];
    for row in &g.rows {
        let mut open = false;
        for c in &row.row.glyphs {
            let l = looks.next().unwrap_or_default();
            if l.under {
                let (x, y, color) = (row.pos.x + c.pos.x, row.pos.y + c.pos.y + 2.0, ink(l, dark, p));
                match out.last_mut().filter(|(_, was)| open && *was == color) {
                    Some((r, _)) => r.max.x = x + c.advance_width,
                    None => out.push((Rect::from_min_max(pos2(x, y), pos2(x + c.advance_width, y + 1.0)), color)),
                }
            }
            open = l.under;
        }
        if row.ends_with_newline {
            looks.next();
        }
    }
    out
}

/// The text laid out for the editor. `bold_only`: just the bold pieces, the others clear. Drawn a hair to the right
/// over the first one it thickens them, as a browser does for a monospace face with no bold of its own.
pub fn job(text: &str, wrap: f32, dark: bool, bold_only: bool, p: &Palette) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap;
    for (r, l) in looks(text) {
        let color = if bold_only && !l.bold { Color32::TRANSPARENT } else { ink(l, dark, p) };
        let strikethrough = if l.strike && !bold_only { Stroke::new(1.0, color) } else { Stroke::NONE };
        let f = TextFormat { font_id: FontId::monospace(SIZE), line_height: Some(LINE), color, italics: l.italic, strikethrough, ..Default::default() };
        job.append(&text[r], 0.0, f);
    }
    if job.sections.is_empty() {
        job.append("", 0.0, TextFormat { font_id: FontId::monospace(SIZE), line_height: Some(LINE), color: p.foreground, ..Default::default() });
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each piece that is not plain, with its letters: m(ark) u(rl) b(old) i(talic) _(underlined) s(truck).
    fn read(text: &str) -> Vec<(&str, String)> {
        let name = |l: &Look| [(l.mark, 'm'), (l.url, 'u'), (l.bold, 'b'), (l.italic, 'i'), (l.under, '_'), (l.strike, 's')].iter().filter(|x| x.0).map(|x| x.1).collect::<String>();
        looks(text).iter().map(|(r, l)| (&text[r.clone()], name(l))).filter(|(_, n)| !n.is_empty()).collect()
    }

    fn is(text: &str, want: &[(&str, &str)]) {
        assert_eq!(read(text), want.iter().map(|(a, b)| (*a, b.to_string())).collect::<Vec<_>>(), "{text}");
    }

    #[test]
    fn markdown_is_drawn_as_the_webs_editor_draws_it() {
        is("# Projeto", &[("#", "mb_"), (" Projeto", "b_")]);
        is("#projeto e ####### sete", &[]);
        is("**Objetivo:** lançar", &[("**", "m"), ("Objetivo:", "b"), ("**", "m")]);
        is("- [Doc](https://example.com) fim", &[("-", "m"), ("[", "m_"), ("Doc", "_"), ("](", "m_"), ("https://example.com", "u_"), (")", "m_")]);
        is("> 1. _oi_ ~~não~~", &[(">", "m"), ("1.", "m"), ("_", "m"), ("oi", "i"), ("_", "m"), ("~~", "m"), ("não", "s"), ("~~", "m")]);
        is("---", &[("---", "u")]);
        is("| Fase | Dono |\n|---|---|", &[]);
    }

    #[test]
    fn a_code_block_stays_plain_inside() {
        is("```ts\n# não é título\n**nem isto**\n```\n# é", &[("```", "m"), ("ts", "u"), ("```", "m"), ("#", "mb_"), (" é", "b_")]);
    }

    #[test]
    fn an_underline_follows_its_words_over_a_wrapped_line() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let text = "a\n# um dois";
        let mut lines = vec![];
        let mut rows = vec![];
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let g = ui.painter().layout_job(job(text, 50.0, false, false, &crate::theme::LIGHT));
            rows = g.rows.iter().map(|r| r.row.text()).collect();
            lines = underlines(text, &g, false, &crate::theme::LIGHT);
        });
        out.textures_delta.clear();
        assert_eq!(rows, ["a", "# um ", "dois"]);
        // the mark in its colour, the words in theirs, the second row's again from its left
        assert_eq!(lines.iter().map(|(r, _)| (r.left() / (SIZE * 0.6)).round()).collect::<Vec<_>>(), [0.0, 1.0, 0.0]);
        assert!(lines[2].0.top() - lines[1].0.top() == LINE && lines[0].0.top() > LINE, "{lines:?}");
    }

    #[test]
    fn every_byte_is_laid_out_once() {
        for t in ["", "a", "é\n\n# ç **ã** [x](https://a.b)\n```\n", "**a _b_ c**\n\n> - x\n", "\n\n"] {
            let all = looks(t);
            assert_eq!(all.iter().map(|(r, _)| &t[r.clone()]).collect::<String>(), t);
            assert_eq!(job(t, 300.0, false, false, &crate::theme::LIGHT).text, t);
        }
    }
}
