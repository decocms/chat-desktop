//! Every visited room, so a switch draws at once and a launch without network still shows them: the newest `KEEP`
//! rooms in memory (most recent first, with their live extras), and on disk one JSON per room under
//! `~/Library/Caches/deco-chat-desktop/rooms/<email>/<room>.json` (messages, threads, docs; no live extras), each with
//! its newest `MAX_MESSAGES`, kept `EXPIRY` after it was last saved (the web replica's 7 days, decocms/chat
//! docs/replica.md; `KEEP_FILES` at most per account). `logout` deletes all of it. Written on eframe's save (every
//! 30 s, quit). No directory (scripted runs, no account yet) = memory only.
//! A room read again while its copy is in live.rs (a reconnect, a resync, a `state` notice) resumes (`room.get` with
//! since/at/eh/rev, only what changed: live.rs `Wire::resume_of`, `Wire::resumed`). So does a room opened from here:
//! its file keeps, beside the drawn `api::Room`, the server's state with its resume point (`Room::state`, live.rs
//! `Wire::saved`, as the web's replica row: shared/replica/storage.ts savedRoom), which main.rs hands to live.rs
//! (`Cmd::Saved`) before the room's open. A file written before that has no `state`: its room reads whole.

use crate::api::Room;
use std::collections::HashSet;
use std::path::PathBuf;

pub const KEEP: usize = 30;
const KEEP_FILES: usize = 300;
pub const MAX_MESSAGES: usize = 400;
/// The replica's expiry: a room saved longer ago than this doesn't draw (its file goes).
const EXPIRY: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);

/// The cache's root (`DECO_CACHE_DIR`, else the OS cache dir when `disk`).
fn base(disk: bool) -> Option<PathBuf> {
    std::env::var_os("DECO_CACHE_DIR").map(PathBuf::from).or_else(|| disk.then(dirs::cache_dir).flatten().map(|d| d.join("deco-chat-desktop")))
}

/// An account's directory under `base`.
fn account_dir(base: &std::path::Path, me: &str) -> PathBuf {
    base.join("rooms").join(me.replace(['/', '\\'], "_"))
}

/// The marker `logout` leaves for the app (running now or started later): the account that signed out ("" when the
/// command couldn't tell).
fn marker() -> Option<PathBuf> {
    base(true).map(|b| b.join("signed_out"))
}

/// Sign-out (`deco-chat-desktop logout`): `me`'s rooms leave this device (the replica's `clear`, that account only) and
/// the app is told (`signed_out`), so a running one doesn't write them back and the next one doesn't read its rail.
pub fn sign_out(me: Option<&str>) {
    let Some(b) = base(true) else { return };
    if let Some(me) = me.filter(|m| !m.is_empty()) {
        let _ = std::fs::remove_dir_all(account_dir(&b, me));
    }
    let _ = std::fs::create_dir_all(&b);
    let _ = std::fs::write(b.join("signed_out"), me.unwrap_or(""));
}

/// The menu bar's "Sair da conta" in the running app: `me`'s rooms leave this device; no marker (the app clears
/// itself, main.rs `signed_out_here`). `disk`: the OS cache dir in a normal run; a scripted one only `DECO_CACHE_DIR`.
pub fn forget_rooms(me: &str, disk: bool) {
    if let Some(b) = base(disk).filter(|_| !me.is_empty()) {
        let _ = std::fs::remove_dir_all(account_dir(&b, me));
    }
}

/// `logout` ran since: the account it named (maybe "").
pub fn signed_out() -> Option<String> {
    std::fs::read_to_string(marker()?).ok()
}

