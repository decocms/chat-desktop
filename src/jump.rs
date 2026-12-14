//! Going to a message, as the web's chat viewport (web/features/chat-viewport/controller.ts `go`/`reveal`,
//! surface.ts): a `#m<id>` link, a reply's quote, a search hit or a notification puts the message in the middle of
//! the chat and highlights it for a moment (Message.svelte `flash`, `bg-accent` for 1.8 s). A message that is not
//! loaded yet is looked for in older pages of its thread (the "Buscando a mensagem…" notice), at most
//! MESSAGE_SEARCH_PAGES of them; then "Não achei essa mensagem nesta sala.". Also the app's own links
//! (rich-text/appLinks.ts) and "Criar thread"'s Desfazer window (chat/threadUndo.ts).

use crate::api::Room;
use std::time::{Duration, Instant};

/// The highlight after a jump, Discord's way (Rafael, over the web's 1.8 s `bg-accent`): the row's tint and edge bar
/// come in over 150 ms, stay 1.5 s and go over 600 ms, all ease-out on one opacity.
pub const FLASH_IN: Duration = Duration::from_millis(150);
pub const FLASH_HOLD: Duration = Duration::from_millis(1500);
pub const FLASH_OUT: Duration = Duration::from_millis(600);
/// How long after "Desfazer" its `epic.del` answer still takes you back to the message.
pub const UNDO_ANSWER: Duration = Duration::from_secs(10);
/// A jump that hasn't found its message by then gives up (a room that never came, pages that never answered).
pub const JUMP_TIMEOUT: Duration = Duration::from_secs(20);
/// Older pages a jump reads before it gives up (controller.ts MESSAGE_SEARCH_PAGES).
pub const SEARCH_PAGES: u32 = 15;
/// How long a thread you just started from a main-room message offers "Desfazer" (threadUndo.ts THREAD_UNDO_MS).
pub const THREAD_UNDO: Duration = Duration::from_secs(5);
/// How long the notices stay (room-scope/controller.ts: searching 1.5 s, the others 7 s).
pub const NOTICE_SEARCHING: Duration = Duration::from_millis(1500);
pub const NOTICE_MISSING: Duration = Duration::from_secs(7);
/// How long after a jump the list keeps its message in the middle (controller.ts JUMP_SETTLE_MS): the scroll's
/// animation, a picture or a page that lays out late, the list's own "back to the newest line" all happen in it.
pub const JUMP_SETTLE: Duration = Duration::from_millis(900);
/// How far from the chat's middle a landed message may sit and still count as centred (surface.ts CENTER_SLACK).
pub const CENTER_SLACK: f32 = 24.0;


/// A message to go to, and how far the search went.
#[derive(Clone, Debug, PartialEq)]
pub struct Jump {
    pub id: i64,
    /// The thread the link named (`?t=`), when the message is not loaded to say its own.
    pub thread: Option<String>,
    /// The room it is in (None: whichever is open): another room's list never runs it.
    pub room: Option<String>,
    pub at: Instant,
    /// Older pages asked for while looking for it.
    pub pages: u32,
}

impl Jump {
    pub fn new(id: i64, thread: Option<String>) -> Self {
        Jump { id, thread, room: None, at: Instant::now(), pages: 0 }
    }

    pub fn in_room(mut self, room: Option<String>) -> Self {
        self.room = room;
        self
    }

    /// Too old to keep looking.
    pub fn expired(&self, now: Instant) -> bool {
        now.duration_since(self.at) > JUMP_TIMEOUT
    }
}

/// A row highlighted after a jump: which, since when, and the opacity it started from (a second jump to it while it
/// still shows goes on from where it is, without a blink).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flash {
    pub id: i64,
    pub at: Instant,
    pub from: f32,
}

impl Flash {
    /// A highlight of `id` now; it picks up `prev`'s opacity when that one is the same row's.
    pub fn start(prev: Option<&Flash>, id: i64, now: Instant, still: bool) -> Flash {
        let from = prev.filter(|f| f.id == id).and_then(|f| f.level(now, still)).unwrap_or(0.0);
        Flash { id, at: now, from }
    }

