//! The composer's text keeps a picked room or thread as its plain link (what the chat draws as its app link chip and
//! what an agent reads), but the field shows it as that chip (the web's composer/fieldTokens.ts). The field edits a
//! "view" of the text where each link is a short token (no-break spaces where the chip's mark goes, then its name
//! with no-break spaces, so it never wraps), and the composer draws the chip over it. These map the text, the caret
//! and edits between the two. Positions are char indices.

use crate::md::Chip;
use std::collections::HashMap;

/// Where the chip's mark goes: the 16 px mark and its gap, as no-break spaces (~4 px each at 15 px).
pub const TOKEN_MARK: &str = "\u{a0}\u{a0}\u{a0}\u{a0}\u{a0}";

/// A link in the stored text that the field draws as a chip.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldLink {
    pub start: usize,
    pub end: usize,
    pub label: String,
    pub chip: Chip,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    /// Where the link is in the stored text.
    pub start: usize,
    pub end: usize,
    /// Where the token is in the view.
    pub from: usize,
    pub to: usize,
    /// The token's text in the view, and the link it stands for.
    pub text: String,
    pub url: String,
    pub chip: Chip,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FieldView {
    pub text: String,
    pub tokens: Vec<Token>,
}

pub fn token_text(label: &str) -> String {
    format!("{TOKEN_MARK}{}", label.split_whitespace().collect::<Vec<_>>().join("\u{a0}"))
}

fn n(s: &str) -> usize {
    s.chars().count()
}

/// The view of `text` with `links` (sorted, not overlapping) drawn as tokens.
pub fn field_view(text: &str, links: &[FieldLink]) -> FieldView {
    let t: Vec<char> = text.chars().collect();
    let (mut out, mut at, mut tokens) = (String::new(), 0, vec![]);
    for l in links {
        if l.start < at || l.end > t.len() || l.end <= l.start {
            continue;
        }
        out.extend(&t[at..l.start]);
        let token = token_text(&l.label);
        let from = n(&out);
        tokens.push(Token { start: l.start, end: l.end, from, to: from + n(&token), text: token.clone(), url: t[l.start..l.end].iter().collect(), chip: l.chip.clone() });
        out.push_str(&token);
        at = l.end;
    }
    out.extend(&t[at..]);
    FieldView { text: out, tokens }
}

/// A caret in the stored text, in the view (inside a link: after its token).
pub fn to_view(view: &FieldView, at: usize) -> usize {
    let mut shift: isize = 0;
    for t in &view.tokens {
        if at < t.start {
            break;
        }
        if at < t.end {
            return t.to;
        }
        shift += (t.to - t.from) as isize - (t.end - t.start) as isize;
    }
    (at as isize + shift).max(0) as usize
}

/// A caret in the view, in the stored text (inside a token: after its link).
pub fn to_stored(view: &FieldView, at: usize) -> usize {
    let mut shift: isize = 0;
    for t in &view.tokens {
        if at <= t.from {
            break;
        }
        if at < t.to {
            return t.end;
        }
        shift += (t.end - t.start) as isize - (t.to - t.from) as isize;
    }
    (at as isize + shift).max(0) as usize
}

/// The token a view caret sits strictly inside.
pub fn token_inside(view: &FieldView, at: usize) -> Option<&Token> {
    view.tokens.iter().find(|t| at > t.from && at < t.to)
}

/// A view selection widened so it never cuts a token: the caret can't go inside one. `back`: moving left.
pub fn snap(view: &FieldView, start: usize, end: usize, back: bool) -> (usize, usize) {
    if start == end {
        return match token_inside(view, start) {
            Some(t) => {
                let e = if back { t.from } else { t.to };
                (e, e)
            }
            None => (start, end),
        };
    }
    let (a, b) = (start.min(end), start.max(end));
    (token_inside(view, a).map_or(a, |t| t.from), token_inside(view, b).map_or(b, |t| t.to))
}

/// What a key does on a collapsed caret next to a token: Backspace/Delete select the whole token (the field's own
/// delete then removes it, and undo brings it back), ←/→ jump over it.
#[derive(Debug, PartialEq)]
pub enum TokenKey {
    Select(usize, usize),
    Move(usize),
}

pub fn token_key(view: &FieldView, at: usize, key: egui::Key) -> Option<TokenKey> {
    let ending = view.tokens.iter().find(|t| t.to == at);
    let starting = view.tokens.iter().find(|t| t.from == at);
    match key {
        egui::Key::Backspace => ending.map(|t| TokenKey::Select(t.from, t.to)),
        egui::Key::Delete => starting.map(|t| TokenKey::Select(t.from, t.to)),
        egui::Key::ArrowLeft => ending.map(|t| TokenKey::Move(t.from)),
        egui::Key::ArrowRight => starting.map(|t| TokenKey::Move(t.to)),
        _ => None,
    }
}

