//! ⌘K (the web's SearchPalette.svelte + search.ts): a dialog 12% from the top, 640 wide, a 56 px search row, results
//! grouped as Salas and Mensagens diretas (your /api/me rooms whose title or folder holds the query, 12 at most, rooms
//! then DMs, at once), Threads and Nas conversas (`GET /api/search?q=` as the person, 250 ms after typing stops, 2+
//! characters; the CLI's `search` tool without a person session), the query in bold (`mark`), ↑↓ to move, ↵ to open,
//! Esc to close. A message opens its thread at that message (`#m<id>`). With nothing typed, Recentes comes first: the
//! last three places you had on screen (recent.rs). A link to a room of this app pasted there is the one row (links.rs
//! `pasted`): Enter goes to its room, thread, message, doc, file or app, and its text is not searched. A room's row
//! ends with its star (web FavoriteStar). The rail's "Outras salas (N)" opens it with `only` those rooms (web search.ts
//! `only`, decocms/chat#1592): one group named like the chip, every match (no cap, no recents, no server search), each
//! row with "Ligar agent" (the room header's switch, `POST /api/books/:id/claude`) or "✓ Ligado" when your agent is on.

use crate::ds::radius;
use crate::ds::tooltip::{DsTooltip, Side};
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::jobs::Job;
use crate::links;
use crate::recent::Place;
use crate::theme::Palette;
use crate::App;
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align2, Frame, Key, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// ⌘K's surface: `card` fill, radius 16, one 1 px `border`. The pinned rooms' panel (convos.rs) wears it too.
pub fn frame(p: &Palette) -> Frame {
    Frame::new().fill(p.card).corner_radius(radius::SURFACE).stroke(Stroke::new(1.0, p.border))
}

#[derive(Default)]
pub struct Search {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    /// The search's answer for `result_for`.
    pub result: Option<Value>,
    result_for: String,
    pub loading: bool,
    /// Why the last search failed (the web's error row with Tentar novamente).
    pub error: Option<String>,
    /// When the typed query goes to the server (250 ms after the last key).
    due: Option<Instant>,
    /// The arrows moved the highlight: keep its row in view.
    scroll_sel: bool,
    /// What the server was last asked: the same words again (a space typed after them) wait for that answer.
    asked: String,
    /// The recent places as they were when the dialog opened (None: not read yet).
    recent: Option<Vec<Place>>,
    /// The person's server: a link on it is the app's too.
    origin: String,
    /// Only these rooms, in rail order (the rail's "Outras salas (N)"): no recent places, threads or messages.
    pub only: Option<Vec<String>>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Target {
    Room(String),
    Epic(String, String),
    /// room, thread ("main" or an epic id), the message
    Message(String, String, Option<i64>),
    /// A pasted link
    Link(links::Target),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Group {
    Link,
    Recent,
    Rooms,
    Dms,
    Epics,
    Messages,
}

impl Group {
    fn label(self) -> &'static str {
        match self {
            Group::Link => "Link",
            Group::Recent => "Recentes",
            Group::Rooms => "Salas",
            Group::Dms => "Mensagens diretas",
            Group::Epics => "Threads",
            Group::Messages => "Nas conversas",
        }
    }
}

#[derive(Debug)]
pub(crate) struct Row {
    group: Group,
    title: String,
    detail: String,
    target: Target,
    /// A DM's person (their face instead of the room's mark).
    person: Option<String>,
    /// A room of yours the row is in: its mark (none: the group's icon).
    room: Option<String>,
}

/// A room, DM or group of yours, as its rows name it.
struct Known {
    title: String,
    person: Option<String>,
}

impl Search {
    pub fn open(&mut self) {
        *self = Self { open: true, origin: crate::jobs::origin(), ..Default::default() };
    }

    /// The rail's "Outras salas (N)": ⌘K with only these rooms.
    pub fn open_only(&mut self, rooms: Vec<String>) {
        self.open();
        self.recent = Some(vec![]);
        self.only = Some(rooms);
    }

    /// The query is a link to a room of this app: where it goes.
    fn link(&self) -> Option<links::Target> {
        links::pasted(&self.query, &self.origin)
    }

