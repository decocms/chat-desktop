//! A message's embed, as the web's (decocms/chat web/features/chat/Embed.svelte, apps/embed.ts): HTML an agent posted
//! inline (stored as a file with `embed: true`, its MCP Apps client already in it, src/embed.ts `withBridge`), run in a
//! sandboxed webview inside the message with the room tools as the person looking (bridge.rs). Its frame follows the
//! height the page asks for; a write it wants (`decoChat.send`, a tool) asks first in a card under it ("Este app quer
//! …, como você:" Permitir / Cancelar); its posts go to its message's thread. Over it, its name and Abrir (beside the
//! chat; "aberto ao lado" while it is); under it, "Abrir em tela cheia ↗" (the large viewer, without the bridge).
//! Inline needs a clipping view for the webview (apps::Clip): macOS only; elsewhere the embed keeps its file card.

use crate::ds::button::{Button, Size, Variant};
use crate::ds::radius;
use crate::i18n::{tr, trf};
use crate::md::bold;
use crate::panels::{FileData, Side};
use crate::theme::Palette;
use crate::{App, DocApp, OpenApp};
use egui::{Align, Layout, RichText, Sense, Stroke, UiBuilder, pos2, vec2};
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Whether embeds run inline here (a clipping view for their webview).
pub const INLINE: bool = cfg!(target_os = "macos");

/// The frame before the page says how tall it is (web Embed.svelte `height = 320`).
const START: f32 = 320.0;

/// The frame for the height the page asked for (web Embed.svelte `resize`): its height + 2, at least 40, at most 420 or
/// 55% of the window; and whether the page was cut (its name shows under the link then).
pub fn frame_height(asked: Option<f32>, window_h: f32) -> (f32, bool) {
    let Some(h) = asked.filter(|h| h.is_finite()) else { return (START, false) };
    let cap = cap(window_h);
    let next = (h.ceil() + 2.0).max(40.0);
    (next.min(cap), next > cap)
}

/// How long an embed's webview stays alive off screen before it goes (its page starts over when it shows again).
const PARK_AFTER: Duration = Duration::from_secs(30);
/// At most this many embed webviews alive: past it, the ones off screen go at once.
const LIVE: usize = 6;

/// An embed's key in `App::embeds`: its message and its file (the same file in two messages: two pages).
fn key(msg: i64, f: &Value) -> String {
    format!("m{msg}:{}", f["id"].as_str().unwrap_or(""))
}

/// The frame's cap (web Embed.svelte): 420, or 55% of a shorter window.
pub fn cap(window_h: f32) -> f32 {
    420f32.min((window_h * 0.55).round())
}

/// Whether an embed's webview goes now: off screen past `PARK_AFTER` (or at once past `LIVE` alive), unless a question
/// or a request of it is pending.
fn parks(hidden: Duration, live: usize, pending: bool) -> bool {
    !pending && (hidden >= PARK_AFTER || live > LIVE)
}

/// The DECO_PROBE=embed_ask press: the bench's embed button (`#ok`), once the page has had time to load.
const PRESS_JS: &str = "document.getElementById('ok')&&document.getElementById('ok').click()";

impl App {
    /// The embed of message `msg` in `thread`, on a line of its own under the message, the list's whole width. Its
    /// webview is the message's (`key`): the same file in two messages runs twice, each with its own thread.
    pub(crate) fn embed(&mut self, ui: &mut egui::Ui, f: &Value, msg: i64, thread: &str, p: &Palette) {
        let w = ui.available_width();
        let block = ui.vertical(|ui| {
            ui.set_width(w);
            ui.spacing_mut().item_spacing.y = 8.0; // space-y-2
            self.embed_body(ui, f, msg, thread, p);
        });
        crate::parity::mark(ui, "embed", block.response.rect); // web [data-chat-embed]
    }

