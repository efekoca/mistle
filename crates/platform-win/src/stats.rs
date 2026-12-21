//! Counters and CPU times for measuring the Windows agent against its budget.
//!
//! Mirrors `platform_mac::stats`'s public shape so the agent's shared measurement report can read
//! both platforms identically. Pure conversions and selectors live here so they build and run under
//! `cargo test` on every host; Win32 calls stay thin in the `cfg(windows)` submodule.

use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use effects_core::power::PowerState;

/// First Windows 11 release build (`22000`, 21H2).
const WIN11_BUILD: u32 = 22_000;
/// 100-nanosecond Win32 `FILETIME` ticks per second.
const FILETIME_TICKS_PER_SEC: u64 = 10_000_000;

/// Atomic frame, GPU, pause and window-tracking counters mirroring `platform_mac::stats::Counters`.
pub struct Counters {
    /// Frames drawn and presented.
    pub frames: AtomicU64,
    /// Ticks that drew nothing because no swap-chain latency slot was free or rendering failed.
    pub skipped: AtomicU64,
    /// Intervals between commits, and those at least 1.5 frame intervals long.
    pub intervals: AtomicU64,
    pub late: AtomicU64,
    pub gpu_ns: AtomicU64,
    pub gpu_frames: AtomicU64,
    /// Ticks that found their screen paused.
    pub paused_ticks: AtomicU64,
    /// Frames presented after their screen paused. Must stay 0.
    pub paused_frames: AtomicU64,
    /// Full `EnumWindows` passes, and single-window reads (Windows analogue of `number_polls`).
    pub full_polls: AtomicU64,
    pub number_polls: AtomicU64,
}

/// Plain snapshot of [`Counters`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CounterSnapshot {
    pub frames: u64,
    pub skipped: u64,
    pub intervals: u64,
    pub late: u64,
    pub gpu_ns: u64,
    pub gpu_frames: u64,
    pub paused_ticks: u64,
    pub paused_frames: u64,
    pub full_polls: u64,
    pub number_polls: u64,
}

impl Counters {
    pub const fn new() -> Self {
        Self {
            frames: AtomicU64::new(0),
            skipped: AtomicU64::new(0),
            intervals: AtomicU64::new(0),
            late: AtomicU64::new(0),
            gpu_ns: AtomicU64::new(0),
            gpu_frames: AtomicU64::new(0),
            paused_ticks: AtomicU64::new(0),
            paused_frames: AtomicU64::new(0),
            full_polls: AtomicU64::new(0),
            number_polls: AtomicU64::new(0),
        }
    }

    pub fn snapshot(&self) -> CounterSnapshot {
        CounterSnapshot {
            frames: self.frames.load(Relaxed),
            skipped: self.skipped.load(Relaxed),
            intervals: self.intervals.load(Relaxed),
            late: self.late.load(Relaxed),
            gpu_ns: self.gpu_ns.load(Relaxed),
            gpu_frames: self.gpu_frames.load(Relaxed),
            paused_ticks: self.paused_ticks.load(Relaxed),
            paused_frames: self.paused_frames.load(Relaxed),
            full_polls: self.full_polls.load(Relaxed),
            number_polls: self.number_polls.load(Relaxed),
        }
    }

    /// Records a presented frame and its commit interval relative to `last_commit_ns` at `fps`.
    /// Clear `last_commit_ns` to `None` when pausing so resuming is not counted as a late interval.
    pub fn record_commit(&self, last_commit_ns: &mut Option<u64>, now_ns: u64, fps: u32) {
        self.frames.fetch_add(1, Relaxed);
        if let Some(prev) = last_commit_ns.replace(now_ns) {
            self.intervals.fetch_add(1, Relaxed);
            if is_late_interval(now_ns.saturating_sub(prev), fps) {
                self.late.fetch_add(1, Relaxed);
            }
        }
    }

    /// Adds completed GPU frame timings to `gpu_ns` and `gpu_frames`.
    pub fn record_gpu(&self, gpu_ns: u64, gpu_frames: u64) {
        if gpu_frames > 0 {
            self.gpu_ns.fetch_add(gpu_ns, Relaxed);
            self.gpu_frames.fetch_add(gpu_frames, Relaxed);
        }
    }
}

