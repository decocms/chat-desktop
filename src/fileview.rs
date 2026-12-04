//! The web's file viewer model (web/features/file-viewer/model.ts, zoom.ts): what a file is shown as, a CSV read into
//! rows, and the full-screen image's zoom. Pure, so the tests and the panels share it.

/// How the viewer shows a file (web `ViewerKind`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewerKind {
    Image,
    Audio,
    Markdown,
    Csv,
    Text,
    Html,
    Pdf,
    /// Anything else: a "Baixar / abrir arquivo" button.
    Download,
}

impl ViewerKind {
    /// Drawn by the sandboxed webview (an HTML page, a PDF).
    pub fn web(self) -> bool {
        matches!(self, Self::Html | Self::Pdf)
    }
}

/// web `viewerKind(type, name)`: by MIME type, with `.md` / `.csv` names for `text/plain`.
pub fn viewer_kind(ty: &str, name: &str) -> ViewerKind {
    let mime = ty.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let lower = name.to_ascii_lowercase();
    let ends = |exts: &[&str]| exts.iter().any(|e| lower.ends_with(e));
    if mime.starts_with("image/") && mime != "image/svg+xml" {
        ViewerKind::Image
    } else if mime.starts_with("audio/") {
        ViewerKind::Audio
    } else if mime == "text/html" {
        ViewerKind::Html
    } else if mime == "application/pdf" {
        ViewerKind::Pdf
    } else if mime == "text/markdown" || (mime == "text/plain" && ends(&[".md", ".markdown"])) {
        ViewerKind::Markdown
    } else if mime == "text/csv" || (mime == "text/plain" && ends(&[".csv"])) {
        ViewerKind::Csv
    } else if mime == "text/plain" {
        ViewerKind::Text
    } else {
        ViewerKind::Download
    }
}

/// The file's kind from its meta ({type, name}); Markdown or text sent as `application/octet-stream` reads as text
/// (as its card already does, files.rs `is_text`). An image only in a format decoded here (files.rs `is_image`):
/// HEIC, TIFF, BMP… are "Baixar / abrir arquivo" (Preview opens them), never a stage that waits forever.
pub fn kind_of(f: &serde_json::Value) -> ViewerKind {
    let name = f["name"].as_str().unwrap_or("");
    match viewer_kind(f["type"].as_str().unwrap_or(""), name) {
        ViewerKind::Download if crate::files::is_text(f) => viewer_kind("text/plain", name),
        ViewerKind::Image if !crate::files::is_image(f) => ViewerKind::Download,
        k => k,
    }
}

/// web `csvData`: at most `max_rows` rows of `max_columns` cells; quotes, `""`, CRLF; `,` unless the start has none
/// (then `;`). `truncated` when something was left out.
pub fn csv_data(text: &str, max_rows: usize, max_columns: usize) -> (Vec<Vec<String>>, bool) {
    let head: String = text.chars().take(200).collect();
    let delimiter = if head.contains(',') { ',' } else { ';' };
    let (mut rows, mut row, mut cell) = (Vec::new(), Vec::new(), String::new());
    let (mut quoted, mut truncated) = (false, false);
    let push = |row: &mut Vec<String>, cell: &mut String, truncated: &mut bool| {
        if row.len() < max_columns {
            row.push(cell.strip_suffix('\r').unwrap_or(cell).to_string());
        } else {
            *truncated = true;
        }
        cell.clear();
    };
    let mut chars = text.chars().peekable();
    while rows.len() < max_rows {
        let Some(c) = chars.next() else { break };
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cell.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                cell.push(c);
            }
        } else if c == '"' {
            quoted = true;
        } else if c == delimiter {
            push(&mut row, &mut cell, &mut truncated);
        } else if c == '\n' {
            push(&mut row, &mut cell, &mut truncated);
            rows.push(std::mem::take(&mut row));
        } else {
            cell.push(c);
        }
    }
    if chars.peek().is_some() {
        truncated = true;
    }
    if rows.len() < max_rows && (!cell.is_empty() || !row.is_empty()) {
        push(&mut row, &mut cell, &mut truncated);
        rows.push(row);
    }
    (rows, truncated)
}

/// The full-screen image's zoom (web zoom.ts): `fit` shows the whole image in its box (never past its own size),
/// up to 8×; offsets from the box's center, in points.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Zoom {
    pub scale: f32,
    pub x: f32,
    pub y: f32,
    pub fit: f32,
}

pub const MAX_ZOOM: f32 = 8.0;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.001
}

pub fn fit_scale(bw: f32, bh: f32, iw: f32, ih: f32) -> f32 {
    if bw <= 0.0 || bh <= 0.0 || iw <= 0.0 || ih <= 0.0 {
        return 1.0;
    }
    (bw / iw).min(bh / ih).min(1.0)
}

impl Zoom {
    pub fn fitted(fit: f32) -> Self {
        Self { scale: fit, x: 0.0, y: 0.0, fit }
    }

    pub fn is_fitted(&self) -> bool {
        near(self.scale, self.fit) && self.x == 0.0 && self.y == 0.0
    }

    /// To `scale`, with the point (cx, cy) from the box center staying put; at fit, centered.
    pub fn to(self, scale: f32, cx: f32, cy: f32) -> Self {
        let next = scale.max(self.fit).min(MAX_ZOOM.max(self.fit));
        if near(next, self.fit) {
            return Self::fitted(self.fit);
        }
        let ratio = next / self.scale;
        Self { scale: next, x: cx - (cx - self.x) * ratio, y: cy - (cy - self.y) * ratio, ..self }
    }

    /// A click: from fit to 2× fit (at least the image's own size) at the click; else back to fit.
    pub fn toggle(self, cx: f32, cy: f32) -> Self {
        if self.is_fitted() { self.to((self.fit * 2.0).max(1.0), cx, cy) } else { Self::fitted(self.fit) }
    }

