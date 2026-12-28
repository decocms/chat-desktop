//! "Salas da empresa", the web's CompanyRooms (web/features/app-navigation/CompanyRooms.svelte, controller.ts): the
//! rail's grid button (`grid-01`, right above search, only for a company email) opens a popover beside it with the rooms
//! open to your email domain that you did not join (`GET /api/org/rooms`, the room's cover only), each with who opened
//! it and Entrar (`POST /api/books/<id>/request`, which lets you in at once, then the room opens). A room opened to the
//! company after you last looked is `new`: a red dot on the button and a "Nova" pill on its row, first in the list;
//! opening the list tells the server (`POST /api/org/rooms/seen {until}`), closing it drops the pills.
//! Read when your rooms change (at most every 5 minutes otherwise), each time the list opens and when the window comes
//! back (at most once a minute), like the web.

use crate::App;
use crate::ds::button::{Button, Size as BtnSize};
use crate::ds::float::{Align, Side};
use crate::ds::popover::Popover;
use crate::ds::tooltip::DsTooltip;
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::jobs::Job;
use crate::theme::Palette;
use egui::{Align2, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// The cover of a room open to your company (shared/schemas.ts OrgRoom).
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
pub struct OrgRoom {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub icon: Option<u64>,
    #[serde(default)]
    pub people: u32,
    #[serde(default)]
    pub opened_by: Option<String>,
    #[serde(default)]
    pub opened_by_name: Option<String>,
    #[serde(default)]
    pub opened_at: Option<f64>,
    #[serde(default)]
    pub new: bool,
}

#[derive(Default)]
pub struct Company {
    pub open: bool,
    pub rooms: Vec<OrgRoom>,
    /// What was new while the list is open stays new until it closes (a reread after "seen" says `new: false`).
    kept: HashSet<String>,
    busy: Option<String>,
    failed: Option<String>,
    /// The rooms the last read was for (email + your room ids) and when.
    key: String,
    read_at: Option<Instant>,
    focused: bool,
}

impl Company {
    /// DECO_PROBE `company_open`: the list is up and read (its rooms, or why not).
    pub fn probe(&self) -> (bool, String) {
        (self.open && self.read_at.is_some() && self.failed.is_none(), format!("open {}, rooms {}, read {}, failed {:?}", self.open, self.rooms.len(), self.read_at.is_some(), self.failed))
    }
}

/// shared/dm.ts PUBLIC_DOMAINS: free providers, no company.
const PUBLIC_DOMAINS: &[&str] = &[
    "gmail.com", "googlemail.com", "hotmail.com", "hotmail.com.br", "outlook.com", "outlook.com.br", "live.com", "msn.com",
    "yahoo.com", "yahoo.com.br", "ymail.com", "icloud.com", "me.com", "mac.com", "aol.com", "proton.me", "protonmail.com",
    "pm.me", "gmx.com", "gmx.net", "mail.com", "zoho.com", "yandex.com", "bol.com.br", "uol.com.br", "terra.com.br",
    "ig.com.br", "globo.com", "r7.com", "hey.com", "fastmail.com",
];

/// The web's corporateDomain: "deco.cx" for gimenes@deco.cx; None for a free provider or no domain.
pub fn corporate_domain(email: &str) -> Option<String> {
    let domain = email.rsplit_once('@').filter(|(user, _)| !user.is_empty())?.1.trim().to_lowercase();
    let label = |l: &str| !l.is_empty() && l.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let ok = domain.contains('.') && domain.split('.').all(label) && !PUBLIC_DOMAINS.contains(&domain.as_str());
    ok.then_some(domain)
}

/// A room's icon version for its header: /api/me's (your rooms) when the room is there, else the company list's (a
/// room you opened from it), else a pending invite's. None: the marble.
pub fn room_icon(id: &str, rooms: &[crate::api::RoomRef], company: &[OrgRoom], invites: &[crate::invites::Invite]) -> Option<u64> {
    match rooms.iter().find(|r| r.room_id == id) {
        Some(r) => r.icon,
        None => company.iter().find(|r| r.id == id).and_then(|r| r.icon).or_else(|| invites.iter().find(|i| i.book_id == id).and_then(|i| i.icon)),
    }
}

/// The rows in order: unseen first (the server sorts them so too).
fn sorted<'a>(rooms: &'a [OrgRoom], kept: &HashSet<String>) -> Vec<(&'a OrgRoom, bool)> {
    let mut v: Vec<_> = rooms.iter().map(|r| (r, r.new || kept.contains(&r.id))).collect();
    v.sort_by_key(|(_, new)| !*new);
    v
}

