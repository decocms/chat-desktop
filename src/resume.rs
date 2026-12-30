//! Where a room and the rail's cube come back to (web navigation/recent.ts `resumeRoomThread`, `resumeConversation`;
//! decocms/chat#1573). Viktor (2026-12-21): on a computer, a room opened by itself reopens the thread you had open there,
//! and the cube, out of your DMs, reopens the DM or group you had open last, not the Inbox ("chat"). This app is the
//! computer, so it does both; the web's phone keeps the room's threads list and the Inbox. It overrides web #1514 and
//! #1522 (this app's #328) on the computer only.

use crate::api::Epic;
use std::collections::HashMap;

/// eframe storage: the thread last open per room ("main" or a thread id), as the web's `vb.visits.<email>` `last`.
pub const VIEWS_KEY: &str = "room_views";
/// eframe storage: the DM, group or Inbox on screen last, as the web's `vb.conversation.<email>`.
pub const CONVO_KEY: &str = "last_convo";
/// The room's old call chat: never a place to come back to.
const CALL_THREAD: &str = "call";

/// The thread to reopen in a room: one you left there, not main, the call chat or a suggestion (`pre:<n>`).
pub fn resumable(last: Option<&str>) -> Option<&str> {
    last.filter(|t| *t != "main" && *t != CALL_THREAD && !t.starts_with("pre:"))
}

/// The thread a room opened by itself comes back to: the one in `views`, unless the room's copy at hand (`epics`, None
/// when nothing is cached yet) says it is gone, archived or done.
pub fn room_thread<'a>(views: &'a HashMap<String, String>, room: &str, epics: Option<&[Epic]>) -> Option<&'a str> {
    let thread = resumable(views.get(room).map(String::as_str))?;
    match epics {
        Some(epics) if !epics.is_empty() => epics.iter().any(|e| e.id == thread && open(e)).then_some(thread),
        _ => Some(thread),
    }
}

/// A thread that can still be reopened: not archived, not done.
pub fn open(e: &Epic) -> bool {
    !e.archived && !e.done
}

#[cfg(test)]
mod tests {
    use super::*;

    fn epic(id: &str, done: bool) -> Epic {
        serde_json::from_value(serde_json::json!({"id": id, "title": id, "done": done})).unwrap()
    }

    #[test]
    fn main_the_call_chat_and_suggestions_are_not_reopened() {
        assert_eq!(resumable(Some("main")), None);
        assert_eq!(resumable(Some("call")), None);
        assert_eq!(resumable(Some("pre:0")), None);
        assert_eq!(resumable(None), None);
        assert_eq!(resumable(Some("e1")), Some("e1"));
    }

    #[test]
    fn a_room_reopens_the_thread_you_left_while_it_is_open() {
        let views = HashMap::from([("r".to_string(), "e1".to_string()), ("m".to_string(), "main".to_string())]);
        // nothing cached yet: the room's answer decides (main.rs resume_check)
        assert_eq!(room_thread(&views, "r", None), Some("e1"));
        assert_eq!(room_thread(&views, "r", Some(&[epic("e1", false)])), Some("e1"));
        // done, or gone (killed): main
        assert_eq!(room_thread(&views, "r", Some(&[epic("e1", true)])), None);
        assert_eq!(room_thread(&views, "r", Some(&[epic("e2", false)])), None);
        assert_eq!(room_thread(&views, "m", None), None);
        assert_eq!(room_thread(&views, "other", None), None);
    }
}
