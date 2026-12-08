//! Every write the web makes from a room, as the person, with the web's UI: reactions (web chat/MessageActions,
//! MessageReactions, reactions.ts), reply, start a thread, edit and delete your message, answers to an agent's
//! choices, cards and permission asks (chat-interactive), polls, and the tasks/thread status writes
//! (tasks/TaskList, room-sidebar/EpicActions). Each is a room command (shared/commands.ts) sent on the live room
//! socket (src/live.rs); with no live session, on a socket of its own as the person, or the old /mcp tool when the
//! write has one. The bench's `write_*` checks drive these through probe steps (`probe_script`).

use crate::api::{Message, Room, display_text};
use crate::ds::button::{Button, Variant};
use crate::ds::dialog::{self, Dialog};
use crate::ds::float::Align;
use crate::ds::menu::{Item, Menu};
use crate::ds::{motion, radius};
use crate::icons::{self, Icon};
use crate::md::semibold;
use crate::probe::{Step, key, steps, text, wait};
use crate::theme::Palette;
use crate::i18n::{tr, trf};
use crate::{App, Cmd, View, live, live_ui, person};
use crate::ds::tooltip::{DsTooltip, Side, Tip};
use egui::{Color32, FontId, Frame, Key, Margin, Modifiers, Rect, RichText, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The web's quick reactions (reactions.ts QUICK_REACTIONS); the hover toolbar keeps the first three.
pub const QUICK: [&str; 8] = ["👍", "❤️", "😂", "🎉", "👀", "✅", "🙏", "🔥"];
/// The picker past the quick ones. ponytail: a fixed grid, not the web's searchable EmojiPicker; add search when asked.
const MORE: [&str; 24] = [
    "😀", "😅", "😍", "🤔", "😮", "😢", "😡", "🤯", "🙌", "👏", "💪", "🤝", "👎", "💯", "🚀", "⭐", "💡", "⚠️", "❌", "➕",
    "👋", "☕", "🍕", "🎯",
];
const PURPLE: Color32 = Color32::from_rgb(0xa5, 0x95, 0xff);

/// The room commands this module sends (an answer to one of them counts as done).
pub const WRITES: [&str; 14] = ["msg", "react", "msg.edit", "msg.delete", "epic", "epic.del", "task.toggle", "task.add", "task.rename", "task.assign", "epic.status", "vote", "poll.close", "poll.create"];

/// The open "Histórico da mensagem": its message, the last `history` answer when it asked (it shows only a newer one,
/// never a list cached from before an edit) and when it asked (no answer in `HISTORY_WAIT`: the failure text).
#[derive(Clone, Copy, Debug)]
pub struct HistoryAsk {
    pub id: i64,
    pub after: u64,
    pub at: Instant,
}

/// How long the history dialog waits for the room's answer (an old server, a dropped socket) before saying it failed.
const HISTORY_WAIT: Duration = Duration::from_secs(10);

/// What the room's writes keep between frames.
#[derive(Default)]
pub struct Acts {
    /// "Histórico da mensagem" open on a message (the room owner's, web MessageActions `showingHistory`).
    pub history: Option<HistoryAsk>,
    /// The message the composer answers (its quote card above the field); the next send carries `reply_to`.
    pub reply: Option<i64>,
    /// Your message being edited in place, and its text.
    editing: Option<(i64, String, bool)>,
    /// The edit was opened with ↑ from the composer: closing it gives the composer its focus back (web editing.ts returnTo).
    return_to_composer: bool,
    /// The edit box's emoji picker, open with its search.
    edit_emoji: Option<String>,
    /// The emoji picker / the ⋯ menu open on this message's toolbar, and the popup's rect.
    picker: Option<(i64, Rect)>,
    more: Option<(i64, Rect)>,
    /// The message a click pinned (its toolbar stays without the pointer, so the mouse can travel to it) and the
    /// last pass its row was drawn in: a row no longer drawn (another room or thread) holds nothing.
    pinned: Option<(i64, u64)>,
    /// What was just copied from a message's toolbar (message, from the bar itself rather than ⋯, when): its button
    /// says "Copiado" with a check for 1.5 s (web MessageActions `copied`).
    copied: Option<(i64, bool, f64)>,
    pub(crate) confirm: Option<Confirm>,
    /// Picked options of a multi-choice question, by message.
    picks: HashMap<i64, Vec<i32>>,
    /// Task being renamed (id, text).
    pub renaming: Option<(String, String)>,
    /// Writes the room took (the bench waits on it).
    pub done: u32,
}

pub(crate) enum Confirm {
    Delete(i64),
    /// People: remove someone (or cancel their invite: `invited`), or decline an access request (`deny`).
    People { email: String, deny: bool, invited: bool },
    /// A permission ask's answer: (message, thread, "Aprovar"/"Negar").
    Answer(i64, String, String),
    ClosePoll(String),
}

/// A message's link, as the web's MessageActions copies it: `<origin>/b/<room>[?t=<thread>]#m<id>`.
pub fn message_link(origin: &str, room: &str, thread: Option<&str>, id: i64) -> String {
    let t = thread.filter(|t| !t.is_empty() && *t != "main").map(|t| format!("?t={}", crate::person::url_encode(t))).unwrap_or_default();
    format!("{origin}/b/{room}{t}#m{id}")
}

/// A random id of `n` hex digits (a thread id is 8, a send's client_id 16).
/// Items of `widths` in rows of `max` with `gap` between them, as CSS flex-wrap: each row takes what fits, an item
/// wider than `max` gets a row of its own.
fn wrap_rows(widths: &[f32], max: f32, gap: f32) -> Vec<std::ops::Range<usize>> {
    let (mut rows, mut start, mut x) = (vec![], 0, 0.0);
    for (k, w) in widths.iter().enumerate() {
        if k > start && x + gap + w > max {
            rows.push(start..k);
            (start, x) = (k, 0.0);
        }
        x += if k > start { gap } else { 0.0 } + w;
    }
    if start < widths.len() {
        rows.push(start..widths.len());
    }
    rows
}

fn hex_id(n: usize) -> String {
    crate::random_bytes(n.div_ceil(2)).iter().map(|x| format!("{x:02x}")).collect::<String>()[..n].to_string()
}

pub fn client_id() -> String {
    hex_id(16)
}

/// The app a person's `msg` says it was sent from (`sent_via`, decocms/chat shared/commands.ts): the server keeps it
/// on the message only when the author turned on "Mostrar de onde envio minhas mensagens" (the web's settings).
pub const SENT_VIA: &str = if cfg!(target_os = "macos") {
    "mac"
} else if cfg!(target_os = "windows") {
    "windows"
} else {
    "linux"
};

/// A probe that really writes: only the bench's `write_*` checks, and only against a loopback server.
pub fn probe_writes(name: &str) -> bool {
    let origin = std::env::var("DECO_ORIGIN").unwrap_or_default();
    name.starts_with("write_") && (origin.starts_with("http://127.0.0.1") || origin.starts_with("http://localhost"))
}

/// The message a write check aims at (the bench posts it just before): `DECO_PROBE_MSG`.
pub fn probe_msg() -> Option<i64> {
    std::env::var("DECO_PROBE_MSG").ok()?.parse().ok()
}

fn author(m: &Message) -> String {
    person(&m.from).1
}

/// The web's threadTitle: the first line, no Markdown, at most 60 characters cut at a word.
fn thread_title(text: &str) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let line = line.trim_start_matches(['#', '>']).replace("**", "").replace('`', "");
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= 60 {
        return line;
    }
    let cut: String = line.chars().take(60).collect();
    let at = cut.rfind(' ').filter(|&i| i > 30).unwrap_or(cut.len());
    format!("{}…", cut[..at].trim_end())
}

/// The answer to an agent's question/card/ask: its person's first non-agent reply (eligibility.ts answerOf).
pub fn answer_of<'a>(room: &'a Room, m: &Message) -> Option<&'a Message> {
    room.messages.iter().filter(|a| a.reply_to == Some(m.id) && author(a) == author(m) && !a.by_agent).min_by_key(|a| a.id)
}

/// Emoji in a tooltip line: without the presentation selector (the font draws the bare glyph).
fn glyph(e: &str) -> String {
    e.replace('\u{fe0f}', "")
}

/// The web's toolbarReactions: the three quick ones, then any other you gave.
fn toolbar_reactions(m: &Message, me: &str) -> Vec<String> {
    let mut out: Vec<String> = QUICK[..3].iter().map(|s| s.to_string()).collect();
    for (e, who) in m.reactions.iter().flatten() {
        if !out.contains(e) && who.as_array().is_some_and(|w| w.iter().any(|x| x == me)) {
            out.push(e.clone());
        }
    }
    out
}

