//! The rooms you starred, pinned on the rail under the home cube (Gui, 2026-12-15: in place of "Conversas ativas",
//! the three most recent rooms). As many as you star (the star on the room's name, `room_menu.rs`
//! `toggle_favorite`, or the room's menu), in the order you starred them (/api/me `favorite_at`), in one rounded block
//! with the cube; the web's rail does the same (decocms/chat `web/features/application/PinnedRooms.svelte`).
//! Hovering a tile opens, on that frame, a panel beside it over the sidebar (⌘K's surface with a soft shadow, its
//! left edge a little inside the rail, level with the tile) with your open threads of that room only, a click goes
//! to the thread, "Abrir sala" at its foot opens the room. Its data: `GET /api/inbox/threads?via=pins` (the Inbox's
//! one D1 read, no room wakes up; `via` counts its use), once for every tile, at most once per FRESH, failed reads
//! included. `DECO_ACTIVE_CONVOS=0` turns it off for a run (the parity bench), `=hover` holds the first tile's panel
//! open (screenshots).
//!
//! The tiles are in a folder behind a star right after the cube (Gui, 2026-12-16, as the web's): a click on the star
//! opens or closes it, and it stays as you left it (eframe storage `PINS_CLOSED_KEY`, cleared on sign-out; open when
//! never set; `DECO_PINS=closed` for a run). Closed: only the star. Opening it reads ahead (`via=folder`, counted).

use crate::App;
use crate::api::RoomRef;
use crate::ds::elevation::{self, Css};
use crate::ds::{self, radius};
use crate::inbox::InboxThread;
use crate::theme::Palette;
use crate::{Cmd, i18n, live_ui, palette};
use crate::ds::menu::{ContextMenu, Kind};
use crate::ds::tooltip::{DsTooltip, Side, Tip};
use egui::{Rect, Sense, Vec2, pos2, vec2};
use std::time::{Duration, Instant};

/// eframe storage keys of "Conversas ativas" (no longer written): sign-out still clears what an older version kept.
pub const KEY: &str = "active_convos";
pub const SLOTS_KEY: &str = "active_convos_slots";
/// eframe storage: "1" when you closed the star's folder.
pub const PINS_CLOSED_KEY: &str = "pins_closed";
/// The open pinned folder's star, under the cube's centre (web: the cube's 51 pt band, gap-2, the folder's py-1.5, half
/// the star's 36 pt button): 25.5 + 8 + 6 + 18.
pub const STAR_BELOW_CUBE: f32 = 57.5;
/// A panel opened again within this time shows what it has: at most one read per FRESH for all the tiles.
const FRESH: Duration = Duration::from_secs(30);

#[derive(Default, PartialEq, Debug, Clone, Copy)]
pub enum Phase {
    #[default]
    Idle,
    Loading,
    Ready,
    Error,
}

#[derive(Default)]
pub struct Convos {
    /// Your open threads of every room (the last answer: it stays on screen while a new read is on its way or fails).
    pub threads: Vec<InboxThread>,
    pub phase: Phase,
    /// When the last read was asked for.
    asked: Option<Instant>,
    /// The room whose panel is open, and the top of its tile.
    room: Option<(String, f32)>,
    /// The star's folder is closed: only the star on the rail.
    pub closed: bool,
}

impl Convos {
    /// A read is due: none yet, the last one older than FRESH, or `again` (the person asked).
    fn due(&self, again: bool, now: Instant) -> bool {
        again || self.asked.is_none_or(|t| now.duration_since(t) >= FRESH)
    }

    pub fn answered(&mut self, r: Result<Vec<InboxThread>, String>) {
        match r {
            Ok(t) => (self.threads, self.phase) = (t, Phase::Ready),
            Err(e) => {
                eprintln!("error: {e}");
                self.phase = Phase::Error;
            }
        }
    }
}

/// On unless `DECO_ACTIVE_CONVOS=0` (scripted runs compared with the web).
fn enabled() -> bool {
    std::env::var("DECO_ACTIVE_CONVOS").map_or(true, |v| v != "0")
}

