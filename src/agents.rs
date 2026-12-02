//! The sidebar foot's agent picker, as the web's (agents/AgentFoot.svelte + AgentPersonas.svelte): ⌃⌄ on "Seu agent"
//! opens a popover above the row (w-72, p-1.5, rounded 16, shadow-md). With your agents (personas) it is "Seus agents
//! nesta sala": each one's logo and status dot, @name, "Claude Code · <computer>", and its switch for this room; your
//! hand-opened sessions the same; then "Adicionar agent" (an inline form: computer, kind, name → `POST /api/books/<id>/room-agents`)
//! and "Outras formas de conectar" (three tiles: Computador copies the setup command or turns Claude on here, Nuvem opens
//! the web's settings, Sessão copies the connect prompt). Without agents: the room's computers with their switches, or
//! the tiles. Every switch is `POST /api/books/<id>/delivery {on, agent|machine}` as the person, then the room's
//! agents are read again. Data: the room's `GET /api/books/<id>/agents` (People's read, `nav.agents`).

use crate::App;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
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
    /// "Outras formas de conectar" unfolded.
    more: bool,
    pub add: Option<Add>,
    /// What was just copied (its tile says ✓ Copiado for 1.5 s).
    copied: Option<(&'static str, Instant)>,
}

#[derive(Default)]
pub struct Add {
    machine: String,
    kind: String,
    name: String,
    pub error: Option<String>,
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
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

fn kind_name(k: &str) -> &str {
    KINDS.iter().find(|(id, _)| *id == k).map_or(k, |(_, n)| n)
}

/// A computer that reports an address for a name (192.168.…) reads as "Computador".
fn machine_name(n: &str) -> String {
    let ip = n.split('.').count() == 4 && n.split('.').all(|x| !x.is_empty() && x.len() <= 3 && x.bytes().all(|b| b.is_ascii_digit()));
    if ip || n.eq_ignore_ascii_case("localhost") { tr("Computador").into() } else { n.into() }
}

/// The web's freeName: the kind, then kind-2, kind-3…
fn free_name(kind: &str, taken: &[String]) -> String {
    (1..).map(|i| if i == 1 { kind.to_string() } else { format!("{kind}-{i}") }).find(|n| !taken.contains(n)).unwrap_or_default()
}

/// Your agents in this room (the server's `mine`, src/api.ts; `personas` before 1.10.10).
fn yours(v: &Value) -> Vec<Value> {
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
        });
    }
    out
}

fn has_personas(v: &Value, me: &str) -> bool {
    mine(v, me).iter().any(|r| r["source"] == "agent") || !yours(v).is_empty()
}

/// The machines listed under the agents: the sandboxes only when you have agents, else every machine.
fn listed(v: &Value, me: &str) -> Vec<Value> {
    let all = v["machines"].as_array().cloned().unwrap_or_default();
    if has_personas(v, me) { all.into_iter().filter(|m| m["kind"] == "sandbox").collect() } else { all }
}

