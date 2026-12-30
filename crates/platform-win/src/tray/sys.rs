//! Win32 notification-area icon and native popup menu.

use std::cell::{Cell, RefCell};
use std::io;
use std::mem::size_of;
use std::rc::Rc;
use std::sync::OnceLock;

use effects_core::Language;
use effects_core::panel::{Action, BreakLine, Panel, State, Status};
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_BITFIELDS, BITMAPINFO, BITMAPV5HEADER, COLOR_WINDOW, CreateBitmap, CreateDIBSection,
    DIB_RGB_COLORS, DeleteObject, GetSysColor, HBITMAP,
};
use windows::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW, LoadLibraryW,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::{
    NIF_GUID, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_REALTIME, NIF_SHOWTIP, NIF_TIP, NIIF_NOSOUND,
    NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NINF_KEY, NOTIFY_ICON_DATA_FLAGS,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONDATAW_0, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, DestroyWindow, FindWindowW,
    GWLP_USERDATA, GetCursorPos, GetSystemMetrics, HICON, HMENU, ICONINFO, InsertMenuItemW,
    MENUITEMINFOW, MFS_CHECKED, MFS_DEFAULT, MFS_DISABLED, MFS_ENABLED, MFT_RADIOCHECK,
    MFT_SEPARATOR, MFT_STRING, MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING, MIIM_SUBMENU,
    PostMessageW, RegisterWindowMessageW, SM_CXSMICON, SM_MENUDROPALIGNMENT, SPI_GETHIGHCONTRAST,
    SPI_SETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_ACTION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SetForegroundWindow, SetWindowLongPtrW, SystemParametersInfoW, TPM_LEFTALIGN, TPM_RETURNCMD,
    TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_APP, WM_CONTEXTMENU, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_SYSCOLORCHANGE,
    WM_THEMECHANGED,
};
use windows::core::{GUID, PCSTR, PCWSTR, PWSTR, w};

use super::{
    Anchor, Check, Entry, MenuModel, TOOLTIP_MAX_UNITS, TRAY_ICON_GUID_U128,
    add_with_guid_recovery, build_and_mask, encode_menu_labels, encode_tooltip, format_tooltip,
    is_dark_colorref, menu_theme_mode, plan_modify, readd_or_modify, render_icon, resolve_icon_dpi,
    supports_dark_menu_theme, unpack_anchor,
};
use crate::app::windows_build_number;
use crate::instance::win32_to_io;
use crate::system::{
    create_hidden_window, dispatch_window, is_screens_setting_change, setting_section,
};

const CLASS_NAME: PCWSTR = w!("MistleTrayWindow");
const PERSONALIZE_KEY: PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
const LIGHT_THEME_VALUE: PCWSTR = w!("SystemUsesLightTheme");
const TRAY_ICON_GUID: GUID = GUID::from_u128(TRAY_ICON_GUID_U128);
const TRAY_ICON_ID: u32 = 1;
const WM_TRAY_CALLBACK: u32 = WM_APP + 1;

const ORD_REFRESH_IMMERSIVE_COLOR_POLICY_STATE: usize = 104;
const ORD_ALLOW_DARK_MODE_FOR_WINDOW: usize = 133;
const ORD_SET_PREFERRED_APP_MODE: usize = 135;
const ORD_FLUSH_MENU_THEMES: usize = 136;

type FarProcFn = unsafe extern "system" fn() -> isize;
type RefreshImmersiveColorPolicyStateFn = unsafe extern "system" fn();
// Undocumented Win10 1903+ `AllowDarkModeForWindow` takes and returns a 1-byte C++ `bool`.
type AllowDarkModeForWindowFn = unsafe extern "system" fn(HWND, u8) -> u8;
type SetPreferredAppModeFn = unsafe extern "system" fn(i32) -> i32;
type FlushMenuThemesFn = unsafe extern "system" fn();

struct UxTheme {
    refresh_immersive_color_policy_state: Option<RefreshImmersiveColorPolicyStateFn>,
    allow_dark_mode_for_window: Option<AllowDarkModeForWindowFn>,
    set_preferred_app_mode: Option<SetPreferredAppModeFn>,
    flush_menu_themes: Option<FlushMenuThemesFn>,
}

