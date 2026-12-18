//! The rail's folders, as the web's (app-navigation/AppNavigation.svelte, RailFolder.svelte, FolderMenu.svelte,
//! FolderSettings.svelte, RoomMenu.svelte's Mover): the model is rail.rs, this draws it and makes its writes.
//! A folder closed is one 36 pt tile (the first four rooms' icons 2×2, the red number of all its waits, the edge pill
//! when any has news, the green speaker for a call); open, a 48 pt rounded block in sidebar-accent with the folder
//! icon in its colour over its rooms. A click opens or closes it (per device: eframe storage `rail_open`, as the web's
//! localStorage); a right click is its menu (mark read, settings, move, close all). Drag a tile (rooms and folders):
//! on another room's middle it makes a folder, on a folder's it joins it, at an edge before/after, out of an open
//! folder's box it leaves it. Writes go as the person (`POST /api/rail` with the whole rail, `POST
//! /api/rail/folders/<id>` for name and colour), drawn at once and settled by /api/me (the server pokes `/realtime` on
//! every write, so other devices and the web follow); a failed save rolls back with the error.

use crate::api::RoomRef;
use crate::ds::dialog::{self, Dialog};
use crate::ds::input;
use crate::ds::menu::{ContextMenu, Item as MenuItem, Kind, MenuUi};
use crate::ds::{self, radius};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::live_ui;
use crate::mute::Level;
use crate::rail::{self, Hit, Intent, Item, Shape, Source};
use crate::room_menu::{levels_item, levels_menu};
use crate::theme::Palette;
use crate::{App, RAIL_W, View, avatar};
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
/// The rail with names: the icon column (RAIL_W) and the names beside it.
pub const WIDE_W: f32 = 232.0;
/// The window the wide rail needs: it, the 272 sidebar and the room's own least (chat 320 + doc 260). Narrower, the
/// rail draws its icons and the person's choice waits for a wider window (the sidebar never closes on its own).
pub const WIDE_MIN_WINDOW: f32 = WIDE_W + 272.0 + 320.0 + 260.0;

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
    /// "Configurações da pasta" open: (folder, name, tint, saving, error).
    settings: Option<Settings>,
    /// For the probe: the first room standing alone on the rail and the first folder.
    pub first_loose: Option<String>,
    pub first_folder: Option<String>,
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

