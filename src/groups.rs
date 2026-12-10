//! Private group conversations (decocms/chat#1094, #1098, #1104): an ordinary room the server marks with `group: 1` on
//! its /api/me row (its `dm` is 0), listed with the DMs in "Conversas" (DmNav) and never with the rooms (rail, home,
//! favorites). Opened, it has a DM's layout (the DM list as its sidebar, its faces and title in the bar, no Doc, no
//! Pessoas) without what only a DM has (presence dot, call ring, "Ligar para"). "Nova mensagem" picks its people:
//! the `+` on a person's row adds a chip; two or more open it with `POST /api/groups {emails}`.
//! Pure: the rows, their order with the DMs and the chips' state; main.rs and panels.rs draw them.

use crate::api::{RoomRef, is_flag};
use serde_json::{Value, json};

/// One group conversation in your DM list (web home/model.ts GroupEntry): its room and the other people in it
/// (email, name), for its title and its two faces.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub room: RoomRef,
    pub others: Vec<(String, String)>,
}

impl Group {
    /// The other people's names, "Ana Lima, Bia Souza" (web `names`: the face's label, a title while the room has none).
    pub fn names(&self) -> String {
        self.others.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>().join(", ")
    }

    /// The row's title: the room's (the members' first names until someone renames it), else their names.
    pub fn title(&self) -> String {
        if self.room.title.is_empty() { self.names() } else { self.room.title.clone() }
    }

    /// The two faces that stand for it (GroupAvatar: the first two other people).
    pub fn faces(&self) -> Vec<&str> {
        self.others.iter().take(2).map(|(e, _)| e.as_str()).collect()
    }
}

/// A /api/me book is a group conversation: `group` 1 and not a DM (web groupEntries `room.group === 1 && !room.dm`).
pub fn is_group_row(b: &Value) -> bool {
    is_flag(&b["group"]) && !is_flag(&b["dm"])
}

/// A book's members' emails: a comma list in /api/me ("ana@x,bia@x"), or an array.
fn members(b: &Value) -> Vec<String> {
    match &b["members"] {
        Value::String(s) => s.split(',').map(str::trim).filter(|m| !m.is_empty()).map(String::from).collect(),
        Value::Array(a) => a.iter().filter_map(Value::as_str).map(|m| m.split_whitespace().next().unwrap_or(m).to_string()).filter(|m| !m.is_empty()).collect(),
        _ => vec![],
    }
}

/// Your group conversations from /api/me (web groupEntries), newest first, each as a list row (`row`: live.rs's
/// room_ref, unread and waits included) with the other people named as your home knows them (`name`).
pub fn of_me(me: &Value, row: impl Fn(&Value) -> RoomRef, name: impl Fn(&str) -> String) -> Vec<Group> {
    let mine = me["email"].as_str().unwrap_or("");
    let mut out: Vec<Group> = me["books"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| is_group_row(b))
        .map(|b| {
            let mut room = row(b);
            room.group = true;
            let others = members(b).into_iter().filter(|e| !e.eq_ignore_ascii_case(mine)).map(|e| (name(&e), e)).map(|(n, e)| (e, n)).collect();
            Group { room, others }
        })
        .collect();
    out.sort_by_key(|g| std::cmp::Reverse(g.room.last_activity.parse::<i64>().unwrap_or(0)));
    out
}

/// One row of "Conversas": a DM you talked in (with the other person's email) or a group conversation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Convo<'a> {
    Dm(&'a RoomRef, &'a str),
    Group(&'a Group),
}

impl<'a> Convo<'a> {
    pub fn room(&self) -> &'a RoomRef {
        match self {
            Convo::Dm(r, _) => r,
            Convo::Group(g) => &g.room,
        }
    }
}

