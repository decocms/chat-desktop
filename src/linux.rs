//! The bits of Linux egui doesn't reach (mac.rs's and win.rs's counterpart): the launcher's number, the web's Badging
//! API there (web notifications/appBadge.ts). Docks and task bars (KDE Plasma, Dash to Dock / Ubuntu Dock, Plank)
//! read the Unity LauncherEntry signal: `com.canonical.Unity.LauncherEntry.Update(app_uri, {count, count-visible})`
//! on the session bus, `app_uri` naming the app's .desktop file (scripts/package.sh writes `deco.chat.desktop`).
//! zbus is already in the tree (ksni's tray, accesskit); no new crate.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use zbus::zvariant::Value;

/// The .desktop file the .deb and the AppImage install (scripts/package.sh `deco.chat.desktop`).
const APP_URI: &str = "application://deco.chat.desktop";
/// Any object path will do (libunity hashes the app's id); docks match the signal by `app_uri`.
const PATH: &str = "/com/canonical/unity/launcherentry/deco_chat";

/// The launcher's count for badge_label's "1".."99+" (the "+" has no place in an integer: 99+ shows 99); None hides it.
pub fn launcher_count(label: Option<&str>) -> Option<i64> {
    label.map(|l| l.trim_end_matches('+').parse().unwrap_or(0)).filter(|n| *n > 0)
}

/// The launcher's number (notify.rs decides, only when it changes); None takes it off. Sent from one thread that keeps
/// the session bus connection open: Plasma clears an entry when its sender leaves the bus, and a frame never waits
/// on D-Bus. No session bus (a bare X server, CI's Xvfb): nothing, quietly.
#[cfg_attr(test, allow(dead_code))]
pub fn launcher_badge(label: Option<&str>) {
    static TX: OnceLock<Mutex<Sender<Option<i64>>>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = channel::<Option<i64>>();
        std::thread::spawn(move || {
            let Ok(conn) = zbus::blocking::Connection::session() else { return };
            for count in rx {
                let props: HashMap<&str, Value> =
                    HashMap::from([("count", Value::from(count.unwrap_or(0))), ("count-visible", Value::from(count.is_some()))]);
                let _ = conn.emit_signal(None::<zbus::names::BusName>, PATH, "com.canonical.Unity.LauncherEntry", "Update", &(APP_URI, props));
            }
        });
        Mutex::new(tx)
    });
    if let Ok(tx) = tx.lock() {
        let _ = tx.send(launcher_count(label));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_count_follows_the_label() {
        assert_eq!(launcher_count(None), None);
        assert_eq!(launcher_count(Some("7")), Some(7));
        assert_eq!(launcher_count(Some("99+")), Some(99));
    }
}
