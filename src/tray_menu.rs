//! The menu bar menu built here, not by the CLI (on by default; `DECO_TRAY_MENU=0` is the escape hatch: the CLI's
//! `watch --menu` draws it as before). The same items and update states as decocms/chat cli/deco-chat.ts `menuCore`, as `tray::Item`s, so the panel
//! (panel.rs), Linux's text menu and the sidebar's "Nova versão" row take it as they took the core's:
//! - the account (the person's: the window's login), the version (`deco.chat X`), both information only;
//! - "Entrar no deco.chat…" while the CLI has no session (the agents' login: tray.rs runs the bundled `deco-chat login`);
//! - the update line: Procurar atualizações → Procurando atualizações… → Instalar atualização · deco.chat X / Atualizado
//!   (30 s, then Procurar again) / Não deu para procurar atualizações. Tentar de novo; then, where the app stages updates
//!   (updater.rs): Baixando atualização… N% → Verificando atualização… → Pronto · Reiniciar agora · deco.chat X →
//!   Reiniciando… (or Não deu para baixar a atualização. Tentar de novo); where it can't (setup.sh, app_update.rs):
//!   Instalando atualização…; A instalação do app parou. Tentar de novo; Reabrir para concluir a atualização · deco.chat X
//!   (macOS: a newer app on disk);
//! - Abrir o deco.chat, then "Sair da conta" (the person's logout) with a person session, then Sair.
//! No CLI steps (decisions of Dec 2026): on macOS the app's binary is the CLI; on Linux the person's npm CLI is theirs.
//! Pure: tray.rs feeds it reads and clicks and does the work (app_update.rs).

use crate::i18n::tr;
use crate::tray::Item;
use std::time::{Duration, Instant};

/// "Atualizado" stays this long, then the line is "Procurar atualizações" again (Gimenes #5958).
pub const REST: Duration = Duration::from_secs(30);
/// A check without a click: at start and every hour (Dex, Dec 2026; it only lights "Instalar atualização").
pub const QUIET_EVERY: Duration = Duration::from_secs(3600);
/// setup.sh started and no new app replaced this one by then: check again.
pub const RECHECK_AFTER: Duration = Duration::from_secs(5 * 60);

/// The menu is built here unless `DECO_TRAY_MENU=0` (the escape hatch: the CLI's menu, as before).
pub fn enabled() -> bool {
    enabled_by(std::env::var("DECO_TRAY_MENU").ok().as_deref())
}

fn enabled_by(v: Option<&str>) -> bool {
    v.is_none_or(|v| v.trim() != "0")
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    /// No newest version read (offline, or the server could not tell): never "Atualizado".
    Unknown,
    /// setup.sh ended before it replaced this app (or did not start).
    Stopped,
    /// The staged download failed (network, checksum, a damaged app): nothing changed.
    Download,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    Idle,
    Checking,
    /// A check answered (or the quiet one found a newer version, or this app was just updated).
    Checked,
    /// setup.sh runs (no place to stage here).
    Updating,
    /// The new version downloads beside this app (updater.rs), `Menu::got` of `Menu::total` bytes.
    Downloading,
    /// Staged: "Pronto · Reiniciar agora" (applied on the click, or on the next quit).
    Staged,
    /// Restarting into the staged version.
    Applying,
    Failed(Why),
}

/// What the foot's card and the panel draw for the update (main.rs `update_card`), from the menu's state.
#[derive(Clone, Debug, PartialEq)]
pub enum View {
    /// A newer version: "Nova versão" with "Atualizar" (`id`: the item it sends), and what is new in it (`notes`:
    /// updater.rs `notes_between`, behind the card's "O que há de novo"; empty: the version in its place).
    /// `version`: the newer one ("" when not known: the core's menu), under the dialog's title.
    Offer { id: String, version: String, notes: Vec<crate::updater::Item> },
    /// Downloading: `frac` of it (None while the size is unknown), `verifying` once all of it is here.
    /// `notes`: what is new in it, as `Offer`'s (the card keeps "O que há de novo").
    Downloading { version: String, frac: Option<f32>, got: u64, total: u64, verifying: bool, notes: Vec<crate::updater::Item> },
    /// "Pronto · Reiniciar agora", `later` once "Depois" was clicked (the foot's card steps aside; the menu keeps it).
    Ready { version: String, later: bool, notes: Vec<crate::updater::Item> },
    Applying,
    /// The download failed: "Tentar de novo".
    Failed,
}

