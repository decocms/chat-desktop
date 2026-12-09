//! The messages you sent that the room did not echo yet (web features/composer/outbox.ts + drafts.ts `deliver`): the
//! send is optimistic, the composer empties at once and the message shows at the end of its thread with "enviando…"
//! until the room's copy (same `client_id`) takes its place. A send that failed stays there as "Não enviada" with
//! "Tentar de novo" (the same client_id: the room never stores it twice) and "Apagar"; one the room refused for good
//! goes back to an empty composer with the reason. Kept across launches (the web keeps them in localStorage).

use crate::api::Message;
use crate::i18n::{tr, trf};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// optimistic/index.ts CONFIRM_MS: how long an answered send waits for the room's copy before it counts as unconfirmed.
pub const CONFIRM: Duration = Duration::from_secs(10);
/// app/roomConnection.ts REQUEST_TIMEOUT_MS: a send the room never answered fails as "timeout" (lost: it may have run),
/// counted from when its call left (`left`), not from Enter: a send waiting its turn has not been asked yet.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// While its HTTP call is still in flight a send stays "enviando…" up to the client's request timeout (person.rs
/// `http`, 30 s) and a little more: the call itself ends by then with its answer or its error, so the server being
/// slow (it can take a minute) never reads as "Não enviada" while the message is still on its way.
pub const IN_FLIGHT_MAX: Duration = Duration::from_secs(35);
/// A send whose call never left (its lane stuck): "timeout" after this, so it never hangs as "enviando…".
pub const QUEUED_MAX: Duration = Duration::from_secs(60);
/// A send whose answer took this long goes to the log even when it was ok.
pub const SLOW_SEND: Duration = REQUEST_TIMEOUT;
/// outbox.ts MAX_OUTBOX: at most this many unsent messages per thread are kept.
pub const MAX_PER_THREAD: usize = 50;
/// shared/composition.ts MESSAGE_TEXT_LIMIT
pub const TEXT_LIMIT: usize = 4000;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Sending,
    Failed,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Item {
    pub client_id: String,
    pub thread: String,
    pub text: String,
    /// The files' metadata, already uploaded (the row shows them as the room's copy will).
    #[serde(default)]
    pub files: Vec<Value>,
    #[serde(default)]
    pub reply_to: Option<i64>,
    /// When it was sent (RFC 3339): its time in the chat until the room's copy replaces it.
    pub at: String,
    pub status: Status,
    #[serde(default)]
    pub error: Option<String>,
    /// The one automatic retry (after a relaunch or a reconnect) was used.
    #[serde(default)]
    pub retried: bool,
    /// The room answered ok at this moment (not kept: a relaunch waits for the copy again).
    #[serde(skip)]
    pub acked: Option<Instant>,
    /// When it was last handed to the sender (Enter, a retry; not kept): a call that never leaves fails after
    /// QUEUED_MAX.
    #[serde(skip)]
    pub sent_at: Option<Instant>,
    /// When its call last left for the room (live.rs `Out::Left`; not kept): the deadline counts from here.
    #[serde(skip)]
    pub left_at: Option<Instant>,
    /// Its HTTP call is on its way (left, not answered yet): "enviando…" up to IN_FLIGHT_MAX, not REQUEST_TIMEOUT.
    #[serde(skip)]
    pub in_flight: bool,
}

impl Item {
    pub fn new(thread: &str, text: &str, files: Vec<Value>, reply_to: Option<i64>) -> Self {
        Item {
            client_id: crate::actions::client_id(),
            thread: thread.into(),
            text: text.into(),
            files,
            reply_to,
            at: chrono::Utc::now().to_rfc3339(),
            status: Status::Sending,
            error: None,
            retried: false,
            acked: None,
            sent_at: None,
            left_at: None,
            in_flight: false,
        }
    }

