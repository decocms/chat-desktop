//! The line over the composer while a pane hides the chat (web room-shell/FocusPeek.svelte; Expand of the doc, a file
//! or an app): a message that did not go, yours on its way and then sent (4 s), the newest answer, else who works. Only
//! what came since the chat was hidden; a click shows the chat of that thread, where a failed one has "Tentar de novo".

use crate::api::{Message, Room};
use crate::ds::{self, radius, weight};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::outbox::{Item, Status};
use crate::theme::Palette;
use crate::{App, View, agent_base, arrive, live_ui, person};
use egui::{Color32, Frame, Sense, Stroke, Vec2, pos2, vec2};
use std::time::{Duration, Instant};

/// How long your own message shows as sent.
const SENT: Duration = Duration::from_secs(4);

/// Since when the chat is hidden, and your newest message since then with when it was first seen here.
pub struct Peek {
    since: i64,
    mine: Option<(i64, Instant)>,
}

impl Default for Peek {
    fn default() -> Self {
        Peek { since: live_ui::now_ms(), mine: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Failed,
    Sending,
    Sent,
    /// Someone's answer; an agent that still works turns beside it.
    Reply { working: bool },
    Working,
}

#[derive(Debug, PartialEq)]
struct Line {
    kind: Kind,
    who: String,
    text: String,
}

/// One line of a message: its text, else its first file's name.
fn snippet(text: &str, files: &[serde_json::Value]) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() { files.first().and_then(|f| f["name"].as_str()).unwrap_or("").to_string() } else { line }
}

impl Peek {
    fn line<'a>(&mut self, room: &Room, thread: &str, me: &str, unsent: impl Iterator<Item = &'a Item>, now: Instant) -> Option<Line> {
        let unsent: Vec<&Item> = unsent.collect();
        if let Some(i) = unsent.iter().find(|i| i.status == Status::Failed) {
            return Some(Line { kind: Kind::Failed, who: tr("Não enviada").into(), text: snippet(&i.text, &i.files) });
        }
        if let Some(i) = unsent.last() {
            return Some(Line { kind: Kind::Sending, who: tr("Você").into(), text: snippet(&i.text, &i.files) });
        }
        let new = |m: &&Message| {
            m.epic_id.as_deref().unwrap_or("main") == thread && !m.deleted && live_ui::ts(m) > self.since && !snippet(&m.text, &m.files).is_empty()
        };
        let last = room.messages.iter().rev().find(new);
        let workers = live_ui::workers(room, thread);
        if let Some(m) = last {
            let (from, email) = person(&m.from);
            let text = snippet(&m.text, &m.files);
            // your agents write with your email: theirs is an answer, not your message
            if email != me || m.by_agent {
                let name = room.live.as_ref().map_or(from, |l| l.name(&email));
                let via = || m.via.clone().unwrap_or_else(|| agent_base(m.from_agent.as_deref().unwrap_or("")).to_string());
                let who = if m.by_agent { trf("{via} de {who}", &[("via", &via()), ("who", &name)]) } else { name };
                return Some(Line { kind: Kind::Reply { working: !workers.is_empty() }, who, text });
            }
            let seen = match self.mine {
                Some((id, at)) if id == m.id => at,
                _ => self.mine.insert((m.id, now)).1,
            };
            if now.duration_since(seen) < SENT {
                return Some(Line { kind: Kind::Sent, who: tr("Você").into(), text });
            }
        }
        let text = tr(if workers.len() == 1 { "está trabalhando nisso" } else { "estão trabalhando nisso" });
        (!workers.is_empty()).then(|| Line { kind: Kind::Working, who: workers.iter().map(|w| w.label.as_str()).collect::<Vec<_>>().join(", "), text: text.into() })
    }
}

