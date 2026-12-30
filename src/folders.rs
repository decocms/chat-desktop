//! The rail's folders, as the web's (app-navigation/AppNavigation.svelte, RailFolder.svelte, FolderMenu.svelte,
//! RoomMenu.svelte's "Mover para pasta"): the model is rail.rs, this draws it and makes its writes.
//! A folder closed is one 36 pt tile (the first four rooms' icons 2×2, the red number of all its waits, the edge pill
//! when any has news, the green speaker for a call); open, a 48 pt rounded block in sidebar-accent with the folder
//! icon in its colour over its rooms. A click opens or closes it (per device: eframe storage `rail_open`, as the web's
//! localStorage); a double click or F2 (over it) opens its name field beside it; a right click is its menu (Renomear,
//! Cor ›, mark read, Reordenar ›, close all, Excluir with "Desfazer"). Drag a tile (rooms and folders):
//! on another room's middle it makes a folder, on a folder's it joins it, at an edge before/after, out of an open
//! folder's box it leaves it. Writes go as the person (`POST /api/rail` with the whole rail, `POST
//! /api/rail/folders/<id>` for name and colour), drawn at once and settled by /api/me (the server pokes `/realtime` on
//! every write, so other devices and the web follow); a failed save rolls back with the error.

use crate::api::RoomRef;
use crate::ds::input::Input;
use crate::ds::menu::{ContextMenu, Item as MenuItem, Kind, MenuUi};
use crate::ds::{self, radius};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::live_ui;
use crate::mute::Level;
use crate::rail::{self, Hit, Intent, Item, Shape, Source};
use crate::room_menu::{levels_item, levels_menu};
use crate::theme::Palette;
use crate::{App, RAIL_W, avatar};
use crate::ds::tooltip::{DsTooltip, Side, Tip};
use egui::{Color32, Id, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// eframe storage: the folders open on this device.
// ponytail: one list for every account on this device; folder ids are random per person, so they never collide.
pub const OPEN_KEY: &str = "rail_open";
/// eframe storage: the rail shows the rooms' names (Slack's sidebar), per device, every account: a width is the
/// screen's call, not the account's.
pub const WIDE_KEY: &str = "rail_wide";
/// An open folder's block (the folders and the starred rooms, convos.rs), web `rounded-[1.0625rem]`: the inner radius
/// rule, a room tile's 11 (avatar md) + the block's 6 of padding.
pub const OPEN_RADIUS: f32 = 17.0;
/// A room under the one before in an open folder (web `mt-1.5`, `gap-1.5`): a 36 tile + 6, the block's own padding.
pub const FOLDER_STEP: f32 = 42.0;
/// The rail with names: the icon column (RAIL_W) and the names beside it.
pub const WIDE_W: f32 = 232.0;
/// The window the wide rail needs: it, the threads' box and the room's own least (chat 320 + doc 260). Narrower, the
/// rail draws its icons and the person's choice waits for a wider window (the sidebar never closes on its own).
pub const WIDE_MIN_WINDOW: f32 = WIDE_W + crate::place::BOX_COLUMN + 320.0 + 260.0;

/// A rail row's tile centre: the icon column at the row's left (the row's centre while the rail is only icons).
pub(crate) fn column(row: Rect) -> egui::Pos2 {
    pos2(row.left() + RAIL_W / 2.0, row.center().y)
}

/// The rail's width for the person's choice and the window's width.
pub fn rail_width(wide: bool, window: f32) -> f32 {
    if wide && window >= WIDE_MIN_WINDOW { WIDE_W } else { RAIL_W }
}

#[derive(Default)]
pub struct RailUi {
    /// The folders open on this device.
    pub open: HashSet<String>,
    /// The person's choice: names on the rail (⌘⇧D, the rail's foot button).
    pub wide: bool,
    /// The rail's width as drawn this frame (`rail_width`).
    pub width: f32,
    /// A change drawn before the server has it (cleared once /api/me agrees, a failure, or after 10 s, as the web's).
    pub local: Option<(Shape, Instant)>,
    drag: Option<Drag>,
    /// The tiles as drawn on the last frame (drop_intent's input).
    hits: Vec<Hit>,
    /// A folder's name field, open beside it.
    naming: Option<Naming>,
    /// "Excluir pasta" a moment ago: what the notice's "Desfazer" puts back.
    pub(crate) gone: Option<Gone>,
    /// For the probe: the first room standing alone on the rail and the first folder.
    pub first_loose: Option<String>,
    pub first_folder: Option<String>,
    /// The folders whose "+N" is open in this run: their quiet rooms shown. Memory only.
    pub more: HashSet<String>,
}

impl RailUi {
    pub fn new(open: HashSet<String>, wide: bool) -> Self {
        Self { open, wide, width: RAIL_W, ..Default::default() }
    }

    /// Names drawn beside the tiles this frame.
    pub fn named(&self) -> bool {
        self.width > RAIL_W
    }
}

struct Drag {
    id: String,
    folder: bool,
    base: Shape,
    intent: Option<Intent>,
    preview: Option<Shape>,
    /// Where the tile was grabbed, from its top left.
    grab: Vec2,
}

/// The name field (RailFolder's popover): "Renomear pasta", F2, a double click, or a folder just made.
struct Naming {
    id: String,
    text: String,
    /// A folder just made: the rail before it (Esc puts it back) and the colour it was given.
    made: Option<(Shape, String)>,
    /// Ask for the keys (and select the name) on the next frame.
    focus: bool,
    /// The folder's head as drawn on the last frame: the field sits beside it.
    head: Option<Rect>,
}

/// A deleted folder: its rail before, its name and its colour.
pub(crate) struct Gone {
    id: String,
    name: Option<String>,
    tint: Option<String>,
    before: Shape,
}

/// A closed folder's signals as one room's (RailFolder folderSignals): news from people over agents, every wait,
/// everyone in a call; no ✻.
fn signals(rooms: &[&RoomRef]) -> RoomRef {
    let unread = if rooms.iter().any(|r| r.unread.as_deref() == Some("human")) {
        Some("human".into())
    } else if rooms.iter().any(|r| r.unread.is_some()) {
        Some("agent".into())
    } else {
        None
    };
    let mut names: Vec<&str> = vec![];
    for n in rooms.iter().filter_map(|r| r.call.as_deref()).flat_map(|c| c.split(", ")) {
        if !names.contains(&n) {
            names.push(n);
        }
    }
    RoomRef { unread, waits: rooms.iter().map(|r| r.waits).sum(), call: (!names.is_empty()).then(|| names.join(", ")), ..Default::default() }
}

/// Where an open folder's rooms may paint: the block's height (they slide in and out of it while it opens or closes),
/// the rail's whole width. Clipped to the block's 48 pt, each room's marks on the rail's edge (its unread pill, the
/// current bar) were cut off: the web's list is `overflow-visible` once open, so RailPill's `-left-4` shows.
fn folder_clip(block: Rect, outer: Rect) -> Rect {
    Rect::from_x_y_ranges(outer.x_range(), block.y_range()).intersect(outer)
}

/// A quiet room or folder on the rail (mute.rs): the tile dimmed, and the crossed-out bell in a sidebar-coloured disc
/// off its top left corner (the corners' other marks: call top right, number bottom right, ✻ bottom left).
pub(crate) fn quiet_mark(painter: &egui::Painter, tile: Rect, corner: f32, p: &Palette) {
    painter.rect_filled(tile, corner, p.sidebar.gamma_multiply(0.45));
    let c = pos2(tile.left() + 4.0, tile.top() + 4.0);
    painter.circle_filled(c, 8.0, p.sidebar);
    icons::paint(painter, Rect::from_center_size(c, Vec2::splat(11.0)), Icon::BellOff, 11.0, p.muted_fg);
}

/// The tooltip's line for a quiet level.
pub(crate) fn level_note(level: Level) -> String {
    match level {
        Level::All => String::new(),
        Level::Mentions => tr("Notificações: só @menções").into(),
        Level::Nothing => tr("Notificações: nada").into(),
    }
}

/// The "+N" chip (Pamela's design): 36 × 28, in the icon column; in an open folder it takes a slot of its own (the
/// chip and the web's `mt-1.5`, 6 pt, above it, as the folder's rooms: RailQuiet in AppNavigation).
const MORE_W: f32 = 36.0;
const MORE_H: f32 = 28.0;
const MORE_GAP: f32 = 6.0;
const MORE_SLOT: f32 = MORE_H + MORE_GAP;

/// The rail's writes in the order they were asked (tickets): `App::rail_write`.
struct Order {
    state: std::sync::Mutex<(u64, u64, std::collections::BTreeSet<u64>)>, // (next ticket, serving, done ahead of turn)
    turn: std::sync::Condvar,
}

static RAIL_ORDER: Order = Order { state: std::sync::Mutex::new((0, 0, std::collections::BTreeSet::new())), turn: std::sync::Condvar::new() };

impl Order {
    fn take(&self) -> u64 {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.0 += 1;
        s.0 - 1
    }

    /// Waits for this ticket's turn (at most 30 s: a write never blocks the rail for good).
    fn wait(&self, ticket: u64) {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let _ = self.turn.wait_timeout_while(s, Duration::from_secs(30), |s| s.1 < ticket);
    }

    fn done(&self, ticket: u64) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.2.insert(ticket);
        loop {
            let serving = s.1;
            if !s.2.remove(&serving) {
                break;
            }
            s.1 += 1;
        }
        self.turn.notify_all();
    }
}

