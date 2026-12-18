//! A room's menu and its dialogs, as the web's (app-navigation/RoomMenu.svelte, AppNavigationDialogs.svelte,
//! TintPicker.svelte; chat-ux navigation.room-menu, edit-room, leave-archive). A right click on a room in the rail
//! (or on a DM row) opens it at the pointer: Marcar como lido, Editar sala…, Mover ▸ (folders.rs), Copiar link da
//! sala, Arquivar and, for a room you don't own, Sair da sala; for one you own, Apagar sala (for everyone). A DM gets Marcar como lido, Copiar link da conversa
//! and Arquivar conversa (not "Você"). The desktop adds its own Notificações ▸ Tudo / Só @menções / Nada (mute.rs),
//! also in a folder's menu.
//!
//! Writes as the person, the web's routes: `POST /api/books/<id>/read`, `/tint {tint}`, `/icon` (a 128×128 PNG, or
//! `{}` to take it off), `/archive {archived: true}`, `/leave`, `DELETE /api/books/<id>` (decocms/chat#1147); the name is the room's `title` command (`room.command`
//! over `/api/rpc`), and "Editar sala…" on another room opens it first, as the web's. Each answer reads /api/me again
//! (the server also pokes `/realtime`). "Copiado" / a refusal shows as the web's pill at the window's foot for 2.5 s.

use crate::api::RoomRef;
use crate::ds::button::{Button, Variant};
use crate::ds::dialog::Dialog;
use crate::ds::input;
use crate::ds::menu::{Item as MenuItem, MenuUi};
use crate::ds::tooltip::DsTooltip;
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::mute::{self, Level};
use crate::rail;
use crate::theme::Palette;
use crate::{App, Cmd, avatar};
use egui::{Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// The menu's width (`w-56`).
pub const WIDTH: f32 = 224.0;
/// How long the foot's pill stays (RoomMenu's `say`).
const NOTICE: Duration = Duration::from_millis(2500);

#[derive(Default)]
pub struct RoomMenuUi {
    pub dialog: Option<RoomDialog>,
    /// "Copiado", or why a change didn't go through, with when it was said, and whether it offers "Desfazer"
    /// ("Thread deletada", thread_actions.rs: 5 s instead of NOTICE).
    notice: Option<(String, Instant, bool)>,
    /// "Editar sala…" on a room that wasn't open: its dialog opens once the room is.
    edit_after_open: Option<String>,
    /// DECO_NAV (screenshots): a state held open, `search:<query>`, `menu:<id>`, `edit:<id>`, `archive:<id>`, `leave:<id>`, `delete:<id>`, `copied:<id>`, `guide:`, `company:`.
    pub hold: Option<(String, String)>,
    /// The rail's 📖 asked `/guide`, not answered yet.
    guide_wait: bool,
    /// Stars clicked that /api/me doesn't show yet (web rooms/session `starred`): room → on. The star shows them at
    /// once; /api/me agreeing drops them (`settle_stars`), a refusal drops them all (the star goes back).
    pub stars: HashMap<String, bool>,
    /// Rooms deleted for everyone from here ("Apagar sala"): a late read of one is dropped (main.rs `Ev::Room`).
    pub deleted: HashSet<String>,
}

impl RoomMenuUi {
    pub fn new() -> Self {
        let hold = std::env::var("DECO_NAV").ok().and_then(|v| v.split_once(':').map(|(a, b)| (a.to_string(), b.to_string())));
        RoomMenuUi { hold, ..Default::default() }
    }

    /// DECO_NAV's state isn't on screen yet (the screenshot waits): its room hasn't come with /api/me, or its dialog
    /// hasn't opened. A kind this file doesn't hold never waits.
    pub fn pending(&self, rooms: &[RoomRef]) -> bool {
        match &self.hold {
            Some((k, id)) if HELD_MENUS.contains(&k.as_str()) => !rooms.iter().any(|r| r.room_id == *id),
            Some((k, _)) if HELD_DIALOGS.contains(&k.as_str()) => true,
            _ => self.edit_after_open.is_some() || self.guide_wait,
        }
    }

    /// The rail tile whose menu DECO_NAV holds open (`menu`, or `menu-move` with Mover's submenu open too).
    pub fn held_menu(&self, room: &str) -> bool {
        self.hold.as_ref().is_some_and(|(k, id)| HELD_MENUS.contains(&k.as_str()) && id == room)
    }

    fn held_move(&self, room: &str) -> bool {
        self.hold.as_ref().is_some_and(|(k, id)| k == "menu-move" && id == room)
    }

    fn held_levels(&self, room: &str) -> bool {
        self.hold.as_ref().is_some_and(|(k, id)| k == "menu-notify" && id == room)
    }
}

/// DECO_NAV kinds: a rail menu held open (no wait once its room is listed), a dialog, notice or ⌘K it opens (waits
/// until room_overlays opens it and drops the hold).
const HELD_MENUS: [&str; 3] = ["menu", "menu-move", "menu-notify"];
const HELD_DIALOGS: [&str; 8] = ["edit", "archive", "leave", "delete", "copied", "search", "guide", "company"];

pub enum RoomDialog {
    /// `tint_was`: the rail's tint before the last pick, put back if the server refuses it. `focus`: the name field
    /// asks for the keys once, when the dialog opens.
    Edit { id: String, name: String, busy: bool, error: Option<String>, icon_busy: bool, tint_busy: bool, tint_was: Option<String>, focus: bool },
    Archive { id: String, dm: bool, busy: bool, error: Option<String> },
    Leave { id: String, busy: bool, error: Option<String> },
    /// "Apagar sala": its owner deletes the room for everyone.
    Delete { id: String, busy: bool, error: Option<String> },
}

impl RoomDialog {
    fn id(&self) -> &str {
        match self {
            RoomDialog::Edit { id, .. } | RoomDialog::Archive { id, .. } | RoomDialog::Leave { id, .. } | RoomDialog::Delete { id, .. } => id,
        }
    }
}

/// What the menu shows for a room (pure: the unit tests check the web's rules).
#[derive(Debug, PartialEq)]
pub struct Shown {
    pub read: bool,
    pub edit: bool,
    pub archive: Option<&'static str>,
    pub leave: bool,
    pub delete: bool,
    pub link: &'static str,
    /// The star's item and Webhooks: a room or a group conversation, never a DM (the web's `!room.dm`).
    pub star: bool,
    pub hooks: bool,
}

/// RoomMenu's rules: "Marcar como lido" only with news or a wait (also when its level hides them); a room has Editar / Mover / Arquivar and, when
/// someone else made it, Sair, when you made it, Apagar sala (never a DM or a group: those are only archived); a DM
/// has "Arquivar conversa" unless it is your own ("Você").
pub fn shown(r: &RoomRef, dm: bool, own_dm: bool, me: &str) -> Shown {
    let dm = dm || crate::chat_channel::is_id(&r.room_id);
    let conversation = dm || r.group || crate::live::is_dm_id(&r.room_id);
    Shown {
        read: r.unread.is_some() || r.waits > 0 || r.hidden.as_ref().is_some_and(|h| h.any()),
        edit: !dm,
        archive: if !dm { Some("Arquivar") } else if !own_dm { Some("Arquivar conversa") } else { None },
        leave: !dm && !r.owner.is_empty() && r.owner != me,
        delete: !conversation && !r.owner.is_empty() && r.owner == me,
        link: if dm { "Copiar link da conversa" } else { "Copiar link da sala" },
        star: !dm,
        hooks: !dm,
    }
}

/// "Apagar sala"'s request (decocms/chat#1147): `DELETE /api/books/<id>`, as the person.
pub fn delete_path(id: &str) -> String {
    format!("/api/books/{}", crate::person::url_encode(id))
}

/// The server's answer to "Apagar sala": deleted, or the short line the confirm shows. 400 (a DM or a group) and 403
/// (not the owner) say why in the server's words; 404 with the server's words = the room is already gone; a 404
/// without them, a 405 or a 2xx that isn't the route's `{ok: true}` = a server without the route yet (before
/// decocms/chat#1147 is deployed).
pub fn delete_answer(status: u16, body: &Value) -> Result<(), String> {
    let said = body["error"].as_str().filter(|e| !e.trim().is_empty()).map(String::from);
    match status {
        200..=299 if body["ok"] == true => Ok(()),
        400 => Err(said.unwrap_or_else(|| tr("Uma conversa não pode ser apagada, só arquivada.").into())),
        403 => Err(said.unwrap_or_else(|| tr("Só o dono da sala pode apagar a sala.").into())),
        404 if said.as_deref().is_some_and(|e| e != "not found") => Err(said.unwrap_or_default()),
        200..=299 | 404 | 405 => Err(tr("Este servidor ainda não apaga salas.").into()),
        _ => Err(said.unwrap_or_else(|| tr("Não deu certo. Tente de novo.").into())),
    }
}

/// "Apagar sala" as the person: the request and what its answer means.
pub fn delete_room(pe: &mut crate::person::Person, id: &str) -> anyhow::Result<Value> {
    let (status, body) = pe.api_delete_status(&delete_path(id))?;
    delete_answer(status, &body).map(|()| json!({ "id": id })).map_err(anyhow::Error::msg)
}

/// The writes whose answers `room_wrote` takes (panels.rs nav_frame hands them over).
pub fn answers(kind: &str) -> bool {
    matches!(kind, "room_read" | "room_tint" | "room_favorite" | "room_icon" | "room_title") || drops_room(kind)
}

/// Writes after which the room is off your rail (archived, left, deleted for everyone).
pub fn drops_room(kind: &str) -> bool {
    matches!(kind, "room_archive" | "room_leave" | "room_delete")
}

/// The room a write that drops one acted on: the id its closure answered with (`{id}`), so a dialog closed or
/// replaced while the write was on its way never decides which room goes.
pub fn written_room(r: &Result<Value, String>) -> Option<String> {
    r.as_ref().ok()?["id"].as_str().filter(|id| !id.is_empty()).map(String::from)
}

/// A room gone from your rail: out of the rooms, the DMs and the groups.
pub fn drop_room(rooms: &mut Vec<RoomRef>, dms: &mut Vec<(RoomRef, String)>, groups: &mut Vec<crate::groups::Group>, id: &str) {
    rooms.retain(|r| r.room_id != id);
    dms.retain(|(r, _)| r.room_id != id);
    groups.retain(|g| g.room.room_id != id);
}

/// A picked image as the web's roomIconPng: fitted into 128×128 (aspect kept, centred), transparent around it, PNG.
pub fn icon_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let img = image::load_from_memory(bytes).map_err(|_| "image unavailable".to_string())?;
    let (w, h) = (img.width().max(1) as f32, img.height().max(1) as f32);
    let s = (128.0 / w).min(128.0 / h);
    let (nw, nh) = (((w * s).round() as u32).clamp(1, 128), ((h * s).round() as u32).clamp(1, 128));
    let fit = img.resize_exact(nw, nh, image::imageops::FilterType::Lanczos3).to_rgba8();
    let mut out = image::RgbaImage::new(128, 128);
    image::imageops::overlay(&mut out, &fit, ((128 - nw) / 2) as i64, ((128 - nh) / 2) as i64);
    let mut png = std::io::Cursor::new(Vec::new());
    out.write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(png.into_inner())
}

