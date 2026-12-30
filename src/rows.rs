//! The rules of a message's row, as the web's (web/features/chat/model.ts, Message.svelte, ThreadCards.svelte): which
//! rows are lit and until when, what a reply's quote says, a thread card's line, where the files under a message go.
//! main.rs draws them.

use crate::api::{Bot, Epic, Message, Room, Wait, display_text};
use crate::ds::tokens::Colors;
use crate::i18n::{tr, trf};
use crate::{agent_base, live_ui, md, mention, notices, notify, person};
use egui::{Color32, Mesh, Rect, Shape, pos2};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

/// Why a row is lit (Message.svelte `data-mentions-me`, `data-waiting`). A wait wins over a mention.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Lit {
    #[default]
    No,
    /// It @mentions you: purple.
    Mention,
    /// It waits on you (a `m<id>` wait of /api/me): orange.
    Waiting,
}

/// Whether `m` mentions you (web mentionsReader): the people the server read in it when it says so (`refs`), else a
/// mention link to you or your @handle. Never your own line, your agent's, or a deleted one; `@room` and a reply alone
/// do not count.
pub fn mentions_me(m: &Message, room: &Room, me: &str) -> bool {
    if me.is_empty() || m.deleted || person(&m.from).1 == me {
        return false;
    }
    match &m.mentions {
        Some(people) => people.iter().any(|p| p == me),
        None => notify::names_you(&display_text(&m.text), room, me),
    }
}

/// What lights the rows of one thread for you.
pub struct Reader {
    me: String,
    waiting: HashSet<i64>,
    answered: HashSet<i64>,
}

impl Reader {
    /// `sending`: a message of yours is on its way in this thread (a failed one answers nothing). `reacting`: messages
    /// with a reaction of yours on its way (actions.rs Acts::reacting_in), answered already.
    pub fn new(room: &Room, thread: &str, me: &str, waits: &[Wait], sending: bool, reacting: HashSet<i64>) -> Reader {
        let waiting = waits.iter().filter(|w| w.book_id == room.room_id).filter_map(|w| w.r#ref.strip_prefix('m')?.parse().ok()).collect();
        let mut answered = answered(room, thread, me, sending);
        if !me.is_empty() {
            answered.extend(reacting);
        }
        Reader { me: me.to_string(), waiting, answered }
    }

    pub fn lit(&self, room: &Room, m: &Message) -> Lit {
        if m.id <= 0 || self.answered.contains(&m.id) {
            Lit::No
        } else if self.waiting.contains(&m.id) {
            Lit::Waiting
        } else if notices::kind(m) == notices::Kind::Regular && mentions_me(m, room, &self.me) {
            Lit::Mention
        } else {
            Lit::No
        }
    }

    /// The thread's origin card: never purple, and orange while it waits (the web gives it no `answered`).
    pub fn origin(&self, m: &Message) -> Lit {
        if self.waiting.contains(&m.id) { Lit::Waiting } else { Lit::No }
    }
}

/// The messages of `thread` you answered (web answeredByReader, the server's rule for the waits): you reacted to it
/// yourself (`you#agent` is your agent), or wrote after it in the same thread. Your agent's lines are not yours.
fn answered(room: &Room, thread: &str, me: &str, sending: bool) -> HashSet<i64> {
    let mut out = HashSet::new();
    if me.is_empty() {
        return out;
    }
    let mut wrote = sending;
    for m in room.messages.iter().rev().filter(|m| m.epic_id.as_deref().unwrap_or("main") == thread) {
        let reacted = || m.reactions.iter().flat_map(|r| r.values()).filter_map(Value::as_array).flatten().any(|who| who == me);
        if wrote || reacted() {
            out.insert(m.id);
        }
        wrote |= !m.by_agent && person(&m.from).1 == me;
    }
    out
}

/// A lit row's bar: 2 px at its left (`border-l-2`), which moves what is in the row 2 px right.
pub const BAR: f32 = 2.0;
const RADIUS: f32 = 10.0;

/// (fill, bar): `bg-warning/10 border-warning`, `bg-brand-purple/10 border-brand-purple`.
pub fn lit_colors(lit: Lit, c: &Colors) -> Option<(Color32, Color32)> {
    let ink = match lit {
        Lit::No => return None,
        Lit::Mention => c.brand_purple,
        Lit::Waiting => c.warning,
    };
    Some((ink.gamma_multiply(0.1), ink))
}

/// The lit row `r`: its fill, under the bar too, and the bar, which follows the corners (a CSS left border with
/// `rounded-control`: the outer edge at the radius, the inner one 2 px in, meeting at the top and the bottom).
pub fn lit_shape(r: Rect, (fill, bar): (Color32, Color32)) -> Shape {
    let k = RADIUS.min(r.height() / 2.0);
    let arc = |y0: f32, dir: f32| {
        (0..=8).map(move |i| {
            let (s, c) = (std::f32::consts::FRAC_PI_2 * i as f32 / 8.0).sin_cos();
            (y0 + dir * (k - k * c), k - k * s, k - (k - BAR) * s)
        })
    };
    let mut edge: Vec<(f32, f32, f32)> = arc(r.top(), 1.0).collect();
    edge.extend(arc(r.bottom(), -1.0).collect::<Vec<_>>().into_iter().rev());
    let mut mesh = Mesh::default();
    for (i, (y, outer, inner)) in edge.into_iter().enumerate() {
        mesh.colored_vertex(pos2(r.left() + outer, y), bar);
        mesh.colored_vertex(pos2(r.left() + inner, y), bar);
        if i > 0 {
            let n = 2 * i as u32;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n, n + 1);
        }
    }
    Shape::Vec(vec![Shape::rect_filled(r, RADIUS, fill), Shape::mesh(mesh)])
}

