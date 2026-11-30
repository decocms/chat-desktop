//! The right pane's People & agents, as the web's member list (web/features/people/PeoplePanel.svelte with `members`,
//! room-sidebar/AgentPresenceRows.svelte): a card with "Convidar pessoas" (→ an email field) and "Aberta pra @<domain>"
//! (a switch: `POST /api/books/<id>/org {open}` as the person, read with `GET` of the same route, which also says the
//! domain), then Online — N / Offline — N / Convidados — N, each person with a presence dot and, under them, their
//! agents (`GET /api/books/<id>/agents`, refetched on `/ws-me` `agents`): model · repo, @name, "ouvindo" or when seen,
//! and a context bar. Presence, invites and both reads are live only; without a person session it is the member list.

use crate::App;
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::jobs::{self, Job};
use crate::live_ui::{ago, pretty_model};
use crate::theme::{self, Palette};
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::collections::HashSet;

/// One agent row under a person (web room-sidebar/model.ts PresenceRow).
#[derive(Debug, PartialEq)]
pub struct AgentRow {
    pub name: Option<String>,
    /// What picks its mark: its kind or model.
    pub via: String,
    /// The model a process of it reports; None = no process here.
    pub who: Option<String>,
    pub repo: Option<String>,
    pub on: bool,
    pub listening: bool,
    pub seen_at: Option<i64>,
    /// Context use, 0–100.
    pub ctx: Option<u8>,
}

fn ctx_percent(c: &Value) -> Option<u8> {
    let (t, w) = (c["tokens"].as_f64()?, c["window"].as_f64()?);
    Some(if w > 0.0 { (t / w * 100.0).round().clamp(0.0, 100.0) as u8 } else { 0 })
}

fn s(v: &Value) -> Option<String> {
    v.as_str().filter(|x| !x.is_empty()).map(String::from)
}

/// The web's presenceRows: yours are the room's `callable` list (each @name once, its switch); another person's are
/// the processes the room sees, listening first, a non-listening model+repo once, at least 3 (more if more listen here).
pub fn agent_rows(data: &Value, email: &str, me: &str) -> Vec<AgentRow> {
    let agents = data["agents"].as_array().cloned().unwrap_or_default();
    if email == me {
        if let Some(callable) = data["callable"].as_array() {
            return callable
                .iter()
                .filter(|r| r["email"] == email)
                .map(|r| {
                    let process = agents.iter().find(|a| a["id"].is_string() && a["id"] == r["process"]);
                    AgentRow {
                        name: s(&r["name"]),
                        via: r["kind"].as_str().unwrap_or("").into(),
                        who: process.and_then(|a| s(&a["who"])),
                        repo: process.and_then(|a| s(&a["repo"])),
                        on: r["on"].as_bool().unwrap_or(true),
                        listening: r["listening"].as_bool().unwrap_or(false),
                        seen_at: process.and_then(|a| a["seen_at"].as_i64()),
                        ctx: ctx_percent(&r["context"]),
                    }
                })
                .collect();
        }
    }
    let mut mine: Vec<&Value> = agents.iter().filter(|a| a["email"] == email).collect();
    mine.sort_by_key(|a| !a["listening"].as_bool().unwrap_or(false)); // stable: listening first
    let listeners = mine
        .iter()
        .filter(|a| a["listening"] == true && a["all_rooms"] != true && !a["who"].as_str().unwrap_or("").to_lowercase().contains("haiku"))
        .count();
    let mut seen = HashSet::new();
    mine.into_iter()
        .filter(|a| {
            let id = format!("{}{}", pretty_model(a["who"].as_str().unwrap_or("")), a["repo"].as_str().unwrap_or(""));
            seen.insert(id) || a["listening"] == true
        })
        .take(listeners.max(3))
        .map(|a| AgentRow {
            name: s(&a["name"]),
            via: a["who"].as_str().unwrap_or("").into(),
            who: s(&a["who"]),
            repo: s(&a["repo"]),
            on: true,
            listening: a["listening"].as_bool().unwrap_or(false),
            seen_at: a["seen_at"].as_i64(),
            ctx: ctx_percent(&a["context"]),
        })
        .collect()
}