/// Whether a room is in your Favoritos (web home/model isFavorite): a star clicked and not confirmed yet wins over
/// /api/me's `favorite_at`.
pub fn is_favorite(r: &RoomRef, pending: Option<bool>) -> bool {
    pending.unwrap_or(r.favorite_at.is_some())
}

/// /api/me came: the stars it now shows as clicked are confirmed, and a room no longer listed drops its star.
pub fn settle_stars(stars: &mut HashMap<String, bool>, rooms: &[RoomRef], groups: &[crate::groups::Group]) {
    stars.retain(|id, on| rooms.iter().chain(groups.iter().map(|g| &g.room)).find(|r| r.room_id == *id).is_some_and(|r| r.favorite_at.is_some() != *on));
}

/// The star's icon and tooltip (web FavoriteStar): filled with "Tirar dos favoritos" when on.
pub fn star_look(on: bool) -> (Icon, &'static str) {
    if on { (Icon::StarFilled, "Tirar dos favoritos") } else { (Icon::Star, "Favoritar sala") }
}

/// Notificações ▸ its three levels, a ✓ on `current`: the one picked.
pub fn levels_menu(m: &mut MenuUi, current: Level) -> Option<Level> {
    let mut picked = None;
    for level in Level::EVERY {
        if m.item(MenuItem::new(tr(level.label())).checked(level == current)).clicked() {
            picked = Some(level);
        }
    }
    picked
}

/// The Notificações row of a menu: the bell (crossed out when the level is quiet) and the level after its name.
pub fn levels_item(current: Level) -> MenuItem {
    MenuItem::new(tr("Notificações")).icon(if current.quiet() { Icon::BellOff } else { Icon::Bell }).detail(tr(current.label()))
}

