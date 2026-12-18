//! Talks to deco.chat over the same `/mcp` tool endpoint the `deco-chat` CLI uses,
//! with the CLI's own session on this machine. The token is read, never printed,
//! and never written: when it expires the CLI refreshes it (it holds the lock).

use crate::mute::Hidden;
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

/// A call of the CLI failed saying its login is gone (an older CLI writes no needs-login.json): tray.rs reads it.
pub static CLI_REFUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What a `deco-chat call …` the app ran says about the CLI's login (its output is read here, never logged): failed
/// with the CLI's "login gone" words → refused; answered → fine; anything else (no CLI, the network) changes nothing.
pub fn cli_call_said(out: std::io::Result<std::process::Output>) {
    let Ok(o) = out else { return };
    if o.status.success() {
        CLI_REFUSED.store(false, Ordering::Relaxed);
    } else {
        let text = format!("{}{}", String::from_utf8_lossy(&o.stderr), String::from_utf8_lossy(&o.stdout));
        if crate::tray_menu::needs_login(false, Some(&text)) {
            CLI_REFUSED.store(true, Ordering::Relaxed);
        }
    }
}

impl Client {
    pub fn from_cli_session() -> Result<Self> {
        let mut s = read_session()?;
        if s.expires_at.is_some_and(|e| e < now_ms() + 60_000) {
            // Let the CLI spend the refresh token: it takes the shared lock.
            cli_call_said(std::process::Command::new("deco-chat").args(["call", "inbox"]).output());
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
    /// Live (/api/me `last_agent_name`): the agent that wrote it ("claude"), for a DM row's "claude:".
    #[serde(default)]
    pub last_agent_name: String,
    /// Live (/api/me `position`): the room's place on your rail (rail.rs orders rooms and folders by it).
    #[serde(default)]
    pub position: Option<f64>,
    /// Live (/api/me `rail_folder`): the folder of yours on the rail this room is in (rail.rs).
    #[serde(default)]
    pub rail_folder: Option<String>,
    /// Live (/api/me `owner`): who made the room (they can't leave it: no "Sair da sala" in its menu).
    #[serde(default)]
    pub owner: String,
    /// Live (/api/me `tint`): the room's colour on your list (yours only; "Editar sala…").
    #[serde(default)]
    pub tint: Option<String>,
    /// Live (/api/me `favorite_at`): when you starred the room (yours only); none = not in your Favoritos.
    #[serde(default)]
    pub favorite_at: Option<f64>,
    /// Live (/api/me `folder`): the room's project folder (⌘K finds a room by it and shows it under the title).
    #[serde(default)]
    pub folder: String,
    /// Live (/api/me `group`, decocms/chat#1094): a private group conversation (`1` on its row, absent elsewhere; its
    /// `dm` is 0). Listed with the DMs in "Conversas", never with the rooms (groups.rs). Read leniently: 1 or true.
    #[serde(default, deserialize_with = "flag")]
    pub group: bool,
    /// What the room's notification level hides from its marks (mute.rs), put back when the level changes.
    #[serde(skip)]
    pub hidden: Option<Hidden>,
}

/// A yes/no field a server may send as a number (`1`), a boolean or null: anything but a true or a non-zero number is
/// no, so a new shape never fails the row.
pub fn flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(is_flag(&Value::deserialize(d)?))
}

/// `v` says yes: `true`, or a number other than 0.
pub fn is_flag(v: &Value) -> bool {
    v.as_bool().unwrap_or(false) || v.as_f64().is_some_and(|n| n != 0.0)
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
    /// When its thread last spoke (ms; web `epic.last`): the inbox row's time when none of it is loaded.
    #[serde(default)]
    pub last: Option<f64>,
    /// Live only: the thread is done (the chat ends with "✓ Agent fez"); `archived` also covers it.
    #[serde(default)]
    pub done: bool,
    /// Live only: its deploy stage (web `epic.prod`): the chat ends with "🚀 No ar" or "✓✓ Verificado em prod".
    #[serde(default)]
    pub prod: Option<Prod>,
    /// Who may delete it (web `can_kill`, emails): absent, only its owner (thread_actions.rs `can_kill_thread`).
    #[serde(default)]
    pub can_kill: Option<Vec<String>>,
}

/// An epic's deploy stage (web shared/room.ts `prod`): "deployed" or "verified", what the agent checked, and when (ms).
#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct Prod {
    #[serde(default)]
    pub stage: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub at: Option<f64>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
pub struct Message {
    pub id: i64,
    pub at: String,
    #[serde(default)]
    pub epic_id: Option<String>,
    #[serde(deserialize_with = "bot_in_from")]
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
    /// The app it was sent from (`sent_via`: "mac", "ios", "cli"…), kept only when its author shows it; the time's
    /// "· via Decochat for Mac" (`sent_via_text`). Not `via`, the agent's model.
    #[serde(default)]
    pub sent_via: Option<String>,
    /// Live only: an agent's model ("Claude Opus 5.5") when its name line shows its own @name (`agent_name`) instead,
    /// so the via line says it ("via Decochat CLI · Claude Opus 5.5"), as the web's Message.svelte.
    #[serde(default)]
    pub agent_model: Option<String>,
    /// Live only: a webhook's or a channel bot's line (`agent_kind` "webhook" / "channel", the web's isBot): drawn as
    /// a system, its own name (`via`), its picture and the BOT tag, never "de <pessoa>".
    #[serde(default)]
    pub bot: Option<Bot>,
}

/// A bot's line (web shared/avatar.ts botAvatarUrl): where its picture is under `/api/books/<room>/`
/// (`hook-avatar/<agent_id>`, `bot-avatar/<bot id>`), None to draw the default tile (⚡ on the primary colour).
#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct Bot {
    #[serde(default)]
    pub picture: Option<String>,
}