/// The web's Switch (studio/Switch.svelte): 32 × 18, the thumb 14.
fn switch(painter: &egui::Painter, r: Rect, on: bool, enabled: bool, p: &Palette) {
    let fade = |c: Color32| if enabled { c } else { theme::mix(p.background, c, 0.5) };
    let track = if on { p.primary } else { theme::mix(p.background, p.foreground, 0.15) };
    painter.rect_filled(r, 9.0, fade(track));
    let x = if on { r.right() - 9.0 } else { r.left() + 9.0 };
    painter.circle_filled(pos2(x, r.center().y), 7.0, fade(p.background));
}

/// The bench's `write_open_org`: the switch was clicked and the server answered that the room is open to the domain.
pub fn org_verdict(nav: &crate::panels::Nav, waited: bool) -> Option<(bool, String)> {
    let sent = nav.swallowed.as_deref().is_some_and(|s| s.starts_with("org "));
    let org = nav.org.as_ref().map(|(_, v)| v.clone());
    let open = org.as_ref().is_some_and(|o| o["org"].is_string() && o["org"] == o["domain"]);
    let detail = format!("write {:?}, org {org:?}, error {:?}", nav.swallowed, nav.org_err);
    match () {
        _ if nav.org_err.is_some() => Some((false, detail)),
        _ if sent && open && !nav.busy => Some((true, detail)),
        _ if waited => Some((false, detail)),
        _ => None,
    }
}

impl App {
    /// The reads People needs for the open room, once per room (live only: they go as the person).
    fn people_reads(&mut self, room: &str) {
        if !self.live {
            return;
        }
        for (kind, asked) in [("org", self.nav.org_for.clone()), ("agents", self.nav.agents_for.clone())] {
            if asked.as_deref() == Some(room) {
                continue;
            }
            let id = room.to_string();
            if kind == "org" {
                self.nav.org_for = Some(id.clone());
                self.nav.org_err = None;
            } else {
                self.nav.agents_for = Some(id.clone());
            }
            self.nav.jobs.write(Job::Read(kind), jobs::origin(), move |pe| Ok(json!({"room": id, "v": pe.get(&format!("/api/books/{id}/{kind}"))?})));
        }
    }

