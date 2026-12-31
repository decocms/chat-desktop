//! "Mandar feedback" and "Novidades", in the rail's ? menu (main.rs), as the web's (decocms/chat
//! web/features/feedback/FeedbackDialog.svelte and NewsDialog.svelte; spec: chat-ux navigation.send-feedback and
//! navigation.whats-new; Pamela, deco.chat thread b4b2017f: "com o modal, como na web").
//!
//! The dialog: the kind (Problema, Ideia, Elogio), the text, up to 5 prints or videos of 10 MB (the button, a drop on the
//! window, ⌘V; after the first, 64 px tiles and a "+"), "Incluir versão e sistema" (on), Cancelar and Enviar. A file goes
//! up when it is added (`POST /api/feedback/files`, raw body); Enviar is `POST /api/feedback`: the web's own route, so the
//! server puts it in the same place (a thread in the team's room, a copy in your Inbox's chat). Then the same dialog
//! shows Dex with "Ver no chat" (your Inbox) and "Fechar". Each opening is a new send; a retry keeps its `client_id`, so
//! the server never makes two.
//!
//! A scripted run (`probe`) sends only to a server on this computer (`may_send`): screenshots never write to the team.
//! The words are in this module's own table (`COPY`), the web's copy.ts.

use crate::composer::{self, Pasted};
use crate::ds::button::{Button, Size, Variant};
use crate::ds::dialog::{self, Dialog};
use crate::ds::{self, elevation, radius, text, weight};
use crate::i18n::english;
use crate::icons::{self, Icon};
use crate::jobs::{self, Job};
use crate::theme::Palette;
use crate::updater::Note;
use crate::{App, person};
use egui::{Align2, Color32, CursorIcon, Id, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Prints and videos in one send (decocms/chat shared/schemas.ts FEEDBACK_FILES_MAX).
const FILES_MAX: usize = 5;
/// The text's limit (FEEDBACK_TEXT_MAX), in UTF-16 units as the web counts it.
const TEXT_MAX: usize = 4000;
/// The server's limit for a print or a video.
const FILE_BYTES: u64 = 10 * 1024 * 1024;
/// A tile (`size-16`).
const TILE: f32 = 64.0;

/// (pt-BR, English): web/features/feedback/copy.ts and NewsDialog.svelte.
const COPY: &[(&str, &str)] = &[
    ("Mandar feedback", "Send feedback"),
    ("Vai pra equipe do deco.chat.", "It goes to the deco.chat team."),
    ("Problema", "Problem"),
    ("Ideia", "Idea"),
    ("Elogio", "Praise"),
    ("O que aconteceu? O que você esperava?", "What happened? What did you expect?"),
    ("O que você queria que o deco.chat fizesse?", "What would you like deco.chat to do?"),
    ("O que você curtiu?", "What did you like?"),
    ("Anexar print ou vídeo", "Attach a screenshot or video"),
    ("Ou cole e arraste aqui. Até 5, 10 MB cada.", "Or paste or drop it here. Up to 5, 10 MB each."),
    ("Anexar mais", "Attach more"),
    ("Tirar", "Remove"),
    ("Incluir versão e sistema", "Include version and system"),
    ("No máximo 5 anexos.", "At most 5 attachments."),
    ("Só prints e vídeos.", "Only screenshots and videos."),
    ("Arquivo grande demais (até 10 MB).", "File too big (up to 10 MB)."),
    ("Não deu pra anexar. Tire e tente de novo.", "Could not attach it. Remove it and try again."),
    ("Cancelar", "Cancel"),
    ("Enviar", "Send"),
    ("Enviando…", "Sending…"),
    ("Não deu pra enviar. Tente de novo.", "Could not send it. Try again."),
    ("Muitos envios agora. Tente daqui a pouco.", "Too many sends right now. Try again in a bit."),
    ("Recebemos seu feedback", "We got your feedback"),
    ("Valeu! Já está com a equipe do deco.chat.", "Thank you! It's with the deco.chat team."),
    ("Ver no chat", "See in chat"),
    ("Fechar", "Close"),
    ("Novidades", "What's new"),
    ("Sem novidades por enquanto.", "No notes for now."),
    ("Versão", "Version"),
];

pub fn say(en: bool, pt: &'static str) -> &'static str {
    if !en {
        return pt;
    }
    COPY.iter().find(|(k, _)| *k == pt).map_or(pt, |(_, e)| e)
}

fn t(pt: &'static str) -> &'static str {
    say(english(), pt)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Problem,
    Idea,
    Praise,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::Problem, Kind::Idea, Kind::Praise];

    /// FEEDBACK_KINDS.
    fn key(self) -> &'static str {
        match self {
            Kind::Problem => "problem",
            Kind::Idea => "idea",
            Kind::Praise => "praise",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Kind::Problem => "Problema",
            Kind::Idea => "Ideia",
            Kind::Praise => "Elogio",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Kind::Problem => "O que aconteceu? O que você esperava?",
            Kind::Idea => "O que você queria que o deco.chat fizesse?",
            Kind::Praise => "O que você curtiu?",
        }
    }
}

/// What a feedback job was (jobs.rs `Job::Feedback`).
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// A file on its way up, by its tile's id.
    File(u64),
    /// The send, by its `client_id`.
    Send(String),
    /// "Novidades": the newest release's notes.
    News,
}