    fn embed_body(&mut self, ui: &mut egui::Ui, f: &Value, msg: i64, thread: &str, p: &Palette) {
        let id = key(msg, f);
        let name = f["name"].as_str().unwrap_or("").to_string();
        let w = ui.available_width();
        // read beside the chat (web: actions.sideFileName === file.name): the frame and its question hide here
        let compact = self.show_doc && matches!(&self.nav.side, Some(Side::File(o)) if o["name"] == f["name"]);
        // the header: the name (14, bold, truncated), then Abrir or "aberto ao lado"
        let (row, _) = ui.allocate_exact_size(vec2(w, 32.0), Sense::hover());
        let mut right = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)));
        if compact {
            right.label(RichText::new(tr("aberto ao lado")).size(12.0).color(p.primary));
        } else {
            let open = right.add(Button::new(tr("Abrir")).variant(Variant::Ghost)); // web: the default size, 32 tall
            self.hits.insert("embed_open".into(), open.rect);
            if open.clicked() {
                self.view_file(f, false);
            }
        }
        let name_w = (right.min_rect().left() - 8.0 - row.left()).max(24.0);
        // web `<b>`: bolder, 700; Inter 600 is the heaviest here (md::bold)
        let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), bold(14.0), p.foreground);
        job.wrap = egui::text::TextWrapping::truncate_at_width(name_w);
        let g = ui.fonts_mut(|fo| fo.layout_job(job));
        let at = pos2(row.left(), row.center().y - g.size().y / 2.0);
        crate::parity::mark(ui, "embed.name", egui::Rect::from_min_size(at, g.size())); // web header b
        ui.painter().galley(at, g, p.foreground);
        let mut clipped = false;
        if !compact {
            clipped = self.embed_frame(ui, f, &id, &name, thread, w, p);
        }
        // "Abrir em tela cheia ↗": the large viewer (12, underlined at 35%, full on hover); web: an inline-flex <a>, 16
        // tall, 3 down in the block's 19 pt line
        let text = format!("{} ↗", tr("Abrir em tela cheia"));
        let font = egui::FontId::proportional(12.0);
        let g = ui.fonts_mut(|fo| fo.layout_no_wrap(text, font, p.foreground));
        let (row, _) = ui.allocate_exact_size(vec2(w, 19.0), Sense::hover());
        let r = egui::Rect::from_min_size(pos2(row.left(), row.top() + 3.0), vec2(g.size().x, 16.0));
        let link = ui.interact(r, ui.id().with(("embed_full", &id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let line = if link.hovered() { p.foreground } else { p.foreground.gamma_multiply(0.35) };
        let text_r = egui::Rect::from_min_size(pos2(r.left(), r.center().y - g.size().y / 2.0), g.size());
        ui.painter().galley(text_r.min, g, p.foreground);
        ui.painter().hline(text_r.x_range(), text_r.bottom() + 1.0, Stroke::new(1.0, line));
        self.hits.insert("embed_full".into(), r);
        crate::parity::mark(ui, "embed.full", r); // web [data-chat-embed] > a
        if link.clicked() {
            self.open_viewer(f);
        }
        if clipped {
            ui.label(RichText::new(&name).size(12.0).color(p.muted_fg));
        }
        if !compact && !self.embed_question(ui, &id, p) {
            // web: the question's div is there empty, its space-y-2 margin under the link
            ui.allocate_exact_size(vec2(0.0, 0.0), Sense::hover());
        }
    }

    /// The webview's place (a bordered, rounded frame as tall as the page asks), or "couldn't start" and a retry.
    /// Returns whether the page is taller than the frame.
    #[allow(clippy::too_many_arguments)]
    fn embed_frame(&mut self, ui: &mut egui::Ui, f: &Value, id: &str, name: &str, thread: &str, w: f32, p: &Palette) -> bool {
        let file = f["id"].as_str().unwrap_or("");
        if !self.embeds.contains_key(id) || matches!(self.embeds.get(id), Some(DocApp::Loading)) {
            let page = |html: String| DocApp::Web(Box::new(embed_app(name, html.clone(), thread)), html);
            let state = match self.nav.files.get(file) {
                Some(FileData::Raw(bytes)) => page(String::from_utf8_lossy(bytes).into_owned()),
                // an HTML file decoded as text (files.rs reads text/* as text): the same page
                Some(FileData::Text(html)) => page(html.clone()),
                Some(FileData::Image(_) | FileData::Failed(_)) => DocApp::Missing,
                _ => {
                    self.want_file(f);
                    DocApp::Loading
                }
            };
            self.embeds.insert(id.to_string(), state);
        }
        let window_h = ui.ctx().content_rect().height();
        let (g, asked) = match self.embeds.get(id) {
            Some(DocApp::Web(a, _)) => (Some(a.generation), a.bridge.height),
            Some(DocApp::Missing) => {
                ui.label(RichText::new(tr("Não foi possível iniciar o app. Abra o arquivo para tentar de novo.")).size(14.0).color(p.muted_fg));
                let again = ui.add(Button::new(tr("Abrir app de novo")).variant(Variant::Outline));
                if again.clicked() {
                    self.embeds.remove(id);
                    self.nav.files.remove(file);
                }
                return false;
            }
            _ => (None, None),
        };
        let (h, clipped) = frame_height(asked, window_h);
        let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        // no fill: the page is transparent, as the web's iframe (the message's own background shows through)
        ui.painter().rect_stroke(rect, radius::CONTROL, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        self.hits.insert("embed_frame".into(), rect);
        crate::parity::mark(ui, "embed.page", rect); // web iframe
        if let Some(g) = g {
            // inside the border; the page's corners are cut by the clipping view, its square edge stays in the border
            self.embed_webs.push((id.to_string(), g, rect.shrink(1.0), ui.clip_rect()));
        }
        clipped
    }

    /// The embed's question (web Embed.svelte `$question`): a card, "Este app quer {what}, como você:", the detail
    /// under it (12, muted, in quotes), then Permitir / Cancelar.
    /// Whether a question is shown.
    fn embed_question(&mut self, ui: &mut egui::Ui, id: &str, p: &Palette) -> bool {
        let Some(DocApp::Web(a, _)) = self.embeds.get(id) else { return false };
        let Some(q) = a.bridge.asks.front() else { return false };
        let (g, what, detail) = (a.generation, q.what.clone(), q.detail.clone());
        let c = crate::ds::colors(ui.ctx());
        let mut answer = None;
        let card = egui::Frame::new().fill(c.card).stroke(Stroke::new(1.0, p.border)).corner_radius(radius::SURFACE).inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            let ask = ui.add(egui::Label::new(RichText::new(trf("Este app quer {what}, como você:", &[("what", &what)])).size(14.0).color(p.foreground)).wrap());
            crate::parity::mark(ui, "embed.ask", ask.rect); // web [role=group] p
            ui.add_space(4.0); // the quote sits under the line (web: the q's leading)
            let quote = ui.add(egui::Label::new(RichText::new(format!("“{detail}”")).size(12.0).color(p.muted_fg)).wrap());
            crate::parity::mark(ui, "embed.quote", quote.rect); // web [role=group] q
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0; // gap-2
                let allow = ui.add(Button::new(tr("Permitir")).size(Size::Sm));
                let cancel = ui.add(Button::new(tr("Cancelar")).variant(Variant::Outline).size(Size::Sm));
                self.hits.insert("embed_allow".into(), allow.rect);
                self.hits.insert("embed_cancel".into(), cancel.rect);
                if allow.clicked() {
                    answer = Some(true);
                } else if cancel.clicked() {
                    answer = Some(false);
                }
            });
        });
        crate::parity::mark(ui, "embed.question", card.response.rect); // web [data-chat-embed] [role=group]
        if let Some(allow) = answer {
            self.app_answer(g, allow);
        }
        true
    }

    /// After the frame: each embed laid out this frame gets its bridge's messages answered and its webview put where it
    /// was drawn, cut to the list's visible part (hidden scrolled out or under a menu or dialog). Built the first frame
    /// it shows; one that fails to build stays "Não foi possível iniciar o app".
    pub(crate) fn place_embeds(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let webs = std::mem::take(&mut self.embed_webs);
        let press = self.probe.as_ref().is_some_and(|p| p.name == "embed_ask" || p.name == "write_embed_allow");
        for (id, g, rect, clip) in webs {
            self.app_bridge(ctx, g, rect);
            crate::place_web(&mut self.embeds, ctx, frame, &id, rect, clip);
            if let Some(DocApp::Web(a, _)) = self.embeds.get_mut(&id) {
                if press && !a.poked && a.since.elapsed() > Duration::from_secs(2) {
                    if let Some(v) = &a.view {
                        a.poked = true;
                        let _ = v.evaluate_script(PRESS_JS);
                    }
                }
            }
        }
        self.park_hidden();
    }

    /// Embed webviews off screen (scrolled out, under a menu) go after a while, or at once when too many are alive;
    /// one not laid out at all goes the next frame (sweep_doc_apps).
    fn park_hidden(&mut self) {
        let now = Instant::now();
        let mut live = self.embeds.values().filter(|d| matches!(d, DocApp::Web(a, _) if a.view.is_some())).count();
        for d in self.embeds.values_mut() {
            let DocApp::Web(a, _) = d else { continue };
            if a.view.is_none() {
                continue;
            }
            if a.visible != egui::Rect::NOTHING {
                a.hidden = None;
                continue;
            }
            let since = *a.hidden.get_or_insert(now);
            if parks(now - since, live, !a.bridge.asks.is_empty() || a.bridge.inflight > 0) {
                *d = std::mem::replace(d, DocApp::Loading).park();
                live -= 1;
            }
        }
    }
}

