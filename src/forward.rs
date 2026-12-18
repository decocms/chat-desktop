//! "Encaminhar", as the web's (features/forward: model.ts, selection.ts, pending.ts, destinations.ts): pick messages of
//! one conversation, then copy them as text or take them to another room, DM or thread. Pure state and rules, no egui:
//! forward_ui.rs draws them and moves the files.
//!
//! The server has no "forward" command. The picked messages become one quote block ("Encaminhado de …") that waits in
//! the destination's composer, with a fresh copy of each file. Nothing is sent until the person presses Enter there.

use crate::api::{Epic, Message, Room, display_text, split_from};
use crate::i18n::{tr_in, trf_in};
use crate::{actions, inbox, notices};
use chrono::{DateTime, Local, TimeZone};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A package that did not reach its composer in this time (the room did not open) is dropped (web FORWARD_PENDING_MS).
pub const PENDING: Duration = Duration::from_secs(60);
/// The open room's threads the picker lists (web FORWARD_THREADS).
const THREADS: usize = 30;
/// Your rooms and conversations the picker lists for a query (web roomMatches).
const ROOMS: usize = 12;
/// From how many characters the threads of other rooms are searched, and how long after the last key.
pub const SEARCH_MIN: usize = 2;
pub const SEARCH_WAIT: Duration = Duration::from_millis(250);

/// The background work of a forward (jobs.rs `Job::Forward`), as it answers.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// The files of this send (`Outgoing::seq`) are here.
    Files(u64),
    /// The threads of other rooms for this query.
    Threads(String),
    /// The counts event: its answer changes nothing.
    Counted,
}

/// A thread id as a command carries it ("main": the room's own conversation).
pub fn thread_of(m: &Message) -> &str {
    m.epic_id.as_deref().unwrap_or("main")
}

/// A message that can be picked (web `forwardable`, and Chat.svelte's `askDone`): a person's or an agent's message with
/// text or files. Not a notice, an issue, a reminder, a deploy, a line about the room or a call, a deleted message, or a
/// question of your own Claude you already answered.
pub fn pickable(room: &Room, m: &Message, me: &str) -> bool {
    let line = notices::is_notice(m) || notices::is_presence(m) || notices::is_system(m) || m.tag.as_deref() == Some("call");
    let said = !display_text(&m.text).trim().is_empty() || !m.files.is_empty();
    m.id > 0 && !m.deleted && !line && notices::kind(m) == notices::Kind::Regular && said && !ask_done(room, m, me)
}

/// A permission, plan or question of your own Claude that you answered (web composer/asks.ts askDone).
fn ask_done(room: &Room, m: &Message, me: &str) -> bool {
    let text = m.text.trim_start();
    let ask = ["⏸ Seu Claude pede permissão", "⏸ Seu Claude quer seguir", "❓ Seu Claude pergunta"].iter().any(|s| text.starts_with(s));
    ask && m.by_agent && m.choices.is_some() && split_from(&m.from).1 == me && actions::answer_of(room, m).is_some()
}

/// The conversation's messages that can be picked, oldest first.
pub fn order<'a>(room: &'a Room, thread: &str, me: &str) -> Vec<&'a Message> {
    room.messages.iter().filter(|m| thread_of(m) == thread && pickable(room, m, me)).collect()
}

/// The picked ids in the thread's order, and the last one clicked (Shift+click starts its range there).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pick {
    pub ids: Vec<i64>,
    pub anchor: Option<i64>,
}

/// A click on `id` (web `pickMessage`): it toggles. With Shift, everything from the last click to this one takes the
/// last click's state. An id out of `order` changes nothing; picked ids no longer in `order` stay, before the others.
pub fn pick(was: &Pick, order: &[i64], id: i64, shift: bool) -> Pick {
    let place = |id: i64| order.iter().position(|x| *x == id);
    let Some(at) = place(id) else { return was.clone() };
    let mut on: Vec<i64> = was.ids.clone();
    match was.anchor.and_then(|a| place(a).map(|i| (a, i))).filter(|_| shift) {
        Some((anchor, from)) => {
            let range = &order[from.min(at)..=from.max(at)];
            let select = on.contains(&anchor);
            on.retain(|x| !range.contains(x));
            if select {
                on.extend(range);
            }
        }
        None if on.contains(&id) => on.retain(|x| *x != id),
        None => on.push(id),
    }
    let kept = was.ids.iter().copied().filter(|x| !order.contains(x));
    let ids = kept.chain(order.iter().copied().filter(|x| on.contains(x))).collect();
    Pick { ids, anchor: Some(id) }
}

