//! An @mention's card, as the web's (decocms/chat web/features/profile): a mouse resting on a mention chip for 450 ms
//! opens it under the chip, it stays while the pointer is on the chip or on the card and closes 150 ms after the pointer
//! leaves both, or on Esc (profile/HoverCard.svelte, #938: HOVER_OPEN_MS, HOVER_CLOSE_MS). A person's is the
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
const APP_ORIGIN: &str = "https://chat.decocms.com";

/// The server this app talks to (jobs::origin reads a file: once per run).
pub fn origin() -> &'static str {
    static ORIGIN: LazyLock<String> = LazyLock::new(crate::jobs::origin);
    &ORIGIN
}

/// The person or agent `href` names (entityOf): http(s), on `origin` or the app's, no query or hash.
pub fn entity_of(href: &str, origin: &str) -> Option<Entity> {
    let url = Url::parse(href).ok()?;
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

// ---- hover: when the card is open ----

/// HOVER_OPEN_MS, HOVER_CLOSE_MS.
pub const OPEN_SECS: f64 = 0.45;
pub const CLOSE_SECS: f64 = 0.15;

/// The one mention card's state: the chip it is for, since when the pointer rests there, since when it left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hover {
    pub key: Option<Id>,
    pub since: f64,
    pub left: Option<f64>,
    pub open: bool,
    /// The card's rect last frame (the pointer on it keeps it open).
    pub card: Option<Rect>,
}

impl Hover {
    /// One frame for chip `key` at time `now`: `over` = the pointer on the chip or on its open card. Returns how long
    /// until something changes (a repaint then), if anything is pending.
    pub fn step(&mut self, key: Id, over: bool, now: f64) -> Option<f64> {
        if over {
            if self.key != Some(key) {
                *self = Hover { key: Some(key), since: now, ..Default::default() };
            }
            self.left = None;
            if !self.open {
                let wait = OPEN_SECS - (now - self.since);
                // a microsecond's slack: a frame at the deadline opens it (float time)
                if wait > 1e-6 {
                    return Some(wait);
                }
                self.open = true;
            }
            return None;
        }
        if self.key != Some(key) {
            return None;
        }
        let left = *self.left.get_or_insert(now);
        let wait = CLOSE_SECS - (now - left);
        if !self.open || wait <= 1e-6 {
            *self = Hover::default();
            return None;
        }
        Some(wait)
    }
}

fn hover_id() -> Id {
    Id::new("mention_card")
}

/// One mention chip this frame (md::label): `anchor` its first row's box, `hovered` the pointer on its boxes, `dm`
/// whether a DM can be opened from here. Draws its card while open; returns the href a click in the card asks for.
pub fn hover(ui: &Ui, key: Id, anchor: Rect, hovered: bool, who: &Who, dm: bool) -> Option<String> {
    let ctx = ui.ctx();
    let now = ctx.input(|i| i.time);
    let mut s: Hover = ctx.data(|d| d.get_temp(hover_id())).unwrap_or_default();
    let pointer = ctx.pointer_latest_pos();
    let on_card = s.key == Some(key) && s.open && s.card.zip(pointer).is_some_and(|(c, p)| c.contains(p));
    if let Some(wait) = s.step(key, hovered || on_card, now) {
        ctx.request_repaint_after(Duration::from_secs_f64(wait.max(0.0)));
    }
    let mut out = None;
    if s.key == Some(key) && s.open {
        let anchor = Anchor { rect: anchor, side: Side::Bottom, align: Align::Start, offset: 6.0 };
        // PopoverContent `w-72 border-0 bg-transparent p-0 shadow-none`: the card brings its own look
        let surface = Surface { fill: Color32::TRANSPARENT, border: None, radius: radius::XL3, pad: Vec2::ZERO, shadows: vec![], min_width: 0.0, width: Some(WIDTH) };
        let shown = float::show(ctx, Id::new(("mention_card", who)), anchor, &surface, |ui| card(ui, who, dm));
        s.card = Some(shown.rect);
        out = shown.inner;
        if shown.dismissed || out.is_some() {
            s = Hover::default();
        }
    }
    ctx.data_mut(|d| d.insert_temp(hover_id(), s));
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
        Who::Agent { owner, name } => agent_card(ui, rect, owner, name),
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
    let v = via.to_lowercase();
    let word = |w: &str| v.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| t == w);
    if v.contains("codex") || v.contains("gpt") || v.contains("openai") || (1..=9).any(|n| word(&format!("o{n}"))) {
        "Codex"
    } else if v.contains("gemini") || v.contains("antigravity") || v == "agy" {
        "Gemini"
    } else if v.contains("cursor") {
        "Cursor"
    } else if v.contains("copilot") {
        "Copilot"
    } else if v.contains("opencode") {
        "Opencode"
    } else {
        "Claude"
    }
}

