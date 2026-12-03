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
use crate::fieldview::{FieldView, TokenKey, field_view, from_view, map_caret, snap, stored_slice, to_stored, to_view, token_key};
use crate::mdkeys;
use crate::theme::Palette;
use crate::{App, View};
use crate::ds::tooltip::DsTooltip;
use egui::{Align2, Color32, FontId, Frame, Key, Margin, RichText, Sense, Stroke, TextureHandle, Vec2, pos2, vec2};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

/// eframe storage: the drafts (text and reply) of every room and thread, as the web's localStorage `vb:draft:*`.
const DRAFTS_KEY: &str = "composer_drafts";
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
    source: Option<(String, &'static str, Arc<Vec<u8>>)>,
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
}

/// What `#sal` can name: your rooms, and the open room's threads that aren't done (the web's roomPicks).
pub struct Places<'a> {
    pub rooms: &'a [(String, String)],
    pub here: (&'a str, &'a str),
    pub threads: &'a [(String, String)],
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

#[derive(Default)]
pub struct Composer {
    pub files: Vec<Attachment>,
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
    pick_at: usize,
    /// Esc closed the suggestions; they open again as soon as the text changes.
    closed_for: Option<String>,
    pub error: Option<String>,
    /// "Revisar rascunho" open on this orphan draft's key, and the line under its text ("Copiado").
    pub review: Option<(String, String)>,
    /// "Criar votação" open.
    pub poll: Option<PollForm>,
    /// Every chip token the field has shown (its text → the link): undo puts a deleted chip's text back, and it is
    /// that link again.
    known: HashMap<String, String>,
}

/// The web's accepted types (shared/composition.ts FILE_TYPES), from the extension like normalizeFile.
pub fn mime_for(name: &str) -> Option<&'static str> {
    let ext = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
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
        _ => return None,
    })
}

/// model.ts fileIssue: "type" (not an accepted type), "size" (over 10 MB, 50 MB for audio) or "empty".
pub fn file_issue(name: &str, len: usize) -> Option<&'static str> {
    let Some(mime) = mime_for(name) else { return Some("type") };
    let max = if mime.starts_with("audio/") { MAX_AUDIO_BYTES } else { MAX_BYTES };
    if len > max {
        Some("size")
    } else if len == 0 {
        Some("empty")
    } else {
        None
    }
}

/// Lower case, accents off, only [a-z0-9._-] (the web's `fold`).
pub fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c))
        .collect()
}

/// `@par` before the caret (the web's mentionPicks): after a space or the start. People of the room but you
/// (read_room's members, "email @handle"), then @room. Returns where the `@` sits (char index) and up to 8 picks.
pub fn mention_picks(text: &str, caret: usize, members: &[String], names: &HashMap<String, String>, me: &str) -> Option<(usize, Vec<Pick>)> {
    let before: Vec<char> = text.chars().take(caret).collect();
    let mut i = before.len();
    while i > 0 && (before[i - 1].is_alphanumeric() || "._-".contains(before[i - 1])) {
        i -= 1;
    }
    if i == 0 || before[i - 1] != '@' || (i >= 2 && !before[i - 2].is_whitespace()) {
        return None;
    }
    let query = fold(&before[i..].iter().collect::<String>());
    let mut people: Vec<Pick> = members
        .iter()
        .filter_map(|m| {
            let (email, handle) = m.split_once(' ').map_or((m.as_str(), ""), |(e, h)| (e, h.trim_start_matches('@')));
            (email != me).then(|| {
                let handle = if handle.is_empty() { fold(email.split('@').next().unwrap_or("")) } else { handle.to_string() };
                let name = names.get(email).cloned().unwrap_or_else(|| email.split('@').next().unwrap_or("").to_string());
                let label = if fold(&name) == handle { email.to_string() } else { name };
                Pick { insert: format!("@{handle} "), label, detail: format!("@{handle}"), email: email.to_string(), ..Default::default() }
            })
        })
        .collect();
    people.push(Pick { insert: "@room ".into(), label: tr("todos na sala").into(), detail: "@room".into(), ..Default::default() });
    let items: Vec<Pick> = people
        .into_iter()
        .filter(|p| query.is_empty() || p.detail[1..].starts_with(&query) || fold(&p.label).contains(&query))
        .take(8)
        .collect();
    Some((i - 1, items))
}

/// `#sal` before the caret (the web's roomPicks): after a space, `(` or the start. Your rooms whose title has it (up
/// to 8), then this room's open threads (up to 12 in all); each inserts its link. Returns where the `#` sits.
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
        .filter(|(_, t)| matches(t))
        .take(8)
        .map(|(id, t)| Pick { insert: format!("{}/b/{id} ", places.origin), label: t.clone(), room: Some(id.clone()), ..Default::default() })
        .collect();
    for (id, t) in places.threads {
        if items.len() >= 12 {
            break;
        }
        if t.trim().is_empty() || !matches(t) {
            continue;
        }
        let link = format!("{}/b/{}?t={} ", places.origin, places.here.0, crate::person::url_encode(id));
        items.push(Pick { insert: link, label: t.clone(), room: Some(places.here.0.to_string()), parent: Some(places.here.1.to_string()), ..Default::default() });
    }
    (!items.is_empty()).then(|| (i - 1, items))
}