/// The web's link to a room (`targetHref({roomId})`): `<origin>/b/<id>`.
pub fn room_link(origin: &str, id: &str) -> String {
    format!("{}/b/{id}", origin.trim_end_matches('/'))
}

/// The web's homeIssue for a write's refusal: what the server said, else a plain line.
pub(crate) fn issue(e: &str) -> String {
    if e.contains("403") || e.to_lowercase().contains("forbidden") {
        tr("Você não tem permissão pra isso.").into()
    } else if e.trim().is_empty() {
        tr("Não deu certo. Tente de novo.").into()
    } else {
        e.to_string()
    }
}

impl App {
    /// The room's menu (RoomMenu.svelte), into an open context menu. `dm`: a DM row; `own_dm`: your own ("Você").
    pub(crate) fn room_menu_items(&mut self, m: &mut MenuUi, r: &RoomRef, dm: bool, own_dm: bool, p: &Palette) {
        let s = shown(r, dm, own_dm, &self.me_email());
        let id = r.room_id.clone();
        if m.item(MenuItem::new(tr("Marcar como lido")).icon(Icon::CircleCheck).enabled(s.read)).clicked() {
            self.room_menu_mark_read(&id);
        }
        if s.edit {
            m.separator();
            if m.item(MenuItem::new(tr("Editar sala…")).icon(Icon::Pencil)).clicked() {
                self.ask_edit(&id);
            }
            // Mover is the rail's: a group conversation is not there
            if !r.group {
                if self.room_menu.held_move(&id) {
                    m.open_submenu();
                }
                m.submenu(MenuItem::new(tr("Mover")).icon(Icon::SwitchVertical), |m| self.move_menu(m, &id, p));
            }
        }
        m.separator();
        if s.star {
            let (icon, label) = star_look(is_favorite(r, self.room_menu.stars.get(&id).copied()));
            let star = m.item(MenuItem::new(tr(label)).icon(icon));
            self.hits.insert("room_menu_star".into(), star.rect);
            if star.clicked() {
                self.toggle_favorite(&id);
            }
        }
        if m.item(MenuItem::new(tr(s.link)).icon(Icon::Link)).clicked() {
            self.copy_link(&id);
        }
        if s.hooks {
            let hooks = m.item(MenuItem::new(tr("Webhooks")).icon(Icon::Zap));
            self.hits.insert("room_menu_hooks".into(), hooks.rect);
            if hooks.clicked() {
                self.open_thread_hooks(&id, "main");
            }
        }
        // the desktop's own: the room's notification level (mute.rs)
        self.levels_submenu(m, &id);
        if s.archive.is_some() || s.leave || s.delete {
            m.separator();
        }
        if let Some(a) = s.archive {
            if m.item(MenuItem::new(tr(a)).icon(Icon::Archive).destructive().solid()).clicked() {
                self.room_menu.dialog = Some(RoomDialog::Archive { id: id.clone(), dm, busy: false, error: None });
            }
        }
        if s.leave && m.item(MenuItem::new(tr("Sair da sala")).icon(Icon::LogOut).destructive().solid()).clicked() {
            self.room_menu.dialog = Some(RoomDialog::Leave { id: id.clone(), busy: false, error: None });
        }
        if s.delete && m.item(MenuItem::new(tr("Apagar sala")).icon(Icon::Trash).destructive().solid()).clicked() {
            self.room_menu.dialog = Some(RoomDialog::Delete { id, busy: false, error: None });
        }
    }

    /// Notificações ▸ for a room (its menu on the rail or a DM row).
    pub(crate) fn levels_submenu(&mut self, m: &mut MenuUi, room: &str) {
        let current = self.notify.level(room);
        if self.room_menu.held_levels(room) {
            m.open_submenu();
        }
        if let Some(Some(level)) = m.submenu(levels_item(current), |m| levels_menu(m, current)) {
            self.notify.set_level(room, level);
            self.apply_levels();
        }
    }

    /// The levels on the rail's data (mute.rs): each room's and DM's marks at its level, the folders and DMs the
    /// notifier needs, and the numbers. Runs when the rooms come and when a level changes.
    pub(crate) fn apply_levels(&mut self) {
        let folders: HashMap<String, String> = self.rooms.iter().filter_map(|r| Some((r.room_id.clone(), r.rail_folder.clone()?))).collect();
        let mut dms: HashSet<String> = self.dms.iter().map(|(r, _)| r.room_id.clone()).collect();
        dms.extend(self.own_dm_ref.iter().map(|r| r.room_id.clone()));
        if !self.own_dm.is_empty() {
            dms.insert(self.own_dm.clone());
        }
        self.notify.rooms(folders, dms);
        for r in self.rooms.iter_mut() {
            let dm = crate::live::is_dm_id(&r.room_id);
            mute::apply(r, self.notify.level(&r.room_id), dm);
        }
        for r in self.dms.iter_mut().map(|(r, _)| r).chain(self.own_dm_ref.iter_mut()) {
            mute::apply(r, self.notify.level(&r.room_id), true);
        }
        for g in self.groups.iter_mut() {
            let level = self.notify.level(&g.room.room_id);
            mute::apply(&mut g.room, level, false);
        }
        self.recount();
    }

