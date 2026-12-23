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
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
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
/// The newest messages a room's saved copy keeps (shared/replica/storage.ts REPLICA_MAX_MESSAGES).
const SAVED_MESSAGES: usize = crate::rooms::MAX_MESSAGES;
/// How long warm rooms wait to be read while the room just opened has no state yet.
const PEEK_HOLD: Duration = Duration::from_secs(3);
/// The home's Inbox (`/api/inbox`, a fan-out over your 30 newest rooms): read again on a `me` change at most this
/// often while the home is open.
const INBOX_GAP: Duration = Duration::from_secs(3);
/// A "me" poke's /api/me read waits this long, so a burst of pokes is one read.
const ME_POKE_WAIT: Duration = Duration::from_millis(300);
/// And never starts sooner than this after the previous read started: a busy room pokes several times a second, and
/// each read after a poke is a new uncached run of the server's `meFor` on D1 (D1 overloaded on 2026-12-21; most of
/// /api/me came from this app, refetching every 300 ms + its round trip while the pokes went on).
const ME_GAP: Duration = Duration::from_millis(1500);
/// After a reconnect, /api/me waits a random 0..this: a deploy closes every socket at once, and the apps must not all
/// read /api/me in the same second (the web does the same, web/features/application/personal-channel.ts).
const ME_RECONNECT_SPREAD: Duration = Duration::from_secs(10);

/// When a "me" poke's /api/me read is due: a read already due stays; else ME_POKE_WAIT from now, and not before
/// ME_GAP after the last read started.
fn me_poke_due(now: Instant, due: Option<Instant>, last: Option<Instant>) -> Instant {
    due.unwrap_or_else(|| {
        let at = now + ME_POKE_WAIT;
        last.map_or(at, |l| at.max(l + ME_GAP))
    })
}

/// When an `alert`'s /api/me read is due (the banner's words): now, but not before ME_GAP after the last read started,
/// and never later than a read already due.
fn me_alert_due(now: Instant, due: Option<Instant>, last: Option<Instant>) -> Instant {
    let at = last.map_or(now, |l| now.max(l + ME_GAP));
    due.map_or(at, |d| d.min(at))
}

/// A random duration in [0, max): spreads what every client does at the same moment (a deploy) over `max`.
fn spread(max: Duration) -> Duration {
    let mut b = [0u8; 4];
    if getrandom::fill(&mut b).is_err() {
        return max / 2;
    }
    max.mul_f64(f64::from(u32::from_le_bytes(b)) / (f64::from(u32::MAX) + 1.0))
}

/// /api/me failing this long (and the socket not down: that is the chip's "Sem conexão") turns the connection chip on (snackbar.rs).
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

/// Numbers each `openSide`, so the app shows each one once (live.rs `openSide`, main.rs `reload_changed_apps`).
static OPEN_SIDE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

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
    pub owner: String,
    /// Archived for everyone (shared/room.ts BookMetaSchema `archived`, the `meta` event): when (ms) and the email of
    /// the member who did it. The room is read-only: the banner and the composer's place say so (web RoomScene).
    pub archived: Option<(i64, String)>,
    /// The room's decision log and reminders (shared/room.ts DecisionSchema, ReminderSchema), as sent.
    pub decisions: Vec<Value>,
    pub reminders: Vec<Value>,
    /// The threads the chat suggests (shared/room.ts SuggestionSchema; state `suggestions`, `suggestions` events).
    pub suggestions: Vec<Value>,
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
    /// The last `openSide` (an agent's `open_file` for this person): its number (`OPEN_SIDE_SEQ`), when it came, and
    /// the file. main.rs `reload_changed_apps` shows it beside the chat once, if it is fresh.
    pub open_side: Option<(u64, Instant, Value)>,
    /// The main thread's tasks (state `roomTasks`), in the server's order.
    pub room_tasks: Vec<crate::api::Task>,
}

impl Extra {
    /// The room's name for someone, else the email's local part (the web's `vb.name`).
    pub fn name(&self, email: &str) -> String {
        self.names.get(email).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| email.split('@').next().unwrap_or(email).to_string())
    }
}

/// An agent's read cursor in the room ("visto por"): `who` is the agent (model or client), `email` its person.
#[derive(Deserialize, Serialize, Clone, Debug, Default)]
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
#[derive(Deserialize, Serialize, Clone, Debug, Default)]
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
    /// The agent's `a_` id (absent on older acks): which of the room's agents it is, after a rename too.
    #[serde(default)]
    pub agent_id: Option<String>,
}

/// Which agent a row is: its @name here when it said it, else its model (the web's agentOf).
pub fn agent_of(name: &Option<String>, who: &str) -> String {
    name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| who.to_string())
}

// ---- the socket's shapes (shared/room.ts), only the fields drawn ----

#[derive(Deserialize, Serialize, Clone, Default)]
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
    /// The main thread's own tasks (state and `epics`/`epicsPatch` `roomTasks`): the chat's working block in main.
    #[serde(default, rename = "roomTasks")]
    room_tasks: Vec<WTask>,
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
    #[serde(default)]
    suggestions: Vec<Value>,
    #[serde(skip)]
    doc_versions: Option<Value>,
    #[serde(skip)]
    doc_version: Option<Value>,
    #[serde(skip)]
    history: HashMap<i64, (u64, Vec<Value>)>,
    #[serde(skip)]
    open_side: Option<(u64, Instant, Value)>,
    #[serde(default)]
    full: Vec<String>,
    /// Each thread's message count (state `counts`): an inbox row with none loaded says "N respostas".
    #[serde(default)]
    counts: HashMap<String, f64>,
    #[serde(default, rename = "countsAt")]
    counts_at: Option<f64>,
    /// The resume point (docs/replica.md, "The Room shape"): when the server built this state, the hash of its
    /// threads and its change-log position. A read again sends them back (`resume_of`) and gets only what changed.
    #[serde(default)]
    at: Option<f64>,
    #[serde(default)]
    eh: Option<String>,
    #[serde(default)]
    rev: Option<f64>,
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

#[derive(Deserialize, Serialize, Clone, Default)]
struct Book {
    #[serde(default)]
    title: String,
    #[serde(default)]
    owner: String,
    #[serde(default)]
    archived: Option<BookArchived>,
}

/// The room's `archived` (shared/roomArchive.ts RoomArchived).
#[derive(Deserialize, Serialize, Clone, Default, Debug, PartialEq)]
struct BookArchived {
    #[serde(default)]
    at: f64,
    #[serde(default)]
    by: String,
}

#[derive(Deserialize, Serialize, Clone)]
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

#[derive(Deserialize, Serialize, Clone)]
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
    /// A broadcast's thread in a DM (shared/room.ts `broadcast`); a wrong shape reads as none.
    #[serde(default, deserialize_with = "lenient")]
    broadcast: Option<crate::api::Broadcast>,
}

/// An optional field that never fails the whole state: a value of the wrong shape is None.
fn lenient<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<Option<T>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).ok())
}

