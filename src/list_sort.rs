//! ⇅ "Ordenar e mostrar" (Pamela, Dec 2026; the same menu on the web, iOS and Android): what a list shows and in which
//! order, chosen per list and per person. The lists: the Inbox's Pra você (`inbox`), its DMs tab (`dms`) and each
//! room's threads (`room:<id>`). The ⇅ sits in the list's bar before 🔍 (search is always last): the Inbox `+ · ⇅ · 🔍`,
//! a room `📌 · ⇅ · 🔍`; off the default it is drawn pressed (foreground fill, background icon, no blue, no dot), and a
//! line of grey chips under the bar says what changed ("Abertas primeiro ×"; × puts that group back).
//!
//! - Mostrar: Todas; Esperando você (what waits on you: the list's own "Pra você" signals, an ask, an @ or a red
//!   number); Esperando resposta (an approximation: you wrote last and the row is not done; the clock of "the other
//!   person owes you a reply" doesn't exist yet).
//! - Ordenar: Recentes (the default: newest first, unread plays no part, decocms/chat#1523); Notificações primeiro
//!   (rows with an @ or a red number first, `inbox::notified_first`, decocms/chat#1545); Abertas primeiro (open rows,
//!   then done ones, each part newest first: decocms/chat#1090, desktop #157). DMs have no "done": the DMs list has no
//!   Abertas primeiro, and a stored one reads as Recentes.
//! - The pinned "chat" row stays on top, outside the order and the filter (it is not one of the rows). The open row is
//!   never filtered out, and keeps its place while open (the callers' `hold_open` / `hold_place` run after `arrange`).
//!
//! Kept in eframe storage (`KEY`, this computer's): one entry per person and list, `<email>|<list>` →
//! `{show, sort}`. Only non-default choices are stored.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// eframe storage: `<email>|<list>` → its prefs.
pub const KEY: &str = "list_sort";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Show {
    #[default]
    All,
    /// Esperando você.
    You,
    /// Esperando resposta.
    Them,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    #[default]
    Recent,
    /// Notificações primeiro.
    Notif,
    /// Abertas primeiro.
    Open,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub show: Show,
    pub sort: Sort,
}

impl Prefs {
    pub fn is_default(self) -> bool {
        self == Prefs::default()
    }
}

/// Which list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum List {
    Inbox,
    Dms,
    Room(String),
}

impl List {
    /// The list's key, the same on every client: "inbox", "dms", "room:<id>".
    pub fn key(&self) -> String {
        match self {
            List::Inbox => "inbox".into(),
            List::Dms => "dms".into(),
            List::Room(id) => format!("room:{id}"),
        }
    }

    /// Whether Abertas primeiro is offered (DMs have no "done").
    pub fn has_open(&self) -> bool {
        !matches!(self, List::Dms)
    }

    /// The menu's foot: "Só para <esta sala|suas DMs|o Inbox>, só para você".
    pub fn scope(&self) -> &'static str {
        match self {
            List::Inbox => "Só para o Inbox, só para você",
            List::Dms => "Só para suas DMs, só para você",
            List::Room(_) => "Só para esta sala, só para você",
        }
    }
}

/// The storage key of a person's list.
pub fn storage_key(me: &str, list: &List) -> String {
    format!("{}|{}", me.trim().to_lowercase(), list.key())
}

/// Every person's choices, by `storage_key`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Store(pub BTreeMap<String, Prefs>);

impl Store {
    /// The choice in effect for `me` in `list` (a stored Abertas primeiro in the DMs reads as Recentes).
    pub fn get(&self, me: &str, list: &List) -> Prefs {
        let mut p = self.0.get(&storage_key(me, list)).copied().unwrap_or_default();
        if !list.has_open() && p.sort == Sort::Open {
            p.sort = Sort::Recent;
        }
        p
    }

    /// Keeps `p` for `me` in `list`; the default is kept as nothing.
    pub fn set(&mut self, me: &str, list: &List, p: Prefs) {
        let k = storage_key(me, list);
        if p.is_default() {
            self.0.remove(&k);
        } else {
            self.0.insert(k, p);
        }
    }
}

