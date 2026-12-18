//! Who types in the open room's thread, and your own typing (decocms/chat#1061): the line over the composer ("Ana está
//! digitando…") and the `typing.start` / `typing.end` room commands the composer sends. A port of the web's
//! root-room/typers.ts (the others) and composer/typing.ts (yours), with the same times. The room passes the commands
//! on as `/realtime` live events `typingStart` / `typingEnd {by, thread}` and never stores them.
//!
//! Times are milliseconds on one clock the caller picks (`now_ms`), so the tests drive them.

use std::collections::HashMap;

/// A typingStart counts this long. The sender sends it again every REFRESH_MS while it types, so a lost typingEnd
/// leaves nobody "typing" for more than this.
pub const TTL_MS: u64 = 5000;
/// After a person's typingEnd or new message, a typingStart of theirs in that thread that comes this soon is dropped
/// (a start sent before the send can arrive after it). The sender waits this long after its typing.end.
pub const QUIET_MS: u64 = 1500;
/// While you type, typing.start goes again at most this often: before the others' TTL_MS ends.
pub const REFRESH_MS: u64 = 3000;

/// Milliseconds since the Unix epoch: the clock the app uses for both halves.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// One person who types or just stopped: the thread, until when it shows (0: stopped) and until when a late start of
/// that thread is dropped.
#[derive(Clone, Debug, PartialEq)]
struct Typer {
    thread: String,
    until: u64,
    quiet: u64,
}

/// Who types in one room (email → their thread and times). The app keeps one for the open room.
#[derive(Default, Debug)]
pub struct Typers {
    room: String,
    by: HashMap<String, Typer>,
}

/// What came in: a typingStart or typingEnd, or a new message a person (not their agent) wrote.
pub enum Event<'a> {
    Start { by: &'a str, thread: &'a str },
    End { by: &'a str, thread: &'a str },
    Message { by: &'a str, thread: &'a str },
}

impl Typers {
    /// The room these are for; another room starts empty (a typer of the last room never shows here).
    pub fn room(&mut self, room: &str) {
        if self.room != room {
            self.room = room.to_string();
            self.by.clear();
        }
    }

    /// One event of `room` at `now` (web typersAfter). Events of another room are ignored. True when who shows changed.
    pub fn apply(&mut self, room: &str, e: Event, now: u64) -> bool {
        if room != self.room {
            return false;
        }
        let before = self.shown(now);
        self.prune(now);
        let (by, thread) = match e {
            Event::Start { by, thread } => {
                // a late start of the thread that stopped (a start in another thread is a switch: it shows)
                if self.by.get(by).is_some_and(|t| t.quiet > now && t.thread == thread) {
                    return false;
                }
                self.by.insert(by.to_string(), Typer { thread: thread.to_string(), until: now + TTL_MS, quiet: 0 });
                return self.shown(now) != before;
            }
            Event::End { by, thread } => {
                // another window of that person stopped in another thread: this one still types
                if self.by.get(by).is_some_and(|t| t.until > now && t.thread != thread) {
                    return false;
                }
                (by, thread)
            }
            Event::Message { by, thread } => {
                // only a typer who still shows: after their typingEnd the message renews no quiet time
                if !self.by.get(by).is_some_and(|t| t.until > now && t.thread == thread) {
                    return false;
                }
                (by, thread)
            }
        };
        self.by.insert(by.to_string(), Typer { thread: thread.to_string(), until: 0, quiet: now + QUIET_MS });
        self.shown(now) != before
    }

    fn prune(&mut self, now: u64) {
        self.by.retain(|_, t| t.until > now || t.quiet > now);
    }

    /// Who types now (email, thread), sorted by email so the line keeps its order.
    fn shown(&self, now: u64) -> Vec<(String, String)> {
        let mut v: Vec<_> = self.by.iter().filter(|(_, t)| t.until > now).map(|(e, t)| (e.clone(), t.thread.clone())).collect();
        v.sort();
        v
    }

    /// The people who type in `thread` now, without you (web typingIn).
    pub fn typing_in(&self, thread: &str, me: &str, now: u64) -> Vec<String> {
        self.shown(now).into_iter().filter(|(e, t)| t == thread && !e.eq_ignore_ascii_case(me)).map(|(e, _)| e).collect()
    }

    /// When the next one shown stops by itself (to draw again then), if anyone shows.
    pub fn next_change(&self, now: u64) -> Option<u64> {
        self.by.values().map(|t| t.until).filter(|u| *u > now).min()
    }
}

/// "Ana está digitando…": one or two names, else a line without a count (web typingLine). Empty with nobody.
pub fn line(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [a] => crate::i18n::trf("{name} está digitando…", &[("name", a)]),
        [a, b] => crate::i18n::trf("{a} e {b} estão digitando…", &[("a", a), ("b", b)]),
        _ => crate::i18n::tr("Várias pessoas estão digitando…").to_string(),
    }
}

/// Your typing in one composer (web createTypingSender): `edit` on each change of the text, `stop` on a send, a blur,
/// a thread switch or when the composer goes. Each returns the room command to send now, if any (`typing.start` /
/// `typing.end` with the thread).
#[derive(Default, Debug)]
pub struct Sender {
    /// The thread the last start was for, and when (0: none live).
    thread: String,
    last: u64,
    /// When the last typing.end went: a start waits QUIET_MS after it.
    ended: u64,
}

impl Sender {
    /// The text in `thread`'s composer is now `text`.
    pub fn edit(&mut self, thread: &str, text: &str, now: u64) -> Option<serde_json::Value> {
        if text.trim().is_empty() {
            return self.stop(now);
        }
        if self.last > 0 && self.thread != thread {
            // a switch with no stop first: the old thread ends, the new one starts at the next edit
            return self.stop(now);
        }
        if self.last > 0 && now.saturating_sub(self.last) < REFRESH_MS {
            return None;
        }
        // the others drop a start this soon after the end (the web schedules it; the next edit sends it here)
        if self.ended > 0 && now < self.ended + QUIET_MS {
            return None;
        }
        (self.thread, self.last) = (thread.to_string(), now);
        Some(serde_json::json!({"t": "typing.start", "thread": thread}))
    }

    /// Typing stopped (a send, an empty text, a blur, another thread): typing.end when a start is still live.
    pub fn stop(&mut self, now: u64) -> Option<serde_json::Value> {
        // nothing went in the last TTL_MS: the others forgot it already
        let live = self.last > 0 && now.saturating_sub(self.last) < TTL_MS;
        self.last = 0;
        if !live {
            return None;
        }
        self.ended = now;
        Some(serde_json::json!({"t": "typing.end", "thread": self.thread}))
    }
}