/// The stored text for an edited view, and the edit's swaps to map a view caret (`map_caret`): every token the edit
/// didn't touch goes back to its own link; a token's text inside the edited span (undo puts a deleted one back) goes
/// back to the link it stood for, from this view or from `known` (token text → link).
pub fn from_view(view: &FieldView, edited: &str, known: &HashMap<String, String>) -> (String, Vec<(usize, usize, isize)>) {
    if view.tokens.is_empty() && known.is_empty() {
        return (edited.to_string(), vec![]);
    }
    let before: Vec<char> = view.text.chars().collect();
    let after: Vec<char> = edited.chars().collect();
    let max = before.len().min(after.len());
    let mut head = 0;
    while head < max && before[head] == after[head] {
        head += 1;
    }
    let mut tail = 0;
    while tail < max - head && before[before.len() - 1 - tail] == after[after.len() - 1 - tail] {
        tail += 1;
    }
    let delta = after.len() as isize - before.len() as isize;
    let (mut from, mut to) = (head, after.len() - tail);
    let mut found: Vec<(usize, usize, String)> = vec![];
    for t in &view.tokens {
        if t.to <= head {
            found.push((t.from, t.to, t.url.clone()));
        } else if t.from >= before.len() - tail {
            found.push(((t.from as isize + delta) as usize, (t.to as isize + delta) as usize, t.url.clone()));
        } else {
            // cut by the edit, or around it: look for it again in the edited span
            from = from.min(t.from);
            to = to.max(after.len().min((t.to as isize + delta).max(0) as usize));
        }
    }
    let mut urls: Vec<(String, String)> = vec![];
    for t in &view.tokens {
        if !urls.iter().any(|(k, _)| *k == t.text) {
            urls.push((t.text.clone(), t.url.clone()));
        }
    }
    for (k, v) in known {
        if !urls.iter().any(|(x, _)| x == k) {
            urls.push((k.clone(), v.clone()));
        }
    }
    if !urls.is_empty() && to > from {
        urls.sort_by_key(|(k, _)| std::cmp::Reverse(n(k)));
        let mut i = from;
        while i < to {
            let hit = urls.iter().find(|(k, _)| {
                let k: Vec<char> = k.chars().collect();
                i + k.len() <= to && after[i..i + k.len()] == k[..]
            });
            match hit {
                Some((k, url)) => {
                    let len = n(k);
                    found.push((i, i + len, url.clone()));
                    i += len;
                }
                None => i += 1,
            }
        }
    }
    found.sort_by_key(|f| f.0);
    let (mut text, mut at, mut shift, mut swaps) = (String::new(), 0, 0isize, vec![]);
    for (f, t, url) in found {
        if f < at {
            continue;
        }
        text.extend(&after[at..f]);
        text.push_str(&url);
        shift += n(&url) as isize - (t - f) as isize;
        swaps.push((f, t, shift));
        at = t;
    }
    text.extend(&after[at..]);
    (text, swaps)
}

/// A view caret of the edited text, in the stored text `from_view` made.
pub fn map_caret(swaps: &[(usize, usize, isize)], caret: usize) -> usize {
    let mut moved = 0;
    for &(from, to, shift) in swaps {
        if caret <= from {
            break;
        }
        if caret < to {
            return (to as isize + shift) as usize;
        }
        moved = shift;
    }
    (caret as isize + moved).max(0) as usize
}

/// The stored text of a view range (a copy keeps the links).
pub fn stored_slice(view: &FieldView, stored: &str, start: usize, end: usize) -> String {
    let (a, b) = (to_stored(view, start.min(end)), to_stored(view, start.max(end)));
    stored.chars().skip(a).take(b.saturating_sub(a)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> (String, FieldView) {
        let stored = "ver https://o.test/b/r2 agora".to_string();
        let link = FieldLink { start: 4, end: 23, label: "Sala Dois".into(), chip: Chip::Room { id: "r2".into(), title: "Sala Dois".into(), icon: None } };
        let v = field_view(&stored, &[link]);
        (stored, v)
    }

    #[test]
    fn a_link_shows_as_its_token() {
        let (_, v) = view();
        let token = token_text("Sala Dois");
        assert_eq!(v.text, format!("ver {token} agora"));
        let t = &v.tokens[0];
        assert_eq!((t.from, t.to, t.url.as_str()), (4, 4 + n(&token), "https://o.test/b/r2"));
        assert_eq!(to_view(&v, 2), 2);
        assert_eq!(to_view(&v, 10), t.to, "inside the link: after the token");
        assert_eq!(to_view(&v, 24), t.to + 1);
        assert_eq!(to_stored(&v, t.to + 1), 24);
        assert_eq!(to_stored(&v, t.from + 2), 23);
        assert_eq!(snap(&v, t.from + 1, t.from + 1, true), (t.from, t.from));
        assert_eq!(snap(&v, 1, t.from + 1, false), (1, t.to));
    }

    #[test]
    fn edits_keep_the_links() {
        let (stored, v) = view();
        let t = v.tokens[0].clone();
        // typing before and after the token
        let edited = format!("oi {}!", v.text);
        let (text, swaps) = from_view(&v, &edited, &HashMap::new());
        assert_eq!(text, format!("oi {stored}!"));
        assert_eq!(map_caret(&swaps, t.to + 3), 23 + 3);
        // the token deleted whole (Backspace after selecting it)
        let cut: String = v.text.chars().take(t.from).chain(v.text.chars().skip(t.to)).collect();
        assert_eq!(from_view(&v, &cut, &HashMap::new()).0, "ver  agora");
        // undo brings the token's text back: its link again
        let back = field_view("ver  agora", &[]);
        let known = HashMap::from([(t.text.clone(), t.url.clone())]);
        assert_eq!(from_view(&back, &v.text, &known).0, stored);
        // a copy keeps the link
        assert_eq!(stored_slice(&v, &stored, 0, t.to), "ver https://o.test/b/r2");
    }

    #[test]
    fn keys_next_to_a_token() {
        let (_, v) = view();
        let t = &v.tokens[0];
        assert_eq!(token_key(&v, t.to, egui::Key::Backspace), Some(TokenKey::Select(t.from, t.to)));
        assert_eq!(token_key(&v, t.from, egui::Key::Delete), Some(TokenKey::Select(t.from, t.to)));
        assert_eq!(token_key(&v, t.to, egui::Key::ArrowLeft), Some(TokenKey::Move(t.from)));
        assert_eq!(token_key(&v, t.from, egui::Key::ArrowRight), Some(TokenKey::Move(t.to)));
        assert_eq!(token_key(&v, 1, egui::Key::Backspace), None);
    }
}
