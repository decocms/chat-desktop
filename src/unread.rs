//! New messages as in WhatsApp (decocms/chat#1498, web/features/chat-viewport/controller.ts, JumpToLatest.svelte,
//! UnreadDivider.svelte; decision `wa-new-messages`, Gimenes df22340d msgs 3639, 3648):
//! - a room or a thread opens at its first unread message, under "N mensagens não lidas", near the top; everything
//!   read (or a read point not known) opens at the newest message, as before. A notification opens the same way.
//! - ↓ over the composer while you are away from the newest message, with the number of messages that came below
//!   since you left it (not yours);
//! - @ over it while a mention of you after the read point is unread: a tap goes to the next one (jump.rs, lit).
//!
//! The read point is the room's (`room_read_point`, decocms/chat#1537: /api/me's `read_id`, or a read here a moment
//! ago) when the room opened, raised per thread by the newest message you saw there earlier in this run. main.rs
//! `messages` draws the line and the buttons.

use crate::i18n::{tr, trf};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Where the "N mensagens não lidas" line lands when a thread opens at it, from the chat's top (controller.ts
/// UNREAD_TOP).
pub const UNREAD_TOP: f32 = 48.0;
/// How far from the newest message the reader is "far", in chat heights: the ↓ shows with no new message
/// (controller.ts FAR_SCREENS).
pub const FAR_SCREENS: f32 = 1.0;
/// Within this of the newest message counts as at the bottom: the ↓ goes and its count starts again (controller.ts).
pub const AT_BOTTOM: f32 = 80.0;
/// How long the list keeps the line where it landed while it settles (jump.rs JUMP_SETTLE, the web's JUMP_SETTLE_MS).
pub const SETTLE: Duration = crate::jump::JUMP_SETTLE;
/// How long the ↓'s glide to the newest message takes (the browser's smooth scroll in surface.ts `end`), CSS `ease`.
pub const GLIDE: Duration = Duration::from_millis(300);
/// A mention counts as seen once its row's top is on screen, this far above the chat's foot (controller.ts
/// passMentions `client - 40`).
pub const SEEN_SLACK: f32 = 40.0;

/// One message of the thread on screen, as these rules read it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub id: i64,
    /// Yours: you wrote it, not your agent (controller.ts `mine`).
    pub mine: bool,
    /// It mentions you (rows.rs mentions_me, the web's mentionsReader).
    pub mention: bool,
}

/// The line: over message `id`, `count` messages from there on are not yours (controller.ts ChatUnread).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub id: i64,
    pub count: usize,
}

/// Your read point in a room, the one source of the line (web shared/state/select.ts `readPoint`, state/index.ts
/// `openedReadPoint`, decocms/chat#1537): /api/me's `read_id` (`server`; None while the account does not know the
/// room), or a read here a moment ago in any of its threads (`reads`, "room/thread" → the newest line read) when that
/// one is further, so the line does not come back over lines you read when /api/me is late. Taken as the room opens,
/// before that open reads anything (`State::open_room`): this open's own read does not hide the line. The room's socket
/// receipt is not a source (it moves as the socket opens and can already hold this open's read). None: not known.
pub fn room_read_point(server: Option<i64>, reads: &HashMap<String, i64>, room: &str) -> Option<i64> {
    let prefix = format!("{room}/");
    let here = reads.iter().filter(|(k, _)| k.starts_with(&prefix)).map(|(_, v)| *v).max();
    match server {
        Some(server) => Some(server.max(here.unwrap_or(0))),
        None => here.filter(|h| *h > 0),
    }
}

/// The read point: the room's when it opened, raised by what you saw of this thread in this run. None: not known.
pub fn read_point(room: Option<i64>, seen: Option<i64>) -> Option<i64> {
    room.map(|r| r.max(seen.unwrap_or(0)))
}