#[derive(Clone, Debug, PartialEq)]
enum Up {
    Going,
    /// The server's id for it.
    Ready(String),
    /// Why, in the web's words.
    Failed(&'static str),
}

/// A print's picture, small, from the job that read it (`load`) to its tile.
type Picture = Arc<Mutex<Option<egui::ColorImage>>>;

struct File {
    id: u64,
    name: String,
    video: bool,
    picture: Picture,
    thumb: Option<egui::TextureHandle>,
    up: Up,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Edit,
    Sending,
    Sent,
}

/// One opening of the dialog.
struct Draft {
    kind: Kind,
    text: String,
    with_system: bool,
    files: Vec<File>,
    phase: Phase,
    error: Option<&'static str>,
    client_id: String,
    /// Drawn once already (the text took the focus).
    shown: bool,
}

impl Draft {
    fn new(client_id: String) -> Self {
        Draft { kind: Kind::default(), text: String::new(), with_system: true, files: Vec::new(), phase: Phase::Edit, error: None, client_id, shown: false }
    }

    fn uploading(&self) -> bool {
        self.files.iter().any(|f| f.up == Up::Going)
    }

    /// Enviar is on: a text, nothing on its way up, not sent already.
    fn can_send(&self) -> bool {
        self.phase == Phase::Edit && !self.text.trim().is_empty() && !self.uploading()
    }

    /// `POST /api/feedback`'s body (decocms/chat FeedbackBody). A file that failed stays out, as on the web.
    fn body(&self, page: &str) -> Value {
        let files: Vec<&str> = self.files.iter().filter_map(|f| if let Up::Ready(id) = &f.up { Some(id.as_str()) } else { None }).collect();
        let mut b = json!({
            "kind": self.kind.key(),
            "text": cut(self.text.trim(), TEXT_MAX),
            "via": "app do computador",
            "page": cut(page, 300),
            "files": files,
            "client_id": self.client_id,
        });
        if self.with_system {
            b["system"] = json!(system());
        }
        b
    }

    /// The answer to a file's upload: (status, body), or an error with no answer.
    fn file_answered(&mut self, id: u64, r: Result<Value, String>) {
        let Some(f) = self.files.iter_mut().find(|f| f.id == id) else { return };
        f.up = match r {
            Ok(v) => match (v["status"].as_u64(), v["body"]["id"].as_str()) {
                (Some(200), Some(id)) => Up::Ready(id.into()),
                (Some(413), _) => Up::Failed("Arquivo grande demais (até 10 MB)."),
                (status, _) => {
                    eprintln!("POST /api/feedback/files: {status:?}");
                    Up::Failed("Não deu pra anexar. Tire e tente de novo.")
                }
            },
            Err(e) => {
                eprintln!("POST /api/feedback/files: {e}");
                Up::Failed("Não deu pra anexar. Tire e tente de novo.")
            }
        };
    }

    fn sent(&mut self, r: Result<Value, String>) {
        let status = match r {
            Ok(v) => v["status"].as_u64().unwrap_or(0),
            Err(e) => {
                eprintln!("POST /api/feedback: {e}");
                0
            }
        };
        match status {
            200 => self.phase = Phase::Sent,
            _ => {
                eprintln!("POST /api/feedback: {status}");
                self.phase = Phase::Edit;
                self.error = Some(if status == 429 { "Muitos envios agora. Tente daqui a pouco." } else { "Não deu pra enviar. Tente de novo." });
            }
        }
    }
}

/// "Novidades": the newest version and its lines (None: none, or the read failed).
type Notes = Option<(String, Vec<String>)>;

/// Both dialogs of the ? menu.
#[derive(Default)]
pub struct State {
    draft: Option<Draft>,
    /// Open: still reading (None), or what it read.
    news: Option<Option<Notes>>,
    /// The last tile's id: never used twice, so an answer to an earlier opening finds nothing.
    next: u64,
}

/// Where an attachment comes from. Nothing of it is read before `allowed` takes it.
enum Source {
    Path(PathBuf),
    /// ⌘V of a print: its name and pixels.
    Print(String, image::RgbaImage),
}

impl Source {
    fn name(&self) -> String {
        match self {
            Source::Path(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            Source::Print(name, _) => name.clone(),
        }
    }

    /// The file, on a job's thread, and its picture. None: past the limit (it grew since `allowed`).
    fn load(self, video: bool, picture: &Picture) -> anyhow::Result<Option<Vec<u8>>> {
        let bytes = match self {
            Source::Path(p) => {
                let mut bytes = Vec::new();
                std::io::Read::read_to_end(&mut std::io::Read::take(std::fs::File::open(p)?, FILE_BYTES + 1), &mut bytes)?;
                bytes
            }
            Source::Print(_, img) => composer::png(&img).ok_or_else(|| anyhow::anyhow!("no PNG of the print"))?,
        };
        if bytes.len() as u64 > FILE_BYTES {
            return Ok(None);
        }
        if !video {
            *picture.lock().unwrap_or_else(|e| e.into_inner()) = crate::emoji::decode_max(&bytes, 256);
        }
        Ok(Some(bytes))
    }
}

/// Whether this one can go up beside the `have` there are: its media type, or why not. The count, the name and the
/// file's metadata only: it runs on the UI thread, so it never opens the file, whatever its size.
fn allowed(have: usize, src: &Source) -> Result<&'static str, &'static str> {
    if have >= FILES_MAX {
        return Err("No máximo 5 anexos.");
    }
    let mime = media_type(&src.name()).ok_or("Só prints e vídeos.")?;
    if let Source::Path(p) = src {
        let m = std::fs::metadata(p).map_err(|e| {
            eprintln!("feedback {}: {e}", src.name());
            "Não deu pra anexar. Tire e tente de novo."
        })?;
        if !m.is_file() {
            return Err("Só prints e vídeos.");
        }
        if m.len() > FILE_BYTES {
            return Err("Arquivo grande demais (até 10 MB).");
        }
    }
    Ok(mime)
}

/// The window's drops and ⌘V while the dialog is open in `phase`: always taken, so none reaches the room's composer
/// behind it; what they bring is attached only while the feedback is being written.
fn take_input(ctx: &egui::Context, phase: Phase) -> Vec<Source> {
    let dropped = ctx.input_mut(|i| {
        i.raw.hovered_files.clear(); // the composer's drop ring
        std::mem::take(&mut i.raw.dropped_files)
    });
    if phase != Phase::Edit {
        #[cfg(any(target_os = "macos", windows))]
        let _ = crate::os::take_paste();
        ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Paste(_))));
        return Vec::new();
    }
    let mut out: Vec<Source> = dropped.iter().map(|f| Source::Path(f.path().to_path_buf())).collect();
    match composer::pasted(ctx, true) {
        Some(Pasted::Files(paths)) => out.extend(paths.into_iter().map(Source::Path)),
        Some(Pasted::Print(name, img)) => out.push(Source::Print(name, img)),
        None => {}
    }
    out
}

