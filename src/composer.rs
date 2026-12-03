//! The web's composer (web/features/composer: ComposerForm, ChatField, EmojiPicker, drafts.ts): one muted row with
//! `+` (attach a file, mention someone), the field, emoji, mic and send. Files come from the `+` menu (the native
//! open panel), a drop on the window or ⌘V of an image; each uploads at once as the person and shows as a chip
//! (128 px card: preview or file icon, name, "Enviando…"/"Pronto", ×) until the message goes with their ids.
//! `@par` suggests people of the room and @room, `:sho` emoji (same list, keys and close rules as the web).
//! Drafts are kept per room and thread, across launches (the web keeps them in IndexedDB).

use crate::ds::radius;
use crate::emoji;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::jobs::{self, Job};
use crate::theme::{self, Palette};
use crate::{App, View, icon_button};
use crate::ds::tooltip::DsTooltip;
use egui::{Align2, Color32, FontId, Frame, Key, Margin, RichText, Sense, Stroke, TextureHandle, Vec2, pos2, vec2};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

const DRAFTS_KEY: &str = "drafts";
const FILE_LIMIT: usize = 10; // MESSAGE_FILE_LIMIT
const MAX_BYTES: usize = 10 * 1024 * 1024;
const MAX_AUDIO_BYTES: usize = 50 * 1024 * 1024;

pub enum Up {
    Uploading,
    /// The server's file id.
    Ready(String),
    Failed(String),
}

pub struct Attachment {
    pub id: u64,
    pub name: String,
    pub state: Up,
    thumb: Option<TextureHandle>,
}

/// A suggestion under `@par` or `:sho`: what replaces the typed text from `start` to the caret.
pub struct Pick {
    pub insert: String,
    pub label: String,
    pub detail: String,
    pub emoji: Option<&'static str>,
    pub email: String,
}

#[derive(Default)]
pub struct Composer {
    pub files: Vec<Attachment>,
    /// Drafts of the other rooms/threads (the open one is App::draft), and their files.
    drafts: HashMap<String, String>,
    parked: HashMap<String, Vec<Attachment>>,
    key: String,
    next: u64,
    /// Caret (char index) after the last frame, for inserting picks.
    pub caret: usize,
    pub menu: bool,
    /// The emoji picker's search, while it is open.
    pub picker: Option<String>,
    pick_at: usize,
    /// Esc closed the suggestions; they open again as soon as the text changes.
    closed_for: Option<String>,
    pub error: Option<String>,
}

/// The web's accepted types (shared/composition.ts FILE_TYPES), from the extension like normalizeFile.
pub fn mime_for(name: &str) -> Option<&'static str> {
    let ext = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "pdf" => "application/pdf",
        "html" | "htm" => "text/html",
        "md" => "text/markdown",
        "txt" => "text/plain",
        "csv" => "text/csv",
        "m4a" => "audio/x-m4a",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "aac" => "audio/aac",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "webm" => "audio/webm",
        "flac" => "audio/flac",
        _ => return None,
    })
}

/// Lower case, accents off, only [a-z0-9._-] (the web's `fold`).
pub fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c))
        .collect()
}

/// `@par` before the caret (the web's mentionPicks): after a space or the start. People of the room but you
/// (read_room's members, "email @handle"), then @room. Returns where the `@` sits (char index) and up to 8 picks.
pub fn mention_picks(text: &str, caret: usize, members: &[String], names: &HashMap<String, String>, me: &str) -> Option<(usize, Vec<Pick>)> {
    let before: Vec<char> = text.chars().take(caret).collect();
    let mut i = before.len();
    while i > 0 && (before[i - 1].is_alphanumeric() || "._-".contains(before[i - 1])) {
        i -= 1;
    }
    if i == 0 || before[i - 1] != '@' || (i >= 2 && !before[i - 2].is_whitespace()) {
        return None;
    }
    let query = fold(&before[i..].iter().collect::<String>());
    let mut people: Vec<Pick> = members
        .iter()
        .filter_map(|m| {
            let (email, handle) = m.split_once(' ').map_or((m.as_str(), ""), |(e, h)| (e, h.trim_start_matches('@')));
            (email != me).then(|| {
                let handle = if handle.is_empty() { fold(email.split('@').next().unwrap_or("")) } else { handle.to_string() };
                let name = names.get(email).cloned().unwrap_or_else(|| email.split('@').next().unwrap_or("").to_string());
                let label = if fold(&name) == handle { email.to_string() } else { name };
                Pick { insert: format!("@{handle} "), label, detail: format!("@{handle}"), emoji: None, email: email.to_string() }
            })
        })
        .collect();
    people.push(Pick { insert: "@room ".into(), label: tr("todos na sala").into(), detail: "@room".into(), emoji: None, email: String::new() });
    let items: Vec<Pick> = people
        .into_iter()
        .filter(|p| query.is_empty() || p.detail[1..].starts_with(&query) || fold(&p.label).contains(&query))
        .take(8)
        .collect();
    Some((i - 1, items))
}

