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
//! each asks of you and its red number (`one_list`, `thread_rows_of`). Those rows have no action: opening one reads it (the
//! workspace's look reads its thread, live.rs `reads`). The conversations (your DM, DMs, groups, a room's main) are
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
#[derive(Deserialize, serde::Serialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct CreatorAgent {
    pub via: Option<String>,
}

/// A thread's newest public line (flattened, at most 280 chars). `kind` "agent": an agent wrote it.
#[derive(Deserialize, serde::Serialize, Clone, Debug, Default, PartialEq)]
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
#[derive(Deserialize, serde::Serialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ThreadTasks {
    pub done: u64,
    pub total: u64,
}

/// One thread that is for you (shared/schemas.ts InboxThread). A `why` or a `status` this app does not know is kept
/// and ignored (the server only adds values).
#[derive(Deserialize, serde::Serialize, Clone, Debug, Default, PartialEq)]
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
    /// The last reentry after a dismissal, once the room's revision reached the Inbox (web `follow_revision`): a
    /// dismissal confirmed at a lower revision lets the row back (smart_inbox.rs `Dismissals::following`).
    pub follow_revision: Option<i64>,
    /// Your read point in the thread (decocms/chat#1535, src/forYou.ts): new since you read it when `last.id` is past
    /// it (`thread_bold`). None: not known yet (a row from before it), drawn as read.
    pub read_id: Option<i64>,
}

impl InboxThread {
    /// Your read point as `thread_bold` reads it (web shared/state/facts.ts `readId`): a row without one and your own
    /// last line (not your agent's) count as read.
    pub fn read_point(&self, me: &str) -> i64 {
        let last = self.last.as_ref();
        let last_id = last.map_or(0, |l| l.id);
        match self.read_id {
            Some(read) if !last.is_some_and(|l| l.author == me && l.kind.is_none()) => read,
            _ => last_id,
        }
    }
}

/// A thread row is bold when the thread has anything new since you read it, in every list (web shared/state/select.ts
/// `threadBold`, Gimenes' decision B, decocms/chat#1535): its newest message is past your read point, for you or not,
/// or it has a red number. A thread you dismissed is plain. The one rule of Conversas / the Inbox, the home's cards,
/// a pinned room's panel and the room's threads list (`App::thread_bold`, `InboxLine::bold`). DMs keep their own rule.
pub fn thread_bold(red: u64, last_id: i64, read_id: i64, dismissed: bool) -> bool {
    !dismissed && (red > 0 || last_id > read_id)
}

/// A list of threads with your notifications on top (web shared/state/select.ts `notifiedFirst`, decocms/chat#1545):
/// the rows with a red number (`red`: a mention, a reply to you, a task in review) first, then the others, each part
/// in the order it came (newest first). Only the red number moves a row, not bold (thread 000df478).
/// No list uses it: every list is newest first (Gimenes, deco.chat df22340d msg 4594, decocms/chat#1556). It is kept
/// for the sort button being designed (thread df22340d), which turns this order on.
#[cfg_attr(not(test), allow(dead_code))]
pub fn notified_first<T>(rows: Vec<T>, red: impl Fn(&T) -> u64) -> Vec<T> {
    let (mut top, rest): (Vec<T>, Vec<T>) = rows.into_iter().partition(|row| red(row) > 0);
    top.extend(rest);
    top
}

