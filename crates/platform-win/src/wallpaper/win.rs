//! Win32/COM `IDesktopWallpaper` implementation (apartment-threaded caller).

use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use effects_core::wallpaper::schedule::TimeOfDay;
use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::{
    DESKTOP_WALLPAPER_POSITION, DWPOS_FILL, DesktopWallpaper, IDesktopWallpaper,
};
use windows::core::{PCWSTR, PWSTR, w};

use super::{
    Backend, DWPOS_FILL_VAL, DesktopMonitor, Library, Manager, can_show, clean_win_path, is_lost,
    named, themes_folder,
};
use crate::geometry::PixelRect;

const _: () = assert!(DWPOS_FILL.0 as u32 == DWPOS_FILL_VAL);

const HRESULT_RPC_S_SERVER_UNAVAILABLE: i32 = 0x8007_06BAu32 as i32;
const HRESULT_RPC_S_CALL_FAILED: i32 = 0x8007_06BEu32 as i32;
const HRESULT_RPC_S_CALL_FAILED_DNE: i32 = 0x8007_06BFu32 as i32;
const HRESULT_RPC_E_DISCONNECTED: i32 = 0x8001_0108u32 as i32;
const HRESULT_CO_E_OBJNOTCONNECTED: i32 = 0x8004_01FDu32 as i32;

/// True when an `IDesktopWallpaper` COM error indicates the out-of-process `explorer.exe`
/// server restarted or disconnected so re-instantiating `CLSID_DesktopWallpaper` can recover.
pub(crate) fn is_rpc_disconnected_hresult(hr: i32) -> bool {
    matches!(
        hr,
        HRESULT_RPC_S_SERVER_UNAVAILABLE
            | HRESULT_RPC_S_CALL_FAILED
            | HRESULT_RPC_S_CALL_FAILED_DNE
            | HRESULT_RPC_E_DISCONNECTED
            | HRESULT_CO_E_OBJNOTCONNECTED
    )
}

// CoUninitialize must run on the thread that called CoInitializeEx, so keep this !Send and !Sync.
pub(crate) struct ComApartment(bool, PhantomData<*const ()>);

impl ComApartment {
    pub(crate) fn enter_sta() -> Result<Self, String> {
        // SAFETY: Pair `S_OK`/`S_FALSE` with `CoUninitialize` on Drop; never uninitialize on `RPC_E_CHANGED_MODE`.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        match hr {
            S_OK | S_FALSE => Ok(Self(true, PhantomData)),
            RPC_E_CHANGED_MODE => {
                eprintln!(
                    "CoInitializeEx(STA) returned RPC_E_CHANGED_MODE; continuing with existing apartment"
                );
                Ok(Self(false, PhantomData))
            }
            _ => Err(format!("CoInitializeEx(STA) failed: 0x{:08x}", hr.0)),
        }
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Matches a preceding `S_OK`/`S_FALSE` `CoInitializeEx` on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

fn take_pwstr(raw: PWSTR) -> Option<String> {
    if raw.is_null() {
        return None;
    }
    // SAFETY: `raw` is a CoTaskMem-allocated NUL-terminated UTF-16 string from `IDesktopWallpaper`.
    let text = String::from_utf16_lossy(unsafe { raw.as_wide() });
    // SAFETY: Frees the buffer owned by `raw`.
    unsafe { CoTaskMemFree(Some(raw.0.cast())) };
    Some(text)
}

fn encode_wide_z(text: &str) -> Result<Vec<u16>, String> {
    if text.contains('\0') {
        return Err("Win32 string contains an interior NUL.".into());
    }
    Ok(text.encode_utf16().chain([0]).collect())
}

/// What `look` finds, unless it takes longer than `LOOK`.
fn soon<T: Send + 'static>(look: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    /// A share that is away can take half a minute to say so.
    const LOOK: Duration = Duration::from_secs(2);
    let (tell, told) = mpsc::channel();
    thread::spawn(move || tell.send(look()));
    told.recv_timeout(LOOK).ok()
}

/// The picture that comes with Windows. With an empty name it would choose the last one of the whole
/// desktop, which can be ours.
fn windows_own() -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let own = format!(r"{root}\Web\Wallpaper\Windows\img0.jpg");
    if Path::new(&own).is_file() {
        own
    } else {
        String::new()
    }
}

