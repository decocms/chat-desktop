//! The web's Dialog and AlertDialog (decocms/chat web/lib/studio/DialogContent.svelte, DialogOverlay.svelte,
//! DialogTitle/Description/Header/Footer, AlertDialog*; spec: chat-ux areas/ds/dialog.md).
//!
//! Overlay: `scrim` over the whole window (light #0000002e, dark #00000066), fading in and out in 150 ms `ease`.
//! Content: centered, width 512 (`md:max-w-lg`; window − 32 when narrower), padding 24, radius 18 (`rounded-2xl`),
//! 20 between its parts; `glass` fill over a 32 px backdrop blur (src/blur.rs; opaque when the blur can't run), the
//! `glass-rim` inset ring and `glass-shadow`. Enters and leaves in 300 ms `cubic-bezier(.22, 1, .36, 1)`: opacity
//! 0 → 1, scale .96 → 1 from the center; reduced motion: neither. Title 22 / 27.5 at 500, tracking −.02em; description
//! 14/20 `muted-foreground` (the app's body size; the web's is 12/16), 4 under the title. ✕ (Dialog only): a 28 px round ghost button 20 from the top and right,
//! icon 16 `muted-foreground` → `foreground`, hover `accent`. Footer: a row at the right, 8 apart, the main action
//! last (a ConfirmDialog, an AlertDialog: `confirm_footer`, where Cancelar has the focus and Enter cancels); the simple
//! dialogs' `actions` start at the left, Cancelar first. Esc, ✕ and a click on the overlay close a Dialog; an
//! AlertDialog closes only by its buttons and Esc (not while busy). Focus stays inside (the layers under the overlay take no input).
//!
//! Use: `let d = Dialog::new("id").title(..).description(..).show(ctx, |ui| { …; dialog::footer(ui, |ui| { … }) });`
//! then close it on `d.close`.

use super::button::{Button, Size as BtnSize, Variant};
use super::elevation;
use super::motion::{self, DIALOG_SECS, EASE, EASE_DIALOG, FLOAT_SECS, Leave, reduce_motion};
use super::{body, colors, font, half_leading, is_dark, text, weight};
use crate::icons::Icon;
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Align2, Area, Context, Event, Id, Key, Layout, LayerId, Order, Rect, Sense, Shape, Ui, Vec2, pos2, vec2};

/// `md:max-w-lg`.
pub const WIDTH: f32 = 512.0;
/// `p-6`.
pub const PAD: f32 = 24.0;
/// `rounded-2xl` (the chat's scale: 1.125rem).
pub const RADIUS: f32 = 18.0;
/// `gap-5`.
pub const GAP: f32 = 20.0;
/// The ✕: `size-7`, `top-5 right-5`.
pub const CLOSE: f32 = 28.0;
pub const CLOSE_INSET: f32 = 20.0;
/// `text-[1.375rem] leading-tight tracking-[-0.02em]`.
pub const TITLE_SIZE: f32 = 22.0;
pub const TITLE_LINE: f32 = 27.5;
pub const ENTER_SCALE: f32 = 0.96;

/// The card's width in a window of `screen_w` (`w-full max-w-[calc(100%-2rem)] md:max-w-lg`).
pub fn width(screen_w: f32, max: f32) -> f32 {
    max.min(screen_w - 32.0).max(0.0)
}

#[must_use]
pub struct Dialog {
    id: Id,
    title: Option<String>,
    description: Option<String>,
    alert: bool,
    busy: bool,
    width: f32,
    close_label: String,
    preview: Option<egui::Pos2>,
    /// `inset-2`-style: the card takes the window but this much on each side (the file viewer's large dialog).
    fill: Option<f32>,
    /// The padding in place of `p-6` (a call site's `p-2`).
    pad: f32,
    /// `closeButtonClassName="hidden"`: no ✕ (Esc and the overlay still close it).
    no_close: bool,
}

pub struct Shown<R> {
    pub inner: R,
    /// Esc, ✕ or the overlay: the caller closes it.
    pub close: bool,
    /// The card (at rest).
    pub rect: Rect,
}

#[derive(Clone, Copy, Default)]
struct State {
    since: f64,
    pass: u64,
}

impl Dialog {
    pub fn new(id: impl std::hash::Hash + std::fmt::Debug) -> Self {
        Dialog { id: Id::new(id), title: None, description: None, alert: false, busy: false, width: WIDTH, close_label: crate::i18n::tr("Fechar").to_string(), preview: None, fill: None, pad: PAD, no_close: false }
    }

    pub fn title(mut self, t: impl Into<String>) -> Self {
        self.title = Some(t.into());
        self
    }

    pub fn description(mut self, d: impl Into<String>) -> Self {
        let d = d.into();
        self.description = (!d.is_empty()).then_some(d);
        self
    }