/// Replaces chars [from, to) of `s` with `with`; returns the char index right after it.
pub fn splice(s: &mut String, from: usize, to: usize, with: &str) -> usize {
    let at = |i: usize| s.char_indices().nth(i).map_or(s.len(), |(b, _)| b);
    let (a, b) = (at(from), at(to));
    s.replace_range(a..b, with);
    from + with.chars().count()
}

impl Composer {
    pub fn load(storage: Option<&dyn eframe::Storage>) -> Self {
        let drafts = storage.filter(|_| crate::cache_on()).and_then(|s| eframe::get_value(s, DRAFTS_KEY)).unwrap_or_default();
        Self { drafts, ..Default::default() }
    }

    pub fn save(&self, storage: &mut dyn eframe::Storage, open: &str) {
        if crate::cache_on() {
            let mut all = self.drafts.clone();
            all.insert(self.key.clone(), open.to_string());
            all.retain(|_, v| !v.trim().is_empty());
            eframe::set_value(storage, DRAFTS_KEY, &all);
        }
    }

    /// The ids of the uploaded files, or None while one is still uploading.
    pub fn ready_files(&self) -> Option<Vec<String>> {
        let mut ids = vec![];
        for f in &self.files {
            match &f.state {
                Up::Uploading => return None,
                Up::Ready(id) => ids.push(id.clone()),
                Up::Failed(_) => {}
            }
        }
        Some(ids)
    }

    /// Another room or thread opened: park this one's draft and files, bring back that one's.
    pub fn switch(&mut self, key: &str, draft: &mut String) {
        if self.key == key {
            return;
        }
        let old = std::mem::replace(&mut self.key, key.to_string());
        self.drafts.insert(old.clone(), std::mem::take(draft));
        self.parked.insert(old, std::mem::take(&mut self.files));
        *draft = self.drafts.remove(key).unwrap_or_default();
        self.files = self.parked.remove(key).unwrap_or_default();
        self.picker = None;
        self.menu = false;
    }

    /// A file to attach: checked like the web (type, size), then uploaded as the person.
    pub fn add(&mut self, jobs: &jobs::Jobs, ctx: &egui::Context, room: &str, name: String, bytes: Vec<u8>) {
        let Some(mime) = mime_for(&name) else {
            self.error = Some(format!("{name}: {}", tr("Tipo de arquivo não aceito.")));
            return;
        };
        let max = if mime.starts_with("audio/") { MAX_AUDIO_BYTES } else { MAX_BYTES };
        if bytes.is_empty() || bytes.len() > max || self.files.len() >= FILE_LIMIT {
            self.error = Some(format!("{name}: {}", tr("Arquivo grande demais.")));
            return;
        }
        self.error = None;
        self.next += 1;
        let id = self.next;
        let thumb = mime
            .starts_with("image/")
            .then(|| emoji::decode(&bytes))
            .flatten()
            .map(|img| ctx.load_texture(format!("attach-{id}"), img, egui::TextureOptions::LINEAR));
        self.files.push(Attachment { id, name: name.clone(), state: Up::Uploading, thumb });
        let room = room.to_string();
        jobs.write(Job::Upload(id), jobs::origin(), move |p| p.upload(&room, &name, mime, bytes));
    }

