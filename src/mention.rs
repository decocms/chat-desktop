//! An @mention's card, as the web's (decocms/chat web/features/profile/CardPopover.svelte, #966 "Cards on click"): a
//! click on a mention chip opens it under the chip, a second click, Esc or a press outside it closes it; a hover opens
//! nothing (the chip only underlines). A person's is the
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
    /// The deco.chat's own author, chat (`ai`): its official profile (AgentCard `systemCard`).
    System,
}

impl Who {
    /// Whose DM a click on the chip opens (an agent's: its person's).
    pub fn email(&self) -> &str {
        match self {
            Who::Person(email) => email,
            Who::Agent { owner, .. } => owner,
            Who::System => "ai",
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
    pub fn thresholds(self) -> [f64; 8] {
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

/// One mention chip this frame (md::label): `anchor` its first row's box, `clicked` a click on it, `dm` whether a DM
/// can be opened from here. Draws its card while open, under the chip (`side=bottom align=start sideOffset=6`);
/// returns the href a click in the card asks for.
pub fn card_on_click(ui: &Ui, key: Id, anchor: Rect, clicked: bool, who: &Who, dm: bool) -> Option<String> {
    let ctx = ui.ctx();
    let mut open: Option<Id> = ctx.data(|d| d.get_temp(open_id())).flatten();
    open = next_open(open, key, clicked, false);
    let mut out = None;
    if open == Some(key) {
        let anchor = Anchor { rect: anchor, side: Side::Bottom, align: Align::Start, offset: 6.0 };
        // PopoverContent `w-72 border-0 bg-transparent p-0 shadow-none`: the card brings its own look
        let surface = Surface { fill: Color32::TRANSPARENT, border: None, radius: radius::XL3, pad: Vec2::ZERO, shadows: vec![], min_width: 0.0, width: Some(WIDTH) };
        let shown = float::show(ctx, Id::new(("mention_card", who)), anchor, &surface, |ui| card(ui, who, dm));
        out = shown.inner;
        // a press on the chip itself is its toggle, not "outside" (float::show leaves the anchor out)
        open = next_open(open, key, false, shown.dismissed || out.is_some());
    }
    ctx.data_mut(|d| d.insert_temp(open_id(), open));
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

/// Whether `who`'s card has "Gerenciar" (CardPopover `botId`): a channel bot's, not a webhook's nor a person's agent.
pub fn manages(who: &Who) -> bool {
    matches!(who, Who::Agent { owner, .. } if channel_bot(owner))
}

/// The card for `who` (CardPopover's content); the href a click asks for.
fn card(ui: &mut Ui, who: &Who, dm: bool) -> Option<String> {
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
        Who::Agent { owner, name } if bot_owner(owner) => bot_card(ui, rect, owner, name),
        Who::Agent { owner, name } => agent_card(ui, rect, owner, name),
        Who::System => system_card(ui, rect),
    }
    // a channel bot's card: "Gerenciar" where a person's has "Mandar mensagem" (CardPopover `botId`): any member may
    // manage a bot
    if manages(who) {
        ui.add_space(8.0);
        let b = Button::new(tr("Gerenciar")).size(Size::Sm).full_width().show(ui);
        ui.ctx().data_mut(|d| d.insert_temp(Id::new("bot_manage_rect"), b.rect));
        if b.clicked() {
            out = Some(crate::md::MANAGE_BOT_HREF.to_string());
        }
    }
    if let (Who::Person(email), true) = (who, dm) {
        ui.add_space(8.0);
        if Button::new(tr("Mandar mensagem")).size(Size::Sm).full_width().show(ui).clicked() {
            out = Some(format!("{}{email}", crate::md::DM_HREF));
        }
    }
    out
}

/// The shell (ProfileCard's outer div): `rounded-3xl` 160° gradient holo-from → holo-to, `ring-1 ring-holo-line`, its
/// purple drop shadow. The foil, lines, sparkles and glare that follow the pointer are not drawn.
fn shell(ui: &Ui, rect: Rect) {
    let painter = ui.painter();
    painter.add(Shape::Rect(
        egui::epaint::RectShape::filled(rect.translate(vec2(0.0, 30.0)).shrink(24.0), radius::XL3, holo::SHADOW).with_blur_width(ds::elevation::blur_width(60.0)),
    ));
    painter.add(gradient(rect, radius::XL3, 160.0, holo::FROM, holo::TO));
    painter.rect_stroke(rect, radius::XL3, Stroke::new(1.0, holo::LINE), StrokeKind::Outside);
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
    crate::profile::remember(&p.handle, email);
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
    painter.rect_filled(bar, radius::FULL, holo::LINE);
    let fill = Rect::from_min_size(bar.min, vec2(bar.width() * r.progress.clamp(0.0, 1.0) as f32, 2.0));
    painter.rect_filled(fill, radius::FULL, ds::colors(ui.ctx()).brand_purple);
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
    painter.rect_filled(pill, radius::FULL, c.brand_purple_text);
    painter.galley(pos2(pill.left() + 6.0, pill.center().y - g.size().y / 2.0), g, c.background);
    // who made it and when (web AgentCard data-bot-info): a row in the card's row style, then a muted line
    let Some(info) = bot_info(ui.ctx(), &crate::md::open_room(), owner) else { return };
    let mut y = pill.bottom() + 12.0;
    if let Some(by) = &info.by {
        let t = fit(ui, &trf("Criado por {who}", &[("who", by)]), 12.0, weight::REGULAR, holo::FOREGROUND, inner.width() - 16.0);
        let row = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), t.size().y + 12.0));
        painter.rect_filled(row, radius::MD, holo::LINE);
        painter.galley(pos2(row.left() + 8.0, row.center().y - t.size().y / 2.0), t.clone(), holo::FOREGROUND);
        y = row.bottom() + 6.0;
    }
    let on = text(ui, trf("Criado em {date}", &[("date", &created_on(info.at, english()))]), 11.0, weight::REGULAR, holo::MUTED);
    painter.galley(pos2(inner.left() + 2.0, y), on, holo::MUTED);
}

/// AgentCard's `systemCard` (data-chat-profile): chat's face (2xl, ring-2 holo-muted), "chat" xl semibold, "Perfil
/// oficial do deco.chat", and under a hairline what shows up from it.
fn system_card(ui: &mut Ui, rect: Rect) {
    shell(ui, rect);
    let painter = ui.painter().clone();
    let inner = rect.shrink(16.0);
    let w = inner.width() - 16.0;
    let name = text(ui, crate::api::CHAT_NAME, 20.0, weight::SEMIBOLD, holo::FOREGROUND);
    let role = fit(ui, tr("Perfil oficial do deco.chat"), 14.0, weight::REGULAR, holo::MUTED, w);
    let mut job = egui::text::LayoutJob::simple(tr("Atualizações da sala, pedidos de acesso e lembretes aparecem aqui.").to_string(), crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), holo::FOREGROUND, w);
    job.halign = egui::Align::Center; // text-center: each line centered on the card
    let about = ui.painter().layout_job(job);
    // the column, centered (`flex-1 justify-center gap-3`): face 64, gap 12, name 28 + role 20, mt-3 + pt-4 over the text
    let total = 64.0 + 12.0 + 28.0 + 20.0 + 12.0 + 12.0 + 16.0 + about.size().y;
    let mut y = inner.center().y - total / 2.0;
    let face = Rect::from_center_size(pos2(inner.center().x, y + 32.0), Vec2::splat(64.0));
    crate::avatar::paint(ui.ctx(), &painter, face, "ai");
    painter.rect_stroke(face, radius::SURFACE, Stroke::new(2.0, holo::MUTED), StrokeKind::Outside); // ring-2, on its rounded tile
    y = face.bottom() + 12.0;
    painter.galley(pos2(inner.center().x - name.size().x / 2.0, y + (28.0 - name.size().y) / 2.0), name, holo::FOREGROUND);
    y += 28.0;
    painter.galley(pos2(inner.center().x - role.size().x / 2.0, y + (20.0 - role.size().y) / 2.0), role, holo::MUTED);
    y += 20.0 + 12.0 + 12.0;
    painter.hline(inner.left() + 8.0..=inner.right() - 8.0, y, Stroke::new(1.0, holo::LINE));
    y += 16.0;
    painter.galley(pos2(inner.center().x, y), about, holo::FOREGROUND);
}

