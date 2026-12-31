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
    /// Live (/api/me `opened_at`): when you last opened it (ms since the epoch): the order of the composer's # list.
    #[serde(default)]
    pub opened_at: Option<i64>,
    /// Messages since this session last read the room (the home's "N novas").
    #[serde(default)]
    pub new_messages: u64,
    /// Live (/api/me): "human" or "agent" when the room has news you haven't seen, and about how many (human).
    #[serde(default)]
    pub unread: Option<String>,
    #[serde(default)]
    pub fresh: u32,
    /// Live (/api/me `read_id`, human_reads, raised by what this run saw open): the newest message you read there. None:
    /// not known. A room opens at the first message after it, under "N mensagens não lidas" (unread.rs).
    #[serde(default)]
    pub read_id: Option<i64>,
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
    /// Live (/api/me `created_at`, ms since the epoch): when the room was made ("Dê uma cara pra esta sala" shows for 7
    /// days, room_icon.rs).
    #[serde(default)]
    pub created_at: Option<i64>,
    /// Live (/api/me `owner`): who made the room (they can't leave it: no "Sair da sala" in its menu).
    #[serde(default)]
    pub owner: String,
    /// Live (/api/me `tint`): the room's colour on your list (yours only; "Editar sala…").
    #[serde(default)]
    pub tint: Option<String>,
    /// Live (/api/me `icon_tint`, decocms/chat#1784): the colour of the room's icon, kept with it when it was uploaded.
    /// None: a server without it, an icon from before, or no icon (room_tint.rs works it out).
    #[serde(default)]
    pub icon_tint: Option<String>,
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
    /// Live (/api/me `private`, decocms/chat#1735): a "Sala privada" (`1` on its row, absent elsewhere). Its apps never get
    /// a public link (app_share.rs: no "Privado / Público"). Read leniently: 1 or true.
    #[serde(default, deserialize_with = "flag")]
    pub private: bool,
    /// Live (/api/me `agent_on`, decocms/chat room_agents.on_): one of your agents has a live seat switched on here
    /// (`1`; absent or 0 from an older server = no). The rail keeps such a room in sight (rail.rs `is_active_room`).
    #[serde(default, deserialize_with = "flag")]
    pub agent_on: bool,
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
    /// Its due, as the room keeps it ("sex", "06/11"), if any.
    #[serde(default)]
    pub due: Option<String>,
    /// In doing: since when and by whom (decocms/chat shared/room.ts TaskSchema `doing`). None: not doing, or a server
    /// that does not say it.
    #[serde(default)]
    pub doing: Option<Doing>,
}

/// When a task went to doing (ms), whose it is (the agent's human, or the person who moved it), and the agent's @name
/// and kind when an agent moved it (Pamela, thread 99c40a62: "Fazendo agora").
#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct Doing {
    #[serde(default)]
    pub at: f64,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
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
    /// Live only: a broadcast's thread in a DM (broadcast.rs; shared/room.ts `broadcast`). Its recipient owns its one
    /// task; it stays once done, so the thread still says what it was.
    #[serde(default)]
    pub broadcast: Option<Broadcast>,
}

/// A broadcast's thread (decocms/chat shared/room.ts EpicSchema `broadcast`): "done" (Feito) or "ack" (Ciente; anything
/// else reads as "done"), its due day (YYYY-MM-DD) and its sender's email.
#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct Broadcast {
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub due: Option<String>,
    #[serde(default)]
    pub sender: String,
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
    /// The message's recorded app (`sent_via`: "mac", "ios", "cli"…). `sent_via_text` formats it beside the time.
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
    /// Live only: an agent's seat (`a_…`), whose own picture the room's roster may have (`agent_picture`).
    #[serde(default)]
    pub agent_id: Option<String>,
    /// It answers a question of an agent (live `answers_ask`): not a request for the queue.
    #[serde(default)]
    pub answers_ask: bool,
    /// Live only: the emails of the people it mentions, as the server read them (`refs.people`). None: a message
    /// without `refs` (its mention links say it).
    #[serde(default)]
    pub mentions: Option<Vec<String>>,
    /// Live only: the ids (`a_…`) of the agents it mentions, as the server read them (`refs.agents`).
    #[serde(default)]
    pub mention_agents: Vec<String>,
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

