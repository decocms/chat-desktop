//! The web's composer (web/features/composer: ComposerForm, ChatField, EmojiPicker, drafts.ts): one muted row with
//! `+` (attach a file, mention someone), the field, emoji, mic and send. Files come from the `+` menu (the native
//! open panel), a drop on the window or ⌘V of an image; each uploads at once as the person and shows as a chip
//! (128 px card: preview or file icon, name, "Enviando…"/"Pronto", ×) until the message goes with their ids.
//! `@par` suggests people of the room and @room, `:sho` emoji (same list, keys and close rules as the web).
//! Drafts are kept per room and thread, across launches (the web keeps them in IndexedDB).

use crate::ds::menu::{Item, Menu};
use crate::ds::radius;
use crate::ds::tooltip::Side;
use crate::emoji;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::jobs::{self, Job};
use crate::mdkeys;
use crate::theme::Palette;
use crate::{App, View};
use crate::applinks::{self, Mark};
use crate::ds::tooltip::DsTooltip;
use egui::{Align2, Color32, FontId, Frame, Key, Margin, RichText, Sense, Stroke, TextureHandle, Vec2, pos2, vec2};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;

/// eframe storage: the drafts (text and reply) of every room and thread, as the web's localStorage `vb:draft:*`.
const DRAFTS_KEY: &str = "composer_drafts";
/// Each account's Recentes in the emoji pickers (`emoji::recents`), as the web's `vb.emoji.recent.<account>`.
const RECENT_EMOJI_KEY: &str = "emoji_recent";
/// The text-only drafts of an earlier version.
const OLD_DRAFTS_KEY: &str = "drafts";
/// draftStore.ts MAX_STORED: at most this many drafts are kept, the oldest go first.
pub const MAX_DRAFTS: usize = 64;

/// One room's or thread's draft (draftStore.ts StoredDraft): its text and the message it replies to. Files stay in
/// memory (`parked`), as the web's.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub text: String,
    #[serde(default)]
    pub reply: Option<i64>,
    /// When it was last written (ms): the oldest go first past MAX_DRAFTS.
    #[serde(default)]
    pub at: i64,
}

impl Draft {
    fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.reply.is_none()
    }
}
const FILE_LIMIT: usize = 10; // MESSAGE_FILE_LIMIT
const MAX_BYTES: usize = 10 * 1024 * 1024;
const MAX_AUDIO_BYTES: usize = 50 * 1024 * 1024;

pub enum Up {
    Uploading,
    /// The server's file metadata (`id`, `name`, `type`, `size`…).
    Ready(Value),
    Failed(String),
}

pub struct Attachment {
    pub id: u64,
    pub name: String,
    pub state: Up,
    thumb: Option<TextureHandle>,
    /// What "Tentar novamente" uploads again (room, type, bytes), until the room has the file.
    source: Option<(String, &'static str, bytes::Bytes)>,
}

/// A suggestion under `@par` or `:sho`: what replaces the typed text from `start` to the caret.
#[derive(Default)]
pub struct Pick {
    pub insert: String,
    pub label: String,
    pub detail: String,
    pub emoji: Option<&'static str>,
    pub email: String,
    /// `#sal`: the room this pick links to (its mark), and for a thread the room's title shown before it.
    pub room: Option<String>,
    pub parent: Option<String>,
    /// The room's icon version (None: its marble).
    pub icon: Option<u64>,
    /// An agent: its kind (the tile), and its @name in the room (`@cla` finds `@thales-claude` by it).
    pub agent: Option<String>,
    pub name: Option<String>,
}

/// A thread `#sal` can name: its room (id, title) and its own (id, title).
pub struct PlaceThread {
    pub room: String,
    pub room_title: String,
    pub id: String,
    pub title: String,
}

/// A room or a group conversation `#sal` can name.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceRoom {
    pub id: String,
    pub title: String,
    pub icon: Option<u64>,
}

/// The rooms `#` lists, in the web's order (room-scope/model.ts `mentionRooms`): your rooms and group conversations
/// with a title, never a DM, the ones you opened last first (one you never opened by its last news).
fn mention_rooms(rooms: &[crate::api::RoomRef], groups: &[crate::groups::Group]) -> Vec<PlaceRoom> {
    let mut all: Vec<&crate::api::RoomRef> = rooms.iter().chain(groups.iter().map(|g| &g.room)).filter(|r| !r.title.trim().is_empty()).collect();
    all.sort_by_key(|r| std::cmp::Reverse(r.opened_at.or_else(|| r.last_activity.parse().ok()).unwrap_or(0)));
    all.into_iter().map(|r| PlaceRoom { id: r.room_id.clone(), title: r.title.clone(), icon: r.icon }).collect()
}

/// What `#sal` can name: your rooms, then threads that aren't done from all of them: the open room's and the other
/// rooms the app has read (at once), then what the server's search finds in the rest (`search`, 2 letters or more).
pub struct Places<'a> {
    pub rooms: &'a [PlaceRoom],
    pub threads: &'a [PlaceThread],
    pub search: &'a dyn Fn(&str) -> Vec<crate::applinks::FoundThread>,
    pub origin: &'a str,
}

/// The new poll's form (the web's PollCreateDialog): a question, 2 to 10 options, several answers or one.
pub struct PollForm {
    pub question: String,
    pub options: Vec<String>,
    pub multi: bool,
    pub error: Option<String>,
}

const POLL_MAX_OPTIONS: usize = 10;
const POLL_MIN_OPTIONS: usize = 2;
const POLL_QUESTION_LIMIT: usize = 300;
const POLL_OPTION_LIMIT: usize = 200;

/// A passage an app quoted (the content-os reader): a chip above the field, its text before the typed text when the
/// message is sent (web composer/drafts.ts quotes, model.ts composedText).
#[derive(Clone, Debug, PartialEq)]
pub struct Quote {
    pub label: String,
    pub text: String,
}

/// The web's MAX_COMPOSER_QUOTES.
const QUOTE_LIMIT: usize = 8;

#[derive(Default)]
pub struct Composer {
    pub files: Vec<Attachment>,
    pub quotes: Vec<Quote>,
    parked_quotes: HashMap<String, Vec<Quote>>,
    /// Drawn floating over an expanded pane's foot (web RoomLayoutFrame `focus`): a card with a border and a shadow.
    pub floating: bool,
    /// The formatting bar: the selection it stands over (screen rect), kept while the pointer is on the bar (a press
    /// there takes the field's focus before the click lands).
    format_at: Option<egui::Rect>,
    format_hover: bool,
    /// Drafts of the other rooms/threads (the open one is App::draft + the reply), and their files.
    drafts: HashMap<String, Draft>,
    parked: HashMap<String, Vec<Attachment>>,
    key: String,
    next: u64,
    /// Caret (char index) after the last frame, for inserting picks.
    pub caret: usize,
    pub menu: bool,
    /// The emoji picker's search, while it is open.
    pub picker: Option<String>,
    /// The @ / # suggestions showed last frame (their Esc closes them, not an expanded file).
    pub picks_open: bool,
    pick_at: usize,
    /// Esc closed the suggestions; they open again as soon as the text changes.
    closed_for: Option<String>,
    pub error: Option<String>,
    /// "Criar votação" open.
    pub poll: Option<PollForm>,
    /// The draft and the field's view of it after the last frame: a change from outside the field (a pick, a link's
    /// answer turning it into its chip) puts the caret back where it was in the draft.
    last_draft: String,
    last_view: String,
    /// "Revisar rascunho" open on this orphan draft's key, and the line under its text ("Copiado").
    pub review: Option<(String, String)>,
    /// A long text sent as a file (`long_text_file`): its composer's key and card, sent once that upload is ready.
    pub send_when_ready: Option<(String, u64)>,
}

/// The type a file goes up with, from its extension (the web's normalizeFile + uploadType, shared/composition.ts):
/// any file goes. What the app shows inline keeps its type; a work format (office, OpenDocument, iWork, zip, RTF, SVG,
/// HEIC) its own type, which the room serves only as a download; other text is text/plain; the rest is
/// application/octet-stream (a download too).
pub fn mime_for(name: &str) -> &'static str {
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "pdf" => "application/pdf",
        "html" | "htm" => "text/html",
        "md" => "text/markdown",
        "txt" => "text/plain",
        "csv" => "text/csv",
        "m4a" => "audio/x-m4a",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "aac" => "audio/aac",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "webm" => "audio/webm",
        "flac" => "audio/flac",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "doc" => "application/msword",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "xls" => "application/vnd.ms-excel",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "ppt" => "application/vnd.ms-powerpoint",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "rtf" => "application/rtf",
        "zip" => "application/zip",
        "key" => "application/vnd.apple.keynote",
        "numbers" => "application/vnd.apple.numbers",
        "pages" => "application/vnd.apple.pages",
        "svg" => "image/svg+xml",
        "heic" => "image/heic",
        "heif" => "image/heif",
        "har" | "json" | "jsonl" | "ndjson" | "log" | "yaml" | "yml" | "xml" | "toml" | "ini" | "cfg" | "conf" | "tsv" | "sql" | "diff" | "patch" | "markdown" => "text/plain",
        _ => "application/octet-stream",
    }
}

/// model.ts fileIssue: "size" (over 10 MB, 50 MB for audio) or "empty". Any type goes.
pub fn file_issue(name: &str, len: usize) -> Option<&'static str> {
    let max = if mime_for(name).starts_with("audio/") { MAX_AUDIO_BYTES } else { MAX_BYTES };
    if len > max {
        Some("size")
    } else if len == 0 {
        Some("empty")
    } else {
        None
    }
}

/// A text over the message limit (outbox::TEXT_LIMIT) goes as a Markdown file, as Discord's message.txt (Cecilia's ask,
/// Rafael's ok): its name ("mensagem.md" / "message.md") and bytes, or None when the text fits in a message.
pub fn long_text_file(text: &str) -> Option<(String, Vec<u8>)> {
    (text.chars().count() > crate::outbox::TEXT_LIMIT).then(|| (tr("mensagem.md").to_string(), text.as_bytes().to_vec()))
}

/// Whether what the composer would send is over the message limit (the hint under the box).
fn composer_long(comp: &Composer, draft: &str) -> bool {
    comp.composed(draft).chars().count() > crate::outbox::TEXT_LIMIT
}

/// Lower case, NFD, the combining marks U+0300-U+036F removed; spaces and punctuation kept: the words of a name stay
/// apart (the web's `loose`). A letter NFD does not decompose (`ø`, `ł`, `ß`) stays as it is.
fn loose(s: &str) -> String {
    let lower = s.to_lowercase();
    icu_normalizer::DecomposingNormalizerBorrowed::new_nfd()
        .normalize(&lower)
        .chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .collect()
}

/// Lower case, accents off, only [a-z0-9._-] (the web's `fold`).
pub fn fold(s: &str) -> String {
    loose(s).chars().filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c)).collect()
}

/// Without `.`, `_` and `-`: `@anaclaude` finds `@ana-claude`.
fn compact(s: &str) -> String {
    s.chars().filter(|c| !"._-".contains(*c)).collect()
}

/// `query` at the start of a word of `text`: at its start or after a character that is not [a-z0-9] (ASCII only, as
/// the web: `ren` starts a word in "Søren").
fn word_start(text: &str, query: &str) -> bool {
    let (t, q): (Vec<char>, Vec<char>) = (loose(text).chars().collect(), query.chars().collect());
    !q.is_empty()
        && t.len() >= q.len()
        && (0..=t.len() - q.len()).any(|i| t[i..i + q.len()] == q[..] && (i == 0 || !(t[i - 1].is_ascii_lowercase() || t[i - 1].is_ascii_digit())))
}

/// A substring match needs at least this many typed characters, not counting `.`, `_` and `-`; one character matches
/// only at a start (`@a-` is one character).
pub const MENTION_SUBSTRING_MIN: usize = 2;

/// How well a typed @partial names a row of the `@` list (lower is better), or None if it does not. The web's
/// `mentionRank` (decocms/chat `web/features/composer/model.ts`), the one rule of every client:
/// 0 the exact @handle; 1 the start of the @handle; 2 the start of a word of the name; 3 the start of the email before
/// the @, or of a word of it or of the @handle (`claude` in `jdoe-claude`); 4 anywhere in the @handle, the name or the
/// email before the @, only from MENTION_SUBSTRING_MIN typed characters. Case and accents never count, and `.`, `_`
/// and `-` in a handle are optional. `names` are the row's label and an agent's own name; the email's domain never
/// counts. Nothing typed ranks every row 0; typed text that folds to nothing (`@李`) matches no row.
pub fn mention_rank(typed: &str, handle: &str, names: &[&str], email: &str) -> Option<u8> {
    let query = fold(typed);
    if query.is_empty() {
        return typed.trim().is_empty().then_some(0);
    }
    let handle = fold(handle);
    let tight = match compact(&query) {
        t if t.is_empty() => query.clone(),
        t => t,
    };
    let local = email.split('@').next().unwrap_or("").to_lowercase();
    let names: Vec<&str> = names.iter().copied().filter(|n| !n.is_empty()).collect();
    if handle == query || compact(&handle) == tight {
        return Some(0);
    }
    if handle.starts_with(&query) || compact(&handle).starts_with(&tight) {
        return Some(1);
    }
    if names.iter().any(|n| word_start(n, &query)) {
        return Some(2);
    }
    if [handle.as_str(), local.as_str()].iter().any(|t| word_start(t, &query)) {
        return Some(3);
    }
    let anywhere = compact(&query).chars().count() >= MENTION_SUBSTRING_MIN
        && (compact(&handle).contains(&tight) || fold(&local).contains(&query) || names.iter().any(|n| fold(n).contains(&query)));
    anywhere.then_some(4)
}

/// An agent the `@` list offers (web composer/types.ts ComposerAgent, from TaskWorkspace's composerAgents).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MentionAgent {
    /// Its @name in this room (claude, claude-2).
    pub name: String,
    /// Its person.
    pub email: String,
    /// One of your sandboxes (callable's `source: "sandbox"`).
    pub sandbox: bool,
    /// claude, codex…: the tile the list shows.
    pub kind: String,
    /// Its `a_` id: a pick inserts the link to it. A sandbox has none.
    pub agent_id: Option<String>,
}

/// The webhook bot's kind (shared/webhookBot.ts WEBHOOK_KIND): never offered nor tinted as a callable agent.
const WEBHOOK_KIND: &str = "webhook";

/// The room's agents the `@` list offers, from `GET /api/books/<id>/agents` (TaskWorkspace composerAgents): every
/// `callable` row that is on (yours and the running sandboxes), then the roster's agents of other people that have an
/// id (a webhook's bot is no one to call).
pub fn mention_agents(data: &Value, me: &str) -> Vec<MentionAgent> {
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    let mut out: Vec<MentionAgent> = data["callable"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["on"].as_bool() == Some(true))
        .map(|r| {
            let sandbox = r["source"] == "sandbox";
            MentionAgent { name: s(&r["name"]), email: s(&r["email"]), sandbox, kind: s(&r["kind"]), agent_id: (r["source"] == "agent").then(|| s(&r["id"])).filter(|id| !id.is_empty()) }
        })
        .collect();
    out.extend(data["roster"].as_array().into_iter().flatten().filter(|r| r["email"] != me && r["agent_id"].as_str().is_some_and(|id| !id.is_empty()) && r["kind"] != WEBHOOK_KIND).map(|r| MentionAgent {
        name: s(&r["name"]),
        email: s(&r["email"]),
        sandbox: false,
        kind: s(&r["kind"]),
        agent_id: Some(s(&r["agent_id"])),
    }));
    out
}

/// The @handle a person is written as in their agent's full form (shared/refs/format.ts ownerHandle): their
/// users.handle, else their email's local part, folded.
pub fn owner_handle(email: &str, handles: &HashMap<String, String>) -> String {
    fold(handles.get(email).filter(|h| !h.is_empty()).map_or_else(|| email.split('@').next().unwrap_or(""), |h| h.as_str()))
}

/// An agent's full form, `<handle>-<agent>` (agentTagOf): how everyone names it, its own human too. A channel bot has no
/// person: its own @name (the web's agentsByIdOf and agentShownTag), never `bot-<id>-<name>`.
pub fn agent_tag(name: &str, email: &str, handles: &HashMap<String, String>) -> String {
    if crate::mention::channel_bot(email) {
        return fold(name);
    }
    fold(&format!("{}-{name}", owner_handle(email, handles)))
}

/// The full forms a typed `@tag` names a live agent of the room by (chat/model.ts rosterAgents → agentsByFull): the
/// roster's agents, not removed, not a webhook's bot.
pub fn agent_full_forms(data: &Value, handles: &HashMap<String, String>) -> Vec<String> {
    data["roster"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["removed"] != true && r["kind"] != WEBHOOK_KIND && r["agent_id"].as_str().is_some_and(|id| !id.is_empty()))
        .filter_map(|r| {
            let name = r["name"].as_str().filter(|n| !n.trim().is_empty())?;
            Some(agent_tag(name, r["email"].as_str().unwrap_or(""), handles))
        })
        .collect()
}

/// A mention link (shared/inline/mention.ts link): `[@label](<app>/a/<id>)` for an agent, `(<app>/u/<uid>)` for a
/// person, the label's `\`, `[` and `]` escaped.
pub fn mention_link(agent: bool, id: &str, label: &str) -> String {
    let label = if label.starts_with('@') { label.to_string() } else { format!("@{label}") };
    let escaped: String = label.chars().flat_map(|c| if matches!(c, '\\' | '[' | ']') { vec!['\\', c] } else { vec![c] }).collect();
    format!("[{escaped}]({}/{}/{})", crate::mention::APP_ORIGIN, if agent { "a" } else { "u" }, crate::person::url_encode(id))
}

/// A member as read_room gives it, "email @handle" (live) or "Name <email> @handle" (over /mcp): (email, handle or "").
pub fn member_parts(m: &str) -> (&str, &str) {
    let (who, handle) = m.rsplit_once(" @").filter(|(_, h)| !h.contains(char::is_whitespace)).unwrap_or((m, ""));
    let email = match (who.find('<'), who.rfind('>')) {
        (Some(a), Some(b)) if a < b => &who[a + 1..b],
        _ => who.trim(),
    };
    (email, handle.trim())
}

/// Who the `@` list can name in the open room: read_room's members ("email @handle"), their names, you, the room's
/// agents, its `handles` (email → users.handle) and `uids` (email → users.uid, what a person's link carries).
#[derive(Clone, Copy)]
pub struct Mentionable<'a> {
    pub members: &'a [String],
    pub names: &'a HashMap<String, String>,
    pub me: &'a str,
    pub agents: &'a [MentionAgent],
    pub handles: &'a HashMap<String, String>,
    pub uids: &'a HashMap<String, String>,
}

/// `@par` before the caret (the web's mentionPicks): after a space or the start. People of the room but you (by
/// name, their @handle), then every agent by its full form `@<handle>-<agent>` (yours: "seu agent nesta sala";
/// another person's: "Ana · claude"), then @room; found and ranked by mention_rank. Returns where the `@`
/// sits (char index) and up to 8 picks; each inserts what the web's mentionInsert does: the link to an agent with an
/// id or a person with a uid, else `@handle`.
pub fn mention_picks(text: &str, caret: usize, who: &Mentionable) -> Option<(usize, Vec<Pick>)> {
    let before: Vec<char> = text.chars().take(caret).collect();
    let mut i = before.len();
    while i > 0 && (before[i - 1].is_alphanumeric() || "._-".contains(before[i - 1])) {
        i -= 1;
    }
    if i == 0 || before[i - 1] != '@' || (i >= 2 && !before[i - 2].is_whitespace()) {
        return None;
    }
    // What was typed: mention_rank folds it (text that folds to nothing matches no row).
    let query: String = before[i..].iter().collect();
    let local = |email: &str| email.split('@').next().unwrap_or("").to_string();
    let name_of = |email: &str| who.names.get(email).cloned().unwrap_or_else(|| local(email));
    let mut people: Vec<Pick> = who
        .members
        .iter()
        .filter_map(|m| {
            let (email, handle) = member_parts(m);
            (email != who.me).then(|| {
                let handle = if handle.is_empty() { fold(&local(email)) } else { handle.to_string() };
                let name = name_of(email);
                let label = if fold(&name) == handle { email.to_string() } else { name };
                let insert = match who.uids.get(email) {
                    Some(uid) => mention_link(false, uid, &handle),
                    None => format!("@{handle}"),
                };
                Pick { insert: format!("{insert} "), label, detail: format!("@{handle}"), email: email.to_string(), ..Default::default() }
            })
        })
        .collect();
    let mut seen: Vec<String> = vec![];
    for a in who.agents {
        let mine = a.email == who.me;
        if a.name.trim().is_empty() || (!mine && a.agent_id.is_none()) {
            continue;
        }
        let handle = agent_tag(&a.name, &a.email, who.handles);
        if seen.contains(&handle) {
            continue;
        }
        seen.push(handle.clone());
        let label = if mine {
            tr(if a.sandbox { "seu agent no sandbox" } else { "seu agent nesta sala" }).to_string()
        } else {
            format!("{} · {}", name_of(&a.email), a.name)
        };
        let insert = match &a.agent_id {
            Some(id) => mention_link(true, id, &handle),
            None => format!("@{handle}"),
        };
        people.push(Pick {
            insert: format!("{insert} "),
            label,
            detail: format!("@{handle}"),
            email: a.email.clone(),
            agent: Some(a.kind.clone()),
            name: Some(a.name.clone()),
            ..Default::default()
        });
    }
    people.push(Pick { insert: "@room ".into(), label: tr("todos na sala").into(), detail: "@room".into(), ..Default::default() });
    // Best match first (mention_rank); a tie keeps the order above. Another person's agent never ranks better than the
    // worst of your agents that match, so yours stay first (the web's mentionPicks).
    let mut hits: Vec<(u8, Pick)> = people
        .into_iter()
        .filter_map(|p| {
            // @room is also found by the words the server reads for it (@sala, @todos), in any UI language.
            let room = if p.detail == "@room" { "todos na sala" } else { "" };
            // A person whose name is their handle is labeled by email: its domain must not match.
            let label = if p.label == p.email { "" } else { p.label.as_str() };
            let names = [label, p.name.as_deref().unwrap_or(""), room];
            mention_rank(&query, &p.detail[1..], &names, &p.email).map(|rank| (rank, p))
        })
        .collect();
    let floor = hits.iter().filter(|(_, p)| p.agent.is_some() && p.email == who.me).map(|(r, _)| *r).max().unwrap_or(0);
    for (rank, p) in hits.iter_mut() {
        if p.agent.is_some() && p.email != who.me {
            *rank = (*rank).max(floor);
        }
    }
    hits.sort_by_key(|(rank, _)| *rank);
    Some((i - 1, hits.into_iter().map(|(_, p)| p).take(8).collect()))
}

