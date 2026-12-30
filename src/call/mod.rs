//! A room's call (join and leave, two-way audio, mute, shared screens: the others' and mine), as the web's web/features/call (session.ts, hub.ts,
//! callApi.ts) against the same server: the Cloudflare Realtime SFU behind decocms/chat's `/api/books/:id/call/*`
//! routes (src/calls.ts), who is in the call from the room's `call` event (`/realtime` live, `call.get`, `room.get`),
//! and the call's commands (`call.mute`, `call.beat` every 30 s, `call.usage`, `call.leave`) as `room.command`.
//!
//! - this file: what is always built (no libwebrtc): the `call` event read leniently, the view the UI draws, the web's
//!   `planTracks` and `withDtx`, when the top bar offers a call (RoomScene `callIdle`, `start`), and a DM's call
//!   ringing you (ring.ts);
//! - `api.rs`: the call routes and commands as the person (person.rs: one token store, a 401 renewed and retried);
//! - `hub.rs`: the call of the app (one at a time, it outlives the room on screen) and its state machine, a port of
//!   session.ts's join/push/sync/leave, generic over the media engine so tests run it without libwebrtc;
//! - `media.rs` (cargo feature `calls`): that engine, LiveKit's `libwebrtc` crate (Google libwebrtc): one
//!   PeerConnection, the microphone through the platform audio device (AEC3/NS/AGC on), the others' voices played on
//!   the default output, the screen watched decoded to RGBA for the UI.
//!
//! Built without the feature, the app still reads the room's call (the top bar's green phone, "Na call · n") and a
//! join opens the room in the browser.

#![cfg_attr(not(feature = "calls"), allow(dead_code))]

pub mod api;
pub mod hub;
#[cfg(feature = "calls")]
pub mod media;

use serde::Deserialize;
use serde_json::Value;

/// The call's recorder (decocms/chat shared/call.ts): a browser in a container that joins as one more participant.
/// It is in the list, and it is not a person: nobody pulls its tracks, it does not count as company.
const RECORDER_DOMAIN: &str = "call-recorder.invalid";

pub fn is_recorder(email: &str) -> bool {
    email.ends_with(&format!("@{RECORDER_DOMAIN}"))
}

/// Someone in the room's call (shared/room.ts CallPeerSchema): their SFU session and the tracks they publish.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
pub struct CallPeer {
    pub email: String,
    pub session: String,
    #[serde(default)]
    pub tracks: Vec<String>,
    #[serde(default)]
    pub muted: Option<bool>,
    /// When this session last beat (ms); absent from an older page.
    #[serde(default)]
    pub beat: Option<f64>,
}

impl CallPeer {
    pub fn muted(&self) -> bool {
        self.muted == Some(true)
    }
}

/// A room's call as its `call` event says (shared/events.ts): who is in it, the call's thread, and whether it is
/// recorded. An empty `peers` = no call now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoomCall {
    pub peers: Vec<CallPeer>,
    pub thread: Option<String>,
    pub no_record: bool,
    /// This room's calls are recorded (`room.get`'s `callRecorded`, CALL_RECORD_ROOMS): the start button then offers
    /// "Call sem gravar" too. None = not said (a `call` event): the last word stays.
    pub recorded: Option<bool>,
    /// A DM's call: who said yes or no to its recording (Book.callConsent); None in a room (always recorded there).
    pub consent: Option<Consent>,
    /// The room turned its calls' live transcript off (`transcriptOff`, call.transcript).
    pub transcript_off: bool,
}

/// shared/room.ts CallConsentSchema: the DM's two people's answers to "Gravar esta call no Grain?", for this call.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Consent {
    #[serde(default)]
    pub yes: Vec<String>,
    #[serde(default)]
    pub no: Vec<String>,
}

