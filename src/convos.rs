//! Conversas ativas (desktop only for now, on for everyone; `DECO_ACTIVE_CONVOS=0` turns it off for a run: the
//! parity bench, whose web reference has none). Under the rail's home
//! cube, in one block with it (a facet of the inbox), 3 tiles keep the conversations (room + thread; a room's main
//! chat is one), one per room in stable slots (the room on screen among them; a new room takes the least recently used
//! slot in place, so nothing moves under a click); hovering them opens, on that frame, a panel over the sidebar
//! (⌘K's surface with a soft shadow, its left edge a little inside the rail, level with the block's top, as tall as its
//! rows and at most as far from the window's foot, scrolling past that) with up to 30 conversations (several threads of
//! a room are fine there), each with its room's icon (a thread: who opened it at the icon's bottom right; an agent at
//! work: the rail's ✻ at its bottom left), its latest line (one line, as the thread rows), who wrote it and when. Data is what the app already holds (the open room, the rooms kept in memory by rooms.rs, warm
//! peeks included, /api/me's rail): no fetch of its own. `DECO_ACTIVE_CONVOS=hover` holds the panel open (screenshots).

use crate::App;
use crate::ds::elevation::{self, Css};
use crate::ds::{self, radius};
use crate::theme::Palette;
use crate::{i18n, live_ui, palette};
use egui::{Rect, Sense, Vec2, pos2, vec2};

/// eframe storage: the recency list (account data, cleared on sign-out).
pub const KEY: &str = "active_convos";
/// eframe storage: the rail tiles' rooms, in their slots (account data).
pub const SLOTS_KEY: &str = "active_convos_slots";
const SLOTS: usize = 3;
/// The panel's conversations (the recency list keeps more).
const PANEL: usize = 30;

pub type Place = (String, String);

#[derive(Default)]
pub struct Convos {
    /// (room, thread) most recently opened first; thread "main" is the room's chat.
    pub recent: Vec<Place>,
    /// The rail's tiles: one room each (at its latest conversation), in a place that never moves under a click.
    pub slots: Vec<Place>,
}

/// On unless `DECO_ACTIVE_CONVOS=0` (scripted runs compared with the web, which has none).
fn enabled() -> bool {
    std::env::var("DECO_ACTIVE_CONVOS").map_or(true, |v| v != "0")
}

pub fn touch(list: &mut Vec<Place>, room: &str, thread: &str) {
    if list.first().is_some_and(|(r, t)| r == room && t == thread) {
        return;
    }
    list.retain(|(r, t)| !(r == room && t == thread));
    list.insert(0, (room.to_string(), thread.to_string()));
    list.truncate(50);
}

/// `room` at `thread` was opened: its tile follows it in place (one tile per room); a room without one takes a free
/// slot, else the slot of the least recently used room (by `recent`, newest first), in place. Nothing else moves.
pub fn seat(slots: &mut Vec<Place>, recent: &[Place], room: &str, thread: &str) {
    if let Some(s) = slots.iter_mut().find(|s| s.0 == room) {
        if s.1 != thread {
            s.1 = thread.to_string();
        }
        return;
    }
    let new = (room.to_string(), thread.to_string());
    if slots.len() < SLOTS {
        return slots.push(new);
    }
    let age = |s: &Place| recent.iter().position(|r| r.0 == s.0).unwrap_or(usize::MAX);
    if let Some(i) = (0..slots.len()).max_by_key(|&i| age(&slots[i])) {
        slots[i] = new;
    }
}

/// A tile never points at a done thread: one whose thread is `done` goes to its room's most recent conversation in
/// `recent` that isn't, else the room's chat (never done). The slot keeps its place.
pub fn skip_done(slots: &mut [Place], recent: &[Place], done: impl Fn(&Place) -> bool) {
    for s in slots.iter_mut().filter(|s| done(s)) {
        s.1 = recent.iter().find(|r| r.0 == s.0 && r.1 != "main" && !done(r)).map_or_else(|| "main".into(), |r| r.1.clone());
    }
}

/// The panel's places: `recent` first, then `fill` (the threads of the rooms the app holds, by activity), several of a
/// room allowed; never `current`, a `done` thread nor a room `known` rejects.
pub fn pick_places(recent: &[Place], fill: &[Place], current: Option<&Place>, known: impl Fn(&str) -> bool, done: impl Fn(&Place) -> bool, n: usize) -> Vec<Place> {
    let mut out: Vec<Place> = vec![];
    for c in recent.iter().chain(fill) {
        if out.len() == n {
            break;
        }
        if Some(c) != current && known(&c.0) && !done(c) && !out.contains(c) {
            out.push(c.clone());
        }
    }
    out
}

