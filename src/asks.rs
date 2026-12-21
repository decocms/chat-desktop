//! Your Claude's questions (the plugin's hooks: ⏸ permission or plan, ❓ question), as the web reads them
//! (decocms/chat `web/features/composer/asks.ts`, `chat-interactive/eligibility.ts`, `chat-interactive/permissionInput.ts`,
//! `shared/approveRules.ts`): which ones wait on you, what they show before you approve, the rule "Aprovar sempre" makes,
//! and the line an answered one leaves in the thread. Pure: nothing here draws or sends (askbar.rs does).

use crate::actions::{answer_of, author};
use crate::api::{Message, Room};
use crate::i18n::{tr, trf};
use crate::inbox::{Choices, choices_in};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// Too old to answer in the room: whatever asked it stopped waiting (web shared/room.ts ASK_LIFE_MS).
pub const LIFE_MS: i64 = 15 * 60_000;
/// A field's value longer than this shows cut, all of it on a click and in its tooltip (web FIELD_LIMIT).
pub const FIELD_LIMIT: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Permission,
    Plan,
    Question,
}

impl Kind {
    /// The request's title (web ComposerAsk titleOf).
    pub fn title(self) -> &'static str {
        match self {
            Kind::Permission => "Seu Claude pede permissão",
            Kind::Plan => "Seu Claude quer seguir com este plano",
            Kind::Question => "Seu Claude pergunta",
        }
    }

    /// What it is in a word, when it has no header of its own (web tabOf, AskLine's subject).
    pub fn word(self) -> &'static str {
        match self {
            Kind::Permission => "Permissão",
            Kind::Plan => "Plano",
            Kind::Question => "Pergunta",
        }
    }
}

// ---- the text (web askView, permissionInput.ts) ----

/// What a request shows: its kind, a short header (a tool, a question's header) and the body (Markdown).
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub kind: Kind,
    pub header: String,
    pub body: String,
}

impl View {
    pub fn subject(&self) -> String {
        if self.header.is_empty() { tr(self.kind.word()).to_string() } else { self.header.clone() }
    }
}

const PERMISSION: &str = "⏸ Seu Claude pede permissão";
const PLAN: &str = "⏸ Seu Claude quer seguir";
const QUESTION: &str = "❓ Seu Claude pergunta";

/// `**x**` at the start of `s`: x, and what follows.
fn bold(s: &str) -> Option<(&str, &str)> {
    let (x, after) = s.strip_prefix("**")?.split_once("**")?;
    (!x.is_empty() && !x.contains('*')).then_some((x, after))
}

pub fn view(text: &str) -> View {
    let mut text = text;
    let end = text.trim_end();
    if let Some(cut) = end.strip_suffix('.').unwrap_or(end).strip_suffix("Só vale a resposta da sua conta logada aqui") {
        text = cut.trim_end_matches('\n');
    }
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    let rest = rest.trim();
    let both = |a: &str, b: &str| [a, b].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n");
    if text.starts_with(PLAN) {
        return View { kind: Kind::Plan, header: String::new(), body: rest.to_string() };
    }
    if text.starts_with('⏸') {
        // "⏸ Seu Claude pede permissão: **Bash** · Publica o tema\n`shopify theme push`"
        let head = first.strip_prefix(PERMISSION).map_or(first, |h| h.strip_prefix(':').unwrap_or(h).trim_start());
        let (tool, about) = match bold(head) {
            Some((tool, after)) => {
                let after = after.trim_start();
                (tool, after.strip_prefix('·').unwrap_or(after).trim())
            }
            None => ("", head.trim()),
        };
        return View { kind: Kind::Permission, header: tool.to_string(), body: both(about, rest) };
    }
    // the runner's question from a terminal menu has it on the first line
    let inline = first.strip_prefix("❓ Seu Claude pergunta no terminal:").map_or("", str::trim);
    let header = first.match_indices('·').find_map(|(i, d)| bold(first[i + d.len()..].trim_start())).map_or("", |b| b.0);
    View { kind: Kind::Question, header: header.to_string(), body: both(inline, rest) }
}