    /// An AlertDialog: no ✕, the overlay doesn't close it.
    pub fn alert(mut self) -> Self {
        self.alert = true;
        self
    }

    /// `ConfirmDialog busy`: Esc doesn't close it either.
    pub fn busy(mut self, on: bool) -> Self {
        self.busy = on;
        self
    }

    /// `max-w-*` (a call site's `sm:max-w-md`…).
    pub fn width(mut self, w: f32) -> Self {
        self.width = w;
        self
    }

    /// The window less `inset` on each side, whatever its content (web FileViewer: `inset-2 … max-w-none`).
    pub fn fill(mut self, inset: f32) -> Self {
        self.fill = Some(inset);
        self
    }

    /// The ✕'s label (`closeLabel`).
    pub fn close_label(mut self, l: impl Into<String>) -> Self {
        self.close_label = l.into();
        self
    }

    /// The padding in place of `p-6` (web NewThreadLauncher: `p-2`).
    pub fn pad(mut self, pad: f32) -> Self {
        self.pad = pad;
        self
    }

    /// No ✕ (web `closeButtonClassName="hidden"`): Esc and the overlay close it.
    pub fn no_close(mut self) -> Self {
        self.no_close = true;
        self
    }

    /// Drawn at `center` with no overlay and no modal (the gallery paints its own scrim).
    pub fn preview(mut self, center: egui::Pos2) -> Self {
        self.preview = Some(center);
        self
    }

