//! Live rooms as the person, like the web app: the open room's WebSocket (`/ws/<room>`) and the person's own channel
//! (`/ws-me`, "something you see changed": refetch `/api/me` for the rail, and `/api/inbox` while the home is open).
//! Protocol: docs/socket.md.
//! One thread, both sockets polled with a short read timeout; each reconnects with a capped backoff, passing the
//! previous close code as `rc` (the web's). The room state is kept in the socket's shape and handed to the UI as the
//! same `api::Room` that read_room fills, plus `Room::live` (receipts, acks, presence, paging).

use crate::api::{Epic, Message, Room, RoomRef, Task};
use crate::person::{Person, Socket};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Sender, TryRecvError, channel};
use std::time::{Duration, Instant};
use tungstenite::Message as Frame;

const READ_WAIT: Duration = Duration::from_millis(30);
const BACKOFF_MAX: Duration = Duration::from_secs(30);
const PING_EVERY: Duration = Duration::from_secs(25);
/// How often the person's access token is looked at; person.rs renews it when it has less than 5 minutes left.
const RENEW_EVERY: Duration = Duration::from_secs(60);
/// Warm rooms: peek sockets (`/ws/<room>?peek=1`, the web Home Inbox's: the whole room live, but looking is not
/// reading and not being online) on the rooms you left last (and, at launch, the switcher's most recent), so the next
/// switch draws them fresh. A peek is read with a 1 ms wait: it never holds up the open room.
pub const PEEKS: usize = 3;
const PEEK_WAIT: Duration = Duration::from_millis(1);
/// How long warm rooms wait to connect while the room just opened has no state yet.
const PEEK_HOLD: Duration = Duration::from_secs(3);
/// The home's Inbox (`/api/inbox`, a fan-out over your 30 newest rooms): read again on a `/ws-me` change at most this
/// often while the home is open.
const INBOX_GAP: Duration = Duration::from_secs(3);

/// `DECO_LIVE_TRACE=1`: the live thread says on stderr where its time goes (it is one thread for the open room, the
/// warm rooms, /api/me and the Inbox, so one slow step holds up all of them): `what` when `since` is 50 ms or more ago,
/// or always when `since` is None (an event), with the time since the first trace line.
fn trace(since: Option<Instant>, what: impl FnOnce() -> String) {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("DECO_LIVE_TRACE").is_some());
    static T0: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
    let took = since.map(|t| t.elapsed());
    if *ON && took.is_none_or(|d| d >= Duration::from_millis(50)) {
        let at = T0.elapsed().as_secs_f64() * 1000.0;
        match took {
            Some(d) => eprintln!("live {at:>9.0} ms  {} took {:.0} ms", what(), d.as_secs_f64() * 1000.0),
            None => eprintln!("live {at:>9.0} ms  {}", what()),
        }
    }
}

/// What the room socket knows beyond read_room.
#[derive(Clone, Debug, Default)]
pub struct Extra {
    /// Who the socket is (state `me`).
    pub me: String,
    pub online: Vec<String>,
    pub receipts: Vec<Receipt>,
    pub acks: Vec<Ack>,
    /// email → display name (the room's `names`).
    pub names: HashMap<String, String>,
    /// Threads whose every message is here (state `full`, or an `older` page that said no more).
    pub complete: HashSet<String>,
    /// Threads with a message you have not seen (state `unread`, then new lines): the sidebar's bold rows.
    pub unread: HashSet<String>,
    /// The thread the socket was told you look at (`thread.open`).
    pub thread: String,
    /// Messages kept apart from the threads' pages (state `origins`): where epics came from, for their origin card.
    pub origins: Vec<Message>,
    /// The room socket is up (false while it reconnects).
    pub connected: bool,
    /// The room's polls by id (state `polls`, `poll` events): {id, question, options, multi, closed, author, votes}.
    pub polls: HashMap<String, Value>,
    /// The room's members (emails) and its owner: task owners to pick, who may close a poll.
    pub members: Vec<String>,
    #[allow(dead_code)]
    pub owner: String,
    /// The room's decision log and reminders (shared/room.ts DecisionSchema, ReminderSchema), as sent.
    pub decisions: Vec<Value>,
    pub reminders: Vec<Value>,
    /// The last `docVersions` ({epic, versions: [{id, by, msg_id, ts, size}]}) and `docVersion` ({id, epic, text, by, ts}) answers.
    pub doc_versions: Option<Value>,
    pub doc_version: Option<Value>,
    /// People's "Convidados" (web people/model.ts `invited`): members never signed in or still pending, then invites
    /// waiting for a yes, then the ones who said no. `declined` marks the last.
    pub invited: Vec<String>,
    pub declined: Vec<String>,
    /// People's "Pedindo pra entrar": access requests ({email, name, ts}).
    pub requests: Vec<Value>,
}

impl Extra {
    /// The room's name for someone, else the email's local part (the web's `vb.name`).
    pub fn name(&self, email: &str) -> String {
        self.names.get(email).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| email.split('@').next().unwrap_or(email).to_string())
    }
}

/// An agent's read cursor in the room ("visto por"): `who` is the agent (model or client), `email` its person.
#[derive(Deserialize, Clone, Debug, Default)]
pub struct Receipt {
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub who: String,
    #[serde(default)]
    pub read: i64,
    #[serde(default)]
    pub delivered: i64,
    /// A person's read point (no agent): their face with no agent mark.
    #[serde(default)]
    pub person: bool,
    /// The agent's @name in the room (claude-3) and its kind (claude, codex…); absent on older rows.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
}

/// An agent on a message: doing / done / idle / blocked / dismissed.
#[derive(Deserialize, Clone, Debug, Default)]
pub struct Ack {
    pub msg_id: i64,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub who: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub ts: i64,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
}

/// Which agent a row is: its @name here when it said it, else its model (the web's agentOf).
pub fn agent_of(name: &Option<String>, who: &str) -> String {
    name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| who.to_string())
}

// ---- the socket's shapes (shared/room.ts), only the fields drawn ----

#[derive(Deserialize, Clone, Default)]
struct Wire {
    #[serde(default)]
    me: String,
    #[serde(default)]
    book: Book,
    #[serde(default)]
    messages: Vec<WMsg>,
    #[serde(default)]
    origins: Vec<WMsg>,
    #[serde(default)]
    epics: Vec<WEpic>,
    #[serde(default)]
    doc: String,
    #[serde(default)]
    docs: HashMap<String, String>,
    #[serde(default)]
    online: Vec<String>,
    #[serde(default)]
    names: HashMap<String, String>,
    /// The room's members' emails (People, @mentions).
    #[serde(default)]
    members: Vec<String>,
    #[serde(default)]
    avatars: HashMap<String, f64>,
    /// Invites (state and `members` event): pending = invited and not in yet, declined = said no.
    #[serde(default)]
    pending: Vec<String>,
    #[serde(default)]
    invited: Vec<String>,
    #[serde(default)]
    declined: Vec<String>,
    #[serde(default)]
    requests: Vec<Value>,
    #[serde(default)]
    receipts: Vec<Receipt>,
    #[serde(default)]
    acks: Vec<Ack>,
    #[serde(default)]
    pins: Vec<Value>,
    #[serde(default)]
    decisions: Vec<Value>,
    #[serde(default)]
    reminders: Vec<Value>,
    #[serde(skip)]
    doc_versions: Option<Value>,
    #[serde(skip)]
    doc_version: Option<Value>,
    #[serde(default)]
    full: Vec<String>,
    #[serde(default)]
    unread: Vec<String>,
    #[serde(default)]
    polls: HashMap<String, Value>,
}

