//! The web's Tooltip (decocms/chat web/lib/studio/TooltipContent.svelte, spec: chat-ux areas/ds/tooltip.md): an
//! inverted box (bg `foreground`, text `background`), 12/16 at 500 with -0.005em tracking, padding 8 × 4, radius 10,
//! no border or shadow, and a 10 px square turned 45° (2 px corners) on the side facing the trigger. No delay (but `Tip::delay`): it
//! opens as the pointer rests on the trigger or the trigger takes the keyboard focus; a press on the trigger or Esc
//! closes it until the pointer leaves. Enters in 150 ms `ease` (fade, scale .95 → 1 from the trigger's side, 8 px
//! slide from the trigger); closes at once (the chat's `data-[state=closed]:hidden`). Reduced motion (the system
//! setting on macOS and Windows; Linux has no portable one without a new dependency, so it always animates there)
//! and scripted runs: no entrance at all. The trigger's accessible node gets the text as its description (and as its
//! label when it has none), the web's `aria-describedby` / IconButton `aria-label`.
//!
//! Use: `response.ds_tooltip(text)` (top, offset 0: the web's IconButton), `.ds_tooltip_side(text, Side::Right, 8.0)`
//! (the rail), or `.ds_tip(Tip::stack(..))` / `Tip::new(..).lead(emoji)` for the web's few richer contents (a rail
//! tile's title over its details, a reaction's big emoji before the names).

use super::motion::reduce_motion;
use super::{font, half_leading, radius, text, weight};
use crate::theme::{self, Palette};
use egui::emath::TSTransform;
use egui::epaint::PathShape;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, Galley, Id, Key, LayerId, Order, Painter, Pos2, Rect, Response, Stroke, Vec2, pos2, vec2};
use std::sync::Arc;

/// Where the box goes, relative to its trigger (bits-ui `side`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    pub fn opposite(self) -> Side {
        match self {
            Side::Top => Side::Bottom,
            Side::Bottom => Side::Top,
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }

    /// The unit vector from the box towards its trigger.
    pub fn towards_trigger(self) -> Vec2 {
        match self {
            Side::Top => vec2(0.0, 1.0),
            Side::Bottom => vec2(0.0, -1.0),
            Side::Right => vec2(-1.0, 0.0),
            Side::Left => vec2(1.0, 0.0),
        }
    }
}

/// The arrow element's box (`size-2.5`): floating-ui adds its height to `sideOffset`, so the box sits this far from
/// the trigger at offset 0.
pub const ARROW: f32 = 10.0;
/// The arrow is moved `-50% - 2px` into the box: its center sits this far inside the box's edge.
const ARROW_INSET: f32 = 2.0;
const ARROW_CORNER: f32 = 2.0;
/// `px-2 py-1`.
pub const PAD: Vec2 = vec2(8.0, 4.0);
/// tw-animate-css `animate-in`: 150 ms, CSS `ease`, `--tw-enter-scale: .95`, `--tw-enter-translate-*: 0.5rem`.
pub const ENTER_SECS: f64 = 0.15;
const ENTER_SCALE: f32 = 0.95;
const ENTER_SLIDE: f32 = 8.0;
/// Radix's `skipDelayDuration`: inside one provider (a toolbar), the next tooltip within this appears in place.
const SKIP_SECS: f64 = 0.3;

/// One line of a tooltip: its text, weight and opacity over the box (the web's `font-normal opacity-60` …).
#[derive(Clone, Debug)]
struct Line {
    text: String,
    weight: u16,
    alpha: f32,
}

/// What a tooltip shows and where. `Tip::new` is the web's plain `<TooltipContent>`; the builders add the few
/// per-use classes the chat puts on it.
#[derive(Clone, Debug)]
pub struct Tip {
    lines: Vec<Line>,
    lead: Option<String>,
    /// A shortcut after the label, one `kbd` per key (SidebarTrigger's tooltip).
    keys: Vec<String>,
    side: Side,
    offset: f32,
    max_width: Option<f32>,
    pad_y: f32,
    gap: f32,
    group: Option<&'static str>,
    disabled: bool,
    keep_on_click: bool,
    /// Seconds the pointer rests before it opens (Radix `delayDuration`); 0 = the app's provider.
    delay: f64,
}