impl Default for Counters {
    fn default() -> Self {
        Self::new()
    }
}

pub static COUNTERS: Counters = Counters::new();

/// The snow preset, then one line per screen: size, scale and refresh rate.
pub static SETUP: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Timestamped events: pauses and resumes, display changes, power changes.
pub static EVENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

static MEASURING: AtomicBool = AtomicBool::new(false);

pub fn start_measurement() {
    MEASURING.store(true, Relaxed);
}

pub fn measuring() -> bool {
    MEASURING.load(Relaxed)
}

pub fn setup(line: String) {
    record_setup(measuring(), &SETUP, line);
}

/// Records an event, and prints it for a run from a terminal.
pub fn event(line: String) {
    let formatted = format_event_line(since_start(), &line);
    eprintln!("{formatted}");
    record_event(measuring(), &EVENTS, formatted);
}

fn record_setup(active: bool, target: &Mutex<Vec<String>>, line: String) {
    if active {
        target.lock().unwrap_or_else(|e| e.into_inner()).push(line);
    }
}

fn format_event_line(secs: f64, line: &str) -> String {
    format!("{secs:8.2} s  {line}")
}

fn record_event(active: bool, target: &Mutex<Vec<String>>, formatted: String) {
    if active {
        target
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(formatted);
    }
}

/// Set to have the render thread copy one swap-chain back buffer before present and run
/// `effects_render::premultiplied_check` without blocking.
pub static CHECK_SURFACE: AtomicBool = AtomicBool::new(false);
/// Translucent pixels and those with colour above alpha, from the last surface check.
pub static SURFACE_CHECK: Mutex<Option<(u64, u64)>> = Mutex::new(None);

/// Mirrors `platform_mac::stats::CoreCounters`; Windows has no per-core-type equivalent, so
/// [`core_counters`] always returns `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CoreCounters {
    pub cpu_ns: u64,
    pub p_cpu_ns: u64,
    pub instructions: u64,
    pub cycles: u64,
    pub p_cycles: u64,
    pub energy_nj: u64,
}

/// Windows has no unprivileged user-mode core-type CPU/energy counter equivalent to Apple Silicon
/// `proc_pid_rusage(RUSAGE_INFO_V6)`, so this always returns `None` and the report prints `n/a`.
pub const fn core_counters() -> Option<CoreCounters> {
    None
}

static START: OnceLock<Instant> = OnceLock::new();