/// Who is signed in: the person (the window's session, /api/me) and the CLI (the agents' session.json).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Who {
    pub person: Option<String>,
    pub cli: Option<String>,
    /// The CLI's login was refused (its agents are off): "Reconectar".
    pub relogin: Relogin,
    /// This computer's CLI never had a session (no `session.json`): a first run, not an expired login. Its words say
    /// "Conecte", not "desconectados… expirou" (onboarding paper cut 1).
    pub first: bool,
}

/// The agents' login line and its action: a first run's ("Conecte seus agents a este computador", "Conectar") or a
/// refused login's ("Os agents desta máquina estão desconectados", "Reconectar").
pub fn relogin_words(first: bool) -> (&'static str, &'static str) {
    if first {
        (tr("Conecte seus agents a este computador"), tr("Conectar"))
    } else {
        (tr("Os agents desta máquina estão desconectados"), tr("Reconectar"))
    }
}

/// The agents' login, refused by the server (the grant revoked): the person's window still works, every agent of this
/// computer is off until `deco-chat login` runs again.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Relogin {
    #[default]
    Fine,
    /// "Os agents desta máquina estão desconectados · Reconectar".
    Needed,
    /// The bundled `deco-chat login` runs (it opens the browser itself): "Abrindo o navegador…".
    Opening,
    /// It ended without a session: the error line, and "Reconectar" again.
    Failed,
}

/// The CLI's own words when its login is gone (an older CLI writes no needs-login.json): a refused refresh, no
/// session, an expired one.
pub fn refused(out: &str) -> bool {
    let o = out.to_ascii_lowercase();
    ["could not refresh the session", "not logged in", "session expired"].iter().any(|m| o.contains(m))
}

/// The agents need a new login: the CLI's marker (`needs-login.json`) is there, or a failed call of the CLI said so.
pub fn needs_login(marker: bool, failed_call: Option<&str>) -> bool {
    marker || failed_call.is_some_and(refused)
}

pub struct Menu {
    /// The version that runs.
    pub app: String,
    /// The newest version read ("" before a read answered).
    pub latest: String,
    pub line: Line,
    /// macOS: a newer version of this app on disk ("Reabrir…"), else "".
    pub on_disk: String,
    rest_at: Option<Instant>,
    /// Checks a click started: a quiet result older than one is dropped.
    scans: u64,
    /// The download's bytes so far and in all (0: unknown).
    pub got: u64,
    pub total: u64,
    /// The download is all here: its sum and the app are being checked.
    pub verifying: bool,
    /// The version staged ("" while none).
    pub staged: String,
    /// "Depois" was clicked on the ready card.
    pub later: bool,
    /// What is new, release by release (the feed's `notes`, updater.rs), for the card's bullets.
    pub notes: Vec<crate::updater::Note>,
}

fn item(id: &str, label: impl Into<String>) -> Item {
    Item { id: id.into(), label: label.into(), checked: None, enabled: None, sep: false }
}

fn off(id: &str, label: impl Into<String>) -> Item {
    Item { enabled: Some(false), ..item(id, label) }
}

fn sep() -> Item {
    Item { sep: true, ..item("", "") }
}

impl Menu {
    pub fn new(app: &str) -> Menu {
        Menu {
            app: app.into(),
            latest: String::new(),
            line: Line::Idle,
            on_disk: String::new(),
            rest_at: None,
            scans: 0,
            got: 0,
            total: 0,
            verifying: false,
            staged: String::new(),
            later: false,
            notes: Vec::new(),
        }
    }

    /// A newer release than this app was read.
    pub fn behind(&self) -> bool {
        !self.latest.is_empty() && crate::app_update::newer(&self.latest, &self.app)
    }

    fn idle(&self) -> bool {
        matches!(self.line, Line::Idle | Line::Checked)
    }

