//! The app's call: one at a time, it belongs to the app and not to the room on screen (web/features/call/hub.ts: it
//! goes on while you read another room, and ends only on Sair or when the app quits), and its state machine, a port of
//! session.ts's `join`, `push`, `sync`, `setPeers`, `leave`, `toggleMute` and `reportUsage`, audio only.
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
use super::{CallError, CallPeer, CallView, Phase, RoomCall, Wanted, is_recorder, plan_tracks, with_dtx};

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
}

/// The microphone could not be opened: the permission is denied (or not given), or there is no input device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MicDenied(pub String);

/// What the engine measured: every received audio stream (`inbound-rtp`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    /// Bytes received over all inbound streams (the month's budget: `call.usage`).
    pub received: u64,
    pub inbound: Vec<Inbound>,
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
}

impl Default for Timing {
    fn default() -> Self {
        Self { usage: Duration::from_secs(30), retry: Duration::from_secs(3), stats: Duration::from_secs(1) }
    }
}

/// The voice's ceiling (session.ts MIC_MAX_BPS).
pub const MIC_MAX_BPS: u64 = 32_000;

enum Cmd {
    Join { room: String, title: String, thread: String, record: bool, at: u64 },
    Leave,
    Mute { muted: bool, at: u64 },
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
        *v = CallView { phase: Phase::Joining, room: room.into(), title: title.into(), muted: false, error: None, reconnecting: false, others: 0, people: vec![] };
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
    let shared = Arc::new(Shared { view: Mutex::new(CallView::default()), epoch: AtomicU64::new(0), stats: Mutex::new(Stats::default()), repaint: Box::new(repaint) });
    let (tx, rx) = channel();
    let (jobs, job_rx) = channel();
    let handle_jobs = jobs.clone();
    let sender_api = api.clone();
    std::thread::Builder::new().name("call-sender".into()).spawn(move || send_jobs(sender_api, job_rx)).expect("call sender thread");
    let mut m = Machine { api, new_media: media, media: None, timing, tx: tx.clone(), jobs, shared: shared.clone(), room: String::new(), title: String::new(), session: String::new(), me: String::new(), peers: vec![], all: vec![], pulled: vec![], owners: HashMap::new(), retry_at: None, usage_at: None, stats_at: None, reported: 0 };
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
            Cmd::Peers { room, call } => {
                if room != self.room || room.is_empty() {
                    return;
                }
                self.all = call.peers.iter().map(|p| p.session.clone()).collect();
                self.peers = call.peers.into_iter().filter(|p| !is_recorder(&p.email)).collect();
                let (others, people) = (self.others(), self.people());
                let at = self.epoch();
                self.patch(at, |v| {
                    if v.room == room {
                        v.others = others;
                        v.people = people;
                    }
                });
                if self.shared.view().phase != Phase::In || self.session.is_empty() {
                    return;
                }
                if !self.all.contains(&self.session) {
                    self.teardown(CallError::Dropped);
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
        let (others, people) = (self.others(), self.people());
        if !self.patch(at, |v| {
            v.phase = Phase::In;
            v.others = others;
            v.people = people;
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

    /// session.ts `sync`: start receiving what the room's call has and stop what it no longer has (voices and a shared
    /// screen's sound: phase 1 draws no picture). A track the SFU did not give is asked for again in 3 s.
    fn sync(&mut self, at: u64) -> Result<()> {
        if self.media.is_none() || self.session.is_empty() {
            return Ok(());
        }
        let plan = plan_tracks(&self.peers, &self.session, self.pulled.iter().map(|(k, _)| k), Some(None), false);
        if !plan.drop.is_empty() {
            let mids: Vec<String> = self.pulled.iter().filter(|(k, _)| plan.drop.contains(k)).map(|(_, m)| m.clone()).collect();
            self.pulled.retain(|(k, _)| !plan.drop.contains(k));
            for m in &mids {
                self.owners.remove(m);
            }
            // the SFU refuses to close a track its publisher already stopped: nothing is left to do
            let _ = self.api.close(&self.room, &self.session, &mids, &[]);
        }
        if plan.pull.is_empty() || !self.live(at) {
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
        if failed {
            self.retry_at = Some(Instant::now() + self.timing.retry);
        }
        Ok(())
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
            let total = self.read_stats().received;
            self.command(json!({"t": "call.beat"}));
            if total > self.reported {
                self.command(json!({"t": "call.usage", "bytes": total - self.reported}));
            }
            self.reported = total;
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
        (self.retry_at, self.usage_at, self.stats_at, self.reported) = (None, None, None, 0);
        *self.shared.stats.lock().unwrap_or_else(|e| e.into_inner()) = Stats::default();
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
    }

    fn start(join_delay: Duration, leave_status: u16, deny: bool) -> T {
        let srv = server(join_delay, leave_status);
        let log = Log::default();
        let on: Arc<Mutex<Option<Box<dyn Fn(Ev) + Send + Sync>>>> = Arc::new(Mutex::new(None));
        let stats = Arc::new(Mutex::new(Stats::default()));
        let (l, o, s) = (log.clone(), on.clone(), stats.clone());
        let media: NewMedia = Box::new(move || Box::new(Fake { log: l.clone(), deny, on: o.clone(), stats: s.clone() }));
        let timing = Timing { usage: Duration::from_millis(400), retry: Duration::from_millis(300), stats: Duration::from_millis(100) };
        let h = spawn(Http { person: Person::for_test(&srv.base, "tok") }, media, timing, || {});
        h.me("me@x.test");
        T { srv, h, log, on, stats }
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
        *t.stats.lock().unwrap() = Stats { received: 5000, inbound: vec![Inbound { mid: "1".into(), bytes: 5000, packets: 60, level: 0.3, ..Default::default() }] };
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
        let media: NewMedia = Box::new(move || Box::new(Fake { log: l.clone(), deny: false, on: Arc::new(Mutex::new(None)), stats: Arc::new(Mutex::new(Stats::default())) }));
        let h = spawn(Http { person: Person::for_test(&srv.base, "tok") }, media, Timing::default(), || {});
        h.join("room1", "Sala", "main", true);
        assert!(wait_view(&h, 5, |v| v.error == Some(CallError::Failed)));
        assert!(srv.wait(5, |r| r.iter().any(|r| step(r) == "leave" && r.body == json!({"session": "s2"}))));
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
