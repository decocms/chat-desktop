//! Arquivo, the web's /archived page (home/ArchivedPanel.svelte with session.ts `createArchivedSession`): the rooms and
//! conversations you archived, each with Abrir and Restaurar. "Salas arquivadas" in Configurações and "Arquivadas" in
//! the DM list open it, over the window as the settings are. `DECO_SETTINGS=archived` opens it at start.
//!
//! `GET /api/archived` lists them; Restaurar is `POST /api/books/<id>/archive {archived: false}`, one at a time. The
//! room leaves the page when a list no longer has it, not when the server says ok: after the ok the list is read at 0,
//! 1, 3 and 6 s (a failed read says nothing), and after 10 s the page says it was not confirmed.

use crate::App;
use crate::ds::button::{Button, Variant};
use crate::ds::{self, elevation, radius, text};
use crate::i18n::{self, tr, trf};
use crate::jobs::{self, Job};
use crate::theme::Palette;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, Id, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::sync::Arc;

/// Seconds after the server's ok when the list is read again, and when the page gives up waiting.
const CHECKS: [f64; 4] = [0.0, 1.0, 3.0, 6.0];
const GIVE_UP: f64 = 10.0;

/// A failure the page words itself (web homeIssue's `unconfirmed` and `network`); any other is the server's.
const UNCONFIRMED: &str = "unconfirmed";

/// One archived room (shared/schemas.ts ArchivedRoom). `chat`: a DM or a group conversation.
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub archived_at: i64,
    pub chat: bool,
}

/// `/api/archived`'s rooms; one that doesn't read is dropped.
pub fn parse(v: &Value) -> Vec<Room> {
    let one = |b: &Value| {
        Some(Room {
            id: b["id"].as_str()?.to_string(),
            title: b["title"].as_str()?.to_string(),
            summary: b["summary"].as_str().unwrap_or_default().to_string(),
            archived_at: b["archived_at"].as_f64()? as i64,
            chat: b["dm"] == true || b["group"] == true,
        })
    };
    v["books"].as_array().map(|a| a.iter().filter_map(one).collect()).unwrap_or_default()
}

#[derive(Default)]
pub struct Archive {
    pub open: bool,
    rooms: Vec<Room>,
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
    /// A read the person asked for (the page opened, "Tentar novamente").
    fn load(&mut self) {
        self.loading = true;
        self.error.clear();
    }

    fn accept(&mut self, rooms: Vec<Room>) {
        (self.rooms, self.loaded, self.loading) = (rooms, true, false);
        if self.pending.as_ref().is_some_and(|id| !self.rooms.iter().any(|r| r.id == *id)) {
            self.settle(String::new());
        }
    }

    /// The restore is over: done (no error) or not.
    fn settle(&mut self, error: String) {
        (self.pending, self.ok_at, self.error) = (None, None, error);
    }

    /// Restaurar on `id`: true when it goes to the server (one at a time, a room that is listed).
    fn restore(&mut self, id: &str) -> bool {
        if self.pending.is_some() || !self.rooms.iter().any(|r| r.id == id) {
            return false;
        }
        (self.pending, self.ok_at, self.checked) = (Some(id.to_string()), None, 0);
        self.error.clear();
        true
    }

    /// Whether the list should be read now, at `now` seconds. Gives up at GIVE_UP.
    fn check(&mut self, now: f64) -> bool {
        let Some(at) = self.ok_at else { return false };
        if now - at >= GIVE_UP {
            self.settle(UNCONFIRMED.into());
            return false;
        }
        let due = CHECKS.get(self.checked).is_some_and(|s| now - at >= *s);
        self.checked += due as usize;
        due
    }

    fn answered(&mut self, kind: &str, r: &Result<Value, String>, now: f64) {
        match (kind, r) {
            ("settings_archived", Ok(v)) => self.accept(parse(v)),
            ("settings_archived", Err(e)) => (self.loading, self.error) = (false, e.clone()),
            // only while its restore waits: one that comes late would bring the room back
            ("settings_archived_check", Ok(v)) if self.pending.is_some() => self.accept(parse(v)),
            ("settings_restore", Ok(_)) if self.pending.is_some() => self.ok_at = Some(now),
            ("settings_restore", Err(e)) if self.pending.is_some() => self.settle(e.clone()),
            _ => {}
        }
    }
}

