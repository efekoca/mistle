//! Local crash reports. Only the process owning the profile may start a session.

use std::any::Any;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const LIMIT: usize = 5;

#[derive(Clone)]
pub struct System {
    pub version: String,
    pub build: String,
    pub os: String,
    pub home: String,
    pub user: String,
}

impl System {
    fn header(&self, ms: u64) -> String {
        format!(
            "Mistle {} ({})\nOS: {}\nArchitecture: {}\nReport time (Unix ms): {ms}\n",
            self.version,
            self.build,
            self.os,
            std::env::consts::ARCH
        )
    }

    fn redact(&self, text: String) -> String {
        let text = match self.home.is_empty() {
            true => text,
            false => text.replace(&self.home, "~"),
        };
        if self.user.is_empty() {
            return text;
        }
        // Whole words only: a short user name must not garble symbols that contain it.
        let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        let mut out = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some(i) = rest.find(&self.user) {
            let end = i + self.user.len();
            let bounded = !word(rest[..i].chars().next_back()) && !word(rest[end..].chars().next());
            out.push_str(&rest[..i]);
            out.push_str(if bounded { "[…]" } else { &rest[i..end] });
            rest = &rest[end..];
        }
        out.push_str(rest);
        out
    }
}

// Formatted panic payloads can contain arbitrary Debug output, including desktop data.
fn message(payload: &(dyn Any + Send)) -> &str {
    if let Some(literal) = payload.downcast_ref::<&'static str>() {
        return literal;
    }
    let Some(text) = payload.downcast_ref::<String>() else {
        return "Non-string panic";
    };
    for prefix in [
        "called `Result::unwrap()` on an `Err` value",
        "called `Option::unwrap()` on a `None` value",
        "index out of bounds",
        "assertion failed",
        "assertion `left == right` failed",
        "assertion `left != right` failed",
    ] {
        if text.starts_with(prefix) {
            return prefix;
        }
    }
    "Formatted panic (details withheld)"
}

pub struct Panic<'a> {
    pub thread: &'a str,
    pub payload: &'a (dyn Any + Send),
    pub location: Option<(&'a str, u32, u32)>,
    pub backtrace: Option<&'a dyn std::fmt::Display>,
}

#[derive(Clone)]
pub struct Reports {
    directory: PathBuf,
    system: System,
    started_ms: u64,
    oldest: Option<u64>,
    unreviewed: Option<u64>,
}

fn millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn report_path(directory: &Path, ms: u64) -> PathBuf {
    directory.join(format!("mistle-{ms}.txt"))
}

fn reports(directory: &Path) -> io::Result<Vec<u64>> {
    let mut dates = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(ms) = name
            .to_str()
            .and_then(|n| n.strip_prefix("mistle-"))
            .and_then(|n| n.strip_suffix(".txt"))
            .and_then(|n| n.parse().ok())
        else {
            continue;
        };
        if entry.path() == report_path(directory, ms) && entry.file_type()?.is_file() {
            dates.push(ms);
        }
    }
    dates.sort_unstable();
    Ok(dates)
}

