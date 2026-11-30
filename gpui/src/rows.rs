//! A thread's messages as rows: what each one shows (computed once per room update) and how it is drawn.
//! The look follows the egui app's `message_row`, `thread_card`, `quote_line`, `file_chip`, `day_divider`,
//! `working_banner` and `live_ui::footers` (which follow the web's chat/Message.svelte).

use crate::api::{Message, Room, display_text, split_from};
use crate::images::Images;
use crate::live::{Ack, Receipt, agent_of};
use crate::theme::{self, Palette};
use chrono::{DateTime, Local};
use gpui_kit::assets::IconName;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// The thread that started at a message: its card under it.
#[derive(Clone)]
pub struct ThreadCard {
    pub id: String,
    title: SharedString,
    owner: String,
    line: SharedString,
}

pub struct Row {
    pub id: i64,
    /// Same author as the row above, within 5 minutes: no face, no name.
    cont: bool,
    /// The day, on the first row of each day.
    day: Option<SharedString>,
    label: SharedString,
    label_color: Hsla,
    time: SharedString,
    zone: SharedString,
    text: SharedString,
    markdown: bool,
    deleted: bool,
    edited: bool,
    done: bool,
    /// An agent's tile (glyph, colour); None = a person's face.
    agent: Option<(&'static str, Hsla)>,
    email: String,
    /// (email, name, snippet) of the message it answers.
    quote: Option<(String, SharedString, SharedString)>,
    /// (name, size).
    files: Vec<(SharedString, SharedString)>,
    reactions: Vec<(SharedString, usize)>,
    card: Option<SharedString>,
    pub thread: Option<ThreadCard>,
    /// Ack lines under the message ("✓ claude de ana fez isso"), with their colour.
    statuses: Vec<(SharedString, Hsla)>,
    /// Who saw it: (email, is an agent).
    readers: Vec<(String, bool)>,
    /// The row after the last message: who is working in the thread (agent kind, text, person's email).
    banner: Option<(String, SharedString, String)>,
}

fn local(at: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(at).ok().map(|t| t.with_timezone(&Local))
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// ("Name", "email"); an agent or @vibe has no email.
pub fn person(from: &str) -> (String, String) {
    let (n, e) = split_from(from);
    if e.is_empty() { (n.split('@').next().unwrap_or(n).to_string(), n.to_string()) } else { (n.to_string(), e.to_string()) }
}

/// Same rule as web/features/chat/model.ts: same author and kind, < 5 min, not a reply.
fn continues(a: &Message, b: &Message) -> bool {
    let close = match (local(&a.at), local(&b.at)) {
        (Some(x), Some(y)) => (y - x).num_seconds() < 300,
        _ => false,
    };
    a.from == b.from && a.by_agent == b.by_agent && close && b.reply_to.is_none() && b.card.is_none()
}

/// "Hoje", "Ontem", else "quarta, 18 de nov." (with the year when it isn't this year), as web model.ts dayLabel.
fn day_label(d: chrono::NaiveDate, today: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    if d == today {
        return "Hoje".into();
    }
    if today.pred_opt() == Some(d) {
        return "Ontem".into();
    }
    const WEEK: [&str; 7] = ["segunda", "terça", "quarta", "quinta", "sexta", "sábado", "domingo"];
    const MONTH: [&str; 12] = ["jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.", "dez."];
    let mut s = format!("{}, {} de {}", WEEK[d.weekday().num_days_from_monday() as usize], d.day(), MONTH[d.month0() as usize]);
    if d.year() != today.year() {
        s.push_str(&format!(" de {}", d.year()));
    }
    s
}

/// The time zone after a message's time, as the web's chatZone ("GMT-3").
fn zone(t: &DateTime<Local>) -> String {
    use chrono::Offset;
    let secs = t.offset().fix().local_minus_utc();
    let (h, m) = (secs / 3600, (secs.abs() % 3600) / 60);
    match (secs, m) {
        (0, _) => "GMT".into(),
        (_, 0) => format!("GMT{h:+}"),
        _ => format!("GMT{h:+}:{m:02}"),
    }
}

/// "agora", "5 min", "2 h", "3 d" (web room-scope controller `ago`).
fn ago(ts: i64) -> String {
    let m = ((now_ms() - ts) as f64 / 60000.0).round() as i64;
    match m {
        ..1 => "agora".into(),
        1..60 => format!("{m} min"),
        60..1440 => format!("{} h", (m as f64 / 60.0).round()),
        _ => format!("{} d", (m as f64 / 1440.0).round()),
    }
}

/// "Claude Opus 5.5" from "claude-opus-5-5" (web chat/model.ts prettyModel); anything else as it is.
fn pretty_model(v: &str) -> String {
    let parts: Vec<&str> = v.split('-').collect();
    match parts.as_slice() {
        ["claude", fam @ ("opus" | "sonnet" | "haiku" | "fable"), a, b, rest @ ..] if a.parse::<u32>().is_ok() && b.parse::<u32>().is_ok() && rest.len() <= 1 => {
            format!("Claude {}{} {a}.{b}", fam[..1].to_uppercase(), &fam[1..])
        }
        _ => v.to_string(),
    }
}

#[derive(Default)]
struct Footer {
    statuses: Vec<(SharedString, Hsla)>,
    readers: Vec<(String, bool)>,
}

/// The web's messageFooters for one thread: each agent's latest ack under its message, each reader's face under the
/// last message of someone else they saw. (The egui app also folds a run's readers into its last message.)
fn footers(room: &Room, list: &[&Message], p: &Palette) -> HashMap<i64, Footer> {
    let Some(live) = &room.live else { return HashMap::new() };
    let now = now_ms();
    let mut out: HashMap<i64, Footer> = HashMap::new();
    let (mut latest, mut seen) = (HashSet::new(), HashSet::new());
    let mut acks: Vec<&Ack> = live.acks.iter().collect();
    acks.sort_by_key(|a| -a.ts);
    for a in acks {
        let key = (a.msg_id, agent_of(&a.name, &a.who), a.email.clone());
        if !latest.insert(key.clone()) || a.status == "dismissed" {
            continue;
        }
        let name = format!("{} de {}", a.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| pretty_model(&a.who)), live.name(&a.email));
        let line = match a.status.as_str() {
            "blocked" => Some((format!("⏸ {name} espera você no terminal{} · {}", a.note.as_deref().map(|n| format!(": {n}")).unwrap_or_default(), ago(a.ts)), gpui_kit::rgb(0xf2a600).into())),
            "doing" if now - a.ts < 20 * 60_000 => Some((format!("{} {name} está fazendo isso · {}", theme::agent(a.kind.as_deref().unwrap_or(&a.who)).0, ago(a.ts)), p.muted_fg)),
            "done" => Some((format!("✓ {name} fez isso"), p.muted_fg)),
            _ => None,
        };
        seen.insert(key);
        if let Some((text, color)) = line {
            out.entry(a.msg_id).or_default().statuses.push((text.into(), color));
        }
    }
    let mut readers: Vec<Receipt> = vec![];
    for r in &live.receipts {
        match readers.iter_mut().find(|o| agent_of(&o.name, &o.who) == agent_of(&r.name, &r.who) && o.email == r.email) {
            Some(o) => (o.read, o.delivered) = (o.read.max(r.read), o.delivered.max(r.delivered)),
            None => readers.push(r.clone()),
        }
    }
    for r in readers {
        // your own read point is not news to you; nobody's face sits on their own message
        if r.person && r.email == live.me {
            continue;
        }
        let upto = r.read.max(r.delivered);
        let own = |m: &Message| person(&m.from).1 == r.email && m.by_agent != r.person;
        let Some(m) = list.iter().rev().find(|m| m.id <= upto && !own(m)) else { continue };
        if seen.contains(&(m.id, agent_of(&r.name, &r.who), r.email.clone())) {
            continue;
        }
        let f = out.entry(m.id).or_default();
        if !f.readers.iter().any(|(e, a)| *e == r.email && *a != r.person) {
            f.readers.push((r.email.clone(), !r.person));
        }
    }
    out
}

/// Who works in this thread (web threadWorkers): agents with a fresh "doing" ack on its messages.
fn worker(room: &Room, thread: &str, list: &[&Message]) -> Option<(String, SharedString, String)> {
    let live = room.live.as_ref()?;
    let now = now_ms();
    let epic = room.epics.iter().find(|e| e.id == thread);
    if epic.is_some_and(|e| e.archived) {
        return None;
    }
    let branched: HashSet<i64> = room.epics.iter().filter(|e| e.id != thread).filter_map(|e| e.from_message_id).collect();
    let mut ids: HashSet<i64> = list.iter().filter(|m| !branched.contains(&m.id)).map(|m| m.id).collect();
    ids.extend(epic.and_then(|e| e.from_message_id));
    let mut acks: Vec<&Ack> = live.acks.iter().filter(|a| ids.contains(&a.msg_id)).collect();
    acks.sort_by_key(|a| -a.ts);
    let mut keys = HashSet::new();
    acks.retain(|a| keys.insert((a.msg_id, agent_of(&a.name, &a.who), a.email.clone())));
    let mut names: Vec<String> = vec![];
    let mut first: Option<(String, String)> = None;
    for a in acks.iter().filter(|a| a.status == "doing" && now - a.ts < 20 * 60_000) {
        let label = format!("{} de {}", a.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| pretty_model(&a.who)), live.name(&a.email));
        if !names.contains(&label) {
            names.push(label);
            first.get_or_insert((a.kind.clone().unwrap_or_else(|| a.who.clone()), a.email.clone()));
        }
    }
    let (kind, email) = first?;
    let verb = if names.len() == 1 { "está" } else { "estão" };
    Some((kind, format!("{} {verb} trabalhando nisso", names.join(", ")).into(), email))
}

