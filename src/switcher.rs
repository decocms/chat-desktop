//! Ctrl+Tab: a room switcher that behaves like macOS ⌘Tab. Ctrl+Tab (Ctrl held) opens a glass panel on the previous
//! room; Tab / → / ↓ go on, Shift+Tab / ← / ↑ go back, releasing Ctrl opens the highlighted room (a quick tap jumps
//! straight back), Esc cancels, Enter or a click opens. Rooms by recency of use in this app (kept in eframe storage),
//! the rest by last activity. Keys are taken out of the raw input before egui sees them, so no widget (the composer,
//! egui's Tab focus traversal) gets them. `DECO_SWITCHER=1` keeps it open (screenshots).

use crate::App;
use crate::api::RoomRef;
use crate::theme::Palette;
use egui::{Color32, Event, FontId, Key, Rect, Sense, Stroke, Vec2, pos2, vec2};
use std::time::Instant;

pub const MRU_KEY: &str = "switcher_mru";

#[derive(Default)]
pub struct Switcher {
    /// Room ids, most recently opened first.
    pub mru: Vec<String>,
    /// The open session: its rooms (the current one first) and the highlighted one.
    pub items: Vec<RoomRef>,
    pub sel: usize,
    pub since: Option<Instant>,
    /// DECO_SWITCHER: open as if Ctrl were held, never commits.
    pub pinned: bool,
}

/// The current room, then the rooms opened in this app (most recent first), then the rest by last activity.
pub fn order(rooms: &[RoomRef], mru: &[String], current: Option<&str>) -> Vec<RoomRef> {
    let rank = |id: &str| if current == Some(id) { Some(0) } else { mru.iter().position(|m| m == id).map(|i| i + 1) };
    let mut v = rooms.to_vec();
    v.sort_by(|a, b| match (rank(&a.room_id), rank(&b.room_id)) {
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => b.last_activity.cmp(&a.last_activity),
    });
    v
}

pub fn touch(mru: &mut Vec<String>, id: &str) {
    if mru.first().is_some_and(|m| m == id) {
        return;
    }
    mru.retain(|m| m != id);
    mru.insert(0, id.to_string());
    mru.truncate(200);
}

impl Switcher {
    pub fn active(&self) -> bool {
        self.since.is_some()
    }

    /// Opens on the previous room (Shift: the last one, as ⌘⇧Tab).
    pub fn start(&mut self, rooms: &[RoomRef], current: Option<&str>, back: bool) {
        // one row, like ⌘Tab: the 12 most recent rooms (⌘K reaches the rest)
        self.items = order(rooms, &self.mru, current);
        self.items.truncate(12);
        if self.items.is_empty() {
            return;
        }
        self.since = Some(Instant::now());
        self.sel = 0;
        self.step(if back { -1 } else { 1 });
    }

    pub fn step(&mut self, d: i32) {
        let n = self.items.len() as i32;
        if n > 0 {
            self.sel = (self.sel as i32 + d).rem_euclid(n) as usize;
        }
    }

    /// Closes; the highlighted room's id, to open.
    pub fn finish(&mut self) -> Option<String> {
        self.since.take()?;
        self.items.get(self.sel).map(|r| r.room_id.clone())
    }

    pub fn cancel(&mut self) {
        self.since = None;
    }
}

