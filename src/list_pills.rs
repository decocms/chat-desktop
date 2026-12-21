//! The pills under a list's top bar (version B; web list-pills/model.ts, decocms/chat#1564; Gimenes, deco.chat
//! df22340d msgs 4726, 4745): one row of filter pills for the Inbox and for a room's threads. They replace the ⇅ menu
//! (desktop#367): its Mostrar filters are pills, and the order is always newest first (msg 4594), so a list has one
//! filter and no sort. Pure.

/// What a list shows: every row, the rows with something new for you, the rows that wait on you, or the open threads
/// (not done, no DM).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListFilter {
    All,
    Unread,
    Waiting,
    Open,
}

/// The Inbox's pills. "all" is Pra você (its stored name since the Inbox had two tabs, `TAB_KEY`); "dms" is the DM
/// list. The other three filter Pra você's rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum InboxPill {
    #[default]
    All,
    Dms,
    Unread,
    Waiting,
    Open,
}

pub const INBOX_PILLS: [InboxPill; 5] = [InboxPill::All, InboxPill::Dms, InboxPill::Unread, InboxPill::Waiting, InboxPill::Open];

impl InboxPill {
    /// Its stored name (web's ids).
    pub fn value(self) -> &'static str {
        match self {
            InboxPill::All => "all",
            InboxPill::Dms => "dms",
            InboxPill::Unread => "unread",
            InboxPill::Waiting => "waiting",
            InboxPill::Open => "open",
        }
    }
}

/// A stored Inbox pill, checked (web `inboxPill`): an unknown or missing value (an older or newer app) is Pra você.
pub fn inbox_pill(stored: Option<&str>) -> InboxPill {
    INBOX_PILLS.into_iter().find(|p| Some(p.value()) == stored).unwrap_or_default()
}

/// The filter of an Inbox pill (web `inboxFilter`): Pra você and DMs show every row of their list.
pub fn inbox_filter(pill: InboxPill) -> ListFilter {
    match pill {
        InboxPill::All | InboxPill::Dms => ListFilter::All,
        InboxPill::Unread => ListFilter::Unread,
        InboxPill::Waiting => ListFilter::Waiting,
        InboxPill::Open => ListFilter::Open,
    }
}

/// A room's pills (web `roomPills`), as the sidebar's filter keys: Pra você and Todas (the room's chips), Não lidas
/// (the room's threads with something new for you) and, on a computer, Fixados (the room's pinned items in the list's
/// place; the pin button is gone, msg 4726). The desktop is always a computer.
pub fn room_pills(pins: bool) -> &'static [&'static str] {
    if pins { &["you", "all", "unread", "pins"] } else { &["you", "all", "unread"] }
}

/// The filter of a room pill (web `roomFilter`): Não lidas filters the room's threads; Pra você and Todas are the
/// room's own chips.
pub fn room_filter(pill: &str) -> ListFilter {
    if pill == "unread" { ListFilter::Unread } else { ListFilter::All }
}

/// What a pill needs to know of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Facts {
    /// The newest activity (ms).
    pub at: i64,
    /// Something new for you: bold, or a red number.
    pub unread: bool,
    /// It waits on you: something asks you (a question, a request, a review), or a conversation unread for you.
    pub waits_on_you: bool,
    /// A thread that is not done. A DM or group is not a thread.
    pub open: bool,
}

/// Does a row pass the filter (web `listShows`).
pub fn shows(filter: ListFilter, row: &Facts) -> bool {
    match filter {
        ListFilter::Unread => row.unread,
        ListFilter::Waiting => row.waits_on_you,
        ListFilter::Open => row.open,
        ListFilter::All => true,
    }
}

/// The rows that the list draws (web `arrangeList`), newest first (equal times keep the order they came in), through
/// the filter. `keep`: the open row, never left out.
pub fn arrange<T>(rows: Vec<T>, filter: ListFilter, facts: impl Fn(&T) -> Facts, keep: impl Fn(&T) -> bool) -> Vec<T> {
    let mut lines: Vec<(Facts, T)> = rows.into_iter().map(|r| (facts(&r), r)).filter(|(f, r)| shows(filter, f) || keep(r)).collect();
    lines.sort_by(|a, b| b.0.at.cmp(&a.0.at)); // stable
    lines.into_iter().map(|(_, r)| r).collect()
}

/// The numbers on the pills (web `listCounts`): how many rows are unread and how many wait on you.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Counts {
    pub unread: usize,
    pub waiting: usize,
}

pub fn counts<'a>(rows: impl IntoIterator<Item = &'a Facts>) -> Counts {
    let mut c = Counts::default();
    for f in rows {
        c.unread += usize::from(f.unread);
        c.waiting += usize::from(f.waits_on_you);
    }
    c
}

/// A DM's or group's row (web `conversationFacts`): unread when bold or with a red number; it waits on you with a red
/// number. Never "open": it is not a thread.
pub fn conversation_facts(at: i64, red: u64, unread: bool) -> Facts {
    Facts { at, unread: unread || red > 0, waits_on_you: red > 0, open: false }
}

