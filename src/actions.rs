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
use crate::ds::{elevation, motion, radius};
use crate::icons::{self, Icon};
use crate::inbox::Choices;
use crate::md::semibold;
use crate::reaction_chips::Add;
use crate::probe::{Step, key, steps, text, wait};
use crate::theme::Palette;
use crate::i18n::{tr, trf};
use crate::thread_actions::Failure;
use crate::{App, Cmd, View, live, live_ui, person};
use crate::ds::tooltip::{DsTooltip, Side, Tip};
use egui::{Color32, Frame, Key, Margin, Modifiers, Rect, RichText, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The web's quick reactions (reactions.ts QUICK_REACTIONS); the hover toolbar keeps the first three.
pub const QUICK: [&str; 8] = ["👍", "❤️", "😂", "🎉", "👀", "✅", "🙏", "🔥"];
const PURPLE: Color32 = crate::md::BRAND_PURPLE;

/// Between a question's pills and the small text under them.
const CHOICES_GAP: f32 = 12.0;

/// The hover toolbar's height.
const TOOLBAR_H: f32 = 36.0;

/// Where the hover toolbar of a message goes (its top-right corner), given the bar's usual `anchor` over the `row` and
/// the message list's visible rect: None once the message's top has scrolled out above the list (a tall message read
/// from its middle shows no bar, Rafael, Dec 2026: it went over the room's top bar), and otherwise kept inside the
/// list (a message right under the list's top edge has its bar pushed down onto it).
pub fn toolbar_place(row: Rect, list: Rect, anchor: egui::Pos2) -> Option<egui::Pos2> {
    (row.top() >= list.top() && list.height() >= TOOLBAR_H).then(|| pos2(anchor.x, anchor.y.min(list.bottom() - TOOLBAR_H).max(list.top())))
}

/// The room commands this module sends (an answer to one of them counts as done).
pub const WRITES: [&str; 18] = ["msg", "react", "msg.edit", "msg.delete", "epic", "epic.del", "task.toggle", "task.add", "task.rename", "task.assign", "task.del", "epic.status", "vote", "poll.close", "poll.create", "epic.kill", "epic.restore", "epic.rename"];

/// The writes on one message that wait for the room's own answer (`Ev::Epic`, by the message's id), as the web's editor
/// and delete dialog do: what was typed stays until the room took it.
pub const WAITED: [&str; 2] = ["msg.edit", "msg.delete"];

/// Your message being edited in place.
#[derive(Debug, Default, PartialEq)]
struct Edit {
    id: i64,
    text: String,
    focus: Focus,
    /// Sent, its answer not here yet: the box takes no typing.
    saving: bool,
    /// Why the last save didn't go.
    error: Option<&'static str>,
}

/// The focus the edit box takes the next time it is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Focus {
    #[default]
    Keep,
    /// It just opened: the cursor at the text's end.
    End,
    /// A save failed: back in the box, the cursor where it was.
    Back,
}

impl Edit {
    fn open(id: i64, text: &str) -> Option<Edit> {
        Some(Edit { id, text: text.into(), focus: Focus::End, ..Default::default() })
    }
}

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
    /// Your message being edited in place.
    editing: Option<Edit>,
    /// The edit was opened with ↑ from the composer: closing it gives the composer its focus back (web editing.ts returnTo).
    return_to_composer: bool,
    /// The edit box's emoji picker, open with its search.
    edit_emoji: Option<String>,
    /// The emoji picker / the ⋯ menu open on this message's toolbar, and the popup's rect.
    picker: Option<(i64, Rect)>,
    /// The emoji picker's search.
    picker_query: String,
    more: Option<(i64, Rect)>,
    /// What was just copied from a message's toolbar (message, from the bar itself rather than ⋯, when): its button
    /// says "Copiado" with a check for 1.5 s (web MessageActions `copied`).
    copied: Option<(i64, bool, f64)>,
    pub(crate) confirm: Option<Confirm>,
    /// The delete dialog's message: sent and waiting (`Ok`), or why it didn't go.
    deleting: Option<Result<(), &'static str>>,
    /// The message whose toolbar has the keyboard's focus, and the pass it was last seen in.
    bar_focus: Option<(i64, u64)>,
    /// The toolbar button to focus once its popup closes (the popup was opened from the keyboard).
    back_to: Option<egui::Id>,
    /// The emoji picker open from the 🙂 beside a message's reactions, and its search.
    chip_picker: Option<(i64, String)>,
    /// Picked options of a multi-choice question, by message.
    picks: HashMap<i64, Vec<i32>>,
    /// Task being renamed (id, text).
    pub renaming: Option<(String, String)>,
    /// Task whose Prazo dialog is open (id, draft).
    pub due: Option<(String, String)>,
    /// Writes the room took (the bench waits on it).
    pub done: u32,
    /// Reactions of yours on their way, by (room, message), since when: the row counts as answered at once, its purple
    /// mention and its orange wait go before the room's copy comes back (web optimisticReactions in answeredByReader).
    pub reacting: HashMap<(String, i64), Instant>,
    /// Each poll card's vote or close, by (room, poll id) (web chat-interactive/session.ts: one per card, with its phase).
    polls: HashMap<(String, String), PollAct>,
}

/// The poll writes: their answers come back as `Ev::Epic` by the poll's id (live.rs `epic_answer`).
pub const POLL_WRITES: [&str; 2] = ["vote", "poll.close"];

/// A poll card's write and its phase (web chat-interactive/session.ts `Operation` + `createAction`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PollAct {
    action: crate::unconfirmed::Action,
    /// The vote that went (its option and whether you wanted to be on it); None: closing it.
    vote: Option<(usize, bool)>,
}

impl PollAct {
    /// The room's copy shows it (web session.ts `settled`): the poll gone or closed, or your vote where you wanted it.
    fn settled(&self, poll: Option<&Value>, me: &str) -> bool {
        let Some(poll) = poll.filter(|p| !p["closed"].as_bool().unwrap_or(false)) else { return true };
        self.vote.is_some_and(|(i, want)| poll["votes"][i].as_array().is_some_and(|v| v.iter().any(|x| x == me)) == want)
    }
}

/// How long a reaction on its way counts on its own; by then the room's copy has it (or refused it) and decides.
pub const REACTING: Duration = Duration::from_secs(10);

impl Acts {
    /// The messages of `room` with a reaction of yours on its way (rows.rs Reader: answered).
    pub fn reacting_in(&self, room: &str) -> std::collections::HashSet<i64> {
        self.reacting.iter().filter(|((r, _), at)| r == room && at.elapsed() < REACTING).map(|((_, id), _)| *id).collect()
    }