    pub fn add_path(&mut self, jobs: &jobs::Jobs, ctx: &egui::Context, room: &str, path: &Path) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match std::fs::read(path) {
            Ok(bytes) => self.add(jobs, ctx, room, name, bytes),
            Err(e) => self.error = Some(format!("{name}: {e}")),
        }
    }

    /// An upload's answer: the chip turns "Pronto" (or shows the error).
    pub fn uploaded(&mut self, id: u64, r: Result<Value, String>) {
        let found = self.files.iter_mut().chain(self.parked.values_mut().flatten()).find(|f| f.id == id);
        if let Some(f) = found {
            f.state = match r {
                Ok(meta) => meta["id"].as_str().map_or_else(|| Up::Failed("sem id".into()), |i| Up::Ready(i.into())),
                Err(e) => Up::Failed(e),
            };
        }
    }

    /// The `@`/`:` suggestions at the caret, unless Esc closed them for this text.
    fn picks(&self, draft: &str, members: &[String], names: &HashMap<String, String>, me: &str) -> Option<(usize, Vec<Pick>)> {
        if self.closed_for.as_deref() == Some(draft) {
            return None;
        }
        mention_picks(draft, self.caret, members, names, me).or_else(|| {
            emoji::typed(draft, self.caret).map(|(at, items)| {
                (at, items.into_iter().map(|(e, n)| Pick { insert: format!("{e} "), label: format!(":{n}:"), detail: String::new(), emoji: Some(e), email: String::new() }).collect())
            })
        })
    }
}

/// Puts the caret at char `at` and keeps the focus in the field.
fn set_caret(ctx: &egui::Context, id: egui::Id, at: usize) {
    if let Some(mut st) = egui::TextEdit::load_state(ctx, id) {
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(at))));
        st.store(ctx, id);
    }
    ctx.memory_mut(|m| m.request_focus(id));
}

impl App {
    fn thread_key(&self) -> String {
        let t = match &self.view {
            View::Main => "main",
            View::Epic(e) => e,
        };
        format!("{}:{t}", self.room_id.as_deref().unwrap_or(""))
    }

    /// Drops on the window and ⌘V of an image go to the open room's composer.
    fn composer_input(&mut self, ctx: &egui::Context, focused: bool) {
        let Some(room) = self.room_id.clone() else { return };
        let dropped: Vec<_> = ctx.input(|i| i.raw.dropped_files.clone());
        for f in dropped {
            self.comp.add_path(&self.nav.jobs, ctx, &room, f.path());
        }
        #[cfg(any(target_os = "macos", windows))]
        if crate::os::take_paste() && focused {
            if let Some(png) = clipboard_png() {
                let name = format!("print-{}.png", chrono::Local::now().format("%Y-%m-%d-%H-%M"));
                self.comp.add(&self.nav.jobs, ctx, &room, name, png);
            }
        }
        let _ = focused;
    }

