//! The agent browser's live view: the pane "Browser do agent" shows, view-only, the Chrome tab that an agent of this
//! computer drives (decocms/chat docs/agent-browser.md, "Live view"). Read straight from this computer's deco-chat hub,
//! never from deco.chat: `~/.deco-chat/hub.json` gives its port and token (sent as `x-deco-chat-hub`, no Origin, the
//! loopback Host: the hub's own rules, cli/hubAuth.ts). A hub without `browser_live` in hub.json is older: no request.
//! - One thread polls `GET /browser/live/state` (JSON) every 1.5 s: open, active, the tab's url and title, the room.
//! - While the pane is open, a second thread reads `GET /browser/live` (multipart/x-mixed-replace, one JPEG a part, at
//!   most 8 a second, none while the page is still) and decodes each frame into an egui texture.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;

const TOKEN_HEADER: &str = "x-deco-chat-hub";
const POLL: Duration = Duration::from_millis(1500);
/// No hub, or one without the live view: look again this often.
const NO_HUB: Duration = Duration::from_secs(5);
/// A JPEG part larger than this is not a frame (the hub caps frames at 1280 × 1600).
const FRAME_MAX: usize = 8 << 20;

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Tab {
    #[serde(rename = "tabId", default)]
    pub id: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
}

/// `GET /browser/live/state`, read leniently (fields the app does not know are ignored).
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct State {
    pub open: bool,
    /// A preview_* call runs now or ended less than 30 s ago.
    pub active: bool,
    pub busy: bool,
    pub tab: Option<Tab>,
    pub room: Option<String>,
    pub tool: Option<String>,
    pub idle_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
struct Hub {
    port: u16,
    token: String,
}

/// The hub of this computer, if it has the live view: `$DECO_CHAT_HOME/hub.json`, else `~/.deco-chat/hub.json`
/// (`~/.vibebook/hub.json` on a computer the CLI never moved).
fn hub() -> Option<Hub> {
    let homes: Vec<PathBuf> = match std::env::var_os("DECO_CHAT_HOME") {
        Some(h) => vec![PathBuf::from(h)],
        None => {
            let home = dirs::home_dir()?;
            vec![home.join(".deco-chat"), home.join(".vibebook")]
        }
    };
    homes.iter().find_map(|h| parse_hub(&std::fs::read_to_string(h.join("hub.json")).ok()?))
}

fn parse_hub(json: &str) -> Option<Hub> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    if v["browser_live"].as_u64().unwrap_or(0) < 1 {
        return None;
    }
    let port = u16::try_from(v["port"].as_u64()?).ok().filter(|p| *p > 0)?;
    let token = v["token"].as_str().filter(|t| !t.is_empty())?.to_string();
    Some(Hub { port, token })
}

#[derive(Default)]
struct Shared {
    state: Option<State>,
    frame: Option<egui::ColorImage>,
    /// Bumped on each new frame, so the pane uploads a texture only when it changed.
    seq: u64,
    streaming: bool,
}

/// The live view's threads and what they read. `watch(true)` each frame the pane is drawn; the stream stops by itself
/// a moment after the pane goes away.
pub struct Live {
    /// `DECO_BROWSER_LIVE=0`: no request to the hub at all, neither the state nor the stream.
    enabled: bool,
    shared: Arc<Mutex<Shared>>,
    watching: Arc<AtomicBool>,
    ctx: egui::Context,
    texture: Option<(u64, egui::TextureHandle)>,
}

impl Live {
    /// `DECO_BROWSER_LIVE=0` turns it off (no thread, no request).
    pub fn new(ctx: &egui::Context) -> Self {
        let enabled = std::env::var("DECO_BROWSER_LIVE").as_deref() != Ok("0");
        let live = Live { enabled, shared: Arc::default(), watching: Arc::default(), ctx: ctx.clone(), texture: None };
        if enabled {
            let (shared, ctx) = (live.shared.clone(), ctx.clone());
            std::thread::Builder::new().name("browser-live-state".into()).spawn(move || poll(shared, ctx)).ok();
        }
        live
    }

