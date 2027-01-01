//! The Direct3D 11 device and context shared by every screen.
//!
//! The UI thread creates a fresh `Gpu` at startup or after teardown and transfers it by value.
//! Only the render thread uses the immediate context or makes DXGI calls after handoff.

use std::borrow::Cow;
use std::fmt;
use std::time::{Duration, Instant};

/// Raw Win32/DXGI HRESULTs used by the host-testable classification helpers.
pub const HRESULT_INVALID_CALL: i32 = 0x887A_0001_u32 as i32;
pub const HRESULT_DEVICE_REMOVED: i32 = 0x887A_0005_u32 as i32;
pub const HRESULT_DEVICE_HUNG: i32 = 0x887A_0006_u32 as i32;
pub const HRESULT_DEVICE_RESET: i32 = 0x887A_0007_u32 as i32;
pub const HRESULT_DRIVER_INTERNAL_ERROR: i32 = 0x887A_0020_u32 as i32;
pub const HRESULT_SDK_COMPONENT_MISSING: i32 = 0x887A_002D_u32 as i32;

/// Minimum interval between automatic Direct3D 11 debug-queue drains on the render thread.
pub const DEBUG_DRAIN_INTERVAL: Duration = Duration::from_secs(1);

/// Maximum number of stored Direct3D 11 debug messages read and logged per drain so a message
/// flood cannot stall a frame.
pub const MAX_DEBUG_MESSAGES_PER_DRAIN: usize = 32;

const FEATURE_LEVEL_11_1_RAW: i32 = 0xB100;
const FEATURE_LEVEL_11_0_RAW: i32 = 0xB000;

const SEVERITY_CORRUPTION_RAW: i32 = 0;
const SEVERITY_ERROR_RAW: i32 = 1;
const SEVERITY_WARNING_RAW: i32 = 2;
const SEVERITY_INFO_RAW: i32 = 3;
const SEVERITY_MESSAGE_RAW: i32 = 4;

/// Which Direct3D 11 driver backed the created device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Driver {
    Hardware,
    Warp,
}

impl fmt::Display for Driver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hardware => f.write_str("hardware"),
            Self::Warp => f.write_str("WARP"),
        }
    }
}

/// Which drivers `Gpu` creation is allowed to try.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriverPreference {
    HardwareOnly,
    HardwareThenWarp,
    WarpOnly,
}

/// Number of hardware-only recovery attempts before allowing WARP fallback (~13.5 s with the
/// overlay back-off, ~15 s with the wallpaper-motion back-off).
pub const HARDWARE_RECOVERY_ATTEMPTS: u32 = 4;

/// Chooses which drivers device-loss recovery may try on 0-indexed `attempt`.
///
/// When hardware was in use before the loss, retry hardware alone while the driver finishes
/// restarting so a transient TDR or update does not strand Mistle on WARP. Machines already
/// running on WARP may fall back to WARP immediately.
pub const fn recovery_driver_preference(attempt: u32, was_hardware: bool) -> DriverPreference {
    if was_hardware && attempt < HARDWARE_RECOVERY_ATTEMPTS {
        DriverPreference::HardwareOnly
    } else {
        DriverPreference::HardwareThenWarp
    }
}

/// Feature levels Mistle accepts, in preference order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeatureLevel {
    D3d11_1,
    D3d11_0,
}

impl FeatureLevel {
    /// Converts a raw `D3D_FEATURE_LEVEL` value into a supported [`FeatureLevel`].
    pub const fn from_raw(raw: i32) -> Option<Self> {
        match raw {
            FEATURE_LEVEL_11_1_RAW => Some(Self::D3d11_1),
            FEATURE_LEVEL_11_0_RAW => Some(Self::D3d11_0),
            _ => None,
        }
    }
}

impl fmt::Display for FeatureLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::D3d11_1 => f.write_str("11.1"),
            Self::D3d11_0 => f.write_str("11.0"),
        }
    }
}

/// Summary of the Direct3D 11 device obtained at creation time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub driver: Driver,
    pub feature_level: FeatureLevel,
    pub debug_layer: bool,
}

impl fmt::Display for DeviceInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.debug_layer {
            write!(f, "{} D3D {} (debug)", self.driver, self.feature_level)
        } else {
            write!(f, "{} D3D {}", self.driver, self.feature_level)
        }
    }
}

/// Why a previously created Direct3D 11 device can no longer be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceLoss {
    Removed,
    Reset,
    Hung,
    DriverInternalError,
    Other(i32),
}

impl fmt::Display for DeviceLoss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Removed => f.write_str("device removed (DXGI_ERROR_DEVICE_REMOVED)"),
            Self::Reset => f.write_str("device reset (DXGI_ERROR_DEVICE_RESET)"),
            Self::Hung => f.write_str("device hung (DXGI_ERROR_DEVICE_HUNG)"),
            Self::DriverInternalError => {
                f.write_str("driver internal error (DXGI_ERROR_DRIVER_INTERNAL_ERROR)")
            }
            Self::Other(hr) => write!(f, "device removed (0x{:08X})", *hr as u32),
        }
    }
}

/// Whether `hr` indicates that the Direct3D debug SDK layer is not installed.
pub const fn is_debug_layer_missing(hr: i32) -> bool {
    hr == HRESULT_SDK_COMPONENT_MISSING
}

/// Whether `hr` from `CreateDXGIFactory2(DXGI_CREATE_FACTORY_DEBUG)` indicates that the DXGI
/// debug layer is unavailable.
///
/// Windows reports `DXGI_ERROR_SDK_COMPONENT_MISSING` on some builds and `DXGI_ERROR_INVALID_CALL`
/// on Windows 10/11 when the optional DirectX Graphics Tools feature is not installed.
pub const fn is_dxgi_debug_unavailable(hr: i32) -> bool {
    hr == HRESULT_SDK_COMPONENT_MISSING || hr == HRESULT_INVALID_CALL
}

/// Classifies an HRESULT returned by a DXGI/D3D11 call (such as `Present` or `ResizeBuffers`)
/// into a [`DeviceLoss`] when it indicates that the device must be rebuilt.
pub const fn classify_device_loss(hr: i32) -> Option<DeviceLoss> {
    match hr {
        HRESULT_DEVICE_REMOVED => Some(DeviceLoss::Removed),
        HRESULT_DEVICE_RESET => Some(DeviceLoss::Reset),
        HRESULT_DEVICE_HUNG => Some(DeviceLoss::Hung),
        HRESULT_DRIVER_INTERNAL_ERROR => Some(DeviceLoss::DriverInternalError),
        _ => None,
    }
}

/// Interprets the HRESULT returned by `ID3D11Device::GetDeviceRemovedReason`.
///
/// `S_OK` (and any non-negative status) means the device is still healthy (`None`).
pub const fn device_loss_from_reason(hr: i32) -> Option<DeviceLoss> {
    if hr >= 0 {
        return None;
    }
    match classify_device_loss(hr) {
        Some(known) => Some(known),
        None => Some(DeviceLoss::Other(hr)),
    }
}

/// Combines a failing call's HRESULT with the device's `GetDeviceRemovedReason` result.
///
/// When `Present` returns `DXGI_ERROR_DEVICE_REMOVED`, `GetDeviceRemovedReason` often reports the
/// more specific cause (such as `DXGI_ERROR_DEVICE_HUNG` or `DXGI_ERROR_DEVICE_RESET`).
pub const fn resolve_device_loss(
    call_hr: i32,
    removed_reason_hr: Option<i32>,
) -> Option<DeviceLoss> {
    let Some(call_loss) = classify_device_loss(call_hr) else {
        return None;
    };
    if let Some(reason_hr) = removed_reason_hr
        && let Some(reason) = device_loss_from_reason(reason_hr)
    {
        return Some(reason);
    }
    Some(call_loss)
}

/// Outcome of a successful [`create_with`] call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Created<T> {
    pub value: T,
    pub driver: Driver,
    pub debug_layer: bool,
}

/// One failed driver/debug-layer attempt recorded by [`create_with`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FailedAttempt<E> {
    pub driver: Driver,
    pub debug_layer: bool,
    pub error: E,
}

/// Runs the driver and debug-layer fallback sequence without touching Win32.
///
/// For each candidate driver in `preference` order: if `try_debug` is enabled, try with the debug
/// layer first; if that fails, retry the same driver without the debug layer so missing SDK layers
/// never force a fallback from hardware to WARP. When `is_debug_missing` reports missing SDK
/// layers, skip the debug layer on any later fallback driver as well.
pub fn create_with<T, E>(
    preference: DriverPreference,
    mut try_debug: bool,
    mut attempt: impl FnMut(Driver, bool) -> Result<T, E>,
    mut is_debug_missing: impl FnMut(&E) -> bool,
) -> Result<Created<T>, Vec<FailedAttempt<E>>> {
    let drivers: &[Driver] = match preference {
        DriverPreference::HardwareOnly => &[Driver::Hardware],
        DriverPreference::HardwareThenWarp => &[Driver::Hardware, Driver::Warp],
        DriverPreference::WarpOnly => &[Driver::Warp],
    };
    let mut errors = Vec::new();
    for &driver in drivers {
        if try_debug {
            match attempt(driver, true) {
                Ok(value) => {
                    return Ok(Created {
                        value,
                        driver,
                        debug_layer: true,
                    });
                }
                Err(error) => {
                    if is_debug_missing(&error) {
                        try_debug = false;
                    }
                    errors.push(FailedAttempt {
                        driver,
                        debug_layer: true,
                        error,
                    });
                }
            }
        }
        match attempt(driver, false) {
            Ok(value) => {
                return Ok(Created {
                    value,
                    driver,
                    debug_layer: false,
                });
            }
            Err(error) => errors.push(FailedAttempt {
                driver,
                debug_layer: false,
                error,
            }),
        }
    }
    Err(errors)
}