/// `s` cut to `max` UTF-16 units, never inside a character.
fn cut(s: &str, max: usize) -> &str {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        n += c.len_utf16();
        if n > max {
            return &s[..i];
        }
    }
    s
}

/// A print or a video, by the file's name (isFeedbackFileType); None: neither. A `.webm` is a recording here (the
/// composer reads it as audio).
fn media_type(name: &str) -> Option<&'static str> {
    let mime = if name.to_ascii_lowercase().ends_with(".webm") { "video/webm" } else { composer::mime_for(name) };
    (mime.starts_with("image/") || mime.starts_with("video/")).then_some(mime)
}

/// "Incluir versão e sistema" (web feedbackSystem, in the app: `app <version> · <system>`).
fn system() -> String {
    let os = match std::env::consts::OS {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        o => o,
    };
    format!("app {} · {os}", env!("CARGO_PKG_VERSION"))
}

/// Whether a send may leave: always from the person's own app; from a scripted run, only to a server on this computer.
fn may_send(scripted: bool, origin: &str) -> bool {
    !scripted || ["http://127.0.0.1", "http://localhost"].iter().any(|h| origin.strip_prefix(h).is_some_and(|r| r.is_empty() || r.starts_with(':')))
}

/// The newest version's lines, whatever version runs here (web latestReleaseNotes).
fn newest(notes: &[Note], en: bool) -> Notes {
    let key = |v: &str| v.split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    let n = notes.iter().max_by_key(|n| key(&n.version))?;
    Some((n.version.clone(), if en && !n.en.is_empty() { n.en.clone() } else { n.pt.clone() }))
}

impl App {
    /// "Mandar feedback": a new send.
    pub(crate) fn open_feedback(&mut self) {
        self.feedback.draft = Some(Draft::new(crate::actions::client_id()));
    }

    /// "Novidades".
    pub(crate) fn open_news(&mut self) {
        self.feedback.news = Some(None);
        let (origin, en) = (jobs::origin(), english());
        self.nav.jobs.run(Job::Feedback(Step::News), move || {
            let notes = crate::app_update::fetch_release(&origin).and_then(|r| newest(&r.notes, en));
            Ok(notes.map_or(Value::Null, |(version, lines)| json!({"version": version, "lines": lines})))
        });
    }

    /// A job's answer (panels.rs nav_frame).
    pub(crate) fn feedback_answered(&mut self, step: Step, r: Result<Value, String>) {
        match step {
            Step::File(id) => {
                if let Some(d) = &mut self.feedback.draft {
                    d.file_answered(id, r);
                }
            }
            Step::Send(id) => {
                if let Some(d) = self.feedback.draft.as_mut().filter(|d| d.client_id == id) {
                    d.sent(r);
                }
            }
            Step::News => {
                if let Some(news) = &mut self.feedback.news {
                    let v = r.unwrap_or_default();
                    let lines = v["lines"].as_array().map(|a| a.iter().filter_map(|l| l.as_str().map(String::from)).collect::<Vec<_>>()).unwrap_or_default();
                    *news = Some(v["version"].as_str().map(|n| (n.to_string(), lines)));
                }
            }
        }
    }

    /// Drops on the window and ⌘V of a print, while the dialog is open: taken before the composer under it sees them.
    pub(crate) fn feedback_input(&mut self, ctx: &egui::Context) {
        let Some(phase) = self.feedback.draft.as_ref().map(|d| d.phase) else { return };
        let list = take_input(ctx, phase);
        self.feedback_add(ctx, list);
    }

    /// Prints and videos: each allowed one has its tile at once, and a job reads it and sends it up.
    fn feedback_add(&mut self, ctx: &egui::Context, list: Vec<Source>) {
        let Some(d) = self.feedback.draft.as_mut().filter(|_| !list.is_empty()) else { return };
        d.error = None;
        let origin = jobs::origin();
        let go = may_send(self.probe.is_some(), &origin);
        for src in list {
            let mime = match allowed(d.files.len(), &src) {
                Ok(mime) => mime,
                Err(why) => {
                    d.error = Some(why);
                    continue;
                }
            };
            self.feedback.next += 1;
            let (id, name, video, picture) = (self.feedback.next, src.name(), mime.starts_with("video/"), Picture::default());
            let up = if go { Up::Going } else { Up::Failed("Não deu pra anexar. Tire e tente de novo.") };
            d.files.push(File { id, name: name.clone(), video, picture: picture.clone(), thumb: None, up });
            if go {
                let (origin, ctx) = (origin.clone(), ctx.clone());
                self.nav.jobs.run(Job::Feedback(Step::File(id)), move || {
                    let Some(bytes) = src.load(video, &picture)? else { return Ok(json!({"status": 413})) };
                    ctx.request_repaint(); // the tile has its picture
                    person::with(&origin, |p| {
                        let (status, body) = p.api_upload_status("/api/feedback/files", &name, mime, bytes)?;
                        Ok(json!({"status": status, "body": body}))
                    })
                });
            }
        }
    }