impl UxTheme {
    const EMPTY: Self = Self {
        refresh_immersive_color_policy_state: None,
        allow_dark_mode_for_window: None,
        set_preferred_app_mode: None,
        flush_menu_themes: None,
    };

    fn is_empty(&self) -> bool {
        self.refresh_immersive_color_policy_state.is_none()
            && self.allow_dark_mode_for_window.is_none()
            && self.set_preferred_app_mode.is_none()
            && self.flush_menu_themes.is_none()
    }
}

fn uxtheme() -> &'static UxTheme {
    static UXTHEME: OnceLock<UxTheme> = OnceLock::new();
    UXTHEME.get_or_init(|| {
        if !supports_dark_menu_theme(windows_build_number()) {
            return UxTheme::EMPTY;
        }
        // Load `uxtheme.dll` from System32 and keep it resident for the process lifetime so cached
        // ordinal function pointers remain valid across theme changes.
        let module =
            unsafe { LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
                .or_else(|_| unsafe { GetModuleHandleW(w!("uxtheme.dll")) })
                .or_else(|_| unsafe { LoadLibraryW(w!("uxtheme.dll")) });
        let Ok(module) = module else {
            return UxTheme::EMPTY;
        };
        let proc = |ordinal: usize| unsafe { GetProcAddress(module, PCSTR(ordinal as *const u8)) };
        UxTheme {
            refresh_immersive_color_policy_state: proc(ORD_REFRESH_IMMERSIVE_COLOR_POLICY_STATE)
                .map(|f| unsafe {
                    std::mem::transmute::<FarProcFn, RefreshImmersiveColorPolicyStateFn>(f)
                }),
            allow_dark_mode_for_window: proc(ORD_ALLOW_DARK_MODE_FOR_WINDOW)
                .map(|f| unsafe { std::mem::transmute::<FarProcFn, AllowDarkModeForWindowFn>(f) }),
            set_preferred_app_mode: proc(ORD_SET_PREFERRED_APP_MODE)
                .map(|f| unsafe { std::mem::transmute::<FarProcFn, SetPreferredAppModeFn>(f) }),
            flush_menu_themes: proc(ORD_FLUSH_MENU_THEMES)
                .map(|f| unsafe { std::mem::transmute::<FarProcFn, FlushMenuThemesFn>(f) }),
        }
    })
}

fn sync_menu_theme(hwnd: HWND) {
    let theme = uxtheme();
    if theme.is_empty() {
        return;
    }
    if let Some(refresh) = theme.refresh_immersive_color_policy_state {
        unsafe { refresh() };
    }
    let high_contrast = is_high_contrast();
    let (mode, allow_dark) = menu_theme_mode(high_contrast, !high_contrast && is_dark_taskbar());
    if let Some(set_preferred_app_mode) = theme.set_preferred_app_mode {
        unsafe {
            let _ = set_preferred_app_mode(mode);
        }
    }
    if let Some(allow_dark_mode_for_window) = theme.allow_dark_mode_for_window {
        unsafe {
            let _ = allow_dark_mode_for_window(hwnd, allow_dark);
        }
    }
    if let Some(flush) = theme.flush_menu_themes {
        unsafe { flush() };
    }
}

struct ResetFlag<'a>(&'a Cell<bool>);
impl Drop for ResetFlag<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

struct OwnedIcon(HICON);
impl Drop for OwnedIcon {
    fn drop(&mut self) {
        if let Err(e) = unsafe { DestroyIcon(self.0) } {
            eprintln!("DestroyIcon failed: {e}");
        }
    }
}

struct OwnedMenu(HMENU);
impl Drop for OwnedMenu {
    fn drop(&mut self) {
        if let Err(e) = unsafe { DestroyMenu(self.0) } {
            eprintln!("DestroyMenu failed: {e}");
        }
    }
}

struct IconState {
    language: Language,
    status: Status,
    break_line: Option<String>,
    sleeping: bool,
    dark: bool,
    size: u32,
    icon: Option<OwnedIcon>,
    added: bool,
    use_guid: bool,
    version_4: bool,
}