/// Runs the debug-flag fallback sequence for DXGI factory creation without touching Win32.
///
/// When `try_debug` is true, tries with `DXGI_CREATE_FACTORY_DEBUG` first; if that fails because
/// the SDK debug layers are missing, retries once without the debug flag. Other errors propagate.
pub fn create_factory_with<T, E>(
    try_debug: bool,
    mut attempt: impl FnMut(bool) -> Result<T, E>,
    mut is_debug_missing: impl FnMut(&E) -> bool,
) -> Result<(T, bool), E> {
    if try_debug {
        match attempt(true) {
            Ok(factory) => return Ok((factory, true)),
            Err(err) if is_debug_missing(&err) => {}
            Err(err) => return Err(err),
        }
    }
    attempt(false).map(|factory| (factory, false))
}

/// Severity of a Direct3D 11 `ID3D11InfoQueue` message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugSeverity {
    Corruption,
    Error,
    Warning,
    Info,
    Message,
}

impl DebugSeverity {
    /// Converts a raw `D3D11_MESSAGE_SEVERITY` value into a [`DebugSeverity`].
    pub const fn from_raw(raw: i32) -> Option<Self> {
        match raw {
            SEVERITY_CORRUPTION_RAW => Some(Self::Corruption),
            SEVERITY_ERROR_RAW => Some(Self::Error),
            SEVERITY_WARNING_RAW => Some(Self::Warning),
            SEVERITY_INFO_RAW => Some(Self::Info),
            SEVERITY_MESSAGE_RAW => Some(Self::Message),
            _ => None,
        }
    }

    const fn is_error(self) -> bool {
        matches!(self, Self::Corruption | Self::Error)
    }

    /// Whether messages of this severity should be logged (`Corruption`, `Error`, `Warning`; not
    /// `Info` or `Message`).
    pub const fn should_log(self) -> bool {
        self.is_error() || matches!(self, Self::Warning)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Corruption => "CORRUPTION",
            Self::Error => "ERROR",
            Self::Warning => "WARNING",
            Self::Info => "INFO",
            Self::Message => "MESSAGE",
        }
    }
}

/// Bounded message-count plan for one `ID3D11InfoQueue` drain pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DebugDrainPlan {
    /// Number of stored messages to read (`<= cap`).
    pub read_count: usize,
    /// Number of stored messages beyond `cap` that will be dropped when the queue is cleared.
    pub suppressed: u64,
}

/// Bounds a single debug-queue drain to at most `cap` messages.
pub const fn plan_debug_drain(stored: u64, cap: usize) -> DebugDrainPlan {
    let cap_u64 = cap as u64;
    if stored <= cap_u64 {
        DebugDrainPlan {
            read_count: stored as usize,
            suppressed: 0,
        }
    } else {
        DebugDrainPlan {
            read_count: cap,
            suppressed: stored - cap_u64,
        }
    }
}

/// Computes newly discarded messages from consecutive `GetNumMessagesDiscardedByMessageCountLimit`
/// snapshots, tolerating a counter reset across drains.
pub const fn discarded_delta(previous: u64, current: u64) -> u64 {
    if current >= previous {
        current - previous
    } else {
        current
    }
}

/// Monotonic rate limiter ensuring automatic debug-queue drains run at most once per `interval`.
#[derive(Clone, Copy, Debug)]
pub struct DebugDrainLimiter {
    interval: Duration,
    last_drain: Option<Instant>,
}

impl DebugDrainLimiter {
    pub const fn new(interval: Duration) -> Self {
        Self {
            interval,
            last_drain: None,
        }
    }

    /// Returns `true` and advances the schedule when no drain has run yet or at least `interval`
    /// has elapsed since the previous drain.
    pub fn due(&mut self, now: Instant) -> bool {
        if let Some(last) = self.last_drain
            && now.saturating_duration_since(last) < self.interval
        {
            return false;
        }
        self.last_drain = Some(now);
        true
    }

    /// Records that an explicit drain ran at `now`.
    pub fn mark_drained(&mut self, now: Instant) {
        self.last_drain = Some(now);
    }
}

/// Decodes a NUL-terminated `D3D11_MESSAGE` description slice and strips trailing ASCII whitespace
/// without allocating for valid UTF-8.
pub fn decode_debug_description(raw: &[u8]) -> Cow<'_, str> {
    let mut bytes = raw.split(|&b| b == 0).next().unwrap_or(&[]);
    while let Some((&last, rest)) = bytes.split_last() {
        if last.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    if bytes.is_empty() {
        return Cow::Borrowed("<empty>");
    }
    String::from_utf8_lossy(bytes)
}

/// Formats one Direct3D 11 debug message line for `eprintln!`.
pub fn format_debug_message(severity: DebugSeverity, id: i32, description: &str) -> String {
    format!("d3d11 [{}] (#{id}): {description}", severity.label())
}

/// Formats a one-line overflow summary when messages were capped or discarded by queue limits.
pub fn format_debug_overflow(suppressed: u64, discarded: u64, cap: usize) -> Option<String> {
    match (suppressed, discarded) {
        (0, 0) => None,
        (s, 0) => Some(format!(
            "d3d11: suppressed {s} additional debug message(s) (cap {cap} per drain)"
        )),
        (0, d) => Some(format!(
            "d3d11: {d} debug message(s) discarded by info-queue limit"
        )),
        (s, d) => Some(format!(
            "d3d11: suppressed {s} additional debug message(s) (cap {cap} per drain); {d} discarded by info-queue limit"
        )),
    }
}

/// Validated byte width of one tightly packed BGRA row inside a mapped staging buffer.
pub fn row_bytes(width: u32, height: u32, row_pitch: u32) -> Option<usize> {
    if width == 0 || height == 0 {
        return None;
    }
    let bytes = usize::try_from(width).ok()?.checked_mul(4)?;
    let pitch = usize::try_from(row_pitch).ok()?;
    let rows = usize::try_from(height).ok()?;
    let end = rows
        .checked_sub(1)?
        .checked_mul(pitch)?
        .checked_add(bytes)?;
    (bytes <= pitch && end <= isize::MAX as usize).then_some(bytes)
}

/// Copies a `width` × `height` `B8G8R8A8_UNORM` image out of a row-padded mapped staging buffer.
pub fn unpack_bgra_rows(mapped: &[u8], width: u32, height: u32, row_pitch: u32) -> Option<Vec<u8>> {
    let bytes = row_bytes(width, height, row_pitch)?;
    let pitch = row_pitch as usize;
    let rows = height as usize;
    let needed = (rows - 1).checked_mul(pitch)?.checked_add(bytes)?;
    if mapped.len() < needed {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.checked_mul(rows)?);
    for y in 0..rows {
        let start = y * pitch;
        out.extend_from_slice(&mapped[start..start + bytes]);
    }
    Some(out)
}

/// Converts a premultiplied `[r, g, b, a]` float colour into `B8G8R8A8_UNORM` bytes `[b, g, r, a]`.
pub fn premultiplied_bgra_bytes([r, g, b, a]: [f32; 4]) -> [u8; 4] {
    let to_u8 = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    [to_u8(b), to_u8(g), to_u8(r), to_u8(a)]
}

