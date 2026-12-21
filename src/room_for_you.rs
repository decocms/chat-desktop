//! The room's "Pra você" follows the server, as the web's (room-shell/RoomScene.svelte `scopedForYou` with
//! application/inbox.ts `createApplicationInbox(services, undefined, roomId)`): `GET /api/inbox/threads?limit=&room=`
//! (decocms/chat src/forYou.ts) says which of the room's threads are for you. While the server has not projected every
//! thread you follow there (`scope_complete` false), before its first answer and when it fails, the room's own copy
//! draws a bounded preview (room-sidebar/inbox.ts `scopedForYouPreview`). A row is in Pra você when it is open, not
//! dismissed, and the server lists it, it waits on you, or it is in that preview (inbox.ts `scopedForYou`).
//!
//! The list reads again `AGAIN` after what waits on you in the room changes (/api/me waits, inbox.ts `signature`),
//! after a "Não tenho interesse" the room took, and when the preview shows a thread the server did not list yet
//! (InboxList `replicaChanged`). The list's foot first grows the preview by a page, then asks the server's next page
//! (InboxList `nextPage`). Pure state, no egui: main.rs draws it and sends the reads it hands back (`Read`).

use crate::inbox::{INBOX_PAGE, ThreadsPage};
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// web application/inbox.ts `THREADS_AGAIN_MS`.
pub const AGAIN: Duration = Duration::from_millis(2000);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Loading,
    Ready,
    Error,
}

/// A read to send: `GET /api/inbox/threads?limit=<limit>&room=<room>[&cursor=<cursor>]`. Its answer comes back to
/// `landed` with the same `ticket`, so an answer for a room or a read no longer on screen is dropped.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    pub room: String,
    pub limit: usize,
    pub cursor: Option<String>,
    pub ticket: u64,
}

/// One room's server scope of Pra você (web ScopedForYou + the room binding of application/inbox.ts).
#[derive(Debug, Default)]
pub struct Scope {
    room: String,
    /// The server's thread ids for you in this room (every page read).
    pub ids: HashSet<String>,
    next: Option<String>,
    /// The server has projected every thread you follow here (`scope_complete`).
    pub complete: bool,
    pub phase: Phase,
    /// A next page is on its way (web `paging`).
    pub paging: bool,
    /// The pages of the room's own copy the foot added to the preview (web InboxList `localPages`).
    pub local_pages: usize,
    /// The first page is read again at this time (web `refreshSoon`).
    again: Option<Instant>,
    /// This room's waits as last seen (web `lastWaits`).
    waits: Option<String>,
    /// The preview's threads the server did not list, as last seen (web InboxList `missingPreview`).
    missing: String,
    /// The current first read; a next page carries it too (web `revision`).
    ticket: u64,
}

impl Scope {
    /// The room on screen: another room starts from nothing (and reads at once). Returns the first read when due.
    pub fn open(&mut self, room: &str) -> Option<Read> {
        if self.room != room {
            let ticket = self.ticket;
            *self = Scope { room: room.to_string(), ticket, ..Default::default() };
        }
        (self.phase == Phase::Idle).then(|| self.refresh()).flatten()
    }

    /// The first page again, as long as what is read already (web `refresh`: min(50, max(INBOX_PAGE, shown))).
    pub fn refresh(&mut self) -> Option<Read> {
        if self.room.is_empty() {
            return None;
        }
        self.again = None;
        self.ticket += 1;
        self.phase = Phase::Loading;
        self.paging = false;
        Some(Read { room: self.room.clone(), limit: self.ids.len().clamp(INBOX_PAGE, 50), cursor: None, ticket: self.ticket })
    }

    /// Read again in `AGAIN` (once per burst: a later call moves it).
    pub fn refresh_soon(&mut self, now: Instant) {
        if !self.room.is_empty() {
            self.again = Some(now + AGAIN);
        }
    }

