use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::LazyLock;
use std::sync::atomic::Ordering::Relaxed;

use dispatch2::{DispatchQueue, DispatchRetained};
use effects_core::power::{PowerState, Thermal};
use objc2_core_foundation::{
    CFRetained, CFRunLoop, CFRunLoopSource, CFString, CFType, kCFRunLoopCommonModes,
};
use objc2_foundation::{
    NSNotificationCenter, NSProcessInfo, NSProcessInfoPowerStateDidChangeNotification,
    NSProcessInfoThermalState as State, NSProcessInfoThermalStateDidChangeNotification,
};

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPSCopyPowerSourcesInfo() -> *mut CFType;
    fn IOPSGetProvidingPowerSourceType(snapshot: &CFType) -> Option<&CFString>;
    fn IOPSNotificationCreateRunLoopSource(
        callback: extern "C" fn(*mut c_void),
        context: *mut c_void,
    ) -> *mut CFRunLoopSource;
}

fn on_battery() -> bool {
    let Some(ptr) = NonNull::new(unsafe { IOPSCopyPowerSourcesInfo() }) else {
        return false;
    };
    let snapshot = unsafe { CFRetained::from_raw(ptr) };
    unsafe { IOPSGetProvidingPowerSourceType(&snapshot) }
        .is_some_and(|source| matches!(source.to_string().as_str(), "Battery Power" | "UPS Power"))
}

pub(crate) fn current() -> PowerState {
    let info = NSProcessInfo::processInfo();
    PowerState {
        on_battery: on_battery(),
        low_power: info.isLowPowerModeEnabled(),
        thermal: match info.thermalState() {
            State::Fair => Thermal::Fair,
            State::Serious => Thermal::Serious,
            State::Critical => Thermal::Critical,
            _ => Thermal::Nominal,
        },
    }
}

pub(crate) fn describe(state: PowerState) -> String {
    format!(
        "power: battery {} · low power {} · thermal {:?} · flake scale {}",
        state.on_battery,
        state.low_power,
        state.thermal,
        state.flake_scale()
    )
}

fn apply(state: PowerState) {
    thread_local! {
        static LAST: Cell<Option<PowerState>> = const { Cell::new(None) };
    }
    if let Some(last) = LAST.replace(Some(state)) {
        if last == state {
            return;
        }
        crate::stats::event(describe(state));
    }
    let thermal = state.pause_for_thermal();
    crate::pause::set_thermal(thermal);
    if !thermal {
        crate::render::POWER_SCALE.store(state.flake_scale().to_bits(), Relaxed);
    }
    crate::render::SURPRISES.store(state.allows_surprises(), Relaxed);
    crate::control::set_power_saving(state.saving());
}

pub(crate) fn refresh(ready: impl FnOnce(PowerState) + Send + 'static) {
    // Read IOKit off the main thread, in notification order.
    static READS: LazyLock<DispatchRetained<DispatchQueue>> =
        LazyLock::new(|| DispatchQueue::new("app.getmistle.mistle.power", None));
    READS.exec_async(move || {
        let state = current();
        DispatchQueue::main().exec_async(move || {
            apply(state);
            ready(state);
        });
    });
}

extern "C" fn changed(_: *mut c_void) {
    refresh(|_| {});
}

pub(crate) struct Watch {
    source: Option<CFRetained<CFRunLoopSource>>,
    _observers: crate::Observers,
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(source) = &self.source {
            source.invalidate();
        }
    }
}

pub(crate) fn follow() -> Watch {
    let source = unsafe { IOPSNotificationCreateRunLoopSource(changed, std::ptr::null_mut()) };
    let source = NonNull::new(source).map(|p| unsafe { CFRetained::from_raw(p) });
    if let Some(source) = &source {
        CFRunLoop::main()
            .expect("main run loop")
            .add_source(Some(source), unsafe { kCFRunLoopCommonModes });
    } else {
        crate::stats::event("power source notifications unavailable".into());
    }
    // Foundation requires a thermal read before registration.
    NSProcessInfo::processInfo().thermalState();
    let names = unsafe {
        [
            NSProcessInfoPowerStateDidChangeNotification,
            NSProcessInfoThermalStateDidChangeNotification,
        ]
    };
    Watch {
        source,
        _observers: crate::observe(NSNotificationCenter::defaultCenter(), &names, || {
            refresh(|_| {})
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_source_notifications_last_as_long_as_the_watch() {
        let watch = follow();
        let source = watch.source.clone().expect("IOKit power source");
        let main = CFRunLoop::main().unwrap();
        assert!(main.contains_source(Some(&source), unsafe { kCFRunLoopCommonModes }));
        println!("{}", describe(current()));
        drop(watch);
        assert!(!source.is_valid());
    }
}
