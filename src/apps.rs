//! Room apps (`apps/<name>.html`): a native WKWebView over the doc pane, only while one is open.
//! The HTML is room content, so untrusted: no token, no navigation away, no new windows; its only channel is the
//! MCP Apps bridge (bridge.rs), which answers what the web's host answers and asks the person before any write.

use crate::api::Client;
use anyhow::{Result, anyhow, bail};
use serde_json::json;
use std::sync::mpsc::{Sender, SyncSender};
use std::sync::{Arc, Mutex};
use winit::raw_window_handle::HasWindowHandle;
#[cfg(target_os = "linux")]
pub use nowebview::{Rect, WebView};
#[cfg(not(target_os = "linux"))]
use wry::dpi::{LogicalPosition, LogicalSize};
#[cfg(not(target_os = "linux"))]
pub use wry::{Rect, WebView};
#[cfg(not(target_os = "linux"))]
use wry::{NewWindowResponse, WebViewBuilder};

/// Linux has no embedded webview: WebKitGTK would make the AppImage carry WebKit, its helper processes and gtk (what
/// the Tauri bundler did), and the menu bar app there never had one. A room's HTML app says so (`open`'s error);
/// native apps (JSON) and cards are egui and work. ponytail: wry + WebKitGTK (X11 child, gtk loop pumped per frame)
/// and an AppImage that ships WebKit, when Linux users need HTML apps.
#[cfg(target_os = "linux")]
mod nowebview {
    pub enum WebView {}
    pub struct Rect;
    impl WebView {
        pub fn set_visible(&self, _: bool) -> Result<(), ()> {
            match *self {}
        }
        pub fn set_bounds(&self, _: Rect) -> Result<(), ()> {
            match *self {}
        }
        pub fn evaluate_script(&self, _: &str) -> Result<(), ()> {
            match *self {}
        }
    }
}

/// The web's rule for a room app's name: `[\w.-]{1,60}`.
pub fn valid_name(n: &str) -> bool {
    (1..=60).contains(&n.len()) && n.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
}

/// An app's default arguments (shared/appArgs.ts parseAppArgs): `a=1&b=x%20y`, with or without its `?`. None: not
/// legal arguments; an empty map: none. They become the input of the app's opening tool call (bridge.rs).
pub fn parse_args(query: &str) -> Option<serde_json::Map<String, serde_json::Value>> {
    let text = query.strip_prefix('?').unwrap_or(query);
    let mut args = serde_json::Map::new();
    if text.is_empty() {
        return Some(args);
    }
    if text.len() > 1000 || text.chars().any(|c| c.is_whitespace() || c.is_control() || "|]#".contains(c)) {
        return None;
    }
    let parts: Vec<&str> = text.split('&').collect();
    if parts.len() > 20 {
        return None;
    }
    let key = |k: &str| {
        let mut cs = k.chars();
        (1..=64).contains(&k.len()) && cs.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && cs.all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) && k != "__proto__"
    };
    for part in parts {
        let (k, v) = part.split_once('=').filter(|(k, _)| !k.is_empty())?;
        let name = urlencoding_decode(k)?;
        let value = urlencoding_decode(&v.replace('+', " "))?;
        if !key(&name) || value.chars().count() > 500 || value.chars().any(|c| c.is_control()) || args.contains_key(&name) {
            return None;
        }
        args.insert(name, serde_json::Value::String(value));
    }
    Some(args)
}

/// `%xx` decoded as UTF-8 (decodeURIComponent); None: a broken escape.
fn urlencoding_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// `<tool>?<query>` split (shared/appArgs.ts splitAppRef): the tool and its arguments (None: illegal query).
pub fn split_ref(r: &str) -> (&str, Option<serde_json::Map<String, serde_json::Value>>) {
    match r.split_once('?') {
        Some((tool, q)) => (tool, parse_args(q)),
        None => (r, Some(serde_json::Map::new())),
    }
}

/// `[[app:<connection>/<tool>]]`, `[[app:room/<name>|m]]` alone on a line (web appMarkers.ts): (connection, tool with
/// its default arguments, `<tool>?a=b`). The doc's and a message's marker.
/// ponytail: line-based like md.rs, so in the doc a marker inside a code fence also becomes a button (messages skip
/// fences: marker_lines).
pub fn marker(line: &str) -> Option<(&str, &str)> {
    let inner = line.trim().strip_prefix("[[app:")?.strip_suffix("]]")?;
    let (conn, rest) = inner.split_once('/')?;
    let name = match rest.split_once('|') {
        Some((n, size)) if ["p", "m", "g"].contains(&size.to_ascii_lowercase().as_str()) => n,
        Some(_) => return None,
        None => rest,
    };
    let (bare, args) = split_ref(name);
    let conn_ok = valid_name(conn) && !conn.contains('.');
    (conn_ok && valid_name(bare) && args.is_some()).then_some((conn, name))
}

/// A room app's marker, `[[app:room/<name>?a=b|m]]`: its name with its arguments (OpenApp splits them off). A
/// connection's marker stays text in the doc.
pub fn doc_marker(line: &str) -> Option<&str> {
    marker(line).filter(|(c, _)| c.eq_ignore_ascii_case("room")).map(|(_, n)| n)
}

/// The lines of a message that are app markers (web messageApps.ts messageAppParts): a marker alone on its line,
/// outside a ``` / ~~~ fence. A marker inside a sentence or a fence stays text.
pub fn marker_lines(text: &str) -> Vec<usize> {
    if !text.contains("[[app:") {
        return vec![];
    }
    let mut fence = false;
    text.lines()
        .enumerate()
        .filter(|(_, l)| {
            let t = l.trim_start();
            if t.starts_with("```") || t.starts_with("~~~") {
                fence = !fence;
            }
            !fence && marker(l).is_some()
        })
        .map(|(i, _)| i)
        .collect()
}

