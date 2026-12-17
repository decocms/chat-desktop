//! The strip of a thread's files under its header (web file-viewer/ThreadFiles.svelte): "Arquivos desta thread", then a
//! chip per file name, the newest first, with how many versions it has. One line that scrolls sideways; a click opens the
//! file as a click on it in a message does.

use crate::api::Room;
use crate::ds::{self, radius};
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::probe::Hits;
use crate::theme::Palette;
use egui::{FontId, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::Value;

/// At most this many chips.
const MOST: usize = 8;

/// The files of `thread`'s messages by name: the newest version and how many there are, newest first. None in main, or
/// in a thread that is gone.
pub fn list(room: &Room, thread: &str) -> Vec<(Value, usize)> {
    if !room.epics.iter().any(|e| e.id == thread) {
        return vec![];
    }
    let origins = room.live.iter().flat_map(|l| &l.origins);
    let files = room.messages.iter().chain(origins).filter(|m| m.epic_id.as_deref() == Some(thread)).flat_map(|m| &m.files);
    let mut names: Vec<(String, Vec<&Value>)> = vec![];
    for f in files {
        let name = f["name"].as_str().unwrap_or("");
        match names.iter_mut().find(|(n, _)| n == name) {
            Some((_, versions)) if versions.iter().any(|v| v["id"] == f["id"]) => {}
            Some((_, versions)) => versions.push(f),
            None => names.push((name.to_string(), vec![f])),
        }
    }
    let ts = |f: &Value| f["ts"].as_f64().unwrap_or(0.0);
    let newest = |v: Vec<&Value>| v.iter().copied().reduce(|a, b| if ts(b) > ts(a) { b } else { a }).map(|f| (f.clone(), v.len()));
    let mut out: Vec<(Value, usize)> = names.into_iter().filter_map(|(_, v)| newest(v)).collect();
    out.sort_by(|a, b| ts(&b.0).total_cmp(&ts(&a.0)));
    out.truncate(MOST);
    out
}

/// The strip (p-2, 46 px high) and the file clicked in it.
pub fn show(ui: &mut egui::Ui, files: &[(Value, usize)], p: &Palette, hits: &mut Hits) -> Option<Value> {
    let mut clicked = None;
    let strip = egui::ScrollArea::horizontal().id_salt("thread_files").auto_shrink([false, true]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
        egui::Frame::new().inner_margin(8).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_height(30.0);
                ui.spacing_mut().item_spacing.x = 8.0;
                let label = ui.painter().layout_no_wrap(tr("Arquivos desta thread").into(), FontId::proportional(14.0), p.muted_fg);
                let (r, _) = ui.allocate_exact_size(vec2(20.0 + label.size().x, 30.0), Sense::hover());
                icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 8.0, r.center().y), Vec2::splat(16.0)), Icon::FileText, 16.0, p.muted_fg);
                ui.painter().galley(pos2(r.left() + 20.0, r.center().y - label.size().y / 2.0), label, p.muted_fg);
                for (f, n) in files {
                    if chip(ui, f, *n, p, hits) {
                        clicked = Some(f.clone());
                    }
                }
            });
        });
    });
    hits.insert("thread_files".into(), strip.inner_rect);
    clicked
}

/// One file: 1 px border, px-2 py-1, its icon, its name (224 px at most with them) and "v3".
fn chip(ui: &mut egui::Ui, f: &Value, versions: usize, p: &Palette, hits: &mut Hits) -> bool {
    use crate::ds::tooltip::DsTooltip;
    let name = f["name"].as_str().unwrap_or("");
    let v = (versions > 1).then(|| ui.painter().layout_no_wrap(format!("v{versions}"), ds::meta(), p.muted_fg));
    let v_w = v.as_ref().map_or(0.0, |g| 4.0 + g.size().x);
    let mut job = egui::text::LayoutJob::simple_singleline(name.to_string(), FontId::proportional(14.0), p.foreground);
    job.wrap = egui::text::TextWrapping::truncate_at_width(224.0 - 18.0 - 20.0 - v_w);
    let g = ui.fonts_mut(|fo| fo.layout_job(job));
    let (r, resp) = ui.allocate_exact_size(vec2(18.0 + 20.0 + g.size().x + v_w, 30.0), Sense::click());
    let c = ds::colors(ui.ctx());
    ui.painter().rect(r, radius::CONTROL, if resp.hovered() { c.muted } else { c.card }, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    let (x, y) = (r.left() + 9.0, r.center().y);
    icons::paint(ui.painter(), Rect::from_center_size(pos2(x + 8.0, y), Vec2::splat(16.0)), Icon::FileText, 16.0, p.foreground);
    let w = g.size().x;
    ui.painter().galley(pos2(x + 20.0, y - g.size().y / 2.0), g, p.foreground);
    if let Some(v) = v {
        ui.painter().galley(pos2(x + 24.0 + w, y - v.size().y / 2.0), v, p.muted_fg);
    }
    hits.entry("thread_file".into()).or_insert(r);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(name).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Message;
    use serde_json::json;

    #[test]
    fn a_threads_files_by_name_newest_first() {
        let m = |id: i64, thread: Option<&str>, files: Value| Message { id, epic_id: thread.map(String::from), files: files.as_array().unwrap().clone(), ..Default::default() };
        let f = |id: &str, name: &str, ts: i64| json!({"id": id, "name": name, "ts": ts});
        let mut room = Room {
            epics: vec![serde_json::from_value(json!({"id": "e1", "title": "T"})).unwrap()],
            messages: vec![
                m(1, Some("e1"), json!([f("a1", "a.md", 10), f("b1", "b.png", 20)])),
                m(2, Some("e1"), json!([f("a2", "a.md", 30), f("b1", "b.png", 20)])),
                m(3, None, json!([f("c1", "c.md", 99)])),
            ],
            ..Default::default()
        };
        let shown = |room: &Room, thread: &str| list(room, thread).iter().map(|(f, n)| format!("{} {n}", f["id"].as_str().unwrap())).collect::<Vec<_>>();
        assert_eq!(shown(&room, "e1"), ["a2 2", "b1 1"], "the same file twice is one version");
        assert!(shown(&room, "main").is_empty() && shown(&room, "gone").is_empty());
        room.messages.push(m(4, Some("e1"), Value::Array((0..9).map(|i| f(&format!("x{i}"), &format!("{i}.txt"), 100 + i)).collect())));
        assert_eq!(shown(&room, "e1").len(), MOST);
    }
}
