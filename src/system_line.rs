//! A row of system lines (web SystemLine.svelte): who joined, whose agent listens, @vibe's reminders and deploys, as one
//! centred line with the time span and the faces of the agents it woke. A hover, or a click that keeps it open,
//! shows each line, when, and for a reminder how each agent's run ended. One presence line that woke nobody is plain
//! text. What it says is in notices.rs.

use crate::api::Message;
use crate::ds::{self, tooltip::DsTooltip};
use crate::i18n::{english, tr, trf};
use crate::icons::{self, Icon};
use crate::live::{Ack, Extra};
use crate::live_ui::{self, Footer, Work};
use crate::md::{self, semibold};
use crate::notices::{self, Ink, System};
use crate::probe::Hits;
use crate::theme::{self, Palette};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Color32, CursorIcon, FontId, Rect, Sense, Vec2, pos2, vec2};

/// The wait before a hover opens it, and after the pointer left both the line and the popover (SystemLine.svelte).
const OPEN_DELAY: f64 = 0.15;
const CLOSE_DELAY: f64 = 0.18;

/// The message body's 14/20, not the web's text-xs (Rafael: at 12 px it read as small print).
const SIZE: f32 = 14.0;

/// Cut words with less than this beside the time take the time's place too.
const WORDS_MIN: f32 = 200.0;

/// What keeps the line a detail of the conversation at that size: the muted text at 80 %, a step paler than the chat's
/// other muted lines (Rafael: at full strength it read too strong). The pointer brings it to the foreground.
fn pale(p: &Palette) -> Color32 {
    p.muted_fg.gamma_multiply(0.8)
}

/// The popover's state: a hover opens it and leaving closes it; a click keeps it open until the next one.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Pop {
    open: bool,
    pinned: bool,
    inside: bool,
    opens_at: Option<f64>,
    closes_at: Option<f64>,
    rect: Option<Rect>,
}

impl Pop {
    /// One frame: the pointer is on the line or the popover (`on`), `clicked` the line, pressed elsewhere or Esc (`out`).
    fn step(&mut self, on: bool, clicked: bool, out: bool, now: f64) {
        if on && !self.inside {
            self.closes_at = None;
            self.opens_at = (!self.open).then_some(now + OPEN_DELAY);
        } else if !on && self.inside {
            self.opens_at = None;
            self.closes_at = (self.open && !self.pinned).then_some(now + CLOSE_DELAY);
        }
        self.inside = on;
        if clicked {
            let keep = !(self.open && self.pinned);
            (self.open, self.pinned, self.opens_at, self.closes_at) = (keep, keep, None, None);
        } else if out {
            (self.open, self.pinned, self.opens_at, self.closes_at) = (false, false, None, None);
        }
        if self.opens_at.is_some_and(|t| now >= t) {
            (self.open, self.opens_at) = (true, None);
        }
        if self.closes_at.is_some_and(|t| now >= t) {
            (self.open, self.closes_at) = (false, None);
        }
    }
}

/// "14:01", or "14:01–15:20" when the row's first and last line differ.
fn span(lines: &[&Message]) -> String {
    let (a, b) = (hhmm(lines[0]), hhmm(lines[lines.len() - 1]));
    if a == b { b } else { format!("{a}–{b}") }
}

fn hhmm(m: &Message) -> String {
    crate::local_time(&m.at).map(|t| t.format("%H:%M").to_string()).unwrap_or_default()
}

/// The names as the language lists them (`Intl.ListFormat`): "A, B e C", "A, B, and C".
fn listed(names: &[String], en: bool) -> String {
    match names {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} {} {b}", if en { "and" } else { "e" }),
        [most @ .., last] => format!("{}{} {last}", most.join(", "), if en { ", and" } else { " e" }),
    }
}

/// How an agent's run of a reminder ended, in a word.
fn run_word(w: Work) -> &'static str {
    match w {
        Work::Done => tr("fez"),
        Work::Idle => tr("parou"),
        Work::Doing => tr("fazendo"),
        Work::Blocked => tr("espera você"),
        Work::Waiting => tr("aguardando"),
    }
}