/// A message's text with each marker line as "App: <tool>" (shared/appMarker.ts appMarkerText): previews and
/// notifications never show the raw marker.
pub fn marker_text(text: &str) -> std::borrow::Cow<'_, str> {
    let lines = marker_lines(text);
    if lines.is_empty() {
        return text.into();
    }
    text.lines()
        .enumerate()
        .map(|(i, l)| match marker(l) {
            Some((_, name)) if lines.contains(&i) => format!("App: {}", split_ref(name).0),
            _ => l.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
        .into()
}

/// How many app markers in the chat load live (the newest ones); the others wait for "Carregar app".
pub const LIVE_EMBEDS: usize = 3;

/// The newest LIVE_EMBEDS markers of `msgs` (id, marker lines; oldest first), as (message id, line index in the text).
pub fn live_embeds<'a>(msgs: impl DoubleEndedIterator<Item = (i64, &'a [usize])>) -> std::collections::HashSet<(i64, usize)> {
    msgs.rev().flat_map(|(id, lines)| lines.iter().rev().map(move |&i| (id, i))).take(LIVE_EMBEDS).collect()
}

/// The marker's height (web DocumentApp.svelte): `|p` 240, `|g` 680, else (`|m`, none) 420.
pub fn doc_height(line: &str) -> f32 {
    match doc_size(line) {
        'p' => 240.0,
        'g' => 680.0,
        _ => 420.0,
    }
}

/// `p`, `m` or `g` (none = `m`), as the web's documentAppMarkers.
pub fn doc_size(line: &str) -> char {
    let t = line.trim().to_ascii_lowercase();
    ['p', 'g'].into_iter().find(|c| t.ends_with(&format!("|{c}]]"))).unwrap_or('m')
}

/// The marker line with another size (web resizeDocumentApp): `[[app:room/x|g]]`.
pub fn doc_resized(line: &str, size: char) -> String {
    let t = line.trim().trim_end_matches("]]");
    let base = t.rsplit_once('|').filter(|(_, s)| s.len() == 1).map_or(t, |(b, _)| b);
    format!("{base}|{size}]]")
}

/// A pin of kind app (web pins/model.ts pinAppTarget): `<tool>` (a room app) or `<connection id>/<tool>`, the
/// connection 12 hex chars (or `room`). Some((None, tool)) for a room app.
pub fn pin_app(r: &str) -> Option<(Option<String>, String)> {
    // `?a=b` after the tool: its default arguments (web pins/model.ts splitAppRef), kept on the tool
    let (target, args) = split_ref(r);
    args?;
    let query = &r[target.len()..];
    let (conn, tool) = target.split_once('/').unwrap_or(("room", target));
    let hex12 = conn.len() == 12 && conn.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    let tool_ok = (1..=100).contains(&tool.len()) && tool.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
    (tool_ok && (conn == "room" || hex12)).then(|| ((conn != "room").then(|| conn.to_string()), format!("{tool}{query}")))
}

/// Where "Entrar" goes for a connection that wants you signed in on its server (web apps/model.ts `signinUrl`): the
/// browser, signed in on this server, goes to its consent page and comes back to the room's app.
pub fn signin_url(origin: &str, room: &str, cid: &str) -> String {
    format!("{}/api/books/{}/connections/{}/signin", origin.trim_end_matches('/'), crate::person::url_encode(room), crate::person::url_encode(cid))
}

/// An app's HTML and its tool (the host context's `toolInfo.tool`): a room's `apps/<name>.html` (conn None), else
/// the MCP app `name` of connection `conn`, as the person (`GET /api/books/<id>/connections/<cid>/ui?tool=`).
pub fn fetch_app(c: &Client, origin: &str, room: &str, conn: Option<&str>, name: &str) -> Result<(String, serde_json::Value)> {
    let name = split_ref(name).0;
    let Some(cid) = conn else {
        // 25 MB at most, as an app's audio (person.rs app_audio): the HTML is served from `decoapp://` (`open`), so
        // WebView2's 2 MB NavigateToString limit no longer applies
        let html = room_text(c, origin, room, &format!("apps/{name}.html"), 25 * 1024 * 1024)?;
        return Ok((html, json!({"name": name, "title": name, "inputSchema": {"type": "object"}})));
    };
    let path = format!("/api/books/{room}/connections/{cid}/ui?tool={}", crate::person::url_encode(name));
    let v = crate::person::saved(origin, |p| p.get(&path))?;
    let html = v["html"].as_str().ok_or_else(|| anyhow!("{name}: sem html"))?.to_string();
    Ok((html, v["tool"].clone()))
}

/// A room file by name as the person over HTTP, like the web (no CLI needed); the CLI's /mcp only when that fails
/// (no person session, an older server).
pub fn room_text(c: &Client, origin: &str, room: &str, file: &str, cap: usize) -> Result<String> {
    fetch_person(origin, room, file, cap).or_else(|e| fetch_text(c, room, file, cap).map_err(|e2| anyhow!("{e:#}; /mcp: {e2:#}")))
}

/// The web's way: the room's file list (`files.get` by `room.command`, newest first), then
/// `GET /api/books/<id>/files/<fid>`. The saved person session only: never opens a login.
fn fetch_person(origin: &str, room: &str, file: &str, cap: usize) -> Result<String> {
    let events = crate::person::saved(origin, |p| p.command(room, json!({"t": "files.get"})))?;
    let id = newest_named(&events, file).ok_or_else(|| anyhow!("{file} não está na sala"))?;
    let bytes = crate::person::get_bytes(origin, &format!("/api/books/{room}/files/{}", crate::person::url_encode(&id)))?;
    if bytes.len() > cap {
        bail!("{file} grande demais");
    }
    Ok(String::from_utf8(bytes)?)
}