/// `#sal` before the caret (the web's roomPicks): after a space, `(` or the start. Your rooms whose title has it (up
/// to 8), then open threads of all your rooms (up to 20 in all): the ones the app has, then the server's search; each
/// inserts its link. Returns where the `#` sits.
pub fn room_picks(text: &str, caret: usize, places: &Places) -> Option<(usize, Vec<Pick>)> {
    let before: Vec<char> = text.chars().take(caret).collect();
    let mut i = before.len();
    while i > 0 && (before[i - 1].is_alphanumeric() || "._-".contains(before[i - 1])) {
        i -= 1;
    }
    if i == 0 || before[i - 1] != '#' || (i >= 2 && !(before[i - 2].is_whitespace() || before[i - 2] == '(')) {
        return None;
    }
    let query = fold(&before[i..].iter().collect::<String>());
    let matches = |title: &str| query.is_empty() || fold(title).contains(&query);
    let mut items: Vec<Pick> = places
        .rooms
        .iter()
        .filter(|r| matches(&r.title))
        .take(8)
        .map(|r| Pick { insert: format!("{}/b/{} ", places.origin, r.id), label: r.title.clone(), room: Some(r.id.clone()), icon: r.icon, ..Default::default() })
        .collect();
    let found: Vec<PlaceThread> = (places.search)(&query)
        .into_iter()
        .filter(|f| !f.done)
        .map(|f| PlaceThread { room: f.room_id, room_title: f.room, id: f.id, title: f.title })
        .collect();
    let mut seen = std::collections::HashSet::new();
    for t in places.threads.iter().chain(found.iter()) {
        if items.len() >= 20 {
            break;
        }
        if t.title.trim().is_empty() || !matches(&t.title) || !seen.insert((t.room.as_str(), t.id.as_str())) {
            continue;
        }
        let link = format!("{}/b/{}?t={} ", places.origin, t.room, crate::person::url_encode(&t.id));
        items.push(Pick { insert: link, label: t.title.clone(), room: Some(t.room.clone()), parent: Some(t.room_title.clone()), ..Default::default() });
    }
    (!items.is_empty()).then(|| (i - 1, items))
}

/// The handles the field draws as mentions (the web's knownMention + the composer's agentsByFull): the room's
/// people, @chat/@ai, @room/@sala/@todos, and the room's agents by their full form (`agents`, agent_full_forms: a
/// bare `@claude` names no agent).
pub fn known_handles(members: &[String], agents: &[String]) -> Vec<String> {
    let mut known: Vec<String> = members
        .iter()
        .map(|m| match member_parts(m) {
            (_, h) if !h.is_empty() => h.to_lowercase(),
            (email, _) => fold(email.split('@').next().unwrap_or("")),
        })
        .collect();
    known.extend([crate::api::CHAT_NAME, "ai", "room", "sala", "todos"].map(String::from));
    known.extend(agents.iter().cloned());
    known
}

/// The `@handle` spans (char ranges, the `@` included) of `text` that name someone known: after a space or the start.
pub fn mention_spans(text: &str, known: &[String]) -> Vec<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '@' && (i == 0 || chars[i - 1].is_whitespace()) {
            let mut j = i + 1;
            while j < chars.len() && (chars[j].is_alphanumeric() || "._-".contains(chars[j])) {
                j += 1;
            }
            // a trailing dot ends the sentence, not the handle
            let mut end = j;
            while end > i + 1 && chars[end - 1] == '.' {
                end -= 1;
            }
            let h: String = chars[i + 1..end].iter().collect::<String>().to_lowercase();
            if !h.is_empty() && known.contains(&h) {
                out.push((i, end));
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    out
}

/// Replaces chars [from, to) of `s` with `with`; returns the char index right after it.
pub fn splice(s: &mut String, from: usize, to: usize, with: &str) -> usize {
    let at = |i: usize| s.char_indices().nth(i).map_or(s.len(), |(b, _)| b);
    let (a, b) = (at(from), at(to));
    s.replace_range(a..b, with);
    from + with.chars().count()
}

impl Composer {
    pub fn load(storage: Option<&dyn eframe::Storage>) -> Self {
        let Some(s) = storage.filter(|_| crate::cache_on()) else { return Self::default() };
        emoji::set_recents(eframe::get_value(s, RECENT_EMOJI_KEY).unwrap_or_default());
        let drafts = eframe::get_value::<HashMap<String, Draft>>(s, DRAFTS_KEY).unwrap_or_else(|| {
            let old: HashMap<String, String> = eframe::get_value(s, OLD_DRAFTS_KEY).unwrap_or_default();
            old.into_iter().map(|(k, text)| (k, Draft { text, ..Default::default() })).collect()
        });
        Self { drafts, ..Default::default() }
    }

    pub fn save(&mut self, storage: &mut dyn eframe::Storage, open: &str, reply: Option<i64>) {
        if crate::cache_on() {
            let mut all = self.drafts.clone();
            all.insert(self.key.clone(), Draft { text: open.to_string(), reply, at: now_ms() });
            eframe::set_value(storage, DRAFTS_KEY, &kept(all));
            eframe::set_value(storage, RECENT_EMOJI_KEY, &emoji::recents());
        }
    }

    /// This room's drafts whose thread is gone (drafts.ts `orphans`): not main, not one of `threads`, not empty.
    /// Sorted by thread id.
    pub fn orphans(&self, room: &str, threads: &[&str]) -> Vec<(String, Draft)> {
        // the text drafts and the parked files: a draft of files only is one too
        let keys: BTreeSet<&String> = self.drafts.keys().chain(self.parked.keys()).collect();
        let out: Vec<(String, Draft)> = keys
            .into_iter()
            .filter_map(|k| {
                let (r, t) = k.rsplit_once(':')?;
                (r == room && t != "main" && !threads.contains(&t) && !self.draft_empty(k)).then(|| (t.to_string(), self.drafts.get(k).cloned().unwrap_or_default()))
            })
            .collect();
        out
    }

    /// What "Revisar rascunho" shows of an orphan draft (OrphanDrafts.svelte reviewText).
    pub fn review_text(&self, room: &str, thread: &str) -> String {
        let key = format!("{room}:{thread}");
        let d = self.drafts.get(&key).cloned().unwrap_or_default();
        let mut parts = vec![format!("Thread: {thread}"), d.text.clone()];
        if let Some(r) = d.reply {
            parts.push(format!("Reply: {r}"));
        }
        for f in self.parked.get(&key).into_iter().flatten() {
            let (ty, size, phase) = match &f.state {
                Up::Ready(m) => (m["type"].as_str().unwrap_or("").to_string(), m["size"].as_u64().unwrap_or(0), "ready"),
                Up::Uploading => (mime_for(&f.name).to_string(), 0, "uploading"),
                Up::Failed(_) => (mime_for(&f.name).to_string(), 0, "error"),
            };
            parts.push(format!("{} ({ty}, {size} bytes; {phase})", f.name));
        }
        parts.retain(|p| !p.is_empty());
        parts.join("\n\n")
    }

    /// Another thread's unsent draft text (web composer/drafts.ts `unsent`): the Inbox's row shows it. Not the open
    /// one's (its composer is in view).
    pub fn unsent(&self, room: &str, thread: &str) -> Option<&str> {
        let key = format!("{room}:{thread}");
        if key == self.key {
            return None;
        }
        self.drafts.get(&key).map(|d| d.text.trim()).filter(|t| !t.is_empty())
    }

    /// The open room/thread's key ("room:thread").
    pub fn open_key(&self) -> &str {
        &self.key
    }

    /// Whether another thread's kept draft holds nothing (text, reply or files).
    pub fn draft_empty(&self, key: &str) -> bool {
        self.drafts.get(key).is_none_or(Draft::is_empty) && self.parked.get(key).is_none_or(Vec::is_empty)
    }

    /// A refused send back as another thread's draft (it shows when that thread opens).
    pub fn keep_draft(&mut self, key: &str, text: String, reply: Option<i64>, files: &[Value]) {
        self.drafts.insert(key.into(), Draft { text, reply, at: now_ms() });
        let open = std::mem::replace(&mut self.files, self.parked.remove(key).unwrap_or_default());
        self.restore(files);
        let back = std::mem::replace(&mut self.files, open);
        self.parked.insert(key.into(), back);
    }

    /// A stored draft (scripted runs: `DECO_COMPOSER_DEMO=orphan`).
    pub fn seed(&mut self, key: &str, text: &str) {
        self.drafts.insert(key.into(), Draft { text: text.into(), reply: None, at: now_ms() });
    }

    /// "Descartar rascunho": the orphan draft and its files go.
    pub fn discard(&mut self, room: &str, thread: &str) {
        let key = format!("{room}:{thread}");
        self.drafts.remove(&key);
        self.parked.remove(&key);
    }

    /// The uploaded files' metadata, or None while one is still uploading.
    pub fn ready_files(&self) -> Option<Vec<Value>> {
        let mut metas = vec![];
        for f in &self.files {
            match &f.state {
                Up::Uploading => return None,
                Up::Ready(meta) => metas.push(meta.clone()),
                Up::Failed(_) => {}
            }
        }
        Some(metas)
    }

    /// A send the room refused comes back to the box: its files as ready cards again (the web's putBack).
    pub fn restore(&mut self, metas: &[Value]) {
        for meta in metas {
            self.next += 1;
            let name = meta["name"].as_str().unwrap_or("arquivo").to_string();
            self.files.push(Attachment { id: self.next, name, state: Up::Ready(meta.clone()), thumb: None, source: None });
        }
    }

    /// Another room or thread opened: park this one's draft (text, reply) and files, bring back that one's.
    pub fn switch(&mut self, key: &str, draft: &mut String, reply: &mut Option<i64>) {
        if self.key == key {
            return;
        }
        let old = std::mem::replace(&mut self.key, key.to_string());
        let parked = Draft { text: std::mem::take(draft), reply: reply.take(), at: now_ms() };
        if !parked.is_empty() {
            self.drafts.insert(old.clone(), parked);
        } else {
            self.drafts.remove(&old);
        }
        self.drafts = kept(std::mem::take(&mut self.drafts));
        self.parked_quotes.insert(old.clone(), std::mem::take(&mut self.quotes));
        self.quotes = self.parked_quotes.remove(key).unwrap_or_default();
        self.parked.insert(old, std::mem::take(&mut self.files));
        let back = self.drafts.remove(key).unwrap_or_default();
        (*draft, *reply) = (back.text, back.reply);
        self.error = None;
        self.files = self.parked.remove(key).unwrap_or_default();
        self.picker = None;
        self.menu = false;
    }

    /// A passage an app quoted: one more chip, unless it is there already or there are 8 (web drafts.ts quote).
    pub fn quote(&mut self, q: Quote) {
        if self.quotes.len() < QUOTE_LIMIT && !self.quotes.iter().any(|x| x.text == q.text) {
            self.quotes.push(q);
        }
    }

    /// The message: each quoted passage, then what was typed, a blank line between them (web model.ts composedText).
    pub fn composed(&self, typed: &str) -> String {
        self.quotes.iter().map(|q| q.text.trim()).chain([typed.trim()]).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n")
    }

    /// A file to attach: checked like the web (type, size), then uploaded as the person.
    pub fn add(&mut self, jobs: &jobs::Jobs, ctx: &egui::Context, room: &str, name: String, bytes: Vec<u8>) {
        // drafts.ts addFiles: the count first, then the file's own issue (model.ts fileIssue), each in the web's words
        if self.files.len() >= FILE_LIMIT {
            self.error = Some(crate::outbox::error_text("attachments-limit"));
            return;
        }
        if let Some(issue) = file_issue(&name, bytes.len()) {
            self.error = Some(crate::outbox::error_text(&format!("file-{issue}: {name}")));
            return;
        }
        let mime = mime_for(&name);
        self.error = None;
        self.next += 1;
        let id = self.next;
        let thumb = mime
            .starts_with("image/")
            .then(|| emoji::decode(&bytes))
            .flatten()
            .map(|img| ctx.load_texture(format!("attach-{id}"), img, egui::TextureOptions::LINEAR));
        let bytes = bytes::Bytes::from(bytes);
        self.files.push(Attachment { id, name: name.clone(), state: Up::Uploading, thumb, source: Some((room.to_string(), mime, bytes.clone())) });
        upload(jobs, id, room, name, mime, bytes);
    }

    /// A long text as a file card (`long_text_file`), uploaded like any attachment; the send waits for it
    /// (`auto_send`). False, with the reason under the box, when it cannot be attached (10 files already, too big).
    pub fn attach_text(&mut self, jobs: &jobs::Jobs, room: &str, name: String, bytes: Vec<u8>) -> bool {
        if self.files.len() >= FILE_LIMIT {
            self.error = Some(crate::outbox::error_text("attachments-limit"));
            return false;
        }
        if let Some(issue) = file_issue(&name, bytes.len()) {
            self.error = Some(crate::outbox::error_text(&format!("file-{issue}: {name}")));
            return false;
        }
        let mime = mime_for(&name);
        let bytes = bytes::Bytes::from(bytes); // shared with the card's copy for "Tentar novamente", not copied
        let id = self.push_uploading(room, name.clone(), mime, bytes.clone());
        upload(jobs, id, room, name, mime, bytes);
        true
    }

    /// The card of a file on its way up (no thumbnail): its id, with the send waiting for it.
    fn push_uploading(&mut self, room: &str, name: String, mime: &'static str, bytes: bytes::Bytes) -> u64 {
        self.error = None;
        self.next += 1;
        let id = self.next;
        self.files.push(Attachment { id, name, state: Up::Uploading, thumb: None, source: Some((room.to_string(), mime, bytes)) });
        self.send_when_ready = Some((self.key.clone(), id));
        id
    }

    /// After an upload's answer: true when the long text's file is ready and nothing else is still uploading in the
    /// same composer, so the message goes now (its text empty, the file attached). A failed upload, or another thread
    /// opened meanwhile, drops the wait: the card stays ("Tentar novamente") and the person sends it by hand.
    pub fn auto_send(&mut self) -> bool {
        let Some((key, id)) = self.send_when_ready.clone() else { return false };
        let state = self.files.iter().find(|f| f.id == id).map(|f| &f.state);
        match state {
            Some(Up::Ready(_)) if key == self.key => {}
            Some(Up::Uploading) if key == self.key => return false,
            _ => {
                self.send_when_ready = None;
                return false;
            }
        }
        if self.ready_files().is_none() {
            return false; // another file of this message is still going up
        }
        self.send_when_ready = None;
        true
    }

    /// A card whose upload failed (scripted runs: `DECO_COMPOSER_DEMO=attach-failed`).
    pub fn seed_failed(&mut self, room: &str, name: &str, error: &str) {
        self.next += 1;
        let source = Some((room.to_string(), mime_for(name), bytes::Bytes::from_static(b"oi")));
        let file = Attachment { id: self.next, name: name.into(), state: Up::Failed(error.into()), thumb: None, source };
        if self.key.is_empty() {
            // seeded before the composer was first drawn: its first `switch` takes the room's parked files
            self.parked.entry(format!("{room}:main")).or_default().push(file);
        } else {
            self.files.push(file);
        }
    }

    /// "Tentar novamente" on a card whose upload failed (drafts.ts retryUpload): the same file, again.
    pub fn retry_upload(&mut self, jobs: &jobs::Jobs, id: u64) {
        let Some(f) = self.files.iter_mut().find(|f| f.id == id && matches!(f.state, Up::Failed(_))) else { return };
        let Some((room, mime, bytes)) = f.source.clone() else { return };
        f.state = Up::Uploading;
        upload(jobs, id, &room, f.name.clone(), mime, bytes);
    }

    pub fn add_path(&mut self, jobs: &jobs::Jobs, ctx: &egui::Context, room: &str, path: &Path) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match std::fs::read(path) {
            Ok(bytes) => self.add(jobs, ctx, room, name, bytes),
            Err(e) => self.error = Some(format!("{name}: {e}")),
        }
    }

    /// An upload's answer: the chip turns "Pronto" (or shows the error).
    pub fn uploaded(&mut self, id: u64, r: Result<Value, String>) {
        let found = self.files.iter_mut().chain(self.parked.values_mut().flatten()).find(|f| f.id == id);
        if let Some(f) = found {
            f.state = match r {
                Ok(meta) if meta["id"].is_string() => Up::Ready(meta),
                // an answer without the file's id: the room did not take it (shown as the web's generic failure)
                Ok(_) => Up::Failed("network".into()),
                // an upload that ran out of time may have reached the room: the web's "timeout"
                Err(e) if e.contains("timed out") || e.contains("timeout") => Up::Failed("timeout".into()),
                Err(e) => Up::Failed(e),
            };
            if matches!(f.state, Up::Ready(_)) {
                f.source = None; // the room has it: no retry, no copy kept
            }
        }
    }

    /// The `@`/`:` suggestions at the caret, unless Esc closed them for this text.
    fn picks(&self, draft: &str, who: &Mentionable, places: &Places) -> Option<(usize, Vec<Pick>)> {
        if self.closed_for.as_deref() == Some(draft) {
            return None;
        }
        mention_picks(draft, self.caret, who).or_else(|| room_picks(draft, self.caret, places)).or_else(|| {
            emoji::typed(draft, self.caret).map(|(at, items)| {
                (at, items.into_iter().map(|(e, n)| Pick { insert: format!("{e} "), label: format!(":{n}:"), emoji: Some(e), ..Default::default() }).collect())
            })
        })
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The non-empty drafts, the newest MAX_DRAFTS of them (draftStore.ts: the oldest go first).
fn kept(all: HashMap<String, Draft>) -> HashMap<String, Draft> {
    let mut v: Vec<(String, Draft)> = all.into_iter().filter(|(_, d)| !d.is_empty()).collect();
    v.sort_by(|a, b| b.1.at.cmp(&a.1.at).then_with(|| a.0.cmp(&b.0)));
    v.truncate(MAX_DRAFTS);
    v.into_iter().collect()
}

/// Puts the caret at char `at` and keeps the focus in the field.
// ---- links to this app as chips in the field (web composer/fieldTokens.ts, model.ts roomLinks) ----

/// Where a chip's mark goes in the field's text: two figure spaces (the mark's width) and a narrow space (the gap).
const TOKEN_MARK: &str = "\u{2007}\u{2007}\u{202f}";

/// A link of the draft the field shows as its chip: where it is in the draft and in the view (chars), and the chip.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub start: usize,
    pub end: usize,
    pub from: usize,
    pub to: usize,
    pub mark: Mark,
    pub private: bool,
}

/// The draft's mention links (shared/inline/mention.ts mentionLinks): `[@label](url)` to an agent (`/a/<id>`) or a
/// person (`/u/<uid>`) of this app, not an image's, not escaped; as (start, end, the label unescaped), chars.
pub fn mention_links(draft: &str) -> Vec<(usize, usize, String)> {
    let chars: Vec<char> = draft.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i + 1 < chars.len() {
        if chars[i] != '[' || chars[i + 1] != '@' || (i > 0 && chars[i - 1] == '!') || chars[..i].iter().rev().take_while(|&&c| c == '\\').count() % 2 == 1 {
            i += 1;
            continue;
        }
        // the label: 1 to 64 of a char that is not `]`, `\` or a line break, or `\` and any char
        let (mut j, mut label, mut n) = (i + 1, String::new(), 0);
        while j < chars.len() && chars[j] != ']' && chars[j] != '\n' && n < 64 {
            if chars[j] == '\\' {
                let Some(&next) = chars.get(j + 1) else { break };
                label.push(next);
                j += 2;
            } else {
                label.push(chars[j]);
                j += 1;
            }
            n += 1;
        }
        let url_at = j + 2;
        if n == 0 || chars.get(j) != Some(&']') || chars.get(j + 1) != Some(&'(') {
            i += 1;
            continue;
        }
        let mut k = url_at;
        while k < chars.len() && chars[k] != ')' && !chars[k].is_whitespace() {
            k += 1;
        }
        let url: String = chars[url_at..k.min(chars.len())].iter().collect();
        if chars.get(k) == Some(&')') && (url.starts_with("https://") || url.starts_with("http://")) && crate::mention::entity_of(&url, crate::mention::origin()).is_some() {
            out.push((i, k + 1, label));
            i = k + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// The draft's links that draw as chips: a mention link as its purple @name (no mark), one of your rooms at once, a
/// thread of the open room as "Room › Thread", any other link to this app once its answer comes (its plain link until
/// then).
fn field_links(draft: &str) -> Vec<(usize, usize, String, Mark, bool)> {
    let mentions = mention_links(draft);
    let mut out: Vec<(usize, usize, String, Mark, bool)> = mentions.iter().map(|(a, b, label)| (*a, *b, label.clone(), Mark::Mention, false)).collect();
    for (start, end, link) in applinks::links_in(draft) {
        if mentions.iter().any(|(a, b, _)| start < *b && *a < end) {
            continue;
        }
        if link.message.is_none() {
            if let Some(label) = applinks::local_thread_label(&link) {
                out.push((start, end, label, Mark::Thread, false));
                continue;
            }
        }
        if let Some(res) = applinks::read(&link) {
            let chip = applinks::chip(&res);
            out.push((start, end, chip.label(), chip.mark, chip.private));
        }
    }
    out.sort_by_key(|l| l.0);
    out
}

/// The field's text: each link as its token (the mark's slot, then its words with no-break spaces), and the tokens.
pub fn view_of(draft: &str, links: &[(usize, usize, String, Mark, bool)]) -> (String, Vec<Token>) {
    let chars: Vec<char> = draft.chars().collect();
    let (mut out, mut tokens, mut at, mut n) = (String::new(), vec![], 0usize, 0usize);
    for (start, end, label, mark, private) in links {
        if *start < at || *end > chars.len() || end <= start {
            continue;
        }
        out.extend(&chars[at..*start]);
        n += start - at;
        // a mention has no mark (fieldTokens.ts tokenLabel)
        let mark_slot = if *mark == Mark::Mention { "" } else { TOKEN_MARK };
        let token = format!("{mark_slot}{}", label.replace(char::is_whitespace, "\u{a0}"));
        let len = token.chars().count();
        tokens.push(Token { start: *start, end: *end, from: n, to: n + len, mark: mark.clone(), private: *private });
        out.push_str(&token);
        n += len;
        at = *end;
    }
    out.extend(&chars[at..]);
    (out, tokens)
}

/// A caret in the draft, in the view (inside a link: after its token).
pub fn to_view(tokens: &[Token], at: usize) -> usize {
    let mut shift: isize = 0;
    for t in tokens {
        if at < t.start {
            break;
        }
        if at < t.end {
            return t.to;
        }
        shift += (t.to - t.from) as isize - (t.end - t.start) as isize;
    }
    (at as isize + shift).max(0) as usize
}

/// A caret in the view, in the draft (inside a token: after its link).
pub fn to_stored(tokens: &[Token], at: usize) -> usize {
    let mut shift: isize = 0;
    for t in tokens {
        if at <= t.from {
            break;
        }
        if at < t.to {
            return t.end;
        }
        shift += (t.end - t.start) as isize - (t.to - t.from) as isize;
    }
    (at as isize + shift).max(0) as usize
}

fn char_byte(s: &str, ci: usize) -> usize {
    s.char_indices().nth(ci).map_or(s.len(), |(b, _)| b)
}

/// The field's buffer: egui edits the view, each edit goes to the draft (a token is one unit: a delete that touches
/// it takes the whole link), and the view is drawn again from the draft.
struct ViewBuf<'a> {
    draft: &'a mut String,
    view: String,
    tokens: Rc<RefCell<Vec<Token>>>,
    /// A delete that took a whole token from inside it: the caret goes to the token's start.
    fix: Option<usize>,
}

struct ViewBufType;

impl ViewBuf<'_> {
    fn rebuild(&mut self) {
        let (view, tokens) = view_of(self.draft, &field_links(self.draft));
        self.view = view;
        *self.tokens.borrow_mut() = tokens;
    }
}

impl egui::TextBuffer for ViewBuf<'_> {
    fn is_mutable(&self) -> bool {
        true
    }

    fn as_str(&self) -> &str {
        &self.view
    }

    fn insert_text(&mut self, text: &str, char_index: egui::text::CharIndex) -> usize {
        let at = to_stored(&self.tokens.borrow(), char_index.0);
        let before = self.view.chars().count();
        let b = char_byte(self.draft, at);
        self.draft.insert_str(b, text);
        self.rebuild();
        self.view.chars().count().saturating_sub(before)
    }

    fn delete_char_range(&mut self, range: Range<egui::text::CharIndex>) {
        let range = range.start.0..range.end.0;
        let (a, b) = {
            let tokens = self.tokens.borrow();
            let inside = |i: usize| tokens.iter().find(|t| t.from < i && i < t.to);
            let a = match inside(range.start) {
                Some(t) => {
                    self.fix = Some(t.from);
                    t.start
                }
                None => to_stored(&tokens, range.start),
            };
            let b = match inside(range.end) {
                Some(t) => t.end,
                None => to_stored(&tokens, range.end),
            };
            (a, b.max(a))
        };
        let (ba, bb) = (char_byte(self.draft, a), char_byte(self.draft, b));
        self.draft.replace_range(ba..bb, "");
        self.rebuild();
    }

    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<ViewBufType>()
    }
}

