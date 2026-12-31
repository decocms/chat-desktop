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

/// `disabled:opacity-40`.
const DISABLED: f32 = 0.4;

/// `color` (opaque) inside a layer at 40 % over `bg`.
fn faded(color: Color32, bg: Color32) -> Color32 {
    bg.lerp_to_gamma(color, DISABLED)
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
        Variant::Ghost | Variant::Menu => if hover || selected && v == Variant::Menu { l(c.accent, c.accent_foreground) } else { l(none, c.foreground) },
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
    /// `h-auto min-h-*`: at least this tall, and the label wraps to the width there is (a message's pill).
    min_height: f32,
    wrap: bool,
    /// A stable id instead of the next auto id (a choice that grows a ✓ between press and release).
    id: Option<egui::Id>,
    /// What is behind the button, for a disabled one drawn as CSS draws `opacity: .4` (`backdrop`).
    backdrop: Option<Color32>,
    /// No longer a button (an answered question): no click, no hover, no pointer; not dimmed as disabled.
    passive: bool,
    /// An icon-only button's glyph (a call site's `<Icon size={18}>`); `ICON` by default.
    glyph: f32,
    /// A labelled button's icons (`icon_size`); `ICON` by default.
    icon_size: f32,
    /// A key after the label, in a `<kbd>` (`rounded border border-current/30 px-1 text-[11px] leading-4`).
    kbd: Option<String>,
    /// A muted second line under the label (`description`).
    description: Option<String>,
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
            min_height: 0.0,
            wrap: false,
            id: None,
            backdrop: None,
            passive: false,
            glyph: ICON,
            icon_size: ICON,
            kbd: None,
            description: None,
        }
    }

    /// The key that does it, after the label, in a `<kbd>` (web SmartBrief "Triar agora" `T`).
    pub fn kbd(mut self, key: impl Into<String>) -> Self {
        self.kbd = Some(key.into());
        self
    }

    fn kbd_galley(&self, ui: &Ui) -> Option<std::sync::Arc<egui::Galley>> {
        let k = self.kbd.as_ref()?;
        Some(ui.painter().layout_no_wrap(k.clone(), super::font(11.0, super::weight::REGULAR), Color32::PLACEHOLDER))
    }

    /// The pill of every button inside a message (a card's buttons and links, an agent's choices, a permission's
    /// Aprovar/Negar), as the web's chat-interactive/pill.ts: `outline` (the DS secondary), size sm (px 12, gap 6,
    /// 14/20 at 500), `h-auto min-h-8 py-1.5`: 32 tall, a long label wraps inside it instead of past the message.
    pub fn in_message(label: impl Into<String>) -> Self {
        let mut b = Button::new(label).variant(Variant::Outline).size(Size::Sm);
        b.min_height = MESSAGE_HEIGHT;
        b.wrap = true;
        b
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

    /// A menu row with a muted second line under its label (web ShareButton's rows: the label `font-medium` over
    /// `text-xs text-muted-foreground`), spaced as the DS's other two-line row (`command::Size::Lg`: gap 12, `rounded-lg`):
    /// `px-3 py-2`, `gap-3` beside the icons, `gap-0.5` between the lines. The leading icon is centered on both lines
    /// and the trailing one sits at the right edge.
    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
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

    /// No tooltip, an icon button's label's included (it stays the accessible name): what the button opened is under it.
    pub fn no_tip(mut self) -> Self {
        self.tip = None;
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

    /// A labelled button's icon size (the web's `<Icon size={12}>` beside the label); `ICON` (16) when not set.
    pub fn icon_size(mut self, size: f32) -> Self {
        self.icon_size = size;
        self
    }

    /// An icon-only button's glyph size (the web's `<Icon size={18}>` inside an IconButton).
    pub fn glyph(mut self, size: f32) -> Self {
        self.glyph = size;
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

    pub fn id(mut self, id: egui::Id) -> Self {
        self.id = Some(id);
        self
    }

    /// The colour behind it. CSS fades a disabled button as one picture: its icon is 40 % of its own colour over
    /// `bg`. Fading the fill and the icon each to 40 % leaves the icon faint on the fill.
    pub fn backdrop(mut self, bg: Color32) -> Self {
        self.backdrop = Some(bg);
        self
    }

    /// Shown as it was, but no longer a button: no click, no hover.
    pub fn passive(mut self, on: bool) -> Self {
        self.passive = on;
        self
    }

    /// Draw it in `pin`'s state (the gallery).
    pub fn pin(mut self, pin: Pin) -> Self {
        self.pin = Some(pin);
        self
    }

    fn galley(&self, ui: &Ui, color: Color32) -> Arc<Galley> {
        let t = self.size.text();
        let w = if self.variant == Variant::Menu && self.description.is_none() { weight::REGULAR } else { weight::MEDIUM };
        let mut job = LayoutJob::single_section(
            self.label.clone(),
            TextFormat { font_id: font(t.size, w), color, line_height: Some(t.line_height), extra_letter_spacing: t.tracking_em * t.size, ..Default::default() },
        );
        if self.wrap {
            let icons = self.icon.iter().chain(self.trailing.iter()).count() as f32 * (ICON + self.size.gap());
            let has_icon = self.icon.is_some() || self.trailing.is_some();
            job.wrap.max_width = (ui.available_width() - 2.0 * self.size.pad(has_icon) - icons).max(ICON);
        }
        ui.painter().layout_job(job)
    }

    /// What a screen reader says: the label, then the description.
    fn spoken(&self) -> String {
        match &self.description {
            Some(d) => format!("{}, {d}", self.label),
            None => self.label.clone(),
        }
    }

    /// Between the icons and the text.
    fn gap(&self) -> f32 {
        if self.description.is_some() { DESCRIPTION_GAP } else { self.size.gap() }
    }

    fn description_galley(&self, ui: &Ui, color: Color32) -> Option<Arc<Galley>> {
        let d = self.description.as_ref()?;
        let t = text::XS;
        let job = LayoutJob::single_section(
            d.clone(),
            TextFormat { font_id: font(t.size, weight::REGULAR), color, line_height: Some(t.line_height), extra_letter_spacing: t.tracking_em * t.size, ..Default::default() },
        );
        Some(ui.painter().layout_job(job))
    }

    /// The button's size for its content.
    pub fn measure(&self, ui: &Ui) -> Vec2 {
        let h = self.size.height();
        if self.icon_only || self.size.is_icon() {
            return Vec2::splat(h);
        }
        let g = self.galley(ui, Color32::WHITE);
        let has_icon = self.icon.is_some() || self.trailing.is_some();
        let text_w = g.size().x.max(self.description_galley(ui, Color32::WHITE).map_or(0.0, |d| d.size().x));
        let mut w = 2.0 * self.size.pad(has_icon) + text_w;
        for _ in self.icon.iter().chain(self.trailing.iter()) {
            w += self.icon_size + self.gap();
        }
        if let Some(k) = self.kbd_galley(ui) {
            w += self.size.gap() + k.size().x + 8.0;
        }
        // `h-auto min-h-*`: the line's own padding (py) around however many lines the label takes
        let h = if self.min_height > 0.0 { h.max(self.min_height).max(g.size().y + self.min_height - self.size.text().line_height) } else { h };
        // `py-2` around the label's line, `gap-0.5` and the description's
        let h = if self.description.is_some() { 2.0 * DESCRIPTION_PAD_Y + self.size.text().line_height + DESCRIPTION_LINE_GAP + text::XS.line_height } else { h };
        vec2(w.ceil().max(self.min_width), h)
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let ctx = ui.ctx().clone();
        let enabled = self.enabled && ui.is_enabled();
        let mut size = self.measure(ui);
        if self.full_width {
            size.x = size.x.max(ui.available_width());
        }
        // laid out before the allocation: a wrapped label wraps at the width there was, not what is left after it
        let label_galley = self.galley(ui, Color32::PLACEHOLDER);
        let sense = if enabled && !self.passive { Sense::click() } else { Sense::hover() };
        let (rect, resp) = match self.id {
            Some(id) => {
                let (_, rect) = ui.allocate_space(size);
                (rect, ui.interact(rect, id, sense))
            }
            None => ui.allocate_exact_size(size, sense),
        };
        let spoken = self.spoken();
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, &spoken));
        if !ui.is_rect_visible(rect) {
            return resp;
        }
        let (c, dark) = (colors(&ctx), is_dark(&ctx));
        let hovered = enabled && !self.passive && (resp.hovered() && !super::tooltip::quieted(&ctx, rect) || resp.has_focus() && self.variant == Variant::Menu) || matches!(self.pin, Some(Pin::Hover | Pin::Pressed));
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
        let mut fill = rest.fill.lerp_to_gamma(hov.fill, t);
        let mut fg = rest.fg.lerp_to_gamma(hov.fg, t);
        let pressed = enabled && !self.passive && resp.is_pointer_button_down_on() || self.pin == Some(Pin::Pressed);
        let r = if pressed && !reduce { rect.translate(vec2(0.0, 1.0)) } else { rect };
        let radius = if self.description.is_some() { super::radius::LG } else { r.height() / 2.0 };
        let mut painter = ui.painter().clone();
        match self.backdrop.filter(|_| !enabled) {
            Some(bg) => (fill, fg) = (faded(fill, bg), faded(fg, bg)),
            None if !enabled => painter.multiply_opacity(DISABLED),
            None => {}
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
                icons::paint(&painter, Rect::from_center_size(r.center(), Vec2::splat(self.glyph)), i, self.glyph, fg);
            }
        } else if let Some(d) = self.description_galley(ui, c.muted_foreground) {
            let g = label_galley;
            let ic = self.icon_size;
            let pad = self.size.pad(true);
            let mut x = r.left() + pad;
            if let Some(i) = self.icon {
                icons::paint(&painter, Rect::from_min_size(pos2(x, r.center().y - ic / 2.0), Vec2::splat(ic)), i, ic, fg);
                x += ic + self.gap();
            }
            let top = r.top() + DESCRIPTION_PAD_Y;
            painter.galley(pos2(x, top), g, fg);
            painter.galley(pos2(x, top + self.size.text().line_height + DESCRIPTION_LINE_GAP), d, c.muted_foreground);
            if let Some(i) = self.trailing {
                icons::paint(&painter, Rect::from_min_size(pos2(r.right() - pad - ic, r.center().y - ic / 2.0), Vec2::splat(ic)), i, ic, fg);
            }
        } else {
            let g = label_galley;
            let has_icon = self.icon.is_some() || self.trailing.is_some();
            let kbd = self.kbd_galley(ui);
            let ic = self.icon_size;
            let content_w = g.size().x + self.icon.map_or(0.0, |_| ic + self.size.gap()) + self.trailing.map_or(0.0, |_| ic + self.size.gap()) + kbd.as_ref().map_or(0.0, |k| self.size.gap() + k.size().x + 8.0);
            let mut x = if self.variant == Variant::Menu {
                r.left() + self.size.pad(has_icon)
            } else {
                r.center().x - content_w / 2.0
            };
            if let Some(i) = self.icon {
                icons::paint(&painter, Rect::from_min_size(pos2(x, r.center().y - ic / 2.0), Vec2::splat(ic)), i, ic, fg);
                x += ic + self.size.gap();
            }
            let gw = g.size().x;
            painter.galley(text_pos(x, r.center().y, &g), g, fg);
            x += gw + self.size.gap();
            if let Some(i) = self.trailing {
                icons::paint(&painter, Rect::from_min_size(pos2(x, r.center().y - ic / 2.0), Vec2::splat(ic)), i, ic, fg);
                x += ic + self.size.gap();
            }
            if let Some(k) = kbd {
                let b = Rect::from_min_size(pos2(x, r.center().y - 9.0), vec2(k.size().x + 8.0, 18.0));
                painter.rect_stroke(b, super::radius::XS, egui::Stroke::new(1.0, fg.gamma_multiply(0.3)), egui::StrokeKind::Inside);
                painter.galley(b.center() - k.size() / 2.0, k, fg);
            }
        }
        let mut resp = if enabled && !self.passive { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
        if let Some(tip) = self.tip {
            resp = resp.ds_tip(tip);
        }
        resp
    }
}

/// `py-2`: above the label and under the description of a row with a `description`.
const DESCRIPTION_PAD_Y: f32 = super::sp(2.0);
/// `gap-0.5`: between the label and its `description`.
const DESCRIPTION_LINE_GAP: f32 = super::sp(0.5);
/// `gap-3`: between a two-line row's icons and its text (`command::Size::Lg`'s).
const DESCRIPTION_GAP: f32 = super::sp(3.0);

/// `[&_svg:not([class*='size-'])]:size-4`.
pub const ICON: f32 = 16.0;

/// `min-h-8`: a message's pill (`Button::in_message`).
pub const MESSAGE_HEIGHT: f32 = 32.0;

impl Widget for Button {
    fn ui(self, ui: &mut Ui) -> Response {
        self.show(ui)
    }
}
