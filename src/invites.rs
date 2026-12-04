//! Room invites waiting for your yes, the web's "Pedidos" in the user center (web app-navigation/Requests.svelte with
//! `center`, AppShell's sidebar foot): /api/me `invites` (shared/schemas.ts MeInvite), one row each right under the
//! update row of every foot (a room's, a DM's, the home's): the room's avatar with the inviter's face on its corner,
//! the title over "{who} te convidou", Entrar (`POST /api/books/<id>/invite {yes: true}`, then the room opens) and ×
//! on hover (`{yes: false}`, declines). One answer at a time; a failure says so on the row. Without it an invite only
//! reached you by email: the app's rail lists rooms you are in, never the ones you were asked to.

use crate::App;
use crate::ds::button::{Button, Size as BtnSize};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::ds::radius;
use crate::ds::tooltip::DsTooltip;
use crate::theme::Palette;
use egui::{Rect, Sense, Vec2, pos2, vec2};
use serde::Deserialize;
use serde_json::{Value, json};

/// A room you were invited to and haven't answered (shared/schemas.ts MeInvite).
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Invite {
    pub book_id: String,
    #[serde(default)]
    pub title: String,
    /// The room icon's version (`/api/books/<id>/icon?v=`); none draws the marble.
    #[serde(default)]
    pub icon: Option<u64>,
    #[serde(default)]
    pub inviter: String,
    #[serde(default)]
    pub inviter_name: Option<String>,
}

#[derive(Default)]
pub struct Invites {
    pub list: Vec<Invite>,
    /// The answer on its way: (room, yes).
    busy: Option<(String, bool)>,
    /// The room whose answer failed.
    failed: Option<String>,
    /// Seeded by `DECO_INVITES_DEMO`: /api/me leaves it alone.
    demo: bool,
}

/// One row: 48 tall + 2 between, as the update row over it.
pub const ROW: f32 = 50.0;
/// Rows shown at most; the next ones come up as these are answered.
// ponytail: no "+N more" row; add one if people really pile up invites.
pub const MAX: usize = 3;

/// /api/me's invites, read leniently: an entry that doesn't read is dropped, a server without them is none.
pub fn parse(me: &Value) -> Vec<Invite> {
    me["invites"].as_array().map(|l| l.iter().filter_map(|i| serde_json::from_value(i.clone()).ok()).collect()).unwrap_or_default()
}

/// The inviters' picture versions (`inviter`, `inviter_avatar`), for avatar.rs.
pub fn faces(me: &Value) -> Vec<(String, u64)> {
    let one = |i: &Value| Some((i["inviter"].as_str()?.to_string(), i["inviter_avatar"].as_f64()? as u64));
    me["invites"].as_array().map(|l| l.iter().filter_map(one).collect()).unwrap_or_default()
}

impl Invites {
    /// The height the rows take in a foot.
    pub fn height(&self) -> f32 {
        self.list.len().min(MAX) as f32 * ROW
    }

    /// `DECO_INVITES_DEMO=1`: two invites (screenshots), never replaced by /api/me.
    pub fn demo() -> Option<Self> {
        std::env::var_os("DECO_INVITES_DEMO")?;
        let one = |id: &str, title: &str, who: &str, name: &str| Invite {
            book_id: id.into(),
            title: title.into(),
            inviter: who.into(),
            inviter_name: Some(name.into()),
            ..Default::default()
        };
        Some(Self { list: vec![one("demo1", "Lançamento Q1", "ana@example.test", "Ana Souza"), one("demo2", "Design review", "bia@example.test", "")], demo: true, ..Default::default() })
    }

    /// /api/me's invites came: they are the list now (an answered one is already gone from them).
    pub fn set(&mut self, list: Vec<Invite>) {
        if !self.demo {
            self.list = list;
        }
    }

    /// Another account (or signed out): no list, and an answer on its way lands on nothing.
    pub fn forget(&mut self) {
        (self.busy, self.failed) = (None, None);
        self.set(vec![]);
    }

    /// The request that answers `room`: its path and body.
    pub fn request(room: &str, yes: bool) -> (String, Value) {
        (format!("/api/books/{room}/invite"), json!({ "yes": yes }))
    }
}

