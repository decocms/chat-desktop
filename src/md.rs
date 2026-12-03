//! Just enough Markdown for chat and docs: headings, lists, task boxes, code fences,
//! **bold**, `code`, [links](url). Raw HTML is shown as text, never interpreted.
// ponytail: line-based, no tables or nesting; swap for pulldown-cmark when docs need tables.

use crate::ds::{self, radius, weight};
use crate::theme::Palette;
use crate::ds::tooltip::DsTooltip;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, RichText, Ui};

/// The web's `font-semibold` (and `font-medium`): Inter 500, as the web redefines it (src/ds).
pub fn semibold(size: f32) -> FontId {
    ds::font(size, weight::SEMIBOLD)
}

/// The web's `font-bold`: Inter 600 (`**strong**`, the receipts' ✓ pill).
pub fn bold(size: f32) -> FontId {
    ds::font(size, weight::BOLD)
}

thread_local! {
    /// The open room's @handles a mention highlights (lowercase), and yours: set by main.rs before it draws messages.
    static KNOWN: std::cell::RefCell<(std::collections::HashSet<String>, String)> = Default::default();
    /// The open room's threads (id → title): `#e<id>` in a message links to them (rich-text/project.ts references).
    static EPICS: std::cell::RefCell<std::collections::HashMap<String, String>> = Default::default();
    /// Links laid out in the job being built: (byte range in its text, href), taken by `label`.
    static LINKS: std::cell::RefCell<Vec<(std::ops::Range<usize>, String)>> = Default::default();
    /// A link clicked this frame (`#e<id>`, a URL): main.rs takes it (`take_click`) and goes there.
    static CLICKED: std::cell::RefCell<Option<String>> = Default::default();
    /// This app's places a link can name (AppLinkChip): the origin, the open room, and your rooms (id → title, icon).
    static PLACES: std::cell::RefCell<(String, String, std::collections::HashMap<String, (String, Option<u64>)>)> = Default::default();
    /// A person's `__underline__` and `code` spans in the job being built (byte range, which), painted by `label`: egui
    /// puts an underline at the foot of a 24 px line and a background square on the whole row.
    static DECOR: std::cell::RefCell<Vec<(std::ops::Range<usize>, Decor)>> = Default::default();
    /// App link chips laid out in the job being built: (byte range in its text, what its mark is), taken by `label`.
    static CHIPS: std::cell::RefCell<Vec<(std::ops::Range<usize>, Chip)>> = Default::default();
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Decor {
    /// `underline decoration-1 underline-offset-2`, in the text's colour.
    Underline(Color32),
    /// `rounded-sm bg-muted px-1 py-0.5`.
    Code(Color32),
}

/// What an app link chip names, for its mark: a room (its RoomMark) or a thread (the message-circle icon).
#[derive(Clone, Debug, PartialEq)]
pub enum Chip {
    Room { id: String, title: String, icon: Option<u64> },
    Thread { title: String },
}

/// The app's origin, the open room and your rooms (id, title, icon version): links to them are chips.
pub fn set_places(origin: &str, here: &str, rooms: impl Iterator<Item = (String, String, Option<u64>)>) {
    PLACES.with(|pl| *pl.borrow_mut() = (origin.trim_end_matches('/').to_string(), here.to_string(), rooms.map(|(id, t, i)| (id, (t, i))).collect()));
}

/// Where an app link goes: `<origin>/b/<room>` or `…/b/<room>?t=<thread>` (the room, the thread or None).
pub fn app_target(href: &str) -> Option<(String, Option<String>)> {
    let origin = PLACES.with(|pl| pl.borrow().0.clone());
    let rest = href.strip_prefix(origin.as_str()).filter(|_| !origin.is_empty())?.strip_prefix("/b/")?;
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let room = path.trim_end_matches('/');
    if room.is_empty() || room.contains('/') || room.contains('#') {
        return None;
    }
    let thread = query.split('&').find_map(|kv| kv.strip_prefix("t=")).and_then(|t| crate::mdkeys::percent_decode(t.split('#').next().unwrap_or(t))).filter(|t| !t.is_empty());
    Some((room.to_string(), thread))
}

/// The chip a link draws, when its place is one known here (your room; a thread of the open room). Any other link
/// stays a link: the web asks the server for those (a message, a DM, "Sala privada").
fn app_chip(href: &str) -> Option<Chip> {
    let (room, thread) = app_target(href)?;
    PLACES.with(|pl| {
        let pl = pl.borrow();
        let (title, icon) = pl.2.get(&room)?.clone();
        match thread {
            None => Some(Chip::Room { id: room, title, icon }),
            Some(t) if room == pl.1 => EPICS.with(|e| e.borrow().get(&t).filter(|t| !t.trim().is_empty()).cloned()).map(|title| Chip::Thread { title }),
            Some(_) => None,
        }
    })
}

/// The app links in a composer's text that draw as chips (the web's ComposerForm `links`): char ranges, the chip's
/// words and its mark.
pub fn field_links(text: &str) -> Vec<crate::fieldview::FieldLink> {
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        if url_at(text, i) {
            let end = i + url_len(&text[i..]);
            if let Some(chip) = app_chip(&text[i..end]) {
                let (start, stop) = (text[..i].chars().count(), text[..end].chars().count());
                let label = match &chip {
                    Chip::Room { title, .. } | Chip::Thread { title } => title.clone(),
                };
                out.push(crate::fieldview::FieldLink { start, end: stop, label, chip });
            }
            i = end.max(i + 1);
            continue;
        }
        i += text[i..].chars().next().map_or(1, char::len_utf8);
    }
    out
}

/// The web's AppLinkChip in the text: `rounded-lg px-1.5 text-sm leading-6 bg-brand-purple/15 text-brand-purple-text`,
/// its mark (16 px) then gap-1.5 and the name. The room/thread mark and the rounded fill are painted by `label`
/// over room the job leaves for them (no-break spaces: the chip never wraps inside).
fn chip(job: &mut LayoutJob, chip: Chip, href: &str, fmt: &TextFormat, p: &Palette) {
    let mut f = fmt.clone();
    f.color = p.purple_text;
    f.font_id = FontId::proportional(14.0);
    let name = match &chip {
        Chip::Room { title, .. } | Chip::Thread { title } => title.split_whitespace().collect::<Vec<_>>().join("\u{a0}"),
    };
    let start = job.text.len();
    job.append(&format!("{CHIP_LEAD}{name}{CHIP_TAIL}"), 0.0, f);
    LINKS.with(|l| l.borrow_mut().push((start..job.text.len(), href.to_string())));
    CHIPS.with(|c| c.borrow_mut().push((start..job.text.len(), chip)));
}

