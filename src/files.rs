//! What a file under a message is and where it goes (web chat/Attachments.svelte): a room app's card, a file read
//! beside the chat, an audio player, an image, or the plain card. Also the names a download is saved under and the
//! local copy a file is played or opened from.

use serde_json::Value;
use std::path::{Path, PathBuf};

/// How a message shows a file, in the web's order of tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `apps/<tool>.html` (not an embed): the room app's card ("App · who", Abrir ao lado, Expandir).
    App(String),
    /// An embed (web Embed.svelte, its own item): the plain card for now.
    Embed,
    /// HTML, Markdown or text: the card's body opens it beside the chat.
    Beside,
    /// `audio/*`: the player, then "name · KB".
    Audio,
    /// `image/*`: the preview.
    Image,
    /// Anything else (a PDF, a zip): the card; its body opens it.
    Other,
}

fn str_of<'a>(f: &'a Value, key: &str) -> &'a str {
    f[key].as_str().unwrap_or("")
}

/// A room app's tool name, from `apps/<tool>.html` (letters, digits, `_`, `.`, `-`).
fn app_tool(name: &str) -> Option<&str> {
    let tool = name.strip_prefix("apps/")?.strip_suffix(".html")?;
    (!tool.is_empty() && tool.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))).then_some(tool)
}

fn read_as_text(f: &Value) -> bool {
    let (ty, name) = (str_of(f, "type"), str_of(f, "name").to_ascii_lowercase());
    ty == "text/markdown" || ty == "text/plain" || [".md", ".markdown", ".txt"].iter().any(|e| name.ends_with(e))
}

pub fn kind(f: &Value) -> Kind {
    let (ty, name) = (str_of(f, "type"), str_of(f, "name"));
    let embed = f["embed"].as_bool().unwrap_or(false);
    if let (false, "text/html", Some(tool)) = (embed, ty, app_tool(name)) {
        return Kind::App(tool.to_string());
    }
    if embed {
        Kind::Embed
    } else if ty == "text/html" || read_as_text(f) {
        Kind::Beside
    } else if ty.starts_with("audio/") {
        Kind::Audio
    } else if ty.starts_with("image/") {
        Kind::Image
    } else {
        Kind::Other
    }
}

/// Text you read (Markdown, plain text) gets the page icon with its corner folded (file-06); anything else the plain
/// page (file-02).
pub fn text_icon(f: &Value) -> bool {
    read_as_text(f)
}

/// The web's `kb`: "12 KB" (at least 1), "1.5 MB" over a million bytes.
pub fn kb(bytes: f64) -> String {
    if bytes > 1e6 { format!("{:.1} MB", bytes / 1e6) } else { format!("{} KB", ((bytes / 1e3).round() as i64).max(1)) }
}

/// "PDF · 12 KB" (web fileMeta: the extension, upper case, and the size).
pub fn meta(f: &Value) -> String {
    let name = str_of(f, "name");
    let ext = name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_uppercase());
    let size = f["size"].as_f64().map(kb).unwrap_or_default();
    [ext, size].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// The file's name, safe as one path component: its last segment (`apps/x.html` → `x.html`), no separators.
pub fn file_name(f: &Value) -> String {
    let name = str_of(f, "name").rsplit(['/', '\\']).next().unwrap_or("").trim();
    let clean: String = name.chars().map(|c| if c.is_control() || matches!(c, ':' | '/' | '\\') { '_' } else { c }).collect();
    match clean.trim_start_matches('.') {
        "" => "arquivo".to_string(),
        s => s.to_string(),
    }
}

/// Where a download goes in `dir`: the name, or "name (2).ext", "name (3).ext"… past the ones already there (as a
/// browser saves into Downloads).
pub fn free_path(dir: &Path, name: &str, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let first = dir.join(name);
    if !exists(&first) {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !exists(p))
        .expect("a free name")
}

/// The local copy a file is played or opened from: the cache's `files/<room>/<id>/<name>` (the name kept, so the
/// system's app knows the kind).
pub fn cache_path(cache: &Path, room: &str, f: &Value) -> PathBuf {
    let part = |s: &str| s.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') { c } else { '_' }).collect::<String>();
    cache.join("files").join(part(room)).join(part(str_of(f, "id"))).join(file_name(f))
}

/// "0:06", "1:02:03": a player's time.
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0).floor() as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashSet;

    fn file(name: &str, ty: &str) -> Value {
        json!({"id": "f1", "name": name, "type": ty, "size": 22_108})
    }

    #[test]
    fn kinds_in_the_webs_order() {
        assert_eq!(kind(&file("apps/bridge-test.html", "text/html")), Kind::App("bridge-test".into()));
        // an app's page that is an embed is the embed's; a page elsewhere is read beside
        assert_eq!(kind(&json!({"name": "apps/x.html", "type": "text/html", "embed": true})), Kind::Embed);
        assert_eq!(kind(&file("apps/a b.html", "text/html")), Kind::Beside);
        assert_eq!(kind(&file("pagina.html", "text/html")), Kind::Beside);
        assert_eq!(kind(&file("roteiro.md", "text/markdown")), Kind::Beside);
        assert_eq!(kind(&file("NOTAS.TXT", "application/octet-stream")), Kind::Beside);
        assert_eq!(kind(&file("nota.m4a", "audio/mp4")), Kind::Audio);
        assert_eq!(kind(&file("foto.webp", "image/webp")), Kind::Image);
        assert_eq!(kind(&file("proposta.pdf", "application/pdf")), Kind::Other);
    }

    #[test]
    fn icons_and_meta() {
        assert!(text_icon(&file("roteiro.md", "text/markdown")));
        assert!(!text_icon(&file("pagina.html", "text/html")));
        assert_eq!(meta(&file("nota.m4a", "audio/mp4")), "M4A · 22 KB");
        assert_eq!(meta(&json!({"name": "x.pdf", "size": 1_500_000})), "PDF · 1.5 MB");
        assert_eq!(kb(10.0), "1 KB");
        assert_eq!(kb(1_000_000.0), "1000 KB");
    }

    #[test]
    fn names_on_disk() {
        assert_eq!(file_name(&file("apps/x.html", "")), "x.html");
        assert_eq!(file_name(&file("../../.ssh", "")), "ssh");
        assert_eq!(file_name(&file("", "")), "arquivo");
        let taken: HashSet<PathBuf> = ["/d/a.pdf", "/d/a (2).pdf", "/d/LEIAME"].iter().map(PathBuf::from).collect();
        let free = |n: &str| free_path(Path::new("/d"), n, |p| taken.contains(p));
        assert_eq!(free("b.pdf"), PathBuf::from("/d/b.pdf"));
        assert_eq!(free("a.pdf"), PathBuf::from("/d/a (3).pdf"));
        assert_eq!(free("LEIAME"), PathBuf::from("/d/LEIAME (2)"));
        let c = cache_path(Path::new("/c"), "r/1", &json!({"id": "a.b", "name": "nota.m4a"}));
        assert_eq!(c, PathBuf::from("/c/files/r_1/a_b/nota.m4a"));
    }

    #[test]
    fn clocks() {
        assert_eq!(clock(6.4), "0:06");
        assert_eq!(clock(62.0), "1:02");
        assert_eq!(clock(3723.0), "1:02:03");
        assert_eq!(clock(-1.0), "0:00");
    }
}