    pub(crate) fn people(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let (Some(room), Some(id)) = (self.room.clone(), self.room_id.clone()) else { return };
        self.people_reads(&id);
        let live = room.live.as_ref();
        let me = live.map(|l| l.me.clone()).filter(|m| !m.is_empty()).unwrap_or_else(|| self.me.clone());
        let names = crate::panels::names(&room);
        let name_of = |e: &str| match live {
            Some(l) => l.name(e),
            None => names.get(e).cloned().unwrap_or_else(|| e.split('@').next().unwrap_or(e).to_string()),
        };
        let w = ui.available_width();

        // ---- the access card: invite, open to the company ----
        let org = self.nav.org.as_ref().filter(|(r, _)| *r == id).map(|(_, v)| v.clone());
        let domain = org.as_ref().and_then(|o| s(&o["domain"])).filter(|_| !id.starts_with("dm"));
        let rows = 1 + domain.is_some() as usize;
        let card = Rect::from_min_size(ui.cursor().min, vec2(w, 40.0 * rows as f32));
        ui.painter().rect(card, 12.0, p.card, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        let (r0, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
        if self.nav.inviting {
            let mut email = std::mem::take(&mut self.nav.invite);
            let mut fui = ui.new_child(egui::UiBuilder::new().max_rect(r0.shrink2(vec2(6.0, 4.0))));
            let r = fui.add(egui::TextEdit::singleline(&mut email).id(egui::Id::new("invite_email")).hint_text(tr("convidar por email")).frame(egui::Frame::NONE).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(6, 6)).font(FontId::proportional(14.0)));
            self.hits.insert("invite_field".into(), r0);
            if !r.has_focus() && email.is_empty() && !r.lost_focus() {
                r.request_focus();
            }
            let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
            if esc {
                self.nav.inviting = false;
                email.clear();
            } else if r.lost_focus() && enter && email.contains('@') && !self.nav.busy {
                let who = email.trim().to_lowercase();
                let room = id.clone();
                self.person_write("invite", who.clone(), move |pe| pe.api_post(&format!("/api/books/{room}/members"), json!({"email": who})));
            }
            self.nav.invite = email;
        } else {
            if resp.hovered() {
                ui.painter().rect_filled(r0.shrink(1.0), egui::CornerRadius { nw: 11, ne: 11, sw: if rows == 1 { 11 } else { 0 }, se: if rows == 1 { 11 } else { 0 } }, p.accent);
            }
            icons::paint(ui.painter(), Rect::from_center_size(pos2(r0.left() + 20.0, r0.center().y), Vec2::splat(16.0)), Icon::UserPlus, 16.0, p.muted_fg);
            ui.painter().text(pos2(r0.left() + 36.0, r0.center().y), Align2::LEFT_CENTER, tr("Convidar pessoas"), FontId::proportional(14.0), p.foreground);
            self.hits.insert("invite_toggle".into(), r0);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.nav.inviting = true;
            }
        }
        if let Some(d) = &domain {
            let open = org.as_ref().is_some_and(|o| o["org"].is_string());
            let (r1, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
            ui.painter().hline(r1.x_range(), r1.top(), Stroke::new(1.0, p.border));
            icons::paint(ui.painter(), Rect::from_center_size(pos2(r1.left() + 20.0, r1.center().y), Vec2::splat(16.0)), Icon::Users, 16.0, p.muted_fg);
            ui.painter().text(pos2(r1.left() + 36.0, r1.center().y), Align2::LEFT_CENTER, trf("Aberta pra @{domain}", &[("domain", d)]), FontId::proportional(14.0), p.foreground);
            let sw = Rect::from_min_size(pos2(r1.right() - 12.0 - 32.0, r1.center().y - 9.0), vec2(32.0, 18.0));
            let enabled = !self.nav.busy;
            switch(ui.painter(), sw, open, enabled, p);
            if enabled {
                self.hits.insert("org_switch".into(), sw);
            }
            if enabled && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                let room = id.clone();
                self.person_write("org", format!("{room} {}", !open), move |pe| pe.api_post(&format!("/api/books/{room}/org"), json!({"open": !open})));
            }
        }
        for line in [&self.nav.org_err, &self.nav.notice].into_iter().flatten() {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(line).size(12.0).color(p.bad));
        }
        ui.add_space(16.0);

