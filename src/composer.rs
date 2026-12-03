//! The web's composer (web/features/composer: ComposerForm, ChatField, EmojiPicker, drafts.ts): one muted row with
//! `+` (attach a file, mention someone), the field, emoji, mic and send. Files come from the `+` menu (the native
//! open panel), a drop on the window or ⌘V of an image; each uploads at once as the person and shows as a chip
//! (128 px card: preview or file icon, name, "Enviando…"/"Pronto", ×) until the message goes with their ids.
//! `@par` suggests people of the room and @room, `:sho` emoji (same list, keys and close rules as the web).
//! Drafts are kept per room and thread, across launches (the web keeps them in IndexedDB).

use crate::ds::menu::{Item, Menu};
use crate::ds::radius;
use crate::ds::tooltip::Side;
use crate::emoji;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::jobs::{self, Job};
use crate::theme::Palette;
use crate::{App, View};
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

    /// The web's composer (ComposerForm + ChatField, shape.ts): a muted rounded-xl box (an inset `input` ring while
    /// focused) holding the reply bar and the attachment cards on top, then the 56 px row: `+`, the field (15 px),
    /// emoji, mic and a round send, bottom-aligned with 2 px between.
    pub(crate) fn composer(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let key = self.thread_key();
        self.comp.switch(&key, &mut self.draft);
        let id = egui::Id::from("composer");
        let ctx = ui.ctx().clone();
        let c = crate::ds::colors(&ctx);
        let focused = ctx.memory(|m| m.has_focus(id));
        self.composer_input(&ctx, focused);
        let (members, names) = self.room.as_ref().map(|r| (r.members.clone(), crate::panels::names(r))).unwrap_or_default();
        let picks = if focused { self.comp.picks(&self.draft, &members, &names, &self.me) } else { None };
        let mut chosen: Option<usize> = None;
        let mut emoji_rect = egui::Rect::NOTHING;
        // COMPOSER_FRAME md: px-2 pt-1 pb-2, inside COMPOSER_SLOT (mr-2 px-2)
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
                if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
                    // the web's drop hint: rounded-control border-2 border-dashed border-primary bg-primary/10 p-4, gap-2
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
                    ui.painter().rect_filled(r, radius::CONTROL, p.primary.gamma_multiply(0.1));
                    crate::dashed_round_rect(ui.painter(), r, radius::CONTROL, Stroke::new(2.0, p.primary));
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, tr("Anexar arquivo"), FontId::proportional(14.0), p.foreground);
                    ui.add_space(8.0);
                }
                let has_picks = picks.as_ref().is_some_and(|(_, items)| !items.is_empty());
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
                // ↑ in an empty composer edits your last message in this thread, in place (the web's lastEditable)
                if focused
                    && !has_picks
                    && self.draft.is_empty()
                    && self.comp.files.is_empty()
                    && ui.input(|i| i.key_pressed(Key::ArrowUp) && i.modifiers.is_none())
                    && self.edit_last()
                {
                    ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowUp));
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
                // COMPOSER_BOX: rounded-xl bg-muted; focus-within: inset 0 0 0 1px var(--vb-input) (no ring at rest)
                let card = Frame::new()
                    .fill(p.muted)
                    .corner_radius(radius::XL)
                    .stroke(Stroke::new(1.0, if focused { p.input } else { Color32::TRANSPARENT }))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 0.0;
                        self.reply_bar(ui, p);
                        if !self.comp.files.is_empty() {
                            self.chips(ui, p);
                        }
                        ui.visuals_mut().weak_text_color = Some(p.subtle_fg); // the placeholder's colour
                        // COMPOSER_ROW: min-h-14 px-1.5 py-3 (the 1 px ring is in the frame's size)
                        Frame::new().inner_margin(Margin::symmetric(5, 11)).show(ui, |ui| {
                            // ponytail: centred, not bottom-aligned, while the field grows (egui's Align::Max takes the panel's height)
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0; // gap-0.5
                                // FIELD_ICON: ghost, muted-foreground, hover secondary-hover + foreground; open: the hover look
                                let field_icon = |ui: &mut egui::Ui, icon: Icon, tip: &str, open: bool| {
                                    let b = crate::ds::button::Button::icon(icon, tip).size(crate::ds::button::Size::Icon).color(p.muted_fg).hover(c.secondary_hover, p.foreground);
                                    ui.add(if open { b.pin(crate::ds::button::Pin::Hover) } else { b })
                                };
                                let more = field_icon(ui, Icon::Plus, tr("Mais opções"), self.comp.menu);
                                self.hits.insert("composer_more".into(), more.rect);
                                if more.clicked() {
                                    self.comp.menu = !self.comp.menu;
                                }
                                let w = ui.available_width() - 3.0 * 32.0 - 3.0 * 2.0;
                                let out = egui::TextEdit::multiline(&mut self.draft)
                                    .id(id)
                                    .hint_text(RichText::new(tr("Mensagem…")).size(15.0))
                                    .font(FontId::proportional(15.0))
                                    .frame(Frame::NONE)
                                    .margin(Margin::same(6)) // FIELD_TYPE px-1.5 py-1.5
                                    .min_size(vec2(0.0, 32.0)) // min-h-8
                                    .desired_rows(1)
                                    .desired_width(w)
                                    .show(ui);
                                if let Some(c) = out.cursor_range {
                                    self.comp.caret = c.primary.index.0;
                                }
                                if out.response.changed() {
                                    self.comp.closed_for = None;
                                }
                                self.hits.insert("composer".into(), out.response.rect);
                                let em = field_icon(ui, Icon::Smile, tr("Emoji"), self.comp.picker.is_some());
                                emoji_rect = em.rect;
                                self.hits.insert("emoji_button".into(), em.rect);
                                if em.clicked() {
                                    self.comp.picker = if self.comp.picker.is_some() { None } else { Some(String::new()) };
                                }
                                field_icon(ui, Icon::Mic, tr("Ditar (em breve)"), false);
                                // variant default, rounded-full; disabled (40 %) until there is something to send
                                let ready = (!self.draft.trim().is_empty() || !self.comp.files.is_empty()) && !self.sending && self.comp.ready_files().is_some();
                                let send = ui.add(crate::ds::button::Button::icon(Icon::ArrowUp, tr("Enviar")).variant(crate::ds::button::Variant::Default).size(crate::ds::button::Size::Icon).enabled(ready));
                                self.hits.insert("composer_send".into(), send.rect);
                                if send.clicked() {
                                    self.send_draft();
                                }
                            });
                        });
                    });
                // under the box: the error lines (text-xs text-destructive), gap-2
                for err in [self.error.as_ref(), self.comp.error.as_ref()].into_iter().flatten() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(err).size(12.0).color(p.destructive));
                }
                let top = card.response.rect.left_top();
                // the + menu (ComposerMenuItems): above its trigger, mb-2, min-w-56
                if self.comp.menu {
                    let anchor = self.hits.get("composer_more").copied().unwrap_or(egui::Rect::from_min_size(top, Vec2::ZERO));
                    let paste = if cfg!(target_os = "macos") { tr("ou Cmd+V") } else { tr("ou Ctrl+V") };
                    let shown = Menu::new(egui::Id::new("composer_menu"), anchor).side(Side::Top, 8.0).align(crate::ds::float::Align::Start).min_width(224.0).show(&ctx, |m| {
                        if m.item(Item::new(tr("Anexar arquivo")).icon(Icon::Paperclip).shortcut(paste)).clicked() {
                            #[cfg(any(target_os = "macos", windows))]
                            if let Some(room) = self.room_id.clone() {
                                for path in crate::os::pick_files() {
                                    self.comp.add_path(&self.nav.jobs, &ctx, &room, &path);
                                }
                            }
                        }
                        if m.item(Item::new(tr("Mencionar alguém")).icon(Icon::AtSign)).clicked() {
                            let at = self.comp.caret.min(self.draft.chars().count());
                            let before: String = self.draft.chars().take(at).collect();
                            let ins = if before.is_empty() || before.ends_with(char::is_whitespace) { "@" } else { " @" };
                            let to = splice(&mut self.draft, at, at, ins);
                            set_caret(&ctx, id, to);
                            self.comp.closed_for = None;
                        }
                    });
                    if shown.close {
                        self.comp.menu = false;
                    }
                }
                // the suggestions (listbox): bottom-full left-3 of the composer strip, rounded-xl bg-popover p-1
                // shadow-edge-raised; options min-h-8 rounded-lg px-2 py-1.5 gap-2, the selected one bg-accent
                if let Some((start, items)) = &picks {
                    if !items.is_empty() {
                        let font = |w: u16, s: f32| crate::ds::font(s, w);
                        let max_w = ui.available_width() - 16.0;
                        let lay = |ui: &egui::Ui, pick: &Pick| {
                            // a person: their name (medium) then @handle (small, muted); @room: "@room" (bold) then the label;
                            // an emoji: :name: (muted)
                            let (a, b) = match (pick.emoji, pick.email.is_empty()) {
                                (Some(_), _) => ((pick.label.clone(), font(400, 14.0), p.muted_fg), None),
                                (None, false) => ((pick.label.clone(), font(500, 14.0), p.foreground), Some((pick.detail.clone(), font(400, 12.0), p.muted_fg))),
                                (None, true) => ((pick.detail.clone(), font(700, 14.0), p.foreground), Some((pick.label.clone(), font(400, 12.0), p.muted_fg))),
                            };
                            // truncated so a long name stays inside the popover in a narrow window
                            let room = (max_w - 8.0 - 24.0 - 8.0 - 8.0).max(40.0);
                            let one = |t: String, f: FontId, c: Color32, w: f32| {
                                let mut job = egui::text::LayoutJob::simple_singleline(t, f, c);
                                job.wrap = egui::text::TextWrapping::truncate_at_width(w.max(20.0));
                                ui.fonts_mut(|fo| fo.layout_job(job))
                            };
                            let ga = one(a.0, a.1, a.2, room * if b.is_some() { 0.65 } else { 1.0 });
                            let left = room - ga.size().x - 8.0;
                            let gb = b.map(|b| one(b.0, b.1, b.2, left));
                            (ga, gb)
                        };
                        let anchor = top + vec2(4.0, -4.0);
                        let area = egui::Area::new(egui::Id::new("composer_picks")).order(egui::Order::Foreground).pivot(Align2::LEFT_BOTTOM).fixed_pos(anchor);
                        area.show(&ctx, |ui| {
                            let shadow = ui.painter().add(egui::Shape::Noop);
                            let inner = Frame::new().fill(p.popover).corner_radius(radius::XL).inner_margin(Margin::same(4)).show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                let laid: Vec<_> = items.iter().map(|pick| lay(ui, pick)).collect();
                                let lead = 24.0;
                                let row_w = laid
                                    .iter()
                                    .map(|(a, b)| 8.0 + lead + 8.0 + a.size().x + b.as_ref().map_or(0.0, |b| 8.0 + b.size().x) + 8.0)
                                    .fold(0.0_f32, f32::max)
                                    .min(max_w);
                                for (i, (pick, (ga, gb))) in items.iter().zip(laid).enumerate() {
                                    let sel = i == self.comp.pick_at % items.len();
                                    let (r, resp) = ui.allocate_exact_size(vec2(row_w, 32.0), Sense::click());
                                    if sel || resp.hovered() {
                                        ui.painter().rect_filled(r, radius::LG, p.accent);
                                    }
                                    let x = r.left() + 8.0;
                                    let lead_rect = egui::Rect::from_min_size(pos2(x, r.center().y - lead / 2.0), Vec2::splat(lead));
                                    match pick.emoji {
                                        // w-6 text-lg
                                        Some(e) => emoji::paint(ui, egui::Rect::from_center_size(lead_rect.center(), Vec2::splat(18.0)), e),
                                        // Avatar xs, fallback "@"
                                        None if pick.email.is_empty() => {
                                            ui.painter().circle_filled(lead_rect.center(), lead / 2.0, p.muted);
                                            ui.painter().text(lead_rect.center(), Align2::CENTER_CENTER, "@", font(500, 11.0), p.muted_fg);
                                        }
                                        None => {
                                            crate::avatar::paint(ui.ctx(), ui.painter(), lead_rect, &pick.email);
                                        }
                                    }
                                    let tx = x + lead + 8.0;
                                    let aw = ga.size().x;
                                    ui.painter().galley(pos2(tx, r.center().y - ga.size().y / 2.0), ga, p.foreground);
                                    if let Some(gb) = gb {
                                        ui.painter().galley(pos2(tx + aw + 8.0, r.center().y - gb.size().y / 2.0), gb, p.muted_fg);
                                    }
                                    if i == 0 {
                                        self.hits.insert("pick_first".into(), r);
                                    }
                                    if resp.clicked() {
                                        chosen = Some(i);
                                    }
                                }
                            });
                            let rect = inner.response.rect;
                            let dark = crate::ds::is_dark(ui.ctx());
                            let shapes = crate::ds::elevation::outer(rect, radius::XL, &crate::ds::elevation::edge_raised(dark, c));
                            ui.painter().set(shadow, egui::Shape::Vec(shapes));
                        });
                        if let Some(i) = chosen {
                            let to = splice(&mut self.draft, *start, self.comp.caret, &items[i].insert);
                            self.comp.caret = to;
                            set_caret(&ctx, id, to);
                        }
                    }
                }
            });
        self.emoji_picker(&ctx, id, emoji_rect, p);
    }

    /// The attachments (AttachmentCards.svelte): `px-2 pt-2 gap-2` above the row, one 128 px card each (rounded-control
    /// bg-card p-2 shadow-edge, gap-1): an image's 80 px preview (rounded-sm, cover) or a file icon, the name (text-xs,
    /// wrapping), its status (muted), and a 24 px round × at the top right (bg-card shadow-edge).
    fn chips(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let mut remove = None;
        let (c, dark) = (crate::ds::colors(ui.ctx()), crate::ds::is_dark(ui.ctx()));
        Frame::new().inner_margin(Margin { left: 8, right: 8, top: 8, bottom: 0 }).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for f in &self.comp.files {
                    let text_w = 112.0;
                    let name = ui.painter().layout(f.name.clone(), FontId::proportional(12.0), p.foreground, text_w);
                    let (status, sc) = match &f.state {
                        Up::Uploading => (tr("Enviando…").to_string(), p.muted_fg),
                        Up::Ready(_) => (tr("Pronto").to_string(), p.muted_fg),
                        Up::Failed(e) => (e.clone(), p.destructive),
                    };
                    let status = ui.painter().layout(status, FontId::proportional(12.0), sc, text_w);
                    let lead = if f.thumb.is_some() { 80.0 } else { 16.0 };
                    let h = 8.0 + lead + 4.0 + name.size().y + 4.0 + status.size().y + 8.0;
                    let (r, _) = ui.allocate_exact_size(vec2(128.0, h), Sense::hover());
                    crate::ds::elevation::paint_outer(ui.painter(), r, radius::CONTROL, &crate::ds::elevation::edge(dark, c));
                    ui.painter().rect_filled(r, radius::CONTROL, p.card);
                    let mut y = r.top() + 8.0;
                    match &f.thumb {
                        Some(t) => {
                            let img = egui::Rect::from_min_size(pos2(r.left() + 8.0, y), vec2(112.0, 80.0));
                            let s = t.size_vec2();
                            // object-cover: crop the longer side
                            let (u, v) = if s.x / s.y > 112.0 / 80.0 { ((112.0 / 80.0) * s.y / s.x, 1.0) } else { (1.0, (80.0 / 112.0) * s.x / s.y) };
                            let uv = egui::Rect::from_center_size(pos2(0.5, 0.5), vec2(u, v));
                            egui::Image::from_texture(t).uv(uv).corner_radius(radius::SM).paint_at(ui, img);
                        }
                        None => icons::paint(ui.painter(), egui::Rect::from_min_size(pos2(r.left() + 8.0, y), Vec2::splat(16.0)), Icon::Doc, 16.0, p.foreground),
                    }
                    y += lead + 4.0;
                    let nh = name.size().y;
                    ui.painter().galley(pos2(r.left() + 8.0, y), name, p.foreground);
                    ui.painter().galley(pos2(r.left() + 8.0, y + nh + 4.0), status, sc);
                    // IconButton icon-xs: absolute right-1 top-1, rounded-full bg-card shadow-edge
                    let x = egui::Rect::from_min_size(pos2(r.right() - 4.0 - 24.0, r.top() + 4.0), Vec2::splat(24.0));
                    let xr = ui.interact(x, egui::Id::new(("unattach", f.id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tr("Remover anexo"));
                    crate::ds::elevation::paint_outer(ui.painter(), x, 12.0, &crate::ds::elevation::edge(dark, c));
                    ui.painter().circle_filled(x.center(), 12.0, if xr.hovered() { p.accent } else { p.card });
                    icons::paint(ui.painter(), x, Icon::X, 14.0, p.foreground);
                    if xr.clicked() {
                        remove = Some(f.id);
                    }
                    self.hits.entry("attachment".into()).or_insert(r);
                }
            });
        });
        if let Some(id) = remove {
            self.comp.files.retain(|f| f.id != id);
        }
    }

    /// The web's EmojiPicker on a computer: a popover over the emoji button (side top, align end, 6 away), w-80 p-3
    /// gap-2: the search, then the grid (38 px columns that stretch, gap-1, max-h-60) of ghost buttons; Enter picks the
    /// first. Esc or a click outside closes it.
    fn emoji_picker(&mut self, ctx: &egui::Context, field: egui::Id, anchor: egui::Rect, p: &Palette) {
        let Some(mut query) = self.comp.picker.take() else { return };
        let mut pick = None;
        let shown = crate::ds::popover::Popover::new(egui::Id::new("emoji_picker"), anchor)
            .side(Side::Top, 6.0)
            .align(crate::ds::float::Align::End)
            .width(Some(320.0))
            .pad(Vec2::splat(12.0))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                let search = crate::ds::input::Input::new(&mut query).id(egui::Id::new("emoji_search")).hint(tr("Buscar emoji…")).width(ui.available_width()).show(ui).response;
                if !search.has_focus() && query.is_empty() {
                    search.request_focus();
                }
                let picks = emoji::picks(&query);
                if search.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    pick = picks.first().map(|(e, _)| *e);
                }
                egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                    let cols = ((ui.available_width() + 4.0) / (38.0 + 4.0)).floor().max(1.0);
                    let cell = vec2(((ui.available_width() - (cols - 1.0) * 4.0) / cols - 0.5).floor(), 36.0); // under the row's width, so float rounding never wraps at cols - 1
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                        for (i, (e, name)) in picks.iter().enumerate() {
                            let (r, resp) = ui.allocate_exact_size(cell, Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(r, radius::BUTTON, p.accent);
                            }
                            emoji::paint(ui, egui::Rect::from_center_size(r.center(), Vec2::splat(20.0)), e);
                            if i == 0 {
                                self.hits.insert("emoji_first".into(), r);
                            }
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(format!(":{name}:")).clicked() {
                                pick = Some(*e);
                            }
                        }
                    });
                });
            });
        match pick {
            Some(e) => {
                let at = self.comp.caret.min(self.draft.chars().count());
                let to = splice(&mut self.draft, at, at, e);
                self.comp.caret = to;
                set_caret(ctx, field, to);
            }
            None if !shown.dismissed => self.comp.picker = Some(query),
            None => {}
        }
    }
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
