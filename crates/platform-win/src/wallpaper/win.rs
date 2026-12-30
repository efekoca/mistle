//! Win32/COM `IDesktopWallpaper` implementation (apartment-threaded caller).

use std::cell::RefCell;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use effects_core::tr;
use effects_core::wallpaper::schedule::TimeOfDay;
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, RPC_E_CHANGED_MODE, S_FALSE, S_OK,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::{
    DESKTOP_WALLPAPER_POSITION, DWPOS_FILL, DesktopWallpaper, IDesktopWallpaper,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use super::{
    Backend, CHANGED, DWPOS_FILL_VAL, DesktopMonitor, FileState, Library, Manager, SETTLE,
    clean_win_path, file_state, named, named_monitors, same, themes_folder,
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
    format!(r"{root}\Web\Wallpaper\Windows\img0.jpg")
}

fn binary(key: PCWSTR, name: PCWSTR) -> Result<Vec<u8>, String> {
    let mut bytes = 0;
    let get = |data, len: &mut u32| unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_BINARY,
            None,
            data,
            Some(len),
        )
    };
    match get(None, &mut bytes) {
        ERROR_FILE_NOT_FOUND => return Ok(Vec::new()),
        ERROR_SUCCESS => {}
        _ => return Err(CHANGED.into()),
    }
    let mut data = vec![0u8; bytes as usize];
    if get(Some(data.as_mut_ptr().cast()), &mut bytes) != ERROR_SUCCESS
        || bytes as usize != data.len()
    {
        return Err(CHANGED.into());
    }
    Ok(data)
}

/// A short text about the desktop as Windows writes it down, all zero without one.
pub(super) fn desktop_text<const N: usize>(name: PCWSTR) -> [u16; N] {
    let mut text = [0; N];
    let mut len = size_of_val(&text) as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Control Panel\Desktop"),
            name,
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut len),
        )
    };
    if read == ERROR_SUCCESS { text } else { [0; N] }
}

fn until_nul(units: impl Iterator<Item = u16>) -> String {
    let units: Vec<_> = units.take_while(|&unit| unit != 0).collect();
    String::from_utf16_lossy(&units)
}

/// The name of the picture for all displays, or for one of them.
fn recorded(display: &str) -> String {
    let name = HSTRING::from(format!("TranscodedImageCache{display}"));
    let bytes = binary(w!(r"Control Panel\Desktop"), PCWSTR(name.as_ptr())).unwrap_or_default();
    let units = bytes.get(24..).unwrap_or_default().chunks_exact(2);
    until_nul(units.map(|unit| u16::from_le_bytes([unit[0], unit[1]])))
}

pub(super) fn desktops() -> Result<(String, Vec<String>), String> {
    if crate::app::windows_build_number().is_some_and(|build| build < 22_000) {
        return Ok(Default::default());
    }
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops");
    let list = binary(key, w!("VirtualDesktopIDs"))?;
    let ids = list.as_chunks::<16>();
    if !ids.1.is_empty() {
        return Err(CHANGED.into());
    }
    let id = |bytes: &[u8; 16]| format!("{:032X}", u128::from_le_bytes(*bytes));
    let all: Vec<_> = ids.0.iter().map(id).collect();
    if all.len() < 2 {
        return Ok((String::new(), all));
    }
    let current = binary(key, w!("CurrentVirtualDesktop"))?;
    let current = id(current.as_slice().try_into().map_err(|_| CHANGED)?);
    if !all.contains(&current) {
        return Err(CHANGED.into());
    }
    Ok((current, all))
}

