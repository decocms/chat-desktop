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
            // one that started a thread keeps its message: the thread's card hangs under it
            Some(d) if !room.epics.iter().any(|e| e.from_message_id == Some(m.id)) => {
                out.done.insert(m.id, d);
            }
            Some(_) => {}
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
pub mod tests {
    use super::*;
    use crate::live::Extra;

    pub const ANA: &str = "ana@example.test";
    const BASH: &str = "⏸ Seu Claude pede permissão: **Bash** · Publica o tema\n`shopify theme push --live`\n\nSó vale a resposta da sua conta logada aqui.";
    const ASKS: &str = "❓ Seu Claude pergunta · **Código**\nQual vai ser o código do cupom?";
    pub const NOW: i64 = 1_800_000_000_000;

    pub fn msg(id: i64, text: &str, choices: Option<Value>) -> Message {
        let at = chrono::DateTime::from_timestamp_millis(NOW - 60_000 + id).unwrap().to_rfc3339();
        Message { id, at, from: format!("Ana <{ANA}>"), by_agent: choices.is_some(), text: text.into(), choices, ..Default::default() }
    }
    pub fn permission(id: i64, tool: &str, input: &str, target: Value) -> Message {
        let text = format!("⏸ Seu Claude pede permissão: **{tool}**\n`{input}`\n\nSó vale a resposta da sua conta logada aqui.");
        msg(id, &text, Some(json!({"options": ["Aprovar", "Negar"], "target": target})))
    }
    fn reply(id: i64, to: i64, text: &str) -> Message {
        Message { reply_to: Some(to), ..msg(id, text, None) }
    }
    pub fn room(messages: Vec<Message>) -> Room {
        let live = Extra { me: ANA.into(), members: vec![ANA.into(), "bia@example.test".into()], ..Default::default() };
        Room { room_id: "r".into(), messages, live: Some(live), ..Default::default() }
    }
    fn yes_no() -> Option<Value> {
        Some(json!({"options": ["Aprovar", "Negar"]}))
    }
    fn ids(t: &Thread) -> Vec<i64> {
        t.open.iter().map(|a| a.id).collect()
    }

    /// web composer-ask-dom.test.ts "a question of your Claude that waits is the composer's; others' and answered ones are not".
    #[test]
    fn only_your_claudes_open_questions_take_the_composers_place() {
        let cupom = || Some(json!({"options": ["BLACK15", "LOJA15"]}));
        let of_bia = Message { from: "Bia <bia@example.test>".into(), ..msg(5, ASKS, cupom()) };
        let elsewhere = Message { epic_id: Some("e1".into()), ..msg(7, BASH, yes_no()) };
        let r = room(vec![
            msg(1, BASH, yes_no()),
            msg(2, ASKS, cupom()),
            reply(3, 2, "BLACK15"),
            msg(4, ASKS, Some(json!({"options": ["A", "B"], "closed": true}))),
            of_bia,
            msg(6, "Uma escolha comum", cupom()),
            elsewhere,
        ]);
        let t = thread(&r, "main", NOW);
        assert_eq!(ids(&t), [1]);
        assert_eq!(t.hidden, HashMap::from([(1, None), (3, Some(2))]));
        assert_eq!((t.done[&2].state, t.done[&2].label.as_str()), (State::Answered, "BLACK15"));
        assert_eq!(t.done[&4].state, State::Terminal);
        assert!(!t.done.contains_key(&5) && !t.done.contains_key(&6));
        assert_eq!(ids(&thread(&r, "e1", NOW)), [7]);
    }

    #[test]
    fn nobody_outside_the_room_or_without_its_live_channel_gets_an_ask() {
        let mut r = room(vec![msg(1, BASH, yes_no())]);
        r.live.as_mut().unwrap().members = vec!["bia@example.test".into()];
        assert_eq!(thread(&r, "main", NOW), Thread::default(), "not a member: the message stays in the body, with no answer");
        r.live = None;
        assert_eq!(thread(&r, "main", NOW), Thread::default());
    }

    #[test]
    fn an_ask_leaves_by_itself_after_fifteen_minutes() {
        let r = room(vec![msg(1, BASH, yes_no())]);
        let sent = NOW - 60_000 + 1;
        assert_eq!(ids(&thread(&r, "main", sent + LIFE_MS)), [1]);
        let t = thread(&r, "main", sent + LIFE_MS + 1);
        assert!(t.open.is_empty() && t.hidden.is_empty());
        assert_eq!(t.done[&1].state, State::Terminal);
    }