    /// Its opacity now (0..1); None once it is over.
    pub fn level(&self, now: Instant, still: bool) -> Option<f32> {
        flash_level(self.from, now.saturating_duration_since(self.at), still)
    }
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// The highlight's opacity `t` into it, from `from`: in, hold, out. `still` (reduced motion): on at once, off at once.
pub fn flash_level(from: f32, t: Duration, still: bool) -> Option<f32> {
    let (a, b, c) = (FLASH_IN, FLASH_IN + FLASH_HOLD, FLASH_IN + FLASH_HOLD + FLASH_OUT);
    if still {
        return (t < b).then_some(1.0);
    }
    if t < a {
        Some(from + (1.0 - from) * ease_out(t.as_secs_f32() / a.as_secs_f32()))
    } else if t < b {
        Some(1.0)
    } else if t < c {
        Some(1.0 - ease_out((t - b).as_secs_f32() / FLASH_OUT.as_secs_f32()))
    } else {
        None
    }
}

/// A jump that found its message, while the list settles (the web's `landing`): every frame until JUMP_SETTLE the
/// row is aimed at the middle again (where it is now, not where it was when the jump began), and nothing else moves
/// the list: not the anchor of older pages, nor the list going back to its newest line. A scroll of yours ends it.
#[derive(Clone, Debug, PartialEq)]
pub struct Landing {
    pub id: i64,
    /// The room and thread it is in: another list never aims at it.
    pub key: (String, String),
    pub at: Instant,
}

impl Landing {
    pub fn new(id: i64, key: (String, String), at: Instant) -> Self {
        Landing { id, key, at }
    }

    /// Still settling in this list at `now`.
    pub fn holds(&self, key: &(String, String), now: Instant) -> bool {
        self.key == *key && now.saturating_duration_since(self.at) < JUMP_SETTLE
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

    #[test]
    fn the_highlight_fades_in_holds_and_fades_out() {
        let ms = Duration::from_millis;
        assert_eq!(flash_level(0.0, ms(0), false), Some(0.0));
        let half_in = flash_level(0.0, ms(75), false).unwrap();
        assert!(half_in > 0.5 && half_in < 1.0, "ease-out: past half at half time ({half_in})");
        assert_eq!(flash_level(0.0, ms(150), false), Some(1.0));
        assert_eq!(flash_level(0.0, ms(1600), false), Some(1.0));
        let going = flash_level(0.0, ms(1650 + 300), false).unwrap();
        assert!(going > 0.0 && going < 0.5, "half out: under half ({going})");
        assert_eq!(flash_level(0.0, ms(2250), false), None);
        // reduced motion: on, then off, no fade
        assert_eq!(flash_level(0.0, ms(0), true), Some(1.0));
        assert_eq!(flash_level(0.0, ms(1649), true), Some(1.0));
        assert_eq!(flash_level(0.0, ms(1650), true), None);
    }

    #[test]
    fn a_second_jump_goes_on_from_where_the_highlight_is() {
        let t0 = Instant::now();
        let first = Flash::start(None, 7, t0, false);
        let mid_out = t0 + FLASH_IN + FLASH_HOLD + Duration::from_millis(300);
        let level = first.level(mid_out, false).unwrap();
        let again = Flash::start(Some(&first), 7, mid_out, false);
        assert_eq!(again.from, level);
        assert_eq!(again.level(mid_out, false), Some(level), "no blink");
        assert_eq!(Flash::start(Some(&first), 8, mid_out, false).from, 0.0, "another row starts from nothing");
    }

    #[test]
    fn a_landing_holds_its_own_list_until_it_settles() {
        let key = ("r1".to_string(), "main".to_string());
        let l = Landing::new(7, key.clone(), Instant::now());
        assert!(l.holds(&key, l.at));
        assert!(l.holds(&key, l.at + JUMP_SETTLE - Duration::from_millis(1)));
        assert!(!l.holds(&key, l.at + JUMP_SETTLE), "settled");
        assert!(!l.holds(&("r1".into(), "e1".into()), l.at), "another thread's list never aims at it");
        assert!(!l.holds(&("r2".into(), "main".into()), l.at), "nor another room's");
    }

    #[test]
    fn a_jump_expires() {
        let j = Jump::new(1, None).in_room(Some("r1".into()));
        assert!(!j.expired(j.at + Duration::from_secs(5)));
        assert!(j.expired(j.at + JUMP_TIMEOUT + Duration::from_millis(1)));
    }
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