/// The one name a folder shows everywhere (rail::label: its own, else its first room's), else "Pasta".
fn folder_name(f: Option<&rail::Folder>, first_room: Option<&str>) -> String {
    rail::label(f, first_room).unwrap_or_else(|| tr("Pasta").into())
}

/// What a drop does now, beside the pointer (Pamela's mock "pastas-descoberta"): on a room, on a folder, out of one.
pub(crate) fn drop_hint(intent: Option<&Intent>, from: Option<&str>, is_folder: impl Fn(&str) -> bool, name: impl Fn(&str) -> String) -> Option<(Icon, String)> {
    match intent? {
        Intent::Combine(t) if is_folder(t) => Some((Icon::Folder, trf("Solte para mover para {name}", &[("name", &name(t))]))),
        Intent::Combine(_) => Some((Icon::Plus, tr("Solte para criar uma pasta").into())),
        Intent::Place { into: Some(f), .. } if Some(f.as_str()) != from => Some((Icon::Folder, trf("Solte para mover para {name}", &[("name", &name(f))]))),
        Intent::Place { into: None, .. } => from.map(|f| (Icon::LogOut, trf("Solte para tirar de {name}", &[("name", &name(f))]))),
        _ => None,
    }
}

impl App {
    /// The rail as /api/me has it.
    pub(crate) fn server_shape(&self) -> Shape {
        rail::shape_of(&self.rooms, &self.folders)
    }

    /// The rail as drawn: the drag's preview, else a change not yet saved, else the server's.
    fn rail_shape(&self) -> Shape {
        let d = self.rail_ui.drag.as_ref().and_then(|d| d.preview.clone());
        d.or_else(|| self.rail_ui.local.as_ref().map(|(s, _)| s.clone())).unwrap_or_else(|| self.server_shape())
    }