impl App {
    fn company_read(&mut self) {
        self.company.read_at = Some(Instant::now());
        self.nav.jobs.write(Job::Write("org_rooms"), crate::jobs::origin(), |pe| pe.get("/api/org/rooms"));
    }

    /// Once a frame: read the list when your rooms changed (or 5 minutes went by), and when the window comes back.
    pub(crate) fn company_frame(&mut self, ctx: &egui::Context) {
        if !self.live || corporate_domain(&self.me).is_none() {
            return;
        }
        let mut ids: Vec<&str> = self.rooms.iter().map(|r| r.room_id.as_str()).collect();
        ids.sort();
        let key = format!("{}|{}", self.me, ids.join(","));
        let since = self.company.read_at.map(|t| t.elapsed());
        let focused = ctx.input(|i| i.focused);
        let back = focused && !self.company.focused && since.is_none_or(|s| s >= Duration::from_secs(60));
        self.company.focused = focused;
        if key != self.company.key && since.is_none_or(|s| s >= Duration::from_secs(1)) || since.is_some_and(|s| s >= Duration::from_secs(300)) || back {
            self.company.key = key;
            self.company_read();
        }
    }

    /// A company job answered (panels.rs nav_frame).
    pub(crate) fn company_answered(&mut self, kind: &str, r: Result<Value, String>) {
        match kind {
            "org_rooms" => {
                // a failed read keeps the list as it was
                if let Some(rooms) = r.ok().and_then(|v| serde_json::from_value::<Vec<OrgRoom>>(v["rooms"].clone()).ok()) {
                    if self.company.open {
                        self.company.kept.extend(rooms.iter().filter(|r| r.new).map(|r| r.id.clone()));
                        self.company_seen(&rooms);
                    }
                    self.company.rooms = rooms;
                }
            }
            "org_join" => {
                let room = self.company.busy.take().unwrap_or_default();
                match r {
                    Ok(_) => {
                        // on the rail now, with its icon, as onboarding's join; /api/me brings the rest of it
                        if let Some(r) = self.company.rooms.iter().find(|r| r.id == room)
                            && !self.rooms.iter().any(|x| x.room_id == room)
                        {
                            self.rooms.push(crate::api::RoomRef { room_id: room.clone(), title: r.title.clone(), icon: r.icon, ..Default::default() });
                        }
                        self.company.rooms.retain(|r| r.id != room);
                        crate::avatar::joined(&room);
                        self.company_close();
                        self.tx.send(crate::Cmd::Me).ok();
                        self.open_room(&room);
                    }
                    Err(_) => self.company.failed = Some(room),
                }
            }
            _ => {} // "org_seen": nothing to show
        }
    }

    /// What the open list shows as new is seen now (every device drops the dot).
    fn company_seen(&mut self, rooms: &[OrgRoom]) {
        let until = rooms.iter().filter(|r| r.new).filter_map(|r| r.opened_at).fold(None, |m: Option<f64>, t| Some(m.map_or(t, |m| m.max(t))));
        if let Some(until) = until {
            self.nav.jobs.write(Job::Write("org_seen"), crate::jobs::origin(), move |pe| pe.api_post("/api/org/rooms/seen", json!({ "until": until })));
        }
    }

    fn company_open(&mut self) {
        self.company.open = true;
        self.company.failed = None;
        let rooms = self.company.rooms.clone();
        self.company.kept.extend(rooms.iter().filter(|r| r.new).map(|r| r.id.clone()));
        self.company_seen(&rooms);
        self.company_read();
    }

