//! What the Inbox reads (web shared/schemas.ts InboxResult, src/forYou.ts): `GET /api/inbox/threads` as the person,
//! every open thread that is for you across your rooms (`followed_threads`), with /api/me's waits; the older
//! `/api/inbox` answer is still read by `parse` (the parity bench). Its text helpers (`fold`, `preview`, `since`,
//! `mention_spans`), a message's choices (`choices_in`) and a thread's wait (`thread_wait`) are read across the app.
//! No egui here: live.rs fetches, smart_inbox.rs draws Pra você and Todas from it.

use crate::api::Wait;
use crate::i18n::tr;
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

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

    /// Their name when your home knows it, else their email (web personName).
    pub fn person_name(&self, email: &str) -> String {
        let name = if email == self.email { Some(&self.name) } else { self.names.get(email) };
        name.filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| email.to_string())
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
    let text = &*crate::apps::marker_text(text); // an app's line: "App: <tool>" (decocms/chat#1687)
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

/// A message's choices, from its own `choices` (web chat-interactive/eligibility.ts choicesOf).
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

// ---- threads for you ----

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

/// The most items one `POST /api/waits/resolve-many` takes (shared/schemas.ts ResolveWaitsBody): a longer list is
/// sent in parts, or the server refuses all of it.
pub const RESOLVE_MANY_MAX: usize = 200;

// ---- the Inbox's read (live.rs `Worker::home`): Pra você and Todas (smart_inbox.rs) draw from it ----

#[derive(Default)]
pub struct Inbox {
    /// The last answer (None: not read yet).
    pub data: Option<InboxResult>,
    /// The last read failed (the list keeps the answer before it).
    pub error: Option<String>,
}

impl Inbox {
    /// The account signed out: its answer goes.
    pub fn forget(&mut self) {
        (self.data, self.error) = (None, None);
    }

    /// A new answer.
    pub fn answered(&mut self, data: InboxResult) {
        self.data = Some(data);
        self.error = None;
    }
}
