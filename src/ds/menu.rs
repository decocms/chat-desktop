//! The web's DropdownMenu and ContextMenu (decocms/chat web/lib/studio/DropdownMenu*.svelte, ContextMenu*.svelte;
//! spec: chat-ux areas/ds/dropdown-menu.md, context-menu.md).
//!
//! Content: `popover` fill, 1 px `border`, `shadow-md`, padding 4, min width 128, radius 10 (`rounded-lg`; a context
//! menu 8, a submenu 8 with `shadow-lg`), 4 from its trigger. Item: 32 high (`px-2 py-1.5`, 14/20 at 400), gap 8, a
//! 16 px `muted-foreground` icon, radius 10 (context: 6); the one highlight (pointer or ↑/↓) fills `accent`; a
//! destructive item is `destructive` and highlights `destructive` at 10 % (dark 20 %); disabled at 50 %. Separator:
//! 1 px `border` across the padding, 4 above and below. Label: `px-2 py-1.5` at 500. Shortcut: 12/16 `muted-foreground`,
//! tracking .1em, at the right. A checkbox item keeps 32 at the left for its ✓. Motion: `float.rs`.
//!
//! Keyboard: ↑/↓ move (wrapping), Home/End, Enter/Space choose, → opens a submenu, ← and Esc close.
//!
//! Use: `Dropdown::new(&trigger).show(|m| { if m.item(Item::new("Copiar").icon(Icon::Copy)).clicked() { … } })`
//! (opens and closes itself on the trigger's click); `ContextMenu::new(&resp).show(..)` (right click, at the pointer);
//! or `Menu::new(id, anchor).show(ctx, ..)` when the caller holds the open state.

use super::elevation::{SHADOW_LG, SHADOW_MD};
use super::float::{self, Align, Anchor, Side, Surface};
use super::tokens::Colors;
use super::{colors, font, is_dark, text, text_pos, weight};
use crate::icons::{self, Icon};
use egui::text::{LayoutJob, TextFormat};
use egui::{Context, CursorIcon, Galley, Id, Key, Rect, Response, Sense, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2};
use std::sync::Arc;

/// `min-w-[8rem]`.
pub const MIN_WIDTH: f32 = 128.0;
/// `p-1`.
pub const PAD: f32 = 4.0;
/// An item's height: 20 line + 2 × 6.
pub const ITEM_H: f32 = 32.0;
/// The dropdown's `sideOffset`.
pub const OFFSET: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dropdown,
    Context,
    /// A submenu's content (either kind).
    Sub,
}

impl Kind {
    /// The content's radius.
    pub fn radius(self) -> f32 {
        match self {
            Kind::Dropdown => super::radius::LG,
            Kind::Context | Kind::Sub => super::radius::MD,
        }
    }

    /// An item's radius (`rounded-lg` in the dropdown, `rounded-sm` in the context menu).
    pub fn item_radius(self) -> f32 {
        match self {
            Kind::Dropdown | Kind::Sub => super::radius::LG,
            Kind::Context => super::radius::SM,
        }
    }
}

/// The content's surface for `kind`.
pub fn surface(kind: Kind, c: &Colors) -> Surface {
    Surface {
        fill: c.popover,
        border: Some(c.border),
        radius: kind.radius(),
        pad: Vec2::splat(PAD),
        shadows: if kind == Kind::Sub { SHADOW_LG.to_vec() } else { SHADOW_MD.to_vec() },
        min_width: MIN_WIDTH,
        width: None,
    }
}

/// One row.
#[derive(Clone, Default)]
#[must_use]
pub struct Item {
    label: String,
    icon: Option<Icon>,
    shortcut: Option<String>,
    detail: Option<String>,
    destructive: bool,
    checked: Option<bool>,
    disabled: bool,
    inset: bool,
    keep_open: bool,
    sub: bool,
    trailing_check: bool,
    pin_hl: bool,
    icon_color: Option<egui::Color32>,
    solid: bool,
    strong: bool,
}