/// An agent's own picture (web shared/avatar.ts agentAvatarUrl, lib/components/avatar.ts agentPictureOf): its path,
/// `/api/books/<room>/agent-avatar/<id>?v=<version>`, when the room's agents (`GET /api/books/<room>/agents`: `roster`,
/// `roster_removed`, and your own `mine`) give it a version; None draws its kind's tile. The chat and its quotes use it.
pub fn agent_picture(room: &str, agent_id: Option<&str>, agents: Option<&Value>) -> Option<String> {
    let id = agent_id.filter(|a| !a.is_empty())?;
    let agents = agents?;
    let version = [("roster", "agent_id"), ("roster_removed", "agent_id"), ("mine", "id")]
        .iter()
        .flat_map(|(list, key)| agents[*list].as_array().into_iter().flatten().filter(move |r| r[*key].as_str() == Some(id)))
        .find_map(|r| r["avatar"].as_f64().filter(|v| *v > 0.0))?;
    Some(agent_avatar_path(room, id, Some(version as u64)))
}

/// `/api/books/<room>/agent-avatar/<id>` (web agentAvatarUrl), `?v=<version>` when it has one: where the picture is
/// read, and (without `?v`, under `room-agents/<id>/avatar`) where it is changed.
pub fn agent_avatar_path(room: &str, id: &str, version: Option<u64>) -> String {
    let enc = crate::person::url_encode;
    let path = format!("/api/books/{}/agent-avatar/{}", enc(room), enc(id));
    match version {
        Some(v) => format!("{path}?v={v}"),
        None => path,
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
        "web" => "Decochat Web",
        "pwa" => "Decochat Web",
        "ios" => "Decochat for iOS",
        "android" => "Decochat for Android",
        "android-auto" => "Decochat for Android Auto",
        "carplay" => "Decochat for CarPlay",
        "mac" => "Decochat for Mac",
        "windows" => "Decochat for Windows",
        "linux" => "Decochat for Linux",
        "cli" => "Decochat CLI",
        "mcp" => "Decochat MCP",
        "studio" => "Decochat Studio",
        "pager" => "Decochat Pager",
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
    /// 1: you dismissed this thread's notifications (decocms/chat `thread_dismissed`): the wait stays, the thread is out
    /// of the Inbox's Pra você until you write there or are mentioned (inbox.rs `thread_rows_of`).
    #[serde(default)]
    pub thread_dismissed: Option<u8>,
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
    /// The server's state behind this room with its resume point (live.rs `Wire::saved`), kept in rooms.rs's file: a
    /// room opened from disk sends it to live.rs (`Live::saved`), so its first read resumes (docs/replica.md). None
    /// over /mcp and in files written before it (they read whole).
    #[serde(default, skip_serializing_if = "Option::is_none", with = "shared_value")]
    pub state: Option<std::sync::Arc<Value>>,
}

/// `Room::state` as plain JSON (serde's `rc` feature, for this one field).
mod shared_value {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use serde_json::Value;
    use std::sync::Arc;

    pub fn serialize<S: Serializer>(v: &Option<Arc<Value>>, s: S) -> Result<S::Ok, S::Error> {
        v.as_deref().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Arc<Value>>, D::Error> {
        Ok(Option::<Value>::deserialize(d)?.map(Arc::new))
    }
}

impl Room {
    /// You dismissed this thread's notifications (live.rs `Extra::dismissed`).
    pub fn dismissed(&self, thread: &str) -> bool {
        self.live.as_ref().is_some_and(|l| l.dismissed.contains(thread))
    }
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

/// The system author's name on this surface. Wire messages still identify it as ai or @vibe.
pub const CHAT_NAME: &str = "chat";

/// "Name <email>" -> ("Name", "email").
pub fn split_from(from: &str) -> (&str, &str) {
    match from.find('<') {
        Some(i) => (from[..i].trim(), from[i + 1..].trim_end_matches('>').trim()),
        None => (from.trim(), ""),
    }
}