#[derive(Deserialize, Clone, Default)]
struct Book {
    #[serde(default)]
    title: String,
    #[serde(default)]
    owner: String,
}

#[derive(Deserialize, Clone)]
struct WMsg {
    id: i64,
    #[serde(default)]
    thread: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    ts: f64,
    #[serde(default)]
    text: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    tag: Option<String>,
    #[serde(default)]
    via: Option<String>,
    #[serde(default)]
    reply_to: Option<i64>,
    #[serde(default)]
    choices: Option<String>,
    #[serde(default)]
    card: Option<String>,
    #[serde(default)]
    files: Option<Vec<Value>>,
    #[serde(default)]
    reactions: Option<Map<String, Value>>,
    #[serde(default)]
    agent_name: Option<String>,
    #[serde(default)]
    agent_kind: Option<String>,
    #[serde(default)]
    edited: Option<f64>,
    #[serde(default)]
    deleted: Option<f64>,
    #[serde(default)]
    quiet: Option<bool>,
    #[serde(default)]
    for_who: Option<String>,
    #[serde(default)]
    poll: Option<String>,
}

#[derive(Deserialize, Clone)]
struct WEpic {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    tasks: Vec<WTask>,
    #[serde(default)]
    archived: Option<bool>,
    /// `done` in newer servers (archived in older ones).
    #[serde(default)]
    done: Option<bool>,
    #[serde(default)]
    owner: Option<String>,
    #[serde(default)]
    from_msg: Option<i64>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    pinned: Option<bool>,
    #[serde(default)]
    created: Option<f64>,
}

#[derive(Deserialize, Clone)]
struct WTask {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    done: bool,
    #[serde(default)]
    owner: Option<String>,
    #[serde(default)]
    status: Option<String>,
}

impl Wire {
    /// read_room's `from`: "Name <email>", the bare email, or "@vibe".
    fn who(&self, email: &str) -> String {
        match (email, self.names.get(email)) {
            ("ai", _) => "@vibe".into(),
            (_, Some(n)) if !n.is_empty() => format!("{n} <{email}>"),
            _ => email.to_string(),
        }
    }

    fn message(&self, m: &WMsg, by_id: &HashMap<i64, &WMsg>) -> Message {
        let parse = |s: &Option<String>| s.as_deref().and_then(|s| serde_json::from_str(s).ok());
        Message {
            id: m.id,
            at: chrono::DateTime::from_timestamp_millis(m.ts as i64).map(|t| t.to_rfc3339()).unwrap_or_default(),
            epic_id: (m.thread != "main").then(|| m.thread.clone()),
            from: self.who(&m.author),
            by_agent: m.kind.as_deref() == Some("agent"),
            from_agent: m.agent_kind.clone().or_else(|| m.via.clone()),
            text: m.text.clone(),
            reply_to: m.reply_to,
            reply_quote: m.reply_to.and_then(|r| by_id.get(&r)).map(|q| json!({"id": q.id, "from": self.who(&q.author), "text": q.text})),
            choices: parse(&m.choices),
            files: m.files.clone().unwrap_or_default(),
            card: parse(&m.card),
            reactions: m.reactions.clone().filter(|r| !r.is_empty()),
            via: m.agent_name.clone().filter(|n| !n.is_empty()).or_else(|| m.via.clone()),
            tag: m.tag.clone(),
            edited: m.edited.is_some(),
            deleted: m.deleted.is_some(),
            poll: m.poll.clone(),
            quiet: m.quiet == Some(true),
            for_who: m.for_who.clone(),
        }
    }

    fn room(&self, id: &str, complete: &HashSet<String>, connected: bool, thread: &str) -> Room {
        let by_id: HashMap<i64, &WMsg> = self.messages.iter().chain(self.origins.iter()).map(|m| (m.id, m)).collect();
        // the photos' versions (`/api/avatar/<email>?v=`): every face drawn from here on uses them
        crate::avatar::learn(self.avatars.iter().map(|(k, v)| (k.as_str(), *v as u64)));
        let shown = |m: &&WMsg| !m.text.is_empty() || m.files.as_ref().is_some_and(|f| !f.is_empty()) || m.card.is_some() || m.deleted.is_some() || m.poll.is_some();
        let owner = |o: &Option<String>| o.as_deref().filter(|o| !o.is_empty()).map(|o| self.who(o));
        Room {
            room_id: id.to_string(),
            title: self.book.title.clone(),
            doc: self.doc.clone(),
            epics: self
                .epics
                .iter()
                .map(|e| Epic {
                    id: e.id.clone(),
                    title: e.title.clone(),
                    archived: e.archived.unwrap_or(false) || e.done.unwrap_or(false),
                    status: e.status.clone().unwrap_or_default(),
                    from_message_id: e.from_msg,
                    owner: owner(&e.owner),
                    doc: self.docs.get(&e.id).cloned(),
                    tasks: e.tasks.iter().map(|t| Task { id: t.id.clone(), title: t.title.clone(), done: t.done, owner: owner(&t.owner), status: t.status.clone().unwrap_or_default() }).collect(),
                    pinned: e.pinned.unwrap_or(false),
                    created: e.created,
                })
                .collect(),
            messages: self.messages.iter().filter(shown).map(|m| self.message(m, &by_id)).collect(),
            pins: self.pins.clone(),
            you_are: None,
            // read_room's shape, "email @handle": the handle as the web's mentionPicks makes it (first name, else local part)
            members: self
                .members
                .iter()
                .map(|e| {
                    let first = crate::composer::fold(self.names.get(e).and_then(|n| n.split_whitespace().next()).unwrap_or(""));
                    let local = e.split('@').next().unwrap_or("");
                    let handle = if first.is_empty() { crate::composer::fold(local.split(['.', '_', '+', '-']).next().unwrap_or(local)) } else { first };
                    format!("{e} @{handle}")
                })
                .collect(),
            live: Some(Extra {
                me: self.me.clone(),
                online: self.online.clone(),
                receipts: self.receipts.clone(),
                acks: self.acks.clone(),
                names: self.names.clone(),
                complete: complete.clone(),
                unread: self.unread.iter().filter(|t| *t != thread).cloned().collect(),
                thread: thread.to_string(),
                origins: self.origins.iter().filter(|o| !self.messages.iter().any(|m| m.id == o.id)).map(|m| self.message(m, &by_id)).collect(),
                connected,
                polls: self.polls.clone(),
                members: self.members.clone(),
                owner: self.book.owner.clone(),
                decisions: self.decisions.clone(),
                reminders: self.reminders.clone(),
                doc_versions: self.doc_versions.clone(),
                doc_version: self.doc_version.clone(),
                invited: {
                    let out = |e: &String| self.pending.contains(e) || self.declined.contains(e);
                    let mut v: Vec<String> = self.members.iter().filter(|e| out(e)).cloned().collect();
                    v.extend(self.invited.iter().filter(|e| !self.members.contains(e)).cloned());
                    v
                },
                declined: self.declined.iter().filter(|e| !self.pending.contains(e)).cloned().collect(),
                requests: self.requests.clone(),
            }),
        }
    }

