//! Links to this app in a message or the composer (a room, a thread, a message, a DM), drawn as the web's chip
//! (rich-text/appLinks.ts, linkResolver.ts, AppLinkChip.svelte; composer/model.ts roomLinks): where the link goes,
//! with its mark (the room's, the thread's bubble, the person's avatar), or "Sala privada" with a lock for a place you
//! can't see. Answers come from the open room (its threads), your rooms, or one `GET /api/books/:id/link` per place,
//! kept for the app's life; until one comes (or when it can't), the link stays a plain link.

use crate::i18n::tr;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The production host; the app's own origin (a local server, a preview) counts too.
pub const APP_ORIGINS: [&str; 1] = ["https://chat.decocms.com"];
/// The web's CALL_THREAD (shared/call.ts).
const CALL_THREAD: &str = "call";

/// A place in this app a link names.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AppLink {
    pub room: String,
    /// A thread other than main (`?t=`, `#e<id>`, `#doc:<id>`).
    pub thread: Option<String>,
    /// `#m<id>`.
    pub message: Option<i64>,
}

impl AppLink {
    fn key(&self) -> String {
        format!("{}|{}|{}", self.room, self.thread.as_deref().unwrap_or(""), self.message.map(|m| m.to_string()).unwrap_or_default())
    }
}

/// The server's answer (shared/schemas.ts LinkResolution).
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Resolution {
    #[serde(rename_all = "camelCase")]
    Message { room: String, id: i64, thread: String, author: String, name: String, thread_title: Option<String>, room_title: String },
    #[serde(rename_all = "camelCase")]
    Thread { room: String, thread: String, title: String, owner_name: Option<String> },
    Room { room: String, title: String, icon: Option<u64> },
    Dm { room: String, email: String, name: String },
    Private,
}

/// What goes in a chip's mark.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Room { id: String, title: String, icon: Option<u64> },
    Person(String),
    Thread,
    Lock,
    /// A mention link in the composer (web fieldTokens.ts `mention`): no mark, the chat's purple @name.
    Mention,
}

/// How a piece of a chip's words is set: the name (medium), the rest, or the muted bits ("em", "· Ana").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Strong,
    Plain,
    Muted,
}

/// A chip as the chat draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    pub private: bool,
    pub mark: Mark,
    pub parts: Vec<(String, Tone)>,
}

impl Chip {
    /// Its words as one line (the composer's token).
    pub fn label(&self) -> String {
        self.parts.iter().map(|(t, _)| t.as_str()).collect()
    }
}

fn first_name(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or(name)
}

/// The chip of an answer: AppLinkChip's words and marks.
pub fn chip(r: &Resolution) -> Chip {
    match r {
        Resolution::Message { author, name, thread, thread_title, room_title, .. } => {
            let place = thread_title.clone().unwrap_or_else(|| if thread == CALL_THREAD { tr("Chat da call").into() } else if room_title.is_empty() { tr("Você").into() } else { room_title.clone() });
            Chip {
                private: false,
                mark: Mark::Person(author.clone()),
                parts: vec![(name.clone(), Tone::Strong), (format!(" {} ", tr("em")), Tone::Muted), (place, Tone::Plain)],
            }
        }
        Resolution::Thread { thread, title, owner_name, .. } => {
            let mut parts = vec![(if thread == CALL_THREAD { tr("Chat da call").into() } else { title.clone() }, Tone::Plain)];
            if let Some(o) = owner_name.as_deref().filter(|o| !o.is_empty()) {
                parts.push((format!(" · {}", first_name(o)), Tone::Muted));
            }
            Chip { private: false, mark: Mark::Thread, parts }
        }
        Resolution::Room { room, title, icon } => Chip { private: false, mark: Mark::Room { id: room.clone(), title: title.clone(), icon: *icon }, parts: vec![(title.clone(), Tone::Plain)] },
        Resolution::Dm { email, name, .. } => {
            Chip { private: false, mark: Mark::Person(email.clone()), parts: vec![(if name.is_empty() { tr("Você").into() } else { name.clone() }, Tone::Plain)] }
        }
        Resolution::Private => Chip { private: true, mark: Mark::Lock, parts: vec![(tr("Sala privada").into(), Tone::Plain)] },
    }
}

/// The app's own origin (the session's server), read once.
fn own_origin() -> &'static str {
    static O: OnceLock<String> = OnceLock::new();
    O.get_or_init(crate::jobs::origin)
}