impl IconState {
    fn nid_with_guid(hwnd: HWND, flags: NOTIFY_ICON_DATA_FLAGS, use_guid: bool) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            uFlags: if use_guid { flags | NIF_GUID } else { flags },
            guidItem: if use_guid {
                TRAY_ICON_GUID
            } else {
                GUID::zeroed()
            },
            ..Default::default()
        }
    }

    fn nid(&self, hwnd: HWND, flags: NOTIFY_ICON_DATA_FLAGS) -> NOTIFYICONDATAW {
        Self::nid_with_guid(hwnd, flags, self.use_guid)
    }

    fn full_flags(hicon: HICON) -> NOTIFY_ICON_DATA_FLAGS {
        NIF_MESSAGE
            | NIF_TIP
            | NIF_SHOWTIP
            | if hicon.is_invalid() {
                NOTIFY_ICON_DATA_FLAGS(0)
            } else {
                NIF_ICON
            }
    }

    fn rebuild(&mut self) {
        if let Some(next) = create_icon(self.sleeping, self.dark, self.size) {
            self.icon = Some(next);
        }
    }

    fn tooltip(&self) -> [u16; TOOLTIP_MAX_UNITS] {
        encode_tooltip(&format_tooltip(self.status, self.break_line.as_deref()))
    }

    fn add(&mut self, hwnd: HWND) -> bool {
        let hicon = self.icon.as_ref().map_or_else(HICON::default, |i| i.0);
        let flags = Self::full_flags(hicon);
        let tip = self.tooltip();
        let try_add = |use_guid: bool| {
            let mut nid = Self::nid_with_guid(hwnd, flags, use_guid);
            nid.uCallbackMessage = WM_TRAY_CALLBACK;
            nid.hIcon = hicon;
            nid.szTip = tip;
            unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool()
        };
        let delete_guid = || {
            let guid_nid = Self::nid_with_guid(hwnd, NOTIFY_ICON_DATA_FLAGS(0), true);
            let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &guid_nid) };
        };
        let was_guid = self.use_guid;
        let (added, use_guid) = add_with_guid_recovery(was_guid, try_add, delete_guid);
        if was_guid && !use_guid {
            eprintln!("Shell_NotifyIconW(NIM_ADD) with NIF_GUID failed; falling back to uID");
        }
        self.use_guid = use_guid;
        self.added = added;
        if !self.added {
            eprintln!("Shell_NotifyIconW(NIM_ADD) failed");
            return false;
        }
        let mut ver = self.nid(hwnd, NOTIFY_ICON_DATA_FLAGS(0));
        ver.Anonymous = NOTIFYICONDATAW_0 {
            uVersion: NOTIFYICON_VERSION_4,
        };
        self.version_4 = unsafe { Shell_NotifyIconW(NIM_SETVERSION, &ver) }.as_bool();
        if !self.version_4 {
            eprintln!("Shell_NotifyIconW(NIM_SETVERSION) failed; falling back to legacy callbacks");
        }
        true
    }

    fn modify_full(&self, hwnd: HWND) -> bool {
        let hicon = self.icon.as_ref().map_or_else(HICON::default, |i| i.0);
        let mut nid = self.nid(hwnd, Self::full_flags(hicon));
        nid.uCallbackMessage = WM_TRAY_CALLBACK;
        nid.hIcon = hicon;
        nid.szTip = self.tooltip();
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) }.as_bool()
    }

    fn modify(&self, hwnd: HWND, update_icon: bool, update_tip: bool) {
        if !self.added {
            return;
        }
        let plan = plan_modify(update_icon, self.icon.is_some(), update_tip);
        if plan.is_empty() {
            return;
        }
        let mut flags = NOTIFY_ICON_DATA_FLAGS(0);
        let mut nid = self.nid(hwnd, flags);
        if plan.icon
            && let Some(icon) = &self.icon
        {
            flags |= NIF_ICON;
            nid.hIcon = icon.0;
        }
        if plan.tip {
            flags |= NIF_TIP;
            nid.szTip = self.tooltip();
        }
        if flags.0 != 0 {
            if plan.show_tip {
                flags |= NIF_SHOWTIP;
            }
            nid.uFlags |= flags;
            if !unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) }.as_bool() {
                eprintln!("Shell_NotifyIconW(NIM_MODIFY) failed");
            }
        }
    }

    fn notify(&self, hwnd: HWND, title: &str, text: &str) {
        let mut nid = self.nid(hwnd, NIF_INFO | NIF_REALTIME);
        nid.dwInfoFlags = NIIF_NOSOUND;
        for (to, from) in [
            (&mut nid.szInfoTitle[..], title),
            (&mut nid.szInfo[..], text),
        ] {
            let end = to.len() - 1;
            to[..end]
                .iter_mut()
                .zip(from.encode_utf16())
                .for_each(|(to, c)| *to = c);
        }
        if !unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) }.as_bool() {
            eprintln!("Shell_NotifyIconW(NIF_INFO) failed");
        }
    }

    fn set_status(
        &mut self,
        hwnd: HWND,
        status: Status,
        user_paused: bool,
        break_line: Option<String>,
    ) {
        let sleeping = status.state.sleeping(user_paused);
        let language = Language::spoken();
        let tip_changed = self.status != status
            || self.break_line != break_line
            || std::mem::replace(&mut self.language, language) != language;
        let icon_changed = self.sleeping != sleeping;
        self.status = status;
        self.break_line = break_line;
        self.sleeping = sleeping;
        if icon_changed {
            self.rebuild();
        }
        if icon_changed || tip_changed {
            self.modify(hwnd, icon_changed, tip_changed);
        }
    }

    fn set_break_line(&mut self, hwnd: HWND, break_line: Option<String>) {
        if self.break_line != break_line {
            self.break_line = break_line;
            self.modify(hwnd, false, true);
        }
    }

    fn sync_appearance(&mut self, hwnd: HWND, dpi_override: Option<u32>, readd: bool) {
        let (size, dark) = (icon_size(hwnd, dpi_override), is_dark_taskbar());
        if !readd && self.size == size && self.dark == dark {
            return;
        }
        (self.size, self.dark) = (size, dark);
        self.rebuild();
        if readd {
            // `TaskbarCreated` also fires on DPI/display changes without removing the icon;
            // update in place first so we do not create a duplicate or orphaned entry.
            self.added = readd_or_modify(
                self,
                |st| st.modify_full(hwnd),
                |st| {
                    st.added = false;
                    st.add(hwnd)
                },
            );
        } else {
            self.modify(hwnd, true, false);
        }
    }
}

