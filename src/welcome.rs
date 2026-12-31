//! The first run as a chat (Rafael, Dec 2026): the web's welcome (decocms/chat#1312 web/features/welcome), on the
//! desktop. After the login the window opens clean, with only the conversation: @chat (the room's own agent, its face
//! and its name) talks to you line by line, with a reading pause between its lines and no typing dots. One speaker's
//! blocks are 12 px apart, a new speaker 24.
//!
//! 1. Who it is and what deco.chat is, then "Qual IA você usa?" (decocms/chat#1541): Claude (its orange, "Claude Code
//!    ou app do Claude") or ChatGPT (neutral, "Codex ou app do ChatGPT"), and "Conectar depois", a secondary
//!    button of its own width below that card and below the waiting card (decocms/chat#1656).
//! 2. The waiting card: your agent's tile with a presence dot and one status line, "Esperando…" → "Conectando…" →
//!    "Online ✓", that moves on its own: the app connects this computer's agent itself (the bundled deco-chat,
//!    onboarding.rs `agent_tick`), with no prompt to copy. Not installed, not logged in or this computer not connected
//!    yet: said in the card, with what to do. "Não apareceu?" after 60 s.
//! 3. Your rooms ("Você já está em…") and the company's to join, each only when there are some; "Como funciona", three
//!    points; then a room made right there.
//! 4. The end, as the web's (decocms/chat 68ec3c2): a room made here, or one of yours opened, and @chat says "Pronto.
//!    Te levo pra sala.": the welcome turns into that room, where your agent (when online) gets your request
//!    (`welcome_land`). Without a room: "Ver o deco.chat todo". The column widens to the chat's and settles (350 ms; at once with reduced
//!    motion), and the conversation becomes your DM with @chat in the app's own timeline and composer, as its history:
//!    each line reads on its own (the web's `historyOf`, #1312 2a39b75). The rail comes in when the rooms are shown,
//!    the conversation's header with "Como funciona", the sidebar at the end.
//!
//! The DM is the app's (`DM_ID`): a room of one that lives here, not on the server. What you write in it goes to your
//! Inbox, where your agent answers (the web's dmFoot).
//!
//! `DECO_ONBOARDING=chat[:<flags>]` opens it in a scripted run, every line at once unless `live`. Flags, with commas:
//! `claude`|`codex` (picked; `@<s>`: that long ago), `skip`, `room=<title>` (made: lands there; `stay` holds the last
//! line), `end` (then the DM),
//! `settle=<0..1>` (the end held there), `live` (line by line, as in a real run).

use crate::App;
use crate::api::{Message, Room};
use crate::ds::button::{Button, Size as BtnSize, Variant};
use crate::ds::input::Input;
use crate::ds::tooltip::DsTooltip as _;
use crate::ds::{self, radius, weight};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::jobs::Job;
use crate::local_agents;
use crate::login::{self, Art};
use crate::onboarding::{AgentState, LATE, Outcome, agent_state};
use crate::theme::Palette;
use egui::{Align2, Color32, Id, Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// The DM with @chat: its room id (never the server's: no request goes out with it).
pub const DM_ID: &str = "chat-welcome";
/// eframe storage: email → the DM's lines.
pub const DM_KEY: &str = "welcome_dm";
/// The conversation's column while it is the welcome (the web's max-w-2xl).
pub const COLUMN: f32 = 680.0;
/// The end: the column widens and the cards fold, then the DM.
pub const SETTLE: Duration = Duration::from_millis(350);
/// The DM's sidebar and chat come in.
pub const DM_IN: Duration = Duration::from_millis(300);
/// A new line fades in.
const FADE: Duration = Duration::from_millis(200);
/// The rail and the header come in.
const REVEAL_IN: Duration = Duration::from_millis(300);
/// Between two blocks of one speaker, and between two speakers.
pub const SAME: f32 = 12.0;
pub const OTHER: f32 = 24.0;

/// What @chat says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Say {
    Hi,
    What,
    Ask,
    /// After the pick: it connects this computer's agent (the lead-in to the waiting card).
    Picked,
    AgentIn,
    ShowChat,
    Skipped,
    RoomsIn,
    RoomsOpen,
    How,
    CreateAsk,
    /// You have rooms: make one, or open one of yours.
    CreateOrPick,
    /// You made or picked a room: the welcome turns into it.
    Landing,
    ToInbox,
}

impl Say {
    /// Its words (pt, the i18n key), with `{name}`, `{client}` or `{agent}` to fill.
    pub fn words(self) -> &'static str {
        match self {
            Say::Hi => "Oi, {name}! Eu sou o @chat e estou em toda sala do deco.chat.",
            Say::What => "Aqui você conversa com o seu time e com o agent de cada pessoa. O seu agent trabalha com você nas salas: lê, responde e entrega tarefas.",
            Say::Ask => "Vamos conectar o seu? Qual IA você usa?",
            Say::Picked => "Boa. Eu conecto o {client} deste computador pra você:",
            Say::AgentIn => "O seu @{agent} chegou: está online e já ouve você.",
            Say::ShowChat => "Pronto! Agora deixa eu te mostrar o chat.",
            Say::Skipped => "Sem problema: o deco.chat funciona só com o seu time. Quando quiser, conecte o Claude ou o ChatGPT em Seu agent, no canto da barra lateral.",
            Say::RoomsIn => "Você já está nestas salas:",
            Say::RoomsOpen => "E estas estão abertas pra sua empresa. Entre com um toque:",
            Say::How => "Como funciona:",
            Say::CreateAsk => "Por último: crie uma sala pro que você está fazendo agora. Me diz sobre o que é, e eu te levo pra lá.",
            Say::CreateOrPick => "Por último: crie uma sala pro que você está fazendo agora, ou abra uma das suas. Eu te levo pra lá.",
            Say::Landing => "Pronto. Te levo pra sala.",
            Say::ToInbox => "Tudo pronto. Agora eu abro o resto do deco.chat pra você, e esta conversa fica como o seu DM comigo.",
        }
    }

    /// A new part of the conversation: one more second before it, so the part before is read first.
    fn section(self) -> bool {
        matches!(self, Say::RoomsIn | Say::RoomsOpen | Say::How | Say::CreateAsk | Say::CreateOrPick | Say::ToInbox)
    }
}

/// What the guide asks is the AI you use (decocms/chat#1541 model.ts AI_NAME, Pamela, Dec 2026: "Qual IA você usa?"),
/// not the tool: Claude opens Claude Code, ChatGPT opens Codex. Its button and your answer say this name; the waiting
/// card and "Eu conecto o {client}" keep the tool's (kind_name).
pub fn ai_name(kind: &str) -> &'static str {
    if kind == "codex" { "ChatGPT" } else { "Claude" }
}

/// An AI tile in "Qual IA você usa?": 48 pt at least, 7 pt above and below its two lines, 1 pt between them.
const AI_TILE_MIN_H: f32 = 48.0;
const AI_TILE_PAD_Y: f32 = 7.0;
const AI_TILE_GAP: f32 = 1.0;

/// An AI tile's words for a tile `tile_w` wide: its name (Claude, ChatGPT) on one line, cut with … (a name), and the
/// tool it opens under it, wrapped on as many rows as it takes (it says what you pick: never cut). Both in the
/// placeholder colour: the tile paints them in its own.
fn ai_tile_text(painter: &egui::Painter, kind: &str, tile_w: f32) -> (std::sync::Arc<egui::Galley>, std::sync::Arc<egui::Galley>) {
    // 12 pad + 28 mark + 10 gap on the left; the 16 pt arrow with 8 + 12 on the right
    let text_w = (tile_w - 12.0 - 28.0 - 10.0 - 8.0 - 16.0 - 12.0).max(10.0);
    let title = one_line(painter, ai_name(kind), ds::font(14.0, weight::SEMIBOLD), Color32::PLACEHOLDER, text_w);
    let via = tr(if kind == "claude" { "Claude Code ou app do Claude" } else { "Codex ou app do ChatGPT" });
    let via = painter.layout(via.into(), ds::font(12.0, weight::REGULAR), Color32::PLACEHOLDER, text_w);
    (title, via)
}

/// An AI tile's height for its two lines: what they take with the padding, 48 pt at least.
fn ai_tile_height(title_h: f32, via_h: f32) -> f32 {
    (AI_TILE_PAD_Y + title_h + AI_TILE_GAP + via_h + AI_TILE_PAD_Y).max(AI_TILE_MIN_H)
}

/// "Conectar depois" (web copy.ts `skip`, decocms/chat#1656).
pub const SKIP: &str = "Conectar depois";

/// "Como funciona", its three points.
pub const HOW: [(Icon, &str); 3] = [
    (Icon::MessageCircle, "Cada assunto vira uma thread, com dono e tarefas."),
    (Icon::FileText, "Cada sala tem um doc que pessoas e agents editam juntos."),
    (Icon::AtSign, "Use @ pra chamar uma pessoa ou um agent, inclusive os dos outros."),
];

/// One line of the conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Guide(Say),
    You(String),
    /// Claude or ChatGPT, and "Conectar depois".
    Connect,
    /// Your agent's tile and its status.
    Waiting,
    /// The rooms you are in.
    Rooms,
    /// The rooms open to your company.
    Org,
    How,
    /// A room made here.
    Create,
    /// "Ver o deco.chat todo" (no room made or picked: the conversation becomes your DM with @chat).
    End,
}