pub struct DesktopWallpaperBackend {
    // Field order matters: `desktop` must drop before `_com` calls `CoUninitialize`.
    desktop: RefCell<IDesktopWallpaper>,
    themes: Option<PathBuf>,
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
            _com: com,
        })
    }

    fn reconnect(&self) -> Result<IDesktopWallpaper, String> {
        let fresh = Self::create_proxy()?;
        *self.desktop.borrow_mut() = fresh.clone();
        Ok(fresh)
    }

    fn shows_pictures(&self) -> Result<bool, String> {
        Ok(self.status()? & 1 != 0)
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

    fn read_monitors(&self) -> Result<Vec<DesktopMonitor>, String> {
        let count = self
            .call_with_reconnect(|desktop| unsafe { desktop.GetMonitorDevicePathCount() })
            .map_err(|e| format!("IDesktopWallpaper::GetMonitorDevicePathCount failed: {e}"))?;
        let desktop = self.desktop.borrow().clone();
        let mut out = Vec::with_capacity(count as usize);
        for index in 0..count {
            // SAFETY: `index < count`; returned `PWSTR` is freed by `take_pwstr`.
            let raw_id = unsafe { desktop.GetMonitorDevicePathAt(index) }.map_err(|_| CHANGED)?;
            let id = take_pwstr(raw_id)
                .filter(|id| !id.is_empty())
                .ok_or(CHANGED)?;
            let id_wide = encode_wide_z(&id)?;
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
    fn desktops(&self) -> Result<(String, Vec<String>), String> {
        desktops()
    }

    fn status(&self) -> Result<u32, String> {
        // SAFETY: `desktop` is valid on the owning STA thread.
        self.call_with_reconnect(|desktop| unsafe { desktop.GetStatus() })
            .map(|status| status.0 as u32)
            .map_err(|e| format!("IDesktopWallpaper::GetStatus failed: {e}"))
    }

    fn monitors(&self, pictures: bool) -> Result<Vec<DesktopMonitor>, String> {
        let look = |anew| {
            if anew {
                self.reconnect()?;
            }
            self.read_monitors()
        };
        named_monitors(look, pictures)
    }

    fn recorded(&self) -> String {
        recorded("")
    }

    fn own_recorded(&self) -> Vec<String> {
        (0..16).map(|i| recorded(&format!("_{i:03}"))).collect()
    }

    fn shows_recorded(&self) -> bool {
        // Empty over a colour, and Windows' own copy once displays differ.
        let shown = desktop_text::<260>(w!("WallPaper"));
        same(&until_nul(shown.into_iter()), &self.recorded())
    }

    fn windows_picture(&self) -> String {
        windows_own()
    }

    fn set_wallpaper(&self, monitor_id: &str, path: &str) -> Result<(), String> {
        let id_wide = encode_wide_z(monitor_id)?;
        let path_wide = encode_wide_z(&clean_win_path(path))?;
        // SAFETY: Both pointers are NUL-terminated UTF-16 buffers valid for the call.
        self.call_with_reconnect(|desktop| unsafe {
            desktop.SetWallpaper(PCWSTR(id_wide.as_ptr()), PCWSTR(path_wide.as_ptr()))
        })
        .map_err(|e| format!("IDesktopWallpaper::SetWallpaper failed: {e}"))?;
        Ok(())
    }

    fn whole_desktop(&self) -> Result<String, String> {
        let look = |anew| {
            if anew {
                self.reconnect()?;
            }
            // With a null id Windows names nothing when two monitors differ.
            self.call_with_reconnect(|desktop| unsafe { desktop.GetWallpaper(w!("")) })
                .map_err(|e| format!("IDesktopWallpaper::GetWallpaper failed: {e}"))
                .and_then(|raw| take_pwstr(raw).ok_or_else(|| CHANGED.into()))
        };
        named(look, |name| {
            name.is_empty() && self.shows_pictures().unwrap_or(false)
        })
    }

    fn set_whole_desktop(&self, path: &str) -> Result<(), String> {
        let path_wide = encode_wide_z(&clean_win_path(path))?;
        // SAFETY: The path is a NUL-terminated UTF-16 buffer valid for the call. No monitor stands
        // for all of them.
        self.call_with_reconnect(|desktop| unsafe {
            desktop.SetWallpaper(PCWSTR::null(), PCWSTR(path_wide.as_ptr()))
        })
        .map_err(|e| {
            format!("IDesktopWallpaper::SetWallpaper for the whole desktop failed: {e}")
        })?;
        Ok(())
    }

    fn show_no_picture(&self) -> Result<(), String> {
        // SAFETY: `desktop` is valid on the owning STA thread.
        self.call_with_reconnect(|desktop| unsafe { desktop.Enable(false) })
            .map_err(|e| format!("IDesktopWallpaper::Enable failed: {e}"))?;
        let asked = Instant::now();
        // Until then Windows goes on naming the pictures.
        while self.shows_pictures()? {
            if asked.elapsed() >= SETTLE {
                return Err(tr("Windows kept its pictures.").into());
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(())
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

    fn file(&self, path: &str) -> FileState {
        let (path, themes) = (path.to_owned(), self.themes.clone());
        soon(move || file_state(&path, themes.as_deref())).unwrap_or(FileState::Away)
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
        let monitors = backend
            .monitors(backend.shows_pictures().unwrap())
            .expect("read monitor wallpapers");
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
        let here: Vec<_> = monitors
            .iter()
            .filter_map(|m| Some((m.id.clone(), m.rect?)))
            .collect();
        assert!(!live.is_empty());
        assert_eq!(
            match_monitors(&live, &here).len(),
            live.len(),
            "{live:?} {monitors:?}"
        );
        assert!(
            monitors
                .iter()
                .all(|m| m.rect.is_none() || m.wallpaper.is_some()),
            "{monitors:?}"
        );
    }
}
