//! The MCP Apps host (SEP-1865, protocol 2026-01-26) for apps in the webview, as the web's (decocms/chat
//! web/features/apps: bridge.ts, tools.ts, transport.ts, AppFrame.svelte). The page's `parent.postMessage` of JSON-RPC
//! reaches us over wry's IPC (INIT_JS); answers go back as `message` events from `parent` (apps::reply).
//! - Room apps (`apps/<name>.html`) get the room tools (`deco_chat_*`, old `vibebook_*` names too): reads answer at
//!   once; post, add_task, task_status and call_connection ask the person first ("Este app quer …, como você:"), then
//!   go as the person (`room.command`, /api). Connection apps (MCP apps of a room connection) call their own connection.
//! - ui/initialize gives the web's host context (theme, locale, time zone, user, room, toolInfo, compose); a change is
//!   `ui/notifications/host-context-changed`. After `initialized`: tool-input `{}`, then tool-result (room apps: the
//!   room read; connection apps: their tool called with `{}`).
//! - ui/message: a draft for the composer (`deco-chat/compose` blocks) or a post (asked); ui/open-link: asked, then the
//!   browser (http/https only); ui/update-model-context: connection apps' `/context`; 16 pending calls and 16 questions
//!   at most. Nothing else crosses: the page never sees a token.

use crate::api::{Room, split_from};
use crate::ds::radius;
use crate::i18n::{tr, trf};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender, channel};

pub const PROTOCOL: &str = "2026-01-26";

/// Before the app's own scripts: `postMessage` of a JSON-RPC object (or the old `{vbEmbed: 1}`) to `parent` goes to
/// the host (at the top level `parent` is `window`); anything else stays the page's own. `__decoHost` is how the host
/// answers: a `message` event whose source is `parent`, as an iframe host's would be. (Linux has no webview.)
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub const INIT_JS: &str = r#"(()=>{const ipc=window.ipc;if(!ipc)return;const own=window.postMessage.bind(window);
const fix=(k,v)=>Object.defineProperty(window,k,{value:v,writable:false,configurable:false});
fix("postMessage",function(m,...a){if(m&&typeof m==="object"&&(m.jsonrpc==="2.0"||m.vbEmbed===1)){try{ipc.postMessage(JSON.stringify(m))}catch(e){}}else own(m,...a)});
function unpack(m){
  const r=m&&m.result;
  if(r&&typeof r._decoAudioBase64==='string'&&r.structuredContent){
    const s=r._decoAudioBase64, parts=[];
    delete r._decoAudioBase64;
    for(let i=0;i<s.length;i+=131072){
      const raw=atob(s.slice(i,i+131072)), bytes=new Uint8Array(raw.length);
      for(let j=0;j<raw.length;j++)bytes[j]=raw.charCodeAt(j);
      parts.push(bytes);
    }
    r.structuredContent.blob=new Blob(parts,{type:r.structuredContent.type});
  }
  return m;
}
fix("__decoHost",(m)=>dispatchEvent(new MessageEvent("message",{data:unpack(m),origin:"null",source:window})));})();"#;

/// Requests the web accepts without an id (old apps): they get `legacy-<n>`.
const LEGACY: [&str; 7] = ["tools/list", "tools/call", "ui/open-link", "ui/message", "ui/update-model-context", "ui/request-display-mode", "ping"];
const MAX: usize = 16;

/// Background work the host does for the app, as the person (main.rs runs it off the UI thread with `run`).
#[derive(Debug, Clone)]
pub enum Work {
    /// A room command (`room.command`) (`{"t": …}`); the tool's output is `ok` once the room took it.
    Cmd { cmd: Value, ok: &'static str },
    /// GET a JSON route of the API (the report metrics): its body is the tool's output.
    Get(String),
    Audio(String),
    /// The room's connections this person can use, with their tools.
    Connections,
    /// A connection's tool; `check` = list the connections first (deco_chat_call_connection after its question).
    Call { cid: String, tool: String, args: Value, check: bool },
    /// A connection app's `ui/update-model-context`.
    Context { cid: String, tool: String, text: String },
}

/// How a work's CallToolResult answers the app.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// tools/call: the result itself.
    Tool,
    /// ui/message: `{}` or `{isError: true}`.
    Message,
    /// `{}` whatever happened (update-model-context).
    Empty,
    /// The first tool result after `initialized`: a `ui/notifications/tool-result`.
    First,
}

#[derive(Debug, Clone)]
pub struct Job {
    /// The request's id (Null: nothing to answer, an old `vbEmbed` send).
    pub id: Value,
    pub work: Work,
    pub shape: Shape,
}

pub enum Then {
    Run(Job),
    Open { id: Value, url: String },
}

/// A question to the person before a write, as the web's AppFrame: "Este app quer {what}, como você:" + detail.
pub struct Ask {
    pub what: String,
    pub detail: String,
    pub then: Then,
    /// The answer when the person cancels (Null: none).
    pub cancel: Value,
}

pub enum Do {
    Reply(Value),
    Ask(Ask),
    Run(Job),
    /// Text for the composer of the open thread (nothing is posted), and the passages it quotes (label, text): chips.
    Compose(String, Vec<(String, String)>),
}

/// What the host knows of where the app runs, built by main.rs each frame.
pub struct Host<'a> {
    pub room: &'a Room,
    pub me: &'a str,
    pub my_name: &'a str,
    /// The thread on screen: where a `ui/message` posts.
    pub thread: &'a str,
    pub context: Value,
}

pub struct Bridge {
    /// None: a room app; Some(cid): an MCP app of that connection.
    pub conn: Option<String>,
    /// The app's tool name (room app: its file name).
    pub tool: String,
    rx: Receiver<String>,
    legacy: u64,
    initialized: bool,
    pub asks: VecDeque<Ask>,
    pub inflight: usize,
    /// The host context the app has (sent at initialize and on each change).
    sent: Value,
}