    /// The search answered `query`.
    pub fn answered(&mut self, query: &str, r: Result<Value, String>) {
        if query == self.query.trim() {
            // the row you're on stays (Enter opens what you see); `palette_rows` clamps it to what's there
            self.loading = false;
            match r {
                Ok(v) => (self.result, self.error) = (Some(v), None),
                Err(e) => (self.result, self.error) = (None, Some(e)),
            }
            self.result_for = query.into();
        }
    }

    /// The query changed (or Tentar novamente): the old answer goes, the new one is asked 250 ms later.
    pub(crate) fn edited(&mut self) {
        self.selected = 0;
        // the same words are on their way: that answer is this query's
        if self.loading && self.due.is_none() && self.query.trim() == self.asked {
            return;
        }
        self.result = None;
        self.error = None;
        self.loading = self.query.trim().chars().count() >= 2 && self.link().is_none() && self.only.is_none();
        self.due = self.loading.then(|| Instant::now() + Duration::from_millis(250));
    }
}

/// Lower case, accents off (inbox::fold), and every run of punctuation or spaces as one space: "deco.chat desktop"
/// and "Deco chat — Desktop" both read "deco chat desktop".
fn words(s: &str) -> String {
    let f: String = crate::inbox::fold(s).chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    f.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `words` without the spaces: "deco.chat" and "decochat" meet here.
fn compact(w: &str) -> String {
    w.chars().filter(|c| !c.is_whitespace()).collect()
}

/// A room for the query: the whole query in the title or folder with punctuation as spaces ("deco chat" finds
/// "deco.chat desktop"), every word of the query somewhere in them in any order ("desktop deco"), or the query
/// without its separators inside them without theirs ("decochat"). Lower case, accents off ("reuniao" → "Reunião").
fn matches(title: &str, folder: &str, q: &str) -> bool {
    let q = words(q);
    if q.is_empty() {
        return true;
    }
    let (t, f) = (words(title), words(folder));
    let both = format!("{t} {f}");
    let cq = compact(&q);
    both.contains(&q) || q.split(' ').all(|w| both.contains(w)) || compact(&t).contains(&cq) || compact(&f).contains(&cq)
}

/// Your rooms among `only` that match the query, in `only`'s order (the rail's), all of them (web `onlyRooms`).
fn only_rooms<'a>(rooms: &'a [crate::api::RoomRef], only: &[String], q: &str) -> Vec<&'a crate::api::RoomRef> {
    only.iter().filter_map(|id| rooms.iter().find(|r| r.room_id == *id)).filter(|r| matches(&r.title, &r.folder, q)).collect()
}

/// How well a room's title answers the query, lower first: the same name, then a name that starts with it, then the
/// rest (each in rail order, the sort is stable).
fn rank(title: &str, q: &str) -> u8 {
    let (t, q) = (words(title), words(q));
    if q.is_empty() {
        return 2;
    }
    let (ct, cq) = (compact(&t), compact(&q));
    if t == q || ct == cq {
        0
    } else if t.starts_with(&q) || ct.starts_with(&cq) {
        1
    } else {
        2
    }
}

/// The web's `parts`: the query (2+ characters) in `text`, case-insensitive, as (piece, hit). When the whole query
/// is not there, each of its words (2+ characters) is marked, so "deco chat" marks both in "deco.chat desktop".
pub(crate) fn parts(text: &str, query: &str) -> Vec<(String, bool)> {
    let q = query.trim();
    if q.chars().count() < 2 {
        return vec![(text.to_string(), false)];
    }
    // lowercased char by char, each char's start in both strings: a letter whose lowercase is longer or shorter
    // ("İ", "ẞ") moves the offsets, so a hit maps back to whole chars of the original
    let (mut lt, mut starts) = (String::new(), vec![]);
    for (i, c) in text.char_indices() {
        starts.push((lt.len(), i));
        lt.extend(c.to_lowercase());
    }
    starts.push((lt.len(), text.len()));
    let lq = q.to_lowercase();
    let needles: Vec<String> = if lt.contains(&lq) {
        vec![lq]
    } else {
        lq.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 2).map(String::from).collect()
    };
    let start_of = |at: usize| starts.iter().rev().find(|s| s.0 <= at).map_or(0, |s| s.1);
    let end_of = |at: usize| starts.iter().find(|s| s.0 >= at).map_or(text.len(), |s| s.1);
    // the next hit of any needle at or after `at`: the earliest, the longest there
    let next = |at: usize| needles.iter().filter_map(|n| lt[at..].find(n.as_str()).map(|i| (at + i, n.len()))).min_by_key(|&(i, l)| (i, std::cmp::Reverse(l)));
    let mut out = vec![];
    let (mut at, mut done) = (0, 0); // in lt, in text
    while let Some((i, len)) = next(at) {
        let (a, b) = (start_of(i).max(done), end_of(i + len));
        at = i + len;
        if b <= a {
            continue;
        }
        if a > done {
            out.push((text[done..a].to_string(), false));
        }
        out.push((text[a..b].to_string(), true));
        done = b;
    }
    if done < text.len() {
        out.push((text[done..].to_string(), false));
    }
    out
}

