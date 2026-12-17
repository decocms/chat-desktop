//! A person's or an agent's card, as the web's (decocms/chat web/features/profile/CardPopover.svelte, #966 "Cards on
//! click"): a click on a mention chip, or on a message's avatar or author name (main.rs), opens it under what was
//! clicked; a second click, Esc or a press outside it closes it; a hover opens nothing (the chip only underlines).
//! An agent's card says what the room knows of it (`agent_live`, web agentLive.ts: on/off, working, its task, its
//! plan's usage with the account's email · plan, its context, machine, last seen) and its person's face at the foot
//! opens their card over it. A person's is the
//! holographic trading card (ProfileCard.svelte: their face, name, title, @handle, a badge per axis, "Ver perfil →"),
//! with "Mandar mensagem" under it; an agent's is its own card in the same shell (AgentCard.svelte: its mark, @full
//! name, kind and its person). The person's numbers come from `GET /auth/profile/<email>` as the person (cached a
//! minute, as the web's fetchProfile). Also here: what a mention link (`[@label](…/u/<uid>)`, `(…/a/<id>)`,
//! shared/inline/mention.ts) points at, and the titles a profile earns (shared/titles.ts).

use crate::ds::button::{Button, Size};
use crate::ds::float::{self, Align, Anchor, Side, Surface};
use crate::ds::{self, radius, weight};
use crate::i18n::{english, tr, trf};
use crate::theme;
use egui::epaint::tessellator::path::rounded_rectangle;
use egui::epaint::{CornerRadiusF32, Mesh, Vertex, WHITE_UV};
use egui::{Align2, Color32, Context, FontId, Id, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use reqwest::Url;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// A channel bot's synthetic owner, `bot-<16 hex>@channel.invalid` (web shared/channelBot.ts channelBotId).
pub fn channel_bot(email: &str) -> bool {
    email.strip_prefix("bot-").and_then(|r| r.strip_suffix("@channel.invalid")).is_some_and(|id| id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// A bot's synthetic owner (web chat/model.ts isBotOwner): a channel bot's or a webhook's (`hook-<id>@webhook.invalid`).
/// It is no person, and never shown to anyone.
pub fn bot_owner(email: &str) -> bool {
    channel_bot(email) || email.ends_with("@webhook.invalid")
}

/// An agent with its person, as its rows sign ("claude-3 de Ana", "Ana's claude-3"); a bot by its own name alone
/// ("dex"), its owner being internal (web chat/model.ts agentOfPerson; Gimenes, deco.chat thread 0865958b).
pub fn agent_of_person(via: &str, email: &str, person: &str) -> String {
    if bot_owner(email) { via.to_string() } else { trf("{via} de {who}", &[("via", via), ("who", person)]) }
}

/// The label of a mention link to a channel bot written with its internal full form, `bot-<16 hex>-<name>` (the server
/// labeled bots so before decocms/chat#1220): its own @name. None for any other label.
pub fn bot_label(tag: &str) -> Option<&str> {
    let rest = tag.strip_prefix("bot-")?;
    let (id, name) = (rest.get(..16)?, rest.get(16..)?.strip_prefix('-')?);
    (id.bytes().all(|b| b.is_ascii_hexdigit()) && !name.is_empty()).then_some(name)
}

/// Where a channel bot's picture is (web shared/avatar.ts channelBotAvatarUrl): `/api/books/<room>/bot-avatar/<id>`.
pub fn bot_picture(room: &str, owner: &str) -> Option<String> {
    let id = owner.strip_prefix("bot-")?.strip_suffix("@channel.invalid")?;
    (channel_bot(owner) && !room.is_empty()).then(|| format!("/api/books/{room}/bot-avatar/{id}"))
}

/// A channel bot's face (web HookAvatar.svelte), the one its messages show: its picture under the open room, else the
/// default tile (the zap on the primary colour). Its @ list row and its card draw it (Gimenes, thread 0865958b).
pub fn paint_bot_face(ui: &Ui, rect: Rect, owner: &str, radius: f32) {
    let c = ds::colors(ui.ctx());
    let pic = bot_picture(&crate::md::open_room(), owner).is_some_and(|path| crate::avatar::paint_picture(ui.ctx(), ui.painter(), rect, &path, radius));
    if !pic {
        ui.painter().rect_filled(rect, radius, c.primary);
        let s = rect.width() / 2.0;
        crate::icons::paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(s)), crate::icons::Icon::Zap, s, c.primary_foreground);
    }
}

/// Who a mention chip names: the card it opens.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Who {
    /// A member, by email.
    Person(String),
    /// An agent: its person's email and its @name in the room (claude, claude-2).
    Agent { owner: String, name: String },
}

impl Who {
    /// Whose DM a click on the chip opens (an agent's: its person's).
    pub fn email(&self) -> &str {
        match self {
            Who::Person(email) => email,
            Who::Agent { owner, .. } => owner,
        }
    }
}

/// What a link to this app names (shared/inline/urls.ts entityOf): `/u/<uid>` a person (a uid only: `/u/<handle>` is
/// a profile page, never an entity), `/a/<id>` an agent.
#[derive(Debug, PartialEq, Eq)]
pub enum Entity {
    Person(String),
    Agent(String),
}

/// The app's own origin (shared/inline/urls.ts APP_ORIGINS): a link there, or on the server this app talks to, is ours.
pub(crate) const APP_ORIGIN: &str = "https://chat.decocms.com";

/// The server this app talks to (jobs::origin reads a file: once per run).
pub fn origin() -> &'static str {
    static ORIGIN: LazyLock<String> = LazyLock::new(crate::jobs::origin);
    &ORIGIN
}

/// `href` as a full URL: a path (`/a/<id>`, as an agent's Markdown may write it) is on `origin`, else the app's (the
/// web's `new URL(href, origin)`).
pub fn absolute(href: &str, origin: &str) -> Option<Url> {
    if href.starts_with('/') && !href.starts_with("//") {
        let base = Url::parse(origin).or_else(|_| Url::parse(APP_ORIGIN)).ok()?;
        return base.join(href).ok();
    }
    Url::parse(href).ok()
}

/// The person or agent `href` names (entityOf): http(s), on `origin` or the app's, no query or hash.
pub fn entity_of(href: &str, origin: &str) -> Option<Entity> {
    let url = absolute(href, origin)?;
    if !matches!(url.scheme(), "http" | "https") || url.query().is_some() || url.fragment().is_some_and(|f| !f.is_empty()) {
        return None;
    }
    let ours = |o: &str| Url::parse(o).ok().is_some_and(|o| o.origin() == url.origin());
    if !ours(APP_ORIGIN) && !ours(origin) {
        return None;
    }
    let path = url.path().trim_end_matches('/');
    if let Some(id) = path.strip_prefix("/a/") {
        // AGENT_ID_RE
        let ok = (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        return ok.then(|| Entity::Agent(id.to_string()));
    }
    let uid = path.strip_prefix("/u/")?;
    // UID_RE: 26 lowercase hex, longer than any handle
    (uid.len() == 26 && uid.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))).then(|| Entity::Person(uid.to_string()))
}

// ---- titles (shared/titles.ts) ----

/// A profile's axes, in the order that breaks ties (AXES).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Tokens,
    Deploys,
    Messages,
    Limits,
}

pub const AXES: [Axis; 4] = [Axis::Tokens, Axis::Deploys, Axis::Messages, Axis::Limits];

impl Axis {
    /// THRESHOLDS: the minimum value of each tier, tier 0 included.
    fn thresholds(self) -> [f64; 8] {
        match self {
            Axis::Tokens => [0.0, 1e6, 1e7, 5e7, 2e8, 1e9, 5e9, 2e10],
            Axis::Messages => [0.0, 25.0, 100.0, 500.0, 2_000.0, 8_000.0, 25_000.0, 100_000.0],
            Axis::Deploys => [0.0, 1.0, 5.0, 20.0, 75.0, 250.0, 750.0, 2_500.0],
            Axis::Limits => [0.0, 1.0, 3.0, 10.0, 25.0, 60.0, 150.0, 400.0],
        }
    }

    /// The badge's mark (ProfileCard MARK).
    fn mark(self) -> &'static str {
        match self {
            Axis::Tokens => "✻",
            Axis::Deploys => "🚀",
            Axis::Messages => "💬",
            Axis::Limits => "⚡",
        }
    }

    /// The badge's label (profile/copy.ts).
    fn label(self) -> &'static str {
        match self {
            Axis::Tokens => tr("Tokens gastos"),
            Axis::Deploys => tr("Deploys"),
            Axis::Messages => tr("Mensagens"),
            Axis::Limits => tr("Limites batidos"),
        }
    }

    /// NOUNS.
    fn noun(self, en: bool) -> &'static str {
        match (self, en) {
            (Axis::Tokens, true) => "Tokensmith",
            (Axis::Deploys, true) => "Shipwright",
            (Axis::Messages, true) => "Orator",
            (Axis::Limits, true) => "Limit Breaker",
            (Axis::Tokens, false) => "Forjador de tokens",
            (Axis::Deploys, false) => "Lançador",
            (Axis::Messages, false) => "Orador",
            (Axis::Limits, false) => "Quebra-limites",
        }
    }
}

