//! Folders on the rail (like Discord's server folders), per person: the web's model (app-navigation/railFolders.ts),
//! ported line by line. The rail as items (a room alone, or a folder with its rooms), the changes a drop or a menu
//! item makes, and the body of `POST /api/rail` that saves it (the server's src/railFolders.ts saveRail). Pure: the
//! rail draws a shape, a change gives the next one.

use crate::api::RoomRef;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A folder on your rail (/api/me `folders`, shared/schemas.ts MeFolder): only you see it; its rooms name it
/// (`RoomRef::rail_folder`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Folder {
    pub id: String,
    /// None = no name (the app says "Pasta").
    pub name: Option<String>,
    /// One of `TINTS`; anything else is no color.
    pub tint: Option<String>,
    pub position: Option<f64>,
}

/// One root item of the rail, by ids.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Item {
    Room(String),
    Folder { id: String, rooms: Vec<String> },
}

pub type Shape = Vec<Item>;

impl Item {
    /// The id of a root item: the room's, or the folder's.
    pub fn id(&self) -> &str {
        match self {
            Item::Room(r) => r,
            Item::Folder { id, .. } => id,
        }
    }
}

/// Your rail: rooms and folders by position; a folder's rooms in their own order, right inside it. A room whose folder
/// is gone (another device deleted it) stands alone; a folder with no rooms is not drawn. `rooms` in rail order
/// (live.rs sorts them by position, then age).
pub fn shape_of(rooms: &[RoomRef], folders: &[Folder]) -> Shape {
    let known = |id: &str| folders.iter().any(|f| f.id == id);
    let mut entries: Vec<(f64, Item)> = vec![];
    let mut inside: Vec<(String, Vec<String>, Option<f64>)> = vec![];
    for r in rooms {
        match r.rail_folder.as_deref().filter(|f| known(f)) {
            None => entries.push((r.position.unwrap_or(1e9), Item::Room(r.room_id.clone()))),
            Some(f) => match inside.iter_mut().find(|(id, ..)| id == f) {
                Some((_, list, _)) => list.push(r.room_id.clone()),
                None => inside.push((f.to_string(), vec![r.room_id.clone()], r.position)),
            },
        }
    }
    for f in folders {
        if let Some((_, list, first)) = inside.iter().find(|(id, ..)| *id == f.id) {
            entries.push((f.position.or(*first).unwrap_or(1e9), Item::Folder { id: f.id.clone(), rooms: list.clone() }));
        }
    }
    // stable: rooms already came in rail order, ties keep it
    entries.sort_by(|a, b| a.0.total_cmp(&b.0));
    entries.into_iter().map(|(_, i)| i).collect()
}

/// A room you opened in this window stays on the rail (web railActivity.ts `RECENT_OPEN_MS`).
pub const RECENT_OPEN_MS: i64 = 24 * 60 * 60 * 1000;

/// A room the rail shows as it is (web railActivity.ts `isActiveRoom`, decocms/chat#1592: the rail is the rooms where
/// your agent is on): your agent is on there (/api/me `agent_on`), it is starred (`star`: a click not confirmed yet,
/// else `favorite_at`), it has news or a red number (`unread`, `waits`, and what a quiet level hid from them, `hidden`:
/// Pamela, Dec 2026, a muted room does not notify but its news keeps it in sight, as on the web), or it is the room open
/// (`open`), or you opened it in the last 24 h (/api/me `opened_at` newer than `now - RECENT_OPEN_MS`; the server writes
/// it on each open of the room on any of your devices, and writing there opens it first: Pamela, deco.chat msg m7666,
/// thread ee29f46e: a room you came to by a link and left stays). Any other room is quiet: it waits behind its folder's
/// "+N" or in "Outras salas (N)". Fields an older server lacks read as no.
pub fn is_active_room(r: &RoomRef, open: Option<&str>, star: Option<bool>, now: i64) -> bool {
    r.agent_on
        || star.unwrap_or(r.favorite_at.is_some())
        || r.opened_at.is_some_and(|at| at > now - RECENT_OPEN_MS)
        || r.unread.is_some()
        || r.waits > 0
        || r.hidden.as_ref().is_some_and(|h| h.any())
        || open == Some(r.room_id.as_str())
}

