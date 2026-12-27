//! Notices a new desktop picture that no `WM_SETTINGCHANGE` announces.
//!
//! Windows 11 broadcasts nothing when a picture is picked in Settings or set through
//! `IDesktopWallpaper`, but it always keeps a copy of the new one in the Themes folder. It names it
//! under `HKCU\Control Panel\Desktop` too, but tells a packaged app nothing about that key. A new
//! fit alone can leave every file as it is, so its value there is read now and then.

use std::ffi::OsStr;
use std::path::Path;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_EVENT, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
    FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};
use windows::core::{HSTRING, w};

/// One pick writes several files. Explorer names the new picture about 30 ms after the last.
const SETTLE_MS: u32 = 200;
/// How often to read the fit, which takes a few microseconds.
const LOOK_MS: u32 = 2_000;

/// The chosen fit as Windows writes it down, a number of a few digits.
type Fit = [u16; 8];

/// All zero without one.
fn read_fit() -> Fit {
    let mut fit = Fit::default();
    let mut len = size_of::<Fit>() as u32;
    let _ = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Control Panel\Desktop"),
            w!("WallpaperStyle"),
            RRF_RT_REG_SZ,
            None,
            Some(fit.as_mut_ptr().cast()),
            Some(&mut len),
        )
    };
    fit
}

struct Event(HANDLE);
// Win32 events can be waited on and signaled concurrently from any thread.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Event {
    fn new() -> Result<Self, String> {
        unsafe { CreateEventW(None, false, false, None) }
            .map(Self)
            .map_err(|err| format!("CreateEventW failed: {err}"))
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        if let Err(err) = unsafe { CloseHandle(self.0) } {
            eprintln!("CloseHandle on wallpaper watch event failed: {err}");
        }
    }
}

/// Signaled while the folder has a change that `next` has not taken yet.
struct Changes(HANDLE);
// The handle can be waited on from any thread.
unsafe impl Send for Changes {}

impl Changes {
    fn first(folder: &OsStr) -> Result<Self, String> {
        unsafe {
            FindFirstChangeNotificationW(
                &HSTRING::from(folder),
                true,
                FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE,
            )
        }
        .map(Self)
        .map_err(|err| format!("FindFirstChangeNotificationW failed: {err}"))
    }

    fn next(&self) -> Result<(), String> {
        unsafe { FindNextChangeNotification(self.0) }
            .map_err(|err| format!("FindNextChangeNotification failed: {err}"))
    }
}

impl Drop for Changes {
    fn drop(&mut self) {
        if let Err(err) = unsafe { FindCloseChangeNotification(self.0) } {
            eprintln!("FindCloseChangeNotification failed: {err}");
        }
    }
}

/// Watches the desktop picture until dropped.
pub struct Watch {
    stop: Arc<Event>,
    thread: Option<JoinHandle<()>>,
}

impl Watch {
    /// Calls `on_change` from its own thread after the desktop picture may have changed.
    pub fn start(on_change: impl Fn() + Send + 'static) -> Result<Self, String> {
        let roaming = std::env::var_os("APPDATA").ok_or("APPDATA is not set")?;
        Self::start_in(
            &Path::new(&roaming).join(r"Microsoft\Windows\Themes"),
            read_fit,
            on_change,
        )
    }

    fn start_in(
        folder: &Path,
        fit: impl Fn() -> Fit + Send + 'static,
        on_change: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        let changes = Changes::first(folder.as_os_str())?;
        let stop = Arc::new(Event::new()?);
        let thread_stop = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("mistle-wallpaper-watch".to_owned())
            .spawn(move || {
                if let Err(err) = run(&changes, &thread_stop, fit, on_change) {
                    eprintln!("Desktop wallpaper watch stopped: {err}");
                }
            })
            .map_err(|err| format!("failed to spawn wallpaper watch thread: {err}"))?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };
        if let Err(err) = unsafe { SetEvent(self.stop.0) } {
            eprintln!("SetEvent on wallpaper watch failed: {err}");
            return;
        }
        if thread.join().is_err() {
            eprintln!("wallpaper watch thread panicked");
        }
    }
}

fn run(
    changes: &Changes,
    stop: &Event,
    fit: impl Fn() -> Fit,
    on_change: impl Fn(),
) -> Result<(), String> {
    const STOP: WAIT_EVENT = WAIT_OBJECT_0;
    const CHANGED: WAIT_EVENT = WAIT_EVENT(WAIT_OBJECT_0.0 + 1);

    let mut last = fit();
    let mut wait_ms = LOOK_MS;
    loop {
        match unsafe { WaitForMultipleObjects(&[stop.0, changes.0], false, wait_ms) } {
            CHANGED => {
                changes.next()?;
                wait_ms = SETTLE_MS;
            }
            WAIT_TIMEOUT => {
                let now = fit();
                if wait_ms == SETTLE_MS || now != last {
                    on_change();
                }
                (last, wait_ms) = (now, LOOK_MS);
            }
            STOP => return Ok(()),
            other => return Err(format!("waiting failed: {:#x}", other.0)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU16, Ordering::Relaxed};
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::Duration;

    use super::*;

    struct TempFolder(PathBuf);

    impl TempFolder {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("mistle-wallpaper-watch-{}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempFolder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn reports_a_burst_of_writes_or_a_new_fit_once_and_keeps_watching() {
        let folder = TempFolder::new();
        fs::create_dir_all(folder.0.join("CachedFiles")).unwrap();
        let chosen = Arc::new(AtomicU16::new(10));
        let fit = {
            let chosen = Arc::clone(&chosen);
            move || [chosen.load(Relaxed); 8]
        };
        let (tx, rx) = mpsc::channel();
        let watch = Watch::start_in(&folder.0, fit, move || tx.send(()).unwrap()).unwrap();
        let heard_once = || {
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
            let quiet = Duration::from_millis(u64::from(LOOK_MS) + 500);
            assert_eq!(rx.recv_timeout(quiet), Err(RecvTimeoutError::Timeout));
        };
        for files in [
            ["slideshow.ini", "TranscodedWallpaper"],
            [r"CachedFiles\POS2.jpg", r"CachedFiles\POS4.jpg"],
        ] {
            for file in files {
                fs::write(folder.0.join(file), file).unwrap();
            }
            heard_once();
        }
        // A new fit alone.
        chosen.store(6, Relaxed);
        heard_once();
        drop(watch);
        assert_eq!(rx.recv(), Err(mpsc::RecvError), "the thread has ended");
    }

    #[test]
    fn the_fit_is_read_from_the_registry() {
        let fit = read_fit();
        let digits = fit.iter().take_while(|&&c| c != 0);
        assert!(digits.clone().count() > 0 && digits.copied().all(|c| (48..58).contains(&c)));
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let missing = std::env::temp_dir().join("mistle-wallpaper-watch-missing");
        assert!(Watch::start_in(&missing, read_fit, || {}).is_err());
    }
}
