//! The local display lock (web account/device.ts, DeviceLockScreen.svelte): "Exigir Touch ID ao abrir" in Este
//! aparelho. On, the app opens locked and locks again after 5 minutes away (`AFTER`); "Desbloquear com Touch ID"
//! asks macOS (LocalAuthentication, the device owner: Touch ID or the Mac's password), as the web asks the platform
//! authenticator. It never changes the login session and tells the server nothing. Its flag is a file of this Mac.

use crate::App;
use crate::i18n::tr;
use crate::theme::Palette;
use egui::{Align2, Id, Sense, pos2, vec2};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Away this long (the window unfocused or minimized), the app locks again (web DEVICE_LOCK_AFTER).
pub const AFTER: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Copy, PartialEq)]
enum Ask {
    Configure,
    Unlock,
}

#[derive(Default)]
pub struct DeviceLock {
    pub enabled: bool,
    pub locked: bool,
    pub busy: bool,
    pub error: bool,
    away_since: Option<Instant>,
    asking: Option<Ask>,
    answer: Arc<Mutex<Option<bool>>>,
}

fn flag() -> Option<std::path::PathBuf> {
    Some(dirs::config_dir()?.join("deco-chat-desktop").join("device-lock"))
}

/// Whether this Mac can check its owner (Touch ID or its password).
pub fn supported() -> bool {
    #[cfg(target_os = "macos")]
    {
        use objc2_local_authentication::{LAContext, LAPolicy};
        unsafe { LAContext::new().canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthentication).is_ok() }
    }
    #[cfg(not(target_os = "macos"))]
    false
}

/// Asks macOS for the owner; the answer lands in `answer` and wakes the UI.
fn evaluate(answer: Arc<Mutex<Option<bool>>>, ctx: egui::Context) {
    #[cfg(target_os = "macos")]
    {
        use objc2::runtime::Bool;
        use objc2_foundation::{NSError, NSString};
        use objc2_local_authentication::{LAContext, LAPolicy};
        let reason = NSString::from_str(tr("desbloquear o deco.chat"));
        let reply = block2::RcBlock::new(move |ok: Bool, _e: *mut NSError| {
            if let Ok(mut a) = answer.lock() {
                *a = Some(ok.as_bool());
            }
            ctx.request_repaint();
        });
        unsafe { LAContext::new().evaluatePolicy_localizedReason_reply(LAPolicy::DeviceOwnerAuthentication, &reason, &reply) };
    }
    #[cfg(not(target_os = "macos"))]
    {
        if let Ok(mut a) = answer.lock() {
            *a = Some(false);
        }
        ctx.request_repaint();
    }
}

impl DeviceLock {
    /// As the app opens: on, it starts locked (web createDeviceLock's `initial`).
    pub fn load() -> Self {
        let on = flag().is_some_and(|f| f.exists());
        DeviceLock { enabled: on, locked: on, ..Default::default() }
    }

    /// On and locked (DECO_LOCK, for screenshots).
    pub fn locked_now() -> Self {
        DeviceLock { enabled: true, locked: true, ..Default::default() }
    }

    fn ask(&mut self, what: Ask, ctx: &egui::Context) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = false;
        self.asking = Some(what);
        evaluate(self.answer.clone(), ctx.clone());
    }

    /// The switch: off forgets the flag; on asks the owner first, then keeps it.
    pub fn configure(&mut self, on: bool, ctx: &egui::Context) {
        if on {
            self.ask(Ask::Configure, ctx);
        } else if let Some(f) = flag() {
            let _ = std::fs::remove_file(f);
            *self = DeviceLock { answer: self.answer.clone(), ..Default::default() };
        }
    }

    /// The answer, once macOS gave it.
    fn poll(&mut self) {
        let Some(ok) = self.answer.lock().ok().and_then(|mut a| a.take()) else { return };
        self.busy = false;
        match (self.asking.take(), ok) {
            (Some(Ask::Configure), true) => {
                let saved = flag().is_some_and(|f| f.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok()) && std::fs::write(&f, b"1").is_ok());
                self.enabled = saved;
                self.error = !saved;
            }
            (Some(Ask::Unlock), true) => self.locked = false,
            _ => self.error = true,
        }
    }

    /// The window away (unfocused or minimized) and back: back after `AFTER`, it locks (web `visibility`).
    pub fn visibility(&mut self, here: bool, now: Instant) {
        match (here, self.away_since) {
            (false, None) => self.away_since = Some(now),
            (true, Some(t)) => {
                if self.enabled && now.duration_since(t) > AFTER {
                    self.locked = true;
                    self.error = false;
                }
                self.away_since = None;
            }
            _ => {}
        }
    }
}