    /// The `msg` command (its `t` included), the same on each retry.
    pub fn command(&self) -> Value {
        let ids: Vec<&str> = self.files.iter().filter_map(|f| f["id"].as_str()).collect();
        let mut cmd = serde_json::json!({"t": "msg", "thread": self.thread, "text": self.text, "files": ids, "client_id": self.client_id, "sent_via": crate::actions::SENT_VIA});
        if let Some(r) = self.reply_to {
            cmd["reply_to"] = r.into();
        }
        cmd
    }
}

/// optimistic/index.ts LOST: the answer was lost, not refused; the send may have run.
fn lost(error: &str) -> bool {
    matches!(error, "timeout" | "disconnected" | "server error" | "unconfirmed" | "network" | "failed")
}

/// outbox.ts `retryable`: a failure that stays in the thread to send again (it never left, or its answer was lost, or
/// a conflict that a new client_id fixes). Anything else the room refused goes back to the composer.
pub fn retryable(error: &str) -> bool {
    error == "offline" || error == "idempotency conflict" || lost(error)
}

/// The web's composerError (composer/model.ts): what the line under the composer says for an error code.
pub fn error_text(error: &str) -> String {
    let t = |s: &'static str| tr(s).to_string();
    match error {
        // the web's composerError "timeout" is about uploads; here it is a message the room never confirmed
        "timeout" | "unconfirmed" => t("A sala não confirmou o envio."),
        "forbidden" => t("Você não tem acesso a esta sala."),
        "offline" => t("Sem conexão. Seu rascunho foi mantido."),
        "text-limit" => t("A mensagem pode ter no máximo 4000 caracteres."),
        "attachments-limit" => t("Anexe no máximo 10 arquivos por mensagem."),
        "attachments-pending" => t("Espere os anexos terminarem ou remova-os."),
        "reply-missing" => t("A mensagem não está mais disponível. Cancele a resposta para continuar."),
        "invalid command" | "Invalid room command" => t("A sala recusou esta mensagem. Seu rascunho foi mantido."),
        "empty message" => t("A mensagem está vazia."),
        "unknown thread" => t("O tópico não está mais disponível. Seu rascunho foi mantido."),
        e if e.starts_with("blocked:") => trf(
            "Não enviei: parece {reason}. Segredo não entra na sala, nem pra você nem pros agents. Manda por um canal seguro.",
            &[("reason", e[8..].trim())],
        ),
        e if e.starts_with("file-type:") => format!("{}: {}", e[10..].trim(), tr("só imagens (png, jpg, webp, gif), PDF, HTML, Markdown, .txt, .csv e áudio.")),
        e if e.starts_with("file-size:") => format!("{}: {}", e[10..].trim(), tr("Arquivo maior que o limite: 10MB, ou 50MB para áudio.")),
        e if e.starts_with("file-empty:") => format!("{}: {}", e[11..].trim(), tr("Arquivo vazio.")),
        e => e.to_string(),
    }
}

/// An error for the screen: a network failure (reqwest's "error sending request for url (…): operation timed out", a
/// socket's IO error) in words, anything else as it came.
pub fn readable(e: String) -> String {
    const NET: &[&str] = &["error sending request", "timed out", "dns error", "failed to lookup address", "connection refused", "connection reset", "tcp connect error", "network is unreachable", "io error", "status server error"];
    let low = e.to_lowercase();
    if NET.iter().any(|n| low.contains(n)) { tr("Sem conexão com o servidor. Tente de novo.").to_string() } else { e }
}

/// An upload's error on its card (AttachmentCards.svelte, composerError): "timeout" is the upload's own words there.
pub fn upload_error_text(error: &str) -> String {
    match error {
        "timeout" => tr("O upload não foi confirmado. Confira os arquivos antes de tentar novamente.").to_string(),
        "network" | "failed" => tr("O upload falhou. Tente novamente.").to_string(),
        e => error_text(e),
    }
}

/// The email in a message's `from` ("Name <email>" or a bare email).
fn author_email(from: &str) -> &str {
    match crate::api::split_from(from) {
        (name, "") => name,
        (_, email) => email,
    }
}

