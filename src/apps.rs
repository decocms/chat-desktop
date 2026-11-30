//! Room apps (`apps/<name>.html`): a native WKWebView over the doc pane, only while one is open.
//! The HTML is room content, so untrusted: no token, no navigation away, no new windows; its only channel is the
//! MCP Apps bridge (bridge.rs), which answers what the web's host answers and asks the person before any write.

use crate::api::Client;
use anyhow::{Result, anyhow, bail};
use serde_json::json;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::raw_window_handle::HasWindowHandle;
use wry::{NewWindowResponse, WebView, WebViewBuilder};

/// The web's rule for a room app's name: `[\w.-]{1,60}`.
pub fn valid_name(n: &str) -> bool {
    (1..=60).contains(&n.len()) && n.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
}

/// `[[app:room/<name>]]` or `[[app:room/<name>|m]]` alone on a line: the web's doc marker.
/// ponytail: line-based like md.rs, so a marker inside a code fence also becomes a button.
pub fn doc_marker(line: &str) -> Option<&str> {
    let inner = line.trim().strip_prefix("[[app:")?.strip_suffix("]]")?;
    let (conn, rest) = inner.split_once('/')?;
    let name = match rest.split_once('|') {
        Some((n, size)) if ["p", "m", "g"].contains(&size.to_ascii_lowercase().as_str()) => n,
        Some(_) => return None,
        None => rest,
    };
    (conn.eq_ignore_ascii_case("room") && valid_name(name)).then_some(name)
}

/// A pin of kind app (web pins/model.ts pinAppTarget): `<tool>` (a room app) or `<connection id>/<tool>`, the
/// connection 12 hex chars (or `room`). Some((None, tool)) for a room app.
pub fn pin_app(r: &str) -> Option<(Option<String>, String)> {
    let (conn, tool) = r.split_once('/').unwrap_or(("room", r));
    let hex12 = conn.len() == 12 && conn.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    let tool_ok = (1..=100).contains(&tool.len()) && tool.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
    (tool_ok && (conn == "room" || hex12)).then(|| ((conn != "room").then(|| conn.to_string()), tool.to_string()))
}

/// app_open's card button links to `#app:room/<name>`.
pub fn card_link(url: &str) -> Option<&str> {
    url.strip_prefix("#app:room/").filter(|n| valid_name(n))
}

