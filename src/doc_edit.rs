//! The doc pane's bar and editing, as the web's (web/features/documents: DocumentPanel, DocumentVersions): the
//! doc's title, "Ao vivo ⌄" (its versions; an old one opens read-only, with Ver na conversa and Restaurar), ✎ edit / Pronto,
//! ⤢ expand (the doc takes the room; Esc leaves) and ⋯: in a thread Doc da sala / Doc da thread, and Decisões, the
//! room's decision log (board.rs) drawn in the pane in place of the doc, ← back to it (the web has a Decisões pane in
//! its top bar; Gui, Dec 2026: the log belongs with the doc).
//! Edits go as the person by `room.command` like the web's plain-text path (session.ts writeInput): `doc
//! {text, epic}` 400 ms after the last key, then `doc.get` to read back what the server kept. A change from
//! elsewhere over edits not sent yet is a conflict the person settles (the web's Yjs merges; this client can't).

use crate::ds::button::{Button, Size, Variant};
use crate::ds::float::Align;
use crate::ds::menu::{Item, Menu};
use crate::doc_text;
use crate::ds::radius;
use crate::i18n::{english, tr};
use crate::icons::{self, Icon};
use crate::md::{self, semibold};
use crate::theme::Palette;
use crate::{App, Cmd};
use crate::ds::tooltip::{DsTooltip, Side};
use egui::{Align2, FontId, Frame, Margin, RichText, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const SEND_AFTER: Duration = Duration::from_millis(400);
/// A write whose read-back has not come in this long stops holding the editor (the web says "not confirmed" at 30 s).
const ECHO_WAIT: Duration = Duration::from_secs(5);
/// How long the doc bar's copy button shows ✓ "Copiado" after a click (the web's).
const COPIED_FOR: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub struct DocEdit {
    pub editing: bool,
    /// ⤢: the doc fills the room (the web's paneFocus).
    pub expanded: bool,
    /// ⋯ → "Doc da sala" in this thread: the pane shows the room's doc while it stays open.
    pub room_doc_in: Option<String>,
    /// ⋯ → Decisões: the pane shows the room's decision log instead of the doc (until ←, or another room or thread).
    pub decisions: bool,
    pub text: String,
    /// The server's text the editor's text is based on.
    base: String,
    /// (room, epic or "") the editor belongs to.
    key: Option<(String, String)>,
    typed: Option<Instant>,
    /// The text sent and not read back yet.
    sent: Option<(String, Instant)>,
    /// The server's text that came in over unsent edits.
    pub conflict: Option<String>,
    picker: bool,
    more: bool,
    /// The old version asked for (doc.version); drawn once its answer is here.
    pub want: Option<i64>,
    /// "Restaurar esta versão?" is on screen.
    restoring: bool,
    /// doc.versions was asked for this doc (once the room is live).
    asked: bool,
    /// The copy button was clicked then: ✓ "Copiado" until COPIED_FOR has passed.
    copied: Option<Instant>,
    /// A click on the preview opened the editor: the caret's character and how far below the pane's top the click
    /// was, so the editor scrolls the caret's line to where the pointer is (set once the editor's text is laid out).
    caret_at: Option<(usize, f32)>,
    /// The editor's scroll offset to take on the next frame (from `caret_at`).
    scroll_to: Option<f32>,
}

impl DocEdit {
    /// The server's text for the doc on screen came in (every frame): follow it unless edits of ours are in the way.
    /// Some(text) = send this now.
    pub fn sync(&mut self, server: &str, now: Instant) -> Option<String> {
        if let Some((s, at)) = &self.sent {
            if s == server || now.duration_since(*at) > ECHO_WAIT {
                self.sent = None;
            } else {
                return None; // our write is on its way: the old text coming back is not news
            }
        }
        if !self.editing || self.text == server {
            (self.text, self.base) = (server.to_string(), server.to_string());
            self.conflict = None;
        } else if server != self.base {
            if self.text == self.base {
                (self.text, self.base) = (server.to_string(), server.to_string());
            } else {
                self.conflict = Some(server.to_string());
            }
        }
        let due = self
            .typed
            .is_some_and(|t| now.duration_since(t) >= SEND_AFTER);
        (self.editing && due && self.conflict.is_none() && self.text != self.base)
            .then(|| self.take_send(now))
    }

    fn take_send(&mut self, now: Instant) -> String {
        self.typed = None;
        self.base = self.text.clone();
        self.sent = Some((self.text.clone(), now));
        self.text.clone()
    }

    /// "Pronto", or leaving the doc: what is typed and not sent yet goes now.
    pub fn flush(&mut self, now: Instant) -> Option<String> {
        (self.editing && self.conflict.is_none() && self.text != self.base)
            .then(|| self.take_send(now))
    }

    pub fn pending(&self) -> bool {
        self.sent.is_some() || self.typed.is_some()
    }
}

/// A 32 px icon button of the doc bar (the web's IconButton size="icon"): muted, hover/pressed fill.
fn bar_button(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    icon: Icon,
    on: bool,
    tip: &str,
    p: &Palette,
) -> egui::Response {
    let r = ui.interact(rect, ui.id().with(tip), Sense::click());
    if on || r.hovered() {
        ui.painter().rect_filled(rect, rect.height() / 2.0, p.accent);
    }
    icons::paint(
        ui.painter(),
        rect,
        icon,
        18.0,
        if on || r.hovered() {
            p.foreground
        } else {
            p.muted_fg
        },
    );
    r.ds_tooltip_side(tip, Side::Bottom, 0.0)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A DS menu row (ds::menu's item look) for rows inside a scroll area, where `MenuUi::item` can't reach: 32 high,
/// `w` wide, `accent` on hover with radius 10, 14/20 at 400, the current one ✓ at the right.
fn menu_row(ui: &mut egui::Ui, w: f32, label: &str, checked: bool, p: &Palette) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(w, crate::ds::menu::ITEM_H), Sense::click());
    // the current one is lit until the pointer is over the list
    if resp.hovered() || checked && !ui.ui_contains_pointer() {
        ui.painter().rect_filled(r, radius::LG, p.accent);
    }
    let sm = crate::ds::text::SM;
    ui.painter().text(pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, label, crate::ds::font(sm.size, crate::ds::weight::REGULAR), p.foreground);
    if checked {
        icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), Vec2::splat(16.0)), Icon::Check, 14.0, p.foreground);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A version's authors as the web names them.
