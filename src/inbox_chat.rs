//! The Inbox is one conversation, "chat" (Pamela, Dec 2026; the web's decocms/chat#1379, mock chat-inbox-v3). The
//! smart Inbox's room (`si…`, smart_inbox.rs) is drawn as chat's conversation:
//!
//! - its top bar: chat's picture, "chat" and "Seu Inbox · avisos, novidades e resumo · (lock) resumo só seu";
//! - "chat" pinned on top of the sidebar's two tabs, Pra você and DMs (web ChatPinned): chat's picture, a pin, the chat
//!   channel's last line (`ch…`, its /api/me row) and a red dot while a notice there is unread. A click opens the Inbox
//!   (the rail's cube). The channel is not a row of those lists. Opening the Inbox marks the channel read (`POST
//!   /api/books/<ch…>/read`): its notices are copied into the Inbox by the server, and read there;
//! - in the chat, chat's copy of a channel notice (author "ai", `client_id` "chat-notice-<id>", web isChatNotice) has the
//!   pill "Aviso oficial"; chat's other lines there (the summary) have "só você vê" with a lock. A notice and a summary
//!   never share one header (`continues`);
//! - the composer (web SmartComposer): with no agent of yours switched on in the room (your `callable` rows with `on`),
//!   a quiet bar in its place, "Ligue seu agent para conversar aqui", and "Ligar" (the add-agent dialog, as the
//!   sidebar's "Conectar"); with one, the box says "Fale com @nome…". Until the room's agents are read: the composer.
//!
//! The words are in this module's own table (`COPY`, as brief.rs does), not in i18n.rs, so this PR adds no line to that
//! shared table. The pure parts (`is_chat_channel`, `is_notice`, `mark`, `composer_mode`, `pinned`) are tested below.

use crate::api::RoomRef;
use crate::ds::radius;
use crate::icons::{self, Icon};
use crate::theme::Palette;
use crate::{App, Item, Signal};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Color32, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::Value;

/// The chat channel's and the Inbox conversation's name (shared/dm.ts CHANNEL_NAME).
pub const NAME: &str = "chat";
/// The client_id of a chat channel notice copied into the Inbox (shared/dm.ts CHAT_NOTICE_PREFIX).
pub const NOTICE_PREFIX: &str = "chat-notice-";

/// The web's isChatChannelId: "ch" + 20 hex.
pub fn is_chat_channel(id: &str) -> bool {
    crate::chat_channel::is_id(id)
}

/// A copy of a chat channel notice (shared/dm.ts isChatNotice): chat's ("ai", @vibe here) with the notice's client_id.
pub fn is_notice(from: &str, client_id: Option<&str>) -> bool {
    from == "@vibe" && client_id.is_some_and(|c| c.starts_with(NOTICE_PREFIX))
}

/// The pill beside the time of chat's lines in the Inbox (web Message.svelte `chatMark`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// "Aviso oficial": a channel notice copied here.
    Notice,
    /// "só você vê": the summary, and chat's other lines here.
    Private,
}

pub fn mark(room: &str, from: &str, client_id: Option<&str>) -> Option<Mark> {
    if !crate::smart_inbox::is_id(room) || from != "@vibe" {
        return None;
    }
    Some(if is_notice(from, client_id) { Mark::Notice } else { Mark::Private })
}

/// The Inbox's composer (web smart-inbox/agents.ts smartComposer).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Composer {
    /// The room's agents are not read yet: the composer as it is, so nothing jumps.
    Unknown,
    /// No agent of yours on here: the bar with "Ligar" in the composer's place.
    Off,
    /// The composer, "Fale com @name…".
    On(String),
}