/// What `arrange` needs to know about a row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// It carries a badge: an @ or a red number.
    pub badge: bool,
    /// It waits on you (the list's "Pra você" signals: an ask, an @, a red number pointed at you).
    pub you: bool,
    /// You wrote its last message.
    pub mine_last: bool,
    /// A done (or dismissed) thread.
    pub done: bool,
}

/// Whether a row passes the filter (the open row always does).
pub fn passes(show: Show, f: Facts) -> bool {
    match show {
        Show::All => true,
        Show::You => f.you,
        Show::Them => f.mine_last && !f.done,
    }
}

/// The list as `prefs` asks: `rows` come newest first (Recentes, each list's own recency order); the filter drops what
/// it doesn't show but the open row (`open`); the sort is stable, so each part stays newest first. In the DMs list
/// (`list.has_open()` false) Abertas primeiro is Recentes.
pub fn arrange<T>(rows: Vec<T>, prefs: Prefs, list: &List, open: impl Fn(&T) -> bool, facts: impl Fn(&T) -> Facts) -> Vec<T> {
    let rows: Vec<T> = rows.into_iter().filter(|r| open(r) || passes(prefs.show, facts(r))).collect();
    match prefs.sort {
        Sort::Recent => rows,
        Sort::Notif => crate::inbox::notified_first(rows, |r| u64::from(facts(r).badge)),
        Sort::Open if list.has_open() => {
            let (mut open_rows, done): (Vec<T>, Vec<T>) = rows.into_iter().partition(|r| !facts(r).done);
            open_rows.extend(done);
            open_rows
        }
        Sort::Open => rows,
    }
}

/// The active line's chips: (group, label) for each group off its default.
pub fn changed(p: Prefs) -> Vec<(Group, &'static str)> {
    let mut out = vec![];
    if p.show != Show::All {
        out.push((Group::Show, show_label(p.show)));
    }
    if p.sort != Sort::Recent {
        out.push((Group::Sort, sort_label(p.sort)));
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Show,
    Sort,
}

/// `p` with `g` back at its default (the chip's ×).
pub fn reset(mut p: Prefs, g: Group) -> Prefs {
    match g {
        Group::Show => p.show = Show::All,
        Group::Sort => p.sort = Sort::Recent,
    }
    p
}

pub const SHOWS: [Show; 3] = [Show::All, Show::You, Show::Them];
pub const SORTS: [Sort; 3] = [Sort::Recent, Sort::Notif, Sort::Open];

pub fn show_label(s: Show) -> &'static str {
    match s {
        Show::All => "Todas",
        Show::You => "Esperando você",
        Show::Them => "Esperando resposta",
    }
}

pub fn show_hint(s: Show) -> Option<&'static str> {
    match s {
        Show::All => None,
        Show::You => Some("Pedem algo a você"),
        Show::Them => Some("Você escreveu por último"),
    }
}

pub fn sort_label(s: Sort) -> &'static str {
    match s {
        Sort::Recent => "Recentes",
        Sort::Notif => "Notificações primeiro",
        Sort::Open => "Abertas primeiro",
    }
}

pub fn sort_hint(s: Sort) -> &'static str {
    match s {
        Sort::Recent => "Mais novo primeiro",
        Sort::Notif => "@ e números no topo",
        Sort::Open => "Abertas por recência, feitas no fim",
    }
}

/// The empty line under a filter with nothing in it.
pub fn empty_line(s: Show) -> &'static str {
    match s {
        Show::Them => "Nada esperando resposta agora.",
        _ => "Nada esperando você agora.",
    }
}

/// The ids for `show` / `sort` in probes and screenshots (`DECO_PROBE_STEPS=tap:sort_show_you`).
pub fn show_id(s: Show) -> &'static str {
    match s {
        Show::All => "all",
        Show::You => "you",
        Show::Them => "them",
    }
}

pub fn sort_id(s: Sort) -> &'static str {
    match s {
        Sort::Recent => "recent",
        Sort::Notif => "notif",
        Sort::Open => "open",
    }
}

// ---------- the ⇅ button, its menu, the active line and the empty line (App) ----------

use crate::App;
use crate::ds::{self, radius};
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme::Palette;
use egui::{Rect, Sense, Vec2, pos2, vec2};