pub fn build(room: &Room, thread: &str, p: &Palette) -> Vec<Row> {
    let msgs: Vec<&Message> = room.messages.iter().filter(|m| m.epic_id.as_deref().unwrap_or("main") == thread).collect();
    let mut foot = footers(room, &msgs, p);
    let today = Local::now().date_naive();
    let mut rows = Vec::with_capacity(msgs.len() + 1);
    let mut prev: Option<&Message> = None;
    for m in &msgs {
        let (name, email) = person(&m.from);
        let via = m.from_agent.clone().unwrap_or_default();
        let vibe = m.from == "@vibe";
        let time = local(&m.at);
        let new_day = prev.is_none_or(|q| local(&q.at).map(|t| t.date_naive()) != time.map(|t| t.date_naive()));
        let (glyph, tile, family) = theme::agent(if vibe { "gemini" } else { &via });
        let (label, label_color) = if vibe {
            ("@vibe".to_string(), p.foreground)
        } else if m.by_agent {
            let base = m.via.clone().unwrap_or_else(|| family.to_string());
            (format!("{base} de {name}"), if family == "claude" { p.claude_name } else { p.foreground })
        } else {
            (name.clone(), p.foreground)
        };
        let quote = m.reply_quote.as_ref().map(|q| {
            let (who, mail) = person(q["from"].as_str().unwrap_or(""));
            let text = display_text(q["text"].as_str().unwrap_or("")).split_whitespace().collect::<Vec<_>>().join(" ");
            (mail, format!("@{who}").into(), text.chars().take(200).collect::<String>().into())
        });
        let reactions = m.reactions.iter().flatten().filter_map(|(emoji, who)| Some((emoji.clone().into(), who.as_array()?.len())).filter(|(_, n)| *n > 0)).collect();
        let thread_here = room.epics.iter().find(|e| e.from_message_id == Some(m.id) && e.id != thread).map(|e| {
            let in_it = || room.messages.iter().filter(|x| x.epic_id.as_deref() == Some(&e.id));
            let (done, replies) = (e.tasks.iter().filter(|t| t.done).count(), in_it().count());
            let mut line = String::new();
            if e.archived {
                line.push_str("✓ concluído · ");
            }
            if !e.tasks.is_empty() {
                line.push_str(&format!("{done}/{} tarefas · ", e.tasks.len()));
            }
            line.push_str(&if replies == 1 { "1 resposta".to_string() } else { format!("{replies} respostas") });
            if let Some(t) = in_it().filter_map(|x| local(&x.at)).max() {
                let min = (Local::now() - t).num_minutes();
                line.push_str(&match min {
                    ..1 => " · agora".to_string(),
                    1..60 => format!(" · última há {min} min"),
                    60..1440 => format!(" · última há {} h", (min as f32 / 60.0).round()),
                    _ => format!(" · última há {} d", (min as f32 / 1440.0).round()),
                });
            }
            ThreadCard { id: e.id.clone(), title: e.title.clone().into(), owner: person(e.owner.as_deref().unwrap_or("")).1, line: line.into() }
        });
        let f = foot.remove(&m.id).unwrap_or_default();
        rows.push(Row {
            id: m.id,
            cont: !new_day && prev.is_some_and(|q| continues(q, m)),
            day: time.filter(|_| new_day).map(|t| day_label(t.date_naive(), today).into()),
            label: label.into(),
            label_color,
            time: time.map(|t| t.format("%H:%M").to_string()).unwrap_or_default().into(),
            zone: time.map(|t| zone(&t)).unwrap_or_default().into(),
            text: display_text(&m.text).into(),
            markdown: m.by_agent || vibe,
            deleted: m.deleted,
            edited: m.edited,
            done: m.tag.as_deref() == Some("done"),
            agent: (m.by_agent || vibe).then_some((glyph, tile)),
            email: if vibe { String::new() } else { email },
            quote,
            files: m
                .files
                .iter()
                .map(|f| {
                    let size = f["size"].as_f64().map(|b| if b >= 1e6 { format!("{:.1} MB", b / 1e6) } else { format!("{:.0} KB", (b / 1e3).max(1.0)) });
                    (f["name"].as_str().unwrap_or("arquivo").to_string().into(), size.unwrap_or_default().into())
                })
                .collect(),
            reactions,
            card: m.card.as_ref().map(|c| c["title"].as_str().unwrap_or("Card").to_string().into()),
            thread: thread_here,
            statuses: f.statuses,
            readers: f.readers,
            banner: None,
        });
        prev = Some(m);
    }
    if let Some(banner) = worker(room, thread, &msgs) {
        rows.push(Row {
            id: -1,
            cont: false,
            day: None,
            label: Default::default(),
            label_color: p.foreground,
            time: Default::default(),
            zone: Default::default(),
            text: Default::default(),
            markdown: false,
            deleted: false,
            edited: false,
            done: false,
            agent: None,
            email: String::new(),
            quote: None,
            files: vec![],
            reactions: vec![],
            card: None,
            thread: None,
            statuses: vec![],
            readers: vec![],
            banner: Some(banner),
        });
    }
    rows
}

