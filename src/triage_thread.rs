//! The triage's preview of a row's thread (decocms/chat#1643 and #1648, web TriageFocus.svelte; chat-ux
//! inbox.triage-focus): beside the item on screen (triage_focus.rs), the thread's newest messages drawn with the chat's own rows
//! (main.rs `message_row` in its `origin` mode: no toolbar, no thread cards), read-only, opened at the newest message
//! and scrolling up to a quiet one-line notice "Mensagens anteriores estão na thread" when the thread has older ones.
//! The panel's head has "Abrir a thread"; a click on the rows opens the thread too (what would act in the room).
//!
//! Server: `POST /api/smart-inbox/triage/thread {book_id, thread}` → `{messages, names, me, more}`, the messages as the
//! room sends them (Book.messageRows), at least the last 30, all of the last 2 days when there are more, up to 80
//! (shared/triagePeek.ts triageThreadCount). Asked for the row on screen and the next one, once per triage.
//! `POST /api/smart-inbox/triage {items: [{book_id, thread}]}` (≤ 20) gives each row's **Agora:** paragraph (`summary`),
//! its pull requests (`prs`) and files (`files`): triage_focus.rs shows them under the title.
//!
//! The pure parts (`parse`, `peeks`, `pad`) are unit-tested below.

use crate::App;
use crate::api::{Message, Room};
use crate::icons::{self, Icon};
use crate::theme::Palette;
use egui::{Rect, Sense, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

/// The preview's message ids are moved this far: egui keeps a message row's state (its fold, its card) by message id,
/// and these rows of another room are drawn inside the Inbox's own row, whose ids count from the same 1.
pub const ID_SHIFT: i64 = 1 << 40;
/// Rows of one `POST /api/smart-inbox/triage` (shared/triagePeek.ts TRIAGE_PEEK_MAX).
pub const PEEK_MAX: usize = 20;
/// The panel's head: "THREAD" and "Abrir a thread".
pub const HEAD_H: f32 = 32.0;

/// A thread as the preview draws it.
pub struct Thread {
    pub room: Room,
    /// The thread has older messages than these.
    pub more: bool,
}

/// `POST /api/smart-inbox/triage/thread`'s answer as a room of one thread (live.rs `preview_room`), its ids moved by
/// `ID_SHIFT`. None: not that shape.
pub fn parse(v: &Value, book: &str, title: &str, thread: &str) -> Option<Thread> {
    let messages = v.get("messages").filter(|m| m.is_array())?;
    let names = v.get("names").filter(|n| n.is_object()).cloned().unwrap_or_else(|| json!({}));
    let mut room = crate::live::preview_room(book, title, thread, v["me"].as_str().unwrap_or(""), messages, &names)?;
    for m in &mut room.messages {
        m.id += ID_SHIFT;
        m.reply_to = m.reply_to.map(|r| r + ID_SHIFT);
        if let Some(id) = m.reply_quote.as_mut().and_then(|q| q.get_mut("id")).and_then(|i| i.as_i64()) {
            m.reply_quote.as_mut().expect("has a quote")["id"] = json!(id + ID_SHIFT);
        }
    }
    Some(Thread { room, more: v["more"].as_bool().unwrap_or(false) })
}

/// A pull request a thread names (its "Arquivos" chip: repo#n).
#[derive(Clone, Debug, PartialEq)]
pub struct Pr {
    pub url: String,
    pub repo: String,
    pub n: i64,
}

/// A file of the thread.
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub name: String,
    /// Its MIME type.
    pub kind: String,
}

/// What the triage shows of a row besides its thread: its **Agora:** paragraph, its pull requests, its files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peek {
    pub summary: Option<String>,
    pub prs: Vec<Pr>,
    pub files: Vec<File>,
}

