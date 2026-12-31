//! Salas arquivadas, the web's /archived page (home/ArchivedPanel.svelte with session.ts `createArchivedSession`): the
//! rooms archived for everyone (shared/roomArchive.ts) in two groups, 'Da empresa (<domínio>)' (your company's, member or
//! not) and 'Minhas' (the others you are in, then the rooms you archived only for you, 'Só para você'), each row saying
//! who archived it and when, with Entrar ('Ver' when you are not a member) and Restaurar (members only); then the DMs
//! and groups you archived, as cards with Abrir and Restaurar. "Salas arquivadas" in Configurações and "Arquivadas" in
//! the DM list open it, over the window as the settings are. `DECO_SETTINGS=archived` opens it at start.
//!
//! `GET /api/archived` lists them (`books`, `org`, `rooms`, `domain`); Restaurar is `POST /api/books/<id>/archive
//! {archived: false}` (with `scope: "room"` for a room archived for everyone, which restores it for everyone), one at a
//! time. The
//! room leaves the page when a list no longer has it, not when the server says ok: after the ok the list is read at 0,
//! 1, 3 and 6 s (a failed read says nothing), and after 10 s the page says it was not confirmed.

use crate::App;
use crate::ds::button::{Button, Size as BtnSize, Variant};
use crate::icons::Icon;
use crate::ds::{self, elevation, radius, text};
use crate::i18n::{self, tr, trf};
use crate::jobs::{self, Job};
use crate::theme::Palette;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, Id, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::Value;
use std::sync::Arc;

/// Seconds after the server's ok when the list is read again, and when the page gives up waiting.
const CHECKS: [f64; 4] = [0.0, 1.0, 3.0, 6.0];
const GIVE_UP: f64 = 10.0;

/// A failure the page words itself (web homeIssue's `unconfirmed` and `network`); any other is the server's.
const UNCONFIRMED: &str = "unconfirmed";

/// One archived room (shared/schemas.ts ArchivedRoom, ArchivedForAll). `chat`: a DM or a group conversation.
/// `archived_by` and `archived_by_name`: who archived it for everyone (empty in `books`); `member`: you are in it (true
/// in `books`); `members`: how many are; `icon`: the room icon's version (`/api/books/<id>/icon?v=`; none: the marble;
/// absent from `books` on servers before Dec 2026).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Room {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub archived_at: i64,
    pub chat: bool,
    pub archived_by: String,
    pub archived_by_name: String,
    pub member: bool,
    pub members: usize,
    pub icon: Option<u64>,
}

/// `GET /api/archived` (shared/schemas.ts ArchivedResult): `books` archived only for you (DMs, groups and the rooms
/// archived before "Arquivar sala"), `org` your company's rooms archived for everyone, `rooms` the others you are in.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Listed {
    pub books: Vec<Room>,
    pub org: Vec<Room>,
    pub rooms: Vec<Room>,
    pub domain: String,
}

impl Listed {
    fn all(&self) -> impl Iterator<Item = &Room> {
        self.books.iter().chain(&self.org).chain(&self.rooms)
    }
    fn is_empty(&self) -> bool {
        self.all().next().is_none()
    }
}

/// `/api/archived`'s rooms; one that doesn't read is dropped.
pub fn parse(v: &Value) -> Listed {
    let one = |b: &Value| {
        let members = b["members"].as_str().filter(|m| !m.is_empty()).map_or(0, |m| m.split(',').count());
        Some(Room {
            id: b["id"].as_str()?.to_string(),
            title: b["title"].as_str()?.to_string(),
            summary: b["summary"].as_str().unwrap_or_default().to_string(),
            archived_at: b["archived_at"].as_f64()? as i64,
            chat: b["dm"] == true || b["group"] == true,
            archived_by: b["archived_by"].as_str().unwrap_or_default().to_string(),
            archived_by_name: b["archived_by_name"].as_str().unwrap_or_default().to_string(),
            member: b["member"].as_bool().unwrap_or(true),
            members,
            icon: b["icon"].as_f64().filter(|v| *v > 0.0).map(|v| v as u64),
        })
    };
    let list = |k: &str| v[k].as_array().map(|a| a.iter().filter_map(one).collect()).unwrap_or_default();
    Listed { books: list("books"), org: list("org"), rooms: list("rooms"), domain: v["domain"].as_str().unwrap_or_default().to_string() }
}