fn is_thread_id(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// `href` as a place in this app (appLinks.ts appLink), on the production host or the app's own origin.
pub fn parse(href: &str) -> Option<AppLink> {
    parse_at(href, own_origin())
}

pub fn parse_at(href: &str, origin: &str) -> Option<AppLink> {
    let rest = APP_ORIGINS.iter().chain(std::iter::once(&origin)).find_map(|o| href.strip_prefix(o.trim_end_matches('/')))?;
    let (rest, hash) = rest.split_once('#').map_or((rest, ""), |(a, b)| (a, b));
    let (path, query) = rest.split_once('?').map_or((rest, ""), |(a, b)| (a, b));
    let room = path.strip_prefix("/b/")?.trim_end_matches('/');
    if !(6..=40).contains(&room.len()) || !room.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) {
        return None;
    }
    let message = hash.strip_prefix('m').filter(|m| !m.is_empty() && m.chars().all(|c| c.is_ascii_digit()));
    let epic = hash.strip_prefix('e').filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'));
    let doc = hash.strip_prefix("doc:").filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'));
    // a file (#f), an app or the doc pane is not a place the chip names: those links stay links
    if !hash.is_empty() && message.is_none() && epic.is_none() && doc.is_none() {
        return None;
    }
    let queried = query.split('&').find_map(|kv| kv.strip_prefix("t=")).map(String::from);
    let thread = queried.or_else(|| epic.or(doc).map(String::from));
    if thread.as_deref().is_some_and(|t| !is_thread_id(t)) {
        return None;
    }
    let message = match message {
        Some(m) => Some(m.parse::<i64>().ok().filter(|&m| m > 0)?),
        None => None,
    };
    Some(AppLink { room: room.to_string(), thread: thread.filter(|t| t != "main"), message })
}

/// The web address of a thread of `room` on the app's own server (`/b/<room>?t=<thread>`): what an in-room `#e<id>`
/// names, so its chip opens and reads like the URL's (`parse` takes it back).
pub fn thread_url(room: &str, thread: &str) -> String {
    format!("{}/b/{room}?t={thread}", own_origin().trim_end_matches('/'))
}

/// Answers the open screen already has (your rooms, the open room's threads), set each frame by main.rs.
#[derive(Default)]
struct Local {
    rooms: HashMap<String, (String, Option<u64>)>,
    /// (room, thread) → (title, owner's name).
    threads: HashMap<(String, String), (String, Option<String>)>,
}

enum Asked {
    Asking,
    Known(Resolution),
    /// Failed (offline, an error): asked again after a while.
    Failed(Instant),
}

static LOCAL: LazyLock<Mutex<Local>> = LazyLock::new(Default::default);
static ANSWERS: LazyLock<Mutex<HashMap<String, Asked>>> = LazyLock::new(Default::default);
static CTX: OnceLock<egui::Context> = OnceLock::new();

/// Your rooms (id, title, icon) and the open room's threads (room, id, title, owner's name): answered at once.
pub fn set_local(ctx: &egui::Context, rooms: impl Iterator<Item = (String, String, Option<u64>)>, threads: impl Iterator<Item = (String, String, String, Option<String>)>) {
    let _ = CTX.set(ctx.clone());
    let mut l = LOCAL.lock().unwrap_or_else(|e| e.into_inner());
    l.rooms = rooms.map(|(id, t, i)| (id, (t, i))).collect();
    l.threads = threads.map(|(r, id, t, o)| ((r, id), (t, o))).collect();
}

fn local(link: &AppLink) -> Option<Resolution> {
    let l = LOCAL.lock().unwrap_or_else(|e| e.into_inner());
    match (&link.thread, link.message) {
        (None, None) => l.rooms.get(&link.room).map(|(title, icon)| Resolution::Room { room: link.room.clone(), title: title.clone(), icon: *icon }),
        (Some(t), None) => l.threads.get(&(link.room.clone(), t.clone())).filter(|(title, _)| !title.trim().is_empty()).map(|(title, owner)| Resolution::Thread {
            room: link.room.clone(),
            thread: t.clone(),
            title: title.clone(),
            owner_name: owner.clone(),
        }),
        _ => None,
    }
}

/// The composer's version of a local thread: "Room › Thread" (model.ts roomLinks), when the room is yours or open.
pub fn local_thread_label(link: &AppLink) -> Option<String> {
    let l = LOCAL.lock().unwrap_or_else(|e| e.into_inner());
    let (title, _) = l.threads.get(&(link.room.clone(), link.thread.clone()?)).filter(|(t, _)| !t.trim().is_empty())?;
    let room = l.rooms.get(&link.room).map(|(t, _)| t.clone()).unwrap_or_default();
    Some(if room.is_empty() { title.clone() } else { format!("{room} › {title}") })
}