struct WindowState {
    hwnd: HWND,
    taskbar_created: u32,
    menu_open: Cell<bool>,
    querying_panel: Cell<bool>,
    last_anchor: Cell<Option<(i32, i32)>>,
    status_seq: Cell<u64>,
    icon: RefCell<IconState>,
    build_panel: Box<dyn Fn() -> Panel>,
    on_action: Box<dyn Fn(Action)>,
}

impl WindowState {
    fn sync(&self, dpi: Option<u32>, readd: bool) {
        self.icon
            .borrow_mut()
            .sync_appearance(self.hwnd, dpi, readd);
    }

    fn query_panel(&self) -> Panel {
        self.querying_panel.set(true);
        let _guard = ResetFlag(&self.querying_panel);
        (self.build_panel)()
    }

    fn handle_click(&self, wparam: WPARAM, lparam: LPARAM) {
        if self.menu_open.get() {
            return;
        }
        let v4 = self.icon.borrow().version_4;
        let event = (lparam.0 as u32) & 0xFFFF;
        let known = if v4 {
            event == NIN_SELECT || event == (NIN_SELECT | NINF_KEY) || event == WM_CONTEXTMENU
        } else {
            event == WM_LBUTTONUP || event == WM_RBUTTONUP
        };
        if !known {
            return;
        }
        let (anchor, valid_anchor) = if v4 {
            (unpack_anchor(wparam.0), true)
        } else {
            let mut pt = POINT::default();
            let ok = unsafe { GetCursorPos(&mut pt) }.is_ok();
            (Anchor { x: pt.x, y: pt.y }, ok)
        };

        self.last_anchor
            .set(valid_anchor.then_some((anchor.x, anchor.y)));
        self.menu_open.set(true);
        let _guard = ResetFlag(&self.menu_open);
        let panel = self.query_panel();
        self.icon
            .borrow_mut()
            .set_break_line(self.hwnd, panel.break_line.as_ref().map(BreakLine::text));
        if let Some(action) = show_native_menu(self.hwnd, anchor, &panel) {
            (self.on_action)(action);
            if matches!(
                action,
                Action::StartBreak(_) | Action::EndBreak | Action::Pause | Action::Resume
            ) {
                let updated = self.query_panel();
                self.icon
                    .borrow_mut()
                    .set_break_line(self.hwnd, updated.break_line.as_ref().map(BreakLine::text));
            }
        }
    }
}

