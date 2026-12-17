use std::backtrace::{Backtrace, BacktraceStatus};
use std::ffi::CStr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use effects_core::crash::{Panic, Reports, System};
use objc2_foundation::{NSBundle, NSHomeDirectory, NSProcessInfo, NSString, NSUserName, ns_string};

fn system() -> System {
    let bundle = NSBundle::mainBundle();
    let value = |key: &NSString, fallback: &str| {
        bundle
            .objectForInfoDictionaryKey(key)
            .and_then(|object| object.downcast::<NSString>().ok())
            .map(|s| s.to_string().trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| fallback.into())
    };
    let os = NSProcessInfo::processInfo().operatingSystemVersion();
    System {
        version: value(
            ns_string!("CFBundleShortVersionString"),
            env!("CARGO_PKG_VERSION"),
        ),
        build: value(ns_string!("CFBundleVersion"), "dev"),
        os: format!(
            "macOS {}.{}.{}",
            os.majorVersion, os.minorVersion, os.patchVersion
        ),
        home: NSHomeDirectory().to_string(),
        user: NSUserName().to_string(),
    }
}

pub(crate) fn install(settings: &Path) -> Option<Reports> {
    let directory = settings.with_file_name("Crashes");
    let reports = Reports::start(Some(directory), system(), SystemTime::now()).ok()??;
    let writer = reports.clone();
    let panicked = AtomicBool::new(false);
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default(info);
        // A panic unwinding through a system callback can immediately cause a second panic.
        if panicked.swap(true, Ordering::Relaxed) {
            return;
        }
        let mut name = [0u8; 64];
        unsafe {
            libc::pthread_getname_np(libc::pthread_self(), name.as_mut_ptr().cast(), name.len());
        }
        let thread = CStr::from_bytes_until_nul(&name)
            .ok()
            .and_then(|s| s.to_str().ok())
            .filter(|s| !s.is_empty())
            .unwrap_or("unnamed");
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
    }));
    Some(reports)
}