/// The web's homeIssue.
fn issue(e: &str) -> String {
    if e == UNCONFIRMED { tr("Ainda não recebi a confirmação. Confira antes de tentar de novo.").into() } else { crate::room_menu::issue(e) }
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
                self.go_home(false);
            }
            Some(Act::Open(id)) => self.open_room(&id),
            Some(Act::Retry) => self.archived_read(),
            Some(Act::Restore(id)) => {
                if self.settings.archive.restore(&id) {
                    self.nav.jobs.write(Job::Write("settings_restore"), jobs::origin(), move |pe| pe.api_post(&format!("/api/books/{id}/archive"), json!({ "archived": false })));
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
        // "Arquivo" alone is a file elsewhere in the app
        let title = if i18n::english() { "Archive" } else { "Arquivo" };
        let back = Button::new(tr("Voltar")).variant(Variant::Outline);
        let bw = back.measure(ui);
        y += put(ui, pos2(left, y), line(ui, title, 24.0, 31.0, true, p.foreground, w - bw.x));
        y += put(ui, pos2(left, y), line(ui, tr("Salas e conversas que você arquivou. Elas continuam existindo pra quem está nelas."), 14.0, 24.0, false, p.muted_fg, w - bw.x - 12.0));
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
        let cw = (w - 16.0) / 2.0;
        for chat in [false, true] {
            let rooms: Vec<&Room> = a.rooms.iter().filter(|r| r.chat == chat).collect();
            if rooms.is_empty() {
                continue;
            }
            if chat {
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
            y += put(ui, pos2(left, y), line(ui, &issue(&a.error), 14.0, 24.0, false, p.destructive, w)) + 24.0;
            let retry = Button::new(tr("Tentar novamente")).variant(Variant::Outline).enabled(!a.loading);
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

    fn list(ids: &[&str]) -> Result<Value, String> {
        Ok(json!({"books": ids.iter().map(|id| json!({"id": id, "title": id, "archived_at": 1})).collect::<Vec<_>>()}))
    }

    fn archive(ids: &[&str]) -> Archive {
        let mut a = Archive::default();
        a.load();
        a.answered("settings_archived", &list(ids), 0.0);
        a
    }

    #[test]
    fn reads_rooms_and_conversations() {
        let v = json!({"books": [
            {"id": "a", "title": "Site", "summary": null, "archived_at": 5, "dm": false, "group": false},
            {"id": "b", "title": "Bia", "summary": "Oi", "archived_at": 6, "dm": true},
            {"id": "c", "title": "Ana, Bia", "archived_at": 7, "group": true},
            {"id": "bad"}
        ]});
        let got: Vec<_> = parse(&v).into_iter().map(|r| (r.id, r.summary, r.chat)).collect();
        assert_eq!(got, [("a".into(), String::new(), false), ("b".into(), "Oi".into(), true), ("c".into(), String::new(), true)]);
    }

    /// The server's ok is not the end: the room leaves with the list that no longer has it.
    #[test]
    fn a_restored_room_leaves_with_the_list() {
        let mut a = archive(&["x", "y"]);
        assert!(a.restore("x"));
        assert!(!a.restore("y"), "one at a time");
        assert!(!a.check(100.0), "no read before the server's answer");
        a.answered("settings_restore", &Ok(json!({"ok": true})), 100.0);
        assert!(a.check(100.0) && !a.check(100.5));
        a.answered("settings_archived_check", &list(&["x", "y"]), 100.6);
        assert_eq!(a.pending.as_deref(), Some("x"), "still listed: still waiting");
        a.answered("settings_archived_check", &Err("offline".into()), 100.7);
        assert!(a.error.is_empty(), "a check that fails says nothing");
        assert!(a.check(101.0));
        a.answered("settings_archived_check", &list(&["y"]), 101.1);
        assert!(a.pending.is_none() && a.rooms.len() == 1);
        a.answered("settings_archived_check", &list(&["x", "y"]), 101.2);
        assert_eq!(a.rooms.len(), 1, "a late check doesn't bring it back");
        assert!(!a.check(200.0) && a.error.is_empty());
    }

    #[test]
    fn a_restore_never_confirmed_says_so() {
        let mut a = archive(&["x"]);
        a.restore("x");
        a.answered("settings_restore", &Ok(json!({})), 10.0);
        let reads = (0..100).filter(|i| a.check(10.0 + *i as f64 / 10.0)).count();
        assert_eq!(reads, CHECKS.len());
        assert!(!a.check(20.0));
        assert_eq!((a.pending.as_deref(), a.error.as_str()), (None, UNCONFIRMED));
        assert!(a.restore("x"), "it can be tried again");
    }

    #[test]
    fn a_refused_restore_keeps_the_room() {
        let mut a = archive(&["x"]);
        a.restore("x");
        a.answered("settings_restore", &Err("403: forbidden".into()), 1.0);
        assert!(a.pending.is_none() && a.rooms.len() == 1);
        assert_eq!(issue(&a.error), tr("Você não tem permissão pra isso."));
    }

    #[test]
    fn a_failed_first_read_can_be_retried() {
        let mut a = Archive::default();
        a.load();
        a.answered("settings_archived", &Err("offline".into()), 0.0);
        assert!(!a.loading && !a.loaded && a.error == "offline");
        a.load();
        assert!(a.loading && a.error.is_empty());
    }
}
