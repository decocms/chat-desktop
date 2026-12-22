//! The chat's small lines (web chat/model.ts messageKind, foldMessages, systemSummary): @vibe's routine notices are not
//! drawn; the system lines in a row (who joined, whose agent started or stopped listening, @vibe's reminders, deploy
//! banners, your Claude's answered questions) are one centred line (system_line.rs draws it); a person's reminder and an issue are one muted line with an
//! icon that opens on a click, and a run of the same one folds.

use crate::api::Message;
use crate::asks::Done;
use crate::i18n::{tr, trf};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Regular,
    Reminder,
    Issue,
    Deploy,
}

/// @vibe's routine lines (web isNotice: a notice, a delivery, "↩ Reabri…"): gone from the chat (Gui #3317).
pub fn is_notice(m: &Message) -> bool {
    m.from == "@vibe" && (matches!(m.tag.as_deref(), Some("notice" | "done")) || m.text.starts_with("↩ Reabri") || m.text.starts_with("↩ I reopened"))
}

/// A presence line (shared/presenceLine.ts): @vibe's quiet line for who joined the room or whose agent started or
/// stopped listening; with a `reply_to`, where a message moved to.
pub fn is_presence(m: &Message) -> bool {
    m.tag.as_deref() == Some("presence")
}

/// A reminder that @vibe posted for its owner; one the person posted stays an ordinary reminder row.
fn vibe_reminder(m: &Message) -> bool {
    m.tag.as_deref() == Some("reminder") && m.from == "@vibe"
}

/// A system line (web isSystemLine, without the lines that stand alone): a presence line, @vibe's reminder or a deploy
/// banner. A moved message's trace (a presence line with `reply_to`) keeps its own row, for its link.
pub fn is_system(m: &Message) -> bool {
    !m.deleted && ((!m.text.is_empty() && ((is_presence(m) && m.reply_to.is_none()) || vibe_reminder(m))) || deploy(m).is_some())
}

/// Which reminders and deploy banners are a conversation (web standaloneLines): a reply in the same thread, or a thread
/// started from them. They keep a row of their own, so nothing joins them.
pub fn standalone(room: &crate::api::Room) -> impl Fn(&Message) -> bool {
    let replied: std::collections::HashSet<(Option<String>, i64)> = room.messages.iter().filter_map(|m| Some((m.epic_id.clone(), m.reply_to?))).collect();
    let mut started: std::collections::HashSet<i64> = room.epics.iter().filter_map(|e| e.from_message_id).collect();
    // a thread from inside a thread starts at main's line that replies to the message (web threadFrom)
    let lines = room.messages.iter().chain(room.live.iter().flat_map(|l| &l.origins));
    let through: Vec<i64> = lines.filter(|m| m.epic_id.is_none() && started.contains(&m.id)).filter_map(|m| m.reply_to).collect();
    started.extend(through);
    move |m| (vibe_reminder(m) || deploy(m).is_some()) && (replied.contains(&(m.epic_id.clone(), m.id)) || started.contains(&m.id))
}

/// What one system line says (web SystemKind), in the order a folded row counts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum System {
    Reminder,
    Deploy,
    /// An answered (or closed) question of your Claude (web askLines "group").
    Ask,
    Start,
    Stop,
    Join,
    Other,
}

impl System {
    fn label(self) -> &'static str {
        match self {
            System::Reminder => tr("lembretes"),
            System::Deploy => tr("no ar"),
            System::Ask => tr("perguntas"),
            System::Start => tr("começaram a ouvir"),
            System::Stop => tr("pararam de ouvir"),
            System::Join => tr("entraram na sala"),
            System::Other => tr("outros avisos"),
        }
    }
}