    /// The web's composer (ComposerForm + ChatField): one muted rounded-xl row, min 56 px, `+` at the left, the field
    /// (15 px, grows up to 10 lines), emoji, mic and a round send at the right; chips above it.
    pub(crate) fn composer(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let key = self.thread_key();
        self.comp.switch(&key, &mut self.draft);
        let id = egui::Id::from("composer");
        let ctx = ui.ctx().clone();
        let focused = ctx.memory(|m| m.has_focus(id));
        self.composer_input(&ctx, focused);
        let (members, names) = self.room.as_ref().map(|r| (r.members.clone(), crate::panels::names(r))).unwrap_or_default();
        let picks = if focused { self.comp.picks(&self.draft, &members, &names, &self.me) } else { None };
        let mut chosen: Option<usize> = None;
        let mut field_rect = egui::Rect::NOTHING;
        egui::Panel::bottom("composer")
            .frame(Frame::new().fill(p.background).inner_margin(Margin { left: 16, right: 24, top: 4, bottom: 8 }))
            .show_separator_line(false)
            .show(ui, |ui| {
                if self.expired {
                    let (clicked, button) = crate::login::session_bar(ui, p, &self.login);
                    self.hits.insert("session_relogin".into(), button);
                    if clicked {
                        (self.login.waiting, self.login.error) = (true, None);
                        self.tx.send(crate::Cmd::Login).ok();
                    }
                    ui.add_space(6.0);
                }
                for err in [self.error.as_ref(), self.comp.error.as_ref()].into_iter().flatten() {
                    ui.label(RichText::new(err).size(12.0).color(Color32::from_rgb(0xdf, 0x22, 0x25)));
                }
                if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
                    // the web's drop hint: a dashed primary box
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
                    ui.painter().rect_filled(r, 12.0, p.primary.gamma_multiply(0.1));
                    crate::dashed_round_rect(ui.painter(), r, 12.0, Stroke::new(2.0, p.primary));
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, tr("Anexar arquivo"), FontId::proportional(14.0), p.foreground);
                }
                // the suggestions' keys come before Enter-sends: Enter/Tab pick, ↑↓ move, Esc closes
                if let Some((_, items)) = &picks {
                    let n = items.len();
                    ui.input_mut(|i| {
                        if n > 0 && (i.consume_key(egui::Modifiers::NONE, Key::Tab) || i.consume_key(egui::Modifiers::NONE, Key::Enter)) {
                            chosen = Some(self.comp.pick_at % n);
                        }
                        if n > 0 && i.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
                            self.comp.pick_at = (self.comp.pick_at + 1) % n;
                        }
                        if n > 0 && i.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
                            self.comp.pick_at = (self.comp.pick_at + n - 1) % n;
                        }
                        if i.consume_key(egui::Modifiers::NONE, Key::Escape) {
                            self.comp.closed_for = Some(self.draft.clone());
                        }
                    });
                } else {
                    self.comp.pick_at = 0;
                }
                // Enter sends, Shift+Enter breaks the line (as in the web composer).
                // Exact match: egui's consume_key ignores Shift, which made Shift+Enter send.
                if focused && ui.input_mut(|i| {
                    let n = i.events.len();
                    i.events.retain(|e| !matches!(e, egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.is_none()));
                    i.events.len() != n
                }) {
                    self.send_draft();
                }
                let card = Frame::new()
                    .fill(p.muted)
                    .corner_radius(12.0)
                    .stroke(Stroke::new(1.0, if focused { p.subtle_fg } else { p.input }))
                    .inner_margin(Margin::symmetric(6, 11))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        self.reply_bar(ui, p);
                        if !self.comp.files.is_empty() {
                            self.chips(ui, p);
                            ui.add_space(6.0);
                        }
                        ui.visuals_mut().weak_text_color = Some(p.subtle_fg); // the placeholder's colour
                        // ponytail: centred, not bottom-aligned, while the field grows (egui's Align::Max takes the panel's height)
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let more = icon_button(ui, Icon::Plus, p, tr("Mais"));
                            self.hits.insert("composer_more".into(), more.rect);
                            if more.clicked() {
                                self.comp.menu = !self.comp.menu;
                            }
                            let w = ui.available_width() - 3.0 * 34.0;
                            let out = egui::TextEdit::multiline(&mut self.draft)
                                .id(id)
                                .hint_text(RichText::new(tr("Mensagem…")).size(15.0))
                                .font(FontId::proportional(15.0))
                                .frame(Frame::NONE)
                                .margin(Margin { left: 12, right: 6, top: 6, bottom: 6 })
                                .desired_rows(1)
                                .desired_width(w)
                                .show(ui);
                            if let Some(c) = out.cursor_range {
                                self.comp.caret = c.primary.index.0;
                            }
                            if out.response.changed() {
                                self.comp.closed_for = None;
                            }
                            field_rect = out.response.rect;
                            self.hits.insert("composer".into(), out.response.rect);
                            let em = icon_button(ui, Icon::Smile, p, tr("Emoji"));
                            self.hits.insert("emoji_button".into(), em.rect);
                            if em.clicked() {
                                self.comp.picker = Some(String::new());
                            }
                            icon_button(ui, Icon::Mic, p, tr("Ditar (em breve)"));
                            let ready = (!self.draft.trim().is_empty() || !self.comp.files.is_empty()) && !self.sending && self.comp.ready_files().is_some();
                            let (rect, send) = ui.allocate_exact_size(Vec2::splat(32.0), if ready { Sense::click() } else { Sense::hover() });
                            let fill = if ready { p.primary } else { theme::mix(p.muted, p.primary, 0.4) };
                            ui.painter().circle_filled(rect.center(), 16.0, fill);
                            icons::paint(ui.painter(), rect, Icon::ArrowUp, 16.0, p.primary_fg);
                            if send.ds_tooltip(tr("Enviar")).clicked() {
                                self.send_draft();
                            }
                        });
                    });
                let top = card.response.rect.left_top();
                // `+`: Anexar arquivo (ou Cmd+V), Mencionar alguém @
                if self.comp.menu {
                    let area = egui::Area::new(egui::Id::new("composer_menu")).order(egui::Order::Foreground).pivot(Align2::LEFT_BOTTOM).fixed_pos(top + vec2(0.0, -6.0));
                    let r = area.show(&ctx, |ui| {
                        Frame::popup(ui.style()).fill(p.card).corner_radius(12.0).inner_margin(Margin::same(4)).show(ui, |ui| {
                            ui.set_min_width(220.0);
                            if menu_row(ui, &format!("{}  {}V", tr("Anexar arquivo"), crate::MOD_KEY), p).clicked() {
                                self.comp.menu = false;
                                #[cfg(any(target_os = "macos", windows))]
                                if let Some(room) = self.room_id.clone() {
                                    for path in crate::os::pick_files() {
                                        self.comp.add_path(&self.nav.jobs, &ctx, &room, &path);
                                    }
                                }
                            }
                            if menu_row(ui, &format!("{} @", tr("Mencionar alguém")), p).clicked() {
                                self.comp.menu = false;
                                let at = self.comp.caret.min(self.draft.chars().count());
                                let before: String = self.draft.chars().take(at).collect();
                                let ins = if before.is_empty() || before.ends_with(char::is_whitespace) { "@" } else { " @" };
                                let to = splice(&mut self.draft, at, at, ins);
                                set_caret(&ctx, id, to);
                                self.comp.closed_for = None;
                            }
                        });
                    });
                    let at = ctx.input(|i| i.pointer.interact_pos()).unwrap_or_default();
                    let on_plus = self.hits.get("composer_more").is_some_and(|r| r.contains(at));
                    if ctx.input(|i| i.pointer.any_pressed()) && !r.response.rect.contains(at) && !on_plus {
                        self.comp.menu = false;
                    }
                }
                // the suggestions, above the composer (the web's listbox at bottom-full left-3)
                if let Some((start, items)) = &picks {
                    if !items.is_empty() {
                        let area = egui::Area::new(egui::Id::new("composer_picks")).order(egui::Order::Foreground).pivot(Align2::LEFT_BOTTOM).fixed_pos(top + vec2(12.0, -4.0));
                        area.show(&ctx, |ui| {
                            Frame::popup(ui.style()).fill(p.card).corner_radius(12.0).inner_margin(Margin::same(4)).show(ui, |ui| {
                                ui.set_min_width(260.0);
                                for (i, pick) in items.iter().enumerate() {
                                    let sel = i == self.comp.pick_at % items.len();
                                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(260.0), 32.0), Sense::click());
                                    if sel || resp.hovered() {
                                        ui.painter().rect_filled(r, radius::MD, p.accent);
                                    }
                                    let x = r.left() + 8.0;
                                    match pick.emoji {
                                        Some(e) => emoji::paint(ui, egui::Rect::from_center_size(pos2(x + 10.0, r.center().y), Vec2::splat(18.0)), e),
                                        None if pick.email.is_empty() => icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(x + 10.0, r.center().y), Vec2::splat(16.0)), Icon::Users, 16.0, p.muted_fg),
                                        None => {
                                            crate::avatar::paint(ui.ctx(), ui.painter(), egui::Rect::from_center_size(pos2(x + 10.0, r.center().y), Vec2::splat(20.0)), &pick.email);
                                        }
                                    }
                                    let g = ui.painter().layout_no_wrap(pick.label.clone(), FontId::proportional(14.0), if pick.emoji.is_some() { p.muted_fg } else { p.foreground });
                                    let gw = g.size().x;
                                    ui.painter().galley(pos2(x + 28.0, r.center().y - g.size().y / 2.0), g, p.foreground);
                                    if !pick.detail.is_empty() {
                                        ui.painter().text(pos2(x + 36.0 + gw, r.center().y), Align2::LEFT_CENTER, &pick.detail, FontId::proportional(13.0), p.muted_fg);
                                    }
                                    if i == 0 {
                                        self.hits.insert("pick_first".into(), r);
                                    }
                                    if resp.clicked() {
                                        chosen = Some(i);
                                    }
                                }
                            });
                        });
                        if let Some(i) = chosen {
                            let to = splice(&mut self.draft, *start, self.comp.caret, &items[i].insert);
                            self.comp.caret = to;
                            set_caret(&ctx, id, to);
                        }
                    }
                }
            });
        self.emoji_picker(&ctx, id, p);
        let _ = field_rect;
    }

    /// The attachments: 128 px cards (preview 80 px or a file icon, name, status) with × at the top right.
    fn chips(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for f in &self.comp.files {
                let h = if f.thumb.is_some() { 132.0 } else { 72.0 };
                let (r, _) = ui.allocate_exact_size(vec2(128.0, h), Sense::hover());
                ui.painter().rect(r, radius::CONTROL, p.card, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                let mut y = r.top() + 8.0;
                match &f.thumb {
                    Some(t) => {
                        let img = egui::Rect::from_min_size(pos2(r.left() + 8.0, y), vec2(112.0, 80.0));
                        let s = t.size_vec2();
                        // object-cover: crop the longer side
                        let (u, v) = if s.x / s.y > 112.0 / 80.0 { ((112.0 / 80.0) * s.y / s.x, 1.0) } else { (1.0, (80.0 / 112.0) * s.x / s.y) };
                        let uv = egui::Rect::from_center_size(pos2(0.5, 0.5), vec2(u, v));
                        ui.painter().image(t.id(), img, uv, Color32::WHITE);
                        y += 84.0;
                    }
                    None => {
                        icons::paint(ui.painter(), egui::Rect::from_min_size(pos2(r.left() + 8.0, y), Vec2::splat(16.0)), Icon::Doc, 16.0, p.muted_fg);
                        y += 20.0;
                    }
                }
                let mut job = egui::text::LayoutJob::simple_singleline(f.name.clone(), FontId::proportional(12.0), p.foreground);
                job.wrap = egui::text::TextWrapping::truncate_at_width(112.0);
                let g = ui.fonts_mut(|fo| fo.layout_job(job));
                ui.painter().galley(pos2(r.left() + 8.0, y), g, p.foreground);
                let (status, c) = match &f.state {
                    Up::Uploading => (tr("Enviando…").to_string(), p.muted_fg),
                    Up::Ready(_) => (tr("Pronto").to_string(), p.muted_fg),
                    Up::Failed(e) => (e.clone(), Color32::from_rgb(0xdf, 0x22, 0x25)),
                };
                let mut job = egui::text::LayoutJob::simple_singleline(status, FontId::proportional(12.0), c);
                job.wrap = egui::text::TextWrapping::truncate_at_width(112.0);
                let g = ui.fonts_mut(|fo| fo.layout_job(job));
                ui.painter().galley(pos2(r.left() + 8.0, y + 17.0), g, c);
                let x = egui::Rect::from_center_size(pos2(r.right() - 12.0, r.top() + 12.0), Vec2::splat(20.0));
                let xr = ui.interact(x, egui::Id::new(("unattach", f.id)), Sense::click()).ds_tooltip(tr("Remover anexo"));
                ui.painter().circle(x.center(), 10.0, p.card, Stroke::new(1.0, p.border));
                icons::paint(ui.painter(), x, Icon::X, 12.0, if xr.hovered() { p.foreground } else { p.muted_fg });
                if xr.clicked() {
                    remove = Some(f.id);
                }
                self.hits.entry("attachment".into()).or_insert(r);
            }
        });
        if let Some(id) = remove {
            self.comp.files.retain(|f| f.id != id);
        }
    }

    /// The web's EmojiPicker: a dialog titled "Emoji", a search field and a grid of 38 px buttons; Enter picks the first.
    fn emoji_picker(&mut self, ctx: &egui::Context, field: egui::Id, p: &Palette) {
        let Some(mut query) = self.comp.picker.take() else { return };
        let mut pick = None;
        let mut open = true;
        let modal = egui::Modal::new(egui::Id::new("emoji_picker")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("Emoji")).font(crate::md::semibold(16.0)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Icon::X, p, tr("Fechar")).clicked() {
                        open = false;
                    }
                });
            });
            ui.add_space(8.0);
            let search = ui.add(egui::TextEdit::singleline(&mut query).hint_text(tr("Buscar emoji…")).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8)));
            if !search.has_focus() && query.is_empty() {
                search.request_focus();
            }
            let picks = emoji::picks(&query);
            if search.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                pick = picks.first().map(|(e, _)| *e);
            }
            ui.add_space(8.0);
            egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    for (i, (e, name)) in picks.iter().enumerate() {
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(r, radius::MD, p.accent);
                        }
                        emoji::paint(ui, egui::Rect::from_center_size(r.center(), Vec2::splat(22.0)), e);
                        if i == 0 {
                            self.hits.insert("emoji_first".into(), r);
                        }
                        if resp.ds_tooltip(format!(":{name}:")).clicked() {
                            pick = Some(*e);
                        }
                    }
                });
            });
        });
        if modal.should_close() {
            open = false;
        }
        match pick {
            Some(e) => {
                let at = self.comp.caret.min(self.draft.chars().count());
                let to = splice(&mut self.draft, at, at, e);
                self.comp.caret = to;
                set_caret(ctx, field, to);
            }
            None if open => self.comp.picker = Some(query),
            None => {}
        }
    }
}