/// One search answer (the web's /api/search, or the CLI tool's older shape) as rows: Threads, then Nas conversas.
fn found(v: &Value) -> Vec<Row> {
    let mut rows = vec![];
    for e in v["epics"].as_array().into_iter().flatten() {
        let room = e["room_id"].as_str().unwrap_or("");
        let id = e["id"].as_str().or(e["epic_id"].as_str()).unwrap_or("");
        let done = if e["done"].as_bool() == Some(true) { format!(" · {}", tr("feita")) } else { String::new() };
        rows.push(Row { group: Group::Epics, title: e["title"].as_str().unwrap_or("").into(), detail: format!("{}{done}", e["room"].as_str().unwrap_or("")), target: Target::Epic(room.into(), id.into()), person: None, room: None });
    }
    for m in v["messages"].as_array().into_iter().flatten() {
        let room = m["room_id"].as_str().unwrap_or("");
        let thread = m["thread"].as_str().or(m["thread_id"].as_str()).unwrap_or("main");
        let title = match m["snippet"].as_str() {
            Some(s) if !s.is_empty() => s.to_string(),
            _ => {
                let files: Vec<&str> = m["files"].as_array().into_iter().flatten().filter_map(|f| f["name"].as_str()).collect();
                if files.is_empty() { crate::api::display_text(m["text"].as_str().unwrap_or("")) } else { files.join(", ") }
            }
        };
        let topic = m["topic"].as_str().filter(|t| !t.is_empty()).map(|t| format!(" › {t}")).unwrap_or_default();
        let id = m["id"].as_i64().filter(|i| *i > 0);
        rows.push(Row { group: Group::Messages, title, detail: format!("{}{topic}", m["room"].as_str().unwrap_or("")), target: Target::Message(room.into(), thread.into(), id), person: None, room: None });
    }
    rows
}

/// A pasted link's row (web `linkRow`): named by what this device knows about the place (`known`; `topic`: its thread's
/// title, when something waits on you there).
fn link_row(t: links::Target, known: Option<Known>, topic: Option<String>) -> Row {
    let open = || tr("Abrir este link").to_string();
    let detail = topic.filter(|s| !s.is_empty()).unwrap_or_else(|| if known.is_some() { open() } else { links::href(&t) });
    let room = known.is_some().then(|| t.room.clone());
    let (title, person) = known.map_or_else(|| (open(), None), |k| (k.title, k.person));
    Row { group: Group::Link, title, detail, target: Target::Link(t), person, room }
}

/// A recent place's row (web `recentRow`): the room's name as you know it now, the thread's as it was then.
fn recent_row(x: &Place, known: Option<Known>) -> Row {
    let detail = match (x.thread.as_str(), known.as_ref().is_some_and(|k| k.person.is_some())) {
        ("main", true) => String::new(),
        ("main", false) => tr("sala principal").into(),
        _ if x.title.is_empty() => tr("Thread").into(),
        _ => x.title.clone(),
    };
    let room = known.is_some().then(|| x.room_id.clone());
    let (name, person) = known.map_or((String::new(), None), |k| (k.title, k.person));
    let title = [name, x.room.clone(), "deco.chat".into()].into_iter().find(|t| !t.is_empty()).unwrap_or_default();
    Row { group: Group::Recent, title, detail, target: Target::Epic(x.room_id.clone(), x.thread.clone()), person, room }
}

