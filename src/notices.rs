//! The chat's small lines (web chat/model.ts messageKind, foldMessages, systemSummary): @vibe's routine notices are not
//! drawn; the system lines in a row (who joined, whose agent started or stopped listening, @vibe's reminders, deploy
//! banners) are one centred line (system_line.rs draws it); a person's reminder and an issue are one muted line with an
//! icon that opens on a click, and a run of the same one folds.

use crate::api::Message;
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

/// One line's words (web SystemLine `text`): a deploy's title, a reminder's name and what it says, else the text.
pub fn system_text(m: &Message) -> Vec<(String, Ink)> {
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
pub fn system_summary(lines: &[&Message]) -> Vec<(String, Ink)> {
    let head = |m: &Message| deploy(m).map_or_else(|| m.text.split('\n').next().unwrap_or("").to_string(), |d| d.title);
    let times = |n: usize| (format!("×{n}"), Ink::Times);
    let Some(first) = lines.first() else { return vec![] };
    if lines.iter().all(|m| head(m) == head(first)) {
        let mut out = system_text(first);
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

/// The web's foldMessages (without the approvals, which are the composer's): notices out, runs folded. System lines in a
/// row are one row, whatever they say and whoever they are about; one that stands `alone` is a row by itself. A run never
/// goes past a day (`same_day`): the day's divider is its first message's.
pub fn fold<'a>(list: &[&'a Message], same_day: impl Fn(&Message, &Message) -> bool, alone: impl Fn(&Message) -> bool) -> Vec<Row<'a>> {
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
        let system = is_system(m);
        let open = system && !alone(m);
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
/// whose answer is that thread; Gui, Dec 18): the click opens the thread, as its card does. With a body to show, or
/// for an issue, the click shows it. The newest run's thread first.
pub fn notice_click(row: &Row, epics: &[crate::api::Epic]) -> NoticeClick {
    let m = row.m();
    if kind(m) != Kind::Reminder || !reminder_parts(&m.text).2.trim().is_empty() {
        return NoticeClick::Toggle;
    }
    let thread = row.group.iter().rev().find_map(|g| epics.iter().find(|e| e.from_message_id == Some(g.id)));
    thread.map_or(NoticeClick::Toggle, |e| NoticeClick::Thread(e.id.clone()))
}

/// An issue's head (its first paragraph, without the ⚠) and body (web issueParts).
pub fn issue_parts(text: &str) -> (String, String) {
    let (head, body) = text.split_once("\n\n").unwrap_or((text, ""));
    (head.trim_start_matches('⚠').trim_start().to_string(), body.to_string())
}

#[cfg(test)]
mod tests {

    #[test]
    fn call_lines_as_the_web_reads_them() {
        assert_eq!(call_line("📞 iniciou uma call."), Some(CallLine::On));
        assert_eq!(call_line("📞 started a call."), Some(CallLine::On));
        assert_eq!(call_line("📞 Call não atendida."), Some(CallLine::Missed));
        assert_eq!(call_line("📞 Call de 12 min."), Some(CallLine::Ended(12)));
        assert_eq!(call_line("📞 Call, 3 min."), Some(CallLine::Ended(3)));
        assert_eq!(call_line("📞 Call de dez min."), None);
        assert_eq!(call_line("📞 Call de 3 min"), None);
        assert_eq!(call_line("oi"), None);
    }

    use super::*;
    use serde_json::json;

    fn msg(id: i64, from: &str, text: &str, tag: Option<&str>) -> Message {
        let mut m: Message = serde_json::from_value(json!({"id": id, "at": "2026-12-03T12:00:00Z", "from": from, "text": text})).unwrap();
        m.tag = tag.map(String::from);
        m
    }

    fn rows<'a>(list: &'a [Message], alone: impl Fn(&Message) -> bool) -> Vec<Row<'a>> {
        fold(&list.iter().collect::<Vec<_>>(), |_, _| true, alone)
    }

    fn ids(rows: &[Row]) -> Vec<(Vec<i64>, bool)> {
        rows.iter().map(|r| (r.group.iter().map(|m| m.id).collect(), r.system)).collect()
    }

    /// The app's words in the language the tests run in.
    fn words(pt: &'static str, en: &'static str) -> &'static str {
        if crate::i18n::english() { en } else { pt }
    }

    fn said(lines: &[Message]) -> String {
        system_summary(&lines.iter().collect::<Vec<_>>()).iter().map(|(t, ink)| if *ink == Ink::Times { format!(" {t}") } else { t.clone() }).collect()
    }

    fn banner(id: i64, title: &str) -> Message {
        let mut m = msg(id, "Ana <ana@x.test>", "", None);
        m.by_agent = true;
        m.card = Some(json!({"root": "c", "elements": {"c": {"type": "Card", "props": {"title": title}}, "l": {"type": "LinkButton", "props": {"label": "PR 12", "url": "https://x.test/12"}}}}));
        m
    }

    /// Presence lines, @vibe's reminders and deploy banners in a row are one row (web foldMessages, Gimenes "C + B");
    /// anything else breaks it, a day too.
    #[test]
    fn system_lines_in_a_row_are_one_row() {
        let on = |id| msg(id, "@vibe", "＠claude de Ana começou a ouvir.", Some("presence"));
        let mut moved = msg(6, "@vibe", "Ana moveu uma mensagem para cá.", Some("presence"));
        moved.reply_to = Some(1);
        let list = [
            on(1),
            msg(2, "@vibe", "⏰ **diário** · lembrete de Ana\n\nO que tem hoje", Some("reminder")),
            msg(3, "@vibe", "x", Some("notice")),
            banner(4, "🚀 Site novo"),
            msg(5, "Ana <ana@x.test>", "oi", None),
            moved,
            on(7),
            // the same text without the tag is a message, and a person's own reminder is not @vibe's
            msg(8, "@vibe", "＠claude de Ana começou a ouvir.", None),
            msg(9, "Ana <ana@x.test>", "⏰ **diário** oi", Some("reminder")),
        ];
        let got = rows(&list, |_| false);
        assert_eq!(ids(&got), [(vec![1, 2, 4], true), (vec![5], false), (vec![6], false), (vec![7], true), (vec![8], false), (vec![9], false)]);
        assert!(got[0].holds(3), "a hidden notice does not break the run");
        let refs: Vec<&Message> = list[..2].iter().collect();
        assert_eq!(fold(&refs, |_, _| false, |_| false).len(), 2, "not across a day");
        // a deleted banner is no system line
        assert!(!is_system(&Message { deleted: true, ..banner(1, "🚀 x") }));
    }

    /// A reminder or a deploy with a reply in its thread, or a thread started from it, is a row of its own.
    #[test]
    fn a_system_line_with_a_conversation_stands_alone() {
        let on = |id| msg(id, "@vibe", "Ana entrou na sala.", Some("presence"));
        let mut reply = msg(9, "Bia <bia@x.test>", "feito", None);
        reply.reply_to = Some(2);
        let mut room = crate::api::Room { messages: vec![on(1), msg(2, "@vibe", "⏰ **a** x", Some("reminder")), on(3), banner(4, "🚀 b"), on(5), reply], ..Default::default() };
        let shape = |room: &crate::api::Room| ids(&rows(&room.messages, standalone(room))).into_iter().map(|(g, _)| g).collect::<Vec<_>>();
        assert_eq!(shape(&room), [vec![1], vec![2], vec![3, 4, 5], vec![9]]);
        room.epics.push(serde_json::from_value(json!({"id": "e1", "title": "B", "from_message_id": 4})).unwrap());
        assert_eq!(shape(&room), [vec![1], vec![2], vec![3], vec![4], vec![5], vec![9]]);
        // a reply from another thread leaves it where it was
        room.epics.clear();
        room.messages[5].epic_id = Some("e2".into());
        assert_eq!(shape(&room)[0], [1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_system_row_says_who_and_how_many() {
        let p = |id, text: &str| msg(id, "@vibe", text, Some("presence"));
        // the same line many times is that line, counted
        assert_eq!(said(&[p(1, "Thales's ＠claude started listening."), p(2, "Thales's ＠claude started listening.")]), "Thales's ＠claude started listening. ×2");
        assert_eq!(said(&[p(1, "Ana entrou na sala.")]), "Ana entrou na sala.");
        // the people in order of appearance, then each kind in its order; both languages are read
        let mixed = [p(1, "Ana entrou na sala."), p(2, "Bia's ＠claude-2 stopped listening."), p(3, "＠claude de Ana começou a ouvir."), p(4, "Caio joined the room.")];
        assert_eq!(said(&mixed), words("Ana, Bia e Caio · começaram a ouvir ×1 · pararam de ouvir ×1 · entraram na sala ×2", "Ana, Bia and Caio · started listening ×1 · stopped listening ×1 · joined the room ×2"));
        let five = ["Ana", "Bia", "Caio", "Duda", "Eva"].map(|w| p(1, &format!("{w} entrou na sala.")));
        assert_eq!(said(&five), words("Ana, Bia e mais 3 · entraram na sala ×5", "Ana, Bia and 3 more · joined the room ×5"));
        assert_eq!(said(&[p(1, "?"), p(2, "!")]), words("outros avisos ×2", "other notices ×2"));
        // a reminder names its owner, a deploy nobody
        let r = |id, name: &str| msg(id, "@vibe", &format!("⏰ **{name}** · lembrete de Ana\n\ncorpo"), Some("reminder"));
        assert_eq!(said(&[r(1, "diário"), banner(2, "🚀 Site")]), words("Ana · lembretes ×1 · no ar ×1", "Ana · reminders ×1 · live ×1"));
        assert_eq!(said(&[r(1, "diário"), r(2, "diário")]), "diário · lembrete de Ana ×2");
        assert_eq!(system_text(&r(1, "diário"))[0], ("diário".into(), Ink::Name));
    }

    #[test]
    fn notices_are_hidden_and_runs_fold() {
        let ana = "Ana <ana@x.test>";
        let list = [
            msg(1, "@vibe", "Ana entrou", Some("notice")),
            msg(2, ana, "⏰ **daily** Bom dia\n\nO que tem hoje", Some("reminder")),
            msg(3, ana, "⏰ **daily** Bom dia\n\nOutro dia", Some("reminder")),
            msg(4, ana, "⏰ **weekly** Semana", Some("reminder")),
            msg(5, "@vibe", "↩ Reabri a thread", None),
            msg(6, ana, "⚠ Caiu", Some("issue")),
            msg(7, ana, "⚠ Caiu de novo", Some("issue")),
            msg(8, ana, "oi", None),
        ];
        let got = rows(&list, |_| false);
        assert_eq!(ids(&got).into_iter().map(|r| r.0).collect::<Vec<_>>(), [vec![2, 3], vec![4], vec![6, 7], vec![8]]);
        // the hidden notices belong to a row: the first (the one before any row) and the one after the weekly
        assert_eq!(got[0].hidden.iter().map(|m| m.id).collect::<Vec<_>>(), vec![1]);
        assert!(got[1].holds(5) && !got[2].holds(5));
        assert_eq!(got[1].newest_first().iter().map(|m| m.id).collect::<Vec<_>>(), vec![5, 4]);
        // a run doesn't fold across a day
        let refs: Vec<&Message> = list.iter().collect();
        let split = fold(&refs, |a, b| !(a.id == 2 && b.id == 3), |_| false);
        assert_eq!(split[0].group.len(), 1);
        assert_eq!(split[1].group.iter().map(|m| m.id).collect::<Vec<_>>(), vec![3]);
        // only notices: no row
        assert!(rows(&list[..1], |_| false).is_empty());
        assert_eq!((got[0].id(), got[0].m().id), (2, 3));
        assert_eq!(kind(got[3].m()), Kind::Regular);
        let d = banner(9, "🚀 Site novo");
        assert_eq!(kind(&d), Kind::Deploy);
        assert_eq!(deploy(&d), Some(Deploy { title: "Site novo".into(), link: Some(("PR 12".into(), "https://x.test/12".into())) }));
    }

    /// Gui, Dec 18: the smart Inbox's "Revisão do dia" is a person's reminder with no body; a thread its agent started
    /// from it opens on a click. One with a body, one with no thread and an issue show what they say.
    #[test]
    fn a_reminder_that_started_a_thread_opens_it() {
        let ana = "Ana <ana@x.test>";
        let epic = |id: &str, from: i64| -> crate::api::Epic { serde_json::from_value(json!({"id": id, "title": "Day start", "from_message_id": from})).unwrap() };
        let review = [msg(19, ana, "Revisão do dia [@ana-claude](https://x.test/a/a_1)", Some("reminder"))];
        let row = &rows(&review, |_| false)[0];
        assert_eq!(notice_click(row, &[epic("e9", 7), epic("e1", 19)]), NoticeClick::Thread("e1".into()));
        assert_eq!(notice_click(row, &[epic("e9", 7)]), NoticeClick::Toggle, "no thread: nothing to open");
        let body = [msg(2, ana, "⏰ **daily** Bom dia\n\nO que tem hoje", Some("reminder"))];
        assert_eq!(notice_click(&rows(&body, |_| false)[0], &[epic("e1", 2)]), NoticeClick::Toggle, "a body to show");
        let issue = [msg(3, ana, "⚠ Caiu", Some("issue"))];
        assert_eq!(notice_click(&rows(&issue, |_| false)[0], &[epic("e1", 3)]), NoticeClick::Toggle);
        // a folded run opens the newest fire's thread
        let run = [msg(4, ana, "Revisão do dia", Some("reminder")), msg(5, ana, "Revisão do dia", Some("reminder"))];
        let row = &rows(&run, |_| false)[0];
        assert_eq!(row.group.len(), 2);
        assert_eq!(notice_click(row, &[epic("old", 4), epic("new", 5)]), NoticeClick::Thread("new".into()));
        assert_eq!(notice_click(row, &[epic("old", 4)]), NoticeClick::Thread("old".into()));
    }

    /// The same line's mention link reads as the @name its chip shows, not as Markdown (md::plain_mentions).
    #[test]
    fn a_notice_line_reads_its_mention_as_a_name() {
        let (_, head, _) = reminder_parts("Revisão do dia [@guilherme-rodrigues-claude](https://chat.decocms.com/a/a_1)");
        assert_eq!(crate::md::plain_mentions(&head), "Revisão do dia @guilherme-rodrigues-claude");
    }

    #[test]
    fn reminder_and_issue_parts() {
        assert_eq!(reminder_parts("⏰ **daily** Bom dia\n\nCorpo"), (Some("daily".into()), "Bom dia".into(), "Corpo".into()));
        assert_eq!(reminder_parts("⏰ Sem nome"), (None, "Sem nome".into(), String::new()));
        assert_eq!(issue_parts("⚠ Caiu o build\n\nDetalhes aqui"), ("Caiu o build".into(), "Detalhes aqui".into()));
    }
}