    /// The hub's newest state; None while no hub has the live view.
    pub fn state(&self) -> Option<State> {
        self.shared.lock().ok()?.state.clone()
    }

    /// The pane is on screen (true) or not: starts the stream, or lets it stop.
    pub fn watch(&mut self, on: bool) {
        self.watching.store(on && self.enabled, Ordering::Relaxed);
        if !on || !self.enabled {
            return;
        }
        let Ok(mut s) = self.shared.lock() else { return };
        if s.streaming {
            return;
        }
        if hub().is_none() {
            return;
        }
        s.streaming = true;
        let (shared, watching, ctx) = (self.shared.clone(), self.watching.clone(), self.ctx.clone());
        std::thread::Builder::new()
            .name("browser-live-stream".into())
            .spawn(move || {
                // Reconnect while the pane is open (a hub that restarted, a dropped socket), a second apart. hub.json is
                // read again on each try: a new hub has a new port and token.
                while watching.load(Ordering::Relaxed) {
                    if let Some(hub) = hub() {
                        let _ = stream(&hub, &shared, &watching, &ctx);
                    }
                    if watching.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_secs(1));
                    }
                }
                if let Ok(mut s) = shared.lock() {
                    s.streaming = false;
                    s.frame = None;
                }
                // A pane shown again meanwhile starts a new stream on its next frame.
                ctx.request_repaint();
            })
            .ok();
    }

    /// The newest frame as a texture (uploaded again only when a new frame came).
    pub fn texture(&mut self) -> Option<egui::TextureHandle> {
        let (seq, img) = {
            let s = self.shared.lock().ok()?;
            match (&self.texture, &s.frame) {
                // Only while a frame is there: a stream that stopped cleared it, and its old texture is not the tab now.
                (Some((n, t)), Some(_)) if *n == s.seq => return Some(t.clone()),
                (_, Some(img)) => (s.seq, img.clone()),
                (_, None) => return None,
            }
        };
        match &mut self.texture {
            Some((n, t)) => {
                t.set(img, egui::TextureOptions::LINEAR);
                *n = seq;
            }
            None => self.texture = Some((seq, self.ctx.load_texture("agent-browser-live", img, egui::TextureOptions::LINEAR))),
        }
        self.texture.as_ref().map(|(_, t)| t.clone())
    }
}

fn poll(shared: Arc<Mutex<Shared>>, ctx: egui::Context) {
    let client = reqwest::blocking::Client::builder().timeout(Duration::from_secs(3)).no_proxy().build();
    let Ok(client) = client else { return };
    loop {
        let state = hub().and_then(|h| {
            let r = client.get(format!("http://127.0.0.1:{}/browser/live/state", h.port)).header(TOKEN_HEADER, h.token).send().ok()?;
            if !r.status().is_success() {
                return None;
            }
            r.json::<State>().ok()
        });
        let wait = if state.is_some() { POLL } else { NO_HUB };
        let changed = shared.lock().map(|mut s| std::mem::replace(&mut s.state, state.clone()) != state).unwrap_or(false);
        if changed {
            ctx.request_repaint();
        }
        std::thread::sleep(wait);
    }
}

/// One connection to `GET /browser/live`, until the pane closes or the hub goes away. A plain HTTP/1.1 request on
/// loopback: a read timeout lets the thread see the pane close while a still page sends nothing.
fn stream(hub: &Hub, shared: &Mutex<Shared>, watching: &AtomicBool, ctx: &egui::Context) -> std::io::Result<()> {
    let mut sock = TcpStream::connect(("127.0.0.1", hub.port))?;
    sock.set_read_timeout(Some(Duration::from_millis(500)))?;
    let req = format!("GET /browser/live HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{TOKEN_HEADER}: {}\r\nAccept: multipart/x-mixed-replace\r\nConnection: close\r\n\r\n", hub.port, hub.token);
    sock.write_all(req.as_bytes())?;
    let mut parser = Parser::default();
    let mut buf = [0u8; 64 << 10];
    while watching.load(Ordering::Relaxed) {
        let n = match sock.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue,
            Err(e) => return Err(e),
        };
        for jpeg in parser.push(&buf[..n]).map_err(std::io::Error::other)? {
            let Ok(img) = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg) else { continue };
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let frame = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            if let Ok(mut s) = shared.lock() {
                s.frame = Some(frame);
                s.seq += 1;
            }
            ctx.request_repaint();
        }
    }
    Ok(())
}

