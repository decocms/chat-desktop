//! Navigation beyond the room (web/features/app-navigation, home, people, pins, files, file-viewer): the home
//! (the cube on the rail), the right pane's People / Arquivos / Fixados and the file viewer, the new room and new
//! message dialogs, and the files under messages (images inline). Reads go through /mcp with the CLI session
//! (read_room's members, pins and message files; get_file); writes go as the person (`person::with`).

use crate::api::{Room, display_text, split_from};
use crate::emoji;
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::jobs::{self, Job, Jobs};
use crate::md::semibold;
use crate::palette::Search;
use crate::theme::Palette;
use crate::{App, Cmd, View, icon_button};
use base64::Engine;
use egui::{Align2, Color32, FontId, Frame, Margin, RichText, Sense, Stroke, TextureHandle, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Clone, PartialEq, Debug)]
pub enum Side {
    People,
    Files,
    Pins,
    Decisions,
    Reminders,
    /// The file viewer, with the file's meta ({id, name, type, size}).
    File(Value),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Dialog {
    NewRoom { text: String },
    /// "Nova mensagem": who (from your rooms, or an email), then the first message.
    NewDm { query: String, to: Option<String>, text: String },
}

pub enum FileData {
    Loading,
    Image(TextureHandle),
    Text(String),
    Failed(String),
}

pub struct Nav {
    pub jobs: Jobs,
    pub search: Search,
    pub home: bool,
    pub side: Option<Side>,
    pub dialog: Option<Dialog>,
    pub busy: bool,
    pub notice: Option<String>,
    pub more: bool,
    pub invite: String,
    /// People: the invite row is a field (the web's "Convidar pessoas" → InlineAdd).
    pub inviting: bool,
    /// People, live only: the room's `/api/books/<id>/org` ({domain, org}) and `/api/books/<id>/agents`, each with the
    /// room it is for; `*_for` = the room a read was asked for (None = ask again).
    pub org: Option<(String, Value)>,
    pub org_for: Option<String>,
    pub org_err: Option<String>,
    pub agents: Option<(String, Value)>,
    pub agents_for: Option<String>,
    /// People: a quiet line under the card (the invite message was copied).
    pub status: Option<String>,
    /// The invite message last copied (the bench's `people_copy_invite`).
    pub copied: Option<String>,
    /// The last write as the person that came back: its kind and its error (the bench's people verdicts).
    pub wrote: Option<(&'static str, Option<String>)>,
    pin_url: String,
    pin_title: String,
    files: HashMap<String, FileData>,
    /// What a write would have sent, when the bench's probe swallows it.
    pub swallowed: Option<String>,
    probe_frames: u32,
}

impl Nav {
    pub fn new(ctx: &egui::Context) -> Self {
        #[cfg(target_os = "macos")]
        crate::mac::watch_paste();
        Self {
            jobs: Jobs::new(ctx.clone()),
            search: Search::default(),
            home: false,
            side: None,
            dialog: None,
            busy: false,
            notice: None,
            more: false,
            invite: String::new(),
            inviting: false,
            org: None,
            org_for: None,
            org_err: None,
            agents: None,
            agents_for: None,
            status: None,
            copied: None,
            wrote: None,
            pin_url: String::new(),
            pin_title: String::new(),
            files: HashMap::new(),
            swallowed: None,
            probe_frames: 0,
        }
    }
}

/// email → name, from who wrote in the room ("Name <email>").
pub fn names(room: &Room) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for m in &room.messages {
        let (name, email) = split_from(&m.from);
        if !email.is_empty() && !name.is_empty() && !m.by_agent {
            out.insert(email.to_string(), name.to_string());
        }
    }
    out
}

/// The room's files, newest first, one per id (from the messages read_room gave).
pub fn room_files(room: &Room) -> Vec<Value> {
    let mut out: Vec<Value> = vec![];
    for m in room.messages.iter().rev() {
        for f in &m.files {
            if f["id"].is_string() && !out.iter().any(|o| o["id"] == f["id"]) {
                out.push(f.clone());
            }
        }
    }
    out
}

fn is_image(f: &Value) -> bool {
    matches!(f["type"].as_str(), Some("image/png" | "image/jpeg"))
}

fn is_text(f: &Value) -> bool {
    f["type"].as_str().is_some_and(|t| t.starts_with("text/"))
}

fn size_label(f: &Value) -> String {
    f["size"].as_f64().map(|b| if b >= 1e6 { format!("{:.1} MB", b / 1e6) } else { format!("{:.0} KB", (b / 1e3).max(1.0)) }).unwrap_or_default()
}

/// A section title in the pane (the web's PaneHeader): 15 px semibold, a count after it.
pub(crate) fn pane_header(ui: &mut egui::Ui, title: &str, count: Option<usize>, p: &Palette) -> egui::Rect {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    let g = ui.painter().layout_no_wrap(title.into(), semibold(15.0), p.foreground);
    let w = g.size().x;
    ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, p.foreground);
    if let Some(n) = count {
        ui.painter().text(pos2(r.left() + w + 8.0, r.center().y), Align2::LEFT_CENTER, n.to_string(), FontId::proportional(13.0), p.muted_fg);
    }
    r
}