/// What a slot and a panel row show.
struct Row {
    place: Place,
    title: String,
    room_title: String,
    icon: Option<u64>,
    /// Who, the line (one paragraph, Markdown stripped), when (ms).
    last: Option<(String, String, i64)>,
    working: bool,
    /// Who opened the thread (an email, as the sidebar's thread row shows them); none for a room's chat or a room not
    /// in memory.
    face: Option<String>,
    /// The tile's marks: its room's, as the rail's own tile for that room draws them (`tile_marks`).
    marks: crate::api::RoomRef,
}

/// A tile's marks (news pill, red waits count, call speaker, turning ✻): the room's rail entry from /api/me when the
/// rail has it, so a tile and the room's rail tile show and clear the same signals at once; else (a room the rail
/// doesn't list yet) what the app holds for this conversation.
fn tile_marks(rail: Option<&crate::api::RoomRef>, unread: bool, working: bool) -> crate::api::RoomRef {
    rail.cloned().unwrap_or_else(|| crate::api::RoomRef {
        unread: unread.then(|| "human".to_string()),
        busy_until: if working { i64::MAX } else { 0 },
        ..Default::default()
    })
}

impl App {
    /// The thread is done (or dismissed) in the rooms the app holds; a chat or an unknown status is not.
    fn convo_done(&self, p: &Place) -> bool {
        p.1 != "main"
            && self
                .room
                .iter()
                .chain(self.cache.list())
                .find(|r| r.room_id == p.0)
                .and_then(|r| r.epics.iter().find(|e| e.id == p.1))
                .is_some_and(|e| matches!(e.status.as_str(), "done" | "dismissed"))
    }

    /// A room these tiles and the panel can hold: one the app knows, never a DM (a DM is a face on the rail and in
    /// the DM list, not a room tile).
    fn convo_room(&self, id: &str) -> bool {
        self.knows_room(id) && !self.is_conversation(id)
    }

    /// Called once a frame: the place on screen goes first in the recency list (a DM doesn't).
    pub(crate) fn convos_touch(&mut self) {
        if let (false, Some(room)) = (self.nav.home, self.room_id.as_deref().filter(|r| !self.is_conversation(r))) {
            let thread = match &self.view {
                crate::View::Main => "main",
                crate::View::Epic(e) => e.as_str(),
            };
            touch(&mut self.convos.recent, room, thread);
            seat(&mut self.convos.slots, &self.convos.recent, room, thread);
        }
        // once the rail is known: rooms left go, empty slots take recent rooms, then the rail's by activity
        if !self.rooms.is_empty() {
            let mut slots = std::mem::take(&mut self.convos.slots);
            slots.retain(|s| self.convo_room(&s.0));
            if slots.len() < SLOTS {
                let mut rail: Vec<&crate::api::RoomRef> = self.rooms.iter().collect();
                rail.sort_by(|a, b| b.last_activity.cmp(&a.last_activity));
                let views = rail.iter().map(|r| (r.room_id.clone(), self.room_views.get(&r.room_id).cloned().unwrap_or_else(|| "main".into())));
                for f in self.convos.recent.iter().cloned().chain(views) {
                    if slots.len() == SLOTS {
                        break;
                    }
                    if self.convo_room(&f.0) && !slots.iter().any(|s| s.0 == f.0) {
                        slots.push(f);
                    }
                }
            }
            self.convos.slots = slots;
        }
        let mut slots = std::mem::take(&mut self.convos.slots);
        skip_done(&mut slots, &self.convos.recent, |c| self.convo_done(c));
        self.convos.slots = slots;
    }

