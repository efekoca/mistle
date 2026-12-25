//! Win32 display, DisplayConfig, SetupAPI EDID and taskbar reader.

use windows::Win32::Devices::DeviceAndDriverInstallation as setup;
use windows::Win32::Devices::Display as dc;
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA,
    ERROR_NO_SUCH_DEVICE_INTERFACE, ERROR_SUCCESS, ERROR_UNSUPPORTED_TYPE, HWND, LPARAM, RECT,
    TRUE,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MONITORINFOEXW, MonitorFromRect, MonitorFromWindow,
};
use windows::Win32::System::Registry::{HKEY, KEY_READ, RRF_RT_REG_BINARY, RegGetValueW};
use windows::Win32::UI::HiDpi::{
    AreDpiAwarenessContextsEqual, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor,
    GetThreadDpiAwarenessContext, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETSTATE, ABM_GETTASKBARPOS, ABM_SETSTATE,
    ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetWindowRect, IsWindowVisible, MONITORINFOF_PRIMARY,
};
use windows::core::{BOOL, HRESULT, Owned, PCWSTR, w};

use super::edid::{EDID_BASE_BLOCK_LEN, parse_edid};
use super::{TargetPath, is_placeholder, select_display_for_gdi_device};
use crate::geometry::{
    DisplayLayout, Monitor, PixelRect, Taskbar, TaskbarEdge, infer_taskbar_edge, scale_from_dpi,
    utf16z_to_string,
};

const MAX_INTERFACE_DETAIL_BYTES: u32 = 64 * 1024;
const MAX_EDID_BYTES: usize = 32 * 1024;

const _: () = assert!(align_of::<u32>() >= align_of::<setup::SP_DEVICE_INTERFACE_DETAIL_DATA_W>());

pub fn query() -> DisplayLayout {
    query_with_names().0
}

pub(crate) fn query_with_names() -> (DisplayLayout, Vec<String>) {
    let (monitors, names) = monitors_with_names();
    let taskbars = taskbars(&monitors);
    (DisplayLayout { monitors, taskbars }, names)
}

pub fn monitors() -> Vec<Monitor> {
    monitors_with_names().0
}

fn monitors_with_names() -> (Vec<Monitor>, Vec<String>) {
    thread_local! {
        static ACTIVE: std::cell::RefCell<Vec<TargetPath>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let next = query_target_paths();
    let paths = ACTIVE.with_borrow_mut(|previous| {
        super::update_targets(previous, next);
        previous.clone()
    });
    let mut handles: Vec<HMONITOR> = Vec::new();
    // SAFETY: `handles` outlives the synchronous `EnumDisplayMonitors` call.
    if !unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect_monitor),
            LPARAM(&raw mut handles as isize),
        )
    }
    .as_bool()
    {
        eprintln!("EnumDisplayMonitors failed");
    }

    // SAFETY: Both contexts are supplied by the OS.
    let per_monitor = unsafe {
        AreDpiAwarenessContextsEqual(
            GetThreadDpiAwarenessContext(),
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        )
    }
    .as_bool();
    let mut list = Vec::with_capacity(handles.len());
    for hmonitor in handles {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: `monitorInfo` is the first field of `#[repr(C)] MONITORINFOEXW`.
        if !unsafe { GetMonitorInfoW(hmonitor, &raw mut info.monitorInfo) }.as_bool() {
            eprintln!("GetMonitorInfoW failed for {:?}", hmonitor.0);
            continue;
        }
        let device_name = utf16z_to_string(&info.szDevice);
        if is_placeholder(&device_name) {
            continue;
        }
        let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
        // SAFETY: Output pointers are valid locals.
        if let Err(err) =
            unsafe { GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }
        {
            eprintln!("GetDpiForMonitor failed for {:?}: {err}", hmonitor.0);
            dpi_x = 0;
        }
        let handle = hmonitor.0 as usize as u64;
        let (display, name) = select_display_for_gdi_device(&device_name, &paths, handle);
        let monitor = Monitor {
            handle,
            frame: pixel_rect(info.monitorInfo.rcMonitor),
            work_area: pixel_rect(info.monitorInfo.rcWork),
            scale: scale_from_dpi(dpi_x),
            dpi_confirmed: per_monitor && dpi_x != 0 && dpi_x == dpi_y,
            primary: (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0,
            display,
        };
        list.push((monitor, name));
    }
    list.sort_by_key(|(m, _)| !m.primary);
    list.into_iter().unzip()
}

