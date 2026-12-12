//! The cube's hover list (Gui, 2026-12-12): your threads of every room at a glance, from any room, and a click goes
//! straight to the thread. It takes the place of "Conversas ativas" (three tiles in a block on the rail and a panel of
//! 30 conversations: too big and in the way). Nothing is drawn on the rail: the pointer resting on the cube opens a
//! small panel beside it (⌘K's surface), the threads of `GET /api/inbox/threads` (inbox.rs `InboxThread`, the home's
//! one list), the latest first as the web's Inbox: who spoke last with the room's tile at the corner, the title and the
//! time, then "room · who: line" and the red number. Not on the home, which is that list.
//!
//! Reads: the answer the home already has, and one more read when it is older than 30 s (live.rs `In::InboxPeek`),
//! failures included. bench/threads-hover.sh drives it.

use crate::App;
use crate::ds::elevation::{self, Css};
use crate::ds::{self, radius};
use crate::inbox::{self, InboxThread};
use crate::theme::Palette;
use crate::{i18n, palette};
use egui::{Align2, FontId, Id, Key, Modifiers, Rect, Sense, Vec2, pos2, vec2};

/// eframe storage of "Conversas ativas" (its recency list and its tiles): account data nothing reads any more, still
/// removed on a sign-out.
pub const OLD_KEYS: [&str; 2] = ["active_convos", "active_convos_slots"];

/// Seconds the pointer rests on the cube before the panel opens, and the panel stays after it left both.
const REST: f64 = 0.15;
const GRACE: f64 = 0.15;
const W: f32 = 320.0;
const ROW_H: f32 = 58.0;
/// The rows in view before the list scrolls: the half row says there is more.
const ROWS: f32 = 8.5;
const PAD: f32 = 6.0;

/// Whether the panel is open, a step a frame. No egui here.
#[derive(Default)]
pub struct Hover {
    pub open: bool,
    /// Opened with → on the cube: the focus is in it, and it stays until Esc, a click or the focus leaves.
    pub keys: bool,
    /// … and the focus went in (it waits on the cube while the list loads).
    landed: bool,
    /// The panel last frame (None: closed).
    pub rect: Option<Rect>,
    /// Since when the pointer rests on the cube (closed), or is away from both (open).
    since: Option<f64>,
    /// Closed by a click or Esc: not again until the pointer leaves the cube.
    hush: bool,
}

impl Hover {
    /// This frame at `t`, the pointer on the cube or inside the panel. How long until the next change, to repaint then.
    fn step(&mut self, t: f64, cube: bool, panel: bool) -> Option<f64> {
        self.hush &= cube;
        let pending = if self.open { !cube && !panel && !self.keys } else { cube && !self.hush };
        if !pending {
            self.since = None;
            return None;
        }
        let left = (if self.open { GRACE } else { REST }) - (t - *self.since.get_or_insert(t));
        if left > 0.0 {
            return Some(left);
        }
        self.open = !self.open;
        self.since = None;
        None
    }

    fn close(&mut self) {
        *self = Hover { hush: true, ..Default::default() };
    }
}

/// The rows: open threads, one each, the latest first (web threadInbox.ts threadInboxRows).
pub fn rows(threads: &[InboxThread]) -> Vec<&InboxThread> {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<&InboxThread> = threads
        .iter()
        .filter(|t| !t.done && !matches!(t.status.as_str(), "done" | "dismissed") && seen.insert((&t.book_id, &t.thread)))
        .collect();
    out.sort_by(|a, b| b.ts.total_cmp(&a.ts));
    out
}

/// Who spoke last, for the row's face: an agent (its kind), or a person's email; nobody yet: who opened the thread.
fn speaker(t: &InboxThread) -> (Option<&str>, &str) {
    match &t.last {
        Some(l) if l.kind.as_deref() == Some("agent") => (Some(l.via.as_deref().unwrap_or("claude")), &l.author),
        Some(l) => (None, &l.author),
        None => (t.creator_agent.as_ref().map(|a| a.via.as_deref().unwrap_or("claude")), t.creator.as_deref().unwrap_or_default()),
    }
}