fn set_caret(ctx: &egui::Context, id: egui::Id, at: usize) {
    if let Some(mut st) = egui::TextEdit::load_state(ctx, id) {
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(at))));
        st.store(ctx, id);
    }
    ctx.memory_mut(|m| m.request_focus(id));
}

/// Selects view chars `a..b` of the field (the caret at `b`) and keeps the focus there.
fn select(ctx: &egui::Context, id: egui::Id, a: usize, b: usize) {
    if let Some(mut st) = egui::TextEdit::load_state(ctx, id) {
        st.cursor.set_char_range(Some(egui::text::CCursorRange { primary: egui::text::CCursor::new(b), secondary: egui::text::CCursor::new(a), h_pos: None }));
        st.store(ctx, id);
    }
    ctx.memory_mut(|m| m.request_focus(id));
}

impl App {
    pub(crate) fn thread_key(&self) -> String {
        let t = match &self.view {
            View::Main => "main",
            View::Epic(e) => e,
        };
        format!("{}:{t}", self.room_id.as_deref().unwrap_or(""))
    }

    /// Your typing (typing.rs `Sender`, web composer/typing.ts): `typing.start` while the focused draft changes, at most
    /// every 3 s; `typing.end` on a send or an empty draft, a blur, and another thread or room (sent to the one left).
    fn typing_tick(&mut self, focused: bool) {
        let room = self.room_id.clone().unwrap_or_default();
        self.typers.room(&room); // who types elsewhere never shows here
        if !self.live || self.expired || self.probe.is_some() {
            return; // a scripted run sends nothing
        }
        let now = crate::typing::now_ms();
        let thread = match &self.view {
            View::Main => "main".to_string(),
            View::Epic(e) => e.clone(),
        };
        let (was_room, was_thread, was_text) = self.typing_at.clone();
        let mut out = vec![];
        if (was_room != room || was_thread != thread || !focused)
            && let Some(cmd) = self.typing.stop(now)
        {
            out.push((was_room.clone(), cmd));
        }
        if focused
            && !room.is_empty()
            && (was_room != room || was_thread != thread || was_text != self.draft)
            && let Some(cmd) = self.typing.edit(&thread, &self.draft, now)
        {
            out.push((room.clone(), cmd));
        }
        self.typing_at = (room, thread, self.draft.clone());
        for (room, cmd) in out.into_iter().filter(|(r, _)| !r.is_empty()) {
            let _ = self.tx.send(crate::Cmd::Typing { room, cmd });
        }
    }

