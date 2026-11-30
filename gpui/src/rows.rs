//! A thread's messages as rows: what each one shows (computed once per room update) and how it is drawn.

use crate::api::{Message, Room, display_text, split_from};
use crate::images::Images;
use crate::theme::{self, Palette};
use chrono::{DateTime, Local};
use gpui_kit::component::text::TextView;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;

pub struct Row {
    pub id: i64,
    /// Same author as the row above, within 5 minutes: no face, no name.
    cont: bool,
    /// The day, on the first row of each day.
    day: Option<SharedString>,
    label: SharedString,
    label_color: Hsla,
    time: SharedString,
    text: SharedString,
    markdown: bool,
    deleted: bool,
    edited: bool,
    done: bool,
    /// An agent's tile (glyph, colour); None = a person's face.
    agent: Option<(&'static str, Hsla)>,
    email: String,
    initial: SharedString,
    quote: Option<(SharedString, SharedString)>,
    files: Vec<SharedString>,
    reactions: Vec<(SharedString, usize)>,
    card: Option<SharedString>,
    /// The thread that started at this message: (epic id, title, replies).
    pub thread: Option<(String, SharedString, usize)>,
}

fn local(at: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(at).ok().map(|t| t.with_timezone(&Local))
}

/// ("Name", "email"); an agent or @vibe has no email.
fn person(from: &str) -> (String, String) {
    let (n, e) = split_from(from);
    if e.is_empty() { (n.split('@').next().unwrap_or(n).to_string(), n.to_string()) } else { (n.to_string(), e.to_string()) }
}

/// Same rule as web/features/chat/model.ts: same author and kind, < 5 min, not a reply.
fn continues(a: &Message, b: &Message) -> bool {
    let close = match (local(&a.at), local(&b.at)) {
        (Some(x), Some(y)) => (y - x).num_seconds() < 300 && x.date_naive() == y.date_naive(),
        _ => false,
    };
    a.from == b.from && a.by_agent == b.by_agent && close && b.reply_to.is_none() && b.card.is_none()
}

fn day_label(t: &DateTime<Local>) -> String {
    let days = (Local::now().date_naive() - t.date_naive()).num_days();
    match days {
        0 => crate::i18n::tr("Hoje").to_string(),
        1 => crate::i18n::tr("Ontem").to_string(),
        _ => t.format("%d/%m/%Y").to_string(),
    }
}

pub fn build(room: &Room, thread: &str, p: &Palette) -> Vec<Row> {
    let msgs: Vec<&Message> = room.messages.iter().filter(|m| m.epic_id.as_deref().unwrap_or("main") == thread).collect();
    let mut rows = Vec::with_capacity(msgs.len());
    let mut prev: Option<&Message> = None;
    for m in msgs {
        let (name, email) = person(&m.from);
        let via = m.from_agent.clone().unwrap_or_default();
        let vibe = m.from == "@vibe";
        let time = local(&m.at);
        let day = time.filter(|t| prev.and_then(|q| local(&q.at)).is_none_or(|q| q.date_naive() != t.date_naive())).map(|t| day_label(&t).into());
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
            let who = person(q["from"].as_str().unwrap_or("")).0;
            let text: String = display_text(q["text"].as_str().unwrap_or("")).lines().next().unwrap_or("").chars().take(140).collect();
            (who.into(), text.into())
        });
        let reactions = m
            .reactions
            .iter()
            .flatten()
            .filter_map(|(emoji, who)| Some((emoji.clone().into(), who.as_array()?.len())).filter(|(_, n)| *n > 0))
            .collect();
        let thread_here = room.epics.iter().find(|e| e.from_message_id == Some(m.id) && e.id != thread && !e.archived).map(|e| {
            let replies = room.messages.iter().filter(|x| x.epic_id.as_deref() == Some(&e.id)).count();
            (e.id.clone(), e.title.clone().into(), replies)
        });
        rows.push(Row {
            id: m.id,
            cont: day.is_none() && prev.is_some_and(|q| continues(q, m)),
            day,
            label: label.into(),
            label_color,
            time: time.map(|t| t.format("%H:%M").to_string()).unwrap_or_default().into(),
            text: display_text(&m.text).into(),
            markdown: m.by_agent || vibe,
            deleted: m.deleted,
            edited: m.edited,
            done: m.tag.as_deref() == Some("done"),
            agent: (m.by_agent || vibe).then_some((glyph, tile)),
            initial: name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default().into(),
            email,
            quote,
            files: m.files.iter().filter_map(|f| f["name"].as_str().map(|s| s.to_string().into())).collect(),
            reactions,
            card: m.card.as_ref().map(|c| c["title"].as_str().unwrap_or("Card").to_string().into()),
            thread: thread_here,
        });
        prev = Some(m);
    }
    rows
}