/// Who and what a presence line says, read back from its text in either language (web presenceParts).
fn presence_parts(text: &str) -> (Option<String>, System) {
    let word = |s: &str| !s.is_empty() && !s.contains(char::is_whitespace);
    for (end, kind) in [(" started listening.", System::Start), (" stopped listening.", System::Stop)] {
        if let Some((who, agent)) = text.strip_suffix(end).and_then(|t| t.rsplit_once("'s ＠"))
            && !who.is_empty()
            && word(agent)
        {
            return (Some(who.into()), kind);
        }
    }
    for (end, kind) in [(" começou a ouvir.", System::Start), (" parou de ouvir.", System::Stop)] {
        if let Some((agent, who)) = text.strip_suffix(end).and_then(|t| t.strip_prefix('＠')).and_then(|t| t.split_once(" de "))
            && word(agent)
            && !who.is_empty()
        {
            return (Some(who.into()), kind);
        }
    }
    match [" joined the room.", " entrou na sala."].iter().find_map(|end| text.strip_suffix(end)) {
        Some(who) if !who.is_empty() => (Some(who.into()), System::Join),
        _ => (None, System::Other),
    }
}

/// Who and what one system line says (web systemParts); a reminder's owner as its line writes it ("· lembrete de Ana").
pub fn system_parts(m: &Message) -> (Option<String>, System) {
    if deploy(m).is_some() {
        return (None, System::Deploy);
    }
    // in a row of system lines, an agent's message with choices is an answered question of your Claude
    if m.by_agent && m.choices.is_some() {
        return (None, System::Ask);
    }
    if m.tag.as_deref() != Some("reminder") {
        return presence_parts(&m.text);
    }
    let (_, head, _) = reminder_parts(&m.text);
    let owner = head.strip_prefix('·').map(str::trim_start).and_then(|h| h.strip_prefix("lembrete de ").or_else(|| h.strip_prefix("reminder from ")));
    (owner.map(|o| o.trim_start().to_string()).filter(|o| !o.is_empty()), System::Reminder)
}

/// How a piece of a system line is drawn: as the line, in the foreground at medium weight, or a "×N".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Line,
    Name,
    Times,
}

/// One line's words (web SystemLine `text`): an answered question's answer and what was asked ("Aprovado · Bash"), a
/// deploy's title, a reminder's name and what it says, else the text. `ask`: how your Claude's question ended.
pub fn system_text(m: &Message, ask: Option<&Done>) -> Vec<(String, Ink)> {
    if let Some(d) = ask {
        return vec![(d.text(), Ink::Name), (format!(" · {}", d.view.subject()), Ink::Line)];
    }
    if let Some(d) = deploy(m) {
        return vec![(d.title, Ink::Name)];
    }
    if m.tag.as_deref() != Some("reminder") {
        return vec![(m.text.clone(), Ink::Line)];
    }
    match reminder_parts(&m.text) {
        (Some(name), head, _) => vec![(name, Ink::Name), (format!(" {head}"), Ink::Line)],
        (None, head, _) => vec![(head, Ink::Line)],
    }
}

/// A row of system lines in brief (web systemSummary and SystemLine's button): the line itself when all say the same
/// ("… ×3"), else the people in order of appearance and how many lines of each kind ("Ana e Bia · entraram na sala ×2").
pub fn system_summary<'a>(lines: &[&Message], ask: impl Fn(&Message) -> Option<&'a Done>) -> Vec<(String, Ink)> {
    let head = |m: &Message| deploy(m).map_or_else(|| m.text.split('\n').next().unwrap_or("").to_string(), |d| d.title);
    let times = |n: usize| (format!("×{n}"), Ink::Times);
    let Some(first) = lines.first() else { return vec![] };
    if lines.iter().all(|m| head(m) == head(first)) {
        let mut out = system_text(first, ask(first));
        out.extend((lines.len() > 1).then(|| times(lines.len())));
        return out;
    }
    let (mut people, mut kinds) = (Vec::<String>::new(), std::collections::BTreeMap::<System, usize>::new());
    for m in lines {
        let (who, kind) = system_parts(m);
        *kinds.entry(kind).or_default() += 1;
        people.extend(who.filter(|w| !people.contains(w)));
    }
    let who = match people.as_slice() {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => trf("{a} e {b}", &[("a", a), ("b", b)]),
        [a, b, c] => trf("{a}, {b} e {c}", &[("a", a), ("b", b), ("c", c)]),
        [a, b, ..] => trf("{a}, {b} e mais {n}", &[("a", a), ("b", b), ("n", &(people.len() - 2).to_string())]),
    };
    let mut out: Vec<_> = (!who.is_empty()).then_some((who, Ink::Line)).into_iter().collect();
    for (kind, n) in kinds {
        let sep = if out.is_empty() { "" } else { " · " };
        out.push((format!("{sep}{}", kind.label()), Ink::Line));
        out.push(times(n));
    }
    out
}