/// One folder's rooms as drawn (web `foldQuiet`): its active rooms in their order, every room when `expanded`, and how
/// many are quiet (the "+N" chip's number; 0 = no chip). Never reorders.
pub fn split_quiet<'a, T>(rooms: &'a [T], active: impl Fn(&T) -> bool, expanded: bool) -> (Vec<&'a T>, usize) {
    let quiet = rooms.iter().filter(|r| !active(r)).count();
    (rooms.iter().filter(|r| expanded || active(r)).collect(), quiet)
}

/// The rail's root items as drawn: every folder and the active loose rooms; the quiet loose rooms' ids, in the rail's
/// order, are "Outras salas (N)" (web AppNavigation `looseQuiet`: ⌘K with only them). The shape itself keeps every
/// room: drags and saves work on it, never on this.
pub fn visible_roots<'a>(items: &[&'a Item], active: impl Fn(&str) -> bool) -> (Vec<&'a Item>, Vec<String>) {
    let mut quiet = vec![];
    let shown = items
        .iter()
        .copied()
        .filter(|i| match i {
            Item::Room(id) if !active(id) => {
                quiet.push(id.clone());
                false
            }
            _ => true,
        })
        .collect();
    (shown, quiet)
}

/// What POST /api/rail takes: `{"items": [{"room"}|{"folder","rooms"}]}`.
pub fn body(shape: &Shape) -> Value {
    let items: Vec<Value> = shape
        .iter()
        .map(|i| match i {
            Item::Room(r) => json!({ "room": r }),
            Item::Folder { id, rooms } => json!({ "folder": id, "rooms": rooms }),
        })
        .collect();
    json!({ "items": items })
}

/// Every room of the rail in its order (a folder's rooms where the folder is): the flat order other lists use.
pub fn flat(shape: &Shape) -> Vec<String> {
    shape
        .iter()
        .flat_map(|i| match i {
            Item::Room(r) => vec![r.clone()],
            Item::Folder { rooms, .. } => rooms.clone(),
        })
        .collect()
}

/// The folder a room is in, if any.
pub fn folder_of(shape: &Shape, room: &str) -> Option<String> {
    shape.iter().find_map(|i| match i {
        Item::Folder { id, rooms } if rooms.iter().any(|r| r == room) => Some(id.clone()),
        _ => None,
    })
}

/// A folder's rooms (empty when there is no such folder).
pub fn rooms_of<'a>(shape: &'a Shape, folder: &str) -> &'a [String] {
    shape
        .iter()
        .find_map(|i| match i {
            Item::Folder { id, rooms } if id == folder => Some(rooms.as_slice()),
            _ => None,
        })
        .unwrap_or(&[])
}

/// A new folder's id (the client makes it; the server checks `^f[a-z0-9]{6,23}$`).
pub fn new_folder_id(random: &[u8]) -> String {
    const ABC: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    std::iter::once('f').chain(random.iter().take(11).map(|b| ABC[*b as usize % 36] as char)).collect()
}

fn root_index(shape: &Shape, id: &str) -> Option<usize> {
    shape.iter().position(|i| i.id() == id)
}

/// Takes `room` out of wherever it is. A folder left with one room dissolves (that room stands in its place); one left
/// with none goes.
fn without(shape: &Shape, room: &str) -> Shape {
    shape
        .iter()
        .flat_map(|i| match i {
            Item::Room(r) if r == room => vec![],
            Item::Folder { id, rooms } if rooms.iter().any(|r| r == room) => {
                let rest: Vec<String> = rooms.iter().filter(|r| *r != room).cloned().collect();
                match rest.len() {
                    0 => vec![],
                    1 => vec![Item::Room(rest[0].clone())],
                    _ => vec![Item::Folder { id: id.clone(), rooms: rest }],
                }
            }
            other => vec![other.clone()],
        })
        .collect()
}

/// A room dropped on another room or on a folder. On a room: a new folder with both, in the target's place, the target
/// first. On a folder: the room joins it, last. Dropped on itself, or on the folder it is in: nothing changes.
pub fn combine(shape: &Shape, room: &str, target: &str, folder_id: &str) -> Shape {
    if room == target || rooms_of(shape, target).iter().any(|r| r == room) {
        return shape.clone();
    }
    let mut rest = without(shape, room);
    // the target itself may have been a folder that just dissolved, or a room now standing alone
    if let Some(at) = root_index(&rest, target) {
        rest[at] = match &rest[at] {
            Item::Folder { id, rooms } => Item::Folder { id: id.clone(), rooms: [rooms.clone(), vec![room.to_string()]].concat() },
            Item::Room(r) => Item::Folder { id: folder_id.to_string(), rooms: vec![r.clone(), room.to_string()] },
        };
        return rest;
    }
    // the target is a room inside a folder: the dropped room joins that folder, right after it
    rest.into_iter()
        .map(|i| match i {
            Item::Folder { id, rooms } if rooms.iter().any(|r| r == target) => {
                let rooms = rooms.into_iter().flat_map(|r| if r == target { vec![r, room.to_string()] } else { vec![r] }).collect();
                Item::Folder { id, rooms }
            }
            other => other,
        })
        .collect()
}