/// The pinned rooms: your starred rooms of the rail (a star clicked and not confirmed yet wins), in the order of the
/// stars; a star just clicked goes last. Never a DM.
pub fn pinned<'a>(rooms: &'a [RoomRef], stars: &std::collections::HashMap<String, bool>, dm: impl Fn(&str) -> bool) -> Vec<&'a RoomRef> {
    let mut out: Vec<&RoomRef> = rooms.iter().filter(|r| crate::room_menu::is_favorite(r, stars.get(&r.room_id).copied()) && !dm(&r.room_id)).collect();
    out.sort_by(|a, b| a.favorite_at.unwrap_or(f64::MAX).total_cmp(&b.favorite_at.unwrap_or(f64::MAX)));
    out
}

/// A room's rows: its open threads for you, newest first.
pub fn threads_of<'a>(threads: &'a [InboxThread], room: &str) -> Vec<&'a InboxThread> {
    let mut out: Vec<&InboxThread> = threads.iter().filter(|t| t.book_id == room && !crate::inbox::is_done(t)).collect();
    out.sort_by(|a, b| b.ts.total_cmp(&a.ts));
    out
}

/// What a panel row shows.
struct Row {
    thread: String,
    title: String,
    /// Who, the line (one paragraph, Markdown stripped), when (ms).
    last: Option<(String, String, i64)>,
    working: bool,
    /// Who opened the thread (an email).
    face: Option<String>,
    /// New since you read it (App::thread_bold, the one rule of every list, decocms/chat#1535).
    bold: bool,
}

/// Who wrote a thread's newest line, as a row says it: "Você", an agent's name, or the person's name.
fn who(t: &InboxThread, me: &str) -> String {
    let Some(l) = &t.last else { return String::new() };
    let agent = l.kind.as_deref() == Some("agent");
    if agent {
        return l.name.clone().or_else(|| l.via.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "agent".into());
    }
    if l.author == me {
        return i18n::tr("Você").to_string();
    }
    l.author_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| l.author.split('@').next().unwrap_or("").to_string())
}

impl App {
    fn pin_rows(&self, room: &str) -> Vec<Row> {
        let now = live_ui::now_ms();
        let busy = self.rooms.iter().find(|r| r.room_id == room).is_some_and(|r| r.busy_until > now);
        // a thread dismissed or marked done a moment ago leaves this panel as it leaves the Inbox and every number
        // (App::hidden_threads, web withThreads, decocms/chat#1524)
        let hidden = self.hidden_threads();
        threads_of(&self.convos.threads, room)
            .into_iter()
            .filter(|t| !hidden.contains(&format!("{}/{}", t.book_id, t.thread)))
            .map(|t| Row {
                thread: t.thread.clone(),
                title: t.title.clone(),
                last: t.last.as_ref().map(|l| (who(t, &self.me), crate::inbox::preview(&crate::display_text(&l.text)), t.ts as i64)),
                working: busy && t.status == "doing",
                face: t.creator.clone().filter(|c| !c.is_empty()),
                bold: self.thread_bold(t),
            })
            .collect()
    }

    /// A panel opened (`folder`: the star opened the folder): read the threads if due.
    fn pins_read(&mut self, again: bool, folder: bool) {
        let now = Instant::now();
        if !self.convos.due(again, now) {
            return;
        }
        self.convos.asked = Some(now);
        self.convos.phase = Phase::Loading;
        self.tx.send(Cmd::Pins(if folder { "folder" } else { "pins" })).ok();
    }