pub fn rpc_ok(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn notify(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "method": method, "params": params})
}

/// The web's toolOutput: the value as text, and as structuredContent when it is an object.
pub fn tool_output(v: Value) -> Value {
    let text = match &v {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    };
    let mut out = json!({"content": [{"type": "text", "text": text}]});
    if v.is_object() {
        out["structuredContent"] = v;
    }
    out
}

pub fn tool_error(text: &str) -> Value {
    json!({"isError": true, "content": [{"type": "text", "text": text}]})
}

fn valid_audio_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The web's room tools (tools.ts `roomTools`), what `tools/list` gives a room app.
fn room_tools() -> Value {
    let days = json!({"type": "object", "properties": {"days": {"type": "number", "enum": [7, 14, 30]}}});
    let read = json!({"readOnlyHint": true});
    json!([
        {"name":"deco_chat_file","description":"Audio of this room up to 25 MB, returned as structuredContent.blob.","inputSchema":{"type":"object","properties":{"file_id":{"type":"string","pattern":"^[a-f0-9]{16}$"}},"required":["file_id"]},"annotations":read},
        {"name": "deco_chat_read", "description": "The room: title, doc, epics with tasks, members and the newest messages of a thread (default main).", "inputSchema": {"type": "object", "properties": {"thread": {"type": "string"}, "limit": {"type": "number"}}}, "annotations": read},
        {"name": "deco_chat_post", "description": "Post a message as the person looking at the app (they confirm first).", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}, "thread": {"type": "string"}}, "required": ["text"]}},
        {"name": "deco_chat_add_task", "description": "Add a task to an epic (epic_id) or to the room (main); the person confirms.", "inputSchema": {"type": "object", "properties": {"title": {"type": "string"}, "epic_id": {"type": "string"}}, "required": ["title"]}},
        {"name": "deco_chat_task_status", "description": "Move a task: todo | doing | review | done; the person confirms.", "inputSchema": {"type": "object", "properties": {"task_id": {"type": "string"}, "status": {"type": "string", "enum": ["todo", "doing", "review", "done"]}}, "required": ["task_id", "status"]}},
        {"name": "deco_chat_connections", "description": "The room's MCP connections this person can use, with their tools.", "inputSchema": {"type": "object"}, "annotations": read},
        {"name": "deco_chat_call_connection", "description": "Call a tool of one of the room's MCP connections; tools that aren't read-only ask the person first.", "inputSchema": {"type": "object", "properties": {"connection_id": {"type": "string"}, "tool": {"type": "string"}, "arguments": {"type": "object"}}, "required": ["connection_id", "tool"]}},
        {"name": "deco_chat_ai_spend", "description": "deco.chat's model spend: Jev and the LLMs by event and model, the hub router, the last 30 days and OpenRouter's total for the key. Only in deco.chat's report rooms.", "inputSchema": {"type": "object", "properties": {}}, "annotations": read},
        {"name": "deco_chat_infra", "description": "deco.chat's Worker and site per UTC day for the last `days` days and the `days` before them, oldest first. days: 7, 14 or 30. Only in deco.chat's report rooms.", "inputSchema": days, "annotations": read},
        {"name": "deco_chat_costs", "description": "What deco.chat costs, in USD per UTC day for the last `days` days and the `days` before them, oldest first. days: 7, 14 or 30 (default 30). Only in deco.chat's report rooms.", "inputSchema": days, "annotations": read},
        {"name": "deco_chat_growth", "description": "deco.chat's growth, counts only (no e-mails), per São Paulo day for the last `days` days and the `days` before them. days: 7, 14 or 30 (default 30). Only in deco.chat's report rooms.", "inputSchema": days, "annotations": read},
        {"name": "deco_chat_router_stats", "description": "The hub router A/B (Jev vs Haiku). room: true = this room, every member's router; false = the person's own router in all rooms.", "inputSchema": {"type": "object", "properties": {"room": {"type": "boolean"}}}, "annotations": read},
    ])
}

/// "Name <email>" / "email" / "@vibe" → the email (or the text itself).
fn email_of(who: &str) -> &str {
    match split_from(who) {
        (n, "") => n,
        (_, e) => e,
    }
}

/// The web's roomRead: what `deco_chat_read` answers and the room app's first tool result.
pub fn room_read(room: &Room, args: &Value, me: &str, my_name: &str) -> Value {
    let thread = args["thread"].as_str().unwrap_or("main");
    let limit = args["limit"].as_f64().filter(|n| *n >= 1.0).map_or(50, |n| (n as usize).min(100));
    let name = |email: &str| match &room.live {
        Some(x) => x.name(email),
        None => email.split('@').next().unwrap_or(email).to_string(),
    };
    let task = |t: &crate::api::Task| {
        let status = if !t.status.is_empty() { t.status.as_str() } else if t.done { "done" } else { "todo" };
        json!({"id": t.id, "title": t.title, "status": status, "owner": t.owner.as_deref().map(email_of)})
    };
    let msgs: Vec<_> = room.messages.iter().filter(|m| m.epic_id.as_deref().unwrap_or("main") == thread && !m.deleted).collect();
    let msgs = &msgs[msgs.len().saturating_sub(limit)..];
    json!({
        "room": {"id": room.room_id, "title": room.title},
        "me": {"email": me, "name": if my_name.is_empty() { name(me) } else { my_name.to_string() }},
        "members": room.members.iter().filter_map(|m| m.split_whitespace().next()).map(|e| json!({"email": e, "name": name(e)})).collect::<Vec<_>>(),
        "doc": room.doc,
        "epics": room.epics.iter().filter(|e| !e.archived).map(|e| json!({"id": e.id, "title": e.title, "tasks": e.tasks.iter().map(task).collect::<Vec<_>>()})).collect::<Vec<_>>(),
        // ponytail: the room's own tasks (state roomTasks) are not read by live.rs yet
        "room_tasks": [],
        "messages": msgs.iter().map(|m| json!({
            "id": m.id,
            "from": if m.from == "@vibe" { "@vibe".to_string() } else { name(email_of(&m.from)) },
            "agent": m.by_agent,
            "text": crate::api::display_text(&m.text),
            "at": m.at,
        })).collect::<Vec<_>>(),
    })
}