impl App {
    /// After the cube is drawn at `cube` (its response): opens, draws and closes the panel.
    pub(crate) fn threads_hover(&mut self, ui: &egui::Ui, cube: Rect, resp: &egui::Response, p: &Palette) {
        let ctx = ui.ctx().clone();
        if self.nav.home || resp.clicked() {
            return self.threads_hover.close();
        }
        // → on the focused cube (egui would move the focus to the widget at its right)
        if resp.has_focus() {
            let filter = egui::EventFilter { horizontal_arrows: true, ..Default::default() };
            ctx.memory_mut(|m| m.set_focus_lock_filter(resp.id, filter));
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowRight)) {
                self.threads_hover = Hover { open: true, keys: true, ..Default::default() };
                self.read_threads(false);
            }
        }
        let (t, at) = ctx.input(|i| (i.time, i.pointer.hover_pos()));
        // the gap between the cube and the panel counts as the panel
        let inside = at.is_some_and(|q| self.threads_hover.rect.is_some_and(|r| r.contains(q) || Rect::from_min_max(cube.min, pos2(r.left(), cube.bottom())).contains(q)));
        let was = self.threads_hover.open;
        if let Some(wait) = self.threads_hover.step(t, resp.hovered(), inside) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait + 0.005));
        }
        if !self.threads_hover.open {
            self.threads_hover.rect = None;
            return;
        }
        if !was {
            self.read_threads(false);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.threads_hover.keys {
                resp.request_focus();
            }
            return self.threads_hover.close();
        }
        self.threads_panel(&ctx, cube, p);
    }

    /// Asks for the threads: live.rs reads at most once in 30 s, unless the person asked again (`again`).
    fn read_threads(&self, again: bool) {
        if !self.inbox.demo {
            self.tx.send(crate::Cmd::InboxPeek(again)).ok();
        }
    }

    fn threads_panel(&mut self, ctx: &egui::Context, cube: Rect, p: &Palette) {
        let threads = self.inbox.data.as_ref().and_then(|d| d.for_you.clone());
        let list = threads.as_deref().map(rows);
        let here = self.place().map(|(r, v)| (r, match v { crate::View::Main => "main".to_string(), crate::View::Epic(e) => e }));
        let now = crate::live_ui::now_ms() as f64;
        let (mut go, mut again, mut home, mut focused) = (None, false, false, false);
        let land = self.threads_hover.keys && !self.threads_hover.landed;
        let mut landed = false;
        let keys = self.threads_hover.keys;
        let top = cube.top();
        // the header, the foot and the frame around the list; the window's foot, 8 short
        let room = ctx.content_rect().bottom() - 8.0 - top - 2.0 * (PAD + 1.0) - 24.0 - 40.0;
        let tall = (ROWS * ROW_H).min(room).max(ROW_H);
        let dark = ds::is_dark(ctx);
        let area = egui::Area::new(Id::new("threads_hover")).order(egui::Order::Foreground).fixed_pos(pos2(cube.right() + 8.0, top)).fade_in(false).show(ctx, |ui| {
            let under = ui.painter().add(egui::Shape::Noop);
            let framed = palette::frame(p).inner_margin(PAD).show(ui, |ui| {
                ui.set_width(W);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let (h, _) = ui.allocate_exact_size(vec2(W, 24.0), Sense::hover());
                ui.painter().text(pos2(h.left() + 8.0, h.center().y), Align2::LEFT_CENTER, i18n::tr("Suas threads"), ds::font(12.0, ds::weight::MEDIUM), p.muted_fg);
                match &list {
                    Some(l) if l.is_empty() => {
                        let (r, _) = ui.allocate_exact_size(vec2(W, 2.0 * ROW_H), Sense::hover());
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, i18n::tr("Nada pra você agora."), ds::body(ds::weight::REGULAR), p.muted_fg);
                        self.hits.insert("threads_hover_empty".into(), r);
                    }
                    Some(l) => {
                        egui::ScrollArea::vertical().id_salt("threads_hover_scroll").max_height(tall).show(ui, |ui| {
                            for (i, t) in l.iter().enumerate() {
                                let (cell, resp) = ui.allocate_exact_size(vec2(W, ROW_H), Sense::click());
                                if i == 0 && land {
                                    resp.request_focus();
                                    landed = true;
                                }
                                focused |= resp.has_focus();
                                if keys && resp.gained_focus() {
                                    resp.scroll_to_me(None);
                                }
                                let current = here.as_ref().is_some_and(|(r, e)| *r == t.book_id && *e == t.thread);
                                let fill = if current { Some(p.sidebar_accent) } else if resp.hovered() || (keys && resp.has_focus()) { Some(p.accent) } else { None };
                                if let Some(c) = fill {
                                    ui.painter().rect_filled(cell.shrink2(vec2(0.0, 1.0)), radius::LG, c);
                                }
                                if keys && resp.has_focus() {
                                    elevation::focus_ring(ui.painter(), cell.shrink(2.0), radius::LG, ds::colors(ctx).ring);
                                }
                                let unread = self.thread_counts.get(&t.book_id).and_then(|c| c.get(&t.thread)).copied().unwrap_or(0);
                                self.thread_line(ui, cell, t, unread, fill.unwrap_or(p.card), now, p);
                                if ui.is_rect_visible(cell) {
                                    self.hits.insert(format!("threads_hover_{i}"), cell);
                                }
                                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    go = Some((t.book_id.clone(), t.thread.clone()));
                                }
                            }
                        });
                    }
                    // "could not read" is never "nothing for you"
                    None if self.inbox.error.is_some() => {
                        let (r, _) = ui.allocate_exact_size(vec2(W, 44.0), Sense::hover());
                        ui.painter().text(pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, i18n::tr("Não foi possível carregar suas threads."), ds::body(ds::weight::REGULAR), p.foreground);
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            let retry = crate::panels::button(ui, i18n::tr("Tentar de novo"), false, p);
                            if land {
                                retry.request_focus();
                                landed = true;
                            }
                            focused |= retry.has_focus();
                            again = retry.clicked();
                        });
                        ui.add_space(8.0);
                        self.hits.insert("threads_hover_failed".into(), r);
                    }
                    None => {
                        for i in 0..4 {
                            let (r, _) = ui.allocate_exact_size(vec2(W, ROW_H), Sense::hover());
                            let bar = |y: f32, w: f32| Rect::from_min_size(pos2(r.left() + 50.0, r.top() + y), vec2((W - 62.0) * w, 12.0));
                            ui.painter().circle_filled(pos2(r.left() + 24.0, r.center().y), 16.0, p.muted);
                            ui.painter().rect_filled(bar(14.0, 0.4), 4.0, p.muted);
                            ui.painter().rect_filled(bar(34.0, if i % 2 == 1 { 0.75 } else { 0.92 }), 4.0, p.muted);
                            self.hits.insert("threads_hover_loading".into(), r);
                        }
                    }
                }
                // the foot: the whole list
                let (f, _) = ui.allocate_exact_size(vec2(W, 8.0), Sense::hover());
                ui.painter().hline(f.left() - PAD..=f.right() + PAD, f.center().y, egui::Stroke::new(1.0, p.border));
                let (f, resp) = ui.allocate_exact_size(vec2(W, 32.0), Sense::click());
                if land && list.as_ref().is_some_and(|l| l.is_empty()) {
                    resp.request_focus();
                    landed = true;
                }
                focused |= resp.has_focus();
                if resp.hovered() || (keys && resp.has_focus()) {
                    ui.painter().rect_filled(f, radius::LG, p.accent);
                }
                ui.painter().text(pos2(f.left() + 8.0, f.center().y), Align2::LEFT_CENTER, i18n::tr("Abrir Inbox"), ds::body(ds::weight::MEDIUM), p.foreground);
                self.hits.insert("threads_hover_inbox".into(), f);
                home = resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
            });
            ui.painter().set(under, egui::Shape::Vec(elevation::outer(framed.response.rect, radius::SURFACE, &shadow(dark))));
        });
        self.hits.insert("threads_hover".into(), area.response.rect);
        // the keyboard went somewhere else (Tab out, a click): it closes
        let gone = keys && !land && !focused;
        self.threads_hover.rect = Some(area.response.rect);
        self.threads_hover.landed |= landed;
        if again {
            // the button goes with the error: the focus waits for what the read brings
            self.threads_hover.landed = false;
            self.inbox.error = None;
            self.read_threads(true);
        }
        if let Some((room, thread)) = go {
            self.threads_hover.close();
            self.open_room_at(&room, &thread);
        } else if home {
            self.threads_hover.close();
            self.toggle_home();
        } else if gone && !again {
            self.threads_hover.close();
        }
    }

    /// A row (web ThreadInbox): who spoke last with the room's tile at the corner, the title and the time; under them
    /// "room · who: line" and the red number. `under`: the surface behind it (the corner's ring).
    #[allow(clippy::too_many_arguments)]
    fn thread_line(&self, ui: &egui::Ui, cell: Rect, t: &InboxThread, unread: u32, under: egui::Color32, now: f64, p: &Palette) {
        let painter = ui.painter();
        let face = Rect::from_center_size(pos2(cell.left() + 24.0, cell.center().y), Vec2::splat(32.0));
        let (agent, email) = speaker(t);
        if let Some(via) = agent {
            let (glyph, bg, fg) = crate::theme::agent_glyph(via);
            painter.rect_filled(face, radius::LG, bg);
            painter.text(face.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(15.0), fg);
        } else {
            crate::avatar::paint(ui.ctx(), painter, face, email);
        }
        let tile = Rect::from_center_size(face.max - vec2(4.0, 4.0), Vec2::splat(16.0));
        painter.rect_filled(tile.expand(2.0), 6.0, under);
        let icon = self.rooms.iter().find(|r| r.room_id == t.book_id).and_then(|r| r.icon);
        crate::avatar::paint_room(ui.ctx(), painter, tile, &t.room, 4.0, icon.map(|v| (t.book_id.as_str(), v)));
        let (x, right) = (cell.left() + 50.0, cell.right() - 8.0);
        let (l1, l2) = (cell.center().y - 10.0, cell.center().y + 10.0);
        let strong = unread > 0;
        let put = |job: egui::text::LayoutJob, at: f32, y: f32, w: f32| {
            let mut job = job;
            job.wrap = egui::text::TextWrapping::truncate_at_width(w.max(8.0));
            let g = painter.layout_job(job);
            painter.galley(pos2(at, y - g.size().y / 2.0), g, p.foreground);
        };
        let when = if t.ts > 0.0 { inbox::since(t.ts, now) } else { String::new() };
        let wg = painter.layout_no_wrap(when, ds::meta(), if strong { p.foreground } else { p.muted_fg });
        painter.galley(pos2(right - wg.size().x, l1 - wg.size().y / 2.0), wg.clone(), p.muted_fg);
        let title = egui::text::LayoutJob::simple_singleline(t.title.clone(), ds::body(if strong { ds::weight::SEMIBOLD } else { ds::weight::MEDIUM }), p.foreground);
        put(title, x, l1, right - wg.size().x - 8.0 - x);
        let mut end = right;
        if strong {
            let label = ds::badge::label(unread as u64);
            let w = ds::badge::measure(painter, &label, ds::badge::SIZE);
            ds::badge::paint(painter, pos2(right - w / 2.0, l2), &label, ds::badge::SIZE, None, p);
            end -= w + 6.0;
        }
        put(second_line(t, &self.me, p), x, l2, end - x);
    }
}

