//! The sidebar foot's agent picker, as the web's (agents/AgentFoot.svelte + AgentPersonas.svelte): ⌃⌄ on "Seu agent"
//! opens a popover above the row (w-72, p-1.5, rounded 16, shadow-md). With your agents (personas) it is "Seus agents
//! nesta sala": each one's logo and status dot, @name, "Claude Code · <computer>", and its switch for this room; your
//! hand-opened sessions the same; then "Adicionar agent", which opens "Conectar agent" (the web's AgentAddWizard, a
//! dialog with three ways, each one line and its action: on your computer, a row per computer with the agents installed
//! on it → the name → `POST /api/books/<id>/room-agents {machine, kind, name}`, plus the setup command to copy and the
//! Windows .msi; in the cloud, Configurar; in an open session, Copiar prompt). Without agents: the room's sandboxes with
//! their switches, then the same row to the dialog. Equipe (people.rs) has no switch: only here. Every switch is `POST /api/books/<id>/delivery {on, agent|machine}` as the person, then the room's
//! agents are read again. Data: the room's `GET /api/books/<id>/agents` (People's read, `nav.agents`).

use crate::App;
use crate::ds::radius;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use crate::ds::tooltip::DsTooltip;
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const KINDS: [(&str, &str); 4] = [("claude", "Claude Code"), ("codex", "Codex"), ("agy", "Antigravity"), ("opencode", "OpenCode")];
/// The kinds the runner opens today.
const RUNS: [&str; 2] = ["claude", "codex"];
/// The popover's narrowest width: below it the rows' two lines and switch no longer fit.
const MIN_W: f32 = 240.0;

#[derive(Default)]
pub struct Picker {
    pub open: bool,
    /// Equipe's "Seus agents" popover, from a click on your row (people.rs `team_agents`).
    pub team: bool,
    /// "Adicionar agent", while its dialog is open.
    pub wizard: Option<Wizard>,
    /// What was just copied (its button says ✓ Copiado for 1.5 s).
    copied: Option<(&'static str, Instant)>,
}

/// One row of the list: an agent of yours (persona) or a session you opened by hand.
#[derive(Debug, PartialEq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub on: bool,
    pub listening: bool,
    pub online: bool,
    pub line: String,
    /// The key the switch sends to /delivery: "agent".
    pub key: &'static str,
    /// One of your agents in the room (`mine`): it can be removed. A session opened by hand cannot.
    pub mine: bool,
    /// Its context use here, 0–100 (the `callable` row's `context`).
    pub ctx: Option<u8>,
}

/// The muted word after a row's @name: ouvindo (· N%), desligado (switched off here), or not listening yet.
pub fn row_status(r: &Row) -> String {
    if !r.on {
        return tr("desligado").into();
    }
    if !r.listening {
        return tr(if r.online { "não ouvindo" } else { "offline" }).into();
    }
    r.ctx.map_or_else(|| tr("ouvindo").to_string(), |n| format!("{} · {n}%", tr("ouvindo")))
}

/// A row's status dot: green listening, amber on but not listening yet (its computer is opening it), gray off here or
/// offline (mock v4: a switched-off agent is gray, not amber).
pub fn row_dot(r: &Row, p: &Palette) -> Color32 {
    if r.on && r.listening {
        p.brand
    } else if r.on && r.online && r.mine {
        p.warning
    } else {
        p.muted_fg
    }
}

fn ctx_of(c: &Value) -> Option<u8> {
    let (t, w) = (c["tokens"].as_f64()?, c["window"].as_f64()?);
    (w > 0.0).then(|| (t / w * 100.0).round().clamp(0.0, 100.0) as u8)
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

pub(crate) fn kind_name(k: &str) -> &str {
    KINDS.iter().find(|(id, _)| *id == k).map_or(k, |(_, n)| n)
}

/// A computer that reports an address for a name (192.168.…) reads as "Computador".
fn machine_name(n: &str) -> String {
    let ip = n.split('.').count() == 4 && n.split('.').all(|x| !x.is_empty() && x.len() <= 3 && x.bytes().all(|b| b.is_ascii_digit()));
    if ip || n.eq_ignore_ascii_case("localhost") { tr("Computador").into() } else { n.into() }
}

/// The web's freeName: the kind, then kind-2, kind-3…
pub(crate) fn free_name(kind: &str, taken: &[String]) -> String {
    (1..).map(|i| if i == 1 { kind.to_string() } else { format!("{kind}-{i}") }).find(|n| !taken.contains(n)).unwrap_or_default()
}

/// Your agents in this room (the server's `mine`, src/api.ts; `personas` before 1.10.10).
pub(crate) fn yours(v: &Value) -> Vec<Value> {
    v["mine"].as_array().or(v["personas"].as_array()).cloned().unwrap_or_default()
}

/// Your rows in the room's `callable` list (shared/callable.ts).
fn mine<'a>(v: &'a Value, me: &str) -> Vec<&'a Value> {
    v["callable"].as_array().map(|a| a.iter().filter(|r| r["email"] == me).collect()).unwrap_or_default()
}

/// AgentPersonas' list: your agents (with their row's switch; one whose name a sandbox here took, still listed), then
/// your sessions opened by hand.
pub fn rows(v: &Value, me: &str) -> Vec<Row> {
    let personas = yours(v);
    let machines = v["machines"].as_array().cloned().unwrap_or_default();
    let line = |kind: &str, machine: &str, online: bool, taken: bool| {
        let first = if taken { tr("um sandbox desta sala já usa esse nome: renomeie").to_string() } else { kind_name(kind).to_string() };
        [first, machine_name(machine), if online { String::new() } else { tr("offline").into() }].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ")
    };
    let rows = mine(v, me);
    let mut out: Vec<Row> = rows
        .iter()
        .filter(|r| r["source"] == "agent")
        .filter_map(|r| {
            let p = personas.iter().find(|p| p["id"] == r["id"])?;
            let online = p["online"] == true;
            Some(Row {
                id: s(&r["id"]),
                name: s(&r["name"]),
                kind: s(&r["kind"]),
                on: r["on"] == true,
                listening: r["listening"] == true,
                online,
                line: line(r["kind"].as_str().unwrap_or(""), p["machine_name"].as_str().unwrap_or(""), online, false),
                key: "agent",
                mine: true,
                ctx: ctx_of(&r["context"]),
            })
        })
        .collect();
    for p in &personas {
        if !out.iter().any(|r| r.id == s(&p["id"])) {
            let online = p["online"] == true;
            out.push(Row {
                id: s(&p["id"]),
                name: s(&p["name"]),
                kind: s(&p["kind"]),
                on: p["on"] == true,
                listening: p["listening"] == true,
                online,
                line: line("", p["machine_name"].as_str().unwrap_or(""), online, true),
                key: "agent",
                mine: true,
                ctx: None,
            });
        }
    }
    for r in rows.iter().filter(|r| r["source"] == "session") {
        let m = machines.iter().find(|m| m["id"] == r["machine"]).and_then(|m| m["name"].as_str()).unwrap_or(tr("Computador"));
        out.push(Row {
            id: s(&r["id"]),
            name: s(&r["name"]),
            kind: s(&r["kind"]),
            on: r["on"] == true,
            listening: r["listening"] == true,
            online: true,
            line: format!("{} · {}", kind_name(r["kind"].as_str().unwrap_or("")), machine_name(m)),
            key: "agent",
            mine: false,
            ctx: ctx_of(&r["context"]),
        });
    }
    out
}

