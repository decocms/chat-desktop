//! "Deletar thread" and "Renomear thread", as the web's (room-sidebar/threadActions.ts, room-sidebar/session.ts
//! RoomMutations, shared/threadKill.ts): who may do them, the command each sends, what is drawn at once and what a
//! refusal puts back. Pure state, no egui: thread_menu.rs (the menu's item, the notice's Desfazer) and main.rs
//! (`top_bar`: the title that becomes a field) draw it and send the commands it hands back.
//!
//! Deletar: no confirmation. The thread leaves the list at once (drawn as gone until the room's copy drops it), the
//! room gets `epic.kill {id, via}`, and the room's notice says "Thread deletada" with "Desfazer" for `UNDO`; Desfazer
//! sends `epic.restore {id}` (the thread comes back with the room's copy, it is not opened again). A refused kill puts
//! the row back where it was and says why. Renomear: the new title, trimmed, is drawn at once in the bar and the list,
//! the room gets `epic.rename {id, title}`; a refusal puts the old title back and says why.
//!
//! Estado (web session.ts `edit` with `epic.status`, `patchOf`/`shows`): the new status is drawn at once in the list
//! and the pill, the room gets `epic.status {id, status}`; a refusal puts the old one back and the sidebar's
//! MutationStatus line says why; an answered (or lost) one stays drawn until the room's copy shows it, at most CONFIRM.
//! The web's thread order (`epic.order`) has no UI here; suggestions (`suggestion`) are suggestion.rs's.

use crate::api::{Epic, Room, split_from};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// How long "Thread deletada · Desfazer" stays (web THREAD_KILL_UNDO_MS).
pub const UNDO: Duration = Duration::from_millis(5000);
/// The title field's limit (web `maxlength={200}`; the server cuts at 200 after its trim, Book.renameEpic).
pub const TITLE_MAX: usize = 200;
/// How long a change answered (or whose answer was lost) stays drawn without the room's copy showing it (web
/// CONFIRM_MS, shared/sendMetrics.ts).
const CONFIRM: Duration = Duration::from_secs(10);
/// The call's chat (web CALL_THREAD): no title to rename.
const CALL_THREAD: &str = "call";

/// The commands these send: their answers come back as `Ev::Epic` (live.rs `Out::Epic`), not as a banner.
pub const METHODS: [&str; 5] = ["epic.kill", "epic.restore", "epic.rename", STATUS, DISMISS];
/// A thread's state (web session.ts `edit` with `epic.status`).
pub const STATUS: &str = "epic.status";
/// "Não tenho interesse": the thread's notifications dismissed (web threadActions.ts dismissThreadNotification).
pub const DISMISS: &str = "thread.dismiss";

/// Why one of METHODS didn't go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Surely not done: the room refused it, or it never left.
    Refused,
    /// The room refused a `thread.dismiss`: the thread has messages newer than the ones seen here ("thread changed").
    Changed,
    /// No answer (a timeout, a dropped connection, a server error): it may have landed.
    Lost,
}

/// Where "Deletar thread" was chosen: the `via` of `epic.kill` (shared/commands.ts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    /// The thread's row in the sidebar.
    Menu,
    /// The open thread's title in the top bar (its right click opens the same menu).
    Header,
    /// The thread's card under the message it started from (web ThreadCards.svelte).
    Card,
}

impl Via {
    pub fn as_str(self) -> &'static str {
        match self {
            Via::Menu => "menu",
            Via::Header => "header",
            Via::Card => "card",
        }
    }
}

/// A room command to send (`{"t": method, …params}`).
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub method: &'static str,
    pub params: Value,
}

impl Command {
    /// The command as the room reads it.
    pub fn value(&self) -> Value {
        let mut v = self.params.clone();
        v["t"] = json!(self.method);
        v
    }
}

/// shared/threadKill.ts `person`: an email (it has an @), lower case; anything else is nobody.
fn person(email: &str) -> Option<String> {
    let email = email.trim();
    email.contains('@').then(|| email.to_lowercase())
}

