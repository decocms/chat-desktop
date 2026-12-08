//! A room's call (join and leave, two-way audio, mute, shared screens: the others' and mine), as the web's web/features/call (session.ts, hub.ts,
//! callApi.ts) against the same server: the Cloudflare Realtime SFU behind decocms/chat's `/api/books/:id/call/*`
//! routes (src/calls.ts), who is in the call from the room's `call` event (`/realtime` live, `call.get`, `room.get`),
//! and the call's commands (`call.mute`, `call.beat` every 30 s, `call.usage`, `call.leave`) as `room.command`.
//!
//! - this file: what is always built (no libwebrtc): the `call` event read leniently, the view the UI draws, the web's
//!   `planTracks` and `withDtx`, who may join (`/api/me` flags `calls`, or `DECO_CALLS=1` in a scripted run), and a
//!   DM's call ringing you (ring.ts);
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
    })
}

/// `room.get`'s state: its `call` (present only when the server has calls on: the web's `callReady`).
pub fn from_state(state: &Value) -> Option<RoomCall> {
    let call = state.get("call")?;
    let mut ev = serde_json::Map::new();
    ev.insert("call".into(), call.clone());
    parse_event(&Value::Object(ev))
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

/// May this person use calls in this app? `/api/me`'s `flags.calls` (decocms/chat src/flags.ts, off by default; a
/// server without the flag = off), or `DECO_CALLS=1` in a scripted run (the repo's rule: `DECO_*` is for scripts).
pub fn allowed(me: &Value, scripted: bool) -> bool {
    me["flags"]["calls"] == Value::Bool(true) || (scripted && std::env::var("DECO_CALLS").as_deref() == Ok("1"))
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
    use super::*;
    use serde_json::json;

    fn peer(email: &str, session: &str, tracks: &[&str]) -> CallPeer {
        CallPeer { email: email.into(), session: session.into(), tracks: tracks.iter().map(|s| s.to_string()).collect(), ..Default::default() }
    }

    #[test]
    fn reads_the_call_event_leniently() {
        let e = json!({"t": "call", "call": [
            {"email": "ana@x.test", "session": "s1", "tracks": ["mic"], "muted": true, "beat": 1.7e12},
            {"email": "gravador-abc@call-recorder.invalid", "session": "s2", "tracks": ["mic"]},
            {"email": "bia@x.test", "session": "s3"},
            {"email": "", "session": "s4"},
            {"session": "s5"},
            "nonsense",
            {"email": "ana@x.test", "session": "s6", "tracks": []}
        ], "thread": "call", "noRecord": true, "ring": {"from": "a", "to": "b", "until": 1}, "extra": 1});
        let c = parse_event(&e).unwrap();
        assert_eq!(c.peers.len(), 4, "the two without email/session and the string are left out");
        assert!(c.peers[0].muted() && c.peers[0].beat == Some(1.7e12));
        assert!(!c.peers[2].muted() && c.peers[2].tracks.is_empty(), "tracks and muted default");
        assert_eq!(c.thread.as_deref(), Some("call"));
        assert!(c.no_record);
        // people: the recorder out, ana once (her newer session too is the same person)
        let people: Vec<&str> = c.people().iter().map(|p| p.email.as_str()).collect();
        assert_eq!(people, ["ana@x.test", "bia@x.test"]);
        // not a call event, or no list
        assert!(parse_event(&json!({"t": "online", "online": []})).is_none());
        assert!(parse_event(&json!({"t": "call"})).is_none());
        assert!(parse_event(&json!({"t": "call", "call": {}})).is_none());
        // an empty call: no one in it
        assert!(parse_event(&json!({"t": "call", "call": []})).unwrap().people().is_empty());
        // call.get's answer carries t; a room.get state's field has the list only
        assert_eq!(from_state(&json!({"t": "state", "call": [{"email": "a@x", "session": "s"}]})).unwrap().peers.len(), 1);
        assert!(from_state(&json!({"t": "state"})).is_none(), "no field = calls are off on that server");
    }

    #[test]
    fn plans_tracks_as_the_web() {
        let peers = vec![peer("me@x", "me", &["mic"]), peer("a@x", "a", &["mic", "screen", "screenaudio", "cam"]), peer("b@x", "b", &["mic", "screen"])];
        // everything (screen_from undefined), mine never
        let all = plan_tracks(&peers, "me", [], None, true);
        let keys: Vec<String> = all.pull.iter().map(Wanted::key).collect();
        assert_eq!(keys, ["a/mic", "a/screen", "a/screenaudio", "a/cam", "b/mic", "b/screen"]);
        // phase 1 (a hidden tab's plan): voices and a shared screen's sound, no picture, no cameras
        let audio = plan_tracks(&peers, "me", [], Some(None), false);
        let keys: Vec<String> = audio.pull.iter().map(Wanted::key).collect();
        assert_eq!(keys, ["a/mic", "a/screenaudio", "b/mic"]);
        // one chosen screen: its picture and sound only
        let chosen = plan_tracks(&peers, "me", [], Some(Some("b")), true);
        let keys: Vec<String> = chosen.pull.iter().map(Wanted::key).collect();
        assert_eq!(keys, ["a/mic", "a/cam", "b/mic", "b/screen"]);
        // what is received already is not pulled again; what is gone is dropped
        let pulled = ["a/mic".to_string(), "c/mic".to_string()];
        let p = plan_tracks(&peers, "me", pulled.iter(), Some(None), false);
        assert_eq!(p.pull.iter().map(Wanted::key).collect::<Vec<_>>(), ["a/screenaudio", "b/mic"]);
        assert_eq!(p.drop, ["c/mic"]);
        // a peer listed twice (one track listed twice) is pulled once
        let dup = vec![peer("a@x", "a", &["mic", "mic"])];
        assert_eq!(plan_tracks(&dup, "me", [], Some(None), false).pull.len(), 1);
    }

    #[test]
    fn dtx_is_asked_on_opus_lines_only() {
        let sdp = "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111 63\r\na=rtpmap:111 opus/48000/2\r\na=fmtp:111 minptime=10;useinbandfec=1\r\na=fmtp:63 111/111\r\na=fmtp:112 useinbandfec=1;usedtx=1\r\n";
        let out = with_dtx(sdp);
        assert!(out.contains("a=fmtp:111 minptime=10;useinbandfec=1;usedtx=1\r\n"));
        assert!(out.contains("a=fmtp:63 111/111\r\n"), "red's line has no useinbandfec: untouched");
        assert!(out.contains("a=fmtp:112 useinbandfec=1;usedtx=1\r\n") && !out.contains("usedtx=1;usedtx=1"), "already asked: once");
        assert_eq!(out.len(), sdp.len() + ";usedtx=1".len());
        // plain \n endings and a last line without one
        assert_eq!(with_dtx("a=fmtp:111 useinbandfec=1\nx"), "a=fmtp:111 useinbandfec=1;usedtx=1\nx");
        assert_eq!(with_dtx("a=fmtp:111 useinbandfec=1"), "a=fmtp:111 useinbandfec=1;usedtx=1");
        assert_eq!(with_dtx("a=fmtp:x1 useinbandfec=1"), "a=fmtp:x1 useinbandfec=1", "not a payload type");
    }

    #[test]
    fn rings_as_the_web() {
        let now = 1_000_000;
        let mut ring = None;
        ring_notice(&mut ring, &json!({"t": "ring", "book": "dm1", "from": "bia@x.test", "until": now + 30_000, "name": "Bia", "avatar": 3}), now);
        assert_eq!(ring, Some(Ring { book: "dm1".into(), from: "bia@x.test".into(), name: "Bia".into(), until: now + 30_000 }));
        // the newest wins; no name: the email's
        ring_notice(&mut ring, &json!({"t": "ring", "book": "dm2", "from": "caio@x.test", "until": now + 30_000, "avatar": null}), now);
        assert_eq!((ring.as_ref().unwrap().book.as_str(), ring.as_ref().unwrap().name.as_str()), ("dm2", "caio"));
        // another room's stop leaves it; its own ends it
        ring_notice(&mut ring, &json!({"t": "ring", "book": "dm1"}), now);
        assert_eq!(ring.as_ref().unwrap().book, "dm2");
        ring_notice(&mut ring, &json!({"t": "ring", "book": "dm2"}), now);
        assert!(ring.is_none());
        // a ring whose time is over, or without one, starts nothing
        ring_notice(&mut ring, &json!({"t": "ring", "book": "dm3", "from": "a@x.test", "until": now}), now);
        ring_notice(&mut ring, &json!({"t": "ring", "book": "dm3", "from": "a@x.test"}), now);
        ring_notice(&mut ring, &json!({"t": "ring", "from": "a@x.test", "until": now + 1}), now);
        assert!(ring.is_none());
    }

    #[test]
    fn the_flag_comes_from_the_server() {
        assert!(allowed(&json!({"flags": {"calls": true, "dataflow": "wsme"}}), false));
        assert!(!allowed(&json!({"flags": {"dataflow": "wsme"}}), false), "a server without the flag: off");
        assert!(!allowed(&json!({"flags": {"calls": "yes"}}), false));
        assert!(!allowed(&json!({}), false));
    }
}
