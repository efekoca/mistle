//! Helpers shared by the measurement spikes.
#![allow(dead_code)]

use std::ffi::c_void;
use std::process::Command;

use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGRect, CGSize,
};
use objc2_core_graphics::{
    CGPreflightScreenCaptureAccess, CGRectMakeWithDictionaryRepresentation,
    CGWindowListCopyWindowInfo, CGWindowListCreateDescriptionFromArray, CGWindowListOption,
    kCGWindowBounds, kCGWindowIsOnscreen, kCGWindowLayer, kCGWindowNumber, kCGWindowOwnerPID,
};
use objc2_io_surface::{
    IOSurfaceRef, kIOSurfaceBytesPerElement, kIOSurfaceHeight, kIOSurfacePixelFormat,
    kIOSurfaceWidth,
};

#[derive(Clone, Copy, Debug)]
pub struct Win {
    pub id: u32,
    pub pid: i32,
    pub layer: i32,
    pub bounds: CGRect,
    pub onscreen: bool,
}

pub const VISIBLE: CGWindowListOption =
    CGWindowListOption::OptionOnScreenOnly.union(CGWindowListOption::ExcludeDesktopElements);

pub fn copy_list(option: CGWindowListOption, relative_to: u32) -> CFRetained<CFArray> {
    CGWindowListCopyWindowInfo(option, relative_to).expect("window list")
}

pub fn describe(ids: &[u32]) -> CFRetained<CFArray> {
    let mut values: Vec<*const c_void> =
        ids.iter().map(|&id| id as usize as *const c_void).collect();
    // CGWindowIDs are stored as raw values, so the array must not retain them.
    let array = unsafe {
        CFArray::new(
            None,
            values.as_mut_ptr(),
            values.len() as isize,
            std::ptr::null(),
        )
    }
    .expect("window id array");
    unsafe { CGWindowListCreateDescriptionFromArray(Some(&array)) }.expect("window description")
}

pub fn parse(list: &CFArray) -> Vec<Win> {
    (0..list.count())
        .filter_map(|i| {
            let dict = unsafe { list.value_at_index(i) }.cast::<CFDictionary<CFString, CFType>>();
            parse_one(unsafe { &*dict })
        })
        .collect()
}

fn parse_one(dict: &CFDictionary<CFString, CFType>) -> Option<Win> {
    let (id, pid, layer, bounds_key, onscreen) = unsafe {
        (
            kCGWindowNumber,
            kCGWindowOwnerPID,
            kCGWindowLayer,
            kCGWindowBounds,
            kCGWindowIsOnscreen,
        )
    };
    let number = |key: &CFString| dict.get(key)?.downcast::<CFNumber>().ok()?.as_i64();
    let bounds_dict = dict.get(bounds_key)?.downcast::<CFDictionary>().ok()?;
    let mut bounds = CGRect::default();
    unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds_dict), &mut bounds) }
        .then_some(())?;
    Some(Win {
        id: number(id)? as u32,
        pid: number(pid)? as i32,
        layer: number(layer)? as i32,
        bounds,
        onscreen: dict
            .get(onscreen)
            .and_then(|v| v.downcast::<CFBoolean>().ok())
            .is_some_and(|b| b.as_bool()),
    })
}

/// A BGRA IOSurface of `size` pixels.
pub fn new_surface(size: CGSize) -> CFRetained<IOSurfaceRef> {
    let keys = unsafe {
        [
            kIOSurfaceWidth,
            kIOSurfaceHeight,
            kIOSurfaceBytesPerElement,
            kIOSurfacePixelFormat,
        ]
    };
    let values = [
        size.width as i32,
        size.height as i32,
        4,
        i32::from_be_bytes(*b"BGRA"),
    ]
    .map(CFNumber::new_i32);
    let values: Vec<&CFNumber> = values.iter().map(|v| &**v).collect();
    let properties = CFDictionary::from_slices(&keys, &values);
    unsafe { IOSurfaceRef::new(properties.as_opaque()) }.expect("IOSurface")
}

pub fn thread_cpu_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
}

pub fn permissions() -> String {
    format!(
        "permissions: accessibility={} screen_recording={}",
        unsafe { AXIsProcessTrusted() } != 0,
        CGPreflightScreenCaptureAccess()
    )
}

pub fn header() -> String {
    let cmd = |c: &str, a: &[&str]| {
        Command::new(c)
            .args(a)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_default()
    };
    format!(
        "machine: {} · macOS {} · {} build · power: {}",
        cmd("sysctl", &["-n", "machdep.cpu.brand_string"]),
        cmd("sw_vers", &["-productVersion"]),
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        cmd("pmset", &["-g", "ps"])
            .lines()
            .next()
            .unwrap_or_default()
    )
}

pub struct Stats {
    pub p50: f64,
    pub p95: f64,
    pub mean: f64,
    pub max: f64,
}

pub fn stats(values: &mut [f64]) -> Stats {
    values.sort_by(f64::total_cmp);
    let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
    Stats {
        p50: at(0.5),
        p95: at(0.95),
        mean: values.iter().sum::<f64>() / values.len() as f64,
        max: values[values.len() - 1],
    }
}

/// Cumulative CPU seconds of another process, as reported by `ps`.
pub fn process_cpu_secs(pid: &str) -> Option<f64> {
    let out = Command::new("ps")
        .args(["-o", "time=", "-p", pid])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .split(':')
        .try_fold(0.0, |acc, part| {
            part.parse::<f64>().ok().map(|v| acc * 60.0 + v)
        })
}

pub fn window_server_pid() -> Option<String> {
    let out = Command::new("pgrep")
        .args(["-x", "WindowServer"])
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_owned()).filter(|s| !s.is_empty())
}

/// Collects report lines, echoes them and writes them to a file at the end.
pub struct Report(String);

impl Report {
    pub fn new() -> Self {
        Self(String::new())
    }

    pub fn line(&mut self, s: impl AsRef<str>) {
        println!("{}", s.as_ref());
        self.0.push_str(s.as_ref());
        self.0.push('\n');
    }

    pub fn save(&self, path: Option<String>) {
        if let Some(path) = path {
            std::fs::write(&path, &self.0).expect("write report");
        }
    }
}