impl App {
    /// The line, centred over the composer already drawn at the foot of `ui`; nothing when there is nothing to say.
    pub(crate) fn focus_peek(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let (me, thread) = (self.me_email(), self.composer_thread().to_string());
        let mut peek = self.peek.take().unwrap_or_default();
        let line = self.room.as_ref().and_then(|r| peek.line(r, &thread, &me, self.outbox.thread(&r.room_id, &thread), Instant::now()));
        self.peek = Some(peek);
        let Some(line) = line else { return };
        let mut open = false;
        egui::Panel::bottom("focus_peek").exact_size(32.0).frame(Frame::new().fill(p.background)).show_separator_line(false).show(ui, |ui| {
            let full = ui.max_rect();
            let one = |ui: &egui::Ui, t: &str, w: u16, c: Color32, max: f32| {
                let mut job = egui::text::LayoutJob::simple_singleline(t.into(), ds::body(w), c);
                job.wrap = egui::text::TextWrapping::truncate_at_width(max);
                ui.fonts_mut(|f| f.layout_job(job))
            };
            // px-3.5 gap-2, the mark (14 px) before the words, ✓ after them; max-w-[720px]
            let (pad, gap, mark) = (14.0, 8.0, 14.0);
            let working = matches!(line.kind, Kind::Working | Kind::Reply { working: true });
            let lead = if working || line.kind == Kind::Failed { mark + gap } else { 0.0 };
            let tail = if line.kind == Kind::Sent { gap + mark } else { 0.0 };
            let max = full.width().min(720.0) - 2.0 * pad - lead - tail - gap;
            let fade = if line.kind == Kind::Sending { arrive::SENDING_OPACITY } else { 1.0 };
            let who = one(ui, &line.who, weight::MEDIUM, p.foreground.gamma_multiply(fade), max * 0.5);
            let text = one(ui, &line.text, weight::REGULAR, p.muted_fg.gamma_multiply(fade), (max - who.size().x).max(0.0));
            let w = 2.0 * pad + lead + who.size().x + gap + text.size().x + tail;
            let r = egui::Rect::from_center_size(full.center(), vec2(w, 32.0));
            let resp = ui.interact(r, egui::Id::new("focus_peek"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{} {}", line.who, line.text)));
            self.hits.insert(if line.kind == Kind::Failed { "peek_failed" } else { "peek" }.into(), r);
            let fill = if resp.hovered() { p.accent } else { p.background };
            ui.painter().rect(r.shrink(0.5), radius::XL * 2.0, fill, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
            let (mut x, y) = (r.left() + pad, r.center().y);
            let at = egui::Rect::from_center_size(pos2(x + mark / 2.0, y), Vec2::splat(mark));
            if line.kind == Kind::Failed {
                icons::paint(ui.painter(), at, Icon::CircleAlert, mark, p.destructive);
            } else if working && live_ui::spin_mark(ui.painter(), at.center(), mark, "✻", p.claude_name, ui.input(|i| i.time)) {
                ui.ctx().request_repaint();
            }
            x += lead;
            for g in [who, text] {
                let w = g.size().x;
                ui.painter().galley(pos2(x, y - g.size().y / 2.0), g, p.foreground);
                x += w + gap;
            }
            if line.kind == Kind::Sent {
                icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(x + mark / 2.0, y), Vec2::splat(mark)), Icon::Check, mark, p.muted_fg);
                ui.ctx().request_repaint_after(Duration::from_millis(200)); // it goes after SENT
            }
            open = resp.clicked();
        });
        if open {
            (self.nav.full, self.doc.expanded) = (false, false);
            self.go(if thread == "main" { View::Main } else { View::Epic(thread) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn room(messages: serde_json::Value) -> Room {
        serde_json::from_value(json!({"room_id": "r", "title": "Sala", "doc": "", "epics": [], "messages": messages})).unwrap()
    }

    fn msg(id: i64, from: &str, agent: bool, epic: Option<&str>, text: &str, ago_s: i64) -> serde_json::Value {
        let at = (chrono::Utc::now() - chrono::Duration::seconds(ago_s)).to_rfc3339();
        json!({"id": id, "at": at, "from": from, "by_agent": agent, "from_agent": agent.then_some("claude"), "epic_id": epic, "text": text})
    }

    fn say(p: &mut Peek, r: &Room, thread: &str, unsent: &[Item], now: Instant) -> Option<(Kind, String)> {
        p.line(r, thread, "ana@x.test", unsent.iter(), now).map(|l| (l.kind, l.text))
    }

    #[test]
    fn the_line_says_what_became_of_your_message() {
        let now = Instant::now();
        let mut p = Peek { since: live_ui::now_ms() - 60_000, mine: None };
        let mut item = Item::new("e1", "muda\no título", vec![], None);
        let r = room(json!([msg(1, "Ana <ana@x.test>", false, Some("e1"), "antiga", 3600)]));
        assert_eq!(say(&mut p, &r, "e1", &[], now), None, "what came before the chat was hidden is not news");
        assert_eq!(say(&mut p, &r, "e1", &[item.clone()], now), Some((Kind::Sending, "muda o título".into())));
        item.status = Status::Failed;
        assert_eq!(say(&mut p, &r, "e1", &[item], now), Some((Kind::Failed, "muda o título".into())));
        // sent: 4 s, then the line goes
        let r = room(json!([msg(2, "Ana <ana@x.test>", false, Some("e1"), "muda o título", 5)]));
        assert_eq!(say(&mut p, &r, "e1", &[], now), Some((Kind::Sent, "muda o título".into())));
        assert_eq!(say(&mut p, &r, "e1", &[], now + SENT), None);
        assert_eq!(say(&mut p, &r, "main", &[], now), None, "another thread's");
        // your own agent's answer is an answer, though it writes with your email
        let r = room(json!([msg(3, "Ana <ana@x.test>", true, Some("e1"), "feito", 1)]));
        assert_eq!(say(&mut p, &r, "e1", &[], now + SENT), Some((Kind::Reply { working: false }, "feito".into())));
    }
}