#[cfg(windows)]
mod sys {
    use std::cell::Cell;
    use std::fmt;
    use std::marker::PhantomData;
    #[cfg(any(debug_assertions, test))]
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::sync::{Arc, Mutex};
    #[cfg(any(debug_assertions, test))]
    use std::time::Instant;

    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::{
        D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP,
        D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
    };
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_DEBUG,
        D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION,
        D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device,
        ID3D11DeviceContext, ID3D11Resource, ID3D11Texture2D,
    };
    #[cfg(any(debug_assertions, test))]
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_INFO_QUEUE_FILTER, D3D11_INFO_QUEUE_FILTER_DESC, D3D11_MESSAGE,
        D3D11_MESSAGE_SEVERITY_CORRUPTION, D3D11_MESSAGE_SEVERITY_ERROR,
        D3D11_MESSAGE_SEVERITY_INFO, D3D11_MESSAGE_SEVERITY_MESSAGE,
        D3D11_MESSAGE_SEVERITY_WARNING, ID3D11InfoQueue,
    };
    use windows::Win32::Graphics::DirectComposition::{
        DCompositionCreateDevice, IDCompositionDevice,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
    #[cfg(any(debug_assertions, test))]
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory2, DXGI_CREATE_FACTORY_DEBUG, DXGI_CREATE_FACTORY_FLAGS,
        DXGI_ERROR_INVALID_CALL, DXGI_ERROR_NOT_FOUND, IDXGIFactory4,
    };
    use windows::Win32::Graphics::Dxgi::{
        DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED,
        DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_DRIVER_INTERNAL_ERROR,
        DXGI_ERROR_SDK_COMPONENT_MISSING, IDXGIAdapter, IDXGIAdapter1, IDXGIDevice, IDXGIFactory2,
    };
    use windows::core::{HRESULT, Interface};

    #[cfg(any(debug_assertions, test))]
    use super::{
        DEBUG_DRAIN_INTERVAL, DebugDrainLimiter, DebugSeverity, HRESULT_INVALID_CALL,
        MAX_DEBUG_MESSAGES_PER_DRAIN, SEVERITY_CORRUPTION_RAW, SEVERITY_ERROR_RAW,
        SEVERITY_INFO_RAW, SEVERITY_MESSAGE_RAW, SEVERITY_WARNING_RAW, create_factory_with,
        decode_debug_description, discarded_delta, format_debug_message, format_debug_overflow,
        is_dxgi_debug_unavailable, plan_debug_drain,
    };
    use super::{
        DeviceInfo, DeviceLoss, Driver, DriverPreference, FEATURE_LEVEL_11_0_RAW,
        FEATURE_LEVEL_11_1_RAW, FeatureLevel, HRESULT_DEVICE_HUNG, HRESULT_DEVICE_REMOVED,
        HRESULT_DEVICE_RESET, HRESULT_DRIVER_INTERNAL_ERROR, HRESULT_SDK_COMPONENT_MISSING,
        classify_device_loss, create_with, device_loss_from_reason, is_debug_layer_missing,
        resolve_device_loss, row_bytes, unpack_bgra_rows,
    };

    const _: () = {
        assert!(HRESULT_DEVICE_REMOVED == DXGI_ERROR_DEVICE_REMOVED.0);
        assert!(HRESULT_DEVICE_HUNG == DXGI_ERROR_DEVICE_HUNG.0);
        assert!(HRESULT_DEVICE_RESET == DXGI_ERROR_DEVICE_RESET.0);
        assert!(HRESULT_DRIVER_INTERNAL_ERROR == DXGI_ERROR_DRIVER_INTERNAL_ERROR.0);
        assert!(HRESULT_SDK_COMPONENT_MISSING == DXGI_ERROR_SDK_COMPONENT_MISSING.0);
        assert!(FEATURE_LEVEL_11_1_RAW == D3D_FEATURE_LEVEL_11_1.0);
        assert!(FEATURE_LEVEL_11_0_RAW == D3D_FEATURE_LEVEL_11_0.0);
    };

    #[cfg(any(debug_assertions, test))]
    const _: () = {
        assert!(HRESULT_INVALID_CALL == DXGI_ERROR_INVALID_CALL.0);
        assert!(SEVERITY_CORRUPTION_RAW == D3D11_MESSAGE_SEVERITY_CORRUPTION.0);
        assert!(SEVERITY_ERROR_RAW == D3D11_MESSAGE_SEVERITY_ERROR.0);
        assert!(SEVERITY_WARNING_RAW == D3D11_MESSAGE_SEVERITY_WARNING.0);
        assert!(SEVERITY_INFO_RAW == D3D11_MESSAGE_SEVERITY_INFO.0);
        assert!(SEVERITY_MESSAGE_RAW == D3D11_MESSAGE_SEVERITY_MESSAGE.0);
    };

    #[cfg(any(debug_assertions, test))]
    static DEVICE_DEBUG_MISSING_LOGGED: AtomicBool = AtomicBool::new(false);
    #[cfg(any(debug_assertions, test))]
    static FACTORY_DEBUG_MISSING_LOGGED: AtomicBool = AtomicBool::new(false);

    #[cfg(any(debug_assertions, test))]
    struct DebugQueue {
        queue: ID3D11InfoQueue,
        limiter: Cell<DebugDrainLimiter>,
        last_discarded: Cell<u64>,
    }

    #[cfg(any(debug_assertions, test))]
    impl DebugQueue {
        fn attach(device: &ID3D11Device) -> Option<Self> {
            let queue: ID3D11InfoQueue = match device.cast() {
                Ok(queue) => queue,
                Err(err) => {
                    eprintln!("Could not query ID3D11InfoQueue on debug device: {err}");
                    return None;
                }
            };
            // A flood of warnings must not evict an earlier error before the test ends.
            #[cfg(test)]
            unsafe { queue.SetMessageCountLimit(u64::MAX) }.expect("remove test queue limit");
            for severity in [
                D3D11_MESSAGE_SEVERITY_CORRUPTION,
                D3D11_MESSAGE_SEVERITY_ERROR,
                D3D11_MESSAGE_SEVERITY_WARNING,
                D3D11_MESSAGE_SEVERITY_INFO,
                D3D11_MESSAGE_SEVERITY_MESSAGE,
            ] {
                if let Err(err) = unsafe { queue.SetBreakOnSeverity(severity, false) } {
                    eprintln!(
                        "ID3D11InfoQueue::SetBreakOnSeverity({}, false) failed: {err}",
                        severity.0
                    );
                }
            }
            let mut deny = [D3D11_MESSAGE_SEVERITY_INFO, D3D11_MESSAGE_SEVERITY_MESSAGE];
            let filter = D3D11_INFO_QUEUE_FILTER {
                AllowList: D3D11_INFO_QUEUE_FILTER_DESC::default(),
                DenyList: D3D11_INFO_QUEUE_FILTER_DESC {
                    NumCategories: 0,
                    pCategoryList: std::ptr::null_mut(),
                    NumSeverities: deny.len() as u32,
                    pSeverityList: deny.as_mut_ptr(),
                    NumIDs: 0,
                    pIDList: std::ptr::null_mut(),
                },
            };
            // SAFETY: `deny` lives for the duration of `PushStorageFilter`, which copies the list.
            if let Err(err) = unsafe { queue.PushStorageFilter(&filter) } {
                eprintln!("ID3D11InfoQueue::PushStorageFilter failed: {err}");
            }
            Some(Self {
                queue,
                limiter: Cell::new(DebugDrainLimiter::new(DEBUG_DRAIN_INTERVAL)),
                last_discarded: Cell::new(0),
            })
        }

        fn poll(&self) {
            let now = Instant::now();
            let mut limiter = self.limiter.get();
            if !limiter.due(now) {
                return;
            }
            self.limiter.set(limiter);
            self.drain_stored();
        }

        fn drain(&self) {
            let mut limiter = self.limiter.get();
            limiter.mark_drained(Instant::now());
            self.limiter.set(limiter);
            self.drain_stored();
        }

        fn drain_stored(&self) {
            #[cfg(test)]
            if std::thread::panicking() {
                return;
            }
            let stored = unsafe { self.queue.GetNumStoredMessagesAllowedByRetrievalFilter() };
            let discarded_total =
                unsafe { self.queue.GetNumMessagesDiscardedByMessageCountLimit() };
            let newly_discarded = discarded_delta(
                self.last_discarded.replace(discarded_total),
                discarded_total,
            );
            if stored == 0 {
                if let Some(line) =
                    format_debug_overflow(0, newly_discarded, MAX_DEBUG_MESSAGES_PER_DRAIN)
                {
                    eprintln!("{line}");
                }
                return;
            }

            let cap = if cfg!(test) {
                usize::MAX
            } else {
                MAX_DEBUG_MESSAGES_PER_DRAIN
            };
            let plan = plan_debug_drain(stored, cap);
            let mut buf: Vec<D3D11_MESSAGE> = Vec::new();
            for index in 0..plan.read_count as u64 {
                let mut byte_len: usize = 0;
                // SAFETY: Passing `None` queries the required byte size into `byte_len`.
                if unsafe { self.queue.GetMessage(index, None, &mut byte_len) }.is_err()
                    || byte_len < size_of::<D3D11_MESSAGE>()
                {
                    #[cfg(test)]
                    panic!("could not size D3D11 debug message {index}");
                    #[cfg(not(test))]
                    continue;
                }
                let elems = byte_len.div_ceil(size_of::<D3D11_MESSAGE>());
                if buf.len() < elems {
                    buf.resize(elems, D3D11_MESSAGE::default());
                }
                let mut out_len = buf.len() * size_of::<D3D11_MESSAGE>();
                // SAFETY: `buf` is aligned for `D3D11_MESSAGE` and holds at least `byte_len` bytes.
                if unsafe {
                    self.queue
                        .GetMessage(index, Some(buf.as_mut_ptr()), &mut out_len)
                }
                .is_err()
                    || out_len < size_of::<D3D11_MESSAGE>()
                {
                    #[cfg(test)]
                    panic!("could not read D3D11 debug message {index}");
                    #[cfg(not(test))]
                    continue;
                }
                // SAFETY: `GetMessage` initialized the leading `D3D11_MESSAGE` header in `buf`.
                let msg = unsafe { buf.as_ptr().read() };
                let Some(severity) = DebugSeverity::from_raw(msg.Severity.0) else {
                    continue;
                };
                if !severity.should_log() {
                    continue;
                }
                let desc = if !msg.pDescription.is_null()
                    && msg.DescriptionByteLength > 0
                    && msg.DescriptionByteLength <= out_len
                {
                    // SAFETY: `GetMessage` placed `DescriptionByteLength` bytes at `pDescription`
                    // inside `buf`, which stays live and unmutated for the lifetime of `raw`.
                    let raw = unsafe {
                        std::slice::from_raw_parts(msg.pDescription, msg.DescriptionByteLength)
                    };
                    decode_debug_description(raw)
                } else {
                    std::borrow::Cow::Borrowed("<empty>")
                };
                let line = format_debug_message(severity, msg.ID.0, &desc);
                #[cfg(test)]
                assert!(!severity.is_error(), "{line}");
                eprintln!("{line}");
            }
            unsafe { self.queue.ClearStoredMessages() };
            if let Some(line) = format_debug_overflow(plan.suppressed, newly_discarded, cap) {
                eprintln!("{line}");
            }
        }
    }

    /// Errors returned when creating a Direct3D 11 device or reading back a texture.
    #[derive(Debug)]
    pub enum Error {
        DeviceCreation(String),
        Dxgi(windows::core::Error),
        DirectComposition(windows::core::Error),
        Readback(String),
    }

    impl fmt::Display for Error {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Self::DeviceCreation(msg) => write!(f, "Direct3D 11 device creation failed: {msg}"),
                Self::Dxgi(err) => write!(f, "DXGI setup failed: {err}"),
                Self::DirectComposition(err) => write!(f, "DirectComposition setup failed: {err}"),
                Self::Readback(msg) => write!(f, "texture readback failed: {msg}"),
            }
        }
    }

    impl std::error::Error for Error {}

    struct RawDComp(IDCompositionDevice);

    // SAFETY: Microsoft documents `IDCompositionDevice` as thread-safe (methods may be called from
    // any thread). All visual mutations and `Commit` calls on this device are serialized through
    // the enclosing `Mutex`.
    unsafe impl Send for RawDComp {}

    /// Thread-safe handle to the shared `IDCompositionDevice`.
    ///
    /// DirectComposition commits all pending mutations made on a device across every thread, so
    /// visual-tree updates and `Commit` are grouped under one lock to avoid torn commits.
    #[derive(Clone)]
    pub struct DCompDevice(Arc<Mutex<RawDComp>>);

    impl DCompDevice {
        fn new(device: IDCompositionDevice) -> Self {
            Self(Arc::new(Mutex::new(RawDComp(device))))
        }

        /// Runs `f` with serialized access to the underlying `IDCompositionDevice`.
        pub fn with<R>(&self, f: impl FnOnce(&IDCompositionDevice) -> R) -> R {
            let guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
            f(&guard.0)
        }

        /// Commits all pending visual-tree changes on this device.
        pub fn commit(&self) -> windows::core::Result<()> {
            self.with(|dcomp| unsafe { dcomp.Commit() })
        }
    }

    /// Shared Direct3D 11 device, immediate context, DXGI factory and DirectComposition device.
    ///
    /// Holds no global state: dropping `Gpu` and constructing a new one rebuilds everything after
    /// device loss. `Send` so it can be moved to the render thread; `!Sync` because the immediate
    /// `ID3D11DeviceContext` must only be used on one thread at a time.
    pub struct Gpu {
        #[cfg(any(debug_assertions, test))]
        debug_queue: Option<DebugQueue>,
        dcomp: DCompDevice,
        factory: IDXGIFactory2,
        context: ID3D11DeviceContext,
        device: ID3D11Device,
        info: DeviceInfo,
        _not_sync: PhantomData<Cell<()>>,
    }

    // SAFETY: `ID3D11Device`, `ID3D11DeviceContext`, `IDXGIFactory2`, `DCompDevice` and
    // `DebugQueue` (`ID3D11InfoQueue` + render-thread `Cell`s) may be moved to another thread;
    // `Gpu` stays `!Sync` so the immediate context and rate limiter are never shared concurrently.
    unsafe impl Send for Gpu {}

    #[cfg(any(debug_assertions, test))]
    impl Drop for Gpu {
        fn drop(&mut self) {
            self.drain_debug_messages();
        }
    }

    impl Gpu {
        /// Creates a device using hardware first and WARP as fallback.
        ///
        /// In debug builds, requests `DXGI_CREATE_FACTORY_DEBUG` and `D3D11_CREATE_DEVICE_DEBUG`
        /// first and retries without them when the SDK debug layers are not installed.
        pub fn new() -> Result<Self, Error> {
            Self::new_with_preference(DriverPreference::HardwareThenWarp)
        }

        /// Creates a device using the requested driver preference.
        ///
        /// In debug builds, requests `DXGI_CREATE_FACTORY_DEBUG` and `D3D11_CREATE_DEVICE_DEBUG`
        /// first and retries without them when the SDK debug layers are not installed.
        pub fn new_with_preference(preference: DriverPreference) -> Result<Self, Error> {
            Self::create(preference, cfg!(debug_assertions))
        }

        /// Creates a device forced onto the WARP software rasterizer, for tests.
        pub fn new_warp() -> Result<Self, Error> {
            Self::create(
                DriverPreference::WarpOnly,
                cfg!(any(debug_assertions, test)),
            )
        }

        fn create(preference: DriverPreference, try_debug: bool) -> Result<Self, Error> {
            #[cfg(any(debug_assertions, test))]
            let (factory, created) = {
                let (factory, factory_debug) =
                    create_factory_with(try_debug, create_dxgi_factory, |err| {
                        is_dxgi_debug_unavailable(err.code().0)
                    })
                    .map_err(|err| {
                        eprintln!("Could not create IDXGIFactory2: {err}");
                        Error::Dxgi(err)
                    })?;
                if try_debug && !factory_debug && !FACTORY_DEBUG_MISSING_LOGGED.swap(true, Relaxed)
                {
                    eprintln!(
                        "DXGI debug layer unavailable; continuing without DXGI_CREATE_FACTORY_DEBUG."
                    );
                }
                let mut sdk_missing = false;
                let created = create_with(
                    preference,
                    try_debug,
                    |driver, debug| create_d3d11_device_on_factory(&factory, driver, debug),
                    |err| {
                        #[cfg(test)]
                        if preference == DriverPreference::WarpOnly {
                            return test_support::check_debug_fallback(err);
                        }
                        let missing = is_debug_layer_missing(err.code().0);
                        if missing {
                            sdk_missing = true;
                        }
                        missing
                    },
                )
                .map_err(format_creation_error)?;
                if try_debug
                    && !created.debug_layer
                    && !DEVICE_DEBUG_MISSING_LOGGED.swap(true, Relaxed)
                {
                    if sdk_missing {
                        eprintln!(
                            "Direct3D 11 debug layer unavailable (DXGI_ERROR_SDK_COMPONENT_MISSING); continuing without D3D11_CREATE_DEVICE_DEBUG."
                        );
                    } else {
                        eprintln!(
                            "Direct3D 11 debug layer unavailable; continuing without D3D11_CREATE_DEVICE_DEBUG."
                        );
                    }
                }
                (factory, created)
            };

            #[cfg(not(any(debug_assertions, test)))]
            let created = create_with(
                preference,
                try_debug,
                |driver, debug| create_d3d11_device(None, driver, debug),
                |err| is_debug_layer_missing(err.code().0),
            )
            .map_err(format_creation_error)?;

            let (device, context, feature_level) = created.value;
            let (driver, debug_layer) = (created.driver, created.debug_layer);

            if preference == DriverPreference::HardwareThenWarp && driver == Driver::Warp {
                eprintln!("Direct3D 11 hardware adapter unavailable; fell back to WARP.");
            }

            let dxgi_device: IDXGIDevice = device.cast().map_err(|err| {
                eprintln!("Could not query IDXGIDevice: {err}");
                Error::Dxgi(err)
            })?;

            #[cfg(not(any(debug_assertions, test)))]
            let factory: IDXGIFactory2 = {
                let adapter: IDXGIAdapter = unsafe { dxgi_device.GetAdapter() }.map_err(|err| {
                    eprintln!("Could not get DXGI adapter from device: {err}");
                    Error::Dxgi(err)
                })?;
                unsafe { adapter.GetParent() }.map_err(|err| {
                    eprintln!("Could not get IDXGIFactory2 from adapter: {err}");
                    Error::Dxgi(err)
                })?
            };

            let dcomp: IDCompositionDevice = unsafe { DCompositionCreateDevice(&dxgi_device) }
                .map_err(|err| {
                    eprintln!("Could not create IDCompositionDevice: {err}");
                    Error::DirectComposition(err)
                })?;

            #[cfg(any(debug_assertions, test))]
            let debug_queue = if debug_layer {
                DebugQueue::attach(&device)
            } else {
                None
            };

            Ok(Self {
                #[cfg(any(debug_assertions, test))]
                debug_queue,
                dcomp: DCompDevice::new(dcomp),
                factory,
                context,
                device,
                info: DeviceInfo {
                    driver,
                    feature_level,
                    debug_layer,
                },
                _not_sync: PhantomData,
            })
        }

        pub fn device(&self) -> &ID3D11Device {
            &self.device
        }

        /// Render-thread-only immediate context.
        pub fn context(&self) -> &ID3D11DeviceContext {
            &self.context
        }

        pub fn factory(&self) -> &IDXGIFactory2 {
            &self.factory
        }

        pub fn dcomp(&self) -> &DCompDevice {
            &self.dcomp
        }

        pub fn info(&self) -> DeviceInfo {
            self.info
        }

        /// Drains stored Direct3D 11 debug messages if the rate-limit interval has elapsed.
        ///
        /// Intended to run on the render thread at frame boundaries (never per draw call).
        /// A no-op without the debug layer.
        #[inline]
        pub fn poll_debug_messages(&self) {
            #[cfg(any(debug_assertions, test))]
            if let Some(queue) = &self.debug_queue {
                queue.poll();
            }
        }

        /// Drains up to [`MAX_DEBUG_MESSAGES_PER_DRAIN`] messages immediately, or the whole
        /// queue in tests. A no-op without the debug layer.
        #[inline]
        pub fn drain_debug_messages(&self) {
            #[cfg(any(debug_assertions, test))]
            if let Some(queue) = &self.debug_queue {
                queue.drain();
            }
        }

        /// Queries `ID3D11Device::GetDeviceRemovedReason` to report device removal or reset.
        pub fn device_loss(&self) -> Option<DeviceLoss> {
            let reason = match unsafe { self.device.GetDeviceRemovedReason() } {
                Ok(()) => 0,
                Err(err) => err.code().0,
            };
            device_loss_from_reason(reason)
        }

        /// Checks whether `hr` indicates device loss, enriching `DXGI_ERROR_DEVICE_REMOVED` with
        /// `GetDeviceRemovedReason` when available.
        pub fn check_hresult(&self, hr: HRESULT) -> Option<DeviceLoss> {
            classify_device_loss(hr.0)?;
            let reason = match unsafe { self.device.GetDeviceRemovedReason() } {
                Ok(()) => Some(0),
                Err(err) => Some(err.code().0),
            };
            resolve_device_loss(hr.0, reason)
        }
    }

    fn format_creation_error(attempts: Vec<super::FailedAttempt<windows::core::Error>>) -> Error {
        let summary = attempts
            .iter()
            .map(|a| {
                format!(
                    "{}{} => {}",
                    a.driver,
                    if a.debug_layer { " (debug)" } else { "" },
                    a.error
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        eprintln!("Could not create Direct3D 11 device: {summary}");
        Error::DeviceCreation(summary)
    }

    #[cfg(any(debug_assertions, test))]
    fn create_dxgi_factory(debug: bool) -> windows::core::Result<IDXGIFactory2> {
        let flags = if debug {
            DXGI_CREATE_FACTORY_DEBUG
        } else {
            DXGI_CREATE_FACTORY_FLAGS(0)
        };
        unsafe { CreateDXGIFactory2(flags) }
    }

    /// Microsoft's Basic Render Driver. Where it serves the screen itself, its flags do not say so.
    const BASIC_RENDER: (u32, u32) = (0x1414, 0x8c);

    fn draws_on_cpu(adapter: &IDXGIAdapter1) -> windows::core::Result<bool> {
        let desc = unsafe { adapter.GetDesc1() }?;
        Ok(desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0
            || (desc.VendorId, desc.DeviceId) == BASIC_RENDER)
    }

    /// Whether the CPU draws, for want of a graphics card. Windows calls that one hardware too.
    pub fn is_software(device: &ID3D11Device) -> bool {
        let adapter = device
            .cast::<IDXGIDevice>()
            .and_then(|device| unsafe { device.GetAdapter() });
        adapter
            .and_then(|adapter| draws_on_cpu(&adapter.cast()?))
            .unwrap_or(false)
    }

    #[cfg(any(debug_assertions, test))]
    fn find_hardware_adapter(factory: &IDXGIFactory2) -> windows::core::Result<IDXGIAdapter> {
        for index in 0..u32::MAX {
            let adapter1 = unsafe { factory.EnumAdapters1(index) }?;
            if !draws_on_cpu(&adapter1)? {
                return adapter1.cast();
            }
        }
        Err(windows::core::Error::from(DXGI_ERROR_NOT_FOUND))
    }

    #[cfg(any(debug_assertions, test))]
    fn create_d3d11_device_on_factory(
        factory: &IDXGIFactory2,
        driver: Driver,
        debug_layer: bool,
    ) -> windows::core::Result<(ID3D11Device, ID3D11DeviceContext, FeatureLevel)> {
        let adapter = match driver {
            Driver::Hardware => Some(find_hardware_adapter(factory)?),
            Driver::Warp => match factory.cast::<IDXGIFactory4>() {
                Ok(factory4) => Some(unsafe { factory4.EnumWarpAdapter::<IDXGIAdapter>() }?),
                Err(_) => None,
            },
        };
        create_d3d11_device(adapter.as_ref(), driver, debug_layer)
    }

    fn create_d3d11_device(
        adapter: Option<&IDXGIAdapter>,
        driver: Driver,
        debug_layer: bool,
    ) -> windows::core::Result<(ID3D11Device, ID3D11DeviceContext, FeatureLevel)> {
        // Direct3D 11 requires `D3D_DRIVER_TYPE_UNKNOWN` whenever a non-null adapter is supplied.
        let driver_type: D3D_DRIVER_TYPE = if adapter.is_some() {
            D3D_DRIVER_TYPE_UNKNOWN
        } else {
            match driver {
                Driver::Hardware => D3D_DRIVER_TYPE_HARDWARE,
                Driver::Warp => D3D_DRIVER_TYPE_WARP,
            }
        };
        let mut flags: D3D11_CREATE_DEVICE_FLAG = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        if debug_layer {
            flags |= D3D11_CREATE_DEVICE_DEBUG;
        }
        let requested = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        let mut device = None;
        let mut context = None;
        let mut obtained = D3D_FEATURE_LEVEL::default();
        unsafe {
            D3D11CreateDevice(
                adapter,
                driver_type,
                HMODULE::default(),
                flags,
                Some(&requested),
                D3D11_SDK_VERSION,
                Some(&mut device),
                Some(&mut obtained),
                Some(&mut context),
            )?;
        }
        let device = device.ok_or_else(|| {
            windows::core::Error::new(HRESULT(0x8000_4005_u32 as i32), "null ID3D11Device")
        })?;
        let context = context.ok_or_else(|| {
            windows::core::Error::new(HRESULT(0x8000_4005_u32 as i32), "null ID3D11DeviceContext")
        })?;
        let level = FeatureLevel::from_raw(obtained.0).unwrap_or(FeatureLevel::D3d11_0);
        Ok((device, context, level))
    }

    struct MapGuard<'a> {
        context: &'a ID3D11DeviceContext,
        resource: &'a ID3D11Resource,
    }

    impl Drop for MapGuard<'_> {
        fn drop(&mut self) {
            unsafe { self.context.Unmap(self.resource, 0) };
        }
    }

    /// Reads mip 0 of array slice 0 of a single-sampled `B8G8R8A8_UNORM` texture as tightly
    /// packed BGRA rows, top first. Intended for tests and diagnostics on the render thread.
    pub fn readback_bgra(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        source: &ID3D11Texture2D,
    ) -> Result<(u32, u32, Vec<u8>), Error> {
        let mut src_desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { source.GetDesc(&mut src_desc) };
        if src_desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
            return Err(Error::Readback(format!(
                "expected B8G8R8A8_UNORM, got format {}",
                src_desc.Format.0
            )));
        }
        if src_desc.SampleDesc.Count != 1 {
            return Err(Error::Readback(format!(
                "expected non-multisampled texture, got sample count {}",
                src_desc.SampleDesc.Count
            )));
        }
        let staging_desc = D3D11_TEXTURE2D_DESC {
            Width: src_desc.Width,
            Height: src_desc.Height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging = None;
        unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging)) }
            .map_err(|err| Error::Readback(format!("CreateTexture2D(staging): {err}")))?;
        let staging = staging.ok_or_else(|| {
            Error::Readback("CreateTexture2D returned null staging texture".into())
        })?;
        let src_res: ID3D11Resource = source
            .cast()
            .map_err(|err| Error::Readback(format!("cast source to ID3D11Resource: {err}")))?;
        let dst_res: ID3D11Resource = staging
            .cast()
            .map_err(|err| Error::Readback(format!("cast staging to ID3D11Resource: {err}")))?;
        unsafe { context.CopySubresourceRegion(&dst_res, 0, 0, 0, 0, &src_res, 0, None) };

        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe { context.Map(&dst_res, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }
            .map_err(|err| Error::Readback(format!("Map staging texture: {err}")))?;
        let _unmap = MapGuard {
            context,
            resource: &dst_res,
        };
        if mapped.pData.is_null() {
            return Err(Error::Readback("mapped staging pointer was null".into()));
        }
        let row_len = row_bytes(src_desc.Width, src_desc.Height, mapped.RowPitch)
            .ok_or_else(|| Error::Readback("invalid staging row pitch or dimensions".into()))?;
        let total = (src_desc.Height as usize - 1) * mapped.RowPitch as usize + row_len;
        // SAFETY: `Map` succeeded for subresource 0 of `staging` (`src_desc.Height` rows with
        // stride `mapped.RowPitch`), `row_bytes` verified `total <= isize::MAX`, and `_unmap` keeps
        // the mapping alive for the duration of `slice`.
        let slice = unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), total) };
        let pixels = unpack_bgra_rows(slice, src_desc.Width, src_desc.Height, mapped.RowPitch)
            .ok_or_else(|| Error::Readback("failed to unpack staging rows".into()))?;
        Ok((src_desc.Width, src_desc.Height, pixels))
    }

    #[cfg(test)]
    pub(crate) mod test_support {
        use windows::Win32::Graphics::Dwm::DwmIsCompositionEnabled;
        use windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_CURRENTLY_AVAILABLE;
        use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;

        use super::{
            DEVICE_DEBUG_MISSING_LOGGED, DebugQueue, DriverPreference, Error, FeatureLevel, Gpu,
            ID3D11Device, ID3D11DeviceContext, Relaxed, create_d3d11_device, create_with,
            is_debug_layer_missing,
        };

        pub(super) fn check_debug_fallback(err: &windows::core::Error) -> bool {
            let missing = is_debug_layer_missing(err.code().0);
            assert!(missing, "WARP debug device: {err}");
            if !DEVICE_DEBUG_MISSING_LOGGED.swap(true, Relaxed) {
                eprintln!("skipped: Direct3D 11 debug layer unavailable (SDK layers missing)");
            }
            missing
        }

        pub(crate) struct WarpDebug(Option<DebugQueue>);

        impl Drop for WarpDebug {
            fn drop(&mut self) {
                if let Some(queue) = &self.0 {
                    queue.drain();
                }
            }
        }

        /// Keep the guard alive until the test ends so it checks all debug messages.
        pub(crate) fn create_warp_device() -> (ID3D11Device, ID3D11DeviceContext, WarpDebug) {
            let created = create_with(
                DriverPreference::WarpOnly,
                true,
                |driver, debug| create_d3d11_device(None, driver, debug),
                check_debug_fallback,
            )
            .expect("WARP D3D11 device");
            let (device, context, level) = created.value;
            assert!(matches!(
                level,
                FeatureLevel::D3d11_1 | FeatureLevel::D3d11_0
            ));
            let queue = created
                .debug_layer
                .then(|| DebugQueue::attach(&device).expect("WARP debug queue"));
            (device, context, WarpDebug(queue))
        }

        fn composition_skip_reason() -> Option<&'static str> {
            let mut session = 0u32;
            if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) }.is_ok()
                && session == 0
            {
                return Some(
                    "DirectComposition and composition swap chains are unavailable in Session 0",
                );
            }
            match unsafe { DwmIsCompositionEnabled() } {
                Ok(enabled) if enabled.as_bool() => None,
                Ok(_) | Err(_) => Some("Desktop Window Manager composition is not enabled"),
            }
        }

        pub(crate) fn open_warp_gpu_for_composition() -> Option<Gpu> {
            if let Some(reason) = composition_skip_reason() {
                eprintln!("skipped: {reason}");
                return None;
            }
            match Gpu::new_warp() {
                Ok(gpu) => {
                    assert_eq!(gpu.info().debug_layer, gpu.debug_queue.is_some());
                    Some(gpu)
                }
                Err(Error::DirectComposition(err))
                    if err.code() == DXGI_ERROR_NOT_CURRENTLY_AVAILABLE =>
                {
                    eprintln!(
                        "skipped: DirectComposition unavailable in this session (DXGI_ERROR_NOT_CURRENTLY_AVAILABLE)"
                    );
                    None
                }
                Err(err) => panic!("WARP Gpu: {err}"),
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows::Win32::Graphics::Direct3D11::{
            D3D11_BIND_RENDER_TARGET, D3D11_SUBRESOURCE_DATA, D3D11_USAGE_DEFAULT,
            ID3D11RenderTargetView,
        };

        use crate::gpu::premultiplied_bgra_bytes;

        #[test]
        fn warp_offscreen_clear_readback_matches_premultiplied_bgra_bytes() {
            let (device, context, _debug) = test_support::create_warp_device();

            let (width, height) = (16_u32, 8_u32);
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut target = None;
            unsafe { device.CreateTexture2D(&desc, None, Some(&mut target)) }.unwrap();
            let target = target.unwrap();
            let mut rtv: Option<ID3D11RenderTargetView> = None;
            unsafe { device.CreateRenderTargetView(&target, None, Some(&mut rtv)) }.unwrap();
            let rtv = rtv.unwrap();

            // Distinct premultiplied channel values using exact u8/255 ratios so UNORM rounding is
            // exact and any RGBA/BGRA channel swap fails immediately.
            let clear = [96.0 / 255.0, 64.0 / 255.0, 32.0 / 255.0, 128.0 / 255.0];
            unsafe { context.ClearRenderTargetView(&rtv, &clear) };

            let (got_w, got_h, pixels) = readback_bgra(&device, &context, &target).unwrap();
            assert_eq!((got_w, got_h), (width, height));
            assert_eq!(pixels.len(), (width * height * 4) as usize);

            let expected = premultiplied_bgra_bytes(clear);
            assert_eq!(expected, [32, 64, 96, 128]);
            for px in pixels.chunks_exact(4) {
                assert_eq!(px, expected);
            }
            assert_eq!(
                effects_render::premultiplied_check(&pixels),
                (u64::from(width * height), 0)
            );
        }

        #[test]
        fn warp_readback_copies_mip_zero_of_slice_zero() {
            let (device, context, _debug) = test_support::create_warp_device();
            let desc = D3D11_TEXTURE2D_DESC {
                Width: 2,
                Height: 2,
                MipLevels: 2,
                ArraySize: 2,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                ..Default::default()
            };
            let pixels = [[17_u8; 16], [34; 16], [51; 16], [68; 16]];
            let data = pixels.each_ref().map(|bytes| D3D11_SUBRESOURCE_DATA {
                pSysMem: bytes.as_ptr().cast(),
                SysMemPitch: 8,
                SysMemSlicePitch: 0,
            });
            let mut source = None;
            unsafe { device.CreateTexture2D(&desc, Some(data.as_ptr()), Some(&mut source)) }
                .unwrap();
            let (w, h, bgra) = readback_bgra(&device, &context, &source.unwrap()).unwrap();
            assert_eq!((w, h), (2, 2));
            assert_eq!(bgra, pixels[0]);
        }

        #[test]
        fn warp_gpu_reports_warp_driver_and_healthy_device() {
            let Some(gpu) = test_support::open_warp_gpu_for_composition() else {
                return;
            };
            assert_eq!(gpu.info().driver, Driver::Warp);
            assert!(super::is_software(gpu.device()));
            assert!(matches!(
                gpu.info().feature_level,
                FeatureLevel::D3d11_1 | FeatureLevel::D3d11_0
            ));
            assert_eq!(gpu.device_loss(), None);
            gpu.poll_debug_messages();
            gpu.drain_debug_messages();
        }

        #[test]
        fn warp_debug_info_queue_disables_breaks_filters_info_and_drains_warnings() {
            use windows::core::s;

            let Some(gpu) = test_support::open_warp_gpu_for_composition() else {
                return;
            };
            if !gpu.info().debug_layer {
                return;
            }
            let queue: ID3D11InfoQueue = gpu
                .device()
                .cast()
                .expect("ID3D11InfoQueue on debug device");
            for severity in [
                D3D11_MESSAGE_SEVERITY_CORRUPTION,
                D3D11_MESSAGE_SEVERITY_ERROR,
                D3D11_MESSAGE_SEVERITY_WARNING,
            ] {
                assert!(!unsafe { queue.GetBreakOnSeverity(severity) }.as_bool());
            }

            gpu.drain_debug_messages();
            assert_eq!(unsafe { queue.GetNumStoredMessages() }, 0);

            // `INFO` is denied at storage time so it never causes allocations during polling.
            unsafe {
                queue
                    .AddApplicationMessage(D3D11_MESSAGE_SEVERITY_INFO, s!("ignored info"))
                    .expect("AddApplicationMessage(INFO)");
            }
            assert_eq!(
                unsafe { queue.GetNumStoredMessagesAllowedByRetrievalFilter() },
                0
            );

            // `WARNING` is stored and then cleared by `drain_debug_messages`.
            unsafe {
                queue
                    .AddApplicationMessage(D3D11_MESSAGE_SEVERITY_WARNING, s!("test warning"))
                    .expect("AddApplicationMessage(WARNING)");
            }
            assert!(unsafe { queue.GetNumStoredMessagesAllowedByRetrievalFilter() } >= 1);
            gpu.drain_debug_messages();
            assert_eq!(unsafe { queue.GetNumStoredMessages() }, 0);
        }
    }
}

