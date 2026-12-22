//! Counters and CPU times for measuring the agent against its budget.

use std::ffi::CStr;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub struct Counters {
    /// Frames drawn and committed.
    pub frames: AtomicU64,
    /// Ticks that drew nothing because the compositor still held every other surface.
    pub skipped: AtomicU64,
    /// Intervals between commits, and those at least 1.5 frame intervals long.
    pub intervals: AtomicU64,
    pub late: AtomicU64,
    pub gpu_ns: AtomicU64,
    pub gpu_frames: AtomicU64,
    /// Ticks that found their screen paused; each pause lets at most the tick in flight through.
    pub paused_ticks: AtomicU64,
    /// Frames committed after their screen paused. Must stay 0.
    pub paused_frames: AtomicU64,
    /// Window list polls read in full, and those that asked for the window numbers alone.
    pub full_polls: AtomicU64,
    pub number_polls: AtomicU64,
}

pub static COUNTERS: Counters = Counters {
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
};

/// The snow preset, then one line per screen: size, refresh rate and the commit phase chosen for it.
pub static SETUP: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Timestamped events: pauses and resumes, Dock readings, minimised windows.
pub static EVENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

static MEASURING: AtomicBool = AtomicBool::new(false);

pub fn start_measurement() {
    MEASURING.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn measuring() -> bool {
    MEASURING.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn setup(line: String) {
    if measuring() {
        SETUP.lock().unwrap().push(line);
    }
}

/// Records an event, and prints it for a run from a terminal.
pub fn event(line: String) {
    let line = format!("{:8.2} s  {line}", since_start());
    eprintln!("{line}");
    if measuring() {
        EVENTS.lock().unwrap().push(line);
    }
}

/// Set to have the render thread run `Target::premultiplied_check` on its next frame.
pub static CHECK_SURFACE: AtomicBool = AtomicBool::new(false);
/// Translucent pixels and those with colour above alpha, from the last check.
pub static SURFACE_CHECK: Mutex<Option<(u64, u64)>> = Mutex::new(None);

/// User and system CPU time of the whole process.
pub fn process_cpu() -> (Duration, Duration) {
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) };
    let time = |t: libc::timeval| Duration::new(t.tv_sec as u64, t.tv_usec as u32 * 1000);
    (time(usage.ru_utime), time(usage.ru_stime))
}

/// Kernel counters of the whole process; the `p_` ones count performance cores only.
#[derive(Clone, Copy)]
pub struct CoreCounters {
    pub cpu_ns: u64,
    pub p_cpu_ns: u64,
    pub instructions: u64,
    pub cycles: u64,
    pub p_cycles: u64,
    pub energy_nj: u64,
}

/// `rusage_info_v6` of `<sys/resource.h>`: the v4 fields, then the ones read here.
#[repr(C)]
struct RusageInfoV6 {
    v4: libc::rusage_info_v4,
    flags: u64,
    user_ptime: u64,
    system_ptime: u64,
    pinstructions: u64,
    pcycles: u64,
    energy_nj: u64,
    rest: [u64; 15],
}
const _: () = assert!(size_of::<RusageInfoV6>() == 464);
const RUSAGE_INFO_V6: libc::c_int = 6;

/// `None` off Apple Silicon, where the kernel does not split by core type.
pub fn core_counters() -> Option<CoreCounters> {
    if cfg!(not(target_arch = "aarch64")) {
        return None;
    }
    let mut info: RusageInfoV6 = unsafe { std::mem::zeroed() };
    let mut timebase = [0u32; 2];
    let read = unsafe {
        mach_timebase_info(timebase.as_mut_ptr()) == libc::KERN_SUCCESS
            && libc::proc_pid_rusage(libc::getpid(), RUSAGE_INFO_V6, (&raw mut info).cast()) == 0
    };
    let [numer, denom] = timebase;
    let ns = |ticks: u64| ticks * numer as u64 / denom as u64;
    read.then(|| CoreCounters {
        cpu_ns: ns(info.v4.ri_user_time + info.v4.ri_system_time),
        p_cpu_ns: ns(info.user_ptime + info.system_ptime),
        instructions: info.v4.ri_instructions,
        cycles: info.v4.ri_cycles,
        p_cycles: info.pcycles,
        energy_nj: info.energy_nj,
    })
}

unsafe extern "C" {
    static mach_task_self_: libc::mach_port_t;
    fn mach_port_deallocate(
        task: libc::mach_port_t,
        name: libc::mach_port_t,
    ) -> libc::kern_return_t;
    fn mach_timebase_info(info: *mut u32) -> libc::kern_return_t;
}

/// Name (empty if unnamed) and CPU time of every thread of this process.
pub fn thread_cpu() -> Vec<(String, Duration)> {
    let mut list: libc::thread_act_array_t = std::ptr::null_mut();
    let mut count = 0;
    unsafe {
        let task = mach_task_self_;
        if libc::task_threads(task, &mut list, &mut count) != libc::KERN_SUCCESS {
            return Vec::new();
        }
        let threads = std::slice::from_raw_parts(list, count as usize);
        let times = threads
            .iter()
            .filter_map(|&thread| {
                let mut info: libc::thread_extended_info = std::mem::zeroed();
                let mut len = libc::THREAD_EXTENDED_INFO_COUNT;
                let status = libc::thread_info(
                    thread,
                    libc::THREAD_EXTENDED_INFO as _,
                    (&raw mut info).cast(),
                    &mut len,
                );
                mach_port_deallocate(task, thread);
                (status == libc::KERN_SUCCESS).then(|| {
                    let name = CStr::from_ptr(info.pth_name.as_ptr());
                    (
                        name.to_string_lossy().into_owned(),
                        Duration::from_nanos(info.pth_user_time + info.pth_system_time),
                    )
                })
            })
            .collect();
        libc::vm_deallocate(
            task,
            list as libc::vm_address_t,
            count as usize * size_of::<libc::thread_act_t>(),
        );
        times
    }
}

pub(crate) fn name_thread(name: &CStr) {
    unsafe { libc::pthread_setname_np(name.as_ptr()) };
}

static START: OnceLock<Instant> = OnceLock::new();

/// Seconds since the agent started; the first call marks the start.
pub fn since_start() -> f64 {
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

#[cfg(all(test, target_arch = "aarch64"))]
mod tests {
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
    fn core_counters_agree_with_getrusage() {
        let spin = Instant::now();
        while spin.elapsed() < Duration::from_millis(100) {}
        let cpu = || {
            let (user, system) = process_cpu();
            (user + system).as_nanos() as u64
        };
        let before = cpu();
        let c = core_counters().unwrap();
        let after = cpu();
        let slack = 2_000_000;
        assert!(before - slack <= c.cpu_ns && c.cpu_ns <= after + slack);
        assert!(c.p_cpu_ns <= c.cpu_ns && c.p_cycles <= c.cycles);
        // Virtual machines, such as the ones CI runs on, have no hardware counters.
        assert!(virtual_machine() || (c.instructions > 0 && c.cycles > 0));
    }

    fn virtual_machine() -> bool {
        let (mut value, mut size) = (0i32, size_of::<i32>());
        let found = unsafe {
            libc::sysctlbyname(
                c"kern.hv_vmm_present".as_ptr(),
                (&raw mut value).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        found == 0 && value != 0
    }
}