/// px-1.5 + the 16 px mark + gap-1.5 before the name, px-1.5 after it, as no-break spaces (~4 px each at 14 px).
const CHIP_LEAD: &str = "\u{a0}\u{a0}\u{a0}\u{a0}\u{a0}\u{a0}\u{a0}";
const CHIP_TAIL: &str = "\u{a0}\u{a0}";

/// The open room's threads, for `#e<id>` links.
pub fn set_epics(epics: impl Iterator<Item = (String, String)>) {
    EPICS.with(|e| *e.borrow_mut() = epics.collect());
}

/// The link clicked in a message since the last call.
pub fn take_click() -> Option<String> {
    CLICKED.with(|c| c.borrow_mut().take())
}

/// `job` as a wrapped, selectable label whose links (`#e<id>`, URLs) take a click: the link under the pointer is found
/// by laying the job out again at the label's width (the label keeps its own galley) and testing the link's own glyphs,
/// so the empty end of a wrapped link's row is not the link. A URL under the pointer gets the web's hover underline
/// (rich-text/RichNodes.svelte: `no-underline decoration-dashed decoration-1 underline-offset-4 hover:underline`) on
/// every row it wraps over; egui has no dashed underline, so it is a dashed line 4 px under the baseline.
pub fn label(ui: &mut Ui, job: LayoutJob) -> egui::Response {
    let links = LINKS.with(|l| std::mem::take(&mut *l.borrow_mut()));
    let chips = CHIPS.with(|c| std::mem::take(&mut *c.borrow_mut()));
    let decor = DECOR.with(|d| std::mem::take(&mut *d.borrow_mut()));
    if links.is_empty() && decor.is_empty() {
        return ui.add(egui::Label::new(job).wrap());
    }
    let mut again = job.clone();
    let under = ui.painter().add(egui::Shape::Noop);
    let label = egui::Label::new(job).wrap();
    let r = ui.add(if links.is_empty() { label } else { label.sense(egui::Sense::click()) });
    let hover = r.hover_pos().filter(|_| !links.is_empty());
    if hover.is_none() && chips.is_empty() && decor.is_empty() {
        return r;
    }
    again.wrap.max_width = r.rect.width() + 0.5;
    let galley = ui.fonts_mut(|f| f.layout_job(again));
    // app link chips: the rounded fill under the text (/25 under the pointer), the mark in the room left for it
    let c = ds::colors(ui.ctx());
    let mut fills = vec![];
    for (range, chip) in &chips {
        let runs = link_runs(&galley, range.clone(), r.rect.min);
        let hot = hover.is_some_and(|a| runs.iter().any(|(rect, _)| rect.contains(a)));
        for (rect, _) in &runs {
            fills.push(egui::Shape::rect_filled(*rect, radius::LG, c.brand_purple.gamma_multiply(if hot { 0.25 } else { 0.15 })));
        }
        let Some((first, _)) = runs.first() else { continue };
        let mark = egui::Rect::from_min_size(egui::pos2(first.left() + 6.0, first.center().y - 8.0), egui::Vec2::splat(16.0));
        match chip {
            Chip::Room { id, title, icon } => {
                crate::avatar::paint_room(ui.ctx(), ui.painter(), mark, title, 4.0, icon.map(|v| (id.as_str(), v)));
            }
            Chip::Thread { .. } => crate::icons::paint(ui.painter(), mark, crate::icons::Icon::MessageCircle, 16.0, c.brand_purple_text.gamma_multiply(0.7)),
        }
    }
    for (range, d) in &decor {
        for (rect, baseline) in link_runs(&galley, range.clone(), r.rect.min) {
            match d {
                Decor::Underline(color) => {
                    let y = ui.painter().round_to_pixel_center(baseline + 3.0);
                    ui.painter().hline(rect.x_range(), y, egui::Stroke::new(1.0, *color));
                }
                // a 14 px line + py-0.5, on the text's baseline; px-1 each side
                Decor::Code(fill) => {
                    let bg = egui::Rect::from_min_max(egui::pos2(rect.left() - 4.0, baseline - 16.0), egui::pos2(rect.right() + 4.0, baseline + 6.0));
                    fills.insert(0, egui::Shape::rect_filled(bg, radius::SM, *fill));
                }
            }
        }
    }
    ui.painter().set(under, egui::Shape::Vec(fills));
    let Some(at) = hover else { return r };
    let hit = links.iter().find_map(|(range, href)| {
        let runs = link_runs(&galley, range.clone(), r.rect.min);
        runs.iter().any(|(rect, _)| rect.contains(at)).then_some((range, href, runs))
    });
    let Some((range, href, runs)) = hit else { return r };
    if !href.starts_with('#') && !chips.iter().any(|(c, _)| c == range) {
        let color = galley.job.sections.iter().find(|s| (s.byte_range.start.0..s.byte_range.end.0).contains(&range.start)).map_or(Color32::PLACEHOLDER, |s| s.format.color);
        for (rect, baseline) in &runs {
            let y = ui.painter().round_to_pixel_center(baseline + 4.5);
            ui.painter().extend(egui::Shape::dashed_line(&[egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)], egui::Stroke::new(1.0, color), 3.0, 3.0));
        }
    }
    // a thread's title, or where a URL really goes (`[deco.cx](https://elsewhere)` shows elsewhere)
    let title = EPICS.with(|e| href.strip_prefix("#e").and_then(|id| e.borrow().get(id).cloned())).filter(|t| !t.is_empty());
    let title = title.or_else(|| (!href.starts_with('#')).then(|| href.clone()));
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    let r = match title {
        Some(t) => r.ds_tooltip(t),
        None => r,
    };
    if r.clicked() {
        CLICKED.with(|c| *c.borrow_mut() = Some(href.clone()));
    }
    r
}

/// The screen rects of a link's text (`range`, bytes of the job's text), one per row it wraps over (the row's full
/// height, as an inline <a>'s line box), each with its baseline's y: the galley drawn at `origin`.
fn link_runs(galley: &egui::Galley, range: std::ops::Range<usize>, origin: egui::Pos2) -> Vec<(egui::Rect, f32)> {
    let mut runs = Vec::new();
    let mut chars = galley.job.text.char_indices().map(|(b, _)| b);
    for row in &galley.rows {
        let mut run: Option<(egui::Rect, f32)> = None;
        for g in &row.row.glyphs {
            let Some(byte) = chars.next() else { break };
            if !range.contains(&byte) {
                continue;
            }
            let min = origin + row.pos.to_vec2() + egui::vec2(g.pos.x, 0.0);
            let rect = egui::Rect::from_min_size(min, egui::vec2(g.advance_width, row.row.size.y));
            let baseline = origin.y + row.pos.y + g.pos.y;
            run = Some(run.map_or((rect, baseline), |(r, b)| (r.union(rect), b)));
        }
        if row.ends_with_newline {
            chars.next();
        }
        runs.extend(run);
    }
    runs
}