impl Item {
    pub fn new(label: impl Into<String>) -> Self {
        Item { label: label.into(), ..Default::default() }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The icon in its own color (a folder's tint).
    pub fn icon_color(mut self, c: egui::Color32) -> Self {
        self.icon_color = Some(c);
        self
    }

    /// `DropdownMenuShortcut`.
    pub fn shortcut(mut self, s: impl Into<String>) -> Self {
        self.shortcut = Some(s.into());
        self
    }

    /// A muted note right after the label (the composer's `<small>ou Cmd+V</small>`): 12 px, 8 after it.
    pub fn detail(mut self, s: impl Into<String>) -> Self {
        self.detail = Some(s.into());
        self
    }

    /// `variant="destructive"`.
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    /// A destructive row highlighted solid (`bg-destructive text-destructive-foreground`: the room menu's Arquivar
    /// and Sair).
    pub fn solid(mut self) -> Self {
        self.solid = true;
        self
    }

    /// `DropdownMenuCheckboxItem` / `RadioItem`: ✓ in the 32 px at the left when on.
    pub fn checked(mut self, on: bool) -> Self {
        self.checked = Some(on);
        self
    }

    /// The current choice marked with a ✓ at the right (the chat's own pickers: the room bar's ⋮, Tema).
    pub fn current(mut self, on: bool) -> Self {
        self.trailing_check = on;
        self
    }

    pub fn enabled(mut self, on: bool) -> Self {
        self.disabled = !on;
        self
    }

    /// `inset`: the label starts at 32, in line with items that have a mark.
    pub fn inset(mut self) -> Self {
        self.inset = true;
        self
    }

    /// Drawn highlighted (the gallery).
    pub fn pin_highlight(mut self) -> Self {
        self.pin_hl = true;
        self
    }

    /// `font-semibold` (the thread status menu's current state).
    pub fn strong(mut self, on: bool) -> Self {
        self.strong = on;
        self
    }

    /// Choosing it leaves the menu open.
    pub fn keep_open(mut self) -> Self {
        self.keep_open = true;
        self
    }
}

#[derive(Clone, Copy, Default)]
struct State {
    /// The highlighted item (pointer or keys).
    hl: Option<usize>,
    /// Items drawn last frame (for the keys' wrap).
    count: usize,
    /// Inner width last frame: items fill it.
    width: f32,
    /// The open submenu (its index).
    sub: Option<usize>,
    /// The open submenu was opened from the keys (→/Enter): it takes them. A hover-opened one leaves them here.
    sub_keys: bool,
    /// Hovered last frame (a pointer move re-highlights).
    pointer_hl: Option<usize>,
}

/// The inside of an open menu: items, separators, labels, submenus, and any `Ui` content (it derefs to the `Ui`).
pub struct MenuUi<'a> {
    pub ui: &'a mut Ui,
    id: Id,
    kind: Kind,
    st: State,
    n: usize,
    close: bool,
    choose: bool,
    right: bool,
    c: &'static Colors,
    dark: bool,
}

impl std::ops::Deref for MenuUi<'_> {
    type Target = Ui;
    fn deref(&self) -> &Ui {
        self.ui
    }
}

impl std::ops::DerefMut for MenuUi<'_> {
    fn deref_mut(&mut self) -> &mut Ui {
        self.ui
    }
}

fn job(text: &str, size: f32, line: f32, w: u16, tracking: f32, color: egui::Color32) -> LayoutJob {
    LayoutJob::single_section(
        text.to_owned(),
        TextFormat { font_id: font(size, w), color, line_height: Some(line), extra_letter_spacing: tracking * size, ..Default::default() },
    )
}

/// An item's colors: (fill, text, icon) for highlighted or not.
pub fn item_colors(destructive: bool, highlighted: bool, c: &Colors, dark: bool) -> (egui::Color32, egui::Color32, egui::Color32) {
    match (destructive, highlighted) {
        (true, true) => (c.destructive.gamma_multiply(if dark { 0.2 } else { 0.1 }), c.destructive, c.destructive),
        (true, false) => (egui::Color32::TRANSPARENT, c.destructive, c.destructive),
        (false, true) => (c.accent, c.accent_foreground, c.muted_foreground),
        (false, false) => (egui::Color32::TRANSPARENT, c.popover_foreground, c.muted_foreground),
    }
}

