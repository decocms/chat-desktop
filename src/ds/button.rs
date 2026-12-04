//! The web's Button and IconButton (decocms/chat web/lib/studio/button.ts, Button.svelte, IconButton.svelte; spec:
//! chat-ux areas/ds/button.md, icon-button.md). Always a pill (`--vb-studio-button-radius: 9999px`; a square icon size
//! is a circle). Text `text-sm` 14/20 at 500 (`menu`: 400; `xs`: 12/16; `xl`: 15/23), icons 16. Background and color
//! move in 150 ms `ease-out-cubic`; a press drops it 1 px at once (not with reduced motion); disabled = 40 % opacity and
//! no click; keyboard focus = the 2 px `ring` outline 2 px outside. `outline`, `tab` (selected) carry `shadow-edge`.
//!
//! Use: `ui.add(Button::new("Salvar"))`, `Button::new("Apagar").variant(Variant::Destructive)`,
//! `Button::icon(Icon::X, "Fechar")` (IconButton: ghost, `icon-sm` 28, the label is its tooltip and accessible name).

use super::elevation::{self, focus_ring, keyboard_focus};
use super::motion::{COLOR_SECS, ease_out_cubic, reduce_motion};
use super::tokens::{Colors, Text};
use super::tooltip::{DsTooltip, Side, Tip};
use super::{colors, font, is_dark, text, text_pos, weight};
use crate::icons::{self, Icon};
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, CursorIcon, Galley, Rect, Response, Sense, Ui, Vec2, Widget, WidgetInfo, WidgetType, pos2, vec2};
use std::sync::Arc;

/// `buttonVariants.variant`, the ones the chat uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// The screen's one main action: `primary`.
    Default,
    Secondary,
    /// The common action over a card: `card` + `shadow-edge`.
    Outline,
    /// Bars and headers: no fill until hover (`accent`).
    Ghost,
    GhostDestructive,
    Destructive,
    Success,
    /// The lime (`brand`): starting work.
    Brand,
    Link,
    /// A view switch: selected = `card` + `shadow-edge`.
    Tab,
    /// A menu row: full width, left aligned, 400.
    Menu,
}

/// `buttonVariants.size`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Default,
    Sm,
    Xs,
    Lg,
    Xl,
    Icon,
    IconSm,
    IconXs,
}

impl Size {
    /// `h-*` / `size-*`.
    pub fn height(self) -> f32 {
        match self {
            Size::Default | Size::Icon => 32.0,
            Size::Sm | Size::IconSm => 28.0,
            Size::Xs | Size::IconXs => 24.0,
            Size::Lg => 40.0,
            Size::Xl => 48.0,
        }
    }

    /// Side padding: text only / with an icon (`has-[>svg]:px-*`).
    pub fn pad(self, with_icon: bool) -> f32 {
        let (plain, icon) = match self {
            Size::Default => (14.0, 12.0),
            Size::Sm => (12.0, 10.0),
            Size::Xs => (10.0, 8.0),
            Size::Lg => (18.0, 16.0),
            Size::Xl => (24.0, 20.0),
            Size::Icon | Size::IconSm | Size::IconXs => (0.0, 0.0),
        };
        if with_icon { icon } else { plain }
    }

    /// `gap-*` between icon and label.
    pub fn gap(self) -> f32 {
        match self {
            Size::Sm => 6.0,
            Size::Xs => 4.0,
            _ => 8.0,
        }
    }

    pub fn text(self) -> Text {
        match self {
            Size::Xs => text::XS,
            Size::Xl => text::BASE,
            _ => text::SM,
        }
    }

    pub fn is_icon(self) -> bool {
        matches!(self, Size::Icon | Size::IconSm | Size::IconXs)
    }
}

/// The colors of one state of a variant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub fill: Color32,
    pub fg: Color32,
    /// Carries `shadow-edge`.
    pub edge: bool,
}