    /// The panel's conversations: per thread, never the one on screen; a short recency list is filled with the threads
    /// (and chats) of the rooms the app holds, newest activity first. No fetch.
    fn panel_places(&self) -> Vec<Place> {
        let current = self.place().map(|(r, v)| (r, match v { crate::View::Main => "main".to_string(), crate::View::Epic(e) => e }));
        let mut fill: Vec<(i64, Place)> = vec![];
        for room in self.room.iter().chain(self.cache.list()) {
            let last = |t: Option<&str>| room.messages.iter().filter(|m| m.epic_id.as_deref() == t).map(crate::msg_ms).max();
            fill.push((last(None).unwrap_or(0), (room.room_id.clone(), "main".into())));
            for e in room.epics.iter().filter(|e| !e.archived && !matches!(e.status.as_str(), "done" | "dismissed")) {
                fill.push((crate::row_at(last(Some(&e.id)), e.last, e.created, None), (room.room_id.clone(), e.id.clone())));
            }
        }
        fill.sort_by(|a, b| b.0.cmp(&a.0));
        let fill: Vec<Place> = fill.into_iter().map(|x| x.1).collect();
        pick_places(&self.convos.recent, &fill, current.as_ref(), |r| self.convo_room(r), |c| self.convo_done(c), PANEL)
    }

    fn rows_of(&self, places: Vec<Place>) -> Vec<Row> {
        let now = live_ui::now_ms();
        places
            .into_iter()
            .map(|place| {
                let rr = self.rooms.iter().chain(self.dms.iter().map(|(r, _)| r)).chain(self.groups.iter().map(|g| &g.room)).chain(self.own_dm_ref.iter()).find(|r| r.room_id == place.0);
                let room = self.room.iter().chain(self.cache.list()).find(|r| r.room_id == place.0);
                let room_title = room.map(|r| r.title.clone()).filter(|t| !t.is_empty()).or_else(|| rr.map(|r| r.title.clone())).unwrap_or_default();
                let main = place.1 == "main";
                let title = if main {
                    room_title.clone()
                } else {
                    room.and_then(|r| r.epics.iter().find(|e| e.id == place.1)).map_or_else(|| i18n::tr("Thread").to_string(), |e| e.title.clone())
                };
                let thread = (!main).then_some(place.1.as_str());
                let last = room
                    .and_then(|r| r.messages.iter().filter(|m| m.epic_id.as_deref() == thread && !m.deleted && !m.text.is_empty()).max_by_key(|m| m.id))
                    .map(|m| {
                        let (name, email) = crate::person(&m.from);
                        let who = if email == self.me && !m.by_agent {
                            i18n::tr("Você").to_string()
                        } else if m.by_agent {
                            m.from_agent.clone().filter(|a| !a.is_empty()).unwrap_or_else(|| "agent".into())
                        } else {
                            name
                        };
                        (who, crate::inbox::preview(&crate::display_text(&m.text)), crate::msg_ms(m))
                    })
                    // a room not in memory: /api/me's newest line of the room, for its chat
                    .or_else(|| rr.filter(|r| main && !r.last_text.is_empty()).map(|r| (r.last_by_name.clone(), r.last_text.clone(), 0)));
                let unread = room.and_then(|r| r.live.as_ref()).is_some_and(|l| l.unread.contains(&place.1))
                    || (main && room.is_none() && rr.is_some_and(|r| r.unread.is_some()));
                // /api/me says which room an agent works in, not which thread: its chat, or a thread marked doing
                let working = rr.is_some_and(|r| r.busy_until > now)
                    && (main || room.and_then(|r| r.epics.iter().find(|e| e.id == place.1)).is_some_and(|e| e.status == "doing"));
                let rail = self.rooms.iter().find(|r| r.room_id == place.0);
                let face = room.and_then(|r| opener(r, &place.1));
                Row {
                    title,
                    room_title,
                    icon: rr.and_then(|r| r.icon),
                    last,
                    working,
                    face,
                    marks: tile_marks(rail, unread, working),
                    place,
                }
            })
            .collect()
    }