/// The response, read in pieces as they come: the HTTP head, then the body (chunked or not), then the multipart's
/// parts. Gives back each whole JPEG.
#[derive(Default)]
struct Parser {
    head_done: bool,
    chunked: bool,
    raw: Vec<u8>,
    body: Vec<u8>,
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

impl Parser {
    fn push(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>, String> {
        self.raw.extend_from_slice(bytes);
        if !self.head_done {
            let Some(end) = find(&self.raw, b"\r\n\r\n") else {
                return if self.raw.len() > 16 << 10 { Err("no HTTP head".into()) } else { Ok(vec![]) };
            };
            let head = String::from_utf8_lossy(&self.raw[..end]).to_ascii_lowercase();
            let status = head.split_whitespace().nth(1).unwrap_or("");
            if status != "200" {
                return Err(format!("hub answered {status}"));
            }
            if !head.contains("multipart/x-mixed-replace") {
                return Err("not a live stream".into());
            }
            self.chunked = head.lines().any(|l| l.starts_with("transfer-encoding:") && l.contains("chunked"));
            self.head_done = true;
            self.raw.drain(..end + 4);
        }
        if self.chunked {
            // chunk-size (hex) CRLF data CRLF ...
            while let Some(eol) = find(&self.raw, b"\r\n") {
                let size_str = String::from_utf8_lossy(&self.raw[..eol]);
                let size = usize::from_str_radix(size_str.split(';').next().unwrap_or("").trim(), 16).map_err(|_| "bad chunk")?;
                if size == 0 {
                    break; // the end of the body
                }
                if self.raw.len() < eol + 2 + size + 2 {
                    break;
                }
                self.body.extend_from_slice(&self.raw[eol + 2..eol + 2 + size]);
                self.raw.drain(..eol + 2 + size + 2);
            }
        } else {
            self.body.append(&mut self.raw);
        }
        let mut out = vec![];
        while let Some(start) = find(&self.body, b"--frame\r\n") {
            let Some(hend) = find(&self.body[start..], b"\r\n\r\n").map(|i| start + i) else { break };
            let headers = String::from_utf8_lossy(&self.body[start + 9..hend]).to_ascii_lowercase();
            let len = headers
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .ok_or("a part without Content-Length")?;
            if len > FRAME_MAX {
                return Err("frame too large".into());
            }
            let data = hend + 4;
            if self.body.len() < data + len {
                break;
            }
            out.push(self.body[data..data + len].to_vec());
            self.body.drain(..data + len);
        }
        Ok(out)
    }
}

/// "agora", "há 12 s", "há 3 min": how long the agent has been still.
pub fn idle_label(ms: u64) -> String {
    let s = ms / 1000;
    if s < 5 {
        crate::i18n::tr("agora").to_string()
    } else if s < 60 {
        crate::i18n::trf("há {n} s", &[("n", &s.to_string())])
    } else if s < 3600 {
        crate::i18n::trf("há {n} min", &[("n", &(s / 60).to_string())])
    } else {
        crate::i18n::trf("há {n} h", &[("n", &(s / 3600).to_string())])
    }
}

// ---- the pane (beside the chat, where the doc opens) ----

use crate::i18n::{tr, trf};
use crate::md::semibold;
use crate::panels::Side;
use crate::theme::Palette;
use egui::{FontId, Sense, Stroke, vec2};

impl crate::App {
    /// Before the layout: the pane opens by itself when an agent starts to drive the browser for the open room (only
    /// over the doc, never over People or Arquivos), and closes again when that agent stops; any pane closes when the
    /// browser closes. A click on the top bar's Browser keeps it open.
    pub(crate) fn browser_frame(&mut self) {
        let Some(st) = self.browser.state() else { return }; // no hub with the live view: nothing changes
        let here = self.room_in_view() && st.room.is_some() && st.room == self.room_id;
        if st.active && !self.browser_was_active && here && self.nav.side.is_none() {
            self.browser_auto = Some(self.show_doc);
            self.nav.side = Some(Side::Browser);
            self.show_doc = true;
        }
        let shown = self.nav.side == Some(Side::Browser);
        if shown && (!st.open || (self.browser_auto.is_some() && !st.active)) {
            self.nav.side = None;
            if let Some(was) = self.browser_auto.take() {
                self.show_doc = was;
            }
        }
        if !shown {
            self.browser_auto = None;
        }
        // No room yet (the rooms still load): keep the transition, so the pane opens once the room is there.
        if self.room_id.is_some() || !st.active {
            self.browser_was_active = st.active;
        }
    }

