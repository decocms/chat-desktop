//! A room's call on screen, as the web's (web/features/call): the top bar's phone (CallControls; "Iniciar chamada" /
//! "Ligar para {name}" while nobody is in the call, after the pane tabs as RoomHeader's), the sidebar's "Na call · n"
//! row with its faces and "Entrar na call" while a call is on and you are not in it (CallSidebarRow, above the
//! threads), and the call you are in at the sidebar's foot (CallPanel: "Na call" / "Conectando…", where, Sair da
//! call; the microphone; who is in it), over your agent and you. What ended a call (the microphone refused, a
//! failure, a drop) takes the panel's place until closed. A screen someone shares shows in the room's right pane
//! (`Side::Screen`, the web's stage with a screen on it): it opens by itself when a share starts while you look at the
//! call's room, the panel's monitor (and the green phone) open it, a pick says whose when several share.
//! Without a screen the same pane is the call's stage (CallStage.svelte): a 16:9 tile per person on their colour
//! (layout.ts), the green ring on who speaks, a click puts one person on the stage; the panel's place opens it. The panel's
//! share button shares my screen (macOS: the system's picker; elsewhere a list of screens and windows) or stops it;
//! why a share stopped or did not start shows under the panel's rows until closed.
//!
//! As the web (RoomScene `callReady`): for everyone, in a room whose state has a `call` (the server has calls on).
//! Built without the `calls` feature, a join opens the room in the browser.
//!
//! A DM's call ringing you (ring.ts, IncomingCall.svelte): a card in the window's top-right corner with the caller,
//! Recusar and Atender, wherever you are; in that DM, its call line is the ringing block instead (CallLine.svelte).
//! The chime again every 3 s while it rings, a banner when the window isn't focused (notify.rs).
//!
//! `DECO_CALL_DEMO=joining|in|muted|reconnecting|row|mic|failed|screen|sharing|limit|ring|start|start-menu` draws a
//! call with no call (screenshots): the open room with ana and bia in its call, you joining / in it / muted /
//! reconnecting, the row of a call you are not in, an error, ana's screen in the pane, yours shared, the share's
//! budget spent, ana ringing you, or the room's call empty (the top bar's Call; `start-menu`: a room whose calls are
//! recorded, its menu with "Call sem gravar").

use std::collections::HashMap;
use std::time::{Duration, Instant};

use egui::{Align2, Color32, Rect, Sense, Stroke, Vec2, pos2, vec2};

use crate::call::api::Api as _;
use crate::call::{self, CallError, CallPeer, CallView, Phase, RoomCall, Screen, ShareNotice, hub};
use crate::ds::radius;
use crate::ds::tooltip::DsTooltip;
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::panels::Side;
use crate::theme::{self, Palette};
use crate::{App, Cmd, ds};

#[derive(Default)]
pub struct Calls {
    /// The newest word on each room's call (`call` events, `room.get`, `call.get`); a room listed = calls are on there.
    pub rooms: HashMap<String, RoomCall>,
    /// The app's call (call/hub.rs), with the `calls` feature and a person session.
    pub hub: Option<hub::Handle>,
    demo: Option<CallView>,
    /// `DECO_CALL_DEMO=start|start-menu`: the room's call empty (recorded for the menu), for the top bar's Call.
    demo_empty: Option<bool>,
    /// The room the live worker reads `call.get` for.
    told: Option<String>,
    pub probe: CallProbe,
    /// The screen pane: whose screen was picked in it ("" = the first that shares), when it was last drawn (the screen
    /// is received only while it is on show), the newest frame's texture with its mid, someone shares (the pane opens
    /// and closes on a change), and what the doc was when the pane opened (put back when it closes).
    pick: String,
    pane_seen: Option<Instant>,
    screen_tex: Option<(String, egui::TextureHandle)>,
    sharing: bool,
    auto: Option<bool>,
    /// DECO_CALL_DEMO=screen: the still picture shown as ana's screen.
    demo_frame: Option<hub::Frame>,
    /// The share picker's list (None: not read yet), while it is read on its thread.
    sources: Option<Vec<hub::ShareSource>>,
    reading: Option<std::sync::mpsc::Receiver<Vec<hub::ShareSource>>>,
    /// A DM's call ringing you now (`/realtime` `ring`), and when its chime last played.
    pub ring: Option<call::Ring>,
    rang: Option<Instant>,
    /// The microphone and the output chosen on this computer, and what "Mais opções" lists (read when it opens).
    pub prefs: call::DevicePrefs,
    devices: Option<call::AudioDevices>,
    /// The person put on the stage by a click on their tile (CallStage `focus`); None: the grid.
    focus: Option<String>,
    /// The chat beside the stage hidden (RoomScene `chatHidden`, "Ocultar o chat"): the stage takes the room's width.
    pub chat_hidden: bool,
    /// The stage in full screen (CallStage `full`, "Tela cheia"): the window full screen with the stage alone in it;
    /// and what the window was last told (`call_frame` keeps it in step).
    pub full: bool,
    full_told: bool,
    /// Since when the call I am in has had no recorder (the grace before "Esta call não está sendo gravada").
    unrecorded_since: Option<Instant>,
}

impl Calls {
    pub fn new() -> Self {
        let demo = std::env::var("DECO_CALL_DEMO").ok().map(|d| {
            let mut v = CallView { others: 2, people: vec!["ana@example.test".into(), "bia@example.test".into()], ..Default::default() };
            match d.as_str() {
                "joining" => v.phase = Phase::Joining,
                "in" => (v.phase, v.speaking) = (Phase::In, vec!["ana@example.test".into()]),
                "silenced" => (v.phase, v.silenced) = (Phase::In, vec!["bia@example.test".into()]),
                "muted" => (v.phase, v.muted) = (Phase::In, true),
                "reconnecting" => (v.phase, v.reconnecting) = (Phase::In, true),
                "mic" => v.error = Some(CallError::Mic),
                "failed" => v.error = Some(CallError::Failed),
                "dropped" => v.error = Some(CallError::Dropped),
                "screen" => {
                    v.phase = Phase::In;
                    v.sharers = v.people.clone();
                    v.watching = Some(String::new());
                    v.screen = Some(Screen { email: v.people[0].clone(), mid: "demo".into() });
                }
                "sharing" => (v.phase, v.sharing) = (Phase::In, true),
                "limit" => (v.phase, v.notice) = (Phase::In, Some(ShareNotice::Limit)),
                _ => {}
            }
            v
        });
        let demo_frame = demo.as_ref().filter(|v| v.screen.is_some()).map(|_| demo_screen());
        let ring = (std::env::var("DECO_CALL_DEMO").as_deref() == Ok("ring")).then(|| call::Ring { book: "demo-dm".into(), from: "ana@example.test".into(), name: "Ana".into(), until: i64::MAX });
        let demo_empty = match std::env::var("DECO_CALL_DEMO").as_deref() {
            Ok("start") => Some(false),
            Ok("start-menu") => Some(true),
            _ => None,
        };
        let devices = demo.is_some().then(|| call::AudioDevices {
            inputs: vec![call::AudioDevice { id: "mbp".into(), label: "Microfone do MacBook Pro".into() }, call::AudioDevice { id: "usb".into(), label: "Yeti Stereo Microphone".into() }],
            outputs: vec![call::AudioDevice { id: "mbp-out".into(), label: "Alto-falantes do MacBook Pro".into() }, call::AudioDevice { id: "airpods".into(), label: "AirPods Pro".into() }],
        });
        Self { demo, demo_empty, demo_frame, ring, prefs: call::DevicePrefs::load(), devices, ..Default::default() }
    }

    /// The app's call as the UI draws it.
    pub fn view(&self) -> CallView {
        match (&self.demo, &self.hub) {
            (Some(d), _) => d.clone(),
            (None, Some(h)) => h.view(),
            _ => CallView::default(),
        }
    }
}

/// The people in a room's call, without the recorder, each once.
fn people(c: &RoomCall) -> Vec<CallPeer> {
    c.people().into_iter().cloned().collect()
}

impl App {
    /// A room's call, from the live worker.
    pub(crate) fn call_event(&mut self, book: String, mut c: RoomCall) {
        if c.recorded.is_none() {
            c.recorded = self.calls.rooms.get(&book).and_then(|old| old.recorded);
        }
        if let Some(h) = &self.calls.hub {
            h.peers(&book, c.clone());
        }
        self.calls.rooms.insert(book, c);
    }

