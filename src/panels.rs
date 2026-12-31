//! Navigation beyond the room (web/features/app-navigation, home, people, pins, files, file-viewer): the home
//! (the cube on the rail), the right pane's People / Arquivos / Fixados and the file viewer, the new room and new
//! message dialogs, and the files under messages (images inline). Reads go through /mcp with the CLI session
//! (read_room's members, pins and message files; get_file); writes go as the person (`person::with`).

use crate::app_card;
use crate::api::{Room, display_text, split_from};
use crate::ds::button::{Button, Size as ButtonSize, Variant};
use crate::ds::dialog::{self, Dialog as DsDialog};
use crate::ds::input::Input;
use crate::ds::radius;
use crate::emoji;
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::jobs::{self, Job, Jobs};
use crate::md::semibold;
use crate::palette::Search;
use crate::theme::Palette;
use crate::{App, Cmd, View};
use base64::Engine;
use crate::ds::tooltip::{self, DsTooltip};
use egui::{Align2, Color32, FontId, Margin, RichText, Sense, Stroke, TextureHandle, Vec2, pos2, vec2};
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
    /// A screen shared in the app's call (call_ui.rs; the web's call stage with a screen on it).
    Screen,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Dialog {
    /// "Nova sala": what it is and with whom, and the icon picked in "Escolher ícone · opcional" (room_icon.rs), which
    /// uploads once the room is made.
    NewRoom { text: String, icon: Option<crate::room_icon::Pick> },
    /// "Nova mensagem": who (from your rooms, or an email), then the first message; or the people picked for a
    /// group conversation (groups.rs, a chip each).
    NewDm { query: String, to: Option<String>, text: String, picked: crate::groups::Pick },
    /// "Fixar um link" (the sidebar's Fixados +, web PinnedItems' dialog): the link and an optional name.
    Pin { url: String, title: String },
}

/// What leaving a room drops from the files it showed: pictures, pages, failures. A fetch on its way stays (it lands
/// under its id and is dropped at the next switch); text stays.
pub(crate) fn forget_heavy(files: &mut HashMap<String, FileData>) {
    files.retain(|_, d| matches!(d, FileData::Loading | FileData::Text(_)));
}

/// The pictures' texture bytes held now, MB (the probe `room_switch_frees_images`).
pub(crate) fn image_mb(files: &HashMap<String, FileData>) -> f32 {
    files.values().map(|d| if let FileData::Image(t) = d { (t.size()[0] * t.size()[1] * 4) as f32 / 1048576.0 } else { 0.0 }).sum()
}

pub enum FileData {
    Loading,
    Image(TextureHandle),
    Text(String),
    /// A page or a PDF, as it came: its webview serves these bytes (viewer.rs).
    Raw(std::sync::Arc<Vec<u8>>),
    /// It could not be read (why: the log's): the viewer says "Esta prévia não está disponível.".
    Failed,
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
    /// "Convidar pessoas" open (src/invite_dialog.rs).
    pub invite: Option<crate::invite_dialog::Invite>,
    /// People, live only: the room's `/api/books/<id>/org` ({domain, org}) and `/api/books/<id>/agents`, each with the
    /// room it is for; `*_for` = the room a read was asked for (None = ask again).
    pub org: Option<(String, Value)>,
    pub org_for: Option<String>,
    pub org_err: Option<String>,
    pub agents: Option<(String, Value)>,
    pub agents_for: Option<String>,
    /// When `agents` is read again: the debounced `agents` notice, the read in flight, the failed reads' backoff.
    pub(crate) agents_reads: crate::people::AgentsReads,
    /// Apps: the room's `/api/books/<id>/connections` ({connections}) and the room its reads were asked for.
    pub connections: Option<(String, Value)>,
    pub apps_for: Option<String>,
    /// Apps: "Conectar app", "Remover" and "Sair" (connections.rs).
    pub connect: crate::connections::Connect,
    /// People's "Bots" (bots.rs).
    pub bots: crate::bots::Bots,
    /// A live pin's window (live_frame.rs).
    pub live_frame: Option<crate::live_frame::LiveFrame>,
    pub(crate) app_shares: HashMap<crate::app_share::Target, crate::app_share::Status>,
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
    pub(crate) files_pane: crate::files_pane::FilesPane,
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
    /// Probes: the Inbox room was open at some point of the script (home_back must leave it, not never reach it).
    pub(crate) was_inbox: bool,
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
            invite: None,
            org: None,
            org_for: None,
            org_err: None,
            agents: None,
            agents_for: None,
            agents_reads: Default::default(),
            connections: None,
            connect: Default::default(),
            bots: Default::default(),
            live_frame: None,
            apps_for: None,
            app_shares: HashMap::new(),
            read_after: None,
            status: None,
            copied: None,
            wrote: None,
            files: HashMap::new(),
            landed: Default::default(),
            viewer: Default::default(),
            files_pane: Default::default(),
            local: HashMap::new(),
            open_when_local: HashSet::new(),
            sounds: HashMap::new(),
            sound_seen: HashMap::new(),
            audio_wanted: HashSet::new(),
            unplayable: HashSet::new(),
            full: false,
            was_full: false,
            was_big: false,
            was_inbox: false,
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

/// The file card (`file_card`): its largest width (max-w-md), and what is neither its text nor its icons: the body's
/// left (6 + 8), the tile and its gap (40 + 12), the body's right (8), the gap (4) and the card's right (10).
const FILE_CARD_MAX: f32 = 448.0;
const FILE_CARD_FIXED: f32 = 88.0;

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
    let line = |t: String| ui.fonts_mut(|fo| fo.layout_no_wrap(t, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), color));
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