const TIERS_EN: [&str; 8] = ["Neophyte", "Apprentice", "Journeyman", "Expert", "Adept", "Master", "Grandmaster", "Legendary"];
const TIERS_PT: [&str; 8] = ["Neófito", "Aprendiz", "Oficial", "Perito", "Adepto", "Mestre", "Grão-mestre", "Lendário"];

/// One axis ranked (AxisRank).
#[derive(Clone, Debug, PartialEq)]
pub struct Rank {
    pub axis: Axis,
    pub value: f64,
    pub tier: usize,
    pub tier_name: &'static str,
    /// 0..1 of the way from this tier's threshold to the next (1 at the top).
    pub progress: f64,
}

pub fn rank(axis: Axis, value: f64, en: bool) -> Rank {
    let t = axis.thresholds();
    let v = if value.is_finite() { value.max(0.0) } else { 0.0 };
    let mut tier = 0;
    while tier + 1 < t.len() && v >= t[tier + 1] {
        tier += 1;
    }
    let progress = if tier + 1 < t.len() { (v - t[tier]) / (t[tier + 1] - t[tier]) } else { 1.0 };
    Rank { axis, value: v, tier, tier_name: if en { TIERS_EN[tier] } else { TIERS_PT[tier] }, progress }
}

/// Every axis ranked and the headline title from the strongest (titleFor): "Grandmaster Tokensmith", "Orador Mestre".
pub fn title_for(stats: &Stats, en: bool) -> (String, Vec<Rank>) {
    let ranks: Vec<Rank> = AXES.iter().map(|&a| rank(a, stats.get(a), en)).collect();
    let best = ranks.iter().fold(&ranks[0], |b, r| if r.tier > b.tier { r } else { b });
    let noun = best.axis.noun(en);
    let title = if en { format!("{} {noun}", best.tier_name) } else { format!("{noun} {}", best.tier_name) };
    (title, ranks)
}

/// 1234567 → "1.2M" (compact).
pub fn compact(n: f64) -> String {
    for (d, u) in [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "k")] {
        if n >= d {
            let v = n / d;
            let s = if v >= 100.0 { format!("{v:.0}") } else { format!("{v:.1}") };
            return format!("{}{u}", s.strip_suffix(".0").unwrap_or(&s));
        }
    }
    format!("{}", n.round())
}

// ---- the profile (GET /auth/profile/:who) ----

/// ProfileStats.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub tokens: f64,
    pub messages: f64,
    pub deploys: f64,
    pub limits: f64,
}

impl Stats {
    fn get(&self, a: Axis) -> f64 {
        match a {
            Axis::Tokens => self.tokens,
            Axis::Deploys => self.deploys,
            Axis::Messages => self.messages,
            Axis::Limits => self.limits,
        }
    }
}

/// What the card shows of a ProfileResult.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub handle: String,
    pub name: String,
    pub totals: Stats,
}

pub fn parse_profile(v: &Value) -> Option<Profile> {
    let t = &v["totals"];
    let n = |k: &str| t[k].as_f64();
    Some(Profile {
        handle: v["handle"].as_str()?.to_string(),
        name: v["name"].as_str()?.to_string(),
        totals: Stats { tokens: n("tokens")?, messages: n("messages")?, deploys: n("deploys")?, limits: n("limits")? },
    })
}

enum Slot {
    Fetching,
    /// The answer (None: not found, not yours to see, or no person session) and when it came.
    Ready(Option<Profile>, Instant),
}

static PROFILES: LazyLock<Mutex<HashMap<String, Slot>>> = LazyLock::new(Default::default);

/// The person's profile: Some(answer) once it is here, None while it is on its way (asked once a minute at most).
fn profile(ctx: &Context, email: &str) -> Option<Option<Profile>> {
    let mut g = PROFILES.lock().unwrap_or_else(|e| e.into_inner());
    match g.get(email) {
        Some(Slot::Ready(p, at)) if at.elapsed() < Duration::from_secs(60) => return Some(p.clone()),
        Some(Slot::Fetching) => return None,
        _ => {}
    }
    let stale = match g.insert(email.to_string(), Slot::Fetching) {
        Some(Slot::Ready(p, _)) => Some(p),
        _ => None,
    };
    let (who, ctx) = (email.to_string(), ctx.clone());
    std::thread::spawn(move || {
        let path = format!("/auth/profile/{}", crate::person::url_encode(&who));
        let got = crate::person::saved(&crate::jobs::origin(), |p| p.get(&path)).ok().as_ref().and_then(parse_profile);
        PROFILES.lock().unwrap_or_else(|e| e.into_inner()).insert(who, Slot::Ready(got, Instant::now()));
        ctx.request_repaint();
    });
    // a refetch keeps showing the old answer meanwhile
    stale
}

/// What a bot's card says about it (web profile/botInfo.ts): its creator's display name (never an email) and when.
#[derive(Clone, Debug, PartialEq)]
pub struct BotInfo {
    pub by: Option<String>,
    pub at: i64,
}

/// The room's bots list (`GET /api/books/<room>/bots`, decocms/chat#1223 `created_by_name`) as bot id → BotInfo.
pub fn parse_bots(v: &Value) -> HashMap<String, BotInfo> {
    v["bots"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| {
            let by = b["created_by_name"].as_str().map(str::trim).filter(|n| !n.is_empty()).map(String::from);
            Some((b["id"].as_str()?.to_string(), BotInfo { by, at: b["created_at"].as_f64()? as i64 }))
        })
        .collect()
}

enum BotsSlot {
    Fetching,
    Ready(HashMap<String, BotInfo>, Instant),
}

static BOTS: LazyLock<Mutex<HashMap<String, BotsSlot>>> = LazyLock::new(Default::default);

/// A channel bot's BotInfo in `room` once the room's bots list is here (asked once a minute at most, as `profile`).
fn bot_info(ctx: &Context, room: &str, owner: &str) -> Option<BotInfo> {
    let id = owner.strip_prefix("bot-")?.strip_suffix("@channel.invalid")?.to_string();
    if room.is_empty() {
        return None;
    }
    let mut g = BOTS.lock().unwrap_or_else(|e| e.into_inner());
    match g.get(room) {
        Some(BotsSlot::Ready(m, at)) if at.elapsed() < Duration::from_secs(60) => return m.get(&id).cloned(),
        Some(BotsSlot::Fetching) => return None,
        _ => {}
    }
    let stale = match g.insert(room.to_string(), BotsSlot::Fetching) {
        Some(BotsSlot::Ready(m, _)) => m.get(&id).cloned(),
        _ => None,
    };
    let (room, ctx) = (room.to_string(), ctx.clone());
    std::thread::spawn(move || {
        let path = format!("/api/books/{}/bots", crate::person::url_encode(&room));
        let got = crate::person::saved(&crate::jobs::origin(), |p| p.get(&path)).ok().map(|v| parse_bots(&v)).unwrap_or_default();
        BOTS.lock().unwrap_or_else(|e| e.into_inner()).insert(room, BotsSlot::Ready(got, Instant::now()));
        ctx.request_repaint();
    });
    stale
}

/// "14 de dez. de 2026" / "Dec 14, 2026" (the web's Intl dateStyle medium), in local time.
pub fn created_on(ms: i64, en: bool) -> String {
    use chrono::{Datelike, TimeZone};
    let Some(d) = chrono::Local.timestamp_millis_opt(ms).single() else { return String::new() };
    const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const PT: [&str; 12] = ["jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.", "dez."];
    let m = d.month0() as usize;
    if en { format!("{} {}, {}", EN[m], d.day(), d.year()) } else { format!("{} de {} de {}", d.day(), PT[m], d.year()) }
}

// ---- when the card is open (CardPopover.svelte, #966) ----

/// Which chip's card is open (one at a time), after this frame: a click on a chip toggles its card (another chip's
/// closes); Esc or a press outside the card and its chip closes it (`dismissed`), as does an action in the card.
pub fn next_open(open: Option<Id>, key: Id, clicked: bool, dismissed: bool) -> Option<Id> {
    match (clicked, open == Some(key)) {
        (true, true) => None,
        (true, false) => Some(key),
        (false, true) if dismissed => None,
        (false, _) => open,
    }
}

fn open_id() -> Id {
    Id::new("mention_card")
}

/// The slot of the card an agent's card opens over itself (its person's face at the foot: web AgentCard
/// `ownerTrigger`, a CardPopover of its own).
fn owner_id() -> Id {
    Id::new("mention_card_owner")
}

/// One trigger this frame (a mention chip, md::label; a message's avatar or author name, main.rs): `anchor` its box,
/// `clicked` a click on it, `dm` whether a DM can be opened from here. Draws its card while open, under the trigger
/// (`side=bottom align=start sideOffset=6`); returns the href a click in the card asks for.
pub fn card_on_click(ui: &Ui, key: Id, anchor: Rect, clicked: bool, who: &Who, dm: bool) -> Option<String> {
    let out = card_in(ui.ctx(), open_id(), key, anchor, clicked, who, dm);
    if ui.ctx().data(|d| d.get_temp::<Option<Id>>(open_id())).flatten().is_none() {
        // no card up: the person's card an agent's card opened goes with it
        ui.ctx().data_mut(|d| d.insert_temp::<Option<Id>>(owner_id(), None));
    }
    out
}