/// Notification-area icon owned by the UI thread; removed on drop.
pub struct Tray {
    inner: Rc<WindowState>,
}

impl Tray {
    pub fn new(
        status: Status,
        user_paused: bool,
        build_panel: impl Fn() -> Panel + 'static,
        on_action: impl Fn(Action) + 'static,
    ) -> io::Result<Self> {
        let break_line = if matches!(status.state, State::Break | State::Paused) && user_paused {
            build_panel().break_line.as_ref().map(BreakLine::text)
        } else {
            None
        };
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        if taskbar_created == 0 {
            eprintln!("RegisterWindowMessageW(TaskbarCreated) failed");
        }
        let hwnd = create_hidden_window(CLASS_NAME, Some(wnd_proc))?;
        sync_menu_theme(hwnd);
        let (sleeping, dark, size) = (
            status.state.sleeping(user_paused),
            is_dark_taskbar(),
            icon_size(hwnd, None),
        );
        let inner = Rc::new(WindowState {
            hwnd,
            taskbar_created,
            menu_open: Cell::new(false),
            querying_panel: Cell::new(false),
            last_anchor: Cell::new(None),
            status_seq: Cell::new(0),
            icon: RefCell::new(IconState {
                language: Language::spoken(),
                status,
                break_line,
                sleeping,
                dark,
                size,
                icon: create_icon(sleeping, dark, size),
                added: false,
                use_guid: true,
                version_4: false,
            }),
            build_panel: Box::new(build_panel),
            on_action: Box::new(on_action),
        });
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::into_raw(inner.clone()) as isize) };
        // Keep listening for TaskbarCreated when we start before Explorer.
        if !inner.icon.borrow_mut().add(hwnd) && taskbar_created == 0 {
            let _ = unsafe { DestroyWindow(hwnd) };
            return Err(io::Error::other("Shell_NotifyIconW(NIM_ADD) failed"));
        }
        Ok(Self { inner })
    }

    pub fn set_status(&self, status: Status, user_paused: bool) {
        let seq = self.inner.status_seq.get().wrapping_add(1);
        self.inner.status_seq.set(seq);
        let break_line = if matches!(status.state, State::Break | State::Paused)
            && user_paused
            && !self.inner.querying_panel.get()
        {
            self.inner
                .query_panel()
                .break_line
                .as_ref()
                .map(BreakLine::text)
        } else {
            None
        };
        if self.inner.status_seq.get() != seq {
            return;
        }
        self.inner
            .icon
            .borrow_mut()
            .set_status(self.inner.hwnd, status, user_paused, break_line);
    }

    /// Shows a short note beside the notification area, unless Windows holds notes back now. An
    /// empty one takes the last one away.
    pub fn notify(&self, title: &str, text: &str) {
        self.inner
            .icon
            .borrow()
            .notify(self.inner.hwnd, title, text);
    }

    pub fn hwnd(&self) -> HWND {
        self.inner.hwnd
    }

    pub fn last_anchor(&self) -> Option<(i32, i32)> {
        self.inner.last_anchor.get()
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        {
            let mut st = self.inner.icon.borrow_mut();
            if st.added {
                let nid = st.nid(self.inner.hwnd, NOTIFY_ICON_DATA_FLAGS(0));
                if !unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) }.as_bool() {
                    eprintln!("Shell_NotifyIconW(NIM_DELETE) failed");
                }
                st.added = false;
            }
        }
        if let Err(e) = unsafe { DestroyWindow(self.inner.hwnd) } {
            eprintln!("DestroyWindow on tray window failed: {e}");
        }
    }
}