/// Windows takes about a third of a second to put a picture up. A busy one takes longer.
const SETTLE: Duration = Duration::from_secs(1);

pub struct DesktopWallpaperBackend {
    // Field order matters: `desktop` must drop before `_com` calls `CoUninitialize`.
    desktop: RefCell<IDesktopWallpaper>,
    themes: Option<PathBuf>,
    last_picture: Cell<Option<Instant>>,
    _com: ComApartment,
}

impl DesktopWallpaperBackend {
    fn create_proxy() -> Result<IDesktopWallpaper, String> {
        // SAFETY: COM is initialized on this STA thread.
        unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
            .map_err(|e| format!("CoCreateInstance(DesktopWallpaper) failed: {e}"))
    }

    pub fn open() -> Result<Self, String> {
        let com = ComApartment::enter_sta()?;
        let desktop = Self::create_proxy()?;
        Ok(Self {
            desktop: RefCell::new(desktop),
            themes: themes_folder(),
            last_picture: Cell::new(None),
            _com: com,
        })
    }

    fn reconnect(&self) -> Result<IDesktopWallpaper, String> {
        let fresh = Self::create_proxy()?;
        *self.desktop.borrow_mut() = fresh.clone();
        Ok(fresh)
    }

    fn call_with_reconnect<T>(
        &self,
        op: impl Fn(&IDesktopWallpaper) -> windows::core::Result<T>,
    ) -> windows::core::Result<T> {
        // Clone the COM reference out of `RefCell` so no borrow is held across COM re-entrancy.
        let proxy = self.desktop.borrow().clone();
        match op(&proxy) {
            Err(err) if is_rpc_disconnected_hresult(err.code().0) => match self.reconnect() {
                Ok(fresh) => op(&fresh),
                Err(_) => Err(err),
            },
            other => other,
        }
    }

    fn shows_pictures(&self) -> Result<bool, String> {
        // SAFETY: `desktop` is valid on the owning STA thread.
        self.call_with_reconnect(|desktop| unsafe { desktop.GetStatus() })
            .map(|status| status.0 != 0)
            .map_err(|e| format!("IDesktopWallpaper::GetStatus failed: {e}"))
    }

    fn read_monitors(&self) -> Result<Vec<DesktopMonitor>, String> {
        let count = self
            .call_with_reconnect(|desktop| unsafe { desktop.GetMonitorDevicePathCount() })
            .map_err(|e| format!("IDesktopWallpaper::GetMonitorDevicePathCount failed: {e}"))?;
        let desktop = self.desktop.borrow().clone();
        let mut out = Vec::with_capacity(count as usize);
        for index in 0..count {
            // SAFETY: `index < count`; returned `PWSTR` is freed by `take_pwstr`.
            let raw_id = match unsafe { desktop.GetMonitorDevicePathAt(index) } {
                Ok(ptr) => ptr,
                Err(e) => {
                    eprintln!("IDesktopWallpaper::GetMonitorDevicePathAt({index}) failed: {e}");
                    continue;
                }
            };
            // Windows names no monitor while none is connected.
            let Some(id) = take_pwstr(raw_id).filter(|id| !id.is_empty()) else {
                continue;
            };
            let Ok(id_wide) = encode_wide_z(&id) else {
                continue;
            };
            let id_pcwstr = PCWSTR(id_wide.as_ptr());

            // Disconnected monitor paths routinely remain in `GetMonitorDevicePathAt` and fail
            // `GetMonitorRECT` or return an empty RECT.
            // SAFETY: `id_pcwstr` points to a NUL-terminated UTF-16 buffer.
            let rect = unsafe { desktop.GetMonitorRECT(id_pcwstr) }
                .ok()
                .map(|r| PixelRect::new(r.left, r.top, r.right, r.bottom))
                .filter(|r| !r.is_empty());

            // SAFETY: `id_pcwstr` is NUL-terminated UTF-16.
            let wallpaper = match unsafe { desktop.GetWallpaper(id_pcwstr) } {
                Ok(ptr) => take_pwstr(ptr),
                Err(e) => {
                    if rect.is_some() {
                        eprintln!("IDesktopWallpaper::GetWallpaper({id}) failed: {e}");
                    }
                    None
                }
            };
            out.push(DesktopMonitor {
                id,
                rect,
                wallpaper,
            });
        }
        Ok(out)
    }
}

