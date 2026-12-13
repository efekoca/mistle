//! Measures the running agent over a window of time, prints a report and exits.

use std::collections::BTreeMap;
use std::process::Command;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use platform_mac::stats::{
    CHECK_SURFACE, COUNTERS, CoreCounters, EVENTS, SETUP, SURFACE_CHECK, core_counters,
    process_cpu, thread_cpu,
};

struct Sample {
    at: Instant,
    user: Duration,
    system: Duration,
    cores: Option<CoreCounters>,
    threads: BTreeMap<String, Duration>,
    window_server: Option<f64>,
    frames: u64,
    skipped: u64,
    intervals: u64,
    late: u64,
    gpu_ns: u64,
    gpu_frames: u64,
    full_polls: u64,
    number_polls: u64,
}

fn sample(window_server: &str) -> Sample {
    let (user, system) = process_cpu();
    let mut threads = BTreeMap::new();
    for (name, time) in thread_cpu() {
        let name = if name.is_empty() {
            "other".into()
        } else {
            name
        };
        *threads.entry(name).or_default() += time;
    }
    Sample {
        at: Instant::now(),
        user,
        system,
        cores: core_counters(),
        threads,
        window_server: cpu_secs(window_server),
        frames: COUNTERS.frames.load(Relaxed),
        skipped: COUNTERS.skipped.load(Relaxed),
        intervals: COUNTERS.intervals.load(Relaxed),
        late: COUNTERS.late.load(Relaxed),
        gpu_ns: COUNTERS.gpu_ns.load(Relaxed),
        gpu_frames: COUNTERS.gpu_frames.load(Relaxed),
        full_polls: COUNTERS.full_polls.load(Relaxed),
        number_polls: COUNTERS.number_polls.load(Relaxed),
    }
}

pub fn spawn(warmup: f64, measure: f64, report: Option<String>) {
    platform_mac::stats::start_measurement();
    std::thread::spawn(move || {
        let ws = output("pgrep", &["-x", "WindowServer"]);
        std::thread::sleep(Duration::from_secs_f64(warmup));
        let a = sample(&ws);
        std::thread::sleep(Duration::from_secs_f64(measure));
        let b = sample(&ws);
        let mut text = render(&a, &b, warmup, measure);
        text.push_str(&surface_check());
        text.push_str(&pauses());
        print!("{text}");
        if let Some(path) = report {
            std::fs::write(path, text).expect("write report");
        }
        std::process::exit(0);
    });
}

fn render(a: &Sample, b: &Sample, warmup: f64, measure: f64) -> String {
    let secs = (b.at - a.at).as_secs_f64();
    let rate = |d: Duration| format!("{:.1} ms/s", d.as_secs_f64() * 1e3 / secs);
    let mut lines = vec![
        format!("# agent · warmup {warmup} s · measure {measure} s"),
        format!(
            "machine: {} · macOS {} · {} build · power: {}",
            output("sysctl", &["-n", "machdep.cpu.brand_string"]),
            output("sw_vers", &["-productVersion"]),
            if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            },
            output("pmset", &["-g", "ps"])
                .lines()
                .next()
                .unwrap_or_default()
        ),
        SETUP.lock().unwrap().join("\n"),
        format!(
            "agent CPU: {} (user {}, system {})",
            rate(b.user + b.system - a.user - a.system),
            rate(b.user - a.user),
            rate(b.system - a.system)
        ),
    ];
    // Unnamed threads come and go, taking their time with them; theirs is what named ones leave.
    let named: Vec<(&String, Duration)> = b
        .threads
        .iter()
        .filter(|(name, _)| *name != "other")
        .map(|(name, t)| {
            let before = a.threads.get(name).copied().unwrap_or_default();
            (name, t.saturating_sub(before))
        })
        .collect();
    let total = b.user + b.system - a.user - a.system;
    let other = total.saturating_sub(named.iter().map(|(_, t)| *t).sum());
    let threads: Vec<String> = named
        .iter()
        .map(|(name, t)| format!("{name} {}", rate(*t)))
        .chain([format!("other {}", rate(other))])
        .collect();
    lines.push(format!("threads: {}", threads.join(" · ")));
    lines.push(cores(a.cores.zip(b.cores), secs, b.frames - a.frames));
    lines.push(format!(
        "window polls: full {:.1}/s · numbers only {:.1}/s",
        (b.full_polls - a.full_polls) as f64 / secs,
        (b.number_polls - a.number_polls) as f64 / secs
    ));
    lines.push(format!(
        "WindowServer CPU: {}",
        b.window_server
            .zip(a.window_server)
            .map_or("n/a".into(), |(b, a)| format!(
                "{:.1} ms/s",
                (b - a) * 1e3 / secs
            ))
    ));
    let gpu_frames = (b.gpu_frames - a.gpu_frames).max(1);
    lines.push(format!(
        "frames: {:.1}/s · skipped (no free surface) {} · GPU per frame mean {:.3} ms",
        (b.frames - a.frames) as f64 / secs,
        b.skipped - a.skipped,
        (b.gpu_ns - a.gpu_ns) as f64 / 1e6 / gpu_frames as f64
    ));
    let intervals = (b.intervals - a.intervals).max(1);
    let late = b.late - a.late;
    lines.push(format!(
        "commit intervals >= 1.5 frames: {late} of {intervals} ({:.2}%)",
        late as f64 * 100.0 / intervals as f64
    ));
    lines.iter().map(|l| format!("{l}\n")).collect()
}

