//! "Ditar texto" (decocms/chat-ux `composer.dictation`; the web's web/features/composer/dictation.ts + speech.ts, its
//! audio path, decocms/chat#1730): what you say goes into the composer's field, never sent by itself.
//!
//! Started from the + menu's "Ditar texto", the mic in the field, or a hold of the space bar in the field (350 ms, the
//! web's SPEECH_HOLD_MS; a tap still types its space at once, and a hold takes it back). While it listens the composer
//! is a recording bar: "Descartar ditado" (trash) in the + menu's place, a red dot and the time, the mic as "Parar de
//! ditar", and "Ouvindo… Escape para parar." under the box. Parar de ditar (or letting the space go) sends the audio to
//! the server's transcription (`POST /api/books/<id>/stt?lang=&prompt=`, Whisper on Workers AI; the web's voiceApi.ts,
//! the room's people and threads as its prompt: drafts.ts `speechPrompt`) with "Refinando transcrição…", and the text
//! lands after the draft as it was when the dictation started (a space between). Esc stops and throws the audio away
//! (the web's `speech.cancel()`); "Descartar ditado" also puts the draft back as it was. Typing, another thread or another
//! room stops it the same way. Enter while it listens stops it and sends once the text is in (the web's `finish`).
//! No microphone (denied, none) keeps the draft and says "Sem acesso ao microfone."; anything else "Não deu para
//! ditar." (the snackbar, as the web's ComposerForm).
//!
//! The web previews the words with the browser's SpeechRecognition while you speak and Whisper refines them at the end.
//! On macOS the words show the same way, from the system's own recognizer on this Mac (speech_mac.rs: SFSpeechRecognizer
//! on-device, fed the dictation's audio; `Event::Partial`): they land after the draft as they come, freeze when it
//! stops, and Whisper's text replaces them (the web's refine); a transcription that fails or says nothing keeps them.
//! Without the recognizer (Windows, Linux; on a Mac: the permission refused, a language it has no on-device model for)
//! the text comes once, at the end, as before. Esc and "Descartar ditado" take the live words out again.
//! The microphone is the calls' own (call/media.rs `dictation_capture`: the platform audio device with AEC/NS/AGC, the
//! macOS permission), so a build without the `calls` feature (dev builds; every release has it) says "Não deu para
//! ditar.". Scripted runs never open the real microphone: `DECO_CALL_AUDIO` (a WAV) or silence, as calls.
//!
//! This file is the state machine and the backend's boundary (no egui): composer.rs draws it, tests drive it with a fake
//! backend.

// the microphone's side (Opened, Audio, the WAV) is built only with the `calls` feature (call/media.rs)
#![cfg_attr(not(feature = "calls"), allow(dead_code))]

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::Value;

/// How long a press of the space bar must last to dictate (speech.ts SPEECH_HOLD_MS).
pub const HOLD: Duration = Duration::from_millis(350);
/// The microphone must open within this (dictation.ts: 20 s, the system's permission prompt included).
pub const OPEN_MAX: Duration = Duration::from_secs(20);
/// After Parar de ditar, the recording must hand its audio over within this (dictation.ts: 5 s).
pub const STOP_MAX: Duration = Duration::from_secs(5);
/// The transcription must answer within this (dictation.ts: 20 s).
pub const REFINE_MAX: Duration = Duration::from_secs(20);
/// The most audio the server takes (shared/schemas.ts STT_AUDIO_MAX): past it the dictation fails, as the web's.
pub const AUDIO_MAX: usize = 4_000_000;
/// Less than this is no speech: nothing is sent (dictation.ts `blob.size < 2000`).
pub const AUDIO_MIN: usize = 2000;
/// The recording's rate: 16 kHz mono 16-bit, what Whisper hears (about 2 minutes fit in AUDIO_MAX).
pub const RATE: u32 = 16_000;

/// What the snackbar says (ComposerForm.svelte `voiceIssue`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Issue {
    /// The microphone was refused or there is none.
    NotAllowed,
    /// Anything else: the engine, the network, the transcription, a timeout, too long.
    Failed,
}

impl Issue {
    pub fn text(self) -> &'static str {
        match self {
            Issue::NotAllowed => "Sem acesso ao microfone.",
            Issue::Failed => "Não deu para ditar.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    /// The microphone is opening (the macOS prompt may be up): drawn as listening.
    Opening,
    /// Listening.
    Recording,
    /// Stopped: the audio is on its way to the transcription ("Refinando transcrição…").
    Refining,
}

/// What the backend hands back, by the dictation's ticket.
#[derive(Debug)]
pub enum Event {
    /// The microphone is on.
    Opened,
    /// The microphone was refused, or there is none.
    Denied,
    /// The recording failed (or grew past AUDIO_MAX).
    Failed,
    /// The recording, stopped: a WAV.
    Audio(Vec<u8>),
    /// The live recognizer's words so far (all of this dictation's, macOS): drawn after the draft while it listens.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only speech_mac.rs makes it
    Partial(String),
    /// The transcription's text, or why it failed.
    Text(Result<String, String>),
}

/// The microphone and the transcription. Each call answers on `tx` with its ticket; a ticket that is no longer the
/// dictation's is dropped there.
pub trait Backend {
    /// Opens the microphone for speech in `lang` ("pt", "en"): `Opened` (then `Partial`s while it listens, when a live
    /// recognizer runs, and after `stop` `Audio` or `Failed`), or `Denied` / `Failed`.
    fn open(&mut self, ticket: u64, lang: &str, tx: Sender<(u64, Event)>);
    /// Ends the recording and hands its audio over (`Audio`).
    fn stop(&mut self, ticket: u64);
    /// Drops the recording, if any: nothing more comes for it.
    fn release(&mut self);
    /// `POST /api/books/<room>/stt`: `Text`.
    fn transcribe(&mut self, ticket: u64, ask: Ask, tx: Sender<(u64, Event)>);
}

/// One transcription's request.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub room: String,
    pub lang: String,
    pub prompt: String,
    pub wav: Vec<u8>,
}

/// What the composer must do after a frame's `poll`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tick {
    /// The draft got the dictated text: the caret goes to its end.
    pub wrote: bool,
    /// Enter was pressed while it listened, and it ended: send now.
    pub send: bool,
}

/// The space bar's hold (speech.ts keydown/keyup): the space a tap types, written at once, and taken back by a hold.
#[derive(Clone, Debug, Default)]
struct Space {
    /// Down, not yet a hold.
    pending: bool,
    /// Down past HOLD: dictating until it goes up.
    held: bool,
    at: Option<Instant>,
    typed: Option<Typed>,
}