/// The words on one line, at most `w` wide: the name medium in the foreground, "×N" medium, 4 px after what it counts.
/// With counts after them, the people's names (or the line that repeats) are cut first, down to NAMES of the width, so
/// that what happened and how many times stays; whatever is still over is cut at the end.
fn words(ui: &egui::Ui, parts: &[(String, Ink)], color: Color32, name: Color32, w: f32) -> std::sync::Arc<egui::Galley> {
    const NAMES: f32 = 0.4;
    let w = w.max(0.0);
    let lay = |parts: &[(String, Ink)], w: f32| {
        let mut job = LayoutJob::default();
        for (text, ink) in parts {
            let (font, color, lead) = match ink {
                Ink::Line => (FontId::proportional(SIZE), color, 0.0),
                Ink::Name => (semibold(SIZE), name, 0.0),
                Ink::Times => (semibold(SIZE), color, 4.0),
            };
            job.append(text, lead, TextFormat::simple(font, color));
        }
        job.wrap = TextWrapping::truncate_at_width(w);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let whole = lay(parts, w);
    let counted = parts.iter().any(|(_, ink)| *ink == Ink::Times);
    let Some(gives) = parts.iter().position(|(_, ink)| *ink == Ink::Line).filter(|_| whole.elided && counted) else { return whole };
    let around = lay(&parts[..gives], f32::INFINITY).size().x + lay(&parts[gives + 1..], f32::INFINITY).size().x;
    let cut = lay(&parts[gives..=gives], (w - around).max(w * NAMES));
    let mut parts = parts.to_vec();
    parts[gives].0 = cut.rows.iter().flat_map(|r| r.glyphs.iter()).map(|g| g.chr).collect();
    lay(&parts, w)
}

/// What a row of system lines shows beside its text.
pub struct Row<'a> {
    pub lines: &'a [&'a Message],
    pub footer: Footer,
    pub works: &'a [(Ack, Work, Vec<String>)],
    pub live: Option<&'a Extra>,
}