/// From the room's agents read (`/api/books/<id>/agents`): your `callable` rows that are on, the listening one first.
pub fn composer_mode(agents: Option<&Value>, me: &str) -> Composer {
    let Some(v) = agents.filter(|v| !v.is_null()) else { return Composer::Unknown };
    let mine: Vec<&Value> = v["callable"].as_array().map(|a| a.iter().filter(|r| r["email"] == me && r["on"] == true).collect()).unwrap_or_default();
    let first = mine.iter().find(|r| r["listening"] == true).or(mine.first());
    match first.and_then(|r| r["name"].as_str()).filter(|n| !n.is_empty()) {
        Some(name) => Composer::On(name.to_string()),
        None => Composer::Off,
    }
}

/// The pinned "chat" row: its line, whether something is new there (the red dot), and its time.
#[derive(Clone, Debug, PartialEq)]
pub struct Pinned {
    pub line: String,
    pub fresh: bool,
    pub at: Option<i64>,
}

/// From the chat channel's row (None: chat never wrote there yet). `selected`: the Inbox is open (read there).
pub fn pinned(channel: Option<&RoomRef>, selected: bool, en: bool) -> Pinned {
    let line = channel.map(|r| r.last_text.trim()).filter(|t| !t.is_empty()).map(String::from).unwrap_or_else(|| say(en, "Seu Inbox · avisos, novidades e resumo").into());
    let fresh = !selected && channel.is_some_and(|r| r.unread.is_some());
    let at = channel.and_then(|r| r.last_activity.parse::<i64>().ok()).filter(|t| *t > 0);
    Pinned { line, fresh, at }
}

/// (pt-BR, English), the web's copy.ts lines for these.
const COPY: &[(&str, &str)] = &[
    ("Seu Inbox · avisos, novidades e resumo", "Your Inbox · notices, news and summary"),
    ("resumo só seu", "summary only for you"),
    ("Aviso oficial", "Official notice"),
    ("só você vê", "only you see this"),
    ("Ligue seu agent para conversar aqui", "Turn on your agent to talk here"),
    ("Os avisos e o seu resumo chegam mesmo sem agent", "Notices and your summary arrive even without an agent"),
    ("Ligar", "Turn on"),
    ("Fale com @{name}…", "Talk to @{name}…"),
    ("Fixada", "Pinned"),
    ("Novidade", "Something new"),
];

pub fn say(en: bool, pt: &'static str) -> &'static str {
    if !en {
        return pt;
    }
    COPY.iter().find(|(k, _)| *k == pt).map_or(pt, |(_, e)| e)
}

/// "Fale com @claude…" in the language the app shows.
pub fn placeholder(name: &str, en: bool) -> String {
    say(en, "Fale com @{name}…").replace("{name}", name)
}

/// chat's picture (the web's RoomAvatar with person "ai"): the brand mark, rounded.
pub fn picture(ctx: &egui::Context, painter: &egui::Painter, rect: Rect, rounding: f32) {
    let id = egui::Id::new("inbox_chat_picture");
    let tex = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)).or_else(|| {
        let png = image::load_from_memory(include_bytes!("../assets/chat-avatar.png")).ok()?.into_rgba8();
        let pixels = egui::ColorImage::from_rgba_unmultiplied([png.width() as usize, png.height() as usize], png.as_raw());
        let t = ctx.load_texture("inbox-chat-picture", pixels, egui::TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, t.clone()));
        Some(t)
    });
    match tex {
        Some(t) => {
            let shape = egui::epaint::RectShape::filled(rect, rounding, Color32::WHITE).with_texture(t.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
            painter.add(shape);
        }
        None => {
            painter.rect_filled(rect, rounding, Color32::from_rgb(0xd0, 0xec, 0x1a));
        }
    }
}

