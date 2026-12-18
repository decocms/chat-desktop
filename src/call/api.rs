//! The room's call routes as the person (web/features/call/callApi.ts → decocms/chat src/api.ts `/api/books/:id/call/*`,
//! src/calls.ts): the WebRTC negotiation with the SFU goes through the Worker, which holds the SFU's secret. Every call
//! takes its token from person.rs's one store (a 401 renews and retries once). The call's commands (`call.mute`,
//! `call.beat`, `call.usage`, `call.leave`) are `room.command`s over `POST /api/rpc`, and `call.get` reads the call.

use anyhow::{Result, anyhow, bail};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::person::{Person, url_encode};

/// A track of the SFU's answer (src/calls.ts CallSfuResult.tracks[]).
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SfuTrack {
    #[serde(default)]
    pub mid: Option<String>,
    #[serde(default)]
    pub track_name: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub error_code: Option<String>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Description {
    #[serde(rename = "type")]
    pub kind: String,
    pub sdp: String,
}

/// What the SFU answers to a tracks request (shared/schemas.ts CallSfuResult; every field may be null).
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SfuResult {
    #[serde(default)]
    pub session_description: Option<Description>,
    #[serde(default)]
    pub requires_immediate_renegotiation: Option<bool>,
    #[serde(default)]
    pub tracks: Option<Vec<SfuTrack>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tracks {
    Sfu(SfuResult),
    /// 409: a screen share refused, the month's traffic budget is spent (never for the mic).
    Limit,
}

/// The call's server side, as session.ts uses it. A trait so the state machine (hub.rs) is tested against a loopback
/// stand-in of the routes, the same `Http` the app uses.
pub trait Api: Clone + Send + 'static {
    /// A new SFU session in the room's call: its id. `thread`: the thread open now (the server no longer uses it).
    fn join(&mut self, room: &str, thread: &str, record: bool) -> Result<String>;
    /// Push my tracks (with `offer`) and/or pull others'.
    fn tracks(&mut self, room: &str, body: Value) -> Result<Tracks>;
    /// My answer to an offer the SFU made (a pull's renegotiation).
    fn answer(&mut self, room: &str, session: &str, sdp: &str) -> Result<()>;
    fn close(&mut self, room: &str, session: &str, mids: &[String], names: &[String]) -> Result<()>;
    /// Hang up: this session leaves the room's call (another of mine stays).
    fn leave(&mut self, room: &str, session: &str) -> Result<()>;
    /// A `room.command` of the call (`call.mute`, `call.beat`, `call.usage`, `call.leave`).
    fn command(&mut self, room: &str, cmd: Value) -> Result<()>;
    /// `call.get`: the room's call now (its `call` event).
    fn get(&mut self, room: &str) -> Result<Value>;
    /// A DM's call rings me: no (the ring stops; the caller stays in the call until they hang up).
    fn decline(&mut self, room: &str) -> Result<()>;
}

/// The routes over HTTP as the person.
#[derive(Clone)]
pub struct Http {
    pub person: Person,
}

impl Http {
    fn post(&mut self, room: &str, step: &str, body: Value) -> Result<(u16, Value)> {
        self.person.api_post_status(&format!("/api/books/{}/call/{step}", url_encode(room)), body)
    }

    fn ok(&mut self, room: &str, step: &str, body: Value) -> Result<Value> {
        match self.post(room, step, body)? {
            (s, v) if (200..300).contains(&s) => Ok(v),
            // the route's {error} (403 not a member, 404 calls off, 429 rate limit, 502 the SFU), never a token
            (s, v) => bail!("call {step} {s}{}", v["error"].as_str().map(|e| format!(": {e}")).unwrap_or_default()),
        }
    }
}

impl Api for Http {
    fn join(&mut self, room: &str, thread: &str, record: bool) -> Result<String> {
        let path = format!("/api/books/{}/call/join?thread={}&norec={}", url_encode(room), url_encode(thread), if record { "0" } else { "1" });
        let (s, v) = self.person.api_post_status(&path, json!({}))?;
        if !(200..300).contains(&s) {
            bail!("call join {s}{}", v["error"].as_str().map(|e| format!(": {e}")).unwrap_or_default());
        }
        v["session"].as_str().filter(|s| !s.is_empty()).map(String::from).ok_or_else(|| anyhow!("call join: no session"))
    }

    fn tracks(&mut self, room: &str, body: Value) -> Result<Tracks> {
        match self.post(room, "tracks", body)? {
            (409, _) => Ok(Tracks::Limit),
            (s, v) if (200..300).contains(&s) => Ok(Tracks::Sfu(serde_json::from_value(v)?)),
            (s, v) => bail!("call tracks {s}{}", v["error"].as_str().map(|e| format!(": {e}")).unwrap_or_default()),
        }
    }

    fn answer(&mut self, room: &str, session: &str, sdp: &str) -> Result<()> {
        self.ok(room, "answer", json!({"session": session, "answer": {"type": "answer", "sdp": sdp}})).map(drop)
    }

    fn close(&mut self, room: &str, session: &str, mids: &[String], names: &[String]) -> Result<()> {
        self.ok(room, "close", json!({"session": session, "mids": mids, "names": names})).map(drop)
    }

    fn leave(&mut self, room: &str, session: &str) -> Result<()> {
        self.ok(room, "leave", json!({"session": session})).map(drop)
    }

    fn command(&mut self, room: &str, cmd: Value) -> Result<()> {
        self.person.command(room, cmd).map(drop)
    }

    fn get(&mut self, room: &str) -> Result<Value> {
        self.person.rpc("call.get", json!({"room": room}))
    }

    fn decline(&mut self, room: &str) -> Result<()> {
        self.ok(room, "decline", json!({})).map(drop)
    }
}