/// The tap's space: the draft before it and where, and the draft and caret after it.
#[derive(Clone, Debug)]
struct Typed {
    before: String,
    at: usize,
    after: String,
    caret: usize,
}

/// What a space bar's release (or another key while it is down) asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpaceUp {
    Nothing,
    /// A tap over a selection: its space was written now; the caret.
    Typed(usize),
    /// The end of a hold: Parar de ditar.
    Stop,
}

pub struct Dictation {
    backend: Box<dyn Backend>,
    tx: Sender<(u64, Event)>,
    rx: Receiver<(u64, Event)>,
    phase: Phase,
    ticket: u64,
    /// The composer and thread it writes to (another one stops it).
    key: String,
    room: String,
    lang: String,
    prompt: String,
    /// The draft when it started: the text lands after it; "Descartar ditado" puts it back.
    base: String,
    /// The draft as the dictation left it: any other change (typing) stops it.
    expected: String,
    /// The live recognizer's words in the draft (after `base`), if any: kept when the transcription fails.
    heard: String,
    /// When it started listening (the red dot's time).
    since: Option<Instant>,
    deadline: Option<Instant>,
    /// Enter while it listened: send once it ends with the text in.
    send_after: bool,
    issue: Option<Issue>,
    space: Space,
    /// DECO_DICTATION_DEMO: a state held for a screenshot, its time fixed.
    demo: Option<u64>,
    /// The last frame its composer was drawn (`seen`): one no longer on screen stops it (`unseen`).
    seen: u64,
}

impl Dictation {
    pub fn new(backend: Box<dyn Backend>) -> Self {
        let (tx, rx) = channel();
        Self {
            backend,
            tx,
            rx,
            phase: Phase::Idle,
            ticket: 0,
            key: String::new(),
            room: String::new(),
            lang: String::new(),
            prompt: String::new(),
            base: String::new(),
            expected: String::new(),
            heard: String::new(),
            since: None,
            deadline: None,
            send_after: false,
            issue: None,
            space: Space::default(),
            demo: None,
            seen: 0,
        }
    }

    /// `DECO_DICTATION_DEMO=listening|refining|live|live-refining` (scripted runs): that state, held, with nothing
    /// behind it; `live*` with the recognizer's words in the field (macOS's live text).
    pub fn demo(which: &str) -> Option<Self> {
        let phase = match which {
            "listening" | "live" => Phase::Recording,
            "refining" | "live-refining" => Phase::Refining,
            _ => return None,
        };
        let mut d = Self::new(Box::new(Null));
        d.phase = phase;
        d.demo = Some(if which.starts_with("live") { 7 } else { 4 });
        if which.starts_with("live") {
            d.heard = DEMO_HEARD.to_string();
        }
        Some(d)
    }

    /// Its composer is on screen in frame `pass`.
    pub fn seen(&mut self, pass: u64) {
        self.seen = pass;
    }

    /// Once a frame: the composer was not drawn in the last frames (a bar in its place, another screen): it stops, as
    /// the web's when its field goes away.
    pub fn unseen(&mut self, pass: u64) {
        if self.active() && self.seen + 2 < pass {
            self.cancel();
        }
    }

    #[cfg(test)]
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Listening (or opening the microphone): the recording bar, Esc stops.
    pub fn listening(&self) -> bool {
        matches!(self.phase, Phase::Opening | Phase::Recording)
    }

    pub fn refining(&self) -> bool {
        self.phase == Phase::Refining
    }

    pub fn active(&self) -> bool {
        self.phase != Phase::Idle
    }

    /// The red dot's time, "m:ss" (ChatField `clock`).
    pub fn clock(&self, now: Instant) -> String {
        let secs = self.demo.unwrap_or_else(|| self.since.map_or(0, |s| now.saturating_duration_since(s).as_secs()));
        format!("{}:{:02}", secs / 60, secs % 60)
    }

    /// The issue to say once (the snackbar).
    pub fn take_issue(&mut self) -> Option<Issue> {
        self.issue.take()
    }

    /// "Ditar texto", the mic, or a hold of the space bar: listens for `key`'s draft. Nothing while one is on.
    pub fn start(&mut self, now: Instant, key: &str, ask: (String, String, String), draft: &str) {
        if self.active() || self.demo.is_some() {
            return;
        }
        self.ticket += 1;
        self.phase = Phase::Opening;
        self.key = key.to_string();
        (self.room, self.lang, self.prompt) = ask;
        self.base = draft.to_string();
        self.expected = draft.to_string();
        self.heard.clear();
        self.since = None;
        self.send_after = false;
        self.issue = None;
        self.deadline = Some(now + OPEN_MAX);
        self.backend.open(self.ticket, &self.lang, self.tx.clone());
    }

    /// "Parar de ditar" (or the space bar let go): the audio goes to the transcription. Still opening: nothing to
    /// transcribe, it ends.
    pub fn stop(&mut self, now: Instant) {
        if self.demo.is_some() {
            return;
        }
        match self.phase {
            Phase::Opening => self.cancel(),
            Phase::Recording => {
                self.phase = Phase::Refining;
                self.deadline = Some(now + STOP_MAX);
                self.backend.stop(self.ticket);
            }
            _ => {}
        }
    }

    /// Enter while it listens: stop, and send once the text is in (nothing is sent if it fails or is cancelled).
    pub fn finish(&mut self, now: Instant) {
        if self.active() && self.demo.is_none() {
            self.send_after = true;
            self.stop(now);
        }
    }

    /// Esc, typing, another thread: it stops, its audio thrown away; the draft stays as it is.
    pub fn cancel(&mut self) {
        if self.demo.is_some() {
            return;
        }
        self.ticket += 1;
        if self.phase != Phase::Idle {
            self.backend.release();
        }
        self.phase = Phase::Idle;
        self.deadline = None;
        self.since = None;
        self.send_after = false;
        self.space.held = false;
    }

    /// Esc while it listens: it stops, its audio thrown away, and the live words it wrote leave the field (the draft
    /// as it was when it started; only while the field is as the dictation left it).
    pub fn escape(&mut self, draft: &mut String) {
        if self.listening() && self.demo.is_none() && !self.heard.is_empty() && *draft == self.expected {
            *draft = self.base.clone();
        }
        self.cancel();
    }

    /// The live words now in the field (none: no recognizer, or nothing heard yet).
    pub fn heard(&self) -> &str {
        &self.heard
    }