    fn feedback_send(&mut self) {
        let page = match &self.room_id {
            Some(id) if !self.nav.home => format!("/b/{id}"),
            _ => "/".into(),
        };
        let Some(d) = self.feedback.draft.as_mut().filter(|d| d.can_send()) else { return };
        let (body, id, origin) = (d.body(&page), d.client_id.clone(), jobs::origin());
        d.error = None;
        if !may_send(self.probe.is_some(), &origin) {
            self.nav.swallowed = Some(format!("feedback {body}"));
            return;
        }
        d.phase = Phase::Sending;
        self.nav.jobs.write(Job::Feedback(Step::Send(id)), origin, move |p: &mut person::Person| {
            let (status, body) = p.api_post_status("/api/feedback", body)?;
            Ok(json!({"status": status, "body": body}))
        });
    }

    /// The two dialogs, over any page (panels.rs `overlays`).
    pub(crate) fn feedback_ui(&mut self, ctx: &egui::Context, p: &Palette) {
        self.news_dialog(ctx);
        let Some(d) = &mut self.feedback.draft else { return };
        if d.phase == Phase::Sent {
            let (close, chat) = sent_dialog(ctx, &mut self.hits, p);
            if close || chat {
                self.feedback.draft = None;
            }
            if chat {
                self.home_route(); // your Inbox, where the copy went
            }
            return;
        }
        for f in &mut d.files {
            if let Some(img) = f.picture.lock().unwrap_or_else(|e| e.into_inner()).take() {
                f.thumb = Some(ctx.load_texture(format!("feedback-{}", f.id), img, egui::TextureOptions::LINEAR));
            }
        }
        let hits = &mut self.hits;
        let (mut cancel, mut send, mut pick, mut gone) = (false, false, false, None);
        let shown = Dialog::new("feedback").title(t("Mandar feedback")).description(t("Vai pra equipe do deco.chat.")).close_label(t("Fechar")).show(ctx, |ui| {
            let c = ds::colors(ui.ctx());
            let idle = d.phase == Phase::Edit;
            if let Some(k) = kinds(ui, d.kind, hits) {
                d.kind = k;
            }
            ui.add_space(16.0);
            text_field(ui, d, idle, hits);
            ui.add_space(16.0);
            if d.files.is_empty() {
                // body text (AGENTS.md "Type size"; the web's is 12); under the button when it does not fit beside it
                // (English), as the web's `flex-wrap`: drawn past the edge, it would widen the dialog
                let hint = ui.painter().layout_no_wrap(t("Ou cole e arraste aqui. Até 5, 10 MB cada.").into(), ds::meta(), c.muted_foreground);
                let say_hint = |ui: &mut egui::Ui, h: f32| {
                    let (r, _) = ui.allocate_exact_size(vec2(hint.size().x, h), Sense::hover());
                    ui.painter().galley(pos2(r.left(), r.center().y - hint.size().y / 2.0), hint.clone(), c.muted_foreground);
                };
                let beside = ui
                    .horizontal(|ui| {
                        let b = ui.add(Button::new(t("Anexar print ou vídeo")).variant(Variant::Outline).size(Size::Sm).leading(Icon::Paperclip).enabled(idle));
                        hits.insert("feedback_attach".into(), b.rect);
                        pick |= b.clicked();
                        let fits = hint.size().x <= ui.available_width();
                        if fits {
                            say_hint(ui, 28.0);
                        }
                        fits
                    })
                    .inner;
                if !beside {
                    ui.add_space(4.0);
                    say_hint(ui, hint.size().y);
                }
            } else {
                ui.horizontal(|ui| {
                    for f in &d.files {
                        if tile(ui, f, idle, hits) {
                            gone = Some(f.id);
                        }
                    }
                    if d.files.len() < FILES_MAX {
                        pick |= add_tile(ui, idle, hits);
                    }
                });
            }
            ui.add_space(12.0);
            system_row(ui, &mut d.with_system, idle, hits);
            if let Some(e) = d.error {
                ui.add_space(16.0);
                let g = ui.painter().layout(t(e).into(), ds::body(weight::REGULAR), c.destructive, ui.available_width());
                let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(r.min, g, c.destructive);
                hits.insert("feedback_error".into(), r);
            }
            dialog::footer(ui, |ui| {
                let b = ui.add(Button::new(t(if idle { "Enviar" } else { "Enviando…" })).enabled(d.can_send()).id(Id::new("feedback_send")));
                hits.insert("feedback_send".into(), b.rect);
                send = b.clicked();
                let b = ui.add(Button::new(t("Cancelar")).variant(Variant::Outline).id(Id::new("feedback_cancel")));
                hits.insert("feedback_cancel".into(), b.rect);
                cancel = b.clicked();
            });
        });
        hits.insert("feedback_dialog".into(), shown.rect);
        if let Some(id) = gone {
            d.files.retain(|f| f.id != id);
            d.error = None;
        }
        if shown.close || cancel {
            self.feedback.draft = None;
            return;
        }
        if send {
            self.feedback_send();
        }
        if pick {
            let list = self.pick_files().into_iter().map(Source::Path).collect();
            self.feedback_add(ctx, list);
        }
    }

