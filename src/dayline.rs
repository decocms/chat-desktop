//! Which day a message is from, in the message list (Bia, Dec 2026: "04:30 GMT-3" alone doesn't say whether it is
//! today, yesterday or 29 Dec 2021):
//! - the day divider between days (web Chat.svelte `data-day-divider`, model.ts `dayLabel`), now in English too;
//! - a floating day pill at the top of the list while you scroll, with the day of the topmost message in view, gone
//!   5 s after the scroll stops (WhatsApp's). The web has none;
//! - the time's tooltip: the whole date and time ("terça, 9 de dezembro de 2026, 04:30").
//!
//! The words are here, with an `en` switch (i18n::english()), as `notice_day_in`: the i18n table maps whole strings.

use crate::ds;
use crate::theme::Palette;
use chrono::{DateTime, Datelike, NaiveDate, TimeZone};
use egui::{Painter, Rect, pos2, vec2};
use std::time::{Duration, Instant};

const WEEK_PT: [&str; 7] = ["segunda", "terça", "quarta", "quinta", "sexta", "sábado", "domingo"];
const WEEK_EN: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONTH_PT: [&str; 12] = ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"];
const MONTH_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTH_PT_LONG: [&str; 12] = ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"];
const MONTH_EN_LONG: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// A month's whole name (0 = January), as the briefing's date line says it.
pub fn month_long(m0: usize, en: bool) -> &'static str {
    if en { MONTH_EN_LONG[m0 % 12] } else { MONTH_PT_LONG[m0 % 12] }
}

fn weekday(d: NaiveDate, en: bool) -> &'static str {
    let i = d.weekday().num_days_from_monday() as usize;
    if en { WEEK_EN[i] } else { WEEK_PT[i] }
}

fn today_or_yesterday(d: NaiveDate, today: NaiveDate, en: bool) -> Option<&'static str> {
    if d == today {
        Some(if en { "Today" } else { "Hoje" })
    } else if today.pred_opt() == Some(d) {
        Some(if en { "Yesterday" } else { "Ontem" })
    } else {
        None
    }
}

/// The day divider's text, as web model.ts dayLabel (`toLocaleDateString(weekday long, day numeric, month short)`, the
/// year when it isn't this one): "Hoje", "Ontem", "quarta, 18 de nov.", "segunda, 6 de jan. de 2025"; English
/// "Wednesday, Nov 18", "Monday, Jan 6, 2025".
pub fn divider_label(d: NaiveDate, today: NaiveDate, en: bool) -> String {
    if let Some(s) = today_or_yesterday(d, today, en) {
        return s.into();
    }
    let (w, m) = (weekday(d, en), d.month0() as usize);
    let same_year = d.year() == today.year();
    match (en, same_year) {
        (true, true) => format!("{w}, {} {}", MONTH_EN[m], d.day()),
        (true, false) => format!("{w}, {} {}, {}", MONTH_EN[m], d.day(), d.year()),
        (false, true) => format!("{w}, {} de {}.", d.day(), MONTH_PT[m]),
        (false, false) => format!("{w}, {} de {}. de {}", d.day(), MONTH_PT[m], d.year()),
    }
}

/// A date with its short weekday (`weekday short, day numeric, month short`): "sex., 18 de dez.", "Fri, Dec 18".
pub fn short_label(d: NaiveDate, en: bool) -> String {
    let w: String = weekday(d, en).chars().take(3).collect();
    let m = d.month0() as usize;
    if en { format!("{w}, {} {}", MONTH_EN[m], d.day()) } else { format!("{w}., {} de {}.", d.day(), MONTH_PT[m]) }
}

/// A date with its year (`day numeric, month short, year numeric`): "18 de dez. de 2025", "Dec 18, 2025".
pub fn year_label(d: NaiveDate, en: bool) -> String {
    let m = d.month0() as usize;
    if en { format!("{} {}, {}", MONTH_EN[m], d.day(), d.year()) } else { format!("{} de {}. de {}", d.day(), MONTH_PT[m], d.year()) }
}