    /// "Ana está digitando…" over the composer's top left (web TypingLine.svelte): a pill of the background colour,
    /// ··· and the 12 px muted line, out of the layout so the chat doesn't move; never you, gone after 5 s.
    fn typing_line(&mut self, ui: &egui::Ui, field: egui::Rect, p: &Palette) {
        let now = crate::typing::now_ms();
        let thread = match &self.view {
            View::Main => "main",
            View::Epic(e) => e.as_str(),
        };
        let names: Vec<String> = self.typers.typing_in(thread, &self.me_email(), now).iter().map(|e| self.name_of(e)).collect();
        if let Some(at) = self.typers.next_change(now) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(at - now));
        }
        let text = crate::typing::line(&names);
        if text.is_empty() {
            return;
        }
        let max = field.width() - 24.0 - 26.0;
        let g = ui.painter().layout(text, FontId::proportional(12.0), p.muted_fg, f32::INFINITY);
        let g = if g.size().x > max {
            let mut job = egui::text::LayoutJob::simple_singleline(g.text().to_string(), FontId::proportional(12.0), p.muted_fg);
            job.wrap = egui::text::TextWrapping::truncate_at_width(max);
            ui.fonts_mut(|f| f.layout_job(job))
        } else {
            g
        };
        // left-2, bottom-full: its foot on the field's top edge; px-2 py-0.5, gap-1.5 after a 12 px icon
        let size = vec2(8.0 + 12.0 + 6.0 + g.size().x + 8.0, g.size().y.max(16.0) + 4.0);
        let rect = egui::Rect::from_min_size(pos2(field.left() + 8.0, field.top() - size.y), size);
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::new("typing_line")));
        painter.rect_filled(rect, size.y / 2.0, p.background);
        icons::paint(&painter, egui::Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), Vec2::splat(12.0)), Icon::MoreH, 12.0, p.muted_fg);
        painter.galley(pos2(rect.left() + 26.0, rect.center().y - g.size().y / 2.0), g, p.muted_fg);
        self.hits.insert("typing_line".into(), rect);
    }

    /// Drops on the window and ⌘V of an image go to the open room's composer.
    fn composer_input(&mut self, ctx: &egui::Context, focused: bool) {
        let Some(room) = self.room_id.clone() else { return };
        let dropped: Vec<_> = ctx.input(|i| i.raw.dropped_files.clone());
        for f in &dropped {
            self.comp.add_path(&self.nav.jobs, ctx, &room, f.path());
        }
        if !dropped.is_empty() {
            ctx.memory_mut(|m| m.request_focus(egui::Id::from("composer")));
        }
        // ⌘V: files copied in Finder attach (their names are not pasted as text); else an image (a print)
        #[cfg(any(target_os = "macos", windows))]
        let key = crate::os::take_paste();
        #[cfg(not(any(target_os = "macos", windows)))]
        let key = false;
        let text = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))));
        if focused && (key || text) {
            let files = clipboard_files();
            if !files.is_empty() {
                ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Paste(_))));
                for f in &files {
                    self.comp.add_path(&self.nav.jobs, ctx, &room, f);
                }
            } else if key && !text {
                #[cfg(any(target_os = "macos", windows))]
                if let Some(png) = clipboard_png() {
                    let name = format!("print-{}.png", chrono::Local::now().format("%Y-%m-%d-%H-%M"));
                    self.comp.add(&self.nav.jobs, ctx, &room, name, png);
                }
            }
        }
    }

    /// The web's composer (ComposerForm + ChatField, shape.ts): a muted rounded-xl box (an inset `input` ring while
    /// focused) holding the reply bar and the attachment cards on top, then the 56 px row: `+`, the field (15 px),
    /// emoji, mic and a round send, bottom-aligned with 2 px between.
    pub(crate) fn composer(&mut self, ui: &mut egui::Ui, p: &Palette) {
        if self.chat_channel_open() {
            egui::Panel::bottom("receive_only_channel")
                .frame(egui::Frame::new().fill(p.background).inner_margin(egui::Margin::symmetric(16, 12)))
                .show_separator_line(false)
                .show(ui, |ui| {
                    if self.expired {
                        let (clicked, button) = crate::login::session_bar(ui, p, &self.login);
                        self.hits.insert("session_relogin".into(), button);
                        if clicked {
                            (self.login.waiting, self.login.error) = (true, None);
                            self.tx.send(crate::Cmd::Login).ok();
                        }
                    }
                    let r = ui.vertical_centered(|ui| {
                        ui.label(egui::RichText::new(tr(crate::chat_channel::NOTICE)).font(crate::ds::body(crate::ds::weight::REGULAR)).color(p.muted_fg))
                    });
                    self.hits.insert("receive_only_channel".into(), r.response.rect);
                });
            return;
        }
        let key = self.thread_key();
        self.comp.switch(&key, &mut self.draft, &mut self.acts.reply);
        let ctx = ui.ctx().clone();
        self.forward_fill(&ctx);
        if self.forward_bar(ui, p) {
            // picking messages: the bar has the composer's place (forward_ui.rs), its draft kept, also over a request of
            // your Claude (web RoomScene `forwarding`), which comes back after with its guard
            self.asks.shown = self.asks.shown.take().filter(|s| *s != key);
            self.typing_tick(false);
            return;
        }
        if self.ask_bar(ui, p) {
            self.typing_tick(false); // your Claude's request is in the composer's place (askbar.rs), the draft kept
            return;
        }
        let id = egui::Id::from("composer");
        let c = crate::ds::colors(&ctx);
        let focused = ctx.memory(|m| m.has_focus(id));
        self.typing_tick(focused);
        self.composer_input(&ctx, focused);
        let (members, names) = self.room.as_ref().map(|r| (r.members.clone(), crate::panels::names(r))).unwrap_or_default();
        emoji::recent_account(&self.me_email());
        let rooms = mention_rooms(&self.rooms, &self.groups);
        // the open room's threads first, then the other rooms the app has read (warm, cached): not DMs
        let threads: Vec<PlaceThread> = self
            .room
            .iter()
            .chain(self.cache.list().iter().filter(|r| self.room.as_ref().is_none_or(|o| o.room_id != r.room_id)))
            .filter_map(|r| rooms.iter().find(|x| x.id == r.room_id).map(|x| (r, x.title.clone())))
            .flat_map(|(r, title)| {
                r.epics.iter().filter(|e| e.status != "done" && e.status != "dismissed").map(move |e| PlaceThread {
                    room: r.room_id.clone(),
                    room_title: title.clone(),
                    id: e.id.clone(),
                    title: e.title.clone(),
                })
            })
            .collect();
        let origin = jobs::origin();
        let places = Places { rooms: &rooms, threads: &threads, search: &crate::applinks::search_threads, origin: &origin };
        // the room's agents (People's read of /api/books/<id>/agents) and its handles and uids
        // (read over /mcp, no socket: the members' "email @handle" carry the server's handles)
        let live_room = self.room.as_ref().and_then(|r| r.live.as_ref());
        // the room's names first (web room.names), then who wrote, then "Name <email>" of a member read over /mcp
        let mut names = names;
        if let Some(l) = live_room {
            names.extend(l.names.iter().filter(|(_, n)| !n.is_empty()).map(|(e, n)| (e.clone(), n.clone())));
        }
        for m in &members {
            if let Some((name, rest)) = m.split_once(" <") {
                let email = member_parts(m).0;
                if !name.trim().is_empty() && rest.contains('>') {
                    names.entry(email.to_string()).or_insert_with(|| name.trim().to_string());
                }
            }
        }
        let (handles, uids) = match live_room {
            Some(l) => (l.handles.clone(), l.uids.clone()),
            None => (members.iter().map(|m| member_parts(m)).filter(|(_, h)| !h.is_empty()).map(|(e, h)| (e.to_string(), h.to_string())).collect(), HashMap::new()),
        };
        // DECO_AGENTS_FILE (scripted runs, screenshots): the room's agents read from that file instead of as the person
        if let (Some(path), Some(room)) = (std::env::var_os("DECO_AGENTS_FILE"), self.room_id.clone()) {
            if self.nav.agents.as_ref().is_none_or(|(r, _)| *r != room) {
                let v = std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
                self.nav.agents = Some((room, v));
            }
        }
        let agent_data = self.nav.agents.as_ref().filter(|(r, _)| Some(r) == self.room_id.as_ref()).map(|(_, v)| v);
        let agents = agent_data.map(|v| mention_agents(v, &self.me)).unwrap_or_default();
        let full_forms = agent_data.map(|v| agent_full_forms(v, &handles)).unwrap_or_default();
        let who = Mentionable { members: &members, names: &names, me: &self.me, agents: &agents, handles: &handles, uids: &uids };
        let picks = if focused { self.comp.picks(&self.draft, &who, &places) } else { None };
        self.comp.picks_open = picks.is_some();
        let known = known_handles(&members, &full_forms);
        let mut chosen: Option<usize> = None;
        let mut emoji_rect = egui::Rect::NOTHING;
        // COMPOSER_FRAME md: px-2 pt-1 pb-2, inside COMPOSER_SLOT (mr-2 px-2)
        let floating = self.comp.floating;
        let margin = if floating { Margin { left: 16, right: 16, top: 12, bottom: 16 } } else { Margin { left: 16, right: 24, top: 4, bottom: 8 } };
        egui::Panel::bottom("composer_panel")
            .frame(Frame::new().fill(p.background).inner_margin(margin))
            .show_separator_line(false)
            .show(ui, |ui| {
                if self.expired {
                    let (clicked, button) = crate::login::session_bar(ui, p, &self.login);
                    self.hits.insert("session_relogin".into(), button);
                    if clicked {
                        (self.login.waiting, self.login.error) = (true, None);
                        self.tx.send(crate::Cmd::Login).ok();
                    }
                    ui.add_space(6.0);
                }
                self.ask_pill(ui, p);
                if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
                    // the web's drop hint: rounded-control border-2 border-dashed border-primary bg-primary/10 p-4, gap-2
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
                    ui.painter().rect_filled(r, radius::CONTROL, p.primary.gamma_multiply(0.1));
                    crate::dashed_round_rect(ui.painter(), r, radius::CONTROL, Stroke::new(2.0, p.primary));
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, tr("Anexar arquivo"), FontId::proportional(14.0), p.foreground);
                    ui.add_space(8.0);
                }
                let has_picks = picks.as_ref().is_some_and(|(_, items)| !items.is_empty());
                // the suggestions' keys come before Enter-sends: Enter/Tab pick, ↑↓ move, Esc closes
                if let Some((_, items)) = &picks {
                    let n = items.len();
                    ui.input_mut(|i| {
                        if n > 0 && (i.consume_key(egui::Modifiers::NONE, Key::Tab) || i.consume_key(egui::Modifiers::NONE, Key::Enter)) {
                            chosen = Some(self.comp.pick_at % n);
                        }
                        if n > 0 && i.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
                            self.comp.pick_at = (self.comp.pick_at + 1) % n;
                        }
                        if n > 0 && i.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
                            self.comp.pick_at = (self.comp.pick_at + n - 1) % n;
                        }
                        if i.consume_key(egui::Modifiers::NONE, Key::Escape) {
                            self.comp.closed_for = Some(self.draft.clone());
                        }
                    });
                } else {
                    self.comp.pick_at = 0;
                }
                // ↑ in an empty composer edits your last message in this thread, in place (the web's lastEditable)
                if focused
                    && !has_picks
                    && self.draft.is_empty()
                    && self.comp.files.is_empty()
                    && ui.input(|i| i.key_pressed(Key::ArrowUp) && i.modifiers.is_none())
                    && self.edit_last()
                {
                    ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowUp));
                }
                // ⌘B/⌘I/⌘U/⌘E/⌘⇧X/⌘⇧E/⌘⇧9/⌘⇧K write Markdown marks; a URL pasted over a selection makes a link
                if focused {
                    self.markdown_keys(ui.ctx(), id);
                }
                // Enter sends, Shift+Enter breaks the line (as in the web composer).
                // Exact match: egui's consume_key ignores Shift, which made Shift+Enter send.
                if focused && ui.input_mut(|i| {
                    let n = i.events.len();
                    i.events.retain(|e| !matches!(e, egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.is_none()));
                    i.events.len() != n
                }) {
                    self.send_draft();
                }
                // COMPOSER_BOX: rounded-xl bg-muted; focus-within: inset 0 0 0 1px var(--vb-input) (no ring at rest).
                // Floating over an expanded pane it is a card that stands out from what is under it: a border at rest
                // and a soft shadow (web focus: shadow-[0_4px_16px_-6px_rgb(0_0_0/0.14)])
                let dark = crate::ds::is_dark(&ctx);
                let shadow = egui::epaint::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(if dark { 90 } else { 30 }) };
                let box_fill = if floating { p.card } else { p.muted };
                let card = Frame::new()
                    .fill(box_fill)
                    .corner_radius(radius::XL)
                    .stroke(Stroke::new(1.0, if focused { p.input } else if floating { p.border } else { Color32::TRANSPARENT }))
                    .shadow(if floating { shadow } else { egui::epaint::Shadow::NONE })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 0.0;
                        self.reply_bar(ui, p);
                        if !self.comp.quotes.is_empty() {
                            self.quotes(ui, p);
                        }
                        if !self.comp.files.is_empty() {
                            self.chips(ui, p);
                        }
                        ui.visuals_mut().weak_text_color = Some(p.subtle_fg); // the placeholder's colour
                        // COMPOSER_ROW: min-h-14 px-1.5 py-3 (the 1 px ring is in the frame's size)
                        Frame::new().inner_margin(Margin::symmetric(5, 11)).show(ui, |ui| {
                            // items-end: the buttons stay on the last line while the field grows. The row is as tall as
                            // the field was in the last pass (egui's Align::Max would take the panel's height); when that
                            // changes the pass is thrown away and laid out again, below
                            let field_h_id = egui::Id::new("composer_field_h");
                            let last_h = ctx.data(|d| d.get_temp::<f32>(field_h_id)).unwrap_or(32.0);
                            field_row(ui, last_h, |ui| {
                                // FIELD_ICON: ghost, muted-foreground, hover secondary-hover + foreground; `open`: the fill
                                // while what it opens is up
                                let field_icon = |ui: &mut egui::Ui, icon: Icon, tip: &str, open: Option<Color32>| {
                                    let b = crate::ds::button::Button::icon(icon, tip).size(crate::ds::button::Size::Icon).color(p.muted_fg);
                                    ui.add(match open {
                                        Some(fill) => b.hover(fill, p.foreground).pin(crate::ds::button::Pin::Hover),
                                        None => b.hover(c.secondary_hover, p.foreground),
                                    })
                                };
                                let more = field_icon(ui, Icon::Plus, tr("Mais opções"), self.comp.menu.then_some(c.secondary_hover));
                                self.hits.insert("composer_more".into(), more.rect);
                                if more.clicked() {
                                    self.comp.menu = !self.comp.menu;
                                }
                                let w = ui.available_width() - 3.0 * 32.0 - 3.0 * 2.0;
                                // FIELD_TYPE px-1.5 py-1.5, body text (14, Rafael's rule; the web's is 15) on 20 px lines. egui puts a line's leading under its glyphs
                                // and CSS half above: the text goes down by that half
                                let field_font = crate::ds::body(crate::ds::weight::REGULAR);
                                let row_h = ui.fonts_mut(|f| f.row_height(&field_font));
                                let half = ((FIELD_LINE - row_h) / 2.0).round() as i8;
                                let pad = Margin { left: 6, right: 6, top: 6 + half, bottom: 6 - half };
                                // a known @mention is the chat's purple text on a purple/15 pill (ChatField's mirror)
                                // links to this app as their chips (the draft keeps the link): the field edits a view of it
                                let (view, tokens) = view_of(&self.draft, &field_links(&self.draft));
                                let tokens = Rc::new(RefCell::new(tokens));
                                if (self.draft != self.comp.last_draft || view != self.comp.last_view) && (!tokens.borrow().is_empty() || self.comp.last_view != self.comp.last_draft) {
                                    let at = to_view(&tokens.borrow(), self.comp.caret).min(view.chars().count());
                                    if let Some(mut st) = egui::TextEdit::load_state(&ctx, id) {
                                        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(at))));
                                        st.store(&ctx, id);
                                    }
                                }
                                // copy and cut keep the links the chips stand for
                                let copying = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy | egui::Event::Cut)));
                                let before = (copying && !tokens.borrow().is_empty())
                                    .then(|| egui::TextEdit::load_state(&ctx, id).and_then(|st| st.cursor.char_range()))
                                    .flatten()
                                    .map(|r| (self.draft.clone(), tokens.borrow().clone(), r));
                                // a known @mention is the chat's purple text on a purple/15 pill (ChatField's mirror)
                                let pill_text = c.brand_purple_text;
                                let layout_tokens = tokens.clone();
                                let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                                    let text = buf.as_str();
                                    let mut job = egui::text::LayoutJob::default();
                                    let plain = field_type(field_font.clone(), p.foreground);
                                    let marked = field_type(field_font.clone(), pill_text);
                                    let muted = field_type(field_font.clone(), p.muted_fg);
                                    let byte = |ci: usize| text.char_indices().nth(ci).map_or(text.len(), |(b, _)| b);
                                    let mut marks: Vec<(usize, usize, bool)> = mention_spans(text, &known).into_iter().map(|(a, b)| (a, b, false)).collect();
                                    marks.extend(layout_tokens.borrow().iter().map(|t| (t.from, t.to, t.private)));
                                    let marks: Vec<(usize, usize, bool)> = marks.into_iter().map(|(a, b, private)| (byte(a), byte(b), private)).collect();
                                    // the Markdown as you write it (md::field_marks): the marks muted, their text styled
                                    let md = crate::md::field_marks(text);
                                    let mut cuts: Vec<usize> = vec![0, text.len()];
                                    cuts.extend(marks.iter().flat_map(|m| [m.0, m.1]));
                                    cuts.extend(md.iter().flat_map(|(r, _)| [r.start, r.end]));
                                    cuts.sort_unstable();
                                    cuts.dedup();
                                    for w in cuts.windows(2) {
                                        let (a, b) = (w[0], w[1]);
                                        if b <= a || !text.is_char_boundary(a) || !text.is_char_boundary(b) {
                                            continue;
                                        }
                                        // a chip or a mention keeps its own look
                                        if let Some(&(_, _, private)) = marks.iter().find(|m| m.0 <= a && b <= m.1) {
                                            job.append(&text[a..b], 0.0, if private { muted.clone() } else { marked.clone() });
                                            continue;
                                        }
                                        job.append(&text[a..b], 0.0, field_format(&md, a..b, &plain, &field_font, &p));
                                    }
                                    job.wrap.max_width = wrap;
                                    ui.fonts_mut(|f| f.layout_job(job))
                                };
                                let mut buf = ViewBuf { draft: &mut self.draft, view, tokens: tokens.clone(), fix: None };
                                // FIELD: max-h-64 (256 px) on a computer, then it scrolls inside
                                // (the scroll area takes the field's height of the last frame, up to 256: egui's own
                                // minimum would hold an empty field at 64)
                                let grew = ctx.data_mut(|d| d.remove_temp::<bool>(field_h_id)).unwrap_or_default();
                                let scroll = egui::ScrollArea::vertical().id_salt("composer_field").max_height(FIELD_MAX).min_scrolled_height(last_h.min(FIELD_MAX)).auto_shrink([true, true]).show(ui, |ui| {
                                ui.spacing_mut().scroll.fade.strength = 0.0;
                                // caret-foreground, and the browser's selection under the text's own colour (the app's
                                // selection is the greyish `input`, its caret egui's blue)
                                let v = ui.visuals_mut();
                                let selecting = egui::TextEdit::load_state(&ctx, id).and_then(|st| st.cursor.char_range()).is_some_and(|r| !r.is_empty());
                                v.text_cursor.stroke = if selecting { Stroke::NONE } else { Stroke::new(1.5, p.foreground) };
                                v.selection.bg_fill = SELECTION;
                                v.selection.stroke.color = p.foreground;
                                // the chips' and mentions' pills, under the text and clipped to the field
                                let pills = ui.painter().add(egui::Shape::Noop);
                                let out = egui::TextEdit::multiline(&mut buf)
                                    .id(id)
                                    .hint_text(RichText::new(tr("Mensagem…")).font(field_font.clone()).line_height(Some(FIELD_LINE)))
                                    .font(field_font.clone())
                                    // egui 0.36 takes the padding from the frame when one is given (margin() is then ignored)
                                    .frame(Frame::NONE.inner_margin(pad))
                                    .min_size(vec2(0.0, 32.0))
                                    .desired_rows(1)
                                    .desired_width(w)
                                    .layouter(&mut layouter)
                                    .show(ui);
                                // the pass before this one took the text in the old height: the caret back in view
                                if let Some(at) = out.cursor_range.filter(|_| grew) {
                                    let line = out.galley.pos_from_cursor(at.primary).translate(out.galley_pos.to_vec2());
                                    ui.scroll_to_rect_animation(line.expand2(vec2(0.0, 6.0)), None, egui::style::ScrollAnimation::none());
                                }
                                (out, pills)
                                });
                                let clip = scroll.inner_rect;
                                let (out, pills) = scroll.inner;
                                let field_h = out.response.rect.height();
                                if (field_h - last_h).abs() > 0.5 {
                                    ctx.data_mut(|d| {
                                        d.insert_temp(field_h_id, field_h);
                                        d.insert_temp(field_h_id, true);
                                    });
                                    ctx.request_discard("composer: the field's height changed");
                                    ctx.request_repaint();
                                }
                                let (view, fix) = (std::mem::take(&mut buf.view), buf.fix);
                                let tokens = tokens.borrow().clone();
                                if let Some((draft, before, r)) = before {
                                    let (lo, hi) = (r.primary.index.0.min(r.secondary.index.0), r.primary.index.0.max(r.secondary.index.0));
                                    let (a, b) = (to_stored(&before, lo), to_stored(&before, hi));
                                    if b > a {
                                        let inside = |i: usize| before.iter().find(|t| t.from < i && i < t.to);
                                        let a = inside(lo).map_or(a, |t| t.start);
                                        ctx.copy_text(draft.chars().skip(a).take(b - a).collect());
                                    }
                                }
                                // the caret never sits inside a chip
                                let mut caret = out.cursor_range.map(|c| c.primary.index.0);
                                if let Some(at) = fix.or_else(|| caret.and_then(|c| tokens.iter().find(|t| t.from < c && c < t.to).map(|t| t.to))) {
                                    if let Some(mut st) = egui::TextEdit::load_state(&ctx, id) {
                                        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(at))));
                                        st.store(&ctx, id);
                                    }
                                    caret = Some(at);
                                }
                                // bg-brand-purple/15: a link chip and an @mention alike, one rect 3 px out, rounded-md
                                let fill = c.brand_purple.gamma_multiply(0.15);
                                let mut shapes = vec![];
                                let galley_rect = |a: usize, b: usize| {
                                    let ra = out.galley.pos_from_cursor(egui::text::CCursor::new(a));
                                    let rb = out.galley.pos_from_cursor(egui::text::CCursor::new(b));
                                    ((ra.center().y - rb.center().y).abs() < 1.0).then(|| egui::Rect::from_min_max(ra.left_top(), rb.right_bottom()).translate(out.galley_pos.to_vec2()))
                                };
                                // a mention is drawn as the # chip: the same 3 px out and rounding
                                // (a mention link's chip is a token below: one pill, not two)
                                for (a, b) in mention_spans(&view, &known).into_iter().filter(|&(a, b)| !tokens.iter().any(|t| a < t.to && t.from < b)) {
                                    if let Some(r) = galley_rect(a, b) {
                                        shapes.push(egui::Shape::rect_filled(r.expand(3.0), radius::SM + 3.0, fill));
                                    }
                                }
                                let mut marks = vec![];
                                for t in &tokens {
                                    if let Some(r) = galley_rect(t.from, t.to) {
                                        shapes.push(egui::Shape::rect_filled(r.expand(3.0), radius::SM + 3.0, if t.private { p.secondary } else { fill }));
                                    }
                                    if let Some(r) = galley_rect(t.from, t.from + 2).filter(|_| t.mark != Mark::Mention) {
                                        marks.push((pos2(r.left() + 2.0 + 8.0, r.center().y), t.mark.clone(), t.private));
                                    }
                                }
                                ui.painter().with_clip_rect(clip).set(pills, egui::Shape::Vec(shapes));
                                for (at, mark, private) in marks.into_iter().filter(|m| clip.contains(m.0)) {
                                    crate::md::paint_mark(ui, at, &mark, if private { p.muted_fg } else { Color32::PLACEHOLDER });
                                }
                                if let Some(at) = caret {
                                    self.comp.caret = to_stored(&tokens, at);
                                }
                                // the formatting bar over the selection (its buttons are the shortcuts, nobody found them
                                // with no hint)
                                match out.cursor_range.filter(|c| focused && c.primary.index != c.secondary.index) {
                                    Some(c) => {
                                        let (lo, hi) = (c.primary.index.0.min(c.secondary.index.0), c.primary.index.0.max(c.secondary.index.0));
                                        let (ra, rb) = (out.galley.pos_from_cursor(egui::text::CCursor::new(lo)), out.galley.pos_from_cursor(egui::text::CCursor::new(hi)));
                                        // its first line: from the selection's start to its end, or to the line's end
                                        let right = if (ra.center().y - rb.center().y).abs() < 1.0 { rb.right() } else { out.galley.rect.right() };
                                        let r = egui::Rect::from_min_max(ra.left_top(), pos2(right.max(ra.right()), ra.bottom())).translate(out.galley_pos.to_vec2());
                                        self.comp.format_at = Some(r.intersect(clip));
                                    }
                                    None if !self.comp.format_hover => self.comp.format_at = None,
                                    None => {}
                                }
                                if let Some(at) = self.comp.format_at {
                                    let (pick, hover) = format_bar(&ctx, at, &mut self.hits);
                                    self.comp.format_hover = hover;
                                    if let Some(s) = pick {
                                        self.format(&ctx, id, s);
                                        ctx.memory_mut(|m| m.request_focus(id));
                                    }
                                } else {
                                    self.comp.format_hover = false;
                                }
                                self.comp.last_view = view;
                                self.comp.last_draft = self.draft.clone();
                                if out.response.changed() {
                                    self.comp.closed_for = None;
                                }
                                self.hits.insert("composer".into(), out.response.rect);
                                // after the field is shown, so the sidebar click that opened the room can't take it back;
                                // at the draft's end: the one field id keeps the last room's caret otherwise
                                if std::mem::take(&mut self.focus_composer) {
                                    set_caret(&ctx, id, self.comp.last_view.chars().count());
                                    self.comp.caret = self.draft.chars().count();
                                }
                                let em = field_icon(ui, Icon::Smile, tr("Emoji"), self.comp.picker.is_some().then_some(p.accent));
                                emoji_rect = em.rect;
                                self.hits.insert("emoji_button".into(), em.rect);
                                if em.clicked() {
                                    self.comp.picker = if self.comp.picker.is_some() { None } else { Some(String::new()) };
                                }
                                field_icon(ui, Icon::Mic, tr("Ditar (em breve)"), None);
                                // variant default, rounded-full; disabled (40 %) until there is something to send
                                let files = self.comp.files.iter().any(|f| !matches!(f.state, Up::Failed(_)));
                                let ready = (!self.draft.trim().is_empty() || files || !self.comp.quotes.is_empty()) && self.comp.ready_files().is_some();
                                let send = ui.add(crate::ds::button::Button::icon(Icon::ArrowUp, tr("Enviar")).variant(crate::ds::button::Variant::Default).size(crate::ds::button::Size::Icon).enabled(ready).backdrop(box_fill));
                                self.hits.insert("composer_send".into(), send.rect);
                                if send.clicked() {
                                    self.send_draft();
                                }
                            });
                        });
                    });
                // under the box: the error lines (text-destructive at the app's 14 px; the web's are text-xs), gap-2
                for err in [self.error.as_ref(), self.comp.error.as_ref()].into_iter().flatten() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(err).size(14.0).color(p.destructive));
                }
                // over the limit: a discreet line, not an error (the send turns the text into a .md file)
                if self.comp.error.is_none() && composer_long(&self.comp, &self.draft) {
                    ui.add_space(8.0);
                    let hint = ui.label(RichText::new(tr("Vai como arquivo .md")).size(13.0).color(p.muted_fg));
                    self.hits.insert("composer_long_hint".into(), hint.rect);
                }
                // /api/me failing for a while (live.rs Retry); no network at all is the foot's "Offline" instead
                if self.unreachable && !self.offline {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(RichText::new(format!("{} ·", tr("Sem conexão com o servidor"))).size(13.0).color(p.muted_fg));
                        let again = ui.add(egui::Label::new(RichText::new(tr("Tentar de novo")).size(13.0).color(p.muted_fg).underline()).sense(egui::Sense::click()));
                        if again.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            self.tx.send(crate::Cmd::Me).ok();
                        }
                    });
                }
                self.orphan_strip(ui, p);
                crate::parity::mark(ui, "composer", card.response.rect); // web [data-composer-field]
                if !has_picks {
                    self.typing_line(ui, card.response.rect, p);
                }
                let top = card.response.rect.left_top();
                // the + menu (ComposerMenuItems): above its trigger, mb-2, min-w-56
                if self.comp.menu {
                    let anchor = self.hits.get("composer_more").copied().unwrap_or(egui::Rect::from_min_size(top, Vec2::ZERO));
                    let paste = if cfg!(target_os = "macos") { tr("ou Cmd+V") } else { tr("ou Ctrl+V") };
                    let shown = Menu::new(egui::Id::new("composer_menu"), anchor).side(Side::Top, 8.0).align(crate::ds::float::Align::Start).min_width(224.0).show(&ctx, |m| {
                        if m.item(Item::new(tr("Anexar arquivo")).icon(Icon::Paperclip).detail(paste)).clicked() {
                            #[cfg(any(target_os = "macos", windows))]
                            if let Some(room) = self.room_id.clone() {
                                for path in crate::os::pick_files() {
                                    self.comp.add_path(&self.nav.jobs, &ctx, &room, &path);
                                }
                            }
                        }
                        let mut sigil = None;
                        let mention = m.item(Item::new(tr("Mencionar alguém")).icon(Icon::AtSign));
                        self.hits.insert("composer_mention_item".into(), mention.rect);
                        if mention.clicked() {
                            sigil = Some('@');
                        }
                        if m.item(Item::new(tr("Mencionar sala")).icon(Icon::Hash)).clicked() {
                            sigil = Some('#');
                        }
                        if let Some(c) = sigil {
                            // the sigil at the caret (a space before it after a word), and its suggestions open
                            let at = self.comp.caret.min(self.draft.chars().count());
                            let before: String = self.draft.chars().take(at).collect();
                            let ins = if before.is_empty() || before.ends_with(char::is_whitespace) { c.to_string() } else { format!(" {c}") };
                            let to = splice(&mut self.draft, at, at, &ins);
                            self.comp.caret = to;
                            set_caret(&ctx, id, to);
                            self.comp.closed_for = None;
                        }
                        let poll = m.item(Item::new(tr("Criar votação")).icon(Icon::Poll));
                        self.hits.insert("composer_poll".into(), poll.rect);
                        if poll.clicked() {
                            self.comp.poll = Some(PollForm { question: String::new(), options: vec![String::new(); 2], multi: false, error: None });
                        }
                    });
                    if shown.close {
                        self.comp.menu = false;
                    }
                }
                // the suggestions (listbox): bottom-full left-3 of the composer strip, max-h-64, rounded-xl bg-popover p-1
                // shadow-edge-raised; a row is py-1.5 around its content (`pick_shape`), rounded-lg px-2 gap-2, the
                // selected one bg-accent
                if let Some((start, items)) = &picks {
                    if !items.is_empty() {
                        let font = |w: u16, s: f32| crate::ds::font(s, w);
                        // the second column too (Rafael's rule; the web's is a <small>, 11.2)
                        let hint = font(400, 14.0);
                        // max-w-[calc(100%-1.5rem)] of the strip: the box's width less 4 each side, less the p-1
                        let max_w = ui.available_width() - 16.0;
                        let lay = |ui: &egui::Ui, pick: &Pick| {
                            // a person: their name (medium) then @handle (small, muted); @room: "@room" (bold) then the label;
                            // an emoji: :name: (muted)
                            let (a, b) = match (pick.emoji, pick.email.is_empty()) {
                                // a thread: its room (medium, muted) then › and its title; a room: its title (medium)
                                _ if pick.parent.is_some() => ((pick.parent.clone().unwrap_or_default(), font(500, 14.0), p.muted_fg), Some((pick.label.clone(), font(500, 14.0), p.foreground))),
                                _ if pick.room.is_some() => ((pick.label.clone(), font(500, 14.0), p.foreground), None),
                                (Some(_), _) => ((pick.label.clone(), font(400, 14.0), p.muted_fg), None),
                                // an agent: "@<handle>-<agent>" (bold) then whose it is (muted), as @room
                                _ if pick.agent.is_some() => ((pick.detail.clone(), font(700, 14.0), p.foreground), Some((pick.label.clone(), hint.clone(), p.muted_fg))),
                                (None, false) => ((pick.label.clone(), font(500, 14.0), p.foreground), Some((pick.detail.clone(), hint.clone(), p.muted_fg))),
                                (None, true) => ((pick.detail.clone(), font(700, 14.0), p.foreground), Some((pick.label.clone(), hint.clone(), p.muted_fg))),
                            };
                            // truncated so a long name stays inside the popover in a narrow window
                            let one = |t: &str, f: &FontId, c: Color32, w: f32| {
                                // text-sm's 20 px line, the hint's too (<small> keeps it)
                                let format = egui::TextFormat { line_height: Some(crate::ds::text::SM.line_height), ..egui::TextFormat::simple(f.clone(), c) };
                                let mut job = egui::text::LayoutJob::single_section(t.to_string(), format);
                                job.break_on_newline = false;
                                job.wrap = egui::text::TextWrapping::truncate_at_width(w);
                                ui.fonts_mut(|fo| fo.layout_job(job))
                            };
                            let room = (max_w - 8.0 - pick_shape(pick).lead - 8.0 - 8.0).max(40.0);
                            let Some(b) = b else { return (one(&a.0, &a.1, a.2, room), None) };
                            let full = |t: &str, f: &FontId| one(t, f, Color32::PLACEHOLDER, f32::INFINITY).size().x;
                            let (wa, wb) = share(full(&a.0, &a.1), full(&b.0, &b.1), room, pick.parent.is_some());
                            (one(&a.0, &a.1, a.2, wa), Some(one(&b.0, &b.1, b.2, wb)))
                        };
                        let anchor = top + vec2(4.0, -4.0);
                        let area = egui::Area::new(egui::Id::new("composer_picks")).order(egui::Order::Foreground).pivot(Align2::LEFT_BOTTOM).fixed_pos(anchor);
                        area.show(&ctx, |ui| {
                            let shadow = ui.painter().add(egui::Shape::Noop);
                            let inner = Frame::new().fill(p.popover).corner_radius(radius::XL).inner_margin(Margin::same(4)).show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                let laid: Vec<_> = items.iter().map(|pick| lay(ui, pick)).collect();
                                let row_w = items
                                    .iter()
                                    .zip(&laid)
                                    .map(|(pick, (a, b))| {
                                        let shape = pick_shape(pick);
                                        (8.0 + shape.lead + 8.0 + a.size().x + b.as_ref().map_or(0.0, |b| pick_gap(pick.parent.is_some()) + b.size().x) + 8.0).max(shape.min_w)
                                    })
                                    .fold(0.0_f32, f32::max)
                                    .min(max_w);
                                ui.spacing_mut().scroll.fade.strength = 0.0; // a row at the edge is cut, not faded
                                // max-h-64 overflow-auto: past 8 rows the list scrolls, the picked row kept in view
                                let at_id = egui::Id::new("composer_picks_at");
                                let at = self.comp.pick_at % items.len();
                                let moved = ui.data_mut(|d| {
                                    let was = d.get_temp::<usize>(at_id);
                                    d.insert_temp(at_id, at);
                                    was.is_some_and(|w| w != at)
                                });
                                egui::ScrollArea::vertical().id_salt("composer_picks_scroll").max_height(256.0 - 8.0).show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                for (i, (pick, (ga, gb))) in items.iter().zip(laid).enumerate() {
                                    let sel = i == self.comp.pick_at % items.len();
                                    let PickShape { height, lead, .. } = pick_shape(pick);
                                    let (r, resp) = ui.allocate_exact_size(vec2(row_w, height), Sense::click());
                                    if sel && moved {
                                        resp.scroll_to_me(None);
                                    }
                                    let t = crate::ds::motion::tween(ui.ctx(), egui::Id::new(("composer_pick_hl", i)), if sel || resp.hovered() { 1.0 } else { 0.0 }, crate::ds::motion::COLOR_SECS, crate::ds::motion::EASE);
                                    if t > 0.0 {
                                        ui.painter().rect_filled(r, radius::LG, p.accent.gamma_multiply(t));
                                    }
                                    let x = r.left() + 8.0;
                                    let lead_rect = egui::Rect::from_min_size(pos2(x, r.center().y - lead / 2.0), Vec2::splat(lead));
                                    match pick.emoji {
                                        // w-6 text-lg (17)
                                        Some(e) => emoji::paint(ui, egui::Rect::from_center_size(lead_rect.center(), Vec2::splat(17.0)), e),
                                        // a room's mark (2xs, 16 px); a thread: message-circle 16 muted
                                        None if pick.room.is_some() => {
                                            let r16 = egui::Rect::from_center_size(lead_rect.center(), Vec2::splat(16.0));
                                            if pick.parent.is_some() {
                                                icons::paint(ui.painter(), r16, Icon::MessageCircle, 16.0, p.muted_fg);
                                            } else {
                                                crate::avatar::paint_room(ui.ctx(), ui.painter(), r16, &pick.label, 4.0, pick.room.as_deref().zip(pick.icon));
                                            }
                                        }
                                        // a channel bot: its own face, as its messages show it (web MentionOptions HookAvatar)
                                        None if pick.agent.is_some() && crate::mention::channel_bot(&pick.email) => {
                                            crate::mention::paint_bot_face(ui, lead_rect, &pick.email, 6.0);
                                        }
                                        // AgentMark xs: its kind's tile (Claude orange, Codex black…), a rounded square
                                        None if pick.agent.is_some() => {
                                            let kind = pick.agent.as_deref().unwrap_or("");
                                            let (glyph, bg, fg) = crate::theme::agent_glyph(kind, p);
                                            ui.painter().rect_filled(lead_rect, 6.0, bg);
                                            ui.painter().text(lead_rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(12.0), fg);
                                        }
                                        // Avatar xs circle, fallback "@": the solid tone of "@" (bg-brand text-brand-green-dark)
                                        None if pick.email.is_empty() => {
                                            ui.painter().circle_filled(lead_rect.center(), lead / 2.0, c.brand);
                                            ui.painter().text(lead_rect.center(), Align2::CENTER_CENTER, "@", font(500, 10.0), Color32::from_rgb(0x07, 0x40, 0x1a));
                                        }
                                        None => {
                                            crate::avatar::paint(ui.ctx(), ui.painter(), lead_rect, &pick.email);
                                        }
                                    }
                                    let tx = x + lead + 8.0;
                                    let aw = ga.size().x;
                                    ui.painter().galley(crate::ds::text_pos(tx, r.center().y, &ga), ga, p.foreground);
                                    if let Some(gb) = gb {
                                        if pick.parent.is_some() {
                                            // chevron-right 14, -mx-0.5 inside the gap-2
                                            icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(tx + aw + 6.0 + 7.0, r.center().y), Vec2::splat(14.0)), Icon::ChevronRight, 14.0, p.muted_fg);
                                        }
                                        let bx = tx + aw + pick_gap(pick.parent.is_some());
                                        ui.painter().galley(crate::ds::text_pos(bx, r.center().y, &gb), gb, p.muted_fg);
                                    }
                                    if i == 0 {
                                        self.hits.insert("pick_first".into(), r);
                                    }
                                    crate::parity::mark(ui, &format!("pick_{i}"), r);
                                    if resp.clicked() {
                                        chosen = Some(i);
                                    }
                                }
                                });
                            });
                            let rect = inner.response.rect;
                            self.hits.insert("picks_list".into(), rect);
                            let dark = crate::ds::is_dark(ui.ctx());
                            let shapes = crate::ds::elevation::outer(rect, radius::XL, &crate::ds::elevation::edge_raised(dark, c));
                            ui.painter().set(shadow, egui::Shape::Vec(shapes));
                        });
                        if let Some(i) = chosen {
                            let to = splice(&mut self.draft, *start, self.comp.caret, &items[i].insert);
                            self.comp.caret = to;
                            set_caret(&ctx, id, to);
                        }
                    }
                }
            });
        self.emoji_picker(&ctx, id, emoji_rect, p);
        self.poll_dialog(&ctx, p);
        self.orphan_review(&ctx, p);
    }

    /// "Criar votação" (the web's PollCreateDialog): "Nova votação", the question, the options (2 to 10, ✕ removes one,
    /// Enter in the last adds one), "Permitir várias respostas", Cancelar / Criar votação. It sends `poll.create`.
    fn poll_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(mut form) = self.comp.poll.take() else { return };
        let (mut create, mut cancel) = (false, false);
        let shown = crate::ds::dialog::Dialog::new("poll_dialog").title(tr("Nova votação")).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let w = ui.available_width();
            crate::ds::input::label(ui, tr("Pergunta (ex.: Qual cruzeiro?)"));
            let q = crate::ds::input::Input::new(&mut form.question).id(egui::Id::new("poll_question")).width(w).show(ui).response;
            if form.question.chars().count() > POLL_QUESTION_LIMIT {
                form.question = form.question.chars().take(POLL_QUESTION_LIMIT).collect();
            }
            if ui.memory(|m| m.focused().is_none()) {
                q.request_focus();
            }
            self.hits.insert("poll_question".into(), q.rect);
            let rule = |ui: &mut egui::Ui| {
                ui.add_space(16.0);
                let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
                ui.painter().rect_filled(r, 0.0, p.border);
                ui.add_space(16.0);
            };
            rule(ui);
            crate::ds::input::label(ui, tr("Opções"));
            let n = form.options.len();
            let mut remove = None;
            let mut add = false;
            for i in 0..n {
                if i > 0 {
                    ui.add_space(8.0);
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let hint = crate::i18n::trf("Opção {n}", &[("n", &(i + 1).to_string())]);
                    let o = crate::ds::input::Input::new(&mut form.options[i]).id(egui::Id::new(("poll_option", i))).hint(hint).width(w - 38.0).show(ui).response;
                    if o.has_focus() && ui.input(|inp| inp.key_pressed(Key::Enter) && inp.modifiers.is_none()) {
                        if i + 1 == n {
                            add = true;
                        } else {
                            ui.memory_mut(|m| m.request_focus(egui::Id::new(("poll_option", i + 1))));
                        }
                    }
                    let x = ui.add(
                        crate::ds::button::Button::icon(Icon::X, tr("Remover opção"))
                            .variant(crate::ds::button::Variant::Ghost)
                            .size(crate::ds::button::Size::Icon)
                            .color(p.muted_fg)
                            .enabled(n > POLL_MIN_OPTIONS),
                    );
                    if x.clicked() {
                        remove = Some(i);
                    }
                });
                if form.options[i].chars().count() > POLL_OPTION_LIMIT {
                    form.options[i] = form.options[i].chars().take(POLL_OPTION_LIMIT).collect();
                }
            }
            ui.add_space(8.0);
            let more = ui.add(
                crate::ds::button::Button::new(tr("Adicionar opção"))
                    .leading(Icon::Plus)
                    .variant(crate::ds::button::Variant::Ghost)
                    .size(crate::ds::button::Size::Sm)
                    .color(p.muted_fg)
                    .enabled(n < POLL_MAX_OPTIONS),
            );
            if (more.clicked() || add) && n < POLL_MAX_OPTIONS {
                form.options.push(String::new());
                ui.memory_mut(|m| m.request_focus(egui::Id::new(("poll_option", n))));
            }
            if let Some(i) = remove {
                form.options.remove(i);
            }
            rule(ui);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("Permitir várias respostas")).size(14.0).color(p.foreground));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (r, resp) = ui.allocate_exact_size(vec2(32.0, 18.0), Sense::click());
                    crate::people::switch(ui.painter(), r, form.multi, true, p);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        form.multi = !form.multi;
                    }
                });
            });
            if let Some(e) = &form.error {
                ui.add_space(16.0);
                ui.label(RichText::new(e).size(14.0).color(p.destructive));
            }
            ui.add_space(16.0);
            crate::ds::dialog::footer(ui, |ui| {
                let ok = ui.add(crate::ds::button::Button::new(tr("Criar votação")));
                self.hits.insert("poll_create".into(), ok.rect);
                create |= ok.clicked();
                cancel |= ui.add(crate::ds::button::Button::new(tr("Cancelar")).variant(crate::ds::button::Variant::Outline)).clicked();
            });
        });
        if shown.close || cancel {
            return;
        }
        if create {
            let question = form.question.trim().to_string();
            let options: Vec<String> = form.options.iter().map(|o| o.trim().to_string()).filter(|o| !o.is_empty()).collect();
            if question.is_empty() || options.len() < POLL_MIN_OPTIONS {
                form.error = Some(tr("Coloque pelo menos 2 opções.").into());
            } else {
                let thread = match &self.view {
                    View::Main => "main".to_string(),
                    View::Epic(e) => e.clone(),
                };
                self.act("poll.create", serde_json::json!({"thread": thread, "question": question, "options": options, "multi": form.multi}), None);
                return;
            }
        }
        self.comp.poll = Some(form);
    }

    /// OrphanDrafts.svelte: under the composer, when drafts of this room's removed threads are kept —
    /// `border-t p-2 text-sm text-muted-foreground`, "Rascunhos de conversas removidas: N" and one outline sm button
    /// "Revisar rascunho: <thread>" each, gap-2, wrapping.
    fn orphan_strip(&mut self, ui: &mut egui::Ui, p: &Palette) {
        // only against the room's own thread list: a cached or /mcp one may not have a new thread yet
        let Some(room) = self.room.as_ref().filter(|r| r.live.as_ref().is_some_and(|l| l.threads_known)) else { return };
        let threads: Vec<&str> = room.epics.iter().map(|e| e.id.as_str()).collect();
        let orphans = self.comp.orphans(&room.room_id, &threads);
        if orphans.is_empty() {
            return;
        }
        ui.add_space(8.0);
        let top = ui.cursor().top();
        ui.painter().hline(ui.max_rect().x_range(), top, Stroke::new(1.0, p.border));
        Frame::new().inner_margin(Margin::same(8)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                ui.label(RichText::new(format!("{}: {}", tr("Rascunhos de conversas removidas"), orphans.len())).size(14.0).color(p.muted_fg));
                for (thread, _) in &orphans {
                    let b = ui.add(crate::ds::button::Button::new(format!("{}: {thread}", tr("Revisar rascunho"))).variant(crate::ds::button::Variant::Outline).size(crate::ds::button::Size::Sm));
                    self.hits.entry("orphan_review".into()).or_insert(b.rect);
                    if b.clicked() {
                        self.comp.review = Some((thread.clone(), String::new()));
                    }
                }
            });
        });
    }

    /// "Revisar rascunho" (OrphanDrafts.svelte's Dialog): what the draft held, read-only (8 rows, "Rascunho original"),
    /// a line for the copy's outcome, then Copiar (outline) and Descartar rascunho (destructive). Nothing is sent.
    fn orphan_review(&mut self, ctx: &egui::Context, _p: &Palette) {
        let Some((thread, notice)) = self.comp.review.clone() else { return };
        let Some(room) = self.room_id.clone() else { return };
        // the room's threads not read yet: every draft would look orphaned (it waits)
        if !self.room.as_ref().and_then(|r| r.live.as_ref()).is_some_and(|l| l.threads_known) {
            return;
        }
        // the draft went (discarded elsewhere, or its thread came back): the dialog closes
        let threads: Vec<String> = self.room.as_ref().map(|r| r.epics.iter().map(|e| e.id.clone()).collect()).unwrap_or_default();
        let threads: Vec<&str> = threads.iter().map(String::as_str).collect();
        if !self.comp.orphans(&room, &threads).iter().any(|(t, _)| *t == thread) {
            self.comp.review = None;
            return;
        }
        let mut text = self.comp.review_text(&room, &thread);
        let (mut copy, mut discard) = (false, false);
        let shown = crate::ds::dialog::Dialog::new("orphan_review")
            .title(tr("Revisar rascunho"))
            .description(tr("A conversa original não está disponível. Copie ou descarte este rascunho local. Nada será enviado ou movido. Descartar não desfaz um upload ou uma mensagem já enviada."))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 20.0;
                // read-only: what is typed into it is thrown away each frame
                crate::ds::input::Input::area(&mut text).id(egui::Id::new("orphan_text")).rows(8).width(ui.available_width()).show(ui);
                if !notice.is_empty() {
                    ui.label(RichText::new(&notice).size(14.0).color(crate::ds::colors(ui.ctx()).muted_foreground));
                }
                crate::ds::dialog::footer(ui, |ui| {
                    discard = ui.add(crate::ds::button::Button::new(tr("Descartar rascunho")).variant(crate::ds::button::Variant::Destructive)).clicked();
                    copy = ui.add(crate::ds::button::Button::new(tr("Copiar")).variant(crate::ds::button::Variant::Outline)).clicked();
                });
            });
        if copy {
            ctx.copy_text(self.comp.review_text(&room, &thread));
            self.comp.review = Some((thread.clone(), tr("Copiado").into()));
        }
        if discard {
            self.comp.discard(&room, &thread);
            self.comp.review = None;
        } else if shown.close {
            self.comp.review = None;
        }
    }

    /// The passages an app quoted (ComposerForm `data-composer-quotes`): `px-2 pt-2 gap-1.5` above the row, one chip
    /// each, like a reference in Notion: a quote icon, the label on one line (cut with …), a round × "Remover trecho";
    /// hovering the chip shows the passage.
    fn quotes(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let mut remove = None;
        Frame::new().inner_margin(Margin { left: 8, right: 8, top: 8, bottom: 0 }).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                let max = ui.available_width();
                for (i, q) in self.comp.quotes.iter().enumerate() {
                    let mut job = egui::text::LayoutJob::simple_singleline(q.label.clone(), FontId::proportional(13.0), p.foreground);
                    job.wrap = egui::text::TextWrapping::truncate_at_width((max - 58.0).max(40.0));
                    let label = ui.painter().layout_job(job);
                    let (r, chip) = ui.allocate_exact_size(vec2(8.0 + 12.0 + 6.0 + label.size().x + 4.0 + 20.0 + 3.0, 26.0), Sense::hover());
                    ui.painter().rect(r, radius::FULL, p.background, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                    icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), Vec2::splat(12.0)), Icon::TextQuote, 12.0, p.muted_fg);
                    ui.painter().galley(pos2(r.left() + 26.0, r.center().y - label.size().y / 2.0), label, p.foreground);
                    let x = egui::Rect::from_center_size(pos2(r.right() - 13.0, r.center().y), Vec2::splat(20.0));
                    let xr = ui.interact(x, egui::Id::new(("unquote", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tr("Remover trecho"));
                    if xr.hovered() {
                        ui.painter().circle_filled(x.center(), 10.0, p.accent);
                    }
                    icons::paint(ui.painter(), x, Icon::X, 12.0, p.muted_fg);
                    if xr.clicked() {
                        remove = Some(i);
                    }
                    if !xr.hovered() {
                        let _ = chip.ds_tooltip(q.text.chars().take(400).collect::<String>());
                    }
                    self.hits.entry("composer_quote".into()).or_insert(r);
                }
            });
        });
        if let Some(i) = remove {
            self.comp.quotes.remove(i);
        }
    }

    /// The attachments (AttachmentCards.svelte): `px-2 pt-2 gap-2` above the row, one 128 px card each (rounded-control
    /// bg-card p-2 shadow-edge, gap-1): an image's 80 px preview (rounded-sm, cover) or a file icon, the name (text-xs,
    /// wrapping), its status (muted), and a 24 px round × at the top right (bg-card shadow-edge).
    fn chips(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let (mut remove, mut retry) = (None, None);
        let (c, dark) = (crate::ds::colors(ui.ctx()), crate::ds::is_dark(ui.ctx()));
        // the box's 1 px ring is in its frame's size, so 7 is the web's 8
        Frame::new().inner_margin(Margin { left: 7, right: 7, top: 7, bottom: 0 }).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for f in &self.comp.files {
                    let text_w = 112.0;
                    let name = ui.painter().layout(f.name.clone(), FontId::proportional(14.0), p.foreground, text_w);
                    // role=status text-muted-foreground, an error's words too (composerError); the app's 14 px
                    let status = match &f.state {
                        Up::Uploading => tr("Enviando…").to_string(),
                        Up::Ready(_) => tr("Pronto").to_string(),
                        Up::Failed(e) => crate::outbox::upload_error_text(e),
                    };
                    let sc = p.muted_fg;
                    let status = ui.painter().layout(status, FontId::proportional(14.0), sc, text_w);
                    let lead = if f.thumb.is_some() { 80.0 } else { 16.0 };
                    // after an error, Button sm outline "Tentar novamente" (gap-1, the card's width)
                    let can_retry = matches!(f.state, Up::Failed(_)) && f.source.is_some();
                    let again_h = if can_retry { 4.0 + crate::ds::button::Size::Sm.height() } else { 0.0 };
                    let h = 8.0 + lead + 4.0 + name.size().y + 4.0 + status.size().y + again_h + 8.0;
                    let (r, _) = ui.allocate_exact_size(vec2(128.0, h), Sense::hover());
                    crate::ds::elevation::paint_outer(ui.painter(), r, radius::CONTROL, &crate::ds::elevation::edge(dark, c));
                    ui.painter().rect_filled(r, radius::CONTROL, p.card);
                    let mut y = r.top() + 8.0;
                    match &f.thumb {
                        Some(t) => {
                            let img = egui::Rect::from_min_size(pos2(r.left() + 8.0, y), vec2(112.0, 80.0));
                            let s = t.size_vec2();
                            // object-cover: crop the longer side
                            let (u, v) = if s.x / s.y > 112.0 / 80.0 { ((112.0 / 80.0) * s.y / s.x, 1.0) } else { (1.0, (80.0 / 112.0) * s.x / s.y) };
                            let uv = egui::Rect::from_center_size(pos2(0.5, 0.5), vec2(u, v));
                            egui::Image::from_texture(t).uv(uv).corner_radius(radius::SM).paint_at(ui, img);
                        }
                        None => icons::paint(ui.painter(), egui::Rect::from_min_size(pos2(r.left() + 8.0, y), Vec2::splat(16.0)), Icon::Doc, 16.0, p.foreground),
                    }
                    y += lead + 4.0;
                    let nh = name.size().y;
                    ui.painter().galley(pos2(r.left() + 8.0, y), name, p.foreground);
                    let sh = status.size().y;
                    ui.painter().galley(pos2(r.left() + 8.0, y + nh + 4.0), status, sc);
                    if can_retry {
                        // Button sm outline, rounded-full, the card's inner width (112 px): its label is wider and
                        // spills past it centred, as the web's does (an egui Button would grow to the label)
                        let at = egui::Rect::from_min_size(pos2(r.left() + 8.0, y + nh + 4.0 + sh + 4.0), vec2(112.0, crate::ds::button::Size::Sm.height()));
                        let b = ui.interact(at, egui::Id::new(("attach_retry", f.id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        ui.painter().rect(at, radius::FULL, if b.hovered() { p.accent } else { p.card }, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                        ui.painter().text(at.center(), Align2::CENTER_CENTER, tr("Tentar novamente"), crate::ds::font(14.0, crate::ds::weight::MEDIUM), p.foreground);
                        self.hits.entry("attachment_retry".into()).or_insert(at);
                        if b.clicked() {
                            retry = Some(f.id);
                        }
                    }
                    // IconButton icon-xs: absolute right-1 top-1, rounded-full bg-card shadow-edge
                    let x = egui::Rect::from_min_size(pos2(r.right() - 4.0 - 24.0, r.top() + 4.0), Vec2::splat(24.0));
                    let xr = ui.interact(x, egui::Id::new(("unattach", f.id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tr("Remover anexo"));
                    crate::ds::elevation::paint_outer(ui.painter(), x, 12.0, &crate::ds::elevation::edge(dark, c));
                    ui.painter().circle_filled(x.center(), 12.0, if xr.hovered() { p.accent } else { p.card });
                    icons::paint(ui.painter(), x, Icon::X, 14.0, p.foreground);
                    if xr.clicked() {
                        remove = Some(f.id);
                    }
                    self.hits.entry("attachment".into()).or_insert(r);
                }
            });
        });
        if let Some(id) = remove {
            self.comp.files.retain(|f| f.id != id);
        }
        if let Some(id) = retry {
            self.comp.retry_upload(&self.nav.jobs, id);
        }
    }

    /// A Markdown shortcut or a URL pasted over the selection (mdkeys.rs), before the field reads the events: the
    /// text changes and the selection lands where the web's does. The field shows a view of the draft (a link to this
    /// app as its chip): the selection is mapped to the draft and back.
    fn markdown_keys(&mut self, ctx: &egui::Context, id: egui::Id) {
        let Some(st) = egui::TextEdit::load_state(ctx, id) else { return };
        let Some(r) = st.cursor.char_range() else { return };
        let (_, tokens) = view_of(&self.draft, &field_links(&self.draft));
        let (a, b) = (to_stored(&tokens, r.secondary.index.0), to_stored(&tokens, r.primary.index.0));
        let mut edit: Option<Option<mdkeys::MarkEdit>> = None;
        let draft = &self.draft;
        ctx.input_mut(|i| {
            let mods = i.modifiers;
            i.events.retain(|e| {
                if edit.is_some() {
                    return true;
                }
                match e {
                    // egui-winit turns ⌘X into Cut before any key event, Shift or not: ⌘⇧X is the strikethrough
                    egui::Event::Cut if mods.command && mods.shift && !mods.alt => {
                        edit = Some(mdkeys::apply(mdkeys::Shortcut::Mark("~~"), draft, a, b));
                        false
                    }
                    egui::Event::Key { key, physical_key, pressed: true, modifiers, .. } => match mdkeys::shortcut_for(*key, *physical_key, *modifiers) {
                        Some(s) => {
                            edit = Some(mdkeys::apply(s, draft, a, b));
                            false
                        }
                        None => true,
                    },
                    egui::Event::Paste(text) if a != b => match mdkeys::link_edit(draft, a, b, text) {
                        Some(e) => {
                            edit = Some(Some(e));
                            false
                        }
                        None => true,
                    },
                    _ => true,
                }
            })
        });
        let Some(Some(e)) = edit else { return };
        self.format_edit(ctx, id, e);
    }

    /// A button of the formatting bar: its shortcut on the field's selection (kept while the press took the focus).
    fn format(&mut self, ctx: &egui::Context, id: egui::Id, s: mdkeys::Shortcut) {
        let Some(r) = egui::TextEdit::load_state(ctx, id).and_then(|st| st.cursor.char_range()) else { return };
        let (_, tokens) = view_of(&self.draft, &field_links(&self.draft));
        let (a, b) = (to_stored(&tokens, r.secondary.index.0), to_stored(&tokens, r.primary.index.0));
        if let Some(e) = mdkeys::apply(s, &self.draft, a, b) {
            self.format_edit(ctx, id, e);
        }
    }

    /// `e` made on the draft; the selection where it says, through the field's view.
    fn format_edit(&mut self, ctx: &egui::Context, id: egui::Id, e: mdkeys::MarkEdit) {
        self.draft = mdkeys::edited(&self.draft, &e);
        let (s0, s1) = e.selection;
        let (view, tokens) = view_of(&self.draft, &field_links(&self.draft));
        select(ctx, id, to_view(&tokens, s0), to_view(&tokens, s1));
        // the field's "changed from outside" check would put the caret back: this edit placed it
        (self.comp.last_draft, self.comp.last_view) = (self.draft.clone(), view);
        self.comp.caret = s1;
        self.comp.closed_for = None;
    }

    /// The composer's emoji picker (`emoji_popover` over the 🙂); a pick goes in at the caret.
    fn emoji_picker(&mut self, ctx: &egui::Context, field: egui::Id, anchor: egui::Rect, p: &Palette) {
        let Some(mut query) = self.comp.picker.take() else { return };
        let (pick, dismissed) = emoji_popover(ctx, "emoji_picker", anchor, &mut query, p, &mut self.hits);
        let shown = Dismissed { dismissed };
        match pick {
            Some(e) => {
                let at = self.comp.caret.min(self.draft.chars().count());
                let to = splice(&mut self.draft, at, at, e);
                self.comp.caret = to;
                set_caret(ctx, field, to);
            }
            None if !shown.dismissed => self.comp.picker = Some(query),
            None => {}
        }
    }
}

struct Dismissed {
    dismissed: bool,
}

/// The jump bar's icons, in `emoji::CATEGORIES`' order (web emojiCatalog.ts EMOJI_CATEGORIES); Recentes has the clock.
const CATEGORY_ICONS: [Icon; 9] = [Icon::Smile, Icon::User, Icon::Feather, Icon::ShoppingCart, Icon::Trophy, Icon::Plane, Icon::Lightbulb, Icon::Heart, Icon::Flag];

/// Emojis per grid row, a row's height (h-9) and a title's (h-7).
const GRID_COLUMNS: usize = 8;
const GRID_ROW: f32 = 36.0;
const GRID_TITLE: f32 = 28.0;
/// `h-72`.
const GRID_H: f32 = 288.0;

/// A part of the picker's grid: Recentes or a category under its title, or a search's results (no title).
struct Section {
    icon: Icon,
    title: &'static str,
    items: Vec<&'static emoji::Item>,
    /// Where it starts in the grid.
    top: f32,
}

impl Section {
    fn title_h(&self) -> f32 {
        if self.title.is_empty() { 0.0 } else { GRID_TITLE }
    }

    fn height(&self) -> f32 {
        self.title_h() + self.items.len().div_ceil(GRID_COLUMNS) as f32 * GRID_ROW
    }
}

/// What the grid lists for `query`: the matches, or Recentes (when there are any) then each category.
fn sections(query: &str, recent: Vec<&'static emoji::Item>) -> Vec<Section> {
    let found = emoji::picks(query);
    let mut out = if !query.trim().is_empty() {
        vec![Section { icon: Icon::Search, title: "", items: found, top: 0.0 }]
    } else {
        let mut all = vec![Section { icon: Icon::Clock, title: "Recentes", items: recent, top: 0.0 }];
        for (g, (_, title)) in emoji::CATEGORIES.iter().enumerate() {
            all.push(Section { icon: CATEGORY_ICONS[g], title, items: found.iter().copied().filter(|i| i.group == g).collect(), top: 0.0 });
        }
        all
    };
    out.retain(|s| !s.items.is_empty());
    let mut top = 0.0;
    for s in &mut out {
        s.top = top;
        top += s.height();
    }
    out
}

/// The section whose button the jump bar lights: the last one that starts at or above the grid's top.
fn active_section(sections: &[Section], scroll: f32) -> usize {
    sections.iter().rposition(|s| s.top <= scroll + 1.0).unwrap_or(0)
}

/// Where an arrow goes from the emoji `at` (section, index) (EmojiGrid `arrows`): left and right along all of them, up
/// and down by row, also across sections. `None` up from the first row: back to the search. At an end it stays.
fn grid_step(counts: &[usize], at: (usize, usize), key: Key) -> Option<(usize, usize)> {
    let (s, i) = at;
    let (row, col) = (i / GRID_COLUMNS, i % GRID_COLUMNS);
    // the row's cell at `col`, or its last one
    let cell = |s: usize, row: usize| (s, (row * GRID_COLUMNS + col).min(counts[s] - 1));
    match key {
        Key::ArrowRight if i + 1 < counts[s] => Some((s, i + 1)),
        Key::ArrowRight if s + 1 < counts.len() => Some((s + 1, 0)),
        Key::ArrowLeft if i > 0 => Some((s, i - 1)),
        Key::ArrowLeft if s > 0 => Some((s - 1, counts[s - 1] - 1)),
        Key::ArrowDown if (row + 1) * GRID_COLUMNS < counts[s] => Some(cell(s, row + 1)),
        Key::ArrowDown if s + 1 < counts.len() => Some(cell(s + 1, 0)),
        Key::ArrowUp if row > 0 => Some(cell(s, row - 1)),
        Key::ArrowUp if s > 0 => Some(cell(s - 1, (counts[s - 1] - 1) / GRID_COLUMNS)),
        Key::ArrowUp => None,
        _ => Some(at),
    }
}

/// A picker's grid between frames: the pass it was last drawn in (a gap: it just opened), the search it showed, how far
/// it is scrolled and where it goes next.
#[derive(Clone, Default)]
struct GridState {
    pass: u64,
    query: String,
    scroll: f32,
    jump: Option<f32>,
}

/// The web's EmojiPicker on a computer (EmojiPicker + EmojiGrid): a popover over the button that opened it (side top,
/// align end, 6 away), w-88 p-3 gap-2: the search (the DS Input), the jump bar (a button per category, the one at the
/// grid's top lit; not while searching), then Recentes and every emoji of the web's catalog (`emoji::catalog`) by
/// category under its sticky name, 8 per h-9 row, in an h-72 scroll. A search lists the matches, best first. Enter picks
/// the first emoji listed; ↓ goes into the grid, where the arrows move and Enter picks. A pick is remembered
/// (`emoji::remember`), but not in a message's edit box (`edit_emoji`), whose picker has no Recentes, as the web's.
/// Returns the pick and whether Esc or a click outside closed it; `hits["{key}_popover"]` is the popover's rect.
pub(crate) fn emoji_popover(ctx: &egui::Context, key: &str, anchor: egui::Rect, query: &mut String, p: &Palette, hits: &mut HashMap<String, egui::Rect>) -> (Option<&'static str>, bool) {
    let mut pick: Option<&'static str> = None;
    // w-88 less its 1 px border and p-3
    let inner_w = 352.0 - 2.0 * 13.0;
    let keeps_recent = key != "edit_emoji";
    let state_id = egui::Id::new((key, "grid_state"));
    let mut st = ctx.data(|d| d.get_temp::<GridState>(state_id)).unwrap_or_default();
    let pass = ctx.cumulative_pass_nr();
    let opened = st.pass + 1 < pass || st.pass == 0;
    if opened {
        st = GridState { jump: Some(0.0), ..Default::default() };
    }
    let shown = crate::ds::popover::Popover::new(egui::Id::new(key), anchor)
        .side(Side::Top, 6.0)
        .align(crate::ds::float::Align::End)
        .width(Some(352.0))
        .pad(Vec2::splat(13.0))
        .show(ctx, |ui| {
            ui.set_width(inner_w);
            ui.spacing_mut().item_spacing.y = 8.0;
            let search_id = egui::Id::new((key, "search"));
            let search = crate::ds::input::Input::new(query).id(search_id).hint(tr("Buscar emoji…")).width(inner_w).show(ui).response;
            // the keyboard goes to the search when it opens, and comes back to an empty one nobody else took it from
            if opened || (query.is_empty() && ui.ctx().memory(|m| m.focused().is_none())) {
                search.request_focus();
            }
            hits.insert(format!("{key}_search"), search.rect);
            if st.query != *query {
                (st.query, st.jump) = (query.clone(), Some(0.0));
            }
            let sections = sections(query, if keeps_recent { emoji::recent() } else { vec![] });
            let counts: Vec<usize> = sections.iter().map(|s| s.items.len()).collect();
            // egui takes the focus from a one-line field in the very frame of its Enter: `lost_focus`, not only `has_focus`.
            // The key is used up: nothing under the picker acts on it
            if (search.has_focus() || search.lost_focus()) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter)) {
                pick = sections.first().map(|s| s.items[0].emoji.as_str());
                if pick.is_none() {
                    search.request_focus();
                }
            }
            let searching = !query.trim().is_empty();
            let bar = (!searching).then(|| ui.allocate_exact_size(vec2(inner_w, 28.0), Sense::hover()).0);
            if sections.is_empty() {
                // py-6 text-sm, at the grid's top
                let (r, _) = ui.allocate_exact_size(vec2(inner_w, GRID_H), Sense::hover());
                let format = egui::TextFormat { line_height: Some(20.0), ..egui::TextFormat::simple(crate::ds::body(crate::ds::weight::REGULAR), p.muted_fg) };
                let text = ui.painter().layout_job(egui::text::LayoutJob::single_section(tr("Nenhum emoji encontrado").into(), format));
                ui.painter().galley(crate::ds::text_pos(r.center().x - text.size().x / 2.0, r.top() + 24.0 + 10.0, &text), text, p.muted_fg);
                return;
            }
            let cell_id = |(s, i): (usize, usize)| egui::Id::new((key, "cell", s, i));
            // the arrows
            let focused = ui.ctx().memory(|m| m.focused());
            let pressed = [Key::ArrowDown, Key::ArrowUp, Key::ArrowLeft, Key::ArrowRight].into_iter().find(|k| ui.input(|i| i.key_pressed(*k) && i.modifiers.is_none()));
            let at = focused.and_then(|f| counts.iter().enumerate().find_map(|(s, n)| (0..*n).find(|i| cell_id((s, *i)) == f).map(|i| (s, i))));
            if pressed.is_some() && (at.is_some() || search.has_focus()) {
                // they are the grid's: egui's own walk between widgets would go one more step
                ui.ctx().memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            }
            let to = match (pressed, at) {
                (Some(Key::ArrowDown), None) if search.has_focus() => Some((0, 0)),
                (Some(k), Some(at)) => match grid_step(&counts, at, k) {
                    Some(to) => Some(to),
                    None => {
                        search.request_focus();
                        None
                    }
                },
                _ => None,
            };
            if let Some((s, i)) = to {
                ui.ctx().memory_mut(|m| m.request_focus(cell_id((s, i))));
                // in view, clear of the sticky title (scroll-mt-7)
                let y = sections[s].top + sections[s].title_h() + (i / GRID_COLUMNS) as f32 * GRID_ROW;
                if y - sections[s].title_h() < st.scroll {
                    st.jump = Some(y - sections[s].title_h());
                } else if y + GRID_ROW > st.scroll + GRID_H {
                    st.jump = Some(y + GRID_ROW - GRID_H);
                }
            }
            let english = crate::i18n::english();
            let ring = crate::ds::colors(ui.ctx()).ring;
            let keyboard = crate::ds::elevation::keyboard_focus(ui.ctx());
            let total: f32 = sections.iter().map(Section::height).sum();
            let cell_w = inner_w / GRID_COLUMNS as f32;
            let mut area = egui::ScrollArea::vertical().id_salt((key, "grid")).max_height(GRID_H).min_scrolled_height(GRID_H).auto_shrink(false);
            if let Some(y) = st.jump.take() {
                area = area.vertical_scroll_offset(y);
            }
            let grid = area.show_viewport(ui, |ui, view| {
                // only what is in view is laid out (~1900 emojis)
                let (all, _) = ui.allocate_exact_size(vec2(inner_w, total), Sense::hover());
                let mut first = true;
                for (s, section) in sections.iter().enumerate() {
                    if section.top > view.max.y || section.top + section.height() < view.min.y {
                        first = false;
                        continue;
                    }
                    let cells = section.top + section.title_h();
                    for (row, items) in section.items.chunks(GRID_COLUMNS).enumerate() {
                        let y = cells + row as f32 * GRID_ROW;
                        if y > view.max.y || y + GRID_ROW < view.min.y {
                            first = false;
                            continue;
                        }
                        for (col, item) in items.iter().enumerate() {
                            let r = egui::Rect::from_min_size(all.min + vec2(col as f32 * cell_w, y), vec2(cell_w, GRID_ROW));
                            let resp = ui.interact(r, cell_id((s, row * GRID_COLUMNS + col)), Sense::click());
                            let on = resp.hovered() || resp.has_focus();
                            let t = crate::ds::motion::tween(ui.ctx(), resp.id.with("hl"), if on { 1.0 } else { 0.0 }, crate::ds::motion::COLOR_SECS, crate::ds::motion::EASE);
                            if t > 0.0 {
                                ui.painter().rect_filled(r, radius::MD, p.accent.gamma_multiply(t));
                            }
                            if resp.has_focus() && keyboard {
                                ui.painter().rect_stroke(r, radius::MD, Stroke::new(2.0, ring), egui::StrokeKind::Inside);
                            }
                            emoji::paint(ui, egui::Rect::from_center_size(r.center(), Vec2::splat(20.0)), &item.emoji);
                            if std::mem::take(&mut first) {
                                hits.insert("emoji_first".into(), r);
                            }
                            let name = if english { &item.en } else { &item.pt };
                            let tip = match item.codes.first() {
                                Some(code) => format!("{name} :{code}:"),
                                None => name.clone(),
                            };
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tip).clicked() {
                                pick = Some(item.emoji.as_str());
                            }
                        }
                    }
                    if !section.title.is_empty() {
                        // sticky top-0 bg-popover, inside its section; over the cells, and a click on it is not theirs
                        let y = view.min.y.max(section.top).min(section.top + section.height() - GRID_TITLE);
                        let r = egui::Rect::from_min_size(all.min + vec2(0.0, y), vec2(inner_w, GRID_TITLE));
                        ui.interact(r, egui::Id::new((key, "title", s)), Sense::click());
                        ui.painter().rect_filled(r, 0.0, p.popover);
                        let xs = crate::ds::text::XS;
                        let format = egui::TextFormat { line_height: Some(xs.line_height), ..egui::TextFormat::simple(crate::ds::font(xs.size, crate::ds::weight::MEDIUM), p.muted_fg) };
                        let text = ui.painter().layout_job(egui::text::LayoutJob::single_section(tr(section.title).into(), format));
                        ui.painter().galley(crate::ds::text_pos(r.left() + 4.0, r.center().y, &text), text, p.muted_fg);
                        hits.insert(format!("emoji_title_{s}"), r);
                    }
                }
            });
            st.scroll = grid.state.offset.y;
            hits.insert("emoji_grid".into(), grid.inner_rect);
            if let Some(bar) = bar {
                // flex justify-between, IconButton (icon-sm); aria-pressed: bg-accent text-foreground
                let active = active_section(&sections, st.scroll);
                let step = if sections.len() > 1 { (inner_w - 28.0) / (sections.len() - 1) as f32 } else { 0.0 };
                for (s, section) in sections.iter().enumerate() {
                    let r = egui::Rect::from_min_size(bar.min + vec2(s as f32 * step, 0.0), Vec2::splat(28.0));
                    let b = crate::ds::button::Button::icon(section.icon, tr(section.title)).id(egui::Id::new((key, "jump", s))).color(p.muted_fg).hover(p.accent, p.foreground);
                    let b = if s == active { b.pin(crate::ds::button::Pin::Hover) } else { b };
                    let mut at = ui.new_child(egui::UiBuilder::new().max_rect(r));
                    if at.add(b).clicked() {
                        st.jump = Some(section.top);
                        ui.ctx().request_repaint();
                    }
                    hits.insert(format!("emoji_jump_{s}"), r);
                }
            }
        });
    hits.insert(format!("{key}_popover"), shown.rect);
    st.pass = pass;
    ctx.data_mut(|d| d.insert_temp(state_id, st));
    if let Some(e) = pick.filter(|_| keeps_recent) {
        emoji::remember(e);
    }
    (pick, shown.dismissed)
}

