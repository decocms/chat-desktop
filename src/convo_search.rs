//! The search of a DM or a group conversation, as the web's (web/features/chat/roomSearch.ts, RoomSearchField.svelte,
//! RoomSearch.svelte; decocms/chat RoomHeader: "a DM (no inbox) keeps it here, at the bar's end"): a field at the end
//! of the conversation's top bar ("Buscar na conversa"; w-44, w-60 while focused, w-64 with a person) with a people
//! filter (user-01: "Filtrar por pessoa", the picked person as a chip before the words). Typing two letters or
//! picking a person opens the Search pane beside the chat; clearing it gives the column back as it was (the pane open
//! before, or none). The pane lists the matches this room has loaded and the server's pages of the conversation
//! (`GET /api/books/<id>/search?q=&from=&before=` as the person, 300 ms after typing stops), newest first, with the
//! words marked, "N resultados", "Mostrar mais" and, when nothing came back, "Nada encontrado para “<words>”" (the
//! words of the search that came back empty; "Nada encontrado nesta sala" with a person alone); a click jumps to the message
//! (jump.rs). Esc and × clear the search; Backspace in an empty field takes the person out. The search belongs to its
//! conversation: another room starts without it. A room's words come from its sidebar's search field (main.rs): typing
//! there opens the same Search pane, whose top row holds the person filter ("Filtrar por pessoa", the chip with ×).
//! A room also has this field on its top bar's left ("Buscar em <sala>", 104 pt wider; Rafael's mockups, Dec 2026).

use crate::App;
use crate::api::Message;
use crate::ds::{self, radius};
use crate::ds::tooltip::DsTooltip;
use crate::i18n::{tr, trf, trf_in};
use crate::icons::{self, Icon};
use crate::jobs::Job;
use crate::panels::Side;
use crate::theme::{self, Palette};
use egui::{Align2, Rect, Sense, Vec2, pos2, vec2};
use serde_json::Value;
use std::time::{Duration, Instant};

/// How long after the last key the server is asked (RoomSearch.svelte's 300 ms).
pub const DEBOUNCE: Duration = Duration::from_millis(300);

/// What the search looks for: words of the text, a member's own messages, or both (roomSearch.ts SearchFilter).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub text: String,
    /// An email; empty: anyone.
    pub person: String,
}

impl Filter {
    /// What the server is asked with: the words trimmed, the person.
    fn asked(&self) -> Filter {
        Filter { text: self.text.trim().to_string(), person: self.person.clone() }
    }
}

/// The words a search looks for, folded (accents and case off): like the server's, a one-letter word is left out.
pub fn words(query: &str) -> Vec<String> {
    crate::inbox::fold(query).split_whitespace().filter(|w| w.chars().count() > 1).map(String::from).collect()
}

/// A search lists something: a word of two or more letters, or a person (searchActive).
pub fn active(f: &Filter) -> bool {
    !words(&f.text).is_empty() || !f.person.is_empty()
}

/// Every word of the query in `text`, accents and case ignored (matchesQuery).
pub fn matches_query(text: &str, query: &str) -> bool {
    let w = words(query);
    if w.is_empty() {
        return false;
    }
    let hay = crate::inbox::fold(text);
    w.iter().all(|w| hay.contains(w.as_str()))
}

/// A message the pane lists: one loaded here, or one of the server's.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub id: i64,
    /// "main" or the thread's id.
    pub thread: String,
    /// The author's email ("ai" for @vibe).
    pub author: String,
    /// Written by the person's agent, in their name (kind "agent").
    pub by_agent: bool,
    /// The agent's @name (or model) when it posted.
    pub agent: Option<String>,
    /// Unix ms.
    pub ts: i64,
    pub text: String,
    pub files: Vec<String>,
    pub deleted: bool,
}

impl Hit {
    /// A loaded message.
    pub fn of(m: &Message) -> Hit {
        let author = if m.from == "@vibe" { "ai".to_string() } else { crate::person(&m.from).1 };
        Hit {
            id: m.id,
            thread: m.epic_id.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| "main".into()),
            author,
            by_agent: m.by_agent,
            agent: m.from_agent.clone().or_else(|| m.via.clone()).filter(|a| !a.is_empty()),
            ts: chrono::DateTime::parse_from_rfc3339(&m.at).map_or(0, |t| t.timestamp_millis()),
            text: crate::api::display_text(&m.text),
            files: m.files.iter().filter_map(|f| f["name"].as_str().map(String::from)).collect(),
            deleted: m.deleted,
        }
    }

    /// What a row shows: the text, or the names of the files of a message without text.
    pub fn line(&self) -> String {
        if self.text.trim().is_empty() { self.files.join(", ") } else { self.text.clone() }
    }
}

/// A loaded message the search lists (matchesSearch). With a person: only that person's own messages, not the ones
/// their agent posted in their name. With text: every word in its text or in a file's name. With a person and no
/// text: each of their messages that has text or files.
pub fn matches(h: &Hit, f: &Filter) -> bool {
    if h.deleted {
        return false;
    }
    if !f.person.is_empty() && (h.author != f.person || h.by_agent) {
        return false;
    }
    let names = h.files.join("\n");
    if !words(&f.text).is_empty() {
        return matches_query(&format!("{}\n{names}", h.text), &f.text);
    }
    !f.person.is_empty() && !(h.text.trim().is_empty() && names.is_empty())
}

/// The list: the loaded matches and the server's pages, newest first, each message once. While the server has older
/// pages (`more`), a loaded match older than its last page waits for that page, so the list has no gap (mergeHits).
pub fn merge(local: &[Hit], remote: &[Hit], more: bool) -> Vec<Hit> {
    let frontier = if more { remote.iter().map(|h| h.id).min().unwrap_or(0) } else { 0 };
    let mut out: Vec<Hit> = Vec::new();
    for h in local.iter().filter(|h| h.id >= frontier).chain(remote) {
        if !out.iter().any(|o| o.id == h.id) {
            out.push(h.clone());
        }
    }
    out.sort_by(|a, b| b.id.cmp(&a.id));
    out
}