/// The first message after `point` that is not yours (controller.ts firstUnread).
pub fn first_unread(marks: &[Mark], point: Option<i64>) -> Option<i64> {
    let point = point?;
    marks.iter().find(|m| m.id > point && !m.mine).map(|m| m.id)
}

/// The line over `divider`: how many messages from there on are not yours (controller.ts unreadLine).
pub fn line(marks: &[Mark], divider: Option<i64>) -> Option<Line> {
    let id = divider?;
    let at = marks.iter().position(|m| m.id == id)?;
    Some(Line { id, count: marks[at..].iter().filter(|m| !m.mine).count() })
}

/// The ↓'s count: messages after `left_at` (the newest when you left the bottom) that are not yours.
pub fn count_below(marks: &[Mark], left_at: Option<i64>) -> usize {
    left_at.map_or(0, |at| marks.iter().filter(|m| m.id > at && !m.mine).count())
}

/// Whether the ↓ shows: away from the newest message, and new messages came or you are far above it.
pub fn show_below(away: bool, count: usize, far: bool) -> bool {
    away && (count > 0 || far)
}

/// Your unread mentions after `from`, oldest first, less those seen or jumped to.
pub fn mentions(marks: &[Mark], from: Option<i64>, passed: &HashSet<i64>) -> Vec<i64> {
    let Some(from) = from else { return vec![] };
    marks.iter().filter(|m| m.mention && m.id > from && !passed.contains(&m.id)).map(|m| m.id).collect()
}

/// Where the ↓'s glide starts, `top` being the list's offset, `end` its offset at the newest message and `view` its
/// height: from more than two chat heights up, one chat height above the end (the jump first, as WhatsApp; surface.ts
/// `end`).
pub fn glide_from(top: f32, end: f32, view: f32) -> f32 {
    if end - top > view * 2.0 { (end - view).max(top) } else { top }
}

/// The glide's offset `t` (0..1) into it, towards `end` as it is now: a list that grows under it is aimed at its new
/// end, not snapped to (controller.ts `bottom` while `gliding`).
pub fn glide_at(from: f32, end: f32, t: f32) -> f32 {
    from + (end - from) * crate::ds::motion::bezier(crate::ds::motion::EASE, t.clamp(0.0, 1.0))
}

/// The ↓'s glide under way: where it started and when.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    from: f32,
    start: Instant,
}

/// The badge: "99+" past 99 (JumpToLatest.svelte).
pub fn badge(n: usize) -> String {
    if n > 99 { "99+".into() } else { n.to_string() }
}

/// The ↓'s label (its tooltip and accessible name).
pub fn below_label(n: usize) -> String {
    match n {
        0 => tr("Ir para a mensagem mais recente").into(),
        1 => tr("1 mensagem nova. Ir para a mais recente").into(),
        n => trf("{n} mensagens novas. Ir para a mais recente", &[("n", &n.to_string())]),
    }
}

/// The @'s label.
pub fn mention_label(n: usize) -> String {
    if n == 1 { tr("1 menção a você. Ir para ela").into() } else { trf("{n} menções a você. Ir para a próxima", &[("n", &n.to_string())]) }
}

/// The line's words (UnreadDivider.svelte).
pub fn line_label(n: usize) -> String {
    if n == 1 { tr("1 mensagem não lida").into() } else { trf("{n} mensagens não lidas", &[("n", &n.to_string())]) }
}

/// A thread card's pill: "1 nova", "N novas" (web ThreadCards.svelte).
pub fn news_label(n: usize) -> String {
    if n == 1 { tr("1 nova").into() } else { trf("{n} novas", &[("n", &n.to_string())]) }
}