fn has_personas(v: &Value, me: &str) -> bool {
    mine(v, me).iter().any(|r| r["source"] == "agent") || !yours(v).is_empty()
}

/// The machines listed under the agents: the sandboxes only, as AgentFoot's (chat #587). Computers are never listed:
/// they are the wizard's step 1 cards.
fn listed(v: &Value) -> Vec<Value> {
    v["machines"].as_array().map(|a| a.iter().filter(|m| m["kind"] == "sandbox").cloned().collect()).unwrap_or_default()
}

/// AgentFoot's `empty`: no sandbox here and no agent of yours (the foot's "Conectar", which opens the wizard).
fn empty(v: &Value, me: &str) -> bool {
    listed(v).is_empty() && !has_personas(v, me)
}

/// AgentFoot's `foot` and the row's line under "Seu agent": none / off / working / listening (· N%) / opening / down /
/// paused, and the status dot's colour (None = the dashed tile).
pub fn foot(v: Option<&Value>, me: &str, busy: bool, p: &Palette) -> (String, Option<Color32>) {
    let Some(v) = v else { return (tr("não conectado").into(), None) };
    if empty(v, me) {
        return (tr("não conectado").into(), None);
    }
    let rows = mine(v, me);
    let personas = yours(v);
    // (on, online, a computer)
    let mut on: Vec<(bool, bool, bool)> = rows
        .iter()
        .filter(|r| r["source"] == "agent")
        .map(|r| (r["on"] == true, personas.iter().find(|p| p["id"] == r["id"]).is_some_and(|p| p["online"] == true), true))
        .collect();
    on.extend(rows.iter().filter(|r| r["source"] == "session" && r["on"] == true).map(|_| (true, true, true)));
    on.extend(listed(v).iter().map(|m| (m["on"] == true, m["online"] == true, m["kind"] != "sandbox")));
    on.retain(|x| x.0);
    let live: Vec<&&Value> = rows.iter().filter(|r| r["listening"] == true && r["process"].is_string()).collect();
    if on.is_empty() {
        return (tr("desligado nesta sala").into(), Some(p.muted_fg));
    }
    if !live.is_empty() {
        if busy {
            return (tr("trabalhando").into(), Some(p.brand));
        }
        if live.len() > 1 {
            return (crate::i18n::trf("{n} ouvindo", &[("n", &live.len().to_string())]), Some(p.brand));
        }
        let c = &live[0]["context"];
        let pct = match (c["tokens"].as_f64(), c["window"].as_f64()) {
            (Some(t), Some(w)) if w > 0.0 => Some((t / w * 100.0).round() as i64),
            _ => None,
        };
        return (pct.map_or_else(|| tr("ouvindo").to_string(), |n| format!("{} · {n}%", tr("ouvindo"))), Some(p.brand));
    }
    if on.iter().any(|x| x.1) {
        return (tr("Abrindo o Claude Code…").into(), Some(p.warning));
    }
    if on.iter().any(|x| x.2) { (tr("computador offline").into(), Some(p.warning)) } else { (tr("pausado").into(), Some(p.muted_fg)) }
}

/// The agent's tile: its kind's mark on its colour.
pub(crate) fn logo(painter: &egui::Painter, r: Rect, kind: &str, dim: bool, p: &Palette) {
    let fade = |c: Color32| if dim { theme::mix(p.popover, c, 0.5) } else { c };
    let radius = if r.width() > 28.0 { 8.0 } else { 6.0 };
    let (glyph, bg, fg) = theme::agent_glyph(kind, p);
    painter.rect_filled(r, radius, fade(bg));
    painter.text(r.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(if r.width() > 28.0 { 14.0 } else { 12.0 }), fade(fg));
}

/// The status dot at the tile's corner (size-2.5, ring-2 of the popover).
fn dot(painter: &egui::Painter, tile: Rect, c: Color32, p: &Palette) {
    let at = tile.right_bottom() - vec2(3.0, 3.0);
    painter.circle_filled(at, 7.0, p.popover);
    painter.circle_filled(at, 5.0, c);
}

/// Two lines (text-sm medium over text-xs muted) from `x`, centred on `cy`, cut at `right`.
fn two_lines(ui: &egui::Ui, x: f32, cy: f32, right: f32, top: &str, sub: &str, top_c: Color32, sub_c: Color32) {
    for (t, size, y, c) in [(top, 14.0, cy - 8.0, top_c), (sub, 12.0, cy + 10.0, sub_c)] {
        let mut job = egui::text::LayoutJob::simple_singleline(t.into(), FontId::proportional(size), c);
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - x).max(10.0));
        let g = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().galley(pos2(x, y - g.size().y / 2.0), g, c);
    }
}