/// What an answer did to an unsent message.
#[derive(Debug, PartialEq)]
pub enum Answered {
    Nothing,
    /// The room refused it for good and its thread's composer is empty: it goes back there (room, item, error).
    PutBack(String, Item, String),
}

/// Every room's unsent messages, by room id.
#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Outbox(HashMap<String, Vec<Item>>);

impl Outbox {
    pub fn items(&self, room: &str) -> &[Item] {
        self.0.get(room).map_or(&[], |v| v.as_slice())
    }

    /// The thread's unsent messages, oldest first.
    pub fn thread<'a>(&'a self, room: &str, thread: &'a str) -> impl Iterator<Item = &'a Item> + 'a {
        self.items(room).iter().filter(move |i| i.thread == thread)
    }

    pub fn push(&mut self, room: &str, mut item: Item) {
        item.sent_at = Some(Instant::now());
        let list = self.0.entry(room.to_string()).or_default();
        list.push(item);
        let thread = list.last().map(|i| i.thread.clone()).unwrap_or_default();
        while list.iter().filter(|i| i.thread == thread).count() > MAX_PER_THREAD {
            let oldest = list.iter().position(|i| i.thread == thread).unwrap_or(0);
            list.remove(oldest);
        }
    }

    fn find(&mut self, client_id: &str) -> Option<(&String, &mut Vec<Item>, usize)> {
        self.0.iter_mut().find_map(|(room, list)| list.iter().position(|i| i.client_id == client_id).map(|at| (room, list, at)))
    }

    /// The room's copies came in: the unsent messages they echo (same client_id, yours) go. True when one went.
    pub fn settle(&mut self, room: &str, messages: &[Message], me: &str) -> bool {
        let Some(list) = self.0.get_mut(room) else { return false };
        let n = list.len();
        list.retain(|i| !messages.iter().any(|m| m.client_id.as_deref() == Some(i.client_id.as_str()) && !m.by_agent && author_email(&m.from) == me));
        list.len() != n
    }

    /// The room a send of the composer's went to.
    pub fn room_of(&self, client_id: &str) -> Option<String> {
        self.0.iter().find(|(_, l)| l.iter().any(|i| i.client_id == client_id)).map(|(r, _)| r.clone())
    }

    /// The room took it and its copy comes without a client_id (a /mcp re-read, no live channel): it goes.
    pub fn discard_sent(&mut self, client_id: &str) {
        if let Some((_, list, at)) = self.find(client_id) {
            list.remove(at);
        }
    }

    /// Whether this send is one of the composer's (a card's answer or a permission's goes with a client_id too).
    pub fn has(&self, client_id: &str) -> bool {
        self.0.values().flatten().any(|i| i.client_id == client_id)
    }

    /// The room's answer to a send. `empty(room, thread)`: whether that thread's composer holds nothing, so a refusal
    /// may go back there.
    pub fn answer(&mut self, client_id: &str, r: Result<(), String>, empty: impl Fn(&str, &str) -> bool, now: Instant) -> Answered {
        let Some((room, list, at)) = self.find(client_id) else { return Answered::Nothing };
        let room = room.clone();
        list[at].in_flight = false;
        match r {
            Ok(()) => {
                let i = &mut list[at];
                (i.status, i.error, i.acked) = (Status::Sending, None, Some(now));
                Answered::Nothing
            }
            Err(e) if !retryable(&e) && empty(&room, &list[at].thread) => {
                let item = list.remove(at);
                Answered::PutBack(room, item, e)
            }
            Err(e) => {
                let i = &mut list[at];
                (i.status, i.error, i.acked) = (Status::Failed, Some(e), None);
                Answered::Nothing
            }
        }
    }

    /// The send's call left for the room now (live.rs `Out::Left`): its deadline starts here, and it is in flight.
    pub fn left(&mut self, client_id: &str, now: Instant) {
        if let Some((_, list, at)) = self.find(client_id) {
            let i = &mut list[at];
            if i.status == Status::Sending && i.acked.is_none() {
                (i.left_at, i.in_flight) = (Some(now), true);
            }
        }
    }

    /// Answered sends whose copy never came within CONFIRM fail as "unconfirmed"; sends the room never answered as
    /// "timeout" (both lost: retried with the same id): REQUEST_TIMEOUT after the call left, IN_FLIGHT_MAX while
    /// the call is still on its way, QUEUED_MAX after Enter for a call that never left. True when one changed.
    pub fn expire(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for i in self.0.values_mut().flatten().filter(|i| i.status == Status::Sending) {
            let since = |t: Option<Instant>| t.map(|t| now.saturating_duration_since(t));
            let (error, waited) = match (i.acked, i.left_at, i.sent_at) {
                (Some(a), _, _) if now.saturating_duration_since(a) >= CONFIRM => ("unconfirmed", since(Some(a))),
                (Some(_), _, _) => continue,
                (None, Some(t), _) if now.saturating_duration_since(t) >= if i.in_flight { IN_FLIGHT_MAX } else { REQUEST_TIMEOUT } => {
                    ("timeout", since(Some(t)))
                }
                (None, None, Some(t)) if now.saturating_duration_since(t) >= QUEUED_MAX => ("timeout", since(Some(t))),
                _ => continue,
            };
            let waited = waited.unwrap_or_default().as_millis();
            eprintln!("send: {}: {error} after {waited} ms (shown as Não enviada)", i.client_id);
            (i.status, i.error, i.acked, i.sent_at, i.left_at, i.in_flight) = (Status::Failed, Some(error.into()), None, None, None, false);
            changed = true;
        }
        changed
    }

    /// "Tentar de novo": sending again with its client_id (a new one after an idempotency conflict: the room took that
    /// id for another text). Returns the room and the command to send.
    pub fn retry(&mut self, client_id: &str) -> Option<(String, Value)> {
        let (room, list, at) = self.find(client_id)?;
        let room = room.clone();
        let i = &mut list[at];
        if i.status != Status::Failed {
            return None;
        }
        if i.error.as_deref() == Some("idempotency conflict") {
            i.client_id = crate::actions::client_id();
        }
        (i.status, i.error, i.acked, i.sent_at, i.left_at, i.in_flight) = (Status::Sending, None, None, Some(Instant::now()), None, false);
        Some((room, i.command()))
    }

    /// The session is over (or the room unreachable): every send not answered yet failed as "offline" (it never left;
    /// retried once when live again).
    pub fn offline(&mut self) {
        for i in self.0.values_mut().flatten() {
            if i.status == Status::Sending && i.acked.is_none() {
                (i.status, i.error) = (Status::Failed, Some("offline".into()));
            }
        }
    }

    /// A send waits for its answer or its copy (the frame should look again within a second).
    pub fn waiting(&self) -> bool {
        self.0.values().flatten().any(|i| i.status == Status::Sending && (i.acked.is_some() || i.sent_at.is_some()))
    }

    /// "Apagar": a failed one goes.
    pub fn discard(&mut self, client_id: &str) {
        if let Some((_, list, at)) = self.find(client_id) {
            if list[at].status == Status::Failed {
                list.remove(at);
            }
        }
    }

    /// Live again (a relaunch, a reconnect) in `room`: what was sending, or failed on the connection, goes once more
    /// (the web's one automatic retry). Returns the commands to send.
    pub fn live_again(&mut self, room: &str) -> Vec<Value> {
        let Some(list) = self.0.get_mut(room) else { return vec![] };
        let mut out = vec![];
        for i in list.iter_mut() {
            let again = i.status == Status::Sending && i.acked.is_none()
                || i.status == Status::Failed && i.error.as_deref().is_some_and(|e| retryable(e) && e != "idempotency conflict");
            if again && !i.retried {
                i.retried = true;
                (i.status, i.error, i.sent_at, i.left_at, i.in_flight) = (Status::Sending, None, Some(Instant::now()), None, false);
                out.push(i.command());
            }
        }
        out
    }

    /// Loaded from disk (no timers survive): what was sending and already used its automatic retry is a failure to
    /// retry by hand; the rest failed "offline" and goes once more when its room is live (live_again).
    pub fn loaded(mut self) -> Self {
        for i in self.0.values_mut().flatten() {
            if i.status == Status::Sending {
                let error = if i.retried { "unconfirmed" } else { "offline" };
                (i.status, i.error, i.acked, i.sent_at) = (Status::Failed, Some(error.into()), None, None);
            }
        }
        self.0.retain(|_, l| !l.is_empty());
        self
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn network_errors_read_as_words() {
        let raw = "/api/me: error sending request for url (https://chat.decocms.com/api/me): operation timed out".to_string();
        let shown = super::readable(raw);
        assert!(!shown.contains("error sending request") && !shown.contains("http"), "{shown}");
        assert_eq!(super::readable("sala: Room is full".into()), "sala: Room is full");
    }

    use super::*;
    use crate::i18n::tr;

    fn msg(client: &str, from: &str) -> Message {
        serde_json::from_value(serde_json::json!({"id": 9, "at": "", "from": from, "text": "oi", "client_id": client})).unwrap()
    }

    #[test]
    fn a_failure_keeps_the_text_and_a_retry_uses_the_same_client_id() {
        let mut o = Outbox::default();
        let i = Item::new("main", "oi", vec![], None);
        let id = i.client_id.clone();
        o.push("r", i);
        // offline: stays in the thread as failed (never back in the box)
        assert_eq!(o.answer(&id, Err("offline".into()), |_, _| true, Instant::now()), Answered::Nothing);
        assert_eq!(o.items("r")[0].status, Status::Failed);
        let (room, cmd) = o.retry(&id).unwrap();
        assert_eq!((room.as_str(), cmd["client_id"].as_str()), ("r", Some(id.as_str())));
        assert_eq!(cmd["text"], "oi");
        assert_eq!(cmd["sent_via"], crate::actions::SENT_VIA, "the composer's send says which app sent it");
        assert!(o.retry(&id).is_none(), "only a failed one retries");
        // the room's copy (yours, same client_id) takes its place: no duplicate
        assert!(o.settle("r", &[msg(&id, "Ana <ana@x.test>")], "ana@x.test"));
        assert!(o.items("r").is_empty());
    }

    #[test]
    fn a_refusal_goes_back_to_an_empty_composer() {
        let mut o = Outbox::default();
        let i = Item::new("main", "segredo", vec![], Some(4));
        let id = i.client_id.clone();
        o.push("r", i);
        match o.answer(&id, Err("blocked: uma chave".into()), |_, _| true, Instant::now()) {
            Answered::PutBack(_, item, e) => assert_eq!((item.text.as_str(), item.reply_to, e.as_str()), ("segredo", Some(4), "blocked: uma chave")),
            other => panic!("{other:?}"),
        }
        // with something in the box it stays in the thread instead
        let i = Item::new("main", "b", vec![], None);
        let id = i.client_id.clone();
        o.push("r", i);
        assert_eq!(o.answer(&id, Err("invalid command".into()), |_, _| false, Instant::now()), Answered::Nothing);
        assert_eq!(o.items("r")[0].status, Status::Failed);
    }

    #[test]
    fn unconfirmed_after_ten_seconds_and_conflict_gets_a_new_id() {
        let mut o = Outbox::default();
        let i = Item::new("main", "oi", vec![], None);
        let id = i.client_id.clone();
        o.push("r", i);
        let t = Instant::now();
        o.answer(&id, Ok(()), |_, _| true, t);
        assert!(!o.expire(t + Duration::from_secs(9)));
        assert!(o.expire(t + CONFIRM));
        assert_eq!(o.items("r")[0].error.as_deref(), Some("unconfirmed"));
        o.answer(&id, Err("idempotency conflict".into()), |_, _| true, t);
        let (_, cmd) = o.retry(&id).unwrap();
        assert_ne!(cmd["client_id"].as_str(), Some(id.as_str()));
        // someone else's (or your agent's) copy with that id is not the echo
        let mut m = msg(cmd["client_id"].as_str().unwrap(), "Bia <bia@x.test>");
        assert!(!o.settle("r", std::slice::from_ref(&m), "ana@x.test"));
        m.by_agent = true;
        m.from = "ana@x.test".into();
        assert!(!o.settle("r", &[m], "ana@x.test"));
    }

    #[test]
    fn unanswered_times_out_and_a_late_ok_clears_the_failure() {
        let mut o = Outbox::default();
        let i = Item::new("e1", "oi", vec![], None);
        let id = i.client_id.clone();
        o.push("r", i);
        let t = Instant::now();
        assert!(o.waiting(), "waits for the answer: the frame keeps looking");
        o.left(&id, t);
        // its call is on its way: "enviando…" past REQUEST_TIMEOUT, up to IN_FLIGHT_MAX
        assert!(!o.expire(t + REQUEST_TIMEOUT));
        assert!(!o.expire(t + IN_FLIGHT_MAX - Duration::from_secs(1)));
        assert!(o.expire(t + IN_FLIGHT_MAX));
        assert_eq!((o.items("r")[0].status, o.items("r")[0].error.as_deref()), (Status::Failed, Some("timeout")));
        assert!(retryable("timeout"));
        // the answer came after all: sending again (waiting for its copy), no error
        o.answer(&id, Ok(()), |_, _| true, t);
        assert_eq!((o.items("r")[0].status, o.items("r")[0].error.as_deref()), (Status::Sending, None));
        // a card's answer is not the composer's: its errors go elsewhere
        assert!(o.has(&id) && !o.has("other"));
    }

    #[test]
    fn the_deadline_starts_when_the_call_leaves_not_on_enter() {
        let mut o = Outbox::default();
        let i = Item::new("main", "oi", vec![], None);
        let id = i.client_id.clone();
        o.push("r", i);
        let t = o.items("r")[0].sent_at.unwrap();
        // waiting its turn (an earlier send still on its way): no "Não enviada" at 10 s, nor at 30 s
        assert!(!o.expire(t + REQUEST_TIMEOUT));
        assert!(!o.expire(t + Duration::from_secs(30)));
        // it leaves 30 s after Enter and the server takes 20 s: still "enviando…", then its ok
        let gone = t + Duration::from_secs(30);
        o.left(&id, gone);
        assert!(!o.expire(gone + Duration::from_secs(20)));
        assert_eq!(o.items("r")[0].status, Status::Sending);
        o.answer(&id, Ok(()), |_, _| true, gone + Duration::from_secs(20));
        assert!(!o.items("r")[0].in_flight, "answered: no longer in flight");
        // its copy did not come: unconfirmed CONFIRM after the ok, as before
        assert!(!o.expire(gone + Duration::from_secs(29)));
        assert!(o.expire(gone + Duration::from_secs(20) + CONFIRM));
        assert_eq!(o.items("r")[0].error.as_deref(), Some("unconfirmed"));
    }

    #[test]
    fn a_call_that_never_leaves_fails_after_queued_max() {
        let mut o = Outbox::default();
        let i = Item::new("main", "oi", vec![], None);
        o.push("r", i);
        let t = o.items("r")[0].sent_at.unwrap();
        assert!(!o.expire(t + QUEUED_MAX - Duration::from_secs(1)));
        assert!(o.expire(t + QUEUED_MAX));
        assert_eq!((o.items("r")[0].status, o.items("r")[0].error.as_deref()), (Status::Failed, Some("timeout")));
    }

    #[test]
    fn a_retry_waits_for_its_own_call_to_leave() {
        let mut o = Outbox::default();
        let i = Item::new("main", "oi", vec![], None);
        let id = i.client_id.clone();
        o.push("r", i);
        let t = Instant::now();
        o.left(&id, t);
        assert!(o.expire(t + IN_FLIGHT_MAX));
        // "Tentar de novo": the same client_id, the old call's start forgotten, the deadline from its own call
        let (_, cmd) = o.retry(&id).unwrap();
        assert_eq!(cmd["client_id"].as_str(), Some(id.as_str()));
        let i = &o.items("r")[0];
        assert!(i.left_at.is_none() && !i.in_flight);
        let again = i.sent_at.unwrap();
        assert!(!o.expire(again + REQUEST_TIMEOUT));
        o.left(&id, again);
        assert!(!o.expire(again + REQUEST_TIMEOUT), "in flight: still sending");
        // its call came back with a lost answer: failed again, to retry by hand (same client_id)
        o.answer(&id, Err("network".into()), |_, _| true, again);
        assert_eq!(o.items("r")[0].status, Status::Failed);
    }

    #[test]
    fn a_refusal_goes_back_only_to_its_own_empty_thread() {
        let mut o = Outbox::default();
        let i = Item::new("e1", "segredo", vec![], None);
        let id = i.client_id.clone();
        o.push("r", i);
        let only_main = |room: &str, thread: &str| room == "r" && thread == "main";
        assert_eq!(o.answer(&id, Err("blocked: x".into()), only_main, Instant::now()), Answered::Nothing);
        assert_eq!(o.items("r")[0].status, Status::Failed);
    }

    #[test]
    fn live_again_retries_once() {
        let mut o = Outbox::default();
        let i = Item::new("main", "oi", vec![serde_json::json!({"id": "f1", "name": "a.png"})], None);
        let id = i.client_id.clone();
        o.push("r", i);
        o.answer(&id, Err("offline".into()), |_, _| true, Instant::now());
        let again = o.live_again("r");
        assert_eq!(again.len(), 1);
        assert_eq!(again[0]["files"], serde_json::json!(["f1"]));
        o.answer(&id, Err("offline".into()), |_, _| true, Instant::now());
        assert!(o.live_again("r").is_empty(), "one automatic retry");
        // a relaunch: what was sending with its retry used is failed
        o.retry(&id);
        let o: Outbox = serde_json::from_str::<Outbox>(&serde_json::to_string(&o).unwrap()).unwrap().loaded();
        assert_eq!(o.items("r")[0].status, Status::Failed);
    }

    #[test]
    fn a_relaunch_fails_what_was_sending_so_it_never_hangs() {
        let mut o = Outbox::default();
        let i = Item::new("main", "oi", vec![], None);
        let id = i.client_id.clone();
        o.push("r", i);
        let o: Outbox = serde_json::from_str::<Outbox>(&serde_json::to_string(&o).unwrap()).unwrap().loaded();
        let i = &o.items("r")[0];
        assert_eq!((i.status, i.error.as_deref()), (Status::Failed, Some("offline")));
        assert!(!o.waiting(), "no timer to wait on");
        // its one automatic retry when the room is live
        let mut o = o;
        assert_eq!(o.live_again("r").len(), 1);
        assert_eq!(o.room_of(&id).as_deref(), Some("r"));
        o.discard_sent(&id);
        assert!(o.items("r").is_empty());
    }

    #[test]
    fn errors_read_as_the_web() {
        assert_eq!(error_text("text-limit"), tr("A mensagem pode ter no máximo 4000 caracteres."));
        assert!(error_text("blocked: um token").contains("um token"));
        assert_eq!(error_text("file-empty: a.png"), format!("a.png: {}", tr("Arquivo vazio.")));
        assert!(retryable("timeout") && !retryable("blocked: x"));
        assert_eq!(error_text("timeout"), tr("A sala não confirmou o envio."));
        assert_eq!(error_text("unconfirmed"), error_text("timeout"));
    }
}