impl Tip {
    /// One label (`text-xs font-medium`), top, offset 0.
    pub fn new(text: impl Into<String>) -> Self {
        Tip {
            lines: vec![Line { text: text.into(), weight: weight::MEDIUM, alpha: 1.0 }],
            lead: None,
            keys: vec![],
            side: Side::Top,
            offset: 0.0,
            max_width: None,
            pad_y: PAD.y,
            gap: 0.0,
            group: None,
            disabled: false,
            keep_on_click: false,
            delay: 0.0,
        }
    }

    /// The rail tile's (RailRoom/RailFolder: `flex max-w-64 flex-col gap-0.5 py-1.5`): the first line is the title,
    /// each next line a detail at `font-normal opacity-60`.
    pub fn stack(text: &str) -> Self {
        let mut lines = text.split('\n');
        let mut tip = Tip::new(lines.next().unwrap_or_default()).max_width(256.0);
        tip.pad_y = 6.0;
        tip.gap = 2.0;
        for l in lines {
            tip = tip.meta(l);
        }
        tip
    }

    /// The shortcut after the label (web SidebarTrigger: `flex items-center gap-1.5`, then the keys `gap-0.5`, each a
    /// `kbd` min-w-5 h-5 px-1 rounded-sm, border and fill of the text's colour at 20 % / 10 %, text at 70 %, text-xs
    /// mono).
    pub fn keys<S: Into<String>>(mut self, keys: impl IntoIterator<Item = S>) -> Self {
        self.keys = keys.into_iter().map(Into::into).collect();
        self
    }

    /// A line at `font-normal opacity-80` (RailRoom's summary).
    pub fn note(mut self, text: impl Into<String>) -> Self {
        self.lines.push(Line { text: text.into(), weight: weight::REGULAR, alpha: 0.8 });
        self
    }

    /// A line at `font-normal opacity-60` (RailRoom's details).
    pub fn meta(mut self, text: impl Into<String>) -> Self {
        self.lines.push(Line { text: text.into(), weight: weight::REGULAR, alpha: 0.6 });
        self
    }

    /// MessageReactions' who-reacted: the emoji at `text-2xl leading-none`, then the text at `font-normal`
    /// (`flex max-w-64 items-center gap-2.5 py-2`).
    pub fn lead(mut self, emoji: impl Into<String>) -> Self {
        self.lead = Some(emoji.into());
        for l in &mut self.lines {
            l.weight = weight::REGULAR;
        }
        self.max_width = Some(256.0);
        self.pad_y = 8.0;
        self
    }

    pub fn side(mut self, side: Side, offset: f32) -> Self {
        self.side = side;
        self.offset = offset;
        self
    }

    /// `max-w-*` (the box's outer width).
    pub fn max_width(mut self, w: f32) -> Self {
        self.max_width = Some(w);
        self
    }

    /// The tooltips of one TooltipProvider (a toolbar): moving from one to the next swaps it in place, no entrance.
    pub fn group(mut self, name: &'static str) -> Self {
        self.group = Some(name);
        self
    }

    /// Shown while the trigger is disabled (egui's `on_disabled_hover_text`), not while enabled.
    pub fn disabled(mut self) -> Self {
        self.disabled = true;
        self
    }

    /// Opens after the pointer rests `ms` on the trigger (`<Tooltip delayDuration>`: the inbox rows' 400, the sidebar
    /// trigger's 300); the keyboard focus still opens it at once.
    pub fn delay(mut self, ms: u32) -> Self {
        self.delay = f64::from(ms) / 1000.0;
        self
    }

    /// Stays open through a press on the trigger (TapTooltip's `disableCloseOnTriggerClick`): for a tip that
    /// answers the click ("Link copiado").
    pub fn keep_on_click(mut self) -> Self {
        self.keep_on_click = true;
        self
    }
}

/// `Response` → the web's tooltip. Each returns the response, like egui's `on_hover_text`.
pub trait DsTooltip: Sized {
    /// The plain tooltip, above the trigger (the web's default and IconButton's).
    fn ds_tooltip(self, text: impl Into<String>) -> Self {
        self.ds_tip(Tip::new(text))
    }
    /// The plain tooltip on `side`, `offset` px past the arrow (`sideOffset`).
    fn ds_tooltip_side(self, text: impl Into<String>, side: Side, offset: f32) -> Self {
        self.ds_tip(Tip::new(text).side(side, offset))
    }
    fn ds_tip(self, tip: Tip) -> Self;
}