impl MenuUi<'_> {
    /// Closes the menu after this frame.
    pub fn close(&mut self) {
        self.close = true;
    }

    fn row(&mut self, item: &Item) -> (Rect, Response, bool) {
        let i = self.n;
        self.n += 1;
        let sm = text::SM;
        let galley: Arc<Galley> = self.ui.painter().layout_job(job(&item.label, sm.size, sm.line_height, if item.strong { weight::SEMIBOLD } else { weight::REGULAR }, sm.tracking_em, self.c.popover_foreground));
        let short: Option<Arc<Galley>> = item.shortcut.as_ref().map(|s| self.ui.painter().layout_job(job(s, text::XS.size, text::XS.line_height, weight::REGULAR, 0.1, self.c.muted_foreground)));
        let detail: Option<Arc<Galley>> = item.detail.as_ref().map(|s| self.ui.painter().layout_job(job(s, text::XS.size, text::XS.line_height, weight::REGULAR, text::XS.tracking_em, self.c.muted_foreground)));
        let lead = if item.checked.is_some() || item.inset { 32.0 } else if item.icon.is_some() { 8.0 + 16.0 + 8.0 } else { 8.0 };
        let tail = short.as_ref().map_or(0.0, |g| g.size().x + 8.0) + if item.sub || item.trailing_check { 16.0 + 8.0 } else { 0.0 };
        let want = lead + galley.size().x + detail.as_ref().map_or(0.0, |g| 8.0 + g.size().x) + 8.0 + tail;
        let w = want.max(self.st.width).max(MIN_WIDTH - 2.0 * PAD);
        let sense = if item.disabled { Sense::hover() } else { Sense::click() };
        let (rect, resp) = self.ui.allocate_exact_size(vec2(w, ITEM_H), sense);
        let label = item.label.clone();
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, !item.disabled, &label));
        // the one highlight: a pointer that moves onto a row takes it; keys move it
        if resp.hovered() && !item.disabled && (self.st.pointer_hl != Some(i) || self.st.hl.is_none()) {
            self.st.hl = Some(i);
        }
        if resp.hovered() {
            self.st.pointer_hl = Some(i);
        } else if self.st.pointer_hl == Some(i) {
            self.st.pointer_hl = None;
        }
        let hl = (self.st.hl == Some(i) || item.pin_hl) && !item.disabled;
        let mut painter = self.ui.painter().clone();
        if item.disabled {
            painter.multiply_opacity(0.5);
        }
        let open_sub = item.sub && self.st.sub == Some(i);
        // the highlight comes and goes in 150 ms (COLOR_SECS, ease); a solid destructive item is the destructive fill
        let t = super::motion::tween(self.ui.ctx(), self.ui.id().with(("menu_row_hl", i)), if hl || open_sub { 1.0 } else { 0.0 }, super::motion::COLOR_SECS, super::motion::EASE);
        let (fill, fg, icon_c) = if item.solid && item.destructive && (hl || open_sub) {
            (self.c.destructive, self.c.destructive_foreground, self.c.destructive_foreground)
        } else {
            let (rest, on) = (item_colors(item.destructive, false, self.c, self.dark), item_colors(item.destructive, true, self.c, self.dark));
            (rest.0.lerp_to_gamma(on.0, t), rest.1.lerp_to_gamma(on.1, t), rest.2.lerp_to_gamma(on.2, t))
        };
        painter.rect_filled(rect, self.kind.item_radius(), fill);
        let cy = rect.center().y;
        if let Some(on) = item.checked {
            if on {
                icons::paint(&painter, Rect::from_center_size(pos2(rect.left() + 8.0 + 7.0, cy), Vec2::splat(16.0)), Icon::Check, 16.0, fg);
            }
        } else if let Some(ic) = item.icon {
            icons::paint(&painter, Rect::from_center_size(pos2(rect.left() + 16.0, cy), Vec2::splat(16.0)), ic, 16.0, item.icon_color.unwrap_or(icon_c));
        }
        let label_w = galley.size().x;
        painter.galley_with_override_text_color(text_pos(rect.left() + lead, cy, &galley), galley, fg);
        if let Some(g) = detail {
            let at = text_pos(rect.left() + lead + label_w + 8.0, cy, &g);
            painter.galley(at, g, self.c.muted_foreground);
        }
        let mut right = rect.right() - 8.0;
        if item.sub {
            icons::paint(&painter, Rect::from_center_size(pos2(right - 8.0, cy), Vec2::splat(16.0)), Icon::ChevronRight, 16.0, icon_c);
            right -= 24.0;
        }
        if item.trailing_check {
            icons::paint(&painter, Rect::from_center_size(pos2(right - 8.0, cy), Vec2::splat(16.0)), Icon::Check, 14.0, fg);
            right -= 24.0;
        }
        if let Some(g) = short {
            painter.galley(text_pos(right - g.size().x, cy, &g), g, self.c.muted_foreground);
        }
        let resp = if item.disabled { resp } else { resp.on_hover_cursor(if self.kind == Kind::Context { CursorIcon::Default } else { CursorIcon::PointingHand }) };
        (rect, resp, hl)
    }

    /// A row; its response is `clicked()` when chosen by pointer or keys (the menu then closes).
    pub fn item(&mut self, item: Item) -> Response {
        let (_, mut resp, hl) = self.row(&item);
        if hl && self.choose && !item.disabled {
            resp.flags.insert(egui::response::Flags::FAKE_PRIMARY_CLICKED);
        }
        if resp.hovered() {
            (self.st.sub, self.st.sub_keys) = (None, false);
        }
        if resp.clicked() && !item.keep_open {
            self.close = true;
        }
        resp
    }

    /// `add`'s rows, in a list that scrolls when it has more than `rows` of them (`total`).
    pub fn scroll<R>(&mut self, rows: usize, total: usize, add: impl FnOnce(&mut MenuUi) -> R) -> R {
        if total <= rows {
            return add(self);
        }
        let (id, kind, st, n, close, choose, right, c, dark) = (self.id, self.kind, self.st, self.n, self.close, self.choose, self.right, self.c, self.dark);
        let (inner, st, n, close) = egui::ScrollArea::vertical()
            .id_salt(id.with("ds_menu_scroll"))
            .max_height(rows as f32 * ITEM_H)
            .show(self.ui, |ui| {
                let mut m = MenuUi { ui, id, kind, st, n, close, choose, right, c, dark };
                let r = add(&mut m);
                (r, m.st, m.n, m.close)
            })
            .inner;
        (self.st, self.n, self.close) = (st, n, close);
        inner
    }

    /// `DropdownMenuSeparator`: 1 px `border`, across the padding, 4 above and below.
    pub fn separator(&mut self) {
        let w = self.st.width.max(MIN_WIDTH - 2.0 * PAD);
        let (r, _) = self.ui.allocate_exact_size(vec2(w, 9.0), Sense::hover());
        let line = Rect::from_min_size(pos2(r.left() - PAD, r.top() + 4.0), vec2(w + 2.0 * PAD, 1.0));
        self.ui.painter().rect_filled(line, 0.0, self.c.border);
    }

    /// `DropdownMenuLabel`: a group's title, `px-2 py-1.5` at 500.
    pub fn label(&mut self, text: &str) {
        let sm = super::text::SM;
        let g = self.ui.painter().layout_job(job(text, sm.size, sm.line_height, weight::MEDIUM, sm.tracking_em, self.c.popover_foreground));
        let w = (g.size().x + 16.0).max(self.st.width).max(MIN_WIDTH - 2.0 * PAD);
        let (r, _) = self.ui.allocate_exact_size(vec2(w, ITEM_H), Sense::hover());
        self.ui.painter().galley(text_pos(r.left() + 8.0, r.center().y, &g), g, self.c.popover_foreground);
    }

    /// `DropdownMenuLabel class="text-xs text-muted-foreground"`: a quieter heading (the thread status menu's "Status").
    pub fn label_muted(&mut self, text: &str) {
        let xs = super::text::XS;
        let g = self.ui.painter().layout_job(job(text, xs.size, xs.line_height, weight::MEDIUM, xs.tracking_em, self.c.muted_foreground));
        let w = (g.size().x + 16.0).max(self.st.width).max(MIN_WIDTH - 2.0 * PAD);
        let (r, _) = self.ui.allocate_exact_size(vec2(w, ITEM_H), Sense::hover());
        self.ui.painter().galley(text_pos(r.left() + 8.0, r.center().y, &g), g, self.c.muted_foreground);
    }

    /// `DropdownMenuSub`: a row with › that opens `add` beside it (hover, →, Enter). Returns what `add` returned
    /// while open.
    /// Opens the next submenu as if hovered (DECO_NAV holds one open for a screenshot).
    pub fn open_submenu(&mut self) {
        self.st.sub = Some(self.n);
    }

    pub fn submenu<R>(&mut self, item: Item, add: impl FnOnce(&mut MenuUi) -> R) -> Option<R> {
        let i = self.n;
        let item = Item { sub: true, ..item };
        let (rect, resp, hl) = self.row(&item);
        if !item.disabled && hl && (self.right || self.choose) {
            (self.st.sub, self.st.sub_keys) = (Some(i), true);
        } else if !item.disabled && (resp.hovered() && hl || resp.clicked()) && self.st.sub != Some(i) {
            (self.st.sub, self.st.sub_keys) = (Some(i), false);
        }
        if self.st.sub != Some(i) {
            return None;
        }
        let ctx = self.ui.ctx().clone();
        let sub_id = self.id.with(("sub", i));
        let anchor = Anchor { rect: rect.expand2(vec2(PAD, 0.0)), side: Side::Right, align: Align::Start, offset: 0.0 };
        drawn(&ctx, sub_id);
        let shown = float::show(&ctx, sub_id, Anchor { rect: anchor.rect.translate(vec2(0.0, -PAD - 1.0)), ..anchor }, &surface(Kind::Sub, self.c), |ui| {
            run(ui, sub_id, Kind::Sub, add)
        });
        let Ran { inner, close, back } = shown.inner;
        if close {
            // an item chosen in the submenu closes the whole menu
            self.close = true;
        } else if back || shown.dismissed {
            // ← or Esc in the submenu (or a press outside it) closes only the submenu; the parent keeps the keys
            (self.st.sub, self.st.sub_keys) = (None, false);
        }
        Some(inner)
    }
}

