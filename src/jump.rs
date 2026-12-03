//! Going to a message, as the web's chat viewport (web/features/chat-viewport/controller.ts `go`/`reveal`,
//! surface.ts): a `#m<id>` link, a reply's quote, a search hit or a notification puts the message in the middle of
//! the chat and highlights it for a moment (Message.svelte `flash`, `bg-accent` for 1.8 s). A message that is not
//! loaded yet is looked for in older pages of its thread (the "Buscando a mensagem…" notice), at most
//! MESSAGE_SEARCH_PAGES of them; then "Não achei essa mensagem nesta sala.". Also the app's own links
//! (rich-text/appLinks.ts) and "Criar thread"'s Desfazer window (chat/threadUndo.ts).

use crate::api::Room;
use std::time::{Duration, Instant};

/// How long a message stays highlighted after a jump (Message.svelte `highlight`).
pub const FLASH: Duration = Duration::from_millis(1800);
/// Older pages a jump reads before it gives up (controller.ts MESSAGE_SEARCH_PAGES).
pub const SEARCH_PAGES: u32 = 15;
/// How long a thread you just started from a main-room message offers "Desfazer" (threadUndo.ts THREAD_UNDO_MS).
pub const THREAD_UNDO: Duration = Duration::from_secs(5);
/// How long the notices stay (room-scope/controller.ts: searching 1.5 s, the others 7 s).
pub const NOTICE_SEARCHING: Duration = Duration::from_millis(1500);
pub const NOTICE_MISSING: Duration = Duration::from_secs(7);

/// The production host: its links count as the app's own (appLinks.ts APP_ORIGINS), as do the page's own origin's.
const APP_ORIGINS: [&str; 1] = ["https://chat.decocms.com"];

/// A message to go to, and how far the search went.
#[derive(Clone, Debug, PartialEq)]
pub struct Jump {
    pub id: i64,
    /// The thread the link named (`?t=`), when the message is not loaded to say its own.
    pub thread: Option<String>,
    pub at: Instant,
    /// Older pages asked for while looking for it.
    pub pages: u32,
}

impl Jump {
    pub fn new(id: i64, thread: Option<String>) -> Self {
        Jump { id, thread, at: Instant::now(), pages: 0 }
    }
}

/// What a jump does this frame.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// The message is in the thread on screen: scroll it to the middle and highlight it.
    Reveal,
    /// It is in another thread: open that one first.
    Thread(String),
    /// Not loaded: read the page of the open thread before this id (None: its newest).
    Older(Option<i64>),
    /// Waiting for a page asked for, or for the socket.
    Wait,
    /// Not in this room (or not found in SEARCH_PAGES pages).
    Missing,
}

fn thread_of(m: &crate::api::Message) -> &str {
    m.epic_id.as_deref().unwrap_or("main")
}

/// The web's `go`: the loaded message's own thread first, else the link's; then reveal it, or page back for it.
/// `asked`: the page before this id was already asked for (an answer still on its way).
pub fn step(room: &Room, view: &str, j: &Jump, asked: impl Fn(Option<i64>) -> bool) -> Step {
    if let Some(m) = room.messages.iter().find(|m| m.id == j.id) {
        let t = thread_of(m);
        return if t == view { Step::Reveal } else { Step::Thread(t.to_string()) };
    }
    if let Some(t) = j.thread.as_deref().filter(|t| *t != view && room.epics.iter().any(|e| e.id == *t)) {
        return Step::Thread(t.to_string());
    }
    let Some(live) = room.live.as_ref() else { return Step::Missing };
    if live.complete.contains(view) {
        return Step::Missing;
    }
    if !live.connected {
        return Step::Wait;
    }
    let before = room.messages.iter().filter(|m| thread_of(m) == view).map(|m| m.id).min();
    if before.is_some_and(|b| b < j.id) {
        return Step::Missing; // newer than the oldest loaded and not here: not in this thread
    }
    if asked(before) {
        return Step::Wait;
    }
    if j.pages >= SEARCH_PAGES {
        return Step::Missing;
    }
    Step::Older(before)
}

/// A link to this app (appLinks.ts appLink): `<origin>/b/<room>[?t=<thread>][#m<id> | #e<id> | #doc:<id>]` on the
/// production host or on `origin` (the one the app talks to). None for any other link, or one to a file or an app.
#[derive(Debug, PartialEq)]
pub struct AppLink {
    pub room: String,
    pub thread: Option<String>,
    pub message: Option<i64>,
}