/// The row, `w` wide, its space above included by the caller. A link clicked in the popover goes to `md::click`.
pub fn show(ui: &mut egui::Ui, row: &Row, w: f32, p: &Palette, hits: &mut Hits) {
    let lines = row.lines;
    let first = lines[0];
    let summary = notices::system_summary(lines);
    let kinds: Vec<System> = lines.iter().map(|m| notices::system_parts(m).1).collect();
    let icons: Vec<Icon> = [(System::Reminder, Icon::Bell), (System::Deploy, Icon::Rocket)].into_iter().filter(|(k, _)| kinds.contains(k)).map(|k| k.1).collect();
    let faces = row.footer.system_faces();
    let time = span(lines);
    let fg = pale(p);
    let key = format!("system_line_{}", first.id);
    if lines.len() == 1 && icons.is_empty() && faces.is_empty() {
        // plain text, wrapped in the middle: px-3 py-1
        let mut job = LayoutJob::simple(format!("{} {time}", first.text), FontId::proportional(SIZE), fg, w - 24.0);
        job.halign = egui::Align::Center;
        job.sections[0].format.line_height = Some(20.0);
        let g = ui.fonts_mut(|f| f.layout_job(job));
        let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 8.0), Sense::hover());
        let at = pos2(r.center().x, r.top() + 4.0 + ds::half_leading(&g));
        hits.insert(key, g.rect.translate(at.to_vec2()));
        ui.painter().galley(at, g, fg);
        return;
    }
    let (r, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
    // gap-1.5 between the icons, the words, the time and the faces, px-1.5 around them
    let mut time_w = 6.0 + ui.painter().layout_no_wrap(time.clone(), FontId::proportional(SIZE), fg).size().x;
    let others = icons.len() as f32 * 20.0 + if faces.is_empty() { 0.0 } else { 6.0 + live_ui::stack_width(faces.len()) };
    let whole = w - 24.0 - 12.0 - others;
    let mut g = words(ui, &summary, fg, p.foreground, whole - time_w);
    if g.elided && whole - time_w < WORDS_MIN {
        // a narrow chat: who and what over when, which the popover has for each line
        time_w = 0.0;
        g = words(ui, &summary, fg, p.foreground, whole);
    }
    let (rest, room, words_w) = (others + time_w, whole - time_w, g.size().x);
    let button = Rect::from_center_size(r.center(), vec2(words_w + rest + 12.0, 24.0));
    let id = egui::Id::new(("system_line", first.id));
    let resp = ui.interact(button, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let state = id.with("pop");
    let mut pop = ui.data(|d| d.get_temp::<Pop>(state)).unwrap_or_default();
    let in_pop = pop.rect.is_some_and(|r| ui.ctx().pointer_hover_pos().is_some_and(|q| r.expand(4.0).contains(q)));
    let now = ui.input(|i| i.time);
    pop.step(resp.hovered() || in_pop, resp.clicked(), false, now);
    if pop.opens_at.is_some() || pop.closes_at.is_some() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
    }
    let on = resp.hovered() || pop.open;
    let (ink, under) = if on { (p.foreground, theme::mix(p.background, p.accent, 0.55)) } else { (fg, p.background) };
    if on {
        ui.painter().rect_filled(button, 10.0, under);
    }
    let (mut x, y) = (button.left() + 6.0, button.center().y);
    for icon in icons {
        icons::paint(ui.painter(), Rect::from_center_size(pos2(x + 7.0, y), Vec2::splat(14.0)), icon, 14.0, ink);
        x += 20.0;
    }
    let g = words(ui, &summary, ink, p.foreground, room);
    ui.painter().galley(pos2(x, y - g.size().y / 2.0), g, ink);
    x += words_w;
    if time_w > 0.0 {
        let g = ui.painter().layout_no_wrap(time, FontId::proportional(SIZE), ink);
        ui.painter().galley(pos2(x + 6.0, y - g.size().y / 2.0), g, ink);
    }
    live_ui::stack(ui, pos2(x + time_w + 6.0, y), &faces, under, p);
    hits.insert(key, button);
    hits.insert("system_line".into(), button); // the last one drawn, for the probe
    pop.rect = None;
    if pop.open {
        let shown = ds::popover::Popover::new(id.with("events"), button).width(Some(448.0)).pad(Vec2::ZERO).show(ui.ctx(), |ui| events(ui, row, &kinds, p));
        pop.rect = Some(shown.rect);
        hits.insert("system_popover".into(), shown.rect);
        if shown.dismissed {
            pop.step(false, false, true, now);
        }
    }
    ui.data_mut(|d| d.insert_temp(state, pop));
}

/// The popover's list: each line on 28 px, then who saw them.
fn events(ui: &mut egui::Ui, row: &Row, kinds: &[System], p: &Palette) {
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let w = ui.available_width();
    ui.set_width(w);
    egui::ScrollArea::vertical().id_salt("system_events").max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
        ui.add_space(6.0);
        for (m, kind) in row.lines.iter().zip(kinds) {
            event(ui, row, m, *kind, w, p);
        }
        ui.add_space(6.0);
    });
    let names = row.live.map(|l| row.footer.seen_by(l)).unwrap_or_default();
    if !names.is_empty() {
        let (line, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
        ui.painter().rect_filled(line, 0.0, p.border);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_width(w - 24.0);
            ui.label(egui::RichText::new(trf("Visto por {names}", &[("names", &listed(&names, english()))])).size(SIZE).line_height(Some(20.0)).color(pale(p)));
        });
    }
}