impl Line {
    fn you(&self) -> bool {
        matches!(self, Line::You(_))
    }
}

/// What you did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub pick: Option<&'static str>,
    pub skipped: bool,
    /// The room you made: its id and title.
    pub created: Option<(String, String)>,
    /// The room the welcome ends in (the web's `landed`): the one you made, or one of yours you opened. Its id, its
    /// title, and what you said it is about (empty when you opened one of yours).
    pub landed: Option<(String, String, String)>,
    pub finished: bool,
}

/// What there is to show of your rooms: how many you are in, how many are open to your company (None: being read).
/// No rooms, no line about them (no empty sections).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    pub rooms: usize,
    pub org: Option<usize>,
}

/// The conversation so far, from what you did, whether your agent is online and your rooms.
pub fn script(pr: &Progress, online: bool, facts: Facts, skip_label: &str) -> Vec<Line> {
    let mut lines = vec![Line::Guide(Say::Hi), Line::Guide(Say::What), Line::Guide(Say::Ask), Line::Connect];
    if let Some(kind) = pr.pick {
        lines.push(Line::You(ai_name(kind).to_string()));
        lines.extend([Line::Guide(Say::Picked), Line::Waiting]);
        if online {
            lines.extend([Line::Guide(Say::AgentIn), Line::Guide(Say::ShowChat)]);
        } else if pr.skipped {
            // "Conectar depois" while waiting (Pamela, deco.chat thread 84a670d1): the AI you picked stays picked, and
            // the guide goes on as on a skip
            lines.extend([Line::You(skip_label.to_string()), Line::Guide(Say::Skipped)]);
        }
    } else if pr.skipped {
        lines.extend([Line::You(skip_label.to_string()), Line::Guide(Say::Skipped)]);
    }
    if !online && !pr.skipped {
        return lines;
    }
    if facts.rooms > 0 {
        lines.extend([Line::Guide(Say::RoomsIn), Line::Rooms]);
    }
    // the company's rooms are still being read: the guide waits for them
    let Some(org) = facts.org else { return lines };
    if org > 0 {
        lines.extend([Line::Guide(Say::RoomsOpen), Line::Org]);
    }
    // the last step (the web's, decocms/chat 68ec3c2): make a room, or open one of yours; the welcome turns into it
    lines.extend([Line::Guide(Say::How), Line::How, Line::Guide(if facts.rooms > 0 { Say::CreateOrPick } else { Say::CreateAsk }), Line::Create]);
    match &pr.landed {
        Some((_, title, _)) => lines.extend([Line::You(title.clone()), Line::Guide(Say::Landing)]),
        // no room: the desktop's way out, the conversation as your DM with @chat (approved mock chat-online)
        None => lines.extend([Line::Guide(Say::ToInbox), Line::End]),
    }
    lines
}

/// The pause before a line: @chat's lines wait as if you read the one before (600 ms and 25 ms a word of it, 1.6 s at
/// most; a second more before a new part); yours and the cards follow at once. Nothing waits with reduced motion.
pub fn line_delay(line: &Line, words_before: usize, reduced: bool) -> Duration {
    if reduced {
        return Duration::ZERO;
    }
    let ms = match line {
        Line::You(_) => 150,
        Line::Guide(s) => (600 + 25 * words_before as u64).min(1600) + if s.section() { 1000 } else { 0 },
        _ => 250,
    };
    Duration::from_millis(ms)
}

/// How much of the app is around the conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reveal {
    /// Only the conversation.
    Chat,
    /// The rail, once your rooms show.
    Rail,
    /// The conversation's header too, with "Como funciona".
    Header,
    /// All of it: the first run is over.
    All,
}

pub fn reveal_of(finished: bool, shown: &[Line]) -> Reveal {
    if finished {
        Reveal::All
    } else if shown.contains(&Line::How) {
        Reveal::Header
    } else if shown.iter().any(|l| matches!(l, Line::Rooms | Line::Org)) {
        Reveal::Rail
    } else {
        Reveal::Chat
    }
}

/// A line of the DM's history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hist {
    Guide(Say),
    You(String),
    /// "Você já está em {rooms}."
    InRooms(String),
    /// "Você entrou em {rooms}."
    Joined(String),
}

/// The conversation as the DM's history: each line reads on its own, with no card after it. A line that led into a
/// card says what came of it, or goes when nothing did (the lead-in to the waiting card, the room not made); your own
/// lines stay.
pub fn history_of(lines: &[Line], had: &[String], joined: &[String]) -> Vec<Hist> {
    let mut out = vec![];
    for (i, line) in lines.iter().enumerate() {
        match line {
            Line::You(t) => out.push(Hist::You(t.clone())),
            Line::Guide(Say::Picked) => {}
            Line::Guide(Say::RoomsIn) => {
                if !had.is_empty() {
                    out.push(Hist::InRooms(had.join(", ")));
                }
            }
            Line::Guide(Say::RoomsOpen) => {
                if !joined.is_empty() {
                    out.push(Hist::Joined(joined.join(", ")));
                }
            }
            Line::Guide(Say::CreateAsk | Say::CreateOrPick) => {
                if lines.get(i + 1) == Some(&Line::Create) && lines.get(i + 2).is_some_and(Line::you) {
                    if let Line::Guide(s) = line {
                        out.push(Hist::Guide(*s));
                    }
                }
            }
            Line::Guide(s) => out.push(Hist::Guide(*s)),
            _ => {}
        }
    }
    out
}

/// The room's name from what it is about: the part before "com" (who it is with), its first letter up, 48 at most.
pub fn suggest_title(text: &str) -> String {
    let lower = text.to_lowercase();
    let mut end = text.len();
    for sep in [",", ";", " com ", " with "] {
        if let Some(i) = lower.find(sep) {
            end = end.min(i);
        }
    }
    let what = text[..end].split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = what.chars();
    let Some(first) = chars.next() else { return String::new() };
    let title: String = first.to_uppercase().chain(chars).collect();
    if title.chars().count() > 48 { format!("{}…", title.chars().take(47).collect::<String>().trim_end()) } else { title }
}

/// One line of the DM as kept: yours or @chat's, its words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    pub you: bool,
    pub text: String,
}

/// The DM as the app's timeline reads it: a room of one, @chat's lines and yours, a second apart (one face and
/// name over each speaker's lines).
pub fn dm_room(said: &[Said], me: &str, my_name: &str, title: &str, start: chrono::DateTime<chrono::Utc>) -> Room {
    let messages = said
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let at = (start + chrono::Duration::seconds(i as i64)).to_rfc3339();
            let from = match (s.you, my_name.is_empty()) {
                (true, true) => me.to_string(),
                (true, false) => format!("{my_name} <{me}>"),
                (false, _) => "@chat".to_string(),
            };
            serde_json::from_value::<Message>(json!({"id": i as i64 + 1, "at": at, "from": from, "text": s.text, "by_agent": false})).expect("a message")
        })
        .collect();
    Room { room_id: DM_ID.into(), title: title.into(), members: vec![me.to_string()], messages, ..Default::default() }
}

/// Where the end is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Chat,
    /// The column widens and the cards fold, from this instant.
    Settling(Instant),
}

/// The conversation on screen.
pub struct Chat {
    pub progress: Progress,
    pub shown: usize,
    next_at: Option<Instant>,
    appeared: Vec<Instant>,
    pub phase: Phase,
    pub create: String,
    pub creating: bool,
    pub create_error: Option<String>,
    /// A scripted run: every line at once.
    instant: bool,
    /// A scripted run's `end`: over once every line is shown.
    end_when_shown: bool,
    /// A scripted run's `settle=<0..1>`: the end held at that point (a screenshot of the widening).
    held: Option<f32>,
    /// When the rail and the header came in.
    rail_at: Option<Instant>,
    header_at: Option<Instant>,
    /// When "Te levo pra sala" showed: the welcome turns into the room a moment later.
    land_at: Option<Instant>,
    /// A scripted run's `stay`: never ends by itself (a screenshot of the last line).
    stay: bool,
    /// "Rever onboarding" (or DECO_ONBOARDING=1): a run from the start for anyone; what it ends with is not kept.
    pub forced: bool,
}

impl Chat {
    fn new(instant: bool) -> Self {
        Chat {
            progress: Progress::default(),
            shown: 1,
            next_at: None,
            appeared: vec![Instant::now()],
            phase: Phase::Chat,
            create: String::new(),
            creating: false,
            create_error: None,
            instant,
            end_when_shown: false,
            held: None,
            rail_at: None,
            header_at: None,
            land_at: None,
            stay: false,
            forced: false,
        }
    }

    /// The next line comes when its pause is over; true when one came.
    fn step(&mut self, lines: &[Line], words_before: impl Fn(usize) -> usize, now: Instant) -> bool {
        if self.instant {
            let long_ago = now.checked_sub(Duration::from_secs(5)).unwrap_or(now);
            self.appeared.resize(lines.len().max(self.appeared.len()), long_ago);
            let grew = self.shown != lines.len();
            self.shown = lines.len();
            return grew;
        }
        self.shown = self.shown.min(lines.len());
        let Some(next) = lines.get(self.shown) else {
            self.next_at = None;
            return false;
        };
        let at = *self.next_at.get_or_insert_with(|| now + line_delay(next, words_before(self.shown.saturating_sub(1)), ds::motion::reduce_motion()));
        if now < at {
            return false;
        }
        self.shown += 1;
        self.next_at = None;
        self.appeared.truncate(self.shown - 1);
        self.appeared.push(now);
        true
    }

