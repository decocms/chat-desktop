//! The Inbox's briefing (Pamela's Inbox v2), a port of decocms/chat web/features/application/briefing.ts: a short
//! title, at most two sentences and at most three buttons, beside the one list (inbox.rs `rows`). Pure, fed by data
//! the app already has: the requests of the list's rows (the waits of /api/me), the device's clock and the names of
//! who waits. The phrase bank is a list of rules, the first that matches wins; each rule has two variants that take
//! turns by the device's calendar day, so a phrase does not show two days running. A title has at most 32 characters
//! and a sentence at most 90, counted on the text in the app's language: a name or a number that makes it too long
//! falls back to the rule's short variant. Keep it in step with the web's file (same rules, same pt/en strings).
//! No egui here: panels.rs draws it.

use crate::api::Wait;
use crate::i18n::{tr_in, trf_in};
use chrono::{Datelike, NaiveDate};
use std::cmp::Ordering;

pub const TITLE_MAX: usize = 32;
pub const SENTENCE_MAX: usize = 90;
/// The briefing's buttons, and the requests its summary names.
pub const BUTTONS: usize = 3;

/// The kinds the bar over the composer acts on, in the order it shows them (web waits/doneAction.ts DONE_ORDER).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoneKind {
    /// Your agent stuck on you.
    B,
    /// Your Claude's question.
    A,
    /// A broadcast for you to mark done or read (c<task>, broadcast.rs).
    C,
    /// A message for you.
    M,
    /// Your task in review.
    T,
    /// An open thread of yours.
    E,
}

// a broadcast before a message: the sender's reminder is an @mention in the same thread, and the row's verb stays
// "Marcar como feito"
const DONE_ORDER: [DoneKind; 6] = [DoneKind::B, DoneKind::A, DoneKind::C, DoneKind::M, DoneKind::T, DoneKind::E];

fn done_kind(r: &str) -> Option<DoneKind> {
    match r.chars().next()? {
        'b' => Some(DoneKind::B),
        'a' => Some(DoneKind::A),
        'm' => Some(DoneKind::M),
        'c' => Some(DoneKind::C),
        't' => Some(DoneKind::T),
        'e' => Some(DoneKind::E),
        _ => None,
    }
}

fn order_of(k: DoneKind) -> usize {
    DONE_ORDER.iter().position(|o| *o == k).unwrap_or(DONE_ORDER.len())
}

/// What a row asks of you: the verb in its row and on its button.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub kind: DoneKind,
    /// The verb, in Portuguese (a key for `tr`): the bar's main action for this wait.
    pub verb: &'static str,
    /// Its place among the requests (your agent blocked, a one-click ok, a thread to close, a reply).
    pub rank: u8,
    /// One click does it (an ok on a task, closing a thread): "Uma é rapidinha".
    pub quick: bool,
    /// When it started waiting (ms): the oldest first inside a rank.
    pub ts: f64,
    /// Who waits, a person's first name (a message for you); None for your agent, a task or a thread.
    pub who: Option<String>,
    pub wait: Wait,
}

/// A request wait: one the bar over the composer acts on. An open thread of yours only once it is ready to close.
fn is_request(w: &Wait) -> bool {
    match done_kind(&w.r#ref) {
        None => false,
        Some(DoneKind::E) => crate::inbox::thread_wait(w).is_some_and(|t| t.ready),
        Some(_) => true,
    }
}

fn first_name(name: &str) -> String {
    name.split_whitespace().next().unwrap_or("").to_string()
}

