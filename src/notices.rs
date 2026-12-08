//! The chat's small lines (web chat/model.ts messageKind, foldMessages; Message.svelte's compact rows): @vibe's routine
//! notices are not drawn; reminders, issues and deploy banners are one muted line with an icon that opens on a click,
//! and a run of the same kind in a row (one reminder, issues, deploys) folds into one line.

use crate::api::Message;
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

/// A presence line (web Chat.svelte `message.tag === "presence"`, shared/presenceLine.ts): @vibe's quiet line for who
/// joined the room or whose agent started or stopped listening. One small centred line per event, no avatar or name.
pub fn is_presence(m: &Message) -> bool {
    m.tag.as_deref() == Some("presence")
}

/// The space above a presence line (web Chat.svelte `data-presence-line`): mt-3; none right under another presence
/// line, so lines in a row sit together; mt-6 when the faces of the message above hang in the gap. Under a day
/// divider its my-3 collapses into the mt-3.
pub fn presence_above(after_presence: bool, prev_faces: bool) -> f32 {
    if prev_faces {
        24.0
    } else if after_presence {
        0.0
    } else {
        12.0
    }
}

/// How many presence lines in a row fold into one line (Rafael, 2026-12-07: an agent that restarts its listener all day
/// left ~30 "started listening" lines in a row). The web draws one line per event; a run this long is one line here.
pub const PRESENCE_RUN: usize = 3;

/// The runs of presence rows to fold: (index of the first row, how many rows), each at least PRESENCE_RUN rows that sit
/// one after the other in the chat. A run never goes past a day (`same_day`), so the day's divider stays.
pub fn presence_runs(rows: &[Row], same_day: impl Fn(&Message, &Message) -> bool) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut i = 0;
    while i < rows.len() {
        if !is_presence(rows[i].m()) {
            i += 1;
            continue;
        }
        let mut end = i + 1;
        while end < rows.len() && is_presence(rows[end].m()) && same_day(rows[end - 1].m(), rows[end].m()) {
            end += 1;
        }
        if end - i >= PRESENCE_RUN {
            out.push((i, end - i));
        }
        i = end;
    }
    out
}

/// The language of a presence line's text (the server writes it in the room's: shared/presenceLine.ts presenceText):
/// Some(true) English, Some(false) Portuguese, None a text it doesn't know.
fn presence_english(text: &str) -> Option<bool> {
    let t = text.trim_end();
    if t.ends_with("listening.") || t.ends_with("joined the room.") {
        Some(true)
    } else if t.ends_with("ouvir.") || t.ends_with("entrou na sala.") {
        Some(false)
    } else {
        None
    }
}

/// A folded run's line, in the language of its lines (`en` when none says): the same event every time is that event
/// with how many times ("＠claude de Thales começou a ouvir 30 vezes"); different ones, how many ("30 avisos de presença").
pub fn presence_run_text(run: &[&Message], en: bool) -> String {
    let n = run.len();
    let en = run.iter().find_map(|m| presence_english(&m.text)).unwrap_or(en);
    let first = run.first().map_or("", |m| m.text.trim());
    if !first.is_empty() && run.iter().all(|m| m.text.trim() == first) {
        let event = first.trim_end_matches('.');
        if en { format!("{event} {n} times") } else { format!("{event} {n} vezes") }
    } else if en {
        format!("{n} presence updates")
    } else {
        format!("{n} avisos de presença")
    }
}

/// A deploy banner (web deployParts): a card whose root's title starts with 🚀. Its title without the rocket and how
/// many changes (Fields) it lists.
pub fn deploy_parts(m: &Message) -> Option<(String, usize)> {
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
    let rest = title.strip_prefix('🚀')?;
    let changes = elements.values().filter(|e| e.get("type").and_then(Value::as_str) == Some("Field")).count();
    Some((rest.trim_start().to_string(), changes))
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
        _ if !m.deleted && deploy_parts(m).is_some() => Kind::Deploy,
        _ => Kind::Regular,
    }
}

/// What makes a run (web foldKey): a reminder's first line, any issue, any deploy.
fn fold_key(m: &Message) -> Option<String> {
    match m.tag.as_deref() {
        Some("reminder") => Some(m.text.split('\n').next().unwrap_or("").to_string()),
        Some("issue") => Some("⚠issue".into()),
        _ if !m.deleted && deploy_parts(m).is_some() => Some("🚀deploy".into()),
        _ => None,
    }
}