/// The id of the first (newest) file named `file` (or its flattened `a_b` name) in the room's `files` event.
fn newest_named(events: &[serde_json::Value], file: &str) -> Option<String> {
    newest_id(events.iter().filter(|f| f["t"] == "files").flat_map(|f| f["files"].as_array().into_iter().flatten()), &[file])
}

/// The id of the room app `name`'s newest file (`apps/<name>.json` or `.html`) in a newest-first list of the room's
/// files (live state `files`): another id than the one loaded = re-uploaded.
pub fn app_file(files: &[serde_json::Value], name: &str) -> Option<String> {
    let name = split_ref(name).0;
    newest_id(files, &[&format!("apps/{name}.json"), &format!("apps/{name}.html")])
}

/// The Apps pane's room apps (web apps/model.ts roomApps): each HTML file `apps/<name>.html` once, the first of its
/// name in `files` (newest first), as (name, file). The `.json` native specs are not apps there.
pub fn room_apps(files: &[serde_json::Value]) -> Vec<(String, &serde_json::Value)> {
    let mut out: Vec<(String, &serde_json::Value)> = vec![];
    for f in files {
        let Some(name) = f["name"].as_str() else { continue };
        let tool = name.strip_prefix("apps/").and_then(|r| r.len().checked_sub(5).and_then(|n| r.get(n..).filter(|x| x.eq_ignore_ascii_case(".html")).map(|_| &r[..n])));
        let Some(tool) = tool.filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))) else { continue };
        if f["type"] == "text/html" && !out.iter().any(|(_, o)| o["name"] == name) {
            out.push((tool.to_string(), f));
        }
    }
    out
}

/// The id of the first file in `files` with one of `names`; the server may have flattened `/` to `_`.
fn newest_id<'a>(files: impl IntoIterator<Item = &'a serde_json::Value>, names: &[&str]) -> Option<String> {
    let flat: Vec<String> = names.iter().map(|n| n.replace('/', "_")).collect();
    files
        .into_iter()
        .find(|f| f["name"].as_str().is_some_and(|n| names.contains(&n) || flat.iter().any(|x| x == n)))
        .and_then(|f| f["id"].as_str().map(String::from))
}

/// The newest room file named `file`, read in full (at most `cap` chars).
/// The server flattens `/` to `_` in names it doesn't know (`data/x.json` → `data_x.json`): both match.
pub fn fetch_text(c: &Client, room: &str, file: &str, cap: usize) -> Result<String> {
    let flat = file.replace('/', "_");
    let found = c.call("search", json!({"room_id": room, "query": file}))?;
    let id = found["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|m| m["files"].as_array().into_iter().flatten())
        .find(|f| f["name"] == file || f["name"] == flat.as_str())
        .and_then(|f| f["id"].as_str())
        .ok_or_else(|| anyhow!("{file} não está na sala"))?
        .to_string();
    let mut text = String::new();
    let mut offset = 0;
    while text.len() <= cap {
        let v = c.call("get_file", json!({"room_id": room, "file_id": id, "offset": offset}))?;
        text.push_str(v["text"].as_str().unwrap_or_default());
        match v["next_offset"].as_u64() {
            Some(n) => offset = n,
            None => return Ok(text),
        }
    }
    bail!("{file} grande demais")
}

/// `r` in egui points; `zoom` = egui's zoom factor (points → window logical pixels).
#[cfg(not(target_os = "linux"))]
pub fn bounds(r: egui::Rect, zoom: f32) -> Rect {
    Rect {
        position: LogicalPosition::new(r.min.x * zoom, r.min.y * zoom).into(),
        size: LogicalSize::new(r.width() * zoom, r.height() * zoom).into(),
    }
}
#[cfg(target_os = "linux")]
pub fn bounds(_r: egui::Rect, _zoom: f32) -> Rect {
    Rect
}

/// An egui popup, menu or modal (an Area above the panels: Middle or Foreground) over `r`: a webview there would cover
/// it (AppKit draws it above egui's GL surface), so the caller hides it while that's open. Last frame's rects.
pub fn covered(ctx: &egui::Context, r: egui::Rect) -> bool {
    ctx.memory(|m| {
        m.areas()
            .visible_layer_ids()
            .into_iter()
            .filter(|l| matches!(l.order, egui::Order::Middle | egui::Order::Foreground))
            .filter_map(|l| m.area_rect(l.id))
            .any(|a| a.intersects(r))
    })
}

/// Gui, Dec 2026: an inline app (doc or message) is covered while the doc or chat under it scrolls, so a scroll that
/// brings it under the pointer goes on instead of stopping in the app; it takes the wheel again once the scroll ends
/// (no wheel for this long).
pub const SCROLL_COVER_SECS: f32 = 0.25;

/// Whether the inline apps are covered this pass: a wheel reached egui (the doc, the chat, their cover) just now.
pub fn scroll_cover(ctx: &egui::Context) -> bool {
    let left = SCROLL_COVER_SECS - ctx.input(|i| i.time_since_last_scroll());
    if left > 0.0 {
        ctx.request_repaint_after(std::time::Duration::from_secs_f32(left)); // to uncover when it ends
    }
    left > 0.0
}

/// A doc's inline app sits in this NSView, the part of the doc that shows it: the webview (its child, full size) is cut
/// at its edges, so a half-scrolled app never draws over the doc bar or out of the pane. Leaves the window on drop.
/// The second view, over the webview while a scroll goes on (`cover`), takes the wheel and passes it up the
/// responder chain (NSResponder's default) to eframe's view: the scroll under it goes on.
#[cfg(target_os = "macos")]
pub struct Clip(objc2::rc::Retained<objc2_app_kit::NSView>, objc2::rc::Retained<objc2_app_kit::NSView>);

/// Windows and Linux: no clipping view yet, so a doc's inline app stays its "▶ Abrir" button (it opens in the pane).
/// ponytail: a child HWND / GtkFixed would clip it the same way, when inline apps matter there.
#[cfg(not(target_os = "macos"))]
pub enum Clip {}

#[cfg(not(target_os = "macos"))]
impl Clip {
    pub fn new(_parent: &impl HasWindowHandle) -> Option<Self> {
        None
    }
    pub fn place(&self, _view: &WebView, _full: egui::Rect, _vis: Option<egui::Rect>, _zoom: f32) {
        match *self {}
    }
    pub fn place_frame(&self, _vis: egui::Rect, _zoom: f32) {
        match *self {}
    }
    pub fn cover(&self, _on: bool) {
        match *self {}
    }
}

#[cfg(not(target_os = "macos"))]
impl HasWindowHandle for Clip {
    fn window_handle(&self) -> Result<winit::raw_window_handle::WindowHandle<'_>, winit::raw_window_handle::HandleError> {
        match *self {}
    }
}

