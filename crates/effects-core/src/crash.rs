//! Local crash reports. Only the process owning the profile may start a session.

use std::any::Any;
use std::borrow::Cow;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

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

    fn is_windows(&self) -> bool {
        self.home.contains('\\') || is_windows_drive(&self.home) || self.os.starts_with("Windows")
    }

    fn redact(&self, text: String) -> String {
        let windows = self.is_windows();
        let text = redact_home(text, &self.home, windows);
        redact_user(text, &self.user, windows)
    }
}

fn is_windows_drive(path: &str) -> bool {
    matches!(path.as_bytes(), [b'A'..=b'Z' | b'a'..=b'z', b':', ..])
}

fn verbatim_unc_prefix_len(path: &str) -> Option<usize> {
    let bytes = path.as_bytes();
    if bytes.len() < 8 {
        return None;
    }
    let verbatim = matches!(&bytes[..4], b"\\\\?\\" | b"//?/");
    let unc = bytes[4..7].eq_ignore_ascii_case(b"UNC") && matches!(bytes[7], b'\\' | b'/');
    (verbatim && unc).then_some(8)
}

fn strip_verbatim(path: &str) -> Cow<'_, str> {
    if let Some(prefix_len) = verbatim_unc_prefix_len(path) {
        return Cow::Owned(format!(r"\\{}", &path[prefix_len..]));
    }
    match path
        .strip_prefix(r"\\?\")
        .or_else(|| path.strip_prefix("//?/"))
    {
        Some(rest) if is_windows_drive(rest) => Cow::Borrowed(rest),
        _ => Cow::Borrowed(path),
    }
}

fn lowercase_chars(text: &str, path_sep: bool) -> Vec<char> {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| if path_sep && c == '\\' { '/' } else { c })
        .collect()
}

fn match_prefix_ci(haystack: &str, needle: &[char], path_sep: bool) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    let mut matched = 0;
    for (idx, ch) in haystack.char_indices() {
        for lc in ch.to_lowercase() {
            let lc = if path_sep && lc == '\\' { '/' } else { lc };
            if matched >= needle.len() || needle[matched] != lc {
                return None;
            }
            matched += 1;
        }
        if matched == needle.len() {
            return Some(idx + ch.len_utf8());
        }
    }
    None
}