    /// The list closed: nothing in it is new anymore.
    fn company_close(&mut self) {
        self.company.open = false;
        self.company.kept.clear();
        for r in &mut self.company.rooms {
            r.new = false;
        }
    }

    /// The rail's grid button in `r` (only for a company email) and its popover. The caller skips it otherwise.
    /// `side`: where its tooltip opens (right of the icons' column; above the named rail's foot row).
    pub(crate) fn company_button(&mut self, ui: &mut egui::Ui, r: Rect, side: Side, p: &Palette) {
        let fresh = self.company.rooms.iter().filter(|r| r.new).count();
        let label = match fresh {
            0 => tr("Salas da empresa").to_string(),
            1 => tr("Salas da empresa, 1 nova").to_string(),
            n => trf("Salas da empresa, {n} novas", &[("n", &n.to_string())]),
        };
        let resp = ui.interact(r, egui::Id::new("rail_company"), Sense::click()).ds_tooltip_side(label, side, 8.0);
        let on = resp.hovered() || self.company.open;
        if on {
            ui.painter().rect_filled(r, crate::ds::radius::MD, p.sidebar_accent);
        }
        icons::paint(ui.painter(), r, Icon::Grid, 18.0, if on { p.foreground } else { p.muted_fg });
        if fresh > 0 {
            // the app's notification red, ringed in the sidebar, at the button's top-right corner
            let c = pos2(r.right() - 2.0 - 5.0, r.top() + 2.0 + 5.0);
            ui.painter().circle(c, 5.0, p.destructive, Stroke::new(2.0, p.sidebar));
        }
        self.hits.insert("rail_company".into(), r);
        if resp.clicked() {
            if self.company.open { self.company_close() } else { self.company_open() }
        }
        if !self.company.open {
            return;
        }
        let ctx = ui.ctx().clone();
        let max_h = (ctx.content_rect().height() - 32.0).min(448.0);
        let shown = Popover::new(egui::Id::new("company_rooms"), r)
            .side(Side::Right, 8.0)
            .align(Align::End)
            .width(Some(320.0))
            .pad(Vec2::splat(6.0))
            .show(&ctx, |ui| self.company_list(ui, max_h, p));
        self.hits.insert("company_rooms".into(), shown.rect);
        // a press on the button itself is its click (toggles), not a dismissal
        if shown.dismissed && !resp.hovered() {
            self.company_close();
        }
    }

