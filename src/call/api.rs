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

#[cfg(test)]
pub mod mock {
    //! A loopback stand-in for the call routes and `/api/rpc` (one answer per connection), recording what came.
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use serde_json::{Value, json};

    #[derive(Clone, Debug)]
    pub struct Req {
        pub method: String,
        pub path: String,
        pub auth: String,
        pub body: Value,
    }

    pub type Answer = Box<dyn Fn(&Req) -> (u16, Value) + Send + Sync>;

    pub struct Server {
        pub base: String,
        pub log: Arc<Mutex<Vec<Req>>>,
    }

    impl Server {
        pub fn reqs(&self) -> Vec<Req> {
            self.log.lock().unwrap().clone()
        }

        /// The steps (`join`, `tracks`, …, `rpc:call.mute`) in the order they came.
        pub fn steps(&self) -> Vec<String> {
            self.reqs().iter().map(step).collect()
        }

        /// Waits (bounded) until `pred` holds over the log; false on timeout.
        pub fn wait(&self, secs: u64, pred: impl Fn(&[Req]) -> bool) -> bool {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
            while std::time::Instant::now() < end {
                if pred(&self.reqs()) {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            eprintln!("TIMEOUT: the mock server never saw what the test waited for: {:?}", self.steps());
            false
        }
    }

    /// `call/join?…` → `join`; `/api/rpc` → `rpc:<method>` (a room.command: `rpc:<command t>`).
    pub fn step(r: &Req) -> String {
        if r.path == "/api/rpc" {
            let m = r.body["method"].as_str().unwrap_or("");
            return match m {
                "room.command" => format!("rpc:{}", r.body["params"]["command"]["t"].as_str().unwrap_or("")),
                _ => format!("rpc:{m}"),
            };
        }
        r.path.split("/call/").nth(1).unwrap_or(&r.path).split('?').next().unwrap_or("").to_string()
    }

    pub fn serve(answer: Answer) -> Server {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let log = Arc::new(Mutex::new(vec![]));
        let seen = log.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let mut w = s.try_clone().unwrap();
                let mut r = BufReader::new(s);
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 {
                    continue;
                }
                let method = line.split_whitespace().next().unwrap_or("").to_string();
                let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
                let (mut auth, mut len) = (String::new(), 0usize);
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                        break;
                    }
                    let (k, v) = h.split_once(':').unwrap_or(("", ""));
                    match k.to_ascii_lowercase().as_str() {
                        "authorization" => auth = v.trim().to_string(),
                        "content-length" => len = v.trim().parse().unwrap_or(0),
                        _ => {}
                    }
                }
                let mut body = vec![0; len];
                let _ = r.read_exact(&mut body);
                let req = Req { method, path, auth, body: serde_json::from_slice(&body).unwrap_or(Value::Null) };
                let (status, out) = answer(&req);
                seen.lock().unwrap().push(req);
                let out = out.to_string();
                let _ = write!(w, "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}", out.len());
            }
        });
        Server { base, log }
    }

    /// The JSON-RPC result envelope of `/api/rpc`.
    pub fn rpc_ok(result: Value) -> (u16, Value) {
        (200, json!({"jsonrpc": "2.0", "id": 1, "result": result}))
    }
}

#[cfg(test)]
mod tests {
    use super::mock::*;
    use super::*;

    #[test]
    fn the_routes_go_as_the_person_with_the_web_s_bodies() {
        let srv = serve(Box::new(|r: &Req| match step(r).as_str() {
            "join" => (200, json!({"session": "sess-1"})),
            "tracks" if r.body["push"].is_array() => (200, json!({"sessionDescription": {"type": "answer", "sdp": "v=0"}, "tracks": [{"mid": "0", "trackName": "mic"}]})),
            "tracks" => (409, json!({"error": "call screen limit"})),
            "answer" | "close" | "decline" => (200, json!({"ok": true})),
            "leave" => (403, json!({"error": "forbidden"})),
            "rpc:call.get" => rpc_ok(json!({"t": "call", "call": []})),
            s if s.starts_with("rpc:") => rpc_ok(json!({"events": []})),
            _ => (404, json!({})),
        }));
        let mut api = Http { person: Person::for_test(&srv.base, "tok-test") };
        assert_eq!(api.join("room1", "main", false).unwrap(), "sess-1");
        let out = api.tracks("room1", json!({"session": "sess-1", "offer": {"type": "offer", "sdp": "o"}, "push": [{"mid": "0", "name": "mic"}]})).unwrap();
        let Tracks::Sfu(sfu) = out else { panic!("{out:?}") };
        assert_eq!(sfu.session_description.unwrap().sdp, "v=0");
        assert_eq!(sfu.tracks.unwrap()[0].mid.as_deref(), Some("0"));
        assert_eq!(api.tracks("room1", json!({"session": "sess-1", "pull": []})).unwrap(), Tracks::Limit, "409 = the budget");
        api.answer("room1", "sess-1", "a").unwrap();
        api.close("room1", "sess-1", &["1".into()], &[]).unwrap();
        let e = api.leave("room1", "sess-1").unwrap_err().to_string();
        assert!(e.contains("403") && e.contains("forbidden"), "{e}");
        api.command("room1", json!({"t": "call.mute", "muted": true})).unwrap();
        assert_eq!(api.get("room1").unwrap()["t"], "call");
        api.decline("dm 1").unwrap();
        let reqs = srv.reqs();
        assert_eq!(reqs[8].path, "/api/books/dm%201/call/decline", "the room's id encoded");
        assert_eq!(reqs[0].path, "/api/books/room1/call/join?thread=main&norec=1");
        assert!(reqs.iter().all(|r| r.auth == "Bearer tok-test"), "every call is the person's");
        assert_eq!(reqs[3].body, json!({"session": "sess-1", "answer": {"type": "answer", "sdp": "a"}}));
        assert_eq!(reqs[4].body, json!({"session": "sess-1", "mids": ["1"], "names": []}));
        assert_eq!(reqs[6].body["params"], json!({"room": "room1", "command": {"t": "call.mute", "muted": true}}));
        assert_eq!(reqs[7].body["method"], "call.get");
    }
}