/// `variant` at rest or hovered (and `selected`: `aria-pressed` / an open menu's trigger), from the theme's tokens.
pub fn look(v: Variant, hover: bool, selected: bool, c: &Colors, dark: bool) -> Look {
    let none = Color32::TRANSPARENT;
    let l = |fill, fg| Look { fill, fg, edge: false };
    match v {
        Variant::Default => l(if hover { c.primary_hover } else { c.primary }, c.primary_foreground),
        Variant::Secondary => l(if hover { c.secondary_hover } else { c.secondary }, c.secondary_foreground),
        Variant::Outline => {
            // hover: --vb-studio-outline-hover-background (light accent, dark input at 50 %)
            let hover_bg = if dark { c.input.gamma_multiply(0.5) } else { c.accent };
            let (fill, fg) = if selected {
                (c.accent, c.accent_foreground)
            } else if hover {
                (hover_bg, c.accent_foreground)
            } else {
                (c.card, c.card_foreground)
            };
            Look { fill, fg, edge: true }
        }
        Variant::Ghost | Variant::Menu => if hover { l(c.accent, c.accent_foreground) } else { l(none, c.foreground) },
        Variant::GhostDestructive => if hover { l(c.accent, c.destructive) } else { l(none, c.muted_foreground) },
        Variant::Destructive => {
            let rest = if dark { c.destructive.gamma_multiply(0.7) } else { c.destructive };
            l(if hover { c.destructive.gamma_multiply(0.85) } else { rest }, c.destructive_foreground)
        }
        Variant::Success => l(if hover { c.success.gamma_multiply(0.9) } else { c.success }, c.success_foreground),
        Variant::Brand => l(if hover { c.brand.gamma_multiply(0.85) } else { c.brand }, c.brand_foreground),
        Variant::Link => l(none, if hover { c.foreground } else { c.foreground.gamma_multiply(0.8) }),
        Variant::Tab => {
            if selected {
                Look { fill: c.card, fg: c.card_foreground, edge: true }
            } else if hover {
                l(c.accent, c.foreground)
            } else {
                l(none, c.muted_foreground)
            }
        }
    }
}

/// A state pinned for the gallery (the live button follows the pointer and keyboard).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pin {
    Hover,
    Pressed,
    Focus,
}

/// A button. Build it, then `ui.add(..)` (or `.show(ui)`).
#[must_use]
pub struct Button {
    label: String,
    icon: Option<Icon>,
    trailing: Option<Icon>,
    variant: Variant,
    size: Size,
    selected: bool,
    enabled: bool,
    icon_only: bool,
    tip: Option<Tip>,
    color: Option<Color32>,
    hover_fill: Option<Color32>,
    hover_color: Option<Color32>,
    min_width: f32,
    full_width: bool,
    pin: Option<Pin>,
}

impl Button {
    /// A `default` (primary) button of the default size with `label`.
    pub fn new(label: impl Into<String>) -> Self {
        Button {
            label: label.into(),
            icon: None,
            trailing: None,
            variant: Variant::Default,
            size: Size::Default,
            selected: false,
            enabled: true,
            icon_only: false,
            tip: None,
            color: None,
            hover_fill: None,
            hover_color: None,
            min_width: 0.0,
            full_width: false,
            pin: None,
        }
    }

    /// The web's IconButton: `icon` alone, `ghost`, `icon-sm` (28, a circle); `label` is the tooltip (top) and the
    /// accessible name.
    pub fn icon(icon: Icon, label: impl Into<String>) -> Self {
        let label = label.into();
        let mut b = Button::new(label.clone()).variant(Variant::Ghost).size(Size::IconSm);
        b.icon = Some(icon);
        b.icon_only = true;
        b.tip = Some(Tip::new(label));
        b
    }

    pub fn variant(mut self, v: Variant) -> Self {
        self.variant = v;
        if v == Variant::Menu {
            self.full_width = true;
        }
        self
    }

    pub fn size(mut self, s: Size) -> Self {
        self.size = s;
        self
    }