#[cfg(target_os = "macos")]
impl Clip {
    pub fn new(parent: &impl HasWindowHandle) -> Option<Self> {
        use objc2::MainThreadOnly;
        use objc2_app_kit::NSView;
        let winit::raw_window_handle::RawWindowHandle::AppKit(h) = parent.window_handle().ok()?.as_raw() else { return None };
        let mtm = objc2::MainThreadMarker::new()?;
        // SAFETY: the handle's ns_view is eframe's live content view (main thread, inside its frame).
        let root: &NSView = unsafe { h.ns_view.cast().as_ref() };
        let view = NSView::initWithFrame(NSView::alloc(mtm), objc2_foundation::NSRect::ZERO);
        view.setWantsLayer(true);
        view.setClipsToBounds(true);
        root.addSubview(&view);
        let cover = NSView::initWithFrame(NSView::alloc(mtm), objc2_foundation::NSRect::ZERO);
        cover.setAutoresizingMask(objc2_app_kit::NSAutoresizingMaskOptions::ViewWidthSizable | objc2_app_kit::NSAutoresizingMaskOptions::ViewHeightSizable);
        Some(Self(view, cover))
    }

    /// The cover over the webview (`on`) or not. Added on first use, over the webview built after this view.
    pub fn cover(&self, on: bool) {
        if on && unsafe { self.1.superview() }.is_none() {
            self.1.setFrame(self.0.bounds());
            self.0.addSubview(&self.1);
        }
        self.1.setHidden(!on);
    }

    /// Shows the part `vis` (egui points) of the app whose whole rect is `full`; None hides it.
    pub fn place(&self, view: &WebView, full: egui::Rect, vis: Option<egui::Rect>, zoom: f32) {
        let Some(vis) = vis else { return self.0.setHidden(true) };
        self.place_frame(vis, zoom);
        // the webview's bounds are relative to this view (wry flips them)
        let _ = view.set_bounds(bounds(full.translate(-vis.min.to_vec2()), zoom));    }

    /// This view over `vis` (egui points), shown.
    pub fn place_frame(&self, vis: egui::Rect, zoom: f32) {
        use objc2_foundation::{NSPoint, NSRect, NSSize};
        let Some(root) = (unsafe { self.0.superview() }) else { return };
        let (x, y, w, h) = ((vis.min.x * zoom) as f64, (vis.min.y * zoom) as f64, (vis.width() * zoom) as f64, (vis.height() * zoom) as f64);
        let y = if root.isFlipped() { y } else { root.frame().size.height - y - h };
        self.0.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)));
        self.0.setHidden(false);
    }
}