    /// The icon is lit while this computer's agents are connected (the CLI has a session), as before.
    pub fn icon_on(who: &Who) -> bool {
        who.cli.is_some() && who.relogin == Relogin::Fine
    }

    /// The update line in its state.
    pub fn update_line(&self) -> Item {
        match self.line {
            Line::Downloading if self.verifying => return off("update", tr("Verificando atualização…")),
            Line::Downloading => {
                let pct = self.frac().map(|f| format!(" {}%", (f * 20.0).floor() as u32 * 5)).unwrap_or_default();
                return off("update", format!("{}{pct}", tr("Baixando atualização…")));
            }
            Line::Staged => return item("restart", format!("{} · deco.chat {}", tr("Pronto · Reiniciar agora"), self.staged)),
            Line::Applying => return off("restart", tr("Reiniciando…")),
            Line::Failed(Why::Download) => return item("update", format!("{}. {}", tr("Não deu para baixar a atualização"), tr("Tentar de novo"))),
            _ => {}
        }
        if !self.on_disk.is_empty() && self.line != Line::Updating {
            return item("relaunch", format!("{} · deco.chat {}", tr("Reabrir para concluir a atualização"), self.on_disk));
        }
        match self.line {
            Line::Updating => off("update", tr("Instalando atualização…")),
            Line::Checking => off("check", tr("Procurando atualizações…")),
            Line::Failed(Why::Unknown) => item("check", format!("{}. {}", tr("Não deu para procurar atualizações"), tr("Tentar de novo"))),
            Line::Failed(Why::Stopped) => item("update", format!("{}. {}", tr("A instalação do app parou"), tr("Tentar de novo"))),
            Line::Downloading | Line::Staged | Line::Applying | Line::Failed(Why::Download) => unreachable!("drawn above"),
            Line::Checked if self.behind() => item("update", format!("{} · deco.chat {}", tr("Instalar atualização"), self.latest)),
            Line::Checked => off("check", tr("Atualizado")),
            Line::Idle => item("check", tr("Procurar atualizações")),
        }
    }

    /// The whole menu (without "Abrir no navegador": tray.rs `with_browser` adds it after open, as for the core's).
    pub fn items(&self, who: &Who) -> Vec<Item> {
        let mut m = vec![];
        if let Some(p) = &who.person {
            m.push(off("who", p.as_str()));
        }
        m.push(off("version", format!("deco.chat {}", self.app)));
        m.push(sep());
        match who.relogin {
            Relogin::Fine if who.cli.is_none() => m.push(item("login", tr("Entrar no deco.chat…"))),
            Relogin::Fine => {}
            r => {
                let (line, action) = relogin_words(who.first);
                m.push(off("relogin_line", line));
                if r == Relogin::Failed {
                    m.push(off("relogin_error", if who.first { tr("Não deu para conectar") } else { tr("Não deu para reconectar") }));
                }
                m.push(if r == Relogin::Opening { off("login", tr("Abrindo o navegador…")) } else { item("login", action) });
                m.push(sep());
            }
        }
        m.push(self.update_line());
        m.push(item(crate::tray::OPEN, tr("Abrir o deco.chat")));
        m.push(sep());
        if who.person.is_some() {
            m.push(item("logout", tr("Sair da conta")));
        }
        m.push(item("quit", tr("Sair")));
        m
    }

    /// A click on "Procurar atualizações" (or "Tentar de novo" after a failed read): true = read the feed now (then
    /// `checked`).
    pub fn click_check(&mut self) -> bool {
        if self.line == Line::Checking {
            return false;
        }
        self.line = Line::Checking;
        self.rest_at = None;
        self.scans += 1;
        true
    }

    /// A click's read answered: the newest version, or None (offline, or the server could not tell).
    pub fn checked(&mut self, latest: Option<String>, now: Instant) {
        if self.line != Line::Checking {
            return; // an install started meanwhile: its line stays
        }
        let Some(v) = latest.filter(|v| !v.is_empty()) else {
            self.line = Line::Failed(Why::Unknown);
            return;
        };
        self.latest = v;
        self.line = Line::Checked;
        // up to date: back to "Procurar atualizações" soon; an install line stays until clicked
        self.rest_at = (!self.behind()).then_some(now + REST);
    }