    /// On the rail, under the home cube: up to 3 tiles in one rounded block with the cube (a facet of the inbox), and
    /// their hover panel. `cube`: the cube's centre. Returns how much lower the rail's list starts (0 when off or empty:
    /// the rail as before). Paint it before the cube (the block is under it).
    pub(crate) fn rail_convos(&mut self, ui: &mut egui::Ui, cube: egui::Pos2, edge: f32, p: &Palette) -> f32 {
        if !enabled() {
            return 0.0;
        }
        let rows = self.rows_of(self.convos.slots.clone());
        let n = rows.len();
        if n == 0 {
            return 0.0;
        }
        let step = 46.0;
        let center = |i: usize| pos2(cube.x, cube.y + step * (i + 1) as f32);
        // the block: an open folder's (48 wide, rounded 16, sidebar-accent), from the cube down around the tiles
        let block = Rect::from_min_max(pos2(cube.x - 24.0, cube.y - 24.0), pos2(cube.x + 24.0, center(n - 1).y + 24.0));
        ui.painter().rect_filled(block, 16.0, p.sidebar_accent);
        let tiles = Rect::from_min_max(pos2(block.left(), cube.y + 24.0), block.max);
        let mut hot = None;
        let mut go = None;
        let still = std::env::var_os("DECO_SCREENSHOT").is_some() || std::env::var_os("DECO_PROBE").is_some();
        let star = if still { 0.0 } else { (ui.input(|i| i.time) % 1.0) as f32 };
        for (i, r) in rows.iter().take(n).enumerate() {
            let tile = Rect::from_center_size(center(i), Vec2::splat(36.0));
            let resp = ui.interact(tile.expand(4.0), egui::Id::new(("convos_tile", i)), Sense::click());
            crate::avatar::paint_room(ui.ctx(), ui.painter(), tile, &r.room_title, 11.0, r.icon.map(|v| (r.place.0.as_str(), v)));
            // the room's marks as its rail tile draws them: the news pill, the red waits count, the call, the ✻
            // the room on screen: the rail's selected bar
            let selected = !self.nav.home && self.room_id.as_deref() == Some(r.place.0.as_str());
            live_ui::rail_badges(ui.painter(), tile, edge, &r.marks, selected, star, p, &mut self.hits);
            if selected {
                live_ui::rail_mark(ui.painter(), Rect::from_min_size(pos2(edge, tile.center().y - 12.0), vec2(3.0, 24.0)), p.foreground);
            }
            if resp.hovered() {
                hot = Some(r.place.clone());
            }
            if resp.hovered() && !selected && r.marks.unread.is_none() {
                live_ui::rail_mark(ui.painter(), Rect::from_min_size(pos2(edge, tile.center().y - 4.0), vec2(4.0, 8.0)), p.muted_fg);
            }
            self.hits.insert(format!("convos_slot_{i}"), tile);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                go = Some(r.place.clone());
            }
        }
        self.hits.insert("convos_section".into(), tiles);
        if let Some(g) = self.convos_panel(ui.ctx(), block, edge + self.rail_ui.width, hot.as_ref(), p).or(go) {
            self.open_room_at(&g.0, &g.1);
        }
        // the rail's rule sits 20.5 under the cube's centre; now 4 under the block
        block.bottom() + 4.0 - (cube.y + 20.5)
    }

    /// The hover panel: opens on the frame the pointer enters the tiles, no fade, ⌘K's surface (`palette::frame`) over
    /// the sidebar, its left edge OVERLAP inside the rail (`rail_edge`: the card's outline), level with `block`'s top; stays
    /// while the pointer is on the block, the panel or the gap between them, closes a moment after it leaves them, on
    /// Esc or on a click on a row (which returns that place).
    fn convos_panel(&mut self, ctx: &egui::Context, block: Rect, rail_edge: f32, hot: Option<&Place>, p: &Palette) -> Option<Place> {
        let (at_id, rect_id, shut_id) = (egui::Id::new("convos_left"), egui::Id::new("convos_panel_rect"), egui::Id::new("convos_shut"));
        let held = std::env::var("DECO_ACTIVE_CONVOS").is_ok_and(|v| v == "hover");
        let (t, hover, esc) = ctx.input(|i| (i.time, i.pointer.hover_pos(), i.key_pressed(egui::Key::Escape)));
        let last: Option<Rect> = ctx.data(|d| d.get_temp(rect_id));
        // the tiles open it; while it is open the panel (and the block it grows from) keep it
        // a tile's own hover (`hot`): egui's, so a menu or modal over the rail doesn't count
        let on_tiles = hot.is_some();
        // the panel's left edge: OVERLAP into the rail, past the block
        let x = (rail_edge - OVERLAP).max(block.right());
        // the gap from the block to the panel, so a pointer crossing it slowly doesn't close it
        let bridge = Rect::from_min_max(pos2(block.right(), block.top()), pos2(x, block.bottom()));
        let inside = on_tiles || hover.is_some_and(|q| last.is_some_and(|r| r.contains(q) || block.contains(q) || bridge.contains(q)));
        // when the pointer left both (a grace for a pointer that cuts a corner on its way to the panel)
        let left: Option<f64> = if inside { None } else { Some(ctx.data(|d| d.get_temp::<f64>(at_id)).unwrap_or(t)) };
        let was_open = last.is_some();
        let mut shut = (inside || left.is_some_and(|l| t - l < GRACE)) && ctx.data(|d| d.get_temp::<bool>(shut_id)).unwrap_or(false);
        ctx.data_mut(|d| {
            match left {
                Some(l) if was_open => {
                    d.insert_temp(at_id, l);
                }
                _ => {
                    d.remove::<f64>(at_id);
                }
            }
            d.remove::<Rect>(rect_id);
        });
        let open = held || (!shut && panel_open(on_tiles, was_open, left.map(|l| t - l)));
        let order_id = egui::Id::new("convos_order");
        if !open {
            ctx.data_mut(|d| {
                d.remove::<Vec<Place>>(order_id);
                d.remove::<f64>(at_id);
                d.insert_temp(shut_id, shut && inside);
            });
            return None;
        }
        if let Some(l) = left {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((GRACE - (t - l)).max(0.0) + 0.01));
        }
        // the order taken when it opened: new activity updates a row's text, never moves a row under the pointer
        // (a place that shows up later goes at the end)
        let mut order = ctx.data(|d| d.get_temp::<Vec<Place>>(order_id)).unwrap_or_default();
        // a thread done while it is open drops out (the rest keep their order)
        order.retain(|c| !self.convo_done(c));
        for c in self.panel_places() {
            if order.len() < PANEL && !order.contains(&c) {
                order.push(c);
            }
        }
        ctx.data_mut(|d| d.insert_temp(order_id, order.clone()));
        let rows = self.rows_of(order);
        let now = live_ui::now_ms();
        let mut go = None;
        // over the sidebar from a little inside the rail, level with the block's top, as tall as its rows, at most down
        // to as far from the window's foot as its top is from the window's top (the list scrolls past that)
        let at = pos2(x, block.top());
        let screen = ctx.content_rect();
        let pad = 6.0;
        let tall = rows_height(rows.len()).min(list_height(screen, at.y, pad));
        let dark = ds::is_dark(ctx);
        let still = std::env::var_os("DECO_SCREENSHOT").is_some() || std::env::var_os("DECO_PROBE").is_some();
        let star = if still { 0.0 } else { (t % 1.0) as f32 };
        let mut turning = false;
        let area = egui::Area::new(egui::Id::new("convos_panel")).order(egui::Order::Foreground).fixed_pos(at).fade_in(false).show(ctx, |ui| {
            // its shadow, under the frame once its size is known
            let under = ui.painter().add(egui::Shape::Noop);
            let framed = palette::frame(p)
                .inner_margin(pad)
                .show(ui, |ui| {
                    let w = 360.0;
                    ui.set_width(w);
                    ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                    let (h, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
                    ui.painter().text(pos2(h.left() + 8.0, h.top() + 14.0), egui::Align2::LEFT_CENTER, i18n::tr("Conversas ativas"), ds::font(12.0, ds::weight::REGULAR), p.muted_fg);
                    egui::ScrollArea::vertical().id_salt("convos_scroll").min_scrolled_height(tall).max_height(tall).show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, GAP);
                    for (i, r) in rows.iter().enumerate() {
                        let (cell, resp) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::click());
                        // ⌘K's highlighted row
                        let lit = resp.hovered() || hot == Some(&r.place);
                        if lit {
                            ui.painter().rect_filled(cell, radius::LG, p.accent);
                        }
                        // the surface under the icon's corner marks (their ring)
                        let under = if lit { p.accent } else { p.card };
                        let tile = Rect::from_min_size(cell.min + vec2(8.0, 12.0), Vec2::splat(28.0));
                        crate::avatar::paint_room(ui.ctx(), ui.painter(), tile, &r.room_title, radius::MD, r.icon.map(|v| (r.place.0.as_str(), v)));
                        // a thread: who opened it, at the icon's bottom right, ringed as a group face's second face
                        if let Some(face) = &r.face {
                            let f = Rect::from_center_size(tile.max - vec2(3.0, 3.0), Vec2::splat(FACE));
                            ui.painter().circle_filled(f.center(), FACE / 2.0 + 2.0, under);
                            crate::avatar::paint(ui.ctx(), ui.painter(), f, face);
                            self.hits.insert(format!("convos_face_{i}"), f);
                        }
                        // an agent at work: the rail's turning ✻ at its bottom left
                        if r.working {
                            let b = live_ui::busy_star(ui.painter(), tile, star, under, p);
                            self.hits.insert(format!("convos_busy_{i}"), b);
                            turning = true;
                        }
                        let x = tile.right() + 10.0;
                        // line 1: the thread, its room (when it is a thread), when
                        let when = r.last.as_ref().filter(|l| l.2 > 0).map(|l| crate::short_ago(l.2, now)).unwrap_or_default();
                        let wg = ui.painter().layout_no_wrap(when, ds::meta(), p.muted_fg);
                        let wx = cell.right() - 8.0 - wg.size().x;
                        let mut job = egui::text::LayoutJob::default();
                        job.append(&r.title, 0.0, egui::TextFormat::simple(ds::body(ds::weight::SEMIBOLD), p.foreground));
                        if r.place.1 != "main" && !r.room_title.is_empty() {
                            job.append(&format!(" · {}", r.room_title), 0.0, egui::TextFormat::simple(ds::body(ds::weight::REGULAR), p.muted_fg));
                        }
                        job.wrap = egui::text::TextWrapping::truncate_at_width(wx - 8.0 - x);
                        let g = ui.painter().layout_job(job);
                        ui.painter().galley(pos2(x, cell.top() + 8.0), g, p.foreground);
                        ui.painter().galley(pos2(wx, cell.top() + 10.0), wg, p.muted_fg);
                        // line 2: who: the latest line
                        let g = ui.painter().layout_job(last_line(r.last.as_ref(), cell.right() - 8.0 - x, p));
                        ui.painter().galley(pos2(x, cell.top() + 28.0), g, p.foreground);
                        self.hits.insert(format!("convos_row_{i}"), cell);
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            go = Some(r.place.clone());
                        }
                    }
                    });
                });
            ui.painter().set(under, egui::Shape::Vec(elevation::outer(framed.response.rect, radius::SURFACE, &shadow(dark))));
        });
        if turning && !still {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
        let rect = area.response.rect;
        self.hits.insert("convos_panel".into(), rect);
        shut |= go.is_some() || (esc && !held);
        ctx.data_mut(|d| {
            d.insert_temp(rect_id, rect);
            d.insert_temp(shut_id, shut);
        });
        go
    }
}