/// What the stage's top bar says of the recording (CallStage.svelte's chain, in its order): `Gravando` (the recorder
/// is in the call), a DM's question (`Gravar` / `Não gravar`), a DM's no (`Esta call não vai ser gravada`), waiting for
/// the other's yes, a call started without the recorder ("Call sem gravar"), or a recorded room's call without the
/// recorder after its grace (`waited`): a warning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordMark {
    None,
    Recording,
    Ask,
    Declined,
    Waiting,
    NoRecord,
    Unrecorded,
}

/// How long a recorded room's call can be without its recorder before the warning shows (RECORDER_GRACE_MS).
pub const RECORDER_GRACE_MS: u64 = 45_000;

pub fn record_mark(c: &RoomCall, me: &str, waited: bool) -> RecordMark {
    let recording = c.peers.iter().any(|p| is_recorder(&p.email));
    let peers = c.people();
    let recorded = c.recorded == Some(true);
    // a DM's call is recorded only when both say yes: the stage asks, and says who is waited for
    let consent = c.consent.as_ref().filter(|_| recorded && !c.no_record);
    let consented = consent.is_none_or(|k| k.no.is_empty() && peers.iter().all(|p| k.yes.contains(&p.email)));
    if recording {
        RecordMark::Recording
    } else if consent.is_some_and(|k| k.no.is_empty() && !k.yes.iter().any(|e| e == me)) {
        RecordMark::Ask
    } else if consent.is_some_and(|k| !k.no.is_empty()) {
        RecordMark::Declined
    } else if consent.is_some() && !consented {
        RecordMark::Waiting
    } else if c.no_record && peers.len() > 1 {
        RecordMark::NoRecord
    } else if recorded && !c.no_record && waited && peers.len() > 1 && consented {
        RecordMark::Unrecorded
    } else {
        RecordMark::None
    }
}

impl RoomCall {
    /// The people in it (not the recorder), each once, in the order the room lists them.
    pub fn people(&self) -> Vec<&CallPeer> {
        let mut seen = std::collections::HashSet::new();
        self.peers.iter().filter(|p| !is_recorder(&p.email) && seen.insert(p.email.as_str())).collect()
    }
}

/// The `call` room event (`{t: "call", call: [...]}`), from `/realtime`'s `live`, `call.get` or a `room.get` state's
/// `call` field (the same shape, without `t`). Lenient like the web's schema check per peer: a peer without an email
/// or a session is left out; no `call` array at all = not a call event (None).
pub fn parse_event(v: &Value) -> Option<RoomCall> {
    if v.get("t").is_some_and(|t| t != "call") {
        return None;
    }
    let peers = v.get("call")?.as_array()?;
    Some(RoomCall {
        peers: peers
            .iter()
            .filter_map(|p| serde_json::from_value::<CallPeer>(p.clone()).ok())
            .filter(|p| !p.email.is_empty() && !p.session.is_empty())
            .collect(),
        thread: v.get("thread").and_then(Value::as_str).map(String::from),
        no_record: v.get("noRecord").and_then(Value::as_bool) == Some(true),
        recorded: None,
        consent: v.get("consent").and_then(|k| serde_json::from_value(k.clone()).ok()),
        transcript_off: v.get("transcriptOff").and_then(Value::as_bool) == Some(true),
    })
}

/// `room.get`'s state: its `call` (present only when the server has calls on: the web's `callReady`), whether the
/// call on was started without recording (`noRecord`) and whether the room's calls are recorded (`callRecorded`).
pub fn from_state(state: &Value) -> Option<RoomCall> {
    let call = state.get("call")?;
    let mut ev = serde_json::Map::new();
    ev.insert("call".into(), call.clone());
    for k in ["noRecord", "consent", "transcriptOff"] {
        if let Some(n) = state.get(k) {
            ev.insert(k.into(), n.clone());
        }
    }
    let mut c = parse_event(&Value::Object(ev))?;
    c.recorded = Some(state.get("callRecorded").and_then(Value::as_bool) == Some(true));
    Some(c)
}

/// The top bar's call button (RoomScene `callIdle`, RoomHeader): "Iniciar chamada" while the room has calls (its
/// state has a `call`), nobody but the recorder is in it and the app is not in (or joining) this room's call. With
/// the room's calls recorded it is a menu with "Call sem gravar" too (`onstartcallplain`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Hidden,
    Call,
    /// Iniciar chamada and Call sem gravar.
    Menu,
}