/// The floating pill's text (WhatsApp's): "Hoje", "Ontem", the weekday within the last week ("Terça"), else the date
/// ("29 dez 2021", "29 dez" this year). English: "Today", "Yesterday", "Tuesday", "Dec 29, 2021", "Dec 29".
pub fn pill_label(d: NaiveDate, today: NaiveDate, en: bool) -> String {
    if let Some(s) = today_or_yesterday(d, today, en) {
        return s.into();
    }
    // 2 to 6 days ago: its weekday is unambiguous (7 days ago is today's weekday)
    if (2..=6).contains(&(today - d).num_days()) {
        let w = weekday(d, en);
        let mut c = w.chars();
        return c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default();
    }
    let m = d.month0() as usize;
    match (en, d.year() == today.year()) {
        (true, true) => format!("{} {}", MONTH_EN[m], d.day()),
        (true, false) => format!("{} {}, {}", MONTH_EN[m], d.day(), d.year()),
        (false, true) => format!("{} {}", d.day(), MONTH_PT[m]),
        (false, false) => format!("{} {} {}", d.day(), MONTH_PT[m], d.year()),
    }
}

/// A message's time in full, for its time's tooltip: "terça, 9 de dezembro de 2026, 04:30" ("Tuesday, December 9,
/// 2026, 04:30"), in `t`'s own zone (the device's, as the row's time).
pub fn full_moment<Tz: TimeZone>(t: &DateTime<Tz>, en: bool) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let d = t.date_naive();
    let (w, m) = (weekday(d, en), d.month0() as usize);
    let hhmm = t.format("%H:%M");
    if en {
        format!("{w}, {} {}, {}, {hhmm}", MONTH_EN_LONG[m], d.day(), d.year())
    } else {
        format!("{w}, {} de {} de {}, {hhmm}", d.day(), MONTH_PT_LONG[m], d.year())
    }
}

/// The calendar day of a message's `at` (RFC 3339) in `tz` (the device's: `Local`).
pub fn day_in<Tz: TimeZone>(at: &str, tz: &Tz) -> Option<NaiveDate> {
    DateTime::parse_from_rfc3339(at).ok().map(|t| t.with_timezone(tz).date_naive())
}

/// The day of the topmost row in view: the last row whose top is at or above `y` (the pill's line), else the first.
/// `rows` are (top, day) in list order.
pub fn top_day(rows: &[(f32, NaiveDate)], y: f32) -> Option<NaiveDate> {
    rows.iter().take_while(|r| r.0 <= y).last().or(rows.first()).map(|r| r.1)
}

/// The pill stays this long after the last scroll, at full opacity.
pub const HOLD: f32 = 5.0;
/// Its fade in when a scroll starts, and its fade out after HOLD.
pub const FADE_IN: f32 = 0.15;
pub const FADE_OUT: f32 = 0.4;

/// The pill's opacity `since_shown` s after it appeared and `since_last` s after the last scroll. With reduced motion
/// it appears and goes at once.
pub fn opacity(since_shown: f32, since_last: f32, animate: bool) -> f32 {
    if since_last >= HOLD + FADE_OUT || (!animate && since_last >= HOLD) {
        return 0.0;
    }
    let appear = if animate { (since_shown / FADE_IN).clamp(0.0, 1.0) } else { 1.0 };
    let go = if since_last <= HOLD { 1.0 } else { 1.0 - ds::motion::ease_out_cubic((since_last - HOLD) / FADE_OUT) };
    appear.min(go)
}

/// The pill's clock: when it appeared and when the list last scrolled.
#[derive(Default, Clone, Copy, Debug)]
pub struct Pill {
    shown: Option<Instant>,
    last: Option<Instant>,
}

