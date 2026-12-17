//! Keyboard shortcuts that write Markdown in the composer (the web's composer/markdownShortcuts.ts): ⌘B bold, ⌘I
//! italic, ⌘U underline, ⌘E code, ⌘⇧X strikethrough, ⌘⇧E code block, ⌘⇧9 quote and ⌘⇧K link (Ctrl off a Mac). A second
//! press removes the marks. A URL pasted over selected text makes a link. A person's message renders them (md.rs).
//! Positions are char indices (egui's cursor), where the web's are UTF-16 units.

use egui::{Key, Modifiers};

/// One replacement in the text (chars `from..to` become `insert`), and the selection after it.
#[derive(Debug, PartialEq)]
pub struct MarkEdit {
    pub from: usize,
    pub to: usize,
    pub insert: String,
    pub selection: (usize, usize),
}

/// What a key press asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shortcut {
    Mark(&'static str),
    CodeBlock,
    Quote,
    Link,
}

fn slice(t: &[char], a: usize, b: usize) -> String {
    t[a.min(t.len())..b.min(t.len())].iter().collect()
}

/// Puts `mark` around `[start, end)`, or removes it when it is already there (inside or just outside the selection).
/// Spaces at the ends of the selection stay outside: Markdown does not see `** word**` as bold.
pub fn toggle_mark(text: &str, start: usize, end: usize, mark: &str) -> MarkEdit {
    let t: Vec<char> = text.chars().collect();
    let (mut start, mut end) = (start.min(end), start.max(end).min(t.len()));
    if !slice(&t, start, end).trim().is_empty() {
        while t[start].is_whitespace() {
            start += 1;
        }
        while t[end - 1].is_whitespace() {
            end -= 1;
        }
    }
    let m: Vec<char> = mark.chars().collect();
    let size = m.len();
    let sel = &t[start..end];
    // `_` is not half of `__`: italic does not take one underscore off an underline
    let single = size == 1;
    if sel.len() >= size * 2 && sel.starts_with(&m) && sel.ends_with(&m) && !(single && (sel[1] == m[0] || sel[sel.len() - 2] == m[0])) {
        let inner: String = sel[size..sel.len() - size].iter().collect();
        let n = inner.chars().count();
        return MarkEdit { from: start, to: end, insert: inner, selection: (start, start + n) };
    }
    let at = |i: Option<usize>| i.and_then(|i| t.get(i)).copied();
    if start >= size
        && t[start - size..start] == m[..]
        && t.get(end..end + size).is_some_and(|s| s == &m[..])
        && !(single && (at(start.checked_sub(2)) == Some(m[0]) || at(Some(end + 1)) == Some(m[0])))
    {
        return MarkEdit { from: start - size, to: end + size, insert: sel.iter().collect(), selection: (start - size, end - size) };
    }
    MarkEdit { from: start, to: end, insert: format!("{mark}{}{mark}", sel.iter().collect::<String>()), selection: (start + size, end + size) }
}

