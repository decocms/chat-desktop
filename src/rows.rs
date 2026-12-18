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
    /// `sending`: a message of yours is on its way in this thread (a failed one answers nothing).
    pub fn new(room: &Room, thread: &str, me: &str, waits: &[Wait], sending: bool) -> Reader {
        let waiting = waits.iter().filter(|w| w.book_id == room.room_id).filter_map(|w| w.r#ref.strip_prefix('m')?.parse().ok()).collect();
        Reader { me: me.to_string(), waiting, answered: answered(room, thread, me, sending) }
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
        "files": m.files.iter().filter_map(|f| f["name"].as_str()).collect::<Vec<_>>(), "poll": m.poll.is_some(), "bot": m.bot})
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
    out += &replies(message_count(room, &e.id));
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
    let text = title.map_or_else(|| tr("ver na sala principal").to_string(), |t| trf("ver em “{thread}”", &[("thread", t)]));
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
mod tests {
    use super::*;
    use crate::ds::tokens::{DARK, LIGHT};
    use crate::live::Extra;

    const ME: &str = "me@x.test";

    fn msg(id: i64, thread: &str, from: &str, text: &str) -> Message {
        Message { id, at: "2026-12-17T17:01:00Z".into(), epic_id: (thread != "main").then(|| thread.into()), from: from.into(), text: text.into(), ..Default::default() }
    }

    /// The app's words in the language the tests run in.
    fn words(pt: &str, en: &str) -> String {
        if crate::i18n::english() { en } else { pt }.to_string()
    }

    fn bia(id: i64, thread: &str, text: &str) -> Message {
        msg(id, thread, "Bia Teste <bia@x.test>", text)
    }

    fn mine(id: i64, thread: &str) -> Message {
        msg(id, thread, "Eu Teste <me@x.test>", "ok")
    }

    fn room(messages: Vec<Message>) -> Room {
        let live = Extra { me: ME.into(), uids: [(ME.to_string(), "0123456789abcdef0123456789".to_string())].into(), ..Default::default() };
        Room { room_id: "r1".into(), members: vec!["me@x.test @eu".into(), "bia@x.test @bia".into()], messages, live: Some(live), ..Default::default() }
    }

    /// The web's cases (scripts/chat.test.ts, "a message that mentions the reader").
    #[test]
    fn a_mention_of_you_and_nothing_else_is_one() {
        let r = room(vec![]);
        let says = |text: &str| mentions_me(&bia(1, "main", text), &r, ME);
        assert!(says("@eu olha isso") && says("@me olha isso") && says("(@Eu)"));
        assert!(says(&format!("oi [@Outro nome]({}/u/0123456789abcdef0123456789), olha", mention::origin())), "a link to you, whatever its label");
        for not in ["@outra olha", "@room olha", "@sala", "eu", "use `@eu` no texto", "```\n@eu\n```"] {
            assert!(!says(not), "{not}");
        }
        // what the server read decides, when it says
        let refs = |who: &[&str], text: &str| mentions_me(&Message { mentions: Some(who.iter().map(|w| w.to_string()).collect()), ..bia(1, "main", text) }, &r, ME);
        assert!(!refs(&["outra@x.test"], "@eu") && refs(&[ME], "sem tag"));
        // your own line, your agent's, a deleted one
        assert!(!mentions_me(&msg(1, "main", "Eu <me@x.test>", "@eu"), &r, ME));
        assert!(!mentions_me(&Message { by_agent: true, ..msg(1, "main", "Eu <me@x.test>", "@eu") }, &r, ME));
        assert!(!mentions_me(&Message { deleted: true, ..bia(1, "main", "@eu") }, &r, ME));
        // a reply to you alone
        assert!(!mentions_me(&Message { reply_to: Some(9), ..bia(1, "main", "certo") }, &r, ME));
    }