/// What a menu's frame gave back.
struct Ran<R> {
    inner: R,
    /// An item was chosen (or `MenuUi::close`): the whole menu closes.
    close: bool,
    /// ← in a submenu: only that submenu closes.
    back: bool,
}

/// Whether this menu handles the keys this frame. Never while a text field has focus (Space and Enter are typing
/// there), never for a menu without item rows (a picker of its own widgets), and not while a submenu opened from the
/// keys holds them. Otherwise an open menu takes ↑/↓/Home/End/Enter/Space as the web's focus-trapping menus do.
fn takes_keys(text_focused: bool, rows: usize, sub_has_keys: bool) -> bool {
    !text_focused && rows > 0 && !sub_has_keys
}

/// Draws a menu's items with its state and keys.
fn run<R>(ui: &mut Ui, id: Id, kind: Kind, add: impl FnOnce(&mut MenuUi) -> R) -> Ran<R> {
    let ctx = ui.ctx().clone();
    let sid = id.with("ds_menu");
    let mut st = ctx.data(|d| d.get_temp::<State>(sid)).unwrap_or_default();
    let keys = takes_keys(ctx.text_edit_focused(), st.count, st.sub.is_some() && st.sub_keys);
    let (down, up, home, end, choose, right, left) = if keys {
        ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, Key::Home),
                i.consume_key(egui::Modifiers::NONE, Key::End),
                i.consume_key(egui::Modifiers::NONE, Key::Enter) || i.consume_key(egui::Modifiers::NONE, Key::Space),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowRight),
                kind == Kind::Sub && i.consume_key(egui::Modifiers::NONE, Key::ArrowLeft),
            )
        })
    } else {
        (false, false, false, false, false, false, false)
    };
    let n = st.count.max(1);
    if down {
        st.hl = Some(st.hl.map_or(0, |h| (h + 1) % n));
    }
    if up {
        st.hl = Some(st.hl.map_or(n - 1, |h| (h + n - 1) % n));
    }
    if home {
        st.hl = Some(0);
    }
    if end {
        st.hl = Some(n - 1);
    }
    if down || up || home || end {
        // moving off a hover-opened submenu's row closes it (it never had the keys)
        (st.sub, st.sub_keys) = (None, false);
    }
    let mut m = MenuUi { ui, id, kind, st, n: 0, close: false, choose, right, c: colors(&ctx), dark: is_dark(&ctx) };
    let inner = add(&mut m);
    let mut st = m.st;
    st.count = m.n;
    st.width = (m.ui.min_rect().width()).max(MIN_WIDTH - 2.0 * PAD);
    let close = m.close;
    ctx.data_mut(|d| d.insert_temp(sid, st));
    Ran { inner, close, back: left }
}