/// The whole lines that `[start, end)` touches.
fn line_range(t: &[char], start: usize, end: usize) -> (usize, usize) {
    let (start, mut end) = (start.min(end), start.max(end).min(t.len()));
    // a selection that ends at the start of a line (a triple click) does not take that line
    if end > start && t[end - 1] == '\n' {
        end -= 1;
    }
    let from = t[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let to = t[end..].iter().position(|&c| c == '\n').map_or(t.len(), |i| end + i);
    (from, to)
}

/// A ``` line alone (the closing fence).
fn fence(line: &str) -> bool {
    line.strip_prefix("```").is_some_and(|r| r.trim().is_empty())
}

/// Puts a ``` line before and after the selected lines, or removes them when they are there.
pub fn toggle_code_block(text: &str, start: usize, end: usize) -> MarkEdit {
    let t: Vec<char> = text.chars().collect();
    let (from, to) = line_range(&t, start, end);
    let body = slice(&t, from, to);
    let lines: Vec<&str> = body.split('\n').collect();
    if lines.len() >= 2 && lines[0].starts_with("```") && fence(lines[lines.len() - 1]) {
        let inner = lines[1..lines.len() - 1].join("\n");
        let n = inner.chars().count();
        return MarkEdit { from, to, insert: inner, selection: (from, from + n) };
    }
    // the lines just around the selection are the fences: remove them
    if from > 0 && to < t.len() {
        let before = t[..from - 1].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let after_end = t[to + 1..].iter().position(|&c| c == '\n').map_or(t.len(), |i| to + 1 + i);
        let (above, below) = (slice(&t, before, from - 1), slice(&t, to + 1, after_end));
        // and they are one block's: an even number of fence lines before the one above (not the end of one block
        // and the start of the next)
        let fences_before = slice(&t, 0, before).split('\n').filter(|l| l.starts_with("```")).count();
        if above.starts_with("```") && fence(&below) && fences_before % 2 == 0 {
            let n = to - from;
            return MarkEdit { from: before, to: after_end, insert: body, selection: (before, before + n) };
        }
    }
    let n = body.chars().count();
    MarkEdit { from, to, insert: format!("```\n{body}\n```"), selection: (from + 4, from + 4 + n) }
}

/// `> ` or a lone `>` at a line's start.
fn quoted(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('>')?;
    if rest.is_empty() {
        Some(rest)
    } else {
        rest.strip_prefix(' ')
    }
}

/// Puts `> ` at the start of each selected line, or removes it when every line that has text has it.
pub fn toggle_quote(text: &str, start: usize, end: usize) -> MarkEdit {
    let t: Vec<char> = text.chars().collect();
    let (from, to) = line_range(&t, start, end);
    let body = slice(&t, from, to);
    let lines: Vec<&str> = body.split('\n').collect();
    let remove = lines.iter().any(|l| !l.trim().is_empty()) && lines.iter().all(|l| l.trim().is_empty() || quoted(l).is_some());
    let insert = lines
        .iter()
        .map(|l| match (remove, l.is_empty()) {
            (true, _) => quoted(l).unwrap_or(l).to_string(),
            (false, true) => ">".to_string(),
            (false, false) => format!("> {l}"),
        })
        .collect::<Vec<_>>()
        .join("\n");
    let n = insert.chars().count();
    MarkEdit { from, to, insert, selection: (from, from + n) }
}

/// `^https?://[^\s()]+$`
fn full_url(s: &str) -> bool {
    let rest = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty() && !r.chars().any(|c| c.is_whitespace() || c == '(' || c == ')'))
}