/// The handles the field draws as mentions (the web's knownMention): the room's people, @room, and agents
/// (`agent`, `claude`, `codex`, with an optional `-N`).
pub fn known_handles(members: &[String]) -> Vec<String> {
    let mut known: Vec<String> = members
        .iter()
        .map(|m| match m.split_once(' ') {
            Some((_, h)) if !h.trim().is_empty() => h.trim().trim_start_matches('@').to_lowercase(),
            _ => fold(m.split('@').next().unwrap_or("")),
        })
        .collect();
    known.push("room".into());
    known
}

fn agent_handle(h: &str) -> bool {
    let (base, n) = h.split_once('-').map_or((h, None), |(b, n)| (b, Some(n)));
    matches!(base, "agent" | "claude" | "codex") && n.is_none_or(|n| (1..=3).contains(&n.len()) && n.chars().all(|c| c.is_ascii_digit()))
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
            if !h.is_empty() && (known.contains(&h) || agent_handle(&h)) {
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
                Up::Uploading => (mime_for(&f.name).unwrap_or("").to_string(), 0, "uploading"),
                Up::Failed(_) => (mime_for(&f.name).unwrap_or("").to_string(), 0, "error"),
            };
            parts.push(format!("{} ({ty}, {size} bytes; {phase})", f.name));
        }
        parts.retain(|p| !p.is_empty());
        parts.join("\n\n")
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
        self.parked.insert(old, std::mem::take(&mut self.files));
        let back = self.drafts.remove(key).unwrap_or_default();
        (*draft, *reply) = (back.text, back.reply);
        self.error = None;
        self.files = self.parked.remove(key).unwrap_or_default();
        self.picker = None;
        self.menu = false;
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
        let Some(mime) = mime_for(&name) else { return };
        self.error = None;
        self.next += 1;
        let id = self.next;
        let thumb = mime
            .starts_with("image/")
            .then(|| emoji::decode(&bytes))
            .flatten()
            .map(|img| ctx.load_texture(format!("attach-{id}"), img, egui::TextureOptions::LINEAR));
        let bytes = Arc::new(bytes);
        self.files.push(Attachment { id, name: name.clone(), state: Up::Uploading, thumb, source: Some((room.to_string(), mime, bytes.clone())) });
        upload(jobs, id, room, name, mime, bytes);
    }

    /// A card whose upload failed (scripted runs: `DECO_COMPOSER_DEMO=attach-failed`).
    pub fn seed_failed(&mut self, room: &str, name: &str, error: &str) {
        self.next += 1;
        let source = Some((room.to_string(), mime_for(name).unwrap_or("text/plain"), Arc::new(b"oi".to_vec())));
        self.files.push(Attachment { id: self.next, name: name.into(), state: Up::Failed(error.into()), thumb: None, source });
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
                Ok(_) => Up::Failed("failed".into()),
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
    fn picks(&self, draft: &str, members: &[String], names: &HashMap<String, String>, me: &str, places: &Places) -> Option<(usize, Vec<Pick>)> {
        if self.closed_for.as_deref() == Some(draft) {
            return None;
        }
        mention_picks(draft, self.caret, members, names, me).or_else(|| room_picks(draft, self.caret, places)).or_else(|| {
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

/// Puts the caret at char `at` of `draft` (the stored text: in the field, after a chip it is past the chip's token)
/// and keeps the focus in the field.
fn set_caret(ctx: &egui::Context, id: egui::Id, draft: &str, at: usize) {
    let view = field_view(draft, &crate::md::field_links(draft));
    let at = to_view(&view, at);
    select(ctx, id, at, at);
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
    fn thread_key(&self) -> String {
        let t = match &self.view {
            View::Main => "main",
            View::Epic(e) => e,
        };
        format!("{}:{t}", self.room_id.as_deref().unwrap_or(""))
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
        let key = self.thread_key();
        self.comp.switch(&key, &mut self.draft, &mut self.acts.reply);
        let id = egui::Id::from("composer");
        let ctx = ui.ctx().clone();
        let c = crate::ds::colors(&ctx);
        let focused = ctx.memory(|m| m.has_focus(id));
        self.composer_input(&ctx, focused);
        // the places a link in the field can be a chip of (the messages set them too, after the composer is drawn)
        if let Some(room) = &self.room {
            crate::md::set_epics(room.epics.iter().map(|e| (e.id.clone(), e.title.clone())));
            crate::md::set_places(&jobs::origin(), &room.room_id, self.rooms.iter().map(|r| (r.room_id.clone(), r.title.clone(), r.icon)));
        }
        let (members, names) = self.room.as_ref().map(|r| (r.members.clone(), crate::panels::names(r))).unwrap_or_default();
        let rooms: Vec<(String, String)> = self.rooms.iter().map(|r| (r.room_id.clone(), r.title.clone())).collect();
        let (here_id, here_title, threads) = self
            .room
            .as_ref()
            .map(|r| {
                let open = r.epics.iter().filter(|e| e.status != "done" && e.status != "dismissed").map(|e| (e.id.clone(), e.title.clone())).collect::<Vec<_>>();
                (r.room_id.clone(), r.title.clone(), open)
            })
            .unwrap_or_default();
        let origin = jobs::origin();
        let places = Places { rooms: &rooms, here: (&here_id, &here_title), threads: &threads, origin: &origin };
        let picks = if focused { self.comp.picks(&self.draft, &members, &names, &self.me, &places) } else { None };
        let known = known_handles(&members);
        let mut chosen: Option<usize> = None;
        let mut emoji_rect = egui::Rect::NOTHING;
        // COMPOSER_FRAME md: px-2 pt-1 pb-2, inside COMPOSER_SLOT (mr-2 px-2)
        egui::Panel::bottom("composer")
            .frame(Frame::new().fill(p.background).inner_margin(Margin { left: 16, right: 24, top: 4, bottom: 8 }))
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
                // COMPOSER_BOX: rounded-xl bg-muted; focus-within: inset 0 0 0 1px var(--vb-input) (no ring at rest)
                let card = Frame::new()
                    .fill(p.muted)
                    .corner_radius(radius::XL)
                    .stroke(Stroke::new(1.0, if focused { p.input } else { Color32::TRANSPARENT }))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 0.0;
                        self.reply_bar(ui, p);
                        if !self.comp.files.is_empty() {
                            self.chips(ui, p);
                        }
                        ui.visuals_mut().weak_text_color = Some(p.subtle_fg); // the placeholder's colour
                        // COMPOSER_ROW: min-h-14 px-1.5 py-3 (the 1 px ring is in the frame's size)
                        Frame::new().inner_margin(Margin::symmetric(5, 11)).show(ui, |ui| {
                            // ponytail: centred, not bottom-aligned, while the field grows (egui's Align::Max takes the panel's height)
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0; // gap-0.5
                                // FIELD_ICON: ghost, muted-foreground, hover secondary-hover + foreground; open: the hover look
                                let field_icon = |ui: &mut egui::Ui, icon: Icon, tip: &str, open: bool| {
                                    let b = crate::ds::button::Button::icon(icon, tip).size(crate::ds::button::Size::Icon).color(p.muted_fg).hover(c.secondary_hover, p.foreground);
                                    ui.add(if open { b.pin(crate::ds::button::Pin::Hover) } else { b })
                                };
                                let more = field_icon(ui, Icon::Plus, tr("Mais opções"), self.comp.menu);
                                self.hits.insert("composer_more".into(), more.rect);
                                if more.clicked() {
                                    self.comp.menu = !self.comp.menu;
                                }
                                let w = ui.available_width() - 3.0 * 32.0 - 3.0 * 2.0;
                                // FIELD_TYPE px-1.5, and the line centred in the 32 px control (min-h-8)
                                let field_font = FontId::proportional(15.0);
                                let row_h = ui.fonts_mut(|f| f.row_height(&field_font));
                                let pad_y = ((32.0 - row_h) / 2.0).round().max(0.0) as i8;
                                // the field edits a view of the draft where a room/thread link is its chip's token
                                // (fieldview.rs): keys next to a token, a caret never inside one, a copy with the link
                                let view = field_view(&self.draft, &crate::md::field_links(&self.draft));
                                for t in &view.tokens {
                                    self.comp.known.insert(t.text.clone(), t.url.clone());
                                }
                                if focused {
                                    self.token_keys(&ctx, id, &view);
                                }
                                let mut buf = view.text.clone();
                                let tokens: Vec<(usize, usize)> = view.tokens.iter().map(|t| (t.from, t.to)).collect();
                                // a known @mention is the chat's purple text on a purple/15 pill (ChatField's mirror)
                                let spans = mention_spans(&buf, &known);
                                let pill_text = c.brand_purple_text;
                                let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                                    let text = buf.as_str();
                                    let mut job = egui::text::LayoutJob::default();
                                    let plain = egui::TextFormat::simple(field_font.clone(), p.foreground);
                                    let marked = egui::TextFormat::simple(field_font.clone(), pill_text);
                                    let byte = |ci: usize| text.char_indices().nth(ci).map_or(text.len(), |(b, _)| b);
                                    let mut at = 0;
                                    // the mentions and, while the text is the view's, the chips' names
                                    let mut marks = mention_spans(text, &known);
                                    if text == view.text {
                                        marks.extend(tokens.iter().copied());
                                        marks.sort();
                                    }
                                    for &(a, b) in &marks {
                                        let (a, b) = (byte(a), byte(b));
                                        if a < at {
                                            continue;
                                        }
                                        job.append(&text[at..a], 0.0, plain.clone());
                                        job.append(&text[a..b], 0.0, marked.clone());
                                        at = b;
                                    }
                                    job.append(&text[at..], 0.0, plain);
                                    job.wrap.max_width = wrap;
                                    ui.fonts_mut(|f| f.layout_job(job))
                                };
                                // FIELD: max-h-64 (256 px) on a computer, then it scrolls inside
                                // (the scroll area takes the field's height of the last frame, up to 256: egui's own
                                // minimum would hold an empty field at 64)
                                let last_h = ctx.data(|d| d.get_temp::<f32>(egui::Id::new("composer_field_h"))).unwrap_or(32.0);
                                let out = egui::ScrollArea::vertical().id_salt("composer_field").max_height(256.0).min_scrolled_height(last_h.min(256.0)).auto_shrink([true, true]).show(ui, |ui| {
                                let pills = ui.painter().add(egui::Shape::Noop);
                                let out = egui::TextEdit::multiline(&mut buf)
                                    .id(id)
                                    .hint_text(RichText::new(tr("Mensagem…")).size(15.0))
                                    .font(field_font.clone())
                                    // egui 0.36 takes the padding from the frame when one is given (margin() is then ignored)
                                    .frame(Frame::NONE.inner_margin(Margin::symmetric(6, pad_y)))
                                    .min_size(vec2(0.0, 32.0))
                                    .desired_rows(1)
                                    .desired_width(w)
                                    .layouter(&mut layouter)
                                    .show(ui);
                                // rounded-sm bg-brand-purple/15 with ring-2 of the same: one rect 2 px out
                                let fill = c.brand_purple.gamma_multiply(0.15);
                                let mut shapes = vec![];
                                for (a, b) in spans {
                                    let ra = out.galley.pos_from_cursor(egui::text::CCursor::new(a));
                                    let rb = out.galley.pos_from_cursor(egui::text::CCursor::new(b));
                                    if (ra.center().y - rb.center().y).abs() < 1.0 {
                                        let r = egui::Rect::from_min_max(ra.left_top(), rb.right_bottom()).translate(out.galley_pos.to_vec2()).expand(2.0);
                                        shapes.push(egui::Shape::rect_filled(r, radius::SM + 2.0, fill));
                                    }
                                }
                                // a chip: rounded-md ring-3 bg-brand-purple/15, its mark (16 px) at left-0.5
                                if buf == view.text {
                                    for t in &view.tokens {
                                        let ra = out.galley.pos_from_cursor(egui::text::CCursor::new(t.from));
                                        let rb = out.galley.pos_from_cursor(egui::text::CCursor::new(t.to));
                                        if (ra.center().y - rb.center().y).abs() >= 1.0 {
                                            continue;
                                        }
                                        let r = egui::Rect::from_min_max(ra.left_top(), rb.right_bottom()).translate(out.galley_pos.to_vec2()).expand(3.0);
                                        shapes.push(egui::Shape::rect_filled(r, radius::MD + 3.0, fill));
                                        let mark = egui::Rect::from_min_size(pos2(r.left() + 3.0 + 2.0, r.center().y - 8.0), Vec2::splat(16.0));
                                        match &t.chip {
                                            crate::md::Chip::Room { id, title, icon } => {
                                                crate::avatar::paint_room(ui.ctx(), ui.painter(), mark, title, 4.0, icon.map(|v| (id.as_str(), v)));
                                            }
                                            crate::md::Chip::Thread { .. } => icons::paint(ui.painter(), mark, Icon::MessageCircle, 16.0, pill_text.gamma_multiply(0.7)),
                                        }
                                    }
                                }
                                ui.painter().set(pills, egui::Shape::Vec(shapes));
                                out
                                }).inner;
                                let field_h = out.response.rect.height();
                                if (field_h - last_h).abs() > 0.5 {
                                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("composer_field_h"), field_h));
                                    ctx.request_repaint();
                                }
                                // the edited view back to the draft: the links the tokens stand for, the caret with them
                                if buf != view.text {
                                    let (stored, swaps) = from_view(&view, &buf, &self.comp.known);
                                    self.draft = stored;
                                    if let Some(c) = out.cursor_range {
                                        let (a, b) = (map_caret(&swaps, c.secondary.index.0), map_caret(&swaps, c.primary.index.0));
                                        self.comp.caret = b;
                                        // the text became tokens differently (a pasted link is a chip now): the caret where it was
                                        let next = field_view(&self.draft, &crate::md::field_links(&self.draft));
                                        if next.text != buf {
                                            select(&ctx, id, to_view(&next, a), to_view(&next, b));
                                        }
                                    }
                                } else if let Some(c) = out.cursor_range {
                                    self.comp.caret = to_stored(&view, c.primary.index.0);
                                }
                                if let Some(c) = out.cursor_range {
                                    // the formatting shortcuts, while you select text (nobody found them with no hint)
                                    if focused && c.primary.index != c.secondary.index {
                                        format_hints(&ctx, out.response.rect, p);
                                    }
                                }
                                if out.response.changed() {
                                    self.comp.closed_for = None;
                                }
                                self.hits.insert("composer".into(), out.response.rect);
                                let em = field_icon(ui, Icon::Smile, tr("Emoji"), self.comp.picker.is_some());
                                emoji_rect = em.rect;
                                self.hits.insert("emoji_button".into(), em.rect);
                                if em.clicked() {
                                    self.comp.picker = if self.comp.picker.is_some() { None } else { Some(String::new()) };
                                }
                                field_icon(ui, Icon::Mic, tr("Ditar (em breve)"), false);
                                // variant default, rounded-full; disabled (40 %) until there is something to send
                                let ready = (!self.draft.trim().is_empty() || !self.comp.files.is_empty()) && self.comp.ready_files().is_some();
                                let send = ui.add(crate::ds::button::Button::icon(Icon::ArrowUp, tr("Enviar")).variant(crate::ds::button::Variant::Default).size(crate::ds::button::Size::Icon).enabled(ready));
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
                self.orphan_strip(ui, p);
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
                            set_caret(&ctx, id, &self.draft, to);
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
                // the suggestions (listbox): bottom-full left-3 of the composer strip, rounded-xl bg-popover p-1
                // shadow-edge-raised; options min-h-8 rounded-lg px-2 py-1.5 gap-2, the selected one bg-accent
                if let Some((start, items)) = &picks {
                    if !items.is_empty() {
                        let font = |w: u16, s: f32| crate::ds::font(s, w);
                        let max_w = ui.available_width() - 16.0;
                        let lay = |ui: &egui::Ui, pick: &Pick| {
                            // a person: their name (medium) then @handle (small, muted); @room: "@room" (bold) then the label;
                            // an emoji: :name: (muted)
                            let (a, b) = match (pick.emoji, pick.email.is_empty()) {
                                // a thread: its room (medium, muted) then › and its title; a room: its title (medium)
                                _ if pick.parent.is_some() => ((pick.parent.clone().unwrap_or_default(), font(500, 14.0), p.muted_fg), Some((pick.label.clone(), font(500, 14.0), p.foreground))),
                                _ if pick.room.is_some() => ((pick.label.clone(), font(500, 14.0), p.foreground), None),
                                (Some(_), _) => ((pick.label.clone(), font(400, 14.0), p.muted_fg), None),
                                (None, false) => ((pick.label.clone(), font(500, 14.0), p.foreground), Some((pick.detail.clone(), font(400, 12.0), p.muted_fg))),
                                (None, true) => ((pick.detail.clone(), font(700, 14.0), p.foreground), Some((pick.label.clone(), font(400, 12.0), p.muted_fg))),
                            };
                            // truncated so a long name stays inside the popover in a narrow window
                            let room = (max_w - 8.0 - 24.0 - 8.0 - 8.0).max(40.0);
                            let one = |t: String, f: FontId, c: Color32, w: f32| {
                                let mut job = egui::text::LayoutJob::simple_singleline(t, f, c);
                                job.wrap = egui::text::TextWrapping::truncate_at_width(w.max(20.0));
                                ui.fonts_mut(|fo| fo.layout_job(job))
                            };
                            let ga = one(a.0, a.1, a.2, room * if b.is_some() { 0.65 } else { 1.0 });
                            let left = room - ga.size().x - 8.0;
                            let gb = b.map(|b| one(b.0, b.1, b.2, left));
                            (ga, gb)
                        };
                        let anchor = top + vec2(4.0, -4.0);
                        let area = egui::Area::new(egui::Id::new("composer_picks")).order(egui::Order::Foreground).pivot(Align2::LEFT_BOTTOM).fixed_pos(anchor);
                        area.show(&ctx, |ui| {
                            let shadow = ui.painter().add(egui::Shape::Noop);
                            let inner = Frame::new().fill(p.popover).corner_radius(radius::XL).inner_margin(Margin::same(4)).show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                let laid: Vec<_> = items.iter().map(|pick| lay(ui, pick)).collect();
                                let lead = 24.0;
                                let row_w = laid
                                    .iter()
                                    .map(|(a, b)| 8.0 + lead + 8.0 + a.size().x + b.as_ref().map_or(0.0, |b| 8.0 + b.size().x) + 8.0)
                                    .fold(0.0_f32, f32::max)
                                    .min(max_w);
                                // max-h-64 overflow-auto: past 8 rows the list scrolls, the picked row kept in view
                                let at_id = egui::Id::new("composer_picks_at");
                                let at = self.comp.pick_at % items.len();
                                let moved = ui.data_mut(|d| {
                                    let was = d.get_temp::<usize>(at_id);
                                    d.insert_temp(at_id, at);
                                    was.is_some_and(|w| w != at)
                                });
                                egui::ScrollArea::vertical().id_salt("composer_picks_scroll").max_height(256.0 - 8.0).show(ui, |ui| {
                                for (i, (pick, (ga, gb))) in items.iter().zip(laid).enumerate() {
                                    let sel = i == self.comp.pick_at % items.len();
                                    let (r, resp) = ui.allocate_exact_size(vec2(row_w, 32.0), Sense::click());
                                    if sel && moved {
                                        resp.scroll_to_me(None);
                                    }
                                    if sel || resp.hovered() {
                                        ui.painter().rect_filled(r, radius::LG, p.accent);
                                    }
                                    let x = r.left() + 8.0;
                                    let lead_rect = egui::Rect::from_min_size(pos2(x, r.center().y - lead / 2.0), Vec2::splat(lead));
                                    match pick.emoji {
                                        // w-6 text-lg
                                        Some(e) => emoji::paint(ui, egui::Rect::from_center_size(lead_rect.center(), Vec2::splat(18.0)), e),
                                        // a room's mark (2xs, 16 px); a thread: message-circle 16 muted
                                        None if pick.room.is_some() => {
                                            let r16 = egui::Rect::from_center_size(lead_rect.center(), Vec2::splat(16.0));
                                            if pick.parent.is_some() {
                                                icons::paint(ui.painter(), r16, Icon::MessageCircle, 16.0, p.muted_fg);
                                            } else {
                                                crate::avatar::paint_room(ui.ctx(), ui.painter(), r16, &pick.label, 4.0, None);
                                            }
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
                                    ui.painter().galley(pos2(tx, r.center().y - ga.size().y / 2.0), ga, p.foreground);
                                    if let Some(gb) = gb {
                                        let mut bx = tx + aw + 8.0;
                                        if pick.parent.is_some() {
                                            // chevron-right 14, -mx-0.5 inside the gap-2
                                            icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(tx + aw + 6.0 + 6.0, r.center().y), Vec2::splat(14.0)), Icon::ChevronRight, 14.0, p.muted_fg);
                                            bx = tx + aw + 6.0 + 12.0 + 6.0;
                                        }
                                        ui.painter().galley(pos2(bx, r.center().y - gb.size().y / 2.0), gb, p.muted_fg);
                                    }
                                    if i == 0 {
                                        self.hits.insert("pick_first".into(), r);
                                    }
                                    if resp.clicked() {
                                        chosen = Some(i);
                                    }
                                }
                                });
                            });
                            let rect = inner.response.rect;
                            let dark = crate::ds::is_dark(ui.ctx());
                            let shapes = crate::ds::elevation::outer(rect, radius::XL, &crate::ds::elevation::edge_raised(dark, c));
                            ui.painter().set(shadow, egui::Shape::Vec(shapes));
                        });
                        if let Some(i) = chosen {
                            let to = splice(&mut self.draft, *start, self.comp.caret, &items[i].insert);
                            self.comp.caret = to;
                            set_caret(&ctx, id, &self.draft, to);
                        }
                    }
                }
            });
        self.emoji_picker(&ctx, id, emoji_rect, p);
        self.poll_dialog(&ctx, p);
        self.orphan_review(&ctx, p);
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

    /// The attachments (AttachmentCards.svelte): `px-2 pt-2 gap-2` above the row, one 128 px card each (rounded-control
    /// bg-card p-2 shadow-edge, gap-1): an image's 80 px preview (rounded-sm, cover) or a file icon, the name (text-xs,
    /// wrapping), its status (muted), and a 24 px round × at the top right (bg-card shadow-edge).
    fn chips(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let (mut remove, mut retry) = (None, None);
        let (c, dark) = (crate::ds::colors(ui.ctx()), crate::ds::is_dark(ui.ctx()));
        Frame::new().inner_margin(Margin { left: 8, right: 8, top: 8, bottom: 0 }).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for f in &self.comp.files {
                    let text_w = 112.0;
                    // the name and the status at the app's 14 px (the web's are text-xs)
                    let name = ui.painter().layout(f.name.clone(), FontId::proportional(14.0), p.foreground, text_w);
                    // role=status text-muted-foreground, an error's words too (composerError)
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
                        let at = egui::Rect::from_min_size(pos2(r.left() + 8.0, y + nh + 4.0 + sh + 4.0), vec2(112.0, crate::ds::button::Size::Sm.height()));
                        // its label is wider than the w-32 card, as on the web: the button stays inside the card
                        let clip = ui.clip_rect();
                        ui.set_clip_rect(r.intersect(clip));
                        let b = ui.put(at, crate::ds::button::Button::new(tr("Tentar novamente")).variant(crate::ds::button::Variant::Outline).size(crate::ds::button::Size::Sm));
                        ui.set_clip_rect(clip);
                        self.hits.entry("attachment_retry".into()).or_insert(b.rect);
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

    /// Keys and the caret around the field's chips (ChatField's mentionKeydown, snapSelection, clip): Backspace/Delete
    /// next to one select it whole (the delete then takes it), ←/→ jump over it, the caret never stays inside one,
    /// and a copy or cut of one is its link.
    fn token_keys(&mut self, ctx: &egui::Context, id: egui::Id, view: &FieldView) {
        if view.tokens.is_empty() {
            return;
        }
        let Some(st) = egui::TextEdit::load_state(ctx, id) else { return };
        let Some(r) = st.cursor.char_range() else { return };
        let (a, b) = (r.secondary.index.0, r.primary.index.0);
        if a == b {
            let key = ctx.input(|i| {
                [Key::Backspace, Key::Delete, Key::ArrowLeft, Key::ArrowRight].into_iter().find(|k| i.key_pressed(*k) && i.modifiers.is_none())
            });
            match key.and_then(|k| token_key(view, a, k).map(|t| (k, t))) {
                Some((_, TokenKey::Select(f, t))) => return select(ctx, id, f, t),
                Some((k, TokenKey::Move(to))) => {
                    ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
                    return select(ctx, id, to, to);
                }
                None => {}
            }
        }
        let back = ctx.input(|i| i.key_down(Key::ArrowLeft));
        let (sa, sb) = snap(view, a.min(b), a.max(b), back);
        if (sa, sb) != (a.min(b), a.max(b)) {
            if a <= b { select(ctx, id, sa, sb) } else { select(ctx, id, sb, sa) }
        }
        if a != b {
            let cut = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Cut)));
            let copy = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)));
            let crosses = view.tokens.iter().any(|t| t.from < a.max(b) && t.to > a.min(b));
            if (cut || copy) && crosses {
                ctx.copy_text(stored_slice(view, &self.draft, a, b));
                ctx.input_mut(|i| {
                    i.events.retain(|e| !matches!(e, egui::Event::Copy | egui::Event::Cut));
                    if cut {
                        i.events.push(egui::Event::Key { key: Key::Backspace, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE });
                    }
                });
            }
        }
    }

    /// A Markdown shortcut or a URL pasted over the selection (mdkeys.rs), before the field reads the events: the
    /// text changes and the selection lands where the web's does.
    fn markdown_keys(&mut self, ctx: &egui::Context, id: egui::Id) {
        let Some(st) = egui::TextEdit::load_state(ctx, id) else { return };
        let Some(r) = st.cursor.char_range() else { return };
        let view = field_view(&self.draft, &crate::md::field_links(&self.draft));
        let (a, b) = (to_stored(&view, r.secondary.index.0), to_stored(&view, r.primary.index.0));
        let mut edit: Option<Option<mdkeys::MarkEdit>> = None;
        let draft = &self.draft;
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                if edit.is_some() {
                    return true;
                }
                match e {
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
        self.draft = mdkeys::edited(&self.draft, &e);
        let (s0, s1) = e.selection;
        let next = field_view(&self.draft, &crate::md::field_links(&self.draft));
        select(ctx, id, to_view(&next, s0), to_view(&next, s1));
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
                set_caret(ctx, field, &self.draft, to);
            }
            None if !shown.dismissed => self.comp.picker = Some(query),
            None => {}
        }
    }
}