/// Selection mode in one conversation.
pub struct Selection {
    pub room: String,
    pub thread: String,
    pub pick: Pick,
    /// Each picked message as it was when picked: one that leaves the loaded window keeps its text.
    messages: HashMap<i64, Message>,
    /// A Shift+click was used (the counts event says so).
    pub ranged: bool,
    /// The last "Copiar" did not reach the clipboard.
    pub copy_failed: bool,
    /// When it started (the bar fades in), and the last pass its bar was drawn: gone from the screen, it ends.
    pub since: Instant,
    pub seen: u64,
}

impl Selection {
    /// The picked messages, oldest first: as the room has them now, else as they were picked.
    pub fn picked(&self, room: Option<&Room>, me: &str) -> Vec<Message> {
        let now = |id: i64| room.and_then(|r| r.messages.iter().find(|m| m.id == id && pickable(r, m, me)));
        let mut out: Vec<Message> = self.pick.ids.iter().filter_map(|id| now(*id).or_else(|| self.messages.get(id))).cloned().collect();
        out.sort_by_key(|m| m.id);
        out
    }
}

/// The picker's group of a destination, in the order it lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Here,
    Rooms,
    Dms,
    Threads,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Group::Here => "Nesta sala",
            Group::Rooms => "Salas",
            Group::Dms => "Conversas",
            Group::Threads => "Threads de outras salas",
        }
    }
}

/// Where a forward can go: a room's main conversation, a DM, or a thread of a room.
#[derive(Clone, Debug, PartialEq)]
pub struct Dest {
    pub group: Group,
    pub room: String,
    pub thread: String,
    pub title: String,
    /// A thread's room, or a room's folder.
    pub detail: String,
    /// A DM's other person (you in "Você"): their face.
    pub person: Option<String>,
    pub dm: bool,
}

impl Dest {
    pub fn key(&self) -> String {
        format!("{}:{}", self.room, self.thread)
    }

    /// A room or a conversation in your list, at its main conversation.
    pub fn place(group: Group, room: &str, title: &str, detail: &str, person: Option<&str>) -> Self {
        Dest { group, room: room.into(), thread: "main".into(), title: title.into(), detail: detail.into(), person: person.map(Into::into), dm: group == Group::Dms }
    }
}