/// The room's members (`"email @handle"`, read_room's) and your email: whose @handles light up in messages.
pub fn set_mentions(members: &[String], me: &str) {
    let mut known = std::collections::HashSet::new();
    let mut mine = String::new();
    for m in members {
        let (email, handle) = m.split_once(' ').unwrap_or((m.as_str(), ""));
        let h = handle.trim_start_matches('@').to_lowercase();
        if h.is_empty() {
            continue;
        }
        if email.eq_ignore_ascii_case(me) {
            mine = h.clone();
        }
        known.insert(h);
    }
    KNOWN.with(|k| *k.borrow_mut() = (known, mine));
}

/// An agent's name (rich-text/project.ts agentMentionTarget's generic ones: claude, claude-2, codex…, and @vibe).
fn agent_name(h: &str) -> bool {
    let base = h.rsplit_once('-').filter(|(_, n)| n.parse::<u32>().is_ok()).map_or(h, |(b, _)| b);
    ["claude", "codex", "agy", "opencode", "gemini", "vibe", "ai"].contains(&base)
}

/// An in-room href a message may link to: `#e<8 hex>` (a thread), `#doc`, `#doc:<8 hex>` or `#app:…`; any other
/// `#…` (`[x](#example)`) is not a place and stays text.
fn room_ref(href: &str) -> bool {
    let id = |s: &str| s.len() == 8 && s.bytes().all(|b| b.is_ascii_hexdigit());
    href == "#doc" || href.strip_prefix("#e").is_some_and(id) || href.strip_prefix("#doc:").is_some_and(id) || href.starts_with("#app:")
}

/// `shown` in the link colour and clickable to `href` (`label` takes it). A URL has no underline until hovered (the
/// web's `text-link no-underline`, `label` draws the hover's); a `#e<id>` thread ref keeps its underline.
fn link(job: &mut LayoutJob, shown: &str, href: &str, fmt: &TextFormat, p: &Palette) {
    let mut f = fmt.clone();
    f.color = p.link;
    if href.starts_with('#') {
        f.underline = egui::Stroke::new(1.0, p.link);
    }
    let start = job.text.len();
    job.append(shown, 0.0, f);
    LINKS.with(|l| l.borrow_mut().push((start..job.text.len(), href.to_string())));
}

/// The length of the bare URL `s` starts with: up to a space, without the sentence's closing punctuation or a `)` it
/// did not open (`(ver https://x.test/a).` links `https://x.test/a`).
fn url_len(s: &str) -> usize {
    let mut u = &s[..s.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`')).unwrap_or(s.len())];
    // `(` minus `)`, counted once: linear even on a URL followed by thousands of `)`
    let mut open = u.matches('(').count() as isize - u.matches(')').count() as isize;
    loop {
        let t = u.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*']);
        let t = match t.strip_suffix(')') {
            Some(x) if open < 0 => {
                open += 1;
                x
            }
            _ => t,
        };
        if t.len() == u.len() {
            return u.len();
        }
        u = t;
    }
}

/// An http(s) URL starts at byte `i` of `s` (at a word's start: `nohttps://x` is not one).
fn url_at(s: &str, i: usize) -> bool {
    (i == 0 || !s.as_bytes()[i - 1].is_ascii_alphanumeric()) && (s[i..].starts_with("https://") || s[i..].starts_with("http://"))
}

/// A GFM `www.` autolink starts at byte `i` of `s` (marked, `gfm: true`, an agent's Markdown): `www.` and a domain
/// character, at a word's start.
fn www_at(s: &str, i: usize) -> bool {
    s[i..].starts_with("www.")
        && s[i + 4..].starts_with(|c: char| c.is_ascii_alphanumeric())
        && !s[..i].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '.' | '/' | '@' | '-' | '_'))
}

/// The first bare link in `s`: an http(s) URL, or with `www` a GFM `www.` one.
fn link_start(s: &str, www: bool) -> Option<usize> {
    s.match_indices(['h', 'w']).map(|(u, _)| u).find(|&u| url_at(s, u) || (www && www_at(s, u)))
}

/// The byte index of the `)` that closes `s`'s link target (`(`…`)` inside it nest: Wikipedia's `A_(b)`).
fn close_paren(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(i),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// `text` with its @mentions as the web's chips (rich-text/RichNodes.svelte: purple on a light purple, yours bolder):
/// `@handle` after the start, a space or `(`, when the handle is a member of the room or an agent's name. Bare
/// http(s) URLs and `#e<id>` thread refs are links; with `www` (an agent's Markdown) GFM's `www.` ones too, whose
/// href gets `http://` as marked gives it.
fn plain(job: &mut LayoutJob, text: &str, fmt: &TextFormat, p: &Palette, www: bool) {
    let mut at = 0;
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'h' && url_at(text, i) {
            let end = i + url_len(&text[i..]);
            if !text[i..end].trim_end_matches('/').ends_with(':') {
                job.append(&text[at..i], 0.0, fmt.clone());
                match app_chip(&text[i..end]) {
                    Some(c) => chip(job, c, &text[i..end], fmt, p),
                    None => link(job, &text[i..end], &text[i..end], fmt, p),
                }
                at = end;
                i = end;
                continue;
            }
        }
        if www && b[i] == b'w' && www_at(text, i) {
            let end = i + url_len(&text[i..]);
            job.append(&text[at..i], 0.0, fmt.clone());
            link(job, &text[i..end], &format!("http://{}", &text[i..end]), fmt, p);
            at = end;
            i = end;
            continue;
        }
        // `#e<8 hex>` of a thread of this room: a link (the web's epicReference: not after a word char, # & or /)
        if b[i] == b'#' && i + 10 <= b.len() && b[i + 1] == b'e' && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || matches!(b[i - 1], b'_' | b'#' | b'&' | b'/')))
            && b[i + 2..i + 10].iter().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
            && !(i + 10 < b.len() && (b[i + 10].is_ascii_alphanumeric() || matches!(b[i + 10], b'_' | b'-')))
            && EPICS.with(|e| e.borrow().contains_key(&text[i + 2..i + 10]))
        {
            job.append(&text[at..i], 0.0, fmt.clone());
            link(job, &text[i..i + 10], &text[i..i + 10], fmt, p);
            at = i + 10;
            i = at;
            continue;
        }
        if b[i] == b'@' && (i == 0 || matches!(b[i - 1], b' ' | b'\n' | b'\t' | b'(')) {
            let end = text[i + 1..].find(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '_' | '-'))).map_or(text.len(), |e| i + 1 + e);
            // a trailing dot ends the sentence, not the handle
            let end = text[..end].trim_end_matches('.').len().max(i + 1);
            let h = text[i + 1..end].to_lowercase();
            let (known, mine) = KNOWN.with(|k| { let k = k.borrow(); (k.0.contains(&h), !k.1.is_empty() && k.1 == h) });
            if !h.is_empty() && (known || agent_name(&h)) {
                job.append(&text[at..i], 0.0, fmt.clone());
                let mut f = fmt.clone();
                f.color = p.purple_text;
                f.background = p.purple_text.gamma_multiply(if mine { 0.25 } else { 0.12 });
                if mine {
                    f.font_id = semibold(fmt.font_id.size);
                }
                job.append(&text[i..end], 0.0, f);
                at = end;
                i = end;
                continue;
            }
        }
        i += text[i..].chars().next().map_or(1, char::len_utf8);
    }
    job.append(&text[at..], 0.0, fmt.clone());
}