/// `GET /api/inbox/threads`: a page of threads and the next one's cursor (null at the end).
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ThreadsPage {
    #[serde(deserialize_with = "rows")]
    pub threads: Vec<InboxThread>,
    pub next: Option<String>,
    /// With `room=`: the server has projected every thread you follow there (shared/schemas.ts
    /// `InboxThreadsResult.scope_complete`; room_for_you.rs).
    pub scope_complete: Option<bool>,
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
            // the Inbox's row comes as a DM with chat (decocms/chat#1460), but its threads are threads, not a DM's
            if crate::smart_inbox::is_id(&id) {
                continue;
            }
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
        book == self.dm || self.dms.contains_key(book) || self.groups.contains(book) || crate::live::is_dm_id(book) || crate::chat_channel::is_id(book)
    }

    /// Their name when your home knows it, else their email (web personName).
    pub fn person_name(&self, email: &str) -> String {
        let name = if email == self.email { Some(&self.name) } else { self.names.get(email) };
        name.filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| email.to_string())
    }

    /// A room's name in a list across rooms: a DM is named after the other person, yours is "Você" (web roomLabel).
    pub fn room_label(&self, book: &str, title: &str) -> String {
        if crate::inbox_chat::is_owner_only(book) {
            return crate::chat_channel::NAME.into();
        }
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

/// A thread row's time, the same in every list of threads (web room-sidebar/inbox.ts `rowAgo`, decocms/chat#1524): the
/// Inbox, Todas, a room's threads, a pinned room's panel. "agora", "5 min", "3 h", "2 d", rounded; no "ontem", no date
/// (a room's or a DM's row keeps `short_ago`). Seconds or ms.
pub fn since(ts: f64, now: f64) -> String {
    let ms = if ts < 1e12 { ts * 1000.0 } else { ts };
    let minutes = ((now - ms) / 60_000.0).round() as i64;
    match minutes {
        ..1 => tr("agora").into(),
        1..60 => format!("{minutes} min"),
        60..1440 => format!("{} h", (minutes as f64 / 60.0).round()),
        _ => format!("{} d", (minutes as f64 / 1440.0).round()),
    }
}

#[cfg(test)]
mod thread_bold_tests {
    use super::{InboxThread, ThreadLast, thread_bold};

    /// web shared/state/select.ts `threadBold` (decocms/chat#1535, scripts/state-facts.test.ts "thread bold").
    #[test]
    fn new_since_your_read_point_or_a_red_number_and_dismissed_is_plain() {
        assert!(thread_bold(0, 9, 5, false));
        assert!(!thread_bold(0, 9, 9, false));
        assert!(thread_bold(1, 9, 9, false));
        assert!(!thread_bold(1, 9, 5, true));
    }

    #[test]
    fn the_read_point_of_a_page_row() {
        let row = |author: &str, kind: Option<&str>, read_id: Option<i64>| InboxThread {
            last: Some(ThreadLast { id: 9, author: author.into(), kind: kind.map(Into::into), ..Default::default() }),
            read_id,
            ..Default::default()
        };
        assert_eq!(row("bruno@x.com", None, Some(5)).read_point("me@x.com"), 5);
        // a row from before read_id, and your own last line, are read; your agent's line is news
        assert_eq!(row("bruno@x.com", None, None).read_point("me@x.com"), 9);
        assert_eq!(row("me@x.com", None, Some(2)).read_point("me@x.com"), 9);
        assert_eq!(row("me@x.com", Some("agent"), Some(2)).read_point("me@x.com"), 2);
        // decoded from the server's row
        let t: InboxThread = serde_json::from_str(r#"{"book_id":"r","thread":"t1","last":{"id":9,"author":"b","text":""},"read_id":5}"#).unwrap();
        assert!(thread_bold(0, 9, t.read_point("me@x.com"), false));
    }
}

#[cfg(test)]
mod since_tests {
    #[test]
    fn every_thread_row_says_3_h() {
        let now = 1_800_000_000_000.0;
        let ago = |min: f64| super::since(now - min * 60_000.0, now);
        assert_eq!(ago(5.0), "5 min");
        assert_eq!(ago(160.0), "3 h"); // was "2h" (rounded down)
        assert_eq!(ago(60.0 * 24.0 * 2.0), "2 d");
        assert_eq!(ago(60.0 * 24.0 * 10.0), "10 d"); // was a date after 7 days
        assert_eq!(super::since((now - 160.0 * 60_000.0) / 1000.0, now), "3 h"); // seconds
    }
}

/// Your Claude's question's buttons (an a<msg> wait carries them in `about`: `{options, multi}`; web choicesOf).
#[derive(Clone, Debug, PartialEq)]
pub struct Choices {
    pub options: Vec<String>,
    pub multi: bool,
    pub closed: bool,
    /// Closed by "Aprovar tudo" or a rule (the server approved it), or by you without an answer (`ask.dismiss`).
    pub auto: bool,
    pub dismissed: bool,
    /// A permission ask's tool and the hosts of its URLs: "Aprovar sempre" makes its rule from it (asks.rs).
    pub target: Option<crate::asks::Target>,
}

pub fn choices_of(raw: Option<&str>) -> Option<Choices> {
    let raw = raw?;
    if raw.encode_utf16().count() > 16384 {
        return None;
    }
    choices_in(&serde_json::from_str(raw).ok()?)
}

/// The same, from a message's own `choices` (web chat-interactive/eligibility.ts choicesOf).
pub fn choices_in(v: &Value) -> Option<Choices> {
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
    Some(Choices { options, multi: v["multi"] == true, closed, auto: v["closed"] == "auto", dismissed: v["closed"] == "dismissed", target: crate::asks::target(&v["target"]) })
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
            // a broadcast (c) is a person's ask to you, never your Claude's (web roomInboxModel `/^[mc]/`)
            kind: if w.r#ref.starts_with(['m', 'c']) {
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
            // a broadcast's text is mode|due: its line says who sent it and when it is due (web waitText)
            text: crate::broadcast::wait_label(w, crate::i18n::english()).unwrap_or_else(|| w.text.clone()),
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
    /// A thread of `/api/inbox/threads` (the one list): its row is the room's thread row with the room's name, and has
    /// no action (opening it reads it).
    pub item: Option<InboxThread>,
}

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
            return crate::api::CHAT_NAME.into();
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
    pub fn clears(&self) -> Vec<Clear> {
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
        if matches!(self.kind, Kind::Task | Kind::Thread) { tr("Concluir") } else { tr("Ciente") }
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

/// A wait ref the server's resolve takes (shared/schemas.ts ResolveWaitBody: `[mabrd]\d+|[tuc][\w-]+`): an ask, your
/// Claude's question, an answer, a task in review, a conversation unread for you, a broadcast. Never an open thread
/// (e<epic>: only Concluir closes it).
fn clearable(r: &str) -> bool {
    match r.split_at_checked(1) {
        Some(("m" | "a" | "b" | "r", n)) => !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()),
        // c<task>: a broadcast; ✓ marks its thread done on the server (POST /api/waits/resolve, decocms/chat#1380)
        Some(("t" | "u" | "c", n)) => !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'),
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

/// Whether a thread is done: out of the open list, under the filter's Concluídas. The one place that says so (another
/// source of "done", such as one of your own per thread, goes here).
pub fn is_done(item: &InboxThread) -> bool {
    item.done || matches!(item.status.as_str(), "done" | "dismissed")
}

/// The threads whose notifications you dismissed (a wait with `thread_dismissed`): no row, from a page or a wait,
/// until you write there or are mentioned and the server drops the flag (web threadInboxRows `dismissed`).
fn dismissed_threads(waits: &[Wait]) -> HashSet<String> {
    waits.iter().filter(|w| w.thread_dismissed.is_some()).map(|w| format!("{}/{}", w.book_id, w.thread)).collect()
}

/// The threads you follow as every list of them shows them (web followedThreadRows, decocms/chat #1493): the open ones,
/// not one whose notifications you dismissed, each once. The Inbox's list (`thread_rows_of`) and the sidebar's Todas
/// (smart_inbox.rs `todas`) take their threads from here, so one cannot show a thread the other drops.
pub fn followed_threads<'a>(threads: &'a [InboxThread], waits: &[Wait]) -> Vec<&'a InboxThread> {
    let dismissed = dismissed_threads(waits);
    let mut seen: HashSet<String> = HashSet::new();
    threads
        .iter()
        .filter(|t| {
            let key = format!("{}/{}", t.book_id, t.thread);
            !is_done(t) && !dismissed.contains(&key) && seen.insert(key)
        })
        .collect()
}

/// The thread rows of `/api/inbox/threads` (web threadInboxRows + waitingThreadRows): every open thread for you, one
/// row each; then the requests whose thread is not on a loaded page yet (a message for you, a thread to close), drawn
/// from the wait, so every request has its row from the start. Not a room's main thread nor a conversation's: their
/// rows are the conversation's.
pub fn thread_rows_of(threads: &[InboxThread], waits: &[Wait], who: &Who) -> Vec<Card> {
    let here = |book: &str, thread: &str| -> Vec<Wait> { waits.iter().filter(|w| w.book_id == book && w.thread == thread).cloned().collect() };
    let dismissed = dismissed_threads(waits);
    let followed = followed_threads(threads, waits);
    let mut seen: HashSet<String> = followed.iter().map(|t| format!("{}/{}", t.book_id, t.thread)).collect();
    let mut out: Vec<Card> = followed.into_iter().map(|item| thread_card(item.clone(), here(&item.book_id, &item.thread), who)).collect();
    for w in waits {
        let key = format!("{}/{}", w.book_id, w.thread);
        if w.thread.is_empty() || w.thread == "main" || who.is_conversation(&w.book_id) || seen.contains(&key) || dismissed.contains(&key) {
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
        (self.done_threads, self.done_error, self.done_stale, self.done_asking, self.done_at) = (None, None, false, false, None);
    }
}

/// The filter.
impl Inbox {
    /// Every row of the one list, whatever the filter (the briefing reads these).
    pub fn all_rows(&self) -> Vec<Row> {
        self.data.as_ref().map(|d| one_list(d, &self.lists())).unwrap_or_default()
    }

    /// The done threads as rows, the latest first. One open again (it is in `all`) is no longer done.
    fn done_rows(&self, all: &[Row]) -> Vec<Row> {
        let Some(data) = &self.data else { return vec![] };
        let mut out: Vec<Row> = self
            .done_threads
            .iter()
            .flatten()
            .filter(|t| is_done(t))
            .map(|t| {
                // its red number, when something new was said there; nothing done asks for an action
                let waits = data.waits.iter().filter(|w| w.book_id == t.book_id && w.thread == t.thread && w.r#ref.starts_with('u')).cloned().collect();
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
            Ok(threads) => (self.done_threads, self.done_error) = (Some(threads), None),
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
        let present: HashSet<String> =
            data.waits.iter().chain(&data.threads).map(|w| format!("{}/{}", w.book_id, w.r#ref))
                .chain(data.mentions.iter().map(|m| format!("{}/d{}", m.book_id, m.msg_id)))
                // a task Concluir hid (`book/t<task>`): hidden while the answer still lists it as open
                .chain(data.tasks.iter().map(|t| format!("{}/t{}", t.book_id, t.task_id)))
                .collect();
        let hidden = &mut self.hidden;
        self.sent.retain(|(k, at)| {
            let keep = present.contains(k) && now.duration_since(*at) < SENT_HOLD;
            if !keep {
                hidden.remove(k);
            }
            keep
        });
        self.data = Some(data);
        self.error = None;
        self.asked_more = None;
        self.done_stale = true;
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
        }
        self.trace.push("undo".into());
        true
    }

    /// How many asks the Undo toast offers back (0: no toast).
    pub fn undoing(&self) -> usize {
        self.later.as_ref().map_or(0, |l| l.0.len())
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
        thread_dismissed: None,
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
        follow_revision: None,
        read_id: None,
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
