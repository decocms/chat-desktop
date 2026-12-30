//! A live pin's window (web pins/LiveFrame.svelte, Gui #3121): an https site shown inside the room (someone's local
//! dev through a tunnel), a floating window over the room's bottom right, min(880, 62 % wide) × min(640, 75 % high).
//! A warning strip on top says it is an outside site, whose host and who pinned it, with ↻ Recarregar, ↗ "Abrir em
//! nova aba" and × Fechar; the site in its own webview below (apps.rs `open_site`: another origin, nothing kept).

use crate::App;
use crate::icons::{self, Icon};
use crate::theme::Palette;
use egui::{Align2, Id, Sense, Stroke, pos2, vec2};

pub struct LiveFrame {
    pub href: String,
    pub host: String,
    pub by: String,
    #[cfg(not(target_os = "linux"))]
    view: Option<wry::WebView>,
    /// Where the site is (this frame's), its last bounds and whether it is shown (not under a menu).
    rect: egui::Rect,
    #[cfg(not(target_os = "linux"))]
    placed: egui::Rect,
    #[cfg(not(target_os = "linux"))]
    shown: bool,
    layer: Option<egui::LayerId>,
    failed: Option<String>,
}

impl LiveFrame {
    pub fn new(href: String, host: String, by: String) -> Self {
        LiveFrame {
            href,
            host,
            by,
            #[cfg(not(target_os = "linux"))]
            view: None,
            rect: egui::Rect::NOTHING,
            #[cfg(not(target_os = "linux"))]
            placed: egui::Rect::NOTHING,
            #[cfg(not(target_os = "linux"))]
            shown: true,
            layer: None,
            failed: None,
        }
    }
}