/// A row's line (ArchivedPanel byLine): who archived it and when, how many members, and whether you are one.
pub fn by_line(r: &Room, me: &str, en: bool, when: &str) -> String {
    let who = if r.archived_by == me && !me.is_empty() {
        i18n::trf_in(en, "Arquivada por você · {when}", &[("when", when)])
    } else {
        let name = r.archived_by_name.split(' ').next().filter(|n| !n.is_empty()).or_else(|| r.archived_by.split('@').next()).unwrap_or_default();
        i18n::trf_in(en, "Arquivada por {who} · {when}", &[("who", name), ("when", when)])
    };
    let n = r.members.to_string();
    let count = if r.members == 1 { i18n::tr_in(en, "1 membro").to_string() } else { i18n::trf_in(en, "{n} membros", &[("n", &n)]) };
    let mut out = vec![who, count];
    if !r.member {
        out.push(i18n::tr_in(en, "você não é membro").to_string());
    }
    out.join(" · ")
}

#[derive(Default)]
pub struct Archive {
    pub open: bool,
    rooms: Listed,
    loaded: bool,
    loading: bool,
    /// The room being restored, until a list comes without it.
    pending: Option<String>,
    error: String,
    /// When the server said ok (seconds), and how many of CHECKS went out since.
    ok_at: Option<f64>,
    checked: usize,
}

impl Archive {
    /// A read the person asked for (the page opened, "Tentar de novo").
    fn load(&mut self) {
        self.loading = true;
        self.error.clear();
    }

    fn accept(&mut self, rooms: Listed) {
        (self.rooms, self.loaded, self.loading) = (rooms, true, false);
        if self.pending.as_ref().is_some_and(|id| !self.rooms.all().any(|r| r.id == *id)) {
            self.settle(String::new());
        }
    }

    /// The restore is over: done (no error) or not.
    fn settle(&mut self, error: String) {
        (self.pending, self.ok_at, self.error) = (None, None, error);
    }

    /// Restaurar on `id`: the request's body when it goes to the server (one at a time, a room that is listed; a room
    /// archived for everyone only by a member, and for everyone: scope "room").
    fn restore(&mut self, id: &str) -> Option<Value> {
        let for_all = self.rooms.org.iter().chain(&self.rooms.rooms).find(|r| r.id == id);
        if self.pending.is_some() || (for_all.is_none() && !self.rooms.books.iter().any(|r| r.id == id)) || for_all.is_some_and(|r| !r.member) {
            return None;
        }
        let body = crate::room_menu::archive_body(false, for_all.is_some());
        (self.pending, self.ok_at, self.checked) = (Some(id.to_string()), None, 0);
        self.error.clear();
        Some(body)
    }

    /// Whether the list should be read now, at `now` seconds. Gives up at GIVE_UP.
    fn check(&mut self, now: f64) -> bool {
        let Some(at) = self.ok_at else { return false };
        if now - at >= GIVE_UP {
            self.settle(issue(UNCONFIRMED, "Não deu para restaurar a sala."));
            return false;
        }
        let due = CHECKS.get(self.checked).is_some_and(|s| now - at >= *s);
        self.checked += due as usize;
        due
    }

    fn answered(&mut self, kind: &str, r: &Result<Value, String>, now: f64) {
        match (kind, r) {
            ("settings_archived", Ok(v)) => self.accept(parse(v)),
            ("settings_archived", Err(e)) => {
                eprintln!("archived: {e}");
                (self.loading, self.error) = (false, issue(e, "Não deu para carregar as salas arquivadas."));
            }
            // only while its restore waits: one that comes late would bring the room back
            ("settings_archived_check", Ok(v)) if self.pending.is_some() => self.accept(parse(v)),
            ("settings_restore", Ok(_)) if self.pending.is_some() => self.ok_at = Some(now),
            ("settings_restore", Err(e)) if self.pending.is_some() => {
                eprintln!("restore: {e}");
                self.settle(issue(e, "Não deu para restaurar a sala."));
            }
            _ => {}
        }
    }
}