fn who(by: &Value, room: &crate::api::Room) -> String {
    let live = room.live.as_ref();
    by.as_array()
        .into_iter()
        .flatten()
        .filter_map(|w| w.as_str())
        .map(|w| match w {
            "agent" => "Claude".to_string(),
            "yjs" => tr("editor ao vivo").to_string(),
            "tasks" => tr("tarefas").to_string(),
            e => live.map_or_else(
                || e.split('@').next().unwrap_or(e).to_string(),
                |l| l.name(e),
            ),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// When a version was made: "17/12, 14:01"; English "12/17, 02:01 PM".
fn when(ts: f64, en: bool) -> String {
    chrono::DateTime::from_timestamp_millis(ts as i64)
        .map(|t| t.with_timezone(&chrono::Local).format(if en { "%m/%d, %I:%M %p" } else { "%d/%m, %H:%M" }).to_string())
        .unwrap_or_default()
}

/// The message a version goes to ("Ver na conversa"): the doc's conversation as it was then, its newest one up to
/// `msg_id`; with none loaded, `msg_id` itself.
fn version_message(messages: &[(i64, Option<String>)], epic: &str, msg_id: i64) -> i64 {
    let here = |t: &Option<String>| t.as_deref().unwrap_or("") == epic;
    messages.iter().filter(|(id, t)| *id <= msg_id && here(t)).map(|(id, _)| *id).max().unwrap_or(msg_id)
}

/// The old version asked for, once its text is here.
fn arrived(want: Option<i64>, v: Option<&Value>) -> Option<&Value> {
    v.filter(|v| want.is_some() && v["id"].as_i64() == want)
}

/// The versions' row of what is on screen: 0 = the live doc, which stays, and is what the pill says, until the old
/// version arrives.
fn open_row(shown: Option<&Value>, versions: &[Value]) -> usize {
    shown.and_then(|s| versions.iter().position(|v| v["id"] == s["id"])).map_or(0, |i| i + 1)
}

/// How wide the versions' rows are: the longest one, 8 before it and 32 after (the ✓).
fn menu_width(ui: &egui::Ui, labels: &[String]) -> f32 {
    let font = crate::ds::body(crate::ds::weight::REGULAR);
    labels.iter().map(|l| ui.painter().layout_no_wrap(l.clone(), font.clone(), egui::Color32::WHITE).size().x).fold(0.0, f32::max).ceil() + 40.0
}

/// Where the versions' menu hangs from: the pill, or further left when the menu would pass 10 px from the window's
/// right edge (the web's SelectContent, `collisionPadding = 10`). 4 is the menu's own padding on each side.
fn menu_anchor(pill: egui::Rect, row_w: f32, window: egui::Rect) -> egui::Rect {
    let x = (window.right() - 10.0 - row_w - 8.0).clamp(window.left(), pill.left().max(window.left()));
    egui::Rect::from_min_max(pos2(x, pill.top()), pill.max)
}

/// The characters a doc line's Markdown shows, each with its byte in `body`: `**`, `__`, `~~`, `*` and `` ` `` marks
/// dropped, `[label](href)` as its label, `\x` as x. Close enough to md.rs's drawing to put a caret where a click
/// landed (`source_at` skips what the label shows and this does not, a chip's padding).
fn shown_chars(body: &str) -> Vec<(char, usize)> {
    let mut out = vec![];
    let mut i = 0;
    while i < body.len() {
        let rest = &body[i..];
        if rest.starts_with("**") || rest.starts_with("__") || rest.starts_with("~~") {
            i += 2;
            continue;
        }
        if rest.starts_with('*') || rest.starts_with('`') || rest.starts_with("![") {
            i += 1;
            continue;
        }
        if rest.starts_with('\\') && rest.len() > 1 {
            i += 1;
        } else if rest.starts_with('[') {
            // [label](href): the label's characters, then past the `)`
            if let Some(mid) = rest.find("](") {
                if let Some(close) = rest[mid + 2..].find(')') {
                    out.extend(shown_chars(&rest[1..mid]).into_iter().map(|(c, b)| (c, i + 1 + b)));
                    i += mid + 2 + close + 1;
                    continue;
                }
            }
        }
        let c = body[i..].chars().next().expect("in the text");
        out.push((c, i));
        i += c.len_utf8();
    }
    out
}

/// The byte of `line` a click on its label's character `at` lands on: the label shows `skip` characters first (a
/// task's box), then the line's text from byte `body`. Each shown character is found in the next few of the source's
/// (`shown_chars`); one that is not there (a chip's padding) moves nothing.
fn source_at(line: &str, body: usize, skip: usize, shown: &str, at: usize) -> usize {
    let source = shown_chars(&line[body.min(line.len())..]);
    let mut j = 0;
    for c in shown.chars().take(at).skip(skip) {
        if let Some(k) = source[j.min(source.len())..].iter().take(4).position(|s| s.0 == c) {
            j += k + 1;
        }
    }
    source.get(j).map_or(line.len(), |s| body + s.1)
}

/// Where in `doc` the `nth` line (0 first) whose text ends with `line` has that text start (a quote's line is drawn
/// without its `> `). None: no such line.
fn line_in(doc: &str, line: &str, nth: usize) -> Option<usize> {
    let mut at = 0;
    let mut seen = 0;
    for raw in doc.split('\n') {
        let r = raw.strip_suffix('\r').unwrap_or(raw);
        if !line.is_empty() && r.ends_with(line) {
            if seen == nth {
                return Some(at + r.len() - line.len());
            }
            seen += 1;
        }
        at += raw.len() + 1;
    }
    None
}

/// The byte of `doc` a click at `pos` on the preview opens the editor at: the character under the pointer in the label
/// there (`char_at` lays the label out and says which of its characters is at a point), else the end of the line of
/// the label above the click, else the doc's start.
pub(crate) fn click_offset(doc: &str, labels: &[md::DocLabel], pos: egui::Pos2, char_at: impl Fn(&md::DocLabel, egui::Vec2) -> (String, usize)) -> usize {
    let nth = |i: usize| labels[..i].iter().filter(|l| l.line == labels[i].line).count();
    if let Some(i) = labels.iter().position(|l| l.rect.contains(pos)) {
        let l = &labels[i];
        if let Some(start) = line_in(doc, &l.line, nth(i)) {
            let (shown, at) = char_at(l, pos - l.rect.min);
            return start + source_at(&l.line, l.body, l.skip, &shown, at);
        }
    }
    let above = labels.iter().enumerate().filter(|(_, l)| l.rect.top() <= pos.y).last();
    above.and_then(|(i, l)| line_in(doc, &l.line, nth(i)).map(|s| s + l.line.len())).unwrap_or(0)
}

impl App {
    /// Whether the doc on screen can be edited here: the person is one of the room's members (the web's `editable`:
    /// not denied, a member) and the live doc is on screen (not an old version, not the decision log).
    pub(crate) fn doc_editable(&self) -> bool {
        let member = self
            .room
            .as_ref()
            .and_then(|r| r.live.as_ref())
            .is_none_or(|l| l.me.is_empty() || l.members.is_empty() || l.members.iter().any(|m| m.eq_ignore_ascii_case(&l.me)));
        member && self.doc.want.is_none() && !self.doc.decisions
    }

    /// A click on the doc's text in preview (main.rs doc_pane): the editor opens with the caret on the clicked
    /// character, its line kept `below` points under the pane's top as it was.
    pub(crate) fn edit_doc_at(&mut self, ctx: &egui::Context, labels: &[md::DocLabel], pos: egui::Pos2, below: f32) {
        let byte = click_offset(&self.doc.text, labels, pos, |l, at| {
            let mut job = l.job.clone();
            job.wrap.max_width = l.rect.width() + 0.5;
            let g = ctx.fonts_mut(|f| f.layout_job(job));
            (g.text().to_string(), g.cursor_from_pos(at).index.into())
        });
        let text = &self.doc.text;
        let byte = (0..=byte.min(text.len())).rev().find(|&b| text.is_char_boundary(b)).unwrap_or(0);
        let c = text[..byte].chars().count();
        let id = egui::Id::new("doc_editor");
        let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(c))));
        state.store(ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
        (self.doc.editing, self.doc.want, self.doc.caret_at) = (true, None, Some((c, below)));
    }

    /// The room command goes over the live socket (or a one-off socket as the person when not live).
    pub(crate) fn room_cmd(&self, cmd: Value) {
        if let Some(room) = self.room_id.clone() {
            self.tx.send(Cmd::RoomCmd { room, cmd }).ok();
        }
    }

    /// The thread whose doc the pane shows: None = the room's (main, or ⋯ → Doc da sala).
    pub(crate) fn doc_epic(&self) -> Option<crate::api::Epic> {
        let e = self.current_epic()?;
        (self.doc.room_doc_in.as_deref() != Some(&e.id)).then(|| e.clone())
    }

    pub(crate) fn send_doc(&self, text: String, epic: &str) {
        let epic = if epic.is_empty() {
            Value::Null
        } else {
            json!(epic)
        };
        self.room_cmd(json!({"t": "doc", "text": text, "epic": epic}));
        self.room_cmd(json!({"t": "doc.get", "epic": epic}));
    }

    /// This doc's versions, newest first (the last `docVersions` answer, when it is for this doc).
    fn versions(&self) -> Vec<Value> {
        let epic = self.doc.key.as_ref().map_or("", |k| k.1.as_str());
        let v = self
            .room
            .as_ref()
            .and_then(|r| r.live.as_ref())
            .and_then(|l| l.doc_versions.as_ref());
        v.filter(|v| v["epic"].as_str().unwrap_or("") == epic)
            .and_then(|v| v["versions"].as_array().cloned())
            .unwrap_or_default()
    }

    /// The old version on screen, once doc.version answered.
    fn open_version(&self) -> Option<Value> {
        let v = self.room.as_ref()?.live.as_ref()?.doc_version.as_ref();
        arrived(self.doc.want, v).cloned()
    }

    /// The doc bar (48 px with its rule) and the editor's bookkeeping; `server` is the doc's text as the room has it.
    pub(crate) fn doc_bar(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        name: &str,
        epic: Option<&str>,
        server: &str,
    ) {
        let now = Instant::now();
        let key = (
            self.room_id.clone().unwrap_or_default(),
            epic.unwrap_or("").to_string(),
        );
        if self.doc.key.as_ref() != Some(&key) {
            if let (Some(t), Some(old)) = (self.doc.flush(now), self.doc.key.clone()) {
                self.send_doc(t, &old.1);
            }
            let (expanded, room_doc_in) = (self.doc.expanded, self.doc.room_doc_in.clone());
            // the log is the room's: it stays open across its threads (and on the first doc drawn)
            let decisions = self.doc.decisions && self.doc.key.as_ref().is_none_or(|k| k.0 == key.0);
            self.doc = DocEdit {
                expanded,
                room_doc_in,
                decisions,
                key: Some(key.clone()),
                ..Default::default()
            };
        }
        if !self.doc.asked
            && self
                .room
                .as_ref()
                .and_then(|r| r.live.as_ref())
                .is_some_and(|l| l.connected)
        {
            self.doc.asked = true;
            self.room_cmd(json!({"t": "doc.versions", "epic": if key.1.is_empty() { Value::Null } else { json!(key.1) }}));
        }
        if let Some(t) = self.doc.sync(server, now) {
            self.send_doc(t, &key.1);
        }
        if self.doc.typed.is_some() || self.doc.sent.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        // Esc leaves ⤢: App::esc_expanded (viewer.rs), at the frame's top

        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 47.0), Sense::hover());
        let (rule, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().rect_filled(rule, 0.0, p.border);
        let y = row.center().y;
        let mut x = row.right() - 8.0;
        // the bar's controls, right to left, 2 px apart
        fn slot(x: &mut f32, y: f32, w: f32) -> egui::Rect {
            *x -= w;
            let r = egui::Rect::from_min_size(pos2(*x, y - 16.0), vec2(w, 32.0));
            *x -= 2.0;
            r
        }
        let live = self.room.as_ref().is_some_and(|r| r.live.is_some());
        {
            let r = slot(&mut x, y, 32.0);
            self.hits.insert("doc_more".into(), r);
            if bar_button(ui, r, Icon::MoreH, self.doc.more, tr("Mais opções"), p).clicked() {
                self.doc.more = !self.doc.more;
            }
            if self.doc.more {
                let thread = self.current_epic().map(|e| e.id.clone());
                let shown = Menu::new(egui::Id::new("doc_more_menu"), r).align(Align::End).side(Side::Bottom, 6.0).min_width(224.0).show(ui.ctx(), |m| {
                    if let Some(thread) = thread {
                        let room_on = !self.doc.decisions && self.doc.room_doc_in.as_deref() == Some(thread.as_str());
                        let a = m.item(Item::new(tr("Doc da sala")).current(room_on));
                        self.hits.insert("doc_scope_room".into(), a.rect);
                        if a.clicked() {
                            (self.doc.room_doc_in, self.doc.decisions) = (Some(thread.clone()), false);
                        }
                        if m.item(Item::new(tr("Doc da thread")).current(!self.doc.decisions && !room_on)).clicked() {
                            (self.doc.room_doc_in, self.doc.decisions) = (None, false);
                        }
                        m.separator();
                    }
                    let d = m.item(Item::new(tr("Decisões")).icon(Icon::Flag).current(self.doc.decisions));
                    self.hits.insert("doc_decisions".into(), d.rect);
                    if d.clicked() {
                        self.doc.decisions = !self.doc.decisions;
                    }
                });
                if shown.close {
                    self.doc.more = false;
                }
            }
        }
        // Decisões: ← and the doc's name (back to it); no edit, versions or expand over the log
        if self.doc.decisions {
            let b = egui::Rect::from_min_size(pos2(row.left() + 8.0, y - 16.0), vec2(32.0, 32.0));
            self.hits.insert("decisions_back".into(), b);
            if bar_button(ui, b, Icon::ArrowLeft, false, tr("Voltar pro doc"), p).clicked() {
                self.doc.decisions = false;
            }
            let mut job = egui::text::LayoutJob::simple_singleline(name.to_string(), semibold(crate::ds::text::SM.size), p.foreground);
            job.wrap = egui::text::TextWrapping::truncate_at_width((x - b.right() - 16.0).max(40.0));
            let g = ui.fonts_mut(|f| f.layout_job(job));
            ui.painter().galley(pos2(b.right() + 2.0, y - g.size().y / 2.0), g, p.foreground);
            return;
        }
        // ⤢ is the side panel column's header (main.rs column_header): one expand, not two
        let r = slot(&mut x, y, 32.0);
        self.hits.insert("doc_edit".into(), r);
        if bar_button(
            ui,
            r,
            Icon::Pencil,
            self.doc.editing,
            tr(if self.doc.editing { "Pronto" } else { "Editar" }),
            p,
        )
        .clicked()
        {
            if self.doc.editing {
                if let Some(t) = self.doc.flush(now) {
                    self.send_doc(t, &key.1);
                }
                self.doc.editing = false;
            } else {
                (self.doc.editing, self.doc.want) = (true, None);
                ui.memory_mut(|m| m.request_focus(egui::Id::new("doc_editor")));
            }
        }
        // copy: the whole doc as Markdown (the web's: icon only, shown while the pointer is over the pane, ✓ "Copiado"
        // for 1.5 s; not in ⋯)
        {
            let copied = self.doc.copied.is_some_and(|t| now.duration_since(t) < COPIED_FOR);
            if !copied {
                self.doc.copied = None;
            }
            let r = slot(&mut x, y, 32.0);
            self.hits.insert("doc_copy".into(), r);
            if copied || ui.rect_contains_pointer(ui.max_rect()) {
                let (icon, tip) = if copied { (Icon::Check, tr("Copiado")) } else { (Icon::Copy, tr("Copiar doc")) };
                if bar_button(ui, r, icon, copied, tip, p).clicked() {
                    let text = if self.doc.editing { self.doc.text.clone() } else { server.to_string() };
                    ui.ctx().copy_text(text);
                    self.doc.copied = Some(now);
                }
            }
            if let Some(t) = self.doc.copied {
                ui.ctx().request_repaint_after(COPIED_FOR.saturating_sub(now.duration_since(t)));
            }
        }
        // the versions picker, in preview only and once there is a version (the web's)
        let versions = self.versions();
        let mut title_right = x;
        if !self.doc.editing && !versions.is_empty() && live {
            let n = versions.len();
            let shown = self.open_version();
            // the list says each version whole; the button only which one is open
            let room = self.room.clone().unwrap_or_default();
            let mut labels = vec![tr("Atual (ao vivo)").to_string()];
            labels.extend(versions.iter().enumerate().map(|(i, v)| format!("v{} · {} · {}", n - i, when(v["ts"].as_f64().unwrap_or(0.0), english()), who(&v["by"], &room))));
            let open = open_row(shown.as_ref(), &versions);
            let short = if open == 0 { tr("Ao vivo").to_string() } else { format!("v{}", n + 1 - open) };
            let g = ui.painter().layout_no_wrap(short, crate::ds::body(crate::ds::weight::MEDIUM), p.foreground);
            // the web's SelectTrigger `filled` at `xs`: a 28 pill, 10 at its sides, 6 to the 14 chevron (its label is
            // 12 there, 14 here: Rafael's rule, AGENTS.md "Type size")
            let w = g.size().x + 20.0 + 6.0 + 14.0;
            x -= 2.0;
            let r = slot(&mut x, y, w).shrink2(vec2(0.0, 2.0));
            title_right = r.left();
            let resp = ui.interact(r, egui::Id::new("doc_versions"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            self.hits.insert("doc_versions".into(), r);
            let c = crate::ds::colors(ui.ctx());
            ui.painter().rect_filled(r, radius::XL, if resp.hovered() || self.doc.picker { c.secondary_hover } else { p.muted });
            if resp.has_focus() && crate::ds::elevation::keyboard_focus(ui.ctx()) {
                crate::ds::elevation::focus_ring(ui.painter(), r, 14.0, c.ring);
            }
            ui.painter().galley(pos2(r.left() + 10.0, y - g.size().y / 2.0), g, p.foreground);
            icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(r.right() - 17.0, y), Vec2::splat(14.0)), Icon::ChevronDown, 14.0, p.muted_fg);
            let resp = if self.doc.picker { resp } else { resp.ds_tooltip_side(labels[open].as_str(), Side::Bottom, 0.0) };
            if resp.clicked() {
                self.doc.picker = !self.doc.picker;
                if self.doc.picker {
                    self.room_cmd(json!({"t": "doc.versions", "epic": if key.1.is_empty() { Value::Null } else { json!(key.1) }}));
                }
            }
            if self.doc.picker {
                let row_w = menu_width(ui, &labels);
                let shown = Menu::new(egui::Id::new("doc_versions_menu"), menu_anchor(r, row_w, ui.ctx().content_rect())).align(Align::Start).side(Side::Bottom, 4.0).min_width(0.0).show(ui.ctx(), |m| {
                    let ui = &mut *m.ui;
                    egui::ScrollArea::vertical().max_height(352.0).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (i, label) in labels.iter().enumerate() {
                            let row = menu_row(ui, row_w, label, i == open, p);
                            self.hits.insert(format!("doc_version_{i}"), row.rect);
                            if row.clicked() {
                                self.doc.picker = false;
                                self.doc.want = if i == 0 { None } else { versions[i - 1]["id"].as_i64() };
                                if let Some(id) = self.doc.want {
                                    self.room_cmd(json!({"t": "doc.version", "id": id}));
                                }
                            }
                        }
                    });
                });
                if shown.close {
                    self.doc.picker = false;
                }
            }
        }
        // the title: semibold 14, cut where the controls start; none when they leave it no room (a narrow pane)
        // it shrinks to nothing before the controls do (web min-w-0)
        let title_w = title_right - row.left() - 16.0 - 8.0;
        if title_w < 12.0 {
            return;
        }
        let mut job = egui::text::LayoutJob::simple_singleline(
            name.to_string(),
            semibold(crate::ds::text::SM.size),
            p.foreground,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(title_w);
        let g = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().galley(
            pos2(row.left() + 16.0, y - g.size().y / 2.0),
            g,
            p.foreground,
        );
    }

    /// The editor or an old version in place of the doc's preview; false = draw the preview.
    pub(crate) fn doc_body(&mut self, ui: &mut egui::Ui, p: &Palette) -> bool {
        let epic = self
            .doc
            .key
            .as_ref()
            .map(|k| k.1.clone())
            .unwrap_or_default();
        if self.doc.editing {
            if let Some(server) = self.doc.conflict.clone() {
                let (mut take, mut keep) = (false, false);
                Frame::new()
                    .fill(p.muted)
                    .stroke(Stroke::new(1.0, p.border))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(tr("O doc mudou enquanto você editava."))
                                .size(crate::ds::text::SM.size)
                                .color(p.foreground),
                        );
                        ui.horizontal(|ui| {
                            take =
                                crate::panels::button(ui, tr("Usar o atual"), false, p).clicked();
                            keep = crate::panels::button(ui, tr("Manter o meu"), true, p).clicked();
                        });
                    });
                if take {
                    (self.doc.text, self.doc.base, self.doc.typed) = (server.clone(), server, None);
                    self.doc.conflict = None;
                } else if keep {
                    // ours wins: the server's becomes a version (nothing lost), ours goes now
                    (self.doc.base, self.doc.conflict) = (server, None);
                    if let Some(t) = self.doc.flush(Instant::now()) {
                        self.send_doc(t, &epic);
                    }
                }
            }
            let foot = 33.0;
            let h = (ui.available_height() - foot).max(80.0);
            let mut area = egui::ScrollArea::vertical().id_salt("doc_editor_scroll").max_height(h).auto_shrink(false);
            if let Some(y) = self.doc.scroll_to.take() {
                area = area.vertical_scroll_offset(y);
            }
            let caret_at = self.doc.caret_at.take();
            let mut caret_y = None;
            let scrolled = area
                .show(ui, |ui| {
                    let dark = crate::ds::is_dark(ui.ctx());
                    let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                        ui.fonts_mut(|f| f.layout_job(doc_text::job(buf.as_str(), wrap, dark, false, p)))
                    };
                    ui.visuals_mut().text_cursor.stroke = Stroke::new(2.0, p.foreground);
                    let out = egui::TextEdit::multiline(&mut self.doc.text)
                        .id(egui::Id::new("doc_editor"))
                        .font(FontId::monospace(doc_text::SIZE))
                        // the web's: 16 around the text, then the editor's own 4 above and 6 / 2 at a line's sides
                        // (the padding goes in the frame: `margin()` is ignored once there is one)
                        .frame(Frame::NONE.inner_margin(Margin { left: 22, right: 18, top: 21, bottom: 19 }))
                        .desired_width(f32::INFINITY)
                        .desired_rows(((h - 40.0) / doc_text::LINE) as usize)
                        .lock_focus(true)
                        .layouter(&mut layouter)
                        .show(ui);
                    let bold = ui.fonts_mut(|f| f.layout_job(doc_text::job(&self.doc.text, out.galley.job.wrap.max_width, dark, true, p)));
                    ui.painter().with_clip_rect(out.text_clip_rect).galley(out.galley_pos + vec2(0.5, 0.0), bold, p.foreground);
                    for (r, color) in doc_text::underlines(&self.doc.text, &out.galley, dark, p) {
                        ui.painter().with_clip_rect(out.text_clip_rect).rect_filled(r.translate(out.galley_pos.to_vec2()), 0.0, color);
                    }
                    self.hits.insert(
                        "doc_editor".into(),
                        out.response.rect.intersect(ui.clip_rect()),
                    );
                    if out.response.changed() {
                        self.doc.typed = Some(Instant::now());
                    }
                    // where the clicked character's line is, from the scroll area's top
                    if let Some((c, below)) = caret_at {
                        let at = out.galley.pos_from_cursor(egui::text::CCursor::new(c));
                        caret_y = Some((out.galley_pos.y + at.top() - ui.min_rect().top(), below));
                    }
                });
            if let Some((y, below)) = caret_y {
                self.doc.scroll_to = Some((y - below).clamp(0.0, (scrolled.content_size.y - scrolled.inner_rect.height()).max(0.0)));
                ui.ctx().request_repaint();
            }
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), foot), Sense::hover());
            ui.painter()
                .hline(r.x_range(), r.top(), Stroke::new(1.0, p.border));
            let status = if self.doc.pending() {
                tr("Alterações enviadas; confirmação pendente.")
            } else {
                tr("Edição em texto simples, pela conexão da sala.")
            };
            ui.painter().text(
                pos2(r.left() + 12.0, r.center().y),
                Align2::LEFT_CENTER,
                status,
                crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR),
                p.muted_fg,
            );
            return true;
        }
        let Some(v) = self.open_version() else {
            return false;
        };
        let versions = self.versions();
        let n = versions.len()
            - versions
                .iter()
                .position(|x| x["id"] == v["id"])
                .unwrap_or(versions.len());
        let room = self.room.clone().unwrap_or_default();
        let (mut restore, mut back, mut chat) = (false, false, false);
        egui::ScrollArea::vertical()
            .id_salt("doc_version")
            .auto_shrink(false)
            .show(ui, |ui| {
                Frame::new().inner_margin(Margin { left: 12, right: 12, top: 12, bottom: 0 }).show(ui, |ui| {
                    let card = Frame::new().fill(p.muted).stroke(Stroke::new(1.0, p.border)).corner_radius(radius::CONTROL).inner_margin(Margin::same(12)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                        let head = format!("{} {n} · {} · {}", tr("Versão"), when(v["ts"].as_f64().unwrap_or(0.0), english()), who(&v["by"], &room));
                        ui.label(RichText::new(head).font(md::bold(crate::ds::text::SM.size)).line_height(Some(20.0)).color(p.foreground));
                        ui.horizontal_wrapped(|ui| {
                            let mut b = |label: &str, variant: Variant, hit: &str| {
                                let r = ui.add(Button::new(label).variant(variant).size(Size::Sm));
                                self.hits.insert(hit.into(), r.rect);
                                r.clicked()
                            };
                            chat = b(tr("Ver na conversa"), Variant::Ghost, "doc_version_chat");
                            restore = b(tr("Restaurar"), Variant::Default, "doc_version_restore");
                            back = b(tr("Voltar ao atual"), Variant::Ghost, "doc_version_back");
                        });
                    });
                    self.hits.insert("doc_version_open".into(), card.response.rect);
                });
                Frame::new()
                    .inner_margin(Margin {
                        left: 16,
                        right: 16,
                        top: 16,
                        bottom: 12,
                    })
                    .show(ui, |ui| {
                        ui.set_max_width(ui.clip_rect().width() - 40.0);
                        md::doc(ui, v["text"].as_str().unwrap_or(""), p);
                    });
            });
        if chat {
            let loaded: Vec<(i64, Option<String>)> = room.messages.iter().map(|m| (m.id, m.epic_id.clone())).collect();
            let at = version_message(&loaded, &epic, v["msg_id"].as_i64().unwrap_or(0));
            self.jump_to(at, (!epic.is_empty()).then(|| epic.clone()));
        }
        self.doc.restoring |= restore;
        if self.doc.restoring {
            let about = tr("O doc atual vira uma versão também, nada se perde.");
            let a = crate::board::confirm(self, ui.ctx(), "doc_restore_confirm", tr("Restaurar esta versão?"), about, tr("Restaurar"), Variant::Default, false, None);
            self.doc.restoring = !(a.yes || a.no);
            if a.yes {
                self.send_doc(v["text"].as_str().unwrap_or("").to_string(), &epic);
                self.doc.want = None;
            }
        }
        if back {
            self.doc.want = None;
        }
        true
    }

    /// The bench's doc checks (DECO_PROBE), judged after the script: None = not there yet.
    pub(crate) fn doc_verdict(&self, name: &str, waited: bool) -> Option<(bool, String)> {
        let out = |ok: bool, d: String| if ok || waited { Some((ok, d)) } else { None };
        match name {
            "doc_edit_saves" => {
                let doc = self
                    .room
                    .as_ref()
                    .map(|r| r.doc.clone())
                    .unwrap_or_default();
                let ok = !self.doc.editing
                    && !self.doc.pending()
                    && doc.contains("Editado pelo desktop");
                out(
                    ok,
                    format!(
                        "editing: {}, room doc has the edit: {}",
                        self.doc.editing,
                        doc.contains("Editado pelo desktop")
                    ),
                )
            }
            "doc_versions" => {
                let v = self.open_version();
                out(
                    v.is_some() && self.hits.contains_key("doc_version_open"),
                    format!(
                        "versions: {}, open: {:?}",
                        self.versions().len(),
                        v.map(|v| v["id"].clone())
                    ),
                )
            }
            _ => crate::board::verdict(self, name, waited),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_chars_drop_the_marks() {
        let s: String = shown_chars("**Agora:** a [nota](https://x.y/1.11) e `md`").iter().map(|c| c.0).collect();
        assert_eq!(s, "Agora: a nota e md");
    }

    #[test]
    fn a_click_lands_on_its_character_in_the_source() {
        let line = "**Agora:** a beta e a [nota da versão](https://x.y/n.1). Fim";
        let shown = "Agora: a beta e a nota da versão. Fim";
        // on "beta": 9 characters in
        assert_eq!(&line[source_at(line, 0, 0, shown, 9)..][..4], "beta");
        // inside the link's label
        let at = shown.find("versão").unwrap();
        assert!(line[source_at(line, 0, 0, shown, shown[..at].chars().count())..].starts_with("versão]"));
        // after the link: ". Fim" (not a dot inside the URL)
        let dot = shown.chars().count() - 5;
        assert_eq!(&line[source_at(line, 0, 0, shown, dot)..], ". Fim");
        // past the end: the line's end
        assert_eq!(source_at(line, 0, 0, shown, 999), line.len());
    }

    #[test]
    fn a_task_skips_its_box() {
        let line = "- [ ] Ícone novo";
        // the label shows "☐ Ícone novo" (2 characters before the text)
        let at = source_at(line, 6, 2, "☐ Ícone novo", 4);
        assert_eq!(&line[at..], "one novo");
    }

    #[test]
    fn repeated_lines_are_told_apart() {
        let doc = "# A\n- x\n\n> - x\n- x\n";
        assert_eq!(line_in(doc, "- x", 0), Some(4));
        assert_eq!(line_in(doc, "- x", 1), Some(11)); // the quote's, after its "> "
        assert_eq!(line_in(doc, "- x", 2), Some(15));
        assert_eq!(line_in(doc, "- x", 3), None);
    }

    fn label(line: &str, top: f32) -> md::DocLabel {
        md::DocLabel {
            rect: egui::Rect::from_min_size(egui::pos2(0.0, top), egui::vec2(200.0, 20.0)),
            job: Default::default(),
            line: line.into(),
            body: 0,
            skip: 0,
        }
    }

    #[test]
    fn a_click_opens_the_editor_where_it_landed() {
        let doc = "# Título\n\nUm parágrafo.\n\nOutro parágrafo.";
        let labels = [label("# Título", 0.0), label("Um parágrafo.", 30.0), label("Outro parágrafo.", 60.0)];
        // the second paragraph, 3 characters in: what char_at says the label shows there
        let at = click_offset(doc, &labels, egui::pos2(20.0, 65.0), |_, _| ("Outro parágrafo.".into(), 3));
        assert_eq!(&doc[at..], "ro parágrafo.");
        // between the paragraphs: the end of the one above
        let gap = click_offset(doc, &labels, egui::pos2(20.0, 55.0), |_, _| unreachable!());
        assert_eq!(&doc[..gap], "# Título\n\nUm parágrafo.");
        // above everything: the start
        assert_eq!(click_offset(doc, &labels, egui::pos2(20.0, -5.0), |_, _| unreachable!()), 0);
    }
}
