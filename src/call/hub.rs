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
    /// My microphone's level now, 0 to 1 (the audio `media-source`'s audioLevel; 0 while muted).
    pub mic_level: f64,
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
    /// The microphone and the output to use ("" = the system's), now and while the audio device is open.
    fn use_devices(&mut self, mic: &str, speaker: &str);
    /// The voice received on this mid plays (false: the receiver's track disabled, silence for me only).
    fn silence(&mut self, mid: &str, on: bool);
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
        Self { usage: Duration::from_secs(30), retry: Duration::from_secs(3), stats: SPEAK_EVERY, idle: 20 }
    }
}

/// Speaking (session.ts SPEAK_LEVEL, SPEAK_MS, SPEAK_HOLD_MS): the level that counts as a voice, how often it is read
/// (the stats' period), and how long the mark stays after the voice.
pub const SPEAK_LEVEL: f64 = 0.02;
pub const SPEAK_EVERY: Duration = Duration::from_millis(200);
pub const SPEAK_HOLD: Duration = Duration::from_millis(700);

/// Who speaks now: whoever was heard within the hold, in the order first heard (session.ts measure's `speaking`).
pub fn speaking_now(heard: &[(String, Instant)], now: Instant) -> Vec<String> {
    heard.iter().filter(|(_, at)| now.saturating_duration_since(*at) < SPEAK_HOLD).map(|(e, _)| e.clone()).collect()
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
    Devices { mic: String, speaker: String },
    Silence { at: u64 },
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

    /// A room command of the call I am in (CallStage's `send`: `call.consent`, `call.transcript`), sent in order with
    /// the others. Not in a call: nothing.
    pub fn room_command(&self, cmd: Value) {
        let v = self.shared.view();
        if v.active() {
            let _ = self.jobs.send(Job::Command(v.room.clone(), cmd));
        }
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

    /// The microphone and the output to use ("" = the system's): the call's now, and each call's from its start.
    pub fn use_devices(&self, mic: &str, speaker: &str) {
        let _ = self.tx.send(Msg::Cmd(Cmd::Devices { mic: mic.into(), speaker: speaker.into() }));
    }

    /// Silence a person for me only ("Silenciar pra mim"), or hear them again (session.ts `toggleSilence`).
    pub fn toggle_silence(&self, email: &str) {
        let mut v = self.shared.view();
        if !v.active() {
            return;
        }
        if let Some(i) = v.silenced.iter().position(|e| e == email) {
            v.silenced.remove(i);
        } else {
            v.silenced.push(email.to_string());
        }
        let at = self.shared.epoch.load(Ordering::SeqCst);
        drop(v);
        (self.shared.repaint)();
        let _ = self.tx.send(Msg::Cmd(Cmd::Silence { at }));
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
    let mut m = Machine { api, new_media: media, media: None, timing, tx: tx.clone(), jobs, shared: shared.clone(), room: String::new(), title: String::new(), session: String::new(), me: String::new(), peers: vec![], all: vec![], pulled: vec![], owners: HashMap::new(), shown: None, share_mid: String::new(), screen_sent: 0, idle_reports: 0, retry_at: None, usage_at: None, stats_at: None, reported: 0, heard: vec![], devices: Default::default() };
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
    /// When each person's voice was last heard above SPEAK_LEVEL (mine too).
    heard: Vec<(String, Instant)>,
    /// The microphone and the output chosen ("" = the system's).
    devices: (String, String),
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
            Cmd::Silence { at } if self.live(at) => self.apply_silence(),
            Cmd::Silence { .. } => {}
            Cmd::Devices { mic, speaker } => {
                if let Some(m) = self.media.as_mut() {
                    m.use_devices(&mic, &speaker);
                }
                self.devices = (mic, speaker);
            }
            Cmd::Quit(ack) => {
                let s = std::mem::take(&mut self.session);
                self.leave_server(&s);
                self.close_media();
                let _ = self.jobs.send(Job::Flush(ack));
            }
        }
    }

    /// Each voice received plays, or not, as `silenced` says (a person's mic and screen sound alike).
    fn apply_silence(&mut self) {
        let silenced = self.shared.view().silenced.clone();
        let Some(m) = self.media.as_mut() else { return };
        for (mid, (email, _)) in &self.owners {
            m.silence(mid, silenced.contains(email));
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
        media.use_devices(&self.devices.0, &self.devices.1);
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
        // a person silenced for me stays silent on the tracks just pulled
        self.apply_silence();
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
        let now = Instant::now();
        let mut voices = vec![];
        for i in &mut s.inbound {
            if let Some((email, key)) = self.owners.get(&i.mid) {
                i.email = email.clone();
                // the sound of a shared screen is no voice: it does not light the sharer's mark
                if !key.ends_with("/screenaudio") && i.level > SPEAK_LEVEL {
                    voices.push(email.clone());
                }
            }
        }
        if !self.me.is_empty() && !self.shared.view().muted && s.mic_level > SPEAK_LEVEL {
            voices.push(self.me.clone());
        }
        for e in voices {
            match self.heard.iter_mut().find(|(who, _)| *who == e) {
                Some(h) => h.1 = now,
                None => self.heard.push((e, now)),
            }
        }
        let speaking = speaking_now(&self.heard, now);
        self.heard.retain(|(e, _)| speaking.contains(e));
        if self.shared.view().speaking != speaking {
            let at = self.epoch();
            self.patch(at, |v| v.speaking = speaking);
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
        self.heard.clear();
        *self.shared.stats.lock().unwrap_or_else(|e| e.into_inner()) = Stats::default();
        *self.shared.frame.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speaking_holds_the_mark_for_a_while() {
        let t0 = Instant::now();
        let heard = vec![("ana@x".to_string(), t0), ("bia@x".to_string(), t0 + Duration::from_millis(500))];
        assert_eq!(speaking_now(&heard, t0 + Duration::from_millis(600)), vec!["ana@x", "bia@x"]);
        assert_eq!(speaking_now(&heard, t0 + SPEAK_HOLD), vec!["bia@x"]);
        assert!(speaking_now(&heard, t0 + Duration::from_secs(2)).is_empty());
    }
}