/// A person's message (plain text, as the web's rich-text/project.ts `human`): 14 pt on 24 pt lines, mentions as
/// chips, http(s) URLs and `[label](https://…)` as links. A ``` block and a `code` span are never linked (their text as
/// typed).
pub fn person_text(text: &str, p: &Palette) -> LayoutJob {
    let mut job = LayoutJob::default();
    let fmt = TextFormat { font_id: FontId::proportional(14.0), color: p.foreground, line_height: Some(24.0), ..Default::default() };
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut n = 0;
    while n < lines.len() {
        // a ``` line opens a block up to the next ``` line; with no closing line the text stays as written
        let close = lines[n].starts_with("```").then(|| (n + 1..lines.len()).find(|&k| lines[k].trim_end().strip_prefix("```").is_some_and(|r| r.trim().is_empty()))).flatten();
        match close {
            Some(close) => {
                job.append(&lines[n..=close].concat(), 0.0, fmt.clone());
                n = close + 1;
            }
            None => {
                person_line(&mut job, lines[n], &fmt, p);
                n += 1;
            }
        }
    }
    job
}

/// A mark of a person's line that the web renders (shared/inlineMarks.ts INLINE_MARK).
enum Mark<'a> {
    /// `` `code` ``: monospace on muted, as typed, never linked.
    Code(&'a str),
    /// `[label](https://…)`.
    Link { label: &'a str, href: &'a str },
    /// `**bold**`, `__underline__`, `~~strikethrough~~`, `_italic_` / `*italic*`: its text, marks inside it too.
    Wrap(Style, &'a str),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Style {
    Strong,
    Underline,
    Strike,
    Em,
}

/// A word char for the marks' edges (`[\p{L}\p{N}_]`, `*` too for `*italic*`).
fn wordish(c: Option<char>, star: bool) -> bool {
    c.is_some_and(|c| c.is_alphanumeric() || c == '_' || (star && c == '*'))
}

/// `open`…`close` at byte `i` of `line` (INLINE_MARK's lazy `(?=X)[^\n]*?X`): the content's first and last chars
/// pass `edge`, no newline, and with `bound` no word char just outside (`snake_case` and `2*3*4` stay text).
fn wrapped<'a>(line: &'a str, i: usize, mark: &str, edge: impl Fn(char) -> bool, bound: Option<bool>) -> Option<(usize, &'a str)> {
    if !line[i..].starts_with(mark) || bound.is_some_and(|star| wordish(line[..i].chars().next_back(), star)) {
        return None;
    }
    let cs = i + mark.len();
    let first = line[cs..].chars().next().filter(|c| *c != '\n' && edge(*c))?;
    let mut j = cs + first.len_utf8();
    loop {
        let last = line[..j].chars().next_back()?;
        if line[j..].starts_with(mark) && edge(last) && !bound.is_some_and(|star| wordish(line[j + mark.len()..].chars().next(), star)) {
            return Some((j + mark.len(), &line[cs..j]));
        }
        let c = line[j..].chars().next()?;
        if c == '\n' {
            return None;
        }
        j += c.len_utf8();
    }
}

