//! The web's Inbox on the home (web/features/application/homeInboxLists.ts + roomInboxModel.ts, shared/threadWait.ts):
//! `GET /api/inbox` as the person (shared/schemas.ts InboxResult: `{waits, mentions, tasks, threads}`) made into the
//! home's three tabs. Pra você: everything that needs you, newest first (asks and @mentions, your tasks in review, your
//! Claude's questions, answers to what you sent from the home's box, your threads ready to close or that @vibe called
//! you about). Menções: the held @mentions and the asks that @ you by first name or handle. Tarefas: your open threads,
//! then your open tasks. ✓ hides a card at once and tells the server 5 s later (`POST /api/waits/resolve`), so Desfazer
//! only puts it back (web inbox.ts `resolveLater`, INBOX_UNDO_MS).
//! No egui here: live.rs fetches, panels.rs draws, main.rs sends what the Undo window lets go.
//!
//! The one list (Pamela's Inbox v2) reads `GET /api/inbox/threads` (src/forYou.ts, web application/threadInbox.ts):
//! every open thread that is for you across your rooms, in pages (`?limit=&cursor=`), with /api/me's waits for what
//! each asks of you and its red number (`one_list`, `thread_rows_of`). Opening one reads it (the workspace's look reads its
//! thread, live.rs `reads`); ✓ marks it done for you alone (`Clear::thread_done`). The conversations (your DM, DMs, groups, a room's main) are
//! the rows `lists` makes of /api/me's waits. The older `/api/inbox` answer is still read by `parse` (the parity bench).

use crate::api::Wait;
use crate::i18n::{tr, trf};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How long ✓ waits before it calls the server, so Desfazer only puts the card back (web INBOX_UNDO_MS).
pub const UNDO: Duration = Duration::from_millis(5000);
/// A card resolved and sent stays hidden until an answer no longer has it, at most this long.
const SENT_HOLD: Duration = Duration::from_secs(30);

// ---- the answer (lenient: a field missing or a row the server changed never breaks the home) ----

/// A list whose rows that don't read are dropped (one odd row, not the whole Inbox); anything but a list is empty.
fn rows<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(list) => list.into_iter().filter_map(|r| serde_json::from_value(r).ok()).collect(),
        _ => vec![],
    })
}

/// An @mention of you held back for the digest (digest_items): ✓ clears it as `d<msg_id>`.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct InboxMention {
    pub book_id: String,
    pub room: String,
    pub msg_id: i64,
    pub thread: String,
    pub author: String,
    pub author_name: Option<String>,
    pub text: String,
    pub ts: f64,
}

/// One of your open tasks (todo/doing/review) in one of your 30 most recently opened rooms.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct InboxTask {
    pub book_id: String,
    pub room: String,
    pub epic_id: String,
    pub epic: Option<String>,
    pub task_id: String,
    pub title: String,
    pub status: String,
    pub due: Option<String>,
}

/// `GET /api/inbox`. `waits` are /api/me's (MeWait, `api::Wait`); `threads` every open thread you own (waits e<epic>).
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct InboxResult {
    #[serde(deserialize_with = "rows")]
    pub waits: Vec<Wait>,
    #[serde(deserialize_with = "rows")]
    pub mentions: Vec<InboxMention>,
    #[serde(deserialize_with = "rows")]
    pub tasks: Vec<InboxTask>,
    #[serde(deserialize_with = "rows")]
    pub threads: Vec<Wait>,
    /// `GET /api/inbox/threads`' threads (None: this answer is the older `/api/inbox`): the one list's thread rows.
    #[serde(skip)]
    pub for_you: Option<Vec<InboxThread>>,
    /// The next page's cursor (None: the list is whole).
    #[serde(skip)]
    pub next: Option<String>,
    /// Who you are and whom you know (/api/me), for the cards' names: not in the answer, live.rs adds it.
    #[serde(skip)]
    pub who: Who,
}

/// Who opened a thread when an agent did: its kind or model (its mark).
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct CreatorAgent {
    pub via: Option<String>,
}

/// A thread's newest public line (flattened, at most 280 chars). `kind` "agent": an agent wrote it.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ThreadLast {
    pub id: i64,
    pub author: String,
    pub author_name: Option<String>,
    pub kind: Option<String>,
    pub name: Option<String>,
    pub via: Option<String>,
    pub text: String,
}

/// Tasks done / total.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ThreadTasks {
    pub done: u64,
    pub total: u64,
}

/// One thread that is for you (shared/schemas.ts InboxThread). A `why` or a `status` this app does not know is kept
/// and ignored (the server only adds values).
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct InboxThread {
    pub book_id: String,
    pub room: String,
    pub thread: String,
    pub title: String,
    pub why: Vec<String>,
    pub creator: Option<String>,
    pub creator_agent: Option<CreatorAgent>,
    pub last: Option<ThreadLast>,
    pub ts: f64,
    pub done: bool,
    pub status: String,
    pub tasks: ThreadTasks,
}

/// `GET /api/inbox/threads`: a page of threads and the next one's cursor (null at the end).
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ThreadsPage {
    #[serde(deserialize_with = "rows")]
    pub threads: Vec<InboxThread>,
    pub next: Option<String>,
}

/// The threads a page asks for at first and on each refresh (web: min(50, max(10, shown))); the next pages as you
/// scroll take INBOX_PAGE.
pub const THREADS_FIRST: usize = 50;
pub const INBOX_PAGE: usize = 10;

/// The one list's answer: `/api/inbox/threads`' first page with /api/me's waits (the requests, the red numbers and
/// the conversations' rows), as the web reads it: no `/api/inbox` fan-out over your rooms.
pub fn parse_threads(page: Value, me: &Value) -> anyhow::Result<InboxResult> {
    let page: ThreadsPage = serde_json::from_value(page)?;
    let waits = me["waits"].as_array().into_iter().flatten().filter_map(|w| serde_json::from_value(w.clone()).ok()).collect();
    Ok(InboxResult { waits, for_you: Some(page.threads), next: page.next, who: Who::from_me(me), ..Default::default() })
}

/// The answer read with the /api/me it goes with.
pub fn parse(inbox: Value, me: &Value) -> anyhow::Result<InboxResult> {
    let mut r: InboxResult = serde_json::from_value(inbox)?;
    r.who = Who::from_me(me);
    Ok(r)
}

/// The part of /api/me the Inbox names people and rooms with (web home/model.ts roomLabel, personName).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Who {
    pub email: String,
    pub name: String,
    /// Your own DM ("Você").
    pub dm: String,
    /// The DMs you have talked in: room id → the other person's email.
    pub dms: HashMap<String, String>,
    /// Names your home knows, the first one found (people, friends, requests, then DM peers: web `known`).
    pub names: HashMap<String, String>,
    /// Your friends' names: who a card is from reads only these (web homeInboxWho).
    pub friends: HashMap<String, String>,
    /// Your group conversations (books with `group` 1): a conversation's row, not a thread's.
    pub groups: HashSet<String>,
}

impl Who {
    pub fn from_me(me: &Value) -> Self {
        let s = |v: &Value| v.as_str().unwrap_or("").to_string();
        let email = s(&me["email"]);
        let list = |k: &str| me[k].as_array().cloned().unwrap_or_default();
        let mut names = HashMap::new();
        let mut know = |e: String, n: String| {
            if !n.is_empty() {
                names.entry(e).or_insert(n);
            }
        };
        for k in ["people", "friends", "requests"] {
            for p in list(k) {
                know(s(&p["email"]), s(&p["name"]));
            }
        }
        let dm = s(&me["dm"]);
        let mut dms = HashMap::new();
        for b in list("books").iter().filter(|b| b["dm"].as_f64().unwrap_or(0.0) != 0.0 || b["dm"] == true) {
            let members: Vec<String> = s(&b["members"]).split(',').filter(|m| !m.is_empty()).map(String::from).collect();
            for m in members.iter().filter(|m| **m != email) {
                know(m.clone(), s(&b["peer_name"]));
            }
            let id = s(&b["id"]);
            if let Some(other) = members.iter().find(|m| **m != email).filter(|_| id != dm) {
                dms.insert(id, other.clone());
            }
        }
        let friends = list("friends").iter().filter(|f| !s(&f["name"]).is_empty()).map(|f| (s(&f["email"]), s(&f["name"]))).collect();
        let groups = list("books").iter().filter(|b| b["group"].as_f64() == Some(1.0) || b["group"] == true).map(|b| s(&b["id"])).collect();
        Self { name: s(&me["name"]), email, dm, dms, names, friends, groups }
    }

    /// A conversation (your DM, a DM, a group): its rows are the conversation's, never a thread's.
    pub fn is_conversation(&self, book: &str) -> bool {
        book == self.dm || self.dms.contains_key(book) || self.groups.contains(book) || crate::live::is_dm_id(book)
    }

    /// Their name when your home knows it, else their email (web personName).
    pub fn person_name(&self, email: &str) -> String {
        let name = if email == self.email { Some(&self.name) } else { self.names.get(email) };
        name.filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| email.to_string())
    }

    /// A room's name in a list across rooms: a DM is named after the other person, yours is "Você" (web roomLabel).
    pub fn room_label(&self, book: &str, title: &str) -> String {
        if !self.dm.is_empty() && book == self.dm {
            return tr("Você").into();
        }
        match self.dms.get(book) {
            Some(other) => self.person_name(other),
            None => title.to_string(),
        }
    }

    /// Your first name and your email's handle, folded: what an @ of you looks like (web homeInboxHandles).
    pub fn handles(&self) -> Vec<String> {
        [self.name.split(' ').next().unwrap_or(""), self.email.split('@').next().unwrap_or("")]
            .iter()
            .map(|h| fold(h))
            .filter(|h| !h.is_empty())
            .collect()
    }
}

// ---- text helpers (web home/model.ts fold, composer/model.ts mentionSpans, roomInboxModel.ts inboxPreview) ----

/// Lowercase without accents (web `fold`: NFD, no diacritics, toLowerCase), for the Latin letters names use.
pub fn fold(s: &str) -> String {
    s.chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
            'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'Ā' | 'Ă' | 'Ą' => 'a',
            'ç' | 'ć' | 'č' | 'Ç' | 'Ć' | 'Č' => 'c',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' | 'È' | 'É' | 'Ê' | 'Ë' | 'Ē' | 'Ė' | 'Ę' | 'Ě' => 'e',
            'ì' | 'í' | 'î' | 'ï' | 'ī' | 'Ì' | 'Í' | 'Î' | 'Ï' | 'Ī' => 'i',
            'ñ' | 'ń' | 'Ñ' | 'Ń' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ō' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ō' => 'o',
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ū' | 'Ů' => 'u',
            'ý' | 'ÿ' | 'Ý' | 'Ÿ' => 'y',
            'š' | 'ś' | 'Š' | 'Ś' => 's',
            'ž' | 'ź' | 'ż' | 'Ž' | 'Ź' | 'Ż' => 'z',
            c => c,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

fn handle_char(c: char) -> bool {
    c.is_alphabetic() || c.is_numeric() || matches!(c, '.' | '_' | '-')
}

/// Byte ranges of the `@handle`s in a text, as the chat finds them: `(^|[\s(])@([\p{L}\p{N}._-]+)` (web mentionSpans
/// with every handle known).
pub fn mention_spans(text: &str) -> Vec<(usize, usize)> {
    let mut out = vec![];
    if !text.contains('@') {
        return out;
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i].1;
        let at = if i == 0 && c == '@' {
            Some(0)
        } else if (c.is_whitespace() || c == '(') && chars.get(i + 1).is_some_and(|n| n.1 == '@') {
            Some(i + 1)
        } else {
            None
        };
        if let Some(a) = at {
            let mut j = a + 1;
            while j < chars.len() && handle_char(chars[j].1) {
                j += 1;
            }
            if j > a + 1 {
                out.push((chars[a].0, chars.get(j).map_or(text.len(), |n| n.0)));
                i = j; // the next match starts after this one (a global regex's lastIndex)
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Does this text @ you (one of `handles`, folded)?
pub fn ats(text: &str, handles: &[String]) -> bool {
    mention_spans(text).iter().any(|&(a, b)| handles.contains(&fold(&text[a + 1..b])))
}

/// One line of a message for the Inbox: no Markdown marks, no line breaks (web inboxPreview).
pub fn preview(text: &str) -> String {
    // fenced code → a space
    let mut s = String::new();
    let mut rest = text;
    while let Some(a) = rest.find("```") {
        match rest[a + 3..].find("```") {
            Some(b) => {
                s.push_str(&rest[..a]);
                s.push(' ');
                rest = &rest[a + 3 + b + 3..];
            }
            None => break,
        }
    }
    s.push_str(rest);
    // a line's heading, quote, bullet or number mark
    let s: Vec<String> = s
        .split('\n')
        .map(|line| {
            let t = line.trim_start_matches([' ', '\t']);
            if line.len() - t.len() > 3 {
                return line.to_string();
            }
            let hashes = t.chars().take_while(|c| *c == '#').count();
            let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
            let mark = if (1..=6).contains(&hashes) {
                hashes
            } else if t.starts_with(['>', '-', '*', '+']) {
                1
            } else if digits > 0 && t[digits..].starts_with('.') {
                digits + 1
            } else {
                0
            };
            let after = &t[mark..];
            let body = after.trim_start_matches([' ', '\t']);
            if mark > 0 && body.len() < after.len() { body.to_string() } else { line.to_string() }
        })
        .collect();
    let s = s.join("\n");
    // links and images: their text
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(a) = rest.find('[') {
        let close = rest[a..].find("](").map(|b| a + b);
        let end = close.and_then(|c| rest[c + 2..].find(')').map(|e| c + 2 + e));
        match (close, end) {
            (Some(c), Some(e)) if !rest[a + 1..c].contains(']') => {
                let bang = a > 0 && rest[..a].ends_with('!');
                out.push_str(&rest[..if bang { a - 1 } else { a }]);
                out.push_str(&rest[a + 1..c]);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push_str(&rest[..a + 1]);
                rest = &rest[a + 1..];
            }
        }
    }
    out.push_str(rest);
    // emphasis and code: their content
    let mut s = String::new();
    let mut i = 0;
    'scan: while i < out.len() {
        for d in ["**", "__", "*", "_", "~~", "`"] {
            if out[i..].starts_with(d) {
                let from = i + d.len();
                let first = out[from..].chars().next();
                if let Some(f) = first.filter(|f| *f != '\n') {
                    let line_end = out[from..].find('\n').map_or(out.len(), |n| from + n);
                    if let Some(e) = out[from + f.len_utf8()..line_end].find(d) {
                        let end = from + f.len_utf8() + e;
                        s.push_str(&out[from..end]);
                        i = end + d.len();
                        continue 'scan;
                    }
                }
            }
        }
        let c = out[i..].chars().next().unwrap_or(' ');
        s.push(c);
        i += c.len_utf8();
    }
    // line breaks → " · "
    let mut lines = s.split('\n').map(str::trim).collect::<Vec<_>>();
    lines.retain(|l| !l.is_empty());
    lines.join(" · ").trim().to_string()
}

/// "agora", "5 min", "2h", "3d", then the date (the home's relative time, web HomeDesk `since`).
pub fn since(ts: f64, now: f64) -> String {
    let minutes = ((now - ts) / 60_000.0).floor() as i64;
    if minutes < 1 {
        return tr("agora").into();
    }
    if minutes < 60 {
        return format!("{minutes} min");
    }
    if minutes < 60 * 24 {
        return format!("{}h", minutes / 60);
    }
    if minutes < 60 * 24 * 7 {
        return format!("{}d", minutes / 60 / 24);
    }
    use chrono::{Datelike, TimeZone};
    let Some(d) = chrono::Local.timestamp_millis_opt(ts as i64).single() else { return String::new() };
    let i = d.month0() as usize;
    if crate::i18n::english() {
        const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        format!("{} {}", EN[i], d.day())
    } else {
        const PT: [&str; 12] = ["jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.", "dez."];
        format!("{} de {}", d.day(), PT[i])
    }
}

/// Your Claude's question's buttons (an a<msg> wait carries them in `about`: `{options, multi}`; web choicesOf).
#[derive(Clone, Debug, PartialEq)]
pub struct Choices {
    pub options: Vec<String>,
    pub multi: bool,
    pub closed: bool,
}

pub fn choices_of(raw: Option<&str>) -> Option<Choices> {
    let raw = raw?;
    if raw.encode_utf16().count() > 16384 {
        return None;
    }
    let v: Value = serde_json::from_str(raw).ok()?;
    let options: Vec<String> = v["options"].as_array()?.iter().map(|o| o.as_str().map(String::from)).collect::<Option<_>>()?;
    let bad = |o: &String| o.trim().is_empty() || o.encode_utf16().count() > 120;
    if !(2..=8).contains(&options.len()) || options.iter().any(bad) {
        return None;
    }
    let closed = match &v["closed"] {
        Value::Null | Value::Bool(false) => false,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    };
    Some(Choices { options, multi: v["multi"] == true, closed })
}

// ---- threads you own (shared/threadWait.ts) ----

/// An open thread of yours, from its wait (e<epic>, text `status|done/total`, author "ai" once @vibe called you).
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadWait {
    pub status: &'static str,
    pub done: u64,
    pub total: u64,
    /// All its tasks are done: it only waits for you to mark it done.
    pub ready: bool,
    /// @vibe called you: it stood still for 3 days.
    pub stale: bool,
}

impl ThreadWait {
    /// The thread's state in a word (web waits/model.ts threadWaitLabel), as a key for `tr`.
    pub fn label(&self) -> &'static str {
        if self.stale {
            "Parada há 3 dias"
        } else if self.ready {
            "Pronta pra fechar"
        } else if self.status == "doing" {
            "Em andamento"
        } else {
            "A fazer"
        }
    }
}

pub fn thread_wait(w: &Wait) -> Option<ThreadWait> {
    if !w.r#ref.starts_with('e') {
        return None;
    }
    let (status, count) = w.text.split_once('|')?;
    let status = ["todo", "doing", "review"].into_iter().find(|s| *s == status)?;
    let (done, total) = count.split_once('/')?;
    let num = |s: &str| (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<u64>().ok()).flatten();
    Some(ThreadWait { status, done: num(done)?, total: num(total)?, ready: status == "review", stale: w.author == "ai" })
}

// ---- the model (roomInboxModel.ts) ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// m<msg>: a message that asks you.
    Ask,
    /// A held @mention of you (no wait).
    Mention,
    /// a/b<msg>: your Claude waits on you.
    Claude,
    /// t<task>: your task in review.
    Review,
    /// r<msg>: an answer to what you sent from the home's box; u<thread>: a conversation unread for you (its news).
    Reply,
    /// One of your open tasks (Tarefas).
    Task,
    /// e<epic>: an open thread of yours.
    Thread,
}

/// A message-like item: an ask, your Claude's question, an answer to your request, or a held mention.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub kind: Kind,
    pub key: String,
    pub book: String,
    pub room: String,
    pub thread: String,
    pub topic: Option<String>,
    pub message_id: Option<i64>,
    pub author: String,
    pub author_name: Option<String>,
    pub text: String,
    pub ts: f64,
    pub wait: Option<Wait>,
    pub mention: Option<InboxMention>,
    /// One row per thread: every ask, mention and answer of that thread (the row shows the newest). Your Claude's
    /// questions (a/b) stay one row each: each one needs its own answer.
    pub waits: Vec<Wait>,
    pub mentions: Vec<InboxMention>,
    /// How many messages the row stands for (1: just itself).
    pub count: usize,
}

/// The open tasks of one thread, in the order they came.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub book: String,
    pub epic_id: String,
    pub epic: Option<String>,
    pub tasks: Vec<InboxTask>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    /// Oldest first.
    pub messages: Vec<Message>,
    /// Your tasks in review (t<task>).
    pub oks: Vec<Wait>,
    /// Your open threads: the fresher copy from your waits first, then the quiet ones.
    pub threads: Vec<Wait>,
    pub groups: Vec<Group>,
}

/// m/a/b/r<id> → the message id.
fn message_id(r: &str) -> Option<i64> {
    let (k, n) = r.split_at_checked(1)?;
    if !matches!(k, "m" | "a" | "b" | "r") || n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    n.parse::<i64>().ok().filter(|id| *id > 0 && *id <= 9_007_199_254_740_991)
}