/// AgentCard: its mark, `@<handle>-<name>`, its kind, and "de @handle" with its person's face at the foot.
fn agent_card(ui: &mut Ui, rect: Rect, owner: &str, name: &str) {
    agent_card_with(ui, rect, owner, name, None, None, false);
}

/// AgentCard with what `/a/<id>` says (`full`, `kind`) and its `large` size (the page's: p-6, a size-20 mark, text-xl);
/// the foot's rect (its person's face and "de @handle", which the page links to their profile) and their handle.
pub fn agent_card_with(ui: &mut Ui, rect: Rect, owner: &str, name: &str, full: Option<&str>, kind: Option<&str>, large: bool) -> (Rect, String) {
    shell(ui, rect);
    let painter = ui.painter().clone();
    let inner = rect.shrink(if large { 24.0 } else { 16.0 });
    let side = if large { 80.0 } else { 64.0 };
    // the person's handle: their profile's, else the room's, else the email's local part (ownerHandle)
    let handle = match profile(ui.ctx(), owner) {
        Some(Some(p)) => p.handle,
        _ => crate::md::handle_of(owner).unwrap_or_else(|| crate::composer::fold(owner.split('@').next().unwrap_or(owner))),
    };
    // AgentMark xl tinted: size-16 rounded-[1.125rem], its glyph text-3xl
    let via = kind.unwrap_or(name);
    let tile = Rect::from_center_size(pos2(inner.center().x, inner.top() + 8.0 + side / 2.0), Vec2::splat(side));
    let (glyph, bg, fg) = theme::agent_glyph(via, theme::of(ui.ctx()));
    painter.rect_filled(tile, crate::ds::avatar::radius(crate::ds::avatar::Shape::Square, crate::ds::avatar::Size::Xl), bg);
    painter.text(tile.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(if large { 36.0 } else { 30.0 }), fg);
    // `full ?? agentFullName(name, handle)`
    let full = full.map_or_else(|| crate::composer::fold(&format!("{handle}-{name}")), str::to_string);
    let t = fit(ui, &format!("@{full}"), if large { 20.0 } else { 18.0 }, weight::SEMIBOLD, holo::FOREGROUND, inner.width());
    let y = tile.bottom() + 4.0 + 8.0;
    painter.galley(pos2(inner.center().x - t.size().x / 2.0, y + (24.0 - t.size().y) / 2.0), t.clone(), holo::FOREGROUND);
    let k = text(ui, kind_label(via), 11.0, weight::REGULAR, holo::MUTED);
    painter.galley(pos2(inner.center().x - k.size().x / 2.0, y + 24.0 + 4.0), k.clone(), holo::MUTED);
    // the foot: a 20 px face, gap-1.5, "de @handle" text-xs muted
    let by = text(ui, trf("de @{owner}", &[("owner", &handle)]), 12.0, weight::REGULAR, holo::MUTED);
    let total = 20.0 + 6.0 + by.size().x;
    let left = inner.center().x - total / 2.0;
    let cy = inner.bottom() - 10.0;
    crate::avatar::paint(ui.ctx(), &painter, Rect::from_center_size(pos2(left + 10.0, cy), Vec2::splat(20.0)), owner);
    painter.galley(pos2(left + 26.0, cy - by.size().y / 2.0), by.clone(), holo::MUTED);
    (Rect::from_min_size(pos2(left, cy - 10.0), vec2(total, 20.0)), handle)
}

#[cfg(test)]
mod bot_card_tests {
    use super::*;

    #[test]
    fn a_channel_bots_card_has_gerenciar() {
        let agent = |owner: &str| Who::Agent { owner: owner.into(), name: "x".into() };
        assert!(manages(&agent("bot-0123456789abcdef@channel.invalid")));
        assert!(!manages(&agent("hook-1@webhook.invalid")));
        assert!(!manages(&agent("ana@example.test")));
        assert!(!manages(&Who::Person("ana@example.test".into())));
    }
}