/// "Mover ▸ <pasta>": the room joins that folder, last.
pub fn move_to_folder(shape: &Shape, room: &str, folder: &str) -> Shape {
    combine(shape, room, folder, folder)
}

/// Right after `folder` once a room left it: where it was, plus one, unless it went away with that room.
fn after(shape: &Shape, rest: &Shape, folder: &str) -> usize {
    let at = root_index(shape, folder).unwrap_or(rest.len());
    if rest.len() < shape.len() { at } else { at + 1 }
}

/// "Mover ▸ Nova pasta": a folder with just this room, in its place (more rooms join by a drop or this menu).
pub fn new_folder(shape: &Shape, room: &str, folder_id: &str) -> Shape {
    let Some(old) = folder_of(shape, room) else {
        return shape.iter().map(|i| if matches!(i, Item::Room(r) if r == room) { Item::Folder { id: folder_id.into(), rooms: vec![room.into()] } } else { i.clone() }).collect();
    };
    let mut rest = without(shape, room);
    let at = after(shape, &rest, &old).min(rest.len());
    rest.insert(at, Item::Folder { id: folder_id.into(), rooms: vec![room.into()] });
    rest
}

/// "Excluir pasta": its rooms stand on the rail where the folder was, in the folder's order. Nothing else moves.
pub fn drop_folder(shape: &Shape, folder: &str) -> Shape {
    shape
        .iter()
        .flat_map(|i| match i {
            Item::Folder { id, rooms } if id == folder => rooms.iter().map(|r| Item::Room(r.clone())).collect(),
            other => vec![other.clone()],
        })
        .collect()
}

/// A folder that `next` has and `before` hasn't: one just made (a drop on a room, "Nova pasta…"), with its rooms.
pub fn made_folder<'a>(before: &Shape, next: &'a Shape) -> Option<(&'a str, &'a [String])> {
    next.iter().find_map(|i| match i {
        Item::Folder { id, rooms } if !before.iter().any(|b| matches!(b, Item::Folder { id: o, .. } if o == id)) => Some((id.as_str(), rooms.as_slice())),
        _ => None,
    })
}

/// A new folder's colour: the first one no folder of yours has, else the next in turn (web railFolders.ts nextTint).
pub fn next_tint(folders: &[Folder]) -> &'static str {
    TINTS.iter().find(|t| !folders.iter().any(|f| f.tint.as_deref() == Some(**t))).copied().unwrap_or(TINTS[folders.len() % TINTS.len()])
}

/// The one name a folder shows everywhere (the tooltip, its menu, "Mover para pasta", the name field): its own, else
/// its first room's (a folder from before names were asked), else None (the caller says "Pasta"). web folderLabel.
pub fn label(folder: Option<&Folder>, first_room: Option<&str>) -> Option<String> {
    folder.and_then(|f| f.name.clone()).filter(|n| !n.is_empty()).or_else(|| first_room.filter(|t| !t.is_empty()).map(Into::into))
}

/// A room out of its folder ("Remover da pasta"): it stands alone right after the folder.
pub fn take_out(shape: &Shape, room: &str) -> Shape {
    let Some(folder) = folder_of(shape, room) else { return shape.clone() };
    let mut rest = without(shape, room);
    let at = after(shape, &rest, &folder).min(rest.len());
    rest.insert(at, Item::Room(room.into()));
    rest
}

/// One step up or down ("Mover ▸ Para cima / Para baixo"): inside its folder for a room in one, else on the rail.
pub fn step(shape: &Shape, id: &str, delta: i32) -> Shape {
    if !can_step(shape, id, delta) {
        return shape.clone();
    }
    let mut next = shape.clone();
    let to = |at: usize| (at as i32 + delta) as usize;
    match folder_of(shape, id) {
        Some(f) => {
            for i in next.iter_mut() {
                if let Item::Folder { id: fid, rooms } = i {
                    if *fid == f {
                        let at = rooms.iter().position(|r| r == id).unwrap_or(0);
                        rooms.swap(at, to(at));
                    }
                }
            }
        }
        None => {
            let at = root_index(shape, id).unwrap_or(0);
            next.swap(at, to(at));
        }
    }
    next
}