    pub fn show<R>(self, ctx: &Context, add: impl FnOnce(&mut Ui) -> R) -> Shown<R> {
        let (c, dark) = (colors(ctx), is_dark(ctx));
        let (now, pass) = (ctx.input(|i| i.time), ctx.cumulative_pass_nr());
        let sid = self.id.with("ds_dialog");
        let mut st = ctx.data(|d| d.get_temp::<State>(sid)).unwrap_or_default();
        if st.pass + 1 < pass || st.pass == 0 {
            st.since = now;
            motion::forget(ctx, self.id);
            motion::forget(ctx, self.id.with("scrim"));
        }
        st.pass = pass;
        ctx.data_mut(|d| d.insert_temp(sid, st));
        let elapsed = now - st.since;
        let animate = !reduce_motion();
        let veil = motion::enter(elapsed, FLOAT_SECS, EASE, 1.0, Vec2::ZERO, animate);
        let f = motion::enter(elapsed, DIALOG_SECS, EASE_DIALOG, ENTER_SCALE, Vec2::ZERO, animate);
        if animate && elapsed < DIALOG_SECS {
            ctx.request_repaint();
        }
        let screen = ctx.content_rect();
        let w = match self.fill {
            Some(inset) => screen.width() - 2.0 * inset,
            None => width(screen.width(), self.width),
        };
        let fill_h = self.fill.map(|inset| screen.height() - 2.0 * inset - 2.0 * self.pad);
        let center = self.preview.unwrap_or(screen.center());
        let card_layer = LayerId::new(Order::Foreground, self.id);
        let scrim_id = self.id.with("scrim");
        let scrim_layer = LayerId::new(Order::Foreground, scrim_id);
        // the card's rect last frame (its height is known after a first, invisible pass)
        let last = ctx.memory(|m| m.area_rect(self.id)).unwrap_or(Rect::from_center_size(center, vec2(w, 200.0)));
        let shown_card = f.transform(center) * last;

        // overlay: scrim + the backdrop blur under the card
        // (it and the card take clicks, not the focus: Tab goes from button to button)
        let preview = self.preview.is_some();
        let scrim = Area::new(scrim_id).order(Order::Foreground).fixed_pos(screen.min).constrain(false).interactable(true).sense(Sense::CLICK).show(ctx, |ui| {
            if preview {
                ui.set_min_size(Vec2::ZERO);
            } else {
                ui.set_min_size(screen.size());
                ui.painter().rect_filled(screen, 0.0, c.scrim.gamma_multiply(veil.opacity));
            }
            if crate::blur::works() && !std::env::var_os("DECO_NO_BLUR").is_some_and(|v| v == "1") {
                ui.painter().add(crate::blur::callback(shown_card, last, RADIUS, 0.0, f.opacity));
            }
        });
        if !preview {
            ctx.memory_mut(|m| m.set_modal_layer(scrim_layer));
        }
        ctx.set_sublayer(scrim_layer, card_layer);
        let glass = if crate::blur::works() { elevation::glass(dark) } else { elevation::over(elevation::glass(dark), c.popover) };
        let mut close_clicked = false;
        let r = Area::new(self.id)
            .order(Order::Foreground)
            .pivot(Align2::CENTER_CENTER)
            .fixed_pos(center)
            .constrain(false)
            .interactable(true)
            .sense(Sense::CLICK)
            .show(ctx, |ui| {
                ui.multiply_opacity(f.opacity);
                let bg = ui.painter().add(Shape::Noop);
                let content = egui::Frame::NONE.inner_margin(self.pad).show(ui, |ui| {
                    ui.set_width(w - 2.0 * self.pad);
                    if let Some(h) = fill_h {
                        ui.set_height(h);
                    }
                    ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                    let has_header = self.title.is_some() || self.description.is_some();
                    if let Some(t) = &self.title {
                        let mut job = LayoutJob::single_section(
                            t.clone(),
                            TextFormat { font_id: font(TITLE_SIZE, weight::MEDIUM), color: c.foreground, line_height: Some(TITLE_LINE), extra_letter_spacing: -0.02 * TITLE_SIZE, ..Default::default() },
                        );
                        job.wrap.max_width = w - 2.0 * self.pad - if self.alert || self.no_close { 0.0 } else { CLOSE + 4.0 };
                        let g = ui.painter().layout_job(job);
                        let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                        ui.painter().galley(r.min + vec2(0.0, half_leading(&g)), g, c.foreground);
                    }
                    if let Some(d) = &self.description {
                        if self.title.is_some() {
                            ui.add_space(4.0);
                        }
                        // body text (AGENTS.md "Type size"): 14/20, where the web's is 12/16
                        let sm = text::SM;
                        let mut job = LayoutJob::single_section(
                            d.clone(),
                            TextFormat { font_id: body(weight::REGULAR), color: c.muted_foreground, line_height: Some(sm.line_height), extra_letter_spacing: sm.tracking_em * sm.size, ..Default::default() },
                        );
                        job.wrap.max_width = w - 2.0 * self.pad;
                        let g = ui.painter().layout_job(job);
                        let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                        ui.painter().galley(r.min + vec2(0.0, half_leading(&g)), g, c.muted_foreground);
                    }
                    if has_header {
                        ui.add_space(GAP);
                    }
                    // a footer right under the header takes no second gap (the web's grid has one gap between them)
                    let body_top = ui.cursor().top();
                    ui.ctx().data_mut(|d| d.insert_temp(Id::new("ds_dialog_body_top"), (ui.id(), body_top)));
                    add(ui)
                });
                let rect = content.response.rect;
                ui.painter().set(bg, Shape::Vec(elevation::surface(rect, RADIUS, glass, None, &elevation::glass_panel(dark))));
                if !self.alert && !self.no_close {
                    let x = Rect::from_min_size(pos2(rect.right() - CLOSE_INSET - CLOSE, rect.top() + CLOSE_INSET), Vec2::splat(CLOSE));
                    let b = Button::icon(Icon::X, self.close_label.clone()).size(BtnSize::IconSm).color(c.muted_foreground).hover(c.accent, c.foreground);
                    close_clicked = ui.put(x, b).clicked();
                }
                content.inner
            });
        let rect = r.response.rect;
        ctx.set_transform_layer(card_layer, f.transform(rect.center()));
        let esc = !self.busy && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        let outside = !self.alert && !preview && scrim.response.clicked() && !ctx.input(|i| i.pointer.interact_pos().is_some_and(|p| rect.contains(p)));
        motion::record(ctx, scrim_id, scrim_layer, Leave { secs: FLOAT_SECS, curve: EASE, scale: 1.0, origin: screen.center() });
        motion::record(ctx, self.id, card_layer, Leave { secs: DIALOG_SECS, curve: EASE_DIALOG, scale: ENTER_SCALE, origin: rect.center() });
        Shown { inner: r.inner, close: esc || outside || close_clicked, rect }
    }
}

/// `DialogFooter`: a row at the right, 8 apart, 20 under what is above. Add the main action first (it lands rightmost).
pub fn footer<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let top = ui.ctx().data(|d| d.get_temp::<(Id, f32)>(Id::new("ds_dialog_body_top")));
    if top != Some((ui.id(), ui.cursor().top())) && ui.cursor().top() > ui.min_rect().top() {
        ui.add_space(GAP);
    }
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        add(ui)
    })
    .inner
}

/// What was clicked under a question, and where its action is.
#[derive(Clone, Copy)]
pub struct Answer {
    pub yes: bool,
    pub no: bool,
    pub action: Rect,
}