    /// A check without a click may start: the scans counter to hand back to `quiet`, or None (a click's check, an
    /// update or a stopped install is on: left alone). After a failed read ("Não deu para ler…") it still runs, so a
    /// network blip at start doesn't hide updates until the next click. With a version staged (its card put off with
    /// "Depois", or waiting for the next quit) it runs too: a newer release than the staged one is offered again.
    pub fn quiet_start(&self) -> Option<u64> {
        self.quiet_ok().then_some(self.scans)
    }

    fn quiet_ok(&self) -> bool {
        self.idle() || matches!(self.line, Line::Failed(Why::Unknown) | Line::Staged)
    }

    /// The check without a click answered. It only lights "Instalar atualização"; a read that failed changes nothing.
    pub fn quiet(&mut self, seen: u64, latest: Option<String>, now: Instant) {
        if !self.quiet_ok() || self.scans != seen {
            return; // a click's check or an update ran meanwhile: its reads are newer
        }
        let read = latest.filter(|v| !v.is_empty());
        if self.line == Line::Staged {
            // a release newer than the staged one: offer it ("Nova versão"), whatever "Depois" said about the staged
            // one; the same version (or an older read) leaves the staged line and its "Depois" alone
            if let Some(v) = read.filter(|v| crate::app_update::newer(v, &self.staged)) {
                self.latest = v;
                self.line = Line::Checked;
                self.later = false;
                self.rest_at = None;
            }
            return;
        }
        let failed = self.line == Line::Failed(Why::Unknown);
        if read.is_none() && failed {
            return; // still no answer: the retry line stays
        }
        if let Some(v) = read {
            self.latest = v;
        }
        if !self.behind() {
            if failed {
                self.line = Line::Idle; // read now: the failure is over
            } else if self.line == Line::Checked {
                self.rest_at = Some(now + REST);
            }
            return;
        }
        self.line = Line::Checked;
        self.rest_at = None;
    }

    /// A click on "Instalar atualização" (or "Tentar de novo" after it stopped): the version to install, or None.
    pub fn click_update(&mut self) -> Option<String> {
        if self.line == Line::Updating || !self.behind() {
            return None;
        }
        self.line = Line::Updating;
        self.rest_at = None;
        Some(self.latest.clone())
    }

    /// setup.sh ended (or did not start): it stopped before it replaced this app.
    pub fn setup_ended(&mut self) {
        self.line = Line::Failed(Why::Stopped);
    }

    /// The download page opened (Windows, a .deb): the install line stays, as the CLI's did.
    pub fn page_opened(&mut self) {
        self.line = Line::Checked;
        self.rest_at = None;
    }

    /// `app-updated.json` from the update that started this app: "Atualizado" for 30 s when it names this version and
    /// is recent.
    pub fn updated(&mut self, to: &str, at_ms: u64, now_ms: u64, now: Instant) {
        if to == self.app && now_ms.saturating_sub(at_ms) < crate::app_update::UPDATED_FRESH_MS {
            self.latest = to.into();
            self.line = Line::Checked;
            self.rest_at = Some(now + REST);
        }
    }

    /// The download's share, None while its size is unknown.
    pub fn frac(&self) -> Option<f32> {
        (self.total > 0).then(|| (self.got as f32 / self.total as f32).clamp(0.0, 1.0))
    }

    /// A click on "Instalar atualização" (or "Tentar de novo") where this app stages updates: the version to download,
    /// or None (nothing newer, or a download, a staged version or a restart is on).
    pub fn click_download(&mut self) -> Option<String> {
        if matches!(self.line, Line::Updating | Line::Downloading | Line::Staged | Line::Applying) || !self.behind() {
            return None;
        }
        self.line = Line::Downloading;
        (self.got, self.total, self.verifying, self.later) = (0, 0, false, false);
        self.rest_at = None;
        Some(self.latest.clone())
    }

    /// The download's progress.
    pub fn downloaded(&mut self, got: u64, total: u64) {
        if self.line == Line::Downloading {
            (self.got, self.total) = (got, total);
        }
    }

