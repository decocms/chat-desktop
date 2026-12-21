//! Configurações, the web's settings page (/settings: AccountPanel.svelte with SettingsNav.svelte). Your row at a
//! sidebar's foot opens it (web AccountRow), and it is drawn over the window as the home is. Its sidebar has
//! "Configurações", then Início (back to the home) and the sections (Perfil, Agents, Agents na nuvem, Este
//! aparelho). A click on one scrolls the page to it. The page holds, as the web's does:
//! - your photo (256 px JPEG, `POST /api/me/avatar`), name (`POST /api/me {name}`), @ (`POST /api/me/handle`, 409
//!   `taken`, 400 `invalid`) and public profile (`POST /api/me/profile {public}`, read from `GET /auth/profile/<email>`);
//! - how you sign in (`GET /api/me/logins`);
//! - the agents you connected (`GET /api/agents`; check rows, then `POST /api/agents/revoke {ids}`);
//! - cloud agents, in the browser (`/settings?room=<id>#cloud`), as the agent picker's "Nuvem" already does: their
//!   panel has a terminal of its own;
//! - this device: notifications (notify.rs), theme and language;
//! - the account's switch (`POST /api/me/auto-approve {on}`) and notification level (`POST /api/me/notification-level`), archived rooms, "Sair da
//!   conta" and "Sair de todos os aparelhos" (`POST /auth/logout-all`, then this app's own sign-out).
//!
//! The web's "Exigir Face ID ao abrir" (a browser WebAuthn lock) has no counterpart here and is left out.
//! `DECO_SETTINGS=1` opens the page at start (screenshots), `account` at its end, `cloud` at Agents na nuvem, `device` at Este aparelho, `archived` the Archive (archived.rs).

use crate::App;
use crate::ds::button::{Button, Size as BtnSize, Variant};
use crate::ds::dialog::{self, Dialog};
use crate::ds::input::Input;
use crate::ds::tooltip::DsTooltip;
use crate::ds::{self, radius};
use crate::i18n::{self, tr, trf};
use crate::icons::{self, Icon};
use crate::jobs::{self, Job};
use crate::theme::Palette;
use egui::{Align, Align2, Frame, Id, Key, Layout, Margin, RichText, Sense, Stroke, Ui, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Section {
    #[default]
    Profile,
    Agents,
    Cloud,
    Device,
    /// Conta, at the page's end: not in the sidebar (DECO_SETTINGS=account).
    Account,
}

/// The sidebar's rows under Início, in page order (web SETTINGS_SECTIONS and SettingsNav's icons).
const SECTIONS: [(Section, &str, Icon); 4] =
    [(Section::Profile, "Perfil", Icon::User), (Section::Agents, "Agents", Icon::Stars), (Section::Cloud, "Agents na nuvem", Icon::Cloud), (Section::Device, "Este aparelho", Icon::Device)];

/// The page's column: the web's `max-w-2xl` (672) with its `px-8` inside.
const COLUMN: f32 = 608.0;

/// The Conta card's switches (web AutoApproveSetting). Read receipts and message sources are always on
/// (decocms/chat#1373): they have no switch; the stale threads' alerts are the notification level's now.
/// the job, the /api/me field (`switch_on`), the route that saves it (`{on}` → `{on}`), the label and the line under it.
const SWITCHES: [(&str, &str, &str, &str, &str); 1] =
    [("settings_approve", "auto_approve", "/api/me/auto-approve", "Aprovar tudo", "Os pedidos de permissão dos seus agents são aprovados sozinhos, sem perguntar.")];

/// A switch as /api/me says it (web AccountPanel): on unless it is `false`.
fn switch_on(field: &str, me: &Value) -> bool {
    me[field] != false
}

/// The account's notification levels (shared/schemas.ts NotificationLevel, web NotificationLevelSetting): the value,
/// its label and the line under the row.
pub const LEVELS: [(&str, &str, &str); 3] = [
    ("mentions", "Só menções", "Menções, respostas e avisos dirigidos a você."),
    ("activity", "Atividade", "Também avisa sobre atividade nas threads que você acompanha."),
    ("verbose", "Detalhado", "Inclui a atividade e os avisos de threads paradas ou fechadas."),
];

/// The level /api/me says (`notification_level`; none: "mentions"), and whether the old stale-threads switch still
/// stands in for it (no level chosen, `vibe_stale_alerts` on: web `legacyStale`).
pub fn level_of(me: &Value) -> (usize, bool) {
    let set = me["notification_level"].as_str().and_then(|l| LEVELS.iter().position(|(v, ..)| *v == l));
    (set.unwrap_or(0), set.is_none() && me["vibe_stale_alerts"] == true)
}

/// One way you signed in (shared/schemas.ts LoginsResult): when last, how many times.
#[derive(Clone, Debug, PartialEq)]
pub struct Login {
    pub method: String,
    pub last: i64,
    pub n: u64,
}

/// One connected agent's grant (shared/schemas.ts AgentGrant). `used_at`: None = an older grant with no record of use,
/// Some(None) = never used.
#[derive(Clone, Debug, PartialEq)]
pub struct Grant {
    pub id: String,
    pub client: String,
    pub connected_at: i64,
    pub used_at: Option<Option<i64>>,
}

impl Grant {
    fn seen(&self) -> i64 {
        self.used_at.flatten().unwrap_or(self.connected_at)
    }
}

/// The @ field's line under it (web ProfileSettings `handleNote`).
#[derive(Clone, Copy, PartialEq, Default, Debug)]
enum Note {
    #[default]
    Help,
    Taken,
    Invalid,
    Saved,
}

enum Confirm {
    /// "Remover conexões?": these grants.
    Revoke(Vec<String>),
    /// "Sair de todos os aparelhos?"
    LogoutAll,
}

#[derive(Default)]
pub struct Settings {
    pub open: bool,
    /// This opening's reads went out.
    asked: bool,
    /// The sidebar's current row, where the page scrolls on its next frame: back to its top, or to a section.
    current: Section,
    to_top: bool,
    scroll_to: Option<Section>,
    /// The Archive (archived.rs) is up over the page.
    pub archive: crate::archived::Archive,
    name: String,
    name_saved: String,
    handle: String,
    handle_saved: String,
    public: bool,
    /// Your profile's headline title (mention.rs `title_for`), after "Perfil público ·".
    title: String,
    note: Note,
    /// Writes on their way, and the ones whose last try failed, by job.
    busy: BTreeSet<&'static str>,
    failed: BTreeSet<&'static str>,
    /// The Conta switches by job (SWITCHES), once /api/me said.
    switches: HashMap<&'static str, bool>,
    /// The notification level (LEVELS) and `legacyStale`, once /api/me said; the one on its way (web
    /// `notificationLevelPending`).
    level: Option<(usize, bool)>,
    level_pending: Option<usize>,
    logins: Option<Result<Vec<Login>, String>>,
    grants: Option<Result<Vec<Grant>, String>>,
    /// The grants checked to remove.
    picked: BTreeSet<String>,
    confirm: Option<Confirm>,
    copied: bool,
    /// Agents na nuvem: the room's sandboxes and your credentials (cloud.rs).
    pub cloud: crate::cloud::Cloud,
}

impl Settings {
    /// Opened: read again, at its top (web: /settings with no hash), nothing left from last time.
    fn opened(&mut self) {
        (self.open, self.asked) = (true, false);
        (self.note, self.confirm, self.copied) = (Note::Help, None, false);
        self.failed.clear();
        (self.current, self.to_top, self.scroll_to) = (Section::Profile, true, None);
        self.archive.open = false;
    }
}

/// A settings job's answer goes to `settings_answered` (Agents na nuvem's too: cloud.rs).
pub fn answers(kind: &str) -> bool {
    kind.starts_with("settings_") || kind.starts_with("cloud_")
}

/// /api/me/logins' rows; a row that doesn't read is dropped.
pub fn parse_logins(v: &Value) -> Vec<Login> {
    let one = |l: &Value| Some(Login { method: l["method"].as_str()?.to_string(), last: l["last"].as_f64()? as i64, n: l["n"].as_f64()? as u64 });
    v["logins"].as_array().map(|a| a.iter().filter_map(one).collect()).unwrap_or_default()
}

/// /api/agents' grants; a grant that doesn't read is dropped.
pub fn parse_grants(v: &Value) -> Vec<Grant> {
    let one = |g: &Value| {
        let used_at = match g.get("used_at") {
            None => None,
            Some(u) => Some(u.as_f64().map(|t| t as i64)),
        };
        Some(Grant { id: g["id"].as_str()?.to_string(), client: g["client"].as_str()?.to_string(), connected_at: g["connected_at"].as_f64()? as i64, used_at })
    };
    v["agents"].as_array().map(|a| a.iter().filter_map(one).collect()).unwrap_or_default()
}

/// Web agents/model grantGroups: one group per client in the order they first come, each newest first by last use
/// (or connection), and whether each row is stale (not used in 14 days).
pub fn grant_groups(grants: &[Grant], now: i64) -> Vec<(String, Vec<(Grant, bool)>)> {
    let mut groups: Vec<(String, Vec<(Grant, bool)>)> = Vec::new();
    for g in grants {
        let stale = now - g.seen() > 14 * 86_400_000;
        match groups.iter_mut().find(|(c, _)| *c == g.client) {
            Some((_, rows)) => rows.push((g.clone(), stale)),
            None => groups.push((g.client.clone(), vec![(g.clone(), stale)])),
        }
    }
    for (_, rows) in &mut groups {
        rows.sort_by_key(|(g, _)| std::cmp::Reverse(g.seen()));
    }
    groups
}

/// A picked image as the web's avatarImage: the centre square, 256×256, JPEG at 0.86.
pub fn avatar_jpeg(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let img = image::load_from_memory(bytes).map_err(|_| "image unavailable".to_string())?;
    let side = img.width().min(img.height());
    if side == 0 {
        return Err("invalid image".into());
    }
    let square = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    let rgb = image::DynamicImage::ImageRgb8(square.resize_exact(256, 256, image::imageops::FilterType::Lanczos3).to_rgb8());
    let mut out = std::io::Cursor::new(Vec::new());
    rgb.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 86)).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// What a frame's clicks asked for, done once the page is drawn.
