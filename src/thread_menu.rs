//! A thread's menu, as the web's (room-sidebar/ThreadMenu.svelte, Sidebar.svelte): a right click on a thread's row in
//! the sidebar (or on the open thread's title in the top bar) opens it at the pointer; Shift+F10 on the focused row, else
//! the open one, opens it under the row (web roomMenuTrigger.ts). Copiar link da thread, Renomear thread (only for who
//! may, thread_actions.rs `can_rename_thread`: the open thread's title becomes its field; another thread opens first),
//! one read item never disabled (`read_item`: "Marcar como lida" while the row is bold, else "Marcar como não lida";
//! `POST /api/books/<id>/threads/<thread>/read {read}`; the open thread marked unread gives way to the room's main, as
//! the web), then
//! Não tenho interesse (web's words; it dismisses the thread's notifications: an open thread of a room you are in, not dismissed yet), Marcar como feita (Reabrir thread when it is done), then Webhooks, each with the web's icon; then, after a
//! separator and only for who may (thread_actions.rs `can_kill_thread`), "Deletar thread" in red. The thread's card
//! under its message opens it too, without the status item and Webhooks (web ThreadCards.svelte). Here too: deleting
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
use crate::thread_actions::{self, Command, TITLE_MAX, Via, can_dismiss, can_kill_thread, can_rename_thread, last_seen};
use crate::{App, Cmd, PENCIL_W, RowAction, View, actions, ds, epic_action, jobs, open_url};
use egui::{Margin, Sense, vec2};
use std::time::Instant;

/// The row after `id` in `rows` for which `open` holds, else the nearest one above (web inbox.ts `threadAfterDone`).
/// None: `id` is not in `rows`; Some(None): no other open row.
pub(crate) fn thread_after_done<'a>(rows: &[&'a str], id: &str, open: impl Fn(&str) -> bool) -> Option<Option<&'a str>> {
    let at = rows.iter().position(|r| *r == id)?;
    let open = |r: &&&'a str| **r != id && open(r);
    Some(rows[at + 1..].iter().find(open).or_else(|| rows[..at].iter().rev().find(open)).copied())
}

/// The read item of a thread's menu (and of a room's, for its main): `new` (the row is bold, `inbox::thread_bold`)
/// → "Marcar como lida", else "Marcar como não lida". Never disabled (Pamela, deco.chat 04b8d09e).
pub fn read_item(new: bool) -> (&'static str, Icon) {
    if new { ("Marcar como lida", Icon::CircleCheck) } else { ("Marcar como não lida", Icon::Mail) }
}

/// `POST` here `{read}` reads a conversation for you or makes it unread (decocms/chat; thread "main": the room's own).
pub fn read_path(room: &str, thread: &str) -> String {
    format!("/api/books/{}/threads/{}/read", url_encode(room), url_encode(thread))
}

/// The menu's width (`w-56`).
pub const WIDTH: f32 = 224.0;

/// The keys that mark the open thread done or reopen it, as this computer writes them (web `threadDoneKeys`).
pub fn done_keys() -> &'static str {
    if cfg!(target_os = "macos") { "⌘⇧E" } else { "Ctrl+Shift+E" }
}

/// The same keys one by one, for a tooltip's gray `kbd`s after its label (`ds::tooltip::Tip::keys`; Gui, msg 8844:
/// the done's hover says its shortcut, so it is learnt the first time).
pub fn done_key_list() -> [&'static str; 3] {
    if cfg!(target_os = "macos") { ["⌘", "⇧", "E"] } else { ["Ctrl", "Shift", "E"] }
}

/// ⌘⇧E (Ctrl+Shift+E elsewhere), as the web's RoomHeader: taken only in an open thread (the main thread has none),
/// the composer's focus or not (Gui, thread 000df478: it used to be the composer's code block there; the block is the
/// format bar's button now).
pub fn take_done_key(i: &mut egui::InputState, in_thread: bool) -> bool {
    in_thread && i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::E)
}