/// What a permission will do, read from its code line.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    None,
    Code(String),
    Fields(Vec<(String, String)>),
}

/// A JSON object's entries in the order they came (serde_json's own map sorts them).
struct Entries(Vec<(String, Value)>);

impl<'de> serde::Deserialize<'de> for Entries {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Entries;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(self, mut m: M) -> Result<Entries, M::Error> {
                let mut out: Vec<(String, Value)> = vec![];
                while let Some((k, v)) = m.next_entry::<String, Value>()? {
                    out.retain(|e| e.0 != k); // a repeated key: the last one counts, as JSON.parse
                    out.push((k, v));
                }
                Ok(Entries(out))
            }
        }
        d.deserialize_map(V)
    }
}

fn flat(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) if a.iter().all(|i| !matches!(i, Value::Null | Value::Array(_) | Value::Object(_))) => a.iter().map(flat).collect::<Vec<_>>().join(", "),
        v => v.to_string(),
    }
}

fn blank(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

fn from_fields(fields: Vec<(String, String)>) -> Input {
    let mut kept: Vec<_> = fields.into_iter().filter(|(_, v)| !v.trim().is_empty()).collect();
    match kept.len() {
        0 => Input::None,
        1 => Input::Code(kept.remove(0).1),
        _ => Input::Fields(kept),
    }
}

/// `key: value`, the hook's short fields (web PAIR).
fn pair(s: &str) -> Option<(String, String)> {
    let (k, v) = s.split_once(": ")?;
    let word = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
    ((1..=60).contains(&k.len()) && k.chars().all(word)).then(|| (k.to_string(), v.to_string()))
}

/// A permission's input from its code line, without the backticks (web permissionInput). Bash is a command.
pub fn input(raw: &str, tool: &str) -> Input {
    let text = raw.trim();
    let inner = |open, close| text.strip_prefix(open).and_then(|t: &str| t.strip_suffix(close)).is_some_and(|t: &str| t.trim().is_empty());
    if ["", "null", "undefined", "\"\"", "''"].contains(&text) || inner('{', '}') || inner('[', ']') {
        return Input::None;
    }
    if tool == "Bash" {
        return Input::Code(text.into());
    }
    if text.starts_with('{') {
        // cut JSON (the hook keeps 220 characters) shows as it is
        return match serde_json::from_str::<Entries>(text) {
            Ok(e) => from_fields(e.0.iter().filter(|(_, v)| !blank(v)).map(|(k, v)| (k.clone(), flat(v))).collect()),
            Err(_) => Input::Code(text.into()),
        };
    }
    if text.starts_with(['[', '"']) {
        return match serde_json::from_str::<Value>(text) {
            Ok(v) if blank(&v) => Input::None,
            Ok(v) => Input::Code(flat(&v)),
            Err(_) => Input::Code(text.into()),
        };
    }
    match text.split(" · ").map(pair).collect::<Option<Vec<_>>>() {
        Some(pairs) => from_fields(pairs),
        None => Input::Code(text.into()),
    }
}

/// A permission's body in two: what Claude says it does (Markdown), and its input (the last line, in backticks).
pub fn parts(body: &str, tool: &str) -> (String, Input) {
    let t = body.trim_end();
    let start = t.rfind('\n').map_or(0, |i| i + 1);
    let line = t[start..].trim_start_matches([' ', '\t']);
    match line.strip_prefix('`').and_then(|l| l.strip_suffix('`')).filter(|l| !l.contains('`')) {
        Some(raw) => (body[..start].trim().to_string(), input(raw, tool)),
        None => (body.to_string(), Input::None),
    }
}

/// `value` cut to `limit` characters, the last one "…" (the web cuts by UTF-16 units; a character here is never halved).
pub fn cut(value: &str, limit: usize) -> String {
    if value.chars().count() <= limit { value.to_string() } else { value.chars().take(limit - 1).chain(['…']).collect() }
}

// ---- "Aprovar sempre" (web shared/approveRules.ts) ----

/// A permission ask's tool and the hosts of the URLs in its input (the hook's `target`).
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub tool: String,
    pub hosts: Vec<String>,
}