fn show_native_menu(owner: HWND, anchor: Anchor, panel: &Panel) -> Option<Action> {
    let model = MenuModel::from_panel(panel, crate::hide::hears_esc());
    let Ok(menu) = build_menu(&model).inspect_err(|e| eprintln!("build tray menu failed: {e}"))
    else {
        return None;
    };
    let align = if unsafe { GetSystemMetrics(SM_MENUDROPALIGNMENT) } != 0 {
        TPM_RIGHTALIGN
    } else {
        TPM_LEFTALIGN
    };
    let flags = TPM_RIGHTBUTTON | TPM_RETURNCMD | align;
    sync_menu_theme(owner);
    // Only place the agent takes foreground focus, because the user activated the tray icon;
    // Win32 requires this so clicking outside dismisses the menu, and `WM_NULL` after so the
    // next click opens it without a double click.
    let _ = unsafe { SetForegroundWindow(owner) };
    let picked = unsafe { TrackPopupMenuEx(menu.0, flags.0, anchor.x, anchor.y, owner, None) };
    if let Err(e) = unsafe { PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0)) } {
        eprintln!("PostMessageW(WM_NULL) after tray menu failed: {e}");
    }
    drop(menu);
    u16::try_from(picked.0).ok().and_then(|id| model.action(id))
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { dispatch_window(hwnd, msg, wparam, lparam, handle_message) }
}

fn handle_message(
    state: &WindowState,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    if state.taskbar_created != 0 && msg == state.taskbar_created {
        state.sync(None, true);
        return Some(LRESULT(0));
    }
    match msg {
        WM_TRAY_CALLBACK => {
            state.handle_click(wparam, lparam);
            Some(LRESULT(0))
        }
        WM_DPICHANGED => {
            let dpi = (wparam.0 & 0xFFFF) as u32;
            state.sync((dpi > 0).then_some(dpi), false);
            Some(LRESULT(0))
        }
        WM_DISPLAYCHANGE => {
            state.sync(None, false);
            Some(LRESULT(0))
        }
        WM_SETTINGCHANGE => {
            let section = setting_section(lparam);
            let high_contrast_changed = SYSTEM_PARAMETERS_INFO_ACTION(wparam.0 as u32)
                == SPI_SETHIGHCONTRAST
                || section
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("HighContrast"));
            let theme_changed = high_contrast_changed
                || section
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("ImmersiveColorSet"));
            if theme_changed {
                sync_menu_theme(state.hwnd);
            }
            if theme_changed || is_screens_setting_change(wparam, section.as_deref()) {
                state.sync(None, false);
            }
            None
        }
        WM_THEMECHANGED | WM_SYSCOLORCHANGE => {
            sync_menu_theme(state.hwnd);
            state.sync(None, false);
            None
        }
        _ => None,
    }
}

fn icon_size(hwnd: HWND, dpi_override: Option<u32>) -> u32 {
    let dpi = resolve_icon_dpi(
        dpi_override,
        || match unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) } {
            Ok(taskbar) if !taskbar.0.is_null() => unsafe { GetDpiForWindow(taskbar) },
            _ => 0,
        },
        || unsafe { GetDpiForWindow(hwnd) },
        || unsafe { GetDpiForSystem() },
    );
    match unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) } {
        raw if raw > 0 => (raw as u32).clamp(1, 256),
        _ => 16,
    }
}

fn is_high_contrast() -> bool {
    let mut hc = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some((&mut hc as *mut HIGHCONTRASTW).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok();
    ok && hc.dwFlags.contains(HCF_HIGHCONTRASTON)
}

fn high_contrast_dark_background() -> Option<bool> {
    is_high_contrast().then(|| is_dark_colorref(unsafe { GetSysColor(COLOR_WINDOW) }))
}

fn is_dark_taskbar() -> bool {
    if let Some(dark) = high_contrast_dark_background() {
        return dark;
    }
    let (mut data, mut len) = (0u32, size_of::<u32>() as u32);
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PERSONALIZE_KEY,
            LIGHT_THEME_VALUE,
            RRF_RT_REG_DWORD,
            None,
            Some((&mut data as *mut u32).cast()),
            Some(&mut len),
        )
    };
    err != ERROR_SUCCESS || data == 0
}

