//! ⌘K (the web's SearchPalette.svelte + search.ts): a dialog 12% from the top, 640 wide, a 56 px search row, results
//! grouped as Salas and Mensagens diretas (your /api/me rooms whose title or folder holds the query, 12 at most, rooms
//! then DMs, at once), Threads and Nas conversas (`GET /api/search?q=` as the person, 250 ms after typing stops, 2+
//! characters; the CLI's `search` tool without a person session), the query in bold (`mark`), ↑↓ to move, ↵ to open,
//! Esc to close. A message opens its thread at that message (`#m<id>`).

use crate::ds::radius;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::jobs::Job;
use crate::theme::Palette;
use crate::App;
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align2, FontId, Frame, Key, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// ⌘K's surface: `card` fill, radius 16, one 1 px `border`. The cube's hover list (threads_hover.rs) wears it too.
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
}

#[derive(Clone, PartialEq, Debug)]
pub enum Target {
    Room(String),
    Epic(String, String),
    /// room, thread ("main" or an epic id), the message
    Message(String, String, Option<i64>),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Group {
    Rooms,
    Dms,
    Epics,
    Messages,
}

impl Group {
    fn label(self) -> &'static str {
        match self {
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
}

impl Search {
    pub fn open(&mut self) {
        *self = Self { open: true, ..Default::default() };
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
        self.result = None;
        self.error = None;
        self.loading = self.query.trim().chars().count() >= 2;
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
        rows.push(Row { group: Group::Epics, title: e["title"].as_str().unwrap_or("").into(), detail: format!("{}{done}", e["room"].as_str().unwrap_or("")), target: Target::Epic(room.into(), id.into()), person: None });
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
        rows.push(Row { group: Group::Messages, title, detail: format!("{}{topic}", m["room"].as_str().unwrap_or("")), target: Target::Message(room.into(), thread.into(), id), person: None });
    }
    rows
}

impl App {
    pub(crate) fn palette_rows(&self) -> Vec<Row> {
        let s = &self.nav.search;
        let q = s.query.trim();
        // your rooms in the rail's order, then your DMs (yours first, as "Você"), 12 at most (roomMatches)
        let mut rooms: Vec<Row> = self
            .rooms
            .iter()
            .filter(|r| r.room_id != self.own_dm && matches(&r.title, &r.folder, q))
            .map(|r| Row { group: Group::Rooms, title: r.title.clone(), detail: r.folder.clone(), target: Target::Room(r.room_id.clone()), person: None })
            .collect();
        rooms.sort_by_key(|r| rank(&r.title, q));
        let own = (!self.own_dm.is_empty()).then(|| (tr("Você").to_string(), self.own_dm.clone(), self.me.clone()));
        let dms = own.into_iter().chain(self.dms.iter().map(|(r, email)| (r.title.clone(), r.room_id.clone(), email.clone())));
        rooms.extend(dms.filter(|(t, _, _)| matches(t, "", q)).map(|(title, id, email)| Row { group: Group::Dms, title, detail: String::new(), target: Target::Room(id), person: Some(email) }));
        // your group conversations with them (groups.rs): found by their title or their people
        rooms.extend(self.groups.iter().filter(|g| matches(&g.title(), &g.names(), q)).map(|g| Row {
            group: Group::Dms,
            title: g.title(),
            detail: g.names(),
            target: Target::Room(g.room.room_id.clone()),
            person: None,
        }));
        rooms.truncate(12);
        let mut rows = rooms;
        if let Some(v) = s.result.as_ref().filter(|_| s.result_for == q) {
            rows.extend(found(v));
        }
        rows
    }