/// The active line's height (a 24 pt Chip sm and 6 under it) when some choice is off its default.
pub const LINE_H: f32 = 30.0;

impl App {
    /// The prefs in effect for `list` (yours).
    pub(crate) fn sort_prefs(&self, list: &List) -> Prefs {
        self.list_sort.get(&self.me, list)
    }

    fn sort_set(&mut self, list: &List, p: Prefs) {
        let me = self.me.clone();
        self.list_sort.set(&me, list, p);
    }

    /// The ⇅ in a list's bar at `r` (the bar's square buttons: rounded-lg, muted until hover; pressed while off the
    /// default), and its menu under it.
    pub(crate) fn sort_button(&mut self, ui: &mut egui::Ui, r: Rect, list: &List, p: &Palette) {
        let prefs = self.sort_prefs(list);
        let on = !prefs.is_default();
        let tip = if on { tr("Ordenar e mostrar (alterado)") } else { tr("Ordenar e mostrar") };
        let b = ui.interact(r, egui::Id::new(("list_sort_btn", list.key())), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let open = ds::menu::is_open(ui.ctx(), b.id);
        let (fill, ink) = if on {
            (p.foreground, p.background)
        } else if b.hovered() || open {
            (p.sidebar_accent, p.foreground)
        } else {
            (egui::Color32::TRANSPARENT, p.muted_fg)
        };
        ui.painter().rect_filled(r, radius::LG, fill);
        icons::paint(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(16.0)), Icon::SwitchVertical, 16.0, ink);
        self.hits.insert("list_sort".into(), r);
        let b = if open { b } else { ds::tooltip::DsTooltip::ds_tooltip(b, tip) };
        let mut next = prefs;
        let mut hits: Vec<(String, Rect)> = vec![];
        ds::menu::Dropdown::new(&b).show(|m| {
            m.label_muted(tr("Mostrar"));
            for s in SHOWS {
                let mut item = ds::menu::Item::new(tr(show_label(s))).checked(prefs.show == s);
                if let Some(h) = show_hint(s) {
                    item = item.detail(tr(h));
                }
                if s == Show::All {
                    item = item.shortcut(tr("padrão"));
                }
                let r = m.item(item);
                hits.push((format!("sort_show_{}", show_id(s)), r.rect));
                if r.clicked() {
                    next.show = s;
                }
            }
            m.separator();
            m.label_muted(tr("Ordenar"));
            for s in SORTS.into_iter().filter(|s| *s != Sort::Open || list.has_open()) {
                let mut item = ds::menu::Item::new(tr(sort_label(s))).checked(prefs.sort == s).detail(tr(sort_hint(s)));
                if s == Sort::Recent {
                    item = item.shortcut(tr("padrão"));
                }
                let r = m.item(item);
                hits.push((format!("sort_sort_{}", sort_id(s)), r.rect));
                if r.clicked() {
                    next.sort = s;
                }
            }
            m.separator();
            m.label_muted(tr(list.scope()));
            let r = m.item(ds::menu::Item::new(tr("Restaurar")).inset().enabled(on));
            hits.push(("sort_reset".into(), r.rect));
            if r.clicked() {
                next = Prefs::default();
            }
        });
        self.hits.extend(hits);
        if next != prefs {
            self.sort_set(list, next);
        }
    }

    /// The active line under the bar at `top`, `left`..`right`: a grey chip per group off its default, × puts it back.
    /// Returns the height it took (0 at the default).
    pub(crate) fn sort_line(&mut self, ui: &mut egui::Ui, left: f32, right: f32, top: f32, list: &List) -> f32 {
        let prefs = self.sort_prefs(list);
        let chips = changed(prefs);
        if chips.is_empty() {
            return 0.0;
        }
        let area = Rect::from_min_max(pos2(left, top), pos2(right, top + 24.0));
        let mut back = None;
        let mut cui = ui.new_child(egui::UiBuilder::new().id_salt(("list_sort_line", list.key())).max_rect(area).layout(egui::Layout::left_to_right(egui::Align::Center)));
        cui.spacing_mut().item_spacing.x = 6.0;
        for (g, label) in chips {
            let r = cui.add(ds::chip::Chip::new(tr(label)).trailing(Icon::X).sense_click());
            let id = match g {
                Group::Show => "sort_clear_show",
                Group::Sort => "sort_clear_sort",
            };
            self.hits.insert(id.into(), r.rect);
            if r.clicked() {
                back = Some(g);
            }
        }
        if let Some(g) = back {
            self.sort_set(list, reset(prefs, g));
        }
        LINE_H
    }