/// A row of the `+` menu.
fn menu_row(ui: &mut egui::Ui, label: &str, p: &Palette) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(220.0), 32.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, radius::MD, p.accent);
    }
    ui.painter().text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), p.foreground);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The clipboard's image as PNG, when it holds an image and no text (text pastes into the field as usual).
#[cfg(any(target_os = "macos", windows))]
fn clipboard_png() -> Option<Vec<u8>> {
    let mut c = arboard::Clipboard::new().ok()?;
    if c.get_text().is_ok_and(|t| !t.is_empty()) {
        return None;
    }
    let img = c.get_image().ok()?;
    let rgba = image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())?;
    let mut out = std::io::Cursor::new(vec![]);
    rgba.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mentions_like_the_web() {
        let members = vec!["ana@x.test @ana".to_string(), "joao.silva@x.test @joao".to_string()];
        let names = HashMap::from([("joao.silva@x.test".to_string(), "João Silva".to_string())]);
        let (at, items) = mention_picks("oi @jo", 6, &members, &names, "ana@x.test").unwrap();
        assert_eq!(at, 3);
        assert_eq!(items[0].insert, "@joao ");
        assert_eq!(items[0].label, "João Silva");
        let (_, all) = mention_picks("@", 1, &members, &names, "ana@x.test").unwrap();
        assert_eq!(all.iter().map(|p| p.detail.as_str()).collect::<Vec<_>>(), ["@joao", "@room"]); // not you
        assert!(mention_picks("a@jo", 4, &members, &names, "").is_none()); // an email, not a mention
        let mut s = "oi @jo".to_string();
        assert_eq!(splice(&mut s, 3, 6, "@joao "), 9);
        assert_eq!(s, "oi @joao ");
        assert_eq!(mime_for("Print 1.PNG"), Some("image/png"));
        assert_eq!(mime_for("x.exe"), None);
        assert_eq!(fold("João"), "joao");
    }
}