/// `card_on_click` in one slot (one card open per slot).
fn card_in(ctx: &Context, slot: Id, key: Id, anchor: Rect, clicked: bool, who: &Who, dm: bool) -> Option<String> {
    let mut open: Option<Id> = ctx.data(|d| d.get_temp(slot)).flatten();
    open = next_open(open, key, clicked, false);
    let mut out = None;
    if open == Some(key) {
        let anchor = Anchor { rect: anchor, side: Side::Bottom, align: Align::Start, offset: 6.0 };
        // PopoverContent `w-72 border-0 bg-transparent p-0 shadow-none`: the card brings its own look
        let surface = Surface { fill: Color32::TRANSPARENT, border: None, radius: radius::XL3, pad: Vec2::ZERO, shadows: vec![], min_width: 0.0, width: Some(WIDTH) };
        let shown = float::show(ctx, Id::new((slot, who)), anchor, &surface, |ui| card(ui, who, dm));
        out = shown.inner;
        // a press on the trigger itself is its toggle, not "outside" (float::show leaves the anchor out)
        open = next_open(open, key, false, shown.dismissed || out.is_some());
    }
    ctx.data_mut(|d| d.insert_temp(slot, open));
    out
}

// ---- the card ----

/// `w-72`.
pub const WIDTH: f32 = 288.0;
/// `aspect-[5/7]`.
pub const HEIGHT: f32 = WIDTH * 7.0 / 5.0;

/// The holographic card's colors (decocms/chat web/styles/tailwind.css:212-221 `--vb-holo-*`): always dark, the same in
/// both themes. Not in the generated tokens (the chat's own, like elevation.rs's glass).
mod holo {
    use egui::Color32;
    pub const FROM: Color32 = Color32::from_rgb(0x1d, 0x1a, 0x2e);
    pub const TO: Color32 = Color32::from_rgb(0x0b, 0x0a, 0x10);
    pub const FOREGROUND: Color32 = Color32::WHITE;
    /// rgb(255 255 255 / .62)
    pub const MUTED: Color32 = Color32::from_rgba_premultiplied(158, 158, 158, 158);
    /// rgb(255 255 255 / .14)
    pub const LINE: Color32 = Color32::from_rgba_premultiplied(36, 36, 36, 36);
    pub const TIER: Color32 = Color32::from_rgb(0xd9, 0xc8, 0xff);
    /// rgb(80 40 160 / .55): `shadow-[0_30px_60px_-24px_var(--color-holo-shadow)]`
    pub const SHADOW: Color32 = Color32::from_rgba_premultiplied(44, 22, 88, 140);
}

/// The card for `who` (CardPopover's content); the href a click asks for.
fn card(ui: &mut Ui, who: &Who, dm: bool) -> Option<String> {
    if let Who::Agent { owner, name } = who
        && !bot_owner(owner)
    {
        // its own height: 5:7 at least, taller when what the room knows of it does not fit (the web's aspect-ratio
        // keeps the content's minimum height)
        return agent_card(ui, owner, name, dm);
    }
    let (rect, _) = ui.allocate_exact_size(vec2(WIDTH, HEIGHT), Sense::hover());
    let mut out = None;
    match who {
        Who::Person(email) => match profile(ui.ctx(), email) {
            // data-card-skeleton: `rounded-3xl bg-popover`
            None => {
                ui.painter().rect_filled(rect, radius::XL3, ds::colors(ui.ctx()).popover);
            }
            Some(Some(p)) => out = person_card(ui, rect, email, &p),
            // not found or not yours to see: the web shows no card, only the button
            Some(None) => {}
        },
        Who::Agent { owner, name } => bot_card(ui, rect, owner, name),
    }
    if let (Who::Person(email), true) = (who, dm) {
        ui.add_space(8.0);
        let b = Button::new(tr("Mandar mensagem")).size(Size::Sm).full_width().show(ui);
        CARD_DM.with(|f| f.set(Some(b.rect)));
        if b.clicked() {
            out = Some(format!("{}{email}", crate::md::DM_HREF));
        }
    }
    out
}

/// The shell (ProfileCard's outer div): `rounded-3xl` 160° gradient holo-from → holo-to, `ring-1 ring-holo-line`, its
/// purple drop shadow. The foil, lines, sparkles and glare that follow the pointer are not drawn.
fn shell(ui: &Ui, rect: Rect) {
    ui.painter().add(Shape::Vec(shell_shapes(rect)));
}

/// `shell`'s shapes, for a card that knows its height only after its content.
fn shell_shapes(rect: Rect) -> Vec<Shape> {
    vec![
        Shape::Rect(egui::epaint::RectShape::filled(rect.translate(vec2(0.0, 30.0)).shrink(24.0), radius::XL3, holo::SHADOW).with_blur_width(ds::elevation::blur_width(60.0))),
        gradient(rect, radius::XL3, 160.0, holo::FROM, holo::TO),
        Shape::Rect(egui::epaint::RectShape::stroke(rect, radius::XL3, Stroke::new(1.0, holo::LINE), StrokeKind::Outside)),
    ]
}