impl App {
    /// The popover over the foot's agent row `anchor` (side top, align start, 8 pt off, as wide as the row). `toggled`: the row was clicked
    /// this frame. `DECO_AGENTS_OPEN=1` holds it open (the bench's state).
    pub(crate) fn agent_picker(&mut self, ctx: &egui::Context, anchor: Rect, toggled: bool, p: &Palette) {
        if toggled {
            self.picker.open = !self.picker.open;
            // No agent and no computer yet: the foot's "Conectar" opens the dialog, as the web's.
            let empty = self.room_id.as_ref().and_then(|r| self.nav.agents.as_ref().filter(|(x, _)| x == r)).is_none_or(|(_, v)| empty(v, &self.me));
            if empty && self.picker.open {
                self.open_wizard();
            }
        }
        self.add_wizard(ctx, p);
        if std::env::var_os("DECO_AGENTS_OPEN").is_some() && self.room_id.is_some() {
            self.picker.open = true;
        }
        if !self.picker.open {
            return;
        }
        let Some(room) = self.room_id.clone() else { return };
        let me = self.me.clone();
        let data = self.nav.agents.as_ref().filter(|(r, _)| *r == room).map(|(_, v)| v.clone()).unwrap_or(Value::Null);
        let area = egui::Area::new(egui::Id::new("agent_picker"))
            .order(egui::Order::Foreground)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(pos2(anchor.left(), anchor.top() - 8.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(p.popover)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(radius::SURFACE)
                    .inner_margin(6.0)
                    .shadow(egui::epaint::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(20) })
                    .show(ui, |ui| {
                        // As wide as the foot's row that opens it, both edges aligned: never over the sidebar's edge (the web's
                        // w-72 fits its wider sidebar; the app's is narrower). 14 = inner margin and stroke, both sides.
                        ui.set_width(anchor.width().max(MIN_W) - 14.0);
                        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                        self.picker_body(ui, &data, &room, &me, false, p);
                    });
            });
        let rect = area.response.rect;
        self.hits.insert("agents_popover".into(), rect);
        let (click, at, esc) = ctx.input(|i| (i.pointer.any_click(), i.pointer.interact_pos(), i.key_pressed(egui::Key::Escape)));
        let outside = click && at.is_some_and(|q| !rect.contains(q) && !anchor.contains(q));
        if (esc || outside) && std::env::var_os("DECO_AGENTS_OPEN").is_none() {
            self.picker = Picker::default();
        }
    }

    /// The popover's list, or (`team`) the same in the Inbox's "Seus agents" (smart_inbox.rs) and in Equipe's popover on
    /// your row (people.rs `team_agents`): no title, and "Conectar agent". One code path for every switch of yours.
    pub(crate) fn picker_body(&mut self, ui: &mut egui::Ui, v: &Value, room: &str, me: &str, team: bool, p: &Palette) {
        let w = ui.available_width();
        let writes = self.live && !self.nav.busy;
        let personas = has_personas(v, me);
        let machines = listed(v);
        let empty = empty(v, me);
        let title = |ui: &mut egui::Ui, t: &str| {
            let (r, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
            ui.painter().text(pos2(r.left() + 8.0, r.top() + 14.0), Align2::LEFT_CENTER, t, FontId::proportional(12.0), p.muted_fg);
        };
        let mut switched: Option<(&'static str, String, bool)> = None;
        let mut removed: Option<String> = None;
        if personas {
            if !team {
                title(ui, tr("Seus agents nesta sala"));
            }
            // In Equipe your rows carry the usage the others' rows show (context · N %, its bar, the hover card).
            let usage = if team { crate::people::agent_rows(v, me, me) } else { vec![] };
            for (i, row) in rows(v, me).iter().enumerate() {
                let u = usage.iter().find(|a| a.name.as_deref() == Some(row.name.as_str()));
                let ctx = u.and_then(|a| a.ctx);
                let (r, _) = ui.allocate_exact_size(vec2(w, if ctx.is_some() { 50.0 } else { 44.0 }), Sense::hover());
                let cy = r.top() + 22.0;
                let hot = ui.rect_contains_pointer(r);
                if hot {
                    ui.painter().rect_filled(r, radius::MD, p.accent);
                }
                let tile = Rect::from_center_size(pos2(r.left() + 24.0, cy), Vec2::splat(32.0));
                logo(ui.painter(), tile, &row.kind, !row.on, p);
                let c = row_dot(row, p);
                dot(ui.painter(), tile, c, p);
                let sw = Rect::from_min_size(pos2(r.right() - 4.0 - 32.0, cy - 9.0), vec2(32.0, 18.0));
                let fg = if row.on { p.foreground } else { p.muted_fg };
                // The trash (AgentRows.svelte): on the row's hover, left of its switch; every agent of yours here.
                let trash = Rect::from_center_size(pos2(sw.left() - 18.0, cy), Vec2::splat(24.0));
                let removable = hot && writes && row.mine;
                let right = if removable { trash.left() - 4.0 } else { sw.left() - 8.0 };
                if removable {
                    let t = ui.interact(trash, egui::Id::new(("agent_remove", &row.id)), Sense::click());
                    let c = if t.hovered() { p.destructive } else { p.muted_fg };
                    icons::paint(ui.painter(), trash, Icon::Trash, 16.0, c);
                    if t.ds_tooltip(tr("Remover")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        removed = Some(row.id.clone());
                    }
                }
                two_lines(ui, tile.right() + 10.0, cy, right, &format!("@{}", row.name), &row.line, fg, p.muted_fg);
                // its status after the @name (ouvindo · N%, desligado…), muted, where it fits: the % is here, not on the
                // line under it
                let at = tile.right() + 10.0 + ui.painter().layout_no_wrap(format!("@{}", row.name), FontId::proportional(14.0), fg).size().x + 8.0;
                if at < right - 30.0 {
                    let mut job = egui::text::LayoutJob::simple_singleline(row_status(row), FontId::proportional(12.0), p.muted_fg);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(right - at);
                    let g = ui.fonts_mut(|f| f.layout_job(job));
                    ui.painter().galley(pos2(at, cy - 8.0 - g.size().y / 2.0 + 1.0), g, p.muted_fg);
                }
                if let Some(n) = ctx {
                    crate::people::meter(ui.painter(), Rect::from_min_max(pos2(tile.right() + 10.0, r.bottom() - 7.0), pos2(sw.right(), r.bottom() - 3.0)), n, p);
                }
                if let (Some(a), true) = (u, hot) {
                    self.agent_card(ui.ctx(), r, a, tr("você"), p);
                }
                crate::people::switch(ui.painter(), sw, row.on, writes, p);
                let b = ui.interact(sw, egui::Id::new(("agent_switch", &row.id)), if writes { Sense::click() } else { Sense::hover() });
                if i == 0 {
                    self.hits.insert("agent_switch".into(), sw);
                }
                if b.ds_tooltip(crate::i18n::trf("{name} nesta sala", &[("name", &format!("@{}", row.name))])).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    switched = Some((row.key, row.id.clone(), !row.on));
                }
            }
            if self.add_row(ui, w, tr(if team { "Conectar agent" } else { "Adicionar agent" }), p) {
                return;
            }
        }
        if !empty {
            if !personas && machines.len() > 1 {
                title(ui, tr("Ouvindo nesta sala"));
            }
            for m in &machines {
                let (r, resp) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
                if resp.hovered() {
                    ui.painter().rect_filled(r, radius::MD, p.accent);
                }
                let on = m["on"] == true;
                let tile = Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), Vec2::splat(32.0));
                let fade = |c: Color32| if on { c } else { theme::mix(p.popover, c, 0.5) };
                ui.painter().rect_filled(tile, radius::MD, fade(p.muted));
                icons::paint(ui.painter(), tile, Icon::Cloud, 16.0, fade(p.foreground));
                dot(ui.painter(), tile, if m["online"] == true { p.brand } else { p.muted_fg }, p);
                let sub = if !on {
                    tr("desligado nesta sala")
                } else if m["online"] != true {
                    tr("pausado")
                } else {
                    tr("online")
                };
                let sw = Rect::from_min_size(pos2(r.right() - 8.0 - 32.0, r.center().y - 9.0), vec2(32.0, 18.0));
                two_lines(ui, tile.right() + 10.0, r.center().y, sw.left() - 8.0, &machine_name(m["name"].as_str().unwrap_or("")), sub, if on { p.foreground } else { p.muted_fg }, p.muted_fg);
                crate::people::switch(ui.painter(), sw, on, writes, p);
                let b = ui.interact(sw, egui::Id::new(("machine_switch", s(&m["id"]))), if writes { Sense::click() } else { Sense::hover() });
                if b.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    switched = Some(("machine", s(&m["id"]), !on));
                }
            }
        }
        // no agent of yours: the row to the dialog, under the sandboxes ("Conectar outro") or alone
        if !personas && self.add_row(ui, w, tr(if empty { "Conectar agent" } else { "Conectar outro" }), p) {
            return;
        }
        if let Some((key, id, on)) = switched {
            self.deliver(room, key, &id, on);
        }
        if let Some(id) = removed {
            self.remove(room, &id);
        }
    }

    /// The list's last row: + and its label; a click opens "Conectar agent" (true: the caller stops drawing).
    fn add_row(&mut self, ui: &mut egui::Ui, w: f32, label: &str, p: &Palette) -> bool {
        let (r, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
        let hot = resp.hovered();
        if hot {
            ui.painter().rect_filled(r, radius::MD, p.accent);
        }
        let c = if hot { p.foreground } else { p.muted_fg };
        icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), Vec2::splat(16.0)), Icon::Plus, 16.0, c);
        ui.painter().text(pos2(r.left() + 50.0, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), c);
        self.hits.insert("agent_add".into(), r);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.open_wizard();
            return true;
        }
        false
    }

    /// A switch: shown at once, then the room's agents are read again (an error reads them again too, which puts it back).
    fn deliver(&mut self, room: &str, key: &'static str, id: &str, on: bool) {
        if let Some((r, v)) = self.nav.agents.as_mut().filter(|(r, _)| r == room) {
            let _ = r;
            for list in ["callable", "mine", "personas", "machines"] {
                if let Some(a) = v[list].as_array_mut() {
                    for x in a.iter_mut().filter(|x| x["id"] == id) {
                        x["on"] = json!(on);
                        if !on {
                            x["listening"] = json!(false);
                        }
                    }
                }
            }
        }
        let (rid, target) = (room.to_string(), id.to_string());
        self.person_write("delivery", format!("{room} {key} {id} {on}"), move |pe| {
            pe.api_post(&format!("/api/books/{rid}/delivery"), json!({"on": on, key: target}))
        });
    }

    /// Remove one of your agents from the room (src/agentAdmin.ts removeAgent): its row leaves at once, its runner closes
    /// its terminal; then the room's agents are read again (an error reads them again too, which puts it back).
    fn remove(&mut self, room: &str, id: &str) {
        if let Some((_, v)) = self.nav.agents.as_mut().filter(|(r, _)| r == room) {
            for list in ["callable", "mine", "personas"] {
                if let Some(a) = v[list].as_array_mut() {
                    a.retain(|x| x["id"] != id);
                }
            }
        }
        let (rid, aid) = (room.to_string(), id.to_string());
        self.person_write("agent_remove", format!("{room} {id}"), move |pe| pe.api_delete(&format!("/api/books/{rid}/room-agents/{aid}")));
    }

    /// "Conectar agent" (the web's AgentAddWizard): opens the dialog on its three ways, over a closed popover.
    pub(crate) fn open_wizard(&mut self) {
        self.picker.open = false;
        self.picker.team = false;
        self.picker.wizard = Some(Wizard::default());
    }

    /// The dialog, once a frame while it is open (a modal over the window). `DECO_ADD_AGENT=1|2` holds it open at that
    /// step (2: the first agent of the first computer that has one picked; `other`, the old third step, is 1), for
    /// screenshots and the bench.
    pub(crate) fn add_wizard(&mut self, ctx: &egui::Context, p: &Palette) {
        let hold = std::env::var("DECO_ADD_AGENT").ok();
        let Some(room) = self.room_id.clone() else { return };
        if hold.is_some() && self.picker.wizard.is_none() {
            self.picker.wizard = Some(Wizard::default());
        }
        let Some(mut w) = self.picker.wizard.take() else { return };
        let me = self.me.clone();
        let v = self.nav.agents.as_ref().filter(|(r, _)| *r == room).map(|(_, v)| v.clone()).unwrap_or(Value::Null);
        let cards = cards(&v);
        let taken: Vec<String> = rows(&v, &me).into_iter().map(|r| r.name).collect();
        if hold.as_deref() == Some("2")
            && w.step == Step::Pick
            && let Some((m, k)) = cards.iter().find_map(|c| c.agents.iter().find(|a| a.ok).map(|a| (c.id.clone(), a.kind)))
        {
            w.choose(m, k, &taken);
        }
        let width = (ctx.content_rect().width() - 32.0 - 48.0).clamp(240.0, 464.0);
        let mut close = false;
        let mut add = false;
        let mut way: Option<&'static str> = None;
        let busy = self.nav.busy;
        let copied = self.picker.copied.filter(|(_, t)| t.elapsed() < Duration::from_millis(1500)).map(|(k, _)| k);
        let origin = crate::jobs::origin();
        let setup = setup_command(&origin);
        let copy_label = |k: &str| if copied == Some(k) { format!("✓ {}", tr("Copiado")) } else { tr("Copiar").to_string() };
        // AgentAddWizard: the DS Dialog (glass, scrim, ✕)
        let modal = crate::ds::dialog::Dialog::new("add_agent").width(width + 2.0 * crate::ds::dialog::PAD).show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            // the name step: ‹ back to the three ways
            if w.step == Step::Name {
                let (row, _) = ui.allocate_exact_size(vec2(width - 36.0, 28.0), Sense::hover());
                let b = Rect::from_center_size(pos2(row.left() + 8.0, row.center().y), Vec2::splat(28.0));
                let r = ui.interact(b, egui::Id::new("add_agent_back"), Sense::click()).ds_tooltip(tr("Voltar")).on_hover_cursor(egui::CursorIcon::PointingHand);
                if r.hovered() {
                    ui.painter().circle_filled(b.center(), 14.0, p.accent);
                }
                icons::paint(ui.painter(), b, Icon::ChevronLeft, 16.0, p.muted_fg);
                if r.clicked() {
                    w.back();
                }
                ui.add_space(18.0);
            }
            let heading = |ui: &mut egui::Ui, title: &str, desc: &str| {
                ui.add(egui::Label::new(egui::RichText::new(title).size(22.0).color(p.foreground)).wrap());
                ui.add_space(6.0);
                ui.add(egui::Label::new(egui::RichText::new(desc).size(12.0).color(p.muted_fg)).wrap());
                ui.add_space(16.0);
            };
            match w.step {
                Step::Pick => {
                    heading(ui, tr("Conectar agent"), tr("Ele ouve esta sala e responde quando alguém chama."));
                    // 1. No seu computador: its computers (a click picks the agent → the name), the setup command, the .msi
                    way_frame(p).show(ui, |ui| {
                        let iw = width - 28.0;
                        ui.set_width(iw);
                        ui.spacing_mut().item_spacing = vec2(0.0, 8.0);
                        way_head(ui, iw, Icon::Laptop, tr("No seu computador"), tr("Pelo app deco.chat ou por um comando no terminal."), None, p);
                        for c in &cards {
                            if let Some(k) = computer_row(ui, c, iw, w.open.as_deref() == Some(c.id.as_str()), p) {
                                match k {
                                    Pick::Kind(k) => w.choose(c.id.clone(), k, &taken),
                                    Pick::Toggle => w.open = if w.open.as_deref() == Some(c.id.as_str()) { None } else { Some(c.id.clone()) },
                                }
                            }
                        }
                        if command_box(ui, iw, &setup, &copy_label("setup"), "add_agent_setup", p) {
                            way = Some("computer");
                        }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.label(egui::RichText::new(tr("Outro computador? Rode o comando nele.")).size(12.0).color(p.muted_fg));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let l = ui.add(egui::Label::new(egui::RichText::new(tr("Windows: baixar .msi")).size(12.0).color(p.muted_fg).underline()).sense(Sense::click()));
                                self.hits.insert("add_agent_msi".into(), l.rect);
                                if l.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    way = Some("msi");
                                }
                            });
                        });
                    });
                    ui.add_space(10.0);
                    // 2. Na nuvem · 3. Numa sessão aberta: one line and a button each
                    let prompt = if copied == Some("prompt") { format!("✓ {}", tr("Copiado")) } else { tr("Copiar prompt").to_string() };
                    for (key, icon, title, line, button) in [
                        ("sandbox", Icon::Cloud, tr("Na nuvem"), tr("Uma máquina por sala, ~US$0,13/h."), tr("Configurar").to_string()),
                        ("once", Icon::Copy, tr("Numa sessão aberta"), tr("Cole num Claude Code já aberto."), prompt),
                    ] {
                        way_frame(p).show(ui, |ui| {
                            let iw = width - 28.0;
                            ui.set_width(iw);
                            if let Some(b) = way_head(ui, iw, icon, title, line, Some(&button), p) {
                                self.hits.insert(format!("add_agent_{key}"), b.rect);
                                if b.clicked() {
                                    way = Some(key);
                                }
                            }
                        });
                        ui.add_space(10.0);
                    }
                }
                Step::Name => {
                    heading(ui, tr("Dê um nome"), tr("É o @ dele em todas as salas. Ele já começa ligado nesta sala."));
                    let picked = cards.iter().find(|c| c.id == w.machine);
                    let version = picked.and_then(|c| c.agents.iter().find(|a| a.kind == w.kind)).and_then(|a| a.version.clone()).filter(|v| !v.is_empty());
                    // the chip: the agent, its version · the computer
                    let (chip, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
                    ui.painter().rect_filled(chip, radius::CONTROL, p.muted);
                    let cy = chip.center().y;
                    logo(ui.painter(), Rect::from_center_size(pos2(chip.left() + 22.0, cy), Vec2::splat(24.0)), &w.kind, false, p);
                    let mut x = chip.left() + 42.0;
                    let put = |ui: &egui::Ui, x: &mut f32, t: &str, font: FontId, c: Color32| {
                        let g = ui.painter().layout_no_wrap(t.into(), font, c);
                        let wd = g.size().x;
                        ui.painter().galley(pos2(*x, cy - g.size().y / 2.0), g, c);
                        *x += wd + 8.0;
                    };
                    put(ui, &mut x, kind_name(&w.kind), crate::md::semibold(13.0), p.foreground);
                    if let Some(v) = &version {
                        put(ui, &mut x, &format!("v{v}"), FontId::proportional(13.0), p.muted_fg);
                    }
                    put(ui, &mut x, "·", FontId::proportional(13.0), p.muted_fg);
                    icons::paint(ui.painter(), Rect::from_center_size(pos2(x + 8.0, cy), Vec2::splat(16.0)), Icon::Laptop, 16.0, p.foreground);
                    x += 24.0;
                    put(ui, &mut x, picked.map_or("", |c| c.name.as_str()), crate::md::semibold(13.0), p.foreground);
                    ui.add_space(16.0);
                    ui.label(egui::RichText::new(tr("Nome")).size(12.0).color(p.muted_fg));
                    ui.add_space(6.0);
                    let id = egui::Id::new("add_agent_name");
                    let field = egui::TextEdit::singleline(&mut w.name)
                        .id(id)
                        .desired_width(width)
                        .margin(egui::Margin { left: 28, right: 10, top: 8, bottom: 8 })
                        .font(FontId::proportional(14.0));
                    let resp = ui.add(field);
                    ui.painter().text(pos2(resp.rect.left() + 12.0, resp.rect.center().y), Align2::LEFT_CENTER, "@", FontId::proportional(14.0), p.muted_fg);
                    if std::mem::take(&mut w.focus) {
                        resp.request_focus();
                        if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) {
                            let end = egui::text::CCursor::new(w.name.chars().count());
                            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
                            st.store(ui.ctx(), id);
                        }
                    }
                    add |= resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(tr("Use letras minúsculas, números e -.")).size(12.0).color(p.muted_fg));
                    if let Some(e) = &w.error {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(e).size(12.0).color(p.destructive));
                    }
                    ui.add_space(16.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let ready = !busy && !w.name.trim().is_empty();
                        let b = ui.add_enabled_ui(ready, |ui| crate::panels::button(ui, if busy { tr("Adicionando…") } else { tr("Adicionar") }, true, p)).inner;
                        self.hits.insert("add_agent_save".into(), b.rect);
                        add |= b.clicked();
                        if ghost(ui, tr("Voltar"), p).clicked() {
                            w.back();
                        }
                    });
                }
            }
        });
        self.hits.insert("add_agent".into(), modal.rect);
        if modal.close {
            close = true;
        }
        if let Some(key) = way {
            self.connect_way(ctx, key, &room);
        }
        if add {
            let wanted = w.name.trim().trim_start_matches('@').to_string();
            if !wanted.is_empty() && !w.machine.is_empty() && !busy {
                w.error = None;
                let body = json!({"machine": w.machine, "kind": w.kind, "name": wanted});
                let rid = room.clone();
                self.person_write("persona", format!("{room} {body}"), move |pe| pe.api_post(&format!("/api/books/{rid}/room-agents"), body));
            }
        }
        if !close || hold.is_some() {
            self.picker.wizard = Some(w);
        }
    }

    /// One of the dialog's ways: copy the setup command, download the Windows installer, open the cloud settings in the
    /// browser, copy the connect prompt.
    fn connect_way(&mut self, ctx: &egui::Context, key: &str, room: &str) {
        let origin = crate::jobs::origin();
        match key {
            "computer" => {
                ctx.copy_text(setup_command(&origin));
                self.picker.copied = Some(("setup", Instant::now()));
            }
            "msi" => {
                let _ = crate::open_url(MSI);
            }
            "sandbox" => {
                let _ = crate::open_url(&format!("{origin}/settings?room={room}#cloud"));
            }
            _ => {
                ctx.copy_text(connect_prompt(&origin, room));
                self.picker.copied = Some(("prompt", Instant::now()));
            }
        }
    }

    /// A write of the picker came back (panels.rs's job loop): read the room's agents again; a new agent closes the form,
    /// an error shows in it (the web's words for 409 and 400).
    pub(crate) fn picker_wrote(&mut self, kind: &str, err: Option<&str>) {
        self.nav.agents_for = None;
        if kind != "persona" {
            return;
        }
        match err {
            None => {
                // added: the dialog closes and your list shows it (the web opens its accordion)
                if self.picker.wizard.take().is_some() {
                    self.picker.open = true;
                }
            }
            Some(e) => {
                // "Ligar como @nome" in the Inbox's "Seus agents" (smart_inbox.rs): no wizard to say it
                if self.picker.wizard.is_none() {
                    self.smart.ligar_failed = true;
                }
                if let Some(a) = self.picker.wizard.as_mut() {
                    a.error = Some(
                        if e.contains("already") {
                            tr("Você já tem um agent com esse nome.")
                        } else if e.contains("lowercase") {
                            tr("Use letras minúsculas, números e -.")
                        } else {
                            tr("Não deu certo. Tente de novo.")
                        }
                        .into(),
                    );
                }
            }
        }
    }
}