    /// "Descartar ditado": stops and puts the draft back as it was when the dictation started.
    pub fn discard(&mut self, draft: &mut String) {
        if self.active() && self.demo.is_none() {
            *draft = self.base.clone();
            self.cancel();
        }
    }

    /// Once a frame, with the composer on screen: its key and draft. Stops when the draft or the thread changed under it,
    /// times out, and takes the backend's answers.
    pub fn poll(&mut self, now: Instant, key: &str, draft: &mut String) -> Tick {
        let mut tick = Tick::default();
        if self.demo.is_some() && !self.heard.is_empty() && !draft.ends_with(&self.heard) {
            // the demo's live words, once, in the field it is drawn with
            *draft = joined(draft, &self.heard);
            tick.wrote = true;
        }
        if self.demo.is_some() || !self.active() {
            while self.rx.try_recv().is_ok() {}
            return tick;
        }
        if key != self.key || *draft != self.expected {
            self.cancel();
            return tick;
        }
        while let Ok((ticket, ev)) = self.rx.try_recv() {
            if ticket != self.ticket || !self.active() {
                continue;
            }
            match (self.phase, ev) {
                (Phase::Opening, Event::Opened) => {
                    self.phase = Phase::Recording;
                    self.since = Some(now);
                    self.deadline = None;
                }
                // the live words, while it listens only: they freeze when it stops (the web's preview.cancel() at
                // release), so a late one never races the transcription
                (Phase::Recording, Event::Partial(said)) => {
                    let said = said.trim();
                    let text = joined(&self.base, said);
                    if *draft != text {
                        *draft = text;
                        tick.wrote = true;
                    }
                    self.expected = draft.clone();
                    self.heard = said.to_string();
                }
                (_, Event::Denied) => self.fail(Issue::NotAllowed),
                (_, Event::Failed) => self.fail(Issue::Failed),
                (Phase::Refining, Event::Audio(wav)) if wav.len() > AUDIO_MAX => tick.send = self.unrefined("the recording is over the server's limit"),
                (Phase::Refining, Event::Audio(wav)) if wav.len() < AUDIO_MIN => tick.send = self.ended(),
                (Phase::Refining, Event::Audio(wav)) => {
                    self.deadline = Some(now + REFINE_MAX);
                    let ask = Ask { room: self.room.clone(), lang: self.lang.clone(), prompt: self.prompt.clone(), wav };
                    self.backend.transcribe(self.ticket, ask, self.tx.clone());
                }
                // Whisper's text replaces the live words (the web's refine); none said: the live words stay
                (Phase::Refining, Event::Text(Ok(text))) => {
                    let said = text.trim();
                    if !said.is_empty() {
                        let text = joined(&self.base, said);
                        if *draft != text {
                            *draft = text;
                            tick.wrote = true;
                        }
                        self.expected = draft.clone();
                    }
                    tick.send = self.ended();
                }
                (Phase::Refining, Event::Text(Err(e))) => tick.send = self.unrefined(&format!("transcription: {e}")),
                _ => {}
            }
        }
        if self.deadline.is_some_and(|d| now >= d) {
            if self.phase == Phase::Refining {
                tick.send |= self.unrefined("TIMEOUT: no transcription");
            } else {
                eprintln!("dictation: TIMEOUT in {:?}", self.phase);
                self.fail(Issue::Failed);
            }
        }
        tick
    }

    /// The transcription failed (or never came, or the audio was too long): the live words, when there are some, stay
    /// as the text (and Enter's send goes with them); with none, "Não deu para ditar.".
    fn unrefined(&mut self, why: &str) -> bool {
        eprintln!("dictation: {why}");
        if self.heard.is_empty() {
            self.fail(Issue::Failed);
            false
        } else {
            self.ended()
        }
    }

    /// When the next frame must come without input (a hold's 350 ms, a deadline, the clock's next second).
    pub fn wake_in(&self, now: Instant) -> Option<Duration> {
        let hold = self.space.at.filter(|_| self.space.pending).map(|t| t.saturating_duration_since(now));
        // listening, often enough for the live words to follow the voice
        let every = if self.phase == Phase::Recording { 120 } else { 250 };
        let tick = (self.active() && self.demo.is_none()).then_some(Duration::from_millis(every));
        [hold, tick].into_iter().flatten().min()
    }

    fn fail(&mut self, issue: Issue) {
        self.cancel();
        self.issue = Some(issue);
    }

    /// It ended on its own (text in, or nothing said): whether Enter asked to send.
    fn ended(&mut self) -> bool {
        let send = std::mem::take(&mut self.send_after);
        self.phase = Phase::Idle;
        self.deadline = None;
        self.since = None;
        self.backend.release();
        send
    }

    /// The space bar is down (or held: the keys it repeats are swallowed too).
    pub fn space_down_now(&self) -> bool {
        self.space.pending || self.space.held
    }

    /// The space bar went down in the field, no modifier, not a repeat: with no selection its space is typed at once;
    /// the caret after it. Starts the hold's 350 ms.
    pub fn space_down(&mut self, now: Instant, draft: &mut String, sel: (usize, usize)) -> Option<usize> {
        self.space = Space { pending: true, held: false, at: Some(now + HOLD), typed: None };
        if sel.0 != sel.1 {
            return None;
        }
        let before = draft.clone();
        let caret = splice(draft, sel.0, sel.0, " ");
        self.space.typed = Some(Typed { before, at: sel.0, after: draft.clone(), caret });
        Some(caret)
    }

    /// Past the hold's 350 ms: the tap's space comes back out (when the field is still as it left it) and the dictation
    /// should start. The caret to put back, and whether to start.
    pub fn space_tick(&mut self, now: Instant, draft: &mut String, caret: usize) -> Option<usize> {
        if !self.space.pending || self.space.at.is_none_or(|at| now < at) {
            return None;
        }
        self.space.pending = false;
        self.space.held = true;
        let mut at = caret;
        if let Some(t) = self.space.typed.take() {
            if *draft == t.after && caret == t.caret {
                *draft = t.before;
                at = t.at;
            }
        }
        Some(at)
    }