/// The web's homeIssue.
/// The words `error` keeps (never the server's: the translator's, snackbar.rs).
fn issue(e: &str, action: &'static str) -> String {
    if e == UNCONFIRMED { tr("Ainda sem confirmação.").into() } else { crate::room_menu::issue(e, action) }
}

enum Act {
    Back,
    Open(String),
    Restore(String),
    Retry,
}

impl App {
    pub(crate) fn open_archived(&mut self) {
        self.settings.open = true;
        self.settings.archive = Archive { open: true, ..Default::default() };
        self.archived_read();
    }

    fn archived_read(&mut self) {
        self.settings.archive.load();
        self.nav.jobs.write(Job::Write("settings_archived"), jobs::origin(), |pe| pe.get("/api/archived"));
    }

    /// One of the page's jobs answered: true when `kind` is one.
    pub(crate) fn archived_answered(&mut self, kind: &str, r: &Result<Value, String>) -> bool {
        if !matches!(kind, "settings_archived" | "settings_archived_check" | "settings_restore") {
            return false;
        }
        if let Err(e) = r {
            eprintln!("archived: {kind}: {e}");
        }
        self.settings.archive.answered(kind, r, seconds());
        if kind == "settings_restore" && r.is_ok() {
            self.tx.send(crate::Cmd::Me).ok(); // it is back on the rail, or in the DM list
        }
        true
    }

    /// The page over the window's surface.
    pub(crate) fn archived_over(&mut self, ctx: &egui::Context, surface: Rect, p: &Palette) {
        if self.settings.archive.check(seconds()) {
            self.nav.jobs.write(Job::Write("settings_archived_check"), jobs::origin(), |pe| pe.get("/api/archived"));
        }
        if self.settings.archive.ok_at.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        let mut act = None;
        egui::Area::new(Id::new("archived_area")).order(egui::Order::Middle).fixed_pos(surface.min).sense(Sense::click()).show(ctx, |ui| {
            ui.set_min_size(surface.size());
            ui.painter().rect(surface, radius::SURFACE, p.background, Stroke::new(1.0, p.edge), egui::StrokeKind::Inside);
            let inner = surface.shrink(1.0);
            let mut inner_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            inner_ui.set_clip_rect(inner);
            egui::ScrollArea::vertical().id_salt("archived_scroll").auto_shrink(false).show(&mut inner_ui, |ui| {
                act = self.archived_page(ui, p);
            });
        });
        match act {
            Some(Act::Back) => {
                self.settings.open = false;
                self.settings.archive.open = false;
                self.home_route();
            }
            Some(Act::Open(id)) => self.open_room(&id),
            Some(Act::Retry) => self.archived_read(),
            Some(Act::Restore(id)) => {
                if let Some(body) = self.settings.archive.restore(&id) {
                    self.nav.jobs.write(Job::Write("settings_restore"), jobs::origin(), move |pe| pe.api_post(&format!("/api/books/{id}/archive"), body));
                }
            }
            None => {}
        }
    }

