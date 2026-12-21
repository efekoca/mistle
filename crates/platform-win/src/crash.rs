//! Local crash reports and panic hook installation on Windows.

use std::backtrace::{Backtrace, BacktraceStatus};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use effects_core::crash::{Panic, Reports, System};

/// Directory holding crash reports alongside `settings.json`.
pub fn reports_directory(settings: &Path) -> PathBuf {
    settings.with_file_name("Crashes")
}

/// Formats `RtlGetVersion`'s `(major, minor, build)` for the crash-report `OS:` header line.
pub fn format_os_version(version: Option<(u32, u32, u32)>) -> String {
    match version {
        Some((major, minor, build)) if major > 0 => format!("Windows {major}.{minor}.{build}"),
        _ => "Windows".to_owned(),
    }
}

/// Formats the MSIX package version for the crash-report header, falling back to `"dev"`.
pub fn format_build_version(version: Option<(u16, u16, u16, u16)>) -> String {
    match version {
        Some((major, minor, build, revision)) => format!("{major}.{minor}.{build}.{revision}"),
        None => "dev".to_owned(),
    }
}

fn first_non_empty(primary: Option<String>, fallback: Option<String>) -> String {
    primary
        .filter(|s| !s.is_empty())
        .or_else(|| fallback.filter(|s| !s.is_empty()))
        .unwrap_or_default()
}

#[cfg(any(windows, test))]
fn decode_wide_z(wide: &[u16]) -> String {
    let end = wide.iter().position(|&u| u == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}

fn thread_name(name: Option<&str>) -> &str {
    name.filter(|s| !s.is_empty()).unwrap_or("unnamed")
}

fn env_non_empty(name: &str) -> Option<String> {
    std::env::var_os(name)
        .map(|value| value.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
}

fn build_system(
    package: Option<(u16, u16, u16, u16)>,
    os: Option<(u32, u32, u32)>,
    profile: Option<String>,
    env_profile: Option<String>,
    user: Option<String>,
    env_user: Option<String>,
) -> System {
    System {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        build: format_build_version(package),
        os: format_os_version(os),
        home: first_non_empty(profile, env_profile),
        user: first_non_empty(user, env_user),
    }
}

fn system() -> System {
    build_system(
        sys::package_version(),
        sys::windows_version(),
        sys::known_profile(),
        env_non_empty("USERPROFILE"),
        sys::user_name(),
        env_non_empty("USERNAME"),
    )
}

fn start_reports(settings: &Path, system: System, now: SystemTime) -> Option<Reports> {
    Reports::start(Some(reports_directory(settings)), system, now)
        .ok()
        .flatten()
}

fn record_once(panicked: &AtomicBool, write: impl FnOnce()) {
    // A panic unwinding through a system callback can immediately cause a second panic.
    if !panicked.swap(true, Ordering::Relaxed) {
        write();
    }
}

/// Starts local crash reporting in the `Crashes` folder next to `settings` and installs a panic
/// hook that preserves the existing hook and writes at most one panic report.
pub fn install(settings: &Path) -> Option<Reports> {
    let reports = start_reports(settings, system(), SystemTime::now())?;
    let writer = reports.clone();
    let panicked = AtomicBool::new(false);
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        record_once(&panicked, || {
            let current = std::thread::current();
            let thread = thread_name(current.name());
            let trace = Backtrace::force_capture();
            let _ = writer.panic(
                SystemTime::now(),
                Panic {
                    thread,
                    payload: info.payload(),
                    location: info.location().map(|p| (p.file(), p.line(), p.column())),
                    backtrace: (trace.status() == BacktraceStatus::Captured).then_some(&trace),
                },
            );
        });
        default(info);
    }));
    Some(reports)
}

