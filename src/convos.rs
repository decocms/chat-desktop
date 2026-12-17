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
use crate::ds::tooltip::{DsTooltip, Side, Tip};
use egui::{Rect, Sense, Vec2, pos2, vec2};
use std::time::{Duration, Instant};

/// eframe storage keys of "Conversas ativas" (no longer written): sign-out still clears what an older version kept.
pub const KEY: &str = "active_convos";
pub const SLOTS_KEY: &str = "active_convos_slots";
/// eframe storage: "1" when you closed the star's folder.
pub const PINS_CLOSED_KEY: &str = "pins_closed";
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
        threads_of(&self.convos.threads, room)
            .into_iter()
            .map(|t| Row {
                thread: t.thread.clone(),
                title: t.title.clone(),
                last: t.last.as_ref().map(|l| (who(t, &self.me), crate::inbox::preview(&crate::display_text(&l.text)), t.ts as i64)),
                working: busy && t.status == "doing",
                face: t.creator.clone().filter(|c| !c.is_empty()),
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
        let step = 46.0;
        // ponytail: tiles past the window's room are not drawn (the room stays in the rail's list); a scroll if people
        // star that many
        let room_for = ((ui.ctx().content_rect().bottom() - cube.y - 220.0) / step).floor().max(1.0) as usize;
        let tiles: Vec<RoomRef> = pinned(&self.rooms, &self.room_menu.stars, |id| self.is_conversation(id)).into_iter().take(room_for).cloned().collect();
        let n = tiles.len();
        if n == 0 {
            self.convos.room = None;
            return 0.0;
        }
        // the star right under the cube, the tiles under the star
        let star_c = pos2(cube.x, cube.y + step);
        let center = |i: usize| pos2(cube.x, star_c.y + step * (i + 1) as f32);
        let open = !self.convos.closed;
        // the block: an open folder's (48 wide, rounded 16, sidebar-accent), around the star and the tiles; closed: none
        let block = Rect::from_min_max(pos2(cube.x - 24.0, star_c.y - 24.0), pos2(cube.x + 24.0, if open { center(n - 1).y + 24.0 } else { star_c.y + 24.0 }));
        if open {
            ui.painter().rect_filled(block, 16.0, p.sidebar_accent);
        }
        let here = !self.nav.home && self.room_id.as_deref().is_some_and(|id| tiles.iter().any(|r| r.room_id == id));
        let star_tile = Rect::from_center_size(star_c, Vec2::splat(36.0));
        let sr = ui.interact(star_tile, egui::Id::new("convos_star"), Sense::click());
        if sr.hovered() {
            ui.painter().rect_filled(star_tile, 12.0, if open { p.sidebar } else { p.sidebar_accent });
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
            return block.bottom() + 4.0 - (cube.y + 20.5);
        }
        let mut hot = None;
        let mut go = None;
        let still = std::env::var_os("DECO_SCREENSHOT").is_some() || std::env::var_os("DECO_PROBE").is_some();
        let star = if still { 0.0 } else { (ui.input(|i| i.time) % 1.0) as f32 };
        for (i, r) in tiles.iter().enumerate() {
            let tile = Rect::from_center_size(center(i), Vec2::splat(36.0));
            let resp = ui.interact(tile.expand(4.0), egui::Id::new(("convos_tile", i)), Sense::click());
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
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                go = Some((r.room_id.clone(), "main".to_string()));
            }
        }
        self.hits.insert("convos_section".into(), Rect::from_min_max(pos2(block.left(), cube.y + 24.0), block.max));
        if std::env::var("DECO_ACTIVE_CONVOS").is_ok_and(|v| v == "hover") && hot.is_none() {
            hot = Some((tiles[0].room_id.clone(), center(0).y - 18.0));
        }
        let titles: Vec<(String, String)> = tiles.iter().map(|r| (r.room_id.clone(), r.title.clone())).collect();
        if let Some(g) = self.convos_panel(ui.ctx(), block, edge + self.rail_ui.width, hot, &titles, p).or(go) {
            self.open_room_at(&g.0, &g.1);
        }
        // the rail's rule sits 20.5 under the cube's centre; now 4 under the block
        block.bottom() + 4.0 - (cube.y + 20.5)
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
                    let head = ui.painter().layout(title.clone(), ds::font(12.0, ds::weight::REGULAR), p.muted_fg, w - 16.0);
                    ui.painter().galley(pos2(h.left() + 8.0, h.center().y - head.size().y / 2.0), head, p.muted_fg);
                    egui::ScrollArea::vertical().id_salt("convos_scroll").min_scrolled_height(tall).max_height(tall).show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, GAP);
                        if rows.is_empty() {
                            // loading, failed (a click tries again) or nothing for you here: three different lines
                            let (text, again) = match phase {
                                Phase::Error => (format!("{} {}", i18n::tr("Não foi possível carregar suas threads."), i18n::tr("Tentar de novo")), true),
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
                            let when = r.last.as_ref().filter(|l| l.2 > 0).map(|l| crate::short_ago(l.2, now)).unwrap_or_default();
                            let wg = ui.painter().layout_no_wrap(when, ds::meta(), p.muted_fg);
                            let wx = cell.right() - 8.0 - wg.size().x;
                            let mut job = egui::text::LayoutJob::default();
                            job.append(&r.title, 0.0, egui::TextFormat::simple(ds::body(ds::weight::SEMIBOLD), p.foreground));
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
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn room(id: &str, star: Option<f64>) -> RoomRef {
        RoomRef { room_id: id.into(), title: id.into(), favorite_at: star, ..Default::default() }
    }

    fn thread(book: &str, id: &str, ts: f64, done: bool) -> InboxThread {
        InboxThread { book_id: book.into(), thread: id.into(), title: id.into(), ts, done, ..Default::default() }
    }

    #[test]
    fn the_pins_are_every_starred_room_in_the_order_of_the_stars() {
        let rooms = [room("a", None), room("b", Some(30.0)), room("c", Some(10.0)), room("d", Some(20.0)), room("e", Some(5.0)), room("dm", Some(1.0))];
        let mut stars = std::collections::HashMap::new();
        let ids = |stars: &std::collections::HashMap<String, bool>| pinned(&rooms, stars, |id| id == "dm").iter().map(|r| r.room_id.clone()).collect::<Vec<_>>();
        // not 3: as many as starred; never a DM
        assert_eq!(ids(&stars), ["e", "c", "d", "b"]);
        // a star just clicked: in at the end; taken away: out at once
        stars.insert("a".to_string(), true);
        stars.insert("c".to_string(), false);
        assert_eq!(ids(&stars), ["e", "d", "b", "a"]);
    }

    #[test]
    fn a_tiles_list_is_only_its_rooms_open_threads_newest_first() {
        let all = [thread("a", "e1", 1.0, false), thread("b", "e2", 5.0, false), thread("a", "e3", 3.0, false), thread("a", "e4", 9.0, true)];
        assert_eq!(threads_of(&all, "a").iter().map(|t| t.thread.as_str()).collect::<Vec<_>>(), ["e3", "e1"]);
        assert!(threads_of(&all, "z").is_empty());
    }

    #[test]
    fn one_read_per_30_s_for_every_tile_and_a_retry_at_once() {
        let mut c = Convos::default();
        let t0 = Instant::now();
        assert!(c.due(false, t0), "the first open reads");
        c.asked = Some(t0);
        assert!(!c.due(false, t0 + Duration::from_secs(29)), "another tile, another open: what it has");
        assert!(c.due(true, t0 + Duration::from_secs(1)), "\"Tentar de novo\"");
        assert!(c.due(false, t0 + FRESH));
        // a failure keeps the rows it had and says so
        c.answered(Ok(vec![thread("a", "e1", 1.0, false)]));
        c.answered(Err("down".into()));
        assert_eq!((c.phase, c.threads.len()), (Phase::Error, 1));
    }

    #[test]
    fn a_rows_who_is_you_an_agent_or_the_persons_name() {
        let mut t = thread("a", "e1", 1.0, false);
        assert_eq!(who(&t, "me@x.test"), "");
        t.last = Some(crate::inbox::ThreadLast { author: "me@x.test".into(), text: "oi".into(), ..Default::default() });
        assert_eq!(who(&t, "me@x.test"), i18n::tr("Você"));
        t.last = Some(crate::inbox::ThreadLast { author: "me@x.test".into(), kind: Some("agent".into()), name: Some("claude".into()), ..Default::default() });
        assert_eq!(who(&t, "me@x.test"), "claude");
        t.last = Some(crate::inbox::ThreadLast { author: "ana@x.test".into(), author_name: Some("Ana".into()), ..Default::default() });
        assert_eq!(who(&t, "me@x.test"), "Ana");
        t.last = Some(crate::inbox::ThreadLast { author: "bia@x.test".into(), ..Default::default() });
        assert_eq!(who(&t, "me@x.test"), "bia");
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
        // the panel: the frame's outline and margin, the header (24 + 2), the list, the foot, the margin and outline again
        let bottom = top + 1.0 + pad + 26.0 + list_height(screen, top, pad) + FOOT + pad + 1.0;
        assert_eq!(screen.bottom() - bottom, top - screen.top());
    }

    #[test]
    fn a_rows_latest_line_is_one_line_cut_with_an_ellipsis() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let last = ("claude".to_string(), "Corrigido: a lista da sala fixada mostra só as threads dela.\n\nE segue".repeat(3), 1);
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
        let last = ("claude".to_string(), "CI verde".to_string(), 1);
        assert_eq!(last_line(Some(&last), 300.0, &crate::theme::LIGHT).text, "claude: CI verde");
    }

    #[test]
    fn the_panel_is_as_tall_as_its_rows_and_scrolls_past_the_window() {
        let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(1200.0, 800.0));
        let cap = list_height(screen, 18.0, 6.0);
        assert_eq!(rows_height(3), 3.0 * 52.0 + 2.0 * 2.0);
        assert!(rows_height(3).min(cap) < cap);
        assert_eq!(rows_height(40).min(cap), cap);
    }
}