    /// Each frame (also while the window is hidden): the live worker reads `call.get` for the call's room; the demo
    /// puts its call in the open room; the screen pane follows the call.
    pub(crate) fn call_frame(&mut self, ctx: &egui::Context) {
        if self.calls.demo.is_some() {
            if let Some(id) = self.room_id.clone() {
                let title = self.room.as_ref().map(|r| r.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Sala de teste".into());
                let d = self.calls.demo.as_mut().expect("demo");
                (d.room, d.title) = (id.clone(), title);
                let mut peers: Vec<CallPeer> = ["ana@example.test", "bia@example.test"].iter().enumerate().map(|(i, e)| CallPeer { email: e.to_string(), session: format!("s{i}"), tracks: vec!["mic".into()], muted: (i == 1 && d.silenced.is_empty()).then_some(true), ..Default::default() }).collect();
                if d.active() && !self.me.is_empty() {
                    peers.insert(0, CallPeer { email: self.me.clone(), session: "me".into(), tracks: vec!["mic".into()], ..Default::default() });
                }
                // DECO_CALL_REC=recording|ask|unrecorded (screenshots): the recorder in the call; a DM's question; the
                // recorder missing past its grace
                let rec = std::env::var("DECO_CALL_REC").unwrap_or_default();
                if !rec.is_empty() {
                    if rec == "recording" {
                        peers.push(CallPeer { email: "rec@call-recorder.invalid".into(), session: "rec".into(), ..Default::default() });
                    }
                    let consent = (rec == "ask").then(call::Consent::default);
                    self.calls.unrecorded_since = Some(Instant::now() - Duration::from_millis(call::RECORDER_GRACE_MS));
                    self.calls.rooms.insert(id, RoomCall { peers, recorded: Some(true), consent, ..Default::default() });
                    return;
                }
                if let Some(recorded) = self.calls.demo_empty {
                    peers.clear();
                    self.calls.rooms.insert(id, RoomCall { peers, recorded: Some(recorded), ..Default::default() });
                    return;
                }
                self.calls.rooms.insert(id, RoomCall { peers, ..Default::default() });
            }
        }
        let v = self.calls.view();
        self.screen_frame(&v);
        if self.calls.full != self.calls.full_told {
            self.calls.full_told = self.calls.full;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.calls.full));
        }
        if self.calls.demo.is_some() {
            return;
        }
        let want = v.active().then(|| v.room.clone());
        if want != self.calls.told {
            self.calls.told = want.clone();
            self.tx.send(Cmd::CallRoom(want)).ok();
        }
    }

    /// The screen pane follows the call (session.ts's stage): it opens by itself when someone starts sharing while you
    /// look at the call's room with nothing else beside the chat, and closes when nobody shares any more. The screen is
    /// received only while the pane is on show (drawn in the last second: a minimized window draws nothing), the one
    /// picked in it.
    fn screen_frame(&mut self, v: &CallView) {
        // (the demo's call has no room until one is open)
        let sharing = v.phase == Phase::In && !v.sharers.is_empty() && !v.room.is_empty();
        if self.nav.side != Some(Side::Screen) {
            self.calls.auto = None;
        }
        if sharing != self.calls.sharing {
            self.calls.sharing = sharing;
            let here = !self.nav.home && self.room_id.as_deref() == Some(v.room.as_str());
            if sharing && here && self.nav.side.is_none() {
                self.calls.auto = Some(self.show_doc);
                self.nav.side = Some(Side::Screen);
                self.show_doc = true;
            }
        }
        // the stage stays while the call does (its people without a screen); it closes with the call
        if !v.active() && self.nav.side == Some(Side::Screen) && self.calls.demo.is_none() {
            self.call_hide_screen();
        }
        if !v.active() {
            self.calls.pick.clear(); // the next call starts on the first that shares
            self.calls.focus = None;
        }
        // the stage gone (another pane, another room, the call over): the chat back, out of full screen (RoomScene
        // closeStage)
        if (self.calls.chat_hidden || self.calls.full) && (self.nav.side != Some(Side::Screen) || self.nav.home) && self.calls.demo.is_none() {
            self.call_stage_reset();
        }
        if v.screen.is_none() {
            self.calls.screen_tex = None;
        }
        // the recorder takes some seconds to join: the warning waits (CallStage `waited`)
        let recorder = self.calls.rooms.get(&v.room).is_some_and(|c| c.peers.iter().any(|x| call::is_recorder(&x.email)));
        if v.phase != Phase::In || recorder {
            self.calls.unrecorded_since = None;
        } else if self.calls.demo.is_none() {
            self.calls.unrecorded_since.get_or_insert_with(Instant::now);
        }
        let shown = self.calls.pane_seen.is_some_and(|t| t.elapsed() < Duration::from_secs(1));
        if let Some(h) = &self.calls.hub {
            h.watch(shown.then_some(self.calls.pick.as_str()));
        }
    }

    /// The screen pane, in the call's room (the panel's monitor, the green phone while in the call).
    fn call_show_screen(&mut self, room: &str) {
        if self.nav.home || self.room_id.as_deref() != Some(room) {
            self.open_at(room, "main");
        }
        if self.nav.side != Some(Side::Screen) {
            self.calls.auto = Some(self.show_doc);
        }
        self.nav.side = Some(Side::Screen);
        self.show_doc = true;
    }

    /// Closes the screen pane: the doc as it was before it opened.
    fn call_hide_screen(&mut self) {
        self.nav.side = None;
        self.call_stage_reset();
        if let Some(was) = self.calls.auto.take() {
            self.show_doc = was;
        }
    }

    /// The chat beside the stage again, and the window out of full screen if the stage had put it there.
    fn call_stage_reset(&mut self) {
        self.calls.chat_hidden = false;
        self.calls.full = false;
    }

    /// The screen pane (the web's stage with a screen on it): whose screen, a pick when several share (only that one
    /// is received), and the picture fitted to the pane on black. Repaints at 30 fps while open (frames come at most
    /// that fast; one that came between two paints is dropped).
    pub(crate) fn call_screen_pane(&mut self, ui: &mut egui::Ui, rect: Rect, p: &Palette) {
        self.calls.pane_seen = Some(Instant::now());
        ui.ctx().request_repaint_after(Duration::from_millis(33));
        let v = self.calls.view();
        let frame = match &self.calls.hub {
            Some(h) => h.frame(),
            None => self.calls.demo_frame.take(),
        };
        if let (Some(f), Some(s)) = (frame, &v.screen)
            && f.mid == s.mid
        {
            let img = egui::ColorImage::from_rgba_unmultiplied(f.size, &f.rgba);
            match &mut self.calls.screen_tex {
                Some((mid, t)) => {
                    t.set(img, egui::TextureOptions::LINEAR);
                    *mid = f.mid;
                }
                None => self.calls.screen_tex = Some((f.mid, ui.ctx().load_texture("call-screen", img, egui::TextureOptions::LINEAR))),
            }
        }
        let who = v.screen.as_ref().map(|s| s.email.clone()).or_else(|| v.sharers.first().cloned());
        let names: Vec<(String, String)> = v.sharers.iter().map(|e| (e.clone(), self.call_name(e))).collect();
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("call_screen").max_rect(rect));
        let title = match &who {
            Some(e) => trf("Tela de {name}", &[("name", &self.call_name(e))]),
            None if !v.title.is_empty() => v.title.clone(),
            None => tr("Na call").to_string(),
        };
        // the people on the stage (the room's word, the recorder left out), each with their colour
        let peers: Vec<CallPeer> = self.calls.rooms.get(&v.room).map(people).filter(|x| !x.is_empty()).unwrap_or_else(|| v.people.iter().map(|e| CallPeer { email: e.clone(), ..Default::default() }).collect());
        // the stage's top bar (CallStage `data-call-top`): where the call is and how many are in it, then "Ocultar o
        // chat" / "Mostrar o chat" (the controls' chat button) and "Tela cheia" / "Sair da tela cheia"
        let bar = crate::panels::pane_header(&mut ui, &title, Some(peers.len()), p);
        let mut right = ui.new_child(egui::UiBuilder::new().id_salt("call_stage_top").max_rect(bar).layout(egui::Layout::right_to_left(egui::Align::Center)));
        right.spacing_mut().item_spacing.x = 4.0;
        let (icon, tip) = if self.calls.full { (Icon::Shrink, tr("Sair da tela cheia")) } else { (Icon::Expand, tr("Tela cheia")) };
        let f = right.add(ds::button::Button::icon(icon, tip).size(ds::button::Size::Icon).color(p.muted_fg).hover(p.accent, p.foreground));
        self.hits.insert("call_full".into(), f.rect);
        let esc = self.calls.full && ui.ctx().memory(|m| m.top_modal_layer()).is_none() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        // "Tela cheia" / "Sair da tela cheia" (CallStage `fullscreen`): the window full screen, the stage alone in it,
        // like a video app; Esc or the button gives the room back as it was (call_frame tells the window)
        if f.clicked() || esc {
            self.calls.full = !self.calls.full;
        }
        if !self.calls.full {
            let tip = if self.calls.chat_hidden { tr("Mostrar o chat") } else { tr("Ocultar o chat") };
            let c = right.add(ds::button::Button::icon(Icon::MessageCircle, tip).size(ds::button::Size::Icon).color(if self.calls.chat_hidden { p.muted_fg } else { p.foreground }).hover(p.accent, p.foreground));
            self.hits.insert("call_chat".into(), c.rect);
            if c.clicked() {
                self.calls.chat_hidden = !self.calls.chat_hidden;
            }
        }
        let mut picked = None;
        if names.len() > 1 {
            ui.horizontal(|ui| {
                for (email, name) in &names {
                    if crate::panels::button(ui, name, who.as_deref() == Some(email.as_str()), p).clicked() {
                        picked = Some(email.clone());
                    }
                }
            });
            ui.add_space(8.0);
        }
        if let Some(e) = picked {
            self.calls.pick = e;
        }
        let area = ui.available_rect_before_wrap();
        let cx = ds::colors(ui.ctx());
        ui.painter().rect_filled(area, radius::LG, cx.call_stage);
        self.hits.insert("call_stage".into(), area);
        let mut inner = area.shrink(8.0);
        // the recording, at the stage's top (CallStage `data-call-top`): Gravando, a DM's question, or what is waited for
        let waited = self.calls.unrecorded_since.is_some_and(|t| t.elapsed() >= Duration::from_millis(call::RECORDER_GRACE_MS));
        let mark = self.calls.rooms.get(&v.room).map_or(call::RecordMark::None, |c| call::record_mark(c, &self.me, waited));
        if mark != call::RecordMark::None {
            let row = Rect::from_min_size(inner.min, vec2(inner.width(), 28.0));
            self.call_record_row(&mut ui, row, mark);
            inner.min.y = row.bottom() + 8.0;
        }
        let colors = call::call_colors(&peers.iter().map(|x| x.email.clone()).collect::<Vec<_>>());
        if self.calls.focus.as_ref().is_some_and(|f| !peers.iter().any(|x| &x.email == f)) {
            self.calls.focus = None;
        }
        // what fills the stage: a shared screen, else the person clicked, else the grid of everyone
        let top = if v.sharers.is_empty() { None } else { Some(()) };
        let focus = self.calls.focus.clone();
        let strip = if (top.is_some() || focus.is_some()) && peers.len() > usize::from(top.is_none()) { 72.0 + 8.0 } else { 0.0 };
        let main = Rect::from_min_max(inner.min, pos2(inner.right(), inner.bottom() - strip));
        let mut clicked = None;
        if top.is_some() {
            self.hits.insert("call_screen_frame".into(), main);
            let tex = self.calls.screen_tex.as_ref().filter(|(mid, _)| v.screen.as_ref().is_some_and(|s| &s.mid == mid));
            match tex {
                Some((_, t)) => {
                    let s = t.size_vec2();
                    let k = (main.width() / s.x.max(1.0)).min(main.height() / s.y.max(1.0));
                    let r = Rect::from_center_size(main.center(), s * k);
                    egui::Image::new((t.id(), r.size())).paint_at(&ui, r);
                }
                None => {
                    ui.painter().text(main.center(), Align2::CENTER_CENTER, tr("Carregando a tela…"), ds::body(ds::weight::MEDIUM), cx.call_muted_foreground);
                }
            }
        } else if let Some(f) = &focus {
            let i = peers.iter().position(|x| &x.email == f).unwrap_or(0);
            let [w, h] = call::tile_size(1, 1, main.width(), main.height());
            let r = Rect::from_center_size(main.center(), vec2(w, h));
            if self.call_tile(&mut ui, r, &peers[i], colors[i], &v, false).clicked() {
                clicked = Some(f.clone());
            }
        } else {
            let (cols, rows) = call::grid(peers.len(), main.width(), main.height());
            let [w, h] = call::tile_size(cols, rows, main.width(), main.height());
            let (w, h) = if rows > 4 { let w = (main.width() - 8.0 * (cols as f32 - 1.0)) / cols as f32; (w, w * 9.0 / 16.0) } else { (w, h) };
            let total_h = rows as f32 * h + (rows as f32 - 1.0) * 8.0;
            let y0 = main.top() + ((main.height() - total_h) / 2.0).max(0.0);
            for (row, chunk) in peers.chunks(cols).enumerate() {
                let n = chunk.len() as f32;
                let x0 = main.center().x - (n * w + (n - 1.0) * 8.0) / 2.0;
                for (k, peer) in chunk.iter().enumerate() {
                    let i = row * cols + k;
                    let r = Rect::from_min_size(pos2(x0 + k as f32 * (w + 8.0), y0 + row as f32 * (h + 8.0)), vec2(w, h));
                    if r.top() > main.bottom() {
                        break;
                    }
                    if self.call_tile(&mut ui, r, peer, colors[i], &v, false).clicked() {
                        clicked = Some(peer.email.clone());
                    }
                }
            }
        }
        // the strip under a screen or a person on the stage: the others, small
        if strip > 0.0 {
            let mut x = inner.left();
            for (i, peer) in peers.iter().enumerate() {
                if top.is_none() && focus.as_deref() == Some(peer.email.as_str()) {
                    continue;
                }
                if x + 128.0 > inner.right() {
                    break;
                }
                let r = Rect::from_min_size(pos2(x, inner.bottom() - 72.0), vec2(128.0, 72.0));
                if self.call_tile(&mut ui, r, peer, colors[i], &v, true).clicked() {
                    clicked = Some(peer.email.clone());
                }
                x += 128.0 + 8.0;
            }
        }
        // a click puts that person on the stage (and takes them off); with a screen on, it picks whose screen
        if let Some(e) = clicked {
            if top.is_some() {
                if v.sharers.contains(&e) {
                    self.calls.pick = e;
                }
            } else {
                self.calls.focus = if focus.as_deref() == Some(e.as_str()) { None } else { Some(e) };
            }
        }
    }

    /// The stage's word on the recording (CallStage's top bar): a chip on the stage's colour, the red dot of Gravando,
    /// the amber warning when a recorded room's call goes on without its recorder; in a DM, the question with Gravar
    /// and Não gravar (`call.consent`).
    fn call_record_row(&mut self, ui: &mut egui::Ui, row: Rect, mark: call::RecordMark) {
        use call::RecordMark as M;
        let cx = ds::colors(ui.ctx());
        let chip = |ui: &mut egui::Ui, text: &str, fill: Color32, ink: Color32, lead: Option<Icon>, dot: bool| -> Rect {
            let g = ui.painter().layout_no_wrap(text.to_string(), ds::font(ds::META, ds::weight::MEDIUM), ink);
            let pad = if dot || lead.is_some() { 8.0 + 12.0 + 6.0 } else { 8.0 };
            let r = Rect::from_min_size(pos2(row.left(), row.center().y - 12.0), vec2(pad + g.size().x + 8.0, 24.0));
            ui.painter().rect_filled(r, radius::FULL, fill);
            let c = pos2(r.left() + 8.0 + 6.0, r.center().y);
            if dot {
                ui.painter().circle_filled(c, 4.0, cx.destructive);
            }
            if let Some(i) = lead {
                icons::paint(ui.painter(), Rect::from_center_size(c, Vec2::splat(12.0)), i, 12.0, ink);
            }
            ui.painter().galley(ds::text_pos(r.left() + pad, r.center().y, &g), g, ink);
            r
        };
        let r = match mark {
            M::None => return,
            M::Recording => {
                let r = chip(ui, tr("Gravando"), cx.call_chip, cx.call_foreground, None, true);
                ui.interact(r, egui::Id::new("call_recording"), Sense::hover()).ds_tooltip(tr("Gravando: esta call vai para o Grain"));
                r
            }
            M::Declined | M::NoRecord => chip(ui, tr("Esta call não vai ser gravada"), cx.call_chip, cx.call_foreground, None, false),
            M::Waiting => chip(ui, tr("Gravação: esperando a outra pessoa aceitar"), cx.call_chip, cx.call_foreground, None, false),
            M::Unrecorded => chip(ui, tr("Esta call não está sendo gravada"), cx.warning, cx.warning_foreground, Some(Icon::AlertTriangle), false),
            M::Ask => {
                let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("call_consent").max_rect(row).layout(egui::Layout::right_to_left(egui::Align::Center)));
                ui.spacing_mut().item_spacing.x = 6.0;
                let no = ui.add(ds::button::Button::new(tr("Não gravar")).variant(ds::button::Variant::Outline).size(ds::button::Size::Sm));
                let yes = ui.add(ds::button::Button::new(tr("Gravar")).variant(ds::button::Variant::Secondary).size(ds::button::Size::Sm));
                self.hits.insert("call_consent_no".into(), no.rect);
                self.hits.insert("call_consent_yes".into(), yes.rect);
                let answer = if yes.clicked() { Some(true) } else if no.clicked() { Some(false) } else { None };
                if let (Some(yes), Some(h)) = (answer, &self.calls.hub) {
                    h.room_command(serde_json::json!({"t": "call.consent", "yes": yes}));
                }
                let width = (yes.rect.left() - 8.0 - row.left()).max(40.0);
                let mut job = egui::text::LayoutJob::simple(tr("Gravar esta call no Grain? Só grava se as duas pessoas aceitarem.").to_string(), ds::font(ds::META, ds::weight::MEDIUM), cx.call_foreground, width);
                job.wrap.max_rows = 2;
                let g = ui.painter().layout_job(job);
                let r = Rect::from_min_size(pos2(row.left(), row.center().y - g.size().y / 2.0), g.size());
                ui.painter().galley(r.min, g, cx.call_foreground);
                r
            }
        };
        self.hits.insert("call_record_mark".into(), r);
    }

    /// A person's tile on the stage (CallStage `tile`): their colour, their face, the green ring while they speak, and
    /// the name chip with a muted mic, silenced for me, a shared screen; a right-click on another's: Silenciar pra mim.
    fn call_tile(&mut self, ui: &mut egui::Ui, r: Rect, peer: &CallPeer, color: usize, v: &CallView, small: bool) -> egui::Response {
        let cx = ds::colors(ui.ctx());
        let e = &peer.email;
        let fill = [cx.call_1, cx.call_2, cx.call_3, cx.call_4, cx.call_5, cx.call_6][color % 6];
        let resp = ui.interact(r, egui::Id::new(("call_tile", e.as_str())), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let pt = ui.painter();
        pt.rect_filled(r, radius::XL, fill);
        let face = if small { 32.0 } else { (r.height() * 0.32).clamp(40.0, 96.0) };
        crate::avatar::paint(ui.ctx(), pt, Rect::from_center_size(r.center(), Vec2::splat(face)), e);
        if v.speaking.contains(e) {
            pt.rect_stroke(r.shrink(1.5), radius::XL, Stroke::new(3.0, cx.success), egui::StrokeKind::Inside);
        }
        let muted = peer.muted() || (*e == self.me && v.muted);
        let silenced = v.silenced.contains(e);
        let screen = peer.tracks.iter().any(|t| t == "screen") || (*e == self.me && v.sharing);
        let font = if small { ds::font(10.0, ds::weight::MEDIUM) } else { ds::meta() };
        let (pad, at) = if small { (6.0, 4.0) } else { (8.0, 8.0) };
        let icons_w = [muted, silenced, screen].iter().filter(|x| **x).count() as f32 * 16.0;
        let mut job = egui::text::LayoutJob::simple_singleline(self.call_name(e), font, cx.call_foreground);
        job.wrap = egui::text::TextWrapping::truncate_at_width((r.width() - 2.0 * at - 2.0 * pad - icons_w).max(16.0));
        let g = pt.layout_job(job);
        let chip_h = g.size().y + if small { 4.0 } else { 8.0 };
        let chip = Rect::from_min_size(pos2(r.left() + at, r.bottom() - at - chip_h), vec2(g.size().x + 2.0 * pad + icons_w, chip_h));
        pt.rect_filled(chip, radius::MD, cx.call_chip);
        let mut x = chip.left() + pad + g.size().x + 4.0;
        pt.galley(pos2(chip.left() + pad, chip.center().y - g.size().y / 2.0), g, cx.call_foreground);
        for (on, icon, ink) in [(muted, Icon::MicOff, cx.destructive), (silenced, Icon::VolumeX, cx.call_muted_foreground), (screen, Icon::Monitor, cx.call_foreground)] {
            if on {
                icons::paint(pt, Rect::from_min_size(pos2(x, chip.center().y - 6.0), Vec2::splat(12.0)), icon, 12.0, ink);
                x += 16.0;
            }
        }
        self.hits.insert(format!("call_tile_{e}"), r);
        if v.phase == Phase::In && *e != self.me {
            self.call_silence_menu(&resp, e, silenced);
        }
        resp
    }

    /// "Silenciar pra mim" / "Ouvir de novo" on a right-click of another person's face or tile.
    fn call_silence_menu(&mut self, r: &egui::Response, e: &str, silenced: bool) {
        if self.calls.hub.is_none() && self.calls.demo.is_none() {
            return;
        }
        let label = if silenced { tr("Ouvir de novo") } else { tr("Silenciar pra mim") };
        let icon = if silenced { Icon::Volume } else { Icon::VolumeX };
        let picked = ds::menu::ContextMenu::new(r).width(208.0).show(|m| m.item(ds::menu::Item::new(label).icon(icon)).clicked()).unwrap_or(false);
        if picked {
            if let Some(h) = &self.calls.hub {
                h.toggle_silence(e);
            }
            if let Some(d) = self.calls.demo.as_mut() {
                if silenced { d.silenced.retain(|x| x != e) } else { d.silenced.push(e.to_string()) }
            }
        }
    }

    /// The open room's call, when the room has calls (its state has a `call`).
    fn room_call(&self) -> Option<&RoomCall> {
        let id = self.room_id.as_ref().filter(|id| !crate::chat_channel::is_id(id))?;
        self.calls.rooms.get(id)
    }

    /// A person's first name, as the web's personName.
    fn call_name(&self, email: &str) -> String {
        let full = if email == self.me { self.my_name.clone() } else { self.name_of(email) };
        let full = if full.is_empty() { email.split('@').next().unwrap_or(email).to_string() } else { full };
        full.split_whitespace().next().unwrap_or(&full).to_string()
    }

    /// A call line's "Entrar na call" (CallLine.svelte `on && !inIt`): `room`'s call has people and you are not one of
    /// them.
    pub(crate) fn call_line_join(&self, room: &str) -> bool {
        self.calls.rooms.get(room).is_some_and(|c| call::line_join(c, &self.me))
    }

    /// Join the open room's call (Iniciar chamada, Entrar na call; `record` false: Call sem gravar).
    pub(crate) fn call_join(&mut self, record: bool) {
        let Some(room) = self.room_id.clone() else { return };
        let title = self.room.as_ref().map(|r| r.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| self.rooms.iter().find(|r| r.room_id == room).map(|r| r.title.clone()).unwrap_or_default());
        let thread = match &self.view {
            crate::View::Epic(e) => e.clone(),
            _ => "main".to_string(),
        };
        self.join_call(&room, &title, &thread, record);
    }

    /// Join `room`'s call. Built without the engine: the room in the browser.
    fn join_call(&self, room: &str, title: &str, thread: &str, record: bool) {
        if crate::chat_channel::is_id(room) {
            return;
        }
        let Some(h) = self.calls.hub.clone().filter(|_| call::NATIVE) else {
            if self.calls.demo.is_none() {
                let _ = crate::open_url(&crate::thread_menu::in_browser(&crate::thread_menu::thread_link(&crate::jobs::origin(), room, "")));
            }
            return;
        };
        h.join(room, title, thread, record);
    }

    /// Is the app in (or joining) this room's call?
    fn in_call_here(&self, v: &CallView) -> bool {
        v.active() && self.room_id.as_deref() == Some(v.room.as_str())
    }

    /// The top bar's call button (RoomHeader's, after the pane tabs; RoomScene `callIdle`): "Call" with its phone
    /// while the room's call is empty and the app is not in it; the label hides on a narrow bar (`compact`). Where the
    /// room's calls are recorded it opens a menu: "Iniciar chamada" (or "Ligar para {name}") and "Call sem gravar".
    /// Called inside the bar's right-to-left layout.
    pub(crate) fn call_start_button(&mut self, ui: &mut egui::Ui, peer_name: Option<&str>, compact: bool, p: &Palette) {
        let v = self.calls.view();
        let Some(c) = self.room_call() else {
            // calls on but the room not read yet (room.get brings its call): the button's slot, its icon quiet and
            // inert, so the bar doesn't move when the call's state lands (web #1474, RoomSkeleton's Call)
            let pending = self.room.is_none() && self.room_id.as_ref().is_some_and(|id| !crate::chat_channel::is_id(id) && !self.calls.rooms.contains_key(id));
            if pending {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
                icons::paint(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(crate::ds::button::ICON)), Icon::CallPhone, crate::ds::button::ICON, p.muted_fg);
                self.hits.insert("call_slot".into(), r);
            }
            return;
        };
        let start = call::start(Some(c), self.in_call_here(&v));
        if start == call::Start::Hidden {
            return;
        }
        let label = match peer_name {
            Some(n) => trf("Ligar para {name}", &[("name", n)]),
            None => tr("Iniciar chamada").to_string(),
        };
        let menu = start == call::Start::Menu;
        let b = if compact {
            ds::button::Button::icon(Icon::CallPhone, tr("Call")).size(ds::button::Size::Icon)
        } else {
            let b = ds::button::Button::new(tr("Call")).variant(ds::button::Variant::Ghost).leading(Icon::CallPhone).tooltip(tr("Call"));
            if menu { b.trailing(Icon::ChevronDown) } else { b }
        };
        let b = ui.add(b.id(egui::Id::new("call_start")).color(p.muted_fg).hover(p.accent, p.foreground));
        self.hits.insert("call_start".into(), b.rect);
        if !menu {
            if b.clicked() {
                self.call_join(true);
            }
            return;
        }
        let mut pick = None;
        ds::menu::Dropdown::new(&b).align(ds::float::Align::End).width(224.0).show(|m| {
            if m.item(ds::menu::Item::new(label.clone()).icon(Icon::CallPhone)).clicked() {
                pick = Some(true);
            }
            if m.item(ds::menu::Item::new(tr("Call sem gravar")).icon(Icon::VideoRecorderOff)).clicked() {
                pick = Some(false);
            }
        });
        if let Some(record) = pick {
            self.call_join(record);
        }
    }

    /// CallControls (the view's control, before the pane tabs after a divider): with people in the call, the green
    /// phone and how many; in the call while the room doesn't list you yet, a quiet phone.
    pub(crate) fn call_controls(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let v = self.calls.view();
        let Some(c) = self.room_call() else { return };
        let here = self.in_call_here(&v);
        let ppl = people(c);
        if ppl.is_empty() && !here {
            return; // the start button has it
        }
        if ppl.is_empty() {
            icons::icon(ui, Icon::CallPhone, 18.0, p.muted_fg).ds_tooltip(tr("Iniciar call"));
        } else {
            let who: Vec<String> = ppl.iter().map(|x| self.call_name(&x.email)).collect();
            let tip = if here { tr("Voltar para a call").to_string() } else { trf("Entrar na call: {people}", &[("people", &who.join(", "))]) };
            let n = ui.painter().layout_no_wrap(ppl.len().to_string(), ds::body(ds::weight::MEDIUM), Color32::WHITE);
            let (rect, resp) = ui.allocate_exact_size(vec2(10.0 + 14.0 + 4.0 + n.size().x + 10.0, 32.0), Sense::click());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tip);
            let c = ds::colors(ui.ctx());
            let fill = if resp.hovered() { c.success.gamma_multiply(0.9) } else { c.success };
            ui.painter().rect_filled(rect, radius::FULL, fill);
            icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.left() + 17.0, rect.center().y), Vec2::splat(14.0)), Icon::CallPhone, 14.0, c.success_foreground);
            ui.painter().galley(ds::text_pos(rect.left() + 28.0, rect.center().y, &n), n, c.success_foreground);
            self.hits.insert("call_pill".into(), rect);
            // in the call: the shared screen, when there is one (the panel at the foot is the rest of the call)
            if resp.clicked() {
                if !here {
                    self.call_join(true);
                } else {
                    self.call_show_screen(&v.room);
                }
            }
        }
        // the divider between the title's side and the view's controls
        let (d, _) = ui.allocate_exact_size(vec2(9.0, 32.0), Sense::hover());
        ui.painter().vline(d.center().x, (d.center().y - 8.0)..=(d.center().y + 8.0), Stroke::new(1.0, p.border));
    }

    /// CallSidebarRow, above the threads (not in a DM): a call is on in this room and the app is not in it. The
    /// height it took (with the gap under it), 0 when not drawn.
    pub(crate) fn call_sidebar_row(&mut self, ui: &mut egui::Ui, l: f32, r: f32, top: f32, p: &Palette) -> f32 {
        let v = self.calls.view();
        let Some(c) = self.room_call() else { return 0.0 };
        let ppl = people(c);
        if ppl.is_empty() || self.in_call_here(&v) {
            return 0.0;
        }
        let row = Rect::from_min_max(pos2(l, top), pos2(r, top + 36.0));
        let who: Vec<String> = ppl.iter().map(|x| self.call_name(&x.email)).collect();
        ui.interact(row, egui::Id::new("call_row"), Sense::hover()).ds_tooltip(who.join(", "));
        let pt = ui.painter();
        pt.rect_filled(row, radius::LG, p.sidebar_accent);
        let cx = ds::colors(ui.ctx());
        let dot = Rect::from_center_size(pos2(row.left() + 8.0 + 10.0, row.center().y), Vec2::splat(20.0));
        pt.circle_filled(dot.center(), 10.0, cx.success);
        icons::paint(pt, dot, Icon::CallPhone, 11.0, cx.success_foreground);
        let label = trf("Na call · {n}", &[("n", &ppl.len().to_string())]);
        let g = pt.layout_no_wrap(label, ds::body(ds::weight::MEDIUM), p.foreground);
        let lx = dot.right() + 8.0;
        let after = lx + g.size().x + 8.0;
        pt.galley(ds::text_pos(lx, row.center().y, &g), g, p.foreground);
        // the button at the end: xs, success, rounded-full
        let bt = pt.layout_no_wrap(tr("Entrar na call").to_string(), ds::font(ds::META, ds::weight::MEDIUM), cx.success_foreground);
        let b = Rect::from_min_max(pos2(row.right() - 8.0 - bt.size().x - 20.0, row.center().y - 12.0), pos2(row.right() - 8.0, row.center().y + 12.0));
        // the faces between, overlapping (-space-x-1.5), ringed in the row's colour
        let mut x = after;
        for peer in ppl.iter().take(4) {
            if x + 20.0 > b.left() - 8.0 {
                break;
            }
            let f = Rect::from_min_size(pos2(x, row.center().y - 10.0), Vec2::splat(20.0));
            pt.circle_filled(f.center(), 12.0, p.sidebar_accent);
            crate::avatar::paint(ui.ctx(), pt, f, &peer.email);
            x += 14.0;
        }
        let resp = ui.interact(b, egui::Id::new("call_join"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let fill = if resp.hovered() { cx.success.gamma_multiply(0.9) } else { cx.success };
        ui.painter().rect_filled(b, radius::FULL, fill);
        ui.painter().galley(ds::text_pos(b.left() + 10.0, b.center().y, &bt), bt, cx.success_foreground);
        self.hits.insert("call_join".into(), b);
        if resp.clicked() {
            self.call_join(true);
        }
        36.0 + 12.0
    }

    /// The panel over the sidebar's foot (CallPanel) while the app is in a call, or what ended it: its height with
    /// the 8 pt gap above the foot, 0 when there is nothing.
    pub(crate) fn call_panel_height(&self) -> f32 {
        let v = self.calls.view();
        match (v.active(), v.error) {
            (true, _) => 92.0 + if v.notice.is_some() { 72.0 } else { 0.0 } + 8.0,
            (false, Some(_)) => 84.0 + 8.0,
            _ => 0.0,
        }
    }

    /// Draws it in `rect` (its height from `call_panel_height`, without the gap).
    pub(crate) fn call_panel(&mut self, ui: &mut egui::Ui, rect: Rect, p: &Palette) {
        let v = self.calls.view();
        let cx = ds::colors(ui.ctx());
        ui.painter().rect_filled(rect, radius::XL, theme::mix(p.sidebar, p.sidebar_accent, 0.5));
        if !v.active() {
            if let Some(e) = v.error {
                self.call_error(ui, rect, e, p);
            }
            return;
        }
        let live = v.phase == Phase::In;
        // row 1: the phone, "Na call" (or Conectando… / Reconectando…) over where; Sair da call at the end
        let row = Rect::from_min_max(pos2(rect.left() + 8.0, rect.top() + 8.0), pos2(rect.right() - 8.0, rect.top() + 44.0));
        let leave = Rect::from_center_size(pos2(row.right() - 16.0, row.center().y), Vec2::splat(32.0));
        let open = Rect::from_min_max(row.min, pos2(leave.left() - 4.0, row.bottom()));
        // the call's place: a click goes to its room (the web opens its stage; this app has none yet)
        let o = ui.interact(open, egui::Id::new("call_panel_open"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tr("Voltar para a call"));
        if o.hovered() {
            ui.painter().rect_filled(open, radius::LG, p.sidebar_accent);
        }
        self.hits.insert("call_panel_open".into(), open);
        if o.clicked() {
            self.call_show_screen(&v.room);
        }
        let pt = ui.painter();
        let dot = Rect::from_center_size(pos2(open.left() + 4.0 + 14.0, row.center().y), Vec2::splat(28.0));
        pt.circle_filled(dot.center(), 14.0, cx.success);
        icons::paint(pt, dot, Icon::CallPhone, 14.0, cx.success_foreground);
        let (state, ink) = match (live, v.reconnecting) {
            (true, false) => (tr("Na call"), cx.success),
            (true, true) => (tr("Reconectando…"), p.warning),
            _ => (tr("Conectando…"), cx.success),
        };
        let tx = dot.right() + 8.0;
        let width = open.right() - tx - 4.0;
        let g = pt.layout_no_wrap(state.to_string(), ds::body(ds::weight::SEMIBOLD), ink);
        pt.galley(pos2(tx, row.center().y - 17.0), g, ink);
        let mut job = egui::text::LayoutJob::simple_singleline(v.title.clone(), ds::meta(), p.muted_fg);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(20.0));
        let g = pt.layout_job(job);
        pt.galley(pos2(tx, row.center().y + 1.0), g, p.muted_fg);
        let lr = ui.interact(leave, egui::Id::new("call_leave"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tr("Sair da call"));
        let dark = ds::is_dark(ui.ctx());
        let red = ds::button::look(ds::button::Variant::Destructive, lr.hovered(), false, cx, dark);
        ui.painter().circle_filled(leave.center(), 16.0, red.fill);
        icons::paint(ui.painter(), leave, Icon::HangUp, 16.0, red.fg);
        self.hits.insert("call_leave".into(), leave);
        if lr.clicked() {
            if let Some(h) = &self.calls.hub {
                h.leave();
            }
        }
        // row 2: the microphone (live only), then who is in the call
        let y = row.bottom() + 8.0 + 16.0;
        let mic = Rect::from_center_size(pos2(rect.left() + 8.0 + 4.0 + 16.0, y), Vec2::splat(32.0));
        let label = if v.muted { tr("Ativar o microfone") } else { tr("Silenciar o microfone") };
        let mr = ui.interact(mic, egui::Id::new("call_mute"), if live { Sense::click() } else { Sense::hover() }).ds_tooltip(label);
        let (fill, ink) = match (v.muted, mr.hovered() && live) {
            (true, _) => (cx.destructive, cx.destructive_foreground),
            (false, true) => (p.sidebar_accent, p.foreground),
            (false, false) => (p.background, p.foreground),
        };
        let alpha = if live { 1.0 } else { 0.5 };
        ui.painter().circle_filled(mic.center(), 16.0, fill.gamma_multiply(alpha));
        icons::paint(ui.painter(), mic, if v.muted { Icon::MicOff } else { Icon::Mic }, 16.0, ink.gamma_multiply(alpha));
        self.hits.insert("call_mute".into(), mic);
        if mr.clicked() && live {
            if let Some(h) = &self.calls.hub {
                h.toggle_mute();
            }
        }
        let mut faces = mic.right() + 10.0;
        // my screen: shared from here, or stopped (live, with the engine)
        if live && (self.calls.hub.is_some() || self.calls.demo.is_some()) {
            let b = Rect::from_center_size(pos2(faces - 2.0 + 16.0, y), Vec2::splat(32.0));
            let tip = if v.sharing { tr("Parar de compartilhar a tela") } else { tr("Compartilhar a tela") };
            let r = ui.interact(b, egui::Id::new("call_share"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tip);
            let (fill, ink) = match (v.sharing, r.hovered()) {
                (true, _) => (cx.success, cx.success_foreground),
                (false, true) => (p.sidebar_accent, p.foreground),
                (false, false) => (p.background, p.foreground),
            };
            ui.painter().circle_filled(b.center(), 16.0, fill);
            icons::paint(ui.painter(), b, Icon::Monitor, 16.0, ink);
            self.hits.insert("call_share".into(), b);
            self.call_share_click(&r, v.sharing);
            faces = b.right() + 10.0;
        }
        // Mais opções (CallStage's ⋯): the microphone with its level, the audio output (live only)
        if live && (self.calls.hub.is_some() || self.calls.demo.is_some()) {
            let b = Rect::from_center_size(pos2(faces - 2.0 + 16.0, y), Vec2::splat(32.0));
            let r = ui.interact(b, egui::Id::new("call_more"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tr("Mais opções"));
            let open = ds::menu::is_open(ui.ctx(), r.id);
            let fill = if r.hovered() || open { p.sidebar_accent } else { p.background };
            ui.painter().circle_filled(b.center(), 16.0, fill);
            icons::paint(ui.painter(), b, Icon::MoreH, 16.0, p.foreground);
            self.hits.insert("call_more".into(), b);
            self.call_more(&r);
            faces = b.right() + 10.0;
        }
        // someone shares a screen: the monitor opens (or closes) the screen pane, in the call's room
        if let Some(first) = v.sharers.first() {
            let b = Rect::from_center_size(pos2(faces - 2.0 + 16.0, y), Vec2::splat(32.0));
            let on = self.show_doc && self.nav.side == Some(Side::Screen);
            let tip = trf("Ver a tela de {name}", &[("name", &self.call_name(first))]);
            let r = ui.interact(b, egui::Id::new("call_screen"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tip);
            let (fill, ink) = match (on, r.hovered()) {
                (true, _) => (cx.success, cx.success_foreground),
                (false, true) => (p.sidebar_accent, p.foreground),
                (false, false) => (p.background, p.foreground),
            };
            ui.painter().circle_filled(b.center(), 16.0, fill);
            icons::paint(ui.painter(), b, Icon::Monitor, 16.0, ink);
            self.hits.insert("call_screen".into(), b);
            if r.clicked() {
                if on {
                    self.call_hide_screen();
                } else {
                    self.call_show_screen(&v.room);
                }
            }
            faces = b.right() + 10.0;
        }
        // the faces of who is in it (the room's word), ringed in the panel's colour, green while speaking (CallStage's
        // ring-success); a muted microphone and a shared screen marked on the face; how many more after four
        let peers: Vec<CallPeer> = self.calls.rooms.get(&v.room).map(people).unwrap_or_else(|| v.people.iter().map(|e| CallPeer { email: e.clone(), ..Default::default() }).collect());
        let ppl: Vec<String> = peers.iter().map(|x| x.email.clone()).collect();
        let ring = theme::mix(p.sidebar, p.sidebar_accent, 0.5);
        let mut x = faces;
        for peer in peers.iter().take(4) {
            let e = &peer.email;
            let f = Rect::from_min_size(pos2(x, y - 12.0), Vec2::splat(24.0));
            let speaking = v.speaking.contains(e);
            ui.painter().circle_filled(f.center(), 14.0, ring);
            crate::avatar::paint(ui.ctx(), ui.painter(), f, e);
            if speaking {
                ui.painter().circle_stroke(f.center(), 12.5, Stroke::new(2.5, cx.success));
            }
            let muted = peer.muted() || (*e == self.me && v.muted);
            let silenced = v.silenced.contains(e);
            let screen = peer.tracks.iter().any(|t| t == "screen") || (*e == self.me && v.sharing);
            if muted || silenced || screen {
                let b = Rect::from_center_size(pos2(f.right() - 2.0, f.bottom() - 2.0), Vec2::splat(12.0));
                let (bg, ink, icon) = match (muted, silenced) {
                    (true, _) => (cx.destructive, cx.destructive_foreground, Icon::MicOff),
                    (false, true) => (p.muted_fg, p.background, Icon::VolumeX),
                    _ => (p.foreground, p.background, Icon::Monitor),
                };
                ui.painter().circle_filled(b.center(), 7.0, ring);
                ui.painter().circle_filled(b.center(), 6.0, bg);
                icons::paint(ui.painter(), b.shrink(2.5), icon, 7.0, ink);
            }
            self.hits.insert(format!("call_face_{e}"), f);
            // a right-click on another person's face (CallStage's tile menu): "Silenciar pra mim" / "Ouvir de novo"
            if live && *e != self.me {
                let r = ui.interact(f, egui::Id::new(("call_face", e.as_str())), Sense::click());
                self.call_silence_menu(&r, e, silenced);
            }
            x += 18.0;
        }
        if ppl.len() > 4 {
            ui.painter().text(pos2(x + 10.0, y), Align2::LEFT_CENTER, format!("+{}", ppl.len() - 4), ds::meta(), p.muted_fg);
        }
        if !ppl.is_empty() {
            let who: Vec<String> = ppl.iter().map(|e| self.call_name(e)).collect();
            let faces = Rect::from_min_max(pos2(faces, y - 12.0), pos2(rect.right() - 8.0, y + 12.0));
            ui.interact(faces, egui::Id::new("call_faces"), Sense::hover()).ds_tooltip(who.join(", "));
        }
        // row 3: why my share stopped or did not start (session.ts notices, CallStage's limit card)
        if let Some(n) = v.notice {
            let text = match n {
                ShareNotice::Alone => tr("Só você está na call: não há ninguém para ver a sua tela."),
                ShareNotice::Idle => tr("Sua tela parou de ser compartilhada: ela ficou 10 minutos sem mudar."),
                ShareNotice::Limit => tr("O limite de tela deste mês acabou. Abra um Google Meet e mande o link na sala."),
                ShareNotice::Refused => tr("Não consegui compartilhar a tela."),
            };
            let link = match n {
                ShareNotice::Limit => Some((tr("Abrir Google Meet"), "https://meet.new")),
                ShareNotice::Refused if cfg!(target_os = "macos") => Some((tr("Libere o acesso em Ajustes do Sistema"), "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")),
                _ => None,
            };
            let area = Rect::from_min_max(pos2(rect.left() + 10.0, rect.top() + 88.0), pos2(rect.right() - 10.0, rect.bottom() - 8.0));
            if self.call_card(ui, area, "call_notice", text, ds::meta(), 3, link, p) {
                if let Some(h) = &self.calls.hub {
                    h.dismiss_notice();
                }
                if let Some(d) = self.calls.demo.as_mut() {
                    d.notice = None;
                }
            }
        }
    }

    /// "Mais opções" (CallStage's menu): Microfone, with the level it hears now (Nível do microfone) and the
    /// microphones as a radio, and Saída de áudio, the outputs; "Padrão do sistema" first in each. The list is read when
    /// the menu opens (devices.ts refreshDevices); the choice is kept on this computer and used at once.
    fn call_more(&mut self, r: &egui::Response) {
        if r.clicked() && self.calls.demo.is_none() {
            self.calls.devices = Some(call::audio_devices());
        }
        let Some(list) = self.calls.devices.clone() else { return };
        let level = match (&self.calls.hub, &self.calls.demo) {
            (_, Some(d)) => if d.muted { 0.0 } else { 0.08 },
            (Some(h), None) if !self.calls.view().muted => h.stats().mic_level,
            _ => 0.0,
        };
        let (mic, speaker) = (call::chosen_device(&list.inputs, &self.calls.prefs.mic), call::chosen_device(&list.outputs, &self.calls.prefs.speaker));
        let mut chosen: Option<(bool, String)> = None;
        // the room's calls recorded: its live transcript, on or off for the whole room (CallStage `data-call-transcript`)
        let transcript = self.calls.rooms.get(&self.calls.view().room).filter(|c| c.recorded == Some(true)).map(|c| !c.transcript_off);
        let mut flip = None;
        let shown = ds::menu::Dropdown::new(r).side(crate::ds::tooltip::Side::Top, 8.0).width(288.0).show(|m| {
            if !list.inputs.is_empty() {
                m.label_muted(tr("Microfone"));
                // my microphone's level now: it moves when I speak (muted: it stays empty)
                let (bar, _) = m.ui.allocate_exact_size(vec2(m.ui.available_width(), 16.0), Sense::hover());
                let bar = Rect::from_min_max(pos2(bar.left() + 8.0, bar.center().y - 4.0), pos2(bar.right() - 8.0, bar.center().y + 4.0));
                let c = ds::colors(m.ui.ctx());
                m.ui.painter().rect_filled(bar, radius::FULL, c.primary.gamma_multiply(0.2));
                let w = bar.width() * call::meter(level) / 100.0;
                if w > 0.0 {
                    m.ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(w.max(bar.height()), bar.height())), radius::FULL, c.primary);
                }
                m.ui.interact(bar, egui::Id::new("call_mic_level"), Sense::hover()).ds_tooltip(tr("Nível do microfone"));
                if m.item(ds::menu::Item::new(tr("Padrão do sistema")).checked(mic.is_empty())).clicked() {
                    chosen = Some((true, String::new()));
                }
                for (i, d) in list.inputs.iter().enumerate() {
                    let label = if d.label.trim().is_empty() { trf("Microfone {n}", &[("n", &(i + 1).to_string())]) } else { d.label.clone() };
                    if m.item(ds::menu::Item::new(label).checked(mic == d.id)).clicked() {
                        chosen = Some((true, d.id.clone()));
                    }
                }
            }
            if !list.outputs.is_empty() {
                if !list.inputs.is_empty() {
                    m.separator();
                }
                m.label_muted(tr("Saída de áudio"));
                if m.item(ds::menu::Item::new(tr("Padrão do sistema")).checked(speaker.is_empty())).clicked() {
                    chosen = Some((false, String::new()));
                }
                for (i, d) in list.outputs.iter().enumerate() {
                    let label = if d.label.trim().is_empty() { trf("Saída {n}", &[("n", &(i + 1).to_string())]) } else { d.label.clone() };
                    if m.item(ds::menu::Item::new(label).checked(speaker == d.id)).clicked() {
                        chosen = Some((false, d.id.clone()));
                    }
                }
            }
            if list.inputs.is_empty() && list.outputs.is_empty() {
                m.label_muted(tr("Nenhum dispositivo de áudio."));
            }
            if let Some(on) = transcript {
                m.separator();
                let t = m.item(ds::menu::Item::new(tr("Transcrição ao vivo nesta sala")).checked(on));
                self.hits.insert("call_transcript".into(), t.rect);
                if t.clicked() {
                    flip = Some(!on);
                }
            }
        });
        if let Some(on) = flip {
            if let Some(h) = &self.calls.hub {
                h.room_command(serde_json::json!({"t": "call.transcript", "on": on}));
            }
        }
        if shown.is_some() {
            r.ctx.request_repaint_after(Duration::from_millis(100));
        }
        if let Some((is_mic, id)) = chosen {
            if is_mic { self.calls.prefs.mic = id } else { self.calls.prefs.speaker = id }
            if self.calls.demo.is_none() {
                self.calls.prefs.store();
            }
            if let Some(h) = &self.calls.hub {
                h.use_devices(&self.calls.prefs.mic, &self.calls.prefs.speaker);
            }
        }
    }

    /// The share button's click: stops my share; or shares at once where the system picks (macOS); else opens the list
    /// of screens and windows above it (read on a thread of its own: listing windows can take a moment).
    fn call_share_click(&mut self, r: &egui::Response, sharing: bool) {
        let Some(h) = self.calls.hub.clone() else { return };
        if sharing || cfg!(target_os = "macos") {
            if r.clicked() {
                if sharing { h.stop_share() } else { h.share(hub::Share::Picker) }
            }
            return;
        }
        if r.clicked() && self.calls.reading.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(call::share_sources());
            });
            (self.calls.reading, self.calls.sources) = (Some(rx), None);
        }
        if let Some(list) = self.calls.reading.as_ref().and_then(|rx| rx.try_recv().ok()) {
            (self.calls.reading, self.calls.sources) = (None, Some(list));
        }
        if self.calls.reading.is_some() {
            r.ctx.request_repaint_after(Duration::from_millis(100));
        }
        let sources = self.calls.sources.clone();
        let mut chosen = None;
        let _ = ds::menu::Dropdown::new(r).side(crate::ds::tooltip::Side::Top, 8.0).min_width(240.0).show(|m| match &sources {
            None => m.label_muted(tr("Carregando…")),
            Some(list) if list.is_empty() => m.label_muted(tr("Nada para compartilhar.")),
            Some(list) => {
                let mut n = 0;
                for s in list {
                    let label = match &s.share {
                        hub::Share::Screen(_) => {
                            n += 1;
                            if s.title.trim().is_empty() { trf("Tela {n}", &[("n", &n.to_string())]) } else { s.title.clone() }
                        }
                        hub::Share::Picker => tr("Escolher o que compartilhar…").to_string(),
                        _ => s.title.clone(),
                    };
                    if m.item(ds::menu::Item::new(label)).clicked() {
                        chosen = Some(s.share.clone());
                    }
                }
            }
        });
        if let Some(s) = chosen {
            h.share(s);
        }
    }

    /// Why the last call ended (session.ts's errors), with the way to fix a refused microphone, and ×.
    fn call_error(&mut self, ui: &mut egui::Ui, rect: Rect, e: CallError, p: &Palette) {
        let text = match e {
            CallError::Mic => tr("Não consegui usar o microfone."),
            CallError::Failed => tr("A call falhou."),
            CallError::Dropped => tr("Você saiu da call (a conexão caiu ou você entrou em outro lugar)."),
        };
        // where to allow the microphone (the system's privacy settings), as the web points at the browser's
        let link = match e {
            CallError::Mic if cfg!(target_os = "macos") => Some((tr("Libere o acesso em Ajustes do Sistema"), "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")),
            CallError::Mic if cfg!(windows) => Some((tr("Libere o acesso nas Configurações do Windows"), "ms-settings:privacy-microphone")),
            _ => None,
        };
        if self.call_card(ui, rect.shrink(10.0), "call_error", text, ds::body(ds::weight::MEDIUM), 2, link, p) {
            if let Some(h) = &self.calls.hub {
                h.dismiss();
            }
            if let Some(d) = self.calls.demo.as_mut() {
                d.error = None;
            }
        }
    }

    /// A notice of the call in `inner`: its text (at most `rows` lines), × at the top right, and where to fix it at the
    /// bottom (a link, opened in the browser or the system's settings). True when × was clicked.
    #[allow(clippy::too_many_arguments)]
    fn call_card(&mut self, ui: &mut egui::Ui, inner: Rect, id: &str, text: &str, font: egui::FontId, rows: usize, link: Option<(&str, &str)>, p: &Palette) -> bool {
        let close = Rect::from_center_size(pos2(inner.right() - 10.0, inner.top() + 10.0), Vec2::splat(22.0));
        let mut job = egui::text::LayoutJob::simple(text.to_string(), font, p.foreground, inner.width() - 28.0);
        job.wrap.max_rows = rows;
        let g = ui.painter().layout_job(job);
        ui.painter().galley(inner.min, g, p.foreground);
        let c = ui.interact(close, egui::Id::new(format!("{id}_close")), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tr("Fechar"));
        if c.hovered() {
            ui.painter().rect_filled(close, radius::MD, p.sidebar_accent);
        }
        icons::paint(ui.painter(), close, Icon::X, 14.0, p.muted_fg);
        self.hits.insert(format!("{id}_close"), close);
        if let Some((label, url)) = link {
            let g = ui.painter().layout_no_wrap(label.to_string(), ds::meta(), p.link);
            let r = Rect::from_min_size(pos2(inner.left(), inner.bottom() - g.size().y), g.size());
            let l = ui.interact(r, egui::Id::new(format!("{id}_link")), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if l.hovered() {
                ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, p.link));
            }
            ui.painter().galley(r.min, g, p.link);
            self.hits.insert(format!("{id}_link"), r);
            if l.clicked() {
                let _ = crate::open_url(url);
            }
        }
        c.clicked()
    }
}

