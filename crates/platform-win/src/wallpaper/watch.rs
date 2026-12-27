//! Notices a new desktop picture that no `WM_SETTINGCHANGE` announces.
//!
//! Windows 11 broadcasts nothing when a picture is picked in Settings or set through
//! `IDesktopWallpaper`, but it always keeps a copy of the new one in the Themes folder. It names it
//! under `HKCU\Control Panel\Desktop` too, but tells a packaged app nothing about that key. A new
//! fit alone can leave every file as it is, so its value there is read now and then.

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
/// How often to read the fit and the desktop ID.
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
    fn first(folder: Option<&HSTRING>) -> Result<Self, String> {
        let folder = folder.ok_or("APPDATA is not set")?;
        unsafe {
            FindFirstChangeNotificationW(
                folder,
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
        // Switching between identical pictures can leave the files alone.
        let read = || (read_fit(), super::win::desktops());
        Self::start_in(super::themes_folder().as_deref(), read, on_change)
    }

    fn start_in<T: PartialEq>(
        folder: Option<&Path>,
        read: impl Fn() -> T + Send + 'static,
        on_change: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        let folder = folder.map(|folder| HSTRING::from(folder.as_os_str()));
        let changes = Changes::first(folder.as_ref())
            .inspect_err(|err| eprintln!("Only the wallpaper's fit is watched for now: {err}"))
            .ok();
        let stop = Arc::new(Event::new()?);
        let thread_stop = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("mistle-wallpaper-watch".to_owned())
            .spawn(move || {
                if let Err(err) = run(folder.as_ref(), changes, &thread_stop, read, on_change) {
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

/// Without `changes` the folder is tried again at every look.
fn run<T: PartialEq>(
    folder: Option<&HSTRING>,
    mut changes: Option<Changes>,
    stop: &Event,
    read: impl Fn() -> T,
    on_change: impl Fn(),
) -> Result<(), String> {
    const STOP: WAIT_EVENT = WAIT_OBJECT_0;
    const CHANGED: WAIT_EVENT = WAIT_EVENT(WAIT_OBJECT_0.0 + 1);

    let mut last = read();
    let mut wait_ms = LOOK_MS;
    loop {
        let handles: Vec<_> = [stop.0]
            .into_iter()
            .chain(changes.as_ref().map(|c| c.0))
            .collect();
        match unsafe { WaitForMultipleObjects(&handles, false, wait_ms) } {
            CHANGED => {
                changes = changes.filter(|c| c.next().is_ok());
                wait_ms = SETTLE_MS;
            }
            WAIT_TIMEOUT => {
                let now = read();
                let watched = changes.is_some();
                changes = changes.or_else(|| Changes::first(folder).ok());
                if wait_ms == SETTLE_MS || now != last || changes.is_some() != watched {
                    on_change();
                }
                (last, wait_ms) = (now, LOOK_MS);
            }
            STOP => return Ok(()),
            _ if changes.is_some() => changes = None,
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
        fn new(name: &str) -> Self {
            let name = format!("mistle-wallpaper-watch-{name}-{}", std::process::id());
            let path = std::env::temp_dir().join(name);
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
        let folder = TempFolder::new("burst");
        fs::create_dir_all(folder.0.join("CachedFiles")).unwrap();
        let chosen = Arc::new(AtomicU16::new(10));
        let fit = {
            let chosen = Arc::clone(&chosen);
            move || [chosen.load(Relaxed); 8]
        };
        let (tx, rx) = mpsc::channel();
        let watch = Watch::start_in(Some(&folder.0), fit, move || tx.send(()).unwrap()).unwrap();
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
    fn the_fit_is_watched_without_a_folder() {
        let chosen = Arc::new(AtomicU16::new(4));
        let fit = {
            let chosen = Arc::clone(&chosen);
            move || [chosen.load(Relaxed); 8]
        };
        let (tx, rx) = mpsc::channel();
        let _watch = Watch::start_in(None, fit, move || tx.send(()).unwrap()).unwrap();
        let look = Duration::from_millis(u64::from(LOOK_MS) + 500);
        assert_eq!(rx.recv_timeout(look), Err(RecvTimeoutError::Timeout));
        chosen.store(6, Relaxed);
        rx.recv_timeout(look).unwrap();
    }

    #[test]
    fn the_fit_is_read_from_the_registry() {
        let fit = read_fit();
        let digits = fit.iter().take_while(|&&c| c != 0);
        assert!(digits.clone().count() > 0 && digits.copied().all(|c| (48..58).contains(&c)));
    }

    #[test]
    fn a_missing_folder_is_watched_once_it_is_there() {
        let folder = TempFolder::new("missing");
        fs::remove_dir(&folder.0).unwrap();
        let (tx, rx) = mpsc::channel();
        let fit = || Fit::default();
        let _watch = Watch::start_in(Some(&folder.0), fit, move || tx.send(()).unwrap()).unwrap();
        let look = Duration::from_millis(u64::from(LOOK_MS) + 500);
        assert_eq!(rx.recv_timeout(look), Err(RecvTimeoutError::Timeout));

        fs::create_dir(&folder.0).unwrap();
        rx.recv_timeout(look).unwrap();
        fs::write(folder.0.join("TranscodedWallpaper"), "new").unwrap();
        rx.recv_timeout(look).unwrap();
    }
}
