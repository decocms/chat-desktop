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