/// "Conversas" (web DmNav `conversations`): the DMs you talked in and your groups mixed, newest message first; on
/// a tie the DMs keep their place before the groups (the web's stable sort of DMs, then groups).
pub fn conversations<'a>(talked: &'a [(RoomRef, String)], groups: &'a [Group]) -> Vec<Convo<'a>> {
    let mut all: Vec<Convo<'a>> = talked.iter().map(|(r, e)| Convo::Dm(r, e.as_str())).chain(groups.iter().map(Convo::Group)).collect();
    all.sort_by_key(|c| std::cmp::Reverse(c.room().last_activity.parse::<i64>().unwrap_or(0)));
    all
}

/// The server's bounds on the other people in a group (`POST /api/groups`: 2 to 20, you not counted).
pub const MIN: usize = 2;
pub const MAX: usize = 20;

/// The people picked for a group in "Nova mensagem" (web NewMessage `picked`): one chip each, in the order added.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pick {
    /// (email, name)
    pub people: Vec<(String, String)>,
}

/// What Enter in the field does (web NewMessage's onkeydown).
#[derive(Clone, Debug, PartialEq)]
pub enum Enter {
    /// Open the DM with the first match at once.
    Dm(String),
    /// An email outside your contacts: write it a request (only with no chips).
    Request(String),
    /// Two or more picked and the field empty: open the group.
    Group,
    Nothing,
}

impl Pick {
    pub fn is_empty(&self) -> bool {
        self.people.is_empty()
    }

    pub fn has(&self, email: &str) -> bool {
        self.people.iter().any(|(e, _)| e == email)
    }

    /// The `+` on a person's row: a chip for them (once; not past the server's 20).
    pub fn add(&mut self, email: &str, name: &str) -> bool {
        if self.has(email) || !self.room_for_more() {
            return false;
        }
        self.people.push((email.to_string(), name.to_string()));
        true
    }

    /// A chip's x.
    pub fn remove(&mut self, email: &str) {
        self.people.retain(|(e, _)| e != email);
    }

    /// Backspace in the field: with nothing typed, the last chip goes (true when one went).
    pub fn backspace(&mut self, query: &str) -> bool {
        query.is_empty() && self.people.pop().is_some()
    }

    /// One more can be added (the row's `+` shows).
    pub fn room_for_more(&self) -> bool {
        self.people.len() < MAX
    }

    /// "Criar grupo" works: two people or more.
    pub fn ready(&self) -> bool {
        self.people.len() >= MIN
    }

    /// The button under the field, as a pt-BR key and the count: none without chips, "Criar grupo" (disabled) with
    /// one, "Criar grupo com {n} pessoas" with more.
    pub fn button(&self) -> Option<(&'static str, usize)> {
        match self.people.len() {
            0 => None,
            1 => Some(("Criar grupo", 1)),
            n => Some(("Criar grupo com {n} pessoas", n)),
        }
    }