/// DECO_PROBE: the embeds' state for the verdicts: (laid out with a webview, the height asked, a question waiting).
pub(crate) fn state(embeds: &HashMap<String, DocApp>) -> (usize, Option<f32>, bool) {
    let webs: Vec<&OpenApp> = embeds.values().filter_map(|d| if let DocApp::Web(a, _) = d { Some(&**a) } else { None }).collect();
    let on = webs.iter().filter(|a| a.view.is_some()).count();
    let height = webs.iter().find_map(|a| a.bridge.height);
    (on, height, webs.iter().any(|a| !a.bridge.asks.is_empty()))
}

/// The web's policy for an uploaded page (src/fileHeaders.ts HTML_CSP) without what a meta can't carry (sandbox,
/// frame-ancestors) and without `frame-src https:` (a frame in it would reach the bridge's IPC, which a webview gives
/// every frame): its own inline scripts and styles, Google Fonts, images inline; no fetch, no forms, no base.
const CSP: &str = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline' https://fonts.googleapis.com; \
font-src https://fonts.gstatic.com data:; img-src 'self' data: blob:; connect-src 'none'; form-action 'none'; base-uri 'none'";

/// The page with the policy first thing after its doctype (before it: quirks mode), so nothing in it runs before.
pub fn with_csp(html: &str) -> String {
    let html = html.strip_prefix('\u{feff}').unwrap_or(html);
    let lower = html.trim_start().to_ascii_lowercase();
    let lead = html.len() - html.trim_start().len();
    let dt = if lower.starts_with("<!doctype") { html[lead..].find('>').map_or(0, |e| lead + e + 1) } else { 0 };
    format!("{}<meta http-equiv=\"Content-Security-Policy\" content=\"{CSP}\">\n{}", &html[..dt], &html[dt..])
}