    /// One pushed event (shared/events.ts); true when the room changed.
    fn apply(&mut self, t: &str, p: &Value, complete: &mut HashSet<String>) -> bool {
        fn get<T: serde::de::DeserializeOwned>(v: &Value) -> Option<T> {
            serde_json::from_value(v.clone()).ok()
        }
        let id = p["id"].as_i64().unwrap_or(-1);
        fn msg(w: &mut Wire, id: i64) -> impl Iterator<Item = &mut WMsg> {
            w.messages.iter_mut().chain(w.origins.iter_mut()).filter(move |m| m.id == id)
        }
        match t {
            "msg" => match get::<WMsg>(&p["m"]) {
                Some(m) if !self.messages.iter().any(|o| o.id == m.id) => {
                    // the web's countsAsUnread: not your own words, not a quiet line, not a reminder for someone else
                    let mine = m.author == self.me && m.kind.is_none();
                    if !mine && m.quiet != Some(true) && m.for_who.as_deref().is_none_or(|w| w == self.me) && !self.unread.contains(&m.thread) {
                        self.unread.push(m.thread.clone());
                    }
                    self.messages.push(m);
                }
                _ => return false,
            },
            "msgEdit" => msg(self, id).for_each(|m| match p["deleted"].as_f64() {
                Some(d) => (m.text, m.deleted, m.files, m.card, m.choices) = (String::new(), Some(d), None, None, None),
                None => (m.text, m.edited) = (p["text"].as_str().unwrap_or("").into(), p["edited"].as_f64().or(Some(1.0))),
            }),
            "moved" => msg(self, id).for_each(|m| m.thread = p["thread"].as_str().unwrap_or("main").into()),
            "msgCard" => msg(self, id).for_each(|m| m.card = p["card"].as_str().map(Into::into)),
            "closed" => msg(self, id).for_each(|m| m.choices = p["choices"].as_str().map(Into::into)),
            "delta" => msg(self, id).for_each(|m| m.text = p["text"].as_str().unwrap_or("").into()),
            "reactions" => msg(self, id).for_each(|m| m.reactions = p["reactions"].as_object().cloned()),
            "epics" => self.epics = get(&p["epics"]).unwrap_or_default(),
            "epicsPatch" => {
                let mut have: HashMap<String, WEpic> = self.epics.drain(..).map(|e| (e.id.clone(), e)).collect();
                for e in get::<Vec<WEpic>>(&p["changed"]).unwrap_or_default() {
                    have.insert(e.id.clone(), e);
                }
                let order: Vec<String> = get(&p["order"]).unwrap_or_default();
                self.epics = order.iter().filter_map(|id| have.remove(id)).collect();
            }
            "doc" => {
                let epic = p["epic"].as_str().unwrap_or("");
                match (p["stale"].as_bool() == Some(true), epic.is_empty()) {
                    (true, _) => {
                        self.docs.remove(epic);
                    }
                    (false, true) => self.doc = p["text"].as_str().unwrap_or("").into(),
                    (false, false) => {
                        self.docs.insert(epic.into(), p["text"].as_str().unwrap_or("").into());
                    }
                }
            }
            "meta" => match p["title"].as_str() {
                Some(t) => self.book.title = t.into(),
                None => return false,
            },
            "poll" => {
                let id = p["poll"]["id"].as_str().unwrap_or("").to_string();
                self.polls.insert(id, p["poll"].clone());
            }
            "members" => {
                if let Some(n) = get(&p["names"]) {
                    self.names = n;
                }
                if let Some(m) = get(&p["members"]) {
                    self.members = m;
                }
                if let Some(a) = get(&p["avatars"]) {
                    self.avatars = a;
                }
                self.pending = get(&p["pending"]).unwrap_or_default();
                self.invited = get(&p["invited"]).unwrap_or_default();
                self.declined = get(&p["declined"]).unwrap_or_default();
                if let Some(r) = get(&p["requests"]) {
                    self.requests = r;
                }
            }
            "requests" => self.requests = get(&p["requests"]).unwrap_or_default(),
            "pins" => self.pins = get(&p["pins"]).unwrap_or_default(),
            "decisions" => self.decisions = get(&p["decisions"]).unwrap_or_default(),
            "reminders" => self.reminders = get(&p["reminders"]).unwrap_or_default(),
            "docVersions" => self.doc_versions = Some(p.clone()),
            "docVersion" => self.doc_version = Some(p.clone()),
            "receipts" => self.receipts = get(&p["receipts"]).unwrap_or_default(),
            "acks" => self.acks = get(&p["acks"]).unwrap_or_default(),
            "ackRows" => {
                let rows: Vec<Ack> = get(&p["acks"]).unwrap_or_default();
                let key = |a: &Ack| (a.msg_id, a.agent.clone().unwrap_or_else(|| a.email.clone()));
                let keys: HashSet<_> = rows.iter().map(key).collect();
                self.acks.retain(|a| !keys.contains(&key(a)));
                self.acks.splice(0..0, rows);
            }
            "online" => self.online = get(&p["online"]).unwrap_or_default(),
            "older" => {
                let page: Vec<WMsg> = get(&p["messages"]).unwrap_or_default();
                let have: HashSet<i64> = self.messages.iter().map(|m| m.id).collect();
                self.messages.extend(page.into_iter().filter(|m| !have.contains(&m.id)));
                self.messages.sort_by_key(|m| m.id);
                if p["more"].as_bool() == Some(false) {
                    complete.insert(p["thread"].as_str().unwrap_or("main").into());
                }
            }
            _ => return false,
        }
        true
    }
}

// ---- the rail: /api/me's rooms with their unread state ----