pub fn taskbars(monitors: &[Monitor]) -> Vec<Taskbar> {
    let infer = |handle, rect| {
        monitors
            .iter()
            .find(|m| m.handle == handle)
            .and_then(|m| infer_taskbar_edge(m.frame, rect))
    };
    let auto_hide = taskbar_hides();
    let mut result = Vec::new();

    let tray = taskbar();
    let (ok, data) = appbar_msg(ABM_GETTASKBARPOS, tray, 0);
    if ok != 0 {
        let rect = pixel_rect(data.rc);
        // SAFETY: `data.rc` is a valid local `RECT`.
        let handle =
            unsafe { MonitorFromRect(&data.rc, MONITOR_DEFAULTTONEAREST) }.0 as usize as u64;
        let edge = match data.uEdge {
            ABE_LEFT => Some(TaskbarEdge::Left),
            ABE_TOP => Some(TaskbarEdge::Top),
            ABE_RIGHT => Some(TaskbarEdge::Right),
            ABE_BOTTOM => Some(TaskbarEdge::Bottom),
            _ => infer(handle, rect),
        };
        if handle != 0
            && let Some(edge) = edge
        {
            result.push(Taskbar {
                monitor: handle,
                edge,
                rect,
                auto_hide,
            });
        }
    }

    let mut prev: Option<HWND> = None;
    for _ in 0..64 {
        // SAFETY: Static UTF-16 class name.
        let hwnd = match unsafe {
            FindWindowExW(None, prev, w!("Shell_SecondaryTrayWnd"), PCWSTR::null())
        } {
            Ok(h) if !h.0.is_null() => h,
            _ => break,
        };
        prev = Some(hwnd);
        // SAFETY: `hwnd` was returned by `FindWindowExW`.
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            continue;
        }
        let mut raw = RECT::default();
        // SAFETY: `raw` is a valid writable `RECT`.
        if let Err(err) = unsafe { GetWindowRect(hwnd, &mut raw) } {
            eprintln!("GetWindowRect(Shell_SecondaryTrayWnd) failed: {err}");
            continue;
        }
        let rect = pixel_rect(raw);
        // SAFETY: `hwnd` is a valid window handle.
        let handle = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }.0 as usize as u64;
        if handle == 0 || result.iter().any(|t| t.monitor == handle) {
            continue;
        }
        if let Some(edge) = infer(handle, rect) {
            result.push(Taskbar {
                monitor: handle,
                edge,
                rect,
                auto_hide,
            });
        }
    }
    result
}

/// The main taskbar's window.
pub(crate) fn taskbar() -> HWND {
    // SAFETY: Static UTF-16 class name.
    unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.unwrap_or_default()
}

/// Whether the taskbar is set to hide itself.
pub(crate) fn taskbar_hides() -> bool {
    appbar_msg(ABM_GETSTATE, HWND::default(), 0).0 & ABS_AUTOHIDE as usize != 0
}

/// Whether the taskbar stands where it does when it doesn't hide.
pub(crate) fn taskbar_shows() -> bool {
    let tray = taskbar();
    let mut bar = RECT::default();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `bar` and `info` are valid writable locals; both calls tolerate a stale window.
    let ok = unsafe {
        GetWindowRect(tray, &mut bar).is_ok()
            && GetMonitorInfoW(
                MonitorFromWindow(tray, MONITOR_DEFAULTTONEAREST),
                &raw mut info,
            )
            .as_bool()
    };
    let screen = info.rcMonitor;
    ok && bar.left >= screen.left
        && bar.top >= screen.top
        && bar.right <= screen.right
        && bar.bottom <= screen.bottom
}

/// Sets whether the taskbar hides itself.
pub(crate) fn hide_taskbar(on: bool) {
    let tray = taskbar();
    appbar_msg(ABM_SETSTATE, tray, if on { ABS_AUTOHIDE } else { 0 });
}

fn appbar_msg(msg: u32, hwnd: HWND, state: u32) -> (usize, APPBARDATA) {
    let mut data = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        lParam: LPARAM(state as isize),
        ..Default::default()
    };
    // SAFETY: `cbSize` matches `APPBARDATA`.
    (unsafe { SHAppBarMessage(msg, &mut data) }, data)
}