    /// On the rail, under the home cube: the star, and when its folder is open one tile per starred room under it in
    /// one rounded block (an open folder's), and their hover panel. `cube`: the cube's centre. Returns how much lower the rail's list starts (0 when off or with no star: the
    /// rail as before). Paint it before the cube (the block is under it).
    pub(crate) fn rail_convos(&mut self, ui: &mut egui::Ui, cube: egui::Pos2, edge: f32, p: &Palette) -> f32 {
        if !enabled() {
            return 0.0;
        }
        // ponytail: tiles past the window's room are not drawn (the room stays in the rail's list); a scroll if people
        // star that many
        let room_for = ((ui.ctx().content_rect().bottom() - cube.y - 220.0) / crate::folders::FOLDER_STEP).floor().max(1.0) as usize;
        let tiles: Vec<RoomRef> = pinned(&self.rooms, &self.room_menu.stars, |id| self.is_conversation(id)).into_iter().take(room_for).cloned().collect();
        let n = tiles.len();
        if n == 0 {
            self.convos.room = None;
            return 0.0;
        }
        // the star under the cube, the tiles under the star. Web AppNavigation: the cube's band is 51 tall (its centre
        // 25.5 over the band's foot), then gap-2 (8), then the pinned folder: open, its py-1.5 (6) over the star's 36 pt
        // button; closed, no padding. So the star's centre is 25.5 + 8 + 6 + 18 = 57.5 under the cube's (51.5 closed).
        let open = !self.convos.closed;
        let star_c = pos2(cube.x, cube.y + STAR_BELOW_CUBE - if open { 0.0 } else { 6.0 });
        let center = |i: usize| pos2(cube.x, star_c.y + crate::folders::FOLDER_STEP * (i + 1) as f32);
        // names on the rail (⌘⇧D): the star and each room as a row of the rail's width, its name beside the tile, as an
        // open folder's rooms (folders.rs `rail_room`); the block is then the row's width (folders.rs, an open folder)
        let named = self.rail_ui.named();
        let width = self.rail_ui.width;
        let row_of = |tile: Rect| Rect::from_min_max(pos2(edge, tile.top()), pos2(edge + width, tile.bottom()));
        // the block: an open folder's (48 wide, rounded 17, sidebar-accent), around the star and the tiles; closed: none
        let (left, right) = if named { (edge + 8.0, edge + width - 8.0) } else { (cube.x - 24.0, cube.x + 24.0) };
        let block = Rect::from_min_max(pos2(left, star_c.y - 24.0), pos2(right, if open { center(n - 1).y + 24.0 } else { star_c.y + 24.0 }));
        if open {
            ui.painter().rect_filled(block, crate::folders::OPEN_RADIUS, p.sidebar_accent);
        }
        let here = !self.nav.home && self.room_id.as_deref().is_some_and(|id| tiles.iter().any(|r| r.room_id == id));
        let star_tile = Rect::from_center_size(star_c, Vec2::splat(36.0));
        let sr = ui.interact(if named { row_of(star_tile) } else { star_tile }, egui::Id::new("convos_star"), Sense::click());
        crate::ds::name(&sr, crate::i18n::tr(crate::room_menu::star_look(open).1));
        if named {
            // its title, "Salas fixadas", as an open folder's name (folders.rs `rail_folder_head`): the block is the highlight
            live_ui::rail_name(ui.painter(), row_of(star_tile), star_tile, i18n::tr("Salas fixadas"), false, false, sr.hovered() && !open, p);
        } else if sr.hovered() {
            ui.painter().rect_filled(star_tile, radius::XL, if open { p.sidebar } else { p.sidebar_accent });
        }
        let (icon, _) = crate::room_menu::star_look(open);
        crate::icons::paint(ui.painter(), Rect::from_center_size(star_c, Vec2::splat(20.0)), icon, 20.0, p.foreground);
        // closed with the room on screen inside: the rail's selected bar on the star
        if !open && here {
            live_ui::rail_mark(ui.painter(), Rect::from_min_size(pos2(edge, star_c.y - 12.0), vec2(3.0, 24.0)), p.foreground);
        }
        self.hits.insert("convos_star".into(), star_tile);
        if sr.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tip(Tip::new(i18n::tr("Salas fixadas")).side(Side::Right, 6.0)).clicked() {
            self.convos.closed = open;
            self.convos.room = None;
            if !self.convos.closed {
                self.pins_read(false, true);
            }
        }
        if !open {
            self.convos.room = None;
            // closed, the block is only the star's 36 pt button (web: no padding): the rule 8 under it
            return star_tile.bottom() - (cube.y + 20.0);
        }
        let mut hot = None;
        let mut go = None;
        // a tile's room menu is open: no hover list over it or beside it
        let mut menu = false;
        let still = ds::motion::reduce_motion();
        let star = if still { 0.0 } else { (ui.input(|i| i.time) % 1.0) as f32 };
        for (i, r) in tiles.iter().enumerate() {
            let tile = Rect::from_center_size(center(i), Vec2::splat(36.0));
            let resp = ui.interact(if named { row_of(tile) } else { tile.expand(4.0) }, egui::Id::new(("convos_tile", i)), Sense::click());
            if named {
                let selected = !self.nav.home && self.room_id.as_deref() == Some(r.room_id.as_str());
                let strong = r.unread.as_deref() == Some("human") || r.waits > 0;
                live_ui::rail_name(ui.painter(), row_of(tile), tile, &r.title, strong && !selected, selected, resp.hovered(), p);
            }
            crate::avatar::paint_room(ui.ctx(), ui.painter(), tile, &r.title, 11.0, r.icon.map(|v| (r.room_id.as_str(), v)));
            // the room's marks as its rail tile draws them: the news pill, the red waits count, the call, the ✻;
            // the room on screen: the rail's selected bar
            let selected = !self.nav.home && self.room_id.as_deref() == Some(r.room_id.as_str());
            live_ui::rail_badges(ui.painter(), tile, edge, r, selected, star, p, &mut self.hits);
            if selected {
                live_ui::rail_mark(ui.painter(), Rect::from_min_size(pos2(edge, tile.center().y - 12.0), vec2(3.0, 24.0)), p.foreground);
            }
            if resp.hovered() {
                hot = Some((r.room_id.clone(), tile.top()));
            }
            if resp.hovered() && !selected && r.unread.is_none() {
                live_ui::rail_mark(ui.painter(), Rect::from_min_size(pos2(edge, tile.center().y - 4.0), vec2(4.0, 8.0)), p.muted_fg);
            }
            self.hits.insert(format!("convos_slot_{i}"), tile);
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() {
                go = Some((r.room_id.clone(), "main".to_string()));
            }
            // right click: the room's menu, the same as its tile in the rail's list (folders.rs `rail_room`; web
            // PinnedRooms → RailRoom `onmenu`)
            menu |= ContextMenu::new(&resp).kind(Kind::Dropdown).width(crate::room_menu::WIDTH).show(|m| self.room_menu_items(m, r, false, false, p)).is_some();
        }
        if menu {
            hot = None;
            self.convos.room = None;
        }
        self.hits.insert("convos_section".into(), Rect::from_min_max(pos2(block.left(), cube.y + 24.0), block.max));
        if std::env::var("DECO_ACTIVE_CONVOS").is_ok_and(|v| v == "hover") && hot.is_none() && !menu {
            hot = Some((tiles[0].room_id.clone(), center(0).y - 18.0));
        }
        let titles: Vec<(String, String)> = tiles.iter().map(|r| (r.room_id.clone(), r.title.clone())).collect();
        if let Some(g) = self.convos_panel(ui.ctx(), block, edge + self.rail_ui.width, hot, &titles, p).or(go) {
            self.open_room_at(&g.0, &g.1);
        }
        // the rail's rule sits 8 under the cube's button (its centre + 20); now 8 under the block
        block.bottom() - (cube.y + 20.0)
    }

