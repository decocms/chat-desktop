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

/// What the viewer decodes as a picture (the `image` crate's formats here); other images (SVG, HEIC) take the card.
pub fn is_image(f: &Value) -> bool {
    matches!(str_of(f, "type"), "image/png" | "image/jpeg" | "image/gif" | "image/webp")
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
        // work formats, video and images not decoded here: the card, which downloads or opens them in the system's app
        for (name, ty) in [
            ("Case.docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
            ("plano.xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
            ("deck.key", "application/vnd.apple.keynote"),
            ("logo.svg", "image/svg+xml"),
            ("foto.heic", "image/heic"),
            ("foto.avif", "image/avif"),
            ("clip.mp4", "video/mp4"),
        ] {
            assert_eq!(kind(&file(name, ty)), Kind::Other, "{name}");
            assert!(opens_in_system_app(&file(name, ty)), "{name}");
        }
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
        assert_eq!(names("a.pdf").take(3).collect::<Vec<_>>(), ["a.pdf", "a (2).pdf", "a (3).pdf"]);
        assert_eq!(names("LEIAME").nth(1).as_deref(), Some("LEIAME (2)"));
        let c = cache_path(Path::new("/c"), "r/1", &json!({"id": "a.b", "name": "nota.m4a"}));
        assert_eq!(c, PathBuf::from("/c/files/r_1/a_b/nota.m4a"));
    }

    #[test]
    fn what_the_system_opens() {
        assert!(opens_in_system_app(&file("proposta.pdf", "application/pdf")));
        assert!(opens_in_system_app(&file("nota.OGG", "audio/ogg")));
        for bad in ["fatura.command", "setup.exe", "run.bat", "x.sh", "App.app", "doc.pdf.exe", "semext"] {
            assert!(!opens_in_system_app(&file(bad, "application/pdf")), "{bad}");
        }
        // Markdown sent as octet-stream is still read as text; an SVG is no picture here
        assert!(is_text(&file("notas.md", "application/octet-stream")));
        assert!(!is_image(&file("logo.svg", "image/svg+xml")));
    }

    #[test]
    fn names_on_windows() {
        assert_eq!(file_name(&file("what?.pdf", "")), "what_.pdf");
        assert_eq!(file_name(&file("a<b>|c*\"d\".txt", "")), "a_b__c__d_.txt");
        assert_eq!(file_name(&file("nota. . ", "")), "nota");
        assert_eq!(file_name(&file("con.txt", "")), "_con.txt");
        assert_eq!(file_name(&file("LPT1", "")), "_LPT1");
        assert_eq!(file_name(&file("console.txt", "")), "console.txt");
    }

    #[test]
    fn saves_never_overwrite_nor_leave_parts() {
        let dir = std::env::temp_dir().join(format!("deco-files-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = save_new(&dir, "a.pdf", b"1").unwrap();
        let b = save_new(&dir, "a.pdf", b"2").unwrap();
        assert_eq!((a.file_name().unwrap(), b.file_name().unwrap()), ("a.pdf".as_ref(), "a (2).pdf".as_ref()));
        assert_eq!(std::fs::read(&a).unwrap(), b"1");
        let c = dir.join("nota.m4a");
        write_whole(&c, b"som").unwrap();
        assert_eq!(std::fs::read(&c).unwrap(), b"som");
        assert!(!dir.join(".nota.m4a.part").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_files_room_is_its_urls() {
        let f = |url: &str| json!({"id": "04641c5e2eb5465b", "url": url});
        assert_eq!(room_of(&f("/api/books/f925bda0c196/files/04641c5e2eb5465b")).as_deref(), Some("f925bda0c196"));
        assert_eq!(room_of(&f("https://chat.decocms.com/api/books/dm122b5939d556fe789b07/files/04641c5e2eb5465b")).as_deref(), Some("dm122b5939d556fe789b07"));
        // no url, or one that isn't a room's file: the caller uses the open room
        assert_eq!(room_of(&json!({"id": "x"})), None);
        assert_eq!(room_of(&f("https://example.com/a.pdf")), None);
        assert_eq!(room_of(&f("/api/books//files/x")), None);
        assert_eq!(room_of(&f("/api/books/f925bda0c196/pins/x")), None);
        assert_eq!(room_of(&f("/api/books/../files/x")), None);
    }

    #[test]
    fn clocks() {
        assert_eq!(clock(6.4), "0:06");
        assert_eq!(clock(62.0), "1:02");
        assert_eq!(clock(3723.0), "1:02:03");
        assert_eq!(clock(-1.0), "0:00");
    }
}
