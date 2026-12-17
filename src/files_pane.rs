//! Arquivos (web/features/files: Files.svelte, model.ts, session.ts): every file of the room, not only the ones under
//! the messages loaded. The room state has the newest 12 and the pinned ones; opening the pane asks for the whole list
//! (`files.get`), as the web does. Kinds as pills, folders from the names' slashes, a grid of tiles (the image whole,
//! who sent it and when, the pin). "Enviar" puts the picked files in the open thread's composer, which uploads them at
//! once with its own limits and errors (composer.rs); each shows here as the room's `fileAdd` arrives.

use crate::App;
use crate::ds::button::{Button, Size, Variant};
use crate::ds::menu::{Dropdown, Item};
use crate::ds::tooltip::DsTooltip;
use crate::ds::{self, elevation, radius, text, weight};
use crate::files;
use crate::i18n::{english, tr, trf};
use crate::icons::{self, Icon};
use crate::jobs::{self, Job};
use crate::live_ui::ago;
use crate::panels::{FileData, pane_header, room_files};
use crate::theme::Palette;
use egui::{Align2, Color32, CornerRadius, Margin, Rect, RichText, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

/// FILES_CONFIRMATION_TIMEOUT: how long the list or a pin may take before the pane says it was not confirmed.
const CONFIRM: Duration = Duration::from_secs(10);
/// Opening the system's file picker: macOS and Windows only (as the composer's "Anexar arquivo").
const CAN_PICK: bool = cfg!(any(target_os = "macos", windows));
/// A tile's image is decoded at most this big; the viewer reads the file again at its own size.
const THUMB: u32 = 480;

/// The web's fileKinds, in order.
const KINDS: [(&str, &str); 8] =
    [("all", "Tudo"), ("img", "Imagens"), ("md", "Markdown"), ("txt", "Texto e CSV"), ("html", "HTML"), ("pdf", "PDF"), ("audio", "Áudios"), ("other", "Outros")];

fn kind_label(key: &str, pt: &'static str) -> &'static str {
    // "Tudo" is also a notification level ("All messages" in the table)
    if key == "all" && english() { "All" } else { tr(pt) }
}

fn str_of<'a>(f: &'a Value, key: &str) -> &'a str {
    f[key].as_str().unwrap_or("")
}

/// app/panels.ts `fileKind`.
pub fn kind_key(f: &Value) -> &'static str {
    let (ty, name) = (str_of(f, "type"), str_of(f, "name").to_lowercase());
    if ty.starts_with("image/") {
        "img"
    } else if ty.starts_with("audio/") {
        "audio"
    } else if ty == "text/html" {
        "html"
    } else if ty == "application/pdf" {
        "pdf"
    } else if name.ends_with(".md") || ty == "text/markdown" {
        "md"
    } else if ty == "text/plain" || ty == "text/csv" {
        "txt"
    } else {
        "other"
    }
}

/// What the pane shows (model.ts `filesModel`).
pub struct Model<'a> {
    pub counts: HashMap<&'static str, usize>,
    pub kind: &'static str,
    pub dir: String,
    /// `dir` and its slash, or nothing.
    pub prefix: String,
    /// The folder's own files, newest first; inside a folder only the newest of each name.
    pub list: Vec<&'a Value>,
    /// How many uploads each name has, inside a folder.
    pub versions: HashMap<&'a str, usize>,
    pub folders: Vec<(String, usize)>,
}

fn dir_of(f: &Value) -> &str {
    str_of(f, "name").rsplit_once('/').map_or("", |(d, _)| d)
}

fn newest_first(files: &mut [&Value]) {
    files.sort_by(|a, b| b["ts"].as_f64().unwrap_or(0.0).total_cmp(&a["ts"].as_f64().unwrap_or(0.0)));
}

/// `kind` and `dir` are what was last picked: a kind with no files left shows all, a folder with none shows the root.
pub fn model<'a>(all: &'a [Value], kind: &str, dir: &str) -> Model<'a> {
    let mut files: Vec<&Value> = all.iter().collect();
    newest_first(&mut files);
    let mut counts = HashMap::from([("all", files.len())]);
    for f in &files {
        *counts.entry(kind_key(f)).or_insert(0) += 1;
    }
    let kind = KINDS.iter().map(|k| k.0).find(|k| *k == kind && counts.get(k).is_some_and(|n| *n > 0)).unwrap_or("all");
    files.retain(|f| kind == "all" || kind_key(f) == kind);
    let under = |f: &Value, dir: &str| dir_of(f) == dir || dir_of(f).strip_prefix(dir).is_some_and(|r| r.starts_with('/'));
    let dir = if !dir.is_empty() && files.iter().any(|f| under(f, dir)) { dir.to_string() } else { String::new() };
    let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
    let mut folders = BTreeMap::new();
    let mut list: Vec<&Value> = vec![];
    for f in files {
        let parent = dir_of(f);
        if parent == dir {
            list.push(f);
        } else if let Some(rest) = parent.strip_prefix(&prefix) {
            *folders.entry(rest.split('/').next().unwrap_or("").to_string()).or_insert(0) += 1;
        }
    }
    let mut versions = HashMap::new();
    if !dir.is_empty() {
        for f in &list {
            *versions.entry(str_of(f, "name")).or_insert(0) += 1;
        }
        let mut seen = HashSet::new();
        list.retain(|f| seen.insert(str_of(f, "name")));
    }
    // localeCompare: no case before the rest
    let mut folders: Vec<(String, usize)> = folders.into_iter().collect();
    folders.sort_by_key(|(n, _)| n.to_lowercase());
    Model { counts, kind, dir, prefix, list, versions, folders }
}