/// The web's safeOpenLink: http(s) only, no user or password in it.
pub fn safe_link(raw: &str) -> Option<String> {
    let u = reqwest::Url::parse(raw).ok()?;
    (["http", "https"].contains(&u.scheme()) && u.username().is_empty() && u.password().is_none()).then(|| u.to_string())
}

/// The IANA zone (`TZ`, else /etc/localtime's link), like `Intl…timeZone` on the web.
pub fn time_zone() -> String {
    std::env::var("TZ")
        .ok()
        .filter(|z| z.contains('/'))
        .or_else(|| std::fs::read_link("/etc/localtime").ok()?.to_str()?.split_once("zoneinfo/").map(|(_, z)| z.to_string()))
        .unwrap_or_else(|| "UTC".into())
}

impl Bridge {
    pub fn new(conn: Option<String>, tool: String) -> (Self, Sender<String>) {
        let (tx, rx) = channel();
        (Self { conn, tool, rx, legacy: 0, initialized: false, asks: VecDeque::new(), inflight: 0, sent: Value::Null }, tx)
    }

    /// The page's messages since the last frame, answered.
    pub fn drain(&mut self, h: &Host) -> Vec<Do> {
        let msgs: Vec<String> = self.rx.try_iter().take(64).collect();
        msgs.iter().flat_map(|m| self.handle(m, h)).collect()
    }

    /// `ui/notifications/host-context-changed` with what changed (theme, size, …), once the app is initialized.
    pub fn context_changed(&mut self, ctx: &Value) -> Option<Value> {
        if !self.initialized || &self.sent == ctx {
            return None;
        }
        let (Some(new), Some(old)) = (ctx.as_object(), self.sent.as_object()) else { return None };
        let changed: serde_json::Map<String, Value> = new.iter().filter(|(k, v)| old.get(*k) != Some(*v)).map(|(k, v)| (k.clone(), v.clone())).collect();
        self.sent = ctx.clone();
        Some(notify("ui/notifications/host-context-changed", Value::Object(changed)))
    }