fn event(ui: &mut egui::Ui, row: &Row, m: &Message, kind: System, w: f32, p: &Palette) {
    let (r, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
    let (left, y) = (r.left() + 12.0, r.center().y);
    let (font, fg) = (FontId::proportional(SIZE), pale(p));
    if let Some(icon) = match kind {
        System::Reminder => Some(Icon::Bell),
        System::Deploy => Some(Icon::Rocket),
        _ => None,
    } {
        icons::paint(ui.painter(), Rect::from_center_size(pos2(left + 7.0, y), Vec2::splat(14.0)), icon, 14.0, fg);
    }
    // from the right: the time, the agents' runs, the deploy's link; the words take what is left
    let mut right = r.right() - 12.0;
    let g = ui.painter().layout_no_wrap(hhmm(m), font.clone(), fg);
    right -= g.size().x;
    ui.painter().galley(pos2(right, y - g.size().y / 2.0), g, fg);
    if let (System::Reminder, Some(live)) = (kind, row.live) {
        for (i, (ack, work, _)) in row.works.iter().filter(|(a, ..)| a.msg_id == m.id).enumerate().collect::<Vec<_>>().into_iter().rev() {
            let g = ui.painter().layout_no_wrap(run_word(*work).into(), font.clone(), fg);
            right -= 8.0 + g.size().x;
            ui.painter().galley(pos2(right, y - g.size().y / 2.0), g.clone(), fg);
            right -= 20.0;
            live_ui::stack(ui, pos2(right, y), &[(ack.email.clone(), Some(ack.kind.clone().unwrap_or_else(|| ack.who.clone())))], p.popover, p);
            let at = Rect::from_min_max(pos2(right, r.top()), pos2(right + 20.0 + g.size().x, r.bottom()));
            ui.interact(at, egui::Id::new(("system_run", m.id, i)), Sense::hover()).ds_tooltip(live_ui::agent_signature(&ack.name, &ack.who, &ack.email, live));
        }
    }
    if let Some((label, url)) = notices::deploy(m).and_then(|d| d.link) {
        let host = || reqwest::Url::parse(&url).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default();
        let mut job = LayoutJob::simple_singleline(if label.is_empty() { host() } else { label }, font, p.foreground);
        job.wrap = TextWrapping::truncate_at_width(112.0);
        let g = ui.fonts_mut(|f| f.layout_job(job));
        right -= 8.0 + g.size().x;
        let at = Rect::from_min_size(pos2(right, y - g.size().y / 2.0), g.size());
        let link = ui.interact(at, egui::Id::new(("system_link", m.id)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        ui.painter().galley(at.min, g, p.foreground);
        let ink = if link.hovered() { p.foreground } else { p.foreground.gamma_multiply(0.4) };
        ui.painter().hline(at.x_range(), at.bottom() + 1.0, egui::Stroke::new(1.0, ink));
        if link.clicked() {
            md::click(url);
        }
    }
    let x = left + 14.0 + 8.0;
    let g = words(ui, &notices::system_text(m), fg, p.foreground, right - 8.0 - x);
    let at = Rect::from_min_size(pos2(x, y - g.size().y / 2.0), g.size());
    ui.painter().galley(at.min, g, fg);
    let body = if kind == System::Reminder { notices::reminder_parts(&m.text).2 } else { String::new() };
    if !body.is_empty() {
        ui.interact(at, egui::Id::new(("system_text", m.id)), Sense::hover()).ds_tooltip(body);
    }
}

/// A moved message's line (web `data-presence-line`): "…", its link "ver mensagem" and the time, centred. The words cut
/// in a narrow chat are whole in their tooltip. True when the link was clicked.
pub fn moved(ui: &mut egui::Ui, m: &Message, w: f32, p: &Palette, hits: &mut Hits) -> bool {
    let (font, fg) = (FontId::proportional(SIZE), pale(p));
    let g = |t: &str, c| ui.painter().layout_no_wrap(t.to_string(), font.clone(), c);
    let (link, time) = (g(tr("ver mensagem"), p.foreground.gamma_multiply(0.8)), g(&hhmm(m), fg));
    // px-1 around the link, a space before the time
    let rest = 4.0 + link.size().x + 4.0 + 3.0 + time.size().x;
    let text = words(ui, &[(m.text.clone(), Ink::Line)], fg, p.foreground, w - 24.0 - rest);
    let (r, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
    let (mut x, y) = (r.center().x - (text.size().x + rest) / 2.0, r.center().y);
    for (i, g) in [text, link, time].into_iter().enumerate() {
        x += [0.0, 4.0, 7.0][i];
        let at = Rect::from_min_size(pos2(x, y - g.size().y / 2.0), g.size());
        x += g.size().x;
        if i != 1 {
            if g.elided {
                ui.interact(at, egui::Id::new(("moved_text", m.id)), Sense::hover()).ds_tooltip(m.text.clone());
            }
            ui.painter().galley(at.min, g, fg);
            continue;
        }
        let resp = ui.interact(at.expand2(vec2(4.0, 2.0)), egui::Id::new(("moved_message", m.id)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        ui.painter().galley_with_override_text_color(at.min, g, if resp.hovered() { p.foreground } else { p.foreground.gamma_multiply(0.8) });
        hits.insert("moved_message".into(), at);
        if resp.clicked() {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hover_opens_after_a_moment_and_a_click_keeps_it() {
        let mut p = Pop::default();
        p.step(true, false, false, 0.0);
        assert!(!p.open, "a pointer passing over opens nothing");
        p.step(true, false, false, 0.16);
        assert!(p.open);
        // out of both: a moment to get back in
        p.step(false, false, false, 0.2);
        p.step(true, false, false, 0.3);
        p.step(true, false, false, 0.9);
        assert!(p.open);
        p.step(false, false, false, 1.0);
        p.step(false, false, false, 1.2);
        assert!(!p.open);
        // a click keeps it open with the pointer away; the next one closes it, and the hover doesn't open it again
        p.step(true, true, false, 2.0);
        p.step(false, false, false, 2.1);
        p.step(false, false, false, 9.0);
        assert!(p.open && p.pinned);
        p.step(true, true, false, 10.0);
        p.step(true, false, false, 11.0);
        assert!(!p.open);
        // Esc, or a press elsewhere
        p.step(true, true, false, 12.0);
        p.step(false, false, true, 12.1);
        assert!(!p.open && !p.pinned);
    }

    #[test]
    fn names_are_listed_as_the_language_does() {
        let n = ["Ana", "Bia", "Caio"].map(String::from);
        assert_eq!((listed(&n, false), listed(&n, true)), ("Ana, Bia e Caio".into(), "Ana, Bia, and Caio".into()));
        assert_eq!((listed(&n[..2], false), listed(&n[..1], true)), ("Ana e Bia".into(), "Ana".into()));
    }

    /// In a narrow chat the names (or the line that repeats) give way first, and the counts stay.
    #[test]
    fn a_long_folded_line_keeps_its_counts() {
        let line = |t: &str| (t.to_string(), Ink::Line);
        let times = |n: u32| (format!("×{n}"), Ink::Times);
        let people = [line("Ana Teste, Bia Teste e mais 3"), line(" · entraram na sala"), times(5)];
        let same = [("diário".to_string(), Ink::Name), line(" · lembrete de Ana Teste da Silva"), times(3)];
        let many = [line("Ana Teste, Bia Teste e mais 3"), line(" · lembretes"), times(2), line(" · começaram a ouvir"), times(4), line(" · entraram na sala"), times(5)];
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 600.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            let at = |parts: &[(String, Ink)], w: f32| {
                let g = words(ui, parts, Color32::BLACK, Color32::BLACK, w);
                assert!(g.size().x <= w + 0.5 && g.rows.len() == 1, "{w}: {}", g.size());
                g.rows[0].text()
            };
            assert_eq!(at(&people, 800.0), "Ana Teste, Bia Teste e mais 3 · entraram na sala×5");
            let t = at(&people, 260.0);
            assert!(t.starts_with("Ana Teste") && t.ends_with("… · entraram na sala×5"), "{t}");
            let t = at(&same, 180.0);
            assert!(t.starts_with("diário · lem") && t.ends_with("…×3"), "{t}");
            // too much for the width: part of the names, then as many counts as fit
            let t = at(&many, 300.0);
            assert!(t.starts_with("Ana Teste") && t.contains("… · lembretes×2 ·") && t.ends_with('…'), "{t}");
            // one line without counts is cut at its end, and no width at all breaks nothing
            assert!(at(&people[..1], 100.0).ends_with('…'));
            words(ui, &many, Color32::BLACK, Color32::BLACK, -10.0);
        });
        out.textures_delta.clear();
    }
}