    /// The space bar went up (or another key came while it was down, `other`): a hold stops the dictation; a tap over
    /// a selection writes its space now (one with no selection was written at the press).
    pub fn space_up(&mut self, draft: &mut String, sel: (usize, usize), other: bool) -> SpaceUp {
        if self.space.held && !other {
            self.space.held = false;
            return SpaceUp::Stop;
        }
        if !self.space.pending {
            return SpaceUp::Nothing;
        }
        self.space.pending = false;
        self.space.at = None;
        if self.space.typed.take().is_some() {
            return SpaceUp::Nothing;
        }
        SpaceUp::Typed(splice(draft, sel.0.min(sel.1), sel.0.max(sel.1), " "))
    }

    /// The window lost the keyboard while the space bar was down: as if it went up.
    pub fn space_lost(&mut self) -> bool {
        let held = std::mem::take(&mut self.space.held);
        self.space = Space::default();
        held
    }
}

/// What the demo's live state shows in the field.
const DEMO_HEARD: &str = "vamos mover a entrega para sexta e avisar o time";

/// The dictated text after the draft: a space between when the draft ends in a word (the web's join).
fn joined(base: &str, said: &str) -> String {
    let sep = if base.is_empty() || said.is_empty() || base.ends_with(char::is_whitespace) { "" } else { " " };
    format!("{base}{sep}{said}")
}

/// The live recognizer's language for the app's (`lang`): Apple's recognizers are per region.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // the live recognizer is macOS's (speech_mac.rs)
pub fn locale(lang: &str) -> &'static str {
    match lang {
        "en" => "en-US",
        _ => "pt-BR",
    }
}

/// Whether the live recognizer runs (speech_mac.rs), from what the system says; anything but `Use` or `Ask` is the
/// Whisper-only dictation, with nothing said (the web, too, has no preview where the browser has no recognizer).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // the live recognizer is macOS's (speech_mac.rs)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LivePlan {
    /// Allowed: recognize.
    Use,
    /// Never asked: ask (the system's prompt) while the recording goes on; its audio waits for the answer.
    Ask,
    /// No live text: a scripted run, no usage text in Info.plist (asking would abort the app), no on-device
    /// recognizer for the language, or the permission refused / restricted.
    Off,
}

/// The authorization as SFSpeechRecognizerAuthorizationStatus counts it: 0 not determined, 1 denied, 2 restricted,
/// 3 authorized. Only the recognizer on this Mac is used (requiresOnDeviceRecognition): Apple's servers have a minute's
/// limit per request, and the audio already goes to one server, ours.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // the live recognizer is macOS's (speech_mac.rs)
pub fn live_plan(scripted: bool, usage_text: bool, on_device: bool, status: isize) -> LivePlan {
    if scripted || !usage_text || !on_device {
        return LivePlan::Off;
    }
    match status {
        3 => LivePlan::Use,
        0 => LivePlan::Ask,
        _ => LivePlan::Off,
    }
}

/// The live recognizer's results, made one text (speech_mac.rs). Each result is the words of the utterance so far; the
/// recognizer on a Mac may start over after a pause (the next results hold only the new words: macOS 14's on-device
/// behaviour), which it marks with the result's metadata (or `isFinal`), or not at all: what it heard before stays.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // the live recognizer is macOS's (speech_mac.rs)
#[derive(Clone, Debug, Default)]
pub struct Heard {
    /// The utterances it ended.
    done: String,
    /// The one going on.
    now: String,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // the live recognizer is macOS's (speech_mac.rs)
impl Heard {
    /// A result's text, and whether it ends its utterance: all the words so far.
    pub fn take(&mut self, text: &str, ended: bool) -> String {
        let t = text.trim();
        // a recognizer that kept the whole text after an utterance ended: the new part only
        let fresh = match t.strip_prefix(self.done.as_str()) {
            Some(rest) if !self.done.is_empty() => rest.trim(),
            _ => t,
        };
        if restarted(&self.now, fresh) {
            self.end();
        }
        self.now = fresh.to_string();
        let all = joined(&self.done, &self.now);
        if ended {
            self.end();
        }
        all
    }

    /// The utterance going on is over (also when the recognizer starts again: a new recognition's words come after).
    pub fn end(&mut self) {
        self.done = joined(&self.done, &self.now);
        self.now.clear();
    }
}

/// A result that starts over with no mark: much shorter than the last, and not from its first word.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // the live recognizer is macOS's (speech_mac.rs)
fn restarted(last: &str, new: &str) -> bool {
    let first = |s: &str| s.split_whitespace().next().unwrap_or("").to_lowercase();
    !last.is_empty() && !new.is_empty() && new.chars().count() * 2 < last.chars().count() && first(new) != first(last)
}

/// `with` in place of chars `from..to` of `s`; the char index after it.
fn splice(s: &mut String, from: usize, to: usize, with: &str) -> usize {
    let byte = |ci: usize| s.char_indices().nth(ci).map_or(s.len(), |(b, _)| b);
    let (a, b) = (byte(from), byte(to));
    s.replace_range(a..b, with);
    from + with.chars().count()
}

/// What the transcription expects to hear: the room's name, its people and its open threads (drafts.ts
/// `speechPrompt`), at most 600 characters.
pub fn prompt(title: &str, emails: &[&str], threads: &[&str]) -> String {
    let people: Vec<&str> = emails.iter().map(|e| e.split('@').next().unwrap_or(e)).collect();
    let threads: Vec<&str> = threads.iter().take(15).copied().collect();
    let all = format!("Conversa no deco.chat, sala {title}. Pessoas: {}. Threads: {}.", people.join(", "), threads.join("; "));
    all.chars().take(600).collect()
}

/// The transcription's language: the app's (the web's `locale.split("-")[0] || "pt"`).
pub fn lang(english: bool) -> &'static str {
    if english { "en" } else { "pt" }
}

/// `/api/books/<id>/stt`'s answer (shared/schemas.ts SttResult): `{ok: true, text}`.
pub fn said(v: &Value) -> Result<String, String> {
    match (v["ok"].as_bool(), v["text"].as_str()) {
        (Some(true), Some(t)) if t.chars().count() <= 65536 => Ok(t.to_string()),
        _ => Err(format!("unexpected answer: {}", v.to_string().chars().take(200).collect::<String>())),
    }
}

