//! The window poller supplies idle time. The render queue alone admits visits.

use std::ffi::{c_char, c_void};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dispatch2::{DispatchQueue, DispatchRetained};
use effects_core::hesper_schedule::{self, Activity, Calendar, Schedule, Visits};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationPresentationOptions as Presentation};
use objc2_core_foundation::{CFNumber, CFRetained, CFString, CFType};

use super::{Event, Relaxed, SURPRISES};
use crate::windows;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(port: u32, matching: *mut c_void) -> u32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: &CFString,
        allocator: *const c_void,
        options: u32,
    ) -> *mut CFType;
    fn IOObjectRelease(object: u32) -> i32;
}

// A single aggregate registry property. No device is opened or input observed.
pub(crate) fn idle_time() -> Option<Duration> {
    let matching = NonNull::new(unsafe { IOServiceMatching(c"IOHIDSystem".as_ptr()) })?;
    let service = unsafe { IOServiceGetMatchingService(0, matching.as_ptr()) };
    if service == 0 {
        return None;
    }
    let key = CFString::from_str("HIDIdleTime");
    let value = unsafe { IORegistryEntryCreateCFProperty(service, &key, std::ptr::null(), 0) };
    unsafe { IOObjectRelease(service) };
    let value = unsafe { CFRetained::from_raw(NonNull::new(value)?) };
    let ns = value.downcast_ref::<CFNumber>()?.as_i64()?;
    Some(Duration::from_nanos(ns.try_into().ok()?))
}

fn calendar() -> Option<Calendar> {
    let seconds = unsafe { libc::time(std::ptr::null_mut()) };
    let mut date = std::mem::MaybeUninit::uninit();
    NonNull::new(unsafe { libc::localtime_r(&seconds, date.as_mut_ptr()) })?;
    let date = unsafe { date.assume_init() };
    Some(Calendar {
        day: date.tm_year * 366 + date.tm_yday,
        unix_seconds: seconds.try_into().ok()?,
    })
}

fn now() -> Duration {
    Duration::from_secs_f64(crate::stats::since_start())
}

struct Runtime {
    schedule: Mutex<Schedule>,
    path: Option<PathBuf>,
}

static RUNTIME: OnceLock<Runtime> = OnceLock::new();

pub(crate) fn install(settings: Option<&Path>, enabled: bool) {
    let Some(calendar) = calendar() else { return };
    let path = settings.map(|p| p.with_file_name("visits.json"));
    let visits = match path.as_deref().map(Visits::load).transpose() {
        Ok(visits) => visits.unwrap_or_default(),
        Err(e) => {
            eprintln!("Cannot read Hesper's visit count: {e}");
            return;
        }
    };
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let _ = RUNTIME.set(Runtime {
        schedule: Mutex::new(Schedule::new(seed, enabled, visits, calendar)),
        path,
    });
}

fn with_schedule(f: impl FnOnce(&mut Schedule)) {
    if let Some(runtime) = RUNTIME.get() {
        f(&mut runtime.schedule.lock().unwrap());
    }
}

pub(crate) fn active(active: bool) {
    with_schedule(|s| s.set_active(now(), active));
}

pub(crate) fn enable(enabled: bool) {
    with_schedule(|s| s.set_enabled(now(), enabled));
}

pub(crate) fn toy(key: &str) {
    with_schedule(|s| s.toy(now(), key));
}

pub(super) fn started() {
    let (Some(runtime), Some(calendar)) = (RUNTIME.get(), calendar()) else {
        return;
    };
    let visits = runtime.schedule.lock().unwrap().started(now(), calendar);
    if let Some(path) = runtime.path.clone() {
        static WRITES: LazyLock<DispatchRetained<DispatchQueue>> =
            LazyLock::new(|| DispatchQueue::new("app.getmistle.mistle.visits", None));
        WRITES.exec_async(move || {
            if let Err(e) = visits.save(&path) {
                eprintln!("Cannot save Hesper's visit count: {e}");
            }
        });
    }
}

pub(super) struct Opportunity {
    pub preferred: Option<String>,
    read_at: Instant,
}

fn available() -> bool {
    Activity {
        power_allows: SURPRISES.load(Relaxed),
        event_running: super::event() != Event::Idle,
        window_held: windows::pressed(),
        object_held: crate::hit::holding(),
    }
    .allows_visit()
}

impl Opportunity {
    pub fn current(&self) -> bool {
        let (Some(runtime), Some(calendar)) = (RUNTIME.get(), calendar()) else {
            return false;
        };
        self.read_at.elapsed() <= windows::MAX_AGE
            && available()
            && runtime.schedule.lock().unwrap().due(now(), calendar.day)
    }
}

/// Typing, clicking or scrolling ends a surprise in front of windows. Read on each
/// window poll, only while such a visit runs.
pub(crate) fn watch_return(idle: Option<Duration>) {
    if idle.is_some_and(hesper_schedule::returned) {
        super::notice_return();
    }
}

pub(crate) fn poll(read_at: Instant, idle: impl FnOnce() -> Option<Duration>) {
    let (Some(runtime), Some(calendar)) = (RUNTIME.get(), calendar()) else {
        return;
    };
    if !runtime.schedule.lock().unwrap().due(now(), calendar.day) || !available() {
        return;
    }
    let idle = idle();
    let mut schedule = runtime.schedule.lock().unwrap();
    if !schedule.ready(now(), calendar.day, idle) {
        return;
    }
    let preferred = schedule.preferred().map(str::to_owned);
    drop(schedule);
    DispatchQueue::main().exec_async(move || {
        let mtm = MainThreadMarker::new().expect("main queue");
        let options = NSApplication::sharedApplication(mtm).currentSystemPresentationOptions();
        if !options.intersects(
            Presentation::HideDock
                | Presentation::HideMenuBar
                | Presentation::DisableProcessSwitching,
        ) && crate::pause::event_available()
            && read_at.elapsed() <= windows::MAX_AGE
        {
            super::request_event(
                Event::Hesper,
                None,
                Some(Opportunity { preferred, read_at }),
            );
        }
    });
}
