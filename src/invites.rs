//! What waits for your yes, the web's "Pedidos" in the user center (web app-navigation/Requests.svelte with `center`,
//! AppShell's sidebar foot), one row each right under the update row of every foot (a room's, a DM's, the home's):
//! - a room invite (/api/me `invites`, shared/schemas.ts MeInvite): the room's avatar with the inviter's face on its
//!   corner, the title over "{who} te convidou", Entrar (`POST /api/books/<id>/invite {yes: true}`, then the room
//!   opens);
//! - a message from someone outside your rooms (/api/me `requests`, MeFriendRequest): their face, their name over
//!   their first message, Aceitar (`POST /api/friends {email}`, then the DM it answers opens).
//!
//! × on hover declines either (`{yes: false}` / `DELETE /api/friends/<email>`). One answer at a time; a failure says
//! so on the row. Without it they only reached you by email or on the web: the app's rail lists rooms you are in.

use crate::App;
use crate::ds::button::{Button, Size as BtnSize};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::ds::radius;
use crate::ds::tooltip::DsTooltip;
use crate::theme::Palette;
use egui::{Rect, Sense, Vec2, pos2, vec2};
use serde::Deserialize;
use serde::de::DeserializeOwned;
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

/// Someone outside your rooms who wrote to you (shared/schemas.ts MeFriendRequest): their first message waits for
/// your yes. Their photo comes through avatar.rs `learn_me` (/api/me `requests`).
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Request {
    pub email: String,
    #[serde(default)]
    pub name: Option<String>,
    /// Their first message (none on requests made before Nov 2026).
    #[serde(default)]
    pub msg: Option<String>,
}

/// A message request of yours still waiting (shared/schemas.ts MeSentRequest): listed under "Enviados" in "Nova
/// mensagem" with "esperando resposta" (web NewMessage.svelte `waiting`); one they declined (`declined` 1) is not.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Sent {
    pub email: String,
    #[serde(default)]
    pub declined: u8,
}

/// Which row an answer is for.
#[derive(Clone, Debug, PartialEq, Hash)]
pub enum Key {
    Room(String),
    Dm(String),
}

#[derive(Default)]
pub struct Invites {
    pub list: Vec<Invite>,
    pub requests: Vec<Request>,
    /// Your requests waiting for an answer (not declined), newest first as /api/me has them.
    pub sent: Vec<String>,
    /// The answer on its way: (row, yes).
    busy: Option<(Key, bool)>,
    /// The row whose answer failed.
    failed: Option<Key>,
    /// Seeded by `DECO_INVITES_DEMO`: /api/me leaves it alone.
    demo: bool,
}

/// One row: 48 tall + 2 between, as the update row over it.
pub const ROW: f32 = 50.0;
/// Rows shown at most; the next ones come up as these are answered.
// ponytail: no "+N more" row; add one if people really pile up invites.
pub const MAX: usize = 3;

/// /api/me's `key` list, read leniently: an entry that doesn't read is dropped, a server without it is none.
fn read<T: DeserializeOwned>(me: &Value, key: &str) -> Vec<T> {
    me[key].as_array().map(|l| l.iter().filter_map(|i| serde_json::from_value(i.clone()).ok()).collect()).unwrap_or_default()
}

/// /api/me's room invites, message requests, and your own requests still waiting (`sent`, not declined).
pub fn parse(me: &Value) -> (Vec<Invite>, Vec<Request>, Vec<String>) {
    let sent = read::<Sent>(me, "sent").into_iter().filter(|s| s.declined == 0).map(|s| s.email).collect();
    (read(me, "invites"), read(me, "requests"), sent)
}

/// The inviters' picture versions (`inviter`, `inviter_avatar`), for avatar.rs.
pub fn faces(me: &Value) -> Vec<(String, u64)> {
    let one = |i: &Value| Some((i["inviter"].as_str()?.to_string(), i["inviter_avatar"].as_f64()? as u64));
    me["invites"].as_array().map(|l| l.iter().filter_map(one).collect()).unwrap_or_default()
}

impl Invites {
    fn count(&self) -> usize {
        self.list.len() + self.requests.len()
    }

    /// The height the rows take in a foot.
    pub fn height(&self) -> f32 {
        self.count().min(MAX) as f32 * ROW
    }

    /// `DECO_INVITES_DEMO=1`: two invites and a message request (screenshots), never replaced by /api/me.
    pub fn demo() -> Option<Self> {
        std::env::var_os("DECO_INVITES_DEMO")?;
        let one = |id: &str, title: &str, who: &str, name: &str| Invite {
            book_id: id.into(),
            title: title.into(),
            inviter: who.into(),
            inviter_name: Some(name.into()),
            ..Default::default()
        };
        let list = vec![one("demo1", "Lançamento Q1", "ana@example.test", "Ana Souza"), one("demo2", "Design review", "bia@example.test", "")];
        let requests = vec![Request { email: "caio@example.test".into(), name: Some("Caio Lima".into()), msg: Some("Oi! Vi seu post sobre o app, posso tirar uma dúvida?".into()) }];
        let sent = vec!["dani@example.test".into()];
        Some(Self { list, requests, sent, demo: true, ..Default::default() })
    }