/// `POST /api/smart-inbox/triage`'s answer, by (room, thread).
pub fn peeks(v: &Value) -> HashMap<(String, String), Peek> {
    v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let key = (i["book_id"].as_str()?.to_string(), i["thread"].as_str()?.to_string());
            let summary = i["summary"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
            let list = |k: &str| i[k].as_array().cloned().unwrap_or_default();
            let prs = list("prs")
                .iter()
                .filter_map(|p| Some(Pr { url: p["url"].as_str()?.into(), repo: p["repo"].as_str()?.into(), n: p["n"].as_i64()? }))
                .collect();
            let files = list("files")
                .iter()
                .filter_map(|f| Some(File { name: f["name"].as_str()?.into(), kind: f["type"].as_str().unwrap_or("").into() }))
                .collect();
            Some((key, Peek { summary, prs, files }))
        })
        .collect()
}

/// The space over a thread shorter than its scroller, so it sits at the foot by the newest (web `mt-auto`).
pub fn pad(view_h: f32, content_h: f32) -> f32 {
    if content_h <= 0.0 { 0.0 } else { (view_h - content_h).max(0.0) }
}

/// A row's thread: on its way, drawn, or not come (not in the room, a failure).
pub enum Got {
    Loading,
    Thread(Thread),
    Failed,
}

/// What came back from a request.
enum Answer {
    Thread { book: String, thread: String, title: String, body: Option<Value> },
    Peeks(Option<Value>),
}

/// The triage's threads and Agora paragraphs, kept for one triage.
pub struct Previews {
    threads: HashMap<(String, String), Got>,
    peeks: HashMap<(String, String), Peek>,
    /// Each thread's rows' height, last frame: the space over a short thread.
    heights: HashMap<(String, String), f32>,
    peeked: bool,
    /// Threads read again (`reread`): a failed answer keeps what shows.
    again: std::collections::HashSet<(String, String)>,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
}

impl Default for Previews {
    fn default() -> Self {
        let (tx, rx) = channel();
        Previews { threads: HashMap::new(), peeks: HashMap::new(), heights: HashMap::new(), peeked: false, again: Default::default(), tx, rx }
    }
}

impl Previews {
    /// A new triage reads again.
    pub fn reset(&mut self) {
        self.threads.clear();
        self.peeks.clear();
        self.heights.clear();
        self.peeked = false;
    }

    /// The answers that came, into the maps.
    fn take(&mut self) {
        while let Ok(a) = self.rx.try_recv() {
            match a {
                Answer::Thread { book, thread, title, body } => {
                    let got = body.as_ref().and_then(|b| parse(b, &book, &title, &thread)).map_or(Got::Failed, Got::Thread);
                    let key = (book, thread);
                    // a re-read that failed keeps what shows
                    if self.again.remove(&key) && matches!(got, Got::Failed) && self.threads.contains_key(&key) {
                        continue;
                    }
                    self.threads.insert(key, got);
                }
                Answer::Peeks(body) => self.peeks.extend(body.as_ref().map(peeks).unwrap_or_default()),
            }
        }
    }

    /// A thread's messages as read (for the reply's copy: outbox.rs `settle`).
    pub fn messages(&mut self, book: &str, thread: &str) -> Option<&[Message]> {
        self.take();
        match self.threads.get(&(book.to_string(), thread.to_string())) {
            Some(Got::Thread(t)) => Some(&t.room.messages),
            _ => None,
        }
    }

    /// A thread's room as read (a copy).
    pub fn room(&mut self, book: &str, thread: &str) -> Option<Room> {
        self.take();
        match self.threads.get(&(book.to_string(), thread.to_string())) {
            Some(Got::Thread(t)) => Some(t.room.clone()),
            _ => None,
        }
    }

    /// Scripted runs (DECO_REPLY_DEMO=sent): the thread's copy of your reply, as a re-read would bring it.
    pub fn echo(&mut self, book: &str, thread: &str, m: Message) {
        if let Some(Got::Thread(t)) = self.threads.get_mut(&(book.to_string(), thread.to_string())) {
            t.room.messages.push(m);
        }
    }

