//! What a file under a message is and where it goes (web chat/Attachments.svelte): a room app's card, a file read
//! beside the chat, an audio player, an image, or the plain card. Also the names a download is saved under and the
//! local copy a file is played or opened from.

use serde_json::Value;
use std::io::Write;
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
    /// `video/*`: the video in the message (web Attachments `data-message-video`), then "name · KB".
    Video,
    /// An image decoded here (`is_image`): the preview. Other images (SVG, HEIC, AVIF) take the card.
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

/// What the viewer reads as text: any `text/*`, or Markdown and text by name (sent as application/octet-stream).
pub fn is_text(f: &Value) -> bool {
    str_of(f, "type").starts_with("text/") || read_as_text(f)
}

/// What the viewer decodes as a picture (the `image` crate's formats; AVIF and HEIC by the system on macOS); other images (SVG) take the card.
pub fn is_image(f: &Value) -> bool {
    let ty = str_of(f, "type");
    matches!(ty, "image/png" | "image/jpeg" | "image/gif" | "image/webp") || (system_picture() && matches!(ty, "image/avif" | "image/heic" | "image/heif"))
}

/// AVIF and HEIC (the web shows them as images: WebKit reads them) decoded by the system: macOS (emoji_apple.rs
/// `decode_picture`). Elsewhere they take the card.
pub fn system_picture() -> bool {
    cfg!(target_os = "macos")
}

/// What a click may hand to the system's app (Preview, a player, an office suite): documents and media only, by
/// extension (what the system goes by). Anything else (a .command, .exe, .bat, .app, a script) is only ever saved.
pub fn opens_in_system_app(f: &Value) -> bool {
    const SAFE: &[&str] = &[
        "pdf", "png", "jpg", "jpeg", "gif", "webp", "avif", "heic", "heif", "tif", "tiff", "bmp", "svg", "mp3", "m4a", "aac", "wav", "aif", "aiff", "flac", "ogg", "oga",
        "opus", "mp4", "m4v", "mov", "webm", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "csv", "key", "pages", "numbers",
    ];
    let name = file_name(f).to_ascii_lowercase();
    name.rsplit_once('.').is_some_and(|(_, ext)| SAFE.contains(&ext))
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
    } else if ty.starts_with("video/") {
        Kind::Video
    } else if is_image(f) {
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

/// The file's name, safe as one path component on every system: its last segment (`apps/x.html` → `x.html`), none of
/// `: / \\ ? * " < > |` or control characters, no leading dot, no trailing dot or space, not a reserved Windows name.
pub fn file_name(f: &Value) -> String {
    let name = str_of(f, "name").rsplit(['/', '\\']).next().unwrap_or("").trim();
    let clean: String = name.chars().map(|c| if c.is_control() || matches!(c, ':' | '/' | '\\' | '?' | '*' | '"' | '<' | '>' | '|') { '_' } else { c }).collect();
    let clean = clean.trim_start_matches('.').trim_end_matches(['.', ' ']);
    let stem = clean.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit());
    match clean {
        "" => "arquivo".to_string(),
        s if reserved => format!("_{s}"),
        s => s.to_string(),
    }
}

/// The names a download tries in turn: the name, then "name (2).ext", "name (3).ext"… (as a browser saves into
/// Downloads).
pub fn names(name: &str) -> impl Iterator<Item = String> + '_ {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    std::iter::once(name.to_string()).chain((2..).map(move |n| format!("{stem} ({n}){ext}")))
}

/// Saves `bytes` into `dir` under the first of `names` not taken, claimed with `create_new` (two downloads at once
/// can't both pick the same name), marked as downloaded. Its path.
pub fn save_new(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    for n in names(name).take(1000) {
        let path = dir.join(n);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(bytes)?;
                quarantine(&path);
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("sem nome livre"))
}

/// Writes `bytes` to `path` whole or not at all (a temp file beside it, then a rename): a cut download never leaves a
/// partial copy that later reads take for the file. Marked as downloaded.
pub fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_file_name(format!(".{}.part", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
    std::fs::write(&tmp, bytes)?;
    quarantine(&tmp);
    std::fs::rename(&tmp, path)
}

/// macOS: the `com.apple.quarantine` mark a browser sets on what it downloads, so Gatekeeper checks the file before
/// it runs. Elsewhere nothing.
fn quarantine(path: &Path) {
    #[cfg(target_os = "macos")]
    {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = std::process::Command::new("/usr/bin/xattr").arg("-w").arg("com.apple.quarantine").arg(format!("0083;{secs:x};deco.chat;")).arg(path).status();
    }
    #[cfg(not(target_os = "macos"))]
    let _ = path;
}

/// The local copy a file is played or opened from: the cache's `files/<room>/<id>/<name>` (the name kept, so the
/// system's app knows the kind).
pub fn cache_path(cache: &Path, room: &str, f: &Value) -> PathBuf {
    let part = |s: &str| s.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') { c } else { '_' }).collect::<String>();
    cache.join("files").join(part(room)).join(part(str_of(f, "id"))).join(file_name(f))
}

/// The room a file belongs to, from its own url (`/api/books/<room>/files/<id>`, relative or absolute). A message's
/// file can be shown while another room is open (a DM, the home, a search), so fetching it by the open room asked the
/// wrong one (404, then get_file "this agent is off in this room"). None when the url doesn't say: the caller falls
/// back to the open room.
pub fn room_of(f: &Value) -> Option<String> {
    let url = str_of(f, "url");
    let rest = &url[url.find("/api/books/")? + "/api/books/".len()..];
    let (room, tail) = rest.split_once('/')?;
    let ok = !room.is_empty() && room.len() <= 64 && room.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    (ok && tail.starts_with("files/")).then(|| room.to_string())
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

    #[test]
    fn a_video_is_drawn_as_a_video_as_the_web() {
        let f = |ty: &str, name: &str| json!({"type": ty, "name": name});
        assert_eq!(kind(&f("video/mp4", "demo.mp4")), Kind::Video);
        assert_eq!(kind(&f("video/webm", "demo.webm")), Kind::Video);
        assert_eq!(kind(&f("video/quicktime", "demo.mov")), Kind::Video);
        assert_eq!(kind(&f("audio/mpeg", "a.mp3")), Kind::Audio);
        // an embed stays an embed whatever its type
        assert_eq!(kind(&json!({"type": "video/mp4", "name": "x.mp4", "embed": true})), Kind::Embed);
    }
}
