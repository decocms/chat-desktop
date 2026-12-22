//! The search of a room, a DM, a group or the Inbox, as the web's (web/features/chat/roomSearch.ts, RoomSearch.svelte;
//! decocms/chat#1414, #1429): its words come from the sidebar top bar's field (main.rs `sidebar_search_field`, opened by
//! 🔍, the bar's last button, or "/"); no top bar has a search field any more (`convo_search_field` is not drawn).
//! Typing two letters or picking a person opens the Search pane beside the chat; clearing it gives the column back as it
//! was (the pane open before, or none). The pane's top row holds the person filter ("Filtrar por pessoa", the chip with
//! ×), then the matches this room has loaded and the server's pages of the conversation
//! (`GET /api/books/<id>/search?q=&from=&before=` as the person, 300 ms after typing stops), newest first, with the
//! words marked, "N resultados", "Mostrar mais" and, when nothing came back, "Nada encontrado para “<words>”" (the
//! words of the search that came back empty; "Nada encontrado nesta sala" with a person alone); a click jumps to the
//! message (jump.rs). Esc and × close the field and end the search. The search belongs to its conversation: another
//! room starts without it.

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
    /// The agent's seat (`a_…`): its own picture, when the room's roster has one (web RoomSearch agentPicture).
    pub agent_id: Option<String>,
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
            agent_id: m.agent_id.clone(),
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
                        agent_id: m["agent_id"].as_str().filter(|a| !a.is_empty()).map(String::from),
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
    /// The last ask failed: Some(None) the first page, Some(Some(before)) "Mostrar mais" (web InboxSearchResults
    /// `failure`: "Tentar de novo" asks it again).
    pub failure: Option<Option<i64>>,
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
        self.failure = None;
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

    /// "Tentar de novo": the failed ask again, (generation, filter, before); None while another is on its way.
    pub fn retry(&mut self) -> Option<(u64, Filter, Option<i64>)> {
        if self.loading || self.paging {
            return None;
        }
        let before = self.failure.take()?;
        if before.is_some() {
            self.paging = true;
        } else {
            self.loading = true;
        }
        Some((self.generation, self.filter.asked(), before))
    }

    /// The server answered the ask of `generation` (a page: `page`). An old search's answer is dropped; a failed one
    /// keeps what the list has and is marked (`failure`).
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
        let Ok(v) = r else {
            self.failure = Some(if page { self.remote.iter().map(|h| h.id).min() } else { None });
            return;
        };
        self.failure = None;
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
        self.failure = None;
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
        ctx.animate_value_with_time(egui::Id::new((FIELD_ID, "w")), field_width(focused, !f.person.is_empty()) + extra, if crate::ds::motion::reduce_motion() { 0.0 } else { 0.15 }) + 8.0
    }

    /// The search changed: kept for this conversation, and the Search pane opened or given back (pane_step).
    pub(crate) fn convo_search_set(&mut self, next: Filter) {
        let room = self.room_id.clone().unwrap_or_default();
        self.convo_search_set_in(&room, next, true);
    }

    /// The search of `room` changed. `pane`: its results go to the Search pane beside the chat (a room's, a DM's);
    /// the Inbox's draw in the sidebar instead (`inbox_search_results`, web InboxSearchResults) and leave the pane be.
    pub(crate) fn convo_search_set_in(&mut self, room: &str, next: Filter, pane: bool) {
        self.csearch.set(room, next, Instant::now());
        if !self.live {
            self.csearch.offline();
        }
        if !pane {
            return;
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
            ds::elevation::paint_outer(ui.painter(), chip, radius::FULL, &ds::elevation::edge(ds::is_dark(ui.ctx()), c));
            ui.painter().rect_filled(chip, radius::FULL, p.background);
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
                ui.painter().rect(chip, radius::FULL, p.background, egui::Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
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
        // every search's words come from its sidebar's field now (web #1414): the person filter is here, over the results
        if let Some(next) = self.room_person_row(ui, &room, &f, p)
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
            ui.put(sr, crate::ds::spinner::Spinner::new().size(12.0).color(p.muted_fg));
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

    /// The Inbox's search results in the sidebar, in place of its list (web InboxSearchResults, decocms/chat#1429).
    /// `inbox` is the Inbox room: it is the one searched, even beside a thread the Inbox opened. The threads of the
    /// list whose title matches (newest first; none with a person picked), then the message hits (the loaded ones
    /// merged with the server's pages), "Mostrar mais", or the empty line. A thread opens beside the list as from the
    /// list; a message jumps into the Inbox room. No Search pane.
    pub(crate) fn inbox_search_results(&mut self, ui: &mut egui::Ui, list: Rect, inbox: &str, p: &Palette) {
        let f = self.csearch.of(inbox);
        let mut lui = ui.new_child(egui::UiBuilder::new().id_salt("inbox_search_results").max_rect(list));
        lui.set_clip_rect(list.intersect(ui.clip_rect()));
        let w = list.width();
        let muted = |ui: &mut egui::Ui, text: String, hit: &str, hits: &mut std::collections::HashMap<String, Rect>| {
            // px-3 py-6 text-center, 13 px muted
            ui.add_space(24.0);
            let job = empty_job(&text, (w - 24.0).max(40.0), p.muted_fg);
            let g = ui.fonts_mut(|fo| fo.layout_job(job));
            let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
            hits.insert(hit.into(), r);
            ui.painter().galley(pos2(r.center().x, r.top()), g, p.muted_fg);
        };
        if !active(&f) {
            muted(&mut lui, tr("Busque por título de thread ou texto de mensagem.").into(), "inbox_search_hint", &mut self.hits);
            return;
        }
        let text = f.text.trim().to_string();
        let mut threads: Vec<crate::inbox::InboxThread> = if !text.is_empty() && f.person.is_empty() {
            let all = self.inbox.data.as_ref().and_then(|d| d.for_you.clone()).unwrap_or_default();
            all.into_iter().filter(|t| matches_query(&t.title, &text)).collect()
        } else {
            Vec::new()
        };
        threads.sort_by(|a, b| b.ts.total_cmp(&a.ts));
        let room = self.room.as_ref().filter(|r| r.room_id == inbox);
        let local: Vec<Hit> = room.map(|r| r.messages.iter().map(Hit::of).filter(|h| matches(h, &f)).collect()).unwrap_or_default();
        // "mensagem em <thread>": the Inbox room's threads (its own list when it is open, else the Inbox's rows), and
        // the room's name for its main chat (web threadName)
        let for_you: Vec<crate::inbox::InboxThread> =
            self.inbox.data.as_ref().and_then(|d| d.for_you.as_ref()).map(|all| all.iter().filter(|t| t.book_id == inbox).cloned().collect()).unwrap_or_default();
        let mut titles: Vec<(String, String)> = room.map(|r| r.epics.iter().map(|e| (e.id.clone(), e.title.clone())).collect()).unwrap_or_default();
        titles.extend(for_you.iter().map(|t| (t.thread.clone(), t.title.clone())));
        let main_title = room.map(|r| r.title.clone()).filter(|t| !t.is_empty()).or_else(|| for_you.first().map(|t| t.room.clone())).unwrap_or_else(|| "main".into());
        titles.push(("main".into(), main_title));
        let hits = merge(&local, &self.csearch.remote, self.csearch.more);
        let (loading, more, paging, failure) = (self.csearch.loading, self.csearch.more, self.csearch.paging, self.csearch.failure.is_some());
        let current = match (&self.room_id, &self.view) {
            (Some(r), crate::View::Epic(t)) => Some((r.clone(), t.clone())),
            _ => None,
        };
        let mut open: Option<(String, String)> = None;
        let mut go: Option<(i64, String)> = None;
        let mut page = false;
        let mut retry = false;
        let mark_bg = theme::mix(p.background, p.warning, 0.2);
        egui::ScrollArea::vertical().id_salt("inbox_search_scroll").auto_shrink([false, false]).show(&mut lui, |ui| {
            if threads.is_empty() && hits.is_empty() {
                if loading {
                    // the list's own skeleton, three rows (web InboxSkeleton rows={3})
                    let (r, _) = ui.allocate_exact_size(vec2(w, 3.0 * crate::skeleton::INBOX_ROW), Sense::hover());
                    self.hits.insert("inbox_search_skeleton".into(), r);
                    crate::skeleton::inbox_rows(ui.painter(), r.left(), r.right(), r.top(), 3, crate::skeleton::ink(ui.ctx(), p));
                } else if !failure {
                    let line = if text.is_empty() { tr("Nenhum resultado").to_string() } else { trf("Nada para “{q}”", &[("q", &text)]) };
                    muted(ui, line, "inbox_search_empty", &mut self.hits);
                }
            } else {
                // a section's head (px-3 pt-2 pb-0.5, 11/500 uppercase muted, its count at the end)
                let head = |ui: &mut egui::Ui, label: &str, n: usize, spin: bool| {
                    let (r, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
                    let y = r.bottom() - 2.0 - 8.0;
                    let font = ds::font(crate::ds::text::XS2.size, ds::weight::MEDIUM);
                    ui.painter().text(pos2(r.left() + 12.0, y), Align2::LEFT_CENTER, label, font, p.muted_fg);
                    ui.painter().text(pos2(r.right() - 12.0, y), Align2::RIGHT_CENTER, n.to_string(), ds::font(crate::ds::text::XS2.size, ds::weight::REGULAR), p.muted_fg);
                    if spin {
                        let sr = Rect::from_center_size(pos2(r.right() - 12.0 - 24.0, y), Vec2::splat(10.0));
                        ui.put(sr, crate::ds::spinner::Spinner::new().size(10.0).color(p.muted_fg));
                    }
                };
                if !threads.is_empty() {
                    head(ui, tr("THREADS"), threads.len(), false);
                    for (k, t) in threads.iter().enumerate() {
                        // px-3 py-2, 13/500 title with the words marked, its time (11, muted) at the end
                        let (rect, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        if k == 0 {
                            self.hits.insert("inbox_search_thread".into(), rect);
                        }
                        let bg = rect.shrink2(vec2(4.0, 2.0));
                        let here = current.as_ref().is_some_and(|(r, th)| *r == t.book_id && *th == t.thread);
                        if here {
                            ui.painter().rect_filled(bg, radius::LG, p.sidebar_accent);
                        } else if resp.hovered() {
                            ui.painter().rect_filled(bg, radius::LG, p.sidebar_accent.gamma_multiply(0.7));
                        }
                        let time = if t.ts > 0.0 { crate::live_ui::ago(t.ts as i64) } else { String::new() };
                        let tg = ds::tabular(ui.painter(), time, ds::font(crate::ds::text::XS2.size, ds::weight::REGULAR), p.muted_fg);
                        let mut job = egui::text::LayoutJob::default();
                        for (piece, on) in marks(&t.title, &text) {
                            let mut fmt = egui::TextFormat::simple(ds::font(crate::ds::text::SM.size, ds::weight::MEDIUM), p.foreground);
                            if on {
                                fmt.background = mark_bg;
                            }
                            job.append(&piece, 0.0, fmt);
                        }
                        job.wrap = egui::text::TextWrapping::truncate_at_width((w - 24.0 - tg.size().x - 10.0).max(40.0));
                        let g = ui.fonts_mut(|fo| fo.layout_job(job));
                        ui.painter().galley(pos2(rect.left() + 12.0, rect.center().y - g.size().y / 2.0), g, p.foreground);
                        ui.painter().galley(pos2(rect.right() - 12.0 - tg.size().x, rect.center().y - tg.size().y / 2.0), tg, p.muted_fg);
                        if resp.clicked() {
                            open = Some((t.book_id.clone(), t.thread.clone()));
                        }
                    }
                }
                if !hits.is_empty() {
                    head(ui, tr("MENSAGENS"), hits.len(), loading);
                    for (k, h) in hits.iter().enumerate() {
                        if let Some(to) = self.inbox_hit_row(ui, w, h, &text, &titles, mark_bg, k == 0, p) {
                            go = Some(to);
                        }
                    }
                }
            }
            if failure {
                // flex-col items-center gap-2 px-3 py-4: the line (13, muted) over an outline "Tentar de novo"
                ui.add_space(16.0);
                let job = empty_job(tr("Não foi possível buscar no histórico."), (w - 24.0).max(40.0), p.muted_fg);
                let g = ui.fonts_mut(|fo| fo.layout_job(job));
                let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
                self.hits.insert("inbox_search_error".into(), r);
                ui.painter().galley(pos2(r.center().x, r.top()), g, p.muted_fg);
                ui.add_space(8.0);
                let b = ui
                    .vertical_centered(|ui| ui.add(ds::button::Button::new(tr("Tentar de novo")).variant(ds::button::Variant::Outline).size(ds::button::Size::Sm)))
                    .inner;
                self.hits.insert("inbox_search_retry".into(), b.rect);
                retry = b.clicked();
                ui.add_space(16.0);
            } else if more && !loading {
                ui.add_space(8.0);
                let r = ui
                    .vertical_centered(|ui| {
                        ui.add_enabled(!paging, ds::button::Button::new(tr("Mostrar mais")).variant(ds::button::Variant::Ghost).size(ds::button::Size::Sm))
                    })
                    .inner;
                self.hits.insert("inbox_search_more".into(), r.rect);
                page = r.clicked();
                ui.add_space(8.0);
            }
        });
        if page && let Some((generation, f, before)) = self.csearch.next_page() {
            self.convo_search_ask(generation, f, Some(before));
        }
        if retry && let Some((generation, f, before)) = self.csearch.retry() {
            self.convo_search_ask(generation, f, before);
        }
        if let Some((room, thread)) = open {
            // as a click in the list: it opens beside the list, the sidebar stays the Inbox's (and its search)
            self.smart.beside = (thread != "main").then(|| room.clone());
            self.open_room_at(&room, &thread);
        }
        if let Some((id, thread)) = go {
            let thread = Some(thread).filter(|t| t != "main");
            if self.room_id.as_deref() == Some(inbox) {
                self.jump_to(id, thread);
            } else {
                // beside a thread: into the Inbox room, then to the message once its list is there
                self.open_room_at(inbox, thread.as_deref().unwrap_or("main"));
                self.jump = Some(crate::jump::Jump::new(id, thread).in_room(Some(inbox.to_string())));
            }
        }
    }

    /// One message hit of the Inbox's search (web InboxSearchResults' row, px-3 py-2 gap-2.5): a muted tile with the
    /// message icon, "author: text" (12.5, the words marked) with its time, then "mensagem em <thread>" (11).
    /// Its (id, thread) when clicked.
    #[allow(clippy::too_many_arguments)]
    fn inbox_hit_row(&mut self, ui: &mut egui::Ui, w: f32, h: &Hit, query: &str, titles: &[(String, String)], mark_bg: egui::Color32, first: bool, p: &Palette) -> Option<(i64, String)> {
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 52.0), Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        if first {
            self.hits.insert("inbox_search_hit".into(), rect);
        }
        if resp.hovered() {
            ui.painter().rect_filled(rect.shrink2(vec2(4.0, 2.0)), radius::LG, p.sidebar_accent.gamma_multiply(0.7));
        }
        let tile = Rect::from_min_size(rect.min + vec2(12.0, 8.0), Vec2::splat(32.0));
        ui.painter().rect_filled(tile, radius::LG, p.muted);
        crate::icons::paint(ui.painter(), Rect::from_center_size(tile.center(), Vec2::splat(15.0)), crate::icons::Icon::MessageCircle, 15.0, p.muted_fg);
        let x0 = tile.right() + 10.0;
        let right = rect.right() - 12.0;
        // who: "Você" (not your agent's), a bot's or agent's name ("Webhook"), else the person's
        let who = if h.author == "ai" {
            crate::api::CHAT_NAME.to_string()
        } else if h.by_agent {
            h.agent.clone().unwrap_or_else(|| tr("Webhook").to_string())
        } else if h.author == self.me_email() {
            tr("Você").to_string()
        } else {
            self.name_of(&h.author)
        };
        let tg = ui.painter().layout_no_wrap(crate::live_ui::ago(h.ts), ds::font(crate::ds::text::XS2.size, ds::weight::REGULAR), p.muted_fg);
        let mut job = egui::text::LayoutJob::default();
        job.append(&format!("{who}: "), 0.0, egui::TextFormat::simple(ds::font(crate::ds::text::XS.size, ds::weight::MEDIUM), p.foreground));
        for (piece, on) in marks(&h.line().replace('\n', " "), query) {
            let mut fmt = egui::TextFormat::simple(ds::font(crate::ds::text::XS.size, ds::weight::REGULAR), p.foreground);
            if on {
                fmt.background = mark_bg;
            }
            job.append(&piece, 0.0, fmt);
        }
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - x0 - tg.size().x - 6.0).max(40.0));
        let g = ui.fonts_mut(|fo| fo.layout_job(job));
        let cy = tile.top() + 9.0;
        ui.painter().galley(pos2(x0, cy - g.size().y / 2.0), g, p.foreground);
        ui.painter().galley(pos2(right - tg.size().x, cy - tg.size().y / 2.0), tg, p.muted_fg);
        let thread = titles.iter().find(|t| t.0 == h.thread).map_or(h.thread.clone(), |t| t.1.clone());
        let mut job = egui::text::LayoutJob::default();
        job.append(&format!("{} ", tr("mensagem em")), 0.0, egui::TextFormat::simple(ds::font(crate::ds::text::XS2.size, ds::weight::REGULAR), p.muted_fg));
        job.append(&thread, 0.0, egui::TextFormat::simple(ds::font(crate::ds::text::XS2.size, ds::weight::MEDIUM), p.foreground));
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - x0).max(40.0));
        let g = ui.fonts_mut(|fo| fo.layout_job(job));
        ui.painter().galley(pos2(x0, cy + 9.0 + 2.0 + 8.0 - g.size().y / 2.0), g, p.foreground);
        resp.clicked().then(|| (h.id, h.thread.clone()))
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
        if h.by_agent && h.author != "ai" {
            let pic = self.room_id.as_deref().and_then(|room| crate::mention::agent_picture(room, h.agent_id.as_deref()));
            if !pic.is_some_and(|pic| crate::avatar::paint_picture(ui.ctx(), ui.painter(), face, &pic, radius::MD)) {
                let (glyph, bg, fg) = theme::agent_glyph(h.agent.as_deref().unwrap_or(""), p);
                ui.painter().rect_filled(face, radius::MD, bg);
                ui.painter().text(face.center(), Align2::CENTER_CENTER, glyph, egui::FontId::proportional(16.0), fg);
            }
            let corner = face.right_bottom() + vec2(2.0, 2.0) - vec2(8.0, 8.0);
            ui.painter().circle_filled(corner, 10.0, p.background);
            crate::avatar::paint(ui.ctx(), ui.painter(), Rect::from_center_size(corner, Vec2::splat(16.0)), &h.author);
        } else {
            crate::avatar::paint(ui.ctx(), ui.painter(), face, &h.author);
        }
        // the name (14/600), the time (12, muted), "› thread"
        let x0 = face.right() + 12.0;
        let name = if h.author == "ai" {
            crate::api::CHAT_NAME.into()
        } else if h.by_agent {
            crate::mention::agent_of_person(h.agent.as_deref().unwrap_or("agent"), &h.author, &self.name_of_full(&h.author))
        } else if h.author == self.me_email() {
            self.name_of_full(&h.author)
        } else {
            self.name_of(&h.author)
        };
        let time = crate::live_ui::ago(h.ts);
        let thread = (h.thread != "main").then(|| titles.iter().find(|t| t.0 == h.thread).map(|t| format!("› {}", t.1))).flatten();
        let tg = ds::tabular(ui.painter(), time, ds::meta(), p.muted_fg);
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
