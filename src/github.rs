//! A github.com link as the web's GitHub chip (decocms/chat web/features/rich-text/links.ts `linkTarget`, kind
//! `github`; drawn by RichNodes.svelte): a repo, a pull request, an issue or a commit, read from the URL alone. The web
//! fetches nothing from GitHub (no title, no state), so neither does this.

use egui::{Color32, ColorImage, Context, Painter, Pos2, Rect, TextureHandle, TextureOptions, pos2, vec2};

/// What a GitHub link names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Repo,
    Pull,
    Issue,
    Commit,
}

/// A link to a GitHub repo, pull request, issue or commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub owner: String,
    pub repo: String,
    pub kind: Kind,
    /// The number of a pull request or issue, a commit's sha; empty for a repo.
    pub id: String,
}

/// github.com paths whose first part is GitHub's own, not an owner (links.ts).
const RESERVED: [&str; 7] = ["orgs", "settings", "features", "marketplace", "sponsors", "apps", "topics"];

/// `[\w.-]+`
fn name(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// `\w+`
fn word(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The GitHub link `href` names, as links.ts reads it:
/// `^https://github\.com/([\w.-]+)/([\w.-]+)(?:/(pull|issues|commit)/(\w+))?/?(?:[?#].*)?$`, an owner that isn't one of
/// GitHub's own paths. A deeper path (`/pull/1/files`, `/tree/main`) is a plain link there too.
pub fn parse(href: &str) -> Option<Link> {
    let rest = href.strip_prefix("https://github.com/")?;
    let path = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
    let path = path.strip_suffix('/').unwrap_or(path);
    let parts: Vec<&str> = path.split('/').collect();
    let (owner, repo, kind, id) = match parts.as_slice() {
        [owner, repo] => (*owner, *repo, Kind::Repo, ""),
        [owner, repo, kind, id] if word(id) => {
            let kind = match *kind {
                "pull" => Kind::Pull,
                "issues" => Kind::Issue,
                "commit" => Kind::Commit,
                _ => return None,
            };
            (*owner, *repo, kind, *id)
        }
        _ => return None,
    };
    if !name(owner) || !name(repo) || RESERVED.contains(&owner) {
        return None;
    }
    Some(Link { owner: owner.to_string(), repo: repo.to_string(), kind, id: id.to_string() })
}

impl Link {
    /// What the chip reads (links.ts `display`): `owner/repo #42`, `owner/repo@1a2b3c4`, `owner/repo`.
    pub fn label(&self) -> String {
        match self.kind {
            Kind::Repo => format!("{}/{}", self.owner, self.repo),
            Kind::Pull | Kind::Issue => format!("{}/{} #{}", self.owner, self.repo, self.id),
            Kind::Commit => format!("{}/{}@{}", self.owner, self.repo, self.id.chars().take(7).collect::<String>()),
        }
    }
}

/// What a GitHub chip reads for `[label](href)`: the link's own name when the label is empty, the URL itself or another
/// URL (links.ts: `!label || label === href || /^https?:\/\//.test(label)`), else the label.
pub fn chip_text(link: &Link, label: &str, href: &str) -> String {
    let label = label.trim();
    if label.is_empty() || label == href || label.starts_with("https://") || label.starts_with("http://") {
        link.label()
    } else {
        label.to_string()
    }
}

/// GitHub's mark (Octicons `mark-github` 16, the same path RichNodes.svelte draws), on a 16×16 grid.
const MARK: &str = "M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z";

/// The numbers of an SVG path's arguments, in order; with `flags`, the arc's two flags are read as one digit each
/// (`0016` is 0, 0, 16).
struct Args<'a> {
    s: &'a [u8],
    i: usize,
}

impl Args<'_> {
    fn skip(&mut self) {
        while self.i < self.s.len() && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',') {
            self.i += 1;
        }
    }

    /// The next number, if one starts here (else a command letter or the end).
    fn num(&mut self) -> Option<f32> {
        self.skip();
        let start = self.i;
        if self.i < self.s.len() && matches!(self.s[self.i], b'-' | b'+') {
            self.i += 1;
        }
        let mut dot = false;
        while self.i < self.s.len() && (self.s[self.i].is_ascii_digit() || (self.s[self.i] == b'.' && !dot)) {
            dot |= self.s[self.i] == b'.';
            self.i += 1;
        }
        if self.i == start || (self.i == start + 1 && !self.s[start].is_ascii_digit() && self.s[start] != b'.') {
            self.i = start;
            return None;
        }
        std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok()
    }

    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let f = *self.s.get(self.i)?;
        self.i += 1;
        Some(f == b'1')
    }
}

