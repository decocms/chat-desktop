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

    #[test]
    fn a_deleted_room_leaves_memory_and_disk() {
        let dir = std::env::temp_dir().join(format!("deco-rooms-forget-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut c = Rooms::at(Some(dir.clone()));
        c.put(room("gone", 2), true);
        c.put(room("kept", 2), true);
        c.save(None);
        assert!(dir.join("gone.json").exists());
        c.put(room("gone", 3), true); // a newer copy waiting for the next save
        c.forget("gone");
        c.save(None);
        assert!(!dir.join("gone.json").exists(), "its file goes and the next save doesn't write it back");
        assert!(c.take("gone").is_none(), "nor in memory");
        assert!(c.take("kept").is_some(), "the other rooms stay");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_cap_counts_rooms_only_and_old_tmp_files_go() {
        let dir = std::env::temp_dir().join(format!("deco-rooms-prune-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
        for i in 0..KEEP_FILES + 3 {
            std::fs::write(dir.join(format!("r{i}.tmp")), "").unwrap();
        }
        std::fs::File::options().write(true).open(dir.join("r0.tmp")).unwrap().set_modified(hour_ago).unwrap();
        for i in 0..3 {
            std::fs::write(dir.join(format!("r{i}.json")), "{}").unwrap();
        }
        prune(&dir);
        assert!(dir.join("r2.json").exists(), "{} .tmp files don't push rooms out", KEEP_FILES + 3);
        assert!(!dir.join("r0.tmp").exists(), "a .tmp an hour old goes");
        assert!(dir.join("r1.tmp").exists(), "a fresh one may be a write in flight");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sign_out_takes_that_accounts_rooms_only() {
        let base = std::env::temp_dir().join(format!("deco-rooms-signout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for me in ["ana@x.test", "bia@x.test"] {
            std::fs::create_dir_all(account_dir(&base, me)).unwrap();
            std::fs::write(account_dir(&base, me).join("r.json"), "{}").unwrap();
        }
        // SAFETY: tests touching DECO_CACHE_DIR run in this one test only
        unsafe { std::env::set_var("DECO_CACHE_DIR", &base) };
        sign_out(Some("ana@x.test"));
        assert!(!account_dir(&base, "ana@x.test").exists());
        assert!(account_dir(&base, "bia@x.test").join("r.json").exists(), "another account's rooms stay");
        assert_eq!(signed_out().as_deref(), Some("ana@x.test"));
        signed_out_done(&["bia@x.test"]);
        assert_eq!(signed_out(), None);
        assert!(!account_dir(&base, "bia@x.test").exists(), "the app clears the account it showed");
        // the app's own "Sair da conta": that account's rooms go, no marker (a scripted run: DECO_CACHE_DIR only)
        std::fs::create_dir_all(account_dir(&base, "bia@x.test")).unwrap();
        forget_rooms("bia@x.test", false);
        assert!(!account_dir(&base, "bia@x.test").exists());
        assert_eq!(signed_out(), None, "no marker: a login right after it must not be signed out by the next save");
        forget_rooms("", false); // no account: nothing (not the whole rooms folder)
        assert!(base.join("rooms").exists());
        unsafe { std::env::remove_var("DECO_CACHE_DIR") };
        let _ = std::fs::remove_dir_all(&base);
    }
}