/// The uploads of `f`'s name, newest first (file-viewer/model.ts `fileVersions`; `f` itself always among them).
pub fn versions_of(known: &[Value], f: &Value) -> Vec<Value> {
    let mut same: Vec<&Value> = known.iter().filter(|x| x["name"] == f["name"]).collect();
    newest_first(&mut same);
    let mut out: Vec<Value> = same.into_iter().cloned().collect();
    if !out.iter().any(|x| x["id"] == f["id"]) {
        out.push(f.clone());
    }
    out
}

/// Asking the room for its whole list: once per room state (a reconnect's state has a short list again).
#[derive(Default, Debug, PartialEq)]
enum Load {
    #[default]
    Idle,
    Asked(Instant, u32),
    /// Nothing came in CONFIRM: the pane says so, with "Tentar novamente".
    Failed(u32),
}

#[derive(Debug, PartialEq)]
struct PinWait {
    file: String,
    /// The pin being removed; None = pinning.
    unpin: Option<String>,
    /// When the server said yes: the pin shows once the room's own list has it.
    ack: Option<Instant>,
}

impl PinWait {
    fn settled(&self, pins: &[Value]) -> bool {
        match &self.unpin {
            None => pins.iter().any(|p| p["kind"] == "file" && p["ref"] == self.file.as_str()),
            Some(id) => !pins.iter().any(|p| p["id"] == id.as_str()),
        }
    }
}

#[derive(Default)]
pub struct FilesPane {
    room: String,
    kind: String,
    dir: String,
    load: Load,
    pin: Option<PinWait>,
    error: Option<String>,
}

impl FilesPane {
    /// Another room: its own filters, folder and questions (the web's session is one room's).
    fn enter(&mut self, room: &str) {
        if self.room != room {
            *self = FilesPane { room: room.into(), ..Default::default() };
        }
    }

    /// True = send `files.get` now.
    fn wants_list(&mut self, all: bool, state_no: u32, now: Instant) -> bool {
        let ask = match self.load {
            _ if all => {
                self.load = Load::Idle;
                return false;
            }
            Load::Idle => true,
            Load::Asked(_, s) | Load::Failed(s) if s != state_no => true,
            Load::Asked(at, s) => {
                if now.duration_since(at) >= CONFIRM {
                    self.load = Load::Failed(s);
                }
                false
            }
            Load::Failed(_) => false,
        };
        if ask {
            self.load = Load::Asked(now, state_no);
        }
        ask
    }

    /// The pin asked for is in the room's list (or it is late).
    fn sync_pin(&mut self, pins: &[Value], now: Instant) {
        let Some(w) = &self.pin else { return };
        let Some(ack) = w.ack else { return };
        if w.settled(pins) {
            self.pin = None;
        } else if now.duration_since(ack) >= CONFIRM {
            (self.pin, self.error) = (None, Some(tr(UNCONFIRMED).into()));
        }
    }

    fn pin_answered(&mut self, r: Result<Value, String>, now: Instant) {
        let Some(w) = &mut self.pin else { return };
        match r {
            Ok(_) => w.ack = Some(now),
            Err(e) => (self.pin, self.error) = (None, Some(e)),
        }
    }
}

const UNCONFIRMED: &str = "Ainda não recebi a confirmação. Confira antes de tentar de novo.";

/// The grid's columns and their width: `repeat(auto-fill, minmax(9.5rem, 1fr))`, 8 apart.
fn grid(w: f32) -> (usize, f32) {
    let n = (((w + 8.0) / 160.0).floor() as usize).max(1);
    (n, (w - 8.0 * (n - 1) as f32) / n as f32)
}

/// Draws `w` at `r` without moving what comes next in `ui` (`Ui::put` puts the cursor under the widget).
fn over(ui: &mut egui::Ui, r: Rect, w: impl egui::Widget) -> egui::Response {
    ui.new_child(egui::UiBuilder::new().max_rect(r)).put(r, w)
}

/// Inside a folder: "← voltar" and where you are. The button starts 8 to the left, so that its arrow, not its edge, is
/// near the pane's margin, as the web; it is painted there and nothing else moves (a negative space in the layout moved
/// the parent's left edge, and the tiles under it were cut).
fn folder_bar(ui: &mut egui::Ui, prefix: &str, p: &Palette) -> egui::Response {
    let b = Button::new(format!("← {}", tr("voltar"))).variant(Variant::Ghost).size(Size::Sm);
    let size = b.measure(ui);
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), size.y), Sense::hover());
    let at = Rect::from_min_size(row.min - vec2(8.0, 0.0), size);
    let mut over = ui.new_child(egui::UiBuilder::new().max_rect(at));
    over.set_clip_rect(ui.clip_rect().expand2(vec2(8.0, 0.0))); // its hover fill reaches over the margin
    let back = over.put(at, b);
    let i = Rect::from_center_size(pos2(at.right() + 6.0 + 8.0, row.center().y), Vec2::splat(16.0));
    icons::paint(ui.painter(), i, Icon::Folder, 16.0, p.muted_fg);
    let x = i.right() + 6.0;
    let g = cut(ui, prefix, ds::body(weight::MEDIUM), p.foreground, row.right() - x);
    ui.painter().galley(pos2(x, row.center().y - g.size().y / 2.0), g, p.foreground);
    back
}