    /// The room's answer to a WAITED write on message `id`: the edit box closes, or keeps its text and says why; the
    /// delete dialog too. What to say elsewhere when what asked is no longer on screen. `error`: the room's words; a
    /// known refusal says its own sentence (snackbar.rs REFUSALS: "Você só pode editar…"), never those words.
    pub fn answered(&mut self, method: &str, id: i64, failed: Option<Failure>, error: &str) -> Option<&'static str> {
        let lost = failed == Some(Failure::Lost);
        let known = (!lost).then(|| crate::snackbar::refusal_text(error)).flatten();
        if method == "msg.edit" {
            let why = known.unwrap_or(if lost { "A sala não respondeu. Confira a mensagem antes de salvar de novo." } else { "Não deu pra salvar a edição. Tente de novo." });
            return match self.editing.as_mut().filter(|e| e.id == id && e.saving) {
                Some(e) if failed.is_some() => {
                    (e.saving, e.error, e.focus) = (false, Some(why), Focus::Back);
                    None
                }
                Some(_) => {
                    (self.editing, self.edit_emoji) = (None, None);
                    None
                }
                None => failed.map(|_| why),
            };
        }
        let why = known.unwrap_or(if lost { "A sala não respondeu. Confira a mensagem antes de apagar de novo." } else { "Não deu pra apagar a mensagem. Tente de novo." });
        if matches!(self.confirm, Some(Confirm::Delete(x)) if x == id) && self.deleting == Some(Ok(())) {
            if failed.is_some() {
                self.deleting = Some(Err(why));
            } else {
                (self.confirm, self.deleting) = (None, None);
            }
            return None;
        }
        failed.map(|_| why)
    }
}

pub(crate) enum Confirm {
    Delete(i64),
    /// People: remove someone (or cancel their invite: `invited`), or decline an access request (`deny`).
    People { email: String, deny: bool, invited: bool },
    ClosePoll(String),
}

/// Whether `me` is on `m`'s `emoji` in the room's copy.
fn has_reaction(m: &Message, emoji: &str, me: &str) -> bool {
    m.reactions.as_ref().and_then(|r| r.get(emoji)).and_then(Value::as_array).is_some_and(|who| who.iter().any(|w| w == me))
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

/// The app a person's `msg` says it was sent from (`sent_via`, decocms/chat shared/commands.ts).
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

pub fn author(m: &Message) -> String {
    person(&m.from).1
}

/// Who deletes a message (chat#1446, web Message.svelte `canDelete`): its author, and your own agents' messages are
/// stored with your email as author, so the same check covers them. The room owner deletes no one else's.
pub fn can_delete_message(channel: bool, author: &str, me: &str) -> bool {
    !channel && !me.is_empty() && author == me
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

/// Who the composer answers, as its preview names them (web ComposerForm.svelte): the room itself, a bot by its name, an
/// agent as "Agent de <its person>", anyone by their name, you too.
fn reply_who(m: &Message, name: impl Fn(&str) -> String) -> String {
    let (said, email) = person(&m.from);
    if m.from == "@vibe" {
        crate::api::CHAT_NAME.into()
    } else if m.bot.is_some() || email.is_empty() {
        said
    } else if m.by_agent {
        trf("{via} de {who}", &[("via", "Agent"), ("who", &name(&email))])
    } else {
        name(&email)
    }
}

/// Where the keyboard goes when it reaches message `id`: its toolbar's first button, the last one when it came backwards.
fn bar_button(id: i64, i: usize) -> egui::Id {
    egui::Id::new(("tb", id, i))
}

/// The keyboard's way to a message's toolbar (web Message.svelte `data-message-toolbar-entry`, "Ações desta
/// mensagem"): one stop after the message, nothing drawn, only while its toolbar is not up. Reaching it brings the
/// row into view, and the toolbar takes the focus: Some(backwards).
pub fn toolbar_entry(ui: &mut egui::Ui, id: i64, row: Rect) -> Option<bool> {
    let at = Rect::from_min_size(row.left_top(), Vec2::splat(1.0));
    let stop = ui.interact(at, egui::Id::new(("tb_entry", id)), Sense::focusable_noninteractive());
    stop.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr("Ações desta mensagem")));
    if !stop.has_focus() || !elevation::keyboard_focus(ui.ctx()) {
        return None;
    }
    if stop.gained_focus() {
        ui.scroll_to_rect(Rect::from_x_y_ranges(row.x_range(), row.top() - TOOLBAR_H..=row.top() + TOOLBAR_H), None);
        ui.ctx().request_repaint();
    }
    Some(ui.input(|i| i.modifiers.shift))
}

/// The keyboard in the toolbar of message `id`, its `n` buttons drawn: `enter` (`toolbar_entry`) puts it on the first, or
/// on the last when it came backwards. Whether it is in there.
fn bar_keyboard(ui: &egui::Ui, id: i64, n: usize, enter: Option<bool>) -> bool {
    if let Some(backwards) = enter {
        ui.memory_mut(|mem| mem.request_focus(bar_button(id, if backwards { n - 1 } else { 0 })));
    }
    let focused = ui.memory(|mem| mem.focused());
    elevation::keyboard_focus(ui.ctx()) && focused.is_some_and(|f| (0..n).any(|i| f == bar_button(id, i)))
}

/// What can be done with a message.
#[derive(Clone, Copy, Default)]
struct Can {
    /// Not in the official channel, which only receives (chat_channel.rs).
    reply: bool,
    edit: bool,
    forward: bool,
    thread: bool,
    history: bool,
    delete: bool,
}