#[cfg(windows)]
mod sys {
    use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
    use windows::Win32::Storage::Packaging::Appx::{GetCurrentPackageId, PACKAGE_ID};
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
    use windows::Win32::System::WindowsProgramming::GetUserNameW;
    use windows::Win32::UI::Shell::{FOLDERID_Profile, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    use windows::core::{PWSTR, s, w};

    use super::decode_wide_z;

    pub(super) fn package_version() -> Option<(u16, u16, u16, u16)> {
        let mut len = 0u32;
        // SAFETY: Querying required buffer size with a null buffer pointer.
        let status = unsafe { GetCurrentPackageId(&mut len, None) };
        if status != ERROR_INSUFFICIENT_BUFFER || (len as usize) < size_of::<PACKAGE_ID>() {
            return None;
        }
        // 8-byte aligned storage satisfies `PACKAGE_ID` alignment across Windows targets.
        let mut buf = vec![0u64; (len as usize).div_ceil(size_of::<u64>())];
        // SAFETY: `buf` is writable for at least `len` bytes.
        let status = unsafe { GetCurrentPackageId(&mut len, Some(buf.as_mut_ptr().cast())) };
        if status != ERROR_SUCCESS || (len as usize) < size_of::<PACKAGE_ID>() {
            return None;
        }
        // SAFETY: `GetCurrentPackageId` succeeded and wrote a `PACKAGE_ID` at the start of `buf`.
        let id = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast::<PACKAGE_ID>()) };
        // SAFETY: `PACKAGE_VERSION` is a POD union of `u64` and four `u16` version components.
        let v = unsafe { id.version.Anonymous.Anonymous };
        Some((v.Major, v.Minor, v.Build, v.Revision))
    }

    pub(super) fn windows_version() -> Option<(u32, u32, u32)> {
        type RtlGetVersionFn = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;

        // SAFETY: `ntdll.dll` is always mapped; `GetModuleHandleW` does not increment refcount.
        let ntdll = unsafe { GetModuleHandleW(w!("ntdll.dll")) }.ok()?;
        // SAFETY: Static ASCII symbol name in `ntdll.dll`.
        let proc = unsafe { GetProcAddress(ntdll, s!("RtlGetVersion")) }?;
        // SAFETY: `RtlGetVersion` takes `*mut OSVERSIONINFOW` and returns `NTSTATUS` (`i32`).
        let rtl_get_version: RtlGetVersionFn = unsafe { std::mem::transmute(proc) };

        let mut info = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        // SAFETY: `info.dwOSVersionInfoSize` matches `size_of::<OSVERSIONINFOW>()`.
        let status = unsafe { rtl_get_version(&mut info) };
        (status == 0).then_some((info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber))
    }

    pub(super) fn known_profile() -> Option<String> {
        struct CoTaskMem(*mut std::ffi::c_void);
        impl Drop for CoTaskMem {
            fn drop(&mut self) {
                if !self.0.is_null() {
                    // SAFETY: `self.0` was allocated by `SHGetKnownFolderPath` via `CoTaskMemAlloc`.
                    unsafe { CoTaskMemFree(Some(self.0)) };
                }
            }
        }

        // SAFETY: `FOLDERID_Profile` is a valid known-folder GUID; the returned buffer is freed
        // by `CoTaskMem` via `CoTaskMemFree`.
        let raw = unsafe { SHGetKnownFolderPath(&FOLDERID_Profile, KF_FLAG_DEFAULT, None) }.ok()?;
        let _free = CoTaskMem(raw.0.cast());
        if raw.is_null() {
            return None;
        }
        // SAFETY: `raw` is a non-null NUL-terminated UTF-16 string returned by `SHGetKnownFolderPath`.
        let wide = unsafe { raw.as_wide() };
        (!wide.is_empty()).then(|| String::from_utf16_lossy(wide))
    }

    pub(super) fn user_name() -> Option<String> {
        // `UNLEN + 1` (256 + NUL) covers standard Windows account names; retry once if larger.
        let mut buf = vec![0u16; 257];
        for _ in 0..2 {
            let mut len = buf.len() as u32;
            // SAFETY: `buf` is writable for `len` UTF-16 code units.
            match unsafe { GetUserNameW(Some(PWSTR(buf.as_mut_ptr())), &mut len) } {
                Ok(()) => {
                    let used = (len as usize).min(buf.len());
                    let decoded = decode_wide_z(&buf[..used]);
                    return (!decoded.is_empty()).then_some(decoded);
                }
                Err(e)
                    if e.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult()
                        && (len as usize) > buf.len() =>
                {
                    buf.resize(len as usize, 0);
                }
                Err(_) => return None,
            }
        }
        None
    }
}

#[cfg(not(windows))]
mod sys {
    pub(super) fn package_version() -> Option<(u16, u16, u16, u16)> {
        None
    }

    pub(super) fn windows_version() -> Option<(u32, u32, u32)> {
        None
    }

    pub(super) fn known_profile() -> Option<String> {
        None
    }

    pub(super) fn user_name() -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;

    fn now(ms: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_millis(ms)
    }

