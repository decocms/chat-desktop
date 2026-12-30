//! A person's profile page (web features/profile/ProfilePage.svelte + ProfileView.svelte, the `/u/<who>` route): the
//! holographic card's headline (face, name, title, @handle · since, a badge per axis), one card per axis with its
//! value, tier and the way to the next, the last 30 days of tokens as bars, the plan's limits now and when they hit
//! 100%, and the line on where the numbers come from. Read from `GET /auth/profile/<who>` (the server answers only
//! what you may see: "Perfil não encontrado" otherwise). It opens over the window's surface, as the settings page,
//! from a card's "Ver perfil →" or a `/u/<who>` link, with "Voltar". An agent's `/a/<id>` page (web AgentPage) opens in
//! the same place: its own card in large, from `GET /auth/agent/<id>`; its person's face opens their profile.

use crate::App;
use crate::ds::badge::{Badge, Variant as Tone};
use crate::ds::button::{Button, Variant};
use crate::ds::{self, radius};
use crate::i18n::{tr, trf};
use crate::mention::{self, Axis, Stats};
use crate::theme::Palette;
use egui::{Color32, Id, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// ProfileResult, what the page draws.
#[derive(Clone, Debug, PartialEq)]
pub struct Data {
    pub handle: String,
    pub name: String,
    pub since: i64,
    pub totals: Stats,
    /// The last 30 days, oldest first: (YYYY-MM-DD, tokens).
    pub days: Vec<(String, f64)>,
    /// The plan's limits now: (five_hour | seven_day, % used, reset epoch s).
    pub limits: Vec<(&'static str, f64, i64)>,
    /// The latest times a limit hit 100%, newest first: (kind, ms).
    pub hits: Vec<(String, i64)>,
}

pub fn parse(v: &Value) -> Option<Data> {
    let base = mention::parse_profile(v)?;
    let days = v["days"].as_array().map(|a| a.iter().map(|d| (d["day"].as_str().unwrap_or("").to_string(), d["tokens"].as_f64().unwrap_or(0.0))).collect()).unwrap_or_default();
    let limits = ["five_hour", "seven_day"].into_iter().filter_map(|k| {
        let l = &v["limits"][k];
        Some((k, l["p"].as_f64()?, l["r"].as_i64().unwrap_or(0)))
    });
    let hits = v["hits"].as_array().map(|a| a.iter().filter_map(|h| Some((h["kind"].as_str()?.to_string(), h["at"].as_i64()?))).collect()).unwrap_or_default();
    Some(Data { handle: base.handle, name: base.name, since: v["since"].as_i64().unwrap_or(0), totals: base.totals, days, limits: limits.collect(), hits })
}

/// The page open: whom (a handle, a uid or an email: what `/u/<who>` says) and, when known, their email (the face);
/// `agent`: `who` is an agent's id, the `/a/<id>` page (web AgentPage.svelte).
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub who: String,
    pub email: Option<String>,
    pub agent: bool,
}

/// AgentResult (`GET /auth/agent/<id>`): its @name in the room, `@<handle>-<name>`, its kind and its person's email.
#[derive(Clone, Debug, PartialEq)]
pub struct Agent {
    pub name: String,
    pub full: String,
    pub kind: Option<String>,
    pub owner: String,
}

pub fn parse_agent(v: &Value) -> Option<Agent> {
    let s = |k: &str| v[k].as_str().map(String::from);
    let _id = s("id")?;
    Some(Agent { name: s("name")?, full: s("full")?, kind: s("kind"), owner: s("owner")? })
}

/// None: on its way; Some(None): missing (or its person's profile is not public); Some(Some): the agent.
static AGENTS: LazyLock<Mutex<HashMap<String, Option<Option<Agent>>>>> = LazyLock::new(Default::default);

/// The agent `id`, asked once per opening of its page (web `fetchAgent`).
fn read_agent(ctx: &egui::Context, id: &str) -> Option<Option<Agent>> {
    let mut g = AGENTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = g.get(id) {
        return s.clone();
    }
    g.insert(id.to_string(), None);
    let (id, ctx) = (id.to_string(), ctx.clone());
    std::thread::spawn(move || {
        let path = format!("/auth/agent/{}", crate::person::url_encode(&id));
        let got = crate::person::saved(&crate::jobs::origin(), |p| p.get(&path)).ok().as_ref().and_then(parse_agent);
        AGENTS.lock().unwrap_or_else(|e| e.into_inner()).insert(id, Some(got));
        ctx.request_repaint();
    });
    None
}

/// Whose face a handle is (the cards that showed it: mention.rs `person_card`), for a page opened by its link.
static FACES: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);