impl App {
    /// From raw_input_hook, before egui sees the frame's input: takes the switcher's keys out of it.
    pub(crate) fn switcher_input(&mut self, raw: &mut egui::RawInput) {
        if let Some(id) = &self.room_id {
            touch(&mut self.switcher.mru, id);
        }
        let s = &mut self.switcher;
        if s.pinned && !s.active() && self.room.is_some() {
            s.start(&self.rooms, self.room_id.as_deref(), false);
        }
        let (rooms, current) = (&self.rooms, self.room_id.as_deref());
        let (mut commit, mut cancel, mut up) = (false, false, false);
        raw.events.retain(|e| {
            // Ctrl let go: egui-winit has no key event for it, only the new modifiers (also sent on focus loss)
            match e {
                Event::ModifiersChanged(m) if s.active() => up |= !m.ctrl,
                Event::WindowFocused(false) => cancel = true,
                _ => {}
            }
            let Event::Key { key, pressed, modifiers, .. } = e else { return true };
            let active = s.active();
            match key {
                Key::Tab if modifiers.ctrl || active => {
                    if *pressed && !active {
                        s.start(rooms, current, modifiers.shift);
                    } else if *pressed {
                        s.step(if modifiers.shift { -1 } else { 1 });
                    }
                }
                Key::ArrowRight | Key::ArrowDown if active => s.step(*pressed as i32),
                Key::ArrowLeft | Key::ArrowUp if active => s.step(-(*pressed as i32)),
                Key::Escape if active => cancel |= *pressed,
                Key::Enter if active => commit |= *pressed,
                _ => return true,
            }
            false
        });
        if cancel {
            s.cancel();
        }
        if commit || (up && !s.pinned) {
            if let Some(id) = s.finish() {
                self.open_room(&id);
            }
        }
    }

