//! Just enough Markdown for chat and docs: headings, lists, task boxes, code fences,
//! **bold**, `code`, [links](url). Raw HTML is shown as text, never interpreted.
// ponytail: line-based, no tables or nesting; swap for pulldown-cmark when docs need tables.

use crate::theme::Palette;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, RichText, Ui};

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

fn inline(job: &mut LayoutJob, line: &str, size: f32, bold: bool, lh: Option<f32>, p: &Palette) {
    let base = |font: FontId, color: Color32| TextFormat { font_id: font, color, line_height: lh, ..Default::default() };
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
    render_with(ui, text, p, false, false);
}

/// A doc's Markdown (web DocumentPreview → RichNodes): the chat's metrics, headings as the web's h1/h2/h3
/// (20/18/16 px on 28/24/24 px lines, 12 px above and below).
pub fn doc(ui: &mut Ui, text: &str, p: &Palette) {
    render_with(ui, text, p, true, true);
}

/// A chat message's Markdown with the web's metrics (rich-text/RichNodes.svelte): 24 px lines, paragraphs 8 px
/// apart, list items 4 px apart, code blocks 12 px on 20 px lines in a muted box with 12 px padding.
pub fn chat(ui: &mut Ui, text: &str, p: &Palette) {
    render_with(ui, text, p, true, false);
}

fn render_with(ui: &mut Ui, text: &str, p: &Palette, chat: bool, doc: bool) {
    ui.spacing_mut().item_spacing.y = if chat { 0.0 } else { 4.0 };
    let lh = chat.then_some(24.0);
    let mut prev_item = false;
    // chat: margins collapse as CSS block margins do (the larger one wins); nothing before the first block
    let mut gap: f32 = 0.0;
    let mut started = false;
    let mut in_code = false;
    let mut code = String::new();
    let mut lang = String::new();
    for line in text.lines() {
        if let Some(fence) = line.trim_start().strip_prefix("```") {
            if !in_code {
                lang = fence.trim().to_lowercase();
            }
            if in_code {
                if chat {
                    if started {
                        ui.add_space(gap.max(12.0));
                    }
                    started = true;
                }
                egui::Frame::new()
                    .fill(p.muted)
                    .corner_radius(8.0)
                    .inner_margin(if chat { 12.0 } else { 8.0 })
                    .show(ui, |ui| {
                        if chat {
                            ui.set_width(ui.available_width());
                        }
                        // ponytail: Mermaid is drawn as its source under a label; render it when docs lean on diagrams
                        if lang == "mermaid" {
                            ui.label(RichText::new(crate::i18n::tr("Diagrama")).size(12.0).color(p.muted_fg));
                        }
                        ui.label(RichText::new(code.trim_end()).monospace().size(12.0).line_height(chat.then_some(20.0)).color(p.foreground));
                    });
                gap = 12.0;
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
        let heading = if doc { [16.0, 18.0, 20.0] } else { [15.0, 17.0, 20.0] };
        let (size, bold, body, prefix) = if let Some(h) = t.strip_prefix("### ") {
            (heading[0], true, h, "")
        } else if let Some(h) = t.strip_prefix("## ") {
            (heading[1], true, h, "")
        } else if let Some(h) = t.strip_prefix("# ") {
            (heading[2], true, h, "")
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
            if chat {
                gap = gap.max(8.0);
            } else {
                ui.add_space(4.0);
            }
            prev_item = false;
            continue;
        }
        let item = !prefix.is_empty();
        let head = doc && size > 14.0;
        if chat {
            if head {
                gap = gap.max(12.0);
            }
            if started {
                ui.add_space(if item && prev_item && gap == 0.0 { 4.0 } else { gap });
            }
            started = true;
            gap = if head { 12.0 } else { 0.0 };
        }
        // a doc's list items sit on 20 px lines (the web's prose there), headings on 28/24
        let lh = if head { Some(if size >= 20.0 { 28.0 } else { 24.0 }) } else if doc && item { Some(20.0) } else { lh };
        prev_item = item;
        let indent = (line.len() - t.len()) as f32 * 4.0 + if prefix.is_empty() { 0.0 } else if chat { 3.0 } else { 4.0 };
        let mut job = LayoutJob::default();
        job.wrap.max_width = ui.available_width() - indent;
        if chat && prefix == "•  " {
            // the web's list-disc: the marker 3 px in, the text at 20 px (pl-5)
            let f = TextFormat { font_id: FontId::proportional(size), color: p.foreground, line_height: lh, ..Default::default() };
            job.append("•", 0.0, f.clone());
            job.append(" ", 8.0, f);
        } else if !prefix.is_empty() {
            job.append(prefix, 0.0, TextFormat { font_id: FontId::proportional(size), color: p.muted_fg, line_height: lh, ..Default::default() });
        }
        inline(&mut job, body, size, bold && !head, lh, p);
        ui.horizontal(|ui| {
            ui.add_space(indent);
            ui.add(egui::Label::new(job).wrap());
        });
    }
}