impl Backend for DesktopWallpaperBackend {
    fn monitors(&self) -> Result<Vec<DesktopMonitor>, String> {
        let look = |anew| {
            if anew {
                self.reconnect()?;
            }
            self.read_monitors()
        };
        named(look, || {
            let shown = self.shows_pictures();
            shown.inspect_err(|err| eprintln!("{err}")).unwrap_or(true)
        })
    }

    fn set_wallpaper(&self, monitor_id: &str, path: &str) -> Result<(), String> {
        let cleaned = if path.is_empty() {
            windows_own()
        } else {
            clean_win_path(path)
        };
        let id_wide = encode_wide_z(monitor_id)?;
        let path_wide = encode_wide_z(&cleaned)?;
        // SAFETY: Both pointers are NUL-terminated UTF-16 buffers valid for the call.
        self.call_with_reconnect(|desktop| unsafe {
            desktop.SetWallpaper(PCWSTR(id_wide.as_ptr()), PCWSTR(path_wide.as_ptr()))
        })
        .map_err(|e| format!("IDesktopWallpaper::SetWallpaper failed: {e}"))?;
        self.last_picture.set(Some(Instant::now()));
        Ok(())
    }

    fn whole_desktop(&self) -> Option<String> {
        // Without a name Windows tells a picture only while every monitor shows the same one.
        // SAFETY: The empty name is a NUL-terminated literal. `take_pwstr` frees the result.
        self.call_with_reconnect(|desktop| unsafe { desktop.GetWallpaper(w!("")) })
            .inspect_err(|err| {
                eprintln!("IDesktopWallpaper::GetWallpaper for the whole desktop failed: {err}");
            })
            .ok()
            .and_then(take_pwstr)
    }

    fn set_whole_desktop(&self, path: &str) -> Result<(), String> {
        let path_wide = encode_wide_z(&clean_win_path(path))?;
        // SAFETY: The path is a NUL-terminated UTF-16 buffer valid for the call. No monitor stands
        // for all of them.
        self.call_with_reconnect(|desktop| unsafe {
            desktop.SetWallpaper(PCWSTR::null(), PCWSTR(path_wide.as_ptr()))
        })
        .map_err(|e| format!("IDesktopWallpaper::SetWallpaper for the whole desktop failed: {e}"))
    }