/// Whether `step` can move it that way.
pub fn can_step(shape: &Shape, id: &str, delta: i32) -> bool {
    let list: Vec<String> = match folder_of(shape, id) {
        Some(f) => rooms_of(shape, &f).to_vec(),
        None => shape.iter().map(|i| i.id().to_string()).collect(),
    };
    list.iter().position(|x| x == id).is_some_and(|at| (0..list.len() as i32).contains(&(at as i32 + delta)))
}

/// The root item a folder left behind: the folder, or the room standing in its place once it dissolved.
fn anchor_in(shape: &Shape, rest: &Shape, id: Option<&str>) -> Option<String> {
    let id = id?;
    if root_index(rest, id).is_some() {
        return Some(id.into());
    }
    rooms_of(shape, id).iter().find(|r| root_index(rest, r).is_some()).cloned()
}

/// A room or a folder onto the rail itself, before `before` (None = at the end). A room in a folder comes out of it.
pub fn place_root(shape: &Shape, id: &str, before: Option<&str>) -> Shape {
    let (item, mut rest) = match root_index(shape, id) {
        Some(at) => (shape[at].clone(), shape.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, x)| x.clone()).collect()),
        None => (Item::Room(id.into()), without(shape, id)),
    };
    let to = match anchor_in(shape, &rest, before) {
        None => rest.len(),
        Some(a) => root_index(&rest, &a).unwrap_or(rest.len()),
    };
    rest.insert(to, item);
    rest
}

/// A room into a folder, before `before` (None = last): from the rail, from another folder, or within its own.
pub fn place_in_folder(shape: &Shape, room: &str, folder: &str, before: Option<&str>) -> Shape {
    if !shape.iter().any(|i| matches!(i, Item::Folder { id, .. } if id == folder)) {
        return shape.clone();
    }
    let rest: Shape = if rooms_of(shape, folder).iter().any(|r| r == room) {
        shape
            .iter()
            .map(|i| match i {
                Item::Folder { id, rooms } if id == folder => Item::Folder { id: id.clone(), rooms: rooms.iter().filter(|r| *r != room).cloned().collect() },
                other => other.clone(),
            })
            .collect()
    } else {
        without(shape, room)
    };
    rest.into_iter()
        .map(|i| match i {
            Item::Folder { id, mut rooms } if id == folder => {
                let at = before.and_then(|b| rooms.iter().position(|r| r == b)).unwrap_or(rooms.len());
                rooms.insert(at, room.into());
                Item::Folder { id, rooms }
            }
            other => other,
        })
        .collect()
}

/// One tile while something is dragged: its id, whether it is a folder, the folder it sits in (None = the rail), its
/// vertical extent, and an open folder's header tile (a closed folder is all tile).
#[derive(Clone, Debug)]
pub struct Hit {
    pub id: String,
    pub folder: bool,
    pub inside: Option<String>,
    pub top: f32,
    pub bottom: f32,
    pub head: Option<(f32, f32)>,
}

/// What a drop there does: a room on a room or a folder makes or joins a folder; else a place on the rail (`into`
/// None) or in a folder, before an item (None = at the end).
#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    Combine(String),
    Place { into: Option<String>, before: Option<String> },
}

/// The dragged tile: its id, whether it is a folder, the folder it is in.
pub struct Source<'a> {
    pub id: &'a str,
    pub folder: bool,
    pub inside: Option<&'a str>,
}