/// A row that starts waiting on you pulses for this long (Message.svelte `attention`).
pub const ATTENTION: f32 = 1.8;

/// The pulse's opacity `t` s in (Tailwind `animate-pulse`: 1 to .5 and back in 2 s).
pub fn pulse(t: f32) -> f32 {
    if !(0.0..ATTENTION).contains(&t) {
        return 1.0;
    }
    let half = crate::ds::motion::bezier([0.4, 0.0, 0.6, 1.0], t.fract());
    if t < 1.0 { 1.0 - 0.5 * half } else { 0.5 + 0.5 * half }
}

/// A quoted message, as `reply_quote` carries it. read_room's has `from` and `text`, and for an agent's line
/// `from_agent` (its kind or model) and `agent_name` (its @name) once the server sends them (decocms/chat).
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Quote {
    from: String,
    text: String,
    by_agent: bool,
    /// The agent's name and its kind (its colour).
    via: Option<String>,
    kind: Option<String>,
    tag: Option<String>,
    /// The names of its files.
    files: Vec<String>,
    poll: bool,
    bot: Option<Bot>,
    /// read_room's names for `kind` and `via` (an agent's line).
    from_agent: Option<String>,
    agent_name: Option<String>,
    /// An agent's seat: its own picture, when the roster has one (api::agent_picture).
    agent_id: Option<String>,
}

/// A text that opens with a ```card fence, with the fence as the card's title (its top `title`, else its root's
/// props.title): a quote reads "🚀 b82c8a2 · Inbox sem banner", not the card's JSON. Anything else as it is.
pub fn card_fence_as_title(text: &str) -> String {
    let Some(rest) = text.trim_start().strip_prefix("```card") else { return text.to_string() };
    let (spec, after) = match rest.find("```") {
        Some(i) => (&rest[..i], &rest[i + 3..]),
        None => (rest, ""),
    };
    let Ok(spec) = serde_json::from_str::<Value>(spec.trim()) else { return text.to_string() };
    let title = spec["title"].as_str().or_else(|| spec["root"].as_str().and_then(|r| spec["elements"][r]["props"]["title"].as_str()));
    match title.map(str::trim).filter(|t| !t.is_empty()) {
        Some(title) => format!("{title} {}", after.trim()).trim_end().to_string(),
        None => text.to_string(),
    }
}

/// Whose face a quote shows.
#[derive(Debug, PartialEq)]
pub enum Face {
    Call,
    Vibe,
    Bot(Bot),
    /// An agent's line: its tile, of this kind (web Avatar kind "agent"), never its person's face.
    Agent(String),
    Person(String),
}