    /// A filter with nothing in it: the line and "Mostrar todas" (which puts Mostrar back on Todas). Inside a list's
    /// scroll area.
    pub(crate) fn sort_empty(&mut self, ui: &mut egui::Ui, list: &List, p: &Palette) {
        let prefs = self.sort_prefs(list);
        let w = ui.available_width();
        let (b, _) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
        ui.painter().text(pos2(b.center().x, b.bottom() - 10.0), egui::Align2::CENTER_BOTTOM, tr(empty_line(prefs.show)), ds::font(13.0, ds::weight::REGULAR), p.muted_fg);
        let r = ui.vertical_centered(|ui| ui.add(ds::button::Button::new(tr("Mostrar todas")).variant(ds::button::Variant::Ghost).size(ds::button::Size::Sm))).inner;
        self.hits.insert("sort_show_all_empty".into(), r.rect);
        if r.clicked() {
            self.sort_set(list, reset(prefs, Group::Show));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug)]
    struct Row {
        id: &'static str,
        f: Facts,
    }

    fn row(id: &'static str, badge: bool, you: bool, mine_last: bool, done: bool) -> Row {
        Row { id, f: Facts { badge, you, mine_last, done } }
    }

    /// Newest first, as each list hands them in.
    fn rows() -> Vec<Row> {
        vec![
            row("a", false, false, true, false),  // you wrote last, open
            row("b", true, true, false, false),   // a red number for you
            row("c", false, false, true, true),   // you wrote last, done
            row("d", false, false, false, false), // nothing
            row("e", true, true, false, false),   // an @ for you
            row("f", false, false, false, true),  // done
        ]
    }