enum Bar {
    React(String),
    Picker,
    Reply,
    Edit,
    Thread,
    Copy,
    More,
}

impl App {
    /// Who you are in this room (the live socket's `me`, else the CLI session's email).
    pub fn me_email(&self) -> String {
        self.room.as_ref().and_then(|r| r.live.as_ref()).map(|l| l.me.clone()).filter(|m| !m.is_empty()).unwrap_or_else(|| self.me.clone())
    }

    pub(crate) fn name_of(&self, email: &str) -> String {
        if email == self.me_email() {
            return tr("você").into();
        }
        if let Some(base) = email.strip_suffix("#agent") {
            return trf("Claude de {who}", &[("who", &self.name_of(base))]);
        }
        match self.room.as_ref().and_then(|r| r.live.as_ref()) {
            Some(l) => l.name(email),
            None => email.split('@').next().unwrap_or(email).to_string(),
        }
    }

    /// A room write as the person: a room command on the live socket (`Cmd::RoomCmd`); with no live session, `mcp`
    /// (the old tool) when the write has one, else a socket of its own. The bench's probe records it, and only its
    /// `write_*` checks really send it (to a loopback server).
    pub fn act(&mut self, method: &str, params: Value, mcp: Option<(&'static str, Value)>) {
        if let Some(p) = self.probe.as_mut() {
            p.sent = Some(format!("{method} {params}"));
            if !probe_writes(&p.name) {
                return;
            }
        }
        let Some(room) = self.room_id.clone() else { return };
        let live = self.room.as_ref().is_some_and(|r| r.live.is_some());
        let cmd = match (live, mcp) {
            (false, Some((tool, mut args))) => {
                args["room_id"] = json!(room);
                Cmd::Write { room, tool, args }
            }
            (_, _) => {
                let mut cmd = params;
                cmd["t"] = json!(method);
                Cmd::RoomCmd { room, cmd }
            }
        };
        self.tx.send(cmd).ok();
    }

    /// Posts `text` as the answer to message `m` (a card button, a permission ask): one click, one answer.
    fn answer(&mut self, m: &Message, text: &str) {
        let thread = m.epic_id.clone().unwrap_or_else(|| "main".into());
        self.act("msg", json!({"thread": thread, "text": text, "files": [], "reply_to": m.id, "client_id": client_id(), "sent_via": SENT_VIA}), None);
    }

    /// The web's canAnswer: an agent's message of yours with no answer yet.
    pub fn can_answer(&self, room: &Room, m: &Message) -> bool {
        m.by_agent && author(m) == self.me_email() && answer_of(room, m).is_none()
    }

    // ---- the hover toolbar (chat/MessageActions.svelte) ----

    /// The floating toolbar over a hovered message: reactions, 🙂, a rule, then reply / edit / thread on yours, reply /
    /// copy on someone else's, and ⋯ with the rest (copy, thread, delete). Returns the rect it (and its popup) covers.
    pub fn message_toolbar(&mut self, ui: &mut egui::Ui, room: &Room, m: &Message, anchor: egui::Pos2, copy: &str, p: &Palette) -> Rect {
        let me = self.me_email();
        let mine = author(m) == me && !m.by_agent;
        let thread = room.epics.iter().find(|e| e.from_message_id == Some(m.id)).map(|e| e.id.clone());
        let can_thread = thread.is_some() || (m.tag.is_none() && m.from != "@vibe");
        let can_edit = mine && !m.deleted && !m.text.is_empty();
        let owner = room.live.as_ref().is_some_and(|l| !l.owner.is_empty() && l.owner == me);
        let can_delete = !m.deleted && thread.is_none() && (mine || owner);
        let can_react = !m.deleted && m.from != "@vibe" && m.tag.as_deref() != Some("reminder");
        let mut items: Vec<(Bar, String)> = vec![];
        let now = ui.input(|i| i.time);
        let copied = self.acts.copied.filter(|c| c.0 == m.id && now - c.2 < 1.5).map(|c| c.1);
        if copied.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
        let reacted = |e: &str| m.reactions.as_ref().and_then(|r| r.get(e)).and_then(|w| w.as_array()).is_some_and(|w| w.iter().any(|x| x == &me));
        if can_react {
            for e in toolbar_reactions(m, &me) {
                let tip = if reacted(&e) { trf("Tirar sua reação {emoji}", &[("emoji", &e)]) } else { trf("Reagir com {emoji}", &[("emoji", &e)]) };
                items.push((Bar::React(e), tip));
            }
            items.push((Bar::Picker, tr("Mais reações").into()));
        }
        let split = items.len();
        let thread_tip = tr(if thread.is_some() { "Abrir thread" } else { "Criar thread" });
        items.push((Bar::Reply, tr("Responder").into()));
        if mine {
            if can_edit {
                items.push((Bar::Edit, tr("Editar mensagem").into()));
            }
            if can_thread {
                items.push((Bar::Thread, thread_tip.into()));
            }
        } else {
            items.push((Bar::Copy, tr(if copied == Some(true) { "Copiado" } else { "Copiar texto" }).into()));
        }
        // the ⋯ menu: what the bar left out (web menuGroups), delete last
        let menu: Vec<(&str, &str)> = [
            (mine, "copy", tr("Copiar texto")),
            (!mine && can_thread, "thread", thread_tip),
            (!mine && can_edit, "edit", tr("Editar mensagem")),
            (true, "link", tr("Copiar link")),
            // the room owner's, on a message edited or deleted (web Message.svelte `history`)
            (owner && (m.edited || m.deleted), "history", tr("Ver histórico da mensagem")),
            (can_delete, "delete", tr("Apagar mensagem")),
        ]
        .into_iter()
        .filter(|x| x.0)
        .map(|x| (x.1, x.2))
        .collect();
        if !menu.is_empty() {
            items.push((Bar::More, tr(if copied == Some(false) { "Copiado" } else { "Mais ações" }).into()));
        }
        let n = items.len();
        let size = vec2(4.0 + n as f32 * 30.0 + if split > 0 { 9.0 } else { 0.0 } + 2.0, 36.0);
        let rect = Rect::from_min_size(anchor - vec2(size.x, 0.0), size);
        // A scroll with the pointer over the bar: leave it out this frame, so the message list under it takes the scroll
        // (its layer on top held the pointer, and the list stopped scrolling under it).
        if ui.input(|i| i.smooth_scroll_delta != Vec2::ZERO || i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. }))) && ui.ctx().pointer_hover_pos().is_some_and(|q| rect.contains(q)) {
            return rect;
        }
        let mut act = None;
        // Middle: over the list, under every popover and menu (Foreground: "Visto por", the picker, ⋯, cards)
        egui::Area::new(egui::Id::new(("toolbar", m.id))).order(egui::Order::Middle).fixed_pos(rect.min).show(ui.ctx(), |ui| {
            ui.set_min_size(rect.size()); // the layer takes the pointer only over what it holds
            let painter = ui.painter();
            painter.add(egui::epaint::RectShape::filled(rect.translate(vec2(0.0, 2.0)), 99.0, Color32::from_black_alpha(14)).with_blur_width(8.0));
            painter.rect(rect, radius::BUTTON, p.card, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
            let mut x = rect.left() + 4.0;
            for (i, (item, tip)) in items.iter().enumerate() {
                if i == split && split > 0 {
                    ui.painter().rect_filled(Rect::from_center_size(pos2(x + 3.5, rect.center().y), vec2(1.0, 16.0)), 0.0, p.border);
                    x += 9.0;
                }
                let r = Rect::from_min_size(pos2(x, rect.top() + 4.0), Vec2::splat(28.0));
                x += 30.0;
                let resp = ui.interact(r, egui::Id::new(("tb", m.id, i)), Sense::click()).ds_tip(Tip::new(tip.as_str()).group("message_actions").keep_on_click());
                let open = matches!(item, Bar::Picker) && self.acts.picker.is_some_and(|x| x.0 == m.id)
                    || matches!(item, Bar::More) && self.acts.more.is_some_and(|x| x.0 == m.id);
                let yours = match item {
                    Bar::React(e) => reacted(e),
                    _ => false,
                };
                if yours {
                    ui.painter().circle(r.center(), 13.5, PURPLE.gamma_multiply(0.15), Stroke::new(1.0, PURPLE.gamma_multiply(0.6)));
                } else if resp.hovered() || open {
                    ui.painter().circle_filled(r.center(), 14.0, p.accent);
                }
                let fg = if resp.hovered() || open { p.foreground } else { p.muted_fg };
                let name = match item {
                    Bar::React(e) => {
                        crate::emoji::paint(ui, Rect::from_center_size(r.center(), Vec2::splat(18.0)), e);
                        format!("tb_react_{e}")
                    }
                    Bar::Picker => {
                        icons::paint(ui.painter(), r, Icon::Smile, 16.0, fg);
                        "tb_picker".into()
                    }
                    Bar::Reply => {
                        icons::paint(ui.painter(), r, Icon::ReplyBack, 16.0, fg);
                        "tb_reply".into()
                    }
                    Bar::Edit => {
                        icons::paint(ui.painter(), r, Icon::Pencil, 15.0, fg);
                        "tb_edit".into()
                    }
                    Bar::Thread => {
                        icons::paint(ui.painter(), r, Icon::Branch, 16.0, fg);
                        "tb_thread".into()
                    }
                    Bar::Copy => {
                        icons::paint(ui.painter(), r, if copied == Some(true) { Icon::Check } else { Icon::Copy }, 16.0, fg);
                        "tb_copy".into()
                    }
                    Bar::More => {
                        icons::paint(ui.painter(), r, if copied == Some(false) { Icon::Check } else { Icon::MoreH }, 16.0, fg);
                        "tb_more".into()
                    }
                };
                self.hits.insert(name, r);
                if resp.clicked() {
                    act = Some(i);
                }
            }
        });
        let mut covered = rect;
        // the emoji picker: the quick eight, then more, in a grid above the bar's right end
        if let Some((id, _)) = self.acts.picker.filter(|x| x.0 == m.id) {
            let all: Vec<&str> = QUICK.iter().chain(MORE.iter()).copied().collect();
            let cols = 8;
            let pick_size = vec2(8.0 + cols as f32 * 32.0, 8.0 + all.len().div_ceil(cols) as f32 * 32.0);
            let at = pos2(rect.right() - pick_size.x, rect.top() - pick_size.y - 6.0);
            let pr = Rect::from_min_size(at, pick_size);
            let mut picked = None;
            egui::Area::new(egui::Id::new(("picker", id))).order(egui::Order::Foreground).fixed_pos(at).show(ui.ctx(), |ui| {
            ui.set_min_size(pr.size()); // the layer takes the pointer only over what it holds
                ui.painter().rect(pr, 12.0, p.card, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                for (i, e) in all.iter().enumerate() {
                    let r = Rect::from_min_size(at + vec2(4.0 + (i % cols) as f32 * 32.0, 4.0 + (i / cols) as f32 * 32.0), Vec2::splat(32.0));
                    let resp = ui.interact(r, egui::Id::new(("pick", id, i)), Sense::click()).ds_tooltip(trf("Reagir com {emoji}", &[("emoji", e)]));
                    if resp.hovered() {
                        ui.painter().rect_filled(r.shrink(2.0), radius::MD, p.accent);
                    }
                    crate::emoji::paint(ui, Rect::from_center_size(r.center(), Vec2::splat(22.0)), e);
                    self.hits.insert(format!("pick_{e}"), r);
                    if resp.clicked() {
                        picked = Some(e.to_string());
                    }
                }
            });
            self.acts.picker = Some((id, pr));
            covered = covered.union(pr);
            if let Some(e) = picked {
                self.acts.picker = None;
                self.act("react", json!({"id": m.id, "emoji": e}), None);
            }
        }
        // the ⋯ menu, under the bar's right end
        if let Some((id, _)) = self.acts.more.filter(|x| x.0 == m.id) {
            // MessageActions: a DropdownMenu at the bar's end (align end, 6 below)
            let anchor = rect;
            let mut chosen = None;
            let shown = Menu::new(egui::Id::new(("more", id)), anchor).align(Align::End).side(Side::Bottom, 6.0).min_width(200.0).show(ui.ctx(), |mm| {
                for (k, label) in &menu {
                    if *k == "delete" && menu.len() > 1 {
                        mm.separator();
                    }
                    let icon = match *k {
                        "copy" => Icon::Copy,
                        "thread" => Icon::Branch,
                        "edit" => Icon::Pencil,
                        "link" => Icon::LinkExternal,
                        "history" => Icon::Clock,
                        _ => Icon::Trash,
                    };
                    let mut item = Item::new(*label).icon(icon);
                    if *k == "delete" {
                        item = item.destructive();
                    }
                    let resp = mm.item(item);
                    self.hits.insert(format!("menu_{k}"), resp.rect);
                    if resp.clicked() {
                        chosen = Some(*k);
                    }
                }
            });
            let mr = shown.rect;
            self.acts.more = Some((id, mr));
            covered = covered.union(mr);
            if let Some(k) = chosen {
                self.acts.more = None;
                match k {
                    "copy" => {
                        ui.ctx().copy_text(copy.to_string());
                        self.acts.copied = Some((m.id, false, now));
                    }
                    "thread" => self.thread_from(m, thread.clone()),
                    "edit" => (self.acts.editing, self.acts.return_to_composer) = (Some((m.id, m.text.clone(), true)), false),
                    "link" => {
                        ui.ctx().copy_text(message_link(&crate::jobs::origin(), &room.room_id, m.epic_id.as_deref(), m.id));
                        self.acts.copied = Some((m.id, false, now));
                    }
                    "history" => self.open_history(m.id),
                    _ => self.acts.confirm = Some(Confirm::Delete(m.id)),
                }
            } else if shown.close {
                self.acts.more = None;
            }
        }
        // a click anywhere else closes the popups
        let pressed = ui.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten());
        if let Some(at) = pressed.filter(|at| !covered.contains(*at)) {
            let _ = at;
            self.acts.picker = None;
            self.acts.more = None;
        }
        match act.map(|i| &items[i].0) {
            Some(Bar::React(e)) => {
                let e = e.clone();
                self.act("react", json!({"id": m.id, "emoji": e}), None);
            }
            Some(Bar::Picker) => self.acts.picker = if self.acts.picker.is_some() { None } else { Some((m.id, Rect::NOTHING)) },
            Some(Bar::More) => self.acts.more = if self.acts.more.is_some() { None } else { Some((m.id, Rect::NOTHING)) },
            Some(Bar::Reply) => {
                self.acts.reply = Some(m.id);
                ui.memory_mut(|mem| mem.request_focus(egui::Id::from("composer")));
            }
            Some(Bar::Edit) => (self.acts.editing, self.acts.return_to_composer) = (Some((m.id, m.text.clone(), true)), false),
            Some(Bar::Thread) => self.thread_from(m, thread),
            Some(Bar::Copy) => {
                ui.ctx().copy_text(copy.to_string());
                self.acts.copied = Some((m.id, true, now));
            }
            None => {}
        }
        covered
    }

    /// Whether this message keeps its toolbar up without the pointer (a click pinned it, or a popup of it is open).
    pub fn toolbar_held(&self, id: i64) -> bool {
        self.acts.pinned.is_some_and(|x| x.0 == id) || self.acts.picker.is_some_and(|x| x.0 == id) || self.acts.more.is_some_and(|x| x.0 == id)
    }

    /// Another room: message ids restart at 1 in each, so whatever names one by id (the pinned toolbar, its popups, the
    /// reply above the composer, an edit in place) would land on another message there. Lets go of all of it.
    pub fn forget_room_messages(&mut self) {
        (self.acts.pinned, self.acts.picker, self.acts.more, self.acts.reply) = (None, None, None, None);
        (self.acts.editing, self.acts.edit_emoji, self.acts.return_to_composer) = (None, None, false);
        self.acts.history = None;
    }

    /// Whether another message's toolbar is pinned: then a hover elsewhere brings up no second bar.
    pub fn pinned_elsewhere(&self, ctx: &egui::Context, id: i64) -> bool {
        self.acts.pinned.is_some_and(|(x, pass)| x != id && pass + 1 >= ctx.cumulative_pass_nr())
    }

    /// A click on the message pins its toolbar; a click outside the message and its bar (and popups), or Esc, lets it
    /// go. `over_row` / `over_bar` are the pointer tests the caller already made (a layer on top hides the row).
    pub fn pin_toolbar(&mut self, ui: &egui::Ui, id: i64, over_row: bool, over_bar: bool) {
        let (clicked, esc) = ui.input(|i| (i.pointer.primary_clicked(), i.key_pressed(egui::Key::Escape)));
        let pass = ui.ctx().cumulative_pass_nr();
        let mine = self.acts.pinned.is_some_and(|x| x.0 == id);
        // back to a room whose pinned row went undrawn: the pin went with it
        let stale = self.acts.pinned.is_some_and(|x| x.0 == id && x.1 + 1 < pass);
        if clicked && over_row && !over_bar {
            self.acts.pinned = Some((id, pass));
        } else if mine && (stale || esc || (clicked && !over_row && !over_bar)) {
            self.acts.pinned = None;
        } else if mine {
            self.acts.pinned = Some((id, pass));
        }
    }

    /// "Criar thread" (Message.svelte startThread): the thread's id picked here, its title the message's start; then
    /// it opens. A message that has one opens it.
    fn thread_from(&mut self, m: &Message, existing: Option<String>) {
        let id = match existing {
            Some(id) => id,
            None => {
                let id = hex_id(8);
                let title = Some(thread_title(&display_text(&m.text))).filter(|t| !t.is_empty()).unwrap_or_else(|| "Thread".into());
                self.act("epic", json!({"title": title, "from": m.id, "id": id}), None);
                // From inside a thread the server also writes a line in main, which an undo would leave: no undo there.
                self.started = (m.epic_id.as_deref().unwrap_or("main") == "main").then(|| crate::jump::Started { id: id.clone(), at: std::time::Instant::now() });
                id
            }
        };
        self.go(View::Epic(id));
    }

    // ---- reactions under a message (chat/MessageReactions.svelte) ----

    /// The chips: emoji and count, yours in purple; a click toggles yours, hovering says who reacted.
    pub fn reactions(&mut self, ui: &mut egui::Ui, m: &Message, p: &Palette) {
        let Some(rx) = &m.reactions else { return };
        let me = self.me_email();
        let all: Vec<(String, Vec<String>)> = rx
            .iter()
            .map(|(e, w)| (e.clone(), w.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()))
            .filter(|(_, w): &(String, Vec<String>)| !w.is_empty())
            .collect();
        if all.is_empty() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (e, who) in &all {
                let yours = who.iter().any(|w| w == &me);
                let count_color = if yours { if p.background.r() < 128 { PURPLE } else { Color32::from_rgb(0x6a, 0x58, 0xd6) } } else { p.muted_fg };
                let c = ui.painter().layout_no_wrap(who.len().to_string(), if yours { semibold(12.0) } else { FontId::proportional(12.0) }, count_color);
                let w = 8.0 + 16.0 + 6.0 + c.size().x + 8.0;
                let (r, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
                let (fill, edge) = if yours {
                    (PURPLE.gamma_multiply(if resp.hovered() { 0.25 } else { 0.15 }), PURPLE.gamma_multiply(0.6))
                } else {
                    (p.muted, if resp.hovered() { p.border } else { Color32::TRANSPARENT })
                };
                ui.painter().rect(r, 12.0, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
                crate::emoji::paint(ui, Rect::from_min_size(pos2(r.left() + 8.0, r.center().y - 8.0), Vec2::splat(16.0)), e);
                ui.painter().galley(pos2(r.left() + 8.0 + 16.0 + 6.0, r.center().y - c.size().y / 2.0), c, count_color);
                self.hits.insert("reaction_chip".into(), r); // the newest message's (a write check's target)
                let names: Vec<String> = who.iter().map(|w| self.name_of(w)).collect();
                let people = match names.len() {
                    0 => String::new(),
                    1 => names[0].clone(),
                    n if n > 6 => trf("{names} e mais {n}", &[("names", &names[..6].join(", ")), ("n", &(n - 6).to_string())]),
                    n => trf("{names} e {last}", &[("names", &names[..n - 1].join(", ")), ("last", &names[n - 1])]),
                };
                let line = format!("{people} {}", tr(if names.len() > 1 { "reagiram" } else { "reagiu" }));
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tip(Tip::new(line).lead(glyph(e)).side(Side::Top, 6.0)).clicked() {
                    self.act("react", json!({"id": m.id, "emoji": e}), None);
                }
            }
        });
    }

    // ---- edit in place (chat/MessageEditor.svelte) ----

    /// True when this message is being edited: its text is a box (Enter saves, Shift+Enter breaks the line, Esc cancels).
    pub fn editing(&self, id: i64) -> bool {
        self.acts.editing.as_ref().is_some_and(|e| e.0 == id)
    }

    /// ↑ in an empty composer: your last message in the thread you write in goes into its edit box, like the web's
    /// lastEditable (yours, not an agent's, not deleted, with text). False when there is none.
    pub fn edit_last(&mut self) -> bool {
        let me = self.me_email();
        // the message list's rule (main.rs messages): its thread (the chat is never filtered)
        let thread = match &self.view {
            crate::View::Main => "main",
            crate::View::Epic(e) => e.as_str(),
        };
        let last = self.room.as_ref().and_then(|r| {
            r.messages
                .iter()
                .rev()
                .filter(|m| m.epic_id.as_deref().unwrap_or("main") == thread)
                .find(|m| author(m) == me && !m.by_agent && !m.deleted && !m.text.is_empty())
                .map(|m| (m.id, m.text.clone()))
        });
        let Some((id, text)) = last else { return false };
        self.jump_to(id, None); // brought into view (the edit box: nearest, no highlight)
        self.acts.editing = Some((id, text, true));
        self.acts.return_to_composer = true;
        true
    }

    pub fn edit_box(&mut self, ui: &mut egui::Ui, m: &Message, w: f32, p: &Palette) {
        let Some((id, mut text, first)) = self.acts.editing.take() else { return };
        let box_id = egui::Id::new(("edit", id));
        let focused = ui.memory(|mem| mem.has_focus(box_id));
        let (mut save, mut cancel) = (false, false);
        if focused {
            ui.input_mut(|i| {
                i.events.retain(|e| match e {
                    egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.is_none() => {
                        save = true;
                        false
                    }
                    egui::Event::Key { key: Key::Escape, pressed: true, .. } => {
                        cancel = true;
                        false
                    }
                    _ => true,
                })
            });
        }
        // MessageEditor: pt-0.5 space-y-1; the box rounded-xl bg-muted py-1 pr-1 pl-3, an inset input ring while
        // focused; the text 14 px on 24 px lines (my-1) and the 🙂 IconButton at the bottom right
        ui.add_space(2.0);
        let mut emoji_rect = Rect::NOTHING;
        let shown = Frame::new()
            .fill(p.muted)
            .corner_radius(radius::XL)
            .stroke(Stroke::new(1.0, if focused || self.acts.edit_emoji.is_some() { p.input } else { Color32::TRANSPARENT }))
            .inner_margin(Margin { left: 11, right: 3, top: 3, bottom: 3 })
            .show(ui, |ui| {
                ui.set_width(w - 2.0 - 14.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let font = FontId::proportional(14.0);
                    let row_h = ui.fonts_mut(|f| f.row_height(&font));
                    let pad_y = ((32.0 - row_h) / 2.0).round().max(0.0) as i8;
                    let te = egui::TextEdit::multiline(&mut text)
                        .id(box_id)
                        .frame(Frame::NONE.inner_margin(Margin::symmetric(0, pad_y)))
                        .font(font)
                        .min_size(vec2(0.0, 32.0))
                        .desired_rows(1)
                        .desired_width(ui.available_width() - 32.0 - 4.0)
                        .show(ui);
                    let em = ui.add(
                        Button::icon(Icon::Smile, tr("Emoji"))
                            .variant(Variant::Ghost)
                            .size(crate::ds::button::Size::Icon)
                            .color(p.muted_fg)
                            .hover(crate::ds::colors(ui.ctx()).secondary_hover, p.foreground),
                    );
                    emoji_rect = em.rect;
                    if em.clicked() {
                        self.acts.edit_emoji = if self.acts.edit_emoji.is_some() { None } else { Some(String::new()) };
                    }
                    te
                })
                .inner
            });
        let out = shown.inner;
        let r = out.response.clone();
        self.hits.insert("edit_box".into(), shown.response.rect);
        if let Some(mut q) = self.acts.edit_emoji.take() {
            let (pick, dismissed) = crate::composer::emoji_popover(ui.ctx(), "edit_emoji", emoji_rect, &mut q, p, &mut self.hits);
            match pick {
                Some(e) => {
                    let at = out.cursor_range.map_or(text.chars().count(), |c| c.primary.index.0);
                    let to = crate::composer::splice(&mut text, at, at, e);
                    if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), box_id) {
                        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(to))));
                        st.store(ui.ctx(), box_id);
                    }
                    r.request_focus();
                }
                None if !dismissed => self.acts.edit_emoji = Some(q),
                None => {}
            }
        }
        if first {
            r.request_focus();
            if let Some(mut s) = egui::TextEdit::load_state(ui.ctx(), box_id) {
                let end = egui::text::CCursor::new(text.chars().count());
                s.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                s.store(ui.ctx(), box_id);
            }
        }
        // "esc para cancelar • enter para salvar": text-xs muted, cancelar and salvar text-link buttons (underline on hover)
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let plain = |ui: &mut egui::Ui, t: &str| {
                ui.label(RichText::new(t).font(crate::ds::meta()).color(p.muted_fg));
            };
            let link = |ui: &mut egui::Ui, t: &str, hit: &str, hits: &mut HashMap<String, Rect>| {
                let g = ui.painter().layout_no_wrap(t.to_string(), crate::ds::meta(), p.link);
                let (r, resp) = ui.allocate_exact_size(g.size(), Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.painter().galley(r.min, g, p.link);
                if resp.hovered() {
                    let y = r.bottom() - 1.0;
                    ui.painter().line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(1.0, p.link));
                }
                hits.insert(hit.into(), r);
                resp.clicked()
            };
            plain(ui, &format!("{} ", tr("esc para")));
            cancel |= link(ui, tr("cancelar"), "edit_cancel", &mut self.hits);
            plain(ui, &format!(" • {} ", tr("enter para")));
            save |= link(ui, tr("salvar"), "edit_save", &mut self.hits);
        });
        // ponytail: act() is fire-and-forget, so a failed save can't keep the box open with its error as the web does
        let closed = cancel || save && !text.trim().is_empty();
        if save {
            // an empty text does not delete the message (that is delete, which asks first)
            if text.trim().is_empty() {
                self.acts.editing = Some((id, text, false));
                return;
            } else if text != m.text {
                self.act("msg.edit", json!({"id": id, "text": text}), None);
            }
        }
        if closed {
            if std::mem::take(&mut self.acts.return_to_composer) {
                ui.memory_mut(|mem| mem.request_focus(egui::Id::from("composer")));
            }
            return;
        }
        self.acts.editing = Some((id, text, false));
    }

    // ---- reply (ComposerForm's data-composer-reply) ----

    /// Above the composer while it answers a message: ↩ "Respondendo a <name> · <start of the text>", and ✕. Esc cancels.
    pub fn reply_bar(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let Some(id) = self.acts.reply else { return };
        // Esc while the emoji picker is open closes the picker only
        if self.comp.picker.is_none() && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.acts.reply = None;
            return;
        }
        let m = self.room.as_ref().and_then(|r| r.messages.iter().chain(r.live.iter().flat_map(|l| l.origins.iter())).find(|m| m.id == id)).cloned();
        let w = ui.available_width();
        // data-composer-reply: py-1 pr-1.5 pl-3.5 around a 24 px IconButton, text-xs, border-b
        let (rect, _) = ui.allocate_exact_size(vec2(w, 32.0), Sense::hover());
        self.hits.insert("reply_bar".into(), rect);
        let painter = ui.painter();
        icons::paint(painter, Rect::from_center_size(pos2(rect.left() + 21.0, rect.center().y), Vec2::splat(14.0)), Icon::ReplyBack, 14.0, p.muted_fg);
        let mut job = egui::text::LayoutJob::default();
        let plain = egui::TextFormat::simple(FontId::proportional(12.0), p.muted_fg);
        match &m {
            Some(m) => {
                let (name, email) = person(&m.from);
                let who = if m.from == "@vibe" { "@vibe".to_string() } else if m.by_agent { trf("{via} de {who}", &[("via", "Agent"), ("who", &self.name_of(&email))]) } else if email.is_empty() { name } else { self.name_of(&email) };
                job.append(tr("Respondendo a "), 0.0, plain.clone());
                job.append(&who, 0.0, egui::TextFormat::simple(semibold(12.0), p.foreground));
                let snippet: String = display_text(&m.text).split_whitespace().collect::<Vec<_>>().join(" ");
                job.append(&format!(" · {}", if snippet.is_empty() && m.poll.is_some() { tr("votação").into() } else { snippet }), 0.0, plain);
            }
            None => job.append(tr("A mensagem não está mais disponível."), 0.0, plain),
        }
        job.wrap = egui::text::TextWrapping::truncate_at_width(w - 70.0);
        let g = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().galley(pos2(rect.left() + 34.0, rect.center().y - g.size().y / 2.0), g, p.muted_fg);
        let x = Rect::from_center_size(pos2(rect.right() - 6.0 - 12.0, rect.center().y), Vec2::splat(24.0));
        let resp = ui.interact(x, egui::Id::new("reply_cancel"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tr("Cancelar resposta"));
        if resp.hovered() {
            ui.painter().circle_filled(x.center(), 12.0, crate::ds::colors(ui.ctx()).secondary_hover);
        }
        icons::paint(ui.painter(), x, Icon::X, 14.0, if resp.hovered() { p.foreground } else { p.muted_fg });
        ui.painter().rect_filled(Rect::from_min_size(pos2(rect.left(), rect.bottom() - 1.0), vec2(w, 1.0)), 0.0, p.border);
        if resp.clicked() {
            self.acts.reply = None;
        }
    }

    // ---- an agent's question (chat-interactive/ChoicesView.svelte, PermissionAsk.svelte) ----

    pub fn choices(&mut self, ui: &mut egui::Ui, room: &Room, m: &Message, c: &Value, p: &Palette) {
        let options: Vec<String> = c["options"].as_array().map(|a| a.iter().filter_map(|o| o.as_str().map(String::from)).collect()).unwrap_or_default();
        if options.len() < 2 {
            return;
        }
        let multi = c["multi"].as_bool() == Some(true);
        let closed = c["closed"].as_bool().unwrap_or(false);
        let answer = answer_of(room, m).cloned();
        let actionable = self.can_answer(room, m) && !closed;
        let who = self.name_of(&author(m));
        ui.add_space(4.0);
        if m.by_agent && m.text.starts_with('⏸') && options == ["Aprovar", "Negar"] {
            return self.permission(ui, m, answer.as_ref(), closed, actionable, &who, p);
        }
        let picked: Vec<String> = answer.as_ref().map(|a| display_text(&a.text).split(" · ").map(String::from).collect()).unwrap_or_default();
        let selected = self.acts.picks.get(&m.id).cloned().unwrap_or_default();
        let mut click = None;
        let mut labels: Vec<(i32, String)> = options.iter().cloned().enumerate().map(|(i, o)| (i as i32, o)).collect();
        if answer.is_none() && actionable {
            labels.push((-1, tr("Outro…").into()));
        } else if answer.is_some() && !options.iter().any(|o| picked.contains(o)) {
            labels.push((-2, tr("Outro").into()));
        }
        let ons: Vec<bool> = labels.iter().map(|(i, l)| if answer.is_some() { picked.contains(l) || *i == -2 } else { selected.contains(i) }).collect();
        // the web's flex-wrap: buttons in rows within the message, a label wider than it wraps (whitespace-pre-wrap).
        // egui's horizontal_wrapped never wraps a Frame (it is painted where the row's cursor is), so the rows are ours.
        let (row_w, chrome, check_w) = (ui.available_width(), 26.0, 18.0); // margin 12 + stroke 1 a side; ✓ 14 + 4
        let widths: Vec<f32> = labels
            .iter()
            .zip(&ons)
            .map(|((i, l), on)| {
                let text = ui.painter().layout_no_wrap(l.clone(), egui::FontId::proportional(14.0), p.foreground).size().x;
                chrome + text + if *on && *i != -1 { check_w } else { 0.0 } + 1.0 // + 1: the label's own rounding
            })
            .collect();
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for row in wrap_rows(&widths, row_w, 8.0) {
                ui.horizontal(|ui| {
                    for k in row {
                        let ((i, label), on) = (&labels[k], ons[k]);
                        let i = *i;
                        let (fg, fill) = if on { (p.primary_fg, p.primary) } else if actionable || answer.is_some() { (p.foreground, p.background) } else { (p.muted_fg, p.background) };
                        let r = Frame::new()
                            .stroke(Stroke::new(1.0, if on { p.primary } else { p.input }))
                            .fill(fill)
                            .corner_radius(radius::CONTROL)
                            .inner_margin(Margin::symmetric(12, 6))
                            .show(ui, |ui| {
                                ui.set_max_width(row_w - chrome);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    if on && i != -1 {
                                        icons::icon(ui, Icon::Check, 14.0, fg);
                                    }
                                    ui.add(egui::Label::new(RichText::new(label).size(14.0).color(fg)).wrap());
                                });
                            })
                            .response
                            .rect;
                        // a stable id: a picked option grows a ✓, which would shift the auto ids between press and release
                        let r = ui.interact(r, egui::Id::new(("choice", m.id, i)), if actionable { Sense::click() } else { Sense::hover() });
                        if i >= 0 && actionable {
                            self.hits.insert(format!("choice_{i}"), r.rect);
                        }
                        if r.hovered() && actionable && !on {
                            ui.painter().rect_filled(r.rect, radius::CONTROL, p.accent.gamma_multiply(0.5));
                        }
                        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && actionable {
                            click = Some((i, !on));
                        }
                    }
                });
            }
        });
        if let Some((i, checked)) = click {
            // the web's choose(): the pick fills the reply box (as an answer to this message); nothing is sent yet
            let mut sel = selected.clone();
            if multi {
                sel.retain(|x| *x != i);
                if checked {
                    sel.push(i);
                    sel.sort();
                }
            } else {
                sel = vec![i];
            }
            let text = if i == -1 && checked { String::new() } else { sel.iter().filter(|x| **x >= 0).map(|x| options[*x as usize].as_str()).collect::<Vec<_>>().join(" · ") };
            self.acts.picks.insert(m.id, sel);
            self.draft = text;
            self.acts.reply = Some(m.id);
            ui.memory_mut(|mem| mem.request_focus(egui::Id::from("composer")));
        }
        if answer.is_none() && actionable {
            if selected.contains(&-1) {
                ui.label(RichText::new(tr("Escreva sua resposta na caixa de mensagem e envie. Seu Claude espera por ela.")).size(12.0).font(semibold(12.0)));
            }
        } else if answer.is_none() {
            ui.label(RichText::new(if closed { tr("foi pro terminal").to_string() } else { trf("esperando {who}", &[("who", &who)]) }).size(12.0).color(p.muted_fg));
        }
    }

    /// A Claude's permission ask (⏸ … with Aprovar/Negar): two buttons, a confirm, then the answer as your reply.
    #[allow(clippy::too_many_arguments)]
    fn permission(&mut self, ui: &mut egui::Ui, m: &Message, answer: Option<&Message>, closed: bool, actionable: bool, who: &str, p: &Palette) {
        if let Some(a) = answer {
            let ok = display_text(&a.text).trim().to_lowercase().starts_with("aprov");
            let t = crate::local_time(&a.at).map(|t| t.format("%H:%M").to_string()).unwrap_or_default();
            let line = format!("{} · {t}", trf(if ok { "✓ Aprovado por {who}" } else { "✕ Negado por {who}" }, &[("who", &self.name_of(&author(a)))]));
            Frame::new().fill(p.muted).stroke(Stroke::new(1.0, p.border)).corner_radius(radius::CONTROL).inner_margin(Margin::same(12)).show(ui, |ui| {
                ui.label(RichText::new(line).size(14.0));
            });
            return;
        }
        if closed {
            ui.label(RichText::new(tr("foi pro terminal")).size(14.0).color(p.muted_fg));
            return;
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (v, primary) in [("Aprovar", true), ("Negar", false)] {
                let (fg, fill) = if !actionable { (p.muted_fg, p.background) } else if primary { (p.primary_fg, p.primary) } else { (p.foreground, p.background) };
                let r = Frame::new()
                    .stroke(Stroke::new(1.0, if primary && actionable { p.primary } else { p.input }))
                    .fill(fill)
                    .corner_radius(radius::CONTROL)
                    .inner_margin(Margin::symmetric(14, 7))
                    .show(ui, |ui| ui.label(RichText::new(tr(v)).size(14.0).color(fg)))
                    .response
                    .rect;
                let r = ui.interact(r, egui::Id::new(("perm", m.id, v)), if actionable { Sense::click() } else { Sense::hover() });
                if actionable {
                    self.hits.insert(format!("perm_{}", v.to_lowercase()), r.rect);
                }
                if r.clicked() && actionable {
                    self.acts.confirm = Some(Confirm::Answer(m.id, m.epic_id.clone().unwrap_or_else(|| "main".into()), v.into()));
                }
            }
        });
        if !actionable {
            ui.label(RichText::new(trf("esperando {who}", &[("who", who)])).size(12.0).color(p.muted_fg));
        }
    }

    /// A card's Button: your click is your reply to the card (session.ts reply), as its value or label.
    pub fn card_answer(&mut self, m: &Message, value: &str) {
        let room = self.room.clone();
        if room.as_ref().is_some_and(|r| self.can_answer(r, m)) {
            self.answer(m, value);
        }
    }

    // ---- polls (chat-interactive/PollView.svelte) ----

    pub fn poll(&mut self, ui: &mut egui::Ui, room: &Room, id: &str, p: &Palette) {
        let Some(poll) = room.live.as_ref().and_then(|l| l.polls.get(id)).cloned() else { return };
        let me = self.me_email();
        let options: Vec<String> = poll["options"].as_array().map(|a| a.iter().filter_map(|o| o.as_str().map(String::from)).collect()).unwrap_or_default();
        let votes: Vec<Vec<String>> = (0..options.len())
            .map(|i| poll["votes"][i].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default())
            .collect();
        let closed = poll["closed"].as_bool().unwrap_or(false);
        let author_ = poll["author"].as_str().unwrap_or("");
        let can_vote = !closed && room.live.as_ref().is_some_and(|l| l.members.iter().any(|x| x == &me));
        let can_close = can_vote && (author_ == me || author_ == "ai");
        let counts: Vec<usize> = votes.iter().map(|v| v.len()).collect();
        let sum: usize = counts.iter().sum();
        let max = counts.iter().copied().max().unwrap_or(0);
        let voters = votes.iter().flatten().collect::<std::collections::HashSet<_>>().len();
        let n = |c: usize| if c == 1 { tr("1 voto").to_string() } else { trf("{n} votos", &[("n", &c.to_string())]) };
        ui.add_space(8.0);
        Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(12.0).inner_margin(Margin::same(14)).show(ui, |ui| {
            ui.set_max_width(448.0);
            let w = ui.available_width().min(420.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(poll["question"].as_str().unwrap_or("")).font(semibold(14.0)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(n(voters)).size(12.0).color(p.muted_fg)));
            });
            ui.add_space(6.0);
            for (i, label) in options.iter().enumerate() {
                let mine = votes[i].iter().any(|x| x == &me);
                let pct = if sum > 0 { (100 * counts[i] + sum / 2) / sum } else { 0 };
                let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), if can_vote { Sense::click() } else { Sense::hover() });
                // smooth, never moving the layout: the hover's fill in 150 ms, your pick's colour and check fading in,
                // the bar growing to its share in 220 ms ease-out (still with reduced motion)
                let ctx = ui.ctx().clone();
                let key = egui::Id::new(("poll_opt", id, i));
                let hover = motion::tween(&ctx, key.with("hover"), if resp.hovered() && can_vote { 1.0 } else { 0.0 }, motion::COLOR_SECS, motion::EASE);
                let picked = motion::tween(&ctx, key.with("mine"), if mine { 1.0 } else { 0.0 }, 0.2, motion::EASE_OUT_CUBIC);
                let share = motion::tween(&ctx, key.with("bar"), pct as f32 / 100.0, 0.22, motion::EASE_OUT_CUBIC);
                let checked = (closed && counts[i] > 0 && counts[i] == max) || mine;
                let check = motion::tween(&ctx, key.with("check"), if checked { 1.0 } else { 0.0 }, 0.15, motion::EASE);
                let hover_bg = crate::ds::colors(&ctx).secondary_hover;
                let rest = p.muted.lerp_to_gamma(hover_bg, hover);
                let chosen = PURPLE.gamma_multiply(0.15 + 0.05 * hover);
                let bg = rest.lerp_to_gamma(chosen, picked);
                let bar = p.input.lerp_to_gamma(PURPLE.gamma_multiply(0.25), picked);
                ui.painter().rect(r, radius::MD, bg, Stroke::new(1.0, PURPLE.gamma_multiply(0.6 * picked)), egui::StrokeKind::Inside);
                if share > 0.0 {
                    let mut fill = r;
                    fill.set_width(r.width() * share);
                    ui.painter().rect_filled(fill, radius::MD, bar);
                }
                let x = r.left() + 12.0 + 22.0 * check;
                if check > 0.0 {
                    icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), Vec2::splat(16.0)), Icon::Check, 14.0, p.foreground.gamma_multiply(check));
                }
                ui.painter().text(pos2(x, r.center().y), egui::Align2::LEFT_CENTER, label, if mine { semibold(14.0) } else { FontId::proportional(14.0) }, p.foreground);
                ui.painter().text(pos2(r.right() - 12.0, r.center().y), egui::Align2::RIGHT_CENTER, format!("{pct}%"), FontId::proportional(12.0), p.muted_fg);
                if can_vote {
                    resp.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
                }
                self.hits.insert(format!("vote_{i}"), r);
                let names: Vec<String> = votes[i].iter().map(|v| self.name_of(v)).collect();
                // the voters: a HoverCard on the web (PollView), not a tooltip, so egui's hover stays here
                let resp = if names.is_empty() { resp } else { resp.on_hover_text(format!("{label} · {}\n{}", n(counts[i]), names.join("\n"))) };
                if resp.clicked() && can_vote {
                    self.act("vote", json!({"id": id, "opt": i}), None);
                }
                ui.add_space(6.0);
            }
            if closed {
                ui.label(RichText::new(tr("Votação encerrada")).size(12.0).color(p.muted_fg));
            } else if can_close {
                let r = ui.add(egui::Button::new(RichText::new(tr("Encerrar votação")).size(12.0).color(p.muted_fg)).frame(false));
                self.hits.insert("poll_close".into(), r.rect);
                if r.clicked() {
                    self.acts.confirm = Some(Confirm::ClosePoll(id.to_string()));
                }
            }
        });
    }

    // ---- tasks and the thread status (tasks/TaskList.svelte, room-sidebar/EpicActions.svelte) ----

    /// A task or thread write: the room command as the person; with no live session the old /mcp tool when there is one.
    pub fn task_write(&mut self, epic: &str, act: crate::TaskAct) {
        use crate::TaskAct::*;
        match act {
            Toggle(id, done) => {
                if let Some(t) = self.room.as_mut().and_then(|r| r.epics.iter_mut().find(|e| e.id == epic)).and_then(|e| e.tasks.iter_mut().find(|t| t.id == id)) {
                    t.done = done;
                }
                let mcp = ("set_task_status", json!({"task_id": id, "status": if done { "done" } else { "todo" }}));
                self.act("task.toggle", json!({"id": id}), Some(mcp));
            }
            Add(title) => self.act("task.add", json!({"epic": epic, "title": title}), Some(("add_task", json!({"epic_id": epic, "title": title})))),
            Status(status) => {
                if let Some(e) = self.room.as_mut().and_then(|r| r.epics.iter_mut().find(|e| e.id == epic)) {
                    e.status = status.into();
                }
                self.act("epic.status", json!({"id": epic, "status": status}), Some(("update_thread", json!({"epic_id": epic, "status": status}))));
            }
            Rename(id, title) => self.act("task.rename", json!({"id": id, "title": title}), None),
            Assign(id, owner) => self.act("task.assign", json!({"id": id, "owner": owner}), None),
        }
    }

    /// The task owner choices (TaskList owners): "sem dono", then the room's members ("você" for you).
    pub fn owners(&self) -> Vec<(String, String)> {
        let me = self.me_email();
        let mut members = self.room.as_ref().and_then(|r| r.live.as_ref()).map(|l| l.members.clone()).unwrap_or_default();
        if members.is_empty() && !me.is_empty() {
            members.push(me.clone());
        }
        std::iter::once((String::new(), tr("sem dono").to_string())).chain(members.iter().map(|e| (e.clone(), self.name_of(e)))).collect()
    }

    // ---- a message's history (web MessageActions: the room owner's dialog) ----

    /// Asks the room for the message's earlier versions (`msg.history`, answered to this socket only: a read, sent under
    /// the bench too) and opens the dialog, "Carregando…" until they come.
    pub fn open_history(&mut self, id: i64) {
        self.acts.history = Some(HistoryAsk { id, after: live::history_seq(), at: Instant::now() });
        self.room_cmd(json!({"t": "msg.history", "id": id}));
    }

    /// "Histórico da mensagem": each earlier version, oldest first: "Antes da edição de X" or "Apagada por X" · when (12,
    /// muted), its text (14, as written; "—" when it had none), the files it had (12, muted). Call once a frame.
    pub fn history_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(ask) = self.acts.history else { return };
        let rows = self.history_rows(ask);
        let failed = rows.is_none() && ask.at.elapsed() >= HISTORY_WAIT;
        if rows.is_none() && !failed {
            ctx.request_repaint_after(HISTORY_WAIT.saturating_sub(ask.at.elapsed()));
        }
        let modal = Dialog::new("message_history").title(tr("Histórico da mensagem")).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let Some(rows) = &rows else {
                let t = if failed { tr("Não deu para carregar o histórico.") } else { tr("Carregando…") };
                ui.label(RichText::new(t).size(14.0).color(p.muted_fg));
                return;
            };
            let cap = ctx.content_rect().height() * 0.6;
            // min_scrolled_height: up to the cap the list takes its own height, not the one the dialog had while loading
            egui::ScrollArea::vertical().max_height(cap).min_scrolled_height(cap).auto_shrink([false, true]).show(ui, |ui| {
                for (i, (head, text, files)) in rows.iter().enumerate() {
                    if i > 0 {
                        ui.add_space(12.0); // gap-3
                    }
                    ui.label(RichText::new(head).size(12.0).color(p.muted_fg));
                    ui.add_space(4.0); // gap-1
                    ui.add(egui::Label::new(RichText::new(text).size(14.0).color(p.foreground)).wrap());
                    if !files.is_empty() {
                        ui.add_space(4.0);
                        ui.add(egui::Label::new(RichText::new(files).size(12.0).color(p.muted_fg)).wrap());
                    }
                }
            });
        });
        self.hits.insert("history_dialog".into(), modal.rect);
        if modal.close {
            self.acts.history = None;
        }
    }

    /// The dialog's rows once the room answered after `ask`: "Antes da edição de X · when" (no "· when" without a ts),
    /// the text ("—" when it had none), its files joined. Borrows the room (no copy of it each frame).
    fn history_rows(&self, ask: HistoryAsk) -> Option<Vec<(String, String, String)>> {
        let live = self.room.as_ref()?.live.as_ref()?;
        let (seq, versions) = live.history.get(&ask.id)?;
        if *seq <= ask.after {
            return None;
        }
        let rows = versions.iter().map(|v| {
            let by = v["by"].as_str().unwrap_or("");
            let who = live.name(by.strip_suffix("#agent").unwrap_or(by));
            let head = if v["kind"] == "delete" { trf("Apagada por {who}", &[("who", &who)]) } else { trf("Antes da edição de {who}", &[("who", &who)]) };
            let head = match v["ts"].as_f64().filter(|t| *t > 0.0) {
                Some(ts) => format!("{head} · {}", live_ui::ago(ts as i64)),
                None => head,
            };
            let text = v["text"].as_str().filter(|t| !t.is_empty()).unwrap_or("—").to_string();
            let files: Vec<&str> = v["files"].as_array().map(|a| a.iter().filter_map(|f| f.as_str()).collect()).unwrap_or_default();
            (head, text, files.join(", "))
        });
        Some(rows.collect())
    }

    // ---- confirms ----

    /// The confirm dialogs (delete, a permission answer, closing a poll); call once a frame.
    pub fn confirms(&mut self, ctx: &egui::Context, _p: &Palette) {
        let Some(c) = &self.acts.confirm else { return };
        let people_title;
        let (title, body, ok) = match c {
            Confirm::Delete(_) => (tr("Apagar mensagem?"), tr("Ela some para todo mundo e fica \"Mensagem apagada\" no lugar. Só o dono da sala ainda vê o que ela dizia."), tr("Apagar")),
            Confirm::Answer(_, _, v) if v == "Aprovar" => (tr("Aprovar este pedido?"), "", tr("Confirmar")),
            Confirm::Answer(..) => (tr("Negar este pedido?"), "", tr("Confirmar")),
            Confirm::ClosePoll(_) => (tr("Encerrar a votação?"), "", tr("Confirmar")),
            Confirm::People { email, deny, invited } => {
                let t = if *deny { "Recusar o pedido de {email}?" } else if *invited { "Cancelar o convite de {email}?" } else { "Remover {email} desta sala?" };
                people_title = trf(t, &[("email", email)]);
                (people_title.as_str(), email.as_str(), if *deny { tr("Recusar") } else { tr("Remover da sala") })
            }
        };
        let (mut yes, mut no) = (false, false);
        // the web's ConfirmDialog (AlertDialog): title, the body as its description, Cancelar (outline) and the
        // destructive action; no ✕, the overlay doesn't close it, Esc does
        let modal = Dialog::new("confirm").alert().title(title).description(body).show(ctx, |ui| {
            dialog::footer(ui, |ui| {
                let r = ui.add(Button::new(ok).variant(Variant::Destructive));
                self.hits.insert("confirm_ok".into(), r.rect);
                yes = r.clicked() || ui.input(|i| i.key_pressed(Key::Enter));
                no = ui.add(Button::new(tr("Cancelar")).variant(Variant::Outline)).clicked();
            });
        });
        if no || modal.close && !yes {
            self.acts.confirm = None;
        } else if yes {
            match self.acts.confirm.take() {
                Some(Confirm::Delete(id)) => self.act("msg.delete", json!({"id": id}), None),
                Some(Confirm::Answer(id, thread, v)) => {
                    self.act("msg", json!({"thread": thread, "text": v, "files": [], "reply_to": id, "client_id": client_id(), "sent_via": SENT_VIA}), None)
                }
                Some(Confirm::ClosePoll(id)) => self.act("poll.close", json!({"id": id}), None),
                Some(Confirm::People { email, deny, .. }) => self.people_write(if deny { "deny" } else { "remove" }, &email),
                None => {}
            }
        }
    }

    /// The target of a write check: the bench's `DECO_PROBE_MSG` message, drawn.
    pub fn probe_target(&mut self, m: &Message, rect: Rect) {
        if probe_msg() == Some(m.id) {
            self.hits.insert("target".into(), rect);
        }
    }

}