/// The web's `unread` (home/model.ts): people wrote after what you read → "human" (with about how many), else agents.
/// Also each room's red number (waits/model.ts waitCount: the `m…` waits there), its busy_until and its call.
/// Who you can DM at once (web app-navigation/contacts.ts): people from all your rooms, then connections you
/// share no room with; yourself left out, each once, as (email, name or email).
pub fn contacts(me: &Value) -> Vec<(String, String)> {
    let mine = me["email"].as_str().unwrap_or("");
    let mut out: Vec<(String, String)> = vec![];
    for p in ["people", "friends"].iter().flat_map(|k| me[*k].as_array().into_iter().flatten()) {
        let Some(email) = p["email"].as_str().filter(|e| !e.is_empty() && *e != mine) else { continue };
        if !out.iter().any(|(e, _)| e == email) {
            out.push((email.into(), p["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(email).into()));
        }
    }
    out
}

fn rooms(books: &[Value], seen: &HashMap<String, i64>, waits: &[Value]) -> Vec<RoomRef> {
    let n = |b: &Value, k: &str| b[k].as_f64().unwrap_or(0.0) as i64;
    let mut list: Vec<&Value> = books.iter().filter(|b| n(b, "dm") == 0).collect();
    list.sort_by_key(|b| (b["position"].as_f64().map_or(i64::MAX, |p| p as i64), n(b, "created_at")));
    list.into_iter().map(|b| room_ref(b, seen, waits)).collect()
}

/// The home sidebar's DMs (web home/model.ts dmEntries): your own DM's id, then the ones you have talked in, newest
/// first, each titled with the other person's name, with their email.
fn dms(me: &Value, seen: &HashMap<String, i64>, waits: &[Value]) -> (String, Option<RoomRef>, Vec<(RoomRef, String)>) {
    let who = crate::inbox::Who::from_me(me);
    let books = me["books"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut talked: Vec<(RoomRef, String)> = books
        .iter()
        .filter_map(|b| {
            let email = who.dms.get(b["id"].as_str()?)?;
            let mut r = room_ref(b, seen, waits);
            r.title = who.person_name(email);
            Some((r, email.clone()))
        })
        .collect();
    talked.sort_by_key(|(r, _)| std::cmp::Reverse(r.last_activity.parse::<i64>().unwrap_or(0)));
    // your own DM's row ("Você"): rooms() leaves every DM out, so it is built here
    let own = books.iter().find(|b| b["id"].as_str() == Some(who.dm.as_str())).map(|b| room_ref(b, seen, waits));
    (who.dm, own, talked)
}

/// One /api/me book as a list row: its unread state, waits, busy_until and call.
fn room_ref(b: &Value, seen: &HashMap<String, i64>, waits: &[Value]) -> RoomRef {
    let n = |k: &str| b[k].as_f64().unwrap_or(0.0) as i64;
    let id = b["id"].as_str().unwrap_or("").to_string();
    let read = n("read_id").max(seen.get(&id).copied().unwrap_or(0));
    let (human, agent) = (n("last_human_id"), n("last_agent_id"));
    let unread = if human > read { Some("human") } else if agent > read { Some("agent") } else { None };
    RoomRef {
        title: b["title"].as_str().unwrap_or("").to_string(),
        last_activity: n("updated_at").to_string(),
        unread: unread.map(Into::into),
        fresh: if unread == Some("human") { (human.max(agent) - read).max(1) as u32 } else { 0 },
        new_messages: if unread.is_some() { (human.max(agent) - read).max(1) as u64 } else { 0 },
        icon: b["icon"].as_f64().filter(|v| *v > 0.0).map(|v| v as u64),
        waits: waits.iter().filter(|w| w["book_id"] == id.as_str() && w["ref"].as_str().is_some_and(|r| r.starts_with('m'))).count() as u32,
        busy_until: n("busy_until"),
        call: b["in_call"]
            .as_str()
            .and_then(|j| serde_json::from_str::<Vec<String>>(j).ok())
            .filter(|names| !names.is_empty())
            .map(|names| names.join(", ")),
        last_by: b["last_by"].as_str().unwrap_or("").to_string(),
        last_by_name: b["last_by_name"].as_str().unwrap_or("").to_string(),
        last_text: b["last_text"].as_str().unwrap_or("").to_string(),
        last_agent: n("last_agent") == 1,
        last_agent_name: b["last_agent_name"].as_str().unwrap_or("").to_string(),
        position: b["position"].as_f64(),
        rail_folder: b["rail_folder"].as_str().filter(|f| !f.is_empty()).map(Into::into),
        room_id: id,
    }
}

// ---- the sockets ----

pub enum Out {
    Room(Room),
    Rooms(Vec<RoomRef>),
    /// /api/me's DMs, for the home sidebar (`dms`): your own DM's id, and the ones you have talked in.
    Dms { own: String, own_ref: Option<RoomRef>, talked: Vec<(RoomRef, String)> },
    /// `/ws-me` `presence` (src/person.ts): who of your contacts is online; `all` replaces what was known.
    Presence { people: Vec<(String, bool)>, all: bool },
    /// /api/me's `folders` (yours on the rail; none from a server before folders), sent just before its `Rooms`.
    Folders(Vec<crate::rail::Folder>),
    /// The person's email (/api/me), for when there is no CLI session to tell it.
    Me(String),
    /// The person's full name (/api/me): the sidebar foot's.
    Name(String),
    Error(String),
    /// A command (`Live::send`) the room took, by its method.
    Done(String),
    /// `/ws-me` `agents {book}`: that room's agents changed ("*" = all your rooms); People refetches them.
    Agents(String),
    /// /api/me's waits, all rooms: the cube's red number (AppNavigation `waiting`) is how many; notify.rs banners
    /// the new ones.
    Waiting(Vec<crate::api::Wait>),
    /// `/ws-me` `alert {book}`: something in a room you don't have open is for you (a mention, a DM, your agent asks;
    /// sent with the web push, src/book.ts notify). The room's title (DMs too, which the rail leaves out).
    Alert { book: String, title: String },
    /// The person's channel connected (true) or can't (false: no network, the app runs on its cache).
    Online(bool),
    /// The person's session can't be renewed (true: nothing connects until "Entrar de novo"), or is back (false).
    Expired(bool),
    /// Who you can DM at once (/api/me `people`, then `friends`): the new-message search, as (email, name).
    Contacts(Vec<(String, String)>),
    /// `/api/inbox` (the home is open), with the /api/me it was read after; or why it could not be read.
    HomeInbox(Result<crate::inbox::InboxResult, String>),
    /// The home's open item's room, at its thread (`Live::work`): its state on each change.
    Work(Room),
}

enum In {
    Open(String),
    /// The thread on screen: `thread.open` (the server reads it for you; it leaves the unread ones).
    Thread(String),
    Older { thread: String, before: Option<i64> },
    /// A command for the open room (`{"t": method, …params}`), sent with an id: a refusal comes back as an error.
    Send(Value),
    /// Keep these rooms warm (peek sockets), the first one newest.
    Warm(Vec<String>),
    /// Read /api/me again now.
    Me,
    /// The home opened (read the Inbox now, and again on each change) or closed (stop).
    Home(bool),
    /// The room and thread of the home's open item (the web's TaskWorkspace), None: none.
    Work(Option<(String, String)>),
}

pub struct Live {
    tx: Sender<In>,
}

impl Live {
    /// Show this room (connects its socket, or hands back what is already here).
    pub fn open(&self, room: &str) {
        let _ = self.tx.send(In::Open(room.into()));
    }

    pub fn thread(&self, thread: &str) {
        let _ = self.tx.send(In::Thread(thread.into()));
    }

    /// The page of `thread` before message `before` (None = its newest), 100 at a time.
    pub fn older(&self, thread: &str, before: Option<i64>) {
        let _ = self.tx.send(In::Older { thread: thread.into(), before });
    }

    /// A room command over the open room's socket (`doc`, `doc.versions`, `decision.del`, `reminder.*`…).
    pub fn send(&self, cmd: Value) {
        let _ = self.tx.send(In::Send(cmd));
    }

    pub fn warm(&self, rooms: Vec<String>) {
        let _ = self.tx.send(In::Warm(rooms));
    }

    /// Read /api/me again (the rail), as the web does when its tab comes back.
    pub fn me(&self) {
        let _ = self.tx.send(In::Me);
    }

    /// The home opened (its Inbox is read now and on each `/ws-me` change) or closed.
    pub fn home(&self, open: bool) {
        let _ = self.tx.send(In::Home(open));
    }

    /// Peek at this room's thread for the home's open item (None: stop).
    pub fn work(&self, at: Option<(String, String)>) {
        let _ = self.tx.send(In::Work(at));
    }
}

pub fn spawn(person: Person, on: impl Fn(Out) + Send + 'static) -> Live {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let logins = person.logins();
        let mut w = Worker { person, logins, expired: false, renew_at: Instant::now() + RENEW_EVERY, on, room: None, thread: "main".into(), me: Link::new("/ws-me".into()), wire: None, complete: HashSet::new(), books: vec![], seen: HashMap::new(), waits: vec![], me_due: Some(Instant::now()), next: 0, asked: HashSet::new(), peeks: vec![], online: None, me_raw: Value::Null, home: false, inbox_due: None, inbox_at: None, opened: Instant::now(), work: None };
        loop {
            loop {
                match rx.try_recv() {
                    Ok(c) => w.cmd(c),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            w.tick();
        }
    });
    Live { tx }
}

/// One socket and its reconnect schedule.
struct Link {
    path: String,
    sock: Option<Socket>,
    retry_at: Instant,
    backoff: Duration,
    /// The last close code, sent as `rc` on the next connect (the server logs reconnects by it).
    rc: Option<u16>,
    fails: u32,
    pinged: Instant,
    /// How long a read waits for a frame.
    wait: Duration,
}

impl Link {
    fn new(path: String) -> Self {
        Self { path, sock: None, retry_at: Instant::now(), backoff: Duration::from_secs(1), rc: None, fails: 0, pinged: Instant::now(), wait: READ_WAIT }
    }

    fn peek(room: &str) -> Self {
        Self { wait: PEEK_WAIT, ..Self::new(format!("/ws/{room}?peek=1")) }
    }

    /// Connects when it is time; Some(error) on the 3rd failure in a row (the UI says so once, then keeps retrying).
    fn ensure(&mut self, person: &mut Person) -> Option<String> {
        if self.sock.is_some() || Instant::now() < self.retry_at {
            return None;
        }
        let sep = if self.path.contains('?') { '&' } else { '?' };
        let path = self.rc.map_or(self.path.clone(), |c| format!("{}{sep}rc={c}", self.path));
        match person.socket(&path) {
            Ok(s) => {
                let tcp = match s.get_ref() {
                    tungstenite::stream::MaybeTlsStream::Plain(t) => Some(t),
                    tungstenite::stream::MaybeTlsStream::Rustls(t) => Some(t.get_ref()),
                    _ => None,
                };
                if let Some(t) = tcp {
                    let _ = t.set_read_timeout(Some(self.wait));
                }
                self.sock = Some(s);
                self.pinged = Instant::now();
                None
            }
            // not the network: the session is over (live.rs stops connecting until a new login)
            Err(e) if crate::person::is_expired(&e) => {
                self.retry_at = Instant::now() + Duration::from_secs(2);
                None
            }
            Err(e) => {
                self.down(1006);
                (self.fails == 3).then(|| format!("ao vivo: {e:#} (tentando de novo)"))
            }
        }
    }

    fn down(&mut self, code: u16) {
        self.sock = None;
        self.rc = Some(code);
        self.fails += 1;
        self.retry_at = Instant::now() + self.backoff;
        self.backoff = (self.backoff * 2).min(BACKOFF_MAX);
    }

    /// The frames waiting (JSON), without blocking past the read timeout.
    fn read(&mut self) -> Vec<Value> {
        let mut out = vec![];
        let Some(s) = self.sock.as_mut() else { return out };
        let mut closed = None;
        if self.pinged.elapsed() > PING_EVERY {
            self.pinged = Instant::now();
            if s.send(Frame::Ping(Default::default())).is_err() {
                closed = Some(1006);
            }
        }
        while closed.is_none() && out.len() < 256 {
            match s.read() {
                Ok(Frame::Text(t)) => {
                    let at = Instant::now();
                    out.extend(serde_json::from_str::<Value>(&t).ok());
                    if t.len() > 64 * 1024 {
                        trace(None, || format!("{}: a {} KB frame, JSON in {:.0} ms", self.path, t.len() / 1024, at.elapsed().as_secs_f64() * 1000.0));
                    }
                }
                Ok(Frame::Close(f)) => closed = Some(f.map_or(1005, |f| f.code.into())),
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => break,
                Err(_) => closed = Some(1006),
            }
        }
        if !out.is_empty() {
            (self.fails, self.backoff) = (0, Duration::from_secs(1));
        }
        if let Some(c) = closed {
            self.down(c);
        }
        out
    }

    fn send(&mut self, v: Value) {
        if let Some(s) = self.sock.as_mut() {
            if s.send(Frame::text(v.to_string())).is_err() {
                self.down(1006);
            }
        }
    }

    /// Connect again at once (a new login): the backoff and the failures start over.
    fn retry_now(&mut self) {
        (self.retry_at, self.backoff, self.fails) = (Instant::now(), Duration::from_secs(1), 0);
    }

    fn close(&mut self) {
        if let Some(mut s) = self.sock.take() {
            let _ = s.close(None);
            let _ = s.flush();
        }
    }
}

struct Worker<F> {
    person: Person,
    /// `person.logins()` last seen: when it moves (Entrar de novo), every socket connects again at once.
    logins: u64,
    /// The session can't be renewed (told to the UI as `Out::Expired`): nothing connects or reads until a login.
    expired: bool,
    /// When the access token is checked next (renewed ahead of its end, so a reconnect never waits on a refresh).
    renew_at: Instant,
    on: F,
    room: Option<(String, Link)>,
    /// The thread on screen (the socket's `t`, then `thread.open`).
    thread: String,
    me: Link,
    wire: Option<Wire>,
    complete: HashSet<String>,
    /// /api/me's books, and the newest message seen per room while it was open (the web's local `seen`).
    books: Vec<Value>,
    seen: HashMap<String, i64>,
    /// /api/me's waits: what waits on you, per room (the rail's red numbers; all of them on the cube).
    waits: Vec<Value>,
    me_due: Option<Instant>,
    next: u64,
    /// `older` pages asked for and not answered yet (thread, before).
    asked: HashSet<(String, i64)>,
    /// Warm rooms, newest first (PEEKS).
    peeks: Vec<Peek>,
    /// The person's channel: up, down after trying, or not tried yet.
    online: Option<bool>,
    /// The last /api/me, for the Inbox's names.
    me_raw: Value,
    /// The home is open: its Inbox is read when due (on open, then after each /api/me while open, INBOX_GAP apart).
    home: bool,
    inbox_due: Option<Instant>,
    inbox_at: Option<Instant>,
    /// When the open room was opened: warm rooms wait for its state, at most PEEK_HOLD after this.
    opened: Instant,
    /// The home's open item: a peek on its room at its thread (`/ws/<room>?t=<thread>&peek=1`, the web
    /// TaskWorkspace's: live, not reading, not online), and that thread.
    work: Option<(Peek, String)>,
}

struct Peek {
    id: String,
    link: Link,
    wire: Option<Wire>,
    complete: HashSet<String>,
}

impl Peek {
    fn new(id: String) -> Self {
        Self { link: Link::peek(&id), id, wire: None, complete: HashSet::new() }
    }

    /// At a thread: its messages come with the state.
    fn at(id: String, thread: &str) -> Self {
        let link = Link { wait: PEEK_WAIT, ..Link::new(format!("/ws/{id}?t={thread}&peek=1")) };
        Self { link, id, wire: None, complete: HashSet::new() }
    }

    /// This tick's frames into its state; true when it changed.
    fn read(&mut self) -> bool {
        let mut changed = false;
        for v in self.link.read() {
            let (Some(t), None) = (v["method"].as_str(), v.get("id")) else { continue };
            if t == "state" {
                if let Ok(w) = serde_json::from_value::<Wire>(v["params"].clone()) {
                    self.complete = w.full.iter().cloned().collect();
                    self.wire = Some(w);
                    changed = true;
                }
            } else if let Some(w) = self.wire.as_mut() {
                changed |= w.apply(t, &v["params"], &mut self.complete);
            }
        }
        changed
    }
}

impl<F: Fn(Out)> Worker<F> {
    fn cmd(&mut self, c: In) {
        match c {
            In::Open(id) if self.room.as_ref().is_some_and(|r| r.0 == id) => self.emit_room(),
            In::Open(id) => {
                trace(None, || format!("open {id} (warm: {})", self.peeks.iter().any(|p| p.id == id)));
                self.opened = Instant::now();
                if let Some((old_id, mut old)) = self.room.take() {
                    old.close();
                    self.warm(vec![old_id]); // the room you leave stays warm
                }
                if let Some(i) = self.peeks.iter().position(|p| p.id == id) {
                    self.peeks.remove(i).link.close();
                }
                self.room = Some((id.clone(), Link::new(format!("/ws/{id}?t=main"))));
                self.thread = "main".into();
                (self.wire, self.complete, self.asked) = (None, HashSet::new(), HashSet::new());
                if !self.books.is_empty() {
                    (self.on)(Out::Rooms(rooms(&self.books, &self.seen, &self.waits)));
                }
            }
            In::Thread(t) if t == self.thread => self.emit_room(),
            In::Thread(t) => {
                if let Some((_, l)) = self.room.as_mut() {
                    l.send(json!({"jsonrpc": "2.0", "method": "thread.open", "params": {"thread": t}}));
                    // the state carries only the open thread's doc: an epic opened later asks for its own (as the web)
                    if t != "main" && !self.wire.as_ref().is_some_and(|w| w.docs.contains_key(&t)) {
                        l.send(json!({"jsonrpc": "2.0", "method": "doc.get", "params": {"epic": t}}));
                    }
                }
                if let Some(w) = self.wire.as_mut() {
                    w.unread.retain(|u| u != &t);
                }
                self.thread = t;
                self.emit_room();
            }
            In::Send(mut params) => {
                let method = params.as_object_mut().and_then(|o| o.remove("t")).and_then(|t| t.as_str().map(String::from)).unwrap_or_default();
                self.next += 1;
                match self.room.as_mut().filter(|(_, l)| l.sock.is_some()) {
                    Some((_, l)) => l.send(json!({"jsonrpc": "2.0", "id": format!("c-{}-{method}", self.next), "method": method, "params": params})),
                    None if self.person.expired() => (self.on)(Out::Expired(true)), // the composer's bar asks to log in
                    // ponytail: no queue while the socket reconnects (the web's also refuses); say so and let the person retry.
                    None => (self.on)(Out::Error("sem conexão com a sala agora: tente de novo".into())),
                }
            }
            In::Warm(ids) => self.warm(ids),
            In::Me => self.me_due = Some(Instant::now()),
            In::Home(open) => {
                self.home = open;
                self.inbox_due = open.then(Instant::now);
            }
            In::Work(at) => {
                if at.as_ref() == self.work.as_ref().map(|(p, t)| (p.id.clone(), t.clone())).as_ref() {
                    // the same item again: its state as it is now
                    if let Some((p, t)) = &self.work
                        && let Some(w) = &p.wire
                    {
                        (self.on)(Out::Work(w.room(&p.id, &p.complete, p.link.sock.is_some(), t)));
                    }
                    return;
                }
                if let Some((mut p, _)) = self.work.take() {
                    p.link.close();
                }
                self.work = at.map(|(room, thread)| (Peek::at(room, &thread), thread));
            }
            In::Older { thread, before } => {
                let key = (thread.clone(), before.unwrap_or(0));
                if self.complete.contains(&thread) || !self.asked.insert(key) {
                    return;
                }
                self.next += 1;
                let mut params = json!({"thread": thread});
                if let Some(b) = before {
                    params["before"] = json!(b);
                }
                if let Some((_, l)) = self.room.as_mut() {
                    l.send(json!({"jsonrpc": "2.0", "id": format!("o-{}", self.next), "method": "older", "params": params}));
                }
            }
        }
    }

    /// Peeks on `ids` (newest first) ahead of the others; the open room is never one.
    fn warm(&mut self, ids: Vec<String>) {
        for id in ids.into_iter().rev() {
            if self.room.as_ref().is_some_and(|r| r.0 == id) {
                continue;
            }
            let p = match self.peeks.iter().position(|p| p.id == id) {
                Some(i) => self.peeks.remove(i),
                None => Peek::new(id),
            };
            self.peeks.insert(0, p);
        }
        for mut p in self.peeks.drain(PEEKS.min(self.peeks.len())..) {
            p.link.close();
        }
    }

    /// The warm rooms' frames: their state and events kept, each change handed to the UI's cache.
    fn tick_peeks(&mut self) {
        // a warm room's connect (~1 s: DNS, TLS, the upgrade) waits while the open room has no state yet: it ran
        // before that state was read, on this one thread. At most PEEK_HOLD: a room whose state never comes (its
        // socket refused, its state unreadable) doesn't keep the warm rooms cold.
        let loading = self.room.is_some() && self.wire.is_none() && self.opened.elapsed() < PEEK_HOLD;
        let connect = self.online != Some(false) && !loading && !self.expired;
        for p in &mut self.peeks {
            if connect {
                let _ = p.link.ensure(&mut self.person);
            }
            if let (true, Some(w)) = (p.read(), &p.wire) {
                (self.on)(Out::Room(w.room(&p.id, &p.complete, p.link.sock.is_some(), "main")));
            }
        }
        // the home's open item: connects even while the open room loads (it is what the person looks at)
        if let Some((p, thread)) = self.work.as_mut() {
            if self.online != Some(false) && !self.expired {
                let _ = p.link.ensure(&mut self.person);
            }
            if let (true, Some(w)) = (p.read(), &p.wire) {
                (self.on)(Out::Work(w.room(&p.id, &p.complete, p.link.sock.is_some(), thread)));
            }
        }
    }

    fn emit_room(&self) {
        if let (Some(w), Some((id, l))) = (&self.wire, &self.room) {
            (self.on)(Out::Room(w.room(id, &self.complete, l.sock.is_some(), &self.thread)));
        }
    }

    /// The session's state, before anything connects: expired (stop, tell the UI), or a new login (connect again now),
    /// and the token renewed ahead of its end.
    fn session(&mut self) {
        let logins = self.person.logins();
        if logins != self.logins {
            self.logins = logins;
            // sockets still open were upgraded with the old session (maybe another account): open them all again now
            for l in self.room.iter_mut().map(|r| &mut r.1).chain([&mut self.me]).chain(self.peeks.iter_mut().map(|p| &mut p.link)).chain(self.work.iter_mut().map(|w| &mut w.0.link)) {
                l.close();
                l.retry_now();
            }
            self.me_due = Some(Instant::now());
        }
        if !self.expired && self.online != Some(false) && Instant::now() >= self.renew_at {
            self.renew_at = Instant::now() + RENEW_EVERY;
            if let Err(e) = self.person.token() {
                if !crate::person::is_expired(&e) {
                    eprintln!("person: {e:#}"); // offline or a server error: the next check tries again
                }
            }
        }
        let expired = self.person.expired();
        if expired != self.expired {
            self.expired = expired;
            (self.on)(Out::Expired(expired));
        }
    }

    fn tick(&mut self) {
        self.session();
        let mut idle = true;
        // the room
        let mut changed = false;
        if let Some((id, link)) = self.room.as_mut() {
            let was = link.sock.is_some();
            let t = Instant::now();
            // an expired session connects nothing until a new login
            let failed = if self.expired { None } else { link.ensure(&mut self.person) };
            if let Some(e) = failed.filter(|_| self.online != Some(false)) {
                (self.on)(Out::Error(e)); // offline, the foot says so: no error on top
            }
            trace(Some(t), || format!("room {id}: connect"));
            idle &= link.sock.is_none();
            let t = Instant::now();
            let frames = link.read();
            trace(Some(t), || format!("room {id}: read {} frames", frames.len()));
            for v in frames {
                let (Some(t), None) = (v["method"].as_str(), v.get("id")) else {
                    if let Some(e) = v["error"]["message"].as_str() {
                        (self.on)(Out::Error(format!("sala: {e}")));
                    } else if let Some(method) = v["id"].as_str().and_then(|i| i.strip_prefix("c-")).and_then(|i| i.split_once('-')).map(|x| x.1) {
                        (self.on)(Out::Done(method.into()));
                    }
                    continue;
                };
                let p = &v["params"];
                if t == "state" {
                    let at = Instant::now();
                    let parsed = serde_json::from_value::<Wire>(p.clone());
                    trace(None, || format!("room {id}: state ({} messages) into Wire in {:.0} ms", p["messages"].as_array().map_or(0, Vec::len), at.elapsed().as_secs_f64() * 1000.0));
                    match parsed {
                        Ok(w) => {
                            if self.thread != "main" {
                                link.send(json!({"jsonrpc": "2.0", "method": "thread.open", "params": {"thread": self.thread}}));
                                if !w.docs.contains_key(&self.thread) {
                                    link.send(json!({"jsonrpc": "2.0", "method": "doc.get", "params": {"epic": self.thread}}));
                                }
                            }
                            self.complete = w.full.iter().cloned().collect();
                            self.asked.clear();
                            self.wire = Some(w);
                            changed = true;
                        }
                        Err(e) => (self.on)(Out::Error(format!("estado da sala ilegível: {e}"))),
                    }
                } else if let Some(w) = self.wire.as_mut() {
                    if t == "older" {
                        let thread = p["thread"].as_str().unwrap_or("main").to_string();
                        self.asked.retain(|(th, _)| th != &thread);
                    }
                    if t == "doc" && p["stale"].as_bool() == Some(true) {
                        link.send(json!({"jsonrpc": "2.0", "method": "doc.get", "params": {"epic": p["epic"]}}));
                    }
                    changed |= w.apply(t, p, &mut self.complete);
                }
            }
            changed |= was != link.sock.is_some() && self.wire.is_some();
            if let Some(w) = &self.wire {
                let newest = w.messages.iter().map(|m| m.id).max().unwrap_or(0);
                let s = self.seen.entry(id.clone()).or_default();
                *s = (*s).max(newest);
            }
        }
        if changed {
            let t = Instant::now();
            self.emit_room();
            trace(Some(t), || "emit the room to the UI".into());
        }
        // the person's channel: a `me` notice means /api/me changed (rooms, unread); refetch at most every 300 ms
        let fresh = self.me.sock.is_none();
        let t = Instant::now();
        if let Some(e) = if self.expired { None } else { self.me.ensure(&mut self.person) } {
            eprintln!("{e}");
        }
        trace(Some(t), || "/ws-me: connect".into());
        if fresh && self.me.sock.is_some() {
            self.me_due = Some(Instant::now()); // pokes may have been missed while it was down
        }
        idle &= self.me.sock.is_none();
        for v in self.me.read() {
            if v["method"] == "presence" {
                let (people, all) = presence(&v["params"]);
                (self.on)(Out::Presence { people, all });
            }
            if v["method"] == "agents" {
                (self.on)(Out::Agents(v["params"]["book"].as_str().unwrap_or("*").to_string()));
            }
            if v["method"] == "me" && self.me_due.is_none() {
                self.me_due = Some(Instant::now() + Duration::from_millis(300));
            }
            if v["method"] == "alert" {
                let book = v["params"]["book"].as_str().unwrap_or("").to_string();
                let title = self.books.iter().find(|b| b["id"] == book.as_str()).and_then(|b| b["title"].as_str()).unwrap_or("").to_string();
                (self.on)(Out::Alert { book, title });
                self.me_due = Some(Instant::now()); // its wait (an ask), if any, is in /api/me now: the banner's words
            }
        }
        let online = if self.me.sock.is_some() { Some(true) } else if self.me.fails > 0 { Some(false) } else { self.online };
        if online != self.online {
            self.online = online;
            (self.on)(Out::Online(online == Some(true)));
        }
        let t = Instant::now();
        self.tick_peeks();
        trace(Some(t), || format!("warm rooms ({})", self.peeks.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join(", ")));
        // offline: no /api/me (the channel coming back asks for it)
        if self.online != Some(false) && !self.expired && self.me_due.is_some_and(|t| Instant::now() >= t) {
            self.me_due = None;
            let t = Instant::now();
            let got = self.person.get("/api/me");
            trace(Some(t), || "GET /api/me".into());
            match got {
                Ok(me) => {
                    crate::avatar::learn_me(&me);
                    if let Some(e) = me["email"].as_str() {
                        (self.on)(Out::Me(e.to_string()));
                    }
                    if let Some(n) = me["name"].as_str().filter(|n| !n.is_empty()) {
                        (self.on)(Out::Name(n.to_string()));
                    }
                    self.books = me["books"].as_array().cloned().unwrap_or_default();
                    self.waits = me["waits"].as_array().cloned().unwrap_or_default();
                    (self.on)(Out::Waiting(self.waits.iter().filter_map(|w| serde_json::from_value(w.clone()).ok()).collect()));
                    (self.on)(Out::Folders(me["folders"].as_array().map(|l| l.iter().filter_map(|f| serde_json::from_value(f.clone()).ok()).collect()).unwrap_or_default()));
                    (self.on)(Out::Rooms(rooms(&self.books, &self.seen, &self.waits)));
                    (self.on)(Out::Contacts(contacts(&me)));
                    let (own, own_ref, talked) = dms(&me, &self.seen, &self.waits);
                    (self.on)(Out::Dms { own, own_ref, talked });
                    self.me_raw = me;
                    // what you see changed: the open home's Inbox too (the same trigger), not more often than INBOX_GAP
                    if self.home && self.inbox_due.is_none() {
                        self.inbox_due = Some(self.inbox_at.map_or_else(Instant::now, |at| (at + INBOX_GAP).max(Instant::now())));
                    }
                }
                Err(e) => {
                    self.me_due = Some(Instant::now() + Duration::from_secs(30));
                    // an expired session is the composer's bar (next tick), not an error over it
                    if !crate::person::is_expired(&e) {
                        (self.on)(Out::Error(format!("/api/me: {e:#}")));
                    }
                }
            }
        }
        // the home's Inbox (after /api/me above, when both are due: its names)
        if self.home && self.online != Some(false) && !self.expired && self.inbox_due.is_some_and(|t| Instant::now() >= t) {
            (self.inbox_due, self.inbox_at) = (None, Some(Instant::now()));
            let t = Instant::now();
            let r = self.person.get("/api/inbox").and_then(|v| crate::inbox::parse(v, &self.me_raw));
            trace(Some(t), || "GET /api/inbox".into());
            (self.on)(Out::HomeInbox(r.map_err(|e| format!("/api/inbox: {e:#}"))));
        }
        if idle {
            std::thread::sleep(Duration::from_millis(50)); // nothing connected: don't spin while waiting to retry
        }
    }
}

/// `/ws-me` `presence` params as the server sends them (decocms/chat shared/person.ts PersonEventSchemas.presence:
/// `people: [{email: string, online: boolean}]`, `all?: 1`; src/person.ts encodeCall puts them in `params`). Emails
/// lowercased (the DM rows compare them so); an entry off the schema is skipped, not read as offline.
pub fn presence(params: &Value) -> (Vec<(String, bool)>, bool) {
    let people = params["people"]
        .as_array()
        .map(|l| l.iter().filter_map(|p| Some((p["email"].as_str()?.to_lowercase(), p["online"].as_bool()?))).collect())
        .unwrap_or_default();
    (people, params["all"] == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presence_reads_the_servers_frames() {
        // the first frame of a socket (src/person.ts appOpened) and a change (applyPresence)
        let first: Value = serde_json::from_str(r#"{"jsonrpc":"2.0","method":"presence","params":{"people":[{"email":"Bia@Example.test","online":true},{"email":"caio@x.test","online":false}],"all":1}}"#).unwrap();
        assert_eq!(presence(&first["params"]), (vec![("bia@example.test".into(), true), ("caio@x.test".into(), false)], true));
        let change: Value = serde_json::from_str(r#"{"jsonrpc":"2.0","method":"presence","params":{"people":[{"email":"bia@example.test","online":false}]}}"#).unwrap();
        assert_eq!(presence(&change["params"]), (vec![("bia@example.test".into(), false)], false));
        assert_eq!(presence(&json!({"people": [{"email": "x@y.z"}, {"online": true}]})), (vec![], false));
    }

    fn wire() -> Wire {
        serde_json::from_value(json!({
            "me": "ana@x.test", "book": {"title": "Sala"}, "names": {"ana@x.test": "Ana"},
            "messages": [
                {"id": 1, "thread": "main", "author": "ana@x.test", "ts": 1700000000000.0, "text": "oi"},
                {"id": 3, "thread": "e1", "author": "ana@x.test", "ts": 1700000001000.0, "text": "feito", "kind": "agent", "via": "claude-2", "tag": "done", "reply_to": 1}
            ],
            "origins": [{"id": 1, "thread": "main", "author": "ana@x.test", "ts": 1700000000000.0, "text": "oi"}],
            "epics": [{"id": "e1", "title": "Épico", "tasks": [{"id": "t1", "title": "a", "done": true, "status": "done", "owner": "ana@x.test"}], "from_msg": 1}],
            "online": ["ana@x.test"], "full": ["e1"]
        }))
        .unwrap()
    }

    #[test]
    fn state_maps_to_read_room_shape() {
        let w = wire();
        let r = w.room("r1", &w.full.iter().cloned().collect(), true, "main");
        assert_eq!(r.title, "Sala");
        assert_eq!(r.messages.len(), 2);
        assert!(r.live.as_ref().unwrap().origins.is_empty(), "an origin that is also in the page is not repeated");
        assert_eq!(r.messages[0].from, "Ana <ana@x.test>");
        let a = &r.messages[1];
        assert!(a.by_agent && a.via.as_deref() == Some("claude-2") && a.tag.as_deref() == Some("done"));
        assert_eq!(a.epic_id.as_deref(), Some("e1"));
        assert_eq!(a.reply_quote.as_ref().unwrap()["text"], "oi");
        assert_eq!(r.epics[0].from_message_id, Some(1));
        assert_eq!(r.epics[0].tasks[0].owner.as_deref(), Some("Ana <ana@x.test>"));
        assert!(r.live.as_ref().unwrap().complete.contains("e1"));
    }

    #[test]
    fn events_patch_the_room() {
        let mut w = wire();
        let mut done = HashSet::new();
        let m = json!({"m": {"id": 4, "thread": "e1", "author": "bia@x.test", "ts": 1700000002000.0, "text": "nova"}});
        assert!(w.apply("msg", &m, &mut done));
        assert!(!w.apply("msg", &m, &mut done), "same id twice");
        assert_eq!(w.unread, ["e1"], "someone else's line makes its thread unread");
        w.apply("msg", &json!({"m": {"id": 5, "thread": "main", "author": "ana@x.test", "ts": 1.0, "text": "minha"}}), &mut done);
        assert_eq!(w.unread, ["e1"], "your own words don't");
        w.apply("msgEdit", &json!({"id": 5, "text": "", "deleted": 9}), &mut done);
        w.apply("msgEdit", &json!({"id": 4, "text": "nova!", "edited": 8}), &mut done);
        let r = w.room("r1", &done, true, "main");
        assert!(r.messages.iter().any(|m| m.id == 5 && m.deleted && m.text.is_empty()));
        assert!(r.messages.iter().any(|m| m.id == 4 && m.edited && m.text == "nova!"));
        w.apply("reactions", &json!({"id": 4, "reactions": {"👍": ["ana@x.test"]}}), &mut done);
        assert!(w.messages.iter().find(|m| m.id == 4).unwrap().reactions.is_some());
        w.apply("ackRows", &json!({"acks": [{"msg_id": 4, "agent": "a1", "email": "ana@x.test", "who": "claude-2", "status": "doing", "ts": 1}]}), &mut done);
        w.apply("ackRows", &json!({"acks": [{"msg_id": 4, "agent": "a1", "email": "ana@x.test", "who": "claude-2", "status": "done", "ts": 2}]}), &mut done);
        assert_eq!(w.acks.len(), 1);
        assert_eq!(w.acks[0].status, "done");
        w.apply("older", &json!({"thread": "main", "more": false, "messages": [{"id": 0, "thread": "main", "author": "ana@x.test", "ts": 1.0, "text": "antiga"}]}), &mut done);
        assert_eq!(w.messages[0].id, 0);
        assert!(done.contains("main"));
        w.apply("epicsPatch", &json!({"changed": [{"id": "e2", "title": "Novo", "tasks": []}], "order": ["e2", "e1"]}), &mut done);
        assert_eq!(w.epics.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["e2", "e1"]);
    }

    #[test]
    fn unread_as_the_web() {
        let books = vec![
            json!({"id": "a", "title": "A", "position": 1, "last_human_id": 9, "last_agent_id": 3, "read_id": 4}),
            json!({"id": "b", "title": "B", "position": 0, "last_human_id": 2, "last_agent_id": 7, "read_id": 2}),
            json!({"id": "c", "title": "C", "position": 2, "last_human_id": 5, "last_agent_id": 5, "read_id": 5}),
            json!({"id": "d", "title": "DM", "dm": 1, "last_human_id": 5, "read_id": 0}),
        ];
        let waits = vec![json!({"book_id": "a", "ref": "m12"}), json!({"book_id": "a", "ref": "t3"}), json!({"book_id": "a", "ref": "m13"})];
        let r = rooms(&books, &HashMap::from([("c".to_string(), 9)]), &waits);
        assert_eq!(r.iter().map(|r| r.room_id.as_str()).collect::<Vec<_>>(), ["b", "a", "c"]);
        assert_eq!((r[0].unread.as_deref(), r[0].fresh), (Some("agent"), 0));
        assert_eq!((r[1].unread.as_deref(), r[1].fresh), (Some("human"), 5));
        assert_eq!(r[2].unread, None);
        assert_eq!((r[1].waits, r[0].waits), (2, 0), "a room's number counts its asks (m…), not its tasks in review");
    }

    #[test]
    fn contacts_are_people_then_friends_as_the_web() {
        let me = json!({
            "email": "ana@x.test",
            "people": [{"email": "bia@x.test", "name": "Bia"}, {"email": "ana@x.test", "name": "Ana"}, {"email": "caio@x.test", "name": null}],
            "friends": [{"email": "bia@x.test", "name": "B"}, {"email": "dani@y.test", "name": "Dani"}]
        });
        let c = contacts(&me);
        let got: Vec<(&str, &str)> = c.iter().map(|(e, n)| (e.as_str(), n.as_str())).collect();
        assert_eq!(got, vec![("bia@x.test", "Bia"), ("caio@x.test", "caio@x.test"), ("dani@y.test", "Dani")]);
        assert!(contacts(&json!({})).is_empty(), "an older /api/me without them");
    }

    #[test]
    fn dms_as_the_web() {
        let me = json!({
            "email": "ana@x.test", "dm": "dself", "friends": [{"email": "bia@x.test", "name": "Bia Lima"}],
            "books": [
                {"id": "dself", "dm": 1, "members": "ana@x.test", "updated_at": 50},
                {"id": "dbia", "dm": 1, "members": "ana@x.test,bia@x.test", "updated_at": 10, "last_human_id": 3, "read_id": 1},
                {"id": "dcau", "dm": 1, "members": "cau@x.test,ana@x.test", "updated_at": 20},
                {"id": "room", "title": "Vendas", "members": "ana@x.test,bia@x.test", "updated_at": 99},
            ],
        });
        let (own, own_ref, talked) = dms(&me, &HashMap::new(), &[]);
        assert_eq!(own, "dself");
        assert_eq!(own_ref.map(|r| r.last_activity), Some("50".into()), "your own DM's row has its time");
        let rows: Vec<_> = talked.iter().map(|(r, e)| (r.room_id.as_str(), r.title.as_str(), e.as_str())).collect();
        assert_eq!(rows, [("dcau", "cau@x.test", "cau@x.test"), ("dbia", "Bia Lima", "bia@x.test")], "newest first, named, no rooms, not yours");
        assert_eq!(talked[1].0.unread.as_deref(), Some("human"));
    }
}
