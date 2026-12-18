//! Broadcasts ("Comunicados", decocms/chat shared/broadcast.ts and web/features/broadcasts/model.ts), the recipient's
//! side: a person sends one message to many; each recipient gets a thread in their DM with the sender, with one task
//! they own and no thread owner. The thread carries `broadcast {mode, due, sender}` (api.rs `Epic`), and the recipient
//! has a `c<task>` wait (text `mode|due`, author the sender) until the task or the thread is done. Reading it does not
//! clear it: "Marcar como feito" / "Ciente" (`epic.status` done, `via: "broadcast"`) or a ✓ on the wait does.
//! Pure, no egui: main.rs draws the thread's card, inbox.rs and briefing.rs list the wait.

use crate::api::{Epic, Wait};
use crate::i18n::{tr_in, trf_in};
use chrono::{Datelike, NaiveDate, Weekday};

/// "done": the person marks it as done ("Feito"). "ack": the person confirms they read it ("Ciente"). Anything else
/// reads as "done" (shared/room.ts EpicSchema `broadcast.mode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Done,
    Ack,
}

impl Mode {
    pub fn of(s: &str) -> Mode {
        if s == "ack" { Mode::Ack } else { Mode::Done }
    }
}

/// A `c<task>` wait read back (shared/broadcast.ts broadcastWait): its mode and its due day; None for any other wait.
pub fn wait(w: &Wait) -> Option<(Mode, Option<String>)> {
    if !w.r#ref.starts_with('c') {
        return None;
    }
    let mut parts = w.text.splitn(2, '|');
    let mode = Mode::of(parts.next().unwrap_or(""));
    let due = parts.next().filter(|d| due_date(d).is_some()).map(String::from);
    Some((mode, due))
}

fn due_date(due: &str) -> Option<NaiveDate> {
    let b = due.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    NaiveDate::parse_from_str(due, "%Y-%m-%d").ok()
}

/// A due day (YYYY-MM-DD) as the web shows it (toLocaleDateString weekday short, 2-digit day and month): "sex., 19/12"
/// in Portuguese, "Fri, 12/19" in English. Anything that is not a day comes back as it is.
pub fn due_label(due: &str, en: bool) -> String {
    let Some(d) = due_date(due) else { return due.to_string() };
    let (pt, en_day) = match d.weekday() {
        Weekday::Mon => ("seg.", "Mon"),
        Weekday::Tue => ("ter.", "Tue"),
        Weekday::Wed => ("qua.", "Wed"),
        Weekday::Thu => ("qui.", "Thu"),
        Weekday::Fri => ("sex.", "Fri"),
        Weekday::Sat => ("sáb.", "Sat"),
        Weekday::Sun => ("dom.", "Sun"),
    };
    if en { format!("{en_day}, {:02}/{:02}", d.month(), d.day()) } else { format!("{pt}, {:02}/{:02}", d.day(), d.month()) }
}

/// A `c` wait as one line (web broadcastWaitLabel): "Comunicado de Ana · prazo sex., 19/12", or without the due day.
/// None for any other wait.
pub fn wait_label(w: &Wait, en: bool) -> Option<String> {
    let (_, due) = wait(w)?;
    let from = w.author_name.as_deref().filter(|n| !n.is_empty()).map(String::from).unwrap_or_else(|| {
        let local = w.author.split('@').next().unwrap_or("");
        if local.is_empty() { w.author.clone() } else { local.to_string() }
    });
    let head = trf_in(en, "Comunicado de {name}", &[("name", &from)]);
    Some(match due {
        Some(d) => format!("{head} · {}", trf_in(en, "prazo {date}", &[("date", &due_label(&d, en))])),
        None => head,
    })
}

/// What the recipient's button says (web doneLabel).
pub fn done_label(mode: Mode, en: bool) -> &'static str {
    match mode {
        Mode::Ack => tr_in(en, "Ciente"),
        Mode::Done => tr_in(en, "Marcar como feito"),
    }
}