fn query_target_paths() -> Option<Vec<TargetPath>> {
    use dc::*;
    let paths = active_display_paths()?;
    let mut out = Vec::with_capacity(paths.len());
    for path in &paths {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            },
            ..Default::default()
        };
        let adapter = (
            path.targetInfo.adapterId.HighPart,
            path.targetInfo.adapterId.LowPart,
        );
        let target_id = path.targetInfo.id;
        // SAFETY: `header` begins `#[repr(C)] DISPLAYCONFIG_SOURCE_DEVICE_NAME`.
        if !unsafe { get_device_info(&raw mut source.header, "GET_SOURCE_NAME") } {
            return None;
        }
        let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            },
            ..Default::default()
        };
        // SAFETY: `header` begins `#[repr(C)] DISPLAYCONFIG_TARGET_DEVICE_NAME`.
        if !unsafe { get_device_info(&raw mut target.header, "GET_TARGET_NAME") } {
            out.push(TargetPath {
                adapter,
                target_id,
                gdi_device_name: utf16z_to_string(&source.viewGdiDeviceName),
                ..Default::default()
            });
            continue;
        }

        // SAFETY: `value` is the plain u32 view of the target flags union.
        let flags = unsafe { target.flags.Anonymous.value };
        let edid_valid = flags & (1 << 2) != 0;
        let monitor_device_path = utf16z_to_string(&target.monitorDevicePath);
        let edid = read_edid(&monitor_device_path).and_then(|bytes| parse_edid(&bytes));
        let internal = matches!(
            target.outputTechnology,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
                | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS
                | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
                | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED
        );
        out.push(TargetPath {
            gdi_device_name: utf16z_to_string(&source.viewGdiDeviceName),
            friendly_name: utf16z_to_string(&target.monitorFriendlyDeviceName),
            name_from_edid: flags & 1 != 0,
            edid_ids: edid_valid.then_some((target.edidManufactureId, target.edidProductCodeId)),
            internal,
            adapter,
            target_id,
            monitor_device_path,
            edid,
        });
    }
    Some(out)
}

fn active_display_paths() -> Option<Vec<dc::DISPLAYCONFIG_PATH_INFO>> {
    use dc::*;
    for _ in 0..4 {
        let (mut p_len, mut m_len) = (0u32, 0u32);
        // SAFETY: Output pointers are valid writable locals.
        let err =
            unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut p_len, &mut m_len) };
        if err != ERROR_SUCCESS {
            eprintln!("GetDisplayConfigBufferSizes failed: error {}", err.0);
            return None;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); p_len as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); m_len as usize];
        // SAFETY: Buffers match `p_len` and `m_len`.
        let err = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut p_len,
                paths.as_mut_ptr(),
                &mut m_len,
                modes.as_mut_ptr(),
                None,
            )
        };
        match err {
            ERROR_INSUFFICIENT_BUFFER => continue,
            ERROR_SUCCESS => {
                paths.truncate(p_len as usize);
                return Some(paths);
            }
            _ => {
                eprintln!("QueryDisplayConfig failed: error {}", err.0);
                return None;
            }
        }
    }
    eprintln!("QueryDisplayConfig failed: buffer kept resizing");
    None
}

unsafe fn get_device_info(header: *mut dc::DISPLAYCONFIG_DEVICE_INFO_HEADER, label: &str) -> bool {
    // SAFETY: Caller guarantees `header` begins a `DISPLAYCONFIG_*_DEVICE_NAME` matching `size`.
    let err = unsafe { dc::DisplayConfigGetDeviceInfo(header) };
    if err != ERROR_SUCCESS.0 as i32 {
        eprintln!("DisplayConfigGetDeviceInfo({label}) failed: error {err}");
        return false;
    }
    true
}