/// AgentFoot's `foot` and the row's line under "Seu agent": none / off / working / listening (· N%) / opening / down /
/// paused, and the status dot's colour (None = the dashed tile).
pub fn foot(v: Option<&Value>, me: &str, busy: bool, p: &Palette) -> (String, Option<Color32>) {
    let Some(v) = v else { return (tr("não conectado").into(), None) };
    let machines = v["machines"].as_array().cloned().unwrap_or_default();
    if machines.is_empty() && !has_personas(v, me) {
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
    on.extend(listed(v, me).iter().map(|m| (m["on"] == true, m["online"] == true, m["kind"] != "sandbox")));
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

/// The agent's tile: its kind's mark on its colour (OpenCode: a muted tile with a computer).
fn logo(painter: &egui::Painter, r: Rect, kind: &str, dim: bool, p: &Palette) {
    let fade = |c: Color32| if dim { theme::mix(p.popover, c, 0.5) } else { c };
    let radius = if r.width() > 28.0 { 8.0 } else { 6.0 };
    if kind == "opencode" {
        painter.rect_filled(r, radius, fade(p.muted));
        icons::paint(painter, r, Icon::Laptop, 14.0, fade(p.foreground));
        return;
    }
    let (glyph, bg, fg) = theme::agent_glyph(kind);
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
            if !self.picker.open {
                self.picker.more = false;
                self.picker.add = None;
            }
        }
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
                    .corner_radius(16.0)
                    .inner_margin(6.0)
                    .shadow(egui::epaint::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(20) })
                    .show(ui, |ui| {
                        // As wide as the foot's row that opens it, both edges aligned: never over the sidebar's edge (the web's
                        // w-72 fits its wider sidebar; the app's is narrower). 14 = inner margin and stroke, both sides.
                        ui.set_width(anchor.width().max(MIN_W) - 14.0);
                        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                        self.picker_body(ui, &data, &room, &me, p);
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

    fn picker_body(&mut self, ui: &mut egui::Ui, v: &Value, room: &str, me: &str, p: &Palette) {
        let w = ui.available_width();
        let writes = self.live && !self.nav.busy;
        let personas = has_personas(v, me);
        let machines = listed(v, me);
        let empty = v["machines"].as_array().is_none_or(|a| a.is_empty()) && !personas;
        let title = |ui: &mut egui::Ui, t: &str| {
            let (r, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
            ui.painter().text(pos2(r.left() + 8.0, r.top() + 14.0), Align2::LEFT_CENTER, t, FontId::proportional(12.0), p.muted_fg);
        };
        let mut switched: Option<(&'static str, String, bool)> = None;
        let mut removed: Option<String> = None;
        if personas {
            title(ui, tr("Seus agents nesta sala"));
            for (i, row) in rows(v, me).iter().enumerate() {
                let (r, _) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
                let hot = ui.rect_contains_pointer(r);
                if hot {
                    ui.painter().rect_filled(r, 8.0, p.accent);
                }
                let tile = Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), Vec2::splat(32.0));
                logo(ui.painter(), tile, &row.kind, !row.on, p);
                let c = if row.on && row.listening { p.brand } else if row.online && row.mine { p.warning } else { p.muted_fg };
                dot(ui.painter(), tile, c, p);
                let sw = Rect::from_min_size(pos2(r.right() - 4.0 - 32.0, r.center().y - 9.0), vec2(32.0, 18.0));
                let fg = if row.on { p.foreground } else { p.muted_fg };
                // The trash (AgentRows.svelte): on the row's hover, left of its switch; every agent of yours here.
                let trash = Rect::from_center_size(pos2(sw.left() - 18.0, r.center().y), Vec2::splat(24.0));
                let removable = hot && writes && row.mine;
                let right = if removable { trash.left() - 4.0 } else { sw.left() - 8.0 };
                if removable {
                    let t = ui.interact(trash, egui::Id::new(("agent_remove", &row.id)), Sense::click());
                    let c = if t.hovered() { p.destructive } else { p.muted_fg };
                    icons::paint(ui.painter(), trash, Icon::Trash, 16.0, c);
                    if t.on_hover_text(tr("Remover")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        removed = Some(row.id.clone());
                    }
                }
                two_lines(ui, tile.right() + 10.0, r.center().y, right, &format!("@{}", row.name), &row.line, fg, p.muted_fg);
                crate::people::switch(ui.painter(), sw, row.on, writes, p);
                let b = ui.interact(sw, egui::Id::new(("agent_switch", &row.id)), if writes { Sense::click() } else { Sense::hover() });
                if i == 0 {
                    self.hits.insert("agent_switch".into(), sw);
                }
                if b.on_hover_text(crate::i18n::trf("{name} nesta sala", &[("name", &format!("@{}", row.name))])).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    switched = Some((row.key, row.id.clone(), !row.on));
                }
            }
            if self.picker.add.is_some() {
                self.add_form(ui, v, room, me, p);
            } else {
                let (r, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
                let hot = resp.hovered();
                if hot {
                    ui.painter().rect_filled(r, 8.0, p.accent);
                }
                let c = if hot { p.foreground } else { p.muted_fg };
                icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), Vec2::splat(16.0)), Icon::Plus, 16.0, c);
                ui.painter().text(pos2(r.left() + 50.0, r.center().y), Align2::LEFT_CENTER, tr("Adicionar agent"), FontId::proportional(14.0), c);
                self.hits.insert("agent_add".into(), r);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.start_add(v, me);
                }
                let (r, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
                let c = if resp.hovered() { p.foreground } else { p.muted_fg };
                ui.painter().text(pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, tr("Outras formas de conectar"), FontId::proportional(12.0), c);
                self.hits.insert("agent_other".into(), r);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.picker.more = true;
                }
            }
        }
        if !empty {
            if !personas && machines.len() > 1 {
                title(ui, tr("Ouvindo nesta sala"));
            }
            for m in &machines {
                let (r, resp) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
                if resp.hovered() {
                    ui.painter().rect_filled(r, 8.0, p.accent);
                }
                let on = m["on"] == true;
                let tile = Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), Vec2::splat(32.0));
                let fade = |c: Color32| if on { c } else { theme::mix(p.popover, c, 0.5) };
                ui.painter().rect_filled(tile, 8.0, fade(p.muted));
                icons::paint(ui.painter(), tile, if m["kind"] == "sandbox" { Icon::Cloud } else { Icon::Laptop }, 16.0, fade(p.foreground));
                dot(ui.painter(), tile, if m["online"] == true { p.brand } else { p.muted_fg }, p);
                let sub = if !on {
                    tr("desligado nesta sala")
                } else if m["online"] != true {
                    if m["kind"] == "sandbox" { tr("pausado") } else { tr("Offline") }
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
            if !self.picker.more && !personas {
                let (r, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
                let hot = resp.hovered();
                if hot {
                    ui.painter().rect_filled(r, 8.0, p.accent);
                }
                let c = if hot { p.foreground } else { p.muted_fg };
                icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), Vec2::splat(16.0)), Icon::Plus, 16.0, c);
                ui.painter().text(pos2(r.left() + 50.0, r.center().y), Align2::LEFT_CENTER, tr("Conectar outro"), FontId::proportional(14.0), c);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.picker.more = true;
                }
            }
        }
        if empty || self.picker.more {
            self.tiles(ui, v, room, !empty, p);
        }
        if let Some((key, id, on)) = switched {
            self.deliver(room, key, &id, on);
        }
        if let Some(id) = removed {
            self.remove(room, &id);
        }
    }

    /// The three ways in, side by side (AgentFoot's `data-agent-add`).
    fn tiles(&mut self, ui: &mut egui::Ui, v: &Value, room: &str, gap_top: bool, p: &Palette) {
        if gap_top {
            ui.add_space(2.0);
        }
        let w = ui.available_width();
        let (band, _) = ui.allocate_exact_size(vec2(w, 88.0), Sense::hover());
        let band = band.shrink(2.0);
        let tw = (band.width() - 12.0) / 3.0;
        let origin = crate::jobs::origin();
        let claude_on = v["claude_on"] == true;
        if self.picker.copied.is_some_and(|(_, t)| t.elapsed() > Duration::from_millis(1500)) {
            self.picker.copied = None;
        }
        let copied = |k: &str, fallback: &'static str| if self.picker.copied.is_some_and(|(c, _)| c == k) { format!("✓ {}", tr("Copiado")) } else { tr(fallback).to_string() };
        let tiles = [
            ("computer", Icon::Laptop, tr("Computador"), if claude_on { copied("setup", "copiar setup") } else { tr("ligar aqui").into() }),
            ("sandbox", Icon::Cloud, tr("Nuvem"), tr("configurar").into()),
            ("once", Icon::Copy, tr("Sessão"), copied("prompt", "copiar prompt")),
        ];
        let mut hit = None;
        for (i, (key, icon, name, hint)) in tiles.into_iter().enumerate() {
            let r = Rect::from_min_size(pos2(band.left() + i as f32 * (tw + 6.0), band.top()), vec2(tw, band.height()));
            let resp = ui.interact(r, egui::Id::new(("agent_tile", key)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(r, 12.0, if resp.hovered() { p.accent } else { p.muted });
            let painter = ui.painter();
            icons::paint(painter, Rect::from_center_size(pos2(r.center().x, r.top() + 22.0), Vec2::splat(20.0)), icon, 20.0, p.foreground);
            painter.text(pos2(r.center().x, r.top() + 46.0), Align2::CENTER_CENTER, name, FontId::proportional(12.0), p.foreground);
            painter.text(pos2(r.center().x, r.top() + 62.0), Align2::CENTER_CENTER, hint, FontId::proportional(11.0), p.muted_fg);
            self.hits.insert(format!("agent_tile_{key}"), r);
            if resp.clicked() {
                hit = Some(key);
            }
        }
        match hit {
            Some("computer") if claude_on => {
                ui.ctx().copy_text(format!("curl -fsSL {origin}/setup.sh | sh"));
                self.picker.copied = Some(("setup", Instant::now()));
            }
            Some("computer") => {
                let id = room.to_string();
                self.person_write("claude", format!("{room} true"), move |pe| pe.api_post(&format!("/api/books/{id}/claude"), json!({"on": true})));
            }
            Some("sandbox") => {
                let url = format!("{origin}/settings?room={room}#cloud");
                let _ = crate::open_url(&url);
            }
            Some(_) => {
                ui.ctx().copy_text(format!("Read {origin}/llms.txt and set up deco.chat for this project. Room: {origin}/b/{room}"));
                self.picker.copied = Some(("prompt", Instant::now()));
            }
            None => {}
        }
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

    fn start_add(&mut self, v: &Value, me: &str) {
        let computers: Vec<&Value> = v["machines"].as_array().map(|a| a.iter().filter(|m| m["kind"] != "sandbox").collect()).unwrap_or_default();
        let machine = computers.iter().find(|m| m["online"] == true).or(computers.first()).map(|m| s(&m["id"])).unwrap_or_default();
        let m = computers.iter().find(|m| m["id"] == machine.as_str()).copied();
        let kind = RUNS.iter().find(|k| offer(m, k).0).map(|k| k.to_string()).unwrap_or_default();
        let _ = me;
        self.picker.add = Some(Add { machine, kind, ..Default::default() });
    }

    /// "Adicionar agent": a computer, one of the agents installed there, and a name (AgentPersonas' form).
    fn add_form(&mut self, ui: &mut egui::Ui, v: &Value, room: &str, me: &str, p: &Palette) {
        let Some(mut add) = self.picker.add.take() else { return };
        let computers: Vec<Value> = v["machines"].as_array().map(|a| a.iter().filter(|m| m["kind"] != "sandbox").cloned().collect()).unwrap_or_default();
        let taken: Vec<String> = rows(v, me).into_iter().map(|r| r.name).collect();
        let (mut cancel, mut save) = (false, false);
        ui.add_space(2.0);
        egui::Frame::new().fill(p.muted).corner_radius(12.0).inner_margin(8.0).show(ui, |ui| {
            let w = ui.available_width();
            ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
            let label = |ui: &mut egui::Ui, t: &str| {
                let (r, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
                ui.painter().text(pos2(r.left() + 4.0, r.center().y), Align2::LEFT_CENTER, t, FontId::proportional(12.0), p.muted_fg);
            };
            // a radio row: picked = bg-background and a ✓
            let radio = |ui: &mut egui::Ui, picked: bool, enabled: bool| {
                let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), if enabled { Sense::click() } else { Sense::hover() });
                if picked {
                    ui.painter().rect_filled(r, 8.0, p.background);
                } else if enabled && resp.hovered() {
                    ui.painter().rect_filled(r, 8.0, p.accent);
                }
                if picked {
                    icons::paint(ui.painter(), Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), Vec2::splat(16.0)), Icon::Check, 16.0, p.foreground);
                }
                (r, resp.clicked() && enabled)
            };
            if computers.is_empty() {
                ui.label(egui::RichText::new(tr("Nenhum computador com o app deco.chat ainda.")).size(12.0).color(p.muted_fg));
            } else {
                label(ui, tr("Máquina"));
                for m in &computers {
                    let id = s(&m["id"]);
                    let (r, clicked) = radio(ui, add.machine == id, true);
                    icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), Vec2::splat(16.0)), Icon::Laptop, 16.0, p.foreground);
                    ui.painter().text(pos2(r.left() + 34.0, r.center().y), Align2::LEFT_CENTER, machine_name(m["name"].as_str().unwrap_or("")), FontId::proportional(14.0), p.foreground);
                    if m["online"] != true {
                        ui.painter().text(pos2(r.right() - 32.0, r.center().y), Align2::RIGHT_CENTER, tr("offline"), FontId::proportional(12.0), p.muted_fg);
                    }
                    if clicked {
                        add.machine = id;
                    }
                }
                let picked = computers.iter().find(|m| m["id"] == add.machine.as_str());
                if !add.kind.is_empty() && !offer(picked, &add.kind).0 {
                    add.kind = RUNS.iter().find(|k| offer(picked, k).0).map(|k| k.to_string()).unwrap_or_default();
                }
                ui.add_space(6.0);
                label(ui, tr("Agent"));
                for (k, name) in KINDS {
                    let (ok, hint) = offer(picked, k);
                    let (r, clicked) = radio(ui, add.kind == k, ok);
                    logo(ui.painter(), Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), Vec2::splat(24.0)), k, !ok, p);
                    ui.painter().text(pos2(r.left() + 42.0, r.center().y), Align2::LEFT_CENTER, name, FontId::proportional(14.0), if ok { p.foreground } else { p.muted_fg });
                    if !hint.is_empty() {
                        let right = if add.kind == k { r.right() - 32.0 } else { r.right() - 8.0 };
                        ui.painter().text(pos2(right, r.center().y), Align2::RIGHT_CENTER, hint, FontId::proportional(12.0), p.muted_fg);
                    }
                    if clicked {
                        add.kind = k.into();
                    }
                }
                ui.add_space(6.0);
                label(ui, tr("Nome"));
                let hint = if add.kind.is_empty() { String::new() } else { free_name(&add.kind, &taken) };
                let field = egui::TextEdit::singleline(&mut add.name).hint_text(hint).desired_width(w).margin(vec2(8.0, 6.0)).background_color(p.background);
                let resp = ui.add(field);
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    save = true;
                }
            }
            if let Some(e) = &add.error {
                ui.label(egui::RichText::new(e).size(12.0).color(p.destructive));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let ready = !add.machine.is_empty() && !add.kind.is_empty() && !self.nav.busy;
                    let b = egui::Button::new(egui::RichText::new(tr("Adicionar")).size(12.0).color(p.primary_fg)).fill(p.primary).corner_radius(6.0).min_size(vec2(0.0, 24.0));
                    save |= ui.add_enabled(ready, b).clicked();
                    let b = egui::Button::new(egui::RichText::new(tr("Cancelar")).size(12.0).color(p.foreground)).frame(false).min_size(vec2(0.0, 24.0));
                    cancel = ui.add(b).clicked();
                });
            });
        });
        if cancel {
            return;
        }
        if save && !add.machine.is_empty() && !add.kind.is_empty() {
            add.error = None;
            let mut body = json!({"machine": add.machine, "kind": add.kind});
            if !add.name.trim().is_empty() {
                body["name"] = json!(add.name.trim());
            }
            let rid = room.to_string();
            self.person_write("persona", format!("{room} {body}"), move |pe| pe.api_post(&format!("/api/books/{rid}/room-agents"), body));
        }
        self.picker.add = Some(add);
    }

    /// A write of the picker came back (panels.rs's job loop): read the room's agents again; a new agent closes the form,
    /// an error shows in it (the web's words for 409 and 400).
    pub(crate) fn picker_wrote(&mut self, kind: &str, err: Option<&str>) {
        self.nav.agents_for = None;
        if kind != "persona" {
            return;
        }
        match err {
            None => self.picker.add = None,
            Some(e) => {
                if let Some(a) = self.picker.add.as_mut() {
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

/// What a machine offers for a kind: (ok, its version / "não instalado" / "em breve"). Without kinds (an older app),
/// Claude only.
fn offer(m: Option<&Value>, k: &str) -> (bool, String) {
    if !RUNS.contains(&k) {
        return (false, tr("em breve").into());
    }
    match m.map(|m| &m["kinds"]).filter(|k| k.is_object()) {
        None => if k == "claude" { (true, String::new()) } else { (false, tr("não instalado").into()) },
        Some(kinds) => match kinds[k].as_str() {
            None => (false, tr("não instalado").into()),
            Some("") => (true, String::new()),
            Some(v) => (true, format!("v{v}")),
        },
    }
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
        assert_eq!(machine_name("192.168.0.4"), tr("Computador"));
        assert_eq!(offer(None, "codex").0, false);
        assert_eq!(offer(Some(&json!({"kinds": {"codex": "1.2"}})), "codex"), (true, "v1.2".into()));
    }
}