/// A write check's verdict: once the room took the write (None while it waits), or the error it gave.
pub fn write_verdict(error: &Option<String>, done: u32, sent: Option<&str>, missing: Option<&str>, waited: bool) -> Option<(bool, String)> {
    match (error, done) {
        (_, 0) if missing.is_some() => Some((false, format!("target {} never drawn (sent {sent:?})", missing.unwrap_or("")))),
        (Some(e), _) => Some((false, format!("error: {e} (sent {sent:?})"))),
        (None, 0) if !waited => None,
        (None, 0) => Some((false, format!("no answer from the room (sent {sent:?})"))),
        _ => Some((true, format!("sent {}", sent.unwrap_or_default()))),
    }
}

/// What `write_composer_send` types and sends.
pub const PROBE_SEND: &str = "enviada pelo compositor do desktop";

/// The input of each `write_*` check (bench/bench.ts seeds the target and verifies the server after).
pub fn probe_script(name: &str) -> Vec<Step> {
    let at = |n: &'static str| vec![Step::Click(n)];
    let hover = |n: &'static str| vec![Step::Hover(n)];
    let keys = |k: Key, m: Modifiers| steps(key(k, m));
    let enter = || keys(Key::Enter, Modifiers::NONE);
    let all = || keys(Key::A, Modifiers::COMMAND);
    match name {
        "write_react" => [hover("target"), at("tb_react_👍"), wait(3)].concat(),
        // a click pins the bar: the pointer leaves the message (on the composer) and the bar is still there
        "write_react_pinned" => [at("target"), hover("composer"), wait(3), at("tb_react_👍"), wait(3)].concat(),
        "write_react_picker" => [hover("target"), at("tb_picker"), wait(3), at("pick_🎉"), wait(3)].concat(),
        "write_reaction_chip" => [at("reaction_chip"), wait(3)].concat(),
        "write_reply" => [hover("target"), at("tb_reply"), wait(3), at("composer"), text("resposta do desktop"), enter(), wait(3)].concat(),
        "write_thread_start" => [hover("target"), at("tb_thread"), wait(3)].concat(),
        // Criar thread, then the origin card's Desfazer within its 5 s: the thread goes, back to the message in main. Both
        // lists settle for a few frames after they show (the room's, the thread's once its page is read): the target is
        // hovered again once the room's has, and Desfazer is waited for, then clicked 30 frames later
        "write_thread_undo" => [hover("target"), wait(60), hover("target"), at("tb_thread"), hover("thread_undo"), wait(30), at("thread_undo"), wait(10)].concat(),
        "write_edit" => [hover("target"), at("tb_edit"), wait(3), all(), text("editada no desktop"), enter(), wait(3)].concat(),
        "write_delete" => [hover("target"), at("tb_more"), wait(3), at("menu_delete"), wait(3), at("confirm_ok"), wait(3)].concat(),
        // the room owner's ⋯ "Ver histórico da mensagem" on an edited/deleted message: the dialog, left open
        "message_history" => [hover("target"), at("tb_more"), wait(3), at("menu_history"), wait(10)].concat(),
        "write_task_toggle" => [at("task_check"), wait(3)].concat(),
        "write_task_add" => [at("new_task"), text("task do desktop"), enter(), wait(3)].concat(),
        "write_task_rename" => [at("task_title"), wait(3), all(), text("renomeada no desktop"), enter(), wait(3)].concat(),
        "write_task_owner" => [at("task_owner"), wait(3), at("owner_other"), wait(3)].concat(),
        "write_thread_status" => [at("status_pill"), wait(3), at("status_review"), wait(3)].concat(),
        "write_composer_retry" => [at("outbox_retry"), wait(3)].concat(),
        "write_composer_send" => [at("composer"), text(PROBE_SEND), enter(), wait(3)].concat(),
        "write_choice" => [at("choice_0"), wait(3), at("composer"), enter(), wait(3)].concat(),
        "write_choice_multi" => [at("choice_0"), wait(20), at("choice_1"), wait(3), at("composer"), enter(), wait(3)].concat(),
        "write_card_answer" | "write_card_reply" => [at("card_answer"), wait(3)].concat(),
        "write_permission" => [at("perm_aprovar"), wait(3), at("confirm_ok"), wait(3)].concat(),
        "write_poll_vote" => [at("vote_0"), wait(3)].concat(),
        "write_poll_close" => [at("poll_close"), wait(3), at("confirm_ok"), wait(3)].concat(),
        // People: the pane, then "Aberta pra @domínio" once its state loaded (the switch is drawn enabled then)
        "write_open_org" => [at("people_button"), wait(3), at("org_switch"), wait(3)].concat(),
        // People's row actions on the bench's target person (DECO_PROBE_MSG = their email)
        "write_people_remove" => [at("people_button"), wait(3), at("target_remove"), wait(3), at("confirm_ok"), wait(3)].concat(),
        "write_people_resend" => [at("people_button"), wait(3), at("target_resend"), wait(3)].concat(),
        "write_people_approve" => [at("people_button"), wait(3), at("target_approve"), wait(3)].concat(),
        "write_people_deny" => [at("people_button"), wait(3), at("target_deny"), wait(3), at("confirm_ok"), wait(3)].concat(),
        "write_people_dm" => [at("people_button"), wait(3), at("target_name"), wait(3)].concat(),
        "write_author_dm" => [wait(3), at("target_author"), wait(3)].concat(),
        // the foot's agent picker: the first agent's switch for this room
        "write_agent_switch" => [at("agent_foot"), wait(3), at("agent_switch"), wait(3)].concat(),
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_wrap_into_rows_within_the_message() {
        // two long options and Outro… in a 400 pt column: one a row, Outro… fits after the second
        assert_eq!(wrap_rows(&[300.0, 250.0, 70.0], 400.0, 8.0), [0..1, 1..3]);
        // all short: one row; one wider than the column: a row of its own
        assert_eq!(wrap_rows(&[100.0, 100.0, 100.0], 400.0, 8.0), [0..3]);
        assert_eq!(wrap_rows(&[50.0, 900.0, 50.0], 400.0, 8.0), [0..1, 1..2, 2..3]);
        assert_eq!(wrap_rows(&[], 400.0, 8.0), [] as [std::ops::Range<usize>; 0]);
    }

    #[test]
    fn message_links_as_the_web() {
        assert_eq!(message_link("https://c.x", "r1", None, 7), "https://c.x/b/r1#m7");
        assert_eq!(message_link("https://c.x", "r1", Some("main"), 7), "https://c.x/b/r1#m7");
        assert_eq!(message_link("https://c.x", "r1", Some("e5"), 7), "https://c.x/b/r1?t=e5#m7");
    }

    /// Ids come from the system RNG on every OS (they were all zeros on Windows, which has no /dev/urandom).
    #[test]
    fn ids_are_random() {
        let (a, b) = (client_id(), client_id());
        assert_eq!((a.len(), hex_id(8).len()), (16, 8));
        assert_ne!(a, b);
        assert_ne!(a, "0".repeat(16));
    }

    #[test]
    fn titles_and_ids() {
        assert_eq!(thread_title("# **Plano** de `teste`\nresto"), "Plano de teste");
        let long = "palavra ".repeat(12);
        let t = thread_title(&long);
        assert!(t.ends_with('…') && t.chars().count() <= 61, "{t}");
        let id = hex_id(8);
        assert!(id.len() == 8 && id.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(glyph("❤️"), "❤");
        assert!(probe_script("write_delete").len() > 3);
    }

    #[test]
    fn toolbar_keeps_your_other_reactions() {
        let m: Message = serde_json::from_value(json!({"id": 1, "at": "", "from": "a", "reactions": {"🔥": ["me@x"], "👍": ["me@x"], "🎉": ["b@x"]}})).unwrap();
        assert_eq!(toolbar_reactions(&m, "me@x"), ["👍", "❤️", "😂", "🔥"]);
    }
}