/// The first mark in `line`: the leftmost, and at one place INLINE_MARK's order (code, link, bold, underline,
/// strikethrough, `_`, `*`).
fn person_mark(line: &str) -> Option<(std::ops::Range<usize>, Mark<'_>)> {
    let solid = |c: char| !c.is_whitespace();
    for (i, c) in line.char_indices() {
        let rest = &line[i + c.len_utf8()..];
        match c {
            '`' => {
                if let Some(j) = rest.find(['`', '\n']).filter(|&j| j > 0 && rest[j..].starts_with('`')) {
                    return Some((i..i + j + 2, Mark::Code(&rest[..j])));
                }
            }
            '[' => {
                let Some(close) = rest.find([']', '\n']).filter(|&j| j > 0 && rest[j..].starts_with("](")) else { continue };
                let after = &rest[close + 2..];
                let end = after.find(|c: char| c.is_whitespace() || c == '(' || c == ')').unwrap_or(after.len());
                let href = &after[..end];
                let scheme = ["https://", "http://"].iter().find(|s| href.starts_with(**s)).map_or(0, |s| s.len());
                if scheme > 0 && href.len() > scheme && after[end..].starts_with(')') {
                    return Some((i..i + 1 + close + 2 + end + 1, Mark::Link { label: &rest[..close], href }));
                }
            }
            '*' | '_' | '~' => {
                // (mark, style, word bound and whether `*` counts as a word char there, a one-char mark)
                let tries: &[(&str, Style, Option<bool>, bool)] = match c {
                    '*' => &[("**", Style::Strong, None, false), ("*", Style::Em, Some(true), true)],
                    '_' => &[("__", Style::Underline, Some(false), false), ("_", Style::Em, Some(false), true)],
                    _ => &[("~~", Style::Strike, None, false)],
                };
                for &(mark, style, bound, single) in tries {
                    let edge = |ch: char| solid(ch) && !(single && ch == c);
                    if let Some((end, inner)) = wrapped(line, i, mark, edge, bound) {
                        return Some((i..end, Mark::Wrap(style, inner)));
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// A person's line with its marks (project.ts humanText): what is between them as `plain`.
fn person_line(job: &mut LayoutJob, line: &str, fmt: &TextFormat, p: &Palette) {
    let mut rest = line;
    while let Some((range, mark)) = person_mark(rest) {
        plain(job, &rest[..range.start], fmt, p, false);
        match mark {
            // rounded-sm bg-muted px-1 font-mono text-xs
            Mark::Code(code) => {
                let mut f = fmt.clone();
                // the app's 14 px (the web's text-xs)
                f.font_id = FontId::monospace(14.0);
                f.valign = egui::Align::BOTTOM;
                // px-1: 4 px before (leading space) and a no-break space (~4 px) after, inside the fill
                let start = job.text.len();
                job.append(code, 4.0, f);
                DECOR.with(|d| d.borrow_mut().push((start..job.text.len(), Decor::Code(p.muted))));
                job.append("\u{a0}", 0.0, fmt.clone());
            }
            Mark::Link { label, href } => link(job, label, href, fmt, p),
            Mark::Wrap(style, inner) => {
                let mut f = fmt.clone();
                match style {
                    Style::Strong => f.font_id = self::bold(fmt.font_id.size),
                    Style::Em => f.font_id = ds::italic(fmt.font_id.size),
                    // underline decoration-1, line-through: the text's colour
                    Style::Underline => {}
                    Style::Strike => f.strikethrough = egui::Stroke::new(1.0, fmt.color),
                }
                let start = job.text.len();
                person_line(job, inner, &f, p);
                if style == Style::Underline {
                    DECOR.with(|d| d.borrow_mut().push((start..job.text.len(), Decor::Underline(fmt.color))));
                }
            }
        }
        rest = &rest[range.end..];
    }
    plain(job, rest, fmt, p, false);
}

/// A person's message as the web's `human` blocks: its text (person_text), a ``` block up to a ``` line
/// (`rounded-control bg-muted p-3 font-mono leading-5`, at the app's 14 px), and lines that start with `> ` as a quote
/// (`my-3 border-l-2 border-border pl-3 text-muted-foreground`). Blank lines around a block are dropped.
pub fn person(ui: &mut Ui, text: &str, p: &Palette) {
    let lines: Vec<&str> = text.split('\n').collect();
    let quote = |l: &str| l.strip_prefix('>').is_some_and(|r| r.is_empty() || r.starts_with(' '));
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut plain_lines: Vec<&str> = vec![];
    let mut gap = 0.0;
    let mut started = false;
    let flush = |ui: &mut Ui, plain_lines: &mut Vec<&str>, gap: &mut f32, started: &mut bool| {
        if plain_lines.iter().any(|l| !l.trim().is_empty()) {
            if *started {
                ui.add_space(*gap);
            }
            label(ui, person_text(&plain_lines.join("\n"), p));
            *started = true;
            *gap = 0.0;
        }
        plain_lines.clear();
    };
    let mut at = 0;
    while at < lines.len() {
        let close = lines[at].starts_with("```").then(|| (at + 1..lines.len()).find(|&k| lines[k].strip_prefix("```").is_some_and(|r| r.trim().is_empty()))).flatten();
        let block = close.is_some() || quote(lines[at]);
        if !block {
            plain_lines.push(lines[at]);
            at += 1;
            continue;
        }
        while plain_lines.last().is_some_and(|l| l.trim().is_empty()) {
            plain_lines.pop();
        }
        flush(ui, &mut plain_lines, &mut gap, &mut started);
        if started {
            ui.add_space(gap.max(12.0));
        }
        if let Some(close) = close {
            let code = lines[at + 1..close].join("\n");
            egui::Frame::new().fill(p.muted).corner_radius(radius::CONTROL).inner_margin(12.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::horizontal().id_salt(ui.next_auto_id()).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(&code).monospace().size(14.0).line_height(Some(20.0)).color(p.foreground)).extend());
                });
            });
            at = close + 1;
        } else {
            let mut quoted = vec![];
            while at < lines.len() && quote(lines[at]) {
                let l = &lines[at][1..];
                quoted.push(l.strip_prefix(' ').unwrap_or(l));
                at += 1;
            }
            let mut job = person_text(&quoted.join("\n"), p);
            for s in &mut job.sections {
                if s.format.color == p.foreground {
                    s.format.color = p.muted_fg;
                }
            }
            let r = ui.horizontal(|ui| {
                ui.add_space(14.0);
                label(ui, job);
            });
            let bar = r.response.rect;
            ui.painter().vline(bar.left() + 1.0, bar.y_range(), egui::Stroke::new(2.0, p.border));
        }
        started = true;
        gap = 12.0;
        while at < lines.len() && lines[at].trim().is_empty() {
            at += 1;
        }
    }
    flush(ui, &mut plain_lines, &mut gap, &mut started);
}

fn inline(job: &mut LayoutJob, line: &str, size: f32, bold: bool, lh: Option<f32>, p: &Palette) {
    let base = |font: FontId, color: Color32| TextFormat { font_id: font, color, line_height: lh, ..Default::default() };
    let normal = if bold { semibold(size) } else { FontId::proportional(size) };
    let mut rest = line;
    while !rest.is_empty() {
        let next = ["**", "`", "["].iter().filter_map(|m| rest.find(m).map(|i| (i, *m))).min();
        // a bare URL before the next marker is one link, whatever `[`, `` ` `` or `**` it holds (`?q[0]=1`)
        let url = link_start(rest, true);
        if let Some(u) = url.filter(|&u| next.is_none_or(|(i, _)| u < i)) {
            let end = u + url_len(&rest[u..]);
            plain(job, &rest[..end], &base(normal.clone(), p.foreground), p, true);
            rest = &rest[end..];
            continue;
        }
        let Some((i, m)) = next else {
            plain(job, rest, &base(normal.clone(), p.foreground), p, true);
            break;
        };
        plain(job, &rest[..i], &base(normal.clone(), p.foreground), p, true);
        let after = &rest[i + m.len()..];
        match m {
            "**" => match after.find("**") {
                Some(j) => {
                    job.append(&after[..j], 0.0, base(self::bold(size), p.foreground));
                    rest = &after[j + 2..];
                }
                None => {
                    job.append("**", 0.0, base(normal.clone(), p.foreground));
                    rest = after;
                }
            },
            "`" => match after.find('`') {
                Some(j) => {
                    let mut f = base(FontId::monospace(size - 1.5), p.foreground);
                    f.background = p.muted;
                    job.append(&after[..j], 0.0, f);
                    rest = &after[j + 1..];
                }
                None => {
                    job.append("`", 0.0, base(normal.clone(), p.foreground));
                    rest = after;
                }
            },
            // the text ends at its first `]`: `[A] costs (x), see [docs](url)` links only `docs`
            _ => match after.find(']').filter(|&a| after[a..].starts_with("](")).and_then(|a| close_paren(&after[a + 2..]).map(|j| (a, a + 2 + j))) {
                Some((a, b)) if after[a + 2..b].starts_with('#') && !room_ref(&after[a + 2..b]) => {
                    job.append(&after[..a], 0.0, base(normal.clone(), p.foreground));
                    rest = &after[b + 1..];
                }
                Some((a, b)) => {
                    link(job, &after[..a], &after[a + 2..b], &base(normal.clone(), p.foreground), p);
                    rest = &after[b + 1..];
                }
                _ => {
                    job.append("[", 0.0, base(normal.clone(), p.foreground));
                    rest = after;
                }
            },
        }
    }
}

pub fn render(ui: &mut Ui, text: &str, p: &Palette) {
    render_with(ui, text, p, false, false);
}

/// A doc's Markdown (web DocumentPreview → RichNodes): the chat's metrics, headings as the web's h1/h2/h3
/// (20/18/16 px on 28/24/24 px lines, 12 px above and below).
pub fn doc(ui: &mut Ui, text: &str, p: &Palette) {
    render_with(ui, text, p, true, true);
}

/// A chat message's Markdown with the web's metrics (rich-text/RichNodes.svelte): 24 px lines, paragraphs 8 px
/// apart, list items 4 px apart, code blocks 12 px on 20 px lines in a muted box with 12 px padding.
pub fn chat(ui: &mut Ui, text: &str, p: &Palette) {
    render_with(ui, text, p, true, false);
}

fn render_with(ui: &mut Ui, text: &str, p: &Palette, chat: bool, doc: bool) {
    ui.spacing_mut().item_spacing.y = if chat { 0.0 } else { 4.0 };
    let lh = chat.then_some(24.0);
    let mut prev_item = false;
    // chat: margins collapse as CSS block margins do (the larger one wins); nothing before the first block
    let mut gap: f32 = 0.0;
    let mut started = false;
    let mut in_code = false;
    let mut code = String::new();
    let mut lang = String::new();
    for line in text.lines() {
        if let Some(fence) = line.trim_start().strip_prefix("```") {
            if !in_code {
                lang = fence.trim().to_lowercase();
            }
            if in_code {
                if chat {
                    if started {
                        ui.add_space(gap.max(12.0));
                    }
                    started = true;
                }
                egui::Frame::new()
                    .fill(p.muted)
                    .corner_radius(radius::MD)
                    .inner_margin(if chat { 12.0 } else { 8.0 })
                    .show(ui, |ui| {
                        if chat {
                            ui.set_width(ui.available_width());
                        }
                        // ponytail: Mermaid is drawn as its source under a label; render it when docs lean on diagrams
                        if lang == "mermaid" {
                            ui.label(RichText::new(crate::i18n::tr("Diagrama")).size(12.0).color(p.muted_fg));
                        }
                        ui.label(RichText::new(code.trim_end()).monospace().size(12.0).line_height(chat.then_some(20.0)).color(p.foreground));
                    });
                gap = 12.0;
                code.clear();
            }
            in_code = !in_code;
            continue;
        }
        if in_code {
            code.push_str(line);
            code.push('\n');
            continue;
        }
        let t = line.trim_start();
        let heading = if doc { [16.0, 18.0, 20.0] } else { [15.0, 17.0, 20.0] };
        let (size, bold, body, prefix) = if let Some(h) = t.strip_prefix("### ") {
            (heading[0], true, h, "")
        } else if let Some(h) = t.strip_prefix("## ") {
            (heading[1], true, h, "")
        } else if let Some(h) = t.strip_prefix("# ") {
            (heading[2], true, h, "")
        } else if let Some(b) = t.strip_prefix("- [ ] ").or(t.strip_prefix("* [ ] ")) {
            (14.0, false, b, "☐  ")
        } else if let Some(b) = t.strip_prefix("- [x] ").or(t.strip_prefix("* [x] ")) {
            (14.0, false, b, "☑  ")
        } else if let Some(b) = t.strip_prefix("- ").or(t.strip_prefix("* ")) {
            (14.0, false, b, "•  ")
        } else {
            (14.0, false, line, "")
        };
        if body.trim().is_empty() {
            if chat {
                gap = gap.max(8.0);
            } else {
                ui.add_space(4.0);
            }
            prev_item = false;
            continue;
        }
        let item = !prefix.is_empty();
        // a heading (web RichNodes: my-3, Inter 500): a doc's and, since the web draws them there too, a chat's
        let head = (doc || chat) && size > 14.0;
        if chat {
            if head {
                gap = gap.max(ds::sp(3.0));
            } else if started && item != prev_item {
                gap = gap.max(ds::sp(2.0)); // a list's my-2 against a paragraph's
            }
            if started {
                ui.add_space(if item && prev_item && gap == 0.0 { 4.0 } else { gap });
            }
            started = true;
            gap = if head { 12.0 } else { 0.0 };
        }
        // a doc's list items sit on 20 px lines (the web's prose there), headings on 28/24
        let lh = if head { Some(if size >= 20.0 { 28.0 } else { 24.0 }) } else if doc && item { Some(20.0) } else { lh };
        prev_item = item;
        let indent = (line.len() - t.len()) as f32 * 4.0 + if prefix.is_empty() { 0.0 } else if chat { 3.0 } else { 4.0 };
        let mut job = LayoutJob::default();
        job.wrap.max_width = ui.available_width() - indent;
        if chat && item {
            // the web's list-disc: the marker 3 px in, the text at 20 px (pl-5); a task item's box after it, in mono
            // and the text's color (`mr-1 font-mono`: the space after it)
            let f = TextFormat { font_id: FontId::proportional(size), color: p.foreground, line_height: lh, ..Default::default() };
            job.append("•", 0.0, f.clone());
            job.append(" ", 8.0, f);
            if let Some(task) = prefix.chars().next().filter(|c| *c != '•') {
                let mono = TextFormat { font_id: FontId::monospace(size), color: p.foreground, line_height: lh, ..Default::default() };
                job.append(&task.to_string(), 0.0, mono);
                job.append(" ", 0.0, TextFormat { font_id: FontId::proportional(size), color: p.foreground, line_height: lh, ..Default::default() });
            }
        } else if !prefix.is_empty() {
            job.append(prefix, 0.0, TextFormat { font_id: FontId::proportional(size), color: p.muted_fg, line_height: lh, ..Default::default() });
        }
        // a doc's headings stay as they were drawn; a chat's are Inter 500 (font-semibold)
        inline(&mut job, body, size, bold && !(head && doc), lh, p);
        ui.horizontal(|ui| {
            ui.add_space(indent);
            label(ui, job);
        });
    }
}

#[cfg(test)]
mod mention_tests {
    use super::*;

    #[test]
    fn mentions_light_up() {
        set_mentions(&["gui@x @gui".into(), "g@x @gimenes".into()], "gui@x");
        let p = crate::theme::LIGHT;
        let job = person_text("oi @gimenes, e o @claude-2 (@gui). mail a@b e @ninguem", &p);
        let lit: Vec<&str> = job.sections.iter().filter(|s| s.format.color == p.purple_text).map(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0]).collect();
        assert_eq!(lit, vec!["@gimenes", "@claude-2", "@gui"]);
    }
}