    /// `max-w-5xl p-8 space-y-6`: the title with Voltar, then the cards two by two.
    fn archived_page(&mut self, ui: &mut Ui, p: &Palette) -> Option<Act> {
        let mut act = None;
        let full = ui.available_rect_before_wrap();
        let w = (full.width() - 64.0).min(1024.0);
        let left = full.center().x - w / 2.0;
        let mut y = full.top() + 32.0;
        let a = &self.settings.archive;
        let painter = ui.painter().clone();
        let put = |ui: &Ui, at: egui::Pos2, g: Arc<egui::Galley>| {
            let h = g.size().y;
            ui.painter().galley(ds::text_pos(at.x, at.y + h / 2.0, &g), g, p.foreground);
            h
        };
        let title = tr("Salas arquivadas");
        let back = Button::new(tr("Voltar")).variant(Variant::Outline);
        let bw = back.measure(ui);
        y += put(ui, pos2(left, y), line(ui, title, 24.0, 31.0, true, p.foreground, w - bw.x));
        y += put(ui, pos2(left, y), line(ui, tr("Fora da busca geral e do Inbox. Entre para ler ou buscar dentro, ou restaure."), 14.0, 24.0, false, p.muted_fg, w - bw.x - 12.0));
        let at = Rect::from_min_size(pos2(left + w - bw.x, full.top() + 32.0), bw);
        let r = ui.put(at, back);
        self.hits.insert("archived_back".into(), r.rect);
        if r.clicked() {
            act = Some(Act::Back);
        }
        y += 24.0;
        if a.loading {
            y += put(ui, pos2(left, y), line(ui, if a.loaded { tr("Atualizando…") } else { tr("Carregando…") }, 14.0, 24.0, false, p.foreground, w)) + 24.0;
        }
        // the rooms archived for everyone: the company's, then 'Minhas' (the others, then the ones only for you)
        let me = self.me_email();
        let en = i18n::english();
        let org_title = trf("Da empresa ({domain}), para todos com email @{domain}", &[("domain", &a.rooms.domain)]);
        let only_you: Vec<&Room> = a.rooms.books.iter().filter(|r| !r.chat).collect();
        let groups: [(String, Icon, Vec<(&Room, String, bool)>); 2] = [
            (org_title, Icon::Users, a.rooms.org.iter().map(|r| (r, by_line(r, &me, en, &tr_ago(r.archived_at)), r.member)).collect()),
            (
                tr("Minhas").to_string(),
                Icon::User,
                a.rooms.rooms.iter().map(|r| (r, by_line(r, &me, en, &tr_ago(r.archived_at)), r.member)).chain(only_you.iter().map(|r| (*r, trf("Só para você · {when}", &[("when", &tr_ago(r.archived_at))]), true))).collect(),
            ),
        ];
        for (heading, icon, rows) in groups {
            if rows.is_empty() {
                continue;
            }
            // the heading: its icon and the text, small and muted (`text-sm text-muted-foreground`)
            let g = line(ui, &heading, 14.0, 20.0, false, p.muted_fg, w - 24.0);
            crate::icons::paint(&painter, Rect::from_min_size(pos2(left, y + 2.0), vec2(16.0, 16.0)), icon, 16.0, p.muted_fg);
            y += put(ui, pos2(left + 24.0, y), g) + 12.0;
            for (room, by, member) in rows {
                // Card size="tile": the room's avatar, its title and the line, then Entrar / Ver and Restaurar
                let enter = Button::new(if member { if en { "Enter" } else { "Entrar" } } else { tr("Ver") }).variant(Variant::Outline).size(BtnSize::Sm).leading(Icon::ArrowRight);
                let restore = Button::new(tr("Restaurar")).variant(Variant::Secondary).size(BtnSize::Sm).leading(Icon::ReplyBack).enabled(a.pending.is_none());
                let (ew, rw) = (enter.measure(ui), restore.measure(ui));
                let buttons = ew.x + if member { 8.0 + rw.x } else { 0.0 };
                let tw = w - 32.0 - 40.0 - 12.0 - 12.0 - buttons;
                let tg = line(ui, &room.title, 14.0, 20.0, true, p.foreground, tw);
                let bg = line(ui, &by, 12.0, 16.0, false, p.muted_fg, tw);
                let h = (tg.size().y + bg.size().y).max(40.0) + 32.0;
                let card = Rect::from_min_size(pos2(left, y), vec2(w, h));
                let edge = elevation::edge(ds::is_dark(ui.ctx()), ds::colors(ui.ctx()));
                elevation::paint_outer(&painter, card, radius::SURFACE, &edge);
                painter.rect_filled(card, radius::SURFACE, p.card);
                let av = Rect::from_center_size(pos2(card.left() + 16.0 + 20.0, card.center().y), vec2(40.0, 40.0));
                crate::avatar::paint_room(ui.ctx(), &painter, av, &room.title, radius::LG, room.icon.map(|v| (room.id.as_str(), v)));
                let tx = av.right() + 12.0;
                let mut ty = card.center().y - (tg.size().y + bg.size().y) / 2.0;
                ty += put(ui, pos2(tx, ty), tg);
                put(ui, pos2(tx, ty), bg);
                let mut bx = card.right() - 16.0 - buttons;
                let at = Rect::from_min_size(pos2(bx, card.center().y - ew.y / 2.0), ew);
                let r = ui.put(at, enter.id(Id::new(("archived_enter", &room.id))));
                self.hits.insert(format!("archived_enter_{}", room.title), r.rect);
                if r.clicked() {
                    act = Some(Act::Open(room.id.clone()));
                }
                bx += ew.x + 8.0;
                if member {
                    let at = Rect::from_min_size(pos2(bx, card.center().y - rw.y / 2.0), rw);
                    let r = ui.put(at, restore.id(Id::new(("archived_restore", &room.id))));
                    self.hits.insert(format!("archived_restore_{}", room.title), r.rect);
                    if r.clicked() {
                        act = Some(Act::Restore(room.id.clone()));
                    }
                }
                y += h + 12.0;
            }
            y += 12.0; // 24 to the next part
        }
        // the DMs and groups you archived: cards two by two
        let cw = (w - 16.0) / 2.0;
        {
            let rooms: Vec<&Room> = a.rooms.books.iter().filter(|r| r.chat).collect();
            if !rooms.is_empty() {
                y += put(ui, pos2(left, y), line(ui, tr("Conversas"), text::LG.size, text::LG.line_height, true, p.foreground, w)) + 12.0;
            }
            for pair in rooms.chunks(2) {
                let texts: Vec<_> = pair.iter().map(|r| card_text(ui, r, cw - 40.0, p)).collect();
                let h = texts.iter().map(|t| t.iter().map(|g| g.size().y).sum::<f32>()).fold(0.0, f32::max) + 40.0 + 96.0 + 12.0 + 32.0;
                for (i, (room, texts)) in pair.iter().zip(texts).enumerate() {
                    let card = Rect::from_min_size(pos2(left + i as f32 * (cw + 16.0), y), vec2(cw, h));
                    let edge = elevation::edge(ds::is_dark(ui.ctx()), ds::colors(ui.ctx()));
                    elevation::paint_outer(&painter, card, radius::SURFACE, &edge);
                    painter.rect_filled(card, radius::SURFACE, p.card);
                    let image = Rect::from_min_size(card.min + vec2(20.0, 20.0), vec2(cw - 40.0, 96.0));
                    crate::avatar::paint_band(ui.ctx(), &painter, image, &room.title, radius::LG);
                    let mut ty = image.bottom() + 12.0;
                    for g in texts {
                        ty += put(ui, pos2(image.left(), ty), g);
                    }
                    let open = Button::new(tr("Abrir")).variant(Variant::Ghost);
                    let at = Rect::from_min_size(pos2(image.left(), ty), open.measure(ui));
                    let r = ui.put(at, open.id(Id::new(("archived_open", &room.id))));
                    self.hits.insert(format!("archived_open_{}", room.title), r.rect);
                    if r.clicked() {
                        act = Some(Act::Open(room.id.clone()));
                    }
                    let restore = Button::new(tr("Restaurar")).variant(Variant::Outline).enabled(a.pending.is_none());
                    let at = Rect::from_min_size(pos2(at.right() + 8.0, ty), restore.measure(ui));
                    let r = ui.put(at, restore.id(Id::new(("archived_restore", &room.id))));
                    self.hits.insert(format!("archived_restore_{}", room.title), r.rect);
                    if r.clicked() {
                        act = Some(Act::Restore(room.id.clone()));
                    }
                }
                y += h + 16.0;
            }
            y += 8.0; // 24 to the next part
        }
        if a.loaded && a.rooms.is_empty() {
            y += put(ui, pos2(left, y), line(ui, tr("Nada arquivado."), 14.0, 24.0, false, p.foreground, w)) + 24.0;
        }
        if !a.error.is_empty() {
            y += put(ui, pos2(left, y), line(ui, &a.error, 14.0, 24.0, false, p.destructive, w)) + 24.0;
            let retry = Button::new(tr("Tentar de novo")).variant(Variant::Outline).enabled(!a.loading);
            let at = Rect::from_min_size(pos2(left, y), retry.measure(ui));
            let r = ui.put(at, retry);
            self.hits.insert("archived_retry".into(), r.rect);
            if r.clicked() {
                act = Some(Act::Retry);
            }
            y += at.height() + 24.0;
        }
        ui.allocate_rect(Rect::from_min_max(full.min, pos2(full.right(), y + 8.0)), Sense::hover());
        act
    }
}