fn read_date(path: &Path) -> io::Result<Option<u64>> {
    match fs::read_to_string(path) {
        Ok(date) => Ok(date.trim().parse().ok()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn write_report(directory: &Path, ms: u64, text: &str) -> io::Result<()> {
    let path = report_path(directory, ms);
    let temp = path.with_extension("partial");
    let mut file = File::create_new(&temp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(temp, path)
}

impl Reports {
    /// A missing directory argument is measurement mode. Never inspect another run's marker.
    pub fn start(
        directory: Option<PathBuf>,
        system: System,
        now: SystemTime,
    ) -> io::Result<Option<Self>> {
        let Some(directory) = directory else {
            return Ok(None);
        };
        fs::create_dir_all(&directory)?;
        let marker = directory.join("running");
        let mut dates = reports(&directory)?;
        let latest = dates.last().copied();
        // Keep run ids distinct even if the wall clock moves backwards.
        let mut started_ms = millis(now).max(latest.unwrap_or_default().saturating_add(1));
        if marker.try_exists()?
            && read_date(&marker)?.is_none_or(|previous| latest.is_none_or(|date| date < previous))
        {
            let text = system.header(started_ms)
                + "\nMistle quit unexpectedly. Detected at the next launch.\n";
            write_report(&directory, started_ms, &system.redact(text))?;
            dates.push(started_ms);
            started_ms = started_ms.saturating_add(1);
        }
        let excess = dates.len().saturating_sub(LIMIT);
        for ms in dates.drain(..excess) {
            fs::remove_file(report_path(&directory, ms))?;
        }
        let reviewed = read_date(&directory.join("reviewed"))?;
        let unreviewed = dates.last().copied().filter(|date| Some(*date) != reviewed);
        fs::write(marker, started_ms.to_string())?;
        Ok(Some(Self {
            directory,
            system,
            started_ms,
            oldest: dates.first().copied().filter(|_| dates.len() == LIMIT),
            unreviewed,
        }))
    }

    pub fn panic(&self, now: SystemTime, panic: Panic<'_>) -> io::Result<()> {
        let ms = millis(now).max(self.started_ms);
        let mut text = self.system.header(ms);
        let _ = writeln!(
            text,
            "\nThread: {}\nPanic: {}",
            panic.thread,
            message(panic.payload)
        );
        if let Some((file, line, column)) = panic.location {
            let _ = writeln!(text, "Location: {file}:{line}:{column}");
        }
        if let Some(trace) = panic.backtrace {
            let _ = writeln!(text, "\nBacktrace:\n{trace}");
        }
        write_report(&self.directory, ms, &self.system.redact(text))?;
        if let Some(oldest) = self.oldest {
            fs::remove_file(report_path(&self.directory, oldest))?;
        }
        Ok(())
    }

    pub fn unreviewed(&self) -> Option<u64> {
        self.unreviewed
    }

    pub fn dismiss(&mut self, ms: u64) -> io::Result<()> {
        if self.unreviewed == Some(ms) {
            fs::write(self.directory.join("reviewed"), ms.to_string())?;
            self.unreviewed = None;
        }
        Ok(())
    }

    pub fn finish(&self) -> io::Result<()> {
        fs::remove_file(self.directory.join("running"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn system() -> System {
        System {
            version: "1.2.3".into(),
            build: "42".into(),
            os: "Test OS 4.5.6".into(),
            home: "/Users/alice".into(),
            user: "alice".into(),
        }
    }

    fn now(ms: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_millis(ms)
    }

    fn directory(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("mistle-crash-{}-{name}", std::process::id()))
    }

    fn start(dir: &Path, ms: u64) -> Reports {
        Reports::start(Some(dir.to_owned()), system(), now(ms))
            .unwrap()
            .unwrap()
    }

    fn panic() -> Panic<'static> {
        Panic {
            thread: "render",
            payload: &"missing surface",
            location: Some(("/Users/alice/project/src/lib.rs", 42, 3)),
            backtrace: Some(&"0: render::draw\n1: /Users/alice/src/alice.rs"),
        }
    }

    #[test]
    fn the_complete_report_is_scrubbed_including_locations_and_frames() {
        let dir = directory("panic");
        let session = start(&dir, 100);
        session.panic(now(101), panic()).unwrap();
        let text = fs::read_to_string(report_path(&dir, 101)).unwrap();
        for part in [
            "Mistle 1.2.3 (42)",
            "Test OS 4.5.6",
            std::env::consts::ARCH,
            "Thread: render",
            "Panic: missing surface",
            "Location: ~/project/src/lib.rs:42:3",
            "Backtrace:",
            "render::draw",
            "~/src/[…].rs",
        ] {
            assert!(text.contains(part), "{part} missing in {text}");
        }
        assert!(!text.contains("alice"));
        assert!(!text.contains("/Users/"));
        let next = start(&dir, 200);
        assert_eq!(next.unreviewed(), Some(101));
        assert_eq!(reports(&dir).unwrap(), [101]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn private_desktop_data_in_dynamic_messages_is_never_formatted() {
        let details = "Editor, Project Notes, Studio Display, private.heic, fps: 30";
        for prefix in [
            "",
            "called `Result::unwrap()` on an `Err` value: ",
            "index out of bounds: ",
        ] {
            let payload = format!("{prefix}{details}");
            assert!(!message(&payload).contains(details));
        }
        assert_eq!(
            system().redact("alice /Users/alice/Library alice malice alice_x".into()),
            "[…] ~/Library […] malice alice_x"
        );
    }

    #[test]
    fn an_unfinished_run_without_a_panic_is_reported_once_and_dismissed_without_deletion() {
        let dir = directory("unclean");
        assert_eq!(start(&dir, 100).unreviewed(), None);
        let session = start(&dir, 200);
        assert_eq!(session.unreviewed(), Some(200));
        let path = report_path(&dir, 200);
        let report = fs::read_to_string(&path).unwrap();
        assert!(report.contains("Mistle quit unexpectedly"));
        assert!(report.starts_with(&system().header(200)));
        assert!(!report.contains("Backtrace"));
        session.finish().unwrap();
        let mut next = start(&dir, 300);
        assert_eq!(next.unreviewed(), Some(200));
        next.dismiss(100).unwrap();
        assert_eq!(next.unreviewed(), Some(200));
        next.dismiss(200).unwrap();
        assert_eq!(next.unreviewed(), None);
        next.finish().unwrap();
        assert_eq!(start(&dir, 400).unreviewed(), None);
        assert_eq!(fs::read_to_string(path).unwrap(), report);
        assert_eq!(reports(&dir).unwrap(), [200]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn measurement_skips_the_marker_and_a_clean_quit_removes_it() {
        let dir = directory("clean");
        let session = start(&dir, 100);
        assert!(Reports::start(None, system(), now(105)).unwrap().is_none());
        assert_eq!(read_date(&dir.join("running")).unwrap(), Some(100));
        session.finish().unwrap();
        assert!(!dir.join("running").exists());
        assert_eq!(start(&dir, 110).unreviewed(), None);
        assert!(reports(&dir).unwrap().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn retention_only_removes_old_reports_even_with_a_repeated_timestamp() {
        let dir = directory("limit");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("notes.txt"), "keep").unwrap();
        for _ in 0..8 {
            let session = start(&dir, 100);
            session.panic(now(100), panic()).unwrap();
            assert!(reports(&dir).unwrap().len() <= LIMIT);
        }
        assert_eq!(reports(&dir).unwrap(), [103, 104, 105, 106, 107]);
        start(&dir, 200);
        let next = start(&dir, 250);
        assert_eq!(next.unreviewed(), Some(250));
        assert_eq!(reports(&dir).unwrap(), [104, 105, 106, 107, 250]);
        assert_eq!(fs::read_to_string(dir.join("notes.txt")).unwrap(), "keep");
        fs::remove_dir_all(dir).unwrap();
    }
}