    /// "what the reader answered loses its purple and its orange" (scripts/chat.test.ts).
    #[test]
    fn a_row_is_lit_until_you_answer_it() {
        let wait = |id: i64, book: &str| Wait { book_id: book.into(), r#ref: format!("m{id}"), ..Default::default() };
        let lit = |messages: Vec<Message>, thread: &str, waits: &[Wait], sending: bool| {
            let r = room(messages);
            let reader = Reader::new(&r, thread, ME, waits, sending);
            r.messages.iter().filter(|m| m.epic_id.as_deref().unwrap_or("main") == thread).map(|m| reader.lit(&r, m)).collect::<Vec<_>>()
        };
        let call = |id, t| bia(id, t, "@eu olha");
        use Lit::*;
        assert_eq!(lit(vec![call(1, "main"), bia(2, "main", "oi")], "main", &[], false), [Mention, No]);
        // a wait is orange, over the purple, and only this room's
        assert_eq!(lit(vec![call(1, "main"), bia(2, "main", "e aí?"), call(3, "main")], "main", &[wait(1, "r1"), wait(2, "r1"), wait(3, "outra")], false), [Waiting, Waiting, Mention]);
        // your line answers what came before it, in its own thread only
        let list = || vec![call(1, "main"), call(2, "t1"), mine(3, "t1"), call(4, "t1")];
        assert_eq!(lit(list(), "t1", &[wait(2, "r1")], false), [No, No, Mention]);
        assert_eq!(lit(list(), "main", &[], false), [Mention]);
        // your reaction; not your agent's, nor another person's
        let with = |who: &[&str]| Message { reactions: Some(serde_json::Map::from_iter([("👍".to_string(), json!(who))])), ..call(1, "main") };
        assert_eq!(lit(vec![with(&[ME])], "main", &[wait(1, "r1")], false), [No]);
        assert_eq!(lit(vec![with(&["me@x.test#agent", "bia@x.test"])], "main", &[], false), [Mention]);
        // your agent's line is not you answering; yours on its way is
        assert_eq!(lit(vec![call(1, "main"), Message { by_agent: true, ..mine(2, "main") }], "main", &[], false), [Mention, No]);
        assert_eq!(lit(vec![call(1, "main")], "main", &[wait(1, "r1")], true), [No]);
        // a reminder or an issue that names you is not purple; one that waits on you is orange
        let issue = || Message { tag: Some("issue".into()), ..call(1, "main") };
        assert_eq!(lit(vec![issue()], "main", &[], false), [No]);
        assert_eq!(lit(vec![issue()], "main", &[wait(1, "r1")], false), [Waiting]);
    }

    #[test]
    fn lit_colours_are_the_tokens_at_ten_percent() {
        for c in [&LIGHT, &DARK] {
            assert_eq!(lit_colors(Lit::Mention, c), Some((c.brand_purple.gamma_multiply(0.1), c.brand_purple)));
            assert_eq!(lit_colors(Lit::Waiting, c), Some((c.warning.gamma_multiply(0.1), c.warning)));
            assert_eq!(lit_colors(Lit::No, c), None);
        }
        // it pulses while it calls you, then holds still
        assert_eq!((pulse(0.0), pulse(1.0), pulse(ATTENTION), pulse(9.0)), (1.0, 0.5, 1.0, 1.0));
    }

    /// A quoted ```card fence reads as the card's title, not its JSON (Rafael: "```card {"type":"Card",…").
    #[test]
    fn a_quoted_card_fence_reads_as_its_title() {
        let flat = "```card\n{\"type\":\"Card\",\"title\":\"🚀 b82c8a2 · Inbox sem banner\",\"children\":[]}\n```";
        assert_eq!(card_fence_as_title(flat), "🚀 b82c8a2 · Inbox sem banner");
        let q = Quote::read(&json!({"id": 1, "from": "Bia Teste <bia@x.test>", "text": flat}));
        assert_eq!(q.snippet(), "🚀 b82c8a2 · Inbox sem banner");
        let spec = "```card\n{\"root\":\"c\",\"elements\":{\"c\":{\"type\":\"Card\",\"props\":{\"title\":\"Status\"}}}}\n```\nmais";
        assert_eq!(card_fence_as_title(spec), "Status mais");
        // no closing fence: its title when the JSON reads, else the text as it is
        assert_eq!(card_fence_as_title("```card\n{\"title\":\"T\"}"), "T");
        assert_eq!(card_fence_as_title("```card\n{\"title\":"), "```card\n{\"title\":");
        assert_eq!(card_fence_as_title("oi ```card"), "oi ```card");
        assert_eq!(card_fence_as_title("```card\n{\"x\":1}\n```"), "```card\n{\"x\":1}\n```");
    }

    #[test]
    fn a_quote_names_the_agent_and_its_person() {
        let agent = Message { by_agent: true, via: Some("claude".into()), from_agent: Some("claude".into()), ..bia(1, "main", "**Feito**: `a`\n> e\n# b") };
        let q = Quote::read(&quote_of(&agent, &agent.from));
        assert_eq!(q.author(), (words("@claude de Bia Teste", "@Bia Teste's claude"), Some("claude".into())));
        assert_eq!((q.face(), q.snippet()), (Face::Agent("claude".into()), "Feito: a e b".into()), "the agent's tile, not Bia's face");
        let says = |m: Message| {
            let q = Quote::read(&quote_of(&m, &m.from));
            (q.author().0, q.snippet())
        };
        assert_eq!(says(bia(1, "main", "oi")), ("@Bia Teste".into(), "oi".into()));
        assert_eq!(says(msg(1, "main", "@vibe", "oi")).0, "@vibe", "one @");
        // no text: its files, then the poll
        assert_eq!(says(Message { files: vec![json!({"name": "a.png"}), json!({"name": "b.md"})], ..bia(1, "main", "") }).1, "a.png, b.md");
        assert_eq!(says(Message { poll: Some("p".into()), ..bia(1, "main", "") }).1, words("votação", "poll"));
        assert_eq!(says(bia(1, "main", &"á".repeat(200))).1.chars().count(), 120);
        // read_room's quote
        let q = Quote::read(&json!({"id": 1, "from": "Bia Teste <bia@x.test>", "text": "oi"}));
        assert_eq!((q.author(), q.snippet()), (("@Bia Teste".into(), None), "oi".into()));
        assert_eq!(q.face(), Face::Person("bia@x.test".into()));
        // read_room's quote of an agent's line (decocms/chat): its kind and @name
        let q = Quote::read(&json!({"id": 1, "from": "Bia Teste <bia@x.test>", "text": "oi", "from_agent": "claude-opus-5-5", "agent_name": "claude-3"}));
        assert_eq!(q.author(), (words("@claude-3 de Bia Teste", "@Bia Teste's claude-3"), Some("claude-opus-5-5".into())));
        assert_eq!(q.face(), Face::Agent("claude-opus-5-5".into()));
        let q = Quote::read(&json!({"id": 1, "from": "Bia Teste <bia@x.test>", "text": "oi", "from_agent": "claude"}));
        assert_eq!(q.author().0, words("@claude de Bia Teste", "@Bia Teste's claude"), "no @name: its kind's");
    }

    #[test]
    fn a_thread_card_counts_the_rooms_replies() {
        let mut r = room(vec![bia(5, "e1", "x"), bia(9, "e1", "y")]);
        let mut e: Epic = serde_json::from_value(json!({"id": "e1", "title": "T", "tasks": [{"title": "a", "done": true}, {"title": "b"}]})).unwrap();
        // without the room's counts: the loaded ones
        assert_eq!(message_count(&r, "e1"), 2);
        let live = r.live.as_mut().unwrap();
        (live.counts, live.counts_at) = ([("e1".to_string(), 40)].into(), Some(5));
        assert_eq!(message_count(&r, "e1"), 41, "the room's, and the one after them");
        r.messages[1].at = (chrono::Utc::now() - chrono::Duration::minutes(5)).to_rfc3339();
        assert_eq!(card_line(&r, &e), words("1/2 tarefas · 41 respostas · última há 5 min", "1/2 tasks · 41 replies · last 5 min ago"));
        (e.done, e.tasks) = (true, vec![]);
        r.messages[1].at = chrono::Utc::now().to_rfc3339();
        assert_eq!(card_line(&r, &e), words("✓ concluído · 41 respostas · agora", "✓ done · 41 replies · now"));
    }

    #[test]
    fn the_origin_card_goes_to_the_messages_own_thread() {
        let mut r = room(vec![]);
        assert_eq!(origin_link(&r, &bia(1, "main", "x")), ("main".into(), words("ver na sala principal ↩", "see in the main room ↩")));
        r.epics.push(serde_json::from_value(json!({"id": "e1", "title": "Site"})).unwrap());
        assert_eq!(origin_link(&r, &bia(1, "e1", "x")), ("e1".into(), words("ver em “Site” ↩", "see in “Site” ↩")));
        assert_eq!(origin_link(&r, &bia(1, "e9", "x")).1, words("ver na sala principal ↩", "see in the main room ↩"));
    }

    /// Two pictures of different heights and a wide one that wraps: tops level, 8 px between, as Attachments.svelte.
    #[test]
    fn files_wrap_eight_pixels_apart() {
        let sizes = [(220.0, 147.0), (220.0, 260.0), (320.0, 181.0)];
        let mut at = vec![];
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            at.clear();
            ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(10.0, 20.0), egui::vec2(500.0, 900.0))), |ui| {
                files(ui, &sizes, |ui, (w, h)| at.push(ui.allocate_exact_size(egui::vec2(*w, *h), egui::Sense::hover()).0));
            });
        });
        out.textures_delta.clear();
        let tops: Vec<_> = at.iter().map(|r| (r.left(), r.top())).collect();
        assert_eq!(tops, [(10.0, 20.0), (238.0, 20.0), (10.0, 288.0)]);
    }
}
