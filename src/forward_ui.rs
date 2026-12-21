//! Forwarding on screen (forward.rs has the rules), as the web's ForwardBar.svelte, ForwardPicker.svelte and
//! Message.svelte's `data-forward-pick`: the rows step aside for a column of checkboxes and a click anywhere on one
//! picks it; the bar takes the composer's place (Cancelar, Copiar, Encaminhar); "Encaminhar para…" lists where to go.
//! A choice copies the files, goes there and fills that composer. Nothing is sent.

use crate::api::{Message, Room};
use crate::ds::button::{Button, Size, Variant};
use crate::ds::{self, motion, radius};
use crate::forward::{self, Dest, Group, Here, Outgoing, Pending, Picker, Step};
use crate::i18n::{english, tr, trf};
use crate::icons::{self, Icon};
use crate::jobs::{self, Job};
use crate::person::{self, url_encode};
use crate::theme::{self, Palette};
use crate::{App, Foot, Lead, View, actions, avatar, live, palette, rows};
use egui::text::{LayoutJob, TextWrapping};
use egui::{Align, Align2, Color32, Frame, Key, Layout, Margin, Modifiers, Rect, Sense, Stroke, UiBuilder, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::time::Instant;

/// How far a row steps aside (web `pl-3` → `pl-11`), and in how long.
const SHIFT: f32 = 32.0;
const SECS: f32 = 0.15;
/// The bar's hint goes when the bar is this narrow (web `@max-3xl:hidden`).
const HINT_MIN: f32 = 768.0;

impl App {
    /// Once a frame, before anything takes Esc: it ends selection mode (under a dialog or a menu it is theirs, and in
    /// the picker it closes only that). So does a conversation that left the screen.
    pub(crate) fn forward_frame(&mut self, ctx: &egui::Context) {
        let Some(s) = &self.forward.selection else { return };
        if s.seen + 2 < ctx.cumulative_pass_nr() {
            return self.forward.stop();
        }
        let theirs = self.forward.picker.is_some()
            || self.nav.dialog.is_some()
            || self.nav.search.open
            || self.acts.confirm.is_some()
            || self.acts.history.is_some()
            || !self.switcher.items.is_empty()
            || ds::float::any_open(ctx)
            || egui::Popup::is_any_open(ctx)
            || ctx.memory(|m| m.top_modal_layer()).is_some()
            || ctx.egui_wants_keyboard_input();
        if !theirs && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.forward.stop();
        }
    }

    /// "Encaminhar" in a message's bar: selection mode starts with it picked.
    pub(crate) fn forward_start(&mut self, ctx: &egui::Context, room: &Room, m: &Message) {
        self.forward.start(&room.room_id, m, ctx.cumulative_pass_nr());
        self.drop_toolbar_popups(m.id);
        self.toolbar = None;
        ctx.memory_mut(|mem| mem.surrender_focus(egui::Id::from("composer")));
    }

    /// `draw` with the conversation's rows stepped aside while selecting (a notice: no checkbox, and inert). Returns
    /// how far.
    pub(crate) fn forward_shift(&mut self, ui: &mut egui::Ui, m: &Message, row_w: f32, draw: impl FnOnce(&mut Self, &mut egui::Ui, f32)) -> f32 {
        let room = self.room_id.clone().unwrap_or_default();
        let thread = forward::thread_of(m);
        let on = self.forward.on(&room, thread);
        let dx = motion::tween(ui.ctx(), egui::Id::new(("forward_shift", &room, thread)), if on { SHIFT } else { 0.0 }, SECS, motion::EASE_TW);
        if !on && dx <= 0.0 {
            draw(self, ui, row_w);
            return 0.0;
        }
        let mut aside = ui.available_rect_before_wrap();
        aside.min.x += dx;
        let drawn = ui.scope_builder(UiBuilder::new().max_rect(aside), |ui| draw(self, ui, row_w - dx)).response.rect;
        if on {
            // over all the row holds (links, files, buttons, text to select): they do nothing meanwhile
            ui.interact(drawn, egui::Id::new(("forward_over", m.id)), Sense::click_and_drag());
        }
        dx
    }

    /// A message's row (`message_row`); while selecting, its checkbox, its tint and the click that picks it.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn forward_row(&mut self, ui: &mut egui::Ui, room: &Room, m: &Message, lead: Lead, foot: Foot, lit: rows::Lit, row_w: f32, p: &Palette) {
        let bg = ui.painter().add(egui::Shape::Noop);
        let dx = self.forward_shift(ui, m, row_w, |a, ui, w| a.message_row(ui, room, m, lead, foot, lit, w, false, p));
        let thread = forward::thread_of(m);
        if !self.forward.on(&room.room_id, thread) {
            return;
        }
        // the whole row, its quote line too, and the part under the quote
        let (Some(whole), Some(body)) = (self.hits.get("message_row").copied(), self.hits.get("message").copied()) else { return };
        let row = Rect::from_min_max(pos2(whole.left() - dx, whole.top()), whole.max);
        let me = self.me_email();
        let pickable = forward::pickable(room, m, &me);
        let resp = ui.interact(row, egui::Id::new(("forward_pick", m.id)), Sense::click_and_drag());
        self.hits.insert(format!("forward_pick_{}", m.id), row);
        if pickable && resp.clicked() {
            let shift = ui.input(|i| i.modifiers.shift);
            self.forward.click(&forward::order(room, thread, &me), m.id, shift);
        }
        let picked = pickable && self.forward.picked(m.id);
        if picked || resp.hovered() {
            let fill = if picked { p.accent } else { theme::mix(p.background, p.accent, 0.55) };
            ui.painter().set(bg, egui::epaint::RectShape::filled(row, 10.0, fill));
        }
        if pickable {
            // by the name's line; a reply's top padding is over its quote
            let pad = if body.top() > whole.top() { 0.0 } else { crate::lead_space(lead).1 };
            let top = pad + if lead == Lead::Run { 4.0 } else { 12.0 };
            let check = Rect::from_min_size(pos2(row.left() + 12.0, body.top() + top), Vec2::splat(16.0));
            ui.scope(|ui| {
                ui.multiply_opacity(dx / SHIFT);
                crate::settings::checkbox(ui.painter(), check, picked, p);
            });
            resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, picked, tr("Selecionar mensagem")));
            resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
    }

    /// The bar in the composer's place while selecting in this conversation: true when it is drawn.
    pub(crate) fn forward_bar(&mut self, ui: &mut egui::Ui, p: &Palette) -> bool {
        let (room, thread) = (self.room_id.clone().unwrap_or_default(), self.forward_thread());
        if !self.forward.on(&room, &thread) {
            self.forward.stop(); // another room or thread
            return false;
        }
        let Some(s) = self.forward.selection.as_mut() else { return false };
        s.seen = ui.ctx().cumulative_pass_nr();
        let (n, failed) = (s.pick.ids.len(), s.copy_failed);
        let t = if motion::reduce_motion() { 1.0 } else { (s.since.elapsed().as_secs_f32() / SECS).min(1.0) };
        if t < 1.0 {
            ui.ctx().request_repaint();
        }
        #[cfg(any(target_os = "macos", windows))]
        let _ = crate::os::take_paste(); // a ⌘V now is not the composer's, nor later
        // the composer's own frame, so no message moves under the bar
        let margin = if self.comp.floating { Margin { left: 16, right: 16, top: 12, bottom: 16 } } else { Margin { left: 16, right: 24, top: 4, bottom: 8 } };
        let (mut cancel, mut copy, mut open) = (false, false, false);
        egui::Panel::bottom("forward_bar").frame(Frame::new().fill(p.background).inner_margin(margin)).show_separator_line(false).show(ui, |ui| {
            let hint = ui.available_width() + margin.sum().x > HINT_MIN;
            let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
            self.hits.insert("forward_bar".into(), bar);
            ui.multiply_opacity(t);
            ui.painter().rect_filled(bar, radius::XL, p.muted);
            let count = if n == 1 { tr("1 mensagem selecionada").to_string() } else { trf("{n} mensagens selecionadas", &[("n", &n.to_string())]) };
            let count = ui.painter().layout_no_wrap(count, ds::body(ds::weight::MEDIUM), p.foreground);
            let send = Button::new(tr("Encaminhar")).leading(Icon::Forward).enabled(n > 0);
            let copy_b = Button::new(tr("Copiar")).variant(Variant::Outline).leading(Icon::Copy).enabled(n > 0);
            let cancel_b = Button::new(tr("Cancelar")).variant(Variant::Ghost);
            // the count is never cut: with no room for it, the web's phone bar (✕ before it, "Copiar" as its icon)
            let full = 16.0 + count.size().x + 8.0 + [&cancel_b, &copy_b, &send].map(|b| b.measure(ui).x).iter().sum::<f32>() + 8.0 + 12.0;
            let small = full > bar.width();
            let inner = Rect::from_min_max(pos2(bar.left() + if small { 6.0 } else { 16.0 }, bar.top()), pos2(bar.right() - 12.0, bar.bottom()));
            let mut row = ui.new_child(UiBuilder::new().id_salt("forward_buttons").max_rect(inner).layout(Layout::right_to_left(Align::Center)));
            row.spacing_mut().item_spacing.x = 4.0;
            let mut x = inner.left();
            let o = row.add(send);
            let c = row.add(if small { Button::icon(Icon::Copy, tr("Copiar")).variant(Variant::Outline).size(Size::Icon).enabled(n > 0) } else { copy_b });
            let mut end = c.rect.left();
            let k = if small {
                let at = Rect::from_min_size(pos2(x, bar.center().y - Size::Icon.height() / 2.0), Vec2::splat(Size::Icon.height()));
                x = at.right() + 8.0;
                ui.put(at, Button::icon(Icon::X, tr("Cancelar")).size(Size::Icon))
            } else {
                let k = row.add(cancel_b);
                end = k.rect.left();
                k
            };
            for (name, r) in [("forward_open", &o), ("forward_copy", &c), ("forward_cancel", &k)] {
                self.hits.insert(name.into(), r.rect);
            }
            (open, copy, cancel) = (o.clicked(), c.clicked(), k.clicked());
            // the count, then the hint (or why the copy failed), cut before the buttons
            ui.painter().galley(ds::text_pos(x, bar.center().y, &count), count.clone(), p.foreground);
            x += count.size().x + 8.0;
            let say = |text: String, color: Color32| {
                let mut job = LayoutJob::simple_singleline(text, ds::meta(), color);
                job.wrap = TextWrapping::truncate_at_width((end - 8.0 - x).max(0.0));
                let g = ui.painter().layout_job(job);
                ui.painter().galley(ds::text_pos(x, bar.center().y, &g), g, color);
            };
            if failed {
                say(tr("Não deu pra copiar. Tente de novo.").into(), p.destructive);
            } else if hint {
                say(tr("Shift+clique seleciona um intervalo").into(), p.muted_fg);
            }
        });
        if cancel {
            self.forward.stop();
        } else if copy {
            self.forward_copy();
        } else if open {
            self.forward.picker = Some(Picker::default());
        }
        true
    }

    fn forward_thread(&self) -> String {
        match &self.view {
            View::Main => "main".into(),
            View::Epic(e) => e.clone(),
        }
    }

    /// The selection's room as it is on screen: the home's item's, or the open one.
    fn forward_room(&self) -> Option<&Room> {
        let id = &self.forward.selection.as_ref()?.room;
        let work = self.work.ctx.room.as_ref().filter(|_| self.nav.home);
        [work, self.room.as_ref()].into_iter().flatten().find(|r| &r.room_id == id)
    }

    /// The picked messages and their package: "Encaminhado de <room> › <thread>", then each one as a quote.
    fn forward_package(&self) -> Option<(Vec<Message>, String)> {
        let (s, room) = (self.forward.selection.as_ref()?, self.forward_room()?);
        let picked = s.picked(Some(room), &self.me_email());
        let mut from = self.forward_label(room);
        if let Some(e) = room.epics.iter().find(|e| e.id == s.thread && !e.title.is_empty()) {
            from = format!("{from} › {}", e.title);
        }
        let text = forward::package(&picked, &from, english());
        (!picked.is_empty()).then_some((picked, text))
    }

    /// A DM's other person, (name, email): you, as "Você", in your own.
    fn forward_dm(&self, room: &Room) -> Option<(String, String)> {
        let id = &room.room_id;
        if *id == self.own_dm {
            return Some((tr("Você").into(), self.me.clone()));
        }
        if let Some((r, email)) = self.dms.iter().find(|(r, _)| r.room_id == *id) {
            return Some((r.title.clone(), email.clone()));
        }
        // a DM not in your list yet: the other member
        let other = room.members.iter().filter_map(|m| m.split_whitespace().next()).find(|e| !e.eq_ignore_ascii_case(&self.me));
        other.filter(|_| live::is_dm_id(id)).map(|e| {
            let name = room.live.as_ref().map_or_else(|| e.split('@').next().unwrap_or(e).to_string(), |l| l.name(e));
            (name, e.to_string())
        })
    }

    /// The room's name for a person (web `roomLabel`).
    fn forward_label(&self, room: &Room) -> String {
        let group = || self.groups.iter().find(|g| g.room.room_id == room.room_id).map(|g| g.title());
        self.forward_dm(room).map(|d| d.0).or_else(|| Some(room.title.clone()).filter(|t| !t.is_empty())).or_else(group).unwrap_or_default()
    }

    /// "Copiar": the package as plain text (files by their names). Done: selection mode ends and the room says
    /// "Copiado". Not done: the bar stays and says so.
    fn forward_copy(&mut self) {
        let Some((picked, text)) = self.forward_package() else { return };
        let ok = match self.probe.as_mut() {
            Some(p) => {
                p.sent = Some(format!("clipboard {text}")); // a scripted run leaves the person's clipboard alone
                true
            }
            None => arboard::Clipboard::new().and_then(|mut c| c.set_text(text)).is_ok(),
        };
        let Some(s) = self.forward.selection.as_mut() else { return };
        s.copy_failed = !ok;
        if ok {
            let files = picked.iter().map(|m| m.files.len()).sum();
            let (room, body) = (s.room.clone(), forward::event(picked.len(), files, "clipboard", false, s.ranged));
            self.forward.stop();
            self.forward_count(&room, body);
            self.say(tr("Copiado"));
        }
    }

    /// The counts event (web reportForward). It never holds anything up, and a failure is nobody's news.
    fn forward_count(&self, room: &str, body: Value) {
        if self.probe.as_ref().is_some_and(|p| !actions::probe_writes(&p.name)) {
            return;
        }
        let (origin, path) = (jobs::origin(), format!("/api/books/{}/forwarded", url_encode(room)));
        self.nav.jobs.run(Job::Forward(Step::Counted), move || person::saved(&origin, |pe| pe.api_post(&path, body)));
    }

    /// Where the picker can go for its query: this room's, yours, then the search's threads.
    fn forward_dests(&self) -> Vec<Dest> {
        let (Some(room), Some(pick)) = (self.forward_room(), self.forward.picker.as_ref()) else { return vec![] };
        let dm = self.forward_dm(room);
        let here = Here { room: &room.room_id, label: &self.forward_label(room), dm: dm.as_ref().map(|d| d.1.as_str()), epics: &room.epics };
        let rooms = self.rooms.iter().filter(|r| r.room_id != self.own_dm).map(|r| Dest::place(Group::Rooms, &r.room_id, &r.title, &r.folder, None));
        let groups = self.groups.iter().map(|g| Dest::place(Group::Rooms, &g.room.room_id, &g.title(), "", None));
        let dms = self.dms.iter().map(|(r, email)| Dest::place(Group::Dms, &r.room_id, &r.title, "", Some(email)));
        let others: Vec<Dest> = rooms.chain(groups).chain(dms).collect();
        let own = (!self.own_dm.is_empty()).then(|| Dest::place(Group::Dms, &self.own_dm, tr("Você"), "", Some(&self.me)));
        let mut out = forward::destinations(&here, &others, own.as_ref(), &pick.query, english());
        out.extend(pick.threads.iter().cloned());
        out
    }

    /// A choice: the files come first (one that fails keeps the picker open), then the package goes.
    fn forward_choose(&mut self, to: Dest) {
        let package = self.forward_package();
        let Some(pick) = self.forward.picker.as_mut().filter(|x| x.busy.is_none()) else { return };
        pick.error = None;
        let (Some((picked, text)), Some(s)) = (package, self.forward.selection.as_ref()) else {
            pick.error = Some(tr("Não deu pra encaminhar. Tente de novo.").into());
            return;
        };
        pick.busy = Some(to.key());
        self.forward.seq += 1;
        let seq = self.forward.seq;
        let files = forward::Files::default();
        let wanted: Vec<(String, String)> = picked.iter().flat_map(|m| &m.files).map(|f| (f["id"].as_str().unwrap_or("").to_string(), forward::file_name(f).to_string())).collect();
        let room = s.room.clone();
        self.forward.outgoing = Some(Outgoing { seq, to, text, n: picked.len(), files: files.clone() });
        if wanted.is_empty() {
            return self.forward_go();
        }
        let origin = jobs::origin();
        self.nav.jobs.run(Job::Forward(Step::Files(seq)), move || {
            for (id, name) in wanted {
                match person::get_bytes(&origin, &format!("/api/books/{}/files/{}", url_encode(&room), url_encode(&id))) {
                    Ok(bytes) => files.lock().unwrap_or_else(|e| e.into_inner()).push((name, bytes)),
                    Err(e) => {
                        eprintln!("error: forward a file: {e:#}");
                        return Ok(json!({"failed": name}));
                    }
                }
            }
            Ok(Value::Null)
        });
    }

    /// A forward's work answered (panels.rs nav_frame).
    pub(crate) fn forward_answered(&mut self, step: Step, r: Result<Value, String>) {
        match step {
            Step::Counted => {}
            Step::Threads(q) => {
                let found = match (&r, &self.forward.selection) {
                    (Ok(v), Some(s)) => forward::search_threads(v, &s.room),
                    _ => vec![],
                };
                if let Some(pick) = self.forward.picker.as_mut() {
                    pick.answered(&q, found);
                }
            }
            Step::Files(seq) => {
                // the picker closed meanwhile: that send is off
                if self.forward.outgoing.as_ref().is_none_or(|o| o.seq != seq) {
                    return;
                }
                let error = match &r {
                    Ok(v) => v["failed"].as_str().map(|name| trf("Não deu pra copiar o arquivo {name}. Tente de novo.", &[("name", name)])),
                    Err(_) => Some(tr("Não deu pra encaminhar. Tente de novo.").into()),
                };
                match error {
                    None => self.forward_go(),
                    Some(e) => {
                        self.forward.outgoing = None;
                        if let Some(pick) = self.forward.picker.as_mut() {
                            (pick.busy, pick.error) = (None, Some(e));
                        }
                    }
                }
            }
        }
    }

    /// The package is whole: it waits for its composer, selection mode ends, and the app goes there.
    fn forward_go(&mut self) {
        let (Some(o), Some(s)) = (self.forward.outgoing.take(), self.forward.selection.take()) else { return };
        self.forward.stop();
        let files = std::mem::take(&mut *o.files.lock().unwrap_or_else(|e| e.into_inner()));
        let body = forward::event(o.n, files.len(), forward::event_to(&o.to, &s.room), o.to.thread != "main", s.ranged);
        self.forward.hold(Pending { account: self.me.clone(), room: o.to.room.clone(), thread: o.to.thread.clone(), text: o.text, files, at: Instant::now() });
        self.forward_count(&s.room, body);
        // this same conversation: its composer, back in its place, takes it on the next frame
        if (&o.to.room, &o.to.thread) != (&s.room, &s.thread) {
            self.open_room_at(&o.to.room, &o.to.thread);
        }
    }

    /// The composer takes a package that waits for it: the text after its draft, the files as attachments, the focus.
    pub(crate) fn forward_fill(&mut self, ctx: &egui::Context) {
        let Some(room) = self.room_id.clone() else { return };
        let Some(got) = self.forward.take(&self.me, &room, &self.forward_thread(), Instant::now()) else { return };
        self.draft = forward::with_draft(&self.draft, &got.text);
        let mut refused = None;
        for (name, bytes) in got.files {
            self.comp.add(&self.nav.jobs, ctx, &room, name, bytes);
            refused = self.comp.error.take().or(refused);
        }
        self.comp.error = refused; // one file refused (too big, over ten) says why, whatever came after it
        self.focus_composer = true;
    }

    /// "Encaminhar para…", over everything.
    pub(crate) fn forward_picker(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(pick) = self.forward.picker.as_mut() else { return };
        // the threads of other rooms, once the typing stopped
        if let Some(due) = pick.due {
            let now = Instant::now();
            if now < due {
                ctx.request_repaint_after(due - now);
            } else {
                pick.due = None;
                let q = pick.query.trim().to_string();
                let (origin, path) = (jobs::origin(), format!("/api/search?q={}", url_encode(&q)));
                self.nav.jobs.run(Job::Forward(Step::Threads(q)), move || person::saved(&origin, |pe| pe.get(&path)));
            }
        }
        let rows = self.forward_dests();
        let icons: Vec<Option<u64>> = rows.iter().map(|d| self.rooms.iter().find(|r| r.room_id == d.room).and_then(|r| r.icon)).collect();
        let Some(pick) = self.forward.picker.as_mut() else { return };
        let n = rows.len();
        pick.selected = pick.selected.min(n.saturating_sub(1));
        let (mut go, mut close) = (None, false);
        ctx.input_mut(|i| {
            close = i.consume_key(Modifiers::NONE, Key::Escape);
            let (down, up, enter) = (i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::Enter));
            if n > 0 && (down || up) {
                pick.selected = (pick.selected + if down { 1 } else { n - 1 }) % n;
                pick.scroll = true;
            }
            if enter {
                go = rows.get(pick.selected).cloned();
            }
        });
        let screen = ctx.content_rect();
        let w = (screen.width() - 32.0).min(576.0);
        let id = egui::Id::new("forward_picker");
        let area = egui::Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, screen.height() * 0.12));
        let hits = &mut self.hits;
        let modal = egui::Modal::new(id).area(area).frame(palette::frame(p)).show(ctx, |ui| {
            ui.set_width(w);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let (head, _) = ui.allocate_exact_size(vec2(w, 48.0), Sense::hover());
            icons::paint(ui.painter(), Rect::from_center_size(pos2(head.left() + 24.0, head.center().y), Vec2::splat(16.0)), Icon::Search, 16.0, p.muted_fg);
            let field = Rect::from_min_max(pos2(head.left() + 40.0, head.top()), pos2(head.right() - 16.0, head.bottom()));
            let mut fui = ui.new_child(UiBuilder::new().max_rect(field).layout(Layout::left_to_right(Align::Center)));
            fui.visuals_mut().weak_text_color = Some(p.muted_fg);
            let body = ds::body(ds::weight::REGULAR);
            let edit = fui.add(
                egui::TextEdit::singleline(&mut pick.query)
                    .id(egui::Id::new("forward_input"))
                    .hint_text(egui::RichText::new(tr("Encaminhar para…")).font(body.clone()))
                    .font(body)
                    .frame(Frame::NONE)
                    .desired_width(field.width()),
            );
            if !edit.has_focus() {
                edit.request_focus();
            }
            if edit.changed() {
                pick.edited(Instant::now());
            }
            hits.insert("forward_input".into(), edit.rect);
            ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, p.border));
            let line = |ui: &mut egui::Ui, text: &str, spin: bool| {
                let (r, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
                let g = ui.painter().layout_no_wrap(text.into(), ds::meta(), p.muted_fg);
                let lead = if spin { 22.0 } else { 0.0 };
                let x = r.center().x - (g.size().x + lead) / 2.0;
                if spin {
                    ui.put(Rect::from_center_size(pos2(x + 7.0, r.center().y), Vec2::splat(14.0)), crate::ds::spinner::Spinner::new().size(14.0).color(p.muted_fg));
                }
                ui.painter().galley(ds::text_pos(x + lead, r.center().y, &g), g, p.muted_fg);
            };
            // min_scrolled_height: up to the cap the list takes its own height, not the one it had for the last query
            let cap = (screen.height() * 0.6).min(416.0);
            ui.spacing_mut().scroll.fade.strength = 0.0; // it would square the card's round corners
            egui::ScrollArea::vertical().max_height(cap).min_scrolled_height(cap).auto_shrink([false, true]).show(ui, |ui| {
                ui.add_space(4.0);
                let mut last = None;
                for (i, d) in rows.iter().enumerate() {
                    if last != Some(d.group) {
                        last = Some(d.group);
                        let (h, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
                        ui.painter().text(pos2(h.left() + 12.0, h.center().y), Align2::LEFT_CENTER, tr(d.group.label()), ds::font(crate::ds::text::XS.size, ds::weight::MEDIUM), p.muted_fg);
                    }
                    let busy = pick.busy.as_ref().map(|k| *k == d.key());
                    let h = if d.detail.is_empty() { 44.0 } else { 52.0 };
                    let (row, resp) = ui.allocate_exact_size(vec2(w, h), if busy.is_none() { Sense::click() } else { Sense::hover() });
                    let inner = row.shrink2(vec2(4.0, 0.0));
                    if resp.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                        pick.selected = i;
                    }
                    ui.scope(|ui| {
                        if busy == Some(false) {
                            ui.multiply_opacity(0.5);
                        }
                        if i == pick.selected {
                            ui.painter().rect_filled(inner, radius::LG, p.accent);
                            if std::mem::take(&mut pick.scroll) {
                                ui.scroll_to_rect(row, None);
                            }
                        }
                        let face = Rect::from_center_size(pos2(inner.left() + 8.0 + 16.0, inner.center().y), Vec2::splat(32.0));
                        if d.thread != "main" {
                            ui.painter().rect_filled(face, radius::LG, p.muted);
                            icons::paint(ui.painter(), face, Icon::Target, 16.0, p.muted_fg);
                        } else if let Some(email) = &d.person {
                            avatar::paint(ui.ctx(), ui.painter(), face, email);
                        } else {
                            // "Sala principal" wears its room's mark
                            let title = if d.group == Group::Here && !d.detail.is_empty() { &d.detail } else { &d.title };
                            avatar::paint_room(ui.ctx(), ui.painter(), face, title, 8.0, icons[i].map(|v| (d.room.as_str(), v)));
                        }
                        let x = face.right() + 12.0;
                        let text = |ui: &egui::Ui, s: &str, font: egui::FontId, color: Color32, y: f32| {
                            let mut job = LayoutJob::simple_singleline(s.into(), font, color);
                            job.wrap = TextWrapping::truncate_at_width(inner.right() - 36.0 - x);
                            let g = ui.painter().layout_job(job);
                            ui.painter().galley(ds::text_pos(x, y, &g), g, color);
                        };
                        let (cy, two) = (inner.center().y, !d.detail.is_empty());
                        text(ui, &d.title, ds::body(ds::weight::MEDIUM), p.foreground, if two { cy - 8.0 } else { cy });
                        if two {
                            text(ui, &d.detail, ds::meta(), p.muted_fg, cy + 10.0);
                        }
                        if busy == Some(true) {
                            ui.put(Rect::from_center_size(pos2(inner.right() - 16.0, cy), Vec2::splat(16.0)), crate::ds::spinner::Spinner::new().size(16.0).color(p.muted_fg));
                        }
                    });
                    if ui.clip_rect().contains(row.center()) {
                        hits.insert(format!("forward_to_{}", d.key()), row);
                    }
                    if busy.is_none() && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        go = Some(d.clone());
                    }
                }
                if pick.searching {
                    line(ui, tr("Buscando threads…"), true);
                } else if rows.is_empty() {
                    line(ui, tr("Nada com esse nome."), false);
                }
                ui.add_space(4.0);
            });
            if let Some(e) = &pick.error {
                let g = ui.painter().layout(e.clone(), ds::body(ds::weight::REGULAR), p.destructive, w - 32.0);
                let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 20.0), Sense::hover());
                ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.border));
                ui.painter().galley(pos2(r.left() + 16.0, r.top() + 10.0), g, p.destructive);
                hits.insert("forward_error".into(), r);
            }
        });
        if close || modal.backdrop_response.clicked() {
            (self.forward.picker, self.forward.outgoing) = (None, None);
        } else if let Some(to) = go {
            self.forward_choose(to);
        }
    }
}