    /// The tray's number (the cube, the Caixa de entrada row, the Dock and the window's title): the conversations
    /// unread for you, the sum of /api/me `counts` per room (notify::tray_count, web appBadge.ts), Nada rooms' left out
    /// (mute.rs; the Inbox still lists them). Before the rooms came (the notify demo): one per conversation with a `u`
    /// wait, as live.rs `needs_you` reads an older server.
    pub(crate) fn recount(&mut self) {
        let rooms = self.rooms.iter().chain(self.dms.iter().map(|(r, _)| r)).chain(self.groups.iter().map(|g| &g.room)).chain(self.own_dm_ref.iter());
        let mut n = crate::notify::tray_count(rooms);
        if self.rooms.is_empty() && self.dms.is_empty() && self.groups.is_empty() {
            let unread: std::collections::HashSet<(&str, &str)> = self
                .waits
                .iter()
                .filter(|w| w.r#ref.starts_with('u') && self.notify.level(&w.book_id).alerts_for_you())
                .map(|w| (w.book_id.as_str(), w.thread.as_str()))
                .collect();
            n = unread.len() as u32;
        }
        self.waiting = n;
    }

    /// "Marcar como lido": the dot and what waits on you there go now (web rooms.read: the cube's count too); the
    /// server keeps it for your other devices.
    fn room_menu_mark_read(&mut self, id: &str) {
        for r in self.rooms.iter_mut().chain(self.dms.iter_mut().map(|(r, _)| r)).chain(self.groups.iter_mut().map(|g| &mut g.room)).chain(self.own_dm_ref.iter_mut()).filter(|r| r.room_id == id) {
            (r.unread, r.fresh, r.new_messages, r.waits, r.hidden) = (None, 0, 0, 0, None);
        }
        self.waits.retain(|w| w.book_id != id);
        self.thread_counts.remove(id);
        self.recount();
        let id = id.to_string();
        self.person_write("room_read", id.clone(), move |pe| pe.api_post(&format!("/api/books/{id}/read"), json!({})));
    }

    /// The star on the room's name (web FavoriteStar): the room joins or leaves your Favoritos, `POST
    /// /api/books/<id>/favorite {favorite}`. The star changes at once (`stars`).
    pub(crate) fn toggle_favorite(&mut self, id: &str) {
        let Some(r) = self.rooms.iter().chain(self.groups.iter().map(|g| &g.room)).find(|r| r.room_id == id) else { return };
        let on = !is_favorite(r, self.room_menu.stars.get(id).copied());
        self.room_menu.stars.insert(id.to_string(), on);
        let id = id.to_string();
        self.person_write("room_favorite", format!("{id} {on}"), move |pe| pe.api_post(&format!("/api/books/{id}/favorite"), json!({ "favorite": on })));
    }

    /// "Editar sala…": its dialog; a room that isn't open opens first, as the web's (then the dialog, once `/realtime` is up).
    pub(crate) fn ask_edit(&mut self, id: &str) {
        if self.room_id.as_deref() != Some(id) || self.nav.home {
            self.room_menu.edit_after_open = Some(id.into());
            self.open_room(id);
            return;
        }
        let name = self.rooms.iter().chain(self.groups.iter().map(|g| &g.room)).find(|r| r.room_id == id).map(|r| r.title.clone()).unwrap_or_default();
        self.room_menu.dialog = Some(RoomDialog::Edit { id: id.into(), name, busy: false, error: None, icon_busy: false, tint_busy: false, tint_was: None, focus: true });
    }

    pub(crate) fn copy_link(&mut self, id: &str) {
        let link = room_link(&crate::jobs::origin(), id);
        self.nav.copied = Some(link.clone());
        let ok = arboard::Clipboard::new().and_then(|mut c| c.set_text(link)).is_ok();
        self.say(tr(if ok { "Copiado" } else { "Não consegui copiar o link." }));
    }

    /// The rail's 📖 (web RailButton book-open-01 → `/guide`): your "deco.chat docs" room, made or brought up to this
    /// version by the server, which redirects to it.
    pub(crate) fn open_guide(&mut self) {
        if self.room_menu.guide_wait {
            return; // asked already: one GET /guide at a time
        }
        self.room_menu.guide_wait = self.person_write("guide", String::new(), |pe| Ok(json!({ "url": pe.landing("/guide")? })));
    }

    /// `/guide` answered: open the room it went to (and read /api/me, where a new guide room shows up).
    pub(crate) fn guide_opened(&mut self, r: Result<Value, String>) {
        (self.nav.busy, self.room_menu.guide_wait) = (false, false);
        let url = r.as_ref().ok().and_then(|v| v["url"].as_str()).unwrap_or("").to_string();
        match crate::links::route(&url, &crate::jobs::origin(), None) {
            Some(crate::links::Route::Room(t)) => {
                self.follow(t);
                self.tx.send(Cmd::Me).ok();
            }
            _ => self.say(r.err().map(|e| issue(&e)).unwrap_or_else(|| tr("Não deu pra abrir o guia.").into())),
        }
    }

    pub(crate) fn say(&mut self, text: impl Into<String>) {
        self.room_menu.notice = Some((text.into(), Instant::now(), false));
    }

    /// A notice with "Desfazer" (thread_menu.rs `thread_undo`), for thread_actions.rs UNDO.
    pub(crate) fn say_undo(&mut self, text: impl Into<String>) {
        self.room_menu.notice = Some((text.into(), Instant::now(), true));
    }

    /// A room-menu write answered (panels.rs nav_frame).
    pub(crate) fn room_wrote(&mut self, kind: &str, r: Result<Value, String>) {
        self.nav.busy = false;
        let ok = r.is_ok();
        let err = r.as_ref().err().map(|e| issue(e));
        match (kind, self.room_menu.dialog.as_mut()) {
            ("room_icon", Some(RoomDialog::Edit { icon_busy, error, .. })) => (*icon_busy, *error) = (false, err.clone()),
            ("room_tint", Some(RoomDialog::Edit { id, tint_busy, error, tint_was, .. })) => {
                (*tint_busy, *error) = (false, err.clone());
                // refused (403, no network): the rail goes back to the tint it had
                if let (true, Some(r)) = (err.is_some(), self.rooms.iter_mut().find(|r| r.room_id == *id)) {
                    r.tint = tint_was.take();
                }
            }
            ("room_favorite", _) => {
                // refused: the stars go back to what /api/me says
                if let Some(e) = &err {
                    self.room_menu.stars.clear();
                    self.say(e.clone());
                }
            }
            ("room_title", Some(RoomDialog::Edit { busy, error, .. })) => (*busy, *error) = (false, err.clone()),
            ("room_archive", Some(RoomDialog::Archive { busy, error, .. }) | Some(RoomDialog::Leave { busy, error, .. }))
            | ("room_leave", Some(RoomDialog::Leave { busy, error, .. }))
            | ("room_delete", Some(RoomDialog::Delete { busy, error, .. })) => (*busy, *error) = (false, err.clone()),
            _ => {
                if let Some(e) = &err {
                    self.say(e.clone());
                }
            }
        }
        if ok {
            let written = written_room(&r);
            if kind == "room_title" || drops_room(kind) {
                // the dialog closes only when it is still the one of the room written
                let mine = self.room_menu.dialog.as_ref().is_some_and(|d| written.as_deref().is_none_or(|w| d.id() == w));
                let shown = if mine { self.room_menu.dialog.take().map(|d| d.id().to_string()) } else { None };
                let gone = if drops_room(kind) { written.or(shown) } else { None };
                if let Some(id) = gone {
                    // archived, left or deleted: off the rail now; the open room goes home
                    drop_room(&mut self.rooms, &mut self.dms, &mut self.groups, &id);
                    let open = self.room_id.as_deref() == Some(id.as_str());
                    if open {
                        self.go_home(false);
                    }
                    self.forget_room(&id);
                    if kind == "room_delete" {
                        // deleted for everyone: nothing of it stays on this computer (cache, switcher)
                        self.room_menu.deleted.insert(id.clone());
                        self.cache.forget(&id);
                        self.switcher.mru.retain(|r| *r != id);
                        if open && self.room.as_ref().is_some_and(|r| r.room_id == id) {
                            self.room = None;
                        }
                    }
                }
            }
            self.tx.send(Cmd::Me).ok();
        } else if kind == "room_delete" {
            self.tx.send(Cmd::Me).ok(); // a room already deleted elsewhere (404) leaves the rail with /api/me
        }
    }

    /// Once a frame: DECO_NAV's held state, "Editar sala…" after its room opened, the dialogs and the foot's pill.
    pub(crate) fn room_overlays(&mut self, ctx: &egui::Context, p: &Palette) {
        // DECO_NAV=search:<query>: ⌘K open on that query, once /api/me's rooms are here
        // DECO_NAV=company: Salas da empresa open, once /api/me is here
        if self.room_menu.hold.as_ref().is_some_and(|(k, _)| k == "company") && self.company_hold() {
            self.room_menu.hold = None;
        }
        // DECO_NAV=guide: the rail's 📖, once /api/me is here
        if self.room_menu.hold.as_ref().is_some_and(|(k, _)| k == "guide") && !self.rooms.is_empty() {
            self.room_menu.hold = None;
            self.open_guide();
        }
        if let Some((_, q)) = self.room_menu.hold.clone().filter(|(k, _)| k == "search" && !self.rooms.is_empty()) {
            self.room_menu.hold = None;
            self.nav.search.open();
            self.nav.search.query = q;
            self.nav.search.edited();
        }
        if let Some((k, id)) = self.room_menu.hold.clone().filter(|_| self.rooms.iter().any(|r| self.room_menu.hold.as_ref().is_some_and(|(_, h)| *h == r.room_id))) {
            match k.as_str() {
                "edit" => {
                    self.room_menu.hold = None;
                    self.ask_edit(&id);
                }
                "archive" => (self.room_menu.hold, self.room_menu.dialog) = (None, Some(RoomDialog::Archive { dm: id.starts_with("dm"), id, busy: false, error: None })),
                "leave" => (self.room_menu.hold, self.room_menu.dialog) = (None, Some(RoomDialog::Leave { id, busy: false, error: None })),
                "delete" => (self.room_menu.hold, self.room_menu.dialog) = (None, Some(RoomDialog::Delete { id, busy: false, error: None })),
                "copied" => {
                    self.room_menu.hold = None;
                    self.say(tr("Copiado"));
                }
                _ => {}
            }
        }
        if let Some(id) = self.room_menu.edit_after_open.clone() {
            if self.room_id.as_deref() == Some(id.as_str()) && self.room.as_ref().is_some_and(|r| r.live.as_ref().is_some_and(|l| l.connected)) {
                self.room_menu.edit_after_open = None;
                self.ask_edit(&id);
            }
        }
        self.room_dialog(ctx, p);
        self.notice_pill(ctx, p);
    }

    /// The web's status pill: `bottom-4`, centred, rounded-full, `bg-foreground text-background px-4 py-2 text-sm shadow-lg`.
    /// With "Desfazer" (a thread just deleted): the button after the text (`gap-3`, `pl-4 pr-1.5 py-1.5`), for 5 s; a
    /// click on it closes the notice and brings the thread back (thread_menu.rs `thread_undo`).
    fn notice_pill(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some((text, at, undo)) = self.room_menu.notice.clone() else { return };
        let life = if undo { crate::thread_actions::UNDO } else { NOTICE };
        let left = life.saturating_sub(at.elapsed());
        if left.is_zero() && self.screenshot.is_none() {
            self.room_menu.notice = None;
            return;
        }
        ctx.request_repaint_after(left.max(Duration::from_millis(16)));
        let screen = ctx.content_rect();
        let font = crate::ds::font(14.0, crate::ds::weight::REGULAR);
        if !undo {
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("room_notice")));
            let galley = painter.layout_no_wrap(text, font, p.background);
            let size = galley.size() + vec2(32.0, 16.0);
            let rect = Rect::from_center_size(pos2(screen.center().x, screen.bottom() - 16.0 - size.y / 2.0), size);
            painter.extend(crate::ds::elevation::outer(rect, rect.height() / 2.0, &crate::ds::elevation::SHADOW_LG));
            painter.rect_filled(rect, rect.height() / 2.0, p.foreground);
            painter.galley(rect.center() - galley.size() / 2.0, galley, p.background);
            self.hits.insert("room_notice".into(), rect);
            return;
        }
        // laid out first: the area sits on the pill alone (only it takes the pointer)
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("room_notice_undo_area")));
        let galley = painter.layout_no_wrap(text, font, p.background);
        let label = painter.layout_no_wrap(tr("Desfazer").into(), crate::ds::font(14.0, crate::ds::weight::MEDIUM), p.background);
        // a small ghost button (h-7, px-2.5) inside the pill
        let button = vec2(label.size().x + 20.0, 28.0);
        let size = vec2(16.0 + galley.size().x + 12.0 + button.x + 6.0, button.y + 12.0);
        let rect = Rect::from_center_size(pos2(screen.center().x, screen.bottom() - 16.0 - size.y / 2.0), size);
        let b = Rect::from_min_size(pos2(rect.right() - 6.0 - button.x, rect.center().y - button.y / 2.0), button);
        self.hits.insert("room_notice".into(), rect);
        self.hits.insert("room_notice_undo".into(), b);
        let clicked = egui::Area::new(egui::Id::new("room_notice_undo_area")).order(egui::Order::Tooltip).fixed_pos(rect.min).show(ctx, |ui| {
            ui.allocate_exact_size(rect.size(), Sense::hover());
            let painter = ui.painter();
            painter.extend(crate::ds::elevation::outer(rect, rect.height() / 2.0, &crate::ds::elevation::SHADOW_LG));
            painter.rect_filled(rect, rect.height() / 2.0, p.foreground);
            painter.galley(pos2(rect.left() + 16.0, rect.center().y - galley.size().y / 2.0), galley, p.background);
            let r = ui.interact(b, egui::Id::new("room_notice_undo"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(b, b.height() / 2.0, p.background.gamma_multiply(if r.hovered() { 0.24 } else { 0.14 }));
            ui.painter().galley(b.center() - label.size() / 2.0, label, p.background);
            r.clicked()
        }).inner;
        if clicked {
            self.room_menu.notice = None;
            self.thread_undo();
        }
    }

    fn room_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(mut d) = self.room_menu.dialog.take() else { return };
        // the room not (yet) in the lists (/api/me on its way, or between two reads): keep the dialog for the next frame
        let Some(room) = self.rooms.iter().chain(self.dms.iter().map(|(r, _)| r)).chain(self.groups.iter().map(|g| &g.room)).find(|r| r.room_id == d.id()).cloned() else {
            self.room_menu.dialog = Some(d);
            return;
        };
        let mut close = false;
        let modal = match &mut d {
            RoomDialog::Edit { id, name, busy, error, icon_busy, tint_busy, tint_was, focus } => {
                let m = Dialog::new("room_edit").title(tr("Editar sala")).show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                // the icon (ImagePicker: a click picks an image; "Tirar ícone" when it has one)
                ui.horizontal(|ui| {
                    let (cell, resp) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::click());
                    let resp = resp.ds_tooltip(tr("Trocar ícone")).on_hover_cursor(egui::CursorIcon::PointingHand);
                    avatar::paint_room(ui.ctx(), ui.painter(), cell, &room.title, 14.0, room.icon.map(|v| (room.room_id.as_str(), v)));
                    if *icon_busy {
                        ui.painter().rect_filled(cell, 14.0, p.foreground.gamma_multiply(0.5));
                    }
                    // the camera badge: size-5, -1 off the corner, background + border + shadow-xs
                    let badge = Rect::from_center_size(cell.right_bottom() - vec2(6.0, 6.0), Vec2::splat(20.0));
                    let grow = if resp.hovered() { 1.1 } else { 1.0 };
                    let badge = Rect::from_center_size(badge.center(), badge.size() * grow);
                    ui.painter().circle_filled(badge.center(), badge.width() / 2.0, p.background);
                    ui.painter().circle_stroke(badge.center(), badge.width() / 2.0 - 0.5, Stroke::new(1.0, p.border));
                    icons::paint(ui.painter(), badge, Icon::Camera, 11.0, p.foreground);
                    self.hits.insert("room_edit_icon".into(), cell);
                    if resp.clicked() && !*icon_busy {
                        // no native file picker on Linux (like the composer's Anexar arquivo)
                        #[cfg(any(target_os = "macos", windows))]
                        let picked = crate::os::pick_files().into_iter().next();
                        #[cfg(not(any(target_os = "macos", windows)))]
                        let picked: Option<std::path::PathBuf> = None;
                        if let Some(path) = picked {
                            match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| icon_png(&b)) {
                                Ok(png) => {
                                    (*icon_busy, *error) = (true, None);
                                    let id = id.clone();
                                    self.person_write("room_icon", format!("{id} png"), move |pe| pe.api_post_bytes(&format!("/api/books/{id}/icon"), "image/png", png));
                                }
                                Err(e) => *error = Some(issue(&e)),
                            }
                        }
                    }
                    if room.icon.is_some() {
                        ui.add_space(12.0);
                        let off = ui.add(Button::new(tr("Tirar ícone")).variant(Variant::Ghost).size(crate::ds::button::Size::Sm).enabled(!*icon_busy));
                        if off.clicked() {
                            *icon_busy = true;
                            let id = id.clone();
                            self.person_write("room_icon", format!("{id} {{}}"), move |pe| pe.api_post(&format!("/api/books/{id}/icon"), json!({})));
                        }
                    }
                });
                ui.add_space(12.0);
                // Cor: a click applies it (TintPicker)
                input::label(ui, tr("Cor"));
                if let Some(t) = tint_picker(ui, room.tint.as_deref(), *tint_busy, "room_tint", &mut self.hits, p) {
                    *tint_busy = true;
                    if let Some(r) = self.rooms.iter_mut().find(|r| r.room_id == *id) {
                        *tint_was = std::mem::replace(&mut r.tint, t.map(Into::into));
                    }
                    let id = id.clone();
                    self.person_write("room_tint", format!("{id} {t:?}"), move |pe| pe.api_post(&format!("/api/books/{id}/tint"), json!({"tint": t})));
                }
                ui.add_space(12.0);
                input::label(ui, tr("Nome da sala"));
                let r = crate::panels::field(ui, name, "", "room_edit_name", 1);
                if std::mem::take(focus) {
                    r.request_focus();
                }
                if name.chars().count() > 120 {
                    *name = name.chars().take(120).collect();
                }
                self.hits.insert("room_edit_name".into(), r.rect);
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.add_space(12.0);
                let mut save = enter;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if ui.add(Button::new(tr("Cancelar")).variant(Variant::Outline)).clicked() {
                        close = true;
                    }
                    let b = ui.add(Button::new(tr("Salvar")).enabled(!*busy && !name.trim().is_empty()));
                    self.hits.insert("room_edit_save".into(), b.rect);
                    save |= b.clicked();
                });
                if let Some(e) = error {
                    ui.add_space(12.0);
                    ui.label(egui::RichText::new(e.as_str()).size(14.0).color(p.destructive));
                }
                let title: String = name.trim().chars().take(120).collect();
                if save && !*busy && !title.is_empty() {
                    if self.room_id.as_deref() == Some(id.as_str()) {
                        (*busy, *error) = (true, None);
                        let room_id = id.clone();
                        self.person_write("room_title", format!("{room_id} {title}"), move |pe| pe.command(&room_id, json!({"t": "title", "title": title})).map(|_| json!({})));
                    } else {
                        *error = Some(tr("Abra a sala pra mudar o nome.").into());
                    }
                }
                });
                close |= m.close;
                m.rect
            }
            RoomDialog::Archive { id, dm, busy, error } => {
                let (title, help) = if *dm {
                    (trf("Arquivar a conversa com {title}?", &[("title", &room.title)]), tr("Sai da sua lista de conversas e vai pro Arquivo. Nada é apagado e a outra pessoa não é avisada. Uma mensagem nova traz a conversa de volta."))
                } else {
                    (trf("Arquivar “{title}”?", &[("title", &room.title)]), tr("Sai da sua lista e do inbox do seu agent e vai pro Arquivo. Nada é apagado: quem mais está na sala continua vendo, e você restaura quando quiser."))
                };
                let (rect, fire) = confirm(self, ctx, "room_archive", &title, help, tr("Arquivar"), busy, error, &mut close, p);
                if fire {
                    let room = id.clone();
                    self.person_write("room_archive", room.clone(), move |pe| pe.api_post(&format!("/api/books/{room}/archive"), json!({"archived": true})).map(|_| json!({ "id": room })));
                }
                rect
            }
            RoomDialog::Leave { id, busy, error } => {
                let (rect, fire) = confirm(self, ctx, "room_leave", tr("Sair da sala?"), tr("Você deixa de ver a sala e de receber avisos dela. Pra voltar, alguém precisa te convidar de novo."), tr("Sair"), busy, error, &mut close, p);
                if fire {
                    let room = id.clone();
                    self.person_write("room_leave", room.clone(), move |pe| pe.api_post(&format!("/api/books/{room}/leave"), json!({})).map(|_| json!({ "id": room })));
                }
                rect
            }
            RoomDialog::Delete { id, busy, error } => {
                let title = trf("Apagar “{title}” pra todos?", &[("title", &room.title)]);
                let help = tr("Todo mundo perde o acesso às mensagens, docs e arquivos da sala, e os agents e webhooks dela param. Não dá pra desfazer.");
                let (rect, fire) = confirm(self, ctx, "room_delete", &title, help, tr("Apagar sala"), busy, error, &mut close, p);
                if fire {
                    let room = id.clone();
                    self.person_write("room_delete", room.clone(), move |pe| delete_room(pe, &room));
                }
                rect
            }
        };
        self.hits.insert("room_dialog".into(), modal);
        // a write may have closed it already (room_wrote took it): only put it back while it is still ours
        if !close && self.room_menu.dialog.is_none() {
            self.room_menu.dialog = Some(d);
        }
    }
}

