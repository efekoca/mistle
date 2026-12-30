//! Starting at sign-in.

use effects_core::tr;

/// Task ID declared in `<desktop:StartupTask>` for packaged (MSIX) builds.
pub const STARTUP_TASK_ID: &str = "MistleStartup";

/// Sign-in startup status, mirroring `platform-mac/src/login.rs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Login {
    pub enabled: bool,
    pub requires_approval: bool,
}

/// Shared `effects_core::ipc::State` fields for launch at login.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProtocolStatus {
    pub launch_at_login: bool,
    pub launch_at_login_available: bool,
    pub launch_at_login_requires_approval: Option<bool>,
}

impl ProtocolStatus {
    pub fn from_login(login: Option<Login>) -> Self {
        Self {
            launch_at_login: login.is_some_and(|l| l.enabled),
            launch_at_login_available: login.is_some(),
            launch_at_login_requires_approval: login.map(|l| l.requires_approval),
        }
    }
}

/// Host-compilable mirror of WinRT `Windows.ApplicationModel.StartupTaskState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupTaskState {
    Disabled,
    DisabledByUser,
    Enabled,
    DisabledByPolicy,
    EnabledByPolicy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupTaskAction {
    RequestEnable,
    Disable,
    NoChange,
}

impl StartupTaskState {
    pub const fn to_login(self) -> Option<Login> {
        let (enabled, requires_approval) = match self {
            Self::Enabled | Self::EnabledByPolicy => (true, false),
            Self::Disabled => (false, false),
            // Only Settings > Apps > Startup can re-enable a user-disabled task.
            Self::DisabledByUser => (false, true),
            Self::DisabledByPolicy => return None,
        };
        Some(Login {
            enabled,
            requires_approval,
        })
    }

    pub fn plan(self, on: bool) -> Result<StartupTaskAction, &'static str> {
        match (self, on) {
            (Self::Disabled, true) => Ok(StartupTaskAction::RequestEnable),
            (Self::Enabled, false) => Ok(StartupTaskAction::Disable),
            (Self::DisabledByPolicy, true) => {
                Err(tr("Your organization doesn’t allow Launch at Login."))
            }
            (Self::EnabledByPolicy, false) => {
                Err(tr("Your organization keeps Launch at Login on."))
            }
            _ => Ok(StartupTaskAction::NoChange),
        }
    }

    pub fn finish(self, on: bool) -> Result<Option<Login>, String> {
        self.plan(on)
            .map(|_| self.to_login())
            .map_err(str::to_owned)
    }
}

/// Strips a `\\?\` verbatim prefix from a drive-letter path (`\\?\C:\...` -> `C:\...`).
pub fn strip_verbatim_prefix(path: &str) -> &str {
    match path.strip_prefix(r"\\?\") {
        Some(r) if matches!(r.as_bytes(), [b'A'..=b'Z' | b'a'..=b'z', b':', ..]) => r,
        _ => path,
    }
}

/// Wraps `arg` in double quotes following `CommandLineToArgvW` backslash/quote escaping rules.
pub fn quote_always(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut slashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            slashes += 1;
            continue;
        }
        // `2n + 1` backslashes before `"` decode to `n` literal backslashes and `"`.
        let n = if ch == '"' { slashes * 2 + 1 } else { slashes };
        out.extend(std::iter::repeat_n('\\', n));
        slashes = 0;
        out.push(ch);
    }
    // `2n` trailing backslashes decode to `n` literal backslashes without escaping closing `"`.
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    out
}

pub fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        arg.to_owned()
    } else {
        quote_always(arg)
    }
}

pub fn command_line(exe: &str, args: &[&str]) -> String {
    let mut cmd = quote_always(strip_verbatim_prefix(exe));
    for arg in args {
        cmd.push(' ');
        cmd.push_str(&quote_arg(arg));
    }
    cmd
}

/// The system starts a `Run` command of up to 260 characters.
fn fits_run_key(command: &str) -> bool {
    command.encode_utf16().count() <= 260
}