/// A card's title, its summary when it has one, and when it was archived.
fn card_text(ui: &Ui, r: &Room, w: f32, p: &Palette) -> Vec<Arc<egui::Galley>> {
    let mut out = vec![line(ui, &r.title, text::LG.size, text::LG.line_height, true, p.foreground, w)];
    if !r.summary.is_empty() {
        out.push(line(ui, &r.summary, 14.0, 24.0, false, p.muted_fg, w));
    }
    out.push(line(ui, &trf("arquivada {ago}", &[("ago", tr_ago(r.archived_at).as_str())]), 12.0, 16.0, false, p.muted_fg, w));
    out
}

fn tr_ago(at: i64) -> String {
    let s = crate::live_ui::ago(at);
    if s == "agora" { tr("agora").into() } else { s }
}

/// `text` wrapped at `w`.
fn line(ui: &Ui, text: &str, size: f32, height: f32, strong: bool, color: Color32, w: f32) -> Arc<egui::Galley> {
    let font_id = ds::font(size, if strong { ds::weight::SEMIBOLD } else { ds::weight::REGULAR });
    let mut job = LayoutJob::single_section(text.to_string(), TextFormat { font_id, color, line_height: Some(height), extra_letter_spacing: if size > 20.0 { -0.02 * size } else if size > 14.0 { -0.01 * size } else { -0.005 * size }, ..Default::default() });
    job.wrap.max_width = w;
    ui.painter().layout_job(job)
}