/// A deploy banner (web deployParts): a card whose root's title starts with 🚀. Its title without the rocket, and its
/// first http(s) link (the commit or the pull request): (label, url).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deploy {
    pub title: String,
    pub link: Option<(String, String)>,
}

pub fn deploy(m: &Message) -> Option<Deploy> {
    if m.deleted {
        return None;
    }
    let card = m.card.as_ref()?;
    let parsed;
    let card = match card {
        Value::String(s) => {
            parsed = serde_json::from_str::<Value>(s).ok()?;
            &parsed
        }
        v => v,
    };
    let root = card.get("root")?.as_str()?;
    let elements = card.get("elements")?.as_object()?;
    let title = elements.get(root)?.get("props")?.get("title")?.as_str()?.trim_start();
    let title = title.strip_prefix('🚀')?.trim_start().to_string();
    let http = |u: &&str| u.starts_with("http://") || u.starts_with("https://");
    let link = elements.values().filter(|e| e["type"] == "LinkButton").find_map(|e| {
        let url = e["props"]["url"].as_str().filter(http)?;
        Some((e["props"]["label"].as_str().unwrap_or("").to_string(), url.to_string()))
    });
    Some(Deploy { title, link })
}

/// A call's line in the chat (a message tagged "call"; web shared/call.ts parseCallLine): the call goes on, nobody
/// answered (a DM), or it ended after `minutes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallLine {
    On,
    Missed,
    Ended(u32),
}

pub fn call_line(text: &str) -> Option<CallLine> {
    match text {
        "📞 started a call." | "📞 iniciou uma call." => return Some(CallLine::On),
        "📞 Missed call." | "📞 Call não atendida." => return Some(CallLine::Missed),
        _ => {}
    }
    let rest = text.strip_prefix("📞 Call, ").or_else(|| text.strip_prefix("📞 Call de "))?;
    let n = rest.strip_suffix(" min.")?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    n.parse().ok().map(CallLine::Ended)
}

pub fn kind(m: &Message) -> Kind {
    match m.tag.as_deref() {
        Some("reminder") => Kind::Reminder,
        Some("issue") => Kind::Issue,
        _ if deploy(m).is_some() => Kind::Deploy,
        _ => Kind::Regular,
    }
}

/// What makes a run of notices (web foldKey): a reminder's first line, any issue.
fn fold_key(m: &Message) -> Option<String> {
    match m.tag.as_deref() {
        Some("reminder") => Some(m.text.split('\n').next().unwrap_or("").to_string()),
        Some("issue") => Some("⚠issue".into()),
        _ => None,
    }
}

/// A row the chat draws: one message, or a folded run (`group`, oldest first; the row shows the newest). `hidden`: the
/// routine notices not drawn that came after it (or before the first row), so a jump to one or its footer lands here.
/// `system`: its lines are system lines, drawn as one (system_line.rs).
pub struct Row<'a> {
    pub group: Vec<&'a Message>,
    pub system: bool,
    pub hidden: Vec<&'a Message>,
}

impl<'a> Row<'a> {
    /// The message the row shows (the run's newest).
    pub fn m(&self) -> &'a Message {
        self.group[self.group.len() - 1]
    }

    /// The row's key: the run's first message, so it holds while the run grows.
    pub fn id(&self) -> i64 {
        self.group[0].id
    }

    /// Whether message `id` is in this row, drawn or hidden.
    pub fn holds(&self, id: i64) -> bool {
        self.group.iter().chain(&self.hidden).any(|m| m.id == id)
    }

    /// Every message of the row, drawn or hidden, newest first.
    pub fn newest_first(&self) -> Vec<&'a Message> {
        let mut all: Vec<&'a Message> = self.group.iter().chain(&self.hidden).copied().collect();
        all.sort_by_key(|m| std::cmp::Reverse(m.id));
        all
    }
}

