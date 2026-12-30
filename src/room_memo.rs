//! What a frame works out from the whole open room (the sidebar's thread lines, the agents' acks), kept while the
//! room and the other inputs stay the same. In a room with ~2,000 threads (27bb021889d1, 1.11.223) working them out
//! again on every frame took ~20 ms a frame with the window idle, and the window repaints for every live event.
//!
//! The room is an `Arc` (main.rs `App::room`): live hands in a new one on each change, and a change made here goes
//! through `Arc::make_mut`, which moves a room a `Weak` still points at to a new allocation. So the memo's `Weak`
//! matches the open room only while nothing changed it, and while it is held its address can't be reused.

use crate::api::Room;
use std::sync::{Arc, Weak};

pub struct RoomMemo<K, V> {
    room: Weak<Room>,
    key: K,
    val: V,
}

/// `f()`, or what it gave last time for this very room and an equal `key`.
pub fn get<'a, K: PartialEq, V>(slot: &'a mut Option<RoomMemo<K, V>>, room: &Arc<Room>, key: K, f: impl FnOnce() -> V) -> &'a V {
    let hit = slot.as_ref().is_some_and(|m| std::ptr::eq(m.room.as_ptr(), Arc::as_ptr(room)) && m.key == key);
    if !hit {
        *slot = Some(RoomMemo { room: Arc::downgrade(room), key, val: f() });
    }
    &slot.as_ref().expect("set above").val
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_until_the_room_or_key_changes() {
        let mut slot = None;
        let mut room = Arc::new(Room { room_id: "r".into(), ..Default::default() });
        let mut runs = 0;
        let mut read = |room: &Arc<Room>, key: u8| *get(&mut slot, room, key, || { runs += 1; room.title.len() });
        assert_eq!(read(&room, 1), 0);
        assert_eq!(read(&room, 1), 0);
        // a change made in place (Arc::make_mut on the only strong Arc) is seen
        Arc::make_mut(&mut room).title.push('x');
        assert_eq!(read(&room, 1), 1);
        // a new room from live
        let live = Arc::new((*room).clone());
        assert_eq!(read(&live, 1), 1);
        // another key
        assert_eq!(read(&live, 2), 1);
        assert_eq!(read(&live, 2), 1);
        drop(read);
        assert_eq!(runs, 4);
    }
}