/// A rounded rect filled with CSS `linear-gradient(<deg>, from, to)`: a fan over its outline, each point coloured by
/// where it falls on the gradient line (a convex shape, so the fan covers it).
pub fn gradient(rect: Rect, r: f32, deg: f32, from: Color32, to: Color32) -> Shape {
    let mut pts = vec![];
    rounded_rectangle(&mut pts, rect, CornerRadiusF32::same(r));
    let mut mesh = Mesh::default();
    let color = |p: Pos2| from.lerp_to_gamma(to, gradient_t(rect, deg, p));
    mesh.vertices.push(Vertex { pos: rect.center(), uv: WHITE_UV, color: color(rect.center()) });
    for p in &pts {
        mesh.vertices.push(Vertex { pos: *p, uv: WHITE_UV, color: color(*p) });
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    Shape::mesh(mesh)
}

/// Where `p` is along CSS's gradient line for `deg` in `rect` (0 at the start corner, 1 at the end).
pub fn gradient_t(rect: Rect, deg: f32, p: Pos2) -> f32 {
    let a = deg.to_radians();
    // CSS: 0deg points up, angles turn clockwise; the line is as long as the box's projection on it
    let dir = vec2(a.sin(), -a.cos());
    let len = rect.width() * dir.x.abs() + rect.height() * dir.y.abs();
    (((p - rect.center()).dot(dir) / len) + 0.5).clamp(0.0, 1.0)
}

fn text(ui: &Ui, s: impl ToString, size: f32, w: u16, color: Color32) -> std::sync::Arc<egui::Galley> {
    ui.painter().layout_no_wrap(s.to_string(), ds::font(size, w), color)
}

/// `s` truncated with … to `max` px.
fn fit(ui: &Ui, s: &str, size: f32, w: u16, color: Color32, max: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(s.to_string(), ds::font(size, w), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max);
    ui.painter().layout_job(job)
}

/// ProfileCard: face, name, title, @handle, the four badges, "Ver perfil →".
fn person_card(ui: &mut Ui, rect: Rect, email: &str, p: &Profile) -> Option<String> {
    shell(ui, rect);
    let painter = ui.painter().clone();
    let inner = rect.shrink(16.0); // p-4
    let w = inner.width();
    // pt-2, Avatar 2xl (size-20) circle, ring-2 ring-holo-muted
    let face = Rect::from_center_size(pos2(inner.center().x, inner.top() + 8.0 + 40.0), Vec2::splat(80.0));
    crate::avatar::paint(ui.ctx(), &painter, face, email);
    painter.circle_stroke(face.center(), 41.0, Stroke::new(2.0, holo::MUTED));
    // gap-1; the name mt-2 text-[0.6875rem] muted; the title text-lg/6 semibold; @handle text-[0.625rem] muted
    let mut y = face.bottom() + 4.0 + 8.0;
    let center = |g: &std::sync::Arc<egui::Galley>, y: f32| pos2(inner.center().x - g.size().x / 2.0, y);
    let name = fit(ui, &p.name, 11.0, weight::REGULAR, holo::MUTED, w);
    painter.galley(center(&name, y), name.clone(), holo::MUTED);
    y += 16.5 + 4.0;
    let (title, ranks) = title_for(&p.totals, english());
    let t = fit(ui, &title, 18.0, weight::SEMIBOLD, holo::FOREGROUND, w);
    painter.galley(center(&t, y + (24.0 - t.size().y) / 2.0), t.clone(), holo::FOREGROUND);
    y += 24.0 + 4.0;
    let h = text(ui, format!("@{}", p.handle), 10.0, weight::REGULAR, holo::MUTED);
    painter.galley(center(&h, y), h.clone(), holo::MUTED);
    // "Ver perfil →": mt-3 text-xs font-medium holo-tier; hover: holo-foreground, underlined
    let link = text(ui, format!("{} →", tr("Ver perfil")), 12.0, weight::MEDIUM, holo::TIER);
    let link_rect = Rect::from_min_size(pos2(inner.center().x - link.size().x / 2.0, inner.bottom() - 16.0), vec2(link.size().x, 16.0));
    let resp = ui.interact(link_rect, Id::new(("mention_card_open", email)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let tone = if resp.hovered() { holo::FOREGROUND } else { holo::TIER };
    let pos = pos2(link_rect.left(), link_rect.center().y - link.size().y / 2.0);
    painter.galley_with_override_text_color(pos, link.clone(), tone);
    if resp.hovered() {
        painter.hline(link_rect.x_range(), pos.y + link.size().y - 1.0, Stroke::new(1.0, tone));
    }
    // the badges: grid-cols-2 gap-1.5, mt-auto above the link's mt-3
    let (bw, bh, gap) = ((w - 6.0) / 2.0, 54.0, 6.0);
    let top = link_rect.top() - 12.0 - 2.0 * bh - gap;
    for (i, r) in ranks.iter().enumerate() {
        let b = Rect::from_min_size(pos2(inner.left() + (i % 2) as f32 * (bw + gap), top + (i / 2) as f32 * (bh + gap)), vec2(bw, bh));
        badge(ui, b, r);
    }
    resp.clicked().then(|| format!("{}/u/{}", origin().trim_end_matches('/'), p.handle))
}

/// A badge (data-profile-badge): `rounded-lg bg-holo-line ring-1 ring-holo-line px-2 py-1.5`; "✻ Tokens gastos" and
/// the value, the tier in holo-tier, then a 2 px progress bar.
fn badge(ui: &Ui, b: Rect, r: &Rank) {
    let painter = ui.painter();
    painter.rect(b, radius::LG, holo::LINE, Stroke::new(1.0, holo::LINE), StrokeKind::Outside);
    let inner = Rect::from_min_max(b.min + vec2(8.0, 6.0), b.max - vec2(8.0, 6.0));
    let value = text(ui, compact(r.value), 14.0, weight::SEMIBOLD, holo::FOREGROUND);
    let label = fit(ui, &format!("{} {}", r.axis.mark(), r.axis.label()), 10.0, weight::REGULAR, holo::MUTED, (inner.width() - value.size().x - 4.0).max(10.0));
    // items-baseline on a 20 px row
    let base = inner.top() + 15.0;
    let ascent = |g: &egui::Galley| g.rows.first().and_then(|r| r.glyphs.first()).map_or(g.size().y * 0.8, |gl| gl.font_ascent);
    painter.galley(pos2(inner.left(), base - ascent(&label)), label.clone(), holo::MUTED);
    painter.galley(pos2(inner.right() - value.size().x, base - ascent(&value)), value.clone(), holo::FOREGROUND);
    let tier = fit(ui, r.tier_name, 11.0, weight::MEDIUM, holo::TIER, inner.width());
    painter.galley(pos2(inner.left(), inner.top() + 20.0), tier.clone(), holo::TIER);
    let bar = Rect::from_min_size(pos2(inner.left(), inner.bottom() - 2.0), vec2(inner.width(), 2.0));
    painter.rect_filled(bar, 1.0, holo::LINE);
    let fill = Rect::from_min_size(bar.min, vec2(bar.width() * r.progress.clamp(0.0, 1.0) as f32, 2.0));
    painter.rect_filled(fill, 1.0, ds::colors(ui.ctx()).brand_purple);
}

/// The kind an agent's card names (AgentCard kindLabel from agentProvider).
pub fn kind_label(via: &str) -> &'static str {
    match theme::agent(via) {
        theme::Agent::Codex => "Codex",
        theme::Agent::Gemini => "Gemini",
        theme::Agent::Cursor => "Cursor",
        theme::Agent::Copilot => "Copilot",
        theme::Agent::OpenCode => "Opencode",
        theme::Agent::Claude => "Claude",
    }
}

/// A bot's card (web AgentCard with `picture`): its own face, as its messages show it, its @name and the BOT tag. No
/// person at the foot: a bot's owner is internal.
fn bot_card(ui: &mut Ui, rect: Rect, owner: &str, name: &str) {
    shell(ui, rect);
    let painter = ui.painter().clone();
    let inner = rect.shrink(16.0);
    let tile = Rect::from_center_size(pos2(inner.center().x, inner.top() + 8.0 + 32.0), Vec2::splat(64.0));
    paint_bot_face(ui, tile, owner, 16.0);
    let t = fit(ui, &format!("@{}", crate::composer::fold(name)), 18.0, weight::SEMIBOLD, holo::FOREGROUND, inner.width());
    let y = tile.bottom() + 4.0 + 8.0;
    painter.galley(pos2(inner.center().x - t.size().x / 2.0, y + (24.0 - t.size().y) / 2.0), t.clone(), holo::FOREGROUND);
    // the BOT tag (web BotTag.svelte): semibold 10 px on the purple pill
    let c = ds::colors(ui.ctx());
    let g = text(ui, "BOT", 10.0, weight::SEMIBOLD, c.background);
    let pill = Rect::from_center_size(pos2(inner.center().x, y + 24.0 + 4.0 + 7.0), vec2(g.size().x + 12.0, 14.0));
    painter.rect_filled(pill, 7.0, c.brand_purple_text);
    painter.galley(pos2(pill.left() + 6.0, pill.center().y - g.size().y / 2.0), g, c.background);
    // who made it and when (web AgentCard data-bot-info): a row in the card's row style, then a muted line
    let Some(info) = bot_info(ui.ctx(), &crate::md::open_room(), owner) else { return };
    let mut y = pill.bottom() + 12.0;
    if let Some(by) = &info.by {
        let t = fit(ui, &trf("Criado por {who}", &[("who", by)]), 12.0, weight::REGULAR, holo::FOREGROUND, inner.width() - 16.0);
        let row = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), t.size().y + 12.0));
        painter.rect_filled(row, 8.0, holo::LINE);
        painter.galley(pos2(row.left() + 8.0, row.center().y - t.size().y / 2.0), t.clone(), holo::FOREGROUND);
        y = row.bottom() + 6.0;
    }
    let on = text(ui, trf("Criado em {date}", &[("date", &created_on(info.at, english()))]), 11.0, weight::REGULAR, holo::MUTED);
    painter.galley(pos2(inner.left() + 2.0, y), on, holo::MUTED);
}

// ---- what the room knows about an agent (web profile/agentLive.ts) ----

/// An agent's "doing" ack, as its card reads it: whose (email, @name), on which message, its note, when.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AckSeen {
    pub email: String,
    pub name: String,
    pub status: String,
    pub msg_id: i64,
    pub note: Option<String>,
    pub ts: i64,
}

/// The open room's side of every agent card in it (web AgentRoom, RoomScene provides it): its agents read
/// (`GET /api/books/<id>/agents`), you, the agents' acks and the thread of each acked message.
#[derive(Clone, Debug, Default)]
struct RoomAgents {
    data: Value,
    me: String,
    acks: Vec<AckSeen>,
    threads: HashMap<i64, String>,
}

thread_local! {
    static ROOM: std::cell::RefCell<RoomAgents> = std::cell::RefCell::new(RoomAgents::default());
}

/// Set by main.rs before it draws a room's messages: what the agent cards in it read (none outside a room).
pub fn set_room_agents(data: Option<&Value>, me: &str, acks: Vec<AckSeen>, threads: HashMap<i64, String>) {
    ROOM.with(|r| *r.borrow_mut() = RoomAgents { data: data.cloned().unwrap_or(Value::Null), me: me.to_lowercase(), acks, threads });
}

thread_local! {
    static OWNER_FOOT: std::cell::Cell<Option<Rect>> = const { std::cell::Cell::new(None) };
    static CARD_DM: std::cell::Cell<Option<Rect>> = const { std::cell::Cell::new(None) };
}

/// The person's face at the foot of the agent card drawn since the last call (a probe's target).
pub fn take_owner_foot() -> Option<Rect> {
    OWNER_FOOT.with(|f| f.take())
}

/// A person's card's "Mandar mensagem" drawn since the last call (a probe's target).
pub fn take_card_dm() -> Option<Rect> {
    CARD_DM.with(|f| f.take())
}

/// A "doing" ack older than this is not current work (web DOING_MS).
const DOING_MS: i64 = 20 * 60_000;

/// What the room already knows about one agent (web AgentLive): no request of its own; None when the room says
/// nothing of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentLive {
    /// Its kind (claude, codex…) or the model it reported: picks its mark.
    pub kind: Option<String>,
    /// The model its process reports; None = no process here.
    pub model: Option<String>,
    pub sandbox: bool,
    /// Its switch here; None = not said (another person's agent: on while it runs).
    pub on: Option<bool>,
    pub listening: bool,
    pub working: bool,
    /// (tokens, window).
    pub context: Option<(f64, f64)>,
    /// Its machine's name (only your own agents say it).
    pub machine: Option<String>,
    pub seen_at: Option<i64>,
    /// Its last "doing" ack, still fresh: (note, message, thread).
    pub task: Option<(Option<String>, i64, String)>,
    /// Its client's plan usage on its machine (your own agents only); Null when unknown.
    pub usage: Value,
}

fn same(a: &Value, b: &str) -> bool {
    a.as_str().is_some_and(|a| a.eq_ignore_ascii_case(b))
}