/// A person's photo once it is here, else a tinted initial.
// ponytail: the web's generated face (boring.ts `beam`) for people with no photo; the egui app has it in avatar.rs.
pub fn face(images: &Images, email: &str, px_size: f32) -> AnyElement {
    let photo = crate::avatar::version(email).and_then(|v| images.get(&format!("/api/avatar/{}?v={v}", crate::person::url_encode(email))));
    match photo {
        Some(image) => img(image).size(px(px_size)).rounded_full().flex_shrink_0().into_any_element(),
        None => div()
            .size(px(px_size))
            .flex_shrink_0()
            .rounded_full()
            .bg(theme::tint(email))
            .flex()
            .items_center()
            .justify_center()
            .text_color(white())
            .text_size(px(px_size * 0.42))
            .font_weight(FontWeight::SEMIBOLD)
            .child(SharedString::from(email.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()))
            .into_any_element(),
    }
}

/// A face with a ring in `ring` (it sits over something).
fn ringed(images: &Images, email: &str, size: f32, ring: Hsla) -> Div {
    div().flex_shrink_0().rounded_full().p(px(2.)).bg(ring).child(face(images, email, size))
}

fn banner(kind: &str, text: &SharedString, email: &str, p: &Palette, images: &Images) -> AnyElement {
    let (glyph, bg, _) = theme::agent(kind);
    let bg = if glyph == "✻" && p.dark { p.claude_name } else { bg };
    let fg: Hsla = white();
    div()
        .px_3()
        .pt_4()
        .pb_3()
        .child(
            div()
                .min_h(px(56.))
                .px_4()
                .py_3()
                .rounded(px(16.))
                .bg(bg)
                .text_color(fg)
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .relative()
                        .size(px(32.))
                        .flex_shrink_0()
                        .rounded(px(10.))
                        .bg(theme::alpha(fg, 0.15))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(glyph)
                        .child(div().absolute().right(px(-8.)).bottom(px(-10.)).child(ringed(images, email, 16., fg))),
                )
                .child(div().flex_1().min_w_0().text_size(px(14.)).child(text.clone()))
                .child(glyph),
        )
        .into_any_element()
}

