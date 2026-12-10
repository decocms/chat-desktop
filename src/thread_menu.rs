//! A thread's menu, as the web's (room-sidebar/ThreadMenu.svelte, Sidebar.svelte): a right click on a thread's row in
//! the sidebar (or on the open thread's title in the top bar) opens it at the pointer. Copiar link da thread, then
//! Marcar como feita (Reabrir thread when it is done), then Fixar thread (Desafixar thread when it is pinned; Gui
//! #10652: the room's pin, `epic.pin`, puts it on top of everyone's list), then Webhooks, each with the web's icon.
//!
//! The link is the web's `threadLink`: `<origin>/b/<room>?t=<thread>` (targetHref). The status item sends the same
//! `epic.status` as the row's ✓ (`RowAction`). Webhooks: the web opens its HooksDialog over the thread; the desktop has
//! no such dialog, so it opens the thread in the browser, where its menu has Webhooks.

use crate::ds::menu::{Item, MenuUi};
use crate::i18n::tr;
use crate::icons::Icon;
use crate::person::url_encode;
use crate::{App, RowAction, epic_action, jobs, open_url};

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
pub fn thread_link(origin: &str, room: &str, thread: &str) -> String {
    let origin = origin.trim_end_matches('/');
    let room = url_encode(room);
    if thread.is_empty() || thread == "main" {
        format!("{origin}/b/{room}")
    } else {
        format!("{origin}/b/{room}?t={}", url_encode(thread))
    }
}

/// The pin item's label (web ThreadMenu): what a click does.
pub fn pin_label(pinned: bool) -> &'static str {
    if pinned { "Desafixar thread" } else { "Fixar thread" }
}

impl App {
    /// The thread menu's items (ThreadMenu.svelte), into an open menu. `action`: its status item (none for an archived
    /// thread, which no status brings back).
    pub(crate) fn thread_menu_items(&mut self, m: &mut MenuUi, room: &str, epic: &str, action: Option<RowAction>) {
        let link = m.item(Item::new(tr("Copiar link da thread")).icon(Icon::Link));
        self.hits.insert("thread_menu_link".into(), link.rect);
        if link.clicked() {
            self.copy_thread_link(room, epic);
        }
        if let Some(action) = action {
            let status = m.item(Item::new(tr(action.menu_label())).icon(action.icon()).shortcut(done_keys()));
            self.hits.insert("thread_menu_status".into(), status.rect);
            if status.clicked() {
                self.row_status(epic, action);
            }
        }
        let pinned = self.room.as_ref().and_then(|r| r.epics.iter().find(|e| e.id == epic)).is_some_and(|e| e.pinned);
        let pin = m.item(Item::new(tr(pin_label(pinned))).icon(Icon::Pin));
        self.hits.insert("thread_menu_pin".into(), pin.rect);
        if pin.clicked() {
            self.task_write(epic, crate::TaskAct::Pin(!pinned));
            self.say(tr(if pinned { "Thread desafixada" } else { "Thread fixada" }));
        }
        let hooks = m.item(Item::new(tr("Webhooks")).icon(Icon::Link));
        self.hits.insert("thread_menu_hooks".into(), hooks.rect);
        if hooks.clicked() {
            self.open_thread_hooks(room, epic);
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
        let link = thread_link(&jobs::origin(), room, epic);
        let ok = arboard::Clipboard::new().and_then(|mut c| c.set_text(link)).is_ok();
        self.say(tr(if ok { "Link copiado" } else { "Não consegui copiar o link." }));
    }

    /// "Webhooks": the thread in the browser, where its menu opens the web's HooksDialog (no such dialog here).
    pub(crate) fn open_thread_hooks(&mut self, room: &str, epic: &str) {
        let ok = open_url(&thread_link(&jobs::origin(), room, epic)).is_ok();
        self.say(tr(if ok { "Webhooks abrem no navegador" } else { "Não deu pra abrir o navegador." }));
    }
}

#[cfg(test)]
mod tests {
    use super::{pin_label, take_done_key, thread_link};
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

    #[test]
    fn the_pin_item_is_the_webs() {
        assert_eq!((pin_label(false), pin_label(true)), ("Fixar thread", "Desafixar thread"));
    }
}
