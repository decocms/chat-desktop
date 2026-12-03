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
    /// Re-read from the CLI's session file on a 401: the CLI refreshes it about hourly, after this client was made.
    token: std::sync::Mutex<String>,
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
        let http = crate::person::http()?;
        Ok(Self {
            http,
            origin: s.origin.unwrap_or_else(|| "https://chat.decocms.com".into()),
            token: std::sync::Mutex::new(s.access_token),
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
            token: std::sync::Mutex::new(String::new()),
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
        let token = self.token.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if token.is_empty() {
            bail!("{tool}: needs the deco-chat CLI's session — run `deco-chat login`");
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let body = json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
                          "params":{"name":tool,"arguments":args}});
        let res = self
            .http
            .post(format!("{}/mcp", self.origin))
            .timeout(Duration::from_secs(60))
            .bearer_auth(&token)
            .header("mcp-session-id", &self.session_id)
            .json(&body)
            .send()?;
        if res.status() == 401 {
            // the CLI has likely refreshed the token since: take the new one (refreshing it if near expiry) and retry once
            let fresh = Self::from_cli_session().ok().map(|c| c.token.into_inner().unwrap_or_default()).filter(|t| *t != token);
            let Some(fresh) = fresh else { bail!("sessão recusada — rode `deco-chat login`") };
            *self.token.lock().unwrap_or_else(|e| e.into_inner()) = fresh;
            return self.rpc(tool, args);
        }
        let v: Value = res.error_for_status()?.json()?;
        if let Some(e) = v.get("error") {
            bail!("{tool}: {e}");
        }
        Ok(v)
    }
}

// ---- shapes we read (only the fields the UI draws) ----

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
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
    /// Live (/api/me): the messages there that wait on you (the rail tile's red number).
    #[serde(default)]
    pub waits: u32,
    /// Live (/api/me): an agent works here until then (ms since the epoch): the tile's turning ✻.
    #[serde(default)]
    pub busy_until: i64,
    /// Live (/api/me `in_call`): who is in the room's call ("Ana, Bia"); None = no call.
    #[serde(default)]
    pub call: Option<String>,
    /// Live (/api/me `last_by`, `last_by_name`, `last_text`, `last_agent`): the room's newest line, for the menu bar
    /// panel's "Salas recentes" (who: an email or "ai"; the start of its text).
    #[serde(default)]
    pub last_by: String,
    #[serde(default)]
    pub last_by_name: String,
    #[serde(default)]
    pub last_text: String,
    #[serde(default)]
    pub last_agent: bool,
    /// Live (/api/me `position`): the room's place on your rail (rail.rs orders rooms and folders by it).
    #[serde(default)]
    pub position: Option<f64>,
    /// Live (/api/me `rail_folder`): the folder of yours on the rail this room is in (rail.rs).
    #[serde(default)]
    pub rail_folder: Option<String>,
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
    /// todo, doing, review, done (live; empty from older read_room).
    #[serde(default)]
    pub status: String,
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
    /// Pinned to the top of the sidebar (web `epic.pinned`).
    #[serde(default)]
    pub pinned: bool,
    /// When it was made (ms); the sidebar lists the newest first, like the web's byCreated.
    #[serde(default)]
    pub created: Option<f64>,
}