pub fn app_link(href: &str, origin: &str) -> Option<AppLink> {
    let origin = origin.trim_end_matches('/');
    let rest = std::iter::once(origin).chain(APP_ORIGINS).filter(|o| !o.is_empty()).find_map(|o| href.strip_prefix(o))?;
    let rest = rest.strip_prefix("/b/")?;
    let (path, hash) = rest.split_once('#').map_or((rest, ""), |(p, h)| (p, h));
    let (path, query) = path.split_once('?').map_or((path, ""), |(p, q)| (p, q));
    let room = path.strip_suffix('/').unwrap_or(path);
    if !(6..=40).contains(&room.len()) || !room.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) {
        return None;
    }
    let message = hash.strip_prefix('m').map(|n| n.parse::<i64>().ok().filter(|n| *n > 0));
    let epic = hash.strip_prefix('e').filter(|_| message.is_none()).or_else(|| hash.strip_prefix("doc:"));
    if !hash.is_empty() && message.is_none() && epic.is_none() {
        return None; // a file (#f…), an app or the doc pane: not a place
    }
    let message = match message {
        Some(None) => return None,
        Some(Some(n)) => Some(n),
        None => None,
    };
    let queried = query.split('&').find_map(|kv| kv.strip_prefix("t=")).map(|t| t.replace("%2D", "-"));
    let thread = queried.or(epic.map(String::from));
    let good = |t: &str| (1..=64).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if thread.as_deref().is_some_and(|t| !good(t)) {
        return None;
    }
    Some(AppLink { room: room.to_string(), thread: thread.filter(|t| t != "main"), message })
}

/// `#m<id>`: a message of this room (rich-text/links.ts linkTarget's `message`).
pub fn message_ref(href: &str) -> Option<i64> {
    href.strip_prefix("#m").and_then(|n| n.parse::<i64>().ok()).filter(|n| *n > 0 && href.len() > 2 && href[2..].bytes().all(|b| b.is_ascii_digit()))
}

/// Where the message list keeps your place while older messages come in above it (the web's scroll anchoring):
/// the message that was first last frame and how far below the list's top it was. When it is no longer the first,
/// the list scrolls down by how much it moved, so what you read stays where it was.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Anchor {
    pub key: (String, String),
    pub id: i64,
    pub y: f32,
}

/// How far to scroll after this frame's layout: `first` is this frame's first message, `seen` the anchor message's
/// offset now (None: not drawn this frame).
pub fn anchor_shift(prev: Option<&Anchor>, key: &(String, String), first: i64, seen: Option<f32>) -> f32 {
    match (prev, seen) {
        (Some(a), Some(y)) if a.key == *key && a.id != first => y - a.y,
        _ => 0.0,
    }
}

/// The thread just started with "Criar thread" (threadUndo.ts startedThread): its id and when.
#[derive(Clone, Debug, PartialEq)]
pub struct Started {
    pub id: String,
    pub at: Instant,
}