/// The list's new-message state, per conversation view (the open room's, the home item's: main.rs RoomCtx).
#[derive(Default)]
pub struct State {
    /// The room's read point from /api/me when it opened (room id, read_id), read before this open marks it read.
    pub room_read: Option<(String, Option<i64>)>,
    /// Per (room, thread), the newest message on screen when you left it in this run.
    seen: HashMap<(String, String), i64>,
    /// The thread on screen and its newest message.
    key: Option<(String, String)>,
    newest: i64,
    /// The first unread message when the thread opened: the line goes over it while the thread stays open.
    pub divider: Option<i64>,
    /// The thread opened and its live copy has not come yet: the line may still be found.
    opening: bool,
    /// The thread opens at its line and the line has not been put on screen yet.
    pub to_divider: bool,
    /// The line was put on screen then: the list keeps it there while it settles.
    pub landed: Option<Instant>,
    /// The newest message when you left the bottom: the ↓ counts the ones after it.
    pub left_at: Option<i64>,
    /// More than FAR_SCREENS chat heights above the newest message.
    pub far: bool,
    /// The @: mentions after this point, less `passed`.
    from: Option<i64>,
    pub passed: HashSet<i64>,
    /// The newest message when the window went to the background (unfocused, minimized): what comes after it gets the
    /// line when you come back (controller.ts `hiddenAt`, `visibility`). `back`: you came back, the line is looked for.
    hidden_at: Option<i64>,
    back: Option<i64>,
    /// The ↓'s glide to the newest message (controller.ts `glide`).
    glide: Option<Glide>,
    /// The list last frame: its offset, its offset at the newest message, its height.
    top: f32,
    end: f32,
    view: f32,
}

impl State {
    /// The room opens: its read point now, before the open reads it.
    pub fn open_room(&mut self, room: &str, read: Option<i64>) {
        self.room_read = Some((room.to_string(), read));
    }

    /// Once a frame, before the list draws: a thread that just opened starts over (and what you saw of the one you
    /// left is kept); while it is opening, its line is looked for. `live`: the room's live copy is here (the last
    /// chance to find the line); `jumping`: a jump owns the list (it doesn't land on the line).
    pub fn frame(&mut self, room: &str, thread: &str, marks: &[Mark], live: bool, jumping: bool) {
        let key = (room.to_string(), thread.to_string());
        if self.key.as_ref() != Some(&key) {
            if let Some(old) = self.key.take() {
                let s = self.seen.entry(old).or_default();
                *s = (*s).max(self.newest);
            }
            self.key = Some(key.clone());
            self.newest = 0;
            self.divider = None;
            self.opening = true;
            self.to_divider = false;
            self.landed = None;
            self.left_at = None;
            self.far = false;
            self.from = None;
            self.passed.clear();
            (self.hidden_at, self.back, self.glide) = (None, None, None);
        }
        self.newest = marks.iter().map(|m| m.id).max().unwrap_or(self.newest);
        // not once a jump or your scroll took you away from the newest message (controller.ts `pinned`)
        if self.opening && self.divider.is_none() && !marks.is_empty() && !jumping && self.left_at.is_none() {
            let read = self.room_read.as_ref().filter(|(r, _)| r == room).and_then(|(_, read)| *read);
            let point = read_point(read, self.seen.get(&key).copied());
            self.divider = first_unread(marks, point);
            self.to_divider = self.divider.is_some();
            self.from = Some(point.unwrap_or(self.newest));
        }
        if live || self.divider.is_some() {
            self.opening = false;
        }
        if jumping {
            self.to_divider = false;
        }
        // back from the background: the first message that came meanwhile (not yours) gets the line, where the list is
        // (no scroll to it; controller.ts `visibility` renders "stay"); a line already there stays
        if let Some(since) = self.back.take()
            && self.divider.is_none()
        {
            self.divider = first_unread(marks, Some(since));
        }
    }

