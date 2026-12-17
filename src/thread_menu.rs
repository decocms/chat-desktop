//! A thread's menu, as the web's (room-sidebar/ThreadMenu.svelte, Sidebar.svelte): a right click on a thread's row in
//! the sidebar (or on the open thread's title in the top bar) opens it at the pointer. Copiar link da thread, then
//! Dispensar notificações (an open thread of a room you are in, not dismissed yet), Marcar como feita (Reabrir thread when it is done), then Webhooks, each with the web's icon; then, after a
//! separator and only for who may (thread_actions.rs `can_kill_thread`), "Deletar thread" in red. Here too: deleting
//! (the row gone at once, "Thread deletada · Desfazer" for 5 s) and the open thread's title as a field (Renomear).
//!
//! The link is the web's `threadLink`: `<origin>/b/<room>?t=<thread>` (targetHref). The status item sends the same
//! `epic.status` as the row's ✓ (`RowAction`). Webhooks: the web opens its HooksDialog over the thread; the desktop has
//! no such dialog, so it opens the thread in the browser, where its menu has Webhooks.

use crate::ds::menu::{Item, MenuUi};
use crate::i18n::tr;
use crate::icons::Icon;
use crate::person::url_encode;
use crate::theme::Palette;
use crate::thread_actions::{self, Command, TITLE_MAX, Via, can_dismiss, can_kill_thread, last_seen};
use crate::{App, Cmd, PENCIL_W, RowAction, View, actions, ds, epic_action, jobs, open_url};
use egui::{Margin, Sense, vec2};
use std::time::Instant;

/// The menu's width (`w-56`).
pub const WIDTH: f32 = 224.0;

/// The keys that mark the open thread done or reopen it, as this computer writes them (web `threadDoneKeys`).
pub fn done_keys() -> &'static str {
    if cfg!(target_os = "macos") { "⌘⇧E" } else { "Ctrl+Shift+E" }
}

/// ⌘⇧E (Ctrl+Shift+E elsewhere), as the web's RoomHeader: taken only in an open thread (the main thread has none),
/// and never from the composer, whose code block it is (mdkeys.rs).
pub fn take_done_key(i: &mut egui::InputState, in_thread: bool, in_composer: bool) -> bool {
    in_thread && !in_composer && i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::E)
}

/// The web's threadLink: the room with `?t=<thread>`, as every link to a thread in the app (targetHref). The main
/// conversation has no `?t=`.
/// `link` (a room page, thread_link) opened in the browser on purpose: `?web` keeps the web from handing it back to this
/// app (decocms/chat web/features/download/desktopLink.ts STAY, Settings → This device), and the web drops it.
pub fn in_browser(link: &str) -> String {
    format!("{link}{}web", if link.contains('?') { '&' } else { '?' })
}

pub fn thread_link(origin: &str, room: &str, thread: &str) -> String {
    let origin = origin.trim_end_matches('/');
    let room = url_encode(room);
    if thread.is_empty() || thread == "main" {
        format!("{origin}/b/{room}")
    } else {
        format!("{origin}/b/{room}?t={}", url_encode(thread))
    }
}

impl App {
    /// The thread menu's items (ThreadMenu.svelte), into an open menu. `action`: its status item (none for an archived
    /// thread, which no status brings back).
    /// `via`: where it opened (the row, or the open thread's title), as `epic.kill` says it.
    pub(crate) fn thread_menu_items(&mut self, m: &mut MenuUi, room: &str, epic: &str, action: Option<RowAction>, via: Via) {
        let link = m.item(Item::new(tr("Copiar link da thread")).icon(Icon::Link));
        self.hits.insert("thread_menu_link".into(), link.rect);
        if link.clicked() {
            self.copy_thread_link(room, epic);
        }
        let me = self.me_email();
        let mine = self.room.as_ref().filter(|r| r.room_id == room);
        if let Some(r) = mine.filter(|r| can_dismiss(r, epic, &me)) {
            let seen = self.thread_acts.seen_at_open(room, epic, m.ui.ctx().cumulative_pass_nr(), last_seen(r, epic));
            let dismiss = m.item(Item::new(tr("Dispensar notificações")).icon(Icon::BellOff));
            self.hits.insert("thread_menu_dismiss".into(), dismiss.rect);
            if dismiss.clicked() {
                self.thread_cmd(room, thread_actions::dismiss(epic, seen));
            }
        }
        if let Some(action) = action {
            let status = m.item(Item::new(tr(action.menu_label())).icon(action.icon()).shortcut(done_keys()));
            self.hits.insert("thread_menu_status".into(), status.rect);
            if status.clicked() {
                self.row_status(epic, action);
            }
        }
        let hooks = m.item(Item::new(tr("Webhooks")).icon(Icon::Zap));
        self.hits.insert("thread_menu_hooks".into(), hooks.rect);
        if hooks.clicked() {
            self.open_thread_hooks(room, epic);
        }
        // "Deletar thread": last, after a separator, only for who may (no item rather than a disabled one)
        let killable = self.room.as_ref().filter(|r| r.room_id == room).and_then(|r| r.epics.iter().find(|e| e.id == epic)).is_some_and(|e| can_kill_thread(e, &me));
        if killable {
            m.separator();
            let kill = m.item(Item::new(tr("Deletar thread")).icon(Icon::Trash).destructive());
            self.hits.insert("thread_menu_kill".into(), kill.rect);
            if kill.clicked() {
                self.kill_thread(room, epic, via);
            }
        }
    }