/// A rule: the tool it approves and, when it has one, the host of its URLs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Rule {
    pub tool: String,
    pub host: Option<String>,
}

const TOOL_MAX: usize = 200;
const HOSTS_MAX: usize = 20;
const HOST_MAX: usize = 253;

fn hostname(s: &str) -> String {
    let s = s.trim().to_lowercase();
    s.strip_suffix('.').map(String::from).unwrap_or(s)
}

/// The `target` of a question's choices, or None when it is missing or not that shape (web permissionTarget).
pub fn target(v: &Value) -> Option<Target> {
    let len = |s: &str| s.encode_utf16().count();
    let tool = v["tool"].as_str().filter(|t| !t.trim().is_empty() && len(t) <= TOOL_MAX)?;
    let hosts: &[Value] = match v.get("hosts") {
        None => &[],
        Some(h) => h.as_array()?,
    };
    if hosts.len() > HOSTS_MAX {
        return None;
    }
    let mut out: Vec<String> = vec![];
    for h in hosts {
        let h = hostname(h.as_str().filter(|h| !h.trim().is_empty() && len(h) <= HOST_MAX)?);
        if !out.contains(&h) {
            out.push(h);
        }
    }
    Some(Target { tool: tool.trim().into(), hosts: out })
}

/// The server takes this rule (web ruleProblem): never Bash, a plan or a question; a prefix rule names its MCP server.
fn valid(r: &Rule) -> bool {
    let bare = r.tool.strip_suffix('*').unwrap_or(&r.tool);
    let chars = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "_.:-".contains(c));
    if r.tool.len() > TOOL_MAX || !chars(bare) || ["Bash", "ExitPlanMode", "AskUserQuestion"].contains(&r.tool.as_str()) {
        return false;
    }
    // mcp__<server>__…: the server's name starts with a letter or a digit
    let mcp = |t: &str| t.strip_prefix("mcp__").is_some_and(|s| s.starts_with(|c: char| c.is_ascii_alphanumeric()) && s[1..].split_once("__").is_some_and(|(server, _)| !server.contains(':')));
    if r.tool.ends_with('*') && !mcp(bare) {
        return false;
    }
    let Some(host) = &r.host else { return true };
    let bare = host.strip_prefix("*.").unwrap_or(host);
    let word = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    let label = |l: &str| (1..=63).contains(&l.len()) && l.starts_with(word) && l.ends_with(word) && l.chars().all(|c| word(c) || c == '-');
    bare.len() <= HOST_MAX && bare.split('.').all(label) && (!host.starts_with("*.") || bare.contains('.'))
}

/// The rule "Aprovar sempre" makes: the tool, and its host when every URL of the input has the same one. None when no
/// rule may approve it (Bash, URLs on two hosts, an invalid name).
pub fn proposed_rule(t: &Target) -> Option<Rule> {
    let mut hosts: Vec<String> = t.hosts.iter().map(|h| hostname(h)).collect();
    hosts.sort();
    hosts.dedup();
    if hosts.len() > 1 {
        return None;
    }
    let rule = Rule { tool: t.tool.trim().into(), host: hosts.pop().filter(|h| !h.is_empty()) };
    valid(&rule).then_some(rule)
}

impl Rule {
    /// "Aprovar sempre para studio.decocms.com", or the tool's name when the rule has no host (web alwaysLabel).
    pub fn always_label(&self) -> String {
        trf("Aprovar sempre para {target}", &[("target", self.host.as_ref().unwrap_or(&self.tool))])
    }

    /// What it approves, in words (web ruleText).
    pub fn text(&self) -> String {
        match &self.host {
            Some(host) => trf("{tool} em {host}", &[("tool", &self.tool), ("host", host)]),
            None => trf("{tool}, qualquer entrada", &[("tool", &self.tool)]),
        }
    }