fn create_icon(sleeping: bool, dark: bool, target_size: u32) -> Option<OwnedIcon> {
    struct OwnedBitmap(HBITMAP);
    impl Drop for OwnedBitmap {
        fn drop(&mut self) {
            if !unsafe { DeleteObject(self.0.into()) }.as_bool() {
                eprintln!("DeleteObject on icon bitmap failed");
            }
        }
    }

    let (px_size, bgra) = render_icon(sleeping, dark, target_size);
    let size = px_size as i32;
    let header = BITMAPV5HEADER {
        bV5Size: size_of::<BITMAPV5HEADER>() as u32,
        bV5Width: size,
        bV5Height: -size,
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5RedMask: 0x00FF_0000,
        bV5GreenMask: 0x0000_FF00,
        bV5BlueMask: 0x0000_00FF,
        bV5AlphaMask: 0xFF00_0000,
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let color = OwnedBitmap(
        unsafe {
            CreateDIBSection(
                None,
                (&header as *const BITMAPV5HEADER).cast::<BITMAPINFO>(),
                DIB_RGB_COLORS,
                &mut bits,
                None,
                0,
            )
        }
        .inspect_err(|e| eprintln!("CreateDIBSection for tray icon failed: {e}"))
        .ok()?,
    );
    unsafe { std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits.cast::<u8>(), bgra.len()) };

    let mask_bits = build_and_mask(&bgra, px_size);
    let mask_raw = unsafe { CreateBitmap(size, size, 1, 1, Some(mask_bits.as_ptr().cast())) };
    if mask_raw.is_invalid() {
        eprintln!("CreateBitmap for tray icon mask failed");
        return None;
    }
    let mask = OwnedBitmap(mask_raw);
    let info = ICONINFO {
        fIcon: true.into(),
        hbmMask: mask.0,
        hbmColor: color.0,
        ..Default::default()
    };
    unsafe { CreateIconIndirect(&info) }
        .inspect_err(|e| eprintln!("CreateIconIndirect failed: {e}"))
        .ok()
        .map(OwnedIcon)
}

fn build_menu(model: &MenuModel) -> io::Result<OwnedMenu> {
    build_menu_entries(model.entries(), model.default_command_id())
}

fn build_menu_entries(entries: &[Entry], default_id: Option<u16>) -> io::Result<OwnedMenu> {
    let menu = OwnedMenu(unsafe { CreatePopupMenu() }.map_err(win32_to_io)?);
    for (pos, (entry, mut wide)) in entries.iter().zip(encode_menu_labels(entries)).enumerate() {
        let mut sub_menu = None;
        let mii = match entry {
            Entry::Separator => MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_FTYPE,
                fType: MFT_SEPARATOR,
                ..Default::default()
            },
            Entry::Submenu { entries, .. } => {
                let sub = build_menu_entries(entries, None)?;
                let handle = sub.0;
                sub_menu = Some(sub);
                MENUITEMINFOW {
                    cbSize: size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_STRING | MIIM_SUBMENU,
                    hSubMenu: handle,
                    dwTypeData: PWSTR(wide.as_mut_ptr()),
                    ..Default::default()
                }
            }
            Entry::Item { check, id, .. } => {
                let mut ftype = MFT_STRING;
                if matches!(check, Check::Radio(_)) {
                    ftype |= MFT_RADIOCHECK;
                }
                let mut fstate = if id.is_some() {
                    MFS_ENABLED
                } else {
                    MFS_DISABLED
                };
                if matches!(check, Check::Check(true) | Check::Radio(true)) {
                    fstate |= MFS_CHECKED;
                }
                if id.is_some() && *id == default_id {
                    fstate |= MFS_DEFAULT;
                }
                MENUITEMINFOW {
                    cbSize: size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_ID | MIIM_STRING | MIIM_STATE | MIIM_FTYPE,
                    fType: ftype,
                    fState: fstate,
                    wID: u32::from(id.unwrap_or(0)),
                    dwTypeData: PWSTR(wide.as_mut_ptr()),
                    ..Default::default()
                }
            }
        };
        unsafe { InsertMenuItemW(menu.0, pos as u32, true, &mii) }.map_err(win32_to_io)?;
        if let Some(sub) = sub_menu {
            // Ownership transferred to `menu`; `DestroyMenu(menu.0)` destroys attached submenus.
            std::mem::forget(sub);
        }
    }
    Ok(menu)
}