/// "room · who: line" (web InboxRow `place` and preview), one paragraph.
fn second_line(t: &InboxThread, me: &str, p: &Palette) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let mut add = |text: &str, weight, color| job.append(text, 0.0, egui::TextFormat::simple(ds::font(12.0, weight), color));
    add(&t.room, ds::weight::MEDIUM, p.foreground.gamma_multiply(0.7));
    if let Some(l) = &t.last {
        let agent = l.kind.as_deref() == Some("agent");
        let named = |n: &Option<String>| n.clone().filter(|n| !n.is_empty());
        let who = if agent {
            named(&l.name).unwrap_or_else(|| "agent".into())
        } else if l.author == me {
            i18n::tr("Você").to_string()
        } else {
            named(&l.author_name).unwrap_or_else(|| l.author.split('@').next().unwrap_or_default().to_string())
        };
        add(" · ", ds::weight::REGULAR, p.muted_fg);
        add(&format!("{who}: "), ds::weight::MEDIUM, p.muted_fg);
        add(&inbox::preview(&l.text), ds::weight::REGULAR, p.muted_fg);
    }
    job
}

/// The dialog's shadow (`glass_panel`) with `shadow-lg` under it, so the panel stands off the sidebar in both themes.
fn shadow(dark: bool) -> Vec<Css> {
    elevation::glass_panel(dark).into_iter().chain(elevation::SHADOW_LG).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inbox::ThreadLast;

    fn th(book: &str, thread: &str, ts: f64) -> InboxThread {
        InboxThread { book_id: book.into(), room: book.into(), thread: thread.into(), title: thread.into(), ts, ..Default::default() }
    }

    #[test]
    fn the_list_is_every_rooms_open_threads_once_the_latest_first() {
        let done = InboxThread { done: true, ..th("a", "d1", 9.0) };
        let dismissed = InboxThread { status: "dismissed".into(), ..th("a", "d2", 8.0) };
        let all = [th("a", "e1", 1.0), done, th("b", "e1", 3.0), th("a", "e1", 1.0), dismissed, th("c", "e2", 2.0)];
        let got: Vec<(&str, &str)> = rows(&all).iter().map(|t| (t.book_id.as_str(), t.thread.as_str())).collect();
        assert_eq!(got, [("b", "e1"), ("c", "e2"), ("a", "e1")]);
        assert!(rows(&[]).is_empty());
    }

    #[test]
    fn it_opens_after_a_rest_on_the_cube_and_closes_after_a_grace() {
        let mut h = Hover::default();
        assert!(h.step(0.0, true, false).is_some() && !h.open, "a pointer passing by opens nothing");
        h.step(0.05, false, false);
        h.step(0.2, true, false);
        assert!(!h.open, "the rest counts again from the next time on the cube");
        h.step(0.36, true, false);
        assert!(h.open);
        h.step(0.4, false, false);
        h.step(0.5, false, true);
        h.step(5.0, false, true);
        assert!(h.open, "a corner cut on the way to the panel, then on it");
        h.step(5.1, false, false);
        h.step(5.3, false, false);
        assert!(!h.open);
    }

    #[test]
    fn a_click_or_esc_keeps_it_shut_until_the_pointer_leaves_the_cube() {
        let mut h = Hover { open: true, ..Default::default() };
        h.close();
        h.step(1.0, true, false);
        h.step(9.0, true, false);
        assert!(!h.open);
        h.step(9.1, false, false);
        h.step(9.2, true, false);
        h.step(9.4, true, false);
        assert!(h.open);
    }

    #[test]
    fn opened_by_the_keyboard_it_does_not_need_the_pointer() {
        let mut h = Hover { open: true, keys: true, ..Default::default() };
        assert_eq!(h.step(1.0, false, false), None);
        h.step(60.0, false, false);
        assert!(h.open);
    }

    #[test]
    fn a_row_says_the_room_and_who_spoke_last() {
        let p = &crate::theme::LIGHT;
        let mut t = th("Financeiro", "e1", 1.0);
        assert_eq!(second_line(&t, "ana@x.test", p).text, "Financeiro");
        assert_eq!(speaker(&InboxThread { creator: Some("bia@x.test".into()), ..t.clone() }), (None, "bia@x.test"));
        t.last = Some(ThreadLast { author: "ana@x.test".into(), text: "oi\n\ntudo".into(), ..Default::default() });
        assert_eq!(second_line(&t, "ana@x.test", p).text, format!("Financeiro · {}: oi · tudo", i18n::tr("Você")));
        assert_eq!(second_line(&t, "bia@x.test", p).text, "Financeiro · ana: oi · tudo");
        t.last = Some(ThreadLast { author: "ana@x.test".into(), kind: Some("agent".into()), name: Some("claude".into()), text: "feito".into(), ..Default::default() });
        assert_eq!(second_line(&t, "ana@x.test", p).text, "Financeiro · claude: feito");
        assert_eq!(speaker(&t).0, Some("claude"));
    }
}
