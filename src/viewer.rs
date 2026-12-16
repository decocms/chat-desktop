//! The file viewer, as the web's (web/features/file-viewer): the panel beside the chat (SideFilePanel), the large
//! viewer over the window (FileViewer's dialog: a card's ⤢, a PDF's or a CSV's body) and the dark image stage
//! (a modal over the dimmed room, zoom, ← → through the thread's images). What each kind shows (fileview.rs `ViewerKind`): Markdown
//! formatted or its source, text in mono, a CSV as a table, an HTML page or a PDF in a sandboxed webview
//! (apps.rs `open_file`: no app access), an image, the audio's player, anything else a "Baixar / abrir arquivo".

use crate::apps;
use crate::ds::button::{Button, Size, Variant};
use crate::ds::dialog::{self, Dialog};
use crate::ds::motion::{self, DIALOG_SECS, EASE, EASE_DIALOG, FLOAT_SECS, Leave};
use crate::ds::tooltip::Side as TipSide;
use crate::ds;
use crate::fileview::{self, ViewerKind, Zoom};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::md::semibold;
use crate::panels::FileData;
use crate::theme::Palette;
use crate::App;
use crate::ds::tooltip::DsTooltip;
use egui::{Align2, Area, Color32, FontId, Id, LayerId, Order, Rect, RichText, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The image stage (web `call-*` tokens: a dark surface in both themes).
const STAGE: Color32 = Color32::from_rgb(0x13, 0x14, 0x16);
const STAGE_FG: Color32 = Color32::from_rgb(0xf5, 0xf5, 0xf5);
const STAGE_MUTED: Color32 = Color32::from_rgb(0xab, 0xae, 0xb4);
const STAGE_BUTTON: Color32 = Color32::from_rgb(0x2a, 0x2b, 0x2f);
const STAGE_HOVER: Color32 = Color32::from_rgb(0x39, 0x3a, 0x3f);

/// The image stage's share of the window (a modal over the dimmed room, clear of the window's controls).
const STAGE_SHARE: f32 = 0.88;

/// The large viewer's egui id (its card's layer and its overlay's, which its webview sits in).
const DIALOG_ID: &str = "file_viewer";

/// Where the panel's (0) and the dialog's (1) webview go.
pub const SIDE: usize = 0;
pub const BIG: usize = 1;

/// A file page or PDF on screen: its webview, where it is, the snapshot for DECO_SCREENSHOT, and Esc from inside it.
pub struct FileWeb {
    pub id: String,
    pub view: Option<apps::WebView>,
    pub rect: Rect,
    pub shown: bool,
    pub snap: Option<Arc<Mutex<Option<Vec<u8>>>>>,
    pub since: Instant,
    /// Esc from inside the page: one slot (a page posting it in a loop fills nothing, wakes nothing more).
    esc: Receiver<String>,
}

/// Asked while drawing, placed by `place_file_webs` once the frame has its layers (main.rs, with the window).
pub struct WebWant {
    pub id: String,
    pub mime: String,
    pub rect: Rect,
    pub own: Vec<LayerId>,
}

/// The viewer's state (panels.rs Nav holds it).
#[derive(Default)]
pub struct Viewer {
    /// The large viewer or the image stage, with the file's meta.
    pub big: Option<Value>,
    /// Markdown as its source (web sourceMode: the last choice, for the session).
    pub code: bool,
    /// The CSV's page, for that file id (fileview `csv_page`).
    pub csv_page: Option<(String, usize)>,
    /// The image stage's zoom, for that file id.
    zoom: Option<(String, Zoom)>,
    pub wants: [Option<WebWant>; 2],
    pub webs: [Option<FileWeb>; 2],
}

impl Viewer {
    /// Off the window: a screen that isn't the room (the login, the gallery) draws no file, and a webview left there
    /// would float over it and take its clicks.
    pub fn drop_webs(&mut self) {
        self.wants = Default::default();
        self.webs = Default::default();
    }
}

/// What Esc closes when something is expanded over the room, the one on top first: the large viewer or the image
/// stage, then a file (or an app) taking the room, then the doc's ⤢. None: nothing expanded, or something over it
/// owns Esc (a menu, a popover, a dialog, the palette, the composer's suggestions, a message's edit box).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscClose {
    Big,
    Full,
    Doc,
}

pub fn esc_closes(big: bool, full: bool, doc_expanded: bool, over: bool) -> Option<EscClose> {
    if over {
        None
    } else if big {
        Some(EscClose::Big)
    } else if full {
        Some(EscClose::Full)
    } else if doc_expanded {
        Some(EscClose::Doc)
    } else {
        None
    }
}

/// The file beside the chat follows a new upload of its name, as the web's does (file-viewer/side.ts `follow`): an
/// agent that edits an HTML page uploads it again under the same name, with a new id. `seen` is (the open file's id,
/// the newest id of its name in `files` when it was first checked). A newer file of that name after that is the new
/// version: it is returned and becomes the open one. An older version opened on purpose stays until the next upload.
pub fn follow_upload(seen: &mut Option<(String, String)>, open: &Value, files: &[Value]) -> Option<Value> {
    let (id, name) = (open["id"].as_str()?, open["name"].as_str()?);
    let newest = files.iter().find(|f| f["name"].as_str() == Some(name))?;
    let newest_id = newest["id"].as_str()?;
    match seen {
        Some((o, n)) if o == id => {
            let newer = newest["ts"].as_f64().unwrap_or(f64::MAX) >= open["ts"].as_f64().unwrap_or(0.0);
            if n == newest_id || !newer {
                return None;
            }
            *seen = Some((newest_id.into(), newest_id.into()));
            Some(newest.clone())
        }
        _ => {
            *seen = Some((id.into(), newest_id.into()));
            None
        }
    }
}