/// A card showed `handle`'s profile for `email`.
pub fn remember(handle: &str, email: &str) {
    FACES.lock().unwrap_or_else(|e| e.into_inner()).insert(handle.to_string(), email.to_string());
}

/// None: on its way; Some(None): missing (or not yours to see); Some(Some): the profile.
type Slot = Option<Option<Data>>;
static PAGES: LazyLock<Mutex<HashMap<String, Slot>>> = LazyLock::new(Default::default);

/// `who`'s profile, asked once per opening of the page (web `fetchProfile`).
fn read(ctx: &egui::Context, who: &str) -> Slot {
    let mut g = PAGES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = g.get(who) {
        return s.clone();
    }
    g.insert(who.to_string(), None);
    let (who, ctx) = (who.to_string(), ctx.clone());
    std::thread::spawn(move || {
        let path = format!("/auth/profile/{}", crate::person::url_encode(&who));
        let got = crate::person::saved(&crate::jobs::origin(), |p| p.get(&path)).ok().as_ref().and_then(parse);
        PAGES.lock().unwrap_or_else(|e| e.into_inner()).insert(who, Some(got));
        ctx.request_repaint();
    });
    None
}

/// The axis' label (profile/copy.ts `tokens`, `deploys`, `messages`, `limits`).
fn axis_label(a: Axis) -> &'static str {
    match a {
        Axis::Tokens => tr("Tokens gastos"),
        Axis::Deploys => tr("Deploys"),
        Axis::Messages => tr("Mensagens"),
        Axis::Limits => tr("Limites batidos"),
    }
}

fn mark(a: Axis) -> &'static str {
    match a {
        Axis::Tokens => "✻",
        Axis::Deploys => "🚀",
        Axis::Messages => "💬",
        Axis::Limits => "⚡",
    }
}

/// "Sessão de 5 horas" / "Semana".
fn limit_label(kind: &str) -> &'static str {
    if kind == "five_hour" { tr("Sessão de 5 horas") } else { tr("Semana") }
}

/// `when` (epoch s): "seg., 14:00" (the web's weekday short, hour and minute).
fn when(s: i64) -> String {
    use chrono::{Datelike, TimeZone};
    let Some(d) = chrono::Local.timestamp_opt(s, 0).single() else { return String::new() };
    const PT: [&str; 7] = ["seg.", "ter.", "qua.", "qui.", "sex.", "sáb.", "dom."];
    const EN: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let day = d.weekday().num_days_from_monday() as usize;
    format!("{}, {}", if crate::i18n::english() { EN[day] } else { PT[day] }, d.format("%H:%M"))
}

/// The web's Progress: a `h` px track on `muted`, the value's part in `fill`.
fn progress(ui: &mut Ui, w: f32, h: f32, value: f64, fill: Color32, p: &Palette) {
    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    ui.painter().rect_filled(r, radius::FULL, p.muted);
    let part = Rect::from_min_size(r.min, vec2(r.width() * value.clamp(0.0, 1.0) as f32, h));
    if part.width() > 0.0 {
        ui.painter().rect_filled(part, radius::FULL, fill);
    }
}

fn label(ui: &mut Ui, text: impl Into<String>, size: f32, w: u16, color: Color32) -> egui::Response {
    ui.add(egui::Label::new(RichText::new(text.into()).font(ds::font(size, w)).color(color)).wrap())
}