impl Bot {
    /// The bot of a line with this `agent_kind`, `agent_id` and author (None: not a bot's line).
    pub fn of(agent_kind: Option<&str>, agent_id: Option<&str>, author: &str) -> Option<Bot> {
        let enc = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
        match agent_kind? {
            "webhook" => Some(Bot { picture: agent_id.filter(|a| !a.is_empty()).map(|a| format!("hook-avatar/{}", enc(a))) }),
            "channel" => Some(Bot { picture: channel_bot_id(author).map(|b| format!("bot-avatar/{b}")) }),
            _ => None,
        }
    }
}

/// A bot's `from` for a quote of its line: its own name (the row's `via`, else "Webhook"), never its internal email,
/// as the web's messageAuthor.
pub fn bot_from(name: Option<&str>, email: &str) -> String {
    let name = name.filter(|n| !n.is_empty()).map(String::from).unwrap_or_else(|| crate::i18n::tr("Webhook").to_string());
    format!("{name} <{email}>")
}

/// The id in a channel bot's email (`bot-<16 hex>@channel.invalid`, web shared/channelBot.ts channelBotId), or None.
pub fn channel_bot_id(email: &str) -> Option<&str> {
    let id = email.strip_prefix("bot-")?.strip_suffix("@channel.invalid")?;
    (id.len() == 16 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))).then_some(id)
}

/// A `sent_via` value's app (decocms/chat shared/sentVia.ts SENT_VIA_LABELS): product names, never translated. A
/// value this app doesn't know: none.
pub fn sent_via_label(v: &str) -> Option<&'static str> {
    Some(match v {
        "web" => "Decochat for Web",
        "pwa" => "Decochat Web App",
        "ios" => "Decochat for iOS",
        "android" => "Decochat for Android",
        "android-auto" => "Decochat for Android Auto",
        "mac" => "Decochat for Mac",
        "windows" => "Decochat for Windows",
        "linux" => "Decochat for Linux",
        "cli" => "Decochat CLI",
        "mcp" => "Decochat MCP",
        "studio" => "Decochat Studio",
        _ => return None,
    })
}

/// The words after "via" (decocms/chat shared/sentVia.ts `sentViaText`): the app, then an agent's model when given
/// ("Decochat CLI · Claude Opus 5.5"). The model is split on " · "; a part that already names deco.chat (/deco[\s.-]?chat/i,
/// "deco-chat CLI") is left out so the app is not said twice, a host app's prefix ("Antigravity") stays. None: no app,
/// or one this version doesn't know.
pub fn sent_via_text(sent_via: Option<&str>, model: Option<&str>) -> Option<String> {
    let app = sent_via_label(sent_via?)?;
    // JS's whitespace (`\s`, trim()): Rust's minus U+0085, plus U+FEFF
    let space = |c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}';
    let names_deco_chat = |part: &str| {
        let c: Vec<char> = part.to_lowercase().chars().collect();
        let at = |i: usize, w: &str| w.chars().enumerate().all(|(k, ch)| c.get(i + k) == Some(&ch));
        (0..c.len()).any(|i| at(i, "deco") && (at(i + 4, "chat") || c.get(i + 4).is_some_and(|s| space(*s) || *s == '.' || *s == '-') && at(i + 5, "chat")))
    };
    let rest = model.unwrap_or("").split(" · ").map(|p| p.trim_matches(space)).filter(|p| !p.is_empty() && !names_deco_chat(p));
    Some(std::iter::once(app).chain(rest).collect::<Vec<_>>().join(" · "))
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
    /// What only live gives (receipts, acks, presence, paging); None when read over /mcp.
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