/// A row the chat draws: one message, or a folded run (`group`, oldest first; the row shows the newest). `hidden`: the
/// routine notices not drawn that came after it (or before the first row), so a jump to one or its footer lands here.
pub struct Row<'a> {
    pub group: Vec<&'a Message>,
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

/// The web's foldMessages (without the approvals, which are the composer's): notices out, runs folded. A run never
/// goes past a day (`same_day`): the day's divider is its first message's.
pub fn fold<'a>(list: &[&'a Message], same_day: impl Fn(&Message, &Message) -> bool) -> Vec<Row<'a>> {
    let mut out: Vec<Row<'a>> = vec![];
    let mut early: Vec<&'a Message> = vec![];
    for &m in list {
        if is_notice(m) {
            match out.last_mut() {
                Some(prev) => prev.hidden.push(m),
                None => early.push(m),
            }
            continue;
        }
        let key = fold_key(m);
        match out.last_mut() {
            Some(prev) if key.is_some() && fold_key(prev.m()) == key && same_day(prev.m(), m) => prev.group.push(m),
            _ => out.push(Row { group: vec![m], hidden: std::mem::take(&mut early) }),
        }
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

    #[test]
    fn presence_lines_are_their_own_rows_and_sit_together() {
        let list = [
            msg(1, "@vibe", "Leandro's ＠claude started listening.", Some("presence")),
            msg(2, "@vibe", "Leandro's ＠claude started listening.", Some("presence")),
            msg(3, "@vibe", "Leandro's ＠claude stopped listening.", Some("presence")),
            msg(4, "@vibe", "Leandro's @claude started listening.", None),
        ];
        assert!(list[..3].iter().all(is_presence));
        // the tag decides, not the text
        assert!(!is_presence(&list[3]));
        let refs: Vec<&Message> = list.iter().collect();
        let rows = fold(&refs, |_, _| true);
        let ids: Vec<Vec<i64>> = rows.iter().map(|r| r.group.iter().map(|m| m.id).collect()).collect();
        // one line per event (web: no fold), never a hidden notice
        assert_eq!(ids, vec![vec![1], vec![2], vec![3], vec![4]]);
        assert!(rows.iter().all(|r| r.hidden.is_empty()));
        assert_eq!(presence_above(false, false), 12.0);
        assert_eq!(presence_above(true, false), 0.0);
        assert_eq!(presence_above(true, true), 24.0);
        assert_eq!(presence_above(false, true), 24.0);
    }

    fn runs_of(list: &[Message]) -> Vec<(usize, usize)> {
        let refs: Vec<&Message> = list.iter().collect();
        presence_runs(&fold(&refs, |_, _| true), |_, _| true)
    }

    fn on(id: i64) -> Message {
        msg(id, "@vibe", "Thales's ＠claude started listening.", Some("presence"))
    }

    #[test]
    fn presence_runs_of_three_or_more_fold() {
        let talk = |id| msg(id, "Ana <ana@x.test>", "oi", None);
        // one and two in a row: drawn one by one
        assert!(runs_of(&[on(1)]).is_empty());
        assert!(runs_of(&[on(1), on(2), talk(3)]).is_empty());
        // three: one run
        assert_eq!(runs_of(&[on(1), on(2), on(3)]), vec![(0, 3)]);
        // thirty after a message
        let mut list = vec![talk(0)];
        list.extend((1..=30).map(on));
        assert_eq!(runs_of(&list), vec![(1, 30)]);
        // a message between them breaks the run: 2 + 3
        assert_eq!(runs_of(&[on(1), on(2), talk(3), on(4), on(5), on(6), talk(7)]), vec![(3, 3)]);
        // a hidden notice doesn't (it folds under the row above it)
        assert_eq!(runs_of(&[on(1), msg(2, "@vibe", "x", Some("notice")), on(3), on(4)]), vec![(0, 3)]);
        // nor across a day
        let refs: Vec<Message> = (1..=6).map(on).collect();
        let refs: Vec<&Message> = refs.iter().collect();
        let rows = fold(&refs, |_, _| true);
        assert_eq!(presence_runs(&rows, |a, b| !(a.id == 2 && b.id == 3)), vec![(2, 4)]);
    }

    #[test]
    fn a_run_says_what_happened_how_many_times() {
        let same: Vec<Message> = (1..=30).map(on).collect();
        let same: Vec<&Message> = same.iter().collect();
        assert_eq!(presence_run_text(&same, false), "Thales's ＠claude started listening 30 times");
        let pt: Vec<Message> = (1..=3).map(|i| msg(i, "@vibe", "＠claude de Thales começou a ouvir.", Some("presence"))).collect();
        let pt: Vec<&Message> = pt.iter().collect();
        assert_eq!(presence_run_text(&pt, true), "＠claude de Thales começou a ouvir 3 vezes");
        // mixed: how many, in the lines' language
        let mixed = [on(1), msg(2, "@vibe", "Thales's ＠claude stopped listening.", Some("presence")), msg(3, "@vibe", "Ana joined the room.", Some("presence"))];
        let mixed: Vec<&Message> = mixed.iter().collect();
        assert_eq!(presence_run_text(&mixed, false), "3 presence updates");
        let mixed_pt = [msg(1, "@vibe", "Ana entrou na sala.", Some("presence")), msg(2, "@vibe", "＠claude de Ana parou de ouvir.", Some("presence")), msg(3, "@vibe", "Ana entrou na sala.", Some("presence"))];
        let mixed_pt: Vec<&Message> = mixed_pt.iter().collect();
        assert_eq!(presence_run_text(&mixed_pt, true), "3 avisos de presença");
        // a text it doesn't know: the app's language
        let odd = [msg(1, "@vibe", "?", Some("presence")), msg(2, "@vibe", "!", Some("presence")), msg(3, "@vibe", "?", Some("presence"))];
        let odd: Vec<&Message> = odd.iter().collect();
        assert_eq!(presence_run_text(&odd, false), "3 avisos de presença");
        assert_eq!(presence_run_text(&odd, true), "3 presence updates");
    }

    #[test]
    fn notices_are_hidden_and_runs_fold() {
        let mut deploy = msg(6, "Ana <ana@x.test>", "", None);
        deploy.by_agent = true;
        deploy.card = Some(json!({"root": "c", "elements": {"c": {"type": "Card", "props": {"title": "🚀 Site novo"}}, "f1": {"type": "Field"}, "f2": {"type": "Field"}}}));
        let mut deploy2 = deploy.clone();
        deploy2.id = 7;
        let list = [
            msg(1, "@vibe", "Ana entrou", Some("notice")),
            msg(2, "@vibe", "⏰ **daily** Bom dia\n\nO que tem hoje", Some("reminder")),
            msg(3, "@vibe", "⏰ **daily** Bom dia\n\nOutro dia", Some("reminder")),
            msg(4, "@vibe", "⏰ **weekly** Semana", Some("reminder")),
            msg(5, "@vibe", "↩ Reabri a thread", None),
            deploy,
            deploy2,
            msg(8, "Ana <ana@x.test>", "oi", None),
        ];
        let refs: Vec<&Message> = list.iter().collect();
        let rows = fold(&refs, |_, _| true);
        let ids: Vec<Vec<i64>> = rows.iter().map(|r| r.group.iter().map(|m| m.id).collect()).collect();
        assert_eq!(ids, vec![vec![2, 3], vec![4], vec![6, 7], vec![8]]);
        // the hidden notices belong to a row: the first (the one before any row) and the one after the weekly
        assert_eq!(rows[0].hidden.iter().map(|m| m.id).collect::<Vec<_>>(), vec![1]);
        assert!(rows[1].holds(5) && !rows[2].holds(5));
        assert_eq!(rows[1].newest_first().iter().map(|m| m.id).collect::<Vec<_>>(), vec![5, 4]);
        // a run doesn't fold across a day
        let split = fold(&refs, |a, b| !(a.id == 2 && b.id == 3));
        assert_eq!(split[0].group.len(), 1);
        assert_eq!(split[1].group.iter().map(|m| m.id).collect::<Vec<_>>(), vec![3]);
        // only notices: no row
        assert!(fold(&refs[..1], |_, _| true).is_empty());
        assert_eq!((rows[0].id(), rows[0].m().id), (2, 3));
        assert_eq!(kind(rows[2].m()), Kind::Deploy);
        assert_eq!(deploy_parts(rows[2].m()), Some(("Site novo".into(), 2)));
        assert_eq!(kind(rows[3].m()), Kind::Regular);
    }

    #[test]
    fn reminder_and_issue_parts() {
        assert_eq!(reminder_parts("⏰ **daily** Bom dia\n\nCorpo"), (Some("daily".into()), "Bom dia".into(), "Corpo".into()));
        assert_eq!(reminder_parts("⏰ Sem nome"), (None, "Sem nome".into(), String::new()));
        assert_eq!(issue_parts("⚠ Caiu o build\n\nDetalhes aqui"), ("Caiu o build".into(), "Detalhes aqui".into()));
    }
}