#[cfg(all(test, windows))]
pub(crate) use sys::test_support;
#[cfg(windows)]
pub use sys::{DCompDevice, Error, Gpu, is_software, readback_bgra};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_then_warp_retries_without_debug_before_falling_back() {
        let mut seen = Vec::new();
        let res = create_with(
            DriverPreference::HardwareThenWarp,
            true,
            |driver, debug| {
                seen.push((driver, debug));
                match (driver, debug) {
                    (Driver::Hardware, true) => Err(HRESULT_SDK_COMPONENT_MISSING),
                    (Driver::Hardware, false) => Ok("hw"),
                    _ => unreachable!(),
                }
            },
            |&hr| is_debug_layer_missing(hr),
        );
        assert_eq!(
            res,
            Ok(Created {
                value: "hw",
                driver: Driver::Hardware,
                debug_layer: false,
            })
        );
        assert_eq!(
            seen,
            vec![(Driver::Hardware, true), (Driver::Hardware, false)]
        );
    }

    #[test]
    fn missing_sdk_layer_skips_debug_attempt_on_warp_fallback() {
        let mut seen = Vec::new();
        let res = create_with(
            DriverPreference::HardwareThenWarp,
            true,
            |driver, debug| {
                seen.push((driver, debug));
                match (driver, debug) {
                    (Driver::Hardware, true) => Err(HRESULT_SDK_COMPONENT_MISSING),
                    (Driver::Hardware, false) => Err(-1),
                    (Driver::Warp, false) => Ok("warp"),
                    (Driver::Warp, true) => panic!("should not retry debug layer on WARP"),
                }
            },
            |&hr| is_debug_layer_missing(hr),
        );
        assert_eq!(
            res,
            Ok(Created {
                value: "warp",
                driver: Driver::Warp,
                debug_layer: false,
            })
        );
        assert_eq!(
            seen,
            vec![
                (Driver::Hardware, true),
                (Driver::Hardware, false),
                (Driver::Warp, false),
            ]
        );
    }

    #[test]
    fn hardware_absent_with_sdk_layer_present_still_enables_debug_on_warp() {
        let mut seen = Vec::new();
        let res = create_with(
            DriverPreference::HardwareThenWarp,
            true,
            |driver, debug| {
                seen.push((driver, debug));
                match driver {
                    Driver::Hardware => Err(-2),
                    Driver::Warp => Ok("warp-debug"),
                }
            },
            |&hr| is_debug_layer_missing(hr),
        );
        assert_eq!(
            res,
            Ok(Created {
                value: "warp-debug",
                driver: Driver::Warp,
                debug_layer: true,
            })
        );
        assert_eq!(
            seen,
            vec![
                (Driver::Hardware, true),
                (Driver::Hardware, false),
                (Driver::Warp, true),
            ]
        );
    }

    #[test]
    fn release_mode_never_requests_debug_layer_and_warp_only_skips_hardware() {
        let mut seen = Vec::new();
        let res: Result<_, _> = create_with(
            DriverPreference::HardwareThenWarp,
            false,
            |driver, debug| {
                seen.push((driver, debug));
                Err::<(), _>(driver)
            },
            |_| false,
        );
        assert_eq!(
            res,
            Err(vec![
                FailedAttempt {
                    driver: Driver::Hardware,
                    debug_layer: false,
                    error: Driver::Hardware,
                },
                FailedAttempt {
                    driver: Driver::Warp,
                    debug_layer: false,
                    error: Driver::Warp,
                },
            ])
        );
        assert_eq!(seen, vec![(Driver::Hardware, false), (Driver::Warp, false)]);

        seen.clear();
        let warp = create_with(
            DriverPreference::WarpOnly,
            true,
            |driver, debug| {
                seen.push((driver, debug));
                if debug {
                    Err(HRESULT_SDK_COMPONENT_MISSING)
                } else {
                    Ok("warp")
                }
            },
            |&hr| is_debug_layer_missing(hr),
        );
        assert_eq!(
            warp,
            Ok(Created {
                value: "warp",
                driver: Driver::Warp,
                debug_layer: false,
            })
        );
        assert_eq!(seen, vec![(Driver::Warp, true), (Driver::Warp, false)]);
    }

    #[test]
    fn hardware_only_never_falls_back_to_warp_and_still_drops_missing_debug_layer() {
        let mut seen = Vec::new();
        let ok = create_with(
            DriverPreference::HardwareOnly,
            true,
            |driver, debug| {
                seen.push((driver, debug));
                if debug {
                    Err(HRESULT_SDK_COMPONENT_MISSING)
                } else {
                    Ok("hw")
                }
            },
            |&hr| is_debug_layer_missing(hr),
        );
        assert_eq!(
            ok,
            Ok(Created {
                value: "hw",
                driver: Driver::Hardware,
                debug_layer: false,
            })
        );
        assert_eq!(
            seen,
            vec![(Driver::Hardware, true), (Driver::Hardware, false)]
        );

        seen.clear();
        let err: Result<Created<()>, _> = create_with(
            DriverPreference::HardwareOnly,
            false,
            |driver, debug| {
                seen.push((driver, debug));
                Err(-1)
            },
            |_| false,
        );
        assert_eq!(
            err,
            Err(vec![FailedAttempt {
                driver: Driver::Hardware,
                debug_layer: false,
                error: -1,
            }])
        );
        assert_eq!(seen, vec![(Driver::Hardware, false)]);
    }

    #[test]
    fn recovery_driver_preference_table() {
        let cases = [
            (0, true, DriverPreference::HardwareOnly),
            (1, true, DriverPreference::HardwareOnly),
            (2, true, DriverPreference::HardwareOnly),
            (3, true, DriverPreference::HardwareOnly),
            (4, true, DriverPreference::HardwareThenWarp),
            (5, true, DriverPreference::HardwareThenWarp),
            (u32::MAX, true, DriverPreference::HardwareThenWarp),
            (0, false, DriverPreference::HardwareThenWarp),
            (1, false, DriverPreference::HardwareThenWarp),
            (3, false, DriverPreference::HardwareThenWarp),
            (4, false, DriverPreference::HardwareThenWarp),
            (u32::MAX, false, DriverPreference::HardwareThenWarp),
        ];
        for (attempt, was_hardware, expected) in cases {
            assert_eq!(
                recovery_driver_preference(attempt, was_hardware),
                expected,
                "attempt={attempt}, was_hardware={was_hardware}"
            );
        }
    }

    #[test]
    fn device_loss_classification_distinguishes_removal_reset_and_non_loss_codes() {
        assert_eq!(classify_device_loss(0), None);
        assert_eq!(classify_device_loss(0x087A_0001), None); // DXGI_STATUS_OCCLUDED
        assert_eq!(classify_device_loss(HRESULT_SDK_COMPONENT_MISSING), None);
        assert_eq!(
            classify_device_loss(HRESULT_DEVICE_REMOVED),
            Some(DeviceLoss::Removed)
        );
        assert_eq!(
            classify_device_loss(HRESULT_DEVICE_RESET),
            Some(DeviceLoss::Reset)
        );
        assert_eq!(
            classify_device_loss(HRESULT_DEVICE_HUNG),
            Some(DeviceLoss::Hung)
        );
        assert_eq!(
            classify_device_loss(HRESULT_DRIVER_INTERNAL_ERROR),
            Some(DeviceLoss::DriverInternalError)
        );

        assert_eq!(device_loss_from_reason(0), None);
        assert_eq!(
            device_loss_from_reason(HRESULT_DEVICE_RESET),
            Some(DeviceLoss::Reset)
        );
        assert_eq!(
            device_loss_from_reason(0x8007_000E_u32 as i32),
            Some(DeviceLoss::Other(0x8007_000E_u32 as i32))
        );

        assert_eq!(
            resolve_device_loss(HRESULT_DEVICE_REMOVED, Some(HRESULT_DEVICE_HUNG)),
            Some(DeviceLoss::Hung)
        );
        assert_eq!(
            resolve_device_loss(HRESULT_DEVICE_REMOVED, Some(0)),
            Some(DeviceLoss::Removed)
        );
        assert_eq!(resolve_device_loss(0, Some(HRESULT_DEVICE_HUNG)), None);
    }

    #[test]
    fn feature_level_and_device_info_format_cleanly() {
        assert_eq!(
            FeatureLevel::from_raw(FEATURE_LEVEL_11_1_RAW),
            Some(FeatureLevel::D3d11_1)
        );
        assert_eq!(
            FeatureLevel::from_raw(FEATURE_LEVEL_11_0_RAW),
            Some(FeatureLevel::D3d11_0)
        );
        assert_eq!(FeatureLevel::from_raw(0xA100), None);

        let hw = DeviceInfo {
            driver: Driver::Hardware,
            feature_level: FeatureLevel::D3d11_1,
            debug_layer: false,
        };
        assert_eq!(hw.to_string(), "hardware D3D 11.1");
        let warp_dbg = DeviceInfo {
            driver: Driver::Warp,
            feature_level: FeatureLevel::D3d11_0,
            debug_layer: true,
        };
        assert_eq!(warp_dbg.to_string(), "WARP D3D 11.0 (debug)");
    }

    #[test]
    fn staging_readback_strips_row_padding_and_checks_premultiplied_bgra() {
        assert_eq!(row_bytes(0, 2, 16), None);
        assert_eq!(row_bytes(2, 0, 16), None);
        assert_eq!(row_bytes(4, 2, 12), None);
        assert_eq!(row_bytes(3, 2, 16), Some(12));

        let px =
            premultiplied_bgra_bytes([96.0 / 255.0, 64.0 / 255.0, 32.0 / 255.0, 128.0 / 255.0]);
        assert_eq!(px, [32, 64, 96, 128]);

        // 2x2 image with a 16-byte row pitch (8 bytes of pixel data + 8 bytes of junk padding).
        let mut padded = vec![0xEE; 16 * 2];
        padded[0..4].copy_from_slice(&px);
        padded[4..8].copy_from_slice(&px);
        padded[16..20].copy_from_slice(&px);
        padded[20..24].copy_from_slice(&px);

        let unpacked = unpack_bgra_rows(&padded, 2, 2, 16).unwrap();
        assert_eq!(unpacked.len(), 16);
        for got in unpacked.chunks_exact(4) {
            assert_eq!(got, px);
        }
        assert_eq!(effects_render::premultiplied_check(&unpacked), (4, 0));

        // Buffer too short for the second row's pixels fails safely.
        assert_eq!(unpack_bgra_rows(&padded[..23], 2, 2, 16), None);
        // Trailing padding after the last row's pixels is not required.
        assert!(unpack_bgra_rows(&padded[..24], 2, 2, 16).is_some());
    }

    #[test]
    fn debug_severity_filter_fails_tests_only_on_corruption_and_error() {
        assert!(DebugSeverity::Corruption.is_error());
        assert!(DebugSeverity::Error.is_error());
        assert!(!DebugSeverity::Warning.is_error());
        assert!(!DebugSeverity::Info.is_error());
        assert!(!DebugSeverity::Message.is_error());
    }

    #[test]
    fn debug_severity_filter_accepts_corruption_error_warning_and_rejects_info() {
        assert_eq!(
            DebugSeverity::from_raw(SEVERITY_CORRUPTION_RAW),
            Some(DebugSeverity::Corruption)
        );
        assert_eq!(
            DebugSeverity::from_raw(SEVERITY_ERROR_RAW),
            Some(DebugSeverity::Error)
        );
        assert_eq!(
            DebugSeverity::from_raw(SEVERITY_WARNING_RAW),
            Some(DebugSeverity::Warning)
        );
        assert_eq!(
            DebugSeverity::from_raw(SEVERITY_INFO_RAW),
            Some(DebugSeverity::Info)
        );
        assert_eq!(
            DebugSeverity::from_raw(SEVERITY_MESSAGE_RAW),
            Some(DebugSeverity::Message)
        );
        assert_eq!(DebugSeverity::from_raw(-1), None);
        assert_eq!(DebugSeverity::from_raw(5), None);

        assert!(DebugSeverity::Corruption.should_log());
        assert!(DebugSeverity::Error.should_log());
        assert!(DebugSeverity::Warning.should_log());
        assert!(!DebugSeverity::Info.should_log());
        assert!(!DebugSeverity::Message.should_log());

        assert_eq!(DebugSeverity::Corruption.label(), "CORRUPTION");
        assert_eq!(DebugSeverity::Error.label(), "ERROR");
        assert_eq!(DebugSeverity::Warning.label(), "WARNING");
        assert_eq!(DebugSeverity::Info.label(), "INFO");
        assert_eq!(DebugSeverity::Message.label(), "MESSAGE");
    }

    #[test]
    fn debug_drain_plan_caps_floods_and_tracks_suppressed_and_discarded_counts() {
        assert_eq!(
            plan_debug_drain(0, MAX_DEBUG_MESSAGES_PER_DRAIN),
            DebugDrainPlan {
                read_count: 0,
                suppressed: 0,
            }
        );
        assert_eq!(
            plan_debug_drain(5, MAX_DEBUG_MESSAGES_PER_DRAIN),
            DebugDrainPlan {
                read_count: 5,
                suppressed: 0,
            }
        );
        assert_eq!(
            plan_debug_drain(
                MAX_DEBUG_MESSAGES_PER_DRAIN as u64,
                MAX_DEBUG_MESSAGES_PER_DRAIN
            ),
            DebugDrainPlan {
                read_count: MAX_DEBUG_MESSAGES_PER_DRAIN,
                suppressed: 0,
            }
        );
        assert_eq!(
            plan_debug_drain(1_024, MAX_DEBUG_MESSAGES_PER_DRAIN),
            DebugDrainPlan {
                read_count: MAX_DEBUG_MESSAGES_PER_DRAIN,
                suppressed: 1_024 - MAX_DEBUG_MESSAGES_PER_DRAIN as u64,
            }
        );
        assert_eq!(
            plan_debug_drain(17, 0),
            DebugDrainPlan {
                read_count: 0,
                suppressed: 17,
            }
        );
        assert_eq!(
            plan_debug_drain(u64::MAX, 16),
            DebugDrainPlan {
                read_count: 16,
                suppressed: u64::MAX - 16,
            }
        );

        assert_eq!(discarded_delta(0, 0), 0);
        assert_eq!(discarded_delta(10, 10), 0);
        assert_eq!(discarded_delta(10, 25), 15);
        // Handles a runtime counter reset cleanly without underflow.
        assert_eq!(discarded_delta(25, 3), 3);
    }

    #[test]
    fn debug_drain_limiter_enforces_low_rate_and_respects_explicit_drains() {
        let mut limiter = DebugDrainLimiter::new(DEBUG_DRAIN_INTERVAL);
        let t0 = Instant::now();
        assert!(limiter.due(t0));
        assert!(!limiter.due(t0));
        assert!(!limiter.due(t0 + Duration::from_millis(500)));
        assert!(!limiter.due(t0 + Duration::from_millis(999)));
        assert!(limiter.due(t0 + Duration::from_secs(1)));
        assert!(!limiter.due(t0 + Duration::from_millis(1_500)));

        // Explicit drain resets the rate-limit window.
        limiter.mark_drained(t0 + Duration::from_millis(1_600));
        assert!(!limiter.due(t0 + Duration::from_millis(2_500)));
        assert!(limiter.due(t0 + Duration::from_millis(2_600)));
    }

    #[test]
    fn debug_description_decoding_and_formatting_handle_nuls_whitespace_and_overflow() {
        let borrowed = decode_debug_description(b"RESOURCE_HAZARD\r\n\0");
        assert!(matches!(borrowed, Cow::Borrowed("RESOURCE_HAZARD")));
        assert_eq!(decode_debug_description(b""), "<empty>");
        assert_eq!(decode_debug_description(b"\0\0 \n\0"), "<empty>");
        assert_eq!(
            decode_debug_description(b"bad \xFF utf8\0"),
            "bad \u{FFFD} utf8"
        );

        assert_eq!(
            format_debug_message(DebugSeverity::Warning, 42, "SRV/UAV hazard"),
            "d3d11 [WARNING] (#42): SRV/UAV hazard"
        );
        assert_eq!(format_debug_overflow(0, 0, 32), None);
        assert_eq!(
            format_debug_overflow(12, 0, 32).as_deref(),
            Some("d3d11: suppressed 12 additional debug message(s) (cap 32 per drain)")
        );
        assert_eq!(
            format_debug_overflow(0, 9, 32).as_deref(),
            Some("d3d11: 9 debug message(s) discarded by info-queue limit")
        );
        assert_eq!(
            format_debug_overflow(12, 9, 32).as_deref(),
            Some(
                "d3d11: suppressed 12 additional debug message(s) (cap 32 per drain); 9 discarded by info-queue limit"
            )
        );
    }

    #[test]
    fn dxgi_factory_fallback_matches_debug_layer_rules() {
        let mut seen = Vec::new();
        let ok = create_factory_with(
            true,
            |debug| {
                seen.push(debug);
                Ok::<_, i32>(if debug { "debug" } else { "normal" })
            },
            |&hr| is_dxgi_debug_unavailable(hr),
        );
        assert_eq!(ok, Ok(("debug", true)));
        assert_eq!(seen, vec![true]);

        // Missing SDK layer falls back to a normal factory for both HRESULTs Windows reports.
        for hr in [HRESULT_SDK_COMPONENT_MISSING, HRESULT_INVALID_CALL] {
            seen.clear();
            let fallback = create_factory_with(
                true,
                |debug| {
                    seen.push(debug);
                    if debug { Err(hr) } else { Ok("normal") }
                },
                |&code| is_dxgi_debug_unavailable(code),
            );
            assert_eq!(fallback, Ok(("normal", false)));
            assert_eq!(seen, vec![true, false]);
        }

        // Non-SDK-missing errors propagate without masking the failure.
        seen.clear();
        let err = create_factory_with(
            true,
            |debug| {
                seen.push(debug);
                Err::<&str, i32>(-1)
            },
            |&hr| is_dxgi_debug_unavailable(hr),
        );
        assert_eq!(err, Err(-1));
        assert_eq!(seen, vec![true]);

        // Release mode never requests `DXGI_CREATE_FACTORY_DEBUG`.
        seen.clear();
        let release = create_factory_with(
            false,
            |debug| {
                seen.push(debug);
                Ok::<_, i32>("release")
            },
            |&hr| is_dxgi_debug_unavailable(hr),
        );
        assert_eq!(release, Ok(("release", false)));
        assert_eq!(seen, vec![false]);
    }
}