/// The thread's owner's email: the app keeps it as "Name <email>" (live.rs `who`) or the bare email.
fn owner_email(owner: &str) -> &str {
    match split_from(owner) {
        (bare, "") => bare,
        (_, email) => email,
    }
}

/// shared/threadKill.ts `canKillThread`: with `can_kill` on the thread, your email (lower case) is in it; without it,
/// only the thread's owner (lower case); with no email of yours, nobody. The server checks the same list.
pub fn can_kill_thread(epic: &Epic, me: &str) -> bool {
    let email = me.to_lowercase();
    if email.is_empty() {
        return false;
    }
    match &epic.can_kill {
        Some(list) => list.iter().any(|k| *k == email),
        None => epic.owner.as_deref().and_then(|o| person(owner_email(o))).is_some_and(|own| own == email),
    }
}

/// web threadActions.ts `canRenameThread`: a thread that is not the main one nor the call's chat, a member of the room
/// (`members` rows are "email @handle"), and the thread is one of the room's.
pub fn can_rename_thread(room: &Room, thread: &str, me: &str) -> bool {
    thread != "main"
        && thread != CALL_THREAD
        && !me.is_empty()
        && room.members.iter().any(|m| m.split_whitespace().next() == Some(me))
        && room.epics.iter().any(|e| e.id == thread)
}

/// web Sidebar.svelte `ondismiss`: an open thread of a room you are a member of, its notifications not dismissed yet.
pub fn can_dismiss(room: &Room, thread: &str, me: &str) -> bool {
    !me.is_empty()
        && room.members.iter().any(|m| m.split_whitespace().next() == Some(me))
        && room.epics.iter().any(|e| e.id == thread && !e.archived && e.status != "done" && e.status != "dismissed")
        && !room.dismissed(thread)
}

/// The newest message of `thread` this app has (0: none): what "Não tenho interesse" says you saw.
pub fn last_seen(room: &Room, thread: &str) -> i64 {
    room.messages.iter().filter(|m| m.epic_id.as_deref() == Some(thread)).map(|m| m.id).max().unwrap_or(0)
}

/// "Não tenho interesse" (the room sidebar's menu): nothing is drawn at once (the room's `threadFollow` takes the thread out of "Pra você").
pub fn dismiss(id: &str, seen: i64) -> Command {
    Command { method: DISMISS, params: json!({"id": id, "client_id": crate::actions::client_id(), "seen_id": seen}) }
}

/// web threadActions.ts `renamedTitle`: the title to send, or None when there is nothing to save (empty, only spaces,
/// or the title shown now, both trimmed).
pub fn renamed_title(draft: &str, shown: &str) -> Option<String> {
    let title = draft.trim();
    (!title.is_empty() && title != shown.trim()).then(|| title.to_string())
}

/// The title drawn at once for a rename (web session.ts `patchOf`): trimmed, at most TITLE_MAX characters.
fn drawn_title(title: &str) -> String {
    title.trim().chars().take(TITLE_MAX).collect()
}

/// A thread killed here: hidden until the room's copy drops it, a refusal, Desfazer, or CONFIRM after its answer.
struct Kill {
    room: String,
    /// The thread as it was, and its place in the list: a refusal puts it back there.
    epic: Epic,
    at: usize,
    /// When the room answered it (ok, or lost on the way).
    settled: Option<Instant>,
}

/// A rename drawn over the room's copy until the copy shows it, a refusal, or CONFIRM after its answer.
struct Rename {
    room: String,
    id: String,
    title: String,
    /// The title before it: a refusal puts it back.
    was: String,
    settled: Option<Instant>,
}

/// A status drawn over the room's copy (web session.ts Draw `edit` with `patchOf(epic.status)`): until the room
/// answers, then until the copy shows it or CONFIRM after the answer. Several may be in flight for one thread, oldest
/// first, as the web's overlay.
struct Status {
    room: String,
    id: String,
    status: String,
    /// The status before it: a refusal puts it back.
    was: String,
    /// What the notice says when the room refuses it (web toggleThreadDone; the status pill says nothing more).
    refused: Option<&'static str>,
    settled: Option<Instant>,
}