/// How far the panel's left edge reaches into the rail (past the rail's edge, over the tiles' block's right margin).
const OVERLAP: f32 = 10.0;

/// The panel's shadow: the dialog's (`glass_panel`: a faint ring and a wide soft drop, stronger in dark) and `shadow-lg`
/// under it, so it stands off the sidebar and the room in both themes.
fn shadow(dark: bool) -> Vec<Css> {
    elevation::glass_panel(dark).into_iter().chain(elevation::SHADOW_LG).collect()
}

/// A panel row's height, the gap between rows and the thread opener's face on a row's icon.
const ROW_H: f32 = 52.0;
const GAP: f32 = 2.0;
const FACE: f32 = 16.0;

/// The list's height for `n` rows: the panel is as tall as its content (the window caps it, `list_height`).
fn rows_height(n: usize) -> f32 {
    n as f32 * ROW_H + n.saturating_sub(1) as f32 * GAP
}

/// Who opened `thread` in `room` (the sidebar's thread row face, `thread_face`); none for the room's chat.
fn opener(room: &crate::api::Room, thread: &str) -> Option<String> {
    if thread == "main" {
        return None;
    }
    room.epics.iter().find(|e| e.id == thread).map(|e| crate::thread_face(room, e)).filter(|f| !f.is_empty())
}