/// Seconds since the agent started; the first call marks the start.
pub fn since_start() -> f64 {
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Whether `elapsed_ns` between two commits at `fps` is at least 1.5 frame intervals (with the
/// same 1 ms vblank tolerance as macOS).
pub const fn is_late_interval(elapsed_ns: u64, fps: u32) -> bool {
    if fps == 0 {
        return false;
    }
    let threshold = (1_500_000_000_u64 / fps as u64).saturating_sub(1_000_000);
    elapsed_ns >= threshold
}

/// Converts a Win32 `FILETIME` duration (100-nanosecond ticks) to `Duration` without overflowing.
pub const fn filetime_to_duration(low: u32, high: u32) -> Duration {
    let ticks = ((high as u64) << 32) | (low as u64);
    let secs = ticks / FILETIME_TICKS_PER_SEC;
    let rem = (ticks % FILETIME_TICKS_PER_SEC) as u32;
    Duration::new(secs, rem * 100)
}

/// Decodes a UTF-16 slice up to its first NUL terminator (or the end of the slice).
pub fn decode_wide_z(units: &[u16]) -> String {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// Maps an empty thread description to `"other"`, leaving named threads (`mistle-render`,
/// `mistle-tracking`, `main`, etc.) intact.
pub fn normalize_thread_name(name: &str) -> String {
    if name.is_empty() {
        "other".to_owned()
    } else {
        name.to_owned()
    }
}

/// Decodes a NUL-terminated UTF-16 thread description and maps empty names to `"other"`.
pub fn thread_name_from_wide(units: &[u16]) -> String {
    normalize_thread_name(&decode_wide_z(units))
}

/// Whether a `PROCESSENTRY32W::szExeFile` buffer names Windows' compositor (`dwm.exe`).
pub fn is_dwm_exe(exe_name: &[u16]) -> bool {
    decode_wide_z(exe_name).eq_ignore_ascii_case("dwm.exe")
}

/// Picks the `dwm.exe` process belonging to `own_session` from `(pid, session_id)` candidates.
///
/// Multi-session systems (RDP, Fast User Switching) run one `dwm.exe` per active desktop session.
/// Only falls back to an untagged candidate when there is a single `dwm.exe` on the machine.
pub fn pick_dwm_pid(candidates: &[(u32, Option<u32>)], own_session: Option<u32>) -> Option<u32> {
    if candidates.is_empty() {
        return None;
    }
    if let Some(session) = own_session {
        if let Some(&(pid, _)) = candidates.iter().find(|&&(_, s)| s == Some(session)) {
            return Some(pid);
        }
        return (candidates.len() == 1 && candidates[0].1.is_none()).then_some(candidates[0].0);
    }
    (candidates.len() == 1).then_some(candidates[0].0)
}

/// Formats `RtlGetVersion`'s `(major, minor, build)` tuple for the report's `machine:` line.
pub fn format_windows_version(major: u32, minor: u32, build: u32) -> String {
    if major == 10 && minor == 0 && build >= WIN11_BUILD {
        format!("Windows 11 (build {build})")
    } else if major == 10 && minor == 0 && build > 0 {
        format!("Windows 10 (build {build})")
    } else if major > 0 && build > 0 {
        format!("Windows {major}.{minor} (build {build})")
    } else {
        "Windows".to_owned()
    }
}

/// Formats `PowerState` for the report's `machine:` line.
pub const fn format_power_status(power: PowerState) -> &'static str {
    match (power.on_battery, power.low_power) {
        (false, false) => "AC",
        (false, true) => "AC (battery saver)",
        (true, false) => "battery",
        (true, true) => "battery (battery saver)",
    }
}

/// Formats the `machine:` payload with the same middle-dot layout as macOS.
pub fn format_machine_summary(cpu: &str, os: &str, build_kind: &str, power: &str) -> String {
    format!("{cpu} · {os} · {build_kind} build · power: {power}")
}

#[cfg(windows)]
mod win {
    use std::time::Duration;

    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_NO_MORE_FILES, ERROR_SUCCESS, FILETIME, HANDLE,
        HLOCAL, LocalFree,
    };
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThread, GetProcessTimes, GetThreadDescription, GetThreadTimes,
        OpenProcess, OpenThread, PROCESS_QUERY_LIMITED_INFORMATION, SetThreadDescription,
        THREAD_QUERY_LIMITED_INFORMATION,
    };
    use windows::core::{PCWSTR, PWSTR, s, w};

    use super::{
        decode_wide_z, filetime_to_duration, format_machine_summary, format_power_status,
        format_windows_version, is_dwm_exe, pick_dwm_pid, thread_name_from_wide,
    };
    use crate::system;

    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` is an owned Win32 kernel handle closed once on drop.
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    struct LocalWide(PWSTR);

    impl Drop for LocalWide {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was allocated by `GetThreadDescription` via `LocalAlloc`.
                unsafe {
                    let _ = LocalFree(Some(HLOCAL(self.0.0.cast())));
                }
            }
        }
    }

    /// User and system (kernel) CPU time of the whole process.
    pub fn process_cpu() -> (Duration, Duration) {
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // SAFETY: `GetCurrentProcess` returns the current process pseudo-handle (not closed).
        let res = unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        };
        if let Err(err) = res {
            eprintln!("GetProcessTimes(current process) failed: {err}");
            return (Duration::ZERO, Duration::ZERO);
        }
        (
            filetime_to_duration(user.dwLowDateTime, user.dwHighDateTime),
            filetime_to_duration(kernel.dwLowDateTime, kernel.dwHighDateTime),
        )
    }

    /// Name (`"other"` if unnamed) and total CPU time (user + kernel) of every thread of this
    /// process via a Toolhelp snapshot, `GetThreadTimes` and `GetThreadDescription`.
    pub fn thread_cpu() -> Vec<(String, Duration)> {
        let own_pid = std::process::id();
        // SAFETY: `TH32CS_SNAPTHREAD` snapshots system threads; closed on drop by `OwnedHandle`.
        let snapshot = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) } {
            Ok(h) => OwnedHandle(h),
            Err(err) => {
                eprintln!("CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD) failed: {err}");
                return Vec::new();
            }
        };

        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        // SAFETY: `snapshot.0` is a valid Toolhelp snapshot and `entry.dwSize` is initialized.
        if let Err(err) = unsafe { Thread32First(snapshot.0, &mut entry) } {
            if err.code() != ERROR_NO_MORE_FILES.to_hresult() {
                eprintln!("Thread32First failed: {err}");
            }
            return Vec::new();
        }

        let mut times = Vec::new();
        loop {
            if entry.dwSize as usize >= size_of::<u32>() * 4
                && entry.th32OwnerProcessID == own_pid
                && let Some(sample) = read_thread_cpu(entry.th32ThreadID)
            {
                times.push(sample);
            }
            entry.dwSize = size_of::<THREADENTRY32>() as u32;
            // SAFETY: `snapshot.0` is a valid Toolhelp snapshot and `entry.dwSize` is reset.
            match unsafe { Thread32Next(snapshot.0, &mut entry) } {
                Ok(()) => {}
                Err(err) if err.code() == ERROR_NO_MORE_FILES.to_hresult() => break,
                Err(err) => {
                    eprintln!("Thread32Next failed: {err}");
                    break;
                }
            }
        }
        times
    }

    fn read_thread_cpu(tid: u32) -> Option<(String, Duration)> {
        // SAFETY: `THREAD_QUERY_LIMITED_INFORMATION` grants read-only access for `GetThreadTimes`
        // and `GetThreadDescription`; short-lived threads exiting before open return `None`.
        let handle =
            OwnedHandle(unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, tid) }.ok()?);
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // SAFETY: `handle.0` is a valid thread handle with `THREAD_QUERY_LIMITED_INFORMATION`.
        unsafe { GetThreadTimes(handle.0, &mut creation, &mut exit, &mut kernel, &mut user) }
            .ok()?;
        let total = filetime_to_duration(user.dwLowDateTime, user.dwHighDateTime)
            + filetime_to_duration(kernel.dwLowDateTime, kernel.dwHighDateTime);
        Some((read_thread_name(handle.0), total))
    }

    fn read_thread_name(handle: HANDLE) -> String {
        // SAFETY: `handle` has `THREAD_QUERY_LIMITED_INFORMATION`; the returned buffer is freed by
        // `LocalWide` via `LocalFree`.
        let Ok(raw) = (unsafe { GetThreadDescription(handle) }) else {
            return "other".to_owned();
        };
        let _free = LocalWide(raw);
        if raw.is_null() {
            return "other".to_owned();
        }
        // SAFETY: `GetThreadDescription` returns a NUL-terminated UTF-16 string valid until drop.
        thread_name_from_wide(unsafe { raw.as_wide() })
    }

    /// Cumulative user + kernel CPU time of this session's `dwm.exe` compositor, or `None` when
    /// `dwm.exe` is absent or access is denied (expected for standard unelevated users).
    pub fn dwm_cpu() -> Option<Duration> {
        let pid = find_dwm_pid()?;
        // SAFETY: Read-only query handle closed on drop by `OwnedHandle`.
        let handle = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
            Ok(h) => OwnedHandle(h),
            Err(err) if err.code() == ERROR_ACCESS_DENIED.to_hresult() => return None,
            Err(_) => return None,
        };
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // SAFETY: `handle.0` is a valid process handle with `PROCESS_QUERY_LIMITED_INFORMATION`.
        unsafe { GetProcessTimes(handle.0, &mut creation, &mut exit, &mut kernel, &mut user) }
            .ok()?;
        Some(
            filetime_to_duration(user.dwLowDateTime, user.dwHighDateTime)
                + filetime_to_duration(kernel.dwLowDateTime, kernel.dwHighDateTime),
        )
    }

    fn find_dwm_pid() -> Option<u32> {
        let own_session = process_session_id(std::process::id());
        // SAFETY: `TH32CS_SNAPPROCESS` snapshots running processes; closed on drop.
        let snapshot = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) } {
            Ok(h) => OwnedHandle(h),
            Err(err) => {
                eprintln!("CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS) failed: {err}");
                return None;
            }
        };

        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        // SAFETY: `snapshot.0` is a valid Toolhelp snapshot and `entry.dwSize` is initialized.
        if let Err(err) = unsafe { Process32FirstW(snapshot.0, &mut entry) } {
            if err.code() != ERROR_NO_MORE_FILES.to_hresult() {
                eprintln!("Process32FirstW failed: {err}");
            }
            return None;
        }

        let mut candidates = Vec::new();
        loop {
            if is_dwm_exe(&entry.szExeFile) {
                let pid = entry.th32ProcessID;
                candidates.push((pid, process_session_id(pid)));
            }
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            // SAFETY: `snapshot.0` is a valid Toolhelp snapshot and `entry.dwSize` is reset.
            match unsafe { Process32NextW(snapshot.0, &mut entry) } {
                Ok(()) => {}
                Err(err) if err.code() == ERROR_NO_MORE_FILES.to_hresult() => break,
                Err(err) => {
                    eprintln!("Process32NextW failed: {err}");
                    break;
                }
            }
        }
        pick_dwm_pid(&candidates, own_session)
    }

    fn process_session_id(pid: u32) -> Option<u32> {
        let mut session = 0u32;
        // SAFETY: `session` is a valid writable `u32` local.
        unsafe { ProcessIdToSessionId(pid, &mut session) }
            .ok()
            .map(|()| session)
    }

    /// Sets the OS description of the calling thread (`SetThreadDescription`).
    pub fn name_thread(name: &str) {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `GetCurrentThread` returns a pseudo-handle; `wide` is NUL-terminated UTF-16.
        if let Err(err) = unsafe { SetThreadDescription(GetCurrentThread(), PCWSTR(wide.as_ptr())) }
        {
            eprintln!("SetThreadDescription({name:?}) failed: {err}");
        }
    }

    /// Machine description payload for the measurement report's `machine:` line.
    pub fn machine_summary(build_kind: &str) -> String {
        let cpu = cpu_brand();
        let (major, minor, build) = windows_version().unwrap_or((0, 0, 0));
        let os = format_windows_version(major, minor, build);
        let power = format_power_status(system::read_current_state().power);
        format_machine_summary(&cpu, &os, build_kind, power)
    }

    fn cpu_brand() -> String {
        let mut buf = [0u16; 256];
        let mut bytes = size_of_val(&buf) as u32;
        // SAFETY: `buf` is writable for `bytes` bytes; `RRF_RT_REG_SZ` guarantees NUL termination.
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0"),
                w!("ProcessorNameString"),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        if status != ERROR_SUCCESS {
            return "unknown CPU".to_owned();
        }
        let units = ((bytes as usize) / size_of::<u16>()).min(buf.len());
        let decoded = decode_wide_z(&buf[..units]);
        let trimmed = decoded.trim();
        if trimmed.is_empty() {
            "unknown CPU".to_owned()
        } else {
            trimmed.to_owned()
        }
    }

    fn windows_version() -> Option<(u32, u32, u32)> {
        type RtlGetVersionFn = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;

        // SAFETY: `ntdll.dll` is always mapped; `GetModuleHandleW` does not increment refcount.
        let ntdll = unsafe { GetModuleHandleW(w!("ntdll.dll")) }.ok()?;
        // SAFETY: Static ASCII symbol name in `ntdll.dll`.
        let proc = unsafe { GetProcAddress(ntdll, s!("RtlGetVersion")) }?;
        // SAFETY: `RtlGetVersion` has the Win32 `extern "system"` signature taking
        // `*mut OSVERSIONINFOW`.
        let rtl_get_version: RtlGetVersionFn = unsafe { std::mem::transmute(proc) };

        let mut info = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        // SAFETY: `info.dwOSVersionInfoSize` matches `size_of::<OSVERSIONINFOW>()`.
        let status = unsafe { rtl_get_version(&mut info) };
        (status == 0).then_some((info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber))
    }

    #[cfg(test)]
    mod tests {
        use std::sync::mpsc;
        use std::time::Instant;

        use super::*;

        #[test]
        fn windows_process_and_named_thread_cpu_are_reported() {
            let (before_user, before_sys) = process_cpu();
            let spin = Instant::now();
            let mut acc = 0u64;
            while spin.elapsed() < Duration::from_millis(50) {
                acc = acc.wrapping_add(1);
            }
            std::hint::black_box(acc);
            let (after_user, after_sys) = process_cpu();
            assert!(after_user + after_sys >= before_user + before_sys);

            let (ready_tx, ready_rx) = mpsc::channel();
            let (done_tx, done_rx) = mpsc::channel();
            let worker = std::thread::Builder::new()
                .name("mistle-stats-probe".to_owned())
                .spawn(move || {
                    let _ = ready_tx.send(());
                    let _ = done_rx.recv();
                })
                .expect("spawn probe thread");
            ready_rx.recv().unwrap();

            let threads = thread_cpu();
            let _ = done_tx.send(());
            worker.join().unwrap();

            assert!(
                threads.iter().any(|(name, _)| name == "mistle-stats-probe"),
                "expected mistle-stats-probe in {threads:?}"
            );
            // `dwm_cpu()` may be `None` when unelevated or headless, and must never error.
            let _ = dwm_cpu();
            assert!(!machine_summary("debug").is_empty());
        }
    }
}

#[cfg(windows)]
pub use win::{dwm_cpu, machine_summary, name_thread, process_cpu, thread_cpu};

#[cfg(test)]
mod tests {
    use effects_core::power::Thermal;

    use super::*;

    #[test]
    fn regular_sessions_do_not_accumulate_measurement_history() {
        assert!(!measuring());
        setup("screen changed".to_owned());
        event("paused".to_owned());
        assert!(SETUP.lock().unwrap().is_empty());
        assert!(EVENTS.lock().unwrap().is_empty());
    }

    #[test]
    fn measurement_recorders_store_lines_only_while_active() {
        let setup_log = Mutex::new(Vec::new());
        let events_log = Mutex::new(Vec::new());

        record_setup(false, &setup_log, "ignored".to_owned());
        record_event(false, &events_log, format_event_line(1.25, "ignored"));
        assert!(setup_log.lock().unwrap().is_empty());
        assert!(events_log.lock().unwrap().is_empty());

        record_setup(true, &setup_log, "snow: medium".to_owned());
        record_event(true, &events_log, format_event_line(1.25, "paused"));
        assert_eq!(*setup_log.lock().unwrap(), vec!["snow: medium"]);
        assert_eq!(*events_log.lock().unwrap(), vec!["    1.25 s  paused"]);
    }

    #[test]
    fn filetime_conversion_handles_zero_fractional_large_and_max_values() {
        assert_eq!(filetime_to_duration(0, 0), Duration::ZERO);
        assert_eq!(filetime_to_duration(1, 0), Duration::from_nanos(100));
        assert_eq!(filetime_to_duration(10_000_000, 0), Duration::from_secs(1));
        assert_eq!(
            filetime_to_duration(12_345_678, 0),
            Duration::new(1, 234_567_800)
        );
        // Crosses the 32-bit boundary: 1 << 32 ticks = 429.4967296 seconds.
        assert_eq!(filetime_to_duration(0, 1), Duration::new(429, 496_729_600));
        // Must never overflow even at u64::MAX ticks.
        let max = filetime_to_duration(u32::MAX, u32::MAX);
        assert_eq!(
            max,
            Duration::new(u64::MAX / 10_000_000, (u64::MAX % 10_000_000) as u32 * 100)
        );
    }

    #[test]
    fn thread_name_decoding_maps_empty_to_other_and_preserves_named_threads() {
        assert_eq!(normalize_thread_name(""), "other");
        assert_eq!(normalize_thread_name("mistle-render"), "mistle-render");
        assert_eq!(normalize_thread_name("mistle-tracking"), "mistle-tracking");

        assert_eq!(thread_name_from_wide(&[]), "other");
        assert_eq!(thread_name_from_wide(&[0, b'x' as u16]), "other");
        let render: Vec<u16> = "mistle-render\0trailing".encode_utf16().collect();
        assert_eq!(thread_name_from_wide(&render), "mistle-render");
        let tracking: Vec<u16> = "mistle-tracking".encode_utf16().collect();
        assert_eq!(thread_name_from_wide(&tracking), "mistle-tracking");
    }

    #[test]
    fn dwm_matching_and_session_selection_handle_case_and_multi_session() {
        let lower: Vec<u16> = "dwm.exe\0garbage".encode_utf16().collect();
        let upper: Vec<u16> = "DWM.EXE\0".encode_utf16().collect();
        let other: Vec<u16> = "explorer.exe\0".encode_utf16().collect();
        assert!(is_dwm_exe(&lower));
        assert!(is_dwm_exe(&upper));
        assert!(!is_dwm_exe(&other));
        assert!(!is_dwm_exe(&[]));

        assert_eq!(pick_dwm_pid(&[], Some(1)), None);
        assert_eq!(
            pick_dwm_pid(&[(400, Some(1)), (800, Some(2))], Some(2)),
            Some(800)
        );
        assert_eq!(
            pick_dwm_pid(&[(400, Some(1)), (800, Some(2))], Some(3)),
            None
        );
        // Single candidate with unreadable session ID still works.
        assert_eq!(pick_dwm_pid(&[(400, None)], Some(1)), Some(400));
        // Multiple candidates with unknown own session stay ambiguous -> None.
        assert_eq!(pick_dwm_pid(&[(400, Some(1)), (800, Some(2))], None), None);
        assert_eq!(pick_dwm_pid(&[(400, Some(1))], None), Some(400));
    }

    #[test]
    fn counters_commit_intervals_and_core_counters_behave_as_specified() {
        assert_eq!(core_counters(), None);

        // At 30 fps, 1.5 frames - 1 ms = 49 ms.
        assert!(!is_late_interval(48_999_999, 30));
        assert!(is_late_interval(49_000_000, 30));
        // At 60 fps, 1.5 frames - 1 ms = 24 ms.
        assert!(!is_late_interval(23_999_999, 60));
        assert!(is_late_interval(24_000_000, 60));
        assert!(!is_late_interval(100_000_000, 0));

        let c = Counters::new();
        let mut last = None;
        c.record_commit(&mut last, 1_000_000_000, 30);
        c.record_commit(&mut last, 1_033_333_333, 30); // on time
        c.record_commit(&mut last, 1_083_333_333, 30); // 50 ms -> late
        // Pause resets `last`, so the first frame after resume does not add a late interval.
        last = None;
        c.record_commit(&mut last, 5_000_000_000, 30);

        c.skipped.fetch_add(2, Relaxed);
        c.paused_ticks.fetch_add(7, Relaxed);
        c.paused_frames.fetch_add(0, Relaxed);
        c.full_polls.fetch_add(3, Relaxed);
        c.number_polls.fetch_add(15, Relaxed);
        c.record_gpu(0, 0);
        c.record_gpu(1_500_000, 3);

        assert_eq!(
            c.snapshot(),
            CounterSnapshot {
                frames: 4,
                skipped: 2,
                intervals: 2,
                late: 1,
                gpu_ns: 1_500_000,
                gpu_frames: 3,
                paused_ticks: 7,
                paused_frames: 0,
                full_polls: 3,
                number_polls: 15,
            }
        );
    }

    #[test]
    fn windows_machine_summary_formats_versions_and_power() {
        assert_eq!(
            format_windows_version(10, 0, 26_100),
            "Windows 11 (build 26100)"
        );
        assert_eq!(
            format_windows_version(10, 0, 22_000),
            "Windows 11 (build 22000)"
        );
        assert_eq!(
            format_windows_version(10, 0, 19_045),
            "Windows 10 (build 19045)"
        );
        assert_eq!(format_windows_version(0, 0, 0), "Windows");

        let ps = |on_battery, low_power| PowerState {
            on_battery,
            low_power,
            thermal: Thermal::Nominal,
        };
        assert_eq!(format_power_status(ps(false, false)), "AC");
        assert_eq!(format_power_status(ps(false, true)), "AC (battery saver)");
        assert_eq!(format_power_status(ps(true, false)), "battery");
        assert_eq!(
            format_power_status(ps(true, true)),
            "battery (battery saver)"
        );

        assert_eq!(
            format_machine_summary("AMD Ryzen 7", "Windows 11 (build 26100)", "release", "AC"),
            "AMD Ryzen 7 · Windows 11 (build 26100) · release build · power: AC"
        );
    }
}