/// Where `link` goes, if known (asks the server once when not: the chip shows when the answer comes).
pub fn read(link: &AppLink) -> Option<Resolution> {
    if link.message.is_none() {
        if let Some(r) = local(link) {
            return Some(r);
        }
    }
    let key = link.key();
    let mut answers = ANSWERS.lock().unwrap_or_else(|e| e.into_inner());
    match answers.get(&key) {
        Some(Asked::Known(r)) => return Some(r.clone()),
        Some(Asked::Asking) => return None,
        Some(Asked::Failed(at)) if at.elapsed() < Duration::from_secs(30) => return None,
        _ => {}
    }
    answers.insert(key.clone(), Asked::Asking);
    drop(answers);
    let link = link.clone();
    std::thread::spawn(move || {
        let mut path = format!("/api/books/{}/link", crate::person::url_encode(&link.room));
        let mut q = vec![];
        if let Some(t) = &link.thread {
            q.push(format!("t={}", crate::person::url_encode(t)));
        }
        if let Some(m) = link.message {
            q.push(format!("m={m}"));
        }
        if !q.is_empty() {
            path = format!("{path}?{}", q.join("&"));
        }
        let got = crate::person::saved(own_origin(), |p| p.get(&path)).ok().and_then(|v| serde_json::from_value::<Resolution>(v).ok());
        ANSWERS.lock().unwrap_or_else(|e| e.into_inner()).insert(key, got.map_or_else(|| Asked::Failed(Instant::now()), Asked::Known));
        if let Some(ctx) = CTX.get() {
            ctx.request_repaint();
        }
    });
    None
}

/// A thread of any of your rooms that `GET /api/search` found (shared/schemas.ts SearchResult `epics`).
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct FoundThread {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub done: bool,
    pub room_id: String,
    /// The room's title.
    pub room: String,
}

#[derive(Deserialize)]
struct SearchAnswer {
    #[serde(default)]
    epics: Vec<FoundThread>,
}

enum Searched {
    Asking,
    Known(Vec<FoundThread>),
    /// Failed (offline, rate limited): asked again after a while.
    Failed(Instant),
}

static SEARCHES: LazyLock<Mutex<HashMap<String, Searched>>> = LazyLock::new(Default::default);

/// The threads of all your rooms whose title has `query` (folded, 2 characters or more: the server's minimum), asked
/// once per query. While a query is on its way, the answer to its longest known prefix stands in (the caller filters
/// it by the full query), so the list doesn't empty out as you type.
pub fn search_threads(query: &str) -> Vec<FoundThread> {
    if query.chars().count() < 2 {
        return vec![];
    }
    let mut asked = SEARCHES.lock().unwrap_or_else(|e| e.into_inner());
    let ask = match asked.get(query) {
        None => true,
        Some(Searched::Failed(at)) => at.elapsed() > Duration::from_secs(30),
        Some(_) => false,
    };
    if ask {
        asked.insert(query.to_string(), Searched::Asking);
        let q = query.to_string();
        std::thread::spawn(move || {
            let path = format!("/api/search?q={}", crate::person::url_encode(&q));
            let got = crate::person::saved(own_origin(), |p| p.get(&path)).ok().and_then(|v| serde_json::from_value::<SearchAnswer>(v).ok());
            let answer = got.map_or_else(|| Searched::Failed(Instant::now()), |a| Searched::Known(a.epics));
            SEARCHES.lock().unwrap_or_else(|e| e.into_inner()).insert(q, answer);
            if let Some(ctx) = CTX.get() {
                ctx.request_repaint();
            }
        });
    }
    let mut cut = query.len();
    loop {
        if let Some(Searched::Known(found)) = asked.get(&query[..cut]) {
            return found.clone();
        }
        match query[..cut].char_indices().last() {
            Some((i, _)) if query[..i].chars().count() >= 2 => cut = i,
            _ => return vec![],
        }
    }
}

/// The links to this app in `text`, as (start, end) char indices and the place (model.ts appLinksIn).
pub fn links_in(text: &str) -> Vec<(usize, usize, AppLink)> {
    let mut out = vec![];
    let mut chars = 0;
    let mut i = 0;
    while i < text.len() {
        let s = &text[i..];
        if (s.starts_with("https://") || s.starts_with("http://")) && (i == 0 || !text[..i].ends_with(|c: char| c.is_alphanumeric())) {
            let len = s.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'')).unwrap_or(s.len());
            let url = &s[..len];
            let n = url.chars().count();
            if let Some(link) = parse(url) {
                out.push((chars, chars + n, link));
            }
            chars += n;
            i += len;
            continue;
        }
        let c = s.chars().next().map_or(1, char::len_utf8);
        chars += 1;
        i += c;
    }
    out
}

/// The href main.rs gets for a clicked chip: the place, not the browser.
pub const HREF: &str = "\u{1}app:";

/// The app's own URL scheme, registered by the installers (deco.chat.wxs; macOS's Info.plist in its own PR; not Linux yet): the web's path after
/// it, `decochat://b/<room>?t=<thread>#m<id>`. The web's room page sends a link here to open it in this app.
pub const SCHEME: &str = "decochat://";

