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
pub(crate) fn members(b: &Value) -> Vec<String> {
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

/// The sidebar search's words find a DM or group by name (`query` already `inbox::fold`ed: case and accents
/// ignored): a DM by the other person's name or handle (the email before @), a group by its title or any of its
/// people's names or handles. No words: every row.
pub fn matches(c: &Convo, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let hit = |s: &str| crate::inbox::fold(s).contains(query);
    let handle = |e: &str| hit(e.split('@').next().unwrap_or(e));
    match c {
        Convo::Dm(r, email) => hit(&r.title) || handle(email),
        Convo::Group(g) => hit(&g.title()) || g.others.iter().any(|(e, n)| hit(n) || handle(e)),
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

    fn dm(title: &str) -> RoomRef {
        RoomRef { room_id: title.to_lowercase(), title: title.into(), ..Default::default() }
    }

    #[test]
    fn search_finds_conversations_by_name() {
        let q = |s: &str| crate::inbox::fold(s.trim());
        let (pamela, viktor) = (dm("Pamela Lupatelli"), dm("Viktor"));
        let (pam, vik) = (Convo::Dm(&pamela, "pamela@deco.cx"), Convo::Dm(&viktor, "viktor@deco.cx"));
        let ops = Group {
            room: RoomRef { room_id: "g1".into(), title: "Ops Group (Bahia, Ni e Pâmela)".into(), group: true, ..Default::default() },
            others: vec![("bahia@deco.cx".into(), "Bahia".into()), ("joao@deco.cx".into(), "João Silva".into())],
        };
        let untitled = Group { room: RoomRef { room_id: "g2".into(), ..Default::default() }, others: vec![("ana@deco.cx".into(), "Ana Lima".into())] };
        let (ops, untitled) = (Convo::Group(&ops), Convo::Group(&untitled));
        // case-insensitive, by name
        assert!(matches(&pam, &q("pam")) && matches(&pam, &q("PAM")) && matches(&pam, &q(" lupa ")));
        assert!(!matches(&vik, &q("pam")));
        // accents ignored both ways: the group's title has "Pâmela", a member is "João"
        assert!(matches(&ops, &q("pam")) && matches(&ops, &q("joao")) && matches(&pam, &q("pâm")));
        // a group by a member's name or handle only, not by the shared domain
        assert!(matches(&untitled, &q("lima")) && matches(&untitled, &q("ana")));
        assert!(!matches(&untitled, &q("deco")) && !matches(&vik, &q("deco.cx")));
        // no words: everyone
        assert!(matches(&vik, &q("  ")));
    }
}
