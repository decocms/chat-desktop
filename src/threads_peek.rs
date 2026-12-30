//! The room sidebar's peek (web decocms/chat#1632 + #1645, Pamela's mock "J evoluída", deco.chat thread 1cc52090).
//! With a room's threads box closed (its ◧, ⌘\; the Inbox's has no peek), the pointer resting `IN` on ◧, on the room's name in the top bar or
//! on the chat's left `EDGE` shows the sidebar over the chat (no push), under the top bar. Leaving both closes it after
//! `GRACE`. A click on ◧ (or ⌘\) pins it open again; picking a thread or Esc closes it. Nothing on ◧ says what is new
//! while it is closed (Pamela, m6849): the peek is the way to look.

use std::time::{Duration, Instant};

/// How long the pointer rests on a trigger before the sidebar shows (web ~150 ms).
pub const IN: Duration = Duration::from_millis(150);
/// How long it stays after the pointer leaves it (web ~300 ms of grace).
pub const GRACE: Duration = Duration::from_millis(300);
/// The chat's left strip that opens it too (web: the chat's left 8 px).
pub const EDGE: f32 = 8.0;

/// The peek's state: shut, waiting `IN` on a trigger, or open (and maybe in its grace).
#[derive(Default)]
pub struct Peek {
    open: bool,
    /// When the pointer came onto a trigger, while shut.
    since: Option<Instant>,
    /// When the pointer left the trigger and the peek, while open.
    left: Option<Instant>,
    /// The place (room, thread) the peek opened on.
    at: Option<(Option<String>, String)>,
}

impl Peek {
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// One frame. `trigger`: the pointer is on ◧, the room's name or the chat's edge; `inside`: on the open peek (or on
    /// something it opened, as the agents' popover). The time until something changes when a timer runs (repaint then).
    pub fn tick(&mut self, now: Instant, trigger: bool, inside: bool) -> Option<Duration> {
        if !self.open {
            if !trigger {
                self.since = None;
                return None;
            }
            let waited = now.saturating_duration_since(*self.since.get_or_insert(now));
            if waited >= IN {
                self.open = true;
                self.since = None;
                self.left = None;
                return None;
            }
            return Some(IN - waited);
        }
        if trigger || inside {
            self.left = None;
            return None;
        }
        let gone = now.saturating_duration_since(*self.left.get_or_insert(now));
        if gone >= GRACE {
            self.close();
            return None;
        }
        Some(GRACE - gone)
    }

    /// Where you are now: a place other than the one it opened on (a thread picked in it) closes it.
    pub fn follow(&mut self, room: Option<&str>, thread: &str) {
        let here = (room.map(str::to_string), thread.to_string());
        if !self.open {
            self.at = None;
        } else if self.at.is_none() {
            self.at = Some(here);
        } else if self.at.as_ref() != Some(&here) {
            self.close();
        }
    }

    pub fn close(&mut self) {
        *self = Peek::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn it_opens_after_the_pointer_rests_on_a_trigger() {
        let t = Instant::now();
        let mut p = Peek::default();
        assert_eq!(p.tick(t, true, false), Some(IN));
        assert_eq!(p.tick(t + ms(100), true, false), Some(ms(50)));
        assert!(!p.is_open());
        p.tick(t + ms(150), true, false);
        assert!(p.is_open());
    }

    #[test]
    fn passing_over_a_trigger_does_not_open_it() {
        let t = Instant::now();
        let mut p = Peek::default();
        p.tick(t, true, false);
        p.tick(t + ms(100), false, false);
        // back on it: the wait starts again
        p.tick(t + ms(120), true, false);
        p.tick(t + ms(200), true, false);
        assert!(!p.is_open());
        p.tick(t + ms(270), true, false);
        assert!(p.is_open());
    }

    #[test]
    fn it_stays_while_the_pointer_is_on_it_and_closes_after_the_grace() {
        let t = Instant::now();
        let mut p = Peek::default();
        p.tick(t, true, false);
        p.tick(t + ms(150), true, false);
        // from ◧ down into the sidebar
        assert_eq!(p.tick(t + ms(400), false, true), None);
        // out of it: the grace
        assert_eq!(p.tick(t + ms(500), false, false), Some(GRACE));
        assert_eq!(p.tick(t + ms(700), false, false), Some(ms(100)));
        assert!(p.is_open());
        // back in before it ends: it stays, and a new grace starts on the next way out
        p.tick(t + ms(750), false, true);
        p.tick(t + ms(800), false, false);
        p.tick(t + ms(1000), false, false);
        assert!(p.is_open());
        p.tick(t + ms(1100), false, false);
        assert!(!p.is_open());
    }

    #[test]
    fn picking_a_thread_in_it_closes_it() {
        let t = Instant::now();
        let mut p = Peek::default();
        p.tick(t, true, false);
        p.tick(t + ms(150), true, false);
        p.follow(Some("r1"), "main");
        p.tick(t + ms(200), false, true);
        p.follow(Some("r1"), "main");
        assert!(p.is_open());
        p.follow(Some("r1"), "e7");
        assert!(!p.is_open());
        // shut, it waits for the pointer again
        assert_eq!(p.tick(t + ms(300), false, true), None);
        assert!(!p.is_open());
    }
}