    /// The rail's list (the rooms and folders under the cube): returns true while a ✻ turns.
    pub(crate) fn rail_list(&mut self, ui: &mut egui::Ui, p: &Palette, star: f32, still: bool) -> bool {
        if self.rail_ui.local.as_ref().is_some_and(|(s, at)| *s == self.server_shape() || at.elapsed() > Duration::from_secs(10)) {
            self.rail_ui.local = None;
        }
        let shape = self.rail_shape();
        let rooms = self.rooms.clone();
        let by_id: HashMap<&str, &RoomRef> = rooms.iter().map(|r| (r.room_id.as_str(), r)).collect();
        let dragging = self.rail_ui.drag.as_ref().map(|d| d.id.clone());
        // what the drop would do: the room or folder it would go into gets an outline
        let into = self.rail_ui.drag.as_ref().and_then(|d| match &d.intent {
            Some(Intent::Combine(t)) => Some(t.clone()),
            Some(Intent::Place { into: Some(f), .. }) if Some(f) != rail::folder_of(&d.base, &d.id).as_ref() => Some(f.clone()),
            _ => None,
        });
        let outline = |ui: &egui::Ui, r: Rect, radius: f32| ui.painter().rect_stroke(r.expand(2.0), radius + 2.0, Stroke::new(2.0, p.foreground), egui::StrokeKind::Outside);
        // the items drawn, and the block of colour each room of the root sits on (rail.rs `runs`)
        let drawn: Vec<&Item> = shape
            .iter()
            .filter(|i| match i {
                Item::Room(id) => by_id.contains_key(id.as_str()),
                Item::Folder { rooms, .. } => rooms.iter().any(|r| by_id.contains_key(r.as_str())),
            })
            .collect();
        // quiet rooms wait behind their folder's "+N" or in "Outras salas (N)" (rail.rs `is_active_room`); the shape keeps them all
        let open_room = self.room_id.clone();
        let stars = self.room_menu.stars.clone();
        let now = crate::live_ui::now_ms();
        let active = |id: &str| by_id.get(id).is_some_and(|r| rail::is_active_room(r, open_room.as_deref(), stars.get(id).copied(), now));
        let (drawn, loose_quiet) = rail::visible_roots(&drawn, active);
        let tints: Vec<Option<&str>> = drawn.iter().map(|i| if let Item::Room(id) = i { by_id.get(id.as_str()).and_then(|r| r.tint.as_deref()) } else { None }).collect();
        let runs = rail::runs(&tints);
        let mut hits = vec![];
        let mut moving = false;
        let (mut first_loose, mut first_folder) = (None, None);
        for (i, item) in drawn.into_iter().enumerate() {
            match item {
                Item::Room(id) => {
                    let Some(r) = by_id.get(id.as_str()) else { continue };
                    let (over, under) = runs[i].map_or((0.0, 0.0), |r| (if r.joins_before { 0.0 } else { rail::RUN_PAD }, if r.joins_after { 0.0 } else { rail::RUN_PAD }));
                    let (full, _) = ui.allocate_exact_size(vec2(self.rail_ui.width, 36.0 + over + under), Sense::hover());
                    let row = Rect::from_min_size(pos2(full.left(), full.top() + over), vec2(full.width(), 36.0));
                    if let (Some(run), Some(c)) = (runs[i], rail::tint_color(r.tint.as_deref())) {
                        // 48 around the icon column, or the named row (as an open folder's block); over the gap to the next
                        let (l, right) = if self.rail_ui.named() { (full.left() + 8.0, full.right() - 8.0) } else { (column(full).x - 24.0, column(full).x + 24.0) };
                        let bottom = full.bottom() + if run.joins_after { ui.spacing().item_spacing.y } else { 0.0 };
                        let (t, b) = (if run.joins_before { 0 } else { 18 }, if run.joins_after { 0 } else { 18 });
                        let block = Rect::from_min_max(pos2(l, full.top()), pos2(right, bottom));
                        ui.painter().rect_filled(block, egui::CornerRadius { nw: t, ne: t, sw: b, se: b }, c.gamma_multiply(0.22));
                        self.hits.insert(format!("rail_tint_{}", r.title), block);
                    }
                    if dragging.as_deref() == Some(id) {
                        continue; // its place, left empty while it follows the pointer
                    }
                    let tile = Rect::from_center_size(column(row), Vec2::splat(36.0));
                    moving |= self.rail_room(ui, r, row, star, still, p);
                    if into.as_deref() == Some(id) {
                        outline(ui, tile, 12.0);
                    }
                    if first_loose.is_none() && self.room_id.as_deref() != Some(id) {
                        first_loose = Some(id.clone());
                        self.hits.insert("rail_loose".into(), tile);
                    }
                    hits.push(Hit { id: id.clone(), folder: false, inside: None, top: tile.top(), bottom: tile.bottom(), head: None });
                }
                Item::Folder { id, rooms: ids } => {
                    let members: Vec<&RoomRef> = ids.iter().filter_map(|i| by_id.get(i.as_str()).copied()).collect();
                    if members.is_empty() {
                        continue;
                    }
                    // open, its active rooms, then "+N" for the quiet ones; closed, the tile sums them all
                    let (shown, quiet) = rail::split_quiet(&members, |r| active(&r.room_id), self.rail_ui.more.contains(id));
                    let open = self.rail_ui.open.contains(id);
                    let t = if still { open as u8 as f32 } else { ui.ctx().animate_bool_with_time(Id::new(("rail_folder_open", id)), open, 0.2) };
                    let chip_h = if quiet > 0 { MORE_SLOT } else { 0.0 };
                    let h = 36.0 + t * (12.0 + FOLDER_STEP * shown.len() as f32 + chip_h);
                    let (row, _) = ui.allocate_exact_size(vec2(self.rail_ui.width, h), Sense::hover());
                    if dragging.as_deref() == Some(id) {
                        continue;
                    }
                    let x = column(row).x;
                    // the open block: 48 around the icon column; with names, the row's width (the name band's)
                    let block = if self.rail_ui.named() {
                        Rect::from_min_max(pos2(row.left() + 8.0, row.top()), pos2(row.right() - 8.0, row.top() + h))
                    } else {
                        Rect::from_min_size(pos2(x - 24.0, row.top()), vec2(48.0, h))
                    };
                    let head = Rect::from_center_size(pos2(x, row.top() + 6.0 * t + 18.0), Vec2::splat(36.0));
                    if t > 0.0 {
                        ui.painter().rect_filled(block, OPEN_RADIUS, p.sidebar_accent.gamma_multiply(t));
                    }
                    let folder = self.folders.iter().find(|f| f.id == *id).cloned();
                    moving |= self.rail_folder_head(ui, id, folder.as_ref(), &members, row.left(), head, open, star, p);
                    if into.as_deref() == Some(id) {
                        outline(ui, if open { block } else { head }, if open { OPEN_RADIUS } else { 12.0 });
                    }
                    if first_folder.is_none() {
                        first_folder = Some(id.clone());
                        self.hits.insert("rail_folder".into(), head);
                    }
                    hits.push(Hit { id: id.clone(), folder: true, inside: None, top: block.top(), bottom: block.bottom(), head: open.then_some((head.top(), head.bottom())) });
                    if t <= 0.0 {
                        continue;
                    }
                    // its rooms, under the head, clipped to the block while it opens or closes
                    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(block));
                    inner.set_clip_rect(folder_clip(block, ui.clip_rect()));
                    inner.set_opacity(t);
                    for (k, r) in shown.iter().enumerate() {
                        let tile = Rect::from_center_size(pos2(x, head.bottom() + 6.0 + 18.0 + FOLDER_STEP * k as f32), Vec2::splat(36.0));
                        if dragging.as_deref() == Some(r.room_id.as_str()) {
                            continue;
                        }
                        let rrow = Rect::from_min_max(pos2(row.left(), tile.top()), pos2(row.right(), tile.bottom()));
                        moving |= self.rail_room(&mut inner, r, rrow, star, still, p);
                        if open {
                            hits.push(Hit { id: r.room_id.clone(), folder: false, inside: Some(id.clone()), top: tile.top(), bottom: tile.bottom(), head: None });
                        }
                    }
                    if quiet > 0 {
                        let chip = Rect::from_center_size(pos2(x, head.bottom() + MORE_GAP + FOLDER_STEP * shown.len() as f32 + MORE_H / 2.0), vec2(MORE_W, MORE_H));
                        let name = folder_name(folder.as_ref(), members.first().map(|r| r.title.as_str()));
                        self.rail_more(&mut inner, Some(id), chip, None, quiet, &format!("rail_more_{name}"), p);
                    }
                }
            }
        }
        if !loose_quiet.is_empty() {
            // web AppNavigation's `looseQuiet`: one "Outras salas (N)" that opens ⌘K with only them, each with "Ligar agent".
            // Its `mt-2.5` is the list's own gap (item_spacing, RAIL_GAP): a space added here left it 20 under the last tile
            let (row, _) = ui.allocate_exact_size(vec2(self.rail_ui.width, MORE_H), Sense::hover());
            let chip = Rect::from_center_size(column(row), vec2(MORE_W, MORE_H));
            // with names, the whole row is the chip's, "Outras salas" beside it (the tooltip's words without the count)
            let named = self.rail_ui.named().then_some(row);
            if self.rail_more(ui, None, chip, named, loose_quiet.len(), "rail_more", p) {
                self.nav.search.open_only(loose_quiet);
            }
        }
        self.rail_ui.hits = hits;
        (self.rail_ui.first_loose, self.rail_ui.first_folder) = (first_loose, first_folder);
        self.rail_drag(ui.ctx(), p);
        self.folder_name_field(ui.ctx(), p);
        moving
    }

    /// The "+N" chip (web RailQuiet.svelte): at the end of an open folder (`folder`), a click shows its quiet rooms in
    /// their places and the chip turns into a muted chevron-up that folds them again; at the end of the loose rooms
    /// (`None`) it is "Outras salas (N)", and true = clicked (the caller opens ⌘K with only them). Folded: a dashed
    /// outline with "+N". `named`: the rail's row when it shows names, the chip's label beside it ("Outras salas").
    #[allow(clippy::too_many_arguments)]
    fn rail_more(&mut self, ui: &mut egui::Ui, folder: Option<&str>, chip: Rect, named: Option<Rect>, quiet: usize, hit: &str, p: &Palette) -> bool {
        let expanded = folder.is_some_and(|f| self.rail_ui.more.contains(f));
        let resp = ui.interact(named.unwrap_or(chip), Id::new(("rail_more", folder.unwrap_or(""))), Sense::click());
        let hover = resp.hovered() && self.rail_ui.drag.is_none();
        let painter = ui.painter();
        if let Some(row) = named {
            live_ui::rail_name(painter, row, Rect::from_center_size(chip.center(), Vec2::splat(36.0)), tr("Outras salas"), false, false, hover, p);
        }
        if expanded {
            painter.rect_filled(chip, radius::CONTROL, if hover { p.muted } else { p.sidebar_accent });
            icons::paint(painter, chip, Icon::ChevronUp, 16.0, p.muted_fg);
        } else {
            // web RailQuiet: `border-dashed border-muted-foreground/50`, no fill, `text-xs font-semibold`; hovered, the border
            // and "+N" in the sidebar's foreground (with names the row's band is the hover too, rail_name)
            let ink = if hover { p.foreground } else { p.muted_fg.gamma_multiply(0.5) };
            crate::agents::dashed_round(painter, chip, radius::CONTROL, Stroke::new(1.0, ink));
            let g = painter.layout_no_wrap(format!("+{quiet}"), ds::font(ds::META, ds::weight::SEMIBOLD), if hover { p.foreground } else { p.muted_fg });
            painter.galley(chip.center() - g.size() / 2.0, g, p.muted_fg);
        }
        self.hits.insert(hit.into(), chip);
        let n = quiet.to_string();
        let tip = if expanded {
            tr("Recolher salas sem atividade").to_string()
        } else if folder.is_none() {
            trf("Outras salas ({n})", &[("n", &n)])
        } else {
            trf(if quiet == 1 { "{n} sala sem atividade" } else { "{n} salas sem atividade" }, &[("n", &n)])
        };
        let resp = if self.rail_ui.drag.is_none() { resp.ds_tooltip_side(&tip, Side::Right, 8.0).on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
        if !resp.clicked() {
            return false;
        }
        if let Some(f) = folder {
            if expanded {
                self.rail_ui.more.remove(f);
            } else {
                self.rail_ui.more.insert(f.into());
            }
        }
        true
    }

    /// One room tile (RailRoom): its icon or marble, the edge marks, its tooltip; a click opens it, a right click is
    /// its menu, a drag moves it. True while its ✻ turns.
    fn rail_room(&mut self, ui: &mut egui::Ui, r: &RoomRef, row: Rect, star: f32, still: bool, p: &Palette) -> bool {
        let tile = Rect::from_center_size(column(row), Vec2::splat(36.0));
        let selected = self.rail_open() == Some(r.room_id.as_str());
        let resp = ui.interact(row, Id::new(("rail_room", &r.room_id)), Sense::click_and_drag());
        self.hits.insert(format!("rail_room_{}", r.title), tile);
        // a muted room's news (its level hid the mark): the tile still shows it has news, the edge pill and the bold name
        // as the web's (it keeps the room among the active ones, rail.rs `is_active_room`); its red number stays hidden
        let unmuted;
        let r = match r.hidden.as_ref().and_then(|h| h.news()) {
            Some(news) if r.unread.is_none() => {
                unmuted = RoomRef { unread: Some(news.to_string()), ..r.clone() };
                &unmuted
            }
            _ => r,
        };
        let named = self.rail_ui.named();
        let painter = ui.painter();
        if named {
            let strong = r.unread.as_deref() == Some("human") || r.waits > 0;
            live_ui::rail_name(painter, row, tile, &r.title, strong && !selected, selected, resp.hovered() && self.rail_ui.drag.is_none(), p);
        }
        if selected && !named {
            crate::place::rail_ring(painter, tile, crate::room_tint::shown(ui.ctx(), r), false, p);
        }
        if avatar::paint_room(ui.ctx(), painter, tile, &r.title, 11.0, r.icon.map(|v| (r.room_id.as_str(), v))) {
            self.hits.insert("rail_icon".into(), tile);
        }
        let level = self.notify.level(&r.room_id);
        if level.quiet() {
            quiet_mark(painter, tile, 11.0, p);
            self.hits.insert(format!("rail_quiet_{}", r.title), tile);
        }
        let turning = live_ui::rail_badges(painter, tile, row.left(), r, selected, star, p, &mut self.hits) && !still;
        if selected {
            let bar = Rect::from_min_size(pos2(row.left(), row.center().y - 12.0), vec2(3.0, 24.0));
            live_ui::rail_mark(painter, bar, p.foreground);
        } else if resp.hovered() && r.unread.is_none() && self.rail_ui.drag.is_none() {
            let bar = Rect::from_min_size(pos2(row.left(), row.center().y - 4.0), vec2(4.0, 8.0));
            live_ui::rail_mark(painter, bar, p.muted_fg);
        }
        let tip = if level.quiet() { format!("{}\n{}", live_ui::rail_tip(r), level_note(level)) } else { live_ui::rail_tip(r) };
        // with its name beside it, a tooltip of the name alone says nothing new
        let resp = if self.rail_ui.drag.is_none() && named && tip == r.title {
            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        } else if self.rail_ui.drag.is_none() { resp.ds_tip(Tip::stack(&tip).side(Side::Right, 8.0)).on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
        if resp.drag_started_by(egui::PointerButton::Primary) {
            self.rail_grab(ui.ctx(), &r.room_id, false, tile);
        }
        if resp.clicked() {
            // its main thread, the room already open too (open_room)
            self.open_room(&r.room_id);
        }
        // right click: the room's menu (room_menu.rs, the web's RoomMenu)
        let held = self.room_menu.held_menu(&r.room_id).then(|| tile.center());
        ContextMenu::new(&resp).kind(Kind::Dropdown).width(crate::room_menu::WIDTH).held(held).show(|m| self.room_menu_items(m, r, false, false, p));
        turning
    }

    /// RoomMenu's "Mover para pasta ›": your folders by name and colour with their rooms (the current one checked, no
    /// action), then "Nova pasta…" and, in a folder, "Remover da pasta". With no folder yet: a muted line, and "Nova
    /// pasta…".
    pub(crate) fn move_menu(&mut self, m: &mut MenuUi, room: &str, p: &Palette) {
        let shape = self.rail_shape();
        let inside = rail::folder_of(&shape, room);
        let mut next = None;
        let folders: Vec<(String, String, Option<String>, usize)> = shape
            .iter()
            .filter_map(|i| match i {
                Item::Folder { id, rooms } if !rooms.is_empty() => {
                    let f = self.folders.iter().find(|f| f.id == *id);
                    let first = self.rooms.iter().find(|r| Some(&r.room_id) == rooms.first()).map(|r| r.title.as_str());
                    Some((id.clone(), folder_name(f, first), f.and_then(|f| f.tint.clone()), rooms.len()))
                }
                _ => None,
            })
            .collect();
        m.label_muted(if folders.is_empty() { tr("Você ainda não tem pastas") } else { tr("Pastas") });
        for (id, name, tint, n) in &folders {
            let color = rail::tint_color(tint.as_deref()).unwrap_or(p.muted_fg);
            let here = inside.as_deref() == Some(id.as_str());
            let item = MenuItem::new(name.clone()).icon(Icon::Folder).icon_color(color);
            let item = if here { item.current(true).enabled(false) } else { item.shortcut(n.to_string()) };
            if m.item(item).clicked() && !here {
                next = Some(rail::move_to_folder(&shape, room, id));
            }
        }
        if !folders.is_empty() {
            m.separator();
        }
        let new = m.item(MenuItem::new(tr("Nova pasta…")).icon(Icon::FolderPlus));
        self.hits.insert("room_menu_new_folder".into(), new.rect);
        if new.clicked() {
            let id = rail::new_folder_id(&crate::random_bytes(11));
            next = Some(rail::new_folder(&shape, room, &id));
        }
        if inside.is_some() && m.item(MenuItem::new(tr("Remover da pasta")).icon(Icon::LogOut)).clicked() {
            next = Some(rail::take_out(&shape, room));
        }
        if let Some(n) = next {
            self.change_rail(n);
        }
    }

    /// RoomMenu's "Reordenar ›": one step up or down (in its folder, or on the rail).
    pub(crate) fn reorder_menu(&mut self, m: &mut MenuUi, id: &str) {
        let shape = self.rail_shape();
        for (label, icon, d) in [("Para cima", Icon::ArrowUp, -1), ("Para baixo", Icon::ArrowDown, 1)] {
            if m.item(MenuItem::new(tr(label)).icon(icon).enabled(rail::can_step(&shape, id, d))).clicked() {
                self.save_rail(rail::step(&shape, id, d));
            }
        }
    }

    /// A folder's head (RailFolder): closed, the tile with its rooms 2×2 and their signals; open, the folder icon in
    /// its colour. A click opens or closes it, a right click is its menu, a drag moves it. True while ✻ turns.
    #[allow(clippy::too_many_arguments)]
    fn rail_folder_head(&mut self, ui: &mut egui::Ui, id: &str, folder: Option<&rail::Folder>, rooms: &[&RoomRef], edge: f32, head: Rect, open: bool, star: f32, p: &Palette) -> bool {
        // with names, the whole row is the head's (its name beside the tile)
        let named = self.rail_ui.named();
        let row = Rect::from_min_max(pos2(edge, head.top()), pos2(edge + self.rail_ui.width, head.bottom()));
        let resp = ui.interact(if named { row } else { head }, Id::new(("rail_folder", id)), Sense::click_and_drag());
        let hover = resp.hovered() && self.rail_ui.drag.is_none();
        let painter = ui.painter();
        let name = folder_name(folder, rooms.first().map(|r| r.title.as_str()));
        if let Some(n) = self.rail_ui.naming.as_mut().filter(|n| n.id == id) {
            n.head = Some(head);
        }
        let sig = signals(rooms);
        let selected = rooms.iter().any(|r| Some(r.room_id.as_str()) == self.rail_open());
        if named {
            // under the tile; open, its rooms carry their own signals and the block is the highlight
            let strong = !open && (sig.unread.as_deref() == Some("human") || sig.waits > 0);
            live_ui::rail_name(painter, row, head, &name, strong, false, hover && !open, p);
        }
        let fill = match (open, hover) {
            (true, true) => p.sidebar,
            (true, false) => Color32::TRANSPARENT,
            (false, true) => p.muted,
            (false, false) => p.sidebar_accent,
        };
        painter.rect_filled(head, 11.0, fill); // the room tiles' avatar md radius
        let level = self.notify.folder_level(id);
        if open {
            let color = rail::tint_color(folder.and_then(|f| f.tint.as_deref())).unwrap_or(p.muted_fg);
            icons::paint(painter, head, Icon::Folder, 20.0, color);
        } else {
            // grid-cols-2 gap-0.5 p-1 of 13 pt marks, radius 4 (the avatar's ~30% of the side), 4 + 13 + 2 + 13 + 4 = 36
            for (k, r) in rooms.iter().take(4).enumerate() {
                let cell = Rect::from_min_size(head.center() + vec2(-14.0 + 15.0 * (k % 2) as f32, -14.0 + 15.0 * (k / 2) as f32), Vec2::splat(13.0));
                avatar::paint_room(ui.ctx(), painter, cell, &r.title, radius::XS, r.icon.map(|v| (r.room_id.as_str(), v)));
            }
            if level.quiet() {
                quiet_mark(painter, head, 12.0, p);
            }
            live_ui::rail_badges(painter, head, edge, &sig, selected, star, p, &mut self.hits);
            if selected {
                let bar = Rect::from_min_size(pos2(edge, head.center().y - 12.0), vec2(3.0, 24.0));
                live_ui::rail_mark(painter, bar, p.foreground);
            }
        }
        let n = rooms.len().to_string();
        let mut details = vec![trf(if rooms.len() == 1 { "{n} sala" } else { "{n} salas" }, &[("n", &n)])];
        if let Some(c) = &sig.call {
            details.push(tr("Na call: {names}").replace("{names}", c));
        }
        if sig.waits > 0 {
            details.push(tr("{n} esperando você").replace("{n}", &sig.waits.to_string()));
        } else if let Some(u) = sig.unread.as_deref() {
            details.push(tr(if u == "human" { "mensagens novas de pessoas" } else { "só agents escreveram" }).into());
        }
        if level.quiet() {
            details.push(level_note(level));
        }
        let resp = if self.rail_ui.drag.is_none() { resp.ds_tip(Tip::new(name.as_str()).meta(details.join(" · ")).side(Side::Right, 8.0).max_width(256.0)).on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
        if resp.drag_started_by(egui::PointerButton::Primary) {
            self.rail_grab(ui.ctx(), id, true, head);
        }
        if resp.clicked() {
            self.set_open(id, !open);
        }
        // a double click (its two clicks still open and close it) or F2 over it: the name field
        let f2 = resp.hovered() && ui.input(|i| i.key_pressed(egui::Key::F2));
        if resp.double_clicked() || f2 {
            self.rename_folder(id);
        }
        self.hits.insert(format!("rail_folder_{name}"), head);
        ContextMenu::new(&resp).kind(Kind::Dropdown).width(crate::room_menu::WIDTH).show(|m| self.folder_menu(m, id, folder, rooms, &sig));
        false
    }

    /// The folder's menu (FolderMenu): Renomear pasta (F2), Cor da pasta ›, Marcar pasta como lida, the desktop's
    /// Notificações ›, Reordenar ›, Fechar todas as pastas, Excluir pasta (red; no confirm: the notice has Desfazer).
    fn folder_menu(&mut self, m: &mut MenuUi, id: &str, folder: Option<&rail::Folder>, rooms: &[&RoomRef], sig: &RoomRef) {
        let news = sig.unread.is_some() || sig.waits > 0 || rooms.iter().any(|r| r.hidden.as_ref().is_some_and(|h| h.any()));
        if m.item(MenuItem::new(tr("Renomear pasta")).icon(Icon::Pencil).shortcut("F2")).clicked() {
            self.rename_folder(id);
        }
        let current = folder.and_then(|f| f.tint.clone()).filter(|t| rail::TINTS.contains(&t.as_str()));
        let swatch = rail::tint_color(current.as_deref()).unwrap_or(m.ui.visuals().weak_text_color());
        let picked = m.submenu(MenuItem::new(tr("Cor da pasta")).icon(Icon::Circle).icon_color(swatch), |m| {
            self.hits.insert("folder_menu_colors".into(), m.ui.max_rect());
            let mut picked = None;
            for t in std::iter::once(None).chain(rail::TINTS.iter().map(|t| Some(*t))) {
                let color = rail::tint_color(t).unwrap_or(m.ui.visuals().weak_text_color());
                if m.item(MenuItem::new(tr(rail::tint_name(t))).icon(Icon::Circle).icon_color(color).current(current.as_deref() == t)).clicked() {
                    picked = Some(t.map(String::from));
                }
            }
            picked
        });
        if let Some(Some(tint)) = picked {
            if tint != current {
                let name = folder.and_then(|f| f.name.clone());
                self.write_folder(id, name, tint);
            }
        }
        if m.item(MenuItem::new(tr("Marcar pasta como lida")).icon(Icon::CircleCheck).enabled(news)).clicked() {
            let ids: Vec<String> = rooms.iter().map(|r| r.room_id.clone()).collect();
            self.person_write("rail_read", ids.join(","), move |pe| {
                for r in &ids {
                    pe.api_post(&format!("/api/books/{r}/read"), json!({}))?;
                }
                Ok(json!({}))
            });
        }
        // the desktop's own: the folder's notification level, its rooms' unless they set their own (mute.rs)
        let level = self.notify.folder_level(id);
        if let Some(Some(level)) = m.submenu(levels_item(level), |m| levels_menu(m, level)) {
            self.notify.set_folder_level(id, level);
            self.apply_levels();
        }
        m.separator();
        m.submenu(MenuItem::new(tr("Reordenar")).icon(Icon::SwitchVertical), |m| self.reorder_menu(m, id));
        if m.item(MenuItem::new(tr("Fechar todas as pastas")).icon(Icon::Shrink).enabled(!self.rail_ui.open.is_empty())).clicked() {
            self.rail_ui.open.clear();
        }
        m.separator();
        let delete = m.item(MenuItem::new(tr("Excluir pasta")).icon(Icon::Trash).destructive());
        self.hits.insert("folder_menu_delete".into(), delete.rect); // probe steps (scripts/screenshots.sh folder-deleted)
        if delete.clicked() {
            self.delete_folder(id, folder, rooms);
        }
    }

    /// "Renomear pasta": the name field beside the folder, with its name selected.
    pub(crate) fn rename_folder(&mut self, id: &str) {
        let text = self.folders.iter().find(|f| f.id == id).and_then(|f| f.name.clone()).unwrap_or_default();
        self.rail_ui.naming = Some(Naming { id: id.into(), text, made: None, focus: true, head: None });
    }

    /// A folder's name and colour (`POST /api/rail/folders/<id>`), shown at once. A folder made a moment ago may not be
    /// on the server yet (its rail write runs on another thread): a 404 is tried again for up to 3 s.
    fn write_folder(&mut self, id: &str, name: Option<String>, tint: Option<String>) {
        if let Some(f) = self.folders.iter_mut().find(|f| f.id == id) {
            (f.name, f.tint) = (name.clone(), tint.clone());
        }
        let (id, body) = (id.to_string(), json!({"name": name, "tint": tint}));
        self.rail_write("rail_folder", format!("{id} {body}"), move |pe| {
            for _ in 0..10 {
                let (status, answer) = pe.api_post_status(&format!("/api/rail/folders/{id}"), body.clone())?;
                match status {
                    200..=299 => return Ok(answer),
                    404 => std::thread::sleep(Duration::from_millis(300)),
                    _ => anyhow::bail!("{status} {answer}"),
                }
            }
            anyhow::bail!("404 no folder")
        });
    }

    /// The rail in a new shape from a drop or a menu: a folder it makes gets its first room's name and the next free
    /// colour at once (never an unnamed folder), opens, and its name field opens empty: Enter keeps the room's name,
    /// Esc takes the folder back.
    pub(crate) fn change_rail(&mut self, next: Shape) {
        let before = self.rail_shape();
        let Some((id, rooms)) = rail::made_folder(&before, &next).map(|(i, r)| (i.to_string(), r.to_vec())) else {
            self.save_rail(next);
            return;
        };
        let name = rooms.first().and_then(|r| self.rooms.iter().find(|x| x.room_id == *r)).and_then(|r| rail::clean_name(&r.title));
        let tint = rail::next_tint(&self.folders).to_string();
        self.folders.push(rail::Folder { id: id.clone(), name: name.clone(), tint: Some(tint.clone()), position: None });
        self.set_open(&id, true);
        self.rail_ui.local = Some((next.clone(), Instant::now()));
        let (rail_body, folder_body) = (rail::body(&next), json!({"name": name, "tint": tint}));
        let fid = id.clone();
        self.rail_write("rail", rail_body.to_string(), move |pe| {
            pe.api_post("/api/rail", rail_body)?;
            pe.api_post(&format!("/api/rail/folders/{fid}"), folder_body)
        });
        self.rail_ui.naming = Some(Naming { id, text: String::new(), made: Some((before, tint)), focus: true, head: None });
    }

    /// "Excluir pasta": its rooms back on the rail in its place and order, the folder gone; the notice offers
    /// "Desfazer" for 5 s.
    fn delete_folder(&mut self, id: &str, folder: Option<&rail::Folder>, rooms: &[&RoomRef]) {
        let before = self.rail_shape();
        let name = folder_name(folder, rooms.first().map(|r| r.title.as_str()));
        let n = rooms.len().to_string();
        self.save_rail(rail::drop_folder(&before, id));
        self.say_undo(if rooms.len() == 1 {
            trf("{name} excluída · 1 sala voltou pro rail", &[("name", &name)])
        } else {
            trf("{name} excluída · {n} salas voltaram pro rail", &[("name", &name), ("n", &n)])
        });
        self.rail_ui.gone = Some(Gone { id: id.into(), name: folder.and_then(|f| f.name.clone()), tint: folder.and_then(|f| f.tint.clone()), before });
    }

    /// The notice's "Desfazer": the rail as it was (the folder's id comes back), then its name and colour.
    pub(crate) fn undo_folder_delete(&mut self, g: Gone) {
        self.rail_ui.local = Some((g.before.clone(), Instant::now()));
        if !self.folders.iter().any(|f| f.id == g.id) {
            self.folders.push(rail::Folder { id: g.id.clone(), name: g.name.clone(), tint: g.tint.clone(), position: None });
        }
        let (rail_body, folder_body, id) = (rail::body(&g.before), json!({"name": g.name, "tint": g.tint}), g.id);
        self.rail_write("rail", rail_body.to_string(), move |pe| {
            pe.api_post("/api/rail", rail_body)?;
            pe.api_post(&format!("/api/rail/folders/{id}"), folder_body)
        });
    }

    pub(crate) fn set_open(&mut self, id: &str, open: bool) {
        if open {
            self.rail_ui.open.insert(id.into());
        } else {
            self.rail_ui.open.remove(id);
        }
    }

    /// A tile's drag began (egui's threshold: a few points of travel with the button down).
    fn rail_grab(&mut self, ctx: &egui::Context, id: &str, folder: bool, tile: Rect) {
        let at = ctx.input(|i| i.pointer.press_origin()).unwrap_or(tile.center());
        self.rail_ui.drag = Some(Drag { id: id.into(), folder, base: self.rail_shape(), intent: None, preview: None, grab: at - tile.min });
    }

    /// While a tile is dragged: where it would land (rail.rs drop_intent on the tiles as drawn), the preview when it
    /// stays in its own list, the tile under the pointer; on release the change is saved, Esc cancels.
    fn rail_drag(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(d) = self.rail_ui.drag.as_mut() else { return };
        let (pos, down, esc) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down(), i.key_pressed(egui::Key::Escape)));
        if esc {
            self.rail_ui.drag = None;
            return;
        }
        if let Some(pos) = pos {
            let inside = rail::folder_of(&d.base, &d.id);
            let source = Source { id: &d.id, folder: d.folder, inside: inside.as_deref() };
            let next = rail::drop_intent(&source, pos.y, &self.rail_ui.hits);
            if rail::previewable(&d.base, &d.id, next.as_ref()) {
                d.preview = next.as_ref().map(|n| rail::apply(&d.base, &d.id, n, &d.id));
            }
            d.intent = next;
            if down {
                // the tile follows the pointer, over everything
                let tile = Rect::from_min_size(pos - d.grab, Vec2::splat(36.0));
                let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::new("rail_drag")));
                if d.folder {
                    painter.rect_filled(tile, radius::XL, p.sidebar_accent);
                    let rooms = rail::rooms_of(&d.base, &d.id).to_vec();
                    for (k, id) in rooms.iter().take(4).enumerate() {
                        let r = self.rooms.iter().find(|r| r.room_id == *id);
                        let cell = Rect::from_min_size(tile.center() + vec2(-14.0 + 16.0 * (k % 2) as f32, -14.0 + 16.0 * (k / 2) as f32), Vec2::splat(12.0));
                        avatar::paint_room(ctx, &painter, cell, r.map_or("", |r| r.title.as_str()), 3.0, r.and_then(|r| r.icon.map(|v| (r.room_id.as_str(), v))));
                    }
                } else if let Some(r) = self.rooms.iter().find(|r| r.room_id == d.id) {
                    avatar::paint_room(ctx, &painter, tile, &r.title, 11.0, r.icon.map(|v| (r.room_id.as_str(), v)));
                }
                // what a drop does now, beside the pointer
                let from = rail::folder_of(&d.base, &d.id);
                let names = |f: &str| {
                    let first = rail::rooms_of(&d.base, f).first().and_then(|r| self.rooms.iter().find(|x| x.room_id == *r)).map(|r| r.title.as_str());
                    folder_name(self.folders.iter().find(|x| x.id == f), first)
                };
                if let Some((icon, text)) = drop_hint(d.intent.as_ref(), from.as_deref(), |t| !rail::rooms_of(&d.base, t).is_empty(), names) {
                    let g = painter.layout_no_wrap(text, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::MEDIUM), p.background);
                    let r = Rect::from_min_size(pos2(pos.x + 16.0, pos.y - (g.size().y + 8.0) / 2.0), vec2(g.size().x + 30.0, g.size().y + 8.0));
                    painter.extend(crate::ds::elevation::outer(r, 6.0, &crate::ds::elevation::SHADOW_LG));
                    painter.rect_filled(r, radius::SM, p.foreground);
                    icons::paint(&painter, Rect::from_center_size(pos2(r.left() + 13.0, r.center().y), Vec2::splat(14.0)), icon, 14.0, p.background);
                    painter.galley(pos2(r.left() + 24.0, r.center().y - g.size().y / 2.0), g, p.background);
                    self.hits.insert("rail_drop_hint".into(), r);
                }
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                ctx.request_repaint();
                return;
            }
        }
        // let go: the change, from the rail as it was when the drag began
        let Some(d) = self.rail_ui.drag.take() else { return };
        let Some(intent) = d.intent else { return };
        let next = rail::apply(&d.base, &d.id, &intent, &rail::new_folder_id(&crate::random_bytes(11)));
        if next != d.base {
            self.change_rail(next);
        }
    }

    /// The whole rail, saved (`POST /api/rail`): drawn at once, settled by /api/me.
    /// A rail or folder write, run after the ones asked before it: each write has its own thread (`person_write`), and
    /// "Excluir" then "Desfazer", or a new folder then Esc, must reach the server in the order they were made.
    fn rail_write(&mut self, kind: &'static str, what: String, f: impl FnOnce(&mut crate::person::Person) -> anyhow::Result<serde_json::Value> + Send + 'static) {
        let ticket = RAIL_ORDER.take();
        if !self.person_write(kind, what, move |pe| {
            RAIL_ORDER.wait(ticket);
            let r = f(pe);
            RAIL_ORDER.done(ticket);
            r
        }) {
            RAIL_ORDER.done(ticket);
        }
    }

    pub(crate) fn save_rail(&mut self, next: Shape) {
        if next == self.rail_shape() && self.rail_ui.drag.is_none() {
            return;
        }
        self.rail_ui.local = Some((next.clone(), Instant::now()));
        let body = rail::body(&next);
        self.rail_write("rail", body.to_string(), move |pe| pe.api_post("/api/rail", body));
    }

    /// A rail write answered (panels.rs nav_frame): read /api/me now (the server also pokes `/realtime`); a failure
    /// rolls the rail back and says why.
    pub(crate) fn rail_wrote(&mut self, kind: &str, r: Result<serde_json::Value, String>) {
        self.nav.busy = false;
        match (kind, r) {
            (_, Ok(_)) => {
                self.tx.send(crate::Cmd::Me).ok();
            }
            ("rail_folder", Err(e)) => {
                // the folder's menu closed: the snackbar says it, the raw words go to the log
                self.warn("Não deu para salvar a pasta.", format!("{kind}: {e}"));
                self.tx.send(crate::Cmd::Me).ok();
            }
            ("rail_read", Err(e)) => {
                eprintln!("error: {kind}: {e}");
                self.tx.send(crate::Cmd::Me).ok();
            }
            (_, Err(e)) => {
                self.rail_ui.local = None;
                // the rail went back to what it was: the snackbar says so (it was never drawn before)
                self.warn("Não deu para salvar a ordem das salas.", format!("{kind}: {e}"));
            }
        }
    }

    /// The name field beside a folder (RailFolder's popover): the name selected, Enter or a click outside saves, Esc
    /// cancels (a folder just made: Esc takes it back, an empty Enter keeps its room's name), 40 characters at most.
    fn folder_name_field(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(mut n) = self.rail_ui.naming.take() else { return };
        // a folder that is gone (deleted elsewhere, Esc'd) closes its field; one not drawn yet waits for its head
        if !self.rail_shape().iter().any(|i| i.id() == n.id) {
            return;
        }
        let Some(head) = n.head else {
            self.rail_ui.naming = Some(n);
            return;
        };
        let rooms = rail::rooms_of(&self.rail_shape(), &n.id).len();
        let tint = n.made.as_ref().map(|(_, t)| t.clone()).or_else(|| self.folders.iter().find(|f| f.id == n.id).and_then(|f| f.tint.clone()));
        let id = egui::Id::new(("folder_name", &n.id));
        let (mut save, mut cancel) = (false, false);
        let area = egui::Area::new(Id::new("folder_name_area")).order(egui::Order::Foreground).fixed_pos(pos2(head.right() + 10.0, head.top() - 6.0)).show(ctx, |ui| {
            egui::Frame::NONE.fill(p.popover).stroke(Stroke::new(1.0, p.border)).corner_radius(radius::SURFACE).inner_margin(6.0).show(ui, |ui| {
                ui.set_width(244.0);
                ui.spacing_mut().item_spacing.y = 6.0;
                if n.text.chars().count() > 40 {
                    n.text = n.text.chars().take(40).collect();
                }
                let out = Input::new(&mut n.text).hint(tr("Nome da pasta")).id(id).show(ui);
                let r = out.response.response;
                let color = rail::tint_color(tint.as_deref()).unwrap_or(p.muted_fg);
                icons::paint(ui.painter(), Rect::from_center_size(pos2(r.rect.right() - 16.0, r.rect.center().y), Vec2::splat(16.0)), Icon::Folder, 16.0, color);
                self.hits.insert("folder_name".into(), r.rect);
                if std::mem::take(&mut n.focus) {
                    r.request_focus();
                    if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) {
                        let end = egui::text::CCursor::new(n.text.chars().count());
                        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
                        st.store(ui.ctx(), id);
                    }
                }
                let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
                if esc {
                    cancel = true;
                } else if r.lost_focus() || (enter && r.has_focus()) {
                    save = true;
                }
                let made = n.made.is_some();
                let n_rooms = rooms.to_string();
                let mut hint = format!("Enter {} · Esc {}", tr(if made { "criar" } else { "salvar" }), tr(if made { "desfazer" } else { "cancelar" }));
                if !made {
                    hint = format!("{hint} · {}", trf(if rooms == 1 { "{n} sala" } else { "{n} salas" }, &[("n", &n_rooms)]));
                }
                ui.label(egui::RichText::new(hint).font(ds::font(crate::ds::text::XS.size, ds::weight::REGULAR)).color(p.muted_fg));
            });
        });
        self.hits.insert("folder_name_field".into(), area.response.rect);
        if cancel {
            if let Some((before, _)) = n.made {
                self.save_rail(before);
            }
            return;
        }
        if save {
            let Some(name) = rail::clean_name(&n.text) else { return }; // empty: the name it has (a new one: its room's)
            let folder = self.folders.iter().find(|f| f.id == n.id).cloned();
            if n.made.is_none() && folder.as_ref().and_then(|f| f.name.as_deref()) == Some(name.as_str()) {
                return;
            }
            self.write_folder(&n.id, Some(name), tint);
            return;
        }
        self.rail_ui.naming = Some(n);
    }

    /// /api/me's folders (`DECO_RAIL_OPEN=all`: scripted runs draw them all open).
    pub(crate) fn folders_arrived(&mut self, folders: Vec<rail::Folder>) {
        if std::env::var("DECO_RAIL_OPEN").as_deref() == Ok("all") {
            self.rail_ui.open.extend(folders.iter().map(|f| f.id.clone()));
        }
        self.folders = folders;
    }
}