/// Where a drop at height `y` lands (like Discord): the middle half of a tile means "together" (a room on a room makes
/// a folder, on a folder joins it); its top or bottom quarter means "before" or "after" it. Inside an open folder's
/// box, a room is placed among its rooms; out of the box, it is on the rail. `hits` in rail order, without the
/// dragged item.
pub fn drop_intent(source: &Source, y: f32, hits: &[Hit]) -> Option<Intent> {
    let roots: Vec<&Hit> = hits.iter().filter(|h| h.inside.is_none() && h.id != source.id).collect();
    if roots.is_empty() {
        return None;
    }
    let next_root = |id: &str| roots.iter().position(|h| h.id == id).and_then(|i| roots.get(i + 1)).map(|h| h.id.clone());
    let place = |into: Option<&str>, before: Option<String>| Intent::Place { into: into.map(Into::into), before };
    let tile = |hit: &Hit, top: f32, bottom: f32| {
        let at = (y - top) / (bottom - top).max(1.0);
        if !source.folder && (0.25..=0.75).contains(&at) && !(hit.folder && Some(hit.id.as_str()) == source.inside) {
            return Intent::Combine(hit.id.clone());
        }
        place(None, if at < 0.5 { Some(hit.id.clone()) } else { next_root(&hit.id) })
    };
    let Some(block) = roots.iter().find(|h| y >= h.top && y <= h.bottom) else {
        // in a gap: beside the nearest tile
        let d = |h: &Hit| (y - h.top).abs().min((y - h.bottom).abs());
        let nearest = roots.iter().fold(roots[0], |best, h| if d(h) < d(best) { h } else { best });
        return Some(place(None, if y < nearest.top { Some(nearest.id.clone()) } else { next_root(&nearest.id) }));
    };
    let Some((head_top, head_bottom)) = block.head else { return Some(tile(block, block.top, block.bottom)) };
    let members = || hits.iter().filter(|h| h.inside.as_deref() == Some(block.id.as_str()) && h.id != source.id);
    if y <= head_bottom {
        // an open folder's header: the top half is "before the folder", the rest "together" or "first in it"
        let intent = tile(block, head_top, head_bottom);
        if matches!(&intent, Intent::Place { before, .. } if before.as_deref() != Some(block.id.as_str())) && !source.folder {
            return Some(place(Some(&block.id), members().next().map(|h| h.id.clone())));
        }
        return Some(intent);
    }
    if source.folder {
        let before = if y < (block.top + block.bottom) / 2.0 { Some(block.id.clone()) } else { next_root(&block.id) };
        return Some(place(None, before));
    }
    let members: Vec<&Hit> = members().collect();
    if members.is_empty() {
        return Some(place(Some(&block.id), None));
    }
    let mid = |h: &Hit| (h.top + h.bottom) / 2.0;
    let member = members.iter().find(|h| y >= h.top && y <= h.bottom).copied().unwrap_or_else(|| members.iter().fold(members[0], |best, h| if (y - mid(h)).abs() < (y - mid(best)).abs() { h } else { best }));
    let at = members.iter().position(|h| h.id == member.id).unwrap_or(0);
    let before = if y < mid(member) { Some(member.id.clone()) } else { members.get(at + 1).map(|h| h.id.clone()) };
    Some(place(Some(&block.id), before))
}

/// The rail after a drop with this intent. A new folder takes `folder_id`.
pub fn apply(shape: &Shape, id: &str, intent: &Intent, folder_id: &str) -> Shape {
    match intent {
        Intent::Combine(target) => combine(shape, id, target, folder_id),
        Intent::Place { into: None, before } => place_root(shape, id, before.as_deref()),
        Intent::Place { into: Some(f), before } => place_in_folder(shape, id, f, before.as_deref()),
    }
}

/// A place in the same list the item is in already (the rail, or its own folder): shown while dragging. A combine, or
/// a move into or out of a folder, shows on the drop.
pub fn previewable(shape: &Shape, id: &str, intent: Option<&Intent>) -> bool {
    matches!(intent, Some(Intent::Place { into, .. }) if *into == folder_of(shape, id))
}

/// The tints a room or a folder can have (shared/schemas.ts TINTS).
pub const TINTS: [&str; 6] = ["blue", "green", "yellow", "orange", "pink", "purple"];

/// A tint's colour: the DS token `room-tint-*` (web/styles/tailwind.css `--vb-room-tint-*`, the same in both themes).
pub fn tint_color(tint: Option<&str>) -> Option<egui::Color32> {
    let c = &crate::ds::tokens::LIGHT;
    Some(match tint? {
        "blue" => c.room_tint_blue,
        "green" => c.room_tint_green,
        "yellow" => c.room_tint_yellow,
        "orange" => c.room_tint_orange,
        "pink" => c.room_tint_pink,
        "purple" => c.room_tint_purple,
        _ => return None,
    })
}

/// How a room of the rail's root sits on its colour (web AppNavigation `joinsBefore` / `joinsAfter`): neighbours of one
/// known tint share one block; a folder, a room without a colour or another colour ends it. None: no colour, no block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub joins_before: bool,
    pub joins_after: bool,
}