    pub fn handle(&mut self, raw: &str, h: &Host) -> Vec<Do> {
        let Ok(v) = serde_json::from_str::<Value>(raw) else { return vec![] };
        let channel = crate::chat_channel::is_id(&h.room.room_id);
        if v["vbEmbed"] == 1 {
            if channel {
                return vec![];
            }
            // an old embed's send(text): a post, asked like any other (its height means nothing in the pane)
            return v["send"].as_str().map(|t| self.post(Value::Null, t, h.thread, h, Shape::Message)).unwrap_or_default();
        }
        let Some(method) = v["method"].as_str().filter(|_| v["jsonrpc"] == "2.0") else { return vec![] };
        let mut id = v.get("id").filter(|i| i.is_string() || i.is_number()).cloned();
        if id.is_none() && LEGACY.contains(&method) {
            self.legacy += 1;
            id = Some(json!(format!("legacy-{}", self.legacy)));
        }
        let p = &v["params"];
        let reply = |result| vec![Do::Reply(rpc_ok(id.clone().unwrap_or_default(), result))];
        match (method, &id) {
            ("ui/initialize", Some(_)) => {
                self.sent = h.context.clone();
                let host_capabilities = if channel {
                    json!({"openLinks": {}, "serverTools": {}, "logging": {}})
                } else {
                    json!({"openLinks": {}, "serverTools": {}, "logging": {}, "message": {"text": {}}, "updateModelContext": {"text": {}, "structuredContent": {}}})
                };
                // the SDK's host answers its only version whatever the app asked for
                reply(json!({
                    "protocolVersion": PROTOCOL,
                    "hostCapabilities": host_capabilities,
                    "hostInfo": {"name": "vibebook", "version": "1"},
                    "hostContext": h.context,
                }))
            }
            ("ui/notifications/initialized", None) if !self.initialized => {
                self.initialized = true;
                let input = Do::Reply(notify("ui/notifications/tool-input", json!({"arguments": {}})));
                let first = match &self.conn {
                    None => Do::Reply(notify("ui/notifications/tool-result", tool_output(room_read(h.room, &json!({}), h.me, h.my_name)))),
                    Some(_) if channel => Do::Reply(notify("ui/notifications/tool-result", tool_error(tr(crate::chat_channel::NOTICE)))),
                    Some(cid) => Do::Run(Job { id: Value::Null, work: Work::Call { cid: cid.clone(), tool: self.tool.clone(), args: json!({}), check: false }, shape: Shape::First }),
                };
                vec![input, first]
            }
            ("ping", Some(_)) => reply(json!({})),
            ("tools/list", Some(_)) => {
                let mut tools = if self.conn.is_none() { room_tools() } else { json!([]) };
                if channel && let Some(tools) = tools.as_array_mut() {
                    tools.retain(|tool| tool["name"] == "deco_chat_read");
                }
                reply(json!({"tools": tools}))
            }
            ("tools/call", Some(id)) => {
                let name = p["name"].as_str().unwrap_or("");
                let args = if p["arguments"].is_object() { p["arguments"].clone() } else { json!({}) };
                self.call(id.clone(), name, &args, h)
            }
            ("ui/message" | "ui/update-model-context", Some(_)) if channel => reply(json!({"isError": true})),
            ("ui/message", Some(id)) => self.message(id.clone(), p, h),
            ("ui/open-link", Some(id)) => match safe_link(p["url"].as_str().unwrap_or("")) {
                Some(url) => vec![Do::Ask(Ask { what: tr("abrir um link").into(), detail: url.clone(), then: Then::Open { id: id.clone(), url }, cancel: rpc_ok(id.clone(), json!({"isError": true})) })],
                None => reply(json!({"isError": true})),
            },
            ("ui/update-model-context", Some(id)) => {
                let text: Vec<&str> = p["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
                let mut text = text.join("\n");
                if text.is_empty() && !p["structuredContent"].is_null() {
                    text = p["structuredContent"].to_string();
                }
                match &self.conn {
                    Some(cid) if !text.is_empty() => {
                        let text: String = text.chars().take(4000).collect();
                        vec![Do::Run(Job { id: id.clone(), work: Work::Context { cid: cid.clone(), tool: self.tool.clone(), text }, shape: Shape::Empty })]
                    }
                    _ => reply(json!({})),
                }
            }
            ("ui/request-display-mode", Some(_)) => reply(json!({"mode": "fullscreen"})),
            (_, None) => vec![], // size-changed, logging, …: nothing to do in a pane
            (m, Some(id)) => vec![Do::Reply(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("Method not found: {m}")}}))],
        }
    }

    /// The web's ui/message: a draft when every text block asks for one, else a post (asked).
    fn message(&mut self, id: Value, p: &Value, h: &Host) -> Vec<Do> {
        let blocks: Vec<&Value> = p["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "text").collect();
        let compose = |b: &&Value| b["_meta"]["deco-chat/compose"] == true || b["_meta"]["vibebook/compose"] == true;
        if !blocks.is_empty() && blocks.iter().all(compose) {
            // a reference block (`deco-chat/reference {label}`) is a quoted passage: a chip above the field, its text
            // before the typed text on send (web drafts.ts quotes); the other blocks go in the field
            let (mut lines, mut quotes) = (Vec::new(), Vec::new());
            for b in &blocks {
                let text = b["text"].as_str().unwrap_or("");
                match b["_meta"]["deco-chat/reference"]["label"].as_str().or(b["_meta"]["vibebook/reference"]["label"].as_str()) {
                    Some(label) if !text.trim().is_empty() => quotes.push((label.to_string(), text.trim().chars().take(4000).collect())),
                    _ => lines.push(text),
                }
            }
            let text: String = lines.join("\n").trim().chars().take(4000).collect();
            if text.is_empty() && quotes.is_empty() {
                return vec![Do::Reply(rpc_ok(id, json!({"isError": true})))];
            }
            return vec![Do::Compose(text, quotes), Do::Reply(rpc_ok(id, json!({})))];
        }
        let text = blocks.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n");
        if text.trim().is_empty() {
            return vec![Do::Reply(rpc_ok(id, json!({})))];
        }
        self.post(id, &text, h.thread, h, Shape::Message)
    }

    /// deco_chat_post (and ui/message): asked, then `msg` by `room.command` as the person.
    fn post(&mut self, id: Value, text: &str, thread: &str, h: &Host, shape: Shape) -> Vec<Do> {
        let text: String = text.trim().chars().take(4000).collect();
        let cancel = if shape == Shape::Message { json!({"isError": true}) } else { tool_error("the person cancelled") };
        if text.is_empty() || (thread != "main" && !h.room.epics.iter().any(|e| e.id == thread)) {
            return vec![Do::Reply(rpc_ok(id, if shape == Shape::Message { cancel } else { tool_error("text and a valid thread (main or an epic id) needed") }))];
        }
        let cmd = json!({"t": "msg", "thread": thread, "text": text, "files": [], "client_id": crate::actions::client_id(), "sent_via": crate::actions::SENT_VIA});
        let job = Job { id: id.clone(), work: Work::Cmd { cmd, ok: "posted" }, shape };
        vec![Do::Ask(Ask { what: tr("postar").into(), detail: text, then: Then::Run(job), cancel: rpc_ok(id, cancel) })]
    }

    fn call(&mut self, id: Value, called: &str, args: &Value, h: &Host) -> Vec<Do> {
        let run = |work| vec![Do::Run(Job { id: id.clone(), work, shape: Shape::Tool })];
        let answer = |v| vec![Do::Reply(rpc_ok(id.clone(), v))];
        let name = called.strip_prefix("vibebook_").map_or_else(|| called.to_string(), |r| format!("deco_chat_{r}"));
        let room = &h.room.room_id;
        if crate::chat_channel::is_id(room) && (self.conn.is_some() || name != "deco_chat_read") {
            return answer(tool_error(tr(crate::chat_channel::NOTICE)));
        }
        // a connection app calls its own connection, as the web's callRemote (no question: the server decides)
        if let Some(cid) = &self.conn {
            return run(Work::Call { cid: cid.clone(), tool: called.into(), args: args.clone(), check: false });
        }
        let thread = |v: &Value| match v.as_str() {
            Some(t) if t != "main" => h.room.epics.iter().any(|e| e.id == t).then(|| t.to_string()),
            _ => Some("main".to_string()),
        };
        let ask = |what: String, detail: String, work: Work, cancel: &str| {
            vec![Do::Ask(Ask { what, detail, then: Then::Run(Job { id: id.clone(), work, shape: Shape::Tool }), cancel: rpc_ok(id.clone(), tool_error(cancel)) })]
        };
        match name.as_str() {
            "deco_chat_file" => match args["file_id"].as_str() {
                Some(id) if valid_audio_id(id) => run(Work::Audio(id.to_owned())),
                _ => answer(tool_error("invalid file_id")),
            },
            "deco_chat_read" => answer(tool_output(room_read(h.room, args, h.me, h.my_name))),
            "deco_chat_ai_spend" => run(Work::Get(format!("/api/metrics/ai-spend?room={room}"))),
            "deco_chat_router_stats" => run(Work::Get(if args["room"] == true { format!("/api/router/stats?room={room}") } else { "/api/router/stats".into() })),
            "deco_chat_infra" | "deco_chat_growth" | "deco_chat_costs" => {
                let days = args["days"].as_u64().filter(|d| [7, 14, 30].contains(d)).unwrap_or(if name == "deco_chat_infra" { 7 } else { 30 });
                run(Work::Get(format!("/api/metrics/{}?room={room}&days={days}", &name["deco_chat_".len()..])))
            }
            "deco_chat_connections" => run(Work::Connections),
            "deco_chat_post" => match thread(&args["thread"]) {
                Some(t) => self.post(id, args["text"].as_str().unwrap_or(""), &t, h, Shape::Tool),
                None => answer(tool_error("text and a valid thread (main or an epic id) needed")),
            },
            "deco_chat_add_task" => {
                let Some(target) = thread(&args["epic_id"]) else { return answer(tool_error("no such epic")) };
                let title: String = args["title"].as_str().unwrap_or("").trim().chars().take(200).collect();
                if title.is_empty() {
                    return answer(tool_error("cancelled"));
                }
                let place = h.room.epics.iter().find(|e| e.id == target).map_or_else(|| tr("sala principal").to_string(), |e| e.title.clone());
                ask(tr("criar uma tarefa").into(), format!("{place}: {title}"), Work::Cmd { cmd: json!({"t": "task.add", "epic": target, "title": title}), ok: "added" }, "cancelled")
            }
            "deco_chat_task_status" => {
                let task = h.room.epics.iter().flat_map(|e| &e.tasks).find(|t| Some(t.id.as_str()) == args["task_id"].as_str());
                let status = args["status"].as_str().filter(|s| ["todo", "doing", "review", "done"].contains(s));
                let (Some(task), Some(status)) = (task, status) else { return answer(tool_error("no such task or bad status")) };
                ask(tr("mover uma tarefa").into(), format!("{} → {status}", task.title), Work::Cmd { cmd: json!({"t": "task.status", "id": task.id, "status": status}), ok: "moved" }, "cancelled")
            }
            "deco_chat_call_connection" => {
                let (Some(cid), Some(tool)) = (args["connection_id"].as_str(), args["tool"].as_str()) else {
                    return answer(tool_error("no such connection/tool for this person"));
                };
                let a = if args["arguments"].is_object() { args["arguments"].clone() } else { json!({}) };
                // ponytail: the question names the connection by id; the web lists them first and shows its title
                let what = trf("usar {tool} em {conn}", &[("tool", tool), ("conn", cid)]);
                ask(what, a.to_string(), Work::Call { cid: cid.into(), tool: tool.into(), args: a, check: true }, "cancelled")
            }
            _ => answer(tool_error(&format!("unknown tool {called}"))),
        }
    }

    /// A finished job's answer to the page (Null: none).
    pub fn finish(job: &Job, r: Value) -> Value {
        match job.shape {
            Shape::First => notify("ui/notifications/tool-result", r),
            _ if job.id.is_null() => Value::Null,
            Shape::Tool => rpc_ok(job.id.clone(), r),
            Shape::Message => rpc_ok(job.id.clone(), if r["isError"] == true { json!({"isError": true}) } else { json!({}) }),
            Shape::Empty => rpc_ok(job.id.clone(), json!({})),
        }
    }
}