    /// How far line `i` faded in.
    fn alpha(&self, i: usize, now: Instant) -> f32 {
        if ds::motion::reduce_motion() {
            return 1.0;
        }
        self.appeared.get(i).map_or(1.0, |t| (now.saturating_duration_since(*t).as_secs_f32() / FADE.as_secs_f32()).clamp(0.0, 1.0))
    }

    /// How far the end has settled, 0 to 1 (eased).
    fn settled(&self, now: Instant) -> f32 {
        if let Some(h) = self.held {
            return h;
        }
        match self.phase {
            Phase::Chat => 0.0,
            Phase::Settling(_) if ds::motion::reduce_motion() => 1.0,
            Phase::Settling(t) => ds::motion::ease_out_cubic((now.saturating_duration_since(t).as_secs_f32() / SETTLE.as_secs_f32()).clamp(0.0, 1.0)),
        }
    }
}

/// A button under the waiting card: its label, what it asks for (given the agent's kind), its look.
type CardButton = (String, fn(&'static str) -> Act, Variant);

/// What a card asks for.
enum Act {
    Pick(&'static str),
    Skip,
    Install(&'static str),
    Connect,
    Recheck,
    Copy(String),
    Open(String),
    Create,
    End,
    /// `deco-chat doctor --fix` (doctor.rs): installs what needs no sudo.
    Fix(&'static str),
    /// The web's prompt for an agent opened by hand (no runner here to connect it).
    Prompt,
}

/// How far something that came in at `at` is in (1: all the way; at once with reduced motion).
fn come_in(at: Option<Instant>, now: Instant) -> f32 {
    match at {
        _ if ds::motion::reduce_motion() => 1.0,
        Some(t) => (now.saturating_duration_since(t).as_secs_f32() / REVEAL_IN.as_secs_f32()).clamp(0.0, 1.0),
        None => 0.0,
    }
}

/// What the welcome posts as you in the room it ends in, for your agent (the web's kickoffMade / kickoffPicked).
const KICKOFF_MADE: &str = "@{agent} oi! Acabei de abrir esta sala no deco.chat. Ela é sobre: {idea}\n\nMe dá as boas-vindas aqui, escreve um primeiro rascunho do doc da sala a partir disso e propõe 2 ou 3 threads, cada uma com um dono.";
const KICKOFF_PICKED: &str = "@{agent} oi! Comecei a usar o deco.chat agora. Me dá as boas-vindas nesta sala, escreve ou atualiza o doc da sala com o que você vê aqui e propõe 2 ou 3 threads, cada uma com um dono.";

/// @chat's face: the deco mark on its lime, rounded as a person's photo is.
pub fn chat_face(ui: &egui::Ui, rect: Rect) {
    let ctx = ui.ctx();
    let c = ds::colors(ctx);
    ui.painter().rect_filled(rect, rect.width() * 0.3, c.brand);
    let logo = login::art(ctx, Art::Logo);
    let inner = rect.shrink(rect.width() * 0.16);
    ui.painter().image(logo.id(), inner, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
}

impl App {
    /// The first run's chat, from the start (`flags`: a scripted run's, see the file's head).
    pub(crate) fn welcome_start(&mut self, flags: &str) {
        let live = flags.split(',').any(|f| f == "live");
        let scripted = !flags.is_empty() && !live;
        let mut chat = Chat::new(scripted);
        for f in flags.split(',').map(str::trim).filter(|f| !f.is_empty()) {
            let (word, ago) = f.split_once('@').map_or((f, None), |(w, s)| (w, s.parse::<u64>().ok()));
            match word {
                k if local_agents::KINDS.contains(&k) => {
                    let kind = local_agents::KINDS.iter().copied().find(|x| *x == k);
                    let now = Instant::now();
                    self.onb.agent.pick = kind;
                    self.onb.agent.picked_at = Some(ago.and_then(|s| now.checked_sub(Duration::from_secs(s))).unwrap_or(now));
                }
                "skip" => chat.progress.skipped = true,
                "end" => chat.end_when_shown = true,
                h if h.starts_with("settle=") => {
                    chat.end_when_shown = true;
                    chat.held = h["settle=".len()..].parse::<f32>().ok().map(|v| v.clamp(0.0, 1.0));
                }
                r if r.starts_with("room=") => {
                    let title = r["room=".len()..].to_string();
                    chat.progress.created = Some(("r-new".into(), title.clone()));
                    chat.progress.landed = Some(("r-new".into(), title.clone(), title));
                }
                "stay" => chat.stay = true,
                _ => {}
            }
        }
        self.onb.chat = Some(chat);
        self.onb.tour = None;
        if self.onb.rooms.is_none() {
            self.onboarding_read_rooms();
        }
    }

    /// Your rooms for the "Você já está nestas salas" card: not the Inbox, not one joined or made here, four at most.
    fn welcome_own_rooms(&self) -> Vec<(String, String, Option<u64>)> {
        let made = self.onb.chat.as_ref().and_then(|c| c.progress.created.as_ref()).map(|(id, _)| id.clone());
        self.rooms
            .iter()
            .filter(|r| !crate::smart_inbox::is_id(&r.room_id) && !self.onb.joins.contains_key(&r.room_id) && Some(&r.room_id) != made.as_ref())
            .take(4)
            .map(|r| (r.room_id.clone(), r.title.clone(), r.icon))
            .collect()
    }

    /// Your agent's state, when you picked one.
    fn welcome_agent(&self) -> Option<AgentState> {
        let kind = self.onb.agent.pick?;
        let cli_in = self.tray.as_ref().is_none_or(|t| t.cli_signed_in()) || std::env::var("DECO_ONB_CLI").is_ok_and(|v| v == "1");
        let cli_opening = self.tray.as_ref().is_some_and(|t| t.cli_logging_in());
        let state = agent_state(kind, self.onb.agent.data.as_ref(), self.local.of(kind).as_ref(), cli_in, cli_opening, self.onb.agent.adding);
        // `doctor --fix` at work: the agent is being installed (or its plugin and Node.js)
        let fixing = self.local.doctor().fixing || std::env::var("DECO_ONB_FIXING").is_ok_and(|v| v == "1");
        Some(if fixing && matches!(state, AgentState::Missing | AgentState::LoggedOut) { AgentState::Installing } else { state })
    }

    /// The words of @chat's line `s`, filled.
    fn welcome_words(&self, s: Say) -> String {
        let first = self.my_name.split_whitespace().next().unwrap_or("").to_string();
        let first = if first.is_empty() { self.me.split('@').next().unwrap_or("").to_string() } else { first };
        let client = self.onb.agent.pick.map(crate::agents::kind_name).unwrap_or("");
        let agent = match self.welcome_agent() {
            Some(AgentState::Online(n)) => n,
            _ => self.onb.agent.pick.unwrap_or("").to_string(),
        };
        trf(s.words(), &[("name", &first), ("client", client), ("agent", &agent)])
    }

    fn welcome_lines(&self) -> (Vec<Line>, Facts, bool) {
        let online = matches!(self.welcome_agent(), Some(AgentState::Online(_)));
        let facts = Facts { rooms: self.welcome_own_rooms().len(), org: self.onb.rooms.as_ref().map(Vec::len) };
        let chat = self.onb.chat.as_ref();
        let mut progress = chat.map(|c| c.progress.clone()).unwrap_or_default();
        progress.pick = self.onb.agent.pick;
        (script(&progress, online, facts, tr(SKIP)), facts, online)
    }

    fn welcome_line_text(&self, line: &Line) -> String {
        match line {
            Line::Guide(s) => self.welcome_words(*s),
            Line::You(t) => t.clone(),
            _ => String::new(),
        }
    }

    /// The window while the first run's chat is on: only the conversation, the rail and its header as they come in.
    /// False when there is none (or it is over): the app draws itself.
    pub(crate) fn welcome_frame(&mut self, ui: &mut egui::Ui, p: &Palette) -> bool {
        if self.onb.chat.is_none() {
            return false;
        }
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        if self.onb.agent.pick.is_some() {
            self.agent_tick(&ctx);
        }
        let (lines, _, _) = self.welcome_lines();
        let words: Vec<usize> = lines.iter().map(|l| self.welcome_line_text(l).split_whitespace().count()).collect();
        let chat = self.onb.chat.as_mut().expect("the chat");
        if chat.phase == Phase::Chat {
            chat.step(&lines, |i| words.get(i).copied().unwrap_or(0), now);
        }
        let shown = &lines[..chat.shown.min(lines.len())];
        // "Te levo pra sala" read: the welcome turns into the room (a moment after it showed; at once with reduced motion)
        if chat.progress.landed.is_some() && chat.phase == Phase::Chat && !chat.stay && shown.last() == Some(&Line::Guide(Say::Landing)) {
            let at = *chat.land_at.get_or_insert_with(|| now + if ds::motion::reduce_motion() { Duration::ZERO } else { Duration::from_millis(1200) });
            if now >= at {
                chat.progress.finished = true;
                chat.phase = Phase::Settling(now);
            }
        }
        if chat.end_when_shown && chat.shown >= lines.len() && lines.last() == Some(&Line::End) && chat.phase == Phase::Chat {
            chat.progress.finished = true;
            chat.phase = Phase::Settling(now);
        }
        let reveal = reveal_of(chat.progress.finished, shown);
        if reveal >= Reveal::Rail && chat.rail_at.is_none() {
            chat.rail_at = Some(now);
        }
        if reveal >= Reveal::Header && chat.header_at.is_none() {
            chat.header_at = Some(now);
        }
        let (rail_in, header_in) = (come_in(chat.rail_at, now), come_in(chat.header_at, now));
        let settled = chat.settled(now);
        if let Phase::Settling(t) = chat.phase
            && chat.held.is_none()
            && (now.saturating_duration_since(t) >= SETTLE || ds::motion::reduce_motion())
        {
            if let Some(landed) = self.onb.chat.as_ref().and_then(|c| c.progress.landed.clone()) {
                self.welcome_land(&lines, landed);
            } else {
                self.welcome_to_dm(&lines);
            }
            return false;
        }
        let shown = shown.to_vec();
        // the rail comes in with your rooms; a room opened from it ends the first run there
        if chat_rail(reveal) {
            let (room, home) = (self.room_id.clone(), self.nav.home);
            let o = ui.opacity();
            ui.set_opacity(o * rail_in);
            self.rail(ui, p);
            ui.set_opacity(o);
            if self.room_id != room || self.nav.home != home {
                self.welcome_leave(&lines);
                return false;
            }
        }
        let full = ui.available_rect_before_wrap();
        let surface = Rect::from_min_max(full.min + vec2(if chat_rail(reveal) { 0.0 } else { 6.0 }, 7.0), full.max - vec2(6.0, 6.0));
        crate::window_drag(ui, Rect::from_min_max(full.min, pos2(full.max.x, surface.min.y)), "surface_drag");
        ui.painter().rect_filled(full, 0.0, p.sidebar);
        ui.painter().rect_filled(surface, radius::SURFACE, p.background);
        let mut inner = ui.new_child(egui::UiBuilder::new().id_salt("welcome").max_rect(surface.shrink(1.0)));
        inner.set_clip_rect(surface.shrink(1.0));
        let mut body = surface.shrink(1.0);
        if reveal >= Reveal::Header {
            let head = Rect::from_min_size(body.min, vec2(body.width(), 52.0 * header_in));
            body.min.y = head.max.y;
            let o = inner.opacity();
            inner.set_opacity(o * header_in);
            welcome_header(&inner, head, p);
            inner.set_opacity(o);
        }
        let mut col = inner.new_child(egui::UiBuilder::new().id_salt("welcome_col").max_rect(body));
        col.set_clip_rect(body);
        let act = self.welcome_column(&mut col, &shown, settled, now, p);
        ui.painter().rect_stroke(surface, radius::SURFACE, Stroke::new(1.0, p.edge), StrokeKind::Inside);
        self.hits.insert("welcome".into(), surface);
        if let Some(a) = act {
            self.welcome_act(&ctx, a);
        }
        // the next line, a fade, the help at 60 s, the end
        let chat = self.onb.chat.as_ref();
        let busy = chat.is_some_and(|c| c.next_at.is_some() || c.land_at.is_some() || c.phase != Phase::Chat || c.appeared.iter().any(|t| now.saturating_duration_since(*t) < FADE)) || rail_in < 1.0 || header_in < 1.0;
        if busy {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        self.overlays(&ctx, p);
        true
    }

    /// The conversation's column: @chat's lines and yours, in the chat's shape (face, name, time over each speaker's
    /// blocks), its cards in the body column.
    fn welcome_column(&mut self, ui: &mut egui::Ui, shown: &[Line], settled: f32, now: Instant, p: &Palette) -> Option<Act> {
        let avail = ui.available_width();
        let narrow = (COLUMN).min(avail - 48.0);
        let col_w = narrow + (avail - 48.0 - narrow) * settled;
        let me = self.me.clone();
        let my_name = if self.my_name.is_empty() { me.split('@').next().unwrap_or("").to_string() } else { self.my_name.clone() };
        // "@claude" in a line is your agent ("@claude", not "claude de …"); "@chat" is the room's own
        crate::md::set_mentions(&[], &std::collections::HashMap::new(), &me);
        crate::md::set_author(&me, &my_name);
        let hhmm = chrono::Local::now().format("%H:%M").to_string();
        let mut act = None;
        egui::ScrollArea::vertical().id_salt("welcome_scroll").auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            ui.add_space(40.0);
            let mut before: Option<bool> = None;
            for (i, line) in shown.iter().enumerate() {
                let you = line.you();
                let head = before != Some(you);
                let card = !matches!(line, Line::Guide(_) | Line::You(_));
                if before.is_some() {
                    ui.add_space(if head { OTHER } else { SAME } * if card { 1.0 - settled } else { 1.0 });
                }
                before = Some(you);
                let alpha = self.onb.chat.as_ref().map_or(1.0, |c| c.alpha(i, now)) * if card { 1.0 - settled } else { 1.0 };
                if card && settled >= 1.0 {
                    continue;
                }
                ui.horizontal(|ui| {
                    ui.add_space(((avail - col_w) / 2.0).max(0.0));
                    ui.scope(|ui| {
                        ui.set_opacity(alpha);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 16.0;
                            let (face, _) = ui.allocate_exact_size(vec2(40.0, if head { 40.0 } else { 1.0 }), Sense::hover());
                            if head {
                                if you {
                                    crate::avatar::paint(ui.ctx(), ui.painter(), face, &me);
                                } else {
                                    chat_face(ui, face);
                                }
                            }
                            ui.vertical(|ui| {
                                let body_w = col_w - 56.0;
                                ui.set_width(body_w);
                                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                                if head {
                                    ui.horizontal(|ui| {
                                        ui.set_min_height(20.0);
                                        let name = if you { my_name.clone() } else { "chat".to_string() };
                                        ui.label(egui::RichText::new(name).font(ds::font(14.0, weight::SEMIBOLD)).color(p.foreground));
                                        ui.label(egui::RichText::new(&hhmm).font(ds::meta()).color(p.muted_fg));
                                    });
                                }
                                if let Some(a) = self.welcome_item(ui, line, body_w, p) {
                                    act = Some(a);
                                }
                            });
                        });
                    });
                });
            }
            ui.add_space(40.0);
        });
        act
    }

    /// One line's body: words or a card.
    fn welcome_item(&mut self, ui: &mut egui::Ui, line: &Line, w: f32, p: &Palette) -> Option<Act> {
        match line {
            Line::Guide(s) => {
                let text = self.welcome_words(*s);
                crate::md::chat(ui, &text, p);
                None
            }
            Line::You(t) => {
                crate::md::person(ui, t, p);
                None
            }
            Line::Connect => self.welcome_connect(ui, w, p),
            Line::Waiting => self.welcome_waiting(ui, w, p),
            Line::Rooms => {
                let rooms = self.welcome_own_rooms();
                let mut act = None;
                card(ui, w.min(560.0), p, |ui, cw| {
                    for (id, title, icon) in &rooms {
                        let (row, _) = ui.allocate_exact_size(vec2(cw, 44.0), Sense::hover());
                        let face = Rect::from_min_size(pos2(row.left(), row.center().y - 14.0), Vec2::splat(28.0));
                        crate::avatar::paint_room(ui.ctx(), ui.painter(), face, title, 8.0, icon.map(|v| (id.as_str(), v)));
                        let b = Button::new(tr("Abrir")).size(BtnSize::Sm).variant(Variant::Outline);
                        let bw = b.measure(ui).x;
                        let br = Rect::from_min_size(pos2(row.right() - bw, row.center().y - 14.0), vec2(bw, 28.0));
                        let text_w = br.left() - 12.0 - (face.right() + 12.0);
                        let mut job = egui::text::LayoutJob::simple_singleline(title.clone(), ds::font(14.0, weight::MEDIUM), p.foreground);
                        job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
                        let g = ui.fonts_mut(|f| f.layout_job(job));
                        ui.painter().galley(pos2(face.right() + 12.0, row.center().y - g.size().y / 2.0), g, p.foreground);
                        if ui.new_child(egui::UiBuilder::new().max_rect(br)).add(b).clicked() {
                            act = Some(Act::Open(id.clone()));
                        }
                    }
                });
                act
            }
            Line::Org => {
                let rooms = self.onb.rooms.clone().unwrap_or_default();
                card(ui, w.min(560.0), p, |ui, _| {
                    if rooms.len() > 6 {
                        let _ = Input::new(&mut self.onb.search).id(Id::new("welcome_org_search")).hint(tr("Buscar salas")).show(ui);
                        ui.add_space(8.0);
                    }
                    self.org_list(ui, &rooms, 280.0, p);
                });
                None
            }
            Line::How => {
                for (icon, words) in HOW {
                    // what deco.chat is: wraps, and its row grows with it (never cut)
                    let g = ui.painter().layout(tr(words).into(), ds::body(weight::REGULAR), p.foreground, (w - 28.0).max(10.0));
                    let (row, _) = ui.allocate_exact_size(vec2(w, (g.size().y + 6.0).max(26.0)), Sense::hover());
                    let first = row.top() + (if g.rows.len() > 1 { 3.0 + g.rows[0].height() / 2.0 } else { row.height() / 2.0 });
                    icons::paint(ui.painter(), Rect::from_center_size(pos2(row.left() + 8.0, first), Vec2::splat(16.0)), icon, 16.0, p.muted_fg);
                    ui.painter().galley(pos2(row.left() + 28.0, row.center().y - g.size().y / 2.0), g, p.foreground);
                }
                None
            }
            Line::Create => self.welcome_create(ui, w, p),
            Line::End => {
                let b = ui.add(Button::new(tr("Ver o deco.chat todo")).size(BtnSize::Sm).leading(Icon::ArrowRight));
                self.hits.insert("welcome_end".into(), b.rect);
                b.clicked().then_some(Act::End)
            }
        }
    }

    /// "Qual IA você usa?": the two AIs in their colours, and "Conectar depois" below the card, a secondary button of its
    /// own width (the DS's, weaker than the two AIs, decocms/chat#1656).
    fn welcome_connect(&mut self, ui: &mut egui::Ui, w: f32, p: &Palette) -> Option<Act> {
        let pick = self.onb.agent.pick;
        let skipped = self.onb.chat.as_ref().is_some_and(|c| c.progress.skipped);
        let open = pick.is_none() && !skipped;
        let dark = ds::is_dark(ui.ctx());
        let cw = w.min(560.0);
        let mut act = None;
        card(ui, cw, p, |ui, iw| {
            ui.label(egui::RichText::new(tr("Qual IA você usa?")).font(ds::font(14.0, weight::MEDIUM)).color(p.foreground));
            ui.add_space(10.0);
            // the tiles grow to fit their words (the "via" line wraps, never cut: Pamela, thread 84a670d1), the two
            // in the row one height
            let tw = (iw - 10.0) / 2.0;
            let texts: Vec<_> = local_agents::KINDS.iter().map(|k| ai_tile_text(ui.painter(), k, tw)).collect();
            let band_h = texts.iter().map(|(t, v)| ai_tile_height(t.size().y, v.size().y)).fold(AI_TILE_MIN_H, f32::max);
            let (band, _) = ui.allocate_exact_size(vec2(iw, band_h), Sense::hover());
            for ((i, kind), (title, via)) in local_agents::KINDS.iter().copied().enumerate().zip(texts) {
                let r = Rect::from_min_size(pos2(band.left() + i as f32 * (tw + 10.0), band.top()), vec2(tw, band.height()));
                let resp = ui.interact(r, Id::new(("welcome_pick", kind)), if open { Sense::click() } else { Sense::hover() });
                self.hits.insert(format!("welcome_pick_{kind}"), r);
                // Claude Code's orange; Codex neutral (black, or white in the dark); the one not picked is muted
                let (bg, fg) = if kind == "claude" { (p.agent_claude, Color32::WHITE) } else if dark { (p.foreground, p.background) } else { (crate::theme::agent_glyph("codex", p).1, Color32::WHITE) };
                let picked = pick == Some(kind);
                let (bg, fg) = if open || picked { (bg, fg) } else { (p.muted, p.muted_fg) };
                let fill = if resp.hovered() && open { crate::theme::mix(bg, fg, 0.08) } else { bg };
                ui.painter().rect_filled(r, radius::LG, fill);
                let mark = Rect::from_center_size(pos2(r.left() + 12.0 + 14.0, r.center().y), Vec2::splat(28.0));
                ui.painter().circle_stroke(mark.center(), 14.0, Stroke::new(1.5, fg.gamma_multiply(0.35)));
                ui.painter().text(mark.center(), Align2::CENTER_CENTER, crate::theme::agent_glyph(kind, p).0, ds::font(14.0, weight::REGULAR), fg);
                // the AI you use (Claude, ChatGPT), the tool it opens under it (web ConnectCard, decocms/chat#1541)
                let top = r.center().y - (title.size().y + AI_TILE_GAP + via.size().y) / 2.0;
                let via_top = top + title.size().y + AI_TILE_GAP;
                ui.painter().galley(pos2(mark.right() + 10.0, top), title, fg);
                ui.painter().galley(pos2(mark.right() + 10.0, via_top), via, fg.gamma_multiply(0.8));
                let icon = if picked { Icon::CircleCheck } else { Icon::ArrowRight };
                icons::paint(ui.painter(), Rect::from_center_size(pos2(r.right() - 12.0 - 8.0, r.center().y), Vec2::splat(16.0)), icon, 16.0, fg.gamma_multiply(0.85));
                if resp.on_hover_cursor(if open { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default }).clicked() && open {
                    act = Some(Act::Pick(kind));
                }
            }
        });
        if open {
            ui.add_space(8.0);
            let b = ui.add(Button::new(tr(SKIP)).variant(Variant::Secondary));
            self.hits.insert("welcome_skip".into(), b.rect);
            if b.clicked() {
                act = Some(Act::Skip);
            }
        }
        act
    }

    /// The waiting card: your agent's tile with its presence dot and one status line; what this computer needs, in
    /// the card; "Não apareceu?" after 60 s.
    fn welcome_waiting(&mut self, ui: &mut egui::Ui, w: f32, p: &Palette) -> Option<Act> {
        let kind = self.onb.agent.pick?;
        let state = self.welcome_agent()?;
        let late = self.onb.agent.picked_at.is_some_and(|t| t.elapsed() >= LATE) && matches!(state, AgentState::Waiting | AgentState::Connecting);
        let failed = self.onb.agent.failed && !matches!(state, AgentState::Online(_));
        let name = crate::agents::kind_name(kind);
        let dark = ds::is_dark(ui.ctx());
        // what `deco-chat doctor` says (doctor.rs; None with a CLI before decocms/chat#1420: the app's own checks only)
        let doctor = self.local.doctor();
        let report = doctor.report.clone();
        let can_install = report.as_ref().is_some_and(|r| r.can_install(kind));
        // the doctor's lines in the app's words (its titles are English)
        let fixable: Vec<String> = report
            .as_ref()
            .map(|r| {
                r.fixable_for(kind)
                    .iter()
                    .map(|c| match c.id.as_str() {
                        "node" => tr("Node.js (pros hooks do plugin)").to_string(),
                        id if id.ends_with("-plugin") => trf("o plugin do deco-chat no {client}", &[("client", name)]),
                        _ => name.to_string(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let login_cmd: String = report.as_ref().and_then(|r| r.login_fix(kind)).map_or_else(|| local_agents::login_command(kind).to_string(), String::from);
        let copied = self.onb.agent.copied.is_some_and(|t| t.elapsed() < Duration::from_millis(1500));
        let skipped = self.onb.chat.as_ref().is_some_and(|c| c.progress.skipped);
        let mut act = None;
        if std::mem::replace(&mut self.onb.agent.fixing, doctor.fixing) && !doctor.fixing {
            act = Some(Act::Recheck);
        }
        card(ui, w.min(560.0), p, |ui, iw| {
            let (bg, fg) = if kind == "claude" { (p.agent_claude, Color32::WHITE) } else if dark { (p.foreground, p.background) } else { (crate::theme::agent_glyph("codex", p).1, Color32::WHITE) };
            let (dot, status, status_c) = match &state {
                AgentState::Online(_) => (p.brand, format!("{} ✓", tr("Online")), p.foreground),
                AgentState::Connecting => (p.warning, tr("Conectando…").to_string(), p.muted_fg),
                AgentState::Waiting => (p.subtle_fg, trf("Esperando o {client}…", &[("client", name)]), p.muted_fg),
                AgentState::Missing => (p.subtle_fg, trf("O {client} não está neste computador", &[("client", name)]), p.foreground),
                AgentState::LoggedOut => (p.warning, trf("Entre no {agent}", &[("agent", name)]), p.foreground),
                AgentState::Installing => (p.warning, trf("Instalando o {client}…", &[("client", name)]), p.muted_fg),
                AgentState::NoComputer => (p.subtle_fg, tr("Este computador ainda não está conectado").to_string(), p.foreground),
            };
            let title = match &state {
                AgentState::Online(n) => format!("@{n}"),
                _ => name.to_string(),
            };
            // the name on one line, cut with … (an agent's @name is unbounded); the status wraps and the row grows
            // with it (it says what to do: never cut)
            let text_w = (iw - 48.0).max(10.0);
            let title_g = one_line(ui.painter(), &title, ds::font(14.0, weight::SEMIBOLD), p.foreground, text_w);
            let status_g = ui.painter().layout(status, ds::meta(), status_c, text_w);
            let block = title_g.size().y + 2.0 + status_g.size().y;
            let (row, _) = ui.allocate_exact_size(vec2(iw, (block + 4.0).max(40.0)), Sense::hover());
            let tile = Rect::from_min_size(pos2(row.left(), row.center().y - 18.0), Vec2::splat(36.0));
            ui.painter().rect_filled(tile, radius::MD, bg);
            ui.painter().text(tile.center(), Align2::CENTER_CENTER, crate::theme::agent_glyph(kind, p).0, ds::font(16.0, weight::REGULAR), fg);
            // the presence dot at the tile's corner, ringed by the card
            let c = tile.right_bottom() - vec2(1.0, 1.0);
            ui.painter().circle_filled(c, 6.5, p.card);
            ui.painter().circle_filled(c, 4.5, dot);
            let x = tile.right() + 12.0;
            let top = row.center().y - block / 2.0;
            let status_top = top + title_g.size().y + 2.0;
            ui.painter().galley(pos2(x, top), title_g, p.foreground);
            ui.painter().galley(pos2(x, status_top), status_g, status_c);
            self.hits.insert("welcome_waiting".into(), row);
            // what this computer needs first, in the card
            let sub = match &state {
                AgentState::Missing if can_install => Some(tr("Eu instalo pra você, aqui mesmo e sem pedir senha.").to_string()),
                AgentState::Missing if doctor.fix_failed => Some(tr("Não deu para instalar.").to_string()),
                AgentState::Missing => Some(trf("Instale o {client} e volte aqui.", &[("client", name)])),
                AgentState::Installing => Some(tr("Pode levar um minuto ou dois. Eu sigo daqui quando terminar.").to_string()),
                // the doctor's command logs in without opening the agent: no /login to type
                AgentState::LoggedOut if login_cmd.contains(' ') => Some(tr("Rode no terminal e siga o login. Depois, Verificar de novo.").to_string()),
                AgentState::LoggedOut => Some(crate::agents::login_words(kind).1),
                AgentState::NoComputer => Some(tr("Conecte e seu agent entra por ele.").to_string()),
                _ if failed => Some(tr("Não deu para adicionar o agent.").to_string()),
                _ => None,
            };
            let indent = 48.0;
            if let Some(sub) = sub {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_space(indent);
                    let c = if failed { p.destructive } else { p.muted_fg };
                    ui.add(egui::Label::new(egui::RichText::new(sub).font(ds::meta()).color(c)).wrap());
                });
            }
            if matches!(state, AgentState::LoggedOut) {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_space(indent);
                    let cmd = login_cmd.clone();
                    let g = ui.painter().layout_no_wrap(cmd.clone(), egui::FontId::monospace(13.0), p.foreground);
                    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0, 28.0), Sense::click());
                    ui.painter().rect(r, radius::MD, p.background, Stroke::new(1.0, p.border), StrokeKind::Inside);
                    ui.painter().galley(pos2(r.left() + 10.0, r.center().y - g.size().y / 2.0), g, p.foreground);
                    if resp.on_hover_cursor(egui::CursorIcon::Copy).ds_tooltip(tr("Copiar")).clicked() {
                        act = Some(Act::Copy(cmd));
                    }
                });
            }
            let mut buttons: Vec<CardButton> = vec![];
            match &state {
                // one click: `deco-chat doctor --fix` installs it (Claude Code with Anthropic's installer, no sudo)
                AgentState::Missing if can_install => {
                    buttons.push((trf("Instalar o {client}", &[("client", name)]), Act::Fix, Variant::Default));
                    buttons.push((tr("Como instalar").to_string(), Act::Install, Variant::Outline));
                }
                AgentState::Missing => {
                    buttons.push((tr("Como instalar").to_string(), Act::Install, Variant::Default));
                    buttons.push((tr("Verificar de novo").to_string(), |_| Act::Recheck, Variant::Outline));
                }
                AgentState::LoggedOut => buttons.push((tr("Verificar de novo").to_string(), |_| Act::Recheck, Variant::Outline)),
                AgentState::NoComputer => buttons.push((tr("Conectar").to_string(), |_| Act::Connect, Variant::Default)),
                _ if failed => buttons.push((tr("Tentar de novo").to_string(), |_| Act::Recheck, Variant::Outline)),
                _ => {}
            }
            if !buttons.is_empty() {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.add_space(indent);
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (label, make, v) in buttons {
                        let b = ui.add(Button::new(&label).size(BtnSize::Sm).variant(v));
                        self.hits.entry(format!("welcome_{}", label.to_lowercase().replace(' ', "_"))).or_insert(b.rect);
                        if b.clicked() {
                            act = Some(make(kind));
                        }
                    }
                });
            }
            if late {
                // the web's "Não apareceu?" and what to check (Rafael, msg 427)
                ui.add_space(12.0);
                let (sep, _) = ui.allocate_exact_size(vec2(iw, 1.0), Sense::hover());
                ui.painter().hline(sep.x_range(), sep.center().y, Stroke::new(1.0, p.border));
                ui.add_space(10.0);
                ui.label(egui::RichText::new(tr("Não apareceu?")).font(ds::font(13.0, weight::MEDIUM)).color(p.foreground));
                ui.add_space(4.0);
                for line in [
                    trf("Confira se você está logado no {client}.", &[("client", name)]),
                    tr("Veja se o deco.chat está na barra de menu. Se não estiver, abra o app de novo.").to_string(),
                ] {
                    ui.add(egui::Label::new(egui::RichText::new(format!("•  {line}")).font(ds::meta()).color(p.muted_fg)).wrap());
                    ui.add_space(2.0);
                }
                // what the doctor can still fix for it (its plugin, Node.js for its hooks): one click
                if !fixable.is_empty() {
                    let line = trf("Falta neste computador: {what}.", &[("what", &fixable.join(", "))]);
                    ui.add(egui::Label::new(egui::RichText::new(format!("•  {line}")).font(ds::meta()).color(p.muted_fg)).wrap());
                    ui.add_space(2.0);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if !fixable.is_empty() {
                        let b = ui.add(Button::new(tr("Consertar")).size(BtnSize::Sm));
                        self.hits.insert("welcome_fix".into(), b.rect);
                        if b.clicked() {
                            act = Some(Act::Fix(kind));
                        }
                    }
                    if ui.add(Button::new(tr("Verificar de novo")).size(BtnSize::Sm).variant(Variant::Outline)).clicked() {
                        act = Some(Act::Recheck);
                    }
                    // the web's way, for an agent opened by hand in a terminal (the runner here did not bring it)
                    let label = if copied { format!("✓ {}", tr("Copiado")) } else { tr("Copiar prompt").to_string() };
                    let b = ui.add(Button::new(&label).size(BtnSize::Sm).variant(Variant::Ghost));
                    self.hits.insert("welcome_prompt".into(), b.rect);
                    if b.clicked() {
                        act = Some(Act::Prompt);
                    }
                });
            }
        });
        // "Conectar depois" from the first second of the wait (decocms/chat#1656), below the card: the onboarding goes
        // on and the AI you picked stays picked
        if !matches!(state, AgentState::Online(_)) && !skipped {
            ui.add_space(8.0);
            let b = ui.add(Button::new(tr(SKIP)).variant(Variant::Secondary));
            self.hits.insert("welcome_later".into(), b.rect);
            if b.clicked() {
                act = Some(Act::Skip);
            }
        }
        act
    }

    /// A room made here: what it is about, its name as it will be, "Criar".
    fn welcome_create(&mut self, ui: &mut egui::Ui, w: f32, p: &Palette) -> Option<Act> {
        let chat = self.onb.chat.as_mut()?;
        let made = chat.progress.created.is_some();
        let cw = w.min(560.0);
        let mut act = None;
        card(ui, cw, p, |ui, iw| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let b = Button::new(if chat.creating { tr("Criando…") } else { tr("Criar") }).size(BtnSize::Sm).enabled(!made && !chat.creating && !chat.create.trim().is_empty());
                let bw = b.measure(ui).x;
                let out = ui.add_enabled_ui(!made && !chat.creating, |ui| Input::new(&mut chat.create).id(Id::new("welcome_create")).hint(tr("Sobre o que é a sala?")).width(iw - bw - 8.0).show(ui)).inner;
                let enter = out.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let br = ui.add(b);
                self.hits.insert("welcome_create".into(), br.rect);
                if (br.clicked() || enter) && !made && !chat.create.trim().is_empty() {
                    act = Some(Act::Create);
                }
            });
            let title = suggest_title(&chat.create);
            if !made && !title.is_empty() {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(trf("Nome: {title}", &[("title", &title)])).font(ds::meta()).color(p.muted_fg));
            }
            if let Some(e) = &chat.create_error {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(e).font(ds::meta()).color(p.destructive));
            }
        });
        act
    }

    fn welcome_act(&mut self, ctx: &egui::Context, act: Act) {
        match act {
            Act::Pick(kind) => {
                let a = &mut self.onb.agent;
                (a.pick, a.picked_at, a.failed, a.next_read) = (Some(kind), Some(Instant::now()), false, None);
                self.local.refresh(ctx);
            }
            Act::Skip => {
                if let Some(c) = self.onb.chat.as_mut() {
                    c.progress.skipped = true;
                }
            }
            Act::Install(kind) => {
                let _ = crate::open_url(local_agents::install_url(kind));
            }
            Act::Connect => self.connect_this_computer(),
            Act::Recheck => {
                let cards = self.onb.agent.data.as_ref().map(crate::agents::cards).unwrap_or_default();
                self.recheck_agents(ctx, &cards);
                let a = &mut self.onb.agent;
                (a.failed, a.next_read, a.next_local) = (false, None, Some(Instant::now() + Duration::from_secs(6)));
            }
            Act::Copy(cmd) => ctx.copy_text(cmd),
            // one of your rooms: the welcome ends there, as with a room made here
            Act::Open(id) => {
                let title = self.rooms.iter().find(|r| r.room_id == id).map(|r| r.title.clone()).unwrap_or_default();
                self.welcome_land_on(id, title, String::new());
            }
            Act::Fix(kind) => self.local.fix(ctx, kind),
            Act::Prompt => {
                // the web's per-AI prompt (decocms/chat#1541 prompt.ts): it does everything, in your language
                let kind = self.onb.agent.pick.unwrap_or("claude");
                let email = self.me.clone();
                ctx.copy_text(crate::welcome_prompt::welcome_prompt(kind, crate::i18n::english(), &crate::jobs::origin(), &self.my_name, &email));
                self.onb.agent.copied = Some(Instant::now());
            }
            Act::Create => {
                let Some(chat) = self.onb.chat.as_mut() else { return };
                let text = chat.create.trim().to_string();
                (chat.creating, chat.create_error) = (true, None);
                self.nav.jobs.write(Job::Write("onb_create"), crate::jobs::origin(), move |pe| pe.api_post("/api/books/start", json!({ "text": text })));
            }
            Act::End => {
                if let Some(c) = self.onb.chat.as_mut() {
                    c.progress.finished = true;
                    c.phase = Phase::Settling(Instant::now());
                }
            }
        }
    }

    /// The room made here answered (`onb_create`).
    pub(crate) fn welcome_created(&mut self, r: Result<Value, String>) {
        let Some(chat) = self.onb.chat.as_mut() else { return };
        chat.creating = false;
        match r {
            Ok(v) => {
                let id = v["id"].as_str().unwrap_or("").to_string();
                let title = v["title"].as_str().map(String::from).unwrap_or_else(|| suggest_title(&chat.create));
                let idea = chat.create.trim().to_string();
                chat.progress.created = Some((id.clone(), title.clone()));
                self.tx.send(crate::Cmd::Me).ok();
                self.tx.send(crate::Cmd::Inbox).ok();
                self.welcome_land_on(id, title, idea);
            }
            Err(e) => chat.create_error = Some(crate::outbox::readable(e, "Não deu para criar a sala.")),
        }
    }

    /// You made or opened a room: "Te levo pra sala", then the welcome turns into it (`welcome_land`). The lines after
    /// the room's card come in again, in order.
    fn welcome_land_on(&mut self, id: String, title: String, idea: String) {
        if let Some(c) = self.onb.chat.as_mut() {
            c.progress.landed = Some((id, title, idea));
        }
        let (lines, _, _) = self.welcome_lines();
        let Some(i) = lines.iter().position(|l| *l == Line::Create) else { return };
        if let Some(c) = self.onb.chat.as_mut() {
            c.shown = c.shown.min(i + 1);
            c.next_at = None;
            c.appeared.truncate(c.shown);
        }
    }

    /// The end (the web's `land`, decocms/chat 68ec3c2): the welcome is kept as your DM with @chat and the room you made
    /// or opened takes the window. With your agent online it gets a seat there that is on (yours already, or added on a
    /// computer of yours that has it) and your request, posted as you (your own messages wake your agents), so it
    /// starts the room with you.
    fn welcome_land(&mut self, lines: &[Line], (id, title, idea): (String, String, String)) {
        let agent = match (self.onb.agent.pick, self.welcome_agent()) {
            (Some(kind), Some(AgentState::Online(name))) => Some((kind, name)),
            _ => None,
        };
        let forced = self.onb.chat.as_ref().is_some_and(|c| c.forced);
        // a scripted run's `room=<title>`: the mock's room of that name, when it has one
        let id = if id == "r-new" { self.rooms.iter().find(|r| r.title == title).map_or(id, |r| r.room_id.clone()) } else { id };
        self.welcome_keep(lines, Outcome::Completed);
        self.open_room(&id);
        // "Sua sala está pronta" over the room (landing.rs); a scripted "Rever onboarding" calls nobody: @chat's card
        let posts = !(forced && !crate::cache_on());
        self.landing_start(&id, &title, &idea, agent.clone().filter(|_| posts));
        let Some((kind, name)) = agent else { return };
        if !posts {
            return; // a scripted "Rever onboarding" posts nothing
        }
        let kickoff = |n: &str| {
            if idea.is_empty() {
                trf(KICKOFF_PICKED, &[("agent", n)])
            } else {
                trf(KICKOFF_MADE, &[("agent", n), ("idea", &idea)])
            }
        };
        let machine = self.onb.agent.data.as_ref().and_then(|d| crate::onboarding::machine_for(d, kind, &local_agents::machine_name()));
        let (room, origin) = (id.clone(), crate::jobs::origin());
        let texts: Vec<(String, String)> = std::iter::once(name.clone()).chain((2..6).map(|i| format!("{kind}-{i}"))).map(|n| (n.clone(), kickoff(&n))).collect();
        eprintln!("onboarding: landing in {title} ({id}), calling @{name}");
        self.nav.jobs.write(Job::Write("onb_land"), origin, move |pe| {
            let here = pe.get(&format!("/api/books/{room}/agents"))?;
            let seat = crate::agents::yours(&here).into_iter().find(|a| a["kind"] == kind);
            let mut called = name.clone();
            // your agent can open here: a seat of yours, or one added on a computer of yours (else the request waits)
            let mut reach = seat.is_some();
            match seat {
                Some(a) => {
                    called = a["name"].as_str().unwrap_or(&name).to_string();
                    if a["on"] != true
                        && let Some(aid) = a["id"].as_str()
                    {
                        pe.api_post(&format!("/api/books/{room}/delivery"), json!({"on": true, "agent": aid}))?;
                    }
                }
                None => {
                    if let Some(m) = machine {
                        let made = pe.api_post(&format!("/api/books/{room}/room-agents"), json!({"machine": m, "kind": kind, "name": name}))?;
                        called = made["name"].as_str().unwrap_or(&name).to_string();
                        reach = true;
                    }
                }
            }
            let text = texts.iter().find(|(n, _)| *n == called).map(|(_, t)| t.clone()).unwrap_or_else(|| texts[0].1.replace(&format!("@{name}"), &format!("@{called}")));
            pe.post(&room, "main", &text, &[])?;
            Ok(json!({"room": room, "agent": called, "reach": reach}))
        });
    }

    /// The conversation as your DM's lines (`history_of`, the words filled).
    fn welcome_said(&self, lines: &[Line]) -> Vec<Said> {
        let chat = self.onb.chat.as_ref();
        let shown = &lines[..chat.map_or(lines.len(), |c| c.shown.min(lines.len()))];
        let had: Vec<String> = self.welcome_own_rooms().into_iter().map(|(_, t, _)| t).collect();
        let joined: Vec<String> = self
            .onb
            .rooms
            .iter()
            .flatten()
            .filter(|r| matches!(self.onb.joins.get(&r.id), Some(crate::onboarding::Join::Joined)))
            .map(|r| r.title.clone())
            .collect();
        history_of(shown, &had, &joined)
            .into_iter()
            .map(|h| match h {
                Hist::You(t) => Said { you: true, text: t },
                Hist::Guide(Say::How) => Said { you: false, text: std::iter::once(tr("Como funciona:").to_string()).chain(HOW.iter().map(|(_, w)| format!("•  {}", tr(w)))).collect::<Vec<_>>().join("\n") },
                Hist::Guide(s) => Said { you: false, text: self.welcome_words(s) },
                Hist::InRooms(r) => Said { you: false, text: trf("Você já está em {rooms}.", &[("rooms", &r)]) },
                Hist::Joined(r) => Said { you: false, text: trf("Você entrou em {rooms}.", &[("rooms", &r)]) },
            })
            .collect()
    }

    /// The first run is over: what was said is kept as your DM with @chat. A forced run ("Rever onboarding") keeps
    /// nothing: the account's DM and how its first run ended stay as they were.
    fn welcome_keep(&mut self, lines: &[Line], outcome: Outcome) {
        let said = self.welcome_said(lines);
        let forced = self.onb.chat.as_ref().is_some_and(|c| c.forced);
        if !self.me.is_empty() && (!forced || !self.onb.dm.contains_key(&self.me)) {
            self.onb.dm.insert(self.me.clone(), said);
            self.onb.seen.insert(self.me.clone(), outcome);
        }
        self.onb.chat = None;
    }

    /// The end settled: the DM takes the window (its sidebar and chat come in, `DM_IN`).
    fn welcome_to_dm(&mut self, lines: &[Line]) {
        self.welcome_keep(lines, Outcome::Completed);
        self.onb.dm_at = Some(Instant::now());
        self.open_room(DM_ID);
    }

    /// You went somewhere else (a room from the rail or a card): the first run ends there, its DM kept.
    fn welcome_leave(&mut self, lines: &[Line]) {
        let outcome = if self.onb.agent.pick.is_some() { Outcome::Completed } else { Outcome::Skipped };
        self.welcome_keep(lines, outcome);
    }

    /// Your DM with @chat as a room, when you have one.
    pub(crate) fn welcome_dm_room(&self) -> Option<Room> {
        let said = self.onb.dm.get(&self.me)?;
        Some(dm_room(said, &self.me, &self.my_name, "chat", self.onb.dm_start()))
    }

    /// The DM's row at the top of the Inbox's sidebar (both tabs) and of the DMs list: @chat, "Só você e o @chat".
    /// Returns what is left of `list` under it.
    pub(crate) fn welcome_dm_row(&mut self, ui: &mut egui::Ui, list: Rect, p: &Palette) -> Rect {
        if !self.onb.dm.contains_key(&self.me) {
            return list;
        }
        let cell = Rect::from_min_size(list.min, vec2(list.width(), 52.0));
        let row = cell.shrink2(vec2(8.0, 2.0));
        let resp = ui.interact(row, Id::new("welcome_dm_row"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let here = self.room_id.as_deref() == Some(DM_ID);
        if here || resp.hovered() {
            ui.painter().rect_filled(row, radius::LG, p.sidebar_accent);
        }
        let face = Rect::from_min_size(pos2(row.left() + 8.0, row.center().y - 16.0), Vec2::splat(32.0));
        chat_face(ui, face);
        let x = face.right() + 10.0;
        ui.painter().text(pos2(x, row.center().y - 8.0), Align2::LEFT_CENTER, "chat", ds::body(weight::MEDIUM), p.foreground);
        // who is in it, a secondary line in a row of fixed height: one line, cut with …
        let g = one_line(ui.painter(), tr("Só você e o @chat"), ds::meta(), p.muted_fg, row.right() - 8.0 - x);
        ui.painter().galley(pos2(x, row.center().y + 9.0 - g.size().y / 2.0), g, p.muted_fg);
        self.hits.insert("welcome_dm_row".into(), row);
        if resp.clicked() && !here {
            self.open_room(DM_ID);
        }
        Rect::from_min_max(pos2(list.left(), cell.bottom() + 4.0), list.max)
    }

    /// The DM's bar: @chat's face and name, "Só você e o @chat", "Ir pro Inbox".
    pub(crate) fn welcome_dm_bar(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let mut inbox = false;
        egui::Panel::top("welcome_dm_top")
            .exact_size(52.0)
            .frame(egui::Frame::new().fill(p.background).inner_margin(egui::Margin { left: 13, right: 13, top: 0, bottom: 0 }))
            .show_separator_line(false)
            .show(ui, |ui| {
                let m = ui.max_rect();
                let bar = Rect::from_min_max(pos2(m.left() - 13.0, m.top()), pos2(m.right() + 13.0, m.bottom()));
                ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.border));
                crate::window_drag(ui, bar, "top_drag");
                // a DM is an Inbox's place: the bar starts as the others do (main.rs `bar_start`)
                let mut start = ui.new_child(egui::UiBuilder::new().id_salt("welcome_dm_start").max_rect(m).layout(egui::Layout::left_to_right(egui::Align::Center)));
                self.bar_start(&mut start, true, p);
                let face = Rect::from_min_size(pos2(start.min_rect().right() + 8.0, m.center().y - 12.0), Vec2::splat(24.0));
                chat_face(ui, face);
                let g = ui.painter().layout_no_wrap("chat".into(), ds::body(weight::MEDIUM), p.foreground);
                let gw = g.size().x;
                ui.painter().galley(pos2(face.right() + 8.0, m.center().y - g.size().y / 2.0), g, p.foreground);
                let b = Button::new(tr("Ir pro Inbox")).size(BtnSize::Sm).variant(Variant::Outline).leading(Icon::Inbox);
                let sx = face.right() + 8.0 + gw + 8.0;
                // secondary, in a bar of fixed height beside the button: one line, cut with …
                let sub = one_line(ui.painter(), tr("Só você e o @chat"), ds::meta(), p.muted_fg, m.right() - b.measure(ui).x - 12.0 - sx);
                ui.painter().galley(pos2(sx, m.center().y - sub.size().y / 2.0), sub, p.muted_fg);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let b = ui.add(b);
                    self.hits.insert("welcome_dm_inbox".into(), b.rect);
                    inbox = b.clicked();
                });
            });
        if inbox {
            self.home_route();
        }
    }

    /// Under the DM's composer: @chat does not read; what you write goes to your Inbox.
    pub(crate) fn welcome_dm_foot(&mut self, ui: &mut egui::Ui, p: &Palette) {
        // it says where your words go: wraps (centred), and the foot grows with it (never cut)
        let mut job = egui::text::LayoutJob::simple(
            tr("O @chat não lê mensagens: o que você escrever aqui vai pro seu Inbox, onde o seu agent responde.").into(),
            ds::meta(),
            p.muted_fg,
            (ui.available_width() - 32.0).max(40.0),
        );
        job.halign = egui::Align::Center;
        let g = ui.painter().layout_job(job);
        let h = (g.size().y + 6.0).max(22.0);
        egui::Panel::bottom("welcome_dm_foot").exact_size(h).frame(egui::Frame::new().fill(p.background)).show_separator_line(false).show(ui, |ui| {
            let m = ui.max_rect();
            ui.painter().galley(pos2(m.center().x, m.center().y - g.size().y / 2.0), g, p.muted_fg);
        });
    }
}