pub fn run_command(exe: &str) -> Result<String, String> {
    let command = command_line(exe, &[]);
    if fits_run_key(&command) {
        Ok(command)
    } else {
        Err(tr("The path to Mistle is too long for Launch at Login. Move Mistle to a shorter path and try again.").into())
    }
}

/// Extracts `argv[0]` following `CommandLineToArgvW`'s program-name rules (no backslash escaping).
pub fn extract_argv0(command: &str) -> Option<&str> {
    let s = command.trim_start_matches([' ', '\t']);
    if let Some(rest) = s.strip_prefix('"') {
        let exe = &rest[..rest.find('"').unwrap_or(rest.len())];
        (!exe.is_empty()).then_some(exe)
    } else {
        (!s.is_empty()).then(|| &s[..s.find([' ', '\t']).unwrap_or(s.len())])
    }
}

pub fn entry_matches_exe(stored_command: &str, exe: &str) -> bool {
    extract_argv0(stored_command).is_some_and(|stored| {
        strip_verbatim_prefix(stored).to_lowercase() == strip_verbatim_prefix(exe).to_lowercase()
    })
}

pub fn encode_reg_sz(value: &str) -> Vec<u8> {
    value
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

pub fn decode_reg_sz(bytes: &[u8]) -> String {
    let u: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&u)
}

/// Windows stores `REG_BINARY` entries under `Explorer\StartupApproved\Run` where an odd first
/// byte (`0x03`, `0x07`, …) means the user disabled startup and an even byte (`0x02`, `0x06`, …)
/// means enabled.
pub fn startup_approved_disabled(bytes: &[u8]) -> bool {
    bytes.first().is_some_and(|&b| (b & 1) != 0)
}

/// Combines the `Run` value and optional `Explorer\StartupApproved\Run` bytes into an unpackaged
/// `Login` status.
pub fn registry_login(run_value: Option<&[u8]>, approved_value: Option<&[u8]>, exe: &str) -> Login {
    let command = run_value.map(decode_reg_sz);
    if !command.is_some_and(|c| fits_run_key(&c) && entry_matches_exe(&c, exe)) {
        return Login {
            enabled: false,
            requires_approval: false,
        };
    }
    if approved_value.is_some_and(startup_approved_disabled) {
        return Login {
            enabled: false,
            requires_approval: true,
        };
    }
    Login {
        enabled: true,
        requires_approval: false,
    }
}

#[cfg(any(windows, test))]
type BoxedCallback<T> = Box<dyn FnOnce(T) + Send>;

/// Thread-safe one-shot callback so errors registering async handlers still notify callers.
#[cfg(any(windows, test))]
struct OnceCallback<T>(std::sync::Arc<std::sync::Mutex<Option<BoxedCallback<T>>>>);

#[cfg(any(windows, test))]
impl<T> Clone for OnceCallback<T> {
    fn clone(&self) -> Self {
        Self(std::sync::Arc::clone(&self.0))
    }
}

#[cfg(any(windows, test))]
impl<T> OnceCallback<T> {
    fn new(f: impl FnOnce(T) + Send + 'static) -> Self {
        Self(std::sync::Arc::new(std::sync::Mutex::new(Some(Box::new(
            f,
        )))))
    }

    fn call(&self, value: T) {
        let cb = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(cb) = cb {
            cb(value);
        }
    }
}

#[cfg(windows)]
mod sys {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::io;
    use std::mem::size_of;