#[cfg(target_os = "macos")]
impl HasWindowHandle for Clip {
    fn window_handle(&self) -> Result<winit::raw_window_handle::WindowHandle<'_>, winit::raw_window_handle::HandleError> {
        use winit::raw_window_handle::{AppKitWindowHandle, RawWindowHandle, WindowHandle};
        let raw = RawWindowHandle::AppKit(AppKitWindowHandle::new(std::ptr::NonNull::from(&*self.0).cast()));
        // SAFETY: the view lives as long as self.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

#[cfg(target_os = "macos")]
impl Drop for Clip {
    fn drop(&mut self) {
        self.0.removeFromSuperview();
    }
}

/// Where WebView2 keeps its profile: `%LOCALAPPDATA%\deco-chat-desktop\webview2`. Without one it goes beside the
/// exe, and an install under Program Files can't write there: every webview failed with `0x80070005` (Acesso negado).
/// wry reads the context only while building, and macOS (WKWebView) ignores it.
#[cfg(not(target_os = "linux"))]
fn web_context() -> wry::WebContext {
    wry::WebContext::new(dirs::cache_dir().map(|d| d.join("deco-chat-desktop").join("webview2")))
}

/// A WKWebView as a subview of eframe's own window (no second window, no browser engine of ours).
/// The HTML is served from `decoapp://<random>.localhost/` (`APP_SCHEME`), an origin of this opening alone: it can't
/// read deco.chat cookies or call our APIs with a session, and two apps (or two openings of one) never share storage.
/// Not `with_html`: WebView2's NavigateToString refuses a string over 2 MB (0x80070057), so a big app never opened on
/// Windows. The only way out is the MCP Apps bridge (src/bridge.rs): the page's `parent.postMessage` of JSON-RPC goes
/// to `ipc` as text, and the host's answers come back as `message` events (`reply`).
/// Windows: WebView2 (the Edge runtime Windows 10/11 ship). Linux: none (`nowebview`).
#[cfg(not(target_os = "linux"))]
pub fn open(parent: &impl HasWindowHandle, html: String, r: Rect, ipc: Sender<String>, ctx: egui::Context) -> wry::Result<WebView> {
    let host = format!("{}.localhost", crate::actions::hex_id(32));
    let url = scheme_url(APP_SCHEME, &host, "/");
    let html = html.into_bytes();
    let mut web = web_context();
    let (links, wake) = (ipc.clone(), ctx.clone());
    WebViewBuilder::new_with_web_context(&mut web)
        .with_custom_protocol(APP_SCHEME.into(), move |_, req| app_page(&host, &html, req.uri()))
        .with_url(&url)
        .with_bounds(r)
        // the web's AppFrame `allow="autoplay"`: a room app's audio or video (its room's files through deco_chat_file,
        // the site's songs at https://www.decocms.com) plays without a click in the frame
        .with_autoplay(true)
        .with_incognito(true)
        .with_devtools(false)
        .with_initialization_script(crate::bridge::INIT_JS)
        .with_ipc_handler({
            let url = url.clone();
            move |req| {
                // only from this opening's origin (a frame of another origin inside the app is not the app); ponytail:
                // 1 MB per message; the host checks everything else (bridge.rs)
                if req.uri().to_string().starts_with(&url) && req.body().len() <= 1_000_000 && ipc.send(req.into_body()).is_ok() {
                    ctx.request_repaint();
                }
            }
        })
        // its own page (or an anchor in it), else only about: (srcdoc frames); links and redirects stay put
        .with_navigation_handler(move |to| own_page(&url, &to) || to.starts_with("about:"))
        // `<a target="_blank">` and window.open: no window here, the bridge's ui/open-link instead (asked, then the
        // browser; http/https only), as the web's popup of a connection app opens a browser tab
        .with_new_window_req_handler(move |url, _| {
            let msg = serde_json::json!({"jsonrpc": "2.0", "id": "deco-new-window", "method": "ui/open-link", "params": {"url": url}});
            if links.send(msg.to_string()).is_ok() {
                wake.request_repaint();
            }
            NewWindowResponse::Deny
        })
        .build_child(parent)
}

/// `build_as_child`, without the leak of a failed build. wry 0.58's WebView2 (`new_in_hwnd`) makes its container first,
/// a visible child window at the webview's bounds, and a later failure (the controller, `NavigateToString` refusing the
/// HTML…) returns the error without destroying it: on Windows it stayed over the pane after "Não deu para abrir o
/// app.", showing that spot's last pixels ("Carregando app…") on every tab and eating the clicks there. A failed build
/// destroys the containers it left.
#[cfg(not(target_os = "linux"))]
trait BuildChild {
    fn build_child(self, parent: &impl HasWindowHandle) -> wry::Result<WebView>;
}
#[cfg(not(target_os = "linux"))]
impl BuildChild for WebViewBuilder<'_> {
    #[cfg(not(windows))]
    fn build_child(self, parent: &impl HasWindowHandle) -> wry::Result<WebView> {
        self.build_as_child(parent)
    }
    #[cfg(windows)]
    fn build_child(self, parent: &impl HasWindowHandle) -> wry::Result<WebView> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyWindow, FindWindowExW};
        use winit::raw_window_handle::RawWindowHandle;
        let Ok(RawWindowHandle::Win32(h)) = parent.window_handle().map(|w| w.as_raw()) else { return self.build_as_child(parent) };
        let parent_hwnd = h.hwnd.get() as windows_sys::Win32::Foundation::HWND;
        let class: Vec<u16> = "WRY_WEBVIEW\0".encode_utf16().collect();
        // wry's containers among the window's children (one per open webview)
        let containers = || {
            let mut out = vec![];
            let mut after = std::ptr::null_mut();
            loop {
                // SAFETY: plain Win32 lookups on our own window; `class` is NUL-terminated and outlives the call
                after = unsafe { FindWindowExW(parent_hwnd, after, class.as_ptr(), std::ptr::null()) };
                if after.is_null() {
                    return out;
                }
                out.push(after);
            }
        };
        let before = containers();
        let r = self.build_as_child(parent);
        if r.is_err() {
            for w in containers().into_iter().filter(|w| !before.contains(w)) {
                // SAFETY: a child window of ours that no WebView owns (the failed build's)
                unsafe { DestroyWindow(w) };
            }
        }
        r
    }
}

/// The scheme a room app's HTML is served from (`open`), one host per opening.
#[cfg(not(target_os = "linux"))]
const APP_SCHEME: &str = "decoapp";

/// `open`'s scheme handler: this opening's page at `/` of its own host, and nothing else (another path, another
/// opening's host: 404). No files, no network.
#[cfg(not(target_os = "linux"))]
fn app_page(host: &str, html: &[u8], uri: &wry::http::Uri) -> wry::http::Response<std::borrow::Cow<'static, [u8]>> {
    let res = wry::http::Response::builder();
    if uri.host() == Some(host) && uri.path() == "/" {
        res.header("Content-Type", "text/html; charset=utf-8").body(std::borrow::Cow::Owned(html.to_vec()))
    } else {
        res.status(404).body(std::borrow::Cow::Borrowed(&[][..]))
    }
    .unwrap_or_default()
}

/// A custom scheme's URL as its webview sees it: wry serves `<scheme>://<host><path>` as is on macOS and as
/// `http://<scheme>.<host><path>` on Windows (WebView2). A `.localhost` host keeps it a secure context there.
#[cfg(not(target_os = "linux"))]
fn scheme_url(scheme: &str, host: &str, path: &str) -> String {
    if cfg!(windows) { format!("http://{scheme}.{host}{path}") } else { format!("{scheme}://{host}{path}") }
}

/// `to` is the page at `url`, or an anchor in it.
#[cfg(not(target_os = "linux"))]
fn own_page(url: &str, to: &str) -> bool {
    to.strip_prefix(url).is_some_and(|rest| rest.is_empty() || rest.starts_with('#'))
}