    /// A leading 16 px icon.
    pub fn leading(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A trailing 16 px icon (a menu trigger's chevron).
    pub fn trailing(mut self, icon: Icon) -> Self {
        self.trailing = Some(icon);
        self
    }

    /// `aria-pressed` / `data-state=open`: `outline` and `tab` paint it.
    pub fn selected(mut self, on: bool) -> Self {
        self.selected = on;
        self
    }

    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }

    /// A tooltip (top). An icon button has its label's already.
    pub fn tooltip(mut self, text: impl Into<String>) -> Self {
        self.tip = Some(Tip::new(text));
        self
    }

    /// A richer tooltip than the label (a shortcut's keys: `Tip::keys`).
    pub fn tip(mut self, tip: Tip) -> Self {
        self.tip = Some(tip);
        self
    }

    /// The IconButton's `tooltipSide`.
    pub fn tooltip_side(mut self, side: Side, offset: f32) -> Self {
        self.tip = self.tip.map(|t| t.side(side, offset));
        self
    }

    /// The resting text/icon color (a call site's `text-muted-foreground`).
    pub fn color(mut self, c: Color32) -> Self {
        self.color = Some(c);
        self
    }

    /// The hover fill and color (a call site's `hover:bg-secondary-hover hover:text-foreground`).
    pub fn hover(mut self, fill: Color32, color: Color32) -> Self {
        self.hover_fill = Some(fill);
        self.hover_color = Some(color);
        self
    }

    pub fn min_width(mut self, w: f32) -> Self {
        self.min_width = w;
        self
    }

    /// `w-full`.
    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// Draw it in `pin`'s state (the gallery).
    pub fn pin(mut self, pin: Pin) -> Self {
        self.pin = Some(pin);
        self
    }

    fn galley(&self, ui: &Ui, color: Color32) -> Arc<Galley> {
        let t = self.size.text();
        let w = if self.variant == Variant::Menu { weight::REGULAR } else { weight::MEDIUM };
        let job = LayoutJob::single_section(
            self.label.clone(),
            TextFormat { font_id: font(t.size, w), color, line_height: Some(t.line_height), extra_letter_spacing: t.tracking_em * t.size, ..Default::default() },
        );
        ui.painter().layout_job(job)
    }

    /// The button's size for its content.
    pub fn measure(&self, ui: &Ui) -> Vec2 {
        let h = self.size.height();
        if self.icon_only || self.size.is_icon() {
            return Vec2::splat(h);
        }
        let g = self.galley(ui, Color32::WHITE);
        let has_icon = self.icon.is_some() || self.trailing.is_some();
        let mut w = 2.0 * self.size.pad(has_icon) + g.size().x;
        for _ in self.icon.iter().chain(self.trailing.iter()) {
            w += ICON + self.size.gap();
        }
        vec2(w.ceil().max(self.min_width), h)
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let ctx = ui.ctx().clone();
        let enabled = self.enabled && ui.is_enabled();
        let mut size = self.measure(ui);
        if self.full_width {
            size.x = size.x.max(ui.available_width());
        }
        let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
        let label = self.label.clone();
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, &label));
        if !ui.is_rect_visible(rect) {
            return resp;
        }
        let (c, dark) = (colors(&ctx), is_dark(&ctx));
        let hovered = enabled && (resp.hovered() || resp.has_focus() && self.variant == Variant::Menu) || matches!(self.pin, Some(Pin::Hover | Pin::Pressed));
        let reduce = reduce_motion();
        let t = if self.pin.is_some() { if hovered { 1.0 } else { 0.0 } } else {
            ctx.animate_bool_with_time_and_easing(resp.id.with("ds_hover"), hovered, if reduce { 0.0 } else { COLOR_SECS }, ease_out_cubic)
        };
        let mut rest = look(self.variant, false, self.selected, c, dark);
        let mut hov = look(self.variant, true, self.selected, c, dark);
        if let Some(col) = self.color {
            rest.fg = col;
        }
        if let Some(f) = self.hover_fill {
            hov.fill = f;
        }
        if let Some(col) = self.hover_color {
            hov.fg = col;
        }
        let fill = rest.fill.lerp_to_gamma(hov.fill, t);
        let fg = rest.fg.lerp_to_gamma(hov.fg, t);
        let pressed = enabled && resp.is_pointer_button_down_on() || self.pin == Some(Pin::Pressed);
        let r = if pressed && !reduce { rect.translate(vec2(0.0, 1.0)) } else { rect };
        let radius = r.height() / 2.0;
        let mut painter = ui.painter().clone();
        if !enabled {
            painter.multiply_opacity(0.4);
        }
        let edge = if rest.edge || hov.edge && t > 0.5 { elevation::edge(dark, c) } else { vec![] };
        elevation::paint_outer(&painter, r, radius, &edge);
        painter.rect_filled(r, radius, fill);
        let focused = self.pin == Some(Pin::Focus) || enabled && resp.has_focus() && keyboard_focus(&ctx);
        if focused {
            focus_ring(&painter, r, radius, c.ring);
        }
        if self.icon_only || self.size.is_icon() {
            if let Some(i) = self.icon {
                icons::paint(&painter, Rect::from_center_size(r.center(), Vec2::splat(ICON)), i, ICON, fg);
            }
        } else {
            let g = self.galley(ui, fg);
            let has_icon = self.icon.is_some() || self.trailing.is_some();
            let content_w = g.size().x + self.icon.map_or(0.0, |_| ICON + self.size.gap()) + self.trailing.map_or(0.0, |_| ICON + self.size.gap());
            let mut x = if self.variant == Variant::Menu {
                r.left() + self.size.pad(has_icon)
            } else {
                r.center().x - content_w / 2.0
            };
            if let Some(i) = self.icon {
                icons::paint(&painter, Rect::from_min_size(pos2(x, r.center().y - ICON / 2.0), Vec2::splat(ICON)), i, ICON, fg);
                x += ICON + self.size.gap();
            }
            let gw = g.size().x;
            painter.galley(text_pos(x, r.center().y, &g), g, fg);
            x += gw + self.size.gap();
            if let Some(i) = self.trailing {
                icons::paint(&painter, Rect::from_min_size(pos2(x, r.center().y - ICON / 2.0), Vec2::splat(ICON)), i, ICON, fg);
            }
        }
        let mut resp = if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
        if let Some(tip) = self.tip {
            resp = resp.ds_tip(tip);
        }
        resp
    }
}