impl Quote {
    pub fn read(v: &Value) -> Quote {
        let mut q = Quote::deserialize(v).unwrap_or_default();
        if let Some(kind) = q.from_agent.take().filter(|k| !k.is_empty()) {
            q.by_agent = true;
            q.kind = q.kind.or(Some(kind));
            q.via = q.via.or(q.agent_name.take().filter(|n| !n.is_empty()));
        }
        q
    }

    /// The quoted agent's seat (`a_…`), for its own picture.
    pub fn agent_id(&self) -> Option<&str> {
        self.agent_id.as_deref()
    }

    pub fn face(&self) -> Face {
        match &self.bot {
            _ if self.call() => Face::Call,
            _ if self.from == "@vibe" => Face::Vibe,
            Some(b) => Face::Bot(b.clone()),
            None if self.by_agent => Face::Agent(self.kind.clone().unwrap_or_default()),
            None => Face::Person(person(&self.from).1),
        }
    }

    fn call(&self) -> bool {
        self.from == "@vibe" && self.tag.as_deref() == Some("call")
    }

    /// Who wrote it ("@Ana Teste", "@claude de Ana Teste"), and the agent's kind when its name takes that colour.
    pub fn author(&self) -> (String, Option<String>) {
        let (name, email) = person(&self.from);
        if self.call() {
            (tr("Call").into(), None)
        } else if self.by_agent && self.bot.is_none() {
            let kind = self.kind.clone().unwrap_or_default();
            let via = self.via.clone().unwrap_or_else(|| agent_base(&kind).to_string());
            (format!("@{}", mention::agent_of_person(&via, &email, &name)), Some(kind))
        } else if self.from == "@vibe" {
            (self.from.clone(), None)
        } else {
            (format!("@{name}"), None)
        }
    }

    /// The start of what it says (web messageSnippet): its text without Markdown's marks, else its files, else that it
    /// is a poll.
    pub fn snippet(&self) -> String {
        let text = md::plain_mentions(&card_fence_as_title(&display_text(&self.text)));
        let text = if !text.is_empty() {
            text
        } else if !self.files.is_empty() {
            self.files.join(", ")
        } else if self.poll {
            tr("votação").to_string()
        } else {
            String::new()
        };
        let line = |l: &str| {
            let rest = l.trim_start_matches(['#', '>']);
            if rest.len() < l.len() { rest.strip_prefix(' ').unwrap_or(rest) } else { l }.replace("**", "").replace('`', "")
        };
        let flat = text.lines().map(line).collect::<Vec<_>>().join(" ");
        flat.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect()
    }
}

/// The `reply_quote` of `m`. `from`: a bot's is its own name (api::bot_from).
pub fn quote_of(m: &Message, from: &str) -> Value {
    json!({"id": m.id, "from": from, "text": m.text, "by_agent": m.by_agent, "via": m.via, "kind": m.from_agent, "tag": m.tag,
        "files": m.files.iter().filter_map(|f| f["name"].as_str()).collect::<Vec<_>>(), "poll": m.poll.is_some(), "bot": m.bot, "agent_id": m.agent_id})
}

/// How many messages `thread` has (web messageCount): the room's count, and the ones that came after it.
pub fn message_count(room: &Room, thread: &str) -> u64 {
    let loaded = |after: i64| room.messages.iter().filter(|m| m.epic_id.as_deref().unwrap_or("main") == thread && m.id > after).count() as u64;
    match room.live.as_ref().and_then(|l| Some((l, l.counts_at?))) {
        Some((l, at)) => l.counts.get(thread).copied().unwrap_or(0) + loaded(at),
        None => loaded(i64::MIN),
    }
}

/// A thread card's small line: "✓ concluído · 2/3 tarefas · 4 respostas · última há 5 min".
pub fn card_line(room: &Room, e: &Epic) -> String {
    let mut out = if e.done || e.archived { format!("✓ {} · ", tr("concluído")) } else { String::new() };
    if !e.tasks.is_empty() {
        let done = e.tasks.iter().filter(|t| t.done).count();
        out += &trf("{done}/{n} tarefas · ", &[("done", &done.to_string()), ("n", &e.tasks.len().to_string())]);
    }
    out + &replies_line(room, e)
}