/// The setup command "No seu computador" copies (setup.sh installs the app and its CLI on a Mac or Linux).
fn setup_command(origin: &str) -> String {
    format!("curl -fsSL {origin}/setup.sh | sh")
}

/// "Windows: baixar .msi": the newest release's installer (release.yml names it so).
const MSI: &str = "https://github.com/decocms/chat-desktop/releases/latest/download/deco.chat-windows-x86_64.msi";

/// The web's connectPrompt: what "Numa sessão aberta" copies.
fn connect_prompt(origin: &str, room: &str) -> String {
    format!("Read {origin}/llms.txt and set up deco.chat for this project. Room: {origin}/b/{room}")
}

#[derive(Default, Debug, PartialEq, Clone, Copy)]
pub enum Step {
    /// "Conectar agent": the three ways (your computers, the cloud, an open session).
    #[default]
    Pick,
    /// The name of the agent picked on a computer, filled with the next free one.
    Name,
}

/// "Conectar agent" (web agents/AgentAddWizard.svelte): the ways, then the name.
#[derive(Default)]
pub struct Wizard {
    pub step: Step,
    /// The computer whose agents are unfolded (one with more than one agent to pick).
    open: Option<String>,
    machine: String,
    kind: String,
    name: String,
    /// Step 2 just opened: focus the name with it selected.
    focus: bool,
    pub error: Option<String>,
}