/// `[&_svg:not([class*='size-'])]:size-4`.
pub const ICON: f32 = 16.0;

impl Widget for Button {
    fn ui(self, ui: &mut Ui) -> Response {
        self.show(ui)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ds::tokens::{DARK, LIGHT};

    /// Per size: the label galley's height, its baseline and the cap ink's room above and below inside the line box.
    fn label_metrics(scale: f32) -> Vec<(Size, f32, f32, f32, f32)> {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(scale);
        crate::install_fonts(&ctx);
        let mut out = Vec::new();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 300.0))), ..Default::default() };
        let mut frame = ctx.run_ui(input, |ui| {
            out.clear();
            for size in [Size::Xs, Size::Sm, Size::Default, Size::Lg, Size::Xl] {
                let g = Button::new("HE").size(size).galley(ui, Color32::WHITE);
                let row = &g.rows[0];
                let glyph = &row.glyphs[0];
                // painted as `show` does: the line box centred, the glyphs moved by the half-leading
                // (the tessellator snaps text to device pixels)
                let shift = (text_pos(0.0, g.size().y / 2.0, &g).y * scale).round() / scale;
                let baseline = shift + row.pos.y + glyph.pos.y;
                let top = baseline + glyph.uv_rect.offset.y;
                let bottom = top + glyph.uv_rect.size.y;
                out.push((size, g.size().y, baseline, top, g.size().y - bottom));
            }
        });
        frame.textures_delta.clear();
        out
    }

    /// The label sits in its line box as in a browser (leading split evenly, `ds::text_pos`), which centres Inter's
    /// capitals, and `show` centres the box in the pill. egui alone leaves the whole leading below: 14/20 text sat
    /// 1.5 px high in a 32 px button (the confirm dialog's "Cancel" / "Arquivar").
    #[test]
    fn label_ink_is_vertically_centred() {
        for scale in [1.0, 2.0] {
            for (size, h, baseline, above, below) in label_metrics(scale) {
                assert_eq!(h, size.text().line_height, "{size:?} @{scale}x: the galley is the line box");
                // within half a point on a Retina screen, one device pixel at 1×
                assert!((above - below).abs() <= f32::max(0.5, 1.0 / scale), "{size:?} @{scale}x: cap ink {above} px from the top, {below} px from the bottom");
                if size == Size::Default && scale == 2.0 {
                    // 14 px Inter in a 20 px line: the 13.6 px ascent + half of the 3 px of leading, as a browser lays it out
                    assert_eq!(baseline, 15.0, "the baseline sits where a browser puts it");
                }
            }
        }
    }

    #[test]
    fn sizes_are_the_webs() {
        let all = [Size::Default, Size::Sm, Size::Xs, Size::Lg, Size::Xl, Size::Icon, Size::IconSm, Size::IconXs];
        let h: Vec<f32> = all.iter().map(|s| s.height()).collect();
        assert_eq!(h, [32.0, 28.0, 24.0, 40.0, 48.0, 32.0, 28.0, 24.0]);
        assert_eq!((Size::Default.pad(false), Size::Default.pad(true)), (14.0, 12.0));
        assert_eq!((Size::Xl.pad(false), Size::Xs.pad(true)), (24.0, 8.0));
        assert_eq!((Size::Sm.gap(), Size::Xs.gap(), Size::Lg.gap()), (6.0, 4.0, 8.0));
        assert_eq!(Size::Xs.text(), text::XS);
        assert_eq!(Size::Xl.text(), text::BASE);
        assert_eq!(Size::Default.text(), text::SM);
    }

    #[test]
    fn colors_come_from_the_tokens() {
        let d = look(Variant::Default, false, false, &LIGHT, false);
        assert_eq!((d.fill, d.fg, d.edge), (LIGHT.primary, LIGHT.primary_foreground, false));
        assert_eq!(look(Variant::Default, true, false, &LIGHT, false).fill, LIGHT.primary_hover);
        let o = look(Variant::Outline, false, false, &LIGHT, false);
        assert_eq!((o.fill, o.fg, o.edge), (LIGHT.card, LIGHT.card_foreground, true));
        assert_eq!(look(Variant::Outline, true, false, &LIGHT, false).fill, LIGHT.accent);
        assert_eq!(look(Variant::Outline, true, false, &DARK, true).fill, DARK.input.gamma_multiply(0.5));
        assert_eq!(look(Variant::Outline, false, true, &DARK, true).fill, DARK.accent);
        assert_eq!(look(Variant::Ghost, false, false, &LIGHT, false).fill, Color32::TRANSPARENT);
        assert_eq!(look(Variant::Ghost, true, false, &DARK, true).fill, DARK.accent);
        assert_eq!(look(Variant::GhostDestructive, true, false, &LIGHT, false).fg, LIGHT.destructive);
        // destructive: 70 % in dark at rest, 85 % on hover
        assert_eq!(look(Variant::Destructive, false, false, &LIGHT, false).fill, LIGHT.destructive);
        assert_eq!(look(Variant::Destructive, false, false, &DARK, true).fill, DARK.destructive.gamma_multiply(0.7));
        assert_eq!(look(Variant::Destructive, true, false, &DARK, true).fill, DARK.destructive.gamma_multiply(0.85));
        let tab = look(Variant::Tab, false, true, &LIGHT, false);
        assert_eq!((tab.fill, tab.edge), (LIGHT.card, true));
        assert_eq!(look(Variant::Tab, false, false, &LIGHT, false).fg, LIGHT.muted_foreground);
    }
}
