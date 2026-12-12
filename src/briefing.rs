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
    /// A message for you.
    M,
    /// Your task in review.
    T,
    /// An open thread of yours.
    E,
}

const DONE_ORDER: [DoneKind; 5] = [DoneKind::B, DoneKind::A, DoneKind::M, DoneKind::T, DoneKind::E];

fn done_kind(r: &str) -> Option<DoneKind> {
    match r.chars().next()? {
        'b' => Some(DoneKind::B),
        'a' => Some(DoneKind::A),
        'm' => Some(DoneKind::M),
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
    };
    let who = (kind == DoneKind::M && !best.author.is_empty() && best.author != "ai").then(|| {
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
#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Context {
        Context { n: 4, quick: true, urgent: 0, hour: 9, dow: 3, wait_name: None, wait_hours: 0.0 }
    }
    fn with(f: impl FnOnce(&mut Context)) -> Context {
        let mut c = ctx();
        f(&mut c);
        c
    }
    // day 0 picks the first variant of each rule, day 1 the second
    fn pt(c: Context) -> Title {
        title(&c, false, 0)
    }

    #[test]
    fn the_first_rule_that_matches_wins_in_pamelas_order() {
        assert_eq!(pt(with(|c| (c.n, c.hour) = (0, 10))), Title { text: "Zerado. Vai pegar um café ☕".into(), rule: 1 });
        assert_eq!(pt(with(|c| (c.n, c.hour) = (0, 19))).text, "Zerado. Pode desligar, sério.");
        assert_eq!(pt(with(|c| (c.n, c.hour) = (0, 3))).text, "Zerado. Pode desligar, sério.");
        // late with your agent blocked beats everything but zero
        assert_eq!(pt(with(|c| (c.n, c.hour, c.urgent, c.dow) = (3, 23, 1, 1))), Title { text: "Ainda por aqui? Só 1 é urgente.".into(), rule: 2 });
        // late without an urgent one falls through
        assert_eq!(pt(with(|c| (c.n, c.hour) = (3, 23))).rule, 9);
        assert_eq!(pt(with(|c| (c.n, c.dow, c.hour) = (1, 1, 9))).text, "Segunda! Sobrou 1 da sexta.");
        assert_eq!(pt(with(|c| (c.n, c.dow, c.hour) = (3, 1, 9))).text, "Segunda! Sobraram 3 da sexta.");
        assert_eq!(pt(with(|c| (c.n, c.dow, c.hour) = (3, 1, 13))).rule, 9);
        assert_eq!(pt(with(|c| (c.n, c.dow, c.hour) = (2, 5, 15))).text, "Fecha 2 e o fim de semana é seu.");
        assert_eq!(pt(with(|c| (c.n, c.dow, c.hour) = (4, 5, 15))).rule, 9);
        assert_eq!(pt(with(|c| (c.wait_name, c.wait_hours) = (Some("Bruno".into()), 14.0))).text, "Bruno precisa de você.");
        assert_eq!(pt(with(|c| (c.wait_name, c.wait_hours) = (Some("Bruno".into()), 11.0))).rule, 9);
        assert_eq!(pt(with(|c| c.n = 8)).text, "Dia cheio: 8 pedidos.");
        assert_eq!(pt(with(|c| c.n = 1)).text, "Só 1 coisa. Moleza.");
        assert_eq!(pt(with(|c| (c.n, c.quick) = (4, true))).text, "4 te esperando. Uma é rapidinha.");
        assert_eq!(pt(with(|c| (c.n, c.quick) = (3, false))).text, "3 te esperando. Uma por vez.");
    }

    fn cases() -> Vec<Context> {
        vec![
            with(|c| (c.n, c.hour) = (0, 9)),
            with(|c| (c.n, c.hour) = (0, 20)),
            with(|c| (c.n, c.hour, c.urgent) = (2, 23, 1)),
            with(|c| (c.n, c.hour, c.urgent) = (9, 23, 3)),
            with(|c| (c.n, c.dow, c.hour) = (1, 1, 9)),
            with(|c| (c.n, c.dow, c.hour) = (77, 1, 9)),
            with(|c| (c.n, c.dow, c.hour) = (3, 5, 16)),
            with(|c| (c.wait_name, c.wait_hours) = (Some("Bartolomeu Maximiliano".into()), 13.0)),
            with(|c| c.n = 999),
            with(|c| c.n = 1),
            with(|c| (c.n, c.quick) = (5, true)),
            with(|c| (c.n, c.quick) = (5, false)),
        ]
    }

    #[test]
    fn a_title_is_at_most_32_characters_a_long_name_or_number_takes_the_short_variant() {
        assert_eq!(text_length("Zerado. Vai pegar um café ☕"), 27);
        assert_eq!(pt(with(|c| (c.wait_name, c.wait_hours) = (Some("Maximiliano Bartolomeu".into()), 20.0))).text, "Tem gente precisando de você.");
        // "12 te esperando. Uma é rapidinha." is 33
        assert_eq!(pt(with(|c| (c.n, c.quick) = (5, true))).text, "5 te esperando. Uma é rapidinha.");
        assert_eq!(pt(with(|c| (c.n, c.dow, c.hour) = (120, 1, 8))).text, "Segunda! Sobraram 120 da sexta.");
        for en in [false, true] {
            for day in [0, 1] {
                for c in cases() {
                    let t = title(&c, en, day);
                    assert!(text_length(&t.text) <= TITLE_MAX, "{:?} en={en} day={day}: {:?}", c, t.text);
                }
            }
        }
    }

    #[test]
    fn each_rule_takes_turns_by_day_the_same_phrase_never_two_days_running() {
        let cases = vec![
            with(|c| (c.n, c.hour) = (0, 10)),
            with(|c| (c.n, c.hour) = (0, 20)),
            with(|c| (c.n, c.hour, c.urgent) = (1, 23, 1)),
            with(|c| (c.n, c.dow, c.hour) = (1, 1, 9)),
            with(|c| (c.n, c.dow, c.hour) = (2, 5, 15)),
            with(|c| (c.wait_name, c.wait_hours) = (Some("Bruno".into()), 13.0)),
            with(|c| c.n = 7),
            with(|c| c.n = 1),
            with(|c| (c.n, c.quick) = (3, true)),
            with(|c| (c.n, c.quick) = (3, false)),
        ];
        for c in cases {
            for day in [20430, 20431, 20432] {
                let (today, tomorrow) = (title(&c, false, day), title(&c, false, day + 1));
                assert_eq!(today.rule, tomorrow.rule);
                assert_ne!(today.text, tomorrow.text, "{c:?}");
            }
        }
    }

    #[test]
    fn the_day_is_the_devices_calendar_date_across_a_dst_change() {
        let d = |y, m, dd| NaiveDate::from_ymd_opt(y, m, dd).unwrap();
        assert_eq!(local_day(d(2026, 3, 8)) - local_day(d(2026, 3, 7)), 1);
        assert_eq!(local_day(d(1970, 1, 1)), 0);
        // the web's Date.UTC(2026, 11, 11) / 864e5
        assert_eq!(local_day(d(2026, 12, 11)), 20798);
        // the local day comes from the local date (chrono's Local, as the web's getFullYear/getMonth/getDate)
        let a = chrono::NaiveDateTime::new(d(2026, 12, 11), chrono::NaiveTime::from_hms_opt(0, 1, 0).unwrap());
        let b = chrono::NaiveDateTime::new(d(2026, 12, 11), chrono::NaiveTime::from_hms_opt(23, 59, 0).unwrap());
        assert_eq!(local_day(a.date()), local_day(b.date()));
    }

    #[test]
    fn english_the_same_rules_in_english_within_the_limits() {
        assert_eq!(title(&with(|c| (c.n, c.hour) = (0, 10)), true, 0).text, "All clear. Go grab a coffee ☕");
        assert_eq!(title(&with(|c| (c.n, c.quick) = (4, true)), true, 0).text, "4 waiting on you. One is quick.");
        assert_eq!(title(&with(|c| (c.wait_name, c.wait_hours) = (Some("Bruno".into()), 14.0)), true, 0).text, "Bruno needs you.");
    }

    fn wait(r: &str, f: impl FnOnce(&mut Wait)) -> Wait {
        let mut w = Wait {
            book_id: "aaaaaa".into(),
            room: "Produto".into(),
            r#ref: r.into(),
            thread: "t1".into(),
            author: "bruno@test".into(),
            author_name: Some("Bruno Lima".into()),
            text: "pode olhar?".into(),
            ts: 1,
            ..Default::default()
        };
        f(&mut w);
        w
    }
    fn req(r: &str, f: impl FnOnce(&mut Wait)) -> Option<Request> {
        request_of([&wait(r, f)])
    }
    fn item(key: &str, r: &str, title: Option<&str>, f: impl FnOnce(&mut Wait)) -> Item {
        Item { key: key.into(), request: req(r, f).unwrap(), title: title.map(String::from) }
    }
    fn text(s: &[Sentence]) -> String {
        s.iter().map(|x| x.iter().map(|p| p.text.as_str()).collect::<String>()).collect::<Vec<_>>().join(" ")
    }
    fn none(_: &mut Wait) {}
    fn task(w: &mut Wait) {
        w.author = String::new();
    }
    fn ready(w: &mut Wait) {
        (w.text, w.author) = ("review|4/4".into(), String::new());
    }

    #[test]
    fn the_verbs_are_the_bars() {
        assert_eq!(req("m1", none).unwrap().verb, "Responder");
        assert_eq!(req("b1", none).unwrap().verb, "Responder");
        assert_eq!(req("a1", none).unwrap().verb, "Responder");
        assert_eq!(req("t1", task).unwrap().verb, "Aprovar");
        assert_eq!(req("e1", |w| (w.text, w.author) = ("review|2/2".into(), String::new())).unwrap().verb, "Fechar");
        assert_eq!(req("e1", |w| (w.text, w.author) = ("doing|1/2".into(), String::new())), None);
        assert_eq!(req("e1", |w| (w.text, w.author) = ("doing|1/2".into(), "ai".into())), None);
        assert_eq!(req("uabc", none), None);
        assert!(req("t1", task).unwrap().quick);
        assert!(!req("m1", none).unwrap().quick);
        // a person's first name, never your agent's or a task's
        assert_eq!(req("m1", none).unwrap().who.as_deref(), Some("Bruno"));
        assert_eq!(req("m1", |w| w.author_name = None).unwrap().who.as_deref(), Some("bruno"));
        assert_eq!(req("b1", none).unwrap().who, None);
        assert_eq!(req("m1", |w| w.author = "ai".into()).unwrap().who, None);
    }

    #[test]
    fn a_rows_request_is_its_first_wait_b_a_m_t_e_the_oldest_inside_it() {
        let m_old = wait("m1", |w| w.ts = 1);
        let m_new = wait("m2", |w| w.ts = 5);
        let t = wait("t1", |w| (w.author, w.ts) = (String::new(), 0));
        let b = wait("b9", |w| w.ts = 9);
        assert_eq!(request_of([&t, &m_new, &m_old]).unwrap().wait.r#ref, "m1");
        assert_eq!(request_of([&t, &m_new, &b, &m_old]).unwrap().wait.r#ref, "b9");
        assert_eq!(request_of([&t]).unwrap().wait.r#ref, "t1");
        // the order across rows: b/a 0, t 1, e 2, m 3; inside a rank the oldest first
        let mut list = [req("m1", |w| w.ts = 1).unwrap(), req("e1", |w| {
            ready(w);
            w.ts = 9
        }).unwrap(), req("t1", |w| {
            task(w);
            w.ts = 7
        }).unwrap(), req("b1", |w| w.ts = 8).unwrap(), req("a1", |w| w.ts = 2).unwrap()];
        list.sort_by(request_order);
        assert_eq!(list.iter().map(|r| r.wait.r#ref.as_str()).collect::<Vec<_>>(), ["a1", "b1", "t1", "e1", "m1"]);
    }

    #[test]
    fn the_summary_names_the_threads_as_links() {
        let items = [
            item("aaaaaa/t1", "m1", Some("Pagamentos com Pix"), none),
            item("aaaaaa/t2", "t1", Some("Deploy da API"), task),
            item("aaaaaa/t3", "e1", Some("Fotos do catálogo"), ready),
        ];
        assert_eq!(text(&summary(&items[..1], false)), "Bruno te chamou em Pagamentos com Pix.");
        assert_eq!(text(&summary(&items[..2], false)), "Bruno te chamou em Pagamentos com Pix e Deploy da API espera seu ok.");
        let three = summary(&items, false);
        assert_eq!(text(&three), "Bruno te chamou em Pagamentos com Pix e Deploy da API espera seu ok. Fotos do catálogo dá pra fechar.");
        // each thread's name is a part with its row's key: hovering it lights the row
        let links: Vec<(String, String)> = three.iter().flatten().filter_map(|p| p.key.clone().map(|k| (k, p.text.clone()))).collect();
        assert_eq!(
            links,
            [("aaaaaa/t1", "Pagamentos com Pix"), ("aaaaaa/t2", "Deploy da API"), ("aaaaaa/t3", "Fotos do catálogo")].map(|(a, b)| (a.to_string(), b.to_string()))
        );
        assert!(three.iter().all(|s| sentence_length(s) <= SENTENCE_MAX));
        assert_eq!(text(&summary(&items, true)), "Bruno called you in Pagamentos com Pix and Deploy da API waits for your ok. Fotos do catálogo is ready to close.");
    }

    #[test]
    fn two_of_the_same_kind_say_it_once() {
        let items = [
            item("k1", "t1", Some("Pagamentos com Pix"), task),
            item("k2", "t2", Some("Deploy da API nova"), task),
            item("k3", "e1", Some("Fotos do catálogo"), ready),
        ];
        assert_eq!(text(&summary(&items, false)), "Pagamentos com Pix e Deploy da API nova esperam seu ok. Fotos do catálogo dá pra fechar.");
        assert_eq!(text(&summary(&items, true)), "Pagamentos com Pix and Deploy da API nova wait for your ok. Fotos do catálogo is ready to close.");
    }

    #[test]
    fn too_long_fewer_requests_then_the_first_without_its_place_then_nothing() {
        let long = "Uma thread com um título muito, muito comprido que não cabe em lugar nenhum desta tela";
        let items = [item("k1", "m1", Some(long), none), item("k2", "t1", Some("Deploy"), task)];
        // two do not fit in 90, nor the first with its place: the first without it
        assert_eq!(text(&summary(&items, false)), "Bruno te chamou.");
        // a conversation has no place: the short fragment
        assert_eq!(text(&summary(&[item("dm/main", "b1", None, none)], false)), "Seu agent espera você.");
        assert_eq!(summary(&[], false), Vec::<Sentence>::new());
    }

    #[test]
    fn the_context_from_the_lists_requests() {
        let rows = [req("t1", |w| {
            task(w);
            w.ts = 50
        }).unwrap(), req("m1", |w| w.ts = 0).unwrap(), req("b1", |w| w.ts = 10).unwrap()];
        let refs: Vec<&Request> = rows.iter().collect();
        let c = context(&refs, 14.0 * 3_600_000.0, 9, 3);
        assert_eq!((c.n, c.quick, c.urgent, c.wait_name.as_deref()), (3, true, 1, Some("Bruno")));
        assert!((c.wait_hours - 14.0).abs() < 1e-9);
        assert_eq!(title(&c, false, 0).text, "Bruno precisa de você.");
    }

    #[test]
    fn the_sky_and_the_date_line() {
        assert_eq!(sky(9), Sky::Sun);
        assert_eq!(sky(15), Sky::Sunset);
        assert_eq!(sky(20), Sky::Moon);
        assert_eq!(sky(3), Sky::Moon);
        let d = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        assert_eq!(date_line(d, false), "Sexta, 11 de dezembro");
        assert_eq!(date_line(d, true), "Friday, December 11");
    }

    /// Every phrase the bank and the summary use has its English row (they go through `trf_in`, which the i18n
    /// literal scan does not see).
    #[test]
    fn every_phrase_has_english() {
        let src = include_str!("briefing.rs");
        let body = &src[..src.find("#[cfg(test)]").unwrap()];
        let (mut missing, mut checked) = (vec![], 0);
        for pat in ["t(\"", "u(\"", "f(\"", "trf_in(en, \""] {
            for (i, _) in body.match_indices(pat) {
                if body[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let rest = &body[i + pat.len()..];
                let lit = &rest[..rest.find('"').unwrap()];
                checked += 1;
                if !crate::i18n::has(lit) {
                    missing.push(lit.to_string());
                }
            }
        }
        assert!(checked > 50, "the scan found the phrases ({checked})");
        assert!(missing.is_empty(), "no English row for {missing:?}");
        for w in WEEKDAYS {
            assert!(crate::i18n::has(w));
        }
    }
}
