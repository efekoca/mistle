//! The windows go and return through the shell, which keeps their order and state. Behind a window
//! that was switched to, or when Explorer has restarted and forgotten them, they return one by one
//! instead. The taskbar hides itself and the icons' list is hidden where it is.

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
    FindWindowExW, GetForegroundWindow, GetShellWindow, IsWindowVisible, SW_HIDE, SW_SHOWNA,
    SetTimer, ShowWindowAsync,
};
use windows::core::{PCWSTR, w};

use super::{Touched, marker};
use crate::{displays, tracking};

const HOTKEY: i32 = 1;
/// The windows leave one after the other, and one of them may come to the front on the way.
const SETTLE: Duration = Duration::from_secs(1);
/// A window may take a while to rise after the switch to it, and an app to show its first one: how
/// often to look again, in ms, and how many times.
const RISE: u32 = 300;
const LOOKS: u32 = 10;
/// How long the floor may wait for the taskbar to slide away.
const SLIDE: Duration = Duration::from_secs(5);

struct Away {
    control: HWND,
    /// Whether no other app had the key.
    esc: bool,
    since: Instant,
    restored: HWND,
    /// The windows that were on show, the front one first.
    windows: Vec<HWND>,
    /// The desktop of the Explorer that minimised them.
    shell: HWND,
    /// How many times more to look whether the app that was switched to has come up.
    looks: u32,
    touched: Touched,
    marker: PathBuf,
}

thread_local! {
    static AWAY: RefCell<Option<Away>> = const { RefCell::new(None) };
}

pub(crate) fn active() -> bool {
    AWAY.with_borrow(Option::is_some)
}

/// Whether Esc brings everything back.
pub(crate) fn hears_esc() -> bool {
    AWAY.with_borrow(|away| away.as_ref().is_some_and(|away| away.esc))
}

/// Hides everything; `control` hears Esc from now on, if it can.
pub(crate) fn start(control: HWND, settings: &Path) {
    if active() {
        return;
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
        return;
    }
    let windows: Vec<_> = tracking::app_windows().into_iter().map(|w| w.0).collect();
    if !windows.is_empty() {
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
        esc: heard.is_ok(),
        since: Instant::now(),
        restored: HWND::default(),
        windows,
        shell: unsafe { GetShellWindow() },
        looks: 0,
        touched,
        marker,
    }));
}

/// Whether an app that came to the front ends it. A window that was minimised may still be on its
/// way up, and an app may not show its first one yet, so `timer` asks `control` to look again.
/// `switched` tells that another window has just come to the front.
pub(crate) fn follow(timer: usize, switched: bool, restored: Option<HWND>) -> bool {
    let control = AWAY.with_borrow_mut(|away| {
        let away = away.as_mut()?;
        // The foreground and restore events can arrive in either order. During minimisation
        // only a window that came back up can distinguish a switch from one left on screen.
        if let Some(hwnd) = restored {
            away.restored = hwnd;
        }
        if (restored.is_some() || away.since.elapsed() <= SETTLE)
            && (away.restored.is_invalid() || unsafe { GetForegroundWindow() } != away.restored)
        {
            return None;
        }
        if switched {
            away.looks = LOOKS;
        }
        Some((away.control, away.looks > 0))
    });
    let Some((control, again)) = control else {
        return false;
    };
    let ends = tracking::app_in_front();
    if again && !ends {
        AWAY.with_borrow_mut(|away| {
            if let Some(away) = away {
                away.looks -= 1;
            }
        });
        unsafe { SetTimer(Some(control), timer, RISE, None) };
    }
    ends
}

/// While the taskbar that is to hide still shows, how long what stands on it may wait for it to
/// leave, in ms.
pub(crate) fn taskbar_leaving() -> Option<u32> {
    let left = AWAY.with_borrow(|away| {
        let away = away.as_ref().filter(|a| a.touched.taskbar)?;
        SLIDE.checked_sub(away.since.elapsed())
    })?;
    displays::taskbar_shows().then_some(left.as_millis() as u32)
}

/// Brings everything back.
pub(crate) fn end() {
    let Some(away) = AWAY.take() else { return };
    if let Err(err) = unsafe { UnregisterHotKey(Some(away.control), HOTKEY) } {
        eprintln!("UnregisterHotKey(Esc) failed: {err}");
    }
    let chosen = tracking::app_in_front().then(|| unsafe { GetForegroundWindow() });
    restore(away.touched, &away.marker);
    if let Some(chosen) = chosen {
        // The shell would activate one of the others over the one the user switched to.
        tracking::return_behind(&away.windows, Some(chosen));
    } else if unsafe { GetShellWindow() } != away.shell {
        tracking::return_behind(&away.windows, None);
    } else if !away.windows.is_empty() {
        minimise(false);
    }
}

/// Brings back what a run that ended early left hidden, or what Explorer was not there to show.
pub(crate) fn repair(settings: &Path) {
    let marker = marker(settings);
    if let Some(touched) = Touched::load(&marker) {
        restore(touched, &marker);
    }
}

fn restore(touched: Touched, marker: &Path) {
    let mut pending = touched;
    if touched.icons
        && let Some(list) = icons()
    {
        pending.icons = !unsafe { ShowWindowAsync(list, SW_SHOWNA) }.as_bool();
    }
    if touched.taskbar {
        displays::hide_taskbar(false);
        // Explorer may have kept it hiding for when it returns.
        pending.taskbar = displays::taskbar().is_invalid() || displays::taskbar_hides();
        if pending.taskbar {
            eprintln!("The taskbar still hides; trying again when it or Mistle restarts");
        }
    }
    if pending != Touched::default() {
        if pending != touched
            && let Err(err) = pending.save(marker)
        {
            eprintln!("Could not note what is hidden: {err}");
        }
    } else if let Err(err) = fs::remove_file(marker) {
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
        let _ = (icons(), tracking::app_windows(), tracking::app_in_front());
        assert!(!active() && !follow(0, true, None) && taskbar_leaving().is_none());
        end();
    }
}