impl Epic {
    /// The web sidebar's order (navigation/model.ts sidebarEpics): pinned in their order, then the newest made first;
    /// without `created` (an older server), the reverse of the server's order.
    pub fn sidebar_order<'a>(epics: impl Iterator<Item = &'a Epic>) -> Vec<&'a Epic> {
        let (mut pinned, mut rest): (Vec<_>, Vec<_>) = epics.enumerate().partition(|(_, e)| e.pinned);
        rest.sort_by(|(i, a), (j, b)| b.created.unwrap_or(0.0).total_cmp(&a.created.unwrap_or(0.0)).then(j.cmp(i)));
        pinned.append(&mut rest);
        pinned.into_iter().map(|(_, e)| e).collect()
    }

    /// The web's page of the sidebar (navigation/EpicTree.svelte `rows`): pinned rows always, then `fit` minus them
    /// (3 at least) of the rest, and the open thread wherever it is. Gives the rows and how many "Ver mais" hides.
    pub fn sidebar_page<'a>(rows: Vec<&'a Epic>, fit: usize, open: Option<&str>, all: bool) -> (Vec<&'a Epic>, usize) {
        let pinned = rows.iter().filter(|e| e.pinned).count();
        let page = fit.saturating_sub(pinned).max(3);
        let hidden = (rows.len() - pinned).saturating_sub(page);
        if all || hidden == 0 {
            return (rows, hidden);
        }
        let mut shown = 0;
        let rows = rows
            .into_iter()
            .filter(|e| e.pinned || { shown += 1; shown <= page } || open == Some(e.id.as_str()))
            .collect();
        (rows, hidden)
    }
}

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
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
    /// Live only: a quiet line (no unread, no alert) and whom a line is for (a reminder): the web's countsAsUnread
    /// and notificationPolicy read them (notify.rs).
    #[serde(default)]
    pub quiet: bool,
    #[serde(default)]
    pub for_who: Option<String>,
    /// Live only: the send's id (yours: the composer's unsent row it replaces, outbox.rs).
    #[serde(default)]
    pub client_id: Option<String>,
    /// Live only: an agent said the work was launched (`shipped: true`; markdone.rs asks to mark the thread done).
    #[serde(default)]
    pub shipped: bool,
}

/// Live (/api/me `waits`, shared/schemas.ts MeWait): something that waits on you. `ref`: m<msg> a message that asks
/// or names you, a/b<msg> your agent waiting on you, r<msg> an answer to your Home ask, t<task> your task in review,
/// e<epic> an open thread of yours. The cube's red number counts them all; notify.rs turns new ones into banners.
#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct Wait {
    #[serde(default)]
    pub book_id: String,
    /// The room's title.
    #[serde(default)]
    pub room: String,
    #[serde(default, rename = "ref")]
    pub r#ref: String,
    #[serde(default)]
    pub thread: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub author_name: Option<String>,
    #[serde(default)]
    pub text: String,
    /// When it started waiting (ms since the epoch): the menu bar panel's age; the home's Inbox sorts by it.
    #[serde(default)]
    pub ts: i64,
    /// The thread's title (an e… wait: your open thread; else the thread's, when it is not main).
    #[serde(default)]
    pub topic: Option<String>,
    /// r<msg>: what you asked from the home's box; a<msg>: the question's choices (`{options, multi}` JSON).
    #[serde(default)]
    pub about: Option<String>,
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

    #[test]
    fn sidebar_order_is_pinned_then_newest() {
        let e = |id: &str, pinned: bool, created: Option<f64>| Epic {
            id: id.into(), title: id.into(), archived: false, status: String::new(), from_message_id: None, owner: None,
            doc: None, tasks: vec![], pinned, created,
        };
        let v = [e("a", false, Some(1.0)), e("p", true, Some(0.5)), e("b", false, Some(3.0)), e("c", false, Some(2.0))];
        let ids: Vec<&str> = Epic::sidebar_order(v.iter()).iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["p", "b", "c", "a"]);
        let old = [e("x", false, None), e("y", false, None)];
        assert_eq!(Epic::sidebar_order(old.iter())[0].id, "y");
    }

    #[test]
    fn sidebar_page_keeps_pinned_and_the_open_one() {
        let e = |id: String, pinned: bool| Epic {
            id, title: String::new(), archived: false, status: String::new(), from_message_id: None, owner: None,
            doc: None, tasks: vec![], pinned, created: None,
        };
        let v: Vec<Epic> = (0..13).map(|i| e(i.to_string(), i == 0)).collect();
        let (rows, hidden) = Epic::sidebar_page(v.iter().collect(), 10, Some("12"), false);
        assert_eq!(hidden, 3);
        let ids: Vec<&str> = rows.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "12"]);
        assert_eq!(Epic::sidebar_page(v.iter().collect(), 10, None, true).0.len(), 13);
        assert_eq!(Epic::sidebar_page(v.iter().collect(), 1, None, false).1, 9);
    }
}