/// An app's HTML and its tool (the host context's `toolInfo.tool`): a room's `apps/<name>.html` (conn None), else
/// the MCP app `name` of connection `conn`, as the person (`GET /api/books/<id>/connections/<cid>/ui?tool=`).
pub fn fetch_app(c: &Client, origin: &str, room: &str, conn: Option<&str>, name: &str) -> Result<(String, serde_json::Value)> {
    let Some(cid) = conn else {
        // ponytail: ~2 MB at most; raise when real apps get bigger.
        let html = room_text(c, origin, room, &format!("apps/{name}.html"), 2_000_000)?;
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

/// The web's way: the room's file list (`files.get` on the room socket, newest first), then
/// `GET /api/books/<id>/files/<fid>`. The saved person session only: never opens a login.
fn fetch_person(origin: &str, room: &str, file: &str, cap: usize) -> Result<String> {
    let frames = crate::person::saved(origin, |p| p.command(room, "main", json!({"t": "files.get"})))?;
    let id = newest_named(&frames, file).ok_or_else(|| anyhow!("{file} não está na sala"))?;
    let bytes = crate::person::get_bytes(origin, &format!("/api/books/{room}/files/{}", crate::person::url_encode(&id)))?;
    if bytes.len() > cap {
        bail!("{file} grande demais");
    }
    Ok(String::from_utf8(bytes)?)
}

/// The id of the first (newest) file named `file` (or its flattened `a_b` name) in the socket's `files` frame.
fn newest_named(frames: &[serde_json::Value], file: &str) -> Option<String> {
    let flat = file.replace('/', "_");
    frames
        .iter()
        .filter(|f| f["method"] == "files")
        .flat_map(|f| f["params"]["files"].as_array().into_iter().flatten())
        .find(|f| f["name"] == file || f["name"] == flat.as_str())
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
pub fn bounds(r: egui::Rect, zoom: f32) -> wry::Rect {
    wry::Rect {
        position: LogicalPosition::new(r.min.x * zoom, r.min.y * zoom).into(),
        size: LogicalSize::new(r.width() * zoom, r.height() * zoom).into(),
    }
}

/// A WKWebView as a subview of eframe's own window (no second window, no browser engine of ours).
/// HTML loads with a null origin: it can't read deco.chat cookies or call our APIs with a session. The only way out
/// is the MCP Apps bridge (src/bridge.rs): the page's `parent.postMessage` of JSON-RPC goes to `ipc` as text, and
/// the host's answers come back as `message` events (`reply`).
pub fn open(parent: &impl HasWindowHandle, html: String, r: wry::Rect, ipc: Sender<String>, ctx: egui::Context) -> wry::Result<WebView> {
    WebViewBuilder::new()
        .with_html(html)
        .with_bounds(r)
        .with_incognito(true)
        .with_devtools(false)
        .with_initialization_script(crate::bridge::INIT_JS)
        .with_ipc_handler(move |req| {
            // ponytail: 1 MB per message; the host checks everything else (bridge.rs)
            if req.body().len() <= 1_000_000 && ipc.send(req.into_body()).is_ok() {
                ctx.request_repaint();
            }
        })
        // the HTML string itself (about:blank) and srcdoc frames; links and redirects stay put
        .with_navigation_handler(|url| url.starts_with("about:"))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .build_as_child(parent)
}

/// A host message (JSON-RPC) to the page, as a `message` event from `parent` (the bridge's init script).
pub fn reply(view: &WebView, msg: &serde_json::Value) {
    // serde_json's output is a valid JS expression (strings escaped); nothing else is spliced in
    let _ = view.evaluate_script(&format!("window.__decoHost&&window.__decoHost({msg})"));
}

/// Scripted runs (probes, screenshots): the page's answer to `js` lands in the returned cell (JSON text).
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn markers() {
        assert_eq!(doc_marker("[[app:room/heroi-raiox|g]]"), Some("heroi-raiox"));
        assert_eq!(doc_marker("  [[app:room/memo_v2.x]] "), Some("memo_v2.x"));
        assert_eq!(doc_marker("[[app:room/x|z]]"), None);
        assert_eq!(doc_marker("[[app:rituals/board]]"), None);
        assert_eq!(doc_marker("[[app:room/<nome>]]"), None);
        assert_eq!(doc_marker("veja [[app:room/x]]"), None);
        assert_eq!(card_link("#app:room/topbar"), Some("topbar"));
        assert_eq!(card_link("#app:room/../x y"), None);
        assert_eq!(card_link("https://x"), None);
        assert_eq!(pin_app("painel"), Some((None, "painel".into())));
        assert_eq!(pin_app("room/painel"), Some((None, "painel".into())));
        assert_eq!(pin_app("0123456789ab/board_v2"), Some((Some("0123456789ab".into()), "board_v2".into())));
        assert_eq!(pin_app("XYZ/board"), None);
        assert_eq!(pin_app("0123456789ab/../x"), None);
        assert_eq!(pin_app(""), None);
        // files.get's list is newest first; the server may have flattened the folder
        let frames = [serde_json::json!({"method": "state"}), serde_json::json!({"method": "files", "params": {"files": [
            {"id": "b", "name": "apps_x.html"}, {"id": "a", "name": "apps/x.html"}]}})];
        assert_eq!(newest_named(&frames, "apps/x.html").as_deref(), Some("b"));
        assert_eq!(newest_named(&frames, "apps/y.html"), None);
    }
}