/// Runs a job as the person (a background thread): its CallToolResult, an error as a tool error.
pub fn run(work: Work, origin: &str, room: &str) -> Value {
    let conns = |p: &mut crate::person::Person| p.get(&format!("/api/books/{room}/connections"));
    let r = crate::person::with(origin, |p| match work {
        Work::Cmd { cmd, ok } => p.command(room, cmd).map(|_| tool_output(json!(ok))),
        Work::Audio(id) => {
            use base64::Engine;
            // Avoid buffering several songs at once on a playlist preload.
            static AUDIO: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let _guard = AUDIO.lock().unwrap_or_else(|err| err.into_inner());
            let (mime, bytes) = p.app_audio(room, &id)?;
            let mut result = tool_output(json!({"file_id":id, "size":bytes.len(), "type":mime}));
            result["_decoAudioBase64"] = base64::engine::general_purpose::STANDARD.encode(bytes).into();
            Ok(result)
        }
        Work::Get(path) => p.get(&path).map(tool_output),
        Work::Connections => conns(p).map(|v| {
            let list: Vec<Value> = v["connections"].as_array().into_iter().flatten().map(|c| json!({"id": c["id"], "title": c["title"], "scope": c["scope"], "tools": c["tools"]})).collect();
            tool_output(Value::Array(list))
        }),
        Work::Call { cid, tool, args, check } => {
            if check {
                let v = conns(p)?;
                let has = v["connections"].as_array().into_iter().flatten().any(|c| c["id"] == cid.as_str() && c["tools"].as_array().into_iter().flatten().any(|t| t["name"] == tool.as_str()));
                if !has {
                    return Ok(tool_error("no such connection/tool for this person"));
                }
            }
            p.api_post(&format!("/api/books/{room}/connections/{cid}/call"), json!({"name": tool, "arguments": args})).map(|v| v["result"].clone())
        }
        Work::Context { cid, tool, text } => p.api_post(&format!("/api/books/{room}/connections/{cid}/context"), json!({"tool": tool, "text": text})).map(|_| json!({})),
    });
    r.unwrap_or_else(|e| tool_error(&format!("{e:#}")))
}