    /// The hint over the button with one chip: the server needs two.
    pub fn note(&self) -> Option<&'static str> {
        (self.people.len() == 1).then_some("Adicione mais uma pessoa para criar o grupo privado.")
    }

    /// The field's placeholder.
    pub fn placeholder(&self) -> &'static str {
        if self.is_empty() { "Pessoas das suas salas, ou um email" } else { "Adicionar mais pessoas" }
    }

    /// The contacts the list shows: the ones not picked yet.
    pub fn unpicked<'a>(&self, contacts: impl IntoIterator<Item = &'a (String, String)>) -> Vec<&'a (String, String)> {
        contacts.into_iter().filter(|(e, _)| !self.has(e)).collect()
    }

    /// Enter: the first match's DM; an email outside your contacts goes as a request (never while picking people for
    /// a group); with the field empty and two or more chips, the group.
    pub fn enter(&self, query: &str, first: Option<&str>, stranger: bool) -> Enter {
        let typed = query.trim();
        if let Some(e) = first.filter(|_| !typed.is_empty() || self.is_empty()) {
            return Enter::Dm(e.to_string());
        }
        if stranger && self.is_empty() {
            return Enter::Request(typed.to_lowercase());
        }
        if typed.is_empty() && self.ready() { Enter::Group } else { Enter::Nothing }
    }

    /// `POST /api/groups`'s body.
    pub fn body(&self) -> Value {
        json!({ "emails": self.people.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>() })
    }

    /// The new group as a row until /api/me lists it: its id from the answer, the chips as its people.
    pub fn provisional(&self, id: &str, now_ms: i64) -> Group {
        let first = |n: &str| n.split_whitespace().next().unwrap_or(n).to_string();
        let names: Vec<String> = self.people.iter().map(|(_, n)| first(n)).collect();
        let title = match names.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} e {last}", rest.join(", ")),
            Some((last, _)) => last.clone(),
            None => String::new(),
        };
        Group { room: RoomRef { room_id: id.to_string(), title, last_activity: now_ms.to_string(), group: true, ..Default::default() }, others: self.people.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(b: &Value) -> RoomRef {
        RoomRef { room_id: b["id"].as_str().unwrap_or("").into(), title: b["title"].as_str().unwrap_or("").into(), last_activity: b["updated_at"].as_i64().unwrap_or(0).to_string(), ..Default::default() }
    }

    fn named(e: &str) -> String {
        match e {
            "bia@x.test" => "Bia Souza".into(),
            "cau@x.test" => "Cau Lima".into(),
            _ => e.into(),
        }
    }

    #[test]
    fn which_rows_are_groups() {
        assert!(is_group_row(&json!({"id": "g", "group": 1, "dm": 0})));
        assert!(is_group_row(&json!({"id": "g", "group": true})));
        // a DM is never a group, whatever its flag; a room and an older server's row (no field) aren't either
        assert!(!is_group_row(&json!({"id": "d", "group": 1, "dm": 1})));
        assert!(!is_group_row(&json!({"id": "r", "dm": 0})));
        assert!(!is_group_row(&json!({"id": "r", "group": 0})));
        assert!(!is_group_row(&json!({"id": "r", "group": null})));
    }

    #[test]
    fn groups_from_me_newest_first_with_their_people() {
        let me = json!({"email": "ana@x.test", "books": [
            {"id": "room1", "title": "Produto", "updated_at": 90, "members": "ana@x.test,bia@x.test"},
            {"id": "g1", "title": "Bia e Cau", "group": 1, "dm": 0, "updated_at": 10, "members": "ana@x.test,bia@x.test,cau@x.test"},
            {"id": "g2", "title": "", "group": 1, "updated_at": 50, "members": ["cau@x.test", "ANA@x.test", "dan@x.test"]},
            {"id": "dmaaaaaaaaaaaaaaaaaaaa", "dm": 1, "group": 1, "members": "ana@x.test,bia@x.test"},
        ]});
        let g = of_me(&me, row, named);
        assert_eq!(g.iter().map(|g| g.room.room_id.as_str()).collect::<Vec<_>>(), ["g2", "g1"]);
        assert!(g.iter().all(|g| g.room.group));
        // you are never one of the others (any case); an untitled group is named after its people
        assert_eq!(g[0].others, [("cau@x.test".to_string(), "Cau Lima".to_string()), ("dan@x.test".to_string(), "dan@x.test".to_string())]);
        assert_eq!(g[0].title(), "Cau Lima, dan@x.test");
        assert_eq!(g[1].title(), "Bia e Cau");
        assert_eq!(g[1].faces(), ["bia@x.test", "cau@x.test"]);
    }

    #[test]
    fn conversations_mix_dms_and_groups_by_newest() {
        let r = |id: &str, at: i64| RoomRef { room_id: id.into(), last_activity: at.to_string(), ..Default::default() };
        let talked = vec![(r("d1", 30), "bia@x.test".to_string()), (r("d2", 10), "cau@x.test".to_string()), (r("d3", 20), "dan@x.test".to_string())];
        let groups = vec![Group { room: r("g1", 40), others: vec![] }, Group { room: r("g2", 20), others: vec![] }];
        let order: Vec<&str> = conversations(&talked, &groups).iter().map(|c| c.room().room_id.as_str()).collect();
        // newest first; on a tie (d3, g2 at 20) the DM first
        assert_eq!(order, ["g1", "d1", "d3", "g2", "d2"]);
        assert!(matches!(conversations(&talked, &groups)[0], Convo::Group(_)));
        assert!(matches!(conversations(&talked, &groups)[1], Convo::Dm(_, "bia@x.test")));
        assert!(conversations(&[], &[]).is_empty());
    }

    #[test]
    fn chips_add_remove_and_backspace() {
        let mut p = Pick::default();
        assert_eq!((p.button(), p.note(), p.ready()), (None, None, false));
        assert_eq!(p.placeholder(), "Pessoas das suas salas, ou um email");
        assert!(p.add("bia@x.test", "Bia"));
        assert!(!p.add("bia@x.test", "Bia"), "a person is one chip");
        // one chip: the disabled button and the hint
        assert_eq!((p.button(), p.ready()), (Some(("Criar grupo", 1)), false));
        assert_eq!(p.note(), Some("Adicione mais uma pessoa para criar o grupo privado."));
        assert_eq!(p.placeholder(), "Adicionar mais pessoas");
        assert!(p.add("cau@x.test", "Cau"));
        assert_eq!((p.button(), p.note(), p.ready()), (Some(("Criar grupo com {n} pessoas", 2)), None, true));
        assert_eq!(p.body(), json!({"emails": ["bia@x.test", "cau@x.test"]}));
        // Backspace removes the last chip only with nothing typed
        assert!(!p.backspace("ca"));
        assert!(p.backspace(""));
        assert_eq!(p.people, [("bia@x.test".to_string(), "Bia".to_string())]);
        p.remove("bia@x.test");
        assert!(p.is_empty());
        assert!(!p.backspace(""));
        // the picked ones leave the list
        let contacts = [("bia@x.test".to_string(), "Bia".to_string()), ("cau@x.test".to_string(), "Cau".to_string())];
        p.add("cau@x.test", "Cau");
        assert_eq!(p.unpicked(&contacts), [&contacts[0]]);
    }

    #[test]
    fn chips_stop_at_twenty() {
        let mut p = Pick::default();
        for i in 0..MAX {
            assert!(p.add(&format!("p{i}@x.test"), "P"));
        }
        assert!(!p.room_for_more());
        assert!(!p.add("one@more.test", "P"));
        assert_eq!(p.button(), Some(("Criar grupo com {n} pessoas", 20)));
    }

    #[test]
    fn enter_opens_the_dm_a_request_or_the_group() {
        let mut p = Pick::default();
        // no chips: Enter on the first match opens the DM at once, an unknown email goes as a request
        assert_eq!(p.enter("bi", Some("bia@x.test"), false), Enter::Dm("bia@x.test".into()));
        assert_eq!(p.enter("Eve@Out.test", None, true), Enter::Request("eve@out.test".into()));
        assert_eq!(p.enter("", None, false), Enter::Nothing);
        p.add("bia@x.test", "Bia");
        // picking: no request; an empty field with one chip does nothing
        assert_eq!(p.enter("eve@out.test", None, true), Enter::Nothing);
        assert_eq!(p.enter("", Some("cau@x.test"), false), Enter::Nothing);
        p.add("cau@x.test", "Cau");
        assert_eq!(p.enter("", Some("dan@x.test"), false), Enter::Group);
        // something typed still opens that person's DM, as the web
        assert_eq!(p.enter("da", Some("dan@x.test"), false), Enter::Dm("dan@x.test".into()));
    }

    #[test]
    fn a_new_group_is_listed_until_me_has_it() {
        let mut p = Pick::default();
        p.add("bia@x.test", "Bia Souza");
        p.add("cau@x.test", "Cau Lima");
        p.add("dan@x.test", "dan@x.test");
        let g = p.provisional("abc123abc123", 7);
        assert_eq!((g.room.room_id.as_str(), g.room.group, g.room.last_activity.as_str()), ("abc123abc123", true, "7"));
        assert_eq!(g.title(), "Bia, Cau e dan@x.test");
        assert_eq!(g.faces(), ["bia@x.test", "cau@x.test"]);
    }
}