pub fn start(call: Option<&RoomCall>, in_this_call: bool) -> Start {
    match call {
        Some(c) if c.people().is_empty() && !in_this_call => {
            if c.recorded == Some(true) {
                Start::Menu
            } else {
                Start::Call
            }
        }
        _ => Start::Hidden,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Joining,
    In,
}

/// Why the last call ended or failed (session.ts CallView.error), shown until dismissed or the next join.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallError {
    /// The microphone could not be used (the permission was denied, or there is none).
    Mic,
    /// A step of the negotiation failed.
    Failed,
    /// The room no longer lists this session (the connection dropped, or another device of yours joined).
    Dropped,
}

/// Why my screen share stopped or did not start (session.ts `notice` and `limit`), shown until closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShareNotice {
    /// Nobody else is in the call: nobody to see it.
    Alone,
    /// It did not change for 10 minutes: stopped by itself.
    Idle,
    /// The month's screen traffic budget is spent (the route's 409).
    Limit,
    /// The screen could not be captured (macOS: Screen Recording not allowed; the picker closed; the source went away).
    Refused,
}

/// A screen received now: whose, and the transceiver it comes on (each decoded frame carries that mid).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Screen {
    pub email: String,
    pub mid: String,
}

/// What the UI draws of the app's call (session.ts CallView: audio, and the others' screens).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CallView {
    pub phase: Phase,
    /// The room of the call, and where it is for the panel (the room's title, or the person of a DM).
    pub room: String,
    pub title: String,
    pub muted: bool,
    pub error: Option<CallError>,
    /// The connection to the SFU is down and libwebrtc is trying again (ICE disconnected).
    pub reconnecting: bool,
    /// How many other people are in the call (not you, not the recorder).
    pub others: usize,
    /// The people in it, for the panel's faces (you too).
    pub people: Vec<String>,
    /// Who shares a screen now (emails, each once, in the room's order; not this session).
    pub sharers: Vec<String>,
    /// Whose screen to receive (session.ts `watching`; "" = the first that shares), while the screen pane is on show.
    /// None: no picture (the web's hidden tab), a shared screen's sound still comes.
    pub watching: Option<String>,
    /// The screen received now (one at a time, as the web, to spare traffic).
    pub screen: Option<Screen>,
    /// I share my screen now.
    pub sharing: bool,
    pub notice: Option<ShareNotice>,
    /// Who is speaking now (emails, mine too: session.ts `speaking`), for the green ring on their face.
    pub speaking: Vec<String>,
    /// Whom I silenced for me only (session.ts `silenced`: "Silenciar pra mim"); their mic stays on for the others.
    pub silenced: Vec<String>,
}

impl CallView {
    pub fn active(&self) -> bool {
        self.phase != Phase::Idle
    }
}

/// A track to receive: whose session, which name ("mic", "screenaudio"…).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub session: String,
    pub name: String,
}

impl Wanted {
    pub fn key(&self) -> String {
        format!("{}/{}", self.session, self.name)
    }
}

/// What to start receiving and what to stop (session.ts planTracks), in the web's order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub pull: Vec<Wanted>,
    /// Keys (`session/name`) received now and no longer wanted.
    pub drop: Vec<String>,
}