/// DECO_PROBE: what the bench's app (`bench/apps/bridge-test.html`) shows, as JSON text.
const PAGE_JS: &str = r#"JSON.stringify({ready:document.body.dataset.ready||"",posted:document.body.dataset.posted||"",title:(document.getElementById("title")||{}).textContent||"",status:(document.getElementById("status")||{}).textContent||""})"#;

// ---- the glue in the app: the pane's question, the page's messages each frame, jobs as the person ----

impl crate::App {
    /// Once a frame while an app's webview is up (the pane's or a doc's, by opening `g`): its messages answered, a
    /// changed context sent, scripted probes.
    pub(crate) fn app_bridge(&mut self, ctx: &egui::Context, g: u64, rect: egui::Rect) {
        let thread = match &self.view {
            crate::View::Main => "main".to_string(),
            crate::View::Epic(id) => id.clone(),
        };
        let (Some(a), Some(room)) = (crate::web_app(&mut self.app, &mut self.doc_apps, g), self.room.as_ref()) else { return };
        let Some(view) = a.view.as_ref() else { return };
        let name = if self.my_name.is_empty() { room.live.as_ref().map(|x| x.name(&self.me)).unwrap_or_default() } else { self.my_name.clone() };
        // the web's AppFrame: inline in a doc, fullscreen in the Apps panel
        let mode = if a.inline { "inline" } else { "fullscreen" };
        let compose = !crate::chat_channel::is_id(&room.room_id);
        let context = json!({
            "theme": if ctx.global_style().visuals.dark_mode { "dark" } else { "light" },
            "displayMode": mode,
            "availableDisplayModes": [mode],
            "containerDimensions": {"height": rect.height().round(), "width": rect.width().round()},
            "locale": if crate::i18n::english() { "en-US" } else { "pt-BR" },
            "timeZone": time_zone(),
            "platform": "desktop",
            "user": {"email": self.me, "name": name},
            "room": {"id": room.room_id, "title": room.title},
            "toolInfo": {"tool": a.tool},
            "deco-chat/compose": compose,
            "vibebook/compose": compose,
        });
        let h = Host { room, me: &self.me, my_name: &name, thread: &thread, context };
        let mut todo = a.bridge.drain(&h);
        if let Some(n) = a.bridge.context_changed(&h.context) {
            todo.push(Do::Reply(n));
        }
        if self.probe.is_some() {
            // the bench reads the page (and presses its post button once it shows the room)
            if let Some(s) = a.page_eval.as_ref().and_then(|c| c.lock().unwrap_or_else(|e| e.into_inner()).take()) {
                a.page = serde_json::from_str::<String>(&s).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
            }
            // again every 20 frames: wry drops the callback of a script sent before the page loaded
            if ctx.cumulative_frame_nr() % 20 == 0 {
                a.page_eval = Some(crate::apps::eval(view, PAGE_JS));
            }
            if a.page["ready"] == "1" {
                self.hits.insert("app_ready".into(), rect);
                if !a.poked && self.probe.as_ref().is_some_and(|p| p.name == "write_app_post") {
                    a.poked = true;
                    let _ = view.evaluate_script("document.getElementById('post').click()");
                }
            }
        }
        for d in todo {
            match d {
                Do::Reply(v) => self.app_send(g, &v),
                Do::Ask(q) => match crate::web_app(&mut self.app, &mut self.doc_apps, g) {
                    Some(a) if a.bridge.asks.len() < MAX => a.bridge.asks.push_back(q),
                    _ => self.app_send(g, &q.cancel),
                },
                Do::Run(job) => self.app_run(g, job),
                Do::Compose(text, quotes) => {
                    // the web's: the text goes after what the field holds, each passage as its chip
                    self.draft.push_str(&text);
                    for (label, text) in quotes {
                        self.comp.quote(crate::composer::Quote { label, text });
                    }
                }
            }
        }
    }

    fn app_send(&mut self, g: u64, v: &Value) {
        if let Some(view) = crate::web_app(&mut self.app, &mut self.doc_apps, g).and_then(|a| a.view.as_ref()).filter(|_| !v.is_null()) {
            crate::apps::reply(view, v);
        }
    }

    /// A job as the person on its own thread; its answer comes back as `Job::App` (app_answered).
    fn app_run(&mut self, g: u64, job: Job) {
        let Some(a) = crate::web_app(&mut self.app, &mut self.doc_apps, g) else { return };
        let room = self.room_id.clone().unwrap_or_default();
        // probes don't write, except the bench's write_* checks against its local server
        let swallowed = self.probe.as_ref().is_some_and(|p| !crate::actions::probe_writes(&p.name));
        if swallowed || a.bridge.inflight >= MAX {
            let why = if swallowed { "probe: not sent" } else { "This app already has too many pending requests" };
            let v = Bridge::finish(&job, tool_error(why));
            return self.app_send(g, &v);
        }
        a.bridge.inflight += 1;
        let origin = crate::jobs::origin();
        self.nav.jobs.run(crate::jobs::Job::App(g), move || Ok(Bridge::finish(&job, run(job.work.clone(), &origin, &room))));
    }

    pub(crate) fn app_answered(&mut self, g: u64, r: Result<Value, String>) {
        let Some(a) = crate::web_app(&mut self.app, &mut self.doc_apps, g) else { return };
        a.bridge.inflight = a.bridge.inflight.saturating_sub(1);
        if let Ok(v) = r {
            self.app_send(g, &v);
        }
    }