/// `^(?:[\p{L}\p{N}-]+\.)+[a-z]{2,}(?:[/?#][^\s()]*)?$` (case-insensitive)
fn bare_url(s: &str) -> bool {
    let cut = s.find(['/', '?', '#']).unwrap_or(s.len());
    let (host, rest) = s.split_at(cut);
    if rest.chars().any(|c| c.is_whitespace() || c == '(' || c == ')') {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    let (tld, names) = labels.split_last().expect("split gives one at least");
    names.len() >= 1
        && names.iter().all(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-'))
        && tld.len() >= 2
        && tld.chars().all(|c| c.is_ascii_alphabetic())
}

/// `value` as a URL a message renders (`https://…`), or None. A bare address (`www.decocms.com`, `decocms.com/x`) gets
/// `https://`. With `loose` false only `https://…` and `www.…` count: a pasted `file.ts` stays text.
pub fn as_url(value: &str, loose: bool) -> Option<String> {
    let url = value.trim();
    if full_url(url) {
        return Some(url.to_string());
    }
    if !bare_url(url) || (!loose && !url.to_lowercase().starts_with("www.")) {
        return None;
    }
    Some(format!("https://{url}"))
}

/// `[selected](url)` when `pasted` is one URL and the selection is text on one line. Else None: a normal paste.
pub fn link_edit(text: &str, start: usize, end: usize, pasted: &str) -> Option<MarkEdit> {
    let t: Vec<char> = text.chars().collect();
    let (start, end) = (start.min(end), start.max(end).min(t.len()));
    let url = as_url(pasted, false)?;
    let label = slice(&t, start, end);
    if label.trim().is_empty() || label.contains(['\n', '[', ']']) || as_url(&label, true).is_some() {
        return None;
    }
    let insert = format!("[{label}]({url})");
    let at = start + insert.chars().count();
    Some(MarkEdit { from: start, to: end, insert, selection: (at, at) })
}

/// `%xx` escapes decoded (decodeURIComponent); None when they are not UTF-8.
pub fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// `[\w.-]+`
fn gh_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// A short name for a link from the URL alone: a GitHub pull request is "org/repo #42", a page its last word-like path
/// part ("Stone migration (figma.com)"), else the host.
pub fn url_label(href: &str) -> String {
    let Some(rest) = href.strip_prefix("https://").or_else(|| href.strip_prefix("http://")) else { return href.to_string() };
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = rest[..host_end].to_lowercase();
    if host.is_empty() {
        return href.to_string();
    }
    let after = &rest[host_end..];
    let path = &after[..after.find(['?', '#']).unwrap_or(after.len())];
    if href.starts_with("https://") && host == "github.com" {
        let p = path.strip_suffix('/').unwrap_or(path);
        let parts: Vec<&str> = p.split('/').skip(1).collect();
        match parts.as_slice() {
            [org, repo] if gh_name(org) && gh_name(repo) => return format!("{org}/{repo}"),
            [org, repo, kind, n] if gh_name(org) && gh_name(repo) && !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') => match *kind {
                "commit" => return format!("{org}/{repo}@{}", n.chars().take(7).collect::<String>()),
                "pull" | "issues" => return format!("{org}/{repo} #{n}"),
                _ => {}
            },
            _ => {}
        }
    }
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    for part in path.split('/').filter(|p| !p.is_empty()).rev() {
        let mut word = percent_decode(part).unwrap_or_else(|| part.to_string());
        for ext in [".html", ".htm", ".php", ".aspx", ".asp", ".md"] {
            if word.to_lowercase().ends_with(ext) {
                word.truncate(word.len() - ext.len());
                break;
            }
        }
        // Notion and others end a title with an id: "Page-Title-1a2b3c…"
        if let Some(i) = word.rfind(['-', '_']) {
            let tail = &word[i + 1..];
            if tail.len() >= 12 && tail.chars().all(|c| c.is_ascii_hexdigit()) {
                word.truncate(i);
            }
        }
        let lower = word.to_lowercase();
        let generic = matches!(lower.as_str(), "edit" | "view" | "preview" | "index" | "home" | "share" | "embed" | "amp")
            || (1..=2).contains(&lower.len()) && lower.chars().all(|c| c.is_ascii_lowercase())
            || lower.len() == 5 && lower.as_bytes()[2] == b'-' && lower.chars().filter(|c| *c != '-').all(|c| c.is_ascii_lowercase());
        // an id: digits and letters with no separator ("1AbCdEf123", "f94aedb83899")
        let id = word.chars().any(|c| c.is_ascii_digit()) && !word.chars().any(|c| matches!(c, '-' | '_' | '+') || c.is_whitespace()) && word.chars().count() >= 6;
        if generic || id || !word.chars().any(char::is_alphabetic) {
            continue;
        }
        let mut text = String::new();
        let mut sep = false;
        for c in word.chars() {
            if matches!(c, '-' | '_' | '+') {
                sep = true;
                continue;
            }
            if sep && !text.is_empty() {
                text.push(' ');
            }
            sep = false;
            text.push(c);
        }
        let mut cs = text.chars();
        let Some(first) = cs.next() else { continue };
        return format!("{}{} ({host})", first.to_uppercase(), cs.as_str());
    }
    host
}

/// `^\[[^\]\n]+\]\((https?://[^\s()]+)\)$`: the URL.
fn markdown_link(s: &str) -> Option<&str> {
    let rest = s.strip_prefix('[')?;
    let close = rest.find(']')?;
    if close == 0 || rest[..close].contains('\n') {
        return None;
    }
    let url = rest[close + 1..].strip_prefix('(')?.strip_suffix(')')?;
    full_url(url).then_some(url)
}

/// ⌘⇧K: a selected URL becomes `[name](url)` with the name selected (type to change it); a selected text becomes
/// `[text]()` with the caret in the parentheses; a selected link goes back to its URL. None on several lines.
pub fn toggle_link(text: &str, start: usize, end: usize) -> Option<MarkEdit> {
    let t: Vec<char> = text.chars().collect();
    let (mut start, mut end) = (start.min(end), start.max(end).min(t.len()));
    if !slice(&t, start, end).trim().is_empty() {
        while t[start].is_whitespace() {
            start += 1;
        }
        while t[end - 1].is_whitespace() {
            end -= 1;
        }
    }
    let sel = slice(&t, start, end);
    if sel.contains('\n') {
        return None;
    }
    if let Some(url) = markdown_link(&sel) {
        let n = url.chars().count();
        return Some(MarkEdit { from: start, to: end, insert: url.to_string(), selection: (start, start + n) });
    }
    if let Some(url) = as_url(&sel, true) {
        let label = url_label(&url).replace(['[', ']'], "");
        let n = label.chars().count();
        return Some(MarkEdit { from: start, to: end, insert: format!("[{label}]({url})"), selection: (start + 1, start + 1 + n) });
    }
    if sel.contains(['[', ']']) {
        return None;
    }
    let n = sel.chars().count();
    let caret = if sel.is_empty() { start + 1 } else { start + n + 3 };
    Some(MarkEdit { from: start, to: end, insert: format!("[{sel}]()"), selection: (caret, caret) })
}

/// The edit a shortcut makes on `text` with `[start, end)` selected (None: nothing to do).
pub fn apply(shortcut: Shortcut, text: &str, start: usize, end: usize) -> Option<MarkEdit> {
    match shortcut {
        Shortcut::Mark(m) => Some(toggle_mark(text, start, end, m)),
        Shortcut::CodeBlock => Some(toggle_code_block(text, start, end)),
        Shortcut::Quote => Some(toggle_quote(text, start, end)),
        Shortcut::Link => toggle_link(text, start, end),
    }
}

/// The line over a selection in the composer (the web's shortcutHints): each shortcut's keys as this computer writes
/// them and its label (the pt key for `tr`).
pub fn hints() -> [(String, &'static str); 6] {
    let (m, s) = if cfg!(target_os = "macos") { ("⌘", "⇧") } else { ("Ctrl+", "Shift+") };
    [
        (format!("{m}B"), "Negrito"),
        (format!("{m}I"), "Itálico"),
        (format!("{m}U"), "Sublinhado"),
        (format!("{m}{s}X"), "Riscado"),
        (format!("{m}E"), "Código"),
        (format!("{m}{s}K"), "Link"),
    ]
}

/// The shortcut a key press asks for. On a Mac only ⌘ counts (Ctrl+B and Ctrl+E move the caret there); ⇧9 is the
/// physical key, as it writes "(" on most layouts.
pub fn shortcut_for(key: Key, physical: Option<Key>, m: Modifiers) -> Option<Shortcut> {
    let mac = cfg!(target_os = "macos");
    if m.alt || !(if mac { m.mac_cmd } else { m.ctrl }) || (mac && m.ctrl) || (!mac && m.mac_cmd) {
        return None;
    }
    if m.shift {
        return match key {
            Key::X => Some(Shortcut::Mark("~~")),
            Key::E => Some(Shortcut::CodeBlock),
            Key::K => Some(Shortcut::Link),
            _ if physical == Some(Key::Num9) || key == Key::Num9 => Some(Shortcut::Quote),
            _ => None,
        };
    }
    match key {
        Key::B => Some(Shortcut::Mark("**")),
        Key::I => Some(Shortcut::Mark("_")),
        Key::U => Some(Shortcut::Mark("__")),
        Key::E => Some(Shortcut::Mark("`")),
        _ => None,
    }
}

/// `text` with the edit made.
pub fn edited(text: &str, e: &MarkEdit) -> String {
    let t: Vec<char> = text.chars().collect();
    let mut out: String = t[..e.from].iter().collect();
    out.push_str(&e.insert);
    out.extend(&t[e.to.min(t.len())..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, sel: (usize, usize), f: impl Fn(&str, usize, usize) -> MarkEdit) -> (String, String) {
        let e = f(text, sel.0, sel.1);
        let out = edited(text, &e);
        let picked: String = out.chars().skip(e.selection.0).take(e.selection.1 - e.selection.0).collect();
        (out, picked)
    }

    #[test]
    fn every_hint_is_a_shortcut_the_field_takes() {
        let m = if cfg!(target_os = "macos") { Modifiers { mac_cmd: true, command: true, ..Default::default() } } else { Modifiers::CTRL | Modifiers::COMMAND };
        let want = [(Key::B, "Negrito"), (Key::I, "Itálico"), (Key::U, "Sublinhado"), (Key::X, "Riscado"), (Key::E, "Código"), (Key::K, "Link")];
        for ((keys, label), (key, name)) in hints().into_iter().zip(want) {
            assert_eq!(label, name);
            assert!(keys.ends_with(key.name()), "{keys}");
            let shift = keys.contains('⇧') || keys.contains("Shift");
            assert!(shortcut_for(key, None, if shift { m | Modifiers::SHIFT } else { m }).is_some(), "{keys}");
        }
    }

    #[test]
    fn marks_go_on_and_come_off() {
        let bold = |t: &str, a, b| toggle_mark(t, a, b, "**");
        assert_eq!(run("oi mundo", (3, 8), bold), ("oi **mundo**".into(), "mundo".into()));
        assert_eq!(run("oi **mundo**", (5, 10), bold), ("oi mundo".into(), "mundo".into()), "inside the marks");
        assert_eq!(run("oi **mundo**", (3, 12), bold), ("oi mundo".into(), "mundo".into()), "with the marks");
        assert_eq!(run("oi mundo ", (2, 9), bold).0, "oi **mundo** ", "spaces stay outside");
        assert_eq!(run("", (0, 0), bold), ("****".into(), "".into()));
        let em = |t: &str, a, b| toggle_mark(t, a, b, "_");
        assert_eq!(run("__a__", (2, 3), em).0, "___a___", "italic does not eat an underline");
        assert_eq!(run("ação", (0, 4), |t, a, b| toggle_mark(t, a, b, "~~")).0, "~~ação~~");
    }

    #[test]
    fn code_blocks_and_quotes_take_whole_lines() {
        assert_eq!(run("a\nbc\nd", (3, 4), toggle_code_block), ("a\n```\nbc\n```\nd".into(), "bc".into()));
        assert_eq!(run("a\n```\nbc\n```\nd", (6, 8), toggle_code_block), ("a\nbc\nd".into(), "bc".into()), "fences around");
        assert_eq!(run("```\nbc\n```", (0, 10), toggle_code_block), ("bc".into(), "bc".into()), "fences selected");
        assert_eq!(run("a\n\nb", (0, 4), toggle_quote).0, "> a\n>\n> b");
        assert_eq!(run("> a\n>\n> b", (0, 9), toggle_quote).0, "a\n\nb");
        assert_eq!(run("x\ny\n", (0, 2), toggle_quote).0, "> x\ny\n", "a triple click's newline is not the next line");
        let two = "```\na\n```\nmid\n```\nb\n```";
        assert_eq!(run(two, (10, 13), toggle_code_block).0, "```\na\n```\n```\nmid\n```\n```\nb\n```", "between two blocks: not merged");
        assert_eq!(run("", (0, 0), toggle_quote).0, ">", "a blank line gets its quote");
        assert_eq!(run("a\n\n", (2, 2), toggle_quote).0, "a\n>\n");
    }

    #[test]
    fn urls_make_links() {
        assert_eq!(as_url("decocms.com/x", true).as_deref(), Some("https://decocms.com/x"));
        assert_eq!(as_url("file.ts", false), None);
        assert_eq!(as_url("www.deco.chat", false).as_deref(), Some("https://www.deco.chat"));
        assert_eq!(as_url("https://a.test/x(1)", true), None);
        let e = link_edit("veja isto", 5, 9, "https://deco.chat").unwrap();
        assert_eq!((edited("veja isto", &e).as_str(), e.selection), ("veja [isto](https://deco.chat)", (30, 30)));
        assert!(link_edit("veja isto", 5, 9, "texto").is_none());
        assert!(link_edit("veja deco.chat", 5, 14, "https://x.test").is_none(), "a URL over a URL is a paste");
        assert!(link_edit("veja", 2, 2, "https://x.test").is_none(), "nothing selected");
    }

    #[test]
    fn link_labels_like_the_web() {
        assert_eq!(url_label("https://github.com/decocms/chat/pull/42"), "decocms/chat #42");
        assert_eq!(url_label("https://github.com/decocms/chat/commit/abcdef123456"), "decocms/chat@abcdef1");
        assert_eq!(url_label("https://github.com/decocms/chat"), "decocms/chat");
        assert_eq!(url_label("https://www.figma.com/design/AbC123xyz/Stone-migration?node-id=1"), "Stone migration (figma.com)");
        assert_eq!(url_label("https://www.notion.so/Page-Title-1a2b3c4d5e6f7a8b"), "Page Title (notion.so)");
        assert_eq!(url_label("https://docs.google.com/document/d/1AbCdEf123/edit"), "Document (docs.google.com)");
        assert_eq!(url_label("https://deco.chat/"), "deco.chat");
    }

    #[test]
    fn the_link_shortcut() {
        let e = toggle_link("ver deco.chat/b/1", 4, 17).unwrap();
        assert_eq!(edited("ver deco.chat/b/1", &e), "ver [deco.chat](https://deco.chat/b/1)");
        assert_eq!(e.selection, (5, 14), "the name is selected");
        let e = toggle_link("ver isto", 4, 8).unwrap();
        assert_eq!((edited("ver isto", &e).as_str(), e.selection), ("ver [isto]()", (11, 11)));
        let back = toggle_link("[isto](https://x.test)", 0, 22).unwrap();
        assert_eq!(back.insert, "https://x.test");
        assert!(toggle_link("a\nb", 0, 3).is_none());
        assert_eq!(toggle_link("", 0, 0).unwrap().selection, (1, 1));
    }

    #[test]
    fn keys_like_the_web() {
        let cmd = if cfg!(target_os = "macos") { Modifiers::MAC_CMD } else { Modifiers::CTRL };
        let cmd = Modifiers { command: true, ..cmd };
        assert_eq!(shortcut_for(Key::B, None, cmd), Some(Shortcut::Mark("**")));
        assert_eq!(shortcut_for(Key::E, None, cmd | Modifiers::SHIFT), Some(Shortcut::CodeBlock));
        assert_eq!(shortcut_for(Key::OpenBracket, Some(Key::Num9), cmd | Modifiers::SHIFT), Some(Shortcut::Quote));
        assert_eq!(shortcut_for(Key::B, None, cmd | Modifiers::ALT), None);
        assert_eq!(shortcut_for(Key::A, None, cmd), None);
    }
}
