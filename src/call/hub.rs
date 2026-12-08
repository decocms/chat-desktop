//! The app's call: one at a time, it belongs to the app and not to the room on screen (web/features/call/hub.ts: it
//! goes on while you read another room, and ends only on Sair or when the app quits), and its state machine, a port of
//! session.ts's `join`, `push`, `sync`, `setPeers`, `leave`, `toggleMute`, `watch`, `share`, `stopShare` and
//! `reportUsage`: audio, the others' screens (one received at a time, decoded by the engine straight into a one-frame
//! slot the UI reads) and my own screen (pushed as `screen`, 2.5 Mbps keeping its resolution, stopped when nobody else
//! is in the call or when it did not change for 10 minutes).
//!
//! Threads: the UI talks to a `Handle` (never blocks); the call's own thread (`Machine`) runs the negotiation one step
//! after the other (the SFU takes one change to a session at a time: the web's `enqueue`), blocking on HTTP and on the
//! media engine; libwebrtc's callbacks only send a message to that thread (never a tokio task from a callback); the
//! call's commands and the hang-up go out on a sender thread of their own, in order (the web's HTTP call channel), so a
//! slow command never holds up a negotiation.
//!
//! Each teardown (a hang-up, a drop, a failure) starts a new epoch (session.ts `epoch`): a step that was on its way
//! when the call ended belongs to the old one, and what it does or fails afterwards is no error of the call; a session
//! the room let in after the hang-up leaves at once.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use super::api::{Api, Tracks};
use super::{CallError, CallPeer, CallView, Phase, RoomCall, Screen, ShareNotice, Wanted, is_recorder, plan_tracks, with_dtx};

/// How the connection to the SFU is doing (libwebrtc's PeerConnectionState, folded).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Up,
    /// Disconnected: libwebrtc tries again by itself ("Reconectando…").
    Down,
    /// Failed: it gave up.
    Failed,
}

/// What the media engine tells the call's thread (from libwebrtc's own threads).
#[derive(Clone, Debug, PartialEq)]
pub enum Ev {
    /// A remote track arrived on this transceiver mid (its voice plays on the default output).
    Track(String),
    Link(Link),
    /// My shared screen can no longer be captured (the window closed, the system stopped it).
    ShareEnded,
}

/// A decoded picture of the screen received now, RGBA. Only the newest is kept: one the UI did not take yet is
/// replaced (frames are dropped, never queued).
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// The transceiver it came on (the view's `screen`: a frame of a screen no longer watched is not drawn).
    pub mid: String,
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}

/// Where the engine puts each decoded frame (from its own thread).
pub type FrameSink = Arc<dyn Fn(Frame) + Send + Sync>;

/// What to share: a screen or a window by the capturer's id, the system's own picker (macOS's ScreenCaptureKit, a
/// Wayland portal), or a moving test picture (scripted runs never capture a real screen).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Share {
    Screen(u64),
    Window(u64),
    Picker,
    Synthetic,
}

/// A choice of the share picker; `title` is empty for a screen without a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareSource {
    pub share: Share,
    pub title: String,
}

/// The screen could not be captured (why, for the log).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareRefused(pub String);

/// The microphone could not be opened: the permission is denied (or not given), or there is no input device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MicDenied(pub String);

/// What the engine measured: every received audio stream (`inbound-rtp`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    /// Bytes received over all inbound streams, audio and video (the month's budget: `call.usage`).
    pub received: u64,
    pub inbound: Vec<Inbound>,
    /// Bytes my shared screen sent (its own track only: the idle check).
    pub screen_sent: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inbound {
    pub mid: String,
    /// Whose voice (the room's peer list, by the pull that gave this mid).
    pub email: String,
    pub bytes: u64,
    pub packets: u64,
    /// The level the receiver hears now, 0 to 1 (RTCInboundRtpStreamStats.audioLevel).
    pub level: f64,
}

/// The media side of one call (media.rs: libwebrtc). Every method blocks until done; none is called from a callback.
pub trait Media: Send {
    /// Takes the microphone (or, in a scripted run, the file or the silence that stands in for it).
    fn open_mic(&mut self) -> std::result::Result<(), MicDenied>;
    /// The PeerConnection to the SFU (STUN only, as the web's); `on` gets its events, from any thread.
    fn connect(&mut self, on: Box<dyn Fn(Ev) + Send + Sync>) -> Result<()>;
    /// The microphone as a sendonly transceiver (enabled = !muted), and the offer for it set as local description:
    /// its mid and the offer's SDP.
    fn push_mic(&mut self, muted: bool) -> Result<(String, String)>;
    /// A remote description ("offer" or "answer").
    fn remote(&mut self, kind: &str, sdp: &str) -> Result<()>;
    /// An answer to the remote offer, set as local description: its SDP.
    fn answer(&mut self) -> Result<String>;
    /// The mic's ceiling after its negotiation (session.ts MIC_MAX_BPS, 32 kbps).
    fn limit_mic(&mut self, max_bps: u64);
    /// Off = the track disabled: silence, which Opus DTX doesn't send; the sender keeps its track (the SFU refuses to
    /// give the others a track that never sent anything).
    fn mute(&mut self, muted: bool);
    fn stats(&mut self) -> Stats;
    /// Decode the video received on this mid (a pulled screen), each frame to `sink`; a screen decoded before stops.
    fn watch(&mut self, mid: &str, sink: FrameSink) -> Result<()>;
    /// Stop decoding the screen.
    fn unwatch(&mut self);
    /// Starts capturing what to share, and waits for its first frame (the system's picker: until the person chose).
    fn open_screen(&mut self, what: &Share) -> std::result::Result<(), ShareRefused>;
    /// The screen as a sendonly video transceiver and the offer for it set as local description: its mid and SDP.
    fn push_screen(&mut self) -> Result<(String, String)>;
    /// Takes back the local offer the SFU did not answer (the web's `rollback`).
    fn rollback(&mut self) -> Result<()>;
    /// The screen's ceiling after its negotiation (session.ts SCREEN_MAX_BPS, 30 fps, resolution kept).
    fn limit_screen(&mut self, max_bps: u64);
    /// Stops the capture and the screen's sender.
    fn stop_screen(&mut self);
    /// Closes the connection and lets the microphone go.
    fn close(&mut self);
}

pub type NewMedia = Box<dyn FnMut() -> Box<dyn Media> + Send>;

/// session.ts's timings.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// `call.beat` and `call.usage` (USAGE_MS): the room drops a session silent for 150 s.
    pub usage: Duration,
    /// A track the SFU did not give is asked for again after this long (PULL_RETRY_MS).
    pub retry: Duration,
    /// How often the engine's stats are read for the UI and the probe.
    pub stats: Duration,
    /// My shared screen stops after this many `usage` reports in a row with less than SCREEN_IDLE_BYTES sent
    /// (SCREEN_IDLE_REPORTS: 10 minutes).
    pub idle: u32,
}

impl Default for Timing {
    fn default() -> Self {
        Self { usage: Duration::from_secs(30), retry: Duration::from_secs(3), stats: Duration::from_secs(1), idle: 20 }
    }
}

/// The voice's ceiling (session.ts MIC_MAX_BPS).
pub const MIC_MAX_BPS: u64 = 32_000;
/// A shared screen's ceiling (session.ts SCREEN_MAX_BPS).
pub const SCREEN_MAX_BPS: u64 = 2_500_000;
/// A shared screen that sends less than this in a report did not change (session.ts SCREEN_IDLE_BYTES).
pub const SCREEN_IDLE_BYTES: u64 = 50_000;

enum Cmd {
    Join { room: String, title: String, thread: String, record: bool, at: u64 },
    Leave,
    Mute { muted: bool, at: u64 },
    /// The screen to receive changed (the view's `watching`).
    Watch { at: u64 },
    Share { what: Share, at: u64 },
    StopShare { at: u64 },
    Peers { room: String, call: RoomCall },
    Me(String),
    /// The app quits: hang up, and say when the sender has sent it.
    Quit(Sender<()>),
}

enum Msg {
    Cmd(Cmd),
    /// An engine event of the connection made in epoch `.0`.
    Ev(u64, Ev),
}

/// What the sender thread sends, in order.
enum Job {
    Command(String, Value),
    /// Hang up this session: the route, else (it failed) the room command `call.leave` (session.ts leaveServer).
    Leave(String, String),
    Flush(Sender<()>),
    /// `call.get` of a room, answered on the channel (the probe's check of what the room says).
    Get(String, Sender<std::result::Result<Value, String>>),
}