        // ---- the people: Online / Offline / Convidados ----
        let invited: Vec<String> = live.map(|l| l.invited.clone()).unwrap_or_default();
        let joined: Vec<String> = room.members.iter().map(|m| m.split(' ').next().unwrap_or(m).to_string()).filter(|e| !invited.contains(e)).collect();
        let here = |e: &String| *e == me || live.is_some_and(|l| l.online.contains(e));
        let groups = [
            ("online", tr("Online"), joined.iter().filter(|e| here(e)).cloned().collect::<Vec<_>>()),
            ("offline", tr("Offline"), joined.iter().filter(|e| !here(e)).cloned().collect()),
            ("invited", tr("Convidados"), invited.clone()),
        ];
        let agents = self.nav.agents.as_ref().filter(|(r, _)| *r == id).map(|(_, v)| v.clone());
        let mut first = true;
        for (key, title, list) in groups {
            if list.is_empty() {
                continue;
            }
            ui.add_space(if first { -4.0 } else { 8.0 }); // + egui's item spacing: the web's pt-1 / pt-4
            first = false;
            let (h, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
            ui.painter().text(pos2(h.left() + 8.0, h.center().y - 1.0), Align2::LEFT_CENTER, format!("{title} — {}", list.len()), crate::md::semibold(12.0), p.muted_fg);
            for email in &list {
                let (row, resp) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
                if resp.hovered() {
                    ui.painter().rect_filled(row, 8.0, p.accent);
                }
                let face = Rect::from_center_size(pos2(row.left() + 24.0, row.center().y), Vec2::splat(32.0));
                crate::avatar::paint(ui.ctx(), ui.painter(), face, email);
                if key != "invited" {
                    let c = face.right_bottom() - vec2(3.0, 3.0);
                    ui.painter().circle_filled(c, 7.0, if resp.hovered() { p.accent } else { p.background });
                    ui.painter().circle_filled(c, 5.0, if key == "online" { p.brand } else { p.subtle_fg });
                }
                let name = name_of(email);
                let g = ui.painter().layout_no_wrap(name, FontId::proportional(15.0), p.foreground);
                ui.painter().galley(pos2(row.left() + 52.0, row.center().y - g.size().y / 2.0), g, p.foreground);
                if key == "invited" {
                    let declined = live.is_some_and(|l| l.declined.contains(email));
                    let t = if declined { tr("recusou") } else { tr("aguardando") };
                    let g = ui.painter().layout_no_wrap(t.into(), FontId::proportional(11.0), p.muted_fg);
                    let b = Rect::from_min_size(pos2(row.right() - 8.0 - g.size().x - 12.0, row.center().y - 9.0), vec2(g.size().x + 12.0, 18.0));
                    ui.painter().rect_filled(b, 9.0, p.muted);
                    ui.painter().galley(b.center() - g.size() / 2.0, g, p.muted_fg);
                }
                if key == "offline" && !resp.hovered() {
                    ui.painter().rect_filled(row, 0.0, p.background.gamma_multiply(0.5)); // the web's opacity-50
                }
                resp.on_hover_text(email);
                self.hits.entry("member".into()).or_insert(row);
                if let Some(a) = &agents {
                    for agent in agent_rows(a, email, &me) {
                        self.agent_row(ui, &agent, p);
                    }
                }
            }
        }
    }