/// session.ts `planTracks`, line by line. `screen_from`: None = every screen (the web's `undefined`); Some(None) =
/// no screen, but a shared screen's sound still comes (a hidden tab; here: the screen pane not on show); Some(Some(s))
/// = only session `s`'s screen. `cams`: receive cameras.
pub fn plan_tracks<'a>(peers: &[CallPeer], my_session: &str, pulled: impl IntoIterator<Item = &'a String>, screen_from: Option<Option<&str>>, cams: bool) -> Plan {
    let mut wanted: Vec<Wanted> = vec![];
    for peer in peers.iter().filter(|p| p.session != my_session) {
        for name in &peer.tracks {
            let screenish = name == "screen" || name == "screenaudio";
            if screenish && let Some(from) = screen_from {
                if (name == "screen" || from.is_some()) && Some(peer.session.as_str()) != from {
                    continue;
                }
            }
            if name == "cam" && !cams {
                continue;
            }
            let w = Wanted { session: peer.session.clone(), name: name.clone() };
            if !wanted.iter().any(|x| x.key() == w.key()) {
                wanted.push(w);
            }
        }
    }
    let have: Vec<&String> = pulled.into_iter().collect();
    Plan {
        pull: wanted.iter().filter(|w| !have.iter().any(|h| **h == w.key())).cloned().collect(),
        drop: have.into_iter().filter(|h| !wanted.iter().any(|w| &w.key() == *h)).cloned().collect(),
    }
}

/// session.ts `withDtx`: Opus stops sending in silence (DTX) when the other side's description asks for it; this adds
/// the ask (`;usedtx=1`) to each Opus fmtp line (`useinbandfec=1`) without it. Line endings are kept.
pub fn with_dtx(sdp: &str) -> String {
    let mut out = String::with_capacity(sdp.len() + 32);
    for line in sdp.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        let end = &line[body.len()..];
        let dtx = body.strip_prefix("a=fmtp:").and_then(|rest| {
            let (pt, params) = rest.split_once(' ')?;
            (!pt.is_empty() && pt.bytes().all(|b| b.is_ascii_digit()) && params.contains("useinbandfec=1") && !params.contains("usedtx")).then_some(())
        });
        out.push_str(body);
        if dtx.is_some() {
            out.push_str(";usedtx=1");
        }
        out.push_str(end);
    }
    out
}

/// CallLine.svelte: the line of a call that is on shows "Entrar na call" while people are in it and `me` is not.
pub fn line_join(call: &RoomCall, me: &str) -> bool {
    let people = call.people();
    !people.is_empty() && !people.iter().any(|p| p.email.eq_ignore_ascii_case(me))
}

/// The app can join a call itself (built with the `calls` feature); without it a join opens the room in the browser.
pub const NATIVE: bool = cfg!(feature = "calls");

/// What this computer can share (media.rs; blocking: the screens and windows are listed): none without the engine.
pub fn share_sources() -> Vec<hub::ShareSource> {
    #[cfg(feature = "calls")]
    return media::share_sources();
    #[cfg(not(feature = "calls"))]
    vec![]
}

/// A microphone or an audio output of this computer (devices.ts `AudioDevice`): the audio device's id and its name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioDevice {
    pub id: String,
    pub label: String,
}

/// The microphones and the outputs the call can use (devices.ts `audioDevices`), each once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioDevices {
    pub inputs: Vec<AudioDevice>,
    pub outputs: Vec<AudioDevice>,
}

/// What this computer has (media.rs; the audio device is open while in a call): nothing without the engine.
pub fn audio_devices() -> AudioDevices {
    #[cfg(feature = "calls")]
    return media::audio_devices();
    #[cfg(not(feature = "calls"))]
    AudioDevices::default()
}

/// The device to use (devices.ts `chosenDevice`): the one wanted while it is plugged in, else the system's ("").
pub fn chosen_device(devices: &[AudioDevice], wanted: &str) -> String {
    if devices.iter().any(|d| d.id == wanted) { wanted.to_string() } else { String::new() }
}

/// The microphone and the output the person chose on this computer ("" = Padrão do sistema), devices.ts's
/// `vb-call-mic` / `vb-call-speaker`: kept in the app's data folder (call-devices.json).
#[derive(serde::Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct DevicePrefs {
    pub mic: String,
    pub speaker: String,
}

impl DevicePrefs {
    fn path() -> Option<std::path::PathBuf> {
        Some(dirs::data_dir()?.join("deco-chat-desktop").join("call-devices.json"))
    }