/// A person's photo once it is here, else a tinted initial.
pub fn face(images: &Images, email: &str, initial: &SharedString, px_size: f32) -> AnyElement {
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
            .child(initial.clone())
            .into_any_element(),
    }
}

fn chip(p: &Palette) -> Div {
    div().flex().items_center().gap_1().px_2().h(px(24.)).rounded_full().border_1().border_color(p.border).bg(p.muted).text_size(px(12.)).text_color(p.muted_fg)
}

/// One message. `open_thread` runs with the epic id when its thread chip is clicked.
pub fn render(row: &Row, p: &Palette, images: &Images, open_thread: Rc<dyn Fn(&str, &mut Window, &mut App)>) -> AnyElement {
    let left = if row.cont {
        div().w(px(40.)).flex_shrink_0().into_any_element()
    } else if let Some((glyph, tile)) = row.agent {
        div()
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
            .into_any_element()
    } else {
        face(images, &row.email, &row.initial, 40.)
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
                    .when(row.done, |d| d.child(div().text_size(px(11.)).px_1p5().rounded_full().bg(theme::alpha(p.success, 0.15)).text_color(p.success).child(crate::i18n::tr("entregue"))))
                    .child(div().text_size(px(12.)).text_color(p.muted_fg).child(row.time.clone())),
            )
        })
        .when_some(row.quote.clone(), |d, (who, text)| {
            d.child(
                div()
                    .flex()
                    .gap_1p5()
                    .pl_2()
                    .my_0p5()
                    .border_l_2()
                    .border_color(p.input)
                    .text_size(px(12.))
                    .text_color(p.muted_fg)
                    .child(div().font_weight(FontWeight::SEMIBOLD).flex_shrink_0().child(who))
                    .child(div().truncate().child(text)),
            )
        })
        .child(if row.deleted {
            div().text_size(px(14.)).italic().text_color(p.muted_fg).child(crate::i18n::tr("Mensagem apagada")).into_any_element()
        } else if row.text.is_empty() {
            div().into_any_element()
        } else if row.markdown {
            div().text_size(px(14.)).line_height(px(24.)).child(TextView::markdown(ElementId::NamedInteger("msg".into(), row.id as u64), row.text.clone()).selectable(true)).into_any_element()
        } else {
            div().text_size(px(14.)).line_height(px(24.)).child(row.text.clone()).into_any_element()
        })
        .when(row.edited && !row.deleted, |d| d.child(div().text_size(px(12.)).text_color(p.muted_fg).child(crate::i18n::tr("(editada)"))))
        .when_some(row.card.clone(), |d, title| {
            d.child(
                div()
                    .mt_1p5()
                    .p_3()
                    .max_w(px(520.))
                    .rounded(px(12.))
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
        .when(!row.files.is_empty(), |d| d.child(div().flex().flex_wrap().gap_1p5().mt_1().children(row.files.iter().map(|f| chip(p).child("📎").child(f.clone())))))
        .when(!row.reactions.is_empty(), |d| {
            d.child(div().flex().flex_wrap().gap_1().mt_1().children(row.reactions.iter().map(|(e, n)| chip(p).child(div().text_size(px(14.)).child(e.clone())).child(n.to_string()))))
        })
        .when_some(row.thread.clone(), |d, (id, title, replies)| {
            d.child(
                div().flex().mt_1().child(
                    div()
                        .id(ElementId::NamedInteger("thread-chip".into(), row.id as u64))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .h(px(32.))
                        .max_w(px(520.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.card)
                        .cursor_pointer()
                        .hover(|s| s.bg(p.muted))
                        .text_size(px(13.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(title))
                        .child(div().flex_shrink_0().text_size(px(12.)).text_color(p.link).child(match replies {
                            0 => "abrir thread →".to_string(),
                            1 => "1 resposta →".to_string(),
                            n => format!("{n} respostas →"),
                        }))
                        .on_click(move |_, window, cx| open_thread(&id, window, cx)),
                ),
            )
        });

    let line = div()
        .flex()
        .gap_4()
        .px_3()
        .pt(px(if row.cont { 2. } else { 4. }))
        .mt(px(if row.cont { 0. } else { 4. }))
        .rounded(px(8.))
        .hover(|s| s.bg(theme::alpha(p.muted, 0.6)))
        .child(left)
        .child(body);

    match &row.day {
        Some(day) => div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .py_2()
                    .px_3()
                    .child(div().flex_1().h(px(1.)).bg(p.border))
                    .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(p.muted_fg).child(day.clone()))
                    .child(div().flex_1().h(px(1.)).bg(p.border)),
            )
            .child(line)
            .into_any_element(),
        None => line.into_any_element(),
    }
}