    fn news_dialog(&mut self, ctx: &egui::Context) {
        let Some(news) = &self.feedback.news else { return };
        let hits = &mut self.hits;
        let mut close = false;
        // `max-w-md`
        let shown = Dialog::new("news").title(t("Novidades")).width(448.0).close_label(t("Fechar")).show(ctx, |ui| {
            let c = ds::colors(ui.ctx());
            let w = ui.available_width();
            let line = |ui: &mut Ui, s: String, font: egui::FontId, color: Color32, x: f32| {
                let g = ui.painter().layout(s, font, color, w - x);
                let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
                ui.painter().galley(pos2(r.left() + x, r.top()), g, color);
                r
            };
            match news {
                None => {
                    ui.vertical_centered(|ui| {
                        ui.add_space(24.0);
                        ui.add(ds::spinner::Spinner::new());
                        ui.add_space(24.0);
                    });
                }
                Some(Some((version, lines))) if !lines.is_empty() => {
                    line(ui, format!("{} {version}", t("Versão")), ds::meta(), c.muted_foreground, 0.0);
                    ui.add_space(8.0);
                    for l in lines {
                        ui.add_space(8.0);
                        let r = line(ui, l.clone(), ds::body(weight::REGULAR), c.foreground, 20.0);
                        ui.painter().circle_filled(pos2(r.left() + 8.0, r.top() + 9.0), 2.5, c.foreground);
                    }
                }
                Some(_) => {
                    line(ui, t("Sem novidades por enquanto.").into(), ds::body(weight::REGULAR), c.muted_foreground, 0.0);
                }
            }
            dialog::footer(ui, |ui| {
                let b = ui.add(Button::new(t("Fechar")).variant(Variant::Outline).id(Id::new("news_close")));
                hits.insert("news_close".into(), b.rect);
                close = b.clicked();
            });
        });
        hits.insert("news_dialog".into(), shown.rect);
        if shown.close || close {
            self.feedback.news = None;
        }
    }
}

/// The kind: the web's ToggleGroup `segmented` (a muted pill, 2 px in, options 32 high with 12 at the sides, 2 apart).
fn kinds(ui: &mut Ui, now: Kind, hits: &mut crate::probe::Hits) -> Option<Kind> {
    let (c, dark) = (ds::colors(ui.ctx()), ds::is_dark(ui.ctx()));
    let words: Vec<_> = Kind::ALL.iter().map(|k| ui.painter().layout_no_wrap(t(k.label()).into(), ds::body(weight::MEDIUM), Color32::PLACEHOLDER)).collect();
    let w = words.iter().map(|g| g.size().x + 24.0).sum::<f32>() + 2.0 * (words.len() - 1) as f32 + 4.0;
    let (track, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
    ui.painter().rect_filled(track, track.height() / 2.0, c.muted);
    let mut x = track.left() + 2.0;
    let mut picked = None;
    for (k, g) in Kind::ALL.into_iter().zip(words) {
        let r = Rect::from_min_size(pos2(x, track.top() + 2.0), vec2(g.size().x + 24.0, 32.0));
        x = r.right() + 2.0;
        let on = k == now;
        let b = ui.interact(r, Id::new(("feedback_kind", k.key())), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        b.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, on, t(k.label())));
        if on {
            ui.painter().rect_filled(r.translate(vec2(0.0, 1.0)), 16.0, Color32::from_black_alpha(13));
            ui.painter().rect_filled(r, 16.0, if dark { c.accent } else { c.background });
        }
        if b.has_focus() && elevation::keyboard_focus(ui.ctx()) {
            elevation::focus_ring(ui.painter(), r, 16.0, c.ring);
        }
        let ink = if on || b.hovered() { c.foreground } else { c.muted_foreground };
        ui.painter().galley(r.center() - g.size() / 2.0, g, ink);
        hits.insert(format!("feedback_kind_{}", k.key()), r);
        if b.clicked() && !on {
            picked = Some(k);
        }
    }
    picked
}

/// The text (`rows=4`, `min-h-24`), growing up to what the window leaves it, then scrolling.
fn text_field(ui: &mut Ui, d: &mut Draft, idle: bool, hits: &mut crate::probe::Hits) {
    // the rest of the dialog and its margin to the window (a row of tiles and an error included)
    let max = (ui.ctx().content_rect().height() - 440.0).clamp(96.0, 320.0);
    // 4 pt around it for the focus ring, which the scroll area would cut
    egui::Frame::NONE.outer_margin(-4).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("feedback_text_scroll").max_height(max + 8.0).show(ui, |ui| {
            egui::Frame::NONE.inner_margin(4).show(ui, |ui| {
                ui.add_enabled_ui(idle, |ui| {
                    let out = ds::input::Input::area(&mut d.text).rows(4).hint(t(d.kind.hint())).id(Id::new("feedback_text")).show(ui);
                    if !d.shown {
                        d.shown = true;
                        out.response.request_focus();
                    }
                    hits.insert("feedback_text".into(), out.response.rect);
                });
            });
        });
    });
    let keep = cut(&d.text, TEXT_MAX).len();
    d.text.truncate(keep);
}