#[cfg(test)]
mod url_tests {
    use super::*;

    fn links(job: &LayoutJob) -> Vec<(String, String)> {
        LINKS.with(|l| std::mem::take(&mut *l.borrow_mut())).into_iter().map(|(r, h)| (job.text[r].to_string(), h)).collect()
    }

    #[test]
    fn bare_urls_link() {
        set_mentions(&["h@x @hugo".into()], "h@x");
        let p = crate::theme::LIGHT;
        let job = person_text("https://a.test/plp.html @hugo a ux, (ver http://b.test/x_(y)). nohttps://c.test e https://", &p);
        assert_eq!(links(&job), vec![("https://a.test/plp.html".into(), "https://a.test/plp.html".into()), ("http://b.test/x_(y)".into(), "http://b.test/x_(y)".into())]);
        assert!(job.sections.iter().any(|s| s.format.color == p.purple_text && &job.text[s.byte_range.start.0..s.byte_range.end.0] == "@hugo"));
    }

    #[test]
    fn markdown_links_carry_their_url() {
        let p = crate::theme::LIGHT;
        let mut job = LayoutJob::default();
        inline(&mut job, "o [doc](https://d.test/1) e [A](https://w.test/A_(b)), [B] (x) [c](https://c.test)", 14.0, false, None, &p);
        assert_eq!(links(&job), vec![("doc".into(), "https://d.test/1".into()), ("A".into(), "https://w.test/A_(b)".into()), ("c".into(), "https://c.test".into())]);
    }