/// web session.ts `shows`: the room's copy shows the status.
fn shows(epic: &Epic, status: &str) -> bool {
    epic.status == status
}

/// The open thread's title being edited in the top bar (web RoomBarTitle `editing`).
#[derive(Clone, Debug, PartialEq)]
pub struct Editing {
    pub room: String,
    pub id: String,
    pub draft: String,
    /// The field takes the focus, its text all selected, on its first frame.
    pub focus: bool,
}

/// What a room's thread kills and renames keep between frames.
#[derive(Default)]
pub struct ThreadActs {
    kills: Vec<Kill>,
    renames: Vec<Rename>,
    statuses: Vec<Status>,
    /// The notice's Desfazer: the killed thread (room, id) and when.
    undo: Option<(String, String, Instant)>,
    pub editing: Option<Editing>,
    /// The thread menu open now: its room and thread, the last pass it was drawn and the newest message when it opened.
    menu: Option<(String, String, u64, i64)>,
    /// The last kill or rename the room refused: its room and the refusal's words (web session.ts RoomMutations
    /// `state` phase "error"); the next kill or rename clears it, as the web's `send`.
    refused: Option<(String, String, &'static str)>,
}

impl ThreadActs {
    /// The newest message of the thread when its menu opened (web Sidebar `menu.seenId`), `last` being the newest now:
    /// a message that comes with the menu open is not one you saw.
    pub fn seen_at_open(&mut self, room: &str, id: &str, pass: u64, last: i64) -> i64 {
        let seen = match &self.menu {
            Some((r, i, p, seen)) if r == room && i == id && p + 1 >= pass => *seen,
            _ => last,
        };
        self.menu = Some((room.into(), id.into(), pass, seen));
        seen
    }

    /// "Deletar thread": the thread leaves `room` at once, Desfazer opens for UNDO, and the command to send. None when
    /// the room has no such thread.
    pub fn kill(&mut self, room: &mut Room, id: &str, via: Via, now: Instant) -> Option<Command> {
        let at = room.epics.iter().position(|e| e.id == id)?;
        self.refused = None;
        let epic = room.epics.remove(at);
        self.kills.retain(|k| !(k.room == room.room_id && k.epic.id == id));
        self.kills.push(Kill { room: room.room_id.clone(), epic, at, settled: None });
        self.undo = Some((room.room_id.clone(), id.to_string(), now));
        if self.editing.as_ref().is_some_and(|e| e.room == room.room_id && e.id == id) {
            self.editing = None;
        }
        Some(Command { method: "epic.kill", params: json!({"id": id, "via": via.as_str()}) })
    }

    /// The notice's Desfazer is still there (UNDO after the kill).
    pub fn can_undo(&self, now: Instant) -> bool {
        self.undo.as_ref().is_some_and(|(_, _, at)| now.saturating_duration_since(*at) < UNDO)
    }

    /// "Desfazer": within UNDO, `epic.restore` for the killed thread, to its room. It is drawn again when the room's
    /// copy brings it back (web session.ts `restore`); nothing reopens it on screen. After UNDO, nothing.
    pub fn undo(&mut self, now: Instant) -> Option<(String, Command)> {
        if !self.can_undo(now) {
            self.undo = None;
            return None;
        }
        let (room, id, _) = self.undo.take()?;
        self.kills.retain(|k| !(k.room == room && k.epic.id == id));
        Some((room, Command { method: "epic.restore", params: json!({"id": id}) }))
    }

    /// "Renomear thread": the title to send (renamed_title) drawn at once in `room`, and its command. None when there
    /// is nothing to save or no such thread.
    pub fn rename(&mut self, room: &mut Room, id: &str, draft: &str) -> Option<Command> {
        let epic = room.epics.iter_mut().find(|e| e.id == id)?;
        let title = renamed_title(draft, &epic.title)?;
        self.refused = None;
        let was = std::mem::replace(&mut epic.title, drawn_title(&title));
        self.renames.retain(|r| !(r.room == room.room_id && r.id == id));
        self.renames.push(Rename { room: room.room_id.clone(), id: id.to_string(), title: drawn_title(&title), was, settled: None });
        Some(Command { method: "epic.rename", params: json!({"id": id, "title": title}) })
    }