/// What an open menu gave back this frame.
pub struct Shown<R> {
    pub inner: R,
    /// An item was chosen, Esc, or a press outside: the caller closes it.
    pub close: bool,
    pub rect: Rect,
}

/// A menu whose open state the caller holds.
#[must_use]
pub struct Menu {
    id: Id,
    anchor: Anchor,
    kind: Kind,
    min_width: f32,
    width: Option<f32>,
}

impl Menu {
    /// Under `anchor`, aligned to its start, 4 below (DropdownMenuContent's defaults).
    pub fn new(id: Id, anchor: Rect) -> Self {
        Menu { id, anchor: Anchor { rect: anchor, side: Side::Bottom, align: Align::Start, offset: OFFSET }, kind: Kind::Dropdown, min_width: MIN_WIDTH, width: None }
    }

    pub fn kind(mut self, k: Kind) -> Self {
        self.kind = k;
        self
    }

    pub fn side(mut self, side: Side, offset: f32) -> Self {
        self.anchor.side = side;
        self.anchor.offset = offset;
        self
    }

    pub fn align(mut self, a: Align) -> Self {
        self.anchor.align = a;
        self
    }

    /// `min-w-*` (outer).
    pub fn min_width(mut self, w: f32) -> Self {
        self.min_width = w;
        self
    }