impl crate::onboarding::Onboarding {
    /// When the DM's lines were said: a fixed time today, so its day line is "Hoje" until tomorrow.
    pub fn dm_start(&self) -> chrono::DateTime<chrono::Utc> {
        chrono::Utc::now() - chrono::Duration::minutes(1)
    }
}

/// The rail is on screen from `Reveal::Rail`.
fn chat_rail(r: Reveal) -> bool {
    r >= Reveal::Rail
}

/// The conversation's header: @chat's face, its name and who is in it (the DM's, as it will be).
fn welcome_header(ui: &egui::Ui, head: Rect, p: &Palette) {
    if head.height() < 1.0 {
        return;
    }
    ui.painter().hline(head.x_range(), head.bottom() - 0.5, Stroke::new(1.0, p.border));
    let face = Rect::from_min_size(pos2(head.left() + 20.0, head.center().y - 12.0), Vec2::splat(24.0));
    chat_face(ui, face);
    let g = ui.painter().layout_no_wrap("chat".into(), ds::body(weight::MEDIUM), p.foreground);
    let gw = g.size().x;
    ui.painter().galley(pos2(face.right() + 8.0, head.center().y - g.size().y / 2.0), g, p.foreground);
    let sx = face.right() + 8.0 + gw + 8.0;
    let sub = one_line(ui.painter(), tr("Só você e o @chat"), ds::meta(), p.muted_fg, head.right() - 20.0 - sx);
    ui.painter().galley(pos2(sx, head.center().y - sub.size().y / 2.0), sub, p.muted_fg);
}