impl App {
    /// A `/u/<who>` link or a card's "Ver perfil →": the page, read again.
    pub(crate) fn open_profile(&mut self, who: &str, email: Option<String>) {
        PAGES.lock().unwrap_or_else(|e| e.into_inner()).remove(who);
        let email = email.or_else(|| FACES.lock().unwrap_or_else(|e| e.into_inner()).get(who).cloned());
        self.profile_page = Some(Page { who: who.to_string(), email, agent: false });
    }

    /// A `/a/<id>` link: the agent's page, read again.
    pub(crate) fn open_agent_page(&mut self, id: &str) {
        AGENTS.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
        self.profile_page = Some(Page { who: id.to_string(), email: None, agent: true });
    }

    /// The page over the window's surface (the settings page's place).
    pub(crate) fn profile_over(&mut self, ctx: &egui::Context, surface: Rect, p: &Palette) {
        let Some(page) = self.profile_page.clone() else { return };
        let slot = if page.agent { None } else { read(ctx, &page.who) };
        let agent = if page.agent { read_agent(ctx, &page.who) } else { None };
        let mut back = false;
        let mut to_owner = None;
        egui::Area::new(Id::new("profile_area")).order(egui::Order::Middle).fixed_pos(surface.min).sense(Sense::click()).show(ctx, |ui| {
            ui.set_min_size(surface.size());
            ui.painter().rect(surface, radius::SURFACE, p.background, Stroke::new(1.0, p.edge), egui::StrokeKind::Inside);
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(surface.shrink(1.0)));
            inner.set_clip_rect(surface.shrink(1.0));
            egui::ScrollArea::vertical().id_salt("profile_scroll").show(&mut inner, |ui| {
                // mx-auto max-w-4xl p-4 md:p-8, gap-4
                let full = ui.available_width();
                let w = (full - 64.0).min(896.0 - 64.0);
                ui.horizontal_top(|ui| {
                    ui.add_space(((full - w) / 2.0).max(0.0));
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.add_space(32.0);
                        ui.spacing_mut().item_spacing.y = 16.0;
                        let b = ui.add(Button::new(tr("Voltar")).variant(Variant::Outline));
                        self.hits.insert("profile_back".into(), b.rect);
                        back = b.clicked();
                        if page.agent {
                            to_owner = agent_view(ui, &agent, w, p);
                        } else { match &slot {
                            None => {
                                label(ui, tr("Carregando…"), ds::text::SM.size, ds::weight::REGULAR, p.muted_fg);
                            }
                            Some(None) => {
                                label(ui, tr("Perfil não encontrado"), ds::text::XL2.size, ds::weight::SEMIBOLD, p.foreground);
                                label(ui, tr("Este perfil não existe ou não é público."), ds::text::SM.size, ds::weight::REGULAR, p.muted_fg);
                            }
                            Some(Some(d)) => view(ui, d, page.email.as_deref(), w, p),
                        } }
                        ui.add_space(32.0);
                    });
                });
            });
        });
        if back || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.profile_page = None;
        } else if let Some((handle, email)) = to_owner {
            // its person's face links to their profile (`href=/u/<handle>`)
            self.open_profile(&handle, Some(email));
        }
    }
}

