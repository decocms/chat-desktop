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
pub const METHODS: [&str; 4] = ["epic.kill", "epic.restore", "epic.rename", DISMISS];
/// "Dispensar notificações" (web threadActions.ts dismissThreadNotification).
const DISMISS: &str = "thread.dismiss";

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

/// Where "Deletar thread" was chosen: the `via` of `epic.kill` (shared/commands.ts; the card's "card" has no menu
/// here).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    /// The thread's row in the sidebar.
    Menu,
    /// The open thread's title in the top bar (its right click opens the same menu).
    Header,
}

impl Via {
    pub fn as_str(self) -> &'static str {
        match self {
            Via::Menu => "menu",
            Via::Header => "header",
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

/// The newest message of `thread` this app has (0: none): what "Dispensar notificações" says you saw.
pub fn last_seen(room: &Room, thread: &str) -> i64 {
    room.messages.iter().filter(|m| m.epic_id.as_deref() == Some(thread)).map(|m| m.id).max().unwrap_or(0)
}

/// "Dispensar notificações": nothing is drawn at once (the room's `threadFollow` takes the thread out of "Pra você").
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
    /// The notice's Desfazer: the killed thread (room, id) and when.
    undo: Option<(String, String, Instant)>,
    pub editing: Option<Editing>,
    /// The thread menu open now: its room and thread, the last pass it was drawn and the newest message when it opened.
    menu: Option<(String, String, u64, i64)>,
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
        let was = std::mem::replace(&mut epic.title, drawn_title(&title));
        self.renames.retain(|r| !(r.room == room.room_id && r.id == id));
        self.renames.push(Rename { room: room.room_id.clone(), id: id.to_string(), title: drawn_title(&title), was, settled: None });
        Some(Command { method: "epic.rename", params: json!({"id": id, "title": title}) })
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
    pub fn answered(&mut self, room: &str, method: &str, id: &str, failed: Option<Failure>, open: Option<&mut Room>, now: Instant) -> Option<&'static str> {
        let open = open.filter(|r| r.room_id == room);
        let refused = failed.is_some_and(|f| f != Failure::Lost);
        match method {
            // nothing was drawn at once: a lost answer says it too, as the web's
            DISMISS => Some(match failed {
                None => "Notificações dispensadas",
                Some(Failure::Changed) => "A thread tem mensagens novas. Abra a thread e tente de novo.",
                Some(_) => "Não deu pra dispensar as notificações. Tente de novo.",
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
                Some("Não deu pra deletar a thread. Tente de novo.")
            }
            "epic.restore" => Some(if refused { "Não deu pra desfazer. Tente de novo." } else { "Thread de volta" }),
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
                Some("Não deu pra renomear a thread. Tente de novo.")
            }
            _ => None,
        }
    }

    /// A room's copy as it comes (live or read): the threads killed here stay gone and the titles renamed here stay
    /// new until the copy shows them (then they are forgotten), or CONFIRM after their answer.
    pub fn apply(&mut self, room: &mut Room, now: Instant) {
        let id = room.room_id.clone();
        let late = |s: Option<Instant>| s.is_some_and(|s| now.saturating_duration_since(s) >= CONFIRM);
        self.kills.retain(|k| k.room != id || (room.epics.iter().any(|e| e.id == k.epic.id) && !late(k.settled)));
        self.renames.retain(|r| r.room != id || (room.epics.iter().any(|e| e.id == r.id && e.title != r.title) && !late(r.settled)));
        room.epics.retain(|e| !self.kills.iter().any(|k| k.room == id && k.epic.id == e.id));
        for r in self.renames.iter().filter(|r| r.room == id) {
            if let Some(e) = room.epics.iter_mut().find(|e| e.id == r.id) {
                e.title = r.title.clone();
            }
        }
    }
}