/// A section title in the pane (the web's PaneHeader): 15 px semibold, a count after it.
pub(crate) fn pane_header(ui: &mut egui::Ui, title: &str, count: Option<usize>, p: &Palette) -> egui::Rect {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    let g = ui.painter().layout_no_wrap(title.into(), semibold(crate::ds::text::BASE.size), p.foreground);
    let w = g.size().x;
    ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, p.foreground);
    if let Some(n) = count.filter(|n| *n > 0) {
        crate::pane::count_pill(ui, r.left() + w + 8.0, r.center().y, n);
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
    let mut job = egui::text::LayoutJob::simple_singleline(label.to_string(), crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.foreground);
    job.wrap = egui::text::TextWrapping::truncate_at_width(160.0);
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let (rect, _) = ui.allocate_exact_size(vec2(4.0 + 16.0 + 4.0 + g.size().x + 4.0 + 16.0 + 4.0, 24.0), Sense::hover());
    ui.painter().rect(rect, radius::FULL, p.background, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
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
        self.feedback_input(ctx);
        for (job, r) in self.nav.jobs.drain() {
            match job {
                // Nova thread's composer (new_thread.rs): its own files
                Job::Upload(id) if id >= crate::composer::TRIAGE_UPLOADS => self.triage_uploaded(id, r),
                Job::Upload(id) if id >= crate::composer::LAUNCHER_UPLOADS => self.new_thread_uploaded(id, r),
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
                        Err(e) => {
                            eprintln!("file {id}: {e}"); // the viewer says "Esta prévia não está disponível."
                            FileData::Failed
                        }
                    };
                    self.nav.files.insert(id, data);
                }
                Job::Local(id) => self.local_landed(id, r),
                Job::Save(_) => {
                    match r {
                        Ok(v) => self.notice = Some((trf("Salvo em Downloads: {name}", &[("name", v["name"].as_str().unwrap_or(""))]), Instant::now() + Duration::from_secs(4))),
                        // the download ran in the background: the snackbar says it, the raw words go to the log
                        Err(e) => self.warn("Não deu para baixar o arquivo.", format!("download: {e}")),
                    }
                }
                Job::Write("reminder") => self.reminder_saved(r),
                Job::Write("new_thread") => self.new_thread_answered(r),
                Job::Write(kind @ ("decision_del" | "reminder_cmd")) => self.board_answered(kind, r),
                Job::Write("file_pin") => self.file_pin_answered(r),
                Job::Write("guide") => self.guide_opened(r),
                Job::Write("smart_inbox") => self.smart_answered(r),
                Job::Write("inbox_thread_done") => self.inbox_done_answered(r),
                Job::Write("invite_answer") => self.invite_answered(r),
                Job::Write(kind) if crate::access::answers(kind) => self.access_answered(kind, r),
                Job::Write(kind @ ("org_rooms" | "org_join" | "org_seen")) => self.company_answered(kind, r),
                Job::Write(kind @ ("onb_rooms" | "onb_join" | "onb_create" | "onb_inbox" | "onb_agents" | "onb_add" | "onb_land")) => self.onboarding_answered(kind, r),
                Job::Write("land_invite") => self.landing_invited(r),
                Job::Write(kind @ ("rail" | "rail_folder" | "rail_read")) => self.rail_wrote(kind, r),
                Job::Write(kind) if crate::room_menu::answers(kind) => self.room_wrote(kind, r),
                Job::Write(kind) if crate::settings::answers(kind) => self.settings_answered(kind, r),
                Job::Write(kind) if crate::connections::answers(kind) => self.connections_answered(kind, r),
                Job::Write(kind) if crate::bots::answers(kind) => self.bots_answered(kind, r),
                Job::App(generation) => self.app_answered(generation, r),
                Job::Forward(step) => self.forward_answered(step, r),
                Job::Ask(scope) => self.ask_sent(&scope, r),
                Job::Feedback(step) => self.feedback_answered(step, r),
                Job::Write("approve_rule") => {
                    self.nav.busy = false;
                    if let Err(e) = &r {
                        eprintln!("approve_rule: {e}");
                    }
                    self.nav.notice = r.is_err().then(|| tr("Não deu para criar a regra.").into());
                }
                Job::AppShare(target, action) => self.app_share_answered(target, action, r),
                Job::Write("wait_resolve") => self.wait_wrote(r),
                Job::Read(kind) => {
                    if kind == "agents" {
                        self.nav.agents_reads.flight = false;
                    }
                    let Ok(v) = r else {
                        eprintln!("error: read {kind}: {}", r.err().map(|e| format!("{e:#}")).unwrap_or_default());
                        let wait = match kind {
                            "org" => {
                                self.nav.org_for = None;
                                Some(std::time::Duration::from_secs(10))
                            }
                            "connections" => {
                                self.nav.apps_for = None;
                                Some(std::time::Duration::from_secs(10))
                            }
                            // the agents' read: again after 10, 20, 40 s, then only on a notice or the room's next opening
                            // (the web reads none again by itself: agents/room.ts refresh's error)
                            _ => {
                                let room = self.nav.agents_for.clone().unwrap_or_default();
                                let wait = self.nav.agents_reads.failed(&room);
                                if wait.is_some() {
                                    self.nav.agents_for = None;
                                }
                                wait
                            }
                        };
                        if let Some(wait) = wait {
                            self.nav.read_after = Some(std::time::Instant::now() + wait);
                        }
                        continue;
                    };
                    if kind == "agents" {
                        self.nav.agents_reads.fails = None;
                    }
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
                        Err(e) => self.nav.org_err = Some(crate::snackbar::log_text("org", &e, "Não deu para salvar a mudança.").into()),
                    }
                }
                Job::Write(kind @ ("delivery" | "persona" | "claude" | "agent_remove" | "agent_rename" | "agent_avatar")) => {
                    self.nav.busy = false;
                    self.nav.wrote = Some((kind, r.as_ref().err().cloned()));
                    // A failed remove says why (the row comes back with the re-read).
                    if kind == "agent_remove" {
                        self.nav.notice = r.as_ref().err().map(|e| crate::snackbar::log_text(kind, e, "Não deu para remover o agent.").into());
                    }
                    self.picker_wrote(kind, r.as_ref().err().map(String::as_str));
                }
                // the invite dialog's send: one answer for all its emails (src/invite_dialog.rs)
                Job::Write("invite") => {
                    self.nav.busy = false;
                    self.nav.wrote = Some(("invite", r.as_ref().err().cloned()));
                    self.invite_sent(r);
                }
                Job::Write(kind) => {
                    self.nav.busy = false;
                    self.nav.wrote = Some((kind, r.as_ref().err().cloned()));
                    match r {
                        // a pin write that didn't go, as the web's Fixados say it (unconfirmed.rs `pin_text`)
                        // (in "Fixar um link" while it is open, with its draft kept; else the room's notice)
                        Err(e) if kind == "pin" || kind == "unpin" => {
                            let text = crate::unconfirmed::pin_text(&e);
                            if matches!(self.nav.dialog, Some(Dialog::Pin { .. })) {
                                self.nav.notice = Some(text);
                            } else {
                                self.say(text);
                            }
                        }
                        // the web's groupFailed (a 400 says fewer than two people, a network error the same)
                        Err(e) if kind == "group" => {
                            eprintln!("POST /api/groups: {e}");
                            self.nav.notice = Some(tr("Não deu para criar o grupo.").into());
                        }
                        // never the server's words: a known refusal's sentence, else the action (snackbar.rs)
                        Err(e) => self.nav.notice = Some(crate::snackbar::log_text(kind, &e, crate::snackbar::write_action(kind)).into()),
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
                                    // the icon picked in "Nova sala" goes up right after the room is made
                                    let icon = match self.nav.dialog.take() {
                                        Some(Dialog::NewRoom { icon, .. }) if kind == "room" => icon,
                                        _ => None,
                                    };
                                    if let (Some(pick), Some(id)) = (icon, v["id"].as_str()) {
                                        self.upload_new_room_icon(id, pick);
                                    }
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
        // ⌘N (Ctrl+N; the web's ⌥⌘N too): "Nova thread" from anywhere, with the room picker (web AppShell `newThreadKey`)
        self.new_thread_key(ctx);
        // ⌘⇧K in the composer is its link shortcut (mdkeys.rs), not the search
        let in_composer = ctx.memory(|m| m.has_focus(egui::Id::from("composer")));
        let k = ctx.input_mut(|i| !(i.modifiers.shift && in_composer) && i.consume_key(egui::Modifiers::COMMAND, egui::Key::K));
        // ⌘⇧E: the open thread is done, or open again (thread_menu.rs), from the composer too
        let in_thread = self.current_epic().is_some();
        if ctx.input_mut(|i| crate::thread_menu::take_done_key(i, in_thread)) {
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
        self.forward_picker(ctx, p);
        self.dialogs(ctx, p);
        self.broadcast_compose_ui(ctx, p);
        // "Nova thread" (the Inbox's + menu, a room's +, ⌘N): one dialog over any page (new_thread.rs)
        self.new_thread_ui(ctx, p);
        crate::native_app::full_table(ctx, p);
        self.invite_dialog(ctx, p);
        self.relogin_dialog(ctx, p);
        self.core_failed_dialog(ctx, p);
        // "Adicionar agent" (agents.rs): here, not in the sidebar foot, which is not drawn while the sidebar is closed
        self.add_wizard(ctx, p);
        self.smart_agents_modal(ctx, p);
        // "Mandar feedback" and "Novidades", the rail's ? menu (feedback.rs)
        self.feedback_ui(ctx, p);
        self.room_overlays(ctx, p);
        self.snackbar(ctx, p);
    }

    /// The core (the bundled CLI's `watch`) ended right after it started (tray.rs `core_end`):
    /// the app used to quit without a word. Now the window stays with why, "Tentar de novo" (the core starts again) and
    /// "Sair" (paper cut 16). `DECO_CORE_FAIL_DEMO=<why>` draws it.
    pub(crate) fn core_failed_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let why = std::env::var("DECO_CORE_FAIL_DEMO").ok().or_else(|| self.tray.as_ref().and_then(|t| t.down.clone()));
        let Some(why) = why else { return };
        let shown = DsDialog::new("core_failed")
            .alert()
            .title(tr("Os agents daqui não iniciaram"))
            .description(tr("O deco.chat continua aberto, mas sem os agents daqui."))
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
        if state == Relogin::Fine || self.relogin_hidden || self.onb.active() {
            return;
        }
        let opening = state == Relogin::Opening;
        // a first run: no login ever expired here, the agents were never connected (paper cut 1)
        let first = self.relogin_first();
        let (title, desc) = if first {
            (tr("Conecte seus agents a este computador"), tr("Entre uma vez e os agents deste computador passam a responder nas salas."))
        } else {
            (tr("Seus agents estão desconectados"), tr("Entre de novo para eles responderem nas salas."))
        };
        let shown = DsDialog::new("relogin_dialog")
            .title(title)
            .description(desc)
            .busy(opening)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let line = match state {
                    Relogin::Failed => Some((if first { tr("Não deu para conectar.") } else { tr("Não deu para reconectar.") }, p.destructive)),
                    Relogin::Opening => Some((tr("Termine o login no navegador que abriu."), p.muted_fg)),
                    _ => None,
                };
                if let Some((t, c)) = line {
                    ui.label(RichText::new(t).font(crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR)).color(c));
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
        self.tray.as_ref().and_then(|t| t.update_view()).filter(crate::update_ui::shows)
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

    /// What the foot holds under the update card: the invites, your agents' questions, then the agents' card.
    pub(crate) fn foot_cards_height(&self) -> f32 {
        let h = crate::update_ui::relogin_height(self.relogin());
        self.invites.height() + self.asks_foot_height() + if h > 0.0 { h + 2.0 } else { 0.0 }
    }

    /// Draws `foot_cards_height`'s cards from `top`; the height used. A click on "Reconectar" runs the CLI's login.
    pub(crate) fn foot_cards(&mut self, ui: &mut egui::Ui, l: f32, r: f32, top: f32, p: &Palette) -> f32 {
        let mut h = self.invite_rows(ui, l, r, top, p);
        h += self.asks_foot(ui, l, r, top + h, p);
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

    /// Web smartLandingView, beside the Inbox's sidebar while no Inbox room is open: PaneLoading ("Abrindo o Inbox…",
    /// one spinner in the middle, the label for screen readers) or, failed, ErrorState (max-w-md, centered:
    /// rounded-control, destructive/20 border on destructive/10, p-5, the alert-triangle 16 in destructive, the title
    /// medium, Tentar de novo outline sm). Offline: nothing here, the empty Inbox under the connection chip's
    /// "Sem conexão" notice (snackbar.rs).
    fn landing_view(&mut self, ui: &mut egui::Ui, pane: egui::Rect, landing: crate::smart_inbox::Landing, p: &Palette) {
        use crate::smart_inbox::Landing;
        let painter = ui.painter().clone();
        match landing {
            Landing::Offline => {
                self.hits.insert("smart_landing_offline".into(), pane);
                return;
            }
            Landing::Opening => {
                crate::ds::motion::loop_frame(ui.ctx());
                let turn = crate::ds::spinner::angle(ui.input(|i| i.time), crate::ds::motion::reduce_motion());
                crate::ds::spinner::paint(&painter, pane.center(), 20.0, p.muted_fg, turn);
                let r = ui.interact(egui::Rect::from_center_size(pane.center(), Vec2::splat(20.0)), egui::Id::new("smart_landing"), Sense::hover());
                crate::ds::name(&r, tr("Abrindo o Inbox…"));
                self.hits.insert("smart_landing_opening".into(), r.rect);
                return;
            }
            Landing::Failed => {}
        }
        let w = (pane.width() - 32.0).min(448.0);
        let card = egui::Rect::from_center_size(pane.center(), vec2(w, 96.0));
        painter.rect(card, radius::CONTROL, p.bad.gamma_multiply(0.10), Stroke::new(1.0, p.bad.gamma_multiply(0.20)), egui::StrokeKind::Inside);
        icons::paint(&painter, egui::Rect::from_min_size(card.min + vec2(20.0, 22.0), Vec2::splat(16.0)), Icon::AlertTriangle, 16.0, p.bad);
        let left = card.left() + 20.0 + 16.0 + 12.0;
        painter.text(pos2(left, card.top() + 20.0), Align2::LEFT_TOP, tr("Não deu para abrir o Inbox."), crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::MEDIUM), p.foreground);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(pos2(left, card.top() + 48.0), card.max - vec2(20.0, 20.0))));
        let b = child.add(crate::ds::button::Button::new(tr("Tentar de novo")).variant(crate::ds::button::Variant::Outline).size(crate::ds::button::Size::Sm));
        self.hits.insert("smart_landing_retry".into(), b.rect);
        if b.clicked() {
            self.landing_retry();
        }
    }

    /// The Inbox's frame with no Inbox room in it yet (smart_inbox.rs `home_route` while no id is kept; the old home,
    /// web HomeDesk, is gone, Pamela m7440): the Inbox's sidebar (Pra você | DMs, `smart_nav`, the update card and the
    /// invites at its foot) and beside it the landing (`landing_view`).
    pub(crate) fn home(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let full = ui.max_rect();
        self.hits.insert("home".into(), full);
        // the room's own frame (main.rs): the top bar over the threads' box and the page
        let bar = egui::Rect::from_min_size(full.min, vec2(full.width(), crate::place::BAR_H));
        ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.border));
        crate::window_drag(ui, bar, "home_drag");
        let mut start = ui.new_child(egui::UiBuilder::new().id_salt("home_bar").max_rect(bar.shrink2(vec2(13.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        self.bar_start(&mut start, false, p);
        let shown = self.box_shown(ui.ctx());
        if shown > 0.0 {
            self.threads_box(ui, full, shown, |app, ui, p| app.home_box(ui, p), p);
        }
        if let Some(landing) = self.smart.landing {
            let pane = egui::Rect::from_min_max(pos2(full.left() + crate::place::BOX_COLUMN * shown, bar.bottom()), full.max);
            self.landing_view(ui, pane, landing, p);
        }
    }

    /// The landing's threads box: the Inbox's list, the update card and the invites at its foot.
    fn home_box(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let side = ui.max_rect();
        let (l, r) = (side.left() + crate::place::BOX_PAD, side.right() - crate::place::BOX_PAD);
        let update = self.foot_update();
        let foot = cards_foot_rect(ui.ctx(), l, r, side.bottom(), update.as_ref(), self.foot_cards_height());
        self.smart_nav(ui, egui::Rect::from_min_max(side.min, pos2(side.right(), foot.top() - 8.0)), p);
        let row = cards_foot(ui, foot, "home_update_row", update.as_ref(), p);
        self.foot_cards(ui, foot.left(), foot.right(), foot.top() + update_space(ui.ctx(), update.as_ref(), foot.width()), p);
        if let Some((rect, clicked)) = row {
            self.hits.insert("update_row".into(), rect);
            if let Some(id) = clicked {
                self.foot_update_click(&id);
            }
        }
    }

    /// Once a frame: the Inbox's own (smart_inbox.rs), and the Inbox's read while its frame or Pra você shows.
    pub(crate) fn inbox_frame(&mut self, _ctx: &egui::Context) {
        self.smart_frame();
        self.resume_frame();
        self.stepped_frame();
        if self.nav.home != self.home_told {
            self.home_told = self.nav.home;
            self.tx.send(Cmd::Home(self.nav.home || self.smart_reads())).ok();
        }
    }

    /// Quitting inside the room bar's ✓ Feito Desfazer window (waitbar.rs): it goes to the server now, before the
    /// process ends.
    pub(crate) fn resolve_on_exit(&mut self) {
        if let Some(u) = self.wbar.undo.take().filter(|_| self.probe.is_none()) {
            let body = json!({"book_id": u.book_id, "ref": u.r#ref, "thread": u.thread});
            if let Err(e) = crate::person::saved(&jobs::origin(), |pe| pe.api_post("/api/waits/resolve", body)) {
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
        if side == Side::Screen {
            self.call_screen_pane(ui, full.shrink2(vec2(16.0, 12.0)), p);
            return true;
        }
        // People: the web's p-2 member list; the others keep the pane's 16 × 12 margins
        // the scroll spans the pane's width, its side margins a content margin: the wheel scrolls it over them too
        let (mx, my) = match side {
            Side::People | Side::Search => (8.0, 8.0),
            Side::Files => (12.0, 12.0), // the web's p-3
            _ => (16.0, 12.0),
        };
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
                Side::File(_) | Side::Screen => {}
                Side::Browser => self.browser_pane(ui, p),
                Side::Search => self.convo_search_pane(ui, p),
            }
        });
        // a row that opened an app (Apps, Fixados) gave the pane to it: the app stays
        self.nav.side.is_some()
    }

    /// Apps (web AppsPanel): "Esta sala" (the room's `apps/*.html`, from the full file list `files.get` asks for), then
    /// each connection with its apps (its screens when it has any). A row opens the app in the pane, as a pin does.
    fn apps_pane(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let (Some(room), Some(id)) = (self.room.clone(), self.room_id.clone()) else { return };
        // back from a new connection's sign-in (connections.rs): its apps are there now
        if self.nav.connect.signin_sent && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true)))) {
            self.nav.connect.signin_sent = false;
            self.nav.apps_for = None;
        }
        // once per room: the whole file list (the state has the newest 12) and the connections, as the person
        // (asked once the room is live: a pane open as the room loads asks when its state comes, not never)
        if self.nav.apps_for.as_deref() != Some(id.as_str()) && room.live.is_some() && self.nav.read_after.is_none_or(|t| std::time::Instant::now() >= t) {
            self.nav.apps_for = Some(id.clone());
            {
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
        let empty = apps.is_empty() && conns.is_empty();
        // the header's "Conectar app" (outline sm) once there is something; empty, the PaneEmpty's own
        ui.horizontal(|ui| {
            pane_header(ui, "Apps", Some(apps.len() + conns.len()), p);
            if !empty {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(12.0); // the pane's clip cuts the button's right edge otherwise
                    self.connect_button(ui, true);
                });
            }
        });
        if empty && self.nav.connect.form.is_none() {
            // PaneEmpty with the Apps tab's icon, its ask and "Conectar app" (web AppsPanel.svelte)
            let ask = tr("Faz um app de enquete pra esta sala, pra gente votar.");
            if crate::pane::empty(ui, Icon::Poll, tr("Nenhum app ainda"), tr("Ferramentas pequenas que vivem nesta sala: uma enquete, um painel, um tracker. Seu Claude pode fazer uma, ou você conecta um app que já usa."), None, Some(ask)).ask {
                self.ask_claude(ui.ctx(), ask);
            }
            ui.vertical_centered(|ui| self.connect_button(ui, false));
            return;
        }
        self.connect_form(ui, &id, p);
        if let Some(e) = self.nav.connect.error.clone() {
            ui.add(egui::Label::new(RichText::new(e).size(crate::ds::text::SM.size).color(p.destructive)).wrap());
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
        let mut hits: Vec<(String, egui::Rect)> = vec![];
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
                    ui.painter().text(t.center(), Align2::CENTER_CENTER, letter, semibold(crate::ds::text::SM.size), p.foreground);
                }
            }
            let tw = w - 8.0 - 36.0 - 12.0 - 28.0;
            for (text, y, font, color) in [(title, -9.0, crate::ds::body(crate::ds::weight::MEDIUM), p.foreground), (sub, 9.0, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg)] {
                let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
                job.wrap = egui::text::TextWrapping::truncate_at_width(tw);
                let g = ui.fonts_mut(|f| f.layout_job(job));
                ui.painter().galley(pos2(t.right() + 12.0, r.center().y + y - g.size().y / 2.0), g, color);
            }
            if hover {
                icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), Vec2::splat(16.0)), Icon::ChevronRight, 16.0, p.muted_fg);
            }
            hits.push((hit.into(), r));
            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        };
        if !apps.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(tr("Esta sala")).size(crate::ds::text::XS.size).color(p.muted_fg));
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
            crate::ds::separator::separator(ui);
            let scope = if c["scope"] == "me" { tr("minha") } else { tr("da sala") };
            ui.label(RichText::new(format!("{} · {scope}", c["title"].as_str().unwrap_or(""))).size(crate::ds::text::XS.size).color(p.muted_fg));
            ui.label(RichText::new(format!("{} · {}", c["host"].as_str().unwrap_or(""), name(c["owner"].as_str().unwrap_or("")))).size(crate::ds::text::XS.size).color(p.muted_fg));
            self.connection_actions(ui, &id, c, p);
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
                ui.label(RichText::new(crate::i18n::trf("{n} tools, nenhum app", &[("n", &n)])).size(crate::ds::text::XS.size).color(p.muted_fg));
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
        for (hit, r) in hits {
            self.hits.entry(hit).or_insert(r);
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
            if ::image::guess_format(&bytes).is_ok() || image {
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
                let who = app_card::uploader(room, f["author"].as_str().unwrap_or(""));
                let share = crate::app_share::Target::for_file(&room.room_id, &self.me_email(), f);
                self.app_card(ui, &id, (&tool, &who), (None, &tool), share.as_ref(), p);
            }
            files::Kind::Beside => {
                // HTML, Markdown, text: the body reads it beside the chat (so you keep chatting); ⤢ the large viewer
                let open = matches!(&self.nav.side, Some(Side::File(o)) if o["id"] == f["id"]) && self.show_doc;
                let meta = if open { tr("aberto ao lado").to_string() } else { files::meta(f) };
                let hit = if f["type"] == "text/html" { "html_card" } else { "beside_card" };
                let (body, act) = self.file_card(ui, (hit, &id), file_icon, &name, &meta, (&[download, expand], None), p);
                match act {
                    Some(0) => self.save_file(f),
                    Some(_) => self.open_viewer(f),
                    None if body => self.view_file(f, false),
                    None => {}
                }
            }
            files::Kind::Audio if audio::SUPPORTED && !self.nav.unplayable.contains(&id) => self.audio_player(ui, f, p),
            files::Kind::Image if self.image_preview(ui, f, p) => {}
            files::Kind::Video => self.video_inline(ui, f, p),
            files::Kind::Audio => {
                // a format the system can't play: its card, which opens it in the system's app
                let (body, act) = self.file_card(ui, ("file_card", &id), file_icon, &name, &files::meta(f), (&[download], None), p);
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
                let (body, act) = self.file_card(ui, (hit, &id), file_icon, &name, &files::meta(f), (&[download, expand], None), p);
                match act {
                    Some(0) => self.save_file(f),
                    Some(_) => self.open_viewer(f),
                    None if body => self.open_viewer(f),
                    None => {}
                }
            }
        }
    }

    /// The card of an app in a message (web AppCard.svelte), for an upload and for app_open: `label` its name and who it
    /// is from, `app` its connection (None: the room's) and tool. Its body and "Abrir ao lado" open the app beside the
    /// chat, "Expandir" in the room.
    fn app_card(&mut self, ui: &mut egui::Ui, key: &str, label: (&str, &str), app: (Option<&str>, &str), share: Option<&crate::app_share::Target>, p: &Palette) {
        let meta = trf("App · {who}", &[("who", label.1)]);
        // a narrow card keeps its name and drops icons (app_card.rs `actions`), by the card's own width, not the window's
        let wide = |text: &str, size: f32| ui.fonts_mut(|f| f.layout_no_wrap(text.to_string(), FontId::proportional(size), p.foreground).size().x);
        let text_w = wide(label.0, 14.0).max(wide(&meta, 12.0)).ceil() + 1.0;
        let shown = app_card::actions(ui.available_width().min(FILE_CARD_MAX) - FILE_CARD_FIXED, text_w, share.map(|t| self.app_share_width(ui, t)));
        let beside = shown.beside.then_some((Icon::LayoutRight, tr("Abrir ao lado"), "app_beside"));
        let expand = shown.expand.then_some((Icon::Expand, tr("Expandir"), "app_expand"));
        let acts: Vec<_> = beside.into_iter().chain(expand).collect();
        let (body, act) = self.file_card(ui, ("app_card", key), Icon::Grid, label.0, &meta, (&acts, share.filter(|_| shown.share)), p);
        if body || act.is_some() {
            self.open_app_in(app.0.map(String::from), app.1);
            self.nav.full = act.is_some_and(|i| acts[i].2 == "app_expand");
        }
    }

    /// The card app_open posted (app_card.rs), drawn as the app's. Only a room app's file has links to share.
    pub(crate) fn app_open_card(&mut self, ui: &mut egui::Ui, room: &Room, m: &crate::api::Message, app: &app_card::AppOpen, p: &Palette) {
        let file = if app.conn.is_none() { app_card::room_file(room, &app.tool) } else { None };
        if app.conn.is_none() && file.is_none() {
            self.ask_file_index(); // older than the files the room sent: its whole list, once
        }
        let who = app_card::who(room, app, file, &crate::person(&m.from).1);
        let share = file.and_then(|f| crate::app_share::Target::for_file(&room.room_id, &self.me_email(), f));
        self.app_card(ui, &format!("open:{}", m.id), (&app.title, &who), (app.conn.as_deref(), &app.tool), share.as_ref(), p);
    }

    /// An image inline (`image_box`, cover from the top, rounded-control, 1 px border; a click
    /// opens it full screen). False until it decoded (the card stands in, as it does for an image it can't).
    fn image_preview(&mut self, ui: &mut egui::Ui, f: &Value, p: &Palette) -> bool {
        let id = f["id"].as_str().unwrap_or("").to_string();
        if !is_image(f) {
            return false;
        }
        self.want_file(f);
        let Some(FileData::Image(t)) = self.nav.files.get(&id) else { return false };
        let s = t.size_vec2();
        let (box_, full) = image_box(s, ui.available_width());
        let h = box_.y;
        let (r, resp) = ui.allocate_exact_size(box_, Sense::click());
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
        // a fetch that failed is asked again in the next room, not kept under the file id; and the pictures (a
        // texture of up to 1600 px each, on the GPU) and pages go with their room: kept, every image ever seen
        // stayed for the session (hundreds of MB after a day of rooms). Text is small and stays.
        forget_heavy(&mut self.nav.files);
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
            Local::Failed(e) if open => self.warn("Não deu para abrir o arquivo.", format!("open file: {e}")),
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
    /// A video in the message (web Attachments `data-message-video`: `max-w-[min(420px,100%)]`, `max-h-[320px]`,
    /// rounded-control with its border, then "name · KB" to download it). Its frame with ▶ until a click; then it
    /// plays there, in the sandboxed file webview (viewer.rs `INLINE`, apps.rs `open_file`: the player with its
    /// controls). One plays at a time; a message no longer drawn takes its video away. Linux (no webview): the
    /// system's player.
    pub(crate) fn video_inline(&mut self, ui: &mut egui::Ui, f: &Value, p: &Palette) {
        let id = f["id"].as_str().unwrap_or("").to_string();
        let name = files::file_name(f);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0; // space-y-1
            let w = ui.available_width().min(420.0);
            let (r, resp) = ui.allocate_exact_size(vec2(w, (w * 9.0 / 16.0).min(320.0)), Sense::click());
            self.hits.entry("message_video".into()).or_insert(r);
            let playing = self.nav.viewer.playing.as_deref() == Some(id.as_str());
            let stage = crate::ds::tokens::LIGHT.call_stage;
            ui.painter().rect_filled(r, radius::CONTROL, stage);
            ui.painter().rect_stroke(r, radius::CONTROL, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
            if playing {
                self.want_file(f);
                match self.nav.files.get(&id) {
                    Some(FileData::Raw(_)) => {
                        let hidden = !ui.clip_rect().contains_rect(r);
                        let mime = f["type"].as_str().unwrap_or("video/mp4").to_string();
                        self.nav.viewer.wants[crate::viewer::INLINE] = Some(crate::viewer::WebWant { id: id.clone(), mime, rect: r.shrink(1.0), own: vec![ui.layer_id()], hidden });
                    }
                    Some(FileData::Failed) => {
                        let fg = crate::ds::tokens::LIGHT.call_muted_foreground;
                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, tr("Não deu para carregar"), crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), fg);
                    }
                    _ => {
                        let turn = crate::ds::spinner::angle(ui.input(|i| i.time), false);
                        crate::ds::spinner::paint(ui.painter(), r.center(), 20.0, crate::ds::tokens::LIGHT.call_foreground, turn);
                        crate::ds::motion::loop_frame(ui.ctx());
                    }
                }
            } else {
                // ▶ in a 48 px round button on the stage
                let b = egui::Rect::from_center_size(r.center(), Vec2::splat(48.0));
                let fill = if resp.hovered() { crate::ds::tokens::LIGHT.call_button_hover } else { crate::ds::tokens::LIGHT.call_button };
                ui.painter().circle_filled(b.center(), 24.0, fill);
                icons::paint(ui.painter(), b, Icon::Play, 22.0, crate::ds::tokens::LIGHT.call_foreground);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tr("Tocar")).clicked() {
                    if cfg!(target_os = "linux") {
                        self.open_file(f);
                    } else {
                        self.nav.viewer.playing = Some(id.clone());
                        self.want_file(f);
                    }
                }
            }
            // "name · KB": a link that downloads it
            let label = format!("{name} · {}", files::kb(f["size"].as_f64().unwrap_or(0.0)));
            let l = ui.add(egui::Label::new(RichText::new(label).size(crate::ds::text::XS.size).color(p.foreground).underline()).sense(Sense::click()));
            if l.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.save_file(f);
            }
        });
    }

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
            let g = ui.painter().layout_no_wrap(time, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
            let tx = b.right() + 8.0;
            ui.painter().galley(pos2(tx, r.center().y - g.size().y / 2.0), g.clone(), p.muted_fg);
            let track = egui::Rect::from_min_max(pos2(tx + g.size().x + 12.0, r.center().y - 2.0), pos2(r.right() - 18.0, r.center().y + 2.0));
            let mut seek = None;
            if track.width() > 8.0 && !failed {
                let hit = track.expand2(vec2(0.0, 10.0));
                let tr_resp = ui.interact(hit, egui::Id::new(("audio_track", &id)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.painter().rect_filled(track, radius::FULL, c.input);
                let frac = total.filter(|t| *t > 0.0).map_or(0.0, |t| (at / t).clamp(0.0, 1.0) as f32);
                let done = egui::Rect::from_min_max(track.min, pos2(track.left() + track.width() * frac, track.max.y));
                ui.painter().rect_filled(done, radius::FULL, p.foreground);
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
    fn file_card(&mut self, ui: &mut egui::Ui, key: (&str, &str), icon: Icon, name: &str, meta: &str, actions: (&[(Icon, &str, &str)], Option<&crate::app_share::Target>), p: &Palette) -> (bool, Option<usize>) {
        let (acts, share) = actions;
        let c = crate::ds::colors(ui.ctx());
        let w = ui.available_width().min(FILE_CARD_MAX);
        let (r, _) = ui.allocate_exact_size(vec2(w, 68.0), Sense::hover());
        ui.painter().rect_filled(r, radius::XL2, c.secondary_hover);
        let share_w = share.map_or(0.0, |target| self.app_share_width(ui, target));
        let icons_w = acts.len() as f32 * app_card::ICON + share_w;
        let body = egui::Rect::from_min_max(pos2(r.left() + 6.0, r.top() + 6.0), pos2(r.right() - 10.0 - icons_w - 4.0, r.bottom() - 6.0));
        let resp = ui.interact(body, egui::Id::new(key), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let tile = egui::Rect::from_min_size(pos2(body.left() + 8.0, body.center().y - 20.0), Vec2::splat(40.0));
        ui.painter().rect_filled(tile, radius::LG, c.input);
        icons::paint(ui.painter(), tile, icon, 18.0, p.muted_fg);
        let tx = tile.right() + 12.0;
        let tw = (w - FILE_CARD_FIXED - icons_w).max(20.0);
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
        if let Some(target) = share {
            let rect = egui::Rect::from_min_size(pos2(x, r.center().y - 16.0), vec2(share_w, 32.0));
            self.app_share_button(ui, target, Some(rect));
            x += share_w;
        }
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
        // "Ícone da sala" opened from "Nova sala" takes its place until it closes (one dialog, one Esc)
        if self.room_menu.icon.as_ref().is_some_and(|i| i.room.is_none()) {
            return;
        }
        let Some(mut d) = self.nav.dialog.take() else { return };
        let mut close = false;
        let (title, about) = match &d {
            Dialog::NewRoom { .. } => (tr("Nova sala"), tr("Vira o título da sala e a primeira mensagem. Quem você citar é convidado, e seu agent já liga na sala.")),
            Dialog::NewDm { .. } => (tr("Nova mensagem"), ""),
            Dialog::Pin { .. } => (tr("Fixar um link"), ""),
        };
        let mut new_broadcast = false;
        let mut new_thread = false;
        let modal = DsDialog::new("nav_dialog").title(title).description(about).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            match &mut d {
                // web AppNavigationDialogs "create": Nova sala, its help, "O que é e com quem?", Cancelar / Criar
                Dialog::NewRoom { text, icon } => {
                    ui.label(RichText::new(tr("O que é e com quem?")).font(semibold(crate::ds::text::SM.size)).color(p.foreground));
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
                    if !r.has_focus() && text.is_empty() && self.room_menu.icon.is_none() {
                        r.request_focus();
                    }
                    // "Escolher ícone · opcional" (mock 4): one low row; it opens "Ícone da sala" with no room yet
                    ui.add_space(12.0);
                    if self.new_room_icon_row(ui, icon.as_ref(), p) {
                        self.room_menu.icon = Some(crate::room_icon::IconDialog::draft(text));
                    }
                    let mut create = enter;
                    dialog::actions(ui, |ui| {
                        let cancel = button(ui, tr("Cancelar"), false, p);
                        self.hits.insert("new_room_cancel".into(), cancel.rect);
                        close |= cancel.clicked();
                        let b = button(ui, if self.nav.busy { tr("Criando…") } else { tr("Criar") }, true, p);
                        self.hits.insert("new_room_create".into(), b.rect);
                        create |= b.clicked();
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
                            // web NewMessage's "Nova thread" row first (layers-two-01, decocms/chat#1572), its keys
                            // (⌘N) on the right: the launcher with the room picker (new_thread.rs)
                            let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                            if resp.hovered() {
                                ui.painter().rect_filled(row, radius::MD, p.accent);
                            }
                            icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(row.left() + 18.0, row.center().y), Vec2::splat(20.0)), Icon::LayersTwo, 20.0, p.foreground);
                            let g = ui.painter().layout_no_wrap(tr("Nova thread").to_string(), crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), p.foreground);
                            ui.painter().galley(pos2(row.left() + 40.0, row.center().y - g.size().y / 2.0), g, p.foreground);
                            let kg = ui.painter().layout_no_wrap(crate::new_thread::SHORTCUT.into(), crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), p.muted_fg);
                            let kr = egui::Rect::from_min_max(pos2(row.right() - 10.0 - kg.size().x - 12.0, row.center().y - 10.0), pos2(row.right() - 10.0, row.center().y + 10.0));
                            crate::palette::kbd(ui, kr, crate::new_thread::SHORTCUT, p);
                            self.hits.insert("new_thread_row".into(), row);
                            if resp.clicked() && !self.nav.busy {
                                new_thread = true;
                            }
                            // web NewMessage's "Novo comunicado" row on top (bell-01): one message to many people,
                            // each in their DM with you (broadcast_compose.rs)
                            let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                            if resp.hovered() {
                                ui.painter().rect_filled(row, radius::MD, p.accent);
                            }
                            icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(row.left() + 18.0, row.center().y), Vec2::splat(20.0)), Icon::Bell, 20.0, p.foreground);
                            let label = crate::broadcast_compose::say(crate::i18n::english(), "Novo comunicado");
                            let g = ui.painter().layout_no_wrap(label.to_string(), crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), p.foreground);
                            ui.painter().galley(pos2(row.left() + 40.0, row.center().y - g.size().y / 2.0), g, p.foreground);
                            self.hits.insert("new_broadcast".into(), row);
                            if resp.clicked() && !self.nav.busy {
                                new_broadcast = true;
                            }
                            ui.add_space(8.0);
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
                                    ui.label(RichText::new(tr(note)).size(crate::ds::text::XS.size).color(p.muted_fg));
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
                                let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), p.foreground);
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
                            // your requests still waiting (web NewMessage.svelte `waiting`): border-t pt-2, "Enviados"
                            // (xs medium muted), a row each: face (sm), the email over "esperando resposta", Cancelar
                            // (ghost xs) = DELETE /api/friends/<email>
                            let mut cancel = None;
                            if !self.invites.sent.is_empty() {
                                ui.add_space(4.0);
                                let (rule, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                                ui.painter().hline(rule.x_range(), rule.center().y, egui::Stroke::new(1.0, p.border));
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    ui.add_space(4.0);
                                    ui.label(RichText::new(tr("Enviados")).font(crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::MEDIUM)).color(p.muted_fg));
                                });
                                ui.add_space(4.0);
                                let busy = self.nav.busy || self.invites.busy();
                                for email in &self.invites.sent {
                                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
                                    crate::avatar::paint(ui.ctx(), ui.painter(), egui::Rect::from_center_size(pos2(row.left() + 8.0 + 12.0, row.center().y), Vec2::splat(24.0)), email);
                                    let label = tr("Cancelar");
                                    let bw = ui.painter().layout_no_wrap(label.to_string(), crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::MEDIUM), p.foreground).size().x + 16.0;
                                    let btn = egui::Rect::from_min_size(pos2(row.right() - 8.0 - bw, row.center().y - 12.0), vec2(bw, 24.0));
                                    if ui.new_child(egui::UiBuilder::new().max_rect(btn)).add(Button::new(label).size(ButtonSize::Xs).variant(crate::ds::button::Variant::Ghost).enabled(!busy)).clicked() {
                                        cancel = Some(email.clone());
                                    }
                                    self.hits.entry("dm_sent_cancel".into()).or_insert(btn);
                                    let tx = row.left() + 8.0 + 24.0 + 8.0;
                                    let w = btn.left() - 8.0 - tx;
                                    for (text, size, c, y) in [(email.clone(), crate::ds::text::SM.size, p.foreground, row.center().y - 8.0), (tr("esperando resposta").to_string(), crate::ds::text::XS.size, p.muted_fg, row.center().y + 9.0)] {
                                        let mut job = egui::text::LayoutJob::simple_singleline(text, crate::ds::font(size, crate::ds::weight::REGULAR), c);
                                        job.wrap = egui::text::TextWrapping::truncate_at_width(w);
                                        let g = ui.fonts_mut(|f| f.layout_job(job));
                                        ui.painter().galley(pos2(tx, y - g.size().y / 2.0), g, c);
                                    }
                                }
                            }
                            if let Some(email) = cancel {
                                self.invite_answer(crate::invites::Key::Dm(email), false);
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
                            ui.label(RichText::new(trf("Escrever para {email}", &[("email", &email)])).size(crate::ds::text::XS.size).color(p.muted_fg));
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
                            self.person_write("pin", u.clone(), move |pe| pe.command(&room, json!({"t": "pin.add", "kind": "link", "ref": u, "title": t})).map(|_| Value::Null).map_err(crate::unconfirmed::pin_error));
                        }
                    }
                }
            }
            if let Some(n) = &self.nav.notice {
                ui.add_space(8.0);
                ui.label(RichText::new(n).size(crate::ds::text::XS.size).color(p.muted_fg));
            }
        });
        self.hits.insert("dialog".into(), modal.rect);
        if new_broadcast {
            close = true;
            self.open_broadcast(None);
        }
        if new_thread {
            close = true;
            self.open_new_thread(crate::new_thread::Target::Inbox);
        }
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
            "home_view" => out(self.in_smart() && self.hits.contains_key("smart_row_0"), format!("Inbox room open: {}, its list drawn: {}", self.in_smart(), self.hits.contains_key("smart_row_0"))),
            "home_back" => {
                let room = std::env::var("DECO_ROOM").ok();
                let back = !self.nav.home && self.room_id.is_some() && (room.is_none() || self.room_id == room);
                out(self.nav.was_inbox && back, format!("the Inbox opened: {}, room {:?} (launched on {room:?})", self.nav.was_inbox, self.room_id))
            }
            "company_open" => {
                let (ok, d) = self.company.probe();
                out(ok && self.hits.contains_key("company_rooms"), d)
            }
            // the Inbox room shows its doc "Hoje" beside the chat (smart_inbox.rs open_smart), never as a DM without one
            // with the Inbox's panes (web sidePanelItems `solo`: Doc, Arquivos, Apps, Lembretes, no Equipe) and "Uso da
            // semana" on top of the doc (web RoomScene `data-smart-today`)
            "smart_doc" => {
                let (set, doc, usage) = (self.pane_set(), self.hits.contains_key("doc"), self.hits.contains_key("smart_usage_card"));
                out(self.in_smart() && set == crate::PaneSet::Inbox && doc && usage, format!("Inbox room open: {}, panes {set:?}, its doc drawn: {doc}, Uso da semana: {usage}", self.in_smart()))
            }
            "home_forward" => out(self.in_smart(), format!("Inbox room open: {}, room {:?}", self.in_smart(), self.room_id)),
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
            "notices_open" => out(!self.open_notices.is_empty(), format!("notices open: {}", self.open_notices.len())),
            "system_open" => out(self.hits.contains_key("system_popover"), format!("system row's popover: {:?}", self.hits.get("system_popover"))),
            "pins_open" => out(self.hits.contains_key("pins_add"), format!("Fixados open: {}", self.hits.contains_key("pins_add"))),
            // the pins over the threads, in Todas, with no Fixados pill (bench/pins-top.sh)
            "pins_top" => {
                let (pin, row) = (self.hits.get("pin_row").map(|r| r.top()), self.hits.get("epic_row").map(|r| r.top()));
                let pill = self.hits.contains_key("filter_pins");
                let open = self.hits.contains_key("pins_rule");
                out(pin.zip(row).is_some_and(|(p, r)| p < r) && !pill && open, format!("first pin y {pin:?}, first thread y {row:?}, Fixados pill: {pill}, open: {open}"))
            }
            // a room with no pins: the block closed by default, its header and + still there (bench/pins-top.sh)
            "pins_empty" => {
                let (head, add, open) = (self.hits.contains_key("pins_toggle"), self.hits.contains_key("pins_add"), self.hits.contains_key("pins_rule"));
                out(head && add && !open && self.hits.contains_key("epic_row"), format!("header {head}, + {add}, open {open}"))
            }
            "inbox_search_open" => out(self.hits.contains_key("room_search"), format!("search field: {}", self.hits.contains_key("room_search"))),
            "new_room_open" => out(matches!(self.nav.dialog, Some(Dialog::NewRoom { .. })), format!("dialog: {}", self.nav.dialog.is_some())),
            "status_menu" => out(self.hits.contains_key("status_done"), format!("menu open: {}", self.hits.contains_key("status_done"))),
            "pins_panel" => out(self.nav.swallowed.as_deref().is_some_and(|s| s.starts_with("pin ")), format!("write: {:?}", self.nav.swallowed)),
            "pins_unpin" => out(self.nav.swallowed.as_deref().is_some_and(|s| s.starts_with("unpin ")), format!("write: {:?}", self.nav.swallowed)),
            "files_panel" => {
                let viewer = self.nav.viewer.big.is_some(); // the large viewer, as the web's
                let loaded = self.nav.viewer.big.as_ref().is_some_and(|f| matches!(self.nav.files.get(f["id"].as_str().unwrap_or("")), Some(FileData::Text(_) | FileData::Image(_))));
                out(viewer && loaded, format!("viewer: {viewer}, content loaded: {loaded}"))
            }
            other => self.doc_verdict(other, waited),
        }
    }
}

