//! The settings window, a program of its own: closing it gives all its memory back.

use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

/// What the loader ends with when a library is missing.
const NOT_LOADED: i32 = 127;
/// A window that ends in trouble within this time never opened.
const OPENING: Duration = Duration::from_secs(20);

/// Beside the agent, unless it was left out.
pub fn program() -> Option<PathBuf> {
    let program = env::current_exe().ok()?.with_file_name("mistle-home");
    program.is_file().then_some(program)
}

/// Opens the window, or brings the open one to the front with the desktop's `token`. `failed` is
/// told, on another thread, why none came.
pub fn open(
    tour: bool,
    token: Option<String>,
    failed: impl FnOnce(String) + Send + 'static,
) -> io::Result<()> {
    let program = program().ok_or(io::ErrorKind::NotFound)?;
    let mut command = Command::new(program);
    command.args(tour.then_some("--tour")).stdin(Stdio::null());
    if let Some(token) = token {
        command.env("XDG_ACTIVATION_TOKEN", token);
    }
    let start = Instant::now();
    let mut child = command.spawn()?;
    thread::spawn(move || {
        if let Ok(end) = child.wait()
            && let Some(why) = trouble(end, start.elapsed())
        {
            failed(why);
        }
    });
    Ok(())
}

/// Opens the settings of the agent that already runs; true if they could be started.
pub fn reached() -> bool {
    let token = env::var("XDG_ACTIVATION_TOKEN").ok();
    open(false, token, |why| eprintln!("{why}")).is_ok()
}

fn trouble(end: ExitStatus, after: Duration) -> Option<String> {
    let release = || fs::read_to_string("/etc/os-release").unwrap_or_default();
    match (end.code(), end.signal()) {
        (Some(0), _) => None,
        (Some(NOT_LOADED), _) => Some(format!(
            "Settings need Qt WebEngine. Install {}, then try again.",
            engine(&release())
        )),
        // The session ends, or the user ends it.
        (_, Some(libc::SIGTERM | libc::SIGINT | libc::SIGHUP)) => None,
        _ => (after < OPENING).then(|| "Settings couldn’t open. Try again.".into()),
    }
}

/// The package with the engine, on the system that `/etc/os-release` describes.
fn engine(release: &str) -> &'static str {
    let families = release.lines().filter_map(|line| {
        line.strip_prefix("ID=")
            .or_else(|| line.strip_prefix("ID_LIKE="))
    });
    let mut families = families.flat_map(|line| line.trim_matches('"').split(' '));
    families
        .find_map(|family| match family {
            "debian" | "ubuntu" => Some("libqt6webenginewidgets6"),
            "fedora" => Some("qt6-qtwebengine"),
            "suse" | "opensuse" => Some("libQt6WebEngineWidgets6"),
            "arch" => Some("qt6-webengine"),
            _ => None,
        })
        .unwrap_or("it with your software manager")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_never_came_says_why() {
        let ended = |raw| ExitStatus::from_raw(raw);
        let soon = Duration::from_secs(1);
        assert_eq!(trouble(ended(0), soon), None);
        let missing = trouble(ended(NOT_LOADED << 8), soon).unwrap();
        assert!(missing.contains("Qt WebEngine"), "{missing}");
        assert!(trouble(ended(1 << 8), soon).is_some());
        assert_eq!(trouble(ended(libc::SIGTERM), soon), None);
        assert!(trouble(ended(libc::SIGSEGV), soon).is_some());
        assert_eq!(trouble(ended(1 << 8), OPENING), None);
    }

    #[test]
    fn the_package_is_named_as_the_system_names_it() {
        for (release, package) in [
            ("NAME=\"Debian\"\nID=debian\n", "libqt6webenginewidgets6"),
            (
                "ID=neon\nID_LIKE=\"ubuntu debian\"\n",
                "libqt6webenginewidgets6",
            ),
            ("ID=fedora\n", "qt6-qtwebengine"),
            (
                "ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n",
                "libQt6WebEngineWidgets6",
            ),
            ("ID=cachyos\nID_LIKE=arch\n", "qt6-webengine"),
            ("", "it with your software manager"),
        ] {
            assert_eq!(engine(release), package, "{release}");
        }
    }
}