    /// A thread card's "N novas" (web controller.ts `unreadIn`, decocms/chat#1615): the number the "N mensagens não
    /// lidas" line of `thread` would show if it opened now: its messages (`marks`) after the read point that line uses
    /// (the room's as it opened, raised by what you saw of the thread in this run), not yours. 0 when the room does not
    /// say the thread has news for you (`listed`: the live room's `unread`), the read point is not known, or the thread
    /// is the one on screen.
    pub fn unread_in(&self, room: &str, thread: &str, marks: &[Mark], listed: bool) -> usize {
        let key = (room.to_string(), thread.to_string());
        if !listed || self.key.as_ref() == Some(&key) {
            return 0;
        }
        let Some(read) = self.room_read.as_ref().filter(|(r, _)| r == room).and_then(|(_, read)| *read) else { return 0 };
        let point = read_point(Some(read), self.seen.get(&key).copied()).unwrap_or(read);
        marks.iter().filter(|m| m.id > point && !m.mine).count()
    }

    /// What the thread on screen has read: its newest line, or up to where the window went to the background (what
    /// came after is still unread). ("room/thread", id), for `room_read_point`'s reads.
    pub fn read(&self) -> Option<(String, i64)> {
        let (room, thread) = self.key.as_ref()?;
        Some((format!("{room}/{thread}"), self.hidden_at.unwrap_or(self.newest))).filter(|(_, id)| *id > 0)
    }

    /// The window went to the background (`false`) or came back (`true`): web `visibility`, the tab hidden or shown.
    pub fn visibility(&mut self, visible: bool) {
        if self.key.is_none() {
            return;
        }
        if !visible {
            self.hidden_at = Some(self.newest).filter(|n| *n > 0);
            return;
        }
        self.back = self.hidden_at.take();
    }

    /// The list after this frame: its offset, its offset at the newest message, its height.
    pub fn measure(&mut self, top: f32, end: f32, view: f32) {
        (self.top, self.end, self.view) = (top, end.max(0.0), view);
    }

    /// ↓ with motion: the list glides to the newest message (from far up, after a jump to one chat height above it),
    /// and follows it again.
    pub fn glide(&mut self, now: Instant) {
        self.latest();
        self.glide = Some(Glide { from: glide_from(self.top, self.end, self.view), start: now });
    }

    /// The glide's offset for this frame, and whether it is the last one (the list is then at its newest message and
    /// sticks there). None: no glide.
    pub fn glide_step(&mut self, now: Instant) -> Option<(f32, bool)> {
        let g = self.glide?;
        let t = now.saturating_duration_since(g.start).as_secs_f32() / GLIDE.as_secs_f32();
        if t >= 1.0 {
            self.glide = None;
        }
        Some((glide_at(g.from, self.end, t), t >= 1.0))
    }

    /// A scroll of yours, a jump or another way to the end takes over from the glide.
    pub fn stop_glide(&mut self) {
        self.glide = None;
    }

    pub fn gliding(&self) -> bool {
        self.glide.is_some()
    }

    /// Where the list is after this frame: `gap` px above its newest line, `view` px tall, `by_you`: your scroll. Only
    /// your scroll (or `unpin`: a jump, the line landing) leaves the bottom; anything that reaches it comes back.
    pub fn scrolled(&mut self, gap: f32, view: f32, by_you: bool) {
        if by_you {
            // your own scroll: the list doesn't land on the line any more
            self.to_divider = false;
            self.landed = None;
        }
        if gap <= AT_BOTTOM {
            self.left_at = None;
            self.far = false;
            return;
        }
        if by_you {
            self.unpin();
        }
        self.far = self.left_at.is_some() && gap > view * FAR_SCREENS;
    }

    /// Away from the newest message: the ↓ counts what comes after the newest now.
    pub fn unpin(&mut self) {
        if self.left_at.is_none() {
            self.left_at = Some(self.newest);
        }
    }

    /// The ↓ shows (and its count).
    pub fn below(&self, marks: &[Mark]) -> (bool, usize) {
        let n = count_below(marks, self.left_at);
        (show_below(self.left_at.is_some(), n, self.far), n)
    }