/// An answered question of your Claude as a system line (web AskLineKind): one that folds with the lines around it, or
/// one that keeps a row of its own (it started a thread, or has a reply here other than its answer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskLine {
    Group,
    Alone,
}

/// The web's foldMessages: notices out, runs folded. System lines in a row (and your Claude's answered questions, `ask`)
/// are one row, whatever they say and whoever they are about; one that stands `alone` is a row by itself. A run never
/// goes past a day (`same_day`): the day's divider is its first message's.
pub fn fold<'a>(list: &[&'a Message], same_day: impl Fn(&Message, &Message) -> bool, alone: impl Fn(&Message) -> bool, ask: impl Fn(&Message) -> Option<AskLine>) -> Vec<Row<'a>> {
    let mut out: Vec<Row<'a>> = vec![];
    let mut early: Vec<&'a Message> = vec![];
    let mut joins = false; // the last row takes the next system line
    for &m in list {
        if is_notice(m) {
            match out.last_mut() {
                Some(prev) => prev.hidden.push(m),
                None => early.push(m),
            }
            continue;
        }
        let asked = ask(m);
        let system = is_system(m) || asked.is_some();
        let open = (is_system(m) && !alone(m)) || asked == Some(AskLine::Group);
        let key = fold_key(m).filter(|_| !system);
        match out.last_mut() {
            Some(prev) if open && joins && same_day(prev.m(), m) => prev.group.push(m),
            Some(prev) if key.is_some() && !prev.system && fold_key(prev.m()) == key && same_day(prev.m(), m) => prev.group.push(m),
            _ => out.push(Row { group: vec![m], system, hidden: std::mem::take(&mut early) }),
        }
        joins = open;
    }
    out
}

/// A reminder's line (web reminderParts): "⏰ **name** what it says", then its body after a blank line.
pub fn reminder_parts(text: &str) -> (Option<String>, String, String) {
    let (heading, body) = text.split_once("\n\n").unwrap_or((text, ""));
    let head = heading.trim_start_matches('⏰').trim_start();
    if let Some(rest) = head.strip_prefix("**") {
        if let Some((name, after)) = rest.split_once("**") {
            if !name.is_empty() {
                return (Some(name.to_string()), after.trim_start().to_string(), body.to_string());
            }
        }
    }
    (None, head.to_string(), body.to_string())
}

/// What a click on a notice's line does: open the thread started from it, or show what it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoticeClick {
    Thread(String),
    Toggle,
}

/// A reminder with nothing more to show that started a thread (the smart Inbox's "Revisão do dia" @-naming its agents,
/// whose answer is that thread; Gui, Dec 18): the click opens the thread, as its card does. With a body to show, a
/// folded run (its days to show, "rodou N×") or an issue, the click shows what it says; the cards still open threads.
pub fn notice_click(row: &Row, epics: &[crate::api::Epic]) -> NoticeClick {
    let m = row.m();
    if row.group.len() > 1 || kind(m) != Kind::Reminder || !reminder_parts(&m.text).2.trim().is_empty() {
        return NoticeClick::Toggle;
    }
    epics.iter().find(|e| e.from_message_id == Some(m.id)).map_or(NoticeClick::Toggle, |e| NoticeClick::Thread(e.id.clone()))
}