    fn show_no_picture(&self) -> Result<(), String> {
        // SAFETY: `desktop` is valid on the owning STA thread.
        self.call_with_reconnect(|desktop| unsafe { desktop.Enable(false) })
            .map_err(|e| format!("IDesktopWallpaper::Enable failed: {e}"))?;
        let asked = Instant::now();
        // Until then Windows goes on naming the pictures.
        while self.shows_pictures()? {
            if asked.elapsed() >= SETTLE {
                return Err("Windows kept its pictures.".into());
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }

    fn settling(&self) -> Option<Duration> {
        SETTLE
            .checked_sub(self.last_picture.get()?.elapsed())
            .filter(|rest| !rest.is_zero())
    }

    fn position(&self) -> Result<u32, String> {
        // SAFETY: `desktop` is valid on the owning STA thread.
        let pos = self
            .call_with_reconnect(|desktop| unsafe { desktop.GetPosition() })
            .map_err(|e| format!("IDesktopWallpaper::GetPosition failed: {e}"))?;
        u32::try_from(pos.0).map_err(|_| format!("unexpected DESKTOP_WALLPAPER_POSITION {}", pos.0))
    }

    fn set_position(&self, position: u32) -> Result<(), String> {
        let raw = i32::try_from(position)
            .map_err(|_| format!("invalid DESKTOP_WALLPAPER_POSITION {position}"))?;
        // SAFETY: `desktop` is valid on the owning STA thread.
        self.call_with_reconnect(|desktop| unsafe {
            desktop.SetPosition(DESKTOP_WALLPAPER_POSITION(raw))
        })
        .map_err(|e| format!("IDesktopWallpaper::SetPosition({position}) failed: {e}"))
    }

    fn can_show(&self, path: &str) -> bool {
        can_show(path, self.themes.as_deref())
    }

    fn is_lost(&self, path: &str) -> bool {
        let (path, themes) = (path.to_owned(), self.themes.clone());
        soon(move || is_lost(&path, themes.as_deref())).unwrap_or(false)
    }
}

pub fn local_time_now() -> TimeOfDay {
    // SAFETY: Returns local wall-clock `SYSTEMTIME` by value.
    let st = unsafe { GetLocalTime() };
    TimeOfDay::from_hms(st.wHour as u8, st.wMinute as u8, st.wSecond as u8).unwrap_or_default()
}

pub type WinManager = Manager<DesktopWallpaperBackend>;

impl WinManager {
    pub fn open(library: Library) -> Result<Self, String> {
        Ok(Self::new(library, DesktopWallpaperBackend::open()?))
    }
}

#[cfg(test)]
mod tests {
    use effects_core::wallpaper::schedule::SECONDS_PER_DAY;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CLASSES_ROOT, KEY_READ, RegCloseKey, RegOpenKeyExW,
    };
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    use windows::core::HSTRING;

    use super::*;
    use crate::wallpaper::{MonitorTarget, match_monitors};

    fn desktop_wallpaper_skip_reason() -> Option<&'static str> {
        let mut session = 0u32;
        if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) }.is_ok() && session == 0
        {
            return Some(
                "IDesktopWallpaper requires an interactive desktop session (running in Session 0)",
            );
        }

        let has_window =
            |class| unsafe { FindWindowW(class, PCWSTR::null()) }.is_ok_and(|h| !h.0.is_null());
        if !has_window(w!("Progman")) && !has_window(w!("Shell_TrayWnd")) {
            return Some(
                "IDesktopWallpaper requires an active Explorer desktop shell (no Progman or Shell_TrayWnd)",
            );
        }

        let subkey = HSTRING::from(format!("CLSID\\{{{DesktopWallpaper:?}}}"));
        let mut hkey = HKEY::default();
        if unsafe { RegOpenKeyExW(HKEY_CLASSES_ROOT, &subkey, None, KEY_READ, &mut hkey) }
            == ERROR_SUCCESS
        {
            let _ = unsafe { RegCloseKey(hkey) };
            None
        } else {
            Some("DesktopWallpaper COM class is not registered on this host")
        }
    }

    #[test]
    fn rpc_disconnected_classifier_matches_explorer_restart_hresults_only() {
        for hr in [
            HRESULT_RPC_S_SERVER_UNAVAILABLE,
            HRESULT_RPC_S_CALL_FAILED,
            HRESULT_RPC_S_CALL_FAILED_DNE,
            HRESULT_RPC_E_DISCONNECTED,
            HRESULT_CO_E_OBJNOTCONNECTED,
        ] {
            assert!(is_rpc_disconnected_hresult(hr), "0x{:08X}", hr as u32);
        }
        for other in [
            0i32,
            0x8000_4005u32 as i32, // E_FAIL
            0x8007_0005u32 as i32, // E_ACCESSDENIED
            0x8001_010Du32 as i32, // RPC_E_CANTCALLOUT_ININPUTSYNCCALL
        ] {
            assert!(
                !is_rpc_disconnected_hresult(other),
                "0x{:08X}",
                other as u32
            );
        }
    }

    #[test]
    fn reads_current_wallpaper_without_changing_it() {
        assert!(local_time_now().seconds() < SECONDS_PER_DAY);
        if let Some(reason) = desktop_wallpaper_skip_reason() {
            eprintln!("skipped: {reason}");
            return;
        }

        let backend = DesktopWallpaperBackend::open().expect("open IDesktopWallpaper");
        let monitors = backend.monitors().expect("read monitor wallpapers");
        assert!(!monitors.is_empty() && monitors.iter().all(|m| !m.id.is_empty()));
        let pos = backend.position().expect("read wallpaper position");
        assert!(pos <= 5, "unexpected DESKTOP_WALLPAPER_POSITION {pos}");

        let live_monitors = crate::displays::monitors();
        let resolved = crate::displays::resolve_monitor_keys(
            &effects_core::screens::DisplayKeys::default(),
            &[],
            &live_monitors,
        );
        let live = MonitorTarget::from_resolved(&resolved);
        let (pairs, has_duplicates) = match_monitors(&live, &monitors);
        assert!(!has_duplicates && !live.is_empty());
        assert_eq!(pairs.len(), live.len(), "{live:?} {monitors:?}");
        let unread = pairs.iter().any(|&(_, i)| monitors[i].wallpaper.is_none());
        assert!(!unread, "{monitors:?}");
    }
}
