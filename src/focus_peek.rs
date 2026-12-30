//! Over the composer while a pane hides the chat (a file or an app expanded), what came back after you wrote, in one
//! quiet line (web features/room-shell/FocusPeek.svelte): the newest message of the thread since the pane opened (who
//! and its start), a ✻ turning while an agent still works, or only who works ("claude de Ana está trabalhando nisso").
//! Your own message shows as sent (✓) for 4 s; one that did not go says "Não enviada" until you see it in the chat. A
//! click puts the chat back. A `rounded-full` pill on `background` with a border and a soft shadow, 14 px muted, its
//! author 500 in the foreground, at most 720 wide, centred over the composer.

use crate::App;
use crate::api::Message;
use crate::ds;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use egui::{Rect, Sense, Ui, pos2, vec2};
use std::time::{Duration, Instant};

/// Your own message's receipt (Valls: 4 s).
const SENT_FOR: Duration = Duration::from_secs(4);

/// The line's parts.
#[derive(Debug, PartialEq, Clone)]
pub struct Line {
    pub who: String,
    pub text: String,
    pub failed: bool,
    pub working: bool,
    pub sent: bool,
}

/// While a pane is expanded: since when (ms), and your message already shown as sent.
#[derive(Default)]
pub struct Peek {
    pub key: Option<(String, String)>,
    pub since: i64,
    /// Your newest message and when the line first showed it.
    pub mine: Option<(i64, Instant)>,
}

/// A message's start, on one line (its text, or its first file's name).
pub fn snippet(text: &str, file: Option<&str>) -> String {
    let t = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() { file.unwrap_or("").to_string() } else { t }
}

/// FocusPeek's `line`: a failed send first; else the newest message (yours shown as sent until `sent_over`); else who
/// works.
pub fn line(failed: Option<String>, reply: Option<(String, String, bool)>, sent_over: bool, workers: &[String]) -> Option<Line> {
    if let Some(text) = failed {
        return Some(Line { who: tr("Não enviada").into(), text, failed: true, working: false, sent: false });
    }
    if let Some((who, text, mine)) = reply.filter(|(_, _, mine)| !(*mine && sent_over)) {
        return Some(Line { who, text, failed: false, working: !mine && !workers.is_empty(), sent: mine });
    }
    (!workers.is_empty()).then(|| Line {
        who: workers.join(", "),
        text: tr(if workers.len() == 1 { "está trabalhando nisso" } else { "estão trabalhando nisso" }).into(),
        failed: false,
        working: true,
        sent: false,
    })
}