/// AgentPage: "Carregando…", "Agent não encontrado", or the agent's own card in large (`w-96`, centred, `pt-12`); a click
/// on its person at the foot: (their handle, their email).
fn agent_view(ui: &mut Ui, slot: &Option<Option<Agent>>, w: f32, p: &Palette) -> Option<(String, String)> {
    match slot {
        None => {
            label(ui, tr("Carregando…"), ds::text::SM.size, ds::weight::REGULAR, p.muted_fg);
            None
        }
        Some(None) => {
            label(ui, tr("Agent não encontrado"), ds::text::XL2.size, ds::weight::SEMIBOLD, p.foreground);
            label(ui, tr("Este agent não existe ou o perfil da pessoa dele não é público."), ds::text::SM.size, ds::weight::REGULAR, p.muted_fg);
            None
        }
        Some(Some(a)) => {
            let cw = w.min(384.0);
            ui.add_space(16.0);
            let (row, _) = ui.allocate_exact_size(vec2(w, cw * 7.0 / 5.0), Sense::hover());
            let rect = Rect::from_min_size(pos2(row.center().x - cw / 2.0, row.top()), vec2(cw, cw * 7.0 / 5.0));
            let (foot, handle) = mention::agent_card_with(ui, rect, &a.owner, &a.name, Some(&a.full), a.kind.as_deref(), true);
            let r = ui.interact(foot, Id::new(("agent_page_owner", &a.owner)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            r.clicked().then(|| (handle, a.owner.clone()))
        }
    }
}

/// ProfileView.
fn view(ui: &mut Ui, d: &Data, email: Option<&str>, w: f32, p: &Palette) {
    let en = crate::i18n::english();
    let (title, ranks) = mention::title_for(&d.totals, en);
    let c = ds::colors(ui.ctx());
    // the head card: the face (2xl, ring-4 brand-purple/30), name, title, @handle · since, the badges
    ds::card::Card::new().show(ui, |ui| {
        ui.set_width(ui.available_width());
        // the glow at the top right (size-64 bg-brand-purple/15 blur-3xl), inside the card
        let glow = ui.max_rect().expand(20.0);
        ui.painter().with_clip_rect(glow).circle_filled(pos2(glow.right() - 32.0, glow.top() + 32.0), 128.0, c.brand_purple.gamma_multiply(0.06));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 24.0;
            let (face, _) = ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
            ui.painter().circle_stroke(face.center(), 38.0, Stroke::new(4.0, c.brand_purple.gamma_multiply(0.3)));
            match email {
                Some(e) => {
                    crate::avatar::paint(ui.ctx(), ui.painter(), face, e);
                }
                None => ds::avatar::paint_initials(ui.painter(), face, ds::avatar::Shape::Circle, ds::avatar::Size::Xl2, &d.name, None, false),
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                label(ui, &d.name, ds::text::SM.size, ds::weight::REGULAR, p.muted_fg);
                label(ui, &title, ds::text::XL3.size, ds::weight::SEMIBOLD, p.foreground);
                label(ui, format!("@{} · {}", d.handle, trf("no deco.chat desde {date}", &[("date", &mention::created_on(d.since, en))])), ds::text::XS.size, ds::weight::REGULAR, p.muted_fg);
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for r in &ranks {
                        let tone = if r.tier >= 5 { Tone::Agent } else if r.tier >= 2 { Tone::Brand } else { Tone::Muted };
                        ui.add(Badge::new(format!("{} {}", mark(r.axis), r.tier_name)).variant(tone));
                    }
                });
            });
        });
    });
    // one card per axis: grid-cols-2, md:grid-cols-4, gap-3
    let cols = if w >= 704.0 { 4 } else { 2 };
    let cw = (w - 12.0 * (cols - 1) as f32) / cols as f32;
    for row in ranks.chunks(cols) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            for r in row {
                ui.allocate_ui_with_layout(vec2(cw, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ds::card::Card::new().size(ds::card::Size::Tile).show(ui, |ui| {
                        ui.set_width(cw - 32.0);
                        ui.spacing_mut().item_spacing.y = 8.0;
                        label(ui, format!("{} {}", mark(r.axis), axis_label(r.axis)), ds::text::XS.size, ds::weight::REGULAR, p.muted_fg);
                        let n = ds::tabular(ui.painter(), &mention::compact(r.value), ds::font(ds::text::XL2.size, ds::weight::SEMIBOLD), p.foreground);
                        let (at, _) = ui.allocate_exact_size(n.size(), Sense::hover());
                        ui.painter().galley(at.min, n, p.foreground);
                        label(ui, r.tier_name, ds::text::SM.size, ds::weight::MEDIUM, p.foreground);
                        progress(ui, cw - 32.0, 4.0, r.progress, p.foreground, p);
                        let next = if r.tier + 1 < 8 {
                            let t = next_threshold(r.axis, r.tier);
                            trf("{left} pro próximo: {tier}", &[("left", &mention::compact((t - r.value).max(0.0))), ("tier", mention::rank(r.axis, t, en).tier_name)])
                        } else {
                            tr("Topo da trilha").to_string()
                        };
                        label(ui, next, 11.0, ds::weight::REGULAR, p.muted_fg);
                    });
                });
            }
        });
    }
    // the last 30 days (2fr) and the limits (1fr)
    let wide = w >= 704.0;
    let (lw, rw) = if wide { ((w - 12.0) * 2.0 / 3.0, (w - 12.0) / 3.0) } else { (w, w) };
    let days = |ui: &mut Ui| {
        ds::card::Card::new().size(ds::card::Size::Tile).show(ui, |ui| {
            ui.set_width(lw - 32.0);
            label(ui, tr("Tokens nos últimos 30 dias"), ds::text::SM.size, ds::weight::MEDIUM, p.foreground);
            let (area, _) = ui.allocate_exact_size(vec2(lw - 32.0, 128.0), Sense::hover());
            let max = d.days.iter().map(|x| x.1).fold(1.0, f64::max);
            let n = d.days.len().max(1) as f32;
            let bw = (area.width() - 2.0 * (n - 1.0)) / n;
            for (i, (_, v)) in d.days.iter().enumerate() {
                let h = (area.height() * (*v / max) as f32).max(area.height() * 0.03);
                let x = area.left() + i as f32 * (bw + 2.0);
                let bar = Rect::from_min_max(pos2(x, area.bottom() - h), pos2(x + bw, area.bottom()));
                let fill = if *v > 0.0 { c.brand_purple } else { p.muted };
                ui.painter().rect_filled(bar, egui::CornerRadius { nw: 2, ne: 2, sw: 0, se: 0 }, fill);
            }
            let total: f64 = d.days.iter().map(|x| x.1).sum();
            let first = d.days.first().map(|x| x.0.get(5..).unwrap_or("").to_string()).unwrap_or_default();
            let last = d.days.last().map(|x| x.0.get(5..).unwrap_or("").to_string()).unwrap_or_default();
            // the first day, the total, the last day (justify-between, 11 px muted)
            let (foot, _) = ui.allocate_exact_size(vec2(lw - 32.0, 16.0), Sense::hover());
            let f = ds::font(11.0, ds::weight::REGULAR);
            let painter = ui.painter();
            painter.text(foot.left_center(), egui::Align2::LEFT_CENTER, first, f.clone(), p.muted_fg);
            let total = ds::tabular(painter, &mention::compact(total), f.clone(), p.muted_fg);
            painter.galley(foot.center() - total.size() / 2.0, total, p.muted_fg);
            painter.text(foot.right_center(), egui::Align2::RIGHT_CENTER, last, f, p.muted_fg);
        });
    };
    let limits = |ui: &mut Ui| {
        ds::card::Card::new().size(ds::card::Size::Tile).show(ui, |ui| {
            ui.set_width(rw - 32.0);
            ui.spacing_mut().item_spacing.y = 12.0;
            label(ui, tr("Limites do plano agora"), ds::text::SM.size, ds::weight::MEDIUM, p.foreground);
            if d.limits.is_empty() {
                label(ui, tr("Sem leitura recente: ligue `deco-chat statusline` no Claude Code."), ds::text::XS.size, ds::weight::REGULAR, p.muted_fg);
            }
            for (kind, pct, reset) in &d.limits {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    let (head, _) = ui.allocate_exact_size(vec2(rw - 32.0, 16.0), Sense::hover());
                    ui.painter().text(head.left_center(), egui::Align2::LEFT_CENTER, limit_label(kind), ds::font(ds::text::XS.size, ds::weight::REGULAR), p.foreground);
                    ui.painter().text(head.right_center(), egui::Align2::RIGHT_CENTER, format!("{}%", pct.round()), ds::font(ds::text::XS.size, ds::weight::MEDIUM), p.foreground);
                    progress(ui, rw - 32.0, 6.0, pct / 100.0, if *pct >= 80.0 { p.warning } else { p.foreground }, p);
                    ui.label(RichText::new(trf("renova {when}", &[("when", &when(*reset))])).size(11.0).color(p.muted_fg));
                });
            }
            label(ui, tr("Quando bateu 100%"), ds::text::XS.size, ds::weight::MEDIUM, p.foreground);
            if d.hits.is_empty() {
                label(ui, tr("Nunca bateu o limite. Ainda."), ds::text::XS.size, ds::weight::REGULAR, p.muted_fg);
            }
            for (kind, at) in &d.hits {
                label(ui, format!("⚡ {} · {}", limit_label(kind), mention::created_on(*at, en)), ds::text::XS.size, ds::weight::REGULAR, p.muted_fg);
            }
        });
    };
    if wide {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.allocate_ui_with_layout(vec2(lw, 0.0), egui::Layout::top_down(egui::Align::Min), days);
            ui.allocate_ui_with_layout(vec2(rw, 0.0), egui::Layout::top_down(egui::Align::Min), limits);
        });
    } else {
        days(ui);
        limits(ui);
    }
    ui.vertical_centered(|ui| {
        label(ui, tr("Os números vêm dos seus Claudes: tokens que a CLI lê do Claude Code, mensagens, deploys (🚀) e limites batidos."), 11.0, ds::weight::REGULAR, p.muted_fg);
    });
}

