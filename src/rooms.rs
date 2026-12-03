//! Every visited room, so a switch draws at once and a launch without network still shows them: the newest `KEEP`
//! rooms in memory (most recent first, with their live extras), and on disk one JSON per room under
//! `~/Library/Caches/deco-chat-desktop/rooms/<email>/<room>.json` (messages, threads, docs; no live extras), each with
//! its newest `MAX_MESSAGES`, kept `EXPIRY` after it was last saved (the web replica's 7 days, decocms/chat
//! docs/replica.md; `KEEP_FILES` at most per account). `logout` deletes all of it. Written on eframe's save (every
//! 30 s, quit). No directory (scripted runs, no account yet) = memory only.
//! ponytail: a room still reads whole from its socket; the replica's resume (`room.get` with since/at/eh/rev, only what
//! changed) needs the desktop on `/realtime` + `/api/rpc` first.

use crate::api::Room;
use std::collections::HashSet;
use std::path::PathBuf;

pub const KEEP: usize = 30;
const KEEP_FILES: usize = 300;
const MAX_MESSAGES: usize = 400;
/// The replica's expiry: a room saved longer ago than this doesn't draw (its file goes).
const EXPIRY: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);

/// The cache's root (`DECO_CACHE_DIR`, else the OS cache dir when `disk`).
fn base(disk: bool) -> Option<PathBuf> {
    std::env::var_os("DECO_CACHE_DIR").map(PathBuf::from).or_else(|| disk.then(dirs::cache_dir).flatten().map(|d| d.join("deco-chat-desktop")))
}

/// Sign-out: every account's rooms leave this device (the replica's `clear`).
pub fn clear_all() {
    if let Some(b) = base(true) {
        let _ = std::fs::remove_dir_all(b.join("rooms"));
    }
}

fn expired(f: &std::path::Path) -> bool {
    std::fs::metadata(f).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > EXPIRY)
}

#[derive(Default)]
pub struct Rooms {
    list: Vec<Room>,
    dir: Option<PathBuf>,
    /// Rooms changed since the last write.
    dirty: HashSet<String>,
}

impl Rooms {
    /// The cache of `me`'s rooms; on disk only when `disk` (not the bench or scripted runs) and the account is known.
    /// `DECO_CACHE_DIR=<dir>` puts it in `<dir>/rooms/` instead, in any run (the offline test).
    pub fn new(me: &str, disk: bool) -> Self {
        Self::at(base(disk).filter(|_| !me.is_empty()).map(|d| d.join("rooms").join(me.replace(['/', '\\'], "_"))))
    }

    pub fn at(dir: Option<PathBuf>) -> Self {
        Self { dir, ..Default::default() }
    }

    /// The room as last seen: memory, else disk. It leaves the cache (the caller holds it as the open room).
    pub fn take(&mut self, id: &str) -> Option<Room> {
        if let Some(i) = self.list.iter().position(|r| r.room_id == id) {
            return Some(self.list.remove(i));
        }
        let f = self.file(id)?;
        if expired(&f) {
            let _ = std::fs::remove_file(f);
            return None;
        }
        let raw = std::fs::read(f).ok()?;
        serde_json::from_slice(&raw).ok()
    }

    /// Keeps `room` as the newest (replacing its older copy); `dirty`: write it at the next save.
    pub fn put(&mut self, room: Room, dirty: bool) {
        self.list.retain(|r| r.room_id != room.room_id);
        if dirty {
            self.dirty.insert(room.room_id.clone());
        }
        self.list.insert(0, room);
        self.list.truncate(KEEP);
    }

    /// Writes the changed rooms and `open` (the room on screen), then keeps the newest `KEEP` files.
    pub fn save(&mut self, open: Option<&Room>) {
        let Some(dir) = self.dir.clone() else { return };
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let dirty = std::mem::take(&mut self.dirty);
        for r in self.list.iter().filter(|r| dirty.contains(&r.room_id)).chain(open) {
            let mut r = r.clone();
            let n = r.messages.len();
            if n > MAX_MESSAGES {
                r.messages.sort_by_key(|m| m.id);
                r.messages.drain(..n - MAX_MESSAGES);
            }
            if let (Some(f), Ok(raw)) = (self.file(&r.room_id), serde_json::to_vec(&r)) {
                let tmp = f.with_extension("tmp");
                if std::fs::write(&tmp, raw).is_ok() {
                    let _ = std::fs::rename(&tmp, &f);
                }
            }
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { return };
        let mut files: Vec<_> = entries.flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
        files.sort_by(|a, b| b.0.cmp(&a.0));
        let old = |t: &std::time::SystemTime| t.elapsed().is_ok_and(|age| age > EXPIRY);
        for (_, f) in files.into_iter().enumerate().filter(|(i, (t, _))| *i >= KEEP_FILES || old(t)).map(|(_, x)| x) {
            let _ = std::fs::remove_file(f); // a cache file: nothing of the person's is lost
        }
    }

    /// The rooms in memory, newest first (the menu bar panel's online people and its chart).
    pub fn list(&self) -> &[Room] {
        &self.list
    }

    /// The account's directory on disk (None: memory only).
    pub fn dir(&self) -> Option<PathBuf> {
        self.dir.clone()
    }

    fn file(&self, id: &str) -> Option<PathBuf> {
        let safe = id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') && !id.is_empty();
        Some(self.dir.as_ref()?.join(format!("{id}.json"))).filter(|_| safe)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(id: &str, n: i64) -> Room {
        let messages = (0..n).map(|i| serde_json::from_value(serde_json::json!({"id": i, "at": "", "from": "ana@x.test", "text": format!("m{i}")})).unwrap()).collect();
        Room { room_id: id.into(), title: id.into(), messages, ..Default::default() }
    }

    #[test]
    fn lru_keeps_the_newest_rooms() {
        let mut c = Rooms::at(None);
        for i in 0..KEEP + 5 {
            c.put(room(&format!("r{i}"), 1), false);
        }
        assert!(c.take("r0").is_none(), "the oldest fell out");
        assert_eq!(c.take(&format!("r{}", KEEP + 4)).unwrap().title, format!("r{}", KEEP + 4));
        c.put(room("r10", 1), false);
        c.put(room("r10", 2), false);
        assert_eq!(c.take("r10").unwrap().messages.len(), 2, "a newer copy replaces the old one");
        assert!(c.take("r10").is_none(), "take hands the room over");
    }

    #[test]
    fn persists_per_account_and_caps() {
        let dir = std::env::temp_dir().join(format!("deco-rooms-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut c = Rooms::at(Some(dir.join("ana@x.test")));
        c.put(room("big", MAX_MESSAGES as i64 + 50), true);
        c.put(room("small", 3), false); // not dirty: not written
        c.save(Some(&room("open", 2)));
        let mut again = Rooms::at(Some(dir.join("ana@x.test")));
        let big = again.take("big").unwrap();
        assert_eq!(big.messages.len(), MAX_MESSAGES);
        assert_eq!(big.messages[0].id, 50, "the newest are kept");
        assert!(again.take("open").is_some());
        assert!(again.take("small").is_none());
        assert!(Rooms::at(Some(dir.join("bia@x.test"))).take("big").is_none(), "another account sees none of it");
        assert!(again.take("../x").is_none());
        // saved more than 7 days ago: expired, and its file goes
        let f = dir.join("ana@x.test").join("open.json");
        let week = std::time::SystemTime::now() - EXPIRY - std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(&f).unwrap().set_modified(week).unwrap();
        assert!(Rooms::at(Some(dir.join("ana@x.test"))).take("open").is_none());
        assert!(!f.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