/// The card line's replies and last time ("2 respostas · última há 5 min"): all of it for a broadcast's thread, whose
/// state is on its own line (web ThreadCards: no "concluído" nor tasks there).
pub fn replies_line(room: &Room, e: &Epic) -> String {
    let mut out = replies(message_count(room, &e.id));
    let last = room.messages.iter().filter(|m| m.epic_id.as_deref() == Some(&e.id)).filter_map(|m| chrono::DateTime::parse_from_rfc3339(&m.at).ok()).next_back();
    if let Some(t) = last {
        let ago = live_ui::ago(t.timestamp_millis());
        out += " · ";
        out += &if ago == "agora" { tr("agora").to_string() } else { trf("última há {ago}", &[("ago", &ago)]) };
    }
    out
}

/// "1 resposta", "{n} respostas".
pub fn replies(n: u64) -> String {
    if n == 1 { tr("1 resposta").to_string() } else { trf("{n} respostas", &[("n", &n.to_string())]) }
}

/// The origin card's way back (Chat.svelte `data-origin-id`): the thread the message is in, and the button's text.
pub fn origin_link(room: &Room, m: &Message) -> (String, String) {
    let title = m.epic_id.as_ref().and_then(|t| room.epics.iter().find(|e| e.id == *t)).map(|e| e.title.as_str());
    // a DM has no "sala principal": its main is the conversation (web Chat.svelte, decocms/chat#1381)
    let main = if crate::live::is_dm_id(&room.room_id) { tr("ver na conversa") } else { tr("ver na sala principal") };
    let text = title.map_or_else(|| main.to_string(), |t| trf("ver em “{thread}”", &[("thread", t)]));
    (m.epic_id.clone().unwrap_or_else(|| "main".into()), format!("{text} ↩"))
}

/// The files under a message (`flex flex-wrap gap-2`): each row's items, at the top of the row, 8 px between them both
/// ways. `add` draws one in the width left for a row of its own.
pub fn files<T>(ui: &mut egui::Ui, items: &[T], mut add: impl FnMut(&mut egui::Ui, &T)) {
    let layout = egui::Layout::left_to_right(egui::Align::Min).with_main_wrap(true);
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 0.0), layout, |ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::splat(crate::ds::sp(2.0));
        for f in items {
            add(ui, f);
        }
    });
}

#[cfg(test)]
mod quote_tests {
    use super::*;

    /// A quoted ```card fence reads as the card's title, not its JSON (Rafael: "```card {"type":"Card",…").
    #[test]
    fn a_quoted_card_fence_reads_as_its_title() {
        let flat = "```card\n{\"type\":\"Card\",\"title\":\"🚀 b82c8a2 · Inbox sem banner\",\"children\":[]}\n```";
        assert_eq!(card_fence_as_title(flat), "🚀 b82c8a2 · Inbox sem banner");
        let spec = "```card\n{\"root\":\"c\",\"elements\":{\"c\":{\"type\":\"Card\",\"props\":{\"title\":\"Status\"}}}}\n```\nmais";
        assert_eq!(card_fence_as_title(spec), "Status mais");
        assert_eq!(card_fence_as_title("```card\n{\"title\":"), "```card\n{\"title\":");
        assert_eq!(card_fence_as_title("oi ```card"), "oi ```card");
    }

    /// An agent's line quoted: the agent's tile, never its person's face; read_room's `from_agent` / `agent_name` too.
    #[test]
    fn a_quoted_agent_line_shows_the_agents_tile() {
        let q = Quote::read(&json!({"id": 1, "from": "Bia Teste <bia@x.test>", "text": "oi", "by_agent": true, "kind": "claude"}));
        assert_eq!(q.face(), Face::Agent("claude".into()));
        let q = Quote::read(&json!({"id": 1, "from": "Bia Teste <bia@x.test>", "text": "oi", "from_agent": "claude-opus-5-5", "agent_name": "claude-3"}));
        assert_eq!(q.face(), Face::Agent("claude-opus-5-5".into()));
        let q = Quote::read(&json!({"id": 1, "from": "Bia Teste <bia@x.test>", "text": "oi"}));
        assert_eq!(q.face(), Face::Person("bia@x.test".into()));
    }
}