    /// The line is settling where it landed.
    pub fn settling(&self, now: Instant) -> bool {
        self.landed.is_some_and(|t| now.saturating_duration_since(t) < SETTLE)
    }

    /// ↓, or a message of yours sent: to the newest, and the list follows again.
    pub fn latest(&mut self) {
        self.to_divider = false;
        self.landed = None;
        self.left_at = None;
        self.far = false;
    }

    /// The @'s unread mentions, oldest first.
    pub fn mentions(&self, marks: &[Mark]) -> Vec<i64> {
        mentions(marks, self.from, &self.passed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(id: i64, mine: bool) -> Mark {
        Mark { id, mine, mention: false }
    }

    #[test]
    fn one_read_point_per_room_a_read_a_moment_ago_counts() {
        let room = "aaaaaaaaaaaa";
        let mut reads = HashMap::new();
        assert_eq!(room_read_point(Some(10), &reads, room), Some(10), "nothing read here: the server's");
        // you read a thread of the room up to 14 and left; /api/me still says 10: back, the line goes after 14
        reads.insert(format!("{room}/tA1"), 14);
        assert_eq!(room_read_point(Some(10), &reads, room), Some(14));
        assert_eq!(room_read_point(Some(20), &reads, room), Some(20), "/api/me caught up and went further");
        assert_eq!(room_read_point(Some(4), &reads, "bbbbbbbbbbbb"), Some(4), "only the room that was read");
    }

    #[test]
    fn the_read_point_as_the_room_opened_this_opens_read_does_not_hide_the_line() {
        let room = "aaaaaaaaaaaa";
        let mut reads = HashMap::from([(format!("{room}/main"), 14)]);
        let mut s = State::default();
        s.open_room(room, room_read_point(Some(10), &reads, room));
        reads.insert(format!("{room}/main"), 20); // this open reads the room
        s.frame(room, "main", &[m(12, false), m(16, false), m(20, false)], true, false);
        assert_eq!(s.divider, Some(16));
        assert_eq!(s.read(), Some((format!("{room}/main"), 20)));
        assert_eq!(room_read_point(Some(10), &reads, room), Some(20));
    }

    #[test]
    fn a_thread_cards_news_is_its_lines_count_and_goes_once_read() {
        // decocms/chat#1615: "N novas" on the card is the "N mensagens não lidas" the thread opens at
        let room = "aaaaaaaaaaaa";
        let thread = [m(8, false), m(11, false), m(12, true), m(13, false), m(14, false)];
        let mut s = State::default();
        s.open_room(room, Some(10));
        s.frame(room, "main", &[m(9, false)], true, false);
        assert_eq!(s.unread_in(room, "tA1", &thread, true), 3, "11, 13, 14: not 8 (read) nor 12 (yours)");
        assert_eq!(s.unread_in(room, "tA1", &thread, false), 0, "the room does not list it as unread");
        assert_eq!(s.unread_in("bbbbbbbbbbbb", "tA1", &thread, true), 0, "another room's read point is not known");
        // the card opens the thread: its line says the same number
        s.frame(room, "tA1", &thread, true, false);
        assert_eq!(line(&thread, s.divider).map(|l| l.count), Some(3));
        assert_eq!(s.unread_in(room, "tA1", &thread, true), 0, "the thread on screen has no card");
        // back in main: read, no pill (even before the room stops listing it)
        s.frame(room, "main", &[m(9, false)], true, false);
        assert_eq!(s.unread_in(room, "tA1", &thread, true), 0);
        // a new line there after you read it: 1 nova
        let more = [m(8, false), m(11, false), m(12, true), m(13, false), m(14, false), m(15, false)];
        assert_eq!(s.unread_in(room, "tA1", &more, true), 1);
        // a room whose read point is not known shows none
        let mut fresh = State::default();
        fresh.open_room(room, None);
        assert_eq!(fresh.unread_in(room, "tA1", &thread, true), 0);
    }

    #[test]
    fn a_room_opened_before_api_me_came() {
        let room = "aaaaaaaaaaaa";
        assert_eq!(room_read_point(None, &HashMap::new(), room), None);
        assert_eq!(room_read_point(None, &HashMap::from([(format!("{room}/main"), 14)]), room), Some(14));
    }

    #[test]
    fn read_point_is_the_rooms_raised_by_what_you_saw() {
        assert_eq!(read_point(None, Some(9)), None);
        assert_eq!(read_point(Some(5), None), Some(5));
        assert_eq!(read_point(Some(5), Some(9)), Some(9));
        assert_eq!(read_point(Some(12), Some(9)), Some(12));
    }

    #[test]
    fn the_line_goes_over_the_first_unread_that_is_not_yours() {
        let marks = [m(1, false), m(2, false), m(3, true), m(4, false), m(5, true), m(6, false)];
        assert_eq!(first_unread(&marks, Some(2)), Some(4));
        assert_eq!(line(&marks, Some(4)), Some(Line { id: 4, count: 2 }));
        assert_eq!(first_unread(&marks, Some(6)), None, "everything read: opens at the newest");
        assert_eq!(first_unread(&marks, None), None, "no read point: opens at the newest");
        assert_eq!(line(&marks, None), None);
        assert_eq!(line(&marks, Some(99)), None);
    }

    #[test]
    fn below_counts_what_came_since_you_left_less_yours() {
        let marks = [m(1, false), m(2, false), m(3, true), m(4, false)];
        assert_eq!(count_below(&marks, Some(1)), 2);
        assert_eq!(count_below(&marks, None), 0);
        assert!(!show_below(false, 3, true), "at the bottom: never");
        assert!(show_below(true, 1, false));
        assert!(show_below(true, 0, true));
        assert!(!show_below(true, 0, false));
        assert_eq!(badge(7), "7");
        assert_eq!(badge(100), "99+");
    }

    #[test]
    fn mentions_after_the_read_point_less_the_passed() {
        let mut marks = vec![m(1, false), m(2, false), m(3, false), m(4, false)];
        marks[0].mention = true;
        marks[2].mention = true;
        marks[3].mention = true;
        let mut passed = HashSet::new();
        assert_eq!(mentions(&marks, Some(1), &passed), vec![3, 4]);
        passed.insert(3);
        assert_eq!(mentions(&marks, Some(1), &passed), vec![4]);
        assert!(mentions(&marks, None, &passed).is_empty());
    }

    #[test]
    fn a_thread_opens_at_its_line_and_keeps_it() {
        let mut s = State::default();
        s.open_room("r", Some(2));
        let marks = [m(1, false), m(2, false), m(3, false), m(4, false)];
        s.frame("r", "main", &marks, true, false);
        assert_eq!((s.divider, s.to_divider), (Some(3), true));
        // new lines don't move it
        let more = [m(1, false), m(2, false), m(3, false), m(4, false), m(5, false)];
        s.frame("r", "main", &more, true, false);
        assert_eq!(s.divider, Some(3));
        // a thread you leave and open again starts after what you saw there
        s.frame("r", "t1", &[m(10, false)], true, false);
        s.frame("r", "main", &more, true, false);
        assert_eq!(s.divider, None, "seen up to 5 in this run");
    }

    #[test]
    fn a_cached_copy_without_the_unread_waits_for_the_live_one() {
        let mut s = State::default();
        s.open_room("r", Some(4));
        s.frame("r", "main", &[m(3, false), m(4, false)], false, false);
        assert_eq!(s.divider, None);
        s.frame("r", "main", &[m(3, false), m(4, false), m(5, false)], true, false);
        assert_eq!(s.divider, Some(5));
    }

    #[test]
    fn no_read_point_or_a_jump_opens_without_a_line() {
        let marks = [m(1, false), m(2, false)];
        let mut s = State::default();
        s.frame("r", "main", &marks, true, false);
        assert_eq!(s.divider, None);
        let mut j = State::default();
        j.open_room("r", Some(1));
        j.frame("r", "main", &marks, true, true);
        assert!(!j.to_divider);
        // a jump took the list away while the live copy was on its way: no line lands later
        let mut k = State::default();
        k.open_room("r", Some(2));
        k.frame("r", "main", &marks, false, false);
        k.unpin();
        k.frame("r", "main", &[m(1, false), m(2, false), m(3, false)], true, false);
        assert_eq!(k.divider, None);
    }

    #[test]
    fn the_glide_jumps_first_from_far_up_and_aims_at_the_new_end() {
        // within two chat heights: from where you are
        assert_eq!(glide_from(1000.0, 2000.0, 600.0), 1000.0);
        // further up: one chat height above the end first
        assert_eq!(glide_from(0.0, 2000.0, 600.0), 1400.0);
        assert_eq!(glide_at(1400.0, 2000.0, 0.0), 1400.0);
        assert_eq!(glide_at(1400.0, 2000.0, 1.0), 2000.0);
        let mid = glide_at(1400.0, 2000.0, 0.5);
        assert!(mid > 1400.0 && mid < 2000.0, "it passes between: {mid}");
        // the list grew under it: the end it aims at is the new one
        assert_eq!(glide_at(1400.0, 2300.0, 1.0), 2300.0);
        let mut s = State::default();
        s.frame("r", "main", &[m(1, false)], true, false);
        s.measure(0.0, 2000.0, 600.0);
        s.unpin();
        let t0 = Instant::now();
        s.glide(t0);
        assert_eq!(s.left_at, None, "it follows the newest again");
        assert_eq!(s.glide_step(t0), Some((1400.0, false)));
        s.measure(1500.0, 2300.0, 600.0);
        assert_eq!(s.glide_step(t0 + GLIDE), Some((2300.0, true)));
        assert!(!s.gliding());
        assert_eq!(s.glide_step(t0 + GLIDE), None);
    }

    #[test]
    fn what_came_in_the_background_gets_the_line() {
        let mut s = State::default();
        s.frame("r", "main", &[m(1, false), m(2, false)], true, false);
        assert_eq!(s.divider, None);
        s.visibility(false);
        // nothing came: no line
        s.visibility(true);
        s.frame("r", "main", &[m(1, false), m(2, false)], true, false);
        assert_eq!(s.divider, None);
        s.visibility(false);
        // yours doesn't count; the first one not yours does
        let marks = [m(1, false), m(2, false), m(3, true), m(4, false), m(5, false)];
        s.frame("r", "main", &marks, true, false);
        assert_eq!(s.divider, None, "not while in the background");
        s.visibility(true);
        s.frame("r", "main", &marks, true, false);
        assert_eq!((s.divider, s.to_divider), (Some(4), false), "the line, where the list is");
        assert_eq!(line(&marks, s.divider), Some(Line { id: 4, count: 2 }));
        // a line already there stays
        s.visibility(false);
        let more = [m(1, false), m(2, false), m(3, true), m(4, false), m(5, false), m(6, false)];
        s.visibility(true);
        s.frame("r", "main", &more, true, false);
        assert_eq!(s.divider, Some(4));
    }

    #[test]
    fn leaving_the_bottom_keeps_the_newest_then_and_coming_back_resets() {
        let mut s = State::default();
        s.frame("r", "main", &[m(1, false), m(2, false)], true, false);
        s.scrolled(200.0, 600.0, true);
        assert_eq!((s.left_at, s.far), (Some(2), false));
        s.scrolled(700.0, 600.0, true);
        assert!(s.far);
        s.scrolled(40.0, 600.0, false);
        assert_eq!((s.left_at, s.far), (None, false));
    }
}