    /// One agent under its person (AgentPresenceRows, `large`): mark + status dot, model · repo, @name, "ouvindo" or
    /// when seen (· N%), then the context bar.
    fn agent_row(&mut self, ui: &mut egui::Ui, a: &AgentRow, p: &Palette) {
        let w = ui.available_width() - 36.0;
        let h = if a.ctx.is_some() { 38.0 } else { 32.0 };
        let (outer, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        let r = Rect::from_min_size(pos2(outer.left() + 36.0, outer.top()), vec2(w, h));
        if resp.hovered() {
            ui.painter().rect_filled(r, 8.0, p.accent);
        }
        let painter = ui.painter();
        let fade = |c: Color32| if a.on { c } else { theme::mix(p.background, c, 0.6) };
        let y = r.top() + 16.0;
        let mc = pos2(r.left() + 8.0 + 10.0, y);
        let (glyph, bg, fg) = theme::agent_glyph(&a.via);
        painter.circle_filled(mc, 10.0, fade(bg));
        painter.text(mc, Align2::CENTER_CENTER, glyph, FontId::proportional(11.0), fg);
        let dc = mc + vec2(8.0, 8.0);
        painter.circle_filled(dc, 7.0, if resp.hovered() { p.accent } else { p.background });
        painter.circle_filled(dc, 5.0, if a.listening { p.brand } else { p.muted_fg });
        let title = match &a.who {
            Some(who) => pretty_model(who).trim_start_matches("Claude ").to_string(),
            None => format!("@{}", a.name.as_deref().unwrap_or("agent")),
        };
        let title = match &a.repo {
            Some(repo) => format!("{title} · {repo}"),
            None => title,
        };
        let status = if a.listening {
            tr("ouvindo").to_string()
        } else if !a.on {
            tr("desligado").to_string()
        } else {
            a.seen_at.map(ago).unwrap_or_else(|| "—".into())
        };
        let status = match a.ctx {
            Some(n) => format!("{status} · {n}%"),
            None => status,
        };
        let sg = painter.layout_no_wrap(status, FontId::proportional(14.0), fade(p.muted_fg));
        let sx = r.right() - 8.0 - sg.size().x;
        painter.galley(pos2(sx, y - sg.size().y / 2.0), sg, p.muted_fg);
        let left = r.left() + 36.0;
        let badge = a.who.is_some().then_some(a.name.as_ref()).flatten();
        let room_for = sx - left - 8.0 - badge.map_or(0.0, |n| n.len() as f32 * 7.0 + 14.0);
        let mut job = egui::text::LayoutJob::simple_singleline(title, FontId::proportional(14.0), fade(p.muted_fg));
        job.wrap = egui::text::TextWrapping::truncate_at_width(room_for.max(20.0));
        let tg = painter.layout_job(job);
        let tw = tg.size().x;
        painter.galley(pos2(left, y - tg.size().y / 2.0), tg, p.muted_fg);
        if let Some(n) = badge {
            let g = painter.layout_no_wrap(format!("@{n}"), FontId::proportional(11.0), p.foreground);
            let b = Rect::from_min_size(pos2(left + tw + 6.0, y - 9.0), vec2(g.size().x + 10.0, 18.0));
            painter.rect(b, 9.0, p.card, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
            painter.galley(b.center() - g.size() / 2.0, g, p.foreground);
        }
        if let Some(n) = a.ctx {
            // green, yellow from 60 %, red from 80 % (the runner compacts a free Claude at 75 %)
            let tone = if n >= 80 { p.bad } else if n >= 60 { p.series[3] } else { p.brand };
            let bar = Rect::from_min_max(pos2(left, r.bottom() - 8.0), pos2(r.right() - 8.0, r.bottom() - 4.0));
            painter.rect_filled(bar, 2.0, p.muted);
            painter.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * n as f32 / 100.0, bar.height())), 2.0, tone);
        }
        self.hits.entry("agent_presence".into()).or_insert(r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_as_the_web() {
        let data = json!({
            "agents": [
                {"id": "a1", "email": "bia@x.test", "who": "claude-opus-4-5", "repo": "chat", "listening": false, "all_rooms": false, "seen_at": 1, "context": null},
                {"id": "a2", "email": "bia@x.test", "who": "claude-opus-4-5", "repo": "chat", "listening": true, "all_rooms": false, "seen_at": 2, "context": {"tokens": 50000, "window": 200000}},
                {"id": "a3", "email": "bia@x.test", "who": "claude-opus-4-5", "repo": "site", "listening": false, "all_rooms": false, "seen_at": 3, "context": null},
                {"id": "a4", "email": "ana@x.test", "who": "codex", "repo": null, "listening": true, "all_rooms": false, "seen_at": 4, "context": null}
            ],
            "callable": [{"id": "p1", "name": "claude", "email": "ana@x.test", "kind": "claude", "process": "a4", "on": true, "listening": true, "context": null}]
        });
        // bia: the listening one first; the same model+repo not listening is dropped, another repo stays
        let bia = agent_rows(&data, "bia@x.test", "ana@x.test");
        assert_eq!(bia.len(), 2);
        assert!(bia[0].listening && bia[0].ctx == Some(25));
        assert_eq!((bia[1].seen_at, bia[1].repo.as_deref()), (Some(3), Some("site")));
        // you: the callable list, its process's model
        let ana = agent_rows(&data, "ana@x.test", "ana@x.test");
        assert_eq!(ana.len(), 1);
        assert_eq!((ana[0].name.as_deref(), ana[0].who.as_deref()), (Some("claude"), Some("codex")));
    }
}