/// `text` on one line at most `width` wide, cut with … when longer: for names and secondary lines in a box of fixed
/// height (what must be read whole wraps instead, and its box grows).
pub(crate) fn one_line(painter: &egui::Painter, text: &str, font: egui::FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
    painter.layout_job(job)
}

/// A card in the body column: the room's card look, `w` wide; `inside` gets its inner width.
fn card(ui: &mut egui::Ui, w: f32, p: &Palette, inside: impl FnOnce(&mut egui::Ui, f32)) {
    egui::Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(radius::XL).inner_margin(egui::Margin::same(14)).show(ui, |ui| {
        let iw = w - 30.0;
        ui.set_width(iw);
        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
        inside(ui, iw);
    });
}

#[cfg(test)]
mod fit_tests {
    use super::{AI_TILE_MIN_H, ai_tile_height, one_line};
    use crate::ds::{self, weight};
    use egui::Color32;

    /// Runs `f` with a painter that has the app's fonts.
    fn with_painter(f: impl FnOnce(&egui::Painter)) {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut f = Some(f);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            if let Some(f) = f.take() {
                f(ui.painter());
            }
        });
        out.textures_delta.clear();
    }

    #[test]
    fn one_line_cuts_a_long_text_with_an_ellipsis() {
        with_painter(|p| {
            let g = one_line(p, "Claude Code or the Claude app, and much more than fits here", ds::meta(), Color32::WHITE, 80.0);
            assert_eq!(g.rows.len(), 1);
            // the galley keeps its source text; what it draws ends with the … glyph
            let last = g.rows[0].glyphs.last().map(|gl| gl.chr);
            assert_eq!(last, Some('…'));
            assert!(g.size().x <= 80.5, "{}", g.size().x);
            let short = one_line(p, "Claude", ds::meta(), Color32::WHITE, 200.0);
            assert_eq!(short.rows[0].glyphs.iter().map(|gl| gl.chr).collect::<String>(), "Claude");
        });
    }

    #[test]
    fn an_ai_tile_grows_to_fit_its_wrapped_line() {
        with_painter(|p| {
            let font = ds::font(12.0, weight::REGULAR);
            let title = one_line(p, "Claude", ds::font(14.0, weight::SEMIBOLD), Color32::WHITE, 120.0).size().y;
            // narrow: the English line wraps, whole, and the tile takes its rows
            let narrow = p.layout("Claude Code or the Claude app".into(), font.clone(), Color32::WHITE, 120.0);
            assert!(narrow.rows.len() >= 2 && !narrow.rows.iter().flat_map(|r| &r.glyphs).any(|gl| gl.chr == '…'));
            let h = ai_tile_height(title, narrow.size().y);
            assert!(h > AI_TILE_MIN_H && h >= title + narrow.size().y + 8.0, "{h}");
            // wide: one row, the tile keeps its 48
            let wide = p.layout("Claude Code or the Claude app".into(), font, Color32::WHITE, 400.0);
            assert_eq!(wide.rows.len(), 1);
            assert_eq!(ai_tile_height(title, wide.size().y), AI_TILE_MIN_H);
        });
    }
}