impl DsTooltip for Response {
    fn ds_tip(self, tip: Tip) -> Self {
        show(&self, &tip);
        self
    }
}

/// Set once per frame by the app: egui's own tooltips (the few left, e.g. the chart's) open without a delay too.
pub fn install(ctx: &egui::Context) {
    ctx.all_styles_mut(|s| {
        s.interaction.tooltip_delay = 0.0;
        s.interaction.tooltip_grace_time = SKIP_SECS as f32;
    });
}

// ---- the pure parts (tested) ----

/// Where the box, its arrow and its scale origin go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub rect: Rect,
    /// The side actually used (flipped when the asked one has no room and the other has).
    pub side: Side,
    /// The center of the arrow's square.
    pub arrow: Pos2,
    /// `--bits-tooltip-content-transform-origin`: the arrow's tip on the trigger's side.
    pub origin: Pos2,
}

/// floating-ui as bits-ui sets it up: `offset(sideOffset + arrow)`, `flip()`, `shift()` along the side (no padding),
/// `arrow()` centered on the trigger and kept clear of the box's rounded corners.
pub fn place(trigger: Rect, size: Vec2, side: Side, offset: f32, bounds: Rect) -> Placement {
    let gap = offset + ARROW;
    let at = |side: Side| -> Rect {
        let min = match side {
            Side::Top => pos2(trigger.center().x - size.x / 2.0, trigger.top() - gap - size.y),
            Side::Bottom => pos2(trigger.center().x - size.x / 2.0, trigger.bottom() + gap),
            Side::Right => pos2(trigger.right() + gap, trigger.center().y - size.y / 2.0),
            Side::Left => pos2(trigger.left() - gap - size.x, trigger.center().y - size.y / 2.0),
        };
        Rect::from_min_size(min, size)
    };
    let fits = |side: Side, r: Rect| -> bool {
        match side {
            Side::Top => r.top() >= bounds.top(),
            Side::Bottom => r.bottom() <= bounds.bottom(),
            Side::Right => r.right() <= bounds.right(),
            Side::Left => r.left() >= bounds.left(),
        }
    };
    let side = if !fits(side, at(side)) && fits(side.opposite(), at(side.opposite())) { side.opposite() } else { side };
    let mut rect = at(side);
    // shift along the side so it stays on screen (the start edge wins when it is wider than the screen)
    let shift = |lo: f32, hi: f32, min: f32, max: f32| -> f32 {
        if hi > max {
            (max - hi).max(min - lo)
        } else if lo < min {
            min - lo
        } else {
            0.0
        }
    };
    match side {
        Side::Top | Side::Bottom => rect = rect.translate(vec2(shift(rect.left(), rect.right(), bounds.left(), bounds.right()), 0.0)),
        Side::Left | Side::Right => rect = rect.translate(vec2(0.0, shift(rect.top(), rect.bottom(), bounds.top(), bounds.bottom()))),
    }
    // the arrow follows the trigger's center, kept off the rounded corners
    let keep = |c: f32, lo: f32, hi: f32| -> f32 {
        let inset = (radius::LG).min((hi - lo) / 2.0);
        c.clamp(lo + inset, hi - inset)
    };
    let (arrow, origin) = match side {
        Side::Top => {
            let x = keep(trigger.center().x, rect.left(), rect.right());
            (pos2(x, rect.bottom() - ARROW_INSET), pos2(x, rect.bottom() + ARROW))
        }
        Side::Bottom => {
            let x = keep(trigger.center().x, rect.left(), rect.right());
            (pos2(x, rect.top() + ARROW_INSET), pos2(x, rect.top() - ARROW))
        }
        Side::Right => {
            let y = keep(trigger.center().y, rect.top(), rect.bottom());
            (pos2(rect.left() + ARROW_INSET, y), pos2(rect.left() - ARROW, y))
        }
        Side::Left => {
            let y = keep(trigger.center().y, rect.top(), rect.bottom());
            (pos2(rect.right() - ARROW_INSET, y), pos2(rect.right() + ARROW, y))
        }
    };
    Placement { rect, side, arrow, origin }
}