    use windows::ApplicationModel::{StartupTask, StartupTaskState as WinState};
    use windows::Win32::Foundation::{
        ERROR_CLASS_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_INSUFFICIENT_BUFFER,
        ERROR_MORE_DATA, ERROR_SUCCESS, ERROR_UNSUPPORTED_TYPE, GetLastError, HINSTANCE, HWND,
        LPARAM, LRESULT, WIN32_ERROR, WPARAM,
    };
    use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER as HKCU, REG_ROUTINE_FLAGS, REG_SZ, RRF_NOEXPAND, RRF_RT_REG_BINARY,
        RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_MESSAGE, IsWindow, PostMessageW,
        RegisterClassExW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WNDCLASSEXW,
    };
    use windows::core::{AgileReference, HSTRING, PCWSTR, w};

    use super::*;

    const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const STARTUP_APPROVED_KEY: PCWSTR =
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
    const VALUE_NAME: PCWSTR = w!("Mistle");
    const DISPATCH_CLASS: PCWSTR = w!("MistleLoginStaDispatch");
    const WM_RUN_STA: u32 = WM_APP + 1;

    struct StaDispatcher {
        hwnd: HWND,
    }

    impl Drop for StaDispatcher {
        fn drop(&mut self) {
            if !self.hwnd.0.is_null() && unsafe { IsWindow(Some(self.hwnd)) }.as_bool() {
                let _ = unsafe { DestroyWindow(self.hwnd) };
            }
        }
    }

    #[derive(Clone, Copy)]
    struct StaHwnd(usize);

    impl StaHwnd {
        fn new(hwnd: HWND) -> Self {
            Self(hwnd.0 as usize)
        }

        fn hwnd(self) -> HWND {
            HWND(self.0 as *mut c_void)
        }
    }

    thread_local! {
        static STA_DISPATCHER: RefCell<Option<StaDispatcher>> = const { RefCell::new(None) };
    }

    struct EnableRequest {
        task: AgileReference<StartupTask>,
        done: OnceCallback<Result<Option<Login>, String>>,
    }

    fn create_sta_window() -> Result<HWND, String> {
        let hinstance = HINSTANCE::from(
            unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandleW: {e}"))?,
        );
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(sta_wnd_proc),
            hInstance: hinstance,
            lpszClassName: DISPATCH_CLASS,
            ..Default::default()
        };
        if unsafe { RegisterClassExW(&class) } == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_CLASS_ALREADY_EXISTS {
                return Err(format!(
                    "RegisterClassExW: {}",
                    io::Error::from_raw_os_error(err.0 as i32)
                ));
            }
        }
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                DISPATCH_CLASS,
                PCWSTR::null(),
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(hinstance),
                None,
            )
        }
        .map_err(|e| format!("CreateWindowExW: {e}"))
    }

    fn sta_dispatcher_hwnd() -> Result<StaHwnd, String> {
        STA_DISPATCHER.with(|cell| {
            let mut slot = cell.borrow_mut();
            if let Some(dispatcher) = slot.as_ref()
                && unsafe { IsWindow(Some(dispatcher.hwnd)) }.as_bool()
            {
                return Ok(StaHwnd::new(dispatcher.hwnd));
            }
            let hwnd = create_sta_window()?;
            *slot = Some(StaDispatcher { hwnd });
            Ok(StaHwnd::new(hwnd))
        })
    }

    // `StartupTask::RequestEnableAsync` must be invoked from the STA UI thread, not `GetAsync`'s
    // MTA completion thread.
    fn dispatch_request_enable(
        sta: StaHwnd,
        task: StartupTask,
        done: OnceCallback<Result<Option<Login>, String>>,
    ) {
        let agile = match AgileReference::new(&task) {
            Ok(r) => r,
            Err(e) => return done.call(Err(format!("AgileReference::new(StartupTask): {e}"))),
        };
        let raw = Box::into_raw(Box::new(EnableRequest { task: agile, done }));
        if let Err(e) = unsafe {
            PostMessageW(
                Some(sta.hwnd()),
                WM_RUN_STA,
                WPARAM(0),
                LPARAM(raw as isize),
            )
        } {
            // SAFETY: `PostMessageW` failed, so `sta_wnd_proc` will never receive `raw`.
            let req = unsafe { Box::from_raw(raw) };
            req.done.call(Err(format!("PostMessageW(WM_RUN_STA): {e}")));
        }
    }

    fn run_request_enable_on_sta(req: EnableRequest) {
        let EnableRequest { task, done } = req;
        let task = match task.resolve() {
            Ok(t) => t,
            Err(e) => return done.call(Err(format!("AgileReference::resolve(StartupTask): {e}"))),
        };
        match task.RequestEnableAsync() {
            Err(e) => done.call(Err(format!("StartupTask::RequestEnableAsync: {e}"))),
            Ok(op) => {
                let cb = done.clone();
                if let Err(e) = op.when(move |r| {
                    cb.call(
                        r.map_err(|e| format!("StartupTask::RequestEnableAsync: {e}"))
                            .and_then(parse_state)
                            .and_then(|s| s.finish(true)),
                    );
                }) {
                    done.call(Err(format!(
                        "StartupTask::RequestEnableAsync SetCompleted: {e}"
                    )));
                }
            }
        }
    }

    unsafe extern "system" fn sta_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_RUN_STA && lparam.0 != 0 {
            // SAFETY: `lparam` was boxed in `dispatch_request_enable` and posted once here.
            let req = unsafe { Box::from_raw(lparam.0 as *mut EnableRequest) };
            run_request_enable_on_sta(*req);
            return LRESULT(0);
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    /// Non-blocking query (`None`) or toggle (`Some(on)`) for unpackaged and MSIX builds.
    /// `Ok(None)` means unavailable by policy; `done` may run synchronously or on a WinRT thread,
    /// so the run loop should post a window message from it.
    pub fn run_async(
        change: Option<bool>,
        done: impl FnOnce(Result<Option<Login>, String>) + Send + 'static,
    ) {
        let done = OnceCallback::new(done);
        if !is_packaged() {
            return done.call(match change {
                None => current_registry().map(Some),
                Some(on) => set_registry(on).and_then(|()| current_registry()).map(Some),
            });
        }
        let sta = if change == Some(true) {
            match sta_dispatcher_hwnd() {
                Ok(sta) => Some(sta),
                Err(e) => return done.call(Err(format!("login STA dispatcher: {e}"))),
            }
        } else {
            None
        };
        let op = match StartupTask::GetAsync(&HSTRING::from(STARTUP_TASK_ID)) {
            Ok(op) => op,
            Err(e) => return done.call(Err(format!("StartupTask::GetAsync: {e}"))),
        };
        let cb = done.clone();
        if let Err(e) = op.when(move |res| {
            let task = match res {
                Ok(t) => t,
                Err(e) => return cb.call(Err(format!("StartupTask::GetAsync: {e}"))),
            };
            let state = match task_state(&task) {
                Ok(s) => s,
                Err(e) => return cb.call(Err(e)),
            };
            let Some(on) = change else {
                return cb.call(Ok(state.to_login()));
            };
            match state.plan(on) {
                Ok(StartupTaskAction::RequestEnable) => match sta {
                    Some(sta) => dispatch_request_enable(sta, task, cb),
                    None => cb.call(Err("missing STA dispatcher for RequestEnableAsync".into())),
                },
                Ok(StartupTaskAction::Disable) => cb.call(
                    task.Disable()
                        .map_err(|e| format!("StartupTask::Disable: {e}"))
                        .and_then(|()| task_state(&task))
                        .and_then(|s| s.finish(false)),
                ),
                Ok(StartupTaskAction::NoChange) => cb.call(Ok(state.to_login())),
                Err(msg) => cb.call(Err(msg.into())),
            }
        }) {
            done.call(Err(format!("StartupTask::GetAsync SetCompleted: {e}")));
        }
    }

    // MSIX virtualizes registry writes, so packaged builds must use WinRT `StartupTask`.
    fn is_packaged() -> bool {
        let mut len = 0u32;
        matches!(
            unsafe { GetCurrentPackageFullName(&mut len, None) },
            ERROR_SUCCESS | ERROR_INSUFFICIENT_BUFFER
        )
    }

    fn task_state(task: &StartupTask) -> Result<StartupTaskState, String> {
        task.State()
            .map_err(|e| format!("StartupTask::State: {e}"))
            .and_then(parse_state)
    }

    fn parse_state(raw: WinState) -> Result<StartupTaskState, String> {
        match raw {
            WinState::Disabled => Ok(StartupTaskState::Disabled),
            WinState::DisabledByUser => Ok(StartupTaskState::DisabledByUser),
            WinState::Enabled => Ok(StartupTaskState::Enabled),
            WinState::DisabledByPolicy => Ok(StartupTaskState::DisabledByPolicy),
            WinState::EnabledByPolicy => Ok(StartupTaskState::EnabledByPolicy),
            other => Err(format!("unknown StartupTaskState({})", other.0)),
        }
    }

    fn set_registry(on: bool) -> Result<(), String> {
        if !on {
            let err = unsafe { RegDeleteKeyValueW(HKCU, RUN_KEY, VALUE_NAME) };
            if err == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            return check_reg("delete Run value", err);
        }
        let bytes = encode_reg_sz(&run_command(&current_exe()?)?);
        let (ptr, len) = (Some(bytes.as_ptr().cast()), bytes.len() as u32);
        let err = unsafe { RegSetKeyValueW(HKCU, RUN_KEY, VALUE_NAME, REG_SZ.0, ptr, len) };
        check_reg("write Run value", err)
    }

    fn read_reg_value(
        key: PCWSTR,
        flags: REG_ROUTINE_FLAGS,
        ctx: &str,
    ) -> Result<Option<Vec<u8>>, String> {
        let mut buf = vec![0u8; 512];
        for _ in 0..3 {
            let mut len = buf.len() as u32;
            let ptr = Some(buf.as_mut_ptr().cast());
            let err =
                unsafe { RegGetValueW(HKCU, key, VALUE_NAME, flags, None, ptr, Some(&mut len)) };
            match err {
                ERROR_FILE_NOT_FOUND | ERROR_UNSUPPORTED_TYPE => return Ok(None),
                ERROR_MORE_DATA => {
                    buf.resize(len as usize, 0);
                    continue;
                }
                _ => {
                    check_reg(ctx, err)?;
                    buf.truncate(len as usize);
                    return Ok(Some(buf));
                }
            }
        }
        Err(format!("{ctx}: registry value kept changing while reading"))
    }

    fn current_registry() -> Result<Login, String> {
        let exe = current_exe()?;
        let run = read_reg_value(
            RUN_KEY,
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
            "read Run value",
        )?;
        let matched = run
            .as_deref()
            .is_some_and(|bytes| entry_matches_exe(&decode_reg_sz(bytes), &exe));
        let approved = if matched {
            read_reg_value(
                STARTUP_APPROVED_KEY,
                RRF_RT_REG_BINARY,
                "read StartupApproved value",
            )?
        } else {
            None
        };
        Ok(registry_login(run.as_deref(), approved.as_deref(), &exe))
    }

    fn current_exe() -> Result<String, String> {
        let p = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
        p.to_str()
            .map(str::to_owned)
            .ok_or_else(|| "executable path is not valid UTF-8".into())
    }

    fn check_reg(ctx: &str, err: WIN32_ERROR) -> Result<(), String> {
        (err == ERROR_SUCCESS)
            .then_some(())
            .ok_or_else(|| format!("{ctx}: {}", io::Error::from_raw_os_error(err.0 as i32)))
    }
}