/// A bordered button with a label (the web's outline Button, sm).
pub(crate) fn button(ui: &mut egui::Ui, label: &str, primary: bool, p: &Palette) -> egui::Response {
    let g = ui.painter().layout_no_wrap(label.into(), semibold(13.0), if primary { p.primary_fg } else { p.foreground });
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 24.0, 32.0), Sense::click());
    let fill = if primary { p.primary } else if resp.hovered() { p.accent } else { p.background };
    ui.painter().rect(r, 8.0, fill, Stroke::new(1.0, if primary { p.primary } else { p.border }), egui::StrokeKind::Inside);
    ui.painter().galley(r.center() - g.size() / 2.0, g, if primary { p.primary_fg } else { p.foreground });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(crate) fn field(ui: &mut egui::Ui, text: &mut String, hint: &str, id: &str, rows: usize) -> egui::Response {
    let edit = if rows > 1 { egui::TextEdit::multiline(text).desired_rows(rows) } else { egui::TextEdit::singleline(text) };
    ui.add(edit.id(egui::Id::new(id)).hint_text(hint).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8)).font(FontId::proportional(14.0)))
}

impl App {
    /// A write as the person; the bench's probe records it instead (it never writes).
    pub(crate) fn person_write(&mut self, kind: &'static str, what: String, f: impl FnOnce(&mut crate::person::Person) -> anyhow::Result<Value> + Send + 'static) {
        if let Some(p) = &self.probe {
            self.nav.swallowed = Some(format!("{kind} {what}"));
            if !crate::actions::probe_writes(&p.name) {
                return;
            }
        }
        self.nav.busy = true;
        self.nav.jobs.write(Job::Write(kind), jobs::origin(), f);
    }