    /// The panel, over everything: glass (blur.rs), the rooms' icons, the highlighted one's name.
    pub(crate) fn switcher_ui(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(since) = self.switcher.since else { return };
        let dark = ctx.theme() == egui::Theme::Dark;
        let items = self.switcher.items.clone();
        let n = items.len();
        // macOS sizes: 128 pt cells (a 104 pt icon in a rounded highlight), shrunk to fit; wrapped below 56 pt.
        let screen = ctx.content_rect();
        let pad = 14.0;
        let room = (screen.width() - 80.0 - 2.0 * pad).max(56.0);
        let cell = (room / n as f32).clamp(56.0, 128.0);
        let cols = ((room / cell).floor() as usize).clamp(1, n);
        let rows = n.div_ceil(cols);
        let name_h = 30.0;
        let size = vec2(cols as f32 * cell + 2.0 * pad, rows as f32 * cell + 2.0 * pad + name_h);
        let panel = Rect::from_center_size(screen.center(), size);
        let radius = 24.0;
        // fade and grow in over 120 ms
        let t = (since.elapsed().as_secs_f32() / 0.12).min(1.0);
        let e = 1.0 - (1.0 - t).powi(3);
        if t < 1.0 {
            ctx.request_repaint();
        }
        let shown = Rect::from_center_size(panel.center(), panel.size() * (0.94 + 0.06 * e));
        let mut go = None;
        egui::Area::new(egui::Id::new("switcher")).order(egui::Order::Foreground).fixed_pos(panel.min).interactable(true).show(ctx, |ui| {
            ui.set_min_size(panel.size());
            let painter = ui.painter().clone();
            painter.add(crate::blur::callback(shown, panel, radius, if dark { 0.55 } else { 0.22 }, e));
            let glass = if !crate::blur::works() { 0.96 } else if dark { 0.55 } else { 0.4 };
            painter.rect_filled(shown, radius, p.card.gamma_multiply(glass * e));
            painter.rect_stroke(shown, radius, Stroke::new(1.0, Color32::from_white_alpha(if dark { 34 } else { 140 }).gamma_multiply(e)), egui::StrokeKind::Inside);
            painter.rect_stroke(shown, radius, Stroke::new(1.0, Color32::from_black_alpha(if dark { 160 } else { 22 }).gamma_multiply(e)), egui::StrokeKind::Outside);
            let mut painter = painter;
            painter.multiply_opacity(e);
            self.hits.insert("switcher".into(), panel);
            let icon = cell * 0.8125;
            for (i, r) in items.iter().enumerate() {
                let (row, col) = (i / cols, i % cols);
                // a short last row is centred, as the Dock would
                let in_row = if row + 1 == rows { n - row * cols } else { cols };
                let x0 = panel.center().x - in_row as f32 * cell / 2.0;
                let c = Rect::from_min_size(pos2(x0 + col as f32 * cell, panel.top() + pad + row as f32 * cell), Vec2::splat(cell));
                let resp = ui.interact(c, egui::Id::new(("switcher_cell", i)), Sense::click());
                if resp.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                    self.switcher.sel = i;
                }
                if resp.clicked() {
                    self.switcher.sel = i;
                    go = Some(());
                }
                if i == self.switcher.sel {
                    let hl = if dark { Color32::from_white_alpha(38) } else { Color32::from_black_alpha(30) };
                    painter.rect_filled(c.shrink(cell * 0.04), cell * 0.16, hl);
                }
                let tile = Rect::from_center_size(c.center(), Vec2::splat(icon));
                crate::avatar::paint_room(ui.ctx(), &painter, tile, &r.title, icon * 0.225, r.icon.map(|v| (r.room_id.as_str(), v)));
                self.hits.insert(format!("switcher_{i}"), c);
            }
            // the highlighted room's name, under its icon, kept inside the panel
            if let Some(r) = items.get(self.switcher.sel) {
                let (row, col) = (self.switcher.sel / cols, self.switcher.sel % cols);
                let in_row = if row + 1 == rows { n - row * cols } else { cols };
                // under its icon in one row (as macOS); centred when the rooms wrap
                let x = if rows == 1 { panel.center().x - in_row as f32 * cell / 2.0 + (col as f32 + 0.5) * cell } else { panel.center().x };
                let mut job = egui::text::LayoutJob::simple_singleline(r.title.clone(), FontId::proportional(13.0), p.foreground);
                job.wrap = egui::text::TextWrapping::truncate_at_width(panel.width() - 2.0 * pad);
                let g = ui.fonts_mut(|f| f.layout_job(job));
                let half = g.size().x / 2.0;
                let x = x.clamp(panel.left() + pad + half, panel.right() - pad - half);
                let at = pos2(x, panel.bottom() - pad - name_h / 2.0 + 2.0) - g.size() / 2.0;
                painter.galley(at, g, p.foreground);
            }
        });
        if go.is_some() {
            if let Some(id) = self.switcher.finish() {
                self.open_room(&id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(id: &str, last: &str) -> RoomRef {
        RoomRef { room_id: id.into(), title: id.into(), last_activity: last.into(), ..Default::default() }
    }

    #[test]
    fn current_then_recent_then_activity() {
        let rooms = [room("a", "2026-11-01"), room("b", "2026-11-03"), room("c", "2026-11-02"), room("d", "2026-11-04")];
        let mut mru = vec![];
        for id in ["c", "a"] {
            touch(&mut mru, id);
        }
        let ids = |v: Vec<RoomRef>| v.into_iter().map(|r| r.room_id).collect::<Vec<_>>();
        assert_eq!(ids(order(&rooms, &mru, Some("a"))), ["a", "c", "d", "b"]);
        // a room opened outside this app's MRU (DECO_ROOM) still comes first
        assert_eq!(ids(order(&rooms, &mru, Some("b"))), ["b", "a", "c", "d"]);
        touch(&mut mru, "c");
        assert_eq!(mru, ["c", "a"]);
    }

    #[test]
    fn tab_tab_shift_tab_lands_on_the_previous_room() {
        let rooms = [room("a", "3"), room("b", "2"), room("c", "1")];
        let mut s = Switcher::default();
        s.start(&rooms, Some("a"), false);
        assert_eq!(s.sel, 1); // the previous room at once: a quick tap goes there
        s.step(1);
        s.step(-1);
        assert_eq!(s.finish().as_deref(), Some("b"));
        assert!(!s.active());
        // Shift+Ctrl+Tab starts at the end and wraps
        s.start(&rooms, Some("a"), true);
        assert_eq!(s.sel, 2);
        s.step(1);
        assert_eq!(s.sel, 0);
        s.cancel();
        assert_eq!(s.finish(), None);
    }
}