#[derive(Deserialize, Serialize, Clone)]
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
    #[serde(default)]
    due: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    doing: Option<crate::api::Doing>,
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
            agent_id: m.agent_id.clone().filter(|a| !a.is_empty() && m.kind.as_deref() == Some("agent")),
            answers_ask: m.answers_ask == Some(true),
            mentions: m.refs.as_ref().and_then(|r| r["people"].as_array()).map(|l| l.iter().filter_map(|p| p["email"].as_str().map(String::from)).collect()),
            mention_agents: m.refs.as_ref().and_then(|r| r["agents"].as_array()).map(|l| l.iter().filter_map(|a| a["agent_id"].as_str().map(String::from)).collect()).unwrap_or_default(),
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
        let task = |t: &WTask| Task {
            id: t.id.clone(),
            title: t.title.clone(),
            done: t.done,
            owner: owner(&t.owner),
            status: t.status.clone().unwrap_or_default(),
            due: t.due.clone().filter(|d| !d.is_empty()),
            doing: t.doing.clone(),
        };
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
                    tasks: e.tasks.iter().map(task).collect(),
                    pinned: e.pinned.unwrap_or(false),
                    created: e.created,
                    last: e.last,
                    done: e.done.unwrap_or(false),
                    prod: e.prod.clone(),
                    can_kill: e.can_kill.clone(),
                    broadcast: e.broadcast.clone(),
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
                archived: self.book.archived.as_ref().map(|a| (a.at as i64, a.by.clone())),
                decisions: self.decisions.clone(),
                reminders: self.reminders.clone(),
                suggestions: self.suggestions.clone(),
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
                open_side: self.open_side.clone(),
                room_tasks: self.room_tasks.iter().map(task).collect(),
            }),
            state: None,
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
            "epics" => {
                (self.epics, self.epics_live) = (get(&p["epics"]).unwrap_or_default(), true);
                if let Some(t) = get(&p["roomTasks"]) {
                    self.room_tasks = t;
                }
            }
            "epicsPatch" => {
                if let Some(t) = get(&p["roomTasks"]) {
                    self.room_tasks = t;
                }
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
            "meta" => {
                // the room archived for everyone, or restored (null): the banner and the composer follow
                let archived = p.get("archived").map(|a| serde_json::from_value::<BookArchived>(a.clone()).ok());
                match (p["title"].as_str(), archived) {
                    (Some(t), a) => {
                        self.book.title = t.into();
                        if let Some(a) = a {
                            self.book.archived = a;
                        }
                    }
                    (None, Some(a)) => self.book.archived = a,
                    (None, None) => return false,
                }
            }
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
            // an agent's `open_file` for this person: the file beside the chat (web room-scope openSideFile)
            "openSide" => {
                let seq = OPEN_SIDE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                self.open_side = Some((seq, Instant::now(), p["file"].clone()));
            }
            "decisions" => self.decisions = get(&p["decisions"]).unwrap_or_default(),
            "reminders" => self.reminders = get(&p["reminders"]).unwrap_or_default(),
            "suggestions" => self.suggestions = get(&p["suggestions"]).unwrap_or_default(),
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

    /// The copy as this device keeps it between runs (shared/replica/storage.ts savedRoom, docs/replica.md "What is
    /// saved"): the server's state with its resume point (at/eh/rev), its newest `SAVED_MESSAGES` messages, and `full`
    /// without a thread that lost a message to the cut (its first open reads it again). `history` is not saved.
    fn saved(&self) -> Value {
        let mut w = self.clone();
        w.history.clear();
        w.messages.sort_by_key(|m| m.id);
        let n = w.messages.len();
        if n > SAVED_MESSAGES {
            let cut: HashSet<String> = w.messages.drain(..n - SAVED_MESSAGES).map(|m| m.thread).collect();
            w.full.retain(|t| !cut.contains(t));
        }
        serde_json::to_value(&w).unwrap_or(Value::Null)
    }

    /// A copy `saved` wrote (rooms.rs keeps it in the room's file): None when it isn't one (an older file, another
    /// shape), and the room reads whole.
    fn from_saved(v: &Value) -> Option<Wire> {
        let mut w: Wire = serde_json::from_value(v.clone()).ok()?;
        w.epics_live = v.get("epics").is_some();
        Some(w)
    }

    /// room.get's `resume` for this copy (shared/replica/sync.ts resumeOf): its newest message id, the state's clock,
    /// its threads' hash and its change-log position. None without a rev, a clock or a message: the room reads whole.
    fn resume_of(&self) -> Option<Value> {
        let since = self.messages.iter().map(|m| m.id).max()?;
        let (at, rev) = (self.at.filter(|a| *a != 0.0)?, self.rev?);
        let mut r = json!({"since": since, "at": at, "rev": rev});
        if let Some(eh) = self.eh.as_ref().filter(|e| !e.is_empty()) {
            r["eh"] = json!(eh);
        }
        Some(r)
    }

    /// A resumed read (`state` with `resume: true`) merged into the copy it resumed from (shared/replica/reduce.ts
    /// reduceRoom): messages and acks upserted by id, `epicsSame` keeps the threads, `epicsOrder` merges the changed
    /// ones in that order, `filesPatch` merges the changed and removed files, and a list the answer left out did not
    /// change (the copy keeps its own). `full` keeps only the threads this copy holds whole (`whole_threads`). `keys`:
    /// the answer's fields (`self` was read from them, each left out as its default).
    fn resumed(mut self, old: Wire, keys: &Map<String, Value>) -> Wire {
        let has = |k: &str| keys.contains_key(k);
        macro_rules! keep {
            ($($f:ident: $k:literal),* $(,)?) => {$(if !has($k) { self.$f = old.$f.clone(); })*};
        }
        keep!(me: "me", book: "book", origins: "origins", doc: "doc", online: "online", names: "names",
            handles: "handles", uids: "uids", members: "members", avatars: "avatars", pending: "pending",
            invited: "invited", declined: "declined", requests: "requests", receipts: "receipts", pins: "pins",
            files_n: "filesN", decisions: "decisions", reminders: "reminders", suggestions: "suggestions", counts: "counts", counts_at: "countsAt",
            at: "at", eh: "eh", rev: "rev", unread: "unread", dismissed: "dismissedThreads", for_you: "forYou",
            polls: "polls", approve_rules: "approveRules", full: "full", room_tasks: "roomTasks");
        // messages and acks: upserted by id
        let mut msgs: HashMap<i64, WMsg> = old.messages.iter().map(|m| (m.id, m.clone())).collect();
        msgs.extend(std::mem::take(&mut self.messages).into_iter().map(|m| (m.id, m)));
        self.messages = msgs.into_values().collect();
        self.messages.sort_by_key(|m| m.id);
        let fresh: HashSet<i64> = self.acks.iter().map(|a| a.msg_id).collect();
        let mut acks: Vec<Ack> = old.acks.iter().filter(|a| !fresh.contains(&a.msg_id)).cloned().collect();
        acks.append(&mut self.acks);
        self.acks = acks;
        // threads: the same, only the changed ones in the Book's order, or (a thread we lack) ours and no hash
        let order: Option<Vec<String>> = keys.get("epicsOrder").and_then(|o| serde_json::from_value(o.clone()).ok());
        if keys.get("epicsSame").is_some_and(|v| v == true) || !has("epics") {
            (self.epics, self.epics_live) = (old.epics.clone(), old.epics_live);
        } else if let Some(order) = order {
            let mut by_id: HashMap<String, WEpic> = old.epics.iter().map(|e| (e.id.clone(), e.clone())).collect();
            by_id.extend(std::mem::take(&mut self.epics).into_iter().map(|e| (e.id.clone(), e)));
            if order.iter().all(|id| by_id.contains_key(id)) {
                self.epics = order.iter().filter_map(|id| by_id.remove(id)).collect();
            } else {
                (self.epics, self.eh) = (old.epics.clone(), None);
            }
        }
        // files: a list that came is the short list again; else ours, with the patch merged in
        if has("files") {
            self.files_all = false;
        } else {
            (self.files, self.files_all) = (old.files.clone(), old.files_all);
            if let Some(patch) = keys.get("filesPatch") {
                let mut changed: Vec<Value> = patch["changed"].as_array().cloned().unwrap_or_default();
                let gone: Vec<Value> = patch["removed"].as_array().cloned().unwrap_or_default();
                self.files.retain(|f| !gone.contains(&f["id"]) && !changed.iter().any(|c| c["id"] == f["id"]));
                self.files.append(&mut changed);
                self.files.sort_by(|a, b| b["ts"].as_f64().unwrap_or(0.0).total_cmp(&a["ts"].as_f64().unwrap_or(0.0)));
            }
        }
        // what only this app had (as `merged`): other threads' docs, the doc bar's versions, the history
        for (k, v) in old.docs {
            self.docs.entry(k).or_insert(v);
        }
        self.doc_versions = self.doc_versions.or(old.doc_versions);
        self.doc_version = self.doc_version.or(old.doc_version);
        for (k, v) in old.history {
            self.history.entry(k).or_insert(v);
        }
        self.full = self.whole_threads();
        self
    }

    /// The threads of `full` this copy really holds whole (shared/replica/reduce.ts wholeThreads): at least `counts`
    /// of its messages up to `countsAt`. A thread with no count is not whole (its first open reads it once).
    fn whole_threads(&self) -> Vec<String> {
        let at = self.counts_at.unwrap_or(f64::INFINITY);
        let mut held: HashMap<&str, f64> = HashMap::new();
        for m in self.messages.iter().filter(|m| m.id as f64 <= at) {
            *held.entry(m.thread.as_str()).or_default() += 1.0;
        }
        self.full.iter().filter(|t| self.counts.get(*t).is_some_and(|c| held.get(t.as_str()).copied().unwrap_or(0.0) >= *c)).cloned().collect()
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

/// One thread of another room as the chat draws it, from its messages as the room sends them (Book.messageRows) and
/// the names of their authors: the smart Inbox triage's preview (triage_thread.rs, `POST
/// /api/smart-inbox/triage/thread`). None: the answer is not that shape.
pub fn preview_room(room_id: &str, title: &str, thread: &str, me: &str, messages: &Value, names: &Value) -> Option<Room> {
    let w: Wire = serde_json::from_value(serde_json::json!({
        "me": me,
        "book": {"title": title},
        "messages": messages,
        "names": names,
    }))
    .ok()?;
    Some(w.room(room_id, &HashSet::new(), false, thread))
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
            // the Inbox's row (decocms/chat#1460: a DM with chat once it has a line) and a legacy channel's: chat's
            if crate::inbox_chat::is_owner_only(id) {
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

/// Your own DM ("Você", web shared/state/facts.ts `ownDm`): a DM with you alone in it.
pub fn own_dm(b: &Value) -> bool {
    crate::api::is_flag(&b["dm"]) && crate::groups::members(b).iter().collect::<HashSet<_>>().len() <= 1
}

/// A DM's or room's row is unread (web shared/state/select.ts RoomRow `unread`, decocms/chat#1517): its red number
/// (`waits`), or news in its main, but in the one on screen (`here`). Its bold everywhere; a wait alone (a task, an ask)
/// is not: that shows only in its mark.
pub fn row_unread(r: &RoomRef, here: bool) -> bool {
    r.waits > 0 || (!here && r.unread.is_some())
}

/// The DMs the rail shows under Home (web AppNavigation `freshDms`, decocms/chat#1517): the DM list's unread rows
/// (`row_unread`), "Você" too (`own`: its news are your agents'), not the one open (`current`) nor the smart Inbox (the
/// cube, web `rowKind`), newest first. Each one's number is its row's red number (`waits`), none without one.
pub fn unread_dms(talked: &[(RoomRef, String)], own: Option<&RoomRef>, me: &str, current: Option<&str>) -> Vec<(RoomRef, String)> {
    let own = own.filter(|_| !me.is_empty()).map(|r| (RoomRef { title: crate::i18n::tr("Você").to_string(), ..r.clone() }, me.to_string()));
    let mut out: Vec<(RoomRef, String)> = own
        .into_iter()
        .chain(talked.iter().cloned())
        .filter(|(r, _)| row_unread(r, false) && Some(r.room_id.as_str()) != current && !crate::smart_inbox::is_id(&r.room_id))
        .collect();
    out.sort_by_key(|(r, _)| std::cmp::Reverse(r.last_activity.parse::<i64>().unwrap_or(0)));
    out
}

/// "Precisa de você" per room (web shared/needsYou.ts, waits/model.ts countsOf): the room's threads summed
/// (`thread_counts`), every thread. The app takes out the done and dismissed ones (`room_badge`, App::recount).
/// Asks (m), tasks (t), your Claude (a, b) and threads (e) are "Pra fazer" in the Inbox, not this number.
/// What an /api/me answer draws (the rail, the DMs and groups, the waits, the red numbers, the folders…): the network's
/// answer and the account's saved copy (`copy_outs`) draw through this one path.
fn me_outs(me: &Value, seen: &HashMap<String, i64>) -> Vec<Out> {
    let books = me["books"].as_array().cloned().unwrap_or_default();
    let waits = me["waits"].as_array().cloned().unwrap_or_default();
    let needs = needs_you(&me["counts"], &waits);
    let (own, own_ref, talked) = dms(me, seen, &needs);
    vec![
        Out::Waiting(waits.iter().filter_map(|w| serde_json::from_value(w.clone()).ok()).collect()),
        Out::Counts(thread_counts(&me["counts"], &waits)),
        { let (invites, requests, sent) = crate::invites::parse(me); Out::Invites(invites, requests, sent) },
        Out::Folders(me["folders"].as_array().map(|l| l.iter().filter_map(|f| serde_json::from_value(f.clone()).ok()).collect()).unwrap_or_default()),
        Out::Rooms(rooms(&books, seen, &needs)),
        Out::Contacts(contacts(me)),
        Out::Dms { own, own_ref, talked, groups: groups(me, seen, &needs), archived: me["archived_dms"].as_u64().unwrap_or(0) as u32 },
    ]
}

/// The account's copy saved on this device (main.rs `Cache`, web state/accountCache.ts, decocms/chat#1538), drawn
/// before the first /api/me answer: what that /api/me drew, and its Inbox threads as the list's first page, held in
/// that order until the network's page comes (`HomeInboxLoading`, decocms/chat#1516). No read point comes from it:
/// a saved /api/me has older read points than the room (web `openedReadPoint`), so its rooms have none
/// (`room_read_point` waits for the real answer).
pub fn copy_outs(me: &Value, threads: Option<&[crate::inbox::InboxThread]>) -> Vec<Out> {
    let unread = |r: &mut RoomRef| r.read_id = None;
    let mut outs = me_outs(me, &HashMap::new());
    for o in &mut outs {
        match o {
            Out::Rooms(rooms) => rooms.iter_mut().for_each(unread),
            Out::Dms { own_ref, talked, groups, .. } => {
                own_ref.iter_mut().for_each(unread);
                talked.iter_mut().for_each(|(r, _)| unread(r));
                groups.iter_mut().for_each(|g| unread(&mut g.room));
            }
            _ => {}
        }
    }
    // an Inbox not read yet (None) stays unknown: its first page draws when it comes
    if let Some(Ok(r)) = threads.map(|t| crate::inbox::parse_threads(json!({ "threads": t }), me)) {
        outs.push(Out::HomeInbox(Ok(r)));
        outs.push(Out::HomeInboxLoading);
    }
    outs
}

pub fn needs_you(counts: &Value, waits: &[Value]) -> HashMap<String, u32> {
    thread_counts(counts, waits).into_iter().map(|(room, threads)| (room, threads.values().sum::<u32>())).filter(|(_, n)| *n > 0).collect()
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

/// A conversation's red number counts while a list shows it (web shared/state/select.ts `counted`, decocms/chat#1509):
/// a room's main always; a thread only when it is not done nor dismissed (`hidden`: "room/thread", App::hidden_threads).
/// A done or dismissed thread is in no number, not even its room's.
pub fn counted(room: &str, thread: &str, hidden: &HashSet<String>) -> bool {
    thread == "main" || !hidden.contains(&format!("{room}/{thread}"))
}

/// The one count (web `badge(facts, {room})`): a room's red number as (its main, its counted threads). The room's
/// tile, row, link and closed folder show the two summed; the cube (web `"threads"`) sums the threads part, the Dock
/// and the window's title (web `"all"`) both.
pub fn room_badge(counts: &ThreadCounts, room: &str, hidden: &HashSet<String>) -> (u32, u32) {
    let Some(threads) = counts.get(room) else { return (0, 0) };
    let main = threads.get("main").copied().unwrap_or(0);
    let rest = threads.iter().filter(|(t, _)| t.as_str() != "main" && counted(room, t, hidden)).map(|(_, n)| *n).sum();
    (main, rest)
}

/// The conversation (room, thread) is read now (web root-room/session.ts `readNow`, waits/optimistic.ts `hideUnread`):
/// the socket's open, or a thread picked in the open room, reads it on the server, so its number and its `u<thread>`
/// wait go at once, before /api/me says so, and so do its mentions and asks of you (`m<id>`): the room's thread read
/// takes them (web intents.ts `read`, decocms/chat#1515). A suggestion ("pre:") is no thread. Returns how much the
/// room's number drops; the next /api/me read replaces all of it.
pub fn read_now(counts: &mut ThreadCounts, waits: &mut Vec<crate::api::Wait>, room: &str, thread: &str) -> u32 {
    if thread.starts_with("pre:") {
        return 0;
    }
    let unread = format!("u{thread}");
    waits.retain(|w| !(w.book_id == room && (w.r#ref == unread || (w.r#ref.starts_with('m') && w.thread == thread))));
    let Some(threads) = counts.get_mut(room) else { return 0 };
    let n = threads.remove(thread).unwrap_or(0);
    if threads.is_empty() {
        counts.remove(room);
    }
    n
}

/// The conversation (room, thread) marked unread for you ("Marcar como não lida", `POST /threads/<thread>/read
/// {read: false}`): the server adds a `u<thread>` wait, so /api/me counts it 1; drawn so at once. A number already
/// there stays. The next /api/me read replaces all of it.
pub fn unread_now(counts: &mut ThreadCounts, room: &str, thread: &str) {
    let n = counts.entry(room.to_string()).or_default().entry(thread.to_string()).or_default();
    *n = (*n).max(1);
}

/// One /api/me book as a list row: its unread state, waits (`needs`, needs_you), busy_until and call.
fn room_ref(b: &Value, seen: &HashMap<String, i64>, needs: &HashMap<String, u32>) -> RoomRef {
    let n = |k: &str| b[k].as_f64().unwrap_or(0.0) as i64;
    let id = b["id"].as_str().unwrap_or("").to_string();
    let read = n("read_id").max(seen.get(&id).copied().unwrap_or(0));
    let (human, agent) = (n("last_human_id"), n("last_agent_id"));
    // your own DM ("Você", web shared/state/facts.ts `ownDm`): only your agents write there, so only their news (a done
    // post, a reply to your message: `last_news_id`) is new for you, not every routine line of theirs (decocms/chat#1517)
    let unread = if own_dm(b) {
        (n("last_news_id") > read).then_some("agent")
    } else if human > read {
        Some("human")
    } else if agent > read {
        Some("agent")
    } else {
        None
    };
    RoomRef {
        title: b["title"].as_str().unwrap_or("").to_string(),
        last_activity: n("updated_at").to_string(),
        opened_at: b["opened_at"].as_f64().map(|t| t as i64),
        unread: unread.map(Into::into),
        fresh: if unread == Some("human") { (human.max(agent) - read).max(1) as u32 } else { 0 },
        read_id: b["read_id"].as_f64().map(|r| r as i64).or(seen.get(&id).copied()).map(|r| r.max(seen.get(&id).copied().unwrap_or(0))),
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
        agent_on: crate::api::is_flag(&b["agent_on"]),
        room_id: id,
        hidden: None,
    }
}

// ---- the transport: /realtime and POST /api/rpc ----

pub enum Out {
    Room(Room),
    Rooms(Vec<RoomRef>),
    /// An /api/me answer as it came, for the account's copy on this device (main.rs `Cache`).
    MeCopy(Value),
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
    /// A command (`Live::send`) that didn't go: its room, its method (`t`) and why (the session over, a refusal, the
    /// network).
    Failed(String, String, String),
    /// The answer to one of thread_actions.rs METHODS, by its thread: `failed` says why it didn't go (None: it did).
    /// These never come as `Failed`: the app says it in the words of the web, not as a banner.
    /// `revision`: a `thread.dismiss`'s `dismiss_revision`; `error`: the refusal's words (thread_actions.rs
    /// `error_text`, empty when it never left).
    Epic { room: String, method: String, id: String, failed: Option<crate::thread_actions::Failure>, revision: Option<i64>, error: String },
    /// `/realtime` `agents {book}`: that room's agents changed ("*" = all your rooms); People refetches them.
    Agents(String),
    /// /api/me's waits, all rooms: the cube's red number (AppNavigation `waiting`) is how many; notify.rs banners
    /// the new ones.
    Waiting(Vec<crate::api::Wait>),
    /// /api/me `counts` per room and thread (`thread_counts`): the red number on a thread's row in the room.
    Counts(ThreadCounts),
    /// /api/me's room invites and message requests waiting for your yes (invites.rs).
    Invites(Vec<crate::invites::Invite>, Vec<crate::invites::Request>, Vec<String>),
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
    /// The server's waits changed with the home open: its Inbox is read at once (right after), and the list keeps the
    /// order it drew until that page comes (web inbox.ts `phase` "loading", ThreadInbox `holding`, decocms/chat#1516).
    HomeInboxLoading,
    /// The Inbox's next page (`inbox_more`), or why it could not be read.
    HomeInboxMore(Result<crate::inbox::ThreadsPage, String>),
    /// The done threads for you (`inbox_done`), or why they could not be read.
    HomeInboxDone(Result<Vec<crate::inbox::InboxThread>, String>),
    /// Your open threads of every room, for the pinned rooms' hover list (`pins`, convos.rs), or why they could not be read.
    Pins(Result<Vec<crate::inbox::InboxThread>, String>),
    /// A room's Pra você from the server (`room_for_you`, room_for_you.rs), or why it could not be read.
    RoomForYou(crate::room_for_you::Read, Result<crate::inbox::ThreadsPage, String>),
    /// The home's open item: its room at its thread, a look of its own (`In::Work`).
    Work(Room),
    /// A room's call (call/mod.rs): its `call` event (`/realtime` live, for the rooms shown and the call you are in),
    /// `call.get`, or the `call` field of a `room.get` state (present only when the server has calls on).
    Call { book: String, call: crate::call::RoomCall },
    /// `/realtime` `ring` (shared/person.ts): a DM's call rings you, or that room's ring stopped (call/mod.rs
    /// `ring_notice` reads it), whichever room it is.
    Ring(Value),
    /// Someone types in a room's thread or stopped (`/realtime` live `typingStart` / `typingEnd`), or wrote a new
    /// message there, which ends their typing (`start` false). typing.rs keeps who shows.
    Typing { book: String, by: String, thread: String, start: bool, message: bool },
}

enum In {
    Open(String),
    /// The room's copy kept on this device (`Room::state`), sent before its `Open`: the first read resumes from it.
    Saved(String, Arc<Value>),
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
    /// Connect the socket again now when it is down (its backoff starts over).
    Reconnect,
    /// The home opened (read the Inbox now, and again on each change) or closed (stop).
    Home(bool),
    /// The window is seen (focused, not minimized) or not: `room.here`'s `visible`, sent at once when it changes.
    Visible(bool),
    /// The Inbox's next page, from this cursor (its list's foot came into view).
    InboxMore(String),
    /// The done threads (the Inbox's filter on Concluídas).
    InboxDone,
    /// The pinned rooms' hover list opened (convos.rs): your threads, once.
    Pins(&'static str),
    /// A room's Pra você: this page of `/api/inbox/threads?room=` (room_for_you.rs).
    RoomForYou(crate::room_for_you::Read),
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

    /// The room's copy this device kept (rooms.rs, `Room::state`), before its `open`: its first read resumes from it.
    pub fn saved(&self, room: &str, state: Arc<Value>) {
        let _ = self.tx.send(In::Saved(room.into(), state));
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

    /// The snackbar's "Tentar de novo" on "Sem conexão": a socket that is down connects now, not at its backoff.
    pub fn reconnect(&self) {
        let _ = self.tx.send(In::Reconnect);
    }

    /// The home opened (its Inbox is read now and on each `me` change) or closed.
    pub fn home(&self, open: bool) {
        let _ = self.tx.send(In::Home(open));
    }

    /// The window is seen (focused, not minimized) or not (web application/seen.ts `pageSeen`): not seen, the shown
    /// rooms say `room.here {visible: false}` (online, but nothing is read for you); seen again, they say it at once,
    /// and the room counts it as an open (decocms/chat#1502, Gimenes df22340d msg 3748).
    pub fn visible(&self, seen: bool) {
        let _ = self.tx.send(In::Visible(seen));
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

    /// A room's Pra você: a page of its threads for you (room_for_you.rs).
    pub fn room_for_you(&self, read: crate::room_for_you::Read) {
        let _ = self.tx.send(In::RoomForYou(read));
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
    /// look that reads its thread (the Inbox's open thread, web `?peek=1&reads=1`: opening it reads it); `visible`
    /// false: the window is not seen (unfocused, minimized), so the room keeps you online and reads nothing.
    Here { room: String, thread: String, here: bool, peek: bool, reads: bool, visible: bool },
    /// `room.command`; `report`: the UI hears it was taken (`Out::Done`).
    Command { room: String, cmd: Value, report: bool },
}

/// What a command's answer goes back to, for one of thread_actions.rs METHODS (its thread), actions.rs WAITED (its
/// message's id) or a `react` (its chip, "<message id> <emoji>": unconfirmed.rs Reactions).
pub fn epic_answer(cmd: &Value) -> Option<String> {
    let method = cmd["t"].as_str()?;
    if method == "react" {
        return Some(format!("{} {}", cmd["id"].as_i64()?, cmd["emoji"].as_str()?));
    }
    if crate::actions::WAITED.contains(&method) {
        return cmd["id"].as_i64().map(|id| id.to_string());
    }
    if crate::actions::POLL_WRITES.contains(&method) {
        return cmd["id"].as_str().map(String::from);
    }
    // a new poll: by its thread (composer.rs `poll_create_answered`)
    if method == "poll.create" {
        return cmd["thread"].as_str().map(String::from);
    }
    // a broadcast's "done" is not the sidebar's: its refusal keeps the banner
    if method == crate::thread_actions::STATUS && cmd["via"] == "broadcast" {
        return None;
    }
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
    /// A `thread.dismiss`'s `dismiss_revision`.
    revision: Option<i64>,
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

/// The commands on the sends' lane: the composer's sends, and a thread's creation (`epic`), so a message written in
/// a thread just made (Nova thread's first message, sent right after its `epic`) never reaches the room before the
/// thread does. On the other lane it could, and the room refused it ("unknown thread": "Esta thread não existe
/// mais."), leaving the thread with only its title (deco.chat thread f102795b, m7019).
fn on_sends_lane(cmd: &Value) -> bool {
    composer_send(cmd) || cmd["t"] == "epic"
}

impl Jobs {
    fn send(&self, j: Job) -> Result<(), ()> {
        match j {
            Job::Here { .. } => self.beats.send(j),
            Job::Command { ref cmd, .. } if on_sends_lane(cmd) => self.sends.send(j),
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
            let (out, revision) = match p.command_revision(&room, cmd) {
                Ok((events, revision)) => (Ok(events), revision),
                Err(e) => (Err(e), None),
            };
            if let Some(c) = &client_id {
                let ms = t.elapsed().as_millis();
                match &out {
                    Err(e) => eprintln!("send: {room} {c}: failed after {ms} ms: {e:#}"),
                    Ok(_) if t.elapsed() >= crate::outbox::SLOW_SEND => eprintln!("send: {room} {c}: ok after {ms} ms (slow)"),
                    Ok(_) => {}
                }
            }
            if tx.send(Answer { room, method, report, client_id, epic, out, revision }).is_err() {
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
            let Job::Here { room, thread, here, peek, reads, visible } = job else { continue };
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
            // only when false, as the web's dataflow.ts: an old server ignores it, no field means seen
            if !visible {
                params["visible"] = json!(false);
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

/// web shared/sessionEnd.ts `SESSION_ENDED`: the server closes the app's socket with it once the session is past its end.
const SESSION_ENDED: u16 = 4401;

fn session_end_close(code: u16) -> bool {
    code == SESSION_ENDED
}

/// `/realtime` and its reconnect schedule: backoff 1 s doubling to 30 s, reset by any frame.
struct Link {
    sock: Option<Socket>,
    retry_at: Instant,
    backoff: Duration,
    fails: u32,
    pinged: Instant,
    /// The server closed it with 4401 (shared/sessionEnd.ts `SESSION_ENDED`): the session's 401 gate runs once.
    ended: bool,
}

impl Link {
    fn new() -> Self {
        Self { sock: None, retry_at: Instant::now(), backoff: Duration::from_secs(1), fails: 0, pinged: Instant::now(), ended: false }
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
        // jittered (x0.5-1.5), as the web's: a deploy closes every socket at once, and they must not all come back in
        // the same second
        self.retry_at = Instant::now() + self.backoff / 2 + spread(self.backoff);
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
                Ok(Frame::Close(c)) => {
                    self.ended |= c.is_some_and(|c| session_end_close(u16::from(c.code)));
                    closed = true;
                }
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
    /// The copy this device kept of it (a room opened from rooms.rs's disk, `In::Saved`): the first read resumes from
    /// it, and only a resumed answer is merged into it (a whole one replaces it).
    base: Option<Wire>,
    /// `wire` as the last read left it, ready for the disk (`Wire::saved`): each `Room` carries it (`Room::state`).
    saved: Option<Arc<Value>>,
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
        Self { id, peek, thread: "main".into(), wire: None, base: None, saved: None, complete: HashSet::new(), read_at: Some(Instant::now()), tries: 0, here_at: Instant::now(), work: false, pending: HashSet::new(), reads: 0 }
    }

    fn room(&self, online: bool) -> Option<Room> {
        self.wire.as_ref().map(|w| Room { state: self.saved.clone(), ..w.room(&self.id, &self.complete, online, &self.thread) })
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
        let resumed = state.get("resume").is_some_and(|r| r == true);
        let keys = if resumed { state.as_object().cloned() } else { None };
        let mut w: Wire = serde_json::from_value(state)?;
        w.epics_live = epics;
        let base = self.base.take();
        let mut w = match (self.wire.take(), keys) {
            // only what changed since `resume_of` (docs/replica.md, "How the replica stays fresh", step 2), also from
            // the copy kept on disk
            (Some(old), Some(keys)) => w.resumed(old, &keys),
            (None, Some(keys)) if base.is_some() => w.resumed(base.unwrap_or_default(), &keys),
            (Some(old), None) => {
                self.complete.extend(w.full.iter().cloned());
                w.merged(old)
            }
            (None, _) => {
                self.complete = w.full.iter().cloned().collect();
                w
            }
        };
        if resumed {
            self.complete.extend(w.full.iter().cloned());
        }
        self.reads += 1;
        w.state_no = self.reads;
        self.saved = Some(Arc::new(w.saved()));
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

/// A copy from disk to the shown room `id` (the open one or a warm one) as its `base`, when nothing is read into it yet;
/// the copy back when no shown room is `id`.
fn give_base<'a>(views: impl IntoIterator<Item = &'a mut View>, id: &str, w: Wire) -> Option<Wire> {
    match views.into_iter().find(|v| v.id == id) {
        Some(v) if v.wire.is_none() && v.base.is_none() => v.base = Some(w),
        Some(_) => {}
        None => return Some(w),
    }
    None
}

struct Worker<F> {
    person: Person,
    /// A room's copy from disk waiting for its `In::Open` (`In::Saved`).
    saved: Option<(String, Wire)>,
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
    /// When the last /api/me read started (ME_GAP).
    me_at: Option<Instant>,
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
    /// The room Pra você reads asked for (room_for_you.rs).
    room_for_you: Vec<crate::room_for_you::Read>,
    inbox_at: Option<Instant>,
    /// When the open room was opened: warm rooms wait for its state, at most PEEK_HOLD after this.
    opened: Instant,
    /// The home's open item, at its thread: a peek apart from the warm rooms (it may be one of them, or the open room,
    /// on another thread).
    work: Option<View>,
    /// The call this app is in, and when its `call.get` is due.
    call_room: Option<String>,
    call_due: Option<Instant>,
    /// The window is seen (`In::Visible`): the beats' `visible`.
    visible: bool,
}

/// The web's CALL_SYNC_MS: the call you are in is read again this often (the room's events may have been missed).
const CALL_EVERY: Duration = Duration::from_secs(30);

impl<F: Fn(Out)> Worker<F> {
    fn new(person: Person, on: F, jobs: Jobs, answers: Receiver<Answer>, left: Receiver<String>) -> Self {
        let logins = person.logins();
        Self { person, saved: None, logins, expired: false, renew_at: Instant::now() + RENEW_EVERY, on, rt: Link::new(), seq: None, jobs, answers, left, room: None, books: vec![], seen: HashMap::new(), waits: vec![], needs: HashMap::new(), me_due: Some(Instant::now()), me_at: None, me_retry: Retry::default(), asked: HashSet::new(), peeks: vec![], online: None, me_raw: Value::Null, home: false, inbox_due: None, inbox_more: None, inbox_done: false, pins: None, room_for_you: vec![], inbox_at: None, opened: Instant::now(), work: None, call_room: None, call_due: None, visible: true }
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
                // opened again with nothing read (it refused you: "Verificar acesso de novo"): read it now, the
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
                        self.job(Job::Here { room: id.clone(), thread: "main".into(), here: false, peek: true, reads: false, visible: true });
                        // read again (what only came live while it was warm: acks, receipts, who is online); its copy
                        // draws meanwhile
                        v.peek = false;
                        v.reread();
                        v
                    }
                    None => {
                        let mut v = View::new(id.clone(), false);
                        v.base = self.saved.take().filter(|(s, _)| *s == id).map(|(_, w)| w);
                        v
                    }
                };
                self.saved = None;
                if let Some(mut old) = self.room.replace(view) {
                    // the room you leave stays warm: left, then looked at
                    self.job(Job::Here { room: old.id.clone(), thread: old.thread.clone(), here: false, peek: false, reads: false, visible: true });
                    (old.peek, old.thread, old.here_at) = (true, "main".into(), Instant::now());
                    self.peeks.insert(0, old);
                    self.trim_peeks();
                }
                self.emit_room(); // a warm room draws at once, live
                if !self.books.is_empty() {
                    (self.on)(Out::Rooms(rooms(&self.books, &self.seen, &self.needs)));
                }
            }
            // a copy from disk: for the room about to open, the open one or a warm one not read yet (its account came
            // later; warm rooms at launch, sent after `In::Warm`)
            In::Saved(id, state) => self.saved(id, &state),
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
                    (self.on)(Out::Epic { room, method, id, failed: Some(crate::thread_actions::Failure::Refused), revision: None, error: String::new() });
                }
                None if self.person.expired() => (self.on)(Out::Expired(true)), // the composer's bar asks to log in
                // a composer send that never left: the unsent row says "Não enviada" (the web's "offline")
                None if composer_send(&cmd) => {
                    (self.on)(Out::Sent(cmd["client_id"].as_str().unwrap_or_default().into(), Err("offline".into())))
                }
                // no queue while the room is not read yet (the web's also refuses): "offline", the snackbar says it
                // in the catalogue's words (snackbar.rs)
                None => (self.on)(Out::Failed(room, cmd["t"].as_str().unwrap_or("").to_string(), "offline".into())),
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
                (self.room, self.work, self.saved) = (None, None, None);
                self.peeks.clear();
                (self.books, self.waits, self.needs) = (vec![], vec![], HashMap::new());
            }
            In::Work(at) if at.as_ref().is_some_and(|(id, t)| self.work.as_ref().is_some_and(|v| &v.id == id && &v.thread == t)) => self.emit_work(),
            In::Work(at) => {
                if let Some(old) = self.work.take() {
                    self.job(Job::Here { room: old.id, thread: old.thread, here: false, peek: true, reads: false, visible: true });
                }
                if let Some((id, thread)) = at {
                    let mut v = View::new(id, true);
                    (v.thread, v.work) = (thread, true);
                    self.work = Some(v);
                }
            }
            In::Me => self.me_due = Some(Instant::now()),
            In::Reconnect => {
                if self.rt.sock.is_none() {
                    self.rt.retry_now();
                }
            }
            In::CallRoom(room) => {
                self.call_due = room.as_ref().map(|_| Instant::now());
                self.call_room = room;
            }
            In::InboxMore(cursor) => self.inbox_more = Some(cursor),
            In::InboxDone => self.inbox_done = true,
            In::Pins(via) => self.pins = Some(via),
            In::RoomForYou(read) => self.room_for_you.push(read),
            In::Home(open) => {
                self.home = open;
                self.inbox_due = open.then(Instant::now);
            }
            In::Visible(seen) => {
                if self.visible != seen {
                    self.visible = seen;
                    // at once, not on the next beat: seen again is an open (the room reads then)
                    for v in self.shown() {
                        v.here_at = Instant::now();
                    }
                }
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

    /// A room's copy from disk (`In::Saved`): the base its first `room.get` resumes from (shared/replica/sync.ts
    /// resumeOf on storage.ts savedRoom), for the open room or a warm one not read yet; else kept for its `In::Open`.
    fn saved(&mut self, id: String, state: &Value) {
        let Some(w) = Wire::from_saved(state) else { return };
        if let Some(w) = give_base(self.room.iter_mut().chain(self.peeks.iter_mut()), &id, w) {
            self.saved = Some((id, w));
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
            self.job(Job::Here { room: p.id, thread: "main".into(), here: false, peek: true, reads: false, visible: true });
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
                let error = a.out.as_ref().err().map(crate::thread_actions::error_text).unwrap_or_default();
                (self.on)(Out::Epic { room: a.room.clone(), method: a.method.clone(), id, failed, revision: a.revision, error });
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
                        (self.on)(Out::Failed(a.room.clone(), a.method.clone(), format!("{e:#}")));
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
                        // the server's words and the network's: for the log; the snackbar says the catalogue's, a
                        // known refusal (not yours, gone: chat#1446) in its own sentence (snackbar.rs REFUSALS)
                        (self.on)(Out::Failed(a.room.clone(), a.method.clone(), match crate::person::rpc_error(&e) {
                            Some(r) => r.message.clone(),
                            None => format!("offline: {e:#}"),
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
            // pokes may have been missed while it was down; a reconnect (not the first connect) reads after a random
            // 0..ME_RECONNECT_SPREAD, so the apps that a deploy disconnected do not all read /api/me at once
            self.me_due = Some(match self.me_at {
                Some(_) => self.me_due.unwrap_or_else(|| Instant::now() + spread(ME_RECONNECT_SPREAD)),
                None => Instant::now(),
            });
            self.call_due = self.call_room.as_ref().map(|_| Instant::now()); // and the call's events
            // live events are not logged: what was read before this socket may have missed some
            for v in self.shown().filter(|v| v.wire.is_some()) {
                v.reread();
            }
            changed = true; // connected again
        }
        let mut ids = vec![];
        let frames = self.rt.read();
        if std::mem::take(&mut self.rt.ended) {
            // web's checkSession on a 4401 close: a refresh, then /api/me; off this loop (it waits on the network).
            // A refused upgrade (401 at the handshake) already goes through the same gate (person.rs Store::call).
            let p = self.person.clone();
            std::thread::spawn(move || p.session_ended());
        }
        for f in frames {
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
                // something in /api/me changed (rooms, unread): one read per burst, at most one per ME_GAP
                "me" => self.me_due = Some(me_poke_due(Instant::now(), self.me_due, self.me_at)),
                "alert" => {
                    let book = p["book"].as_str().unwrap_or("").to_string();
                    let title = self.books.iter().find(|b| b["id"] == book.as_str()).and_then(|b| b["title"].as_str()).unwrap_or("").to_string();
                    // `unread`: the conversation became unread for you (src/book.ts pingUnread): the push's signal
                    let (thread, unread) = (p["thread"].as_str().unwrap_or("main").to_string(), p["unread"].as_u64() == Some(1) || p["unread"] == true);
                    (self.on)(Out::Alert { book, title, thread, unread });
                    // its wait (an ask), if any, is in /api/me now: the banner's words (not sooner than ME_GAP)
                    self.me_due = Some(me_alert_due(Instant::now(), self.me_due, self.me_at));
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
        let visible = self.visible;
        let mut changed = false;
        let mut shown: Vec<&mut View> = self.room.iter_mut().chain(self.peeks.iter_mut()).chain(self.work.iter_mut()).collect();
        for v in shown.iter_mut() {
            // offline, no beats piling up: the socket coming back beats again (reread)
            if now >= v.here_at && !offline {
                v.here_at = now + HERE_EVERY;
                let _ = self.jobs.send(Job::Here { room: v.id.clone(), thread: v.thread.clone(), here: true, peek: v.peek, reads: v.work, visible });
            }
            // warm rooms wait for the open room's first state, and for the network
            if v.read_at.is_none_or(|at| now < at) || (v.peek && (loading || offline)) {
                continue;
            }
            let t = Instant::now();
            // a read again resumes from the copy here: only what changed comes (shared/replica/sync.ts readRoomState)
            let mut params = json!({"room": v.id, "thread": v.thread});
            if let Some(r) = v.wire.as_ref().or(v.base.as_ref()).and_then(Wire::resume_of) {
                params["resume"] = r;
            }
            let got = self.person.rpc("room.get", params);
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
                        (v.wire, v.base, v.saved) = (None, None, None);
                        (self.on)(Out::NoAccess(v.id.clone()));
                    } else if !v.peek && v.tries == 3 && !offline {
                        // raw, for the log: the snackbar says "Não deu para carregar a sala." (main.rs), never the server's
                        (self.on)(Out::Error(match crate::person::rpc_error(&e) {
                            Some(r) => format!("room read: {}", r.message),
                            None => format!("room read: {e:#}"),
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
            self.me_at = Some(t);
            let got = self.person.get("/api/me");
            trace(Some(t), || "GET /api/me".into());
            match got {
                Ok(me) => {
                    if let Some(u) = self.me_retry.ok() {
                        (self.on)(Out::Unreachable(u));
                    }
                    crate::avatar::learn_me(&me);
                    // what waits on you changed: the open home's Inbox reads at once (below, in this pass: the same
                    // conditions), said before the waits draw
                    let reread = self.home && self.online != Some(false) && !self.expired && me["waits"].as_array().map_or(&[][..], Vec::as_slice) != self.waits.as_slice();
                    if reread {
                        self.inbox_due = Some(Instant::now());
                        (self.on)(Out::HomeInboxLoading);
                    }
                    if let Some(e) = me["email"].as_str() {
                        (self.on)(Out::Me(e.to_string()));
                    }
                    if let Some(n) = me["name"].as_str().filter(|n| !n.is_empty()) {
                        (self.on)(Out::Name(n.to_string()));
                    }
                    self.books = me["books"].as_array().cloned().unwrap_or_default();
                    self.waits = me["waits"].as_array().cloned().unwrap_or_default();
                    self.needs = needs_you(&me["counts"], &self.waits);
                    for o in me_outs(&me, &self.seen) {
                        (self.on)(o);
                    }
                    // the account's copy on this device (main.rs `Cache`): /api/me as it came
                    (self.on)(Out::MeCopy(me.clone()));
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
        // a room's Pra você (web application/inbox.ts with a room): its page of the threads for you there (the cursor
        // is base64url: nothing to escape)
        for read in std::mem::take(&mut self.room_for_you) {
            let cursor = read.cursor.as_deref().filter(|c| c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
            let r = if self.expired {
                Err("session expired".to_string())
            } else if read.cursor.is_some() && cursor.is_none() {
                Err("bad cursor".to_string())
            } else {
                let mut path = format!("/api/inbox/threads?limit={}&room={}", read.limit, crate::person::url_encode(&read.room));
                if let Some(c) = cursor {
                    path.push_str(&format!("&cursor={c}"));
                }
                self.person.get(&path).and_then(|v| Ok(serde_json::from_value::<crate::inbox::ThreadsPage>(v)?)).map_err(|e| format!("/api/inbox/threads (room): {e:#}"))
            };
            (self.on)(Out::RoomForYou(read, r));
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
    // deco.chat thread f102795b (m7019): Nova thread's `epic` and its first `msg` go one after the other on the same
    // lane, so the message never reaches the room before its thread ("unknown thread")
    #[test]
    fn a_new_thread_and_its_first_message_share_a_lane() {
        use super::{Job, Jobs};
        use serde_json::json;
        use std::sync::mpsc::channel;
        let (commands, commands_rx) = channel::<Job>();
        let (sends, sends_rx) = channel::<Job>();
        let (beats, _beats_rx) = channel::<Job>();
        let jobs = Jobs { commands, sends, beats };
        let first = crate::new_thread::first_message("abcd1234", "Ajustes básicos UI", vec![]);
        jobs.send(Job::Command { room: "r".into(), cmd: json!({"t": "epic", "title": "Ajustes básicos UI", "id": "abcd1234"}), report: true }).unwrap();
        jobs.send(Job::Command { room: "r".into(), cmd: first, report: true }).unwrap();
        jobs.send(Job::Command { room: "r".into(), cmd: json!({"t": "thread.open", "thread": "abcd1234"}), report: false }).unwrap();
        let lane: Vec<String> = sends_rx.try_iter().map(|j| match j {
            Job::Command { cmd, .. } => cmd["t"].as_str().unwrap_or("").to_string(),
            _ => String::new(),
        }).collect();
        assert_eq!(lane, ["epic", "msg"], "the thread first, then its message, on one lane");
        assert_eq!(commands_rx.try_iter().count(), 1, "the reads stay on the commands' lane");
    }

    #[test]
    fn me_pokes_wait_for_the_gap() {
        use super::{ME_GAP, ME_POKE_WAIT, me_alert_due, me_poke_due};
        let t0 = std::time::Instant::now();
        // the first poke with no read yet: ME_POKE_WAIT
        assert_eq!(me_poke_due(t0, None, None), t0 + ME_POKE_WAIT);
        // a read already due stays (a burst is one read)
        let due = t0 + ME_POKE_WAIT;
        assert_eq!(me_poke_due(t0 + ME_POKE_WAIT / 2, Some(due), None), due);
        // right after a read: not before ME_GAP after it started
        assert_eq!(me_poke_due(t0 + ME_POKE_WAIT, None, Some(t0)), t0 + ME_GAP);
        // long after a read: ME_POKE_WAIT
        let late = t0 + ME_GAP * 4;
        assert_eq!(me_poke_due(late, None, Some(t0)), late + ME_POKE_WAIT);
        // an alert: now, but not before the gap, and never later than a read already due
        assert_eq!(me_alert_due(late, None, Some(t0)), late);
        assert_eq!(me_alert_due(t0, None, Some(t0)), t0 + ME_GAP);
        assert_eq!(me_alert_due(t0, Some(t0 + ME_POKE_WAIT), Some(t0)), t0 + ME_POKE_WAIT);
        // a stream of pokes every 100 ms for 6 s, each read taking 100 ms: at most one read per ME_GAP
        let (mut due, mut last, mut reads) = (None, None, 0);
        for ms in (0..6000).step_by(100) {
            let now = t0 + std::time::Duration::from_millis(ms);
            if due.is_some_and(|d| now >= d) {
                (due, last, reads) = (None, Some(now), reads + 1);
            }
            due = Some(me_poke_due(now, due, last));
        }
        assert!(reads <= 4, "{reads} reads in 6 s");
    }

    #[test]
    fn spread_stays_under_its_max() {
        let max = std::time::Duration::from_secs(10);
        for _ in 0..100 {
            assert!(super::spread(max) < max);
        }
    }


    /// decocms/chat#1517, the DM rule (Gimenes's A): a DM is bold for its red number or news, never for a wait alone;
    /// "Você" is new only for your agents' news; the rail lists the unread rows, "Você" too, by their time.
    #[test]
    fn the_dm_rule_one_row_for_every_list() {
        let (none, nothing): (HashMap<String, i64>, HashMap<String, u32>) = Default::default();
        let needs: HashMap<String, u32> = [("bruno".to_string(), 1)].into();
        // your own DM: an agent's routine line is no news, its done post (last_news_id) is
        let own = |news: i64| room_ref(&json!({"id": "me", "dm": 1, "members": "eu@x", "read_id": 5, "last_agent_id": 9, "last_news_id": news}), &none, &nothing);
        assert_eq!(own(3).unread, None);
        assert_eq!(own(7).unread.as_deref(), Some("agent"));
        // another person's DM keeps every line
        let carla = room_ref(&json!({"id": "carla", "dm": 1, "members": "eu@x,carla@x", "read_id": 5, "last_agent_id": 9}), &none, &nothing);
        assert_eq!(carla.unread.as_deref(), Some("agent"));
        // bold: the red number, or news but in the open one; a task waiting alone (no number, read) is plain
        let bruno = room_ref(&json!({"id": "bruno", "dm": 1, "members": "eu@x,bruno@x", "read_id": 5, "last_human_id": 5}), &none, &needs);
        let read = room_ref(&json!({"id": "dani", "dm": 1, "members": "eu@x,dani@x", "read_id": 5, "last_human_id": 5}), &none, &nothing);
        assert!(row_unread(&bruno, true) && row_unread(&carla, false) && !row_unread(&carla, true) && !row_unread(&read, false));
        // the rail: the unread rows, "Você" (named so) with its news, not the open one, newest first
        let (mut you, mut b) = (own(7), bruno.clone());
        (you.last_activity, b.last_activity) = ("20".into(), "10".into());
        let talked = vec![(b, "bruno@x".to_string()), (carla.clone(), "carla@x".into()), (read, "dani@x".into())];
        let rail: Vec<(String, String)> = unread_dms(&talked, Some(&you), "eu@x", Some("carla")).into_iter().map(|(r, e)| (r.title, e)).collect();
        assert_eq!(rail, [(crate::i18n::tr("Você").to_string(), "eu@x".to_string()), (String::new(), "bruno@x".into())]);
        assert!(unread_dms(&talked, Some(&own(3)), "eu@x", Some("carla")).iter().all(|(r, _)| r.room_id != "me"));
    }

    /// decocms/chat#1509, one count: a dismissed or done thread is in no number, not even its room's, so the room's
    /// "Marcar como lida" is off with only such a thread unread; on with a number or news in the main.
    #[test]
    fn a_done_or_dismissed_thread_counts_in_no_number() {
        let counts = thread_counts(&json!({"r1": {"main": 1, "t1": 2, "gone": 3, "done": 4}, "r2": {"gone": 5}}), &[]);
        let hidden: HashSet<String> = ["r1/gone", "r1/done", "r2/gone", "r1/main"].map(String::from).into();
        // the main always counts (a main is never done nor dismissed); the other two threads count in nothing
        assert_eq!(room_badge(&counts, "r1", &hidden), (1, 2));
        assert_eq!(room_badge(&counts, "r2", &hidden), (0, 0));
        assert_eq!(room_badge(&counts, "r9", &hidden), (0, 0));
        assert!(counted("r1", "t1", &hidden) && counted("r1", "main", &hidden) && !counted("r1", "done", &hidden));
        // nothing hidden: every thread, as /api/me sums them
        assert_eq!(room_badge(&counts, "r1", &HashSet::new()), (1, 9));
        // mark-read follows the room's number: a room with only a dismissed thread unread has nothing to read
        let shown = |waits: u32, unread: Option<&str>| {
            let r = RoomRef { room_id: "r2".into(), waits, unread: unread.map(Into::into), ..Default::default() };
            crate::room_menu::shown(&r, false, false, "me@x").read
        };
        let (main, threads) = room_badge(&counts, "r2", &hidden);
        assert!(!shown(main + threads, None));
        assert!(shown(main + threads, Some("human")));
        let (main, threads) = room_badge(&counts, "r1", &hidden);
        assert!(shown(main + threads, None));
    }

    #[test]
    fn read_now_hides_only_the_opened_conversation() {
        let wait = |room: &str, r: &str, thread: &str| crate::api::Wait { book_id: room.into(), r#ref: r.into(), thread: thread.into(), ..Default::default() };
        let mut counts = thread_counts(&json!({"r1": {"t1": 2, "main": 1}, "r2": {"t1": 1}}), &[]);
        let mut waits = vec![wait("r1", "ut1", "t1"), wait("r1", "m5", "t1"), wait("r1", "m7", "t2"), wait("r1", "umain", "main"), wait("r2", "ut1", "t1")];
        assert_eq!(read_now(&mut counts, &mut waits, "r1", "t1"), 2);
        assert_eq!(counts.get("r1").and_then(|t| t.get("t1")), None);
        assert_eq!(counts["r1"]["main"], 1);
        assert_eq!(counts["r2"]["t1"], 1);
        // its news and its mentions (m) go (decocms/chat#1515); other conversations' stay
        assert_eq!(waits.iter().map(|w| format!("{}/{}", w.book_id, w.r#ref)).collect::<Vec<_>>(), ["r1/m7", "r1/umain", "r2/ut1"]);
        // a room's or a DM's main the same way; the room's last count takes the room out
        assert_eq!(read_now(&mut counts, &mut waits, "r1", "main"), 1);
        assert!(!counts.contains_key("r1"));
        // a suggestion is no thread; nothing counted is nothing to hide
        assert_eq!(read_now(&mut counts, &mut waits, "r2", "pre:x"), 0);
        assert_eq!(read_now(&mut counts, &mut waits, "r3", "t1"), 0);
        assert_eq!(counts["r2"]["t1"], 1);
    }

    /// "Marcar como não lida": the conversation counts 1 at once (the server's `u<thread>` wait), a number already
    /// there stays, and a room not counted yet gets its entry; reading it again takes it out.
    #[test]
    fn unread_now_counts_one() {
        let mut counts = thread_counts(&json!({"r1": {"t1": 3}}), &[]);
        unread_now(&mut counts, "r1", "t1");
        unread_now(&mut counts, "r1", "t2");
        unread_now(&mut counts, "r2", "main");
        assert_eq!((counts["r1"]["t1"], counts["r1"]["t2"], counts["r2"]["main"]), (3, 1, 1));
        assert_eq!(read_now(&mut counts, &mut vec![], "r2", "main"), 1);
        assert!(!counts.contains_key("r2"));
    }
    use super::*;

    fn wire(v: Value) -> Wire {
        serde_json::from_value(v).unwrap()
    }

    fn msg(id: i64, thread: &str, text: &str) -> Value {
        json!({"id": id, "thread": thread, "author": "a@x", "ts": id, "text": text})
    }

    fn resumed(old: Value, state: Value) -> Wire {
        let mut v = View::new("r".into(), false);
        v.wire = Some(wire(old));
        v.read(state).unwrap();
        v.wire.unwrap()
    }

    #[test]
    fn resume_of_needs_rev_clock_and_a_message() {
        // shared/replica/sync.ts resumeOf
        let w = wire(json!({"messages": [msg(3, "main", "a"), msg(9, "main", "b")], "at": 100, "eh": "h", "rev": 7}));
        assert_eq!(w.resume_of(), Some(json!({"since": 9, "at": 100.0, "eh": "h", "rev": 7.0})));
        assert_eq!(wire(json!({"messages": [msg(3, "main", "a")], "at": 100})).resume_of(), None);
        assert_eq!(wire(json!({"messages": [], "at": 100, "rev": 1})).resume_of(), None);
        assert_eq!(wire(json!({"messages": [msg(3, "main", "a")], "rev": 1})).resume_of(), None);
        let no_eh = wire(json!({"messages": [msg(3, "main", "a")], "at": 5, "rev": 0}));
        assert_eq!(no_eh.resume_of(), Some(json!({"since": 3, "at": 5.0, "rev": 0.0})));
    }

    #[test]
    fn a_resume_upserts_messages_and_acks_and_keeps_lists_left_out() {
        // shared/replica/reduce.ts reduceRoom, `state` with `resume`
        let old = json!({
            "messages": [msg(1, "main", "um"), msg(2, "main", "dois")],
            "epics": [{"id": "e1", "title": "Uma"}],
            "members": ["a@x", "b@x"],
            "pins": [{"id": 1}],
            "acks": [{"msg_id": 1, "email": "a@x", "kind": "done"}, {"msg_id": 2, "email": "a@x"}],
            "at": 1, "eh": "h1", "rev": 3,
        });
        let state = json!({
            "t": "state", "resume": true, "epicsSame": true,
            "messages": [msg(2, "main", "dois editada"), msg(4, "main", "quatro")],
            "acks": [{"msg_id": 2, "email": "b@x"}],
            "at": 2, "rev": 5,
        });
        let w = resumed(old, state);
        let texts: Vec<(i64, &str)> = w.messages.iter().map(|m| (m.id, m.text.as_str())).collect();
        assert_eq!(texts, vec![(1, "um"), (2, "dois editada"), (4, "quatro")]);
        let acks: Vec<(i64, &str)> = w.acks.iter().map(|a| (a.msg_id, a.email.as_str())).collect();
        assert_eq!(acks, vec![(1, "a@x"), (2, "b@x")]);
        assert_eq!(w.epics.len(), 1);
        assert_eq!(w.members, vec!["a@x", "b@x"]);
        assert_eq!(w.pins.len(), 1);
        assert_eq!((w.at, w.eh.as_deref(), w.rev), (Some(2.0), Some("h1"), Some(5.0)));
    }

    #[test]
    fn a_resume_merges_changed_threads_in_order_and_patches_files() {
        let old = json!({
            "messages": [msg(1, "main", "um")],
            "epics": [{"id": "a", "title": "A"}, {"id": "b", "title": "B"}, {"id": "c", "title": "C"}],
            "files": [{"id": "f1", "ts": 1}, {"id": "f2", "ts": 2}],
            "at": 1, "eh": "h", "rev": 1,
        });
        let state = json!({
            "t": "state", "resume": true, "messages": [],
            "epics": [{"id": "b", "title": "B2"}], "epicsOrder": ["b", "a"],
            "filesPatch": {"changed": [{"id": "f3", "ts": 3}], "removed": ["f1"]},
            "eh": "h2",
        });
        let w = resumed(old.clone(), state);
        let epics: Vec<(&str, &str)> = w.epics.iter().map(|e| (e.id.as_str(), e.title.as_str())).collect();
        assert_eq!(epics, vec![("b", "B2"), ("a", "A")]);
        assert_eq!(w.eh.as_deref(), Some("h2"));
        let files: Vec<&str> = w.files.iter().filter_map(|f| f["id"].as_str()).collect();
        assert_eq!(files, vec!["f3", "f2"]);
        // an order naming a thread this copy lacks: ours, and no hash (the next open reads them whole)
        let state = json!({"t": "state", "resume": true, "messages": [], "epics": [], "epicsOrder": ["z", "a"], "eh": "h3"});
        let w = resumed(old, state);
        assert_eq!(w.epics.len(), 3);
        assert_eq!(w.eh, None);
    }

    #[test]
    fn a_resume_keeps_full_only_for_threads_held_whole() {
        // shared/replica/reduce.ts wholeThreads
        let old = json!({"messages": [msg(1, "t1", "a"), msg(2, "t1", "b"), msg(3, "t2", "c")], "at": 1, "rev": 1});
        let state = json!({
            "t": "state", "resume": true, "messages": [msg(5, "t3", "d")],
            "full": ["t1", "t2", "t3"], "counts": {"t1": 2, "t2": 4}, "countsAt": 4,
        });
        let w = resumed(old, state);
        assert_eq!(w.full, vec!["t1"]);
    }

    #[test]
    fn a_saved_copy_keeps_the_resume_point_and_the_newest_messages() {
        // shared/replica/storage.ts savedRoom: the newest 400, `full` without a thread cut, no history
        let mut msgs: Vec<Value> = (1..=SAVED_MESSAGES as i64 + 2).map(|i| msg(i, if i <= 2 { "old" } else { "main" }, "x")).collect();
        msgs.reverse();
        let mut w = wire(json!({"me": "a@x", "messages": msgs, "epics": [{"id": "e1", "title": "Uma"}], "full": ["old", "main"],
            "forYou": {"e1": ["wrote"]}, "at": 100, "eh": "h", "rev": 7}));
        w.history.insert(1, (1, vec![json!("v0")]));
        let saved = w.saved();
        assert!(saved.get("history").is_none());
        let back = Wire::from_saved(&saved).unwrap();
        assert_eq!(back.messages.len(), SAVED_MESSAGES);
        assert_eq!(back.messages.first().map(|m| m.id), Some(3));
        assert_eq!(back.full, vec!["main"]);
        assert_eq!((back.me.as_str(), back.epics.len(), back.for_you.len()), ("a@x", 1, 1));
        assert!(back.epics_live);
        // the same resume as the copy it was saved from
        assert_eq!(back.resume_of(), w.resume_of());
        assert_eq!(back.resume_of(), Some(json!({"since": SAVED_MESSAGES as i64 + 2, "at": 100.0, "eh": "h", "rev": 7.0})));
        // an older file's shape, or none: no copy (the room reads whole)
        assert!(Wire::from_saved(&json!("x")).is_none());
        assert!(Wire::from_saved(&json!({"messages": [msg(1, "main", "a")]})).unwrap().resume_of().is_none());
    }

    #[test]
    fn a_room_opened_from_disk_resumes_from_its_saved_copy() {
        let old = wire(json!({"messages": [msg(1, "main", "um"), msg(2, "main", "dois")], "members": ["a@x"], "at": 1, "eh": "h", "rev": 3}));
        let mut v = View::new("r".into(), false);
        v.base = Wire::from_saved(&old.saved());
        // the read it sends resumes from the copy
        let resume = v.wire.as_ref().or(v.base.as_ref()).and_then(Wire::resume_of);
        assert_eq!(resume, Some(json!({"since": 2, "at": 1.0, "eh": "h", "rev": 3.0})));
        // a resumed answer is merged into it
        v.read(json!({"t": "state", "resume": true, "epicsSame": true, "messages": [msg(3, "main", "três")], "at": 2, "rev": 4})).unwrap();
        let w = v.wire.as_ref().unwrap();
        assert_eq!(w.messages.iter().map(|m| m.id).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(w.members, vec!["a@x"]);
        assert!(v.base.is_none());
        // and the room it draws carries the copy to save next
        let saved = v.room(true).unwrap().state.unwrap();
        assert_eq!(saved["rev"], json!(4.0));
        assert_eq!(saved["messages"].as_array().map(Vec::len), Some(3));
        // a whole answer (the server could not resume) replaces the copy
        let mut v = View::new("r".into(), false);
        v.base = Wire::from_saved(&old.saved());
        v.read(json!({"t": "state", "messages": [msg(5, "main", "cinco")], "at": 9, "rev": 9})).unwrap();
        assert_eq!(v.wire.as_ref().unwrap().messages.iter().map(|m| m.id).collect::<Vec<_>>(), vec![5]);
    }

    #[test]
    fn a_warm_room_at_launch_resumes_from_its_saved_copy() {
        let old = wire(json!({"messages": [msg(1, "main", "um"), msg(2, "main", "dois")], "at": 1, "eh": "h", "rev": 3}));
        let (mut open, mut peeks) = (View::new("a".into(), false), vec![View::new("w1".into(), true), View::new("w2".into(), true)]);
        // the copy goes to its warm room, not the open one
        assert!(give_base(std::iter::once(&mut open).chain(peeks.iter_mut()), "w2", Wire::from_saved(&old.saved()).unwrap()).is_none());
        assert!(open.base.is_none() && peeks[0].base.is_none());
        let resume = peeks[1].wire.as_ref().or(peeks[1].base.as_ref()).and_then(Wire::resume_of);
        assert_eq!(resume, Some(json!({"since": 2, "at": 1.0, "eh": "h", "rev": 3.0})));
        peeks[1].read(json!({"t": "state", "resume": true, "epicsSame": true, "messages": [msg(3, "main", "três")], "at": 2, "rev": 4})).unwrap();
        assert_eq!(peeks[1].wire.as_ref().unwrap().messages.iter().map(|m| m.id).collect::<Vec<_>>(), vec![1, 2, 3]);
        // a room already read keeps its own copy; one not shown gets it back (kept for its open)
        assert!(give_base(peeks.iter_mut(), "w2", Wire::from_saved(&old.saved()).unwrap()).is_none());
        assert!(peeks[1].base.is_none());
        assert!(give_base(peeks.iter_mut(), "x", Wire::from_saved(&old.saved()).unwrap()).is_some());
    }

    #[test]
    fn a_state_without_resume_replaces_lists_as_before() {
        let old = json!({"messages": [msg(1, "main", "um")], "members": ["a@x"], "at": 1, "rev": 1});
        let w = resumed(old, json!({"t": "state", "messages": [msg(2, "main", "dois")]}));
        assert!(w.members.is_empty());
        // older lines this app had stay (merged)
        assert_eq!(w.messages.len(), 2);
    }
}