    /// "Deletar thread" (web threadActions.ts killThread): no confirmation; the row leaves at once, `epic.kill` goes,
    /// the open thread goes back to the room's main conversation, and the notice offers "Desfazer" for 5 s.
    pub(crate) fn kill_thread(&mut self, room: &str, id: &str, via: Via) {
        let Some(r) = self.room.as_mut().filter(|r| r.room_id == room) else { return };
        let Some(c) = self.thread_acts.kill(r, id, via, Instant::now()) else { return };
        self.thread_cmd(room, c);
        if self.room_id.as_deref() == Some(room) && self.view == View::Epic(id.to_string()) {
            self.go(View::Main);
        }
        self.say_undo(tr("Thread deletada"));
    }

    /// The notice's "Desfazer": `epic.restore` goes (within 5 s of the kill); its answer says "Thread de volta" or why
    /// not.
    pub(crate) fn thread_undo(&mut self) {
        if let Some((room, c)) = self.thread_acts.undo(Instant::now()) {
            self.thread_cmd(&room, c);
        }
    }

    /// One of thread_actions.rs' commands to `room` as the person (as `act`, which writes to the open room). The
    /// bench's probe records it, and only its `write_*` checks really send it.
    pub(crate) fn thread_cmd(&mut self, room: &str, c: Command) {
        if let Some(p) = self.probe.as_mut() {
            p.sent = Some(format!("{} {}", c.method, c.params));
            if !actions::probe_writes(&p.name) {
                return;
            }
        }
        self.tx.send(Cmd::RoomCmd { room: room.to_string(), cmd: c.value() }).ok();
    }

    /// The open thread's title as a field (web RoomBarTitle `editing`): the same font and height, no frame, its text
    /// all selected when it opens, at most 200 characters, the pencil's place kept after it. Enter or a click away
    /// saves (nothing when there is nothing new), Esc puts the title back.
    pub(crate) fn thread_title_field(&mut self, ui: &mut egui::Ui, max_w: f32, p: &Palette) {
        let Some(edit) = self.thread_acts.editing.as_mut() else { return };
        let id = egui::Id::new(("thread_title_field", edit.id.as_str()));
        let font = ds::body(ds::weight::MEDIUM);
        // field-sizing: content, with room for the caret
        let text_w = ui.painter().layout_no_wrap(edit.draft.clone(), font.clone(), p.foreground).size().x;
        let w = (text_w + 4.0).clamp(8.0, max_w);
        let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let field = egui::TextEdit::singleline(&mut edit.draft).id(id).font(font).text_color(p.foreground).frame(egui::Frame::NONE).margin(Margin::ZERO).vertical_align(egui::Align::Center).char_limit(TITLE_MAX).desired_width(w);
        let resp = ui.add_sized(vec2(w, 24.0), field);
        let opening = std::mem::take(&mut edit.focus);
        if opening {
            resp.request_focus();
            if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) {
                let end = egui::text::CCursor::new(edit.draft.chars().count());
                st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
                st.store(ui.ctx(), id);
            }
        }
        self.hits.insert("thread_title_field".into(), resp.rect);
        ui.allocate_exact_size(vec2(PENCIL_W - 4.0, PENCIL_W - 4.0), Sense::hover());
        // the field lost its focus while it was not drawn (the room or the home on screen meanwhile): closed unsaved,
        // as the web's field closes when its thread leaves the screen
        if !opening && !resp.has_focus() && !resp.lost_focus() {
            self.thread_acts.editing = None;
            return;
        }
        if resp.lost_focus() {
            let Some(room) = self.room.as_mut() else { return };
            if let Some(c) = self.thread_acts.stop_edit(!esc, room) {
                let room = room.room_id.clone();
                self.thread_cmd(&room, c);
            }
        }
    }

    /// ⌘⇧E: the open thread's status item (Marcar como feita, or Reabrir thread), with its notice.
    pub(crate) fn thread_done_key(&mut self) {
        let Some(e) = self.current_epic() else { return };
        let (id, action) = (e.id.clone(), epic_action(e));
        if let Some(action) = action {
            self.row_status(&id, action);
        }
    }

    /// "Copiar link da thread": the web's link on the clipboard, and the foot's pill says so.
    pub(crate) fn copy_thread_link(&mut self, room: &str, epic: &str) {
        self.copy_url(thread_link(&jobs::origin(), room, epic));
    }

    /// "Copiar link do app" (links::app_link), as `copy_thread_link`. Built on the click: `origin` reads the disk.
    pub(crate) fn copy_app_link(&mut self, room: &str, conn: Option<&str>, tool: &str) -> bool {
        match crate::links::app_link(&jobs::origin(), room, conn, tool) {
            Some(link) => self.copy_url(link),
            None => {
                self.say(tr("Não consegui copiar o link."));
                false
            }
        }
    }

    /// `link` on the clipboard, and the foot's pill says so. Whether it got there.
    pub(crate) fn copy_url(&mut self, link: String) -> bool {
        let ok = arboard::Clipboard::new().and_then(|mut c| c.set_text(link)).is_ok();
        self.say(tr(if ok { "Link copiado" } else { "Não consegui copiar o link." }));
        ok
    }

    /// "Webhooks": the thread in the browser, where its menu opens the web's HooksDialog (no such dialog here).
    pub(crate) fn open_thread_hooks(&mut self, room: &str, epic: &str) {
        let ok = open_url(&in_browser(&thread_link(&jobs::origin(), room, epic))).is_ok();
        self.say(tr(if ok { "Webhooks abrem no navegador" } else { "Não deu pra abrir o navegador." }));
    }
}