/// A live pin's site (web LiveFrame's `<iframe sandbox="allow-scripts allow-forms allow-same-origin allow-popups"
/// referrerpolicy="no-referrer">`): its own origin and navigation, nothing kept (incognito), no bridge; a new window it
/// opens goes to the browser.
#[cfg(not(target_os = "linux"))]
pub fn open_site(parent: &impl HasWindowHandle, url: &str, r: Rect) -> wry::Result<WebView> {
    let mut web = web_context();
    WebViewBuilder::new_with_web_context(&mut web)
        .with_url(url)
        .with_bounds(r)
        .with_incognito(true)
        .with_devtools(false)
        .with_navigation_handler(|url| url.starts_with("https://") || url.starts_with("http://") || url.starts_with("about:"))
        .with_new_window_req_handler(|url, _| {
            if url.starts_with("https://") || url.starts_with("http://") {
                let _ = crate::open_url(&url);
            }
            NewWindowResponse::Deny
        })
        .build_child(parent)
}

/// A video file's page in its webview: the player on black, filling it (web `<video controls preload=metadata>`).
#[cfg(not(target_os = "linux"))]
const VIDEO_PAGE: &str = "<!doctype html><meta name=color-scheme content=dark><style>html,body{margin:0;height:100%;background:#000}video{display:block;width:100%;height:100%;object-fit:contain}</style><video controls autoplay playsinline preload=metadata src=media></video>";

/// One `Range: bytes=a-b` request on `bytes` (RFC 9110 §14): (status, Content-Range, body). No range or one that
/// can't be read: the whole (200); past the end: 416 with `bytes */len`.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub fn ranged(bytes: &[u8], range: Option<&str>) -> (u16, Option<String>, Vec<u8>) {
    let len = bytes.len();
    let Some(spec) = range.and_then(|r| r.trim().strip_prefix("bytes=")).filter(|s| !s.contains(',')) else { return (200, None, bytes.to_vec()) };
    let Some((a, b)) = spec.split_once('-') else { return (200, None, bytes.to_vec()) };
    let (start, end) = match (a.trim().parse::<usize>().ok(), b.trim().parse::<usize>().ok()) {
        (Some(s), Some(e)) => (s, e.min(len.saturating_sub(1))),
        (Some(s), None) if b.trim().is_empty() => (s, len.saturating_sub(1)),
        // the last n bytes
        (None, Some(n)) if a.trim().is_empty() => (len.saturating_sub(n), len.saturating_sub(1)),
        _ => return (200, None, bytes.to_vec()),
    };
    if start >= len || start > end {
        return (416, Some(format!("bytes */{len}")), vec![]);
    }
    (206, Some(format!("bytes {start}-{end}/{len}")), bytes[start..=end].to_vec())
}

/// The scheme a message file is served from in its webview (`open_file`): its own origin, never deco.chat's.
#[cfg(not(target_os = "linux"))]
const FILE_SCHEME: &str = "decofile";

/// The file's URL in its webview (`scheme_url`).
#[cfg(not(target_os = "linux"))]
fn file_url() -> String {
    scheme_url(FILE_SCHEME, "localhost", "/file")
}

/// A message's HTML page or PDF in a webview, as the web's `<iframe sandbox="allow-scripts">`: its bytes from a
/// scheme of its own (no deco.chat origin, cookies or session), scripts on, no bridge, no navigation off its own URL
/// (not even about:), no new windows, nothing kept (incognito), and no network: its images, styles and fonts only
/// from itself or inline. Its one message out is Esc (`esc`, one slot), so a focused page still closes the viewer.
#[cfg(not(target_os = "linux"))]
pub fn open_file(parent: &impl HasWindowHandle, bytes: Arc<Vec<u8>>, mime: &str, r: Rect, esc: SyncSender<String>, ctx: egui::Context) -> wry::Result<WebView> {
    let mime = mime.to_string();
    let mut web = web_context();
    WebViewBuilder::new_with_web_context(&mut web)
        .with_custom_protocol(FILE_SCHEME.into(), move |_, req| {
            // a video: a page with its player (web `<video controls>`), the bytes at /media with byte ranges (what
            // WebKit's player asks for)
            if mime.starts_with("video/") {
                return if req.uri().path() == "/media" {
                    let range = req.headers().get("range").and_then(|h| h.to_str().ok());
                    let (status, span, body) = ranged(&bytes, range);
                    let mut res = wry::http::Response::builder().status(status).header("Content-Type", mime.as_str()).header("Accept-Ranges", "bytes");
                    if let Some(span) = span {
                        res = res.header("Content-Range", span);
                    }
                    res.body(std::borrow::Cow::Owned(body)).unwrap_or_default()
                } else {
                    wry::http::Response::builder()
                        .header("Content-Type", "text/html; charset=utf-8")
                        .header("Content-Security-Policy", "default-src 'none'; media-src 'self'; style-src 'unsafe-inline'")
                        .body(std::borrow::Cow::Owned(VIDEO_PAGE.as_bytes().to_vec()))
                        .unwrap_or_default()
                };
            }
            let res = wry::http::Response::builder().header("Content-Type", mime.as_str());
            // the page reaches no network (no beacon of who opened it, no request into the LAN): only itself and
            // inline/data/blob resources. A PDF goes without: WebKit's PDF view is a plugin document a CSP blanks, and
            // it runs no page scripts.
            let res = if mime == "application/pdf" {
                res
            } else {
                res.header("Content-Security-Policy", "default-src 'self' data: blob: 'unsafe-inline' 'unsafe-eval'; img-src 'self' data: blob:; style-src 'self' data: blob: 'unsafe-inline'; font-src 'self' data: blob:; connect-src 'self' data: blob:; media-src 'self' data: blob:; frame-src 'self' data: blob:; form-action 'none'")
            };
            res.body(std::borrow::Cow::Owned(bytes.to_vec()))
                .unwrap_or_default()
        })
        .with_url(file_url())
        .with_bounds(r)
        .with_incognito(true)
        .with_devtools(false)
        .with_initialization_script("addEventListener('keydown',e=>{if(e.key==='Escape')window.ipc.postMessage('esc')},true)")
        .with_ipc_handler(move |req| {
            // a full slot is already an Esc on its way: nothing more to wake for
            if req.body() == "esc" && esc.try_send("esc".into()).is_ok() {
                ctx.request_repaint();
            }
        })
        // its own URL, or an anchor in it (a report's table of contents)
        .with_navigation_handler(|url| own_page(&file_url(), &url))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .build_child(parent)
}