/// web agentLive: the agent `owner`/`name` in the room's agents read `data`, its acks and `now` (ms).
pub fn agent_live(data: &Value, acks: &[AckSeen], threads: &HashMap<i64, String>, me: &str, now: i64, owner: &str, name: &str) -> Option<AgentLive> {
    if !data.is_object() {
        return None;
    }
    let list = |k: &str| data[k].as_array().cloned().unwrap_or_default();
    let row = list("callable").into_iter().find(|r| same(&r["email"], owner) && r["name"] == name);
    let agents = list("agents");
    let process = agents
        .iter()
        .find(|a| row.as_ref().is_some_and(|r| r["process"].is_string() && a["id"] == r["process"]))
        .or_else(|| agents.iter().find(|a| same(&a["email"], owner) && a["name"] == name))
        .cloned();
    let mine = if owner.eq_ignore_ascii_case(me) {
        list("mine").into_iter().find(|a| row.as_ref().is_some_and(|r| r["id"].is_string() && a["id"] == r["id"]) || a["name"] == name)
    } else {
        None
    };
    if row.is_none() && process.is_none() && mine.is_none() {
        return None;
    }
    let pick = |k: &str| -> Value {
        [row.as_ref(), mine.as_ref(), process.as_ref()].into_iter().flatten().map(|v| &v[k]).find(|v| !v.is_null()).cloned().unwrap_or(Value::Null)
    };
    let s = |v: &Value| v.as_str().map(String::from);
    let machine_id = pick("machine");
    let ack = acks.iter().filter(|a| a.email.eq_ignore_ascii_case(owner) && a.name == name).max_by_key(|a| a.ts);
    let task = ack
        .filter(|a| a.status == "doing" && now - a.ts < DOING_MS)
        .map(|a| (a.note.clone().filter(|n| !n.is_empty()), a.msg_id, threads.get(&a.msg_id).cloned().unwrap_or_else(|| "main".into())));
    let field = |v: Option<&Value>, k: &str| v.map(|v| &v[k]).filter(|v| !v.is_null()).cloned();
    let listening = [row.as_ref(), mine.as_ref(), process.as_ref()].into_iter().flatten().find_map(|v| v["listening"].as_bool()).unwrap_or(false);
    let on = row.as_ref().and_then(|r| r["on"].as_bool()).or_else(|| mine.as_ref().and_then(|m| m["on"].as_bool())).or(process.as_ref().map(|_| true));
    let context = field(row.as_ref(), "context").or_else(|| field(process.as_ref(), "context")).and_then(|c| Some((c["tokens"].as_f64()?, c["window"].as_f64()?)));
    let machine = mine
        .as_ref()
        .and_then(|m| s(&m["machine_name"]))
        .or_else(|| list("machines").iter().find(|m| !machine_id.is_null() && m["id"] == machine_id).and_then(|m| s(&m["name"])));
    Some(AgentLive {
        kind: s(&pick("kind")).or_else(|| process.as_ref().and_then(|p| s(&p["who"]))),
        model: process.as_ref().and_then(|p| s(&p["who"])),
        sandbox: row.as_ref().is_some_and(|r| r["source"] == "sandbox"),
        on,
        listening,
        working: mine.as_ref().is_some_and(|m| m["working"] == true) || task.is_some(),
        context,
        machine,
        seen_at: process.as_ref().and_then(|p| p["seen_at"].as_i64()),
        task,
        usage: mine.as_ref().map_or(Value::Null, |m| m["usage"].clone()),
    })
}

/// web contextPercent: 0–100, rounded.
pub fn context_percent(tokens: f64, window: f64) -> u8 {
    if tokens.is_finite() && window.is_finite() && window > 0.0 { (tokens / window * 100.0).round().clamp(0.0, 100.0) as u8 } else { 0 }
}

// ---- its plan usage (web agents/model.ts usageMeters, agents/planPace.ts) ----

const HOUR: i64 = 3_600_000;
/// Usage older than this reads as stale: dimmed, no projection.
const USAGE_STALE: i64 = HOUR;