    /// A thread's new state (web session.ts `edit({t: "epic.status"})`): drawn at once in `room`, and its command.
    /// `refused`: the notice when the room refuses it. None when the room has no such thread.
    pub fn set_status(&mut self, room: &mut Room, id: &str, status: &str, refused: Option<&'static str>) -> Option<Command> {
        let epic = room.epics.iter_mut().find(|e| e.id == id)?;
        self.refused = None;
        let drawn = std::mem::replace(&mut epic.status, status.to_string());
        // the copy's status under all the changes in flight
        let was = self.statuses.iter().find(|s| s.room == room.room_id && s.id == id).map_or(drawn, |s| s.was.clone());
        self.statuses.push(Status { room: room.room_id.clone(), id: id.to_string(), status: status.to_string(), was, refused, settled: None });
        Some(Command { method: STATUS, params: json!({"id": id, "status": status}) })
    }

    /// A click on the title: the field opens with it, all selected.
    pub fn start_edit(&mut self, room: &str, id: &str, shown: &str) {
        self.editing = Some(Editing { room: room.into(), id: id.into(), draft: shown.chars().take(TITLE_MAX).collect(), focus: true });
    }

    /// Enter or a click away (`save`), or Esc: the field closes; saved, the rename's command (None when there is
    /// nothing to save).
    pub fn stop_edit(&mut self, save: bool, room: &mut Room) -> Option<Command> {
        let e = self.editing.take()?;
        if !save || e.room != room.room_id {
            return None;
        }
        self.rename(room, &e.id, &e.draft)
    }

    /// The field closes without saving when the open thread is another one, or it can't be renamed any more.
    pub fn keep_edit(&mut self, room: Option<&str>, open: Option<&str>, renamable: bool) {
        if self.editing.as_ref().is_some_and(|e| !renamable || Some(e.room.as_str()) != room || Some(e.id.as_str()) != open) {
            self.editing = None;
        }
    }

    /// The room's answer to one of METHODS for thread `id` (`failed`: why not, None when it went). What the notice
    /// says, if anything; a refusal puts `open` (the open room, when it is that one) back as it was.
    /// `error`: the refusal's words (error_text), for the sidebar's line (`status`).
    #[allow(clippy::too_many_arguments)]
    pub fn answered(&mut self, room: &str, method: &str, id: &str, failed: Option<Failure>, error: &str, open: Option<&mut Room>, now: Instant) -> Option<&'static str> {
        let open = open.filter(|r| r.room_id == room);
        let refused = failed.is_some_and(|f| f != Failure::Lost);
        // a known refusal says its own sentence (snackbar.rs REFUSALS: "Só quem abriu a thread pode matá-la.")
        let known = refused.then(|| crate::snackbar::refusal_text(error)).flatten();
        let status = (method == STATUS).then(|| self.statuses.iter().position(|s| s.room == room && s.id == id && s.settled.is_none())).flatten();
        if refused && (matches!(method, "epic.kill" | "epic.rename") || status.is_some()) {
            self.refused = Some((room.to_string(), error.to_string(), crate::snackbar::action_of(method)));
        }
        match method {
            // nothing was drawn at once: a lost answer says it too, as the web's
            DISMISS => Some(match failed {
                None => "Notificações dispensadas",
                Some(Failure::Changed) => "A thread tem mensagens novas.",
                Some(_) => "Não deu para dispensar as notificações.",
            }),
            "epic.kill" => {
                let k = self.kills.iter().position(|k| k.room == room && k.epic.id == id);
                if !refused {
                    if let Some(k) = k {
                        self.kills[k].settled = Some(now);
                    }
                    return None;
                }
                if self.undo.as_ref().is_some_and(|(r, i, _)| r == room && i == id) {
                    self.undo = None;
                }
                if let (Some(k), Some(r)) = (k.map(|k| self.kills.remove(k)), open)
                    && !r.epics.iter().any(|e| e.id == id)
                {
                    let at = k.at.min(r.epics.len());
                    r.epics.insert(at, k.epic);
                }
                Some(known.unwrap_or("Não deu para deletar a thread."))
            }
            STATUS => {
                let k = status?;
                if !refused {
                    self.statuses[k].settled = Some(now);
                    return None;
                }
                let k = self.statuses.remove(k);
                if let Some(e) = open.and_then(|r| r.epics.iter_mut().find(|e| e.id == id))
                    && e.status == k.status
                {
                    // the room's copy with the changes still in flight over it (web session.ts `drawn`)
                    e.status = self.statuses.iter().rfind(|s| s.room == room && s.id == id).map_or(k.was, |s| s.status.clone());
                }
                k.refused
            }
            "epic.restore" => Some(if refused { known.unwrap_or("Não deu para desfazer.") } else { "Thread de volta" }),
            "epic.rename" => {
                let k = self.renames.iter().position(|r| r.room == room && r.id == id);
                if !refused {
                    if let Some(k) = k {
                        self.renames[k].settled = Some(now);
                    }
                    return None;
                }
                if let Some(k) = k.map(|k| self.renames.remove(k))
                    && let Some(e) = open.and_then(|r| r.epics.iter_mut().find(|e| e.id == id))
                    && e.title == k.title
                {
                    e.title = k.was;
                }
                Some(known.unwrap_or("Não deu para renomear a thread."))
            }
            _ => None,
        }
    }

