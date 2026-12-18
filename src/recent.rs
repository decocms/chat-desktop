//! The places you had on screen last (web navigation/recent.ts `places`): a room or a DM at one of its threads, the
//! main one included, newest first, each once, `KEPT` per account on this device. ⌘K shows the first `SHOWN` before
//! anything is typed, without the one on screen (palette.rs). They keep titles, so a sign-out removes them
//! (main.rs `ACCOUNT_KEYS`, `forget_account`).

use crate::App;
use serde::{Deserialize, Serialize};

/// eframe storage (web localStorage `vb.places.<email>`).
pub const KEY: &str = "recent_places";
/// Places kept (web PLACES_KEPT): the rest stand in when one is on screen.
const KEPT: usize = 10;
/// Places ⌘K lists (web RECENT_PLACES).
const SHOWN: usize = 3;
/// The room's old call chat (applinks.rs): never a place to go back to.
const CALL_THREAD: &str = "call";

/// What the window showed, with its names as they were then.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub room_id: String,
    /// "main" or a thread's id.
    pub thread: String,
    /// The room's title.
    pub room: String,
    /// The thread's title ("" for main).
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Places {
    /// Whose they are.
    me: String,
    list: Vec<Place>,
}

impl Places {
    /// What storage kept, for `me` only.
    pub fn kept(self, me: &str) -> Self {
        if self.me == me && !me.is_empty() { self } else { Self::default() }
    }

    /// This place is on screen: to the top, once (a new title replaces the old one).
    pub fn enter(&mut self, me: &str, room_id: &str, thread: &str, room: &str, title: &str) {
        if thread == CALL_THREAD {
            return;
        }
        if self.me != me {
            *self = Self { me: me.into(), list: vec![] };
        }
        // on every frame: nothing to do while you stay
        if self.list.first().is_some_and(|p| p.room_id == room_id && p.thread == thread && p.room == room && p.title == title) {
            return;
        }
        self.list.retain(|p| p.room_id != room_id || p.thread != thread);
        self.list.insert(0, Place { room_id: room_id.into(), thread: thread.into(), room: room.into(), title: title.into() });
        self.list.truncate(KEPT);
    }

    /// The ones ⌘K lists: without `here` (room, thread), the place on screen now.
    pub fn shown(&self, here: Option<(&str, &str)>) -> Vec<Place> {
        self.list.iter().filter(|p| here != Some((p.room_id.as_str(), p.thread.as_str()))).take(SHOWN).cloned().collect()
    }
}

impl App {
    fn here_thread(&self) -> &str {
        match &self.view {
            crate::View::Main => "main",
            crate::View::Epic(id) => id,
        }
    }

    /// The thread on screen goes to the top of your places, once its room is loaded and has it.
    pub(crate) fn note_place(&mut self) {
        if !self.room_in_view() || self.me.is_empty() {
            return;
        }
        let Some(room) = self.room.as_ref().filter(|r| self.room_id.as_deref() == Some(r.room_id.as_str())) else { return };
        let title = match &self.view {
            crate::View::Main => "",
            crate::View::Epic(id) => match room.epics.iter().find(|e| e.id == *id) {
                Some(e) => &e.title,
                None => return,
            },
        };
        let thread = match &self.view {
            crate::View::Main => "main",
            crate::View::Epic(id) => id,
        };
        self.places.enter(&self.me, &room.room_id, thread, &room.title, title);
    }

    /// What ⌘K lists as it opens.
    pub(crate) fn recent_places(&self) -> Vec<Place> {
        let here = self.room_id.as_deref().filter(|_| self.room_in_view()).map(|r| (r, self.here_thread()));
        self.places.shown(here)
    }
}
