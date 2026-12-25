//! Notes a crash beside the settings, for the user to look at and nobody else.

use std::backtrace::{Backtrace, BacktraceStatus};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;
use std::{env, fs, panic, thread};

use effects_core::crash::{Panic, Reports, System};

fn system() -> System {
    let version = env!("CARGO_PKG_VERSION");
    let release = fs::read_to_string("/etc/os-release").unwrap_or_default();
    System {
        version: version.into(),
        build: version.into(),
        os: name(&release).unwrap_or("Linux").into(),
        home: env::var("HOME").unwrap_or_default(),
        user: env::var("USER").unwrap_or_default(),
    }
}

/// What the system that `/etc/os-release` describes calls itself.
fn name(release: &str) -> Option<&str> {
    let mut lines = release.lines();
    let name = lines.find_map(|line| line.strip_prefix("PRETTY_NAME="))?;
    Some(name.trim_matches(['"', '\''])).filter(|name| !name.is_empty())
}

/// Only for the agent that owns the folder of `settings`: a mark left there tells the next start
/// that this one ended badly.
pub fn install(settings: &Path) -> Option<Reports> {
    let folder = settings.with_file_name("Crashes");
    let reports = Reports::start(Some(folder), system(), SystemTime::now())
        .inspect_err(|e| eprintln!("can't note crashes: {e}"))
        .ok()??;
    let writer = reports.clone();
    let noted = AtomicBool::new(false);
    let usual = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        usual(info);
        // Whatever unwinds from the first one can panic again.
        if noted.swap(true, Ordering::Relaxed) {
            return;
        }
        let trace = Backtrace::force_capture();
        let _ = writer.panic(
            SystemTime::now(),
            Panic {
                thread: thread::current().name().unwrap_or("unnamed"),
                payload: info.payload(),
                location: info.location().map(|p| (p.file(), p.line(), p.column())),
                backtrace: (trace.status() == BacktraceStatus::Captured).then_some(&trace),
            },
        );
    }));
    Some(reports)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_goes_by_the_name_it_gives_itself() {
        let release = "NAME=\"Fedora Linux\"\nPRETTY_NAME=\"Fedora Linux 43 (KDE Plasma)\"\n";
        assert_eq!(name(release), Some("Fedora Linux 43 (KDE Plasma)"));
        assert_eq!(name("PRETTY_NAME=Debian\n"), Some("Debian"));
        assert_eq!(name("NAME=x\n"), None);
    }
}
