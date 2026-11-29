//! Just enough Markdown for chat and docs: headings, lists, task boxes, code fences,
//! **bold**, `code`, [links](url). Raw HTML is shown as text, never interpreted.
// ponytail: line-based, no tables or nesting; swap for pulldown-cmark when docs need tables.

use crate::theme::Palette;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, RichText, Ui};

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

fn inline(job: &mut LayoutJob, line: &str, size: f32, bold: bool, p: &Palette) {
    let base = |font: FontId, color: Color32| TextFormat { font_id: font, color, ..Default::default() };
    let normal = if bold { semibold(size) } else { FontId::proportional(size) };
    let mut rest = line;
    while !rest.is_empty() {
        let next = ["**", "`", "["].iter().filter_map(|m| rest.find(m).map(|i| (i, *m))).min();
        let Some((i, m)) = next else {
            job.append(rest, 0.0, base(normal.clone(), p.foreground));
            break;
        };
        job.append(&rest[..i], 0.0, base(normal.clone(), p.foreground));
        let after = &rest[i + m.len()..];
        match m {
            "**" => match after.find("**") {
                Some(j) => {
                    job.append(&after[..j], 0.0, base(semibold(size), p.foreground));
                    rest = &after[j + 2..];
                }
                None => {
                    job.append("**", 0.0, base(normal.clone(), p.foreground));
                    rest = after;
                }
            },
            "`" => match after.find('`') {
                Some(j) => {
                    let mut f = base(FontId::monospace(size - 1.5), p.foreground);
                    f.background = p.muted;
                    job.append(&after[..j], 0.0, f);
                    rest = &after[j + 1..];
                }
                None => {
                    job.append("`", 0.0, base(normal.clone(), p.foreground));
                    rest = after;
                }
            },
            _ => match (after.find("]("), after.find(')')) {
                (Some(a), Some(b)) if a < b => {
                    job.append(&after[..a], 0.0, base(normal.clone(), p.link));
                    rest = &after[b + 1..];
                }
                _ => {
                    job.append("[", 0.0, base(normal.clone(), p.foreground));
                    rest = after;
                }
            },
        }
    }
}

pub fn render(ui: &mut Ui, text: &str, p: &Palette) {
    ui.spacing_mut().item_spacing.y = 4.0;
    let mut in_code = false;
    let mut code = String::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            if in_code {
                egui::Frame::new()
                    .fill(p.muted)
                    .corner_radius(8.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.label(RichText::new(code.trim_end()).monospace().size(12.0).color(p.foreground));
                    });
                code.clear();
            }
            in_code = !in_code;
            continue;
        }
        if in_code {
            code.push_str(line);
            code.push('\n');
            continue;
        }
        let t = line.trim_start();
        let (size, bold, body, prefix) = if let Some(h) = t.strip_prefix("### ") {
            (15.0, true, h, "")
        } else if let Some(h) = t.strip_prefix("## ") {
            (17.0, true, h, "")
        } else if let Some(h) = t.strip_prefix("# ") {
            (20.0, true, h, "")
        } else if let Some(b) = t.strip_prefix("- [ ] ").or(t.strip_prefix("* [ ] ")) {
            (14.0, false, b, "☐  ")
        } else if let Some(b) = t.strip_prefix("- [x] ").or(t.strip_prefix("* [x] ")) {
            (14.0, false, b, "☑  ")
        } else if let Some(b) = t.strip_prefix("- ").or(t.strip_prefix("* ")) {
            (14.0, false, b, "•  ")
        } else {
            (14.0, false, line, "")
        };
        if body.trim().is_empty() {
            ui.add_space(4.0);
            continue;
        }
        let indent = (line.len() - t.len()) as f32 * 4.0 + if prefix.is_empty() { 0.0 } else { 4.0 };
        let mut job = LayoutJob::default();
        job.wrap.max_width = ui.available_width() - indent;
        if !prefix.is_empty() {
            job.append(prefix, 0.0, TextFormat { font_id: FontId::proportional(size), color: p.muted_fg, ..Default::default() });
        }
        inline(&mut job, body, size, bold, p);
        ui.horizontal(|ui| {
            ui.add_space(indent);
            ui.add(egui::Label::new(job).wrap());
        });
    }
}