    /// Once a frame, before drawing: job answers, ⌘K, Esc.
    pub(crate) fn nav_frame(&mut self, ctx: &egui::Context) {
        for (job, r) in self.nav.jobs.drain() {
            match job {
                Job::Upload(id) => self.comp.uploaded(id, r),
                Job::Search(q) => self.nav.search.answered(&q, r),
                Job::File(id) => {
                    let data = match r {
                        Ok(v) => file_data(ctx, &id, &v),
                        Err(e) => FileData::Failed(e),
                    };
                    self.nav.files.insert(id, data);
                }
                Job::Write("reminder") => self.reminder_saved(r),
                Job::App(generation) => self.app_answered(generation, r),
                Job::Read(kind) => {
                    let Ok(v) = r else { continue }; // ponytail: a failed read leaves the panel without it; reopening asks again
                    let got = Some((v["room"].as_str().unwrap_or("").to_string(), v["v"].clone()));
                    if kind == "org" { self.nav.org = got } else { self.nav.agents = got }
                }
                Job::Write("org") => {
                    self.nav.busy = false;
                    match r {
                        Ok(v) => {
                            self.nav.org_err = None;
                            if let Some(room) = self.room_id.clone() {
                                self.nav.org = Some((room, v));
                            }
                        }
                        Err(e) => self.nav.org_err = Some(e),
                    }
                }
                Job::Write(kind @ ("delivery" | "persona" | "claude" | "agent_remove")) => {
                    self.nav.busy = false;
                    self.nav.wrote = Some((kind, r.as_ref().err().cloned()));
                    // A failed remove says why (the row comes back with the re-read).
                    if kind == "agent_remove" {
                        self.nav.notice = r.as_ref().err().cloned();
                    }
                    self.picker_wrote(kind, r.as_ref().err().map(String::as_str));
                }
                Job::Write(kind) => {
                    self.nav.busy = false;
                    self.nav.wrote = Some((kind, r.as_ref().err().cloned()));
                    match r {
                        Err(e) => self.nav.notice = Some(e),
                        Ok(v) => {
                            self.nav.notice = None;
                            match kind {
                                "room" | "dm" => {
                                    self.nav.dialog = None;
                                    self.tx.send(Cmd::Inbox).ok();
                                    match v["id"].as_str() {
                                        Some(id) => {
                                            self.nav.home = false;
                                            self.open_room(id);
                                        }
                                        None => self.nav.notice = Some(tr("Pedido enviado. Se a pessoa aceitar, a conversa aparece aqui.").into()),
                                    }
                                }
                                "invite" => {
                                    self.nav.invite.clear();
                                    self.nav.inviting = false;
                                    self.nav.notice = Some(tr("Convite enviado.").into());
                                }
                                _ => {
                                    if let Some(room) = self.room_id.clone() {
                                        self.tx.send(Cmd::Room(room)).ok();
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        let k = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K));
        if k {
            if self.nav.search.open {
                self.nav.search.open = false;
            } else {
                self.nav.search.open();
            }
        }
    }

    /// Everything drawn over the window: ⌘K, the dialogs, the ⋮ menu.
    pub(crate) fn overlays(&mut self, ctx: &egui::Context, p: &Palette) {
        self.palette(ctx, p);
        self.dialogs(ctx, p);
    }

    // ---- home ----

    /// The home over the room's surface (the room under it stays as it was, for when you go back).
    pub(crate) fn home_over(&mut self, ctx: &egui::Context, surface: egui::Rect, p: &Palette) {
        if !self.nav.home {
            return;
        }
        egui::Area::new(egui::Id::new("home_area")).order(egui::Order::Middle).fixed_pos(surface.min).sense(Sense::click()).show(ctx, |ui| {
            ui.set_min_size(surface.size());
            ui.painter().rect(surface, 16.0, p.background, Stroke::new(1.0, p.edge), egui::StrokeKind::Inside);
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(surface.shrink(1.0)));
            inner.set_clip_rect(surface.shrink(1.0));
            self.home(&mut inner, p);
        });
    }

    /// The home (web HomePanel/Inbox): a 272 px sidebar ("Mensagens diretas" with + for a new message, Caixa de
    /// entrada, Você, and you at the foot), the 52 px bar with "Buscar salas, conversas e arquivos…" (⌘K), a 420 px
    /// column with the ask box ("O que vamos resolver?") and Pra você, the rooms with news; the empty state at the right.
    pub(crate) fn home(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let full = ui.max_rect();
        self.hits.insert("home".into(), full);
        let painter = ui.painter().clone();
        // sidebar
        let side = egui::Rect::from_min_max(full.min, pos2(full.left() + 272.0, full.bottom()));
        painter.rect_filled(side, egui::CornerRadius { nw: 16, sw: 16, ne: 0, se: 0 }, p.sidebar);
        painter.vline(side.right(), side.y_range(), Stroke::new(1.0, p.border));
        let (l, r) = (side.left() + 9.0, side.right() - 8.0);
        painter.text(pos2(l + 8.0, full.top() + 26.0), Align2::LEFT_CENTER, tr("Mensagens diretas"), semibold(14.0), p.foreground);
        let plus = egui::Rect::from_center_size(pos2(r - 12.0, full.top() + 26.0), Vec2::splat(24.0));
        let pr = ui.interact(plus, egui::Id::new("home_new_dm"), Sense::click()).on_hover_text(tr("Nova mensagem"));
        if pr.hovered() {
            painter.rect_filled(plus, 6.0, p.sidebar_accent);
        }
        icons::paint(&painter, plus, Icon::Plus, 16.0, p.foreground);
        self.hits.insert("new_dm".into(), plus);
        if pr.clicked() {
            self.nav.dialog = Some(Dialog::NewDm { query: String::new(), to: None, text: String::new() });
        }
        let row = |i: f32| egui::Rect::from_min_max(pos2(l, full.top() + 64.0 + i * 38.0), pos2(r, full.top() + 100.0 + i * 38.0));
        painter.rect_filled(row(0.0), 10.0, p.sidebar_accent);
        icons::paint(&painter, egui::Rect::from_center_size(pos2(l + 16.0, row(0.0).center().y), Vec2::splat(16.0)), Icon::Doc, 16.0, p.foreground);
        painter.text(pos2(l + 32.0, row(0.0).center().y), Align2::LEFT_CENTER, tr("Caixa de entrada"), FontId::proportional(14.0), p.foreground);
        crate::avatar::paint(ui.ctx(), &painter, egui::Rect::from_center_size(pos2(l + 16.0, row(1.0).center().y), Vec2::splat(24.0)), &self.me);
        painter.text(pos2(l + 32.0, row(1.0).center().y), Align2::LEFT_CENTER, tr("Você"), FontId::proportional(14.0), p.foreground);
        let foot = egui::Rect::from_min_max(pos2(l, full.bottom() - 8.0 - 60.0), pos2(r, full.bottom() - 8.0));
        painter.rect_filled(foot, 16.0, p.muted);
        crate::avatar::paint(ui.ctx(), &painter, egui::Rect::from_center_size(pos2(foot.left() + 28.0, foot.center().y), Vec2::splat(28.0)), &self.me);
        painter.text(pos2(foot.left() + 52.0, foot.center().y - 8.0), Align2::LEFT_CENTER, &self.me, FontId::proportional(14.0), p.foreground);
        painter.text(pos2(foot.left() + 52.0, foot.center().y + 9.0), Align2::LEFT_CENTER, tr("Online"), FontId::proportional(12.0), p.muted_fg);
        // the bar: the search (opens ⌘K)
        let bar = egui::Rect::from_min_max(pos2(side.right(), full.top()), pos2(full.right(), full.top() + 52.0));
        painter.hline(bar.x_range(), bar.bottom(), Stroke::new(1.0, p.border));
        let sf = egui::Rect::from_min_size(pos2(bar.left() + 20.0, bar.center().y - 16.0), vec2(320.0, 32.0));
        let sr = ui.interact(sf, egui::Id::new("home_search"), Sense::click()).on_hover_cursor(egui::CursorIcon::Text);
        painter.rect_filled(sf, 10.0, p.muted);
        icons::paint(&painter, egui::Rect::from_center_size(pos2(sf.left() + 18.0, sf.center().y), Vec2::splat(16.0)), Icon::Search, 16.0, p.muted_fg);
        painter.text(pos2(sf.left() + 32.0, sf.center().y), Align2::LEFT_CENTER, tr("Buscar salas, conversas e arquivos…"), FontId::proportional(14.0), p.muted_fg);
        if sr.clicked() {
            self.nav.search.open();
        }
        // the column: the ask box, Pra você, the rooms with news
        let col = egui::Rect::from_min_max(pos2(side.right() + 16.0, bar.bottom()), pos2((side.right() + 420.0).min(full.right()), full.bottom()));
        painter.vline(col.right(), col.y_range(), Stroke::new(1.0, p.border));
        let ask = egui::Rect::from_min_size(col.min + vec2(0.0, 16.0), vec2(col.width() - 16.0, 56.0));
        let ar = ui.interact(ask, egui::Id::new("home_ask"), Sense::click()).on_hover_cursor(egui::CursorIcon::Text);
        painter.rect_filled(ask, 12.0, p.muted);
        icons::paint(&painter, egui::Rect::from_center_size(pos2(ask.left() + 22.0, ask.center().y), Vec2::splat(16.0)), Icon::Plus, 16.0, p.muted_fg);
        painter.text(pos2(ask.left() + 46.0, ask.center().y), Align2::LEFT_CENTER, tr("O que vamos resolver?"), FontId::proportional(15.0), p.subtle_fg);
        painter.circle_filled(pos2(ask.right() - 22.0, ask.center().y), 16.0, crate::theme::mix(p.muted, p.primary, 0.4));
        icons::paint(&painter, egui::Rect::from_center_size(pos2(ask.right() - 22.0, ask.center().y), Vec2::splat(16.0)), Icon::ArrowUp, 16.0, p.primary_fg);
        if ar.clicked() {
            // ponytail: the web routes the ask to a room (an LLM picks it); here it starts a new room with the text
            self.nav.dialog = Some(Dialog::NewRoom { text: String::new() });
        }
        let tabs_y = ask.bottom() + 40.0;
        let g = painter.layout_no_wrap(tr("Pra você").into(), semibold(14.0), p.foreground);
        let tw = g.size().x;
        painter.galley(pos2(col.left(), tabs_y - g.size().y / 2.0), g, p.foreground);
        painter.hline(col.left()..=col.left() + tw, tabs_y + 22.0, Stroke::new(2.0, p.foreground));
        painter.hline(col.left() - 16.0..=col.right(), tabs_y + 23.0, Stroke::new(1.0, p.border));
        let fresh: Vec<_> = self.rooms.iter().filter(|r| r.new_messages > 0).cloned().collect();
        let list = egui::Rect::from_min_max(pos2(col.left() - 8.0, tabs_y + 32.0), pos2(col.right() - 8.0, col.bottom()));
        let mut lui = ui.new_child(egui::UiBuilder::new().id_salt("home_list").max_rect(list));
        lui.set_clip_rect(list);
        egui::ScrollArea::vertical().id_salt("home_scroll").auto_shrink(false).show(&mut lui, |ui| {
            for room in &fresh {
                let (row, resp) = ui.allocate_exact_size(vec2(list.width(), 48.0), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(row, 10.0, p.accent);
                }
                crate::avatar::paint_room(ui.ctx(), ui.painter(), egui::Rect::from_center_size(pos2(row.left() + 24.0, row.center().y), Vec2::splat(32.0)), &room.title, 9.0, room.icon.map(|v| (room.room_id.as_str(), v)));
                ui.painter().text(pos2(row.left() + 50.0, row.center().y), Align2::LEFT_CENTER, &room.title, semibold(14.0), p.foreground);
                let label = trf("{n} novas", &[("n", &room.new_messages.to_string())]);
                ui.painter().text(pos2(row.right() - 10.0, row.center().y), Align2::RIGHT_CENTER, label, FontId::proportional(13.0), p.muted_fg);
                self.hits.entry("home_room".into()).or_insert(row);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.open_room(&room.room_id);
                }
            }
        });
        // the right: the empty state (the web shows the picked item here)
        let right = egui::Rect::from_min_max(pos2(col.right(), bar.bottom()), full.max);
        if right.width() > 200.0 {
            painter.text(right.center() - vec2(0.0, 22.0), Align2::CENTER_CENTER, tr("Nada esperando você"), semibold(14.0), p.foreground);
            let mut job = egui::text::LayoutJob::simple(tr("Mande algo na caixa acima. Quando alguém precisar de você, aparece aqui.").into(), FontId::proportional(14.0), p.muted_fg, 260.0);
            job.halign = egui::Align::Center;
            let g = ui.fonts_mut(|f| f.layout_job(job));
            painter.galley(pos2(right.center().x, right.center().y - 6.0), g, p.muted_fg);
        }
        if let Some(n) = &self.nav.notice {
            painter.text(pos2(col.left(), col.bottom() - 20.0), Align2::LEFT_CENTER, n, FontId::proportional(13.0), p.muted_fg);
        }
    }

    // ---- the right pane ----

    /// The pane beside the chat when People, Arquivos, Fixados or a file is open instead of the doc.
    pub(crate) fn side_pane(&mut self, ui: &mut egui::Ui, p: &Palette) -> bool {
        let Some(side) = self.nav.side.clone() else { return false };
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, p.background);
        ui.painter().vline(full.left(), full.y_range(), Stroke::new(1.0, p.border));
        self.hits.insert("side".into(), full);
        // People: the web's p-2 member list; the others keep the pane's 16 × 12 margins
        let inner = if side == Side::People { full.shrink(8.0) } else { full.shrink2(vec2(16.0, 12.0)) };
        let mut sui = ui.new_child(egui::UiBuilder::new().id_salt("side").max_rect(inner));
        egui::ScrollArea::vertical().id_salt(("side_scroll", format!("{side:?}").len())).auto_shrink(false).show(&mut sui, |ui| match side {
            Side::People => self.people(ui, p),
            Side::Files => self.files_pane(ui, p),
            Side::Pins => self.pins_pane(ui, p),
            Side::Decisions => self.decisions_pane(ui, p),
            Side::Reminders => self.reminders_pane(ui, p),
            Side::File(f) => self.file_viewer(ui, &f, p),
        });
        true
    }

    /// Arquivos (web Files): the room's files as tiles, newest first; a click opens the viewer.
    fn files_pane(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let Some(room) = self.room.clone() else { return };
        let files = room_files(&room);
        pane_header(ui, tr("Arquivos"), Some(files.len()), p);
        if files.is_empty() {
            ui.label(RichText::new(tr("Nenhum arquivo ainda.")).size(14.0).color(p.muted_fg));
            return;
        }
        let w = ((ui.available_width() - 8.0) / 2.0).floor();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for f in &files {
                let (r, resp) = ui.allocate_exact_size(vec2(w, 132.0), Sense::click());
                ui.painter().rect(r, 10.0, if resp.hovered() { p.accent } else { p.card }, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                let preview = egui::Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(w - 12.0, 84.0));
                ui.painter().rect_filled(preview, 6.0, p.muted);
                let id = f["id"].as_str().unwrap_or("").to_string();
                if is_image(f) {
                    self.want_file(&id);
                }
                match self.nav.files.get(&id) {
                    Some(FileData::Image(t)) => paint_cover(ui, t, preview),
                    _ => icons::paint(ui.painter(), preview, Icon::Doc, 24.0, p.muted_fg),
                }
                let mut job = egui::text::LayoutJob::simple_singleline(f["name"].as_str().unwrap_or("").into(), FontId::proportional(13.0), p.foreground);
                job.wrap = egui::text::TextWrapping::truncate_at_width(w - 12.0);
                let g = ui.fonts_mut(|fo| fo.layout_job(job));
                ui.painter().galley(pos2(r.left() + 6.0, r.top() + 96.0), g, p.foreground);
                ui.painter().text(pos2(r.left() + 6.0, r.top() + 122.0), Align2::LEFT_CENTER, size_label(f), FontId::proportional(11.5), p.muted_fg);
                self.hits.entry("file_tile".into()).or_insert(r);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.nav.side = Some(Side::File(f.clone()));
                }
            }
        });
    }