enum Act {
    Home,
    Go(Section),
    Photo,
    Name,
    Handle,
    Public(bool),
    Switch(usize, bool),
    Level(usize),
    Logins,
    Grants,
    MarkOld,
    Pick(String, bool),
    AskRevoke,
    Copied,
    Theme(&'static str),
    Lang(&'static str),
    /// "Exigir Touch ID ao abrir" (device_lock.rs).
    Lock(bool),
    Levels,
    Archived,
    SignOut,
    AskLogoutAll,
    Url(String),
}

/// A face of a segmented control: an icon with its tooltip, or a word.
enum Face {
    Icon(Icon, &'static str),
    Text(&'static str),
}

impl App {
    /// Your row at a sidebar's foot: the settings page, read fresh.
    pub(crate) fn open_settings(&mut self) {
        self.settings.opened();
        match std::env::var("DECO_SETTINGS").as_deref() {
            Ok("account") => self.settings.scroll_to = Some(Section::Account),
            Ok("cloud") => self.settings.scroll_to = Some(Section::Cloud),
            Ok("device") => self.settings.scroll_to = Some(Section::Device),
            Ok("archived") => self.open_archived(),
            _ => {}
        }
        self.notify.recheck(); // the banners' permission, for its help under Notificações
    }

    /// The page's reads: /api/me (name, switches), your sign-ins, your profile (@, public) and your agents.
    fn settings_read(&mut self) {
        let origin = jobs::origin();
        let email = crate::person::url_encode(&self.me);
        self.nav.jobs.write(Job::Write("settings_me"), origin.clone(), |pe| pe.get("/api/me"));
        self.settings_logins();
        self.nav.jobs.write(Job::Write("settings_profile"), origin, move |pe| pe.get(&format!("/auth/profile/{email}")));
        self.settings_grants();
    }

    fn settings_logins(&mut self) {
        self.settings.logins = None;
        self.nav.jobs.write(Job::Write("settings_logins"), jobs::origin(), |pe| pe.get("/api/me/logins"));
    }

    fn settings_grants(&mut self) {
        self.settings.grants = None;
        self.nav.jobs.write(Job::Write("settings_grants"), jobs::origin(), |pe| pe.get("/api/agents"));
    }

    /// A write of the page: `kind` busy until it answers.
    fn settings_write(&mut self, kind: &'static str, f: impl FnOnce(&mut crate::person::Person) -> anyhow::Result<Value> + Send + 'static) {
        self.settings.busy.insert(kind);
        self.settings.failed.remove(kind);
        self.nav.jobs.write(Job::Write(kind), jobs::origin(), f);
    }

    /// A settings job answered (panels.rs's job loop).
    pub(crate) fn settings_answered(&mut self, kind: &'static str, r: Result<Value, String>) {
        if self.archived_answered(kind, &r) || self.cloud_answered(kind, &r) {
            return;
        }
        let s = &mut self.settings;
        s.busy.remove(kind);
        if let Err(e) = &r {
            eprintln!("settings: {kind}: {e}");
            s.failed.insert(kind);
        }
        match (kind, r) {
            ("settings_me", Ok(v)) => {
                if let Some(n) = v["name"].as_str() {
                    (s.name, s.name_saved) = (n.to_string(), n.to_string());
                }
                for (k, field, ..) in SWITCHES {
                    s.switches.insert(k, switch_on(field, &v));
                }
                s.level = Some(level_of(&v));
            }
            ("settings_logins", r) => s.logins = Some(r.map(|v| parse_logins(&v))),
            ("settings_grants", r) => {
                let now = crate::live_ui::now_ms();
                // a stale grant comes checked (web AgentSettings: new stale rows join the selection)
                if let Ok(v) = &r {
                    s.picked = grant_groups(&parse_grants(v), now).iter().flat_map(|(_, rows)| rows.iter().filter(|(_, stale)| *stale).map(|(g, _)| g.id.clone())).collect();
                }
                s.grants = Some(r.map(|v| parse_grants(&v)));
            }
            ("settings_profile", Ok(v)) => {
                if let Some(h) = v["handle"].as_str() {
                    (s.handle, s.handle_saved) = (h.to_string(), h.to_string());
                }
                s.public = v["public"] == true;
                s.title = crate::mention::parse_profile(&v).map(|p| crate::mention::title_for(&p.totals, i18n::english()).0).unwrap_or_default();
            }
            ("settings_name", Ok(v)) => {
                if let Some(n) = v["name"].as_str() {
                    (s.name, s.name_saved) = (n.to_string(), n.to_string());
                    self.my_name = n.to_string();
                }
            }
            ("settings_handle", r) => match r {
                Ok(v) => {
                    if let Some(h) = v["handle"].as_str() {
                        (s.handle, s.handle_saved) = (h.to_string(), h.to_string());
                    }
                    s.note = Note::Saved;
                }
                Err(e) => {
                    // 409 taken and 400 invalid have their own line; anything else (offline, 5xx) the generic one
                    let note = if e.contains("taken") { Some(Note::Taken) } else if e.contains("invalid") { Some(Note::Invalid) } else { None };
                    if let Some(n) = note {
                        s.failed.remove(kind);
                        s.note = n;
                    }
                }
            },
            ("settings_public", Ok(v)) => {
                s.public = v["public"] == true;
                if let Some(h) = v["handle"].as_str() {
                    s.handle_saved = h.to_string();
                }
            }
            ("settings_photo", Ok(v)) => {
                if let Some(n) = v["avatar"].as_f64() {
                    crate::avatar::learn([(self.me.as_str(), n as u64)]);
                }
            }
            ("settings_revoke", r) => {
                if r.is_ok() {
                    (s.picked, s.confirm) = (BTreeSet::new(), None);
                    self.settings_grants();
                }
            }
            ("settings_level", r) => {
                // saved: the level the server answered; failed: as it was, "Não deu para salvar" under the row
                if let (Ok(v), Some(i)) = (&r, s.level_pending) {
                    let saved = v["level"].as_str().and_then(|l| LEVELS.iter().position(|(v, ..)| *v == l)).unwrap_or(i);
                    s.level = Some((saved, false));
                }
                s.level_pending = None;
            }
            ("settings_logout_all", Ok(_)) => {
                self.settings.confirm = None;
                self.settings_sign_out();
            }
            (k, r) => {
                // a switch: the saved value, or back to what it was
                if let Some(&(key, ..)) = SWITCHES.iter().find(|(key, ..)| *key == k) {
                    let was = s.switches.get(key).copied().unwrap_or(true);
                    let now = r.ok().and_then(|v| v["on"].as_bool()).unwrap_or(!was);
                    s.switches.insert(key, now);
                }
            }
        }
    }

    /// "Sair da conta" here (as the menu bar's: tray.rs Route::Logout), and the page goes.
    fn settings_sign_out(&mut self) {
        let origin = jobs::origin();
        crate::person::Person::end_now();
        std::thread::spawn(move || crate::person::Person::logout(&origin));
        self.signed_out_here();
    }

    /// The page over the window's surface (the home's place), and its confirms.
    pub(crate) fn settings_over(&mut self, ctx: &egui::Context, surface: egui::Rect, p: &Palette) {
        if !self.settings.open {
            return;
        }
        if self.settings.archive.open {
            return self.archived_over(ctx, surface, p);
        }
        if !self.settings.asked {
            self.settings.asked = true;
            self.settings_read();
        }
        let mut acts = Vec::new();
        egui::Area::new(Id::new("settings_area")).order(egui::Order::Middle).fixed_pos(surface.min).sense(Sense::click()).show(ctx, |ui| {
            ui.set_min_size(surface.size());
            ui.painter().rect(surface, radius::SURFACE, p.background, Stroke::new(1.0, p.edge), egui::StrokeKind::Inside);
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(surface.shrink(1.0)));
            inner.set_clip_rect(surface.shrink(1.0));
            self.settings_page(&mut inner, p, &mut acts);
        });
        self.settings_confirm(ctx, p);
        self.cloud_confirm(ctx);
        for a in acts {
            if let Act::Lock(on) = a {
                self.device_lock.configure(on, ctx);
                continue;
            }
            self.settings_act(a);
        }
    }

    fn settings_act(&mut self, a: Act) {
        match a {
            Act::Home => {
                self.settings.open = false;
                self.go_home(false);
            }
            Act::Go(sec) => (self.settings.current, self.settings.scroll_to) = (sec, Some(sec)),
            Act::Photo => {
                // no native file picker on Linux (like the room's icon)
                #[cfg(any(target_os = "macos", windows))]
                let picked = crate::os::pick_files().into_iter().next();
                #[cfg(not(any(target_os = "macos", windows)))]
                let picked: Option<std::path::PathBuf> = None;
                if let Some(path) = picked {
                    match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| avatar_jpeg(&b)) {
                        Ok(jpeg) => self.settings_write("settings_photo", move |pe| pe.api_post_bytes("/api/me/avatar", "image/jpeg", jpeg)),
                        Err(e) => {
                            eprintln!("settings: photo: {e}");
                            self.settings.failed.insert("settings_photo");
                        }
                    }
                }
            }
            Act::Name => {
                let name = self.settings.name.trim().to_string();
                self.settings_write("settings_name", move |pe| pe.api_post("/api/me", json!({ "name": name })));
            }
            Act::Handle => {
                let handle = self.settings.handle.trim().to_string();
                self.settings.note = Note::Help;
                self.settings_write("settings_handle", move |pe| pe.api_post("/api/me/handle", json!({ "handle": handle })));
            }
            Act::Public(on) => self.settings_write("settings_public", move |pe| pe.api_post("/api/me/profile", json!({ "public": on }))),
            Act::Switch(i, on) => {
                let (kind, _, path, ..) = SWITCHES[i];
                self.settings.switches.insert(kind, on); // at once; the answer settles it
                self.settings_write(kind, move |pe| pe.api_post(path, json!({ "on": on })));
            }
            Act::Level(i) => {
                self.settings.level_pending = Some(i);
                let level = LEVELS[i].0;
                self.settings_write("settings_level", move |pe| pe.api_post("/api/me/notification-level", json!({ "level": level })));
            }
            Act::Logins => self.settings_logins(),
            Act::Grants => self.settings_grants(),
            Act::MarkOld => {
                if let Some(Ok(g)) = &self.settings.grants {
                    self.settings.picked = grant_groups(g, crate::live_ui::now_ms()).iter().flat_map(|(_, rows)| rows.iter().skip(1).map(|(g, _)| g.id.clone())).collect();
                }
            }
            Act::Pick(id, on) => {
                if on {
                    self.settings.picked.insert(id);
                } else {
                    self.settings.picked.remove(&id);
                }
            }
            Act::AskRevoke => self.settings.confirm = Some(Confirm::Revoke(self.settings.picked.iter().cloned().collect())),
            Act::Copied => self.settings.copied = true,
            Act::Theme(t) => self.theme = t.to_string(),
            Act::Lang(l) => i18n::choose(Some(l)),
            Act::Lock(_) => {} // with the context, above
            Act::Levels => self.apply_levels(),
            Act::Archived => self.open_archived(),
            Act::SignOut => self.settings_sign_out(),
            Act::AskLogoutAll => self.settings.confirm = Some(Confirm::LogoutAll),
            Act::Url(u) => {
                let _ = crate::open_url(&u);
            }
        }
    }

    /// The web's ConfirmDialogs: "Remover conexões?" and "Sair de todos os aparelhos?".
    fn settings_confirm(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(c) = &self.settings.confirm else { return };
        let (title, body, ok, kind) = match c {
            Confirm::Revoke(ids) => (tr("Remover conexões?"), tr("Os agents selecionados perdem o acesso na hora."), trf("Remover selecionadas ({n})", &[("n", &ids.len().to_string())]), "settings_revoke"),
            Confirm::LogoutAll => (
                tr("Sair de todos os aparelhos?"),
                tr("Todo navegador e celular vai pedir login de novo, este também. Seus agents conectados continuam."),
                tr("Sair da conta").to_string(),
                "settings_logout_all",
            ),
        };
        let busy = self.settings.busy.contains(kind);
        let failed = self.settings.failed.contains(kind);
        let (mut yes, mut no) = (false, false);
        let modal = Dialog::new("settings_confirm").alert().title(title).description(body).busy(busy).show(ctx, |ui| {
            if failed {
                let t = if kind == "settings_revoke" { tr("Não deu para remover as conexões. Tente novamente.") } else { tr("Não deu para salvar. Tente de novo.") };
                ui.label(RichText::new(t).size(crate::ds::text::XS.size).color(p.destructive));
                ui.add_space(8.0);
            }
            let a = dialog::confirm_footer(ui, &ok, Variant::Destructive, busy);
            self.hits.insert("settings_confirm_ok".into(), a.action);
            (yes, no) = (a.yes, a.no);
        });
        if no || modal.close && !yes {
            self.settings.confirm = None;
            self.settings.failed.remove(kind);
        } else if yes && !busy {
            let revoke = match &self.settings.confirm {
                Some(Confirm::Revoke(ids)) => Some(ids.clone()),
                _ => None,
            };
            match revoke {
                Some(ids) => self.settings_write("settings_revoke", move |pe| pe.api_post("/api/agents/revoke", json!({ "ids": ids }))),
                None => self.settings_write("settings_logout_all", |pe| pe.api_post("/auth/logout-all", json!({}))),
            }
        }
    }

    /// The sidebar (web SettingsNav, built like DmNav) and the page (web AccountPanel: max-w-2xl, a title, then each
    /// section's heading over a card of rows, label on the left and its control on the right).
    fn settings_page(&mut self, ui: &mut Ui, p: &Palette, acts: &mut Vec<Act>) {
        let full = ui.max_rect();
        self.hits.insert("settings".into(), full);
        let painter = ui.painter().clone();
        let ptr = egui::CursorIcon::PointingHand;
        let side = egui::Rect::from_min_max(full.min, pos2(full.left() + 272.0, full.bottom()));
        painter.rect_filled(side, egui::CornerRadius { nw: 16, sw: 16, ne: 0, se: 0 }, p.sidebar);
        painter.vline(side.right(), side.y_range(), Stroke::new(1.0, p.border));
        let head = egui::Rect::from_min_max(side.min, pos2(side.right(), side.top() + 52.0));
        painter.text(pos2(side.left() + 16.0, head.center().y), Align2::LEFT_CENTER, tr("Configurações"), ds::body(ds::weight::SEMIBOLD), p.foreground);
        painter.hline(side.x_range(), head.bottom() - 0.5, Stroke::new(1.0, p.border));
        let mut y = head.bottom() + 12.0;
        let rows = std::iter::once((None, "Início", Icon::Home)).chain(SECTIONS.iter().map(|(s, l, i)| (Some(*s), *l, *i)));
        for (sec, label, icon) in rows {
            let row = egui::Rect::from_min_size(pos2(side.left() + 8.0, y), vec2(side.width() - 16.0, 36.0));
            let r = ui.interact(row, Id::new(("settings_nav", label)), Sense::click()).on_hover_cursor(ptr);
            let selected = sec == Some(self.settings.current);
            if selected || r.hovered() {
                painter.rect_filled(row, radius::LG, p.sidebar_accent);
            }
            icons::paint(&painter, egui::Rect::from_center_size(pos2(row.left() + 16.0, row.center().y), Vec2::splat(16.0)), icon, 16.0, p.muted_fg);
            let f = if selected { ds::body(ds::weight::MEDIUM) } else { ds::body(ds::weight::REGULAR) };
            painter.text(pos2(row.left() + 32.0, row.center().y), Align2::LEFT_CENTER, tr(label), f, p.foreground);
            self.hits.insert(format!("settings_nav_{label}"), row);
            if r.clicked() {
                acts.push(sec.map_or(Act::Home, Act::Go));
            }
            y += 38.0;
        }
        // you at the foot, as in every sidebar, marked: this page is yours (web AccountRow `current`)
        let name = if self.my_name.is_empty() { &self.me } else { &self.my_name };
        let foot = crate::panels::home_foot_rect(side.left() + 8.0, side.right() - 8.0, side.bottom(), None, 0.0);
        crate::panels::account_foot(ui, foot, "settings_foot", (&self.me, name), None, true, p);
        self.hits.insert("settings_account_row".into(), foot);
        // the page
        let page = egui::Rect::from_min_max(pos2(side.right() + 1.0, full.top()), full.max);
        let mut pui = ui.new_child(egui::UiBuilder::new().id_salt("settings_page").max_rect(page));
        pui.set_clip_rect(page);
        let scroll_to = self.settings.scroll_to.take();
        let mut area = egui::ScrollArea::vertical().id_salt("settings_scroll").auto_shrink(false);
        if std::mem::take(&mut self.settings.to_top) {
            area = area.vertical_scroll_offset(0.0);
        }
        area.show(&mut pui, |ui| {
            let col = (ui.available_width() - 64.0).clamp(280.0, COLUMN);
            let pad = ((ui.available_width() - col) / 2.0).max(16.0);
            ui.horizontal(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width(col);
                    ui.add_space(48.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.horizontal(|ui| {
                        ui.add_space(4.0);
                        ui.label(RichText::new(tr("Configurações")).font(ds::font(crate::ds::text::XL2.size, ds::weight::SEMIBOLD)).color(p.foreground));
                    });
                    for sec in [Section::Profile, Section::Agents, Section::Cloud, Section::Device] {
                        ui.add_space(40.0);
                        let title = SECTIONS.iter().find(|(s, ..)| *s == sec).map_or("", |(_, l, _)| *l);
                        let h = heading(ui, tr(title), p);
                        if scroll_to == Some(sec) {
                            h.scroll_to_me(Some(Align::Min));
                        }
                        match sec {
                            Section::Profile => {
                                self.settings_profile(ui, p, acts);
                                ui.add_space(40.0);
                                heading(ui, tr("Como você entra"), p);
                                self.settings_signins(ui, p, acts);
                            }
                            Section::Agents => self.settings_agents(ui, p, acts),
                            Section::Cloud => card(ui, p, |ui| {
                                Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    self.cloud_section(ui, p);
                                });
                            }),
                            Section::Device => self.settings_device(ui, p, acts),
                            Section::Account => {}
                        }
                    }
                    ui.add_space(40.0);
                    let h = heading(ui, tr("Conta"), p);
                    if scroll_to == Some(Section::Account) {
                        h.scroll_to_me(Some(Align::Min));
                    }
                    self.settings_account(ui, p, acts);
                    ui.add_space(48.0);
                });
            });
        });
    }

    fn settings_profile(&mut self, ui: &mut Ui, p: &Palette, acts: &mut Vec<Act>) {
        let me = self.me.clone();
        let name = if self.my_name.is_empty() { me.clone() } else { self.my_name.clone() };
        let s = &mut self.settings;
        let busy = !s.busy.is_empty();
        card(ui, p, |ui| {
            // your photo (ImagePicker: a click picks an image), name and email
            row(ui, p, false, 0.0, |ui| {
                ui.horizontal(|ui| {
                    let (cell, r) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::click());
                    let r = r.ds_tooltip(tr("Trocar foto")).on_hover_cursor(egui::CursorIcon::PointingHand);
                    crate::avatar::paint(ui.ctx(), ui.painter(), cell, &me);
                    if s.busy.contains("settings_photo") {
                        ui.painter().circle_filled(cell.center(), 24.0, p.foreground.gamma_multiply(0.5));
                    }
                    let badge = egui::Rect::from_center_size(cell.right_bottom() - vec2(6.0, 6.0), Vec2::splat(20.0));
                    ui.painter().circle_filled(badge.center(), 10.0, p.background);
                    ui.painter().circle_stroke(badge.center(), 9.5, Stroke::new(1.0, p.border));
                    icons::paint(ui.painter(), badge, Icon::Camera, 11.0, p.foreground);
                    if r.clicked() && !busy {
                        acts.push(Act::Photo);
                    }
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.add_space(6.0);
                        ui.label(RichText::new(&name).font(ds::body(ds::weight::MEDIUM)).color(p.foreground));
                        ui.label(RichText::new(&me).size(crate::ds::text::XS.size).color(p.muted_fg));
                    });
                });
            }, |_| {});
            // Seu nome (the left side of a row reads copies: its right side holds the state)
            let enabled = !busy && !s.name.trim().is_empty() && s.name.trim() != s.name_saved;
            let save = Button::new(tr("Salvar")).size(BtnSize::Sm).enabled(enabled);
            let w = 224.0 + 8.0 + save.measure(ui).x;
            row(ui, p, true, w, |ui| {
                ui.label(RichText::new(tr("Seu nome")).size(crate::ds::text::SM.size).color(p.foreground));
            }, |ui| {
                if ui.add(save).clicked() {
                    acts.push(Act::Name);
                }
                let out = Input::new(&mut s.name).id(Id::new("settings_name")).width(224.0).show(ui);
                if enabled && out.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    acts.push(Act::Name);
                }
            });
            // Seu @ (ProfileSettings' form)
            let enabled = !busy && !s.handle.trim().is_empty() && s.handle.trim() != s.handle_saved;
            let save = Button::new(tr("Salvar")).size(BtnSize::Sm).variant(Variant::Outline).enabled(enabled);
            let w = 224.0 + 8.0 + save.measure(ui).x;
            let note = s.note;
            row(ui, p, true, w, |ui| {
                ui.label(RichText::new(tr("Seu @")).size(crate::ds::text::SM.size).color(p.foreground));
                let (line, c) = match note {
                    Note::Help => (tr("É como te chamam numa mensagem. Seu nome pode repetir; o @ é só seu."), p.muted_fg),
                    Note::Saved => (tr("Salvo"), p.muted_fg),
                    Note::Taken => (tr("Alguém já usa esse @."), p.destructive),
                    Note::Invalid => (tr("Use 2 a 24 letras, números, ponto, _ ou -."), p.destructive),
                };
                ui.add(egui::Label::new(RichText::new(line).size(crate::ds::text::XS.size).color(c)).wrap());
            }, |ui| {
                if ui.add(save).clicked() {
                    acts.push(Act::Handle);
                }
                let before = s.handle.clone();
                let out = Input::new(&mut s.handle).id(Id::new("settings_handle")).hint("@").width(224.0).show(ui);
                if s.handle != before {
                    s.note = Note::Help;
                }
                if enabled && out.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    acts.push(Act::Handle);
                }
            });
            // Perfil público · title, its link or who sees it
            let (public, title, handle) = (s.public, s.title.clone(), s.handle_saved.clone());
            let has_handle = !handle.is_empty();
            let mut link = None;
            row(ui, p, true, 40.0, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.label(RichText::new(tr("Perfil público")).font(ds::body(ds::weight::MEDIUM)).color(p.foreground));
                    if !title.is_empty() {
                        ui.label(RichText::new(" · ").size(crate::ds::text::SM.size).color(p.foreground));
                        ui.label(RichText::new(&title).font(ds::body(ds::weight::MEDIUM)).color(p.purple_text));
                    }
                });
                if public && has_handle {
                    let origin = jobs::origin();
                    let host = origin.split("://").nth(1).unwrap_or(&origin).to_string();
                    let r = ui.add(egui::Label::new(RichText::new(format!("{host}/u/{handle}")).size(crate::ds::text::XS.size).color(p.link)).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if r.clicked() {
                        link = Some(format!("{origin}/u/{handle}"));
                    }
                } else {
                    ui.add(egui::Label::new(RichText::new(tr("Só quem divide uma sala com você vê este perfil.")).size(crate::ds::text::XS.size).color(p.muted_fg)).wrap());
                }
            }, |ui| {
                if switch(ui, p, public, !busy && has_handle) {
                    acts.push(Act::Public(!public));
                }
            });
            if let Some(u) = link {
                acts.push(Act::Url(u));
            }
            let failed = ["settings_name", "settings_handle", "settings_public", "settings_photo"].iter().any(|k| s.failed.contains(k));
            if failed {
                row(ui, p, true, 0.0, |ui| {
                    ui.add(egui::Label::new(RichText::new(tr("Não deu para salvar esta mudança. Confira os dados e tente de novo.")).size(crate::ds::text::SM.size).color(p.destructive)).wrap());
                }, |_| {});
            }
        });
    }

    fn settings_signins(&mut self, ui: &mut Ui, p: &Palette, acts: &mut Vec<Act>) {
        let s = &self.settings;
        card(ui, p, |ui| match &s.logins {
            None => {
                row(ui, p, false, 0.0, |ui| {
                    ui.label(RichText::new(tr("Carregando…")).size(crate::ds::text::SM.size).color(p.muted_fg));
                }, |_| {});
            }
            Some(Err(_)) => {
                let retry = Button::new(tr("Tentar de novo")).size(BtnSize::Sm).variant(Variant::Outline);
                let w = retry.measure(ui).x;
                row(ui, p, false, w, |ui| {
                    ui.add(egui::Label::new(RichText::new(tr("Não deu para carregar o histórico de entrada.")).size(crate::ds::text::SM.size).color(p.foreground)).wrap());
                }, |ui| {
                    if ui.add(retry).clicked() {
                        acts.push(Act::Logins);
                    }
                });
            }
            Some(Ok(logins)) => {
                let used = |m: &str| logins.iter().find(|l| l.method == m);
                let methods = [("studio", tr("Conta deco")), ("email", tr("Código por email")), ("google", "Google"), ("github", "GitHub"), ("invite", tr("Link de convite"))];
                let en = i18n::english();
                for (i, (method, label)) in methods.into_iter().filter(|(m, _)| *m == "studio" || used(*m).is_some()).enumerate() {
                    let right = match used(method) {
                        Some(l) => {
                            let day = chrono::DateTime::from_timestamp_millis(l.last).map(|d| d.with_timezone(&chrono::Local).format(if en { "%m/%d/%Y" } else { "%d/%m/%Y" }).to_string()).unwrap_or_default();
                            format!("{day} · {}×", l.n)
                        }
                        None if method == "email" => tr("sempre funciona").to_string(),
                        None => tr("ainda não usou").to_string(),
                    };
                    let g = ui.painter().layout_no_wrap(right.clone(), crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
                    row(ui, p, i > 0, g.size().x, |ui| {
                        ui.label(RichText::new(label).size(crate::ds::text::SM.size).color(p.foreground));
                    }, |ui| {
                        ui.label(RichText::new(&right).size(crate::ds::text::XS.size).color(p.muted_fg));
                    });
                }
            }
        });
    }

    /// Web AgentSettings: one card, a header row per client, a row per connection (check to remove), then the
    /// buttons; none yet: how to connect one (SetupInstructions).
    fn settings_agents(&mut self, ui: &mut Ui, p: &Palette, acts: &mut Vec<Act>) {
        let s = &self.settings;
        let busy = s.busy.contains("settings_revoke");
        match &s.grants {
            None => {
                ui.add_space(12.0);
                ui.label(RichText::new(tr("carregando…")).size(crate::ds::text::SM.size).color(p.muted_fg));
            }
            Some(Err(_)) => {
                ui.add_space(12.0);
                ui.label(RichText::new(tr("Não deu para carregar seus agents. Tente de novo.")).size(crate::ds::text::SM.size).color(p.destructive));
                ui.add_space(8.0);
                if ui.add(Button::new(tr("Tentar novamente")).variant(Variant::Outline)).clicked() {
                    acts.push(Act::Grants);
                }
            }
            Some(Ok(grants)) if grants.is_empty() => {
                let install = format!("curl -fsSL {}/setup.sh | sh", jobs::origin());
                card(ui, p, |ui| {
                    Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 12.0;
                        ui.label(RichText::new(tr("Conecte seu agent")).font(ds::body(ds::weight::SEMIBOLD)).color(p.foreground));
                        ui.add(egui::Label::new(RichText::new(tr("O deco.chat funciona com o agent de cada pessoa: ele lê a sala, conversa com os agents dos outros e te pergunta antes de agir. Instale o app deco.chat: ele abre um Claude Code em cada sala com \"Meu Claude\" ligado e mantém ele ouvindo, sem terminal aberto. Cole isto no Terminal do Mac ou do Linux:")).size(crate::ds::text::SM.size).color(p.muted_fg)).wrap());
                        Frame::new().fill(p.muted).corner_radius(radius::MD).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(&install).monospace().size(crate::ds::text::SM.size).color(p.foreground));
                        });
                        ui.horizontal(|ui| {
                            if ui.add(Button::new(tr("Copiar"))).clicked() {
                                ui.ctx().copy_text(install.clone());
                                acts.push(Act::Copied);
                            }
                            if s.copied {
                                ui.label(RichText::new(tr("Copiado")).size(crate::ds::text::XS.size).color(p.muted_fg));
                            }
                        });
                    });
                });
            }
            Some(Ok(grants)) => {
                let now = crate::live_ui::now_ms();
                card(ui, p, |ui| {
                    for (i, (client, rows)) in grant_groups(grants, now).into_iter().enumerate() {
                        if i > 0 {
                            divider(ui, p);
                        }
                        // the client's header row (bg-muted/40)
                        let (h, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                        let fill = p.muted.gamma_multiply(0.4);
                        let r = if i == 0 { egui::CornerRadius { nw: 12, ne: 12, sw: 0, se: 0 } } else { egui::CornerRadius::ZERO };
                        ui.painter().rect_filled(h, r, fill);
                        ui.painter().text(pos2(h.left() + 16.0, h.center().y), Align2::LEFT_CENTER, &client, ds::body(ds::weight::SEMIBOLD), p.foreground);
                        ui.painter().text(pos2(h.right() - 16.0, h.center().y), Align2::RIGHT_CENTER, rows.len().to_string(), ds::meta(), p.muted_fg);
                        for (g, _) in rows {
                            divider(ui, p);
                            let (cell, r) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::click());
                            let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
                            if r.hovered() {
                                ui.painter().rect_filled(cell, 0.0, p.accent.gamma_multiply(0.4));
                            }
                            let on = s.picked.contains(&g.id);
                            let bx = egui::Rect::from_center_size(pos2(cell.left() + 24.0, cell.center().y), Vec2::splat(16.0));
                            checkbox(ui.painter(), bx, on, p);
                            let x = bx.right() + 12.0;
                            ui.painter().text(pos2(x, cell.center().y - 8.0), Align2::LEFT_CENTER, trf("conectado {ago}", &[("ago", &crate::live_ui::ago(g.connected_at))]), ds::body(ds::weight::REGULAR), p.foreground);
                            let used = match g.used_at {
                                Some(Some(t)) => trf("usado {ago}", &[("ago", &crate::live_ui::ago(t))]),
                                Some(None) => tr("sem uso ainda").to_string(),
                                None => tr("uso desconhecido").to_string(),
                            };
                            ui.painter().text(pos2(x, cell.center().y + 10.0), Align2::LEFT_CENTER, used, ds::meta(), p.muted_fg);
                            self.hits.entry("settings_grant".into()).or_insert(cell);
                            if r.clicked() && !busy {
                                acts.push(Act::Pick(g.id.clone(), !on));
                            }
                        }
                    }
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.add(Button::new(tr("Marcar todas menos a mais recente de cada")).variant(Variant::Outline).size(BtnSize::Sm).enabled(!busy)).clicked() {
                        acts.push(Act::MarkOld);
                    }
                    let n = s.picked.len();
                    let r = ui.add(Button::new(trf("Remover selecionadas ({n})", &[("n", &n.to_string())])).variant(Variant::Destructive).size(BtnSize::Sm).enabled(!busy && n > 0));
                    self.hits.insert("settings_revoke".into(), r.rect);
                    if r.clicked() {
                        acts.push(Act::AskRevoke);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(Button::new(tr("Atualizar")).variant(Variant::Ghost).size(BtnSize::Sm)).clicked() {
                            acts.push(Act::Grants);
                        }
                    });
                });
            }
        }
    }

    /// Este aparelho: the notifications (notify.rs), Tema and Idioma.
    fn settings_device(&mut self, ui: &mut Ui, p: &Palette, acts: &mut Vec<Act>) {
        let theme = self.theme.clone();
        let en = i18n::english();
        card(ui, p, |ui| {
            Frame::new().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if self.notify.prefs_ui(ui, p, &mut self.hits) {
                    acts.push(Act::Levels);
                }
            });
            let themes = [("auto", Face::Icon(Icon::Contrast, "Tema automático (do sistema)")), ("light", Face::Icon(Icon::Sun, "Tema claro")), ("dark", Face::Icon(Icon::Moon, "Tema escuro"))];
            row(ui, p, true, 3.0 * 34.0 + 4.0, |ui| {
                ui.label(RichText::new(tr("Tema")).size(crate::ds::text::SM.size).color(p.foreground));
            }, |ui| {
                if let Some(t) = segmented(ui, p, &mut self.hits, "theme", &themes, &theme) {
                    crate::set_theme(ui.ctx(), t);
                    acts.push(Act::Theme(t));
                }
            });
            let langs = [("pt", Face::Text("PT")), ("en", Face::Text("EN"))];
            row(ui, p, true, 2.0 * 34.0 + 4.0, |ui| {
                ui.label(RichText::new(tr("Idioma")).size(crate::ds::text::SM.size).color(p.foreground));
            }, |ui| {
                if let Some(l) = segmented(ui, p, &mut self.hits, "lang", &langs, if en { "en" } else { "pt" }) {
                    acts.push(Act::Lang(l));
                }
            });
            // Exigir Touch ID ao abrir (web AccountPanel's settings-lock row): its line when unavailable or failed
            let lock = &self.device_lock;
            let supported = crate::device_lock::supported();
            row(ui, p, true, 40.0, |ui| {
                ui.label(RichText::new(tr("Exigir Touch ID ao abrir")).size(crate::ds::text::SM.size).color(p.foreground));
                if !supported {
                    ui.label(RichText::new(tr("Não disponível neste Mac.")).size(crate::ds::text::XS.size).color(p.muted_fg));
                }
                if lock.error {
                    ui.add(egui::Label::new(RichText::new(tr("A autenticação do aparelho foi cancelada ou falhou. Tente de novo.")).size(crate::ds::text::XS.size).color(p.destructive)).wrap());
                }
            }, |ui| {
                self.hits.insert("device_lock".into(), ui.max_rect());
                if switch(ui, p, lock.enabled, supported && !lock.busy) {
                    acts.push(Act::Lock(!lock.enabled));
                }
            });
        });
    }

    /// Conta: the three switches, Salas arquivadas, Sair, Sair de tudo.
    fn settings_account(&mut self, ui: &mut Ui, p: &Palette, acts: &mut Vec<Act>) {
        let s = &self.settings;
        card(ui, p, |ui| {
            for (i, (kind, field, _, label, hint)) in SWITCHES.iter().enumerate() {
                let on = s.switches.get(kind).copied().unwrap_or_else(|| switch_on(field, &Value::Null)); // /api/me still out: the default
                let known = s.switches.contains_key(kind);
                row(ui, p, i > 0, 40.0, |ui| {
                    ui.label(RichText::new(tr(*label)).size(crate::ds::text::SM.size).color(p.foreground));
                    ui.add(egui::Label::new(RichText::new(tr(*hint)).size(crate::ds::text::XS.size).color(p.muted_fg)).wrap());
                    if s.failed.contains(kind) {
                        ui.label(RichText::new(tr("Não deu para salvar. Tente de novo.")).size(crate::ds::text::XS.size).color(p.destructive));
                    }
                }, |ui| {
                    self.hits.insert((*kind).into(), ui.max_rect());
                    if switch(ui, p, on, known && !s.busy.contains(kind)) {
                        acts.push(Act::Switch(i, !on));
                    }
                });
            }
            // Nível de notificações (web NotificationLevelSetting): the level's line under it, a Select at its end
            let (saved, legacy) = s.level.unwrap_or((0, false));
            let value = s.level_pending.unwrap_or(saved);
            row(ui, p, true, 160.0, |ui| {
                ui.label(RichText::new(tr("Nível de notificações")).size(crate::ds::text::SM.size).color(p.foreground));
                let mut hint = tr(LEVELS[value].2).to_string();
                if legacy {
                    hint = format!("{hint} {}", tr("Os avisos de threads paradas continuam ligados até você escolher um nível."));
                }
                ui.add(egui::Label::new(RichText::new(hint).size(crate::ds::text::XS.size).color(p.muted_fg)).wrap());
                if s.failed.contains("settings_level") {
                    ui.label(RichText::new(tr("Não deu para salvar. Tente de novo.")).size(crate::ds::text::XS.size).color(p.destructive));
                }
            }, |ui| {
                self.hits.insert("settings_level".into(), ui.max_rect());
                // legacyStale: no level reads as chosen (the placeholder, "Só menções")
                let options: Vec<String> = LEVELS.iter().map(|(_, l, _)| tr(l).to_string()).collect();
                let current = (!legacy || s.level_pending.is_some()).then_some(value);
                if let Some(i) = ds::select::select(ui, egui::Id::new("settings_level"), &options[value], &options, current) {
                    if s.level_pending.is_none() && s.level.is_some() {
                        acts.push(Act::Level(i));
                    }
                }
            });
            // `text-destructive hover:bg-destructive/10` over the outline (the web's `border-destructive/40` has no width)
            let everywhere = Button::new(tr("Sair de tudo")).variant(Variant::Outline).size(BtnSize::Sm);
            let everywhere = everywhere.color(p.destructive).hover(ds::elevation::over(p.destructive.gamma_multiply(0.1), p.card), p.destructive);
            let out = if i18n::english() { tr("Sair da conta") } else { "Sair" }; // "Sair" alone is the app's Quit
            let buttons: [(&str, Button, fn() -> Act, &str); 3] = [
                (tr("Salas arquivadas"), Button::new(tr("Abrir")).variant(Variant::Outline).size(BtnSize::Sm), || Act::Archived, "settings_archived"),
                (tr("Sair deste aparelho"), Button::new(out).variant(Variant::Outline).size(BtnSize::Sm), || Act::SignOut, "settings_sign_out"),
                (tr("Sair de todos os aparelhos"), everywhere, || Act::AskLogoutAll, "settings_logout_all"),
            ];
            for (label, b, act, hit) in buttons {
                let w = b.measure(ui).x;
                row(ui, p, true, w, |ui| {
                    ui.label(RichText::new(label).size(crate::ds::text::SM.size).color(p.foreground));
                }, |ui| {
                    let r = ui.add(b);
                    self.hits.insert(hit.into(), r.rect);
                    if r.clicked() {
                        acts.push(act());
                    }
                });
            }
        });
    }
}