/// The pill beside a line's time: "Aviso oficial" (lime, bell) or "só você vê" (muted, lock).
pub fn mark_pill(ui: &mut egui::Ui, m: Mark, p: &Palette) -> egui::Response {
    let en = crate::i18n::english();
    let (icon, text, bg, fg) = match m {
        Mark::Notice => (Icon::Bell, say(en, "Aviso oficial"), Color32::from_rgb(0xd0, 0xec, 0x1a), Color32::from_rgb(0x1a, 0x2e, 0x05)),
        Mark::Private => (Icon::Lock, say(en, "só você vê"), crate::theme::mix(p.background, p.muted, 0.9), p.muted_fg),
    };
    let g = ui.painter().layout_no_wrap(text.into(), crate::ds::font(11.0, crate::ds::weight::MEDIUM), fg);
    let (r, resp) = ui.allocate_exact_size(vec2(6.0 + 12.0 + 4.0 + g.size().x + 6.0, 18.0), Sense::hover());
    ui.painter().rect_filled(r, radius::SM, bg);
    if m == Mark::Private {
        ui.painter().rect_stroke(r, radius::SM, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    }
    icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 12.0, r.center().y), Vec2::splat(12.0)), icon, 12.0, fg);
    ui.painter().galley(pos2(r.left() + 22.0, r.center().y - g.size().y / 2.0), g, fg);
    resp
}

impl App {
    /// The chat channel's row of /api/me (a room here, or a DM row once a client lists it there).
    pub(crate) fn chat_channel(&self) -> Option<&RoomRef> {
        self.rooms.iter().chain(self.dms.iter().map(|(r, _)| r)).find(|r| is_chat_channel(&r.room_id))
    }

    /// Once a frame (smart_inbox.rs smart_frame): the Inbox open reads the channel's notices, so the channel is read.
    pub(crate) fn chat_read_tick(&mut self) {
        if self.nav.home || !self.in_smart() {
            return;
        }
        if let Some(id) = self.chat_channel().filter(|r| r.unread.is_some()).map(|r| r.room_id.clone()) {
            self.room_menu_mark_read(&id);
        }
    }

    /// "chat" pinned on top of the Inbox's list (web ChatPinned), in `area`'s top; answers the height it took.
    pub(crate) fn chat_pinned(&mut self, ui: &mut egui::Ui, area: Rect, p: &Palette) -> f32 {
        let en = crate::i18n::english();
        let selected = self.in_smart() && self.view == crate::View::Main && !self.nav.home;
        let pin = pinned(self.chat_channel(), selected, en);
        let now = crate::live_ui::now_ms();
        let it = Item {
            title: NAME,
            time: pin.at.map(|t| crate::short_ago(t, now)),
            strong: pin.fresh,
            muted: false,
            done: false,
            preview: Some((None, pin.line.as_str())),
            // a fresh notice is the bold title only: no dot without a number (main's #243, as the web)
            signal: Signal::None,
            count: crate::Count::None,
            selected,
            action: false,
            quiet: false,
        };
        let row = Rect::from_min_size(area.min, vec2(area.width(), 62.0));
        let mut rui = ui.new_child(egui::UiBuilder::new().id_salt("chat_pinned").max_rect(row));
        let resp = crate::inbox_item(&mut rui, &it, |painter, rect| picture(painter.ctx(), painter, rect, radius::LG), p);
        // the pin after the title (web InboxRow `pinned`): the title is the row's 14 px, medium or bold
        let font = crate::ds::body(if it.strong { crate::ds::weight::BOLD } else { crate::ds::weight::MEDIUM });
        let tw = ui.painter().layout_no_wrap(NAME.into(), font, p.foreground).size().x;
        let pin_at = pos2(resp.rect.left() + 12.0 + 42.0 + tw + 10.0, resp.rect.top() + 20.0);
        icons::paint(ui.painter(), Rect::from_center_size(pin_at, Vec2::splat(12.0)), Icon::Pin, 12.0, p.muted_fg);
        self.hits.insert("chat_pinned".into(), resp.rect);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(say(en, "Fixada")).clicked() {
            self.cube_click();
        }
        row.height() + 4.0
    }