#[cfg(test)]
mod tests {
    use super::{in_browser, take_done_key, thread_link};
    use crate::api::Epic;
    use crate::{RowAction, epic_action};
    use serde_json::json;

    #[test]
    fn cmd_shift_e_marks_the_open_thread_done_but_not_in_the_composer_or_main() {
        let press = |modifiers: egui::Modifiers, in_thread: bool, in_composer: bool| {
            let mut i = egui::InputState::default();
            i.modifiers = modifiers;
            i.events.push(egui::Event::Key { key: egui::Key::E, physical_key: None, pressed: true, repeat: false, modifiers });
            take_done_key(&mut i, in_thread, in_composer)
        };
        let cmd_shift = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
        assert!(press(cmd_shift, true, false));
        assert!(!press(cmd_shift, false, false), "the main thread: nothing");
        assert!(!press(cmd_shift, true, true), "the composer keeps it for its code block");
        assert!(!press(egui::Modifiers::COMMAND, true, false), "⌘E is the composer's code mark, not this");
    }

    #[test]
    fn a_link_opened_in_the_browser_stays_there() {
        assert_eq!(in_browser("https://chat.decocms.com/b/e557920a4fe6"), "https://chat.decocms.com/b/e557920a4fe6?web");
        assert_eq!(in_browser("https://chat.decocms.com/b/e557920a4fe6?t=be7c4b3e"), "https://chat.decocms.com/b/e557920a4fe6?t=be7c4b3e&web");
    }

    #[test]
    fn the_link_is_the_webs_thread_link() {
        assert_eq!(thread_link("https://chat.decocms.com", "e557920a4fe6", "be7c4b3e"), "https://chat.decocms.com/b/e557920a4fe6?t=be7c4b3e");
        assert_eq!(thread_link("https://chat.decocms.com/", "e557920a4fe6", "main"), "https://chat.decocms.com/b/e557920a4fe6");
        assert_eq!(thread_link("http://127.0.0.1:8811", "r1", ""), "http://127.0.0.1:8811/b/r1");
        assert_eq!(thread_link("https://c.x", "r1", "a b"), "https://c.x/b/r1?t=a%20b");
    }

    #[test]
    fn the_status_item_is_the_webs() {
        let epic = |status: &str, archived: bool| -> Epic { serde_json::from_value(json!({"id": "e1", "title": "t", "status": status, "archived": archived})).unwrap() };
        assert_eq!(epic_action(&epic("doing", false)), Some(RowAction::Done));
        assert_eq!(epic_action(&epic("", false)), Some(RowAction::Done));
        assert_eq!(epic_action(&epic("done", false)), Some(RowAction::Reopen));
        assert_eq!(epic_action(&epic("dismissed", true)), Some(RowAction::Reopen));
        assert_eq!(epic_action(&epic("doing", true)), None, "archived: no status brings it back");
        assert_eq!((RowAction::Done.menu_label(), RowAction::Reopen.menu_label()), ("Marcar como feita", "Reabrir thread"));
    }
}