    /// web "any answer to a permission that the hook does not read as an approval is a deny; a typed reason shows".
    #[test]
    fn how_an_answered_permission_reads() {
        let closed = |id, how: Value| msg(id, BASH, Some(json!({"options": ["Aprovar", "Negar"], "closed": how})));
        let r = room(vec![
            msg(1, BASH, yes_no()), reply(2, 1, "Negar: num tema de preview"),
            msg(3, BASH, yes_no()), reply(4, 3, "talvez depois"),
            msg(5, BASH, yes_no()), reply(6, 5, "ok"),
            msg(7, BASH, yes_no()), reply(8, 7, "Negar"), reply(9, 7, "e avisa a Bia"),
            closed(10, json!("auto")), closed(11, json!("dismissed")), closed(12, json!(1)),
        ]);
        let t = thread(&r, "main", NOW);
        let said = |id: i64| (t.done[&id].state, t.done[&id].label.as_str());
        assert_eq!(said(1), (State::Denied, "num tema de preview"));
        assert_eq!(said(3), (State::Denied, "talvez depois"));
        assert_eq!(said(5), (State::Approved, ""));
        assert_eq!(said(7), (State::Denied, ""));
        assert_eq!((said(10).0, said(11).0, said(12).0), (State::Approved, State::Dismissed, State::Terminal));
        assert_eq!(t.hidden.get(&9), None, "a second reply is a message of its own");
        assert_eq!(t.hidden.get(&8), Some(&Some(7)));
    }

    #[test]
    fn the_request_reads_as_the_webs() {
        let v = |kind, header: &str, body: &str| View { kind, header: header.into(), body: body.into() };
        assert_eq!(view(BASH), v(Kind::Permission, "Bash", "Publica o tema\n\n`shopify theme push --live`"));
        assert_eq!(view("❓ Seu Claude pergunta no terminal: Qual é o próximo passo?"), v(Kind::Question, "", "Qual é o próximo passo?"));
        assert_eq!(view(ASKS), v(Kind::Question, "Código", "Qual vai ser o código do cupom?"));
        assert_eq!(view("⏸ Seu Claude quer seguir com este plano:\n\n1. Ler\n2. Trocar"), v(Kind::Plan, "", "1. Ler\n2. Trocar"));
        let cut = "⏸ Seu Claude pede permissão: **Bash**\nO comando não pôde vir pra sala; ele está no terminal.\n\nSó vale a resposta da sua conta logada aqui.";
        assert_eq!(view(cut), v(Kind::Permission, "Bash", "O comando não pôde vir pra sala; ele está no terminal."));
    }