    /// The web's "Permissão do app": "Este app quer {what}, como você:", the detail, Cancelar / Permitir.
    pub(crate) fn app_question(&mut self, ui: &mut egui::Ui, g: u64, p: &crate::theme::Palette) {
        let Some(q) = crate::web_app(&mut self.app, &mut self.doc_apps, g).and_then(|a| a.bridge.asks.front()) else { return };
        let (what, detail) = (q.what.clone(), q.detail.clone());
        let (mut allow, mut cancel) = (false, false);
        egui::Frame::new().inner_margin(12).show(ui, |ui| {
            egui::Frame::new().fill(p.card).stroke(egui::Stroke::new(1.0, p.border)).corner_radius(radius::CONTROL).inner_margin(12).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new(trf("Este app quer {what}, como você:", &[("what", &what)])).size(14.0).color(p.foreground));
                ui.add_space(6.0);
                egui::ScrollArea::vertical().max_height(128.0).show(ui, |ui| {
                    ui.label(egui::RichText::new(&detail).monospace().size(12.0).color(p.foreground));
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let c = crate::panels::button(ui, tr("Cancelar"), false, p);
                    let a = crate::panels::button(ui, tr("Permitir"), true, p);
                    self.hits.insert("app_cancel".into(), c.rect);
                    self.hits.insert("app_allow".into(), a.rect);
                    (cancel, allow) = (c.clicked(), a.clicked());
                });
            });
        });
        if !(allow || cancel) {
            return;
        }
        let Some(q) = crate::web_app(&mut self.app, &mut self.doc_apps, g).and_then(|a| a.bridge.asks.pop_front()) else { return };
        match (allow, q.then) {
            (true, Then::Run(job)) => self.app_run(g, job),
            (true, Then::Open { id, url }) => {
                let _ = crate::open_url(&url);
                self.app_send(g, &rpc_ok(id, json!({})));
            }
            (false, _) => self.app_send(g, &q.cancel),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{Epic, Message};

    fn room() -> Room {
        let msg = |id, epic: Option<&str>, from: &str, text: &str| Message {
            id, at: "2026-11-30T12:00:00Z".into(), epic_id: epic.map(String::from), from: from.into(), by_agent: false, from_agent: None, text: text.into(),
            reply_to: None, reply_quote: None, choices: None, files: vec![], card: None, reactions: None, via: None, tag: None, edited: false, deleted: false, poll: None,
            quiet: false, for_who: None, client_id: None, sent_via: None, agent_model: None, bot: None, mentions: None,
        };
        Room {
            room_id: "r1".into(),
            title: "Sala".into(),
            epics: vec![Epic { id: "e1".into(), title: "Épico".into(), archived: false, status: String::new(), from_message_id: None, owner: None, doc: None,
                tasks: vec![crate::api::Task { id: "t1".into(), title: "Tarefa".into(), done: false, owner: Some("Ana <ana@x.test>".into()), status: "doing".into() }], pinned: false, created: None, last: None, done: false, prod: None, can_kill: None }],
            messages: vec![msg(1, None, "Ana <ana@x.test>", "oi"), msg(2, Some("e1"), "@vibe", "no épico")],
            members: vec!["ana@x.test @ana".into()],
            ..Default::default()
        }
    }

    fn host(r: &Room) -> Host<'_> {
        Host { room: r, me: "ana@x.test", my_name: "Ana", thread: "main", context: json!({"theme": "light"}) }
    }

    fn one(b: &mut Bridge, r: &Room, msg: Value) -> Vec<Do> {
        b.handle(&msg.to_string(), &host(r))
    }

    #[test]
    fn audio_file_is_room_scoped() {
        assert!(valid_audio_id("0123456789abcdef"));
        for bad in ["", "0123456789ABCDEF", "../0123456789abc", "0123456789abcdef0"] {
            assert!(!valid_audio_id(bad));
        }
        assert!(room_tools().as_array().unwrap().iter().any(|t| t["name"] == "deco_chat_file"));
    }

    #[test]
    fn channel_apps_read_without_opening_a_write_or_compose_prompt() {
        let mut r = room();
        r.room_id = "ch0123456789abcdef0123".into();
        let (mut bridge, _tx) = Bridge::new(None, "painel".into());
        let call = |method: &str, params: Value| json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let d = one(&mut bridge, &r, call("ui/initialize", json!({})));
        let [Do::Reply(v)] = &d[..] else { panic!("expected initialization") };
        assert!(v["result"]["hostCapabilities"].get("message").is_none());
        let d = one(&mut bridge, &r, call("tools/list", json!({})));
        let [Do::Reply(v)] = &d[..] else { panic!("expected tools") };
        let tools = v["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["name"], "deco_chat_read");
        let d = one(&mut bridge, &r, call("tools/call", json!({"name": "vibebook_read"})));
        let [Do::Reply(v)] = &d[..] else { panic!("expected the read result") };
        assert_eq!(v["result"]["structuredContent"]["room"]["title"], "Sala");
        for (method, params) in [
            ("tools/call", json!({"name": "deco_chat_post", "arguments": {"text": "x"}})),
            ("tools/call", json!({"name": "deco_chat_add_task", "arguments": {"title": "x"}})),
            ("ui/message", json!({"content": [{"type": "text", "text": "x", "_meta": {"deco-chat/compose": true}}]})),
        ] {
            let d = one(&mut bridge, &r, call(method, params));
            let [Do::Reply(v)] = &d[..] else { panic!("must refuse {method}") };
            assert_eq!(v["result"]["isError"], true);
        }
        assert!(one(&mut bridge, &r, json!({"vbEmbed": 1, "send": "x"})).is_empty());
    }

    #[test]
    fn initialize_read_and_first_result() {
        let r = room();
        let (mut b, _tx) = Bridge::new(None, "painel".into());
        let d = one(&mut b, &r, json!({"jsonrpc": "2.0", "id": 1, "method": "ui/initialize", "params": {"protocolVersion": PROTOCOL}}));
        let [Do::Reply(v)] = &d[..] else { panic!() };
        assert_eq!(v["result"]["protocolVersion"], PROTOCOL);
        assert_eq!(v["result"]["hostContext"]["theme"], "light");
        let d = one(&mut b, &r, json!({"jsonrpc": "2.0", "method": "ui/notifications/initialized"}));
        let [Do::Reply(input), Do::Reply(first)] = &d[..] else { panic!() };
        assert_eq!(input["method"], "ui/notifications/tool-input");
        assert_eq!(first["params"]["structuredContent"]["room"]["title"], "Sala");
        // old names run the new tools; thread filter; task status and owner as the web's
        let d = one(&mut b, &r, json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "vibebook_read", "arguments": {"thread": "e1"}}}));
        let [Do::Reply(v)] = &d[..] else { panic!() };
        let s = &v["result"]["structuredContent"];
        assert_eq!(s["messages"][0]["text"], "no épico");
        assert_eq!(s["messages"][0]["from"], "@vibe");
        assert_eq!(s["epics"][0]["tasks"][0]["status"], "doing");
        assert_eq!(s["epics"][0]["tasks"][0]["owner"], "ana@x.test");
        assert_eq!(s["members"][0]["email"], "ana@x.test");
        // a theme change goes to the app as host-context-changed with just that key
        let n = b.context_changed(&json!({"theme": "dark"})).unwrap();
        assert_eq!(n["params"], json!({"theme": "dark"}));
        assert!(b.context_changed(&json!({"theme": "dark"})).is_none());
    }

    #[test]
    fn writes_ask_first() {
        let r = room();
        let (mut b, _tx) = Bridge::new(None, "painel".into());
        // a legacy request without an id gets one
        let d = one(&mut b, &r, json!({"jsonrpc": "2.0", "method": "tools/call", "params": {"name": "deco_chat_post", "arguments": {"text": " oi "}}}));
        let [Do::Ask(a)] = &d[..] else { panic!() };
        assert_eq!((a.what.as_str(), a.detail.as_str()), (tr("postar"), "oi"));
        let Then::Run(j) = &a.then else { panic!() };
        assert_eq!(j.id, "legacy-1");
        assert!(matches!(&j.work, Work::Cmd { cmd, .. } if cmd["t"] == "msg" && cmd["thread"] == "main" && cmd["sent_via"] == crate::actions::SENT_VIA));
        assert_eq!(a.cancel["result"]["isError"], true);
        // an unknown thread is refused without a question
        let d = one(&mut b, &r, json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "deco_chat_post", "arguments": {"text": "x", "thread": "nope"}}}));
        assert!(matches!(&d[..], [Do::Reply(v)] if v["result"]["isError"] == true));
        let d = one(&mut b, &r, json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "deco_chat_task_status", "arguments": {"task_id": "t1", "status": "done"}}}));
        assert!(matches!(&d[..], [Do::Ask(a)] if a.detail == "Tarefa → done"));
        // links: http(s) only, asked
        let d = one(&mut b, &r, json!({"jsonrpc": "2.0", "id": 5, "method": "ui/open-link", "params": {"url": "javascript:alert(1)"}}));
        assert!(matches!(&d[..], [Do::Reply(v)] if v["result"]["isError"] == true));
        let d = one(&mut b, &r, json!({"jsonrpc": "2.0", "id": 6, "method": "ui/open-link", "params": {"url": "https://deco.cx"}}));
        assert!(matches!(&d[..], [Do::Ask(_)]));
        // a draft goes to the composer, no question
        let d = one(&mut b, &r, json!({"jsonrpc": "2.0", "id": 7, "method": "ui/message", "params": {"role": "user", "content": [{"type": "text", "text": "rascunho", "_meta": {"deco-chat/compose": true}}]}}));
        assert!(matches!(&d[..], [Do::Compose(t, q), Do::Reply(_)] if t == "rascunho" && q.is_empty()));
        // a reference block is a quoted passage (a chip), not text in the field
        let quote = json!({"type": "text", "text": "> «trecho»\n", "_meta": {"deco-chat/compose": true, "deco-chat/reference": {"label": "§3 · Parágrafo"}}});
        let d = one(&mut b, &r, json!({"jsonrpc": "2.0", "id": 9, "method": "ui/message", "params": {"role": "user", "content": [quote]}}));
        assert!(matches!(&d[..], [Do::Compose(t, q), Do::Reply(_)] if t.is_empty() && q[..] == [("§3 · Parágrafo".to_string(), "> «trecho»".to_string())]));
        // unknown requests get Method not found; non-JSON-RPC is dropped
        let d = one(&mut b, &r, json!({"jsonrpc": "2.0", "id": 8, "method": "sampling/createMessage"}));
        assert!(matches!(&d[..], [Do::Reply(v)] if v["error"]["code"] == -32601));
        assert!(b.handle("not json", &host(&r)).is_empty());
    }

    #[test]
    fn connection_apps_call_their_connection() {
        let r = room();
        let (mut b, _tx) = Bridge::new(Some("abcdef012345".into()), "board".into());
        let d = one(&mut b, &r, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "list_items", "arguments": {"q": 1}}}));
        assert!(matches!(&d[..], [Do::Run(Job { work: Work::Call { cid, tool, check: false, .. }, .. })] if cid == "abcdef012345" && tool == "list_items"));
        let d = one(&mut b, &r, json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
        assert!(matches!(&d[..], [Do::Reply(v)] if v["result"]["tools"] == json!([])));
    }
}
