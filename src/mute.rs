//! Notification levels per room and per rail folder, like Discord's: Tudo (the default), Só @menções and Nada.
//!
//! - Tudo: the room as always: the edge dot (news), bold, the red number (what waits on you), and a banner or the
//!   chime for each line addressed to you (notify.rs `alerts`: a mention, @room, a reply to you, a reminder, a DM).
//! - Só @menções: no dot, never bold, no "N novas"; the red number stays (a mention, an ask, a DM: /api/me's `counts`
//!   and waits) and only what is for you banners. In a DM every line is for you, so a DM keeps its number.
//! - Nada: no dot and no number, not even for @; no banner, no chime, and its waits leave the Dock's and the Inbox
//!   row's number (the Inbox still lists them).
//!
//! A room takes its own level, else its rail folder's (the rail's folders are the desktop's "orgs"), else the default:
//! Tudo, or Só @menções with "Silenciar tudo" on. A closed folder's marks are its rooms' after their levels (folders.rs
//! `signals`): a dot only when a room that is not quiet has news, the red number from the rooms that are not Nada.
//!
//! The server has no mute (decocms/chat /api/me has none, the web neither): the levels live on this device, in the
//! notification preferences (notify.rs `Prefs`, eframe storage). The old `muted` list (banners and chime off) reads
//! as Só @menções.
//!
//! The rail's data takes the levels where it arrives (`apply`, main.rs): what a quiet level hides is kept in
//! `RoomRef::hidden`, so a level that changes puts it back at once, with no new /api/me.

use crate::api::RoomRef;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    #[default]
    All,
    Mentions,
    Nothing,
}

impl Level {
    /// The menu's order.
    pub const EVERY: [Level; 3] = [Level::All, Level::Mentions, Level::Nothing];

    /// The menu's words (pt-BR keys of i18n.rs).
    pub fn label(self) -> &'static str {
        match self {
            Level::All => "Tudo",
            Level::Mentions => "Só @menções",
            Level::Nothing => "Nada",
        }
    }

    /// Not Tudo: the room is drawn dimmed, with the bell crossed out.
    pub fn quiet(self) -> bool {
        self != Level::All
    }

    /// A line that is for you (a mention, a DM, a wait, the server's alert) banners and chimes.
    pub fn alerts_for_you(self) -> bool {
        self != Level::Nothing
    }

    /// Any line notify.rs `alerts` lets through banners and chimes (Só @menções: only a direct one, or a DM's).
    pub fn alerts_all(self) -> bool {
        self == Level::All
    }
}

/// The levels you set: per room, per rail folder, and "Silenciar tudo" (the default becomes Só @menções).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Levels {
    pub rooms: BTreeMap<String, Level>,
    pub folders: BTreeMap<String, Level>,
    pub quiet_all: bool,
}

impl Levels {
    /// What a room without its own level, nor its folder's, takes.
    pub fn default_level(&self) -> Level {
        if self.quiet_all { Level::Mentions } else { Level::All }
    }

    /// A folder's level: its own, else the default.
    pub fn of_folder(&self, folder: &str) -> Level {
        self.folders.get(folder).copied().unwrap_or_else(|| self.default_level())
    }

    /// What a room inherits (its folder's, else the default).
    pub fn inherited(&self, folder: Option<&str>) -> Level {
        folder.map_or_else(|| self.default_level(), |f| self.of_folder(f))
    }

    /// A room's level: its own, else its folder's, else the default.
    pub fn of(&self, room: &str, folder: Option<&str>) -> Level {
        self.rooms.get(room).copied().unwrap_or_else(|| self.inherited(folder))
    }

    /// A room's pick in its menu. The level it would inherit anyway is no setting of its own: it follows its folder again.
    pub fn set_room(&mut self, room: &str, folder: Option<&str>, level: Level) {
        if level == self.inherited(folder) {
            self.rooms.remove(room);
        } else {
            self.rooms.insert(room.to_string(), level);
        }
    }

    /// A folder's pick in its menu; the default is no setting.
    pub fn set_folder(&mut self, folder: &str, level: Level) {
        if level == self.default_level() {
            self.folders.remove(folder);
        } else {
            self.folders.insert(folder.to_string(), level);
        }
    }
}

/// `DECO_MUTE` (scripted runs, screenshots): `<room>=mentions,folder:<id>=nothing,all=on`; a part it can't read is skipped.
pub fn parse(spec: &str) -> Levels {
    let mut l = Levels::default();
    for (key, value) in spec.split(',').filter_map(|part| part.trim().split_once('=')) {
        let level = match value {
            "all" => Level::All,
            "mentions" => Level::Mentions,
            "nothing" => Level::Nothing,
            "on" if key == "all" => {
                l.quiet_all = true;
                continue;
            }
            _ => continue,
        };
        match key.strip_prefix("folder:") {
            Some(f) => l.folders.insert(f.to_string(), level),
            None => l.rooms.insert(key.to_string(), level),
        };
    }
    l
}

/// What a quiet level took off a room's marks, put back when the level changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hidden {
    unread: Option<String>,
    fresh: u32,
    new_messages: u64,
    waits: u32,
}