    /// Fixados (web PinnedItems): the room's pins (a click opens the link, or the app in the pane), Desafixar, and the
    /// "Fixar um link" form.
    fn pins_pane(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let Some(room) = self.room.clone() else { return };
        pane_header(ui, tr("Fixados"), Some(room.pins.len()), p);
        let (mut unpin, mut open_app) = (None, None);
        for pin in &room.pins {
            let title = pin["title"].as_str().filter(|t| !t.is_empty()).or(pin["ref"].as_str()).unwrap_or("").to_string();
            let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(row, 8.0, p.accent);
            }
            icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(row.left() + 14.0, row.center().y), Vec2::splat(16.0)), Icon::Pin, 16.0, p.muted_fg);
            ui.painter().text(pos2(row.left() + 32.0, row.center().y), Align2::LEFT_CENTER, &title, FontId::proportional(14.0), p.foreground);
            let x = egui::Rect::from_center_size(pos2(row.right() - 14.0, row.center().y), Vec2::splat(24.0));
            let xr = ui.interact(x, egui::Id::new(("unpin", pin["id"].to_string())), Sense::click()).on_hover_text(tr("Desafixar"));
            icons::paint(ui.painter(), x, Icon::X, 14.0, if xr.hovered() { p.foreground } else { p.muted_fg });
            if xr.clicked() {
                unpin = pin["id"].as_str().map(String::from);
            } else if resp.clicked() {
                if pin["kind"] == "app" {
                    open_app = pin["ref"].as_str().and_then(crate::apps::pin_app);
                } else if let Some(url) = pin["ref"].as_str().filter(|u| u.starts_with("http")) {
                    let _ = crate::open_url(url);
                }
            }
        }
        // a pinned app opens in the pane, as the web's PinnedItems (onopenapp)
        if let Some((conn, tool)) = open_app {
            self.open_app_in(conn, &tool);
        }
        if let (Some(id), Some(room)) = (unpin, self.room_id.clone()) {
            self.person_write("unpin", id.clone(), move |pe| pe.command(&room, "main", json!({"t": "pin.del", "id": id})).map(|_| Value::Null));
        }
        if room.pins.is_empty() {
            ui.label(RichText::new(tr("Nada fixado ainda.")).size(14.0).color(p.muted_fg));
        }
        ui.add_space(16.0);
        ui.label(RichText::new(tr("Link pra fixar")).size(13.0).color(p.muted_fg));
        let mut url = std::mem::take(&mut self.nav.pin_url);
        let mut title = std::mem::take(&mut self.nav.pin_title);
        let r = field(ui, &mut url, tr("Cole um link (site, repo, painel…)"), "pin_url", 1);
        self.hits.insert("pin_url".into(), r.rect);
        ui.add_space(6.0);
        ui.label(RichText::new(tr("Nome (opcional)")).size(13.0).color(p.muted_fg));
        field(ui, &mut title, "", "pin_title", 1);
        ui.add_space(8.0);
        let pin = button(ui, tr("Fixar"), true, p);
        self.hits.insert("pin_submit".into(), pin.rect);
        if pin.clicked() && !url.trim().is_empty() && !self.nav.busy {
            if let Some(room) = self.room_id.clone() {
                let (u, t) = (url.trim().to_string(), title.trim().to_string());
                self.person_write("pin", u.clone(), move |pe| pe.command(&room, "main", json!({"t": "pin.add", "kind": "link", "ref": u, "title": t})).map(|_| Value::Null));
                url.clear();
                title.clear();
            }
        }
        self.nav.pin_url = url;
        self.nav.pin_title = title;
        if let Some(n) = &self.nav.notice {
            ui.label(RichText::new(n).size(13.0).color(Color32::from_rgb(0xdf, 0x22, 0x25)));
        }
    }

    /// Asks get_file once for this file (images for previews and the viewer, text for the viewer).
    fn want_file(&mut self, id: &str) {
        if id.is_empty() || self.nav.files.contains_key(id) {
            return;
        }
        let Some(room) = self.room_id.clone() else { return };
        self.nav.files.insert(id.into(), FileData::Loading);
        let fid = id.to_string();
        // As the person over HTTP (the web's /api/books/<id>/files/<fid>); the /mcp get_file only answers in rooms where
        // the CLI agent is switched on, so it is the fallback. The answer takes get_file's shape for file_data.
        self.nav.jobs.run(Job::File(fid.clone()), move || {
            let path = format!("/api/books/{room}/files/{fid}");
            match crate::person::get_bytes(&crate::jobs::origin(), &path) {
                Ok(b) if image::guess_format(&b).is_ok() => {
                    Ok(json!([{"type": "image", "data": base64::engine::general_purpose::STANDARD.encode(&b)}]))
                }
                Ok(b) => Ok(json!([{"type": "text", "text": String::from_utf8_lossy(&b)}])),
                Err(_) => crate::api::Client::from_cli_session()?.call_content("get_file", json!({"room_id": room, "file_id": fid})),
            }
        });
    }

    /// The file viewer (web FileViewer): ← back to Arquivos, the name, "Abrir no navegador"; images fit the pane,
    /// text as text; a PDF or audio opens in the browser.
    fn file_viewer(&mut self, ui: &mut egui::Ui, f: &Value, p: &Palette) {
        let id = f["id"].as_str().unwrap_or("").to_string();
        let name = f["name"].as_str().unwrap_or("").to_string();
        self.hits.insert("file_viewer".into(), ui.max_rect());
        ui.horizontal(|ui| {
            if icon_button(ui, Icon::ArrowLeft, p, tr("Voltar")).clicked() {
                self.nav.side = Some(Side::Files);
            }
            ui.label(RichText::new(&name).font(semibold(15.0)));
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} · {}", f["type"].as_str().unwrap_or(""), size_label(f))).size(12.0).color(p.muted_fg));
            if ui.link(RichText::new(tr("Abrir no navegador")).size(12.0)).clicked() {
                if let Some(room) = &self.room_id {
                    let url = format!("{}/api/books/{room}/files/{id}", jobs::origin());
                    let _ = crate::open_url(&url);
                }
            }
        });
        ui.add_space(10.0);
        if !(is_image(f) || is_text(f)) {
            ui.label(RichText::new(tr("Abrir no navegador")).size(14.0).color(p.muted_fg));
            return;
        }
        self.want_file(&id);
        match self.nav.files.get(&id) {
            Some(FileData::Image(t)) => {
                let s = t.size_vec2();
                let w = ui.available_width().min(s.x);
                ui.add(egui::Image::new((t.id(), vec2(w, s.y * w / s.x))));
            }
            Some(FileData::Text(t)) => {
                if f["type"] == "text/markdown" {
                    crate::md::render(ui, t, p);
                } else {
                    ui.label(RichText::new(t).font(FontId::monospace(13.0)));
                }
            }
            Some(FileData::Failed(e)) => {
                ui.label(RichText::new(e).size(13.0).color(Color32::from_rgb(0xdf, 0x22, 0x25)));
            }
            _ => {
                ui.label(RichText::new(tr("Carregando…")).size(13.0).color(p.muted_fg));
            }
        }
    }

    /// A file under a message: an image inline (up to 320×240, click opens the viewer), else the web's chip.
    pub(crate) fn message_file(&mut self, ui: &mut egui::Ui, f: &Value, p: &Palette) {
        let id = f["id"].as_str().unwrap_or("").to_string();
        let resp = if is_image(f) {
            self.want_file(&id);
            match self.nav.files.get(&id) {
                Some(FileData::Image(t)) => {
                    let s = t.size_vec2();
                    let k = (320.0 / s.x).min(240.0 / s.y).min(1.0);
                    let (r, resp) = ui.allocate_exact_size(s * k, Sense::click());
                    ui.painter().image(t.id(), r, egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    ui.painter().rect_stroke(r, 8.0, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                    self.hits.entry("message_image".into()).or_insert(r);
                    resp
                }
                _ => crate::file_chip(ui, f, p),
            }
        } else {
            crate::file_chip(ui, f, p)
        };
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.nav.side = Some(Side::File(f.clone()));
            self.show_doc = true;
        }
    }

    /// The ⋮ of the room bar (web data-desktop-more): the panes that aren't buttons in the bar. Here: Arquivos.
    pub(crate) fn more_menu(&mut self, ui: &egui::Ui, anchor: egui::Rect, p: &Palette) {
        if !self.nav.more {
            return;
        }
        let area = egui::Area::new(egui::Id::new("more_menu")).order(egui::Order::Foreground).pivot(Align2::RIGHT_TOP).fixed_pos(anchor.right_bottom() + vec2(0.0, 6.0));
        let r = area.show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).fill(p.card).corner_radius(12.0).inner_margin(Margin::same(4)).show(ui, |ui| {
                ui.set_min_width(224.0);
                for (side, icon, label, hit) in [
                    (Side::Files, Icon::Doc, tr("Arquivos"), "more_files"),
                    (Side::Pins, Icon::Pin, tr("Fixados"), "more_pins"),
                    (Side::Decisions, Icon::Flag, tr("Decisões"), "more_decisions"),
                    (Side::Reminders, Icon::Bell, tr("Lembretes"), "more_reminders"),
                ] {
                    let (r, resp) = ui.allocate_exact_size(vec2(224.0, 32.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, 8.0, p.accent);
                    }
                    icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), Vec2::splat(16.0)), icon, 16.0, p.muted_fg);
                    ui.painter().text(pos2(r.left() + 34.0, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), p.foreground);
                    if self.nav.side.as_ref() == Some(&side) {
                        icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), Vec2::splat(16.0)), Icon::Check, 14.0, p.foreground);
                    }
                    self.hits.insert(hit.into(), r);
                    if resp.clicked() {
                        self.nav.more = false;
                        self.show_doc = true;
                        self.nav.side = Some(side);
                    }
                }
            });
        });
        if ui.input(|i| i.pointer.any_pressed()) && !r.response.contains_pointer() && !anchor.contains(ui.input(|i| i.pointer.interact_pos()).unwrap_or_default()) {
            self.nav.more = false;
        }
    }

    // ---- dialogs ----

    fn dialogs(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(mut d) = self.nav.dialog.take() else { return };
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::new("nav_dialog")).frame(Frame::new().fill(p.card).corner_radius(16.0).stroke(Stroke::new(1.0, p.border)).inner_margin(Margin::same(20))).show(ctx, |ui| {
            ui.set_width(440.0);
            self.hits.insert("dialog".into(), ui.max_rect());
            match &mut d {
                // web AppNavigationDialogs "create": Nova sala, its help, "O que é e com quem?", Cancelar / Criar
                Dialog::NewRoom { text } => {
                    ui.label(RichText::new(tr("Nova sala")).font(semibold(18.0)));
                    ui.label(RichText::new(tr("Vira o título da sala e a primeira mensagem. Quem você citar é convidado, e seu agent já liga na sala.")).size(13.0).color(p.muted_fg));
                    ui.add_space(12.0);
                    ui.label(RichText::new(tr("O que é e com quem?")).size(13.0).font(semibold(13.0)));
                    ui.add_space(4.0);
                    // Enter creates, Shift+Enter breaks the line (the web's onkeydown): taken before the field sees it
                    let focused = ui.memory(|m| m.has_focus(egui::Id::new("new_room")));
                    let enter = focused
                        && ui.input_mut(|i| {
                            let n = i.events.len();
                            i.events.retain(|e| !matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers, .. } if modifiers.is_none()));
                            i.events.len() != n
                        });
                    let r = field(ui, text, tr("Ex.: viagem de avião pra SP com os dogs, eu e a Alexia"), "new_room", 4);
                    if !r.has_focus() && text.is_empty() {
                        r.request_focus();
                    }
                    ui.add_space(12.0);
                    let mut create = enter;
                    ui.horizontal(|ui| {
                        if button(ui, tr("Cancelar"), false, p).clicked() {
                            close = true;
                        }
                        create |= button(ui, if self.nav.busy { tr("Criando…") } else { tr("Criar") }, true, p).clicked();
                    });
                    if create && !text.trim().is_empty() && !self.nav.busy {
                        let t = text.trim().to_string();
                        self.person_write("room", t.clone(), move |pe| pe.api_post("/api/books/start", json!({"text": t})));
                    }
                }
                // web NewMessage: someone from your rooms opens the DM; an email outside them goes as a request
                Dialog::NewDm { query, to, text } => {
                    ui.label(RichText::new(tr("Nova mensagem")).font(semibold(18.0)));
                    ui.add_space(8.0);
                    match to.clone() {
                        None => {
                            let r = field(ui, query, tr("Pessoas das suas salas, ou um email"), "dm_query", 1);
                            if !r.has_focus() && query.is_empty() {
                                r.request_focus();
                            }
                            let q = crate::composer::fold(query);
                            let mut people: Vec<(String, String)> = vec![];
                            if let Some(room) = &self.room {
                                let names = names(room);
                                for m in &room.members {
                                    let email = m.split(' ').next().unwrap_or("");
                                    if email != self.me && !people.iter().any(|(e, _)| e == email) {
                                        people.push((email.into(), names.get(email).cloned().unwrap_or_else(|| email.into())));
                                    }
                                }
                            }
                            people.retain(|(e, n)| q.is_empty() || crate::composer::fold(e).contains(&q) || crate::composer::fold(n).contains(&q));
                            let typed = query.trim().to_lowercase();
                            let stranger = typed.contains('@') && typed.contains('.') && typed != self.me && !people.iter().any(|(e, _)| *e == typed);
                            if stranger {
                                people.push((typed.clone(), trf("Escrever para {email}", &[("email", &typed)])));
                            }
                            let known = people.len() - stranger as usize;
                            for (i, (email, name)) in people.into_iter().enumerate() {
                                let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                                if resp.hovered() {
                                    ui.painter().rect_filled(row, 8.0, p.accent);
                                }
                                crate::avatar::paint(ui.ctx(), ui.painter(), egui::Rect::from_center_size(pos2(row.left() + 18.0, row.center().y), Vec2::splat(28.0)), &email);
                                ui.painter().text(pos2(row.left() + 40.0, row.center().y), Align2::LEFT_CENTER, &name, FontId::proportional(14.0), p.foreground);
                                self.hits.entry("dm_person".into()).or_insert(row);
                                if resp.clicked() && i < known && !self.nav.busy {
                                    // someone from your rooms: the DM opens at once
                                    let who = email.clone();
                                    self.person_write("dm", email, move |pe| pe.api_post("/api/friends", json!({"email": who})));
                                } else if resp.clicked() {
                                    // an email outside them: a request with a first message
                                    *to = Some(email);
                                }
                            }
                            ui.add_space(10.0);
                            if button(ui, tr("Cancelar"), false, p).clicked() {
                                close = true;
                            }
                        }
                        Some(email) => {
                            ui.label(RichText::new(trf("Escrever para {email}", &[("email", &email)])).size(13.0).color(p.muted_fg));
                            ui.add_space(6.0);
                            let r = field(ui, text, tr("Sua primeira mensagem"), "dm_text", 3);
                            if !r.has_focus() && text.is_empty() {
                                r.request_focus();
                            }
                            ui.add_space(10.0);
                            let mut send = false;
                            ui.horizontal(|ui| {
                                if button(ui, tr("Cancelar"), false, p).clicked() {
                                    close = true;
                                }
                                let b = button(ui, if self.nav.busy { tr("Enviando…") } else { tr("Enviar pedido") }, true, p);
                                self.hits.insert("dm_send".into(), b.rect);
                                send = b.clicked();
                            });
                            if send && !self.nav.busy && !text.trim().is_empty() {
                                let body = json!({"email": email, "text": text.trim()});
                                self.person_write("dm", format!("{email} {}", text.trim()), move |pe| pe.api_post("/api/friends", body));
                            }
                        }
                    }
                }
            }
            if let Some(n) = &self.nav.notice {
                ui.add_space(8.0);
                ui.label(RichText::new(n).size(13.0).color(p.muted_fg));
            }
        });
        if modal.should_close() {
            close = true;
        }
        if !close {
            // a write's answer may have closed it meanwhile (nav_frame runs before this)
            self.nav.dialog = Some(d);
        }
    }

    /// The bench's verdicts for the composer and navigation checks: None while the state is not there yet.
    pub(crate) fn nav_verdict(&mut self, name: &str) -> Option<(bool, String)> {
        self.nav.probe_frames += 1;
        let waited = self.nav.probe_frames > 900; // ~15 s at 60 fps
        let out = |ok: bool, d: String| if ok || waited { Some((ok, d)) } else { None };
        match name {
            "composer_attach" => {
                let states: Vec<String> = self.comp.files.iter().map(|f| format!("{} {}", f.name, match &f.state { crate::composer::Up::Uploading => "uploading".to_string(), crate::composer::Up::Ready(id) => format!("ready {id}"), crate::composer::Up::Failed(e) => format!("failed: {e}") })).collect();
                let ok = self.comp.files.iter().any(|f| matches!(f.state, crate::composer::Up::Ready(_))) && self.hits.contains_key("attachment");
                out(ok, format!("chips: {states:?}"))
            }
            "composer_emoji_picker" => out(self.draft.contains('💯') || emoji::png(self.draft.trim()).is_some(), format!("draft: {:?}", self.draft)),
            "composer_mention" => out(self.draft == "@room ", format!("draft: {:?}", self.draft)),
            "composer_draft_per_thread" => out(self.draft == "rascunho do bench" && self.view == View::Main, format!("draft back in main: {:?}", self.draft)),
            "search_palette" => out(self.view != View::Main, format!("view: {:?}, results: {}", self.view, self.palette_rows().len())),
            "room_search" => out(!self.search.is_empty() && self.hits.contains_key("message"), format!("query {:?}", self.search)),
            "home_view" => out(self.nav.home && self.hits.contains_key("home_room"), format!("home: {}", self.nav.home)),
            "new_room_dialog" => out(self.nav.swallowed.as_deref().is_some_and(|s| s.starts_with("room ")), format!("write: {:?}", self.nav.swallowed)),
            "new_dm_dialog" => out(self.nav.swallowed.as_deref().is_some_and(|s| s.starts_with("dm ")), format!("write: {:?}", self.nav.swallowed)),
            "people_copy_invite" => {
                let who = std::env::var("DECO_PROBE_MSG").unwrap_or_default();
                let room = self.room_id.clone().unwrap_or_default();
                let ok = self.nav.copied.as_deref().is_some_and(|t| t.contains(&format!("/b/{room}")) && t.contains(&who) && t.contains("llms.txt"));
                out(ok, format!("copied: {:?}", self.nav.copied.as_deref().map(|t| t.lines().next().unwrap_or(""))))
            }
            "agent_hover_card" => out(self.hits.contains_key("agent_card"), format!("hover card drawn: {}", self.hits.contains_key("agent_card"))),
            "people_panel" => out(self.nav.side == Some(Side::People) && self.hits.contains_key("member"), format!("side: {:?}", self.nav.side)),
            "pins_panel" => out(self.nav.swallowed.as_deref().is_some_and(|s| s.starts_with("pin ")), format!("write: {:?}", self.nav.swallowed)),
            "files_panel" => {
                let viewer = matches!(self.nav.side, Some(Side::File(_)));
                let loaded = match &self.nav.side {
                    Some(Side::File(f)) => matches!(self.nav.files.get(f["id"].as_str().unwrap_or("")), Some(FileData::Text(_) | FileData::Image(_))),
                    _ => false,
                };
                out(viewer && loaded, format!("viewer: {viewer}, content loaded: {loaded}"))
            }
            other => self.doc_verdict(other, waited),
        }
    }
}