/// `link` (a room page, thread_link) opened in the browser on purpose: `?web` keeps the web from handing it back to this
/// app (decocms/chat web/features/download/desktopLink.ts STAY, Settings → This device), and the web drops it.
pub fn in_browser(link: &str) -> String {
    format!("{link}{}web", if link.contains('?') { '&' } else { '?' })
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

impl App {
    /// The thread menu's items (ThreadMenu.svelte), into an open menu. `action`: its status item (none for an archived
    /// thread, which no status brings back).
    /// `via`: where it opened (the row, the open thread's title, or its card under the message), as `epic.kill` says it.
    pub(crate) fn thread_menu_items(&mut self, m: &mut MenuUi, room: &str, epic: &str, action: Option<RowAction>, via: Via) {
        let link = m.item(Item::new(tr("Copiar link da thread")).icon(Icon::Link));
        self.hits.insert("thread_menu_link".into(), link.rect);
        if link.clicked() {
            self.copy_thread_link(room, epic);
        }
        let me = self.me_email();
        if self.room.as_ref().filter(|r| r.room_id == room).is_some_and(|r| can_rename_thread(r, epic, &me)) {
            let rename = m.item(Item::new(tr("Renomear thread")).icon(Icon::Pencil));
            self.hits.insert("thread_menu_rename".into(), rename.rect);
            if rename.clicked() {
                self.menu_rename(room, epic);
            }
        }
        let new = self.thread_new(room, epic);
        let (label, icon) = read_item(new);
        let read = m.item(Item::new(tr(label)).icon(icon));
        self.hits.insert("thread_menu_read".into(), read.rect);
        if read.clicked() {
            self.mark_thread(room, epic, new);
        }
        let mine = self.room.as_ref().filter(|r| r.room_id == room);
        if let Some(r) = mine.filter(|r| can_dismiss(r, epic, &me)) {
            let seen = self.thread_acts.seen_at_open(room, epic, m.ui.ctx().cumulative_pass_nr(), last_seen(r, epic));
            let dismiss = m.item(Item::new(tr("Não tenho interesse")).icon(Icon::BellOff));
            self.hits.insert("thread_menu_dismiss".into(), dismiss.rect);
            if dismiss.clicked() {
                // the same dismissal as Pra você's: the row leaves the room's list at once (decocms/chat#1534)
                self.dismiss_thread(room, epic, seen);
            }
        }
        if let Some(action) = action {
            let status = m.item(Item::new(tr(action.menu_label())).icon(action.icon()).shortcut(done_keys()));
            self.hits.insert("thread_menu_status".into(), status.rect);
            if status.clicked() {
                self.row_status(epic, action);
            }
        }
        // the card under the message has no Webhooks (web ThreadCards passes no onhooks)
        if via != Via::Card {
            let hooks = m.item(Item::new(tr("Webhooks")).icon(Icon::Zap));
            self.hits.insert("thread_menu_hooks".into(), hooks.rect);
            if hooks.clicked() {
                self.open_thread_hooks(room, epic);
            }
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

    /// The thread's row is bold in the open room's list (`inbox::thread_bold` as main.rs `InboxLine::bold`): its red
    /// number (/api/me `counts`, unless done or dismissed) or a line you have not seen.
    pub(crate) fn thread_new(&self, room: &str, epic: &str) -> bool {
        let Some(r) = self.room.as_ref().filter(|r| r.room_id == room) else { return false };
        let hidden = self.hidden_threads();
        let red = self.thread_counts.get(room).and_then(|t| t.get(epic)).copied().filter(|_| crate::live::counted(room, epic, &hidden)).unwrap_or(0);
        let unread = r.live.as_ref().is_some_and(|l| l.unread.contains(epic));
        crate::inbox::thread_bold(red.into(), 1, i64::from(!unread), r.dismissed(epic))
    }

    /// "Marcar como lida" (`read`) / "Marcar como não lida": drawn at once (the row's bold and red number, the room's
    /// number), then `POST /threads/<thread>/read {read}`; /api/me follows (room_menu.rs `room_wrote`). The open thread
    /// marked unread gives way to the room's main first, or the open view would read it again at once (as the web).
    pub(crate) fn mark_thread(&mut self, room: &str, epic: &str, read: bool) {
        let key = format!("{room}/{epic}");
        if read {
            crate::live::read_now(&mut self.thread_counts, &mut self.waits, room, epic);
            let seen = self.room.as_ref().filter(|r| r.room_id == room).map_or(0, |r| last_seen(r, epic));
            let at = self.thread_reads.entry(key).or_default();
            *at = (*at).max(seen);
        } else {
            if self.room_id.as_deref() == Some(room) && self.view == View::Epic(epic.to_string()) {
                self.go(View::Main);
            }
            crate::live::unread_now(&mut self.thread_counts, room, epic);
            self.thread_reads.remove(&key);
        }
        if let Some(l) = self.room.as_mut().map(std::sync::Arc::make_mut).filter(|r| r.room_id == room).and_then(|r| r.live.as_mut()) {
            if read {
                l.unread.remove(epic);
            } else {
                l.unread.insert(epic.to_string());
            }
        }
        self.recount();
        let (room, epic) = (room.to_string(), epic.to_string());
        let kind = if read { "thread_read" } else { "thread_unread" };
        self.person_write(kind, format!("{room}/{epic}"), move |pe| pe.api_post(&read_path(&room, &epic), serde_json::json!({ "read": read })));
    }

    /// "Renomear thread": the open thread's title becomes its field (the top bar's rename, `thread_title_field`);
    /// another thread opens first.
    pub(crate) fn menu_rename(&mut self, room: &str, epic: &str) {
        let Some(title) = self.room.as_ref().filter(|r| r.room_id == room).and_then(|r| r.epics.iter().find(|e| e.id == epic)).map(|e| e.title.clone()) else { return };
        let here = self.room_id.as_deref() == Some(room) && self.view == View::Epic(epic.to_string());
        if !here {
            self.go(View::Epic(epic.to_string()));
        }
        self.thread_acts.start_edit(room, epic, &title);
    }

    /// "Deletar thread" (web threadActions.ts killThread): no confirmation; the row leaves at once, `epic.kill` goes,
    /// the open thread goes back to the room's main conversation, and the notice offers "Desfazer" for 5 s.
    pub(crate) fn kill_thread(&mut self, room: &str, id: &str, via: Via) {
        let Some(r) = self.room.as_mut().map(std::sync::Arc::make_mut).filter(|r| r.room_id == room) else { return };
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

    /// A thread's new state from the row's ✓ / reopen, the menu or the status pill (web session.ts `edit`): live, it
    /// is drawn at once and a refusal puts it back with the sidebar's MutationStatus line (thread_actions.rs
    /// `set_status`); `refused`: the notice then. Without a live session, the old /mcp tool as before.
    pub(crate) fn thread_status(&mut self, epic: &str, status: &'static str, refused: Option<&'static str>) {
        // the open thread marked done here (⌘⇧E, its menu, its row's ✓, the status pill): it leaves the list on screen
        // (the room's, Todas too, or the Inbox's beside it) while it stays done, and the list's next one opens (Gui,
        // thread 000df478)
        let done = status == "done";
        let key = format!("{}/{epic}", self.room_id.as_deref().unwrap_or_default());
        let beside = self.smart.beside.is_some() && self.smart.beside == self.room_id && self.view == View::Epic(epic.into());
        let next = if done && !beside { self.next_after_done(epic) } else { None };
        if done {
            self.smart.gone.insert(key.clone());
        } else {
            self.smart.gone.remove(&key);
        }
        self.write_thread_status(epic, status, refused);
        if beside && done {
            self.smart_after_done(&key);
        } else if let Some(view) = next {
            self.go(view);
        }
    }

    /// The thread to open when the open thread `epic` is marked done (Gui, thread 000df478; web inbox.ts
    /// `threadAfterDone`, decocms/chat#1457): the next open row under it in the room's list as drawn, else the nearest
    /// open one above, else the main conversation. None (stay): `epic` is not the open thread, or not in the list on
    /// screen (sidebar closed, a search, the room beside the Inbox).
    fn next_after_done(&self, epic: &str) -> Option<View> {
        let room = self.room.as_ref()?;
        if self.view != View::Epic(epic.into()) || !self.sidebar_open || self.smart.beside.as_deref() == Some(room.room_id.as_str()) {
            return None;
        }
        let prefix = format!("{}/", room.room_id);
        let ids: Vec<&str> = self.thread_drawn.iter().filter_map(|k| k.strip_prefix(&prefix)).collect();
        let open = |id: &str| room.epics.iter().any(|e| e.id == id && !e.archived && !matches!(e.status.as_str(), "done" | "dismissed"));
        thread_after_done(&ids, epic, open).map(|next| next.map_or(View::Main, |id| View::Epic(id.into())))
    }

    fn write_thread_status(&mut self, epic: &str, status: &'static str, refused: Option<&'static str>) {
        let room = self.room_id.clone().unwrap_or_default();
        let live = self.room.as_ref().is_some_and(|r| r.live.is_some() && r.room_id == room);
        if !live || !crate::chat_channel::allows_command(&room, thread_actions::STATUS) {
            if let Some(e) = self.room.as_mut().map(std::sync::Arc::make_mut).and_then(|r| r.epics.iter_mut().find(|e| e.id == epic)) {
                e.status = status.into();
            }
            self.act(thread_actions::STATUS, serde_json::json!({"id": epic, "status": status}), Some(("update_thread", serde_json::json!({"epic_id": epic, "status": status}))));
            return;
        }
        let Some(r) = self.room.as_mut().map(std::sync::Arc::make_mut) else { return };
        if let Some(c) = self.thread_acts.set_status(r, epic, status, refused) {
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
            let Some(room) = self.room.as_mut().map(std::sync::Arc::make_mut) else { return };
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
                self.say(tr("Não deu para copiar o link."));
                false
            }
        }
    }

    /// `link` on the clipboard, and the foot's pill says so. Whether it got there.
    pub(crate) fn copy_url(&mut self, link: String) -> bool {
        let ok = arboard::Clipboard::new().and_then(|mut c| c.set_text(link)).is_ok();
        self.say(tr(if ok { "Link copiado" } else { "Não deu para copiar o link." }));
        ok
    }

    /// "Webhooks": the thread in the browser, where its menu opens the web's HooksDialog (no such dialog here).
    pub(crate) fn open_thread_hooks(&mut self, room: &str, epic: &str) {
        let ok = open_url(&in_browser(&thread_link(&jobs::origin(), room, epic))).is_ok();
        self.say(tr(if ok { "Webhooks abrem no navegador" } else { "Não deu para abrir o navegador." }));
    }
}

#[cfg(test)]
mod after_done_tests {
    use super::thread_after_done;

    #[test]
    fn next_below_else_above_else_main() {
        let rows = ["a", "b", "c", "d"];
        let open = |done: &'static [&'static str]| move |id: &str| !done.contains(&id);
        assert_eq!(thread_after_done(&rows, "b", open(&["b", "c"])), Some(Some("d"))); // a done row is skipped
        assert_eq!(thread_after_done(&rows, "d", open(&["d", "c"])), Some(Some("b"))); // the last: the one above
        assert_eq!(thread_after_done(&rows, "a", open(&["a", "b", "c", "d"])), Some(None)); // none left: main
        assert_eq!(thread_after_done(&rows, "x", open(&[])), None); // not in the list: stay
    }
}

#[cfg(test)]
mod read_item_tests {
    use super::{read_item, read_path};
    use crate::icons::Icon;

    /// one item, never disabled: "Marcar como lida" with news, else "Marcar como não lida" (Pamela, deco.chat 04b8d09e)
    #[test]
    fn read_or_unread() {
        assert_eq!(read_item(true), ("Marcar como lida", Icon::CircleCheck));
        assert_eq!(read_item(false), ("Marcar como não lida", Icon::Mail));
        assert_eq!(crate::i18n::tr_in(true, "Marcar como não lida"), "Mark as unread");
        assert_eq!(crate::i18n::tr_in(true, "Marcar como lida"), "Mark as read");
    }

    #[test]
    fn the_route() {
        assert_eq!(read_path("r-produto", "e1"), "/api/books/r-produto/threads/e1/read");
        assert_eq!(read_path("r produto", "main"), "/api/books/r%20produto/threads/main/read");
    }
}