    fn company_list(&mut self, ui: &mut egui::Ui, max_h: f32, p: &Palette) {
        let w = ui.available_width();
        // the title: text-sm font-semibold, px-2 pt-1.5 pb-1
        let (t, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
        ui.painter().text(pos2(t.left() + 8.0, t.top() + 6.0 + 10.0), Align2::LEFT_CENTER, tr("Salas da empresa"), crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::SEMIBOLD), p.foreground);
        ui.add_space(4.0);
        if self.company.rooms.is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new(tr("Nenhuma sala da sua empresa pra entrar agora.")).size(crate::ds::text::SM.size).color(p.muted_fg));
            });
            ui.add_space(24.0);
            return;
        }
        let rooms = self.company.rooms.clone();
        let rows = sorted(&rooms, &self.company.kept);
        let mut join = None;
        egui::ScrollArea::vertical().max_height(max_h - 40.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (room, new) in rows {
                let failed = self.company.failed.as_deref() == Some(room.id.as_str());
                let h = if failed { 72.0 } else { 56.0 };
                let (row, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                let inner = row.shrink2(vec2(8.0, 0.0));
                // RoomAvatar sm: 32, rounded 10
                let face = Rect::from_min_size(pos2(inner.left(), row.center().y - 16.0), Vec2::splat(32.0));
                crate::avatar::paint_room(ui.ctx(), ui.painter(), face, &room.title, 10.0, room.icon.map(|v| (room.id.as_str(), v)));
                // Entrar: Button xs
                let btn_w = 64.0;
                let btn = Rect::from_min_size(pos2(inner.right() - btn_w, row.center().y - 12.0), vec2(btn_w, 24.0));
                let text_l = face.right() + 12.0;
                let text_w = btn.left() - 12.0 - text_l;
                let busy = self.company.busy.is_some();
                // in a child: `ui.put` would move this list's cursor back up to the button
                let b = ui.new_child(egui::UiBuilder::new().max_rect(btn)).add(Button::new(if crate::i18n::english() { "Join" } else { "Entrar" }).size(BtnSize::Xs).enabled(!busy));
                if b.clicked() {
                    join = Some(room.id.clone());
                }
                self.hits.entry("company_join".into()).or_insert(btn);
                // title (14 medium), the "Nova" pill, who opened it (12 muted)
                let top = row.center().y - if failed { 24.0 } else { 16.0 };
                let mut job = egui::text::LayoutJob::simple_singleline(room.title.clone(), crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::MEDIUM), p.foreground);
                let pill_w = if new { 6.0 + 38.0 } else { 0.0 };
                job.wrap = egui::text::TextWrapping::truncate_at_width(text_w - pill_w);
                let g = ui.fonts_mut(|f| f.layout_job(job));
                let gw = g.size().x;
                ui.painter().galley(pos2(text_l, top), g, p.foreground);
                if new {
                    let pill = ui.painter().layout_no_wrap(tr("Nova").into(), crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::MEDIUM), p.foreground);
                    let pr = Rect::from_min_size(pos2(text_l + gw + 6.0, top + 1.0), vec2(pill.size().x + 12.0, 18.0));
                    ui.painter().rect(pr, crate::ds::radius::FULL, p.card, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                    ui.painter().galley(pos2(pr.left() + 6.0, pr.center().y - pill.size().y / 2.0), pill, p.foreground);
                }
                let who = room.opened_by_name.clone().filter(|s| !s.is_empty()).or(room.opened_by.clone()).unwrap_or_default();
                let sub = if room.people == 1 { trf("{who} abriu · 1 pessoa", &[("who", &who)]) } else { trf("{who} abriu · {n} pessoas", &[("who", &who), ("n", &room.people.to_string())]) };
                let mut job = egui::text::LayoutJob::simple_singleline(sub, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
                job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
                let g = ui.fonts_mut(|f| f.layout_job(job));
                ui.painter().galley(pos2(text_l, top + 20.0), g, p.muted_fg);
                if failed {
                    ui.painter().text(pos2(text_l, top + 36.0 + 8.0), Align2::LEFT_CENTER, tr("Não deu para entrar na sala."), crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.destructive);
                }
            }
        });
        if let Some(id) = join {
            self.company.busy = Some(id.clone());
            self.company.failed = None;
            self.nav.jobs.write(Job::Write("org_join"), crate::jobs::origin(), move |pe| pe.api_post(&format!("/api/books/{id}/request"), json!({})));
        }
    }

    /// DECO_NAV=company: the list held open once /api/me is here.
    pub(crate) fn company_hold(&mut self) -> bool {
        if corporate_domain(&self.me).is_some() && !self.rooms.is_empty() && !self.company.open {
            self.company_open();
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::RoomRef;
    use crate::invites::Invite;

    #[test]
    fn the_header_icon_falls_back_to_the_company_list_then_the_invite() {
        let mine = vec![RoomRef { room_id: "a".into(), icon: Some(3), ..Default::default() }, RoomRef { room_id: "b".into(), ..Default::default() }];
        let company = vec![OrgRoom { id: "c".into(), icon: Some(5), ..Default::default() }, OrgRoom { id: "b".into(), icon: Some(9), ..Default::default() }];
        let invites = vec![Invite { book_id: "d".into(), icon: Some(7), ..Default::default() }];
        assert_eq!(room_icon("a", &mine, &company, &invites), Some(3), "your room: /api/me's");
        assert_eq!(room_icon("b", &mine, &company, &invites), None, "your room without an icon stays without (its icon was removed)");
        assert_eq!(room_icon("c", &mine, &company, &invites), Some(5), "not yours: the company list's");
        assert_eq!(room_icon("d", &mine, &company, &invites), Some(7), "invited: the invite's");
        assert_eq!(room_icon("e", &mine, &company, &invites), None);
    }
}