impl Pill {
    fn secs(now: Instant, t: Option<Instant>) -> f32 {
        t.map_or(f32::INFINITY, |t| now.saturating_duration_since(t).as_secs_f32())
    }

    pub fn opacity(&self, now: Instant, animate: bool) -> f32 {
        opacity(Self::secs(now, self.shown), Self::secs(now, self.last), animate)
    }

    /// The person scrolled the list: the pill shows (fading in from where it is, if it was fading out) and holds.
    pub fn scrolled(&mut self, now: Instant, animate: bool) {
        let o = self.opacity(now, animate);
        if o < 1.0 {
            // a pill on its way out comes back from its current opacity, not from nothing
            self.shown = Some(now.checked_sub(Duration::from_secs_f32(o * FADE_IN)).unwrap_or(now));
        }
        self.last = Some(now);
    }

    /// When the pill needs its next frame: now while it fades, at the end of the hold while it holds, never once gone.
    pub fn next_frame(&self, now: Instant, animate: bool) -> Option<Duration> {
        let (shown, last) = (Self::secs(now, self.shown), Self::secs(now, self.last));
        // gone: no scroll yet, or the hold and the fade are over (a pill just shown is at 0 and still needs frames)
        if last >= HOLD + if animate { FADE_OUT } else { 0.0 } {
            None
        } else if animate && shown < FADE_IN {
            Some(Duration::ZERO)
        } else if last < HOLD {
            Some(Duration::from_secs_f32(HOLD - last))
        } else {
            Some(Duration::ZERO)
        }
    }
}

/// The pill's height.
pub const H: f32 = 24.0;
/// Its top, under the list's top edge.
pub const TOP: f32 = 8.0;

/// The pill's box for a `label` of width `text_w`, centred on the list's `view`.
pub fn pill_rect(view: Rect, text_w: f32) -> Rect {
    Rect::from_center_size(pos2(view.center().x, view.top() + TOP + H / 2.0), vec2(text_w + 24.0, H))
}