/// The archive, leave and delete confirms (TitledDialog with Cancelar + the red action, left-aligned as the web's). Returns
/// the card and whether the action was clicked (it is then busy).
#[allow(clippy::too_many_arguments)]
fn confirm(app: &mut App, ctx: &egui::Context, id: &str, title: &str, help: &str, action: &str, busy: &mut bool, error: &mut Option<String>, close: &mut bool, p: &Palette) -> (Rect, bool) {
    let mut fire = false;
    let modal = Dialog::new(id).title(title).description(help).busy(*busy).show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui.add(Button::new(tr("Cancelar")).variant(Variant::Outline)).clicked() {
                *close = true;
            }
            let b = ui.add(Button::new(action).variant(Variant::Destructive).enabled(!*busy));
            app.hits.insert(format!("{id}_ok"), b.rect);
            fire = b.clicked();
        });
        if let Some(e) = error {
            ui.add_space(12.0);
            ui.label(egui::RichText::new(e.as_str()).size(14.0).color(p.destructive));
        }
    });
    *close |= modal.close;
    let fire = fire && !*busy;
    if fire {
        (*busy, *error) = (true, None);
    }
    (modal.rect, fire)
}

/// TintPicker: "Sem cor" and the six colours, 32 pt cells with a 24 pt dot, the picked one ringed in `foreground`.
/// Returns the one clicked.
pub(crate) fn tint_picker(ui: &mut egui::Ui, value: Option<&str>, disabled: bool, hit: &str, hits: &mut std::collections::HashMap<String, Rect>, p: &Palette) -> Option<Option<&'static str>> {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for t in std::iter::once(None).chain(rail::TINTS.iter().map(|t| Some(*t))) {
            let (cell, resp) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
            let resp = resp.ds_tooltip(tr(rail::tint_name(t)));
            let resp = if disabled { resp } else { resp.on_hover_cursor(egui::CursorIcon::PointingHand) };
            match rail::tint_color(t) {
                Some(c) => {
                    ui.painter().circle_filled(cell.center(), 12.0, c);
                }
                None => {
                    ui.painter().circle_filled(cell.center(), 12.0, p.background);
                    ui.painter().circle_stroke(cell.center(), 11.5, Stroke::new(1.0, p.muted_fg));
                }
            }
            if value == t {
                ui.painter().circle_stroke(cell.center(), 17.0, Stroke::new(2.0, p.foreground));
            }
            hits.insert(format!("{hit}_{}", t.unwrap_or("none")), cell);
            if resp.clicked() && !disabled {
                picked = Some(t);
            }
        }
    });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screenshot_waits_only_for_the_states_it_holds() {
        let ui = |k: &str, id: &str| RoomMenuUi { hold: Some((k.into(), id.into())), ..Default::default() };
        let listed = [RoomRef { room_id: "r1".into(), ..Default::default() }];
        assert!(ui("menu-move", "r1").pending(&[]), "its room isn't listed yet");
        assert!(!ui("menu-move", "r1").pending(&listed));
        assert!(ui("menu-move", "r1").held_menu("r1"));
        assert!(ui("archive", "r1").pending(&listed), "until room_overlays opens the dialog");
        assert!(ui("search", "bia").pending(&listed), "until ⌘K opens on it");
        assert!(!ui("zzz", "r1").pending(&listed), "a kind this file doesn't hold");
    }

    #[test]
    fn the_star_shows_a_click_at_once_until_api_me_agrees() {
        let starred = RoomRef { room_id: "r1".into(), favorite_at: Some(5.0), ..Default::default() };
        let plain = RoomRef { room_id: "r2".into(), ..Default::default() };
        assert!(is_favorite(&starred, None) && !is_favorite(&plain, None), "/api/me's favorite_at");
        assert!(is_favorite(&plain, Some(true)) && !is_favorite(&starred, Some(false)), "a click wins until confirmed");
        assert!(matches!(star_look(true).0, Icon::StarFilled) && star_look(true).1 == "Tirar dos favoritos");
        assert!(matches!(star_look(false).0, Icon::Star) && star_look(false).1 == "Favoritar sala");
        // r2 starred, r1 unstarred; /api/me shows only r2's star so far
        let mut stars = HashMap::from([("r1".to_string(), false), ("r2".to_string(), true)]);
        let now = [RoomRef { favorite_at: Some(5.0), ..starred.clone() }, RoomRef { favorite_at: Some(6.0), ..plain.clone() }];
        settle_stars(&mut stars, &now, &[]);
        assert_eq!(stars, HashMap::from([("r1".to_string(), false)]), "r2 confirmed, r1 still pending");
        settle_stars(&mut stars, &[plain.clone()], &[]);
        assert!(stars.is_empty(), "a room gone from /api/me drops its pending star");
    }

    fn room(owner: &str, unread: Option<&str>, waits: u32) -> RoomRef {
        RoomRef { room_id: "r1".into(), owner: owner.into(), unread: unread.map(Into::into), waits, ..Default::default() }
    }

    #[test]
    fn a_room_someone_else_made_can_be_left() {
        let s = shown(&room("bia@x.test", Some("human"), 0), false, false, "ana@x.test");
        assert_eq!(s, Shown { read: true, edit: true, archive: Some("Arquivar"), leave: true, delete: false, link: "Copiar link da sala", star: true, hooks: true });
    }

    #[test]
    fn your_own_room_has_no_leave_and_read_needs_news() {
        let s = shown(&room("ana@x.test", None, 0), false, false, "ana@x.test");
        assert!(!s.leave && !s.read && s.edit);
        assert!(shown(&room("ana@x.test", None, 2), false, false, "ana@x.test").read);
        // an unknown owner (an older server) never offers Sair
        assert!(!shown(&room("", None, 0), false, false, "ana@x.test").leave);
    }

    #[test]
    fn a_dm_has_read_link_and_archive_but_not_your_own() {
        let s = shown(&room("", None, 0), true, false, "ana@x.test");
        assert_eq!(s, Shown { read: false, edit: false, archive: Some("Arquivar conversa"), leave: false, delete: false, link: "Copiar link da conversa", star: false, hooks: false });
        assert_eq!(shown(&room("", None, 0), true, true, "ana@x.test").archive, None);
    }

    #[test]
    fn only_the_owner_deletes_and_never_a_dm_or_a_group() {
        let me = "ana@x.test";
        assert!(shown(&room(me, None, 0), false, false, me).delete, "your own room");
        assert!(!shown(&room("bia@x.test", None, 0), false, false, me).delete, "someone else's: Sair, not Apagar");
        assert!(!shown(&room("", None, 0), false, false, me).delete, "an unknown owner (an older server)");
        assert!(!shown(&room("", None, 0), false, false, "").delete, "no account known yet");
        assert!(!shown(&room(me, None, 0), true, false, me).delete, "a DM row");
        let group = RoomRef { group: true, ..room(me, None, 0) };
        assert!(!shown(&group, false, false, me).delete, "a group you started");
        let dm_id = RoomRef { room_id: "dm0123456789abcdef0123".into(), ..room(me, None, 0) };
        assert!(!shown(&dm_id, false, false, me).delete, "a DM's id, wherever it is drawn");
    }

    #[test]
    fn delete_sends_delete_to_the_rooms_route_as_the_person() {
        use crate::call::api::mock::{Req, serve};
        let srv = serve(Box::new(|r: &Req| match (r.method.as_str(), r.path.as_str()) {
            ("DELETE", "/api/books/r1") => (200, json!({"ok": true})),
            ("DELETE", "/api/books/theirs") => (403, json!({"error": "Só o dono da sala pode apagar a sala."})),
            ("DELETE", "/api/books/dm") => (400, json!({"error": "Uma conversa não pode ser apagada, só arquivada."})),
            ("DELETE", "/api/books/gone") => (404, json!({"error": "Sala não encontrada."})),
            _ => (404, json!({"error": "not found"})),
        }));
        let mut pe = crate::person::Person::for_test(&srv.base, "tok-del");
        assert_eq!(delete_room(&mut pe, "r1").unwrap(), json!({"id": "r1"}));
        let reqs = srv.reqs();
        assert_eq!((reqs[0].method.as_str(), reqs[0].path.as_str(), reqs[0].auth.as_str()), ("DELETE", "/api/books/r1", "Bearer tok-del"));
        assert_eq!(delete_room(&mut pe, "theirs").unwrap_err().to_string(), "Só o dono da sala pode apagar a sala.");
        assert_eq!(delete_room(&mut pe, "dm").unwrap_err().to_string(), "Uma conversa não pode ser apagada, só arquivada.");
        assert_eq!(delete_room(&mut pe, "gone").unwrap_err().to_string(), "Sala não encontrada.");
        assert_eq!(delete_path("a b"), "/api/books/a%20b");
    }

    #[test]
    fn a_server_without_the_route_is_not_a_delete() {
        // before decocms/chat#1147 is deployed: no such route (404 / 405), or a page that answers 200 (our lines in
        // the run's language: tr)
        let not_yet = Err(tr("Este servidor ainda não apaga salas.").to_string());
        assert_eq!(delete_answer(404, &json!({"error": "not found"})), not_yet);
        assert_eq!(delete_answer(404, &Value::Null), not_yet);
        assert_eq!(delete_answer(405, &Value::Null), not_yet);
        assert_eq!(delete_answer(200, &Value::Null), not_yet, "200 without the route's {{ok: true}}");
        assert_eq!(delete_answer(200, &json!({"ok": true})), Ok(()));
        assert_eq!(delete_answer(403, &Value::Null), Err(tr("Só o dono da sala pode apagar a sala.").to_string()), "the server's words, else ours");
        assert_eq!(delete_answer(400, &json!({})), Err(tr("Uma conversa não pode ser apagada, só arquivada.").to_string()));
        assert_eq!(delete_answer(500, &json!({"error": "boom"})), Err("boom".into()));
    }

    #[test]
    fn a_deleted_room_leaves_the_rail_like_an_archived_one() {
        assert!(drops_room("room_delete") && drops_room("room_archive") && drops_room("room_leave"));
        assert!(!drops_room("room_title") && !drops_room("room_tint"));
        assert!(answers("room_delete") && answers("room_leave") && answers("room_title"), "its answer reaches room_wrote");
        assert!(!answers("rail") && !answers("guide"));
        // the room that goes is the one written, whatever dialog is open when the answer comes
        assert_eq!(written_room(&Ok(json!({"id": "r1"}))).as_deref(), Some("r1"));
        assert_eq!(written_room(&Ok(json!({}))), None);
        assert_eq!(written_room(&Err("x".into())), None);
        let r = |id: &str| RoomRef { room_id: id.into(), ..Default::default() };
        let (mut rooms, mut dms) = (vec![r("r1"), r("r2")], vec![(r("dm1"), "bia@x.test".to_string())]);
        let mut groups = vec![crate::groups::Group { room: r("r1"), others: vec![] }];
        drop_room(&mut rooms, &mut dms, &mut groups, "r1");
        assert_eq!(rooms.iter().map(|r| r.room_id.as_str()).collect::<Vec<_>>(), ["r2"]);
        assert!(groups.is_empty() && dms.len() == 1);
    }

    #[test]
    fn icon_png_fits_128_and_keeps_the_aspect() {
        let mut src = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(400, 200, image::Rgba([255, 0, 0, 255])).write_to(&mut src, image::ImageFormat::Png).unwrap();
        let out = image::load_from_memory(&icon_png(src.get_ref()).unwrap()).unwrap().to_rgba8();
        assert_eq!((out.width(), out.height()), (128, 128));
        assert_eq!(out.get_pixel(64, 10)[3], 0, "transparent above a wide image");
        assert_eq!(out.get_pixel(64, 64).0, [255, 0, 0, 255]);
        assert!(icon_png(b"not an image").is_err());
    }

    #[test]
    fn link_is_the_webs() {
        assert_eq!(room_link("https://chat.decocms.com/", "abc"), "https://chat.decocms.com/b/abc");
    }
}