/// The entrance at `elapsed` seconds: opacity, scale (around `Placement::origin`) and slide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Enter {
    pub opacity: f32,
    pub scale: f32,
    pub slide: Vec2,
}

pub fn enter(elapsed: f64, side: Side, animate: bool) -> Enter {
    let t = if animate { (elapsed / ENTER_SECS).clamp(0.0, 1.0) as f32 } else { 1.0 };
    let e = ease(t);
    Enter { opacity: e, scale: ENTER_SCALE + (1.0 - ENTER_SCALE) * e, slide: side.towards_trigger() * ENTER_SLIDE * (1.0 - e) }
}

/// CSS `ease`: cubic-bezier(.25, .1, .25, 1).
pub fn ease(t: f32) -> f32 {
    super::motion::bezier(super::motion::EASE, t)
}

/// `text-balance`: the narrowest wrap width (≤ `max`) that keeps the line count `rows_at(max)` gives.
pub fn balanced_width(max: f32, rows_at: impl Fn(f32) -> usize) -> f32 {
    let rows = rows_at(max);
    if rows <= 1 {
        return max;
    }
    let (mut lo, mut hi) = (0.0f32, max);
    for _ in 0..12 {
        let mid = (lo + hi) / 2.0;
        if rows_at(mid) <= rows {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi.ceil().min(max)
}

/// The four corners of a `size` square with `r` rounded corners, turned 45° around `c` (a diamond), as a polygon.
pub fn diamond(c: Pos2, size: f32, r: f32) -> Vec<Pos2> {
    let h = size / 2.0 - r;
    let (sin, cos) = std::f32::consts::FRAC_PI_4.sin_cos();
    let mut pts = Vec::with_capacity(28);
    for (k, (cx, cy)) in [(h, h), (-h, h), (-h, -h), (h, -h)].into_iter().enumerate() {
        for i in 0..=6 {
            let a = (k as f32 * 90.0 + 15.0 * i as f32).to_radians();
            let (x, y) = (cx + r * a.cos(), cy + r * a.sin());
            pts.push(pos2(c.x + x * cos - y * sin, c.y + x * sin + y * cos));
        }
    }
    pts
}

// ---- layout and painting ----

/// The laid out content: the box's size and each piece at its offset inside it.
struct Laid {
    size: Vec2,
    pieces: Vec<(Vec2, Arc<Galley>)>,
    /// The shortcut's `kbd`s: each box (relative to the tooltip) and its key.
    kbds: Vec<(Rect, Arc<Galley>)>,
}

/// `min-w-5 h-5 px-1`.
const KBD: Vec2 = vec2(20.0, 20.0);

fn job(text: &str, size: f32, line_height: f32, w: u16, color: Color32, wrap: f32) -> LayoutJob {
    let mut job = LayoutJob::single_section(
        text.to_owned(),
        TextFormat {
            font_id: font(size, w),
            color,
            line_height: Some(line_height),
            extra_letter_spacing: text::XS.tracking_em * size,
            ..Default::default()
        },
    );
    job.wrap.max_width = wrap;
    job
}

fn lay_out(painter: &Painter, tip: &Tip, p: &Palette, bounds: Rect) -> Laid {
    let outer = tip.max_width.unwrap_or(f32::INFINITY).min(bounds.width());
    let lead = tip.lead.as_ref().map(|e| painter.layout_job(job(e, text::XL2.size, text::XL2.size, weight::REGULAR, p.background, f32::INFINITY)));
    let lead_w = lead.as_ref().map_or(0.0, |g| g.size().x + 10.0);
    let max = (outer - 2.0 * PAD.x - lead_w).max(24.0);
    let (size, lh) = (text::XS.size, text::XS.line_height);
    let mut lines = vec![];
    for l in &tip.lines {
        let color = theme::mix(p.foreground, p.background, l.alpha);
        let rows = |w: f32| painter.layout_job(job(&l.text, size, lh, l.weight, color, w)).rows.len();
        let w = balanced_width(max, rows);
        lines.push(painter.layout_job(job(&l.text, size, lh, l.weight, color, w)));
    }
    let text_w = lines.iter().map(|g| g.size().x).fold(0.0, f32::max);
    let text_h = lines.iter().map(|g| g.size().y).sum::<f32>() + tip.gap * lines.len().saturating_sub(1) as f32;
    let keys: Vec<Arc<Galley>> = tip.keys.iter().map(|k| painter.layout_no_wrap(k.clone(), egui::FontId::monospace(text::XS.size), theme::mix(p.foreground, p.background, 0.7))).collect();
    let key_w = |g: &Arc<Galley>| (g.size().x + 8.0).max(KBD.x);
    let keys_w = if keys.is_empty() { 0.0 } else { 6.0 + keys.iter().map(key_w).sum::<f32>() + 2.0 * (keys.len() - 1) as f32 };
    let inner_h = text_h.max(lead.as_ref().map_or(0.0, |g| g.size().y)).max(if keys.is_empty() { 0.0 } else { KBD.y });
    let mut pieces = vec![];
    let mut x = PAD.x;
    if let Some(g) = lead {
        pieces.push((vec2(x, tip.pad_y + (inner_h - g.size().y) / 2.0), g));
        x += lead_w;
    }
    let mut y = tip.pad_y + (inner_h - text_h) / 2.0;
    for g in lines {
        let h = g.size().y;
        pieces.push((vec2(x, y), g));
        y += h + tip.gap;
    }
    let mut kbds = vec![];
    let mut kx = x + text_w + 6.0;
    for g in keys {
        let r = Rect::from_min_size(pos2(kx, tip.pad_y + (inner_h - KBD.y) / 2.0), vec2(key_w(&g), KBD.y));
        kx = r.right() + 2.0;
        kbds.push((r, g));
    }
    Laid { size: vec2((x + text_w + keys_w + PAD.x).ceil(), (inner_h + 2.0 * tip.pad_y).ceil()), pieces, kbds }
}

fn paint_laid(painter: &Painter, pl: &Placement, laid: &Laid, p: &Palette) {
    painter.add(PathShape::convex_polygon(diamond(pl.arrow, ARROW, ARROW_CORNER), p.foreground, Stroke::NONE));
    painter.rect_filled(pl.rect, radius::LG, p.foreground);
    for (at, g) in &laid.pieces {
        painter.galley(pl.rect.min + *at + vec2(0.0, half_leading(g)), g.clone(), p.background);
    }
    // rounded-sm border-[#fff]/20 bg-[#fff]/10: the box's text colour over the inverted box
    for (r, g) in &laid.kbds {
        let r = r.translate(pl.rect.min.to_vec2());
        painter.rect(r, radius::SM, theme::mix(p.foreground, p.background, 0.1), Stroke::new(1.0, theme::mix(p.foreground, p.background, 0.2)), egui::StrokeKind::Inside);
        painter.galley(r.center() - g.size() / 2.0, g.clone(), p.background);
    }
}

/// Draws `tip` open next to `trigger` on `painter` (no state, no entrance): the gallery's pinned examples.
pub fn paint_static(painter: &Painter, trigger: Rect, tip: &Tip, p: &Palette, bounds: Rect) -> Placement {
    let laid = lay_out(painter, tip, p, bounds);
    let pl = place(trigger, laid.size, tip.side, tip.offset, bounds);
    paint_laid(painter, &pl, &laid, p);
    pl
}

// ---- open / close ----

/// Who is open, since when, and the input that opens or closes it (kept in the context's temp data).
#[derive(Clone, Default)]
struct State {
    open: Option<Id>,
    since: f64,
    instant: bool,
    /// The pass and time this was last drawn: one tooltip per pass, and "still open" across passes.
    pass: u64,
    time: f64,
    group: Option<&'static str>,
    /// Closed by a press or Esc until the pointer leaves (Radix).
    dismissed: Option<Id>,
    /// The focus came from the keyboard (Tab since the last pointer press): focus opens it only then.
    keyboard: bool,
    /// The trigger the pointer rests on, since when and the last pass it did (a tip with a delay).
    resting: Option<(Id, f64, u64)>,
}

fn state_id() -> Id {
    Id::new("ds_tooltip_state")
}

pub(crate) fn layer() -> LayerId {
    LayerId::new(Order::Tooltip, Id::new("ds_tooltip"))
}

fn show(resp: &Response, tip: &Tip) {
    let ctx = &resp.ctx;
    let id = resp.id;
    let (now, pass) = (ctx.input(|i| i.time), ctx.cumulative_pass_nr());
    let (tab, esc, press) = ctx.input(|i| (i.key_pressed(Key::Tab), i.key_pressed(Key::Escape), i.pointer.any_pressed()));
    let mut st = ctx.data(|d| d.get_temp::<State>(state_id())).unwrap_or_default();
    if tab {
        st.keyboard = true;
    }
    if press {
        st.keyboard = false;
    }
    let hovered = if tip.disabled { !resp.enabled() && resp.contains_pointer() } else { resp.hovered() };
    let focused = st.keyboard && resp.has_focus();
    // a right click closes it too, also one that keeps a click's tooltip: its menu opens there
    let pressed = !tip.keep_on_click && (resp.is_pointer_button_down_on() || resp.clicked()) || resp.secondary_clicked();
    if (hovered || focused) && (pressed || esc) {
        st.dismissed = Some(id);
    }
    if st.dismissed == Some(id) && !hovered && !focused {
        st.dismissed = None;
    }
    let dragging_other = ctx.dragged_id().is_some_and(|d| d != id);
    let taken = st.pass == pass && st.open != Some(id);
    let mut want = (hovered || focused) && st.dismissed != Some(id) && !dragging_other && !taken && !super::menu::covers(ctx, resp.layer_id);
    if want && tip.delay > 0.0 && !focused && st.open != Some(id) {
        let since = match st.resting {
            Some((r, t, p)) if r == id && p + 2 >= pass => t,
            _ => now,
        };
        st.resting = Some((id, since, pass));
        let left = tip.delay - (now - since);
        if left > 0.0 {
            want = false;
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
    }
    if want {
        let continuing = st.open == Some(id) && st.pass + 2 >= pass;
        if !continuing {
            let swap = tip.group.is_some() && tip.group == st.group && now - st.time <= SKIP_SECS;
            st.open = Some(id);
            st.since = now;
            st.instant = swap || reduce_motion();
        }
        st.pass = pass;
        st.time = now;
        st.group = tip.group;
    } else if st.open == Some(id) && st.pass != pass {
        st.open = None;
    }
    let (since, instant) = (st.since, st.instant);
    ctx.data_mut(|d| d.insert_temp(state_id(), st));
    describe(resp, tip);
    if !want {
        return;
    }
    let p = if ctx.theme() == egui::Theme::Dark { theme::DARK } else { theme::LIGHT };
    let mut trigger = resp.rect;
    if let Some(t) = ctx.layer_transform_to_global(resp.layer_id) {
        trigger = t * trigger;
    }
    let bounds = ctx.content_rect();
    let mut painter = ctx.layer_painter(layer());
    let laid = lay_out(&painter, tip, &p, bounds);
    let pl = place(trigger, laid.size, tip.side, tip.offset, bounds);
    let elapsed = now - since;
    let e = enter(elapsed, pl.side, !instant);
    if !instant && elapsed < ENTER_SECS {
        ctx.request_repaint();
    }
    ctx.set_transform_layer(layer(), TSTransform::new(pl.origin.to_vec2() * (1.0 - e.scale) + e.slide, e.scale));
    painter.set_opacity(e.opacity);
    paint_laid(&painter, &pl, &laid, &p);
    let text = tip.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
    // the pass number is read before `data_mut`: reading it inside would take the context's lock twice (deadlock)
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(shown_id(), Shown { pass, text, rect: pl.rect, side: pl.side }));
}

/// The tooltip as the trigger's accessible description (and its name when it has none: an icon-only button), open or
/// not, as the web's `aria-describedby`. Nothing while accessibility is off.
fn describe(resp: &Response, tip: &Tip) {
    resp.ctx.accesskit_node_builder(resp.id, |node| {
        let text = tip.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
        if node.label().is_none() {
            node.set_label(text.clone());
        }
        node.set_description(text);
    });
}

/// The last tooltip drawn (for probes): its text, box and side.
#[derive(Clone, Debug)]
pub struct Shown {
    pass: u64,
    pub text: String,
    pub rect: Rect,
    pub side: Side,
}

#[cfg(test)]
impl Shown {
    pub(crate) fn pass(&self) -> u64 {
        self.pass
    }
}

fn shown_id() -> Id {
    Id::new("ds_tooltip_shown")
}

/// The tooltip drawn in this pass or the one before, if any.
pub fn shown(ctx: &egui::Context) -> Option<Shown> {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<Shown>(shown_id())).filter(|s| s.pass + 1 >= pass)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(800.0, 600.0) };

    fn trig(x: f32, y: f32) -> Rect {
        Rect::from_center_size(pos2(x, y), vec2(32.0, 32.0))
    }

    #[test]
    fn top_is_centered_above_past_the_arrow() {
        let pl = place(trig(400.0, 300.0), vec2(60.0, 24.0), Side::Top, 0.0, SCREEN);
        assert_eq!(pl.side, Side::Top);
        assert_eq!(pl.rect, Rect::from_min_size(pos2(370.0, 284.0 - 10.0 - 24.0), vec2(60.0, 24.0)));
        // the arrow's square is centered 2 px inside the bottom edge, under the trigger; its scale origin on the trigger
        assert_eq!(pl.arrow, pos2(400.0, 274.0 - 2.0));
        assert_eq!(pl.origin, pos2(400.0, 284.0));
    }

    #[test]
    fn rail_is_right_with_offset_8() {
        let pl = place(trig(34.0, 300.0), vec2(80.0, 24.0), Side::Right, 8.0, SCREEN);
        assert_eq!(pl.side, Side::Right);
        assert_eq!(pl.rect.left(), 50.0 + 8.0 + 10.0);
        assert_eq!(pl.rect.center().y, 300.0);
        assert_eq!(pl.arrow, pos2(68.0 + 2.0, 300.0));
        assert_eq!(pl.origin, pos2(58.0, 300.0));
    }

    #[test]
    fn bottom_and_left() {
        let pl = place(trig(400.0, 300.0), vec2(60.0, 24.0), Side::Bottom, 4.0, SCREEN);
        assert_eq!((pl.side, pl.rect.top()), (Side::Bottom, 316.0 + 14.0));
        let pl = place(trig(400.0, 300.0), vec2(60.0, 24.0), Side::Left, 0.0, SCREEN);
        assert_eq!((pl.side, pl.rect.right()), (Side::Left, 384.0 - 10.0));
    }

    #[test]
    fn flips_when_the_side_has_no_room() {
        // a trigger at the top of the window: no room above, so it opens below
        let pl = place(trig(400.0, 20.0), vec2(60.0, 24.0), Side::Top, 0.0, SCREEN);
        assert_eq!(pl.side, Side::Bottom);
        assert!(pl.rect.top() >= 36.0);
        // no room either way: it stays where asked
        let pl = place(trig(400.0, 20.0), vec2(60.0, 590.0), Side::Top, 0.0, SCREEN);
        assert_eq!(pl.side, Side::Top);
    }

    #[test]
    fn shifts_onto_the_screen_and_the_arrow_keeps_to_the_trigger() {
        let pl = place(trig(790.0, 300.0), vec2(200.0, 24.0), Side::Top, 0.0, SCREEN);
        assert_eq!(pl.rect.right(), 800.0);
        assert_eq!(pl.arrow.x, 790.0); // still under the trigger
        let pl = place(trig(5.0, 300.0), vec2(200.0, 24.0), Side::Bottom, 0.0, SCREEN);
        assert_eq!(pl.rect.left(), 0.0);
        // a trigger past the corner: the arrow stays off the 10 px rounded corner
        assert_eq!(pl.arrow.x, 10.0);
        let pl = place(trig(34.0, 590.0), vec2(80.0, 40.0), Side::Right, 8.0, SCREEN);
        assert_eq!(pl.rect.bottom(), 600.0);
        assert_eq!(pl.arrow.y, 590.0);
    }

    #[test]
    fn entrance_and_reduced_motion() {
        let start = enter(0.0, Side::Top, true);
        assert_eq!((start.opacity, start.scale), (0.0, 0.95));
        assert_eq!(start.slide, vec2(0.0, 8.0)); // top: rises from 8 px below
        assert_eq!(enter(0.0, Side::Right, true).slide, vec2(-8.0, 0.0)); // right: comes from 8 px to the left
        assert_eq!(enter(0.0, Side::Bottom, true).slide, vec2(0.0, -8.0));
        let end = enter(ENTER_SECS, Side::Top, true);
        assert_eq!((end.opacity, end.scale, end.slide), (1.0, 1.0, Vec2::ZERO));
        let mid = enter(ENTER_SECS / 2.0, Side::Top, true);
        assert!(mid.opacity > 0.5 && mid.opacity < 1.0, "ease is ahead at the half: {}", mid.opacity);
        let still = enter(0.0, Side::Top, false);
        assert_eq!((still.opacity, still.scale, still.slide), (1.0, 1.0, Vec2::ZERO));
    }

    #[test]
    fn css_ease() {
        assert!((ease(0.0)).abs() < 1e-4 && (ease(1.0) - 1.0).abs() < 1e-4);
        assert!((ease(0.5) - 0.8024).abs() < 2e-3, "{}", ease(0.5));
        assert!((ease(0.25) - 0.4085).abs() < 2e-3, "{}", ease(0.25));
    }

    #[test]
    fn balance_keeps_the_row_count_at_the_narrowest_width() {
        // 300 px of words: 2 rows at 200, so balanced to ~150 each
        let rows = |w: f32| (300.0 / w).ceil() as usize;
        let w = balanced_width(200.0, rows);
        assert_eq!(rows(w), 2);
        assert!((150.0..152.0).contains(&w), "{w}");
        assert_eq!(balanced_width(400.0, rows), 400.0); // one row: untouched
    }

    #[test]
    fn diamond_points_along_the_axes() {
        let pts = diamond(pos2(0.0, 0.0), 10.0, 2.0);
        let max_y = pts.iter().map(|p| p.y).fold(f32::MIN, f32::max);
        // a 10 px square turned 45° reaches 7.07 px; the 2 px corners take ~0.83 off the tip
        assert!((max_y - (5.0 * 2f32.sqrt() - 2.0 * (2f32.sqrt() - 1.0))).abs() < 0.05, "{max_y}");
        let max_x = pts.iter().map(|p| p.x).fold(f32::MIN, f32::max);
        assert!((max_x - max_y).abs() < 1e-3);
    }

    #[test]
    fn keys_follow_the_label() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut frame = ctx.run_ui(Default::default(), |ui| {
            let painter = ui.ctx().layer_painter(layer());
            let plain = lay_out(&painter, &Tip::new("Negrito"), &theme::LIGHT, SCREEN);
            let tip = Tip::new("Negrito").keys(["⌘", "B"]);
            let laid = lay_out(&painter, &tip, &theme::LIGHT, SCREEN);
            assert_eq!(laid.kbds.len(), 2);
            // h-5 kbds in a py-1 box: 28 tall; 6 after the label, 2 between, each at least 20 wide
            assert_eq!(laid.size.y, 28.0);
            assert!(laid.kbds[0].0.width() >= 20.0 && laid.kbds[1].0.left() - laid.kbds[0].0.right() == 2.0);
            assert!(laid.size.x >= plain.size.x + 6.0 + 20.0 + 2.0 + 20.0);
        });
        frame.textures_delta.clear();
    }

    #[test]
    fn stack_and_lead() {
        let t = Tip::stack("Sala\n2 esperando você · mensagens novas de pessoas\nNotificações silenciadas");
        assert_eq!(t.lines.len(), 3);
        assert_eq!((t.lines[0].weight, t.lines[0].alpha), (weight::MEDIUM, 1.0));
        assert_eq!((t.lines[1].weight, t.lines[1].alpha), (weight::REGULAR, 0.6));
        assert_eq!((t.max_width, t.pad_y, t.gap), (Some(256.0), 6.0, 2.0));
        let t = Tip::new("Ana e Bruno reagiram").lead("👍").side(Side::Top, 6.0);
        assert_eq!((t.lines[0].weight, t.pad_y, t.max_width, t.offset), (weight::REGULAR, 8.0, Some(256.0), 6.0));
    }
}