impl App {
    /// Esc with a file expanded closes it, at the top of the frame and once: the key is consumed there, so the
    /// composer below never sees it (its reply bar would go, its suggestions close), nor anything else this frame.
    pub(crate) fn esc_expanded(&mut self, ctx: &egui::Context) {
        let full = self.nav.full
            && self.show_doc
            && !self.nav.home
            && (matches!(self.nav.side, Some(crate::panels::Side::File(_))) || (self.nav.side.is_none() && self.app.is_some()));
        let doc_expanded = self.doc.expanded && self.show_doc && !self.nav.home && self.nav.side.is_none();
        let big = self.nav.viewer.big.is_some();
        if !(big || full || doc_expanded) {
            return;
        }
        // what sits over the expanded file and takes Esc itself (the large viewer is a modal: only a modal that
        // isn't it counts, and with it open nothing under it does)
        let over = self.nav.dialog.is_some()
            || self.acts.confirm.is_some()
            || self.acts.history.is_some()
            || self.nav.search.open
            || !self.switcher.items.is_empty()
            || ds::float::any_open(ctx)
            || egui::Popup::is_any_open(ctx)
            || (!big && (self.comp.picks_open || self.comp.picker.is_some() || self.editing_any() || ctx.memory(|m| m.top_modal_layer()).is_some()));
        let Some(what) = esc_closes(big, full, doc_expanded, over) else { return };
        if !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            return;
        }
        match what {
            EscClose::Big => {
                self.nav.viewer.big = None;
                self.nav.viewer.zoom = None;
            }
            EscClose::Full => self.nav.full = false,
            EscClose::Doc => self.doc.expanded = false,
        }
    }

    /// The web's openFile: the large viewer (an image: its dark stage).
    pub(crate) fn open_viewer(&mut self, f: &Value) {
        self.nav.viewer.big = Some(f.clone());
    }

    fn file_url(&self, f: &Value) -> Option<String> {
        let room = self.file_room(f)?;
        Some(format!("{}/api/books/{room}/files/{}", crate::jobs::origin(), crate::person::url_encode(f["id"].as_str().unwrap_or(""))))
    }

    /// "Abrir em outra aba": the file's own URL in the browser.
    pub(crate) fn open_in_browser(&mut self, f: &Value) {
        let Some(url) = self.file_url(f) else { return };
        if self.probe.is_some() {
            self.nav.swallowed = Some(format!("browser {}", f["name"].as_str().unwrap_or("")));
            return;
        }
        let _ = crate::open_url(&url);
    }

    /// web SideFilePanel: a 48 px bar (the name; Markdown's "Renderizado | Código"; Abrir em outra aba, Baixar,
    /// Expandir / Sair da tela cheia, a rule, Fechar) over the file, 16 in. Esc leaves the expanded pane.
    pub(crate) fn file_side(&mut self, ui: &mut egui::Ui, f: &Value, p: &Palette) {
        let full = ui.max_rect();
        self.hits.insert("file_viewer".into(), full);
        let kind = fileview::kind_of(f);
        let bar = Rect::from_min_size(full.min, vec2(full.width(), 48.0));
        ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.border));
        let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(0.0, 8.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
        bui.add_space(8.0);
        bui.spacing_mut().item_spacing.x = 2.0;
        let tool = |ui: &mut egui::Ui, icon: Icon, tip: &str| ui.add(Button::icon(icon, tip).size(Size::Icon).color(p.muted_fg).hover(p.accent, p.foreground).tooltip_side(TipSide::Bottom, 4.0));
        let close = tool(&mut bui, Icon::X, tr("Fechar"));
        self.hits.insert("viewer_close".into(), close.rect);
        let (rule, _) = bui.allocate_exact_size(vec2(9.0, 20.0), Sense::hover());
        bui.painter().vline(rule.center().x, rule.y_range(), Stroke::new(1.0, p.border));
        let (icon, tip) = if self.nav.full { (Icon::Shrink, tr("Sair da tela cheia")) } else { (Icon::Expand, tr("Expandir")) };
        let expand = tool(&mut bui, icon, tip);
        self.hits.insert("viewer_full".into(), expand.rect);
        let save = tool(&mut bui, Icon::Download, tr("Baixar"));
        self.hits.insert("viewer_download".into(), save.rect);
        let out = tool(&mut bui, Icon::LinkExternal, tr("Abrir em outra aba"));
        self.hits.insert("viewer_browser".into(), out.rect);
        if kind == ViewerKind::Markdown {
            self.source_toggle(&mut bui, p);
        }
        // the name gets what is left, truncated
        let name = f["name"].as_str().unwrap_or("");
        let left = bar.left() + 16.0;
        let right = bui.cursor().right() - 8.0;
        let mut job = egui::text::LayoutJob::simple_singleline(name.into(), semibold(14.0), p.foreground);
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - left).max(24.0));
        let g = ui.fonts_mut(|fo| fo.layout_job(job));
        ui.painter().galley(pos2(left, bar.center().y - g.size().y / 2.0), g, p.foreground);
        if close.clicked() {
            self.nav.side = None;
            self.nav.full = false;
            return;
        }
        if expand.clicked() {
            self.nav.full = !self.nav.full;
        }
        if save.clicked() {
            self.save_file(f);
        }
        if out.clicked() {
            self.open_in_browser(f);
        }
        self.nav.was_full |= self.nav.full;
        // Esc gives the chat back: App::esc_expanded, at the frame's top
        // a page or a PDF fills the pane edge to edge (under the bar's hairline); the rest reads 16 in
        let under = Rect::from_min_max(pos2(full.left(), bar.bottom()), full.max);
        let body = if matches!(kind, ViewerKind::Html | ViewerKind::Pdf) { under } else { under.shrink(16.0) };
        let mut b = ui.new_child(egui::UiBuilder::new().id_salt(("file_side", f["id"].as_str())).max_rect(body));
        b.set_clip_rect(under);
        self.file_body(&mut b, f, SIDE, vec![], p);
    }

    /// web SourceToggle: "Renderizado | Código", a segmented pair in the title bar.
    fn source_toggle(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let c = ds::colors(ui.ctx());
        let font = FontId::proportional(12.0); // the web's text-xs toggle
        let items = [(tr("Código"), true), (tr("Renderizado"), false)]; // right to left
        let ws: Vec<f32> = items.iter().map(|(t, _)| ui.fonts_mut(|fo| fo.layout_no_wrap((*t).into(), font.clone(), p.foreground).size().x) + 16.0).collect();
        let (r, _) = ui.allocate_exact_size(vec2(ws.iter().sum::<f32>() + 6.0, 30.0), Sense::hover());
        ui.painter().rect_filled(r, r.height() / 2.0, c.muted);
        let mut x = r.right() - 3.0;
        for ((t, code), w) in items.iter().zip(&ws) {
            let item = Rect::from_min_max(pos2(x - w, r.top() + 3.0), pos2(x, r.bottom() - 3.0));
            x -= w;
            let resp = ui.interact(item, Id::new(("source_toggle", *code)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let on = self.nav.viewer.code == *code;
            if on {
                ui.painter().rect_filled(item, item.height() / 2.0, c.background);
            }
            let fg = if on || resp.hovered() { p.foreground } else { p.muted_fg };
            ui.painter().text(item.center(), Align2::CENTER_CENTER, *t, font.clone(), fg);
            self.hits.insert(format!("source_{}", if *code { "code" } else { "rendered" }), item);
            if resp.clicked() {
                self.nav.viewer.code = *code;
            }
        }
    }

    /// What the file shows, by kind (web FileViewer `preview`).
    fn file_body(&mut self, ui: &mut egui::Ui, f: &Value, slot: usize, own: Vec<LayerId>, p: &Palette) {
        let kind = fileview::kind_of(f);
        let id = f["id"].as_str().unwrap_or("").to_string();
        let loading = |ui: &mut egui::Ui| ui.label(RichText::new(tr("Carregando arquivo…")).size(14.0).color(p.muted_fg));
        match kind {
            ViewerKind::Audio => {
                ui.vertical_centered(|ui| self.audio_player(ui, f, p));
                return;
            }
            ViewerKind::Download => {
                // web: "Baixar / abrir arquivo"; here a document or media opens in the system's app, anything else
                // (a script, an app) is only saved
                if ui.add(Button::new(tr("Baixar / abrir arquivo"))).clicked() {
                    self.open_file(f);
                }
                return;
            }
            _ => {}
        }
        self.want_file(f);
        let data = match self.nav.files.get(&id) {
            None | Some(FileData::Loading) => {
                loading(ui);
                return;
            }
            Some(FileData::Failed(e)) => {
                let e = e.clone();
                ui.label(RichText::new(trf("Esta prévia não está disponível. ({e})", &[("e", &e)])).size(14.0).color(ds::colors(ui.ctx()).destructive));
                ui.add_space(8.0);
                if ui.add(Button::new(tr("Tentar de novo")).variant(Variant::Outline)).clicked() {
                    self.nav.files.remove(&id);
                }
                return;
            }
            Some(d) => d,
        };
        match (kind, data) {
            (ViewerKind::Html | ViewerKind::Pdf, FileData::Raw(_)) => {
                if cfg!(target_os = "linux") {
                    ui.label(RichText::new(tr("Esta prévia não está disponível.")).size(14.0).color(p.muted_fg));
                    if ui.add(Button::new(tr("Abrir em outra aba"))).clicked() {
                        self.open_in_browser(f);
                    }
                    return;
                }
                // the page fills the pane beside the chat; in the dialog, the rest of it (the web's h-[70dvh] there
                // leaves the dialog's lower part empty: here it takes it)
                let rect = ui.available_rect_before_wrap();
                ui.painter().rect_filled(rect, 0.0, ds::colors(ui.ctx()).background);
                ui.allocate_rect(rect, Sense::hover());
                self.hits.insert(format!("file_web_{slot}"), rect);
                let mime = if kind == ViewerKind::Pdf { "application/pdf" } else { "text/html; charset=utf-8" };
                self.nav.viewer.wants[slot] = Some(WebWant { id, mime: mime.into(), rect, own });
            }
            (ViewerKind::Image, FileData::Image(t)) => {
                let s = t.size_vec2();
                let max = vec2(ui.available_width(), ui.ctx().content_rect().height() * 0.7);
                let k = (max.x / s.x).min(max.y / s.y).min(1.0);
                ui.vertical_centered(|ui| ui.add(egui::Image::new((t.id(), s * k))));
            }
            (ViewerKind::Markdown | ViewerKind::Csv | ViewerKind::Text, FileData::Text(t)) => {
                let t = t.clone();
                egui::ScrollArea::vertical().id_salt(("file_text", slot)).auto_shrink(false).show(ui, |ui| {
                    ui.set_max_width(ui.available_width());
                    match kind {
                        ViewerKind::Markdown if !self.nav.viewer.code => crate::md::doc(ui, &t, p),
                        ViewerKind::Csv => self.csv_table(ui, &id, &t, p),
                        _ => {
                            ui.add(egui::Label::new(RichText::new(&t).font(FontId::monospace(14.0)).line_height(Some(20.0)).color(p.foreground)).wrap());
                        }
                    }
                });
            }
            _ => {
                loading(ui);
            }
        }
    }

    /// web: the CSV as a table (header semibold, 1 px borders, p-2 cells), 19 rows a page with "Linhas a–b / n".
    fn csv_table(&mut self, ui: &mut egui::Ui, id: &str, text: &str, p: &Palette) {
        let (rows, truncated) = fileview::csv_data(text, 2000, 50);
        let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        if cols == 0 {
            return;
        }
        let page = fileview::csv_page(&self.nav.viewer.csv_page, id, rows.len());
        let body: Vec<&Vec<String>> = rows.iter().skip(1 + page * 19).take(19).collect();
        let w = ui.available_width();
        // columns: each by its widest cell, scaled to the width (the web's table is w-full)
        let font = FontId::proportional(14.0);
        let mut widths = vec![40.0f32; cols];
        for r in std::iter::once(&rows[0]).chain(body.iter().copied()) {
            for (i, c) in r.iter().enumerate() {
                let cw = ui.fonts_mut(|fo| fo.layout_no_wrap(c.clone(), font.clone(), p.foreground).size().x) + 16.0;
                widths[i] = widths[i].max(cw.min(320.0));
            }
        }
        let total: f32 = widths.iter().sum();
        if total < w {
            for x in &mut widths {
                *x *= w / total;
            }
        }
        let row = |ui: &mut egui::Ui, cells: &[String], head: bool| {
            let h = 37.0;
            let (r, _) = ui.allocate_exact_size(vec2(widths.iter().sum(), h), Sense::hover());
            let mut x = r.left();
            for (i, cw) in widths.iter().enumerate() {
                let cell = Rect::from_min_size(pos2(x, r.top()), vec2(*cw, h));
                ui.painter().rect_stroke(cell, 0.0, Stroke::new(1.0, p.border), egui::StrokeKind::Middle);
                let t = cells.get(i).map(String::as_str).unwrap_or("");
                let f = if head { semibold(14.0) } else { font.clone() };
                let mut job = egui::text::LayoutJob::simple_singleline(t.into(), f, p.foreground);
                job.wrap = egui::text::TextWrapping::truncate_at_width(cw - 16.0);
                let g = ui.fonts_mut(|fo| fo.layout_job(job));
                ui.painter().galley(pos2(cell.left() + 8.0, cell.center().y - g.size().y / 2.0), g, p.foreground);
                x += cw;
            }
        };
        egui::ScrollArea::horizontal().id_salt("csv").show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            row(ui, &rows[0], true);
            for r in &body {
                row(ui, r, false);
            }
        });
        self.hits.insert("csv_table".into(), ui.min_rect());
        if rows.len() > 20 {
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if ui.add(Button::new(tr("Linhas anteriores")).variant(Variant::Outline).enabled(page > 0)).clicked() {
                    self.nav.viewer.csv_page = Some((id.to_string(), page.saturating_sub(1)));
                }
                let (a, b) = (page * 19 + 2, ((page + 1) * 19 + 1).min(rows.len()));
                ui.label(RichText::new(format!("{} {a}–{b} / {}", tr("Linhas"), rows.len())).size(14.0));
                if ui.add(Button::new(tr("Próximas linhas")).variant(Variant::Outline).enabled((page + 1) * 19 + 1 < rows.len())).clicked() {
                    self.nav.viewer.csv_page = Some((id.to_string(), page + 1));
                }
            });
        }
        if truncated {
            ui.add_space(16.0);
            ui.label(RichText::new(tr("Prévia reduzida. Abra o arquivo original para ler o restante.")).size(14.0).color(p.muted_fg));
        }
    }

    /// The pin of this version (web togglePin: `pin.add {kind: file, ref}` / `pin.del {id}`).
    fn file_pin(&self, f: &Value) -> Option<String> {
        let room = self.room.as_ref()?;
        room.pins.iter().find(|pin| pin["kind"] == "file" && pin["ref"] == f["id"]).map(|pin| pin["id"].as_str().unwrap_or("").to_string())
    }

    fn toggle_pin(&mut self, f: &Value) {
        let Some(room) = self.room_id.clone() else { return };
        let cmd = match self.file_pin(f) {
            Some(id) => json!({"t": "pin.del", "id": id}),
            None => json!({"t": "pin.add", "kind": "file", "ref": f["id"]}),
        };
        let what = cmd["t"].as_str().unwrap_or("").to_string();
        self.person_write("pin", what, move |pe| pe.command(&room, cmd).map(|_| Value::Null));
    }

    /// The large viewer (an image: the stage). Call once a frame, after the room.
    pub(crate) fn file_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(f) = self.nav.viewer.big.clone() else { return };
        self.nav.was_big = true;
        let kind = fileview::kind_of(&f);
        if kind == ViewerKind::Image {
            return self.image_stage(ctx, &f);
        }
        let name = f["name"].as_str().unwrap_or("").to_string();
        let pinned = self.file_pin(&f).is_some();
        let own = vec![LayerId::new(Order::Foreground, Id::new(DIALOG_ID)), LayerId::new(Order::Foreground, Id::new(DIALOG_ID).with("scrim"))];
        let mut acts = (false, false);
        let shown = Dialog::new(DIALOG_ID).fill(8.0).close_label(tr("Fechar arquivo")).show(ctx, |ui| {
            let c = ds::colors(ui.ctx());
            // DialogHeader: the title (22/500) and the tools in one row, clear of the ✕ (pr-8)
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
            let mut tui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(row.min, pos2(row.right() - 32.0, row.bottom()))).layout(egui::Layout::right_to_left(egui::Align::Center)));
            tui.spacing_mut().item_spacing.x = 4.0;
            let tool = |ui: &mut egui::Ui, icon: Icon, tip: &str, on: bool| {
                let b = Button::icon(icon, tip).size(Size::Icon).color(if on { c.foreground } else { c.muted_foreground }).hover(c.accent, c.foreground).selected(on).tooltip_side(TipSide::Bottom, 4.0);
                ui.add(b)
            };
            let out = tool(&mut tui, Icon::LinkExternal, tr("Abrir em outra aba"), false);
            let pin = tool(&mut tui, Icon::Pin, if pinned { tr("Desafixar esta versão") } else { tr("Fixar esta versão") }, pinned);
            self.hits.insert("viewer_pin".into(), pin.rect);
            self.hits.insert("viewer_browser".into(), out.rect);
            if kind == ViewerKind::Markdown {
                self.source_toggle(&mut tui, p);
            }
            acts = (pin.clicked(), out.clicked());
            let right = tui.cursor().right() - 8.0;
            let font = ds::font(dialog::TITLE_SIZE, ds::weight::MEDIUM);
            let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), font, c.foreground);
            job.wrap = egui::text::TextWrapping::truncate_at_width((right - row.left()).max(40.0));
            let g = ui.fonts_mut(|fo| fo.layout_job(job));
            ui.painter().galley(pos2(row.left(), row.center().y - g.size().y / 2.0), g, c.foreground);
            ui.add_space(16.0); // gap-4
            let body = ui.available_rect_before_wrap();
            let mut b = ui.new_child(egui::UiBuilder::new().id_salt(("file_big", f["id"].as_str())).max_rect(body));
            b.set_clip_rect(body);
            self.file_body(&mut b, &f, BIG, own.clone(), p);
        });
        self.hits.insert("viewer_dialog".into(), shown.rect);
        if acts.0 {
            self.toggle_pin(&f);
        }
        if acts.1 {
            self.open_in_browser(&f);
        }
        if shown.close {
            self.nav.viewer.big = None;
        }
    }

    /// The images of the shown image's thread, in order (the messages loaded).
    fn stage_siblings(&self, f: &Value) -> Vec<Value> {
        let Some(room) = &self.room else { return vec![] };
        let Some(home) = room.messages.iter().find(|m| m.files.iter().any(|x| x["id"] == f["id"])) else { return vec![] };
        room.messages
            .iter()
            .filter(|m| m.epic_id == home.epic_id)
            .flat_map(|m| m.files.iter().filter(|x| fileview::kind_of(x) == ViewerKind::Image).cloned())
            .collect()
    }

    /// web FileViewer's image: the call's dark stage, a modal at 88% of the window over the dimmed room (enters and
    /// leaves as a dialog; a click on the dim closes it); one bar (the name; − zoom +, fit; pin, Abrir
    /// em outra aba, Baixar; ✕), the image fitted (wheel or a click zooms at the pointer, a drag pans), ‹ › through
    /// the thread's images, and under it "who · date · n de m" and the size. Keys: + − 0 ← → Esc.
    fn image_stage(&mut self, ctx: &egui::Context, f: &Value) {
        let id = f["id"].as_str().unwrap_or("").to_string();
        self.want_file(f);
        let siblings = self.stage_siblings(f);
        let at = siblings.iter().position(|x| x["id"] == f["id"]);
        let screen = ctx.content_rect();
        let mut go: Option<Value> = None;
        let mut close = false;
        let mut acts = (false, false, false);
        let pinned = self.file_pin(f).is_some();
        let (texture, failed) = match self.nav.files.get(&id) {
            Some(FileData::Image(t)) => (Some(t.clone()), false),
            Some(FileData::Failed(_)) => (None, true),
            _ => (None, false),
        };
        let mut zoom = self.nav.viewer.zoom.clone().filter(|(z, _)| *z == id).map(|(_, z)| z);
        let layer = Id::new("image_stage");
        let scrim_id = layer.with("scrim");
        // the dialog's motion: opened (not drawn last pass) restarts it; ‹ › to another image keeps it
        let (now, pass) = (ctx.input(|i| i.time), ctx.cumulative_pass_nr());
        let (mut since, last) = ctx.data(|d| d.get_temp::<(f64, u64)>(layer.with("since"))).unwrap_or((now, 0));
        if last == 0 || last + 1 < pass {
            since = now;
            motion::forget(ctx, layer);
            motion::forget(ctx, scrim_id);
        }
        ctx.data_mut(|d| d.insert_temp(layer.with("since"), (since, pass)));
        let animate = !motion::reduce_motion();
        let veil = motion::enter(now - since, FLOAT_SECS, EASE, 1.0, Vec2::ZERO, animate);
        let enter = motion::enter(now - since, DIALOG_SECS, EASE_DIALOG, dialog::ENTER_SCALE, Vec2::ZERO, animate);
        if animate && now - since < DIALOG_SECS {
            ctx.request_repaint();
        }
        let panel = Rect::from_center_size(screen.center(), screen.size() * STAGE_SHARE);
        let scrim = Area::new(scrim_id).order(Order::Foreground).fixed_pos(screen.min).constrain(false).interactable(true).sense(Sense::click()).show(ctx, |ui| {
            ui.set_min_size(screen.size());
            ui.painter().rect_filled(screen, 0.0, ds::colors(ctx).scrim.gamma_multiply(veil.opacity));
        });
        let area = Area::new(layer).order(Order::Foreground).fixed_pos(panel.min).constrain(false).interactable(true).show(ctx, |ui| {
            ui.set_min_size(panel.size());
            ui.multiply_opacity(enter.opacity);
            ui.painter().rect_filled(panel, dialog::RADIUS, STAGE);
            // its edge, for the dark theme's room around it
            ui.painter().rect_stroke(panel, dialog::RADIUS, Stroke::new(1.0, STAGE_BUTTON), egui::StrokeKind::Inside);
            let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(panel));
            ui.set_clip_rect(panel);
            let bar = Rect::from_min_size(panel.min, vec2(panel.width(), 48.0));
            let foot = Rect::from_min_max(pos2(panel.left(), panel.bottom() - 32.0), panel.max);
            let stage = Rect::from_min_max(pos2(panel.left() + 56.0, bar.bottom()), pos2(panel.right() - 56.0, foot.top()));
            // the image, zoomed
            if let Some(t) = &texture {
                let s = t.size_vec2();
                let fit = fileview::fit_scale(stage.width(), stage.height(), s.x, s.y);
                let mut z = zoom.filter(|z| (z.fit - fit).abs() < 0.001).unwrap_or(Zoom::fitted(fit));
                let resp = ui.interact(stage, layer.with("img"), Sense::click_and_drag());
                let from_center = |pt: egui::Pos2| pt - stage.center();
                if let Some(pt) = resp.hover_pos() {
                    let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
                    if pinch != 1.0 || scroll != 0.0 {
                        let d = from_center(pt);
                        let step = if pinch != 1.0 { pinch } else { (scroll * 0.002).exp() };
                        z = z.to(z.scale * step, d.x, d.y);
                    }
                }
                if resp.dragged() {
                    let d = resp.drag_delta();
                    z = z.pan(d.x, d.y);
                } else if resp.clicked() {
                    let d = from_center(resp.interact_pointer_pos().unwrap_or(stage.center()));
                    z = z.toggle(d.x, d.y);
                }
                let r = Rect::from_center_size(stage.center() + vec2(z.x, z.y), s * z.scale);
                ui.painter().with_clip_rect(stage.expand2(vec2(56.0, 0.0))).image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                self.hits.insert("stage_image".into(), r);
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(if z.is_fitted() { egui::CursorIcon::ZoomIn } else { egui::CursorIcon::Grab });
                }
                zoom = Some(z);
            } else {
                let text = if failed { tr("Esta prévia não está disponível.") } else { tr("Carregando arquivo…") };
                ui.painter().text(stage.center(), Align2::CENTER_CENTER, text, FontId::proportional(14.0), STAGE_MUTED);
            }
            // the bar: the tools from the right, then the name in what is left of it
            let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(12.0, 8.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
            bui.spacing_mut().item_spacing.x = 4.0;
            let tool = |ui: &mut egui::Ui, icon: Icon, tip: &str, on: bool, enabled: bool| {
                ui.add(Button::icon(icon, tip).size(Size::Icon).color(if on { STAGE_FG } else { STAGE_MUTED }).hover(STAGE_HOVER, STAGE_FG).selected(on).enabled(enabled).tooltip_side(TipSide::Bottom, 4.0))
            };
            let rule = |ui: &mut egui::Ui| {
                let (r, _) = ui.allocate_exact_size(vec2(9.0, 20.0), Sense::hover());
                ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, STAGE_BUTTON));
            };
            let x = tool(&mut bui, Icon::X, tr("Fechar arquivo"), false, true);
            self.hits.insert("stage_close".into(), x.rect);
            rule(&mut bui);
            let save = tool(&mut bui, Icon::Download, tr("Baixar"), false, true);
            self.hits.insert("stage_download".into(), save.rect);
            let out = tool(&mut bui, Icon::LinkExternal, tr("Abrir em outra aba"), false, true);
            let pin = tool(&mut bui, Icon::Pin, if pinned { tr("Desafixar esta versão") } else { tr("Fixar esta versão") }, pinned, true);
            acts = (pin.clicked(), out.clicked(), save.clicked());
            close |= x.clicked();
            if let Some(z) = zoom.as_mut() {
                rule(&mut bui);
                let fitted = z.is_fitted();
                if tool(&mut bui, Icon::Expand, tr("Ajustar à tela (0)"), false, !fitted).clicked() {
                    *z = Zoom::fitted(z.fit);
                }
                if tool(&mut bui, Icon::Plus, tr("Aumentar zoom (+)"), false, true).clicked() {
                    *z = z.to(z.scale * 1.25, 0.0, 0.0);
                }
                let label = z.label().unwrap_or_else(|| tr("Ajustar").to_string());
                let mid = bui.add(Button::new(label).variant(Variant::Ghost).size(Size::Sm).min_width(56.0).color(STAGE_MUTED).hover(STAGE_HOVER, STAGE_FG).tooltip(tr("Ajustar à tela (0)")));
                self.hits.insert("stage_zoom_label".into(), mid.rect);
                // the label fits the whole image in the stage (at fit it stays there; a click on the image zooms)
                if mid.clicked() {
                    *z = Zoom::fitted(z.fit);
                }
                if tool(&mut bui, Icon::Minus, tr("Diminuir zoom (−)"), false, !fitted).clicked() {
                    *z = z.to(z.scale * 0.8, 0.0, 0.0);
                }
            }
            let name_w = (bui.min_rect().left() - 16.0 - (bar.left() + 12.0)).max(0.0);
            let mut job = egui::text::LayoutJob::simple_singleline(f["name"].as_str().unwrap_or("").into(), ds::font(14.0, ds::weight::MEDIUM), STAGE_FG);
            job.wrap = egui::text::TextWrapping::truncate_at_width(name_w);
            let name = ui.fonts_mut(|fo| fo.layout_job(job));
            ui.painter().galley(pos2(bar.left() + 12.0, bar.center().y - name.size().y / 2.0), name, STAGE_FG);
            // ‹ ›: 40 px round buttons on the stage's sides
            let arrow = |ui: &mut egui::Ui, icon: Icon, tip: &str, center: egui::Pos2, hit: &str, hits: &mut crate::probe::Hits| {
                let r = Rect::from_center_size(center, Vec2::splat(40.0));
                let resp = ui.interact(r, layer.with(hit), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tip);
                ui.painter().circle_filled(r.center(), 20.0, if resp.hovered() { STAGE_HOVER } else { STAGE_BUTTON });
                icons::paint(ui.painter(), r, icon, 20.0, if resp.hovered() { STAGE_FG } else { STAGE_MUTED });
                hits.insert(hit.into(), r);
                resp.clicked()
            };
            let mid_y = stage.center().y;
            if let Some(i) = at {
                if i > 0 && arrow(ui, Icon::ChevronLeft, tr("Imagem anterior (←)"), pos2(panel.left() + 32.0, mid_y), "stage_prev", &mut self.hits) {
                    go = siblings.get(i - 1).cloned();
                }
                if i + 1 < siblings.len() && arrow(ui, Icon::ChevronRight, tr("Próxima imagem (→)"), pos2(panel.right() - 32.0, mid_y), "stage_next", &mut self.hits) {
                    go = siblings.get(i + 1).cloned();
                }
            }
            // the foot: who · when (· n de m), the size
            let author = f["author"].as_str().unwrap_or("");
            let who = self.room.as_ref().map(crate::panels::names).and_then(|n| n.get(author).cloned()).unwrap_or_else(|| author.split('@').next().unwrap_or(author).to_string());
            let when = f["ts"].as_i64().and_then(|ms| chrono::DateTime::from_timestamp_millis(ms)).map(|t| t.with_timezone(&chrono::Local).format("%d/%m/%Y, %H:%M").to_string()).unwrap_or_default();
            let mut line = [who, when].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            if let (Some(i), true) = (at, siblings.len() > 1) {
                line += &format!(" · {} {} {}", i + 1, tr("de"), siblings.len());
            }
            let small = FontId::proportional(12.0);
            ui.painter().text(pos2(foot.left() + 12.0, foot.center().y), Align2::LEFT_CENTER, line, small.clone(), STAGE_MUTED);
            let size = fileview::size_label(f["size"].as_u64().unwrap_or(0), crate::i18n::english());
            ui.painter().text(pos2(foot.right() - 12.0, foot.center().y), Align2::RIGHT_CENTER, size, small, STAGE_MUTED);
        });
        let stage_layer = area.response.layer_id;
        ctx.memory_mut(|m| m.set_modal_layer(scrim.response.layer_id));
        ctx.set_sublayer(scrim.response.layer_id, stage_layer);
        ctx.set_transform_layer(stage_layer, enter.transform(panel.center()));
        motion::record(ctx, scrim_id, scrim.response.layer_id, Leave { secs: FLOAT_SECS, curve: EASE, scale: 1.0, origin: screen.center() });
        motion::record(ctx, layer, stage_layer, Leave { secs: DIALOG_SECS, curve: EASE_DIALOG, scale: dialog::ENTER_SCALE, origin: panel.center() });
        close |= scrim.response.clicked() && !ctx.input(|i| i.pointer.interact_pos().is_some_and(|p| panel.contains(p)));
        self.hits.insert("image_stage".into(), panel);
        // keys (web `keys`): + − 0 ← → and Esc
        let (plus, minus, zero, left, right, esc) = ctx.input_mut(|i| {
            let n = egui::Modifiers::NONE;
            (
                i.consume_key(n, egui::Key::Plus) || i.consume_key(n, egui::Key::Equals) || i.consume_key(egui::Modifiers::SHIFT, egui::Key::Equals),
                i.consume_key(n, egui::Key::Minus),
                i.consume_key(n, egui::Key::Num0),
                i.consume_key(n, egui::Key::ArrowLeft),
                i.consume_key(n, egui::Key::ArrowRight),
                i.consume_key(n, egui::Key::Escape),
            )
        });
        if let Some(z) = zoom.as_mut() {
            if plus {
                *z = z.to(z.scale * 1.25, 0.0, 0.0);
            }
            if minus {
                *z = z.to(z.scale * 0.8, 0.0, 0.0);
            }
            if zero {
                *z = Zoom::fitted(z.fit);
            }
        }
        if let Some(i) = at {
            if left && i > 0 {
                go = siblings.get(i - 1).cloned();
            }
            if right {
                go = go.or_else(|| siblings.get(i + 1).cloned());
            }
        }
        self.nav.viewer.zoom = zoom.map(|z| (id, z));
        if acts.0 {
            self.toggle_pin(f);
        }
        if acts.1 {
            self.open_in_browser(f);
        }
        if acts.2 {
            self.save_file(f);
        }
        if let Some(next) = go {
            self.nav.viewer.big = Some(next);
            self.nav.viewer.zoom = None;
        }
        if close || esc {
            self.nav.viewer.big = None;
            self.nav.viewer.zoom = None;
        }
    }

    /// After the frame: each asked-for page or PDF in its webview, where it was drawn, hidden under a menu or a
    /// dialog over it; what wasn't asked for this frame goes. Esc from inside one closes what it is in.
    pub(crate) fn place_file_webs(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let zoom = ctx.zoom_factor();
        for slot in [SIDE, BIG] {
            let want = self.nav.viewer.wants[slot].take();
            let Some(w) = want else {
                self.nav.viewer.webs[slot] = None; // dropping the WebView takes it off the window
                continue;
            };
            if self.nav.viewer.webs[slot].as_ref().is_some_and(|x| x.id != w.id) {
                self.nav.viewer.webs[slot] = None;
            }
            let covered = apps::covered_by_other(ctx, w.rect, &w.own);
            if self.nav.viewer.webs[slot].is_none() {
                let Some(FileData::Raw(bytes)) = self.nav.files.get(&w.id) else { continue };
                let (tx, esc) = sync_channel(1);
                match apps::open_file(frame, bytes.clone(), &w.mime, apps::bounds(w.rect, zoom), tx, ctx.clone()) {
                    Ok(v) => {
                        self.nav.viewer.webs[slot] = Some(FileWeb { id: w.id.clone(), view: Some(v), rect: w.rect, shown: true, snap: None, since: Instant::now(), esc });
                    }
                    Err(e) => {
                        self.nav.files.insert(w.id.clone(), FileData::Failed(e.to_string()));
                        continue;
                    }
                }
            }
            let Some(web) = self.nav.viewer.webs[slot].as_mut() else { continue };
            if let Some(v) = &web.view {
                if web.rect != w.rect {
                    let _ = v.set_bounds(apps::bounds(w.rect, zoom));
                    web.rect = w.rect;
                }
                if web.shown == covered {
                    let _ = v.set_visible(!covered);
                    web.shown = !covered;
                }
            }
            let mut esc = false;
            while web.esc.try_recv().is_ok() {
                esc = true;
            }
            if esc {
                if slot == BIG {
                    self.nav.viewer.big = None;
                } else {
                    self.nav.full = false;
                }
            }
        }
    }
}