/// What a meter's projection concludes (web PlanPace).
#[derive(Clone, Debug, PartialEq)]
pub enum PaceState {
    /// About this many percent left at the reset.
    Left(i64),
    On,
    /// Out of plan at about this time (epoch ms).
    Out(i64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanPace {
    /// The share of the window that had passed when the usage was read (0–100).
    pub pace: f64,
    pub state: PaceState,
}

/// One window's length, how long it runs before a projection means something, the step its end is rounded to.
fn window_of(five: bool) -> (i64, i64, i64) {
    if five { (5 * HOUR, HOUR, HOUR / 6) } else { (7 * 24 * HOUR, 24 * HOUR, HOUR) }
}

/// web planPace: one window (`pct`, `resets_at` in seconds) read at `at` (ms).
pub fn plan_pace(five: bool, pct: f64, resets_at: i64, at: i64, now: i64) -> Option<PlanPace> {
    let (length, first, step) = window_of(five);
    let reset = resets_at * 1000;
    let passed = at - (reset - length);
    if resets_at == 0 || reset <= now || passed < first || passed >= length || (now - at).abs() > USAGE_STALE || pct >= 100.0 {
        return None;
    }
    let pace = passed as f64 / length as f64 * 100.0;
    let end = pct / pace * 100.0;
    if end > 105.0 {
        let out = (reset - length) as f64 + passed as f64 * 100.0 / pct;
        if out <= now as f64 {
            return None;
        }
        let near = (out / step as f64).round() as i64 * step;
        return Some(PlanPace { pace, state: PaceState::Out(if near > now { near } else { near + step }) });
    }
    if end >= 95.0 {
        return Some(PlanPace { pace, state: PaceState::On });
    }
    let by = if pace < 50.0 { 5.0 } else { 1.0 };
    Some(PlanPace { pace, state: PaceState::Left((((100.0 - end) / by).round() * by) as i64) })
}

/// One meter (web UsageMeter): 5 hours or the week, % used, its reset as text, its pace.
#[derive(Clone, Debug, PartialEq)]
pub struct Meter {
    pub five: bool,
    pub pct: f64,
    pub resets: String,
    pub pace: Option<PlanPace>,
}

/// "14:05" / "02:05 PM" (toLocaleTimeString 2-digit).
fn clock(t: &chrono::DateTime<chrono::Local>, en: bool) -> String {
    use chrono::Timelike;
    if en {
        let (h, ap) = match t.hour() {
            0 => (12, "AM"),
            h @ 1..=11 => (h, "AM"),
            12 => (12, "PM"),
            h => (h - 12, "PM"),
        };
        format!("{h:02}:{:02} {ap}", t.minute())
    } else {
        format!("{:02}:{:02}", t.hour(), t.minute())
    }
}

/// web usageMeters: 5 hours then the week, each only while its window has not reset; how old the reading is
/// ("5 min", "2 h", "3 d") and whether it is stale. None when no meter is left.
pub fn usage_meters(usage: &Value, now: i64, en: bool) -> Option<(Vec<Meter>, String, bool)> {
    use chrono::{Datelike, TimeZone};
    let at = usage["at"].as_i64()?;
    let win = |k: &str| usage.get(k).filter(|w| w.is_object()).map(|w| (w["pct"].as_f64().unwrap_or(0.0), w["resets_at"].as_f64().unwrap_or(0.0) as i64));
    let old = ["five_hour", "seven_day"].iter().filter_map(|k| win(k)).any(|(_, r)| r != 0 && r * 1000 <= at);
    let meters: Vec<Meter> = ["five_hour", "seven_day"]
        .iter()
        .filter_map(|k| {
            let five = *k == "five_hour";
            let (pct, r) = win(k)?;
            if r != 0 && r * 1000 < now {
                return None;
            }
            let resets = match chrono::Local.timestamp_millis_opt(r * 1000).single().filter(|_| r != 0) {
                None => String::new(),
                Some(t) if five => clock(&t, en),
                Some(t) => {
                    let d = t.weekday().num_days_from_monday() as usize;
                    let day = if en { ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][d] } else { ["seg", "ter", "qua", "qui", "sex", "sáb", "dom"][d] };
                    format!("{day} {}", clock(&t, en))
                }
            };
            let pct = pct.clamp(0.0, 100.0);
            let pace = if old { None } else { plan_pace(five, pct, r, at, now) };
            Some(Meter { five, pct, resets, pace })
        })
        .collect();
    if meters.is_empty() {
        return None;
    }
    let ms = (now - at).max(0);
    let min = (ms as f64 / 60_000.0).round() as i64;
    let age = if min < 60 {
        format!("{} min", min.max(1))
    } else if min < 48 * 60 {
        format!("{} h", (min as f64 / 60.0).round())
    } else {
        format!("{} d", (min as f64 / 1440.0).round())
    };
    Some((meters, age, ms > USAGE_STALE))
}

/// web outWhen: "às 15h", "à 1h30" / "at 3 PM"; the week's with its day ("quinta às 15h", "Thursday at 3 PM").
pub fn out_when(five: bool, out: i64, en: bool) -> String {
    use chrono::{TimeZone, Timelike};
    let Some(t) = chrono::Local.timestamp_millis_opt(out).single() else { return String::new() };
    let (h, m) = (t.hour(), t.minute());
    let time = if en {
        let (h12, ap) = match h {
            0 => (12, "AM"),
            1..=11 => (h, "AM"),
            12 => (12, "PM"),
            _ => (h - 12, "PM"),
        };
        if m > 0 { format!("at {h12}:{m:02} {ap}") } else { format!("at {h12} {ap}") }
    } else {
        format!("{} {h}h{}", if h < 2 { "à" } else { "às" }, if m > 0 { format!("{m:02}") } else { String::new() })
    };
    if five { time } else { format!("{} {time}", crate::smart_inbox::weekday(out, en)) }
}

/// A meter's projection in one sentence (web AgentCard paceText).
fn pace_text(five: bool, pace: &PlanPace) -> String {
    match pace.state {
        PaceState::Left(left) => trf("No ritmo atual, sobra cerca de {left}%", &[("left", &left.to_string())]),
        PaceState::Out(out) => trf("No ritmo atual, acaba {when}", &[("when", &out_when(five, out, english()))]),
        PaceState::On => tr("No ritmo").to_string(),
    }
}

/// The account a usage belongs to (web AgentCard `account`): its email and plan ("Max", from the account, else
/// Codex's plan_type), capitalized.
pub fn usage_account(usage: &Value) -> Option<(String, Option<String>)> {
    let a = usage.get("account").filter(|a| a.is_object())?;
    let email = a["email"].as_str()?.to_string();
    let plan = a["plan"].as_str().or(usage["plan"].as_str()).filter(|p| !p.is_empty()).map(|p| {
        let mut c = p.chars();
        c.next().map_or_else(String::new, |f| f.to_uppercase().collect::<String>() + c.as_str())
    });
    Some((email, plan))
}

/// AgentCard (web profile/AgentCard.svelte): its mark (turning while it works), `@<handle>-<name>`, its kind and
/// model, the account its usage belongs to (email · plan), then what the room knows (`agent_live`): on/off and
/// listening/working, what it is doing now (a click goes to that message), its plan's usage (5 h, week: reset,
/// percent, the pace mark and the projection), its context, its machine and when it was seen; at the foot its person's
/// face and "de @handle", whose own card a click opens over this one. The card is 5:7, taller when that does not fit.
/// The href a click asks for.
fn agent_card(ui: &mut Ui, owner: &str, name: &str, dm: bool) -> Option<String> {
    let rect = Rect::from_min_size(ui.cursor().min, vec2(WIDTH, HEIGHT));
    let back = ui.painter().add(Shape::Noop);
    let painter = ui.painter().clone();
    let inner = rect.shrink(16.0);
    let w = inner.width();
    let now = crate::live_ui::now_ms();
    let en = english();
    let live = ROOM.with(|r| {
        let r = r.borrow();
        agent_live(&r.data, &r.acks, &r.threads, &r.me, now, owner, name)
    });
    // the person's handle: their profile's, else the room's, else the email's local part (ownerHandle)
    let handle = match profile(ui.ctx(), owner) {
        Some(Some(p)) => p.handle,
        _ => crate::md::handle_of(owner).unwrap_or_else(|| crate::composer::fold(owner.split('@').next().unwrap_or(owner))),
    };
    let via = live.as_ref().and_then(|l| l.kind.clone()).unwrap_or_else(|| name.to_string());
    // AgentMark xl tinted: size-16 rounded-[1.125rem], its glyph text-3xl
    let tile = Rect::from_center_size(pos2(inner.center().x, inner.top() + 8.0 + 32.0), Vec2::splat(64.0));
    let (glyph, bg, fg) = theme::agent_glyph(&via, theme::of(ui.ctx()));
    painter.rect_filled(tile, 18.0, bg);
    painter.text(tile.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(30.0), fg);
    let full = crate::composer::fold(&format!("{handle}-{name}"));
    let t = fit(ui, &format!("@{full}"), 18.0, weight::SEMIBOLD, holo::FOREGROUND, w);
    let mut y = tile.bottom() + 4.0 + 8.0;
    painter.galley(pos2(inner.center().x - t.size().x / 2.0, y + (24.0 - t.size().y) / 2.0), t.clone(), holo::FOREGROUND);
    y += 24.0 + 4.0;
    // the kind (a sandbox's says so) and the model its process reports
    let kind = if live.as_ref().is_some_and(|l| l.sandbox) { tr("sandbox").to_string() } else { kind_label(&via).to_string() };
    let line = match live.as_ref().and_then(|l| l.model.as_deref()) {
        Some(m) => format!("{kind} · {}", crate::live_ui::pretty_model(m)),
        None => kind.clone(),
    };
    let center_line = |s: &str, y: f32| {
        let g = fit(ui, s, 11.0, weight::REGULAR, holo::MUTED, w);
        painter.galley(pos2(inner.center().x - g.size().x / 2.0, y), g, holo::MUTED);
    };
    center_line(&line, y);
    y += 16.5 + 4.0;
    // data-agent-usage-account: "email · Plan", whoever looks (the owner's decision)
    let usage = live.as_ref().map_or(Value::Null, |l| l.usage.clone());
    if let Some((email, plan)) = usage_account(&usage) {
        center_line(&plan.map_or_else(|| email.clone(), |p| format!("{email} · {p}")), y);
        y += 16.5 + 4.0;
    }
    y += 12.0 - 4.0; // the sections' mt-3
    let mut out = None;
    // a section: `rounded-lg bg-holo-line ring-1 ring-holo-line px-2 py-1.5`
    let section = |y: f32, h: f32| {
        let r = Rect::from_min_size(pos2(inner.left(), y), vec2(w, h));
        painter.rect(r, radius::LG, holo::LINE, Stroke::new(1.0, holo::LINE), StrokeKind::Outside);
        r
    };
    let bar = |r: Rect, pct: f64, tone: Color32| {
        painter.rect_filled(r, 1.0, holo::LINE);
        painter.rect_filled(Rect::from_min_size(r.min, vec2(r.width() * (pct / 100.0).clamp(0.0, 1.0) as f32, r.height())), 1.0, tone);
    };
    let c = ds::colors(ui.ctx());
    if let Some(l) = &live {
        // data-agent-state: the dot (brand while it listens) and "ligado · ouvindo"
        let r = section(y, 28.0);
        painter.circle_filled(pos2(r.left() + 8.0 + 4.0, r.center().y), 4.0, if l.listening { c.brand } else { c.muted_foreground });
        let state = format!(
            "{} · {}",
            if l.on == Some(false) { tr("desligado") } else { tr("ligado") },
            if l.working { tr("trabalhando") } else if l.listening { tr("ouvindo") } else { tr("parado") }
        );
        let g = fit(ui, &state, 12.0, weight::REGULAR, holo::FOREGROUND, w - 30.0);
        painter.galley(pos2(r.left() + 22.0, r.center().y - g.size().y / 2.0), g, holo::FOREGROUND);
        y = r.bottom() + 6.0;
        // data-agent-task: "Fazendo agora" and its note (two lines at most); a click goes to the message
        if let Some((note, msg, _thread)) = &l.task {
            let text = note.clone().unwrap_or_else(|| format!("#{msg}"));
            let mut job = egui::text::LayoutJob::simple(text, ds::font(12.0, weight::REGULAR), holo::FOREGROUND, w - 16.0);
            job.wrap.max_rows = 2;
            let g = ui.painter().layout_job(job);
            let r = section(y, 12.0 + 16.5 + g.size().y);
            let resp = ui.interact(r, Id::new(("agent_card_task", owner, name)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            painter.galley(pos2(r.left() + 8.0, r.top() + 6.0), fit(ui, tr("Fazendo agora"), 11.0, weight::REGULAR, holo::MUTED, w - 16.0), holo::MUTED);
            let at = pos2(r.left() + 8.0, r.top() + 6.0 + 16.5);
            if resp.hovered() {
                painter.hline(at.x..=at.x + g.size().x.min(w - 16.0), at.y + 15.0, Stroke::new(1.0, holo::FOREGROUND));
            }
            painter.galley(at, g, holo::FOREGROUND);
            if resp.clicked() {
                out = Some(format!("#m{msg}"));
            }
            y = r.bottom() + 6.0;
        }
        // data-agent-usage-section: "Uso", then each meter
        if let Some((meters, _age, stale)) = usage_meters(&usage, now, en) {
            let heights: Vec<f32> = meters.iter().map(|m| 16.5 + 4.0 + 2.0 + if m.pace.is_some() { 4.0 + 16.5 } else { 0.0 }).collect();
            let h = 12.0 + 16.5 + heights.iter().map(|h| h + 6.0).sum::<f32>();
            let r = section(y, h);
            let fade = |col: Color32| if stale { col.gamma_multiply(0.6) } else { col };
            let mut my = r.top() + 6.0;
            painter.galley(pos2(r.left() + 8.0, my), text(ui, tr("Uso"), 11.0, weight::SEMIBOLD, holo::FOREGROUND), holo::FOREGROUND);
            my += 16.5 + 6.0;
            let iw = w - 16.0;
            for (m, mh) in meters.iter().zip(&heights) {
                let label = if m.five { tr("5h") } else { tr("Semana") };
                let label = if m.resets.is_empty() { label.to_string() } else { format!("{label} · {}", trf("renova {when}", &[("when", &m.resets)])) };
                let pct = text(ui, format!("{}%", m.pct.round()), 11.0, weight::REGULAR, fade(holo::FOREGROUND));
                painter.galley(pos2(r.right() - 8.0 - pct.size().x, my), pct.clone(), fade(holo::FOREGROUND));
                painter.galley(pos2(r.left() + 8.0, my), fit(ui, &label, 11.0, weight::REGULAR, fade(holo::MUTED), iw - pct.size().x - 8.0), fade(holo::MUTED));
                let b = Rect::from_min_size(pos2(r.left() + 8.0, my + 16.5 + 4.0), vec2(iw, 2.0));
                bar(b, m.pct, fade(c.brand));
                if let Some(pace) = &m.pace {
                    // data-agent-usage-pace: a 2×6 mark where the window's time is
                    let x = b.left() + b.width() * (pace.pace / 100.0) as f32;
                    painter.rect_filled(Rect::from_min_size(pos2(x, b.top() - 2.0), vec2(2.0, 6.0)), 1.0, fade(holo::FOREGROUND));
                    let g = fit(ui, &pace_text(m.five, pace), 11.0, weight::REGULAR, fade(holo::FOREGROUND), iw);
                    painter.galley(pos2(b.left(), b.bottom() + 4.0), g, fade(holo::FOREGROUND));
                }
                my += mh + 6.0;
            }
            y = r.bottom() + 6.0;
        }
        // data-agent-context-section: "Contexto" and its percent, its bar
        if let Some((tokens, window)) = l.context {
            let pct = context_percent(tokens, window);
            let r = section(y, 12.0 + 16.5 + 4.0 + 2.0);
            painter.galley(pos2(r.left() + 8.0, r.top() + 6.0), text(ui, tr("Contexto"), 11.0, weight::SEMIBOLD, holo::FOREGROUND), holo::FOREGROUND);
            let g = text(ui, format!("{pct}%"), 11.0, weight::REGULAR, holo::MUTED);
            painter.galley(pos2(r.right() - 8.0 - g.size().x, r.top() + 6.0), g, holo::MUTED);
            bar(Rect::from_min_size(pos2(r.left() + 8.0, r.top() + 6.0 + 16.5 + 4.0), vec2(w - 16.0, 2.0)), pct as f64, c.brand_purple);
            y = r.bottom() + 6.0;
        }
        // data-agent-machine: "MacBook da Ana · visto há 5 min"
        let seen = l.seen_at.map(|t| trf("visto há {ago}", &[("ago", &crate::live_ui::ago(t))]));
        let parts: Vec<String> = [l.machine.clone(), seen].into_iter().flatten().collect();
        if !parts.is_empty() {
            painter.galley(pos2(inner.left(), y), fit(ui, &parts.join(" · "), 11.0, weight::REGULAR, holo::MUTED, w), holo::MUTED);
            y += 16.5 + 6.0;
        }
    }
    // the foot's pt-3 under what is above it (y is past the last gap-1.5), then the 20 px foot and p-4
    let height = (y - 6.0 + 12.0 + 20.0 + 16.0 - rect.top()).max(HEIGHT);
    let rect = Rect::from_min_size(rect.min, vec2(WIDTH, height));
    ui.painter().set(back, Shape::Vec(shell_shapes(rect)));
    ui.allocate_exact_size(rect.size(), Sense::hover());
    let inner = rect.shrink(16.0);
    // the foot: a 20 px face, gap-1.5, "de @handle" text-xs muted; a click opens the person's card over this one
    let by = text(ui, trf("de @{owner}", &[("owner", &handle)]), 12.0, weight::REGULAR, holo::MUTED);
    let total = 20.0 + 6.0 + by.size().x;
    let left = inner.center().x - total / 2.0;
    let cy = inner.bottom() - 10.0;
    let foot = Rect::from_min_size(pos2(left, cy - 10.0), vec2(total, 20.0));
    let ui_painter = ui.painter().clone();
    crate::avatar::paint(ui.ctx(), &ui_painter, Rect::from_center_size(pos2(left + 10.0, cy), Vec2::splat(20.0)), owner);
    ui_painter.galley(pos2(left + 26.0, cy - by.size().y / 2.0), by.clone(), holo::MUTED);
    let resp = ui.interact(foot, Id::new(("agent_card_owner", owner, name)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    OWNER_FOOT.with(|f| f.set(Some(foot)));
    let person = Who::Person(owner.to_string());
    card_in(ui.ctx(), owner_id(), resp.id, foot, resp.clicked(), &person, dm).or(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The room's agents read as the web's agentLive reads it: your claude-2 (a process, your `mine` with usage), and
    /// Bia's claude (callable, on, no process).
    fn room_read(now: i64) -> Value {
        json!({
            "callable": [
                {"id": "a1", "email": "ana@x.test", "source": "agent", "name": "claude-2", "kind": "claude", "on": true, "listening": true, "process": "p1", "machine": "m1", "context": {"tokens": 50000, "window": 200000}},
                {"id": "a2", "email": "bia@x.test", "source": "agent", "name": "claude", "kind": "claude", "on": true, "listening": false}
            ],
            "agents": [{"id": "p1", "email": "ana@x.test", "name": "claude-2", "who": "claude-opus-4-5", "listening": true, "seen_at": now - 120_000, "machine": "m1"}],
            "mine": [{"id": "a1", "name": "claude-2", "kind": "claude", "machine": "m1", "machine_name": "MacBook da Ana", "on": true, "listening": true, "working": false,
                      "usage": {"at": now, "five_hour": {"pct": 18, "resets_at": now / 1000 + 7200}, "account": {"email": "ana@x.test", "plan": "max"}}}],
            "machines": [{"id": "m1", "name": "MacBook (machines)"}]
        })
    }

    #[test]
    fn an_agents_card_reads_what_the_room_knows_as_the_web() {
        let now = 1_800_000_000_000i64;
        let data = room_read(now);
        let ack = |status: &str, ago: i64| AckSeen { email: "ana@x.test".into(), name: "claude-2".into(), status: status.into(), msg_id: 42, note: Some("Abrindo o PR".into()), ts: now - ago };
        let threads = HashMap::from([(42, "e1".to_string())]);
        let mine = agent_live(&data, &[ack("doing", 60_000)], &threads, "ana@x.test", now, "ana@x.test", "claude-2").expect("known");
        assert_eq!((mine.kind.as_deref(), mine.model.as_deref()), (Some("claude"), Some("claude-opus-4-5")));
        assert_eq!((mine.on, mine.listening, mine.working), (Some(true), true, true), "a fresh doing ack is work");
        assert_eq!(mine.context, Some((50000.0, 200000.0)));
        assert_eq!(mine.machine.as_deref(), Some("MacBook da Ana"), "your own machine's name from `mine`");
        assert_eq!(mine.seen_at, Some(now - 120_000));
        assert_eq!(mine.task, Some((Some("Abrindo o PR".into()), 42, "e1".into())));
        assert_eq!(usage_account(&mine.usage), Some(("ana@x.test".into(), Some("Max".into()))));
        // a doing ack older than 20 min is no current work
        let stale = agent_live(&data, &[ack("doing", 21 * 60_000)], &threads, "ana@x.test", now, "ana@x.test", "claude-2").unwrap();
        assert_eq!((stale.task, stale.working), (None, false));
        // someone else's agent: no `mine` (no usage, no machine), no process (no model, not seen)
        let bia = agent_live(&data, &[], &threads, "ana@x.test", now, "bia@x.test", "claude").unwrap();
        assert_eq!((bia.on, bia.listening, bia.model, bia.usage.is_null(), bia.machine), (Some(true), false, None, true, None));
        // an agent the room doesn't know, or no read at all
        assert_eq!(agent_live(&data, &[], &threads, "ana@x.test", now, "caio@x.test", "claude"), None);
        assert_eq!(agent_live(&Value::Null, &[], &threads, "ana@x.test", now, "ana@x.test", "claude-2"), None);
    }

    #[test]
    fn usage_meters_and_pace_are_the_webs() {
        let h = 3_600_000i64;
        let now = 1_800_000_000_000i64;
        // 5 h: 2 h 30 in (half), 20 % used → ends at 40 %: "sobra cerca de 60 %" (steps of 1 from half on)
        let reset = (now + 150 * 60_000) / 1000;
        let p = plan_pace(true, 20.0, reset, now, now).unwrap();
        assert!((p.pace - 50.0).abs() < 1e-9);
        assert_eq!(p.state, PaceState::Left(60));
        // on pace (95–105 %), out of plan (> 105 %), nothing in the first hour or for a stale reading
        assert_eq!(plan_pace(true, 49.0, reset, now, now).unwrap().state, PaceState::On);
        assert!(matches!(plan_pace(true, 80.0, reset, now, now).unwrap().state, PaceState::Out(t) if t > now && t % (h / 6) == 0));
        assert_eq!(plan_pace(true, 10.0, (now + 270 * 60_000) / 1000, now, now), None, "the window just started");
        assert_eq!(plan_pace(true, 20.0, reset, now - 2 * h, now), None, "read more than an hour ago");
        assert_eq!(plan_pace(true, 100.0, reset, now, now), None, "already used up");
        // the meters: a window already reset is left out; how old the reading is
        let usage = json!({"at": now - 5 * 60_000, "five_hour": {"pct": 18, "resets_at": now / 1000 + 7200}, "seven_day": {"pct": 41, "resets_at": now / 1000 - 60}});
        let (meters, age, stale) = usage_meters(&usage, now, false).unwrap();
        assert_eq!((meters.len(), meters[0].five, meters[0].pct, age.as_str(), stale), (1, true, 18.0, "5 min", false));
        assert_eq!(meters[0].resets.len(), 5, "HH:MM");
        assert_eq!(usage_meters(&json!({"at": now}), now, false), None);
        assert!(usage_meters(&json!({"at": now - 2 * h, "five_hour": {"pct": 1, "resets_at": now / 1000 + 60}}), now, false).unwrap().2, "older than an hour: stale");
    }

    #[test]
    fn out_when_and_the_account_line_are_the_webs() {
        use chrono::TimeZone;
        let t = chrono::Local.with_ymd_and_hms(2026, 12, 17, 15, 0, 0).unwrap().timestamp_millis(); // a Thursday
        assert_eq!(out_when(true, t, false), "às 15h");
        assert_eq!(out_when(false, t, false), "quinta às 15h");
        assert_eq!(out_when(true, t, true), "at 3 PM");
        assert_eq!(out_when(false, t + 30 * 60_000, true), "Thursday at 3:30 PM");
        let one = chrono::Local.with_ymd_and_hms(2026, 12, 17, 1, 5, 0).unwrap().timestamp_millis();
        assert_eq!(out_when(true, one, false), "à 1h05");
        // the plan from the account, else Codex's plan_type; no account, no line
        assert_eq!(usage_account(&json!({"account": {"email": "a@x"}, "plan": "plus"})), Some(("a@x".into(), Some("Plus".into()))));
        assert_eq!(usage_account(&json!({"account": {"email": "a@x"}})), Some(("a@x".into(), None)));
        assert_eq!(usage_account(&json!({"five_hour": {}})), None);
        assert_eq!(context_percent(50000.0, 200000.0), 25);
        assert_eq!(context_percent(1.0, 0.0), 0);
    }

    #[test]
    fn a_bots_owner_is_never_shown() {
        let bot = "bot-b139a2252ca7c314@channel.invalid";
        assert!(channel_bot(bot) && bot_owner(bot) && bot_owner("hook-0123456789abcdef@webhook.invalid"));
        assert!(!channel_bot("bot-x@channel.invalid") && !bot_owner("bot-dex@deco.cx") && !bot_owner("ana@x"));
        assert_eq!(agent_of_person("dex", bot, "bot-b139a2252ca7c314"), "dex");
        assert_eq!(agent_of_person("claude", "ana@x", "Ana"), trf("{via} de {who}", &[("via", "claude"), ("who", "Ana")]));
        assert_eq!(bot_label("bot-b139a2252ca7c314-dex"), Some("dex"));
        assert_eq!(bot_label("bot-b139a2252ca7c314-"), None);
        assert_eq!(bot_label("ana-claude"), None);
        // the composer and the chips name a channel bot by its own @name, a person's agent by its full form
        let handles = HashMap::new();
        assert_eq!(crate::composer::agent_tag("dex", bot, &handles), "dex");
        assert_eq!(crate::composer::agent_tag("claude", "ana@x", &handles), "ana-claude");
        // its card and its @ list row ask for the picture its messages show (web channelBotAvatarUrl)
        assert_eq!(bot_picture("r1", bot).as_deref(), Some("/api/books/r1/bot-avatar/b139a2252ca7c314"));
        assert_eq!(bot_picture("", bot), None);
        assert_eq!(bot_picture("r1", "ana@x"), None);
        assert_eq!(bot_picture("r1", "hook-0123456789abcdef@webhook.invalid"), None);
        // its card's "Criado por" / "Criado em" (decocms/chat#1223): a display name only, else nothing
        let bots = parse_bots(&json!({"bots": [
            {"id": "b139a2252ca7c314", "created_by": "ana@x", "created_by_name": "Ana", "created_at": 1_797_259_970_000.0},
            {"id": "0123456789abcdef", "created_by": "bia@x", "created_at": 1_797_259_970_000.0},
            {"id": "fedcba9876543210", "created_by": "c@x", "created_by_name": "  ", "created_at": 1_797_259_970_000.0}
        ]}));
        assert_eq!(bots["b139a2252ca7c314"], BotInfo { by: Some("Ana".into()), at: 1_797_259_970_000 });
        assert_eq!(bots["0123456789abcdef"].by, None, "an older server: no name, never the email");
        assert_eq!(bots["fedcba9876543210"].by, None);
        let noon = chrono::TimeZone::with_ymd_and_hms(&chrono::Local, 2026, 12, 14, 12, 0, 0).unwrap().timestamp_millis();
        assert_eq!(created_on(noon, true), "Dec 14, 2026");
        assert_eq!(created_on(noon, false), "14 de dez. de 2026");
    }

    #[test]
    fn links_name_people_and_agents() {
        let o = "http://127.0.0.1:8876";
        let uid = "910d12049636899e7f29cd0131";
        assert_eq!(entity_of(&format!("https://chat.decocms.com/u/{uid}"), o), Some(Entity::Person(uid.into())));
        assert_eq!(entity_of(&format!("{o}/u/{uid}/"), o), Some(Entity::Person(uid.into())));
        assert_eq!(entity_of("https://chat.decocms.com/a/a_12ab", o), Some(Entity::Agent("a_12ab".into())));
        // a handle is a profile page, not an entity; another site, a query or a hash are not ours
        assert_eq!(entity_of("https://chat.decocms.com/u/valls", o), None);
        assert_eq!(entity_of(&format!("https://evil.test/u/{uid}"), o), None);
        assert_eq!(entity_of(&format!("https://chat.decocms.com/u/{uid}?x=1"), o), None);
        assert_eq!(entity_of(&format!("https://chat.decocms.com/u/{uid}#m1"), o), None);
        assert_eq!(entity_of("https://chat.decocms.com/b/abcdef", o), None);
    }

    #[test]
    fn titles_as_the_web() {
        // shared/titles.ts: tier by threshold, progress to the next, the strongest axis names the title
        let r = rank(Axis::Tokens, 3e7, true);
        assert_eq!((r.tier, r.tier_name), (2, "Journeyman"));
        assert!((r.progress - 0.5).abs() < 1e-9);
        assert_eq!(rank(Axis::Limits, 1e6, false).progress, 1.0);
        let s = Stats { tokens: 2e9, messages: 600.0, deploys: 3.0, limits: 0.0 };
        assert_eq!(title_for(&s, true).0, "Master Tokensmith");
        assert_eq!(title_for(&s, false).0, "Forjador de tokens Mestre");
        // a tie goes to the earlier axis (tokens, deploys, messages, limits)
        assert_eq!(title_for(&Stats { tokens: 1e6, deploys: 1.0, ..Default::default() }, true).0, "Apprentice Tokensmith");
        assert_eq!(title_for(&Stats::default(), false).1.len(), 4);
        assert_eq!((compact(1_234_567.0), compact(150_000.0), compact(999.0), compact(2e9)), ("1.2M".into(), "150k".into(), "999".into(), "2B".into()));
    }

    #[test]
    fn profile_reads_the_route() {
        let v = json!({"handle": "dex", "name": "Dex", "avatar": null, "public": false, "self": false, "since": 1,
            "totals": {"tokens": 5, "messages": 6, "deploys": 7, "limits": 8}, "days": [], "limits": null, "hits": []});
        assert_eq!(parse_profile(&v), Some(Profile { handle: "dex".into(), name: "Dex".into(), totals: Stats { tokens: 5.0, messages: 6.0, deploys: 7.0, limits: 8.0 } }));
        assert_eq!(parse_profile(&json!({"error": "not found"})), None);
    }

    #[test]
    fn a_click_toggles_the_card_and_outside_or_esc_closes_it() {
        let (a, b) = (Id::new("a"), Id::new("b"));
        // nothing opens without a click (a hover only underlines)
        assert_eq!(next_open(None, a, false, false), None);
        // a click opens it; it stays open frame after frame
        let open = next_open(None, a, true, false);
        assert_eq!(open, Some(a));
        assert_eq!(next_open(open, a, false, false), Some(a));
        // another chip's frames leave it alone; a click on that chip moves the card there
        assert_eq!(next_open(open, b, false, false), Some(a));
        assert_eq!(next_open(open, b, true, false), Some(b));
        // a second click on the chip closes it, as do Esc / a press outside / an action in the card
        assert_eq!(next_open(open, a, true, false), None);
        assert_eq!(next_open(open, a, false, true), None);
        // another chip's dismissal doesn't close this one
        assert_eq!(next_open(open, b, false, true), Some(a));
    }

    #[test]
    fn gradient_runs_along_css_angles() {
        let r = Rect::from_min_size(Pos2::ZERO, vec2(100.0, 140.0));
        // 180deg: top to bottom; 90deg: left to right
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(near(gradient_t(r, 180.0, pos2(50.0, 0.0)), 0.0) && near(gradient_t(r, 180.0, pos2(50.0, 140.0)), 1.0));
        assert!(near(gradient_t(r, 90.0, pos2(0.0, 70.0)), 0.0) && near(gradient_t(r, 90.0, pos2(100.0, 70.0)), 1.0));
        // 160deg: the top-left corner starts it, the bottom-right ends it
        assert!(gradient_t(r, 160.0, r.left_top()) < 0.01 && gradient_t(r, 160.0, r.right_bottom()) > 0.99);
        let Shape::Mesh(m) = gradient(r, 24.0, 160.0, holo::FROM, holo::TO) else { panic!("a mesh") };
        assert!(m.vertices.len() > 8 && m.indices.len() == 3 * (m.vertices.len() - 1));
    }

    #[test]
    fn agent_kinds() {
        assert_eq!((kind_label("claude"), kind_label("codex-2"), kind_label("gemini"), kind_label("agy"), kind_label("o3")), ("Claude", "Codex", "Gemini", "Gemini", "Codex"));
        assert_eq!(Who::Agent { owner: "a@x".into(), name: "claude".into() }.email(), "a@x");
    }
}
