//! Notices a new desktop picture that no `WM_SETTINGCHANGE` announces.
//!
//! Windows 11 broadcasts nothing when a picture is picked in Settings or set through
//! `IDesktopWallpaper`, but it always keeps a copy of the new one in the Themes folder, and one that
//! has the chosen fit in a folder below. It names it under `HKCU\Control Panel\Desktop` too, but
//! tells a packaged app nothing about that key.

use std::ffi::OsStr;
use std::path::Path;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_EVENT, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
    FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::core::HSTRING;

/// One pick writes several files. Explorer names the new picture about 30 ms after the last.
const SETTLE_MS: u32 = 200;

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
            on_change,
        )
    }

    fn start_in(folder: &Path, on_change: impl Fn() + Send + 'static) -> Result<Self, String> {
        let changes = Changes::first(folder.as_os_str())?;
        let stop = Arc::new(Event::new()?);
        let thread_stop = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("mistle-wallpaper-watch".to_owned())
            .spawn(move || {
                if let Err(err) = run(&changes, &thread_stop, on_change) {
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

fn run(changes: &Changes, stop: &Event, on_change: impl Fn()) -> Result<(), String> {
    const STOP: WAIT_EVENT = WAIT_OBJECT_0;
    const CHANGED: WAIT_EVENT = WAIT_EVENT(WAIT_OBJECT_0.0 + 1);

    let mut wait_ms = INFINITE;
    loop {
        match unsafe { WaitForMultipleObjects(&[stop.0, changes.0], false, wait_ms) } {
            CHANGED => {
                changes.next()?;
                wait_ms = SETTLE_MS;
            }
            WAIT_TIMEOUT => {
                wait_ms = INFINITE;
                on_change();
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
    fn reports_a_burst_of_writes_once_and_keeps_watching() {
        let folder = TempFolder::new();
        fs::create_dir_all(folder.0.join("CachedFiles")).unwrap();
        let (tx, rx) = mpsc::channel();
        let watch = Watch::start_in(&folder.0, move || tx.send(()).unwrap()).unwrap();
        for files in [
            ["slideshow.ini", "TranscodedWallpaper"],
            [r"CachedFiles\POS2.jpg", r"CachedFiles\POS4.jpg"],
        ] {
            for file in files {
                fs::write(folder.0.join(file), file).unwrap();
            }
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(
                rx.recv_timeout(Duration::from_millis(500)),
                Err(RecvTimeoutError::Timeout)
            );
        }
        drop(watch);
        assert_eq!(rx.recv(), Err(mpsc::RecvError), "the thread has ended");
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let missing = std::env::temp_dir().join("mistle-wallpaper-watch-missing");
        assert!(Watch::start_in(&missing, || {}).is_err());
    }
}