    #[test]
    fn bare_urls_keep_markdown_markers() {
        let p = crate::theme::LIGHT;
        let mut job = LayoutJob::default();
        inline(&mut job, "veja https://x.test/?q[0]=1&a=`b` e **ok**", 14.0, false, None, &p);
        assert_eq!(links(&job), vec![("https://x.test/?q[0]=1&a=".into(), "https://x.test/?q[0]=1&a=".into())]);
        assert!(job.sections.iter().any(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0] == "ok"));
    }

    #[test]
    fn trailing_parens_trim_in_one_pass() {
        let s = format!("https://a.b/{}", ")".repeat(50_000));
        assert_eq!(url_len(&s), "https://a.b/".len());
        assert_eq!(url_len("https://a.b/(c))."), "https://a.b/(c)".len());
    }
}

#[cfg(test)]
mod epic_ref_tests {
    use super::*;

    #[test]
    fn thread_refs_link_when_the_room_has_them() {
        set_epics([("86f0a8a7".to_string(), "Domínios".to_string())].into_iter());
        let p = crate::theme::LIGHT;
        let job = person_text("é esta: #e86f0a8a7 (ok), não #eabcdef12 nem a#e86f0a8a7", &p);
        let links = LINKS.with(|l| std::mem::take(&mut *l.borrow_mut()));
        assert_eq!(links.iter().map(|(r, h)| (&job.text[r.clone()], h.as_str())).collect::<Vec<_>>(), vec![("#e86f0a8a7", "#e86f0a8a7")]);
    }
}

#[cfg(test)]
mod link_style_tests {
    use super::*;

    fn links(job: &LayoutJob) -> Vec<(String, String)> {
        LINKS.with(|l| std::mem::take(&mut *l.borrow_mut())).into_iter().map(|(r, h)| (job.text[r].to_string(), h)).collect()
    }

    fn pair(text: &str, href: &str) -> (String, String) {
        (text.to_string(), href.to_string())
    }