    /// All of it is here: checking.
    pub fn verifying(&mut self) {
        if self.line == Line::Downloading {
            self.verifying = true;
        }
    }

    /// `version` is staged (now, or by an earlier run of this app): "Pronto · Reiniciar agora".
    pub fn ready(&mut self, version: &str) {
        if !crate::app_update::newer(version, &self.app) {
            return;
        }
        if self.staged != version {
            self.later = false; // "Depois" put off that version, not this one
        }
        self.staged = version.into();
        if !crate::app_update::newer(&self.latest, version) {
            self.latest = version.into();
        }
        self.line = Line::Staged;
        self.verifying = false;
        self.rest_at = None;
    }

    /// The download (or its checks) failed. A version staged before it is still there, whole (updater.rs `stage` only
    /// replaces it with a checked one): back to its "Pronto · Reiniciar agora" (the next quiet check offers the newer
    /// one again). Else nothing is staged: "Não deu para baixar · Tentar de novo".
    pub fn download_failed(&mut self) {
        if self.line == Line::Downloading {
            self.verifying = false;
            self.line = if self.has_staged() { Line::Staged } else { Line::Failed(Why::Download) };
        }
    }

    /// A version newer than this app is staged (from this run or an earlier one).
    fn has_staged(&self) -> bool {
        !self.staged.is_empty() && crate::app_update::newer(&self.staged, &self.app)
    }

    /// A normal quit may apply the staged version: it is the line's, or a newer one downloads over it (the staged one
    /// stays whole until the new one is checked, so it still goes in; the download ends with the app).
    pub fn apply_on_quit(&self) -> bool {
        self.line == Line::Staged || (self.line == Line::Downloading && self.has_staged())
    }

    /// "Reiniciar agora": the staged version to restart into, or None.
    pub fn click_restart(&mut self) -> Option<String> {
        if self.line != Line::Staged {
            return None;
        }
        self.line = Line::Applying;
        Some(self.staged.clone())
    }

    /// The restart could not start (the helper did not run): the ready line again.
    pub fn restart_failed(&mut self) {
        if self.line == Line::Applying {
            self.line = Line::Staged;
        }
    }

    /// "Depois": the foot's card steps aside; the version stays staged (applied on the next quit).
    pub fn click_later(&mut self) {
        if self.line == Line::Staged {
            self.later = true;
        }
    }

    /// What the foot's card and the panel draw for the update now, or None (nothing a click acts on, nothing going on).
    pub fn view(&self) -> Option<View> {
        match self.line {
            Line::Downloading => Some(View::Downloading { version: self.latest.clone(), frac: self.frac(), got: self.got, total: self.total, verifying: self.verifying, notes: self.notes_to(&self.latest) }),
            Line::Staged => Some(View::Ready { version: self.staged.clone(), later: self.later, notes: self.notes_to(&self.staged) }),
            Line::Applying => Some(View::Applying),
            Line::Failed(Why::Download) => Some(View::Failed),
            _ => crate::tray::update_item(std::slice::from_ref(&self.update_line()))
                .map(|i| View::Offer { id: i.id.clone(), version: self.latest.clone(), notes: if self.behind() { self.notes_to(&self.latest) } else { Vec::new() } }),
        }
    }

    /// The bullets of an update from this app to `to` (every version skipped counts), in the UI's language.
    fn notes_to(&self, to: &str) -> Vec<crate::updater::Item> {
        crate::updater::notes_between(&self.notes, &self.app, to, crate::i18n::english())
    }