/// The server's answer (shared/schemas.ts RoomSearchResult): its messages and whether an older page exists.
pub fn parse(v: &Value) -> (Vec<Hit>, bool) {
    let hits = v["messages"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| {
                    Some(Hit {
                        id: m["id"].as_i64()?,
                        thread: m["thread"].as_str().filter(|t| !t.is_empty()).unwrap_or("main").to_string(),
                        author: m["author"].as_str().unwrap_or("").to_string(),
                        by_agent: m["by_agent"].as_bool().unwrap_or(false),
                        agent: m["agent_name"].as_str().or(m["via"].as_str()).filter(|a| !a.is_empty()).map(String::from),
                        ts: m["ts"].as_i64().unwrap_or(0),
                        text: m["snippet"].as_str().unwrap_or("").to_string(),
                        files: m["files"].as_array().map(|f| f.iter().filter_map(|f| f["name"].as_str().map(String::from)).collect()).unwrap_or_default(),
                        deleted: false,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    (hits, v["more"].as_bool().unwrap_or(false))
}

/// The server's path for a page (`before`: the oldest id listed so far).
pub fn path(room: &str, f: &Filter, before: Option<i64>) -> String {
    let enc = crate::person::url_encode;
    let mut q = vec![];
    if !f.text.trim().is_empty() {
        q.push(format!("q={}", enc(f.text.trim())));
    }
    if !f.person.is_empty() {
        q.push(format!("from={}", enc(&f.person)));
    }
    if let Some(b) = before {
        q.push(format!("before={b}"));
    }
    format!("/api/books/{}/search?{}", enc(room), q.join("&"))
}

/// What the pane does when the search changes (searchPaneStep, desktop). `P` is the pane (the app's
/// `Option<Side>`, None = Doc); `before` is the pane beside the chat before the search opened its own, and whether it
/// was showing.
#[derive(Clone, Debug, PartialEq)]
pub enum Step<P> {
    None,
    /// Open the Search pane, remembering what was there.
    Open((bool, P)),
    /// Give the column back to the pane open before.
    Restore(P),
    /// No pane was open: back to `P` (so the pane toggle never opens an empty Search pane), hidden.
    Close(P),
}

pub fn pane_step<P: Clone + PartialEq>(active: bool, visible: bool, pane: &P, search: &P, doc: P, before: Option<&(bool, P)>) -> Step<P> {
    let showing = visible && pane == search;
    if active {
        return if showing { Step::None } else { Step::Open((visible, pane.clone())) };
    }
    if !showing {
        return Step::None;
    }
    let to = before.map(|b| &b.1).filter(|p| *p != search).cloned().unwrap_or(doc);
    match before {
        Some((true, was)) if *was == to => Step::Restore(to),
        _ => Step::Close(to),
    }
}

/// "N resultados", "1 resultado", or "N+ resultados" while older pages wait.
pub fn count_label(n: usize, more: bool) -> String {
    let n_s = n.to_string();
    if more {
        trf("{n}+ resultados", &[("n", &n_s)])
    } else if n == 1 {
        tr("1 resultado").into()
    } else {
        trf("{n} resultados", &[("n", &n_s)])
    }
}

/// The query's words marked in a line (RoomSearch `parts`), accents and case ignored: (piece, marked).
pub fn marks(text: &str, query: &str) -> Vec<(String, bool)> {
    let w = words(query);
    if w.is_empty() || text.is_empty() {
        return vec![(text.to_string(), false)];
    }
    // one folded char per char of the text, so a hit maps back to whole chars of it
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let folded: Vec<char> = chars
        .iter()
        .map(|(_, c)| crate::inbox::fold(&c.to_string()).chars().next().unwrap_or('\u{0}'))
        .collect();
    let mut on = vec![false; chars.len()];
    for word in &w {
        let wc: Vec<char> = word.chars().collect();
        if wc.len() > folded.len() {
            continue;
        }
        for i in 0..=folded.len() - wc.len() {
            if folded[i..i + wc.len()] == wc[..] {
                on[i..i + wc.len()].iter_mut().for_each(|b| *b = true);
            }
        }
    }
    let mut out: Vec<(String, bool)> = vec![];
    for (k, (_, c)) in chars.iter().enumerate() {
        match out.last_mut() {
            Some((s, m)) if *m == on[k] => s.push(*c),
            _ => out.push((c.to_string(), on[k])),
        }
    }
    out
}

/// The line of a search that came back empty (web RoomSearch's empty `li`): its words, trimmed and as typed (`{q}`,
/// `%s` or `<b>` stay text: one slot, filled once), or "Nada encontrado nesta sala" with a person alone. There are words
/// when `words` finds one (a word of two letters or more, as the server and the web's searchActive): a person and "a" or
/// "a b" is a person alone; the term shown is the whole text, trimmed.
pub fn empty_label(en: bool, came_back: &Filter) -> String {
    let term = came_back.text.trim();
    if words(term).is_empty() {
        return crate::i18n::tr_in(en, "Nada encontrado nesta sala").to_string();
    }
    trf_in(en, "Nada encontrado para “{q}”", &[("q", term)])
}

/// The empty line's layout: centred, at most two lines in `width`, then "…" (a long term never widens the pane).
fn empty_job(text: &str, width: f32, color: egui::Color32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::simple(text.to_string(), ds::body(ds::weight::REGULAR), color, width);
    job.halign = egui::Align::Center;
    job.wrap = egui::text::TextWrapping { max_width: width, max_rows: 2, break_anywhere: false, overflow_character: Some('…') };
    job
}

/// The search's state: whose it is, what it asks, the server's pages.
#[derive(Default)]
pub struct Search {
    /// The conversation it belongs to.
    pub room: String,
    pub filter: Filter,
    /// The server's pages, newest first, for `filter`.
    pub remote: Vec<Hit>,
    /// An older page exists.
    pub more: bool,
    /// The first page is being asked (or waits for its debounce).
    pub loading: bool,
    /// "Mostrar mais" is being asked.
    pub paging: bool,
    /// When the server is asked (DEBOUNCE after the last change).
    pub due: Option<Instant>,
    /// Which ask an answer belongs to: a newer search drops the older answers.
    pub generation: u64,
    /// The pane beside the chat before the search opened its own (pane_step).
    pub before: Option<(bool, Option<Side>)>,
    /// The question the list answers (trimmed): the last first page that came back, or the loaded matches when no
    /// server is asked. The empty line names its words, not the field's while a newer search is on its way.
    pub came_back: Filter,
}

impl Search {
    /// The search of `room`, or none when it holds another room's (searchOf).
    pub fn of(&self, room: &str) -> Filter {
        if self.room == room { self.filter.clone() } else { Filter::default() }
    }

    /// The field changed. A different question (trimmed words or person) drops the server's pages and asks again
    /// after the debounce; one that lists nothing asks nothing.
    pub fn set(&mut self, room: &str, next: Filter, now: Instant) {
        let changed = self.room != room || self.filter.asked() != next.asked();
        self.room = room.to_string();
        self.filter = next;
        if !changed {
            return;
        }
        self.generation += 1;
        self.remote.clear();
        self.more = false;
        self.paging = false;
        let on = active(&self.filter);
        self.loading = on;
        self.due = on.then(|| now + DEBOUNCE);
    }

    /// The ask to send now, if its debounce ran out: (generation, filter).
    pub fn due_now(&mut self, now: Instant) -> Option<(u64, Filter)> {
        let due = self.due?;
        if now < due {
            return None;
        }
        self.due = None;
        Some((self.generation, self.filter.asked()))
    }

    /// The next page's ask ("Mostrar mais"): (generation, filter, before).
    pub fn next_page(&mut self) -> Option<(u64, Filter, i64)> {
        if self.paging || self.loading || !self.more {
            return None;
        }
        let before = self.remote.iter().map(|h| h.id).min()?;
        self.paging = true;
        Some((self.generation, self.filter.asked(), before))
    }

    /// The server answered the ask of `generation` (a page: `page`). An old search's answer is dropped; a failed one
    /// keeps what the list has.
    pub fn answered(&mut self, generation: u64, page: bool, r: Result<Value, String>) {
        if generation != self.generation {
            return;
        }
        if page {
            self.paging = false;
        } else {
            self.loading = false;
            self.came_back = self.filter.asked();
        }
        let Ok(v) = r else { return };
        let (hits, more) = parse(&v);
        if page {
            self.remote.extend(hits);
        } else {
            self.remote = hits;
        }
        self.more = more;
    }

    /// No server to ask (not live): the loaded matches are all there is.
    pub fn offline(&mut self) {
        self.due = None;
        self.loading = false;
        self.came_back = self.filter.asked();
    }

    /// Back to nothing (another room opened).
    pub fn clear(&mut self) {
        let generation = self.generation + 1;
        *self = Search { generation, ..Default::default() };
    }
}

/// The field's widths (web: w-44, focus-within:w-60, w-64 with a person).
fn field_width(focused: bool, person: bool) -> f32 {
    if person {
        256.0
    } else if focused {
        240.0
    } else {
        176.0
    }
}

const FIELD_ID: &str = "convo_search";

impl App {
    /// The conversation's field width now, for the bar's fit (with its mr-1 and the gap before it).
    pub(crate) fn convo_search_w(&self, ctx: &egui::Context) -> f32 {
        let room = self.room_id.clone().unwrap_or_default();
        let f = self.csearch.of(&room);
        let focused = ctx.memory(|m| m.has_focus(egui::Id::new(FIELD_ID)));
        // a room's field, on its bar's left, has room for "Buscar em <sala>" (Rafael's mockups: about 320)
        let extra = if self.is_conversation(&room) { 0.0 } else { 104.0 };
        ctx.animate_value_with_time(egui::Id::new((FIELD_ID, "w")), field_width(focused, !f.person.is_empty()) + extra, 0.15) + 8.0
    }

    /// The search changed: kept for this conversation, and the Search pane opened or given back (pane_step).
    pub(crate) fn convo_search_set(&mut self, next: Filter) {
        let room = self.room_id.clone().unwrap_or_default();
        self.csearch.set(&room, next, Instant::now());
        if !self.live {
            self.csearch.offline();
        }
        let on = active(&self.csearch.filter);
        match pane_step(on, self.show_doc, &self.nav.side, &Some(Side::Search), None, self.csearch.before.as_ref()) {
            Step::Open(before) => {
                self.csearch.before = Some(before);
                self.nav.side = Some(Side::Search);
                self.nav.full = false;
                self.show_doc = true;
            }
            Step::Restore(pane) => {
                self.csearch.before = None;
                self.nav.side = pane;
                self.show_doc = true;
            }
            Step::Close(pane) => {
                self.csearch.before = None;
                self.nav.side = pane;
                self.show_doc = false;
            }
            Step::None => {
                if !on {
                    self.csearch.before = None;
                }
            }
        }
    }

    /// Another room opened: the search was the conversation's, and its pane goes with it.
    pub(crate) fn convo_search_end(&mut self) {
        if self.nav.side == Some(Side::Search) {
            let before = self.csearch.before.clone();
            self.nav.side = before.as_ref().map(|b| b.1.clone()).filter(|s| *s != Some(Side::Search)).flatten();
            if let Some((visible, _)) = before {
                self.show_doc = visible;
            }
        }
        self.csearch.clear();
    }

    /// Once a frame while a conversation is open: the debounced ask.
    pub(crate) fn convo_search_frame(&mut self, ctx: &egui::Context) {
        if let Some(due) = self.csearch.due {
            let now = Instant::now();
            if now < due {
                ctx.request_repaint_after(due - now);
            }
        }
        if let Some((generation, f)) = self.csearch.due_now(Instant::now()) {
            self.convo_search_ask(generation, f, None);
        }
    }

    fn convo_search_ask(&mut self, generation: u64, f: Filter, before: Option<i64>) {
        if !self.live {
            self.csearch.offline();
            self.csearch.paging = false;
            return;
        }
        let path = path(&self.csearch.room, &f, before);
        let origin = crate::jobs::origin();
        // the saved session only (a search never opens a login)
        self.nav.jobs.run(Job::RoomSearch { generation, page: before.is_some() }, move || crate::person::saved(&origin, |pe| pe.get(&path)));
    }

    /// The field at the end of a conversation's top bar (web RoomSearchField), drawn right to left in the bar.
    pub(crate) fn convo_search_field(&mut self, ui: &mut egui::Ui, p: &Palette) {
        self.convo_search_frame(ui.ctx());
        let room = self.room_id.clone().unwrap_or_default();
        let f = self.csearch.of(&room);
        let id = egui::Id::new(FIELD_ID);
        // never past the bar's free room (a narrow chat column: the title, the pill and the call keep theirs); too
        // narrow for its words, it leaves the bar (the sidebar's search stays)
        let w = (self.convo_search_w(ui.ctx()) - 8.0).min(ui.available_width() - 4.0);
        if w < 140.0 {
            return;
        }
        ui.add_space(4.0); // mr-1
        // the default button's height, as every control of the bar (Rafael, msg 1530)
        let (rect, _) = ui.allocate_exact_size(vec2(w, 32.0), Sense::hover());
        self.hits.insert("convo_search".into(), rect);
        let focused = ui.memory(|m| m.has_focus(id));
        let c = ds::colors(ui.ctx());
        ui.painter().rect_filled(rect, radius::LG, p.muted);
        let ink = if focused { p.foreground } else { p.muted_fg };
        let ptr = egui::CursorIcon::PointingHand;
        // 🔍, then the person's chip, the words, × and the people button (px-2.5, gap-1.5)
        let mut x = rect.left() + 10.0;
        icons::paint(ui.painter(), Rect::from_center_size(pos2(x + 7.0, rect.center().y), Vec2::splat(14.0)), Icon::Search, 14.0, ink);
        x += 14.0 + 6.0;
        let mut next = f.clone();
        let mut refocus = false;
        if !f.person.is_empty() {
            let first = self.name_of(&f.person);
            let first = if f.person == self.me_email() { tr("Você").to_string() } else { first.split_whitespace().next().unwrap_or("").to_string() };
            let mut job = egui::text::LayoutJob::simple_singleline(first.clone(), ds::meta(), p.foreground);
            job.wrap = egui::text::TextWrapping::truncate_at_width(128.0 - 4.0 - 16.0 - 4.0 - 22.0);
            let g = ui.fonts_mut(|fo| fo.layout_job(job));
            let chip = Rect::from_min_size(pos2(x, rect.center().y - 12.0), vec2(4.0 + 16.0 + 4.0 + g.size().x + 22.0, 24.0));
            ds::elevation::paint_outer(ui.painter(), chip, 12.0, &ds::elevation::edge(ds::is_dark(ui.ctx()), c));
            ui.painter().rect_filled(chip, 12.0, p.background);
            crate::avatar::paint(ui.ctx(), ui.painter(), Rect::from_center_size(pos2(chip.left() + 12.0, chip.center().y), Vec2::splat(16.0)), &f.person);
            ui.painter().galley(pos2(chip.left() + 24.0, chip.center().y - g.size().y / 2.0), g, p.foreground);
            let xr = Rect::from_center_size(pos2(chip.right() - 12.0, chip.center().y), Vec2::splat(20.0));
            let xb = ui.interact(xr, egui::Id::new("convo_search_person_x"), Sense::click()).on_hover_cursor(ptr);
            if xb.hovered() {
                ui.painter().circle_filled(xr.center(), 10.0, p.accent);
            }
            icons::paint(ui.painter(), Rect::from_center_size(xr.center(), Vec2::splat(12.0)), Icon::X, 12.0, if xb.hovered() { p.foreground } else { p.muted_fg });
            self.hits.insert("convo_search_person".into(), chip);
            if xb.ds_tooltip(trf("Tirar {name} da busca", &[("name", &first)])).clicked() {
                next.person.clear();
                refocus = true;
            }
            x = chip.right() + 6.0;
        }
        // the people button (icon-xs, -mr-1.5) and × before it while there is something to clear
        let people_r = Rect::from_center_size(pos2(rect.right() - 10.0 + 6.0 - 12.0, rect.center().y), Vec2::splat(24.0));
        let clear_r = (!f.text.is_empty() || !f.person.is_empty()).then(|| people_r.translate(vec2(-24.0 - 2.0, 0.0)));
        let text_end = clear_r.unwrap_or(people_r).left() - 4.0;
        let text_r = Rect::from_min_max(pos2(x, rect.top()), pos2(text_end.max(x + 20.0), rect.bottom()));
        // Backspace in an empty field takes the person out (before the field sees the key)
        if focused && f.text.is_empty() && !f.person.is_empty() && ui.input(|i| i.key_pressed(egui::Key::Backspace)) {
            next.person.clear();
        }
        let mut fui = ui.new_child(egui::UiBuilder::new().id_salt("convo_search_text").max_rect(text_r).layout(egui::Layout::left_to_right(egui::Align::Center)));
        fui.visuals_mut().weak_text_color = Some(p.muted_fg);
        let room_title = self.room.as_ref().filter(|r| r.room_id == room).map(|r| r.title.clone()).unwrap_or_default();
        let hint = match (f.person.is_empty(), self.is_conversation(&room) || room_title.is_empty()) {
            (false, _) => tr("Buscar palavras").to_string(),
            (true, true) => tr("Buscar na conversa").to_string(),
            // a room's field, on its bar's left (Rafael's mockups)
            (true, false) => trf("Buscar em {room}", &[("room", &room_title)]),
        };
        let edit = fui.add(
            egui::TextEdit::singleline(&mut next.text)
                .id(id)
                .hint_text(egui::RichText::new(hint).font(ds::body(ds::weight::REGULAR)).color(p.muted_fg))
                .font(ds::body(ds::weight::REGULAR))
                .text_color(p.foreground)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .desired_width(text_r.width()),
        );
        self.hits.insert("convo_search_text".into(), edit.rect);
        // Esc clears the words and the person, and leaves the field
        if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            next = Filter::default();
        }
        if let Some(cr) = clear_r {
            let b = ui.interact(cr, egui::Id::new("convo_search_clear"), Sense::click()).on_hover_cursor(ptr);
            if b.hovered() {
                ui.painter().rect_filled(cr, radius::MD, p.accent);
            }
            icons::paint(ui.painter(), Rect::from_center_size(cr.center(), Vec2::splat(14.0)), Icon::X, 14.0, if b.hovered() { p.foreground } else { p.muted_fg });
            self.hits.insert("convo_search_clear".into(), cr);
            if b.ds_tooltip(tr("Limpar busca")).clicked() {
                next = Filter::default();
            }
        }
        let pb = ui.interact(people_r, egui::Id::new("convo_search_people"), Sense::click()).on_hover_cursor(ptr);
        let open = ds::menu::is_open(ui.ctx(), pb.id);
        if pb.hovered() || open {
            ui.painter().rect_filled(people_r, radius::MD, p.accent);
        }
        let on = !f.person.is_empty() || pb.hovered() || open;
        icons::paint(ui.painter(), Rect::from_center_size(people_r.center(), Vec2::splat(14.0)), Icon::User, 14.0, if on { p.foreground } else { p.muted_fg });
        self.hits.insert("convo_search_people".into(), people_r);
        let pb = if open { pb } else { pb.ds_tooltip(tr("Filtrar por pessoa")) };
        let picked = self.person_menu(&pb, &room, &f.person, "convo_search_option_");
        if let Some(email) = picked {
            next.person = if next.person == email { String::new() } else { email };
            refocus = true;
        }
        if refocus {
            ui.memory_mut(|m| m.request_focus(id));
        }
        if next != f {
            self.convo_search_set(next);
        }
    }

    /// "Filtrar por pessoa"'s list under `button`: the room's members, you first, then by name; the one picked (the
    /// current one again takes them out). `hit` names each row for the probes.
    pub(crate) fn person_menu(&mut self, button: &egui::Response, room: &str, current: &str, hit: &str) -> Option<String> {
        let me = self.me_email();
        let mut people: Vec<(String, String)> = self
            .room
            .as_ref()
            .filter(|r| r.room_id == room)
            .map(|r| r.members.iter().map(|m| m.split_whitespace().next().unwrap_or("").to_string()).filter(|e| !e.is_empty()).collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter()
            .map(|e| (if e == me { self.name_of_full(&e) } else { self.name_of(&e) }, e))
            .collect();
        people.sort_by(|a, b| (a.1 != me).cmp(&(b.1 != me)).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        people.dedup_by(|a, b| a.1 == b.1);
        let mut picked = None;
        ds::menu::Dropdown::new(button).align(ds::float::Align::End).width(256.0).show(|menu| {
            for (name, email) in &people {
                let label = if *email == me { format!("{name} · {}", tr("Você")) } else { name.clone() };
                let r = menu.item(ds::menu::Item::new(label).current(current == email));
                self.hits.insert(format!("{hit}{email}"), r.rect);
                if r.clicked() {
                    picked = Some(email.clone());
                }
            }
        });
        picked
    }

    /// A room's person filter, at the top of its Search pane (the words are in the sidebar's field): the picked
    /// person as a chip with ×, then "Filtrar por pessoa" (user-01). The filter to set when it changed.
    fn room_person_row(&mut self, ui: &mut egui::Ui, room: &str, f: &Filter, p: &Palette) -> Option<Filter> {
        let mut next = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add_space(8.0);
            if !f.person.is_empty() {
                let first = if f.person == self.me_email() { tr("Você").to_string() } else { self.name_of(&f.person).split_whitespace().next().unwrap_or("").to_string() };
                let g = ui.painter().layout_no_wrap(first.clone(), ds::meta(), p.foreground);
                let (chip, _) = ui.allocate_exact_size(vec2(4.0 + 16.0 + 4.0 + g.size().x + 22.0, 24.0), Sense::hover());
                ui.painter().rect(chip, 12.0, p.background, egui::Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                crate::avatar::paint(ui.ctx(), ui.painter(), Rect::from_center_size(pos2(chip.left() + 12.0, chip.center().y), Vec2::splat(16.0)), &f.person);
                ui.painter().galley(pos2(chip.left() + 24.0, chip.center().y - g.size().y / 2.0), g, p.foreground);
                let xr = Rect::from_center_size(pos2(chip.right() - 12.0, chip.center().y), Vec2::splat(20.0));
                let xb = ui.interact(xr, egui::Id::new("room_search_person_x"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if xb.hovered() {
                    ui.painter().circle_filled(xr.center(), 10.0, p.accent);
                }
                icons::paint(ui.painter(), Rect::from_center_size(xr.center(), Vec2::splat(12.0)), Icon::X, 12.0, if xb.hovered() { p.foreground } else { p.muted_fg });
                self.hits.insert("room_search_person".into(), chip);
                if xb.ds_tooltip(trf("Tirar {name} da busca", &[("name", &first)])).clicked() {
                    next = Some(Filter { text: f.text.clone(), person: String::new() });
                }
            }
            let pb = ui.add(ds::button::Button::new(tr("Filtrar por pessoa")).leading(Icon::User).variant(ds::button::Variant::Ghost).size(ds::button::Size::Sm));
            self.hits.insert("room_search_people".into(), pb.rect);
            if let Some(email) = self.person_menu(&pb, room, &f.person, "room_search_option_") {
                next = Some(Filter { text: f.text.clone(), person: if f.person == email { String::new() } else { email } });
            }
        });
        next
    }

    /// Your own name as the members list shows it (name_of says "você" for you).
    fn name_of_full(&self, email: &str) -> String {
        match self.room.as_ref().and_then(|r| r.live.as_ref()) {
            Some(l) => l.name(email),
            None if !self.my_name.is_empty() && self.my_name != email => self.my_name.clone(),
            None => email.split('@').next().unwrap_or(email).to_string(),
        }
    }

    /// The Search pane (web RoomSearch): "N resultados", the hits, "Mostrar mais", or `empty_label`.
    pub(crate) fn convo_search_pane(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let room = self.room_id.clone().unwrap_or_default();
        let f = self.csearch.of(&room);
        if !active(&f) {
            return;
        }
        let local: Vec<Hit> = self
            .room
            .as_ref()
            .filter(|r| r.room_id == room)
            .map(|r| r.messages.iter().map(Hit::of).filter(|h| matches(h, &f)).collect())
            .unwrap_or_default();
        let hits = merge(&local, &self.csearch.remote, self.csearch.more);
        // a room's words come from its sidebar field: the person filter is here, over the results
        if !self.is_conversation(&room)
            && let Some(next) = self.room_person_row(ui, &room, &f, p)
        {
            self.convo_search_set(next);
        }
        let (loading, more, paging) = (self.csearch.loading, self.csearch.more, self.csearch.paging);
        // the status line (px-4 pt-3 pb-1, 12/600 muted) and its spinner while the server is asked
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
        let g = ui.painter().layout_no_wrap(count_label(hits.len(), more), ds::font(ds::META, ds::weight::SEMIBOLD), p.muted_fg);
        let at = pos2(line.left() + 8.0, line.bottom() - 4.0 - g.size().y);
        let gw = g.size().x;
        ui.painter().galley(at, g, p.muted_fg);
        if loading {
            let sr = Rect::from_center_size(pos2(at.x + gw + 8.0 + 6.0, at.y + 7.0), Vec2::splat(12.0));
            ui.put(sr, egui::Spinner::new().size(12.0).color(p.muted_fg));
        }
        self.hits.insert("convo_search_count".into(), line);
        ui.add_space(8.0);
        let titles: Vec<(String, String)> = self.room.as_ref().map(|r| r.epics.iter().map(|e| (e.id.clone(), e.title.clone())).collect()).unwrap_or_default();
        let mut go = None;
        for (k, h) in hits.iter().enumerate() {
            if let Some(to) = self.search_row(ui, h, &f.text, &titles, k == 0, p) {
                go = Some(to);
            }
            ui.add_space(4.0);
        }
        if more && !loading {
            ui.add_space(4.0);
            let r = ui
                .vertical_centered(|ui| {
                    ui.add_enabled(!paging, ds::button::Button::new(tr("Mostrar mais")).variant(ds::button::Variant::Ghost).size(ds::button::Size::Sm))
                })
                .inner;
            self.hits.insert("convo_search_more".into(), r.rect);
            if r.clicked()
                && let Some((generation, f, before)) = self.csearch.next_page()
            {
                self.convo_search_ask(generation, f, Some(before));
            }
        }
        if !loading && hits.is_empty() {
            // px-4 py-10 text-center: two lines at most, then "…"
            ui.add_space(40.0);
            let w = ui.available_width();
            let job = empty_job(&empty_label(crate::i18n::english(), &self.csearch.came_back), (w - 32.0).max(40.0), p.muted_fg);
            let g = ui.fonts_mut(|fo| fo.layout_job(job));
            let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
            self.hits.insert("convo_search_empty".into(), r);
            ui.painter().galley(pos2(r.center().x, r.top()), g, p.muted_fg);
        }
        if let Some((id, thread)) = go {
            self.jump_to(id, Some(thread).filter(|t| t != "main"));
        }
    }

    /// One hit (p-2.5 gap-3 rounded-lg, accent on hover): who wrote it, its time and thread, the line with the
    /// words marked (three lines at most). Its (id, thread) when clicked.
    fn search_row(&mut self, ui: &mut egui::Ui, h: &Hit, query: &str, titles: &[(String, String)], first: bool, p: &Palette) -> Option<(i64, String)> {
        let w = ui.available_width();
        let text_w = w - 10.0 - 32.0 - 12.0 - 10.0;
        let mark_bg = theme::mix(p.background, p.brand, 0.3);
        let mut job = egui::text::LayoutJob::default();
        for (piece, on) in marks(&h.line(), query) {
            let mut fmt = egui::TextFormat::simple(ds::body(ds::weight::REGULAR), p.foreground);
            fmt.line_height = Some(20.0);
            if on {
                fmt.background = mark_bg;
            }
            job.append(&piece, 0.0, fmt);
        }
        job.wrap = egui::text::TextWrapping { max_width: text_w, max_rows: 3, break_anywhere: false, overflow_character: Some('…') };
        let body = ui.fonts_mut(|fo| fo.layout_job(job));
        let head_h = 20.0;
        let height = 10.0 + head_h + 2.0 + body.size().y.max(20.0) + 10.0;
        let (rect, resp) = ui.allocate_exact_size(vec2(w, height), Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        if first {
            self.hits.insert("convo_search_hit".into(), rect);
        }
        if resp.hovered() {
            ui.painter().rect_filled(rect, radius::LG, p.accent);
        }
        let face = Rect::from_min_size(rect.min + vec2(10.0, 10.0), Vec2::splat(32.0));
        if h.author == "ai" {
            ui.painter().rect_filled(face, radius::MD, p.muted);
            ui.painter().text(face.center(), Align2::CENTER_CENTER, "✦", egui::FontId::proportional(16.0), p.foreground);
        } else if h.by_agent {
            let (glyph, bg, fg) = theme::agent_glyph(h.agent.as_deref().unwrap_or(""), p);
            ui.painter().rect_filled(face, radius::MD, bg);
            ui.painter().text(face.center(), Align2::CENTER_CENTER, glyph, egui::FontId::proportional(16.0), fg);
            let corner = face.right_bottom() + vec2(2.0, 2.0) - vec2(8.0, 8.0);
            ui.painter().circle_filled(corner, 10.0, p.background);
            crate::avatar::paint(ui.ctx(), ui.painter(), Rect::from_center_size(corner, Vec2::splat(16.0)), &h.author);
        } else {
            crate::avatar::paint(ui.ctx(), ui.painter(), face, &h.author);
        }
        // the name (14/600), the time (12, muted), "› thread"
        let x0 = face.right() + 12.0;
        let name = if h.author == "ai" {
            "@vibe".to_string()
        } else if h.by_agent {
            crate::mention::agent_of_person(h.agent.as_deref().unwrap_or("agent"), &h.author, &self.name_of_full(&h.author))
        } else if h.author == self.me_email() {
            self.name_of_full(&h.author)
        } else {
            self.name_of(&h.author)
        };
        let time = crate::live_ui::ago(h.ts);
        let thread = (h.thread != "main").then(|| titles.iter().find(|t| t.0 == h.thread).map(|t| format!("› {}", t.1))).flatten();
        let tg = ui.painter().layout_no_wrap(time, ds::meta(), p.muted_fg);
        let ink = if h.by_agent && h.author != "ai" { theme::agent_name(h.agent.as_deref().unwrap_or(""), p) } else { p.foreground };
        let mut nj = egui::text::LayoutJob::simple_singleline(name, ds::body(ds::weight::SEMIBOLD), ink);
        nj.wrap = egui::text::TextWrapping::truncate_at_width((rect.right() - 10.0 - x0 - tg.size().x - 8.0).max(40.0));
        let ng = ui.fonts_mut(|fo| fo.layout_job(nj));
        let cy = rect.top() + 10.0 + head_h / 2.0;
        let nw = ng.size().x;
        ui.painter().galley(pos2(x0, cy - ng.size().y / 2.0), ng, p.foreground);
        let tx = x0 + nw + 8.0;
        let tw = tg.size().x;
        ui.painter().galley(pos2(tx, cy - tg.size().y / 2.0), tg, p.muted_fg);
        if let Some(t) = thread {
            let left = rect.right() - 10.0 - (tx + tw + 8.0);
            if left > 24.0 {
                let mut tj = egui::text::LayoutJob::simple_singleline(t, ds::meta(), p.muted_fg);
                tj.wrap = egui::text::TextWrapping::truncate_at_width(left);
                let g = ui.fonts_mut(|fo| fo.layout_job(tj));
                ui.painter().galley(pos2(tx + tw + 8.0, cy - g.size().y / 2.0), g, p.muted_fg);
            }
        }
        ui.painter().galley(pos2(x0, rect.top() + 10.0 + head_h + 2.0), body, p.foreground);
        resp.clicked().then(|| (h.id, h.thread.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hit(id: i64, author: &str, text: &str) -> Hit {
        Hit { id, thread: "main".into(), author: author.into(), by_agent: false, agent: None, ts: 0, text: text.into(), files: vec![], deleted: false }
    }

    fn filter(text: &str, person: &str) -> Filter {
        Filter { text: text.into(), person: person.into() }
    }

    #[test]
    fn a_search_needs_a_word_of_two_letters_or_a_person() {
        assert!(!active(&filter("", "")));
        assert!(!active(&filter(" a  b ", "")));
        assert!(active(&filter("ok", "")));
        assert!(active(&filter("", "bia@x.test")));
        assert_eq!(words("Ação  é  Deploy"), ["acao", "deploy"]);
    }

    #[test]
    fn every_word_matches_accents_and_case_ignored() {
        assert!(matches_query("Subi a VERSÃO nova do app", "versao app"));
        assert!(!matches_query("Subi a versão nova", "versao login"));
        assert!(!matches_query("qualquer coisa", "a"));
    }

    #[test]
    fn a_person_lists_only_their_own_messages() {
        let f = filter("", "bia@x.test");
        assert!(matches(&hit(1, "bia@x.test", "oi"), &f));
        assert!(!matches(&hit(2, "caio@x.test", "oi"), &f));
        let mut agent = hit(3, "bia@x.test", "feito");
        agent.by_agent = true;
        assert!(!matches(&agent, &f), "her agent's line is not hers");
        assert!(!matches(&hit(4, "bia@x.test", "  "), &f), "nothing to show");
        let mut file = hit(5, "bia@x.test", "");
        file.files = vec!["print.png".into()];
        assert!(matches(&file, &f));
        assert!(matches(&file, &filter("print", "")), "a file's name is searched too");
        let mut gone = hit(6, "bia@x.test", "oi");
        gone.deleted = true;
        assert!(!matches(&gone, &f));
        assert!(matches(&hit(7, "bia@x.test", "deploy ok"), &filter("deploy", "bia@x.test")));
        assert!(!matches(&hit(8, "caio@x.test", "deploy ok"), &filter("deploy", "bia@x.test")));
    }

    #[test]
    fn the_list_is_newest_first_each_once_and_waits_for_older_pages() {
        let local = vec![hit(9, "a", "x"), hit(5, "a", "x"), hit(2, "a", "x")];
        let remote = vec![hit(9, "a", "x"), hit(7, "a", "x"), hit(4, "a", "x")];
        let ids = |v: Vec<Hit>| v.iter().map(|h| h.id).collect::<Vec<_>>();
        // more pages: the loaded 2 is older than the server's last page (4), so it waits for it
        assert_eq!(ids(merge(&local, &remote, true)), [9, 7, 5, 4]);
        assert_eq!(ids(merge(&local, &remote, false)), [9, 7, 5, 4, 2]);
        assert_eq!(ids(merge(&local, &[], true)), [9, 5, 2]);
    }

    #[test]
    fn the_pane_opens_and_gives_the_column_back() {
        let s = Some("search");
        // a DM with Arquivos open: the search takes the pane, clearing it gives Arquivos back
        let step = pane_step(true, true, &Some("files"), &s, None, None);
        assert_eq!(step, Step::Open((true, Some("files"))));
        assert_eq!(pane_step(true, true, &s, &s, None, Some(&(true, Some("files")))), Step::None, "typing more keeps it");
        assert_eq!(pane_step(false, true, &s, &s, None, Some(&(true, Some("files")))), Step::Restore(Some("files")));
        // no pane before: back to the doc's place, hidden
        assert_eq!(pane_step(false, true, &s, &s, None, Some(&(false, Some("files")))), Step::Close(Some("files")));
        assert_eq!(pane_step(false, true, &s, &s, None, None), Step::Close(None));
        // another pane picked while searching: clearing leaves it alone
        assert_eq!(pane_step(false, true, &Some("files"), &s, None, Some(&(true, None))), Step::None);
    }

    #[test]
    fn the_words_are_marked_accents_and_case_ignored() {
        assert_eq!(
            marks("Deploy da Versão nova", "versao deploy"),
            [("Deploy".to_string(), true), (" da ".into(), false), ("Versão".into(), true), (" nova".into(), false)]
        );
        assert_eq!(marks("oi", "a"), [("oi".to_string(), false)]);
        assert_eq!(marks("aaa", "aa"), [("aaa".to_string(), true)]);
    }

    #[test]
    fn the_server_answer_and_its_path() {
        let v = json!({"messages": [{"id": 12, "thread": "e1", "topic": null, "author": "bia@x.test", "by_agent": true, "via": "claude",
            "agent_name": "claude-2", "ts": 5, "files": [{"id": "f", "name": "a.pdf"}], "snippet": "o deploy"}], "more": true});
        let (hits, more) = parse(&v);
        assert!(more);
        assert_eq!(hits[0].id, 12);
        assert_eq!(hits[0].thread, "e1");
        assert_eq!(hits[0].agent.as_deref(), Some("claude-2"));
        assert_eq!(hits[0].files, ["a.pdf"]);
        assert_eq!(path("dm1", &filter(" o deploy ", "bia@x.test"), Some(40)), "/api/books/dm1/search?q=o%20deploy&from=bia%40x.test&before=40");
        assert_eq!(path("g1", &filter("", "c@x"), None), "/api/books/g1/search?from=c%40x");
    }

    #[test]
    fn the_count_reads_like_the_webs() {
        assert_eq!(count_label(1, false), tr("1 resultado"));
        assert_eq!(count_label(3, false), trf("{n} resultados", &[("n", "3")]));
        assert_eq!(count_label(20, true), trf("{n}+ resultados", &[("n", "20")]));
    }

    #[test]
    fn a_new_question_asks_after_the_debounce_and_drops_old_answers() {
        let t0 = Instant::now();
        let mut s = Search::default();
        s.set("dm1", filter("de", ""), t0);
        assert!(s.loading);
        assert_eq!(s.due_now(t0), None, "still typing");
        s.set("dm1", filter("deploy", ""), t0);
        let g = s.generation;
        let (asked, f) = s.due_now(t0 + DEBOUNCE).expect("asked");
        assert_eq!((asked, f.text.as_str()), (g, "deploy"));
        // Outer spaces while the first page is in flight keep its generation and response.
        s.set("dm1", filter(" deploy ", ""), t0 + DEBOUNCE);
        assert_eq!(s.generation, g);
        assert!(s.loading && s.due.is_none());
        assert_eq!(s.filter.text, " deploy ");
        // a trailing space is the same question: nothing dropped, nothing asked again
        s.answered(g, false, Ok(json!({"messages": [{"id": 3, "author": "a", "snippet": "deploy"}], "more": true})));
        s.set("dm1", filter("deploy ", ""), t0);
        assert_eq!((s.remote.len(), s.due), (1, None));
        // a page
        let (pg, _, before) = s.next_page().expect("more");
        assert_eq!(before, 3);
        assert!(s.next_page().is_none(), "one page at a time");
        s.answered(pg, true, Ok(json!({"messages": [{"id": 1, "author": "a", "snippet": "deploy"}], "more": false})));
        assert_eq!(s.remote.iter().map(|h| h.id).collect::<Vec<_>>(), [3, 1]);
        assert!(!s.more && !s.paging);
        // an old search's answer is dropped
        s.set("dm1", filter("login", ""), t0);
        s.answered(g, false, Ok(json!({"messages": [{"id": 9, "author": "a", "snippet": "x"}], "more": false})));
        assert!(s.remote.is_empty() && s.loading);
        // emptied: nothing to ask
        s.set("dm1", filter("", ""), t0);
        assert!(!s.loading && s.due.is_none());
        // the search is its room's
        s.set("dm1", filter("ok", ""), t0);
        assert_eq!(s.of("dm2"), Filter::default());
        assert_eq!(s.of("dm1").text, "ok");
    }

    #[test]
    fn the_empty_line_names_the_words_of_the_search_that_came_back() {
        let pt = |f: &Filter| empty_label(false, f);
        let en = |f: &Filter| empty_label(true, f);
        // words (with a person too): the term, trimmed, in typographic quotes (U+201C, U+201D)
        assert_eq!(pt(&filter("boleto", "")), "Nada encontrado para \u{201C}boleto\u{201D}");
        assert_eq!(en(&filter("boleto", "")), "Nothing found for \u{201C}boleto\u{201D}");
        assert_eq!(pt(&filter("  boleto  ", "bia@x.test")), "Nada encontrado para “boleto”");
        assert_eq!(en(&filter("boleto", "bia@x.test")), "Nothing found for “boleto”");
        // a person alone: the room's line
        assert_eq!(pt(&filter("", "bia@x.test")), "Nada encontrado nesta sala");
        assert_eq!(en(&filter("   ", "bia@x.test")), "Nothing found in this room");
        // words as the server's: a word of two letters or more; a person and "a" or "a b" is a person alone
        assert_eq!(pt(&filter(" b ", "bia@x.test")), "Nada encontrado nesta sala");
        assert_eq!(en(&filter("é", "bia@x.test")), "Nothing found in this room");
        assert_eq!(pt(&filter("a b", "bia@x.test")), "Nada encontrado nesta sala");
        assert_eq!(en(&filter(" a b ", "bia@x.test")), "Nothing found in this room");
        assert_eq!(pt(&filter(" pi ", "bia@x.test")), "Nada encontrado para “pi”");
        assert_eq!(en(&filter("ão", "")), "Nothing found for “ão”");
        // the term shown is the whole trimmed text, one-letter words too
        assert_eq!(pt(&filter(" a boleto ", "bia@x.test")), "Nada encontrado para “a boleto”");
        assert_eq!(en(&filter("a boleto", "")), "Nothing found for “a boleto”");
        // what was typed stays text: no second fill, no format, no markup
        assert_eq!(pt(&filter("%s {q} <b>x</b> “a”", "")), "Nada encontrado para “%s {q} <b>x</b> “a””");
        assert_eq!(en(&filter("{n}", "")), "Nothing found for “{n}”");
        // the words of the search that came back, not the field's while a newer one is on its way
        let t0 = Instant::now();
        let mut s = Search::default();
        s.set("r1", filter("boleto ", ""), t0);
        let (g, _) = s.due_now(t0 + DEBOUNCE).expect("asked");
        s.answered(g, false, Ok(json!({"messages": [], "more": false})));
        assert_eq!(s.came_back, filter("boleto", ""));
        s.set("r1", filter("boletos", ""), t0);
        assert_eq!(pt(&s.came_back), "Nada encontrado para “boleto”", "unchanged until the new answer");
        let (g, _) = s.due_now(t0 + DEBOUNCE).expect("asked");
        s.answered(g, false, Err("offline".into()));
        assert_eq!(pt(&s.came_back), "Nada encontrado para “boletos”", "a failed ask came back too");
        // no server: the loaded matches answer the field
        s.set("r1", filter("pix", "bia@x.test"), t0);
        s.offline();
        assert_eq!(s.came_back, filter("pix", "bia@x.test"));
        // two lines at most, then "…", in the pane's width
        let job = empty_job("x", 200.0, egui::Color32::GRAY);
        assert_eq!((job.wrap.max_rows, job.wrap.max_width, job.wrap.overflow_character), (2, 200.0, Some('…')));
        assert_eq!(job.halign, egui::Align::Center);
    }
}