    /// /api/me came: these are the lists now (an answered one is already gone from them).
    pub fn set(&mut self, list: Vec<Invite>, requests: Vec<Request>, sent: Vec<String>) {
        if !self.demo {
            (self.list, self.requests, self.sent) = (list, requests, sent);
        }
    }

    /// `key`'s answer is on its way: rows and Cancelar wait for it.
    pub fn busy(&self) -> bool {
        self.busy.is_some()
    }

    /// Another account (or signed out): no list, and an answer on its way lands on nothing.
    pub fn forget(&mut self) {
        (self.busy, self.failed) = (None, None);
        self.set(vec![], vec![], vec![]);
    }

    /// The request that answers `key`: its path and, for a POST, its body (none: a DELETE).
    pub fn request(key: &Key, yes: bool) -> (String, Option<Value>) {
        match key {
            Key::Room(id) => (format!("/api/books/{id}/invite"), Some(json!({ "yes": yes }))),
            Key::Dm(email) if yes => ("/api/friends".into(), Some(json!({ "email": email }))),
            Key::Dm(email) => (format!("/api/friends/{}", crate::person::url_encode(email)), None),
        }
    }

    /// The rows a foot shows: invites first, then requests, MAX at most.
    fn rows(&self) -> Vec<Row> {
        let rooms = self.list.iter().map(|i| Row {
            key: Key::Room(i.book_id.clone()),
            title: i.title.clone(),
            sub: trf("{who} te convidou", &[("who", i.inviter_name.as_deref().filter(|n| !n.is_empty()).unwrap_or(i.inviter.as_str()))]),
            room: Some((i.title.clone(), i.icon.map(|v| (i.book_id.clone(), v)))),
            face: i.inviter.clone(),
            yes: if crate::i18n::english() { "Join" } else { "Entrar" }, // tr("Entrar") is the sign-in's
        });
        let people = self.requests.iter().map(|q| Row {
            key: Key::Dm(q.email.clone()),
            title: q.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| q.email.clone()),
            sub: q.msg.as_deref().filter(|m| !m.is_empty()).map_or_else(|| tr("quer conversar").to_string(), |m| format!("“{m}”")),
            room: None,
            face: q.email.clone(),
            yes: tr("Aceitar"),
        });
        rooms.chain(people).take(MAX).collect()
    }
}

/// A drawn row: a room (with who invited you on its corner) or a person.
struct Row {
    key: Key,
    title: String,
    sub: String,
    /// The room's title and icon version; none: the row is `face`'s.
    room: Option<(String, Option<(String, u64)>)>,
    face: String,
    yes: &'static str,
}