/// The demo's shared screen (DECO_CALL_DEMO=screen): a slide, a dark title bar over grey lines and a lime block.
fn demo_screen() -> hub::Frame {
    let (w, h) = (1280usize, 720usize);
    let mut rgba = vec![255u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let line = (220..560).contains(&y) && (y - 220) % 60 < 24 && (96..96 + 760 - (y - 220) / 60 * 90).contains(&x);
            let c: [u8; 3] = if y < 72 {
                [24, 24, 27]
            } else if (130..170).contains(&y) && (96..820).contains(&x) {
                [39, 39, 42]
            } else if line {
                [212, 212, 216]
            } else if (220..560).contains(&y) && (900..1180).contains(&x) {
                [208, 240, 100]
            } else {
                [250, 250, 250]
            };
            let i = (y * w + x) * 4;
            rgba[i..i + 3].copy_from_slice(&c);
        }
    }
    hub::Frame { mid: "demo".into(), size: [w, h], rgba }
}

// ---- a DM's call ringing you (web/features/call: ring.ts, IncomingCall.svelte; chat/CallLine.svelte's ringing block) ----

impl App {
    /// `/realtime`'s `ring` (call/mod.rs `ring_notice`): a new ring chimes at once and banners while the window isn't
    /// focused (notify.rs).
    pub(crate) fn ring_event(&mut self, notice: &serde_json::Value, here: &crate::notify::Here) {
        let was = self.calls.ring.clone();
        call::ring_notice(&mut self.calls.ring, notice, crate::live_ui::now_ms());
        if let Some(r) = self.calls.ring.clone().filter(|r| was.as_ref() != Some(r)) {
            self.calls.rang = None;
            self.notify.ring(&r.book, &r.name, here);
        }
    }