#[cfg(target_os = "linux")]
pub fn open_file(_parent: &impl HasWindowHandle, _bytes: Arc<Vec<u8>>, _mime: &str, _r: Rect, _esc: SyncSender<String>, _ctx: egui::Context) -> Result<WebView> {
    bail!("sem webview no Linux")
}

/// `covered`, leaving out the layers the webview itself sits in (a viewer dialog and its overlay).
/// With layers of its own (a full-window dialog), only what is on top of them counts: everything under the dialog
/// overlaps it too. The top layer is sampled at the rect's corners and center.
pub fn covered_by_other(ctx: &egui::Context, r: egui::Rect, own: &[egui::LayerId]) -> bool {
    if !own.is_empty() {
        let inner = r.shrink(2.0);
        return [inner.left_top(), inner.right_top(), inner.left_bottom(), inner.right_bottom(), inner.center()]
            .into_iter()
            .any(|at| ctx.layer_id_at(at).is_some_and(|l| !own.contains(&l) && l.order >= egui::Order::Foreground));
    }
    ctx.memory(|m| {
        m.areas()
            .visible_layer_ids()
            .into_iter()
            .filter(|l| !own.contains(l) && matches!(l.order, egui::Order::Middle | egui::Order::Foreground))
            .filter_map(|l| m.area_rect(l.id))
            .any(|a| a.intersects(r))
    })
}

#[cfg(target_os = "linux")]
pub fn open(_parent: &impl HasWindowHandle, _html: String, _r: Rect, _ipc: Sender<String>, _ctx: egui::Context) -> Result<WebView> {
    bail!("apps HTML ainda não abrem no Linux (use o navegador)")
}

/// A host message (JSON-RPC) to the page, as a `message` event from `parent` (the bridge's init script).
#[cfg(not(target_os = "linux"))]
pub fn reply(view: &WebView, msg: &serde_json::Value) {
    // serde_json's output is a valid JS expression (strings escaped); nothing else is spliced in
    let _ = view.evaluate_script(&format!("window.__decoHost&&window.__decoHost({msg})"));
}

/// Scripted runs (probes, screenshots): the page's answer to `js` lands in the returned cell (JSON text).
#[cfg(not(target_os = "linux"))]
pub fn eval(view: &WebView, js: &str) -> Arc<Mutex<Option<String>>> {
    let cell = Arc::new(Mutex::new(None));
    let out = cell.clone();
    let _ = view.evaluate_script_with_callback(js, move |s| *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(s));
    cell
}

/// The webview's own pixels as a PNG (WKWebView takeSnapshot): screenshots without Screen Recording permission.
/// The PNG lands in the returned cell once WebKit has drawn it (on the main thread, a few frames later).
#[cfg(target_os = "macos")]
pub fn snapshot(view: &WebView) -> Arc<Mutex<Option<Vec<u8>>>> {
    use block2::RcBlock;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use wry::WebViewExtMacOS;
    let cell = Arc::new(Mutex::new(None));
    let out = cell.clone();
    let block = RcBlock::new(move |img: *mut AnyObject, _err: *mut AnyObject| {
        if img.is_null() {
            return;
        }
        // SAFETY: NSImage → TIFF → NSBitmapImageRep → PNG NSData, all Foundation/AppKit calls on live objects.
        let png = unsafe {
            let tiff: *mut AnyObject = msg_send![img, TIFFRepresentation];
            let rep: *mut AnyObject = msg_send![class!(NSBitmapImageRep), imageRepWithData: tiff];
            if rep.is_null() {
                return;
            }
            let props: *mut AnyObject = msg_send![class!(NSDictionary), dictionary];
            let data: *mut AnyObject = msg_send![rep, representationUsingType: 4usize, properties: props]; // NSBitmapImageFileTypePNG
            if data.is_null() {
                return;
            }
            let len: usize = msg_send![data, length];
            let ptr: *const u8 = msg_send![data, bytes];
            std::slice::from_raw_parts(ptr, len).to_vec()
        };
        *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(png);
    });
    let wk = view.webview();
    let none: *mut AnyObject = std::ptr::null_mut();
    // SAFETY: a nil configuration snapshots the visible bounds; WebKit copies the block.
    let _: () = unsafe { msg_send![&*wk, takeSnapshotWithConfiguration: none, completionHandler: &*block] };
    cell
}

/// Windows: no webview snapshot (an empty PNG, so a screenshot run doesn't wait for one; the frame stays egui's,
/// with a hole where the webview is).
#[cfg(windows)]
pub fn snapshot(_view: &WebView) -> Arc<Mutex<Option<Vec<u8>>>> {
    Arc::new(Mutex::new(Some(vec![])))
}