    pub fn pan(self, dx: f32, dy: f32) -> Self {
        if self.is_fitted() { self } else { Self { x: self.x + dx, y: self.y + dy, ..self } }
    }

    /// Between the zoom buttons: None at fit ("Ajustar"), else the percent of the image's own size.
    pub fn label(&self) -> Option<String> {
        (!self.is_fitted()).then(|| format!("{}%", (self.scale * 100.0).round()))
    }
}

/// "1,5 kB" / "288,8 kB" / "1,2 MB" (web Intl unit format, pt-BR, one decimal).
/// The CSV's page shown (19 rows each) for that file: another file starts at its first, and a page past the end
/// (the file changed, or was shorter) comes back to its last.
pub fn csv_page(at: &Option<(String, usize)>, id: &str, rows: usize) -> usize {
    let last = rows.saturating_sub(2) / 19;
    at.as_ref().filter(|(f, _)| f == id).map_or(0, |(_, n)| (*n).min(last))
}

pub fn size_label(bytes: u64, en: bool) -> String {
    if bytes == 0 {
        return String::new();
    }
    let mega = bytes >= 1_000_000;
    let n = bytes as f64 / if mega { 1_000_000.0 } else { 1_000.0 };
    let mut s = format!("{:.1}", n);
    if s.ends_with(".0") {
        s.truncate(s.len() - 2);
    }
    if !en {
        s = s.replace('.', ",");
    }
    format!("{s} {}", if mega { "MB" } else { "kB" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_as_the_web() {
        assert_eq!(viewer_kind("image/png", "a.png"), ViewerKind::Image);
        assert_eq!(viewer_kind("image/svg+xml", "a.svg"), ViewerKind::Download);
        assert_eq!(viewer_kind("audio/mp4", "n.m4a"), ViewerKind::Audio);
        assert_eq!(viewer_kind("text/html; charset=utf-8", "p.html"), ViewerKind::Html);
        assert_eq!(viewer_kind("application/pdf", "p.pdf"), ViewerKind::Pdf);
        assert_eq!(viewer_kind("text/markdown", "r.md"), ViewerKind::Markdown);
        assert_eq!(viewer_kind("text/plain", "R.MD"), ViewerKind::Markdown);
        assert_eq!(viewer_kind("text/csv", "e.csv"), ViewerKind::Csv);
        assert_eq!(viewer_kind("text/plain", "e.csv"), ViewerKind::Csv);
        assert_eq!(viewer_kind("text/plain", "n.txt"), ViewerKind::Text);
        assert_eq!(viewer_kind("application/zip", "a.zip"), ViewerKind::Download);
        let meta = |ty: &str, name: &str| serde_json::json!({"type": ty, "name": name});
        assert_eq!(kind_of(&meta("image/png", "a.png")), ViewerKind::Image);
        for (ty, name) in [("image/heic", "a.heic"), ("image/tiff", "a.tif"), ("image/bmp", "a.bmp")] {
            assert_eq!(kind_of(&meta(ty, name)), ViewerKind::Download, "{name}: not decoded here");
        }
    }

    #[test]
    fn csv_as_the_web() {
        let (rows, cut) = csv_data("nome,cargo\r\nAna,\"Design, UX\"\nBia,\"diz \"\"oi\"\"\"\n", 2000, 50);
        assert_eq!(rows, vec![vec!["nome", "cargo"], vec!["Ana", "Design, UX"], vec!["Bia", "diz \"oi\""]]);
        assert!(!cut);
        assert_eq!(csv_data("a;b\n1;2", 2000, 50).0, vec![vec!["a", "b"], vec!["1", "2"]]);
        let (rows, cut) = csv_data("a,b,c\n1,2,3\n4,5,6\n", 2, 2);
        assert_eq!(rows, vec![vec!["a", "b"], vec!["1", "2"]]);
        assert!(cut);
    }

    #[test]
    fn zoom_as_the_web() {
        assert_eq!(fit_scale(1000.0, 500.0, 2000.0, 500.0), 0.5);
        assert_eq!(fit_scale(1000.0, 1000.0, 100.0, 100.0), 1.0, "never past its own size");
        let z = Zoom::fitted(0.5);
        assert!(z.is_fitted() && z.label().is_none());
        let t = z.toggle(10.0, 0.0);
        assert_eq!(t.scale, 1.0);
        assert_eq!(t.x, 10.0 - 10.0 * 2.0);
        assert_eq!(t.label().as_deref(), Some("100%"));
        assert!(t.toggle(0.0, 0.0).is_fitted());
        assert_eq!(z.to(100.0, 0.0, 0.0).scale, MAX_ZOOM);
        assert!(z.to(0.1, 0.0, 0.0).is_fitted(), "never under fit");
        assert_eq!(z.pan(5.0, 5.0), z, "no pan at fit");
    }

    #[test]
    fn csv_page_per_file() {
        let at = Some(("a".to_string(), 4));
        assert_eq!(csv_page(&at, "a", 200), 4);
        assert_eq!(csv_page(&at, "b", 200), 0, "another file starts at its first page");
        assert_eq!(csv_page(&at, "a", 11), 0, "past the end: its last page");
        assert_eq!(csv_page(&at, "a", 40), 2);
        assert_eq!(csv_page(&None, "a", 40), 0);
    }

    #[test]
    fn sizes_as_the_web() {
        assert_eq!(size_label(15_500, false), "15,5 kB");
        assert_eq!(size_label(288_800, false), "288,8 kB");
        assert_eq!(size_label(1_000, false), "1 kB");
        assert_eq!(size_label(2_500_000, true), "2.5 MB");
    }
}