    /// Each frame (also while the window is hidden): a ring ends at its time (a lost stop notice); while it rings,
    /// the chime again every RING_REPEAT (the Sound switch's: notify.rs).
    pub(crate) fn ring_frame(&mut self, ctx: &egui::Context) {
        let Some(until) = self.calls.ring.as_ref().map(|r| r.until) else { return };
        let left = until - crate::live_ui::now_ms();
        if left <= 0 {
            self.calls.ring = None;
            ctx.request_repaint(); // the card goes
            return;
        }
        if self.calls.rang.is_none_or(|t| t.elapsed() >= call::RING_REPEAT) {
            self.calls.rang = Some(Instant::now());
            self.notify.ring_chime();
        }
        let next = call::RING_REPEAT.saturating_sub(self.calls.rang.map_or(Duration::ZERO, |t| t.elapsed()));
        ctx.request_repaint_after(next.min(Duration::from_millis(left as u64)));
    }

    /// IncomingCall.svelte: the ring's card in the window's top-right corner, over everything, wherever you are (Home
    /// too); not while that DM is open (its chat shows the ring: `ring_row`).
    pub(crate) fn ring_card(&mut self, ctx: &egui::Context, p: &Palette) {
        let open = |book: &str| self.room_in_view() && self.room_id.as_deref() == Some(book);
        let Some(ring) = self.calls.ring.clone().filter(|r| !open(&r.book)) else { return };
        let screen = ctx.content_rect();
        let w = (screen.width() - 32.0).min(320.0);
        egui::Area::new(egui::Id::new("ring_card")).order(egui::Order::Foreground).fixed_pos(pos2(screen.right() - 16.0 - w, screen.top() + 16.0)).show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(w, 64.0), Sense::hover());
            ds::elevation::paint_outer(ui.painter(), rect, radius::XL, &ds::elevation::SHADOW_LG);
            self.hits.insert("ring_card".into(), rect);
            // bg-foreground text-background, the line under the name at /70
            self.ring_block(ui, rect, &ring, tr("Ligando…"), p.foreground, p.background, p.background.gamma_multiply(0.7));
        });
    }

    /// CallLine.svelte: a DM's call line while that call rings you (and has people in it: an old line of a call that
    /// never ended doesn't ring) is the ringing block (mx-3 mt-3, bg-muted), drawn in its place; true when it was.
    pub(crate) fn ring_row(&mut self, ui: &mut egui::Ui, room: &str, author: &str, row_w: f32, p: &Palette) -> bool {
        let on = self.calls.rooms.get(room).is_some_and(|c| !people(c).is_empty());
        let Some(ring) = self.calls.ring.clone().filter(|r| on && r.book == room && r.from.eq_ignore_ascii_case(author)) else { return false };
        ui.add_space(12.0);
        let (rect, _) = ui.allocate_exact_size(vec2(row_w, 64.0), Sense::hover());
        self.ring_block(ui, rect.shrink2(vec2(12.0, 0.0)), &ring, tr("Ligando para você…"), p.muted, p.foreground, p.muted_fg);
        true
    }

    /// The ring in `rect` (64 pt tall): the caller's face, name and `sub`, then Recusar (red) and Atender (green), round
    /// 40 pt buttons. `bg`, `ink`, `dim`: the card's inverted colours or the chat row's muted ones.
    #[allow(clippy::too_many_arguments)]
    fn ring_block(&mut self, ui: &mut egui::Ui, rect: Rect, ring: &call::Ring, sub: &str, bg: Color32, ink: Color32, dim: Color32) {
        ui.painter().rect_filled(rect, radius::XL, bg);
        let face = Rect::from_center_size(pos2(rect.left() + 14.0 + 16.0, rect.center().y), Vec2::splat(32.0));
        crate::avatar::paint(ui.ctx(), ui.painter(), face, &ring.from);
        let answer = Rect::from_center_size(pos2(rect.right() - 12.0 - 20.0, rect.center().y), Vec2::splat(40.0));
        let decline = answer.translate(vec2(-52.0, 0.0));
        let tx = face.right() + 12.0;
        let line = |text: &str, font: egui::FontId, color: Color32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
            job.wrap = egui::text::TextWrapping::truncate_at_width((decline.left() - 12.0 - tx).max(20.0));
            ui.painter().layout_job(job)
        };
        let (name, sub) = (line(&ring.name, ds::body(ds::weight::MEDIUM), ink), line(sub, ds::meta(), dim));
        let top = rect.center().y - (name.size().y + sub.size().y) / 2.0;
        let below = top + name.size().y;
        ui.painter().galley(pos2(tx, top), name, ink);
        ui.painter().galley(pos2(tx, below), sub, dim);
        let (cx, dark) = (ds::colors(ui.ctx()), ds::is_dark(ui.ctx()));
        for (r, variant, icon, label, key, answers) in [
            (decline, ds::button::Variant::Destructive, Icon::HangUp, tr("Recusar"), "ring_decline", false),
            (answer, ds::button::Variant::Success, Icon::CallPhone, tr("Atender"), "ring_answer", true),
        ] {
            let resp = ui.interact(r, ui.make_persistent_id(key), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(label);
            let look = ds::button::look(variant, resp.hovered(), false, cx, dark);
            ui.painter().circle_filled(r.center(), 20.0, look.fill);
            icons::paint(ui.painter(), r, icon, 18.0, look.fg);
            self.hits.insert(key.into(), r);
            if resp.clicked() {
                if answers { self.ring_answer() } else { self.ring_decline() }
            }
        }
    }

    /// Atender: the ring stops here, the app joins that DM's call (wherever you are) and opens the DM. Built without
    /// the engine, the call opens in the browser (where it still rings, until answered there).
    fn ring_answer(&mut self) {
        let Some(r) = self.calls.ring.take().filter(|_| self.calls.demo.is_none()) else { return };
        self.join_call(&r.book, &r.name, "main", true);
        self.open_at(&r.book, "main");
    }

    /// Recusar: the ring stops here and the server is told (src/calls.ts decline: the ring stops on every device of
    /// yours; the caller stays in the call until they hang up). A failure is only logged, as the web ignores it.
    fn ring_decline(&mut self) {
        let Some(r) = self.calls.ring.take().filter(|_| self.calls.demo.is_none()) else { return };
        let _ = std::thread::spawn(move || {
            if let Err(e) = crate::person::saved(crate::mention::origin(), |pe| call::api::Http { person: pe.clone() }.decline(&r.book)) {
                eprintln!("call decline: {e:#}");
            }
        });
    }
}

