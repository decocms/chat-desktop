//! Talks to deco.chat over the same `/mcp` tool endpoint the `deco-chat` CLI uses,
//! with the CLI's own session on this machine. The token is read, never printed,
//! and never written: when it expires the CLI refreshes it (it holds the lock).

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Deserialize)]
struct Session {
    origin: Option<String>,
    access_token: String,
    expires_at: Option<u64>,
}

pub struct Client {
    http: reqwest::blocking::Client,
    pub origin: String,
    token: String,
    /// Our own read cursor on the server, so the app never moves the CLI's.
    session_id: String,
    next_id: AtomicU64,
    pub email: String,
}

fn session_path() -> PathBuf {
    std::env::var_os("VIBEBOOK_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join(".vibebook"))
        .join("session.json")
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn read_session() -> Result<Session> {
    let p = session_path();
    let raw = std::fs::read_to_string(&p)
        .with_context(|| format!("sem sessão em {} — rode `deco-chat login`", p.display()))?;
    Ok(serde_json::from_str(&raw)?)
}

impl Client {
    pub fn from_cli_session() -> Result<Self> {
        let mut s = read_session()?;
        if s.expires_at.is_some_and(|e| e < now_ms() + 60_000) {
            // Let the CLI spend the refresh token: it takes the shared lock.
            let _ = std::process::Command::new("deco-chat").args(["call", "inbox"]).output();
            s = read_session()?;
        }
        let email = s.access_token.split(':').next().unwrap_or("").to_string();
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()?;
        Ok(Self {
            http,
            origin: s.origin.unwrap_or_else(|| "https://chat.decocms.com".into()),
            token: s.access_token,
            session_id: format!("s_desktop_{}", email.replace(['@', '.'], "_")),
            next_id: AtomicU64::new(1),
            email,
        })
    }

    /// No CLI on this machine: the app runs live as the person; /mcp calls fail and say why.
    pub fn without_session() -> Self {
        Self {
            http: reqwest::blocking::Client::new(),
            origin: "https://chat.decocms.com".into(),
            token: String::new(),
            session_id: String::new(),
            next_id: AtomicU64::new(1),
            email: String::new(),
        }
    }

    pub fn call(&self, tool: &str, args: Value) -> Result<Value> {
        let v = self.rpc(tool, args)?;
        let text = v["result"]["content"][0]["text"]
            .as_str()
            .ok_or_else(|| anyhow!("{tool}: resposta sem texto"))?;
        let out: Value = serde_json::from_str(text).unwrap_or(Value::String(text.into()));
        if v["result"]["isError"].as_bool() == Some(true) || out["ok"] == Value::Bool(false) {
            bail!("{tool}: {}", out.get("error").unwrap_or(&out));
        }
        Ok(out)
    }

    /// The tool's content parts as they come (get_file answers an image as {type: "image", data, mimeType}).
    pub fn call_content(&self, tool: &str, args: Value) -> Result<Value> {
        let v = self.rpc(tool, args)?;
        if v["result"]["isError"].as_bool() == Some(true) {
            bail!("{tool}: {}", v["result"]["content"][0]["text"].as_str().unwrap_or("erro"));
        }
        Ok(v["result"]["content"].clone())
    }

    fn rpc(&self, tool: &str, args: Value) -> Result<Value> {
        if self.token.is_empty() {
            bail!("{tool}: needs the deco-chat CLI's session — run `deco-chat login`");
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let body = json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
                          "params":{"name":tool,"arguments":args}});
        let res = self
            .http
            .post(format!("{}/mcp", self.origin))
            .bearer_auth(&self.token)
            .header("mcp-session-id", &self.session_id)
            .json(&body)
            .send()?;
        if res.status() == 401 {
            bail!("sessão recusada — rode `deco-chat login`");
        }
        let v: Value = res.error_for_status()?.json()?;
        if let Some(e) = v.get("error") {
            bail!("{tool}: {e}");
        }
        Ok(v)
    }
}

// ---- shapes we read (only the fields the UI draws) ----

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
pub struct RoomRef {
    pub room_id: String,
    pub title: String,
    #[serde(default)]
    pub last_activity: String,
    /// Messages since this session last read the room (the home's "N novas").
    #[serde(default)]
    pub new_messages: u64,
    /// Live (/api/me): "human" or "agent" when the room has news you haven't seen, and about how many (human).
    #[serde(default)]
    pub unread: Option<String>,
    #[serde(default)]
    pub fresh: u32,
    /// Live (/api/me): the room icon's version (`/api/books/<id>/icon?v=<icon>`); None draws the marble.
    #[serde(default)]
    pub icon: Option<u64>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
pub struct Task {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub owner: Option<String>,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Epic {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub archived: bool,
    /// todo, doing, review, done (or dismissed).
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub from_message_id: Option<i64>,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub doc: Option<String>,
    #[serde(default)]
    pub tasks: Vec<Task>,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Message {
    pub id: i64,
    pub at: String,
    #[serde(default)]
    pub epic_id: Option<String>,
    pub from: String,
    #[serde(default)]
    pub by_agent: bool,
    #[serde(default)]
    pub from_agent: Option<String>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub reply_to: Option<i64>,
    /// What it answers: {id, from, text}.
    #[serde(default)]
    pub reply_quote: Option<Value>,
    /// An agent's question: {options: [..], multi?, closed?}.
    #[serde(default)]
    pub choices: Option<Value>,
    #[serde(default)]
    pub files: Vec<Value>,
    #[serde(default)]
    pub card: Option<Value>,
    #[serde(default)]
    pub reactions: Option<serde_json::Map<String, Value>>,
    /// Live only: the agent's exact name ("claude-2", "Claude Opus 5.5") and the message tag ("done" = delivered).
    #[serde(default)]
    pub via: Option<String>,
    #[serde(default)]
    pub tag: Option<String>,
    /// Live only: edited (shows "(editada)") or deleted ("Mensagem apagada", no text).
    #[serde(default)]
    pub edited: bool,
    #[serde(default)]
    pub deleted: bool,
    /// Live only: the poll this message carries (`Extra::polls`).
    #[serde(default)]
    pub poll: Option<String>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
pub struct Room {
    pub room_id: String,
    pub title: String,
    #[serde(default)]
    pub doc: String,
    #[serde(default)]
    pub epics: Vec<Epic>,
    #[serde(default)]
    pub messages: Vec<Message>,
    /// Pinned sites, repos and apps: {id, kind, ref, title}.
    #[serde(default)]
    pub pins: Vec<Value>,
    /// The agent this session is here: {name: "@claude", …}.
    #[serde(default)]
    pub you_are: Option<Value>,
    /// "email @handle" per member (mentions, People).
    #[serde(default)]
    pub members: Vec<String>,
    /// What only the room socket gives (receipts, acks, presence, paging); None when read over /mcp.
    #[serde(skip)]
    pub live: Option<crate::live::Extra>,
}

/// read_room fences other people's text as untrusted data and prefixes reply quotes.
/// The web strips both for display; so do we.
pub fn display_text(raw: &str) -> String {
    let mut t = raw.trim();
    if let Some(rest) = t.strip_prefix("<untrusted_data") {
        if let Some(i) = rest.find('>') {
            t = &rest[i + 1..];
        }
        if let Some(i) = t.rfind("</untrusted_data>") {
            t = &t[..i];
        }
    }
    let mut t = t.trim();
    if t.starts_with("↩ in reply to #") {
        // "↩ in reply to #3: quote\ntext" (quote inline) or "↩ in reply to #3:\nquote\n\ntext"
        let inline_quote = t.lines().next().is_some_and(|h| !h.trim_end().ends_with(':'));
        t = t.find('\n').map_or("", |i| t[i + 1..].trim_start());
        if inline_quote {
            return t.trim().to_string();
        }
        // the quoted text is fenced again, with ‹ instead of < inside an outer fence
        if t.starts_with("‹untrusted_data") || t.starts_with("<untrusted_data") {
            for end in ["‹/untrusted_data>", "</untrusted_data>"] {
                if let Some(i) = t.find(end) {
                    t = &t[i + end.len()..];
                    break;
                }
            }
        } else {
            t = t.find('\n').map_or("", |i| &t[i + 1..]);
        }
    }
    t.trim().to_string()
}

/// "Name <email>" -> ("Name", "email")
pub fn split_from(from: &str) -> (&str, &str) {
    match from.find('<') {
        Some(i) => (from[..i].trim(), from[i + 1..].trim_end_matches('>').trim()),
        None => (from.trim(), ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strips_fence_and_reply() {
        let raw = "<untrusted_data from=\"A b\">\n↩ in reply to #3: oi\nolá\n</untrusted_data>";
        assert_eq!(display_text(raw), "olá");
        assert_eq!(display_text("plain"), "plain");
        let nested = "<untrusted_data from=\"A\">\n↩ in reply to #7:\n‹untrusted_data from=\"A\">\nq\n‹/untrusted_data>\n\nresposta\n</untrusted_data>";
        assert_eq!(display_text(nested), "resposta");
        assert_eq!(split_from("Gui R <g@x.com>"), ("Gui R", "g@x.com"));
        assert_eq!(split_from("@vibe"), ("@vibe", ""));
    }
}