#[cfg(windows)]
pub use sys::run_async;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_task_state_maps_to_login_and_ipc_fields() {
        use StartupTaskState::*;

        let check = |s: StartupTaskState, on, avail, appr: Option<bool>| {
            let expected = appr.map(|requires_approval| Login {
                enabled: on,
                requires_approval,
            });
            assert_eq!(s.to_login(), expected, "{s:?}");
            let ipc = ProtocolStatus::from_login(s.to_login());
            assert_eq!(ipc.launch_at_login, on);
            assert_eq!(ipc.launch_at_login_available, avail);
            assert_eq!(ipc.launch_at_login_requires_approval, appr);
        };
        check(Disabled, false, true, Some(false));
        check(DisabledByUser, false, true, Some(true));
        check(Enabled, true, true, Some(false));
        check(DisabledByPolicy, false, false, None);
        check(EnabledByPolicy, true, true, Some(false));
    }

    #[test]
    fn startup_task_change_plan_and_finish_handle_all_states_and_policy() {
        use StartupTaskAction::*;
        use StartupTaskState::*;

        let off = "Your organization doesn’t allow Launch at Login.";
        let on = "Your organization keeps Launch at Login on.";
        for (state, req, expected) in [
            (Disabled, true, Ok(RequestEnable)),
            (Enabled, false, Ok(Disable)),
            (DisabledByPolicy, true, Err(off)),
            (EnabledByPolicy, false, Err(on)),
            (Enabled, true, Ok(NoChange)),
            (EnabledByPolicy, true, Ok(NoChange)),
            (DisabledByUser, true, Ok(NoChange)),
            (Disabled, false, Ok(NoChange)),
            (DisabledByUser, false, Ok(NoChange)),
            (DisabledByPolicy, false, Ok(NoChange)),
        ] {
            assert_eq!(state.plan(req), expected, "{state:?} req={req}");
            assert_eq!(
                state.finish(req),
                expected.map(|_| state.to_login()).map_err(str::to_owned)
            );
        }
    }

    #[test]
    fn quote_arg_handles_spaces_quotes_and_trailing_backslashes() {
        for (input, expected) in [
            ("--fps", "--fps"),
            ("", r#""""#),
            (
                r"C:\Program Files\Mistle\mistle.exe",
                r#""C:\Program Files\Mistle\mistle.exe""#,
            ),
            (r"C:\My Folder\", r#""C:\My Folder\\""#),
            (r"C:\My Folder\\", r#""C:\My Folder\\\\""#),
            (r#"say "hi""#, r#""say \"hi\"""#),
            (r#"a\"b"#, r#""a\\\"b""#),
            (r#"a\\"b"#, r#""a\\\\\"b""#),
            (r#"a\\\"b\"#, r#""a\\\\\\\"b\\""#),
            ("a\tb", "\"a\tb\""),
            (
                r"C:\Users\Ömer Kaya\Mistle\",
                r#""C:\Users\Ömer Kaya\Mistle\\""#,
            ),
        ] {
            assert_eq!(quote_arg(input), expected, "{input:?}");
        }
        assert_eq!(quote_always(r"C:\Mistle\"), r#""C:\Mistle\\""#);
    }

    #[test]
    fn command_line_always_quotes_exe_strips_verbatim_and_formats_args() {
        let exe = r"C:\Program Files\Mistle\mistle.exe";
        let c = command_line;
        assert_eq!(c(r"C:\Mistle\mistle.exe", &[]), r#""C:\Mistle\mistle.exe""#);
        assert_eq!(
            c(&format!(r"\\?\{exe}"), &["--fps", "30"]),
            format!(r#""{exe}" --fps 30"#)
        );
        assert_eq!(
            c(exe, &["--dir", r"C:\My Data\"]),
            format!(r#""{exe}" --dir "C:\My Data\\""#)
        );
        let unc = r"\\?\UNC\server\share\mistle.exe";
        assert_eq!(strip_verbatim_prefix(unc), unc);
    }

    #[test]
    fn stored_run_entry_matching_handles_quoting_args_case_and_verbatim_paths() {
        let exe = r"C:\Program Files\Mistle\Mistle.exe";
        for s in [
            r#""C:\Program Files\Mistle\Mistle.exe""#,
            r#""c:\program files\mistle\mistle.exe" --fps 30"#,
            r#""\\?\C:\Program Files\Mistle\Mistle.exe""#,
        ] {
            assert!(entry_matches_exe(s, exe), "{s:?}");
        }
        let plain = r"C:\Mistle\mistle.exe";
        assert!(entry_matches_exe(r"C:\Mistle\Mistle.exe --fps 30", plain));
        for other in ["", r#""""#, r#""D:\Other\Mistle.exe""#] {
            assert!(!entry_matches_exe(other, exe), "{other:?}");
        }
    }

    #[test]
    fn reg_sz_utf16le_round_trips_and_tolerates_unterminated_values() {
        let original = r#""C:\Users\Ömer\Mistle\mistle.exe" --fps 30"#;
        let encoded = encode_reg_sz(original);
        assert!(encoded.ends_with(&[0, 0]));
        assert_eq!(decode_reg_sz(&encoded), original);
        assert_eq!(decode_reg_sz(&encoded[..encoded.len() - 2]), original);
        let mut extra = encoded.clone();
        extra.extend_from_slice(&encode_reg_sz("trailing"));
        assert_eq!(decode_reg_sz(&extra), original);
    }

    #[test]
    fn a_run_command_past_the_system_limit_is_refused_and_not_reported_as_on() {
        // Quoted, the first path makes a command of 260 characters.
        for (letters, fits) in [(251, true), (252, false)] {
            let exe = format!(r"C:\{}.exe", "ü".repeat(letters));
            assert_eq!(run_command(&exe).is_ok(), fits);
            let stored = encode_reg_sz(&command_line(&exe, &[]));
            assert_eq!(registry_login(Some(&stored), None, &exe).enabled, fits);
        }
    }

    #[test]
    fn startup_approved_disabled_treats_odd_first_byte_as_disabled() {
        assert!(!startup_approved_disabled(&[]));
        for enabled in [
            [0x00u8; 12].as_slice(),
            &[0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            &[0x06, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0],
            &[0xFE],
        ] {
            assert!(!startup_approved_disabled(enabled), "{enabled:?}");
        }
        for disabled in [
            [0x01u8].as_slice(),
            &[0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            &[
                0x07, 0, 0, 0, 0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0x01,
            ],
            &[0xFF],
        ] {
            assert!(startup_approved_disabled(disabled), "{disabled:?}");
        }
    }

    #[test]
    fn registry_login_respects_exe_match_and_startup_approved_flag() {
        let exe = r"C:\Program Files\Mistle\Mistle.exe";
        let matching = encode_reg_sz(&command_line(exe, &[]));
        let matching_unterminated = &matching[..matching.len() - 2];
        let matching_verbatim = encode_reg_sz(&format!(r#""\\?\{exe}" --fps 30"#));
        let other = encode_reg_sz(r#""D:\Other\Mistle.exe""#);

        let enabled_bytes = [0x02u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let disabled_03 = [0x03u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let disabled_07 = [0x07u8, 0, 0, 0, 0x80, 0x01, 0, 0, 0, 0, 0, 0];

        assert_eq!(
            registry_login(None, None, exe),
            Login {
                enabled: false,
                requires_approval: false,
            }
        );
        assert_eq!(
            registry_login(None, Some(&disabled_03), exe),
            Login {
                enabled: false,
                requires_approval: false,
            }
        );
        assert_eq!(
            registry_login(Some(&other), Some(&disabled_03), exe),
            Login {
                enabled: false,
                requires_approval: false,
            }
        );
        for (run, approved) in [
            (matching.as_slice(), None),
            (matching_unterminated, None),
            (matching_verbatim.as_slice(), Some([].as_slice())),
            (matching.as_slice(), Some(enabled_bytes.as_slice())),
        ] {
            assert_eq!(
                registry_login(Some(run), approved, exe),
                Login {
                    enabled: true,
                    requires_approval: false,
                }
            );
        }
        for disabled in [disabled_03.as_slice(), disabled_07.as_slice()] {
            let login = registry_login(Some(&matching), Some(disabled), exe);
            assert_eq!(
                login,
                Login {
                    enabled: false,
                    requires_approval: true,
                }
            );
            let ipc = ProtocolStatus::from_login(Some(login));
            assert!(!ipc.launch_at_login);
            assert!(ipc.launch_at_login_available);
            assert_eq!(ipc.launch_at_login_requires_approval, Some(true));
        }
    }

    #[test]
    fn once_callback_delivers_on_error_path_and_fires_at_most_once() {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen_clone = std::sync::Arc::clone(&seen);
        let done = OnceCallback::new(move |value: Result<i32, &str>| {
            seen_clone.lock().unwrap().push(value);
        });
        let moved_into_op = done.clone();
        // Simulate `op.when(...)` failing and dropping its closure before invoking it.
        drop(moved_into_op);
        done.call(Err("SetCompleted failed"));
        done.call(Ok(42));
        assert_eq!(*seen.lock().unwrap(), [Err("SetCompleted failed")]);

        let seen2 = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen2_clone = std::sync::Arc::clone(&seen2);
        let done2 = OnceCallback::new(move |value: i32| {
            seen2_clone.lock().unwrap().push(value);
        });
        let worker = done2.clone();
        worker.call(7);
        done2.call(99);
        assert_eq!(*seen2.lock().unwrap(), [7]);
    }
}