impl App {
    pub(crate) fn palette_rows(&self) -> Vec<Row> {
        let s = &self.nav.search;
        // a pasted link is the one row: the room may not be in your list, and its text is not searched
        if let Some(t) = s.link() {
            let topic = self.waits.iter().find(|w| w.book_id == t.room && t.thread.as_deref().is_some_and(|th| th != "main" && th == w.thread)).and_then(|w| w.topic.clone());
            let known = self.known(&t.room);
            return vec![link_row(t, known, topic)];
        }
        let q = s.query.trim();
        if let Some(only) = &s.only {
            let row = |r: &crate::api::RoomRef| Row { group: Group::Rooms, title: r.title.clone(), detail: r.folder.clone(), target: Target::Room(r.room_id.clone()), person: None, room: Some(r.room_id.clone()) };
            return only_rooms(&self.rooms, only, q).into_iter().map(row).collect();
        }
        // your rooms in the rail's order, then your DMs (yours first, as "Você"), 12 at most (roomMatches)
        let mut rooms: Vec<Row> = self
            .rooms
            .iter()
            .filter(|r| r.room_id != self.own_dm && matches(&r.title, &r.folder, q))
            .map(|r| Row { group: Group::Rooms, title: r.title.clone(), detail: r.folder.clone(), target: Target::Room(r.room_id.clone()), person: None, room: Some(r.room_id.clone()) })
            .collect();
        rooms.sort_by_key(|r| rank(&r.title, q));
        let own = (!self.own_dm.is_empty()).then(|| (tr("Você").to_string(), self.own_dm.clone(), self.me.clone()));
        let dms = own.into_iter().chain(self.dms.iter().map(|(r, email)| (r.title.clone(), r.room_id.clone(), email.clone())));
        rooms.extend(dms.filter(|(t, _, _)| matches(t, "", q)).map(|(title, id, email)| Row { group: Group::Dms, title, detail: String::new(), room: Some(id.clone()), target: Target::Room(id), person: Some(email) }));
        // your group conversations with them (groups.rs): found by their title or their people
        rooms.extend(self.groups.iter().filter(|g| matches(&g.title(), &g.names(), q)).map(|g| Row {
            group: Group::Dms,
            title: g.title(),
            detail: g.names(),
            target: Target::Room(g.room.room_id.clone()),
            person: None,
            room: Some(g.room.room_id.clone()),
        }));
        rooms.truncate(12);
        let mut rows: Vec<Row> = s.recent.iter().flatten().filter(|_| q.is_empty()).map(|x| recent_row(x, self.known(&x.room_id))).collect();
        rows.extend(rooms);
        if let Some(v) = s.result.as_ref().filter(|_| s.result_for == q) {
            rows.extend(found(v));
        }
        rows
    }

    /// A room of yours by its id: its name now, and a DM's person.
    fn known(&self, id: &str) -> Option<Known> {
        if id.is_empty() {
            return None;
        }
        if id == self.own_dm {
            return Some(Known { title: tr("Você").into(), person: Some(self.me.clone()) });
        }
        let dm = self.dms.iter().find(|(r, _)| r.room_id == id).map(|(r, email)| Known { title: r.title.clone(), person: Some(email.clone()) });
        dm.or_else(|| self.groups.iter().find(|g| g.room.room_id == id).map(|g| Known { title: g.title(), person: None }))
            .or_else(|| self.rooms.iter().find(|r| r.room_id == id).map(|r| Known { title: r.title.clone(), person: None }))
    }

    pub(crate) fn palette_go(&mut self, t: Target) {
        self.nav.search.open = false;
        match t {
            Target::Room(r) => self.open_room(&r),
            Target::Link(t) => self.follow(t),
            // that thread, the room's chat included (not the thread the room was last left on), as one step back undoes
            Target::Epic(r, e) => self.open_at(&r, &e),
            Target::Message(r, e, m) => {
                self.open_at(&r, &e);
                if let Some(m) = m {
                    // found (older pages read for it), centred and lit, as a link's (jump.rs)
                    self.jump_to(m, Some(e).filter(|e| e != "main"));
                }
            }
        }
    }

    /// Asks the search now (the debounce ran out, or Tentar novamente).
    fn palette_ask(&mut self, q: String) {
        self.nav.search.loading = true;
        self.nav.search.asked = q.clone();
        if self.live {
            let path = format!("/api/search?q={}", crate::person::url_encode(&q));
            self.nav.jobs.write(Job::Search(q), crate::jobs::origin(), move |pe| pe.get(&path));
        } else {
            let query = q.clone();
            self.nav.jobs.read(Job::Search(q), move |c| c.call("search", json!({"query": query})));
        }
    }