    fn ids(rows: Vec<Row>) -> Vec<&'static str> {
        rows.into_iter().map(|r| r.id).collect()
    }

    fn go(p: Prefs, list: &List, open: Option<&str>) -> Vec<&'static str> {
        ids(arrange(rows(), p, list, |r| Some(r.id) == open, |r| r.f))
    }

    const ROOM: fn() -> List = || List::Room("r1".into());

    #[test]
    fn the_default_is_all_by_recency_untouched() {
        assert_eq!(go(Prefs::default(), &ROOM(), None), ["a", "b", "c", "d", "e", "f"]);
        assert_eq!(go(Prefs::default(), &List::Inbox, None), ["a", "b", "c", "d", "e", "f"]);
        assert!(Prefs::default().is_default());
        assert!(changed(Prefs::default()).is_empty());
    }

    #[test]
    fn waiting_on_you_keeps_what_waits_on_you() {
        let p = Prefs { show: Show::You, ..Default::default() };
        assert_eq!(go(p, &ROOM(), None), ["b", "e"]);
    }

    #[test]
    fn waiting_for_a_reply_is_you_wrote_last_and_not_done() {
        let p = Prefs { show: Show::Them, ..Default::default() };
        assert_eq!(go(p, &ROOM(), None), ["a"]);
    }

    #[test]
    fn notifications_first_puts_badges_on_top_by_recency() {
        let p = Prefs { sort: Sort::Notif, ..Default::default() };
        assert_eq!(go(p, &ROOM(), None), ["b", "e", "a", "c", "d", "f"]);
    }

    #[test]
    fn open_first_puts_done_rows_last_by_recency() {
        let p = Prefs { sort: Sort::Open, ..Default::default() };
        assert_eq!(go(p, &ROOM(), None), ["a", "b", "d", "e", "c", "f"]);
        assert_eq!(go(p, &List::Inbox, None), ["a", "b", "d", "e", "c", "f"]);
    }

    #[test]
    fn the_dms_have_no_open_first() {
        let p = Prefs { sort: Sort::Open, ..Default::default() };
        // arrange reads it as Recentes
        assert_eq!(go(p, &List::Dms, None), ["a", "b", "c", "d", "e", "f"]);
        // and a stored one comes back as Recentes
        let mut s = Store::default();
        s.0.insert(storage_key("ana@x.test", &List::Dms), p);
        assert_eq!(s.get("ana@x.test", &List::Dms), Prefs::default());
        assert!(!List::Dms.has_open());
        assert!(List::Inbox.has_open() && ROOM().has_open());
    }

    #[test]
    fn the_open_row_is_never_filtered_out() {
        let p = Prefs { show: Show::You, ..Default::default() };
        assert_eq!(go(p, &ROOM(), Some("d")), ["b", "d", "e"]);
        let p = Prefs { show: Show::Them, sort: Sort::Notif };
        assert_eq!(go(p, &ROOM(), Some("f")), ["a", "f"]);
    }

    #[test]
    fn filter_and_sort_together() {
        let p = Prefs { show: Show::You, sort: Sort::Open };
        assert_eq!(go(p, &ROOM(), None), ["b", "e"]);
        let p = Prefs { show: Show::All, sort: Sort::Notif };
        assert_eq!(changed(p), [(Group::Sort, "Notificações primeiro")]);
        assert_eq!(reset(p, Group::Sort), Prefs::default());
        let p = Prefs { show: Show::You, sort: Sort::Open };
        assert_eq!(changed(p), [(Group::Show, "Esperando você"), (Group::Sort, "Abertas primeiro")]);
        assert_eq!(reset(p, Group::Show), Prefs { show: Show::All, sort: Sort::Open });
    }

    #[test]
    fn the_pinned_chat_row_is_not_a_row() {
        // the pinned "chat" is drawn apart, over the list (inbox_chat.rs): arrange never sees it, so neither the filter
        // nor the order can move or hide it; an empty filtered list is just the rows
        let p = Prefs { show: Show::Them, ..Default::default() };
        let none: Vec<Row> = arrange(vec![row("x", false, false, false, false)], p, &List::Inbox, |_| false, |r| r.f);
        assert!(none.is_empty());
    }

    #[test]
    fn kept_per_list_and_per_person() {
        let mut s = Store::default();
        let you = Prefs { show: Show::You, sort: Sort::Recent };
        let open = Prefs { show: Show::All, sort: Sort::Open };
        s.set("Ana@X.test", &List::Inbox, you);
        s.set("ana@x.test", &ROOM(), open);
        assert_eq!(s.get("ana@x.test", &List::Inbox), you);
        assert_eq!(s.get("ana@x.test", &ROOM()), open);
        assert_eq!(s.get("ana@x.test", &List::Room("r2".into())), Prefs::default());
        assert_eq!(s.get("ana@x.test", &List::Dms), Prefs::default());
        assert_eq!(s.get("bia@x.test", &List::Inbox), Prefs::default());
        assert_eq!(storage_key("ana@x.test", &ROOM()), "ana@x.test|room:r1");
        assert_eq!(List::Inbox.key(), "inbox");
        assert_eq!(List::Dms.key(), "dms");
        // the default is stored as nothing
        s.set("ana@x.test", &List::Inbox, Prefs::default());
        assert!(!s.0.contains_key("ana@x.test|inbox"));
        // and it goes through storage as JSON
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(json, r#"{"ana@x.test|room:r1":{"show":"all","sort":"open"}}"#);
        let back: Store = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn every_string_has_its_english() {
        let mut all: Vec<&str> = vec!["Ordenar e mostrar", "Mostrar", "Ordenar", "padrão", "Restaurar", "Mostrar todas"];
        for s in SHOWS {
            all.push(show_label(s));
            all.extend(show_hint(s));
            all.push(empty_line(s));
        }
        for s in SORTS {
            all.push(sort_label(s));
            all.push(sort_hint(s));
        }
        all.extend([List::Inbox.scope(), List::Dms.scope(), ROOM().scope()]);
        for s in all {
            let pt: &'static str = s;
            assert_ne!(crate::i18n::tr_in(true, pt), pt, "{pt} has no English");
        }
    }
}