/// A clock for the checks (the window's own stands still while nothing is drawn).
fn seconds() -> f64 {
    crate::live_ui::now_ms() as f64 / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn listed() -> Listed {
        parse(&json!({
            "books": [
                {"id": "r1", "title": "Antiga", "folder": null, "summary": null, "updated_at": 1, "archived_at": 5, "members": "a@x.com"},
                {"id": "dm0123456789abcdef0123", "title": "Bia", "folder": null, "summary": null, "updated_at": 1, "archived_at": 6, "members": null, "dm": true}
            ],
            "org": [{"id": "o1", "title": "Vendas", "folder": null, "summary": null, "updated_at": 1, "archived_at": 7, "members": "b@x.com,c@x.com", "archived_by": "b@x.com", "archived_by_name": "Bia Souza", "member": false, "icon": null}],
            "rooms": [{"id": "m1", "title": "Time", "folder": null, "summary": null, "updated_at": 1, "archived_at": 8, "members": "a@x.com", "archived_by": "a@x.com", "archived_by_name": null, "member": true, "icon": null}],
            "domain": "x.com"
        }))
    }

    #[test]
    fn reads_the_three_lists_and_the_domain() {
        let l = listed();
        assert_eq!((l.books.len(), l.org.len(), l.rooms.len(), l.domain.as_str()), (2, 1, 1, "x.com"));
        assert!(l.books[1].chat && !l.books[0].chat);
        assert_eq!((l.org[0].members, l.org[0].member, l.org[0].archived_by_name.as_str()), (2, false, "Bia Souza"));
    }

    #[test]
    fn reads_the_icon_when_there_is_one() {
        let l = listed();
        assert_eq!((l.org[0].icon, l.rooms[0].icon, l.books[0].icon), (None, None, None), "null or absent (an older server's `books`): the marble");
        let l = parse(&json!({
            "books": [{"id": "r1", "title": "Antiga", "archived_at": 5, "icon": 1766000000000_i64}],
            "org": [{"id": "o1", "title": "Vendas", "archived_at": 7, "icon": 42}]
        }));
        assert_eq!((l.books[0].icon, l.org[0].icon), (Some(1766000000000), Some(42)));
    }

    #[test]
    fn the_line_says_who_when_how_many_and_membership() {
        let l = listed();
        assert_eq!(by_line(&l.org[0], "a@x.com", false, "ontem"), "Arquivada por Bia · ontem · 2 membros · você não é membro");
        assert_eq!(by_line(&l.rooms[0], "a@x.com", false, "ontem"), "Arquivada por você · ontem · 1 membro");
    }

    #[test]
    fn restore_for_everyone_only_by_a_member() {
        let mut a = Archive::default();
        a.accept(listed());
        assert_eq!(a.restore("o1"), None); // not a member
        assert_eq!(a.restore("m1"), Some(json!({"archived": false, "scope": "room"})));
        a.settle(String::new());
        assert_eq!(a.restore("r1"), Some(json!({"archived": false})));
    }
}