/// A message's actions (web MessageActions `BAR_KEYS`, `menuGroups`): the bar's, then the rest in the ⋯ menu, delete last.
/// `yours` is also what your agent wrote.
fn places(yours: bool, can: Can) -> (Vec<Bar>, Vec<&'static str>) {
    let bar = if yours {
        [can.reply.then_some(Bar::Reply), can.edit.then_some(Bar::Edit), can.forward.then_some(Bar::Forward), can.thread.then_some(Bar::Thread)]
    } else {
        [can.reply.then_some(Bar::Reply), can.forward.then_some(Bar::Forward), Some(Bar::Copy), None]
    };
    let menu = [(!yours && can.thread, "thread"), (yours, "copy"), (true, "link"), (can.history, "history"), (can.delete, "delete")];
    (bar.into_iter().flatten().collect(), menu.into_iter().filter(|x| x.0).map(|x| x.1).collect())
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

#[derive(Debug, PartialEq)]
enum Bar {
    React(String),
    Picker,
    Reply,
    Edit,
    Forward,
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
    /// `write_*` checks really send it (to a loopback server). Whether it was sent.
    pub fn act(&mut self, method: &str, params: Value, mcp: Option<(&'static str, Value)>) -> bool {
        if self.room_id.as_deref().is_some_and(|room| !crate::chat_channel::allows_command(room, method)) {
            return false;
        }
        if let Some(p) = self.probe.as_mut() {
            p.sent = Some(format!("{method} {params}"));
            if !probe_writes(&p.name) {
                return false;
            }
        }
        let Some(room) = self.room_id.clone() else { return false };
        if method == "react" {
            self.note_reacting(&room, &params);
        }
        let live = self.room.as_ref().is_some_and(|r| r.live.is_some());
        let cmd = match (live, mcp) {
            (false, Some((tool, mut args))) => {
                args["room_id"] = json!(room);
                Cmd::Write { room, tool, args }
            }
            (_, _) => {
                let mut cmd = params;
                cmd["t"] = json!(method);
                // an answer (a card, a permission): kept until the room answers, for the snackbar's "Tentar de novo"
                if let Some(c) = cmd["client_id"].as_str().filter(|_| method == "msg") {
                    self.answers.insert(c.to_string(), (room.clone(), cmd.clone()));
                }
                Cmd::RoomCmd { room, cmd }
            }
        };
        self.tx.send(cmd).is_ok()
    }

    /// A click on your `emoji` of message `m` (web optimisticReactions.ts `toggle`): the chip changes at once; one toggle
    /// per chip goes at a time, and a click while it goes is folded into it (the last click wins).
    pub(crate) fn react(&mut self, m: &Message, emoji: &str) {
        let me = self.me_email();
        let Some(room) = self.room_id.clone().filter(|_| m.id > 0 && !me.is_empty()) else {
            self.act("react", json!({"id": m.id, "emoji": emoji}), None);
            return;
        };
        let key = (room, m.id, emoji.to_string());
        let has = self.reacts.drawn(&key, has_reaction(m, emoji, &me), Instant::now());
        if self.reacts.toggle(key.clone(), has) && !self.act("react", json!({"id": m.id, "emoji": emoji}), None) {
            // it never left: refused at once
            self.reacts.answered(&key, crate::unconfirmed::Outcome::Refused, Instant::now());
        }
    }

    /// A `react`'s answer (live.rs `epic_answer`: "<message id> <emoji>"). The room said ok, or it was lost: the chip
    /// stays until the room's copy agrees (unconfirmed::CONFIRM at most); refused: back at once, shaking. Ok while you
    /// changed your mind: one more toggle.
    pub(crate) fn react_answered(&mut self, room: &str, chip: &str, failed: Option<Failure>) {
        let Some((id, emoji)) = chip.split_once(' ').and_then(|(id, e)| Some((id.parse::<i64>().ok()?, e.to_string()))) else { return };
        let outcome = match failed {
            None => crate::unconfirmed::Outcome::Ok,
            Some(Failure::Lost) => crate::unconfirmed::Outcome::Lost,
            Some(_) => crate::unconfirmed::Outcome::Refused,
        };
        let key = (room.to_string(), id, emoji.clone());
        if self.reacts.answered(&key, outcome, Instant::now()) {
            let _ = self.tx.send(Cmd::RoomCmd { room: room.to_string(), cmd: json!({"t": "react", "id": id, "emoji": emoji}) });
        }
    }

    /// `m` with your reactions on their way drawn over the room's copy (web optimisticReactions.ts `apply`); None when
    /// there are none.
    pub(crate) fn reactions_over(&mut self, m: &Message) -> Option<Message> {
        let room = self.room_id.clone()?;
        let chips = self.reacts.over(&room, m.id);
        if chips.is_empty() {
            return None;
        }
        let me = self.me_email();
        let mut out = m.clone();
        let rx = out.reactions.get_or_insert_with(Default::default);
        for e in chips {
            let has = has_reaction(m, &e, &me);
            if self.reacts.drawn(&(room.clone(), m.id, e.clone()), has, Instant::now()) == has {
                continue;
            }
            let mut who: Vec<Value> = rx.get(&e).and_then(Value::as_array).cloned().unwrap_or_default();
            if has {
                who.retain(|w| w != me.as_str());
            } else {
                who.push(json!(me));
            }
            rx.insert(e, Value::Array(who));
        }
        Some(out)
    }

    /// A reaction of yours leaves: adding one answers its row at once; taking yours off leaves it to the room's copy.
    fn note_reacting(&mut self, room: &str, params: &Value) {
        let (Some(id), Some(emoji)) = (params["id"].as_i64(), params["emoji"].as_str()) else { return };
        let me = self.me_email();
        let m = self.room.as_ref().and_then(|r| r.messages.iter().find(|m| m.id == id));
        let mine = m.and_then(|m| m.reactions.as_ref()).and_then(|r| r.get(emoji)).and_then(Value::as_array).is_some_and(|who| who.iter().any(|w| w == me.as_str()));
        self.acts.reacting.retain(|_, at| at.elapsed() < REACTING);
        if mine {
            self.acts.reacting.remove(&(room.to_string(), id));
        } else {
            self.acts.reacting.insert((room.to_string(), id), Instant::now());
        }
    }

    /// Posts `text` as the answer to message `m` (a card button, a permission ask): one click, one answer.
    fn answer(&mut self, m: &Message, text: &str) {
        let thread = m.epic_id.clone().unwrap_or_else(|| "main".into());
        self.act("msg", json!({"thread": thread, "text": text, "files": [], "reply_to": m.id, "client_id": client_id(), "sent_via": SENT_VIA}), None);
    }

    /// The web's canAnswer: an agent's message of yours with no answer yet, in a room you are in.
    pub fn can_answer(&self, room: &Room, m: &Message) -> bool {
        let member = room.live.as_ref().is_none_or(|l| l.members.contains(&self.me_email()));
        !crate::chat_channel::is_id(&room.room_id) && member && m.by_agent && author(m) == self.me_email() && answer_of(room, m).is_none()
    }

    // ---- the hover toolbar (chat/MessageActions.svelte) ----

    /// The floating toolbar over a hovered message: reactions, 🙂, a rule, then reply / edit / forward / thread on yours,
    /// reply / forward / copy on someone else's, and ⋯ with the rest (copy, thread, delete). Returns the rect it (and its popup) covers.
    /// `enter`: the keyboard just reached the message (Some(true): backwards, from the one after it).
    #[allow(clippy::too_many_arguments)]
    pub fn message_toolbar(&mut self, ui: &mut egui::Ui, room: &Room, m: &Message, anchor: egui::Pos2, copy: &str, enter: Option<bool>, p: &Palette) -> Rect {
        let me = self.me_email();
        let channel = crate::chat_channel::is_id(&room.room_id);
        // what your agent wrote has your bar too (web: `message.author === me`); only what you wrote is yours to edit
        let yours = !channel && author(m) == me;
        let mine = yours && !m.by_agent;
        let thread = room.epics.iter().find(|e| e.from_message_id == Some(m.id)).map(|e| e.id.clone());
        let can_thread = !channel && (thread.is_some() || (m.tag.is_none() && m.from != "@vibe"));
        let can_edit = mine && !m.deleted && !m.text.is_empty();
        let owner = !channel && room.live.as_ref().is_some_and(|l| !l.owner.is_empty() && l.owner == me);
        // yours or one of your agents' (stored with your email as author): never another person's, owner or not
        // (web Message.svelte canDelete, chat#1446)
        let can_delete = !m.deleted && thread.is_none() && can_delete_message(channel, &author(m), &me);
        let can_react = !m.deleted && (channel || m.from != "@vibe") && m.tag.as_deref() != Some("reminder");
        let can_forward = crate::forward::pickable(room, m, &me);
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
        let (bar, menu) = places(yours, Can { reply: !channel, edit: can_edit, forward: can_forward, thread: can_thread, history: owner && (m.edited || m.deleted), delete: can_delete });
        for b in bar {
            let tip = match b {
                Bar::Edit => tr("Editar mensagem"),
                Bar::Forward => tr("Encaminhar"),
                Bar::Thread => thread_tip,
                Bar::Copy => tr(if copied == Some(true) { "Copiado" } else { "Copiar texto" }),
                _ => tr("Responder"),
            };
            items.push((b, tip.into()));
        }
        // the ⋯ menu: what the bar left out, delete last
        let menu: Vec<(&str, &str)> = menu
            .into_iter()
            .map(|k| {
                let label = match k {
                    "thread" => thread_tip,
                    "copy" => tr("Copiar texto"),
                    "link" => tr("Copiar link"),
                    // the room owner's, on a message edited or deleted (web Message.svelte `history`)
                    "history" => tr("Ver histórico da mensagem"),
                    _ => tr("Apagar mensagem"),
                };
                (k, label)
            })
            .collect();
        if !menu.is_empty() {
            items.push((Bar::More, tr(if copied == Some(false) { "Copiado" } else { "Mais ações" }).into()));
        }
        let n = items.len();
        let size = vec2(4.0 + n as f32 * 30.0 + if split > 0 { 9.0 } else { 0.0 } + 2.0, TOOLBAR_H);
        let rect = Rect::from_min_size(anchor - vec2(size.x, 0.0), size);
        // A scroll with the pointer over the bar: leave it out this frame, so the message list under it takes the scroll
        // (its layer on top held the pointer, and the list stopped scrolling under it).
        if ui.input(|i| i.smooth_scroll_delta != Vec2::ZERO || i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. }))) && ui.ctx().pointer_hover_pos().is_some_and(|q| rect.contains(q)) {
            return rect;
        }
        let mut act = None;
        let more_open = self.acts.more.is_some_and(|x| x.0 == m.id);
        // Middle: over the list, under every popover and menu (Foreground: "Visto por", the picker, ⋯, cards)
        egui::Area::new(egui::Id::new(("toolbar", m.id))).order(egui::Order::Middle).fixed_pos(rect.min).show(ui.ctx(), |ui| {
            ui.set_min_size(rect.size()); // the layer takes the pointer only over what it holds
            let painter = ui.painter();
            // web MessageActions: bg-card, shadow-[var(--vb-shadow-edge),0_2px_8px_rgb(0_0_0/0.06)]
            let mut shadows = crate::ds::elevation::edge(crate::ds::is_dark(ui.ctx()), crate::ds::colors(ui.ctx()));
            shadows.push(crate::ds::elevation::css(2.0, 8.0, 0.0, 0.06));
            for s in crate::ds::elevation::surface(rect, radius::BUTTON, p.card, None, &shadows) {
                painter.add(s);
            }
            let mut x = rect.left() + 4.0;
            for (i, (item, tip)) in items.iter().enumerate() {
                if i == split && split > 0 {
                    ui.painter().rect_filled(Rect::from_center_size(pos2(x + 3.5, rect.center().y), vec2(1.0, 16.0)), 0.0, p.border);
                    x += 9.0;
                }
                let r = Rect::from_min_size(pos2(x, rect.top() + 4.0), Vec2::splat(28.0));
                x += 30.0;
                let resp = ui.interact(r, bar_button(m.id, i), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
                let resp = resp.ds_tip(Tip::new(tip.as_str()).group("message_actions").keep_on_click());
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
                    Bar::Forward => {
                        icons::paint(ui.painter(), r, Icon::Forward, 16.0, fg);
                        "tb_forward".into()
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
                if resp.has_focus() && elevation::keyboard_focus(ui.ctx()) {
                    elevation::focus_ring(ui.painter(), r, 14.0, crate::ds::colors(ui.ctx()).ring);
                }
                if resp.clicked() {
                    act = Some(i);
                }
            }
        });
        // the bar stays while the keyboard is in it
        if bar_keyboard(ui, m.id, n, enter) {
            self.acts.bar_focus = Some((m.id, ui.ctx().cumulative_pass_nr()));
        }
        let mut covered = rect;
        // the emoji picker: every emoji, as the web's (MessageActions' EmojiPicker over its 🙂, side top, align end)
        if let Some((id, _)) = self.acts.picker.filter(|x| x.0 == m.id) {
            let anchor = self.hits.get("tb_picker").copied().unwrap_or(rect);
            let mut q = std::mem::take(&mut self.acts.picker_query);
            let (picked, dismissed) = crate::composer::emoji_popover(ui.ctx(), "react_picker", anchor, Align::End, &mut q, p, &mut self.hits);
            let pr = self.hits.get("react_picker_popover").copied().unwrap_or(Rect::NOTHING);
            self.acts.picker = Some((id, pr));
            covered = covered.union(pr);
            if let Some(e) = picked {
                self.acts.picker = None;
                self.react(m, &e);
            } else if dismissed {
                self.acts.picker = None;
            } else {
                self.acts.picker_query = q;
            }
        }
        // the ⋯ menu, under the bar's right end
        if let Some((id, _)) = self.acts.more.filter(|x| x.0 == m.id) {
            // MessageActions: a DropdownMenu under its ⋯ (w-56, align end, 6 below)
            let anchor = self.hits.get("tb_more").copied().unwrap_or(rect);
            let mut chosen = None;
            let shown = Menu::new(egui::Id::new(("more", id)), anchor).align(Align::End).side(Side::Bottom, 6.0).width(224.0).show(ui.ctx(), |mm| {
                for (k, label) in &menu {
                    if *k == "delete" && menu.len() > 1 {
                        mm.separator();
                    }
                    let icon = match *k {
                        "copy" => Icon::Copy,
                        "thread" => Icon::Branch,
                        "link" => Icon::Link,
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
                    "copy" => self.copy_message(ui.ctx(), m, copy, false),
                    "thread" => self.thread_from(m, thread.clone()),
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
        // a popup opened from the keyboard: its button lets go of the focus meanwhile (the arrows and Enter are the
        // popup's), and has it back when it closes
        let popup = self.acts.more.is_some_and(|x| x.0 == m.id) || self.acts.picker.is_some_and(|x| x.0 == m.id);
        if let Some(b) = self.acts.back_to.filter(|_| !popup && act.is_none()) {
            self.acts.back_to = None;
            if more_open || ui.memory(|mem| mem.focused()).is_none() {
                ui.memory_mut(|mem| mem.request_focus(b));
                self.acts.bar_focus = Some((m.id, ui.ctx().cumulative_pass_nr()));
            }
        }
        if let Some(i) = act.filter(|i| matches!(items[*i].0, Bar::Picker | Bar::More)) {
            let b = bar_button(m.id, i);
            if elevation::keyboard_focus(ui.ctx()) && ui.memory(|mem| mem.has_focus(b)) {
                ui.memory_mut(|mem| mem.surrender_focus(b));
                self.acts.back_to = Some(b);
            }
        }
        match act.map(|i| &items[i].0) {
            Some(Bar::React(e)) => {
                let e = e.clone();
                self.react(m, &e);
            }
            Some(Bar::Picker) => {
                self.acts.picker = if self.acts.picker.is_some() { None } else { Some((m.id, Rect::NOTHING)) };
                self.acts.picker_query.clear();
            }
            Some(Bar::More) => self.acts.more = if self.acts.more.is_some() { None } else { Some((m.id, Rect::NOTHING)) },
            Some(Bar::Reply) => {
                self.acts.reply = Some(m.id);
                ui.memory_mut(|mem| mem.request_focus(egui::Id::from("composer")));
            }
            Some(Bar::Edit) => (self.acts.editing, self.acts.return_to_composer) = (Edit::open(m.id, &m.text), false),
            Some(Bar::Forward) => self.forward_start(ui.ctx(), room, m),
            Some(Bar::Thread) => self.thread_from(m, thread),
            Some(Bar::Copy) => self.copy_message(ui.ctx(), m, copy, true),
            None => {}
        }
        covered
    }

    /// "Copiar texto": its text, else the names of its files; with neither it says so (web MessageActions `copy`).
    fn copy_message(&mut self, ctx: &egui::Context, m: &Message, text: &str, bar: bool) {
        let files = || m.files.iter().filter_map(|f| f["name"].as_str()).collect::<Vec<_>>().join("\n");
        let text = if text.is_empty() { files() } else { text.to_string() };
        if text.is_empty() {
            return self.say(tr("Essa mensagem não tem texto pra copiar."));
        }
        ctx.copy_text(text);
        self.acts.copied = Some((m.id, bar, ctx.input(|i| i.time)));
    }

    /// Whether this message keeps its toolbar up without the pointer (a popup of it is open, or the keyboard is in it). A
    /// click on the message holds nothing: it would stay tinted as if selected (Rafael, Dec 2026: a click on the window
    /// clears, as on any desktop app).
    pub fn toolbar_held(&self, ctx: &egui::Context, id: i64) -> bool {
        // a pass of slack: going back, egui gives the focus one frame after the key
        let keyboard = self.acts.bar_focus.is_some_and(|(m, pass)| m == id && pass + 2 >= ctx.cumulative_pass_nr());
        keyboard || self.acts.picker.is_some_and(|x| x.0 == id) || self.acts.more.is_some_and(|x| x.0 == id)
    }

    /// The toolbar's popups (🙂 picker, ⋯ menu) let go of this message: its bar is gone (scrolled out of view).
    pub fn drop_toolbar_popups(&mut self, id: i64) {
        if self.acts.picker.is_some_and(|x| x.0 == id) || self.acts.more.is_some_and(|x| x.0 == id) {
            (self.acts.picker, self.acts.more, self.acts.back_to) = (None, None, None);
        }
    }

    /// Another room: message ids restart at 1 in each, so whatever names one by id (the toolbar's popups, the
    /// reply above the composer, an edit in place) would land on another message there. Lets go of all of it.
    pub fn forget_room_messages(&mut self) {
        (self.acts.picker, self.acts.more, self.acts.reply) = (None, None, None);
        (self.acts.editing, self.acts.edit_emoji, self.acts.return_to_composer) = (None, None, false);
        (self.acts.history, self.acts.chip_picker, self.acts.back_to, self.acts.bar_focus) = (None, None, None, None);
        // a dialog about a message of the room you left
        if matches!(self.acts.confirm, Some(Confirm::Delete(_))) {
            (self.acts.confirm, self.acts.deleting) = (None, None);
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

    /// The + of a room's top bar (web room-sidebar/RoomNewThread, version B; Gimenes, deco.chat df22340d msg 4765): Nova
    /// thread in this room, a popover with the focus in its first message. Enter makes it, Shift+Enter adds a line,
    /// Esc closes. It sends the room's own commands, as "Criar thread" on a message: `epic` (its title is the start of
    /// the text, `thread_title`), then `msg` in that thread, and opens the thread.
    pub(crate) fn room_new_thread(&mut self, ui: &mut egui::Ui, trigger: &egui::Response, room: &str, p: &Palette) {
        let key = trigger.id.with("room_new_thread");
        let (mut open, mut draft) = ui.ctx().data(|d| d.get_temp::<(bool, String)>(key)).unwrap_or_default();
        let opened = trigger.clicked() && !open;
        if trigger.clicked() {
            open = !open;
        }
        if !open {
            ui.ctx().data_mut(|d| d.insert_temp(key, (false, draft)));
            return;
        }
        let mut make = false;
        let shown = crate::ds::popover::Popover::new(key.with("pop"), trigger.rect).align(Align::End).width(Some(320.0)).pad(Vec2::splat(8.0)).show(ui.ctx(), |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(RichText::new(tr("Nova thread")).font(crate::ds::body(crate::ds::weight::MEDIUM)).color(p.foreground));
            let field_id = key.with("field");
            // Enter makes it (Shift+Enter is a new line), taken before the field sees it
            let enter = ui.ctx().memory(|m| m.has_focus(field_id)) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
            let edit = ui.add(
                egui::TextEdit::multiline(&mut draft)
                    .id(field_id)
                    .hint_text(tr("Escreva a primeira mensagem…"))
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            crate::ds::name(&edit, tr("Primeira mensagem da thread"));
            self.hits.insert("room_new_thread_field".into(), edit.rect);
            if opened {
                edit.request_focus();
            }
            let ready = !draft.trim().is_empty();
            let b = ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| ui.add_enabled(ready, Button::new(tr("Criar thread")).size(crate::ds::button::Size::Sm))).inner;
            make = ready && (enter || b.clicked());
        });
        if make {
            let text = draft.trim().to_string();
            let id = hex_id(8);
            let title = Some(thread_title(&text)).filter(|t| !t.is_empty()).unwrap_or_else(|| tr("Thread").into());
            if self.room_id.as_deref() == Some(room) && self.act("epic", json!({"title": title, "id": id}), None) {
                self.act("msg", json!({"thread": id, "text": text, "files": [], "client_id": client_id(), "sent_via": SENT_VIA}), None);
                self.go(View::Epic(id));
            }
            (open, draft) = (false, String::new());
        } else if shown.dismissed {
            open = false;
        }
        ui.ctx().data_mut(|d| d.insert_temp(key, (open, draft)));
    }

    // ---- reactions under a message (chat/MessageReactions.svelte) ----

    /// The chips and the 🙂 beside them (reaction_chips.rs): a click toggles yours, hovering says who reacted. `hovered`:
    /// the 🙂 shows; `can_react`: the message takes reactions, and the 🙂 its place.
    pub fn reactions(&mut self, ui: &mut egui::Ui, m: &Message, can_react: bool, hovered: bool, p: &Palette) {
        let me = self.me_email();
        let chips = crate::reaction_chips::chips(m.reactions.as_ref());
        let open = self.acts.chip_picker.as_ref().is_some_and(|x| x.0 == m.id);
        // a chip whose toggle the room refused shakes (web MessageReactions.svelte `animate-reaction-shake`)
        let room = self.room_id.clone().unwrap_or_default();
        let now = Instant::now();
        let shakes: Vec<(String, f32)> = if motion::reduce_motion() {
            vec![]
        } else {
            chips.iter().filter_map(|(e, _)| Some((e.clone(), self.reacts.shaking(&(room.clone(), m.id, e.clone()), now)?.elapsed().as_secs_f32()))).collect()
        };
        crate::reaction_chips::shake(ui.ctx(), m.id, &shakes);
        if self.reacts.busy() {
            ui.ctx().request_repaint_after(Duration::from_millis(if shakes.is_empty() { 500 } else { 16 }));
        }
        let out = crate::reaction_chips::show(ui, m.id, &chips, &me, can_react.then_some(Add { shown: hovered, open }), motion::reduce_motion(), |(e, who)| {
            let names: Vec<String> = who.iter().map(|w| self.name_of(w)).collect();
            let people = match names.len() {
                0 => String::new(),
                1 => names[0].clone(),
                n if n > 6 => trf("{names} e mais {n}", &[("names", &names[..6].join(", ")), ("n", &(n - 6).to_string())]),
                n => trf("{names} e {last}", &[("names", &names[..n - 1].join(", ")), ("last", &names[n - 1])]),
            };
            Tip::new(format!("{people} {}", tr(if names.len() > 1 { "reagiram" } else { "reagiu" }))).lead(glyph(e)).side(Side::Top, 6.0)
        }, p);
        if let Some((_, r)) = out.rects.last() {
            self.hits.insert("reaction_chip".into(), *r); // the newest message's (a write check's target)
        }
        let mut picked = out.toggled;
        if let Some(add) = out.add {
            self.hits.insert(format!("reaction_add_{}", m.id), add.rect);
            if add.clicked() {
                self.acts.chip_picker = if open { None } else { Some((m.id, String::new())) };
            } else if let Some((id, mut q)) = self.acts.chip_picker.take_if(|x| x.0 == m.id) {
                let (e, dismissed) = crate::composer::emoji_popover(ui.ctx(), "chip_picker", add.rect, Align::Start, &mut q, p, &mut self.hits);
                if e.is_none() && !dismissed {
                    self.acts.chip_picker = Some((id, q));
                } else if !ui.input(|i| i.pointer.any_pressed()) {
                    add.request_focus(); // closed from the keyboard: back where it opened from
                }
                picked = picked.or(e.map(String::from));
            }
        }
        if let Some(e) = picked {
            self.react(m, &e);
        }
    }

    // ---- edit in place (chat/MessageEditor.svelte) ----

    /// True when this message is being edited: its text is a box (Enter saves, Shift+Enter breaks the line, Esc cancels).
    pub fn editing(&self, id: i64) -> bool {
        self.acts.editing.as_ref().is_some_and(|e| e.id == id)
    }

    /// A message's edit box is open (its Esc cancels the edit).
    pub fn editing_any(&self) -> bool {
        self.acts.editing.is_some()
    }

    /// ↑ in an empty composer: your last message in the thread you write in goes into its edit box, like the web's
    /// lastEditable (yours, not an agent's, not deleted, with text). False when there is none.
    pub fn edit_last(&mut self) -> bool {
        if self.chat_channel_open() {
            return false;
        }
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
        self.acts.editing = Edit::open(id, &text);
        self.acts.return_to_composer = true;
        true
    }

    pub fn edit_box(&mut self, ui: &mut egui::Ui, m: &Message, w: f32, p: &Palette) {
        let Some(edit) = self.acts.editing.take() else { return };
        let (after, act) = self.edit_ui(ui, edit, m, w, p);
        self.acts.editing = after;
        if let Some(text) = act {
            // the box stays, with no typing, until the room answers (`Acts::answered`)
            let sent = self.act("msg.edit", json!({"id": m.id, "text": text}), None);
            if let Some(e) = self.acts.editing.as_mut() {
                e.saving = sent;
            }
            if !sent {
                self.acts.editing = None; // a probe that only records
            }
        }
        if self.acts.editing.is_none() && std::mem::take(&mut self.acts.return_to_composer) {
            ui.memory_mut(|mem| mem.request_focus(egui::Id::from("composer")));
        }
    }

    /// The box, its error and its hint: what is left of the edit (None: closed) and the text to save.
    fn edit_ui(&mut self, ui: &mut egui::Ui, edit: Edit, m: &Message, w: f32, p: &Palette) -> (Option<Edit>, Option<String>) {
        let Edit { id, mut text, focus, saving, error } = edit;
        // an answer that got lost, and then the room's copy says the text we sent: it was saved
        if error.is_some() && text == m.text {
            return (None, None);
        }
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
                    let font = crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR);
                    let row_h = ui.fonts_mut(|f| f.row_height(&font));
                    let pad_y = ((32.0 - row_h) / 2.0).round().max(0.0) as i8;
                    let te = egui::TextEdit::multiline(&mut text)
                        .id(box_id)
                        .interactive(!saving)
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
            let (pick, dismissed) = crate::composer::emoji_popover(ui.ctx(), "edit_emoji", emoji_rect, Align::End, &mut q, p, &mut self.hits);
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
        if focus == Focus::Back {
            r.request_focus();
        }
        if focus == Focus::End {
            r.request_focus();
            if let Some(mut s) = egui::TextEdit::load_state(ui.ctx(), box_id) {
                let end = egui::text::CCursor::new(text.chars().count());
                s.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                s.store(ui.ctx(), box_id);
            }
        }
        if let Some(why) = error {
            ui.add_space(4.0);
            let e = ui.add(egui::Label::new(RichText::new(tr(why)).font(crate::ds::meta()).color(crate::ds::colors(ui.ctx()).destructive)).wrap());
            self.hits.insert("edit_error".into(), e.rect);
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
        // an empty text does not delete the message (that is delete, which asks first); the same text closes the box
        if cancel || save && !saving && text == m.text {
            self.acts.edit_emoji = None;
            return (None, None);
        }
        let send = (save && !saving && !text.trim().is_empty()).then(|| text.clone());
        // what was typed since a failure takes its message away, as the next save does
        let error = error.filter(|_| send.is_none());
        (Some(Edit { id, text, focus: Focus::Keep, saving, error }), send)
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
        let plain = egui::TextFormat::simple(crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
        match &m {
            Some(m) => {
                let who = reply_who(m, |e| self.name_of(e));
                job.append(tr("Respondendo a "), 0.0, plain.clone());
                job.append(&who, 0.0, egui::TextFormat::simple(semibold(crate::ds::text::XS.size), p.foreground));
                // what a quote of it says (rows.rs): no Markdown marks, its files' names, "votação"
                job.append(&format!(" · {}", crate::rows::Quote::read(&crate::rows::quote_of(m, &m.from)).snippet()), 0.0, plain);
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
        let Some(ch) = crate::inbox::choices_in(c) else { return };
        let (options, multi, closed) = (ch.options.clone(), ch.multi, ch.closed);
        let answer = answer_of(room, m).cloned();
        let actionable = self.can_answer(room, m) && !closed;
        let who = self.name_of(&author(m));
        ui.add_space(4.0);
        if m.by_agent && m.text.starts_with('⏸') && options == ["Aprovar", "Negar"] {
            return self.permission(ui, m, &ch, answer.as_ref(), actionable, &who, p);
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
        // the web's flex-wrap of the message's pills (ds Button::in_message, web chat-interactive/pill.ts): rows within
        // the message, a label wider than it wraps inside its pill. The rows are ours, from each pill's own width.
        let row_w = ui.available_width();
        let pill = |k: usize| {
            let ((i, label), on) = (&labels[k], ons[k]);
            if !actionable {
                // answered, or not yours: no longer a button; the picked one filled with ✓, the others muted
                return crate::native_app::answered_pill(label.clone(), on, p).id(egui::Id::new(("choice", m.id, *i)));
            }
            let b = Button::in_message(label.clone()).variant(if on { Variant::Default } else { Variant::Outline }).id(egui::Id::new(("choice", m.id, *i)));
            if on && *i != -1 { b.leading(Icon::Check) } else { b }
        };
        let widths: Vec<f32> = (0..labels.len()).map(|k| pill(k).measure(ui).x).collect();
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for row in wrap_rows(&widths, row_w, 8.0) {
                ui.horizontal(|ui| {
                    for k in row {
                        let (i, on) = (labels[k].0, ons[k]);
                        let r = ui.add(pill(k));
                        if i >= 0 && actionable {
                            self.hits.insert(format!("choice_{i}"), r.rect);
                        }
                        if r.clicked() && actionable {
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
        // the small text under the pills has 12 px over it (web `space-y-2` and its 20 px line)
        if answer.is_none() && actionable {
            if selected.contains(&-1) {
                ui.add_space(CHOICES_GAP);
                ui.label(RichText::new(tr("Escreva sua resposta na caixa de mensagem e envie. Seu Claude espera por ela.")).size(crate::ds::text::XS.size).font(semibold(crate::ds::text::XS.size)));
            }
        } else if answer.is_none() {
            ui.add_space(CHOICES_GAP);
            ui.label(RichText::new(if closed { tr(if ch.dismissed { "Fechado sem resposta" } else { "foi pro terminal" }).to_string() } else { trf("esperando {who}", &[("who", &who)]) }).size(crate::ds::text::XS.size).color(p.muted_fg));
        }
    }

    /// A Claude's permission ask (⏸ … with Aprovar/Negar; web PermissionAsk): a click answers it at once (askbar.rs).
    #[allow(clippy::too_many_arguments)]
    fn permission(&mut self, ui: &mut egui::Ui, m: &Message, c: &Choices, answer: Option<&Message>, actionable: bool, who: &str, p: &Palette) {
        if let Some(a) = answer {
            let ok = display_text(&a.text).trim().to_lowercase().starts_with("aprov");
            let t = crate::local_time(&a.at).map(|t| t.format("%H:%M").to_string()).unwrap_or_default();
            let line = format!("{} · {t}", trf(if ok { "✓ Aprovado por {who}" } else { "✕ Negado por {who}" }, &[("who", &self.name_of(&author(a)))]));
            Frame::new().fill(p.muted).stroke(Stroke::new(1.0, p.border)).corner_radius(radius::CONTROL).inner_margin(Margin::same(12)).show(ui, |ui| {
                ui.label(RichText::new(line).size(crate::ds::text::SM.size));
            });
            return;
        }
        if c.closed {
            ui.label(RichText::new(tr(if c.dismissed { "Fechado sem resposta" } else { "foi pro terminal" })).size(crate::ds::text::SM.size).color(p.muted_fg));
            return;
        }
        if actionable {
            let thread = m.epic_id.clone().unwrap_or_else(|| "main".into());
            let rule = crate::asks::rule_of(&crate::asks::view(&m.text), c);
            return self.ask_card(ui, m.id, &thread, rule, p);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for v in ["Aprovar", "Negar"] {
                // not yours: no longer buttons, muted (web PermissionAsk's quietPill)
                ui.add(crate::native_app::answered_pill(tr(v), false, p).id(egui::Id::new(("perm", m.id, v))));
            }
        });
        ui.label(RichText::new(trf("esperando {who}", &[("who", who)])).size(crate::ds::text::XS.size).color(p.muted_fg));
    }

    /// A card's Button: your click is your reply to the card (session.ts reply), as its value or label.
    pub fn card_answer(&mut self, m: &Message, value: &str) {
        let room = self.room.clone();
        if room.as_ref().is_some_and(|r| self.can_answer(r, m)) {
            self.answer(m, value);
        }
    }

    // ---- polls (chat-interactive/PollView.svelte) ----

    /// `first`: nothing of the message is above it.
    pub fn poll(&mut self, ui: &mut egui::Ui, room: &Room, id: &str, first: bool, p: &Palette) {
        let Some(poll) = room.live.as_ref().and_then(|l| l.polls.get(id)).cloned() else { return };
        let me = self.me_email();
        let v = crate::poll_card::Poll::read(&poll, &me);
        let can_vote = !v.closed && room.live.as_ref().is_some_and(|l| l.members.iter().any(|x| x == &me));
        let can_close = can_vote && (v.author == me || v.author == "ai");
        // while its write goes or is unconfirmed the card takes no other (web PollView.svelte `waiting`)
        let phase = self.poll_phase(ui.ctx(), room, id);
        let waiting = matches!(phase, crate::unconfirmed::Phase::Pending | crate::unconfirmed::Phase::Unconfirmed);
        let (can_vote, can_close) = (can_vote && !waiting, can_close && !waiting);
        ui.add_space(if first { 8.0 } else { 8.0 - 4.0 }); // mt-2 (under something, the body's 4 px spacing is in it)
        let out = crate::poll_card::show(ui, id, &v, can_vote, can_close, |e| room.live.as_ref().map_or_else(|| e.to_string(), |l| l.name(e)), p);
        for (i, r) in out.rows.iter().enumerate() {
            self.hits.insert(format!("vote_{i}"), *r);
        }
        for (i, r) in &out.faces {
            self.hits.insert(format!("poll_faces_{i}"), *r);
        }
        if let Some(r) = out.close_rect {
            self.hits.insert("poll_close".into(), r);
        }
        if let Some(i) = out.vote {
            let want = !v.rows.get(i).is_some_and(|r| r.mine);
            self.poll_write(id, Some((i, want)), json!({"id": id, "opt": i}));
        }
        if out.close {
            self.acts.confirm = Some(Confirm::ClosePoll(id.to_string()));
        }
        if let Some(text) = crate::unconfirmed::poll_text(phase) {
            // web PollView.svelte: under the card, text-xs muted
            ui.add_space(4.0);
            let l = ui.label(RichText::new(tr(text)).size(crate::ds::text::XS.size).color(p.muted_fg));
            self.hits.insert("poll_status".into(), l.rect);
        }
    }

    /// The phase of poll `id`'s write in `room` as the room's copy has it now: settled ones go, an ok answer the copy
    /// never shows turns unconfirmed after CONFIRM (web session.ts `sync` + createAction's timer). A card in another
    /// room is gone, as the web's unmounted card's session.
    fn poll_phase(&mut self, ctx: &egui::Context, room: &Room, id: &str) -> crate::unconfirmed::Phase {
        use crate::unconfirmed::Phase;
        let me = self.me_email();
        self.acts.polls.retain(|(r, _), _| *r == room.room_id);
        let poll = room.live.as_ref().and_then(|l| l.polls.get(id));
        let Some(pa) = self.acts.polls.get_mut(&(room.room_id.clone(), id.to_string())) else { return Phase::Idle };
        pa.action.tick(std::time::Instant::now());
        if pa.settled(poll, &me) {
            pa.action.confirm();
        }
        if pa.action.waiting() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        pa.action.phase()
    }

    /// A vote (`vote`: its option and whether you want to be on it) or closing the poll `id`: one at a time per card;
    /// while one goes or is unconfirmed the card takes no other (web session.ts `run`).
    fn poll_write(&mut self, id: &str, vote: Option<(usize, bool)>, params: Value) {
        let Some(room) = self.room_id.clone() else { return };
        let key = (room, id.to_string());
        let pa = self.acts.polls.entry(key.clone()).or_default();
        if !pa.action.start() {
            return;
        }
        pa.vote = vote;
        let method = if vote.is_some() { "vote" } else { "poll.close" };
        if !self.act(method, params, None) {
            // it never left: refused at once
            if let Some(pa) = self.acts.polls.get_mut(&key) {
                pa.action.answered(crate::unconfirmed::Outcome::Refused, false, Instant::now());
            }
        }
    }

    /// A poll write's answer (live.rs `epic_answer`: the poll's id): refused an error, lost unconfirmed, ok waits for
    /// the room's copy (CONFIRM at most).
    pub(crate) fn poll_answered(&mut self, room: &str, id: &str, failed: Option<Failure>) {
        let me = self.me_email();
        let poll = self.room.as_ref().filter(|r| r.room_id == room).and_then(|r| r.live.as_ref()).and_then(|l| l.polls.get(id)).cloned();
        let Some(pa) = self.acts.polls.get_mut(&(room.to_string(), id.to_string())) else { return };
        let outcome = match failed {
            None => crate::unconfirmed::Outcome::Ok,
            Some(Failure::Lost) => crate::unconfirmed::Outcome::Lost,
            Some(_) => crate::unconfirmed::Outcome::Refused,
        };
        let settled = pa.settled(poll.as_ref(), &me);
        pa.action.answered(outcome, settled, Instant::now());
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
            Add(title) => {
                self.act("task.add", json!({"epic": epic, "title": title}), Some(("add_task", json!({"epic_id": epic, "title": title}))));
            }
            Status(status) => self.thread_status(epic, status, None),
            Rename(id, title) => {
                self.act("task.rename", json!({"id": id, "title": title}), None);
            }
            Assign(id, owner) => {
                self.act("task.assign", json!({"id": id, "owner": owner}), None);
            }
            Due(id, due) => {
                if let Some(t) = self.room.as_mut().and_then(|r| r.epics.iter_mut().find(|e| e.id == epic)).and_then(|e| e.tasks.iter_mut().find(|t| t.id == id)) {
                    t.due = (!due.is_empty()).then(|| due.clone());
                }
                self.act("task.assign", json!({"id": id, "due": due}), None);
            }
            Del(id) => {
                if let Some(e) = self.room.as_mut().and_then(|r| r.epics.iter_mut().find(|e| e.id == epic)) {
                    e.tasks.retain(|t| t.id != id);
                }
                self.act("task.del", json!({"id": id}), None);
            }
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
                ui.label(RichText::new(t).size(crate::ds::text::SM.size).color(p.muted_fg));
                return;
            };
            let cap = ctx.content_rect().height() * 0.6;
            // min_scrolled_height: up to the cap the list takes its own height, not the one the dialog had while loading
            egui::ScrollArea::vertical().max_height(cap).min_scrolled_height(cap).auto_shrink([false, true]).show(ui, |ui| {
                for (i, (head, text, files)) in rows.iter().enumerate() {
                    if i > 0 {
                        ui.add_space(12.0); // gap-3
                    }
                    ui.label(RichText::new(head).size(crate::ds::text::XS.size).color(p.muted_fg));
                    ui.add_space(4.0); // gap-1
                    ui.add(egui::Label::new(RichText::new(text).size(crate::ds::text::SM.size).color(p.foreground)).wrap());
                    if !files.is_empty() {
                        ui.add_space(4.0);
                        ui.add(egui::Label::new(RichText::new(files).size(crate::ds::text::XS.size).color(p.muted_fg)).wrap());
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

    /// The confirm dialogs (delete, closing a poll); call once a frame.
    pub fn confirms(&mut self, ctx: &egui::Context, _p: &Palette) {
        let Some(c) = &self.acts.confirm else { return };
        let people_title;
        let (title, body, ok) = match c {
            Confirm::Delete(_) => (tr("Apagar mensagem?"), tr("Ela some para todo mundo e fica \"Mensagem apagada\" no lugar. Só o dono da sala ainda vê o que ela dizia."), tr("Apagar")),
            Confirm::ClosePoll(_) => (tr("Encerrar a votação?"), "", tr("Confirmar")),
            Confirm::People { email, deny, invited } => {
                let t = if *deny { "Recusar o pedido de {email}?" } else if *invited { "Cancelar o convite de {email}?" } else { "Remover {email} desta sala?" };
                people_title = trf(t, &[("email", email)]);
                (people_title.as_str(), email.as_str(), if *deny { tr("Recusar") } else { tr("Remover da sala") })
            }
        };
        let (busy, error) = (self.acts.deleting == Some(Ok(())), self.acts.deleting.and_then(|d| d.err()));
        let (mut yes, mut no) = (false, false);
        // the web's ConfirmDialog (AlertDialog): title, the body as its description, Cancelar (outline) and the
        // destructive action; no ✕, the overlay doesn't close it, Esc does
        let modal = Dialog::new("confirm").alert().busy(busy).title(title).description(body).show(ctx, |ui| {
            if let Some(why) = error {
                let e = ui.add(egui::Label::new(RichText::new(tr(why)).font(crate::ds::body(crate::ds::weight::REGULAR)).color(crate::ds::colors(ctx).destructive)).wrap());
                self.hits.insert("confirm_error".into(), e.rect);
            }
            let a = dialog::confirm_footer(ui, ok, Variant::Destructive, busy);
            self.hits.insert("confirm_ok".into(), a.action);
            (yes, no) = (a.yes, a.no);
        });
        if no || modal.close && !yes {
            (self.acts.confirm, self.acts.deleting) = (None, None);
        } else if yes {
            match self.acts.confirm.take() {
                Some(Confirm::Delete(id)) => {
                    // the dialog stays until the room answers (`Acts::answered`)
                    if self.act("msg.delete", json!({"id": id}), None) {
                        (self.acts.confirm, self.acts.deleting) = (Some(Confirm::Delete(id)), Some(Ok(())));
                    }
                }
                Some(Confirm::ClosePoll(id)) => self.poll_write(&id, None, json!({"id": id})),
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

/// What `write_composer_long` types and sends: over the 4000-character limit, so it goes as a .md file.
pub fn probe_long() -> String {
    "Texto longo enviado pelo desktop. ".repeat(130)
}

/// The input of each `write_*` check (bench/bench.ts seeds the target and verifies the server after).
pub fn probe_script(name: &str) -> Vec<Step> {
    let at = |n: &'static str| vec![Step::Click(n)];
    let hover = |n: &'static str| vec![Step::Hover(n)];
    let keys = |k: Key, m: Modifiers| steps(key(k, m));
    let enter = || keys(Key::Enter, Modifiers::NONE);
    let all = || keys(Key::A, Modifiers::COMMAND);
    match name {
        "write_react" => [hover("target"), at("tb_react_👍"), wait(3)].concat(),
        "write_react_picker" => [hover("target"), at("tb_picker"), wait(3), text("tada"), enter(), wait(3)].concat(),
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
        "write_task_rename" => [at("task_title"), wait(3), all(), text("renomeada no desktop"), enter(), wait(3)].concat(),
        "write_task_owner" => [at("task_owner"), wait(3), at("owner_other"), wait(3)].concat(),
        "write_thread_status" => [at("status_pill"), wait(3), at("status_review"), wait(3)].concat(),
        "write_composer_retry" => [at("outbox_retry"), wait(3)].concat(),
        "write_composer_send" => [at("composer"), text(PROBE_SEND), enter(), wait(3)].concat(),
        "write_composer_long" => [at("composer"), text(&probe_long()), wait(3), enter(), wait(3)].concat(),
        "write_choice" => [at("choice_0"), wait(3), at("composer"), enter(), wait(3)].concat(),
        "write_choice_multi" => [at("choice_0"), wait(20), at("choice_1"), wait(3), at("composer"), enter(), wait(3)].concat(),
        "write_card_answer" | "write_card_reply" => [at("card_answer"), wait(3)].concat(),
        "write_permission" => [at("perm_aprovar"), wait(3)].concat(),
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