    /// Each frame: the read `refresh_soon` asked for, once its time came; else how long until it.
    pub fn tick(&mut self, now: Instant) -> (Option<Read>, Option<Duration>) {
        match self.again {
            Some(t) if now >= t => (self.refresh(), None),
            Some(t) => (None, Some(t - now)),
            None => (None, None),
        }
    }

    /// This room's waits (`waits_signature`), each frame: a change reads the list again soon (web `stopPersonal`).
    pub fn waits(&mut self, signature: String, now: Instant) {
        let before = self.waits.replace(signature);
        if before.is_some() && before != self.waits && self.phase != Phase::Idle {
            self.refresh_soon(now);
        }
    }

    /// The preview's threads the server did not list (web InboxList's `replicaChanged` effect): a new set reads the
    /// list again soon, once the first read is in.
    pub fn preview_changed(&mut self, preview: &HashSet<String>, now: Instant) {
        let mut missing: Vec<&str> = preview.iter().filter(|id| !self.ids.contains(*id)).map(String::as_str).collect();
        missing.sort_unstable();
        let missing = missing.join(",");
        if !missing.is_empty() && missing != self.missing && self.phase == Phase::Ready {
            self.refresh_soon(now);
        }
        self.missing = missing;
    }

    /// A "Não tenho interesse" in `room` answered: taken, the list reads again soon (web `dismiss` → refresh).
    pub fn dismissed(&mut self, room: &str, ok: bool, now: Instant) {
        if ok && room == self.room {
            self.refresh_soon(now);
        }
    }

    /// While true, the room's landing chip waits (web `scopeLoading`: no answer yet and nothing for you to draw).
    pub fn loading(&self) -> bool {
        self.phase == Phase::Idle || (self.phase == Phase::Loading && self.ids.is_empty())
    }

    /// The first read failed (web ScopedForYou `retry` is set: phase "error"): the list says so when nothing shows,
    /// its foot offers "Tentar de novo" (`refresh`) and the landing chip waits (InboxList).
    pub fn failed(&self) -> bool {
        self.phase == Phase::Error
    }

    /// The server has a next page.
    pub fn has_next(&self) -> bool {
        self.next.is_some()
    }

    /// The list's foot came into view (web InboxList `nextPage`): first a page more of the room's own copy, then the
    /// server's next page.
    pub fn foot(&mut self, local_more: bool) -> Option<Read> {
        if self.paging {
            return None;
        }
        if local_more {
            self.local_pages += 1;
            return None;
        }
        let cursor = self.next.clone().filter(|_| self.phase == Phase::Ready)?;
        self.paging = true;
        Some(Read { room: self.room.clone(), limit: INBOX_PAGE, cursor: Some(cursor), ticket: self.ticket })
    }

    /// A read's answer (web `refresh` / `loadMore`): a first page replaces what was read, a next one adds to it. An
    /// answer for another room or an older read is dropped; a failed first read leaves the preview to draw the list.
    pub fn landed(&mut self, read: &Read, page: Result<ThreadsPage, String>) {
        if read.room != self.room || read.ticket != self.ticket {
            return;
        }
        let first = read.cursor.is_none();
        let page = match page {
            Ok(page) => page,
            Err(_) => {
                if first {
                    self.phase = Phase::Error;
                }
                self.paging = false;
                return;
            }
        };
        // a server that does not know `room=` answers every room: its rows never make a complete scope
        let matches = page.threads.iter().all(|t| t.book_id == self.room);
        let ids = page.threads.into_iter().filter(|t| t.book_id == self.room).map(|t| t.thread);
        if first {
            self.ids = ids.collect();
        } else {
            self.ids.extend(ids);
        }
        self.next = page.next.filter(|_| matches);
        self.complete = matches && page.scope_complete == Some(true);
        self.phase = Phase::Ready;
        self.paging = false;
    }
}