/// One message. `open_thread` runs with the epic id when its thread card is clicked.
pub fn render(row: &Row, p: &Palette, images: &Images, open_thread: Rc<dyn Fn(&str, &mut Window, &mut App)>) -> AnyElement {
    if let Some((kind, text, email)) = &row.banner {
        return banner(kind, text, email, p, images);
    }
    let left = if row.cont {
        div().w(px(40.)).flex_shrink_0().into_any_element()
    } else if let Some((glyph, tile)) = row.agent {
        // the agent's 40 px tile with the person it speaks for at its corner (20 px, ringed)
        div()
            .relative()
            .size(px(40.))
            .flex_shrink_0()
            .rounded(px(12.))
            .bg(tile)
            .flex()
            .items_center()
            .justify_center()
            .text_color(white())
            .text_size(px(18.))
            .child(glyph)
            .when(!row.email.is_empty(), |d| d.child(div().absolute().right(px(-8.)).bottom(px(-8.)).child(ringed(images, &row.email, 20., p.background))))
            .into_any_element()
    } else {
        face(images, &row.email, 40.)
    };

    let body = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .when(!row.cont, |d| {
            d.child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .h(px(20.))
                    .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(row.label_color).child(row.label.clone()))
                    .when(row.done, |d| d.child(div().text_size(px(11.)).px_1p5().rounded_full().border_1().border_color(p.edge).bg(p.card).text_color(p.success).child("entregue")))
                    .child(div().flex().items_baseline().gap_1().text_color(p.muted_fg).child(div().text_size(px(12.)).child(row.time.clone())).child(div().text_size(px(10.)).child(row.zone.clone()))),
            )
        })
        .child(if row.deleted {
            div().text_size(px(14.)).line_height(px(24.)).italic().text_color(p.muted_fg).child("Mensagem apagada").into_any_element()
        } else if row.text.is_empty() {
            div().into_any_element()
        } else if row.markdown {
            div().text_size(px(14.)).line_height(px(24.)).child(TextView::markdown(ElementId::NamedInteger("msg".into(), row.id as u64), row.text.clone()).selectable(true)).into_any_element()
        } else {
            div().text_size(px(14.)).line_height(px(24.)).child(row.text.clone()).into_any_element()
        })
        .when(row.edited && !row.deleted, |d| d.child(div().text_size(px(12.)).text_color(p.muted_fg).child("(editada)")))
        .when_some(row.card.clone(), |d, title| {
            d.child(
                div()
                    .mt_1p5()
                    .p_3()
                    .max_w(px(560.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.card)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().text_size(px(12.)).text_color(p.muted_fg).child("Card: ainda não desenhado no build GPUI")),
            )
        })
        .when(!row.files.is_empty(), |d| {
            d.child(div().flex().flex_wrap().gap_2().mt_2().children(row.files.iter().map(|(name, size)| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.card)
                    .child(Icon::new(IconName::FileText).with_size(px(16.)).text_color(p.muted_fg))
                    .child(div().text_size(px(14.)).child(name.clone()))
                    .child(div().text_size(px(12.)).text_color(p.muted_fg).child(size.clone()))
            })))
        })
        .when(!row.reactions.is_empty(), |d| {
            d.child(div().flex().flex_wrap().gap_1().mt_1().children(row.reactions.iter().map(|(e, n)| {
                div().flex().items_center().gap_1().px_2().h(px(24.)).rounded_full().border_1().border_color(p.border).bg(p.muted).text_size(px(12.)).text_color(p.muted_fg).child(div().text_size(px(14.)).child(e.clone())).child(n.to_string())
            })))
        })
        .when_some(row.thread.clone(), |d, t| {
            let id = t.id.clone();
            d.child(
                div()
                    .id(ElementId::NamedInteger("thread-card".into(), row.id as u64))
                    .mt_2()
                    .p_3()
                    .max_w(px(560.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.background)
                    .flex()
                    .items_center()
                    .gap_3()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::alpha(p.accent, 0.5)))
                    .child(face(images, &t.owner, 32.))
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).child(div().text_size(px(14.)).truncate().child(t.title)).child(div().text_size(px(12.)).text_color(p.muted_fg).truncate().child(t.line)))
                    .child(Icon::new(IconName::ArrowRight).with_size(px(16.)).text_color(p.muted_fg))
                    .on_click(move |_, window, cx| open_thread(&id, window, cx)),
            )
        });

    let line = div().flex().gap_4().px_3().pt(px(if row.cont { 2. } else { 4. })).pb(px(2.)).rounded(px(8.)).hover(|s| s.bg(theme::alpha(p.muted, 0.6))).child(left).child(body);

    div()
        .flex()
        .flex_col()
        .when_some(row.day.clone(), |d, day| {
            d.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .pt_3()
                    .pb_2()
                    .px_3()
                    .child(div().flex_1().h(px(1.)).bg(p.border))
                    .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(p.muted_fg).child(day))
                    .child(div().flex_1().h(px(1.)).bg(p.border)),
            )
        })
        .when(!row.cont && row.day.is_none(), |d| d.pt_1())
        .when_some(row.quote.clone(), |d, (mail, who, text)| {
            // the reply line: a spine from the avatar column, the quoted person's face, @name and the snippet
            d.child(
                div()
                    .h(px(22.))
                    .mt_1()
                    .pl(px(31.))
                    .pr_3()
                    .flex()
                    .items_end()
                    .child(div().w(px(25.)).h(px(11.)).flex_shrink_0().border_l_2().border_t_2().rounded_tl(px(6.)).border_color(theme::alpha(p.muted_fg, 0.35)))
                    .child(div().h_full().flex_1().min_w_0().flex().items_center().gap_1().child(face(images, &mail, 16.)).child(div().flex_shrink_0().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(theme::alpha(p.foreground, 0.8)).child(who)).child(div().text_size(px(14.)).text_color(p.muted_fg).truncate().child(text))),
            )
        })
        .child(line)
        .when(!row.statuses.is_empty() || !row.readers.is_empty(), |d| {
            d.child(
                div()
                    .h(px(24.))
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .children(row.statuses.iter().map(|(text, color)| div().text_size(px(12.)).text_color(*color).truncate().child(text.clone())))
                    .when(!row.readers.is_empty(), |d| d.child(div().flex().items_center().children(row.readers.iter().take(6).map(|(email, _)| div().ml(px(-6.)).child(ringed(images, email, 16., p.background)))))),
            )
        })
        .into_any_element()
}