/// The closed outlines of an SVG path (M, L, H, V, C, S, A, Z, absolute and relative), curves flattened to lines.
fn outlines(d: &str) -> Vec<Vec<Pos2>> {
    let mut a = Args { s: d.as_bytes(), i: 0 };
    let mut out: Vec<Vec<Pos2>> = Vec::new();
    let mut cur = Vec::new();
    let (mut p, mut start, mut ctrl) = (Pos2::ZERO, Pos2::ZERO, None::<Pos2>);
    let mut cmd = b'M';
    loop {
        a.skip();
        let Some(&c) = a.s.get(a.i) else { break };
        if c.is_ascii_alphabetic() {
            cmd = c;
            a.i += 1;
        }
        let rel = cmd.is_ascii_lowercase();
        let at = |x: f32, y: f32| if rel { pos2(p.x + x, p.y + y) } else { pos2(x, y) };
        match cmd.to_ascii_uppercase() {
            b'Z' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                p = start;
                ctrl = None;
                continue;
            }
            b'M' => {
                let (Some(x), Some(y)) = (a.num(), a.num()) else { break };
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                p = at(x, y);
                start = p;
                cur.push(p);
                // more pairs after a moveto are linetos
                cmd = if rel { b'l' } else { b'L' };
                ctrl = None;
            }
            b'L' => {
                let (Some(x), Some(y)) = (a.num(), a.num()) else { break };
                p = at(x, y);
                cur.push(p);
                ctrl = None;
            }
            b'H' => {
                let Some(x) = a.num() else { break };
                p = pos2(if rel { p.x + x } else { x }, p.y);
                cur.push(p);
                ctrl = None;
            }
            b'V' => {
                let Some(y) = a.num() else { break };
                p = pos2(p.x, if rel { p.y + y } else { y });
                cur.push(p);
                ctrl = None;
            }
            b'C' | b'S' => {
                let c1 = if cmd.to_ascii_uppercase() == b'C' {
                    let (Some(x), Some(y)) = (a.num(), a.num()) else { break };
                    at(x, y)
                } else {
                    // the reflection of the last control point
                    ctrl.map_or(p, |c| pos2(2.0 * p.x - c.x, 2.0 * p.y - c.y))
                };
                let (Some(x2), Some(y2), Some(x), Some(y)) = (a.num(), a.num(), a.num(), a.num()) else { break };
                let (c2, end) = (at(x2, y2), at(x, y));
                for k in 1..=12 {
                    let t = k as f32 / 12.0;
                    let u = 1.0 - t;
                    let b = |a0: f32, a1: f32, a2: f32, a3: f32| u * u * u * a0 + 3.0 * u * u * t * a1 + 3.0 * u * t * t * a2 + t * t * t * a3;
                    cur.push(pos2(b(p.x, c1.x, c2.x, end.x), b(p.y, c1.y, c2.y, end.y)));
                }
                ctrl = Some(c2);
                p = end;
            }
            b'A' => {
                let (Some(rx), Some(ry), Some(_rot)) = (a.num(), a.num(), a.num()) else { break };
                let (Some(large), Some(sweep)) = (a.flag(), a.flag()) else { break };
                let (Some(x), Some(y)) = (a.num(), a.num()) else { break };
                let end = at(x, y);
                // SVG 1.1 F.6.5, no rotation (the mark's only arc has none)
                let (hx, hy) = ((p.x - end.x) / 2.0, (p.y - end.y) / 2.0);
                let lambda = (hx * hx) / (rx * rx) + (hy * hy) / (ry * ry);
                let (rx, ry) = if lambda > 1.0 { (rx * lambda.sqrt(), ry * lambda.sqrt()) } else { (rx, ry) };
                let num = (rx * rx * ry * ry - rx * rx * hy * hy - ry * ry * hx * hx).max(0.0);
                let den = rx * rx * hy * hy + ry * ry * hx * hx;
                let k = if den == 0.0 { 0.0 } else { (num / den).sqrt() } * if large == sweep { -1.0 } else { 1.0 };
                let (cx, cy) = (k * rx * hy / ry + (p.x + end.x) / 2.0, -k * ry * hx / rx + (p.y + end.y) / 2.0);
                let angle = |x: f32, y: f32| y.atan2(x);
                let a0 = angle((p.x - cx) / rx, (p.y - cy) / ry);
                let mut da = angle((end.x - cx) / rx, (end.y - cy) / ry) - a0;
                let tau = std::f32::consts::TAU;
                if sweep && da < 0.0 {
                    da += tau;
                } else if !sweep && da > 0.0 {
                    da -= tau;
                }
                for k in 1..=24 {
                    let t = a0 + da * k as f32 / 24.0;
                    cur.push(pos2(cx + rx * t.cos(), cy + ry * t.sin()));
                }
                p = end;
                ctrl = None;
            }
            _ => break,
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Whether `q` is inside the outlines (nonzero winding).
fn inside(outlines: &[Vec<Pos2>], q: Pos2) -> bool {
    let mut winding = 0;
    for poly in outlines {
        for (i, a) in poly.iter().enumerate() {
            let b = poly[(i + 1) % poly.len()];
            let cross = (b.x - a.x) * (q.y - a.y) - (q.x - a.x) * (b.y - a.y);
            if a.y <= q.y {
                if b.y > q.y && cross > 0.0 {
                    winding += 1;
                }
            } else if b.y <= q.y && cross < 0.0 {
                winding -= 1;
            }
        }
    }
    winding != 0
}

/// The mark's coverage, `px` × `px`, row by row (4×4 samples a pixel).
fn coverage(px: usize) -> Vec<f32> {
    let shape = outlines(MARK);
    let scale = 16.0 / px as f32;
    (0..px * px)
        .map(|i| {
            let (x, y) = ((i % px) as f32, (i / px) as f32);
            let mut hits = 0;
            for sy in 0..4 {
                for sx in 0..4 {
                    let q = pos2((x + (sx as f32 + 0.5) / 4.0) * scale, (y + (sy as f32 + 0.5) / 4.0) * scale);
                    hits += inside(&shape, q) as u32;
                }
            }
            hits as f32 / 16.0
        })
        .collect()
}

/// GitHub's mark in `rect` (square), in `color`: rasterised once per pixel size and kept as a texture.
pub fn paint_mark(ctx: &Context, painter: &Painter, rect: Rect, color: Color32) {
    let px = (rect.width() * ctx.pixels_per_point()).round().max(4.0) as usize;
    let id = egui::Id::new(("github-mark", px));
    let tex = ctx.data(|d| d.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
        let pixels = coverage(px).into_iter().map(|a| Color32::from_white_alpha((a * 255.0).round() as u8)).collect();
        let img = ColorImage { size: [px, px], pixels, source_size: vec2(px as f32, px as f32) };
        let t = ctx.load_texture(format!("github-mark-{px}"), img, TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, t.clone()));
        t
    });
    painter.image(tex.id(), rect, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), color);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(owner: &str, repo: &str, kind: Kind, id: &str) -> Option<Link> {
        Some(Link { owner: owner.into(), repo: repo.into(), kind, id: id.into() })
    }

    #[test]
    fn pulls_issues_commits_and_repos() {
        assert_eq!(parse("https://github.com/decocms/studio/pull/8871"), link("decocms", "studio", Kind::Pull, "8871"));
        assert_eq!(parse("https://github.com/decocms/chat/issues/12"), link("decocms", "chat", Kind::Issue, "12"));
        assert_eq!(
            parse("https://github.com/decocms/chat/commit/1a2b3c4d5e6f7a8b"),
            link("decocms", "chat", Kind::Commit, "1a2b3c4d5e6f7a8b")
        );
        assert_eq!(parse("https://github.com/vibegui/vibe.book"), link("vibegui", "vibe.book", Kind::Repo, ""));
    }

    #[test]
    fn a_trailing_slash_query_or_anchor_is_the_same_link() {
        for href in [
            "https://github.com/decocms/studio/pull/8871/",
            "https://github.com/decocms/studio/pull/8871?w=1",
            "https://github.com/decocms/studio/pull/8871#issuecomment-123",
            "https://github.com/decocms/studio/pull/8871/#discussion_r1",
        ] {
            assert_eq!(parse(href), link("decocms", "studio", Kind::Pull, "8871"), "{href}");
        }
        assert_eq!(parse("https://github.com/decocms/chat/#readme"), link("decocms", "chat", Kind::Repo, ""));
    }

    #[test]
    fn what_is_not_a_github_chip() {
        for href in [
            // a deeper path stays a link on the web too (links.ts anchors the pattern)
            "https://github.com/decocms/studio/pull/8871/files",
            "https://github.com/decocms/studio/tree/main/src",
            "https://github.com/decocms/studio/compare/main...feat",
            "https://github.com/decocms",
            "https://github.com/",
            "https://github.com/settings/profile",
            "https://github.com/orgs/decocms",
            "https://github.com/marketplace/actions",
            "http://github.com/decocms/studio/pull/1",
            "https://gist.github.com/decocms/abc",
            "https://example.com/decocms/studio/pull/1",
            "https://github.com/deco cms/studio",
            "https://github.com/decocms/studio/pull/",
            "https://github.com/decocms/studio/pull/1-2",
        ] {
            assert_eq!(parse(href), None, "{href}");
        }
    }

    #[test]
    fn what_the_chip_reads() {
        let pr = parse("https://github.com/decocms/studio/pull/8871").unwrap();
        assert_eq!(pr.label(), "decocms/studio #8871");
        assert_eq!(parse("https://github.com/decocms/chat/issues/7").unwrap().label(), "decocms/chat #7");
        assert_eq!(parse("https://github.com/decocms/chat/commit/1a2b3c4d5e6f").unwrap().label(), "decocms/chat@1a2b3c4");
        assert_eq!(parse("https://github.com/decocms/chat").unwrap().label(), "decocms/chat");
        let href = "https://github.com/decocms/studio/pull/8871";
        assert_eq!(chip_text(&pr, "", href), "decocms/studio #8871");
        assert_eq!(chip_text(&pr, href, href), "decocms/studio #8871");
        assert_eq!(chip_text(&pr, "https://github.com/x/y", href), "decocms/studio #8871");
        assert_eq!(chip_text(&pr, "o PR do França", href), "o PR do França");
    }

    #[test]
    fn the_mark_is_a_disc_with_the_cat_cut_out() {
        let px = 64;
        let cov = coverage(px);
        let at = |x: f32, y: f32| cov[(y * px as f32 / 16.0) as usize * px + (x * px as f32 / 16.0) as usize];
        assert_eq!(at(0.1, 0.1), 0.0, "outside the disc");
        assert_eq!(at(8.0, 0.6), 1.0, "the disc above the cat");
        assert_eq!(at(1.0, 8.0), 1.0, "the disc left of the cat");
        assert_eq!(at(8.0, 7.0), 0.0, "the cat's face");
        assert_eq!(at(8.0, 14.0), 0.0, "the cat's neck");
    }
}