struct Settings {
    id: String,
    name: String,
    tint: Option<String>,
    busy: bool,
    error: Option<String>,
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

fn folder_name(f: Option<&rail::Folder>) -> String {
    f.and_then(|f| f.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| tr("Pasta").into())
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
                    let open = self.rail_ui.open.contains(id);
                    let t = if still { open as u8 as f32 } else { ui.ctx().animate_bool_with_time(Id::new(("rail_folder_open", id)), open, 0.2) };
                    let h = 36.0 + t * (12.0 + 46.0 * members.len() as f32);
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
                        ui.painter().rect_filled(block, radius::SURFACE, p.sidebar_accent.gamma_multiply(t));
                    }
                    let folder = self.folders.iter().find(|f| f.id == *id).cloned();
                    moving |= self.rail_folder_head(ui, id, folder.as_ref(), &members, row.left(), head, open, star, p);
                    if into.as_deref() == Some(id) {
                        outline(ui, if open { block } else { head }, if open { 16.0 } else { 12.0 });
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
                    for (k, r) in members.iter().enumerate() {
                        let tile = Rect::from_center_size(pos2(x, head.bottom() + 28.0 + 46.0 * k as f32), Vec2::splat(36.0));
                        if dragging.as_deref() == Some(r.room_id.as_str()) {
                            continue;
                        }
                        let rrow = Rect::from_min_max(pos2(row.left(), tile.top()), pos2(row.right(), tile.bottom()));
                        moving |= self.rail_room(&mut inner, r, rrow, star, still, p);
                        if open {
                            hits.push(Hit { id: r.room_id.clone(), folder: false, inside: Some(id.clone()), top: tile.top(), bottom: tile.bottom(), head: None });
                        }
                    }
                }
            }
        }
        self.rail_ui.hits = hits;
        (self.rail_ui.first_loose, self.rail_ui.first_folder) = (first_loose, first_folder);
        self.rail_drag(ui.ctx(), p);
        self.folder_settings(ui.ctx(), p);
        moving
    }

    /// One room tile (RailRoom): its icon or marble, the edge marks, its tooltip; a click opens it, a right click is
    /// its menu, a drag moves it. True while its ✻ turns.
    fn rail_room(&mut self, ui: &mut egui::Ui, r: &RoomRef, row: Rect, star: f32, still: bool, p: &Palette) -> bool {
        let tile = Rect::from_center_size(column(row), Vec2::splat(36.0));
        let selected = !self.nav.home && self.room_id.as_deref() == Some(&r.room_id);
        let resp = ui.interact(row, Id::new(("rail_room", &r.room_id)), Sense::click_and_drag());
        self.hits.insert(format!("rail_room_{}", r.title), tile);
        let named = self.rail_ui.named();
        let painter = ui.painter();
        if named {
            let strong = r.unread.as_deref() == Some("human") || r.waits > 0;
            live_ui::rail_name(painter, row, tile, &r.title, strong && !selected, selected, resp.hovered() && self.rail_ui.drag.is_none(), p);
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
            // the room already open: back to its main thread (out of the epic on screen)
            let same = self.room_id.as_deref() == Some(r.room_id.as_str()) && !self.nav.home;
            self.open_room(&r.room_id);
            if same {
                self.go(View::Main);
            }
        }
        // right click: the room's menu (room_menu.rs, the web's RoomMenu)
        let held = self.room_menu.held_menu(&r.room_id).then(|| tile.center());
        ContextMenu::new(&resp).kind(Kind::Dropdown).width(crate::room_menu::WIDTH).held(held).show(|m| self.room_menu_items(m, r, false, false, p));
        turning
    }

    /// RoomMenu's Mover: up, down, into one of your folders, a new folder, out of its folder.
    pub(crate) fn move_menu(&mut self, m: &mut MenuUi, room: &str, p: &Palette) {
        let shape = self.rail_shape();
        let inside = rail::folder_of(&shape, room);
        let mut next = None;
        if m.item(MenuItem::new(tr("Para cima")).icon(Icon::ArrowUp).enabled(rail::can_step(&shape, room, -1))).clicked() {
            next = Some(rail::step(&shape, room, -1));
        }
        if m.item(MenuItem::new(tr("Para baixo")).icon(Icon::ArrowDown).enabled(rail::can_step(&shape, room, 1))).clicked() {
            next = Some(rail::step(&shape, room, 1));
        }
        m.separator();
        for f in self.folders.clone().iter().filter(|f| Some(&f.id) != inside.as_ref() && rail::rooms_of(&shape, &f.id).len() > 0) {
            let color = rail::tint_color(f.tint.as_deref()).unwrap_or(p.muted_fg);
            if m.item(MenuItem::new(folder_name(Some(f))).icon(Icon::Folder).icon_color(color)).clicked() {
                next = Some(rail::move_to_folder(&shape, room, &f.id));
            }
        }
        if m.item(MenuItem::new(tr("Nova pasta")).icon(Icon::FolderPlus)).clicked() {
            let id = rail::new_folder_id(&crate::random_bytes(11));
            self.set_open(&id, true);
            next = Some(rail::new_folder(&shape, room, &id));
        }
        if inside.is_some() && m.item(MenuItem::new(tr("Tirar da pasta")).icon(Icon::LogOut)).clicked() {
            next = Some(rail::take_out(&shape, room));
        }
        if let Some(n) = next {
            self.save_rail(n);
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
        let name = folder_name(folder);
        let sig = signals(rooms);
        let selected = !self.nav.home && rooms.iter().any(|r| Some(r.room_id.as_str()) == self.room_id.as_deref());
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
        painter.rect_filled(head, 12.0, fill);
        let level = self.notify.folder_level(id);
        if open {
            let color = rail::tint_color(folder.and_then(|f| f.tint.as_deref())).unwrap_or(p.muted_fg);
            icons::paint(painter, head, Icon::Folder, 20.0, color);
        } else {
            // grid-cols-2 gap-1 p-1 of 12 pt marks (RoomMark 3xs), centred in the tile
            for (k, r) in rooms.iter().take(4).enumerate() {
                let cell = Rect::from_min_size(head.center() + vec2(-14.0 + 16.0 * (k % 2) as f32, -14.0 + 16.0 * (k / 2) as f32), Vec2::splat(12.0));
                avatar::paint_room(ui.ctx(), painter, cell, &r.title, 3.0, r.icon.map(|v| (r.room_id.as_str(), v)));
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
        ContextMenu::new(&resp).kind(Kind::Dropdown).width(crate::room_menu::WIDTH).show(|m| self.folder_menu(m, id, folder, rooms, &sig));
        false
    }

    /// The folder's menu (FolderMenu): mark all its rooms read, its settings, move it, close every folder.
    fn folder_menu(&mut self, m: &mut MenuUi, id: &str, folder: Option<&rail::Folder>, rooms: &[&RoomRef], sig: &RoomRef) {
        let news = sig.unread.is_some() || sig.waits > 0 || rooms.iter().any(|r| r.hidden.as_ref().is_some_and(|h| h.any()));
        if m.item(MenuItem::new(tr("Marcar pasta como lida")).icon(Icon::CircleCheck).enabled(news)).clicked() {
            let ids: Vec<String> = rooms.iter().map(|r| r.room_id.clone()).collect();
            self.person_write("rail_read", ids.join(","), move |pe| {
                for r in &ids {
                    pe.api_post(&format!("/api/books/{r}/read"), json!({}))?;
                }
                Ok(json!({}))
            });
        }
        m.separator();
        let settings = m.item(MenuItem::new(tr("Configurações da pasta…")).icon(Icon::Settings));
        self.hits.insert("folder_menu_settings".into(), settings.rect);
        if settings.clicked() {
            self.rail_ui.settings = Some(Settings {
                id: id.into(),
                name: folder.and_then(|f| f.name.clone()).unwrap_or_default(),
                tint: folder.and_then(|f| f.tint.clone()).filter(|t| rail::TINTS.contains(&t.as_str())),
                busy: false,
                error: None,
            });
        }
        // the desktop's own: the folder's notification level, its rooms' unless they set their own (mute.rs)
        let current = self.notify.folder_level(id);
        if let Some(Some(level)) = m.submenu(levels_item(current), |m| levels_menu(m, current)) {
            self.notify.set_folder_level(id, level);
            self.apply_levels();
        }
        let shape = self.rail_shape();
        m.submenu(MenuItem::new(tr("Mover")).icon(Icon::SwitchVertical), |m| {
            for (label, icon, d) in [("Para cima", Icon::ArrowUp, -1), ("Para baixo", Icon::ArrowDown, 1)] {
                if m.item(MenuItem::new(tr(label)).icon(icon).enabled(rail::can_step(&shape, id, d))).clicked() {
                    self.save_rail(rail::step(&shape, id, d));
                }
            }
        });
        m.separator();
        if m.item(MenuItem::new(tr("Fechar todas as pastas")).icon(Icon::Shrink).enabled(!self.rail_ui.open.is_empty())).clicked() {
            self.rail_ui.open.clear();
        }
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
                    painter.rect_filled(tile, 12.0, p.sidebar_accent);
                    let rooms = rail::rooms_of(&d.base, &d.id).to_vec();
                    for (k, id) in rooms.iter().take(4).enumerate() {
                        let r = self.rooms.iter().find(|r| r.room_id == *id);
                        let cell = Rect::from_min_size(tile.center() + vec2(-14.0 + 16.0 * (k % 2) as f32, -14.0 + 16.0 * (k / 2) as f32), Vec2::splat(12.0));
                        avatar::paint_room(ctx, &painter, cell, r.map_or("", |r| r.title.as_str()), 3.0, r.and_then(|r| r.icon.map(|v| (r.room_id.as_str(), v))));
                    }
                } else if let Some(r) = self.rooms.iter().find(|r| r.room_id == d.id) {
                    avatar::paint_room(ctx, &painter, tile, &r.title, 11.0, r.icon.map(|v| (r.room_id.as_str(), v)));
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
            self.save_rail(next);
        }
    }

    /// The whole rail, saved (`POST /api/rail`): drawn at once, settled by /api/me.
    pub(crate) fn save_rail(&mut self, next: Shape) {
        if next == self.rail_shape() && self.rail_ui.drag.is_none() {
            return;
        }
        self.rail_ui.local = Some((next.clone(), Instant::now()));
        let body = rail::body(&next);
        self.person_write("rail", body.to_string(), move |pe| pe.api_post("/api/rail", body));
    }

    /// A rail write answered (panels.rs nav_frame): read /api/me now (the server also pokes `/realtime`); a failure
    /// rolls the rail back and says why.
    pub(crate) fn rail_wrote(&mut self, kind: &str, r: Result<serde_json::Value, String>) {
        self.nav.busy = false;
        match (kind, r) {
            (_, Ok(_)) => {
                if let Some(s) = self.rail_ui.settings.take_if(|s| s.busy && kind == "rail_folder") {
                    if let Some(f) = self.folders.iter_mut().find(|f| f.id == s.id) {
                        (f.name, f.tint) = (rail::clean_name(&s.name), s.tint);
                    }
                }
                self.tx.send(crate::Cmd::Me).ok();
            }
            ("rail_folder", Err(e)) => {
                if let Some(s) = self.rail_ui.settings.as_mut() {
                    (s.busy, s.error) = (false, Some(trf("Não deu pra salvar a pasta: {e}", &[("e", &e)])));
                }
            }
            ("rail_read", Err(e)) => {
                eprintln!("error: {kind}: {e}");
                self.tx.send(crate::Cmd::Me).ok();
            }
            (_, Err(e)) => {
                eprintln!("error: {kind}: {e}");
                self.rail_ui.local = None;
                self.error = Some(trf("Não deu pra salvar o rail: {e}", &[("e", &e)]));
            }
        }
    }

    /// "Configurações da pasta": its name and colour, yours only (`POST /api/rail/folders/<id>`).
    fn folder_settings(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(mut s) = self.rail_ui.settings.take() else { return };
        let mut close = false;
        let modal = Dialog::new("folder_settings").title(tr("Configurações da pasta")).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            input::label(ui, tr("Nome"));
            let r = crate::panels::field(ui, &mut s.name, tr("Pasta"), "folder_name", 1);
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            self.hits.insert("folder_name".into(), r.rect);
            ui.add_space(12.0);
            input::label(ui, tr("Cor"));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for t in std::iter::once(None).chain(rail::TINTS.iter().map(|t| Some(*t))) {
                    let (cell, resp) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
                    let resp = resp.ds_tooltip(tr(rail::tint_name(t))).on_hover_cursor(egui::CursorIcon::PointingHand);
                    let dot = Rect::from_center_size(cell.center(), Vec2::splat(24.0));
                    match rail::tint_color(t) {
                        Some(c) => {
                            ui.painter().circle_filled(dot.center(), 12.0, c);
                        }
                        None => {
                            ui.painter().circle_filled(dot.center(), 12.0, p.background);
                            ui.painter().circle_stroke(dot.center(), 11.5, Stroke::new(1.0, p.muted_fg));
                        }
                    }
                    if s.tint.as_deref() == t {
                        ui.painter().circle_stroke(cell.center(), 15.0, Stroke::new(2.0, p.foreground));
                    }
                    self.hits.insert(format!("folder_tint_{}", t.unwrap_or("none")), cell);
                    if resp.clicked() && !s.busy {
                        s.tint = t.map(Into::into);
                    }
                }
            });
            let mut save = enter;
            dialog::actions(ui, |ui| {
                let cancel = crate::panels::button(ui, tr("Cancelar"), false, p);
                self.hits.insert("folder_cancel".into(), cancel.rect);
                close |= cancel.clicked();
                let b = crate::panels::button(ui, tr("Salvar"), true, p);
                self.hits.insert("folder_save".into(), b.rect);
                save |= b.clicked();
            });
            if let Some(e) = &s.error {
                ui.add_space(12.0);
                ui.label(egui::RichText::new(e).font(ds::body(ds::weight::REGULAR)).color(p.destructive));
            }
            if save && !s.busy {
                (s.busy, s.error) = (true, None);
                let (id, body) = (s.id.clone(), json!({"name": rail::clean_name(&s.name), "tint": s.tint}));
                self.person_write("rail_folder", format!("{id} {body}"), move |pe| pe.api_post(&format!("/api/rail/folders/{id}"), body));
            }
        });
        self.hits.insert("folder_settings".into(), modal.rect);
        if !(close || modal.close) {
            self.rail_ui.settings = Some(s);
        }
    }

    /// /api/me's folders (`DECO_RAIL_OPEN=all`: scripted runs draw them all open).
    pub(crate) fn folders_arrived(&mut self, folders: Vec<rail::Folder>) {
        if std::env::var("DECO_RAIL_OPEN").as_deref() == Ok("all") {
            self.rail_ui.open.extend(folders.iter().map(|f| f.id.clone()));
        }
        self.folders = folders;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mute::{self, Levels};

    /// A room inside an open folder keeps its unread pill (and the current bar), drawn on the rail's edge outside the
    /// folder's 48 pt block, like a loose room's; the clip still hides what is above or below the block.
    #[test]
    fn an_open_folders_rooms_keep_their_edge_marks() {
        let rail = Rect::from_min_size(pos2(0.0, 0.0), vec2(RAIL_W, 800.0));
        let row = Rect::from_min_size(pos2(0.0, 100.0), vec2(RAIL_W, 36.0 + 12.0 + 46.0 * 2.0));
        let block = Rect::from_min_size(pos2(row.center().x - 24.0, row.top()), vec2(48.0, row.height()));
        let clip = folder_clip(block, rail);
        let tile = Rect::from_center_size(pos2(row.center().x, row.top() + 6.0 + 36.0 + 28.0), Vec2::splat(36.0));
        // live_ui::rail_badges' pill and rail_room's bar, at the row's left edge
        let pill = Rect::from_min_size(pos2(row.left(), tile.center().y - 4.0), vec2(4.0, 8.0));
        let bar = Rect::from_min_size(pos2(row.left(), tile.center().y - 12.0), vec2(3.0, 24.0));
        assert!(clip.contains_rect(pill) && clip.contains_rect(bar), "{clip:?} cuts {pill:?}");
        assert!(!block.contains_rect(pill), "the pill sits outside the block");
        assert_eq!((clip.top(), clip.bottom()), (block.top(), block.bottom()));
        // inside a scrolled rail, never past what the rail itself shows
        let scrolled = Rect::from_min_max(pos2(0.0, 150.0), pos2(RAIL_W, 800.0));
        assert_eq!(folder_clip(block, scrolled).top(), 150.0);
    }

    /// Names on the rail only when chosen and the window holds them beside the sidebar and the room; the tiles stay
    /// in the icon column either way, so a toggle never moves them.
    #[test]
    fn the_wide_rail_needs_the_choice_and_the_room() {
        assert_eq!(rail_width(false, 2000.0), RAIL_W);
        assert_eq!(rail_width(true, 2000.0), WIDE_W);
        assert_eq!(rail_width(true, WIDE_MIN_WINDOW), WIDE_W);
        assert_eq!(rail_width(true, WIDE_MIN_WINDOW - 1.0), RAIL_W, "a narrow window draws icons");
        let narrow = Rect::from_min_size(pos2(0.0, 10.0), vec2(RAIL_W, 36.0));
        let wide = Rect::from_min_size(pos2(0.0, 10.0), vec2(WIDE_W, 36.0));
        assert_eq!(column(narrow), narrow.center());
        assert_eq!(column(wide), column(narrow));
    }

    /// A closed folder (an org on the rail) at its rooms' levels: the dot only while a room that is not quiet has
    /// news, the red number from every room that is not Nada; a level on the folder reaches the rooms without one.
    #[test]
    fn a_folders_marks_follow_its_rooms_levels() {
        let room = |id: &str, unread: Option<&str>, waits: u32| RoomRef { room_id: id.into(), rail_folder: Some("f".into()), unread: unread.map(Into::into), waits, ..Default::default() };
        let mut rooms = vec![room("a", Some("human"), 0), room("b", Some("agent"), 2), room("c", None, 3)];
        let mut levels = Levels::default();
        let at = |rooms: &mut Vec<RoomRef>, levels: &Levels| {
            for r in rooms.iter_mut() {
                let level = levels.of(&r.room_id, r.rail_folder.as_deref());
                mute::apply(r, level, false);
            }
            let sig = signals(&rooms.iter().collect::<Vec<_>>());
            (sig.unread, sig.waits)
        };
        assert_eq!(at(&mut rooms, &levels), (Some("human".into()), 5), "Tudo: the dot and every number");
        levels.set_room("a", Some("f"), Level::Mentions);
        assert_eq!(at(&mut rooms, &levels), (Some("agent".into()), 5), "a's news is quiet; b's still shows");
        levels.set_room("b", Some("f"), Level::Mentions);
        assert_eq!(at(&mut rooms, &levels), (None, 5), "no room that is not quiet has news: no dot, the mentions stay");
        levels.set_room("c", Some("f"), Level::Nothing);
        assert_eq!(at(&mut rooms, &levels), (None, 2), "Nada: c's number is gone, b's mentions stay");
        levels.set_folder("f", Level::Nothing);
        levels.rooms.clear();
        assert_eq!(at(&mut rooms, &levels), (None, 0), "the folder at Nada: every room in it");
        levels.set_room("b", Some("f"), Level::All);
        assert_eq!(at(&mut rooms, &levels), (Some("agent".into()), 2), "a room's own level wins over its folder's");
    }
}