/// `room`: only that room's (None: all rooms, the home's). `hidden`: resolved here, not sent yet (`${book_id}/${ref}`,
/// a held @mention `${book_id}/d${msg}`): left out of the messages (web roomInboxModel's `hidden`).
pub fn model(data: &InboxResult, room: Option<&str>, hidden: &HashSet<String>) -> Model {
    let mine = |book: &str| room.is_none_or(|r| r.is_empty() || r == book);
    let waits: Vec<&Wait> = data.waits.iter().filter(|w| mine(&w.book_id)).collect();
    let asks: Vec<&Wait> = waits.iter().copied().filter(|w| !w.r#ref.starts_with(['t', 'e'])).collect();
    let oks: Vec<Wait> = waits.iter().filter(|w| w.r#ref.starts_with('t')).map(|w| (*w).clone()).collect();
    // your open threads: the fresher copy from your waits where there is one (a Map keeps the first place, the last value)
    let mut fresh: Vec<(String, Wait)> = vec![];
    for w in waits.iter().filter(|w| w.r#ref.starts_with('e')) {
        let k = format!("{}/{}", w.book_id, w.r#ref);
        match fresh.iter_mut().find(|(f, _)| *f == k) {
            Some(slot) => slot.1 = (*w).clone(),
            None => fresh.push((k, (*w).clone())),
        }
    }
    let quiet: Vec<Wait> = data.threads.iter().filter(|w| mine(&w.book_id) && !fresh.iter().any(|(k, _)| *k == format!("{}/{}", w.book_id, w.r#ref))).cloned().collect();
    let threads: Vec<Wait> = fresh.into_iter().map(|(_, w)| w).chain(quiet).collect();
    let seen: HashSet<String> = asks.iter().filter_map(|w| message_id(&w.r#ref).map(|id| format!("{}/{id}", w.book_id))).collect();
    let mut rows: Vec<Message> = asks
        .iter()
        .filter(|w| !hidden.contains(&format!("{}/{}", w.book_id, w.r#ref)))
        .map(|w| Message {
            // a thread's news (u<thread>) is part of its conversation, like an answer: the thread's one row (web
            // roomInboxModel `/^[ru]/`); only a/b are your Claude's questions, each a row of its own
            kind: if w.r#ref.starts_with('m') {
                Kind::Ask
            } else if w.r#ref.starts_with(['r', 'u']) {
                Kind::Reply
            } else {
                Kind::Claude
            },
            key: format!("w:{}:{}", w.book_id, w.r#ref),
            book: w.book_id.clone(),
            room: w.room.clone(),
            thread: w.thread.clone(),
            topic: w.topic.clone(),
            message_id: message_id(&w.r#ref),
            author: w.author.clone(),
            author_name: w.author_name.clone(),
            text: w.text.clone(),
            ts: w.ts as f64, // ms; the mentions' ts is a JSON number: one scale to sort them together
            wait: Some((*w).clone()),
            mention: None,
            waits: vec![(*w).clone()],
            mentions: vec![],
            count: 1,
        })
        .chain(
            data.mentions
                .iter()
                .filter(|m| mine(&m.book_id) && !seen.contains(&format!("{}/{}", m.book_id, m.msg_id)) && !hidden.contains(&format!("{}/d{}", m.book_id, m.msg_id)))
                .map(|m| Message {
            kind: Kind::Mention,
            key: format!("m:{}:{}", m.book_id, m.msg_id),
            book: m.book_id.clone(),
            room: m.room.clone(),
            thread: m.thread.clone(),
            topic: None,
            message_id: Some(m.msg_id),
            author: m.author.clone(),
            author_name: m.author_name.clone(),
            text: m.text.clone(),
            ts: m.ts,
            wait: None,
            mention: Some(m.clone()),
            waits: vec![],
            mentions: vec![m.clone()],
            count: 1,
        }),
        )
        .collect();
    rows.sort_by(|a, b| a.ts.total_cmp(&b.ts));
    // One row per thread (web: Cecilia, thread 1866b58b): the asks, mentions and answers of a thread are one
    // conversation, the row is its newest message with the count; your Claude's questions stay apart.
    let mut messages: Vec<Message> = vec![];
    let mut by_thread: HashMap<String, usize> = HashMap::new();
    for row in rows {
        if row.kind == Kind::Claude {
            messages.push(row);
            continue;
        }
        let k = format!("{}/{}", row.book, row.thread);
        match by_thread.get(&k) {
            None => {
                by_thread.insert(k, messages.len());
                messages.push(Message { key: format!("th:{}:{}", row.book, row.thread), ..row });
            }
            Some(&i) => {
                let older = &mut messages[i];
                let (key, count) = (older.key.clone(), older.count + 1);
                let waits = row.waits.iter().chain(&older.waits).cloned().collect();
                let mentions = row.mentions.iter().chain(&older.mentions).cloned().collect();
                *older = Message { key, count, waits, mentions, ..row };
            }
        }
    }
    messages.sort_by(|a, b| a.ts.total_cmp(&b.ts));
    let waiting: HashSet<String> = oks.iter().map(|w| format!("{}/{}", w.book_id, &w.r#ref[1..])).collect();
    let mut groups: Vec<Group> = vec![];
    for t in data.tasks.iter().filter(|t| mine(&t.book_id) && !waiting.contains(&format!("{}/{}", t.book_id, t.task_id))) {
        match groups.iter_mut().find(|g| g.book == t.book_id && g.epic_id == t.epic_id) {
            Some(g) => g.tasks.push(t.clone()),
            None => groups.push(Group { book: t.book_id.clone(), epic_id: t.epic_id.clone(), epic: t.epic.clone(), tasks: vec![t.clone()] }),
        }
    }
    Model { messages, oks, threads, groups }
}

// ---- the home's lists (homeInboxLists.ts): Pra você, Menções and Tarefas, read by the one list (`list_rows`) ----

/// One item of a list, as the home draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub key: String,
    pub kind: Kind,
    pub book: String,
    /// The room's name in a list across rooms (a DM: the other person).
    pub room: String,
    pub thread: String,
    /// The thread's topic; a thread's "2/3 tarefas"; a task's thread title (web `where`).
    pub place: String,
    pub author: String,
    pub author_name: Option<String>,
    pub text: String,
    /// reply: what you asked from the home's box.
    pub about: String,
    pub ts: f64,
    pub wait: Option<Wait>,
    pub mention: Option<InboxMention>,
    pub task: Option<InboxTask>,
    pub message_id: Option<i64>,
    /// claude: the question's buttons.
    pub choices: Option<Choices>,
    /// thread: its state and how far its tasks went.
    pub open: Option<ThreadWait>,
    /// The thread's waits and held @mentions this row stands for (a message row: every one of its thread).
    pub waits: Vec<Wait>,
    pub mentions: Vec<InboxMention>,
    /// How many messages (or, with `folded`, items) the row stands for.
    pub count: usize,
    /// Pra você: the thread's other items under this one (its tasks in review, the thread ready to close); ✓ on the
    /// row clears them too (web homeInboxThreadRows).
    pub folded: Vec<Card>,
    /// A thread of `/api/inbox/threads` (the one list): its row is the room's thread row with the room's name. ✓ marks it
    /// done for you alone (`clears`).
    pub item: Option<InboxThread>,
}

/// The `ref` of a thread's ✓ (a wait's is a letter and an id).
const DONE_REF: &str = "done:";

/// What ✓ clears on the server: a wait, or a held @mention as `d<msg_id>` (POST /api/waits/resolve `{book_id, ref}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clear {
    pub book_id: String,
    pub r#ref: String,
    /// An ask, an answer or a held @mention: its thread, so the server takes the thread's older messages too
    /// (src/resolveWaits.ts).
    pub thread: Option<String>,
}

impl Clear {
    /// ✓ on a thread of the one list: done for you alone (`POST /api/inbox/threads/done`), not a wait. What ✓ on a thread
    /// means is here and in panels.rs `resolve_requests`, which makes the request.
    fn thread_done(book: &str, thread: &str) -> Self {
        Self { book_id: book.into(), r#ref: format!("{DONE_REF}{thread}"), thread: Some(thread.into()) }
    }

    /// The thread this marks done for you, when it is that.
    pub fn done_thread(&self) -> Option<&str> {
        self.r#ref.strip_prefix(DONE_REF)
    }

    /// Its key in `hidden` (web `${book_id}/${ref}`).
    pub fn key(&self) -> String {
        format!("{}/{}", self.book_id, self.r#ref)
    }
}

impl Card {
    /// Your own Claude: a/b waits, and an answer posted by your agent (its author is you).
    pub fn your_claude(&self, who: &Who) -> bool {
        self.kind == Kind::Claude || (self.kind == Kind::Reply && !who.email.is_empty() && self.author == who.email)
    }

    /// Who the item is from, as its row names them (web homeInboxWho).
    pub fn who(&self, who: &Who) -> String {
        if self.your_claude(who) {
            return tr("Seu Claude").into();
        }
        if self.kind == Kind::Review {
            return tr("Sua tarefa").into();
        }
        if self.author == "ai" {
            return "@vibe".into();
        }
        let mine = (who.email == self.author).then(|| who.name.clone());
        [self.author_name.clone(), mine.or_else(|| who.friends.get(&self.author).cloned()), Some(self.author.split('@').next().unwrap_or("").to_string())]
            .into_iter()
            .flatten()
            .find(|n| !n.is_empty())
            .unwrap_or_default()
    }

    /// Your Claude's wait without its opener ("⏸ Seu Claude pede permissão: …"): the row's name says who (homeInboxSaid).
    pub fn said(&self) -> &str {
        let t = if self.kind == Kind::Claude { strip_opener(&self.text).unwrap_or(&self.text) } else { &self.text };
        let t = t.trim();
        if t.is_empty() { &self.text } else { t }
    }

    /// What ✓ clears (web homeInboxCleared + resolveLater's filter): the row's waits (asks, answers, your Claude, your
    /// tasks in review, the conversation unread for you) and held @mentions, its folded items' too. A task or an open
    /// thread is not cleared by ✓ (it is done: Concluir).
    ///
    /// A `u<thread>` goes too: the server reads that conversation for you (src/resolveWaits.ts resolvedReads), which is
    /// the only way it leaves. The web's resolveLater drops it (`/^(?:[mabr]\d|t)/`), so there a row that is only a
    /// thread's news has a ✓ that does nothing; here it is "seen".
    ///
    /// A thread of the one list is done for you alone, whatever waits there, but never over something only you can answer
    /// (`needs_answer`): ✓ would leave your agent stuck out of sight, or look like an approval.
    pub fn clears(&self) -> Vec<Clear> {
        if let Some(item) = &self.item {
            return if is_done(item) || self.needs_answer() { vec![] } else { vec![Clear::thread_done(&item.book_id, &item.thread)] };
        }
        let mut out: Vec<Clear> = vec![];
        for c in std::iter::once(self).chain(&self.folded) {
            if matches!(c.kind, Kind::Task | Kind::Thread) {
                continue;
            }
            let waits: Vec<&Wait> = if c.waits.is_empty() { c.wait.iter().collect() } else { c.waits.iter().collect() };
            for w in waits.into_iter().filter(|w| clearable(&w.r#ref)) {
                // an ask or an answer takes its thread's older messages too (the server's `thread`, never empty)
                let thread = w.r#ref.starts_with(['m', 'r']).then(|| w.thread.clone()).filter(|t| !t.is_empty());
                out.push(Clear { book_id: w.book_id.clone(), r#ref: w.r#ref.clone(), thread });
            }
            for m in &c.mentions {
                out.push(Clear { book_id: m.book_id.clone(), r#ref: format!("d{}", m.msg_id), thread: Some(m.thread.clone()).filter(|t| !t.is_empty()) });
            }
        }
        let mut seen = HashSet::new();
        out.retain(|c| seen.insert(c.key()));
        out
    }

    /// A thread with your agent's open question (a, b) or your task in review (t): the server refuses its ✓ too.
    pub fn needs_answer(&self) -> bool {
        self.item.is_some() && self.waits.iter().any(|w| w.r#ref.starts_with(['a', 'b', 't']))
    }

    /// The row's red number (web StateBadge, shared/needsYou.ts `needsYou`): 1 when the conversation is unread for you
    /// (a `u` wait among its items), else none. Asks, reviews and your Claude's questions are not this number.
    pub fn needs_you(&self) -> u64 {
        let waits = std::iter::once(self).chain(&self.folded).flat_map(|c| c.wait.iter().chain(&c.waits));
        u64::from(waits.into_iter().any(|w| w.r#ref.starts_with('u')))
    }

    /// The row's one red badge and its tooltip (Bia, Dec 2026: one notification per row, not two). The number is what
    /// the row holds for you, its messages or items (`count`, the web's data-inbox-count) when more than one; else 1
    /// when the conversation is unread for you (`needs_you`, the web's StateBadge); else none. The tooltip says both
    /// ("2 mensagens · Não lida pra você"). The web still draws them apart (count by the time, StateBadge under it).
    pub fn badge(&self) -> Option<(u64, String)> {
        let unread = self.needs_you();
        let mut lines: Vec<String> = vec![];
        if self.count > 1 {
            let n = self.count.to_string();
            lines.push(if self.folded.is_empty() { trf("{n} mensagens", &[("n", &n)]) } else { trf("{n} itens", &[("n", &n)]) });
        }
        if unread > 0 {
            lines.push(tr("Não lida pra você").to_string());
        }
        let n = if self.count > 1 { self.count as u64 } else { unread };
        (n > 0).then(|| (n, lines.join(" · ")))
    }

    /// Where "Abrir na sala" goes: the room and its thread (a task: its thread).
    pub fn target(&self) -> (String, String) {
        let thread = match &self.task {
            Some(t) => t.epic_id.clone(),
            None => self.thread.clone(),
        };
        (self.book.clone(), if thread.is_empty() { "main".into() } else { thread })
    }

    /// ✓'s word on it (web doneLabel).
    pub fn done_label(&self) -> &'static str {
        match self.kind {
            _ if self.item.is_some() => tr("Concluir só para você"),
            Kind::Task | Kind::Thread => tr("Concluir"),
            _ => tr("Ciente"),
        }
    }
}

/// ⏸/❓ "Seu Claude pede permissão:" and the like, as the server writes them (homeInboxSaid's pattern).
fn strip_opener(t: &str) -> Option<&str> {
    let rest = t.strip_prefix("⏸ ").or_else(|| t.strip_prefix("❓ "))?;
    let rest = ["Seu Claude", "Seu agent", "Your agent"].iter().find_map(|w| rest.strip_prefix(w))?;
    let verbs = [" pede permissão:", " quer seguir com este plano:", " espera você no terminal:", " is waiting for you in the terminal:"];
    let rest = match verbs.iter().find_map(|v| rest.strip_prefix(v)) {
        Some(r) => r,
        None => {
            let r = rest.strip_prefix(" pergunta")?;
            // ` · **topic**`, optional
            let r = match r.strip_prefix(" · **").and_then(|x| x.find("**").map(|e| (x, e))) {
                Some((x, e)) if !x[..e].contains(['*', '\n']) => &x[e + 2..],
                _ => r,
            };
            r.strip_prefix(':').unwrap_or(r)
        }
    };
    Some(rest.trim_start())
}

/// The web's three lists (its old tabs): Pra você is the one list's base, Tarefas gives your other open threads;
/// the bench compares all three with the web's homeInboxLists.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lists {
    pub foryou: Vec<Card>,
    pub mentions: Vec<Card>,
    pub tasks: Vec<Card>,
}

/// The home's tabs (web homeInboxLists). `hidden`: resolved here, not yet gone (`${book_id}/${ref}`).
pub fn lists(data: &InboxResult, hidden: &HashSet<String>) -> Lists {
    let who = &data.who;
    let m = model(data, None, hidden);
    let visible = |w: &Wait| !hidden.contains(&format!("{}/{}", w.book_id, w.r#ref));
    let blank = |key: String, kind: Kind, book: &str, room: &str, thread: &str| Card {
        key,
        kind,
        book: book.to_string(),
        room: who.room_label(book, room),
        thread: thread.to_string(),
        place: String::new(),
        author: String::new(),
        author_name: None,
        text: String::new(),
        about: String::new(),
        ts: 0.0,
        wait: None,
        mention: None,
        task: None,
        message_id: None,
        choices: None,
        open: None,
        waits: vec![],
        mentions: vec![],
        count: 1,
        folded: vec![],
        item: None,
    };
    let from_message = |msg: &Message| Card {
        place: msg.topic.clone().unwrap_or_default(),
        author: msg.author.clone(),
        author_name: msg.author_name.clone(),
        text: msg.text.clone(),
        about: if msg.kind == Kind::Reply { msg.wait.as_ref().and_then(|w| w.about.clone()).unwrap_or_default() } else { String::new() },
        ts: msg.ts,
        wait: msg.wait.clone(),
        mention: msg.mention.clone(),
        message_id: msg.message_id,
        choices: msg.wait.as_ref().filter(|w| msg.kind == Kind::Claude && w.r#ref.starts_with('a')).and_then(|w| choices_of(w.about.as_deref())),
        waits: msg.waits.clone(),
        mentions: msg.mentions.clone(),
        count: msg.count,
        ..blank(msg.key.clone(), msg.kind, &msg.book, &msg.room, &msg.thread)
    };
    // your open threads: all of them in Tarefas; in Pra você only the ones ready to close or that @vibe called you about
    let threads: Vec<Card> = m
        .threads
        .iter()
        .filter(|w| visible(w))
        .filter_map(|w| {
            let open = thread_wait(w)?;
            Some(Card {
                place: if open.total > 0 { trf("{done}/{total} tarefas", &[("done", &open.done.to_string()), ("total", &open.total.to_string())]) } else { tr("Sem tarefas").into() },
                author: w.author.clone(),
                text: w.topic.clone().unwrap_or_default(),
                ts: w.ts as f64,
                wait: Some(w.clone()),
                open: Some(open),
                ..blank(format!("e:{}:{}", w.book_id, w.r#ref), Kind::Thread, &w.book_id, &w.room, &w.thread)
            })
        })
        .collect();
    let reviews = m.oks.iter().filter(|w| visible(w)).map(|w| Card {
        place: w.topic.clone().unwrap_or_default(),
        author: w.author.clone(),
        author_name: w.author_name.clone(),
        text: w.text.clone(),
        ts: w.ts as f64,
        wait: Some(w.clone()),
        ..blank(format!("w:{}:{}", w.book_id, w.r#ref), Kind::Review, &w.book_id, &w.room, &w.thread)
    });
    let mut feed: Vec<Card> =
        m.messages.iter().map(from_message).chain(reviews).chain(threads.iter().filter(|c| c.open.as_ref().is_some_and(|o| o.ready || o.stale)).cloned()).collect();
    feed.sort_by(|a, b| b.ts.total_cmp(&a.ts)); // newest first (stable, as Array.sort)
    // Menções: the held @mentions, and asks whose text @s you by name (from the feed, before the thread rows)
    let handles = who.handles();
    let mentions = feed.iter().filter(|c| c.kind == Kind::Mention || (c.kind == Kind::Ask && ats(&c.text, &handles))).cloned().collect();
    let foryou = thread_rows(feed);
    let tasks = threads
        .iter()
        .cloned()
        .chain(m.groups.iter().flat_map(|g| {
            g.tasks.iter().filter(|t| !hidden.contains(&format!("{}/t{}", t.book_id, t.task_id))).map(|t| Card {
                place: g.epic.clone().unwrap_or_default(),
                text: t.title.clone(),
                task: Some(t.clone()),
                ..blank(format!("t:{}:{}", t.book_id, t.task_id), Kind::Task, &t.book_id, &t.room, &t.epic_id)
            })
        }))
        .collect();
    Lists { foryou, mentions, tasks }
}

/// Which item of a thread leads its row: what was said, then your tasks in review, then the thread itself (web LEAD).
fn lead(k: Kind) -> Option<u8> {
    match k {
        Kind::Ask | Kind::Mention | Kind::Reply => Some(0),
        Kind::Review => Some(1),
        Kind::Thread => Some(2),
        Kind::Claude | Kind::Task => None,
    }
}

/// Pra você, one row per thread (web homeInboxThreadRows): the lead item, the count of everything, the rest folded.
/// Your Claude's questions stay apart (each is answered by its own buttons).
pub fn thread_rows(feed: Vec<Card>) -> Vec<Card> {
    enum Slot {
        One(Card),
        Group(usize),
    }
    let mut groups: Vec<Vec<Card>> = vec![];
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut order: Vec<Slot> = vec![];
    for card in feed {
        if lead(card.kind).is_none() {
            order.push(Slot::One(card));
            continue;
        }
        let k = format!("{}/{}", card.book, if card.thread.is_empty() { "main" } else { &card.thread });
        match at.get(&k) {
            Some(&i) => groups[i].push(card),
            None => {
                at.insert(k, groups.len());
                order.push(Slot::Group(groups.len()));
                groups.push(vec![card]);
            }
        }
    }
    order
        .into_iter()
        .map(|slot| match slot {
            Slot::One(c) => c,
            Slot::Group(i) => {
                let mut entry = std::mem::take(&mut groups[i]);
                if entry.len() == 1 {
                    return entry.remove(0);
                }
                let ts = entry.iter().map(|c| c.ts).fold(f64::MIN, f64::max);
                let count = entry.iter().map(|c| c.count.max(1)).sum();
                entry.sort_by_key(|c| lead(c.kind).unwrap_or(0)); // stable: the newest of the best kind leads
                let mut rest = entry.split_off(1);
                let mut lead = entry.remove(0);
                for r in &mut rest {
                    r.folded.clear();
                }
                lead.key = format!("th:{}:{}", lead.book, if lead.thread.is_empty() { "main" } else { &lead.thread });
                (lead.ts, lead.count, lead.folded) = (ts, count, rest);
                lead
            }
        })
        .collect()
}

/// A wait ref the server's resolve takes (shared/schemas.ts ResolveWaitBody: `[mabrd]\d+|[tu][\w-]+`): an ask, your
/// Claude's question, an answer, a task in review, a conversation unread for you. Never an open thread (e<epic>: only
/// Concluir closes it).
fn clearable(r: &str) -> bool {
    match r.split_at_checked(1) {
        Some(("m" | "a" | "b" | "r", n)) => !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()),
        Some(("t" | "u", n)) => !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'),
        _ => false,
    }
}

// ---- the one list (Pamela's Inbox v2, web application/threadInbox.ts inboxListRows) ----

/// Where a row stands in the Inbox's one list: "Você" pinned on top, then the rows that ask something of you
/// (requests), then the rest, newest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Pinned,
    Requests,
    Rest,
}

/// One row of the one list: its card, its place, and what it asks of you (its verb, its place in the briefing).
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub card: Card,
    pub section: Section,
    pub request: Option<crate::briefing::Request>,
}

/// The pinned "Você" row's key when your own DM has no row of its own (a click opens the DM).
pub const YOU: &str = "you";

/// Every wait a card stands for: its own, its thread's, its folded items' (web needsYouHere's waits for the row).
pub fn card_waits(c: &Card) -> Vec<&Wait> {
    let mut out: Vec<&Wait> = vec![];
    for x in std::iter::once(c).chain(&c.folded) {
        for w in x.wait.iter().chain(&x.waits) {
            if !out.iter().any(|o| o.book_id == w.book_id && o.r#ref == w.r#ref) {
                out.push(w);
            }
        }
    }
    out
}

/// The Inbox's one list (no tabs): Pra você's rows (one per thread; your Claude's questions apart) and your other
/// open threads (Tarefas' threads; the web lists every thread that is for you, which /api/inbox does not give: the
/// threads you own are the ones it has), in three parts: "Você" (your own DM's main conversation, or a row that opens
/// it) pinned on top; then the requests in the briefing's order (briefing::request_order: your agent blocked, a
/// one-click ok, a thread to close, a reply; the oldest first); then the rest, the latest first. Your tasks one by one
/// (Tarefas) and the Menções tab are gone, as on the web: a mention is a row of Pra você already.
pub fn list_rows(lists: &Lists, who: &Who) -> Vec<Row> {
    let place = |c: &Card| format!("{}/{}", c.book, if c.thread.is_empty() { "main" } else { &c.thread });
    let mut cards: Vec<Card> = lists.foryou.clone();
    let listed: HashSet<String> = cards.iter().flat_map(|c| std::iter::once(c).chain(&c.folded)).map(place).collect();
    cards.extend(lists.tasks.iter().filter(|c| c.kind == Kind::Thread && !listed.contains(&place(c))).cloned());
    sectioned(cards, who)
}

/// A thread of `/api/inbox/threads` as a row of the one list (web threadInbox.ts threadInboxRows): the room's thread
/// row with the room's name; its waits (/api/me's, that thread's) give its request (the verb) and its red number (1
/// when it is unread for you). Your agent's question leads as your Claude's card, so the open thread asks it.
fn thread_card(item: InboxThread, waits: Vec<Wait>, who: &Who) -> Card {
    let request = crate::briefing::request_of(&waits);
    let claude = request.as_ref().filter(|r| matches!(r.kind, crate::briefing::DoneKind::A | crate::briefing::DoneKind::B)).map(|r| r.wait.clone());
    let wait = claude.clone().or_else(|| request.as_ref().map(|r| r.wait.clone())).or_else(|| waits.iter().find(|w| w.r#ref.starts_with('u')).cloned());
    let last = item.last.clone().unwrap_or_default();
    Card {
        key: format!("th:{}:{}", item.book_id, item.thread),
        kind: if claude.is_some() { Kind::Claude } else { Kind::Reply },
        book: item.book_id.clone(),
        room: who.room_label(&item.book_id, &item.room),
        thread: item.thread.clone(),
        place: item.title.clone(),
        author: last.author.clone(),
        author_name: last.author_name.clone(),
        text: last.text.clone(),
        about: String::new(),
        ts: item.ts,
        choices: claude.as_ref().filter(|w| w.r#ref.starts_with('a')).and_then(|w| choices_of(w.about.as_deref())),
        message_id: wait.as_ref().and_then(|w| message_id(&w.r#ref)),
        wait,
        mention: None,
        task: None,
        open: None,
        waits,
        mentions: vec![],
        count: 1,
        folded: vec![],
        item: Some(item),
    }
}

/// Whether a thread is done: out of the open list, under the filter's Concluídas. `done` is for everyone or only for you
/// (the server's `done_for_me`, its status is then still open). The one place that says so.
pub fn is_done(item: &InboxThread) -> bool {
    item.done || matches!(item.status.as_str(), "done" | "dismissed")
}

/// The thread rows of `/api/inbox/threads` (web threadInboxRows + waitingThreadRows): every open thread for you, one
/// row each; then the requests whose thread is not on a loaded page yet (a message for you, a thread to close), drawn
/// from the wait, so every request has its row from the start. Not a room's main thread nor a conversation's: their
/// rows are the conversation's.
pub fn thread_rows_of(threads: &[InboxThread], waits: &[Wait], who: &Who) -> Vec<Card> {
    let here = |book: &str, thread: &str| -> Vec<Wait> { waits.iter().filter(|w| w.book_id == book && w.thread == thread).cloned().collect() };
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = vec![];
    for item in threads {
        let key = format!("{}/{}", item.book_id, item.thread);
        if is_done(item) || !seen.insert(key) {
            continue;
        }
        out.push(thread_card(item.clone(), here(&item.book_id, &item.thread), who));
    }
    for w in waits {
        let key = format!("{}/{}", w.book_id, w.thread);
        if w.thread.is_empty() || w.thread == "main" || who.is_conversation(&w.book_id) || seen.contains(&key) {
            continue;
        }
        let ws = here(&w.book_id, &w.thread);
        let Some(request) = crate::briefing::request_of(&ws) else { continue };
        seen.insert(key);
        let item = InboxThread {
            book_id: w.book_id.clone(),
            room: w.room.clone(),
            thread: w.thread.clone(),
            title: w.topic.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| w.room.clone()),
            why: vec!["need".into()],
            creator: Some(request.wait.author.clone()).filter(|a| !a.is_empty() && a != "ai"),
            ts: request.ts,
            status: "doing".into(),
            ..Default::default()
        };
        out.push(thread_card(item, ws, who));
    }
    out
}

/// The one list: from `/api/inbox/threads` when the answer has it (`thread_rows_of` + the conversations' rows), else
/// the older `/api/inbox` cards (`list_rows`). "Você" pinned on top, then the requests in the briefing's order, then
/// the rest, the latest first (web inboxListRows). The conversations are Pra você's rows of your DM, a DM or a group
/// (what waits on you there, from /api/me's waits); the DM list beside it has the others. A room's main thread has
/// no row (web waitingThreadRows): its number is on the room's tile.
pub fn one_list(data: &InboxResult, lists: &Lists) -> Vec<Row> {
    let Some(threads) = data.for_you.as_ref() else { return list_rows(lists, &data.who) };
    let who = &data.who;
    let conversations: Vec<Card> = lists.foryou.iter().filter(|c| who.is_conversation(&c.book)).cloned().collect();
    let cards = thread_rows_of(threads, &data.waits, who).into_iter().chain(conversations).collect();
    sectioned(cards, who)
}

/// "Você" pinned (your own DM's main conversation, or a row that opens it), then the requests, then the rest.
fn sectioned(mut cards: Vec<Card>, who: &Who) -> Vec<Row> {
    let mut pinned = None;
    if !who.dm.is_empty() {
        let own = cards.iter().position(|c| c.book == who.dm && (c.thread.is_empty() || c.thread == "main") && c.kind != Kind::Claude);
        pinned = Some(match own {
            Some(i) => cards.remove(i),
            None => you_card(who),
        });
    }
    let row = |card: Card, section: Section| {
        let request = crate::briefing::request_of(card_waits(&card));
        Row { card, section, request }
    };
    let mut requests: Vec<Row> = vec![];
    let mut rest: Vec<Row> = vec![];
    for c in cards {
        let r = row(c, Section::Rest);
        if r.request.is_some() {
            requests.push(Row { section: Section::Requests, ..r });
        } else {
            rest.push(r);
        }
    }
    requests.sort_by(|a, b| crate::briefing::request_order(a.request.as_ref().expect("a request"), b.request.as_ref().expect("a request")));
    rest.sort_by(|a, b| b.card.ts.total_cmp(&a.card.ts));
    pinned.map(|c| row(c, Section::Pinned)).into_iter().chain(requests).chain(rest).collect()
}

/// The pinned "Você" when your own DM has no row of its own: a click opens it.
fn you_card(who: &Who) -> Card {
    Card {
        key: YOU.into(),
        kind: Kind::Reply,
        book: who.dm.clone(),
        room: tr("Você").into(),
        thread: "main".into(),
        place: String::new(),
        author: who.email.clone(),
        author_name: None,
        text: tr("notas, rascunhos e lembretes").into(),
        about: String::new(),
        ts: 0.0,
        wait: None,
        mention: None,
        task: None,
        message_id: None,
        choices: None,
        open: None,
        waits: vec![],
        mentions: vec![],
        count: 1,
        folded: vec![],
        item: None,
    }
}

/// The requests of the list, in the briefing's order (the pinned row's too): its buttons and its summary.
pub fn list_requests(rows: &[Row]) -> Vec<&Row> {
    let mut out: Vec<&Row> = rows.iter().filter(|r| r.request.is_some()).collect();
    out.sort_by(|a, b| crate::briefing::request_order(a.request.as_ref().expect("a request"), b.request.as_ref().expect("a request")));
    out
}

/// A row's name in the briefing: its thread's title, else its place (a conversation's name, "Você", the room).
pub fn row_title(c: &Card) -> Option<String> {
    let main = c.thread.is_empty() || c.thread == "main";
    let t = match c.kind {
        Kind::Thread | Kind::Task => c.text.clone(),
        _ => c.place.clone(),
    };
    (!main && !t.trim().is_empty()).then_some(t)
}

/// The place a briefing button names: the thread's title, else the room or conversation ("Você", the person).
pub fn row_place(c: &Card) -> String {
    row_title(c).unwrap_or_else(|| c.room.clone())
}

/// The asks the web's "Resolver todos os pedidos" takes (web inboxAsks): every m<id> wait of the message rows, not
/// hidden. Only the parity test reads it: the desktop's menu clears everything (`resolve_all`).
#[cfg(test)]
pub fn asks(data: &InboxResult, hidden: &HashSet<String>) -> Vec<Clear> {
    model(data, None, hidden)
        .messages
        .iter()
        .flat_map(|m| m.waits.iter())
        .filter(|w| w.r#ref.starts_with('m') && !hidden.contains(&format!("{}/{}", w.book_id, w.r#ref)))
        .map(|w| Clear { book_id: w.book_id.clone(), r#ref: w.r#ref.clone(), thread: Some(w.thread.clone()) })
        .collect()
}

/// "Resolver tudo" in ⋯: what ✓ would clear on every Pra você row (asks, answers, mentions, the conversations unread
/// for you, your Claude's questions, your tasks in review, folded items too), and how many rows that empties. The web's
/// menu takes only the asks (m, with their threads' older messages), so the rows that are only a thread's news, a
/// review or a question stayed (Valls, 8/12: "não tá limpando várias coisas"). An open thread ready to close is not
/// cleared: only Concluir closes it, in its room.
pub fn resolve_all(foryou: &[Card]) -> (Vec<Clear>, usize) {
    let mut rows = 0;
    let mut out: Vec<Clear> = vec![];
    for c in foryou {
        let more = c.clears();
        if !more.is_empty() {
            rows += 1;
            out.extend(more);
        }
    }
    let mut seen = HashSet::new();
    out.retain(|c| seen.insert(c.key()));
    (out, rows)
}

/// The most items one `POST /api/waits/resolve-many` takes (shared/schemas.ts ResolveWaitsBody): a longer list is
/// sent in parts, or the server refuses all of it.
pub const RESOLVE_MANY_MAX: usize = 200;

/// The web's old Inbox number (waits/model.ts inboxCount): one per thread for the messages, tasks in review and
/// threads (m/r/t/e), one per wait for your Claude's questions. Only the parity test reads it now: the cube, the Caixa
/// de entrada row and the Dock show the tray's number (notify::tray_count, the sum of /api/me `counts`).
#[cfg(test)]
pub fn inbox_count(waits: &[Wait]) -> usize {
    waits
        .iter()
        .map(|w| if w.r#ref.starts_with(['m', 'r', 't', 'e']) { format!("{}/{}", w.book_id, w.thread) } else { format!("{}/{}", w.book_id, w.r#ref) })
        .collect::<HashSet<_>>()
        .len()
}

/// The answer without what the server just cleared, as the server clears it (web pruneResolved): an ask takes its held
/// @mention, and a cleared message with its thread takes the thread's older asks, answers and mentions.
pub fn prune(data: &mut InboxResult, cleared: &[Clear]) {
    let id = |r: &str| -> Option<i64> {
        let (k, n) = r.split_at_checked(1)?;
        (matches!(k, "m" | "a" | "b" | "r" | "d") && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then(|| n.parse().ok()).flatten()
    };
    let mut exact: HashSet<String> = cleared.iter().map(Clear::key).collect();
    for c in cleared {
        if let Some(n) = c.r#ref.strip_prefix('m') {
            exact.insert(format!("{}/d{n}", c.book_id));
        }
    }
    let mut upto: HashMap<String, i64> = HashMap::new();
    for c in cleared {
        if let (Some(t), Some(n)) = (&c.thread, id(&c.r#ref))
            && c.r#ref.starts_with(['m', 'r', 'd'])
        {
            let e = upto.entry(format!("{}/{t}", c.book_id)).or_insert(0);
            *e = (*e).max(n);
        }
    }
    let swept = |book: &str, thread: &str, n: Option<i64>| n.is_some_and(|n| upto.get(&format!("{book}/{thread}")).is_some_and(|u| n <= *u));
    // a thread done for you: out of the open ones, with what waited there
    let done: HashSet<String> = cleared.iter().filter_map(|c| c.done_thread().map(|t| format!("{}/{t}", c.book_id))).collect();
    if !done.is_empty() {
        data.for_you.iter_mut().for_each(|l| l.retain(|t| !done.contains(&format!("{}/{}", t.book_id, t.thread))));
        data.waits.retain(|w| !done.contains(&format!("{}/{}", w.book_id, w.thread)));
    }
    data.waits.retain(|w| !exact.contains(&format!("{}/{}", w.book_id, w.r#ref)) && !(w.r#ref.starts_with(['m', 'r']) && swept(&w.book_id, &w.thread, id(&w.r#ref))));
    data.mentions.retain(|m| !exact.contains(&format!("{}/d{}", m.book_id, m.msg_id)) && !swept(&m.book_id, &m.thread, Some(m.msg_id)));
}

// ---- what the home sends to a room for an item (web inbox.ts answer / approve / reject / complete*) ----

/// An action on the open item, or ✓ on a task / an open thread.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// "Aprovar" on your task in review: `task.status done`.
    Approve,
    /// "Reprovar": back to `doing`.
    Reject,
    /// One of your Claude's question's buttons: your answer in its thread, `reply_to` the question.
    Choose(String),
    /// ✓ (Concluir) on one of your open tasks.
    CompleteTask,
    /// ✓ (Concluir) on an open thread of yours: `epic.done`.
    CompleteThread,
}

/// One room command for an item: where it goes, what it says, the key it hides once the room took it, and the
/// notice it ends with.
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub card: String,
    pub book: String,
    pub thread: String,
    pub cmd: Value,
    pub hide: String,
    pub notice: &'static str,
}

/// The room command for `act` on `card` (None: it does not apply to this item, as the web's guards).
pub fn command(card: &Card, act: &Act, client_id: &str) -> Option<Command> {
    // a wait read without its thread is the room's main thread (the server writes "main"; the lenient read may not)
    let thread_of = |w: &Wait| if w.thread.is_empty() { "main".to_string() } else { w.thread.clone() };
    let out = |w: &Wait, cmd: Value, notice: &'static str| Command {
        card: card.key.clone(),
        book: w.book_id.clone(),
        thread: thread_of(w),
        cmd,
        hide: format!("{}/{}", w.book_id, w.r#ref),
        notice,
    };
    match act {
        Act::Approve | Act::Reject => {
            let w = card.wait.as_ref().filter(|w| card.kind == Kind::Review && w.r#ref.len() > 1 && w.r#ref.starts_with('t'))?;
            let (status, notice) = if *act == Act::Approve { ("done", "Tarefa aprovada") } else { ("doing", "Tarefa devolvida") };
            Some(out(w, serde_json::json!({"t": "task.status", "id": &w.r#ref[1..], "status": status}), notice))
        }
        Act::Choose(value) => {
            let w = card.wait.as_ref().filter(|_| card.kind == Kind::Claude)?;
            let id: i64 = w.r#ref.strip_prefix('a').filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()?;
            card.choices.as_ref().filter(|c| !c.multi && !c.closed && c.options.contains(value))?;
            let cmd = serde_json::json!({"t": "msg", "thread": thread_of(w), "text": value, "files": [], "reply_to": id, "client_id": client_id, "sent_via": crate::actions::SENT_VIA});
            Some(out(w, cmd, "Resposta enviada"))
        }
        Act::CompleteTask => {
            let t = card.task.as_ref().filter(|_| card.kind == Kind::Task)?;
            Some(Command {
                card: card.key.clone(),
                book: t.book_id.clone(),
                thread: if t.epic_id.is_empty() { "main".into() } else { t.epic_id.clone() },
                cmd: serde_json::json!({"t": "task.status", "id": t.task_id, "status": "done"}),
                hide: format!("{}/t{}", t.book_id, t.task_id),
                notice: "Tarefa concluída",
            })
        }
        Act::CompleteThread => {
            let w = card.wait.as_ref().filter(|w| card.kind == Kind::Thread && w.r#ref.len() > 1 && w.r#ref.starts_with('e'))?;
            Some(out(w, serde_json::json!({"t": "epic.done", "id": &w.r#ref[1..], "done": true}), "Thread concluída"))
        }
    }
}

/// How long a resolved row takes to fold away (web `exit()`).
pub const LEAVE: Duration = Duration::from_millis(200);
/// How long a notice ("Tarefa aprovada") stays (web `say`).
pub const NOTICE: Duration = Duration::from_millis(2400);

// ---- the list's filter (Bia, Dec 2026: "see only the pending ones, or only done, or all") ----

/// Which rows the one list shows. The app always starts on Pending; the choice lasts while it runs (never stored).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Filter {
    /// The rows that wait on you: a red number, or a request (its purple verb).
    #[default]
    Pending,
    All,
    /// The threads for you that are done: the server gives the latest DONE_MAX (`Inbox::done_threads`).
    Done,
}

impl Filter {
    pub const EACH: [Filter; 3] = [Filter::Pending, Filter::All, Filter::Done];

    pub fn label(self) -> &'static str {
        match self {
            Filter::Pending => tr("Pendentes"),
            Filter::All => tr("Todas"),
            Filter::Done => tr("Concluídas"),
        }
    }
}

/// The done threads `GET /api/inbox/threads` gives at most (decocms/chat src/forYou.ts FOR_YOU_DONE_MAX).
pub const DONE_MAX: usize = 20;
/// The done threads are read again at most this often while they are on screen.
const DONE_EVERY: Duration = Duration::from_secs(5);

/// Whether a row waits on you: exactly what it draws, its red number or its request's verb and dot.
pub fn waits_on_you(row: &Row) -> bool {
    row.request.is_some() || row.card.badge().is_some()
}

/// A row that stays only because it is open: what it asked is answered or read, so no number and no verb.
fn quiet(card: &Card) -> Row {
    let card = Card { wait: None, waits: vec![], mentions: vec![], folded: vec![], count: 1, choices: None, message_id: None, ..card.clone() };
    Row { card, section: Section::Rest, request: None }
}

// ---- the home's state: the answer, the tab, the open item, ✓'s Undo window (web inbox.ts + HomeDesk) ----

#[derive(Default)]
pub struct Inbox {
    /// The last answer (None: not read yet).
    pub data: Option<InboxResult>,
    /// The last read failed (the list keeps the answer before it).
    pub error: Option<String>,
    /// The item open on the right, by key; None: the tab's first.
    pub chosen: Option<String>,
    /// Its place in the list: when it leaves (resolved), the one under it opens.
    pub at: usize,
    /// ✕ / Esc closed the right side until an item is picked.
    pub closed: bool,
    /// The item shown last: when it leaves the list (answered, cleared) it stays open, with what you just sent,
    /// until another is picked or it is closed (web HomeDesk `kept`, PO #5569).
    pub kept: Option<Card>,
    /// The open item is the kept one, gone from the list: it shows, with nothing left to act on (web `gone`).
    pub gone: bool,
    /// Resolved here and not gone from the server's answer yet: `${book_id}/${ref}`.
    pub hidden: HashSet<String>,
    /// The Undo window: what ✓ took, and when it goes to the server.
    later: Option<(Vec<Clear>, Instant)>,
    /// Sent and accepted, hidden until an answer no longer has them.
    sent: Vec<(String, Instant)>,
    /// The last ✓ failed on the server: "Não deu pra resolver agora".
    pub failed: bool,
    /// `DECO_INBOX_DEMO=1`: sample data, nothing read or sent.
    pub demo: bool,
    /// Your visit before this one (ms), kept in eframe storage: items newer than it get the red "new" dot (web
    /// HomeDesk `fresh`, `vb:home-visit`). None: nothing is new (first visit, or a scripted run).
    pub last_visit: Option<f64>,
    /// When this visit started (what the next visit compares with), saved on quit.
    pub this_visit: Option<f64>,
    /// What happened, in order (the probe's verdict): "hide <key>", "undo", "send <keys>", "landed", "failed".
    pub trace: Vec<String>,
    /// The keyboard's row (web `cursor`), apart from the open one; `ring`: it moved by keys (focus-visible).
    pub cursor: Option<String>,
    pub ring: bool,
    /// x: the asks picked for "Resolver selecionados" (web `selected`).
    pub selected: HashSet<String>,
    /// ?: the key hints under the home.
    pub hints: bool,
    /// The last notice and when it showed.
    pub notice: Option<(String, Instant)>,
    /// Rows folding away (card key → since when); a task / thread stays folded until its room answers.
    pub leaving: HashMap<String, Instant>,
    /// ✓'d rows still folding: what they clear once the fold ends (then the Undo window).
    folding: Vec<(Vec<String>, Vec<Clear>, Instant)>,
    /// Items whose room command is on its way (their buttons are off).
    pub acting: HashSet<String>,
    /// The row a briefing button or name points at (pointer or focus): it lights in the list (web `onlight`).
    pub light: Option<String>,
    /// The next page asked for (its cursor), until it comes.
    pub asked_more: Option<String>,
    /// The list's filter (not stored: each start is on Pending).
    pub filter: Filter,
    /// The open row of Pending: it stays in the list once read or answered, until another opens or it is closed.
    held: Option<Card>,
    /// Where the keyboard's row was in the list: j/k go on from there when it left.
    cursor_at: usize,
    /// The done threads (None: not read yet), and why the last read failed.
    pub done_threads: Option<Vec<InboxThread>>,
    pub done_error: Option<String>,
    /// They may have changed since they were read; a read is on its way; when the last one was asked for.
    done_stale: bool,
    done_asking: bool,
    done_at: Option<Instant>,
    /// Threads ✓'d here, by their key in `hidden`: shown under Concluídas until the server's own list is read again. With
    /// each, the time of the newest thing that waited there: a later one brings the thread back.
    mine: HashMap<String, (InboxThread, i64)>,
}

impl Inbox {
    /// The account signed out: its answer, open item and pending ✓s go (a ✓ still in its Undo window is not sent: the
    /// session that would send it is over).
    pub fn forget(&mut self) {
        (self.data, self.error, self.chosen, self.kept, self.later) = (None, None, None, None, None);
        (self.at, self.closed, self.gone, self.failed) = (0, false, false, false);
        self.hidden.clear();
        self.sent.clear();
        (self.filter, self.held, self.cursor) = (Filter::default(), None, None);
        self.mine.clear();
        (self.done_threads, self.done_error, self.done_stale, self.done_asking, self.done_at) = (None, None, false, false, None);
    }
}

/// The filter.
impl Inbox {
    /// Every row of the one list, whatever the filter (the briefing reads these).
    pub fn all_rows(&self) -> Vec<Row> {
        let mut rows = self.data.as_ref().map(|d| one_list(d, &self.lists())).unwrap_or_default();
        rows.retain(|r| !r.card.item.as_ref().is_some_and(|t| self.hidden.contains(&Clear::thread_done(&t.book_id, &t.thread).key())));
        rows
    }

    /// The done threads as rows, the latest first. One open again (it is in `all`) is no longer done.
    fn done_rows(&self, all: &[Row]) -> Vec<Row> {
        let Some(data) = &self.data else { return vec![] };
        let mut seen = HashSet::new();
        let mut out: Vec<Row> = self
            .mine
            .values()
            .map(|(t, _)| t)
            .chain(self.done_threads.iter().flatten().filter(|t| is_done(t)))
            .filter(|t| seen.insert((&t.book_id, &t.thread)))
            .map(|t| {
                // its red number, when something new was said there; nothing done asks for an action
                let here = self.hidden.contains(&Clear::thread_done(&t.book_id, &t.thread).key()); // ✓ read it
                let waits = data.waits.iter().filter(|w| !here && w.book_id == t.book_id && w.thread == t.thread && w.r#ref.starts_with('u')).cloned().collect();
                Row { card: thread_card(t.clone(), waits, &data.who), section: Section::Rest, request: None }
            })
            .filter(|r| !all.iter().any(|a| a.card.key == r.card.key))
            .collect();
        out.sort_by(|a, b| b.card.ts.total_cmp(&a.card.ts));
        out
    }

    /// The rows on screen: `all` through the filter. "Você" stays pinned in each.
    pub fn shown(&self, all: &[Row]) -> Vec<Row> {
        let pinned = |r: &&Row| r.section == Section::Pinned;
        match self.filter {
            Filter::All => all.to_vec(),
            Filter::Done => all.iter().filter(pinned).cloned().chain(self.done_rows(all)).collect(),
            Filter::Pending => {
                let held = self.held.as_ref();
                let mut out: Vec<Row> = all.iter().filter(|r| pinned(r) || waits_on_you(r) || held.is_some_and(|h| h.key == r.card.key)).cloned().collect();
                // read, it may be in no answer any more (a conversation's row, a thread past the first page)
                if let Some(h) = held.filter(|h| !out.iter().any(|r| r.card.key == h.key)) {
                    let at = out.iter().position(|r| r.section == Section::Rest && r.card.ts < h.ts).unwrap_or(out.len());
                    out.insert(at, quiet(h));
                }
                out
            }
        }
    }

    /// Every card an open item can be, whatever the filter: changing it never closes what you are reading.
    pub fn known(&self, all: &[Row]) -> Vec<Card> {
        all.iter().cloned().chain(self.done_rows(all)).map(|r| r.card).collect()
    }

    /// Once a frame, before `shown`: the open row is held while Pending shows it.
    pub fn hold(&mut self, all: &[Row]) {
        let open = self.chosen.as_deref().filter(|_| self.filter == Filter::Pending && !self.closed);
        let was = self.held.take().filter(|h| open == Some(h.key.as_str()));
        self.held = match open.and_then(|k| all.iter().find(|r| r.card.key == k)) {
            Some(r) => (was.is_some() || waits_on_you(r)).then(|| r.card.clone()),
            None => was,
        };
    }

    /// Another filter: the open item stays open; the keyboard's row and x's picks were the other list's.
    pub fn set_filter(&mut self, filter: Filter) {
        if filter == self.filter {
            return;
        }
        (self.filter, self.held, self.cursor, self.ring) = (filter, None, None, false);
        self.selected.clear();
        if filter == Filter::Done {
            self.retry_done();
        }
    }

    /// Read the done threads now.
    pub fn retry_done(&mut self) {
        (self.done_stale, self.done_at, self.done_error) = (true, None, None);
    }

    /// Whether to ask for the done threads now: only while they are on screen, and not again and again.
    pub fn ask_done(&mut self, now: Instant) -> bool {
        let ask = self.filter == Filter::Done && self.done_stale && !self.done_asking && !self.demo && self.done_wait(now).is_zero();
        if ask {
            (self.done_stale, self.done_asking, self.done_at) = (false, true, Some(now));
        }
        ask
    }

    /// How long until they may be read again.
    fn done_wait(&self, now: Instant) -> Duration {
        self.done_at.map_or(Duration::ZERO, |at| DONE_EVERY.saturating_sub(now.duration_since(at)))
    }

    /// Until the next read of the done threads is due (a repaint then).
    pub fn done_left(&self, now: Instant) -> Option<Duration> {
        (self.filter == Filter::Done && self.done_stale && !self.done_asking && !self.demo).then(|| self.done_wait(now))
    }

    /// The done threads came, or why not (what was read before stays).
    pub fn done_answered(&mut self, r: Result<Vec<InboxThread>, String>) {
        if !std::mem::take(&mut self.done_asking) {
            return; // asked before the account signed out
        }
        match r {
            Ok(threads) => {
                (self.done_threads, self.done_error) = (Some(threads), None);
                // the server's list has them now (one still in its Undo window, or just sent, is not there yet)
                let hidden = &self.hidden;
                self.mine.retain(|k, _| hidden.contains(k));
            }
            Err(e) => self.done_error = Some(e),
        }
    }
}

impl Inbox {
    pub fn lists(&self) -> Lists {
        self.data.as_ref().map(|d| lists(d, &self.hidden)).unwrap_or_default()
    }

    /// A new answer: what was sent and is gone from it shows again if it ever comes back.
    pub fn answered(&mut self, data: InboxResult, now: Instant) {
        self.came_back(&data);
        let open = data.for_you.iter().flatten().filter(|t| !is_done(t)).map(|t| (&t.book_id, &t.thread));
        let waiting = data.waits.iter().filter(|w| !w.thread.is_empty()).map(|w| (&w.book_id, &w.thread));
        let listed: HashSet<String> = open.chain(waiting).map(|(b, t)| Clear::thread_done(b, t).key()).collect();
        let present: HashSet<String> =
            data.waits.iter().chain(&data.threads).map(|w| format!("{}/{}", w.book_id, w.r#ref))
                .chain(data.mentions.iter().map(|m| format!("{}/d{}", m.book_id, m.msg_id)))
                // a task Concluir hid (`book/t<task>`): hidden while the answer still lists it as open
                .chain(data.tasks.iter().map(|t| format!("{}/t{}", t.book_id, t.task_id)))
                // a thread ✓'d: an answer read before the server had it still lists it
                .chain(listed.iter().cloned())
                .collect();
        let hidden = &mut self.hidden;
        self.sent.retain(|(k, at)| {
            let keep = present.contains(k) && now.duration_since(*at) < SENT_HOLD;
            if !keep {
                hidden.remove(k);
            }
            keep
        });
        // listed and no longer hidden: it is open again
        self.mine.retain(|k, _| hidden.contains(k) || !listed.contains(k));
        self.data = Some(data);
        self.error = None;
        self.asked_more = None;
        self.done_stale = true;
    }

    /// Something new waits in a thread ✓'d here (a message for you, a question, a review: not the offer to close it): it
    /// shows again at once. Inside the Undo window, its ✓ is not sent.
    fn came_back(&mut self, data: &InboxResult) {
        let back: Vec<String> = (self.mine.iter())
            .filter(|(_, (t, newest))| data.waits.iter().any(|w| w.book_id == t.book_id && w.thread == t.thread && !w.r#ref.starts_with('e') && w.ts > *newest))
            .map(|(k, _)| k.clone())
            .collect();
        for k in back {
            self.trace.push(format!("back {k}"));
            self.mine.remove(&k);
            self.hidden.remove(&k);
            self.sent.retain(|s| s.0 != k);
            if let Some((items, _)) = self.later.as_mut() {
                items.retain(|c| c.key() != k);
            }
        }
        self.later = self.later.take().filter(|l| !l.0.is_empty());
    }

    /// The next page of `/api/inbox/threads` (web inbox.ts loadMore): its rows join the list, once each. An empty
    /// page with no cursor (it failed) lets the foot ask again.
    pub fn more(&mut self, page: ThreadsPage) {
        let failed = page.threads.is_empty() && page.next.is_none();
        let asked = self.asked_more.take();
        let Some(data) = self.data.as_mut().filter(|d| d.for_you.is_some() && !failed && asked.is_some() && asked == d.next) else { return };
        let list = data.for_you.get_or_insert_with(Vec::new);
        let known: HashSet<String> = list.iter().map(|t| format!("{}/{}", t.book_id, t.thread)).collect();
        list.extend(page.threads.into_iter().filter(|t| !known.contains(&format!("{}/{}", t.book_id, t.thread))));
        data.next = page.next;
    }

    /// ✓ on a card: it leaves the list now and goes to the server when the Undo window closes. A window still open
    /// closes first: what it held is returned, to send now.
    #[cfg(test)]
    pub fn resolve(&mut self, card: &Card, now: Instant) -> Option<Vec<Clear>> {
        self.resolve_later(card.clears(), now)
    }

    /// Several at once (web resolveLater): the ones not already hidden leave now, the window holds them all.
    pub fn resolve_later(&mut self, items: Vec<Clear>, now: Instant) -> Option<Vec<Clear>> {
        let picked: Vec<Clear> = items.into_iter().filter(|c| !self.hidden.contains(&c.key())).collect();
        if picked.is_empty() {
            return None;
        }
        let flushed = self.flush();
        // resolved on purpose: an open row of Pending goes too
        if self.held.as_ref().is_some_and(|h| h.clears().iter().any(|c| picked.contains(c))) {
            self.held = None;
        }
        let rows = if picked.iter().any(|c| c.done_thread().is_some()) { self.all_rows() } else { vec![] };
        for r in &rows {
            let Some(item) = &r.card.item else { continue };
            let key = Clear::thread_done(&item.book_id, &item.thread).key();
            if picked.iter().any(|c| c.key() == key) {
                let newest = r.card.waits.iter().map(|w| w.ts).max().unwrap_or(0);
                self.mine.insert(key, (InboxThread { done: true, ..item.clone() }, newest));
            }
        }
        for c in &picked {
            self.trace.push(format!("hide {}", c.key()));
            self.hidden.insert(c.key());
        }
        self.later = Some((picked, now + UNDO));
        self.failed = false;
        flushed
    }

    /// Desfazer: the cards in the window come back; nothing reaches the server.
    pub fn undo(&mut self) -> bool {
        let Some((items, _)) = self.later.take() else { return false };
        for c in &items {
            self.hidden.remove(&c.key());
            self.mine.remove(&c.key());
        }
        self.trace.push("undo".into());
        true
    }

    /// How many asks the Undo toast offers back (0: no toast).
    pub fn undoing(&self) -> usize {
        self.later.as_ref().map_or(0, |l| l.0.len())
    }

    /// The toast's words: what ✓ did.
    pub fn undo_text(&self) -> String {
        match self.later.as_ref().map(|l| l.0.as_slice()) {
            Some([one]) if one.done_thread().is_some() => tr("Concluída só para você").into(),
            Some([_]) => tr("1 pedido resolvido").into(),
            l => trf("{n} pedidos resolvidos", &[("n", &l.map_or(0, <[_]>::len).to_string())]),
        }
    }

    /// The window closed: what to send now.
    pub fn due(&mut self, now: Instant) -> Option<Vec<Clear>> {
        if self.later.as_ref().is_some_and(|l| now >= l.1) { self.flush() } else { None }
    }

    /// Close the window now (the home closes, another ✓): what it held, to send.
    pub fn flush(&mut self) -> Option<Vec<Clear>> {
        let (items, _) = self.later.take()?;
        self.trace.push(format!("send {}", items.iter().map(Clear::key).collect::<Vec<_>>().join(",")));
        Some(items)
    }

    /// Until the window closes (a repaint then).
    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        self.later.as_ref().map(|l| l.1.saturating_duration_since(now))
    }

    /// The server's answer to a send: accepted, they stay hidden until an answer drops them; refused, they come back.
    pub fn landed(&mut self, items: &[Clear], ok: bool, now: Instant) {
        if ok {
            // out of this copy too (its held @mentions, the thread's older messages): an answer read before the
            // server cleared them cannot bring them back
            if let Some(d) = self.data.as_mut() {
                prune(d, items);
            }
            self.sent.extend(items.iter().map(|c| (c.key(), now)));
            self.trace.push("landed".into());
        } else {
            for c in items {
                self.hidden.remove(&c.key());
                self.mine.remove(&c.key());
            }
            self.failed = true;
            self.trace.push("failed".into());
        }
    }

    /// Back to the briefing (`/?inbox`, the rail's cube): nothing open, no cursor.
    pub fn pick(&mut self) {
        (self.chosen, self.at, self.closed, self.cursor) = (None, 0, false, None);
    }

    /// An item clicked: it opens on the right.
    pub fn choose(&mut self, order: &[Card], key: &str) {
        self.at = order.iter().position(|c| c.key == key).unwrap_or(0);
        (self.chosen, self.closed, self.cursor) = (Some(key.to_string()), false, Some(key.to_string()));
    }

    /// The item open on the right: the chosen one; when it left the list, the one now at its place. Nothing chosen:
    /// nothing (the briefing shows there, Pamela's Inbox v2; the list's first item no longer opens by itself).
    pub fn open<'a>(&'a self, order: &'a [Card]) -> Option<&'a Card> {
        if self.closed {
            return None;
        }
        let chosen = self.chosen.as_ref()?;
        let found = order.iter().find(|c| &c.key == chosen);
        let kept = self.kept.as_ref().filter(|c| self.chosen.as_ref() == Some(&c.key));
        found.or(kept).or_else(|| order.get(self.at.min(order.len().saturating_sub(1))))
    }

    /// Once a frame with the item open: a listed one is the one kept (and the chosen one, as the web's effect).
    pub fn keep(&mut self, open: Option<&Card>, order: &[Card]) {
        self.gone = open.is_some_and(|c| !order.iter().any(|o| o.key == c.key));
        if let Some(c) = open.filter(|_| !self.gone) {
            if self.kept.as_ref().is_none_or(|k| k != c) {
                self.kept = Some(c.clone());
            }
            if self.chosen.as_deref() != Some(c.key.as_str()) {
                self.chosen = Some(c.key.clone());
            }
        }
    }
    /// The asks picked with x, in the list's order (web `picked`).
    pub fn picked(&self, order: &[Card]) -> Vec<Card> {
        order.iter().filter(|c| c.kind == Kind::Ask && self.selected.contains(&c.key)).cloned().collect()
    }

    /// j/k: the cursor one row down / up (from none: the first row; from a row that left: the one at its place).
    pub fn step(&mut self, order: &[Card], down: bool) {
        if order.is_empty() {
            return;
        }
        let at = match &self.cursor {
            None => -1,
            Some(k) => order.iter().position(|c| &c.key == k).map_or(self.cursor_at as i64 - i64::from(down), |i| i as i64),
        };
        let to = (at + if down { 1 } else { -1 }).clamp(0, order.len() as i64 - 1);
        if let Some(c) = order.get(to.max(0) as usize) {
            (self.cursor, self.ring, self.cursor_at) = (Some(c.key.clone()), true, to.max(0) as usize);
        }
    }

    /// Once a frame: where the keyboard's row is in the list on screen.
    pub fn place_cursor(&mut self, order: &[Card]) {
        if let Some(i) = self.cursor.as_ref().and_then(|k| order.iter().position(|c| &c.key == k)) {
            self.cursor_at = i;
        }
    }

    /// The row under the cursor.
    pub fn current<'a>(&self, order: &'a [Card]) -> Option<&'a Card> {
        self.cursor.as_ref().and_then(|k| order.iter().find(|c| &c.key == k))
    }

    /// x on the cursor's row: an ask is picked or let go.
    pub fn toggle(&mut self, card: &Card) {
        if card.kind == Kind::Ask && !self.selected.remove(&card.key) {
            self.selected.insert(card.key.clone());
        }
    }

    /// ✓ on these rows (web HomeDesk `done`): the cursor moves past them; a task / an open thread is done in its room
    /// (the commands returned, the rows fold until it answers); the rest fold away and then leave with Undo (`tick`).
    pub fn done(&mut self, cards: &[Card], order: &[Card], now: Instant) -> Vec<Command> {
        let gone: HashSet<&str> = cards.iter().map(|c| c.key.as_str()).collect();
        if let Some(i) = self.cursor.as_ref().and_then(|k| order.iter().position(|c| &c.key == k)).filter(|i| gone.contains(order[*i].key.as_str())) {
            self.cursor = order[i + 1..].iter().find(|c| !gone.contains(c.key.as_str())).map(|c| c.key.clone());
        }
        let mut out = vec![];
        let mut clears = vec![];
        let mut fold = vec![];
        for c in cards {
            if self.leaving.contains_key(&c.key) {
                continue; // already on its way out
            }
            self.selected.remove(&c.key);
            let act = match c.kind {
                Kind::Task => Some(Act::CompleteTask),
                Kind::Thread => Some(Act::CompleteThread),
                _ => None,
            };
            if let Some(act) = act {
                if let Some(cmd) = command(c, &act, "").filter(|_| self.acting.insert(c.key.clone())) {
                    self.leaving.insert(c.key.clone(), now);
                    out.push(cmd);
                }
                continue;
            }
            let more = c.clears();
            if !more.is_empty() {
                self.leaving.insert(c.key.clone(), now);
                fold.push(c.key.clone());
                clears.extend(more);
            }
        }
        if !clears.is_empty() {
            let mut seen = HashSet::new();
            clears.retain(|c| seen.insert(c.key()));
            self.trace.push(format!("fold {}", fold.join(",")));
            self.folding.push((fold, clears, now + LEAVE));
        }
        out
    }

    /// Once a frame: a fold that ended goes to the Undo window (what an older window held is returned, to send now).
    pub fn tick(&mut self, now: Instant) -> Option<Vec<Clear>> {
        let (due, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.folding).into_iter().partition(|f| now >= f.2);
        self.folding = rest;
        let mut items = vec![];
        for (rows, clears, _) in due {
            // the rows are hidden now (resolve_later): their fold is over
            for k in rows {
                self.leaving.remove(&k);
            }
            items.extend(clears);
        }
        if items.is_empty() {
            return None;
        }
        self.resolve_later(items, now)
    }

    /// Until the next fold ends (a repaint then).
    pub fn folding_left(&self, now: Instant) -> Option<Duration> {
        self.folding.iter().map(|f| f.2.saturating_duration_since(now)).min()
    }

    /// How far a row has folded away (0 → 1), None: it is not leaving.
    pub fn fold(&self, key: &str, now: Instant) -> Option<f32> {
        self.leaving.get(key).map(|at| (now.duration_since(*at).as_secs_f32() / LEAVE.as_secs_f32()).min(1.0))
    }

    /// An Aprovar / Reprovar / choice: its buttons are off until the room answers (false: already on its way).
    pub fn act(&mut self, key: &str) -> bool {
        self.acting.insert(key.to_string())
    }

    /// The room answered a command: taken, its item is hidden (until an answer drops it); either way a notice says so.
    pub fn acted(&mut self, cmd: &Command, ok: bool, now: Instant) {
        self.acting.remove(&cmd.card);
        self.leaving.remove(&cmd.card);
        if ok && !cmd.hide.is_empty() {
            self.hidden.insert(cmd.hide.clone());
            self.sent.push((cmd.hide.clone(), now));
            if self.held.as_ref().is_some_and(|h| h.key == cmd.card) {
                self.held = None;
            }
        }
        self.trace.push(format!("{} {}", if ok { "acted" } else { "refused" }, cmd.hide));
        if !ok || !cmd.notice.is_empty() {
            self.say(if ok { tr(cmd.notice) } else { tr("Não deu pra enviar. Tente de novo.") }, now);
        }
    }

    pub fn say(&mut self, text: &str, now: Instant) {
        self.notice = Some((text.to_string(), now));
    }

    /// The notice to show now (none while the Undo toast is up, web `!$inbox.undo && notice`).
    pub fn notice(&self, now: Instant) -> Option<&str> {
        self.notice.as_ref().filter(|n| self.undoing() == 0 && now.duration_since(n.1) < NOTICE).map(|n| n.0.as_str())
    }
}

// ---- sample data (`DECO_INBOX_DEMO=1`: screenshots and the ✓/Desfazer probe without an account) ----

pub fn demo(now: f64) -> InboxResult {
    let min = 60_000.0;
    let w = |book: &str, room: &str, r: &str, thread: &str, topic: Option<&str>, author: &str, name: Option<&str>, text: &str, ago: f64| Wait {
        book_id: book.into(),
        room: room.into(),
        r#ref: r.into(),
        thread: thread.into(),
        topic: topic.map(String::from),
        author: author.into(),
        author_name: name.map(String::from),
        text: text.into(),
        ts: (now - ago * min) as i64,
        about: None,
    };
    let me = "ana@example.test";
    let mut claude = w("r1", "Lançamento", "a41", "be7c4b3e", Some("Paridade do desktop"), me, Some("Ana"), "⏸ Seu Claude pede permissão: rodar `cargo test` no repositório?", 12.0);
    claude.about = Some(r#"{"options":["Permitir","Negar"]}"#.into());
    let mut reply = w("dm1", "Você", "r52", "main", None, "ai", None, "Pronto: a sala **Vendas** tem 3 pedidos esperando você.", 95.0);
    reply.about = Some("O que está parado nas minhas salas?".into());
    let waits = vec![
        w("r1", "Lançamento", "m17", "main", None, "bia@example.test", Some("Bia Souza"), "@ana pode revisar o texto da página antes das 15h?", 3.0),
        claude,
        w("r2", "Vendas", "tk9", "5e000001", Some("Proposta do cliente"), "bia@example.test", Some("Bia Souza"), "Revisar a proposta", 40.0),
        reply,
        w("r2", "Vendas", "m88", "main", None, "davi@example.test", Some("Davi"), "Alguém sabe quando o relatório fecha?", 60.0 * 26.0),
        w("r1", "Lançamento", "e5e000002", "5e000002", Some("Checklist do lançamento"), "", None, "review|3/3", 60.0 * 5.0),
    ];
    let threads = vec![w("r2", "Vendas", "e5e000003", "5e000003", Some("Planilha de metas"), "", None, "doing|1/4", 60.0 * 30.0)];
    let mentions = vec![InboxMention {
        book_id: "r2".into(),
        room: "Vendas".into(),
        msg_id: 120,
        thread: "main".into(),
        author: "carla@example.test".into(),
        author_name: Some("Carla".into()),
        text: "Valeu @ana, ficou ótimo! Vou mandar pro time.".into(),
        ts: now - 7.0 * min,
    }];
    let task = |book: &str, room: &str, epic_id: &str, epic: &str, id: &str, title: &str, status: &str, due: Option<&str>| InboxTask {
        book_id: book.into(),
        room: room.into(),
        epic_id: epic_id.into(),
        epic: Some(epic.into()),
        task_id: id.into(),
        title: title.into(),
        status: status.into(),
        due: due.map(String::from),
    };
    let tasks = vec![
        task("r2", "Vendas", "5e000003", "Planilha de metas", "tq1", "Atualizar a meta de dezembro", "doing", Some("5 dez")),
        task("r2", "Vendas", "5e000003", "Planilha de metas", "tq2", "Conferir as fórmulas", "todo", None),
        task("r1", "Lançamento", "be7c4b3e", "Paridade do desktop", "tq3", "Capturar web e desktop", "todo", None),
    ];
    let who = Who { email: me.into(), name: "Ana Silva".into(), dm: "dm1".into(), ..Default::default() };
    // the one list's threads (/api/inbox/threads): the ones above, and two that are for you with nothing asked
    let t = |book: &str, room: &str, thread: &str, title: &str, why: &[&str], author: &str, name: &str, text: &str, ago: f64, status: &str, tasks: (u64, u64)| InboxThread {
        book_id: book.into(),
        room: room.into(),
        thread: thread.into(),
        title: title.into(),
        why: why.iter().map(|w| w.to_string()).collect(),
        creator: Some(author.into()).filter(|a: &String| !a.is_empty()),
        creator_agent: None,
        last: Some(ThreadLast { id: 1, author: author.into(), author_name: Some(name.into()).filter(|n: &String| !n.is_empty()), text: text.into(), ..Default::default() }),
        ts: now - ago * min,
        done: false,
        status: status.into(),
        tasks: ThreadTasks { done: tasks.0, total: tasks.1 },
    };
    let for_you = vec![
        t("r1", "Lançamento", "be7c4b3e", "Paridade do desktop", &["agent", "need"], me, "Ana", "Rodando os testes do inbox…", 12.0, "doing", (1, 3)),
        t("r2", "Vendas", "5e000001", "Proposta do cliente", &["need"], "bia@example.test", "Bia Souza", "Subi a versão 2, dá uma olhada", 40.0, "review", (2, 2)),
        t("r1", "Lançamento", "5e000002", "Checklist do lançamento", &["wrote", "need"], me, "Ana", "Tudo marcado ✅", 60.0 * 5.0, "review", (3, 3)),
        t("r2", "Vendas", "5e000003", "Planilha de metas", &["wrote"], "davi@example.test", "Davi", "Atualizei a aba de dezembro", 60.0 * 30.0, "doing", (1, 4)),
        t("r1", "Lançamento", "5e000004", "Roteiro do vídeo", &["mentioned"], "carla@example.test", "Carla", "@ana o que acha da abertura?", 25.0, "todo", (0, 0)),
        t("r3", "Design", "5e000005", "Ícones novos", &["wrote"], "bia@example.test", "Bia Souza", "Mandei no Figma", 60.0 * 50.0, "doing", (0, 0)),
    ];
    let mut waits = waits;
    // unread for you (u<thread>): the red number on those rows
    waits.push(w("r1", "Lançamento", "u5e000004", "5e000004", Some("Roteiro do vídeo"), "carla@example.test", Some("Carla"), "@ana o que acha da abertura?", 25.0));
    waits.push(w("r1", "Lançamento", "ube7c4b3e", "be7c4b3e", Some("Paridade do desktop"), "", None, "Seu agent espera você", 12.0));
    InboxResult { waits, mentions, tasks, threads, for_you: Some(for_you), next: None, who }
}

/// The demo's done threads.
pub fn demo_done(now: f64) -> Vec<InboxThread> {
    let t = |book: &str, room: &str, thread: &str, title: &str, text: &str, hours: f64| InboxThread {
        book_id: book.into(),
        room: room.into(),
        thread: thread.into(),
        title: title.into(),
        why: vec!["wrote".into()],
        creator: Some("bia@example.test".into()),
        last: Some(ThreadLast { id: 1, author: "bia@example.test".into(), author_name: Some("Bia Souza".into()), text: text.into(), ..Default::default() }),
        ts: now - hours * 3_600_000.0,
        done: true,
        status: "done".into(),
        ..Default::default()
    };
    vec![t("r1", "Lançamento", "5e000006", "Texto da página", "Publicado", 3.0), t("r2", "Vendas", "5e000007", "Contrato de novembro", "Assinado", 50.0)]
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    // the web's own fixtures (scripts/room-inbox.test.ts)
    fn wait(r: &str, ts: f64, book: &str) -> Wait {
        Wait {
            book_id: book.into(),
            room: "Room".into(),
            r#ref: r.into(),
            thread: "main".into(),
            topic: None,
            author: "me@test.com".into(),
            author_name: Some("Me".into()),
            text: r.into(),
            ts: ts as i64,
            about: None,
        }
    }
    fn mention(id: i64, ts: f64, book: &str) -> InboxMention {
        InboxMention {
            book_id: book.into(),
            room: "Room".into(),
            msg_id: id,
            thread: "main".into(),
            author: "other@test.com".into(),
            author_name: Some("Other".into()),
            text: format!("Mention {id}"),
            ts,
        }
    }
    fn task(id: &str, book: &str) -> InboxTask {
        InboxTask { book_id: book.into(), room: "Room".into(), epic_id: "other".into(), epic: Some("Other".into()), task_id: id.into(), title: format!("Task {id}"), status: "todo".into(), due: None }
    }
    fn data(waits: Vec<Wait>, mentions: Vec<InboxMention>, tasks: Vec<InboxTask>) -> InboxResult {
        InboxResult { waits, mentions, tasks, ..Default::default() }
    }
    fn keys(cards: &[Card]) -> Vec<&str> {
        cards.iter().map(|c| c.key.as_str()).collect()
    }

    #[test]
    fn room_inbox_is_oldest_first_without_repeated_message_cards() {
        // "room Inbox projects oldest-first asks/Claude/mentions without repeated message cards"
        let d = data(vec![wait("m7", 4.0, "aaaaaa"), wait("a9", 1.0, "aaaaaa"), wait("tt1", 2.0, "aaaaaa")], vec![mention(7, 3.0, "aaaaaa"), mention(11, 3.0, "aaaaaa")], vec![task("t1", "aaaaaa"), task("t2", "aaaaaa")]);
        let v = model(&d, Some("aaaaaa"), &HashSet::new());
        let got: Vec<(Kind, Option<i64>)> = v.messages.iter().map(|m| (m.kind, m.message_id)).collect();
        // one row per thread: mention 11 and ask 7 (both in main) are one row, the newest leads, with the count
        assert_eq!(got, vec![(Kind::Claude, Some(9)), (Kind::Ask, Some(7))]);
        assert_eq!((v.messages[1].count, v.messages[1].waits.len(), v.messages[1].mentions.len()), (2, 1, 1));
        assert_eq!(v.messages[1].key, "th:aaaaaa:main");
        assert_eq!(v.oks.iter().map(|w| w.r#ref.as_str()).collect::<Vec<_>>(), vec!["tt1"]);
        assert_eq!(v.groups.iter().flat_map(|g| g.tasks.iter().map(|t| t.task_id.as_str())).collect::<Vec<_>>(), vec!["t2"]);
        assert_eq!(v.groups[0].tasks[0], d.tasks[1]);
    }

    #[test]
    fn open_threads_take_the_fresher_copy_and_are_never_asks() {
        // "your open threads: never an ask, the fresher copy from your waits, quiet ones from the Inbox's list"
        let ready = Wait { thread: "T1".into(), text: "review|2/2".into(), ..wait("eT1", 5.0, "aaaaaa") };
        let quiet = Wait { thread: "T2".into(), text: "todo|0/3".into(), author: String::new(), ..wait("eT2", 3.0, "aaaaaa") };
        let d = InboxResult { waits: vec![wait("m7", 4.0, "aaaaaa"), ready.clone()], threads: vec![Wait { text: "doing|1/2".into(), ..ready }, quiet], ..Default::default() };
        let v = model(&d, None, &HashSet::new());
        assert_eq!(v.messages.iter().map(|m| m.kind).collect::<Vec<_>>(), vec![Kind::Ask]);
        assert_eq!(v.threads.iter().map(|w| (w.r#ref.as_str(), w.text.as_str())).collect::<Vec<_>>(), vec![("eT1", "review|2/2"), ("eT2", "todo|0/3")]);
        let t = thread_wait(&v.threads[0]).unwrap();
        assert_eq!((t.label(), t.done, t.total), ("Pronta pra fechar", 2, 2));
        let stale = thread_wait(&Wait { author: "ai".into(), ..v.threads[1].clone() }).unwrap();
        assert_eq!((stale.label(), stale.done, stale.total), ("Parada há 3 dias", 0, 3));
        assert_eq!(thread_wait(&wait("m7", 1.0, "a")), None, "only e<epic> waits are threads");
        assert_eq!(thread_wait(&Wait { text: "done|1/1".into(), ..wait("eX", 1.0, "a") }), None);
    }

    #[test]
    fn room_filter_and_task_wait_dedupe_keep_book_identities() {
        // "current/all room filtering and task-wait dedupe retain exact book identities"
        let d = data(vec![wait("tt1", 2.0, "aaaaaa")], vec![mention(1, 3.0, "aaaaaa"), mention(2, 1.0, "bbbbbb")], vec![task("t1", "aaaaaa"), task("t1", "bbbbbb")]);
        assert!(model(&d, Some("aaaaaa"), &HashSet::new()).groups.is_empty());
        let all = model(&d, None, &HashSet::new());
        assert_eq!(all.messages.iter().map(|m| m.book.as_str()).collect::<Vec<_>>(), vec!["bbbbbb", "aaaaaa"]);
        assert_eq!(all.groups.iter().map(|g| (g.book.as_str(), g.tasks[0].task_id.as_str())).collect::<Vec<_>>(), vec![("bbbbbb", "t1")]);
    }

    fn me() -> Who {
        Who::from_me(&json!({
            "email": "ana.silva@x.test", "name": "Ana Silva", "dm": "dmself",
            "friends": [{"email": "bia@x.test", "name": "Bia"}],
            "people": [{"email": "caio@x.test", "name": "Caio"}],
            "books": [{"id": "dmbia", "dm": 1, "members": "ana.silva@x.test,bia@x.test", "title": "Ana & Bia"}],
        }))
    }

    #[test]
    fn foryou_is_newest_first_with_ready_or_stale_threads_only() {
        let thread = |r: &str, text: &str, author: &str, ts: f64| Wait { thread: r[1..].into(), text: text.into(), author: author.into(), topic: Some(format!("T {r}")), ..wait(r, ts, "aaaaaa") };
        let own = |r: &str, ts: f64| Wait { thread: r.into(), ..wait(r, ts, "aaaaaa") };
        let mut d = data(
            vec![own("m1", 10.0), wait("a2", 30.0, "aaaaaa"), own("tk", 20.0), own("r4", 5.0), thread("eR", "review|2/2", "", 25.0)],
            vec![InboxMention { thread: "x9".into(), ..mention(9, 15.0, "aaaaaa") }],
            vec![task("t1", "aaaaaa")],
        );
        d.threads = vec![thread("eQ", "doing|0/1", "", 40.0), thread("eS", "todo|0/0", "ai", 1.0), thread("eR", "doing|1/2", "", 25.0)];
        d.who = me();
        let l = lists(&d, &HashSet::new());
        assert_eq!(keys(&l.foryou), vec!["w:aaaaaa:a2", "e:aaaaaa:eR", "w:aaaaaa:tk", "th:aaaaaa:x9", "th:aaaaaa:m1", "th:aaaaaa:r4", "e:aaaaaa:eS"]);
        let kinds: Vec<Kind> = l.foryou.iter().map(|c| c.kind).collect();
        assert_eq!(kinds, vec![Kind::Claude, Kind::Thread, Kind::Review, Kind::Mention, Kind::Ask, Kind::Reply, Kind::Thread]);
        // Tarefas: every open thread (the fresher copy first), then the open tasks; a quiet thread isn't in Pra você
        assert_eq!(keys(&l.tasks), vec!["e:aaaaaa:eR", "e:aaaaaa:eQ", "e:aaaaaa:eS", "t:aaaaaa:t1"]);
        assert_eq!(l.tasks[0].place, trf("{done}/{total} tarefas", &[("done", "2"), ("total", "2")]));
        assert_eq!(l.tasks[2].place, tr("Sem tarefas"));
        assert_eq!(l.tasks[3].place, "Other");
    }

    #[test]
    fn mentions_are_held_mentions_and_asks_that_at_you() {
        let ask = |r: &str, text: &str, ts: f64| Wait { text: text.into(), thread: r.into(), ..wait(r, ts, "aaaaaa") };
        let mut d = data(
            vec![
                ask("m1", "@Ana pode ver?", 1.0),
                ask("m2", "oi (@ana.silva) tudo bem", 2.0),
                ask("m3", "@ána, uma dúvida", 3.0), // the comma ends the handle, the accent folds: "ana"
                ask("m4", "fala com @bia", 4.0),
                ask("m5", "email ana@x.test", 5.0), // not an @ at a word's start
                ask("m6", "@ana. ok", 6.0),        // "ana." (a dot is part of a handle), as the web reads it
            ],
            vec![mention(7, 7.0, "aaaaaa")],
            vec![],
        );
        d.who = me();
        let l = lists(&d, &HashSet::new());
        assert_eq!(keys(&l.mentions), vec!["th:aaaaaa:main", "th:aaaaaa:m3", "th:aaaaaa:m2", "th:aaaaaa:m1"]);
        assert_eq!(me().handles(), vec!["ana", "ana.silva"]);
    }

    #[test]
    fn hidden_cards_leave_every_tab() {
        let mut d = data(vec![wait("m1", 1.0, "aaaaaa"), wait("tt9", 2.0, "aaaaaa")], vec![mention(5, 3.0, "aaaaaa")], vec![task("t1", "aaaaaa")]);
        d.who = me();
        let hidden: HashSet<String> = ["aaaaaa/m1", "aaaaaa/d5", "aaaaaa/tt1"].map(String::from).into();
        let l = lists(&d, &hidden);
        assert_eq!(keys(&l.foryou), vec!["w:aaaaaa:tt9"]);
        assert!(l.tasks.is_empty(), "a task leaves Tarefas by its own key");
    }

    #[test]
    fn names_rooms_and_people_as_the_web() {
        let who = me();
        assert_eq!(who.room_label("dmself", "Ana & Ana"), tr("Você"));
        assert_eq!(who.room_label("dmbia", "Ana & Bia"), "Bia");
        assert_eq!(who.room_label("r1", "Vendas"), "Vendas");
        let card = |kind, author: &str, name: Option<&str>| Card {
            key: "k".into(),
            kind,
            book: "r1".into(),
            room: "Vendas".into(),
            thread: "main".into(),
            place: String::new(),
            author: author.into(),
            author_name: name.map(String::from),
            text: "⏸ Seu Claude pede permissão: rodar os testes?".into(),
            about: String::new(),
            ts: 0.0,
            wait: None,
            mention: None,
            task: None,
            message_id: None,
            choices: None,
            open: None,
            waits: vec![],
            mentions: vec![],
            count: 1,
            folded: vec![],
            item: None,
        };
        assert_eq!(card(Kind::Ask, "zé@x.test", Some("Zé")).who(&who), "Zé");
        assert_eq!(card(Kind::Ask, "bia@x.test", None).who(&who), "Bia");
        assert_eq!(card(Kind::Ask, "caio@x.test", None).who(&who), "caio", "only friends name an author, else the handle");
        assert_eq!(card(Kind::Ask, "ai", None).who(&who), "@vibe");
        assert_eq!(card(Kind::Claude, "ana.silva@x.test", None).who(&who), tr("Seu Claude"));
        assert_eq!(card(Kind::Reply, "ana.silva@x.test", None).who(&who), tr("Seu Claude"));
        assert_eq!(card(Kind::Review, "bia@x.test", Some("Bia")).who(&who), tr("Sua tarefa"));
        assert_eq!(card(Kind::Claude, "", None).said(), "rodar os testes?");
        assert_eq!(card(Kind::Ask, "", None).said(), "⏸ Seu Claude pede permissão: rodar os testes?");
        assert_eq!(strip_opener("❓ Seu agent pergunta · **Deploy**: qual ambiente?"), Some("qual ambiente?"));
        assert_eq!(strip_opener("❓ Your agent pergunta qual?"), Some("qual?"));
    }

    #[test]
    fn what_check_clears() {
        let l = lists(&demo(1e12), &HashSet::new());
        for c in l.foryou.iter().chain(&l.tasks) {
            let keys: Vec<String> = c.clears().iter().map(Clear::key).collect();
            match c.kind {
                Kind::Task | Kind::Thread => assert!(keys.is_empty(), "{}: done in its room, not ✓", c.key),
                Kind::Mention => assert!(keys.iter().any(|k| k.contains("/d")), "{}: a held mention as d<msg>", c.key),
                _ => assert!(!keys.is_empty(), "{}", c.key),
            }
        }
        let review = l.foryou.iter().find(|c| c.kind == Kind::Review).expect("demo has a review");
        assert!(review.clears()[0].thread.is_none(), "a t<task> wait goes without its thread");
    }

    /// Every card of the demo, across the tabs and what Pra você folds.
    pub(crate) fn demo_cards() -> Vec<Card> {
        let l = lists(&demo(1e12), &HashSet::new());
        let all: Vec<Card> = l.foryou.iter().chain(&l.mentions).chain(&l.tasks).cloned().collect();
        all.iter().cloned().chain(all.iter().flat_map(|c| c.folded.clone())).collect()
    }

    #[test]
    fn the_item_actions_send_what_the_web_sends() {
        let cards = demo_cards();
        let by = |k: Kind| cards.iter().find(|c| c.kind == k).cloned().unwrap_or_else(|| panic!("no {k:?} in the demo"));
        let review = by(Kind::Review);
        let a = command(&review, &Act::Approve, "x").unwrap();
        assert_eq!((a.book.as_str(), a.thread.as_str(), a.hide.as_str(), a.notice), ("r2", "5e000001", "r2/tk9", "Tarefa aprovada"));
        assert_eq!(a.cmd, serde_json::json!({"t": "task.status", "id": "k9", "status": "done"}));
        let r = command(&review, &Act::Reject, "x").unwrap();
        assert_eq!((r.cmd["status"].as_str(), r.notice), (Some("doing"), "Tarefa devolvida"));
        let claude = by(Kind::Claude);
        let c = command(&claude, &Act::Choose("Permitir".into()), "cid").unwrap();
        assert_eq!(c.cmd, serde_json::json!({"t": "msg", "thread": "be7c4b3e", "text": "Permitir", "files": [], "reply_to": 41, "client_id": "cid", "sent_via": crate::actions::SENT_VIA}));
        assert_eq!((c.hide.as_str(), c.notice), ("r1/a41", "Resposta enviada"));
        assert_eq!(command(&claude, &Act::Choose("Talvez".into()), "cid"), None, "only one of its buttons");
        assert_eq!(command(&claude, &Act::Approve, "x"), None, "Aprovar is a review's");
        let task = by(Kind::Task);
        let t = command(&task, &Act::CompleteTask, "").unwrap();
        let it = task.task.as_ref().unwrap();
        assert_eq!(t.cmd, serde_json::json!({"t": "task.status", "id": it.task_id, "status": "done"}));
        assert_eq!((t.book.as_str(), t.thread.as_str(), t.hide.clone()), (it.book_id.as_str(), it.epic_id.as_str(), format!("{}/t{}", it.book_id, it.task_id)));
        let thread = by(Kind::Thread);
        let e = command(&thread, &Act::CompleteThread, "").unwrap();
        let w = thread.wait.as_ref().unwrap();
        assert_eq!(e.cmd, serde_json::json!({"t": "epic.done", "id": &w.r#ref[1..], "done": true}));
        assert_eq!(e.notice, "Thread concluída");
    }

    #[test]
    fn a_checked_row_folds_then_leaves_with_undo() {
        let mut inbox = Inbox { data: Some(demo(1e12)), ..Default::default() };
        let t0 = Instant::now();
        let order = inbox.lists().foryou;
        let (first, second) = (order[0].clone(), order[1].clone());
        inbox.cursor = Some(first.key.clone());
        assert!(inbox.done(std::slice::from_ref(&first), &order, t0).is_empty(), "an ask is no room command");
        assert_eq!(inbox.cursor.as_deref(), Some(second.key.as_str()), "the cursor moves past it");
        assert_eq!(inbox.fold(&first.key, t0), Some(0.0));
        assert!(inbox.lists().foryou.iter().any(|c| c.key == first.key), "still listed while it folds");
        assert_eq!(inbox.undoing(), 0);
        assert_eq!(inbox.tick(t0 + LEAVE / 2), None);
        assert_eq!(inbox.tick(t0 + LEAVE), None, "nothing older to send");
        assert!(!inbox.lists().foryou.iter().any(|c| c.key == first.key), "gone once folded");
        assert_eq!(inbox.fold(&first.key, t0 + LEAVE), None);
        assert_eq!(inbox.undoing(), first.clears().len());
        assert!(inbox.undo());
        assert!(inbox.lists().foryou.iter().any(|c| c.key == first.key));
    }

    #[test]
    fn concluir_on_a_task_waits_for_its_room() {
        let mut inbox = Inbox { data: Some(demo(1e12)), ..Default::default() };
        let t0 = Instant::now();
        let order = inbox.lists().tasks;
        let task = order.iter().find(|c| c.kind == Kind::Task).unwrap().clone();
        let cmds = inbox.done(std::slice::from_ref(&task), &order, t0);
        assert_eq!(cmds.len(), 1);
        assert!(inbox.done(std::slice::from_ref(&task), &order, t0).is_empty(), "once while on its way");
        assert_eq!(inbox.fold(&task.key, t0 + LEAVE * 3), Some(1.0), "folded until the room answers");
        assert_eq!(inbox.tick(t0 + LEAVE * 3), None, "no Undo for a task");
        inbox.acted(&cmds[0], false, t0);
        assert!(inbox.lists().tasks.iter().any(|c| c.key == task.key), "refused: back");
        assert_eq!(inbox.notice(t0), Some(tr("Não deu pra enviar. Tente de novo.")));
        let cmds = inbox.done(std::slice::from_ref(&task), &order, t0);
        inbox.acted(&cmds[0], true, t0);
        assert!(!inbox.lists().tasks.iter().any(|c| c.key == task.key), "taken: gone");
        assert_eq!(inbox.notice(t0 + NOTICE / 2), Some(tr("Tarefa concluída")));
        assert_eq!(inbox.notice(t0 + NOTICE), None, "2.4 s");
    }

    #[test]
    fn review_fixes_empty_tab_concluded_task_and_threadless_wait() {
        // j / ↓ on an empty tab: nothing to move to (no panic)
        let mut inbox = Inbox { data: Some(demo(1e12)), ..Default::default() };
        inbox.step(&[], true);
        inbox.step(&[], false);
        assert_eq!(inbox.cursor, None);
        // a task Concluir hid stays hidden while the next answers still list it (the room is slower than /api/inbox)
        let t0 = Instant::now();
        let order = inbox.lists().tasks;
        let task = order.iter().find(|c| c.kind == Kind::Task).unwrap().clone();
        let cmd = inbox.done(std::slice::from_ref(&task), &order, t0).remove(0);
        inbox.acted(&cmd, true, t0);
        inbox.answered(demo(1e12), t0 + Duration::from_secs(1));
        assert!(!inbox.lists().tasks.iter().any(|c| c.key == task.key), "still hidden after a new answer");
        let mut done = demo(1e12);
        done.tasks.retain(|t| format!("{}/t{}", t.book_id, t.task_id) != cmd.hide);
        inbox.answered(done, t0 + Duration::from_secs(2));
        assert!(!inbox.hidden.contains(&cmd.hide), "let go once the answer drops it");
        // a choice on a wait read without its thread answers in main
        let mut claude = demo_cards().into_iter().find(|c| c.kind == Kind::Claude).unwrap();
        claude.wait.as_mut().unwrap().thread = String::new();
        let c = command(&claude, &Act::Choose("Permitir".into()), "cid").unwrap();
        assert_eq!((c.thread.as_str(), c.cmd["thread"].as_str()), ("main", Some("main")));
        // ✓ twice on a row still folding: once
        let mut inbox = Inbox { data: Some(demo(1e12)), ..Default::default() };
        let order = inbox.lists().foryou;
        inbox.done(std::slice::from_ref(&order[0]), &order, t0);
        inbox.done(std::slice::from_ref(&order[0]), &order, t0);
        assert_eq!(inbox.trace.iter().filter(|t| t.starts_with("fold")).count(), 1);
    }

    #[test]
    fn the_keys_move_a_cursor_apart_from_the_open_item_and_x_picks_asks() {
        let mut inbox = Inbox { data: Some(demo(1e12)), ..Default::default() };
        let order = inbox.lists().foryou;
        inbox.step(&order, false);
        assert_eq!(inbox.cursor.as_deref(), Some(order[0].key.as_str()), "k from nowhere: the first");
        inbox.step(&order, true);
        inbox.step(&order, true);
        assert_eq!(inbox.cursor.as_deref(), Some(order[2].key.as_str()));
        assert_eq!(inbox.open(&order), None, "the cursor opens nothing: the briefing stays");
        for _ in 0..order.len() + 3 {
            inbox.step(&order, true);
        }
        assert_eq!(inbox.cursor.as_deref(), order.last().map(|c| c.key.as_str()), "j stops at the end");
        let asks: Vec<&Card> = order.iter().filter(|c| c.kind == Kind::Ask).collect();
        let other = order.iter().find(|c| c.kind != Kind::Ask).unwrap();
        inbox.toggle(asks[0]);
        inbox.toggle(other);
        assert_eq!(inbox.picked(&order).iter().map(|c| &c.key).collect::<Vec<_>>(), vec![&asks[0].key], "x picks asks only");
        inbox.toggle(asks[0]);
        assert!(inbox.picked(&order).is_empty());
        inbox.choose(&order, &order[1].key);
        assert_eq!(inbox.cursor.as_deref(), Some(order[1].key.as_str()), "a click moves the cursor too");
        inbox.pick();
        assert_eq!(inbox.cursor, None);
    }

    #[test]
    fn check_hides_at_once_and_undo_puts_it_back_before_the_server_hears() {
        let mut inbox = Inbox { data: Some(demo(1e12)), ..Default::default() };
        let t0 = Instant::now();
        let before = inbox.lists();
        let first = before.foryou[0].clone();
        assert_eq!(inbox.resolve(&first, t0), None, "nothing was waiting to be sent");
        assert_eq!(inbox.lists().foryou.len(), before.foryou.len() - 1, "hidden at once");
        assert!(!inbox.lists().foryou.iter().any(|c| c.key == first.key));
        assert_eq!(inbox.undoing(), 1);
        assert_eq!(inbox.due(t0 + Duration::from_millis(4900)), None, "the window is still open");
        assert!(inbox.undo());
        assert_eq!(inbox.lists(), before, "Desfazer: back as it was");
        assert_eq!(inbox.due(t0 + UNDO * 2), None, "and nothing goes to the server");
        assert_eq!(inbox.trace, vec![format!("hide {}", first.clears()[0].key()), "undo".to_string()]);
    }

    #[test]
    fn check_sends_after_five_seconds_and_a_refusal_brings_it_back() {
        let mut inbox = Inbox { data: Some(demo(1e12)), ..Default::default() };
        let t0 = Instant::now();
        let l = inbox.lists();
        let (a, b) = (l.foryou[0].clone(), l.foryou[1].clone());
        inbox.resolve(&a, t0);
        // a second ✓ sends the first window now and opens its own
        let flushed = inbox.resolve(&b, t0 + Duration::from_secs(1)).expect("the first one goes now");
        assert_eq!(flushed, a.clears());
        assert_eq!(inbox.undoing(), b.clears().len());
        assert_eq!(inbox.due(t0 + Duration::from_secs(5)), None);
        let sent = inbox.due(t0 + Duration::from_secs(6)).expect("5 s after the second ✓");
        assert_eq!(sent, b.clears());
        assert!(!inbox.undo(), "too late to undo");
        // the server took a, refused b
        inbox.landed(&flushed, true, t0);
        inbox.landed(&sent, false, t0);
        assert!(inbox.failed);
        let now = inbox.lists();
        assert!(now.foryou.iter().any(|c| c.key == b.key), "refused: back in the list");
        assert!(!now.foryou.iter().any(|c| c.key == a.key), "accepted: stays hidden");
        // an answer that still has a (read before the resolve landed) keeps it hidden; one without it lets go
        inbox.answered(demo(1e12), t0 + Duration::from_secs(1));
        assert!(inbox.hidden.contains(&a.clears()[0].clone().key()));
        let mut gone = demo(1e12);
        let took: HashSet<String> = a.clears().iter().map(Clear::key).collect();
        gone.waits.retain(|w| !took.contains(&format!("{}/{}", w.book_id, w.r#ref)));
        gone.mentions.retain(|m| !took.contains(&format!("{}/d{}", m.book_id, m.msg_id)));
        inbox.answered(gone, t0 + Duration::from_secs(2));
        assert!(inbox.hidden.is_empty());
        assert_eq!(inbox.lists().foryou.len(), l.foryou.len() - 1);
    }

    #[test]
    fn the_open_item_follows_the_list() {
        let mut inbox = Inbox { data: Some(demo(1e12)), ..Default::default() };
        let l = inbox.lists();
        assert_eq!(inbox.open(&l.foryou), None, "nothing chosen: the briefing, not the list's first item");
        inbox.choose(&l.foryou, &l.foryou[2].key);
        assert_eq!(inbox.open(&l.foryou).map(|c| &c.key), Some(&l.foryou[2].key));
        // resolved: it stays open (kept), with nothing to act on, until another is picked
        let open = inbox.open(&l.foryou).cloned();
        inbox.keep(open.as_ref(), &l.foryou);
        assert!(!inbox.gone);
        inbox.resolve(&l.foryou[2], Instant::now());
        let after = inbox.lists();
        assert_eq!(inbox.open(&after.foryou).map(|c| &c.key), Some(&l.foryou[2].key));
        let open = inbox.open(&after.foryou).cloned();
        inbox.keep(open.as_ref(), &after.foryou);
        assert!(inbox.gone);
        inbox.choose(&after.foryou, &after.foryou[0].key);
        assert_eq!(inbox.open(&after.foryou).map(|c| &c.key), Some(&after.foryou[0].key));
        // Esc / ⌘[ : back to the briefing; the cube or /?inbox too
        inbox.closed = true;
        assert_eq!(inbox.open(&after.foryou), None);
        inbox.choose(&after.foryou, &after.foryou[0].key);
        inbox.pick();
        assert_eq!(inbox.open(&after.foryou), None);
        assert_eq!(inbox.open(&[]), None);
    }

    /// Pamela's Inbox v2 (web threadInbox.ts inboxListRows, scripts/thread-inbox.test.ts): "Você" pinned on top, then
    /// the requests in the briefing's order (b/a 0, t 1, e 2, m 3; the oldest first), then the rest by recency.
    #[test]
    fn the_one_list_pins_you_then_the_requests_then_the_rest() {
        let d = demo(1e12);
        let l = lists(&d, &HashSet::new());
        let rows = list_rows(&l, &d.who);
        let at = |k: &str| rows.iter().position(|r| r.card.key == k);
        let sections: Vec<Section> = rows.iter().map(|r| r.section).collect();
        // the parts in order, each once
        let mut seen = sections.clone();
        seen.dedup();
        assert_eq!(seen, vec![Section::Pinned, Section::Requests, Section::Rest]);
        // "Você": the demo's own DM has an answer (r52), its main conversation: that row, pinned, not a request
        assert_eq!(rows[0].card.book, "dm1");
        assert_eq!(rows[0].request, None);
        let verbs: Vec<(&str, &str)> = rows.iter().filter_map(|r| r.request.as_ref().map(|q| (r.card.key.as_str(), q.verb))).collect();
        // your Claude (a) first, then the task to approve (t), the thread to close (e), then the messages (m), oldest first
        assert_eq!(
            verbs,
            vec![("w:r1:a41", "Responder"), ("w:r2:tk9", "Aprovar"), ("e:r1:e5e000002", "Fechar"), ("th:r2:main", "Responder"), ("th:r1:main", "Responder")]
        );
        // the rest: the held mention's row has none (its thread has an m wait, so it is a request); the quiet thread of
        // Tarefas (doing 1/4) is in the list, without a verb
        let quiet = at("e:r2:e5e000003").expect("your other open threads are rows too");
        assert_eq!(rows[quiet].section, Section::Rest);
        assert!(rows[quiet].request.is_none());
        // a u wait is the red number, never a request
        let u = Wait { book_id: "r9".into(), room: "Nova".into(), r#ref: "uabc".into(), thread: "abc".into(), ts: 1e12 as i64, ..Default::default() };
        let mut d2 = d.clone();
        d2.waits.push(u);
        let rows2 = list_rows(&lists(&d2, &HashSet::new()), &d2.who);
        let news = rows2.iter().find(|r| r.card.book == "r9").unwrap();
        assert_eq!((news.section, news.request.is_none()), (Section::Rest, true));
        // the rest is newest first
        let rest: Vec<f64> = rows2.iter().filter(|r| r.section == Section::Rest).map(|r| r.card.ts).collect();
        assert!(rest.windows(2).all(|w| w[0] >= w[1]), "{rest:?}");
        // the briefing reads the requests in the same order
        let reqs: Vec<&str> = list_requests(&rows).iter().map(|r| r.card.key.as_str()).collect();
        assert_eq!(reqs, verbs.iter().map(|v| v.0).collect::<Vec<_>>());
    }

    #[test]
    fn you_is_pinned_even_with_nothing_of_its_own() {
        let mut d = demo(1e12);
        d.waits.retain(|w| w.book_id != "dm1");
        let rows = list_rows(&lists(&d, &HashSet::new()), &d.who);
        assert_eq!((rows[0].card.key.as_str(), rows[0].section), (YOU, Section::Pinned));
        assert_eq!(rows[0].card.target(), ("dm1".to_string(), "main".to_string()), "a click opens your DM");
        assert!(rows[0].card.clears().is_empty() && rows[0].card.badge().is_none());
        // no own DM known: nothing pinned
        d.who.dm.clear();
        assert!(list_rows(&lists(&d, &HashSet::new()), &d.who).iter().all(|r| r.section != Section::Pinned));
    }

    #[test]
    fn a_rows_request_reads_every_wait_it_stands_for() {
        // a thread ready to close with, folded under it, a task in review: the task (t before e) leads the verb; a
        // message (m) folded too would lead it (b › a › m › t › e)
        let d = demo(1e12);
        let mut l = lists(&d, &HashSet::new());
        let review = l.foryou.iter().find(|c| c.kind == Kind::Review).cloned().unwrap();
        let ready = l.foryou.iter_mut().find(|c| c.key == "e:r1:e5e000002").unwrap();
        ready.folded.push(review);
        let verb = |l: &Lists| list_rows(l, &d.who).into_iter().find(|r| r.card.key == "e:r1:e5e000002").and_then(|r| r.request).map(|r| r.verb);
        assert_eq!(verb(&l), Some("Aprovar"));
        let ask = l.foryou.iter().find(|c| c.key == "th:r2:main").cloned().unwrap();
        l.foryou.iter_mut().find(|c| c.key == "e:r1:e5e000002").unwrap().folded.push(ask);
        assert_eq!(verb(&l), Some("Responder"));
        let rows = list_rows(&lists(&d, &HashSet::new()), &d.who);
        let row = rows.iter().find(|r| r.card.key == "th:r2:main").unwrap();
        // the briefing names a thread by its title, a conversation or a main room by its place
        let thread = rows.iter().find(|r| r.card.key == "e:r1:e5e000002").unwrap();
        assert_eq!(row_title(&thread.card).as_deref(), Some("Checklist do lançamento"));
        assert_eq!(row_title(&row.card), None);
        assert_eq!(row_place(&row.card), "Vendas");
    }

    #[test]
    fn a_changed_server_answer_still_reads() {
        // unknown fields, missing fields, nulls and one row of the wrong shape: the rest of the Inbox still shows
        let v = json!({
            "waits": [{"book_id": "a", "ref": "m1", "ts": 5, "text": "oi", "new_field": {"x": 1}}, {"book_id": 7}, "junk"],
            "mentions": null,
            "tasks": [{"book_id": "a", "task_id": "t1", "title": "T", "epic_id": "e"}],
            "extra": true,
        });
        let r = parse(v, &json!({"email": "ana@x.test", "name": null})).unwrap();
        assert_eq!(r.waits.len(), 1);
        assert_eq!((r.waits[0].r#ref.as_str(), r.waits[0].ts, r.waits[0].room.as_str()), ("m1", 5, ""));
        assert!(r.mentions.is_empty() && r.threads.is_empty());
        assert_eq!(r.tasks[0].status, "");
        assert_eq!(r.who.handles(), vec!["ana"]);
        let l = lists(&r, &HashSet::new());
        assert_eq!((l.foryou.len(), l.mentions.len(), l.tasks.len()), (1, 0, 1));
    }

    /// bench/inbox.json: synthetic cases and, under `web`, what decocms/chat's own homeInboxLists / homeInboxWho /
    /// homeInboxSaid give for them (bun bench/inbox-ref.ts). Every card of every tab, field by field.
    #[test]
    fn matches_the_web_on_the_bench_fixture() {
        let fixture: Value = serde_json::from_str(include_str!("../bench/inbox.json")).unwrap();
        // the web's words are pt-BR; ours follow the locale
        let local = |web: &str| -> String {
            if let Some((d, t)) = web.strip_suffix(" tarefas").and_then(|n| n.split_once('/')) {
                return trf("{done}/{total} tarefas", &[("done", d), ("total", t)]);
            }
            ["Você", "Seu Claude", "Sua tarefa", "Sem tarefas"].into_iter().find(|k| *k == web).map_or_else(|| web.to_string(), |k| tr(k).to_string())
        };
        let kind = |k: Kind| match k {
            Kind::Ask => "ask",
            Kind::Mention => "mention",
            Kind::Claude => "claude",
            Kind::Review => "review",
            Kind::Reply => "reply",
            Kind::Task => "task",
            Kind::Thread => "thread",
        };
        let mut checked = 0;
        for case in fixture["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let data = parse(case["inbox"].clone(), &case["me"]).unwrap();
            let hidden: HashSet<String> = case["hidden"].as_array().map(|h| h.iter().filter_map(|k| k.as_str().map(String::from)).collect()).unwrap_or_default();
            let l = lists(&data, &hidden);
            for (tab, ours) in [("foryou", &l.foryou), ("mentions", &l.mentions), ("tasks", &l.tasks)] {
                let web = case["web"][tab].as_array().unwrap();
                let keys = |v: &[Value]| v.iter().map(|c| c["key"].as_str().unwrap().to_string()).collect::<Vec<_>>();
                assert_eq!(ours.iter().map(|c| c.key.clone()).collect::<Vec<_>>(), keys(web), "{name}: {tab}'s items and order");
                for (c, w) in ours.iter().zip(web) {
                    let at = format!("{name}: {tab} {}", c.key);
                    assert_eq!(kind(c.kind), w["kind"], "{at}: kind");
                    assert_eq!(c.room, local(w["room"].as_str().unwrap()), "{at}: room");
                    assert_eq!(c.place, local(w["where"].as_str().unwrap()), "{at}: where");
                    assert_eq!((c.author.as_str(), c.text.as_str(), c.about.as_str()), (w["author"].as_str().unwrap(), w["text"].as_str().unwrap(), w["about"].as_str().unwrap()), "{at}");
                    assert_eq!(c.ts, w["ts"].as_f64().unwrap(), "{at}: ts");
                    assert_eq!(c.who(&data.who), local(w["who"].as_str().unwrap()), "{at}: who");
                    assert_eq!(c.said(), w["said"].as_str().unwrap(), "{at}: said");
                    let choices = c.choices.as_ref().map(|ch| json!(ch.options)).unwrap_or(Value::Null);
                    assert_eq!(choices, w["choices"], "{at}: choices");
                    assert_eq!(json!(c.count), w["count"], "{at}: count");
                    assert_eq!(json!(c.folded.iter().map(|f| &f.key).collect::<Vec<_>>()), w["folded"], "{at}: folded");
                    if tab == "foryou" {
                        let mut ours: Vec<String> = c.clears().iter().map(Clear::key).collect();
                        let mut web: Vec<String> = w["cleared"].as_array().unwrap().iter().map(|k| k.as_str().unwrap().to_string()).collect();
                        // the web's list is before resolveLater's filter (tasks/threads never clear; e<epic> waits never)
                        web.retain(|k| {
                            let r = k.split('/').nth(1).unwrap_or("").as_bytes();
                            // a u<thread> is kept: the desktop sends it (the server reads the conversation), the web's
                            // resolveLater filter drops it
                            matches!(r.first(), Some(b'd' | b't' | b'u')) || (matches!(r.first(), Some(b'm' | b'a' | b'b' | b'r')) && r.get(1).is_some_and(u8::is_ascii_digit))
                        });
                        web.dedup();
                        ours.sort();
                        web.sort();
                        assert_eq!(ours, web, "{at}: what ✓ clears");
                    }
                    checked += 1;
                }
            }
            assert_eq!(json!(inbox_count(&data.waits)), case["web"]["count"], "{name}: the Inbox's number");
            let mut asks: Vec<String> = asks(&data, &hidden).iter().map(Clear::key).collect();
            let mut web: Vec<String> = case["web"]["asks"].as_array().unwrap().iter().map(|k| k.as_str().unwrap().to_string()).collect();
            asks.sort();
            web.sort();
            assert_eq!(asks, web, "{name}: the web's Resolver todos os pedidos");
            // the desktop's takes those and everything ✓ clears on Pra você
            let (all, _) = resolve_all(&l.foryou);
            let all: HashSet<String> = all.iter().map(Clear::key).collect();
            assert!(asks.iter().all(|k| all.contains(k)), "{name}: Resolver tudo takes every ask");
            let rows: HashSet<String> = l.foryou.iter().flat_map(Card::clears).map(|c| c.key()).collect();
            assert_eq!(all, rows, "{name}: Resolver tudo is ✓ on every row");
        }
        assert!(checked > 40, "the fixture covers enough cards ({checked})");
    }

    /// `DECO_INBOX_FILES=<inbox.json>,<me.json> cargo test saved_answer -- --ignored --nocapture`: the tabs' counts
    /// (and their keys' digest, to compare with the web's on the same answer) of a saved /api/inbox + /api/me. Prints
    /// numbers only.
    #[test]
    #[ignore]
    fn saved_answer() {
        let files = std::env::var("DECO_INBOX_FILES").expect("DECO_INBOX_FILES=<inbox.json>,<me.json>");
        let (inbox, me) = files.split_once(',').expect("two files");
        let read = |f: &str| serde_json::from_str::<Value>(&std::fs::read_to_string(f).unwrap()).unwrap();
        let l = lists(&parse(read(inbox), &read(me)).unwrap(), &HashSet::new());
        let digest = |cards: &[Card]| {
            use sha2::Digest;
            let keys: Vec<&str> = cards.iter().map(|c| c.key.as_str()).collect();
            sha2::Sha256::digest(keys.join("\n")).iter().take(6).map(|b| format!("{b:02x}")).collect::<String>()
        };
        println!("desktop: foryou {} ({}), mentions {} ({}), tasks {} ({})", l.foryou.len(), digest(&l.foryou), l.mentions.len(), digest(&l.mentions), l.tasks.len(), digest(&l.tasks));
    }

    #[test]
    fn a_landed_check_prunes_the_thread_as_the_server_does() {
        // web pruneResolved: the ask takes its held mention; a message with its thread sweeps the thread's older asks
        let mut d = data(
            vec![wait("m3", 1.0, "aaaaaa"), wait("m5", 2.0, "aaaaaa"), wait("m9", 4.0, "aaaaaa"), Wait { thread: "x".into(), ..wait("m4", 1.0, "aaaaaa") }, wait("a6", 3.0, "aaaaaa")],
            vec![mention(5, 2.0, "aaaaaa"), mention(2, 0.5, "aaaaaa"), mention(11, 5.0, "aaaaaa")],
            vec![],
        );
        prune(&mut d, &[Clear { book_id: "aaaaaa".into(), r#ref: "m5".into(), thread: Some("main".into()) }]);
        assert_eq!(d.waits.iter().map(|w| w.r#ref.as_str()).collect::<Vec<_>>(), vec!["m9", "m4", "a6"], "older asks of main go, another thread and your Claude stay");
        assert_eq!(d.mentions.iter().map(|m| m.msg_id).collect::<Vec<_>>(), vec![11]);
        // a check landed: the list no longer has them even before the next read
        let mut inbox = Inbox { data: Some(demo(1e12)), ..Default::default() };
        let first = inbox.lists().foryou.iter().find(|c| c.count > 1).cloned().expect("demo has a thread row");
        let items = first.clears();
        inbox.landed(&items, true, Instant::now());
        inbox.hidden.clear();
        assert!(!inbox.lists().foryou.iter().any(|c| c.key == first.key));
    }

    /// Rafael's Inbox (8/12): your Claude's posts in your threads are `u` waits (the thread's news), next to the
    /// thread ready to close and its tasks in review. One row per thread, as the web's, with every item counted.
    pub(crate) fn thread_news() -> InboxResult {
        let me = "rafa@example.test";
        let at = |r: &str, thread: &str, author: &str, text: &str, ts: f64| Wait { thread: thread.into(), author: author.into(), text: text.into(), ..wait(r, ts, "rd") };
        let waits = vec![
            at("ue1", "e1", me, "Vou passar por todo lugar", 10.0),
            at("ue2", "e2", me, "Subiu na 1.11.40", 9.0),
            at("ee2", "e2", "", "review|3/3", 8.9),
            at("ue3", "e3", me, "PR na web", 8.0),
            at("te3a", "e3", me, "prints lado a lado", 7.9),
            at("te3b", "e3", me, "prints do desktop", 7.8),
            at("ee4", "e4", "", "review|3/3", 7.0),
            at("ue5", "e5", "marcos@example.test", "bora fazer um par", 6.0),
            at("a7", "e1", me, "⏸ Seu Claude pede permissão: rodar cargo test?", 5.0),
        ];
        let mut d = data(waits, vec![], vec![]);
        d.who = Who { email: me.into(), name: "Rafa".into(), ..Default::default() };
        d
    }

    #[test]
    fn a_threads_news_is_its_conversation_one_row_with_its_count() {
        let d = thread_news();
        let l = lists(&d, &HashSet::new());
        let rows: Vec<(&str, Kind, usize, Vec<&str>)> = l.foryou.iter().map(|c| (c.key.as_str(), c.kind, c.count, c.folded.iter().map(|f| f.key.as_str()).collect())).collect();
        assert_eq!(
            rows,
            vec![
                ("th:rd:e1", Kind::Reply, 1, vec![]),
                ("th:rd:e2", Kind::Reply, 2, vec!["e:rd:ee2"]),
                ("th:rd:e3", Kind::Reply, 3, vec!["w:rd:te3a", "w:rd:te3b"]),
                ("e:rd:ee4", Kind::Thread, 1, vec![]),
                ("th:rd:e5", Kind::Reply, 1, vec![]),
                ("w:rd:a7", Kind::Claude, 1, vec![]),
            ],
            "u is a reply: it leads its thread's row, the ready thread and reviews fold under it; a/b stay apart"
        );
        // the tab's number is its rows (web HomeDesk `lists[tab].length`): 6, not one per item (9)
        assert_eq!(l.foryou.len(), 6);
        // who: your own agent's post is "Seu Claude", another person's is theirs
        assert_eq!(l.foryou[0].who(&d.who), tr("Seu Claude"));
        assert_eq!(l.foryou[4].author, "marcos@example.test");
        // the red number: 1 where the conversation is unread for you, none on a lone thread or a question
        assert_eq!(l.foryou.iter().map(Card::needs_you).collect::<Vec<_>>(), vec![1, 1, 1, 0, 1, 0]);
    }

    #[test]
    fn a_row_has_one_badge_its_items_else_unread_with_both_in_the_tooltip() {
        let l = lists(&thread_news(), &HashSet::new());
        let unread = tr("Não lida pra você");
        let items = |n: &str| trf("{n} itens", &[("n", n)]);
        assert_eq!(
            l.foryou.iter().map(Card::badge).collect::<Vec<_>>(),
            vec![
                Some((1, unread.to_string())),
                Some((2, format!("{} · {unread}", items("2")))),
                Some((3, format!("{} · {unread}", items("3")))),
                None,
                Some((1, unread.to_string())),
                None,
            ],
            "the count when there are several, else 1 for unread; never two numbers"
        );
        // several messages, none unread for you: the count alone, its words alone
        let mut c = l.foryou[1].clone();
        c.folded.clear();
        c.wait = None;
        c.waits.clear();
        assert_eq!(c.badge(), Some((2, trf("{n} mensagens", &[("n", "2")]))));
    }

    #[test]
    fn check_on_a_threads_news_reads_it_and_takes_what_folds_under_it() {
        let d = thread_news();
        let l = lists(&d, &HashSet::new());
        let keys = |c: &Card| c.clears().iter().map(|x| (x.key(), x.thread.clone())).collect::<Vec<_>>();
        // the open item that is only your Claude's post: ✓ sends its u (the server reads the conversation for you)
        assert_eq!(keys(&l.foryou[0]), vec![("rd/ue1".to_string(), None)]);
        // with what folds under it: the reviews go, the ready thread is not ✓'s (Concluir)
        assert_eq!(keys(&l.foryou[2]).into_iter().map(|k| k.0).collect::<Vec<_>>(), vec!["rd/ue3", "rd/te3a", "rd/te3b"]);
        assert_eq!(keys(&l.foryou[1]).into_iter().map(|k| k.0).collect::<Vec<_>>(), vec!["rd/ue2"]);
        assert!(l.foryou[3].clears().is_empty(), "a thread ready to close is closed by Concluir, not cleared");
        // ✓ on it, as the Ciente button and `e` do: it leaves the list, the ready thread under it stays as its own row
        let mut inbox = Inbox { data: Some(d), ..Default::default() };
        let t0 = Instant::now();
        assert!(inbox.done(&[l.foryou[1].clone()], &l.foryou, t0).is_empty());
        assert!(inbox.tick(t0 + LEAVE).is_none());
        let after = inbox.lists();
        assert!(!after.foryou.iter().any(|c| c.key == "th:rd:e2"));
        assert!(after.foryou.iter().any(|c| c.key == "e:rd:ee2"));
        assert_eq!(inbox.due(t0 + LEAVE + UNDO).map(|v| v.iter().map(Clear::key).collect::<Vec<_>>()), Some(vec!["rd/ue2".to_string()]));
    }

    #[test]
    fn resolve_all_takes_everything_check_clears_not_only_the_asks() {
        let mut d = thread_news();
        d.waits.push(Wait { thread: "main".into(), author: "bia@example.test".into(), ..wait("m40", 4.0, "rd") });
        let l = lists(&d, &HashSet::new());
        let (all, rows) = resolve_all(&l.foryou);
        let mut keys: Vec<String> = all.iter().map(Clear::key).collect();
        keys.sort();
        assert_eq!(keys, vec!["rd/a7", "rd/m40", "rd/te3a", "rd/te3b", "rd/ue1", "rd/ue2", "rd/ue3", "rd/ue5"]);
        assert_eq!(rows, 6, "every row but the thread ready to close");
        assert_eq!(asks(&d, &HashSet::new()).len(), 1, "the web's menu took only the ask");
        // after it, only the threads ready to close are left
        let mut inbox = Inbox { data: Some(d), ..Default::default() };
        inbox.resolve_later(all, Instant::now());
        let left: Vec<Kind> = inbox.lists().foryou.iter().map(|c| c.kind).collect();
        assert_eq!(left, vec![Kind::Thread, Kind::Thread]);
        // an ask's thread rides along (the server sweeps its older ones), never an empty one (the server refuses it)
        let ask = Card { waits: vec![Wait { thread: String::new(), ..wait("m9", 1.0, "rd") }], ..l.foryou[0].clone() };
        assert_eq!(ask.clears()[0].thread, None);
        assert!(!clearable("ee2") && !clearable("u") && clearable("umain") && clearable("t5e0-1") && !clearable("m1x"));
    }

    #[test]
    fn the_inbox_number_is_one_per_thread() {
        let ws = vec![wait("m1", 1.0, "a"), wait("m2", 1.0, "a"), Wait { thread: "t".into(), ..wait("tq", 1.0, "a") }, Wait { thread: "t".into(), ..wait("et", 1.0, "a") }, wait("a3", 1.0, "a"), wait("b4", 1.0, "a")];
        assert_eq!(inbox_count(&ws), 4, "main's asks, thread t's review and thread, and each Claude question");
    }

    #[test]
    fn the_one_list_reads_inbox_threads_with_mes_waits() {
        let me = json!({
            "email": "ana@x.test", "name": "Ana", "dm": "dmself",
            "books": [{"id": "dmbia", "dm": 1, "members": "ana@x.test,bia@x.test", "peer_name": "Bia"}, {"id": "g1", "group": 1}],
            "waits": [
                {"book_id": "r1", "room": "Vendas", "ref": "ue1", "thread": "e1", "author": "bia@x.test", "text": "oi", "ts": 5},
                {"book_id": "r1", "room": "Vendas", "ref": "a9", "thread": "e2", "author": "ana@x.test", "text": "⏸ Seu Claude pede permissão: x", "ts": 7, "about": "{\"options\":[\"Sim\",\"Não\"]}"},
                {"book_id": "r2", "room": "Suporte", "ref": "m4", "thread": "e9", "topic": "Fila", "author": "caio@x.test", "author_name": "Caio", "text": "@ana olha", "ts": 3},
                {"book_id": "dmbia", "room": "Bia", "ref": "umain", "thread": "main", "author": "bia@x.test", "text": "tudo bem?", "ts": 9}
            ]
        });
        let page = json!({"threads": [
            {"book_id": "r1", "room": "Vendas", "thread": "e1", "title": "Proposta", "why": ["wrote"], "creator": "ana@x.test", "creator_agent": null,
             "last": {"id": 3, "author": "bia@x.test", "author_name": "Bia", "kind": null, "name": null, "via": null, "text": "oi"},
             "ts": 50, "done": false, "status": "doing", "tasks": {"done": 1, "total": 2}},
            {"book_id": "r1", "room": "Vendas", "thread": "e2", "title": "Deploy", "why": ["agent", "need"], "creator": "ana@x.test",
             "creator_agent": {"via": "claude"}, "last": null, "ts": 40, "done": false, "status": "todo", "tasks": {"done": 0, "total": 0}},
            {"book_id": "r1", "room": "Vendas", "thread": "e3", "title": "Velha", "why": ["wrote"], "ts": 90, "done": true, "status": "done"},
            {"book_id": "r3", "room": "Design", "thread": "e4", "title": "Ícones", "why": ["mentioned", "novo"], "ts": 30, "status": "todo", "odd": 1}
        ], "next": "abc_-1"});
        let data = parse_threads(page, &me).unwrap();
        assert_eq!(data.next.as_deref(), Some("abc_-1"));
        let rows = one_list(&data, &lists(&data, &HashSet::new()));
        let keys: Vec<&str> = rows.iter().map(|r| r.card.key.as_str()).collect();
        // "Você" pinned; requests: your agent (a), then the message for you on a thread not loaded yet (m, drawn from
        // its wait); the rest by the latest: the unread thread, the quiet one, the DM's news; no done thread
        assert_eq!(keys[..5], [YOU, "th:r1:e2", "th:r2:e9", "th:r1:e1", "th:r3:e4"]);
        assert!(rows[5].card.book == "dmbia" && rows[5].card.item.is_none() && rows.len() == 6, "a DM's news is the conversation's row");
        let e1 = &rows[3].card;
        assert_eq!((e1.place.as_str(), e1.room.as_str(), e1.needs_you()), ("Proposta", "Vendas", 1), "the thread's title, its room, its red number");
        assert!(e1.clears().iter().all(|c| c.done_thread() == Some("e1")) && rows[3].request.is_none(), "unread, nothing asked: no verb");
        let e2 = &rows[1].card;
        assert_eq!(e2.kind, Kind::Claude, "your agent's question leads: the open thread asks it");
        assert_eq!(crate::workspace::question(e2).map(|q| q.0), Some(9));
        assert_eq!(rows[1].request.as_ref().map(|r| r.verb), Some("Responder"));
        assert_eq!(e2.needs_you(), 0, "a request with nothing unread: the dot, no number");
        let e9 = &rows[2].card;
        assert_eq!((e9.place.as_str(), e9.item.as_ref().map(|i| i.why.clone())), ("Fila", Some(vec!["need".to_string()])), "drawn from its wait");
        assert!(rows.iter().all(|r| r.card.book != "g1"), "nothing of the group");
    }

    #[test]
    fn the_next_page_joins_the_list_once() {
        let mut inbox = Inbox::default();
        let t = |thread: &str| InboxThread { book_id: "r".into(), thread: thread.into(), title: thread.into(), ..Default::default() };
        inbox.answered(InboxResult { for_you: Some(vec![t("a"), t("b")]), next: Some("c1".into()), ..Default::default() }, Instant::now());
        inbox.more(ThreadsPage { threads: vec![t("x")], next: None });
        assert_eq!(inbox.data.as_ref().unwrap().for_you.as_ref().unwrap().len(), 2, "a page nobody asked for (an older cursor) is dropped");
        inbox.asked_more = Some("c1".into());
        inbox.more(ThreadsPage { threads: vec![t("b"), t("c")], next: Some("c2".into()) });
        let d = inbox.data.as_ref().unwrap();
        assert_eq!(d.for_you.as_ref().unwrap().iter().map(|t| t.thread.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
        assert_eq!(d.next.as_deref(), Some("c2"));
        inbox.asked_more = Some("c2".into());
        inbox.more(ThreadsPage::default());
        assert_eq!(inbox.data.as_ref().unwrap().next.as_deref(), Some("c2"), "a page that failed: asked again later");
        assert_eq!(inbox.asked_more, None);
    }

    #[test]
    fn the_demo_lists_threads_with_their_room_and_numbers() {
        let d = demo(1_700_000_000_000.0);
        let rows = one_list(&d, &lists(&d, &HashSet::new()));
        assert_eq!(rows[0].section, Section::Pinned);
        assert!(rows.iter().filter(|r| r.card.item.is_some()).count() >= 6, "every thread for you is a row");
        assert!(rows.iter().any(|r| r.card.item.is_some() && r.card.needs_you() == 1 && r.request.is_none()), "an unread thread: its number");
    }

    fn row_keys(rows: &[Row]) -> Vec<String> {
        rows.iter().map(|r| r.card.key.clone()).collect()
    }

    /// An Inbox with: an ask (m, purple), a thread to close (e, purple), two unread threads (u, red), two quiet ones and
    /// a DM's news, "Você" pinned. `reads`: the threads whose waits are gone (read or answered).
    fn filtered(reads: &[&str]) -> InboxResult {
        let wait = |r: &str, thread: &str, ts: i64| json!({"book_id": "r1", "room": "Vendas", "ref": r, "thread": thread, "topic": thread, "author": "bia@x.test", "text": if r.starts_with('e') { "review|3/3" } else { "oi" }, "ts": ts});
        let mut waits = vec![wait("m4", "ask", 1), wait("eclose", "close", 2), wait("unews", "news", 3), wait("ulate", "late", 4)];
        waits.push(json!({"book_id": "dmbia", "room": "Bia", "ref": "umain", "thread": "main", "author": "bia@x.test", "text": "tudo bem?", "ts": 60}));
        waits.retain(|w| !reads.contains(&w["thread"].as_str().unwrap()));
        let me = json!({"email": "ana@x.test", "name": "Ana", "dm": "dmself", "books": [{"id": "dmbia", "dm": 1, "members": "ana@x.test,bia@x.test", "peer_name": "Bia"}], "waits": waits});
        let t = |thread: &str, ts: i64| json!({"book_id": "r1", "room": "Vendas", "thread": thread, "title": thread, "ts": ts, "status": "doing"});
        parse_threads(json!({"threads": [t("quiet", 90), t("news", 80), t("old", 70), t("ask", 50), t("close", 40), t("late", 10)], "next": "c1"}), &me).unwrap()
    }

    fn done_thread(thread: &str, ts: f64) -> InboxThread {
        InboxThread { book_id: "r1".into(), room: "Vendas".into(), thread: thread.into(), title: thread.into(), ts, done: true, status: "done".into(), ..Default::default() }
    }

    #[test]
    fn the_inbox_starts_on_pending() {
        assert_eq!(Inbox::default().filter, Filter::Pending, "every start: the choice is stored nowhere");
        let mut inbox = Inbox::default();
        inbox.set_filter(Filter::All);
        inbox.pick();
        assert_eq!(inbox.filter, Filter::All, "the choice holds while the app runs, back on the briefing too");
        inbox.forget();
        assert_eq!(inbox.filter, Filter::Pending, "another account starts over");
        assert_eq!(Filter::EACH, [Filter::Pending, Filter::All, Filter::Done]);
    }

    #[test]
    fn pending_is_the_red_and_the_purple_rows() {
        let mut inbox = Inbox { data: Some(filtered(&[])), ..Default::default() };
        let all = inbox.all_rows();
        assert_eq!(row_keys(&all), [YOU, "th:r1:close", "th:r1:ask", "th:r1:quiet", "th:r1:news", "th:r1:old", &all[6].card.key, "th:r1:late"]);
        assert_eq!(all[6].card.book, "dmbia");
        let pending = inbox.shown(&all);
        assert_eq!(row_keys(&pending), [YOU, "th:r1:close", "th:r1:ask", "th:r1:news", &all[6].card.key, "th:r1:late"], "in the list's order");
        // as many as the list draws red or purple
        let marked = all.iter().filter(|r| r.card.badge().is_some() || r.request.is_some()).count();
        assert_eq!((marked, pending.len() - 1), (5, 5));
        // All is the list as it was
        inbox.set_filter(Filter::All);
        assert_eq!(inbox.shown(&all), all);
    }

    #[test]
    fn pending_with_nothing_is_only_you() {
        let inbox = Inbox { data: Some(filtered(&["ask", "close", "news", "late", "main"])), ..Default::default() };
        let all = inbox.all_rows();
        assert_eq!(row_keys(&inbox.shown(&all)), [YOU]);
        assert_eq!(all.len(), 7, "they are all in Todas");
    }

    #[test]
    fn done_is_the_servers_done_threads() {
        let mut inbox = Inbox { data: Some(filtered(&[])), ..Default::default() };
        let now = Instant::now();
        assert!(!inbox.ask_done(now), "not read until the filter is on it");
        inbox.set_filter(Filter::Done);
        assert_eq!(inbox.done_left(now), Some(Duration::ZERO));
        assert!(inbox.ask_done(now) && !inbox.ask_done(now), "asked once");
        // "quiet" was open again since; an open thread in the answer is not done
        inbox.done_answered(Ok(vec![done_thread("d1", 5.0), done_thread("d2", 9.0), done_thread("quiet", 99.0), InboxThread { thread: "open".into(), ..Default::default() }]));
        let all = inbox.all_rows();
        let rows = inbox.shown(&all);
        assert_eq!(row_keys(&rows), [YOU, "th:r1:d2", "th:r1:d1"], "the latest first");
        assert!(rows.iter().all(|r| r.request.is_none()));
        // a new answer of the Inbox: read again, not before DONE_EVERY; a failure keeps what was read
        inbox.answered(filtered(&[]), now);
        assert!(!inbox.ask_done(now + Duration::from_secs(1)) && inbox.done_left(now).is_some());
        assert!(inbox.ask_done(now + DONE_EVERY));
        inbox.done_answered(Err("down".into()));
        assert_eq!((inbox.shown(&all).len(), inbox.done_error.as_deref()), (3, Some("down")));
        inbox.retry_done();
        assert!(inbox.done_error.is_none() && inbox.ask_done(now + DONE_EVERY));
        // signed out with a read on its way: its answer is the last account's
        inbox.forget();
        inbox.done_answered(Ok(vec![done_thread("d1", 5.0)]));
        assert_eq!(inbox.done_threads, None);
    }

    /// One frame of the home: what is held, the rows on screen, the open item.
    fn frame(inbox: &mut Inbox) -> (Vec<String>, Option<String>) {
        let all = inbox.all_rows();
        inbox.hold(&all);
        let rows = inbox.shown(&all);
        let order: Vec<Card> = rows.iter().map(|r| r.card.clone()).collect();
        let known = inbox.known(&all);
        inbox.place_cursor(&order);
        let open = inbox.open(&known).cloned();
        inbox.keep(open.as_ref(), &known);
        (row_keys(&rows), open.map(|c| c.key))
    }

    fn open(inbox: &mut Inbox, key: &str) {
        let known = inbox.known(&inbox.all_rows());
        inbox.choose(&known, key);
    }

    #[test]
    fn the_open_row_stays_in_pending_until_you_move_away() {
        let has = |rows: &[String], k: &str| rows.iter().any(|r| r == k);
        let mut inbox = Inbox { data: Some(filtered(&[])), ..Default::default() };
        open(&mut inbox, "th:r1:news");
        let before = frame(&mut inbox).0;
        // it gets read: no number left, still there, in its place, and open
        inbox.answered(filtered(&["news"]), Instant::now());
        assert_eq!(frame(&mut inbox), (before.clone(), Some("th:r1:news".into())));
        // and when the answer no longer has it (past the first page)
        let mut paged = filtered(&["news"]);
        paged.for_you.as_mut().unwrap().retain(|t| t.thread != "news");
        inbox.answered(paged, Instant::now());
        assert_eq!(frame(&mut inbox), (before, Some("th:r1:news".into())));
        let all = inbox.all_rows();
        let held = inbox.shown(&all).into_iter().find(|r| r.card.key == "th:r1:news").unwrap();
        assert!(!waits_on_you(&held), "drawn read: no number, no verb");
        // another one opens: it goes, the new one is held
        open(&mut inbox, "th:r1:late");
        frame(&mut inbox);
        inbox.answered(filtered(&["news", "late"]), Instant::now());
        let rows = frame(&mut inbox).0;
        assert!(!has(&rows, "th:r1:news") && has(&rows, "th:r1:late"));
        // Esc: it goes too
        inbox.closed = true;
        assert!(!has(&frame(&mut inbox).0, "th:r1:late"));
    }

    /// ✓ on this thread's row, up to the end of its fold (the Undo window opens).
    fn check(inbox: &mut Inbox, key: &str, at: Instant) {
        let order: Vec<Card> = inbox.known(&inbox.all_rows());
        let card = order.iter().find(|c| c.key == key).unwrap().clone();
        assert!(inbox.done(&[card], &order, at).is_empty(), "no command to the room: the thread stays as it is there");
        assert!(inbox.tick(at + LEAVE).is_none());
    }

    fn keys_in(inbox: &Inbox, filter: Filter) -> Vec<String> {
        let view = Inbox { filter, data: inbox.data.clone(), hidden: inbox.hidden.clone(), mine: inbox.mine.clone(), done_threads: inbox.done_threads.clone(), ..Default::default() };
        row_keys(&view.shown(&view.all_rows()))
    }

    #[test]
    fn check_on_a_thread_is_done_for_you_with_undo() {
        let (mut inbox, now) = (Inbox { data: Some(filtered(&[])), ..Default::default() }, Instant::now());
        for key in ["th:r1:news", "th:r1:quiet", "th:r1:close", "th:r1:ask"] {
            let has = |i: &Inbox, f| keys_in(i, f).iter().any(|k| k == key);
            let pending = has(&inbox, Filter::Pending);
            check(&mut inbox, key, now);
            assert!(!has(&inbox, Filter::Pending) && !has(&inbox, Filter::All) && has(&inbox, Filter::Done), "{key}");
            assert_eq!((inbox.undoing(), inbox.undo_text().as_str()), (1, tr("Concluída só para você")));
            let rows = Inbox { filter: Filter::Done, data: inbox.data.clone(), hidden: inbox.hidden.clone(), mine: inbox.mine.clone(), ..Default::default() };
            let row = rows.shown(&rows.all_rows()).into_iter().find(|r| r.card.key == key).unwrap();
            assert!(!waits_on_you(&row) && row.card.clears().is_empty(), "done: no number, no verb, no ✓");
            assert!(inbox.undo());
            assert_eq!((has(&inbox, Filter::Pending), has(&inbox, Filter::Done)), (pending, false), "{key} is back");
        }
        assert!(inbox.due(now + LEAVE + UNDO).is_none(), "nothing was sent");
    }

    #[test]
    fn a_thread_done_for_you_stays_done_until_the_server_says_so() {
        let (mut inbox, now) = (Inbox { data: Some(filtered(&[])), ..Default::default() }, Instant::now());
        check(&mut inbox, "th:r1:news", now);
        let sent = inbox.due(now + LEAVE + UNDO).unwrap();
        assert_eq!(sent.iter().map(|c| (c.key(), c.done_thread())).collect::<Vec<_>>(), [("r1/done:news".to_string(), Some("news"))]);
        inbox.landed(&sent, true, now);
        let done = |i: &Inbox| (keys_in(i, Filter::All).contains(&"th:r1:news".to_string()), keys_in(i, Filter::Done).contains(&"th:r1:news".to_string()));
        assert_eq!(done(&inbox), (false, true));
        inbox.answered(filtered(&[]), now); // read before the server had it
        assert_eq!(done(&inbox), (false, true));
        let mut fresh = filtered(&["news"]);
        fresh.for_you.as_mut().unwrap().retain(|t| t.thread != "news");
        inbox.answered(fresh.clone(), now);
        assert_eq!(done(&inbox), (false, true), "before its own list of done threads is read");
        // the server's: status open, done for her
        inbox.done_asking = true;
        inbox.done_answered(Ok(vec![InboxThread { status: "doing".into(), ..done_thread("news", 80.0) }]));
        assert!(inbox.mine.is_empty());
        assert_eq!(done(&inbox), (false, true));
        inbox.answered(filtered(&[]), now); // something new for her: the server lists it open
        assert_eq!(done(&inbox), (true, false));
    }

    #[test]
    fn something_new_brings_it_back_and_a_refusal_too() {
        let now = Instant::now();
        let has = |i: &Inbox| keys_in(i, Filter::Pending).contains(&"th:r1:news".to_string());
        let newer = || {
            let mut d = filtered(&[]);
            d.waits.iter_mut().find(|w| w.r#ref == "unews").unwrap().ts = 99;
            d
        };
        // inside the Undo window: its ✓ is not sent
        let mut inbox = Inbox { data: Some(filtered(&[])), ..Default::default() };
        check(&mut inbox, "th:r1:news", now);
        inbox.answered(filtered(&[]), now);
        assert!(!has(&inbox), "the same answer again is nothing new");
        inbox.answered(newer(), now);
        assert!(has(&inbox) && inbox.undoing() == 0 && inbox.due(now + LEAVE + UNDO).is_none());
        // just after it was sent: at once, not after SENT_HOLD
        let mut inbox = Inbox { data: Some(filtered(&[])), ..Default::default() };
        check(&mut inbox, "th:r1:news", now);
        let sent = inbox.flush().unwrap();
        inbox.landed(&sent, true, now);
        inbox.answered(newer(), now);
        assert!(has(&inbox));
        // refused (or an older server without the route)
        let mut inbox = Inbox { data: Some(filtered(&[])), ..Default::default() };
        check(&mut inbox, "th:r1:news", now);
        let sent = inbox.flush().unwrap();
        inbox.landed(&sent, false, now);
        assert!(has(&inbox) && inbox.failed && !keys_in(&inbox, Filter::Done).contains(&"th:r1:news".to_string()));
        inbox.forget();
        assert!(inbox.mine.is_empty());
    }

    #[test]
    fn no_check_over_something_only_you_can_answer() {
        for r in ["a7", "b7", "t7"] {
            let mut d = filtered(&[]);
            let mut w = d.waits.iter().find(|w| w.r#ref == "unews").unwrap().clone();
            w.r#ref = r.into();
            d.waits.push(w);
            let mut inbox = Inbox { data: Some(d), ..Default::default() };
            let order = inbox.known(&inbox.all_rows());
            let card = order.iter().find(|c| c.key == "th:r1:news").unwrap().clone();
            assert!(card.needs_answer() && card.clears().is_empty(), "{r}");
            assert!(inbox.done(&[card], &order, Instant::now()).is_empty() && inbox.leaving.is_empty(), "{r}: nothing approved, answered or hidden");
        }
    }

    #[test]
    fn a_dm_read_while_open_stays_and_a_resolved_one_leaves() {
        let mut inbox = Inbox { data: Some(filtered(&[])), ..Default::default() };
        let dm = inbox.all_rows()[6].card.clone();
        open(&mut inbox, &dm.key);
        frame(&mut inbox);
        inbox.answered(filtered(&["main"]), Instant::now());
        assert!(frame(&mut inbox).0.contains(&dm.key), "its row is made of its wait: gone from the answer, held here");
        // ✓ is on purpose
        let mut inbox = Inbox { data: Some(filtered(&[])), ..Default::default() };
        open(&mut inbox, &dm.key);
        frame(&mut inbox);
        inbox.resolve_later(dm.clears(), Instant::now());
        assert!(!frame(&mut inbox).0.contains(&dm.key));
        inbox.undo();
        assert!(frame(&mut inbox).0.contains(&dm.key));
    }

    #[test]
    fn changing_the_filter_keeps_the_conversation_open() {
        let mut inbox = Inbox { data: Some(filtered(&[])), ..Default::default() };
        inbox.set_filter(Filter::All);
        open(&mut inbox, "th:r1:quiet");
        frame(&mut inbox);
        inbox.set_filter(Filter::Pending);
        let (rows, on) = frame(&mut inbox);
        assert!(!rows.contains(&"th:r1:quiet".to_string()), "nothing waits there: not a row of Pending");
        assert_eq!((on.as_deref(), inbox.gone), (Some("th:r1:quiet"), false), "still open, with its actions");
        // a done one too
        inbox.done_asking = true;
        inbox.done_answered(Ok(vec![done_thread("d1", 5.0)]));
        inbox.set_filter(Filter::Done);
        open(&mut inbox, "th:r1:d1");
        assert_eq!(frame(&mut inbox).1.as_deref(), Some("th:r1:d1"));
        inbox.set_filter(Filter::All);
        assert_eq!((frame(&mut inbox).1.as_deref(), inbox.gone), (Some("th:r1:d1"), false));
    }

    #[test]
    fn the_keys_walk_the_filtered_list() {
        let mut inbox = Inbox { data: Some(filtered(&[])), ..Default::default() };
        let order = |i: &Inbox| -> Vec<Card> { i.shown(&i.all_rows()).into_iter().map(|r| r.card).collect() };
        let mut seen = vec![];
        for _ in 0..5 {
            let o = order(&inbox);
            inbox.step(&o, true);
            seen.push(inbox.cursor.clone().unwrap());
        }
        assert_eq!(seen[..4], [YOU, "th:r1:close", "th:r1:ask", "th:r1:news"], "quiet is not stepped on");
        // on news (Enter), read, then Esc: it leaves; j goes on with the row now at its place, k with the one before
        inbox.step(&order(&inbox), false);
        assert_eq!(inbox.cursor.as_deref(), Some("th:r1:news"));
        open(&mut inbox, "th:r1:news");
        frame(&mut inbox);
        inbox.answered(filtered(&["news"]), Instant::now());
        frame(&mut inbox);
        inbox.closed = true;
        frame(&mut inbox);
        let o = order(&inbox);
        inbox.step(&o, true);
        assert_eq!(inbox.cursor.as_deref(), Some(seen[4].as_str()), "not back to the top");
        inbox.cursor = Some("th:r1:news".into());
        inbox.step(&o, false);
        assert_eq!(inbox.cursor.as_deref(), Some("th:r1:ask"));
        // another list: from its top
        inbox.set_filter(Filter::All);
        assert_eq!(inbox.cursor, None);
    }

    #[test]
    fn text_helpers_match_the_web() {
        assert_eq!(fold("Ána ÇÃO"), "ana cao");
        assert_eq!(mention_spans("@a @b(@c) x@d (@e"), vec![(0, 2), (3, 5), (6, 8), (15, 17)]);
        assert_eq!(mention_spans("@ @x"), vec![(2, 4)]);
        assert_eq!(preview("# Título\n\n- **um** item\n> citação com [link](http://x)\n```\ncode\n```\nfim `x`"), "Título · um item · citação com link · fim x");
        assert_eq!(preview("1. primeiro\n2. _segundo_ ~~riscado~~"), "primeiro · segundo riscado");
        let now = 1_000_000_000_000.0;
        assert_eq!(since(now - 30_000.0, now), tr("agora"));
        assert_eq!(since(now - 5.0 * 60_000.0, now), "5 min");
        assert_eq!(since(now - 125.0 * 60_000.0, now), "2h");
        assert_eq!(since(now - 3.0 * 86_400_000.0, now), "3d");
        assert!(!since(now - 30.0 * 86_400_000.0, now).is_empty());
        let ch = choices_of(Some(r#"{"options":["Sim","Não"],"multi":false}"#)).unwrap();
        assert_eq!((ch.options.len(), ch.multi, ch.closed), (2, false, false));
        assert_eq!(choices_of(Some(r#"{"options":["só uma"]}"#)), None);
        assert_eq!(choices_of(Some("not json")), None);
        assert_eq!(choices_of(None), None);
        assert_eq!(message_id("m12"), Some(12));
        assert_eq!(message_id("m0"), None);
        assert_eq!(message_id("t12"), None);
        assert_eq!(message_id("mx"), None);
    }
}
