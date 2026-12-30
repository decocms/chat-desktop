//! The system's open dialog, one call on every system: NSOpenPanel on macOS (mac.rs), GetOpenFileNameW on Windows
//! (win.rs), and on Linux the desktop's own dialog through its tool, `zenity` (GNOME and most others) or `kdialog`
//! (KDE). Many files, no folders; cancelled or with neither tool installed, nothing. Modal on the main thread, as the
//! others: the window waits while it is open.

use std::path::PathBuf;

/// The files picked (none when cancelled).
pub fn files() -> Vec<PathBuf> {
    #[cfg(any(target_os = "macos", windows))]
    {
        crate::os::pick_files()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        dialog()
    }
}

/// Linux: the first of the dialog tools that is installed. A tool that ran and was cancelled ends it (no second
/// dialog); only one that is missing passes on to the next.
#[cfg_attr(any(target_os = "macos", windows), allow(dead_code))]
fn dialog() -> Vec<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    let tools: [(&str, Vec<&str>); 2] = [
        ("zenity", vec!["--file-selection", "--multiple", "--separator=\n"]),
        ("kdialog", vec!["--getopenfilename", &home, "--multiple", "--separate-output"]),
    ];
    for (tool, args) in tools {
        match std::process::Command::new(tool).args(&args).output() {
            Ok(out) if out.status.success() => return paths(&out.stdout),
            Ok(_) => return vec![],
            Err(_) => continue,
        }
    }
    eprintln!("pick: no zenity nor kdialog: no file dialog on this system");
    vec![]
}

/// The tool's answer: one path a line.
#[cfg_attr(any(target_os = "macos", windows), allow(dead_code))]
fn paths(out: &[u8]) -> Vec<PathBuf> {
    String::from_utf8_lossy(out).lines().map(str::trim_end).filter(|l| !l.is_empty()).map(PathBuf::from).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn one_path_a_line() {
        let got = super::paths(b"/home/ana/a.png\n/home/ana/plano de teste.pdf\n\n");
        assert_eq!(got, vec![std::path::PathBuf::from("/home/ana/a.png"), std::path::PathBuf::from("/home/ana/plano de teste.pdf")]);
        assert!(super::paths(b"").is_empty(), "cancelled: none");
    }
}