/// The longest the panel's list gets when the panel starts at `top`: its foot as far from the window's foot as `top` is from
/// the window's top, less the frame (`pad` and its 1 px outline at both ends) and the 24 px header with its 2 px gap.
fn list_height(screen: Rect, top: f32, pad: f32) -> f32 {
    (screen.bottom() - (top - screen.top()) - top - 2.0 * (pad + 1.0) - 26.0).max(120.0)
}

/// A row's second line: who and the latest line (its whitespace and newlines folded), on one line cut with … at
/// `width`, as the thread rows' preview (main.rs `inbox_item`). An agent at work is the ✻ on the row's icon, not text.
fn last_line(last: Option<&(String, String, i64)>, width: f32, p: &Palette) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    match last {
        Some((who, text, _)) => {
            if !who.is_empty() {
                job.append(&format!("{who}: "), 0.0, egui::TextFormat::simple(ds::meta(), p.foreground));
            }
            job.append(&text.split_whitespace().collect::<Vec<_>>().join(" "), 0.0, egui::TextFormat::simple(ds::meta(), p.muted_fg));
        }
        None => job.append(i18n::tr("Abra para carregar"), 0.0, egui::TextFormat::simple(ds::meta(), p.muted_fg)),
    }
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    job
}

/// Seconds the panel stays after the pointer left the tiles, the block and the panel.
const GRACE: f64 = 0.15;