/// A print or a video: its picture (or the kind's icon), the spinner while it goes up, the error's mark, and the ✕.
/// True: taken out.
fn tile(ui: &mut Ui, f: &File, idle: bool, hits: &mut crate::probe::Hits) -> bool {
    let (c, dark) = (ds::colors(ui.ctx()), ds::is_dark(ui.ctx()));
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(TILE), Sense::hover());
    let painter = ui.painter().clone();
    elevation::paint_outer(&painter, r, radius::LG, &elevation::edge(dark, c));
    painter.rect_filled(r, radius::LG, c.muted);
    match &f.thumb {
        Some(tex) => {
            painter.add(egui::epaint::RectShape::filled(r, radius::LG, Color32::WHITE).with_texture(tex.id(), cover(tex.size_vec2(), r.size())));
        }
        None => icons::paint(&painter, r, if f.video { Icon::VideoRecorder } else { Icon::Image }, 20.0, c.muted_foreground),
    }
    match &f.up {
        Up::Going => {
            painter.rect_filled(r, radius::LG, c.background.gamma_multiply(0.6));
            ui.put(Rect::from_center_size(r.center(), Vec2::splat(16.0)), ds::spinner::Spinner::new().size(16.0));
        }
        Up::Failed(_) => {
            painter.rect_filled(r, radius::LG, c.background.gamma_multiply(0.6));
            painter.rect_filled(r, radius::LG, c.destructive.gamma_multiply(0.15));
            icons::paint(&painter, r, Icon::CircleAlert, 20.0, c.destructive);
        }
        Up::Ready(_) => {}
    }
    let tip = if let Up::Failed(why) = &f.up { t(why).to_string() } else { f.name.clone() };
    use crate::ds::tooltip::DsTooltip;
    resp.ds_tooltip(tip);
    // `size-5 top-1 right-1`, secondary, a 12 px ✕
    let x = Rect::from_min_size(pos2(r.right() - 24.0, r.top() + 4.0), Vec2::splat(20.0));
    let b = ui.interact(x, Id::new(("feedback_remove", f.id)), if idle { Sense::click() } else { Sense::hover() }).on_hover_cursor(CursorIcon::PointingHand);
    b.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, idle, t("Tirar")));
    painter.circle_filled(x.center(), 10.0, if b.hovered() { c.accent } else { c.secondary });
    icons::paint(&painter, x, Icon::X, 12.0, c.foreground);
    if b.has_focus() && elevation::keyboard_focus(ui.ctx()) {
        elevation::focus_ring(&painter, x, 10.0, c.ring);
    }
    hits.insert("feedback_tile".into(), r);
    hits.insert("feedback_remove".into(), x);
    let clicked = b.clicked();
    b.ds_tooltip(t("Tirar"));
    clicked
}

/// "Anexar mais": the dashed "+" after the last tile.
fn add_tile(ui: &mut Ui, idle: bool, hits: &mut crate::probe::Hits) -> bool {
    use crate::ds::tooltip::DsTooltip;
    let c = ds::colors(ui.ctx());
    let (r, b) = ui.allocate_exact_size(Vec2::splat(TILE), if idle { Sense::click() } else { Sense::hover() });
    b.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, idle, t("Anexar mais")));
    let ink = if b.hovered() && idle { c.foreground } else { c.muted_foreground };
    let edge = if b.hovered() && idle { ink } else { ink.gamma_multiply(0.5) };
    for s in egui::Shape::dashed_line(&outline(r.shrink(0.5), radius::LG), Stroke::new(1.0, edge), 4.0, 3.0) {
        ui.painter().add(s);
    }
    icons::paint(ui.painter(), r, Icon::Plus, 20.0, ink);
    if b.has_focus() && elevation::keyboard_focus(ui.ctx()) {
        elevation::focus_ring(ui.painter(), r, radius::LG, c.ring);
    }
    hits.insert("feedback_add".into(), r);
    let b = b.on_hover_cursor(CursorIcon::PointingHand);
    let clicked = b.clicked();
    b.ds_tooltip(t("Anexar mais"));
    clicked
}

/// A rounded rectangle's outline, closed.
fn outline(r: Rect, round: f32) -> Vec<egui::Pos2> {
    let mut path = Vec::new();
    egui::epaint::tessellator::path::rounded_rectangle(&mut path, r, egui::epaint::CornerRadiusF32::same(round));
    path.extend(path.first().copied());
    path
}

/// The part of a picture of `size` that covers `on` (`object-cover`), as texture coordinates.
fn cover(size: Vec2, on: Vec2) -> Rect {
    let scale = (on.x / size.x).max(on.y / size.y);
    Rect::from_center_size(pos2(0.5, 0.5), vec2(on.x / (size.x * scale), on.y / (size.y * scale)))
}

/// "Incluir versão e sistema (app 1.11.0 · macOS)": the box and its words, one click.
fn system_row(ui: &mut Ui, on: &mut bool, idle: bool, hits: &mut crate::probe::Hits) {
    let c = ds::colors(ui.ctx());
    ui.add_enabled_ui(idle, |ui| {
        let row = ui.horizontal(|ui| {
            ds::checkbox::checkbox(ui, on, t("Incluir versão e sistema"));
            let mut job = egui::text::LayoutJob::default();
            let f = |color| egui::text::TextFormat { line_height: Some(text::SM.line_height), ..egui::text::TextFormat::simple(ds::body(weight::REGULAR), color) };
            job.append(t("Incluir versão e sistema"), 0.0, f(c.foreground));
            job.append(&format!("({})", system()), 8.0, f(c.muted_foreground));
            let g = ui.painter().layout_job(job);
            let (r, words) = ui.allocate_exact_size(g.size(), Sense::click());
            ui.painter().galley(r.min, g, c.foreground);
            if words.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                *on = !*on;
            }
        });
        hits.insert("feedback_system".into(), row.response.rect);
    });
}