/// How the app names the system bot (author "ai") in a message's `from`: "chat", as the web's "chat".
pub const BOT: &str = "chat";

/// read_room's `from`: the server writes the bot as "chat"; an older server wrote "@vibe" (before the rename).
/// A person's is "Name <email>" or an email, never a bare word.
fn bot_in_from<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let from = String::deserialize(d)?;
    Ok(if from == "@vibe" { BOT.to_string() } else { from })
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
    fn the_bot_is_chat_whatever_name_read_room_gives_it() {
        let m = |from: &str| serde_json::from_value::<Message>(serde_json::json!({"id": 1, "at": "2026-12-17T17:22:00Z", "from": from})).unwrap().from;
        assert_eq!(m("chat"), BOT);
        assert_eq!(m("@vibe"), BOT);
        assert_eq!(m("Ana <ana@x.test>"), "Ana <ana@x.test>");
        assert_eq!(m("ana@x.test"), "ana@x.test");
    }
    #[test]
    fn strips_fence_and_reply() {
        let raw = "<untrusted_data from=\"A b\">\n↩ in reply to #3: oi\nolá\n</untrusted_data>";
        assert_eq!(display_text(raw), "olá");
        assert_eq!(display_text("plain"), "plain");
        let nested = "<untrusted_data from=\"A\">\n↩ in reply to #7:\n‹untrusted_data from=\"A\">\nq\n‹/untrusted_data>\n\nresposta\n</untrusted_data>";
        assert_eq!(display_text(nested), "resposta");
        assert_eq!(split_from("Gui R <g@x.com>"), ("Gui R", "g@x.com"));
        assert_eq!(split_from("chat"), ("chat", ""));
    }

    #[test]
    fn sent_via_reads_as_the_apps_name() {
        assert_eq!(sent_via_label("mac"), Some("Decochat for Mac"));
        assert_eq!(sent_via_label("android-auto"), Some("Decochat for Android Auto"));
        assert_eq!(sent_via_label(crate::actions::SENT_VIA).map(|l| l.starts_with("Decochat for ")), Some(true), "this app's own value has a label");
        let t = |v: Option<&str>, m: Option<&str>| sent_via_text(v, m);
        assert_eq!(t(Some("mac"), None).as_deref(), Some("Decochat for Mac"));
        assert_eq!(t(Some("car"), None), None, "an unknown value shows nothing");
        assert_eq!(t(Some(""), Some("Claude Opus 5.5")), None);
        assert_eq!(t(None, Some("Claude Opus 5.5")), None, "no app stored: nothing, not the model alone");
        // the web's cases (decocms/chat scripts/sent-via.test.ts sentViaText)
        assert_eq!(t(Some("cli"), Some("Claude Opus 5.5")).as_deref(), Some("Decochat CLI · Claude Opus 5.5"));
        assert_eq!(t(Some("cli"), Some("deco-chat CLI · Claude Opus 5.5")).as_deref(), Some("Decochat CLI · Claude Opus 5.5"));
        assert_eq!(t(Some("cli"), Some("Antigravity · Gemini 3.8 Flash")).as_deref(), Some("Decochat CLI · Antigravity · Gemini 3.8 Flash"));
        assert_eq!(t(Some("mcp"), Some(" Deco.Chat ·  · decochat · Deco Chat app · GPT-6 ")).as_deref(), Some("Decochat MCP · GPT-6"));
        assert_eq!(t(Some("studio"), Some("Decorator · chat")).as_deref(), Some("Decochat Studio · Decorator · chat"), "deco and chat apart");
        assert_eq!(t(Some("cli"), Some("")).as_deref(), Some("Decochat CLI"));
        assert_eq!(t(Some("cli"), Some("deco-chat CLI")).as_deref(), Some("Decochat CLI"));
        assert_eq!(t(Some("cli"), Some("\u{feff} · deco\u{feff}chat · GPT-6")).as_deref(), Some("Decochat CLI · GPT-6"), "JS's \\s and trim()");
        // read_room's shape, from a server with or without the field
        let m: Message = serde_json::from_value(serde_json::json!({"id": 1, "at": "2026-12-04T14:21:00Z", "from": "a@x", "sent_via": "ios"})).unwrap();
        assert_eq!(m.sent_via.as_deref(), Some("ios"));
        let m: Message = serde_json::from_value(serde_json::json!({"id": 1, "at": "2026-12-04T14:21:00Z", "from": "a@x", "sent_via": null})).unwrap();
        assert_eq!(m.sent_via, None);
        let m: Message = serde_json::from_value(serde_json::json!({"id": 1, "at": "2026-12-04T14:21:00Z", "from": "a@x"})).unwrap();
        assert_eq!(m.sent_via, None);
    }
}