    pub(crate) fn palette_go(&mut self, t: Target) {
        self.nav.search.open = false;
        match t {
            Target::Room(r) => self.open_room(&r),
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
                    ui.put(lead, egui::Spinner::new().size(18.0).color(p.muted_fg));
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
                        .hint_text(egui::RichText::new(tr("Buscar salas, conversas e arquivos…")).size(14.0))
                        .font(FontId::proportional(14.0))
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
                            ui.painter().text(pos2(h.left() + 18.0, h.center().y + 1.0), Align2::LEFT_CENTER, tr(r.group.label()), crate::ds::font(12.0, crate::ds::weight::MEDIUM), p.muted_fg);
                        }
                        let two = r.group == Group::Messages;
                        let tx_w = w - 16.0 - 20.0 - 36.0 - 12.0 - 28.0;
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
                        let icon = egui::Rect::from_center_size(pos2(inner.left() + 10.0 + 18.0, inner.center().y), Vec2::splat(36.0));
                        match (&r.target, &r.person) {
                            (_, Some(email)) => {
                                crate::avatar::paint(ui.ctx(), ui.painter(), icon, email);
                            }
                            (Target::Room(id), None) => {
                                let v = self.rooms.iter().find(|x| &x.room_id == id).and_then(|x| x.icon);
                                crate::avatar::paint_room(ui.ctx(), ui.painter(), icon, &r.title, 10.0, v.map(|v| (id.as_str(), v)));
                            }
                            (t, None) => {
                                let sq = egui::Rect::from_center_size(icon.center(), Vec2::splat(32.0));
                                ui.painter().rect_filled(sq, radius::LG, p.muted);
                                let ic = if matches!(t, Target::Epic(..)) { Icon::Target } else { Icon::MessageCircle };
                                icons::paint(ui.painter(), sq, ic, 16.0, p.muted_fg);
                            }
                        }
                        let tx = icon.right() + 12.0;
                        let top = inner.center().y - body_h / 2.0;
                        ui.painter().galley(pos2(tx, top), title, p.foreground);
                        if !r.detail.is_empty() {
                            let mut job = LayoutJob::simple_singleline(r.detail.clone(), FontId::proportional(12.0), p.muted_fg);
                            job.wrap = TextWrapping::truncate_at_width(tx_w);
                            let d = ui.fonts_mut(|fo| fo.layout_job(job));
                            ui.painter().galley(pos2(tx, inner.center().y + body_h / 2.0 - 16.0), d, p.muted_fg);
                        }
                        if sel {
                            ui.painter().text(pos2(inner.right() - 12.0, inner.center().y), Align2::RIGHT_CENTER, "↵", FontId::proportional(14.0), p.muted_fg);
                        }
                        if i == 0 {
                            self.hits.insert("palette_first".into(), row);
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
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, tr("Buscando nas conversas…"), FontId::proportional(14.0), p.muted_fg);
                    } else if rows.is_empty() && s.error.is_none() {
                        // py-10, the search icon over the line
                        let (r, _) = ui.allocate_exact_size(vec2(w, 132.0), Sense::hover());
                        icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(r.center().x, r.top() + 52.0), Vec2::splat(24.0)), Icon::Search, 24.0, p.muted_fg);
                        let m = if typed { tr("Nada nas conversas.") } else { tr("Nada com esse nome.") };
                        ui.painter().text(pos2(r.center().x, r.top() + 82.0), Align2::CENTER_CENTER, m, FontId::proportional(14.0), p.muted_fg);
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
                            ui.add(egui::Label::new(egui::RichText::new(m).size(14.0).color(c)).wrap()).rect.width();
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
                    let g = ui.painter().layout_no_wrap(label.into(), FontId::proportional(12.0), p.muted_fg);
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
        if modal.should_close() || close {
            self.nav.search.open = false;
        }
        if let Some(t) = go {
            self.palette_go(t);
        }
    }