/// The update card is up when the core's menu has an update line a click acts on (tray.rs `update_item`, as a room's
/// foot): that item's id, where the card's click goes.
/// The update card's room in a foot `width` wide: its height and 2 pt, 0 without one.
pub(crate) fn update_space(ctx: &egui::Context, update: Option<&crate::tray_menu::View>, width: f32) -> f32 {
    update.map(|v| crate::update_ui::card_height(ctx, v, width - 8.0)).filter(|h| *h > 0.0).map_or(0.0, |h| h + 2.0)
}

/// The home's foot card: 60 pt for you at the bottom, the update card's room over it when it is up (as a room's
/// foot: 50 for each state), and `invites` (invites.rs rows, under the update card).
pub(crate) fn home_foot_rect(ctx: &egui::Context, l: f32, r: f32, bottom: f32, update: Option<&crate::tray_menu::View>, invites: f32) -> egui::Rect {
    egui::Rect::from_min_max(pos2(l, bottom - 8.0 - 60.0 - update_space(ctx, update, r - l) - invites), pos2(r, bottom - 8.0))
}

/// The home's foot without you (you are on the rail's foot, decocms/chat#1632): the update card's room and `invites`
/// (invites.rs rows, under it), 4 pt in. Nothing to show: 0 tall, and no card is drawn (web: an empty user center).
pub(crate) fn cards_foot_rect(ctx: &egui::Context, l: f32, r: f32, bottom: f32, update: Option<&crate::tray_menu::View>, invites: f32) -> egui::Rect {
    let h = update_space(ctx, update, r - l) + invites;
    let h = if h > 0.0 { h + 6.0 } else { 0.0 };
    egui::Rect::from_min_max(pos2(l, bottom - 8.0 - h), pos2(r, bottom - 8.0))
}