struct Dismissed {
    dismissed: bool,
}

/// The web's EmojiPicker on a computer: a popover over the button that opened it (side top, align end, 6 away),
/// w-80 p-3 gap-2: the search (the DS Input, the popover's full width), then the grid (38 px columns that stretch,
/// gap-1, max-h-60) of ghost buttons; Enter picks the first. Nothing matches: the grid is empty (the web shows no
/// message). Returns the pick and whether Esc or a click outside closed it.
pub(crate) fn emoji_popover(ctx: &egui::Context, key: &str, anchor: egui::Rect, query: &mut String, p: &Palette, hits: &mut HashMap<String, egui::Rect>) -> (Option<&'static str>, bool) {
    let mut pick = None;
    let inner_w = 320.0 - 24.0;
    let shown = crate::ds::popover::Popover::new(egui::Id::new(key), anchor)
        .side(Side::Top, 6.0)
        .align(crate::ds::float::Align::End)
        .width(Some(320.0))
        .pad(Vec2::splat(12.0))
        .show(ctx, |ui| {
            ui.set_width(inner_w);
            ui.spacing_mut().item_spacing.y = 8.0;
            let search = crate::ds::input::Input::new(query).id(egui::Id::new((key, "search"))).hint(tr("Buscar emoji…")).width(inner_w).show(ui).response;
            if !search.has_focus() && query.is_empty() {
                search.request_focus();
            }
            hits.insert(format!("{key}_search"), search.rect);
            let picks = emoji::picks(query);
            if search.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                pick = picks.first().map(|(e, _)| *e);
            }
            if picks.is_empty() {
                return;
            }
            egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                let cols = ((inner_w + 4.0) / (38.0 + 4.0)).floor().max(1.0);
                // under the row's width, so float rounding never wraps at cols - 1
                let cell = vec2(((inner_w - (cols - 1.0) * 4.0) / cols - 0.5).floor(), 36.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    for (i, (e, name)) in picks.iter().enumerate() {
                        let (r, resp) = ui.allocate_exact_size(cell, Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(r, radius::BUTTON, p.accent);
                        }
                        emoji::paint(ui, egui::Rect::from_center_size(r.center(), Vec2::splat(20.0)), e);
                        if i == 0 {
                            hits.insert("emoji_first".into(), r);
                        }
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(format!(":{name}:")).clicked() {
                            pick = Some(*e);
                        }
                    }
                });
            });
        });
    (pick, shown.dismissed)
}