/// After the send: Dex across the top, edge to edge (`aspect-[12/5]`), the title, the thanks and the buttons.
/// (close, "Ver no chat").
fn sent_dialog(ctx: &egui::Context, hits: &mut crate::probe::Hits, p: &Palette) -> (bool, bool) {
    let (mut close, mut chat) = (false, false);
    let shown = Dialog::new("feedback").pad(0.0).close_label(t("Fechar")).show(ctx, |ui| {
        let c = ds::colors(ui.ctx());
        let w = ui.available_width();
        let (top, _) = ui.allocate_exact_size(vec2(w, w * 5.0 / 12.0), Sense::hover());
        let tex = crate::update_ui::art(ui.ctx(), "feedback-dex", include_bytes!("../assets/feedback/dex.jpg"));
        let round = egui::CornerRadius { nw: dialog::RADIUS as u8, ne: dialog::RADIUS as u8, sw: 0, se: 0 };
        ui.painter().add(egui::epaint::RectShape::filled(top, round, Color32::WHITE).with_texture(tex.id(), cover(tex.size_vec2(), top.size())));
        // the ✕ (the dialog's own, drawn over this) on a disc, so it reads over the picture (web: `bg-background/90`)
        let x = pos2(top.right() - dialog::CLOSE_INSET - dialog::CLOSE / 2.0, top.top() + dialog::CLOSE_INSET + dialog::CLOSE / 2.0);
        ui.painter().circle_filled(x, dialog::CLOSE / 2.0, p.background.gamma_multiply(0.9));
        egui::Frame::NONE.inner_margin(egui::Margin { left: dialog::PAD as i8, right: dialog::PAD as i8, top: dialog::GAP as i8, bottom: dialog::PAD as i8 }).show(ui, |ui| {
            ui.set_width(w - 2.0 * dialog::PAD);
            let title = ui.painter().layout_no_wrap(t("Recebemos seu feedback").into(), ds::font(dialog::TITLE_SIZE, weight::MEDIUM), c.foreground);
            let (r, _) = ui.allocate_exact_size(vec2(title.size().x, dialog::TITLE_LINE), Sense::hover());
            ui.painter().galley(Align2::LEFT_CENTER.anchor_size(r.left_center(), title.size()).min, title, c.foreground);
            ui.add_space(4.0);
            let g = ui.painter().layout(t("Valeu! Já está com a equipe do deco.chat.").into(), ds::body(weight::REGULAR), c.muted_foreground, ui.available_width());
            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(r.min, g, c.muted_foreground);
            ui.add_space(dialog::GAP);
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let b = ui.add(Button::new(t("Fechar")).id(Id::new("feedback_close")));
                hits.insert("feedback_close".into(), b.rect);
                close = b.clicked();
                let b = ui.add(Button::new(t("Ver no chat")).variant(Variant::Outline).id(Id::new("feedback_see")));
                hits.insert("feedback_see".into(), b.rect);
                chat = b.clicked();
            });
        });
    });
    hits.insert("feedback_sent".into(), shown.rect);
    (shown.close || close, chat)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: u64, up: Up) -> File {
        File { id, name: format!("{id}.png"), video: false, picture: Picture::default(), thumb: None, up }
    }

    fn draft(text: &str) -> Draft {
        Draft { text: text.into(), ..Draft::new("0123456789abcdef".into()) }
    }

    #[test]
    fn the_send_is_the_webs_body() {
        let mut d = draft("  O botão trava.  ");
        d.kind = Kind::Idea;
        d.files = vec![file(1, Up::Ready("00112233445566aa".into())), file(2, Up::Failed("x"))];
        let b = d.body("/b/sala");
        assert_eq!(b["kind"], "idea");
        assert_eq!(b["text"], "O botão trava.");
        assert_eq!(b["via"], "app do computador");
        assert_eq!(b["page"], "/b/sala");
        assert_eq!(b["files"], json!(["00112233445566aa"]), "a file that failed stays out");
        assert_eq!(b["client_id"], "0123456789abcdef");
        assert_eq!(b["system"], system());
        assert!(system().starts_with(&format!("app {}", env!("CARGO_PKG_VERSION"))));
        d.with_system = false;
        assert!(d.body("/").get("system").is_none(), "unchecked: neither the version nor the system leaves");
    }

    #[test]
    fn enviar_waits_for_a_text_and_for_the_uploads() {
        assert!(!draft("  \n").can_send());
        let mut d = draft("oi");
        assert!(d.can_send());
        d.files.push(file(1, Up::Going));
        assert!(!d.can_send());
        d.file_answered(1, Ok(json!({"status": 200, "body": {"id": "00112233445566aa"}})));
        assert!(d.can_send());
        d.phase = Phase::Sending;
        assert!(!d.can_send(), "one send at a time");
    }

    #[test]
    fn a_refused_file_says_why() {
        let mut d = draft("oi");
        d.files = vec![file(1, Up::Going), file(2, Up::Going), file(3, Up::Going)];
        d.file_answered(1, Ok(json!({"status": 413, "body": {}})));
        d.file_answered(2, Ok(json!({"status": 200, "body": {}})));
        d.file_answered(3, Err("offline".into()));
        d.file_answered(9, Ok(json!({"status": 200, "body": {"id": "x"}}))); // taken out meanwhile
        assert_eq!(d.files[0].up, Up::Failed("Arquivo grande demais (até 10 MB)."));
        assert_eq!(d.files[1].up, Up::Failed("Não deu pra anexar. Tire e tente de novo."));
        assert_eq!(d.files[2].up, Up::Failed("Não deu pra anexar. Tire e tente de novo."));
    }

    #[test]
    fn a_failed_send_keeps_the_draft_and_its_id() {
        let mut d = draft("oi");
        d.phase = Phase::Sending;
        d.sent(Ok(json!({"status": 429, "body": {}})));
        assert_eq!((d.phase, d.error), (Phase::Edit, Some("Muitos envios agora. Tente daqui a pouco.")));
        d.phase = Phase::Sending;
        d.sent(Err("offline".into()));
        assert_eq!((d.phase, d.error), (Phase::Edit, Some("Não deu pra enviar. Tente de novo.")));
        assert_eq!((d.text.as_str(), d.client_id.as_str()), ("oi", "0123456789abcdef"));
        d.phase = Phase::Sending;
        d.sent(Ok(json!({"status": 200, "body": {"ok": true}})));
        assert_eq!(d.phase, Phase::Sent);
    }

    /// Runs `f` in a frame that brought a dropped file and a pasted text.
    fn frame_with_drop_and_paste(f: impl Fn(&egui::Context)) {
        let raw = egui::RawInput {
            dropped_files: vec![Arc::new(crate::probe::PathDrop("/tmp/print.png".into()))],
            events: vec![egui::Event::Paste("texto".into())],
            ..Default::default()
        };
        egui::Context::default().run_ui(raw, |ui| f(ui.ctx())).textures_delta.clear();
    }

    fn left_for_the_composer(ctx: &egui::Context) -> (usize, usize) {
        ctx.input(|i| (i.raw.dropped_files.len(), i.events.iter().filter(|e| matches!(e, egui::Event::Paste(_))).count()))
    }

    #[test]
    fn no_drop_or_paste_reaches_the_room_behind_the_dialog() {
        for phase in [Phase::Sending, Phase::Sent] {
            frame_with_drop_and_paste(|ctx| {
                assert!(take_input(ctx, phase).is_empty(), "{phase:?}: nothing is attached to a feedback already sent");
                assert_eq!(left_for_the_composer(ctx), (0, 0), "{phase:?}");
            });
        }
        frame_with_drop_and_paste(|ctx| {
            let got = take_input(ctx, Phase::Edit);
            assert!(got.iter().any(|s| s.name() == "print.png"), "while writing, it is attached");
            assert_eq!(left_for_the_composer(ctx).0, 0);
        });
    }

    /// A file of `len` bytes on paper only (sparse).
    fn sparse(name: &str, len: u64) -> Source {
        let dir = std::env::temp_dir().join(format!("deco-feedback-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        std::fs::File::create(&p).unwrap().set_len(len).unwrap();
        Source::Path(p)
    }

    #[test]
    fn a_file_is_refused_before_it_is_read() {
        // none of these exists: reading one would say "Não deu pra anexar"
        let gone = |name: &str| Source::Path(std::env::temp_dir().join("deco-feedback-none").join(name));
        assert_eq!(allowed(0, &gone("disco.dmg")), Err("Só prints e vídeos."));
        assert_eq!(allowed(FILES_MAX, &gone("sexto.png")), Err("No máximo 5 anexos."));
        assert_eq!(allowed(0, &gone("print.png")), Err("Não deu pra anexar. Tire e tente de novo."));
        assert_eq!(allowed(0, &sparse("longa.mov", FILE_BYTES + 1)), Err("Arquivo grande demais (até 10 MB)."));
        assert_eq!(allowed(FILES_MAX - 1, &sparse("cabe.mov", FILE_BYTES)), Ok("video/quicktime"));
        assert_eq!(allowed(0, &Source::Path(std::env::temp_dir())), Err("Só prints e vídeos."));
    }

    /// The check on the UI thread takes a file it could not open; the job is what reads it.
    #[cfg(unix)]
    #[test]
    fn only_the_job_opens_the_file() {
        use std::os::unix::fs::PermissionsExt;
        let src = sparse("fechado.png", 4);
        let Source::Path(p) = &src else { unreachable!() };
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::File::open(p).is_ok() {
            return; // root opens anything
        }
        assert_eq!(allowed(0, &src), Ok("image/png"));
        assert!(src.load(false, &Picture::default()).is_err());
    }

    #[test]
    fn the_job_reads_up_to_the_limit_and_makes_the_picture() {
        assert!(sparse("cresceu.mov", FILE_BYTES + 1).load(true, &Picture::default()).unwrap().is_none());
        let picture = Picture::default();
        let bytes = Source::Print("print.png".into(), image::RgbaImage::new(600, 300)).load(false, &picture).unwrap().unwrap();
        assert!(bytes.starts_with(b"\x89PNG"));
        assert_eq!(picture.lock().unwrap().as_ref().map(|i| i.size), Some([256, 128]));
    }

    #[test]
    fn only_prints_and_videos() {
        assert_eq!(media_type("Print.PNG"), Some("image/png"));
        assert_eq!(media_type("tela.mov"), Some("video/quicktime"));
        assert_eq!(media_type("gravação.webm"), Some("video/webm"));
        assert_eq!(media_type("nota.pdf"), None);
        assert_eq!(media_type("audio.mp3"), None);
        assert_eq!(media_type("sem-extensao"), None);
    }

    #[test]
    fn a_scripted_run_never_sends_to_the_team() {
        assert!(may_send(false, "https://chat.decocms.com"));
        assert!(!may_send(true, "https://chat.decocms.com"));
        assert!(!may_send(true, "http://127.0.0.1.example.test"));
        assert!(may_send(true, "http://127.0.0.1:4123"));
    }

    #[test]
    fn the_text_is_cut_as_the_web_counts_it() {
        assert_eq!(cut("oi", 2), "oi");
        assert_eq!(cut("ação", 3), "açã");
        assert_eq!(cut("a🐞b", 2), "a", "an emoji is two units, never half of it");
    }

    #[test]
    fn novidades_shows_the_newest_version() {
        let n = |v: &str, pt: &str, en: &[&str]| Note { version: v.into(), pt: vec![pt.into()], en: en.iter().map(|s| s.to_string()).collect(), ..Default::default() };
        let notes = [n("1.11.9", "nove", &["nine"]), n("1.11.10", "dez", &[])];
        assert_eq!(newest(&notes, false), Some(("1.11.10".into(), vec!["dez".into()])));
        assert_eq!(newest(&notes, true), Some(("1.11.10".into(), vec!["dez".into()])), "no English: the Portuguese");
        assert_eq!(newest(&notes[..1], true), Some(("1.11.9".into(), vec!["nine".into()])));
        assert_eq!(newest(&[], false), None);
    }

    #[test]
    fn every_word_has_its_english_and_promises_no_answer() {
        let mut used = vec!["Mandar feedback", "Vai pra equipe do deco.chat.", "Recebemos seu feedback", "Valeu! Já está com a equipe do deco.chat.", "Novidades"];
        for k in Kind::ALL {
            used.extend([k.label(), k.hint()]);
        }
        for w in used {
            assert_ne!(say(true, w), w, "{w}");
        }
        for (pt, en) in COPY {
            assert!(!pt.contains("respo") && !pt.contains("aviso") && !en.contains("answer"), "{pt}: nothing in the app answers a feedback");
        }
    }
}