impl App {
    /// The invite rows from `top`, between `l` and `r` (a foot's card); the height they took.
    pub(crate) fn invite_rows(&mut self, ui: &mut egui::Ui, l: f32, r: f32, top: f32, p: &Palette) -> f32 {
        let list: Vec<Invite> = self.invites.list.iter().take(MAX).cloned().collect();
        let busy = self.invites.busy.is_some() || self.nav.busy; // one write at a time, as every person_write
        let mut answer = None;
        for (i, inv) in list.iter().enumerate() {
            let row = Rect::from_min_max(pos2(l + 4.0, top + 4.0 + i as f32 * ROW), pos2(r - 4.0, top + 52.0 + i as f32 * ROW));
            let hovered = ui.rect_contains_pointer(row);
            if hovered {
                ui.painter().rect_filled(row, radius::MD, p.sidebar_accent);
            }
            // the room (RoomAvatar) with the inviter's face on its corner, ringed in the foot's colour
            let tile = Rect::from_center_size(pos2(row.left() + 24.0, row.center().y), Vec2::splat(28.0));
            crate::avatar::paint_room(ui.ctx(), ui.painter(), tile, &inv.title, 8.0, inv.icon.map(|v| (inv.book_id.as_str(), v)));
            let face = Rect::from_center_size(tile.right_bottom() - vec2(2.0, 2.0), Vec2::splat(14.0));
            ui.painter().circle_filled(face.center(), 8.5, if hovered { p.sidebar_accent } else { p.sidebar });
            crate::avatar::paint(ui.ctx(), ui.painter(), face, &inv.inviter);
            // Entrar (Button xs) at the end, × before it on hover
            let btn = Rect::from_min_size(pos2(row.right() - 8.0 - 60.0, row.center().y - 12.0), vec2(60.0, 24.0));
            let join = if crate::i18n::english() { "Join" } else { "Entrar" };
            if ui.new_child(egui::UiBuilder::new().max_rect(btn)).add(Button::new(join).size(BtnSize::Xs).enabled(!busy)).clicked() {
                answer = Some((inv.book_id.clone(), true));
            }
            self.hits.entry("invite_join".into()).or_insert(btn);
            let x = Rect::from_min_size(pos2(btn.left() - 26.0, btn.top()), Vec2::splat(24.0));
            if hovered && !busy {
                let xr = ui.interact(x, egui::Id::new(("invite_decline", &inv.book_id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tr("Recusar"));
                icons::paint(ui.painter(), x, Icon::X, 14.0, if xr.hovered() { p.foreground } else { p.muted_fg });
                if xr.clicked() {
                    answer = Some((inv.book_id.clone(), false));
                }
            }
            self.hits.entry("invite_decline".into()).or_insert(x);
            // the title (14 medium) over who invited you, or why the answer failed
            let tx = tile.right() + 10.0;
            let w = (if hovered { x.left() } else { btn.left() }) - 8.0 - tx;
            let line = |ui: &mut egui::Ui, text: String, font: egui::FontId, c: egui::Color32, y: f32| {
                let mut job = egui::text::LayoutJob::simple_singleline(text, font, c);
                job.wrap = egui::text::TextWrapping::truncate_at_width(w);
                let g = ui.fonts_mut(|f| f.layout_job(job));
                ui.painter().galley(pos2(tx, y - g.size().y / 2.0), g, c);
            };
            line(ui, inv.title.clone(), crate::ds::body(crate::ds::weight::MEDIUM), p.foreground, row.center().y - 8.0);
            let (sub, c) = if self.invites.failed.as_deref() == Some(inv.book_id.as_str()) {
                (tr("Não deu certo. Tente de novo.").to_string(), p.destructive)
            } else {
                let who = inv.inviter_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| inv.inviter.clone());
                (trf("{who} te convidou", &[("who", &who)]), p.muted_fg)
            };
            line(ui, sub, crate::ds::meta(), c, row.center().y + 9.0);
        }
        if let Some((room, yes)) = answer {
            self.invites.failed = None;
            let (path, body) = Invites::request(&room, yes);
            self.invites.busy = Some((room, yes));
            if !self.person_write("invite_answer", String::new(), move |pe| pe.api_post(&path, body)) {
                self.invites.busy = None; // a probe that doesn't write swallowed it
            }
        }
        list.len() as f32 * ROW
    }

    /// The invite's answer landed: gone from the list (and from /api/me, read again); a yes opens the room.
    pub(crate) fn invite_answered(&mut self, r: Result<Value, String>) {
        self.nav.busy = false;
        let Some((room, yes)) = self.invites.busy.take() else { return };
        match r {
            Ok(_) => {
                self.invites.list.retain(|i| i.book_id != room);
                self.tx.send(crate::Cmd::Me).ok();
                if yes {
                    self.open_room(&room);
                }
            }
            Err(e) => {
                eprintln!("error: invite: {e}");
                self.invites.failed = Some(room);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_me_invites_leniently() {
        let me = json!({"invites": [
            {"book_id": "r1", "title": "Vendas", "icon": 3, "inviter": "ana@x.test", "inviter_name": "Ana", "inviter_avatar": 2, "people": 4, "created_at": 1},
            {"book_id": "r2", "title": "Sem nome", "inviter": "bia@x.test", "inviter_name": null, "icon": null},
            {"title": "no id"},
            "junk"
        ]});
        let l = parse(&me);
        assert_eq!(l.iter().map(|i| i.book_id.as_str()).collect::<Vec<_>>(), ["r1", "r2"]);
        assert_eq!((l[0].icon, l[0].inviter_name.as_deref()), (Some(3), Some("Ana")));
        assert_eq!((l[1].icon, l[1].inviter_name.as_deref()), (None, None));
        assert_eq!(faces(&me), [("ana@x.test".to_string(), 2)]);
        // an older server: no invites, nothing drawn
        assert!(parse(&json!({"books": []})).is_empty());
        assert_eq!(Invites { list: l.clone(), ..Default::default() }.height(), 2.0 * ROW);
        // the foot holds MAX rows at most, however many invites wait
        assert_eq!(Invites { list: l.iter().cycle().take(MAX + 4).cloned().collect(), ..Default::default() }.height(), MAX as f32 * ROW);
    }

    #[test]
    fn answers_go_to_the_invite_route() {
        assert_eq!(Invites::request("r1", true), ("/api/books/r1/invite".to_string(), json!({"yes": true})));
        assert_eq!(Invites::request("r1", false).1, json!({"yes": false}));
    }
}
