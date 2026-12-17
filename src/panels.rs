//! Navigation beyond the room (web/features/app-navigation, home, people, pins, files, file-viewer): the home
//! (the cube on the rail), the right pane's People / Arquivos / Fixados and the file viewer, the new room and new
//! message dialogs, and the files under messages (images inline). Reads go through /mcp with the CLI session
//! (read_room's members, pins and message files; get_file); writes go as the person (`person::with`).

use crate::api::{Room, display_text, split_from};
use crate::ds::badge;
use crate::ds::button::{Button, Size as ButtonSize, Variant};
use crate::ds::dialog::{self, Dialog as DsDialog};
use crate::ds::input::Input;
use crate::ds::menu::Item;
use crate::ds::radius;
use crate::emoji;
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::jobs::{self, Job, Jobs};
use crate::md::semibold;
use crate::palette::Search;
use crate::theme::Palette;
use crate::inbox::{self, Kind};
use crate::{App, Cmd, View};
use base64::Engine;
use crate::ds::tooltip::{self, DsTooltip};
use egui::{Align2, Color32, FontId, Frame, Margin, RichText, Sense, Stroke, TextureHandle, Vec2, pos2, vec2};
use serde_json::{Value, json};
use crate::audio;
use crate::files;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// A message file's local copy: on its way, at this path, or why not.
enum Local {
    Loading,
    Ready(PathBuf),
    Failed(String),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Side {
    People,
    Files,
    /// Apps (web apps/AppsPanel): the room's apps and its connections' apps; a row opens one in the pane.
    Apps,
    Reminders,
    /// The file viewer, with the file's meta ({id, name, type, size}).
    File(Value),
    /// The agent browser's live view (agent_browser.rs).
    Browser,
    /// The search results (convo_search.rs, web RoomSearch): opened by a conversation's top bar field or a room's
    /// sidebar search.
    Search,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Dialog {
    NewRoom { text: String },
    /// "Nova mensagem": who (from your rooms, or an email), then the first message; or the people picked for a
    /// group conversation (groups.rs, a chip each).
    NewDm { query: String, to: Option<String>, text: String, picked: crate::groups::Pick },
    /// "Fixar um link" (the sidebar's Fixados +, web PinnedItems' dialog): the link and an optional name.
    Pin { url: String, title: String },
}

pub enum FileData {
    Loading,
    Image(TextureHandle),
    Text(String),
    /// A page or a PDF, as it came: its webview serves these bytes (viewer.rs).
    Raw(std::sync::Arc<Vec<u8>>),
    Failed(String),
}

/// What a file job decoded on its own thread, picked up by `file_data` (no base64 or image decoding on the UI's).
pub(crate) enum Landed {
    Raw(std::sync::Arc<Vec<u8>>),
    Image(egui::ColorImage),
}

pub struct Nav {
    pub jobs: Jobs,
    pub search: Search,
    pub home: bool,
    pub side: Option<Side>,
    pub dialog: Option<Dialog>,
    pub busy: bool,
    pub notice: Option<String>,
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
    /// Apps: the room's `/api/books/<id>/connections` ({connections}) and the room its reads were asked for.
    pub connections: Option<(String, Value)>,
    pub apps_for: Option<String>,
    /// A read failed: no new ones before this (then asked again; they were never asked again, and the foot said "não
    /// conectado" until another room was opened).
    pub read_after: Option<std::time::Instant>,
    /// People: a quiet line under the card (the invite message was copied).
    pub status: Option<String>,
    /// The invite message last copied (the bench's `people_copy_invite`).
    pub copied: Option<String>,
    /// The last write as the person that came back: its kind and its error (the bench's people verdicts).
    pub wrote: Option<(&'static str, Option<String>)>,
    pub(crate) files: HashMap<String, FileData>,
    /// A file job's bytes or decoded image, by file id, until `file_data` takes them.
    pub(crate) landed: std::sync::Arc<std::sync::Mutex<HashMap<String, Landed>>>,
    /// The large viewer, the image stage, the webviews (viewer.rs).
    pub(crate) viewer: crate::viewer::Viewer,
    /// Message files' local copies (a player's source, what the system's app opens), by file id.
    local: HashMap<String, Local>,
    /// Files to open in the system's app once their local copy lands.
    open_when_local: HashSet<String>,
    /// Message audios loaded for their player, by file id (one plays at a time), and the pass each player was last
    /// drawn in: one no longer drawn (another room or thread, the home) stops.
    sounds: HashMap<String, audio::Player>,
    sound_seen: HashMap<String, u64>,
    /// Files drawn as a player, and those whose copy the system can't play (the plain card instead).
    audio_wanted: HashSet<String>,
    unplayable: HashSet<String>,
    /// The right pane's file viewer or app takes the room ("Abrir em tela cheia", an app's "Expandir"); Esc or its
    /// shrink button gives the chat back.
    pub full: bool,
    /// The bench's file_full: the viewer was full screen at some point.
    pub(crate) was_full: bool,
    /// The bench's esc_stage_keeps_reply: the large viewer or the image stage was open at some point.
    pub(crate) was_big: bool,
    /// What a write would have sent, when the bench's probe swallows it.
    pub swallowed: Option<String>,
    /// The group just made from "Nova mensagem": listed from its chips until /api/me has it (main.rs Ev::Dms).
    pub made_group: Option<String>,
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
            invite: String::new(),
            inviting: false,
            org: None,
            org_for: None,
            org_err: None,
            agents: None,
            agents_for: None,
            connections: None,
            apps_for: None,
            read_after: None,
            status: None,
            copied: None,
            wrote: None,
            files: HashMap::new(),
            landed: Default::default(),
            viewer: Default::default(),
            local: HashMap::new(),
            open_when_local: HashSet::new(),
            sounds: HashMap::new(),
            sound_seen: HashMap::new(),
            audio_wanted: HashSet::new(),
            unplayable: HashSet::new(),
            full: false,
            was_full: false,
            was_big: false,
            swallowed: None,
            made_group: None,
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

/// An audio's file line, "name · size" in 12 pt on one line: a long name is cut with "…" so the size still shows in
/// `w`. The text drawn, and whether it was cut.
fn caption(ui: &egui::Ui, name: &str, size: &str, w: f32, color: Color32) -> (std::sync::Arc<egui::Galley>, bool) {
    let line = |t: String| ui.fonts_mut(|fo| fo.layout_no_wrap(t, FontId::proportional(12.0), color));
    let g = line(format!("{name} · {size}"));
    if g.size().x <= w {
        return (g, false);
    }
    // ponytail: one layout per char dropped (egui caches them across frames); a binary search if names get long
    let mut cut = name.trim_end().to_string();
    loop {
        cut.pop();
        let g = line(format!("{}… · {size}", cut.trim_end()));
        if g.size().x <= w || cut.is_empty() {
            return (g, true);
        }
    }
}

fn is_image(f: &Value) -> bool {
    files::is_image(f)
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

/// The web's Button, default size: `primary` = the `default` variant (the one main action), else `outline`.
pub(crate) fn button(ui: &mut egui::Ui, label: &str, primary: bool, _p: &Palette) -> egui::Response {
    ui.add(Button::new(label).variant(if primary { Variant::Default } else { Variant::Outline }))
}

/// A person picked for a group (web NewMessage's chip: an outline Badge lg with their face, name and an x). True when
/// its x was clicked.
fn chip(ui: &mut egui::Ui, email: &str, name: &str, busy: bool, hits: &mut HashMap<String, egui::Rect>, p: &Palette) -> bool {
    let label = if name.is_empty() { email } else { name };
    let mut job = egui::text::LayoutJob::simple_singleline(label.to_string(), FontId::proportional(12.0), p.foreground);
    job.wrap = egui::text::TextWrapping::truncate_at_width(160.0);
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let (rect, _) = ui.allocate_exact_size(vec2(4.0 + 16.0 + 4.0 + g.size().x + 4.0 + 16.0 + 4.0, 24.0), Sense::hover());
    ui.painter().rect(rect, 12.0, p.background, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    crate::avatar::paint(ui.ctx(), ui.painter(), egui::Rect::from_center_size(pos2(rect.left() + 12.0, rect.center().y), Vec2::splat(16.0)), email);
    ui.painter().galley(pos2(rect.left() + 24.0, rect.center().y - g.size().y / 2.0), g, p.foreground);
    let x = egui::Rect::from_center_size(pos2(rect.right() - 12.0, rect.center().y), Vec2::splat(16.0));
    let r = ui.interact(x, egui::Id::new(("dm_chip_x", email)), if busy { Sense::hover() } else { Sense::click() });
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(trf("Remover {name}", &[("name", label)]));
    if r.hovered() {
        ui.painter().circle_filled(x.center(), 8.0, p.accent);
    }
    icons::paint(ui.painter(), x, Icon::X, 12.0, if r.hovered() { p.foreground } else { p.muted_fg });
    hits.insert(format!("dm_chip:{email}"), rect);
    hits.entry("dm_chip_x".into()).or_insert(x);
    r.clicked()
}

/// The web's Input (`rows` 1) or Textarea (more).
pub(crate) fn field(ui: &mut egui::Ui, text: &mut String, hint: &str, id: &str, rows: usize) -> egui::Response {
    let f = if rows > 1 { Input::area(text).rows(rows) } else { Input::new(text) };
    f.hint(hint).id(egui::Id::new(id)).show(ui).response.response
}

impl App {
    /// A write as the person; the bench's probe records it instead (it never writes).
    /// False: a probe that doesn't write swallowed it (nothing will answer).
    pub(crate) fn person_write(&mut self, kind: &'static str, what: String, f: impl FnOnce(&mut crate::person::Person) -> anyhow::Result<Value> + Send + 'static) -> bool {
        if let Some(p) = &self.probe {
            self.nav.swallowed = Some(format!("{kind} {what}"));
            if !crate::actions::probe_writes(&p.name) {
                return false;
            }
        }
        self.nav.busy = true;
        self.nav.jobs.write(Job::Write(kind), jobs::origin(), f);
        true
    }

    /// Once a frame, before drawing: job answers, ⌘K, Esc.
    pub(crate) fn nav_frame(&mut self, ctx: &egui::Context) {
        let pass = ctx.cumulative_pass_nr();
        for (id, s) in self.nav.sounds.iter_mut() {
            if s.playing() && self.nav.sound_seen.get(id).is_none_or(|seen| seen + 2 < pass) {
                s.stop();
            }
        }
        self.company_frame(ctx);
        for (job, r) in self.nav.jobs.drain() {
            match job {
                Job::Upload(id) => {
                    self.comp.uploaded(id, r);
                    if self.comp.auto_send() {
                        self.send_draft(); // a long text's file is up: its message goes
                    }
                }
                Job::Search(q) => self.nav.search.answered(&q, r),
                Job::RoomSearch { generation, page } => self.csearch.answered(generation, page, r),
                Job::File(id) => {
                    let data = match r {
                        Ok(v) => file_data(ctx, &id, &v, &self.nav.landed),
                        Err(e) => FileData::Failed(e),
                    };
                    self.nav.files.insert(id, data);
                }
                Job::Local(id) => self.local_landed(id, r),
                Job::Save(_) => {
                    self.notice = Some(match r {
                        Ok(v) => (trf("Salvo em Downloads: {name}", &[("name", v["name"].as_str().unwrap_or(""))]), Instant::now() + Duration::from_secs(4)),
                        Err(e) => (trf("Não deu para baixar: {e}", &[("e", &e)]), Instant::now() + Duration::from_secs(6)),
                    });
                }
                Job::Write("reminder") => self.reminder_saved(r),
                Job::Write("guide") => self.guide_opened(r),
                Job::Write("smart_inbox") => self.smart_answered(r),
                Job::Write("invite_answer") => self.invite_answered(r),
                Job::Write(kind @ ("org_rooms" | "org_join" | "org_seen")) => self.company_answered(kind, r),
                Job::Write(kind @ ("onb_profile" | "onb_rooms" | "onb_save" | "onb_join" | "onb_create" | "onb_inbox" | "onb_agents" | "onb_add")) => self.onboarding_answered(kind, r),
                Job::Write(kind @ ("rail" | "rail_folder" | "rail_read")) => self.rail_wrote(kind, r),
                Job::Write(kind) if crate::room_menu::answers(kind) => self.room_wrote(kind, r),
                Job::Write(kind) if crate::settings::answers(kind) => self.settings_answered(kind, r),
                Job::App(generation) => self.app_answered(generation, r),
                Job::Resolve(items) => {
                    if let Err(e) = &r {
                        eprintln!("error: resolve: {e}");
                    }
                    self.inbox.landed(&items, r.is_ok(), std::time::Instant::now());
                    if r.is_ok() && self.nav.home {
                        self.tx.send(Cmd::Home(true)).ok(); // read the Inbox again (the server also pokes /realtime)
                    }
                }
                Job::Command(cmd) => {
                    if let Err(e) = &r {
                        eprintln!("error: {}: {e}", cmd.cmd["t"].as_str().unwrap_or("command"));
                    }
                    self.inbox.acted(&cmd, r.is_ok(), std::time::Instant::now());
                    if r.is_ok() && self.nav.home {
                        self.tx.send(Cmd::Home(true)).ok();
                    }
                }
                Job::Read(kind) => {
                    let Ok(v) = r else {
                        eprintln!("error: read {kind}: {}", r.err().map(|e| format!("{e:#}")).unwrap_or_default());
                        match kind {
                            "org" => self.nav.org_for = None,
                            "connections" => self.nav.apps_for = None,
                            _ => self.nav.agents_for = None,
                        }
                        self.nav.read_after = Some(std::time::Instant::now() + std::time::Duration::from_secs(10));
                        continue;
                    };
                    let got = Some((v["room"].as_str().unwrap_or("").to_string(), v["v"].clone()));
                    match kind {
                        "org" => self.nav.org = got,
                        "connections" => self.nav.connections = got,
                        _ => self.nav.agents = got,
                    }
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
                        // the web's groupFailed (a 400 says fewer than two people, a network error the same)
                        Err(e) if kind == "group" => {
                            eprintln!("POST /api/groups: {e}");
                            self.nav.notice = Some(tr("Não deu para criar o grupo. Tente de novo.").into());
                        }
                        Err(e) => self.nav.notice = Some(e),
                        Ok(v) => {
                            self.nav.notice = None;
                            match kind {
                                // a group conversation: listed at once from its chips (until /api/me has it), then opened
                                "group" => {
                                    let picked = match self.nav.dialog.take() {
                                        Some(Dialog::NewDm { picked, .. }) => picked,
                                        _ => Default::default(),
                                    };
                                    self.tx.send(Cmd::Me).ok();
                                    if let Some(id) = v["id"].as_str() {
                                        if !self.groups.iter().any(|g| g.room.room_id == id) {
                                            self.groups.insert(0, picked.provisional(id, crate::live_ui::now_ms()));
                                        }
                                        self.nav.made_group = Some(id.to_string());
                                        self.open_room(id);
                                    }
                                }
                                "room" | "dm" => {
                                    self.nav.dialog = None;
                                    self.tx.send(Cmd::Inbox).ok();
                                    match v["id"].as_str() {
                                        Some(id) => {
                                            self.open_room(id);
                                        }
                                        None => self.nav.notice = Some(tr("Pedido enviado. Se a pessoa aceitar, a conversa aparece aqui.").into()),
                                    }
                                }
                                // pinned: "Fixar um link" closes and the room is read again (the new pin in Fixados)
                                "pin" => {
                                    if matches!(self.nav.dialog, Some(Dialog::Pin { .. })) {
                                        self.nav.dialog = None;
                                    }
                                    if let Some(room) = self.room_id.clone() {
                                        self.tx.send(Cmd::Room(room)).ok();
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
        // ⌘⇧K in the composer is its link shortcut (mdkeys.rs), not the search
        let in_composer = ctx.memory(|m| m.has_focus(egui::Id::from("composer")));
        let k = ctx.input_mut(|i| !(i.modifiers.shift && in_composer) && i.consume_key(egui::Modifiers::COMMAND, egui::Key::K));
        // ⌘⇧E: the open thread is done, or open again (thread_menu.rs); the composer keeps it for its code block
        let in_thread = self.current_epic().is_some();
        if ctx.input_mut(|i| crate::thread_menu::take_done_key(i, in_thread, in_composer)) {
            self.thread_done_key();
        }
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
        self.relogin_dialog(ctx, p);
        self.core_failed_dialog(ctx, p);
        self.smart_agents_modal(ctx, p);
        self.room_overlays(ctx, p);
    }

    /// The core (the bundled CLI's `watch` and its herdr-core `hc`) ended right after it started (tray.rs `core_end`):
    /// the app used to quit without a word. Now the window stays with why, "Tentar de novo" (the core starts again) and
    /// "Sair" (paper cut 16). `DECO_CORE_FAIL_DEMO=<why>` draws it.
    pub(crate) fn core_failed_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let why = std::env::var("DECO_CORE_FAIL_DEMO").ok().or_else(|| self.tray.as_ref().and_then(|t| t.down.clone()));
        let Some(why) = why else { return };
        let shown = DsDialog::new("core_failed")
            .alert()
            .title(tr("Os agents deste computador não iniciaram"))
            .description(tr("O deco.chat continua aberto, mas sem os agents daqui. Tente de novo; se repetir, reinstale o app."))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if !why.is_empty() {
                    egui::Frame::new().fill(p.muted).corner_radius(radius::CONTROL).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(egui::Label::new(RichText::new(&why).font(FontId::monospace(12.0)).color(p.muted_fg)).wrap());
                    });
                }
                dialog::footer(ui, |ui| {
                    let again = button(ui, tr("Tentar de novo"), true, p);
                    self.hits.insert("core_retry".into(), again.rect);
                    (again.clicked(), button(ui, tr("Sair"), false, p).clicked())
                })
            });
        self.hits.insert("core_failed".into(), shown.rect);
        let (again, quit) = shown.inner;
        if again && let Some(t) = self.tray.as_mut() {
            t.restart_core();
        }
        if quit {
            crate::tray::quit(ctx);
        }
    }

    /// The agents' login refused (tray.rs `read_relogin`), from `logic`: it runs while the window is hidden or
    /// minimized too (`ui` doesn't). The first refusal of a run brings the window back (never focused) and asks for
    /// attention, after a hidden start has hidden it; back to fine, the next refusal does it again and the dialog
    /// comes back after "Agora não".
    pub(crate) fn relogin_frame(&mut self, ctx: &egui::Context) {
        if self.relogin() == crate::tray_menu::Relogin::Fine {
            (self.relogin_hidden, self.relogin_seen) = (false, false);
        } else if !self.start_hidden && !std::mem::replace(&mut self.relogin_seen, true) && crate::cache_on() {
            crate::tray::show(ctx, false);
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        }
    }

    /// The dialog of that refusal: without a login no agent of this computer answers, and the foot's card alone went
    /// unseen (Hugo, 2026-12-15: "Abrindo o Claude Code…" for good). "Entrar" runs the CLI's login (the browser), as
    /// the card's "Reconectar"; "Agora não" hides it until the login is fine and refused again (the card stays). The
    /// browser opens only on a click.
    fn relogin_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        use crate::tray_menu::Relogin;
        let state = self.relogin();
        // never over the onboarding (paper cut 3): its own Agent step connects this computer
        if state == Relogin::Fine || self.relogin_hidden || self.onb.step.is_some() {
            return;
        }
        let opening = state == Relogin::Opening;
        // a first run: no login ever expired here, the agents were never connected (paper cut 1)
        let first = self.relogin_first();
        let (title, desc) = if first {
            (tr("Conecte seus agents a este computador"), tr("Entre uma vez e os agents deste computador passam a responder nas salas."))
        } else {
            (tr("Seus agents estão desconectados"), tr("O login dos agents deste computador expirou. Até você entrar de novo, eles não respondem nas salas."))
        };
        let shown = DsDialog::new("relogin_dialog")
            .title(title)
            .description(desc)
            .busy(opening)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let line = match state {
                    Relogin::Failed => Some((if first { tr("Não deu para conectar. Tente de novo.") } else { tr("Não deu para reconectar. Tente de novo.") }, p.destructive)),
                    Relogin::Opening => Some((tr("Termine o login no navegador que abriu."), p.muted_fg)),
                    _ => None,
                };
                if let Some((t, c)) = line {
                    ui.label(RichText::new(t).font(FontId::proportional(14.0)).color(c));
                }
                dialog::footer(ui, |ui| {
                    let go = button(ui, if opening { tr("Abrindo o navegador…") } else if first { tr("Conectar") } else { tr("Entrar") }, true, p).clicked() && !opening;
                    (go, button(ui, tr("Agora não"), false, p).clicked())
                })
            });
        let (go, later) = shown.inner;
        self.hits.insert("relogin_dialog".into(), shown.rect);
        if go && let Some(t) = self.tray.as_mut() {
            t.click("login");
        }
        if later || shown.close {
            self.relogin_hidden = true;
        }
    }

    // ---- home ----

    /// The home over the room's surface (the room under it stays as it was, for when you go back).
    pub(crate) fn home_over(&mut self, ctx: &egui::Context, surface: egui::Rect, p: &Palette) {
        if !self.nav.home || self.settings.open {
            return;
        }
        egui::Area::new(egui::Id::new("home_area")).order(egui::Order::Middle).fixed_pos(surface.min).sense(Sense::click()).show(ctx, |ui| {
            ui.set_min_size(surface.size());
            ui.painter().rect(surface, radius::SURFACE, p.background, Stroke::new(1.0, p.edge), egui::StrokeKind::Inside);
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(surface.shrink(1.0)));
            inner.set_clip_rect(surface.shrink(1.0));
            self.home(&mut inner, p);
        });
    }

    /// The foot's update card when it is up (main.rs `update_view`; update_ui.rs draws it).
    pub(crate) fn foot_update(&self) -> Option<crate::tray_menu::View> {
        self.tray.as_ref().and_then(|t| t.update_view()).filter(|v| crate::update_ui::card_height(v) > 0.0)
    }

    /// The agents' login, refused (tray.rs): its card's state (Fine without a menu bar).
    pub(crate) fn relogin(&self) -> crate::tray_menu::Relogin {
        if let Ok(v) = std::env::var("DECO_RELOGIN_DEMO") {
            // scripted pictures of the card: needed | opening | failed
            use crate::tray_menu::Relogin::*;
            return match v.as_str() { "opening" => Opening, "failed" => Failed, _ => Needed };
        }
        self.tray.as_ref().map_or(crate::tray_menu::Relogin::Fine, |t| t.relogin())
    }

    /// The agents' card is a first run's (no CLI session ever here): "Conecte", not "desconectados".
    /// `DECO_RELOGIN_DEMO=first` draws it.
    pub(crate) fn relogin_first(&self) -> bool {
        if let Ok(v) = std::env::var("DECO_RELOGIN_DEMO") {
            return v == "first";
        }
        self.tray.as_ref().is_some_and(|t| t.relogin_first())
    }

    /// What the foot holds under the update card: the invites, then the agents' card.
    pub(crate) fn foot_cards_height(&self) -> f32 {
        let h = crate::update_ui::relogin_height(self.relogin());
        self.invites.height() + if h > 0.0 { h + 2.0 } else { 0.0 }
    }

    /// Draws `foot_cards_height`'s cards from `top`; the height used. A click on "Reconectar" runs the CLI's login.
    pub(crate) fn foot_cards(&mut self, ui: &mut egui::Ui, l: f32, r: f32, top: f32, p: &Palette) -> f32 {
        let mut h = self.invite_rows(ui, l, r, top, p);
        let state = self.relogin();
        let rh = crate::update_ui::relogin_height(state);
        if rh > 0.0 {
            let rect = egui::Rect::from_min_size(pos2(l + 4.0, top + h + 4.0), vec2(r - l - 8.0, rh - 2.0));
            self.hits.insert("relogin_card".into(), rect);
            if crate::update_ui::relogin_card(ui, rect, state, self.relogin_first(), "relogin", p)
                && let Some(t) = self.tray.as_mut()
            {
                t.click("login");
            }
            h += rh + 2.0;
        }
        h
    }

    /// A click on the update card outside a room's foot: as main.rs `sidebar_foot`'s, the core's update line.
    pub(crate) fn foot_update_click(&mut self, id: &str) {
        if let Some(t) = self.tray.as_mut() {
            t.click(id);
        }
    }

    /// The home (web HomeDesk, the desktop's `/`): a 272 px sidebar ("Mensagens diretas" with + for a new message, Caixa
    /// de entrada with what waits on you, Você, and you at the foot), the 52 px bar with "Buscar salas, conversas e
    /// arquivos…" (⌘K), a 420 px column with the ask box ("O que vamos resolver?") over the Inbox's tabs (Pra você,
    /// Menções, Tarefas: inbox.rs), and on the right the item open (or the tab's empty state). Without a person session
    /// (the CLI only) the list is the rooms with news and the right asks you to sign in.
    pub(crate) fn home(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let full = ui.max_rect();
        self.hits.insert("home".into(), full);
        let painter = ui.painter().clone();
        // sidebar
        let side = egui::Rect::from_min_max(full.min, pos2(full.left() + 272.0, full.bottom()));
        painter.rect_filled(side, egui::CornerRadius { nw: 16, sw: 16, ne: 0, se: 0 }, p.sidebar);
        painter.vline(side.right(), side.y_range(), Stroke::new(1.0, p.border));
        let (l, r) = (side.left() + 9.0, side.right() - 8.0);
        // the foot: you, and over you in the same card the update card when there is one (the room foot's place)
        let update = self.foot_update();
        let foot = home_foot_rect(l, r, full.bottom(), update.as_ref(), self.foot_cards_height());
        // DmNav: the same sidebar a DM shows (main.rs `dm_nav`), the Caixa de entrada selected
        self.dm_nav(ui, egui::Rect::from_min_max(side.min, pos2(side.right(), foot.top() - 8.0)), None, p);
        let (row, account) = home_foot(ui, foot, "home_update_row", &self.me, update.as_ref(), p);
        if account {
            self.open_settings();
        }
        self.foot_cards(ui, foot.left(), foot.right(), foot.top() + update_space(update.as_ref()), p);
        if let Some((rect, clicked)) = row {
            self.hits.insert("update_row".into(), rect);
            if let Some(id) = clicked {
                self.foot_update_click(&id);
            }
        }
        // the bar: the search (opens ⌘K)
        let bar = egui::Rect::from_min_max(pos2(side.right(), full.top()), pos2(full.right(), full.top() + 52.0));
        painter.hline(bar.x_range(), bar.bottom(), Stroke::new(1.0, p.border));
        let sf = egui::Rect::from_min_size(pos2(bar.left() + 20.0, bar.center().y - 16.0), vec2(320.0, 32.0));
        let sr = ui.interact(sf, egui::Id::new("home_search"), Sense::click()).on_hover_cursor(egui::CursorIcon::Text);
        painter.rect_filled(sf, radius::CONTROL, p.muted);
        icons::paint(&painter, egui::Rect::from_center_size(pos2(sf.left() + 18.0, sf.center().y), Vec2::splat(16.0)), Icon::Search, 16.0, p.muted_fg);
        painter.text(pos2(sf.left() + 32.0, sf.center().y), Align2::LEFT_CENTER, tr("Buscar salas, conversas e arquivos…"), FontId::proportional(14.0), p.muted_fg);
        if sr.clicked() {
            self.nav.search.open();
        }
        // the column: the ask box over the Inbox's tabs and list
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
        // the tabs' row (web h-11, under the 92 px header), its rule across the column
        let tabs = egui::Rect::from_min_max(pos2(col.left(), bar.bottom() + 92.0), pos2(col.right(), bar.bottom() + 136.0));
        painter.hline(col.left() - 16.0..=col.right(), tabs.bottom(), Stroke::new(1.0, p.border));
        let list = egui::Rect::from_min_max(pos2(col.left() - 8.0, tabs.bottom() + 12.0), pos2(col.right() - 8.0, col.bottom()));
        let right = egui::Rect::from_min_max(pos2(col.right(), bar.bottom()), full.max);
        self.hits.insert("home_list".into(), list);
        if self.live || self.inbox.demo {
            self.inbox_home(ui, tabs, list, right, p);
        } else {
            self.rooms_home(ui, tabs, list, right, p);
        }
        if let Some(n) = &self.nav.notice {
            painter.text(pos2(col.left(), col.bottom() - 20.0), Align2::LEFT_CENTER, n, FontId::proportional(13.0), p.muted_fg);
        }
    }

    /// Without a person session (the CLI only): "Pra você" is the rooms with news, and the right asks you to sign in.
    fn rooms_home(&mut self, ui: &mut egui::Ui, tabs: egui::Rect, list: egui::Rect, right: egui::Rect, p: &Palette) {
        let painter = ui.painter().clone();
        let g = painter.layout_no_wrap(tr("Pra você").into(), semibold(14.0), p.foreground);
        let tw = g.size().x;
        painter.galley(pos2(tabs.left(), tabs.center().y - g.size().y / 2.0), g, p.foreground);
        painter.hline(tabs.left()..=tabs.left() + tw, tabs.bottom() - 1.0, Stroke::new(2.0, p.foreground));
        let fresh: Vec<_> = self.rooms.iter().filter(|r| r.new_messages > 0).cloned().collect();
        let mut lui = ui.new_child(egui::UiBuilder::new().id_salt("home_list").max_rect(list));
        lui.set_clip_rect(list);
        egui::ScrollArea::vertical().id_salt("home_scroll").auto_shrink(false).show(&mut lui, |ui| {
            for room in &fresh {
                let (row, resp) = ui.allocate_exact_size(vec2(list.width(), 48.0), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(row, radius::CONTROL, p.accent);
                }
                crate::avatar::paint_room(ui.ctx(), ui.painter(), egui::Rect::from_center_size(pos2(row.left() + 24.0, row.center().y), Vec2::splat(32.0)), &room.title, 9.0, room.icon.map(|v| (room.room_id.as_str(), v)));
                ui.painter().text(pos2(row.left() + 50.0, row.center().y), Align2::LEFT_CENTER, &room.title, semibold(14.0), p.foreground);
                let label = trf("{n} novas", &[("n", &room.new_messages.to_string())]);
                ui.painter().text(pos2(row.right() - 10.0, row.center().y), Align2::RIGHT_CENTER, label, FontId::proportional(12.0), p.muted_fg);
                self.hits.entry("home_room".into()).or_insert(row);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.open_room(&room.room_id);
                }
            }
        });
        if right.width() > 200.0 {
            painter.text(right.center() - vec2(0.0, 40.0), Align2::CENTER_CENTER, tr("Nada esperando você"), semibold(14.0), p.foreground);
            let mut job = egui::text::LayoutJob::simple(tr("Mande algo na caixa acima. Quando alguém precisar de você, aparece aqui.").into(), FontId::proportional(14.0), p.muted_fg, 260.0);
            job.halign = egui::Align::Center;
            let g = ui.fonts_mut(|f| f.layout_job(job));
            painter.galley(pos2(right.center().x, right.center().y - 24.0), g, p.muted_fg);
            // the Inbox (asks, mentions, tasks) is read as the person: sign in to see it
            let label = if self.login.waiting { tr("Continue no navegador para entrar…") } else { tr("Entrar para ver sua Inbox") };
            let g = painter.layout_no_wrap(label.into(), semibold(14.0), p.primary_fg);
            let b = egui::Rect::from_center_size(right.center() + vec2(0.0, 40.0), vec2(g.size().x + 32.0, 36.0));
            let br = ui.interact(b, egui::Id::new("home_login"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            painter.rect_filled(b, radius::MD, if br.hovered() { crate::theme::mix(p.primary, p.background, 0.15) } else { p.primary });
            painter.galley(b.center() - g.size() / 2.0, g, p.primary_fg);
            self.hits.insert("home_login".into(), b);
            if br.clicked() && !self.login.waiting {
                (self.login.waiting, self.login.error) = (true, None);
                self.tx.send(Cmd::Login).ok();
            }
        }
    }

    /// The Inbox's one list (Pamela's v2, no tabs: "Você" pinned, the requests with their verbs, the rest), the
    /// briefing on the right while nothing is open (else the open item) and the Undo toast.
    fn inbox_home(&mut self, ui: &mut egui::Ui, tabs: egui::Rect, list: egui::Rect, right: egui::Rect, p: &Palette) {
        let painter = ui.painter().clone();
        let lists = self.inbox.lists();
        let who = self.inbox.data.as_ref().map(|d| d.who.clone()).unwrap_or_default();
        // every row (the briefing's, and what can be open), and the ones the filter shows (what j/k walk)
        let all = self.inbox.all_rows();
        self.inbox.hold(&all);
        let rows = self.inbox.shown(&all);
        let known = self.inbox.known(&all);
        // the list's header where the tabs were: its name (the web's "Conversas" header; no count: the red number is
        // the sidebar's Caixa de entrada, the unread conversations)
        let g = painter.layout_no_wrap(tr("Caixa de entrada").into(), semibold(14.0), p.foreground);
        let mut x = tabs.left() + g.size().x + 12.0;
        painter.galley(pos2(tabs.left(), tabs.center().y - g.size().y / 2.0), g, p.foreground);
        self.hits.insert("home_list_head".into(), tabs);
        // x's picks (web data-inbox-selection, ml-auto before ⋯): "{n} selecionados" and "Resolver selecionados". When
        // the row has no room, it does as the web's flex row: the text wraps to its longest word right after the tabs
        // and the button and ⋯ run past the column.
        let order: Vec<inbox::Card> = rows.iter().map(|r| r.card.clone()).collect();
        self.inbox.place_cursor(&order);
        let picked = self.inbox.picked(&order);
        let mut more_x = tabs.right() - 48.0;
        // the filter, beside the title; x's picks take its place while there are some (the row has no room for both)
        let mut menu = false;
        if picked.is_empty() {
            let f = filter_menu(ui, pos2(x - 4.0, tabs.center().y), self.inbox.filter);
            self.hits.insert("home_filter".into(), f.rect);
            for (filter, r) in f.items {
                self.hits.insert(format!("home_filter_{filter:?}").to_lowercase(), r);
            }
            menu = f.open;
            x = f.rect.right() + 12.0;
            if let Some(filter) = f.picked {
                self.inbox.set_filter(filter);
                ui.ctx().request_repaint(); // the list changes on the next frame
            }
        }
        let tnow = std::time::Instant::now();
        if self.inbox.ask_done(tnow) {
            self.tx.send(Cmd::InboxDone).ok();
        } else if let Some(left) = self.inbox.done_left(tnow) {
            ui.ctx().request_repaint_after(left);
        }
        if !picked.is_empty() {
            let b = Button::new(tr("Resolver selecionados")).variant(Variant::Ghost).size(ButtonSize::Sm);
            let bs = b.measure(ui);
            let text = trf("{n} selecionados", &[("n", &picked.len().to_string())]);
            let one = painter.layout_no_wrap(text.clone(), FontId::proportional(14.0), p.muted_fg).size().x;
            let fits = x + one + 4.0 + bs.x <= more_x;
            let wrap = if fits {
                one + 1.0
            } else {
                text.split(' ').map(|w| painter.layout_no_wrap(w.to_string(), FontId::proportional(14.0), p.muted_fg).size().x).fold(0.0, f32::max) + 1.0
            };
            let g = ui.fonts_mut(|f| f.layout_job(egui::text::LayoutJob::simple(text, FontId::proportional(14.0), p.muted_fg, wrap)));
            let tx = if fits { more_x - bs.x - 4.0 - g.size().x } else { x };
            painter.galley(pos2(tx, tabs.center().y - g.size().y / 2.0), g.clone(), p.muted_fg);
            let br = egui::Rect::from_min_size(pos2(tx + g.size().x + 4.0, tabs.center().y - bs.y / 2.0), bs);
            more_x = br.right();
            let resp = ui.put(br, b);
            self.hits.insert("home_resolve_picked".into(), br);
            if resp.clicked() {
                self.done(picked, &order);
            }
        }
        // ⋯ "Mais ações" at the row's end (web data-home-reply-menu): "Resolver todos os pedidos (n)"
        let more = egui::Rect::from_min_size(pos2(more_x, tabs.center().y - 16.0), Vec2::splat(32.0));
        let mr = ui.interact(more, egui::Id::new("home_more"), Sense::click()).ds_tooltip(tr("Mais ações")).on_hover_cursor(egui::CursorIcon::PointingHand);
        let held = crate::ds::menu::is_open(ui.ctx(), mr.id) || std::env::var_os("DECO_HOME_MENU").is_some();
        if mr.hovered() || held {
            painter.rect_filled(more, radius::MD, p.accent);
        }
        icons::paint(&painter, more, Icon::MoreH, 15.0, if mr.hovered() || held { p.foreground } else { p.muted_fg });
        self.hits.insert("home_more".into(), more);
        // everything ✓ clears on Pra você's rows, not only the asks (inbox::resolve_all); n: the rows it empties
        let (everything, emptied) = inbox::resolve_all(&lists.foryou);
        let hits = &mut self.hits;
        let resolve = crate::ds::menu::Dropdown::new(&mr)
            .align(crate::ds::float::Align::End)
            .width(224.0)
            .open(std::env::var_os("DECO_HOME_MENU").is_some())
            .show(|m| {
                let label = if emptied == 0 { tr("Resolver todos os pedidos").to_string() } else { trf("Resolver todos os pedidos ({n})", &[("n", &emptied.to_string())]) };
                let item = m.item(Item::new(label).icon(Icon::CircleCheck).enabled(emptied > 0));
                hits.insert("home_resolve_all".into(), item.rect);
                item.clicked()
            })
            .unwrap_or(false);
        if resolve {
            let now = std::time::Instant::now();
            if let Some(items) = self.inbox.resolve_later(everything, now) {
                self.resolve_send(items);
            }
        }
        // the keys (web HomeDesk `keys`), with nothing focused: j/k (↓/↑) move the cursor, Enter / o open its item,
        // r too (its reply comes with the workspace), e resolves the picked asks (else the cursor's), x picks an ask,
        // ? shows the hints, Esc hides them, then closes the open item
        let keys = !menu && !self.nav.search.open && self.nav.dialog.is_none() && ui.ctx().memory(|m| m.focused().is_none());
        if keys {
            let k = |i: &mut egui::InputState, key| i.consume_key(egui::Modifiers::NONE, key);
            let (down, up, enter, reply, e, x, esc, hint) = ui.input_mut(|i| {
                let hint = i.events.iter().any(|ev| matches!(ev, egui::Event::Text(t) if t == "?"));
                (
                    k(i, egui::Key::J) || k(i, egui::Key::ArrowDown),
                    k(i, egui::Key::K) || k(i, egui::Key::ArrowUp),
                    k(i, egui::Key::Enter) || k(i, egui::Key::O),
                    k(i, egui::Key::R),
                    k(i, egui::Key::E),
                    k(i, egui::Key::X),
                    k(i, egui::Key::Escape),
                    hint,
                )
            });
            if hint {
                self.inbox.hints = !self.inbox.hints;
            } else if esc && self.inbox.hints {
                self.inbox.hints = false;
            } else if esc && self.work.asking {
                let q = self.inbox.current(&order).and_then(crate::workspace::question).map(|q| q.0);
                self.work.type_answer(q); // web ComposerAsk: Esc writes
            } else if esc {
                // back to the briefing (Pamela's v2: Esc and ⌘[ go back there)
                self.inbox.closed = true;
            }
            if down || up {
                self.inbox.step(&order, down);
            }
            // e on nothing picked by the keyboard: the item open on the right (what you are reading is what e takes)
            let on = self.inbox.current(&order).cloned().or_else(|| if e { self.inbox.open(&known).filter(|c| known.iter().any(|o| o.key == c.key)).cloned() } else { None });
            if let Some(c) = on {
                if (enter || reply) && c.key == inbox::YOU {
                    // the pinned "Você" with nothing of its own: your DM opens
                    self.open_card(&c);
                    return;
                }
                if enter || reply {
                    self.inbox.choose(&known, &c.key);
                    self.inbox.ring = true;
                }
                // r: its thread's composer takes the keyboard (web focusComposer)
                if reply {
                    self.work.focus();
                }
                if e {
                    let picked = self.inbox.picked(&order);
                    self.done(if picked.is_empty() { vec![c.clone()] } else { picked }, &order);
                }
                if x {
                    self.inbox.toggle(&c);
                }
            }
        }
        let open = self.inbox.open(&known).cloned();
        self.inbox.keep(open.as_ref(), &known);
        let now = crate::live_ui::now_ms() as f64;
        // the briefing first (nothing open): what its buttons and names point at lights its row in the list below
        let mut brief: Option<inbox::Card> = None;
        if open.is_none() && self.inbox.data.is_some() && right.width() > 200.0 {
            brief = self.briefing(ui, right, &all, p);
        } else {
            self.inbox.light = None;
        }
        // the list
        let mut lui = ui.new_child(egui::UiBuilder::new().id_salt("home_list").max_rect(list));
        lui.set_clip_rect(list);
        let mut picked: Option<inbox::Card> = None;
        let mut leave: Option<inbox::Card> = None;
        let mut check: Option<inbox::Card> = None;
        egui::ScrollArea::vertical().id_salt(("home_scroll", self.inbox.filter)).auto_shrink(false).show(&mut lui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if self.inbox.failed {
                notice_line(ui, tr("Não deu pra resolver agora. Tente de novo."), p);
            }
            if self.inbox.data.is_none() && self.inbox.error.is_some() {
                notice_line(ui, tr("Não foi possível carregar a caixa de entrada."), p);
                if button(ui, tr("Tentar de novo"), false, p).clicked() {
                    self.tx.send(Cmd::Home(true)).ok();
                }
                return;
            }
            if self.inbox.data.is_none() {
                loading_rows(ui, list.width(), p);
                return;
            }
            let mut section = None;
            for (i, row) in rows.iter().enumerate() {
                let c = &row.card;
                // a line between the list's parts (pinned, requests, the rest)
                if section.is_some_and(|s| s != row.section) {
                    let (r, _) = ui.allocate_exact_size(vec2(list.width(), 9.0), Sense::hover());
                    ui.painter().hline(r.left() + 8.0..=r.right() - 8.0, r.center().y, Stroke::new(1.0, p.border));
                }
                section = Some(row.section);
                let selected = open.as_ref().is_some_and(|o| o.key == c.key);
                let req = row.request.as_ref();
                // ✓'d: the row folds away (web data-leaving: grid-rows 1fr → 0fr, opacity 1 → 0, 200 ms ease-out)
                let fold = self.inbox.fold(&c.key, tnow).map(|t| 1.0 - (1.0 - t).powi(3));
                let hit = match fold {
                    Some(t) => {
                        ui.ctx().request_repaint();
                        ui.scope(|ui| {
                            ui.multiply_opacity(1.0 - t);
                            let h = 62.0 * (1.0 - t);
                            let clip = ui.clip_rect().intersect(egui::Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), h)));
                            ui.set_clip_rect(clip);
                            self.inbox_card(ui, i, c, req, selected, h, &who, now, p)
                        })
                        .inner
                    }
                    None => self.inbox_card(ui, i, c, req, selected, 62.0, &who, now, p),
                };
                match hit {
                    CardHit::Open => picked = Some(c.clone()),
                    CardHit::Leave => leave = Some(c.clone()),
                    CardHit::Check => check = Some(c.clone()),
                    CardHit::None => {}
                }
            }
            let filter = self.inbox.filter;
            if filter == inbox::Filter::Done && self.inbox.done_threads.is_none() {
                if self.inbox.done_error.is_none() {
                    loading_rows(ui, list.width(), p);
                    return;
                }
                notice_line(ui, tr("Não foi possível carregar as concluídas."), p);
                if button(ui, tr("Tentar de novo"), false, p).clicked() {
                    self.inbox.retry_done();
                }
                return;
            }
            if rows.iter().all(|r| r.section == inbox::Section::Pinned && !(filter == inbox::Filter::Pending && inbox::waits_on_you(r))) {
                empty_list(ui, filter, p);
            } else if filter == inbox::Filter::Done && self.inbox.done_threads.as_ref().is_some_and(|d| d.len() >= inbox::DONE_MAX) {
                // the server gives no more than these
                notice_line(ui, &trf("As {n} concluídas mais recentes", &[("n", &inbox::DONE_MAX.to_string())]), p);
            }
            // (Pending needs no other page: the first one has every thread that waits on you, whatever its age)
            if filter != inbox::Filter::All {
                return;
            }
            // more threads on the server: the list's foot (a loading row) asks for the next page as it comes into view
            // (web ThreadInbox `nearEnd` → inbox.ts loadMore), once per cursor
            if let Some(next) = self.inbox.data.as_ref().and_then(|d| d.next.clone()) {
                let (r, _) = ui.allocate_exact_size(vec2(list.width(), 62.0), Sense::hover());
                ui.painter().circle_filled(pos2(r.left() + 26.0, r.top() + 20.0), 12.0, p.muted);
                ui.painter().rect_filled(egui::Rect::from_min_size(pos2(r.left() + 52.0, r.top() + 13.0), vec2((r.width() - 64.0) * 0.4, 14.0)), 4.0, p.muted);
                ui.painter().rect_filled(egui::Rect::from_min_size(pos2(r.left() + 52.0, r.top() + 35.0), vec2((r.width() - 64.0) * 0.75, 14.0)), 4.0, p.muted);
                self.hits.insert("home_list_more".into(), r);
                if ui.is_rect_visible(r) && self.inbox.asked_more.as_ref() != Some(&next) && !self.inbox.demo {
                    self.inbox.asked_more = Some(next.clone());
                    self.tx.send(Cmd::InboxMore(next)).ok();
                }
            }
        });
        if let Some(c) = brief.clone() {
            picked = Some(c);
        }
        if let Some(c) = check {
            self.done(vec![c], &order);
        } else if let Some(c) = leave {
            self.open_card(&c);
            return;
        } else if let Some(c) = picked {
            if c.key == inbox::YOU {
                self.open_card(&c);
                return;
            }
            self.inbox.choose(&known, &c.key);
        }
        // the right: the item open (the briefing, drawn above, when nothing is)
        if right.width() > 200.0 {
            match &open {
                Some(c) if self.live && !self.inbox.demo => self.workspace(ui, right, c, p),
                Some(c) => self.inbox_detail(ui, right, c, &who, now, p),
                None => {}
            }
        }
        // the Undo toast (web data-inbox-undo), at the bottom of the home
        let n = self.inbox.undoing();
        if n > 0 {
            // the HomeDesk section: the list and the item beside it (not the sidebar)
            let full = egui::Rect::from_min_max(pos2(list.left() - 8.0, ui.max_rect().top()), pos2(right.right(), ui.max_rect().bottom()));
            let text = if n == 1 { tr("1 pedido resolvido").to_string() } else { trf("{n} pedidos resolvidos", &[("n", &n.to_string())]) };
            let g = painter.layout_no_wrap(text, FontId::proportional(14.0), p.background);
            let u = painter.layout_no_wrap(tr("Desfazer").into(), semibold(14.0), p.background);
            let w = 16.0 + 14.0 + 8.0 + g.size().x + 12.0 + u.size().x + 20.0 + 8.0;
            let toast = egui::Rect::from_center_size(pos2(full.center().x, full.bottom() - 40.0 - 22.0), vec2(w, 44.0));
            painter.rect_filled(toast.translate(vec2(0.0, 4.0)), radius::CONTROL, Color32::from_black_alpha(40));
            painter.rect_filled(toast, radius::CONTROL, p.foreground);
            icons::paint(&painter, egui::Rect::from_center_size(pos2(toast.left() + 23.0, toast.center().y), Vec2::splat(14.0)), Icon::CircleCheck, 14.0, p.background);
            painter.galley(pos2(toast.left() + 38.0, toast.center().y - g.size().y / 2.0), g, p.background);
            let ub = egui::Rect::from_min_max(pos2(toast.right() - 8.0 - u.size().x - 20.0, toast.top() + 8.0), pos2(toast.right() - 8.0, toast.bottom() - 8.0));
            let ur = ui.interact(ub, egui::Id::new("inbox_undo"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if ur.hovered() {
                painter.rect_filled(ub, radius::SM, p.background.gamma_multiply(0.15));
            }
            painter.galley(ub.center() - u.size() / 2.0, u, p.background);
            self.hits.insert("inbox_undo".into(), ub);
            if ur.clicked() {
                self.inbox.undo();
            }
        } else if let Some(text) = self.inbox.notice(std::time::Instant::now()) {
            // a notice (web data-inbox-notice): "Tarefa aprovada", "Resposta enviada"…, 2.4 s
            // the HomeDesk section: the list and the item beside it (not the sidebar)
            let full = egui::Rect::from_min_max(pos2(list.left() - 8.0, ui.max_rect().top()), pos2(right.right(), ui.max_rect().bottom()));
            let g = painter.layout_no_wrap(text.to_string(), FontId::proportional(14.0), p.background);
            let w = 16.0 + 14.0 + 8.0 + g.size().x + 16.0;
            let toast = egui::Rect::from_center_size(pos2(full.center().x, full.bottom() - 40.0 - 20.0), vec2(w, 40.0));
            painter.rect_filled(toast.translate(vec2(0.0, 4.0)), radius::CONTROL, Color32::from_black_alpha(40));
            painter.rect_filled(toast, radius::CONTROL, p.foreground);
            icons::paint(&painter, egui::Rect::from_center_size(pos2(toast.left() + 23.0, toast.center().y), Vec2::splat(14.0)), Icon::CircleCheck, 14.0, p.background);
            painter.galley(pos2(toast.left() + 38.0, toast.center().y - g.size().y / 2.0), g, p.background);
            self.hits.insert("inbox_notice".into(), toast);
        }
        // ?: the key hints along the home's bottom (web data-home-hints)
        if self.inbox.hints {
            // the HomeDesk section: the list and the item beside it (not the sidebar)
            let full = egui::Rect::from_min_max(pos2(list.left() - 8.0, ui.max_rect().top()), pos2(right.right(), ui.max_rect().bottom()));
            let bar = egui::Rect::from_min_max(pos2(full.left(), full.bottom() - 37.0), full.max);
            painter.rect_filled(bar, 0.0, p.background);
            painter.hline(bar.x_range(), bar.top(), Stroke::new(1.0, p.border));
            painter.text(bar.center(), Align2::CENTER_CENTER, tr("j/k mover · Enter abrir a tarefa · Esc fechar · r responder · e resolver · x selecionar"), FontId::proportional(14.0), p.muted_fg);
            self.hits.insert("home_hints".into(), bar);
        }
    }

    /// The briefing (web HomeBriefing.svelte, briefing.rs): with nothing open, right of the list: the date line, a title
    /// from the phrase bank, at most two sentences and at most three buttons (the first filled), "+N marcados na lista",
    /// then the keys. It does not repeat the list: a button or a thread's name lights its row there (`Inbox::light`)
    /// while the pointer or the focus is on it, and opens it (the card returned). With no request: the cube on its
    /// tile, a zero title and "Nada te esperando…".
    fn briefing(&mut self, ui: &mut egui::Ui, right: egui::Rect, rows: &[inbox::Row], p: &Palette) -> Option<inbox::Card> {
        use crate::briefing as b;
        use crate::ds::{self, weight};
        use chrono::{Datelike, Timelike};
        let painter = ui.painter().clone();
        let en = crate::i18n::english();
        let requests = inbox::list_requests(rows);
        let local = chrono::Local::now();
        let (hour, date) = (local.hour(), local.date_naive());
        let reqs: Vec<&b::Request> = requests.iter().filter_map(|r| r.request.as_ref()).collect();
        let ctx = b::context(&reqs, crate::live_ui::now_ms() as f64, hour, date.weekday().num_days_from_sunday());
        let title = b::title(&ctx, en, b::local_day(date));
        let summary: Vec<b::Sentence> = if requests.is_empty() {
            vec![vec![b::Part { text: tr("Nada te esperando. O que anda sem você fica em Todas.").into(), key: None }]]
        } else {
            let items: Vec<b::Item> = requests
                .iter()
                .map(|r| b::Item { key: r.card.key.clone(), request: r.request.clone().expect("a request"), title: inbox::row_title(&r.card) })
                .collect();
            b::summary(&items, en)
        };
        let buttons: Vec<&inbox::Row> = requests.iter().take(b::BUTTONS).copied().collect();
        let more = requests.len().saturating_sub(b::BUTTONS);
        // the column: 540 wide at most, centred in the right side (web max-w-[540px], px-10 py-14, centred)
        let w = (right.width() - 80.0).min(540.0);
        let x = right.center().x - w / 2.0;
        let wrap = |text: egui::text::LayoutJob| ui.fonts_mut(|f| f.layout_job(text));
        // the date line: the sky's icon, then "Sexta, 11 de dezembro" (text-sm, muted)
        let date_g = painter.layout_no_wrap(b::date_line(date, en), ds::body(weight::REGULAR), p.muted_fg);
        // the title: 32/40, font-medium (Rafael's list of sizes: the briefing's title, as the web's text-[2rem])
        let mut tj = egui::text::LayoutJob::single_section(title.text.clone(), egui::TextFormat { font_id: ds::font(32.0, weight::MEDIUM), color: p.foreground, line_height: Some(40.0), ..Default::default() });
        tj.wrap.max_width = w;
        let title_g = wrap(tj);
        // the summary: 17/28 muted, the threads' names in the foreground, underlined, each a link to its row
        let mut sj = egui::text::LayoutJob { wrap: egui::text::TextWrapping { max_width: w, ..Default::default() }, ..Default::default() };
        // the links' characters (start, end) in the laid-out text, with their row's key
        let mut links: Vec<(usize, usize, String)> = vec![];
        let mut chars = 0usize;
        for (i, sentence) in summary.iter().enumerate() {
            let fmt = |color: Color32, under: Option<Color32>| egui::TextFormat {
                font_id: ds::font(17.0, weight::REGULAR),
                color,
                line_height: Some(28.0),
                underline: under.map_or(Stroke::NONE, |c| Stroke::new(1.0, c)),
                ..Default::default()
            };
            if i > 0 {
                sj.append(" ", 0.0, fmt(p.muted_fg, None));
                chars += 1;
            }
            for part in sentence {
                let n = part.text.chars().count();
                match &part.key {
                    Some(k) => {
                        let on = self.inbox.light.as_deref() == Some(k.as_str());
                        links.push((chars, chars + n, k.clone()));
                        sj.append(&part.text, 0.0, fmt(p.foreground, Some(if on { p.foreground } else { p.border })));
                    }
                    None => sj.append(&part.text, 0.0, fmt(p.muted_fg, None)),
                }
                chars += n;
            }
        }
        let summary_g = (!summary.is_empty()).then(|| wrap(sj));
        // the buttons: "<verb> <place>", h-10 pills, the first filled (web data-briefing-action)
        let label = |row: &inbox::Row, first: bool| {
            let verb = tr(row.request.as_ref().map_or("Responder", |r| r.verb));
            let v = painter.layout_no_wrap(verb.into(), ds::body(weight::MEDIUM), if first { p.primary_fg } else { p.foreground });
            let mut pj = egui::text::LayoutJob::simple_singleline(inbox::row_place(&row.card), ds::body(weight::REGULAR), if first { p.primary_fg.gamma_multiply(0.8) } else { p.muted_fg });
            pj.wrap = egui::text::TextWrapping::truncate_at_width((w - 32.0 - 8.0 - v.size().x).max(24.0));
            (v, ui.fonts_mut(|f| f.layout_job(pj)))
        };
        let labels: Vec<_> = buttons.iter().enumerate().map(|(i, r)| label(r, i == 0)).collect();
        // the buttons wrap as the web's flex-wrap
        let mut places: Vec<egui::Rect> = vec![];
        let (mut bx, mut by) = (0.0f32, 0.0f32);
        for (v, pl) in &labels {
            let bw = (16.0 + v.size().x + 8.0 + pl.size().x + 16.0).min(w);
            if bx > 0.0 && bx + bw > w {
                (bx, by) = (0.0, by + 48.0);
            }
            places.push(egui::Rect::from_min_size(pos2(bx, by), vec2(bw, 40.0)));
            bx += bw + 8.0;
        }
        let buttons_h = if places.is_empty() { 0.0 } else { by + 40.0 };
        // heights, to centre the whole column
        let zero = requests.is_empty();
        let tile = 56.0;
        let mut h = 20.0 + 8.0 + title_g.size().y;
        if zero {
            h += tile + 20.0;
        }
        if let Some(g) = &summary_g {
            h += 12.0 + g.size().y;
        }
        h += if zero { 20.0 + 20.0 } else { 24.0 + buttons_h + if more > 0 { 16.0 + 20.0 } else { 0.0 } };
        h += 48.0 + 18.0;
        let mut y = (right.center().y - h / 2.0).max(right.top() + 56.0);
        let mut out = None;
        let mut light: Option<String> = None;
        if zero {
            // the cube on the brand's tint (web data-briefing-zero: size-14 rounded-2xl bg-brand-lime-tint, VibeCube)
            let r = egui::Rect::from_min_size(pos2(x, y), Vec2::splat(tile));
            painter.rect_filled(r, 16.0, crate::theme::mix(p.background, p.brand, 0.22));
            painter.add(crate::cube::callback(egui::Rect::from_center_size(r.center(), Vec2::splat(40.0)), &crate::cube::Spin::default(), ui.visuals().dark_mode));
            self.hits.insert("briefing_zero".into(), r);
            y += tile + 20.0;
        }
        let (icon, tint) = match b::sky(hour) {
            b::Sky::Sun => (Icon::Sun, crate::theme::mix(p.warning, p.foreground, 0.15)),
            b::Sky::Sunset => (Icon::Sunset, p.warning),
            b::Sky::Moon => (Icon::Moon, p.purple_text),
        };
        icons::paint(&painter, egui::Rect::from_center_size(pos2(x + 8.0, y + 10.0), Vec2::splat(16.0)), icon, 16.0, tint);
        painter.galley(ds::text_pos(x + 24.0, y + 10.0, &date_g), date_g.clone(), p.muted_fg);
        self.hits.insert("briefing_date".into(), egui::Rect::from_min_size(pos2(x, y), vec2(24.0 + date_g.size().x, 20.0)));
        y += 20.0 + 8.0;
        let title_r = egui::Rect::from_min_size(pos2(x, y), title_g.size());
        painter.galley(title_r.min, title_g.clone(), p.foreground);
        self.hits.insert("briefing_title".into(), title_r);
        y += title_g.size().y;
        if let Some(g) = summary_g {
            y += 12.0;
            let at = pos2(x, y);
            painter.galley(at, g.clone(), p.muted_fg);
            self.hits.insert("briefing_summary".into(), egui::Rect::from_min_size(at, g.size()));
            // each name's boxes (a name may wrap: one box per line), hover/click lights and opens its row
            for (n, (from, to, key)) in links.iter().enumerate() {
                // one box per line the name runs on: each character's span, from its cursor to the next one's
                let mut boxes: Vec<egui::Rect> = vec![];
                for c in *from..*to {
                    let (a, b) = (g.pos_from_cursor(egui::text::CCursor::new(c)), g.pos_from_cursor(egui::text::CCursor::new(c + 1)));
                    if (a.top() - b.top()).abs() > 1.0 {
                        continue;
                    }
                    let r = egui::Rect::from_min_max(a.min, pos2(b.max.x, a.max.y)).translate(at.to_vec2());
                    match boxes.last_mut() {
                        Some(last) if (last.top() - r.top()).abs() < 1.0 => *last = last.union(r),
                        _ => boxes.push(r),
                    }
                }
                for (j, r) in boxes.iter().enumerate() {
                    let resp = ui.interact(*r, egui::Id::new(("briefing_name", key, j)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if j == 0 {
                        self.hits.insert(format!("briefing_name_{n}"), *r);
                    }
                    if resp.hovered() || resp.has_focus() {
                        light = Some(key.clone());
                    }
                    if resp.clicked() {
                        out = rows.iter().find(|r| &r.card.key == key).map(|r| r.card.clone());
                    }
                }
            }
            y += g.size().y;
        }
        if zero {
            y += 20.0;
            let g = painter.layout_no_wrap(tr("Se chegar algo, aparece aqui.").into(), ds::body(weight::REGULAR), p.muted_fg);
            painter.galley(ds::text_pos(x, y + 10.0, &g), g, p.muted_fg);
            y += 20.0;
        } else {
            y += 24.0;
            for (i, ((row, (v, pl)), place)) in buttons.iter().zip(labels).zip(&places).enumerate() {
                let r = place.translate(vec2(x, y));
                let resp = ui.interact(r, egui::Id::new(("briefing_action", &row.card.key)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                let hover = resp.hovered();
                if i == 0 {
                    painter.rect_filled(r, r.height() / 2.0, if hover { ds::colors(ui.ctx()).primary_hover } else { p.primary });
                } else {
                    painter.rect_filled(r, r.height() / 2.0, if hover { p.muted } else { p.background });
                    painter.rect_stroke(r, r.height() / 2.0, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                }
                if resp.has_focus() {
                    crate::ds::elevation::focus_ring(&painter, r.expand(2.0), r.height() / 2.0 + 2.0, ds::colors(ui.ctx()).ring);
                }
                let vx = r.left() + 16.0;
                painter.galley(ds::text_pos(vx, r.center().y, &v), v.clone(), p.foreground);
                painter.galley(ds::text_pos(vx + v.size().x + 8.0, r.center().y, &pl), pl, p.muted_fg);
                self.hits.insert(format!("briefing_action_{i}"), r);
                if hover || resp.has_focus() {
                    light = Some(row.card.key.clone());
                }
                if resp.clicked() {
                    out = Some(row.card.clone());
                }
            }
            y += buttons_h;
            if more > 0 {
                y += 16.0;
                let text = if more == 1 { tr("+1 marcado na lista").to_string() } else { trf("+{n} marcados na lista", &[("n", &more.to_string())]) };
                painter.circle_filled(pos2(x + 4.0, y + 10.0), 4.0, p.special);
                let g = painter.layout_no_wrap(text, ds::body(weight::REGULAR), p.muted_fg);
                self.hits.insert("briefing_more".into(), egui::Rect::from_min_size(pos2(x, y), vec2(16.0 + g.size().x, 20.0)));
                painter.galley(ds::text_pos(x + 16.0, y + 10.0, &g), g, p.muted_fg);
                y += 20.0;
            }
        }
        // the keys (web data-briefing-keys): J K anda na lista · ↵ abre · Esc volta pra cá
        y += 48.0;
        let mut kx = x;
        let kbd = |kx: &mut f32, k: &str| {
            let g = painter.layout_no_wrap(k.into(), ds::font(11.0, weight::REGULAR), p.muted_fg);
            let r = egui::Rect::from_min_size(pos2(*kx, y), vec2(g.size().x + 12.0, 18.0));
            painter.rect_filled(r, 4.0, p.background);
            painter.rect_stroke(r, 4.0, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
            painter.galley(ds::text_pos(r.left() + 6.0, r.center().y, &g), g, p.muted_fg);
            *kx = r.right() + 4.0;
        };
        let word = |kx: &mut f32, t: &str| {
            let g = painter.layout_no_wrap(t.into(), ds::meta(), p.muted_fg);
            painter.galley(ds::text_pos(*kx, y + 9.0, &g), g.clone(), p.muted_fg);
            *kx += g.size().x + 16.0;
        };
        kbd(&mut kx, "J");
        kbd(&mut kx, "K");
        word(&mut kx, tr("anda na lista"));
        kbd(&mut kx, "↵");
        word(&mut kx, tr("abre"));
        kbd(&mut kx, "Esc");
        word(&mut kx, tr("volta pra cá"));
        self.hits.insert("briefing_keys".into(), egui::Rect::from_min_max(pos2(x, y), pos2(kx, y + 18.0)));
        crate::parity::mark(ui, "briefing.title", title_r); // web [data-briefing-title]
        self.inbox.light = light;
        out
    }

    /// One card (web HomeDesk `row`): who (or the task/thread's title), where and when on the first line, what on the
    /// second; ✓ on hover. A click opens it on the right; a double click goes to its room.
    #[allow(clippy::too_many_arguments)]
    fn inbox_card(&mut self, ui: &mut egui::Ui, i: usize, c: &inbox::Card, req: Option<&crate::briefing::Request>, selected: bool, height: f32, who: &inbox::Who, now: f64, p: &Palette) -> CardHit {
        let fresh = self.inbox.last_visit.is_some_and(|v| c.ts > v);
        // a row folding away (height < 62) takes no pointer (web pointer-events-none)
        let leaving = height < 62.0;
        let (alloc, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), if leaving { Sense::hover() } else { Sense::click() });
        let row = egui::Rect::from_min_size(alloc.min, vec2(alloc.width(), 62.0));
        if i < 8 && !leaving {
            self.hits.insert(format!("home_card_{i}"), row);
        }
        let painter = ui.painter();
        let check = egui::Rect::from_min_size(pos2(row.right() - 32.0, row.top() + 8.0), Vec2::splat(24.0));
        // ✓ on every row but a task's (its face is its Concluir); an open thread's is Concluir too
        // a thread of the one list (/api/inbox/threads) has none: opening it reads it (web threadInbox.ts, chat#1154)
        let can_check = c.item.is_none() && c.kind != Kind::Task && (c.kind == Kind::Thread || !c.clears().is_empty());
        let hovered = !leaving && (resp.hovered() || ui.rect_contains_pointer(row));
        // the time gives way to ✓ on hover and on the keyboard's row (web group-hover / group-focus-within)
        let focused = !leaving && self.inbox.ring && self.inbox.cursor.as_deref() == Some(c.key.as_str());
        // the keyboard's row takes the hover's fill (no ring: the web's ring-2 is clipped to four corners there, a bug
        // not copied), fading in and out in 120 ms
        let lit = ui.ctx().animate_bool_with_time_and_easing(egui::Id::new(("home_focus", &c.key)), focused, 0.12, egui::emath::easing::cubic_out);
        // a briefing button or name points at it: bg-highlight (web InboxRow `lit`)
        let lit_by_briefing = self.inbox.light.as_deref() == Some(c.key.as_str());
        if selected {
            painter.rect_filled(row, radius::MD, if ui.visuals().dark_mode { Color32::from_gray(46) } else { p.sidebar_accent });
        } else if lit_by_briefing {
            painter.rect_filled(row, radius::MD, p.highlight);
        } else if hovered {
            painter.rect_filled(row, radius::MD, p.muted);
        } else if lit > 0.0 {
            painter.rect_filled(row, radius::MD, p.muted.gamma_multiply(lit));
        }
        // x: the picked ask's bar at the left (web data-inbox-selected: left-0 top-2.5 bottom-2.5 w-0.5)
        if c.kind == Kind::Ask && self.inbox.selected.contains(&c.key) {
            painter.rect_filled(egui::Rect::from_min_max(pos2(row.left(), row.top() + 10.0), pos2(row.left() + 2.0, row.bottom() - 10.0)), 1.0, p.foreground);
        }
        let l1 = row.top() + 20.0;
        // the face (web HomeDesk `face`): a thread's bubble, your Claude's mark, a review's check, @vibe's cube, a person
        let face = egui::Rect::from_center_size(pos2(row.left() + 26.0, l1), Vec2::splat(24.0));
        match c.kind {
            // a thread of the one list: who opened it (web ThreadInbox `avatar`): an agent's mark with the person in
            // the corner, else the person; nobody known, the thread's bubble
            _ if c.item.is_some() => {
                let item = c.item.as_ref().expect("an item");
                match (&item.creator_agent, item.creator.as_deref().filter(|e| !e.is_empty())) {
                    (Some(agent), Some(creator)) => {
                        let (glyph, bg, fg) = crate::theme::agent_glyph(agent.via.as_deref().unwrap_or("claude"));
                        let mark = egui::Rect::from_center_size(face.center(), Vec2::splat(28.0));
                        painter.rect_filled(mark, 8.0, bg);
                        painter.text(mark.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(13.0), fg);
                        let corner = egui::Rect::from_center_size(mark.max - vec2(2.0, 2.0), Vec2::splat(14.0));
                        painter.circle_filled(corner.center(), 8.0, p.background);
                        crate::avatar::paint(ui.ctx(), painter, corner, creator);
                    }
                    (None, Some(creator)) => {
                        crate::avatar::paint(ui.ctx(), painter, face, creator);
                    }
                    _ => icons::paint(painter, face, Icon::MessageCircle, 16.0, p.muted_fg),
                }
            }
            Kind::Thread => icons::paint(painter, face, Icon::MessageCircle, 16.0, p.muted_fg),
            Kind::Task => {}
            Kind::Review => {
                painter.circle_filled(face.center(), 14.0, p.muted);
                icons::paint(painter, face, Icon::CircleCheck, 14.0, p.muted_fg);
            }
            _ if c.your_claude(who) => {
                // web AgentMark: the agent's square in its color, its glyph in white
                let (glyph, bg, fg) = crate::theme::agent_glyph("claude");
                let mark = egui::Rect::from_center_size(face.center(), Vec2::splat(28.0));
                painter.rect_filled(mark, 8.0, bg);
                painter.text(mark.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(13.0), fg);
            }
            _ if c.author == "ai" => {
                painter.rect_filled(face, 8.0, p.foreground);
                painter.text(face.center(), Align2::CENTER_CENTER, "◆", FontId::proportional(11.0), p.background);
            }
            _ if !c.author.is_empty() => {
                crate::avatar::paint(ui.ctx(), painter, face, &c.author);
            }
            _ => {}
        }
        let checking = (hovered || focused) && can_check;
        // the two lines and the row's one red badge (card_lines); the badge's tooltip says what it counts
        if i < 8 && !leaving && lit_by_briefing {
            self.hits.insert("home_lit".into(), row);
        }
        if let Some((r, words)) = card_lines(ui, painter, c, req.map(|r| r.verb), row, fresh, checking, who, now, p) {
            if i < 8 && !leaving {
                self.hits.insert(format!("home_badge_{i}"), r);
            }
            if !leaving && ui.rect_contains_pointer(r) {
                ui.interact(r, egui::Id::new(("home_count", &c.key)), Sense::hover()).ds_tooltip(words);
            }
        }
        // ✓ (web data-inbox-resolve), on the row's hover
        let mut out = CardHit::None;
        if (hovered || focused) && can_check {
            let cr = ui.interact(check, egui::Id::new(("home_check", &c.key)), Sense::click()).ds_tooltip_side(c.done_label(), if matches!(c.kind, inbox::Kind::Task) { tooltip::Side::Right } else { tooltip::Side::Left }, 0.0).on_hover_cursor(egui::CursorIcon::PointingHand);
            if cr.hovered() {
                ui.painter().rect_filled(check, radius::SM, p.background);
            }
            icons::paint(ui.painter(), check, Icon::Check, 14.0, if cr.hovered() { p.foreground } else { p.muted_fg });
            self.hits.insert("home_check".into(), check);
            if cr.clicked() {
                out = CardHit::Check;
            }
        }
        // a task's face is its Concluir (web IconButton data-inbox-resolve: circle, check-circle on hover)
        if c.kind == Kind::Task {
            let b = egui::Rect::from_center_size(face.center(), Vec2::splat(20.0));
            let tr_ = if leaving { None } else { Some(ui.interact(b, egui::Id::new(("home_task_done", &c.key)), Sense::click()).ds_tooltip_side(tr("Concluir"), tooltip::Side::Right, 0.0).on_hover_cursor(egui::CursorIcon::PointingHand)) };
            let on = tr_.as_ref().is_some_and(|r| r.hovered());
            icons::paint(ui.painter(), b, if on { Icon::CircleCheck } else { Icon::Circle }, 18.0, if on { p.foreground } else { p.muted_fg });
            if i < 8 && !leaving {
                self.hits.insert(format!("home_task_done_{i}"), b);
            }
            if tr_.is_some_and(|r| r.clicked()) {
                out = CardHit::Check;
            }
        }
        if matches!(out, CardHit::None) && !leaving {
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.double_clicked() {
                out = CardHit::Leave;
            } else if resp.clicked() {
                out = CardHit::Open;
            }
        }
        out
    }

    /// The item open beside the list (the web's TaskWorkspace, read-only here): its room and thread, "Abrir na sala"
    /// and ✕ on top; who said what, in full; ✓ Ciente under it.
    #[allow(clippy::too_many_arguments)]
    fn inbox_detail(&mut self, ui: &mut egui::Ui, right: egui::Rect, c: &inbox::Card, who: &inbox::Who, now: f64, p: &Palette) {
        let painter = ui.painter().clone();
        let (x, end) = (right.left() + 24.0, right.right() - 20.0);
        // header (92 pt, as high as the ask box): the room's mark and name over the thread; Abrir na sala, ✕
        let head_c = right.top() + 46.0;
        let icon = self.rooms.iter().find(|r| r.room_id == c.book).and_then(|r| r.icon);
        crate::avatar::paint_room(ui.ctx(), &painter, egui::Rect::from_center_size(pos2(x + 16.0, head_c), Vec2::splat(32.0)), &c.room, 9.0, icon.map(|v| (c.book.as_str(), v)));
        let close = egui::Rect::from_center_size(pos2(end - 16.0, head_c), Vec2::splat(32.0));
        let xr = ui.interact(close, egui::Id::new("home_detail_close"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if xr.hovered() {
            painter.rect_filled(close, radius::MD, p.accent);
        }
        icons::paint(&painter, close, Icon::X, 16.0, if xr.hovered() { p.foreground } else { p.muted_fg });
        if xr.clicked() {
            self.inbox.closed = true;
        }
        let og = painter.layout_no_wrap(tr("Abrir na sala").into(), semibold(14.0), p.primary_fg);
        let ob = egui::Rect::from_min_max(pos2(close.left() - 8.0 - og.size().x - 24.0, head_c - 16.0), pos2(close.left() - 8.0, head_c + 16.0));
        let orr = ui.interact(ob, egui::Id::new("home_open"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        painter.rect_filled(ob, radius::MD, if orr.hovered() { crate::theme::mix(p.primary, p.background, 0.15) } else { p.primary });
        painter.galley(ob.center() - og.size() / 2.0, og, p.primary_fg);
        self.hits.insert("home_open".into(), ob);
        let title_w = ob.left() - 12.0 - (x + 44.0);
        let one = |t: &str, font: FontId, color: Color32| {
            let mut job = egui::text::LayoutJob::simple_singleline(t.into(), font, color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(title_w.max(8.0));
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let thread = match (c.kind, &c.task) {
            (Kind::Task, _) | (Kind::Thread, _) => c.place.clone(),
            _ if c.thread == "main" || c.thread.is_empty() => tr("sala principal").to_string(),
            _ => c.place.clone(),
        };
        let tg = one(&c.room, semibold(16.0), p.foreground);
        painter.galley(pos2(x + 44.0, head_c - 2.0 - tg.size().y), tg, p.foreground);
        let sg = one(&thread, FontId::proportional(14.0), p.muted_fg);
        painter.galley(pos2(x + 44.0, head_c + 2.0), sg, p.muted_fg);
        painter.hline(right.x_range(), right.top() + 136.0, Stroke::new(1.0, p.border));
        // the item
        // the scroll spans the pane, its side gutters a content margin: the wheel scrolls it over them too
        let body = egui::Rect::from_min_max(pos2(right.left(), right.top() + 136.0 + 20.0), pos2(right.right(), right.bottom() - 16.0));
        let mut bui = ui.new_child(egui::UiBuilder::new().id_salt(("home_detail", &c.key)).max_rect(body));
        bui.set_clip_rect(body);
        let gutters = Margin { left: (x - right.left()) as i8, right: (right.right() - end) as i8, top: 0, bottom: 0 };
        egui::ScrollArea::vertical().id_salt(("home_detail_scroll", &c.key)).auto_shrink(false).content_margin(gutters).show(&mut bui, |ui| {
            ui.shrink_clip_rect(ui.clip_rect().intersect(egui::Rect::from_x_y_ranges(x..=end, ui.clip_rect().y_range())));
            let w = ui.available_width();
            // who and when, as a chat message's head
            let (head, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
            let face = egui::Rect::from_min_size(head.min, Vec2::splat(40.0));
            match c.kind {
                Kind::Thread => {
                    painter.circle_filled(face.center(), 20.0, p.muted);
                    icons::paint(&painter, face, Icon::MessageCircle, 18.0, p.muted_fg);
                }
                Kind::Task | Kind::Review => {
                    painter.circle_filled(face.center(), 20.0, p.muted);
                    icons::paint(&painter, face, if c.kind == Kind::Task { Icon::Circle } else { Icon::CircleCheck }, 18.0, p.muted_fg);
                }
                _ if c.your_claude(who) => {
                    let (glyph, bg, fg) = crate::theme::agent_glyph("claude");
                    painter.rect_filled(face, radius::CONTROL, bg);
                    painter.text(face.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(20.0), fg);
                }
                _ if c.author == "ai" => {
                    painter.rect_filled(face, radius::CONTROL, p.foreground);
                    painter.text(face.center(), Align2::CENTER_CENTER, "◆", FontId::proportional(18.0), p.background);
                }
                _ => {
                    crate::avatar::paint(ui.ctx(), &painter, face, &c.author);
                }
            }
            let name = match c.kind {
                Kind::Task | Kind::Thread => c.text.clone(),
                _ => c.who(who),
            };
            let ng = painter.layout_no_wrap(name, semibold(14.0), p.foreground);
            let nw = ng.size().x;
            painter.galley(pos2(face.right() + 12.0, head.top() + 2.0), ng, p.foreground);
            let when = match (&c.open, &c.task) {
                (Some(o), _) => tr(o.label()).to_string(),
                (_, Some(t)) => match t.status.as_str() {
                    "review" => tr("revisar").to_string(),
                    "doing" => tr("fazendo").to_string(),
                    _ => tr("a fazer").to_string(),
                },
                _ if c.ts > 0.0 => inbox::since(c.ts, now),
                _ => String::new(),
            };
            painter.text(pos2(face.right() + 12.0 + nw + 8.0, head.top() + 12.0), Align2::LEFT_CENTER, when, FontId::proportional(12.0), p.muted_fg);
            let sub = match c.kind {
                Kind::Thread => format!("{} · {}", c.room, c.place),
                Kind::Task => {
                    let due = c.task.as_ref().and_then(|t| t.due.clone()).map(|d| format!(" · {}", trf("vence {due}", &[("due", &d)]))).unwrap_or_default();
                    format!("{} {}{due}", tr("Na tarefa"), if c.place.is_empty() { &c.room } else { &c.place })
                }
                _ => c.author.clone(),
            };
            painter.text(pos2(face.right() + 12.0, head.top() + 30.0), Align2::LEFT_CENTER, sub, FontId::proportional(12.0), p.muted_fg);
            ui.add_space(12.0);
            // reply: what you asked, quoted over the answer
            if c.kind == Kind::Reply && !c.about.is_empty() {
                Frame::new().fill(p.muted).corner_radius(radius::MD).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                    ui.set_width(w - 24.0);
                    ui.label(RichText::new(format!("{}: {}", tr("Você pediu"), inbox::preview(&c.about))).size(14.0).color(p.muted_fg));
                });
                ui.add_space(8.0);
            }
            if !matches!(c.kind, Kind::Task | Kind::Thread) {
                crate::md::chat(ui, c.said(), p);
                // a link in it: a bare hash (`#e…`, `#doc`, `#app:room/…`) is this row's room and thread
                if let Some(href) = crate::md::take_click() {
                    let (room, thread) = c.target();
                    self.card_link_in(&href, Some((room, Some(thread))));
                }
                ui.add_space(16.0);
            }
            self.item_actions(ui, c, true);
        });
        if orr.clicked() {
            self.open_card(c);
        }
    }

    /// What the open item asks of you (web itemActions), on one wrapping row: your task in review is approved or sent
    /// back, your Claude's question answered with its buttons (`choices`: off where the question has the composer's
    /// place); ✓ (Ciente / Concluir) where it does something, off while its row leaves. Nothing to do: no row.
    pub(crate) fn item_actions(&mut self, ui: &mut egui::Ui, c: &inbox::Card, choices: bool) {
        let review = c.kind == Kind::Review && c.wait.is_some();
        let options = c.choices.as_ref().filter(|ch| choices && !ch.multi && !ch.closed).map(|ch| ch.options.clone()).unwrap_or_default();
        let check = matches!(c.kind, Kind::Task | Kind::Thread) || !c.clears().is_empty();
        if self.inbox.gone || !review && options.is_empty() && !check {
            return;
        }
        let mut ack = false;
        let mut act: Option<inbox::Act> = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            let busy = self.inbox.acting.contains(&c.key);
            let small = |b: Button| b.size(ButtonSize::Sm);
            if review {
                let b = ui.add(small(Button::new(tr("Aprovar")).leading(Icon::Check)).enabled(!busy));
                self.hits.insert("home_approve".into(), b.rect);
                if b.clicked() {
                    act = Some(inbox::Act::Approve);
                }
                let b = ui.add(small(Button::new(tr("Reprovar")).variant(Variant::Outline)).enabled(!busy));
                self.hits.insert("home_reject".into(), b.rect);
                if b.clicked() {
                    act = Some(inbox::Act::Reject);
                }
            }
            for (n, o) in options.iter().enumerate() {
                let b = ui.add(small(Button::new(o.clone()).variant(if n > 0 { Variant::Outline } else { Variant::Default })).enabled(!busy));
                self.hits.insert(format!("home_choice_{n}"), b.rect);
                if b.clicked() {
                    act = Some(inbox::Act::Choose(o.clone()));
                }
            }
            // only where ✓ does something (a task / thread is Concluir; else what it clears), off while it leaves
            if check {
                let b = ui.add(small(Button::new(c.done_label()).variant(Variant::Outline).leading(Icon::Check)).enabled(!self.inbox.leaving.contains_key(&c.key)));
                self.hits.insert("home_ack".into(), b.rect);
                ack = b.clicked();
            }
        });
        if ack {
            let order = self.inbox_order();
            self.done(vec![c.clone()], &order);
        }
        if let Some(a) = act {
            self.answer_card(c, &a);
        }
    }

    /// The Inbox's one list as its filter shows it, in its order: the cards j/k and ✓ walk.
    pub(crate) fn inbox_order(&self) -> Vec<inbox::Card> {
        self.inbox.shown(&self.inbox.all_rows()).into_iter().map(|r| r.card).collect()
    }

    /// Aprovar / Reprovar / a choice on `c`: its room command, once while on its way.
    pub(crate) fn answer_card(&mut self, c: &inbox::Card, a: &inbox::Act) {
        if let Some(cmd) = inbox::command(c, a, &crate::actions::client_id())
            && self.inbox.act(&c.key)
        {
            self.send_command(cmd);
        }
    }

    /// ✓ on cards (web HomeDesk `done`): a task / an open thread is done in its room; the rest fold away and leave
    /// with Undo, the server hearing when its window closes (inbox.rs).
    pub(crate) fn done(&mut self, cards: Vec<inbox::Card>, order: &[inbox::Card]) {
        for cmd in self.inbox.done(&cards, order, std::time::Instant::now()) {
            self.send_command(cmd);
        }
    }

    /// An item's room command as the person, on the room's socket (the web's `room.command`). The demo and the
    /// bench's probes (but its `write_` ones) take it as done.
    pub(crate) fn send_command(&mut self, cmd: inbox::Command) {
        let probe = self.probe.as_ref().map(|p| p.name.clone());
        if self.inbox.demo || probe.is_some() {
            self.nav.swallowed = Some(format!("{} {}", cmd.cmd["t"].as_str().unwrap_or(""), cmd.hide));
            if self.inbox.demo || !probe.as_deref().is_some_and(crate::actions::probe_writes) {
                self.inbox.acted(&cmd, true, std::time::Instant::now());
                return;
            }
        }
        let origin = jobs::origin();
        // room.command over /api/rpc (/realtime): the thread rides in the command (`msg`'s), not the call
        let (book, body) = (cmd.book.clone(), cmd.cmd.clone());
        self.nav.jobs.run(Job::Command(cmd), move || crate::person::saved(&origin, |pe| pe.command(&book, body)).map(|_| Value::Null));
    }

    /// "Abrir na sala": the item's room, at its thread (the home closes as you leave, web homeInboxLeave).
    pub(crate) fn open_card(&mut self, c: &inbox::Card) {
        let (room, thread) = c.target();
        self.open_room_at(&room, &thread);
    }

    /// Once a frame, also minimized (App::logic): the live worker reads the Inbox while the home is open; what ✓'s
    /// Undo window let go goes to the server (all of it when the home closes, as the web's Inbox flushes on close).
    pub(crate) fn inbox_frame(&mut self, ctx: &egui::Context) {
        self.work_frame(ctx);
        self.smart_frame();
        if self.nav.home != self.home_told {
            self.home_told = self.nav.home;
            // Conversas (smart_inbox.rs) reads the same list while it shows
            self.tx.send(Cmd::Home(self.nav.home || self.smart_reads())).ok();
            // the "new" dots: what came after the visit before this one; this one starts now (and ends as it closes)
            let now = crate::live_ui::now_ms() as f64;
            if self.nav.home {
                self.inbox.last_visit = self.inbox.this_visit;
            }
            self.inbox.this_visit = Some(now);
            if self.nav.home {
                // the room's composer stays under the home: keys are the home's now (j/k, Enter, e), not its text
                ctx.memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
            }
            if !self.nav.home
                && let Some(items) = self.inbox.flush()
            {
                self.resolve_send(items);
            }
        }
        let now = std::time::Instant::now();
        if let Some(items) = self.inbox.tick(now) {
            self.resolve_send(items);
        }
        if let Some(left) = self.inbox.folding_left(now) {
            ctx.request_repaint_after(left);
        }
        if let Some(n) = &self.inbox.notice {
            let left = inbox::NOTICE.saturating_sub(now.duration_since(n.1));
            if left.is_zero() {
                self.inbox.notice = None;
            } else {
                ctx.request_repaint_after(left);
            }
        }
        if let Some(items) = self.inbox.due(now) {
            self.resolve_send(items);
        }
        if let Some(left) = self.inbox.remaining(now) {
            ctx.request_repaint_after(left);
        }
    }

    /// `POST /api/waits/resolve` (one) or `/api/waits/resolve-many` as the person. The demo and the bench's probes
    /// (but its `write_` ones, on a loopback origin) record it instead.
    fn resolve_send(&mut self, items: Vec<inbox::Clear>) {
        let keys: Vec<String> = items.iter().map(inbox::Clear::key).collect();
        let probe = self.probe.as_ref().map(|p| p.name.clone());
        if self.inbox.demo || probe.is_some() {
            self.nav.swallowed = Some(format!("resolve {}", keys.join(",")));
            if self.inbox.demo || !probe.as_deref().is_some_and(crate::actions::probe_writes) {
                self.inbox.landed(&items, true, std::time::Instant::now());
                return;
            }
        }
        // at most RESOLVE_MANY_MAX a request: a longer list in one was refused whole, and every row came back
        for part in items.chunks(inbox::RESOLVE_MANY_MAX) {
            let (path, body) = resolve_request(part);
            let origin = jobs::origin();
            // the saved session only: the Inbox exists only live, so there is one (never a login from here)
            self.nav.jobs.run(Job::Resolve(part.to_vec()), move || crate::person::saved(&origin, |pe| pe.api_post(path, body)));
        }
    }

    /// Quitting inside ✓'s Undo window: what it held goes to the server now, before the process ends (the web's
    /// Inbox sends it as it closes).
    pub(crate) fn resolve_on_exit(&mut self) {
        let Some(items) = self.inbox.flush() else { return };
        if self.inbox.demo || self.probe.is_some() {
            return;
        }
        for part in items.chunks(inbox::RESOLVE_MANY_MAX) {
            let (path, body) = resolve_request(part);
            if let Err(e) = crate::person::saved(&jobs::origin(), |pe| pe.api_post(path, body)) {
                eprintln!("error: resolve on quit: {e:#}");
            }
        }
    }

    // ---- the right pane ----

    /// The pane beside the chat when People, Arquivos, Apps, Lembretes or a file is open instead of the doc.
    pub(crate) fn side_pane(&mut self, ui: &mut egui::Ui, p: &Palette) -> bool {
        let Some(side) = self.nav.side.clone() else { return false };
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, p.background);
        self.hits.insert("side".into(), full);
        if let Side::File(f) = &side {
            self.file_side(ui, f, p);
            return true;
        }
        // People: the web's p-2 member list; the others keep the pane's 16 × 12 margins
        // the scroll spans the pane's width, its side margins a content margin: the wheel scrolls it over them too
        let (mx, my) = if matches!(side, Side::People | Side::Search) { (8.0, 8.0) } else { (16.0, 12.0) };
        let inner = full.shrink2(vec2(0.0, my));
        let mut sui = ui.new_child(egui::UiBuilder::new().id_salt("side").max_rect(inner));
        let area = egui::ScrollArea::vertical().id_salt(("side_scroll", format!("{side:?}").len())).auto_shrink(false);
        area.content_margin(Margin::symmetric(mx as i8, 0)).show(&mut sui, |ui| {
            ui.shrink_clip_rect(ui.clip_rect().shrink2(vec2(mx, 0.0))); // what it paints stays inside the margins, as before
            match side {
                Side::People => self.people(ui, p),
                Side::Files => self.files_pane(ui, p),
                Side::Apps => self.apps_pane(ui, p),
                Side::Reminders => self.reminders_pane(ui, p),
                Side::File(_) => {}
                Side::Browser => self.browser_pane(ui, p),
                Side::Search => self.convo_search_pane(ui, p),
            }
        });
        // a row that opened an app (Apps, Fixados) gave the pane to it: the app stays
        self.nav.side.is_some()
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
                ui.painter().rect(r, radius::CONTROL, if resp.hovered() { p.accent } else { p.card }, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                let preview = egui::Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(w - 12.0, 84.0));
                ui.painter().rect_filled(preview, radius::SM, p.muted);
                let id = f["id"].as_str().unwrap_or("").to_string();
                if is_image(f) {
                    self.want_file(f);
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

    /// Apps (web AppsPanel): "Esta sala" (the room's `apps/*.html`, from the full file list `files.get` asks for), then
    /// each connection with its apps (its screens when it has any). A row opens the app in the pane, as a pin does.
    fn apps_pane(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let (Some(room), Some(id)) = (self.room.clone(), self.room_id.clone()) else { return };
        // once per room: the whole file list (the state has the newest 12) and the connections, as the person
        if self.nav.apps_for.as_deref() != Some(id.as_str()) && self.nav.read_after.is_none_or(|t| std::time::Instant::now() >= t) {
            self.nav.apps_for = Some(id.clone());
            if room.live.is_some() {
                self.room_cmd(json!({"t": "files.get"}));
                let rid = id.clone();
                self.nav.jobs.write(Job::Read("connections"), jobs::origin(), move |pe| Ok(json!({"room": rid, "v": pe.get(&format!("/api/books/{rid}/connections"))?})));
            }
        }
        let files = room.live.as_ref().map_or_else(|| room_files(&room), |l| l.files.clone());
        let apps = crate::apps::room_apps(&files);
        let conns: Vec<Value> = match &self.nav.connections {
            Some((r, v)) if *r == id => v["connections"].as_array().cloned().unwrap_or_default(),
            _ => vec![],
        };
        pane_header(ui, "Apps", Some(apps.len() + conns.len()), p);
        if apps.is_empty() && conns.is_empty() {
            return crate::board::empty(
                ui,
                tr("Nenhum app ainda"),
                tr("Ferramentas pequenas que vivem nesta sala: uma enquete, um painel, um tracker. Seu Claude pode fazer uma, ou você conecta um app que já usa."),
                p,
            );
        }
        let name = |e: &str| room.live.as_ref().map_or_else(|| e.split('@').next().unwrap_or(e).to_string(), |l| l.name(e));
        let (mut open, mut copy) = (None, None);
        // a right click on a row: the app's link
        let mut link_menu = |row: &egui::Response, conn: Option<&str>, tool: &str| {
            crate::ds::menu::ContextMenu::new(row).width(200.0).show(|m| {
                if m.item(crate::ds::menu::Item::new(tr("Copiar link do app")).icon(Icon::Link)).clicked() {
                    copy = Some((conn.map(String::from), tool.to_string()));
                }
            });
        };
        // one row: a 36 tile (the pane's icon, or the app's initial), name, the line under it, › on hover
        let mut row = |ui: &mut egui::Ui, hit: &str, tile: Result<Icon, String>, title: &str, sub: &str| {
            let w = ui.available_width();
            let (r, resp) = ui.allocate_exact_size(vec2(w, 52.0), Sense::click());
            let hover = resp.hovered();
            if hover {
                ui.painter().rect_filled(r, radius::LG, p.muted);
            }
            let t = egui::Rect::from_min_size(pos2(r.left() + 8.0, r.center().y - 18.0), Vec2::splat(36.0));
            ui.painter().rect_filled(t, radius::LG, if hover { p.background } else { p.muted });
            match tile {
                Ok(icon) => icons::paint(ui.painter(), t, icon, 18.0, p.muted_fg),
                Err(letter) => {
                    ui.painter().text(t.center(), Align2::CENTER_CENTER, letter, semibold(14.0), p.foreground);
                }
            }
            let tw = w - 8.0 - 36.0 - 12.0 - 28.0;
            for (text, y, font, color) in [(title, -9.0, crate::ds::body(crate::ds::weight::MEDIUM), p.foreground), (sub, 9.0, FontId::proportional(12.0), p.muted_fg)] {
                let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
                job.wrap = egui::text::TextWrapping::truncate_at_width(tw);
                let g = ui.fonts_mut(|f| f.layout_job(job));
                ui.painter().galley(pos2(t.right() + 12.0, r.center().y + y - g.size().y / 2.0), g, color);
            }
            if hover {
                icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), Vec2::splat(16.0)), Icon::ChevronRight, 16.0, p.muted_fg);
            }
            self.hits.entry(hit.into()).or_insert(r);
            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        };
        if !apps.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(tr("Esta sala")).size(12.0).color(p.muted_fg));
            ui.add_space(4.0);
            for (tool, f) in &apps {
                let when = f["ts"].as_i64().map(crate::live_ui::ago).unwrap_or_default();
                let sub = [name(f["author"].as_str().unwrap_or("")), when].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
                let r = row(ui, "room_app", Ok(Icon::Poll), tool, &sub);
                link_menu(&r, None, tool);
                if r.clicked() {
                    open = Some((None, tool.clone()));
                }
            }
        }
        for c in &conns {
            ui.add_space(12.0);
            ui.separator();
            let scope = if c["scope"] == "me" { tr("minha") } else { tr("da sala") };
            ui.label(RichText::new(format!("{} · {scope}", c["title"].as_str().unwrap_or(""))).size(12.0).color(p.muted_fg));
            ui.label(RichText::new(format!("{} · {}", c["host"].as_str().unwrap_or(""), name(c["owner"].as_str().unwrap_or("")))).size(12.0).color(p.muted_fg));
            // the web's connectionApps: each tool once; its screens when it has any
            let mut all: Vec<&Value> = vec![];
            for a in c["apps"].as_array().into_iter().flatten() {
                if !all.iter().any(|o| o["tool"] == a["tool"]) {
                    all.push(a);
                }
            }
            let screens: Vec<&Value> = all.iter().copied().filter(|a| a["screen"] == true).collect();
            let shown = if screens.is_empty() { all } else { screens };
            if shown.is_empty() {
                let n = c["tools"].as_array().map_or(0, |t| t.len()).to_string();
                ui.label(RichText::new(crate::i18n::trf("{n} tools, nenhum app", &[("n", &n)])).size(12.0).color(p.muted_fg));
            }
            for a in shown {
                let (tool, title) = (a["tool"].as_str().unwrap_or(""), a["title"].as_str().unwrap_or(""));
                let letter = title.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
                let r = row(ui, "connection_app", Err(letter), title, a["description"].as_str().unwrap_or(""));
                link_menu(&r, c["id"].as_str(), tool);
                if r.clicked() {
                    open = Some((c["id"].as_str().map(String::from), tool.to_string()));
                }
            }
        }
        if let Some((conn, tool)) = open {
            self.open_app_in(conn, &tool);
        }
        if let Some((conn, tool)) = copy {
            self.copy_app_link(&id, conn.as_deref(), &tool);
        }
    }

    /// The room a file is fetched from: its own url's, else the open room's.
    pub(crate) fn file_room(&self, f: &Value) -> Option<String> {
        files::room_of(f).or_else(|| self.room_id.clone())
    }

    /// Asks get_file once for this file (images for previews and the viewer, text for the viewer).
    pub(crate) fn want_file(&mut self, f: &Value) {
        let id = f["id"].as_str().unwrap_or("");
        let image = is_image(f);
        let raw = crate::fileview::kind_of(f).web();
        if id.is_empty() || self.nav.files.contains_key(id) {
            return;
        }
        let Some(room) = self.file_room(f) else { return };
        self.nav.files.insert(id.into(), FileData::Loading);
        let fid = id.to_string();
        // As the person over HTTP (the web's /api/books/<id>/files/<fid>); the /mcp get_file only answers in rooms where
        // the CLI agent is switched on, so it is the fallback, for every kind. Decoded here, off the UI thread: a page or
        // a PDF as its bytes, an image as its pixels (`landed`); text in get_file's shape for file_data.
        let landed = self.nav.landed.clone();
        self.nav.jobs.run(Job::File(fid.clone()), move || {
            let path = format!("/api/books/{room}/files/{fid}");
            let bytes = match crate::person::get_bytes(&crate::jobs::origin(), &path) {
                Ok(b) => b,
                Err(e) => {
                    let content = crate::api::Client::from_cli_session()
                        .and_then(|c| c.call_content("get_file", json!({"room_id": room, "file_id": fid})))
                        .map_err(|e2| anyhow::anyhow!("{e:#} (get_file: {e2:#})"))?;
                    if !raw && !image {
                        return Ok(content);
                    }
                    content_bytes(&content, raw).ok_or_else(|| anyhow::anyhow!("{e:#}"))?
                }
            };
            let land = |l: Landed| landed.lock().map(|mut m| m.insert(fid.clone(), l)).map(|_| json!({"landed": true})).map_err(|_| anyhow::anyhow!("lock"));
            if raw {
                // a page or a PDF goes to its webview as it is
                return land(Landed::Raw(std::sync::Arc::new(bytes)));
            }
            if ::image::guess_format(&bytes).is_ok() {
                // ponytail: one texture for the thumbnail and the viewer, capped at 1600 px
                return match emoji::decode_max(&bytes, 1600) {
                    Some(i) => land(Landed::Image(i)),
                    None => anyhow::bail!("imagem ilegível"),
                };
            }
            // a picture that isn't one (or in a format not decoded here) is no wall of text
            if image {
                anyhow::bail!("imagem ilegível");
            }
            Ok(json!([{"type": "text", "text": String::from_utf8_lossy(&bytes)}]))
        });
    }

    /// A file under a message (web chat/Attachments.svelte), by kind (files.rs): a room app's card, a file read beside
    /// the chat, the audio's player, the image, or the plain card.
    pub(crate) fn message_file(&mut self, ui: &mut egui::Ui, room: &Room, f: &Value, p: &Palette) {
        let id = f["id"].as_str().unwrap_or("").to_string();
        let name = f["name"].as_str().unwrap_or("").to_string();
        let file_icon = if files::text_icon(f) { Icon::FileText } else { Icon::Doc };
        let (download, expand) = ((Icon::Download, tr("Baixar"), "file_download"), (Icon::Expand, tr("Abrir em tela cheia"), "file_expand"));
        match files::kind(f) {
            files::Kind::App(tool) => {
                // the shared card: its body and "Abrir ao lado" open the app beside the chat, "Expandir" in the room
                let author = f["author"].as_str().unwrap_or("");
                let who = names(room).get(author).cloned().unwrap_or_else(|| author.split('@').next().unwrap_or(author).to_string());
                let meta = trf("App · {who}", &[("who", &who)]);
                let acts = [(Icon::LayoutRight, tr("Abrir ao lado"), "app_beside"), (Icon::Expand, tr("Expandir"), "app_expand")];
                let (body, act) = self.file_card(ui, ("app_card", &id), Icon::Grid, &tool, &meta, &acts, p);
                if body || act.is_some() {
                    self.open_app_in(None, &tool);
                    self.nav.full = act == Some(1);
                }
            }
            files::Kind::Beside => {
                // HTML, Markdown, text: the body reads it beside the chat (so you keep chatting); ⤢ the large viewer
                let open = matches!(&self.nav.side, Some(Side::File(o)) if o["id"] == f["id"]) && self.show_doc;
                let meta = if open { tr("aberto ao lado").to_string() } else { files::meta(f) };
                let hit = if f["type"] == "text/html" { "html_card" } else { "beside_card" };
                let (body, act) = self.file_card(ui, (hit, &id), file_icon, &name, &meta, &[download, expand], p);
                match act {
                    Some(0) => self.save_file(f),
                    Some(_) => self.open_viewer(f),
                    None if body => self.view_file(f, false),
                    None => {}
                }
            }
            files::Kind::Audio if audio::SUPPORTED && !self.nav.unplayable.contains(&id) => self.audio_player(ui, f, p),
            files::Kind::Image if self.image_preview(ui, f, p) => {}
            files::Kind::Audio => {
                // a format the system can't play: its card, which opens it in the system's app
                let (body, act) = self.file_card(ui, ("file_card", &id), file_icon, &name, &files::meta(f), &[download], p);
                match act {
                    Some(_) => self.save_file(f),
                    None if body => self.open_file(f),
                    None => {}
                }
            }
            files::Kind::Image | files::Kind::Embed | files::Kind::Other => {
                // any other file (web data-file-card): the body and ⤢ open the large viewer, which shows what it can
                // (a PDF, a CSV, an image) and offers the rest as "Baixar / abrir arquivo"
                let hit = if crate::fileview::kind_of(f) != crate::fileview::ViewerKind::Download || files::opens_in_system_app(f) { "file_card" } else { "unsafe_card" };
                let (body, act) = self.file_card(ui, (hit, &id), file_icon, &name, &files::meta(f), &[download, expand], p);
                match act {
                    Some(0) => self.save_file(f),
                    Some(_) => self.open_viewer(f),
                    None if body => self.open_viewer(f),
                    None => {}
                }
            }
        }
    }

    /// An image inline (min 220, max 320 wide, max 260 high, cover from the top, rounded-control, 1 px border; a click
    /// opens it full screen). False until it decoded (the card stands in, as it does for an image it can't).
    fn image_preview(&mut self, ui: &mut egui::Ui, f: &Value, p: &Palette) -> bool {
        let id = f["id"].as_str().unwrap_or("").to_string();
        if !is_image(f) {
            return false;
        }
        self.want_file(f);
        let Some(FileData::Image(t)) = self.nav.files.get(&id) else { return false };
        let s = t.size_vec2();
        let w = s.x.clamp(220.0, 320.0).min(ui.available_width());
        let full = s.y * w / s.x;
        let h = full.min(260.0);
        let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
        let uv = egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, h / full));
        egui::Image::from_texture((t.id(), s)).uv(uv).corner_radius(radius::CONTROL).paint_at(ui, r);
        ui.painter().rect_stroke(r, radius::CONTROL, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        self.hits.entry("message_image".into()).or_insert(r);
        self.hits.insert(format!("image:{}", f["name"].as_str().unwrap_or("")), r);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.open_viewer(f);
        }
        true
    }

    /// What the viewer can't show ("Baixar / abrir arquivo"): a document or media in the system's app, from a local
    /// copy; anything else (a .command, an .exe) saved, never run.
    pub(crate) fn open_file(&mut self, f: &Value) {
        if !files::opens_in_system_app(f) {
            self.save_file(f);
            return;
        }
        let id = f["id"].as_str().unwrap_or("").to_string();
        match self.nav.local.get(&id) {
            Some(Local::Ready(path)) => {
                let path = path.clone();
                self.open_local(&path);
            }
            Some(Local::Loading) => {
                self.nav.open_when_local.insert(id);
            }
            Some(Local::Failed(_)) | None => {
                self.nav.local.remove(&id);
                self.nav.open_when_local.insert(id);
                self.want_local(f);
            }
        }
    }

    /// The file beside the chat (web openSideFile); `full`: it takes the room (Expandir; Esc gives the chat back).
    pub(crate) fn view_file(&mut self, f: &Value, full: bool) {
        self.nav.side = Some(Side::File(f.clone()));
        self.nav.full = full;
        self.show_doc = true;
    }

    /// Another room: what names a file by this room's id (the viewer, full screen, a pending open) goes, and its
    /// sounds stop.
    pub(crate) fn forget_room_files(&mut self) {
        if matches!(self.nav.side, Some(Side::File(_))) {
            self.nav.side = None;
        }
        self.nav.full = false;
        self.nav.viewer.big = None;
        self.nav.open_when_local.clear();
        for s in self.nav.sounds.values_mut() {
            s.stop();
        }
        // a fetch that failed is asked again in the next room, not kept under the file id
        self.nav.files.retain(|_, d| !matches!(d, FileData::Failed(_)));
        // what is known by file id alone (the copies on disk stay, under their room)
        self.nav.sounds.clear();
        self.nav.sound_seen.clear();
        self.nav.local.clear();
        self.nav.audio_wanted.clear();
        self.nav.unplayable.clear();
    }

    /// Fetches the file's local copy once (as the person, into the cache, whole or not at all), for its player or the
    /// system's app.
    fn want_local(&mut self, f: &Value) {
        let id = f["id"].as_str().unwrap_or("").to_string();
        if id.is_empty() || self.nav.local.contains_key(&id) {
            return;
        }
        let size = f["size"].as_u64();
        let (Some(room), Some(cache)) = (self.file_room(f), dirs::cache_dir().map(|d| d.join("deco-chat-desktop"))) else { return };
        self.nav.local.insert(id.clone(), Local::Loading);
        let path = files::cache_path(&cache, &room, f);
        self.nav.jobs.run(Job::Local(id.clone()), move || {
            // a copy of another size (one cut short before writes were whole) is fetched again
            let whole = std::fs::metadata(&path).is_ok_and(|m| size.is_none_or(|s| m.len() == s));
            if !whole {
                let bytes = crate::person::get_bytes(&jobs::origin(), &format!("/api/books/{room}/files/{}", crate::person::url_encode(&id)))?;
                std::fs::create_dir_all(path.parent().expect("a folder"))?;
                files::write_whole(&path, &bytes)?;
            }
            Ok(json!({"path": path.to_string_lossy()}))
        });
    }

    fn local_landed(&mut self, id: String, r: Result<Value, String>) {
        let local = match r {
            Ok(v) => Local::Ready(PathBuf::from(v["path"].as_str().unwrap_or(""))),
            Err(e) => {
                eprintln!("error: file {id}: {e}");
                Local::Failed(e)
            }
        };
        let open = self.nav.open_when_local.remove(&id);
        match &local {
            Local::Ready(path) => {
                if open {
                    self.open_local(path);
                }
                if self.nav.audio_wanted.contains(&id) {
                    match audio::Player::open(path) {
                        Some(mut player) => {
                            if self.probe.is_some() {
                                player.mute(); // the bench's runs play without a sound
                            }
                            self.nav.sounds.insert(id.clone(), player);
                        }
                        // a format the system can't play (audio/ogg on macOS): the plain card, which opens it elsewhere
                        None => {
                            self.nav.unplayable.insert(id.clone());
                        }
                    }
                }
            }
            Local::Failed(e) if open => self.notice = Some((trf("Não deu para abrir: {e}", &[("e", e)]), Instant::now() + Duration::from_secs(6))),
            Local::Failed(_) | Local::Loading => {}
        }
        self.nav.local.insert(id, local);
    }

    /// The local copy in the system's app (Preview for a PDF…); the bench's probe records it instead of opening one.
    fn open_local(&mut self, path: &std::path::Path) {
        if self.probe.is_some() {
            self.nav.swallowed = Some(format!("open {}", path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
            return;
        }
        let _ = crate::open_url(&path.to_string_lossy());
    }

    /// "Baixar" (the web's `download`): the file saved into Downloads under its name ("name (2).ext" past a taken one).
    pub(crate) fn save_file(&mut self, f: &Value) {
        let Some(room) = self.file_room(f) else { return };
        let id = f["id"].as_str().unwrap_or("").to_string();
        let name = files::file_name(f);
        if let Some(p) = &self.probe {
            self.nav.swallowed = Some(format!("save {name}"));
            if !crate::actions::probe_writes(&p.name) {
                return;
            }
        }
        self.nav.jobs.run(Job::Save(id.clone()), move || {
            let dir = dirs::download_dir().or_else(|| dirs::home_dir().map(|h| h.join("Downloads"))).ok_or_else(|| anyhow::anyhow!("sem pasta Downloads"))?;
            let bytes = crate::person::get_bytes(&jobs::origin(), &format!("/api/books/{room}/files/{}", crate::person::url_encode(&id)))?;
            std::fs::create_dir_all(&dir)?;
            let path = files::save_new(&dir, &name, &bytes)?;
            Ok(json!({"name": path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(name)}))
        });
    }

    /// The audio's player (web: the browser's `<audio controls>`, 300 wide; iOS AudioChip): play/pause, the time and
    /// the track (a click seeks), on the card's grey; under it "name · 22 KB" in 12, underlined, which downloads it.
    pub(crate) fn audio_player(&mut self, ui: &mut egui::Ui, f: &Value, p: &Palette) {
        let c = crate::ds::colors(ui.ctx());
        let id = f["id"].as_str().unwrap_or("").to_string();
        self.nav.audio_wanted.insert(id.clone());
        self.nav.sound_seen.insert(id.clone(), ui.ctx().cumulative_pass_nr());
        self.want_local(f);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0; // space-y-1
            let w = ui.available_width().min(300.0);
            let (r, _) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
            ui.painter().rect_filled(r, r.height() / 2.0, c.secondary_hover);
            self.hits.entry("audio_player".into()).or_insert(r);
            let failed = matches!(self.nav.local.get(&id), Some(Local::Failed(_)));
            let sound = self.nav.sounds.get(&id);
            let (playing, at, total) = sound.map_or((false, 0.0, None), |s| (s.playing(), s.position(), Some(s.duration())));
            // play / pause: a 32 px round button
            let b = egui::Rect::from_center_size(pos2(r.left() + 6.0 + 16.0, r.center().y), Vec2::splat(32.0));
            let br = ui.interact(b, egui::Id::new(("audio_play", &id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(if playing { tr("Pausar") } else { tr("Tocar") });
            if br.hovered() {
                ui.painter().circle_filled(b.center(), 16.0, c.input);
            }
            let ink = if sound.is_some() { p.foreground } else { p.muted_fg };
            icons::paint(ui.painter(), b, if playing { Icon::Pause } else { Icon::Play }, 18.0, ink);
            self.hits.entry("audio_play".into()).or_insert(b);
            // "0:02 / 0:06" (12, tabular), then the track to the right edge
            let time = match (failed, total) {
                (true, _) => tr("Não deu para carregar").to_string(),
                (false, Some(t)) => format!("{} / {}", files::clock(at), files::clock(t)),
                (false, None) => "–:–– / –:––".to_string(),
            };
            let g = ui.painter().layout_no_wrap(time, FontId::proportional(12.0), p.muted_fg);
            let tx = b.right() + 8.0;
            ui.painter().galley(pos2(tx, r.center().y - g.size().y / 2.0), g.clone(), p.muted_fg);
            let track = egui::Rect::from_min_max(pos2(tx + g.size().x + 12.0, r.center().y - 2.0), pos2(r.right() - 18.0, r.center().y + 2.0));
            let mut seek = None;
            if track.width() > 8.0 && !failed {
                let hit = track.expand2(vec2(0.0, 10.0));
                let tr_resp = ui.interact(hit, egui::Id::new(("audio_track", &id)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.painter().rect_filled(track, 2.0, c.input);
                let frac = total.filter(|t| *t > 0.0).map_or(0.0, |t| (at / t).clamp(0.0, 1.0) as f32);
                let done = egui::Rect::from_min_max(track.min, pos2(track.left() + track.width() * frac, track.max.y));
                ui.painter().rect_filled(done, 2.0, p.foreground);
                if frac > 0.0 || tr_resp.hovered() {
                    ui.painter().circle_filled(pos2(done.right(), track.center().y), 5.0, p.foreground);
                }
                if let (true, Some(t), Some(x)) = (tr_resp.clicked() || tr_resp.dragged(), total, tr_resp.interact_pointer_pos()) {
                    seek = Some(t * ((x.x - track.left()) / track.width()).clamp(0.0, 1.0) as f64);
                }
            }
            // a copy that failed to come is asked again on play
            if br.clicked() && failed {
                self.nav.local.remove(&id);
                self.want_local(f);
            }
            // one at a time: starting this one stops the others
            if br.clicked() || seek.is_some() {
                for (_, s) in self.nav.sounds.iter_mut().filter(|(o, _)| **o != id) {
                    s.stop();
                }
            }
            if let Some(s) = self.nav.sounds.get_mut(&id) {
                if let Some(t) = seek {
                    s.seek(t);
                } else if br.clicked() {
                    s.toggle();
                }
                if s.playing() {
                    ui.ctx().request_repaint_after(Duration::from_millis(250));
                }
            }
            // the file's line: name · KB (text-xs, underlined at 35 %, full on hover), a download; one line cut with "…"
            // at the player's width, whole on hover (wrapped in a 16 pt row, its 2nd line ran under the underline and
            // into the text below)
            let (name, size) = (f["name"].as_str().unwrap_or(""), f["size"].as_f64().map(files::kb).unwrap_or_default());
            let label = format!("{name} · {size}");
            let (g, cut) = caption(ui, name, &size, w, p.foreground);
            let (lr, lresp) = ui.allocate_exact_size(vec2(g.size().x, 16.0), Sense::click());
            let lresp = lresp.on_hover_cursor(egui::CursorIcon::PointingHand);
            let lresp = if cut { lresp.ds_tooltip(label.as_str()) } else { lresp };
            let under = if lresp.hovered() { p.foreground } else { p.foreground.gamma_multiply(0.35) };
            ui.painter().galley(pos2(lr.left(), lr.center().y - g.size().y / 2.0), g, p.foreground);
            ui.painter().hline(lr.x_range(), lr.bottom() + 1.0, Stroke::new(1.0, under));
            self.hits.entry("audio_link".into()).or_insert(lr);
            if lresp.clicked() {
                self.save_file(f);
            }
        });
    }

    /// The web's AttachmentCard: w-full max-w-md, rounded-2xl bg-secondary-hover p-1.5 pr-2.5 gap-1; the body (one
    /// button, p-2 gap-3) holds a 40 px tile (rounded-lg bg-input, the icon 18 muted), the name and the meta line; at
    /// the right the quiet icons `acts` (32 px, hover bg-input). Whether the body was clicked, and which icon was.
    #[allow(clippy::too_many_arguments)]
    fn file_card(&mut self, ui: &mut egui::Ui, key: (&str, &str), icon: Icon, name: &str, meta: &str, acts: &[(Icon, &str, &str)], p: &Palette) -> (bool, Option<usize>) {
        let c = crate::ds::colors(ui.ctx());
        let w = ui.available_width().min(448.0);
        let (r, _) = ui.allocate_exact_size(vec2(w, 68.0), Sense::hover());
        ui.painter().rect_filled(r, radius::XL2, c.secondary_hover);
        let icons_w = acts.len() as f32 * 32.0;
        let body = egui::Rect::from_min_max(pos2(r.left() + 6.0, r.top() + 6.0), pos2(r.right() - 10.0 - icons_w - 4.0, r.bottom() - 6.0));
        let resp = ui.interact(body, egui::Id::new(key), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let tile = egui::Rect::from_min_size(pos2(body.left() + 8.0, body.center().y - 20.0), Vec2::splat(40.0));
        ui.painter().rect_filled(tile, radius::LG, c.input);
        icons::paint(ui.painter(), tile, icon, 18.0, p.muted_fg);
        let tx = tile.right() + 12.0;
        let tw = (body.right() - 8.0 - tx).max(20.0);
        let line = |text: &str, size: f32, color: Color32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), FontId::proportional(size), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(tw);
            ui.fonts_mut(|fo| fo.layout_job(job))
        };
        // the app's text is 14 (the name), meta 12 (size and kind)
        let (gn, gm) = (line(name, 14.0, p.foreground), line(meta, 12.0, p.muted_fg));
        let th = 20.0 + 16.0; // their line heights
        ui.painter().galley(pos2(tx, body.center().y - th / 2.0 + (20.0 - gn.size().y) / 2.0), gn, p.foreground);
        ui.painter().galley(pos2(tx, body.center().y - th / 2.0 + 20.0 + (16.0 - gm.size().y) / 2.0), gm, p.muted_fg);
        self.hits.entry(key.0.into()).or_insert(r);
        self.hits.insert(format!("card:{name}"), body);
        let mut x = r.right() - 10.0 - icons_w;
        let mut clicked = None;
        for (i, (icon, tip, hit)) in acts.iter().enumerate() {
            let b = egui::Rect::from_min_size(pos2(x, r.center().y - 16.0), Vec2::splat(32.0));
            let br = ui.interact(b, egui::Id::new((key, i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(*tip);
            if br.hovered() {
                ui.painter().circle_filled(b.center(), 16.0, c.input);
            }
            icons::paint(ui.painter(), b, *icon, 18.0, if br.hovered() { p.foreground } else { p.muted_fg });
            self.hits.entry((*hit).into()).or_insert(b);
            self.hits.insert(format!("{hit}:{name}"), b);
            if br.clicked() {
                clicked = Some(i);
            }
            x += 32.0;
        }
        (resp.clicked(), clicked)
    }

    // ---- dialogs ----

    fn dialogs(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(mut d) = self.nav.dialog.take() else { return };
        let mut close = false;
        let (title, about) = match &d {
            Dialog::NewRoom { .. } => (tr("Nova sala"), tr("Vira o título da sala e a primeira mensagem. Quem você citar é convidado, e seu agent já liga na sala.")),
            Dialog::NewDm { .. } => (tr("Nova mensagem"), ""),
            Dialog::Pin { .. } => (tr("Fixar um link"), ""),
        };
        let modal = DsDialog::new("nav_dialog").title(title).description(about).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            match &mut d {
                // web AppNavigationDialogs "create": Nova sala, its help, "O que é e com quem?", Cancelar / Criar
                Dialog::NewRoom { text } => {
                    ui.label(RichText::new(tr("O que é e com quem?")).font(semibold(14.0)).color(p.foreground));
                    ui.add_space(8.0);
                    // Enter creates, Shift+Enter breaks the line (the web's onkeydown): taken before the field sees it
                    let focused = ui.memory(|m| m.has_focus(egui::Id::new("new_room")));
                    let enter = focused
                        && ui.input_mut(|i| {
                            let n = i.events.len();
                            i.events.retain(|e| !matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers, .. } if modifiers.is_none()));
                            i.events.len() != n
                        });
                    let r = field(ui, text, tr("Ex.: Lançamento do site, com a bia@empresa.com"), "new_room", 4);
                    if !r.has_focus() && text.is_empty() {
                        r.request_focus();
                    }
                    let mut create = enter;
                    dialog::footer(ui, |ui| {
                        create |= button(ui, if self.nav.busy { tr("Criando…") } else { tr("Criar") }, true, p).clicked();
                        if button(ui, tr("Cancelar"), false, p).clicked() {
                            close = true;
                        }
                    });
                    if create && !text.trim().is_empty() && !self.nav.busy {
                        let t = text.trim().to_string();
                        self.person_write("room", t.clone(), move |pe| pe.api_post("/api/books/start", json!({"text": t})));
                    }
                }
                // web NewMessage: someone from your rooms opens the DM (a click, or Enter on the first match); an email
                // outside them goes as a request. The `+` on a person's row adds them to a group instead (a chip each,
                // with an x; Backspace in an empty field takes the last): two or more open a private group
                // conversation (`POST /api/groups`, groups.rs).
                Dialog::NewDm { query, to, text, picked } => {
                    match to.clone() {
                        None => {
                            let mut unpick = None;
                            if !picked.is_empty() {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                                    for (email, name) in &picked.people {
                                        if chip(ui, email, name, self.nav.busy, &mut self.hits, p) {
                                            unpick = Some(email.clone());
                                        }
                                    }
                                });
                                ui.add_space(8.0);
                            }
                            if let Some(e) = unpick {
                                picked.remove(&e);
                                ui.memory_mut(|m| m.request_focus(egui::Id::new("dm_query")));
                            }
                            let was_empty = query.is_empty();
                            let r = field(ui, query, tr(picked.placeholder()), "dm_query", 1);
                            self.hits.insert("dm_query".into(), r.rect);
                            if !r.has_focus() && query.is_empty() && !r.lost_focus() {
                                r.request_focus();
                            }
                            if r.has_focus() && was_empty && ui.input(|i| i.key_pressed(egui::Key::Backspace)) {
                                picked.backspace("");
                            }
                            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            // everyone from all your rooms, then your connections (web contacts.ts matchContacts):
                            // every word typed in the name or email, accents ignored, at most 8; the picked ones left out
                            let words: Vec<String> = query.split_whitespace().map(crate::composer::fold).filter(|w| !w.is_empty()).collect();
                            let mut people: Vec<(String, String)> = picked
                                .unpicked(&self.contacts)
                                .into_iter()
                                .filter(|(e, n)| {
                                    let hay = crate::composer::fold(&format!("{n} {e}"));
                                    words.iter().all(|w| hay.contains(w.as_str()))
                                })
                                .take(8)
                                .cloned()
                                .collect();
                            let typed = query.trim().to_lowercase();
                            // a request goes to one email alone: not while picking people for a group
                            let stranger = picked.is_empty() && typed.contains('@') && typed.contains('.') && typed != self.me && !self.contacts.iter().any(|(e, _)| *e == typed);
                            let first = people.first().map(|(e, _)| e.clone());
                            if stranger {
                                people.push((typed.clone(), trf("Escrever para {email}", &[("email", &typed)])));
                            }
                            let known = people.len() - stranger as usize;
                            let mut dm_to: Option<String> = None;
                            let mut make = false;
                            if enter && !self.nav.busy {
                                match picked.enter(query, first.as_deref(), stranger) {
                                    crate::groups::Enter::Dm(e) => dm_to = Some(e),
                                    crate::groups::Enter::Request(e) => *to = Some(e),
                                    crate::groups::Enter::Group => make = true,
                                    crate::groups::Enter::Nothing => {}
                                }
                            }
                            // the group's button under the field: disabled with one chip (and why), "Criar grupo com N
                            // pessoas" with more
                            if let Some((label, n)) = picked.button() {
                                ui.add_space(8.0);
                                if let Some(note) = picked.note() {
                                    ui.label(RichText::new(tr(note)).size(12.0).color(p.muted_fg));
                                    ui.add_space(4.0);
                                }
                                let label = if self.nav.busy && picked.ready() { tr("Criando…").to_string() } else { trf(label, &[("n", &n.to_string())]) };
                                let b = ui.add(Button::new(label).size(ButtonSize::Sm).enabled(picked.ready() && !self.nav.busy).full_width());
                                self.hits.insert("group_create".into(), b.rect);
                                make |= b.clicked();
                                ui.add_space(8.0);
                            }
                            let mut add = None;
                            for (i, (email, name)) in people.into_iter().enumerate() {
                                let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                                // the `+` at the row's end (a person from your rooms, not a stranger's email)
                                let plus = (i < known && picked.room_for_more()).then(|| egui::Rect::from_center_size(pos2(row.right() - 16.0, row.center().y), Vec2::splat(24.0)));
                                let pr = plus.map(|b| {
                                    let tip = trf("Adicionar {name} ao grupo", &[("name", &name)]);
                                    ui.interact(b, egui::Id::new(("dm_add", &email)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tip)
                                });
                                let on_plus = pr.as_ref().is_some_and(|r| r.hovered());
                                if resp.hovered() && !on_plus {
                                    ui.painter().rect_filled(row, radius::MD, p.accent);
                                }
                                crate::avatar::paint(ui.ctx(), ui.painter(), egui::Rect::from_center_size(pos2(row.left() + 18.0, row.center().y), Vec2::splat(28.0)), &email);
                                let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), FontId::proportional(14.0), p.foreground);
                                job.wrap = egui::text::TextWrapping::truncate_at_width(row.width() - 40.0 - if plus.is_some() { 36.0 } else { 8.0 });
                                let g = ui.fonts_mut(|f| f.layout_job(job));
                                ui.painter().galley(pos2(row.left() + 40.0, row.center().y - g.size().y / 2.0), g, p.foreground);
                                if let (Some(b), Some(r)) = (plus, &pr) {
                                    if r.hovered() {
                                        ui.painter().rect_filled(b, radius::SM, p.accent);
                                    }
                                    icons::paint(ui.painter(), b, Icon::Plus, 14.0, if r.hovered() { p.foreground } else { p.muted_fg });
                                    self.hits.entry("dm_add".into()).or_insert(b);
                                    if r.clicked() && !self.nav.busy {
                                        add = Some((email.clone(), name.clone()));
                                    }
                                }
                                self.hits.entry("dm_person".into()).or_insert(row);
                                if resp.clicked() && !on_plus && i < known && !self.nav.busy {
                                    // someone from your rooms: the DM opens at once
                                    dm_to = Some(email);
                                } else if resp.clicked() && !on_plus && i >= known {
                                    // an email outside them: a request with a first message
                                    *to = Some(email);
                                }
                            }
                            if let Some((e, n)) = add {
                                picked.add(&e, &n);
                                query.clear();
                                self.nav.notice = None;
                                ui.memory_mut(|m| m.request_focus(egui::Id::new("dm_query")));
                            }
                            if let Some(who) = dm_to {
                                self.person_write("dm", who.clone(), move |pe| pe.api_post("/api/friends", json!({"email": who})));
                            } else if make && picked.ready() && !self.nav.busy {
                                let body = picked.body();
                                self.person_write("group", body.to_string(), move |pe| pe.api_post("/api/groups", body));
                            }
                            dialog::footer(ui, |ui| {
                                if button(ui, tr("Cancelar"), false, p).clicked() {
                                    close = true;
                                }
                            });
                        }
                        Some(email) => {
                            ui.label(RichText::new(trf("Escrever para {email}", &[("email", &email)])).size(13.0).color(p.muted_fg));
                            ui.add_space(6.0);
                            let r = field(ui, text, tr("Sua primeira mensagem"), "dm_text", 3);
                            if !r.has_focus() && text.is_empty() {
                                r.request_focus();
                            }
                            let mut send = false;
                            dialog::footer(ui, |ui| {
                                let b = button(ui, if self.nav.busy { tr("Enviando…") } else { tr("Enviar pedido") }, true, p);
                                self.hits.insert("dm_send".into(), b.rect);
                                send = b.clicked();
                                if button(ui, tr("Cancelar"), false, p).clicked() {
                                    close = true;
                                }
                            });
                            if send && !self.nav.busy && !text.trim().is_empty() {
                                let body = json!({"email": email, "text": text.trim()});
                                self.person_write("dm", format!("{email} {}", text.trim()), move |pe| pe.api_post("/api/friends", body));
                            }
                        }
                    }
                }
                // web PinnedItems' dialog: "Link pra fixar", "Nome (opcional)", Cancelar / Fixar; Enter in a field pins
                Dialog::Pin { url, title } => {
                    let w = ui.available_width();
                    crate::ds::input::label(ui, tr("Link pra fixar"));
                    let u = crate::ds::input::Input::new(url).id(egui::Id::new("pin_url")).hint(tr("Cole um link (site, repo, painel…)")).width(w).show(ui).response;
                    if ui.memory(|m| m.focused().is_none()) && url.is_empty() {
                        u.request_focus();
                    }
                    self.hits.insert("pin_url".into(), u.rect);
                    ui.add_space(12.0);
                    crate::ds::input::label(ui, tr("Nome (opcional)"));
                    let t = crate::ds::input::Input::new(title).id(egui::Id::new("pin_title")).width(w).show(ui).response;
                    let enter = (u.lost_focus() || t.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let mut pin = enter;
                    dialog::footer(ui, |ui| {
                        let b = button(ui, tr("Fixar"), true, p);
                        self.hits.insert("pin_submit".into(), b.rect);
                        pin |= b.clicked();
                        if button(ui, tr("Cancelar"), false, p).clicked() {
                            close = true;
                        }
                    });
                    if pin && !url.trim().is_empty() && !self.nav.busy {
                        if let Some(room) = self.room_id.clone() {
                            let (u, t) = (url.trim().to_string(), title.trim().to_string());
                            self.person_write("pin", u.clone(), move |pe| pe.command(&room, json!({"t": "pin.add", "kind": "link", "ref": u, "title": t})).map(|_| Value::Null));
                        }
                    }
                }
            }
            if let Some(n) = &self.nav.notice {
                ui.add_space(8.0);
                ui.label(RichText::new(n).size(13.0).color(p.muted_fg));
            }
        });
        self.hits.insert("dialog".into(), modal.rect);
        if modal.close {
            close = true;
        }
        if !close {
            // a write's answer may have closed it meanwhile (nav_frame runs before this)
            self.nav.dialog = Some(d);
        }
    }

    /// The bench's verdicts for the composer and navigation checks: None while the state is not there yet.
    pub(crate) fn nav_verdict(&mut self, name: &str, ctx: &egui::Context) -> Option<(bool, String)> {
        self.nav.probe_frames += 1;
        let waited = self.nav.probe_frames > 900; // ~15 s at 60 fps
        let out = |ok: bool, d: String| if ok || waited { Some((ok, d)) } else { None };
        match name {
            "composer_attach" => {
                let states: Vec<String> = self.comp.files.iter().map(|f| format!("{} {}", f.name, match &f.state { crate::composer::Up::Uploading => "uploading".to_string(), crate::composer::Up::Ready(m) => format!("ready {}", m["id"].as_str().unwrap_or("")), crate::composer::Up::Failed(e) => format!("failed: {e}") })).collect();
                let ok = self.comp.files.iter().any(|f| matches!(f.state, crate::composer::Up::Ready(_))) && self.hits.contains_key("attachment");
                out(ok, format!("chips: {states:?}"))
            }
            "composer_emoji_picker" => out(self.draft.contains('💯') || emoji::png(self.draft.trim()).is_some(), format!("draft: {:?}", self.draft)),
            "composer_mention" => out(self.draft == "@room ", format!("draft: {:?}", self.draft)),
            "composer_md_bold" => out(self.draft == "**negrito**", format!("draft: {:?}", self.draft)),
            "composer_format_click" => out(self.draft == "**negrito**", format!("draft: {:?}", self.draft)),
            "composer_md_strike" => out(self.draft == "~~riscado~~", format!("draft: {:?}", self.draft)),
            "composer_paste_link" => out(self.draft == "[veja](https://deco.chat)", format!("draft: {:?}", self.draft)),
            "composer_draft_per_thread" => out(self.draft == "rascunho do bench" && self.view == View::Main, format!("draft back in main: {:?}", self.draft)),
            "search_palette" => out(self.view != View::Main, format!("view: {:?}, results: {}", self.view, self.palette_rows().len())),
            // the sidebar's search filters the inbox and leaves the chat whole (its own state, not the messages')
            "room_search" => out(self.inbox_search && !self.inbox_query.is_empty() && self.hits.contains_key("message"), format!("query {:?}", self.inbox_query)),
            "session_relogin" => {
                // live again with the new token: /api/me answered (your name, which the expired session never read)
                let ok = !self.expired && !crate::person::expired() && self.login.error.is_none() && !self.my_name.is_empty();
                out(ok, format!("expired: {}, waiting: {}, error: {:?}, offline: {}, name: {:?}", self.expired, self.login.waiting, self.login.error, self.offline, self.my_name))
            }
            "file_beside" => {
                let open = matches!(&self.nav.side, Some(Side::File(f)) if f["name"] == "roteiro.md");
                out(open && !self.nav.full, format!("side {:?}, full {}", self.nav.side.as_ref().map(|_| "file"), self.nav.full))
            }
            // full after the click, beside again after Esc: the steps record it
            "file_full" => out(matches!(self.nav.side, Some(Side::File(_))) && !self.nav.full && self.nav.was_full, format!("was full {}, full {}", self.nav.was_full, self.nav.full)),
            // Esc with a file expanded closes it and only it: the reply above the composer and the draft stay
            // (the probe starts with both: main.rs run_probe)
            "esc_full_keeps_reply" | "esc_stage_keeps_reply" => {
                let was = if name == "esc_full_keeps_reply" { self.nav.was_full } else { self.nav.was_big };
                let closed = !self.nav.full && self.nav.viewer.big.is_none();
                let kept = self.acts.reply.is_some() && self.draft == "rascunho";
                out(was && closed && kept, format!("was open {was}, closed {closed}, reply {:?}, draft {:?}", self.acts.reply, self.draft))
            }
            // an HTML page reads beside the chat, drawn by its sandboxed webview (Linux: in the browser)
            "file_html" => {
                let open = matches!(&self.nav.side, Some(Side::File(f)) if f["name"] == "pagina.html");
                let drawn = cfg!(target_os = "linux") || self.nav.viewer.webs[crate::viewer::SIDE].is_some();
                out(open && drawn, format!("open {open}, webview {drawn}"))
            }
            "file_dialog" => out(self.nav.viewer.big.is_some(), format!("big {:?}", self.nav.viewer.big.as_ref().map(|f| f["name"].clone()))),
            // a file that isn't a document or media is saved, never handed to the system
            "file_unsafe" => out(self.nav.swallowed.as_deref().is_some_and(|s| s.starts_with("save fatura")), format!("{:?}", self.nav.swallowed)),
            // the home took the room: its player stops (and nothing is left playing)
            "audio_leaves" => out(self.nav.home && !self.nav.sounds.is_empty() && !self.nav.sounds.values().any(|s| s.playing()), format!("home {}, sounds {}, playing {}", self.nav.home, self.nav.sounds.len(), self.nav.sounds.values().any(|s| s.playing()))),
            // a PDF opens the large viewer; Baixar (no writes) is swallowed as a save
            "file_open_other" => out(self.nav.viewer.big.is_some(), format!("big {:?}", self.nav.viewer.big.as_ref().map(|f| f["name"].clone()))),
            "file_download" => out(self.nav.swallowed.is_some(), format!("{:?}", self.nav.swallowed)),
            "audio_play" => {
                let s = self.nav.sounds.values().find(|s| s.playing());
                out(s.is_some_and(|s| s.position() > 0.2), format!("playing {}, at {:?}", s.is_some(), s.map(|s| s.position())))
            }
            "app_card" => out(self.app.is_some() && self.nav.full, format!("app {}, full {}", self.app.is_some(), self.nav.full)),
            "home_view" => out(self.nav.home && (self.hits.contains_key("home_room") || self.hits.contains_key("home_list")), format!("home: {}", self.nav.home)),
            "home_back" => {
                let room = std::env::var("DECO_ROOM").ok();
                out(!self.nav.home && self.room_id.is_some() && (room.is_none() || self.room_id == room), format!("home: {}, room {:?} (launched on {room:?})", self.nav.home, self.room_id))
            }
            "company_open" => {
                let (ok, d) = self.company.probe();
                out(ok && self.hits.contains_key("company_rooms"), d)
            }
            "home_forward" => out(self.nav.home, format!("home: {}, room under it {:?}", self.nav.home, self.room_id)),
            "new_room_dialog" => out(self.nav.swallowed.as_deref().is_some_and(|s| s.starts_with("room ")), format!("write: {:?}", self.nav.swallowed)),
            "new_dm_dialog" => out(self.nav.swallowed.as_deref().is_some_and(|s| s.starts_with("dm ")), format!("write: {:?}", self.nav.swallowed)),
            "people_copy_invite" => {
                let who = std::env::var("DECO_PROBE_MSG").unwrap_or_default();
                let room = self.room_id.clone().unwrap_or_default();
                let ok = self.nav.copied.as_deref().is_some_and(|t| t.contains(&format!("/b/{room}")) && t.contains(&who) && t.contains("llms.txt"));
                out(ok, format!("copied: {:?}", self.nav.copied.as_deref().map(|t| t.lines().next().unwrap_or(""))))
            }
            "rail_search_tooltip" => {
                // the web's RailButton: "Buscar (⌘K)" on the right, 8 px past the 10 px arrow
                let tip = tooltip::shown(ctx);
                let want = format!("{} ({}K)", tr("Buscar"), crate::MOD_KEY);
                let gap = self.hits.get("rail_search").zip(tip.as_ref()).map(|(b, t)| t.rect.left() - b.right());
                let ok = tip.as_ref().is_some_and(|t| t.text == want && t.side == tooltip::Side::Right) && gap.is_some_and(|g| (g - 18.0).abs() < 0.5);
                out(ok, format!("tooltip: {:?}, gap: {gap:?}", tip.map(|t| (t.text, t.side))))
            }
            "rail_names" => out(self.rail_ui.named(), format!("rail: wide {}, {} pt", self.rail_ui.wide, self.rail_ui.width)),
            "agent_hover_card" => out(self.hits.contains_key("agent_card"), format!("hover card drawn: {}", self.hits.contains_key("agent_card"))),
            "people_panel" => out(self.nav.side == Some(Side::People) && self.hits.contains_key("member"), format!("side: {:?}", self.nav.side)),
            "notices_open" => out(self.open_notices.len() >= 2, format!("notices open: {}", self.open_notices.len())),
            "pins_open" => out(self.hits.contains_key("pins_add"), format!("Fixados open: {}", self.hits.contains_key("pins_add"))),
            "inbox_search_open" => out(self.inbox_search, format!("search open: {}", self.inbox_search)),
            "new_room_open" => out(matches!(self.nav.dialog, Some(Dialog::NewRoom { .. })), format!("dialog: {}", self.nav.dialog.is_some())),
            "status_menu" => out(self.hits.contains_key("status_done"), format!("menu open: {}", self.hits.contains_key("status_done"))),
            "pins_panel" => out(self.nav.swallowed.as_deref().is_some_and(|s| s.starts_with("pin ")), format!("write: {:?}", self.nav.swallowed)),
            "pins_unpin" => out(self.nav.swallowed.as_deref().is_some_and(|s| s.starts_with("unpin ")), format!("write: {:?}", self.nav.swallowed)),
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

/// The update card is up when the core's menu has an update line a click acts on (tray.rs `update_item`, as a room's
/// foot): that item's id, where the card's click goes.
/// A home card's two lines (web HomeDesk `row`), in `row` (its top 62 pt): the title with the time (or, `checking`, the
/// ✓'s room) on the first, who said what on the second with the row's ONE red badge at its end (Card::badge: its
/// messages or items, else 1 when the conversation is unread for you). Bia, Dec 2026: one badge per row, never a
/// second number by the time (the web draws two: data-inbox-count by the time, StateBadge on the second line). The
/// badge's rect and its tooltip's words, when it has one. Every For you row is drawn here (inbox_card).
#[allow(clippy::too_many_arguments)]
pub(crate) fn card_lines(ui: &egui::Ui, painter: &egui::Painter, c: &inbox::Card, verb: Option<&'static str>, row: egui::Rect, fresh: bool, checking: bool, who: &inbox::Who, now: f64, p: &Palette) -> Option<(egui::Rect, String)> {
    let (l1, l2) = (row.top() + 20.0, row.top() + 42.0);
    let x = row.left() + 52.0;
    let right = row.right() - 12.0;
    let line = |t: String, font: FontId, color: Color32, w: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(t, font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(w.max(8.0));
        ui.fonts_mut(|f| f.layout_job(job))
    };
    // the row is the room sidebar's (web InboxRow): the place on top, its time at the end; then who said what,
    // WhatsApp style, with the row's one red number. New since your last visit: the title is bold.
    let fresh = fresh && c.kind != Kind::Task && c.ts > 0.0;
    let when = match (c.kind, &c.task, &c.open) {
        (Kind::Task, Some(t), _) => match t.status.as_str() {
            "review" => tr("revisar").to_string(),
            "doing" => tr("fazendo").to_string(),
            _ => String::new(),
        },
        (Kind::Thread, _, Some(o)) => tr(o.label()).to_string(),
        _ if c.ts > 0.0 => inbox::since(c.ts, now),
        _ => String::new(),
    };
    let tg = line(when, FontId::proportional(12.0), if fresh { p.foreground } else { p.muted_fg }, 120.0);
    // the time gives way to ✓ on hover and on the keyboard's row (web: ✓ over the row's top right)
    let tw = if checking { 28.0 } else if tg.size().x > 0.0 { tg.size().x + 6.0 } else { 0.0 };
    if !checking {
        painter.galley(pos2(right - tg.size().x, l1 - tg.size().y / 2.0), tg.clone(), if fresh { p.foreground } else { p.muted_fg });
    }
    let title = match c.kind {
        _ if c.item.is_some() => c.place.clone(),
        Kind::Task | Kind::Thread => c.text.clone(),
        _ if !c.place.is_empty() => c.place.clone(),
        _ => c.room.clone(),
    };
    // a thread of the one list: the room's name before the time (web InboxRow `place`: 11 px, muted, at most 128)
    let mut tw = tw;
    if c.item.is_some() && !c.room.is_empty() {
        let pg = line(c.room.clone(), FontId::proportional(12.0), p.muted_fg, 128.0);
        painter.galley(pos2(right - tw - pg.size().x, l1 - pg.size().y / 2.0), pg.clone(), p.muted_fg);
        tw += pg.size().x + 6.0;
    }
    // unread for you: bold (web InboxRow `strong`)
    let strong = fresh || (c.item.is_some() && c.needs_you() > 0);
    let tfont = if strong { semibold(14.0) } else { FontId::proportional(14.0) };
    let ng = line(title, tfont, p.foreground, right - x - tw - 6.0);
    painter.galley(pos2(x, l1 - ng.size().y / 2.0), ng, p.foreground);
    // second line: a thread's room · tasks, a task's room › thread, else "Who: what" (the text as the chat writes
    // it: one line, @mentions in purple, yours bold); the row's one red badge at its end (Card::badge: its
    // messages or items, else 1 when the conversation is unread for you), its tooltip saying which. The web draws
    // two (data-inbox-count by the time, StateBadge here); Bia asked for one.
    let badge = c.badge();
    let bw = badge.as_ref().map_or(0.0, |(n, _)| badge::measure(painter, &badge::label(*n), badge::SIZE) + 6.0);
    let mut out = None;
    // a request with no red number: a small bg-special dot at the end, never a number (web data-inbox-request)
    let bw = if badge.is_none() && verb.is_some() {
        painter.circle_filled(pos2(right - 4.0, l2), 4.0, p.special);
        14.0
    } else {
        bw
    };
    if let Some((n, words)) = badge {
        let w = bw - 6.0;
        out = Some((badge::paint(painter, pos2(right - w / 2.0, l2), &badge::label(n), badge::SIZE, None, p), words));
    }
    let mut job = egui::text::LayoutJob { wrap: egui::text::TextWrapping::truncate_at_width((right - bw - x).max(8.0)), ..Default::default() };
    let plain = |job: &mut egui::text::LayoutJob, t: &str, size: f32, color: Color32| job.append(t, 0.0, egui::TextFormat::simple(FontId::proportional(size), color));
    // what it asks of you, before the preview (web data-inbox-verb: font-medium text-special)
    if let Some(v) = verb {
        job.append(&format!("{} ", tr(v)), 0.0, egui::TextFormat::simple(semibold(13.0), p.special));
    }
    match c.kind {
        // a thread of the one list: its newest line (web ThreadInbox `preview`): "✓✓ Você:", the agent's name, the
        // person's
        _ if c.item.is_some() => {
            let last = c.item.as_ref().and_then(|i| i.last.as_ref());
            if let Some(last) = last {
                let agent = last.kind.as_deref() == Some("agent");
                let name = if last.author == who.email && !agent {
                    job.append("✓✓ ", 0.0, egui::TextFormat::simple(FontId::proportional(13.0), p.muted_fg));
                    tr("Você").to_string()
                } else if agent {
                    last.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| "agent".into())
                } else {
                    last.author_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| who.person_name(&last.author))
                };
                job.append(&format!("{name}: "), 0.0, egui::TextFormat::simple(semibold(13.0), p.muted_fg));
                plain(&mut job, &inbox::preview(&last.text), 13.0, p.muted_fg);
            }
        }
        Kind::Thread => plain(&mut job, &format!("{} · {}", c.room, c.place), 13.0, p.muted_fg),
        Kind::Task => {
            plain(&mut job, &c.room, 13.0, p.muted_fg);
            if !c.place.is_empty() {
                plain(&mut job, " › ", 13.0, p.muted_fg);
                plain(&mut job, &c.place, 13.0, p.muted_fg);
            }
            if let Some(due) = c.task.as_ref().and_then(|t| t.due.as_deref()) {
                plain(&mut job, &format!(" · {due}"), 13.0, p.muted_fg);
            }
        }
        _ => {
            // the pinned "Você" with nothing of its own says what it is for, with no name before it
            let name = if c.key == inbox::YOU { String::new() } else { c.who(who) };
            if !name.is_empty() {
                job.append(&format!("{name}: "), 0.0, egui::TextFormat::simple(semibold(13.0), p.foreground));
            }
            let text = inbox::preview(c.said());
            let handles = who.handles();
            let mut at = 0;
            for (a, b) in inbox::mention_spans(&text) {
                plain(&mut job, &text[at..a], 13.0, p.muted_fg);
                let mine = handles.contains(&inbox::fold(&text[a + 1..b]));
                let mut f = egui::TextFormat::simple(if mine { semibold(13.0) } else { FontId::proportional(13.0) }, p.purple_text);
                f.background = p.purple_text.gamma_multiply(if mine { 0.25 } else { 0.12 });
                job.append(&text[a..b], 0.0, f);
                at = b;
            }
            plain(&mut job, &text[at..], 13.0, p.muted_fg);
        }
    }
    let g = ui.fonts_mut(|f| f.layout_job(job));
    painter.galley(pos2(x, l2 - g.size().y / 2.0), g, p.muted_fg);
    out
}

#[cfg(test)]
pub(crate) fn foot_update_id(menu: &[crate::tray::Item]) -> Option<String> {
    crate::tray::update_item(menu).map(|i| i.id.clone())
}

/// The update card's room in a foot: its height and 2 pt, 0 without one.
pub(crate) fn update_space(update: Option<&crate::tray_menu::View>) -> f32 {
    update.map(crate::update_ui::card_height).filter(|h| *h > 0.0).map_or(0.0, |h| h + 2.0)
}

/// The home's foot card: 60 pt for you at the bottom, the update card's room over it when it is up (as a room's
/// foot: 50 for each state), and `invites` (invites.rs rows, under the update card).
pub(crate) fn home_foot_rect(l: f32, r: f32, bottom: f32, update: Option<&crate::tray_menu::View>, invites: f32) -> egui::Rect {
    egui::Rect::from_min_max(pos2(l, bottom - 8.0 - 60.0 - update_space(update) - invites), pos2(r, bottom - 8.0))
}

/// Draws the home's foot in `foot` (home_foot_rect): the muted card, the update card first when `update` is up
/// (update_ui.rs, as main.rs `sidebar_foot`'s: 4 pt in), then you (photo, name, Online) in the bottom 60. The update
/// card's rect and the item a click on it sends, when drawn, and whether you were clicked (web AccountRow: your
/// settings); `id` is its widget id (the home is drawn over the room's sidebar, which can draw this foot too).
pub(crate) fn home_foot(ui: &mut egui::Ui, foot: egui::Rect, id: &str, me: &str, update: Option<&crate::tray_menu::View>, p: &Palette) -> (Option<(egui::Rect, Option<String>)>, bool) {
    let painter = ui.painter().clone();
    painter.rect_filled(foot, radius::SURFACE, p.muted);
    let resp = update.filter(|v| crate::update_ui::card_height(v) > 0.0).map(|v| {
        let row = egui::Rect::from_min_size(pos2(foot.left() + 4.0, foot.top() + 4.0), vec2(foot.width() - 8.0, crate::update_ui::card_height(v)));
        (row, crate::update_ui::card(ui, row, v, id, p))
    });
    let y = foot.bottom() - 30.0; // the middle of the bottom 60: where you sat before
    let you = egui::Rect::from_min_max(pos2(foot.left() + 4.0, y - 26.0), pos2(foot.right() - 4.0, y + 26.0));
    let account = ui.interact(you, egui::Id::new((id, "account_row")), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    if account.hovered() {
        painter.rect_filled(you, radius::MD, p.sidebar_accent);
    }
    crate::avatar::paint(ui.ctx(), &painter, egui::Rect::from_center_size(pos2(foot.left() + 28.0, y), Vec2::splat(28.0)), me);
    let vx = version_at(&painter, foot.right() - 12.0, y, p);
    let mut job = egui::text::LayoutJob::simple_singleline(me.to_string(), FontId::proportional(14.0), p.foreground);
    job.wrap = egui::text::TextWrapping::truncate_at_width(vx - 8.0 - (foot.left() + 52.0));
    let g = painter.layout_job(job);
    painter.galley(pos2(foot.left() + 52.0, y - 8.0 - g.size().y / 2.0), g, p.foreground);
    painter.text(pos2(foot.left() + 52.0, y + 9.0), Align2::LEFT_CENTER, tr("Online"), FontId::proportional(12.0), p.muted_fg);
    (resp, account.clicked())
}

/// The app's version, small and muted, its right edge at `right`, centred on `y` (your row at the sidebar's foot).
/// Its left edge: the name and status stop before it.
pub(crate) fn version_at(painter: &egui::Painter, right: f32, y: f32, p: &Palette) -> f32 {
    let g = painter.layout_no_wrap(crate::tray::shown_version().to_string(), FontId::proportional(10.0), p.subtle_fg);
    let x = right - g.size().x;
    painter.galley(pos2(x, y - g.size().y / 2.0), g, p.subtle_fg);
    x
}

/// ✓'s request: one wait (`/api/waits/resolve {book_id, ref}`) or several (`/api/waits/resolve-many {items}`).
fn resolve_request(items: &[inbox::Clear]) -> (&'static str, Value) {
    match items {
        [one] => ("/api/waits/resolve", clear_json(one)),
        many => ("/api/waits/resolve-many", json!({"items": many.iter().map(clear_json).collect::<Vec<_>>()})),
    }
}

/// One item as the server reads it: `{book_id, ref}`, with `thread` for an ask, an answer or a mention.
fn clear_json(c: &inbox::Clear) -> Value {
    let mut v = json!({"book_id": c.book_id, "ref": c.r#ref});
    if let Some(t) = &c.thread {
        v["thread"] = json!(t);
    }
    v
}

/// What a click on a home card asked for.
enum CardHit {
    None,
    /// Open it on the right.
    Open,
    /// A double click: go to its room.
    Leave,
    /// Its ✓.
    Check,
}

/// A quiet line at the top of the home's list (web ErrorState compact).
/// What the Inbox's filter drew, and the option picked.
struct FilterMenu {
    rect: egui::Rect,
    items: Vec<(inbox::Filter, egui::Rect)>,
    /// Open this frame (as it closes too): its keys are not the list's.
    open: bool,
    picked: Option<inbox::Filter>,
}

/// The Inbox's filter: one button with the current option and a chevron, its left middle at `at`; it opens the DS
/// dropdown with each option, the current one checked.
fn filter_menu(ui: &mut egui::Ui, at: egui::Pos2, current: inbox::Filter) -> FilterMenu {
    let id = egui::Id::new("home_filter");
    let ctx = ui.ctx().clone();
    let held = std::env::var("DECO_INBOX_FILTER").is_ok_and(|v| v == "menu");
    let was = crate::ds::menu::is_open(&ctx, id) || held;
    let b = Button::new(current.label()).variant(Variant::Outline).size(ButtonSize::Sm).trailing(Icon::ChevronDown).selected(was);
    let size = b.measure(ui);
    let drawn = ui.put(egui::Rect::from_min_size(pos2(at.x, at.y - size.y / 2.0), size), b);
    let trigger = ui.interact(drawn.rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).union(drawn);
    let mut items = vec![];
    let picked = crate::ds::menu::Dropdown::new(&trigger)
        .min_width(160.0)
        .open(held)
        .show(|m| {
            let mut picked = None;
            for f in inbox::Filter::EACH {
                let r = m.item(Item::new(f.label()).checked(f == current));
                items.push((f, r.rect));
                if r.clicked() {
                    picked = Some(f);
                }
            }
            picked
        })
        .flatten();
    let open = was || crate::ds::menu::is_open(&ctx, id);
    if open {
        // opened from the keyboard, the button would keep the focus: Enter would close the menu, not choose, and j/k
        // would stay off after it
        ctx.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
    }
    FilterMenu { rect: trigger.rect, items, open, picked }
}

/// The list with nothing under "Você": what the filter means, and where the rest is.
fn empty_list(ui: &mut egui::Ui, filter: inbox::Filter, p: &Palette) {
    let (title, body) = match filter {
        inbox::Filter::Pending => (tr("Tudo em dia"), tr("Nada espera você agora. As outras conversas ficam em Todas.")),
        inbox::Filter::All => (tr("Nenhuma conversa por aqui"), tr("Se chegar algo, aparece aqui.")),
        inbox::Filter::Done => (tr("Nada concluído ainda"), tr("As threads que você concluir aparecem aqui.")),
    };
    let w = ui.available_width();
    let wrap = (w - 64.0).max(80.0);
    let centred = |text: &str, font: FontId, color: Color32| {
        let mut job = egui::text::LayoutJob::simple(text.to_string(), font, color, wrap);
        job.halign = egui::Align::Center;
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let (tg, bg) = (centred(title, semibold(14.0), p.foreground), centred(body, FontId::proportional(13.0), p.muted_fg));
    let (r, _) = ui.allocate_exact_size(vec2(w, 40.0 + 24.0 + 12.0 + tg.size().y + 4.0 + bg.size().y + 16.0), Sense::hover());
    let mut y = r.top() + 40.0;
    icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(r.center().x, y + 12.0), Vec2::splat(24.0)), Icon::CircleCheck, 24.0, p.muted_fg);
    y += 36.0;
    let th = tg.size().y;
    ui.painter().galley(pos2(r.center().x, y), tg, p.foreground);
    ui.painter().galley(pos2(r.center().x, y + th + 4.0), bg, p.muted_fg);
}

/// Loading (web data-inbox-loading): four rows of bars.
fn loading_rows(ui: &mut egui::Ui, width: f32, p: &Palette) {
    for i in 0..4 {
        let (r, _) = ui.allocate_exact_size(vec2(width, 62.0), Sense::hover());
        let bar = |x: f32, y: f32, w: f32| egui::Rect::from_min_size(pos2(r.left() + x, r.top() + y), vec2(w, 14.0));
        ui.painter().circle_filled(pos2(r.left() + 26.0, r.top() + 20.0), 12.0, p.muted);
        ui.painter().rect_filled(bar(52.0, 13.0, (r.width() - 64.0) * 0.4), 4.0, p.muted);
        ui.painter().rect_filled(bar(52.0, 35.0, (r.width() - 64.0) * if i % 2 == 1 { 0.75 } else { 0.92 }), 4.0, p.muted);
    }
}

fn notice_line(ui: &mut egui::Ui, text: &str, p: &Palette) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).size(14.0).color(p.muted_fg));
    ui.add_space(8.0);
}

/// get_file's content → an image texture or the text.
/// A file job's answer: what it decoded (`landed`), or get_file's text.
fn file_data(ctx: &egui::Context, id: &str, content: &Value, landed: &std::sync::Mutex<HashMap<String, Landed>>) -> FileData {
    if content["landed"] == true {
        return match landed.lock().ok().and_then(|mut m| m.remove(id)) {
            Some(Landed::Raw(bytes)) => FileData::Raw(bytes),
            Some(Landed::Image(i)) => FileData::Image(ctx.load_texture(format!("file-{id}"), i, egui::TextureOptions::LINEAR)),
            None => FileData::Failed("não deu para ler o arquivo".into()),
        };
    }
    let parts = content.as_array().cloned().unwrap_or_default();
    let text = parts.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
    // get_file answers text as JSON {text, next_offset?}; an untrusted fence around it is stripped like messages'
    let t = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["text"].as_str().map(String::from)).unwrap_or(text);
    FileData::Text(display_text(&t))
}

/// get_file's answer as the file's bytes (its job's thread): a base64 part (an image, a blob), or, for a page
/// (`text_ok`), its text.
fn content_bytes(content: &Value, text_ok: bool) -> Option<Vec<u8>> {
    let parts = content.as_array()?;
    let b64 = parts.iter().find_map(|c| c["data"].as_str().or(c["resource"]["blob"].as_str()));
    if let Some(d) = b64 {
        return base64::engine::general_purpose::STANDARD.decode(d).ok();
    }
    if !text_ok {
        return None;
    }
    let text = parts.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
    let t = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["text"].as_str().map(String::from)).unwrap_or(text);
    (!t.is_empty()).then(|| t.into_bytes())
}

/// Paints the texture over `r`, cropped to fill it (object-cover).
fn paint_cover(ui: &egui::Ui, t: &TextureHandle, r: egui::Rect) {
    let s = t.size_vec2();
    let (a, b) = (s.x / s.y, r.width() / r.height());
    let (u, v) = if a > b { (b / a, 1.0) } else { (1.0, a / b) };
    ui.painter().image(t.id(), r, egui::Rect::from_center_size(pos2(0.5, 0.5), vec2(u, v)), Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_audio_caption_is_one_line_cut_at_the_player() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let (long, cut) = caption(ui, "WhatsApp Audio 2026-12-07 at 11.48.44.opus", "2.5 MB", 200.0, Color32::WHITE);
            assert_eq!(long.rows.len(), 1, "one line, never two in the 16 pt row");
            assert!(cut && long.size().x <= 200.0 && long.text().starts_with("WhatsApp") && long.text().ends_with("… · 2.5 MB"), "{:?}", long.text());
            let (short, cut) = caption(ui, "nota.m4a", "22 KB", 300.0, Color32::WHITE);
            assert!(!cut && short.text() == "nota.m4a · 22 KB");
        });
        out.textures_delta.clear();
    }

    /// The texts painted in a pass, with their centres.
    fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, egui::Pos2)> {
        shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()).center())),
                _ => None,
            })
            .collect()
    }

    /// Bia's 1.11.84 screenshot: For you rows with two red numbers, one by the time and one at the preview's end. Every
    /// For you row is drawn by card_lines (inbox_card calls it): each paints at most one red badge, on the second line
    /// at its end, the number Card::badge gives, and nothing red on the title line, hovered (✓) or not.
    #[test]
    fn a_for_you_row_paints_one_red_badge_at_the_preview_end() {
        let data = crate::inbox::tests::thread_news();
        let rows = inbox::lists(&data, &HashSet::new()).foryou;
        assert!(rows.iter().any(|c| c.count > 1 && c.needs_you() > 0), "the fixture has a row with several items, unread for you");
        let p = &crate::theme::LIGHT;
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let row = egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(560.0, 62.0));
        for c in &rows {
            for checking in [false, true] {
                let mut got = None;
                let mut out = ctx.run_ui(Default::default(), |ui| {
                    let painter = ui.painter().clone();
                    got = card_lines(ui, &painter, c, None, row, true, checking, &data.who, 100.0, p);
                });
                out.textures_delta.clear();
                let reds: Vec<egui::Rect> = out
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Rect(r) if r.fill == p.destructive => Some(r.rect),
                        _ => None,
                    })
                    .collect();
                let want = c.badge();
                assert_eq!(reds.len(), usize::from(want.is_some()), "{}: one red badge at most, never two: {reds:?}", c.key);
                assert_eq!(got.as_ref().map(|(r, w)| (*r, w.clone())), want.as_ref().map(|(_, w)| (reds[0], w.clone())), "{}: the rect and tooltip handed back", c.key);
                if let Some((n, _)) = want {
                    let r = reds[0];
                    assert_eq!(r.center().y, row.top() + 42.0, "{}: on the preview line, not by the time", c.key);
                    assert_eq!(r.right(), row.right() - 12.0, "{}: at the row's end", c.key);
                    let label = badge::label(n);
                    let on = texts(&out.shapes).into_iter().filter(|(t, _)| *t == label).collect::<Vec<_>>();
                    assert_eq!(on.len(), 1, "{}: its number drawn once: {on:?}", c.key);
                }
            }
        }
    }

    /// One frame of the Inbox's filter; the texts painted and what it gave back.
    fn filter_frame(ctx: &egui::Context, current: inbox::Filter, events: Vec<egui::Event>) -> (FilterMenu, Vec<String>) {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0))), events, ..Default::default() };
        let mut got = None;
        let mut out = ctx.run_ui(input, |ui| got = Some(filter_menu(ui, pos2(100.0, 50.0), current)));
        out.textures_delta.clear();
        (got.unwrap(), texts(&out.shapes).into_iter().map(|t| t.0).collect())
    }

    fn press(key: egui::Key) -> Vec<egui::Event> {
        [true, false].map(|pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }).to_vec()
    }

    fn click(at: egui::Pos2) -> [Vec<egui::Event>; 3] {
        let b = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        [vec![egui::Event::PointerMoved(at)], vec![b(true)], vec![b(false)]]
    }

    /// Bia: one control, its current option on it; a click lists the three, picking one is the choice.
    #[test]
    fn the_inbox_filter_is_one_dropdown() {
        use inbox::Filter;
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let (f, texts) = filter_frame(&ctx, Filter::Pending, vec![]);
        assert_eq!(texts, [Filter::Pending.label()], "closed: only the current option");
        assert!(!f.open && f.items.is_empty() && f.picked.is_none());
        for e in click(f.rect.center()) {
            filter_frame(&ctx, Filter::Pending, e);
        }
        let (f, texts) = filter_frame(&ctx, Filter::Pending, vec![]);
        assert!(f.open);
        assert_eq!(f.items.iter().map(|i| i.0).collect::<Vec<_>>(), Filter::EACH);
        for o in Filter::EACH {
            assert!(texts.iter().any(|t| t == o.label()), "{o:?} listed: {texts:?}");
        }
        // Concluídas clicked: picked once, and it closes
        let at = f.items[2].1.center();
        let picked: Vec<Filter> = click(at).into_iter().filter_map(|e| filter_frame(&ctx, Filter::Pending, e).0.picked).collect();
        assert_eq!(picked, [Filter::Done]);
        let (f, _) = filter_frame(&ctx, Filter::Done, vec![]);
        assert!(!f.open && f.items.is_empty());
    }

    /// From the keyboard: Tab to it, Enter opens, ↓ and Enter choose, and the list has its keys back; Esc only closes.
    #[test]
    fn the_inbox_filter_works_from_the_keyboard() {
        use inbox::Filter;
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let open = |ctx: &egui::Context| {
            filter_frame(ctx, Filter::Pending, vec![]);
            filter_frame(ctx, Filter::Pending, press(egui::Key::Tab));
            filter_frame(ctx, Filter::Pending, vec![]);
            assert!(filter_frame(ctx, Filter::Pending, press(egui::Key::Enter)).0.open);
            assert!(filter_frame(ctx, Filter::Pending, vec![]).0.open);
        };
        open(&ctx);
        filter_frame(&ctx, Filter::Pending, press(egui::Key::ArrowDown));
        filter_frame(&ctx, Filter::Pending, press(egui::Key::ArrowDown));
        let (f, _) = filter_frame(&ctx, Filter::Pending, press(egui::Key::Enter));
        assert_eq!(f.picked, Some(Filter::All));
        assert!(f.open, "the Enter that chose is the menu's, not the list's");
        assert!(!filter_frame(&ctx, Filter::All, vec![]).0.open);
        assert_eq!(ctx.memory(|m| m.focused()), None, "j/k walk the list again");
        open(&ctx);
        let (f, _) = filter_frame(&ctx, Filter::Pending, press(egui::Key::Escape));
        assert!(f.picked.is_none() && f.open, "this Esc is the menu's: it does not close the conversation");
        assert!(!filter_frame(&ctx, Filter::Pending, vec![]).0.open);
    }

    #[test]
    fn an_empty_list_says_what_the_filter_means() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let drawn = |f: inbox::Filter| {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                ui.set_max_width(400.0);
                empty_list(ui, f, &crate::theme::LIGHT);
            });
            out.textures_delta.clear();
            texts(&out.shapes).into_iter().map(|t| t.0).collect::<Vec<_>>().join("|")
        };
        assert!(drawn(inbox::Filter::Pending).contains(tr("Tudo em dia")));
        assert!(drawn(inbox::Filter::Done).contains(tr("Nada concluído ainda")));
    }

    /// Draws the home's foot as App::home does, from a core menu (bench/fake-core.sh's frame).
    fn home_with(menu: &str) -> (egui::Rect, Vec<(String, egui::Pos2)>, bool) {
        let menu: Vec<crate::tray::Item> = serde_json::from_str(menu).unwrap();
        let update = foot_update_id(&menu);
        let view = update.clone().map(|id| crate::tray_menu::View::Offer { id });
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let foot = home_foot_rect(9.0, 264.0, 800.0, view.as_ref(), 0.0);
        let mut drawn = false;
        let mut out = ctx.run_ui(Default::default(), |ui| {
            drawn = home_foot(ui, foot, "home_update_row", "ana@x.test", view.as_ref(), &crate::theme::LIGHT).0.is_some();
        });
        out.textures_delta.clear();
        assert_eq!(update.as_deref(), drawn.then_some("update"), "a click goes to the core's update item");
        (foot, texts(&out.shapes), drawn)
    }

    #[test]
    fn the_home_shows_the_update_card_over_you() {
        let (foot, texts, drawn) = home_with(
            r#"[{"id":"who","label":"ana@x.test","enabled":false},{"sep":true},{"id":"update","label":"Instalar atualização · deco.chat 9.9.9"},{"id":"open","label":"Abrir o deco.chat"}]"#,
        );
        assert!(drawn, "the core has an update line: the home draws the card");
        let at = |s: &str| texts.iter().find(|(t, _)| t == s).map(|(_, p)| *p).unwrap_or_else(|| panic!("{s} not drawn: {texts:?}"));
        let (card, you) = (at(tr("Nova versão")), at("ana@x.test"));
        assert!(at(tr("Clique pra atualizar")).y > card.y);
        assert_eq!(foot.height(), 110.0, "60 for you + 50 for the card, as a room's foot");
        assert!(foot.contains(card) && foot.contains(you), "both in the foot card");
        assert!(card.y < you.y - 40.0, "the card sits over you, first in the foot");
        assert!((foot.bottom() - 30.0 - 8.0 - you.y).abs() < 1.0, "you stay where you were: 8 over the middle of the bottom 60");
    }

    #[test]
    fn no_update_line_no_card() {
        // "Procurar atualizações" and "Instalando…" are not lines a click acts on (tray.rs update_item)
        for line in [r#"{"id":"check","label":"Procurar atualizações"}"#, r#"{"id":"update","label":"Instalando atualização…","enabled":false}"#] {
            let (foot, texts, drawn) = home_with(&format!("[{line}]"));
            assert!(!drawn && foot.height() == 60.0, "{line}");
            assert!(!texts.iter().any(|(t, _)| t == tr("Nova versão")));
        }
    }

    #[test]
    fn no_core_no_card() {
        // no menu (no core, e.g. `cargo run`): the card reads only the core's update line, so nothing to show
        let (foot, texts, drawn) = home_with("[]");
        assert!(!drawn && foot.height() == 60.0);
        assert!(!texts.iter().any(|(t, _)| t == tr("Nova versão")));
    }
}