    /// A row's title (14/500): the query in bold over the brand at 30 % (`mark`); one line, a message's two.
    fn palette_title(&self, ui: &egui::Ui, text: &str, query: &str, width: f32, two: bool, p: &Palette) -> std::sync::Arc<egui::Galley> {
        let mut job = LayoutJob::default();
        let font = crate::ds::font(14.0, crate::ds::weight::MEDIUM);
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
    ui.painter().text(r.center(), Align2::CENTER_CENTER, k, FontId::proportional(11.0), p.muted_fg);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rooms_match_the_whole_query_in_the_title_or_folder() {
        assert!(matches("Sala de bench", "", "sala de BENCH"));
        assert!(matches("Paridade do desktop", "", "parid"));
        assert!(matches("Projeto", "clientes/acme", "acme"));
        assert!(matches("Sala de bench", "", "sala bench"), "word by word, not the whole query");
        assert!(matches("Ação", "", "acao"));
        assert!(!matches("Sala de bench", "", "sala bancada"));
        assert!(!matches("Projeto", "clientes/acme", "beta"));
    }

    #[test]
    fn punctuation_reads_as_space_and_words_in_any_order() {
        let room = "deco.chat desktop";
        for q in ["deco chat", "decochat", "deco.chat", "desktop deco", "Deco Chat", "deco-chat", "deco_chat desk", "chat desk", "  deco   chat  "] {
            assert!(matches(room, "", q), "{q:?} finds {room:?}");
        }
        assert!(!matches(room, "", "deco web"));
        assert!(matches("Reunião semanal", "", "reuniao"));
        assert!(matches("reuniao", "", "Reunião"));
        assert!(matches("Projeto", "clientes/acme", "acme projeto"), "the words may be in the title and the folder");
        assert!(matches("deco.chat/desktop", "", "deco chat desktop"));
    }

    #[test]
    fn the_same_name_then_names_that_start_with_it() {
        let titles = ["deco.chat desktop", "Time deco chat", "deco chat", "decochat web", "Outra"];
        let mut v: Vec<&str> = titles.iter().copied().filter(|t| matches(t, "", "deco chat")).collect();
        v.sort_by_key(|t| rank(t, "deco chat"));
        assert_eq!(v, ["deco chat", "deco.chat desktop", "decochat web", "Time deco chat"]);
    }

    #[test]
    fn the_query_is_marked_in_the_text() {
        assert_eq!(parts("Sala de bench, sala", "sala"), vec![("Sala".into(), true), (" de bench, ".into(), false), ("sala".into(), true)]);
        assert_eq!(parts("Sala", "s"), vec![("Sala".into(), false)], "one letter marks nothing");
        // letters whose lowercase has another length: the hit is still whole chars of the original, no panic
        assert_eq!(parts("İẞab", "ab"), vec![("İẞ".into(), false), ("ab".into(), true)]);
        assert_eq!(parts("ßa", "ßa"), vec![("ßa".into(), true)]);
        assert_eq!(parts("xİy", "i̇y"), vec![("x".into(), false), ("İy".into(), true)]);
        // not the whole query: each of its words
        assert_eq!(parts("deco.chat desktop", "deco chat"), vec![("deco".into(), true), (".".into(), false), ("chat".into(), true), (" desktop".into(), false)]);
        assert_eq!(parts("deco.chat desktop", "deco.chat"), vec![("deco.chat".into(), true), (" desktop".into(), false)]);
    }

    #[test]
    fn the_server_answering_keeps_the_row_youre_on() {
        let mut s = Search { query: "pla".into(), selected: 3, ..Default::default() };
        s.answered("pla", Ok(json!({})));
        assert_eq!(s.selected, 3);
        s.edited();
        assert_eq!(s.selected, 0, "a new query starts at the top");
    }

    #[test]
    fn the_webs_search_answer_and_the_tools_read_the_same() {
        let web = json!({"rooms": 2, "epics": [{"id": "e1", "title": "Plano", "done": true, "ts": 1, "room_id": "r1", "room": "Sala"}],
            "messages": [{"id": 42, "thread": "e1", "topic": "Plano", "author": "a", "by_agent": false, "via": null, "ts": 1, "files": [], "snippet": "o plano", "room_id": "r1", "room": "Sala"}]});
        let rows = found(&web);
        assert_eq!((rows[0].group, rows[0].detail.as_str(), &rows[0].target), (Group::Epics, format!("Sala · {}", tr("feita")).as_str(), &Target::Epic("r1".into(), "e1".into())));
        assert_eq!((rows[1].title.as_str(), rows[1].detail.as_str(), &rows[1].target), ("o plano", "Sala › Plano", &Target::Message("r1".into(), "e1".into(), Some(42))));
        let tool = json!({"epics": [{"epic_id": "e2", "title": "T", "room_id": "r2", "room": "R"}], "messages": [{"room_id": "r2", "thread_id": "main", "text": "oi", "room": "R"}]});
        let rows = found(&tool);
        assert_eq!(rows[0].target, Target::Epic("r2".into(), "e2".into()));
        assert_eq!((rows[1].title.as_str(), &rows[1].target), ("oi", &Target::Message("r2".into(), "main".into(), None)));
        // a message with only files: their names
        let files = json!({"messages": [{"id": 1, "thread": "main", "snippet": "", "files": [{"id": "f", "name": "plano.pdf"}], "room_id": "r", "room": "R"}]});
        assert_eq!(found(&files)[0].title, "plano.pdf");
    }
}