    /// `approveRule.add` / `approveRule.del` for it.
    pub fn command(&self, t: &str) -> Value {
        json!({"t": t, "tool": self.tool, "host": self.host})
    }

    /// One of the room's rules of yours (state `approveRules`), with how many asks it approved and when it last did.
    pub fn saved(v: &Value) -> Option<(Rule, u64, Option<i64>)> {
        let rule = Rule { tool: v["tool"].as_str()?.into(), host: v["host"].as_str().filter(|h| !h.is_empty()).map(Into::into) };
        Some((rule, v["hits"].as_f64().unwrap_or(0.0) as u64, v["last_at"].as_f64().map(|t| t as i64)))
    }
}

// ---- which ones wait on you (web composerAsks, askDone, threadBody) ----

/// A question of your Claude that waits on you.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub id: i64,
    pub thread: String,
    pub view: View,
    pub choices: Choices,
    pub rule: Option<Rule>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Approved,
    Denied,
    Answered,
    /// It went to the terminal: closed there, or too old to answer here.
    Terminal,
    /// You closed it here without an answer.
    Dismissed,
}

/// How an answered or closed question ended: its line in the thread (web AskLine).
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub state: State,
    /// The answer, or the reason typed with a deny.
    pub label: String,
    /// When (the message's `at`).
    pub at: String,
    pub view: View,
}

impl Done {
    pub fn text(&self) -> String {
        match self.state {
            State::Approved => tr("Aprovado").into(),
            State::Denied if self.label.is_empty() => tr("Negado").into(),
            State::Denied => format!("{}: {}", tr("Negado"), self.label),
            State::Answered => self.label.clone(),
            State::Terminal => tr("foi pro terminal").into(),
            State::Dismissed => tr("Fechado sem resposta").into(),
        }
    }

    /// An approved permission: consecutive ones of one agent are one line (web approvedPermission).
    pub fn approval(&self) -> bool {
        self.state == State::Approved && self.view.kind == Kind::Permission
    }
}

/// A thread's questions of your Claude: the open ones, and what the body draws in place of the others.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thread {
    /// Oldest first.
    pub open: Vec<Ask>,
    /// Messages the body leaves out: an open question (None: the composer holds it) and your answer to one (its line says it).
    pub hidden: HashMap<i64, Option<i64>>,
    /// The answered or closed ones, by message id.
    pub done: HashMap<i64, Done>,
    /// Those of `done` that keep a row of their own (web askLines "alone"): one that started a thread, or has a reply in
    /// this thread other than its answer. The others fold with the system lines around them.
    pub alone: std::collections::HashSet<i64>,
}

impl Thread {
    /// How an answered question is drawn among the system lines (web askLines), None for any other message.
    pub fn line(&self, m: &Message) -> Option<crate::notices::AskLine> {
        use crate::notices::AskLine;
        self.done.contains_key(&m.id).then(|| if self.alone.contains(&m.id) { AskLine::Alone } else { AskLine::Group })
    }
}

/// A question of your Claude, from its message: whether it is still open does not matter here (web ownAsk).
pub fn own(m: &Message, me: &str) -> Option<Choices> {
    let hook = [PERMISSION, PLAN, QUESTION].iter().any(|o| m.text.starts_with(o));
    if !m.by_agent || !hook || me.is_empty() || author(m) != me {
        return None;
    }
    choices_in(m.choices.as_ref()?)
}

/// What "Aprovar sempre" would make for this question (web askRule): a permission with a target, nothing else.
pub fn rule_of(v: &View, c: &Choices) -> Option<Rule> {
    (v.kind == Kind::Permission).then_some(c.target.as_ref()).flatten().and_then(proposed_rule)
}