/// Sends a file to the room as the person; the answer comes back as `Ev::Uploaded(id, …)`. `bytes` is shared with
/// the card's copy for "Tentar novamente", not copied.
fn upload(jobs: &jobs::Jobs, id: u64, room: &str, name: String, mime: &'static str, bytes: bytes::Bytes) {
    let room = room.to_string();
    jobs.write(Job::Upload(id), jobs::origin(), move |p| p.upload(&room, &name, mime, bytes));
}

/// The files copied in Finder / Explorer (a paste of them attaches them, as the web's clipboardData.files).
fn clipboard_files() -> Vec<std::path::PathBuf> {
    arboard::Clipboard::new().ok().and_then(|mut c| c.get().file_list().ok()).unwrap_or_default()
}

/// The formatting bar over the selection (no such bar on the web, whose field only lists the shortcuts: Rafael's
/// design): the DS popover, compact (`p-1`, the content's width), 8 above the selection's first line, with the DS
/// IconButtons (ghost, icon-sm) in two groups split by a 1 px `border` rule; each one's tooltip is its label and its
/// shortcut's keys. Returns the button clicked and whether the pointer is on the bar.
fn format_bar(ctx: &egui::Context, at: egui::Rect, hits: &mut crate::Hits) -> (Option<mdkeys::Shortcut>, bool) {
    let c = crate::ds::colors(ctx);
    let mut pick = None;
    let shown = crate::ds::popover::Popover::new(egui::Id::new("format_bar"), at)
        .side(crate::ds::float::Side::Top, 8.0)
        .width(None)
        .pad(vec2(4.0, 4.0))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (g, group) in mdkeys::toolbar().into_iter().enumerate() {
                    if g > 0 {
                        // shrink-0 w-px h-4 bg-border, mx-1
                        let (r, _) = ui.allocate_exact_size(vec2(9.0, 28.0), Sense::hover());
                        ui.painter().vline(r.center().x, egui::Rangef::new(r.center().y - 8.0, r.center().y + 8.0), Stroke::new(1.0, c.border));
                    }
                    for (s, label, keys) in group {
                        let icon = match s {
                            mdkeys::Shortcut::Mark("**") => Icon::Bold,
                            mdkeys::Shortcut::Mark("_") => Icon::Italic,
                            mdkeys::Shortcut::Mark("__") => Icon::Underline,
                            mdkeys::Shortcut::Mark("~~") => Icon::Strikethrough,
                            mdkeys::Shortcut::Mark(_) => Icon::Code,
                            mdkeys::Shortcut::Quote => Icon::TextQuote,
                            mdkeys::Shortcut::CodeBlock => Icon::SquareCode,
                            mdkeys::Shortcut::Link => Icon::Link,
                        };
                        let b = crate::ds::button::Button::icon(icon, tr(label)).tip(crate::ds::tooltip::Tip::new(tr(label)).keys(keys)).show(ui);
                        hits.insert(format!("format_{}", label.to_lowercase()), b.rect);
                        if b.clicked() {
                            pick = Some(s);
                        }
                    }
                }
            });
        });
    hits.insert("format_bar".into(), shown.rect);
    let hover = ctx.input(|i| i.pointer.hover_pos().is_some_and(|p| shown.rect.contains(p)) || (i.pointer.any_down() && i.pointer.press_origin().is_some_and(|p| shown.rect.contains(p))));
    (pick, hover)
}