/// AgentCard: its mark, `@<handle>-<name>`, its kind, and "de @handle" with its person's face at the foot.
fn agent_card(ui: &mut Ui, rect: Rect, owner: &str, name: &str) {
    shell(ui, rect);
    let painter = ui.painter().clone();
    let inner = rect.shrink(16.0);
    // the person's handle: their profile's, else the room's, else the email's local part (ownerHandle)
    let handle = match profile(ui.ctx(), owner) {
        Some(Some(p)) => p.handle,
        _ => crate::md::handle_of(owner).unwrap_or_else(|| crate::composer::fold(owner.split('@').next().unwrap_or(owner))),
    };
    // AgentMark xl tinted: size-16 rounded-[1.125rem], its glyph text-3xl
    let tile = Rect::from_center_size(pos2(inner.center().x, inner.top() + 8.0 + 32.0), Vec2::splat(64.0));
    let (glyph, bg, fg) = theme::agent_glyph(name);
    painter.rect_filled(tile, 18.0, bg);
    painter.text(tile.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(30.0), fg);
    let full = crate::composer::fold(&format!("{handle}-{name}"));
    let t = fit(ui, &format!("@{full}"), 18.0, weight::SEMIBOLD, holo::FOREGROUND, inner.width());
    let y = tile.bottom() + 4.0 + 8.0;
    painter.galley(pos2(inner.center().x - t.size().x / 2.0, y + (24.0 - t.size().y) / 2.0), t.clone(), holo::FOREGROUND);
    let k = text(ui, kind_label(name), 11.0, weight::REGULAR, holo::MUTED);
    painter.galley(pos2(inner.center().x - k.size().x / 2.0, y + 24.0 + 4.0), k.clone(), holo::MUTED);
    // the foot: a 20 px face, gap-1.5, "de @handle" text-xs muted
    let by = text(ui, trf("de @{owner}", &[("owner", &handle)]), 12.0, weight::REGULAR, holo::MUTED);
    let total = 20.0 + 6.0 + by.size().x;
    let left = inner.center().x - total / 2.0;
    let cy = inner.bottom() - 10.0;
    crate::avatar::paint(ui.ctx(), &painter, Rect::from_center_size(pos2(left + 10.0, cy), Vec2::splat(20.0)), owner);
    painter.galley(pos2(left + 26.0, cy - by.size().y / 2.0), by.clone(), holo::MUTED);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
    fn hover_opens_after_a_rest_and_closes_after_leaving() {
        let (a, b) = (Id::new("a"), Id::new("b"));
        let mut h = Hover::default();
        // resting: nothing yet, then open at 450 ms
        assert_eq!(h.step(a, true, 10.0), Some(OPEN_SECS));
        assert!(!h.open);
        assert!(h.step(a, true, 10.3).is_some() && !h.open);
        assert_eq!(h.step(a, true, 10.0 + OPEN_SECS), None);
        assert!(h.open);
        // the pointer goes (to the card's gap): still open for 150 ms, back in time keeps it
        assert!(h.step(a, false, 11.0).is_some() && h.open);
        assert_eq!(h.step(a, true, 11.1), None);
        assert!(h.open && h.left.is_none());
        assert!(h.step(a, false, 12.0).is_some());
        h.step(a, false, 12.0 + CLOSE_SECS);
        assert_eq!(h, Hover::default());
        // passing over a chip without resting opens nothing; another chip's frame leaves this one alone
        h.step(a, true, 20.0);
        h.step(a, false, 20.1);
        assert_eq!(h, Hover::default());
        h.step(a, true, 30.0);
        assert_eq!(h.step(b, false, 30.1), None);
        assert_eq!(h.key, Some(a));
        // moving to another chip starts over there
        h.step(a, true, 31.0);
        assert!(h.open);
        h.step(b, true, 31.1);
        assert!(h.key == Some(b) && !h.open);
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
