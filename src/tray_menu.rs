//! The menu bar menu built here, not by the CLI (on by default; `DECO_TRAY_MENU=0` is the escape hatch: the CLI's
//! `watch --menu` draws it as before). The same items and update states as decocms/chat cli/deco-chat.ts `menuCore`, as `tray::Item`s, so the panel
//! (panel.rs), Linux's text menu and the sidebar's "Nova versão" row take it as they took the core's:
//! - the account (the person's: the window's login), the version (`deco.chat X`), both information only;
//! - "Entrar no deco.chat…" while the CLI has no session (the agents' login: tray.rs runs the bundled `deco-chat login`);
//! - the update line: Procurar atualizações → Procurando atualizações… → Instalar atualização · deco.chat X / Atualizado
//!   (30 s, then Procurar again) / Não deu para ler a versão nova. Tentar de novo; then, where the app stages updates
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
    /// A newer version: "Nova versão · Clique pra atualizar" (`id`: the item a click sends).
    Offer { id: String },
    /// Downloading: `frac` of it (None while the size is unknown), `verifying` once all of it is here.
    Downloading { version: String, frac: Option<f32>, got: u64, total: u64, verifying: bool },
    /// "Pronto · Reiniciar agora", `later` once "Depois" was clicked (the foot's card steps aside; the menu keeps it).
    Ready { version: String, later: bool },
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
            Line::Failed(Why::Unknown) => item("check", format!("{}. {}", tr("Não deu para ler a versão nova"), tr("Tentar de novo"))),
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
    /// network blip at start doesn't hide updates until the next click.
    pub fn quiet_start(&self) -> Option<u64> {
        self.quiet_ok().then_some(self.scans)
    }

    fn quiet_ok(&self) -> bool {
        self.idle() || self.line == Line::Failed(Why::Unknown)
    }

    /// The check without a click answered. It only lights "Instalar atualização"; a read that failed changes nothing.
    pub fn quiet(&mut self, seen: u64, latest: Option<String>, now: Instant) {
        if !self.quiet_ok() || self.scans != seen {
            return; // a click's check or an update ran meanwhile: its reads are newer
        }
        let read = latest.filter(|v| !v.is_empty());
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
        self.staged = version.into();
        if !crate::app_update::newer(&self.latest, version) {
            self.latest = version.into();
        }
        self.line = Line::Staged;
        self.verifying = false;
        self.rest_at = None;
    }

    /// The download (or its checks) failed: nothing is staged.
    pub fn download_failed(&mut self) {
        if self.line == Line::Downloading {
            self.line = Line::Failed(Why::Download);
            self.verifying = false;
        }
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
            Line::Downloading => Some(View::Downloading { version: self.latest.clone(), frac: self.frac(), got: self.got, total: self.total, verifying: self.verifying }),
            Line::Staged => Some(View::Ready { version: self.staged.clone(), later: self.later }),
            Line::Applying => Some(View::Applying),
            Line::Failed(Why::Download) => Some(View::Failed),
            _ => crate::tray::update_item(std::slice::from_ref(&self.update_line())).map(|i| View::Offer { id: i.id.clone() }),
        }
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

    /// The labels in the run's language (CI runs in English, a pt-BR Mac in Portuguese).
    fn retry(s: &'static str) -> String {
        format!("{}. {}", tr(s), tr("Tentar de novo"))
    }

    fn install(v: &str) -> String {
        format!("{} · deco.chat {v}", tr("Instalar atualização"))
    }

    fn ids(m: &[Item]) -> Vec<&str> {
        m.iter().map(|i| if i.sep { "-" } else { i.id.as_str() }).collect()
    }

    fn both() -> Who {
        Who { person: Some("ana@example.test".into()), cli: Some("ana@example.test".into()), relogin: Relogin::Fine, first: false }
    }

    #[test]
    fn on_unless_turned_off() {
        assert!(enabled_by(None), "on by default");
        assert!(enabled_by(Some("1")) && enabled_by(Some("")));
        assert!(!enabled_by(Some("0")) && !enabled_by(Some(" 0")), "DECO_TRAY_MENU=0: the CLI's menu");
    }

    #[test]
    fn signed_in_and_out() {
        let m = Menu::new("1.11.0");
        let all = m.items(&both());
        assert_eq!(ids(&all), ["who", "version", "-", "check", "open", "-", "logout", "quit"]);
        assert_eq!(all[0].label, "ana@example.test");
        assert_eq!(all[0].enabled, Some(false));
        assert_eq!(all[1].label, "deco.chat 1.11.0");
        assert_eq!(all[1].enabled, Some(false));
        assert!(Menu::icon_on(&both()));
        // the CLI (agents) has no session: "Entrar no deco.chat…" and the icon off; open stays (the window works with
        // the person's login)
        let no_cli = Who { cli: None, ..both() };
        assert_eq!(ids(&m.items(&no_cli)), ["who", "version", "-", "login", "check", "open", "-", "logout", "quit"]);
        assert!(!Menu::icon_on(&no_cli));
        // no person session: no account line and no "Sair da conta"
        let no_person = Who { person: None, ..both() };
        assert_eq!(ids(&m.items(&no_person)), ["version", "-", "check", "open", "-", "quit"]);
        assert!(Menu::icon_on(&no_person));
        assert_eq!(ids(&m.items(&Who::default())), ["version", "-", "login", "check", "open", "-", "quit"]);
        // the panel's header takes the leading information lines, the rows keep the order (with the browser item)
        let (info, rows) = crate::panel::menu_rows(&all);
        assert_eq!(info, ["ana@example.test", "deco.chat 1.11.0"]);
        assert_eq!(ids(&rows), ["check", "open", crate::tray::BROWSER, "-", "logout", "quit"]);
    }

    #[test]
    fn a_refused_cli_login_is_seen() {
        // the marker alone (a CLI from decocms/chat's needs-login change), whatever a call said
        assert!(needs_login(true, None));
        // an older CLI: only its failed call tells
        assert!(needs_login(false, Some("Error: Could not refresh the session (invalid_grant). Run `deco-chat login`.")));
        assert!(needs_login(false, Some("Not logged in. Run deco-chat login")));
        assert!(needs_login(false, Some("session expired")));
        // other failures are not a login to redo
        assert!(!needs_login(false, None));
        assert!(!needs_login(false, Some("fetch failed: ECONNREFUSED")));
        assert!(!needs_login(false, Some("HTTP 503")));
    }

    #[test]
    fn a_refused_cli_login_offers_reconnect() {
        let m = Menu::new("1.11.0");
        let at = |relogin| Who { relogin, ..both() };
        // the line and the button, before the update line; the icon off (the agents are off)
        let needed = m.items(&at(Relogin::Needed));
        assert_eq!(ids(&needed), ["who", "version", "-", "relogin_line", "login", "-", "check", "open", "-", "logout", "quit"]);
        assert_eq!(needed[3].enabled, Some(false));
        assert_eq!(needed[4].label, tr("Reconectar"));
        assert_eq!(needed[4].enabled, None);
        assert!(!Menu::icon_on(&at(Relogin::Needed)));
        // while the CLI's login runs: no second click
        let opening = m.items(&at(Relogin::Opening));
        assert_eq!(opening[4].label, tr("Abrindo o navegador…"));
        assert_eq!(opening[4].enabled, Some(false));
        // it failed: the error line, and the button again
        let failed = m.items(&at(Relogin::Failed));
        assert_eq!(ids(&failed)[3..6], ["relogin_line", "relogin_error", "login"]);
        assert_eq!(failed[5].enabled, None);
        // fine again: as before
        assert_eq!(ids(&m.items(&at(Relogin::Fine))), ["who", "version", "-", "check", "open", "-", "logout", "quit"]);
    }

    /// Paper cut 1: a computer whose CLI never had a session is not told its login "expired": the first run's words.
    #[test]
    fn a_first_run_says_connect_not_disconnected() {
        let m = Menu::new("1.11.0");
        let first = m.items(&Who { relogin: Relogin::Needed, first: true, cli: None, ..both() });
        assert_eq!(first[3].label, tr("Conecte seus agents a este computador"));
        assert_eq!(first[4].label, tr("Conectar"));
        assert!(!first.iter().any(|i| i.label.contains("desconectad") || i.label == tr("Reconectar")));
        let failed = m.items(&Who { relogin: Relogin::Failed, first: true, cli: None, ..both() });
        assert_eq!(failed[4].label, tr("Não deu para conectar"));
        assert_eq!(relogin_words(false), (tr("Os agents desta máquina estão desconectados"), tr("Reconectar")));
    }

    #[test]
    fn check_states() {
        let t0 = Instant::now();
        let mut m = Menu::new("1.11.0");
        assert_eq!(m.update_line().label, tr("Procurar atualizações"));
        assert!(crate::tray::update_item(&m.items(&both())).is_none(), "no foot row for a check");
        assert!(m.click_check());
        assert!(!m.click_check(), "one check at a time");
        let l = m.update_line();
        assert_eq!((l.id.as_str(), l.label.as_str(), l.enabled), ("check", tr("Procurando atualizações…"), Some(false)));
        // up to date: tr("Atualizado") (off), then after 30 s tr("Procurar atualizações") again
        m.checked(Some("1.11.0".into()), t0);
        let l = m.update_line();
        assert_eq!((l.id.as_str(), l.label.as_str(), l.enabled), ("check", tr("Atualizado"), Some(false)));
        m.tick(t0 + REST - Duration::from_secs(1));
        assert_eq!(m.update_line().label, tr("Atualizado"));
        m.tick(t0 + REST);
        assert_eq!(m.update_line().label, tr("Procurar atualizações"));
        // a newer version: the install line, which stays until clicked
        m.click_check();
        m.checked(Some("1.11.2".into()), t0);
        let l = m.update_line();
        assert_eq!((l.id.as_str(), l.label.as_str(), l.enabled), ("update", install("1.11.2").as_str(), None));
        m.tick(t0 + REST * 10);
        assert_eq!(m.update_line().id, "update");
        assert_eq!(crate::tray::update_item(&m.items(&both())).map(|i| i.id.as_str()), Some("update"), "the foot's Nova versão row");
        // nothing read: say so with a retry, never tr("Atualizado")
        let mut m = Menu::new("1.11.0");
        m.click_check();
        m.checked(None, t0);
        let l = m.update_line();
        assert_eq!((l.id.as_str(), l.label.as_str()), ("check", retry("Não deu para ler a versão nova").as_str()));
        assert!(crate::tray::update_item(&m.items(&both())).is_none(), "a failed read is no Nova versão");
        assert!(m.click_check(), "the retry checks again");
    }

    #[test]
    fn install_states() {
        let t0 = Instant::now();
        let mut m = Menu::new("1.11.0");
        assert_eq!(m.click_update(), None, "nothing newer read: nothing to install");
        m.click_check();
        m.checked(Some("1.11.2".into()), t0);
        assert_eq!(m.click_update().as_deref(), Some("1.11.2"));
        let l = m.update_line();
        assert_eq!((l.id.as_str(), l.label.as_str(), l.enabled), ("update", tr("Instalando atualização…"), Some(false)));
        assert_eq!(m.click_update(), None, "one install at a time");
        assert!(m.quiet_start().is_none(), "a quiet check leaves an install alone");
        // setup.sh ended without replacing this app
        m.setup_ended();
        let l = m.update_line();
        assert_eq!((l.id.as_str(), l.label.as_str(), l.enabled), ("update", retry("A instalação do app parou").as_str(), None));
        assert!(crate::tray::update_item(&m.items(&both())).is_some(), "the retry lights the foot's row");
        assert_eq!(m.click_update().as_deref(), Some("1.11.2"), "Tentar de novo installs again");
        // a check's answer that comes after an install started leaves the install's line
        let mut m2 = Menu::new("1.11.0");
        m2.click_check();
        m2.checked(Some("1.11.2".into()), t0);
        m2.click_check();
        m2.line = Line::Updating;
        m2.checked(Some("1.11.2".into()), t0);
        assert_eq!(m2.line, Line::Updating);
        // the download page (Windows, a .deb): the install line stays
        m.page_opened();
        assert_eq!(m.update_line().label, install("1.11.2").as_str());
    }

    #[test]
    fn reopen_after_an_install() {
        let mut m = Menu::new("1.11.0");
        m.on_disk = "1.11.2".into();
        let l = m.update_line();
        assert_eq!((l.id.as_str(), l.label.as_str()), ("relaunch", format!("{} · deco.chat 1.11.2", tr("Reabrir para concluir a atualização")).as_str()));
        assert_eq!(crate::tray::update_item(&m.items(&both())).map(|i| i.id.as_str()), Some("relaunch"));
        m.line = Line::Updating;
        assert_eq!(m.update_line().label, tr("Instalando atualização…"), "while installing, the install's line");
    }

    #[test]
    fn quiet_checks() {
        let t0 = Instant::now();
        let mut m = Menu::new("1.11.0");
        // up to date, or nothing read: nothing shows (no "Procurando…", no tr("Atualizado"))
        let seen = m.quiet_start().unwrap();
        m.quiet(seen, Some("1.11.0".into()), t0);
        assert_eq!(m.update_line().label, tr("Procurar atualizações"));
        let seen = m.quiet_start().unwrap();
        m.quiet(seen, None, t0);
        assert_eq!(m.update_line().label, tr("Procurar atualizações"));
        // a newer version lights the install line
        let seen = m.quiet_start().unwrap();
        m.quiet(seen, Some("1.11.1".into()), t0);
        assert_eq!(m.update_line().label, install("1.11.1").as_str());
        // a failed read later keeps the version read before
        let seen = m.quiet_start().unwrap();
        m.quiet(seen, None, t0);
        assert_eq!(m.update_line().label, install("1.11.1").as_str());
        // a click's check started after the quiet one: the quiet answer is older, dropped
        let mut m = Menu::new("1.11.0");
        let seen = m.quiet_start().unwrap();
        m.click_check();
        m.checked(Some("1.11.0".into()), t0);
        m.quiet(seen, Some("1.11.5".into()), t0);
        assert_eq!(m.update_line().label, tr("Atualizado"));
        // after a failed read the quiet check still runs: no answer keeps the retry line, an answer clears it
        let mut m = Menu::new("1.11.0");
        m.click_check();
        m.checked(None, t0);
        let seen = m.quiet_start().expect("a failed read doesn't stop the checks");
        m.quiet(seen, None, t0);
        assert_eq!(m.update_line().label, retry("Não deu para ler a versão nova"));
        let seen = m.quiet_start().unwrap();
        m.quiet(seen, Some("1.11.0".into()), t0);
        assert_eq!(m.update_line().label, tr("Procurar atualizações"));
        m.click_check();
        m.checked(None, t0);
        let seen = m.quiet_start().unwrap();
        m.quiet(seen, Some("1.11.3".into()), t0);
        assert_eq!(m.update_line().label, install("1.11.3").as_str());
        // a stopped install is left alone
        let mut m = Menu::new("1.11.0");
        m.click_check();
        m.checked(Some("1.11.3".into()), t0);
        m.click_update();
        m.setup_ended();
        assert!(m.quiet_start().is_none());
    }

    /// The update in place (updater.rs): idle → offer → downloading (progress) → verifying → ready → applying, the
    /// failures in between, and what the foot's card (`view`) and the menu show at each step.
    #[test]
    fn staged_update_states() {
        let t0 = Instant::now();
        let mut m = Menu::new("1.11.0");
        assert_eq!(m.view(), None, "nothing newer: no card");
        assert_eq!(m.click_download(), None, "nothing newer: nothing to download");
        m.click_check();
        m.checked(Some("1.11.2".into()), t0);
        assert_eq!(m.view(), Some(View::Offer { id: "update".into() }), "Nova versão");
        // downloading, size unknown, then with progress
        assert_eq!(m.click_download().as_deref(), Some("1.11.2"));
        assert_eq!(m.click_download(), None, "one download at a time");
        assert_eq!(m.view(), Some(View::Downloading { version: "1.11.2".into(), frac: None, got: 0, total: 0, verifying: false }));
        m.downloaded(21_000_000, 50_000_000);
        let l = m.update_line();
        assert_eq!((l.id.as_str(), l.label.as_str(), l.enabled), ("update", format!("{} 40%", tr("Baixando atualização…")).as_str(), Some(false)));
        assert!(crate::tray::update_item(&m.items(&both())).is_none(), "nothing to click while it downloads");
        assert!(matches!(m.view(), Some(View::Downloading { frac: Some(f), .. }) if (f - 0.42).abs() < 1e-6));
        assert!(m.quiet_start().is_none(), "a quiet check leaves a download alone");
        m.downloaded(50_000_000, 50_000_000);
        m.verifying();
        assert_eq!(m.update_line().label, tr("Verificando atualização…"));
        assert!(matches!(m.view(), Some(View::Downloading { verifying: true, .. })));
        // ready: "Pronto · Reiniciar agora", which stays (no "Atualizado" timer)
        m.ready("1.11.2");
        let l = m.update_line();
        assert_eq!((l.id.as_str(), l.label.as_str(), l.enabled), ("restart", format!("{} · deco.chat 1.11.2", tr("Pronto · Reiniciar agora")).as_str(), None));
        assert_eq!(crate::tray::update_item(&m.items(&both())).map(|i| i.id.as_str()), Some("restart"));
        m.tick(t0 + REST * 10);
        assert_eq!(m.view(), Some(View::Ready { version: "1.11.2".into(), later: false }));
        assert!(m.quiet_start().is_none() && m.click_download().is_none(), "staged: no other download");
        // Depois: the foot's card steps aside, the menu keeps the line
        m.click_later();
        assert_eq!(m.view(), Some(View::Ready { version: "1.11.2".into(), later: true }));
        assert_eq!(m.update_line().id, "restart");
        // Reiniciar agora → applying; a helper that didn't start puts the ready line back
        assert_eq!(m.click_restart().as_deref(), Some("1.11.2"));
        assert_eq!(m.view(), Some(View::Applying));
        assert_eq!(m.update_line().enabled, Some(false), "Reiniciando… is not clickable");
        assert_eq!(m.click_restart(), None, "once");
        m.restart_failed();
        assert_eq!(m.line, Line::Staged);
        // a version staged by an earlier run, found at start (Own::new): ready at once; an older or equal one is not
        let mut m = Menu::new("1.11.0");
        m.ready("1.11.0");
        assert_eq!(m.line, Line::Idle, "not newer than this app: ignored");
        m.ready("1.11.3");
        assert_eq!((m.line, m.latest.as_str()), (Line::Staged, "1.11.3"));
    }

    #[test]
    fn a_failed_download_offers_a_retry() {
        let t0 = Instant::now();
        let mut m = Menu::new("1.11.0");
        m.click_check();
        m.checked(Some("1.11.2".into()), t0);
        m.click_download();
        m.downloaded(10, 100);
        m.download_failed();
        let l = m.update_line();
        assert_eq!((l.id.as_str(), l.label.as_str(), l.enabled), ("update", format!("{}. {}", tr("Não deu para baixar a atualização"), tr("Tentar de novo")).as_str(), None));
        assert_eq!(m.view(), Some(View::Failed));
        assert!(m.quiet_start().is_none(), "the retry line stays until clicked");
        // late steps of the failed download change nothing
        m.downloaded(50, 100);
        m.verifying();
        assert_eq!(m.view(), Some(View::Failed));
        // Tentar de novo: a new download from zero
        assert_eq!(m.click_download().as_deref(), Some("1.11.2"));
        assert_eq!(m.view(), Some(View::Downloading { version: "1.11.2".into(), frac: None, got: 0, total: 0, verifying: false }));
        // a ready that comes without a download (an earlier run's) still counts; a failure after it doesn't undo it
        m.ready("1.11.2");
        m.download_failed();
        assert_eq!(m.line, Line::Staged);
    }

    #[test]
    fn updated_by_the_last_install() {
        let t0 = Instant::now();
        let now_ms = 10_000_000;
        let mut m = Menu::new("1.11.2");
        m.updated("1.11.2", now_ms - 60_000, now_ms, t0);
        let l = m.update_line();
        assert_eq!((l.label.as_str(), l.enabled), (tr("Atualizado"), Some(false)));
        m.tick(t0 + REST);
        assert_eq!(m.update_line().label, tr("Procurar atualizações"));
        // another version (the install did not take), or an old file: nothing
        let mut m = Menu::new("1.11.2");
        m.updated("1.11.3", now_ms, now_ms, t0);
        assert_eq!(m.line, Line::Idle);
        m.updated("1.11.2", now_ms - crate::app_update::UPDATED_FRESH_MS, now_ms, t0);
        assert_eq!(m.line, Line::Idle);
    }
}