fn open_monitor_edid_key(device_path: &str) -> windows::core::Result<Option<Owned<HKEY>>> {
    use setup::*;
    // SAFETY: Freed on drop by `Owned`.
    let dev_info = unsafe { Owned::new(SetupDiCreateDeviceInfoList(None, None)?) };
    let wide: Vec<u16> = device_path.encode_utf16().chain([0]).collect();
    let mut iface = SP_DEVICE_INTERFACE_DATA {
        cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
        ..Default::default()
    };
    // SAFETY: `wide` is NUL-terminated UTF-16 and `iface.cbSize` is initialized.
    unsafe { SetupDiOpenDeviceInterfaceW(*dev_info, PCWSTR(wide.as_ptr()), 0, Some(&mut iface))? };

    let mut required = 0u32;
    // SAFETY: Null detail buffer queries the required byte size.
    if let Err(err) = unsafe {
        SetupDiGetDeviceInterfaceDetailW(*dev_info, &iface, None, 0, Some(&mut required), None)
    } && err.code() != HRESULT::from_win32(ERROR_INSUFFICIENT_BUFFER.0)
    {
        return Err(err);
    }
    let min = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
    if !(min..=MAX_INTERFACE_DETAIL_BYTES).contains(&required) {
        return Ok(None);
    }
    let mut buf = vec![0u32; (required as usize).div_ceil(size_of::<u32>())];
    let ptr = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
    // SAFETY: `buf` is 4-byte aligned and holds at least `required >= min` bytes.
    unsafe { (*ptr).cbSize = min };
    let mut dev = SP_DEVINFO_DATA {
        cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
        ..Default::default()
    };
    // SAFETY: `ptr` holds `required` writable bytes with `cbSize` set.
    unsafe {
        SetupDiGetDeviceInterfaceDetailW(
            *dev_info,
            &iface,
            Some(ptr),
            required,
            None,
            Some(&mut dev),
        )?;
    }
    // SAFETY: `dev` was populated above; returned `HKEY` is freed on drop by `Owned`.
    let hkey = unsafe {
        SetupDiOpenDevRegKey(
            *dev_info,
            &dev,
            DICS_FLAG_GLOBAL.0,
            0,
            DIREG_DEV,
            KEY_READ.0,
        )?
    };
    // SAFETY: `hkey` is owned by this function.
    Ok(Some(unsafe { Owned::new(hkey) }))
}

fn read_edid(device_path: &str) -> Option<Vec<u8>> {
    if device_path.is_empty() || device_path.contains('\0') {
        return None;
    }
    let key = match open_monitor_edid_key(device_path) {
        Ok(Some(key)) => key,
        Ok(None) => return None,
        Err(err) => {
            if err.code() != HRESULT::from_win32(ERROR_NO_SUCH_DEVICE_INTERFACE.0)
                && err.code() != HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0)
            {
                eprintln!("EDID SetupAPI lookup failed for {device_path}: {err}");
            }
            return None;
        }
    };

    let mut buf = vec![0u8; 512];
    for _ in 0..3 {
        let mut len = buf.len() as u32;
        // SAFETY: `key` is valid, `w!("EDID")` is static UTF-16, and `buf` holds `len` bytes.
        let err = unsafe {
            RegGetValueW(
                *key,
                PCWSTR::null(),
                w!("EDID"),
                RRF_RT_REG_BINARY,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut len),
            )
        };
        match err {
            ERROR_SUCCESS => {
                let len = len as usize;
                return (EDID_BASE_BLOCK_LEN..=MAX_EDID_BYTES)
                    .contains(&len)
                    .then(|| {
                        buf.truncate(len);
                        buf
                    });
            }
            ERROR_MORE_DATA if (len as usize) <= MAX_EDID_BYTES => buf.resize(len as usize, 0),
            ERROR_FILE_NOT_FOUND | ERROR_UNSUPPORTED_TYPE | ERROR_MORE_DATA => return None,
            _ => {
                eprintln!(
                    "RegGetValueW(EDID) failed for {device_path}: error {}",
                    err.0
                );
                return None;
            }
        }
    }
    None
}

unsafe extern "system" fn collect_monitor(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    // SAFETY: `lparam` points to `monitors()`'s local `Vec<HMONITOR>`.
    unsafe { &mut *(lparam.0 as *mut Vec<HMONITOR>) }.push(hmonitor);
    TRUE
}

fn pixel_rect(r: RECT) -> PixelRect {
    PixelRect::new(r.left, r.top, r.right, r.bottom)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use effects_core::screens::DisplayKeys;

    use super::*;
    use crate::displays::resolve_monitor_keys;

    #[test]
    fn resolves_unique_non_empty_keys_for_live_monitors() {
        let live = monitors();
        if live.is_empty() {
            eprintln!("skipped: no active display monitors enumerated by EnumDisplayMonitors");
            return;
        }
        let resolved = resolve_monitor_keys(&DisplayKeys::default(), &[], &live);
        assert_eq!(resolved.monitors.len(), live.len());
        let unique: HashSet<&str> = resolved.keys().into_iter().collect();
        assert_eq!(unique.len(), live.len());
        assert!(resolved.monitors.iter().all(|k| !k.key.is_empty()));
    }
}