    /// The Inbox's top bar title (web RoomHeader `data-smart-title`): chat's picture, "chat" and what it holds.
    pub(crate) fn chat_title(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let en = crate::i18n::english();
        ui.add_space(4.0);
        let (pic, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
        picture(ui.ctx(), ui.painter(), pic, radius::MD);
        ui.add_space(4.0);
        let w = ui.available_width().max(60.0);
        let title = ui.painter().layout_no_wrap(NAME.into(), crate::ds::body(crate::ds::weight::SEMIBOLD), p.foreground);
        let mut job = LayoutJob::default();
        let meta = |c: Color32| TextFormat::simple(crate::ds::meta(), c);
        job.append(&format!("{} · ", say(en, "Seu Inbox · avisos, novidades e resumo")), 0.0, meta(p.muted_fg));
        job.wrap = TextWrapping::truncate_at_width((w - 14.0 - 4.0 - 100.0).max(40.0));
        let sub = ui.fonts_mut(|f| f.layout_job(job));
        let only = ui.painter().layout_no_wrap(say(en, "resumo só seu").into(), crate::ds::meta(), p.muted_fg);
        let sub_w = (sub.size().x + 16.0 + only.size().x).min(w);
        let (r, _) = ui.allocate_exact_size(vec2(title.size().x.max(sub_w), 36.0), Sense::hover());
        ui.painter().galley(pos2(r.left(), r.top()), title, p.foreground);
        let y = r.top() + 20.0;
        let sx = sub.size().x;
        ui.painter().galley(pos2(r.left(), y), sub, p.muted_fg);
        icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + sx + 6.0, y + 8.0), Vec2::splat(12.0)), Icon::Lock, 12.0, p.muted_fg);
        ui.painter().with_clip_rect(r).galley(pos2(r.left() + sx + 14.0, y), only, p.muted_fg);
        self.hits.insert("smart_title".into(), r);
    }

    /// The composer's place in the Inbox with no agent on (web SmartComposer `data-smart-agent-off`): one quiet bar,
    /// "Ligar" opens the add-agent dialog.
    pub(crate) fn chat_agent_off(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let en = crate::i18n::english();
        egui::Panel::bottom("composer")
            .frame(egui::Frame::new().fill(p.background).inner_margin(egui::Margin { left: 16, right: 24, top: 4, bottom: 12 }))
            .show_separator_line(false)
            .show(ui, |ui| {
                let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
                ui.painter().rect_filled(bar, radius::SURFACE, crate::theme::mix(p.background, p.muted, 0.4));
                ui.painter().rect_stroke(bar, radius::SURFACE, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                let tile = Rect::from_center_size(pos2(bar.left() + 12.0 + 16.0, bar.center().y), Vec2::splat(32.0));
                ui.painter().rect_filled(tile, radius::CONTROL, p.background);
                icons::paint(ui.painter(), tile, Icon::Zap, 16.0, p.muted_fg);
                let bt = crate::ds::button::Button::new(say(en, "Ligar")).variant(crate::ds::button::Variant::Outline).size(crate::ds::button::Size::Sm);
                let bw = bt.measure(ui).x;
                let br = Rect::from_center_size(pos2(bar.right() - 12.0 - bw / 2.0, bar.center().y), vec2(bw, crate::ds::button::Size::Sm.height()));
                let tx = tile.right() + 12.0;
                let tw = (br.left() - 12.0 - tx).max(40.0);
                let line = |text: &str, font: egui::FontId, c: Color32| {
                    let mut job = LayoutJob::simple_singleline(text.into(), font, c);
                    job.wrap = TextWrapping::truncate_at_width(tw);
                    ui.fonts_mut(|f| f.layout_job(job))
                };
                let t1 = line(say(en, "Ligue seu agent para conversar aqui"), crate::ds::body(crate::ds::weight::MEDIUM), p.foreground);
                let t2 = line(say(en, "Os avisos e o seu resumo chegam mesmo sem agent"), crate::ds::meta(), p.muted_fg);
                ui.painter().galley(pos2(tx, bar.center().y - 18.0), t1, p.foreground);
                ui.painter().galley(pos2(tx, bar.center().y + 2.0), t2, p.muted_fg);
                self.hits.insert("smart_agent_off".into(), bar);
                self.hits.insert("smart_agent_on".into(), br);
                if ui.put(br, bt).clicked() {
                    self.open_wizard();
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn channel_and_notice_ids_read_as_the_web() {
        assert!(is_chat_channel("ch0123456789abcdef0123"));
        assert!(!is_chat_channel("ch0123456789ABCDEF0123"), "lower-case hex only");
        assert!(!is_chat_channel("si0123456789abcdef0123"));
        assert!(!is_chat_channel("ch0123"));
        assert!(is_notice("@vibe", Some("chat-notice-41")));
        assert!(!is_notice("@vibe", Some("brief-2026-12-17")));
        assert!(!is_notice("@vibe", None));
        assert!(!is_notice("ana@example.test", Some("chat-notice-41")), "only chat's own copy");
    }

    #[test]
    fn chats_lines_in_the_inbox_are_a_notice_or_only_yours() {
        let si = "si0123456789abcdef0123";
        assert_eq!(mark(si, "@vibe", Some("chat-notice-7")), Some(Mark::Notice));
        assert_eq!(mark(si, "@vibe", None), Some(Mark::Private));
        assert_eq!(mark(si, "ana@example.test", None), None, "a person's line has no pill");
        assert_eq!(mark("r1", "@vibe", Some("chat-notice-7")), None, "only in the Inbox");
    }

    #[test]
    fn the_composer_waits_for_the_agents_then_asks_to_turn_one_on() {
        let me = "ana@example.test";
        assert_eq!(composer_mode(None, me), Composer::Unknown);
        assert_eq!(composer_mode(Some(&Value::Null), me), Composer::Unknown);
        assert_eq!(composer_mode(Some(&json!({"callable": []})), me), Composer::Off);
        let off = json!({"callable": [{"email": me, "name": "claude", "on": false}, {"email": "bia@example.test", "name": "codex", "on": true}]});
        assert_eq!(composer_mode(Some(&off), me), Composer::Off, "someone else's agent does not count");
        let on = json!({"callable": [{"email": me, "name": "claude", "on": true}, {"email": me, "name": "codex", "on": true, "listening": true}]});
        assert_eq!(composer_mode(Some(&on), me), Composer::On("codex".into()), "the listening one first");
        assert_eq!(placeholder("claude", false), "Fale com @claude…");
        assert_eq!(placeholder("claude", true), "Talk to @claude…");
    }

    #[test]
    fn the_pinned_chat_takes_the_channels_line_and_dot() {
        let empty = pinned(None, false, false);
        assert_eq!((empty.line.as_str(), empty.fresh, empty.at), ("Seu Inbox · avisos, novidades e resumo", false, None));
        let ch = RoomRef {
            room_id: "ch0123456789abcdef0123".into(),
            title: "chat".into(),
            last_text: "Novidade: o Inbox agora mora no chat".into(),
            last_activity: "1766000000000".into(),
            unread: Some("agent".into()),
            ..Default::default()
        };
        let p = pinned(Some(&ch), false, false);
        assert_eq!((p.line.as_str(), p.fresh, p.at), ("Novidade: o Inbox agora mora no chat", true, Some(1_766_000_000_000)));
        assert!(!pinned(Some(&ch), true, false).fresh, "open: read there, no dot");
        assert_eq!(pinned(None, false, true).line, "Your Inbox · notices, news and summary");
    }

    #[test]
    fn every_word_has_its_english_once() {
        let mut keys: Vec<&str> = COPY.iter().map(|(k, _)| *k).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), COPY.len());
        let code = include_str!("inbox_chat.rs");
        for (i, _) in code.match_indices("say(en, \"") {
            let rest = &code[i + 9..];
            let lit = &rest[..rest.find('"').unwrap()];
            assert!(COPY.iter().any(|(k, _)| *k == lit), "no English for {lit:?}");
        }
    }
}