/// The threshold of the tier after `tier` (the web's `r.next`), past the top: the top's.
fn next_threshold(axis: Axis, tier: usize) -> f64 {
    let t = axis.thresholds();
    t[(tier + 1).min(t.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_page_reads_the_profile_as_the_web() {
        let v = json!({"handle": "ana", "name": "Ana", "avatar": null, "public": true, "self": false, "since": 1_700_000_000_000i64,
            "totals": {"tokens": 12e6, "messages": 30, "deploys": 0, "limits": 2},
            "days": [{"day": "2026-12-01", "tokens": 10}, {"day": "2026-12-02", "tokens": 0}],
            "limits": {"five_hour": {"p": 42, "r": 1_800_000_000}}, "hits": [{"kind": "seven_day", "at": 1_790_000_000_000i64}]});
        let d = parse(&v).expect("parses");
        assert_eq!((d.handle.as_str(), d.days.len(), d.limits.len(), d.hits.len()), ("ana", 2, 1, 1));
        assert_eq!(d.limits[0].0, "five_hour");
        // the way to the next tier: tokens 12M is tier 2 (10M), the next is 50M
        assert_eq!(next_threshold(Axis::Tokens, 2), 5e7);
        assert_eq!(next_threshold(Axis::Messages, 0), 25.0);
        assert!(parse(&json!({"error": "not found"})).is_none());
    }

    #[test]
    fn the_agent_page_reads_what_auth_agent_answers() {
        let a = parse_agent(&json!({"id": "a_1", "name": "claude", "full": "ana-claude", "kind": null, "owner": "ana@example.test"})).expect("parses");
        assert_eq!((a.name.as_str(), a.full.as_str(), a.kind, a.owner.as_str()), ("claude", "ana-claude", None, "ana@example.test"));
        let k = parse_agent(&json!({"id": "a_2", "name": "codex", "full": "ana-codex", "kind": "codex", "owner": "ana@example.test"})).unwrap();
        assert_eq!(k.kind.as_deref(), Some("codex"));
        // not found, or no person: no page
        assert!(parse_agent(&json!({"error": "not found"})).is_none());
        assert!(parse_agent(&json!({"id": "a_3", "name": "x", "full": "x"})).is_none());
    }
}