    /// The row's Agora paragraph, pull requests and files, once they came.
    pub fn peek(&self, book: &str, thread: &str) -> Option<&Peek> {
        self.peeks.get(&(book.to_string(), thread.to_string()))
    }

    /// Asks for a row's thread once (as the person, on a thread of its own).
    pub fn want(&mut self, book: &str, thread: &str, title: &str, ctx: &egui::Context) {
        self.take();
        let key = (book.to_string(), thread.to_string());
        if self.threads.contains_key(&key) {
            return;
        }
        self.threads.insert(key, Got::Loading);
        self.fetch(book, thread, title, ctx);
    }

    /// Reads a thread again (after your reply: its copy takes the sending row's place). What shows stays until the
    /// new answer comes; a failed re-read keeps it.
    pub fn reread(&mut self, book: &str, thread: &str, ctx: &egui::Context) {
        self.take();
        let title = match self.threads.get(&(book.to_string(), thread.to_string())) {
            Some(Got::Thread(t)) => t.room.title.clone(),
            _ => String::new(),
        };
        self.again.insert((book.to_string(), thread.to_string()));
        self.fetch(book, thread, &title, ctx);
    }

    fn fetch(&mut self, book: &str, thread: &str, title: &str, ctx: &egui::Context) {
        let (tx, ctx, origin) = (self.tx.clone(), ctx.clone(), crate::jobs::origin());
        let (book, thread, title) = (book.to_string(), thread.to_string(), title.to_string());
        std::thread::spawn(move || {
            let body = crate::person::saved(&origin, |pe| pe.api_post_status("/api/smart-inbox/triage/thread", json!({"book_id": book, "thread": thread})))
                .map_err(|e| eprintln!("error: triage thread: {e:#}"))
                .ok()
                .filter(|(status, _)| (200..300).contains(status))
                .map(|(_, v)| v);
            let _ = tx.send(Answer::Thread { book, thread, title, body });
            ctx.request_repaint();
        });
    }

    /// Asks once per triage for the Agora paragraphs of its rows (the first `PEEK_MAX`).
    pub fn want_peeks(&mut self, rows: &[(String, String)], ctx: &egui::Context) {
        self.take();
        if self.peeked || rows.is_empty() {
            return;
        }
        self.peeked = true;
        let items: Vec<Value> = rows.iter().take(PEEK_MAX).map(|(b, t)| json!({"book_id": b, "thread": t})).collect();
        let (tx, ctx, origin) = (self.tx.clone(), ctx.clone(), crate::jobs::origin());
        std::thread::spawn(move || {
            let body = crate::person::saved(&origin, |pe| pe.api_post_status("/api/smart-inbox/triage", json!({"items": items})))
                .map_err(|e| eprintln!("error: triage peek: {e:#}"))
                .ok()
                .filter(|(status, _)| (200..300).contains(status))
                .map(|(_, v)| v);
            let _ = tx.send(Answer::Peeks(body));
            ctx.request_repaint();
        });
    }
}