/// A question's footer (web ConfirmDialog.svelte): the action and Cancelar, which takes the focus when the question
/// opens, so Enter cancels; Tab reaches the action, and Enter or Space answer the focused one (egui's own rule for
/// what senses clicks). Nothing here listens to Enter by itself: it would do the action from any focus.
pub fn confirm_footer(ui: &mut Ui, action: &str, variant: Variant, busy: bool) -> Answer {
    let (id, pass) = (ui.id().with("ds_confirm"), ui.ctx().cumulative_pass_nr());
    let last = ui.data_mut(|d| std::mem::replace(d.get_temp_mut_or(id, 0u64), pass));
    let opening = last == 0 || last + 1 < pass;
    // a key still held since before the question opened answers nothing (egui counts its repeats as presses)
    ui.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Key { key: Key::Enter | Key::Space, pressed: true, repeat: true, .. })));
    footer(ui, |ui| {
        // ids of their own: an error shown above must not move the focus
        let ok = ui.add(Button::new(action).variant(variant).enabled(!busy).id(id.with("action")));
        let cancel = ui.add(Button::new(crate::i18n::tr("Cancelar")).variant(Variant::Outline).enabled(!busy).id(id.with("cancel")));
        if opening {
            cancel.request_focus(); // once drawn: the Enter that opened the question is still in this frame
        }
        Answer { yes: ok.clicked(), no: cancel.clicked(), action: ok.rect }
    })
}

/// Whether a field on `layer` may take the files dropped on the window or pasted: no dialog is over it. A drop has no
/// place of its own (the window gets it), so without this it went to the room's composer behind any dialog. It is the
/// modal layer's rule, so it holds for every dialog, the palette and the file viewer, and a field inside the top dialog
/// still takes them.
pub fn takes_files(ctx: &Context, layer: LayerId) -> bool {
    ctx.memory(|m| m.is_above_modal_layer(layer))
}

/// The files dropped on the window this frame, for a field on `layer`.
pub fn dropped(ctx: &Context, layer: LayerId) -> Vec<std::path::PathBuf> {
    if !takes_files(ctx, layer) {
        return Vec::new();
    }
    ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect())
}

/// The frame's end: a ⌘V no field of the open dialog took is over, so the composer behind it doesn't take it when the
/// dialog closes.
pub fn drop_unused_paste(ctx: &Context) {
    if ctx.memory(|m| m.top_modal_layer()).is_some() {
        #[cfg(any(target_os = "macos", windows))]
        let _ = crate::os::take_paste();
    }
}

/// The buttons of the web's simple dialogs (Nova sala: `flex flex-wrap gap-2` in a `space-y-3`
/// form): a row from the left, 8 apart, 12 under the fields. Cancelar first, then the action.
pub fn actions<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(12.0);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        add(ui)
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// What the room's composer and a field inside the dialog get of a dropped file, in the frame after both are drawn.
    fn drop_over(ctx: &Context, dialog: bool) -> (usize, usize) {
        let mut got = (0, 0);
        for _ in 0..3 {
            let raw = egui::RawInput { dropped_files: vec![Arc::new(crate::probe::PathDrop("/tmp/print.png".into()))], ..Default::default() };
            let mut full = ctx.run_ui(raw, |ui| {
                got = (dropped(ui.ctx(), ui.layer_id()).len(), 0);
                if dialog {
                    let _ = Dialog::new("over_the_room").show(ui.ctx(), |ui| got.1 = dropped(ui.ctx(), ui.layer_id()).len());
                }
            });
            full.textures_delta.clear();
        }
        got
    }

    #[test]
    fn a_drop_stays_in_the_dialog_over_the_room() {
        let ctx = Context::default();
        crate::install_fonts(&ctx);
        assert_eq!(drop_over(&ctx, false), (1, 0), "no dialog: the composer takes it");
        assert_eq!(drop_over(&ctx, true), (0, 1), "a dialog that takes files (Nova thread) gets it; the composer behind gets none");
        assert_eq!(drop_over(&ctx, false), (1, 0), "closed: the composer takes files again");
    }

    /// The same for a dialog with no field for files (Nova sala), and for one that is not ours (the palette's egui::Modal).
    #[test]
    fn a_dialog_that_takes_no_files_keeps_them_from_the_room() {
        for ours in [true, false] {
            let ctx = Context::default();
            crate::install_fonts(&ctx);
            let mut behind = usize::MAX;
            for _ in 0..3 {
                let raw = egui::RawInput { dropped_files: vec![Arc::new(crate::probe::PathDrop("/tmp/print.png".into()))], ..Default::default() };
                let mut full = ctx.run_ui(raw, |ui| {
                    behind = dropped(ui.ctx(), ui.layer_id()).len();
                    assert_eq!(takes_files(ui.ctx(), ui.layer_id()), behind > 0);
                    if ours {
                        let _ = Dialog::new("nova_sala").show(ui.ctx(), |_| ());
                    } else {
                        egui::Modal::new(Id::new("palette")).show(ui.ctx(), |ui| ui.allocate_space(vec2(10.0, 10.0)));
                    }
                });
                full.textures_delta.clear();
            }
            assert_eq!(behind, 0, "ours: {ours}");
        }
    }
}