    /// The sidebar's line under the threads (web room-sidebar/MutationStatus.svelte): a kill, rename or status of `room` the room
    /// refused says why in the person's words: a known refusal's sentence (snackbar.rs REFUSALS), else the action
    /// that failed ("Não deu para renomear a thread."); never the room's own words (the warnings standard). Another room open: it is forgotten (the web's
    /// RoomMutations belong to their room).
    pub fn status(&mut self, room: Option<&str>) -> Option<String> {
        if self.refused.as_ref().is_some_and(|(r, _, _)| Some(r.as_str()) != room) {
            self.refused = None;
        }
        let (_, error, action) = self.refused.as_ref()?;
        Some(crate::snackbar::failure_text(error, action).to_string())
    }

    /// A room's copy as it comes (live or read): the threads killed here stay gone and the titles renamed here stay
    /// new until the copy shows them (then they are forgotten), or CONFIRM after their answer.
    pub fn apply(&mut self, room: &mut Room, now: Instant) {
        let id = room.room_id.clone();
        let late = |s: Option<Instant>| s.is_some_and(|s| now.saturating_duration_since(s) >= CONFIRM);
        self.kills.retain(|k| k.room != id || (room.epics.iter().any(|e| e.id == k.epic.id) && !late(k.settled)));
        self.renames.retain(|r| r.room != id || (room.epics.iter().any(|e| e.id == r.id && e.title != r.title) && !late(r.settled)));
        // web optimistic/index.ts `done`: answered, and the copy shows it or CONFIRM passed
        self.statuses.retain(|s| {
            s.room != id || !(s.settled.is_some() && (late(s.settled) || room.epics.iter().find(|e| e.id == s.id).is_none_or(|e| shows(e, &s.status))))
        });
        room.epics.retain(|e| !self.kills.iter().any(|k| k.room == id && k.epic.id == e.id));
        for s in self.statuses.iter().filter(|s| s.room == id) {
            if let Some(e) = room.epics.iter_mut().find(|e| e.id == s.id) {
                e.status = s.status.clone();
            }
        }
        for r in self.renames.iter().filter(|r| r.room == id) {
            if let Some(e) = room.epics.iter_mut().find(|e| e.id == r.id) {
                e.title = r.title.clone();
            }
        }
    }
}

/// A refusal's words, as the web's RoomMutations `send` keeps them: the room's own error (`answer.error`), else the
/// error's message.
pub fn error_text(e: &anyhow::Error) -> String {
    match crate::person::rpc_error(e) {
        Some(r) => r.message.clone(),
        None => e.to_string(),
    }
}

