//! Room apps (`apps/<name>.html`): a native WKWebView over the doc pane, only while one is open.
//! The HTML is room content, so untrusted: no token, no IPC, no navigation away, no new windows.

use crate::api::Client;
use anyhow::{Result, anyhow, bail};
use serde_json::json;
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

/// app_open's card button links to `#app:room/<name>`.
pub fn card_link(url: &str) -> Option<&str> {
    url.strip_prefix("#app:room/").filter(|n| valid_name(n))
}

/// The newest `apps/<name>.html` of the room (search is newest first), read in full.
pub fn fetch_html(c: &Client, room: &str, name: &str) -> Result<String> {
    // ponytail: 20 pages of 100k chars (~2 MB) at most; raise when real apps get bigger.
    fetch_text(c, room, &format!("apps/{name}.html"), 2_000_000)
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
/// HTML loads with a null origin: it can't read deco.chat cookies or call our APIs with a session.
pub fn open(parent: &impl HasWindowHandle, html: String, r: wry::Rect) -> wry::Result<WebView> {
    WebViewBuilder::new()
        .with_html(html)
        .with_bounds(r)
        .with_incognito(true)
        .with_devtools(false)
        // the HTML string itself (about:blank) and srcdoc frames; links and redirects stay put
        .with_navigation_handler(|url| url.starts_with("about:"))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        // ponytail: no MCP Apps bridge (vibebook_read/post…): apps that need room data show empty.
        .build_as_child(parent)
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
    }
}