/// Draws the home's foot in `foot` (cards_foot_rect): the muted card and the update card first when `update` is up
/// (update_ui.rs, as main.rs `sidebar_foot`'s: 4 pt in). The update card's rect and the item a click on it sends, when
/// drawn; `id` is its widget id (the home is drawn over the room's sidebar, which can draw this foot too).
pub(crate) fn cards_foot(ui: &mut egui::Ui, foot: egui::Rect, id: &str, update: Option<&crate::tray_menu::View>, p: &Palette) -> Option<(egui::Rect, Option<String>)> {
    if foot.height() < 1.0 {
        return None;
    }
    ui.painter().rect_filled(foot, radius::SURFACE, p.muted);
    update.filter(|v| crate::update_ui::shows(v)).map(|v| {
        let row = egui::Rect::from_min_size(pos2(foot.left() + 4.0, foot.top() + 4.0), vec2(foot.width() - 8.0, crate::update_ui::card_height(ui.ctx(), v, foot.width() - 8.0)));
        (row, crate::update_ui::card(ui, row, v, id, p))
    })
}

/// `home_foot` for `(email, name)`, its row marked as the page you are on when `current` (web AccountRow `aria-current`: the settings).
pub(crate) fn account_foot(ui: &mut egui::Ui, foot: egui::Rect, id: &str, (email, me): (&str, &str), update: Option<&crate::tray_menu::View>, current: bool, p: &Palette) -> (Option<(egui::Rect, Option<String>)>, bool) {
    let painter = ui.painter().clone();
    painter.rect_filled(foot, radius::SURFACE, p.muted);
    let resp = update.filter(|v| crate::update_ui::shows(v)).map(|v| {
        let row = egui::Rect::from_min_size(pos2(foot.left() + 4.0, foot.top() + 4.0), vec2(foot.width() - 8.0, crate::update_ui::card_height(ui.ctx(), v, foot.width() - 8.0)));
        (row, crate::update_ui::card(ui, row, v, id, p))
    });
    let y = foot.bottom() - 30.0; // the middle of the bottom 60: where you sat before
    let you = egui::Rect::from_min_max(pos2(foot.left() + 4.0, y - 26.0), pos2(foot.right() - 4.0, y + 26.0));
    let account = ui.interact(you, egui::Id::new((id, "account_row")), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    if current || account.hovered() {
        painter.rect_filled(you, radius::MD, p.sidebar_accent);
    }
    let face = egui::Rect::from_center_size(pos2(foot.left() + 28.0, y), Vec2::splat(28.0));
    crate::avatar::paint(ui.ctx(), &painter, face, email);
    // online, as on your row in a room's foot (web AccountRow data-status-dot)
    painter.circle_filled(face.right_bottom() - vec2(3.0, 3.0), 7.0, p.sidebar);
    painter.circle_filled(face.right_bottom() - vec2(3.0, 3.0), 5.0, crate::ds::colors(ui.ctx()).brand);
    let vx = version_at(&painter, foot.right() - 12.0, y, p);
    let mut job = egui::text::LayoutJob::simple_singleline(me.to_string(), crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), p.foreground);
    job.wrap = egui::text::TextWrapping::truncate_at_width(vx - 8.0 - (foot.left() + 52.0));
    let g = painter.layout_job(job);
    painter.galley(pos2(foot.left() + 52.0, y - 8.0 - g.size().y / 2.0), g, p.foreground);
    painter.text(pos2(foot.left() + 52.0, y + 9.0), Align2::LEFT_CENTER, tr("Online"), crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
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

/// An image's box under a message, and how tall the whole picture is at that width (the box cuts it at the bottom).
/// Attachments.svelte (`min-w-[220px] max-w-[320px]`, `max-h-[260px] min-w-full object-cover object-top`): scaled
/// down to fit 320 × 260, never up, then at least 220 wide. So a tall picture is 220 × 260, not 320 × 260.
fn image_box(size: egui::Vec2, avail: f32) -> (egui::Vec2, f32) {
    let fit = (320.0 / size.x).min(260.0 / size.y).min(1.0);
    let w = (size.x * fit).max(220.0).min(avail);
    let full = size.y * w / size.x;
    (vec2(w, full.min(260.0)), full)
}

/// Loading (web data-inbox-loading): four rows of bars.
pub(crate) fn loading_rows(ui: &mut egui::Ui, width: f32, p: &Palette) {
    for i in 0..4 {
        let (r, _) = ui.allocate_exact_size(vec2(width, 62.0), Sense::hover());
        let bar = |x: f32, y: f32, w: f32| egui::Rect::from_min_size(pos2(r.left() + x, r.top() + y), vec2(w, 14.0));
        ui.painter().circle_filled(pos2(r.left() + 26.0, r.top() + 20.0), 12.0, p.muted);
        ui.painter().rect_filled(bar(52.0, 13.0, (r.width() - 64.0) * 0.4), radius::XS, p.muted);
        ui.painter().rect_filled(bar(52.0, 35.0, (r.width() - 64.0) * if i % 2 == 1 { 0.75 } else { 0.92 }), radius::XS, p.muted);
    }
}

/// get_file's content → an image texture or the text.
/// A file job's answer: what it decoded (`landed`), or get_file's text.
fn file_data(ctx: &egui::Context, id: &str, content: &Value, landed: &std::sync::Mutex<HashMap<String, Landed>>) -> FileData {
    if content["landed"] == true {
        return match landed.lock().ok().and_then(|mut m| m.remove(id)) {
            Some(Landed::Raw(bytes)) => FileData::Raw(bytes),
            Some(Landed::Image(i)) => FileData::Image(ctx.load_texture(format!("file-{id}"), i, egui::TextureOptions::LINEAR)),
            None => {
                eprintln!("file {id}: not landed");
                FileData::Failed
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_a_room_frees_its_pictures_and_pages() {
        let ctx = egui::Context::default();
        let tex = ctx.load_texture("t", egui::ColorImage::new([1600, 1000], vec![egui::Color32::WHITE; 1600 * 1000]), Default::default());
        let mut files: HashMap<String, FileData> = HashMap::new();
        files.insert("img".into(), FileData::Image(tex));
        files.insert("thumb/img".into(), FileData::Loading);
        files.insert("pdf".into(), FileData::Raw(std::sync::Arc::new(vec![0; 10])));
        files.insert("txt".into(), FileData::Text("oi".into()));
        files.insert("bad".into(), FileData::Failed);
        assert!((image_mb(&files) - 6.1).abs() < 0.1);
        forget_heavy(&mut files);
        let mut kept: Vec<_> = files.keys().cloned().collect();
        kept.sort();
        assert_eq!(kept, ["thumb/img", "txt"]);
        assert_eq!(image_mb(&files), 0.0);
    }
}