    pub fn load() -> Self {
        Self::path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Without a data folder the choice lasts until the app quits (devices.ts: no storage).
    pub fn store(&self) {
        if let Some(p) = Self::path() {
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(p, serde_json::to_vec(self).unwrap_or_default());
        }
    }
}

/// The microphone's level for the meter, 0 to 100, from its level 0 to 1 (session.ts measure: (20·log10 + 50)·2).
pub fn meter(level: f64) -> f32 {
    ((20.0 * level.max(1e-6).log10() + 50.0) * 2.0).clamp(0.0, 100.0) as f32
}

/// layout.ts: the gap between tiles, the most columns and rows before the grid scrolls; every tile is 16:9.
const GRID_GAP: f32 = 8.0;
const GRID_MAX: usize = 4;

/// layout.ts `callTileSize`: each tile's size (16:9) in `columns` × `rows` over `width` × `height`.
pub fn tile_size(columns: usize, rows: usize, width: f32, height: f32) -> [f32; 2] {
    let (c, r) = (columns.max(1) as f32, rows.max(1) as f32);
    let w = ((width - GRID_GAP * (c - 1.0)) / c).max(0.0);
    let h = ((height - GRID_GAP * (r - 1.0)) / r).max(0.0);
    let tile = w.min(h * 16.0 / 9.0);
    [tile, tile * 9.0 / 16.0]
}

/// layout.ts `callGrid`: the columns that give each of `count` tiles the most room (a near tie goes to more
/// columns), and the rows. Past 4 × 4 the tiles keep a column's width (the stage scrolls).
pub fn grid(count: usize, width: f32, height: f32) -> (usize, usize) {
    let people = count.max(1);
    let first = people.div_ceil(GRID_MAX).min(people.min(GRID_MAX));
    let (mut columns, mut best) = (1, -1.0f32);
    for c in first..=people.min(GRID_MAX) {
        let size = tile_size(c, people.div_ceil(c), width, height)[0];
        if size >= best * 0.93 {
            (best, columns) = (size, c);
        }
    }
    (columns, people.div_ceil(columns))
}

/// layout.ts `callColors`: each person's colour (0–5, the tokens call-1…6) in this call: their own (FNV-1a of the
/// email, mixed), or the next one free, so two people share a colour only past six.
pub fn call_colors(emails: &[String]) -> Vec<usize> {
    let own = |email: &str| -> usize {
        let mut h: u32 = 2166136261;
        for c in email.encode_utf16() {
            h = (h ^ c as u32).wrapping_mul(16777619);
        }
        h = (h ^ (h >> 16)).wrapping_mul(0x45d9f3b);
        ((h ^ (h >> 16)) % 6) as usize
    };
    let mut taken: Vec<usize> = vec![];
    emails
        .iter()
        .map(|e| {
            let mut i = own(e);
            for _ in 0..6 {
                if !taken.contains(&i) {
                    break;
                }
                i = (i + 1) % 6;
            }
            taken.push(i);
            if taken.len() >= 6 {
                taken.clear();
            }
            i
        })
        .collect()
}

/// A DM's call ringing me (web/features/call/ring.ts `IncomingRing`), from `/realtime`'s `ring` notice (decocms/chat
/// src/book.ts ringStart: the server rings the other person by itself when a DM's call starts, for RING_MS = 30 s).
#[derive(Clone, Debug, PartialEq)]
pub struct Ring {
    pub book: String,
    pub from: String,
    /// The caller's name (the email's name when the notice has none).
    pub name: String,
    /// When it stops ringing (ms).
    pub until: i64,
}

/// The ring's chime again while it rings (ring.ts RING_REPEAT_MS).
pub const RING_REPEAT: std::time::Duration = std::time::Duration::from_secs(3);

/// ring.ts `ringNotice`: a notice with `from` and an `until` still ahead starts a ring (one at a time, the newest
/// wins); any other notice is that room's ring stopping (declined, answered, hung up, out of time), and only its.
pub fn ring_notice(ring: &mut Option<Ring>, notice: &Value, now_ms: i64) {
    let book = notice["book"].as_str().unwrap_or("");
    let from = notice["from"].as_str().filter(|f| !f.is_empty());
    let until = notice["until"].as_f64().map(|u| u as i64).filter(|u| *u > now_ms);
    match (from, until) {
        (Some(from), Some(until)) if !book.is_empty() => {
            let name = notice["name"].as_str().filter(|n| !n.is_empty()).unwrap_or_else(|| from.split('@').next().unwrap_or(from));
            *ring = Some(Ring { book: book.into(), from: from.into(), name: name.into(), until });
        }
        _ if ring.as_ref().is_some_and(|r| r.book == book) => *ring = None,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_recording_mark_is_the_webs() {
        use super::*;
        let p = |e: &str| CallPeer { email: e.into(), session: e.into(), ..Default::default() };
        let two = vec![p("me@x.test"), p("ana@x.test")];
        // a room: the recorder in = Gravando; without it, the warning only after the grace and with two people
        let mut c = RoomCall { peers: two.clone(), recorded: Some(true), ..Default::default() };
        assert_eq!(record_mark(&c, "me@x.test", false), RecordMark::None);
        assert_eq!(record_mark(&c, "me@x.test", true), RecordMark::Unrecorded);
        c.peers.push(p("rec@call-recorder.invalid"));
        assert_eq!(record_mark(&c, "me@x.test", true), RecordMark::Recording);
        // Call sem gravar
        let c = RoomCall { peers: two.clone(), recorded: Some(true), no_record: true, ..Default::default() };
        assert_eq!(record_mark(&c, "me@x.test", true), RecordMark::NoRecord);
        // a DM: asks me; my yes waits for Ana; a no declines
        let mut c = RoomCall { peers: two.clone(), recorded: Some(true), consent: Some(Consent::default()), ..Default::default() };
        assert_eq!(record_mark(&c, "me@x.test", true), RecordMark::Ask);
        c.consent = Some(Consent { yes: vec!["me@x.test".into()], no: vec![] });
        assert_eq!(record_mark(&c, "me@x.test", true), RecordMark::Waiting);
        c.consent = Some(Consent { yes: vec![], no: vec!["ana@x.test".into()] });
        assert_eq!(record_mark(&c, "me@x.test", true), RecordMark::Declined);
        // both said yes, no recorder yet: the warning after the grace
        c.consent = Some(Consent { yes: vec!["me@x.test".into(), "ana@x.test".into()], no: vec![] });
        assert_eq!(record_mark(&c, "me@x.test", true), RecordMark::Unrecorded);
        // the event carries consent and transcriptOff
        let e = parse_event(&serde_json::json!({"t": "call", "call": [], "consent": {"yes": ["a@x"], "no": []}, "transcriptOff": true})).unwrap();
        assert_eq!(e.consent.unwrap().yes, vec!["a@x".to_string()]);
        assert!(e.transcript_off);
    }

    #[test]
    fn the_grid_is_the_webs() {
        // one fills the stage; two side by side on a wide stage, stacked on a tall one; then 2 × 2, 3 × 3
        assert_eq!(grid(1, 800.0, 450.0), (1, 1));
        assert_eq!(grid(2, 800.0, 450.0), (2, 1));
        assert_eq!(grid(2, 300.0, 600.0), (1, 2));
        assert_eq!(grid(4, 800.0, 450.0), (2, 2));
        assert_eq!(grid(9, 800.0, 450.0), (3, 3));
        assert_eq!(tile_size(1, 1, 800.0, 450.0), [800.0, 450.0]);
    }

    #[test]
    fn two_people_never_share_a_colour() {
        let e: Vec<String> = (0..6).map(|i| format!("p{i}@x.test")).collect();
        let mut c = call_colors(&e);
        c.sort();
        assert_eq!(c, vec![0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_device_unplugged_falls_back_to_the_system() {
        let list = vec![AudioDevice { id: "usb".into(), label: "USB".into() }];
        assert_eq!(chosen_device(&list, "usb"), "usb");
        assert_eq!(chosen_device(&list, "gone"), "");
        assert_eq!(chosen_device(&list, ""), "");
    }

    #[test]
    fn the_meter_is_empty_in_silence_and_full_when_loud() {
        assert_eq!(meter(0.0), 0.0);
        assert_eq!(meter(1.0), 100.0);
        assert!(meter(0.05) > 30.0 && meter(0.05) < 60.0);
    }

    use super::*;
    use serde_json::json;

    fn peer(email: &str) -> CallPeer {
        CallPeer { email: email.into(), session: format!("s-{email}"), tracks: vec!["mic".into()], ..Default::default() }
    }

    #[test]
    fn start_button_as_the_web() {
        // no `call` in the room's state: the server has no calls, no button
        assert_eq!(start(None, false), Start::Hidden);
        // an empty call: Iniciar chamada; recorded rooms add Call sem gravar
        let empty = RoomCall::default();
        assert_eq!(start(Some(&empty), false), Start::Call);
        let rec = RoomCall { recorded: Some(true), ..Default::default() };
        assert_eq!(start(Some(&rec), false), Start::Menu);
        // the recorder alone is not company: still idle
        let rec_only = RoomCall { peers: vec![peer("rec@call-recorder.invalid")], recorded: Some(true), ..Default::default() };
        assert_eq!(start(Some(&rec_only), false), Start::Menu);
        // people in it, or the app joining this room's call: the green phone / the panel have it
        let on = RoomCall { peers: vec![peer("ana@x.test")], ..Default::default() };
        assert_eq!(start(Some(&on), false), Start::Hidden);
        assert_eq!(start(Some(&empty), true), Start::Hidden);
    }

    #[test]
    fn state_says_recorded_and_no_record() {
        let c = from_state(&json!({"call": [], "callRecorded": true})).unwrap();
        assert_eq!(c.recorded, Some(true));
        assert!(!c.no_record);
        let c = from_state(&json!({"call": [{"email": "a@x.test", "session": "s"}], "noRecord": true})).unwrap();
        assert_eq!(c.recorded, Some(false));
        assert!(c.no_record);
        assert!(from_state(&json!({"members": []})).is_none());
        // a `call` event says nothing of the room's recording
        assert_eq!(parse_event(&json!({"t": "call", "call": []})).unwrap().recorded, None);
    }

    #[test]
    fn line_join_while_on_and_not_in_it() {
        let on = RoomCall { peers: vec![peer("ana@x.test"), peer("rec@call-recorder.invalid")], ..Default::default() };
        assert!(line_join(&on, "me@x.test"));
        assert!(!line_join(&on, "ana@x.test"));
        assert!(!line_join(&RoomCall { peers: vec![peer("rec@call-recorder.invalid")], ..Default::default() }, "me@x.test"));
    }

    #[test]
    fn ring_state() {
        let mut ring = None;
        // a notice with `from` and an `until` ahead rings
        ring_notice(&mut ring, &json!({"book": "dm1", "from": "ana@x.test", "until": 2000}), 1000);
        assert_eq!(ring, Some(Ring { book: "dm1".into(), from: "ana@x.test".into(), name: "ana".into(), until: 2000 }));
        // another room's stop leaves it
        ring_notice(&mut ring, &json!({"book": "dm2"}), 1000);
        assert!(ring.is_some());
        // the newest ring wins, with its name
        ring_notice(&mut ring, &json!({"book": "dm2", "from": "bia@x.test", "name": "Bia", "until": 3000}), 1000);
        assert_eq!(ring.as_ref().map(|r| (r.book.as_str(), r.name.as_str())), Some(("dm2", "Bia")));
        // a ring already out of time is that room's stop
        ring_notice(&mut ring, &json!({"book": "dm2", "from": "bia@x.test", "until": 900}), 1000);
        assert!(ring.is_none());
        // no book: nothing
        ring_notice(&mut ring, &json!({"from": "ana@x.test", "until": 5000}), 1000);
        assert!(ring.is_none());
    }
}