    #[test]
    fn reports_directory_sits_next_to_settings_file() {
        let base = std::env::temp_dir().join("Mistle");
        assert_eq!(
            reports_directory(&base.join("settings.json")),
            base.join("Crashes")
        );
        assert_eq!(
            reports_directory(Path::new("settings.json")),
            PathBuf::from("Crashes")
        );
    }

    #[test]
    fn os_version_formats_major_minor_build_and_falls_back() {
        assert_eq!(
            format_os_version(Some((10, 0, 22631))),
            "Windows 10.0.22631"
        );
        assert_eq!(
            format_os_version(Some((10, 0, 19045))),
            "Windows 10.0.19045"
        );
        assert_eq!(format_os_version(Some((0, 0, 0))), "Windows");
        assert_eq!(format_os_version(None), "Windows");
    }

    #[test]
    fn build_version_formats_msix_quad_and_falls_back_to_dev() {
        assert_eq!(format_build_version(Some((1, 2, 3, 4))), "1.2.3.4");
        assert_eq!(format_build_version(Some((0, 1, 0, 0))), "0.1.0.0");
        assert_eq!(format_build_version(None), "dev");
    }

    #[test]
    fn system_info_uses_primary_values_and_env_fallbacks() {
        let packaged = build_system(
            Some((2, 4, 6, 8)),
            Some((10, 0, 26100)),
            Some(r"C:\Users\Alice".into()),
            Some(r"C:\Users\Fallback".into()),
            Some("Alice".into()),
            Some("Fallback".into()),
        );
        assert_eq!(packaged.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(packaged.build, "2.4.6.8");
        assert_eq!(packaged.os, "Windows 10.0.26100");
        assert_eq!(packaged.home, r"C:\Users\Alice");
        assert_eq!(packaged.user, "Alice");

        let unpackaged = build_system(
            None,
            None,
            Some(String::new()),
            Some(r"C:\Users\EnvUser".into()),
            None,
            Some("EnvUser".into()),
        );
        assert_eq!(unpackaged.build, "dev");
        assert_eq!(unpackaged.os, "Windows");
        assert_eq!(unpackaged.home, r"C:\Users\EnvUser");
        assert_eq!(unpackaged.user, "EnvUser");

        let empty = build_system(None, None, None, Some(String::new()), None, None);
        assert!(empty.home.is_empty());
        assert!(empty.user.is_empty());
    }

    #[test]
    fn thread_name_and_wide_decoding_handle_empty_and_nul_terminated_inputs() {
        assert_eq!(thread_name(Some("render")), "render");
        assert_eq!(thread_name(Some("")), "unnamed");
        assert_eq!(thread_name(None), "unnamed");

        let wide: Vec<u16> = "Ömer\0trailing".encode_utf16().collect();
        assert_eq!(decode_wide_z(&wide), "Ömer");
        let no_nul: Vec<u16> = "Alice".encode_utf16().collect();
        assert_eq!(decode_wide_z(&no_nul), "Alice");
        assert_eq!(decode_wide_z(&[0]), "");
        assert_eq!(decode_wide_z(&[]), "");
    }

    #[test]
    fn second_panic_while_recording_is_ignored() {
        let dir = std::env::temp_dir().join(format!("mistle-win-crash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let settings = dir.join("settings.json");
        let system = build_system(
            Some((1, 0, 2, 0)),
            Some((10, 0, 22631)),
            Some(r"C:\Users\Alice".into()),
            None,
            Some("Alice".into()),
            None,
        );
        let reports = start_reports(&settings, system, now(100)).expect("start crash reports");
        let panicked = AtomicBool::new(false);

        record_once(&panicked, || {
            reports
                .panic(
                    now(101),
                    Panic {
                        thread: thread_name(Some("render")),
                        payload: &"first panic",
                        location: Some((r"C:\Users\Alice\mistle\src\lib.rs", 12, 5)),
                        backtrace: None,
                    },
                )
                .unwrap();
        });
        record_once(&panicked, || {
            reports
                .panic(
                    now(102),
                    Panic {
                        thread: thread_name(None),
                        payload: &"second panic",
                        location: None,
                        backtrace: None,
                    },
                )
                .unwrap();
        });

        let crashes = reports_directory(&settings);
        let first = fs::read_to_string(crashes.join("mistle-101.txt")).unwrap();
        assert!(first.contains("(1.0.2.0)"));
        assert!(first.contains("OS: Windows 10.0.22631"));
        assert!(first.contains("Thread: render"));
        assert!(first.contains("Panic: first panic"));
        assert!(!crashes.join("mistle-102.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