impl App {
    /// The thread panel inside the triage's card, at `rect`: "THREAD" and "Abrir a thread", then the thread's rows,
    /// read-only, scrolled to the newest. True: open the thread (its button, or a click on the rows).
    pub(crate) fn triage_thread_ui(&mut self, ui: &mut egui::Ui, rect: Rect, book: &str, thread: &str, en: bool, p: &Palette) -> bool {
        let mut open = false;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(("triage_thread", book, thread)));
        let ui = &mut child;
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        // the head: a small uppercase label and "Abrir a thread ↗" (web: the panel's header)
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), HEAD_H));
        let label = crate::brief::say(en, "Thread").to_uppercase();
        let lg = ui.painter().layout_no_wrap(label, crate::ds::font(11.0, crate::ds::weight::MEDIUM), p.muted_fg);
        ui.painter().galley(pos2(head.left() + 16.0, head.center().y - lg.size().y / 2.0), lg, p.muted_fg);
        {
            let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(head.shrink2(vec2(8.0, 4.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
            let b = bar.add(crate::ds::button::Button::new(crate::brief::say(en, "Abrir a thread")).variant(crate::ds::button::Variant::Ghost).size(crate::ds::button::Size::Xs).trailing(Icon::LinkExternal).color(p.muted_fg));
            self.hits.insert("triage_thread_open".into(), b.rect);
            open |= b.clicked();
        }
        let body = Rect::from_min_max(pos2(rect.left(), head.bottom()), rect.max);
        let key = (book.to_string(), thread.to_string());
        let got = self.brief.preview.threads.remove(&key);
        match &got {
            Some(Got::Thread(t)) if !t.room.messages.is_empty() => {
                let mut area = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt("rows"));
                let last_h = self.brief.preview.heights.get(&key).copied().unwrap_or(0.0);
                // DECO_BRIEF=triage-top (screenshots): scrolled up to the notice at the top of what came
                let top = std::env::var("DECO_BRIEF").is_ok_and(|b| b == "triage-top");
                let mut scroll = egui::ScrollArea::vertical().id_salt(("triage_thread_rows", book, thread)).auto_shrink(false).stick_to_bottom(!top).max_height(body.height());
                if top {
                    scroll = scroll.vertical_scroll_offset(0.0);
                }
                let (h, clicked) = scroll
                    .show(&mut area, |ui| {
                        let row_w = ui.available_width() - 4.0;
                        ui.set_max_width(row_w);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add_space(pad(ui.clip_rect().height(), last_h));
                        let top = ui.cursor().top();
                        self.triage_thread_rows(ui, &t.room, thread, t.more, row_w, en, p);
                        ui.add_space(8.0);
                        let rows = Rect::from_min_max(pos2(ui.max_rect().left(), top), pos2(ui.max_rect().right(), ui.cursor().top()));
                        self.hits.insert("triage_thread_rows".into(), rows.intersect(ui.clip_rect()));
                        // read-only: what would act in the room (a quote, a file, a card's button, a link) opens the
                        // thread instead (web `still` + stillActions). On top of the rows, so it takes their clicks.
                        let clicked = ui.interact(rows, ui.id().with("open"), Sense::click()).clicked();
                        (rows.height(), clicked)
                    })
                    .inner;
                open |= clicked;
                if (h - last_h).abs() > 0.5 {
                    self.brief.preview.heights.insert(key.clone(), h);
                    ui.ctx().request_repaint();
                }
            }
            Some(Got::Loading) | None => {}
            Some(_) => {
                let g = ui.painter().layout_no_wrap(crate::brief::say(en, "Abra a thread para ver as mensagens.").into(), crate::ds::meta(), p.muted_fg);
                ui.painter().galley(pos2(body.left() + 16.0, body.top() + 8.0), g, p.muted_fg);
            }
        }
        if let Some(g) = got {
            self.brief.preview.threads.insert(key, g);
        }
        open
    }

    /// The thread's rows as the chat draws them: day lines, folded system lines, notices, messages with their runs.
    fn triage_thread_rows(&mut self, ui: &mut egui::Ui, room: &Room, thread: &str, more: bool, row_w: f32, en: bool, p: &Palette) {
        use chrono::Local;
        if more {
            // a quiet line at the top of what came: no divider, no button (web data-triage-older)
            ui.add_space(8.0);
            let text = ui.painter().layout_no_wrap(crate::brief::say(en, "Mensagens anteriores estão na thread").into(), crate::ds::meta(), p.muted_fg);
            let (r, _) = ui.allocate_exact_size(vec2(row_w, 20.0), Sense::hover());
            let w = 12.0 + 6.0 + text.size().x;
            let x = r.center().x - w / 2.0;
            icons::paint(ui.painter(), Rect::from_center_size(pos2(x + 6.0, r.center().y), Vec2::splat(12.0)), Icon::InfoCircle, 12.0, p.muted_fg);
            ui.painter().galley(pos2(x + 18.0, r.center().y - text.size().y / 2.0), text, p.muted_fg);
            self.hits.insert("triage_thread_older".into(), r);
        }
        let msgs: Vec<&Message> = room.messages.iter().collect();
        let day_of = |m: &Message| crate::dayline::day_in(&m.at, &Local);
        let rows = crate::notices::fold(&msgs, |a, b| day_of(a) == day_of(b), crate::notices::standalone(room), |_| None);
        let today = Local::now().date_naive();
        let none = HashMap::new();
        let mut prev: Option<&Message> = None;
        for row in &rows {
            let m = row.m();
            let day = day_of(row.group[0]);
            let new_day = prev.is_none_or(|pm| day_of(pm) != day);
            if let (true, Some(d)) = (new_day, day) {
                crate::day_divider(ui, &crate::dayline::divider_label(d, today, en), p);
            }
            let after_small = prev.is_some_and(|pm| crate::notices::is_presence(pm) || crate::notices::is_system(pm));
            if row.system {
                ui.add_space(crate::small_above(new_day, after_small));
                let line = crate::system_line::Row { lines: &row.group, footer: Default::default(), works: &[], live: room.live.as_ref(), asks: &none };
                crate::system_line::show(ui, &line, row_w, p, &mut self.hits);
            } else if crate::notices::is_presence(m) {
                // where a message moved to: a jump in the room, nothing here
            } else if crate::notices::kind(m) != crate::notices::Kind::Regular {
                ui.add_space(if new_day { crate::ds::sp(3.0) } else { 0.0 });
                self.notice_row(ui, room, row, crate::notices::kind(m), crate::rows::Lit::No, row_w, p);
            } else {
                let run = prev.is_some_and(|pm| crate::continues(pm, m) && pm.tag.as_deref() != Some("call") && !crate::notices::is_presence(pm) && crate::notices::kind(pm) == crate::notices::Kind::Regular);
                self.message_row(ui, room, m, crate::lead_of(new_day, run), crate::Foot::None, crate::rows::Lit::No, row_w, true, p);
            }
            prev = Some(m);
        }
        // your reply from the triage (and any unsent one of this thread): at the end at once, faded with "enviando…"
        // while it goes, "Não enviada · Tentar de novo · Apagar" if the room refused it (outbox.rs, web withOutbox)
        let unsent = self.unsent_rows(room, thread);
        for (m, item) in &unsent {
            let day = day_of(m);
            if let (true, Some(d)) = (prev.is_none_or(|pm| day_of(pm) != day), day) {
                crate::day_divider(ui, &crate::dayline::divider_label(d, today, en), p);
            }
            let run = prev.is_some_and(|pm| crate::continues(pm, m) && !crate::notices::is_system(pm));
            let sending = item.status == crate::outbox::Status::Sending;
            let fade = crate::ds::motion::tween(ui.ctx(), egui::Id::new(("triage_outgoing", &item.client_id)), if sending { crate::arrive::SENDING_OPACITY } else { 1.0 }, crate::arrive::FADE_SECS, crate::ds::motion::EASE_TW);
            let top = ui.cursor().top();
            ui.scope(|ui| {
                ui.multiply_opacity(fade);
                self.message_row(ui, room, m, crate::lead_of(false, run), crate::Foot::None, crate::rows::Lit::No, row_w, true, p);
            });
            if sending {
                // "enviando…" right-aligned under the row, in view (web Message.svelte data-outgoing-status)
                let g = ui.painter().layout_no_wrap(crate::brief::say(en, "enviando…").into(), crate::ds::meta(), p.muted_fg);
                let (r, _) = ui.allocate_exact_size(vec2(row_w, 18.0), Sense::hover());
                ui.painter().galley(pos2(r.right() - 12.0 - g.size().x, r.center().y - g.size().y / 2.0), g, p.muted_fg);
                self.hits.insert("triage_reply_sending".into(), Rect::from_min_max(pos2(r.left(), top), r.max));
            } else {
                self.unsent_status(ui, item, row_w, p);
                self.hits.insert("triage_reply_failed".into(), Rect::from_min_max(pos2(ui.max_rect().left(), top), pos2(ui.max_rect().right(), ui.cursor().top())));
            }
            prev = Some(m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer() -> Value {
        json!({
            "me": "ana@example.test",
            "more": true,
            "names": {"bia@example.test": "Bia Souza"},
            "messages": [
                {"id": 7, "thread": "e3", "author": "bia@example.test", "ts": 1_700_000_000_000.0, "text": "Revisa o **texto**?"},
                {"id": 8, "thread": "e3", "author": "ana@example.test", "kind": "agent", "agent_name": "claude", "ts": 1_700_000_060_000.0, "text": "Revisei.", "reply_to": 7},
                {"id": 9, "thread": "e3", "author": "ai", "ts": 1_700_000_120_000.0, "text": ""}
            ]
        })
    }

    #[test]
    fn parse_reads_the_rooms_rows_with_names_and_moves_the_ids() {
        let t = parse(&answer(), "r-vendas", "Vendas", "e3").expect("a thread");
        assert!(t.more);
        assert_eq!(t.room.room_id, "r-vendas");
        assert_eq!(t.room.title, "Vendas");
        // the empty line is no message, as in the room
        assert_eq!(t.room.messages.len(), 2);
        let (a, b) = (&t.room.messages[0], &t.room.messages[1]);
        assert_eq!(a.from, "Bia Souza <bia@example.test>");
        assert_eq!(a.epic_id.as_deref(), Some("e3"));
        assert_eq!(a.id, 7 + ID_SHIFT);
        assert!(b.by_agent);
        assert_eq!(b.reply_to, Some(7 + ID_SHIFT));
        assert_eq!(b.reply_quote.as_ref().and_then(|q| q["id"].as_i64()), Some(7 + ID_SHIFT));
    }

    #[test]
    fn parse_takes_an_answer_without_names_or_more_and_refuses_another_shape() {
        let t = parse(&json!({"messages": [{"id": 1, "thread": "e1", "author": "ai", "ts": 1.0, "text": "oi"}]}), "b", "B", "e1").expect("a thread");
        assert!(!t.more);
        assert_eq!(t.room.messages[0].from, "@vibe");
        assert!(parse(&json!({"error": "forbidden"}), "b", "B", "e1").is_none());
    }

    #[test]
    fn peeks_by_room_and_thread_with_their_prs_and_files() {
        let s = peeks(&json!({"items": [
            {"book_id": "r1", "thread": "e1", "summary": " Falta o OK do preço. ",
             "prs": [{"url": "https://github.com/decocms/chat/pull/1643", "repo": "decocms/chat", "n": 1643}, {"repo": "x"}],
             "files": [{"id": "f1", "name": "plano.pdf", "type": "application/pdf"}]},
            {"book_id": "r1", "thread": "e2", "summary": ""},
            {"book_id": "r2", "thread": "e3", "summary": null, "prs": [], "files": []},
            {"thread": "e4", "summary": "sem sala"}
        ]}));
        assert_eq!(s.len(), 3);
        let e1 = &s[&("r1".into(), "e1".into())];
        assert_eq!(e1.summary.as_deref(), Some("Falta o OK do preço."));
        assert_eq!(e1.prs, [Pr { url: "https://github.com/decocms/chat/pull/1643".into(), repo: "decocms/chat".into(), n: 1643 }]);
        assert_eq!(e1.files[0].name, "plano.pdf");
        assert_eq!(s[&("r1".into(), "e2".into())], Peek::default());
    }

    #[test]
    fn a_short_thread_sits_at_the_foot() {
        assert_eq!(pad(400.0, 0.0), 0.0);
        assert_eq!(pad(400.0, 150.0), 250.0);
        assert_eq!(pad(400.0, 900.0), 0.0);
    }
}