/// web inbox.ts `signature`: what of /api/me's waits for `room` makes the list read again.
pub fn waits_signature(waits: &[crate::api::Wait], room: &str) -> String {
    let mut out = String::new();
    for w in waits.iter().filter(|w| w.book_id == room) {
        out.push_str(&format!("{},{},{},{},{:?}|", w.book_id, w.thread, w.r#ref, w.ts, w.thread_dismissed));
    }
    out
}

/// A thread row as the scope sees it.
#[derive(Clone, Copy, Debug)]
pub struct Row<'a> {
    pub id: &'a str,
    /// The room's copy finds it for you (you wrote there, your agent did, you were mentioned, it waits on you).
    pub local: bool,
    /// It waits on you (/api/me waits).
    pub need: bool,
    pub done: bool,
    pub dismissed: bool,
}

/// web inbox.ts `scopedForYouPreview`: while the server's scope is incomplete, the first `limit` rows (in the list's
/// order) the room's copy finds for you, the ones that wait on you aside (they are in anyway).
pub fn preview(rows: &[Row], complete: bool, limit: usize) -> HashSet<String> {
    let mut out = HashSet::new();
    if complete {
        return out;
    }
    for r in rows {
        if out.len() >= limit {
            break;
        }
        if r.local && !r.need && !r.done && !r.dismissed {
            out.insert(r.id.to_string());
        }
    }
    out
}

/// web InboxList `localMore`: the room's copy has more threads for you than the preview draws.
pub fn local_more(rows: &[Row], complete: bool, preview: &HashSet<String>) -> bool {
    !complete && rows.iter().filter(|r| r.local && !r.need && !r.done && !r.dismissed).count() > preview.len()
}

/// web inbox.ts `scopedForYou`: open, not dismissed, and the server lists it, it waits on you, or it is in the preview.
pub fn in_scope(r: &Row, ids: &HashSet<String>, preview: &HashSet<String>) -> bool {
    !r.done && !r.dismissed && (ids.contains(r.id) || r.need || preview.contains(r.id))
}

/// The preview's size for `scope`: a page, and a page more per foot (web `previewLimit * (1 + localPages)`).
pub fn preview_limit(scope: &Scope) -> usize {
    INBOX_PAGE * (1 + scope.local_pages)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inbox::InboxThread;

    fn row(id: &str, local: bool) -> Row<'_> {
        Row { id, local, need: false, done: false, dismissed: false }
    }

    fn page(room: &str, ids: &[&str], next: Option<&str>, complete: bool) -> ThreadsPage {
        ThreadsPage {
            threads: ids.iter().map(|t| InboxThread { book_id: room.into(), thread: t.to_string(), ..Default::default() }).collect(),
            next: next.map(String::from),
            scope_complete: Some(complete),
        }
    }

    #[test]
    fn preview_takes_the_first_local_rows_until_complete() {
        let rows = [row("a", true), row("b", false), Row { need: true, ..row("c", true) }, row("d", true), row("e", true)];
        let p = preview(&rows, false, 2);
        assert_eq!(p, HashSet::from(["a".to_string(), "d".to_string()]));
        assert!(local_more(&rows, false, &p));
        assert!(preview(&rows, true, 2).is_empty());
        assert!(!local_more(&rows, true, &HashSet::new()));
    }

    #[test]
    fn in_scope_server_need_or_preview_and_open() {
        let ids = HashSet::from(["s".to_string()]);
        let pv = HashSet::from(["p".to_string()]);
        assert!(in_scope(&row("s", false), &ids, &pv));
        assert!(in_scope(&row("p", true), &ids, &pv));
        assert!(in_scope(&Row { need: true, ..row("n", false) }, &ids, &pv));
        assert!(!in_scope(&row("x", true), &ids, &pv), "local only, beyond the preview");
        assert!(!in_scope(&Row { done: true, ..row("s", false) }, &ids, &pv));
        assert!(!in_scope(&Row { dismissed: true, ..row("s", false) }, &ids, &pv));
    }

    #[test]
    fn reads_first_page_then_next_and_drops_stale_answers() {
        let mut s = Scope::default();
        let first = s.open("r1").expect("first read");
        assert_eq!((first.limit, first.cursor.as_deref()), (INBOX_PAGE, None));
        assert!(s.loading());
        assert!(s.open("r1").is_none(), "one read at a time");
        s.landed(&first, Ok(page("r1", &["a", "b"], Some("c1"), false)));
        assert_eq!(s.phase, Phase::Ready);
        assert!(!s.loading() && s.has_next() && !s.complete);
        // the foot: the preview first, then the server's page
        assert!(s.foot(true).is_none());
        assert_eq!(s.local_pages, 1);
        let more = s.foot(false).expect("next page");
        assert_eq!(more.cursor.as_deref(), Some("c1"));
        assert!(s.foot(false).is_none(), "paging");
        s.landed(&more, Ok(page("r1", &["c"], None, true)));
        assert_eq!(s.ids.len(), 3);
        assert!(s.complete && !s.has_next());
        // another room drops the first one's answers
        let other = s.open("r2").expect("r2 read");
        s.landed(&first, Ok(page("r1", &["z"], None, true)));
        assert!(s.ids.is_empty() && s.loading());
        s.landed(&other, Err("down".into()));
        assert_eq!(s.phase, Phase::Error);
        assert!(!s.loading() && s.failed());
        // "Tentar de novo" (web `retry` → roomInbox.refresh) reads the first page again
        let again = s.refresh().expect("retry read");
        assert_eq!((again.room.as_str(), again.cursor.as_deref()), ("r2", None));
        assert!(!s.failed() && s.loading());
        s.landed(&again, Ok(page("r2", &["y"], None, true)));
        assert!(!s.failed() && s.ids.contains("y"));
    }

    #[test]
    fn a_server_without_room_scope_is_never_complete() {
        let mut s = Scope::default();
        let r = s.open("r1").unwrap();
        let mut p = page("r1", &["a"], Some("c"), true);
        p.threads.push(InboxThread { book_id: "other".into(), thread: "x".into(), ..Default::default() });
        s.landed(&r, Ok(p));
        assert_eq!(s.ids, HashSet::from(["a".to_string()]));
        assert!(!s.complete && !s.has_next());
    }

    #[test]
    fn reads_again_after_waits_change_dismiss_or_new_preview() {
        let t0 = Instant::now();
        let mut s = Scope::default();
        s.waits("w1".into(), t0);
        let r = s.open("r1").unwrap();
        s.landed(&r, Ok(page("r1", &["a"], None, false)));
        s.waits("w1".into(), t0);
        assert_eq!(s.tick(t0), (None, None));
        s.waits("w2".into(), t0);
        assert_eq!(s.tick(t0).1, Some(AGAIN));
        let again = s.tick(t0 + AGAIN).0.expect("read again");
        assert_eq!(again.limit, INBOX_PAGE);
        s.landed(&again, Ok(page("r1", &["a"], None, false)));
        s.dismissed("r2", true, t0);
        assert_eq!(s.tick(t0), (None, None), "another room's dismiss");
        s.dismissed("r1", false, t0);
        assert_eq!(s.tick(t0), (None, None), "refused");
        s.dismissed("r1", true, t0);
        assert!(s.tick(t0 + AGAIN).0.is_some());
        s.landed(&Read { room: "r1".into(), limit: 10, cursor: None, ticket: s.ticket }, Ok(page("r1", &["a"], None, false)));
        // the preview shows a thread the server did not list: once per new set
        let pv = HashSet::from(["a".to_string(), "b".to_string()]);
        s.preview_changed(&pv, t0);
        assert!(s.tick(t0).1.is_some());
        s.again = None;
        s.preview_changed(&pv, t0);
        assert_eq!(s.tick(t0), (None, None));
    }
}