    /// ⌘K and the rail's search open it; drawn over everything.
    pub(crate) fn palette(&mut self, ctx: &egui::Context, p: &Palette) {
        if !self.nav.search.open {
            return;
        }
        if self.nav.search.recent.is_none() {
            self.nav.search.recent = Some(self.recent_places());
        }
        // the debounced search
        let q = self.nav.search.query.trim().to_string();
        if let Some(due) = self.nav.search.due {
            if Instant::now() >= due {
                self.nav.search.due = None;
                if q.chars().count() >= 2 {
                    self.palette_ask(q.clone());
                }
            } else {
                ctx.request_repaint_after(due - Instant::now());
            }
        }
        let rows = self.palette_rows();
        let n = rows.len();
        self.nav.search.selected = self.nav.search.selected.min(n.saturating_sub(1)); // the answer may have fewer rows
        let mut go = None;
        let mut close = false;
        ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, Key::Escape) {
                close = true;
            }
            if n > 0 && i.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
                self.nav.search.selected = (self.nav.search.selected + 1) % n;
                self.nav.search.scroll_sel = true;
            }
            if n > 0 && i.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
                self.nav.search.selected = (self.nav.search.selected + n - 1) % n;
                self.nav.search.scroll_sel = true;
            }
            if n > 0 && i.consume_key(egui::Modifiers::NONE, Key::Enter) {
                go = rows.get(self.nav.search.selected.min(n - 1)).map(|r| r.target.clone());
            }
        });
        let screen = ctx.content_rect();
        let w = (screen.width() - 32.0).min(640.0);
        let area = egui::Modal::default_area(egui::Id::new("palette")).anchor(Align2::CENTER_TOP, vec2(0.0, screen.height() * 0.12));
        let mut retry = false;
        let mut star = None;
        let mut agent_on = None;
        let only = self.nav.search.only.is_some();
        let modal = egui::Modal::new(egui::Id::new("palette"))
            .area(area)
            .frame(frame(p))
            .show(ctx, |ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                // the 56 px search row (h-14 px-4 gap-3): the icon (a spinner while searching), the field, Esc
                let (head, _) = ui.allocate_exact_size(vec2(w, 56.0), Sense::hover());
                let lead = egui::Rect::from_center_size(pos2(head.left() + 26.0, head.center().y), Vec2::splat(20.0));
                if self.nav.search.loading {
                    ui.put(lead, crate::ds::spinner::Spinner::new().size(18.0).color(p.muted_fg));
                } else {
                    icons::paint(ui.painter(), lead, Icon::Search, 20.0, p.muted_fg);
                }
                let field = egui::Rect::from_min_max(pos2(head.left() + 48.0, head.top()), pos2(head.right() - 56.0, head.bottom()));
                let mut fui = ui.new_child(egui::UiBuilder::new().max_rect(field).layout(egui::Layout::left_to_right(egui::Align::Center)));
                fui.visuals_mut().weak_text_color = Some(p.muted_fg);
                let edit = fui.add(
                    egui::TextEdit::singleline(&mut self.nav.search.query)
                        .id(egui::Id::new("palette_input"))
                        // 14, the app's text size (the web's field is text-base; Rafael's rule: 14 unless there's a reason)
                        .hint_text(egui::RichText::new(tr("Buscar salas, conversas e arquivos…")).size(crate::ds::text::SM.size))
                        .font(crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR))
                        .frame(Frame::NONE)
                        .desired_width(field.width()),
                );
                if !edit.has_focus() {
                    edit.request_focus();
                }
                if edit.changed() {
                    self.nav.search.edited();
                }
                kbd(ui, egui::Rect::from_center_size(pos2(head.right() - 30.0, head.center().y), vec2(28.0, 20.0)), "Esc", p);
                ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, p.border));
                // results (p-2), in groups (a label px-2.5 pt-1.5 pb-1, 12/500 muted), rows of min-h-11 rounded-lg
                let max_h = (screen.height() * 0.76 - 56.0 - 40.0).max(120.0);
                egui::ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                    ui.add_space(8.0);
                    let mut last = None;
                    for (i, r) in rows.iter().enumerate() {
                        if last != Some(r.group) {
                            if last.is_some() {
                                ui.add_space(8.0);
                            }
                            last = Some(r.group);
                            let (h, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
                            // "Outras salas (N)": one group, named like the rail's chip
                            let label = if only { crate::i18n::trf("Outras salas ({n})", &[("n", &n.to_string())]) } else { tr(r.group.label()).to_string() };
                            ui.painter().text(pos2(h.left() + 18.0, h.center().y + 1.0), Align2::LEFT_CENTER, label, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::MEDIUM), p.muted_fg);
                        }
                        let two = r.group == Group::Messages;
                        // a room of yours (not a DM or a group): its star over the row's end, room kept for it
                        let starred = r.room.as_ref().and_then(|id| self.rooms.iter().find(|x| x.room_id == *id && x.room_id != self.own_dm)).map(|x| crate::room_menu::is_favorite(x, self.room_menu.stars.get(&x.room_id).copied()));
                        // "Outras salas": "Ligar agent" / "Ligado" before the star (the web's w-36)
                        let end = if only && starred.is_some() { 144.0 } else if starred.is_some() { 24.0 + 12.0 } else { 0.0 };
                        let mark = if r.room.is_some() { 36.0 } else { 32.0 };
                        let tx_w = w - 16.0 - 20.0 - mark - 12.0 - 28.0 - end;
                        let title = self.palette_title(ui, &r.title, &self.nav.search.query, tx_w, two, p);
                        let body_h = title.size().y + if r.detail.is_empty() { 0.0 } else { 16.0 };
                        let h = (body_h + 16.0).max(52.0);
                        let (row, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
                        let inner = row.shrink2(vec2(8.0, 0.0));
                        if resp.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                            self.nav.search.selected = i;
                        }
                        let sel = i == self.nav.search.selected;
                        if sel {
                            ui.painter().rect_filled(inner, radius::LG, p.accent);
                            if self.nav.search.scroll_sel {
                                ui.scroll_to_rect(row, None);
                            }
                        }
                        let icon = egui::Rect::from_center_size(pos2(inner.left() + 10.0 + mark / 2.0, inner.center().y), Vec2::splat(mark));
                        match (&r.room, &r.person) {
                            (_, Some(email)) => {
                                crate::avatar::paint(ui.ctx(), ui.painter(), icon, email);
                            }
                            (Some(id), None) => {
                                let v = self.rooms.iter().find(|x| &x.room_id == id).and_then(|x| x.icon);
                                crate::avatar::paint_room(ui.ctx(), ui.painter(), icon, &r.title, 10.0, v.map(|v| (id.as_str(), v)));
                            }
                            (None, None) => {
                                ui.painter().rect_filled(icon, radius::LG, p.muted);
                                let ic = match r.group {
                                    Group::Link => Icon::Link,
                                    Group::Epics => Icon::Target,
                                    _ => Icon::MessageCircle,
                                };
                                icons::paint(ui.painter(), icon, ic, 16.0, p.muted_fg);
                            }
                        }
                        let tx = icon.right() + 12.0;
                        let top = inner.center().y - body_h / 2.0;
                        ui.painter().galley(pos2(tx, top), title, p.foreground);
                        if !r.detail.is_empty() {
                            // the web's accent-foreground/75 on the selected row's fill
                            let ink = if sel { p.foreground.gamma_multiply(0.75) } else { p.muted_fg };
                            let mut job = LayoutJob::simple_singleline(r.detail.clone(), crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), ink);
                            job.wrap = TextWrapping::truncate_at_width(tx_w);
                            let d = ui.fonts_mut(|fo| fo.layout_job(job));
                            ui.painter().galley(pos2(tx, inner.center().y + body_h / 2.0 - 16.0), d, ink);
                        }
                        if sel {
                            ui.painter().text(pos2(inner.right() - 10.0 - end, inner.center().y), Align2::RIGHT_CENTER, "↵", crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), p.muted_fg);
                        }
                        if i == 0 {
                            self.hits.insert("palette_first".into(), row);
                        }
                        self.hits.insert(format!("palette_row_{i}"), row);
                        if let (Some(on), Some(id)) = (starred, &r.room) {
                            let b = egui::Rect::from_center_size(pos2(inner.right() - 10.0 - 12.0, inner.center().y), Vec2::splat(24.0));
                            let (glyph, tip) = crate::room_menu::star_look(on);
                            let sr = ui.interact(b, egui::Id::new(("palette_star", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip_side(tr(tip), Side::Left, 0.0);
                            if sr.hovered() {
                                ui.painter().circle_filled(b.center(), 12.0, p.background);
                            }
                            let ink = if on { p.warning } else if sr.hovered() { p.foreground } else { p.muted_fg };
                            icons::paint(ui.painter(), b, glyph, 16.0, ink);
                            self.hits.insert(format!("palette_star_{i}"), b);
                            if sr.clicked() {
                                star = Some(id.clone());
                            }
                            if only {
                                let on = self.rooms.iter().any(|x| x.room_id == *id && x.agent_on);
                                let slot = egui::Rect::from_min_max(pos2(inner.right() - 144.0, inner.top()), pos2(b.left() - 8.0, inner.bottom()));
                                let mut c = ui.new_child(egui::UiBuilder::new().max_rect(slot).layout(egui::Layout::right_to_left(egui::Align::Center)));
                                if on {
                                    let ink = if sel { p.foreground.gamma_multiply(0.75) } else { p.muted_fg };
                                    c.label(egui::RichText::new(tr("Ligado")).size(crate::ds::text::XS.size).color(ink));
                                    c.add_space(4.0);
                                    let (ic, _) = c.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                                    icons::paint(c.painter(), ic, Icon::Check, 14.0, ink);
                                } else {
                                    let bt = c.add(crate::ds::button::Button::new(tr("Ligar agent")).variant(crate::ds::button::Variant::Outline).size(crate::ds::button::Size::Sm));
                                    self.hits.insert(format!("palette_agent_{i}"), bt.rect);
                                    if bt.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                        agent_on = Some(id.clone());
                                    }
                                }
                            }
                        }
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            go = Some(r.target.clone());
                        }
                    }
                    self.nav.search.scroll_sel = false;
                    let s = &self.nav.search;
                    let typed = s.query.trim().chars().count() >= 2;
                    if rows.is_empty() && s.loading {
                        let (r, _) = ui.allocate_exact_size(vec2(w, 72.0), Sense::hover());
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, tr("Buscando nas conversas…"), crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), p.muted_fg);
                    } else if rows.is_empty() && s.error.is_none() {
                        // py-10, the search icon over the line
                        let (r, _) = ui.allocate_exact_size(vec2(w, 132.0), Sense::hover());
                        icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(r.center().x, r.top() + 52.0), Vec2::splat(24.0)), Icon::Search, 24.0, p.muted_fg);
                        let m = if typed { tr("Nada nas conversas.") } else { tr("Nada com esse nome.") };
                        ui.painter().text(pos2(r.center().x, r.top() + 82.0), Align2::CENTER_CENTER, m, crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), p.muted_fg);
                    }
                    let partial = s.result.as_ref().is_some_and(|v| v["failed"].as_u64().unwrap_or(0) > 0);
                    let problem = match (&s.error, partial) {
                        (Some(e), _) => Some((e.clone(), p.destructive)),
                        (None, true) => Some((tr("Algumas salas não puderam ser consultadas. Tente de novo.").to_string(), p.muted_fg)),
                        _ => None,
                    };
                    if let Some((m, c)) = problem {
                        ui.horizontal(|ui| {
                            ui.add_space(18.0);
                            ui.add(egui::Label::new(egui::RichText::new(m).size(crate::ds::text::SM.size).color(c)).wrap()).rect.width();
                            ui.add_space(12.0);
                            retry = ui.add(crate::ds::button::Button::new(tr("Tentar novamente")).variant(crate::ds::button::Variant::Outline).size(crate::ds::button::Size::Sm)).clicked();
                        });
                    }
                    ui.add_space(8.0);
                });
                // footer (border-t, muted/40, px-4 py-2.5): ↑ ↓ navegar · ↵ abrir · Esc fechar
                let (foot, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
                ui.painter().rect_filled(foot, egui::CornerRadius { nw: 0, ne: 0, sw: 16, se: 16 }, p.muted.gamma_multiply(0.4));
                ui.painter().hline(foot.x_range(), foot.top(), Stroke::new(1.0, p.border));
                let mut x = foot.left() + 16.0;
                for (keys, label) in [(&["↑", "↓"][..], tr("navegar")), (&["↵"][..], tr("abrir")), (&["Esc"][..], tr("fechar"))] {
                    for k in keys {
                        let kw = if k.chars().count() > 1 { 28.0 } else { 20.0 };
                        kbd(ui, egui::Rect::from_min_size(pos2(x, foot.center().y - 10.0), vec2(kw, 20.0)), k, p);
                        x += kw + 6.0;
                    }
                    let g = ui.painter().layout_no_wrap(label.into(), crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
                    let gw = g.size().x;
                    ui.painter().galley(pos2(x, foot.center().y - g.size().y / 2.0), g, p.muted_fg);
                    x += gw + 16.0;
                }
            });
        self.hits.insert("palette".into(), modal.response.rect);
        if retry {
            let q = self.nav.search.query.trim().to_string();
            self.nav.search.edited();
            self.nav.search.due = None;
            self.palette_ask(q);
        }
        if let Some(id) = star {
            self.toggle_favorite(&id);
        }
        if let Some(id) = agent_on {
            self.agent_on(&id);
        }
        if modal.should_close() || close {
            self.nav.search.open = false;
        }
        if let Some(t) = go {
            self.palette_go(t);
        }
    }

    /// "Ligar agent" (⌘K's "Outras salas", web `rooms.agentOn`): your agents on in the room, as the room header's switch
    /// (`POST /api/books/:id/claude {on: true}`). The row says "Ligado" at once; the server pokes your /api/me, whose
    /// `agent_on: 1` keeps the room on the rail (a refusal comes back as 0 there, and is said: panels.rs "claude").
    pub(crate) fn agent_on(&mut self, id: &str) {
        if let Some(r) = self.rooms.iter_mut().find(|r| r.room_id == id) {
            r.agent_on = true;
        }
        let id = id.to_string();
        self.person_write("claude", id.clone(), move |pe| pe.api_post(&format!("/api/books/{id}/claude"), json!({ "on": true })));
    }

    /// A row's title (14/500): the query in bold over the brand at 30 % (`mark`); one line, a message's two.
    fn palette_title(&self, ui: &egui::Ui, text: &str, query: &str, width: f32, two: bool, p: &Palette) -> std::sync::Arc<egui::Galley> {
        let mut job = LayoutJob::default();
        let font = crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::MEDIUM);
        for (piece, hit) in parts(&text.replace('\n', " "), query) {
            let mut f = TextFormat::simple(font.clone(), p.foreground);
            if hit {
                f.background = p.brand.gamma_multiply(0.3);
            }
            job.append(&piece, 0.0, f);
        }
        job.wrap = TextWrapping { max_width: width, max_rows: if two { 2 } else { 1 }, break_anywhere: false, overflow_character: Some('…') };
        ui.fonts_mut(|fo| fo.layout_job(job))
    }
}