/// An issue's head (its first paragraph, without the ⚠) and body (web issueParts).
pub fn issue_parts(text: &str) -> (String, String) {
    let (head, body) = text.split_once("\n\n").unwrap_or((text, ""));
    (head.trim_start_matches('⚠').trim_start().to_string(), body.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asks::{self, State};

    fn line(id: i64, at: &str, from: &str, tag: Option<&str>, text: &str) -> Message {
        Message { id, at: at.into(), from: from.into(), tag: tag.map(String::from), text: text.into(), ..Default::default() }
    }

    fn presence(id: i64, text: &str) -> Message {
        line(id, "2026-12-19T14:00:00Z", "@vibe", Some("presence"), text)
    }

    fn ask(id: i64) -> Message {
        Message { by_agent: true, choices: Some(serde_json::json!({"options": ["Aprovar", "Negar"]})), ..line(id, "2026-12-19T14:00:00Z", "Ana <ana@x.com>", None, "⏸ Seu Claude pede permissão\n\n**Bash**") }
    }

    fn done() -> Done {
        Done { state: State::Approved, label: String::new(), at: "2026-12-19T14:05:00Z".into(), view: asks::view("⏸ Seu Claude pede permissão: **Bash**\n`ls`") }
    }

    fn rows<'a>(list: &[&'a Message], ask: impl Fn(&Message) -> Option<AskLine>) -> Vec<(Vec<i64>, bool)> {
        fold(list, |a, b| a.at[..10] == b.at[..10], |_| false, ask).iter().map(|r| (r.group.iter().map(|m| m.id).collect(), r.system)).collect()
    }

    #[test]
    fn any_system_lines_in_a_row_are_one_row() {
        let (a, b) = (presence(1, "Ana entrou na sala."), presence(2, "＠claude de Bia começou a ouvir."));
        let r = line(3, "2026-12-19T14:00:00Z", "@vibe", Some("reminder"), "⏰ **standup** · lembrete de Ana");
        let msg = line(4, "2026-12-19T14:00:00Z", "Ana <ana@x.com>", None, "oi");
        let c = presence(5, "Ana entrou na sala.");
        // one line alone is a system row of one; a regular message breaks the run
        assert_eq!(rows(&[&a, &b, &r, &msg, &c], |_| None), vec![(vec![1, 2, 3], true), (vec![4], false), (vec![5], true)]);
    }

    #[test]
    fn a_run_stops_at_the_day_and_at_a_moved_message() {
        let a = presence(1, "Ana entrou na sala.");
        let b = line(2, "2026-12-20T09:00:00Z", "@vibe", Some("presence"), "Bia entrou na sala.");
        let moved = Message { reply_to: Some(9), ..presence(3, "Ana moveu uma mensagem.") };
        let c = line(4, "2026-12-20T09:00:00Z", "@vibe", Some("presence"), "Ana entrou na sala.");
        assert_eq!(rows(&[&a, &b, &moved, &c], |_| None), vec![(vec![1], true), (vec![2], true), (vec![3], false), (vec![4], true)]);
    }

    #[test]
    fn answered_questions_of_your_claude_fold_with_system_lines() {
        let (a, q, b, q2) = (presence(1, "Ana entrou na sala."), ask(2), presence(3, "Bia entrou na sala."), ask(4));
        let line = |m: &Message| match m.id {
            2 => Some(AskLine::Group),
            4 => Some(AskLine::Alone),
            _ => None,
        };
        // "alone" is a system row by itself, and nothing joins it
        let c = presence(5, "Caio entrou na sala.");
        assert_eq!(rows(&[&a, &q, &b, &q2, &c], line), vec![(vec![1, 2, 3], true), (vec![4], true), (vec![5], true)]);
    }

    #[test]
    fn the_summary_counts_each_kind_and_names_people() {
        let text = |parts: Vec<(String, Ink)>| parts.into_iter().map(|p| p.0).collect::<String>();
        let (a, b, c) = (presence(1, "Ana entrou na sala."), presence(2, "Ana entrou na sala."), presence(3, "＠claude de Bia começou a ouvir."));
        assert_eq!(text(system_summary(&[&a, &b], |_| None)), "Ana entrou na sala.×2");
        // the words in the app's language (i18n.rs: pt-BR, or EN)
        let both = trf("{a} e {b}", &[("a", "Ana"), ("b", "Bia")]);
        assert_eq!(text(system_summary(&[&a, &b, &c], |_| None)), format!("{both} · {}×1 · {}×2", tr("começaram a ouvir"), tr("entraram na sala")));
        let (q, d) = (ask(4), done());
        let asked = |m: &Message| (m.id == 4).then_some(&d);
        assert_eq!(system_parts(&q).1, System::Ask);
        assert_eq!(text(system_summary(&[&a, &q], asked)), format!("Ana · {}×1 · {}×1", tr("perguntas"), tr("entraram na sala")));
        assert_eq!(text(system_summary(&[&q], asked)), format!("{} · Bash", tr("Aprovado")));
    }
}