/// The email of a "Name <email>" or a bare email (the desktop keeps owners as read_room's `from`).
fn email_of(from: &str) -> &str {
    match (from.rfind('<'), from.ends_with('>')) {
        (Some(i), true) => &from[i + 1..from.len() - 1],
        _ => from,
    }
}

/// The name of a "Name <email>", else the email's local part.
fn name_of(from: &str) -> String {
    match from.rfind('<') {
        Some(i) if from.ends_with('>') && !from[..i].trim().is_empty() => from[..i].trim().to_string(),
        _ => email_of(from).split('@').next().unwrap_or(from).to_string(),
    }
}

/// A broadcast's thread as its card sees it (web broadcastCardState).
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub mode: Mode,
    pub due: Option<String>,
    /// The sender's email.
    pub sender: String,
    /// The owner of the thread's one task, as the room names it ("Name <email>").
    pub recipient: Option<String>,
    /// You are its recipient: the button is yours.
    pub mine: bool,
    pub done: bool,
}

/// None: not a broadcast's thread. `me`: your email.
pub fn card(e: &Epic, me: &str) -> Option<Card> {
    let b = e.broadcast.as_ref()?;
    let task = e.tasks.first();
    let recipient = task.and_then(|t| t.owner.clone()).filter(|o| !o.is_empty());
    let done = e.done || e.archived || e.status == "done" || task.is_some_and(|t| t.done || t.status == "done");
    let mine = recipient.as_deref().is_some_and(|r| !me.is_empty() && email_of(r).eq_ignore_ascii_case(me));
    Some(Card { mode: Mode::of(&b.mode), due: b.due.clone().filter(|d| !d.is_empty()), sender: b.sender.clone(), recipient, mine, done })
}

/// The card's small line (web BroadcastCard / ThreadCards broadcastLine): the due day and where it stands, e.g.
/// "prazo sex., 19/12 · marque quando terminar".
pub fn state_line(c: &Card, en: bool) -> String {
    let state = match (c.done, c.mine, c.mode) {
        (true, _, Mode::Ack) => tr_in(en, "ciente"),
        (true, _, Mode::Done) => tr_in(en, "feito"),
        (false, true, Mode::Ack) => tr_in(en, "confirme que leu"),
        (false, true, Mode::Done) => tr_in(en, "marque quando terminar"),
        (false, false, _) => tr_in(en, "pendente"),
    };
    let due = c.due.as_deref().map(|d| trf_in(en, "prazo {date}", &[("date", &due_label(d, en))]));
    due.into_iter().chain([state.to_string()]).collect::<Vec<_>>().join(" · ")
}

/// The thread card's line under the DM's line (web ThreadCards broadcastLine): "Comunicado · prazo … · pendente".
pub fn thread_card_line(c: &Card, en: bool) -> String {
    format!("{} · {}", tr_in(en, "Comunicado"), state_line(c, en))
}

/// The card's head (web BroadcastCard): "Para você", "Para <name>" for the sender, else "Comunicado".
pub fn card_head(c: &Card, en: bool) -> String {
    match (&c.recipient, c.mine) {
        (_, true) => tr_in(en, "Para você").into(),
        (Some(r), false) => trf_in(en, "Para {name}", &[("name", &name_of(r))]),
        (None, false) => tr_in(en, "Comunicado").into(),
    }
}

/// The end of a done broadcast thread names who did it, its recipient (web broadcastDoneLine): "Ana fez isso", or
/// "Ana está ciente". None: not a broadcast, or not done (the chat says "Agent fez").
pub fn done_line(e: &Epic, en: bool) -> Option<String> {
    let c = card(e, "")?;
    let who = name_of(c.recipient.as_deref().filter(|_| c.done)?);
    Some(match c.mode {
        Mode::Ack => trf_in(en, "{who} está ciente", &[("who", &who)]),
        Mode::Done => trf_in(en, "{who} fez isso", &[("who", &who)]),
    })
}