impl App {
    /// The rows from `top`, between `l` and `r` (a foot's card); the height they took.
    pub(crate) fn invite_rows(&mut self, ui: &mut egui::Ui, l: f32, r: f32, top: f32, p: &Palette) -> f32 {
        let rows = self.invites.rows();
        let busy = self.invites.busy.is_some() || self.nav.busy; // one write at a time, as every person_write
        let mut answer = None;
        for (i, row) in rows.iter().enumerate() {
            let rect = Rect::from_min_max(pos2(l + 4.0, top + 4.0 + i as f32 * ROW), pos2(r - 4.0, top + 52.0 + i as f32 * ROW));
            let hovered = ui.rect_contains_pointer(rect);
            if hovered {
                ui.painter().rect_filled(rect, radius::MD, p.sidebar_accent);
            }
            let tile = Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), Vec2::splat(28.0));
            match &row.room {
                // the room (RoomAvatar) with the inviter's face on its corner, ringed in the foot's colour
                Some((title, icon)) => {
                    crate::avatar::paint_room(ui.ctx(), ui.painter(), tile, title, 8.0, icon.as_ref().map(|(id, v)| (id.as_str(), *v)));
                    let face = Rect::from_center_size(tile.right_bottom() - vec2(2.0, 2.0), Vec2::splat(14.0));
                    ui.painter().circle_filled(face.center(), 8.5, if hovered { p.sidebar_accent } else { p.sidebar });
                    crate::avatar::paint(ui.ctx(), ui.painter(), face, &row.face);
                }
                None => {
                    crate::avatar::paint(ui.ctx(), ui.painter(), tile, &row.face);
                }
            }
            // Entrar / Aceitar (Button xs) at the end, × before it on hover
            let btn = Rect::from_min_size(pos2(rect.right() - 8.0 - 60.0, rect.center().y - 12.0), vec2(60.0, 24.0));
            if ui.new_child(egui::UiBuilder::new().max_rect(btn)).add(Button::new(row.yes).size(BtnSize::Xs).enabled(!busy)).clicked() {
                answer = Some((row.key.clone(), true));
            }
            self.hits.entry("invite_join".into()).or_insert(btn);
            let x = Rect::from_min_size(pos2(btn.left() - 26.0, btn.top()), Vec2::splat(24.0));
            if hovered && !busy {
                let xr = ui.interact(x, egui::Id::new(("invite_decline", &row.key)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tr("Recusar"));
                icons::paint(ui.painter(), x, Icon::X, 14.0, if xr.hovered() { p.foreground } else { p.muted_fg });
                if xr.clicked() {
                    answer = Some((row.key.clone(), false));
                }
            }
            self.hits.entry("invite_decline".into()).or_insert(x);
            // the title (14 medium) over who invited you / their message, or why the answer failed
            let tx = tile.right() + 10.0;
            let w = (if hovered { x.left() } else { btn.left() }) - 8.0 - tx;
            let line = |ui: &mut egui::Ui, text: String, font: egui::FontId, c: egui::Color32, y: f32| {
                let mut job = egui::text::LayoutJob::simple_singleline(text, font, c);
                job.wrap = egui::text::TextWrapping::truncate_at_width(w);
                let g = ui.fonts_mut(|f| f.layout_job(job));
                ui.painter().galley(pos2(tx, y - g.size().y / 2.0), g, c);
            };
            line(ui, row.title.clone(), crate::ds::body(crate::ds::weight::MEDIUM), p.foreground, rect.center().y - 8.0);
            let (sub, c) = if self.invites.failed.as_ref() == Some(&row.key) {
                (tr("Não deu para responder ao convite.").to_string(), p.destructive)
            } else {
                (row.sub.clone(), p.muted_fg)
            };
            line(ui, sub, crate::ds::meta(), c, rect.center().y + 9.0);
        }
        if let Some((key, yes)) = answer {
            self.invite_answer(key, yes);
        }
        rows.len() as f32 * ROW
    }

    /// Answers `key`: yes or no to an invite or a request, or (`Key::Dm`, no) cancels a request of yours (web
    /// accountApi.dismiss: the same `DELETE /api/friends/<email>`).
    pub(crate) fn invite_answer(&mut self, key: Key, yes: bool) {
        self.invites.failed = None;
        let (path, body) = Invites::request(&key, yes);
        self.invites.busy = Some((key, yes));
        let sent = self.person_write("invite_answer", String::new(), move |pe| match body {
            Some(body) => pe.api_post(&path, body),
            None => pe.api_delete(&path),
        });
        if !sent {
            self.invites.busy = None; // a probe that doesn't write swallowed it
        }
    }

    /// The answer landed: the row is gone (and /api/me is read again); a yes opens the room, or the DM it answers.
    pub(crate) fn invite_answered(&mut self, r: Result<Value, String>) {
        self.nav.busy = false;
        let Some((key, yes)) = self.invites.busy.take() else { return };
        match r {
            Ok(v) => {
                self.tx.send(crate::Cmd::Me).ok();
                let open = match &key {
                    Key::Room(id) => {
                        // a yes: on the rail now, with its icon, as onboarding's join; /api/me brings the rest of it
                        if let Some(i) = self.invites.list.iter().find(|i| i.book_id == *id).filter(|_| yes)
                            && !self.rooms.iter().any(|r| r.room_id == *id)
                        {
                            self.rooms.push(crate::api::RoomRef { room_id: id.clone(), title: i.title.clone(), icon: i.icon, ..Default::default() });
                        }
                        self.invites.list.retain(|i| i.book_id != *id);
                        if yes {
                            crate::avatar::joined(id);
                        }
                        Some(id.clone())
                    }
                    Key::Dm(email) => {
                        self.invites.requests.retain(|q| q.email != *email); // Cmd::Me brings the new DM
                        self.invites.sent.retain(|s| s != email);
                        v["id"].as_str().map(str::to_string)
                    }
                };
                if let Some(room) = open.filter(|_| yes) {
                    self.open_room(&room);
                }
            }
            Err(e) => {
                eprintln!("error: answer {key:?}: {e}");
                self.invites.failed = Some(key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn sent_lists_the_requests_still_waiting() {
        let me = json!({"sent": [
            {"email": "ana@x.test", "msg": "oi", "declined": 0},
            {"email": "bia@x.test", "msg": null, "declined": 1},
            {"email": "caio@x.test"}
        ]});
        let (_, _, sent) = super::parse(&me);
        assert_eq!(sent, vec!["ana@x.test".to_string(), "caio@x.test".to_string()], "a declined one is not waiting");
        assert!(super::parse(&json!({})).2.is_empty(), "a server without `sent`: none");
    }

    #[test]
    fn cancel_is_the_requests_delete() {
        let (path, body) = super::Invites::request(&super::Key::Dm("ana@x.test".into()), false);
        assert_eq!(path, "/api/friends/ana%40x.test");
        assert!(body.is_none());
    }
}
