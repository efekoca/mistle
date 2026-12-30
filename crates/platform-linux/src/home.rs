//! The settings window, a program of its own: closing it gives all its memory back.

use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

use effects_core::{tr, tr_with};

/// What the loader ends with when a library is missing.
const NOT_LOADED: i32 = 127;
/// A window that ends in trouble within this time never opened.
const OPENING: Duration = Duration::from_secs(20);
/// How long a second start waits to hear that its window can't come.
const MISSED: Duration = Duration::from_secs(3);

/// Set for a new version of Mistle when the window was open in the old one.
pub const REOPEN: &str = "MISTLE_REOPEN_HOME";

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
    command.env_remove(REOPEN);
    if let Some(token) = token {
        // Through X too, as Qt may choose in GNOME.
        command.env("DESKTOP_STARTUP_ID", &token);
        command.env("XDG_ACTIVATION_TOKEN", token);
    }
    let start = Instant::now();
    let mut child = crate::child::heeding(&mut command).spawn()?;
    thread::spawn(move || {
        if let Ok(end) = child.wait()
            && let Some(why) = trouble(end, start.elapsed())
        {
            failed(why);
        }
    });
    Ok(())
}

/// Ends the window of the agent whose folder is `folder`; true if there was one.
#[cfg(target_os = "linux")]
pub fn close(folder: &std::path::Path) -> bool {
    use std::os::fd::AsRawFd;
    let Ok(stream) = std::os::unix::net::UnixStream::connect(folder.join("home.sock")) else {
        return false;
    };
    // SAFETY: plain calls; `peer` is as large as `size` says.
    let ends = |signal| unsafe {
        let mut peer: libc::ucred = std::mem::zeroed();
        let mut size = size_of::<libc::ucred>() as libc::socklen_t;
        let (level, name) = (libc::SOL_SOCKET, libc::SO_PEERCRED);
        let known = libc::getsockopt(
            stream.as_raw_fd(),
            level,
            name,
            (&raw mut peer).cast(),
            &mut size,
        );
        known != 0 || peer.pid <= 0 || libc::kill(peer.pid, signal) != 0
    };
    let mut gone = ends(libc::SIGTERM);
    for _ in 0..40 {
        if gone {
            break;
        }
        thread::sleep(Duration::from_millis(50));
        gone = ends(0);
    }
    true
}

/// Opens the settings of the agent that already runs; true if they could be started. `failed` is
/// told if they end at once.
pub fn reached(failed: impl FnOnce(&str)) -> bool {
    let token = env::var("XDG_ACTIVATION_TOKEN").ok();
    let (tell, heard) = mpsc::channel();
    let opened = open(false, token, move |why| {
        let _ = tell.send(why);
    });
    if let Ok(why) = heard.recv_timeout(MISSED) {
        failed(&why);
    }
    opened.is_ok()
}

fn trouble(end: ExitStatus, after: Duration) -> Option<String> {
    let release = || fs::read_to_string("/etc/os-release").unwrap_or_default();
    match (end.code(), end.signal()) {
        (Some(0), _) => None,
        (Some(NOT_LOADED), _) => Some(match engine(&release()) {
            Some(package) => tr_with(
                "Settings need Qt WebEngine. Install {0}, then try again.",
                &[&package],
            ),
            None => tr("Settings need Qt WebEngine. Install it with your software manager, then try again.").into(),
        }),
        // The session ends, or the user ends it.
        (_, Some(libc::SIGTERM | libc::SIGINT | libc::SIGHUP)) => None,
        _ => (after < OPENING).then(|| tr("Settings couldn’t open. Try again.").into()),
    }
}

/// The package with the engine, on the system that `/etc/os-release` describes.
fn engine(release: &str) -> Option<&'static str> {
    let families = release.lines().filter_map(|line| {
        line.strip_prefix("ID=")
            .or_else(|| line.strip_prefix("ID_LIKE="))
    });
    let mut families = families.flat_map(|line| line.trim_matches('"').split(' '));
    families.find_map(|family| match family {
        "debian" | "ubuntu" => Some("libqt6webenginewidgets6"),
        "fedora" => Some("qt6-qtwebengine"),
        "suse" | "opensuse" => Some("libQt6WebEngineWidgets6"),
        "arch" => Some("qt6-webengine"),
        _ => None,
    })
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
            ("", ""),
        ] {
            assert_eq!(engine(release).unwrap_or_default(), package, "{release}");
        }
    }
}