/// The origin card offers "Desfazer" (Chat.svelte `undoable`): this thread, still empty, younger than 5 s.
pub fn undoable(started: Option<&Started>, thread: &str, replies: usize, now: Instant) -> bool {
    started.is_some_and(|s| s.id == thread && replies == 0 && now.duration_since(s.at) < THREAD_UNDO)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{Epic, Message};
    use crate::live::Extra;

    fn msg(id: i64, thread: &str) -> Message {
        serde_json::from_value(serde_json::json!({"id": id, "from": "ana", "at": "", "text": "x", "epic_id": if thread == "main" { None } else { Some(thread) }})).unwrap()
    }
    fn room(ids: &[(i64, &str)], live: Option<Extra>) -> Room {
        let mut r = Room::default();
        r.messages = ids.iter().map(|(i, t)| msg(*i, t)).collect();
        r.epics = vec![serde_json::from_value::<Epic>(serde_json::json!({"id": "e1", "title": "t"})).unwrap()];
        r.live = live;
        r
    }
    fn live(complete: &[&str]) -> Option<Extra> {
        Some(Extra { connected: true, complete: complete.iter().map(|s| s.to_string()).collect(), ..Default::default() })
    }

    #[test]
    fn a_loaded_message_is_revealed_in_its_own_thread() {
        let r = room(&[(5, "main"), (6, "e1")], live(&[]));
        assert_eq!(step(&r, "main", &Jump::new(5, None), |_| false), Step::Reveal);
        assert_eq!(step(&r, "main", &Jump::new(6, None), |_| false), Step::Thread("e1".into()));
    }

    #[test]
    fn a_missing_message_pages_back_until_the_thread_is_complete() {
        let r = room(&[(50, "main"), (51, "main")], live(&[]));
        assert_eq!(step(&r, "main", &Jump::new(7, None), |_| false), Step::Older(Some(50)));
        assert_eq!(step(&r, "main", &Jump::new(7, None), |b| b == Some(50)), Step::Wait, "that page is on its way");
        let mut far = Jump::new(7, None);
        far.pages = SEARCH_PAGES;
        assert_eq!(step(&r, "main", &far, |_| false), Step::Missing, "15 pages and no message");
        let done = room(&[(50, "main")], live(&["main"]));
        assert_eq!(step(&done, "main", &Jump::new(7, None), |_| false), Step::Missing);
        assert_eq!(step(&r, "main", &Jump::new(60, None), |_| false), Step::Missing, "newer than the oldest loaded: not in this thread");
        assert_eq!(step(&room(&[(50, "main")], None), "main", &Jump::new(7, None), |_| false), Step::Missing, "no live paging");
    }

    #[test]
    fn a_link_with_a_thread_opens_it_first() {
        let r = room(&[(50, "main")], live(&[]));
        assert_eq!(step(&r, "main", &Jump::new(7, Some("e1".into())), |_| false), Step::Thread("e1".into()));
        assert_eq!(step(&r, "main", &Jump::new(7, Some("nope".into())), |_| false), Step::Older(Some(50)), "a thread the room doesn't have");
    }

    #[test]
    fn app_links_as_the_web() {
        let o = "http://127.0.0.1:8798";
        assert_eq!(app_link("https://chat.decocms.com/b/e557920a4fe6#m42", o), Some(AppLink { room: "e557920a4fe6".into(), thread: None, message: Some(42) }));
        assert_eq!(app_link("http://127.0.0.1:8798/b/e557920a4fe6?t=be7c4b3e#m42", o), Some(AppLink { room: "e557920a4fe6".into(), thread: Some("be7c4b3e".into()), message: Some(42) }));
        assert_eq!(app_link("https://chat.decocms.com/b/e557920a4fe6#ebe7c4b3e", o).unwrap().thread.as_deref(), Some("be7c4b3e"));
        assert_eq!(app_link("https://chat.decocms.com/b/e557920a4fe6?t=main", o).unwrap().thread, None);
        assert_eq!(app_link("https://chat.decocms.com/b/e557920a4fe6#fabc", o), None, "a file is not a place");
        assert_eq!(app_link("https://chat.decocms.com/b/e557920a4fe6#m0", o), None);
        assert_eq!(app_link("https://evil.test/b/e557920a4fe6#m4", o), None, "another host");
        assert_eq!(app_link("https://chat.decocms.com/b/AB#m4", o), None);
        assert_eq!(message_ref("#m12"), Some(12));
        assert_eq!(message_ref("#m"), None);
        assert_eq!(message_ref("#m1x"), None);
    }

    #[test]
    fn the_place_you_read_stays_when_older_messages_come_in() {
        let key = ("r".to_string(), "main".to_string());
        let a = Anchor { key: key.clone(), id: 50, y: 52.0 };
        assert_eq!(anchor_shift(Some(&a), &key, 50, Some(52.0)), 0.0, "nothing came in");
        assert_eq!(anchor_shift(Some(&a), &key, 1, Some(3052.0)), 3000.0, "a page above: scroll down by its height");
        assert_eq!(anchor_shift(Some(&a), &("r".into(), "e1".into()), 1, Some(3052.0)), 0.0, "another thread");
        assert_eq!(anchor_shift(None, &key, 1, Some(10.0)), 0.0);
    }

    #[test]
    fn undo_lasts_five_seconds_on_an_empty_thread() {
        let now = Instant::now();
        let s = Started { id: "e1".into(), at: now };
        assert!(undoable(Some(&s), "e1", 0, now + Duration::from_secs(4)));
        assert!(!undoable(Some(&s), "e1", 0, now + Duration::from_secs(5)));
        assert!(!undoable(Some(&s), "e1", 1, now), "someone already wrote there");
        assert!(!undoable(Some(&s), "e2", 0, now));
        assert!(!undoable(None, "e1", 0, now));
    }
}
