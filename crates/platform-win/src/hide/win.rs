//! The windows go and return through the shell, which keeps their order and state; the taskbar
//! hides itself and the icons' list is hidden where it is.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE,
};
use windows::Win32::UI::Shell::{IShellDispatch, Shell};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, IsWindowVisible, SW_HIDE, SW_SHOWNA, SetTimer, ShowWindowAsync,
};
use windows::core::{PCWSTR, w};

use super::{Touched, marker};
use crate::{displays, tracking};

const HOTKEY: i32 = 1;
/// The windows leave one after the other, and one of them may come to the front on the way.
const SETTLE: Duration = Duration::from_secs(1);
/// How long a minimised window may take to rise after the switch to it, in ms.
const RISE: u32 = 300;

struct Away {
    control: HWND,
    since: Instant,
    /// Whether there were windows to minimise.
    windows: bool,
    touched: Touched,
    marker: PathBuf,
}

thread_local! {
    static AWAY: RefCell<Option<Away>> = const { RefCell::new(None) };
}

pub(crate) fn active() -> bool {
    AWAY.with_borrow(Option::is_some)
}

/// Hides everything; `control` hears Esc from now on. Returns whether it can.
pub(crate) fn start(control: HWND, settings: &Path) -> bool {
    if active() {
        return false;
    }
    let icons = icons().filter(|&list| unsafe { IsWindowVisible(list) }.as_bool());
    let marker = marker(settings);
    // What could not be brought back the last time is still ours.
    let kept = Touched::load(&marker).unwrap_or_default();
    let touched = Touched {
        taskbar: kept.taskbar || !displays::taskbar_hides(),
        icons: kept.icons || icons.is_some(),
    };
    if let Err(err) = touched.save(&marker) {
        eprintln!("Could not note what is hidden: {err}");
        return false;
    }
    let windows = tracking::any_app_window();
    if windows {
        minimise(true);
    }
    if let Some(list) = icons {
        let _ = unsafe { ShowWindowAsync(list, SW_HIDE) };
    }
    if touched.taskbar {
        displays::hide_taskbar(true);
    }
    let heard = unsafe { RegisterHotKey(Some(control), HOTKEY, MOD_NOREPEAT, VK_ESCAPE.0.into()) };
    if let Err(err) = &heard {
        eprintln!("RegisterHotKey(Esc) failed: {err}");
    }
    AWAY.set(Some(Away {
        control,
        since: Instant::now(),
        windows,
        touched,
        marker,
    }));
    heard.is_ok()
}

/// Whether an app that came to the front ends it. A window that was minimised may still be on its
/// way up, so `timer` asks `control` to look again.
pub(crate) fn follow(timer: Option<usize>) -> bool {
    let control = AWAY.with_borrow(|away| {
        let away = away.as_ref().filter(|a| a.since.elapsed() > SETTLE);
        away.map(|a| a.control)
    });
    let ends = control.is_some() && tracking::app_in_front();
    if let Some(timer) = timer.filter(|_| control.is_some() && !ends) {
        unsafe { SetTimer(control, timer, RISE, None) };
    }
    ends
}

/// Brings everything back.
pub(crate) fn end() {
    let Some(away) = AWAY.take() else { return };
    if let Err(err) = unsafe { UnregisterHotKey(Some(away.control), HOTKEY) } {
        eprintln!("UnregisterHotKey(Esc) failed: {err}");
    }
    restore(away.touched, &away.marker);
    if away.windows {
        minimise(false);
    }
}

/// Brings back what a run that ended early left hidden.
pub(crate) fn repair(settings: &Path) {
    let marker = marker(settings);
    if let Some(touched) = Touched::load(&marker) {
        restore(touched, &marker);
    }
}

fn restore(touched: Touched, marker: &Path) {
    if touched.icons
        && let Some(list) = icons()
    {
        let _ = unsafe { ShowWindowAsync(list, SW_SHOWNA) };
    }
    if touched.taskbar {
        displays::hide_taskbar(false);
        if displays::taskbar_hides() {
            eprintln!("The taskbar still hides; trying again at the next start");
            return;
        }
    }
    if let Err(err) = fs::remove_file(marker) {
        eprintln!("Could not remove {}: {err}", marker.display());
    }
}

/// Minimises every window as Win+M does, or undoes it.
fn minimise(on: bool) {
    let done = unsafe {
        CoCreateInstance::<_, IShellDispatch>(&Shell, None, CLSCTX_INPROC_SERVER).and_then(
            |shell| {
                if on {
                    shell.MinimizeAll()
                } else {
                    shell.UndoMinimizeALL()
                }
            },
        )
    };
    if let Err(err) = done {
        eprintln!("The shell could not move the windows: {err}");
    }
}

/// The list with the desktop's icons, in Explorer's `Progman` or one of its `WorkerW` windows.
fn icons() -> Option<HWND> {
    let find = |parent: Option<HWND>, after: Option<HWND>, class: PCWSTR| {
        unsafe { FindWindowExW(parent, after, class, PCWSTR::null()) }
            .ok()
            .filter(|window| !window.is_invalid())
    };
    let view = |host| find(Some(host), None, w!("SHELLDLL_DefView"));
    let mut worker = None;
    let view = find(None, None, w!("Progman")).and_then(view).or_else(|| {
        loop {
            worker = Some(find(None, worker, w!("WorkerW"))?);
            if let Some(view) = worker.and_then(view) {
                return Some(view);
            }
        }
    })?;
    find(Some(view), None, w!("SysListView32"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looking_for_icons_and_apps_changes_nothing() {
        let _ = (
            icons(),
            tracking::any_app_window(),
            tracking::app_in_front(),
        );
        assert!(!active() && !follow(None));
        end();
    }
}