/// A fresh opening of an embed's page: inline, under the policy, its posts to `thread`.
pub(crate) fn embed_app(name: &str, html: String, thread: &str) -> OpenApp {
    let mut a = OpenApp::new(None, name).inline(with_csp(&html), Value::Null);
    a.embed = Some(thread.to_string());
    a.bridge.embed = true;
    a.since = Instant::now();
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The policy goes right after the doctype, or first when there is none.
    #[test]
    fn policy_before_the_page() {
        let p = with_csp("<!doctype html><html><script>x()</script></html>");
        assert!(p.starts_with("<!doctype html><meta http-equiv=\"Content-Security-Policy\""));
        assert!(p.contains("connect-src 'none'") && p.ends_with("<html><script>x()</script></html>"));
        assert!(with_csp("<p>oi</p>").starts_with("<meta http-equiv="));
        assert!(with_csp("  <!DOCTYPE html>\n<p>").starts_with("  <!DOCTYPE html><meta"));
        assert!(with_csp("\u{feff}<!doctype html><p>").starts_with("<!doctype html><meta"));
        assert!(!p.contains("frame-src"));
    }

    /// web Embed.svelte: 320 until the page says, then its height + 2 within 40…min(420, 55% of the window).
    #[test]
    fn frame_follows_the_page() {
        assert_eq!(frame_height(None, 860.0), (320.0, false));
        assert_eq!(frame_height(Some(180.4), 860.0), (183.0, false));
        assert_eq!(frame_height(Some(10.0), 860.0), (40.0, false));
        assert_eq!(frame_height(Some(900.0), 860.0), (420.0, true));
        assert_eq!(frame_height(Some(500.0), 600.0), (330.0, true));
        assert_eq!(frame_height(Some(f32::NAN), 860.0), (320.0, false));
        assert_eq!(cap(600.0), 330.0);
    }

    /// Off screen: kept 30 s (or until too many are alive), never while it waits on the person or a request.
    #[test]
    fn parks_off_screen() {
        assert!(!parks(Duration::from_secs(5), 2, false));
        assert!(parks(Duration::from_secs(30), 2, false));
        assert!(parks(Duration::ZERO, LIVE + 1, false));
        assert!(!parks(Duration::from_secs(60), LIVE + 1, true));
    }

    /// The same file in two messages: two keys, two pages.
    #[test]
    fn keyed_by_message() {
        let f = serde_json::json!({"id": "f1"});
        assert_ne!(key(1, &f), key(2, &f));
    }
}