impl Wizard {
    fn choose(&mut self, machine: String, kind: &str, taken: &[String]) {
        self.machine = machine;
        self.kind = kind.into();
        self.name = free_name(kind, taken);
        self.error = None;
        self.focus = true;
        self.step = Step::Name;
    }
    fn back(&mut self) {
        self.error = None;
        self.step = Step::Pick;
    }
}

/// An agent a computer offers in step 1.
#[derive(Debug, PartialEq)]
pub struct Offer {
    pub kind: &'static str,
    /// Its version ("" when the app does not say), None when it is not installed.
    pub version: Option<String>,
    pub ok: bool,
}

/// A computer's card in step 1 (web agents/wizard.ts `wizardCards`).
#[derive(Debug, PartialEq)]
pub struct Card {
    pub id: String,
    pub name: String,
    pub online: bool,
    pub seen_at: Option<i64>,
    /// "ready", "offline" (the app is not running there) or "empty" (no agent the runner opens is installed).
    pub state: &'static str,
    pub agents: Vec<Offer>,
    /// An older app that does not send its installed agents: Claude is assumed, with a note to update.
    pub old_app: bool,
}

/// One card per computer (no cloud sandboxes), the usable ones first, each group in the server's order.
pub fn cards(v: &Value) -> Vec<Card> {
    let mut out: Vec<Card> = v["machines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["kind"] != "sandbox")
        .map(|m| {
            let online = m["online"] == true;
            let kinds = m["kinds"].as_object();
            let agents: Vec<Offer> = RUNS
                .iter()
                .map(|&kind| {
                    let version = match kinds {
                        None => (kind == "claude").then(String::new),
                        Some(k) => k.get(kind).and_then(Value::as_str).map(String::from),
                    };
                    Offer { kind, ok: online && version.is_some(), version }
                })
                .collect();
            let state = if !online { "offline" } else if agents.iter().any(|a| a.ok) { "ready" } else { "empty" };
            Card { id: s(&m["id"]), name: machine_name(m["name"].as_str().unwrap_or("")), online, seen_at: m["seen_at"].as_f64().map(|t| t as i64), state, agents, old_app: kinds.is_none() }
        })
        .collect();
    out.sort_by_key(|c| c.state != "ready");
    out
}

/// What a click on a computer's row asks: that agent (its only one, or one of its unfolded rows), or to fold / unfold
/// a computer with more than one.
enum Pick {
    Kind(&'static str),
    Toggle,
}

/// What a computer's row says beside its name: the agents it can open ("Claude Code · Codex"), else why none.
pub fn computer_line(c: &Card) -> String {
    match c.state {
        "offline" => c.seen_at.map_or_else(|| tr("offline").to_string(), |t| format!("{} · {}", tr("offline"), crate::i18n::trf("visto {ago}", &[("ago", &crate::live_ui::ago(t))]))),
        "empty" => tr("nenhum agent instalado").into(),
        _ => c.agents.iter().filter(|a| a.ok).map(|a| kind_name(a.kind)).collect::<Vec<_>>().join(" · "),
    }
}

/// One computer in "No seu computador" (bg-muted, rounded 10, 40 high): laptop + online dot, its name, its agents, ›.
/// One agent: a click picks it. More: a click unfolds a row per agent under it. Offline or none: not clickable, faded.
fn computer_row(ui: &mut egui::Ui, c: &Card, w: f32, open: bool, p: &Palette) -> Option<Pick> {
    let ready: Vec<&Offer> = c.agents.iter().filter(|a| a.ok).collect();
    let usable = !ready.is_empty();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 40.0), if usable { Sense::click() } else { Sense::hover() });
    let fade = |col: Color32| if usable { col } else { theme::mix(p.muted, col, 0.55) };
    ui.painter().rect_filled(r, radius::CONTROL, if usable && resp.hovered() { p.accent } else { p.muted });
    let icon = Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), Vec2::splat(16.0));
    icons::paint(ui.painter(), icon, Icon::Laptop, 16.0, fade(p.muted_fg));
    let at = icon.right_bottom() + vec2(1.0, 0.0);
    ui.painter().circle_filled(at, 5.0, p.muted);
    ui.painter().circle_filled(at, 3.5, if c.online { p.brand } else { p.muted_fg });
    let x = icon.right() + 10.0;
    let right = r.right() - if usable { 34.0 } else { 12.0 };
    // the name keeps at least half the row; the agents' line takes what is left, cut with …
    let line = computer_line(c);
    let lw = ui.painter().layout_no_wrap(line.clone(), FontId::proportional(12.0), p.muted_fg).size().x;
    let mut job = egui::text::LayoutJob::simple_singleline(c.name.clone(), crate::md::semibold(13.0), fade(p.foreground));
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - x - lw - 10.0).max((right - x) / 2.0));
    let gn = ui.fonts_mut(|f| f.layout_job(job));
    let nw = gn.size().x;
    ui.painter().galley(pos2(x, r.center().y - gn.size().y / 2.0), gn, p.foreground);
    let mut job = egui::text::LayoutJob::simple_singleline(line, FontId::proportional(12.0), p.muted_fg);
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - x - nw - 10.0).max(10.0));
    let gs = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(pos2(x + nw + 10.0, r.center().y - gs.size().y / 2.0), gs, p.muted_fg);
    if usable {
        let chev = if open { Icon::ChevronDown } else { Icon::ChevronRight };
        icons::paint(ui.painter(), Rect::from_center_size(pos2(r.right() - 18.0, r.center().y), Vec2::splat(16.0)), chev, 16.0, p.muted_fg);
    }
    let mut out = None;
    if resp.on_hover_cursor(if usable { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default }).clicked() && usable {
        out = Some(if ready.len() == 1 { Pick::Kind(ready[0].kind) } else { Pick::Toggle });
    }
    if open && ready.len() > 1 {
        for a in ready {
            let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(r, radius::CONTROL, p.accent);
            }
            logo(ui.painter(), Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), Vec2::splat(22.0)), a.kind, false, p);
            ui.painter().text(pos2(r.left() + 40.0, r.center().y), Align2::LEFT_CENTER, kind_name(a.kind), FontId::proportional(13.0), p.foreground);
            let v = a.version.as_deref().filter(|v| !v.is_empty()).map(|v| format!("v{v}")).unwrap_or_default();
            ui.painter().text(pos2(r.right() - 34.0, r.center().y), Align2::RIGHT_CENTER, v, FontId::proportional(12.0), p.muted_fg);
            icons::paint(ui.painter(), Rect::from_center_size(pos2(r.right() - 18.0, r.center().y), Vec2::splat(16.0)), Icon::ChevronRight, 16.0, p.muted_fg);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                out = Some(Pick::Kind(a.kind));
            }
        }
    }
    out
}