    /// Time passes: "Atualizado" goes back to "Procurar atualizações".
    pub fn tick(&mut self, now: Instant) {
        if self.line == Line::Checked && self.rest_at.is_some_and(|t| now >= t) {
            self.line = Line::Idle;
            self.rest_at = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The app at 1.0.0 with 1.0.1 staged and its card put off with "Depois".
    fn put_off() -> Menu {
        let mut m = Menu::new("1.0.0");
        m.latest = "1.0.1".into();
        m.line = Line::Checked;
        assert_eq!(m.click_download().as_deref(), Some("1.0.1"));
        m.ready("1.0.1");
        m.click_later();
        assert_eq!(m.view(), Some(View::Ready { version: "1.0.1".into(), later: true, notes: vec![] }));
        m
    }

    #[test]
    fn a_put_off_version_stays_hidden_and_a_newer_one_is_offered_again() {
        let now = Instant::now();
        let mut m = put_off();
        // the hourly check still runs with a version staged
        let seen = m.quiet_start().expect("the quiet check runs after \"Depois\"");
        // the same version again: still put off
        m.quiet(seen, Some("1.0.1".into()), now);
        assert_eq!(m.view(), Some(View::Ready { version: "1.0.1".into(), later: true, notes: vec![] }));
        // a newer one: offered
        let seen = m.quiet_start().expect("the quiet check runs after \"Depois\"");
        m.quiet(seen, Some("1.0.2".into()), now);
        assert_eq!(m.view(), Some(View::Offer { id: "update".into(), version: "1.0.2".into(), notes: vec![] }));
        assert_eq!(m.click_download().as_deref(), Some("1.0.2"));
        // once it is staged its card shows ("Depois" was for 1.0.1)
        m.ready("1.0.2");
        assert_eq!(m.view(), Some(View::Ready { version: "1.0.2".into(), later: false, notes: vec![] }));
    }

    #[test]
    fn a_failed_read_leaves_the_staged_version_put_off() {
        let mut m = put_off();
        let seen = m.quiet_start().unwrap();
        m.quiet(seen, None, Instant::now());
        assert_eq!(m.view(), Some(View::Ready { version: "1.0.1".into(), later: true, notes: vec![] }));
    }

    #[test]
    fn many_versions_behind_offers_and_downloads_only_the_newest() {
        let now = Instant::now();
        let mut m = Menu::new("1.11.180");
        let seen = m.quiet_start().unwrap();
        m.quiet(seen, Some("1.11.192".into()), now);
        let line = m.update_line();
        assert!(line.id == "update" && line.label.ends_with(" · deco.chat 1.11.192"), "{line:?}");
        assert_eq!(m.click_download().as_deref(), Some("1.11.192"));
        // an older version staged by an earlier run: the newest is offered over it, not a step through it
        let mut m = Menu::new("1.11.180");
        m.ready("1.11.185");
        let seen = m.quiet_start().unwrap();
        m.quiet(seen, Some("1.11.192".into()), now);
        let line = m.update_line();
        assert!(line.id == "update" && line.label.ends_with(" · deco.chat 1.11.192"), "{line:?}");
        assert_eq!(m.click_download().as_deref(), Some("1.11.192"));
        m.ready("1.11.192");
        assert_eq!(m.click_restart().as_deref(), Some("1.11.192"));
    }

    /// 1.0.1 staged, put off; 1.0.2 found and its download started.
    fn newer_downloading() -> Menu {
        let mut m = put_off();
        let seen = m.quiet_start().unwrap();
        m.quiet(seen, Some("1.0.2".into()), Instant::now());
        assert_eq!(m.click_download().as_deref(), Some("1.0.2"));
        assert!(m.apply_on_quit(), "a quit while 1.0.2 downloads still applies the staged 1.0.1");
        m
    }

    #[test]
    fn a_newer_download_that_fails_leaves_the_staged_version_appliable() {
        let mut m = newer_downloading();
        m.download_failed();
        assert_eq!(m.view(), Some(View::Ready { version: "1.0.1".into(), later: false, notes: vec![] }));
        assert!(m.apply_on_quit());
        assert_eq!(m.click_restart().as_deref(), Some("1.0.1"));
    }

    #[test]
    fn a_newer_download_that_succeeds_replaces_the_staged_version() {
        let mut m = newer_downloading();
        m.ready("1.0.2");
        assert_eq!(m.click_restart().as_deref(), Some("1.0.2"));
    }

    #[test]
    fn a_failed_download_with_nothing_staged_offers_a_retry() {
        let mut m = Menu::new("1.0.0");
        m.latest = "1.0.1".into();
        m.line = Line::Checked;
        m.click_download();
        m.download_failed();
        assert_eq!(m.view(), Some(View::Failed));
        assert!(!m.apply_on_quit());
    }
}