/// The text starts with one of these words (the web's `/^\s*(…)\b/i`, whose `\b` knows only ASCII word characters).
fn starts_with_word(text: &str, words: &[&str]) -> Option<usize> {
    let lead = text.len() - text.trim_start().len();
    let t = &text[lead..];
    words.iter().find(|w| t.get(..w.len()).is_some_and(|s| s.eq_ignore_ascii_case(w)) && !t.as_bytes().get(w.len()).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')).map(|w| lead + w.len())
}

/// What the server's `permission_wait` reads as an approval; any other answer to a permission or a plan is a deny.
pub fn approves(text: &str) -> bool {
    starts_with_word(text, &["aprovar", "aprovo", "sim", "yes", "allow", "approve", "ok"]).is_some()
}

/// The text the composer sends as your reply to `parent` (web askReplyText). A reply to your Claude's permission or
/// plan is a deny unless it is exactly one of its options: "ok, mas espera" would be read as an approval, so a typed
/// answer goes with "Negar: " first.
pub fn reply_text(parent: Option<&Message>, me: &str, text: &str) -> String {
    let Some((m, c)) = parent.and_then(|m| Some((m, own(m, me)?))) else { return text.into() };
    let typed = text.trim();
    if view(&m.text).kind == Kind::Question || typed.is_empty() || c.options.iter().any(|o| o == typed) || starts_with_word(typed, &["negar"]).is_some() {
        return text.into();
    }
    format!("Negar: {typed}")
}

fn done_of(m: &Message, c: &Choices, answer: Option<&Message>, now: i64) -> Option<Done> {
    let v = view(&m.text);
    let done = |state, label: String, at: &str| Some(Done { state, label, at: at.into(), view: v.clone() });
    if let Some(a) = answer {
        let text = crate::api::display_text(&a.text).split_whitespace().collect::<Vec<_>>().join(" ");
        return if v.kind == Kind::Question {
            done(State::Answered, cut(&text, 80), &a.at)
        } else if approves(&text) {
            done(State::Approved, String::new(), &a.at)
        } else {
            let reason = starts_with_word(&text, &["negar"]).map_or(text.as_str(), |n| text[n..].trim_start_matches(':').trim_start());
            done(State::Denied, cut(reason, 80), &a.at)
        };
    }
    if c.auto {
        done(State::Approved, String::new(), &m.at) // "Aprovar tudo", or a rule, approved it on the server
    } else if c.dismissed {
        done(State::Dismissed, String::new(), &m.at)
    } else if c.closed || now - crate::live_ui::ts(m) > LIFE_MS {
        done(State::Terminal, String::new(), &m.at)
    } else {
        None
    }
}

/// The questions of your Claude in `thread` of a live room. Nothing for a room read without its live channel: an
/// answer could not reach it, so its messages stay as they are.
pub fn thread(room: &Room, thread: &str, now: i64) -> Thread {
    let mut out = Thread::default();
    let Some(live) = room.live.as_ref() else { return out };
    let (me, member) = (live.me.as_str(), live.members.contains(&live.me));
    let here = |m: &Message| m.epic_id.as_deref().unwrap_or("main") == thread;
    for m in room.messages.iter().chain(&live.origins) {
        let Some(c) = own(m, me).filter(|_| !m.deleted) else { continue };
        let answer = answer_of(room, m);
        if let Some(a) = answer.filter(|a| here(a)) {
            out.hidden.insert(a.id, Some(m.id));
        }
        if !here(m) {
            continue;
        }
        match done_of(m, &c, answer, now) {
            Some(d) => {
                // one that started a thread, or has a reply here other than its own answer, keeps its own row (the
                // thread's card hangs under it); only a reply in the same thread counts
                let started = room.epics.iter().any(|e| e.from_message_id == Some(m.id));
                let replied = room.messages.iter().any(|r| r.reply_to == Some(m.id) && Some(r.id) != answer.map(|a| a.id) && here(r));
                if started || replied {
                    out.alone.insert(m.id);
                }
                out.done.insert(m.id, d);
            }
            None if member => {
                let view = view(&m.text);
                let rule = rule_of(&view, &c);
                out.hidden.insert(m.id, None);
                out.open.push(Ask { id: m.id, thread: thread.into(), view, choices: c, rule });
            }
            None => {}
        }
    }
    out.open.sort_by_key(|a| a.id);
    out.open.dedup_by_key(|a| a.id);
    out
}

/// A run of approved permissions as one line (web approvalSummary, AskRun): "Aprovado 12 · Bash ×8 · Read ×3 · +2 · server".
pub fn approvals_text(run: &[&Done]) -> (String, String) {
    let mut tools: Vec<(String, usize)> = vec![];
    let mut servers: Vec<String> = vec![];
    for d in run {
        // mcp__<server>__<tool>: the server is a label of its own (web permissionTool)
        let (tool, server) = match d.view.header.strip_prefix("mcp__").and_then(|r| r.get(1..)?.find("__").map(|i| (&r[..i + 1], &r[i + 3..]))) {
            Some((server, tool)) if !tool.is_empty() => (tool.to_string(), Some(server.to_string())),
            _ => (d.view.subject(), None),
        };
        match tools.iter_mut().find(|t| t.0 == tool) {
            Some(t) => t.1 += 1,
            None => tools.push((tool, 1)),
        }
        if let Some(s) = server.filter(|s| !servers.contains(s)) {
            servers.push(s);
        }
    }
    tools.sort_by_key(|t| std::cmp::Reverse(t.1));
    let mut rest: Vec<String> = tools.iter().take(2).map(|(t, n)| if *n > 1 { format!("{t} ×{n}") } else { t.clone() }).collect();
    if tools.len() > 2 {
        rest.push(format!("+{}", tools.len() - 2));
    }
    rest.extend(servers);
    (trf("Aprovado {n}", &[("n", &run.len().to_string())]), rest.join(" · "))
}

/// How many of your agents' questions wait on you, in every room (web user-center/asks.ts agentAsks: `a<message>`).
pub fn waiting(waits: &[crate::api::Wait]) -> usize {
    let refs: HashSet<_> = waits.iter().filter(|w| w.r#ref.strip_prefix('a').is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))).map(|w| (&w.book_id, &w.r#ref)).collect();
    refs.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ME: &str = "ana@x.com";
    /// 2026-12-19T14:00:00Z, the asks' time below.
    const AT: i64 = 1_797_688_800_000;

    fn msg(id: i64, from: &str, text: &str) -> Message {
        Message { id, at: "2026-12-19T14:00:00Z".into(), from: from.into(), text: text.into(), ..Default::default() }
    }

    fn ask(id: i64, text: &str, choices: Value) -> Message {
        Message { by_agent: true, choices: Some(choices), ..msg(id, "Ana <ana@x.com>", text) }
    }

    fn permission(id: i64) -> Message {
        ask(id, "⏸ Seu Claude pede permissão: **Bash** · Publica o tema\n`shopify theme push`", json!({"options": ["Aprovar", "Negar"]}))
    }

    fn room(messages: Vec<Message>, member: bool) -> Room {
        let live = crate::live::Extra { me: ME.into(), members: if member { vec![ME.into()] } else { vec![] }, ..Default::default() };
        Room { room_id: "r1".into(), messages, live: Some(live), ..Default::default() }
    }

    fn open(r: &Room, now: i64) -> Vec<i64> {
        thread(r, "main", now).open.iter().map(|a| a.id).collect()
    }

    #[test]
    fn the_composer_holds_only_your_own_claudes_open_asks_oldest_first() {
        let mut other = permission(5);
        other.from = "Bia <bia@x.com>".into(); // someone else's Claude
        let mut human = permission(6);
        human.by_agent = false; // not an agent's
        let plain = ask(7, "Seu Claude pede permissão sem o ⏸", json!({"options": ["Aprovar", "Negar"]}));
        let mut elsewhere = permission(8);
        elsewhere.epic_id = Some("t9".into());
        let mut closed = permission(9);
        closed.choices = Some(json!({"options": ["Aprovar", "Negar"], "closed": true}));
        let mut deleted = permission(10);
        deleted.deleted = true;
        let question = ask(2, "❓ Seu Claude pergunta · **Deploy**\nQual ambiente?", json!({"options": ["prod", "staging"]}));
        let r = room(vec![permission(3), other, human, plain, elsewhere, closed, deleted, question], true);
        let t = thread(&r, "main", AT + 1000);
        assert_eq!(t.open.iter().map(|a| a.id).collect::<Vec<_>>(), vec![2, 3]);
        // while it waits the thread body leaves it out (web heldByComposer)
        assert_eq!(t.hidden.get(&3), Some(&None));
        assert!(!t.hidden.contains_key(&5));
        assert_eq!(open(&r, AT), vec![2, 3]);
    }

    #[test]
    fn not_a_member_nothing_waits() {
        assert!(open(&room(vec![permission(3)], false), AT).is_empty());
    }

    #[test]
    fn an_ask_older_than_fifteen_minutes_leaves_the_composer_for_the_terminal() {
        let r = room(vec![permission(3)], true);
        assert_eq!(open(&r, AT + LIFE_MS), vec![3]);
        let t = thread(&r, "main", AT + LIFE_MS + 1);
        assert!(t.open.is_empty());
        assert!(!t.hidden.contains_key(&3), "an expired ask is a line in the thread again");
        assert_eq!(t.done[&3].state, State::Terminal);
    }

    #[test]
    fn a_dismissed_ask_is_closed_without_an_answer() {
        let mut m = permission(3);
        m.choices = Some(json!({"options": ["Aprovar", "Negar"], "closed": "dismissed"}));
        let t = thread(&room(vec![m], true), "main", AT);
        assert!(t.open.is_empty());
        assert_eq!(t.done[&3].state, State::Dismissed);
    }

    #[test]
    fn your_answer_closes_it_and_its_line_says_it() {
        let mut answer = msg(4, "Ana <ana@x.com>", "Negar: use o staging");
        answer.reply_to = Some(3);
        let t = thread(&room(vec![permission(3), answer], true), "main", AT);
        assert!(t.open.is_empty());
        assert_eq!(t.hidden.get(&4), Some(&Some(3)));
        let d = &t.done[&3];
        assert_eq!((d.state, d.label.as_str()), (State::Denied, "use o staging"));
    }

    #[test]
    fn a_permission_shows_its_tool_as_the_header() {
        let v = view(&permission(1).text);
        assert_eq!((v.kind, v.header.as_str()), (Kind::Permission, "Bash"));
        assert_eq!(v.body, "Publica o tema\n\n`shopify theme push`");
        assert_eq!(view("⏸ Seu Claude quer seguir com este plano:\n\n1. a").kind, Kind::Plan);
        let q = view("❓ Seu Claude pergunta · **Deploy**\nQual ambiente?");
        assert_eq!((q.kind, q.header.as_str(), q.body.as_str()), (Kind::Question, "Deploy", "Qual ambiente?"));
    }

    #[test]
    fn a_typed_answer_to_a_permission_or_plan_is_sent_as_negar() {
        let p = permission(3);
        assert_eq!(reply_text(Some(&p), ME, "ok, mas espera"), "Negar: ok, mas espera");
        assert_eq!(reply_text(Some(&p), ME, "  use o staging "), "Negar: use o staging");
        assert_eq!(reply_text(Some(&p), ME, "Aprovar"), "Aprovar"); // exactly an option
        assert_eq!(reply_text(Some(&p), ME, "negar, não"), "negar, não");
        let plan = ask(4, "⏸ Seu Claude quer seguir com este plano", json!({"options": ["Aprovar", "Negar"]}));
        assert_eq!(reply_text(Some(&plan), ME, "mude o passo 2"), "Negar: mude o passo 2");
        let q = ask(5, "❓ Seu Claude pergunta\nQual?", json!({"options": ["a", "b"]}));
        assert_eq!(reply_text(Some(&q), ME, "outra"), "outra");
        assert_eq!(reply_text(Some(&p), "bia@x.com", "oi"), "oi"); // not your Claude's
        assert_eq!(reply_text(None, ME, "oi"), "oi");
    }
}