/// The clipboard's image as PNG, when it holds an image and no text (text pastes into the field as usual).
#[cfg(any(target_os = "macos", windows))]
/// Sends a file to the room as the person; the answer comes back as `Ev::Uploaded(id, …)`.
fn upload(jobs: &jobs::Jobs, id: u64, room: &str, name: String, mime: &'static str, bytes: Arc<Vec<u8>>) {
    let room = room.to_string();
    jobs.write(Job::Upload(id), jobs::origin(), move |p| p.upload(&room, &name, mime, Arc::unwrap_or_clone(bytes)));
}

/// The files copied in Finder / Explorer (a paste of them attaches them, as the web's clipboardData.files).
fn clipboard_files() -> Vec<std::path::PathBuf> {
    arboard::Clipboard::new().ok().and_then(|mut c| c.get().file_list().ok()).unwrap_or_default()
}

/// ChatField's format hints: over the field's left edge (`bottom-full left-0 mb-2`), `rounded-lg border bg-popover
/// px-2 py-1 shadow-sm`, gap-3 between "⌘B Negrito"…, the keys `font-medium text-foreground`, the words muted; at the
/// app's 14 px (the web's is text-xs).
fn format_hints(ctx: &egui::Context, field: egui::Rect, p: &Palette) {
    let c = crate::ds::colors(ctx);
    let dark = crate::ds::is_dark(ctx);
    let font = FontId::proportional(14.0);
    let mut job = egui::text::LayoutJob::default();
    for (n, (keys, label)) in mdkeys::hints().iter().enumerate() {
        let gap = if n == 0 { 0.0 } else { 12.0 };
        job.append(keys, gap, egui::TextFormat::simple(crate::ds::font(14.0, crate::ds::weight::MEDIUM), c.foreground));
        job.append(&format!(" {}", tr(label)), 0.0, egui::TextFormat::simple(font.clone(), p.muted_fg));
    }
    let g = ctx.fonts_mut(|f| f.layout_job(job));
    let size = g.size() + vec2(16.0, 8.0);
    let rect = egui::Rect::from_min_size(pos2(field.left(), field.top() - 8.0 - size.y), size);
    let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("format_hints"));
    let painter = ctx.layer_painter(layer);
    crate::ds::elevation::paint_outer(&painter, rect, radius::LG, &crate::ds::elevation::edge(dark, &c));
    painter.rect(rect, radius::LG, c.popover, Stroke::new(1.0, c.border), egui::StrokeKind::Inside);
    painter.galley(rect.min + vec2(8.0, 4.0), g, c.foreground);
}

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
    use super::*;
    use serde_json::json;
    #[test]
    fn mentions_like_the_web() {
        let members = vec!["ana@x.test @ana".to_string(), "joao.silva@x.test @joao".to_string()];
        let names = HashMap::from([("joao.silva@x.test".to_string(), "João Silva".to_string())]);
        let (at, items) = mention_picks("oi @jo", 6, &members, &names, "ana@x.test").unwrap();
        assert_eq!(at, 3);
        assert_eq!(items[0].insert, "@joao ");
        assert_eq!(items[0].label, "João Silva");
        let (_, all) = mention_picks("@", 1, &members, &names, "ana@x.test").unwrap();
        assert_eq!(all.iter().map(|p| p.detail.as_str()).collect::<Vec<_>>(), ["@joao", "@room"]); // not you
        assert!(mention_picks("a@jo", 4, &members, &names, "").is_none()); // an email, not a mention
        let mut s = "oi @jo".to_string();
        assert_eq!(splice(&mut s, 3, 6, "@joao "), 9);
        assert_eq!(s, "oi @joao ");
        assert_eq!(mime_for("Print 1.PNG"), Some("image/png"));
        assert_eq!(mime_for("x.exe"), None);
        assert_eq!(fold("João"), "joao");
        assert_eq!(file_issue("a.exe", 3), Some("type"));
        assert_eq!(file_issue("a.png", 0), Some("empty"));
        assert_eq!(file_issue("a.png", MAX_BYTES + 1), Some("size"));
        assert_eq!(file_issue("a.mp3", MAX_BYTES + 1), None);
        assert_eq!(crate::outbox::error_text("file-size: a.png"), format!("a.png: {}", tr("Arquivo maior que o limite: 10MB, ou 50MB para áudio.")));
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
        let bytes = Arc::new(vec![1u8, 2, 3]);
        c.files.push(Attachment { id: 1, name: "a.png".into(), state: Up::Uploading, thumb: None, source: Some(("r".into(), "image/png", bytes)) });
        c.uploaded(1, Err("error sending request: operation timed out".into()));
        assert!(matches!(&c.files[0].state, Up::Failed(e) if e == "timeout"));
        assert!(c.files[0].source.is_some(), "kept for Tentar novamente");
        assert_eq!(crate::outbox::upload_error_text("timeout"), tr("O upload não foi confirmado. Confira os arquivos antes de tentar novamente."));
        c.uploaded(1, Ok(json!({"id": "f1", "name": "a.png"})));
        assert!(matches!(c.files[0].state, Up::Ready(_)) && c.files[0].source.is_none(), "the room has it: no copy kept");
    }

    #[test]
    fn at_most_64_drafts_the_oldest_go() {
        let all: HashMap<String, Draft> = (0..70).map(|i| (format!("r:{i}"), Draft { text: "x".into(), reply: None, at: i })).collect();
        let k = kept(all);
        assert_eq!(k.len(), MAX_DRAFTS);
        assert!(!k.contains_key("r:5") && k.contains_key("r:6") && k.contains_key("r:69"));
    }
}
