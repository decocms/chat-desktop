//! Live rooms as the person, like the web app (decocms/chat web/features/ws-me-dataflow): the person's one socket,
//! `/realtime` (content-free room notices, the open rooms' live events, and "something you see changed": refetch
//! `/api/me` for the rail, and `/api/inbox` while the home is open), and the content API (`POST /api/rpc`): the open
//! room read with `room.get`, kept "here" with `room.here` every 30 s, its changed messages read with
//! `messages.getMany`, every command sent with `room.command`. Protocol: docs/realtime.md.
//! One thread polls the socket with a short read timeout and does the reads (in order: a read that started later lands
//! later); commands, composer sends and heartbeats go one after the other, each on a thread of its own. The room state
//! is kept in the server's `state` shape and handed to the UI as the same `api::Room` that read_room fills, plus
//! `Room::live` (receipts, acks, presence, paging).

use crate::api::{Epic, Message, Prod, Room, RoomRef, Task};
use crate::person::{Person, Socket};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};
use tungstenite::Message as Frame;

const READ_WAIT: Duration = Duration::from_millis(30);
const BACKOFF_MAX: Duration = Duration::from_secs(30);
const PING_EVERY: Duration = Duration::from_secs(25);
/// How often the person's access token is looked at; person.rs renews it when it has less than 5 minutes left.
const RENEW_EVERY: Duration = Duration::from_secs(60);
/// `room.here`'s heartbeat (the web's HERE_EVERY_MS): the room counts this app as here for 75 s after each.
const HERE_EVERY: Duration = Duration::from_secs(30);
/// A lasting change with no live event before it (`room` notice, kind `state`) reads the room again once for a burst.
const REREAD_AFTER: Duration = Duration::from_millis(500);
/// Warm rooms: the rooms you left last (and, at launch, the switcher's most recent), kept fresh as the web Home Inbox's
/// look (`room.here` with `peek`: the room's live events come, but looking is not reading and not being online), so
/// the next switch draws them at once.
pub const PEEKS: usize = 3;
/// How long warm rooms wait to be read while the room just opened has no state yet.
const PEEK_HOLD: Duration = Duration::from_secs(3);
/// The home's Inbox (`/api/inbox`, a fan-out over your 30 newest rooms): read again on a `me` change at most this
/// often while the home is open.
const INBOX_GAP: Duration = Duration::from_secs(3);
/// /api/me failing this long (and the socket not down: that is the foot's "Offline") says so under the composer.
pub const UNREACHABLE_AFTER: Duration = Duration::from_secs(30);

/// A background read's failures (/api/me): when to try again (1 s doubling to BACKOFF_MAX) and whether to say so.
#[derive(Default)]
pub struct Retry {
    fails: u32,
    since: Option<Instant>,
    shown: bool,
}

impl Retry {
    /// A failure at `now`: when to try next, and Some(true) the first time it has failed for UNREACHABLE_AFTER.
    pub fn fail(&mut self, now: Instant) -> (Instant, Option<bool>) {
        let since = *self.since.get_or_insert(now);
        let wait = Duration::from_secs(1u64 << self.fails.min(5)).min(BACKOFF_MAX);
        self.fails += 1;
        let show = !self.shown && now.duration_since(since) >= UNREACHABLE_AFTER;
        self.shown |= show;
        (now + wait, show.then_some(true))
    }

    /// A success: Some(false) when the failure was shown (take it away).
    pub fn ok(&mut self) -> Option<bool> {
        let shown = self.shown;
        *self = Self::default();
        shown.then_some(false)
    }
}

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