/// The field's lines: the web's `leading-5`, under the app's 14 px body text (Rafael's rule; the web's is 15).
const FIELD_LINE: f32 = 20.0;
/// `max-h-64`: past it the field scrolls inside.
const FIELD_MAX: f32 = 256.0;
/// The selection of a web page on macOS (no `::selection` of the web's): sky blue at 60 %, the same in both themes.
const SELECTION: Color32 = Color32::from_rgba_unmultiplied_const(128, 188, 254, 153);

/// COMPOSER_ROW's `flex items-end gap-0.5`: what `add` draws left to right, each on the row's bottom edge; the row is
/// `field_h` tall (the field's, up to `FIELD_MAX`).
fn field_row<R>(ui: &mut egui::Ui, field_h: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    let size = vec2(ui.available_width(), field_h.min(FIELD_MAX));
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Max), |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        add(ui)
    })
}

fn field_type(font: FontId, color: Color32) -> egui::TextFormat {
    egui::TextFormat { line_height: Some(FIELD_LINE), ..egui::TextFormat::simple(font, color) }
}

/// A suggestion's row: `min-h-8 py-1.5` around what it holds, so its height follows its lead.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PickShape {
    height: f32,
    /// The slot of its face, room mark or emoji.
    lead: f32,
    min_w: f32,
}

fn pick_shape(pick: &Pick) -> PickShape {
    match pick {
        // the emoji's text-lg line (26)
        Pick { emoji: Some(_), .. } => PickShape { height: 38.0, lead: 24.0, min_w: 0.0 },
        // a size-4 mark beside a 20 px line; min-w-56
        Pick { room: Some(_), .. } => PickShape { height: 32.0, lead: 16.0, min_w: 224.0 },
        // Avatar xs (24)
        _ => PickShape { height: 36.0, lead: 24.0, min_w: 0.0 },
    }
}

/// Between a row's two texts: gap-2, or the thread's chevron (14, `-mx-0.5` in the gaps).
fn pick_gap(chevron: bool) -> f32 {
    if chevron { 6.0 + 14.0 + 6.0 } else { 8.0 }
}

/// The widths of a row's two texts in `room` px, given what each wants. A thread's room gives way first, down to 48
/// (`min-w-12 shrink-[999]`), then its title; a person's name keeps up to two thirds and the hint takes the rest.
fn share(a: f32, b: f32, room: f32, thread: bool) -> (f32, f32) {
    let room = room - pick_gap(thread);
    // a hair more than the text: laid out at exactly its width it could wrap
    let (a, b) = (a.ceil(), b.ceil());
    if a + b <= room {
        return (a, b);
    }
    let first = if thread { (room - b).max(48.0).min(a) } else { (room - b).max(room * 0.65).min(a) };
    (first, (room - first).max(20.0).min(b))
}

/// The field's look of `range` under the Markdown pieces that hold it (md::field_marks): a typed mark muted, its text
/// bold, italic, underlined, struck, monospace on muted, a link's label in the link colour, a quote muted.
fn field_format(md: &[(Range<usize>, crate::md::FieldMark)], range: Range<usize>, plain: &egui::TextFormat, font: &FontId, p: &Palette) -> egui::TextFormat {
    use crate::md::FieldMark;
    let mut f = plain.clone();
    let size = font.size;
    let (mut bold, mut italic) = (false, false);
    for (_, m) in md.iter().filter(|(r, _)| r.start <= range.start && range.end <= r.end) {
        match m {
            FieldMark::Marker => f.color = p.muted_fg,
            FieldMark::Bold => bold = true,
            FieldMark::Italic => italic = true,
            FieldMark::Underline => f.underline = Stroke::new(1.0, f.color),
            FieldMark::Strike => f.strikethrough = Stroke::new(1.0, f.color),
            // monospace; no chip: the field is already bg-muted
            FieldMark::Code => f.font_id = FontId::monospace(size),
            FieldMark::Link => f.color = p.link,
            FieldMark::Quote => f.color = p.muted_fg,
        }
    }
    // a mark's own characters stay muted over whatever holds them
    if md.iter().any(|(r, m)| *m == FieldMark::Marker && r.start <= range.start && range.end <= r.end) {
        f.color = p.muted_fg;
    }
    if f.font_id.family != egui::FontFamily::Monospace {
        if italic {
            f.font_id = crate::ds::italic(size);
        } else if bold {
            f.font_id = crate::md::bold(size);
        }
    }
    for s in [&mut f.underline, &mut f.strikethrough] {
        if s.width > 0.0 {
            s.color = f.color;
        }
    }
    f
}