/// The request of one row from its waits: the one the bar would show first (b › a › m › t › e), the oldest inside it.
pub fn request_of<'a>(waits: impl IntoIterator<Item = &'a Wait>) -> Option<Request> {
    let mut best: Option<&Wait> = None;
    for w in waits {
        if !is_request(w) {
            continue;
        }
        let Some(b) = best else {
            best = Some(w);
            continue;
        };
        let (a, o) = (order_of(done_kind(&w.r#ref)?), order_of(done_kind(&b.r#ref)?));
        if a < o || (a == o && w.ts < b.ts) {
            best = Some(w);
        }
    }
    let best = best?;
    let kind = done_kind(&best.r#ref)?;
    let (verb, rank) = match kind {
        DoneKind::B | DoneKind::A => ("Responder", 0),
        DoneKind::T => ("Aprovar", 1),
        DoneKind::E => ("Fechar", 2),
        DoneKind::M => ("Responder", 3),
        DoneKind::C if crate::broadcast::wait(best).is_some_and(|(m, _)| m == crate::broadcast::Mode::Ack) => ("Marcar como ciente", 3),
        DoneKind::C => ("Marcar como feito", 3),
    };
    let who = (matches!(kind, DoneKind::M | DoneKind::C) && !best.author.is_empty() && best.author != "ai").then(|| {
        let name = best.author_name.as_deref().filter(|n| !n.is_empty()).unwrap_or_else(|| best.author.split('@').next().unwrap_or(""));
        first_name(name)
    });
    Some(Request { kind, verb, rank, quick: matches!(kind, DoneKind::T | DoneKind::E), ts: best.ts as f64, who, wait: best.clone() })
}

/// The order of the requests: by rank, then the one that waits the longest.
pub fn request_order(a: &Request, b: &Request) -> Ordering {
    a.rank.cmp(&b.rank).then(a.ts.total_cmp(&b.ts))
}

/// Characters as a person counts them (an emoji is one; a composed one is its code points), as the web's `[...text]`.
pub fn text_length(text: &str) -> usize {
    text.chars().count()
}

/// The device's local day as a number (its calendar date, not hours/24): the variants take turns by it, the same
/// across DST (web `localDay`: Date.UTC(y, m, d) / 864e5).
pub fn local_day(d: NaiveDate) -> i64 {
    (d - NaiveDate::from_ymd_opt(1970, 1, 1).expect("epoch")).num_days()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Context {
    /// The requests in the list.
    pub n: usize,
    /// The first request is one click.
    pub quick: bool,
    /// How many requests are your agent blocked on you (b).
    pub urgent: usize,
    /// Local hour 0–23 and weekday 0 (Sunday)–6.
    pub hour: u32,
    pub dow: u32,
    /// The person who waits the longest on a message for you, and for how many hours.
    pub wait_name: Option<String>,
    pub wait_hours: f64,
}

/// The briefing's context from the list's requests, in the list's order (web HomeBriefing's `title` input).
pub fn context(requests: &[&Request], now_ms: f64, hour: u32, dow: u32) -> Context {
    let waiting = requests.iter().filter(|r| r.who.is_some()).min_by(|a, b| a.ts.total_cmp(&b.ts));
    Context {
        n: requests.len(),
        quick: requests.first().is_some_and(|r| r.quick),
        urgent: requests.iter().filter(|r| r.kind == DoneKind::B).count(),
        hour,
        dow,
        wait_name: waiting.and_then(|r| r.who.clone()),
        wait_hours: waiting.map_or(0.0, |r| (now_ms - r.ts) / 3_600_000.0),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Title {
    pub text: String,
    pub rule: u8,
}

/// The title (Pamela's phrase bank, tab Frases): the first rule that matches wins. `day`: `local_day`.
pub fn title(ctx: &Context, en: bool, day: i64) -> Title {
    let n = ctx.n.to_string();
    let urgent = ctx.urgent.to_string();
    let name = ctx.wait_name.clone().unwrap_or_default();
    let t = |pt: &'static str| trf_in(en, pt, &[("n", &n), ("name", &name)]);
    let u = |pt: &'static str| trf_in(en, pt, &[("n", &urgent)]);
    // a rule's variants; in each, the first phrase that fits wins, the last is the short one
    let pick = |rule: u8, variants: Vec<Vec<String>>| {
        let variant = &variants[day.rem_euclid(variants.len() as i64) as usize];
        let text = variant.iter().find(|s| text_length(s) <= TITLE_MAX).unwrap_or_else(|| variant.last().expect("a phrase")).clone();
        Title { text, rule }
    };
    let late = ctx.hour >= 22 || ctx.hour < 5;
    if ctx.n == 0 {
        return if ctx.hour >= 18 || ctx.hour < 5 {
            pick(1, vec![vec![t("Zerado. Pode desligar, sério.")], vec![t("Zerado. Até amanhã.")]])
        } else {
            pick(1, vec![vec![t("Zerado. Vai pegar um café ☕")], vec![t("Zerado. Aproveita o respiro.")]])
        };
    }
    if late && ctx.urgent > 0 {
        return if ctx.urgent == 1 {
            pick(2, vec![vec![t("Ainda por aqui? Só 1 é urgente.")], vec![t("Tarde, mas 1 é urgente.")]])
        } else {
            pick(
                2,
                vec![
                    vec![u("Ainda por aqui? {n} são urgentes."), t("Ainda por aqui?")],
                    vec![u("Tarde, mas {n} são urgentes."), t("Tarde, mas tem urgência.")],
                ],
            )
        };
    }
    if ctx.dow == 1 && ctx.hour < 12 {
        return if ctx.n == 1 {
            pick(4, vec![vec![t("Segunda! Sobrou 1 da sexta.")], vec![t("Segunda. Só 1 pra começar.")]])
        } else {
            pick(
                4,
                vec![
                    vec![t("Segunda! Sobraram {n} da sexta."), t("Segunda! Sobrou coisa da sexta.")],
                    vec![t("Segunda. {n} pra começar."), t("Segunda. Bora começar.")],
                ],
            )
        };
    }
    if ctx.dow == 5 && ctx.hour >= 14 && ctx.n <= 3 {
        return pick(
            5,
            vec![vec![t("Fecha {n} e o fim de semana é seu."), t("Fecha e o fim de semana é seu.")], vec![t("Sexta! Só {n} e pronto."), t("Sexta! Quase lá.")]],
        );
    }
    if ctx.wait_hours >= 12.0 && !name.is_empty() {
        return pick(
            6,
            vec![vec![t("{name} precisa de você."), t("Tem gente precisando de você.")], vec![t("{name} está te esperando."), t("Tem gente te esperando.")]],
        );
    }
    if ctx.n >= 6 {
        return pick(7, vec![vec![t("Dia cheio: {n} pedidos."), t("Dia cheio hoje.")], vec![t("{n} pedidos. Um de cada vez."), t("Dia cheio hoje.")]]);
    }
    if ctx.n == 1 {
        return pick(8, vec![vec![t("Só 1 coisa. Moleza.")], vec![t("Só 1 coisa te esperando.")]]);
    }
    if ctx.quick {
        pick(9, vec![vec![t("{n} te esperando. Uma é rapidinha."), t("{n} te esperando.")], vec![t("{n} pedidos. Um é num clique."), t("{n} pedidos.")]])
    } else {
        pick(9, vec![vec![t("{n} te esperando. Uma por vez."), t("{n} te esperando.")], vec![t("{n} pedidos pra você."), t("{n} pedidos.")]])
    }
}

/// A piece of a sentence: plain text, or the name of a row (`key`): hovering it lights the row.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub text: String,
    pub key: Option<String>,
}

impl Part {
    fn plain(text: impl Into<String>) -> Self {
        Self { text: text.into(), key: None }
    }
}

pub type Sentence = Vec<Part>;

/// One request in the summary: its row and that row's thread title (None for a conversation: the fragment leaves the
/// place out).
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub key: String,
    pub request: Request,
    pub title: Option<String>,
}

const HOLE: &str = "\u{0}";

/// `text` cut at its holes, with the holes' parts in between.
fn around(text: &str, holes: Vec<Vec<Part>>) -> Sentence {
    let mut out = vec![];
    let mut holes = holes.into_iter();
    for (i, piece) in text.split(HOLE).enumerate() {
        if i > 0 {
            out.extend(holes.next().unwrap_or_default());
        }
        if !piece.is_empty() {
            out.push(Part::plain(piece));
        }
    }
    out
}

/// A fragment for one request: with the place (the thread's name, a link) or, short, without it.
fn fragment(item: &Item, en: bool, full: bool) -> Sentence {
    let r = &item.request;
    let place = item.title.as_ref().filter(|_| full);
    let name = r.who.as_deref().unwrap_or("");
    let f = |pt: &'static str| trf_in(en, pt, &[("thread", HOLE), ("name", name)]);
    let text = match (r.kind, place.is_some()) {
        (DoneKind::B, true) => f("seu agent espera você em {thread}"),
        (DoneKind::B, false) => f("seu agent espera você"),
        (DoneKind::A, true) => f("seu agent perguntou algo em {thread}"),
        (DoneKind::A, false) => f("seu agent perguntou algo"),
        (DoneKind::M, true) if r.who.is_some() => f("{name} te chamou em {thread}"),
        (DoneKind::M, false) if r.who.is_some() => f("{name} te chamou"),
        (DoneKind::M, true) => f("alguém te chamou em {thread}"),
        (DoneKind::M, false) => f("alguém te chamou"),
        (DoneKind::T, true) => f("{thread} espera seu ok"),
        (DoneKind::T, false) => f("tem tarefa pra aprovar"),
        (DoneKind::E, true) => f("{thread} dá pra fechar"),
        (DoneKind::E, false) => f("uma thread dá pra fechar"),
        (DoneKind::C, true) if r.who.is_some() => f("{name} mandou um comunicado em {thread}"),
        (DoneKind::C, false) if r.who.is_some() => f("{name} mandou um comunicado"),
        (DoneKind::C, true) => f("chegou um comunicado em {thread}"),
        (DoneKind::C, false) => f("chegou um comunicado"),
    };
    match place {
        Some(p) => around(&text, vec![vec![Part { text: p.clone(), key: Some(item.key.clone()) }]]),
        None => vec![Part::plain(text)],
    }
}

fn sentence_length(s: &Sentence) -> usize {
    s.iter().map(|p| text_length(&p.text)).sum()
}

/// A sentence's first letter in capitals, and its full stop.
fn finish(parts: &Sentence) -> Sentence {
    let mut out = parts.clone();
    if let Some(first) = out.first_mut() {
        let mut c = first.text.chars();
        if let Some(f) = c.next() {
            first.text = f.to_uppercase().chain(c).collect();
        }
    }
    out.push(Part::plain("."));
    out
}

/// "A e B": the copy's join, with both sides kept as parts.
fn both(a: &Sentence, b: &Sentence, en: bool) -> Sentence {
    around(&trf_in(en, "{a} e {b}", &[("a", HOLE), ("b", HOLE)]), vec![a.clone(), b.clone()])
}

/// Two requests of the same kind with a place each, in one fragment ("A e B esperam seu ok"); None otherwise.
fn together(a: &Item, b: &Item, en: bool) -> Option<Sentence> {
    if a.request.kind != b.request.kind {
        return None;
    }
    let (ta, tb) = (a.title.as_ref()?, b.title.as_ref()?);
    let text = match a.request.kind {
        DoneKind::T => trf_in(en, "{a} e {b} esperam seu ok", &[("a", HOLE), ("b", HOLE)]),
        DoneKind::E => trf_in(en, "{a} e {b} dão pra fechar", &[("a", HOLE), ("b", HOLE)]),
        _ => return None,
    };
    let link = |t: &String, k: &String| vec![Part { text: t.clone(), key: Some(k.clone()) }];
    Some(around(&text, vec![link(ta, &a.key), link(tb, &b.key)]))
}

/// The summary (v1, the mock's template): the first three requests in at most two sentences — "A e B. C." — each at
/// most 90 characters. Too long: fewer requests, then the first one without its place, then nothing.
pub fn summary(items: &[Item], en: bool) -> Vec<Sentence> {
    let fits = |s: &[Sentence]| s.iter().all(|x| sentence_length(x) <= SENTENCE_MAX);
    for k in (1..=BUTTONS.min(items.len())).rev() {
        let f: Vec<Sentence> = items[..k].iter().map(|i| fragment(i, en, true)).collect();
        // two of the same kind say it once: "A e B esperam seu ok"
        let pair = if k >= 2 { together(&items[0], &items[1], en) } else { None };
        let first = pair.unwrap_or_else(|| if k >= 2 { both(&f[0], &f[1], en) } else { f[0].clone() });
        let sentences = if k == 3 { vec![finish(&first), finish(&f[2])] } else { vec![finish(&first)] };
        if fits(&sentences) {
            return sentences;
        }
    }
    let Some(first) = items.first() else { return vec![] };
    let short = vec![finish(&fragment(first, en, false))];
    if fits(&short) { short } else { vec![] }
}

/// The weekdays, Sunday first (keys for `tr`).
pub const WEEKDAYS: [&str; 7] = ["Domingo", "Segunda", "Terça", "Quarta", "Quinta", "Sexta", "Sábado"];

/// The date line: the weekday and the date, in the app's language ("Sexta, 11 de dezembro", "Friday, December 11").
pub fn date_line(d: NaiveDate, en: bool) -> String {
    let w = tr_in(en, WEEKDAYS[d.weekday().num_days_from_sunday() as usize]);
    let m = crate::dayline::month_long(d.month0() as usize, en);
    if en { format!("{w}, {m} {}", d.day()) } else { format!("{w}, {} de {m}", d.day()) }
}

/// The sky of the date line: the sun in the morning, a low sun in the afternoon, the moon at night.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Sun,
    Sunset,
    Moon,
}

pub fn sky(hour: u32) -> Sky {
    if !(5..18).contains(&hour) {
        Sky::Moon
    } else if hour < 12 {
        Sky::Sun
    } else {
        Sky::Sunset
    }
}

// Ported from decocms/chat scripts/briefing.test.ts: the same cases, in both languages.
