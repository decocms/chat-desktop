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

/// A room out of its folder ("Tirar da pasta"): it stands alone right after the folder.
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

/// A tint's colour (web/styles/tailwind.css `--vb-room-tint-*`, oklch → sRGB; the same in both themes).
pub fn tint_color(tint: Option<&str>) -> Option<egui::Color32> {
    let hex = |v: u32| egui::Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
    Some(hex(match tint? {
        "blue" => 0x1e85d4,
        "green" => 0x269e5f,
        "yellow" => 0xdcbc33,
        "orange" => 0xe4762c,
        "pink" => 0xdb589e,
        "purple" => 0x8b5dce,
        _ => return None,
    }))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn room(id: &str, position: f64, folder: Option<&str>) -> RoomRef {
        RoomRef { room_id: id.into(), title: id.into(), position: Some(position), rail_folder: folder.map(Into::into), ..Default::default() }
    }
    fn folder(id: &str, position: f64) -> Folder {
        Folder { id: id.into(), position: Some(position), ..Default::default() }
    }
    fn r(id: &str) -> Item {
        Item::Room(id.into())
    }
    fn f(id: &str, rooms: &[&str]) -> Item {
        Item::Folder { id: id.into(), rooms: rooms.iter().map(|s| s.to_string()).collect() }
    }

    /// The rail as /api/me gives it (saveRail's positions: a folder, then its rooms), and from the raw JSON.
    #[test]
    fn shape_from_api_me() {
        let me: Value = serde_json::from_str(
            r#"{"books":[{"id":"a","position":0},{"id":"b","position":2,"rail_folder":"fabcdefg"},{"id":"c","position":3,"rail_folder":"fabcdefg"},{"id":"d","position":4,"rail_folder":"fgone123"},{"id":"e","position":null}],
                "folders":[{"id":"fabcdefg","name":"Clientes","tint":"blue","position":1},{"id":"fempty12","name":null,"tint":null,"position":9}]}"#,
        )
        .unwrap();
        let folders: Vec<Folder> = serde_json::from_value(me["folders"].clone()).unwrap();
        assert_eq!(folders[0].name.as_deref(), Some("Clientes"));
        let rooms: Vec<RoomRef> = me["books"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| RoomRef { room_id: b["id"].as_str().unwrap().into(), position: b["position"].as_f64(), rail_folder: b["rail_folder"].as_str().map(Into::into), ..Default::default() })
            .collect();
        // a room whose folder is gone stands alone; an empty folder is not drawn; no position = last
        assert_eq!(shape_of(&rooms, &folders), vec![r("a"), f("fabcdefg", &["b", "c"]), r("d"), r("e")]);
        assert_eq!(flat(&shape_of(&rooms, &folders)), ["a", "b", "c", "d", "e"]);
        // no folders at all: the rail exactly as before
        assert_eq!(shape_of(&rooms, &[]), vec![r("a"), r("b"), r("c"), r("d"), r("e")]);
    }

    #[test]
    fn folder_without_position_sits_at_its_first_room() {
        let rooms = [room("a", 0.0, None), room("b", 5.0, Some("fxxxxxx1")), room("c", 9.0, None)];
        let folders = [Folder { id: "fxxxxxx1".into(), ..Default::default() }];
        assert_eq!(shape_of(&rooms, &folders), vec![r("a"), f("fxxxxxx1", &["b"]), r("c")]);
        // with a position, the folder sits there
        assert_eq!(shape_of(&rooms, &[folder("fxxxxxx1", 10.0)]), vec![r("a"), r("c"), f("fxxxxxx1", &["b"])]);
    }

    #[test]
    fn body_is_what_post_api_rail_takes() {
        let s = vec![r("a"), f("fabcdefg", &["b", "c"])];
        assert_eq!(body(&s), json!({"items": [{"room": "a"}, {"folder": "fabcdefg", "rooms": ["b", "c"]}]}));
    }

    #[test]
    fn combine_makes_joins_and_dissolves() {
        let s = vec![r("a"), r("b"), r("c")];
        // a room on a room: a new folder in the target's place, the target first
        let s1 = combine(&s, "c", "a", "fnew0001");
        assert_eq!(s1, vec![f("fnew0001", &["a", "c"]), r("b")]);
        // on a folder: joins it, last
        let s2 = combine(&s1, "b", "fnew0001", "fzzzzzz1");
        assert_eq!(s2, vec![f("fnew0001", &["a", "c", "b"])]);
        // on the folder it is in, or on itself: nothing
        assert_eq!(combine(&s2, "b", "fnew0001", "fz"), s2);
        assert_eq!(combine(&s, "a", "a", "fz"), s);
        // a room in a two-room folder dropped on the other: the folder dissolves, a new one with both
        let s3 = combine(&vec![f("fold0001", &["a", "b"]), r("c")], "a", "b", "fnew0002");
        assert_eq!(s3, vec![f("fnew0002", &["b", "a"]), r("c")]);
        // onto a room inside a folder: joins that folder right after it
        assert_eq!(combine(&vec![f("fold0001", &["a", "b"]), r("c")], "c", "a", "fz"), vec![f("fold0001", &["a", "c", "b"])]);
    }

    #[test]
    fn menu_moves() {
        let s = vec![r("a"), f("fold0001", &["b", "c"]), r("d")];
        // a folder left with one room dissolves into it; the room taken out stands right after
        assert_eq!(take_out(&s, "b"), vec![r("a"), r("c"), r("b"), r("d")]);
        assert_eq!(move_to_folder(&s, "d", "fold0001"), vec![r("a"), f("fold0001", &["b", "c", "d"])]);
        assert_eq!(new_folder(&s, "a", "fnew0001"), vec![f("fnew0001", &["a"]), f("fold0001", &["b", "c"]), r("d")]);
        assert_eq!(new_folder(&s, "b", "fnew0001"), vec![r("a"), r("c"), f("fnew0001", &["b"]), r("d")]);
        assert_eq!(step(&s, "fold0001", -1), vec![f("fold0001", &["b", "c"]), r("a"), r("d")]);
        assert_eq!(step(&s, "c", -1), vec![r("a"), f("fold0001", &["c", "b"]), r("d")]);
        assert!(!can_step(&s, "a", -1) && !can_step(&s, "c", 1) && can_step(&s, "d", -1));
        assert_eq!(step(&s, "a", -1), s);
    }

    #[test]
    fn places() {
        let s = vec![r("a"), f("fold0001", &["b", "c"]), r("d")];
        assert_eq!(place_root(&s, "d", Some("a")), vec![r("d"), r("a"), f("fold0001", &["b", "c"])]);
        assert_eq!(place_root(&s, "fold0001", None), vec![r("a"), r("d"), f("fold0001", &["b", "c"])]);
        // out of its folder before the folder: the folder dissolved, its last room is the anchor
        assert_eq!(place_root(&s, "b", Some("fold0001")), vec![r("a"), r("b"), r("c"), r("d")]);
        assert_eq!(place_in_folder(&s, "a", "fold0001", Some("c")), vec![f("fold0001", &["b", "a", "c"]), r("d")]);
        assert_eq!(place_in_folder(&s, "c", "fold0001", Some("b")), vec![r("a"), f("fold0001", &["c", "b"]), r("d")]);
        assert_eq!(place_in_folder(&s, "a", "nofolder", None), s);
    }

    fn hit(id: &str, top: f32, inside: Option<&str>) -> Hit {
        Hit { id: id.into(), folder: id.starts_with('f'), inside: inside.map(Into::into), top, bottom: top + 36.0, head: None }
    }

    #[test]
    fn drop_intents() {
        // a(0..36) fold(46..82, closed) d(92..128)
        let hits = [hit("a", 0.0, None), hit("fold0001", 46.0, None), hit("d", 92.0, None)];
        let src = Source { id: "x", folder: false, inside: None };
        assert_eq!(drop_intent(&src, 64.0, &hits), Some(Intent::Combine("fold0001".into())));
        assert_eq!(drop_intent(&src, 48.0, &hits), Some(Intent::Place { into: None, before: Some("fold0001".into()) }));
        assert_eq!(drop_intent(&src, 80.0, &hits), Some(Intent::Place { into: None, before: Some("d".into()) }));
        assert_eq!(drop_intent(&src, 200.0, &hits), Some(Intent::Place { into: None, before: None }));
        // a folder never combines
        let fsrc = Source { id: "fother01", folder: true, inside: None };
        assert_eq!(drop_intent(&fsrc, 18.0, &hits), Some(Intent::Place { into: None, before: Some("fold0001".into()) }));
        // an open folder: head 46..82, members b (92..128), c (138..174), box to 180
        let mut open = hit("fold0001", 46.0, None);
        open.bottom = 180.0;
        open.head = Some((46.0, 82.0));
        let hits = [hit("a", 0.0, None), open, hit("b", 92.0, Some("fold0001")), hit("c", 138.0, Some("fold0001"))];
        assert_eq!(drop_intent(&src, 100.0, &hits), Some(Intent::Place { into: Some("fold0001".into()), before: Some("b".into()) }));
        assert_eq!(drop_intent(&src, 170.0, &hits), Some(Intent::Place { into: Some("fold0001".into()), before: None }));
        assert_eq!(drop_intent(&src, 80.0, &hits), Some(Intent::Place { into: Some("fold0001".into()), before: Some("b".into()) }));
        assert_eq!(drop_intent(&src, 64.0, &hits), Some(Intent::Combine("fold0001".into())));
        // a room of that folder over its head's middle: not "together" with its own folder, first in it
        let own = Source { id: "c", folder: false, inside: Some("fold0001") };
        assert_eq!(drop_intent(&own, 70.0, &hits), Some(Intent::Place { into: Some("fold0001".into()), before: Some("b".into()) }));
    }

    #[test]
    fn invariants_after_any_change() {
        // whatever the moves, every room once, no empty folder, ids of the server's form
        let s0 = vec![r("a"), r("b"), r("c"), r("d"), r("e")];
        let id = new_folder_id(&[7, 200, 33, 1, 99, 250, 5, 12, 0, 35, 71]);
        assert!(id.len() == 12 && id.starts_with('f') && id[1..].chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()));
        let mut s = combine(&s0, "b", "a", &id);
        s = combine(&s, "e", &id, "fz000001");
        s = place_in_folder(&s, "d", &id, Some("a"));
        s = take_out(&s, "a");
        s = step(&s, &id, 1);
        s = place_root(&s, "b", None);
        let mut all = flat(&s);
        all.sort();
        assert_eq!(all, ["a", "b", "c", "d", "e"]);
        assert!(s.iter().all(|i| !matches!(i, Item::Folder { rooms, .. } if rooms.is_empty())));
        assert!(previewable(&s0, "a", Some(&Intent::Place { into: None, before: None })));
        assert!(!previewable(&s0, "a", Some(&Intent::Combine("b".into()))));
    }

    #[test]
    fn names_and_tints() {
        assert_eq!(clean_name("  Meus   <clientes>\n\"bons\" "), Some("Meus clientes bons".into()));
        assert_eq!(clean_name("   "), None);
        assert_eq!(clean_name(&"x".repeat(60)).unwrap().len(), 40);
        assert!(tint_color(Some("blue")).is_some() && tint_color(Some("teal")).is_none() && tint_color(None).is_none());
    }

    #[test]
    fn neighbours_of_one_colour_share_a_block() {
        let run = |joins_before, joins_after| Some(Run { joins_before, joins_after });
        // blue, blue, green, no colour, an unknown colour, blue, a folder, blue
        let tints = [Some("blue"), Some("blue"), Some("green"), None, Some("teal"), Some("blue"), None, Some("blue")];
        assert_eq!(runs(&tints), [run(false, true), run(true, false), run(false, false), None, None, run(false, false), None, run(false, false)]);
        assert_eq!(runs(&[Some("pink"); 3]), [run(false, true), run(true, true), run(true, false)]);
        assert!(runs(&[]).is_empty());
    }
}