/// `object-contain`: the whole picture in `r`, never cut.
fn contain(size: Vec2, r: Rect) -> Rect {
    let k = (r.width() / size.x).min(r.height() / size.y);
    Rect::from_center_size(r.center(), size * k)
}

/// One line of `s` cut with "…" at `w`.
fn cut(ui: &egui::Ui, s: &str, font: egui::FontId, color: Color32, w: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(s.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(w);
    ui.painter().layout_job(job)
}

/// The web's `SelectTrigger` (outline, sm): a field's corners, 32 high, 14/400, a chevron at the end.
fn select_trigger(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let c = ds::colors(ui.ctx());
    let g = ui.painter().layout_no_wrap(label.into(), ds::body(weight::REGULAR), c.foreground);
    let (r, resp) = ui.allocate_exact_size(vec2(12.0 + g.size().x + 6.0 + 14.0 + 12.0, 32.0), Sense::click());
    elevation::paint_outer(ui.painter(), r, radius::CONTROL, &elevation::edge(ds::is_dark(ui.ctx()), c));
    ui.painter().rect_filled(r, radius::CONTROL, if resp.hovered() { c.sidebar } else if ds::is_dark(ui.ctx()) { c.input } else { c.card });
    if resp.has_focus() && elevation::keyboard_focus(ui.ctx()) {
        elevation::focus_ring(ui.painter(), r, radius::CONTROL, c.ring);
    }
    ui.painter().galley(pos2(r.left() + 12.0, r.center().y - g.size().y / 2.0), g, c.foreground);
    icons::paint(ui.painter(), Rect::from_center_size(pos2(r.right() - 19.0, r.center().y), Vec2::splat(14.0)), Icon::ChevronDown, 14.0, c.muted_foreground);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn when(f: &Value) -> String {
    let t = f["ts"].as_f64().and_then(|ms| chrono::DateTime::from_timestamp_millis(ms as i64));
    t.map(|t| t.with_timezone(&chrono::Local).format(if english() { "%-m/%-d/%Y, %-I:%M:%S %p" } else { "%d/%m/%Y, %H:%M:%S" }).to_string()).unwrap_or_default()
}

impl App {
    /// The room's files as far as they are known: the room's own list; until it is whole, with the messages' files too.
    fn known_files(&self) -> Vec<Value> {
        let Some(room) = &self.room else { return vec![] };
        let Some(live) = &room.live else { return room_files(room) };
        let mut out = live.files.clone();
        if !live.files_all {
            for f in room_files(room) {
                if !out.iter().any(|o| o["id"] == f["id"]) {
                    out.push(f);
                }
            }
        }
        out
    }

    /// Asks for the whole list when the pane or the viewer needs it and the room only has the newest files.
    fn files_frame(&mut self, ctx: &egui::Context) {
        self.nav.files_pane.enter(self.room_id.as_deref().unwrap_or(""));
        let Some(live) = self.room.as_ref().and_then(|r| r.live.as_ref()) else { return };
        let (connected, all, state_no) = (live.connected, live.files_all, live.state_no);
        if connected && self.nav.files_pane.wants_list(all, state_no, Instant::now()) {
            self.room_cmd(json!({"t": "files.get"}));
        }
        if matches!(self.nav.files_pane.load, Load::Asked(..)) || self.nav.files_pane.pin.is_some() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }

    /// "Enviar": the picked files go to the open thread's composer (the web's `attach`).
    fn pick_for_room(&mut self, ctx: &egui::Context) {
        let Some(room) = self.room_id.clone() else { return };
        #[cfg(any(target_os = "macos", windows))]
        let picked = if self.probe.is_some() {
            // a scripted run opens no system dialog: DECO_PICK=<path> is what it picks
            std::env::var_os("DECO_PICK").map(std::path::PathBuf::from).into_iter().collect()
        } else {
            crate::os::pick_files()
        };
        #[cfg(not(any(target_os = "macos", windows)))]
        let picked: Vec<std::path::PathBuf> = vec![];
        for path in picked {
            self.comp.add_path(&self.nav.jobs, ctx, &room, &path);
        }
    }

    fn toggle_file_pin(&mut self, f: &Value) {
        let Some(room) = self.room_id.clone() else { return };
        if self.nav.files_pane.pin.is_some() {
            return;
        }
        let unpin = self.file_pin(f);
        let cmd = match &unpin {
            Some(id) => json!({"t": "pin.del", "id": id}),
            None => json!({"t": "pin.add", "kind": "file", "ref": f["id"]}),
        };
        if let Some(pr) = &self.probe {
            self.nav.swallowed = Some(cmd.to_string());
            if !crate::actions::probe_writes(&pr.name) {
                return;
            }
        }
        self.nav.files_pane.error = None;
        self.nav.files_pane.pin = Some(PinWait { file: str_of(f, "id").into(), unpin, ack: None });
        self.nav.jobs.write(Job::Write("file_pin"), jobs::origin(), move |pe| pe.command(&room, cmd).map(|_| Value::Null));
    }

    pub(crate) fn file_pin_answered(&mut self, r: Result<Value, String>) {
        self.nav.files_pane.pin_answered(r, Instant::now());
    }

    /// A tile's picture, asked for once, only for the tiles on screen (the web's `loading="lazy"`). The viewer's copy
    /// is used when it is there.
    fn thumb(&mut self, f: &Value) -> Option<egui::TextureHandle> {
        let id = str_of(f, "id").to_string();
        let key = format!("thumb/{id}");
        for k in [&id, &key] {
            if let Some(FileData::Image(t)) = self.nav.files.get(k) {
                return Some(t.clone());
            }
        }
        if !self.nav.files.contains_key(&key) && !id.is_empty() {
            let room = self.file_room(f)?;
            self.nav.files.insert(key.clone(), FileData::Loading);
            let landed = self.nav.landed.clone();
            self.nav.jobs.run(Job::File(key.clone()), move || {
                let bytes = crate::person::get_bytes(&jobs::origin(), &format!("/api/books/{room}/files/{}", crate::person::url_encode(&id)))?;
                let img = crate::emoji::decode_max(&bytes, THUMB).ok_or_else(|| anyhow::anyhow!("imagem ilegível"))?;
                landed.lock().map_err(|_| anyhow::anyhow!("lock"))?.insert(key, crate::panels::Landed::Image(img));
                Ok(json!({"landed": true}))
            });
        }
        None
    }

    pub(crate) fn files_pane(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let Some(room) = self.room.clone() else { return };
        self.files_frame(ui.ctx());
        self.nav.files_pane.sync_pin(&room.pins, Instant::now());
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let all = room.live.as_ref().map_or_else(|| room_files(&room), |l| l.files.clone());
        let total = room.live.as_ref().and_then(|l| l.files_n).unwrap_or(all.len());
        let head = pane_header(ui, tr("Arquivos"), Some(total), p);
        let (mut pick, mut go, mut open, mut pin) = (false, None, None, None);
        if !all.is_empty() && CAN_PICK {
            let b = Button::new(tr("Enviar")).leading(Icon::Upload).variant(Variant::Outline).size(Size::Sm);
            let size = b.measure(ui);
            let r = over(ui, Rect::from_min_size(pos2(head.right() - size.x - 1.0, head.top() + 1.0), size), b);
            self.hits.insert("files_send".into(), r.rect);
            pick = r.clicked();
        }
        if !all.is_empty() {
            let m = model(&all, &self.nav.files_pane.kind, &self.nav.files_pane.dir);
            if all.len() > 1 {
                ui.add_space(12.0);
                go = self.file_kinds(ui, &m);
            }
            if !m.dir.is_empty() {
                ui.add_space(12.0);
                let up = m.dir.rsplit_once('/').map_or("", |(d, _)| d);
                let back = folder_bar(ui, &m.prefix, p);
                self.hits.insert("file_back".into(), back.rect);
                if back.clicked() {
                    go = Some((m.kind, up.to_string()));
                }
            }
            if !m.folders.is_empty() {
                ui.add_space(12.0);
                go = self.file_folders(ui, &m, p).or(go);
            }
            if !m.list.is_empty() {
                ui.add_space(12.0);
                (open, pin) = self.file_grid(ui, &m, &room, p);
            } else if m.folders.is_empty() {
                ui.add_space(12.0);
                ui.label(RichText::new(tr("Nada aqui.")).font(ds::body(weight::REGULAR)).color(p.foreground));
            }
        }
        let (loading, failed) = (matches!(self.nav.files_pane.load, Load::Asked(..)), matches!(self.nav.files_pane.load, Load::Failed(_)));
        if all.is_empty() && !loading && !failed {
            let ask = tr("Sobe nesta sala capturas de tela do que você já fez.");
            ui.add_space(12.0);
            let got = crate::pane::empty(
                ui,
                Icon::Paperclip,
                tr("Nenhum arquivo ainda"),
                tr("Tudo que for compartilhado nesta sala fica aqui: imagens, PDFs, áudios, HTML. Você também pode colar ou arrastar no chat."),
                CAN_PICK.then(|| (Icon::Upload, tr("Enviar arquivo"))),
                Some(ask),
            );
            if let Some(r) = got.at {
                self.hits.insert("files_send".into(), r);
            }
            pick |= got.action;
            if got.ask {
                self.ask_claude(ui.ctx(), ask);
            }
        }
        let alert = |ui: &mut egui::Ui, s: &str| {
            ui.add_space(12.0);
            ui.label(RichText::new(s).font(ds::body(weight::REGULAR)).color(ds::colors(ui.ctx()).destructive));
        };
        if loading {
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0).color(p.muted_fg));
                ui.add_space(8.0);
                ui.label(RichText::new(tr("Carregando…")).font(ds::body(weight::REGULAR)).color(p.muted_fg));
            });
        }
        if failed {
            alert(ui, tr(UNCONFIRMED));
            ui.add_space(12.0);
            if ui.add(Button::new(tr("Tentar novamente")).variant(Variant::Outline)).clicked() {
                self.nav.files_pane.load = Load::Idle;
            }
        }
        if let Some(e) = self.nav.files_pane.error.clone() {
            alert(ui, &e);
        }
        ui.add_space(12.0);
        if pick {
            self.pick_for_room(ui.ctx());
        }
        if let Some((kind, dir)) = go {
            (self.nav.files_pane.kind, self.nav.files_pane.dir) = (kind.to_string(), dir);
        }
        if let Some(f) = open {
            self.open_viewer(&f); // the web's openFile: the large viewer, for every kind
        }
        if let Some(f) = pin {
            self.toggle_file_pin(&f);
        }
    }

    /// The kinds there are files of, as pills on one line that scrolls sideways; the one shown is filled.
    fn file_kinds(&mut self, ui: &mut egui::Ui, m: &Model) -> Option<(&'static str, String)> {
        let c = ds::colors(ui.ctx());
        let mut go = None;
        let font = ds::font(text::XS.size, weight::MEDIUM);
        let area = egui::ScrollArea::horizontal().id_salt("file_kinds").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).auto_shrink([false, true]);
        // edge to edge (the web's -mx-3 px-3): a cut pill says there is more
        let line = Rect::from_min_size(pos2(ui.max_rect().left() - 12.0, ui.cursor().top()), vec2(ui.available_width() + 24.0, 28.0));
        let mut sui = ui.new_child(egui::UiBuilder::new().id_salt("file_kinds").max_rect(line));
        sui.set_clip_rect(line.intersect(ui.clip_rect().expand2(vec2(12.0, 0.0))));
        area.content_margin(Margin::symmetric(12, 0)).show(&mut sui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (key, label) in KINDS {
                    let Some(n) = m.counts.get(key).filter(|n| **n > 0) else { continue };
                    let on = m.kind == key;
                    let fg = if on { c.background } else { c.foreground };
                    let a = ui.painter().layout_no_wrap(kind_label(key, label).into(), font.clone(), fg);
                    let b = ui.painter().layout_no_wrap(n.to_string(), font.clone(), if on { fg.gamma_multiply(0.7) } else { c.muted_foreground });
                    let (r, resp) = ui.allocate_exact_size(vec2(12.0 + a.size().x + 6.0 + b.size().x + 12.0, 28.0), Sense::click());
                    let fill = if on { c.foreground } else if resp.hovered() { c.accent } else { c.background };
                    ui.painter().rect(r, 14.0, fill, Stroke::new(1.0, if on { c.foreground } else { c.border }), egui::StrokeKind::Inside);
                    let x = r.left() + 12.0 + a.size().x + 6.0;
                    let y = r.center().y;
                    ui.painter().galley(pos2(r.left() + 12.0, y - a.size().y / 2.0), a, fg);
                    ui.painter().galley(pos2(x, y - b.size().y / 2.0), b, fg);
                    self.hits.insert(format!("file_kind_{key}"), r);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        go = Some((key, m.dir.clone()));
                    }
                }
            });
        });
        ui.allocate_space(vec2(ui.available_width(), 28.0));
        go
    }

    fn file_folders(&mut self, ui: &mut egui::Ui, m: &Model, p: &Palette) -> Option<(&'static str, String)> {
        let mut go = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(6.0);
            let max = ui.max_rect().width();
            for (name, n) in &m.folders {
                let count = ui.painter().layout_no_wrap(n.to_string(), ds::meta(), p.muted_fg);
                let fixed = 12.0 + 16.0 + 8.0 + 8.0 + count.size().x + 12.0;
                let g = cut(ui, name, ds::body(weight::MEDIUM), p.foreground, max - fixed);
                let (r, resp) = ui.allocate_exact_size(vec2(fixed + g.size().x, 36.0), Sense::click());
                ui.painter().rect(r, radius::LG, if resp.hovered() { p.accent } else { p.background }, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                let y = r.center().y;
                icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 20.0, y), Vec2::splat(16.0)), Icon::Folder, 16.0, p.muted_fg);
                ui.painter().galley(pos2(r.left() + 36.0, y - g.size().y / 2.0), g, p.foreground);
                ui.painter().galley(pos2(r.right() - 12.0 - count.size().x, y - count.size().y / 2.0), count, p.muted_fg);
                self.hits.insert(format!("file_dir_{name}"), r);
                let tip = if *n == 1 { tr("1 arquivo").to_string() } else { trf("{n} arquivos", &[("n", &n.to_string())]) };
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tip).clicked() {
                    go = Some((m.kind, format!("{}{name}", m.prefix)));
                }
            }
        });
        go
    }

    /// The tiles; (the file to open, the file to pin or unpin).
    fn file_grid(&mut self, ui: &mut egui::Ui, m: &Model, room: &crate::api::Room, p: &Palette) -> (Option<Value>, Option<Value>) {
        let (mut open, mut pin) = (None, None);
        let (cols, w) = grid(ui.available_width());
        let shot = w * 0.75;
        let h = shot + 8.0 + 20.0 + 2.0 + 16.0 + 8.0;
        let name_of = |e: &str| room.live.as_ref().map_or_else(|| e.split('@').next().unwrap_or(e).to_string(), |l| l.name(e));
        for (i, line) in m.list.chunks(cols).enumerate() {
            if i > 0 {
                ui.add_space(8.0);
            }
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
            if !ui.is_rect_visible(row) {
                continue; // a long list draws (and reads the pictures of) only what is on screen
            }
            for (j, f) in line.iter().copied().enumerate() {
                let r = Rect::from_min_size(pos2(row.left() + j as f32 * (w + 8.0), row.top()), vec2(w, h));
                let id = str_of(f, "id").to_string();
                let resp = ui.interact(r, egui::Id::new(("file_tile", &id)), Sense::click());
                let hovered = ui.rect_contains_pointer(r);
                let edge = if hovered { p.foreground.gamma_multiply(0.25) } else { p.border };
                ui.painter().rect_filled(r, radius::LG, p.card);
                let top = Rect::from_min_size(r.min, vec2(w, shot));
                let corner = radius::LG as u8;
                ui.painter().rect_filled(top, CornerRadius { nw: corner, ne: corner, sw: 0, se: 0 }, p.muted);
                ui.painter().hline(top.x_range(), top.bottom() - 0.5, Stroke::new(1.0, p.border));
                let picture = if files::is_image(f) { self.thumb(f) } else { None };
                if let Some(t) = picture {
                    ui.painter().image(t.id(), contain(t.size_vec2(), top.shrink(8.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                } else {
                    let ext: String = str_of(f, "name").rsplit('.').next().unwrap_or("").chars().take(4).collect::<String>().to_uppercase();
                    icons::paint(ui.painter(), Rect::from_center_size(top.center() - vec2(0.0, 11.0), Vec2::splat(24.0)), Icon::Doc, 24.0, p.muted_fg);
                    ui.painter().text(top.center() + vec2(0.0, 16.0), Align2::CENTER_CENTER, ext, ds::font(11.0, weight::SEMIBOLD), p.muted_fg);
                }
                ui.painter().rect_stroke(r, radius::LG, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
                let name = str_of(f, "name");
                let g = cut(ui, &name[m.prefix.len().min(name.len())..], ds::body(weight::MEDIUM), p.foreground, w - 20.0);
                ui.painter().galley(pos2(r.left() + 10.0, top.bottom() + 8.0 + (20.0 - g.size().y) / 2.0), g, p.foreground);
                let last = match m.versions.get(name) {
                    Some(n) if *n > 1 => trf("{n} versões", &[("n", &n.to_string())]),
                    _ => f["size"].as_f64().map(files::kb).unwrap_or_default(),
                };
                let ts = f["ts"].as_f64().map(|t| ago(t as i64)).unwrap_or_default();
                let meta = [name_of(str_of(f, "author")), ts, last].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
                let g = cut(ui, &meta, ds::font(11.0, weight::REGULAR), p.muted_fg, w - 20.0);
                ui.painter().galley(pos2(r.left() + 10.0, top.bottom() + 30.0 + (16.0 - g.size().y) / 2.0), g, p.muted_fg);
                if resp.has_focus() && elevation::keyboard_focus(ui.ctx()) {
                    elevation::focus_ring(ui.painter(), r, radius::LG, ds::colors(ui.ctx()).ring);
                }
                self.hits.entry("file_tile".into()).or_insert(r);
                self.hits.insert(format!("file_tile_{id}"), r);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    open = Some(f.clone());
                }
                if self.tile_pin(ui, f, r, hovered, p) {
                    pin = Some(f.clone());
                }
            }
        }
        (open, pin)
    }

    /// The pin over a tile: while the pointer is on the tile, or always when pinned; a spinner until the room has it.
    fn tile_pin(&mut self, ui: &mut egui::Ui, f: &Value, tile: Rect, hovered: bool, p: &Palette) -> bool {
        let pinned = self.file_pin(f).is_some();
        let waiting = self.nav.files_pane.pin.as_ref().map(|w| w.file == str_of(f, "id"));
        if !(pinned || hovered || waiting == Some(true)) {
            return false;
        }
        let r = Rect::from_min_size(pos2(tile.right() - 30.0, tile.top() + 6.0), Vec2::splat(24.0));
        ui.painter().circle_filled(r.center(), 12.0, p.background.gamma_multiply(0.9));
        if waiting == Some(true) {
            over(ui, r.shrink(6.0), egui::Spinner::new().size(12.0).color(p.muted_fg));
            return false;
        }
        let tip = if pinned { tr("Desafixar") } else { tr("Fixar na lateral") };
        let b = Button::icon(Icon::Pin, tip).size(Size::IconXs).color(if pinned { p.foreground } else { p.muted_fg }).enabled(waiting.is_none());
        let resp = over(ui, r, b);
        self.hits.insert(format!("file_pin_{}", str_of(f, "id")), r);
        resp.clicked()
    }

    /// The viewer's versions (web VersionPicker): "v2 · date ⌄" when the name has more than one upload. The one picked.
    pub(crate) fn version_picker(&mut self, ui: &mut egui::Ui, f: &Value) -> Option<Value> {
        self.files_frame(ui.ctx()); // the versions are in the whole list
        let list = versions_of(&self.known_files(), f);
        if list.len() < 2 {
            return None;
        }
        let label = |i: usize| format!("v{} · {}", list.len() - i, when(&list[i]));
        let at = list.iter().position(|x| x["id"] == f["id"]).unwrap_or(0);
        let b = select_trigger(ui, &label(at)).ds_tooltip(tr("Versão do arquivo"));
        self.hits.insert("file_version".into(), b.rect);
        let mut picked = None;
        Dropdown::new(&b).align(crate::ds::float::Align::End).show(|menu| {
            for (i, x) in list.iter().enumerate() {
                let row = menu.item(Item::new(label(i)).current(i == at));
                self.hits.insert(format!("file_version_{}", list.len() - i), row.rect);
                if row.clicked() && i != at {
                    picked = Some(x.clone());
                }
            }
        });
        picked
    }

    /// The line over an open file while its versions are on their way, or did not come (web FileViewer `indexPending`,
    /// `indexError`).
    pub(crate) fn version_history(&mut self, ui: &mut egui::Ui) {
        match self.nav.files_pane.load {
            Load::Asked(..) => {
                ui.label(RichText::new(tr("Carregando histórico de versões…")).font(ds::body(weight::REGULAR)).color(ds::colors(ui.ctx()).muted_foreground));
                ui.add_space(16.0);
            }
            Load::Failed(_) => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("O histórico de versões não foi confirmado.")).font(ds::body(weight::REGULAR)).color(ds::colors(ui.ctx()).destructive));
                    if ui.add(Button::new(tr("Tentar carregar o histórico")).variant(Variant::Outline)).clicked() {
                        self.nav.files_pane.load = Load::Idle;
                    }
                });
                ui.add_space(16.0);
            }
            Load::Idle => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: &str, name: &str, ty: &str, ts: i64) -> Value {
        json!({"id": id, "name": name, "type": ty, "size": 1200, "author": "ana@x.test", "ts": ts})
    }

    fn room() -> Vec<Value> {
        vec![
            file("a", "capa.png", "image/png", 10),
            file("b", "reminders/resumo.md", "text/markdown", 40),
            file("c", "reminders/resumo.md", "text/markdown", 20),
            file("d", "reminders/velhos/a.md", "text/markdown", 5),
            file("e", "apps/painel.html", "text/html", 30),
            file("f", "notas.txt", "text/plain", 50),
        ]
    }

    fn ids(v: &[&Value]) -> Vec<String> {
        v.iter().map(|f| f["id"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn kinds_are_the_webs() {
        for (name, ty, want) in [
            ("a.avif", "image/avif", "img"),
            ("a.m4a", "audio/x-m4a", "audio"),
            ("a.html", "text/html", "html"),
            ("a.pdf", "application/pdf", "pdf"),
            ("NOTAS.MD", "application/octet-stream", "md"),
            ("a", "text/markdown", "md"),
            ("a.csv", "text/csv", "txt"),
            ("a.zip", "application/zip", "other"),
        ] {
            assert_eq!(kind_key(&file("x", name, ty, 1)), want, "{name}");
        }
    }

    #[test]
    fn the_root_has_its_files_newest_first_and_its_folders() {
        let all = room();
        let m = model(&all, "all", "");
        assert_eq!(ids(&m.list), ["f", "a"]);
        assert_eq!(m.folders, [("apps".to_string(), 1), ("reminders".to_string(), 3)]);
        assert_eq!((m.counts["all"], m.counts["md"], m.counts["img"], m.counts.get("pdf")), (6, 3, 1, None));
        assert!(m.versions.is_empty(), "at the root each upload is its own tile, as the web");
    }

    #[test]
    fn a_folder_shows_each_name_once_with_its_versions() {
        let all = room();
        let m = model(&all, "all", "reminders");
        assert_eq!(ids(&m.list), ["b"], "the newest upload of the name");
        assert_eq!(m.versions["reminders/resumo.md"], 2);
        assert_eq!((m.prefix.as_str(), m.folders.as_slice()), ("reminders/", [("velhos".to_string(), 1)].as_slice()));
    }

    #[test]
    fn a_kind_or_folder_with_nothing_left_falls_back() {
        let all = room();
        assert_eq!(model(&all, "pdf", "").kind, "all");
        assert_eq!(model(&all, "img", "reminders").dir, "", "no image in that folder");
        assert_eq!(model(&all, "all", "remin").dir, "", "a name's start is not its folder");
        let m = model(&all, "md", "");
        assert_eq!((m.kind, m.list.len(), m.folders.len()), ("md", 0, 1));
    }

    #[test]
    fn versions_are_the_uploads_of_one_name() {
        let all = room();
        let v = |f: &Value| versions_of(&all, f).iter().map(|x| x["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(v(&all[2]), ["b", "c"]);
        assert_eq!(v(&all[0]), ["a"]);
        assert_eq!(v(&file("z", "reminders/resumo.md", "text/markdown", 1)), ["b", "c", "z"], "the open one is always there");
    }

    #[test]
    fn the_whole_list_is_asked_once_per_room_state() {
        let t = Instant::now();
        let mut s = FilesPane::default();
        assert!(s.wants_list(false, 1, t));
        assert!(!s.wants_list(false, 1, t + Duration::from_secs(1)), "on its way");
        assert!(!s.wants_list(true, 1, t + Duration::from_secs(2)));
        assert_eq!(s.load, Load::Idle, "it came");
        // a reconnect: the new state has the newest 12 again
        assert!(s.wants_list(false, 2, t + Duration::from_secs(3)));
        assert!(!s.wants_list(false, 2, t + Duration::from_secs(13)));
        assert_eq!(s.load, Load::Failed(2), "not confirmed in 10 s");
        assert!(!s.wants_list(false, 2, t + Duration::from_secs(20)), "asked again only by Tentar novamente");
        assert!(s.wants_list(false, 3, t + Duration::from_secs(21)), "or by a new state");
    }

    #[test]
    fn a_pin_waits_for_the_rooms_own_list() {
        let t = Instant::now();
        let wait = |unpin: Option<&str>| PinWait { file: "a".into(), unpin: unpin.map(String::from), ack: None };
        let pins = [json!({"id": "p1", "kind": "file", "ref": "a"})];
        let mut s = FilesPane { pin: Some(wait(None)), ..Default::default() };
        s.sync_pin(&pins, t);
        assert!(s.pin.is_some(), "not answered yet");
        s.pin_answered(Ok(Value::Null), t);
        s.sync_pin(&[], t + Duration::from_secs(1));
        assert!(s.pin.is_some() && s.error.is_none());
        s.sync_pin(&pins, t + Duration::from_secs(2));
        assert!(s.pin.is_none() && s.error.is_none());
        // removing: gone when the room's list no longer has it; late = "não recebi a confirmação"
        s.pin = Some(wait(Some("p1")));
        s.pin_answered(Ok(Value::Null), t);
        s.sync_pin(&pins, t + CONFIRM);
        assert!(s.pin.is_none() && s.error.is_some());
        // refused: the room's words
        s.pin = Some(wait(None));
        s.pin_answered(Err("forbidden".into()), t);
        assert_eq!((s.pin.is_none(), s.error.as_deref()), (true, Some("forbidden")));
    }

    #[test]
    fn another_room_starts_over() {
        let mut s = FilesPane { room: "r1".into(), kind: "img".into(), dir: "apps".into(), error: Some("x".into()), ..Default::default() };
        s.enter("r1");
        assert_eq!(s.kind, "img");
        s.enter("r2");
        assert_eq!((s.kind.as_str(), s.dir.as_str(), s.error.is_none()), ("", "", true));
    }

    /// A pin over a tile (or "Enviar" over the header) must not move the rows under it.
    #[test]
    fn a_button_over_a_tile_moves_nothing() {
        let ctx = egui::Context::default();
        let mut at = (0.0, 0.0);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(200.0, 160.0), Sense::hover());
            let before = ui.cursor().top();
            over(ui, Rect::from_min_size(r.min, Vec2::splat(24.0)), egui::Label::new("x"));
            at = (before, ui.cursor().top());
        });
        out.textures_delta.clear();
        assert_eq!(at.0, at.1);
    }

    /// The folders' row, the tiles and "Nada aqui." start where they do with no folder open, and are as wide.
    #[test]
    fn an_open_folder_moves_nothing_to_the_left() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut seen = vec![];
        for open in [false, true] {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO; // as files_pane
                let mut back = None;
                if open {
                    back = Some(folder_bar(ui, "reminders/", &crate::theme::LIGHT).rect.left());
                }
                let folders = ui.horizontal_wrapped(|ui| ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover()).0).inner;
                let (tiles, _) = ui.allocate_exact_size(vec2(ui.available_width(), 160.0), Sense::hover());
                let empty = ui.label("Nada aqui.").rect;
                seen.push((folders.left(), tiles.left(), tiles.width(), empty.left(), back.map(|b| b - tiles.left())));
            });
            out.textures_delta.clear();
        }
        let (root, inside) = (seen[0], seen[seen.len() - 1]);
        assert_eq!((root.0, root.1, root.2, root.3), (inside.0, inside.1, inside.2, inside.3));
        assert_eq!(inside.4, Some(-8.0), "the arrow stays where the web has it");
    }

    #[test]
    fn the_grid_and_the_picture_fit_as_css() {
        assert_eq!(grid(356.0), (2, 174.0));
        assert_eq!(grid(120.0), (1, 120.0));
        assert_eq!(grid(480.0).0, 3);
        // a wide picture keeps its sides: never cut to the tile
        let r = contain(vec2(400.0, 100.0), Rect::from_min_size(pos2(0.0, 0.0), vec2(160.0, 120.0)));
        assert_eq!((r.width(), r.height()), (160.0, 40.0));
    }
}