/// `DECO_PROBE=write_call_audio` (bench/call.ts): this app joins the room's call from its sidebar row while the web is
/// in it with a file for a microphone; the voice that comes must have bytes and a level, then the microphone is muted
/// and the room must say so (`call.get`), then Sair and the room must no longer list this person. The web side checks
/// that this app's voice (DECO_CALL_AUDIO) reaches it.
#[derive(Default)]
pub struct CallProbe {
    step: u8,
    since: Option<std::time::Instant>,
    asked: Option<std::sync::mpsc::Receiver<Result<serde_json::Value, String>>>,
    /// When `call.get` was last asked (once a second at most).
    last_ask: Option<std::time::Instant>,
    notes: Vec<String>,
}

impl App {
    /// The verdict once there is one (None: not yet).
    pub(crate) fn call_probe(&mut self) -> Option<(bool, String)> {
        if !call::NATIVE {
            return Some((false, "built without the calls feature (cargo --features calls)".into()));
        }
        let Some(h) = self.calls.hub.clone() else { return (self.frames_loaded > 1500).then(|| (false, "no call engine (no person session?)".into())) };
        let now = std::time::Instant::now();
        let pr = &mut self.calls.probe;
        let since = *pr.since.get_or_insert(now);
        let waited = now - since;
        let v = h.view();
        let room = v.room.clone();
        let me = self.me.clone();
        let fail = |pr: &mut CallProbe, why: String| Some((false, format!("TIMEOUT: {why}; {}", pr.notes.join("; "))));
        let next = |pr: &mut CallProbe, note: String| {
            pr.notes.push(note);
            pr.step += 1;
            pr.since = Some(std::time::Instant::now());
        };
        // what call.get answered: (asked, my peer in it)
        let answer = |pr: &mut CallProbe| -> Option<Result<Option<CallPeer>, String>> {
            let rx = pr.asked.as_ref()?;
            let got = rx.try_recv().ok()?;
            pr.asked = None;
            Some(got.map(|v| call::parse_event(&v).and_then(|c| c.peers.into_iter().find(|p| p.email == me))))
        };
        if pr.step >= 1 && waited.as_secs() > 60 {
            return fail(pr, format!("step {} took over a minute", pr.step));
        }
        match pr.step {
            // joined: the room let this app in and the mic went out
            0 if v.phase == Phase::In => next(pr, format!("in the call of {room} after {} ms", waited.as_millis())),
            0 if v.error.is_some() => return Some((false, format!("the call ended: {:?}; {}", v.error, pr.notes.join("; ")))),
            0 if waited.as_secs() > 60 => return fail(pr, format!("never in the call (phase {:?})", v.phase)),
            // the web's voice: bytes and a level
            1 => {
                let s = h.stats();
                if let Some(i) = s.inbound.iter().find(|i| i.bytes > 2000 && i.level > 0.01) {
                    let note = format!("heard {} ({} B, {} packets, level {:.3})", i.email, i.bytes, i.packets, i.level);
                    h.toggle_mute();
                    next(pr, note);
                } else if waited.as_secs() > 45 {
                    return fail(pr, format!("no audio came: {:?}", s.inbound));
                }
            }
            // muted: the room says so (asked once a second, from 1.5 s after the click)
            2 | 4 if pr.asked.is_none() => {
                if waited.as_millis() > 1500 && pr.last_ask.is_none_or(|t| t.elapsed().as_millis() > 1000) {
                    pr.last_ask = Some(now);
                    pr.asked = Some(h.call_get(&room));
                }
            }
            2 => match answer(pr) {
                Some(Ok(Some(peer))) if peer.muted() => {
                    h.leave();
                    next(pr, "call.get: muted".into());
                }
                Some(Ok(peer)) if waited.as_secs() > 20 => return fail(pr, format!("call.get never said muted: {peer:?}")),
                Some(Err(e)) if waited.as_secs() > 20 => return fail(pr, format!("call.get: {e}")),
                _ => {}
            },
            // left: the room no longer lists this person
            3 => next(pr, "left".into()),
            4 => match answer(pr) {
                Some(Ok(None)) => {
                    pr.notes.push("call.get: not in the call".into());
                    return Some((true, pr.notes.join("; ")));
                }
                Some(Ok(Some(_))) if waited.as_secs() > 20 => return fail(pr, "call.get still lists this person after Sair".into()),
                Some(Err(e)) if waited.as_secs() > 20 => return fail(pr, format!("call.get: {e}")),
                _ => {}
            },
            _ => {}
        }
        None
    }
}