/// An answer's error as the web's optimistic/index.ts `classify`: the room's refusal (or a command that never left: the
/// session over) is `refused`; a timeout, a dropped connection or a server error is `lost`, which may have landed and
/// keeps what is drawn.
pub fn failure(e: &anyhow::Error) -> Failure {
    if crate::person::rpc_error(e).is_some_and(|r| r.message == "thread changed") && !crate::person::is_expired(e) {
        return Failure::Changed;
    }
    match crate::unconfirmed::of(e) {
        crate::unconfirmed::Outcome::Lost => Failure::Lost,
        _ => Failure::Refused,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room() -> Room {
        let epic: Epic = serde_json::from_value(json!({"id": "e1", "title": "Velho"})).unwrap();
        Room { room_id: "r1".into(), epics: vec![epic], ..Default::default() }
    }

    /// A DM's thread renames as a room's (web canRenameThread: a member, an epic): its two people are its members, so
    /// the thread menu's "Renomear thread" and the title's field are there in a DM too; never its main.
    #[test]
    fn a_dm_thread_renames_as_a_rooms() {
        let mut dm = room();
        dm.room_id = "dm0123456789abcdef0123".into();
        dm.members = vec!["ana@example.test @ana".into(), "bia@example.test @bia".into()];
        assert!(can_rename_thread(&dm, "e1", "ana@example.test"));
        assert!(!can_rename_thread(&dm, "main", "ana@example.test"));
        assert!(!can_rename_thread(&dm, "e1", "caio@example.test"));
    }

    #[test]
    fn a_refused_rename_says_mutation_status_until_the_next_send() {
        let (mut acts, mut r, now) = (ThreadActs::default(), room(), Instant::now());
        acts.rename(&mut r, "e1", "Novo").unwrap();
        assert_eq!(acts.status(Some("r1")), None);
        let said = acts.answered("r1", "epic.rename", "e1", Some(Failure::Refused), "not allowed", Some(&mut r), now);
        assert_eq!(said, Some("Não deu para renomear a thread."));
        assert_eq!(r.epics[0].title, "Velho", "the old title is back");
        // never the room's words: an unknown reason says the action that failed
        assert_eq!(acts.status(Some("r1")).as_deref(), Some(crate::i18n::tr("Não deu para renomear a thread.")));
        // the next kill or rename clears it (web session.ts `send` sets idle)
        acts.kill(&mut r, "e1", Via::Menu, now).unwrap();
        assert_eq!(acts.status(Some("r1")), None);
    }

    #[test]
    fn a_known_refusal_says_its_own_sentence() {
        let (mut acts, mut r, now) = (ThreadActs::default(), room(), Instant::now());
        acts.kill(&mut r, "e1", Via::Menu, now).unwrap();
        let why = "only the person who started this thread (or whose message or agent did) can kill it";
        let said = acts.answered("r1", "epic.kill", "e1", Some(Failure::Refused), why, Some(&mut r), now);
        assert_eq!(said, Some("Só quem abriu a thread pode matá-la."));
        assert_eq!(acts.status(Some("r1")).as_deref(), Some(crate::i18n::tr("Só quem abriu a thread pode matá-la.")));
    }

    #[test]
    fn a_lost_answer_or_another_room_says_nothing() {
        let (mut acts, mut r, now) = (ThreadActs::default(), room(), Instant::now());
        acts.kill(&mut r, "e1", Via::Header, now).unwrap();
        acts.answered("r1", "epic.kill", "e1", Some(Failure::Lost), "timeout", Some(&mut r), now);
        assert_eq!(acts.status(Some("r1")), None, "lost may have landed: no error line");
        acts.answered("r1", "epic.kill", "e1", Some(Failure::Refused), "", Some(&mut r), now);
        assert_eq!(acts.status(Some("r1")).as_deref(), Some(crate::i18n::tr("Não deu para deletar a thread.")));
        assert_eq!(acts.status(Some("r2")), None, "another room open: forgotten");
        assert_eq!(acts.status(Some("r1")), None);
    }

    fn copy(status: &str) -> Room {
        let epic: Epic = serde_json::from_value(json!({"id": "e1", "title": "Velho", "status": status})).unwrap();
        Room { room_id: "r1".into(), epics: vec![epic], ..Default::default() }
    }

    #[test]
    fn a_status_is_drawn_at_once_and_a_refusal_puts_it_back_with_the_line() {
        let (mut acts, mut r, now) = (ThreadActs::default(), copy("todo"), Instant::now());
        let c = acts.set_status(&mut r, "e1", "done", Some("Não deu para marcar como feita.")).unwrap();
        assert_eq!(c.value(), json!({"t": "epic.status", "id": "e1", "status": "done"}));
        assert_eq!(r.epics[0].status, "done", "drawn at once");
        // a copy from before the answer does not undo it (web overlay: unanswered stays)
        let mut old = copy("todo");
        acts.apply(&mut old, now);
        assert_eq!(old.epics[0].status, "done");
        let said = acts.answered("r1", STATUS, "e1", Some(Failure::Refused), "not a member of this room", Some(&mut old), now);
        assert_eq!(said, Some("Não deu para marcar como feita."));
        assert_eq!(old.epics[0].status, "todo", "rolled back");
        // a known refusal says its sentence, not the room's words
        assert_eq!(acts.status(Some("r1")).as_deref(), Some(crate::i18n::tr("Você não tem acesso a esta sala.")));
        // the pill's change says nothing more than the line; the next change clears it
        acts.set_status(&mut old, "e1", "review", None).unwrap();
        assert_eq!(acts.status(Some("r1")), None);
        assert_eq!(acts.answered("r1", STATUS, "e1", Some(Failure::Refused), "", Some(&mut old), now), None);
        assert_eq!(old.epics[0].status, "todo");
    }

    #[test]
    fn a_lost_or_answered_status_stays_until_the_copy_shows_it_or_confirm() {
        let (mut acts, mut r, now) = (ThreadActs::default(), copy("todo"), Instant::now());
        acts.set_status(&mut r, "e1", "doing", None).unwrap();
        assert_eq!(acts.answered("r1", STATUS, "e1", Some(Failure::Lost), "timeout", Some(&mut r), now), None);
        assert_eq!(acts.status(Some("r1")), None, "lost may have landed: no line");
        let mut c = copy("todo");
        acts.apply(&mut c, now + Duration::from_secs(9));
        assert_eq!(c.epics[0].status, "doing", "still drawn within CONFIRM");
        let mut c = copy("todo");
        acts.apply(&mut c, now + CONFIRM);
        assert_eq!(c.epics[0].status, "todo", "the room's copy after CONFIRM");
        // ok, then the copy shows it: forgotten, a later copy wins
        acts.set_status(&mut c, "e1", "review", None).unwrap();
        acts.answered("r1", STATUS, "e1", None, "", Some(&mut c), now);
        acts.apply(&mut copy("review"), now);
        let mut later = copy("done");
        acts.apply(&mut later, now);
        assert_eq!(later.epics[0].status, "done");
    }

    #[test]
    fn a_refused_status_under_another_in_flight_keeps_the_newer() {
        let (mut acts, mut r, now) = (ThreadActs::default(), copy("todo"), Instant::now());
        acts.set_status(&mut r, "e1", "doing", None).unwrap();
        acts.set_status(&mut r, "e1", "done", None).unwrap();
        acts.answered("r1", STATUS, "e1", Some(Failure::Refused), "", Some(&mut r), now);
        assert_eq!(r.epics[0].status, "done", "the newer change still drawn");
        acts.answered("r1", STATUS, "e1", Some(Failure::Refused), "", Some(&mut r), now);
        assert_eq!(r.epics[0].status, "todo", "both refused: the copy's own");
    }

    #[test]
    fn a_status_answer_with_nothing_drawn_says_nothing() {
        let (mut acts, mut r) = (ThreadActs::default(), copy("todo"));
        assert_eq!(acts.answered("r1", STATUS, "e1", Some(Failure::Refused), "x", Some(&mut r), Instant::now()), None);
        assert_eq!(acts.status(Some("r1")), None);
    }
}