/// Paints the pill: the day divider's text (12 px semibold muted) on the background, in a full round chip with the
/// web's `shadow-edge` (a ring and a soft drop in light, the border ring and deeper drops in dark), at `alpha`.
pub fn paint(painter: &Painter, view: Rect, label: &str, alpha: f32, dark: bool, colors: &ds::tokens::Colors, p: &Palette) {
    if alpha <= 0.0 {
        return;
    }
    let mut painter = painter.clone();
    painter.set_opacity(alpha);
    let g = painter.layout_no_wrap(label.to_string(), crate::md::semibold(12.0), p.muted_fg);
    let rect = pill_rect(view, g.size().x);
    ds::elevation::paint_outer(&painter, rect, H / 2.0, &ds::elevation::edge(dark, colors));
    painter.rect_filled(rect, H / 2.0, p.background);
    ds::badge::galley_centred(&painter, rect.center(), g, p.muted_fg);
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn pill_labels() {
        // Thursday 10 Dec 2026
        let today = d(2026, 12, 10);
        assert_eq!(pill_label(today, today, false), "Hoje");
        assert_eq!(pill_label(today, today, true), "Today");
        assert_eq!(pill_label(d(2026, 12, 9), today, false), "Ontem");
        assert_eq!(pill_label(d(2026, 12, 9), today, true), "Yesterday");
        assert_eq!(pill_label(d(2026, 12, 8), today, false), "Terça");
        assert_eq!(pill_label(d(2026, 12, 8), today, true), "Tuesday");
        assert_eq!(pill_label(d(2026, 12, 5), today, false), "Sábado");
        assert_eq!(pill_label(d(2026, 12, 4), today, false), "Sexta");
        // 7 days ago is today's weekday: the date
        assert_eq!(pill_label(d(2026, 12, 3), today, false), "3 dez");
        assert_eq!(pill_label(d(2026, 12, 3), today, true), "Dec 3");
        assert_eq!(pill_label(d(2021, 12, 29), today, false), "29 dez 2021");
        assert_eq!(pill_label(d(2021, 12, 29), today, true), "Dec 29, 2021");
        // a date in the future (a clock ahead): the date, never a weekday
        assert_eq!(pill_label(d(2026, 12, 12), today, false), "12 dez");
    }

    #[test]
    fn pill_labels_across_year_boundaries() {
        // 1 Jan: yesterday is last year's 31 Dec, and the weekdays of last week cross the year too
        let today = d(2027, 1, 1);
        assert_eq!(pill_label(d(2026, 12, 31), today, false), "Ontem");
        assert_eq!(pill_label(d(2026, 12, 29), today, false), "Terça");
        assert_eq!(pill_label(d(2026, 12, 25), today, false), "25 dez 2026");
        assert_eq!(pill_label(d(2026, 12, 25), today, true), "Dec 25, 2026");
        // 31 Dec: 1 Jan of the same year carries no year
        assert_eq!(pill_label(d(2026, 1, 1), d(2026, 12, 31), false), "1 jan");
        // leap day
        assert_eq!(pill_label(d(2028, 2, 29), d(2028, 3, 1), true), "Yesterday");
    }

    #[test]
    fn divider_labels() {
        let today = d(2026, 11, 29);
        assert_eq!(divider_label(today, today, false), "Hoje");
        assert_eq!(divider_label(today, today, true), "Today");
        assert_eq!(divider_label(d(2026, 11, 28), today, false), "Ontem");
        assert_eq!(divider_label(d(2026, 11, 28), today, true), "Yesterday");
        assert_eq!(divider_label(d(2026, 11, 18), today, false), "quarta, 18 de nov.");
        assert_eq!(divider_label(d(2026, 11, 18), today, true), "Wednesday, Nov 18");
        assert_eq!(divider_label(d(2025, 1, 6), today, false), "segunda, 6 de jan. de 2025");
        assert_eq!(divider_label(d(2025, 1, 6), today, true), "Monday, Jan 6, 2025");
    }

    #[test]
    fn full_moments() {
        let brt = FixedOffset::west_opt(3 * 3600).unwrap();
        let t = brt.with_ymd_and_hms(2026, 12, 9, 4, 30, 0).unwrap();
        assert_eq!(full_moment(&t, false), "quarta, 9 de dezembro de 2026, 04:30");
        assert_eq!(full_moment(&t, true), "Wednesday, December 9, 2026, 04:30");
        let t = brt.with_ymd_and_hms(2021, 12, 29, 23, 5, 0).unwrap();
        assert_eq!(full_moment(&t, false), "quarta, 29 de dezembro de 2021, 23:05");
    }

    #[test]
    fn days_follow_the_device_zone() {
        // 02:30 UTC on 10 Dec is still 9 Dec at GMT-3: "Ontem" there, "Hoje" in UTC and Tokyo
        let at = "2026-12-10T02:30:00Z";
        let brt = FixedOffset::west_opt(3 * 3600).unwrap();
        let utc = FixedOffset::east_opt(0).unwrap();
        let tokyo = FixedOffset::east_opt(9 * 3600).unwrap();
        assert_eq!(day_in(at, &brt), Some(d(2026, 12, 9)));
        assert_eq!(pill_label(day_in(at, &brt).unwrap(), d(2026, 12, 10), false), "Ontem");
        assert_eq!(day_in(at, &utc), Some(d(2026, 12, 10)));
        assert_eq!(day_in(at, &tokyo), Some(d(2026, 12, 10)));
        // an offset in the string itself is read, not assumed
        assert_eq!(day_in("2026-12-09T23:30:00-03:00", &tokyo), Some(d(2026, 12, 10)));
        assert_eq!(day_in("not a time", &utc), None);
    }

    #[test]
    fn the_top_rows_day() {
        let rows = [(-300.0, d(2026, 12, 7)), (-40.0, d(2026, 12, 8)), (10.0, d(2026, 12, 8)), (200.0, d(2026, 12, 10))];
        // the row that starts above the pill's line and runs under it
        assert_eq!(top_day(&rows, 20.0), Some(d(2026, 12, 8)));
        assert_eq!(top_day(&rows, -100.0), Some(d(2026, 12, 7)));
        assert_eq!(top_day(&rows, 250.0), Some(d(2026, 12, 10)));
        // the list's top is above its first row (the older line, a thread's origin): the first row's day
        assert_eq!(top_day(&rows, -400.0), Some(d(2026, 12, 7)));
        assert_eq!(top_day(&[], 0.0), None);
    }

    #[test]
    fn fade_timing() {
        // fades in over FADE_IN, holds 5 s after the last scroll, fades out over FADE_OUT
        assert_eq!(opacity(0.0, 0.0, true), 0.0);
        assert!((opacity(FADE_IN / 2.0, 0.0, true) - 0.5).abs() < 1e-4);
        assert_eq!(opacity(1.0, 0.0, true), 1.0);
        assert_eq!(opacity(10.0, 4.99, true), 1.0);
        assert_eq!(opacity(10.0, HOLD, true), 1.0);
        let mid = opacity(10.0, HOLD + FADE_OUT / 2.0, true);
        assert!(mid > 0.0 && mid < 1.0, "{mid}");
        assert_eq!(opacity(10.0, HOLD + FADE_OUT, true), 0.0);
        assert_eq!(opacity(10.0, 60.0, true), 0.0);
        // reduced motion: at once, both ways
        assert_eq!(opacity(0.0, 0.0, false), 1.0);
        assert_eq!(opacity(10.0, HOLD - 0.01, false), 1.0);
        assert_eq!(opacity(10.0, HOLD + 0.01, false), 0.0);
    }

    #[test]
    fn the_pill_holds_while_scrolling_and_goes_after() {
        let t0 = Instant::now();
        let at = |s: f32| t0 + Duration::from_secs_f32(s);
        let mut pill = Pill::default();
        assert_eq!(pill.opacity(t0, true), 0.0, "hidden until a scroll");
        assert_eq!(pill.next_frame(t0, true), None);
        pill.scrolled(t0, true);
        assert_eq!(pill.next_frame(t0, true), Some(Duration::ZERO), "fading in");
        assert_eq!(pill.opacity(at(1.0), true), 1.0);
        // still scrolling at 3 s: the 5 s count from there
        pill.scrolled(at(3.0), true);
        assert_eq!(pill.opacity(at(7.9), true), 1.0);
        let wake = pill.next_frame(at(4.0), true).unwrap();
        assert!((wake.as_secs_f32() - 4.0).abs() < 1e-3, "{wake:?}");
        assert!(pill.opacity(at(8.2), true) < 1.0);
        assert_eq!(pill.opacity(at(8.0 + FADE_OUT + 0.01), true), 0.0);
        assert_eq!(pill.next_frame(at(9.0), true), None);
        // a scroll during the fade out brings it back from where it was, not from 0
        let mut pill = Pill::default();
        pill.scrolled(t0, true);
        let fading = at(HOLD + FADE_OUT / 2.0);
        let before = pill.opacity(fading, true);
        pill.scrolled(fading, true);
        let after = pill.opacity(fading, true);
        assert!((after - before).abs() < 0.02, "{before} → {after}");
        assert_eq!(pill.opacity(fading + Duration::from_secs_f32(FADE_IN), true), 1.0);
    }

    #[test]
    fn short_dates_as_the_browsers() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        assert_eq!((short_label(d, false).as_str(), short_label(d, true).as_str()), ("sáb., 19 de dez.", "Sat, Dec 19"));
        assert_eq!((year_label(d, false).as_str(), year_label(d, true).as_str()), ("19 de dez. de 2026", "Dec 19, 2026"));
    }
}