/// The clipboard's image as PNG, when it holds an image and no text (text pastes into the field as usual).
#[cfg(any(target_os = "macos", windows))]
fn clipboard_png() -> Option<Vec<u8>> {
    let mut c = arboard::Clipboard::new().ok()?;
    if c.get_text().is_ok_and(|t| !t.is_empty()) {
        return None;
    }
    let img = c.get_image().ok()?;
    let rgba = image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())?;
    let mut out = std::io::Cursor::new(vec![]);
    rgba.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

#[cfg(test)]
mod tests {

    /// The picker's search: what you type and Enter, through egui itself (the field loses its focus on that Enter).
    #[test]
    fn enter_in_the_emoji_search_picks_the_first_match() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut query = String::new();
        let mut frame = |events: Vec<egui::Event>| {
            let mut pick = None;
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 800.0))), events, focused: true, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let anchor = egui::Rect::from_min_size(pos2(500.0, 600.0), vec2(32.0, 32.0));
                pick = emoji_popover(ui.ctx(), "test_picker", anchor, &mut query, crate::theme::of(ui.ctx()), &mut HashMap::new()).0;
            });
            out.textures_delta.clear();
            pick
        };
        let enter = || vec![egui::Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }];
        for _ in 0..3 {
            assert_eq!(frame(vec![]), None);
        }
        assert_eq!(frame(vec![egui::Event::Text("tada".into())]), None);
        assert_eq!(frame(enter()), Some("🎉"));
    }

    #[test]
    fn quotes_go_before_the_typed_text() {
        let mut c = Composer::default();
        let q = |label: &str, text: &str| Quote { label: label.into(), text: text.into() };
        assert_eq!(c.composed("  oi "), "oi");
        c.quote(q("§1", "> um\n"));
        c.quote(q("§1 de novo", "> um\n")); // the same passage once
        c.quote(q("§2", "> dois"));
        assert_eq!(c.quotes.len(), 2);
        assert_eq!(c.composed("muda isso"), "> um\n\n> dois\n\nmuda isso");
        assert_eq!(c.composed(""), "> um\n\n> dois");
        for n in 0..10 {
            c.quote(q("§", &n.to_string()));
        }
        assert_eq!(c.quotes.len(), QUOTE_LIMIT);
    }
    use super::*;
    use crate::applinks::FoundThread;
    use serde_json::json;

    /// A 1000 × 900 window with the app's fonts, one frame at a time.
    struct Screen {
        ctx: egui::Context,
        time: f64,
    }

    impl Screen {
        fn new() -> Self {
            let ctx = egui::Context::default();
            crate::install_fonts(&ctx);
            Screen { ctx, time: 0.0 }
        }

        fn frame(&mut self, events: Vec<egui::Event>, add: impl FnMut(&mut egui::Ui)) {
            self.time += 0.1;
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 900.0));
            let input = egui::RawInput { screen_rect: Some(screen), time: Some(self.time), focused: true, events, ..Default::default() };
            let mut out = self.ctx.run_ui(input, add);
            out.textures_delta.clear();
        }

        /// One frame of the picker `key` over a button at the foot of the window: its pick.
        fn picker(&mut self, key: &str, query: &mut String, events: Vec<egui::Event>, hits: &mut HashMap<String, egui::Rect>) -> Option<&'static str> {
            let anchor = egui::Rect::from_min_size(pos2(600.0, 840.0), Vec2::splat(32.0));
            let mut pick = None;
            self.frame(events, |ui| pick = pick.or(emoji_popover(ui.ctx(), key, anchor, query, &crate::theme::LIGHT, hits).0));
            pick
        }
    }

    fn press(key: Key) -> Vec<egui::Event> {
        let e = |pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE };
        vec![e(true), e(false)]
    }

    #[test]
    fn enter_in_the_emoji_search_picks_the_first_result() {
        // the composer's picker, a message's reaction picker, a message's edit box
        for key in ["emoji_picker", "react_picker", "edit_emoji"] {
            let (mut s, mut q, mut hits) = (Screen::new(), String::new(), HashMap::new());
            for _ in 0..3 {
                assert_eq!(s.picker(key, &mut q, vec![], &mut hits), None);
            }
            assert_eq!(s.picker(key, &mut q, vec![egui::Event::Text("tada".into())], &mut hits), None);
            assert_eq!(q, "tada", "{key}: the search has the keyboard when the picker opens");
            assert_eq!(s.picker(key, &mut q, press(Key::Enter), &mut hits), Some("🎉"), "{key}");
            // nothing found: Enter picks nothing and the search keeps the keyboard
            q = "zzqqxx".into();
            assert_eq!(s.picker(key, &mut q, press(Key::Enter), &mut hits), None, "{key}");
            assert_eq!(s.picker(key, &mut q, vec![egui::Event::Text("y".into())], &mut hits), None);
            assert_eq!(q.len(), 7, "{key}: {q}");
        }
    }

    #[test]
    fn the_enter_of_the_emoji_search_is_used_up() {
        let (mut s, mut q, mut hits) = (Screen::new(), "tada".to_string(), HashMap::new());
        for _ in 0..3 {
            s.picker("react_picker", &mut q, vec![], &mut hits);
        }
        let mut left = true;
        s.frame(press(Key::Enter), |ui| {
            emoji_popover(ui.ctx(), "react_picker", egui::Rect::from_min_size(pos2(600.0, 840.0), Vec2::splat(32.0)), &mut q, &crate::theme::LIGHT, &mut hits);
            left = ui.input(|i| i.key_pressed(Key::Enter));
        });
        assert!(!left, "what is under the picker would act on the same Enter");
    }

    #[test]
    fn recent_emojis_come_first_per_account() {
        let (mut s, mut q, mut hits) = (Screen::new(), String::new(), HashMap::new());
        emoji::recent_account("ana@x.test");
        for _ in 0..3 {
            s.picker("emoji_picker", &mut q, vec![], &mut hits);
        }
        assert!(sections("", emoji::recent()).iter().all(|x| x.title != "Recentes"), "no Recentes before the first pick");
        q = "tada".into();
        s.picker("emoji_picker", &mut q, vec![], &mut hits);
        assert_eq!(s.picker("emoji_picker", &mut q, press(Key::Enter), &mut hits), Some("🎉"));
        let list = sections("", emoji::recent());
        assert_eq!((list[0].title, list[0].icon, list[0].items[0].emoji.as_str(), list.len()), ("Recentes", Icon::Clock, "🎉", 10));
        // an empty search: Enter picks the first of Recentes; the edit box has none
        q.clear();
        for _ in 0..8 {
            s.picker("emoji_picker", &mut q, vec![], &mut hits); // it closed and opens again
        }
        assert_eq!(s.picker("emoji_picker", &mut q, press(Key::Enter), &mut hits), Some("🎉"));
        for _ in 0..3 {
            s.picker("edit_emoji", &mut q, vec![], &mut hits);
        }
        assert_eq!(s.picker("edit_emoji", &mut q, press(Key::Enter), &mut hits), Some("😀"));
        assert_eq!(emoji::recent().len(), 1, "a pick in the edit box is not remembered");
        // sixteen, each once, the last one first; another account has its own
        for e in emoji::picks("").iter().take(20).chain(emoji::picks("tada").iter().take(1)) {
            emoji::remember(&e.emoji);
        }
        emoji::remember("😀");
        let mine: Vec<&str> = emoji::recent().iter().map(|i| i.emoji.as_str()).collect();
        assert_eq!((mine.len(), mine[0], mine[1]), (emoji::RECENT_EMOJIS, "😀", "🎉"));
        emoji::recent_account("bia@x.test");
        assert!(emoji::recent().is_empty());
    }

    #[test]
    fn recent_emojis_and_the_draft_are_kept_for_the_next_launch() {
        #[derive(Default)]
        struct Disk(HashMap<String, String>);
        impl eframe::Storage for Disk {
            fn get_string(&self, key: &str) -> Option<String> {
                self.0.get(key).cloned()
            }
            fn set_string(&mut self, key: &str, value: String) {
                self.0.insert(key.into(), value);
            }
            fn remove_string(&mut self, key: &str) {
                self.0.remove(key);
            }
            fn flush(&mut self) {}
        }
        if !crate::cache_on() {
            return; // a scripted environment keeps nothing
        }
        let mut disk = Disk::default();
        emoji::recent_account("ana@x.test");
        emoji::remember("🎉");
        let (mut c, mut draft, mut reply) = (Composer::default(), String::new(), None);
        c.switch("r1:main", &mut draft, &mut reply);
        c.save(&mut disk, "ação", None);
        emoji::set_recents(Default::default());
        assert!(emoji::recent().is_empty());
        let mut c = Composer::load(Some(&disk));
        c.switch("r1:main", &mut draft, &mut reply);
        assert_eq!((draft.as_str(), emoji::recent()[0].emoji.as_str()), ("ação", "🎉"));
    }

    #[test]
    fn the_emoji_picker_has_the_webs_size_bar_and_arrows() {
        let (mut s, mut q, mut hits) = (Screen::new(), String::new(), HashMap::new());
        for _ in 0..3 {
            s.picker("emoji_picker", &mut q, vec![], &mut hits);
        }
        // w-88; the grid h-72 under a 28 px bar of nine buttons spread over its width
        assert_eq!((hits["emoji_picker_popover"].width(), hits["emoji_grid"].size()), (352.0, vec2(326.0, 288.0)));
        assert_eq!((hits["emoji_jump_0"].left(), hits["emoji_jump_8"].right()), (hits["emoji_grid"].left(), hits["emoji_grid"].right()));
        assert_eq!(hits["emoji_grid"].top() - hits["emoji_jump_0"].bottom(), 8.0);
        assert_eq!(hits["emoji_first"].size(), vec2(40.75, 36.0));
        let all = sections("", vec![]);
        assert_eq!((all.len(), active_section(&all, 0.0), active_section(&all, all[4].top), active_section(&all, all[4].top - 2.0)), (9, 0, 4, 3));
        // a click on Atividades: its title at the grid's top, where it stays while its emojis scroll under it
        let at = hits["emoji_jump_4"].center();
        let b = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        for events in [vec![egui::Event::PointerMoved(at)], vec![b(true)], vec![b(false)], vec![], vec![]] {
            assert_eq!(s.picker("emoji_picker", &mut q, events, &mut hits), None);
        }
        assert_eq!(hits["emoji_title_4"].top(), hits["emoji_grid"].top());
        // searching: no bar, the grid from its start
        let tall = hits["emoji_picker_popover"].height();
        q = "tada".into();
        for _ in 0..3 {
            s.picker("emoji_picker", &mut q, vec![], &mut hits);
        }
        assert_eq!(tall - hits["emoji_picker_popover"].height(), 36.0);
        assert_eq!(hits["emoji_first"].top(), hits["emoji_grid"].top());
        // ↓ into the grid, Enter picks there
        let (mut s, mut q, mut hits) = (Screen::new(), String::new(), HashMap::new());
        for events in [vec![], vec![], press(Key::ArrowDown), vec![], press(Key::ArrowRight), vec![], press(Key::ArrowDown), vec![]] {
            assert_eq!(s.picker("emoji_picker", &mut q, events, &mut hits), None);
        }
        assert_eq!(s.picker("emoji_picker", &mut q, press(Key::Enter), &mut hits), Some(all[0].items[9].emoji.as_str()));
    }

    #[test]
    fn the_arrows_walk_the_emoji_grid_by_row_and_across_sections() {
        let counts = [10, 3, 20];
        let go = |at, key| grid_step(&counts, at, key);
        assert_eq!(go((0, 9), Key::ArrowRight), Some((1, 0)));
        assert_eq!(go((1, 0), Key::ArrowLeft), Some((0, 9)));
        assert_eq!(go((0, 7), Key::ArrowDown), Some((0, 9)), "a short row's last cell");
        assert_eq!(go((0, 9), Key::ArrowDown), Some((1, 1)));
        assert_eq!(go((2, 5), Key::ArrowUp), Some((1, 2)));
        assert_eq!(go((0, 3), Key::ArrowUp), None, "back to the search");
        assert_eq!(go((2, 19), Key::ArrowRight), Some((2, 19)));
    }

    #[test]
    fn the_fields_lines_are_the_webs_20_px_and_its_row_ends_at_the_bottom() {
        let mut s = Screen::new();
        s.frame(vec![], |ui| {
            let mut job = egui::text::LayoutJob::default();
            job.append("linha um\nlinha dois\nlinha três\n", 0.0, field_type(crate::ds::body(crate::ds::weight::REGULAR), Color32::BLACK));
            job.append("linha quatro", 0.0, field_type(crate::md::bold(crate::ds::BODY), Color32::BLACK));
            assert_eq!(ui.painter().layout_job(job).size().y, 80.0);
            // four lines are 92 tall with the field's padding: the buttons end where it ends
            let mut row = |h: f32| {
                field_row(ui, h, |ui| {
                    let mut put = |w: f32, h: f32| ui.allocate_exact_size(vec2(w, h), Sense::hover()).0;
                    [put(32.0, 32.0), put(200.0, h.min(FIELD_MAX)), put(32.0, 32.0)]
                })
            };
            // (past 256 the field scrolls and the row stops)
            for (h, tall) in [(32.0, 32.0), (92.0, 92.0), (400.0, 256.0)] {
                let r = row(h);
                let [plus, field, send] = r.inner;
                assert_eq!((r.response.rect.height(), field.height()), (tall, tall));
                assert_eq!((plus.bottom(), send.bottom()), (field.bottom(), field.bottom()));
                assert_eq!((field.left() - plus.right(), send.left() - field.right()), (2.0, 2.0));
            }
        });
    }

    #[test]
    fn a_suggestions_row_is_as_tall_as_the_webs_and_its_texts_fit() {
        let person = Pick { email: "bia@x.test".into(), ..Default::default() };
        let room = Pick { room: Some("r1".into()), ..Default::default() };
        let smile = Pick { emoji: Some("😄"), ..Default::default() };
        assert_eq!([&person, &room, &smile].map(|p| (pick_shape(p).height, pick_shape(p).lead)), [(36.0, 24.0), (32.0, 16.0), (38.0, 24.0)]);
        assert_eq!(pick_shape(&room).min_w, 224.0);
        // both whole when they fit, the chevron counted
        assert_eq!(share(113.3, 71.6, 400.0, true), (114.0, 72.0));
        assert_eq!(pick_gap(true), 26.0);
        // short of room: the thread's room gives way first (to 48), then the title
        assert_eq!(share(113.0, 100.0, 200.0, true), (74.0, 100.0));
        assert_eq!(share(113.0, 300.0, 200.0, true), (48.0, 126.0));
        for (a, b, room, thread) in [(113.0, 300.0, 200.0, true), (300.0, 300.0, 200.0, false), (500.0, 10.0, 120.0, true)] {
            let (x, y) = share(a, b, room, thread);
            assert!(x + pick_gap(thread) + y <= room, "{x} + {y} in {room}: cut at the edge");
        }
    }

    #[test]
    fn hash_lists_the_groups_too_last_opened_first() {
        let room = |id: &str, title: &str, opened_at: Option<i64>, updated: &str| crate::api::RoomRef { room_id: id.into(), title: title.into(), opened_at, last_activity: updated.into(), ..Default::default() };
        let rooms = [room("r1", "Produto", Some(10), "900"), room("r2", "Design", Some(40), "100"), room("r3", "Nunca aberta", None, "20"), room("r4", " ", Some(99), "0")];
        let groups = [crate::groups::Group { room: crate::api::RoomRef { icon: Some(7), ..room("g1", "Ana, Bia e Caio", Some(30), "0") }, others: vec![] }];
        let list = mention_rooms(&rooms, &groups);
        assert_eq!(list.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["Design", "Ana, Bia e Caio", "Nunca aberta", "Produto"]);
        let places = Places { rooms: &list, threads: &[], search: &|_| vec![], origin: "https://x.test" };
        let (_, items) = room_picks("#", 1, &places).unwrap();
        assert_eq!((items[1].insert.as_str(), items[1].icon), ("https://x.test/b/g1 ", Some(7)));
    }

    #[test]
    fn hash_lists_rooms_then_threads_of_all_rooms() {
        let room = |id: &str, title: &str| PlaceRoom { id: id.into(), title: title.into(), icon: None };
        let rooms = vec![room("r1", "Produto"), room("r2", "Design")];
        let t = |room: &str, rt: &str, id: &str, title: &str| PlaceThread { room: room.into(), room_title: rt.into(), id: id.into(), title: title.into() };
        let threads = vec![t("r1", "Produto", "a1", "Deploy do app"), t("r2", "Design", "b1", "Deploy das telas")];
        let search = |q: &str| {
            assert_eq!(q, "de");
            let f = |id: &str, title: &str, done: bool| FoundThread { id: id.into(), title: title.into(), done, room_id: "r3".into(), room: "Vendas".into() };
            // one the app already has, one done, one new
            vec![FoundThread { room_id: "r2".into(), room: "Design".into(), ..f("b1", "Deploy das telas", false) }, f("c1", "Deck antigo", true), f("c2", "Demo pro cliente", false)]
        };
        let places = Places { rooms: &rooms, threads: &threads, search: &search, origin: "https://x.test" };
        let (at, items) = room_picks("veja #de", 8, &places).unwrap();
        assert_eq!(at, 5);
        let shown: Vec<(Option<&str>, &str)> = items.iter().map(|p| (p.parent.as_deref(), p.label.as_str())).collect();
        assert_eq!(shown, vec![(None, "Design"), (Some("Produto"), "Deploy do app"), (Some("Design"), "Deploy das telas"), (Some("Vendas"), "Demo pro cliente")]);
        assert_eq!(items[3].insert, "https://x.test/b/r3?t=c2 ");
    }

    #[test]
    fn mentions_like_the_web() {
        let members = vec!["ana@x.test @ana".to_string(), "joao.silva@x.test @joao".to_string()];
        let names = HashMap::from([("joao.silva@x.test".to_string(), "João Silva".to_string())]);
        let none = HashMap::new();
        let who = |me: &'static str| Mentionable { members: &members, names: &names, me, agents: &[], handles: &none, uids: &none };
        let (at, items) = mention_picks("oi @jo", 6, &who("ana@x.test")).unwrap();
        assert_eq!(at, 3);
        assert_eq!(items[0].insert, "@joao ");
        assert_eq!(items[0].label, "João Silva");
        let (_, all) = mention_picks("@", 1, &who("ana@x.test")).unwrap();
        assert_eq!(all.iter().map(|p| p.detail.as_str()).collect::<Vec<_>>(), ["@joao", "@room"]); // not you
        assert!(mention_picks("a@jo", 4, &who("")).is_none()); // an email, not a mention
        let mut s = "oi @jo".to_string();
        assert_eq!(splice(&mut s, 3, 6, "@joao "), 9);
        assert_eq!(s, "oi @joao ");
        assert_eq!(mime_for("Print 1.PNG"), "image/png");
        assert_eq!(mime_for("x.exe"), "application/octet-stream");
        assert_eq!(mime_for("Site Carrier_Case Mercado Livre_revMarCom.docx"), "application/vnd.openxmlformats-officedocument.wordprocessingml.document");
        assert_eq!(mime_for("plano.XLSX"), "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");
        assert_eq!(mime_for("deck.key"), "application/vnd.apple.keynote");
        assert_eq!(mime_for("logo.svg"), "image/svg+xml");
        assert_eq!(mime_for("clip.mov"), "video/quicktime");
        assert_eq!(mime_for("dados.yaml"), "text/plain");
        assert_eq!(mime_for("sem-extensao"), "application/octet-stream");
        assert_eq!(fold("João"), "joao");
        assert_eq!(file_issue("a.exe", 3), None); // any type goes
        assert_eq!(file_issue("a.docx", 3), None);
        assert_eq!(file_issue("a.mp4", MAX_BYTES + 1), Some("size")); // video keeps the 10 MB limit
        assert_eq!(file_issue("a.png", 0), Some("empty"));
        assert_eq!(file_issue("a.png", MAX_BYTES + 1), Some("size"));
        assert_eq!(file_issue("a.mp3", MAX_BYTES + 1), None);
        assert_eq!(crate::outbox::error_text("file-size: a.png"), format!("a.png: {}", tr("Arquivo maior que o limite: 10MB, ou 50MB para áudio.")));
    }

    /// The room of Thales's report: he and Rafael Valls, each with a Claude; a running sandbox of Thales's too.
    fn agents_room() -> (Vec<String>, HashMap<String, String>, HashMap<String, String>, Value) {
        let members = vec!["thales@deco.cx @thales".to_string(), "rafael.valls@deco.cx @valls".to_string(), "ana@deco.cx @ana".to_string()];
        let names = HashMap::from([("rafael.valls@deco.cx".to_string(), "Rafael Valls".to_string()), ("ana@deco.cx".to_string(), "Ana Claudia".to_string())]);
        let handles = HashMap::from([("thales@deco.cx".to_string(), "thales".to_string()), ("rafael.valls@deco.cx".to_string(), "valls".to_string())]);
        let data = json!({
            "callable": [
                {"id": "a_t1", "name": "claude", "email": "thales@deco.cx", "source": "agent", "kind": "claude", "on": true},
                {"id": "a_t2", "name": "codex", "email": "thales@deco.cx", "source": "agent", "kind": "codex", "on": false},
                {"id": "sb1", "name": "box", "email": "thales@deco.cx", "source": "sandbox", "kind": "claude", "on": true}
            ],
            "roster": [
                {"email": "thales@deco.cx", "name": "claude", "agent_id": "a_t1", "kind": "claude"},
                {"email": "rafael.valls@deco.cx", "name": "claude", "agent_id": "a_v1", "kind": "claude"},
                {"email": "rafael.valls@deco.cx", "name": "hook", "agent_id": "a_v2", "kind": "webhook"},
                {"email": "ana@deco.cx", "name": "sandbox-1"}
            ],
            "roster_removed": [{"email": "ana@deco.cx", "name": "old", "agent_id": "a_a9", "kind": "claude"}]
        });
        (members, names, handles, data)
    }

    #[test]
    fn at_lists_the_rooms_agents_like_the_web() {
        let (members, names, handles, data) = agents_room();
        let me = "thales@deco.cx";
        let agents = mention_agents(&data, me);
        // callable rows that are on (the codex is switched off), then other people's roster agents with an id, no webhook
        let names_of: Vec<(&str, &str, Option<&str>)> = agents.iter().map(|a| (a.email.as_str(), a.name.as_str(), a.agent_id.as_deref())).collect();
        assert_eq!(names_of, [("thales@deco.cx", "claude", Some("a_t1")), ("thales@deco.cx", "box", None), ("rafael.valls@deco.cx", "claude", Some("a_v1"))]);
        assert!(agents[1].sandbox && !agents[0].sandbox);

        let none = HashMap::new();
        let who = Mentionable { members: &members, names: &names, me, agents: &agents, handles: &handles, uids: &none };
        // Thales's screenshot: "@clau" → his agent, then Rafael's, and Ana Claudia by her name; no @room
        let (at, items) = mention_picks("@clau", 5, &who).unwrap();
        assert_eq!(at, 0);
        let rows: Vec<(&str, &str)> = items.iter().map(|p| (p.detail.as_str(), p.label.as_str())).collect();
        assert_eq!(rows, [("@ana", "Ana Claudia"), ("@thales-claude", tr("seu agent nesta sala")), ("@valls-claude", "Rafael Valls · claude")]);
        assert_eq!(items[1].agent.as_deref(), Some("claude"));
        assert!(items[0].agent.is_none());
        // a pick inserts the link to the agent by id (mentionInsert), as the web sends it
        assert_eq!(items[1].insert, "[@thales-claude](https://chat.decocms.com/a/a_t1) ");
        assert_eq!(items[2].insert, "[@valls-claude](https://chat.decocms.com/a/a_v1) ");
        // a bare "@" lists people, then agents (your sandbox: no id, so its plain tag), then @room
        let (_, all) = mention_picks("@", 1, &who).unwrap();
        let order: Vec<&str> = all.iter().map(|p| p.detail.as_str()).collect();
        assert_eq!(order, ["@valls", "@ana", "@thales-claude", "@thales-box", "@valls-claude", "@room"]);
        assert_eq!(all[3].label, tr("seu agent no sandbox"));
        assert_eq!(all[3].insert, "@thales-box ");
        // found by the person's handle, by the agent's own name, by the owner's name in the label
        let found = |q: &str| mention_picks(q, q.chars().count(), &who).unwrap().1.into_iter().map(|p| p.detail).collect::<Vec<_>>();
        assert_eq!(found("@valls-"), ["@valls", "@valls-claude"]); // `-` is optional in a handle (the web's rule)
        assert_eq!(found("@box"), ["@thales-box"]);
        assert_eq!(found("@rafael"), ["@valls", "@valls-claude"]);
        assert!(found("@zzz").is_empty());
        // at most 8 rows
        let many: Vec<MentionAgent> = (0..12).map(|n| MentionAgent { name: format!("claude-{n}"), email: me.into(), kind: "claude".into(), agent_id: Some(format!("a_{n}")), ..Default::default() }).collect();
        let who_many = Mentionable { agents: &many, ..who };
        assert_eq!(mention_picks("@thales-", 8, &who_many).unwrap().1.len(), 8);
    }

    #[test]
    fn mention_rank_is_the_webs_rule() {
        // A person whose name is only the first name: the surname is only in the handle.
        let r = |q: &str| mention_rank(q, "janedoe", &["Jane"], "jane@example.com");
        assert_eq!(r("janedoe"), Some(0));
        assert_eq!(r("jan"), Some(1));
        assert_eq!(r("do"), Some(4));
        assert_eq!(r("doe"), Some(4));
        assert_eq!(r("DOE"), Some(4));
        assert_eq!(r("example"), None); // the email's domain never counts
        assert_eq!(r("d"), None); // one character: only a start
        assert_eq!(r("j"), Some(1));
        // accents and case never count
        let joao = |q: &str| mention_rank(q, "jsilva", &["João Silva"], "js@example.com");
        assert_eq!(joao("joao"), Some(2));
        assert_eq!(joao("JOÃO"), Some(2));
        assert_eq!(joao("silva"), Some(2));
        assert_eq!(joao("jsi"), Some(1));
        assert_eq!(joao("ilva"), Some(4));
        // the email before the @, at a word of it
        assert_eq!(mention_rank("smi", "mary", &["Mary"], "m.smith@example.com"), Some(3));
        // an agent by its full form, without the dash, or by its own name
        let agent = |q: &str| mention_rank(q, "janedoe-claude", &["Jane · claude", "claude"], "jane@example.com");
        assert_eq!(agent("claude"), Some(2));
        assert_eq!(agent("janedoeclaude"), Some(0));
        assert_eq!(agent("doecl"), Some(4));
    }

    #[test]
    fn mention_rank_port_cases() {
        // The table of decocms/chat scripts/composer.test.ts "mentionRank: the cases each client's port copies".
        let jdoe = ("janedoe", "Jane", "jane@example.com");
        let carlos = ("carlos", "Carlos", "c@example.com");
        let joao = ("jsilva", "João Silva", "js@example.com");
        let soren = ("soren", "Søren Ørsted", "so@example.com");
        let cases: [(&str, (&str, &str, &str), Option<u8>); 12] = [
            ("a-", carlos, None), // `.`, `_` and `-` do not count toward the two characters
            ("j.", jdoe, Some(1)),
            ("o.", jdoe, None),
            ("oe", jdoe, Some(4)),
            ("", jdoe, Some(0)),    // nothing typed: every row
            ("李", jdoe, None),     // typed text that folds to nothing: no row
            ("ø", soren, None),
            ("joa\u{303}o", joao, Some(2)), // NFD typed, NFC name
            ("orsted", soren, None), // `ø` is dropped, not folded to `o`
            ("rsted", soren, Some(2)), // and it starts a word
            ("ørsted", soren, Some(2)),
            ("ren", soren, Some(2)),
        ];
        for (typed, (handle, label, email), want) in cases {
            assert_eq!(mention_rank(typed, handle, &[label], email), want, "{typed}");
        }
        // Accents that the old table missed fold as NFD does: Žaneta, Šimon, ř, ę.
        assert_eq!(mention_rank("zaneta", "zn", &["Žaneta Nováková"], "zn@example.com"), Some(2));
        assert_eq!(mention_rank("aneta", "zn", &["Žaneta"], "zn@example.com"), Some(4));
        assert_eq!(mention_rank("šimon", "simon", &["Šimon"], "s@example.com"), Some(0));
        assert_eq!(mention_rank("lukasz", "lk", &["Łukasz"], "lk@example.com"), None); // ł does not decompose (as the web)
    }

    #[test]
    fn at_finds_a_piece_of_a_handle_and_the_room_tags() {
        // kim first: `@vik` must sort vik (a handle start) above kim (a piece inside the handle).
        let members = vec!["kim@example.com @kimvik".to_string(), "vik@example.com @vikroe".to_string(), "jane@example.com @janedoe".to_string()];
        let names = HashMap::from([
            ("vik@example.com".to_string(), "Vik".to_string()),
            ("jane@example.com".to_string(), "Jane".to_string()),
            ("kim@example.com".to_string(), "Kim".to_string()),
        ]);
        let handles = HashMap::from([("jane@example.com".to_string(), "janedoe".to_string())]);
        let agents = [MentionAgent { name: "claude".into(), email: "jane@example.com".into(), kind: "claude".into(), agent_id: Some("a_j".into()), ..Default::default() }];
        let none = HashMap::new();
        let who = Mentionable { members: &members, names: &names, me: "me@example.com", agents: &agents, handles: &handles, uids: &none };
        let found = |q: &str| mention_picks(q, q.chars().count(), &who).unwrap().1.into_iter().map(|p| p.detail).collect::<Vec<_>>();
        assert_eq!(found("@ed"), ["@janedoe", "@janedoe-claude"]);
        assert_eq!(found("@doe"), ["@janedoe", "@janedoe-claude"]);
        // the start of a handle before a piece inside another one, whatever the room's order
        assert_eq!(found("@vik"), ["@vikroe", "@kimvik"]);
        assert_eq!(found("@ik"), ["@kimvik", "@vikroe"]); // a tie keeps the room's order
        assert_eq!(found("@k"), ["@kimvik"]); // one character: only starts
        assert_eq!(found("@k-"), ["@kimvik"]); // `-` does not count as a character
        assert!(found("@李").is_empty()); // text that folds to nothing lists no one
        assert_eq!(found("@claude"), ["@janedoe-claude"]);
        assert_eq!(found("@VÍK"), ["@vikroe", "@kimvik"]);
        for tag in ["@room", "@sala", "@todos"] {
            assert_eq!(found(tag), ["@room"], "{tag}");
        }
        // Another person's agent never ranks above the worst of your agents that match. `@janedoe`: jane's agent
        // `janedoe-claude` is a handle start (1), your agent `janedoe-helper` a word of its name (2), so jane's goes to 2
        // and yours, listed first, stays above it.
        let mine_too = [
            MentionAgent { name: "janedoe-helper".into(), email: "me@example.com".into(), kind: "claude".into(), agent_id: Some("a_me".into()), ..Default::default() },
            MentionAgent { name: "claude".into(), email: "jane@example.com".into(), kind: "claude".into(), agent_id: Some("a_j".into()), ..Default::default() },
        ];
        let who2 = Mentionable { agents: &mine_too, ..who };
        let picks = mention_picks("@janedoe", 8, &who2).unwrap().1;
        let order: Vec<(&str, bool)> = picks.iter().map(|p| (p.email.as_str(), p.agent.is_some())).collect();
        assert_eq!(order, [("jane@example.com", false), ("me@example.com", true), ("jane@example.com", true)]);
    }

    #[test]
    fn members_read_live_or_over_mcp() {
        assert_eq!(member_parts("ana@x.test @ana"), ("ana@x.test", "ana"));
        assert_eq!(member_parts("Rafael Valls <valls@deco.cx> @valls"), ("valls@deco.cx", "valls"));
        assert_eq!(member_parts("bia@x.test"), ("bia@x.test", ""));
        assert_eq!(member_parts("Bia <bia@x.test>"), ("bia@x.test", ""));
    }

    #[test]
    fn a_person_with_a_uid_is_inserted_as_their_link() {
        let (members, names, handles, _) = agents_room();
        let uids = HashMap::from([("ana@deco.cx".to_string(), "0123456789abcdef0123456789".to_string())]);
        let who = Mentionable { members: &members, names: &names, me: "thales@deco.cx", agents: &[], handles: &handles, uids: &uids };
        let (_, items) = mention_picks("@an", 3, &who).unwrap();
        assert_eq!(items[0].insert, "[@ana](https://chat.decocms.com/u/0123456789abcdef0123456789) ");
        assert_eq!(mention_link(true, "a_1", "@a[b]"), "[@a\\[b\\]](https://chat.decocms.com/a/a_1)");
    }

    #[test]
    fn agent_full_names_are_drawn_as_mentions() {
        let (members, _, handles, data) = agents_room();
        let full = agent_full_forms(&data, &handles);
        // the live roster's agents (by id): not a webhook's bot, a removed agent or a sandbox
        assert_eq!(full, ["thales-claude", "valls-claude"]);
        let no_handles = agent_full_forms(&json!({"roster": [{"email": "joao.silva@x.test", "name": "claude", "agent_id": "a_j"}]}), &HashMap::new());
        assert_eq!(no_handles, ["joao.silva-claude"]); // no users.handle: the email's local part
        let known = known_handles(&members, &full);
        let text = "oi @valls-claude e @thales-claude, @claude e @ana.";
        let spans: Vec<String> = mention_spans(text, &known).into_iter().map(|(a, b)| text.chars().skip(a).take(b - a).collect()).collect();
        // a bare @claude names no agent (shared/refs/resolve.ts: no short aliases)
        assert_eq!(spans, ["@valls-claude", "@thales-claude", "@ana"]);
    }

    #[test]
    fn chat_is_the_known_system_mention_in_a_draft() {
        let text = "oi @chat, @vibe e @ai";
        let known = known_handles(&[], &[]);
        let spans = mention_spans(text, &known)
            .into_iter()
            .map(|(from, to)| text.chars().skip(from).take(to - from).collect::<String>())
            .collect::<Vec<_>>();
        assert_eq!(spans, ["@chat", "@ai"]);
    }

    #[test]
    fn a_mention_link_is_its_purple_name_in_the_field() {
        let draft = "oi [@valls-claude](https://chat.decocms.com/a/a_v1) e ![@x](https://chat.decocms.com/a/a_2) \\[@y](https://chat.decocms.com/a/a_3) [@z](https://example.com/a/a_4)";
        let links = mention_links(draft);
        // only the first: an image's, an escaped one and another site's are plain text
        assert_eq!(links.len(), 1);
        let (a, b, label) = &links[0];
        assert_eq!((*a, label.as_str()), (3, "@valls-claude"));
        assert_eq!(draft.chars().skip(*a).take(b - a).collect::<String>(), "[@valls-claude](https://chat.decocms.com/a/a_v1)");
        let (view, tokens) = view_of("oi [@valls-claude](https://chat.decocms.com/a/a_v1) ok", &field_links("oi [@valls-claude](https://chat.decocms.com/a/a_v1) ok"));
        // no mark's slot before it (fieldTokens.ts): the field reads as typed
        assert_eq!(view, "oi @valls-claude ok");
        assert_eq!(tokens[0].mark, Mark::Mention);
        // the caret after the chip in the view is after the link in the draft
        assert_eq!(to_stored(&tokens, 16), *b);
        assert_eq!(to_view(&tokens, *b), 16);
    }

    #[test]
    fn each_thread_keeps_its_draft_and_reply() {
        let mut c = Composer::default();
        let (mut text, mut reply) = (String::new(), None);
        c.switch("r:main", &mut text, &mut reply);
        (text, reply) = ("na sala".into(), Some(7));
        c.switch("r:e1", &mut text, &mut reply);
        assert_eq!((text.as_str(), reply), ("", None), "a new thread starts empty");
        text = "na thread".into();
        c.switch("r:main", &mut text, &mut reply);
        assert_eq!((text.as_str(), reply), ("na sala", Some(7)));
        c.switch("r:e1", &mut text, &mut reply);
        assert_eq!((text.as_str(), reply), ("na thread", None));
        // an emptied draft is forgotten
        text.clear();
        c.switch("r:main", &mut text, &mut reply);
        assert!(!c.drafts.contains_key("r:e1"));
    }

    #[test]
    fn drafts_of_removed_threads_are_orphans() {
        let mut c = Composer::default();
        let (mut text, mut reply) = (String::new(), None);
        for (k, t) in [("r:gone", "perdido"), ("r:e1", "vivo"), ("r:main", "sala"), ("x:gone2", "outra sala")] {
            c.switch(k, &mut text, &mut reply);
            text = t.into();
        }
        c.switch("r:main", &mut text, &mut reply);
        let o = c.orphans("r", &["e1"]);
        assert_eq!(o.iter().map(|(t, d)| (t.as_str(), d.text.as_str())).collect::<Vec<_>>(), [("gone", "perdido")]);
        assert_eq!(c.review_text("r", "gone"), "Thread: gone\n\nperdido");
        c.discard("r", "gone");
        assert!(c.orphans("r", &["e1"]).is_empty());
    }

    #[test]
    fn a_draft_of_files_only_is_kept_and_can_be_an_orphan() {
        let mut c = Composer::default();
        let (mut text, mut reply) = (String::new(), None);
        c.switch("r:gone", &mut text, &mut reply);
        c.restore(&[json!({"id": "f1", "name": "a.png", "type": "image/png", "size": 3})]);
        c.switch("r:main", &mut text, &mut reply);
        assert!(!c.draft_empty("r:gone"));
        assert_eq!(c.orphans("r", &[]).len(), 1);
        c.switch("r:gone", &mut text, &mut reply);
        assert_eq!(c.files.len(), 1);
    }

    #[test]
    fn a_refusal_for_another_thread_becomes_its_draft() {
        let mut c = Composer::default();
        let (mut text, mut reply) = (String::new(), None);
        c.switch("r:main", &mut text, &mut reply);
        text = "aberto".into();
        assert!(c.draft_empty("r:e1"));
        c.keep_draft("r:e1", "recusada".into(), Some(7), &[json!({"id": "f1", "name": "a.pdf"})]);
        assert!(!c.draft_empty("r:e1"));
        assert_eq!((text.as_str(), c.files.len()), ("aberto", 0), "the open composer stays as it was");
        c.switch("r:e1", &mut text, &mut reply);
        assert_eq!((text.as_str(), reply, c.files.len()), ("recusada", Some(7), 1));
    }

    #[test]
    fn a_failed_upload_keeps_its_file_to_try_again() {
        let mut c = Composer::default();
        let bytes = bytes::Bytes::from_static(&[1, 2, 3]);
        c.files.push(Attachment { id: 1, name: "a.png".into(), state: Up::Uploading, thumb: None, source: Some(("r".into(), "image/png", bytes)) });
        c.uploaded(1, Err("error sending request: operation timed out".into()));
        assert!(matches!(&c.files[0].state, Up::Failed(e) if e == "timeout"));
        assert!(c.files[0].source.is_some(), "kept for Tentar novamente");
        assert_eq!(crate::outbox::upload_error_text("timeout"), tr("O upload não foi confirmado. Confira os arquivos antes de tentar novamente."));
        c.uploaded(1, Ok(json!({"id": "f1", "name": "a.png"})));
        assert!(matches!(c.files[0].state, Up::Ready(_)) && c.files[0].source.is_none(), "the room has it: no copy kept");
        c.files[0].state = Up::Uploading;
        c.uploaded(1, Ok(json!({})));
        assert!(matches!(&c.files[0].state, Up::Failed(e) if crate::outbox::upload_error_text(e) == tr("O upload falhou. Tente novamente.")), "no raw \"failed\"");
    }

    #[test]
    fn a_text_over_4000_goes_as_a_md_file_and_sends_when_it_is_up() {
        // up to the limit it is a message; one more character and it is mensagem.md with the whole text
        let fits = "a".repeat(crate::outbox::TEXT_LIMIT);
        assert!(long_text_file(&fits).is_none());
        let long = format!("# Título\n\n{}ç", "a".repeat(crate::outbox::TEXT_LIMIT));
        let (name, bytes) = long_text_file(&long).expect("over the limit");
        assert_eq!(name, tr("mensagem.md"));
        assert_eq!((mime_for(&name), String::from_utf8(bytes).unwrap()), ("text/markdown", long.clone()));
        assert_eq!(file_issue(&name, long.len()), None, "an accepted type and size");
        // counted in characters, as the web: 4000 accented letters fit
        assert!(long_text_file(&"é".repeat(crate::outbox::TEXT_LIMIT)).is_none());
        // the hint under the box: on the composed text (quotes included)
        let mut c = Composer::default();
        assert!(!composer_long(&c, &fits));
        c.quotes.push(Quote { label: "app".into(), text: "citação".into() });
        assert!(composer_long(&c, &fits));

        // the card uploads; the send waits for it, then goes once (no text: the draft was cleared at send)
        let mut c = Composer::default();
        let (mut text, mut reply) = (String::new(), None);
        c.switch("r:main", &mut text, &mut reply);
        let id = c.push_uploading("r", name.clone(), "text/markdown", bytes::Bytes::from(long.clone().into_bytes()));
        assert!(!c.auto_send(), "still going up");
        assert!(c.ready_files().is_none(), "Enviar waits for it");
        c.uploaded(id, Ok(json!({"id": "f9", "name": name, "type": "text/markdown"})));
        assert!(c.auto_send());
        assert_eq!(c.ready_files().unwrap()[0]["id"], "f9");
        assert!(!c.auto_send(), "only once");

        // a failed upload drops the wait: the card stays to retry and send by hand
        let id = c.push_uploading("r", name.clone(), "text/markdown", bytes::Bytes::from_static(b"x"));
        c.uploaded(id, Err("failed".into()));
        assert!(!c.auto_send() && c.send_when_ready.is_none());
        assert!(c.files.iter().any(|f| f.id == id && f.source.is_some()), "kept for Tentar novamente");

        // another thread opened while it went up: not sent there
        let id = c.push_uploading("r", name, "text/markdown", bytes::Bytes::from_static(b"x"));
        c.switch("r:e1", &mut text, &mut reply);
        c.uploaded(id, Ok(json!({"id": "f10"})));
        assert!(!c.auto_send() && c.send_when_ready.is_none());
    }

    #[test]
    fn the_send_turns_a_long_text_into_the_file_command() {
        // the message that goes: no text, the uploaded file's id (outbox Item → the room's `msg`)
        let files = vec![json!({"id": "f9", "name": tr("mensagem.md"), "type": "text/markdown"})];
        let cmd = crate::outbox::Item::new("main", "", files, None).command();
        assert_eq!((cmd["text"].as_str(), cmd["files"].clone()), (Some(""), json!(["f9"])));
    }

    #[test]
    fn at_most_64_drafts_the_oldest_go() {
        let all: HashMap<String, Draft> = (0..70).map(|i| (format!("r:{i}"), Draft { text: "x".into(), reply: None, at: i })).collect();
        let k = kept(all);
        assert_eq!(k.len(), MAX_DRAFTS);
        assert!(!k.contains_key("r:5") && k.contains_key("r:6") && k.contains_key("r:69"));
    }

    #[test]
    fn a_link_is_one_token_in_the_field() {
        // "oi <link> fim": the link (chars 3..30) shows as its token
        let draft = "oi https://chat.decocms.com/b/abcdef12 fim";
        let end = 3 + "https://chat.decocms.com/b/abcdef12".chars().count();
        let (view, tokens) = view_of(draft, &[(3, end, "Sala A".into(), Mark::Thread, false)]);
        assert_eq!(view, format!("oi {TOKEN_MARK}Sala\u{a0}A fim"));
        let t = &tokens[0];
        assert_eq!((t.from, t.to), (3, 3 + 3 + 6));
        // carets: before, inside (after the token / after the link) and after it
        assert_eq!(to_view(&tokens, 1), 1);
        assert_eq!(to_view(&tokens, 10), t.to);
        assert_eq!(to_view(&tokens, end + 1), t.to + 1);
        assert_eq!(to_stored(&tokens, t.from), 3);
        assert_eq!(to_stored(&tokens, t.from + 2), end);
        assert_eq!(to_stored(&tokens, t.to + 1), end + 1);
    }
}