/// An answer's error as the web's optimistic/index.ts `classify`: the room's refusal (or a command that never left: the
/// session over) is `refused`; a timeout, a dropped connection or a server error is `lost`, which may have landed and
/// keeps what is drawn.
pub fn failure(e: &anyhow::Error) -> Failure {
    const LOST: [&str; 6] = ["timeout", "disconnected", "server error", "unconfirmed", "network", "failed"];
    if crate::person::is_expired(e) {
        return Failure::Refused;
    }
    match crate::person::rpc_error(e).map(|r| r.message.as_str()) {
        Some("thread changed") => Failure::Changed,
        Some(m) if !LOST.contains(&m) => Failure::Refused,
        _ => Failure::Lost,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::person::RpcError;

    fn epic(id: &str, title: &str, owner: Option<&str>, can_kill: Option<&[&str]>) -> Epic {
        serde_json::from_value(json!({
            "id": id, "title": title, "owner": owner,
            "can_kill": can_kill.map(|l| l.iter().map(|s| s.to_string()).collect::<Vec<_>>()),
        }))
        .unwrap()
    }

    fn room() -> Room {
        Room {
            room_id: "r1".into(),
            epics: vec![
                epic("e1", "Corrigir login no Android", Some("Ana Teste <ana@example.test>"), None),
                epic("e2", "Ajustar onboarding do app", Some("bia@example.test"), None),
                epic("e3", "Relatório de uso semanal", Some("Ana Teste <ana@example.test>"), None),
            ],
            members: vec!["ana@example.test @ana".into(), "bia@example.test @bia".into()],
            ..Default::default()
        }
    }

    fn ids(r: &Room) -> Vec<&str> {
        r.epics.iter().map(|e| e.id.as_str()).collect()
    }

    // shared/threadKill.ts canKillThread, case by case
    #[test]
    fn who_may_delete_is_the_webs_can_kill_thread() {
        let me = "ana@example.test";
        // with can_kill: your email in it, or not; your email in another case
        assert!(can_kill_thread(&epic("e", "t", Some("bia@example.test"), Some(&["bia@example.test", "ana@example.test"])), me));
        assert!(!can_kill_thread(&epic("e", "t", Some("ana@example.test"), Some(&["bia@example.test"])), me), "can_kill wins over the owner");
        assert!(!can_kill_thread(&epic("e", "t", Some("ana@example.test"), Some(&[])), me), "an empty can_kill: nobody");
        assert!(can_kill_thread(&epic("e", "t", None, Some(&["ana@example.test"])), "Ana@Example.TEST"), "your email in lower case");
        // without can_kill: only the owner (lower case), as "Name <email>" or bare
        assert!(can_kill_thread(&epic("e", "t", Some("Ana Teste <ana@example.test>"), None), me));
        assert!(can_kill_thread(&epic("e", "t", Some("ANA@example.test"), None), me), "the owner in lower case");
        assert!(!can_kill_thread(&epic("e", "t", Some("bia@example.test"), None), me), "another owner");
        assert!(!can_kill_thread(&epic("e", "t", None, None), me), "no owner");
        assert!(!can_kill_thread(&epic("e", "t", Some("@vibe"), None), me), "an owner that is no email");
        // no email of yours: nobody
        assert!(!can_kill_thread(&epic("e", "t", Some("ana@example.test"), None), ""));
        assert!(!can_kill_thread(&epic("e", "t", None, Some(&["ana@example.test"])), ""));
    }

    // web threadActions.ts canRenameThread
    #[test]
    fn who_may_rename_is_the_webs_can_rename_thread() {
        let mut r = room();
        r.epics.push(epic("main", "x", None, None));
        r.epics.push(epic("call", "x", None, None));
        assert!(can_rename_thread(&r, "e2", "ana@example.test"), "any member, not only the owner");
        assert!(!can_rename_thread(&r, "main", "ana@example.test"), "the main thread");
        assert!(!can_rename_thread(&r, "call", "ana@example.test"), "the call's chat");
        assert!(!can_rename_thread(&r, "e1", "caio@example.test"), "not a member");
        assert!(!can_rename_thread(&r, "e9", "ana@example.test"), "no such thread");
        assert!(!can_rename_thread(&r, "e1", ""), "no email");
    }

    // web threadActions.ts renamedTitle
    #[test]
    fn what_to_save_is_the_webs_renamed_title() {
        assert_eq!(renamed_title("", "Título"), None, "empty");
        assert_eq!(renamed_title("   ", "Título"), None, "only spaces");
        assert_eq!(renamed_title("Título", "Título"), None, "the title shown");
        assert_eq!(renamed_title("  Título  ", "Título "), None, "the same with spaces at the ends");
        assert_eq!(renamed_title("  Título novo  ", "Título").as_deref(), Some("Título novo"), "a new title goes trimmed");
        let long = "a".repeat(250);
        assert_eq!(drawn_title(&format!("  {long}")).chars().count(), TITLE_MAX, "drawn at most 200 characters, as the server keeps");
    }

    #[test]
    fn deleting_hides_the_row_sends_epic_kill_with_its_via_and_undo_restores_within_5_s() {
        let (mut acts, mut r, t0) = (ThreadActs::default(), room(), Instant::now());
        let c = acts.kill(&mut r, "e1", Via::Menu, t0).unwrap();
        assert_eq!(c.value(), json!({"t": "epic.kill", "id": "e1", "via": "menu"}));
        assert_eq!(ids(&r), ["e2", "e3"], "the row leaves at once");
        // the room's copy, before the server took it, still has it: still gone
        let mut copy = room();
        acts.apply(&mut copy, t0 + Duration::from_millis(100));
        assert_eq!(ids(&copy), ["e2", "e3"]);
        // Desfazer within 5 s: epic.restore to its room, then no more Desfazer
        assert!(acts.can_undo(t0 + Duration::from_millis(4900)));
        let (room_id, undo) = acts.undo(t0 + Duration::from_millis(4900)).unwrap();
        assert_eq!((room_id.as_str(), undo.value()), ("r1", json!({"t": "epic.restore", "id": "e1"})));
        assert!(!acts.can_undo(t0 + Duration::from_millis(4950)));
        assert_eq!(acts.undo(t0 + Duration::from_millis(4950)), None, "one restore");
        assert_eq!(acts.answered("r1", "epic.restore", "e1", None, Some(&mut r), t0), Some("Thread de volta"));
        // the row comes back with the room's copy, not before
        assert_eq!(ids(&r), ["e2", "e3"]);
        let mut copy = room();
        acts.apply(&mut copy, t0 + Duration::from_secs(6));
        assert_eq!(ids(&copy), ["e1", "e2", "e3"]);
        // from the open thread's title: via header
        let c = acts.kill(&mut r, "e3", Via::Header, t0).unwrap();
        assert_eq!(c.value(), json!({"t": "epic.kill", "id": "e3", "via": "header"}));
        assert_eq!(acts.kill(&mut r, "e9", Via::Menu, t0), None, "no such thread: nothing sent");
    }

    #[test]
    fn after_5_s_desfazer_is_gone_and_the_thread_stays_deleted() {
        let (mut acts, mut r, t0) = (ThreadActs::default(), room(), Instant::now());
        acts.kill(&mut r, "e2", Via::Menu, t0).unwrap();
        assert!(acts.can_undo(t0 + Duration::from_secs(1)));
        assert!(!acts.can_undo(t0 + UNDO), "no button after 5 s");
        assert_eq!(acts.undo(t0 + UNDO), None, "nothing sent after 5 s");
        assert_eq!(acts.answered("r1", "epic.kill", "e2", None, Some(&mut r), t0), None, "taken: nothing more to say");
        // the room's copy drops it: forgotten; a copy without it stays without it
        let mut copy = room();
        copy.epics.retain(|e| e.id != "e2");
        acts.apply(&mut copy, t0 + Duration::from_secs(6));
        assert!(acts.kills.is_empty());
    }

    #[test]
    fn a_refused_delete_puts_the_row_back_in_its_place_and_says_so() {
        let (mut acts, mut r, t0) = (ThreadActs::default(), room(), Instant::now());
        acts.kill(&mut r, "e2", Via::Menu, t0).unwrap();
        assert_eq!(ids(&r), ["e1", "e3"]);
        let said = acts.answered("r1", "epic.kill", "e2", Some(Failure::Refused), Some(&mut r), t0 + Duration::from_millis(200));
        assert_eq!(said, Some("Não deu pra deletar a thread. Tente de novo."));
        assert_eq!(ids(&r), ["e1", "e2", "e3"], "back where it was");
        assert!(!acts.can_undo(t0 + Duration::from_millis(300)), "no Desfazer for a thread that was never deleted");
        let mut copy = room();
        acts.apply(&mut copy, t0 + Duration::from_secs(1));
        assert_eq!(ids(&copy), ["e1", "e2", "e3"], "the room's copy shows it again");
    }

    #[test]
    fn renaming_sends_the_trimmed_title_draws_it_at_once_and_esc_sends_nothing() {
        let (mut acts, mut r, t0) = (ThreadActs::default(), room(), Instant::now());
        // Esc: the field closes, nothing sent, the title as it was
        acts.start_edit("r1", "e1", "Corrigir login no Android");
        acts.editing.as_mut().unwrap().draft = "Outra coisa".into();
        assert_eq!(acts.stop_edit(false, &mut r), None);
        assert_eq!((acts.editing.clone(), r.epics[0].title.as_str()), (None, "Corrigir login no Android"));
        // Enter / a click away with nothing new: nothing sent
        acts.start_edit("r1", "e1", "Corrigir login no Android");
        acts.editing.as_mut().unwrap().draft = " Corrigir login no Android ".into();
        assert_eq!(acts.stop_edit(true, &mut r), None);
        // a new title: trimmed, sent, drawn at once
        acts.start_edit("r1", "e1", "Corrigir login no Android");
        acts.editing.as_mut().unwrap().draft = "  Login cai ao trocar de rede  ".into();
        let c = acts.stop_edit(true, &mut r).unwrap();
        assert_eq!(c.value(), json!({"t": "epic.rename", "id": "e1", "title": "Login cai ao trocar de rede"}));
        assert_eq!(r.epics[0].title, "Login cai ao trocar de rede");
        // the room's copy with the old title (before it took it) still draws the new one; then the copy shows it
        let mut copy = room();
        acts.apply(&mut copy, t0);
        assert_eq!(copy.epics[0].title, "Login cai ao trocar de rede");
        acts.answered("r1", "epic.rename", "e1", None, Some(&mut r), t0);
        let mut copy = room();
        copy.epics[0].title = "Login cai ao trocar de rede".into();
        acts.apply(&mut copy, t0);
        assert!(acts.renames.is_empty(), "shown by the room: forgotten");
    }

    #[test]
    fn a_refused_rename_puts_the_old_title_back_and_says_so() {
        let (mut acts, mut r, t0) = (ThreadActs::default(), room(), Instant::now());
        acts.rename(&mut r, "e2", "Novo nome").unwrap();
        assert_eq!(r.epics[1].title, "Novo nome");
        let said = acts.answered("r1", "epic.rename", "e2", Some(Failure::Refused), Some(&mut r), t0);
        assert_eq!(said, Some("Não deu pra renomear a thread. Tente de novo."));
        assert_eq!(r.epics[1].title, "Ajustar onboarding do app");
        let mut copy = room();
        acts.apply(&mut copy, t0);
        assert_eq!(copy.epics[1].title, "Ajustar onboarding do app");
    }

    #[test]
    fn the_field_closes_without_saving_when_the_thread_changes_or_cant_be_renamed() {
        let mut acts = ThreadActs::default();
        acts.start_edit("r1", "e1", "t");
        acts.keep_edit(Some("r1"), Some("e1"), true);
        assert!(acts.editing.is_some());
        acts.keep_edit(Some("r1"), Some("e2"), true);
        assert!(acts.editing.is_none(), "another thread");
        acts.start_edit("r1", "e1", "t");
        acts.keep_edit(Some("r1"), Some("e1"), false);
        assert!(acts.editing.is_none(), "no longer renamable");
        acts.start_edit("r1", "e1", &"x".repeat(300));
        assert_eq!(acts.editing.as_ref().unwrap().draft.chars().count(), TITLE_MAX, "the field holds at most 200");
    }

    #[test]
    fn a_refusal_is_the_rooms_answer_and_a_lost_answer_is_not() {
        let rpc = |m: &str| anyhow::Error::from(RpcError { code: -32000, message: m.into() }).context("epic.kill");
        assert_eq!(failure(&rpc("unknown epic")), Failure::Refused);
        assert_eq!(failure(&rpc("only who made this thread can kill it")), Failure::Refused);
        assert_eq!(failure(&rpc("timeout")), Failure::Lost, "may have landed");
        assert_eq!(failure(&rpc("thread changed")), Failure::Changed);
        assert_eq!(failure(&anyhow::anyhow!("error sending request")), Failure::Lost, "the network: may have landed");
    }

    #[test]
    fn dismissing_is_the_webs() {
        let me = "ana@example.test";
        let mut r = room();
        r.epics[2].status = "done".into();
        assert!(can_dismiss(&r, "e1", me));
        assert!(!can_dismiss(&r, "e3", me), "a done thread: no item");
        assert!(!can_dismiss(&r, "nope", me));
        assert!(!can_dismiss(&r, "e1", "caio@example.test"), "not a member");
        assert!(!can_dismiss(&r, "e1", ""));
        r.live = Some(crate::live::Extra { dismissed: ["e1".to_string()].into(), ..Default::default() });
        assert!(!can_dismiss(&r, "e1", me) && can_dismiss(&r, "e2", me), "dismissed already: no item");
        // the newest message of that thread when the menu opened
        r.messages = serde_json::from_value(json!([
            {"id": 3, "at": "2026-12-01T10:00:00Z", "epic_id": "e2", "from": "bia@example.test", "text": "a"},
            {"id": 7, "at": "2026-12-01T10:01:00Z", "epic_id": "e2", "from": "bia@example.test", "text": "b"},
            {"id": 9, "at": "2026-12-01T10:02:00Z", "from": "bia@example.test", "text": "main"}
        ]))
        .unwrap();
        assert_eq!((last_seen(&r, "e2"), last_seen(&r, "e1")), (7, 0));
        let mut a = ThreadActs::default();
        assert_eq!(a.seen_at_open("r1", "e2", 10, 7), 7);
        assert_eq!(a.seen_at_open("r1", "e2", 11, 8), 7, "a message that came with the menu open is not one you saw");
        assert_eq!(a.seen_at_open("r1", "e2", 40, 8), 8, "opened again");
        assert_eq!(a.seen_at_open("r1", "e1", 41, 2), 2, "another thread's menu");
        let c = dismiss("e2", 7).value();
        assert_eq!((c["t"].as_str(), c["id"].as_str(), c["seen_id"].as_i64()), (Some("thread.dismiss"), Some("e2"), Some(7)));
        let client = c["client_id"].as_str().unwrap();
        assert!((8..=64).contains(&client.len()) && client.chars().all(|c| c.is_ascii_alphanumeric()), "ClientIdSchema: {client}");
    }

    #[test]
    fn dismissing_says_how_it_went() {
        let mut a = ThreadActs::default();
        let mut say = |f| a.answered("r1", "thread.dismiss", "e1", f, None, Instant::now());
        assert_eq!(say(None), Some("Notificações dispensadas"));
        assert_eq!(say(Some(Failure::Changed)), Some("A thread tem mensagens novas. Abra a thread e tente de novo."));
        for f in [Failure::Refused, Failure::Lost] {
            assert_eq!(say(Some(f)), Some("Não deu pra dispensar as notificações. Tente de novo."));
        }
    }
}