/// 16-bit mono PCM as a WAV file.
pub fn wav(pcm: &[i16], rate: u32) -> Vec<u8> {
    let data = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for s in pcm {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// The most samples a recording keeps: its WAV within AUDIO_MAX.
pub const SAMPLES_MAX: usize = (AUDIO_MAX - 44) / 2;

/// A backend that does nothing (the demo).
struct Null;

impl Backend for Null {
    fn open(&mut self, _: u64, _: &str, _: Sender<(u64, Event)>) {}
    fn stop(&mut self, _: u64) {}
    fn release(&mut self) {}
    fn transcribe(&mut self, _: u64, _: Ask, _: Sender<(u64, Event)>) {}
}

/// The app's backend: the calls' microphone (call/media.rs) on a thread of its own per dictation, and the
/// transcription as the person (person.rs, the saved session only: never a login from here).
pub struct Live {
    scripted: bool,
    /// The recording's control: 0 recording, 1 stop and hand the audio over, 2 drop it.
    ctl: Option<std::sync::Arc<std::sync::atomic::AtomicU8>>,
}

impl Live {
    pub fn new(scripted: bool) -> Self {
        Self { scripted, ctl: None }
    }
}

impl Backend for Live {
    fn open(&mut self, ticket: u64, lang: &str, tx: Sender<(u64, Event)>) {
        use std::sync::atomic::AtomicU8;
        self.release();
        let ctl = std::sync::Arc::new(AtomicU8::new(0));
        self.ctl = Some(ctl.clone());
        let scripted = self.scripted;
        let lang = lang.to_string();
        std::thread::Builder::new()
            .name("dictation".into())
            .spawn(move || record(scripted, ticket, &lang, ctl, tx))
            .map(|_| ())
            .unwrap_or_else(|e| eprintln!("dictation: no thread: {e}"));
    }

    fn stop(&mut self, _ticket: u64) {
        if let Some(c) = &self.ctl {
            c.store(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    fn release(&mut self) {
        if let Some(c) = self.ctl.take() {
            // a stopped one already handed its audio over: dropping it now changes nothing
            let _ = c.compare_exchange(0, 2, std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst);
        }
    }

    fn transcribe(&mut self, ticket: u64, ask: Ask, tx: Sender<(u64, Event)>) {
        let origin = crate::jobs::origin();
        std::thread::spawn(move || {
            let path = format!(
                "/api/books/{}/stt?lang={}&prompt={}",
                crate::person::url_encode(&ask.room),
                crate::person::url_encode(&ask.lang),
                crate::person::url_encode(&ask.prompt)
            );
            let r = crate::person::saved(&origin, |p| p.api_post_bytes(&path, "audio/wav", ask.wav)).map_err(|e| format!("{e:#}")).and_then(|v| said(&v));
            let _ = tx.send((ticket, Event::Text(r)));
        });
    }
}

/// The recording, on the dictation's thread; on macOS the live recognizer hears the same audio as it comes (one
/// microphone), from its first chunk (the speech permission, when never asked, is asked then: the microphone's comes
/// first).
#[cfg(feature = "calls")]
fn record(scripted: bool, ticket: u64, lang: &str, ctl: std::sync::Arc<std::sync::atomic::AtomicU8>, tx: Sender<(u64, Event)>) {
    use crate::call::media::{DictationError, dictation_capture};
    let opened = tx.clone();
    #[cfg(target_os = "macos")]
    let mut live: Option<crate::speech_mac::Live> = None;
    #[cfg(target_os = "macos")]
    let partials = tx.clone();
    let mut hear = move |_pcm: &[i16]| {
        #[cfg(target_os = "macos")]
        live.get_or_insert_with(|| crate::speech_mac::Live::new(scripted, locale(lang), ticket, partials.clone())).feed(_pcm);
    };
    #[cfg(not(target_os = "macos"))]
    let _ = lang;
    match dictation_capture(
        scripted,
        &ctl,
        SAMPLES_MAX,
        &move || {
            let _ = opened.send((ticket, Event::Opened));
        },
        &mut hear,
    ) {
        Ok(Some(pcm)) => {
            let _ = tx.send((ticket, Event::Audio(wav(&pcm, RATE))));
        }
        Ok(None) => {}
        Err(DictationError::Denied(why)) => {
            eprintln!("dictation: microphone: {why}");
            let _ = tx.send((ticket, Event::Denied));
        }
        Err(DictationError::Failed(why)) => {
            eprintln!("dictation: {why}");
            let _ = tx.send((ticket, Event::Failed));
        }
    }
}

#[cfg(not(feature = "calls"))]
fn record(_scripted: bool, ticket: u64, _lang: &str, _ctl: std::sync::Arc<std::sync::atomic::AtomicU8>, tx: Sender<(u64, Event)>) {
    eprintln!("dictation: this build has no microphone (built without the `calls` feature)");
    let _ = tx.send((ticket, Event::Failed));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// What the fake backend was asked, and its senders so a test answers as the engine would.
    #[derive(Default)]
    struct Calls {
        opened: Vec<u64>,
        langs: Vec<String>,
        stopped: Vec<u64>,
        released: usize,
        asks: Vec<(u64, Ask)>,
        tx: Option<Sender<(u64, Event)>>,
    }

    struct Fake(Arc<Mutex<Calls>>);

    impl Backend for Fake {
        fn open(&mut self, ticket: u64, lang: &str, tx: Sender<(u64, Event)>) {
            let mut c = self.0.lock().unwrap();
            c.opened.push(ticket);
            c.langs.push(lang.to_string());
            c.tx = Some(tx);
        }
        fn stop(&mut self, ticket: u64) {
            self.0.lock().unwrap().stopped.push(ticket);
        }
        fn release(&mut self) {
            self.0.lock().unwrap().released += 1;
        }
        fn transcribe(&mut self, ticket: u64, ask: Ask, tx: Sender<(u64, Event)>) {
            let mut c = self.0.lock().unwrap();
            c.asks.push((ticket, ask));
            c.tx = Some(tx);
        }
    }

    fn fake() -> (Dictation, Arc<Mutex<Calls>>) {
        let calls = Arc::new(Mutex::new(Calls::default()));
        (Dictation::new(Box::new(Fake(calls.clone()))), calls)
    }

    fn answer(calls: &Arc<Mutex<Calls>>, ticket: u64, ev: Event) {
        calls.lock().unwrap().tx.clone().expect("a call to answer").send((ticket, ev)).unwrap();
    }

    fn ask() -> (String, String, String) {
        ("r1".into(), "pt".into(), prompt("Produto", &["ana@x.test"], &["Entrega"]))
    }

    const KEY: &str = "r1:main";

    /// A second of speech-sized audio (any non-trivial WAV the server would take).
    fn speech() -> Vec<u8> {
        wav(&vec![1000i16; RATE as usize], RATE)
    }

    /// Started and listening, the draft as given.
    fn listening(draft: &mut String) -> (Dictation, Arc<Mutex<Calls>>, Instant) {
        let (mut d, calls) = fake();
        let t0 = Instant::now();
        d.start(t0, KEY, ask(), draft);
        answer(&calls, 1, Event::Opened);
        assert_eq!(d.poll(t0, KEY, draft), Tick::default());
        assert_eq!(d.phase(), Phase::Recording);
        (d, calls, t0)
    }

    #[test]
    fn the_menu_starts_it_and_the_text_lands_after_the_draft_without_sending() {
        let mut draft = String::from("Sobre a entrega:");
        let (mut d, calls, t0) = listening(&mut draft);
        assert!(d.listening());
        assert_eq!(d.clock(t0 + Duration::from_secs(65)), "1:05");
        d.stop(t0);
        assert_eq!(d.phase(), Phase::Refining);
        assert_eq!(calls.lock().unwrap().stopped, vec![1]);
        answer(&calls, 1, Event::Audio(speech()));
        assert_eq!(d.poll(t0, KEY, &mut draft), Tick::default());
        {
            let c = calls.lock().unwrap();
            assert_eq!(c.asks.len(), 1);
            assert_eq!(c.asks[0].1.room, "r1");
            assert_eq!(c.asks[0].1.lang, "pt");
            assert!(c.asks[0].1.wav.starts_with(b"RIFF"));
        }
        answer(&calls, 1, Event::Text(Ok(" vamos mover para sexta ".into())));
        let tick = d.poll(t0, KEY, &mut draft);
        // in the field, a space after the draft's last word; nothing is sent
        assert_eq!(draft, "Sobre a entrega: vamos mover para sexta");
        assert_eq!(tick, Tick { wrote: true, send: false });
        assert_eq!(d.phase(), Phase::Idle);
    }

    #[test]
    fn holding_space_takes_its_space_back_and_dictates_until_it_goes_up() {
        let (mut d, calls) = fake();
        let t0 = Instant::now();
        let mut draft = String::from("oi");
        // the press types its space at once (França: it shows without waiting)
        assert_eq!(d.space_down(t0, &mut draft, (2, 2)), Some(3));
        assert_eq!(draft, "oi ");
        assert!(d.space_down_now());
        assert_eq!(d.space_tick(t0 + Duration::from_millis(100), &mut draft, 3), None);
        // a hold: the space comes back out, then the dictation starts on the draft as it was
        assert_eq!(d.space_tick(t0 + HOLD, &mut draft, 3), Some(2));
        assert_eq!(draft, "oi");
        d.start(t0 + HOLD, KEY, ask(), &draft);
        answer(&calls, 1, Event::Opened);
        d.poll(t0 + HOLD, KEY, &mut draft);
        assert_eq!(d.phase(), Phase::Recording);
        // letting go stops it: the audio goes to the transcription
        assert_eq!(d.space_up(&mut draft, (2, 2), false), SpaceUp::Stop);
        d.stop(t0 + HOLD);
        assert_eq!(d.phase(), Phase::Refining);
        answer(&calls, 1, Event::Audio(speech()));
        d.poll(t0 + HOLD, KEY, &mut draft);
        answer(&calls, 1, Event::Text(Ok("tudo bem?".into())));
        assert_eq!(d.poll(t0 + HOLD, KEY, &mut draft), Tick { wrote: true, send: false });
        assert_eq!(draft, "oi tudo bem?");
    }

    #[test]
    fn a_tap_of_space_is_a_space_and_never_dictates() {
        let (mut d, calls) = fake();
        let t0 = Instant::now();
        let mut draft = String::from("oi");
        d.space_down(t0, &mut draft, (2, 2));
        assert_eq!(d.space_up(&mut draft, (3, 3), false), SpaceUp::Nothing);
        assert_eq!(draft, "oi ");
        assert_eq!(d.space_tick(t0 + HOLD, &mut draft, 3), None);
        // over a selection the tap replaces it at release
        let mut sel = String::from("oi mundo");
        assert_eq!(d.space_down(t0, &mut sel, (2, 8)), None);
        assert_eq!(d.space_up(&mut sel, (2, 8), false), SpaceUp::Typed(3));
        assert_eq!(sel, "oi ");
        assert!(calls.lock().unwrap().opened.is_empty());
        assert!(!d.active());
    }

    #[test]
    fn esc_stops_it_throws_the_audio_away_and_keeps_the_draft() {
        let mut draft = String::from("rascunho");
        let (mut d, calls, t0) = listening(&mut draft);
        d.cancel(); // Esc
        assert_eq!(d.phase(), Phase::Idle);
        assert_eq!(calls.lock().unwrap().released, 1);
        // what the engine still sends for it is dropped
        answer(&calls, 1, Event::Audio(speech()));
        answer(&calls, 1, Event::Text(Ok("não".into())));
        assert_eq!(d.poll(t0, KEY, &mut draft), Tick::default());
        assert_eq!(draft, "rascunho");
        assert!(calls.lock().unwrap().asks.is_empty());
        assert_eq!(d.take_issue(), None);
    }

    #[test]
    fn descartar_ditado_puts_the_draft_back() {
        let mut draft = String::from("antes");
        let (mut d, _calls, _) = listening(&mut draft);
        let mut now = draft.clone();
        now.push_str(" e depois"); // as if something wrote while it listened
        d.discard(&mut now);
        assert_eq!(now, "antes");
        assert!(!d.active());
    }

    #[test]
    fn a_denied_microphone_keeps_the_draft_and_says_so() {
        let (mut d, calls) = fake();
        let t0 = Instant::now();
        let mut draft = String::from("meu rascunho");
        d.start(t0, KEY, ask(), &draft);
        assert!(d.listening());
        answer(&calls, 1, Event::Denied);
        assert_eq!(d.poll(t0, KEY, &mut draft), Tick::default());
        assert_eq!(draft, "meu rascunho");
        assert!(!d.active());
        assert_eq!(d.take_issue(), Some(Issue::NotAllowed));
        assert_eq!(Issue::NotAllowed.text(), "Sem acesso ao microfone.");
        assert_eq!(d.take_issue(), None, "said once");
    }

    #[test]
    fn typing_or_another_thread_stops_it() {
        let mut draft = String::from("a");
        let (mut d, _calls, t0) = listening(&mut draft);
        draft.push('b');
        d.poll(t0, KEY, &mut draft);
        assert!(!d.active());
        let mut other = String::from("x");
        let (mut d, _calls, t0) = listening(&mut other);
        d.poll(t0, "r1:e2", &mut other);
        assert!(!d.active());
        assert_eq!(other, "x");
    }

    #[test]
    fn enter_while_listening_sends_once_the_text_is_in() {
        let mut draft = String::new();
        let (mut d, calls, t0) = listening(&mut draft);
        d.finish(t0);
        assert_eq!(d.phase(), Phase::Refining);
        answer(&calls, 1, Event::Audio(speech()));
        d.poll(t0, KEY, &mut draft);
        answer(&calls, 1, Event::Text(Ok("pronto".into())));
        assert_eq!(d.poll(t0, KEY, &mut draft), Tick { wrote: true, send: true });
        assert_eq!(draft, "pronto");
        // a failed transcription sends nothing
        let mut kept = String::from("fica");
        let (mut d, calls, t0) = listening(&mut kept);
        d.finish(t0);
        answer(&calls, 1, Event::Audio(speech()));
        d.poll(t0, KEY, &mut kept);
        answer(&calls, 1, Event::Text(Err("502".into())));
        assert_eq!(d.poll(t0, KEY, &mut kept), Tick::default());
        assert_eq!(kept, "fica");
        assert_eq!(d.take_issue(), Some(Issue::Failed));
    }

    #[test]
    fn silence_too_long_audio_and_timeouts() {
        // nothing said (under 2000 bytes): it ends, nothing sent to the server, no issue
        let mut draft = String::new();
        let (mut d, calls, t0) = listening(&mut draft);
        d.stop(t0);
        answer(&calls, 1, Event::Audio(wav(&[0; 100], RATE)));
        assert_eq!(d.poll(t0, KEY, &mut draft), Tick::default());
        assert!(!d.active() && calls.lock().unwrap().asks.is_empty() && d.take_issue().is_none());
        // past the server's 4 MB: "Não deu para ditar."
        let (mut d, calls, t0) = listening(&mut draft);
        d.stop(t0);
        answer(&calls, 1, Event::Audio(vec![0; AUDIO_MAX + 1]));
        d.poll(t0, KEY, &mut draft);
        assert_eq!(d.take_issue(), Some(Issue::Failed));
        // a microphone that never opens
        let (mut d, _calls) = fake();
        d.start(t0, KEY, ask(), &draft);
        d.poll(t0 + OPEN_MAX, KEY, &mut draft);
        assert!(!d.active());
        assert_eq!(d.take_issue(), Some(Issue::Failed));
        // a transcription that never answers
        let (mut d, calls, t0) = listening(&mut draft);
        d.stop(t0);
        answer(&calls, 1, Event::Audio(speech()));
        d.poll(t0, KEY, &mut draft);
        d.poll(t0 + REFINE_MAX, KEY, &mut draft);
        assert_eq!(d.take_issue(), Some(Issue::Failed));
    }

    #[test]
    fn a_new_dictation_ignores_the_last_ones_answers() {
        let mut draft = String::from("x");
        let (mut d, calls, t0) = listening(&mut draft);
        d.cancel();
        d.start(t0, KEY, ask(), &draft);
        assert_eq!(calls.lock().unwrap().opened, vec![1, 3]);
        answer(&calls, 1, Event::Opened);
        d.poll(t0, KEY, &mut draft);
        assert_eq!(d.phase(), Phase::Opening, "an old ticket's answer is dropped");
        answer(&calls, 3, Event::Opened);
        d.poll(t0, KEY, &mut draft);
        assert_eq!(d.phase(), Phase::Recording);
    }

    #[test]
    fn the_prompt_and_the_answer_are_the_webs() {
        assert_eq!(
            prompt("Produto", &["ana@x.test", "bia@y.test"], &["Entrega", "Preço"]),
            "Conversa no deco.chat, sala Produto. Pessoas: ana, bia. Threads: Entrega; Preço."
        );
        let long = "t".repeat(700);
        assert_eq!(prompt(&long, &[], &[]).chars().count(), 600);
        assert_eq!(said(&serde_json::json!({"ok": true, "text": "oi"})), Ok("oi".into()));
        assert!(said(&serde_json::json!({"ok": false, "error": "x"})).is_err());
        assert_eq!(lang(true), "en");
        let w = wav(&[1, -1], RATE);
        assert_eq!(w.len(), 48);
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), RATE);
    }

    /// macOS's live words: listening, they follow the voice after the draft; stopped, they freeze; Whisper's text
    /// replaces them.
    #[test]
    fn live_words_show_while_listening_and_whisper_replaces_them() {
        let mut draft = String::from("Sobre a entrega:");
        let (mut d, calls, t0) = listening(&mut draft);
        assert_eq!(calls.lock().unwrap().langs, vec!["pt"], "the recognizer hears the /stt language");
        answer(&calls, 1, Event::Partial("vamos".into()));
        assert_eq!(d.poll(t0, KEY, &mut draft), Tick { wrote: true, send: false });
        assert_eq!(draft, "Sobre a entrega: vamos");
        answer(&calls, 1, Event::Partial("vamos mover pra sexta".into()));
        d.poll(t0, KEY, &mut draft);
        assert_eq!(draft, "Sobre a entrega: vamos mover pra sexta");
        assert_eq!(d.heard(), "vamos mover pra sexta");
        assert!(d.listening(), "the live words do not stop it (they are the dictation's own)");
        d.stop(t0);
        // a late live result after the stop never moves the text
        answer(&calls, 1, Event::Partial("vamos mover pra sexta e".into()));
        answer(&calls, 1, Event::Audio(speech()));
        assert_eq!(d.poll(t0, KEY, &mut draft), Tick::default());
        assert_eq!(draft, "Sobre a entrega: vamos mover pra sexta");
        assert_eq!(calls.lock().unwrap().asks.len(), 1, "the audio still goes to Whisper");
        answer(&calls, 1, Event::Text(Ok("vamos mover para sexta.".into())));
        assert_eq!(d.poll(t0, KEY, &mut draft), Tick { wrote: true, send: false });
        assert_eq!(draft, "Sobre a entrega: vamos mover para sexta.");
        assert_eq!(d.phase(), Phase::Idle);
        assert_eq!(d.take_issue(), None);
    }

    #[test]
    fn a_failed_transcription_keeps_the_live_words() {
        // Whisper refuses: the live words are the text, nothing said
        let mut draft = String::from("oi");
        let (mut d, calls, t0) = listening(&mut draft);
        answer(&calls, 1, Event::Partial("tudo bem".into()));
        d.poll(t0, KEY, &mut draft);
        d.stop(t0);
        answer(&calls, 1, Event::Audio(speech()));
        d.poll(t0, KEY, &mut draft);
        answer(&calls, 1, Event::Text(Err("502".into())));
        assert_eq!(d.poll(t0, KEY, &mut draft), Tick::default());
        assert_eq!(draft, "oi tudo bem");
        assert!(!d.active());
        assert_eq!(d.take_issue(), None);
        // Enter while it listened: they are sent as they are when Whisper never answers
        let mut draft = String::new();
        let (mut d, calls, t0) = listening(&mut draft);
        answer(&calls, 1, Event::Partial("pode mandar".into()));
        d.poll(t0, KEY, &mut draft);
        d.finish(t0);
        answer(&calls, 1, Event::Audio(speech()));
        d.poll(t0, KEY, &mut draft);
        assert_eq!(d.poll(t0 + REFINE_MAX, KEY, &mut draft), Tick { wrote: false, send: true });
        assert_eq!(draft, "pode mandar");
        assert_eq!(d.take_issue(), None);
        // Whisper hears nothing: the live words stay
        let mut draft = String::new();
        let (mut d, calls, t0) = listening(&mut draft);
        answer(&calls, 1, Event::Partial("um teste".into()));
        d.poll(t0, KEY, &mut draft);
        d.stop(t0);
        answer(&calls, 1, Event::Audio(speech()));
        d.poll(t0, KEY, &mut draft);
        answer(&calls, 1, Event::Text(Ok("  ".into())));
        d.poll(t0, KEY, &mut draft);
        assert_eq!(draft, "um teste");
        // with no live words a failure still says "Não deu para ditar." (the test above, enter_while_listening…)
    }

    #[test]
    fn no_live_recognizer_is_the_whisper_only_dictation() {
        // the permission refused, no on-device model, Windows, Linux: no Partial ever comes
        for (scripted, usage, on_device, status) in [(false, true, true, 1), (false, true, true, 2), (false, true, false, 3), (false, false, true, 3), (true, true, true, 3)] {
            assert_eq!(live_plan(scripted, usage, on_device, status), LivePlan::Off, "{scripted} {usage} {on_device} {status}");
        }
        assert_eq!(live_plan(false, true, true, 3), LivePlan::Use);
        assert_eq!(live_plan(false, true, true, 0), LivePlan::Ask);
        assert_eq!((locale("pt"), locale("en")), ("pt-BR", "en-US"));
        let mut draft = String::from("nota:");
        let (mut d, calls, t0) = listening(&mut draft);
        d.poll(t0 + Duration::from_secs(3), KEY, &mut draft);
        assert_eq!(draft, "nota:", "nothing moves while it listens");
        d.stop(t0);
        answer(&calls, 1, Event::Audio(speech()));
        d.poll(t0, KEY, &mut draft);
        answer(&calls, 1, Event::Text(Ok("ligar amanhã".into())));
        assert_eq!(d.poll(t0, KEY, &mut draft), Tick { wrote: true, send: false });
        assert_eq!(draft, "nota: ligar amanhã");
    }

    #[test]
    fn esc_takes_the_live_words_out() {
        let mut draft = String::from("rascunho");
        let (mut d, calls, t0) = listening(&mut draft);
        answer(&calls, 1, Event::Partial("e mais isso".into()));
        d.poll(t0, KEY, &mut draft);
        assert_eq!(draft, "rascunho e mais isso");
        d.escape(&mut draft);
        assert_eq!(draft, "rascunho");
        assert!(!d.active());
        assert_eq!(calls.lock().unwrap().released, 1);
        // what the recognizer still sends is dropped
        answer(&calls, 1, Event::Partial("e mais isso aqui".into()));
        d.poll(t0, KEY, &mut draft);
        assert_eq!(draft, "rascunho");
        // typing over the live words stops it and keeps what is in the field
        let mut draft = String::new();
        let (mut d, calls, t0) = listening(&mut draft);
        answer(&calls, 1, Event::Partial("olá".into()));
        d.poll(t0, KEY, &mut draft);
        draft.push('!');
        d.poll(t0, KEY, &mut draft);
        assert!(!d.active());
        assert_eq!(draft, "olá!");
    }

    #[test]
    fn the_recognizers_results_make_one_text() {
        let mut h = Heard::default();
        assert_eq!(h.take("vamos", false), "vamos");
        assert_eq!(h.take("Vamos mover", false), "Vamos mover");
        // the end of an utterance (metadata), then it starts over with the new words only
        assert_eq!(h.take("Vamos mover a entrega.", true), "Vamos mover a entrega.");
        assert_eq!(h.take("E avisar", false), "Vamos mover a entrega. E avisar");
        assert_eq!(h.take("E avisar o time", false), "Vamos mover a entrega. E avisar o time");
        // a start over with no mark: much shorter, another first word
        assert_eq!(h.take("Amanhã", false), "Vamos mover a entrega. E avisar o time Amanhã");
        // a recognizer that keeps the whole text after an utterance ended: never twice
        let mut h = Heard::default();
        h.take("um dois", true);
        assert_eq!(h.take("um dois três", false), "um dois três");
        // a recognition started again (after an error, "no speech"): its words come after what was heard
        let mut h = Heard::default();
        h.take("primeira parte", false);
        h.end();
        assert_eq!(h.take("segunda parte maior que a primeira", false), "primeira parte segunda parte maior que a primeira");
        // a revision of the same utterance is not a start over
        let mut h = Heard::default();
        h.take("ligar pra ana amanhã cedo", false);
        assert_eq!(h.take("ligar para Ana", false), "ligar para Ana");
    }

    #[test]
    fn the_demo_holds_its_state() {
        let mut d = Dictation::demo("listening").unwrap();
        let mut draft = String::from("x");
        d.poll(Instant::now(), "any", &mut draft);
        d.cancel();
        assert!(d.listening());
        assert_eq!(d.clock(Instant::now()), "0:04");
        assert!(Dictation::demo("refining").unwrap().refining());
        assert!(Dictation::demo("nope").is_none());
        // the live state writes its words once into the field it is drawn with
        let mut d = Dictation::demo("live").unwrap();
        let mut draft = String::from("Sobre a entrega:");
        assert!(d.poll(Instant::now(), "any", &mut draft).wrote);
        assert_eq!(draft, format!("Sobre a entrega: {DEMO_HEARD}"));
        assert!(!d.poll(Instant::now(), "any", &mut draft).wrote);
        assert!(Dictation::demo("live-refining").unwrap().refining());
    }
}