impl App {
    /// The lock screen over everything (web DeviceLockScreen: the logo, deco.chat, the line, the button, the error).
    pub(crate) fn device_lock_over(&mut self, ctx: &egui::Context, p: &Palette) {
        let here = ctx.input(|i| i.viewport().focused.unwrap_or(true) && !i.viewport().minimized.unwrap_or(false));
        let lock = &mut self.device_lock;
        lock.poll();
        lock.visibility(here, Instant::now());
        if !lock.locked {
            return;
        }
        ctx.memory_mut(|m| m.stop_text_input());
        let screen = ctx.content_rect();
        let (busy, error) = (lock.busy, lock.error);
        let supported = supported();
        let mut unlock = false;
        egui::Area::new(Id::new("device_lock")).order(egui::Order::Foreground).fixed_pos(screen.min).sense(Sense::click()).show(ctx, |ui| {
            ui.set_min_size(screen.size());
            ui.painter().rect_filled(screen, 0.0, p.background);
            let c = screen.center();
            let logo = egui::Rect::from_center_size(pos2(c.x, c.y - 84.0), vec2(64.0, 64.0));
            // the app's icon (web /favicon.svg, 64, rounded-control), made a texture once
            let id = Id::new("device_lock_logo");
            let tex = ui.ctx().data_mut(|d| d.get_temp::<egui::TextureHandle>(id)).unwrap_or_else(|| {
                let i = crate::app_icon();
                let t = ui.ctx().load_texture("device_lock_logo", egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba), Default::default());
                ui.ctx().data_mut(|d| d.insert_temp(id, t.clone()));
                t
            });
            ui.painter().image(tex.id(), logo, egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
            ui.painter().text(pos2(c.x, c.y - 24.0), Align2::CENTER_CENTER, "deco.chat", crate::ds::font(crate::ds::text::XL2.size, crate::ds::weight::SEMIBOLD), p.foreground);
            ui.painter().text(pos2(c.x, c.y + 10.0), Align2::CENTER_CENTER, tr("Desbloqueie este aparelho para continuar."), crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), p.muted_fg);
            let b = egui::Rect::from_center_size(pos2(c.x, c.y + 54.0), vec2(260.0, 36.0));
            let r = ui.put(b, crate::ds::button::Button::new(tr("Desbloquear com Touch ID")).enabled(!busy && supported));
            self.hits.insert("device_unlock".into(), r.rect);
            unlock = r.clicked();
            let alert = if !supported {
                Some(tr("A autenticação do aparelho não está disponível neste Mac."))
            } else if error {
                Some(tr("Não deu para desbloquear. Toque para tentar de novo."))
            } else {
                None
            };
            if let Some(a) = alert {
                ui.painter().text(pos2(c.x, c.y + 96.0), Align2::CENTER_CENTER, a, crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), p.destructive);
            }
        });
        if unlock {
            self.device_lock.ask(Ask::Unlock, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_locks_again_after_five_minutes_away() {
        let t = Instant::now();
        let mut l = DeviceLock { enabled: true, ..Default::default() };
        l.visibility(false, t);
        l.visibility(true, t + Duration::from_secs(60));
        assert!(!l.locked, "a minute away stays open");
        l.visibility(false, t + Duration::from_secs(120));
        l.visibility(true, t + Duration::from_secs(120) + AFTER + Duration::from_secs(1));
        assert!(l.locked);
        let mut off = DeviceLock::default();
        off.visibility(false, t);
        off.visibility(true, t + AFTER * 2);
        assert!(!off.locked, "off, it never locks");
    }
}