    /// web "a permission's input".
    #[test]
    fn what_a_permission_will_do_is_shown_whole() {
        let fields = |f: &[(&str, &str)]| Input::Fields(f.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect());
        let code = |s: &str| Input::Code(s.into());
        for empty in ["{}", "[]", "null", "\"\"", "''", " ", "{ }", "undefined"] {
            assert_eq!(input(empty, "mcp__x__tabs_create"), Input::None, "{empty}");
        }
        assert_eq!(input("ls -la: x", "Bash"), code("ls -la: x"));
        assert_eq!(input(r#"{"a":1}"#, "Bash"), code(r#"{"a":1}"#), "a command is never read as fields");
        assert_eq!(input(r#"{"url":"https://a.test"}"#, ""), code("https://a.test"));
        assert_eq!(input(r#"{"tabId":3,"url":"https://a.test","tags":["a","b"],"empty":""}"#, ""), fields(&[("tabId", "3"), ("url", "https://a.test"), ("tags", "a, b")]));
        assert_eq!(input("action: navigate · url: https://a.test", ""), fields(&[("action", "navigate"), ("url", "https://a.test")]));
        assert_eq!(input(r#"{"url":"https://a.te"#, ""), code(r#"{"url":"https://a.te"#), "cut JSON shows as it came");
        assert_eq!(parts("Abre uma aba\n\n`{}`", "mcp__x"), ("Abre uma aba".into(), Input::None));
        assert_eq!(parts("Sem código", "Bash"), ("Sem código".into(), Input::None));
        assert_eq!(cut(&"x".repeat(121), FIELD_LIMIT), format!("{}…", "x".repeat(119)));
    }

    /// web scripts/approve-rules tests: what a rule may name.
    #[test]
    fn always_proposes_only_a_rule_the_server_takes() {
        let made = |tool: &str, hosts: &[&str]| target(&json!({"tool": tool, "hosts": hosts})).and_then(|t| proposed_rule(&t));
        let rule = |tool: &str, host: Option<&str>| Some(Rule { tool: tool.into(), host: host.map(Into::into) });
        assert_eq!(made("navigate", &["Studio.Decocms.com.", "studio.decocms.com"]), rule("navigate", Some("studio.decocms.com")));
        assert_eq!(made("mcp__x__tabs", &[]), rule("mcp__x__tabs", None));
        for never in ["Bash", "ExitPlanMode", "AskUserQuestion"] {
            assert_eq!(made(never, &["a.test"]), None, "{never}");
        }
        assert_eq!(made("navigate", &["a.test", "b.test"]), None, "URLs on two hosts");
        assert_eq!(made("uma ferramenta", &[]), None);
        assert_eq!(made("navigate", &["-a.test"]), None);
        assert_eq!(made("mcp__x__*", &[]), rule("mcp__x__*", None));
        assert_eq!(made("na*", &[]), None, "a prefix names its MCP server");
        for bad in [json!({}), json!({"tool": " "}), json!({"tool": "a", "hosts": "b"}), json!({"tool": "a", "hosts": [1]}), json!({"tool": "a", "hosts": null})] {
            assert_eq!(target(&bad), None, "{bad}");
        }
        let r = rule("navigate", Some("a.test")).unwrap();
        assert_eq!(r.always_label(), trf("Aprovar sempre para {target}", &[("target", "a.test")]));
        assert_eq!(r.command("approveRule.add"), json!({"t": "approveRule.add", "tool": "navigate", "host": "a.test"}));
        assert_eq!(rule("Read", None).unwrap().command("approveRule.del"), json!({"t": "approveRule.del", "tool": "Read", "host": null}));
    }

    #[test]
    fn only_a_permission_with_a_target_offers_always() {
        let t = json!({"tool": "navigate", "hosts": ["a.test"]});
        let r = room(vec![
            permission(1, "navigate", "https://a.test", t.clone()),
            msg(2, BASH, yes_no()),
            msg(3, "⏸ Seu Claude quer seguir com este plano:\n\nx", Some(json!({"options": ["Aprovar", "Negar"], "target": t}))),
            permission(4, "Bash", "ls", json!({"tool": "Bash", "hosts": []})),
        ]);
        let rules: Vec<bool> = thread(&r, "main", NOW).open.iter().map(|a| a.rule.is_some()).collect();
        assert_eq!(rules, [true, false, false, false]);
    }

    /// The server reads "ok…", "sim…" as an approval: a typed reply to a permission is never one by accident.
    #[test]
    fn a_typed_reply_to_a_permission_is_a_deny() {
        let p = msg(1, BASH, yes_no());
        let say = |t: &str| reply_text(Some(&p), ANA, t);
        assert_eq!(say("ok, mas espera a Bia"), "Negar: ok, mas espera a Bia");
        assert_eq!(say("sim"), "Negar: sim");
        assert_eq!((say("Aprovar"), say("Negar")), ("Aprovar".into(), "Negar".into()));
        assert_eq!(say("negar: agora não"), "negar: agora não");
        assert_eq!(say("negaram"), "Negar: negaram");
        let q = msg(2, ASKS, Some(json!({"options": ["A", "B"]})));
        assert_eq!(reply_text(Some(&q), ANA, "ok"), "ok", "a question's answer goes as typed");
        assert_eq!(reply_text(Some(&p), "bia@example.test", "ok"), "ok", "someone else's is an ordinary reply");
        assert_eq!(reply_text(None, ANA, "ok"), "ok");
        assert!(approves("OK!") && approves(" aprovar") && !approves("okay") && !approves("simples"));
    }

    #[test]
    fn a_run_of_approvals_is_one_line() {
        let d = |tool: &str| Done { state: State::Approved, label: String::new(), at: String::new(), view: View { kind: Kind::Permission, header: tool.into(), body: String::new() } };
        let all = [d("Read"), d("mcp__claude-in-chrome__computer"), d("mcp__claude-in-chrome__computer"), d("Edit"), d("Write")];
        let (head, rest) = approvals_text(&all.iter().collect::<Vec<_>>());
        assert_eq!((head.as_str(), rest.as_str()), (trf("Aprovado {n}", &[("n", "5")]).as_str(), "computer ×2 · Read · +2 · claude-in-chrome"));
    }

    #[test]
    fn the_foot_counts_agents_questions_in_every_room() {
        let w = |book: &str, r: &str| crate::api::Wait { book_id: book.into(), r#ref: r.into(), ..Default::default() };
        assert_eq!(waiting(&[w("a", "a1"), w("b", "a1"), w("a", "b2"), w("a", "m3"), w("a", "ax"), w("a", "a")]), 2);
    }
}