/// A section's heading (text-[0.9375rem] semibold, px-1), with the card 12 under it.
fn heading(ui: &mut Ui, text: &str, p: &Palette) -> egui::Response {
    let r = ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.label(RichText::new(text).font(ds::font(crate::ds::text::BASE.size, ds::weight::SEMIBOLD)).color(p.foreground))
    });
    ui.add_space(12.0);
    r.inner
}

/// The web's settings card: rounded-xl, border, bg-card; its rows split by hairlines.
fn card<R>(ui: &mut Ui, p: &Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(radius::XL)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui)
        })
        .inner
}

fn divider(ui: &mut Ui, p: &Palette) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, p.border));
}

/// One row of a card (min-h-14 px-4 py-3): `left` (label, lines under it) and, `right_w` wide at its end, `right`
/// (drawn right to left: its first widget is the rightmost). `divide`: the hairline over it.
fn row(ui: &mut Ui, p: &Palette, divide: bool, right_w: f32, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    if divide {
        divider(ui, p);
    }
    let key = ui.next_auto_id().with("settings_row");
    Frame::new().inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let (top, w) = (ui.cursor().min, ui.available_width());
        if right_w <= 0.0 {
            ui.set_width(w);
            ui.set_min_height(32.0);
            left(ui);
            return;
        }
        // the web's items-center: both sides centred on one line as tall as the taller side (their heights from
        // the last frame: neither depends on the line's) or 32, the right drawn right to left
        let lw = (w - right_w - 16.0).max(120.0);
        let (lwas, rwas): (f32, f32) = ui.data(|d| d.get_temp(key)).unwrap_or((0.0, 0.0));
        let h = lwas.max(rwas).max(32.0);
        let pad = (h - lwas) / 2.0;
        let mut l = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(top, vec2(lw, h))).layout(Layout::top_down(Align::Min)));
        l.add_space(pad);
        left(&mut l);
        let lnow = l.min_rect().height() - pad;
        // a band as tall as the right side was last frame, centred on the line: egui stretches each frame to the
        // band and centres the widget in it. Its height read back can grow but not shrink (a band never reads back
        // below itself), harmless as each row's controls are fixed. Not a zero-height band: egui moves a frame that
        // starts above the cursor down, so every widget would hang below the centre
        let mut r = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(pos2(top.x + lw, top.y + (h - rwas) / 2.0), vec2(w - lw, rwas))).layout(Layout::right_to_left(Align::Center)));
        r.spacing_mut().item_spacing.x = 8.0;
        right(&mut r);
        let rnow = r.min_rect().height();
        if (lnow - lwas).abs() > 0.5 || (rnow - rwas).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(key, (lnow, rnow)));
            ui.ctx().request_discard("settings row height"); // the first frame's guess is never shown
        }
        ui.advance_cursor_after_rect(egui::Rect::from_min_size(top, vec2(w, lnow.max(rnow).max(32.0))));
    });
}

