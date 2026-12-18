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
        Dialog { id: Id::new(id), title: None, description: None, alert: false, busy: false, width: WIDTH, close_label: crate::i18n::tr("Fechar").to_string(), preview: None, fill: None }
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
        let fill_h = self.fill.map(|inset| screen.height() - 2.0 * inset - 2.0 * PAD);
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
                let content = egui::Frame::NONE.inner_margin(PAD).show(ui, |ui| {
                    ui.set_width(w - 2.0 * PAD);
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
                        job.wrap.max_width = w - 2.0 * PAD - if self.alert { 0.0 } else { CLOSE + 4.0 };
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
                        job.wrap.max_width = w - 2.0 * PAD;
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
                if !self.alert {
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

/// The buttons of the web's simple dialogs (Nova sala, Configurações da pasta: `flex flex-wrap gap-2` in a `space-y-3`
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

    fn press(key: Key) -> Vec<Event> {
        [true, false].map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() }).to_vec()
    }

    /// One frame of a question: what it answered (the action, Cancelar or Esc).
    fn ask(ctx: &Context, events: Vec<Event>, busy: bool, error: bool) -> (bool, bool) {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0))), events, ..Default::default() };
        let mut seen = (false, false);
        let mut out = ctx.run_ui(input, |ui| {
            let d = Dialog::new("q").alert().busy(busy).title("Apagar?").show(ui.ctx(), |ui| {
                if error {
                    ui.label("recusado");
                }
                confirm_footer(ui, "Apagar", Variant::Destructive, busy)
            });
            seen = (seen.0 | d.inner.yes, seen.1 | d.inner.no | d.close);
        });
        out.textures_delta.clear();
        seen
    }

    fn opened() -> Context {
        let ctx = Context::default();
        crate::install_fonts(&ctx);
        assert_eq!(ask(&ctx, vec![], false, false), (false, false));
        ctx
    }

    #[test]
    fn enter_right_after_a_question_opens_cancels_it() {
        for key in [Key::Enter, Key::Space] {
            assert_eq!(ask(&opened(), press(key), false, false), (false, true), "{key:?}");
        }
        let ctx = opened();
        assert_eq!(ask(&ctx, press(Key::Enter), false, true), (false, true), "an error above keeps the focus on Cancelar");
        assert_eq!(ask(&opened(), press(Key::Escape), false, false), (false, true));
    }

    #[test]
    fn tab_reaches_the_action_and_enter_does_it() {
        for key in [Key::Enter, Key::Space] {
            let ctx = opened();
            for events in [press(Key::Tab), vec![], vec![]] {
                assert_eq!(ask(&ctx, events, false, false), (false, false));
            }
            assert_eq!(ask(&ctx, press(key), false, false), (true, false), "{key:?}");
        }
    }

    /// Enter on the row's button opens the question: that press, and its repeats while it is held, answer nothing.
    #[test]
    fn the_enter_that_opened_a_question_never_answers_it() {
        let ctx = Context::default();
        crate::install_fonts(&ctx);
        let down = || vec![press(Key::Enter).remove(0)];
        for frame in 0..5 {
            assert_eq!(ask(&ctx, down(), false, false), (false, false), "frame {frame}");
        }
        assert_eq!(ask(&ctx, vec![press(Key::Enter).remove(1)], false, false), (false, false), "released");
        assert_eq!(ask(&ctx, press(Key::Enter), false, false), (false, true), "a new press is Cancelar's");
    }

    #[test]
    fn a_busy_question_takes_no_key() {
        let ctx = opened();
        for key in [Key::Enter, Key::Space, Key::Escape] {
            assert_eq!(ask(&ctx, press(key), true, false), (false, false), "{key:?}");
        }
    }

    #[test]
    fn measures_are_the_webs() {
        assert_eq!((WIDTH, PAD, RADIUS, GAP, CLOSE, CLOSE_INSET), (512.0, 24.0, 18.0, 20.0, 28.0, 20.0));
        assert_eq!(RADIUS, crate::ds::radius::XL2);
        assert_eq!((TITLE_SIZE, TITLE_LINE, ENTER_SCALE), (22.0, 27.5, 0.96));
        assert_eq!(width(1440.0, WIDTH), 512.0);
        assert_eq!(width(400.0, WIDTH), 368.0);
    }

    #[test]
    fn opaque_glass() {
        let g = elevation::glass(false);
        assert_eq!(elevation::over(g, egui::Color32::BLACK), egui::Color32::from_rgb(0xdb, 0xdb, 0xdb));
    }

    /// The x of two buttons 60 and 80 wide, in the order added, in a row of `actions` or `footer`.
    fn lefts(left: bool) -> [f32; 2] {
        let ctx = Context::default();
        crate::install_fonts(&ctx);
        let mut at = [0.0; 2];
        let mut out = ctx.run_ui(Default::default(), |ui| {
            ui.set_width(464.0);
            let x0 = ui.max_rect().left();
            let mut add = |ui: &mut Ui| at = [60.0, 80.0].map(|w| ui.allocate_exact_size(vec2(w, 32.0), Sense::click()).0.left() - x0);
            if left { actions(ui, &mut add) } else { footer(ui, &mut add) }
        });
        out.textures_delta.clear();
        at
    }

    #[test]
    fn simple_dialogs_have_their_buttons_on_the_left() {
        assert_eq!(lefts(true), [0.0, 68.0], "Cancelar first at the left edge, the action 8 after it");
        let [main, cancel] = lefts(false);
        assert!(main > cancel && main > 200.0, "a confirm's are at the right, the action last: {main} {cancel}");
    }
}