/// get_file's content → an image texture or the text.
fn file_data(ctx: &egui::Context, id: &str, content: &Value) -> FileData {
    let parts = content.as_array().cloned().unwrap_or_default();
    if let Some(img) = parts.iter().find(|c| c["type"] == "image") {
        let bytes = base64::engine::general_purpose::STANDARD.decode(img["data"].as_str().unwrap_or("")).unwrap_or_default();
        // ponytail: one texture for the thumbnail and the viewer, capped at 1600 px; full size only if the viewer needs it
        return match emoji::decode_max(&bytes, 1600) {
            Some(i) => FileData::Image(ctx.load_texture(format!("file-{id}"), i, egui::TextureOptions::LINEAR)),
            None => FileData::Failed("imagem ilegível".into()),
        };
    }
    let text = parts.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
    // get_file answers text as JSON {text, next_offset?}; an untrusted fence around it is stripped like messages'
    let t = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["text"].as_str().map(String::from)).unwrap_or(text);
    FileData::Text(display_text(&t))
}

/// Paints the texture over `r`, cropped to fill it (object-cover).
fn paint_cover(ui: &egui::Ui, t: &TextureHandle, r: egui::Rect) {
    let s = t.size_vec2();
    let (a, b) = (s.x / s.y, r.width() / r.height());
    let (u, v) = if a > b { (b / a, 1.0) } else { (1.0, a / b) };
    ui.painter().image(t.id(), r, egui::Rect::from_center_size(pos2(0.5, 0.5), vec2(u, v)), Color32::WHITE);
}