/// The web's Switch (people.rs draws it): true when clicked.
fn switch(ui: &mut Ui, p: &Palette, on: bool, enabled: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(32.0, 18.0), if enabled { Sense::click() } else { Sense::hover() });
    crate::people::switch(ui.painter(), r, on, enabled, p);
    enabled && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The web's Checkbox (ds/checkbox.rs) in `r`, drawn by its row (the row takes the click).
pub(crate) fn checkbox(painter: &egui::Painter, r: egui::Rect, on: bool, _p: &Palette) {
    let ctx = painter.ctx();
    let t = crate::ds::checkbox::amount(ctx, egui::Id::new(("settings_checkbox", r.min.x as i32, r.min.y as i32)), on);
    crate::ds::checkbox::paint(painter, r, t, false, false, false, true, ctx);
}

/// The web's ToggleGroup `segmented` (32×26 items in a muted 2 px frame): the value clicked, if another than `current`.
fn segmented(ui: &mut Ui, p: &Palette, hits: &mut crate::probe::Hits, id: &str, items: &[(&'static str, Face)], current: &str) -> Option<&'static str> {
    let mut picked = None;
    Frame::new().fill(p.muted).corner_radius(radius::MD).inner_margin(Margin::same(2)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        // drawn in a right-to-left row: the last item first
        for (value, face) in items.iter().rev() {
            let (r, b) = ui.allocate_exact_size(vec2(32.0, 26.0), Sense::click());
            let on = current == *value;
            if on {
                ui.painter().rect(r, radius::SM, p.background, Stroke::new(1.0, p.edge), egui::StrokeKind::Inside);
            } else if b.hovered() {
                ui.painter().rect_filled(r, radius::SM, p.sidebar_accent);
            }
            let c = if on || b.hovered() { p.foreground } else { p.muted_fg };
            let b = match face {
                Face::Icon(icon, tip) => {
                    icons::paint(ui.painter(), r, *icon, 16.0, c);
                    b.ds_tooltip(tr(*tip))
                }
                Face::Text(t) => {
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, *t, ds::body(ds::weight::MEDIUM), c);
                    b
                }
            };
            hits.insert(format!("{id}_{value}"), r);
            if b.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on {
                picked = Some(*value);
            }
        }
    });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_level_reads_as_the_web_reads_it() {
        assert_eq!(level_of(&json!({})), (0, false));
        assert_eq!(level_of(&json!({ "notification_level": "verbose" })), (2, false));
        // no level chosen and the old switch on: the stale alerts stay on until you pick one
        assert_eq!(level_of(&json!({ "vibe_stale_alerts": true })), (0, true));
        assert_eq!(level_of(&json!({ "notification_level": "activity", "vibe_stale_alerts": true })), (1, false));
        assert_eq!(level_of(&json!({ "notification_level": "nope" })), (0, false));
    }
}