/// The app acted on the sign-out: `me`'s rooms (the one it showed) are gone, and the marker with them.
pub fn signed_out_done(me: &[&str]) {
    let Some(b) = base(true) else { return };
    for m in me.iter().filter(|m| !m.is_empty()) {
        let _ = std::fs::remove_dir_all(account_dir(&b, m));
    }
    let _ = std::fs::remove_file(b.join("signed_out"));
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
        Self::at(base(disk).filter(|_| !me.is_empty()).map(|d| account_dir(&d, me)))
    }

    pub fn at(dir: Option<PathBuf>) -> Self {
        Self { dir, ..Default::default() }
    }

    /// The room as last seen: memory, else disk. It leaves the cache (the caller holds it as the open room).
    pub fn take(&mut self, id: &str) -> Option<Room> {
        if let Some(i) = self.list.iter().position(|r| r.room_id == id) {
            return Some(self.list.remove(i));
        }
        self.read(id)
    }

    /// The server's state kept with a room (`Room::state`, memory else disk) without taking it out: a warm room's
    /// first read resumes from it (main.rs sends it as `Cmd::Saved`, as the open room's).
    pub fn state(&self, id: &str) -> Option<std::sync::Arc<serde_json::Value>> {
        match self.list.iter().find(|r| r.room_id == id) {
            Some(r) => r.state.clone(),
            None => self.read(id)?.state,
        }
    }

    /// The room's file, unless it is past `EXPIRY` (then it goes).
    fn read(&self, id: &str) -> Option<Room> {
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
        prune(&dir);
    }

    /// The rooms in memory, newest first (the menu bar panel's online people and its chart).
    pub fn list(&self) -> &[Room] {
        &self.list
    }

    /// A room deleted for everyone ("Apagar sala"): its copy in memory and its file go, and a pending write with them.
    pub fn forget(&mut self, id: &str) {
        self.list.retain(|r| r.room_id != id);
        self.dirty.remove(id);
        if let Some(f) = self.file(id) {
            let _ = std::fs::remove_file(f);
        }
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

/// The newest `KEEP_FILES` rooms of the last `EXPIRY` stay; a `.tmp` a write left behind (a crash between write and
/// rename) goes after an hour. Only `.json` files count.
fn prune(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files = vec![];
    for e in entries.flatten() {
        let (path, Some(t)) = (e.path(), e.metadata().ok().and_then(|m| m.modified().ok())) else { continue };
        match path.extension().and_then(|x| x.to_str()) {
            Some("json") => files.push((t, path)),
            Some("tmp") if t.elapsed().is_ok_and(|age| age > std::time::Duration::from_secs(3600)) => {
                let _ = std::fs::remove_file(path);
            }
            _ => {}
        }
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let old = |t: &std::time::SystemTime| t.elapsed().is_ok_and(|age| age > EXPIRY);
    for (_, f) in files.into_iter().enumerate().filter(|(i, (t, _))| *i >= KEEP_FILES || old(t)).map(|(_, x)| x) {
        let _ = std::fs::remove_file(f); // a cache file: nothing of the person's is lost
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("deco-rooms-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_room_file_keeps_its_server_state() {
        let d = dir("state");
        let state = json!({"me": "a@x", "messages": [{"id": 4, "thread": "main"}], "at": 10, "eh": "h", "rev": 2});
        let room = Room { room_id: "r1".into(), title: "Sala".into(), state: Some(std::sync::Arc::new(state.clone())), ..Default::default() };
        let mut rooms = Rooms::at(Some(d.clone()));
        rooms.save(Some(&room));
        let got = Rooms::at(Some(d.clone())).take("r1").unwrap();
        assert_eq!((got.title.as_str(), got.state.as_deref()), ("Sala", Some(&state)));
        // a warm room's state, read without taking the room (memory first, else its file)
        let mut rooms = Rooms::at(Some(d.clone()));
        assert_eq!(rooms.state("r1").as_deref(), Some(&state));
        assert!(rooms.state("r2").is_none());
        rooms.put(Room { room_id: "r1".into(), ..Default::default() }, false);
        assert!(rooms.state("r1").is_none());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_file_from_before_the_state_still_draws_and_reads_whole() {
        let d = dir("old");
        std::fs::create_dir_all(&d).unwrap();
        let old = json!({"room_id": "r1", "title": "Sala", "messages": [], "members": ["a@x"]});
        std::fs::write(d.join("r1.json"), serde_json::to_vec(&old).unwrap()).unwrap();
        let got = Rooms::at(Some(d.clone())).take("r1").unwrap();
        assert_eq!((got.title.as_str(), got.members.len()), ("Sala", 1));
        assert!(got.state.is_none());
        // and a room without one writes no `state` key
        let raw = serde_json::to_value(Room { room_id: "r2".into(), ..Default::default() }).unwrap();
        assert!(raw.get("state").is_none());
        let _ = std::fs::remove_dir_all(d);
    }
}