    #[test]
    fn urls_have_no_underline_until_hovered() {
        set_epics([("86f0a8a7".to_string(), "Domínios".to_string())].into_iter());
        let p = crate::theme::LIGHT;
        let job = person_text("veja https://a.test/x e #e86f0a8a7", &p);
        let _ = links(&job);
        let style = |t: &str| job.sections.iter().find(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0] == t).map(|s| (s.format.color, s.format.underline));
        assert_eq!(style("https://a.test/x"), Some((p.link, egui::Stroke::NONE)), "the web's text-link no-underline");
        assert_eq!(style("#e86f0a8a7"), Some((p.link, egui::Stroke::new(1.0, p.link))), "a thread ref keeps its underline");
    }

    #[test]
    fn gfm_www_links_in_an_agents_markdown_only() {
        let p = crate::theme::LIGHT;
        let mut job = LayoutJob::default();
        inline(&mut job, "docs em www.deco.chat/b/1, não awww.x.test nem `www.code.test`", 14.0, false, None, &p);
        assert_eq!(links(&job), vec![pair("www.deco.chat/b/1", "http://www.deco.chat/b/1")]);
        assert!(crate::bridge::safe_link("http://www.deco.chat/b/1").is_some(), "the click goes through safe_link");
        // a person's text links only http(s) (rich-text/project.ts sourceLink)
        let job = person_text("www.deco.chat", &p);
        assert!(links(&job).is_empty());
    }

    #[test]
    fn an_agents_hash_link_must_name_a_room_place() {
        let p = crate::theme::LIGHT;
        let mut job = LayoutJob::default();
        inline(&mut job, "[x](#example) [t](#e86f0a8a7) [d](#doc) [dd](#doc:86f0a8a7) [a](#app:room/poll)", 14.0, false, None, &p);
        assert_eq!(
            links(&job),
            vec![pair("t", "#e86f0a8a7"), pair("d", "#doc"), pair("dd", "#doc:86f0a8a7"), pair("a", "#app:room/poll")]
        );
        assert!(job.text.starts_with("x "), "an unknown #… keeps its label as text");
    }

    #[test]
    fn person_markdown_links_and_code_spans() {
        set_mentions(&["g@x @gimenes".into()], "");
        let p = crate::theme::LIGHT;
        DECOR.with(|d| d.borrow_mut().clear());
        let job = person_text("olhá [o site](https://deco.chat/a) é `https://code.test/y` @gimenes https://x.test/b", &p);
        let decor = DECOR.with(|d| std::mem::take(&mut *d.borrow_mut()));
        assert_eq!(links(&job), vec![pair("o site", "https://deco.chat/a"), pair("https://x.test/b", "https://x.test/b")]);
        // inline code is the web's <code>: its text in mono on muted, the backticks gone
        assert!(job.text.contains(" https://code.test/y\u{a0} ") && !job.text.contains('`') && !job.text.contains("[o site]"));
        assert!(decor.iter().any(|(r, d)| *d == Decor::Code(p.muted) && &job.text[r.clone()] == "https://code.test/y"), "on a muted fill label paints");
        assert!(job.sections.iter().any(|s| s.format.color == p.purple_text && &job.text[s.byte_range.start.0..s.byte_range.end.0] == "@gimenes"));
        // not a web link: the text as typed
        let job = person_text("[x](javascript:alert(1))", &p);
        assert!(links(&job).is_empty());
    }

    #[test]
    fn links_to_your_rooms_and_threads_are_chips() {
        let p = crate::theme::LIGHT;
        set_places("https://o.test", "r1", [("r1".to_string(), "Sala Um".to_string(), None), ("r2".into(), "Dois".into(), Some(3))].into_iter());
        set_epics([("e1".to_string(), "Plano novo".to_string())].into_iter());
        CHIPS.with(|c| c.borrow_mut().clear());
        let job = person_text("veja https://o.test/b/r2 e https://o.test/b/r1?t=e1 e https://o.test/b/r9 e https://o.test/b/r2?t=x", &p);
        let chips = CHIPS.with(|c| std::mem::take(&mut *c.borrow_mut()));
        assert_eq!(chips.iter().map(|(_, c)| c.clone()).collect::<Vec<_>>(), [Chip::Room { id: "r2".into(), title: "Dois".into(), icon: Some(3) }, Chip::Thread { title: "Plano novo".into() }]);
        assert!(job.text.contains("Plano\u{a0}novo") && job.text.contains("https://o.test/b/r9"), "a room you are not in stays a link");
        assert!(job.text.contains("https://o.test/b/r2?t=x"), "another room's thread: the server would say what it is");
        assert_eq!(links(&job).len(), 4, "every one is clickable");
        assert_eq!(app_target("https://o.test/b/r1?t=a%20b"), Some(("r1".into(), Some("a b".into()))));
        assert_eq!(app_target("https://elsewhere.test/b/r1"), None);
    }

    #[test]
    fn person_marks_as_the_web() {
        let p = crate::theme::LIGHT;
        let style = |job: &LayoutJob, t: &str| job.sections.iter().find(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0] == t).map(|s| s.format.clone());
        DECOR.with(|d| d.borrow_mut().clear());
        let job = person_text("a **b** __c__ ~~d~~ _e_ *f* **g _h_**", &p);
        let decor = DECOR.with(|d| std::mem::take(&mut *d.borrow_mut()));
        assert_eq!(job.text, "a b c d e f g h");
        assert_eq!(style(&job, "b").unwrap().font_id, bold(14.0));
        assert!(decor.iter().any(|(r, d)| *d == Decor::Underline(p.foreground) && &job.text[r.clone()] == "c"), "underline-offset-2, painted by label");
        assert_eq!(style(&job, "d").unwrap().strikethrough, egui::Stroke::new(1.0, p.foreground));
        assert_eq!(style(&job, "e").unwrap().font_id, ds::italic(14.0));
        assert_eq!(style(&job, "f").unwrap().font_id, ds::italic(14.0));
        assert_eq!(style(&job, "h").unwrap().font_id, ds::italic(14.0), "marks inside marks");
        // only between words: snake_case, 2*3*4, a lone ** and marks over a space stay text
        for t in ["snake_case_name", "2*3*4", "a ** b", "_ x_", "**x\ny**"] {
            assert_eq!(person_text(t, &p).text, t, "{t}");
        }
        assert_eq!(person_text("__init__", &p).text, "init", "underline is Discord's");
    }

    #[test]
    fn person_code_blocks_are_not_linked() {
        let p = crate::theme::LIGHT;
        let job = person_text("antes https://a.test/1\n```\ncurl https://a.test/2\n```\ndepois https://a.test/3", &p);
        assert_eq!(links(&job).into_iter().map(|(_, h)| h).collect::<Vec<_>>(), vec!["https://a.test/1", "https://a.test/3"]);
        // an unclosed ``` is text: its URL is a link
        let job = person_text("```\nhttps://a.test/4", &p);
        assert_eq!(links(&job).len(), 1);
    }

    /// `text` laid out with the app's fonts at `width`, and the link runs of its first URL (to the next space).
    fn runs_of(text: &str, width: f32) -> (Vec<(egui::Rect, f32)>, Vec<egui::Rect>) {
        let p = crate::theme::LIGHT;
        let mut job = person_text(text, &p);
        let _ = links(&job);
        job.wrap.max_width = width;
        let start = job.text.find("https").unwrap();
        let end = job.text[start..].find(' ').map_or(job.text.len(), |e| start + e);
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut out = None;
        let mut frame = ctx.run_ui(Default::default(), |ui| {
            let g = ui.fonts_mut(|f| f.layout_job(job.clone()));
            out = Some((link_runs(&g, start..end, egui::Pos2::ZERO), g.rows.iter().map(|r| r.rect()).collect()));
        });
        frame.textures_delta.clear();
        out.unwrap()
    }

    #[test]
    fn a_wrapped_link_has_one_rect_per_row() {
        // `ab ` stays alone on the first row, the URL wraps over the next ones
        let (runs, rows) = runs_of("ab https://example.test/a/very/long/path/that/wraps/over/rows fim", 160.0);
        assert!(rows.len() >= 3 && runs.len() >= 2, "{} rows, {} runs", rows.len(), runs.len());
        assert!(runs[0].0.top() >= rows[0].bottom(), "nothing of the first row is the link");
        assert!(runs.windows(2).all(|w| w[0].0.top() < w[1].0.top()), "one per row, in order");
        assert!(runs.iter().all(|(r, b)| r.right() <= 160.5 && r.top() < *b && *b < r.bottom()), "inside the wrap, baseline in its row");
    }

    #[test]
    fn a_link_rect_covers_only_its_glyphs() {
        let (runs, rows) = runs_of("ab https://x.test/a fim", 600.0);
        assert_eq!((rows.len(), runs.len()), (1, 1));
        let (r, _) = runs[0];
        assert!(r.left() > 10.0, "`ab ` is not the link: {r:?}");
        assert!(r.right() < rows[0].right() - 10.0, "` fim` is not the link: {r:?} in {:?}", rows[0]);
    }

    /// The height `chat` gives `text` (the app's fonts, a wide column).
    fn chat_height(text: &str) -> f32 {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut h = 0.0;
        let mut frame = ctx.run_ui(Default::default(), |ui| {
            h = ui.vertical(|ui| chat(ui, text, &crate::theme::LIGHT)).response.rect.height();
        });
        frame.textures_delta.clear();
        h
    }

    #[test]
    fn chat_headings_and_lists_keep_the_webs_margins() {
        let near = |a: f32, b: f32| (a - b).abs() < 0.5;
        // h1 on a 28 px line, my-3 to the paragraph (RichNodes h1 `text-xl leading-7 my-3`)
        let h1 = chat_height("# Título\npara");
        assert!(near(h1, 28.0 + 12.0 + 24.0), "{h1}");
        let h3 = chat_height("### Título\npara");
        assert!(near(h3, 24.0 + 12.0 + 24.0), "{h3}");
        // a list's my-2 against a paragraph, items 4 apart (space-y-1)
        let list = chat_height("para\n- a\n- b\nfim");
        assert!(near(list, 24.0 + 8.0 + 24.0 + 4.0 + 24.0 + 8.0 + 24.0), "{list}");
    }

    #[test]
    fn task_boxes_have_a_mono_glyph() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
        let id = FontId::monospace(14.0);
        for c in ['☐', '☑'] {
            assert!(ctx.fonts_mut(|f| f.has_glyph(&id, c)), "{c} has no monospace glyph");
        }
    }
}