impl App {
    /// The line over the floating composer, its bottom at `above`'s; the box it took, when it shows.
    pub(crate) fn focus_peek(&mut self, ui: &mut Ui, above: Rect) -> Option<Rect> {
        let room = self.room.clone()?;
        // the thread the floating composer writes to: under the room's doc, main (web composerThread)
        let thread = self.composer_thread();
        let key = (room.room_id.clone(), thread.clone());
        let now = crate::live_ui::now_ms();
        if self.peek.key.as_ref() != Some(&key) {
            // only what arrived since the pane opened
            self.peek = Peek { key: Some(key), since: now, mine: None };
        }
        let me = self.me_email();
        let reply: Option<&Message> = room
            .messages
            .iter()
            .filter(|m| m.epic_id.as_deref().unwrap_or("main") == thread)
            .filter(|m| crate::live_ui::ts(m) > self.peek.since && (!m.text.trim().is_empty() || !m.files.is_empty()))
            .last();
        let mine = reply.is_some_and(|m| !m.by_agent && crate::person(&m.from).1 == me);
        let sent_over = match (reply, mine, self.peek.mine) {
            (Some(m), true, Some((id, at))) if id == m.id => at.elapsed() >= SENT_FOR,
            (Some(m), true, _) => {
                self.peek.mine = Some((m.id, Instant::now()));
                false
            }
            _ => false,
        };
        if mine && !sent_over {
            ui.ctx().request_repaint_after(SENT_FOR);
        }
        let who = |m: &Message| {
            if m.from == "@vibe" {
                crate::api::CHAT_NAME.to_string()
            } else if m.by_agent {
                let (name, _) = crate::person(&m.from);
                let base = m.via.clone().unwrap_or_else(|| crate::agent_base(m.from_agent.as_deref().unwrap_or_default()).to_string());
                format!("{base} de {name}")
            } else if mine {
                tr("Você").to_string()
            } else {
                crate::person(&m.from).0
            }
        };
        let reply = reply.map(|m| (who(m), snippet(&m.text, m.files.first().and_then(|f| f["name"].as_str())), mine));
        let failed = self.outbox.thread(&room.room_id, &thread).find(|i| i.status == crate::outbox::Status::Failed).map(|i| snippet(&i.text, None));
        let workers: Vec<String> = crate::live_ui::workers(&room, &thread).into_iter().map(|w| w.label).collect();
        let line = line(failed, reply, sent_over, &workers)?;
        // the pill: px-3.5 py-1.5, gap-2, 14 px
        let c = ds::colors(ui.ctx());
        let max_w = above.width().min(720.0);
        let font = ds::body(ds::weight::REGULAR);
        let who_g = ui.painter().layout_no_wrap(line.who.clone(), ds::body(ds::weight::MEDIUM), c.foreground);
        let lead = if line.failed || line.working { 14.0 + 8.0 } else { 0.0 };
        let tail = if line.sent { 8.0 + 10.0 } else { 0.0 };
        let room_for_text = (max_w - 28.0 - lead - who_g.size().x - 8.0 - tail).max(24.0);
        let mut job = egui::text::LayoutJob::simple_singleline(line.text.clone(), font, c.muted_foreground);
        job.wrap = egui::text::TextWrapping::truncate_at_width(room_for_text);
        let text_g = ui.painter().layout_job(job);
        let w = 28.0 + lead + who_g.size().x + 8.0 + text_g.size().x + tail;
        let pill = Rect::from_min_size(pos2(above.center().x - w / 2.0, above.max.y - 8.0 - 32.0), vec2(w, 32.0));
        let resp = ui.interact(pill, egui::Id::new("focus_peek"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        self.hits.insert("focus_peek".into(), pill);
        let painter = ui.painter();
        // shadow-[0_2px_10px_-4px_rgb(0_0_0/0.12)]
        crate::ds::elevation::paint_outer(painter, pill, crate::ds::radius::FULL, &[crate::ds::elevation::css(2.0, 10.0, -4.0, 0.12)]);
        painter.rect(pill, crate::ds::radius::FULL, c.background, egui::Stroke::new(1.0, c.border), egui::StrokeKind::Inside);
        let mut x = pill.left() + 14.0;
        let cy = pill.center().y;
        if line.failed {
            icons::paint(painter, Rect::from_center_size(pos2(x + 7.0, cy), vec2(14.0, 14.0)), Icon::CircleAlert, 14.0, c.destructive);
            x += 22.0;
        } else if line.working {
            // the ✻ turning (animate-spin), still with reduced motion
            let still = ds::motion::reduce_motion();
            let turn = if still { 0.0 } else { ds::motion::star_turn(ui.input(|i| i.time)) * std::f32::consts::TAU };
            let g = painter.layout_no_wrap("✻".into(), ds::body(ds::weight::REGULAR), c.agent_claude_text);
            let at = pos2(x + 7.0, cy) - g.size() / 2.0;
            painter.add(egui::epaint::TextShape::new(at, g, c.agent_claude_text).with_angle_and_anchor(turn, egui::Align2::CENTER_CENTER));
            if !still {
                ds::motion::loop_frame(ui.ctx());
            }
            x += 22.0;
        }
        let text_c = if resp.hovered() { c.foreground } else { c.muted_foreground };
        painter.galley(pos2(x, cy - who_g.size().y / 2.0), who_g.clone(), c.foreground);
        x += who_g.size().x + 8.0;
        painter.galley_with_override_text_color(pos2(x, cy - text_g.size().y / 2.0), text_g.clone(), text_c);
        x += text_g.size().x + 8.0;
        if line.sent {
            painter.text(pos2(x, cy), egui::Align2::LEFT_CENTER, "✓", ds::font(crate::ds::text::XS.size, ds::weight::REGULAR), text_c);
        }
        if resp.clicked() {
            // the chat back: the pane leaves full screen
            self.nav.full = false;
        }
        Some(pill)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_says_what_came_back() {
        assert_eq!(line(None, None, false, &[]), None, "nothing since the pane opened");
        let l = line(None, Some(("Bia".into(), "Pronto".into(), false)), false, &["claude de Ana".into()]).unwrap();
        assert!(l.working && !l.sent && l.who == "Bia", "a reply while an agent works spins beside it");
        let mine = line(None, Some(("Você".into(), "oi".into(), true)), false, &[]).unwrap();
        assert!(mine.sent && !mine.working);
        assert_eq!(line(None, Some(("Você".into(), "oi".into(), true)), true, &[]), None, "your receipt goes after 4 s");
        let w = line(None, Some(("Você".into(), "oi".into(), true)), true, &["a".into(), "b".into()]).unwrap();
        assert_eq!((w.who.as_str(), w.working), ("a, b", true), "then who works");
        assert!(line(Some("oi".into()), None, false, &[]).unwrap().failed, "a send that failed first");
    }

    #[test]
    fn a_snippet_is_one_line() {
        assert_eq!(snippet("  a\n\nb  c ", None), "a b c");
        assert_eq!(snippet("", Some("foto.png")), "foto.png");
    }
}