struct Shared {
    view: Mutex<CallView>,
    epoch: AtomicU64,
    stats: Mutex<Stats>,
    /// The newest decoded frame of the screen received (the engine writes it, the UI takes it).
    frame: Mutex<Option<Frame>>,
    repaint: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn view(&self) -> MutexGuard<'_, CallView> {
        self.view.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The UI's side of the app's call. Cheap to clone; never blocks.
#[derive(Clone)]
pub struct Handle {
    tx: Sender<Msg>,
    jobs: Sender<Job>,
    shared: Arc<Shared>,
}

impl Handle {
    pub fn view(&self) -> CallView {
        self.shared.view().clone()
    }

    pub fn stats(&self) -> Stats {
        self.shared.stats.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The newest frame of the screen received, once (None: none came since the last one taken).
    pub fn frame(&self) -> Option<Frame> {
        self.shared.frame.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// Whose screen to receive (session.ts `watch`): Some("") the first that shares, Some(email) that person's, None
    /// no picture (the screen pane is not on show: the web's hidden tab). Only that one screen comes.
    pub fn watch(&self, who: Option<&str>) {
        let mut v = self.shared.view();
        if !v.active() || v.watching.as_deref() == who {
            return;
        }
        v.watching = who.map(String::from);
        let at = self.shared.epoch.load(Ordering::SeqCst);
        drop(v);
        (self.shared.repaint)();
        let _ = self.tx.send(Msg::Cmd(Cmd::Watch { at }));
    }

    /// Join this room's call (a click: Iniciar chamada, Entrar na call). In another room's call, that one is hung up
    /// first (one call at a time). Already in this one, or joining it: nothing.
    pub fn join(&self, room: &str, title: &str, thread: &str, record: bool) {
        let mut v = self.shared.view();
        if v.active() && v.room == room {
            return;
        }
        if v.active() {
            drop(v);
            self.leave();
            v = self.shared.view();
        }
        let at = self.shared.epoch.load(Ordering::SeqCst);
        *v = CallView { phase: Phase::Joining, room: room.into(), title: title.into(), ..Default::default() };
        drop(v);
        (self.shared.repaint)();
        let _ = self.tx.send(Msg::Cmd(Cmd::Join { room: room.into(), title: title.into(), thread: thread.into(), record, at }));
    }

    /// Sair: the call ends here at once (a new epoch); the call's thread hangs up on the server.
    pub fn leave(&self) {
        let mut v = self.shared.view();
        if !v.active() {
            return;
        }
        self.shared.epoch.fetch_add(1, Ordering::SeqCst);
        *v = CallView { room: v.room.clone(), title: v.title.clone(), ..Default::default() };
        drop(v);
        (self.shared.repaint)();
        let _ = self.tx.send(Msg::Cmd(Cmd::Leave));
    }

    pub fn toggle_mute(&self) {
        let mut v = self.shared.view();
        if !v.active() {
            return;
        }
        v.muted = !v.muted;
        let (muted, at) = (v.muted, self.shared.epoch.load(Ordering::SeqCst));
        drop(v);
        (self.shared.repaint)();
        let _ = self.tx.send(Msg::Cmd(Cmd::Mute { muted, at }));
    }

    /// The room's word on who is in its call (any room: only the call's own counts).
    pub fn peers(&self, room: &str, call: RoomCall) {
        let _ = self.tx.send(Msg::Cmd(Cmd::Peers { room: room.into(), call }));
    }

    /// Who I am (the others' count leaves me out).
    pub fn me(&self, email: &str) {
        let _ = self.tx.send(Msg::Cmd(Cmd::Me(email.into())));
    }

    /// Share my screen (session.ts `share`): in the call and not sharing yet.
    pub fn share(&self, what: Share) {
        let v = self.shared.view();
        if v.phase != Phase::In || v.sharing {
            return;
        }
        let at = self.shared.epoch.load(Ordering::SeqCst);
        drop(v);
        let _ = self.tx.send(Msg::Cmd(Cmd::Share { what, at }));
    }

    pub fn stop_share(&self) {
        if self.shared.view().sharing {
            let at = self.shared.epoch.load(Ordering::SeqCst);
            let _ = self.tx.send(Msg::Cmd(Cmd::StopShare { at }));
        }
    }

    /// The share's notice closed.
    pub fn dismiss_notice(&self) {
        let mut v = self.shared.view();
        if v.notice.take().is_some() {
            drop(v);
            (self.shared.repaint)();
        }
    }

    /// The error's notice closed.
    pub fn dismiss(&self) {
        let mut v = self.shared.view();
        if v.error.take().is_some() {
            drop(v);
            (self.shared.repaint)();
        }
    }

    /// The room's call as the room says it now (`call.get`), on the sender thread: the answer comes on the channel.
    pub fn call_get(&self, room: &str) -> Receiver<std::result::Result<Value, String>> {
        let (tx, rx) = channel();
        let _ = self.jobs.send(Job::Get(room.into(), tx));
        rx
    }

    /// The app quits: hang up and wait (at most `wait`) until the server was told. True when it was.
    pub fn quit(&self, wait: Duration) -> bool {
        if !self.view().active() {
            return true;
        }
        self.leave();
        let (ack, done) = channel();
        let _ = self.tx.send(Msg::Cmd(Cmd::Quit(ack)));
        done.recv_timeout(wait).is_ok()
    }
}

/// Starts the call's thread (idle until a join): `api` for the server, `media` makes each call's engine, `repaint`
/// wakes the UI when the view changes.
pub fn spawn<A: Api>(api: A, media: NewMedia, timing: Timing, repaint: impl Fn() + Send + Sync + 'static) -> Handle {
    let shared = Arc::new(Shared { view: Mutex::new(CallView::default()), epoch: AtomicU64::new(0), stats: Mutex::new(Stats::default()), frame: Mutex::new(None), repaint: Box::new(repaint) });
    let (tx, rx) = channel();
    let (jobs, job_rx) = channel();
    let handle_jobs = jobs.clone();
    let sender_api = api.clone();
    std::thread::Builder::new().name("call-sender".into()).spawn(move || send_jobs(sender_api, job_rx)).expect("call sender thread");
    let mut m = Machine { api, new_media: media, media: None, timing, tx: tx.clone(), jobs, shared: shared.clone(), room: String::new(), title: String::new(), session: String::new(), me: String::new(), peers: vec![], all: vec![], pulled: vec![], owners: HashMap::new(), shown: None, share_mid: String::new(), screen_sent: 0, idle_reports: 0, retry_at: None, usage_at: None, stats_at: None, reported: 0 };
    std::thread::Builder::new().name("call".into()).spawn(move || m.run(rx)).expect("call thread");
    Handle { tx, jobs: handle_jobs, shared }
}

fn send_jobs<A: Api>(mut api: A, rx: Receiver<Job>) {
    for job in rx {
        match job {
            Job::Command(room, cmd) => {
                let t = cmd["t"].as_str().unwrap_or("").to_string();
                if let Err(e) = api.command(&room, cmd) {
                    eprintln!("call: {t}: {e:#}"); // best effort, as the web's channel: the next beat says it again
                }
            }
            Job::Leave(room, session) => {
                if api.leave(&room, &session).is_err() {
                    // the route failed: the room's command takes this person out (session.ts leaveServer)
                    if let Err(e) = api.command(&room, json!({"t": "call.leave"})) {
                        eprintln!("call: leave: {e:#}");
                    }
                }
            }
            Job::Flush(ack) => {
                let _ = ack.send(());
            }
            Job::Get(room, answer) => {
                let _ = answer.send(api.get(&room).map_err(|e| format!("{e:#}")));
            }
        }
    }
}

struct Machine<A: Api> {
    api: A,
    new_media: NewMedia,
    media: Option<Box<dyn Media>>,
    timing: Timing,
    tx: Sender<Msg>,
    jobs: Sender<Job>,
    shared: Arc<Shared>,
    /// The call's room and where it is (the panel's line).
    room: String,
    title: String,
    /// My SFU session in it ("" while joining, before the room answers).
    session: String,
    me: String,
    /// The room's call without the recorder (nobody pulls its tracks), and every session in it (the recorder's too:
    /// a session missing from it while in the call = dropped).
    peers: Vec<CallPeer>,
    all: Vec<String>,
    /// What is received now: key (`session/name`) → transceiver mid, in the order pulled; mid → (email, key).
    pulled: Vec<(String, String)>,
    owners: HashMap<String, (String, String)>,
    /// The mid of the screen the engine decodes now.
    shown: Option<String>,
    /// My shared screen's mid ("" = not sharing), what it had sent at the last report, and how many reports in a row
    /// it sent almost nothing.
    share_mid: String,
    screen_sent: u64,
    idle_reports: u32,
    retry_at: Option<Instant>,
    usage_at: Option<Instant>,
    stats_at: Option<Instant>,
    /// The bytes received at the last `call.usage`.
    reported: u64,
}

impl<A: Api> Machine<A> {
    fn epoch(&self) -> u64 {
        self.shared.epoch.load(Ordering::SeqCst)
    }

    fn live(&self, at: u64) -> bool {
        self.epoch() == at
    }

    /// Changes the view only while epoch `at` is the call's (checked under the view's lock: a hang-up in between wins).
    fn patch(&self, at: u64, f: impl FnOnce(&mut CallView)) -> bool {
        let mut v = self.shared.view();
        if self.epoch() != at {
            return false;
        }
        f(&mut v);
        drop(v);
        (self.shared.repaint)();
        true
    }

    fn command(&self, cmd: Value) {
        let _ = self.jobs.send(Job::Command(self.room.clone(), cmd));
    }

    /// session.ts leaveServer: this session leaves the room's call (a newer one of mine stays).
    fn leave_server(&self, session: &str) {
        if !session.is_empty() {
            let _ = self.jobs.send(Job::Leave(self.room.clone(), session.to_string()));
        }
    }

    fn run(&mut self, rx: Receiver<Msg>) {
        loop {
            let now = Instant::now();
            let next = [self.retry_at, self.usage_at, self.stats_at].into_iter().flatten().min();
            let msg = match next {
                Some(at) if at <= now => None,
                Some(at) => match rx.recv_timeout(at - now) {
                    Ok(m) => Some(m),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match rx.recv() {
                    Ok(m) => Some(m),
                    Err(_) => return,
                },
            };
            match msg {
                Some(Msg::Cmd(c)) => self.cmd(c),
                Some(Msg::Ev(at, e)) if self.live(at) && self.media.is_some() => self.event(at, e),
                Some(Msg::Ev(..)) => {}
                None => self.timers(),
            }
        }
    }

    fn cmd(&mut self, c: Cmd) {
        match c {
            Cmd::Join { room, title, thread, record, at } if self.live(at) => {
                // one call at a time: whatever was left of another is gone
                self.close_media();
                if room != self.room {
                    (self.peers, self.all) = (vec![], vec![]);
                }
                self.room = room;
                self.title = title;
                let others = self.others();
                self.patch(at, |v| v.others = others);
                if let Err(e) = self.join(&thread, record, at) {
                    eprintln!("call: {e:#}");
                    self.fail(at, CallError::Failed);
                }
            }
            Cmd::Join { .. } => {}
            Cmd::Leave => {
                // the UI ended it already (new epoch, idle view): the server, the media
                let s = std::mem::take(&mut self.session);
                self.leave_server(&s);
                self.close_media();
            }
            Cmd::Mute { muted, at } if self.live(at) => {
                if self.shared.view().phase == Phase::In {
                    if let Some(m) = self.media.as_mut() {
                        m.mute(muted);
                    }
                    self.command(json!({"t": "call.mute", "muted": muted}));
                }
            }
            Cmd::Mute { .. } => {}
            Cmd::Watch { at } if self.live(at) && self.shared.view().phase == Phase::In => {
                if let Err(e) = self.sync(at) {
                    self.sync_failed(at, e);
                }
            }
            Cmd::Watch { .. } => {}
            Cmd::Share { what, at } if self.live(at) => self.share(at, what),
            Cmd::StopShare { at } if self.live(at) => self.stop_share(at, None),
            Cmd::Share { .. } | Cmd::StopShare { .. } => {}
            Cmd::Peers { room, call } => {
                if room != self.room || room.is_empty() {
                    return;
                }
                self.all = call.peers.iter().map(|p| p.session.clone()).collect();
                self.peers = call.peers.into_iter().filter(|p| !is_recorder(&p.email)).collect();
                let (others, people, sharers) = (self.others(), self.people(), self.sharers());
                let at = self.epoch();
                self.patch(at, |v| {
                    if v.room == room {
                        v.others = others;
                        v.people = people;
                        v.sharers = sharers;
                    }
                });
                if self.shared.view().phase != Phase::In || self.session.is_empty() {
                    return;
                }
                if !self.all.contains(&self.session) {
                    self.teardown(CallError::Dropped);
                } else if !self.share_mid.is_empty() && self.peers.len() < 2 {
                    // nobody is left to see my screen (it syncs too)
                    self.stop_share(at, Some(ShareNotice::Alone));
                } else if let Err(e) = self.sync(at) {
                    self.sync_failed(at, e);
                }
            }
            Cmd::Me(email) => self.me = email,
            Cmd::Quit(ack) => {
                let s = std::mem::take(&mut self.session);
                self.leave_server(&s);
                self.close_media();
                let _ = self.jobs.send(Job::Flush(ack));
            }
        }
    }

    fn others(&self) -> usize {
        let mut seen: Vec<&str> = self.peers.iter().map(|p| p.email.as_str()).filter(|e| *e != self.me).collect();
        seen.sort();
        seen.dedup();
        seen.len()
    }

    fn people(&self) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for p in &self.peers {
            if !out.contains(&p.email) {
                out.push(p.email.clone());
            }
        }
        out
    }

    /// The others' sessions that publish a screen (session.ts sync's `sharers`).
    fn sharing(&self) -> impl Iterator<Item = &CallPeer> {
        self.peers.iter().filter(|p| p.session != self.session && p.tracks.iter().any(|t| t == "screen"))
    }

    fn sharers(&self) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for p in self.sharing() {
            if !out.contains(&p.email) {
                out.push(p.email.clone());
            }
        }
        out
    }

    /// The one session whose screen is received: the one watched, else the first that shares; none while nobody
    /// watches (session.ts sync's `chosen`).
    fn screen_from(&self) -> Option<String> {
        let watching = self.shared.view().watching.clone()?;
        let first = self.sharing().next();
        self.sharing().find(|p| p.email == watching).or(first).map(|p| p.session.clone())
    }

    /// session.ts `join`, after the click: the microphone, the room's session, the connection, the mic pushed, then
    /// in: mute and beat said, the others' tracks pulled.
    fn join(&mut self, thread: &str, record: bool, at: u64) -> Result<()> {
        let mut media = (self.new_media)();
        if let Err(MicDenied(why)) = media.open_mic() {
            media.close();
            eprintln!("call: microphone: {why}");
            self.fail(at, CallError::Mic);
            return Ok(());
        }
        // hung up before the microphone came
        if !self.live(at) {
            media.close();
            return Ok(());
        }
        self.media = Some(media);
        let joined = match self.api.join(&self.room, thread, record) {
            Ok(s) => s,
            // hung up meanwhile: no error of the call
            Err(_) if !self.live(at) => {
                self.close_media();
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        // hung up while the room let me in: that session leaves at once
        if !self.live(at) {
            self.leave_server(&joined);
            self.close_media();
            return Ok(());
        }
        self.session = joined.clone();
        let tx = self.tx.clone();
        let media = self.media.as_mut().ok_or_else(|| anyhow!("no media"))?;
        media.connect(Box::new(move |e| {
            let _ = tx.send(Msg::Ev(at, e));
        }))?;
        // the mute now, not the one of the click (a click on the panel while it joins must hold)
        let muted = self.shared.view().muted;
        let mid = self.push_mic(muted, at)?;
        if !self.live(at) {
            self.leave_server(&joined);
            self.close_media();
            return Ok(());
        }
        let Some(mid) = mid else {
            self.fail(at, CallError::Failed);
            return Ok(());
        };
        let now = Instant::now();
        self.usage_at = Some(now + self.timing.usage);
        self.stats_at = Some(now + self.timing.stats);
        let (others, people, sharers) = (self.others(), self.people(), self.sharers());
        if !self.patch(at, |v| {
            v.phase = Phase::In;
            v.others = others;
            v.people = people;
            v.sharers = sharers;
        }) {
            self.leave_server(&joined);
            self.close_media();
            return Ok(());
        }
        let muted = self.shared.view().muted;
        if let Some(m) = self.media.as_mut() {
            m.mute(muted); // a click while the offer was out
        }
        eprintln!("call: in {} (mic mid {mid})", self.room);
        self.command(json!({"t": "call.mute", "muted": muted}));
        self.command(json!({"t": "call.beat"}));
        if let Err(e) = self.sync(at) {
            self.sync_failed(at, e);
        }
        Ok(())
    }

    /// session.ts `push` of the mic: its transceiver, the offer, `/tracks` with its mid, the SFU's answer with DTX asked,
    /// then its ceiling. None: the SFU gave no answer (a failure of the call).
    fn push_mic(&mut self, muted: bool, at: u64) -> Result<Option<String>> {
        let media = self.media.as_mut().ok_or_else(|| anyhow!("no media"))?;
        let (mid, offer) = media.push_mic(muted)?;
        let out = self.api.tracks(&self.room, json!({"session": self.session, "offer": {"type": "offer", "sdp": offer}, "push": [{"mid": mid, "name": "mic"}]}))?;
        if !self.live(at) {
            return Ok(None);
        }
        let Tracks::Sfu(sfu) = out else { return Ok(None) };
        let Some(answer) = sfu.session_description else { return Ok(None) };
        let media = self.media.as_mut().ok_or_else(|| anyhow!("no media"))?;
        media.remote(&answer.kind, &with_dtx(&answer.sdp))?;
        media.limit_mic(MIC_MAX_BPS);
        Ok(Some(mid))
    }

    /// session.ts `sync`: start receiving what the room's call has and stop what it no longer has (voices, the one
    /// screen watched, the shared screens' sound; no cameras yet). A track the SFU did not give is asked for again in 3 s.
    fn sync(&mut self, at: u64) -> Result<()> {
        if self.media.is_none() || self.session.is_empty() {
            return Ok(());
        }
        let from = self.screen_from();
        let plan = plan_tracks(&self.peers, &self.session, self.pulled.iter().map(|(k, _)| k), Some(from.as_deref()), false);
        if !plan.drop.is_empty() {
            let mids: Vec<String> = self.pulled.iter().filter(|(k, _)| plan.drop.contains(k)).map(|(_, m)| m.clone()).collect();
            self.pulled.retain(|(k, _)| !plan.drop.contains(k));
            for m in &mids {
                self.owners.remove(m);
            }
            if self.shown.as_ref().is_some_and(|s| mids.contains(s)) {
                self.unwatch(at);
            }
            // the SFU refuses to close a track its publisher already stopped: nothing is left to do
            let _ = self.api.close(&self.room, &self.session, &mids, &[]);
        }
        if plan.pull.is_empty() || !self.live(at) {
            self.ensure_watch(at);
            return Ok(());
        }
        let pull: Vec<Value> = plan.pull.iter().map(|w| json!({"session": w.session, "name": w.name})).collect();
        let out = self.api.tracks(&self.room, json!({"session": self.session, "pull": pull}))?;
        let Tracks::Sfu(sfu) = out else { return Ok(()) };
        if !self.live(at) || self.media.is_none() {
            return Ok(());
        }
        // a track with an error is not kept, so the next change in the call asks for it again
        let mut failed = false;
        let tracks = sfu.tracks.clone().unwrap_or_default();
        for (i, want) in plan.pull.iter().enumerate() {
            match tracks.get(i) {
                Some(t) if t.error_code.is_none() && t.mid.as_deref().is_some_and(|m| !m.is_empty()) => {
                    let mid = t.mid.clone().unwrap_or_default();
                    self.pulled.push((want.key(), mid.clone()));
                    self.owners.insert(mid, (self.email_of(want), want.key()));
                }
                _ => failed = true,
            }
        }
        if sfu.requires_immediate_renegotiation == Some(true)
            && let Some(offer) = sfu.session_description
        {
            let media = self.media.as_mut().ok_or_else(|| anyhow!("no media"))?;
            media.remote(&offer.kind, &offer.sdp)?;
            let answer = media.answer()?;
            self.api.answer(&self.room, &self.session, &answer)?;
        }
        // the screen pulled: its transceiver is there since the SFU's offer, its picture decoded for the pane
        self.ensure_watch(at);
        if failed {
            self.retry_at = Some(Instant::now() + self.timing.retry);
        }
        Ok(())
    }

    /// The screen pulled (one at a time) is the one the engine decodes; one whose decoding never started (the answer
    /// or the engine failed) is tried again on the next sync, in 3 s at the latest.
    fn ensure_watch(&mut self, at: u64) {
        let Some(mid) = self.pulled.iter().find(|(k, _)| k.ends_with("/screen")).map(|(_, m)| m.clone()) else { return };
        if self.shown.as_ref() == Some(&mid) {
            return;
        }
        let email = self.owners.get(&mid).map(|o| o.0.clone()).unwrap_or_default();
        self.watch(at, Screen { email, mid });
    }

    fn watch(&mut self, at: u64, s: Screen) {
        let Some(media) = self.media.as_mut() else { return };
        let shared = self.shared.clone();
        let sink: FrameSink = Arc::new(move |f: Frame| *shared.frame.lock().unwrap_or_else(|e| e.into_inner()) = Some(f));
        if let Err(e) = media.watch(&s.mid, sink) {
            eprintln!("call: screen {}: {e:#}", s.mid);
            self.retry_at = Some(Instant::now() + self.timing.retry);
            return;
        }
        eprintln!("call: watching {}'s screen ({})", s.email, s.mid);
        self.shown = Some(s.mid.clone());
        self.patch(at, |v| v.screen = Some(s));
    }

    fn unwatch(&mut self, at: u64) {
        if let Some(m) = self.media.as_mut() {
            m.unwatch();
        }
        self.shown = None;
        *self.shared.frame.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.patch(at, |v| v.screen = None);
    }

    /// session.ts `share`: alone in the call there is no share; else the capture (the picker, the permission), then the
    /// push of `screen`, its ceiling, and a sync. Refused, or the month's budget spent: said, nothing is sent.
    fn share(&mut self, at: u64, what: Share) {
        if self.shared.view().phase != Phase::In || !self.share_mid.is_empty() || self.media.is_none() {
            return;
        }
        if self.peers.len() < 2 {
            self.patch(at, |v| v.notice = Some(ShareNotice::Alone));
            return;
        }
        self.patch(at, |v| v.notice = None);
        // the system's picker can hold this thread a while: the room hears from this session first
        self.command(json!({"t": "call.beat"}));
        let opened = self.media.as_mut().map(|m| m.open_screen(&what));
        if let Some(Err(ShareRefused(why))) = opened {
            eprintln!("call: screen share: {why}");
            self.stop_screen();
            self.patch(at, |v| v.notice = Some(ShareNotice::Refused));
            return;
        }
        // hung up while the person picked: the call's own teardown closes the rest
        if !self.live(at) {
            self.stop_screen();
            return;
        }
        match self.push_screen(at) {
            Ok(Some(mid)) => {
                eprintln!("call: sharing my screen (mid {mid})");
                (self.share_mid, self.screen_sent, self.idle_reports) = (mid, 0, 0);
                self.patch(at, |v| v.sharing = true);
                if let Err(e) = self.sync(at) {
                    self.sync_failed(at, e);
                }
            }
            Ok(None) => self.stop_screen(),
            Err(e) => {
                self.stop_screen();
                self.sync_failed(at, e);
            }
        }
    }

    /// session.ts `push` of the screen. None: the SFU gave no answer, or refused it (409: the budget, said); the local
    /// offer is taken back either way, as on a failure of the route.
    fn push_screen(&mut self, at: u64) -> Result<Option<String>> {
        let media = self.media.as_mut().ok_or_else(|| anyhow!("no media"))?;
        let (mid, offer) = media.push_screen()?;
        let out = self.api.tracks(&self.room, json!({"session": self.session, "offer": {"type": "offer", "sdp": offer}, "push": [{"mid": mid, "name": "screen"}]}));
        let answer = match &out {
            Ok(Tracks::Sfu(sfu)) => sfu.session_description.clone(),
            _ => None,
        };
        let media = self.media.as_mut().ok_or_else(|| anyhow!("no media"))?;
        let Some(answer) = answer.filter(|_| self.shared.epoch.load(Ordering::SeqCst) == at) else {
            if let Err(e) = media.rollback() {
                eprintln!("call: rollback: {e:#}");
            }
            if matches!(out, Ok(Tracks::Limit)) {
                self.patch(at, |v| v.notice = Some(ShareNotice::Limit));
            }
            return out.map(|_| None);
        };
        media.remote(&answer.kind, &with_dtx(&answer.sdp))?;
        media.limit_screen(SCREEN_MAX_BPS);
        Ok(Some(mid))
    }

    fn stop_screen(&mut self) {
        if let Some(m) = self.media.as_mut() {
            m.stop_screen();
        }
    }

    /// session.ts `stopShare`: the capture stops, the server is told (`close` with the names), a sync.
    fn stop_share(&mut self, at: u64, notice: Option<ShareNotice>) {
        if self.share_mid.is_empty() {
            return;
        }
        let mid = std::mem::take(&mut self.share_mid);
        self.idle_reports = 0;
        self.stop_screen();
        eprintln!("call: stopped sharing my screen ({notice:?})");
        self.patch(at, |v| {
            v.sharing = false;
            v.notice = notice;
        });
        let _ = self.api.close(&self.room, &self.session, &[mid], &["screen".into(), "screenaudio".into()]);
        if let Err(e) = self.sync(at) {
            self.sync_failed(at, e);
        }
    }

    fn email_of(&self, w: &Wanted) -> String {
        self.peers.iter().find(|p| p.session == w.session).map(|p| p.email.clone()).unwrap_or_default()
    }

    /// A step of the call failed while in it (session.ts enqueue's catch): said, the call goes on.
    fn sync_failed(&mut self, at: u64, e: anyhow::Error) {
        if !self.live(at) {
            return;
        }
        eprintln!("call: {e:#}");
        if self.media.is_some() {
            self.patch(at, |v| v.error = Some(CallError::Failed));
        }
        self.retry_at = Some(Instant::now() + self.timing.retry);
    }

    fn event(&mut self, at: u64, e: Ev) {
        match e {
            Ev::Track(mid) => eprintln!("call: receiving {mid} ({})", self.owners.get(&mid).map(|o| o.0.as_str()).unwrap_or("?")),
            Ev::Link(Link::Up) => {
                self.patch(at, |v| v.reconnecting = false);
            }
            Ev::Link(Link::Down) => {
                self.patch(at, |v| v.reconnecting = true);
            }
            // libwebrtc gave up on the SFU: the call failed (the web keeps a dead connection until the room drops it)
            Ev::Link(Link::Failed) => self.fail(at, CallError::Failed),
            Ev::ShareEnded => self.stop_share(at, None),
        }
    }

    fn timers(&mut self) {
        let now = Instant::now();
        let at = self.epoch();
        if self.retry_at.is_some_and(|t| t <= now) {
            self.retry_at = None;
            if let Err(e) = self.sync(at) {
                self.sync_failed(at, e);
            }
        }
        if self.stats_at.is_some_and(|t| t <= now) {
            self.stats_at = Some(now + self.timing.stats);
            self.read_stats();
        }
        // session.ts reportUsage: the beat, and the bytes received since the last report
        if self.usage_at.is_some_and(|t| t <= now) {
            self.usage_at = Some(now + self.timing.usage);
            let s = self.read_stats();
            let total = s.received;
            self.command(json!({"t": "call.beat"}));
            if total > self.reported {
                self.command(json!({"t": "call.usage", "bytes": total - self.reported}));
            }
            self.reported = total;
            // my screen did not change for a long time: stopped, the others see a still picture for nothing
            let sharing = !self.share_mid.is_empty();
            self.idle_reports = if sharing && s.screen_sent.saturating_sub(self.screen_sent) < SCREEN_IDLE_BYTES { self.idle_reports + 1 } else { 0 };
            self.screen_sent = s.screen_sent;
            if self.idle_reports >= self.timing.idle {
                self.stop_share(at, Some(ShareNotice::Idle));
            }
        }
    }

    fn read_stats(&mut self) -> Stats {
        let Some(m) = self.media.as_mut() else { return Stats::default() };
        let mut s = m.stats();
        for i in &mut s.inbound {
            if let Some((email, _)) = self.owners.get(&i.mid) {
                i.email = email.clone();
            }
        }
        *self.shared.stats.lock().unwrap_or_else(|e| e.into_inner()) = s.clone();
        s
    }

    /// A failure before or during the call: the session leaves, everything stops, the error is shown.
    fn fail(&mut self, at: u64, error: CallError) {
        if !self.live(at) {
            return;
        }
        let s = std::mem::take(&mut self.session);
        self.leave_server(&s);
        self.teardown(error);
    }

    /// session.ts `teardown`: a new epoch, the media closed, the view idle with why.
    fn teardown(&mut self, error: CallError) {
        {
            let mut v = self.shared.view();
            self.shared.epoch.fetch_add(1, Ordering::SeqCst);
            *v = CallView { room: v.room.clone(), title: v.title.clone(), error: Some(error), others: v.others, ..Default::default() };
        }
        (self.shared.repaint)();
        self.session.clear();
        self.close_media();
    }

    fn close_media(&mut self) {
        if let Some(mut m) = self.media.take() {
            m.close();
        }
        self.pulled.clear();
        self.owners.clear();
        self.shown = None;
        (self.share_mid, self.screen_sent, self.idle_reports) = (String::new(), 0, 0);
        (self.retry_at, self.usage_at, self.stats_at, self.reported) = (None, None, None, 0);
        *self.shared.stats.lock().unwrap_or_else(|e| e.into_inner()) = Stats::default();
        *self.shared.frame.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

#[cfg(test)]
pub mod fake {
    //! A media engine that records what the state machine asks of it.
    use super::*;

    #[derive(Clone, Default)]
    pub struct Log(pub Arc<Mutex<Vec<String>>>);

    impl Log {
        pub fn all(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
        fn push(&self, s: impl Into<String>) {
            self.0.lock().unwrap().push(s.into());
        }
    }

    pub struct Fake {
        pub log: Log,
        pub deny: bool,
        pub on: Arc<Mutex<Option<Box<dyn Fn(Ev) + Send + Sync>>>>,
        pub stats: Arc<Mutex<Stats>>,
        /// Where the screen watched now would put its frames.
        pub sink: Arc<Mutex<Option<FrameSink>>>,
    }

    impl Media for Fake {
        fn open_mic(&mut self) -> std::result::Result<(), MicDenied> {
            self.log.push("open_mic");
            if self.deny { Err(MicDenied("denied".into())) } else { Ok(()) }
        }
        fn connect(&mut self, on: Box<dyn Fn(Ev) + Send + Sync>) -> Result<()> {
            self.log.push("connect");
            *self.on.lock().unwrap() = Some(on);
            Ok(())
        }
        fn push_mic(&mut self, muted: bool) -> Result<(String, String)> {
            self.log.push(format!("push_mic muted={muted}"));
            Ok(("0".into(), "offer-sdp".into()))
        }
        fn remote(&mut self, kind: &str, sdp: &str) -> Result<()> {
            self.log.push(format!("remote {kind} {sdp}"));
            Ok(())
        }
        fn answer(&mut self) -> Result<String> {
            self.log.push("answer");
            Ok("answer-sdp".into())
        }
        fn limit_mic(&mut self, max_bps: u64) {
            self.log.push(format!("limit {max_bps}"));
        }
        fn mute(&mut self, muted: bool) {
            self.log.push(format!("mute {muted}"));
        }
        fn stats(&mut self) -> Stats {
            self.stats.lock().unwrap().clone()
        }
        fn watch(&mut self, mid: &str, sink: FrameSink) -> Result<()> {
            self.log.push(format!("watch {mid}"));
            *self.sink.lock().unwrap() = Some(sink);
            Ok(())
        }
        fn unwatch(&mut self) {
            self.log.push("unwatch");
            *self.sink.lock().unwrap() = None;
        }
        fn open_screen(&mut self, what: &Share) -> std::result::Result<(), ShareRefused> {
            self.log.push(format!("open_screen {what:?}"));
            if self.deny { Err(ShareRefused("denied".into())) } else { Ok(()) }
        }
        fn push_screen(&mut self) -> Result<(String, String)> {
            self.log.push("push_screen");
            Ok(("s".into(), "screen-offer".into()))
        }
        fn rollback(&mut self) -> Result<()> {
            self.log.push("rollback");
            Ok(())
        }
        fn limit_screen(&mut self, max_bps: u64) {
            self.log.push(format!("limit_screen {max_bps}"));
        }
        fn stop_screen(&mut self) {
            self.log.push("stop_screen");
        }
        fn close(&mut self) {
            self.log.push("close");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::api::Http;
    use super::super::api::mock::*;
    use super::fake::*;
    use super::*;
    use crate::person::Person;

    const SDP_ANSWER: &str = "v=0\r\na=fmtp:111 minptime=10;useinbandfec=1\r\n";

    /// The server as the SFU behind decocms/chat answers a happy call; `join_delay` holds the join's answer.
    fn server(join_delay: Duration, leave_status: u16) -> Server {
        serve(Box::new(move |r: &Req| match step(r).as_str() {
            "join" => {
                std::thread::sleep(join_delay);
                (200, json!({"session": "mine"}))
            }
            "tracks" if r.body["push"].is_array() => (200, json!({"sessionDescription": {"type": "answer", "sdp": SDP_ANSWER}, "tracks": [{"mid": "0", "trackName": "mic"}]})),
            "tracks" => {
                // one pulled track per ask; bia's second ask fails once (errorCode) to exercise the retry
                let pull = r.body["pull"].as_array().cloned().unwrap_or_default();
                let tracks: Vec<Value> = pull.iter().enumerate().map(|(i, p)| if p["session"] == "flaky" { json!({"errorCode": "not_found"}) } else { json!({"mid": format!("{}", i + 1), "trackName": p["name"]}) }).collect();
                (200, json!({"requiresImmediateRenegotiation": true, "sessionDescription": {"type": "offer", "sdp": "sfu-offer"}, "tracks": tracks}))
            }
            "answer" | "close" => (200, json!({"ok": true})),
            "leave" => (leave_status, json!({"ok": leave_status == 200})),
            s if s.starts_with("rpc:") => rpc_ok(json!({"events": []})),
            _ => (404, json!({})),
        }))
    }

    struct T {
        srv: Server,
        h: Handle,
        log: Log,
        on: Arc<Mutex<Option<Box<dyn Fn(Ev) + Send + Sync>>>>,
        stats: Arc<Mutex<Stats>>,
        sink: Arc<Mutex<Option<FrameSink>>>,
    }

    fn start(join_delay: Duration, leave_status: u16, deny: bool) -> T {
        start_with(server(join_delay, leave_status), deny)
    }

    fn start_with(srv: Server, deny: bool) -> T {
        let log = Log::default();
        let on: Arc<Mutex<Option<Box<dyn Fn(Ev) + Send + Sync>>>> = Arc::new(Mutex::new(None));
        let stats = Arc::new(Mutex::new(Stats::default()));
        let sink: Arc<Mutex<Option<FrameSink>>> = Arc::new(Mutex::new(None));
        let (l, o, s, k) = (log.clone(), on.clone(), stats.clone(), sink.clone());
        let media: NewMedia = Box::new(move || Box::new(Fake { log: l.clone(), deny, on: o.clone(), stats: s.clone(), sink: k.clone() }));
        let timing = Timing { usage: Duration::from_millis(400), retry: Duration::from_millis(300), stats: Duration::from_millis(100), idle: 2 };
        let h = spawn(Http { person: Person::for_test(&srv.base, "tok") }, media, timing, || {});
        h.me("me@x.test");
        T { srv, h, log, on, stats, sink }
    }

    fn wait_view(h: &Handle, secs: u64, pred: impl Fn(&CallView) -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            if pred(&h.view()) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        eprintln!("TIMEOUT: the call's view never got there: {:?}", h.view());
        false
    }

    fn call(peers: &[(&str, &str, &[&str])]) -> RoomCall {
        RoomCall { peers: peers.iter().map(|(e, s, t)| CallPeer { email: e.to_string(), session: s.to_string(), tracks: t.iter().map(|x| x.to_string()).collect(), ..Default::default() }).collect(), ..Default::default() }
    }

    #[test]
    fn joins_in_the_web_s_order_and_receives_the_others() {
        let t = start(Duration::ZERO, 200, false);
        t.h.join("room1", "Sala", "main", true);
        assert_eq!(t.h.view().phase, Phase::Joining, "the click shows it joining at once");
        assert!(wait_view(&t.h, 5, |v| v.phase == Phase::In));
        assert!(t.srv.wait(5, |r| r.iter().filter(|r| step(r) == "rpc:call.beat").count() >= 1));
        assert_eq!(&t.srv.steps()[..4], ["join", "tracks", "rpc:call.mute", "rpc:call.beat"]);
        let reqs = t.srv.reqs();
        assert_eq!(reqs[0].path, "/api/books/room1/call/join?thread=main&norec=0");
        assert_eq!(reqs[1].body, json!({"session": "mine", "offer": {"type": "offer", "sdp": "offer-sdp"}, "push": [{"mid": "0", "name": "mic"}]}));
        assert_eq!(reqs[2].body["params"]["command"], json!({"t": "call.mute", "muted": false}));
        // the SFU's answer got DTX asked before it was set, then the mic's ceiling
        let log = t.log.all();
        assert_eq!(&log[..4], ["open_mic", "connect", "push_mic muted=false", "remote answer v=0\r\na=fmtp:111 minptime=10;useinbandfec=1;usedtx=1\r\n"]);
        assert_eq!(log[4], "limit 32000");
        // bia comes in with her mic and a shared screen: her voice and the screen's sound are pulled (no picture), the
        // SFU's offer answered; the recorder's tracks never
        t.h.peers("room1", call(&[("me@x.test", "mine", &["mic"]), ("bia@x.test", "bia", &["mic", "screen", "screenaudio"]), ("gravador-r@call-recorder.invalid", "rec", &["mic"])]));
        assert!(t.srv.wait(5, |r| r.iter().any(|r| step(r) == "answer")));
        let reqs = t.srv.reqs();
        let pull = reqs.iter().find(|r| step(r) == "tracks" && r.body["pull"].is_array()).unwrap();
        assert_eq!(pull.body, json!({"session": "mine", "pull": [{"session": "bia", "name": "mic"}, {"session": "bia", "name": "screenaudio"}]}));
        assert_eq!(reqs.iter().find(|r| step(r) == "answer").unwrap().body, json!({"session": "mine", "answer": {"type": "answer", "sdp": "answer-sdp"}}));
        assert!(t.log.all().contains(&"remote offer sfu-offer".to_string()));
        assert!(wait_view(&t.h, 2, |v| v.others == 1 && v.people == ["me@x.test", "bia@x.test"]));
        // bia's stream measured: the stats carry her email by the pull's mid
        *t.stats.lock().unwrap() = Stats { received: 5000, inbound: vec![Inbound { mid: "1".into(), bytes: 5000, packets: 60, level: 0.3, ..Default::default() }], ..Default::default() };
        let end = Instant::now() + Duration::from_secs(3);
        while t.h.stats().inbound.first().is_none_or(|i| i.email != "bia@x.test") && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(t.h.stats().inbound[0].email, "bia@x.test");
        // the beat and the bytes received (call.usage) every `usage`
        assert!(t.srv.wait(5, |r| r.iter().any(|r| step(r) == "rpc:call.usage")));
        let usage = t.srv.reqs().into_iter().find(|r| step(r) == "rpc:call.usage").unwrap();
        assert_eq!(usage.body["params"]["command"], json!({"t": "call.usage", "bytes": 5000}));
        // she leaves: her tracks are closed, by mid
        t.h.peers("room1", call(&[("me@x.test", "mine", &["mic"])]));
        assert!(t.srv.wait(5, |r| r.iter().any(|r| step(r) == "close")));
        let close = t.srv.reqs().into_iter().find(|r| step(r) == "close").unwrap();
        assert_eq!(close.body, json!({"session": "mine", "mids": ["1", "2"], "names": []}));
        // another room's call says nothing about mine
        t.h.peers("other", call(&[]));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(t.h.view().phase, Phase::In);
    }

    #[test]
    fn mute_is_the_track_and_the_room_s_word() {
        let t = start(Duration::ZERO, 200, false);
        t.h.join("room1", "Sala", "main", true);
        assert!(wait_view(&t.h, 5, |v| v.phase == Phase::In));
        t.h.toggle_mute();
        assert!(t.h.view().muted, "the button flips at once");
        assert!(t.srv.wait(5, |r| r.iter().any(|r| r.body["params"]["command"] == json!({"t": "call.mute", "muted": true}))));
        assert!(t.log.all().contains(&"mute true".to_string()));
        t.h.toggle_mute();
        assert!(t.srv.wait(5, |r| r.iter().filter(|r| step(r) == "rpc:call.mute").count() == 3));
        assert!(!t.h.view().muted);
    }

    #[test]
    fn muted_while_joining_holds() {
        let t = start(Duration::from_millis(300), 200, false);
        t.h.join("room1", "Sala", "main", true);
        t.h.toggle_mute(); // on the panel, while the room answers
        assert!(wait_view(&t.h, 5, |v| v.phase == Phase::In));
        assert!(t.srv.wait(5, |r| r.iter().any(|r| step(r) == "rpc:call.mute")));
        let mute = t.srv.reqs().into_iter().find(|r| step(r) == "rpc:call.mute").unwrap();
        assert_eq!(mute.body["params"]["command"], json!({"t": "call.mute", "muted": true}));
        assert!(t.log.all().contains(&"push_mic muted=true".to_string()), "{:?}", t.log.all());
    }

    #[test]
    fn leave_hangs_up_on_the_server_and_falls_back_to_the_command() {
        let t = start(Duration::ZERO, 200, false);
        t.h.join("room1", "Sala", "main", true);
        assert!(wait_view(&t.h, 5, |v| v.phase == Phase::In));
        t.h.leave();
        let v = t.h.view();
        assert!(v.phase == Phase::Idle && v.error.is_none(), "idle at once, no error: {v:?}");
        assert!(t.srv.wait(5, |r| r.iter().any(|r| step(r) == "leave")));
        assert_eq!(t.srv.reqs().into_iter().find(|r| step(r) == "leave").unwrap().body, json!({"session": "mine"}));
        assert!(t.srv.wait(2, |_| t.log.all().last().is_some_and(|l| l == "close")));
        // the route refused: the room command takes me out
        let t = start(Duration::ZERO, 502, false);
        t.h.join("room1", "Sala", "main", true);
        assert!(wait_view(&t.h, 5, |v| v.phase == Phase::In));
        assert!(t.h.quit(Duration::from_secs(5)), "quit waits until the server was told");
        assert!(t.srv.steps().ends_with(&["leave".to_string(), "rpc:call.leave".to_string()]), "{:?}", t.srv.steps());
    }

    #[test]
    fn a_hang_up_while_joining_leaves_the_session_the_room_gave() {
        let t = start(Duration::from_millis(400), 200, false);
        t.h.join("room1", "Sala", "main", true);
        std::thread::sleep(Duration::from_millis(100)); // the join is on its way
        t.h.leave();
        assert!(t.srv.wait(5, |r| r.iter().any(|r| step(r) == "leave")));
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(t.srv.steps(), ["join", "leave"], "no push after the hang-up");
        assert_eq!(t.srv.reqs()[1].body, json!({"session": "mine"}));
        let v = t.h.view();
        assert!(v.phase == Phase::Idle && v.error.is_none(), "a late answer is no error of the call: {v:?}");
        assert!(t.log.all().contains(&"close".to_string()));
    }

    #[test]
    fn dropped_when_the_room_no_longer_lists_me() {
        let t = start(Duration::ZERO, 200, false);
        t.h.join("room1", "Sala", "main", true);
        assert!(wait_view(&t.h, 5, |v| v.phase == Phase::In));
        // my session replaced by another device of mine
        t.h.peers("room1", call(&[("me@x.test", "other-device", &["mic"])]));
        assert!(wait_view(&t.h, 5, |v| v.phase == Phase::Idle && v.error == Some(CallError::Dropped)));
        assert!(t.srv.wait(2, |_| t.log.all().last().is_some_and(|l| l == "close")));
        t.h.dismiss();
        assert_eq!(t.h.view().error, None);
    }

    #[test]
    fn a_denied_microphone_never_joins() {
        let t = start(Duration::ZERO, 200, true);
        t.h.join("room1", "Sala", "main", true);
        assert!(wait_view(&t.h, 5, |v| v.phase == Phase::Idle && v.error == Some(CallError::Mic)));
        std::thread::sleep(Duration::from_millis(100));
        assert!(t.srv.steps().is_empty(), "no route was called: {:?}", t.srv.steps());
    }

    #[test]
    fn a_failed_push_or_link_ends_the_call_and_leaves() {
        // the SFU's link gives up: failed, the session leaves
        let t = start(Duration::ZERO, 200, false);
        t.h.join("room1", "Sala", "main", true);
        assert!(wait_view(&t.h, 5, |v| v.phase == Phase::In));
        let on = t.on.lock().unwrap().take().unwrap();
        on(Ev::Link(Link::Down));
        assert!(wait_view(&t.h, 2, |v| v.reconnecting));
        on(Ev::Link(Link::Up));
        assert!(wait_view(&t.h, 2, |v| !v.reconnecting));
        on(Ev::Link(Link::Failed));
        assert!(wait_view(&t.h, 5, |v| v.error == Some(CallError::Failed) && v.phase == Phase::Idle));
        assert!(t.srv.wait(5, |r| r.iter().any(|r| step(r) == "leave")));
        // an event of that old connection does nothing now
        on(Ev::Link(Link::Down));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!t.h.view().reconnecting);
        // the SFU refuses the push (the route's 502): failed, and that session leaves
        let srv = serve(Box::new(|r: &Req| match step(r).as_str() {
            "join" => (200, json!({"session": "s2"})),
            "tracks" => (502, json!({"error": "sfu down"})),
            _ => (200, json!({"ok": true})),
        }));
        let log = Log::default();
        let l = log.clone();
        let media: NewMedia = Box::new(move || Box::new(Fake { log: l.clone(), deny: false, on: Arc::new(Mutex::new(None)), stats: Arc::new(Mutex::new(Stats::default())), sink: Arc::new(Mutex::new(None)) }));
        let h = spawn(Http { person: Person::for_test(&srv.base, "tok") }, media, Timing::default(), || {});
        h.join("room1", "Sala", "main", true);
        assert!(wait_view(&h, 5, |v| v.error == Some(CallError::Failed)));
        assert!(srv.wait(5, |r| r.iter().any(|r| step(r) == "leave" && r.body == json!({"session": "s2"}))));
    }

    #[test]
    fn one_screen_is_received_while_watched() {
        // every pulled track gets a mid of its own (the SFU's are unique per session)
        let next = Arc::new(AtomicU64::new(10));
        let srv = serve(Box::new(move |r: &Req| match step(r).as_str() {
            "join" => (200, json!({"session": "mine"})),
            "tracks" if r.body["push"].is_array() => (200, json!({"sessionDescription": {"type": "answer", "sdp": SDP_ANSWER}, "tracks": [{"mid": "0", "trackName": "mic"}]})),
            "tracks" => {
                let pull = r.body["pull"].as_array().cloned().unwrap_or_default();
                let tracks: Vec<Value> = pull.iter().map(|p| json!({"mid": next.fetch_add(1, Ordering::SeqCst).to_string(), "trackName": p["name"]})).collect();
                (200, json!({"requiresImmediateRenegotiation": true, "sessionDescription": {"type": "offer", "sdp": "sfu-offer"}, "tracks": tracks}))
            }
            s if s.starts_with("rpc:") => rpc_ok(json!({"events": []})),
            _ => (200, json!({"ok": true})),
        }));
        let t = start_with(srv, false);
        let pulls = |srv: &Server| -> Vec<Value> { srv.reqs().iter().filter(|r| step(r) == "tracks" && r.body["pull"].is_array()).map(|r| r.body["pull"].clone()).collect() };
        let closes = |srv: &Server| -> Vec<Value> { srv.reqs().iter().filter(|r| step(r) == "close").map(|r| r.body["mids"].clone()).collect() };
        t.h.join("room1", "Sala", "main", true);
        assert!(wait_view(&t.h, 5, |v| v.phase == Phase::In));
        // ana and bia share; the pane is not on show: their voices and screens' sound, no picture
        t.h.peers("room1", call(&[("me@x.test", "mine", &["mic"]), ("ana@x.test", "ana", &["mic", "screen", "screenaudio"]), ("bia@x.test", "bia", &["mic", "screen"])]));
        assert!(t.srv.wait(5, |_| pulls(&t.srv).len() == 1));
        assert_eq!(pulls(&t.srv)[0], json!([{"session": "ana", "name": "mic"}, {"session": "ana", "name": "screenaudio"}, {"session": "bia", "name": "mic"}]));
        assert!(wait_view(&t.h, 2, |v| v.sharers == ["ana@x.test", "bia@x.test"] && v.screen.is_none()));
        // the pane opens: the first sharer's screen (its sound already comes), decoded once the SFU's offer is answered
        t.h.watch(Some(""));
        assert!(t.srv.wait(5, |_| pulls(&t.srv).len() == 2));
        assert_eq!(pulls(&t.srv)[1], json!([{"session": "ana", "name": "screen"}]));
        assert!(wait_view(&t.h, 2, |v| v.screen == Some(Screen { email: "ana@x.test".into(), mid: "13".into() })));
        let log = t.log.all();
        let answered = log.iter().rposition(|l| l == "answer").unwrap();
        assert_eq!(log[answered + 1..], ["watch 13"]);
        // a frame from the engine reaches the UI once
        let frame = Frame { mid: "13".into(), size: [2, 1], rgba: vec![255; 8] };
        (t.sink.lock().unwrap().as_ref().unwrap())(frame.clone());
        assert_eq!(t.h.frame(), Some(frame));
        assert_eq!(t.h.frame(), None, "taken");
        // bia's instead: ana's picture (and its sound: it follows the picture) closed, bia's pulled
        t.h.watch(Some("bia@x.test"));
        assert!(t.srv.wait(5, |_| pulls(&t.srv).len() == 3));
        assert_eq!(closes(&t.srv)[0], json!(["11", "13"]));
        assert_eq!(pulls(&t.srv)[2], json!([{"session": "bia", "name": "screen"}]));
        assert!(wait_view(&t.h, 2, |v| v.screen.as_ref().is_some_and(|s| s.email == "bia@x.test" && s.mid == "14")));
        assert!(t.log.all().ends_with(&["unwatch".to_string(), "remote offer sfu-offer".to_string(), "answer".to_string(), "watch 14".to_string()]), "{:?}", t.log.all());
        // the pane closes: no picture; every screen's sound again
        t.h.watch(None);
        assert!(t.srv.wait(5, |_| closes(&t.srv).len() == 2 && pulls(&t.srv).len() == 4));
        assert_eq!(closes(&t.srv)[1], json!(["14"]));
        assert_eq!(pulls(&t.srv)[3], json!([{"session": "ana", "name": "screenaudio"}]));
        assert!(wait_view(&t.h, 2, |v| v.screen.is_none() && v.watching.is_none()));
        assert!(t.sink.lock().unwrap().is_none(), "the engine decodes nothing now");
        // the watched one stops sharing while watched: the picture goes, the view keeps the others
        t.h.watch(Some("bia@x.test"));
        assert!(wait_view(&t.h, 5, |v| v.screen.as_ref().is_some_and(|s| s.email == "bia@x.test")));
        t.h.peers("room1", call(&[("me@x.test", "mine", &["mic"]), ("ana@x.test", "ana", &["mic", "screen", "screenaudio"]), ("bia@x.test", "bia", &["mic"])]));
        assert!(wait_view(&t.h, 5, |v| v.sharers == ["ana@x.test"] && v.screen.as_ref().is_some_and(|s| s.email == "ana@x.test")), "the first sharer's comes instead");
        // hanging up drops the frame slot and the screen
        t.h.leave();
        assert!(wait_view(&t.h, 2, |v| v.screen.is_none() && v.sharers.is_empty()));
    }

    /// The server for a share: `screen_limit` answers the screen's push with the budget's 409.
    fn share_server(screen_limit: bool) -> Server {
        serve(Box::new(move |r: &Req| match step(r).as_str() {
            "join" => (200, json!({"session": "mine"})),
            "tracks" if r.body["push"][0]["name"] == "screen" && screen_limit => (409, json!({"error": "call screen limit"})),
            "tracks" if r.body["push"].is_array() => (200, json!({"sessionDescription": {"type": "answer", "sdp": SDP_ANSWER}, "tracks": [{"mid": r.body["push"][0]["mid"], "trackName": r.body["push"][0]["name"]}]})),
            "tracks" => (200, json!({"tracks": []})),
            s if s.starts_with("rpc:") => rpc_ok(json!({"events": []})),
            _ => (200, json!({"ok": true})),
        }))
    }

    #[test]
    fn my_screen_is_shared_and_stopped_as_the_web() {
        let t = start_with(share_server(false), false);
        let pushes = |srv: &Server| -> Vec<Value> { srv.reqs().iter().filter(|r| step(r) == "tracks" && r.body["push"].is_array()).map(|r| r.body["push"].clone()).collect() };
        t.h.join("room1", "Sala", "main", true);
        assert!(wait_view(&t.h, 5, |v| v.phase == Phase::In));
        // alone: nobody to see it, nothing captured
        t.h.peers("room1", call(&[("me@x.test", "mine", &["mic"])]));
        t.h.share(Share::Screen(7));
        assert!(wait_view(&t.h, 5, |v| v.notice == Some(ShareNotice::Alone) && !v.sharing));
        assert!(!t.log.all().iter().any(|l| l.starts_with("open_screen")));
        t.h.dismiss_notice();
        assert_eq!(t.h.view().notice, None);
        // bia is in: captured, pushed as `screen`, its answer set (DTX asked on any Opus line), then its ceiling
        t.h.peers("room1", call(&[("me@x.test", "mine", &["mic"]), ("bia@x.test", "bia", &["mic"])]));
        t.h.share(Share::Screen(7));
        assert!(wait_view(&t.h, 5, |v| v.sharing));
        assert_eq!(pushes(&t.srv)[1], json!([{"mid": "s", "name": "screen"}]));
        let log = t.log.all();
        let at = log.iter().position(|l| l == "open_screen Screen(7)").unwrap();
        assert_eq!(log[at..at + 4], ["open_screen Screen(7)", "push_screen", "remote answer v=0\r\na=fmtp:111 minptime=10;useinbandfec=1;usedtx=1\r\n", "limit_screen 2500000"]);
        t.h.share(Share::Screen(7)); // already sharing: nothing
        // stopped: the capture, then the server told with the names
        t.h.stop_share();
        assert!(wait_view(&t.h, 5, |v| !v.sharing && v.notice.is_none()));
        assert!(t.srv.wait(5, |r| r.iter().any(|r| step(r) == "close")));
        assert_eq!(t.srv.reqs().into_iter().find(|r| step(r) == "close").unwrap().body, json!({"session": "mine", "mids": ["s"], "names": ["screen", "screenaudio"]}));
        assert_eq!(t.log.all().iter().filter(|l| *l == "open_screen Screen(7)").count(), 1);
        // again, and bia leaves: nobody is left to see it
        t.h.share(Share::Window(9));
        assert!(wait_view(&t.h, 5, |v| v.sharing));
        t.h.peers("room1", call(&[("me@x.test", "mine", &["mic", "screen"])]));
        assert!(wait_view(&t.h, 5, |v| !v.sharing && v.notice == Some(ShareNotice::Alone)));
        // again, and it sends nothing for `idle` reports (2 here): stopped by itself
        t.h.peers("room1", call(&[("me@x.test", "mine", &["mic"]), ("bia@x.test", "bia", &["mic"])]));
        t.h.share(Share::Synthetic);
        assert!(wait_view(&t.h, 5, |v| v.sharing));
        assert!(wait_view(&t.h, 5, |v| !v.sharing && v.notice == Some(ShareNotice::Idle)));
        // the capture ends by itself (the window closed): stopped, no notice
        t.h.share(Share::Synthetic);
        assert!(wait_view(&t.h, 5, |v| v.sharing));
        (t.on.lock().unwrap().as_ref().unwrap())(Ev::ShareEnded);
        assert!(wait_view(&t.h, 5, |v| !v.sharing && v.notice.is_none()));
    }

    #[test]
    fn a_refused_or_over_budget_share_sends_nothing() {
        // the budget spent: the offer taken back, said
        let t = start_with(share_server(true), false);
        t.h.join("room1", "Sala", "main", true);
        assert!(wait_view(&t.h, 5, |v| v.phase == Phase::In));
        t.h.peers("room1", call(&[("me@x.test", "mine", &["mic"]), ("bia@x.test", "bia", &["mic"])]));
        assert!(wait_view(&t.h, 5, |v| v.others == 1));
        t.h.share(Share::Screen(1));
        assert!(wait_view(&t.h, 5, |v| v.notice == Some(ShareNotice::Limit) && !v.sharing));
        assert!(t.srv.wait(5, |_| t.log.all().ends_with(&["push_screen".to_string(), "rollback".to_string(), "stop_screen".to_string()])), "{:?}", t.log.all());
        assert_eq!(t.h.view().phase, Phase::In, "the call goes on");
    }

    #[test]
    fn a_track_the_sfu_did_not_give_is_asked_again() {
        let t = start(Duration::ZERO, 200, false);
        t.h.join("room1", "Sala", "main", true);
        assert!(wait_view(&t.h, 5, |v| v.phase == Phase::In));
        t.h.peers("room1", call(&[("me@x.test", "mine", &["mic"]), ("caio@x.test", "flaky", &["mic"])]));
        // asked once, failed; asked again after `retry`
        assert!(t.srv.wait(5, |r| r.iter().filter(|r| step(r) == "tracks" && r.body["pull"].is_array()).count() >= 2));
    }

    #[test]
    fn joining_another_room_hangs_up_the_first() {
        let t = start(Duration::ZERO, 200, false);
        t.h.join("room1", "Sala", "main", true);
        assert!(wait_view(&t.h, 5, |v| v.phase == Phase::In));
        t.h.join("room1", "Sala", "main", true); // the same: nothing
        t.h.join("room2", "Outra", "main", false);
        assert!(wait_view(&t.h, 5, |v| v.phase == Phase::In && v.room == "room2"));
        // the first call's session hung up (on the sender thread: its order against the new join is not fixed)
        assert!(t.srv.wait(5, |r| r.iter().any(|r| step(r) == "leave" && r.body == json!({"session": "mine"}))));
        assert_eq!(t.srv.steps().iter().filter(|s| *s == "join").count(), 2);
        assert!(t.srv.reqs().iter().any(|r| r.path == "/api/books/room2/call/join?thread=main&norec=1"));
    }
}