/// A link the OS handed this app as a place. Only what `parse` takes on the web's own host: anything else is None,
/// so a crafted link can't point the app anywhere but a room of chat.decocms.com.
pub fn from_scheme(url: &str) -> Option<AppLink> {
    let rest = url.get(..SCHEME.len()).filter(|s| s.eq_ignore_ascii_case(SCHEME)).map(|_| &url[SCHEME.len()..])?;
    // Windows may hand it with a trailing slash ("…?t=x/")
    parse_at(&format!("{}/{}", APP_ORIGINS[0], rest.trim_end_matches('/')), APP_ORIGINS[0])
}

static OPENED: Mutex<Option<AppLink>> = Mutex::new(None);

/// The OS opened a `decochat://` link (this launch's argument, a later launch's, a macOS Apple Event): main.rs's next
/// frame goes there. ponytail: one slot, the newest link wins; a queue if two links ever arrive within a frame.
pub fn opened(link: AppLink) {
    *OPENED.lock().unwrap_or_else(|e| e.into_inner()) = Some(link);
}

pub fn take_opened() -> Option<AppLink> {
    OPENED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[cfg(test)]
mod tests {
    use super::*;

    const O: &str = "http://127.0.0.1:8811";

    #[test]
    fn parses_the_forms_the_app_writes() {
        let room = parse_at("https://chat.decocms.com/b/e557920a4fe6", O).unwrap();
        assert_eq!((room.room.as_str(), room.thread, room.message), ("e557920a4fe6", None, None));
        let t = parse_at("https://chat.decocms.com/b/e557920a4fe6?t=be7c4b3e", O).unwrap();
        assert_eq!(t.thread.as_deref(), Some("be7c4b3e"));
        assert_eq!(parse_at("http://127.0.0.1:8811/b/e557920a4fe6#ebe7c4b3e", O).unwrap().thread.as_deref(), Some("be7c4b3e"));
        assert_eq!(parse_at("https://chat.decocms.com/b/e557920a4fe6#m42", O).unwrap().message, Some(42));
        assert_eq!(parse_at("https://chat.decocms.com/b/e557920a4fe6?t=main", O).unwrap().thread, None);
    }

    #[test]
    fn leaves_other_links_alone() {
        assert!(parse_at("https://example.com/b/e557920a4fe6", O).is_none());
        assert!(parse_at("https://chat.decocms.com/b/e557920a4fe6#f12", O).is_none()); // a file
        assert!(parse_at("https://chat.decocms.com/b/E55", O).is_none());
        assert!(parse_at("https://chat.decocms.com/b/e557920a4fe6#m0", O).is_none());
        assert!(parse_at("https://chat.decocms.com/settings", O).is_none());
    }

    #[test]
    fn the_chips_say_what_the_web_says() {
        let r: Resolution = serde_json::from_str(r#"{"kind":"thread","room":"r","thread":"t1","title":"Plano","owner":"ana@x","ownerName":"Ana Lima"}"#).unwrap();
        assert_eq!(chip(&r).label(), "Plano · Ana");
        let m: Resolution =
            serde_json::from_str(r#"{"kind":"message","room":"r","id":3,"thread":"main","author":"bia@x","name":"Bia","avatar":null,"threadTitle":null,"roomTitle":"Sala"}"#).unwrap();
        assert_eq!(chip(&m).parts[0], ("Bia".to_string(), Tone::Strong));
        assert_eq!(chip(&m).parts[2].0, "Sala");
        let p: Resolution = serde_json::from_str(r#"{"kind":"private"}"#).unwrap();
        assert!(chip(&p).private && chip(&p).mark == Mark::Lock);
    }

    #[test]
    fn the_scheme_opens_rooms_and_nothing_else() {
        let l = from_scheme("decochat://b/ce4397b5caf8?t=c57c5bfc").unwrap();
        assert_eq!((l.room.as_str(), l.thread.as_deref(), l.message), ("ce4397b5caf8", Some("c57c5bfc"), None));
        assert_eq!(from_scheme("DecoChat://b/ce4397b5caf8/").unwrap().room, "ce4397b5caf8");
        assert_eq!(from_scheme("decochat://b/ce4397b5caf8?t=c57c5bfc/").unwrap().thread.as_deref(), Some("c57c5bfc"));
        assert_eq!(from_scheme("decochat://b/ce4397b5caf8#m42").unwrap().message, Some(42));
        assert!(from_scheme("decochat://evil.test/b/ce4397b5caf8").is_none());
        assert!(from_scheme("decochat://settings").is_none());
        assert!(from_scheme("https://chat.decocms.com/b/ce4397b5caf8").is_none());
        assert!(from_scheme("--menu-bar").is_none());
    }

    #[test]
    fn finds_links_by_char_index() {
        let found = links_in("vê ✅ https://chat.decocms.com/b/e557920a4fe6 e https://x.test/b/abcdef12");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 5);
    }
}
