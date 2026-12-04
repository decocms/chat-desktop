//! The pixel parity check's desktop side (bench/parity.ts). A check names a region ("sidebar.chips", "composer"):
//! on the web it is a CSS selector's box, here the rect the UI marks under that name while it draws. With
//! `DECO_PARITY=1` and `DECO_SCREENSHOT=<png>`, the screenshot also writes `<png>.rects.json`: the frame's marks and
//! the probe targets (`hits`), in points, with the pixels per point of the PNG.
//!
//! Without `DECO_PARITY` nothing is recorded: `mark` returns at once and the app draws as it always does.

use egui::{Context, Id, Rect, Ui};
use std::collections::HashMap;
use std::sync::OnceLock;

/// Whether this run records regions (`DECO_PARITY` set and not "0").
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("DECO_PARITY").is_ok_and(|v| !v.is_empty() && v != "0"))
}

#[derive(Clone, Default)]
struct Marks(HashMap<String, Rect>);

fn id() -> Id {
    Id::new("parity_marks")
}

/// Records `rect` (points, screen space) as the region `name` for this frame. The last mark of a name in a frame wins:
/// a list that marks each row leaves its newest (the one drawn last), like the web's `:last-of-type` selector.
pub fn mark(ui: &Ui, name: &str, rect: Rect) {
    if enabled() {
        record(ui.ctx(), name, rect);
    }
}

fn record(ctx: &Context, name: &str, rect: Rect) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Marks>(id()).0.insert(name.to_string(), rect);
    });
}

/// Forgets the last frame's marks (called as a frame starts).
pub fn clear(ctx: &Context) {
    if enabled() {
        ctx.data_mut(|d| d.remove::<Marks>(id()));
    }
}

/// The JSON written next to a screenshot: `{"ppp", "rects": {name: [x, y, w, h]}}`, the marks over the hits.
pub fn rects_json(ctx: &Context, hits: &HashMap<String, Rect>) -> String {
    let marks = ctx.data(|d| d.get_temp::<Marks>(id())).unwrap_or_default();
    let mut all: Vec<(&String, &Rect)> = hits.iter().filter(|(k, _)| !marks.0.contains_key(*k)).chain(marks.0.iter()).collect();
    all.sort_by(|a, b| a.0.cmp(b.0));
    let rects: serde_json::Map<String, serde_json::Value> =
        all.into_iter().map(|(k, r)| (k.clone(), serde_json::json!([r.min.x, r.min.y, r.width(), r.height()]))).collect();
    serde_json::json!({ "ppp": ctx.pixels_per_point(), "rects": rects }).to_string()
}

/// Writes `<png>.rects.json` when this run records regions.
pub fn dump(ctx: &Context, png: &str, hits: &HashMap<String, Rect>) {
    if enabled() {
        let _ = std::fs::write(format!("{png}.rects.json"), rects_json(ctx, hits));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    #[test]
    fn marks_and_hits_go_out_in_points_and_the_last_mark_wins() {
        let ctx = Context::default();
        record(&ctx, "composer", Rect::from_min_size(pos2(0.0, 0.0), vec2(1.0, 1.0)));
        record(&ctx, "composer", Rect::from_min_size(pos2(10.0, 20.0), vec2(300.0, 64.0)));
        let hits = HashMap::from([("composer".to_string(), Rect::NOTHING), ("rail_home".to_string(), Rect::from_min_size(pos2(1.0, 2.0), vec2(40.0, 40.0)))]);
        let j: serde_json::Value = serde_json::from_str(&rects_json(&ctx, &hits)).unwrap();
        assert_eq!(j["rects"]["composer"], serde_json::json!([10.0, 20.0, 300.0, 64.0]));
        assert_eq!(j["rects"]["rail_home"], serde_json::json!([1.0, 2.0, 40.0, 40.0]));
        assert_eq!(j["ppp"], serde_json::json!(1.0));
        ctx.data_mut(|d| d.remove::<Marks>(id()));
        assert!(serde_json::from_str::<serde_json::Value>(&rects_json(&ctx, &HashMap::new())).unwrap()["rects"].as_object().unwrap().is_empty());
    }
}
