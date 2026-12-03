//! ⌘K (the web's SearchPalette, app-navigation/search.ts): a dialog 12% from the top, 640 wide, a 56 px search row,
//! results grouped as Salas (the inbox's rooms whose title matches, at once), Épicos and Nas conversas (the
//! `search` tool, 250 ms after typing stops, 2+ characters), ↑↓ to move, ↵ to open, Esc to close.

use crate::ds::radius;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::jobs::Job;
use crate::theme::Palette;
use crate::{App, View};
use egui::{Align2, FontId, Frame, Key, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Search {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    /// The search tool's answer for `result_for`.
    pub result: Option<Value>,
    result_for: String,
    pub loading: bool,
    /// When the typed query goes to the server (250 ms after the last key).
    due: Option<Instant>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Target {
    Room(String),
    Epic(String, String),
    /// room, thread ("main" or an epic id)
    Message(String, String),
}

pub(crate) struct Row {
    group: &'static str,
    title: String,
    detail: String,
    target: Target,
}

impl Search {
    pub fn open(&mut self) {
        *self = Self { open: true, ..Default::default() };
    }

    /// The search tool answered `query`.
    pub fn answered(&mut self, query: &str, r: Result<Value, String>) {
        if query == self.query.trim() {
            self.loading = false;
            self.result = r.ok();
            self.result_for = query.into();
        }
    }
}

fn matches(text: &str, q: &str) -> bool {
    let f = crate::composer::fold;
    q.split_whitespace().all(|w| f(text).contains(&f(w)))
}

impl App {
    pub(crate) fn palette_rows(&self) -> Vec<Row> {
        let s = &self.nav.search;
        let q = s.query.trim();
        let mut rows: Vec<Row> = self
            .rooms
            .iter()
            .filter(|r| q.is_empty() || matches(&r.title, q))
            .map(|r| Row { group: "rooms", title: r.title.clone(), detail: String::new(), target: Target::Room(r.room_id.clone()) })
            .collect();
        if let Some(v) = s.result.as_ref().filter(|_| s.result_for == q) {
            for e in v["epics"].as_array().into_iter().flatten() {
                let (room, id) = (e["room_id"].as_str().unwrap_or(""), e["epic_id"].as_str().unwrap_or(""));
                rows.push(Row { group: "epics", title: e["title"].as_str().unwrap_or("").into(), detail: e["room"].as_str().unwrap_or("").into(), target: Target::Epic(room.into(), id.into()) });
            }
            for m in v["messages"].as_array().into_iter().flatten() {
                let room = m["room_id"].as_str().unwrap_or("");
                let thread = m["thread_id"].as_str().or(m["thread"].as_str()).unwrap_or("main");
                let who = crate::api::split_from(m["from"].as_str().unwrap_or("")).0.to_string();
                let text = crate::api::display_text(m["text"].as_str().unwrap_or(""));
                rows.push(Row { group: "messages", title: text, detail: format!("{} · {who}", m["room"].as_str().unwrap_or("")), target: Target::Message(room.into(), thread.into()) });
            }
        }
        rows
    }

    pub(crate) fn palette_go(&mut self, t: Target) {
        self.nav.search.open = false;
        self.nav.home = false;
        match t {
            Target::Room(r) => self.open_room(&r),
            Target::Epic(r, e) | Target::Message(r, e) => {
                self.open_room(&r);
                if e != "main" {
                    self.view = View::Epic(e);
                }
            }
        }
    }

    /// ⌘K and the rail's search open it; drawn over everything.
    pub(crate) fn palette(&mut self, ctx: &egui::Context, p: &Palette) {
        if !self.nav.search.open {
            return;
        }
        // the debounced search
        let q = self.nav.search.query.trim().to_string();
        if let Some(due) = self.nav.search.due {
            if Instant::now() >= due {
                self.nav.search.due = None;
                if q.chars().count() >= 2 {
                    self.nav.search.loading = true;
                    let query = q.clone();
                    self.nav.jobs.read(Job::Search(q.clone()), move |c| c.call("search", json!({"query": query})));
                }
            } else {
                ctx.request_repaint_after(due - Instant::now());
            }
        }
        let rows = self.palette_rows();
        let n = rows.len();
        let mut go = None;
        let mut close = false;
        ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, Key::Escape) {
                close = true;
            }
            if n > 0 && i.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
                self.nav.search.selected = (self.nav.search.selected + 1) % n;
            }
            if n > 0 && i.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
                self.nav.search.selected = (self.nav.search.selected + n - 1) % n;
            }
            if n > 0 && i.consume_key(egui::Modifiers::NONE, Key::Enter) {
                go = rows.get(self.nav.search.selected.min(n - 1)).map(|r| r.target.clone());
            }
        });
        let screen = ctx.content_rect();
        let w = (screen.width() - 32.0).min(640.0);
        let area = egui::Modal::default_area(egui::Id::new("palette")).anchor(Align2::CENTER_TOP, vec2(0.0, screen.height() * 0.12));
        let modal = egui::Modal::new(egui::Id::new("palette"))
            .area(area)
            .frame(Frame::new().fill(p.card).corner_radius(radius::SURFACE).stroke(Stroke::new(1.0, p.border)))
            .show(ctx, |ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                // the 56 px search row
                let (head, _) = ui.allocate_exact_size(vec2(w, 56.0), Sense::hover());
                icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(head.left() + 26.0, head.center().y), Vec2::splat(20.0)), Icon::Search, 20.0, p.muted_fg);
                let field = egui::Rect::from_min_max(pos2(head.left() + 48.0, head.top()), pos2(head.right() - 56.0, head.bottom()));
                let mut fui = ui.new_child(egui::UiBuilder::new().max_rect(field).layout(egui::Layout::left_to_right(egui::Align::Center)));
                fui.visuals_mut().weak_text_color = Some(p.muted_fg);
                let edit = fui.add(
                    egui::TextEdit::singleline(&mut self.nav.search.query)
                        .id(egui::Id::new("palette_input"))
                        .hint_text(egui::RichText::new(tr("Buscar salas, conversas e arquivos…")).size(16.0))
                        .font(FontId::proportional(16.0))
                        .frame(Frame::NONE)
                        .desired_width(field.width()),
                );
                if !edit.has_focus() {
                    edit.request_focus();
                }
                if edit.changed() {
                    self.nav.search.selected = 0;
                    self.nav.search.due = Some(Instant::now() + Duration::from_millis(250));
                    self.nav.search.loading = self.nav.search.query.trim().chars().count() >= 2;
                }
                kbd(ui, egui::Rect::from_center_size(pos2(head.right() - 30.0, head.center().y), vec2(28.0, 20.0)), "Esc", p);
                ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, p.border));
                // results
                let max_h = (screen.height() * 0.76 - 56.0 - 40.0).max(120.0);
                egui::ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                    ui.add_space(8.0);
                    let mut last = "";
                    for (i, r) in rows.iter().enumerate() {
                        if r.group != last {
                            last = r.group;
                            let label = match r.group {
                                "rooms" => tr("Salas"),
                                "epics" => tr("Épicos"),
                                _ => tr("Nas conversas"),
                            };
                            let (h, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
                            ui.painter().text(pos2(h.left() + 18.0, h.center().y + 2.0), Align2::LEFT_CENTER, label, crate::md::semibold(12.0), p.muted_fg);
                        }
                        let (row, resp) = ui.allocate_exact_size(vec2(w, 48.0), Sense::click());
                        let inner = row.shrink2(vec2(8.0, 2.0));
                        if resp.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                            self.nav.search.selected = i;
                        }
                        let sel = i == self.nav.search.selected;
                        if sel {
                            ui.painter().rect_filled(inner, radius::MD, p.accent);
                        }
                        let icon = egui::Rect::from_center_size(pos2(inner.left() + 26.0, inner.center().y), Vec2::splat(32.0));
                        match &r.target {
                            Target::Room(id) => {
                                let v = self.rooms.iter().find(|x| &x.room_id == id).and_then(|x| x.icon);
                                crate::avatar::paint_room(ui.ctx(), ui.painter(), icon, &r.title, 9.0, v.map(|v| (id.as_str(), v)));
                            }
                            t => {
                                ui.painter().rect_filled(icon, radius::MD, p.muted);
                                let ic = if matches!(t, Target::Epic(..)) { Icon::Branch } else { Icon::Doc };
                                icons::paint(ui.painter(), icon, ic, 16.0, p.muted_fg);
                            }
                        }
                        let tx = inner.left() + 52.0;
                        let tw = inner.right() - 40.0 - tx;
                        let one = |s: &str, f: FontId, c| {
                            let mut job = egui::text::LayoutJob::simple_singleline(s.replace('\n', " "), f, c);
                            job.wrap = egui::text::TextWrapping::truncate_at_width(tw);
                            ui.fonts_mut(|fo| fo.layout_job(job))
                        };
                        let g = one(&r.title, crate::md::semibold(14.0), p.foreground);
                        let y = if r.detail.is_empty() { inner.center().y - g.size().y / 2.0 } else { inner.top() + 6.0 };
                        ui.painter().galley(pos2(tx, y), g, p.foreground);
                        if !r.detail.is_empty() {
                            let d = one(&r.detail, FontId::proportional(12.0), p.muted_fg);
                            ui.painter().galley(pos2(tx, inner.top() + 25.0), d, p.muted_fg);
                        }
                        if sel {
                            ui.painter().text(pos2(inner.right() - 14.0, inner.center().y), Align2::RIGHT_CENTER, "↵", FontId::proportional(14.0), p.muted_fg);
                        }
                        if i == 0 {
                            self.hits.insert("palette_first".into(), row);
                        }
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            go = Some(r.target.clone());
                        }
                    }
                    let s = &self.nav.search;
                    let msg = if s.loading {
                        Some(tr("Buscando nas conversas…"))
                    } else if rows.is_empty() {
                        Some(tr("Nada com esse nome."))
                    } else {
                        None
                    };
                    if let Some(m) = msg {
                        let (r, _) = ui.allocate_exact_size(vec2(w, 72.0), Sense::hover());
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, m, FontId::proportional(14.0), p.muted_fg);
                    }
                    ui.add_space(8.0);
                });
                // footer: ↑↓ navegar · ↵ abrir · esc fechar
                let (foot, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
                ui.painter().rect_filled(foot, egui::CornerRadius { nw: 0, ne: 0, sw: 16, se: 16 }, p.muted.gamma_multiply(0.4));
                ui.painter().hline(foot.x_range(), foot.top(), Stroke::new(1.0, p.border));
                let mut x = foot.left() + 16.0;
                for (k, label) in [("↑↓", tr("navegar")), ("↵", tr("abrir")), ("esc", tr("fechar"))] {
                    let kw = 10.0 + 7.0 * k.chars().count() as f32;
                    kbd(ui, egui::Rect::from_min_size(pos2(x, foot.center().y - 10.0), vec2(kw, 20.0)), k, p);
                    x += kw + 6.0;
                    let g = ui.painter().layout_no_wrap(label.into(), FontId::proportional(12.0), p.muted_fg);
                    let gw = g.size().x;
                    ui.painter().galley(pos2(x, foot.center().y - g.size().y / 2.0), g, p.muted_fg);
                    x += gw + 16.0;
                }
            });
        self.hits.insert("palette".into(), modal.response.rect);
        if modal.should_close() || close {
            self.nav.search.open = false;
        }
        if let Some(t) = go {
            self.palette_go(t);
        }
    }
}

/// A key cap (the web's kbd): bordered, 11 px.
pub fn kbd(ui: &egui::Ui, r: egui::Rect, k: &str, p: &Palette) {
    ui.painter().rect(r, radius::SM, p.background, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, k, FontId::proportional(11.0), p.muted_fg);
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_word_matches() {
        assert!(super::matches("Sala de bench", "sala BENCH"));
        assert!(super::matches("Paridade do desktop", "paridade"));
        assert!(!super::matches("Sala de bench", "outra"));
    }
}