fn redact_home(text: String, home: &str, windows: bool) -> String {
    if home.is_empty() {
        return text;
    }
    if !windows {
        return text.replace(home, "~");
    }
    let home = strip_verbatim(home);
    let home = home.trim_end_matches(['/', '\\']);
    let drive_home = is_windows_drive(home);
    let unc_home = home.starts_with(r"\\") || home.starts_with("//");
    if home.is_empty() || (drive_home && home.len() == 2) {
        return text;
    }
    let needle = lowercase_chars(home, true);
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    while pos < text.len() {
        if let Some(len) = match_prefix_ci(&text[pos..], &needle, true) {
            if drive_home && (out.ends_with(r"\\?\") || out.ends_with("//?/")) {
                out.truncate(out.len() - 4);
            }
            out.push('~');
            pos += len;
            continue;
        }
        if unc_home
            && let Some(prefix_len) = verbatim_unc_prefix_len(&text[pos..])
            && let Some(len) = match_prefix_ci(&text[pos + prefix_len..], &needle[2..], true)
        {
            out.push('~');
            pos += prefix_len + len;
            continue;
        }
        let Some(ch) = text[pos..].chars().next() else {
            break;
        };
        out.push(ch);
        pos += ch.len_utf8();
    }
    out
}

fn redact_user(text: String, user: &str, case_insensitive: bool) -> String {
    if user.is_empty() {
        return text;
    }
    // Whole words only: a short user name must not garble symbols that contain it.
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let needle = case_insensitive.then(|| lowercase_chars(user, false));
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    while pos < text.len() {
        let matched = match &needle {
            Some(chars) => match_prefix_ci(&text[pos..], chars, false),
            None => text[pos..].starts_with(user).then_some(user.len()),
        };
        if let Some(len) = matched {
            let end = pos + len;
            if !word(text[..pos].chars().next_back()) && !word(text[end..].chars().next()) {
                out.push_str("[…]");
                pos = end;
                continue;
            }
        }
        let Some(ch) = text[pos..].chars().next() else {
            break;
        };
        out.push(ch);
        pos += ch.len_utf8();
    }
    out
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

/// A damaged marker still reads, as text that is no date.
fn read_marker(path: &Path) -> io::Result<Option<String>> {
    match fs::read(path) {
        Ok(text) => Ok(Some(String::from_utf8_lossy(&text).into_owned())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn write_report(directory: &Path, ms: u64, text: &str) -> io::Result<()> {
    crate::persistence::replace(&report_path(directory, ms), text.as_bytes())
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
        if let Some(last) = read_marker(&marker)?
            && let (previous, build) = last.split_once(' ').unwrap_or((&last, &system.build))
            // Windows can end the running app without warning to update it. That is not a crash.
            && build == system.build
            && previous
                .parse()
                .map_or(true, |previous: u64| latest.is_none_or(|date| date < previous))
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
        let reviewed = read_marker(&directory.join("reviewed"))?
            .and_then(|date| date.trim().parse::<u64>().ok());
        let unreviewed = dates.last().copied().filter(|date| Some(*date) != reviewed);
        fs::write(marker, format!("{started_ms} {}", system.build))?;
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
    fn damaged_files_of_an_earlier_run_do_not_stop_the_reports() {
        for name in ["running", "reviewed", "mistle-501.partial"] {
            let dir = directory("damaged");
            fs::create_dir_all(&dir).unwrap();
            fs::write(report_path(&dir, 500), "old").unwrap();
            fs::write(dir.join("running"), "501 42").unwrap();
            fs::write(dir.join(name), [0xff]).unwrap();
            // The clock is behind the last report.
            assert_eq!(start(&dir, 150).unreviewed(), Some(501), "{name}");
            assert_eq!(reports(&dir).unwrap(), [500, 501]);
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn an_update_that_ends_the_running_app_is_not_a_crash() {
        let dir = directory("update");
        let start = |build: &str, ms| {
            let system = System {
                build: build.into(),
                ..system()
            };
            Reports::start(Some(dir.clone()), system, now(ms))
                .unwrap()
                .unwrap()
        };
        start("1.0.0.0", 100);
        assert_eq!(start("1.0.1.0", 200).unreviewed(), None);
        assert_eq!(start("1.0.1.0", 300).unreviewed(), Some(300));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn measurement_skips_the_marker_and_a_clean_quit_removes_it() {
        let dir = directory("clean");
        let session = start(&dir, 100);
        assert!(Reports::start(None, system(), now(105)).unwrap().is_none());
        assert_eq!(fs::read_to_string(dir.join("running")).unwrap(), "100 42");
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

    #[test]
    fn windows_paths_are_scrubbed_across_case_separators_and_verbatim_prefixes() {
        let dir = directory("windows-redact");
        let _ = fs::remove_dir_all(&dir);
        let win = System {
            version: "1.2.3".into(),
            build: "1.2.3.4".into(),
            os: "Windows 10.0.22631".into(),
            home: r"C:\Users\Alice".into(),
            user: "Alice".into(),
        };
        let session = Reports::start(Some(dir.clone()), win, now(100))
            .unwrap()
            .unwrap();
        session
            .panic(
                now(101),
                Panic {
                    thread: "render",
                    payload: &"missing surface",
                    location: Some((r"c:\users\alice\project\src\lib.rs", 42, 3)),
                    backtrace: Some(
                        &"0: render::draw\n\
                          1: C:\\Users\\Alice\\src\\alice.rs\n\
                          2: C:/Users/ALICE/src/Alice.rs\n\
                          3: \\\\?\\c:\\Users\\alice\\src\\main.rs\n\
                          4: D:\\repos\\alice\\malice\\alice_x\\ALICE\\mod.rs",
                    ),
                },
            )
            .unwrap();
        let text = fs::read_to_string(report_path(&dir, 101)).unwrap();
        for part in [
            "Mistle 1.2.3 (1.2.3.4)",
            "OS: Windows 10.0.22631",
            r"Location: ~\project\src\lib.rs:42:3",
            r"1: ~\src\[…].rs",
            "2: ~/src/[…].rs",
            r"3: ~\src\main.rs",
            r"4: D:\repos\[…]\malice\alice_x\[…]\mod.rs",
        ] {
            assert!(text.contains(part), "{part} missing in {text}");
        }
        assert!(!text.contains("Alice"));
        assert!(!text.contains("ALICE"));
        assert!(!text.contains(r"\alice\"));
        assert!(!text.contains(r"Users\"));
        assert!(!text.contains("Users/"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn windows_redaction_handles_unicode_case_expansion_and_trailing_slashes() {
        let win = System {
            version: "1.0.0".into(),
            build: "dev".into(),
            os: "Windows 10.0.26100".into(),
            home: r"C:\Users\Ömer Kaya\".into(),
            user: "Ömer".into(),
        };
        let input = "İnfo: c:\\users\\ömer kaya\\mistle\\src\\lib.rs D:\\ÖMER\\ömer_x\\lib.rs";
        assert_eq!(
            win.redact(input.into()),
            "İnfo: ~\\mistle\\src\\lib.rs D:\\[…]\\ömer_x\\lib.rs"
        );

        let root_only = System {
            home: r"C:\".into(),
            ..win
        };
        assert_eq!(
            root_only.redact(r"C:\Windows\System32\ntdll.dll".into()),
            r"C:\Windows\System32\ntdll.dll"
        );
    }

    #[test]
    fn windows_unc_and_verbatim_unc_paths_redact_cleanly_while_mac_is_unchanged() {
        assert_eq!(
            strip_verbatim(r"\\?\UNC\server\share\alice"),
            r"\\server\share\alice"
        );
        assert_eq!(
            strip_verbatim(r"\\?\unc\server\share\alice"),
            r"\\server\share\alice"
        );
        assert_eq!(
            strip_verbatim(r"\\?\Unc\server\share\alice"),
            r"\\server\share\alice"
        );
        assert_eq!(
            strip_verbatim("//?/UNC/server/share/alice"),
            r"\\server/share/alice"
        );
        assert_eq!(strip_verbatim(r"\\?\C:\Users\Alice"), r"C:\Users\Alice");
        assert_eq!(strip_verbatim("/Users/alice"), "/Users/alice");

        for home in [
            r"\\server\share\Alice",
            r"\\?\UNC\server\share\Alice\",
            r"\\?\unc\server\share\Alice",
        ] {
            let win = System {
                version: "1.0.0".into(),
                build: "dev".into(),
                os: "Windows 10.0.26100".into(),
                home: home.into(),
                user: "Alice".into(),
            };
            let input = "\
                0: \\\\?\\UNC\\server\\share\\Alice\\src\\main.rs\n\
                1: \\\\?\\unc\\SERVER\\Share\\alice\\src\\Alice.rs\n\
                2: //?/Unc/server/share/ALICE/lib.rs\n\
                3: \\\\server\\share\\alice\\mod.rs\n\
                4: //server/share/ALICE/other.rs\n\
                5: \\\\?\\UNC\\other\\share\\bob\\keep.rs";
            assert_eq!(
                win.redact(input.into()),
                "\
                0: ~\\src\\main.rs\n\
                1: ~\\src\\[…].rs\n\
                2: ~/lib.rs\n\
                3: ~\\mod.rs\n\
                4: ~/other.rs\n\
                5: \\\\?\\UNC\\other\\share\\bob\\keep.rs",
                "home={home:?}"
            );
        }

        let empty_unc = System {
            version: "1.0.0".into(),
            build: "dev".into(),
            os: "Windows 10.0.26100".into(),
            home: r"\\?\UNC\".into(),
            user: String::new(),
        };
        assert_eq!(
            empty_unc.redact(r"\\server\share\file.rs".into()),
            r"\\server\share\file.rs"
        );

        // macOS redaction stays case-sensitive and POSIX-only.
        let mac = System {
            version: "1.0.0".into(),
            build: "42".into(),
            os: "macOS 15.0".into(),
            home: "/Users/alice".into(),
            user: "alice".into(),
        };
        assert_eq!(
            mac.redact("/Users/alice/app /Users/Alice/app Alice alice".into()),
            "~/app /Users/Alice/app Alice […]"
        );
    }
}