/// An Inbox thread's row (web threadInbox.ts `threadFacts`): unread when bold or with a red number, waiting on you when
/// it asks you something, open when not done.
pub fn thread_facts(at: i64, bold: bool, red: u64, ask: bool, done: bool) -> Facts {
    Facts { at, unread: bold || red > 0, waits_on_you: ask, open: !done }
}

/// A room's thread row (web InboxList `facts`): unread when bold or red, waiting on you when it needs you and is
/// neither done nor dismissed, open when not done.
pub fn room_facts(at: i64, unread: bool, red: u32, need: bool, done: bool, dismissed: bool) -> Facts {
    Facts { at, unread: unread || red > 0, waits_on_you: need && !done && !dismissed, open: !done }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &'static str, at: i64, unread: bool, waits: bool, open: bool) -> (&'static str, Facts) {
        (id, Facts { at, unread, waits_on_you: waits, open })
    }

    // web scripts/list-pills.test.ts: newest first is a, b, c, d, e. c and b are done threads, e is a DM.
    fn rows() -> Vec<(&'static str, Facts)> {
        vec![
            row("c", 30, true, false, false),
            row("a", 50, false, false, true),
            row("e", 10, true, true, false),
            row("b", 40, false, false, false),
            row("d", 20, true, true, true),
        ]
    }

    fn ids(filter: ListFilter, keep: Option<&str>) -> Vec<&'static str> {
        arrange(rows(), filter, |r| r.1, |r| Some(r.0) == keep).into_iter().map(|r| r.0).collect()
    }

    #[test]
    fn the_inbox_pills_map_to_their_filter() {
        let values: Vec<_> = INBOX_PILLS.iter().map(|p| p.value()).collect();
        assert_eq!(values, ["all", "dms", "unread", "waiting", "open"]);
        let filters: Vec<_> = INBOX_PILLS.into_iter().map(inbox_filter).collect();
        assert_eq!(filters, [ListFilter::All, ListFilter::All, ListFilter::Unread, ListFilter::Waiting, ListFilter::Open]);
    }

    #[test]
    fn a_room_has_pra_voce_todas_nao_lidas_and_fixados() {
        assert_eq!(room_pills(true), ["you", "all", "unread", "pins"]);
        assert_eq!(room_pills(false), ["you", "all", "unread"]);
        let filters: Vec<_> = room_pills(true).iter().map(|p| room_filter(p)).collect();
        assert_eq!(filters, [ListFilter::All, ListFilter::All, ListFilter::Unread, ListFilter::All]);
    }

    #[test]
    fn a_stored_pill_is_kept_and_an_unknown_one_is_pra_voce() {
        for p in INBOX_PILLS {
            assert_eq!(inbox_pill(Some(p.value())), p);
        }
        assert_eq!(inbox_pill(Some("you")), InboxPill::All);
        assert_eq!(inbox_pill(None), InboxPill::All);
    }

    #[test]
    fn every_filter_is_newest_first() {
        assert_eq!(ids(ListFilter::All, None), ["a", "b", "c", "d", "e"]);
        assert_eq!(ids(ListFilter::Unread, None), ["c", "d", "e"]);
        assert_eq!(ids(ListFilter::Waiting, None), ["d", "e"]);
        assert_eq!(ids(ListFilter::Open, None), ["a", "d"]);
    }

    #[test]
    fn the_open_row_is_never_left_out() {
        assert_eq!(ids(ListFilter::Waiting, Some("a")), ["a", "d", "e"]);
    }

    #[test]
    fn equal_times_keep_their_order() {
        let same = vec![row("x", 5, false, false, true), row("y", 5, false, false, true), row("z", 5, false, false, true)];
        let out: Vec<_> = arrange(same, ListFilter::All, |r| r.1, |_| false).into_iter().map(|r| r.0).collect();
        assert_eq!(out, ["x", "y", "z"]);
    }

    #[test]
    fn the_numbers_count_unread_and_waiting() {
        let r = rows();
        assert_eq!(counts(r.iter().map(|r| &r.1)), Counts { unread: 3, waiting: 2 });
    }

    #[test]
    fn the_facts_of_each_row_are_the_webs() {
        assert_eq!(conversation_facts(7, 0, true), Facts { at: 7, unread: true, waits_on_you: false, open: false });
        assert_eq!(conversation_facts(7, 2, false), Facts { at: 7, unread: true, waits_on_you: true, open: false });
        assert_eq!(thread_facts(100, true, 0, false, false), Facts { at: 100, unread: true, waits_on_you: false, open: true });
        assert_eq!(thread_facts(100, false, 1, true, true), Facts { at: 100, unread: true, waits_on_you: true, open: false });
        assert_eq!(room_facts(1, false, 0, true, false, true), Facts { at: 1, unread: false, waits_on_you: false, open: true });
        assert_eq!(room_facts(1, false, 2, true, false, false), Facts { at: 1, unread: true, waits_on_you: true, open: true });
        assert!(shows(ListFilter::All, &Facts::default()));
    }
}