/// The host a live pin shows (web pins/model.ts: `new URL(href).host` without `www.`).
pub fn host_of(href: &str) -> String {
    let rest = href.split_once("://").map_or(href, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

impl App {
    /// The window, over the room (after the panels and the settings).
    pub(crate) fn live_frame_over(&mut self, ctx: &egui::Context, surface: egui::Rect, p: &Palette) {
        let Some(live) = self.nav.live_frame.as_ref() else { return };
        let (href, host, by) = (live.href.clone(), live.host.clone(), live.by.clone());
        let failed = live.failed.clone();
        let size = vec2(880f32.min(surface.width() * 0.62), 640f32.min(surface.height() * 0.75));
        let win = egui::Rect::from_min_size(surface.right_bottom() - size - vec2(16.0, 16.0), size);
        let (mut close, mut reload, mut tab) = (false, false, false);
        let shown = egui::Area::new(Id::new("live_frame")).order(egui::Order::Middle).fixed_pos(win.min).sense(Sense::click()).show(ctx, |ui| {
            ui.set_min_size(size);
            let painter = ui.painter().clone();
            let r = crate::ds::radius::SURFACE;
            painter.rect(win, r, p.background, Stroke::new(1.0, p.warning.gamma_multiply(0.4)), egui::StrokeKind::Inside);
            // the strip: warning/15 over the background, a warning/30 line under it
            let strip = egui::Rect::from_min_size(win.min, vec2(size.x, 40.0));
            painter.rect_filled(strip, { let c = r as u8; egui::CornerRadius { nw: c, ne: c, sw: 0, se: 0 } }, p.warning.gamma_multiply(0.15));
            painter.hline(strip.x_range(), strip.bottom(), Stroke::new(1.0, p.warning.gamma_multiply(0.3)));
            icons::paint(&painter, egui::Rect::from_center_size(pos2(strip.left() + 19.0, strip.center().y), vec2(14.0, 14.0)), Icon::Globe, 14.0, p.warning);
            let xs = crate::ds::text::XS.size;
            let mut job = egui::text::LayoutJob::default();
            job.append(crate::i18n::tr("Site externo"), 0.0, egui::TextFormat::simple(crate::ds::font(xs, crate::ds::weight::SEMIBOLD), p.foreground));
            let by_line = if by.is_empty() { String::new() } else { format!(" · {}", crate::i18n::trf("fixado por {name}", &[("name", &by)])) };
            job.append(&format!(" · {host}{by_line}"), 0.0, egui::TextFormat::simple(crate::ds::font(xs, crate::ds::weight::REGULAR), p.foreground));
            job.wrap = egui::text::TextWrapping::truncate_at_width(size.x - 30.0 - 3.0 * 32.0 - 8.0);
            let g = ui.fonts_mut(|f| f.layout_job(job));
            painter.galley(pos2(strip.left() + 32.0, strip.center().y - g.size().y / 2.0), g, p.foreground);
            // ↻ ↗ ×, 32 each, from the right
            for (i, (icon, tip, hit)) in [(Icon::X, crate::i18n::tr("Fechar"), "live_close"), (Icon::LinkExternal, crate::i18n::tr("Abrir em nova aba"), "live_tab"), (Icon::Refresh, crate::i18n::tr("Recarregar"), "live_reload")].into_iter().enumerate() {
                let b = egui::Rect::from_center_size(pos2(strip.right() - 20.0 - i as f32 * 32.0, strip.center().y), vec2(32.0, 32.0));
                let resp = ui.interact(b, Id::new(("live_frame_btn", hit)), Sense::click());
                crate::ds::name(&resp, tip);
                if resp.hovered() {
                    painter.rect_filled(b, crate::ds::radius::LG, p.muted);
                }
                icons::paint(&painter, egui::Rect::from_center_size(b.center(), vec2(16.0, 16.0)), icon, 16.0, p.foreground);
                self.hits.insert(hit.into(), b);
                let clicked = resp.on_hover_text(tip).clicked();
                match hit {
                    "live_close" => close = clicked,
                    "live_tab" => tab = clicked,
                    _ => reload = clicked,
                }
            }
            let body = egui::Rect::from_min_max(pos2(win.left() + 1.0, strip.bottom() + 1.0), win.right_bottom() - vec2(1.0, 1.0));
            if let Some(e) = &failed {
                painter.text(body.center(), Align2::CENTER_CENTER, e, crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), p.muted_fg);
            }
            body
        });
        if let Some(live) = self.nav.live_frame.as_mut() {
            live.rect = shown.inner;
            live.layer = Some(shown.response.layer_id);
            if reload {
                #[cfg(not(target_os = "linux"))]
                {
                    live.view = None; // built again on the next placing, the site from its start
                }
            }
        }
        if tab {
            let _ = crate::open_url(&href);
        }
        if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.nav.live_frame = None;
        }
    }

    /// After the frame: the site's webview where the window's body is, hidden under a menu over it; gone with it.
    pub(crate) fn place_live_web(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let Some(live) = self.nav.live_frame.as_mut() else { return };
        #[cfg(target_os = "linux")]
        {
            let _ = (ctx, frame);
            live.failed.get_or_insert_with(|| crate::i18n::tr("Abrir em nova aba").to_string());
        }
        #[cfg(not(target_os = "linux"))]
        {
            let zoom = ctx.zoom_factor();
            if live.view.is_none() && live.failed.is_none() && live.rect.is_positive() {
                match crate::apps::open_site(frame, &live.href, crate::apps::bounds(live.rect, zoom)) {
                    Ok(v) => {
                        live.view = Some(v);
                        live.placed = live.rect;
                        live.shown = true;
                    }
                    Err(e) => {
                        // the webview's own words go to the log; the window says what failed
                        eprintln!("live frame {}: {e}", live.href);
                        live.failed = Some(crate::i18n::tr("Não deu para abrir esta página.").to_string());
                    }
                }
            }
            let Some(v) = &live.view else { return };
            if live.placed != live.rect {
                let _ = v.set_bounds(crate::apps::bounds(live.rect, zoom));
                live.placed = live.rect;
            }
            let covered = crate::apps::covered_by_other(ctx, live.rect, &live.layer.into_iter().collect::<Vec<_>>());
            if live.shown == covered {
                let _ = v.set_visible(!covered);
                live.shown = !covered;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_live_pin_shows_its_host() {
        assert_eq!(host_of("https://www.example.com/app?x=1"), "example.com");
        assert_eq!(host_of("https://dev-tunnel.trycloudflare.com"), "dev-tunnel.trycloudflare.com");
        assert_eq!(host_of("http://localhost:3000/#a"), "localhost:3000");
    }
}