    /// "Browser do agent": who drives it, the tab's title and URL, and the tab itself, live and view-only.
    pub(crate) fn browser_pane(&mut self, ui: &mut egui::Ui, p: &Palette) {
        crate::panels::pane_header(ui, tr("Browser do agent"), None, p);
        let st = self.browser.state().unwrap_or_default();
        let w = ui.available_width();
        // agent controlando (a lime dot) / agent parado há 2 min (grey)
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (dot, _) = ui.allocate_exact_size(vec2(8.0, 16.0), Sense::hover());
            ui.painter().circle_filled(dot.center(), 3.5, if st.active { p.success } else { p.muted_fg });
            let text = if st.active {
                let mut t = tr("agent controlando").to_string();
                if let Some(tool) = st.tool.as_deref().filter(|_| st.busy) {
                    t.push_str(&format!(" · {}", tool.trim_start_matches("preview_")));
                }
                t
            } else {
                trf("agent parado {when}", &[("when", &st.idle_ms.map(idle_label).unwrap_or_default())]).trim().to_string()
            };
            ui.label(egui::RichText::new(text).size(crate::ds::text::XS.size).color(if st.active { p.foreground } else { p.muted_fg }));
            // another room's agent: say which room
            if let Some(room) = st.room.as_deref().filter(|r| Some(*r) != self.room_id.as_deref()) {
                let title = self.rooms.iter().find(|r| r.room_id == room).map_or(room.to_string(), |r| r.title.clone());
                ui.label(egui::RichText::new(trf("em {room}", &[("room", &title)])).size(crate::ds::text::XS.size).color(p.muted_fg));
            }
        });
        ui.add_space(6.0);
        if let Some(tab) = &st.tab {
            let line = |ui: &mut egui::Ui, text: &str, font: FontId, color| {
                let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
                job.wrap = egui::text::TextWrapping::truncate_at_width(w);
                let g = ui.fonts_mut(|f| f.layout_job(job));
                let (r, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(r.min, g, color);
                resp
            };
            if !tab.title.is_empty() {
                line(ui, &tab.title, semibold(crate::ds::text::SM.size), p.foreground);
            }
            line(ui, &tab.url, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg).on_hover_text(&tab.url);
        }
        ui.add_space(10.0);
        // the tab, as wide as the pane, its own aspect
        let tex = self.browser.texture();
        let size = tex.as_ref().map_or(vec2(w, w * 10.0 / 16.0), |t| {
            let s = t.size_vec2();
            vec2(w, (w * s.y / s.x.max(1.0)).min(4.0 * w))
        });
        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
        self.hits.insert("browser_frame".into(), r);
        match tex {
            Some(t) => {
                egui::Image::new((t.id(), size)).corner_radius(crate::ds::radius::MD).paint_at(ui, r);
                ui.painter().rect_stroke(r, crate::ds::radius::MD, Stroke::new(1.0, p.border), egui::StrokeKind::Outside);
            }
            None => {
                ui.painter().rect(r, crate::ds::radius::MD, p.muted, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                let text = if st.tab.is_some() { tr("Conectando ao browser…") } else { tr("Nenhuma aba aberta.") };
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, text, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
            }
        }
        ui.add_space(8.0);
        ui.label(egui::RichText::new(tr("Só visualização: a janela do Chrome continua neste computador.")).size(crate::ds::text::XS.size).color(p.muted_fg));
    }
}