/// The blocks of a list of root items, each by its tint (None: a folder).
pub fn runs(tints: &[Option<&str>]) -> Vec<Option<Run>> {
    let tint = |i: usize| tints.get(i).copied().flatten().filter(|t| TINTS.contains(t));
    let at = |i: usize| {
        let t = tint(i)?;
        Some(Run { joins_before: i > 0 && tint(i - 1) == Some(t), joins_after: tint(i + 1) == Some(t) })
    };
    (0..tints.len()).map(at).collect()
}

/// The space a block adds over its first tile and under its last (`pt-1.5`, `pb-1.5`).
pub const RUN_PAD: f32 = 6.0;

/// A colour's name, in Portuguese (the caller translates it): the swatches' labels (tints.ts tintName).
pub fn tint_name(tint: Option<&str>) -> &'static str {
    match tint {
        Some("blue") => "Azul",
        Some("green") => "Verde",
        Some("yellow") => "Amarelo",
        Some("orange") => "Laranja",
        Some("pink") => "Rosa",
        Some("purple") => "Roxo",
        _ => "Sem cor",
    }
}

/// The name as the server keeps it: one line, no markup characters, at most 40 characters; empty = none.
pub fn clean_name(raw: &str) -> Option<String> {
    let one: String = raw.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !matches!(c, '<' | '>' | '"') && !c.is_control()).collect();
    let s: String = one.trim().chars().take(40).collect();
    (!s.is_empty()).then_some(s)
}

/// The rail's foot with names (thread ed209af5, option B): one row instead of the icons' column. Each button's centre
/// x: grid (Salas da empresa, a company email only), search, guide and new left to right from the tiles' column `col`,
/// 36 apart; the names button (◧) at the row's right end, 28 in from `right`. None: no such button here.
pub fn foot_x(key: &str, corporate: bool, col: f32, right: f32) -> Option<f32> {
    if key == "names" {
        return Some(right - 28.0);
    }
    let left: &[&str] = if corporate { &["grid", "search", "guide", "new"] } else { &["search", "guide", "new"] };
    left.iter().position(|k| *k == key).map(|i| col + 36.0 * i as f32)
}

/// Only icons: from your face's centre at the rail's foot up to the next button's (the 32 pt buttons are 36 apart; your
/// face and its dot take a little more).
pub const ME_STEP: f32 = 40.0;

/// Where you sit at the rail's foot (web AccountRow `rail`, decocms/chat#1632). Only icons: a 36 square on the tiles'
/// column `col`, centred on the foot's line `row_y`, under the buttons. With names: a 44 row across the rail (8 in from
/// `left` and `right`), right over the buttons' row (32 tall, centred on `row_y`), 8 above it.
pub fn me_rect(named: bool, col: f32, left: f32, right: f32, row_y: f32) -> egui::Rect {
    if named {
        egui::Rect::from_min_max(egui::pos2(left + 8.0, row_y - 16.0 - 8.0 - 44.0), egui::pos2(right - 8.0, row_y - 16.0 - 8.0))
    } else {
        egui::Rect::from_center_size(egui::pos2(col, row_y), egui::Vec2::splat(36.0))
    }
}

/// Your online dot's centre: on your face's bottom-right corner (web decocms/chat#1645: the dot sits on the face, never
/// beside it).
pub fn me_dot(face: egui::Rect) -> egui::Pos2 {
    face.right_bottom() - egui::vec2(3.0, 3.0)
}

#[cfg(test)]
mod tests {

    #[test]
    fn you_sit_at_the_rails_foot_clear_of_its_buttons() {
        // the 72 pt rail, its foot line 28 over a 900 pt window's bottom
        let (col, row_y) = (36.0, 872.0);
        let me = me_rect(false, col, 0.0, 72.0, row_y);
        assert_eq!(me.center(), egui::pos2(36.0, 872.0));
        // the button over you (32 tall) ends above your square
        let next = row_y - ME_STEP;
        assert!(next + 16.0 <= me.top());
        // with names: a row across the 232 pt rail, right over the buttons' row and clear of it
        let row = me_rect(true, col, 0.0, 232.0, row_y);
        assert_eq!((row.left(), row.right(), row.height()), (8.0, 224.0, 44.0));
        assert!(row.bottom() < row_y - 16.0);
        assert!(row.bottom() >= row_y - 16.0 - 8.0);
    }