#[cfg(test)]
mod tests {
    use effects_core::Settings;
    use effects_core::panel::{Context, Event, State};
    use windows::Win32::UI::WindowsAndMessaging::{GetMenuItemCount, GetMenuItemInfoW};

    use super::*;

    fn read_menu_item_text(hmenu: HMENU, index: u32) -> String {
        let mut buf = [0u16; 128];
        let mut mii = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_STRING,
            dwTypeData: PWSTR(buf.as_mut_ptr()),
            cch: buf.len() as u32,
            ..Default::default()
        };
        unsafe { GetMenuItemInfoW(hmenu, index, true, &mut mii) }.expect("GetMenuItemInfoW(text)");
        String::from_utf16(&buf[..mii.cch as usize]).unwrap()
    }

    fn assert_hmenu_matches(hmenu: HMENU, entries: &[Entry], default_id: Option<u16>) {
        assert_eq!(
            unsafe { GetMenuItemCount(Some(hmenu)) } as usize,
            entries.len()
        );
        let labels = encode_menu_labels(entries);
        for (i, (entry, expected)) in entries.iter().zip(labels).enumerate() {
            let mut mii = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_ID | MIIM_STATE | MIIM_FTYPE | MIIM_SUBMENU,
                ..Default::default()
            };
            unsafe { GetMenuItemInfoW(hmenu, i as u32, true, &mut mii) }.expect("GetMenuItemInfoW");
            match entry {
                Entry::Separator => assert!(mii.fType.contains(MFT_SEPARATOR)),
                Entry::Submenu { entries, .. } => {
                    assert!(!mii.hSubMenu.is_invalid());
                    assert_eq!(
                        read_menu_item_text(hmenu, i as u32),
                        String::from_utf16(&expected[..expected.len() - 1]).unwrap()
                    );
                    assert_hmenu_matches(mii.hSubMenu, entries, None);
                }
                Entry::Item { check, id, .. } => {
                    assert_eq!(
                        read_menu_item_text(hmenu, i as u32),
                        String::from_utf16(&expected[..expected.len() - 1]).unwrap()
                    );
                    assert_eq!(mii.wID, u32::from(id.unwrap_or(0)));
                    assert_eq!(mii.fState.contains(MFS_DISABLED), id.is_none());
                    assert_eq!(
                        mii.fState.contains(MFS_CHECKED),
                        matches!(check, Check::Check(true) | Check::Radio(true))
                    );
                    assert_eq!(
                        mii.fState.contains(MFS_DEFAULT),
                        id.is_some() && *id == default_id
                    );
                    assert_eq!(
                        mii.fType.contains(MFT_RADIOCHECK),
                        matches!(check, Check::Radio(_))
                    );
                }
            }
        }
    }

    #[test]
    fn native_menu_builds_all_items_states_and_submenus_without_showing() {
        let settings = Settings {
            dock_support: true,
            ..Default::default()
        };
        let panel = Panel::new(
            &settings,
            Context {
                status: State::Snowing.status(false, false),
                event: Event::Idle,
                event_available: true,
                can_remove: false,
                has_home: true,
                can_undo_remove: true,
                can_hide_else: true,
                else_hidden: true,
            },
            |_| 0,
        );
        let model = MenuModel::from_panel(&panel, true);
        assert!(model.default_command_id().is_some());
        let menu = build_menu(&model).expect("build native popup menu");
        assert_hmenu_matches(menu.0, model.entries(), model.default_command_id());

        let no_home_panel = Panel::new(
            &settings,
            Context {
                status: State::Snowing.status(false, false),
                event: Event::Idle,
                event_available: true,
                can_remove: false,
                has_home: false,
                can_undo_remove: false,
                can_hide_else: true,
                else_hidden: false,
            },
            |_| 0,
        );
        let no_home_model = MenuModel::from_panel(&no_home_panel, true);
        assert_eq!(no_home_model.default_command_id(), None);
        let no_home_menu = build_menu(&no_home_model).expect("build native popup menu");
        assert_hmenu_matches(no_home_menu.0, no_home_model.entries(), None);
    }
}
