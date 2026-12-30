//! Everything goes over the network with the system's own `curl` or `wget`, and so with its
//! certificates and its fixes.

use std::ffi::OsStr;
use std::ops::Range;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};
use std::{fs, io, thread};

use effects_core::{tr, word};

const AGENT: &str = concat!("Mistle/", env!("CARGO_PKG_VERSION"), " (Linux)");
/// The time the new version gets to say its name.
const TRIAL: Duration = Duration::from_secs(30);

/// `to` a file, or `-` for what the program prints.
fn curl(url: &str, to: &OsStr, longest: u64) -> Command {
    let mut curl = Command::new("curl");
    // First, or the user's own settings for curl count.
    curl.arg("--disable");
    curl.args(["--fail", "--silent", "--show-error", "--location"]);
    if url.starts_with("https:") {
        curl.args(["--proto", "=https"]);
    }
    curl.args(["--connect-timeout", "20", "--speed-limit", "500"]);
    curl.args(["--speed-time", "60", "--max-redirs", "5"]);
    curl.args(["--max-filesize", &longest.to_string()]);
    curl.args(["--user-agent", AGENT, "--output"]);
    curl.arg(to).arg(url);
    curl
}

fn wget(url: &str, to: &OsStr) -> Command {
    let mut wget = Command::new("wget");
    wget.args(["--no-config", "--no-verbose", "--timeout=60", "--tries=2"]);
    wget.args(["--max-redirect=5", "--user-agent", AGENT]);
    if url.starts_with("https:") {
        wget.arg("--https-only");
    }
    wget.arg("--output-document").arg(to).arg(url);
    wget
}

fn run(mut command: Command) -> io::Result<Output> {
    command.stdin(Stdio::null());
    #[cfg(unix)]
    crate::child::heeding(&mut command);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: a plain call, allowed between fork and exec. The download ends with Mistle.
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
    }
    command.output()
}

fn get(url: &str, to: &OsStr, longest: u64) -> Result<Vec<u8>, String> {
    done(
        url,
        match run(curl(url, to, longest)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => run(wget(url, to)),
            ran => ran,
        },
    )
}

fn done(url: &str, ran: io::Result<Output>) -> Result<Vec<u8>, String> {
    let ran = ran.map_err(|e| format!("neither curl nor wget runs: {e}"))?;
    if !ran.status.success() {
        let why = String::from_utf8_lossy(&ran.stderr);
        return Err(format!("{url}: {}", why.trim()));
    }
    Ok(ran.stdout)
}

/// Gets `url`, which is `size` bytes long, into the file `to`.
pub fn file(url: &str, to: &Path, size: u64) -> Result<(), String> {
    get(url, to.as_os_str(), size).map(drop)
}

/// Gets some of the bytes of `url`. Only curl can stop where they end.
pub fn part(url: &str, part: &Range<u64>) -> Result<Vec<u8>, String> {
    let mut curl = curl(url, OsStr::new("-"), part.end - part.start);
    curl.arg("--range")
        .arg(format!("{}-{}", part.start, part.end - 1));
    done(url, run(curl))
}

pub fn text(url: &str, longest: u64) -> Result<String, String> {
    let text = get(url, OsStr::new("-"), longest)?;
    if text.len() as u64 > longest {
        return Err(format!("{url}: {} bytes are too many", text.len()));
    }
    String::from_utf8(text).map_err(|e| format!("{url}: {e}"))
}

/// Has the program at `image` say its version, so that one this system can't run never takes the
/// place of one it can.
pub fn try_out(image: &Path, version: &str) -> Result<(), String> {
    const WONT_RUN: &str =
        word("The new version doesn’t run on this system, so Mistle kept this one.");
    allow_running(image).map_err(|e| super::replacing(image, &e))?;
    let mut trial = Command::new(image);
    trial.arg("--version").stdin(Stdio::null());
    trial.stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(unix)]
    crate::child::heeding(&mut trial);
    let start = Instant::now();
    let mut child = loop {
        match trial.spawn() {
            // Another thread was starting a program while the file was still open for writing.
            Err(e)
                if e.kind() == io::ErrorKind::ExecutableFileBusy
                    && start.elapsed() < Duration::from_secs(2) =>
            {
                thread::sleep(Duration::from_millis(50));
            }
            child => break child.map_err(|_| tr(WONT_RUN))?,
        }
    };
    while start.elapsed() < TRIAL {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            let said = child.wait_with_output().map_err(|e| e.to_string())?;
            let said = String::from_utf8_lossy(&said.stdout).trim().to_owned();
            return match said == format!("Mistle {version}") {
                true => Ok(()),
                false => Err(tr(WONT_RUN).into()),
            };
        }
        thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(tr(WONT_RUN).into())
}

fn allow_running(image: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(image, fs::Permissions::from_mode(0o755))?;
    }
    fs::File::open(image)?.sync_all()
}

/// Opens the download page in the browser.
#[cfg(target_os = "linux")]
pub fn open_page() -> io::Result<()> {
    let mut open = Command::new("xdg-open");
    open.arg(super::PAGE).stdin(Stdio::null());
    let mut child = crate::child::heeding(&mut open).spawn()?;
    thread::spawn(move || child.wait());
    Ok(())
}

/// Becomes the program at `image`, with a name in its environment `told` a value; returns only if
/// that fails.
/// The process stays the same, so whoever started it keeps it.
#[cfg(target_os = "linux")]
pub fn restart(image: &Path, told: Option<(&str, String)>) -> io::Error {
    use std::os::unix::process::CommandExt;
    let mut next = Command::new(image);
    // They belong to the image that ends here.
    for name in ["APPDIR", "APPIMAGE", "ARGV0", "OWD"] {
        next.env_remove(name);
    }
    // The last restart may have set them for this version.
    next.env_remove(crate::home::REOPEN);
    next.env_remove(crate::app::WAITED);
    if let Some((name, value)) = told {
        next.env(name, value);
    }
    crate::child::heeding(&mut next);
    // SAFETY: a plain call. The old image is unmounted once the last of its files is closed, its
    // runtime's own pipe among them.
    unsafe {
        next.pre_exec(|| {
            libc::syscall(
                libc::SYS_close_range,
                3,
                libc::c_uint::MAX,
                libc::CLOSE_RANGE_CLOEXEC,
            );
            Ok(())
        });
    }
    next.exec()
}