    #[test]
    fn your_dot_is_on_your_faces_corner() {
        // decocms/chat#1645: in WebKit the dot floated left of the tile; here it is drawn from the face's own rect
        let face = egui::Rect::from_center_size(egui::pos2(36.0, 872.0), egui::Vec2::splat(28.0));
        let dot = me_dot(face);
        assert!(dot.x > face.center().x && dot.y > face.center().y, "bottom-right quarter");
        assert!(face.expand(1.0).contains(dot), "on the face, not beside it");
        assert!(face.right_bottom().distance(dot) < 5.0);
    }

    #[test]
    fn the_named_foot_is_one_row_with_the_names_button_at_its_end() {
        // the 232 pt rail (folders.rs WIDE_W) from x 0: the tiles' column at 36
        let (col, right) = (36.0, 232.0);
        assert_eq!(foot_x("search", false, col, right), Some(36.0));
        assert_eq!(foot_x("new", false, col, right), Some(108.0));
        assert_eq!(foot_x("grid", false, col, right), None);
        // a company email: the grid first, the rest one slot right
        assert_eq!(foot_x("grid", true, col, right), Some(36.0));
        assert_eq!(foot_x("new", true, col, right), Some(144.0));
        // ◧ at the right end, clear of the last button (32 pt buttons)
        let names = foot_x("names", true, col, right).unwrap();
        assert_eq!(names, 204.0);
        assert!(names - 16.0 > foot_x("new", true, col, right).unwrap() + 16.0);
    }
    use super::*;

    fn room(id: &str) -> RoomRef {
        RoomRef { room_id: id.into(), title: id.into(), ..Default::default() }
    }

    const NOW: i64 = 1_800_000_000_000;

    fn active(r: &RoomRef) -> bool {
        is_active_room(r, Some("open"), None, NOW)
    }

    #[test]
    fn a_room_with_nothing_going_on_is_quiet() {
        // what an older server sends: no agent_on
        let r: RoomRef = serde_json::from_value(json!({"room_id": "r", "title": "R"})).unwrap();
        assert!(!r.agent_on);
        assert!(!active(&r));
    }

    #[test]
    fn your_agent_on_keeps_it() {
        assert!(active(&RoomRef { agent_on: true, ..room("r") }));
        // /api/me sends a number: 1 is on, 0 is off
        let on: RoomRef = serde_json::from_value(json!({"room_id": "r", "title": "R", "agent_on": 1})).unwrap();
        let off: RoomRef = serde_json::from_value(json!({"room_id": "r", "title": "R", "agent_on": 0})).unwrap();
        assert!(active(&on) && !active(&off));
    }

    #[test]
    fn a_star_keeps_it_and_a_click_wins() {
        let starred = RoomRef { favorite_at: Some(1.0), ..room("r") };
        assert!(active(&starred));
        assert!(!is_active_room(&starred, None, Some(false), NOW), "unstarred a moment ago");
        assert!(is_active_room(&room("r"), None, Some(true), NOW), "starred a moment ago");
    }

    #[test]
    fn news_keeps_it() {
        assert!(active(&RoomRef { unread: Some("human".into()), ..room("r") }));
        assert!(active(&RoomRef { unread: Some("agent".into()), ..room("r") }));
    }

    #[test]
    fn a_mention_or_a_red_number_keeps_it() {
        assert!(active(&RoomRef { waits: 1, ..room("r") }));
    }

    #[test]
    fn a_muted_room_with_news_keeps_it() {
        // "Nada" hides its marks (mute.rs), not its news: the rail keeps it in sight, as the web does
        let with = |unread: Option<&str>, waits: u32| {
            let mut r = RoomRef { unread: unread.map(Into::into), waits, ..room("r") };
            crate::mute::apply(&mut r, crate::mute::Level::Nothing, false);
            assert!(r.unread.is_none() && r.waits == 0, "the marks are hidden");
            r
        };
        assert!(active(&with(Some("human"), 0)));
        assert!(active(&with(Some("agent"), 0)));
        assert!(active(&with(None, 2)));
        assert!(!active(&with(None, 0)), "muted with nothing new: quiet");
        let mentions = {
            let mut r = RoomRef { unread: Some("human".into()), ..room("r") };
            crate::mute::apply(&mut r, crate::mute::Level::Mentions, false);
            r
        };
        assert!(active(&mentions));
    }