    /// `w-*` (outer).
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    pub fn show<R>(self, ctx: &Context, add: impl FnOnce(&mut MenuUi) -> R) -> Shown<R> {
        let mut s = surface(self.kind, colors(ctx));
        s.min_width = self.min_width;
        s.width = self.width;
        let kind = self.kind;
        let id = self.id;
        drawn(ctx, id);
        let shown = float::show(ctx, id, self.anchor, &s, |ui| run(ui, id, kind, add));
        let Ran { inner, close, .. } = shown.inner;
        if close || shown.dismissed {
            ctx.data_mut(|d| d.remove::<State>(id.with("ds_menu")));
        }
        Shown { inner, close: close || shown.dismissed, rect: shown.rect }
    }
}

fn open_id(trigger: Id) -> Id {
    trigger.with("ds_menu_open")
}

/// The menus and submenus drawn in a pass, by their layer's id.
#[derive(Clone, Default)]
struct Drawn {
    pass: u64,
    ids: Vec<Id>,
}

fn drawn(ctx: &Context, id: Id) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let m = d.get_temp_mut_or_default::<Drawn>(Id::new("ds_menus_drawn"));
        if m.pass != pass {
            *m = Drawn { pass, ids: vec![] };
        }
        m.ids.push(id);
    });
}

/// Whether a menu is open over what `layer` holds (drawn in this pass or the one before): the web's menus are modal,
/// nothing under them answers the pointer, so nothing there shows a tooltip either. A menu's own items do.
pub fn covers(ctx: &Context, layer: egui::LayerId) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<Drawn>(Id::new("ds_menus_drawn"))).is_some_and(|m| m.pass + 1 >= pass && !m.ids.is_empty() && !m.ids.contains(&layer.id))
}

/// Whether the menu of `trigger` is open (a trigger paints its `data-state=open` look from it).
pub fn is_open(ctx: &Context, trigger: Id) -> bool {
    ctx.data(|d| d.get_temp::<bool>(open_id(trigger))).unwrap_or(false)
}

/// The dropdown of a trigger: its click opens and closes it.
#[must_use]
pub struct Dropdown {
    trigger: Response,
    menu: Menu,
    force: bool,
}

impl Dropdown {
    pub fn new(trigger: &Response) -> Self {
        Dropdown { trigger: trigger.clone(), menu: Menu::new(trigger.id.with("ds_dropdown"), trigger.rect), force: false }
    }

    pub fn align(mut self, a: Align) -> Self {
        self.menu = self.menu.align(a);
        self
    }

    pub fn side(mut self, side: Side, offset: f32) -> Self {
        self.menu = self.menu.side(side, offset);
        self
    }

    pub fn width(mut self, w: f32) -> Self {
        self.menu = self.menu.width(w);
        self
    }

    pub fn min_width(mut self, w: f32) -> Self {
        self.menu = self.menu.min_width(w);
        self
    }

    /// Held open (screenshots).
    pub fn open(mut self, on: bool) -> Self {
        self.force = on;
        self
    }

    pub fn show<R>(self, add: impl FnOnce(&mut MenuUi) -> R) -> Option<R> {
        let ctx = self.trigger.ctx.clone();
        let key = open_id(self.trigger.id);
        let mut open = is_open(&ctx, self.trigger.id);
        if self.trigger.clicked() {
            open = !open;
        }
        let open_now = open || self.force;
        if !open_now {
            ctx.data_mut(|d| d.insert_temp(key, false));
            return None;
        }
        let shown = self.menu.show(&ctx, add);
        ctx.data_mut(|d| d.insert_temp(key, open && !shown.close));
        Some(shown.inner)
    }
}

