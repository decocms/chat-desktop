//! A doc's ```mermaid block drawn as its diagram (web features/documents/Mermaid.svelte, mermaid.ts `renderDiagram`).
//! The source goes to SVG with mermaid-rs-renderer (pure Rust, no browser), then to a texture with resvg, in the
//! web's look: a `figure` (rounded-control, border, bg-card, p-4) whose lines and borders are the text's colour, its
//! shapes on `muted`, its labels 14 px sans (Inter here). The texture is kept per source, theme and width (the web
//! re-renders on a 64 px width step). A source it cannot draw (or over 16 000 chars) says so and shows its code:
//! "Não foi possível desenhar o diagrama. O código está abaixo."

use crate::theme::Palette;
use egui::{Color32, ColorImage, Frame, Margin, RichText, Stroke, TextureHandle, TextureOptions, Ui, vec2};
use std::sync::OnceLock;

/// The web's source limit (mermaid.ts: "Diagram source limit").
const MAX_SOURCE: usize = 16_000;

fn hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// The SVG of `source` in the palette's colours (the web's figure CSS: strokes `currentColor`, shapes `fill-muted`,
/// text `fill-current`, 14 px sans), at its own size (`raster` fits it to the figure's width).
pub fn svg(source: &str, p: &Palette) -> anyhow::Result<String> {
    if source.len() > MAX_SOURCE {
        anyhow::bail!("diagram source limit");
    }
    let mut opts = mermaid_rs_renderer::RenderOptions::mermaid_default();
    let t = &mut opts.theme;
    let (fg, shape, card, border) = (hex(p.foreground), hex(p.muted), hex(p.card), hex(p.border));
    t.font_family = "Inter".into();
    t.font_size = 14.0;
    (t.primary_color, t.secondary_color, t.tertiary_color) = (shape.clone(), shape.clone(), shape.clone());
    (t.primary_text_color, t.text_color, t.primary_border_color, t.line_color) = (fg.clone(), fg.clone(), fg.clone(), fg.clone());
    (t.edge_label_background, t.cluster_background, t.cluster_border, t.background) = (card.clone(), card.clone(), border, card);
    (t.sequence_actor_fill, t.sequence_note_fill, t.sequence_activation_fill) = (shape.clone(), shape.clone(), shape);
    (t.sequence_actor_border, t.sequence_actor_line, t.sequence_note_border, t.sequence_activation_border) = (fg.clone(), fg.clone(), fg.clone(), fg);
    // someone's doc text: a panic in the renderer is a diagram it cannot draw, not the app gone
    let source = source.to_string();
    std::panic::catch_unwind(move || mermaid_rs_renderer::render_with_options(&source, opts)).unwrap_or_else(|_| Err(anyhow::anyhow!("renderer panicked")))
}

/// The app's Inter for the labels (no system fonts: the same letters as the rest of the app).
fn fonts() -> &'static resvg::usvg::FontdbResolver {
    static FONTS: OnceLock<resvg::usvg::FontdbResolver> = OnceLock::new();
    FONTS.get_or_init(|| {
        resvg::usvg::FontdbResolver::new(|| {
            let mut db = resvg::usvg::fontdb::Database::new();
            db.load_font_data(include_bytes!("../assets/Inter-Regular.ttf").to_vec());
            db.load_font_data(include_bytes!("../assets/Inter-SemiBold.ttf").to_vec());
            db.set_sans_serif_family("Inter");
            db
        })
    })
}

/// The SVG rasterized at `scale` × its size, at most `max_w` points wide: the image and its size in points.
pub fn raster(svg: &str, max_w: f32, ppp: f32) -> anyhow::Result<(ColorImage, egui::Vec2)> {
    let opts = resvg::usvg::Options { font_family: "Inter".into(), ..Default::default() };
    let resolvers = resvg::usvg::Resolvers { font: fonts(), ..Default::default() };
    let tree = resvg::usvg::Tree::from_str(svg, &opts, &resolvers)?;
    let size = tree.size();
    let k = (max_w / size.width()).min(1.0);
    let pts = vec2(size.width() * k, size.height() * k);
    let (w, h) = ((pts.x * ppp).ceil().max(1.0) as u32, (pts.y * ppp).ceil().max(1.0) as u32);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h).ok_or_else(|| anyhow::anyhow!("diagram too large"))?;
    let s = k * ppp;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(s, s), &mut pixmap.as_mut());
    Ok((ColorImage::from_rgba_premultiplied([w as usize, h as usize], pixmap.data()), pts))
}

/// The web's `<figure aria-label="Diagrama">`: the diagram, or the line and its code when it cannot be drawn.
pub fn figure(ui: &mut Ui, id: egui::Id, source: &str, p: &Palette) {
    Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(crate::ds::radius::CONTROL)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // as the web: the width it draws for steps by 64 (the figure's, less its p-4)
            let w = ((ui.available_width() + 32.0) / 64.0).floor().max(1.0) * 64.0 - 32.0;
            let ppp = ui.ctx().pixels_per_point();
            let key = id.with(("mermaid", source, p.foreground, w as i32, (ppp * 100.0) as i32));
            let drawn = ui.ctx().data(|d| d.get_temp::<Option<(TextureHandle, egui::Vec2)>>(key));
            let drawn = drawn.unwrap_or_else(|| {
                let made = svg(source, p).and_then(|s| raster(&s, w, ppp)).map(|(img, pts)| (ui.ctx().load_texture(format!("mermaid-{key:?}"), img, TextureOptions::LINEAR), pts));
                if let Err(e) = &made {
                    eprintln!("mermaid: {e}");
                }
                let made = made.ok();
                ui.ctx().data_mut(|d| d.insert_temp(key, made.clone()));
                made
            });
            match drawn {
                Some((tex, pts)) => {
                    let r = ui.add(egui::Image::new((tex.id(), pts)));
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, crate::i18n::tr("Diagrama")));
                }
                None => {
                    ui.label(RichText::new(crate::i18n::tr("Não foi possível desenhar o diagrama. O código está abaixo.")).size(crate::ds::text::SM.size).color(p.muted_fg));
                    ui.add_space(8.0);
                    ui.label(RichText::new(source.trim_end()).monospace().size(crate::ds::text::XS.size).color(p.foreground));
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flowchart_draws_and_a_broken_one_does_not() {
        let p = crate::theme::LIGHT;
        let s = svg("flowchart LR\n  A[Pedido] --> B{Aprovado?}\n  B -->|sim| C[Entrega]\n  B -->|não| D[Volta]", &p).expect("draws");
        assert!(s.contains("<svg") && s.contains("Pedido"));
        assert!(svg("sequenceDiagram\n  Ana->>Bia: Oi\n  Bia-->>Ana: Olá", &p).is_ok(), "a sequence diagram too");
        let (img, pts) = raster(&s, 600.0, 2.0).expect("rasterizes");
        assert!(pts.x <= 600.0 && pts.x > 0.0 && pts.y > 0.0);
        assert!(img.pixels.iter().any(|c| c.a() > 0), "ink on the image");
        assert!(svg("flowchart LR\n  A --> ", &p).is_err() || svg("%%%%", &p).is_err());
        assert!(svg(&"a".repeat(MAX_SOURCE + 1), &p).is_err(), "the web's source limit");
    }
}