/// Numbers each `history` answer, so a dialog opened after one shows only a newer one (live.rs `history`).
static HISTORY_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The last `history` answer's number: a dialog opened now waits for one above it.
pub fn history_seq() -> u64 {
    HISTORY_SEQ.load(std::sync::atomic::Ordering::Relaxed)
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
    /// email → users.uid (the room's `uids`): whom a mention link (`/u/<uid>`) names.
    pub uids: HashMap<String, String>,
    /// email → users.handle (the room's `handles`): an agent's full form, `@<handle>-<agent>`.
    pub handles: HashMap<String, String>,
    /// Threads whose every message is here (state `full`, or an `older` page that said no more).
    pub complete: HashSet<String>,
    /// Threads with a message you have not seen (state `unread`, then new lines): the sidebar's bold rows.
    pub unread: HashSet<String>,
    /// Open threads whose notifications you dismissed (state `dismissedThreads`, then `threadFollow`): out of "Pra
    /// você", never unread, until you write there or are mentioned (the server takes them off the list).
    pub dismissed: HashSet<String>,
    /// Each thread's message count (state `counts`), loaded or not.
    pub counts: HashMap<String, u64>,
    /// The newest message `counts` knows (state `countsAt`). None: the room sent no counts.
    pub counts_at: Option<i64>,
    /// Why each open thread is for you from all its messages (state `forYou`: "wrote", "mentioned", "agent").
    pub for_you: HashMap<String, Vec<String>>,
    /// The thread the socket was told you look at (`thread.open`).
    pub thread: String,
    /// Messages kept apart from the threads' pages (state `origins`): where epics came from, for their origin card.
    pub origins: Vec<Message>,
    /// The room is live: read from the server, and `/realtime` is up (false while it reconnects).
    pub connected: bool,
    /// The room's thread list came from the socket (not a cache): drafts of the threads not in it are orphans.
    pub threads_known: bool,
    /// Bumped by every `room.get` read (a reconnect, a resync): older pages asked before it are asked again.
    pub state_no: u32,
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
    /// Messages' earlier versions the room owner asked for (`msg.history` → `history`), by message id: the answer's
    /// number (`history_seq`) and [{kind ("edit" | "delete"), text, files (names), by, ts}], oldest first.
    pub history: HashMap<i64, (u64, Vec<Value>)>,
    /// People's "Convidados" (web people/model.ts `invited`): members never signed in or still pending, then invites
    /// waiting for a yes, then the ones who said no. `declined` marks the last.
    pub invited: Vec<String>,
    pub declined: Vec<String>,
    /// People's "Pedindo pra entrar": access requests ({email, name, ts}).
    pub requests: Vec<Value>,
    /// The room's newest files, newest first ({id, name, …}: the state's newest 12 and pinned ones, then each
    /// `fileAdd`): a re-uploaded app shows here under a new id (main.rs `reload_changed_apps`).
    pub files: Vec<Value>,
    /// How many files the room has (state `filesN`), and whether `files` is all of them (`files.get` answered).
    pub files_n: Option<usize>,
    pub files_all: bool,
    /// Your "Aprovar sempre" rules in this room ({tool, host?, hits?, last_at?}; state and event `approveRules`, sent to
    /// you alone). None: a server without them.
    pub approve_rules: Option<Vec<Value>>,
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
    /// Which room state this is for the open room (a reconnect's state is a new one): the UI's "older page asked"
    /// marks are for one state, as the worker's `asked`.
    #[serde(skip)]
    state_no: u32,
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
    /// The thread list came from the room (a state with `epics`, an `epics` frame): drafts of threads not in it are
    /// orphans only then.
    #[serde(skip)]
    epics_live: bool,
    #[serde(default)]
    doc: String,
    #[serde(default)]
    docs: HashMap<String, String>,
    #[serde(default)]
    online: Vec<String>,
    #[serde(default)]
    names: HashMap<String, String>,
    /// email → @handle (users.handle): what a mention shows.
    #[serde(default)]
    handles: HashMap<String, String>,
    /// email → users.uid: whom a mention link names.
    #[serde(default)]
    uids: HashMap<String, String>,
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
    files: Vec<Value>,
    #[serde(default, rename = "filesN")]
    files_n: Option<f64>,
    #[serde(skip)]
    files_all: bool,
    #[serde(default)]
    decisions: Vec<Value>,
    #[serde(default)]
    reminders: Vec<Value>,
    #[serde(skip)]
    doc_versions: Option<Value>,
    #[serde(skip)]
    doc_version: Option<Value>,
    #[serde(skip)]
    history: HashMap<i64, (u64, Vec<Value>)>,
    #[serde(default)]
    full: Vec<String>,
    /// Each thread's message count (state `counts`): an inbox row with none loaded says "N respostas".
    #[serde(default)]
    counts: HashMap<String, f64>,
    #[serde(default, rename = "countsAt")]
    counts_at: Option<f64>,
    #[serde(default)]
    unread: Vec<String>,
    #[serde(default, rename = "dismissedThreads")]
    dismissed: Vec<String>,
    /// state `forYou` (Book.forYouThreads): the open threads that are for you from all their messages, with why
    /// ("wrote", "mentioned", "agent"); the room open sends only the newest few messages of a thread not open.
    /// Read leniently: a reason that is not a string is left out, a malformed list leaves `forYou` empty, never the
    /// whole state.
    #[serde(default, rename = "forYou", deserialize_with = "for_you_reasons")]
    for_you: HashMap<String, Vec<String>>,
    #[serde(default)]
    polls: HashMap<String, Value>,
    #[serde(default, rename = "approveRules")]
    approve_rules: Option<Vec<Value>>,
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
    /// Who the server read in its text ({people: [{email}], …}).
    #[serde(default)]
    refs: Option<Value>,
    #[serde(default)]
    agent_name: Option<String>,
    #[serde(default)]
    agent_kind: Option<String>,
    /// The agent's seat (`a_…`); a webhook's picture is under it (`hook-avatar/<agent_id>`).
    #[serde(default)]
    agent_id: Option<String>,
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
    #[serde(default)]
    client_id: Option<String>,
    #[serde(default)]
    sent_via: Option<String>,
    /// Your answer to a question of your Claude (shared/room.ts), also when that question is not loaded.
    #[serde(default)]
    answers_ask: Option<bool>,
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
    /// When its thread last spoke (ms).
    #[serde(default)]
    last: Option<f64>,
    #[serde(default)]
    prod: Option<Prod>,
    /// Who may delete it (shared/threadKill.ts `wireKillers`): absent when only its owner may.
    #[serde(default)]
    can_kill: Option<Vec<String>>,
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

/// state `forYou` as `{thread: [reason]}`, its string reasons only; anything else (null, a wrong shape) is empty.
fn for_you_reasons<'de, D: serde::Deserializer<'de>>(d: D) -> Result<HashMap<String, Vec<String>>, D::Error> {
    let v = Value::deserialize(d)?;
    let Some(threads) = v.as_object() else { return Ok(HashMap::new()) };
    Ok(threads
        .iter()
        .map(|(t, why)| (t.clone(), why.as_array().into_iter().flatten().filter_map(|r| r.as_str().map(String::from)).collect()))
        .collect())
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

    /// A quoted line's `from`: a bot's (webhook, channel) by its own name, as its row shows it, not its email.
    fn quote_from(&self, q: &WMsg) -> String {
        match q.agent_kind.as_deref() {
            Some("webhook" | "channel") => crate::api::bot_from(q.agent_name.as_deref().filter(|n| !n.is_empty()).or(q.via.as_deref()), &q.author),
            _ => self.who(&q.author),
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
            reply_quote: m.reply_to.and_then(|r| by_id.get(&r)).map(|q| self.quote(q)),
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
            client_id: m.client_id.clone(),
            sent_via: m.sent_via.clone(),
            // the name line shows the agent's own @name, so the model goes after "via" (the web's Message.svelte)
            agent_model: (m.kind.as_deref() == Some("agent") && m.agent_name.as_deref().is_some_and(|n| !n.is_empty()))
                .then(|| m.via.clone())
                .flatten(),
            bot: crate::api::Bot::of(m.agent_kind.as_deref(), m.agent_id.as_deref(), &m.author),
            mentions: m.refs.as_ref().and_then(|r| r["people"].as_array()).map(|l| l.iter().filter_map(|p| p["email"].as_str().map(String::from)).collect()),
        }
    }

    /// What a reply to `q` quotes (rows::Quote).
    fn quote(&self, q: &WMsg) -> Value {
        let plain = WMsg { card: None, choices: None, reply_to: None, ..q.clone() };
        crate::rows::quote_of(&self.message(&plain, &HashMap::new()), &self.quote_from(q))
    }

    fn room(&self, id: &str, complete: &HashSet<String>, connected: bool, thread: &str) -> Room {
        let by_id: HashMap<i64, &WMsg> = self.messages.iter().chain(self.origins.iter()).map(|m| (m.id, m)).collect();
        // the photos' versions (`/api/avatar/<email>?v=`): every face drawn from here on uses them
        crate::avatar::learn(self.avatars.iter().map(|(k, v)| (k.as_str(), *v as u64)));
        // your answer to a question of your Claude that is not loaded: its line would say it, so it is no message (web
        // composer/asks.ts askAnswer)
        let orphan = |m: &WMsg| m.answers_ask == Some(true) && m.kind.is_none() && m.author == self.me && m.reply_to.is_some_and(|r| !by_id.contains_key(&r));
        let shown = |m: &&WMsg| !orphan(m) && (!m.text.is_empty() || m.files.as_ref().is_some_and(|f| !f.is_empty()) || m.card.is_some() || m.deleted.is_some() || m.poll.is_some());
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
                    last: e.last,
                    done: e.done.unwrap_or(false),
                    prod: e.prod.clone(),
                    can_kill: e.can_kill.clone(),
                })
                .collect(),
            messages: self.messages.iter().filter(shown).map(|m| self.message(m, &by_id)).collect(),
            pins: self.pins.clone(),
            you_are: None,
            // read_room's shape, "email @handle": the person's own handle (the room's `handles`), else as the web's
            // mentionPicks makes it (first name, else local part)
            members: self
                .members
                .iter()
                .map(|e| {
                    if let Some(h) = self.handles.get(e).filter(|h| !h.is_empty()) {
                        return format!("{e} @{h}");
                    }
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
                uids: self.uids.clone(),
                handles: self.handles.clone(),
                complete: complete.clone(),
                unread: self.unread.iter().filter(|t| *t != thread).cloned().collect(),
                dismissed: self.dismissed.iter().cloned().collect(),
                thread: thread.to_string(),
                counts: self.counts.iter().map(|(k, v)| (k.clone(), *v as u64)).collect(),
                counts_at: self.counts_at.map(|n| n as i64).or((!self.counts.is_empty()).then_some(0)),
                for_you: self.for_you.clone(),
                origins: self.origins.iter().filter(|o| !self.messages.iter().any(|m| m.id == o.id)).map(|m| self.message(m, &by_id)).collect(),
                connected,
                threads_known: self.epics_live,
                state_no: self.state_no,
                polls: self.polls.clone(),
                members: self.members.clone(),
                owner: self.book.owner.clone(),
                decisions: self.decisions.clone(),
                reminders: self.reminders.clone(),
                doc_versions: self.doc_versions.clone(),
                doc_version: self.doc_version.clone(),
                history: self.history.clone(),
                invited: {
                    let out = |e: &String| self.pending.contains(e) || self.declined.contains(e);
                    let mut v: Vec<String> = self.members.iter().filter(|e| out(e)).cloned().collect();
                    v.extend(self.invited.iter().filter(|e| !self.members.contains(e)).cloned());
                    v
                },
                declined: self.declined.iter().filter(|e| !self.pending.contains(e)).cloned().collect(),
                requests: self.requests.clone(),
                files: self.files.clone(),
                files_n: self.files_n.map(|n| n as usize),
                files_all: self.files_all,
                approve_rules: self.approve_rules.clone(),
            }),
        }
    }

    /// A new line makes its thread unread (the web's countsAsUnread): not your own words, not a quiet line, not a
    /// reminder for someone else, not in a thread whose notifications you dismissed.
    fn count_unread(&mut self, m: &WMsg) {
        let mine = m.author == self.me && m.kind.is_none();
        let counts = !mine && m.quiet != Some(true) && m.for_who.as_deref().is_none_or(|w| w == self.me);
        if counts && !self.dismissed.contains(&m.thread) && !self.unread.contains(&m.thread) {
            self.unread.push(m.thread.clone());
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
                    self.count_unread(&m);
                    self.messages.push(m);
                }
                _ => return false,
            },
            // your follow of a thread changed (Dispensar notificações, or a mention that brings it back): reduce.ts
            "threadFollow" => {
                self.dismissed = get(&p["dismissed"]).unwrap_or_default();
                self.unread.retain(|t| !self.dismissed.contains(t));
                if let Some(t) = p["unread"].as_str().filter(|t| !self.unread.iter().any(|u| u == t)) {
                    self.unread.push(t.into());
                }
            }
            "msgEdit" => msg(self, id).for_each(|m| match p["deleted"].as_f64() {
                Some(d) => (m.text, m.deleted, m.files, m.card, m.choices) = (String::new(), Some(d), None, None, None),
                None => (m.text, m.edited) = (p["text"].as_str().unwrap_or("").into(), p["edited"].as_f64().or(Some(1.0))),
            }),
            "moved" => msg(self, id).for_each(|m| m.thread = p["thread"].as_str().unwrap_or("main").into()),
            "msgCard" => msg(self, id).for_each(|m| m.card = p["card"].as_str().map(Into::into)),
            "closed" => msg(self, id).for_each(|m| m.choices = p["choices"].as_str().map(Into::into)),
            "delta" => msg(self, id).for_each(|m| m.text = p["text"].as_str().unwrap_or("").into()),
            "reactions" => msg(self, id).for_each(|m| m.reactions = p["reactions"].as_object().cloned()),
            "epics" => (self.epics, self.epics_live) = (get(&p["epics"]).unwrap_or_default(), true),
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
                if let Some(h) = get(&p["handles"]) {
                    self.handles = h;
                }
                if let Some(u) = get(&p["uids"]) {
                    self.uids = u;
                }
                self.pending = get(&p["pending"]).unwrap_or_default();
                self.invited = get(&p["invited"]).unwrap_or_default();
                self.declined = get(&p["declined"]).unwrap_or_default();
                if let Some(r) = get(&p["requests"]) {
                    self.requests = r;
                }
            }
            "requests" => self.requests = get(&p["requests"]).unwrap_or_default(),
            "approveRules" => self.approve_rules = get(&p["rules"]),
            "pins" => self.pins = get(&p["pins"]).unwrap_or_default(),
            // shared/replica/reduce.ts: one per id, and counted once
            "fileAdd" => {
                let n = self.files_n.unwrap_or(self.files.len() as f64);
                let before = self.files.len();
                self.files.retain(|f| f["id"] != p["file"]["id"]);
                self.files_n = Some(if self.files.len() == before { n + 1.0 } else { n });
                self.files.insert(0, p["file"].clone());
            }
            // files.get's answer: the whole list, newest first (Arquivos, the Apps pane)
            "files" => {
                self.files = get(&p["files"]).unwrap_or_default();
                (self.files_n, self.files_all) = (Some(self.files.len() as f64), true);
            }
            // files changed or gone (a deleted message's): a short list stays short
            "filesPatch" => {
                let mut changed: Vec<Value> = get(&p["changed"]).unwrap_or_default();
                let gone: Vec<Value> = get(&p["removed"]).unwrap_or_default();
                self.files.retain(|f| !gone.contains(&f["id"]) && !changed.iter().any(|c| c["id"] == f["id"]));
                self.files.append(&mut changed);
                self.files.sort_by(|a, b| b["ts"].as_f64().unwrap_or(0.0).total_cmp(&a["ts"].as_f64().unwrap_or(0.0)));
                self.files_n = p["filesN"].as_f64().or(self.files_n);
            }
            "decisions" => self.decisions = get(&p["decisions"]).unwrap_or_default(),
            "reminders" => self.reminders = get(&p["reminders"]).unwrap_or_default(),
            "docVersions" => self.doc_versions = Some(p.clone()),
            // an answer names its message: one without an id is dropped, never kept under a made-up one
            "history" => {
                if let Some(id) = p["id"].as_i64().or_else(|| p["id"].as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64)) {
                    let seq = HISTORY_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                    self.history.insert(id, (seq, p["versions"].as_array().cloned().unwrap_or_default()));
                }
            }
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

    /// A message read by id (`messages.getMany`) as it is now, whatever the notice said (shared/replica/sync.ts
    /// messageEvents): every field replaced, so notices that land out of order still end on the newest message. One
    /// not here is added only when it is new (`add`): an edit of a line older than the pages here would leave a gap.
    fn upsert(&mut self, m: WMsg, add: bool) -> bool {
        for o in self.origins.iter_mut().filter(|o| o.id == m.id) {
            *o = m.clone();
        }
        if let Some(have) = self.messages.iter_mut().find(|o| o.id == m.id) {
            *have = m;
            return true;
        }
        if !add {
            return false;
        }
        self.count_unread(&m);
        let at = self.messages.partition_point(|o| o.id < m.id);
        self.messages.insert(at, m);
        true
    }

    /// The room read again (a gap, a reconnect): the new state, plus what only this app had: older pages scrolled to,
    /// other threads' docs, the doc bar's versions.
    fn merged(mut self, old: Wire) -> Wire {
        let have: HashSet<i64> = self.messages.iter().map(|m| m.id).collect();
        self.messages.extend(old.messages.into_iter().filter(|m| !have.contains(&m.id)));
        self.messages.sort_by_key(|m| m.id);
        for (k, v) in old.docs {
            self.docs.entry(k).or_insert(v);
        }
        self.doc_versions = self.doc_versions.or(old.doc_versions);
        self.doc_version = self.doc_version.or(old.doc_version);
        for (k, v) in old.history {
            self.history.entry(k).or_insert(v);
        }
        self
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

/// A DM room id (web shared/dm.ts isDmId): "dm" + 20 hex; ordinary room ids are 12 hex, so they never start with
/// "dm". The web opens such an id as a DM (AppNavigation's DmNav, RoomScene noSidebar) whether or not your list has it
/// yet: a DM nobody wrote in stays out of /api/me's books until the first message (src/dm.ts).
pub fn is_dm_id(id: &str) -> bool {
    id.len() == 22 && id.starts_with("dm") && id[2..].bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn rooms(books: &[Value], seen: &HashMap<String, i64>, needs: &HashMap<String, u32>) -> Vec<RoomRef> {
    let n = |b: &Value, k: &str| b[k].as_f64().unwrap_or(0.0) as i64;
    // a DM is never a room (web home/model.ts `!room.dm`), its id saying so too if a row came without the flag
    // nor a group conversation (web roomsOnly `!room.group`): those are listed with the DMs (groups.rs)
    let mut list: Vec<&Value> = books
        .iter()
        .filter(|b| {
            let id = b["id"].as_str().unwrap_or_default();
            n(b, "dm") == 0 && b["dm"] != true && !is_dm_id(id) && !crate::chat_channel::is_id(id) && !crate::groups::is_group_row(b)
        })
        .collect();
    list.sort_by_key(|b| (b["position"].as_f64().map_or(i64::MAX, |p| p as i64), n(b, "created_at")));
    list.into_iter().map(|b| room_ref(b, seen, needs)).collect()
}

/// The home sidebar's DMs (web home/model.ts dmEntries): your own DM's id, then the ones you have talked in, newest
/// first, each titled with the other person's name, with their email.
fn dms(me: &Value, seen: &HashMap<String, i64>, needs: &HashMap<String, u32>) -> (String, Option<RoomRef>, Vec<(RoomRef, String)>) {
    let who = crate::inbox::Who::from_me(me);
    let books = me["books"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut talked: Vec<(RoomRef, String)> = books
        .iter()
        .filter_map(|b| {
            let id = b["id"].as_str()?;
            if crate::chat_channel::is_id(id) {
                let mut r = room_ref(b, seen, needs);
                r.title = crate::chat_channel::NAME.into();
                return Some((r, "ai".into()));
            }
            let email = who.dms.get(id)?;
            let mut r = room_ref(b, seen, needs);
            r.title = who.person_name(email);
            Some((r, email.clone()))
        })
        .collect();
    talked.sort_by_key(|(r, _)| std::cmp::Reverse(r.last_activity.parse::<i64>().unwrap_or(0)));
    // your own DM's row ("Você"): rooms() leaves every DM out, so it is built here
    let own = books.iter().find(|b| b["id"].as_str() == Some(who.dm.as_str())).map(|b| room_ref(b, seen, needs));
    (who.dm, own, talked)
}

/// Your group conversations (groups.rs), newest first, named as the DM list names people.
fn groups(me: &Value, seen: &HashMap<String, i64>, needs: &HashMap<String, u32>) -> Vec<crate::groups::Group> {
    let who = crate::inbox::Who::from_me(me);
    crate::groups::of_me(me, |b| room_ref(b, seen, needs), |e| who.person_name(e))
}

/// The DMs the rail shows under Home (web home/model.ts unreadDms, AppNavigation `freshDms`): the ones you talked in
/// (not "Você") with something you haven't read, not the one open (`current`), newest first as `dms` orders them. Each
/// one's number is its `new_messages` (the web's `count`: the id gap since you read it, at least 1).
pub fn unread_dms<'a>(talked: &'a [(RoomRef, String)], current: Option<&str>) -> Vec<&'a (RoomRef, String)> {
    talked.iter().filter(|(r, _)| r.unread.is_some() && Some(r.room_id.as_str()) != current).collect()
}

/// "Precisa de você" per room (web shared/needsYou.ts, waits/model.ts countsOf): the number on a rail tile and, summed,
/// on a closed folder. /api/me's `counts` ({room: {thread: n}}, never capped) when the server sends them; else, from an
/// older server, one per conversation unread for you: each thread with a `u<thread>` wait counts 1 (needsYouCounts).
/// Asks (m), tasks (t), your Claude (a, b) and threads (e) are "Pra fazer" in the Inbox, not this number.
pub fn needs_you(counts: &Value, waits: &[Value]) -> HashMap<String, u32> {
    if let Some(rooms) = counts.as_object() {
        return rooms
            .iter()
            .map(|(room, threads)| (room.clone(), threads.as_object().into_iter().flatten().filter_map(|(_, n)| n.as_u64()).sum::<u64>() as u32))
            .filter(|(_, n)| *n > 0)
            .collect();
    }
    let mut threads: HashSet<(&str, &str)> = HashSet::new();
    for w in waits {
        if let (Some(room), Some(r)) = (w["book_id"].as_str(), w["ref"].as_str())
            && r.starts_with('u')
        {
            threads.insert((room, w["thread"].as_str().unwrap_or("main")));
        }
    }
    let mut out: HashMap<String, u32> = HashMap::new();
    for (room, _) in threads {
        *out.entry(room.to_string()).or_default() += 1;
    }
    out
}

/// Room → thread → the conversations unread for you there (1 each, never capped).
pub type ThreadCounts = HashMap<String, HashMap<String, u32>>;

/// "Precisa de você" per thread (web waits/model.ts threadNeedsYou): /api/me's `counts` ({room: {thread: n}}) when the
/// server sends them; else, from an older server, 1 for each thread with a `u<thread>` wait. The room's number
/// (`needs_you`) is the sum of its threads', so a room's tile and its thread rows add up.
pub fn thread_counts(counts: &Value, waits: &[Value]) -> ThreadCounts {
    let mut out: ThreadCounts = HashMap::new();
    if let Some(rooms) = counts.as_object() {
        for (room, threads) in rooms {
            for (thread, n) in threads.as_object().into_iter().flatten() {
                if let Some(n) = n.as_u64().filter(|n| *n > 0) {
                    out.entry(room.clone()).or_default().insert(thread.clone(), n as u32);
                }
            }
        }
        return out;
    }
    for w in waits {
        if let (Some(room), Some(r)) = (w["book_id"].as_str(), w["ref"].as_str())
            && r.starts_with('u')
        {
            out.entry(room.to_string()).or_default().insert(w["thread"].as_str().unwrap_or("main").to_string(), 1);
        }
    }
    out
}

/// One /api/me book as a list row: its unread state, waits (`needs`, needs_you), busy_until and call.
fn room_ref(b: &Value, seen: &HashMap<String, i64>, needs: &HashMap<String, u32>) -> RoomRef {
    let n = |k: &str| b[k].as_f64().unwrap_or(0.0) as i64;
    let id = b["id"].as_str().unwrap_or("").to_string();
    let read = n("read_id").max(seen.get(&id).copied().unwrap_or(0));
    let (human, agent) = (n("last_human_id"), n("last_agent_id"));
    let unread = if human > read { Some("human") } else if agent > read { Some("agent") } else { None };
    RoomRef {
        title: b["title"].as_str().unwrap_or("").to_string(),
        last_activity: n("updated_at").to_string(),
        opened_at: b["opened_at"].as_f64().map(|t| t as i64),
        unread: unread.map(Into::into),
        fresh: if unread == Some("human") { (human.max(agent) - read).max(1) as u32 } else { 0 },
        new_messages: if unread.is_some() { (human.max(agent) - read).max(1) as u64 } else { 0 },
        icon: b["icon"].as_f64().filter(|v| *v > 0.0).map(|v| v as u64),
        waits: needs.get(&id).copied().unwrap_or(0),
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
        owner: b["owner"].as_str().unwrap_or("").to_string(),
        folder: b["folder"].as_str().unwrap_or("").to_string(),
        tint: b["tint"].as_str().filter(|t| crate::rail::TINTS.contains(t)).map(Into::into),
        favorite_at: b["favorite_at"].as_f64().filter(|t| *t > 0.0),
        group: crate::groups::is_group_row(b),
        room_id: id,
        hidden: None,
    }
}

#[cfg(test)]
#[test]
fn a_room_knows_when_you_opened_it() {
    let row = |b: Value| room_ref(&b, &HashMap::new(), &HashMap::new()).opened_at;
    assert_eq!(row(serde_json::json!({"id": "r1", "opened_at": 1797530512000i64})), Some(1797530512000));
    assert_eq!(row(serde_json::json!({"id": "r1", "opened_at": null})), None);
}

// ---- the transport: /realtime and POST /api/rpc ----

pub enum Out {
    Room(Room),
    Rooms(Vec<RoomRef>),
    /// /api/me's DMs, for the home sidebar (`dms`): your own DM's id, and the ones you have talked in.
    /// Also your group conversations (`groups`, listed with them) and how many of both you archived (`archived_dms`).
    Dms { own: String, own_ref: Option<RoomRef>, talked: Vec<(RoomRef, String)>, groups: Vec<crate::groups::Group>, archived: u32 },
    /// `/realtime` `presence` (src/person.ts): who of your contacts is online; `all` replaces what was known.
    Presence { people: Vec<(String, bool)>, all: bool },
    /// /api/me's `folders` (yours on the rail; none from a server before folders), sent just before its `Rooms`.
    Folders(Vec<crate::rail::Folder>),
    /// The person's email (/api/me), for when there is no CLI session to tell it.
    Me(String),
    /// The person's full name (/api/me): the sidebar foot's.
    Name(String),
    Error(String),
    /// A composer send (its client_id) left for the room: its HTTP call is in flight from now (outbox.rs `left`).
    Left(String),
    /// The room's answer to a composer send (`msg` with a client_id): ok, or the room's error ("offline": never left).
    Sent(String, Result<(), String>),
    /// The open room refused you (`room.get` FORBIDDEN: not a member, or no such room). Its reads go on (backoff to
    /// 30 s), so a room that lets you in later opens by itself, as the web's access page does.
    NoAccess(String),
    /// A command (`Live::send`) the room took: its room and method.
    Done(String, String),
    /// A command (`Live::send`) that didn't go: its room and why (the session over, a refusal, the network).
    Failed(String, String),
    /// The answer to one of thread_actions.rs METHODS, by its thread: `failed` says why it didn't go (None: it did).
    /// These never come as `Failed`: the app says it in the words of the web, not as a banner.
    Epic { room: String, method: String, id: String, failed: Option<crate::thread_actions::Failure> },
    /// `/realtime` `agents {book}`: that room's agents changed ("*" = all your rooms); People refetches them.
    Agents(String),
    /// /api/me's waits, all rooms: the cube's red number (AppNavigation `waiting`) is how many; notify.rs banners
    /// the new ones.
    Waiting(Vec<crate::api::Wait>),
    /// /api/me `counts` per room and thread (`thread_counts`): the red number on a thread's row in the room.
    Counts(ThreadCounts),
    /// /api/me's room invites waiting for your yes (invites.rs).
    Invites(Vec<crate::invites::Invite>),
    /// `/realtime` `alert {book}`: something in a room you don't have open is for you (a mention, a DM, your agent
    /// asks; sent with the web push, src/book.ts notify). The room's title (DMs too, which the rail leaves out).
    Alert { book: String, title: String, thread: String, unread: bool },
    /// The person's socket connected (true) or can't (false: no network, the app runs on its cache).
    Online(bool),
    /// The person's session can't be renewed (true: nothing connects until "Entrar de novo"), or is back (false).
    Expired(bool),
    /// /api/me has failed for UNREACHABLE_AFTER (true), or answered again (false). Never its raw error.
    Unreachable(bool),
    /// Who you can DM at once (/api/me `people`, then `friends`): the new-message search, as (email, name).
    Contacts(Vec<(String, String)>),
    /// `/api/inbox/threads`' first page (the home is open), with the /api/me it was read after; or why it could not be
    /// read.
    HomeInbox(Result<crate::inbox::InboxResult, String>),
    /// The Inbox's next page (`inbox_more`), or why it could not be read.
    HomeInboxMore(Result<crate::inbox::ThreadsPage, String>),
    /// The done threads for you (`inbox_done`), or why they could not be read.
    HomeInboxDone(Result<Vec<crate::inbox::InboxThread>, String>),
    /// Your open threads of every room, for the pinned rooms' hover list (`pins`, convos.rs), or why they could not be read.
    Pins(Result<Vec<crate::inbox::InboxThread>, String>),
    /// The home's open item: its room at its thread, a look of its own (`In::Work`).
    Work(Room),
    /// A room's call (call/mod.rs): its `call` event (`/realtime` live, for the rooms shown and the call you are in),
    /// `call.get`, or the `call` field of a `room.get` state (present only when the server has calls on).
    Call { book: String, call: crate::call::RoomCall },
    /// `/realtime` `ring` (shared/person.ts): a DM's call rings you, or that room's ring stopped (call/mod.rs
    /// `ring_notice` reads it), whichever room it is.
    Ring(Value),
    /// /api/me's `flags` (decocms/chat src/flags.ts): who may use calls in this app.
    Flags(Value),
    /// Someone types in a room's thread or stopped (`/realtime` live `typingStart` / `typingEnd`), or wrote a new
    /// message there, which ends their typing (`start` false). typing.rs keeps who shows.
    Typing { book: String, by: String, thread: String, start: bool, message: bool },
}

enum In {
    Open(String),
    /// The thread on screen: `thread.open` (the server reads it for you; it leaves the unread ones).
    Thread(String),
    Older { thread: String, before: Option<i64> },
    /// A command for a shown room, the open one or the home's item (`{"t": method, …params}`): `Out::Done`, or
    /// `Out::Failed` with why.
    Send(String, Value),
    /// The page of the home's item's thread before `before` (its `older`).
    WorkOlder { thread: String, before: Option<i64> },
    /// Keep these rooms warm, the first one newest.
    Warm(Vec<String>),
    /// Read /api/me again now.
    Me,
    /// The home opened (read the Inbox now, and again on each change) or closed (stop).
    Home(bool),
    /// The Inbox's next page, from this cursor (its list's foot came into view).
    InboxMore(String),
    /// The done threads (the Inbox's filter on Concluídas).
    InboxDone,
    /// The pinned rooms' hover list opened (convos.rs): your threads, once.
    Pins(&'static str),
    /// The home's open item: look at this room on this thread (None: stop).
    Work(Option<(String, String)>),
    /// "Sair da conta": the open, warm and home rooms go (the session is over: nothing to tell the server), so a next
    /// login doesn't read the last account's rooms.
    Forget,
    /// Your `typing.start` / `typing.end` in a room: never reported, never retried (the next keystroke sends again).
    Typing(String, Value),
    /// The room of the call this app is in (None: none): its `call.get` every 30 s and after a reconnect or a resync
    /// (the web's call hub: the room's word on who is in, wherever you are).
    CallRoom(Option<String>),
}

pub struct Live {
    tx: Sender<In>,
}

impl Live {
    /// Show this room (reads it, or hands back what is already here).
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

    /// A room command for the open room (`msg`, `doc`, `doc.versions`, `decision.del`, `reminder.*`…).
    pub fn send(&self, room: &str, cmd: Value) {
        let _ = self.tx.send(In::Send(room.into(), cmd));
    }

    /// Your typing in `room` (typing.rs `Sender`): quiet, as `thread.open`; a `typing.end` may go to the room you left.
    pub fn typing(&self, room: &str, cmd: Value) {
        let _ = self.tx.send(In::Typing(room.into(), cmd));
    }

    pub fn warm(&self, rooms: Vec<String>) {
        let _ = self.tx.send(In::Warm(rooms));
    }

    /// The account signed out: let every shown room go.
    pub fn forget(&self) {
        let _ = self.tx.send(In::Forget);
    }

    /// Read /api/me again (the rail), as the web does when its tab comes back.
    pub fn me(&self) {
        let _ = self.tx.send(In::Me);
    }

    /// The home opened (its Inbox is read now and on each `me` change) or closed.
    pub fn home(&self, open: bool) {
        let _ = self.tx.send(In::Home(open));
    }

    /// The Inbox's next page after `cursor` (web inbox.ts loadMore).
    pub fn inbox_more(&self, cursor: String) {
        let _ = self.tx.send(In::InboxMore(cursor));
    }

    /// The threads for you that are done.
    pub fn inbox_done(&self) {
        let _ = self.tx.send(In::InboxDone);
    }

    /// Your threads of every room, for the pinned rooms' hover list (convos.rs throttles it).
    pub fn pins(&self, via: &'static str) {
        let _ = self.tx.send(In::Pins(via));
    }

    /// The home's open item (room, thread), looked at as a peek of its own (web TaskWorkspace's `peekRoom`: live
    /// events, not online, reads nothing); None lets it go.
    pub fn work(&self, at: Option<(String, String)>) {
        let _ = self.tx.send(In::Work(at));
    }

    /// The page of the home's item's thread before message `before` (None = its newest).
    pub fn work_older(&self, thread: &str, before: Option<i64>) {
        let _ = self.tx.send(In::WorkOlder { thread: thread.into(), before });
    }

    /// The room of the call this app is in (None when it is in none): `call.get` keeps its peers current.
    pub fn call_room(&self, room: Option<String>) {
        let _ = self.tx.send(In::CallRoom(room));
    }
}

pub fn spawn(person: Person, on: impl Fn(Out) + Send + 'static) -> Live {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let (jobs, answers, left) = sender(person.clone());
        let mut w = Worker::new(person, on, jobs, answers, left);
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

/// What goes out over `POST /api/rpc` without an answer the live thread waits on.
enum Job {
    /// `room.here`: this app shows the room (on `thread`), or left it; `peek`: only a look (a warm room); `reads`: a
    /// look that reads its thread (the Inbox's open thread, web `?peek=1&reads=1`: opening it reads it).
    Here { room: String, thread: String, here: bool, peek: bool, reads: bool },
    /// `room.command`; `report`: the UI hears it was taken (`Out::Done`).
    Command { room: String, cmd: Value, report: bool },
}

/// The thread a command's answer goes back to, for one of thread_actions.rs METHODS.
pub fn epic_answer(cmd: &Value) -> Option<String> {
    let method = cmd["t"].as_str()?;
    crate::thread_actions::METHODS.contains(&method).then(|| cmd["id"].as_str().map(String::from)).flatten()
}

/// A command's answer: the events the room sent this app alone (files, doc, versions, an `older` page), or why not.
struct Answer {
    room: String,
    method: String,
    report: bool,
    /// A composer send (`msg` with a client_id, outbox.rs): the UI hears its answer as `Out::Sent`.
    client_id: Option<String>,
    /// One of thread_actions.rs METHODS: its thread; the UI hears it as `Out::Epic`.
    epic: Option<String>,
    out: anyhow::Result<Vec<Value>>,
}

/// Where commands and heartbeats go: three threads, each sending one after the other in the order asked (the web's
/// chain), so a write never holds up the reads, and a slow `room.here` never holds up a post (nor a slow command the
/// heartbeats: the room forgets a viewer 75 s after its last beat). The composer's sends (`msg` with a client_id) have
/// a lane of their own: a slow `thread.open`, `doc.get` or `older` never holds a message back.
struct Jobs {
    commands: Sender<Job>,
    sends: Sender<Job>,
    beats: Sender<Job>,
}

/// A composer send: the `msg` command with a client_id (outbox.rs), which goes on the sends' lane.
fn composer_send(cmd: &Value) -> bool {
    cmd["t"] == "msg" && cmd["client_id"].is_string()
}

impl Jobs {
    fn send(&self, j: Job) -> Result<(), ()> {
        match j {
            Job::Here { .. } => self.beats.send(j),
            Job::Command { ref cmd, .. } if composer_send(cmd) => self.sends.send(j),
            Job::Command { .. } => self.commands.send(j),
        }
        .map_err(|_| ())
    }
}

/// One lane of room commands: each sent in turn; a composer send says when it leaves (`left`, its client_id) and its
/// failures (and a slow ok) go to the log with how long the call took.
fn lane(rx: Receiver<Job>, mut p: Person, tx: Sender<Answer>, left: Sender<String>) {
    std::thread::spawn(move || {
        for job in rx {
            let Job::Command { room, cmd, report } = job else { continue };
            let method = cmd["t"].as_str().unwrap_or("").to_string();
            let client_id = (method == "msg").then(|| cmd["client_id"].as_str().map(String::from)).flatten();
            let epic = epic_answer(&cmd);
            if let Some(c) = &client_id {
                let _ = left.send(c.clone());
            }
            let t = Instant::now();
            let out = p.command(&room, cmd);
            if let Some(c) = &client_id {
                let ms = t.elapsed().as_millis();
                match &out {
                    Err(e) => eprintln!("send: {room} {c}: failed after {ms} ms: {e:#}"),
                    Ok(_) if t.elapsed() >= crate::outbox::SLOW_SEND => eprintln!("send: {room} {c}: ok after {ms} ms (slow)"),
                    Ok(_) => {}
                }
            }
            if tx.send(Answer { room, method, report, client_id, epic, out }).is_err() {
                return;
            }
        }
    });
}

fn sender(person: Person) -> (Jobs, Receiver<Answer>, Receiver<String>) {
    let (commands, rx) = channel::<Job>();
    let (sends, sends_rx) = channel::<Job>();
    let (beats, beat_rx) = channel::<Job>();
    let (tx, answers) = channel();
    let (left_tx, left) = channel();
    let mut p = person.clone();
    std::thread::spawn(move || {
        for job in beat_rx {
            let Job::Here { room, thread, here, peek, reads } = job else { continue };
            if p.expired() {
                continue;
            }
            let mut params = json!({"room": room, "thread": thread, "here": here});
            if peek {
                params["peek"] = json!(true);
                if reads {
                    params["reads"] = json!(true);
                }
            }
            // best effort, as the web's: the next beat says it again
            if let Err(e) = p.rpc("room.here", params) {
                trace(None, || format!("room.here {room}: {e:#}"));
            }
        }
    });
    lane(sends_rx, person.clone(), tx.clone(), left_tx.clone());
    lane(rx, person, tx, left_tx);
    (Jobs { commands, sends, beats }, answers, left)
}

/// `/realtime` and its reconnect schedule: backoff 1 s doubling to 30 s, reset by any frame.
struct Link {
    sock: Option<Socket>,
    retry_at: Instant,
    backoff: Duration,
    fails: u32,
    pinged: Instant,
}

impl Link {
    fn new() -> Self {
        Self { sock: None, retry_at: Instant::now(), backoff: Duration::from_secs(1), fails: 0, pinged: Instant::now() }
    }

    /// Connects to `path` when it is time; Some(error) on the 3rd failure in a row (said once, then it keeps trying).
    fn ensure(&mut self, person: &mut Person, path: &str) -> Option<String> {
        if self.sock.is_some() || Instant::now() < self.retry_at {
            return None;
        }
        match person.socket(path) {
            Ok(s) => {
                let tcp = match s.get_ref() {
                    tungstenite::stream::MaybeTlsStream::Plain(t) => Some(t),
                    tungstenite::stream::MaybeTlsStream::Rustls(t) => Some(t.get_ref()),
                    _ => None,
                };
                if let Some(t) = tcp {
                    let _ = t.set_read_timeout(Some(READ_WAIT));
                }
                self.sock = Some(s);
                self.pinged = Instant::now();
                None
            }
            // not the network: the session is over (nothing connects until a new login)
            Err(e) if crate::person::is_expired(&e) => {
                self.retry_at = Instant::now() + Duration::from_secs(2);
                None
            }
            Err(e) => {
                self.down();
                (self.fails == 3).then(|| format!("ao vivo: {e:#} (tentando de novo)"))
            }
        }
    }

    fn down(&mut self) {
        self.sock = None;
        self.fails += 1;
        self.retry_at = Instant::now() + self.backoff;
        self.backoff = (self.backoff * 2).min(BACKOFF_MAX);
    }

    /// The frames waiting (JSON), without blocking past the read timeout.
    fn read(&mut self) -> Vec<Value> {
        let mut out = vec![];
        let Some(s) = self.sock.as_mut() else { return out };
        let mut closed = false;
        if self.pinged.elapsed() > PING_EVERY {
            self.pinged = Instant::now();
            closed = s.send(Frame::Ping(Default::default())).is_err();
        }
        while !closed && out.len() < 256 {
            match s.read() {
                Ok(Frame::Text(t)) => out.extend(serde_json::from_str::<Value>(&t).ok()),
                Ok(Frame::Close(_)) => closed = true,
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => break,
                Err(_) => closed = true,
            }
        }
        if !out.is_empty() {
            (self.fails, self.backoff) = (0, Duration::from_secs(1));
        }
        if closed {
            self.down();
        }
        out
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

/// A room this app shows (the open one) or keeps warm (a peek): its state as the server sent it, kept current by the
/// `/realtime` notices for it.
struct View {
    id: String,
    /// A warm room: `room.here` with `peek` (live events, not online, reads nothing).
    peek: bool,
    /// The thread on screen (`room.get`'s and `room.here`'s), "main" for a peek.
    thread: String,
    wire: Option<Wire>,
    complete: HashSet<String>,
    /// When `room.get` runs (None: not due).
    read_at: Option<Instant>,
    /// Reads failed in a row (their backoff).
    tries: u32,
    /// When `room.here` is sent next.
    here_at: Instant,
    /// The home's open item (`Worker::work`): its room goes out as `Out::Work`.
    work: bool,
    /// The kinds of live events not yet followed by their logged `state` notice: that change is applied already.
    pending: HashSet<String>,
    /// `room.get`s read (Wire::state_no): a read again (a reconnect, a resync) makes older pages askable again.
    reads: u32,
}

impl View {
    fn new(id: String, peek: bool) -> Self {
        Self { id, peek, thread: "main".into(), wire: None, complete: HashSet::new(), read_at: Some(Instant::now()), tries: 0, here_at: Instant::now(), work: false, pending: HashSet::new(), reads: 0 }
    }

    fn room(&self, online: bool) -> Option<Room> {
        self.wire.as_ref().map(|w| w.room(&self.id, &self.complete, online, &self.thread))
    }

    /// Read it again from now (a reconnect, a new login, a resync): the backoff starts over.
    fn reread(&mut self) {
        (self.read_at, self.tries) = (Some(Instant::now()), 0);
        self.here_at = Instant::now();
        self.pending.clear();
    }

    /// `room.get`'s answer: the room's `state`, merged with what only this app had when it is a read again.
    fn read(&mut self, state: Value) -> anyhow::Result<()> {
        let epics = state.get("epics").is_some();
        let mut w: Wire = serde_json::from_value(state)?;
        w.epics_live = epics;
        self.complete.extend(w.full.iter().cloned());
        if self.wire.is_none() {
            self.complete = w.full.iter().cloned().collect();
        }
        let mut w = match self.wire.take() {
            Some(old) => w.merged(old),
            None => w,
        };
        self.reads += 1;
        w.state_no = self.reads;
        self.wire = Some(w);
        self.read_shown();
        (self.read_at, self.tries) = (None, 0);
        Ok(())
    }

    /// One event into this room's copy (`Wire::apply`); true when it changed.
    fn apply(&mut self, t: &str, e: &Value) -> bool {
        let Some(w) = self.wire.as_mut() else { return false };
        let changed = w.apply(t, e, &mut self.complete);
        self.read_shown();
        changed
    }

    /// The web's readThread (root-room/session.ts, after every event and on selectThread): the open room's thread is
    /// on screen, so it is read and what arrives in it is no news (the Book reads it for you after `thread.open`). A
    /// warm room (peek, the home's item) is not read. Without this the thread kept a line that came while you read it
    /// (or a state read before `thread.open` landed), and was bold again once you left it.
    fn read_shown(&mut self) {
        if let Some(w) = self.wire.as_mut().filter(|_| !self.peek) {
            w.unread.retain(|u| *u != self.thread);
        }
    }

    /// A failed read: again after 1 s, doubling to 30 s (the web's resync).
    fn failed(&mut self) {
        self.read_at = Some(Instant::now() + Duration::from_secs(1u64 << self.tries.min(5)).min(BACKOFF_MAX));
        self.tries += 1;
    }
}

struct Worker<F> {
    person: Person,
    /// `person.logins()` last seen: when it moves (Entrar de novo), everything connects and reads again at once.
    logins: u64,
    /// The session can't be renewed (told to the UI as `Out::Expired`): nothing connects or reads until a login.
    expired: bool,
    /// When the access token is checked next (renewed ahead of its end, so a reconnect never waits on a refresh).
    renew_at: Instant,
    on: F,
    /// `/realtime`.
    rt: Link,
    /// The newest notice applied (its `seq`): `/realtime?since=` after a drop gets what came meanwhile.
    seq: Option<u64>,
    jobs: Jobs,
    answers: Receiver<Answer>,
    /// Composer sends whose call just left (their client_id): the UI starts their deadline then (outbox.rs `left`).
    left: Receiver<String>,
    room: Option<View>,
    /// /api/me's books, and the newest message seen per room while it was open (the web's local `seen`).
    books: Vec<Value>,
    seen: HashMap<String, i64>,
    /// /api/me's waits: what waits on you, per room (the rail's red numbers; all of them on the cube).
    waits: Vec<Value>,
    /// What waits on you per room (needs_you: /api/me's `counts`, else its `u` waits): the rail tiles' red numbers.
    needs: HashMap<String, u32>,
    me_due: Option<Instant>,
    me_retry: Retry,
    /// `older` pages asked for and not answered yet (thread, before).
    asked: HashSet<(String, i64)>,
    /// Warm rooms, newest first (PEEKS).
    peeks: Vec<View>,
    /// The person's socket: up, down after trying, or not tried yet.
    online: Option<bool>,
    /// The last /api/me, for the Inbox's names.
    me_raw: Value,
    /// The home is open: its Inbox is read when due (on open, then after each /api/me while open, INBOX_GAP apart).
    home: bool,
    inbox_due: Option<Instant>,
    /// The Inbox's next page asked for (its cursor).
    inbox_more: Option<String>,
    /// The done threads asked for.
    inbox_done: bool,
    /// A pins read is asked for, with its `via` ("pins" or "folder").
    pins: Option<&'static str>,
    inbox_at: Option<Instant>,
    /// When the open room was opened: warm rooms wait for its state, at most PEEK_HOLD after this.
    opened: Instant,
    /// The home's open item, at its thread: a peek apart from the warm rooms (it may be one of them, or the open room,
    /// on another thread).
    work: Option<View>,
    /// The call this app is in, and when its `call.get` is due.
    call_room: Option<String>,
    call_due: Option<Instant>,
}

/// The web's CALL_SYNC_MS: the call you are in is read again this often (the room's events may have been missed).
const CALL_EVERY: Duration = Duration::from_secs(30);

impl<F: Fn(Out)> Worker<F> {
    fn new(person: Person, on: F, jobs: Jobs, answers: Receiver<Answer>, left: Receiver<String>) -> Self {
        let logins = person.logins();
        Self { person, logins, expired: false, renew_at: Instant::now() + RENEW_EVERY, on, rt: Link::new(), seq: None, jobs, answers, left, room: None, books: vec![], seen: HashMap::new(), waits: vec![], needs: HashMap::new(), me_due: Some(Instant::now()), me_retry: Retry::default(), asked: HashSet::new(), peeks: vec![], online: None, me_raw: Value::Null, home: false, inbox_due: None, inbox_more: None, inbox_done: false, pins: None, inbox_at: None, opened: Instant::now(), work: None, call_room: None, call_due: None }
    }

    fn job(&self, j: Job) {
        let _ = self.jobs.send(j);
    }

    /// Every room this app shows: the open one, the warm ones, the home's item.
    fn shown(&mut self) -> impl Iterator<Item = &mut View> {
        self.room.iter_mut().chain(self.peeks.iter_mut()).chain(self.work.iter_mut())
    }

    fn emit_work(&self) {
        if let Some(r) = self.work.as_ref().and_then(|v| v.room(self.rt.sock.is_some())) {
            (self.on)(Out::Work(r));
        }
    }

    /// A command for the open room that the UI doesn't wait on (thread.open, doc.get, older).
    fn quiet(&self, cmd: Value) {
        if let Some(v) = &self.room {
            self.job(Job::Command { room: v.id.clone(), cmd, report: false });
        }
    }

    fn cmd(&mut self, c: In) {
        match c {
            In::Open(id) if self.room.as_ref().is_some_and(|r| r.id == id) => {
                // opened again with nothing read (it refused you: "Verificar acesso novamente"): read it now, the
                // backoff starts over
                if let Some(v) = self.room.as_mut().filter(|v| v.wire.is_none()) {
                    v.reread();
                }
                self.emit_room()
            }
            In::Open(id) => {
                trace(None, || format!("open {id} (warm: {})", self.peeks.iter().any(|p| p.id == id)));
                self.opened = Instant::now();
                self.asked.clear();
                let view = match self.peeks.iter().position(|p| p.id == id) {
                    Some(i) => {
                        // a look is not an open: it goes first, so this open reads the room for you
                        let mut v = self.peeks.remove(i);
                        self.job(Job::Here { room: id.clone(), thread: "main".into(), here: false, peek: true, reads: false });
                        // read again (what only came live while it was warm: acks, receipts, who is online); its copy
                        // draws meanwhile
                        v.peek = false;
                        v.reread();
                        v
                    }
                    None => View::new(id, false),
                };
                if let Some(mut old) = self.room.replace(view) {
                    // the room you leave stays warm: left, then looked at
                    self.job(Job::Here { room: old.id.clone(), thread: old.thread.clone(), here: false, peek: false, reads: false });
                    (old.peek, old.thread, old.here_at) = (true, "main".into(), Instant::now());
                    self.peeks.insert(0, old);
                    self.trim_peeks();
                }
                self.emit_room(); // a warm room draws at once, live
                if !self.books.is_empty() {
                    (self.on)(Out::Rooms(rooms(&self.books, &self.seen, &self.needs)));
                }
            }
            In::Thread(t) if self.room.as_ref().is_none_or(|v| v.thread == t) => self.emit_room(),
            In::Thread(t) => {
                // room.here's beat carries the thread from now on; thread.open reads it for you now
                self.quiet(json!({"t": "thread.open", "thread": t}));
                // the state carries only the open thread's doc: an epic opened later asks for its own (as the web)
                if let Some(v) = self.room.as_mut() {
                    if t != "main" && !v.wire.as_ref().is_some_and(|w| w.docs.contains_key(&t)) {
                        let _ = self.jobs.send(Job::Command { room: v.id.clone(), cmd: json!({"t": "doc.get", "epic": t}), report: false });
                    }
                    v.thread = t;
                    v.read_shown();
                }
                self.emit_room();
            }
            // the open room, or the home's item (its own view: the same room may be both)
            In::Send(room, cmd) => match self.room.iter().chain(self.work.iter()).find(|v| v.id == room && v.wire.is_some()) {
                Some(v) => self.job(Job::Command { room: v.id.clone(), cmd, report: true }),
                // one of thread_actions.rs METHODS that never left: refused (the row, the title come back)
                None if epic_answer(&cmd).is_some() => {
                    if self.person.expired() {
                        (self.on)(Out::Expired(true));
                    }
                    let (method, id) = (cmd["t"].as_str().unwrap_or("").to_string(), epic_answer(&cmd).unwrap_or_default());
                    (self.on)(Out::Epic { room, method, id, failed: Some(crate::thread_actions::Failure::Refused) });
                }
                None if self.person.expired() => (self.on)(Out::Expired(true)), // the composer's bar asks to log in
                // a composer send that never left: the unsent row says "Não enviada" (the web's "offline")
                None if composer_send(&cmd) => {
                    (self.on)(Out::Sent(cmd["client_id"].as_str().unwrap_or_default().into(), Err("offline".into())))
                }
                // ponytail: no queue while the room is not read yet (the web's also refuses); say so and let the person retry.
                None => (self.on)(Out::Failed(room, "sem conexão com a sala agora: tente de novo".into())),
            },
            In::WorkOlder { thread, before } => {
                if let Some(v) = self.work.as_ref().filter(|v| v.thread == thread && !v.complete.contains(&thread)) {
                    let mut cmd = json!({"t": "older", "thread": thread});
                    if let Some(b) = before {
                        cmd["before"] = json!(b);
                    }
                    self.job(Job::Command { room: v.id.clone(), cmd, report: false });
                }
            }
            In::Typing(room, cmd) if !self.expired => self.job(Job::Command { room, cmd, report: false }),
            In::Typing(..) => {}
            In::Warm(ids) => self.warm(ids),
            In::Forget => {
                (self.room, self.work) = (None, None);
                self.peeks.clear();
                (self.books, self.waits, self.needs) = (vec![], vec![], HashMap::new());
            }
            In::Work(at) if at.as_ref().is_some_and(|(id, t)| self.work.as_ref().is_some_and(|v| &v.id == id && &v.thread == t)) => self.emit_work(),
            In::Work(at) => {
                if let Some(old) = self.work.take() {
                    self.job(Job::Here { room: old.id, thread: old.thread, here: false, peek: true, reads: false });
                }
                if let Some((id, thread)) = at {
                    let mut v = View::new(id, true);
                    (v.thread, v.work) = (thread, true);
                    self.work = Some(v);
                }
            }
            In::Me => self.me_due = Some(Instant::now()),
            In::CallRoom(room) => {
                self.call_due = room.as_ref().map(|_| Instant::now());
                self.call_room = room;
            }
            In::InboxMore(cursor) => self.inbox_more = Some(cursor),
            In::InboxDone => self.inbox_done = true,
            In::Pins(via) => self.pins = Some(via),
            In::Home(open) => {
                self.home = open;
                self.inbox_due = open.then(Instant::now);
            }
            In::Older { thread, before } => {
                let key = (thread.clone(), before.unwrap_or(0));
                if self.room.as_ref().is_none_or(|v| v.complete.contains(&thread)) || !self.asked.insert(key) {
                    return;
                }
                let mut cmd = json!({"t": "older", "thread": thread});
                if let Some(b) = before {
                    cmd["before"] = json!(b);
                }
                self.quiet(cmd);
            }
        }
    }

    /// Warm rooms on `ids` (newest first) ahead of the others; the open room is never one.
    fn warm(&mut self, ids: Vec<String>) {
        for id in ids.into_iter().rev() {
            if self.room.as_ref().is_some_and(|r| r.id == id) {
                continue;
            }
            let p = match self.peeks.iter().position(|p| p.id == id) {
                Some(i) => self.peeks.remove(i),
                None => View::new(id, true),
            };
            self.peeks.insert(0, p);
        }
        self.trim_peeks();
    }

    /// At most PEEKS warm rooms: the others stop being looked at.
    fn trim_peeks(&mut self) {
        for p in self.peeks.split_off(PEEKS.min(self.peeks.len())) {
            self.job(Job::Here { room: p.id, thread: "main".into(), here: false, peek: true, reads: false });
        }
    }

    fn emit_room(&self) {
        if let Some(r) = self.room.as_ref().and_then(|v| v.room(self.rt.sock.is_some())) {
            (self.on)(Out::Room(r));
        }
    }

    fn view(&mut self, book: &str) -> Option<&mut View> {
        self.room.iter_mut().chain(self.peeks.iter_mut()).find(|v| v.id == book)
    }

    /// The session's state, before anything connects: expired (stop, tell the UI), or a new login (connect and read
    /// again now), and the token renewed ahead of its end.
    fn session(&mut self) {
        let logins = self.person.logins();
        if logins != self.logins {
            self.logins = logins;
            // the socket was upgraded with the old session (maybe another account): open it again now, read again
            self.rt.close();
            self.rt.retry_now();
            self.seq = None;
            for v in self.shown() {
                v.reread();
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

    /// Commands answered: the events the room sent this app alone go into its room, then the UI hears.
    fn answers(&mut self) -> bool {
        let mut changed = false;
        while let Ok(c) = self.left.try_recv() {
            (self.on)(Out::Left(c));
        }
        while let Ok(a) = self.answers.try_recv() {
            // a composer send: ok, the room's refusal (its message), or "offline" (it never left: the session is over)
            // / "network" (the answer was lost: it may have landed), as the web's outbox codes
            if let Some(c) = a.client_id.clone() {
                let r = match &a.out {
                    Ok(_) => Ok(()),
                    Err(e) if crate::person::is_expired(e) => Err("offline".to_string()),
                    Err(e) => Err(crate::person::rpc_error(e).map_or_else(|| "network".to_string(), |r| r.message.clone())),
                };
                (self.on)(Out::Sent(c, r));
            }
            let a = Answer { report: a.report && a.client_id.is_none(), ..a };
            // one of thread_actions.rs METHODS: its own answer, never the "Failed" banner
            if let Some(id) = a.epic.clone().filter(|_| a.report) {
                let failed = a.out.as_ref().err().map(crate::thread_actions::failure);
                (self.on)(Out::Epic { room: a.room.clone(), method: a.method.clone(), id, failed });
                if a.out.is_err() {
                    continue;
                }
            }
            match a.out {
                Ok(events) => {
                    for e in events {
                        changed |= self.event(&a.room, &e, false);
                    }
                    if a.report {
                        (self.on)(Out::Done(a.room.clone(), a.method));
                    }
                }
                // the session is over: the composer's bar says so (next tick); a post on its way comes back to the
                // composer (main.rs takes this error as that, not as a banner)
                Err(e) if crate::person::is_expired(&e) => {
                    if a.report {
                        (self.on)(Out::Failed(a.room.clone(), format!("{e:#}")));
                    }
                }
                Err(e) => {
                    if a.method == "older" {
                        self.asked.clear();
                    }
                    // thread.open, doc.get, older: the UI didn't ask, and an error would undo its "sending"
                    if !a.report {
                        trace(None, || format!("{} {}: {e:#}", a.method, a.room));
                    } else {
                        (self.on)(Out::Failed(a.room.clone(), match crate::person::rpc_error(&e) {
                            Some(r) => format!("sala: {}", r.message),
                            None => "sem conexão com a sala agora: tente de novo".into(),
                        }));
                    }
                }
            }
        }
        changed
    }

    /// One room event (the socket's shape, `{t, …}`) for `book`: a live one, or one a command's answer carried.
    /// True when the open room changed.
    fn event(&mut self, book: &str, e: &Value, live: bool) -> bool {
        let Some(t) = e["t"].as_str().map(String::from) else { return false };
        // the home's item is its own copy of its room: the event goes to it too
        if let Some(v) = self.work.as_mut().filter(|v| v.id == book) {
            if live {
                v.pending.insert(t.clone());
            }
            if let Some(w) = v.wire.as_mut()
                && w.apply(&t, e, &mut v.complete)
            {
                self.emit_work();
            }
        }
        let open = self.room.as_ref().is_some_and(|v| v.id == book);
        if t == "older" && open {
            let thread = e["thread"].as_str().unwrap_or("main").to_string();
            self.asked.retain(|(th, _)| th != &thread);
        }
        let Some(v) = self.view(book) else { return false };
        if live {
            v.pending.insert(t.clone());
        }
        if t == "doc" && e["stale"].as_bool() == Some(true) {
            let (room, epic) = (v.id.clone(), e["epic"].clone());
            let _ = self.jobs.send(Job::Command { room, cmd: json!({"t": "doc.get", "epic": epic}), report: false });
        }
        let Some(v) = self.view(book) else { return false };
        let changed = v.apply(&t, e);
        if changed && !open {
            self.emit_peek(book);
        }
        changed && open
    }

    fn emit_peek(&self, book: &str) {
        if let Some(r) = self.peeks.iter().find(|p| p.id == book).and_then(|p| p.room(self.rt.sock.is_some())) {
            (self.on)(Out::Room(r));
        }
    }

    /// A `room` notice: messages changed (their ids wait in `ids` for one read per room after this batch of frames:
    /// a socket back with `?since=` replays up to 200 notices), or a lasting change that is not a message (read the
    /// room again, unless its live event came already).
    fn notice(&mut self, n: &Value, ids: &mut Vec<(String, Vec<(i64, bool)>)>) {
        if let Some(seq) = n["seq"].as_u64() {
            if self.seq.is_some_and(|s| seq <= s) {
                return; // a repeat (a catch-up that overlaps what came live)
            }
            self.seq = Some(seq);
        }
        let book = n["book"].as_str().unwrap_or("").to_string();
        let kind = n["kind"].as_str().unwrap_or("");
        let mut work = false;
        if let Some(v) = self.work.as_mut().filter(|v| v.id == book) {
            if kind == "state" {
                if !v.pending.remove(n["what"].as_str().unwrap_or("")) && v.read_at.is_none() {
                    v.read_at = Some(Instant::now() + REREAD_AFTER);
                }
            } else {
                work = v.wire.is_some();
            }
        }
        let Some(v) = self.view(&book) else {
            if work {
                queue_ids(ids, book, n["ids"].as_array().into_iter().flatten().filter_map(Value::as_i64), kind == "new");
            }
            return;
        };
        if kind == "state" {
            let what = n["what"].as_str().unwrap_or("");
            if !v.pending.remove(what) && v.read_at.is_none() {
                v.read_at = Some(Instant::now() + REREAD_AFTER);
            }
            return;
        }
        if v.wire.is_none() && !work {
            return; // its first read has them
        }
        queue_ids(ids, book, n["ids"].as_array().into_iter().flatten().filter_map(Value::as_i64), kind == "new");
    }

    /// The messages the notices named, one `messages.getMany` per room (≤100 ids a call), applied as they are now; a
    /// new one is added. True when the open room changed.
    fn read_messages(&mut self, book: &str, ids: &[(i64, bool)]) -> bool {
        let t = Instant::now();
        let want: Vec<i64> = ids.iter().map(|x| x.0).collect();
        let got = read_ids(&mut self.person, book, &want);
        trace(Some(t), || format!("messages.getMany {book} ({} ids)", want.len()));
        // a new message a person wrote (not their agent's) ends their typing in that thread (web typersAfter)
        for m in got.iter().flat_map(|(_, msgs)| msgs).filter(|m| m.kind.as_deref() != Some("agent") && ids.iter().any(|x| x.0 == m.id && x.1)) {
            (self.on)(Out::Typing { book: book.to_string(), by: m.author.clone(), thread: m.thread.clone(), start: false, message: true });
        }
        if let Some(v) = self.work.as_mut().filter(|v| v.id == book) {
            let changed = match (&got, v.wire.as_mut()) {
                (Ok((acks, msgs)), Some(w)) => {
                    let mut changed = !acks.is_empty() && w.apply("ackRows", &json!({"acks": acks}), &mut v.complete);
                    for m in msgs.iter().cloned() {
                        let add = ids.iter().any(|x| x.0 == m.id && x.1);
                        changed |= w.upsert(m, add);
                    }
                    changed
                }
                (Err(_), _) => {
                    v.failed();
                    false
                }
                _ => false,
            };
            if changed {
                self.emit_work();
            }
        }
        let Some(v) = self.view(book) else { return false };
        let Some(w) = v.wire.as_mut() else { return false };
        let changed = match got {
            Ok((acks, msgs)) => {
                let mut changed = !acks.is_empty() && w.apply("ackRows", &json!({"acks": acks}), &mut v.complete);
                for m in msgs {
                    let add = ids.iter().any(|x| x.0 == m.id && x.1);
                    changed |= w.upsert(m, add);
                }
                changed
            }
            Err(e) => {
                trace(None, || format!("messages.getMany {book}: {e:#}"));
                v.failed(); // read the room again (the web's resync)
                false
            }
        };
        let open = self.room.as_ref().is_some_and(|v| v.id == book);
        if changed && !open {
            self.emit_peek(book);
        }
        changed && open
    }

    /// `/realtime`'s frames: room notices, live events, and the person's own (me, agents, alert, ring).
    fn realtime(&mut self) -> bool {
        let fresh = self.rt.sock.is_none();
        let t = Instant::now();
        let path = self.seq.map_or_else(|| "/realtime".to_string(), |s| format!("/realtime?since={s}"));
        if let Some(e) = if self.expired { None } else { self.rt.ensure(&mut self.person, &path) } {
            eprintln!("{e}");
        }
        trace(Some(t), || "/realtime: connect".into());
        let mut changed = false;
        if fresh && self.rt.sock.is_some() {
            self.me_due = Some(Instant::now()); // pokes may have been missed while it was down
            self.call_due = self.call_room.as_ref().map(|_| Instant::now()); // and the call's events
            // live events are not logged: what was read before this socket may have missed some
            for v in self.shown().filter(|v| v.wire.is_some()) {
                v.reread();
            }
            changed = true; // connected again
        }
        let mut ids = vec![];
        for f in self.rt.read() {
            let p = &f["params"];
            match f["method"].as_str().unwrap_or("") {
                "room" => self.notice(p, &mut ids),
                "live" => {
                    let book = p["book"].as_str().unwrap_or("");
                    // a call event comes for a room not shown too (the call you are in): never dropped
                    if p["event"]["t"] == "call"
                        && let Some(call) = crate::call::parse_event(&p["event"])
                    {
                        (self.on)(Out::Call { book: book.to_string(), call });
                    }
                    let e = &p["event"];
                    if let (Some(t @ ("typingStart" | "typingEnd")), Some(by), Some(thread)) = (e["t"].as_str(), e["by"].as_str(), e["thread"].as_str()) {
                        (self.on)(Out::Typing { book: book.to_string(), by: by.to_string(), thread: thread.to_string(), start: t == "typingStart", message: false });
                        continue;
                    }
                    changed |= self.event(book, &p["event"], true)
                }
                // a socket opened without since: where the log is now (one we had is kept)
                "seq" => {
                    let s = p["seq"].as_u64().unwrap_or(0);
                    if self.seq.is_none_or(|have| s < have) {
                        self.seq = Some(s);
                    }
                }
                // the log no longer had our gap: read every room shown again
                "resync" => {
                    self.seq = p["seq"].as_u64();
                    self.call_due = self.call_room.as_ref().map(|_| Instant::now());
                    for v in self.shown() {
                        v.reread();
                    }
                }
                "agents" => (self.on)(Out::Agents(p["book"].as_str().unwrap_or("*").to_string())),
                // who of your DM contacts has the app open: the full list first (`all`), then each change
                "presence" => {
                    let (people, all) = presence(p);
                    (self.on)(Out::Presence { people, all });
                }
                // something in /api/me changed (rooms, unread): refetch at most every 300 ms
                "me" if self.me_due.is_none() => self.me_due = Some(Instant::now() + Duration::from_millis(300)),
                "alert" => {
                    let book = p["book"].as_str().unwrap_or("").to_string();
                    let title = self.books.iter().find(|b| b["id"] == book.as_str()).and_then(|b| b["title"].as_str()).unwrap_or("").to_string();
                    // `unread`: the conversation became unread for you (src/book.ts pingUnread): the push's signal
                    let (thread, unread) = (p["thread"].as_str().unwrap_or("main").to_string(), p["unread"].as_u64() == Some(1) || p["unread"] == true);
                    (self.on)(Out::Alert { book, title, thread, unread });
                    self.me_due = Some(Instant::now()); // its wait (an ask), if any, is in /api/me now: the banner's words
                }
                "ring" => (self.on)(Out::Ring(p.clone())),
                _ => {}
            }
        }
        for (book, ids) in ids {
            changed |= self.read_messages(&book, &ids);
        }
        changed |= !fresh && self.rt.sock.is_none() && self.room.as_ref().is_some_and(|v| v.wire.is_some()); // went down
        let online = if self.rt.sock.is_some() { Some(true) } else if self.rt.fails > 0 { Some(false) } else { self.online };
        if online != self.online {
            self.online = online;
            (self.on)(Out::Online(online == Some(true)));
        }
        changed
    }

    /// Each shown room: `room.here` when its beat is due, `room.get` when a read is due (warm rooms after the open
    /// room's first state, at most PEEK_HOLD). True when the open room changed.
    fn rooms(&mut self) -> bool {
        if self.expired {
            return false;
        }
        let now = Instant::now();
        let loading = self.room.as_ref().is_some_and(|v| v.wire.is_none()) && self.opened.elapsed() < PEEK_HOLD;
        let offline = self.online == Some(false);
        let mut changed = false;
        let mut shown: Vec<&mut View> = self.room.iter_mut().chain(self.peeks.iter_mut()).chain(self.work.iter_mut()).collect();
        for v in shown.iter_mut() {
            // offline, no beats piling up: the socket coming back beats again (reread)
            if now >= v.here_at && !offline {
                v.here_at = now + HERE_EVERY;
                let _ = self.jobs.send(Job::Here { room: v.id.clone(), thread: v.thread.clone(), here: true, peek: v.peek, reads: v.work });
            }
            // warm rooms wait for the open room's first state, and for the network
            if v.read_at.is_none_or(|at| now < at) || (v.peek && (loading || offline)) {
                continue;
            }
            let t = Instant::now();
            let got = self.person.rpc("room.get", json!({"room": v.id, "thread": v.thread}));
            trace(Some(t), || format!("room.get {}", v.id));
            // the room's call (only a server with calls on has the field)
            let call = got.as_ref().ok().and_then(crate::call::from_state);
            match got.and_then(|s| v.read(s)) {
                Ok(()) => {
                    if let Some(call) = call {
                        (self.on)(Out::Call { book: v.id.clone(), call });
                    }
                    if v.peek {
                        if let Some(r) = v.room(self.rt.sock.is_some()) {
                            (self.on)(if v.work { Out::Work(r) } else { Out::Room(r) });
                        }
                    } else {
                        self.asked.clear();
                        changed = true;
                    }
                }
                Err(e) if crate::person::is_expired(&e) => v.read_at = None, // a new login reads it again
                Err(e) => {
                    v.failed();
                    // not a member (-32001) says so at once, as the room's own screen; the network on the 3rd failure
                    let refused = crate::person::rpc_error(&e).is_some_and(|r| r.code == -32001);
                    // every refused read says so (an Option set again; one every 30 s at most): a first read that
                    // failed on the network must not leave the skeleton up for good
                    if !v.peek && refused {
                        // its last state goes here too, or a reopen, a post or a reconnect hands the stale room back
                        v.wire = None;
                        (self.on)(Out::NoAccess(v.id.clone()));
                    } else if !v.peek && v.tries == 3 && !offline {
                        (self.on)(Out::Error(match crate::person::rpc_error(&e) {
                            Some(r) => format!("sala: {}", r.message),
                            // the network or the server: words, not reqwest's; cleared by the room's next state
                            None => {
                                eprintln!("room read: {e:#}");
                                crate::i18n::tr("Não consegui abrir a sala. Tentando de novo…").to_string()
                            }
                        }));
                    }
                }
            }
        }
        changed
    }

    fn tick(&mut self) {
        self.session();
        let mut changed = self.answers();
        changed |= self.realtime();
        changed |= self.rooms();
        if let Some(v) = &self.room {
            if let Some(w) = &v.wire {
                let newest = w.messages.iter().map(|m| m.id).max().unwrap_or(0);
                let s = self.seen.entry(v.id.clone()).or_default();
                *s = (*s).max(newest);
            }
        }
        if changed {
            let t = Instant::now();
            self.emit_room();
            trace(Some(t), || "emit the room to the UI".into());
        }
        // offline: no /api/me (the socket coming back asks for it)
        if self.online != Some(false) && !self.expired && self.me_due.is_some_and(|t| Instant::now() >= t) {
            self.me_due = None;
            let t = Instant::now();
            let got = self.person.get("/api/me");
            trace(Some(t), || "GET /api/me".into());
            match got {
                Ok(me) => {
                    if let Some(u) = self.me_retry.ok() {
                        (self.on)(Out::Unreachable(u));
                    }
                    crate::avatar::learn_me(&me);
                    if let Some(e) = me["email"].as_str() {
                        (self.on)(Out::Me(e.to_string()));
                    }
                    if let Some(n) = me["name"].as_str().filter(|n| !n.is_empty()) {
                        (self.on)(Out::Name(n.to_string()));
                    }
                    self.books = me["books"].as_array().cloned().unwrap_or_default();
                    self.waits = me["waits"].as_array().cloned().unwrap_or_default();
                    self.needs = needs_you(&me["counts"], &self.waits);
                    (self.on)(Out::Waiting(self.waits.iter().filter_map(|w| serde_json::from_value(w.clone()).ok()).collect()));
                    (self.on)(Out::Counts(thread_counts(&me["counts"], &self.waits)));
                    (self.on)(Out::Invites(crate::invites::parse(&me)));
                    (self.on)(Out::Folders(me["folders"].as_array().map(|l| l.iter().filter_map(|f| serde_json::from_value(f.clone()).ok()).collect()).unwrap_or_default()));
                    (self.on)(Out::Rooms(rooms(&self.books, &self.seen, &self.needs)));
                    (self.on)(Out::Contacts(contacts(&me)));
                    (self.on)(Out::Flags(me["flags"].clone()));
                    let (own, own_ref, talked) = dms(&me, &self.seen, &self.needs);
                    let groups = groups(&me, &self.seen, &self.needs);
                    let archived = me["archived_dms"].as_u64().unwrap_or(0) as u32;
                    (self.on)(Out::Dms { own, own_ref, talked, groups, archived });
                    self.me_raw = me;
                    // what you see changed: the open home's Inbox too (the same trigger), not more often than INBOX_GAP
                    if self.home && self.inbox_due.is_none() {
                        self.inbox_due = Some(self.inbox_at.map_or_else(Instant::now, |at| (at + INBOX_GAP).max(Instant::now())));
                    }
                }
                // an expired session is the composer's bar (next tick), not an error over it
                Err(e) if crate::person::is_expired(&e) => self.me_due = Some(Instant::now() + BACKOFF_MAX),
                // a background read: try again by itself; only a lasting failure is said, in words (Out::Unreachable)
                Err(e) => {
                    eprintln!("/api/me: {e:#}");
                    let (due, show) = self.me_retry.fail(Instant::now());
                    self.me_due = Some(due);
                    if let Some(u) = show {
                        (self.on)(Out::Unreachable(u));
                    }
                }
            }
        }
        // the call you are in: the room's word on who is in it (a session it no longer lists = dropped)
        if let Some(room) = self.call_room.clone().filter(|_| self.online != Some(false) && !self.expired && self.call_due.is_some_and(|t| Instant::now() >= t)) {
            self.call_due = Some(Instant::now() + CALL_EVERY);
            match self.person.rpc("call.get", json!({"room": room})) {
                Ok(v) => {
                    if let Some(call) = crate::call::parse_event(&v) {
                        (self.on)(Out::Call { book: room, call });
                    }
                }
                Err(e) => eprintln!("call.get: {e:#}"),
            }
        }
        // the home's Inbox (after /api/me above, when both are due: its names)
        if self.home && self.online != Some(false) && !self.expired && self.inbox_due.is_some_and(|t| Instant::now() >= t) {
            (self.inbox_due, self.inbox_at) = (None, Some(Instant::now()));
            let t = Instant::now();
            // the one list (web inbox.ts): the threads for you, the shown ones again (at most 50); an older server
            // without the route: its /api/inbox
            let path = format!("/api/inbox/threads?limit={}", crate::inbox::THREADS_FIRST);
            let r = self.person.get(&path).and_then(|v| crate::inbox::parse_threads(v, &self.me_raw)).or_else(|e| {
                trace(None, || format!("GET /api/inbox/threads: {e:#}"));
                self.person.get("/api/inbox").and_then(|v| crate::inbox::parse(v, &self.me_raw))
            });
            trace(Some(t), || "GET /api/inbox/threads".into());
            self.inbox_more = None;
            (self.on)(Out::HomeInbox(r.map_err(|e| format!("/api/inbox/threads: {e:#}"))));
        }
        // its next page, as the list's foot comes into view (the cursor is base64url: nothing to escape)
        if let Some(cursor) = self.inbox_more.take().filter(|c| self.home && !self.expired && c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')) {
            let path = format!("/api/inbox/threads?limit={}&cursor={cursor}", crate::inbox::INBOX_PAGE);
            let r = self.person.get(&path).and_then(|v| Ok(serde_json::from_value::<crate::inbox::ThreadsPage>(v)?));
            (self.on)(Out::HomeInboxMore(r.map_err(|e| format!("/api/inbox/threads: {e:#}"))));
        }
        // the done threads: the same route without `limit`, which gives the open ones and then the latest done (the pages
        // have only open ones). Asked for only while the Inbox shows them.
        if self.inbox_done && self.home && self.online != Some(false) && !self.expired {
            self.inbox_done = false;
            let r = self.person.get("/api/inbox/threads").and_then(|v| Ok(serde_json::from_value::<crate::inbox::ThreadsPage>(v)?.threads.into_iter().filter(crate::inbox::is_done).collect()));
            (self.on)(Out::HomeInboxDone(r.map_err(|e| format!("/api/inbox/threads (done): {e:#}"))));
        }
        // the pinned rooms' hover list: the whole list (open, then done), `via=pins` so the server counts its use;
        // the list keeps the open ones and cuts them by room
        if let Some(via) = self.pins.filter(|_| !self.expired) {
            self.pins = None;
            let r = self.person.get(&format!("/api/inbox/threads?via={via}")).and_then(|v| Ok(serde_json::from_value::<crate::inbox::ThreadsPage>(v)?.threads.into_iter().filter(|t| !crate::inbox::is_done(t)).collect()));
            (self.on)(Out::Pins(r.map_err(|e| format!("/api/inbox/threads (pins): {e:#}"))));
        }
        if self.rt.sock.is_none() {
            std::thread::sleep(Duration::from_millis(50)); // the socket's read timeout paces the loop; without it, don't spin
        }
    }
}

/// `/realtime` `presence` params as the server sends them (decocms/chat shared/person.ts PersonEventSchemas.presence:
/// `people: [{email: string, online: boolean}]`, `all?: 1`; src/person.ts encodeCall puts them in `params`). Emails
/// lowercased (the DM rows compare them so); an entry off the schema is skipped, not read as offline.
pub fn presence(params: &Value) -> (Vec<(String, bool)>, bool) {
    let people = params["people"]
        .as_array()
        .map(|l| l.iter().filter_map(|p| Some((p["email"].as_str()?.to_lowercase(), p["online"].as_bool()?))).collect())
        .unwrap_or_default();
    (people, params["all"] == 1)
}

/// Notices' ids waiting for their read, per room in the order first named, each once; `add` when a notice said it is
/// new (an edit of a line not here adds nothing).
fn queue_ids(queue: &mut Vec<(String, Vec<(i64, bool)>)>, book: String, ids: impl Iterator<Item = i64>, new: bool) {
    let i = match queue.iter().position(|(b, _)| *b == book) {
        Some(i) => i,
        None => {
            queue.push((book, vec![]));
            queue.len() - 1
        }
    };
    for id in ids {
        match queue[i].1.iter_mut().find(|(have, _)| *have == id) {
            Some(x) => x.1 |= new,
            None => queue[i].1.push((id, new)),
        }
    }
}

/// Messages by id (`messages.getMany`, 100 a call), as they are now, and their acks.
fn read_ids(person: &mut Person, room: &str, ids: &[i64]) -> anyhow::Result<(Vec<Value>, Vec<WMsg>)> {
    let (mut acks, mut msgs) = (vec![], vec![]);
    for chunk in ids.chunks(100) {
        let r = person.rpc("messages.getMany", json!({"room": room, "ids": chunk}))?;
        acks.extend(r["acks"].as_array().cloned().unwrap_or_default());
        msgs.extend(r["items"].as_array().into_iter().flatten().filter_map(|m| serde_json::from_value::<WMsg>(m.clone()).ok()));
    }
    Ok((acks, msgs))
}

#[cfg(test)]
mod tests {
    #[test]
    fn api_me_failures_retry_and_clear() {
        let t0 = Instant::now();
        let mut r = super::Retry::default();
        // a timeout: tried again in 1 s, nothing said yet
        let (due, show) = r.fail(t0);
        assert_eq!((due - t0, show), (Duration::from_secs(1), None));
        // a later success: nothing to take away, nothing stays
        assert_eq!(r.ok(), None);
        // failing on: backoff doubles to 30 s; said once after 30 s, then taken away by the next success
        let mut waits = vec![];
        let mut said = vec![];
        for s in [0, 1, 3, 7, 15, 31, 61, 91] {
            let now = t0 + Duration::from_secs(s);
            let (due, show) = r.fail(now);
            waits.push((due - now).as_secs());
            said.extend(show.map(|v| (s, v)));
        }
        assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30, 30]);
        assert_eq!(said, [(31, true)]);
        assert_eq!(r.ok(), Some(false));
        assert_eq!(r.fail(t0 + Duration::from_secs(100)).1, None, "a new outage starts counting again");
    }

    use super::*;

    #[test]
    fn presence_reads_the_servers_frames() {
        // the first frame of a /realtime socket (src/person.ts appOpened) and a change (applyPresence)
        let first: Value = serde_json::from_str(r#"{"jsonrpc":"2.0","method":"presence","params":{"people":[{"email":"Bia@Example.test","online":true},{"email":"caio@x.test","online":false}],"all":1}}"#).unwrap();
        assert_eq!(presence(&first["params"]), (vec![("bia@example.test".into(), true), ("caio@x.test".into(), false)], true));
        let change: Value = serde_json::from_str(r#"{"jsonrpc":"2.0","method":"presence","params":{"people":[{"email":"bia@example.test","online":false}]}}"#).unwrap();
        assert_eq!(presence(&change["params"]), (vec![("bia@example.test".into(), false)], false));
        assert_eq!(presence(&json!({"people": [{"email": "x@y.z"}, {"online": true}]})), (vec![], false));
    }

    #[test]
    fn state_for_you_reaches_the_room() {
        let w: Wire = serde_json::from_value(json!({"me": "ana@x.test", "forYou": {"e1": ["mentioned"], "e2": ["wrote", "agent"]}})).unwrap();
        let live = w.room("r1", &HashSet::new(), true, "main").live.unwrap();
        assert_eq!(live.for_you.get("e2").map(Vec::as_slice), Some(&["wrote".to_string(), "agent".to_string()][..]));
        assert_eq!(live.for_you.len(), 2);
        let w: Wire = serde_json::from_value(json!({"me": "ana@x.test", "forYou": {"e1": ["mentioned", null, 3], "e2": null}})).unwrap();
        assert_eq!(w.for_you.get("e1"), Some(&vec!["mentioned".to_string()]), "a reason that is not a string is left out");
        assert!(w.for_you.get("e2").is_some_and(Vec::is_empty));
        let w: Wire = serde_json::from_value(json!({"me": "ana@x.test", "forYou": null})).unwrap();
        assert!(w.for_you.is_empty(), "null: the room still loads");
    }

    /// What a row reads (rows.rs): whom the server says a message mentions, the quoted message's author and kind, and the
    /// newest message the room's counts know.
    #[test]
    fn a_message_brings_its_mentions_and_its_quote() {
        let w: Wire = serde_json::from_value(json!({"me": "ana@x.test", "names": {"ana@x.test": "Ana Teste"}, "counts": {"main": 2}, "countsAt": 2, "messages": [
            {"id": 1, "thread": "main", "author": "ana@x.test", "ts": 1.0, "text": "feito", "kind": "agent", "agent_name": "claude", "agent_kind": "claude"},
            {"id": 2, "thread": "main", "author": "bia@x.test", "ts": 2.0, "text": "oi", "reply_to": 1, "refs": {"people": [{"email": "ana@x.test", "start": 0, "end": 2}], "agents": [], "unresolved": []}}]}))
        .unwrap();
        let room = w.room("r1", &HashSet::new(), true, "main");
        assert_eq!(room.messages[0].mentions, None, "no refs: its text says it");
        assert_eq!(room.messages[1].mentions, Some(vec!["ana@x.test".to_string()]));
        let (_, agent) = crate::rows::Quote::read(room.messages[1].reply_quote.as_ref().unwrap()).author();
        assert_eq!(agent.as_deref(), Some("claude"));
        assert_eq!(room.live.unwrap().counts_at, Some(2));
    }

    fn wire() -> Wire {
        serde_json::from_value(json!({
            "me": "ana@x.test", "book": {"title": "Sala"}, "names": {"ana@x.test": "Ana"},
            "messages": [
                {"id": 1, "thread": "main", "author": "ana@x.test", "ts": 1700000000000.0, "text": "oi"},
                {"id": 3, "thread": "e1", "author": "ana@x.test", "ts": 1700000001000.0, "text": "feito", "kind": "agent", "via": "claude-2", "tag": "done", "reply_to": 1, "sent_via": "cli"}
            ],
            "origins": [{"id": 1, "thread": "main", "author": "ana@x.test", "ts": 1700000000000.0, "text": "oi"}],
            "epics": [{"id": "e1", "title": "Épico", "tasks": [{"id": "t1", "title": "a", "done": true, "status": "done", "owner": "ana@x.test"}], "from_msg": 1}],
            "online": ["ana@x.test"], "full": ["e1"]
        }))
        .unwrap()
    }

    /// A room where Ana asked in main (msg 10) and her agent took the work to the open thread "e2" (msg 11), which
    /// came from another message (20): the web's threadWorkers/movedWorkers case. `T` is the request's time.
    const T: i64 = 1_700_000_000_000;
    fn moved_room(ack_status: &str, ack_ts: i64, agent_post: i64, e2: Value) -> crate::api::Room {
        let w: Wire = serde_json::from_value(json!({
            "me": "ana@x.test", "book": {"title": "Sala"}, "names": {"ana@x.test": "Ana"},
            "messages": [
                {"id": 10, "thread": "main", "author": "ana@x.test", "ts": T as f64, "text": "faz o deploy da e2"},
                {"id": 20, "thread": "main", "author": "ana@x.test", "ts": (T - 60_000) as f64, "text": "e2"},
                {"id": 11, "thread": "e2", "author": "ana@x.test", "ts": agent_post as f64, "text": "começando", "kind": "agent", "via": "claude", "sent_via": "cli"}
            ],
            "epics": [e2],
            "acks": [{"msg_id": 10, "agent": "a1", "email": "ana@x.test", "who": "claude-opus-5-5", "name": "claude", "status": ack_status, "ts": ack_ts}],
            "online": ["ana@x.test"]
        }))
        .unwrap();
        w.room("r1", &HashSet::new(), true, "e2")
    }
    fn open_e2() -> Value {
        json!({"id": "e2", "title": "Deploy", "tasks": [], "from_msg": 20})
    }

    /// Work taken from main to a thread keeps the thread's working card while its ack is fresh, as the web's
    /// movedWorkers does: before, the desktop dropped it 3 minutes after the agent's last post there.
    #[test]
    fn a_thread_shows_work_moved_to_it_from_main() {
        use crate::live_ui::workers_at;
        let room = moved_room("doing", T + 1_000, T + 2_000, open_e2());
        let now = T + 10 * 60_000; // the agent's post is 10 min old: the 3-minute fallback alone would say no one
        let w = workers_at(&room, "e2", now);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].label.contains("claude") && w[0].label.contains("Ana"), "{}", w[0].label);
        assert_eq!(w[0].epic, None, "in the thread itself, no \"in <thread>\"");
        // main names the thread the work went to
        let m = workers_at(&room, "main", now);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].epic.as_ref().map(|e| e.0.as_str()), Some("e2"));
        // 20 min without activity: stalled, on main and in the thread (the web's rule)
        assert!(workers_at(&room, "e2", T + 1_000 + 20 * 60_000).is_empty());
        assert!(workers_at(&room, "main", T + 1_000 + 20 * 60_000).is_empty());
        // an archived thread that isn't done still shows who works in it (web: only `done` empties it)
        let archived = moved_room("doing", T + 1_000, T + 2_000, json!({"id": "e2", "title": "Deploy", "tasks": [], "from_msg": 20, "archived": true, "done": false}));
        assert_eq!(workers_at(&archived, "e2", now).len(), 1);
        let done = moved_room("doing", T + 1_000, T + 2_000, json!({"id": "e2", "title": "Deploy", "tasks": [], "from_msg": 20, "done": true}));
        assert!(workers_at(&done, "e2", now).is_empty());
    }

    /// Gimenes (deco.chat thread 0865958b): "bot-b139a2252ca7c314's dex is working on this". A bot at work is named by its
    /// own name; a person's agent keeps its person.
    #[test]
    fn a_bot_at_work_is_named_by_its_own_name() {
        use crate::live_ui::workers_at;
        let bot = "bot-b139a2252ca7c314@channel.invalid";
        let w: Wire = serde_json::from_value(json!({
            "me": "ana@x.test", "book": {"title": "Sala"}, "names": {"ana@x.test": "Ana"},
            "messages": [{"id": 10, "thread": "main", "author": "ana@x.test", "ts": T as f64, "text": "@dex responde aqui"}],
            "epics": [],
            "acks": [
                {"msg_id": 10, "agent": "a_dex", "email": bot, "who": "channel", "name": "dex", "status": "doing", "ts": T + 1_000},
                {"msg_id": 10, "agent": "a1", "email": "ana@x.test", "who": "claude-opus-5-5", "name": "claude", "status": "doing", "ts": T + 1_000}
            ],
            "online": ["ana@x.test"]
        }))
        .unwrap();
        let room = w.room("r1", &HashSet::new(), true, "main");
        let mut labels: Vec<String> = workers_at(&room, "main", T + 60_000).into_iter().map(|w| w.label).collect();
        labels.sort_by_key(|l| l.contains("Ana"));
        assert_eq!(labels.len(), 2, "{labels:?}");
        assert_eq!(labels[0], "dex");
        assert!(labels[1].contains("claude") && labels[1].contains("Ana"), "{}", labels[1]);
        // the bar's words for the bot alone (main.rs working_banner: "{names} {verb}")
        assert_eq!(format!("{} {}", labels[0], crate::i18n::tr_in(true, "está trabalhando nisso")), "dex is working on this");
        assert!(labels.iter().all(|l| !l.contains("bot-")), "{labels:?}");
    }

    /// The moved work marked done: the agent's recent post in the thread no longer reads as work (web movedFinished).
    #[test]
    fn moved_work_marked_done_ends_the_threads_card() {
        use crate::live_ui::workers_at;
        let room = moved_room("done", T + 1_000, T + 2_000, open_e2());
        assert!(workers_at(&room, "e2", T + 60_000).is_empty(), "a post 1 min old, but the work it came from is done");
        // with no ack at all, the thread's fresh agent post still shows (the 3-minute fallback)
        let mut room = moved_room("done", T + 1_000, T + 2_000, open_e2());
        room.live.as_mut().unwrap().acks.clear();
        assert_eq!(workers_at(&room, "e2", T + 60_000).len(), 1);
        assert!(workers_at(&room, "e2", T + 2_000 + 3 * 60_000).is_empty());
    }

    /// A doing ack on a thread's own message: shown for 20 min after its last bump (the server bumps `ts` on each post
    /// of the agent's human), then stalled; a later ackRows bump brings it back.
    #[test]
    fn a_doing_ack_is_work_for_20_minutes_after_its_last_bump() {
        use crate::live_ui::workers_at;
        let mut w: Wire = serde_json::from_value(json!({
            "me": "ana@x.test", "book": {"title": "Sala"}, "names": {"ana@x.test": "Ana"},
            "messages": [{"id": 30, "thread": "e3", "author": "ana@x.test", "ts": T as f64, "text": "corrige o login"}],
            "epics": [{"id": "e3", "title": "Login", "tasks": [], "from_msg": 29}],
            "acks": [{"msg_id": 30, "agent": "a1", "email": "ana@x.test", "who": "claude-opus-5-5", "name": "claude", "status": "doing", "ts": T}],
            "online": ["ana@x.test"]
        }))
        .unwrap();
        let room = w.room("r1", &HashSet::new(), true, "e3");
        assert_eq!(workers_at(&room, "e3", T + 19 * 60_000).len(), 1);
        assert!(workers_at(&room, "e3", T + 20 * 60_000).is_empty());
        let mut done = HashSet::new();
        w.apply("ackRows", &json!({"acks": [{"msg_id": 30, "agent": "a1", "email": "ana@x.test", "who": "claude-opus-5-5", "name": "claude", "status": "doing", "ts": T + 15 * 60_000}]}), &mut done);
        let room = w.room("r1", &done, true, "e3");
        assert_eq!(workers_at(&room, "e3", T + 30 * 60_000).len(), 1, "bumped at 15 min: fresh until 35");
    }

    #[test]
    fn an_agents_model_joins_the_via_line_when_its_name_is_its_own() {
        let mut w = wire();
        let mut done = HashSet::new();
        let m = json!({"m": {"id": 7, "thread": "main", "author": "ana@x.test", "ts": 1700000002000.0, "text": "ok", "kind": "agent",
            "via": "deco-chat CLI · Claude Opus 5.5", "agent_name": "claude-2", "sent_via": "cli"}});
        assert!(w.apply("msg", &m, &mut done));
        let r = w.room("r1", &w.full.iter().cloned().collect(), true, "main");
        let a = r.messages.iter().find(|m| m.id == 7).unwrap();
        assert_eq!(a.via.as_deref(), Some("claude-2"), "the name line: its @name");
        assert_eq!(a.agent_model.as_deref(), Some("deco-chat CLI · Claude Opus 5.5"));
        assert_eq!(crate::api::sent_via_text(a.sent_via.as_deref(), a.agent_model.as_deref()).as_deref(), Some("Decochat CLI · Claude Opus 5.5"));
        // a person's message never carries a model, even with a via
        let p = json!({"m": {"id": 8, "thread": "main", "author": "ana@x.test", "ts": 1700000003000.0, "text": "oi", "via": "car", "agent_name": "x", "sent_via": "ios"}});
        assert!(w.apply("msg", &p, &mut done));
        let r = w.room("r1", &w.full.iter().cloned().collect(), true, "main");
        let h = r.messages.iter().find(|m| m.id == 8).unwrap();
        assert_eq!((h.sent_via.as_deref(), h.agent_model.as_deref()), (Some("ios"), None));
    }

    #[test]
    fn a_webhooks_and_a_channel_bots_lines_are_bots_with_their_own_picture() {
        let mut w = wire();
        let mut done = HashSet::new();
        let hook = json!({"m": {"id": 9, "thread": "main", "author": "hook-h1@webhook.invalid", "ts": 1700000004000.0, "text": "deploy ok",
            "kind": "agent", "agent_kind": "webhook", "agent_name": "CI", "agent_id": "a_hook 1"}});
        let bot = json!({"m": {"id": 10, "thread": "main", "author": "bot-0123456789abcdef@channel.invalid", "ts": 1700000005000.0,
            "text": "oi do slack", "kind": "agent", "agent_kind": "channel", "agent_name": "Slack"}});
        let odd = json!({"m": {"id": 11, "thread": "main", "author": "bot-x@channel.invalid", "ts": 1700000006000.0, "text": "?",
            "kind": "agent", "agent_kind": "channel"}});
        for m in [&hook, &bot, &odd] {
            assert!(w.apply("msg", m, &mut done));
        }
        let r = w.room("r1", &w.full.iter().cloned().collect(), true, "main");
        let get = |id: i64| r.messages.iter().find(|m| m.id == id).unwrap();
        assert_eq!(get(9).bot.as_ref().unwrap().picture.as_deref(), Some("hook-avatar/a_hook%201"), "by its agent id");
        assert_eq!(get(9).via.as_deref(), Some("CI"), "its own name on the name line");
        assert_eq!(get(10).bot.as_ref().unwrap().picture.as_deref(), Some("bot-avatar/0123456789abcdef"), "by the id in its email");
        assert_eq!(get(11).bot, Some(crate::api::Bot { picture: None }), "no id: the default tile");
        assert_eq!(r.messages[1].bot, None, "an agent's line is no bot's");
        // a reply to a bot quotes it by its name, not its internal email
        for (id, to, name) in [(12, 9, "CI"), (13, 10, "Slack"), (14, 11, "Webhook")] {
            let re = json!({"m": {"id": id, "thread": "main", "author": "ana@x.test", "ts": 1700000007000.0, "text": "vi", "reply_to": to}});
            assert!(w.apply("msg", &re, &mut done));
            let r = w.room("r1", &w.full.iter().cloned().collect(), true, "main");
            let from = r.messages.iter().find(|m| m.id == id).unwrap().reply_quote.as_ref().unwrap()["from"].as_str().unwrap().to_string();
            assert!(from.starts_with(&format!("{name} <")), "{from}");
        }
    }

    #[test]
    fn the_thread_list_is_known_once_the_room_sent_it() {
        let known = |w: &Wire| w.room("r1", &HashSet::new(), true, "main").live.unwrap().threads_known;
        let mut w = wire();
        assert!(!known(&w), "set where the state is read, not by serde");
        let mut done = HashSet::new();
        w.apply("epics", &json!({"epics": []}), &mut done);
        assert!(known(&w));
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
        assert_eq!(a.sent_via.as_deref(), Some("cli"), "sent_via is its own field, beside the agent's via");
        assert_eq!(r.messages[0].sent_via, None, "a server without sent_via");
        assert_eq!(a.agent_model, None, "no agent_name: its name line already shows the model (via)");
        assert_eq!(a.epic_id.as_deref(), Some("e1"));
        assert_eq!(a.reply_quote.as_ref().unwrap()["text"], "oi");
        assert_eq!(r.epics[0].from_message_id, Some(1));
        assert_eq!(r.epics[0].tasks[0].owner.as_deref(), Some("Ana <ana@x.test>"));
        assert!(r.live.as_ref().unwrap().complete.contains("e1"));
    }

    #[test]
    fn the_thread_you_read_stays_read_after_you_leave_it() {
        let mut v = View::new("r1".into(), false);
        v.wire = Some(wire());
        v.thread = "e1".into(); // opened (In::Thread)
        let line = |id: i64| json!({"t": "msg", "m": {"id": id, "thread": "e1", "author": "bia@x.test", "ts": 1700000002000.0, "text": "nova"}});
        assert!(v.apply("msg", &line(4)));
        v.read(json!({"me": "ana@x.test", "book": {"title": "Sala"}, "unread": ["e1"]})).unwrap();
        v.thread = "main".into(); // left for another thread
        v.read_shown();
        let r = v.room(true).unwrap();
        assert!(!r.live.unwrap().unread.contains("e1"), "a line that came while e1 was on screen, or a state read before thread.open, is no news after you leave it");
        // a warm room is not read: its lines stay news
        let mut p = View::new("r2".into(), true);
        p.wire = Some(wire());
        p.apply("msg", &line(5));
        assert!(p.room(true).unwrap().live.unwrap().unread.contains("e1"));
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

    /// A thread deleted or renamed by someone else comes as `epicsPatch` (no event of its own, shared/room.ts): out of
    /// `order` it leaves the list, a new title in `changed` replaces the old; `can_kill` is read from the wire.
    #[test]
    fn another_persons_delete_and_rename_come_as_epics_patch() {
        let mut w = wire();
        let mut done = HashSet::new();
        w.apply("epicsPatch", &json!({"changed": [{"id": "e2", "title": "Outra", "tasks": [], "can_kill": ["bia@x.test"]}], "order": ["e2", "e1"]}), &mut done);
        let r = w.room("r1", &done, true, "main");
        assert_eq!(r.epics.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["e2", "e1"]);
        assert_eq!(r.epics[0].can_kill.as_deref(), Some(&["bia@x.test".to_string()][..]));
        assert_eq!(r.epics[1].can_kill, None, "absent: only its owner");
        // renamed elsewhere
        w.apply("epicsPatch", &json!({"changed": [{"id": "e1", "title": "Épico renomeado", "tasks": []}], "order": ["e2", "e1"]}), &mut done);
        assert_eq!(w.room("r1", &done, true, "main").epics[1].title, "Épico renomeado");
        // deleted elsewhere: out of the order, out of the list
        w.apply("epicsPatch", &json!({"changed": [], "order": ["e1"]}), &mut done);
        assert_eq!(w.room("r1", &done, true, "main").epics.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["e1"]);
    }

    /// The commands whose answers go back to their thread (thread_actions.rs): delete, restore and rename only.
    #[test]
    fn a_threads_delete_restore_and_rename_answer_by_their_thread() {
        assert_eq!(epic_answer(&json!({"t": "epic.kill", "id": "e1", "via": "menu"})).as_deref(), Some("e1"));
        assert_eq!(epic_answer(&json!({"t": "epic.restore", "id": "e1"})).as_deref(), Some("e1"));
        assert_eq!(epic_answer(&json!({"t": "epic.rename", "id": "e1", "title": "x"})).as_deref(), Some("e1"));
        assert_eq!(epic_answer(&json!({"t": "epic.status", "id": "e1", "status": "done"})), None, "its own path, as before");
        assert_eq!(epic_answer(&json!({"t": "msg", "thread": "e1"})), None);
    }

    /// Dispensar notificações (shared/replica/reduce.ts `threadFollow`): the state's list and each change of it.
    #[test]
    fn a_dismissed_thread_is_never_unread() {
        let mut w = Wire { dismissed: serde_json::from_value::<Wire>(json!({"me": "ana@x.test", "book": {"title": "Sala"}, "messages": [], "epics": [], "dismissedThreads": ["e2"]})).unwrap().dismissed, ..wire() };
        let mut done = HashSet::new();
        let line = |id: i64, thread: &str| json!({"m": {"id": id, "thread": thread, "author": "bia@x.test", "ts": 1700000002000.0, "text": "oi"}});
        assert!(w.apply("msg", &line(10, "e2"), &mut done));
        assert!(w.unread.is_empty(), "dismissed: a new line leaves it read");
        w.apply("msg", &line(11, "e1"), &mut done);
        assert_eq!(w.unread, ["e1"]);
        assert!(w.apply("threadFollow", &json!({"dismissed": ["e1", "e2"]}), &mut done));
        assert!(w.unread.is_empty(), "dismissing reads it");
        let seen = w.room("r", &done, true, "main");
        assert!(seen.dismissed("e1") && seen.dismissed("e2") && !seen.dismissed("main"));
        // you are mentioned there again: off the list, and unread
        w.apply("threadFollow", &json!({"dismissed": ["e2"], "unread": "e1"}), &mut done);
        assert_eq!((w.dismissed.clone(), w.unread.clone()), (vec!["e2".to_string()], vec!["e1".to_string()]));
        assert_eq!(epic_answer(&json!({"t": "thread.dismiss", "id": "e1", "client_id": "a1b2c3d4"})).as_deref(), Some("e1"), "answered by its notice, not the banner");
    }

    /// "Aprovar sempre": your rules come with the state and, whole, in each `approveRules`; none from a server without them.
    #[test]
    fn your_approve_rules_follow_the_room() {
        let mut done = HashSet::new();
        let mut w = wire();
        assert_eq!(w.room("r1", &done, true, "main").live.unwrap().approve_rules, None);
        w.apply("approveRules", &json!({"rules": [{"tool": "navigate", "host": "a.test", "hits": 2}]}), &mut done);
        let rules = w.room("r1", &done, true, "main").live.unwrap().approve_rules.unwrap();
        assert_eq!(crate::asks::Rule::saved(&rules[0]).map(|r| (r.0.text(), r.1)), Some((crate::i18n::trf("{tool} em {host}", &[("tool", "navigate"), ("host", "a.test")]), 2)));
        w.apply("approveRules", &json!({"rules": []}), &mut done);
        assert_eq!(w.room("r1", &done, true, "main").live.unwrap().approve_rules, Some(vec![]));
    }

    /// A question answered or closed elsewhere leaves the composer's place as the room says so; your answer to one that
    /// is not loaded is no message.
    #[test]
    fn a_question_answered_elsewhere_leaves() {
        let mut done = HashSet::new();
        let mut w = wire();
        let now = crate::live_ui::now_ms();
        w.members = vec!["ana@x.test".into()];
        let ask = |id: i64| json!({"m": {"id": id, "thread": "main", "author": "ana@x.test", "ts": now, "kind": "agent",
            "text": "⏸ Seu Claude pede permissão: **Bash**\n`ls`", "choices": "{\"options\":[\"Aprovar\",\"Negar\"]}"}});
        w.apply("msg", &ask(10), &mut done);
        w.apply("msg", &ask(11), &mut done);
        let open = |w: &Wire| crate::asks::thread(&w.room("r1", &HashSet::new(), true, "main"), "main", now).open.iter().map(|a| a.id).collect::<Vec<_>>();
        assert_eq!(open(&w), [10, 11]);
        w.apply("closed", &json!({"id": 10, "choices": "{\"options\":[\"Aprovar\",\"Negar\"],\"closed\":\"dismissed\"}"}), &mut done);
        assert_eq!(open(&w), [11]);
        w.apply("msg", &json!({"m": {"id": 12, "thread": "main", "author": "ana@x.test", "ts": now, "text": "Aprovar", "reply_to": 11}}), &mut done);
        assert!(open(&w).is_empty());
        w.apply("msg", &json!({"m": {"id": 13, "thread": "main", "author": "ana@x.test", "ts": now, "text": "Aprovar", "reply_to": 2, "answers_ask": true}}), &mut done);
        w.apply("msg", &json!({"m": {"id": 14, "thread": "main", "author": "ana@x.test", "ts": now, "text": "ok", "reply_to": 2}}), &mut done);
        let ids: Vec<i64> = w.room("r1", &done, true, "main").messages.iter().map(|m| m.id).collect();
        assert!(!ids.contains(&13) && ids.contains(&14), "{ids:?}");
    }

    /// `msg.history`'s answer (the owner's dialog): the versions by message id, each answer numbered after the last
    /// (a dialog opened later shows only an answer newer than itself), none kept without an id.
    #[test]
    fn history_lands_by_message() {
        let mut w = wire();
        let mut done = HashSet::new();
        let asked = history_seq();
        let v = json!({"id": 4, "versions": [{"kind": "edit", "text": "antes", "files": [], "by": "ana@x.test", "ts": 1}]});
        w.apply("history", &v, &mut done);
        assert_eq!(w.history[&4].1[0]["text"], "antes");
        assert!(w.history[&4].0 > asked, "an answer after the ask is newer than it");
        w.apply("history", &json!({"id": 5}), &mut done);
        assert!(w.history[&5].1.is_empty(), "no versions yet is an empty list, not Carregando…");
        assert!(w.history[&5].0 > w.history[&4].0);
        w.apply("history", &json!({"id": 6.0, "versions": []}), &mut done);
        assert!(w.history.contains_key(&6), "a float id still names its message");
        w.apply("history", &json!({"versions": []}), &mut done);
        assert!(!w.history.contains_key(&-1), "no id: dropped");
        // an upload (a re-uploaded app) comes first in the room's files, which the app checks its apps against
        w.files = vec![json!({"id": "a1", "name": "apps/x.html"})];
        assert!(w.apply("fileAdd", &json!({"file": {"id": "a2", "name": "apps/x.html"}}), &mut done));
        let files = w.room("r", &done, true, "main").live.unwrap().files;
        assert_eq!(crate::apps::app_file(&files, "x").as_deref(), Some("a2"));
    }

    /// The room's file index (shared/replica/reduce.ts): the state's short list, the whole one `files.get` answers (a
    /// reminder's file is in no message), an upload counted once, a deleted file gone.
    #[test]
    fn the_rooms_files_are_its_index_not_its_messages() {
        let mut w: Wire = serde_json::from_value(json!({"me": "ana@x.test", "files": [{"id": "a", "name": "capa.png", "ts": 1}], "filesN": 3})).unwrap();
        let mut done = HashSet::new();
        let live = |w: &Wire, done: &HashSet<String>| w.room("r", done, true, "main").live.unwrap();
        let l = live(&w, &done);
        assert_eq!((l.files.len(), l.files_n, l.files_all), (1, Some(3), false));
        w.apply("files", &json!({"files": [{"id": "c", "name": "reminders/resumo.md", "ts": 3}, {"id": "b", "name": "notas.txt", "ts": 2}, {"id": "a", "name": "capa.png", "ts": 1}]}), &mut done);
        let l = live(&w, &done);
        assert_eq!((l.files.len(), l.files_n, l.files_all), (3, Some(3), true));
        assert!(l.files.iter().any(|f| f["name"] == "reminders/resumo.md"));
        for _ in 0..2 {
            w.apply("fileAdd", &json!({"file": {"id": "d", "name": "d.pdf", "ts": 4}}), &mut done); // the same upload, told twice
        }
        let l = live(&w, &done);
        assert_eq!((l.files.len(), l.files_n), (4, Some(4)));
        assert!(w.apply("filesPatch", &json!({"changed": [{"id": "a", "name": "capa-2.png", "ts": 9}], "removed": ["b"], "filesN": 3}), &mut done));
        let l = live(&w, &done);
        assert_eq!(l.files.iter().map(|f| f["id"].as_str().unwrap()).collect::<Vec<_>>(), ["a", "d", "c"]);
        assert_eq!(l.files_n, Some(3));
    }

    #[test]
    fn messages_read_by_id_land_as_they_are_now() {
        let mut w = wire();
        let m = |v: Value| serde_json::from_value::<WMsg>(v).unwrap();
        // an edit of a line here replaces every field (also in origins); edited stays as the server says
        assert!(w.upsert(m(json!({"id": 1, "thread": "main", "author": "ana@x.test", "ts": 1.0, "text": "oi!", "reactions": {"👍": ["bia@x.test"]}})), false));
        let one = w.messages.iter().find(|x| x.id == 1).unwrap();
        assert!(one.text == "oi!" && one.edited.is_none() && one.reactions.is_some());
        assert_eq!(w.origins[0].text, "oi!");
        // a new line from someone else: in id order, its thread unread; an edit of a line not here adds nothing
        assert!(w.upsert(m(json!({"id": 2, "thread": "e1", "author": "bia@x.test", "ts": 2.0, "text": "nova"})), true));
        assert_eq!(w.messages.iter().map(|x| x.id).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(w.unread, ["e1"]);
        assert!(!w.upsert(m(json!({"id": -5, "thread": "main", "author": "bia@x.test", "ts": 0.0, "text": "velha"})), false));
        // a delete read later wins, whatever order the notices came in
        assert!(w.upsert(m(json!({"id": 2, "thread": "e1", "author": "bia@x.test", "ts": 2.0, "text": "", "deleted": 9.0})), true));
        assert!(w.room("r1", &HashSet::new(), true, "main").messages.iter().any(|x| x.id == 2 && x.deleted));
    }

    #[test]
    fn replayed_notices_are_one_read_per_room() {
        let mut q = vec![];
        queue_ids(&mut q, "a".into(), [5, 6].into_iter(), true);
        queue_ids(&mut q, "b".into(), [1].into_iter(), false);
        queue_ids(&mut q, "a".into(), [6, 7].into_iter(), false); // 6 edited after it came: still new
        queue_ids(&mut q, "a".into(), [7].into_iter(), true);
        assert_eq!(q, [("a".to_string(), vec![(5, true), (6, true), (7, true)]), ("b".to_string(), vec![(1, false)])]);
    }

    #[test]
    fn a_read_again_keeps_older_pages_and_other_docs() {
        let mut old = wire();
        old.messages.insert(0, serde_json::from_value(json!({"id": -9, "thread": "main", "author": "ana@x.test", "ts": 0.0, "text": "antiga"})).unwrap());
        old.docs.insert("e7".into(), "doc do e7".into());
        old.doc_versions = Some(json!({"epic": "e1", "versions": []}));
        let new: Wire = serde_json::from_value(json!({"me": "ana@x.test", "messages": [{"id": 3, "thread": "e1", "author": "ana@x.test", "ts": 1.0, "text": "agora"}], "docs": {"e1": "novo"}})).unwrap();
        let w = new.merged(old);
        assert_eq!(w.messages.iter().map(|m| m.id).collect::<Vec<_>>(), [-9, 1, 3]);
        assert_eq!(w.messages.last().unwrap().text, "agora", "the server's copy wins");
        assert_eq!((w.docs["e1"].as_str(), w.docs["e7"].as_str()), ("novo", "doc do e7"));
        assert!(w.doc_versions.is_some());
    }

    /// The deprecated routes (decocms/chat#794) are built nowhere in the app: the open room, the warm rooms, the call
    /// and the person's channel speak `/realtime` and `POST /api/rpc`. Comments may name them; code may not.
    #[test]
    fn no_code_builds_a_deprecated_route() {
        let banned = [["/w", "s/"].concat(), ["/w", "s-me"].concat(), ["peek", "=1"].concat(), ["call", "=1"].concat(), ["?pe", "ek"].concat()];
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = vec![];
        for dir in ["src", "examples"] {
            for e in std::fs::read_dir(root.join(dir)).into_iter().flatten().flatten() {
                if e.path().extension().is_some_and(|x| x == "rs") {
                    files.push(e.path());
                }
            }
        }
        assert!(files.len() > 10, "the scan found the sources");
        let mut hits = vec![];
        for f in files {
            for (n, line) in std::fs::read_to_string(&f).unwrap().lines().enumerate() {
                // the code of the line: up to a `//` comment that starts it or follows a space (not a URL's `://`)
                let code = match line.match_indices("//").find(|(i, _)| *i == 0 || line[..*i].ends_with(char::is_whitespace)) {
                    Some((i, _)) => &line[..i],
                    None => line,
                };
                if let Some(b) = banned.iter().find(|b| code.contains(b.as_str())) {
                    hits.push(format!("{}:{}: {b}", f.display(), n + 1));
                }
            }
        }
        assert!(hits.is_empty(), "deprecated routes in code:\n{}", hits.join("\n"));
    }

    #[test]
    fn a_dm_is_never_a_room() {
        // the web's isDmId: "dm" + 20 lower hex; room ids are 12 hex
        assert!(is_dm_id("dm0123456789abcdef0123"));
        for id in ["", "dm", "0123456789ab", "dm0123456789abcdef012", "dm0123456789abcdef01234", "dm0123456789ABCDEF0123", "dmx123456789abcdef0123", "xm0123456789abcdef0123"] {
            assert!(!is_dm_id(id), "{id}");
        }
        // the rail's rooms leave out every DM: the flag (a number or true) or, without it, the id
        let books = vec![
            json!({"id": "0123456789ab", "title": "Sala"}),
            json!({"id": "dm0123456789abcdef0123", "title": "Pamela Lupatelli"}),
            json!({"id": "dmaaaaaaaaaaaaaaaaaaaa", "title": "Bia", "dm": 1}),
            json!({"id": "bbbbbbbbbbbb", "title": "Cau", "dm": true}),
        ];
        let r = rooms(&books, &HashMap::new(), &HashMap::new());
        assert_eq!(r.iter().map(|r| r.room_id.as_str()).collect::<Vec<_>>(), ["0123456789ab"]);
    }

    /// decocms/chat#1094: a group conversation (`group: 1`, `dm: 0`) is never on the rail; it comes as a group, with
    /// its unread and waits as any row.
    #[test]
    fn a_group_is_never_a_room() {
        let me = json!({"email": "ana@x.test", "people": [{"email": "bia@x.test", "name": "Bia Souza"}], "books": [
            {"id": "0123456789ab", "title": "Sala", "members": "ana@x.test,bia@x.test"},
            {"id": "aaaaaaaaaaaa", "title": "Bia e Cau", "group": 1, "dm": 0, "members": "ana@x.test,bia@x.test,cau@x.test",
             "updated_at": 40, "last_human_id": 6, "read_id": 2, "last_by": "bia@x.test", "last_by_name": "Bia Souza", "last_text": "oi"},
        ]});
        let books = me["books"].as_array().unwrap().clone();
        let needs = HashMap::from([("aaaaaaaaaaaa".to_string(), 1)]);
        let r = rooms(&books, &HashMap::new(), &needs);
        assert_eq!(r.iter().map(|r| r.room_id.as_str()).collect::<Vec<_>>(), ["0123456789ab"]);
        assert!(!r[0].group);
        let g = groups(&me, &HashMap::new(), &needs);
        assert_eq!(g.len(), 1);
        assert_eq!((g[0].room.room_id.as_str(), g[0].room.group, g[0].room.unread.as_deref(), g[0].room.new_messages, g[0].room.waits), ("aaaaaaaaaaaa", true, Some("human"), 4, 1));
        assert_eq!(g[0].names(), "Bia Souza, cau@x.test");
        // nor a DM: the DM list's own rows stay DMs only
        let (_, _, talked) = dms(&me, &HashMap::new(), &HashMap::new());
        assert!(talked.is_empty());
    }

    #[test]
    fn unread_as_the_web() {
        let books = vec![
            json!({"id": "a", "title": "A", "position": 1, "last_human_id": 9, "last_agent_id": 3, "read_id": 4}),
            json!({"id": "b", "title": "B", "position": 0, "last_human_id": 2, "last_agent_id": 7, "read_id": 2}),
            json!({"id": "c", "title": "C", "position": 2, "last_human_id": 5, "last_agent_id": 5, "read_id": 5}),
            json!({"id": "d", "title": "DM", "dm": 1, "last_human_id": 5, "read_id": 0}),
        ];
        let waits = vec![
            json!({"book_id": "a", "ref": "m12", "thread": "main"}),
            json!({"book_id": "a", "ref": "t3", "thread": "e3"}),
            json!({"book_id": "a", "ref": "umain", "thread": "main"}),
            json!({"book_id": "a", "ref": "ue5", "thread": "e5"}),
        ];
        let r = rooms(&books, &HashMap::from([("c".to_string(), 9)]), &needs_you(&Value::Null, &waits));
        assert_eq!(r.iter().map(|r| r.room_id.as_str()).collect::<Vec<_>>(), ["b", "a", "c"]);
        assert_eq!((r[0].unread.as_deref(), r[0].fresh), (Some("agent"), 0));
        assert_eq!((r[1].unread.as_deref(), r[1].fresh), (Some("human"), 5));
        assert_eq!(r[2].unread, None);
        assert_eq!((r[1].waits, r[0].waits), (2, 0), "a room's number counts its conversations unread for you (u…), not its asks or tasks");
    }

    /// The star (web FavoriteStar): /api/me's `favorite_at` (a time, or null when the room isn't a favorite).
    #[test]
    fn favorite_at_from_api_me() {
        let books = vec![json!({"id": "a", "title": "A", "favorite_at": 1765000000000.0}), json!({"id": "b", "title": "B", "favorite_at": null}), json!({"id": "c", "title": "C"})];
        let r = rooms(&books, &HashMap::new(), &HashMap::new());
        assert_eq!(r.iter().map(|r| r.favorite_at.is_some()).collect::<Vec<_>>(), [true, false, false]);
    }

    /// The rail tile's number as the web's needsYou (shared/needsYou.ts): /api/me's `counts` summed per room when sent,
    /// else one per thread with a `u` wait (two `u` in a thread still count 1); m, t, a, b, e never count.
    #[test]
    fn thread_counts_are_the_rooms_split_by_thread() {
        let counts = json!({"a": {"main": 1, "e1": 1, "e2": 0}, "b": {"e3": 1}});
        let got = thread_counts(&counts, &[]);
        assert_eq!(got["a"], HashMap::from([("main".to_string(), 1), ("e1".to_string(), 1)]));
        assert_eq!(got["b"]["e3"], 1);
        let summed: u32 = got["a"].values().sum();
        assert_eq!(Some(&summed), needs_you(&counts, &[]).get("a"), "a room's number is the sum of its threads'");
        let waits = [json!({"book_id": "a", "ref": "ue1", "thread": "e1"}), json!({"book_id": "a", "ref": "m3", "thread": "e2"})];
        assert_eq!(thread_counts(&Value::Null, &waits)["a"], HashMap::from([("e1".to_string(), 1)]), "an older server: its u waits");
    }

    #[test]
    fn needs_you_as_the_web() {
        let counts = json!({"a": {"main": 1, "e2": 1, "e9": 1}, "b": {"main": 0}, "c": {"e1": 140}});
        let got = needs_you(&counts, &[json!({"book_id": "z", "ref": "umain", "thread": "main"})]);
        assert_eq!(got, HashMap::from([("a".to_string(), 3), ("c".to_string(), 140)]), "the server's counts win, uncapped");
        let waits = [
            json!({"book_id": "a", "ref": "umain", "thread": "main"}),
            json!({"book_id": "a", "ref": "umain", "thread": "main"}),
            json!({"book_id": "a", "ref": "ue2", "thread": "e2"}),
            json!({"book_id": "b", "ref": "m4", "thread": "main"}),
            json!({"book_id": "b", "ref": "e7", "thread": "e7"}),
            json!({"book_id": "b", "ref": "a8", "thread": "e7"}),
        ];
        assert_eq!(needs_you(&Value::Null, &waits), HashMap::from([("a".to_string(), 2)]));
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
        let (own, own_ref, talked) = dms(&me, &HashMap::new(), &HashMap::new());
        assert_eq!(own, "dself");
        assert_eq!(own_ref.map(|r| r.last_activity), Some("50".into()), "your own DM's row has its time");
        let rows: Vec<_> = talked.iter().map(|(r, e)| (r.room_id.as_str(), r.title.as_str(), e.as_str())).collect();
        assert_eq!(rows, [("dcau", "cau@x.test", "cau@x.test"), ("dbia", "Bia Lima", "bia@x.test")], "newest first, named, no rooms, not yours");
        assert_eq!(talked[1].0.unread.as_deref(), Some("human"));
    }

    #[test]
    fn the_server_provided_channel_lists_with_conversations() {
        let channel = "ch0123456789abcdef0123";
        let me = json!({
            "email": "ana@x.test",
            "books": [
                {"id": channel, "title": "chat", "owner": "ana@x.test", "updated_at": 20, "last_human_id": 3},
                {"id": "dm0123456789abcdef0123", "dm": 1, "members": "ana@x.test,bia@x.test", "updated_at": 10},
                {"id": "ordinary", "title": "Sala", "updated_at": 40},
            ],
        });
        let seen = HashMap::new();
        let needs = HashMap::new();
        let (_, _, talked) = dms(&me, &seen, &needs);
        assert_eq!(talked.len(), 2);
        assert_eq!(talked[0].0.room_id, channel);
        assert_eq!(talked[0].0.title, "chat");
        assert_eq!(talked[0].1, "ai");
        assert_eq!(talked[0].0.unread.as_deref(), Some("human"));
        let ordinary = rooms(me["books"].as_array().unwrap(), &seen, &needs);
        assert_eq!(ordinary.len(), 1);
        assert_eq!(ordinary[0].room_id, "ordinary");
        assert!(dms(&json!({"email": "ana@x.test"}), &seen, &needs).2.is_empty());
    }

    #[test]
    fn unread_dms_as_the_web() {
        let me = json!({
            "email": "ana@x.test", "dm": "dself",
            "books": [
                {"id": "dself", "dm": 1, "members": "ana@x.test", "last_human_id": 9, "read_id": 1},
                {"id": "dbia", "dm": 1, "members": "ana@x.test,bia@x.test", "updated_at": 10, "last_human_id": 7, "read_id": 2},
                {"id": "dcau", "dm": 1, "members": "cau@x.test,ana@x.test", "updated_at": 30, "last_agent_id": 4, "read_id": 3},
                {"id": "ddan", "dm": 1, "members": "dan@x.test,ana@x.test", "updated_at": 40, "last_human_id": 5, "read_id": 5},
                {"id": "deva", "dm": 1, "members": "eva@x.test,ana@x.test", "updated_at": 20, "last_human_id": 6, "read_id": 1},
            ],
        });
        let seen = HashMap::from([("deva".to_string(), 6)]);
        let (_, _, talked) = dms(&me, &seen, &HashMap::new());
        let got: Vec<_> = unread_dms(&talked, None).iter().map(|(r, _)| (r.room_id.as_str(), r.new_messages)).collect();
        assert_eq!(got, [("dcau", 1), ("dbia", 5)], "newest first; only agents wrote = 1; read here (seen) or there = none; not Você");
        let got: Vec<_> = unread_dms(&talked, Some("dcau")).iter().map(|(r, _)| r.room_id.as_str()).collect();
        assert_eq!(got, ["dbia"], "not the open one");
    }
}