/// The agent's CPU time by core type: the same work takes longer on a core clocked lower, so ms/s
/// alone does not compare runs taken while the machine was idle and busy; instructions do.
fn cores(counters: Option<(CoreCounters, CoreCounters)>, secs: f64, frames: u64) -> String {
    let Some((a, b)) = counters else {
        return "cores: n/a".into();
    };
    let rate = |b: u64, a: u64| (b - a) as f64 / secs;
    let (p_ns, p_cycles) = (rate(b.p_cpu_ns, a.p_cpu_ns), rate(b.p_cycles, a.p_cycles));
    let e_ns = rate(b.cpu_ns, a.cpu_ns) - p_ns;
    let e_cycles = rate(b.cycles, a.cycles) - p_cycles;
    let clock = |cycles: f64, ns: f64| {
        if ns > 0.0 {
            format!("{:.2} GHz", cycles / ns)
        } else {
            "-".into()
        }
    };
    let per_frame = match frames {
        0 => "-".into(),
        n => format!(
            "{:.3}",
            (b.instructions - a.instructions) as f64 / 1e6 / n as f64
        ),
    };
    format!(
        "cores: P {:.2} ms/s at {} · E {:.1} ms/s at {} · instructions {:.1} M/s, {per_frame} M per frame · energy {:.1} mW",
        p_ns / 1e6,
        clock(p_cycles, p_ns),
        e_ns / 1e6,
        clock(e_cycles, e_ns),
        rate(b.instructions, a.instructions) / 1e6,
        rate(b.energy_nj, a.energy_nj) / 1e6
    )
}

/// Asks the render thread to check the surface on screen and waits for its answer.
fn surface_check() -> String {
    *SURFACE_CHECK.lock().unwrap() = None;
    CHECK_SURFACE.store(true, Relaxed);
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(50));
        if let Some((translucent, over)) = *SURFACE_CHECK.lock().unwrap() {
            return format!(
                "surface on screen: translucent pixels {translucent}, colour above alpha {over} ({:.2}%)\n",
                over as f64 * 100.0 / translucent.max(1) as f64
            );
        }
    }
    "surface on screen: not checked\n".into()
}

/// The acceptance check for pausing: no frame may be committed while a screen is paused.
fn pauses() -> String {
    let log = EVENTS.lock().unwrap();
    let mut text = format!(
        "pausing (whole run): ticks while paused {} · frames while paused {}\n",
        COUNTERS.paused_ticks.load(Relaxed),
        COUNTERS.paused_frames.load(Relaxed)
    );
    for line in log.iter() {
        text.push_str(&format!("  {line}\n"));
    }
    text
}

fn output(cmd: &str, args: &[&str]) -> String {
    Command::new(cmd)
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default()
}

/// Cumulative CPU seconds of another process, as `ps` reports them.
fn cpu_secs(pid: &str) -> Option<f64> {
    output("ps", &["-o", "time=", "-p", pid])
        .split(':')
        .try_fold(0.0, |acc, part| {
            part.parse::<f64>().ok().map(|v| acc * 60.0 + v)
        })
}