/// Whether the panel shows this frame: at once with the pointer on the tiles (no delay); once open, while the pointer
/// is on the block or the panel (`away` None) or left them less than GRACE ago.
fn panel_open(on_tiles: bool, was_open: bool, away: Option<f64>) -> bool {
    on_tiles || (was_open && away.is_none_or(|a| a < GRACE))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pl(r: &str, t: &str) -> Place {
        (r.into(), t.into())
    }

    #[test]
    fn a_tile_shows_its_rooms_rail_marks() {
        use crate::api::RoomRef;
        // the room on the rail: waits on you, agent news, a call, an agent at work; the conversation itself read
        let rail = RoomRef { room_id: "a".into(), unread: Some("agent".into()), waits: 2, call: Some("Ana".into()), busy_until: 9, ..Default::default() };
        let m = tile_marks(Some(&rail), false, false);
        assert_eq!((m.unread.as_deref(), m.waits, m.call.as_deref(), m.busy_until), (Some("agent"), 2, Some("Ana"), 9), "the rail tile's marks, all of them");
        // read on the rail (/api/me cleared it): the tile clears with it, whatever the thread's own state said
        let read = RoomRef { room_id: "a".into(), ..Default::default() };
        let m = tile_marks(Some(&read), true, true);
        assert_eq!((m.unread, m.waits, m.call, m.busy_until), (None, 0, None, 0));
        // a room the rail doesn't list yet: the conversation's own news and ✻
        let m = tile_marks(None, true, true);
        assert_eq!((m.unread.as_deref(), m.waits, m.busy_until), (Some("human"), 0, i64::MAX));
    }

    #[test]
    fn panel_opens_on_the_first_frame_and_closes_after_a_short_grace() {
        assert!(panel_open(true, false, None), "the frame the pointer enters the tiles");
        assert!(!panel_open(false, false, None), "the block alone doesn't open it");
        assert!(panel_open(false, true, None), "open: on the block or the panel");
        assert!(panel_open(false, true, Some(0.1)), "a corner cut on the way to the panel");
        assert!(!panel_open(false, true, Some(0.2)));
    }

    #[test]
    fn the_panel_ends_at_most_as_far_from_the_windows_foot_as_it_starts_from_its_top() {
        let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(1200.0, 800.0));
        let (top, pad) = (18.0, 6.0);
        // the panel: the frame's outline and margin, the header (24 + 2), the list, the margin and outline again
        let bottom = top + 1.0 + pad + 26.0 + list_height(screen, top, pad) + pad + 1.0;
        assert_eq!(screen.bottom() - bottom, top - screen.top());
    }

    #[test]
    fn a_rows_latest_line_is_one_line_cut_with_an_ellipsis() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let last = ("claude".to_string(), "Corrigido: Conversas ativas não mostram mais threads feitas.\n\nO painel pula as threads done e segue".repeat(3), 1);
        let job = last_line(Some(&last), 300.0, &crate::theme::LIGHT);
        let mut g = None;
        let mut frame = ctx.run_ui(Default::default(), |ui| g = Some(ui.fonts_mut(|f| f.layout_job(job.clone()))));
        frame.textures_delta.clear();
        let g = g.unwrap();
        assert_eq!(g.rows.len(), 1);
        assert!(g.elided && g.rect.width() <= 300.5, "cut at the width with …: {:?}", g.rect);
    }

    #[test]
    fn a_rows_second_line_is_only_who_and_the_latest_line() {
        // an agent at work is the ✻ on the icon, never text on the line
        let last = ("claude".to_string(), "CI verde".to_string(), 1);
        assert_eq!(last_line(Some(&last), 300.0, &crate::theme::LIGHT).text, "claude: CI verde");
    }

    #[test]
    fn the_panel_is_as_tall_as_its_rows_and_scrolls_past_the_window() {
        let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(1200.0, 800.0));
        let cap = list_height(screen, 18.0, 6.0);
        // a few rows: their own height, no blank space to the window's foot
        assert_eq!(rows_height(3), 3.0 * 52.0 + 2.0 * 2.0);
        assert!(rows_height(3).min(cap) < cap);
        assert_eq!(rows_height(0), 0.0);
        // 30 rows: capped by the window (the list scrolls)
        assert_eq!(rows_height(PANEL).min(cap), cap);
    }

    #[test]
    fn a_threads_row_shows_who_opened_it_and_a_rooms_chat_does_not() {
        let room: crate::api::Room = serde_json::from_value(serde_json::json!({
            "room_id": "r", "title": "Sala",
            "epics": [
                {"id": "e1", "title": "Com dono", "owner": "Ana <ana@x.test>"},
                {"id": "e2", "title": "Sem dono"},
                {"id": "e3", "title": "Vazia"}
            ],
            "messages": [
                {"id": 1, "at": "", "from": "Bia <bia@x.test>", "text": "oi"},
                {"id": 2, "at": "", "epic_id": "e2", "from": "Caio <caio@x.test>", "text": "abri"},
                {"id": 3, "at": "", "epic_id": "e2", "from": "Dani <dani@x.test>", "text": "depois"}
            ]
        }))
        .unwrap();
        assert_eq!(opener(&room, "main"), None, "the room's chat keeps only its icon");
        assert_eq!(opener(&room, "e1").as_deref(), Some("ana@x.test"), "the owner, as the sidebar row");
        assert_eq!(opener(&room, "e2").as_deref(), Some("caio@x.test"), "no owner: who wrote first");
        assert_eq!(opener(&room, "e3"), None);
        assert_eq!(opener(&room, "gone"), None);
    }

    #[test]
    fn touch_keeps_room_and_thread_newest_first() {
        let mut v = vec![];
        touch(&mut v, "a", "main");
        touch(&mut v, "a", "e1");
        touch(&mut v, "b", "main");
        touch(&mut v, "a", "main");
        // the same room twice: its chat and its thread are two conversations
        assert_eq!(v, vec![pl("a", "main"), pl("b", "main"), pl("a", "e1")]);
    }

    #[test]
    fn panel_keeps_several_threads_of_a_room_but_not_the_one_on_screen() {
        let recent = vec![pl("a", "e1"), pl("a", "main"), pl("gone", "main"), pl("b", "e2")];
        let fill = vec![pl("a", "e1"), pl("a", "e3")];
        let cur = pl("a", "e1");
        let known = |r: &str| r != "gone";
        assert_eq!(pick_places(&recent, &fill, Some(&cur), known, |_| false, 30), vec![pl("a", "main"), pl("b", "e2"), pl("a", "e3")]);
    }

    #[test]
    fn done_threads_are_never_listed_nor_a_tiles_target() {
        let done = |c: &Place| c.1 == "d1" || c.1 == "d2";
        let recent = vec![pl("a", "d1"), pl("b", "d2"), pl("a", "e1"), pl("b", "main")];
        let fill = vec![pl("c", "d1"), pl("c", "e3")];
        assert_eq!(pick_places(&recent, &fill, None, |_| true, done, 30), vec![pl("a", "e1"), pl("b", "main"), pl("c", "e3")]);
        // a tile at a done thread: its room's most recent other conversation, else its chat; slots stay in place
        let mut slots = vec![pl("a", "d1"), pl("c", "e3"), pl("b", "d2")];
        skip_done(&mut slots, &recent, done);
        assert_eq!(slots, vec![pl("a", "e1"), pl("c", "e3"), pl("b", "main")]);
    }

    #[test]
    fn tiles_keep_their_slots_and_the_lru_one_is_replaced_in_place() {
        let (mut slots, mut recent) = (vec![], vec![]);
        let mut open = |room: &str, thread: &str, slots: &mut Vec<Place>| {
            touch(&mut recent, room, thread);
            seat(slots, &recent, room, thread);
        };
        for r in ["a", "b", "c"] {
            open(r, "main", &mut slots);
        }
        assert_eq!(slots, vec![pl("a", "main"), pl("b", "main"), pl("c", "main")]);
        // clicks among them never reorder; another thread of a room keeps its one tile
        open("b", "main", &mut slots);
        open("a", "e1", &mut slots);
        assert_eq!(slots, vec![pl("a", "e1"), pl("b", "main"), pl("c", "main")]);
        // a new room takes the least recently used slot (c), in place
        open("d", "main", &mut slots);
        assert_eq!(slots, vec![pl("a", "e1"), pl("b", "main"), pl("d", "main")]);
    }

}