#[cfg(target_os = "linux")]
pub fn reply(view: &WebView, _msg: &serde_json::Value) {
    match *view {}
}
#[cfg(target_os = "linux")]
pub fn eval(view: &WebView, _js: &str) -> Arc<Mutex<Option<String>>> {
    match *view {}
}
#[cfg(target_os = "linux")]
pub fn snapshot(view: &WebView) -> Arc<Mutex<Option<Vec<u8>>>> {
    match *view {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_video_is_served_by_byte_ranges() {
        let b: Vec<u8> = (0..10).collect();
        assert_eq!(ranged(&b, None), (200, None, b.clone()));
        assert_eq!(ranged(&b, Some("bytes=0-1")), (206, Some("bytes 0-1/10".into()), vec![0, 1]));
        assert_eq!(ranged(&b, Some("bytes=8-")), (206, Some("bytes 8-9/10".into()), vec![8, 9]));
        assert_eq!(ranged(&b, Some("bytes=-3")), (206, Some("bytes 7-9/10".into()), vec![7, 8, 9]));
        assert_eq!(ranged(&b, Some("bytes=5-99")).1, Some("bytes 5-9/10".into()));
        assert_eq!(ranged(&b, Some("bytes=10-")), (416, Some("bytes */10".into()), vec![]));
        assert_eq!(ranged(&b, Some("bytes=0-1,4-5")).0, 200);
        assert_eq!(ranged(&b, Some("items=0-1")).0, 200);
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn an_app_is_served_only_its_own_page() {
        let at = |u: &str| app_page("ab12.localhost", b"<p>hi", &u.parse().unwrap());
        let ok = at("decoapp://ab12.localhost/");
        assert_eq!(ok.status(), 200);
        assert_eq!(ok.body().as_ref(), b"<p>hi");
        for other in ["decoapp://ab12.localhost/x", "decoapp://cd34.localhost/", "decoapp://localhost/"] {
            assert_eq!(at(other).status(), 404, "{other}");
        }
        let url = scheme_url(APP_SCHEME, "ab12.localhost", "/");
        assert!(own_page(&url, &url) && own_page(&url, &format!("{url}#top")));
        assert!(!own_page(&url, &format!("{url}x")) && !own_page(&url, &scheme_url(APP_SCHEME, "cd34.localhost", "/")));
        assert!(!own_page(&url, "https://example.com/"));
    }

    #[test]
    fn default_arguments_read_as_the_web_reads_them() {
        assert_eq!(serde_json::Value::Object(parse_args("org=acme&site=my%20shop").unwrap()), json!({"org": "acme", "site": "my shop"}));
        assert_eq!(parse_args("?a=x+y").unwrap()["a"], "x y");
        assert!(parse_args("").unwrap().is_empty());
        for bad in ["a", "=x", "a=1&a=2", "1a=x", "a=b c", "a=%zz", "__proto__=x"] {
            assert!(parse_args(bad).is_none(), "{bad}");
        }
        // a doc marker, a pin and a link keep them on the tool; the bridge splits them off
        assert_eq!(doc_marker("[[app:room/chart?org=acme|m]]"), Some("chart?org=acme"));
        assert_eq!(doc_marker("[[app:room/chart?a b]]"), None);
        // a connection's marker: a message shows it (its "Abrir" button), the doc leaves it as text
        assert_eq!(marker("[[app:0123456789ab/vendas?mes=12|g]]"), Some(("0123456789ab", "vendas?mes=12")));
        assert_eq!(doc_marker("[[app:0123456789ab/vendas]]"), None);
        assert_eq!(marker("[[app:../x]]"), None);
        assert_eq!(marker("veja [[app:room/x]]"), None);
        assert_eq!(pin_app("a1b2c3d4e5f6/report?org=acme"), Some((Some("a1b2c3d4e5f6".into()), "report?org=acme".into())));
        assert_eq!(pin_app("report?bad"), None);
        let (b, _) = crate::bridge::Bridge::new(Some("a1b2c3d4e5f6".into()), "report?org=acme".into());
        assert_eq!((b.tool.as_str(), b.args.clone()), ("report", json!({"org": "acme"})));
        assert_eq!(app_file(&[], "chart?org=acme"), None);
    }

    /// decocms/chat#1687: a `[[app:…]]` line alone in a message is an embed; one inside a sentence or a fence is text.
    #[test]
    fn message_app_marker_alone_on_its_line() {
        let text = "Olha o painel:\n[[app:room/painel|p]]\n  [[app:0123456789ab/vendas?mes=12]]  \nveja [[app:room/x]] aqui\n```\n[[app:room/code]]\n```";
        assert_eq!(marker_lines(text), vec![1, 2]);
        assert!(marker_lines("veja [[app:room/painel]] aqui").is_empty());
        assert!(marker_lines("[[app:room/painel]] e mais").is_empty());
        assert_eq!(marker_text("oi\n[[app:room/painel|g]]"), "oi\nApp: painel");
        assert_eq!(marker_text("veja [[app:room/x]]"), "veja [[app:room/x]]");
    }

    #[test]
    fn newest_three_embeds_load_live() {
        let msgs = [(1, "[[app:room/a]]"), (2, "texto"), (3, "oi\n[[app:room/b|p]]\n[[app:c1/t]]"), (4, "[[app:room/d|g]]")];
        let lines: Vec<(i64, Vec<usize>)> = msgs.iter().map(|(id, t)| (*id, marker_lines(t))).collect();
        let live = live_embeds(lines.iter().map(|(id, l)| (*id, l.as_slice())));
        assert_eq!(live, [(4, 0), (3, 2), (3, 1)].into_iter().collect());
        assert!(!live.contains(&(1, 0)), "the 4th newest waits for Carregar app");
    }

    /// Gui, Dec 2026: an inline app doesn't take the wheel while the doc or chat scrolls (it would stop the scroll that
    /// brought it under the pointer), and does once the scroll has ended.
    #[test]
    fn inline_apps_are_covered_while_a_scroll_goes_on() {
        let ctx = egui::Context::default();
        let pass = |time: f64, events: Vec<egui::Event>| {
            let mut full = ctx.run_ui(egui::RawInput { time: Some(time), events, ..Default::default() }, |_| {});
            full.textures_delta.clear();
            scroll_cover(&ctx)
        };
        assert!(!pass(1.0, vec![]), "no scroll yet: the app takes the wheel");
        let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -6.0), phase: egui::TouchPhase::Move, modifiers: Default::default() };
        assert!(pass(2.0, vec![wheel]), "the wheel just went to the list: covered");
        assert!(pass(2.1, vec![]), "still scrolling (a trackpad's events come up to ~70 ms apart)");
        assert!(!pass(2.0 + f64::from(SCROLL_COVER_SECS) + 0.05, vec![]), "the scroll ended: the app takes the wheel again");
    }
}