/// The webviews on screen for DECO_SCREENSHOT: their snapshots (asked once they have had time to draw) and rects.
pub fn screenshot_webs(v: &mut Viewer) -> Vec<(Rect, Option<Vec<u8>>)> {
    let mut out = vec![];
    for web in v.webs.iter_mut().flatten() {
        if !web.shown {
            continue;
        }
        if let Some(view) = web.view.as_ref().filter(|_| web.snap.is_none() && web.since.elapsed().as_secs_f32() > 2.0) {
            web.snap = Some(apps::snapshot(view));
        }
        let png = web.snap.as_ref().and_then(|s| s.lock().ok()?.clone());
        out.push((web.rect, png));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_side_file_follows_a_new_upload_of_its_name() {
        let f = |id: &str, name: &str, ts: f64| json!({"id": id, "name": name, "type": "text/html", "ts": ts});
        let v1 = f("a1", "pagina.html", 1.0);
        let mut seen = None;
        let mut files = vec![v1.clone(), f("o", "outra.html", 0.5)];
        assert_eq!(follow_upload(&mut seen, &v1, &files), None, "first look: nothing new");
        assert_eq!(follow_upload(&mut seen, &v1, &files), None, "the same list: nothing new");
        files.insert(0, f("x", "outra-coisa.html", 2.0));
        assert_eq!(follow_upload(&mut seen, &v1, &files), None, "another name: nothing new");
        let v2 = f("a2", "pagina.html", 3.0);
        files.insert(0, v2.clone());
        assert_eq!(follow_upload(&mut seen, &v1, &files), Some(v2.clone()), "an agent uploaded it again: the new version");
        assert_eq!(follow_upload(&mut seen, &v2, &files), None, "the new one is open now: nothing more");
        // an older version opened on purpose stays, until the next upload
        let mut seen = None;
        assert_eq!(follow_upload(&mut seen, &v1, &files), None);
        assert_eq!(follow_upload(&mut seen, &v1, &files), None);
        let v3 = f("a3", "pagina.html", 4.0);
        files.insert(0, v3.clone());
        assert_eq!(follow_upload(&mut seen, &v1, &files), Some(v3));
        // a file the list doesn't have, or without a name: nothing
        assert_eq!(follow_upload(&mut None, &f("z", "z.html", 1.0), &files), None);
        assert_eq!(follow_upload(&mut None, &json!({"id": "q"}), &files), None);
    }

    #[test]
    fn esc_closes_what_is_on_top() {
        assert_eq!(esc_closes(true, true, true, false), Some(EscClose::Big), "the large viewer over a full file");
        assert_eq!(esc_closes(false, true, true, false), Some(EscClose::Full));
        assert_eq!(esc_closes(false, false, true, false), Some(EscClose::Doc));
        assert_eq!(esc_closes(false, false, false, false), None, "nothing expanded: Esc is the composer's");
    }

    #[test]
    fn esc_is_left_to_what_is_over_the_file() {
        assert_eq!(esc_closes(true, false, false, true), None);
        assert_eq!(esc_closes(false, true, false, true), None);
        assert_eq!(esc_closes(false, false, true, true), None);
    }
}