/// A way's card (the mock's `.way`: bg-card, rounded 16, p-3.5).
fn way_frame(p: &Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, theme::mix(p.popover, p.foreground, 0.14)))
        .corner_radius(radius::SURFACE)
        .inner_margin(14.0)
        .shadow(egui::epaint::Shadow { offset: [0, 1], blur: 3, spread: 0, color: Color32::from_black_alpha(14) })
}

/// A way's head: its icon tile (32, bg-muted), its title over its one line, and its button on the right (the response).
fn way_head(ui: &mut egui::Ui, w: f32, icon: Icon, title: &str, line: &str, button: Option<&str>, p: &Palette) -> Option<egui::Response> {
    let bw = button.map_or(0.0, |b| ui.painter().layout_no_wrap(b.into(), crate::md::semibold(13.0), p.foreground).size().x + 24.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
    let tile = Rect::from_min_size(pos2(r.left(), r.center().y - 16.0), Vec2::splat(32.0));
    ui.painter().rect_filled(tile, 9.0, p.muted);
    icons::paint(ui.painter(), tile, icon, 16.0, p.foreground);
    let right = r.right() - if button.is_some() { bw + 10.0 } else { 0.0 };
    for (t, font, c, y) in [(title, crate::md::semibold(14.0), p.foreground, r.center().y - 9.0), (line, FontId::proportional(12.0), p.muted_fg, r.center().y + 9.0)] {
        let mut job = egui::text::LayoutJob::simple_singleline(t.into(), font, c);
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - tile.right() - 12.0).max(20.0));
        let g = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().galley(pos2(tile.right() + 12.0, y - g.size().y / 2.0), g, c);
    }
    let label = button?;
    let b = Rect::from_min_max(pos2(r.right() - bw, r.center().y - 15.0), pos2(r.right(), r.center().y + 15.0));
    let resp = ui.interact(b, egui::Id::new(("way", title)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.painter().rect_filled(b, 15.0, if resp.hovered() { p.accent } else { p.secondary });
    ui.painter().text(b.center(), Align2::CENTER_CENTER, label, crate::md::semibold(13.0), p.foreground);
    Some(resp)
}

/// A command in a muted box (monospace, cut with …) with its copy button on the right; true on the button's click.
fn command_box(ui: &mut egui::Ui, w: f32, cmd: &str, label: &str, hit: &str, p: &Palette) -> bool {
    let (r, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
    ui.painter().rect_filled(r, radius::CONTROL, p.muted);
    let g = ui.painter().layout_no_wrap(label.into(), crate::md::semibold(13.0), p.foreground);
    let b = Rect::from_min_max(pos2(r.right() - 5.0 - g.size().x - 36.0, r.top() + 6.0), pos2(r.right() - 5.0, r.bottom() - 6.0));
    let resp = ui.interact(b, egui::Id::new(("command_copy", hit)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.painter().rect(b, 14.0, if resp.hovered() { p.accent } else { p.card }, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    icons::paint(ui.painter(), Rect::from_center_size(pos2(b.left() + 17.0, b.center().y), Vec2::splat(14.0)), Icon::Copy, 14.0, p.foreground);
    ui.painter().galley(pos2(b.left() + 29.0, b.center().y - g.size().y / 2.0), g, p.foreground);
    let mut job = egui::text::LayoutJob::simple_singleline(cmd.into(), FontId::monospace(12.0), p.foreground);
    job.wrap = egui::text::TextWrapping::truncate_at_width((b.left() - r.left() - 20.0).max(20.0));
    let gc = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(pos2(r.left() + 12.0, r.center().y - gc.size().y / 2.0), gc, p.foreground);
    resp.clicked()
}

/// A ghost button (text only, accent on hover).
fn ghost(ui: &mut egui::Ui, label: &str, p: &Palette) -> egui::Response {
    let g = ui.painter().layout_no_wrap(label.into(), crate::md::semibold(13.0), p.foreground);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 24.0, 32.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, radius::MD, p.accent);
    }
    ui.painter().galley(r.center() - g.size() / 2.0, g, p.foreground);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A rounded rectangle's outline, dashed (the web's `border-dashed`): Equipe's "Conectar agent" box.
pub(crate) fn dashed_round(painter: &egui::Painter, r: Rect, radius: f32, stroke: Stroke) {
    let mut pts = vec![];
    for (cx, cy, a0) in [(r.right() - radius, r.top() + radius, -90.0f32), (r.right() - radius, r.bottom() - radius, 0.0), (r.left() + radius, r.bottom() - radius, 90.0), (r.left() + radius, r.top() + radius, 180.0)] {
        for i in 0..=8 {
            let a = (a0 + i as f32 * 90.0 / 8.0).to_radians();
            pts.push(pos2(cx + radius * a.cos(), cy + radius * a.sin()));
        }
    }
    pts.push(pts[0]);
    painter.extend(egui::Shape::dashed_line(&pts, stroke, 4.0, 3.0));
}

/// The web's agentQueue + agentMark "busy": a message of yours (48 h, text, not an agent's) that one of your agents is
/// doing (a `doing` ack and no done / idle / dismissed one).
pub fn busy(room: &crate::api::Room, me: &str, now_ms: i64) -> bool {
    let Some(live) = room.live.as_ref() else { return false };
    room.messages.iter().any(|m| {
        let ts = chrono::DateTime::parse_from_rfc3339(&m.at).map_or(0, |t| t.timestamp_millis());
        if m.by_agent || m.text.is_empty() || crate::person(&m.from).1 != me || ts < now_ms - 48 * 3_600_000 {
            return false;
        }
        let acks: Vec<&str> = live.acks.iter().filter(|a| a.msg_id == m.id && a.email == me).map(|a| a.status.as_str()).collect();
        acks.contains(&"doing") && !acks.iter().any(|s| matches!(*s, "done" | "idle" | "dismissed" | "blocked"))
    })
}

/// Equipe's amber marks: whose agent is doing a line now. (owner email, the agent's @name when its ack says it) for every
/// ack of a recent line (48 h, text, not an agent's) that says `doing` and no done / idle / dismissed / blocked from the
/// same agent; `busy` is the same rule for your own lines and agents.
pub fn working(room: &crate::api::Room, now_ms: i64) -> Vec<(String, Option<String>)> {
    let Some(live) = room.live.as_ref() else { return vec![] };
    let mut out: Vec<(String, Option<String>)> = vec![];
    for m in &room.messages {
        let ts = chrono::DateTime::parse_from_rfc3339(&m.at).map_or(0, |t| t.timestamp_millis());
        if m.by_agent || m.text.is_empty() || ts < now_ms - 48 * 3_600_000 {
            continue;
        }
        let acks: Vec<&crate::live::Ack> = live.acks.iter().filter(|a| a.msg_id == m.id && !a.email.is_empty()).collect();
        for a in acks.iter().filter(|a| a.status == "doing") {
            let same = |b: &&&crate::live::Ack| b.email == a.email && b.agent == a.agent && b.name == a.name;
            let ended = acks.iter().filter(same).any(|b| matches!(b.status.as_str(), "done" | "idle" | "dismissed" | "blocked"));
            let who = (a.email.to_lowercase(), a.name.clone().filter(|n| !n.is_empty()));
            if !ended && !out.contains(&who) {
                out.push(who);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_and_foot() {
        let v = json!({
            "machines": [{"id": "m1", "name": "avatar", "kind": "herdr", "online": true, "on": true}],
            "personas": [{"id": "p1", "name": "claude", "kind": "claude", "machine": "m1", "machine_name": "avatar", "online": true, "on": true, "listening": true}],
            "callable": [{"id": "p1", "name": "claude", "email": "a@x", "source": "agent", "kind": "claude", "process": "s1", "on": true, "listening": true, "context": {"tokens": 56000, "window": 200000}}],
            "agents": [],
        });
        let r = rows(&v, "a@x");
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].name.as_str(), r[0].line.as_str(), r[0].key), ("claude", "Claude Code · avatar", "agent"));
        let p = theme::LIGHT;
        assert_eq!(foot(Some(&v), "a@x", false, &p).0, format!("{} · 28%", tr("ouvindo")));
        assert_eq!(foot(Some(&v), "a@x", true, &p).0, tr("trabalhando"));
        let mut off = v.clone();
        off["callable"][0]["on"] = json!(false);
        off["callable"][0]["listening"] = json!(false);
        assert_eq!(foot(Some(&off), "a@x", false, &p).0, tr("desligado nesta sala"));
        assert_eq!(foot(Some(&json!({"machines": [], "agents": []})), "a@x", false, &p).1, None);
        // The server since 1.10.10 sends `mine`, not `personas`.
        let mut now = v.clone();
        now["mine"] = now["personas"].take();
        now.as_object_mut().unwrap().remove("personas");
        assert_eq!(rows(&now, "a@x")[0].line, "Claude Code · avatar");
        assert_eq!(foot(Some(&now), "a@x", false, &p).0, format!("{} · 28%", tr("ouvindo")));
        assert_eq!(free_name("claude", &["claude".into()]), "claude-2");
        // the status after the @name (Equipe's popover and the foot's): ouvindo · 28%, desligado
        assert_eq!(row_status(&r[0]), format!("{} · 28%", tr("ouvindo")));
        assert_eq!(row_status(&rows(&off, "a@x")[0]), tr("desligado"));
        // its dot: green listening, gray when off here even on an online computer (it was amber)
        assert_eq!(row_dot(&r[0], &p), p.brand);
        assert_eq!(row_dot(&rows(&off, "a@x")[0], &p), p.muted_fg);
        assert_eq!(machine_name("192.168.0.4"), tr("Computador"));
    }

    /// AgentFoot since chat #587: computers are never in the popover (a stale offline record of the same computer showed
    /// twice), only your agents and sandboxes; no agent and no sandbox = empty, the foot's "Conectar".
    #[test]
    fn popover_lists_no_computers() {
        let p = theme::LIGHT;
        let v = json!({"machines": [
            {"id": "m1", "name": "avatar", "kind": "herdr", "online": true, "on": true},
            {"id": "m2", "name": "avatar", "kind": "herdr", "online": false, "on": true},
        ], "agents": []});
        assert!(listed(&v).is_empty());
        assert!(empty(&v, "a@x"));
        assert_eq!(foot(Some(&v), "a@x", false, &p), (tr("não conectado").into(), None));
        let mut sb = v.clone();
        sb["machines"].as_array_mut().unwrap().push(json!({"id": "s1", "name": "nuvem", "kind": "sandbox", "online": false, "on": true}));
        assert_eq!(listed(&sb).len(), 1);
        assert!(!empty(&sb, "a@x"));
        assert_eq!(foot(Some(&sb), "a@x", false, &p).0, tr("pausado"));
    }

    /// Equipe's amber marks: an ack `doing` on a recent line, until that agent says done (or idle, dismissed, blocked).
    #[test]
    fn working_reads_doing_acks() {
        let now = chrono::Utc::now();
        let at = |mins: i64| (now - chrono::Duration::minutes(mins)).to_rfc3339();
        let ack = |id: i64, email: &str, name: Option<&str>, status: &str| crate::live::Ack { msg_id: id, email: email.into(), name: name.map(String::from), status: status.into(), ..Default::default() };
        let msg = |id: i64, mins: i64| crate::api::Message { id, at: at(mins), from: "ana@x.test".into(), text: "oi".into(), ..Default::default() };
        let mut room = crate::api::Room { messages: vec![msg(1, 5), msg(2, 5), msg(3, 60 * 72)], ..Default::default() };
        room.live = Some(crate::live::Extra {
            acks: vec![
                ack(1, "Caio@x.test", Some("claude"), "doing"),
                ack(2, "bia@x.test", Some("claude"), "doing"),
                ack(2, "bia@x.test", Some("claude"), "done"),
                ack(3, "edu@x.test", None, "doing"),
            ],
            ..Default::default()
        });
        // Bia's is done, Edu's line is three days old: only Caio's Claude works
        assert_eq!(working(&room, now.timestamp_millis()), [("caio@x.test".to_string(), Some("claude".to_string()))]);
        assert!(working(&crate::api::Room::default(), now.timestamp_millis()).is_empty());
    }

    /// "Conectar agent"'s computer rows: the agents a computer can open beside its name, else why none.
    #[test]
    fn computer_rows_say_their_agents() {
        let v = json!({"machines": [
            {"id": "avatar", "name": "avatar", "kind": "herdr", "online": true, "kinds": {"claude": "2.1.334", "codex": "0.171.0"}},
            {"id": "none", "name": "mini", "kind": "herdr", "online": true, "kinds": {"agy": "1.0"}},
            {"id": "off", "name": "macbook", "kind": "herdr", "online": false, "kinds": {"claude": "2.1.334"}},
        ]});
        let c = cards(&v);
        assert_eq!(computer_line(&c[0]), "Claude Code · Codex");
        assert_eq!(computer_line(&c[1]), tr("nenhum agent instalado"));
        assert_eq!(computer_line(&c[2]), tr("offline"));
        assert_eq!(setup_command("https://o.test"), "curl -fsSL https://o.test/setup.sh | sh");
        assert!(MSI.ends_with("/deco.chat-windows-x86_64.msi"), "the name release.yml gives the installer");
    }

    /// "Conectar agent", as the web's wizardCards (scripts/agents.test.ts): one card per computer, no sandboxes,
    /// the usable ones first; versions per kind; offline, empty and an older app's card.
    #[test]
    fn wizard_cards() {
        let v = json!({"machines": [
            {"id": "off", "name": "macbook", "kind": "herdr", "online": false, "seen_at": 1_700_000_000_000i64, "kinds": {"claude": "2.1.334"}},
            {"id": "sb", "name": "sandbox", "kind": "sandbox", "online": true},
            {"id": "none", "name": "192.168.0.4", "kind": "herdr-app", "online": true, "kinds": {"agy": "1.0"}},
            {"id": "avatar", "name": "avatar", "kind": "herdr", "online": true, "kinds": {"claude": "2.1.334", "codex": "0.171.0"}},
            {"id": "old", "name": "old", "kind": "herdr", "online": true},
        ]});
        let c = cards(&v);
        let ids: Vec<(&str, &str)> = c.iter().map(|c| (c.id.as_str(), c.state)).collect();
        assert_eq!(ids, [("avatar", "ready"), ("old", "ready"), ("off", "offline"), ("none", "empty")]);
        let a = &c[0].agents;
        assert_eq!((a[0].kind, a[0].version.as_deref(), a[0].ok), ("claude", Some("2.1.334"), true));
        assert_eq!((a[1].kind, a[1].version.as_deref(), a[1].ok), ("codex", Some("0.171.0"), true));
        // an older app: Claude assumed (no version), Codex not installed, a note
        assert!(c[1].old_app);
        assert_eq!(c[1].agents.iter().map(|a| (a.version.clone(), a.ok)).collect::<Vec<_>>(), [(Some(String::new()), true), (None, false)]);
        // offline: its agents keep their versions but none can be picked
        assert_eq!((c[2].online, c[2].seen_at, c[2].agents.iter().any(|a| a.ok)), (false, Some(1_700_000_000_000), false));
        assert_eq!(c[2].agents[0].version.as_deref(), Some("2.1.334"));
        // a computer named by its address reads as "Computador"
        assert_eq!(c[3].name, tr("Computador"));
        // step 2's name: the next free one of that kind
        let mut w = Wizard::default();
        w.choose("avatar".into(), "claude", &["claude".into(), "claude-2".into()]);
        assert_eq!((w.step, w.name.as_str(), w.machine.as_str()), (Step::Name, "claude-3", "avatar"));
        w.back();
        assert_eq!(w.step, Step::Pick);
    }
}