/// The context menu of an area: a right click opens it at the pointer.
#[must_use]
pub struct ContextMenu {
    target: Response,
    kind: Kind,
    width: Option<f32>,
    held: Option<egui::Pos2>,
}

impl ContextMenu {
    pub fn new(target: &Response) -> Self {
        ContextMenu { target: target.clone(), kind: Kind::Context, width: None, held: None }
    }

    /// `w-*` (outer).
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    /// Held open at `at` (screenshots).
    pub fn held(mut self, at: Option<egui::Pos2>) -> Self {
        self.held = at;
        self
    }

    /// A DropdownMenu's look opened at the pointer (the rail's room and folder menus: roomMenuTrigger.ts).
    pub fn kind(mut self, k: Kind) -> Self {
        self.kind = k;
        self
    }

    pub fn show<R>(self, add: impl FnOnce(&mut MenuUi) -> R) -> Option<R> {
        let ctx = self.target.ctx.clone();
        let key = self.target.id.with("ds_context_at");
        let mut at = ctx.data(|d| d.get_temp::<Option<egui::Pos2>>(key)).flatten();
        if self.target.secondary_clicked() {
            at = ctx.input(|i| i.pointer.interact_pos());
            ctx.data_mut(|d| d.remove::<State>(self.target.id.with("ds_context").with("ds_menu")));
        }
        let pos = at.or(self.held)?;
        let mut menu = Menu::new(self.target.id.with("ds_context"), Rect::from_min_size(pos, Vec2::ZERO)).kind(self.kind).side(Side::Bottom, 2.0);
        if let Some(w) = self.width {
            menu = menu.width(w);
        }
        let shown = menu.show(&ctx, add);
        let still = !shown.close || self.target.secondary_clicked();
        ctx.data_mut(|d| d.insert_temp(key, still.then_some(pos)));
        Some(shown.inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ds::tokens::{DARK, LIGHT};
    use egui::Pos2;

    #[test]
    fn surface_and_items_are_the_webs() {
        let s = surface(Kind::Dropdown, &LIGHT);
        assert_eq!((s.fill, s.border, s.radius, s.pad, s.min_width), (LIGHT.popover, Some(LIGHT.border), 10.0, Vec2::splat(4.0), 128.0));
        assert_eq!(s.shadows, SHADOW_MD.to_vec());
        assert_eq!((Kind::Context.radius(), Kind::Context.item_radius()), (8.0, 6.0));
        assert_eq!(surface(Kind::Sub, &DARK).shadows, SHADOW_LG.to_vec());
        assert_eq!(ITEM_H, text::SM.line_height + 12.0);
    }

    #[test]
    fn item_states() {
        assert_eq!(item_colors(false, false, &LIGHT, false), (egui::Color32::TRANSPARENT, LIGHT.popover_foreground, LIGHT.muted_foreground));
        assert_eq!(item_colors(false, true, &DARK, true).0, DARK.accent);
        assert_eq!(item_colors(true, true, &LIGHT, false).0, LIGHT.destructive.gamma_multiply(0.1));
        assert_eq!(item_colors(true, true, &DARK, true).0, DARK.destructive.gamma_multiply(0.2));
        assert_eq!(item_colors(true, false, &DARK, true).1, DARK.destructive);
    }
    #[test]
    fn keys_wait_for_text_fields_and_rows() {
        assert!(takes_keys(false, 3, false));
        assert!(!takes_keys(true, 3, false), "Space/Enter belong to a focused text field");
        assert!(!takes_keys(false, 0, false), "a menu without rows doesn't swallow keys");
        assert!(!takes_keys(false, 3, true), "a submenu opened from the keys holds them");
    }

    fn key(k: Key) -> egui::Event {
        egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    /// One frame of a menu whose first row opens a submenu; returns (the menu's close, its open submenu).
    fn frame(ctx: &Context, events: Vec<egui::Event>) -> (bool, Option<usize>) {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))), events, ..Default::default() };
        let mut close = false;
        let mut out = ctx.run_ui(input, |ui| {
            let shown = Menu::new(Id::new("m"), Rect::from_min_size(pos2(100.0, 100.0), vec2(40.0, 32.0))).show(ui.ctx(), |m| {
                m.submenu(Item::new("Mover"), |s| {
                    s.item(Item::new("A"));
                    s.item(Item::new("B"));
                });
                m.item(Item::new("Apagar"));
            });
            close = shown.close;
        });
        out.textures_delta.clear();
        let st = ctx.data(|d| d.get_temp::<State>(Id::new("m").with("ds_menu"))).unwrap_or_default();
        (close, st.sub)
    }

    #[test]
    fn left_and_esc_close_only_the_submenu() {
        let ctx = Context::default();
        crate::install_fonts(&ctx);
        frame(&ctx, vec![]);
        frame(&ctx, vec![key(Key::ArrowDown)]);
        assert_eq!(frame(&ctx, vec![key(Key::ArrowRight)]), (false, Some(0)), "→ opens the submenu");
        frame(&ctx, vec![]);
        assert_eq!(frame(&ctx, vec![key(Key::ArrowLeft)]), (false, None), "← closes the submenu, not the menu");
        assert_eq!(frame(&ctx, vec![key(Key::ArrowRight)]), (false, Some(0)));
        frame(&ctx, vec![]);
        assert_eq!(frame(&ctx, vec![key(Key::Escape)]), (false, None), "Esc closes the submenu first");
        assert_eq!(frame(&ctx, vec![key(Key::Escape)]).0, true, "then the menu");
    }

    /// A tile with a tooltip and a context menu, as the rail's rooms: whether each shows after this frame.
    fn tile(ctx: &Context, time: f64, events: Vec<egui::Event>) -> (bool, bool) {
        use crate::ds::tooltip::{self, DsTooltip};
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))), time: Some(time), events, ..Default::default() };
        let (mut tip, mut open) = (false, false);
        let mut out = ctx.run_ui(input, |ui| {
            let before = tooltip::shown(ui.ctx()).map(|s| s.pass());
            let resp = ui.interact(Rect::from_min_size(pos2(100.0, 100.0), vec2(36.0, 36.0)), Id::new("tile"), egui::Sense::click());
            let resp = resp.ds_tooltip_side("Sala", Side::Right, 8.0);
            tip = tooltip::shown(ui.ctx()).is_some_and(|s| Some(s.pass()) != before);
            open = ContextMenu::new(&resp).show(|m| m.item(Item::new("Marcar como lido"))).is_some();
        });
        out.textures_delta.clear();
        (tip, open)
    }

    #[test]
    fn a_tooltip_never_shows_over_an_open_menu() {
        let ctx = Context::default();
        crate::install_fonts(&ctx);
        let at = |x: f32, y: f32| egui::Event::PointerMoved(pos2(x, y));
        let right = |pressed: bool| egui::Event::PointerButton { pos: pos2(118.0, 118.0), button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE };
        tile(&ctx, 0.0, vec![at(118.0, 118.0)]);
        assert_eq!(tile(&ctx, 0.1, vec![]), (true, false), "hover: the tooltip");
        tile(&ctx, 0.2, vec![right(true)]);
        assert_eq!(tile(&ctx, 0.3, vec![right(false)]), (false, true), "a right click: the menu, and the tooltip goes in the same frame");
        assert_eq!(tile(&ctx, 0.4, vec![]), (false, true));
        // off the tile and back over it with the menu still open
        tile(&ctx, 0.5, vec![at(400.0, 400.0)]);
        tile(&ctx, 0.6, vec![at(105.0, 105.0)]);
        assert_eq!(tile(&ctx, 0.7, vec![]), (false, true), "back over the tile: still only the menu");
        // closed: the tooltip is back on a new hover
        tile(&ctx, 0.8, vec![key(Key::Escape)]);
        tile(&ctx, 0.9, vec![at(400.0, 400.0)]);
        tile(&ctx, 1.0, vec![at(118.0, 118.0)]);
        tile(&ctx, 1.1, vec![]);
        assert_eq!(tile(&ctx, 1.2, vec![]), (true, false), "the menu gone: the tooltip again");
    }

    #[test]
    fn a_hovered_submenu_leaves_the_keys_to_its_parent() {
        let ctx = Context::default();
        crate::install_fonts(&ctx);
        frame(&ctx, vec![]);
        // the pointer over the first row (the menu sits 4 under the trigger, rows start 4 in)
        let over = egui::Event::PointerMoved(pos2(130.0, 136.0 + 4.0 + 16.0));
        frame(&ctx, vec![over.clone()]);
        assert_eq!(frame(&ctx, vec![]).1, Some(0), "hover opens it");
        // ↓ moves the parent's highlight off the row and closes the hover-opened submenu
        assert_eq!(frame(&ctx, vec![key(Key::ArrowDown)]), (false, None));
    }
}