/// A receive-only chat channel (web isChatChannelId): nobody writes there, so it is never a destination.
pub fn is_channel(id: &str) -> bool {
    id.len() == 22 && id.starts_with("ch") && id[2..].bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The room you forward from, as the picker lists it: its name (the person's, in a DM), the DM's person, its threads.
pub struct Here<'a> {
    pub room: &'a str,
    pub label: &'a str,
    pub dm: Option<&'a str>,
    pub epics: &'a [Epic],
}

/// What the picker lists for a query (web `forwardDestinations`): this room's main conversation and open threads, the
/// newest first, then your rooms and your DMs (`others`, in their order). `own` ("Você") shows before anyone types.
pub fn destinations(here: &Here, others: &[Dest], own: Option<&Dest>, query: &str, en: bool) -> Vec<Dest> {
    let q = inbox::fold(query.trim());
    let matches = |d: &Dest| q.is_empty() || inbox::fold(&d.title).contains(&q) || inbox::fold(&d.detail).contains(&q);
    let dm = here.dm.is_some();
    let mut threads: Vec<&Epic> = here.epics.iter().filter(|e| !e.done).collect();
    threads.sort_by(|a, b| b.last.unwrap_or(0.0).total_cmp(&a.last.unwrap_or(0.0)));
    let main = if dm { here.label } else { tr_in(en, "Sala principal") };
    let mut out = vec![Dest { dm, ..Dest::place(Group::Here, here.room, main, if dm { "" } else { here.label }, here.dm) }];
    out.extend(threads.into_iter().take(THREADS).map(|e| Dest { thread: e.id.clone(), dm, ..Dest::place(Group::Here, here.room, &e.title, here.label, None) }));
    out.retain(|d| !is_channel(&d.room) && matches(d));
    let found: Vec<Dest> = others.iter().filter(|d| matches(d)).take(ROOMS).filter(|d| d.room != here.room && !is_channel(&d.room)).cloned().collect();
    let own = own.filter(|d| q.is_empty() && d.room != here.room && !found.iter().any(|f| f.room == d.room)).cloned();
    for group in [Group::Rooms, Group::Dms] {
        out.extend(found.iter().filter(|d| d.group == group).cloned());
    }
    out.extend(own);
    out
}

/// The open threads of your other rooms in a search's answer (web `searchThreads`).
pub fn search_threads(v: &Value, room: &str) -> Vec<Dest> {
    let text = |e: &Value, k: &str| e[k].as_str().unwrap_or("").to_string();
    v["epics"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["done"].as_bool() != Some(true) && !text(e, "id").is_empty() && text(e, "room_id") != room)
        .map(|e| Dest { thread: text(e, "id"), ..Dest::place(Group::Threads, &text(e, "room_id"), &text(e, "title"), &text(e, "room"), None) })
        .collect()
}

/// "Encaminhar para…" while it is open.
#[derive(Default)]
pub struct Picker {
    pub query: String,
    /// The threads of other rooms for `query`.
    pub threads: Vec<Dest>,
    /// When the typed query goes to the search; `searching` from the key to the answer.
    pub due: Option<Instant>,
    pub searching: bool,
    pub selected: usize,
    /// The arrows moved the highlight: keep its row in view.
    pub scroll: bool,
    /// The chosen destination's key while its files come.
    pub busy: Option<String>,
    pub error: Option<String>,
}

impl Picker {
    /// The query changed: the old threads go, and the search waits for the typing to stop.
    pub fn edited(&mut self, now: Instant) {
        self.searching = self.query.trim().chars().count() >= SEARCH_MIN;
        self.due = self.searching.then(|| now + SEARCH_WAIT);
        self.threads.clear();
        (self.error, self.selected) = (None, 0);
    }

    /// The search answered `query` (a failure lists nothing).
    pub fn answered(&mut self, query: &str, threads: Vec<Dest>) {
        if self.query.trim() == query {
            (self.threads, self.searching) = (threads, false);
        }
    }
}

/// The copies of a send's files, (name, bytes), filled by its job.
pub type Files = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// A send waiting for the copies of its files.
pub struct Outgoing {
    pub seq: u64,
    pub to: Dest,
    pub text: String,
    /// How many messages it carries.
    pub n: usize,
    pub files: Files,
}

/// A package on its way to a composer (web pending.ts). Memory only.
pub struct Pending {
    pub account: String,
    pub room: String,
    pub thread: String,
    pub text: String,
    pub files: Vec<(String, Vec<u8>)>,
    pub at: Instant,
}

#[derive(Default)]
pub struct Forward {
    pub selection: Option<Selection>,
    pub picker: Option<Picker>,
    pub outgoing: Option<Outgoing>,
    pub seq: u64,
    pending: Option<Pending>,
}

impl Forward {
    /// "Encaminhar" on a message: selection mode starts with it picked.
    pub fn start(&mut self, room: &str, m: &Message, pass: u64) {
        self.stop();
        self.selection = Some(Selection {
            room: room.into(),
            thread: thread_of(m).into(),
            pick: Pick { ids: vec![m.id], anchor: Some(m.id) },
            messages: HashMap::from([(m.id, m.clone())]),
            ranged: false,
            copy_failed: false,
            since: Instant::now(),
            seen: pass,
        });
    }

    /// Selection mode ends, with its picker and a send still waiting for files.
    pub fn stop(&mut self) {
        (self.selection, self.picker, self.outgoing) = (None, None, None);
    }

    /// Selection mode is on in this conversation.
    pub fn on(&self, room: &str, thread: &str) -> bool {
        self.selection.as_ref().is_some_and(|s| s.room == room && s.thread == thread)
    }

    pub fn picked(&self, id: i64) -> bool {
        self.selection.as_ref().is_some_and(|s| s.pick.ids.contains(&id))
    }

    /// A click on a message while selecting (web `clickForward`). `list`: what can be picked, oldest first.
    pub fn click(&mut self, list: &[&Message], id: i64, shift: bool) {
        let Some(s) = self.selection.as_mut() else { return };
        let order: Vec<i64> = list.iter().map(|m| m.id).collect();
        if !order.contains(&id) {
            return;
        }
        s.ranged |= shift && s.pick.anchor.is_some();
        s.pick = pick(&s.pick, &order, id, shift);
        s.messages.retain(|id, _| s.pick.ids.contains(id));
        s.messages.extend(list.iter().filter(|m| s.pick.ids.contains(&m.id)).map(|m| (m.id, (*m).clone())));
    }

    pub fn hold(&mut self, p: Pending) {
        self.pending = Some(p);
    }

    /// The package for this account's composer at this room and thread, once (web `takeForward`).
    pub fn take(&mut self, account: &str, room: &str, thread: &str, now: Instant) -> Option<Pending> {
        self.pending.take_if(|p| now.saturating_duration_since(p.at) > PENDING);
        self.pending.take_if(|p| p.account == account && p.room == room && p.thread == thread)
    }
}

/// One message of the package: who wrote it, when, its text and its files' names.
pub struct Item {
    pub who: String,
    pub when: String,
    pub text: String,
    pub files: Vec<String>,
}

/// Who wrote it, as the web's `messageAuthor`: a person by their name (yours too), "{via} de {who}" for an agent, a bot
/// by its own name, "chat" for the chat itself ("Call" for a line of the call).
fn author(m: &Message, en: bool) -> String {
    let via = m.via.clone().filter(|v| !v.is_empty());
    if m.from == "@vibe" {
        return if m.tag.as_deref() == Some("recorder") { "Call".into() } else { "chat".into() };
    }
    if m.bot.is_some() {
        return via.unwrap_or_else(|| tr_in(en, "Webhook").into());
    }
    let who = crate::person(&m.from).0;
    if m.by_agent { trf_in(en, "{via} de {who}", &[("via", &via.unwrap_or_else(|| "agent".into())), ("who", &who)]) } else { who }
}

/// "14:32, 25/11/2026", and "14:32, 11/25/2026" in English.
fn moment<Z: TimeZone>(at: &DateTime<Z>, en: bool) -> String
where
    Z::Offset: std::fmt::Display,
{
    at.format(if en { "%H:%M, %-m/%-d/%Y" } else { "%H:%M, %d/%m/%Y" }).to_string()
}

fn item(m: &Message, en: bool) -> Item {
    Item {
        who: author(m, en),
        when: DateTime::parse_from_rfc3339(&m.at).map(|t| moment(&t.with_timezone(&Local), en)).unwrap_or_default(),
        text: display_text(&m.text),
        files: m.files.iter().map(|f| file_name(f).to_string()).collect(),
    }
}

pub fn file_name(f: &Value) -> &str {
    f["name"].as_str().unwrap_or("")
}

/// The messages as one quote block (web `forwardText`): "Encaminhado de <from>", then each message's author and time,
/// its text and its files' names, with a bare `>` between them.
pub fn package_text(items: &[Item], from: &str, en: bool) -> String {
    if items.is_empty() {
        return String::new();
    }
    let blocks: Vec<String> = items
        .iter()
        .map(|i| {
            let text = i.text.replace("\r\n", "\n").replace('\r', "\n");
            let mut lines = vec![format!("**{}** · {}", i.who, i.when)];
            if !text.trim().is_empty() {
                lines.extend(text.trim().split('\n').map(String::from));
            }
            match i.files.as_slice() {
                [] => {}
                [name] => lines.push(trf_in(en, "Anexo: {name}", &[("name", name)])),
                names => lines.push(trf_in(en, "Anexos: {names}", &[("names", &names.join(", "))])),
            }
            lines.iter().map(|l| if l.is_empty() { ">".into() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n")
        })
        .collect();
    format!("{}\n{}", trf_in(en, "Encaminhado de {from}", &[("from", from)]), blocks.join("\n>\n"))
}

/// The package of whole messages, as "Copiar" and "Encaminhar" use it.
pub fn package(messages: &[Message], from: &str, en: bool) -> String {
    package_text(&messages.iter().map(|m| item(m, en)).collect::<Vec<_>>(), from, en)
}

/// The package after what the composer already holds, an empty line between them.
pub fn with_draft(draft: &str, text: &str) -> String {
    let before = draft.trim_end();
    if before.is_empty() { text.to_string() } else { format!("{before}\n\n{text}") }
}

/// The counts event's body (shared/schemas.ts ForwardedBody): how many, never what.
pub fn event(n: usize, files: usize, to: &str, thread: bool, range: bool) -> Value {
    json!({"n": n.clamp(1, 1000), "files": files.min(1000), "to": to, "thread": thread, "range": range})
}

/// The event's `to` for a destination chosen from `room`.
pub fn event_to(d: &Dest, room: &str) -> &'static str {
    if d.room == room {
        "same"
    } else if d.dm {
        "dm"
    } else {
        "room"
    }
}