impl Hidden {
    /// The level hides news or a number: "Marcar como lido" still has something to do.
    pub fn any(&self) -> bool {
        self.unread.is_some() || self.waits > 0
    }
}

/// A room's marks at `level` (`dm`: a direct conversation, where every line is for you). Puts back what an earlier
/// level hid first, so it can run again on the same rooms.
pub fn apply(r: &mut RoomRef, level: Level, dm: bool) {
    if let Some(h) = r.hidden.take() {
        (r.unread, r.fresh, r.new_messages, r.waits) = (h.unread, h.fresh, h.new_messages, h.waits);
    }
    let hide_news = match level {
        Level::All => false,
        Level::Mentions => !dm,
        Level::Nothing => true,
    };
    let hide_waits = level == Level::Nothing;
    if !hide_news && !hide_waits {
        return;
    }
    let was = Hidden { unread: r.unread.clone(), fresh: r.fresh, new_messages: r.new_messages, waits: r.waits };
    if hide_news {
        (r.unread, r.fresh, r.new_messages) = (None, 0, 0);
    }
    if hide_waits {
        r.waits = 0;
    }
    r.hidden = Some(was);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(unread: Option<&str>, waits: u32) -> RoomRef {
        RoomRef { room_id: "r".into(), unread: unread.map(Into::into), fresh: 4, new_messages: 4, waits, ..Default::default() }
    }

    /// (dot, bold/"N novas", red number) as the rail draws them.
    fn marks(r: &RoomRef) -> (Option<&str>, u64, u32) {
        (r.unread.as_deref(), r.new_messages, r.waits)
    }

    #[test]
    fn each_level_shows_its_marks() {
        let mut r = room(Some("human"), 2);
        apply(&mut r, Level::All, false);
        assert_eq!(marks(&r), (Some("human"), 4, 2), "Tudo: the dot and the number");
        apply(&mut r, Level::Mentions, false);
        assert_eq!(marks(&r), (None, 0, 2), "Só @menções: no dot, the mentions' red number stays");
        assert!(r.hidden.as_ref().is_some_and(Hidden::any), "Marcar como lido still has news to clear");
        apply(&mut r, Level::Nothing, false);
        assert_eq!(marks(&r), (None, 0, 0), "Nada: not even @");
        apply(&mut r, Level::All, false);
        assert_eq!(marks(&r), (Some("human"), 4, 2), "back to Tudo: what was hidden comes back");
        assert_eq!(r.hidden, None);
        let mut quiet = room(Some("agent"), 0);
        apply(&mut quiet, Level::Mentions, false);
        assert_eq!(marks(&quiet), (None, 0, 0), "news with no mention: nothing at all");
    }

    #[test]
    fn a_dm_is_all_mentions() {
        let mut dm = room(Some("human"), 1);
        apply(&mut dm, Level::Mentions, true);
        assert_eq!(marks(&dm), (Some("human"), 4, 1), "every line of a DM is for you");
        apply(&mut dm, Level::Nothing, true);
        assert_eq!(marks(&dm), (None, 0, 0));
    }

    #[test]
    fn a_room_inherits_its_folder_then_the_default() {
        let mut l = Levels::default();
        assert_eq!(l.of("a", Some("f")), Level::All);
        l.set_folder("f", Level::Nothing);
        assert_eq!(l.of("a", Some("f")), Level::Nothing, "the folder's level");
        assert_eq!(l.of("b", None), Level::All, "a room alone keeps the default");
        l.set_room("a", Some("f"), Level::All);
        assert_eq!(l.of("a", Some("f")), Level::All, "its own level wins");
        l.set_room("a", Some("f"), Level::Nothing);
        assert!(l.rooms.is_empty(), "picking what it inherits drops its own");
        l.quiet_all = true;
        assert_eq!(l.of("b", None), Level::Mentions, "Silenciar tudo: the default is Só @menções");
        assert_eq!(l.of("a", Some("f")), Level::Nothing, "a folder's own level still wins");
        l.set_folder("f", Level::Mentions);
        assert!(l.folders.is_empty(), "the default is no folder setting");
    }

    #[test]
    fn deco_mute_reads_rooms_folders_and_all() {
        let l = parse("r1=mentions, folder:f=nothing,all=on,r2=loud,r3");
        assert_eq!(l.rooms, BTreeMap::from([("r1".to_string(), Level::Mentions)]));
        assert_eq!(l.folders, BTreeMap::from([("f".to_string(), Level::Nothing)]));
        assert!(l.quiet_all);
    }

    #[test]
    fn prefs_round_trip() {
        let mut l = Levels::default();
        l.set_room("a", None, Level::Mentions);
        l.set_folder("f", Level::Nothing);
        let v = serde_json::to_value(&l).unwrap();
        assert_eq!(v["rooms"]["a"], "mentions");
        assert_eq!(v["folders"]["f"], "nothing");
        assert_eq!(serde_json::from_value::<Levels>(v).unwrap(), l);
        assert_eq!(serde_json::from_str::<Levels>("{}").unwrap(), Levels::default(), "older prefs: everything Tudo");
    }
}