    #[test]
    fn the_open_room_is_always_shown() {
        assert!(active(&room("open")));
        assert!(!is_active_room(&room("open"), None, None, NOW));
    }

    #[test]
    fn writing_there_does_not_keep_it() {
        // decocms/chat#1592: posted_at is gone (an older server's field is ignored); opened_at is what counts
        let r: RoomRef = serde_json::from_value(json!({"room_id": "r", "title": "R", "posted_at": NOW})).unwrap();
        assert!(!active(&r));
    }

    #[test]
    fn opened_in_the_last_24_h_keeps_it() {
        // Rafael's case (thread ee29f46e, Pamela msg m7666): a room opened by a link and left stays on the rail
        let at = |ms: i64| RoomRef { opened_at: Some(ms), ..room("r") };
        assert!(active(&at(NOW - 60_000)), "an hour ago, a minute ago: on the rail");
        assert!(active(&at(NOW - RECENT_OPEN_MS + 1)));
        assert!(!active(&at(NOW - RECENT_OPEN_MS)), "24 h ago: quiet");
        assert!(!active(&at(NOW - 3 * RECENT_OPEN_MS)));
        // /api/me sends ms since the epoch, or null for a room you never opened
        let never: RoomRef = serde_json::from_value(json!({"room_id": "r", "title": "R", "opened_at": null})).unwrap();
        assert!(!active(&never));
        let linked: RoomRef =
            serde_json::from_value(json!({"room_id": "r", "title": "R", "opened_at": NOW - 2 * 3_600_000})).unwrap();
        assert!(active(&linked));
        // in a folder it is shown, not behind the "+N"
        let rooms = vec![linked, room("old"), at(NOW - 2 * RECENT_OPEN_MS)];
        let (shown, quiet) = split_quiet(&rooms, active, false);
        assert_eq!(shown.len(), 1);
        assert_eq!(quiet, 2);
    }

    #[test]
    fn a_split_keeps_the_order_and_counts_the_quiet() {
        let rooms = vec![
            room("a"),
            RoomRef { waits: 2, ..room("b") },
            room("c"),
            room("open"),
            RoomRef { agent_on: true, ..room("d") },
            room("e"),
        ];
        let ids = |v: Vec<&RoomRef>| v.into_iter().map(|r| r.room_id.clone()).collect::<Vec<_>>();
        let (shown, quiet) = split_quiet(&rooms, active, false);
        assert_eq!(ids(shown), ["b", "open", "d"]);
        assert_eq!(quiet, 3);
        // expanded: every room in its own place, the chip still counts them (it shows the collapse)
        let (shown, quiet) = split_quiet(&rooms, active, true);
        assert_eq!(ids(shown), ["a", "b", "c", "open", "d", "e"]);
        assert_eq!(quiet, 3);
        // a room that becomes active comes back in its own place, once
        let mut rooms = rooms;
        rooms[2].unread = Some("human".into());
        let (shown, quiet) = split_quiet(&rooms, active, false);
        assert_eq!(ids(shown), ["b", "c", "open", "d"]);
        assert_eq!(quiet, 2);
        // nothing quiet: no chip
        assert_eq!(split_quiet(&rooms[1..2], active, false).1, 0);
    }

    #[test]
    fn loose_quiet_rooms_go_to_outras_salas_folders_stay_and_the_shape_keeps_everything() {
        let shape: Shape = vec![
            Item::Room("a".into()),
            Item::Folder { id: "f".into(), rooms: vec!["x".into(), "y".into()] },
            Item::Room("open".into()),
            Item::Room("b".into()),
        ];
        let items: Vec<&Item> = shape.iter().collect();
        let quiet_ids = ["a", "b", "x", "y"];
        let is_active = |id: &str| !quiet_ids.contains(&id);
        let (shown, quiet) = visible_roots(&items, is_active);
        assert_eq!(shown.iter().map(|i| i.id()).collect::<Vec<_>>(), ["f", "open"]);
        // "Outras salas (2)": the quiet loose rooms in the rail's order, the folder's own stay behind its "+N"
        assert_eq!(quiet, ["a", "b"]);
        // a drop placed among the rooms shown still saves the whole rail: the quiet rooms are not lost
        let next = place_root(&shape, "open", Some("f"));
        assert_eq!(flat(&next), ["a", "open", "x", "y", "b"]);
        assert_eq!(body(&next)["items"].as_array().unwrap().len(), 4);
    }
}