/// A key cap (the web's kbd): bordered, 11 px.
pub fn kbd(ui: &egui::Ui, r: egui::Rect, k: &str, p: &Palette) {
    ui.painter().rect(r, radius::SM, p.background, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, k, crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), p.muted_fg);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::RoomRef;

    fn room(id: &str, title: &str) -> RoomRef {
        RoomRef { room_id: id.into(), title: title.into(), ..Default::default() }
    }

    #[test]
    fn outras_salas_lists_only_those_rooms_in_rail_order_and_uncapped() {
        let mut rooms: Vec<RoomRef> = (0..20).map(|i| room(&format!("r{i}"), &format!("Sala {i}"))).collect();
        rooms.push(room("lab", "Lab"));
        rooms.push(room("xis", "Xis"));
        let only: Vec<String> = std::iter::once("lab".to_string()).chain((3..20).rev().map(|i| format!("r{i}"))).collect();
        let ids = |v: Vec<&RoomRef>| v.into_iter().map(|r| r.room_id.clone()).collect::<Vec<_>>();
        let all = ids(only_rooms(&rooms, &only, ""));
        assert_eq!(all, only, "every one, in the order given, no 12-room cap");
        assert_eq!(ids(only_rooms(&rooms, &only, "lab")), ["lab"]);
        assert!(only_rooms(&rooms, &only, "xis").is_empty(), "a room outside `only` never shows");
        assert!(only_rooms(&rooms, &["gone".into()], "").is_empty(), "an id no longer yours is skipped");
    }

    #[test]
    fn outras_salas_never_asks_the_server() {
        let mut s = Search::default();
        s.open_only(vec!["lab".into()]);
        s.query = "reuniao".into();
        s.edited();
        assert!(!s.loading && s.due.is_none());
        assert_eq!(s.recent.as_deref().map(<[_]>::len), Some(0), "no recent places");
        s.open();
        assert!(s.only.is_none(), "⌘K opened again is the whole search");
    }
}