    /// The hover panel: opens on the frame the pointer enters a tile, no fade, ⌘K's surface (`palette::frame`) over the
    /// sidebar, its left edge OVERLAP inside the rail (`rail_edge`: the card's outline), level with the tile; stays while
    /// the pointer is on the block, the panel or the gap between them, closes a moment after it leaves them, on Esc or
    /// on a click on a row (which returns that place). Another tile under the pointer shows that room's list.
    fn convos_panel(&mut self, ctx: &egui::Context, block: Rect, rail_edge: f32, hot: Option<(String, f32)>, titles: &[(String, String)], p: &Palette) -> Option<(String, String)> {
        let (at_id, rect_id, shut_id) = (egui::Id::new("convos_left"), egui::Id::new("convos_panel_rect"), egui::Id::new("convos_shut"));
        let held = std::env::var("DECO_ACTIVE_CONVOS").is_ok_and(|v| v == "hover");
        let (t, hover, esc) = ctx.input(|i| (i.time, i.pointer.hover_pos(), i.key_pressed(egui::Key::Escape)));
        let last: Option<Rect> = ctx.data(|d| d.get_temp(rect_id));
        let on_tiles = hot.is_some();
        // the panel's left edge: OVERLAP into the rail, past the block
        let x = (rail_edge - OVERLAP).max(block.right());
        // the gap from the block to the panel, so a pointer crossing it slowly doesn't close it
        let bridge = Rect::from_min_max(pos2(block.right(), block.top()), pos2(x, block.bottom()));
        let inside = on_tiles || hover.is_some_and(|q| last.is_some_and(|r| r.contains(q) || block.contains(q) || bridge.contains(q)));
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
        // a tile under the pointer: its room (the panel follows it from tile to tile)
        if let Some(h) = hot.filter(|_| !shut) {
            if self.convos.room.as_ref().map(|r| &r.0) != Some(&h.0) {
                self.convos.room = Some(h);
                self.pins_read(false, false);
            }
        }
        let open = held || (!shut && panel_open(on_tiles, was_open, left.map(|l| t - l)));
        let Some((room, top)) = self.convos.room.clone().filter(|_| open) else {
            self.convos.room = None;
            ctx.data_mut(|d| {
                d.remove::<f64>(at_id);
                d.insert_temp(shut_id, shut && inside);
            });
            return None;
        };
        if let Some(l) = left {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((GRACE - (t - l)).max(0.0) + 0.01));
        }
        let title = titles.iter().find(|r| r.0 == room).map(|r| r.1.clone()).unwrap_or_default();
        let icon = self.rooms.iter().find(|r| r.room_id == room).and_then(|r| r.icon);
        let rows = self.pin_rows(&room);
        let phase = self.convos.phase;
        let now = live_ui::now_ms();
        let mut go = None;
        let mut retry = false;
        let pad = 6.0;
        // level with the tile, the frame's margin above it
        let at = pos2(x, top - pad - 1.0);
        let screen = ctx.content_rect();
        let tall = rows_height(rows.len().max(1)).min(list_height(screen, at.y, pad));
        let dark = ds::is_dark(ctx);
        let still = ds::motion::reduce_motion();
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
                    let head = ui.painter().layout(title.clone(), ds::font(crate::ds::text::XS.size, ds::weight::REGULAR), p.muted_fg, w - 16.0);
                    ui.painter().galley(pos2(h.left() + 8.0, h.center().y - head.size().y / 2.0), head, p.muted_fg);
                    egui::ScrollArea::vertical().id_salt("convos_scroll").min_scrolled_height(tall).max_height(tall).show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, GAP);
                        if rows.is_empty() {
                            // loading, failed (a click tries again) or nothing for you here: three different lines
                            let (text, again) = match phase {
                                Phase::Error => (format!("{} {}", i18n::tr("Não deu para carregar suas threads."), i18n::tr("Tentar de novo")), true),
                                Phase::Ready => (i18n::tr("Nenhuma thread sua nesta sala.").to_string(), false),
                                Phase::Idle | Phase::Loading => (i18n::tr("Carregando…").to_string(), false),
                            };
                            let (cell, resp) = ui.allocate_exact_size(vec2(w, ROW_H), if again { Sense::click() } else { Sense::hover() });
                            if again && resp.hovered() {
                                ui.painter().rect_filled(cell, radius::LG, p.accent);
                            }
                            let g = ui.painter().layout(text, ds::meta(), p.muted_fg, w - 16.0);
                            ui.painter().galley(pos2(cell.left() + 8.0, cell.center().y - g.size().y / 2.0), g, p.muted_fg);
                            self.hits.insert("convos_state".into(), cell);
                            retry = again && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                        }
                        for (i, r) in rows.iter().enumerate() {
                            let (cell, resp) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::click());
                            // ⌘K's highlighted row
                            let lit = resp.hovered();
                            if lit {
                                ui.painter().rect_filled(cell, radius::LG, p.accent);
                            }
                            // the surface under the icon's corner marks (their ring)
                            let under = if lit { p.accent } else { p.card };
                            let tile = Rect::from_min_size(cell.min + vec2(8.0, 12.0), Vec2::splat(28.0));
                            crate::avatar::paint_room(ui.ctx(), ui.painter(), tile, &title, radius::MD, icon.map(|v| (room.as_str(), v)));
                            // who opened the thread, at the icon's bottom right, ringed as a group face's second face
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
                            // line 1: the thread, when
                            let when = r.last.as_ref().filter(|l| l.2 > 0).map(|l| crate::inbox::since(l.2 as f64, now as f64)).unwrap_or_default();
                            let wg = ui.painter().layout_no_wrap(when, ds::meta(), p.muted_fg);
                            let wx = cell.right() - 8.0 - wg.size().x;
                            let mut job = egui::text::LayoutJob::default();
                            let weight = if r.bold { ds::weight::SEMIBOLD } else { ds::weight::REGULAR };
                            job.append(&r.title, 0.0, egui::TextFormat::simple(ds::body(weight), p.foreground));
                            job.wrap = egui::text::TextWrapping::truncate_at_width(wx - 8.0 - x);
                            let g = ui.painter().layout_job(job);
                            ui.painter().galley(pos2(x, cell.top() + 8.0), g, p.foreground);
                            ui.painter().galley(pos2(wx, cell.top() + 10.0), wg, p.muted_fg);
                            // line 2: who: the latest line
                            let g = ui.painter().layout_job(last_line(r.last.as_ref(), cell.right() - 8.0 - x, p));
                            ui.painter().galley(pos2(x, cell.top() + 28.0), g, p.foreground);
                            self.hits.insert(format!("convos_row_{i}"), cell);
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                go = Some((room.clone(), r.thread.clone()));
                            }
                        }
                    });
                    // the foot: the room itself
                    let (cell, resp) = ui.allocate_exact_size(vec2(w, FOOT - 2.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(cell, radius::LG, p.accent);
                    }
                    ui.painter().text(pos2(cell.left() + 8.0, cell.center().y), egui::Align2::LEFT_CENTER, i18n::tr("Abrir sala"), ds::body(ds::weight::REGULAR), p.foreground);
                    self.hits.insert("convos_open_room".into(), cell);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        go = Some((room.clone(), "main".to_string()));
                    }
                });
            ui.painter().set(under, egui::Shape::Vec(elevation::outer(framed.response.rect, radius::SURFACE, &shadow(dark))));
        });
        if retry {
            self.pins_read(true, false);
        }
        if turning && !still {
            ds::motion::loop_frame(ctx);
        }
        let rect = area.response.rect;
        self.hits.insert("convos_panel".into(), rect);
        shut |= go.is_some() || (esc && !held);
        if shut {
            self.convos.room = None;
        }
        ctx.data_mut(|d| {
            d.insert_temp(rect_id, rect);
            d.insert_temp(shut_id, shut);
        });
        go
    }
}

/// The panel's foot ("Abrir sala") with its gap.
const FOOT: f32 = 34.0;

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

/// The longest the panel's list gets when the panel starts at `top`: its foot as far from the window's foot as `top` is from
/// the window's top, less the frame (`pad` and its 1 px outline at both ends), the 24 px header with its 2 px gap and
/// the foot ("Abrir sala", FOOT).
fn list_height(screen: Rect, top: f32, pad: f32) -> f32 {
    (screen.bottom() - (top - screen.top()) - top - 2.0 * (pad + 1.0) - 26.0 - FOOT).max(120.0)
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
        None => {}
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
